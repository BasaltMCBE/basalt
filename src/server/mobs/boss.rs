//! Boss (à venir).
use super::*;

#[derive(Clone, Debug, Default)]
pub(in crate::server) struct Fight;

impl Server {
    pub(super) fn boss_tick(&mut self, _m: &mut Mob, _players: &[((f32, f32, f32), String)]) {}
    pub(super) fn boss_damage(&mut self, _id: i64, damage: f32, _by: Attacker) -> Option<f32> {
        Some(damage)
    }
    pub(super) fn boss_bar(&mut self, _id: i64) {}
    pub(super) fn fight_tick(&mut self) {}
    pub(in crate::server) fn try_build_wither(&mut self, _at: (i32, i32, i32)) -> bool {
        false
    }
}
