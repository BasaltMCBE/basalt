//! La balise : posée sur une pyramide de blocs de minerai (fer, or, émeraude, diamant,
//! netherite), sous le ciel, elle donne ses effets aux joueurs proches. Son écran prend un
//! lingot ou une gemme pour choisir les effets que la pyramide permet (niveaux 1 à 4).
//!
//! Règles du jeu : portée 10 + 10 × niveaux (sur toute la hauteur au-dessus de la balise),
//! effets renouvelés toutes les 4 secondes pour 9 + 2 × niveaux secondes ; au niveau 4, le
//! second effet est la régénération ou le premier effet au niveau II.

use super::*;

/// Ce que la balise accepte en paiement.
pub(super) const PAYMENTS: [&str; 5] = [
    "iron_ingot",
    "gold_ingot",
    "emerald",
    "diamond",
    "netherite_ingot",
];
/// Blocs dont peut être faite la pyramide.
const MINERALS: [&str; 5] = [
    "iron_block",
    "gold_block",
    "emerald_block",
    "diamond_block",
    "netherite_block",
];

const SPEED: i32 = 1;
const HASTE: i32 = 3;
const STRENGTH: i32 = 5;
const JUMP_BOOST: i32 = 8;
const REGENERATION: i32 = 10;
const RESISTANCE: i32 = 11;

/// Le niveau de pyramide qu'il faut pour cet effet principal.
fn level_for(effect: i32) -> Option<u8> {
    match effect {
        SPEED | HASTE => Some(1),
        RESISTANCE | JUMP_BOOST => Some(2),
        STRENGTH => Some(3),
        _ => None,
    }
}

/// Ces effets peuvent-ils être choisis avec une pyramide de ce niveau ?
pub(super) fn allowed(primary: i32, secondary: i32, levels: u8) -> bool {
    let Some(need) = level_for(primary) else {
        return false;
    };
    if need > levels {
        return false;
    }
    secondary == 0 || (levels >= 4 && (secondary == REGENERATION || secondary == primary))
}

/// Les effets qu'elle donne : (effet, niveau du jeu, 0 pour I).
pub(super) fn beacon_effects(primary: i32, secondary: i32, levels: u8) -> Vec<(i32, i32)> {
    if levels == 0 || level_for(primary).map(|l| l > levels).unwrap_or(true) {
        return Vec::new();
    }
    let mut out = vec![(
        primary,
        if levels >= 4 && secondary == primary {
            1
        } else {
            0
        },
    )];
    if levels >= 4 && secondary == REGENERATION && primary != REGENERATION {
        out.push((REGENERATION, 0));
    }
    out
}

impl Server {
    fn block_short(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        if !crate::world::World::in_bounds(y) || !self.world.is_ready(x >> 4, z >> 4) {
            return None;
        }
        self.data
            .as_ref()?
            .block_name(self.world.get(x, y, z))
            .map(|n| n.trim_start_matches("minecraft:").to_string())
    }

    /// Le niveau de la pyramide sous cette balise (0 à 4).
    pub(super) fn beacon_levels(&self, (x, y, z): (i32, i32, i32)) -> u8 {
        let mut levels = 0;
        for l in 1..=4 {
            let full = (-l..=l).all(|dx| {
                (-l..=l).all(|dz| {
                    self.block_short((x + dx, y - l, z + dz))
                        .map(|n| MINERALS.contains(&n.as_str()))
                        .unwrap_or(false)
                })
            });
            if !full {
                break;
            }
            levels = l as u8;
        }
        levels
    }

    /// Le faisceau monte-t-il jusqu'au ciel (air, verre, ou blocs que la lumière traverse) ?
    fn beacon_sees_sky(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let air = self.world.air;
        for h in y + 1..crate::world::MAX_Y {
            let s = self.world.get(x, h, z);
            if s == air {
                continue;
            }
            match self.data.as_ref().and_then(|d| d.block_name(s)) {
                Some(n)
                    if n.contains("glass") || n.ends_with("bedrock") || n.ends_with("barrier") => {}
                _ => return false,
            }
        }
        true
    }

