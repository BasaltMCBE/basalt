//! Loups : chasse, défense de leur maître, meute.

use super::*;

impl Server {
    /// Ce que fait un loup avant tout le reste : (vitesse, distance d'arrêt) s'il a mieux à
    /// faire que se promener. Assis, il ne bouge pas ; avec une cible, il la poursuit et la
    /// mord ; sauvage, il chasse moutons et lapins ; apprivoisé, il rejoint son maître.
    pub(super) fn wolf_think(&mut self, m: &mut Mob) -> Option<(f32, f32)> {
        m.bite_in = m.bite_in.saturating_sub(1);
        if m.sitting {
            m.target = None;
            if m.attack.take().is_some() {
                m.refresh = true;
            }
            return Some((0.0, f32::MAX));
        }
        let attr = m.movement();
        let flat2 = |p: (f32, f32, f32)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
        // Sa cible existe-t-elle encore, à portée ?
        let prey_pos = match m.attack {
            Some(Prey::Mob(id)) => self
                .mobs
                .get(&id)
                .filter(|t| t.dead.is_none())
                .map(|t| t.pos),
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| c.joined && c.dead.is_none() && c.mode.takes_damage())
                .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2)),
            None => None,
        }
        .filter(|p| flat2(*p) < 24.0 * 24.0);
        if m.attack.is_some() && prey_pos.is_none() {
            m.attack = None;
            m.target = None;
            m.refresh = true;
        }
        if let (Some(prey), Some(p)) = (m.attack, prey_pos) {
            m.target = Some((p.0, p.2));
            if flat2(p) < 1.7 * 1.7 && (p.1 - m.pos.1).abs() < 1.8 && m.bite_in == 0 {
                m.bite_in = 20;
                let damage = if m.tamed && m.species == Species::Wolf {
                    4.0
                } else {
                    m.species.hunts().1
                };
                match prey {
                    Prey::Mob(id) => {
                        self.hit_mob(id, m.pos, damage, Attacker::Mob(m.id));
                    }
                    Prey::Player(a) => {
                        self.hurt_from(
                            &a,
                            damage,
                            Cause::Mob(if m.species == Species::Cat {
                                "un chat"
                            } else {
                                "un loup"
                            }),
                            m.pos,
                        );
                        // Les loups de la victime la défendent
                        if let Some(name) = self.clients.get(&a).and_then(|c| c.name.clone()) {
                            self.rally_wolves(&name, Prey::Mob(m.id), m.pos);
                        }
                    }
                }
            }
            return Some((ground_speed(attr * 1.25), 1.2));
        }
        // Sauvage et adulte : il chasse ses proies des environs (voir `Species::hunts` ; la
        // grenouille ne gobe que les plus petits cubes)
        if !m.tamed && !m.baby() && self.mob_rng.below(60) == 0 {
            let (kinds, _) = m.species.hunts();
            let prey = self
                .mobs
                .values()
                .filter(|t| {
                    kinds.contains(&t.species)
                        && (!t.species.cube() || t.variant <= 1)
                        && t.dead.is_none()
                        && flat2(t.pos) < 12.0 * 12.0
                        && (t.pos.1 - m.pos.1).abs() < 4.0
                })
                // (une proie dans l'eau est hors d'atteinte d'un chasseur à pattes)
                .filter(|t| !self.mob_water(t.pos.0, t.pos.1 + 0.1, t.pos.2))
                .min_by(|a, b| flat2(a.pos).total_cmp(&flat2(b.pos)))
                .map(|t| t.id);
            if let Some(id) = prey {
                m.attack = Some(Prey::Mob(id));
                return Some((ground_speed(attr * 1.25), 1.2));
            }
        }
        // Apprivoisé : il rejoint son maître au-delà de 10 blocs (jusqu'à 2), et réapparaît
        // près de lui s'il est distancé
        if let Some(owner) = m.owner.as_deref().filter(|_| m.tamed && m.leash.is_none()) {
            let master = self
                .clients
                .values()
                .find(|c| c.joined && c.dead.is_none() && c.name.as_deref() == Some(owner))
                .map(|c| (c.id, (c.pos.0, c.pos.1 - EYE, c.pos.2)));
            let known = master.map(|(id, _)| id).unwrap_or(-1);
            if known != m.owner_id {
                m.owner_id = known;
                m.refresh = true;
            }
            if let Some((_, p)) = master {
                let d2 = flat2(p);
                if d2 > 10.0 * 10.0 {
                    m.following = true;
                } else if d2 < 2.5 * 2.5 && m.following {
                    m.following = false;
                    m.target = None;
                }
                if m.following
                    && (d2 > 20.0 * 20.0 || (p.1 - m.pos.1).abs() > 8.0)
                    && d2 < 96.0 * 96.0
                {
                    // Distancé : il réapparaît à côté de lui, sur un sol ferme
                    let (bx, bz) = (p.0.floor() as i32 + 1, p.2.floor() as i32 + 1);
                    if let Some(y) = self
                        .surface_y(bx, bz, p.1.floor() as i32)
                        .filter(|y| (*y as f32 - p.1).abs() < 4.0)
                    {
                        m.pos = (bx as f32 + 0.5, y as f32, bz as f32 + 0.5);
                        m.vel = (0.0, 0.0, 0.0);
                        m.sent = (f32::MAX, 0.0, 0.0);
                        m.target = None;
                        m.following = false;
                        return Some((0.0, f32::MAX));
                    }
                }
                if m.following {
                    m.target = Some((p.0, p.2));
                    return Some((ground_speed(attr * 1.0), 2.5));
                }
            } else {
                m.following = false;
            }
        }
        None
    }

    /// Les loups apprivoisés de ce joueur, debout et à moins de 20 blocs de `near`, prennent
    /// cette cible (jamais un autre de ses loups, ni lui-même).
    pub(super) fn rally_wolves(&mut self, owner: &str, prey: Prey, near: (f32, f32, f32)) {
        if let Prey::Mob(id) = prey {
            if self
                .mobs
                .get(&id)
                .map(|t| t.species == Species::Wolf && t.owner.as_deref() == Some(owner))
                .unwrap_or(false)
            {
                return;
            }
        }
        if let Prey::Player(a) = prey {
            if self.clients.get(&a).and_then(|c| c.name.as_deref()) == Some(owner) {
                return;
            }
        }
        let mut changed = Vec::new();
        for w in self.mobs.values_mut() {
            let close = (w.pos.0 - near.0).powi(2) + (w.pos.2 - near.2).powi(2) < 20.0 * 20.0;
            if w.species == Species::Wolf
                && w.tamed
                && !w.sitting
                && !w.baby()
                && w.dead.is_none()
                && close
                && w.owner.as_deref() == Some(owner)
                && Prey::Mob(w.id) != prey
                && w.attack != Some(prey)
            {
                w.attack = Some(prey);
                changed.push(w.id);
            }
        }
        for id in changed {
            self.mob_changed(id);
        }
    }
}
