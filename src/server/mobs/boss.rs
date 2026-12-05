//! Les deux boss du jeu.
//!
//! **Le Wither** naît d'un T de quatre blocs de sable (ou de terre) des âmes coiffé de trois
//! crânes de wither squelette. Dix secondes durant il grandit, invulnérable, puis explose et
//! attaque : il vole au-dessus de sa cible, tire des crânes (qui explosent et flétrissent, un
//! sur trois est un crâne bleu, plus lent), se soigne d'un point par seconde, casse les blocs
//! qui le gênent ; sous la moitié de sa vie, son armure le rend insensible aux flèches et il
//! appelle des wither squelettes (comme dans l'édition Bedrock). Il laisse une étoile du Nether.
//!
//! **L'Ender Dragon** garde l'île centrale de l'End : des cristaux de l'End sur les piliers le
//! soignent ; il tourne autour de l'île, fond sur un joueur pour lui cracher une boule de feu
//! (son souffle persiste au sol), se pose de temps en temps sur la fontaine centrale où il
//! souffle et repousse qui l'approche (il y prend tous ses dégâts). Mort, il s'élève en
//! lâchant 12 000 points d'expérience la première fois (500 ensuite), le portail de retour
//! s'allume et l'œuf de dragon apparaît. Quatre cristaux posés sur le portail le font renaître.
use super::*;
use crate::server::effects::{INSTANT_DAMAGE, WITHER};

/// Phases du Wither
const W_SPAWNING: u8 = 0;
const W_FIGHT: u8 = 1;
/// Ticks d'invulnérabilité du Wither à sa naissance
const WITHER_BIRTH: u32 = 220;

/// Phases du dragon
const D_CIRCLE: u8 = 0;
const D_STRAFE: u8 = 1;
const D_LANDING: u8 = 2;
const D_PERCHED: u8 = 3;
const D_TAKEOFF: u8 = 4;
const D_DYING: u8 = 5;
const D_DEAD: u8 = 6;

/// Durée de l'agonie du dragon
const DRAGON_DYING: u32 = 200;
/// Les piliers d'obsidienne de l'île (voir le générateur de l'End) : dix, à 42 blocs du centre
const PILLARS: usize = crate::world::end::PILLARS;

/// Le sommet du pilier `i` (là où repose son cristal).
pub(in crate::server) fn pillar_top(i: usize) -> (i32, i32, i32) {
    crate::world::end::pillar(i).0
}

/// Le combat contre l'Ender Dragon, et ce qu'on en garde.
#[derive(Clone, Debug, Default)]
pub(in crate::server) struct Fight {
    /// État relu du disque
    loaded: bool,
    /// Cristaux posés sur les piliers (le premier combat a commencé)
    started: bool,
    /// Le dragon a déjà été vaincu une fois
    killed: bool,
    /// Passerelles (gateways) déjà ouvertes autour de l'île, une par dragon vaincu (0 à 19)
    gateways: Vec<usize>,
    /// Souffle du dragon au sol : où, jusqu'à quand
    clouds: Vec<((f32, f32, f32), u64)>,
    /// Barres de boss : boss, joueurs qui la voient
    bars: Vec<(i64, Vec<SocketAddr>)>,
    /// Coup en cours porté par une flèche (l'armure du Wither y est insensible)
    pub arrow: bool,
}

impl Server {
    // --- Commun -----------------------------------------------------------------------------

    /// Le tick d'un boss (il se déplace seul : la marche et le vol ordinaires sont sautés).
    pub(super) fn boss_tick(&mut self, m: &mut Mob, players: &[((f32, f32, f32), String)]) {
        let _ = players;
        match m.species {
            Species::Wither => self.wither_tick(m),
            Species::EnderDragon => self.dragon_tick(m),
            _ => {}
        }
    }

