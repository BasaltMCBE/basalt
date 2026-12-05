//! Portails du Nether et de l'End, et passerelles de l'End.
//!
//! Le serveur allume et éteint les portails, et prévient les plugins quand un joueur en
//! franchit un (`PlayerPortalEvent`, annulable). Le portail de l'End mène, comme dans le jeu,
//! à l'End du monde (`<monde>_the_end`, créé au premier passage) sur sa plateforme
//! d'obsidienne ; le portail de retour ramène au lit, ou au point d'apparition. Les
//! passerelles (gateways) relient l'île centrale aux îles lointaines. Le portail du Nether
//! mène au Nether du monde (`<monde>_nether`, créé au premier passage), huit fois plus près du
//! centre, et en revient huit fois plus loin ; on ressort par le portail le plus proche du
//! point d'arrivée, ou par un portail ouvert pour l'occasion. Un écouteur qui annule
//! l'événement, ou qui déplace le joueur (MultiWorld par exemple), remplace le voyage du jeu.

use super::*;
use crate::world::generator::Kind;

/// Plus grand côté intérieur d'un portail du Nether (comme dans le jeu).
const MAX_SIDE: i32 = 21;
/// Temps passé dans un portail du Nether avant de le franchir, en survie (quatre secondes).
const WARMUP: u16 = 80;
/// Marque : ce joueur a déjà franchi le portail où il se tient.
const CROSSED: u16 = u16::MAX;

impl Server {
    fn portal_name(&self, state: u32) -> Option<&str> {
        self.data.as_ref().and_then(|d| d.block_name(state))
    }

    fn obsidian(&self, p: (i32, i32, i32)) -> bool {
        self.portal_name(self.world.get(p.0, p.1, p.2)) == Some("minecraft:obsidian")
    }

