//! Anti-triche au combat entre joueurs : portée d'un coup (des yeux à la boîte de la cible),
//! clics par seconde (autoclic), angle entre le regard et la cible et cibles multiples
//! (killaura). Un coup suspect ne compte pas ; la console le signale, et les plugins le
//! reçoivent (`PlayerCheatEvent`) pour décider d'une sanction.

use super::*;

/// Contrôles, dans l'ordre des compteurs d'un joueur (`combat_flags`, `cheat_told`).
const CHECKS: [&str; 7] = ["reach", "cps", "angle", "multi", "speed", "fly", "wall"];

/// Distance entre un point et une boîte (min, max).
fn box_distance(p: (f32, f32, f32), lo: (f32, f32, f32), hi: (f32, f32, f32)) -> f32 {
    let d = |v: f32, a: f32, b: f32| {
        if v < a {
            a - v
        } else if v > b {
            v - b
        } else {
            0.0
        }
    };
    let (dx, dy, dz) = (d(p.0, lo.0, hi.0), d(p.1, lo.1, hi.1), d(p.2, lo.2, hi.2));
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Direction du regard (yaw et pitch du jeu, en degrés).
pub(super) fn look_vector(yaw: f32, pitch: f32) -> (f32, f32, f32) {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos())
}

impl Server {
    /// Un contrôle a vu quelque chose : la console (au premier cas puis tous les 50), et les
    /// plugins (une fois par seconde au plus et par contrôle).
    fn cheat_seen(&mut self, addr: &SocketAddr, check: usize, value: f32) {
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let name = c.name.clone().unwrap_or_default();
        let count = if check < 4 {
            c.combat_flags[check] += 1;
            c.combat_flags[check]
        } else {
            1
        };
        let tell = c.cheat_told[check] + 20 <= tick || c.cheat_told[check] == 0;
        if tell {
            c.cheat_told[check] = tick.max(1);
        }
        if count == 1 || count % 50 == 0 {
            let what = match check {
                0 => format!("coup porté de {:.1} blocs", value),
                1 => format!("{} coups en une seconde", value as u32),
                2 => format!("coup porté à {:.0}° de son regard", value),
                _ => format!("{} cibles touchées en un quart de seconde", value as u32),
            };
            warn!(
                "{} : {} ({} fois) — coup ignoré",
                crate::log::clean(&name, 32),
                what,
                count
            );
        }
        if tell && self.plugins.listens("PlayerCheatEvent") {
            self.fire(
                "PlayerCheatEvent",
                vec![
                    ("player", Json::Str(name)),
                    ("check", Json::Str(CHECKS[check].to_string())),
                    ("value", Json::Num(value as f64)),
                    ("count", Json::Num(count as f64)),
                ],
            );
        }
    }

    /// Contrôle des déplacements (vitesse 4, vol 5, murs 6) : le joueur a déjà été replacé
    /// et la console prévenue ; les plugins le sont une fois par seconde au plus et par
    /// contrôle (`PlayerCheatEvent`).
    pub(super) fn move_cheat_seen(
        &mut self,
        addr: &SocketAddr,
        check: usize,
        value: f32,
        count: u32,
    ) {
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let Some(told) = c.cheat_told.get_mut(check) else {
            return;
        };
        if *told != 0 && *told + 20 > tick {
            return;
        }
        *told = tick.max(1);
        let name = c.name.clone().unwrap_or_default();
        if self.plugins.listens("PlayerCheatEvent") {
            self.fire(
                "PlayerCheatEvent",
                vec![
                    ("player", Json::Str(name)),
                    ("check", Json::Str(CHECKS[check].to_string())),
                    ("value", Json::Num(value as f64)),
                    ("count", Json::Num(count as f64)),
                ],
            );
        }
    }

