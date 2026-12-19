//! Les monstres : apparition la nuit, poursuite, tirs, crachats de lama, crocs de
//! l'évocateur.

use super::*;

impl Server {
    /// Les monstres et la nuit, une fois par seconde :
    ///
    /// - la nuit, quelques monstres apparaissent à la surface autour des joueurs en survie, à
    ///   bonne distance (de 24 à 48 blocs), jusqu'à `MONSTERS_PER_PLAYER` chacun ;
    /// - ceux qui sont apparus ainsi disparaissent loin de tout joueur (toujours au-delà de
    ///   128 blocs, peu à peu au-delà de 48) ;
    /// - le jour, un zombie à ciel ouvert prend feu et perd un point de vie par seconde.
    pub(in crate::server) fn monsters_tick(&mut self) {
        let day_time = self.world_time().rem_euclid(24000);
        let night = (13000..23000).contains(&day_time);
        // Créatures de plugin : apparition naturelle, et leur IA (CreatureTickEvent)
        self.plugin_creature_spawns(night);
        self.plugin_creature_think();
        let players: Vec<(f32, f32, f32, bool)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2, c.mode.takes_damage()))
            .collect();
        let nearest2 = |p: (f32, f32, f32)| {
            players
                .iter()
                .map(|q| (q.0 - p.0).powi(2) + (q.2 - p.2).powi(2))
                .fold(f32::MAX, f32::min)
        };
        // Disparition, et feu au soleil
        let mut gone = Vec::new();
        let mut scorched = Vec::new();
        let mut changed = Vec::new();
        let ids: Vec<i64> = self
            .mobs
            .iter()
            .filter(|(_, m)| m.dead.is_none() && (m.natural || m.species.burns()))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let Some(m) = self.mobs.get(&id) else {
                continue;
            };
            let (pos, natural, burns, was, aflame) = (
                m.pos,
                m.natural,
                m.species.burns() && !m.baby(),
                m.burning,
                m.fire_until > self.tick,
            );
            if natural && m.leash.is_none() && m.label.is_empty() {
                let d2 = nearest2(pos);
                if d2 > 128.0 * 128.0 || (d2 > 48.0 * 48.0 && self.mob_rng.below(40) == 0) {
                    gone.push(id);
                    continue;
                }
            }
            let (bx, by, bz) = (
                pos.0.floor() as i32,
                pos.1.floor() as i32,
                pos.2.floor() as i32,
            );
            let sunlit = burns
                && self.cfg.vanilla.daylight_burn
                && !night
                && !self.weather.sky.rains()
                && !self.mob_water(pos.0, pos.1, pos.2)
                && (by + 2..(by + 66).min(crate::world::MAX_Y)).all(|y| {
                    self.mob_free(bx, y, bz)
                        && self.mob_get(bx, y, bz) != self.world.generator().blocks.water
                });
            if sunlit {
                scorched.push((id, pos));
            }
            if (sunlit || aflame) != was {
                changed.push((id, sunlit || aflame));
            }
        }
        for id in gone {
            self.remove_mob(id);
        }
        for (id, burning) in changed {
            if let Some(m) = self.mobs.get_mut(&id) {
                m.burning = burning;
            }
            self.mob_changed(id);
        }
        for (id, pos) in scorched {
            self.hit_mob(id, pos, 1.0, Attacker::Mob(id));
        }
        // Phantoms : la nuit, ils viennent chercher les joueurs restés trois jours sans dormir
        // (les phantoms : à la surface seulement)
        // (règle doInsomnia : sans elle, les nuits blanches ne coûtent rien)
        let surface = !self.other_dimension();
        if night && self.monsters_spawn() && surface && self.rule_on("doInsomnia") {
            let now = self.world_time();
            let sleepless: Vec<(f32, f32, f32)> = self
                .clients
                .values()
                .filter(|c| {
                    c.joined
                        && c.stage == Stage::InGame
                        && c.dead.is_none()
                        && c.mode.takes_damage()
                        && now - c.rested_at >= 72_000
                })
                .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
                .collect();
            for (px, py, pz) in sleepless {
                // (une fois par minute environ, à ciel ouvert, quatre phantoms au plus)
                if self.mob_rng.below(60) != 0 || self.mobs.len() >= MAX_MOBS {
                    continue;
                }
                let around = self
                    .mobs
                    .values()
                    .filter(|m| {
                        m.species == Species::Phantom
                            && m.dead.is_none()
                            && (m.pos.0 - px).powi(2) + (m.pos.2 - pz).powi(2) < 64.0 * 64.0
                    })
                    .count();
                let (bx, by, bz) = (px.floor() as i32, py.floor() as i32, pz.floor() as i32);
                if around >= 4 || self.light_at(bx, by + 1, bz).sky < 15 {
                    continue;
                }
                for _ in 0..1 + self.mob_rng.below(3) {
                    let spot = (
                        px + self.mob_rng.below(21) as f32 - 10.0,
                        py + 20.0 + self.mob_rng.below(15) as f32,
                        pz + self.mob_rng.below(21) as f32 - 10.0,
                    );
                    if spot.1 >= crate::world::MAX_Y as f32 - 2.0
                        || !self.mob_free(
                            spot.0.floor() as i32,
                            spot.1.floor() as i32,
                            spot.2.floor() as i32,
                        )
                    {
                        continue;
                    }
                    let id = self.add_mob(Species::Phantom, spot);
                    if let Some(m) = self.mobs.get_mut(&id) {
                        m.natural = true;
                    }
                    if self.plugins.listens("CreatureSpawnEvent") {
                        let out =
                            self.fire("CreatureSpawnEvent", vec![("entity", self.mob_json(id))]);
                        if super::cancelled(&out) {
                            self.remove_mob(id);
                        }
                    }
                }
            }
        }
        // Poissons, calamars, dauphins, axolotls et chauves-souris autour des joueurs
        // (dans les mondes au relief du jeu seulement : un monde plat n'a ni océan ni grotte)
        if self.cfg.spawn_animals && surface && self.world.generator().vanilla().is_some() {
            self.ambient_spawn();
        }
        // Apparition : là où il fait noir, autour des joueurs en survie ou en aventure.
        // La nuit, c'est toute la surface sans torche ; le jour, les grottes.
        if !self.monsters_spawn() {
            return;
        }
        // (au Nether et dans l'End : leurs propres créatures, quelle que soit la lumière)
        let elsewhere = self.other_dimension();
        // Avec beaucoup de joueurs, le calcul de lumière ne doit pas peser sur un seul tick :
        // quarante calculs au plus par seconde, et les joueurs servis à tour de rôle
        let mut light_left = 40u32;
        let turn = if players.is_empty() {
            0
        } else {
            (self.tick / 20) as usize % players.len()
        };
        for (px, py, pz, fair) in players
            .iter()
            .cycle()
            .skip(turn)
            .take(players.len())
            .copied()
        {
            if light_left == 0 {
                break;
            }
            if !fair || self.mobs.len() >= MAX_MOBS {
                continue;
            }
            let around = self
                .mobs
                .values()
                .filter(|m| {
                    m.natural
                        && !m.species.ambient()
                        && m.dead.is_none()
                        && (m.pos.0 - px).powi(2) + (m.pos.2 - pz).powi(2) < 96.0 * 96.0
                })
                .count();
            if around >= MONSTERS_PER_PLAYER {
                continue;
            }
            // Douze essais par seconde et par joueur, un seul monstre au plus : en surface
            // d'abord (la nuit), puis à des hauteurs prises au hasard, plutôt vers le bas (les
            // grottes). La plupart tombent dans la roche et ne coûtent qu'une lecture de bloc.
            let mut spot = None;
            for attempt in 0..12 {
                let angle = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                let far = 24.0 + self.mob_rng.unit() as f32 * 24.0;
                let (x, z) = (
                    (px + angle.cos() * far).floor() as i32,
                    (pz + angle.sin() * far).floor() as i32,
                );
                // (près d'une forteresse du Nether : un essai sur ses ponts et dans ses salles,
                // où vivent blazes et wither squelettes)
                let pick = self.mob_rng.next() as u32;
                let floor = if elsewhere && attempt == 0 {
                    self.world.generator().fortress_floor(
                        px.floor() as i32,
                        pz.floor() as i32,
                        pick,
                    )
                } else {
                    None
                };
                if let Some((bx, by, bz)) = floor {
                    let d2 = nearest2((bx as f32, by as f32, bz as f32));
                    if (20.0 * 20.0..=72.0 * 72.0).contains(&d2)
                        && self.mob_free(bx, by, bz)
                        && self.mob_free(bx, by + 1, bz)
                        && !self.mob_free(bx, by - 1, bz)
                    {
                        spot = Some((bx, by, bz));
                        break;
                    }
                }
                let found = if attempt == 0 && night && !elsewhere {
                    self.surface_y(x, z, py.floor() as i32)
                        .filter(|y| (*y as f32 - py).abs() < 24.0)
                } else {
                    let start = py.floor() as i32 - 32 + self.mob_rng.below(44) as i32;
                    self.floor_below(x, start, z)
                };
                let Some(y) = found else { continue };
                // (pas perché sur un arbre)
                if self
                    .block_name_of(self.mob_get(x, y - 1, z))
                    .map(|n| n.contains("leaves"))
                    .unwrap_or(false)
                {
                    continue;
                }
                // (pas au nez d'un autre joueur)
                if nearest2((x as f32, y as f32, z as f32)) < 20.0 * 20.0 {
                    continue;
                }
                // (pas à la lumière : une torche à portée, ou le jour qui entre, l'en empêche)
                light_left = light_left.saturating_sub(1);
                if light_left == 0 || (!elsewhere && !self.dark_for_monsters(x, y, z, night)) {
                    continue;
                }
                spot = Some((x, y, z));
                break;
            }
            let Some((x, y, z)) = spot else { continue };
            // Poids des règles d'apparition du jeu (spawn_rules, 1.26.6x) : zombie 100 (dont 5 %
            // de zombies villageois), squelette 80, creeper 100, araignée 100, enderman 10,
            // sorcière 5 ; au désert, zombie momifié 240 en plus ; dans le froid, le vagabond
            // (120) remplace le squelette. Squelette des marais et slime des marécages : sans
            // fichier de règles, gardés à la main.
            // (règles du jeu lues dans `spawn_rules` : elles regardent le biome de la surface,
            // même sous terre)
            let open_sky = !elsewhere && self.light_at(x, y, z).sky > 0;
            let place = if open_sky {
                Place::Surface
            } else {
                Place::Underground
            };
            let rule_biome = if elsewhere {
                None
            } else {
                self.world
                    .generator()
                    .vanilla()
                    .map(|v| v.surface_biome_at(x, z))
            };
            let species = if elsewhere {
                match self.other_species(x, y, z) {
                    Some(s) => s,
                    None => continue,
                }
            } else {
                use Species as S;
                let biome = if open_sky {
                    self.world
                        .generator()
                        .vanilla()
                        .map(|v| v.surface_biome_at(x, z))
                } else {
                    None
                };
                let frozen = matches!(biome, Some(b) if b.snowy());
                let mut table: Vec<(Species, u32)> = vec![
                    (S::Zombie, 95),
                    (S::ZombieVillager, 5),
                    (S::Creeper, 100),
                    (S::Spider, 100),
                    (S::Enderman, 10),
                    (S::Witch, 5),
                ];
                table.push(if frozen {
                    (S::Stray, 120)
                } else {
                    (S::Skeleton, 80)
                });
                if biome == Some(B::Desert) {
                    table.push((S::Husk, 240));
                    // (fiches du jeu : le desséché, 40 ; le chameau momifié et ses deux cavaliers,
                    // 25, à ciel ouvert)
                    table.push((S::Parched, 40));
                    if open_sky {
                        table.push((S::CamelHusk, 25));
                    }
                }
                const MONSTERS: [Species; 11] = [
                    S::Zombie,
                    S::ZombieVillager,
                    S::Creeper,
                    S::Spider,
                    S::Enderman,
                    S::Witch,
                    S::Skeleton,
                    S::Stray,
                    S::Husk,
                    S::Parched,
                    S::CamelHusk,
                ];
                self.ruled_table(&mut table, &MONSTERS, rule_biome, place, y);
                let Some(picked) = pick_weighted(&mut self.mob_rng, &table) else {
                    continue;
                };
                let picked = self.ruled_permute(picked, rule_biome, place, y);
                match (picked, biome) {
                    (S::Skeleton, Some(B::Swamp | B::MangroveSwamp))
                        if self.mob_rng.below(5) != 0 =>
                    {
                        S::Bogged
                    }
                    (S::Creeper, Some(B::Swamp)) if self.mob_rng.below(2) == 0 => S::Slime,
                    (s, _) => s,
                }
            };
            // Groupe (« minecraft:herd ») : zombies et zombies momifiés de 2 à 4, squelettes,
            // vagabonds et endermen de 1 à 2, les autres seuls ; chacun sur un sol libre et
            // sombre autour du premier, sans dépasser la limite de monstres par joueur
            let (lo, hi) =
                self.ruled_herd(species, rule_biome, place, y)
                    .unwrap_or(match species {
                        Species::Zombie | Species::Husk => (2, 4),
                        Species::Skeleton
                        | Species::Stray
                        | Species::Enderman
                        | Species::Parched => (1, 2),
                        _ => (1, 1),
                    });
            let group =
                ((lo + self.mob_rng.below(hi - lo + 1)) as usize).min(MONSTERS_PER_PLAYER - around);
            let mut spots = vec![(x, y, z)];
            for _ in 0..group.saturating_sub(1) * 4 {
                if spots.len() >= group || light_left == 0 {
                    break;
                }
                let (nx, nz) = (
                    x + self.mob_rng.below(7) as i32 - 3,
                    z + self.mob_rng.below(7) as i32 - 3,
                );
                let Some(ny) = self.floor_below(nx, y + 2, nz) else {
                    continue;
                };
                light_left = light_left.saturating_sub(1);
                if spots.contains(&(nx, ny, nz))
                    || (!elsewhere && !self.dark_for_monsters(nx, ny, nz, night))
                {
                    continue;
                }
                spots.push((nx, ny, nz));
            }
            for (x, y, z) in spots {
                let id = self.add_mob(species, (x as f32 + 0.5, y as f32, z as f32 + 0.5));
                // Slime et cube de magma : petit, moyen ou gros
                if species.cube() {
                    let size = [1, 2, 4][self.mob_rng.below(3) as usize];
                    if let Some(m) = self.mobs.get_mut(&id) {
                        m.variant = size;
                        m.max_health = (size * size) as f32;
                        m.health = m.max_health;
                    }
                }
                // Le chameau momifié porte un zombie momifié et un desséché
                if species == Species::CamelHusk {
                    let at = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
                    for kind in [Species::Husk, Species::Parched] {
                        let rider = self.add_mob(kind, at);
                        if let Some(r) = self.mobs.get_mut(&rider) {
                            r.natural = true;
                        }
                        self.mount_on(rider, id);
                    }
                }
                // (un zombie sur vingt est un bébé, et le reste : il ne grandit pas)
                let baby = matches!(species, Species::Zombie | Species::ZombieVillager)
                    && self.mob_rng.below(20) == 0;
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.natural = true;
                    if baby {
                        m.age = -(1i64 << 40);
                        m.refresh = true;
                    }
                }
                if self.plugins.listens("CreatureSpawnEvent") {
                    let out = self.fire("CreatureSpawnEvent", vec![("entity", self.mob_json(id))]);
                    if super::cancelled(&out) {
                        self.remove_mob(id);
                    }
                }
            }
        }
    }

    /// Monstre : il repère le joueur le plus proche (en survie ou en aventure), le poursuit
    /// et le frappe au contact, une fois par seconde. Sans joueur en vue, il se promène.
    pub(super) fn hostile_think(
        &mut self,
        m: &mut Mob,
        damage: f32,
        sight: f32,
        name: &'static str,
    ) -> Option<(f32, f32)> {
        m.bite_in = m.bite_in.saturating_sub(1);
        // Un archer annonce sa cible au jeu, qui lui fait alors lever son arc
        if matches!(
            m.species.held(),
            Some("minecraft:bow") | Some("minecraft:crossbow")
        ) {
            let aim = match m.attack {
                Some(Prey::Player(a)) => self.clients.get(&a).map(|c| c.id).unwrap_or(0),
                _ => 0,
            };
            if aim != m.aim || (aim == 0 && m.facing) {
                m.aim = aim;
                m.facing &= aim != 0;
                m.refresh = true;
            }
        }
        let attr = m.movement();
        let flat2 = |p: (f32, f32, f32)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
        let fair = |c: &Client| c.joined && c.dead.is_none() && c.mode.takes_damage();
        let feet = |c: &Client| (c.pos.0, c.pos.1 - EYE, c.pos.2);
        // Sa cible est-elle toujours là ? (il la suit un peu au-delà de ce qu'il voit)
        let mut prey = match m.attack {
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| fair(c))
                .map(|c| (a, c.id, feet(c))),
            _ => None,
        }
        .filter(|(_, _, p)| flat2(*p) < (sight * 1.5).powi(2));
        if m.attack.is_some() && prey.is_none() {
            m.attack = None;
            m.target = None;
        }
        // Slime : ses dégâts suivent sa taille (le plus petit ne blesse pas)
        let damage = match m.species {
            Species::Slime => [0.0, 0.0, 2.0, 3.0, 4.0][m.variant.clamp(1, 4) as usize],
            // (le cube de magma blesse même petit : 3, 4 et 6)
            Species::MagmaCube => [0.0, 3.0, 4.0, 4.0, 6.0][m.variant.clamp(1, 4) as usize],
            _ => damage,
        };
        // Sans cible : un coup d'œil alentour de temps en temps (toutes les demi-secondes
        // environ, sans que tous les monstres regardent au même instant). Une créature
        // neutre ne cherche personne : elle ne répond qu'aux coups.
        if prey.is_none() && !m.species.neutral() && self.mob_rng.below(8) == 0 {
            prey = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    fair(c)
                        && flat2(feet(c)) < sight * sight
                        && (c.pos.1 - EYE - m.pos.1).abs() < 8.0
                })
                // (le piglin laisse en paix qui porte de l'or ; le petit ne s'en prend à personne)
                .filter(|(_, c)| m.species != Species::Piglin || (!m.baby() && !self.wears_gold(c)))
                .min_by(|a, b| flat2(feet(a.1)).total_cmp(&flat2(feet(b.1))))
                .map(|(a, c)| (*a, c.id, feet(c)));
            if let Some((a, _, _)) = prey {
                m.attack = Some(Prey::Player(a));
                m.panic = 0;
            }
        }
        let (a, pid, p) = prey?;
        m.target = Some((p.0, p.2));
        let (width, height) = m.size();
        let far2 = flat2(p);
        // Évocateur : il garde ses distances et, toutes les cinq secondes, fait jaillir du sol
        // une ligne de crocs vers sa proie
        if m.species == Species::Evoker {
            m.barter = m.barter.saturating_sub(1);
            m.ext.summon = m.ext.summon.saturating_sub(1);
            // (et toutes les dix-sept secondes, il appelle trois vex)
            if m.ext.summon == 0 && far2 < 16.0 * 16.0 {
                m.ext.summon = 340;
                if self.summon_vexes(m) {
                    m.barter = m.barter.max(40);
                }
            } else if m.barter == 0 && far2 < 14.0 * 14.0 {
                m.barter = 100;
                self.cast_fangs(m, p);
            }
            return Some((ground_speed(m.movement() * 0.6), 8.0));
        }
        // Il ne lâche pas sa proie : si la ligne droite est barrée (mur, fossé, étage), il
        // cherche un chemin pour la contourner, refait une fois par seconde, et le suit de
        // case en case. (Chemin à pied : marches, descentes, portes en bois — qu'un zombie
        // défonce, voir `mob_physics`.)
        let chest = |q: (f32, f32, f32)| (q.0, q.1 + 0.6, q.2);
        let direct = far2 < 2.0 * 2.0
            || ((p.1 - m.pos.1).abs() < 1.2 && self.clear_shot(chest(m.pos), chest(p)));
        let mut via = false;
        if direct || m.species.flies().is_some() {
            m.path.clear();
        } else {
            if self.tick >= m.path_wait {
                m.path = match self.villager_path(m.pos, (p.0, Some(p.1), p.2)) {
                    Some(mut path) => {
                        path.reverse();
                        path
                    }
                    None => Vec::new(),
                };
                m.path_wait = self.tick + 20;
            }
            while let Some(&(wx, wz)) = m.path.last() {
                if (wx - m.pos.0).powi(2) + (wz - m.pos.2).powi(2) < 0.35 * 0.35 {
                    m.path.pop();
                } else {
                    break;
                }
            }
            if let Some(&next) = m.path.last() {
                m.target = Some(next);
                via = true;
            }
        }
        // (en suivant un chemin, il va jusqu'au point de passage au lieu de s'arrêter à portée)
        let stop = |at: f32| if via { 0.15 } else { at };
        // Creeper : au contact il allume sa mèche, et explose une seconde et demie plus tard
        // si sa proie ne s'est pas éloignée
        if let Some(power) = m.explodes() {
            if m.fuse == 0 && far2 < 3.0 * 3.0 && (p.1 - m.pos.1).abs() < 3.0 {
                m.fuse = 1;
                m.refresh = true;
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("fuse", m.pos, "", false, -1),
                );
            } else if m.fuse > 0 {
                if far2 > 7.0 * 7.0 {
                    m.fuse = 0;
                    m.refresh = true;
                } else {
                    m.fuse += 1;
                    if m.fuse >= 30 {
                        self.booms.push((
                            m.id,
                            (m.pos.0, m.pos.1 + height / 2.0, m.pos.2),
                            power,
                            name,
                        ));
                    }
                }
            }
            if m.fuse > 0 {
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                return Some((0.0, 64.0));
            }
            return Some((ground_speed(attr * m.species.chase()), stop(1.0)));
        }
        // Tireur : à portée et la vue dégagée, il s'arrête et tire ; sinon il s'approche
        if let Some((kind, shot_damage, interval, range)) = m.ranged() {
            let eye = (m.pos.0, m.pos.1 + height * 0.85, m.pos.2);
            let aim = (p.0, p.1 + 1.2, p.2);
            let ready = far2 < range * range && self.clear_shot(eye, aim);
            if ready != m.facing && m.aim != 0 {
                m.facing = ready;
                m.refresh = true;
            }
            if ready {
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                if m.bite_in == 0 {
                    m.bite_in = (interval + self.mob_rng.below(20)).min(60_000) as _;
                    self.mob_throws(m, &kind, aim, shot_damage, name);
                }
                return Some((ground_speed(attr), range * 0.6));
            }
            return Some((ground_speed(attr * m.species.chase()), stop(1.0)));
        }
        let reach = 1.2 + width / 2.0;
        // (jamais à travers un mur : il lui faut voir sa proie)
        let in_view = self.clear_shot(
            (m.pos.0, m.pos.1 + height * 0.85, m.pos.2),
            (p.0, p.1 + 1.0, p.2),
        ) || self.clear_shot(
            (m.pos.0, m.pos.1 + height * 0.5, m.pos.2),
            (p.0, p.1 + 0.4, p.2),
        );
        if damage > 0.0
            && flat2(p) < reach * reach
            && (p.1 - m.pos.1).abs() < height.max(1.8)
            && m.bite_in == 0
            && in_view
        {
            m.bite_in = 20;
            self.send_to_viewers(
                m.id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
            );
            self.hurt_from(&a, damage, Cause::Mob(name), m.pos);
            // Une hache abat le bouclier qui l'a parée (vindicateur, piglin barbare) : cinq
            // secondes sans pouvoir le lever
            if self.hurt_blocked && matches!(m.species, Species::Vindicator | Species::PiglinBrute)
            {
                let until = self.tick + 100;
                if let Some(c) = self.clients.get_mut(&a) {
                    c.shield_off_until = until;
                }
                self.sync_blocking(&a);
                self.shield_veil(&a);
            }
            // Armure à épines : la créature se blesse en frappant (appliqué après sa réflexion)
            if let Some(back) = self.thorns_roll(&a).filter(|_| !self.hurt_blocked) {
                self.thorned.push((m.id, back));
            }
            // Araignée venimeuse : sept secondes de poison en normale, quinze en difficile
            let venom = self.cfg.difficulty.cave_spider_poison();
            if m.species == Species::CaveSpider && venom > 0 {
                self.give_effect(&a, super::effects::POISON, 0, venom as u64 * 20, true);
            }
            // Le coup repousse un peu sa victime
            if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                let d = flat2(p).sqrt().max(0.01);
                self.send(
                    &a,
                    bedrock::ID_SET_ACTOR_MOTION,
                    &bedrock::set_actor_motion(
                        pid,
                        ((p.0 - m.pos.0) / d * 0.4, 0.36, (p.2 - m.pos.2) / d * 0.4),
                    ),
                );
            }
        }
        Some((ground_speed(attr * m.species.chase()), stop(reach * 0.6)))
    }

    /// Une créature vivante répond-elle à ce test (pieds, largeur, hauteur) ?
    pub(in crate::server) fn mobs_in_block(
        &self,
        hits: &dyn Fn((f32, f32, f32), f32, f32) -> bool,
    ) -> bool {
        self.mobs.values().any(|m| {
            let (w, h) = m.size();
            m.dead.is_none() && hits(m.pos, w, h)
        })
    }

    /// Une créature tire son projectile ; si c'est une potion, elle la remplit (celle de sa
    /// fiche, ou l'une de celles de la sorcière). La potion vise les pieds, pour se briser au sol.
    pub(super) fn mob_throws(
        &mut self,
        m: &Mob,
        kind: &str,
        at: (f32, f32, f32),
        damage: f32,
        name: &'static str,
    ) {
        let roll = self.mob_rng.below(100);
        if kind.contains("thrown_trident") {
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("item.trident.throw", m.pos, "", false, -1),
            );
        }
        let potion = if kind.contains("potion") {
            m.potion(roll).or(Some(0))
        } else {
            None
        };
        let at = if potion.is_some() {
            (at.0, at.1 - 1.0, at.2)
        } else {
            at
        };
        let shot = self.mob_shoots_as(m, kind, at, damage, name, potion.map(|v| (v, false)));
        if let (Some(id), Some(variant)) = (shot, potion) {
            if let Some(s) = self.shots.get_mut(&id) {
                s.potion = Some((variant, 0.75));
            }
        }
        // Les flèches du desséché affaiblissent trente secondes (flèche de faiblesse longue)
        if let (Some(id), Species::Parched) = (shot, m.species) {
            if let Some(s) = self.shots.get_mut(&id) {
                s.tipped = Some((super::effects::WEAKNESS, 0, 600));
            }
        }
    }

    /// La vue est-elle dégagée entre deux points ? (aucun bloc plein sur la ligne)
    /// Un corps de cette largeur et de cette hauteur passe-t-il en ligne droite d'ici à là ?
    pub(super) fn body_clear(
        &self,
        from: (f32, f32, f32),
        to: (f32, f32, f32),
        width: f32,
        height: f32,
    ) -> bool {
        let (dx, dz) = (to.0 - from.0, to.2 - from.2);
        let d = (dx * dx + dz * dz).sqrt().max(0.01);
        // (de part et d'autre, perpendiculairement à la route)
        let (sx, sz) = (-dz / d * width / 2.0, dx / d * width / 2.0);
        [0.3, 1.2, height * 0.6, height - 0.1].iter().all(|&h| {
            [-1.0f32, 0.0, 1.0].iter().all(|&side| {
                let a = (from.0 + sx * side, from.1 + h, from.2 + sz * side);
                let b = (to.0 + sx * side, to.1 + h, to.2 + sz * side);
                self.clear_shot(a, b)
            })
        })
    }

    pub(super) fn clear_shot(&self, from: (f32, f32, f32), to: (f32, f32, f32)) -> bool {
        let (dx, dy, dz) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
        let steps = ((dx * dx + dy * dy + dz * dz).sqrt() * 5.0)
            .ceil()
            .clamp(1.0, 200.0) as i32;
        (1..steps).all(|i| {
            let t = i as f32 / steps as f32;
            self.mob_free(
                (from.0 + dx * t).floor() as i32,
                (from.1 + dy * t).floor() as i32,
                (from.2 + dz * t).floor() as i32,
            )
        })
    }

    /// Chèvre : un bloc où bondir, plus haut ou plus bas d'1 à 3 blocs, à 2 à 4 blocs de là
    /// (écart par rapport à sa position).
    pub(super) fn leap_spot(&mut self, m: &Mob) -> Option<(f32, f32, f32)> {
        for _ in 0..6 {
            let (dx, dz) = (
                self.mob_rng.below(9) as i32 - 4,
                self.mob_rng.below(9) as i32 - 4,
            );
            if dx.abs().max(dz.abs()) < 2 {
                continue;
            }
            let (x, z) = (m.pos.0.floor() as i32 + dx, m.pos.2.floor() as i32 + dz);
            let base = m.pos.1.floor() as i32;
            for dy in [3, 2, 1, -1, -2] {
                let y = base + dy;
                if !self.mob_free(x, y - 1, z)
                    && self.mob_free(x, y, z)
                    && self.mob_free(x, y + 1, z)
                    && !self.mob_water(x as f32 + 0.5, y as f32 + 0.2, z as f32 + 0.5)
                {
                    return Some((
                        x as f32 + 0.5 - m.pos.0,
                        y as f32 - m.pos.1,
                        z as f32 + 0.5 - m.pos.2,
                    ));
                }
            }
        }
        None
    }

    /// Le lama crache sur ce joueur : un crachat part de sa bouche, droit sur lui.
    pub(super) fn spit(&mut self, m: &Mob, at: SocketAddr) {
        let Some(target) = self
            .clients
            .get(&at)
            .map(|c| (c.pos.0, c.pos.1 - 0.6, c.pos.2))
        else {
            return;
        };
        // Part de la bouche : devant la tête, dans la direction de la cible
        let (fx, fz) = (target.0 - m.pos.0, target.2 - m.pos.2);
        let flat = (fx * fx + fz * fz).sqrt().max(0.1);
        let from = (
            m.pos.0 + fx / flat * 0.7,
            m.pos.1 + 1.6,
            m.pos.2 + fz / flat * 0.7,
        );
        let (dx, dy, dz) = (target.0 - from.0, target.1 - from.1, target.2 - from.2);
        let d = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
        // Un peu moins vite que le vrai crachat, pour qu'on le voie partir même de près
        let vel = (dx / d * 0.9, dy / d * 0.9, dz / d * 0.9);
        let id = self.next_id;
        self.next_id += 1;
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && (c.pos.0 - from.0).powi(2) + (c.pos.2 - from.2).powi(2) < 64.0 * 64.0
            })
            .map(|(a, _)| *a)
            .collect();
        let meta = bedrock::projectile_metadata(m.id);
        let yaw = (-fx).atan2(fz).to_degrees();
        let packet = bedrock::add_actor(
            id,
            "minecraft:llama_spit",
            from,
            vel,
            yaw,
            (1.0, 1.0),
            None,
            None,
            &meta,
        );
        // Son élan aussi, pour que le jeu le fasse voler entre deux positions
        let motion = bedrock::set_actor_motion(id, vel);
        for v in &viewers {
            self.send(v, bedrock::ID_ADD_ACTOR, &packet);
            if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                self.send(v, bedrock::ID_SET_ACTOR_MOTION, &motion);
            }
        }
        self.mob_sound(m.id, bedrock::SOUND_SPIT, None);
        self.spits.push(Spit {
            id,
            pos: from,
            vel,
            ttl: 30,
            target: at,
            viewers,
        });
    }

    /// Les crachats en vol avancent ; celui qui touche son joueur lui retire un demi-cœur.
    pub(in crate::server) fn move_spits(&mut self) {
        let mut spits = std::mem::take(&mut self.spits);
        spits.retain_mut(|s| {
            s.pos = (s.pos.0 + s.vel.0, s.pos.1 + s.vel.1, s.pos.2 + s.vel.2);
            s.ttl = s.ttl.saturating_sub(1);
            let hit = self
                .clients
                .get(&s.target)
                .filter(|c| c.dead.is_none())
                .map(|c| {
                    (c.pos.0 - s.pos.0).powi(2)
                        + (c.pos.1 - 0.8 - s.pos.1).powi(2)
                        + (c.pos.2 - s.pos.2).powi(2)
                        < 1.2 * 1.2
                })
                .unwrap_or(false);
            let wall = !self.mob_free(
                s.pos.0.floor() as i32,
                s.pos.1.floor() as i32,
                s.pos.2.floor() as i32,
            );
            if hit {
                let takes = self
                    .clients
                    .get(&s.target)
                    .map(|c| c.mode.takes_damage())
                    .unwrap_or(false);
                if takes {
                    self.hurt_kind = "death.spit";
                    self.hurt(&s.target, 1.0, Cause::Mob("un lama"));
                    self.hurt_kind = "";
                }
            }
            if hit || wall || s.ttl == 0 {
                for v in &s.viewers {
                    self.send(v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(s.id));
                }
                return false;
            }
            let packet =
                bedrock::move_actor_snap(s.id, s.pos, (-s.vel.0).atan2(s.vel.2).to_degrees());
            let motion = bedrock::set_actor_motion(s.id, s.vel);
            let motion_ok = !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION);
            for v in &s.viewers {
                self.send(v, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
                if motion_ok {
                    self.send(v, bedrock::ID_SET_ACTOR_MOTION, &motion);
                }
            }
            true
        });
        self.spits.append(&mut spits);
    }

    /// Seize crocs alignés de l'évocateur vers sa cible, un tous les 1,25 bloc, chacun un
    /// tick après le précédent (comme dans le jeu).
    pub(super) fn cast_fangs(&mut self, m: &Mob, to: (f32, f32, f32)) {
        let (dx, dz) = (to.0 - m.pos.0, to.2 - m.pos.2);
        let d = (dx * dx + dz * dz).sqrt().max(0.01);
        self.send_near(
            m.pos,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(
                "cast.spell",
                m.pos,
                "minecraft:evocation_illager",
                false,
                m.id,
            ),
        );
        for i in 0..16u64 {
            let step = 1.25 * (i + 1) as f32;
            let (x, z) = (m.pos.0 + dx / d * step, m.pos.2 + dz / d * step);
            // (posé sur le sol, à deux blocs près de la hauteur de l'évocateur)
            let base = m.pos.1.floor() as i32;
            let Some(y) = (-2..=2).rev().map(|o| base + o).find(|y| {
                self.mob_free(x.floor() as i32, *y, z.floor() as i32)
                    && !self.mob_free(x.floor() as i32, *y - 1, z.floor() as i32)
            }) else {
                continue;
            };
            let id = self.next_id;
            self.next_id += 1;
            self.fangs
                .push((self.tick + 1 + i, id, (x, y as f32, z), m.id));
        }
    }

    /// Les crocs : ils apparaissent, mordent au bout d'une seconde (6 points à qui est dessus,
    /// joueur ou créature autre qu'un illageois) et disparaissent.
    pub(in crate::server) fn fangs_tick(&mut self) {
        if self.fangs.is_empty() {
            return;
        }
        let tick = self.tick;
        for (at, id, pos, caster) in self.fangs.clone() {
            if tick == at {
                let meta = bedrock::mob_metadata(0.5, 0.8, 0, 0, 0);
                self.send_near(
                    pos,
                    bedrock::ID_ADD_ACTOR,
                    &bedrock::add_actor(
                        id,
                        "minecraft:evocation_fang",
                        pos,
                        (0.0, 0.0, 0.0),
                        0.0,
                        (1.0, 1.0),
                        None,
                        None,
                        &meta,
                    ),
                );
            } else if tick == at + 14 {
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("fang", pos, "minecraft:evocation_fang", false, -1),
                );
                let near = |p: (f32, f32, f32)| {
                    (p.0 - pos.0).powi(2) + (p.2 - pos.2).powi(2) < 0.9 * 0.9
                        && p.1 > pos.1 - 0.5
                        && p.1 < pos.1 + 1.0
                };
                let players: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| {
                        c.joined
                            && c.dead.is_none()
                            && c.mode.takes_damage()
                            && near((c.pos.0, c.pos.1 - EYE, c.pos.2))
                    })
                    .map(|(a, _)| *a)
                    .collect();
                for a in players {
                    self.hurt(&a, 6.0, Cause::Magic);
                }
                let mobs: Vec<(i64, (f32, f32, f32))> = self
                    .mobs
                    .values()
                    .filter(|t| {
                        t.dead.is_none()
                            && !matches!(
                                t.species,
                                Species::Evoker
                                    | Species::Vindicator
                                    | Species::Pillager
                                    | Species::Ravager
                                    | Species::Witch
                            )
                            && near(t.pos)
                    })
                    .map(|t| (t.id, t.pos))
                    .collect();
                for (t, p) in mobs {
                    self.hit_mob(t, p, 6.0, Attacker::Mob(caster));
                }
            } else if tick >= at + 22 {
                self.send_near(pos, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
            }
        }
        self.fangs.retain(|(at, ..)| tick < at + 22);
    }
}
