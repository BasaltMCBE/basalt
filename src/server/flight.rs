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

impl Server {
    /// Des élytres en état portées par ce joueur ?
    fn elytra_ready(&self, c: &Client) -> bool {
        let chest = c.inv.armor.slots[1];
        !chest.is_empty()
            && self
                .data
                .as_ref()
                .and_then(|d| d.item_by_id(chest.id))
                .map(|i| i.name == "minecraft:elytra")
                .unwrap_or(false)
            && chest.damage + 1 < ELYTRA_DURABILITY
    }

    /// Drapeaux de saisie du joueur : début (32) et fin (33) du vol plané.
    pub(super) fn glide_input(&mut self, addr: &SocketAddr, moves: &[i32]) {
        let (start, stop) = (moves.contains(&32), moves.contains(&33));
        if !start && !stop {
            return;
        }
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        let was = c.gliding;
        let now = start
            && !stop
            && c.dead.is_none()
            && c.riding.is_none()
            && !c.mode.is_spectator()
            && self.elytra_ready(c);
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
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "firework_rocket" {
            return false;
        }
        if !c.gliding || c.rocket_until > tick {
            // (pas lancée : le jeu, qui l'a déjà retirée de la main, la retrouve, au lieu d'une
            // fusée qui disparaît puis revient à la prochaine mise à jour de l'inventaire)
            self.send_inventory(addr);
            return true;
        }
        let (at, survival) = (c.pos, c.mode.takes_damage());
        let rocket = Self::held_rocket(c);
        // Durée de combustion : 10 × (vol + 1) ticks, plus un peu de hasard
        let burn = crate::item::firework::burn_ticks(&rocket)
            + self.mob_rng.below(6) as u64
            + self.mob_rng.below(7) as u64;
        if let Some(c) = self.clients.get_mut(addr) {
            c.rocket_until = tick + burn;
            if survival {
                c.inv.consume_held();
                c.inv_touched = true;
            }
        }
        if survival {
            self.send_inventory(addr);
            self.show_held(addr);
        }
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("launch", at, "", false, -1),
        );
        true
    }

    /// Clic sur un bloc avec une fusée en main (sans planer) : elle part du sol, monte en
    /// accélérant puis éclate. Vrai si l'objet tenu était une fusée.
    pub(super) fn launch_rocket(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        face: u8,
    ) -> bool {
        let tick = self.tick;
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "firework_rocket" || c.gliding {
            return false;
        }
        let survival = c.mode.takes_damage();
        let rocket = Self::held_rocket(c);
        let Some((x, y, z)) = bedrock::place_target(pos, face) else {
            return true;
        };
        if self.rockets.len() >= 256 {
            return true;
        }
        let id = self.next_id;
        self.next_id += 1;
        let at = (x as f32 + 0.5, y as f32 + 0.1, z as f32 + 0.5);
        // (10 × (vol + 1) ticks, plus un peu de hasard, comme dans le jeu)
        let burn = crate::item::firework::burn_ticks(&rocket)
            + self.mob_rng.below(6) as u64
            + self.mob_rng.below(7) as u64;
        let drift = (
            (self.mob_rng.below(100) as f32 - 50.0) * 0.00002,
            (self.mob_rng.below(100) as f32 - 50.0) * 0.00002,
        );
        let vel = (drift.0, 0.05, drift.1);
        // Ses explosions (« Fireworks ») : le jeu en tire les étincelles de l'éclatement
        let mut meta = bedrock::mob_metadata(0.25, 0.25, 0, 0, 1 << 49);
        meta.push((
            bedrock::META_FIREWORK_ITEM,
            bedrock::Meta::Nbt(crate::nbt::write_network(&crate::nbt::Tag::Compound(vec![
                (
                    "Fireworks".into(),
                    crate::item::firework::rocket_tag(&crate::item::firework::Rocket {
                        flight: rocket.flight,
                        explosions: rocket.explosions.clone(),
                    }),
                ),
            ]))),
        ));
        self.rockets.push((id, at, vel, tick + burn, rocket));
        self.use_one_held(addr, survival);
        self.send_near(
            at,
            bedrock::ID_ADD_ACTOR,
            &bedrock::add_actor(
                id,
                "minecraft:fireworks_rocket",
                at,
                vel,
                0.0,
                (1.0, 1.0),
                None,
                None,
                &meta,
            ),
        );
        // (la tête vers le haut, dans le sens du vol : sans tangage, le jeu la couche)
        let (yaw, pitch) = super::shots::heading(vel);
        // (la fusée garde l'ancien tangage, positif vers le haut, qui la dresse bien)
        let pitch = -pitch;
        self.send_near(
            at,
            bedrock::ID_MOVE_ACTOR_ABSOLUTE,
            &bedrock::move_actor_absolute(id, at, pitch, yaw, yaw, false),
        );
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("launch", at, "", false, -1),
        );
        true
    }

    /// La fusée tenue : celle de son étiquette, ou une fusée simple (vol 1, sans étoile).
    fn held_rocket(c: &Client) -> crate::item::firework::Rocket {
        crate::item::label::rocket(c.inv.held().label).unwrap_or_default()
    }

    /// Chaque tick : les fusées lancées du sol montent (×1,15 par tick, +0,04 vers le haut,
    /// comme dans le jeu), et éclatent à la fin de leur combustion.
    fn rockets_tick(&mut self) {
        if self.rockets.is_empty() {
            return;
        }
        let tick = self.tick;
        let mut done = Vec::new();
        for r in self.rockets.iter_mut() {
            let (_, pos, vel, until, _) = r;
            vel.0 *= 1.15;
            vel.2 *= 1.15;
            vel.1 += 0.04;
            pos.0 += vel.0;
            pos.1 += vel.1;
            pos.2 += vel.2;
            if tick >= *until {
                done.push(r.0);
            }
        }
        let moves: Vec<(i64, (f32, f32, f32), (f32, f32, f32))> =
            self.rockets.iter().map(|r| (r.0, r.1, r.2)).collect();
        for (id, at, vel) in moves {
            let (yaw, pitch) = super::shots::heading(vel);
            let pitch = -pitch;
            self.send_near(
                at,
                bedrock::ID_MOVE_ACTOR_ABSOLUTE,
                &bedrock::move_actor_absolute(id, at, pitch, yaw, yaw, false),
            );
        }
        for id in done {
            let Some(i) = self.rockets.iter().position(|r| r.0 == id) else {
                continue;
            };
            let (_, at, _, _, rocket) = self.rockets.remove(i);
            // Sans étoile, elle s'éteint sans éclat (comme dans le jeu)
            if !rocket.explosions.is_empty() {
                // ActorEvent 25 : la fusée éclate, avec les étincelles de ses explosions
                self.send_near(
                    at,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(id, 25, 0),
                );
                for e in &rocket.explosions {
                    let sound = if e.kind == 1 { "large.blast" } else { "blast" };
                    self.send_near(
                        at,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound(sound, at, "", false, -1),
                    );
                    if e.flicker {
                        self.send_near(
                            at,
                            bedrock::ID_LEVEL_SOUND_EVENT,
                            &bedrock::level_sound("twinkle", at, "", false, -1),
                        );
                    }
                }
                self.rocket_blast(at, &rocket);
            }
            self.send_near(at, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
    }

    /// L'éclat d'une fusée à étoiles blesse ce qui est à moins de 5 blocs : 5 + 2 par étoile,
    /// moins avec la distance (comme dans le jeu).
    fn rocket_blast(&mut self, at: (f32, f32, f32), rocket: &crate::item::firework::Rocket) {
        let players: Vec<(SocketAddr, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            .map(|(a, c)| (*a, (c.pos.0, c.pos.1 - EYE + 0.9, c.pos.2)))
            .collect();
        for (addr, p) in players {
            let dist = ((p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2)).sqrt();
            let damage = crate::item::firework::blast_damage(rocket, dist);
            if damage > 0.0 {
                self.hurt_kind = "death.fireworks";
                self.hurt_from(&addr, damage, Cause::Mob("fireworks_rocket"), at);
                self.hurt_kind = "";
            }
        }
        let mobs: Vec<(i64, (f32, f32, f32))> = self
            .mobs
            .values()
            .filter(|m| m.dead.is_none())
            .map(|m| (m.id, m.pos))
            .collect();
        for (id, p) in mobs {
            let dist =
                ((p.0 - at.0).powi(2) + (p.1 + 0.5 - at.1).powi(2) + (p.2 - at.2).powi(2)).sqrt();
            let damage = crate::item::firework::blast_damage(rocket, dist);
            if damage > 0.0 {
                self.hit_mob(id, at, damage, super::mobs::Attacker::Mob(id));
            }
        }
    }

    /// Chaque tick : usure des élytres, poussée des fusées.
    pub(super) fn flight_tick(&mut self) {
        let tick = self.tick;
        self.rockets_tick();
        let gliders: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.gliding)
            .map(|(a, _)| *a)
            .collect();
        for addr in gliders {
            let Some(c) = self.clients.get(&addr) else {
                continue;
            };
            if c.dead.is_some() || !self.elytra_ready(c) {
                self.stop_gliding(&addr);
                continue;
            }
            // Une usure par seconde de vol (la solidité l'espace, comme pour une armure)
            let survival = c.mode.takes_damage();
            if survival && self.cfg.vanilla.durability && tick.is_multiple_of(20) {
                let unbreaking = crate::item::banner::enchants_of(&c.inv.armor.slots[1])
                    .level(crate::item::enchant::UNBREAKING)
                    as u32;
                if self.mob_rng.below(unbreaking + 1) == 0
                    && !crate::item::label::unbreakable(c.inv.armor.slots[1].label)
                {
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.inv.armor.slots[1].damage =
                            (c.inv.armor.slots[1].damage + 1).min(ELYTRA_DURABILITY - 1);
                        c.inv_touched = true;
                    }
                    self.send_inventory(&addr);
                }
            }
            let Some(c) = self.clients.get(&addr) else {
                continue;
            };
            if c.rocket_until > tick && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
            {
                let (yaw, pitch) = (c.yaw.to_radians(), c.pitch.to_radians());
                let look = (
                    -yaw.sin() * pitch.cos(),
                    -pitch.sin(),
                    yaw.cos() * pitch.cos(),
                );
                let v = c.vel;
                let push = |l: f32, v: f32| v + l * 0.1 + (l * 1.5 - v) * 0.5;
                let motion = (push(look.0, v.0), push(look.1, v.1), push(look.2, v.2));
                let id = c.id;
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.vel = motion;
                }
                self.send(
                    &addr,
                    bedrock::ID_SET_ACTOR_MOTION,
                    &bedrock::set_actor_motion(id, motion),
                );
            }
        }
    }
}
