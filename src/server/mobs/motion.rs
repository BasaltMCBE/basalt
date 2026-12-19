//! Le tick de vie des créatures : choix de la direction, chemins, physique au sol, chutes,
//! poussée entre les corps, créatures de plugin qui décident elles-mêmes.

use super::*;

impl Server {
    /// Un tick de vie des créatures proches des joueurs : promenade, nourriture, amours,
    /// fuite, gravité, collisions.
    pub(in crate::server) fn move_mobs(&mut self) {
        // Joueurs : position des pieds et nourriture tenue en main
        let players: Vec<((f32, f32, f32), String)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            .map(|c| {
                let held = c.inv.held();
                let name = if held.is_empty() {
                    String::new()
                } else {
                    self.data
                        .as_ref()
                        .and_then(|d| d.item_by_id(held.id))
                        .map(|d| d.name.trim_start_matches("minecraft:").to_string())
                        .unwrap_or_default()
                };
                ((c.pos.0, c.pos.1 - EYE, c.pos.2), name)
            })
            .collect();
        self.villager_doors();
        let ids: Vec<i64> = self.mobs.keys().copied().collect();
        let crowd = self.crowd();
        let tick = self.tick;
        // Distance de simulation, comme le jeu : au-delà, les créatures restent figées
        let active = (self.cfg.tick_distance * 16) as f32;
        for id in ids {
            let Some(mut m) = self.mobs.get(&id).cloned() else {
                continue;
            };
            if let Some(t) = m.dead {
                if tick.saturating_sub(t) >= 20 {
                    self.remove_mob(id);
                }
                continue;
            }
            let near = players
                .iter()
                .any(|(p, _)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2) < active * active);
            // (son chunk pas en mémoire : elle attend, plutôt que de le faire générer sur place)
            if !near {
                continue;
            }
            // Posée sur un joueur par un plugin : elle ne pense ni ne tombe, elle le suit. Le
            // jeu l'attache au joueur (lien de passager) ; le serveur la garde à la même
            // place de son côté, ce qui la montre au bon endroit même à un jeu qui
            // n'aurait pas pris le lien.
            if let Some((owner, seat)) = m.perched.clone() {
                let host = self
                    .clients
                    .values()
                    .find(|c| {
                        c.joined
                            && c.stage == Stage::InGame
                            && c.dead.is_none()
                            && c.name
                                .as_deref()
                                .map(|n| n.eq_ignore_ascii_case(&owner))
                                .unwrap_or(false)
                    })
                    .map(|c| (c.id, c.pos, c.yaw));
                let Some((host, at, yaw)) = host else {
                    // Son joueur est parti ou mort : elle redescend et reprend sa vie. Une créature
                    // de passage, elle, disparaît : sans son porteur, elle resterait en double
                    // quand le plugin en recrée une.
                    if m.transient {
                        self.remove_mob(id);
                    } else {
                        self.unperch(id);
                    }
                    continue;
                };
                m.pos = (at.0 + seat.0, at.1 + seat.1, at.2 + seat.2);
                m.vel = (0.0, 0.0, 0.0);
                m.yaw = yaw;
                m.target = None;
                m.path.clear();
                let moved = (m.pos.0 - m.sent.0).abs()
                    + (m.pos.1 - m.sent.1).abs()
                    + (m.pos.2 - m.sent.2).abs()
                    > 0.01
                    || (m.yaw - m.sent_yaw).abs() > 3.0;
                if moved {
                    m.sent = m.pos;
                    m.sent_yaw = m.yaw;
                    let packet = bedrock::move_actor_absolute(id, m.pos, 0.0, m.yaw, m.yaw, false);
                    self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                }
                self.mobs.insert(id, m);
                // Le lien est redit chaque seconde : un joueur qui vient de la voir apparaître,
                // ou de voir apparaître son porteur, le reçoit alors
                if tick.wrapping_add(id as u64).is_multiple_of(20) {
                    self.send_perch(id, host, seat);
                }
                continue;
            }
            // Immobile : ni IA, ni gravité, ni recul. Elle reste où le plugin l'a mise (et ne
            // bouge que par `teleport`)
            if m.fixed {
                m.vel = (0.0, 0.0, 0.0);
                m.knock = 0;
                m.target = None;
                m.attack = None;
                m.panic = 0;
                m.path.clear();
                let moved = (m.pos.0 - m.sent.0).abs()
                    + (m.pos.1 - m.sent.1).abs()
                    + (m.pos.2 - m.sent.2).abs()
                    > 0.01
                    || (m.yaw - m.sent_yaw).abs() > 3.0;
                if moved {
                    m.sent = m.pos;
                    m.sent_yaw = m.yaw;
                    let packet = bedrock::move_actor_absolute(id, m.pos, 0.0, m.yaw, m.yaw, false);
                    self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                }
                self.mobs.insert(id, m);
                continue;
            }
            // Villageois endormi : il ne bouge pas de son lit jusqu'au matin
            if let Some(bed) = m.asleep {
                if self.world_time().rem_euclid(24_000) < 12_000 {
                    // Le jour se lève : debout, au pied du lit
                    m.asleep = None;
                    m.pos = m.home.unwrap_or(m.pos);
                    m.vel = (0.0, 0.0, 0.0);
                    m.sent = (f32::MAX, 0.0, 0.0);
                    m.refresh = true;
                } else {
                    self.mob_age(&mut m);
                    if m.pos != bed {
                        m.pos = bed;
                        m.vel = (0.0, 0.0, 0.0);
                        let packet = bedrock::move_actor_absolute(id, bed, 0.0, m.yaw, m.yaw, true);
                        self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                    }
                    self.mobs.insert(id, m);
                    continue;
                }
            }
            // Fin de la ruade : elle se remet sur ses quatre pattes
            if m.rearing > 0 {
                m.rearing -= 1;
                if let Some(live) = self.mobs.get_mut(&id) {
                    live.rearing = m.rearing;
                }
                if m.rearing == 0 {
                    self.mob_changed(id);
                }
            }
            if let Some(rider) = m.rider {
                // En selle : la monture suit son cavalier (ou attend le dressage)
                let had_love = m.love > 0;
                self.mob_age(&mut m);
                let tame = !m.tamed && m.tame_in > 0 && {
                    m.tame_in -= 1;
                    m.tame_in == 0
                };
                // Le serveur la déplace lui-même : cochon dirigé par la carotte sur un bâton,
                // monture sauvage qui gambade avant d'accepter son cavalier (ou de le jeter)
                let (rider_yaw, held) = self
                    .clients
                    .get(&rider)
                    .map(|c| (c.yaw, self.held_name(c)))
                    .unwrap_or((0.0, String::new()));
                let moves = if m.species.stick().is_some() && m.saddled {
                    if Some(held.as_str()) == m.species.stick() {
                        m.yaw = rider_yaw.rem_euclid(360.0);
                        let (dx, dz) = (-m.yaw.to_radians().sin(), m.yaw.to_radians().cos());
                        let base = if m.species == Species::Strider {
                            0.1
                        } else {
                            0.115
                        };
                        let speed = if m.boost > 0 { base * 2.0 } else { base };
                        m.boost = m.boost.saturating_sub(1);
                        m.vel.0 = dx * speed;
                        m.vel.2 = dz * speed;
                    } else {
                        m.vel.0 = 0.0;
                        m.vel.2 = 0.0;
                    }
                    true
                } else if m.species.mount() && !m.tamed {
                    if m.target.is_none() || self.mob_rng.below(15) == 0 {
                        let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                        m.target = Some((m.pos.0 + a.cos() * 5.0, m.pos.2 + a.sin() * 5.0));
                    }
                    if let Some((tx, tz)) = m.target {
                        let (dx, dz) = (tx - m.pos.0, tz - m.pos.2);
                        let d = (dx * dx + dz * dz).sqrt().max(0.01);
                        let speed = ground_speed(m.movement() * 1.2);
                        m.vel.0 = dx / d * speed;
                        m.vel.2 = dz / d * speed;
                        m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
                    }
                    true
                } else {
                    false
                };
                if moves
                    && self
                        .world
                        .is_ready((m.pos.0.floor() as i32) >> 4, (m.pos.2.floor() as i32) >> 4)
                {
                    self.mob_physics(&mut m);
                    self.lava_walk(&mut m);
                    let moved = (m.pos.0 - m.sent.0).abs()
                        + (m.pos.1 - m.sent.1).abs()
                        + (m.pos.2 - m.sent.2).abs()
                        > 0.01
                        || (m.yaw - m.sent_yaw).abs() > 3.0;
                    if moved {
                        m.sent = m.pos;
                        m.sent_yaw = m.yaw;
                        let packet = bedrock::move_actor_absolute(
                            m.id,
                            m.pos,
                            0.0,
                            m.yaw,
                            m.yaw,
                            m.on_ground,
                        );
                        self.send_to_viewers(m.id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                        self.mobs_dirty = true;
                    }
                }
                let love = m.love;
                self.mobs.insert(id, m);
                if had_love && love == 0 {
                    self.mob_changed(id);
                }
                if tame {
                    self.try_tame(id);
                }
                continue;
            }
            let (cx, cz) = ((m.pos.0.floor() as i32) >> 4, (m.pos.2.floor() as i32) >> 4);
            if !self.world.is_ready(cx, cz) {
                // Demandé aux fils de génération ; l'animal attend qu'il soit prêt
                self.world.prepare(cx, cz);
                continue;
            }
            // En laisse : où est celui qui la tient ? Trop loin (10 blocs), elle casse
            let leash_to = match m.leash {
                Some(Leash::Player(a)) => self
                    .clients
                    .get(&a)
                    .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2)),
                Some(Leash::Knot(_, p)) => Some((p.0 as f32 + 0.5, p.1 as f32, p.2 as f32 + 0.5)),
                None => None,
            };
            if let Some(h) = leash_to {
                if (h.0 - m.pos.0).powi(2) + (h.1 - m.pos.1).powi(2) + (h.2 - m.pos.2).powi(2)
                    > LEASH_MAX * LEASH_MAX
                {
                    self.mobs.insert(id, m);
                    self.unleash(id, true);
                    continue;
                }
            }
            let had_love = m.love > 0;
            let grew = self.mob_age(&mut m);
            let before = m.pos;
            if self.kin_tick(&mut m, &players) {
                // (déplacée par son propre code : shulker, boss, cavalier d'une autre créature…)
            } else if let Some(speed) = m.species.flies().or(m.species.swims()) {
                // Créature volante : elle se déplace dans les trois dimensions, sans pesanteur
                self.fly_think(&mut m, speed, &players);
                self.fly_physics(&mut m);
            } else {
                let hunting = m.attack.is_some();
                if m.species == Species::Armadillo && m.ident.is_none() {
                    self.armadillo_tick(&mut m, leash_to.is_some());
                }
                self.mob_think(&mut m, &players, leash_to);
                if m.species == Species::Vindicator && hunting != m.attack.is_some() {
                    m.refresh = true;
                }
                // Les corps ne se traversent pas : ceux qui se chevauchent s'écartent (sauf deux
                // amoureux, qui doivent se rejoindre)
                if !m.sitting && m.love == 0 {
                    let (px, pz) = Self::push_from(&crowd, &m);
                    m.vel.0 += px;
                    m.vel.2 += pz;
                }
                self.mob_physics(&mut m);
                self.lava_walk(&mut m);
            }
            // Chèvre arrêtée net par un bloc en pleine charge : une corne peut tomber
            if let Some((dx, dz, _)) = m.ram {
                if (m.pos.0 - before.0).abs() + (m.pos.2 - before.2).abs() < 0.01 {
                    m.ram = None;
                    self.goat_impact(&mut m, dx, dz);
                }
            }
            // Poulpe : son corps s'incline dans le sens de sa nage (comme le « xBodyRot » de
            // Java : droit à l'arrêt ou en montée, couché quand il file à l'horizontale),
            // transmis au jeu comme l'inclinaison de l'entité
            if matches!(m.species, Species::Squid | Species::GlowSquid) {
                let (dx, dy, dz) = (m.pos.0 - before.0, m.pos.1 - before.1, m.pos.2 - before.2);
                let flat = (dx * dx + dz * dz).sqrt();
                // (négatif, comme le « xBodyRot » de Java : le haut du corps part en avant, les
                // tentacules traînent derrière)
                let want = if flat + dy.abs() < 0.001 {
                    0.0
                } else {
                    -(flat.atan2(dy)).to_degrees()
                };
                m.tilt += (want - m.tilt) * 0.1;
            }
            let moved = (m.pos.0 - m.sent.0).abs()
                + (m.pos.1 - m.sent.1).abs()
                + (m.pos.2 - m.sent.2).abs()
                > 0.01
                || (m.yaw - m.sent_yaw).abs() > 3.0
                || (m.tilt - m.sent_tilt).abs() > 3.0;
            // (au-delà de 200 joueurs, une position sur trois : chacune part chez tous ceux qui
            // voient la créature, et le jeu la fait glisser de l'une à l'autre)
            if moved
                && (self.clients.len() <= 200
                    || (self.tick.wrapping_add(m.id as u64)).is_multiple_of(3))
            {
                m.sent = m.pos;
                m.sent_yaw = m.yaw;
                m.sent_tilt = m.tilt;
                let packet =
                    bedrock::move_actor_absolute(m.id, m.pos, m.tilt, m.yaw, m.yaw, m.on_ground);
                self.send_to_viewers(m.id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                // L'abeille : sa vitesse aussi, que le jeu lisse son vol et règle son
                // bourdonnement (joué par le jeu lui-même, plus fort quand elle file)
                if m.species == Species::Bee {
                    let motion = (m.pos.0 - before.0, m.pos.1 - before.1, m.pos.2 - before.2);
                    self.send_to_viewers(
                        m.id,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(m.id, motion),
                    );
                }
                self.mobs_dirty = true;
            }
            // Monture quittée en plein saut, retombée : son état est renvoyé à tous (le jeu de
            // l'ancien cavalier la laissait dans la pose du saut)
            let landed = m.airborne && m.on_ground;
            if landed {
                m.airborne = false;
                m.fall_peak = None;
            }
            let refresh = std::mem::take(&mut m.refresh);
            let love = m.love;
            self.mobs.insert(id, m);
            if grew || landed || refresh {
                self.mob_changed(id);
            }
            if landed {
                if let Some(m) = self.mobs.get(&id) {
                    let packet = bedrock::move_actor_absolute(id, m.pos, 0.0, m.yaw, m.yaw, true);
                    self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                }
                self.send_to_viewers(
                    id,
                    bedrock::ID_SET_ACTOR_MOTION,
                    &bedrock::set_actor_motion(id, (0.0, 0.0, 0.0)),
                );
            }
            if love > 0 && love % 10 == 0 {
                self.send_to_viewers(
                    id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(id, bedrock::EVENT_LOVE_PARTICLES, 0),
                );
            }
            if had_love && love == 0 {
                self.mob_changed(id); // l'envie passe
            }
            self.mob_habits(id);
        }
        // Les creepers arrivés au bout de leur mèche
        for (id, at, power, cause) in std::mem::take(&mut self.booms) {
            if self.mobs.contains_key(&id) {
                self.remove_mob(id);
                self.explode(at, power, Some(id), cause);
            }
        }
        self.breed();
        if self.tick % 40 == 7 {
            self.villager_jobs();
        }
        if self.tick % 1200 == 611 {
            self.villager_births();
        }
    }

    /// Choix de la direction : suivre la nourriture, rejoindre l'âme sœur, se promener,
    /// s'arrêter, fuir.
    pub(super) fn mob_think(
        &mut self,
        m: &mut Mob,
        players: &[((f32, f32, f32), String)],
        leash_to: Option<(f32, f32, f32)>,
    ) {
        // Warden occupé (il sort de terre, rugit, charge son onde, s'enfouit) : immobile,
        // tourné vers sa cible (voir `warden_habits`)
        if m.species == Species::Warden && m.act != WardenAct::None {
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            m.target = None;
            return;
        }
        // Piglin qui admire son lingot : immobile, puis il jette son troc devant lui
        if m.species == Species::Piglin && m.barter > 0 {
            m.barter -= 1;
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            m.target = None;
            if m.barter == 0 {
                self.piglin_barter(m);
            }
            return;
        }
        if m.knock > 0 {
            m.knock -= 1;
            m.vel.0 *= 0.7;
            m.vel.2 *= 0.7;
            return;
        }
        // Ce qu'elle fuit (« avoid_mob_type » des fiches du jeu) : l'araignée un tatou déroulé,
        // le creeper les chats, le squelette les loups, le villageois les zombies et les
        // illageois ; un peu plus vite qu'elle ne marche, et elle en oublie sa proie
        let (scares, range) = m.species.avoids();
        // (regardé un tick sur cinq : entre deux, elle garde son cap)
        if !scares.is_empty()
            && m.asleep.is_none()
            && !m.tamed
            && (self.tick + m.id as u64).is_multiple_of(5)
        {
            let near = self
                .mobs
                .values()
                .filter(|o| {
                    scares.contains(&o.species)
                        && o.dead.is_none()
                        && (o.species != Species::Armadillo || o.roll == 0)
                })
                // (un loup apprivoisé assis n'effraie pas ; un chat sauvage oui)
                .filter(|o| !(o.species == Species::Wolf && o.sitting))
                .map(|o| {
                    (
                        o.pos.0 - m.pos.0,
                        o.pos.2 - m.pos.2,
                        (o.pos.1 - m.pos.1).abs(),
                    )
                })
                .filter(|(dx, dz, dy)| dx * dx + dz * dz <= range * range && *dy <= 4.0)
                .min_by(|a, b| (a.0 * a.0 + a.1 * a.1).total_cmp(&(b.0 * b.0 + b.1 * b.1)));
            m.ext.flee = near.map(|(dx, dz, _)| {
                let d = (dx * dx + dz * dz).sqrt().max(0.01);
                (-dx / d, -dz / d)
            });
        }
        if let Some((fx, fz)) = m.ext.flee.filter(|_| !scares.is_empty()) {
            let speed = ground_speed(m.movement() * 1.2);
            m.vel.0 = fx * speed;
            m.vel.2 = fz * speed;
            m.yaw = (-fx).atan2(fz).to_degrees().rem_euclid(360.0);
            m.target = None;
            m.attack = None;
            return;
        }
        // Tatou enroulé : il ne bouge pas
        if m.roll != 0 {
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            m.target = None;
            return;
        }
        // Chèvre en plein bond : elle garde son élan
        if m.leap > 0 {
            m.leap -= 1;
            return;
        }
        // Chèvre qui charge, tête baissée, en ligne droite
        if let Some((dx, dz, left)) = m.ram {
            m.vel.0 = dx * 0.4;
            m.vel.2 = dz * 0.4;
            m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
            m.target = None;
            m.ram = (left > 0).then_some((dx, dz, left.saturating_sub(1)));
            // Un joueur sur sa route : renversé
            let hit = self
                .clients
                .iter()
                .filter(|(_, c)| c.joined && c.dead.is_none() && c.mode.takes_damage())
                .find(|(_, c)| {
                    (c.pos.0 - m.pos.0).powi(2) + (c.pos.2 - m.pos.2).powi(2) < 1.4 * 1.4
                        && (c.pos.1 - EYE - m.pos.1).abs() < 1.5
                })
                .map(|(a, c)| (*a, c.id));
            if let Some((a, pid)) = hit {
                m.ram = None;
                m.vel.0 = 0.0;
                m.vel.2 = 0.0;
                self.hurt_from(
                    &a,
                    if m.baby() { 1.0 } else { 2.0 },
                    Cause::Mob("une chèvre"),
                    m.pos,
                );
                // (un coup paré au bouclier ne repousse pas)
                if !self.hurt_blocked
                    && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
                {
                    self.send(
                        &a,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(pid, (dx * 1.2, 0.5, dz * 1.2)),
                    );
                }
            }
            return;
        }
        if m.species == Species::Goat {
            m.ram_cooldown = m.ram_cooldown.saturating_sub(1);
        }
        if m.species == Species::Llama {
            m.caravan = None;
        }
        // Chemin demandé par un plugin (`creature:pathTo`) : le point suivant du chemin, un
        // nouveau calcul s'il bute trois secondes, et l'arrêt à l'arrivée
        if let Some(dest) = m.path_dest {
            let d2 = (dest.0 - m.pos.0).powi(2) + (dest.2 - m.pos.2).powi(2);
            if m.attack.is_some() {
                m.path_dest = None;
                m.path.clear();
            } else if d2 < 0.8 * 0.8 && (dest.1 - m.pos.1).abs() < 2.5 {
                m.path_dest = None;
                m.path.clear();
                m.target = None;
                m.walk_speed = None;
            } else {
                self.villager_go(m, (dest.0, Some(dest.1), dest.2));
            }
        }
        let (stroll, panic, tempt, follow) = m.species.multipliers();
        let attr = m.movement();
        let mut speed = ground_speed(
            attr * m
                .walk_speed
                .filter(|_| m.target.is_some())
                .unwrap_or(stroll),
        );
        let mut stop_at = 0.4;
        let tempting: &[&str] = if m.species.mount() && !m.tamed {
            &[]
        } else {
            m.species.tempt()
        };
        // Loup : assis, à la poursuite d'une proie, ou sur les talons de son maître
        let wolf = if m.species == Species::Warden {
            self.warden_think(m)
        } else if let Some((damage, sight, name)) = m.hostile() {
            // (pillard d'un raid sans joueur à attaquer : villageois, golems, ou le village)
            self.hostile_think(m, damage, sight, name)
                .or_else(|| self.raider_think(m))
        } else if m.species.pet() || !m.species.hunts().0.is_empty() {
            self.wolf_think(m)
        } else if m.species == Species::IronGolem {
            self.golem_think(m)
        } else {
            None
        };
        // Villageois : ce que l'heure lui dicte (sauf en pleine fuite)
        let villager = if m.species == Species::Villager && m.panic == 0 {
            self.villager_think(m)
        } else {
            None
        };
        let near_player = |p: &(f32, f32, f32), r: f32| {
            (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2) < r * r && (p.1 - m.pos.1).abs() < 4.0
        };
        // Lapin : fuit le joueur qui ne lui tend pas sa nourriture (à moins de 8 blocs)
        let scary = if m.species == Species::Rabbit || (m.species == Species::Cat && !m.tamed) {
            // (jamais un joueur en créatif ou spectateur, comme dans le jeu)
            let harmless: Vec<(f32, f32, f32)> = self
                .clients
                .values()
                .filter(|c| c.joined && !c.mode.takes_damage())
                .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
                .collect();
            players
                .iter()
                .filter(|(p, held)| {
                    near_player(p, 8.0)
                        && !tempting.contains(&held.as_str())
                        && !harmless.contains(p)
                })
                .map(|(p, _)| *p)
                .min_by(|a, b| {
                    let d = |p: &(f32, f32, f32)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
                    d(a).total_cmp(&d(b))
                })
        } else {
            None
        };
        // Familier d'un plugin : sur les talons de son joueur, et de retour près de lui s'il
        // est distancé
        let led = m.leader.as_deref().and_then(|l| {
            self.clients
                .values()
                .find(|c| {
                    c.joined
                        && c.dead.is_none()
                        && c.name
                            .as_deref()
                            .map(|n| n.eq_ignore_ascii_case(l))
                            .unwrap_or(false)
                })
                .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
        });
        if let Some(p) = led {
            let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
            if d2 > 24.0 * 24.0 || (p.1 - m.pos.1).abs() > 10.0 {
                m.pos = (p.0 + 1.0, p.1, p.2 + 1.0);
                m.vel = (0.0, 0.0, 0.0);
                m.sent = (f32::MAX, 0.0, 0.0);
                m.target = None;
                m.path.clear();
            } else if d2 > 3.0 * 3.0 {
                m.target = Some((p.0, p.2));
                stop_at = 2.5;
                speed = ground_speed(attr * 1.3);
            } else {
                m.target = None;
            }
        } else if let Some(h) = leash_to
            .filter(|h| (h.0 - m.pos.0).powi(2) + (h.2 - m.pos.2).powi(2) > LEASH_SOFT * LEASH_SOFT)
        {
            // En laisse, trop loin de celui qui la tient : elle le rejoint (tirée fort au-delà
            // de 6 blocs)
            let d = ((h.0 - m.pos.0).powi(2) + (h.2 - m.pos.2).powi(2)).sqrt();
            m.target = Some((h.0, h.2));
            stop_at = LEASH_SOFT - 1.0;
            speed = if d > LEASH_HARD {
                (ground_speed(attr * panic) + (d - LEASH_HARD) * 0.1).min(0.6)
            } else {
                ground_speed(attr * tempt)
            };
        } else if let Some((s, stop)) = wolf {
            speed = s;
            stop_at = stop;
        } else if m.panic > 0 {
            m.panic -= 1;
            speed = ground_speed(attr * panic);
            m.errand = None;
            m.path.clear();
            // En fuite : une nouvelle direction de temps en temps
            if m.target.is_none() || self.mob_rng.below(20) == 0 {
                let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                m.target = Some((m.pos.0 + a.cos() * 8.0, m.pos.2 + a.sin() * 8.0));
            }
        } else if let Some((s, stop)) = villager {
            speed = s;
            stop_at = stop;
        } else if let Some(p) = scary {
            let (dx, dz) = (m.pos.0 - p.0, m.pos.2 - p.2);
            let d = (dx * dx + dz * dz).sqrt().max(0.1);
            m.target = Some((m.pos.0 + dx / d * 6.0, m.pos.2 + dz / d * 6.0));
            // Au pas de course quand on s'approche (règles du jeu : 1,5 puis 1,8)
            speed = ground_speed(attr * if d < 4.0 { 1.8 } else { 1.5 });
        } else if let Some(partner) = self.partner_of(m) {
            // Amoureux : rejoint l'autre
            m.target = Some(partner);
            stop_at = 0.8;
            speed = ground_speed(attr);
        } else if let Some(p) = players
            .iter()
            .filter(|(_, held)| tempting.contains(&held.as_str()))
            .map(|(p, _)| *p)
            .find(|p| near_player(p, 10.0))
        {
            // Attiré par sa nourriture : suit le joueur, s'arrête à deux pas
            m.target = Some((p.0, p.2));
            stop_at = 2.5;
            speed = ground_speed(attr * tempt);
        } else if let Some(parent) = self.parent_of(m) {
            // Petit : suit un adulte de son espèce
            m.target = Some(parent);
            stop_at = 2.5;
            speed = ground_speed(attr * follow);
        } else if let Some((a, left)) = m.angry {
            // Lama en colère : il fait face à celui qui l'a frappé et lui crache dessus
            m.angry = (left > 1).then_some((a, left - 1));
            m.target = None;
            if let Some(p) = self
                .clients
                .get(&a)
                .filter(|c| c.dead.is_none())
                .map(|c| c.pos)
            {
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
                if d2 < 10.0 * 10.0 && left == 1 {
                    self.spit(m, a);
                }
            }
        } else if m.species == Species::Goat && m.ram_cooldown == 0 && !m.baby() {
            // Chèvre : de temps en temps, elle fonce sur un joueur à 4 à 7 blocs
            let target = self
                .clients
                .values()
                .filter(|c| c.joined && c.dead.is_none() && c.mode.takes_damage())
                .map(|c| c.pos)
                .find(|p| {
                    let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
                    (16.0..49.0).contains(&d2) && (p.1 - EYE - m.pos.1).abs() < 2.0
                });
            // Hurleuse : bien plus souvent
            m.ram_cooldown = if m.variant == 1 {
                100 + self.mob_rng.below(200)
            } else {
                600 + self.mob_rng.below(5400)
            };
            if let Some(p) = target {
                let (dx, dz) = (p.0 - m.pos.0, p.2 - m.pos.2);
                let d = (dx * dx + dz * dz).sqrt().max(0.1);
                m.ram = Some((dx / d, dz / d, 30));
            }
        } else if let Some(leader) = (m.species == Species::Llama && m.leash.is_none())
            .then(|| self.caravan_leader(m))
            .flatten()
        {
            // Lama : suit en file celui de devant (caravane derrière un lama tenu en laisse)
            m.caravan = Some(leader.0);
            m.target = Some((leader.1, leader.2));
            stop_at = 2.5;
            speed = ground_speed(attr * 2.1);
        } else if let Some(g) = m.garden {
            // Lapin : va grignoter un plant de carottes
            m.target = Some((g.0 as f32 + 0.5, g.2 as f32 + 0.5));
            stop_at = 0.6;
            speed = ground_speed(attr);
        } else if m.species == Species::Goat
            && m.target.is_none()
            && m.on_ground
            && self.mob_rng.below(600) == 0
        {
            // Chèvre : bondit sur un bloc plus haut ou plus bas
            if let Some((dx, dy, dz)) = self.leap_spot(m) {
                const T: f32 = 12.0;
                m.vel = (dx / T, (dy + 0.5 * 0.08 * T * T) / T, dz / T);
                m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
                m.on_ground = false;
                m.leap = T as u32;
                return;
            }
        } else if m.target.is_none() && self.mob_rng.below(120) == 0 {
            // Promenade, en évitant l'eau
            let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
            let d = 2.0 + self.mob_rng.unit() as f32 * 8.0;
            let mut t = (m.pos.0 + a.cos() * d, m.pos.2 + a.sin() * d);
            // Villageois : une fois sur trois, il va passer la porte la plus proche (pour
            // sortir de chez lui, ou y rentrer)
            m.errand = None;
            if m.species == Species::Villager && self.mob_rng.below(3) == 0 {
                if let Some((_, beyond)) = self.door_errand(m) {
                    // (par un chemin calculé : droit vers la porte, il butait contre le mur
                    // d'à côté et y restait)
                    if let Some(mut path) = self.villager_path(m.pos, (beyond.0, None, beyond.1)) {
                        path.reverse();
                        if let Some(first) = path.pop() {
                            t = first;
                            m.path = path;
                            m.path_ticks = 0;
                        }
                    }
                }
            }
            // Villageois : il reste dans son village (retour vers chez lui au-delà de 24 blocs)
            if let Some(h) = m
                .home
                .filter(|h| (t.0 - h.0).powi(2) + (t.1 - h.2).powi(2) > 24.0 * 24.0)
            {
                let (dx, dz) = (h.0 - m.pos.0, h.2 - m.pos.2);
                let len = (dx * dx + dz * dz).sqrt().max(0.1);
                t = (
                    m.pos.0 + dx / len * d.min(len),
                    m.pos.2 + dz / len * d.min(len),
                );
            }
            if !self.mob_water(t.0, m.pos.1 - 0.5, t.1) && !self.mob_water(t.0, m.pos.1 + 0.2, t.1)
            {
                m.target = Some(t);
            }
        } else if m.target.is_none() && self.mob_rng.below(50) == 0 {
            // Regarde un joueur proche de temps en temps (2 chances sur 100 par tick, 6 blocs)
            if let Some(p) = players
                .iter()
                .map(|(p, _)| *p)
                .find(|p| near_player(p, 6.0))
            {
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
            }
        }
        match m.target {
            Some((tx, tz)) => {
                let (dx, dz) = (tx - m.pos.0, tz - m.pos.2);
                let d = (dx * dx + dz * dz).sqrt();
                // Orientation du jeu : 0 vers le sud (+z), 90 vers l'ouest (-x)
                let want = (-dx).atan2(dz).to_degrees();
                let diff = (want - m.yaw + 540.0).rem_euclid(360.0) - 180.0;
                m.yaw = (m.yaw + diff.clamp(-20.0, 20.0)).rem_euclid(360.0);
                if d < stop_at {
                    if stop_at <= 0.4 {
                        // (porte atteinte : il continue de l'autre côté)
                        m.target = m.errand.take();
                    }
                    m.vel.0 = 0.0;
                    m.vel.2 = 0.0;
                } else {
                    m.vel.0 = dx / d * speed;
                    m.vel.2 = dz / d * speed;
                }
            }
            None => {
                m.vel.0 = 0.0;
                m.vel.2 = 0.0;
            }
        }
    }

    /// Le même chemin pour une créature haute de `tall` blocs (le warden : 3).
    pub(super) fn walk_path(
        &self,
        from: (f32, f32, f32),
        dest: (f32, Option<f32>, f32),
        tall: i32,
    ) -> Option<Vec<(f32, f32)>> {
        use std::cmp::Reverse;
        use std::collections::{BinaryHeap, HashMap};
        let (sx, sz) = (from.0.floor() as i32, from.2.floor() as i32);
        // (debout sur une dalle ou un chemin de terre : la case du dessus)
        let sy = [
            from.1.floor() as i32,
            from.1.floor() as i32 + 1,
            from.1.floor() as i32 - 1,
        ]
        .into_iter()
        .find(|y| self.stands(sx, *y, sz, tall))?;
        let (gx, gz) = (dest.0.floor() as i32, dest.2.floor() as i32);
        let gy = dest.1.map(|y| y.floor() as i32);
        let arrived = |x: i32, y: i32, z: i32| {
            (x - gx).abs() <= 1
                && (z - gz).abs() <= 1
                && gy.map(|g| (y - g).abs() <= 1).unwrap_or(true)
        };
        let guess = |x: i32, y: i32, z: i32| {
            (x - gx).abs() + (z - gz).abs() + gy.map(|g| (y - g).abs()).unwrap_or(0)
        };
        let start = (sx, sy, sz);
        let mut open = BinaryHeap::new();
        let mut cost: HashMap<(i32, i32, i32), i32> = HashMap::new();
        let mut came: HashMap<(i32, i32, i32), (i32, i32, i32)> = HashMap::new();
        open.push(Reverse((guess(sx, sy, sz), 0, start)));
        cost.insert(start, 0);
        // Chemin jusqu'à une case (de la case après le départ jusqu'à elle)
        let trace = |came: &HashMap<(i32, i32, i32), (i32, i32, i32)>, at: (i32, i32, i32)| {
            let mut cells = vec![at];
            let mut cur = at;
            while let Some(prev) = came.get(&cur) {
                cells.push(*prev);
                cur = *prev;
            }
            cells.reverse();
            // (la case de départ n'est pas un point à viser)
            cells
                .into_iter()
                .skip(1)
                .map(|c| (c.0 as f32 + 0.5, c.2 as f32 + 0.5))
                .collect::<Vec<_>>()
        };
        // Comme dans le jeu, une destination hors d'atteinte (trop loin, dans un mur, fermée)
        // donne le chemin vers la case explorée la plus proche d'elle, s'il en rapproche : la
        // créature avance au mieux, et un nouveau calcul repart de là.
        let mut best = (guess(sx, sy, sz), start);
        let partial = |came: &HashMap<(i32, i32, i32), (i32, i32, i32)>,
                       best: (i32, (i32, i32, i32))| {
            (best.1 != start)
                .then(|| trace(came, best.1))
                .filter(|p| !p.is_empty())
        };
        let mut explored = 0;
        while let Some(Reverse((_, g, at))) = open.pop() {
            if cost.get(&at).map(|c| g > *c).unwrap_or(false) {
                continue;
            }
            if arrived(at.0, at.1, at.2) {
                return Some(trace(&came, at));
            }
            let h = guess(at.0, at.1, at.2);
            if h < best.0 {
                best = (h, at);
            }
            explored += 1;
            if explored > 1500 {
                return partial(&came, best);
            }
            let (x, y, z) = at;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (x + dx, z + dz);
                if (nx - sx).abs() > 40 || (nz - sz).abs() > 40 {
                    continue;
                }
                // De plain-pied, une marche à monter (la tête doit passer), ou une descente
                let step = [0, 1, -1, -2, -3].into_iter().find(|dy| {
                    let ny = y + dy;
                    self.stands(nx, ny, nz, tall)
                        && match *dy {
                            1 => self.mob_pass(true, x, y + tall, z),
                            d if d < 0 => {
                                (ny + tall..=y + tall - 1).all(|h| self.mob_pass(true, nx, h, nz))
                            }
                            _ => true,
                        }
                });
                let Some(dy) = step else { continue };
                let next = (nx, y + dy, nz);
                // (une porte coûte un peu plus : il préfère un passage ouvert)
                let g2 = g + 1 + dy.abs() + self.wood_door(nx, y + dy, nz) as i32;
                if cost.get(&next).map(|c| g2 < *c).unwrap_or(true) {
                    cost.insert(next, g2);
                    came.insert(next, at);
                    open.push(Reverse((g2 + guess(next.0, next.1, next.2), g2, next)));
                }
            }
        }
        partial(&came, best)
    }

    /// Les créatures et les joueurs, rangés par cases de deux blocs : qui pousse qui.
    pub(in crate::server) fn crowd(
        &self,
    ) -> HashMap<(i32, i32), Vec<(i64, (f32, f32, f32), f32, f32)>> {
        let mut grid: HashMap<(i32, i32), Vec<(i64, (f32, f32, f32), f32, f32)>> = HashMap::new();
        let cell = |p: (f32, f32, f32)| ((p.0 / 2.0).floor() as i32, (p.2 / 2.0).floor() as i32);
        for m in self
            .mobs
            .values()
            .filter(|m| m.dead.is_none() && m.asleep.is_none())
        {
            let (w, h) = m.size();
            grid.entry(cell(m.pos))
                .or_default()
                .push((m.id, m.pos, w, h));
        }
        for c in self.clients.values().filter(|c| {
            c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
        }) {
            let feet = (c.pos.0, c.pos.1 - EYE, c.pos.2);
            grid.entry(cell(feet))
                .or_default()
                // (couché par un plugin, setSwimPose : la zone d'un nageur, comme celle vue par le jeu)
                .push((c.id, feet, 0.6 * c.scale, c.body_height() * c.scale));
        }
        grid
    }

    /// Poussée reçue des corps qui chevauchent celui-ci : ils s'écartent doucement, comme
    /// dans le jeu, au lieu de se traverser.
    pub(super) fn push_from(
        grid: &HashMap<(i32, i32), Vec<(i64, (f32, f32, f32), f32, f32)>>,
        m: &Mob,
    ) -> (f32, f32) {
        let (w, h) = m.size();
        let (cx, cz) = (
            (m.pos.0 / 2.0).floor() as i32,
            (m.pos.2 / 2.0).floor() as i32,
        );
        let mut push = (0.0f32, 0.0f32);
        for dx in -1..=1 {
            for dz in -1..=1 {
                let Some(list) = grid.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for (id, p, ow, oh) in list {
                    if *id == m.id || p.1 >= m.pos.1 + h || m.pos.1 >= p.1 + oh {
                        continue;
                    }
                    let room = (w + ow) / 2.0 * 0.9;
                    let (ax, az) = (m.pos.0 - p.0, m.pos.2 - p.2);
                    let d = (ax * ax + az * az).sqrt();
                    if d >= room {
                        continue;
                    }
                    // (exactement au même endroit : chacun part de son côté, d'après son numéro)
                    let (ux, uz) = if d < 0.01 {
                        if m.id > *id {
                            (1.0, 0.3)
                        } else {
                            (-1.0, -0.3)
                        }
                    } else {
                        (ax / d, az / d)
                    };
                    let force = (1.0 - d / room) * 0.06;
                    push.0 += ux * force;
                    push.1 += uz * force;
                }
            }
        }
        (push.0.clamp(-0.1, 0.1), push.1.clamp(-0.1, 0.1))
    }

    /// Gravité, nage et collisions avec les blocs (marches d'un bloc sautées, vide évité).
    pub(super) fn mob_physics(&mut self, m: &mut Mob) {
        // Un villageois passe les portes en bois (il les ouvre devant lui)
        let doors = m.species == Species::Villager;
        let (w, h) = m.size();
        let half = w / 2.0;
        let in_water = self.mob_water(m.pos.0, m.pos.1 + 0.2, m.pos.2);
        // Au sol en début de tick (le bond du lapin ne compte pas : il peut aussi gravir une marche)
        let grounded = m.on_ground;
        if m.attack.is_none() {
            m.door = 0;
        }
        // Vertical
        // Flottaison : le corps reste dans l'eau, la tête dehors (un peu plus de la moitié de la
        // hauteur sous la surface). Avant, seules les pattes trempaient : la créature semblait
        // marcher sur l'eau.
        let sinks = m.species.sinks();
        let deep = in_water && self.mob_water(m.pos.0, m.pos.1 + (h * 0.55).max(0.25), m.pos.2);
        // Le noyé vit au fond, mais il nage : il remonte vers un joueur qu'il poursuit plus haut
        let rises = m.species == Species::Drowned
            && match m.attack {
                Some(Prey::Player(a)) => self
                    .clients
                    .get(&a)
                    .map(|c| c.pos.1 - crate::player::EYE_HEIGHT > m.pos.1 + 0.5)
                    .unwrap_or(false),
                _ => false,
            };
        if in_water && sinks && rises {
            m.vel.1 = if deep {
                (m.vel.1 + 0.03).min(0.08)
            } else {
                m.vel.1.min(0.0)
            };
        } else if in_water && sinks {
            // (zombies et squelettes ne nagent pas : ils coulent et marchent au fond ; un saut
            // sous l'eau y retombe vite)
            m.vel.1 = (m.vel.1 - 0.06).max(-0.12);
        } else if deep {
            m.vel.1 = (m.vel.1 + 0.02).min(0.06);
        } else if in_water {
            m.vel.1 = (m.vel.1 - 0.02).max(-0.03);
        } else {
            m.vel.1 = (m.vel.1 - 0.08) * 0.98;
            if m.species == Species::Chicken && !m.on_ground {
                m.vel.1 = m.vel.1.max(-0.1); // les poules battent des ailes
            }
        }
        // Colonne de bulles : elle pousse vers la surface (sable des âmes) ou tire vers le fond
        // (magma), plus fort au sommet de la colonne, comme dans le jeu
        let column = self.bubble_drag(self.mob_get(
            m.pos.0.floor() as i32,
            (m.pos.1 + 0.2).floor() as i32,
            m.pos.2.floor() as i32,
        ));
        if let Some(down) = column {
            let surface = !self.mob_water(m.pos.0, m.pos.1 + 1.2, m.pos.2);
            m.vel.1 = crate::entity::item_physics::bubble_push(m.vel.1, down, surface);
            m.on_ground = false;
        }
        // Le slime n'avance qu'en sautant : au sol il attend, puis bondit vers là où il va
        // (toutes les demi-secondes en poursuite, toutes les secondes et demie sinon)
        if m.species.cube() && m.on_ground && !in_water {
            let every = if m.attack.is_some() { 10 } else { 30 };
            if (m.vel.0 != 0.0 || m.vel.2 != 0.0) && (self.tick + m.id as u64).is_multiple_of(every)
            {
                // (le cube de magma bondit plus haut)
                m.vel.1 = if m.species == Species::MagmaCube {
                    0.42 + 0.1 * m.variant.clamp(1, 4) as f32
                } else {
                    0.42
                };
                m.on_ground = false;
                // (son bruit mouillé, grave pour un gros, aigu pour un petit)
                let sound = if m.variant > 1 {
                    "squish.big"
                } else {
                    "squish.small"
                };
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound(sound, m.pos, m.species.id(), false, m.id),
                );
            } else {
                m.vel.0 = 0.0;
                m.vel.2 = 0.0;
            }
        }
        // Le lapin avance par bonds
        if m.species == Species::Rabbit
            && m.on_ground
            && (m.vel.0 != 0.0 || m.vel.2 != 0.0)
            && !in_water
        {
            m.vel.1 = 0.3;
            m.on_ground = false;
        }
        // Le bloc occupé par un point du corps est-il libre ?
        let body_free = |s: &Self, x: f32, y: f32, z: f32| -> bool {
            let mut yy = y;
            while yy < y + h {
                if !s.mob_pass(doors, x.floor() as i32, yy.floor() as i32, z.floor() as i32) {
                    return false;
                }
                yy += 1.0;
            }
            s.mob_pass(
                doors,
                x.floor() as i32,
                (y + h - 0.01).floor() as i32,
                z.floor() as i32,
            )
        };
        // Le corps a une largeur, comme dans le jeu : son bord avant est testé sur toute sa
        // largeur (les deux coins et le milieu), pas seulement en son centre — sinon la moitié
        // du corps passait dans le bloc d'à côté.
        let reach = (half - 0.02).max(0.0);
        let side = [-reach, 0.0, reach];
        let front_free = |s: &Self, axis: usize, ex: f32, y: f32, ez: f32, wide: bool| -> bool {
            side.iter().filter(|o| wide || **o == 0.0).all(|o| {
                if axis == 0 {
                    body_free(s, ex, y, ez + o)
                } else {
                    body_free(s, ex + o, y, ez)
                }
            })
        };
        // Horizontal, axe par axe : le bord du corps dans le sens du déplacement
        for axis in 0..2 {
            let v = if axis == 0 { m.vel.0 } else { m.vel.2 };
            if v == 0.0 {
                continue;
            }
            let edge = v.signum() * half;
            let (nx, nz) = if axis == 0 {
                (m.pos.0 + v, m.pos.2)
            } else {
                (m.pos.0, m.pos.2 + v)
            };
            let (ex, ez) = if axis == 0 {
                (nx + edge, nz)
            } else {
                (nx, nz + edge)
            };
            // (déjà à moitié dans un bloc — ancienne sauvegarde, bloc posé contre elle : seul le
            // centre compte, le temps qu'elle s'en dégage)
            let wide = side.iter().all(|o| {
                if axis == 0 {
                    body_free(self, m.pos.0, m.pos.1 + 0.01, m.pos.2 + o)
                } else {
                    body_free(self, m.pos.0 + o, m.pos.1 + 0.01, m.pos.2)
                }
            });
            let ok = front_free(self, axis, ex, m.pos.1 + 0.01, ez, wide);
            if ok {
                // Pas de chute de plus de 3 blocs (sauf en fuite ou dans l'eau)
                let ground_below = (1..=4).any(|d| {
                    !self.mob_pass(
                        doors,
                        ex.floor() as i32,
                        m.pos.1.floor() as i32 - d,
                        ez.floor() as i32,
                    )
                });
                if !ground_below && m.panic == 0 && m.knock == 0 && !in_water {
                    m.target = None;
                    continue;
                }
                if axis == 0 {
                    m.pos.0 = nx;
                } else {
                    m.pos.2 = nz;
                }
            } else if m.attack.is_some()
                && m.species.breaks_doors()
                && self.cfg.mob_griefing
                && (0..2).any(|dy| {
                    self.wood_door(
                        ex.floor() as i32,
                        m.pos.1.floor() as i32 + dy,
                        ez.floor() as i32,
                    )
                })
            {
                // Une porte en bois entre lui et sa proie : il la frappe, et elle cède au bout de
                // douze secondes (comme dans le jeu en difficile)
                m.door += 1;
                let door = (ex.floor() as i32, m.pos.1.floor() as i32, ez.floor() as i32);
                let centre = (
                    door.0 as f32 + 0.5,
                    door.1 as f32 + 1.0,
                    door.2 as f32 + 0.5,
                );
                if m.door % 20 == 1 {
                    self.send_to_viewers(
                        m.id,
                        bedrock::ID_ACTOR_EVENT,
                        &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
                    );
                }
                if m.door >= 240 {
                    m.door = 0;
                    for y in door.1 - 1..=door.1 + 2 {
                        if self.wood_door(door.0, y, door.2) {
                            let state = self.world.get(door.0, y, door.2);
                            self.send_near(
                                centre,
                                bedrock::ID_LEVEL_EVENT,
                                &bedrock::level_event(
                                    bedrock::LEVEL_EVENT_DESTROY,
                                    (door.0 as f32 + 0.5, y as f32 + 0.5, door.2 as f32 + 0.5),
                                    state as i32,
                                ),
                            );
                            self.change_block((door.0, y, door.2), self.world.air);
                        }
                    }
                }
            } else if m.species.climbs() && m.attack.is_some() && !in_water {
                // Araignée à la poursuite d'un joueur : le mur ne l'arrête pas, elle l'escalade
                m.vel.1 = 0.2;
                m.on_ground = false;
            } else if grounded
                && !self.no_step(ex.floor() as i32, m.pos.1.floor() as i32, ez.floor() as i32)
                && front_free(self, axis, ex, m.pos.1.floor() + 1.01, ez, wide)
            {
                // Marche d'un bloc : saute
                m.vel.1 = m.vel.1.max(0.42);
                m.on_ground = false;
            } else if !sinks
                && (in_water || self.mob_water(m.pos.0, m.pos.1, m.pos.2))
                && body_free(self, ex, m.pos.1.floor() + 1.01, ez)
            {
                // Contre la berge, les pieds dans l'eau : un élan pour se hisser dessus. En
                // flottant seulement, ses pieds restaient juste sous le bord et elle y
                // butait sans fin.
                m.vel.1 = m.vel.1.max(0.3);
                m.on_ground = false;
            } else if !grounded && m.vel.1 > -0.3 && body_free(self, ex, m.pos.1.floor() + 1.01, ez)
            {
                // En plein saut vers la marche : il continue de monter, sans changer d'idée
            } else if in_water && !sinks {
                m.vel.1 = 0.1; // sort de l'eau en grimpant au bord
            } else {
                m.target = None;
            }
        }
        // Vertical : atterrissage et plafond
        let ny = m.pos.1 + m.vel.1;
        if m.vel.1 <= 0.0 {
            let feet = ny.floor() as i32;
            // Elle se pose dès qu'une partie de son corps a un bloc dessous (le bord d'une
            // marche la porte, comme dans le jeu). Un coin déjà pris dans un mur ne compte pas.
            let body_y = m.pos.1.floor() as i32;
            let held = side.iter().any(|ox| {
                side.iter().any(|oz| {
                    let (cx, cz) = ((m.pos.0 + ox).floor() as i32, (m.pos.2 + oz).floor() as i32);
                    (feet == body_y || self.mob_pass(doors, cx, body_y, cz))
                        && !self.mob_pass(doors, cx, feet, cz)
                })
            });
            let centre =
                !self.mob_pass(doors, m.pos.0.floor() as i32, feet, m.pos.2.floor() as i32);
            // (dans l'eau aussi, le fond porte : celui qui coule y marche, celui qui flotte en eau
            // peu profonde y a pied)
            if centre || (held && feet < body_y && !in_water) {
                m.pos.1 = (feet + 1) as f32;
                m.vel.1 = 0.0;
                m.on_ground = true;
            } else {
                m.pos.1 = ny;
                m.on_ground = false;
            }
        } else if self.mob_pass(
            doors,
            m.pos.0.floor() as i32,
            (ny + h).floor() as i32,
            m.pos.2.floor() as i32,
        ) {
            m.pos.1 = ny;
            m.on_ground = false;
        } else {
            m.vel.1 = 0.0;
        }
        // Sur un lit ou une dalle basse : les pieds sont posés à sa hauteur, pas dans le bloc ni
        // un demi-bloc au-dessus
        {
            let (cx, cy, cz) = (
                m.pos.0.floor() as i32,
                (m.pos.1 + 0.001).floor() as i32,
                m.pos.2.floor() as i32,
            );
            if let Some(top) = self.low_top(self.mob_get(cx, cy, cz)) {
                if m.pos.1 < cy as f32 + top && m.vel.1 <= 0.0 {
                    m.pos.1 = cy as f32 + top;
                    m.vel.1 = 0.0;
                    m.on_ground = true;
                }
            }
        }
        // Coincé dans un bloc (bloc posé dessus) : remonte
        if !self.mob_pass(
            doors,
            m.pos.0.floor() as i32,
            m.pos.1.floor() as i32,
            m.pos.2.floor() as i32,
        ) {
            m.pos.1 = m.pos.1.floor() + 1.0;
            m.vel.1 = 0.0;
        }
        if m.pos.1 < crate::world::MIN_Y as f32 - 16.0 {
            m.health = 0.0;
            m.dead = Some(self.tick);
        }
    }

    /// Coup porté par un joueur à une créature. Vrai si la cible est une créature.
    /// Dégâts de chute d'une monture : vie retirée, sans recul ni fuite (son cavalier la mène).
    pub(in crate::server) fn fall_hurt_mob(&mut self, id: i64, damage: f32) {
        let tick = self.tick;
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        if m.dead.is_some() {
            return;
        }
        m.hurt_tick = tick;
        m.health -= damage;
        let dead = m.health <= 0.0;
        let rider = m.rider;
        if dead {
            m.dead = Some(tick);
        }
        self.mobs_dirty = true;
        self.send_to_viewers(
            id,
            bedrock::ID_ACTOR_EVENT,
            &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
        );
        if dead {
            if let Some(r) = rider {
                self.dismount(&r);
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_DEATH, 0),
            );
            self.mob_died(id, None);
            self.mob_loot(id);
        }
    }

    /// CreatureTickEvent : une fois par seconde, les créatures de plugin qui ont un `onTick`
    /// (256 au plus), pour que le plugin décide de ce qu'elles font.
    pub(super) fn plugin_creature_think(&mut self) {
        if !self.plugins.listens("CreatureTickEvent") {
            return;
        }
        let ids: Vec<i64> = self
            .mobs
            .iter()
            .filter(|(_, m)| {
                m.dead.is_none()
                    && m.custom
                        .and_then(crate::entity::custom::get)
                        .map(|d| d.think)
                        .unwrap_or(false)
            })
            .map(|(id, _)| *id)
            .take(256)
            .collect();
        if ids.is_empty() {
            return;
        }
        let list = ids.iter().map(|id| self.mob_json(*id)).collect();
        self.fire(
            "CreatureTickEvent",
            vec![
                ("entities", Json::Arr(list)),
                ("world", Json::Str(self.realm.clone())),
            ],
        );
    }
}
