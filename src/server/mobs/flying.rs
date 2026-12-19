//! Les créatures qui volent ou nagent : direction, dérive, physique dans l'air et l'eau.

use super::*;

impl Server {
    /// Créature volante : où elle veut aller, et sur qui elle tire ou fond.
    ///
    /// - le **blaze** reste à hauteur d'homme, à quelques blocs de sa proie, et tire ;
    /// - le **ghast** se tient haut et loin, et crache des boules de feu qui explosent ;
    /// - le **phantom** tourne au-dessus de sa proie, fond sur elle, mord et remonte.
    pub(super) fn fly_think(
        &mut self,
        m: &mut Mob,
        speed: f32,
        players: &[((f32, f32, f32), String)],
    ) {
        m.bite_in = m.bite_in.saturating_sub(1);
        // Frappée : elle garde un instant l'élan du coup
        if m.knock > 0 {
            m.knock -= 1;
            m.vel = (m.vel.0 * 0.8, m.vel.1 * 0.8, m.vel.2 * 0.8);
            return;
        }
        // Gardiens : leur rayon (voir `kin.rs`)
        if matches!(m.species, Species::Guardian | Species::ElderGuardian) {
            return self.guardian_think(m, speed, players);
        }
        // Abeille qui a piqué : elle a perdu son dard, et meurt peu après
        if m.species == Species::Bee && m.barter > 0 {
            m.barter -= 1;
            m.attack = None;
            if m.barter == 0 {
                self.thorned.push((m.id, 1.0e6));
            }
        }
        let Some((damage, sight, name)) = m.hostile() else {
            self.drift(m, speed, players);
            return;
        };
        let (_, height) = m.size();
        let centre = (m.pos.0, m.pos.1 + height / 2.0, m.pos.2);
        let dist2 = |p: (f32, f32, f32)| {
            (p.0 - centre.0).powi(2) + (p.1 - centre.1).powi(2) + (p.2 - centre.2).powi(2)
        };
        let fair = |c: &Client| c.joined && c.dead.is_none() && c.mode.takes_damage();
        let chest = |c: &Client| (c.pos.0, c.pos.1 - EYE + 0.9, c.pos.2);
        let mut prey = match m.attack {
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| fair(c))
                .map(|c| (a, c.id, chest(c))),
            _ => None,
        }
        .filter(|(_, _, p)| dist2(*p) < (sight * 1.5).powi(2));
        if m.attack.is_some() && prey.is_none() {
            m.attack = None;
        }
        if prey.is_none() && !m.species.neutral() && self.mob_rng.below(8) == 0 {
            prey = self
                .clients
                .iter()
                .filter(|(_, c)| fair(c) && dist2(chest(c)) < sight * sight)
                .min_by(|a, b| dist2(chest(a.1)).total_cmp(&dist2(chest(b.1))))
                .map(|(a, c)| (*a, c.id, chest(c)));
            if let Some((a, _, _)) = prey {
                m.attack = Some(Prey::Player(a));
            }
        }
        // Neutre sans adversaire (abeille, dauphin) : il vit sa vie de créature paisible
        if prey.is_none() && m.species.neutral() {
            self.drift(m, speed, players);
            return;
        }
        let swimmer = m.species.swims().is_some();
        // Où aller, et à quelle allure
        let (goal, pace) = match prey {
            None => {
                // Sans proie : elle flâne, à sa hauteur de croisière au-dessus du sol
                (m.anchor_y, m.dive) = (0.0, 0);
                if m.target.is_none() || self.mob_rng.below(100) == 0 {
                    let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                    m.target = Some((m.pos.0 + a.cos() * 12.0, m.pos.2 + a.sin() * 12.0));
                }
                let (tx, tz) = m.target.unwrap_or((m.pos.0, m.pos.2));
                let cruise = match m.species {
                    Species::Ghast => 14.0,
                    Species::Phantom => 18.0,
                    _ => 1.5,
                };
                ((tx, self.ground_under(m.pos) + cruise, tz), 0.5)
            }
            Some((a, pid, p)) => {
                let flat = ((p.0 - centre.0).powi(2) + (p.2 - centre.2).powi(2))
                    .sqrt()
                    .max(0.01);
                let away = ((centre.0 - p.0) / flat, (centre.2 - p.2) / flat);
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                if m.species == Species::Phantom {
                    // Comme dans le jeu : il tourne autour d'un point fixé au-dessus de l'endroit
                    // où était sa proie, pas autour d'elle. Ce point n'est repris qu'après chaque
                    // piqué : qui court sort du cercle.
                    let pause = |s: &mut Self| 200 + s.mob_rng.below(200);
                    if m.anchor_y == 0.0 {
                        m.target = Some((p.0, p.2));
                        m.anchor_y = p.1 + 20.0 + self.mob_rng.below(21) as f32;
                        m.bite_in = pause(self) as _;
                    }
                    if m.bite_in == 0 {
                        // Il fond sur sa proie ; au contact il mord, et s'il la manque trop
                        // longtemps il renonce. Dans les deux cas il remonte tourner.
                        m.dive += 1;
                        let bitten = dist2(p) < 1.3 * 1.3;
                        if bitten {
                            self.hurt_from(&a, damage, Cause::Mob(name), m.pos);
                            if !self.hurt_blocked
                                && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
                            {
                                self.send(
                                    &a,
                                    bedrock::ID_SET_ACTOR_MOTION,
                                    &bedrock::set_actor_motion(
                                        pid,
                                        (-away.0 * 0.4, 0.3, -away.1 * 0.4),
                                    ),
                                );
                            }
                        }
                        if bitten || m.dive > 160 {
                            m.dive = 0;
                            m.bite_in = pause(self) as _;
                            m.target = Some((p.0, p.2));
                            m.anchor_y = p.1 + 20.0 + self.mob_rng.below(21) as f32;
                        }
                        ((p.0, p.1 - height / 2.0, p.2), 1.6)
                    } else {
                        // Sur un cercle de 5 à 15 blocs, le nez dans le sens du vol
                        let (ax, az) = m.target.unwrap_or((p.0, p.2));
                        let radius = 5.0 + (m.id.rem_euclid(11)) as f32;
                        let turn = self.tick as f32 * (0.4 / radius) + m.id as f32;
                        m.yaw = turn.sin().atan2(turn.cos()).to_degrees().rem_euclid(360.0);
                        (
                            (
                                ax + turn.cos() * radius,
                                m.anchor_y,
                                az + turn.sin() * radius,
                            ),
                            1.0,
                        )
                    }
                } else {
                    // Au contact, le blaze brûle aussi sa proie de près (trois cœurs par seconde)
                    if m.species == Species::Blaze
                        && dist2(p) < 2.0 * 2.0
                        && self.tick % 20 == m.id.rem_euclid(20) as u64
                    {
                        self.hurt(&a, 6.0, Cause::Mob(name));
                    }
                    // Sans projectile (abeille, dauphin) : il fonce au contact et mord
                    if m.ranged().is_none() && m.species != Species::Blaze {
                        if dist2(p) < 1.6 * 1.6 && m.bite_in == 0 && damage > 0.0 {
                            m.bite_in = 20;
                            self.hurt_from(&a, damage, Cause::Mob(name), m.pos);
                            if m.species == Species::Bee {
                                // Le dard : dix secondes de poison (dix-huit en difficile, aucun
                                // en facile), puis l'abeille meurt
                                let sting = match self.cfg.difficulty {
                                    Difficulty::Peaceful | Difficulty::Easy => 0,
                                    Difficulty::Normal => 200,
                                    Difficulty::Hard => 360,
                                };
                                if sting > 0 {
                                    self.give_effect(&a, super::effects::POISON, 0, sting, true);
                                }
                                m.barter = 600 + self.mob_rng.below(600);
                                m.attack = None;
                            }
                        }
                        ((p.0, p.1 - height / 2.0, p.2), 1.4)
                    } else {
                        // Blaze et ghast : à bonne distance, la vue dégagée, ils tirent
                        let (keep, above) = if m.species == Species::Ghast {
                            (16.0, 8.0)
                        } else {
                            (7.0, 0.6)
                        };
                        if let Some((kind, shot_damage, interval, range)) = m.ranged() {
                            if dist2(p) < range * range
                                && m.bite_in == 0
                                && self.clear_shot(centre, p)
                            {
                                // Le blaze tire par rafales de trois, puis reprend son souffle
                                m.bite_in = if m.species == Species::Blaze {
                                    m.burst = (m.burst + 1) % 3;
                                    if m.burst == 0 {
                                        80
                                    } else {
                                        6
                                    }
                                } else {
                                    interval + self.mob_rng.below(20)
                                };
                                self.mob_throws(m, &kind, p, shot_damage, name);
                            }
                        }
                        (
                            (
                                p.0 + away.0 * keep,
                                p.1 + above - height / 2.0,
                                p.2 + away.1 * keep,
                            ),
                            1.0,
                        )
                    }
                }
            }
        };
        let (dx, dy, dz) = (goal.0 - m.pos.0, goal.1 - m.pos.1, goal.2 - m.pos.2);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d < 0.3 {
            m.vel = (0.0, 0.0, 0.0);
            if prey.is_none() {
                m.target = None;
            }
            return;
        }
        let step = (speed * pace).min(d);
        m.vel = (dx / d * step, dy / d * step, dz / d * step);
        // (un dauphin en chasse ne sort pas de l'eau)
        if swimmer
            && !self.mob_water(
                m.pos.0 + m.vel.0 * 4.0,
                m.pos.1 + m.vel.1 * 4.0 + 0.1,
                m.pos.2 + m.vel.2 * 4.0,
            )
        {
            m.vel = (0.0, m.vel.1.min(0.0), 0.0);
        }
        if prey.is_none() {
            m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
        }
    }

    /// Créature paisible qui vole ou qui nage : elle flâne. Celle qui vole reste à quelques
    /// blocs du sol ; celle qui nage ne quitte pas l'eau, et tombe si elle en est sortie.
    pub(super) fn drift(&mut self, m: &mut Mob, speed: f32, players: &[((f32, f32, f32), String)]) {
        let swimmer = m.species.swims().is_some();
        if swimmer && !self.mob_water(m.pos.0, m.pos.1 + 0.1, m.pos.2) {
            // Hors de l'eau : il tombe, et sur le sol il frétille par petits bonds
            let grounded = !self.mob_free(
                m.pos.0.floor() as i32,
                (m.pos.1 - 0.05).floor() as i32,
                m.pos.2.floor() as i32,
            );
            if grounded && m.vel.1 <= 0.0 && self.mob_rng.below(8) == 0 {
                let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                m.vel = (a.cos() * 0.08, 0.3, a.sin() * 0.08);
            } else if grounded && m.vel.1 <= 0.0 {
                m.vel = (0.0, 0.0, 0.0);
            } else {
                m.vel = (m.vel.0 * 0.9, (m.vel.1 - 0.04).max(-0.4), m.vel.2 * 0.9);
            }
            m.target = None;
            return;
        }
        // Perroquet apprivoisé : assis, il ne bouge plus ; sinon il rejoint son maître
        if m.species.pet() && m.tamed {
            if m.sitting {
                m.vel = (0.0, (m.vel.1 - 0.04).max(-0.4), 0.0);
                if !self.mob_free(
                    m.pos.0.floor() as i32,
                    (m.pos.1 - 0.05).floor() as i32,
                    m.pos.2.floor() as i32,
                ) {
                    m.vel.1 = 0.0;
                }
                return;
            }
            let master = m
                .owner
                .as_deref()
                .and_then(|o| {
                    self.clients
                        .values()
                        .find(|c| c.joined && c.dead.is_none() && c.name.as_deref() == Some(o))
                })
                .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2));
            if let Some(p) = master {
                let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
                if d2 > 3.0 * 3.0 {
                    m.target = Some((p.0, p.2));
                    m.anchor_y = p.1 + 1.5;
                }
            }
        }
        // Abeille : sa ruche, ses fleurs (voir `bees`) ; sans but, elle flâne comme les autres
        let busy_bee = m.species == Species::Bee && self.bee_mind(m);
        // Attiré par ce qu'il aime (l'abeille par une fleur, l'axolotl par un seau de poisson)
        let tempt = if busy_bee { &[][..] } else { m.species.tempt() };
        if !tempt.is_empty() {
            let lure = players
                .iter()
                .filter(|(_, held)| tempt.contains(&held.as_str()))
                .map(|(p, _)| *p)
                .find(|p| {
                    (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2)
                        < 8.0 * 8.0
                });
            if let Some(p) = lure {
                m.target = Some((p.0, p.2));
                m.anchor_y = p.1 + 1.0;
            }
        }
        if !busy_bee && (m.target.is_none() || self.mob_rng.below(120) == 0) {
            let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
            let far = 3.0 + self.mob_rng.unit() as f32 * 7.0;
            m.target = Some((m.pos.0 + a.cos() * far, m.pos.2 + a.sin() * far));
            // (pour qui vole, le « sol » est aussi la surface de l'eau : il ne plonge pas)
            let air = self.world.air;
            let (bx, bz, top) = (
                m.pos.0.floor() as i32,
                m.pos.2.floor() as i32,
                m.pos.1.floor() as i32,
            );
            let surface = (0..32)
                .map(|d| top - d)
                .find(|y| self.mob_get(bx, *y - 1, bz) != air)
                .map(|y| y as f32)
                .unwrap_or(m.pos.1);
            m.anchor_y = if swimmer {
                // (un nageur reste sous la surface et au-dessus du fond)
                let water = self.world.generator().blocks.water;
                let roof = (0..32)
                    .map(|d| top + d)
                    .find(|y| self.mob_get(bx, *y, bz) != water)
                    .unwrap_or(top + 1) as f32;
                let floor = (0..32)
                    .map(|d| top - d)
                    .find(|y| self.mob_get(bx, *y, bz) != water)
                    .unwrap_or(top - 1) as f32
                    + 1.0;
                let (lo, hi) = (floor + 0.3, (roof - 1.0).max(floor + 0.3));
                (m.pos.1 + self.mob_rng.unit() as f32 * 4.0 - 2.0).clamp(lo, hi)
            } else {
                surface + 1.5 + self.mob_rng.unit() as f32 * 3.0
            };
        }
        let (tx, tz) = m.target.unwrap_or((m.pos.0, m.pos.2));
        let (dx, dy, dz) = (tx - m.pos.0, m.anchor_y - m.pos.1, tz - m.pos.2);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d < 0.4 {
            // (l'abeille freine en vol stationnaire au lieu de se figer net)
            m.vel = if m.species == Species::Bee {
                (m.vel.0 * 0.5, m.vel.1 * 0.5, m.vel.2 * 0.5)
            } else {
                (0.0, 0.0, 0.0)
            };
            m.target = None;
            return;
        }
        let step = (speed * 0.6).min(d);
        let mut vel = (dx / d * step, dy / d * step, dz / d * step);
        // L'abeille vole en douceur : elle infléchit sa course au lieu de virer d'un coup, et
        // flotte en se balançant un peu (« random_hover » des fiches du jeu)
        if m.species == Species::Bee {
            let bob = ((self.tick as f32 + m.id as f32 * 7.0) * 0.15).sin() * 0.02;
            vel = (
                m.vel.0 * 0.75 + vel.0 * 0.25,
                m.vel.1 * 0.75 + (vel.1 + bob) * 0.25,
                m.vel.2 * 0.75 + vel.2 * 0.25,
            );
        }
        // (un nageur ne sort pas de l'eau : il fait demi-tour avant)
        if swimmer
            && !self.mob_water(
                m.pos.0 + vel.0 * 6.0,
                m.pos.1 + vel.1 * 6.0 + 0.1,
                m.pos.2 + vel.2 * 6.0,
            )
        {
            m.vel = (0.0, 0.0, 0.0);
            m.target = None;
            return;
        }
        m.vel = vel;
        // (il tourne peu à peu vers sa route, 10° par tick au plus, au lieu de pivoter d'un coup)
        let want = (-dx).atan2(dz).to_degrees();
        // (l'abeille se tourne vite dans le sens où elle vole)
        let rate = if m.species == Species::Bee {
            30.0
        } else {
            10.0
        };
        let turn = ((want - m.yaw + 540.0).rem_euclid(360.0) - 180.0).clamp(-rate, rate);
        m.yaw = (m.yaw + turn).rem_euclid(360.0);
    }

    /// Déplacement d'une créature volante : pas de pesanteur, et chaque axe s'arrête
    /// devant un bloc plein (elle glisse le long des murs et des plafonds).
    pub(super) fn fly_physics(&mut self, m: &mut Mob) {
        // Le vex passe à travers les murs (« has_collision: false » de sa fiche)
        if m.species == Species::Vex {
            m.pos = (
                m.pos.0 + m.vel.0,
                (m.pos.1 + m.vel.1).clamp(crate::world::MIN_Y as f32, crate::world::MAX_Y as f32),
                m.pos.2 + m.vel.2,
            );
            m.on_ground = false;
            return;
        }
        let (w, h) = m.size();
        let half = w / 2.0;
        let free = |s: &Self, p: (f32, f32, f32)| -> bool {
            let mut y = p.1;
            loop {
                let top = y.min(p.1 + h - 0.01);
                for (ox, oz) in [
                    (0.0, 0.0),
                    (-half, -half),
                    (half, -half),
                    (-half, half),
                    (half, half),
                ] {
                    if !s.mob_free(
                        (p.0 + ox).floor() as i32,
                        top.floor() as i32,
                        (p.2 + oz).floor() as i32,
                    ) {
                        return false;
                    }
                }
                if y >= p.1 + h - 0.01 {
                    return true;
                }
                y += 1.0;
            }
        };
        let mut blocked = false;
        let mut wall = false;
        for axis in 0..3 {
            let mut next = m.pos;
            match axis {
                0 => next.0 += m.vel.0,
                1 => next.1 += m.vel.1,
                _ => next.2 += m.vel.2,
            }
            if next.1 < crate::world::MAX_Y as f32 && free(self, next) {
                m.pos = next;
            } else {
                blocked = true;
                // (l'élan contre le bloc est perdu : il ne la plaque pas contre lui au tick suivant)
                match axis {
                    0 => m.vel.0 = 0.0,
                    1 => m.vel.1 = 0.0,
                    _ => m.vel.2 = 0.0,
                }
                wall |= axis != 1;
            }
        }
        // L'abeille arrêtée par un mur passe par-dessus : elle monte, et garde un peu de cet
        // élan pour franchir l'obstacle ; coincée trop longtemps, elle renonce à son but
        if m.species == Species::Bee {
            if wall {
                let up = (m.pos.0, m.pos.1 + 0.12, m.pos.2);
                if up.1 < crate::world::MAX_Y as f32 && free(self, up) {
                    m.pos = up;
                    m.vel.1 = m.vel.1.max(0.08);
                }
                m.bee_stuck += 1;
                if m.bee_stuck > 60 {
                    m.bee_stuck = 0;
                    m.flower = None;
                    m.pollen = 0;
                    m.bee_rest = 100;
                    // (sa ruche : elle la cherchera de nouveau, peut-être une autre)
                    if !m.nectar {
                        m.station = None;
                    }
                    let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                    m.vel = (a.cos() * 0.1, 0.1, a.sin() * 0.1);
                }
            } else {
                m.bee_stuck = m.bee_stuck.saturating_sub(2);
            }
        }
        // Coincée contre un mur : elle choisira une autre direction
        if blocked && m.attack.is_none() {
            m.target = None;
        }
        m.on_ground = false;
    }
}