    /// Clics par seconde : faux si ce coup dépasse la limite (il ne compte pas).
    pub(super) fn cps_check(&mut self, addr: &SocketAddr) -> bool {
        let limit = self.cfg.max_cps;
        if limit == 0 {
            return true;
        }
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return true;
        };
        if tick >= c.cps_window.0 + 20 {
            c.cps_window = (tick, 0);
        }
        c.cps_window.1 += 1;
        let n = c.cps_window.1;
        if n > limit {
            // (un seul signalement par seconde suffit)
            if n == limit + 1 {
                self.cheat_seen(addr, 1, (n + 5) as f32);
            }
            return false;
        }
        true
    }

    /// Un coup d'un joueur sur un autre : portée, angle et cibles multiples. Faux si le coup
    /// est suspect (il ne compte pas). `victim_eye` : position des yeux de la cible.
    pub(super) fn combat_check(
        &mut self,
        addr: &SocketAddr,
        target: u64,
        victim_eye: (f32, f32, f32),
    ) -> bool {
        let tick = self.tick;
        let Some((eye, yaw, pitch)) = self.clients.get(addr).map(|c| (c.pos, c.yaw, c.pitch))
        else {
            return false;
        };
        // La boîte de la cible (0,6 × 1,8), agrandie de son dernier pas : le jeu de
        // l'attaquant la voyait peut-être encore là où elle était un instant plus tôt
        let drift = self
            .clients
            .values()
            .find(|c| c.id as u64 == target)
            .map(|c| (c.vel.0 * c.vel.0 + c.vel.2 * c.vel.2).sqrt().min(1.5))
            .unwrap_or(0.0);
        let feet = victim_eye.1 - EYE;
        let w = 0.3 + drift;
        let lo = (victim_eye.0 - w, feet - 0.1, victim_eye.2 - w);
        let hi = (victim_eye.0 + w, feet + 1.9, victim_eye.2 + w);
        let reach = box_distance(eye, lo, hi);
        if self.cfg.combat_reach > 0.0 && reach > self.cfg.combat_reach {
            self.cheat_seen(addr, 0, reach);
            return false;
        }
        // Angle entre le regard et le centre de la cible (pas tout contre elle : de près,
        // la boîte remplit l'écran)
        if self.cfg.combat_angle > 0.0 && reach > 1.0 {
            let center = (victim_eye.0, feet + 0.9, victim_eye.2);
            let to = (center.0 - eye.0, center.1 - eye.1, center.2 - eye.2);
            let len = (to.0 * to.0 + to.1 * to.1 + to.2 * to.2).sqrt();
            if len > 0.01 {
                let look = look_vector(yaw, pitch);
                let cos = (look.0 * to.0 + look.1 * to.1 + look.2 * to.2) / len;
                let angle = cos.clamp(-1.0, 1.0).acos().to_degrees();
                if angle > self.cfg.combat_angle {
                    self.cheat_seen(addr, 2, angle);
                    return false;
                }
            }
        }
        // Cibles multiples : trois joueurs différents touchés en un quart de seconde
        let others = self
            .clients
            .get(addr)
            .map(|c| {
                let mut seen: Vec<u64> = c
                    .recent_targets
                    .iter()
                    .filter(|(t, at)| {
                        *t != target && *t != u64::MAX && tick.saturating_sub(*at) <= 5
                    })
                    .map(|(t, _)| *t)
                    .collect();
                seen.sort_unstable();
                seen.dedup();
                seen.len()
            })
            .unwrap_or(0);
        if let Some(c) = self.clients.get_mut(addr) {
            c.recent_targets.rotate_right(1);
            c.recent_targets[0] = (target, tick);
        }
        if others >= 2 {
            self.cheat_seen(addr, 3, (others + 1) as f32);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_to_a_box_and_look_directions() {
        let lo = (-0.3, 0.0, -0.3);
        let hi = (0.3, 1.8, 0.3);
        assert_eq!(box_distance((0.0, 1.0, 0.0), lo, hi), 0.0);
        assert!((box_distance((3.3, 1.0, 0.0), lo, hi) - 3.0).abs() < 1e-5);
        // Regard vers le sud (+z) au yaw 0, vers l'ouest (-x) au yaw 90, vers le bas au pitch 90
        let s = look_vector(0.0, 0.0);
        assert!((s.2 - 1.0).abs() < 1e-5);
        let w = look_vector(90.0, 0.0);
        assert!((w.0 + 1.0).abs() < 1e-5);
        let d = look_vector(0.0, 90.0);
        assert!((d.1 + 1.0).abs() < 1e-5);
    }
}