    /// Dégâts reçus par un boss (None : aucun).
    pub(super) fn boss_damage(&mut self, id: i64, damage: f32, by: Attacker) -> Option<f32> {
        let m = self.mobs.get(&id)?;
        let (species, phase, health, max) = (m.species, m.ext.phase, m.health, m.max_health);
        let _ = by;
        match species {
            Species::Wither => {
                if phase == W_SPAWNING {
                    return None;
                }
                // (sous la moitié de sa vie : l'armure arrête les flèches)
                if health <= max / 2.0 && self.kin.fight.arrow {
                    return None;
                }
                Some(damage)
            }
            Species::EnderDragon => match phase {
                // (le coup qui l'achève, à la fin de son agonie)
                D_DEAD => Some(damage),
                D_DYING => None,
                _ => {
                    // En vol, les coups au corps portent moins (un quart, plus un) ; posé, tout
                    let damage = if phase == D_PERCHED {
                        damage
                    } else {
                        damage / 4.0 + 1.0
                    };
                    if damage >= health {
                        // Coup fatal : il entre en agonie au lieu de mourir aussitôt
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.health = 1.0;
                            m.ext.phase = D_DYING;
                            m.ext.phase_ticks = 0;
                        }
                        self.send_to_viewers(
                            id,
                            bedrock::ID_ACTOR_EVENT,
                            &bedrock::actor_event(id, bedrock::EVENT_ENDER_DRAGON_DEATH, 0),
                        );
                        return None;
                    }
                    Some(damage)
                }
            },
            _ => Some(damage),
        }
    }

    /// La barre de vie d'un boss chez les joueurs proches (rouge pour le dragon, violette pour
    /// le Wither), retirée quand ils s'éloignent ou qu'il meurt.
    pub(super) fn boss_bar(&mut self, id: i64) {
        if self.refused_extras.contains(&bedrock::ID_BOSS_EVENT) {
            return;
        }
        let shown = self
            .mobs
            .get(&id)
            .filter(|m| m.dead.is_none() && m.ext.phase != D_DEAD)
            .map(|m| (m.pos, m.species, (m.health / m.max_health).clamp(0.0, 1.0)));
        let range = if shown.map(|s| s.1 == Species::EnderDragon).unwrap_or(false) {
            192.0
        } else {
            64.0
        };
        let near: Vec<SocketAddr> = match shown {
            Some((pos, _, _)) => self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined
                        && c.stage == Stage::InGame
                        && (c.pos.0 - pos.0).powi(2) + (c.pos.2 - pos.2).powi(2) < range * range
                })
                .map(|(a, _)| *a)
                .collect(),
            None => Vec::new(),
        };
        let before = match self.kin.fight.bars.iter().position(|b| b.0 == id) {
            Some(i) => self.kin.fight.bars.remove(i).1,
            None => Vec::new(),
        };
        for a in before.iter().filter(|a| !near.contains(a)) {
            self.send(a, bedrock::ID_BOSS_EVENT, &bedrock::boss_hide(id));
        }
        if let Some((_, species, ratio)) = shown {
            let (title, color) = if species == Species::Wither {
                ("Wither", 5)
            } else {
                ("Ender Dragon", 5)
            };
            for a in &near {
                self.send(
                    a,
                    bedrock::ID_BOSS_EVENT,
                    &bedrock::boss_show(id, title, ratio, color),
                );
            }
            self.kin.fight.bars.push((id, near));
        }
    }

    // --- Le Wither ----------------------------------------------------------------------------

    /// Un crâne de wither squelette vient d'être posé en `at` : s'il complète un T de sable des
    /// âmes coiffé de trois crânes, le Wither naît. Vrai s'il est né.
    pub(in crate::server) fn try_build_wither(&mut self, at: (i32, i32, i32)) -> bool {
        let name = |s: &Self, p: (i32, i32, i32)| {
            s.block_name_of(s.world.get(p.0, p.1, p.2))
                .unwrap_or_default()
        };
        if name(self, at) != "minecraft:wither_skeleton_skull" {
            return false;
        }
        let soul = |s: &Self, p: (i32, i32, i32)| {
            matches!(
                name(s, p).as_str(),
                "minecraft:soul_sand" | "minecraft:soul_soil"
            )
        };
        let skull = |s: &Self, p: (i32, i32, i32)| name(s, p) == "minecraft:wither_skeleton_skull";
        for (dx, dz) in [(1, 0), (0, 1)] {
            for off in -1..=1 {
                // (le crâne du milieu, et le haut du T en dessous)
                let c = (at.0 - off * dx, at.1, at.2 - off * dz);
                let side = |k: i32, y: i32| (c.0 + k * dx, y, c.2 + k * dz);
                let heads = (-1..=1).all(|k| skull(self, side(k, c.1)));
                let arms = (-1..=1).all(|k| soul(self, side(k, c.1 - 1)));
                let foot = soul(self, (c.0, c.1 - 2, c.2));
                if !(heads && arms && foot) || self.mobs.len() >= MAX_MOBS {
                    continue;
                }
                let air = self.world.air;
                let mut parts: Vec<(i32, i32, i32)> = (-1..=1)
                    .flat_map(|k| [side(k, c.1), side(k, c.1 - 1)])
                    .collect();
                parts.push((c.0, c.1 - 2, c.2));
                for p in parts {
                    self.send_near(
                        (p.0 as f32 + 0.5, p.1 as f32 + 0.5, p.2 as f32 + 0.5),
                        bedrock::ID_LEVEL_EVENT,
                        &bedrock::level_event(
                            bedrock::LEVEL_EVENT_DESTROY,
                            (p.0 as f32, p.1 as f32, p.2 as f32),
                            self.world.get(p.0, p.1, p.2) as i32,
                        ),
                    );
                    self.change_block(p, air);
                }
                let id = self.add_mob(
                    Species::Wither,
                    (c.0 as f32 + 0.5, (c.1 - 2) as f32, c.2 as f32 + 0.5),
                );
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.natural = false;
                    m.ext.phase = W_SPAWNING;
                    m.ext.timer = WITHER_BIRTH;
                    m.health = m.max_health / 3.0;
                    m.yaw = if dx == 1 { 0.0 } else { 90.0 };
                }
                let pos = (c.0 as f32 + 0.5, (c.1 - 2) as f32, c.2 as f32 + 0.5);
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("spawn", pos, "minecraft:wither", false, -1),
                );
                return true;
            }
        }
        false
    }

    fn wither_tick(&mut self, m: &mut Mob) {
        if m.ext.phase == W_SPAWNING {
            // Il grandit, invulnérable : sa vie monte jusqu'au maximum, puis il explose
            m.vel = (0.0, 0.0, 0.0);
            m.ext.timer = m.ext.timer.saturating_sub(1);
            m.health = (m.max_health
                * (1.0 - m.ext.timer as f32 / WITHER_BIRTH as f32 * 2.0 / 3.0))
                .min(m.max_health);
            if m.ext.timer.is_multiple_of(20) {
                m.refresh = true;
                self.boss_bar(m.id);
            }
            if m.ext.timer == 0 {
                m.ext.phase = W_FIGHT;
                m.health = m.max_health;
                m.refresh = true;
                self.booms
                    .push((m.id, (m.pos.0, m.pos.1 + 1.5, m.pos.2), 7.0, "le Wither"));
            }
            return;
        }
        // Il se soigne d'un point par seconde
        if self.tick.is_multiple_of(20) {
            m.health = (m.health + 1.0).min(m.max_health);
            self.boss_bar(m.id);
        }
        // Sa cible : le joueur le plus proche à 64 blocs
        let target = self
            .clients
            .iter()
            .filter(|(_, c)| Self::kin_fair(c))
            .map(|(a, c)| (*a, c.id, (c.pos.0, c.pos.1 - EYE, c.pos.2)))
            .filter(|(_, _, p)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2) < 64.0 * 64.0)
            .min_by(|a, b| {
                ((a.2 .0 - m.pos.0).powi(2) + (a.2 .2 - m.pos.2).powi(2))
                    .total_cmp(&((b.2 .0 - m.pos.0).powi(2) + (b.2 .2 - m.pos.2).powi(2)))
            });
        let aim = target.map(|t| t.1).unwrap_or(0);
        if aim != m.aim {
            m.aim = aim;
            m.refresh = true;
        }
        // Sous la moitié de sa vie (une fois) : il appelle des wither squelettes
        if m.health <= m.max_health / 2.0 && m.ext.summon == 0 {
            m.ext.summon = 1;
            m.refresh = true;
            for k in 0..3 {
                let a = k as f32 * std::f32::consts::TAU / 3.0;
                let at = (m.pos.0 + a.cos() * 2.0, m.pos.1, m.pos.2 + a.sin() * 2.0);
                if let Some(y) =
                    self.surface_y(at.0.floor() as i32, at.2.floor() as i32, at.1 as i32)
                {
                    let id = self.add_mob(Species::WitherSkeleton, (at.0, y as f32, at.2));
                    if let (Some(s), Some((a, _, _))) = (self.mobs.get_mut(&id), target) {
                        s.attack = Some(Prey::Player(a));
                    }
                }
            }
        }
        // Où il veut être : au-dessus de sa cible (cinq blocs), à une dizaine de blocs ; sans
        // cible, il dérive lentement
        let want = match target {
            Some((_, _, p)) => {
                let (dx, dz) = (m.pos.0 - p.0, m.pos.2 - p.2);
                let d = (dx * dx + dz * dz).sqrt().max(0.1);
                let keep = if d > 10.0 { 10.0 } else { d.max(6.0) };
                (p.0 + dx / d * keep, p.1 + 5.0, p.2 + dz / d * keep)
            }
            None => {
                if m.ext.aim_at.is_none() || self.mob_rng.below(100) == 0 {
                    let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                    m.ext.aim_at =
                        Some((m.pos.0 + a.cos() * 8.0, m.pos.1, m.pos.2 + a.sin() * 8.0));
                }
                m.ext.aim_at.unwrap_or(m.pos)
            }
        };
        let (dx, dy, dz) = (want.0 - m.pos.0, want.1 - m.pos.1, want.2 - m.pos.2);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let speed = if d > 1.0 { 0.3 } else { 0.0 };
        m.vel = (
            m.vel.0 * 0.5 + dx / d.max(0.1) * speed * 0.5,
            m.vel.1 * 0.5 + dy / d.max(0.1) * speed * 0.5,
            m.vel.2 * 0.5 + dz / d.max(0.1) * speed * 0.5,
        );
        if let Some((_, _, p)) = target {
            m.yaw = (-(p.0 - m.pos.0))
                .atan2(p.2 - m.pos.2)
                .to_degrees()
                .rem_euclid(360.0);
        }
        let before = m.pos;
        self.fly_physics(m);
        // Gêné par des blocs : il les casse (sauf l'indestructible)
        let stuck =
            (m.pos.0 - before.0).abs() + (m.pos.1 - before.1).abs() + (m.pos.2 - before.2).abs()
                < 0.01
                && speed > 0.0;
        if stuck && self.cfg.mob_griefing && self.tick.is_multiple_of(10) {
            self.wither_breaks(m.pos);
        }
        // Ses têtes tirent : un crâne par seconde environ, un sur trois bleu (plus lent, plus fort)
        m.bite_in = m.bite_in.saturating_sub(1);
        if let (Some((_, _, p)), 0) = (target, m.bite_in) {
            let aim = (p.0, p.1 + 1.0, p.2);
            if self.clear_shot((m.pos.0, m.pos.1 + 3.0, m.pos.2), aim) {
                m.bite_in = 20 + self.mob_rng.below(20);
                let blue = self.mob_rng.below(3) == 0;
                let kind = if blue {
                    "minecraft:wither_skull_dangerous"
                } else {
                    "minecraft:wither_skull"
                };
                if let Some(shot) = self.mob_shoots(m, kind, aim, 8.0, "le Wither") {
                    if let Some(s) = self.shots.get_mut(&shot) {
                        s.power = 1.0;
                        s.tipped = Some((WITHER, 1, 200));
                        if blue {
                            s.vel = (s.vel.0 * 0.5, s.vel.1 * 0.5, s.vel.2 * 0.5);
                        }
                    }
                }
            }
        }
    }

    /// Le Wither casse les blocs autour de son corps (3 × 4 × 3).
    fn wither_breaks(&mut self, pos: (f32, f32, f32)) {
        let air = self.world.air;
        let (x, y, z) = (
            pos.0.floor() as i32,
            pos.1.floor() as i32,
            pos.2.floor() as i32,
        );
        for dx in -1..=1 {
            for dy in 0..=3 {
                for dz in -1..=1 {
                    let p = (x + dx, y + dy, z + dz);
                    let state = self.world.get(p.0, p.1, p.2);
                    if state == air || self.is_water(state) {
                        continue;
                    }
                    let name = self.block_name_of(state).unwrap_or_default();
                    if super::super::shots::indestructible(&name) || name.ends_with("lava") {
                        continue;
                    }
                    self.send_near(
                        (p.0 as f32 + 0.5, p.1 as f32 + 0.5, p.2 as f32 + 0.5),
                        bedrock::ID_LEVEL_EVENT,
                        &bedrock::level_event(
                            bedrock::LEVEL_EVENT_DESTROY,
                            (p.0 as f32, p.1 as f32, p.2 as f32),
                            state as i32,
                        ),
                    );
                    self.change_block(p, air);
                }
            }
        }
    }

    // --- L'Ender Dragon -----------------------------------------------------------------------

    /// La fontaine de roche mère au centre de l'île : le haut de sa colonne.
    fn fountain_top(&self) -> Option<i32> {
        let bedrock = self.world.generator().blocks.bedrock;
        (0..=150)
            .rev()
            .find(|y| self.world.get(0, *y, 0) == bedrock)
    }

    fn dragon_tick(&mut self, m: &mut Mob) {
        let tick = self.tick;
        m.ext.phase_ticks += 1;
        let top = self.fountain_top().unwrap_or(62);
        let perch = (0.5, top as f32 + 1.0, 0.5);
        // Les cristaux le soignent (un point toutes les demi-secondes), le plus proche à 32 blocs
        if m.ext.phase < D_DYING && tick.is_multiple_of(10) {
            let crystal = self
                .mobs
                .values()
                .filter(|c| c.species == Species::EndCrystal && c.dead.is_none())
                .map(|c| {
                    (
                        c.id,
                        (c.pos.0 - m.pos.0).powi(2)
                            + (c.pos.1 - m.pos.1).powi(2)
                            + (c.pos.2 - m.pos.2).powi(2),
                    )
                })
                .filter(|c| c.1 < 32.0 * 32.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|c| c.0);
            m.ext.master = crystal;
            if crystal.is_some() && m.health < m.max_health {
                m.health = (m.health + 1.0).min(m.max_health);
            }
        }
        if tick.is_multiple_of(20) {
            self.boss_bar(m.id);
        }
        let players: Vec<(SocketAddr, i64, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| Self::kin_fair(c))
            .map(|(a, c)| (*a, c.id, (c.pos.0, c.pos.1 - EYE, c.pos.2)))
            .filter(|(_, _, p)| p.0 * p.0 + p.2 * p.2 < 150.0 * 150.0)
            .collect();
        let speed = match m.ext.phase {
            D_DYING => {
                // Il s'élève, des éclats de lumière, et l'expérience tombe
                m.vel = (0.0, 0.05, 0.0);
                m.pos.1 += 0.05;
                let total = if self.kin.fight.killed { 500 } else { 12_000 };
                if m.ext.phase_ticks.is_multiple_of(5) {
                    let share = total / (DRAGON_DYING as i32 / 5);
                    self.drop_xp((m.pos.0, m.pos.1, m.pos.2), share);
                }
                if m.ext.phase_ticks >= DRAGON_DYING {
                    m.ext.phase = D_DEAD;
                    self.thorned.push((m.id, 1.0e6));
                    self.dragon_defeated();
                }
                return;
            }
            D_DEAD => return,
            D_CIRCLE => {
                let reached = m
                    .ext
                    .aim_at
                    .map(|a| {
                        (a.0 - m.pos.0).powi(2) + (a.1 - m.pos.1).powi(2) + (a.2 - m.pos.2).powi(2)
                            < 10.0 * 10.0
                    })
                    .unwrap_or(true);
                if reached {
                    let crystals = self
                        .mobs
                        .values()
                        .filter(|c| c.species == Species::EndCrystal && c.dead.is_none())
                        .count() as u32;
                    // Au point suivant : se poser (une chance sur cristaux + 3), fondre sur un
                    // joueur (une sur cinq), ou continuer sa ronde
                    if self.mob_rng.below(crystals + 3) == 0 && m.ext.phase_ticks > 200 {
                        m.ext.phase = D_LANDING;
                        m.ext.phase_ticks = 0;
                    } else if !players.is_empty() && self.mob_rng.below(5) == 0 {
                        m.ext.phase = D_STRAFE;
                        m.ext.phase_ticks = 0;
                        m.ext.goal = None;
                    }
                    let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                    let r = 40.0 + self.mob_rng.unit() as f32 * 25.0;
                    m.ext.aim_at = Some((
                        a.cos() * r,
                        top as f32 + 25.0 + self.mob_rng.unit() as f32 * 20.0,
                        a.sin() * r,
                    ));
                }
                0.6
            }
            D_STRAFE => {
                let prey = players
                    .iter()
                    .min_by(|a, b| {
                        ((a.2 .0 - m.pos.0).powi(2) + (a.2 .2 - m.pos.2).powi(2))
                            .total_cmp(&((b.2 .0 - m.pos.0).powi(2) + (b.2 .2 - m.pos.2).powi(2)))
                    })
                    .copied();
                match prey {
                    Some((_, _, p)) if m.ext.phase_ticks < 400 => {
                        m.ext.aim_at = Some((p.0, p.1 + 12.0, p.2));
                        let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
                        if d2 < 48.0 * 48.0
                            && self.clear_shot(
                                (m.pos.0, m.pos.1 + 2.0, m.pos.2),
                                (p.0, p.1 + 1.0, p.2),
                            )
                        {
                            if let Some(shot) = self.mob_shoots(
                                m,
                                "minecraft:dragon_fireball",
                                (p.0, p.1 + 0.5, p.2),
                                6.0,
                                "l'Ender Dragon",
                            ) {
                                if let Some(s) = self.shots.get_mut(&shot) {
                                    s.power = 0.0;
                                }
                            }
                            m.ext.phase = D_CIRCLE;
                            m.ext.aim_at = None;
                        }
                    }
                    _ => {
                        m.ext.phase = D_CIRCLE;
                        m.ext.aim_at = None;
                    }
                }
                0.7
            }
            D_LANDING => {
                // D'abord au-dessus de la fontaine, puis il descend s'y poser
                let above = (perch.0, perch.1 + 20.0, perch.2);
                let over = (m.pos.0 - perch.0).powi(2) + (m.pos.2 - perch.2).powi(2) < 4.0 * 4.0;
                m.ext.aim_at = Some(if over { perch } else { above });
                if over && (m.pos.1 - perch.1).abs() < 1.0 {
                    m.ext.phase = D_PERCHED;
                    m.ext.phase_ticks = 0;
                    m.pos = perch;
                }
                if m.ext.phase_ticks > 600 {
                    m.ext.phase = D_TAKEOFF;
                }
                if over {
                    0.3
                } else {
                    0.6
                }
            }
            D_PERCHED => {
                m.vel = (0.0, 0.0, 0.0);
                m.pos = perch;
                let near = players
                    .iter()
                    .filter(|(_, _, p)| {
                        (p.0 - perch.0).powi(2) + (p.2 - perch.2).powi(2) < 20.0 * 20.0
                    })
                    .min_by(|a, b| {
                        ((a.2 .0).powi(2) + (a.2 .2).powi(2))
                            .total_cmp(&((b.2 .0).powi(2) + (b.2 .2).powi(2)))
                    })
                    .copied();
                if let Some((_, _, p)) = near {
                    m.yaw = (-(p.0 - m.pos.0))
                        .atan2(p.2 - m.pos.2)
                        .to_degrees()
                        .rem_euclid(360.0);
                }
                // Il souffle devant lui toutes les cinq secondes
                if m.ext.phase_ticks % 100 == 40 {
                    let yaw = m.yaw.to_radians();
                    let at = (
                        m.pos.0 - yaw.sin() * 6.0,
                        m.pos.1,
                        m.pos.2 + yaw.cos() * 6.0,
                    );
                    self.dragon_breath(at);
                    self.send_near(
                        m.pos,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound("roar", m.pos, "minecraft:ender_dragon", false, -1),
                    );
                }
                // Il repart au bout de dix à vingt secondes, ou si personne n'est là
                if m.ext.phase_ticks > 200 + self.mob_rng.below(200)
                    || near.is_none() && m.ext.phase_ticks > 60
                {
                    m.ext.phase = D_TAKEOFF;
                    m.ext.phase_ticks = 0;
                }
                self.dragon_wings(m, &players);
                return;
            }
            _ => {
                // Il redécolle droit vers le haut, puis reprend sa ronde
                m.ext.aim_at = Some((perch.0 + 10.0, perch.1 + 30.0, perch.2));
                if m.pos.1 > perch.1 + 20.0 {
                    m.ext.phase = D_CIRCLE;
                    m.ext.phase_ticks = 0;
                    m.ext.aim_at = None;
                }
                0.5
            }
        };
        // Il file vers son point (sans heurter les blocs : il les survole)
        let want = m.ext.aim_at.unwrap_or((0.0, top as f32 + 30.0, 0.0));
        let (dx, dy, dz) = (want.0 - m.pos.0, want.1 - m.pos.1, want.2 - m.pos.2);
        let d = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
        let turn = 0.08;
        m.vel = (
            m.vel.0 * (1.0 - turn) + dx / d * speed * turn,
            m.vel.1 * (1.0 - turn) + dy / d * speed * turn,
            m.vel.2 * (1.0 - turn) + dz / d * speed * turn,
        );
        let v = (m.vel.0 * m.vel.0 + m.vel.1 * m.vel.1 + m.vel.2 * m.vel.2).sqrt();
        if v > speed {
            m.vel = (
                m.vel.0 / v * speed,
                m.vel.1 / v * speed,
                m.vel.2 / v * speed,
            );
        }
        m.pos = (
            m.pos.0 + m.vel.0,
            (m.pos.1 + m.vel.1).max(top as f32 - 4.0),
            m.pos.2 + m.vel.2,
        );
        if m.vel.0.abs() + m.vel.2.abs() > 0.01 {
            m.yaw = (-m.vel.0).atan2(m.vel.2).to_degrees().rem_euclid(360.0);
        }
        m.on_ground = false;
        self.dragon_wings(m, &players);
    }

    /// Les joueurs dans le corps du dragon : frappés et projetés (cinq points, toutes les demi-
    /// secondes au plus).
    fn dragon_wings(&mut self, m: &mut Mob, players: &[(SocketAddr, i64, (f32, f32, f32))]) {
        m.bite_in = m.bite_in.saturating_sub(1);
        if m.bite_in > 0 {
            return;
        }
        for (a, pid, p) in players {
            let (dx, dz) = (p.0 - m.pos.0, p.2 - m.pos.2);
            let d2 = dx * dx + dz * dz;
            if d2 < 5.0 * 5.0 && p.1 > m.pos.1 - 2.0 && p.1 < m.pos.1 + 5.0 {
                m.bite_in = 10;
                self.hurt_from(a, 5.0, Cause::Mob("l'Ender Dragon"), m.pos);
                if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                    let d = d2.sqrt().max(0.1);
                    self.send(
                        a,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(*pid, (dx / d * 1.6, 0.6, dz / d * 1.6)),
                    );
                }
            }
        }
    }

    /// Le souffle du dragon : un nuage violet au sol qui blesse cinq secondes.
    pub(in crate::server) fn dragon_breath(&mut self, at: (f32, f32, f32)) {
        let ground = self
            .surface_y(at.0.floor() as i32, at.2.floor() as i32, at.1 as i32)
            .map(|y| y as f32)
            .unwrap_or(at.1);
        let at = (at.0, ground, at.2);
        self.kin.fight.clouds.push((at, self.tick + 100));
        let dim = self.world.generator().kind.dimension() as u8;
        self.send_near(
            at,
            bedrock::ID_SPAWN_PARTICLE_EFFECT,
            &bedrock::spawn_particle_effect(dim, at, "minecraft:dragon_breath_lingering"),
        );
    }

    /// Une fois par seconde, dans l'End : le combat (premier dragon, cristaux, renaissance,
    /// souffle au sol).
    pub(super) fn fight_tick(&mut self) {
        // Le souffle au sol : six points (dégâts instantanés) par seconde à qui s'y tient
        let tick = self.tick;
        self.kin.fight.clouds.retain(|c| c.1 > tick);
        for (at, _) in self.kin.fight.clouds.clone() {
            let inside: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| Self::kin_fair(c))
                .filter(|(_, c)| {
                    (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 3.0 * 3.0
                        && (c.pos.1 - EYE - at.1).abs() < 2.0
                })
                .map(|(a, _)| *a)
                .collect();
            for a in inside {
                self.give_effect(&a, INSTANT_DAMAGE, 0, 1, true);
            }
            let dim = self.world.generator().kind.dimension() as u8;
            self.send_near(
                at,
                bedrock::ID_SPAWN_PARTICLE_EFFECT,
                &bedrock::spawn_particle_effect(dim, at, "minecraft:dragon_breath_lingering"),
            );
        }
        // Les barres des Withers (le dragon s'en charge lui-même)
        let withers: Vec<i64> = self.kin.fight.bars.iter().map(|b| b.0).collect();
        for id in withers {
            if self.mobs.get(&id).map(|m| m.dead.is_some()).unwrap_or(true) {
                self.boss_bar(id);
            }
        }
        if self.world.generator().kind != crate::world::generator::Kind::End {
            return;
        }
        if !self.kin.fight.loaded {
            self.kin.fight.loaded = true;
            let text = std::fs::read_to_string(
                std::path::Path::new(&self.cfg.world_dir).join("dragon.txt"),
            )
            .unwrap_or_default();
            self.kin.fight.started = text.lines().any(|l| l.trim() == "started");
            self.kin.fight.killed = text.lines().any(|l| l.trim() == "killed");
            self.kin.fight.gateways = text
                .lines()
                .filter_map(|l| l.trim().strip_prefix("gateway "))
                .filter_map(|n| n.parse().ok())
                .filter(|n| *n < 20)
                .collect();
        }
        // Personne près de l'île : rien
        let watched = self
            .clients
            .values()
            .any(|c| Self::kin_fair(c) && c.pos.0 * c.pos.0 + c.pos.2 * c.pos.2 < 150.0 * 150.0);
        if !watched || self.data.is_none() {
            return;
        }
        let dragon = self
            .mobs
            .values()
            .any(|m| m.species == Species::EnderDragon && m.dead.is_none());
        if dragon {
            return;
        }
        if !self.kin.fight.killed {
            // Le premier combat : les cristaux sur leurs piliers, et le dragon
            if !self.kin.fight.started {
                self.place_pillar_crystals();
                self.kin.fight.started = true;
                self.save_fight();
            }
            self.spawn_dragon();
            return;
        }
        // Après sa défaite : quatre cristaux posés autour du portail le font renaître
        let top = self.fountain_top().unwrap_or(62);
        let ritual: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::EndCrystal
                    && m.dead.is_none()
                    && m.pos.0.abs() < 4.5
                    && m.pos.2.abs() < 4.5
                    && (m.pos.1 - (top - 2) as f32).abs() < 3.0
            })
            .map(|m| m.id)
            .collect();
        if ritual.len() >= 4 {
            for id in ritual {
                self.thorned.push((id, 1.0e6));
            }
            self.place_pillar_crystals();
            self.set_exit_portal(false);
            self.spawn_dragon();
        }
    }

    fn spawn_dragon(&mut self) {
        let top = self.fountain_top().unwrap_or(62);
        let id = self.add_mob(Species::EnderDragon, (0.5, top as f32 + 40.0, 40.5));
        if let Some(m) = self.mobs.get_mut(&id) {
            m.natural = false;
            // (pas enregistré : un dragon toujours en vie renaît au redémarrage)
            m.transient = true;
            m.ext.phase = D_CIRCLE;
        }
        let pos = (0.5, top as f32 + 40.0, 40.5);
        for a in self.clients.keys().copied().collect::<Vec<_>>() {
            self.send(
                &a,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("roar", pos, "minecraft:ender_dragon", false, -1),
            );
        }
    }

    /// Un cristal sur chaque pilier qui n'en a plus (sur une roche mère, comme dans le jeu).
    fn place_pillar_crystals(&mut self) {
        let bedrock = self.world.generator().blocks.bedrock;
        for i in 0..PILLARS {
            let (x, y, z) = pillar_top(i);
            let at = (x as f32 + 0.5, (y + 2) as f32, z as f32 + 0.5);
            let has = self.mobs.values().any(|m| {
                m.species == Species::EndCrystal
                    && m.dead.is_none()
                    && (m.pos.0 - at.0).abs() < 2.0
                    && (m.pos.2 - at.2).abs() < 2.0
                    && (m.pos.1 - at.1).abs() < 3.0
            });
            if has {
                continue;
            }
            self.change_block((x, y + 1, z), bedrock);
            let id = self.add_mob(Species::EndCrystal, at);
            if let Some(m) = self.mobs.get_mut(&id) {
                m.natural = false;
            }
        }
    }

    /// Le dragon est vaincu : le portail de retour s'allume, l'œuf apparaît la première fois.
    fn dragon_defeated(&mut self) {
        let first = !self.kin.fight.killed;
        self.kin.fight.killed = true;
        // Une passerelle de plus vers les îles lointaines (vingt au plus)
        let order = crate::world::end::gateway_order(self.world.generator().seed);
        if let Some(next) = order
            .iter()
            .copied()
            .find(|g| !self.kin.fight.gateways.contains(g))
        {
            self.kin.fight.gateways.push(next);
            self.place_gateway(crate::world::end::gateway(next));
        }
        self.save_fight();
        self.set_exit_portal(true);
        if first {
            if let (Some(top), Some(egg)) = (
                self.fountain_top(),
                self.data
                    .as_ref()
                    .and_then(|d| d.default_state("minecraft:dragon_egg")),
            ) {
                self.change_block((0, top + 1, 0), egg);
            }
        }
    }

    /// Le portail de retour, au centre de la fontaine : allumé ou éteint.
    fn set_exit_portal(&mut self, lit: bool) {
        let Some(top) = self.fountain_top() else {
            return;
        };
        let Some(portal) = self
            .data
            .as_ref()
            .and_then(|d| d.default_state("minecraft:end_portal"))
        else {
            return;
        };
        let base = top - 3;
        let state = if lit { portal } else { self.world.air };
        for x in -3i32..=3 {
            for z in -3i32..=3 {
                let far = ((x * x + z * z) as f64).sqrt();
                if far <= 2.5 && (x, z) != (0, 0) {
                    self.change_block((x, base, z), state);
                }
            }
        }
    }

    fn save_fight(&self) {
        let mut text = String::new();
        if self.kin.fight.started {
            text.push_str("started\n");
        }
        if self.kin.fight.killed {
            text.push_str("killed\n");
        }
        for g in &self.kin.fight.gateways {
            text.push_str(&format!("gateway {}\n", g));
        }
        let path = std::path::Path::new(&self.cfg.world_dir).join("dragon.txt");
        crate::background::DISK.run(move || {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
            if let Err(e) = std::fs::write(&path, text) {
                warn!("Combat contre le dragon non enregistré : {}", e);
            }
        });
    }

    /// Cristal de l'End frappé : il explose (et blesse le dragon qu'il soignait).
    pub(super) fn crystal_hit(&mut self, id: i64) -> Option<f32> {
        let m = self.mobs.get(&id)?;
        if m.dead.is_some() {
            return None;
        }
        let pos = m.pos;
        let healed: Vec<i64> = self
            .mobs
            .values()
            .filter(|d| {
                d.species == Species::EnderDragon && d.ext.master == Some(id) && d.dead.is_none()
            })
            .map(|d| d.id)
            .collect();
        for d in healed {
            if let Some(dm) = self.mobs.get_mut(&d) {
                if dm.ext.phase < D_DYING {
                    dm.health = (dm.health - 10.0).max(1.0);
                }
            }
            self.boss_bar(d);
        }
        self.booms
            .push((id, (pos.0, pos.1, pos.2), 6.0, "un cristal de l'End"));
        Some(1.0e6)
    }

    /// Clic avec un cristal de l'End sur de l'obsidienne ou de la roche mère : il y est posé.
    /// Vrai si l'objet tenu en était un.
    pub(in crate::server) fn place_end_crystal(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
    ) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "end_crystal" {
            return false;
        }
        let survival = c.mode.takes_damage();
        let base = self
            .block_name_of(self.world.get(pos.0, pos.1, pos.2))
            .unwrap_or_default();
        if base != "minecraft:obsidian" && base != "minecraft:bedrock" {
            return true;
        }
        let air = self.world.air;
        if self.world.get(pos.0, pos.1 + 1, pos.2) != air
            || self.world.get(pos.0, pos.1 + 2, pos.2) != air
        {
            return true;
        }
        let at = (pos.0 as f32 + 0.5, (pos.1 + 1) as f32, pos.2 as f32 + 0.5);
        if self.mobs.values().any(|m| {
            m.dead.is_none()
                && (m.pos.0 - at.0).abs() < 1.0
                && (m.pos.2 - at.2).abs() < 1.0
                && (m.pos.1 - at.1).abs() < 2.0
        }) || self.mobs.len() >= MAX_MOBS
        {
            return true;
        }
        let id = self.add_mob(Species::EndCrystal, at);
        if let Some(m) = self.mobs.get_mut(&id) {
            m.natural = false;
        }
        if survival {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
                c.inv_touched = true;
            }
            self.send_inventory(addr);
        }
        true
    }

    /// Données d'entité du Wither : ses ticks d'invulnérabilité (48) et la cible de sa tête
    /// centrale (49).
    pub(super) fn wither_meta(m: &Mob) -> Vec<(u32, bedrock::Meta)> {
        if m.species != Species::Wither {
            return Vec::new();
        }
        let invulnerable = if m.ext.phase == W_SPAWNING {
            m.ext.timer as i32
        } else {
            0
        };
        vec![
            (48, bedrock::Meta::Int(invulnerable)),
            (49, bedrock::Meta::Long(m.aim)),
            (50, bedrock::Meta::Long(0)),
            (51, bedrock::Meta::Long(0)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crystals_sit_on_the_pillars() {
        // (les mêmes que le générateur de l'End : le premier à 42 blocs à l'est, haut de 76)
        assert_eq!(pillar_top(0), (42, 76, 0));
        assert_eq!(pillar_top(9).1, 76 + 27);
        for i in 0..PILLARS {
            let (x, _, z) = pillar_top(i);
            let r = ((x * x + z * z) as f64).sqrt();
            assert!((r - 42.0).abs() < 1.0);
        }
    }
}