    /// Le joueur a payé la balise qu'il a ouverte.
    pub(super) fn beacon_paid(&mut self, addr: &SocketAddr, primary: i32, secondary: i32) {
        let Some((crate::block::ContainerType::Beacon, pos)) =
            self.clients.get(addr).and_then(|c| c.station)
        else {
            return;
        };
        self.beacons.insert(pos, (primary, secondary));
        self.beacons_dirty = true;
        self.sound_at(pos, "beacon.power", -1);
        self.beacons_tick_at(pos);
    }

    /// Toutes les 4 secondes, chaque balise active donne ses effets.
    pub(super) fn beacons_tick(&mut self) {
        if self.beacons.is_empty() || self.tick % 80 != 40 {
            return;
        }
        let list: Vec<(i32, i32, i32)> = self.beacons.keys().copied().collect();
        for pos in list {
            self.beacons_tick_at(pos);
        }
    }

    fn beacons_tick_at(&mut self, pos: (i32, i32, i32)) {
        let (x, y, z) = pos;
        if !self.world.is_ready(x >> 4, z >> 4) {
            return;
        }
        // (balise cassée : oubliée)
        if self.block_short(pos).as_deref() != Some("beacon") {
            self.beacons.remove(&pos);
            self.beacons_dirty = true;
            return;
        }
        let Some((primary, secondary)) = self.beacons.get(&pos).copied() else {
            return;
        };
        let levels = self.beacon_levels(pos);
        let effects = beacon_effects(primary, secondary, levels);
        if effects.is_empty() || !self.beacon_sees_sky(pos) {
            return;
        }
        let range = 10.0 + 10.0 * levels as f32;
        let ticks = (9 + 2 * levels as u64) * 20;
        let centre = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
        let near: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined
                    && c.dead.is_none()
                    && (c.pos.0 - centre.0).abs() <= range + 0.5
                    && (c.pos.2 - centre.2).abs() <= range + 0.5
                    && c.pos.1 >= centre.1 - range
            })
            .map(|(a, _)| *a)
            .collect();
        for addr in near {
            for (effect, level) in &effects {
                self.give_effect(&addr, *effect, *level, ticks, true);
            }
        }
    }

    /// `beacons.txt` : « x y z premier second » par balise réglée.
    pub(super) fn save_beacons(&mut self) {
        if !std::mem::take(&mut self.beacons_dirty) {
            return;
        }
        let text: String = self
            .beacons
            .iter()
            .map(|(p, e)| format!("{} {} {} {} {}\n", p.0, p.1, p.2, e.0, e.1))
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("beacons.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_beacons(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("beacons.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(10_000) {
            let n: Vec<i32> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z, p, s] = n[..] {
                self.beacons.insert((x, y, z), (p, s));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_effects_follow_the_pyramid() {
        assert!(allowed(SPEED, 0, 1) && !allowed(STRENGTH, 0, 2) && allowed(STRENGTH, 0, 3));
        // Le second effet ne s'ouvre qu'au niveau 4
        assert!(
            !allowed(SPEED, REGENERATION, 3)
                && allowed(SPEED, REGENERATION, 4)
                && allowed(HASTE, HASTE, 4)
                && !allowed(HASTE, SPEED, 4)
        );
        assert!(!allowed(REGENERATION, 0, 4) && !allowed(0, 0, 4));
        assert_eq!(beacon_effects(HASTE, HASTE, 4), vec![(HASTE, 1)]);
        assert_eq!(
            beacon_effects(SPEED, REGENERATION, 4),
            vec![(SPEED, 0), (REGENERATION, 0)]
        );
        assert_eq!(beacon_effects(STRENGTH, 0, 2), vec![]);
        assert_eq!(beacon_effects(SPEED, 0, 0), vec![]);
    }
}