    fn portal_kind(&self, state: u32) -> Option<&'static str> {
        match self.portal_name(state) {
            Some("minecraft:portal") => Some("nether"),
            Some("minecraft:end_portal") => Some("end"),
            Some("minecraft:end_gateway") => Some("gateway"),
            _ => None,
        }
    }

    /// Un feu vient de prendre en `p`. S'il est dans un cadre d'obsidienne complet (de 2 × 3 à
    /// 21 × 21 à l'intérieur), le cadre se remplit : le portail du Nether est allumé.
    pub(super) fn try_nether_portal(&mut self, p: (i32, i32, i32)) -> bool {
        let air = self.world.air;
        let inside = |s: &Self, q: (i32, i32, i32)| {
            let state = s.world.get(q.0, q.1, q.2);
            state == air || s.is_fire(state)
        };
        for (axis, (dx, dz)) in [("x", (1, 0)), ("z", (0, 1))] {
            // Le bas du cadre, puis son bord gauche
            let mut y0 = p.1;
            while p.1 - y0 < MAX_SIDE && inside(self, (p.0, y0 - 1, p.2)) {
                y0 -= 1;
            }
            let mut left = 0;
            while left > -MAX_SIDE
                && inside(self, (p.0 + (left - 1) * dx, y0, p.2 + (left - 1) * dz))
            {
                left -= 1;
            }
            let at = |i: i32, y: i32| (p.0 + (left + i) * dx, y, p.2 + (left + i) * dz);
            let width = (0..=MAX_SIDE)
                .take_while(|i| inside(self, at(*i, y0)))
                .count() as i32;
            let height = (0..=MAX_SIDE)
                .take_while(|j| inside(self, at(0, y0 + *j)))
                .count() as i32;
            if !(2..=MAX_SIDE).contains(&width) || !(3..=MAX_SIDE).contains(&height) {
                continue;
            }
            let hollow = (0..width).all(|i| (0..height).all(|j| inside(self, at(i, y0 + j))));
            let framed = (0..width)
                .all(|i| self.obsidian(at(i, y0 - 1)) && self.obsidian(at(i, y0 + height)))
                && (0..height)
                    .all(|j| self.obsidian(at(-1, y0 + j)) && self.obsidian(at(width, y0 + j)));
            if !hollow || !framed {
                continue;
            }
            let Some(portal) = self.data.as_ref().and_then(|d| {
                d.state_from_spec(&format!("minecraft:portal[portal_axis={}]", axis))
            }) else {
                return false;
            };
            for i in 0..width {
                for j in 0..height {
                    let q = at(i, y0 + j);
                    self.fires.remove(&q);
                    if self.world.set(q.0, q.1, q.2, portal) {
                        self.broadcast(
                            bedrock::ID_UPDATE_BLOCK,
                            &bedrock::update_block(q.0, q.1, q.2, portal),
                            None,
                        );
                    }
                }
            }
            self.world.portals.insert(at(0, y0));
            self.save_portals();
            return true;
        }
        false
    }

    /// Un bloc vient de disparaître en `pos` : le portail du Nether qui le touchait (cadre
    /// cassé, ou un de ses blocs retiré) s'éteint en entier.
    pub(super) fn portal_broken(&mut self, pos: (i32, i32, i32)) {
        let is_portal = |s: &Self, q: (i32, i32, i32)| {
            s.portal_name(s.world.get(q.0, q.1, q.2)) == Some("minecraft:portal")
        };
        let around = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        let mut queue: Vec<(i32, i32, i32)> = around
            .iter()
            .map(|d| (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2))
            .filter(|q| is_portal(self, *q))
            .collect();
        let air = self.world.air;
        let mut done = 0;
        while let Some(q) = queue.pop() {
            if done >= 1000 || !is_portal(self, q) {
                continue;
            }
            done += 1;
            if self.world.set(q.0, q.1, q.2, air) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(q.0, q.1, q.2, air),
                    None,
                );
            }
            queue.extend(around.iter().map(|d| (q.0 + d.0, q.1 + d.1, q.2 + d.2)));
        }
        if done > 0 {
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("glass", at, "", false, -1),
            );
        }
    }

    /// Œil de l'Ender posé sur un cadre de portail de l'End. Quand les douze cadres d'un
    /// anneau portent leur œil, le portail s'ouvre. Vrai si l'objet tenu était un œil et le
    /// bloc visé un cadre.
    pub(super) fn use_ender_eye(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "ender_eye" {
            return false;
        }
        let survival = c.mode.takes_damage();
        let state = self.world.get(pos.0, pos.1, pos.2);
        if self.portal_name(state) != Some("minecraft:end_portal_frame") {
            return false;
        }
        let Some(d) = self.data.clone() else {
            return true;
        };
        if d.prop(state, "end_portal_eye_bit") == Some(Prop::Int(1)) {
            return true;
        }
        let Some(filled) = d.with_props(state, &[("end_portal_eye_bit", Prop::Int(1))]) else {
            return true;
        };
        self.change_block(pos, filled);
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("block.end_portal_frame.fill", centre, "", false, -1),
        );
        if survival {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
                c.inv_touched = true;
            }
            self.send_inventory(addr);
            self.show_held(addr);
        }
        // L'anneau : un carré de 3 × 3 entouré de douze cadres. Ce cadre est sur l'un de ses
        // côtés : on cherche le coin du carré parmi les positions possibles.
        let eyed = |s: &Self, q: (i32, i32, i32)| {
            let st = s.world.get(q.0, q.1, q.2);
            s.portal_name(st) == Some("minecraft:end_portal_frame")
                && d.prop(st, "end_portal_eye_bit") == Some(Prop::Int(1))
        };
        for cx in pos.0 - 3..=pos.0 + 1 {
            for cz in pos.2 - 3..=pos.2 + 1 {
                // (coin nord-ouest de l'intérieur : cx..cx+2, cz..cz+2)
                let ring = (0..3).all(|i| {
                    eyed(self, (cx + i, pos.1, cz - 1))
                        && eyed(self, (cx + i, pos.1, cz + 3))
                        && eyed(self, (cx - 1, pos.1, cz + i))
                        && eyed(self, (cx + 3, pos.1, cz + i))
                });
                if !ring {
                    continue;
                }
                let Some(portal) = d.default_state("minecraft:end_portal") else {
                    return true;
                };
                for i in 0..3 {
                    for j in 0..3 {
                        self.change_block((cx + i, pos.1, cz + j), portal);
                    }
                }
                let at = (cx as f32 + 1.5, pos.1 as f32 + 0.5, cz as f32 + 1.5);
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("block.end_portal.spawn", at, "", false, -1),
                );
                return true;
            }
        }
        true
    }

    /// Chaque tick : un joueur qui se tient dans un portail le franchit — tout de suite en
    /// créatif ou dans un portail de l'End, au bout de quatre secondes dans un portail du
    /// Nether en survie. Les plugins sont prévenus une fois ; le serveur ne déplace personne.
    pub(super) fn portals_tick(&mut self) {
        let mut crossed: Vec<(SocketAddr, &'static str, (i32, i32, i32))> = Vec::new();
        let standing: Vec<(SocketAddr, (i32, i32, i32), bool, u16)> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            .map(|(a, c)| {
                (
                    *a,
                    (
                        c.pos.0.floor() as i32,
                        (c.pos.1 - player_eye_height() + 0.1).floor() as i32,
                        c.pos.2.floor() as i32,
                    ),
                    c.mode.takes_damage(),
                    c.in_portal,
                )
            })
            .collect();
        for (addr, feet, survival, mut time) in standing {
            let kind = [feet, (feet.0, feet.1 + 1, feet.2)]
                .iter()
                .find_map(|q| self.portal_kind(self.world.get(q.0, q.1, q.2)))
                .or_else(|| self.gateway_touched(&addr).map(|_| "gateway"));
            match kind {
                None => time = 0,
                Some(_) if time == CROSSED => {}
                Some(kind) => {
                    time += 1;
                    if kind != "nether" || !survival || time >= WARMUP {
                        time = CROSSED;
                        crossed.push((addr, kind, feet));
                    }
                }
            }
            if let Some(c) = self.clients.get_mut(&addr) {
                c.in_portal = time;
            }
        }
        let here = self.realm.clone();
        for (addr, kind, feet) in crossed {
            self.enter(&here);
            if !self.clients.contains_key(&addr) {
                continue;
            }
            let mut stopped = false;
            if self.plugins.listens("PlayerPortalEvent") {
                let block = self.block_json(self.world.get(feet.0, feet.1, feet.2), feet);
                let out = self.fire(
                    "PlayerPortalEvent",
                    vec![
                        ("player", self.name_json(&addr)),
                        ("portal", Json::Str(kind.to_string())),
                        ("world", Json::Str(self.realm.clone())),
                        ("block", block),
                    ],
                );
                stopped = cancelled(&out);
            }
            // (un écouteur a pu l'emmener ailleurs : c'est alors lui qui décide)
            self.enter(&here);
            if stopped || !self.clients.contains_key(&addr) {
                continue;
            }
            match kind {
                "nether" => self.through_nether_portal(&addr),
                "end" if self.world.generator().kind == Kind::End => self.leave_end(&addr),
                "end" => self.go_to_end(&addr),
                "gateway" => {
                    let is_gate = |s: &Self, q: &(i32, i32, i32)| {
                        s.portal_name(s.world.get(q.0, q.1, q.2)) == Some("minecraft:end_gateway")
                    };
                    let inside = [feet, (feet.0, feet.1 + 1, feet.2)]
                        .into_iter()
                        .find(|q| is_gate(self, q));
                    if let Some(gate) = inside.or_else(|| self.gateway_touched(&addr)) {
                        self.through_gateway(&addr, gate);
                    }
                }
                _ => {}
            }
        }
        self.enter(&here);
    }

    /// La passerelle que touche ce joueur (sur le côté, la tête ou les pieds), s'il y en a une.
    fn gateway_touched(&self, addr: &SocketAddr) -> Option<(i32, i32, i32)> {
        if self.world.generator().kind != Kind::End {
            return None;
        }
        let c = self.clients.get(addr)?;
        let feet = c.pos.1 - player_eye_height();
        for dx in [-0.45f32, 0.0, 0.45] {
            for dz in [-0.45f32, 0.0, 0.45] {
                for dy in [0.1f32, 1.0, 1.7] {
                    let q = (
                        (c.pos.0 + dx).floor() as i32,
                        (feet + dy).floor() as i32,
                        (c.pos.2 + dz).floor() as i32,
                    );
                    if self.portal_name(self.world.get(q.0, q.1, q.2))
                        == Some("minecraft:end_gateway")
                    {
                        return Some(q);
                    }
                }
            }
        }
        None
    }

    /// Le monde de l'End de ce monde : `<monde>_the_end`.
    fn end_of(&self, realm: &str) -> String {
        format!("{}_the_end", realm)
    }

    /// Le monde d'où l'on vient quand on est dans cet End ou ce Nether : `<monde>` pour
    /// `<monde>_the_end` ou `<monde>_nether` s'il est ouvert, le monde principal sinon.
    pub(super) fn home_of_end(&self, realm: &str) -> String {
        realm
            .strip_suffix("_the_end")
            .or_else(|| realm.strip_suffix("_nether"))
            .filter(|home| self.world_names().iter().any(|n| n == home))
            .map(|h| h.to_string())
            .unwrap_or_else(|| self.main_realm.clone())
    }

    /// Un joueur franchit le portail de l'End depuis la surface : il arrive sur la plateforme
    /// d'obsidienne de l'End du monde (créé au premier passage, avec la même graine).
    fn go_to_end(&mut self, addr: &SocketAddr) {
        let back = self.realm.clone();
        let target = self
            .world_names()
            .into_iter()
            .find(|n| n.eq_ignore_ascii_case(&self.end_of(&back)));
        let target = match target {
            Some(t) => t,
            None => {
                let name = self.end_of(&back);
                let seed = (self.world.generator().seed as i64).to_string();
                if let Err(e) = self.load_realm(&name, Some("end"), Some(&seed)) {
                    warn!("L'End du monde « {} » n'a pas pu être ouvert : {}", back, e);
                    return;
                }
                info!("L'End du monde « {} » est ouvert : {}", back, name);
                name
            }
        };
        self.enter(&target);
        let arrival = self.end_platform();
        self.enter(&back);
        self.move_player(addr, &target, Some(arrival));
        self.enter(&back);
    }

    /// La plateforme d'obsidienne de l'End (5 × 5, trois blocs d'air au-dessus), reposée à
    /// chaque arrivée comme dans le jeu. Rend où se tient celui qui arrive (hauteur des yeux).
    pub(super) fn end_platform(&mut self) -> (f32, f32, f32) {
        let (x0, y0, z0) = crate::world::end::PLATFORM;
        let obsidian = self
            .data
            .as_ref()
            .and_then(|d| d.default_state("minecraft:obsidian"))
            .unwrap_or(self.world.generator().blocks.stone);
        let air = self.world.air;
        for x in x0 - 2..=x0 + 2 {
            for z in z0 - 2..=z0 + 2 {
                for y in y0 - 1..=y0 + 3 {
                    let want = if y == y0 - 1 || y == y0 {
                        obsidian
                    } else {
                        air
                    };
                    if self.world.get(x, y, z) != want {
                        self.change_block((x, y, z), want);
                    }
                }
            }
        }
        (
            x0 as f32 + 0.5,
            (y0 + 1) as f32 + player_eye_height(),
            z0 as f32 + 0.5,
        )
    }

    /// Un joueur quitte l'End (portail de retour, ou réapparition après sa mort), ou réapparaît
    /// après sa mort au Nether : il revient à son lit dans le monde d'où vient cet End ou ce
    /// Nether, ou au point d'apparition de ce monde.
    pub(super) fn leave_end(&mut self, addr: &SocketAddr) {
        let back = self.realm.clone();
        let home = self.home_of_end(&back);
        if home == back {
            return;
        }
        let main = self.main_realm.clone();
        let bed = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .filter(|d| {
                if d.spawn_world.is_empty() {
                    home == main
                } else {
                    d.spawn_world == home
                }
            })
            .and_then(|d| d.spawn);
        if !self.enter(&home) {
            return;
        }
        let at = bed
            .filter(|(x, y, z)| {
                self.portal_name(self.world.get(*x, *y, *z)) == Some("minecraft:bed")
            })
            .map(|(x, y, z)| {
                (
                    x as f32 + 0.5,
                    y as f32 + 0.5625 + player_eye_height(),
                    z as f32 + 0.5,
                )
            })
            .unwrap_or_else(|| self.spawn_point());
        self.enter(&back);
        self.move_player(addr, &home, Some(at));
        self.enter(&back);
    }

    /// La passerelle de l'End (`gateway`) en `pos` : une passerelle et ses blocs de roche mère
    /// (une croix au-dessus et au-dessous, une pointe plus loin), comme dans le jeu.
    pub(super) fn place_gateway(&mut self, pos: (i32, i32, i32)) {
        let Some(gate) = self
            .data
            .as_ref()
            .and_then(|d| d.default_state("minecraft:end_gateway"))
        else {
            return;
        };
        let (bedrock, air) = (self.world.generator().blocks.bedrock, self.world.air);
        for dx in -1i32..=1 {
            for dy in -2i32..=2 {
                for dz in -1i32..=1 {
                    let (same_x, same_z, middle, tip) = (dx == 0, dz == 0, dy == 0, dy.abs() == 2);
                    let state = if same_x && same_z && middle {
                        gate
                    } else if middle {
                        air
                    } else if tip && same_x && same_z {
                        bedrock
                    } else if (same_x || same_z) && !tip {
                        bedrock
                    } else {
                        continue;
                    };
                    self.change_block((pos.0 + dx, pos.1 + dy, pos.2 + dz), state);
                }
            }
        }
    }

    /// Un joueur (ou sa perle) traverse la passerelle en `gate`. Depuis l'île centrale, elle
    /// mène à plus de 1 024 blocs, sur une île lointaine (une petite île est créée s'il n'y a
    /// rien), et y ouvre la passerelle du retour ; depuis là-bas, elle ramène près de la
    /// passerelle de l'île centrale tournée vers elle.
    pub(super) fn through_gateway(&mut self, addr: &SocketAddr, gate: (i32, i32, i32)) {
        let Some(old) = self.clients.get(addr).map(|c| c.pos) else {
            return;
        };
        let far = (gate.0 as f64).hypot(gate.2 as f64);
        let arrival = if far < 400.0 {
            let Some((exit, bare)) = self
                .world
                .generator()
                .end()
                .map(|e| e.gateway_exit((gate.0 as f64 + 0.5, gate.2 as f64 + 0.5)))
            else {
                return;
            };
            let (x, y, z) = exit;
            if bare {
                // Rien de ce côté : une petite île de pierre de l'End
                let stone = self
                    .data
                    .as_ref()
                    .and_then(|d| d.default_state("minecraft:end_stone"))
                    .unwrap_or(self.world.generator().blocks.stone);
                for dx in -4i32..=4 {
                    for dz in -4i32..=4 {
                        let r = dx * dx + dz * dz;
                        for depth in 1..=3 {
                            if r <= 16 - 4 * (depth - 1)
                                && self.world.get(x + dx, y - depth, z + dz) != stone
                            {
                                self.change_block((x + dx, y - depth, z + dz), stone);
                            }
                        }
                    }
                }
            }
            let back_gate = (x, y + 9, z);
            if self.portal_name(self.world.get(back_gate.0, back_gate.1, back_gate.2))
                != Some("minecraft:end_gateway")
            {
                self.place_gateway(back_gate);
            }
            (
                x as f32 + 0.5,
                y as f32 + player_eye_height(),
                z as f32 + 0.5,
            )
        } else {
            // Le retour : la passerelle de l'île centrale la plus proche de cette direction
            let (ux, uz) = (gate.0 as f64 / far, gate.2 as f64 / far);
            let i = (0..20).max_by(|a, b| {
                let dot = |i: usize| {
                    let (gx, _, gz) = crate::world::end::gateway(i);
                    gx as f64 * ux + gz as f64 * uz
                };
                dot(*a).total_cmp(&dot(*b))
            });
            let (gx, gy, gz) = crate::world::end::gateway(i.unwrap_or(0));
            let shrink = 1.0 - 4.0 / crate::world::end::GATEWAY_RADIUS;
            let (tx, tz) = (
                (gx as f64 * shrink).floor() as i32,
                (gz as f64 * shrink).floor() as i32,
            );
            let ground = self.world.highest(tx, tz, &|st| self.blocks_movement(st));
            let y = if ground < 0 || ground > gy - 3 {
                gy - 2
            } else {
                ground + 1
            };
            (
                tx as f32 + 0.5,
                y as f32 + player_eye_height(),
                tz as f32 + 0.5,
            )
        };
        self.send_near(
            old,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("teleport", old, "", false, -1),
        );
        self.teleport(addr, arrival);
        self.send_near(
            arrival,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("teleport", arrival, "", false, -1),
        );
        if let Some(c) = self.clients.get_mut(addr) {
            c.in_portal = CROSSED;
            c.fall_peak = None;
        }
    }

    /// Un joueur frappe le cadre en `pos` : s'il porte encore l'élytre d'un navire de l'End,
    /// elle tombe à ses pieds et le cadre reste vide (pour de bon : c'est enregistré).
    pub(super) fn take_from_frame(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) {
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return;
        };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        if (c.pos.0 - centre.0).powi(2)
            + (c.pos.1 - centre.1).powi(2)
            + (c.pos.2 - centre.2).powi(2)
            > 8.0 * 8.0
            || !self.world.structure_frame(pos)
            || self.portal_name(self.world.get(pos.0, pos.1, pos.2)) != Some("minecraft:frame")
        {
            return;
        }
        self.world.take_frame(pos);
        self.save_frames_taken();
        self.broadcast(
            bedrock::ID_BLOCK_ACTOR_DATA,
            &bedrock::block_actor_data(pos, &crate::world::item_frame_tag(pos, None)),
            None,
        );
        if let Some(id) = self.item_id("elytra") {
            self.drop_item(centre, (0.0, 0.1, 0.0), id, 1, 10);
        }
    }

    /// Enregistre les cadres vidés de ce monde (`cadres-vides.txt`).
    pub(super) fn save_frames_taken(&self) {
        let text: String = self
            .world
            .frames_taken()
            .iter()
            .map(|(x, y, z)| format!("{} {} {}\n", x, y, z))
            .collect();
        let path = std::path::Path::new(&self.cfg.world_dir).join("cadres-vides.txt");
        crate::background::DISK.run(move || {
            if let Err(e) = std::fs::write(&path, text) {
                warn!("Cadres vidés non enregistrés : {}", e);
            }
        });
    }

    /// Relit les cadres vidés de ce monde.
    pub(super) fn load_frames_taken(&mut self) {
        let text = std::fs::read_to_string(
            std::path::Path::new(&self.cfg.world_dir).join("cadres-vides.txt"),
        )
        .unwrap_or_default();
        for line in text.lines() {
            let n: Vec<i32> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z] = n[..] {
                self.world.take_frame((x, y, z));
            }
        }
    }

    /// Un joueur franchit un portail du Nether. De la surface, il arrive au Nether du monde
    /// (`<monde>_nether`, créé au premier passage avec la même graine) à un huitième de sa
    /// distance au centre ; du Nether, il revient au monde d'où vient ce Nether, huit fois
    /// plus loin. Il ressort par le portail le plus proche de ce point, ou par un portail
    /// neuf (voir `portal_exit`).
    fn through_nether_portal(&mut self, addr: &SocketAddr) {
        let back = self.realm.clone();
        let Some(pos) = self.clients.get(addr).map(|c| c.pos) else {
            return;
        };
        let from_nether = self.world.generator().kind == Kind::Nether;
        let target = if from_nether {
            let home = self.home_of_end(&back);
            if home == back {
                return;
            }
            home
        } else {
            let wanted = format!("{}_nether", back);
            match self
                .world_names()
                .into_iter()
                .find(|n| n.eq_ignore_ascii_case(&wanted))
            {
                Some(t) => t,
                None => {
                    let seed = (self.world.generator().seed as i64).to_string();
                    if let Err(e) = self.load_realm(&wanted, Some("nether"), Some(&seed)) {
                        warn!(
                            "Le Nether du monde « {} » n'a pas pu être ouvert : {}",
                            back, e
                        );
                        return;
                    }
                    info!("Le Nether du monde « {} » est ouvert : {}", back, wanted);
                    wanted
                }
            }
        };
        let scale = if from_nether { 8.0 } else { 0.125 };
        let limit = 29_999_000.0;
        let (tx, tz) = (
            (pos.0 as f64 * scale).clamp(-limit, limit).floor() as i32,
            (pos.2 as f64 * scale).clamp(-limit, limit).floor() as i32,
        );
        let ty = (pos.1 - player_eye_height()).floor() as i32;
        if !self.enter(&target) {
            self.enter(&back);
            return;
        }
        let arrival = self.portal_exit((tx, ty, tz));
        self.enter(&back);
        self.move_player(addr, &target, Some(arrival));
        self.enter(&back);
    }

    /// Le portail du Nether par lequel ressortir près de `want`, dans le monde où se trouve le
    /// serveur : le plus proche à moins de 128 blocs (16 au Nether) parmi ceux qui sont connus
    /// ou dans les chunks en mémoire ; sinon un portail neuf, posé sur un sol dégagé à moins de
    /// 16 blocs, ou à défaut sur une plateforme d'obsidienne creusée dans la roche (comme dans
    /// le jeu). Rend où se tient celui qui arrive (hauteur des yeux).
    pub(super) fn portal_exit(&mut self, want: (i32, i32, i32)) -> (f32, f32, f32) {
        let (x, y, z) = want;
        let nether = self.world.generator().kind == Kind::Nether;
        let reach = if nether { 16 } else { 128 };
        let is_portal = |s: &Self, q: (i32, i32, i32)| {
            s.portal_name(s.world.get(q.0, q.1, q.2)) == Some("minecraft:portal")
        };
        // 1. Un portail existant
        let mut seen: Vec<(i32, i32, i32)> = self
            .world
            .portals
            .iter()
            .copied()
            .filter(|p| (p.0 - x).abs() <= reach && (p.2 - z).abs() <= reach)
            .collect();
        for cx in (x - reach) >> 4..=(x + reach) >> 4 {
            for cz in (z - reach) >> 4..=(z + reach) >> 4 {
                let found = self.world.find_blocks(cx, cz, &|st| {
                    self.portal_name(st) == Some("minecraft:portal")
                });
                seen.extend(
                    found
                        .into_iter()
                        .filter(|p| (p.0 - x).abs() <= reach && (p.2 - z).abs() <= reach),
                );
            }
        }
        let mut stale = false;
        let mut best: Option<((i32, i32, i32), i64)> = None;
        for p in seen {
            if !is_portal(self, p) {
                stale |= self.world.portals.remove(&p);
                continue;
            }
            let d =
                ((p.0 - x) as i64).pow(2) + ((p.1 - y) as i64).pow(2) + ((p.2 - z) as i64).pow(2);
            if best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((p, d));
            }
        }
        if let Some(((px, mut py, pz), _)) = best {
            while is_portal(self, (px, py - 1, pz)) {
                py -= 1;
            }
            if self.world.portals.insert((px, py, pz)) || stale {
                self.save_portals();
            }
            return (
                px as f32 + 0.5,
                py as f32 + player_eye_height(),
                pz as f32 + 0.5,
            );
        }
        // 2. Un sol dégagé : quatre blocs de large (le cadre), cinq de haut, un pas de libre
        // devant et derrière
        let air = self.world.air;
        let open = |s: &Self, q: (i32, i32, i32)| {
            let st = s.world.get(q.0, q.1, q.2);
            st == air
                || (!s.blocks_movement(st) && !s.is_water(st) && !s.is_lava(st) && !s.is_fire(st))
        };
        let fits = |s: &Self, bx: i32, by: i32, bz: i32| {
            (-1..=2).all(|i| {
                s.blocks_movement(s.world.get(bx + i, by - 1, bz))
                    && !s.is_lava(s.world.get(bx + i, by - 1, bz))
                    && (0..=3).all(|h| open(s, (bx + i, by + h, bz)))
                    && (0..=2).all(|h| {
                        open(s, (bx + i, by + h, bz - 1)) && open(s, (bx + i, by + h, bz + 1))
                    })
            })
        };
        let (lo, hi) = if nether {
            (32, 120)
        } else {
            (crate::world::MIN_Y + 1, crate::world::MAX_Y - 5)
        };
        let mut spot = None;
        'search: for r in (0i32..=16).step_by(2) {
            for dx in (-r..=r).step_by(2) {
                for dz in (-r..=r).step_by(2) {
                    if dx.abs().max(dz.abs()) != r {
                        continue;
                    }
                    let (bx, bz) = (x + dx, z + dz);
                    if nether {
                        // (au plus près de la hauteur voulue)
                        for dy in 0..=(hi - lo) {
                            for by in [y - dy, y + dy] {
                                if (lo..=hi).contains(&by) && fits(self, bx, by, bz) {
                                    spot = Some((bx, by, bz));
                                    break 'search;
                                }
                            }
                        }
                    } else {
                        let top = self.world.highest(bx, bz, &|st| self.blocks_movement(st));
                        if (lo..=hi).contains(&(top + 1)) && fits(self, bx, top + 1, bz) {
                            spot = Some((bx, top + 1, bz));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (bx, by, bz) = spot.unwrap_or_else(|| {
            // 3. Rien : une plateforme d'obsidienne de part et d'autre, à une hauteur raisonnable
            let by = if nether {
                y.clamp(70, 110)
            } else {
                y.clamp(70, crate::world::MAX_Y - 10)
            };
            (x, by, z)
        });
        let Some(d) = self.data.clone() else {
            return (
                bx as f32 + 1.0,
                by as f32 + player_eye_height(),
                bz as f32 + 0.5,
            );
        };
        let (Some(obsidian), Some(portal)) = (
            d.default_state("minecraft:obsidian"),
            d.state_from_spec("minecraft:portal[portal_axis=x]"),
        ) else {
            return (
                bx as f32 + 1.0,
                by as f32 + player_eye_height(),
                bz as f32 + 0.5,
            );
        };
        if spot.is_none() {
            for i in -1..=2 {
                for side in [-1, 1] {
                    self.change_block((bx + i, by - 1, bz + side), obsidian);
                    for h in 0..=2 {
                        self.change_block((bx + i, by + h, bz + side), air);
                    }
                }
            }
        }
        for i in -1..=2 {
            for h in -1..=3 {
                let frame = i == -1 || i == 2 || h == -1 || h == 3;
                self.change_block((bx + i, by + h, bz), if frame { obsidian } else { portal });
            }
        }
        self.world.portals.insert((bx, by, bz));
        self.save_portals();
        (
            bx as f32 + 1.0,
            by as f32 + player_eye_height(),
            bz as f32 + 0.5,
        )
    }

    /// Enregistre les portails du Nether connus de ce monde (`portails.txt`).
    pub(super) fn save_portals(&self) {
        let text: String = self
            .world
            .portals
            .iter()
            .map(|(x, y, z)| format!("{} {} {}\n", x, y, z))
            .collect();
        let path = std::path::Path::new(&self.cfg.world_dir).join("portails.txt");
        crate::background::DISK.run(move || {
            if let Err(e) = std::fs::write(&path, text) {
                warn!("Portails non enregistrés : {}", e);
            }
        });
    }

    /// Relit les portails du Nether connus de ce monde.
    pub(super) fn load_portals(&mut self) {
        let text =
            std::fs::read_to_string(std::path::Path::new(&self.cfg.world_dir).join("portails.txt"))
                .unwrap_or_default();
        for line in text.lines() {
            let n: Vec<i32> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z] = n[..] {
                self.world.portals.insert((x, y, z));
            }
        }
    }
}
