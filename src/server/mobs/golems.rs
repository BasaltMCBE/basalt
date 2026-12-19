//! Golems de fer : construction, garde du village, appel à l'aide.

use super::*;

impl Server {
    /// Golem de fer : il fonce sur le joueur qui l'a frappé, lui ou un villageois, et l'envoie
    /// en l'air d'un coup de bras ; sinon il reste près du cœur du village.
    pub(super) fn golem_think(&mut self, m: &mut Mob) -> Option<(f32, f32)> {
        m.bite_in = m.bite_in.saturating_sub(1);
        let attr = m.movement();
        let flat2 = |p: (f32, f32, f32)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
        let prey = match m.attack {
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| c.joined && c.dead.is_none() && c.mode.takes_damage())
                .map(|c| (a, c.id, (c.pos.0, c.pos.1 - EYE, c.pos.2))),
            _ => None,
        }
        .filter(|(_, _, p)| flat2(*p) < 24.0 * 24.0);
        if m.attack.is_some() && prey.is_none() {
            m.attack = None;
            m.target = None;
        }
        if let Some((a, pid, p)) = prey {
            m.target = Some((p.0, p.2));
            if flat2(p) < 2.4 * 2.4 && (p.1 - m.pos.1).abs() < 3.0 && m.bite_in == 0 {
                m.bite_in = 20;
                // Entre 7,5 et 21,5 points de dégâts, comme dans le jeu
                let damage = 7.5 + self.mob_rng.unit() as f32 * 14.0;
                self.send_to_viewers(
                    m.id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
                );
                self.hurt_from(&a, damage, Cause::Mob("un golem de fer"), m.pos);
                if !self.hurt_blocked
                    && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
                {
                    let d = flat2(p).sqrt().max(0.01);
                    self.send(
                        &a,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(
                            pid,
                            ((p.0 - m.pos.0) / d * 0.3, 0.8, (p.2 - m.pos.2) / d * 0.3),
                        ),
                    );
                }
            }
            return Some((ground_speed(attr * 1.3), 1.6));
        }
        // Les monstres des environs (sauf le creeper) : il les attaque, pillards d'un raid
        // compris (« nearest_attackable_target » de sa fiche du jeu)
        let foe = m
            .ext
            .foe
            .and_then(|f| self.mobs.get(&f))
            .filter(|f| f.dead.is_none() && flat2(f.pos) < 24.0 * 24.0)
            .map(|f| (f.id, f.pos));
        let foe = foe.or_else(|| {
            (self.mob_rng.below(10) == 0)
                .then(|| {
                    self.mobs
                        .values()
                        .filter(|f| {
                            f.dead.is_none()
                                && f.species.hostile().is_some()
                                && !f.species.neutral()
                                && f.species != Species::Creeper
                                && f.id != m.id
                        })
                        .filter(|f| {
                            flat2(f.pos) < 16.0 * 16.0
                                && (f.pos.1 - m.pos.1).abs() < 4.0
                                && f.species.swims().is_none()
                                && f.species.flies().is_none()
                        })
                        .min_by(|a, b| flat2(a.pos).total_cmp(&flat2(b.pos)))
                        .map(|f| (f.id, f.pos))
                })
                .flatten()
        });
        m.ext.foe = foe.map(|f| f.0);
        if let Some((fid, p)) = foe {
            m.target = Some((p.0, p.2));
            if flat2(p) < 2.4 * 2.4 && (p.1 - m.pos.1).abs() < 3.0 && m.bite_in == 0 {
                m.bite_in = 20;
                let damage = 7.5 + self.mob_rng.unit() as f32 * 14.0;
                self.send_to_viewers(
                    m.id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
                );
                self.hit_mob(fid, m.pos, damage, Attacker::Mob(m.id));
            }
            return Some((ground_speed(attr * 1.0), 1.6));
        }
        if let Some(h) = m.home {
            // Coincé sur un puits ou perché sur un toit (là où d'anciennes versions le
            // faisaient naître) : il est reposé sur la place, près de la cloche
            if self.mob_rng.below(40) == 0 {
                let feet = (
                    m.pos.0.floor() as i32,
                    m.pos.1.round() as i32,
                    m.pos.2.floor() as i32,
                );
                if self.golem_trapped(feet) {
                    if let Some((x, y, z)) = self.golem_spot((
                        h.0.floor() as i32,
                        h.1.floor() as i32,
                        h.2.floor() as i32,
                    )) {
                        m.pos = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
                        m.vel = (0.0, 0.0, 0.0);
                        m.target = None;
                        return None;
                    }
                }
            }
            // Trop loin de la cloche : il revient
            if flat2(h) > 24.0 * 24.0 {
                m.target = Some((h.0, h.2));
                return Some((ground_speed(attr * 0.6), 4.0));
            }
        }
        None
    }

    /// Un endroit dégagé pour un golem de fer (large de 1,4 bloc, haut de 2,9) : un sol plein
    /// de 3 × 3, sans eau, trois blocs libres au-dessus, pas de toit, et de la vraie terre
    /// dessous (pas un toit ni une margelle).
    pub(super) fn golem_open(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let water = self.world.generator().blocks.water;
        for dx in -1..=1 {
            for dz in -1..=1 {
                let floor = self.mob_get(x + dx, y - 1, z + dz);
                if floor == water
                    || self.mob_free(x + dx, y - 1, z + dz)
                    || self.no_step(x + dx, y - 1, z + dz)
                {
                    return false;
                }
                if (0..3).any(|h| {
                    !self.mob_free(x + dx, y + h, z + dz)
                        || self.mob_get(x + dx, y + h, z + dz) == water
                }) {
                    return false;
                }
            }
        }
        (3..10).all(|h| self.mob_free(x, y + h, z)) && (2..=3).all(|d| !self.mob_free(x, y - d, z))
    }

    /// L'endroit dégagé le plus proche de la cloche, à sa hauteur à deux blocs près.
    pub(super) fn golem_spot(&self, bell: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        for r in 2i32..=8 {
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r {
                        continue;
                    }
                    let (x, z) = (bell.0 + dx, bell.2 + dz);
                    let found = self
                        .surface_y(x, z, bell.1 + 2)
                        .filter(|y| (*y - bell.1).abs() <= 2)
                        .filter(|y| self.golem_open((x, *y, z)));
                    if let Some(y) = found {
                        return Some((x, y, z));
                    }
                }
            }
        }
        None
    }

    /// Le golem est-il là où il ne peut pas vivre ? Perché (du vide sous son sol), ou au bord
    /// d'une eau sous un toit ou sur une margelle (un puits).
    pub(super) fn golem_trapped(&self, (x, y, z): (i32, i32, i32)) -> bool {
        if !self.world.is_ready(x >> 4, z >> 4) || self.mob_free(x, y - 1, z) {
            return false; // (terrain pas prêt, ou en pleine chute)
        }
        let water = self.world.generator().blocks.water;
        let perched =
            (2..=3).any(|d| self.mob_free(x, y - d, z) && self.mob_get(x, y - d, z) != water);
        let wet = (-1..=1).any(|dx| {
            (-1..=1).any(|dz| (-2..=0).any(|dy| self.mob_get(x + dx, y + dy, z + dz) == water))
        });
        let roof = (3..8).any(|h| !self.mob_free(x, y + h, z));
        let rim = self
            .block_name_of(self.mob_get(x, y - 1, z))
            .map(|n| {
                n.contains("slab")
                    || n.contains("wall")
                    || n.contains("stairs")
                    || n.contains("fence")
            })
            .unwrap_or(false);
        perched || (wet && (roof || rim))
    }

    /// Citrouille sculptée (ou citrouille-lanterne) posée au sommet d'un T de quatre blocs de
    /// fer : les cinq blocs disparaissent et un golem de fer prend leur place. Bâti par un
    /// joueur, il ne s'en prend jamais aux joueurs. Vrai si un golem est né.
    pub(in crate::server) fn try_build_golem(&mut self, (x, y, z): (i32, i32, i32)) -> bool {
        let name = |s: &Self, p: (i32, i32, i32)| {
            s.data
                .as_ref()
                .and_then(|d| d.block_name(s.world.get(p.0, p.1, p.2)))
                .unwrap_or("")
                .to_string()
        };
        let head = name(self, (x, y, z));
        if head != "minecraft:carved_pumpkin" && head != "minecraft:lit_pumpkin" {
            return false;
        }
        let iron = |s: &Self, p: (i32, i32, i32)| name(s, p) == "minecraft:iron_block";
        if !iron(self, (x, y - 1, z)) || !iron(self, (x, y - 2, z)) {
            return false;
        }
        // Les bras : d'est en ouest ou du nord au sud
        let arms = [
            [(x - 1, y - 1, z), (x + 1, y - 1, z)],
            [(x, y - 1, z - 1), (x, y - 1, z + 1)],
        ]
        .into_iter()
        .find(|a| iron(self, a[0]) && iron(self, a[1]));
        let Some(arms) = arms else { return false };
        if self.mobs.len() >= MAX_MOBS {
            return false;
        }
        let air = self.world.generator().blocks.air;
        for p in [(x, y, z), (x, y - 1, z), (x, y - 2, z), arms[0], arms[1]] {
            self.change_block(p, air);
        }
        let id = self.add_mob(
            Species::IronGolem,
            (x as f32 + 0.5, (y - 2) as f32, z as f32 + 0.5),
        );
        if let Some(m) = self.mobs.get_mut(&id) {
            m.age = 0;
            m.tamed = true;
            m.home = None;
        }
        self.mobs_dirty = true;
        true
    }

    /// Les golems de fer des environs prennent ce joueur pour cible (il a frappé un
    /// villageois ou l'un d'eux). Jamais un joueur en créatif.
    pub(super) fn rally_golems(&mut self, culprit: SocketAddr, near: (f32, f32, f32)) {
        if !self
            .clients
            .get(&culprit)
            .map(|c| c.mode.takes_damage())
            .unwrap_or(false)
        {
            return;
        }
        for g in self.mobs.values_mut() {
            // (un golem bâti par un joueur ne s'en prend jamais aux joueurs)
            if g.species == Species::IronGolem
                && !g.tamed
                && g.dead.is_none()
                && (g.pos.0 - near.0).powi(2) + (g.pos.2 - near.2).powi(2) < 24.0 * 24.0
            {
                g.attack = Some(Prey::Player(culprit));
                g.panic = 0;
            }
        }
    }
}
