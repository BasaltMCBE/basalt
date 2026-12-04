//! Vol plané en élytres, et fusées qui l'accélèrent.
//!
//! Le jeu du joueur calcule lui-même le vol : il annonce qu'il commence à planer (drapeau 32
//! de PlayerAuthInput) et qu'il cesse (33). Le serveur vérifie qu'il porte des élytres en
//! état, montre le vol aux autres (indicateur 32), laisse passer la vitesse et l'absence de
//! sol au contrôle des déplacements, use les élytres d'un point par seconde (elles cessent
//! de porter à 1 point) et ne compte pas de chute pendant le vol.
//!
//! Une fusée utilisée en plein vol pousse le joueur dans le sens de son regard le temps de
//! sa combustion : le serveur lui envoie sa nouvelle vitesse à chaque tick (calcul du jeu :
//! la vitesse se rapproche de moitié, à chaque tick, de 1,5 bloc par tick dans le sens du
//! regard).

use std::net::SocketAddr;

use super::*;

/// Indicateur « plane en élytres » des données d'entité
pub(super) const FLAG_GLIDING: i64 = 1 << 32;
/// Durabilité des élytres : elles cessent de porter quand il ne leur reste qu'un point
const ELYTRA_DURABILITY: u16 = 432;
/// Vitesse horizontale tolérée en vol plané (blocs par seconde : un piqué en approche 70)
pub(super) const SPEED_GLIDING: f32 = 80.0;

impl Server {
    /// Des élytres en état portées par ce joueur ?
    fn elytra_ready(&self, c: &Client) -> bool {
        let chest = c.inv.armor.slots[1];
        !chest.is_empty() && self.data.as_ref().and_then(|d| d.item_by_id(chest.id)).map(|i| i.name == "minecraft:elytra").unwrap_or(false) && chest.damage + 1 < ELYTRA_DURABILITY
    }

    /// Drapeaux de saisie du joueur : début (32) et fin (33) du vol plané.
    pub(super) fn glide_input(&mut self, addr: &SocketAddr, moves: &[i32]) {
        let (start, stop) = (moves.contains(&32), moves.contains(&33));
        if !start && !stop {
            return;
        }
        let Some(c) = self.clients.get(addr) else { return };
        let was = c.gliding;
        let now = start && !stop && c.dead.is_none() && c.riding.is_none() && !c.mode.is_spectator() && self.elytra_ready(c);
        if let Some(c) = self.clients.get_mut(addr) {
            c.gliding = now;
            c.fall_peak = None;
            if !now {
                c.rocket_until = 0;
            }
        }
        // (refusé : son jeu reçoit des indicateurs sans le vol, et se remet à tomber)
        if now != was || (start && !now) {
            self.show_using(addr);
        }
    }

    /// Le vol plané cesse (au sol, dans l'eau, élytres usées, mort) : chez lui et chez les autres.
    pub(super) fn stop_gliding(&mut self, addr: &SocketAddr) {
        match self.clients.get_mut(addr) {
            Some(c) if c.gliding => {
                c.gliding = false;
                c.rocket_until = 0;
            }
            _ => return,
        }
        self.show_using(addr);
    }

    /// Fusée en main, clic dans le vide en plein vol : elle part et pousse le joueur. Vrai si
    /// l'objet tenu est une fusée (hors vol, elle ne fait rien : le jeu ne la lance pas).
    pub(super) fn use_rocket(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self.clients.get(addr) else { return false };
        if self.held_name(c) != "firework_rocket" {
            return false;
        }
        if !c.gliding || c.rocket_until > tick {
            return true;
        }
        let (at, survival) = (c.pos, c.mode.takes_damage());
        // Durée de combustion d'une fusée de vol 1 : 10 × (vol + 1) ticks, plus un peu de hasard
        let burn = 20 + self.mob_rng.below(6) as u64 + self.mob_rng.below(7) as u64;
        if let Some(c) = self.clients.get_mut(addr) {
            c.rocket_until = tick + burn;
            c.fly_free_until = tick + burn + FLY_GRACE;
            if survival {
                c.inv.consume_held();
                c.inv_touched = true;
            }
        }
        if survival {
            self.send_inventory(addr);
            self.show_held(addr);
        }
        self.send_near(at, bedrock::ID_LEVEL_SOUND_EVENT, &bedrock::level_sound("launch", at, "", false, -1));
        true
    }

    /// Chaque tick : usure des élytres, poussée des fusées.
    pub(super) fn flight_tick(&mut self) {
        let tick = self.tick;
        let gliders: Vec<SocketAddr> = self.clients.iter().filter(|(_, c)| c.gliding).map(|(a, _)| *a).collect();
        for addr in gliders {
            let Some(c) = self.clients.get(&addr) else { continue };
            if c.dead.is_some() || !self.elytra_ready(c) {
                self.stop_gliding(&addr);
                continue;
            }
            // Une usure par seconde de vol (la solidité l'espace, comme pour une armure)
            let survival = c.mode.takes_damage();
            if survival && self.cfg.vanilla.durability && tick % 20 == 0 {
                let unbreaking = crate::item::banner::enchants_of(&c.inv.armor.slots[1]).level(crate::item::enchant::UNBREAKING) as u32;
                if self.mob_rng.below(unbreaking + 1) == 0 {
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.inv.armor.slots[1].damage = (c.inv.armor.slots[1].damage + 1).min(ELYTRA_DURABILITY - 1);
                        c.inv_touched = true;
                    }
                    self.send_inventory(&addr);
                }
            }
            let Some(c) = self.clients.get(&addr) else { continue };
            if c.rocket_until > tick && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                let (yaw, pitch) = (c.yaw.to_radians(), c.pitch.to_radians());
                let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
                let v = c.vel;
                let push = |l: f32, v: f32| v + l * 0.1 + (l * 1.5 - v) * 0.5;
                let motion = (push(look.0, v.0), push(look.1, v.1), push(look.2, v.2));
                let id = c.id;
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.vel = motion;
                }
                self.send(&addr, bedrock::ID_SET_ACTOR_MOTION, &bedrock::set_actor_motion(id, motion));
            }
        }
    }
}
