//! États des créatures d'un tick à l'autre : air sous l'eau, givre des semelles, épines.

use super::*;

impl Server {
    /// Les épines de l'armure de ce joueur : 15 % de chances par niveau (toutes pièces
    /// confondues) de rendre 1 à 4 points de dégâts à qui le frappe.
    pub(in crate::server) fn thorns_roll(&mut self, victim: &SocketAddr) -> Option<f32> {
        let levels: u32 = self
            .clients
            .get(victim)
            .map(|c| {
                c.inv
                    .armor
                    .slots
                    .iter()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.ench.level(crate::item::enchant::THORNS) as u32)
                    .sum()
            })
            .unwrap_or(0);
        if levels == 0 || self.mob_rng.below(100) >= levels * 15 {
            return None;
        }
        // (les épines qui blessent coûtent deux points d'usure à la pièce qui les porte)
        let d = self.data.clone();
        if let Some(c) = self.clients.get_mut(victim) {
            if let Some(stack) = c
                .inv
                .armor
                .slots
                .iter_mut()
                .find(|s| !s.is_empty() && s.ench.level(crate::item::enchant::THORNS) > 0)
            {
                let max = d
                    .as_ref()
                    .and_then(|d| d.item_by_id(stack.id))
                    .map(|def| {
                        crate::item::VanillaItems::get(&def.name)
                            .max_durability()
                            .min(u16::MAX as u32) as u16
                    })
                    .unwrap_or(0);
                if max > 0 && !crate::item::label::unbreakable(stack.label) {
                    stack.damage = stack.damage.saturating_add(2);
                    if stack.damage >= max {
                        *stack = crate::inventory::ItemStack::EMPTY;
                    }
                    c.inv_touched = true;
                }
            }
        }
        Some(1.0 + self.mob_rng.below(4) as f32)
    }

    /// Une fois par seconde : les créatures qui ont la tête sous l'eau perdent leur air, puis
    /// deux points de vie par seconde. Le zombie resté sous l'eau devient un noyé, le zombie
    /// momifié un zombie.
    pub(in crate::server) fn mob_air_tick(&mut self) {
        if !self.cfg.vanilla.drowning {
            return;
        }
        let water = self.world.generator().blocks.water;
        let mut drowning: Vec<(i64, (f32, f32, f32))> = Vec::new();
        let mut turning: Vec<(i64, Species)> = Vec::new();
        let heads: Vec<(i64, bool)> = self
            .mobs
            .iter()
            .map(|(id, m)| {
                let head = (
                    m.pos.0.floor() as i32,
                    (m.pos.1 + m.size().1 * 0.85).floor() as i32,
                    m.pos.2.floor() as i32,
                );
                (
                    *id,
                    crate::world::World::in_bounds(head.1)
                        && self.world.is_ready(head.0 >> 4, head.2 >> 4)
                        && self.world.get(head.0, head.1, head.2) == water,
                )
            })
            .collect();
        let mut gasping: Vec<(i64, (f32, f32, f32))> = Vec::new();
        for (id, under) in heads {
            let Some(m) = self.mobs.get_mut(&id) else {
                continue;
            };
            // Poissons, calamars, têtard : hors de l'eau ils s'étouffent (un point par seconde
            // une fois leur air épuisé) ; dans l'eau ils respirent
            if m.species.gills() {
                if under {
                    m.air = m.species.air_supply();
                } else if m.air > 0 {
                    m.air -= 1;
                } else {
                    gasping.push((id, m.pos));
                }
                continue;
            }
            // Axolotl (cinq minutes) et dauphin (deux) : hors de l'eau ils se dessèchent
            let dries = match m.species {
                Species::Axolotl => Some(300u16),
                Species::Dolphin => Some(120u16),
                _ => None,
            };
            if let Some(limit) = dries {
                let wet = self
                    .world
                    .is_ready(m.pos.0.floor() as i32 >> 4, m.pos.2.floor() as i32 >> 4)
                    && self.world.get(
                        m.pos.0.floor() as i32,
                        m.pos.1.floor() as i32,
                        m.pos.2.floor() as i32,
                    ) == water;
                if wet || under {
                    m.dry = 0;
                } else if m.dry < limit {
                    m.dry += 1;
                } else {
                    gasping.push((id, m.pos));
                }
            }
            if !under {
                m.air = m.species.air_supply();
                m.soak = 0;
                continue;
            }
            m.soak = m.soak.saturating_add(1);
            match m.species {
                Species::Zombie if m.soak >= SOAKED => turning.push((id, Species::Drowned)),
                Species::Husk if m.soak >= SOAKED => turning.push((id, Species::Zombie)),
                s if s.breathes_water() => {}
                _ if m.air > 0 => m.air -= 1,
                _ => drowning.push((id, m.pos)),
            }
        }
        for (id, into) in turning {
            if let Some(m) = self.mobs.get_mut(&id) {
                m.soak = 0;
            }
            self.transform_mob(id, into);
        }
        for (id, pos) in drowning {
            self.hit_mob(id, pos, 2.0, Attacker::Mob(id));
        }
        for (id, pos) in gasping {
            self.hit_mob(id, pos, 1.0, Attacker::Mob(id));
        }
    }

    /// Semelles givrantes : l'eau autour d'un joueur qui marche gèle sous ses pas, dans un
    /// rayon de 2 + niveau blocs. La glace fond quelques secondes plus tard.
    pub(in crate::server) fn frost_tick(&mut self) {
        let tick = self.tick;
        let (Some(ice), water) = (
            self.data
                .as_ref()
                .and_then(|d| d.default_state("minecraft:frosted_ice")),
            self.world.generator().blocks.water,
        ) else {
            return;
        };
        let walkers: Vec<((f32, f32, f32), i32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
            })
            .filter_map(|c| {
                let level = c
                    .inv
                    .armor
                    .slots
                    .iter()
                    .map(|s| s.ench.level(crate::item::enchant::FROST_WALKER))
                    .max()
                    .unwrap_or(0);
                (level > 0).then(|| ((c.pos.0, c.pos.1 - EYE, c.pos.2), 2 + level as i32))
            })
            .collect();
        for (feet, radius) in walkers {
            let (cx, cy, cz) = (
                feet.0.floor() as i32,
                (feet.1 + 0.05).floor() as i32,
                feet.2.floor() as i32,
            );
            // (en train de nager, ou en l'air : rien ne gèle)
            if !crate::world::World::in_bounds(cy - 1)
                || !self.world.is_ready(cx >> 4, cz >> 4)
                || self.world.get(cx, cy, cz) == water
            {
                continue;
            }
            let below = self.world.get(cx, cy - 1, cz);
            if below == self.world.air {
                continue;
            }
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let (x, z) = (cx + dx, cz + dz);
                    if dx * dx + dz * dz > radius * radius
                        || self.frost.len() >= MAX_FROST
                        || !self.world.is_ready(x >> 4, z >> 4)
                    {
                        continue;
                    }
                    if self.world.get(x, cy - 1, z) == water
                        && self.world.get(x, cy, z) == self.world.air
                    {
                        self.change_block((x, cy - 1, z), ice);
                        let life = 60 + self.mob_rng.below(60) as u64;
                        self.frost.insert((x, cy - 1, z), tick + life);
                    } else if let Some(until) = self.frost.get_mut(&(x, cy - 1, z)) {
                        // (tant qu'on marche dessus, elle tient)
                        *until = (*until).max(tick + 40);
                    }
                }
            }
        }
        // La glace arrivée à son terme redevient de l'eau
        if tick.is_multiple_of(10) && !self.frost.is_empty() {
            let melted: Vec<(i32, i32, i32)> = self
                .frost
                .iter()
                .filter(|(_, until)| **until <= tick)
                .map(|(p, _)| *p)
                .collect();
            for p in melted {
                self.frost.remove(&p);
                if self.world.is_ready(p.0 >> 4, p.2 >> 4) && self.world.get(p.0, p.1, p.2) == ice {
                    self.change_block(p, water);
                }
            }
        }
    }

    /// Fait fondre toute la glace des semelles givrantes (à l'arrêt du serveur).
    pub(in crate::server) fn melt_frost(&mut self) {
        let (Some(ice), water) = (
            self.data
                .as_ref()
                .and_then(|d| d.default_state("minecraft:frosted_ice")),
            self.world.generator().blocks.water,
        ) else {
            return;
        };
        for (p, _) in std::mem::take(&mut self.frost) {
            if self.world.get(p.0, p.1, p.2) == ice {
                self.world.set(p.0, p.1, p.2, water);
            }
        }
    }

    /// Les créatures qui se sont blessées sur une armure à épines.
    pub(in crate::server) fn thorns_tick(&mut self) {
        for (id, damage) in std::mem::take(&mut self.thorned) {
            if let Some(pos) = self.mobs.get(&id).map(|m| m.pos) {
                self.hit_mob(id, pos, damage, Attacker::Mob(id));
            }
        }
    }
}
