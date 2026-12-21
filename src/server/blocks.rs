//! Blocs : clic droit, changements de blocs et leurs suites (lits, décor, cloches,
//! leviers, liquides), vibrations.

use super::*;

impl Server {
    /// Un bruit que fait ce joueur, là où il se tient (pour les wardens).
    pub(super) fn vibrate(&mut self, addr: &SocketAddr, annoy: u32) {
        if let Some(c) = self.clients.get(addr) {
            if c.mode.takes_damage() {
                self.vibrations.push((
                    (c.pos.0, c.pos.1 - EYE, c.pos.2),
                    Some(mobs::Prey::Player(*addr)),
                    annoy,
                ));
            }
        }
    }

    pub(super) fn block_event(
        &mut self,
        event: &str,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
    ) -> bool {
        // (un bloc cassé ou posé fait du bruit : les wardens l'entendent)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        if !self.plugins.available() || self.plugins.catalog().plugins.is_empty() {
            return true;
        }
        let name = match self.clients.get(addr).and_then(|c| c.name.clone()) {
            Some(n) => n,
            None => return true,
        };
        let state = self.world.get(pos.0, pos.1, pos.2);
        let block = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .unwrap_or("")
            .to_string();
        let answers = self.emit(
            event,
            &[
                LVal::Player(name),
                LVal::Int(pos.0 as i64),
                LVal::Int(pos.1 as i64),
                LVal::Int(pos.2 as i64),
                LVal::Str(block),
            ],
        );
        !answers.contains(&LVal::Bool(false))
    }

    /// Fixe la couleur d'un lit posé et l'annonce aux joueurs proches.
    pub(super) fn set_bed_color(&mut self, pos: (i32, i32, i32), colour: u8) {
        if let Some(tile) = self.world.tiles.get_mut(pos) {
            tile.load_extra("color", &crate::nbt::Tag::Byte(colour as i8));
        }
        self.world.tiles.dirty = true;
        self.bed_colors.insert(pos, colour);
        // (ceux qui ne l'ont pas encore reçue l'auront au prochain passage de `sync_beds`)
        for c in self.clients.values_mut() {
            c.beds_seen.remove(&pos);
        }
    }

    /// Envoie tout de suite la couleur d'un lit aux joueurs qui ont son chunk, juste après le
    /// bloc lui-même : le jeu dessine un lit rouge tant qu'il ne la connaît pas, et attendre le
    /// prochain passage de `sync_beds` le montrait rouge pendant un tick (issue #3).
    pub(super) fn send_bed_color(&mut self, pos: (i32, i32, i32)) {
        let Some(&colour) = self.bed_colors.get(&pos) else {
            return;
        };
        let packet = bedrock::block_actor_data(pos, &bed_tag(pos, colour));
        let mut to = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if c.joined
                && c.stage == Stage::InGame
                && c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4))
            {
                c.beds_seen.insert(pos);
                to.push(*addr);
            }
        }
        for addr in to {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Annonce à chaque joueur les têtes et les bannières des chunks qu'il a reçus : sans
    /// leurs données, le jeu dessine une tête de face et une bannière sans couleur.
    pub(super) fn sync_decor(&mut self) {
        if self.world.tiles.decor().is_empty() {
            return;
        }
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        let decor: Vec<(i32, i32, i32)> = self.world.tiles.decor().iter().copied().collect();
        for (addr, c) in self.clients.iter_mut() {
            if !(c.joined && c.stage == Stage::InGame) {
                continue;
            }
            let delivered = &c.delivered;
            c.decor_seen
                .retain(|p| delivered.contains(&(p.0 >> 4, p.2 >> 4)));
            for pos in &decor {
                if c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4)) && !c.decor_seen.contains(pos) {
                    if let Some(tag) = self.world.tiles.get(*pos).and_then(|t| t.client_tag(*pos)) {
                        c.decor_seen.insert(*pos);
                        out.push((*addr, bedrock::block_actor_data(*pos, &tag)));
                    }
                }
            }
        }
        for (addr, packet) in out {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Annonce à chaque joueur la couleur des lits posés dans les chunks qu'il a reçus (le
    /// jeu dessine un lit rouge tant qu'il ne la connaît pas).
    pub(super) fn sync_beds(&mut self) {
        if self.bed_colors.is_empty() {
            return;
        }
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if !(c.joined && c.stage == Stage::InGame) {
                continue;
            }
            let delivered = &c.delivered;
            c.beds_seen
                .retain(|p| delivered.contains(&(p.0 >> 4, p.2 >> 4)));
            for (pos, colour) in &self.bed_colors {
                if c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4)) && c.beds_seen.insert(*pos) {
                    out.push((
                        *addr,
                        bedrock::block_actor_data(*pos, &bed_tag(*pos, *colour)),
                    ));
                }
            }
        }
        for (addr, packet) in out {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Autre moitié d'un lit (tête pour un pied, pied pour une tête), si elle est bien là.
    pub(super) fn bed_other_half(
        &self,
        state: u32,
        (x, y, z): (i32, i32, i32),
    ) -> Option<(i32, i32, i32)> {
        let d = self.data.as_ref()?;
        if d.block_name(state) != Some("minecraft:bed") {
            return None;
        }
        let (dx, dz) = bed_step(d.prop(state, "direction"));
        let head = d.prop(state, "head_piece_bit") == Some(Prop::Int(1));
        let p = if head {
            (x - dx, y, z - dz)
        } else {
            (x + dx, y, z + dz)
        };
        let other = self.world.get(p.0, p.1, p.2);
        let pairs = d.block_name(other) == Some("minecraft:bed")
            && d.prop(other, "direction") == d.prop(state, "direction")
            && (d.prop(other, "head_piece_bit") == Some(Prop::Int(1))) != head;
        pairs.then_some(p)
    }

    /// Végétation qu'on traverse sans s'y appuyer : herbes, fougères, fleurs, pousses.
    pub(super) fn is_plant(&self, state: u32) -> bool {
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return false;
        };
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        [
            "short_grass",
            "tall_grass",
            "fern",
            "flower",
            "sapling",
            "dead_bush",
            "tulip",
            "bush",
            "orchid",
            "petals",
            "sprouts",
            "roots",
        ]
        .iter()
        .any(|w| short.contains(w))
            && !short.contains("mangrove_roots")
            && !short.contains("pot")
            || matches!(
                short,
                "dandelion"
                    | "poppy"
                    | "allium"
                    | "azure_bluet"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "peony"
                    | "lilac"
                    | "torchflower"
                    | "wheat"
                    | "carrots"
                    | "potatoes"
                    | "beetroot"
                    | "brown_mushroom"
                    | "red_mushroom"
                    | "leaf_litter"
            )
    }

    /// Un bloc a changé : l'eau et la lave voisines seront recalculées.
    pub(super) fn liquid_neighbours(&mut self, pos: (i32, i32, i32)) {
        if let Some(l) = self.liquids.as_mut() {
            l.block_changed(&self.world, self.tick, pos);
        }
    }

    /// Fait couler l'eau et la lave dont la mise à jour est arrivée à échéance.
    pub(super) fn flow_liquids(&mut self) {
        if !self.cfg.vanilla.liquid_flow {
            return;
        }
        let Some(mut liquids) = self.liquids.take() else {
            return;
        };
        let changed = {
            let data = self.data.as_ref();
            let washable = |state: u32| {
                data.and_then(|d| d.block_name(state))
                    .map(washed_away)
                    .unwrap_or(false)
            };
            liquids.tick(&mut self.world, self.tick, &washable)
        };
        let before = std::mem::take(&mut liquids.before);
        self.liquids = Some(liquids);
        // Les plugins peuvent refuser que l'eau ou la lave gagne un bloc (BlockSpreadEvent) :
        // le bloc redevient ce qu'il était
        let changed: Vec<(i32, i32, i32, u32)> =
            if self.plugins.listens("BlockSpreadEvent") && before.len() == changed.len() {
                let mut kept = Vec::with_capacity(changed.len());
                for ((x, y, z, state), old) in changed.into_iter().zip(before) {
                    let name = self
                        .data
                        .as_ref()
                        .and_then(|d| d.block_name(state))
                        .unwrap_or("")
                        .to_string();
                    let fields = vec![
                        ("block", self.block_json(old, (x, y, z))),
                        ("newBlock", Json::Str(name)),
                        ("world", Json::Str(self.realm.clone())),
                    ];
                    if cancelled(&self.fire("BlockSpreadEvent", fields)) {
                        self.world.set(x, y, z, old);
                    } else {
                        kept.push((x, y, z, state));
                    }
                }
                kept
            } else {
                changed
            };
        for (x, y, z, state) in changed {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, state),
                None,
            );
        }
    }

    /// Bloc de feuilles ?
    pub(super) fn is_leaves(&self, state: u32) -> bool {
        self.data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .map(|n| n.contains("leaves"))
            .unwrap_or(false)
    }

    /// Où se trouve ce bateau, ce wagonnet, ce porte-armure ou ce tableau.
    pub(super) fn fixture_pos(&self, id: i64) -> Option<(f32, f32, f32)> {
        self.boats
            .get(&id)
            .map(|b| b.pos)
            .or_else(|| self.carts.get(&id).map(|k| k.pos))
            .or_else(|| self.stands.get(&id).map(|s| s.pos))
            .or_else(|| {
                self.paintings
                    .get(&id)
                    .map(|p| (p.at.0 as f32 + 0.5, p.at.1 as f32, p.at.2 as f32 + 0.5))
            })
    }

    /// Ce joueur peut-il toucher à l'objet posé là (le casser, l'ouvrir, le dégarnir) ? Il
    /// doit être en jeu, en vie, pas spectateur, à huit blocs au plus, et les plugins de
    /// protection sont consultés comme pour un clic sur le bloc à cet endroit.
    pub(super) fn may_touch_fixture(&mut self, addr: &SocketAddr, at: (f32, f32, f32)) -> bool {
        let near = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
            .is_some_and(|c| {
                (c.pos.0 - at.0).powi(2) + (c.pos.1 - at.1).powi(2) + (c.pos.2 - at.2).powi(2)
                    <= 8.0 * 8.0
            });
        let block = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        near && !self.interact_cancelled(addr, block)
    }

    /// Un joueur casse (ou tente de poser) un bloc.
    pub(super) fn on_block_use(&mut self, addr: &SocketAddr, block_use: bedrock::BlockUse) {
        let (x, y, z) = block_use.pos;
        let near = match self.clients.get(addr) {
            // Aventure et spectateur ne cassent rien
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && c.mode.can_build() => {
                let (dx, dy, dz) = (
                    c.pos.0 - x as f32 - 0.5,
                    c.pos.1 - y as f32 - 0.5,
                    c.pos.2 - z as f32 - 0.5,
                );
                dx * dx + dy * dy + dz * dz <= 8.0 * 8.0
            }
            _ => return,
        };
        if !near || !crate::world::World::in_bounds(y) {
            return; // trop loin ou hors du monde : ignoré
        }
        if block_use.action != 2 {
            return;
        }
        let air = self.world.air;
        let old = self.world.get(x, y, z);
        if old == air {
            return;
        }
        // Les plugins peuvent s'y opposer (terrain protégé, baguette d'EasyEdit…)
        if !self.block_event("block_break", addr, (x, y, z)) {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        let old = self.world.get(x, y, z);
        if old == air {
            return;
        }
        // La bedrock, les barrières et leurs pareils : seul un joueur en créatif les casse
        let creative = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Creative)
            .unwrap_or(false);
        // Bloc de commande : seul un opérateur en créatif le casse
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .is_some_and(|n| n.ends_with("command_block"))
            && !self.may_edit_command_blocks(addr)
        {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        if !creative
            && self
                .data
                .as_ref()
                .and_then(|d| d.block_name(old))
                .map(shots::indestructible)
                .unwrap_or(false)
        {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        // En survie, les règles du bloc s'appliquent : incassable ou non, butin selon l'outil
        let survival = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Survival)
            .unwrap_or(false);
        let lucky = self.mob_rng.below(60_060);
        let loot: Option<Vec<(i16, u8)>> =
            match (&self.data, &self.blocks, self.items_level, survival) {
                (Some(d), Some(blocks), 2, true) => d
                    .block_name(old)
                    .and_then(|name| blocks.get(name).map(|b| (name, b)))
                    .map(|(name, block)| {
                        if !block.is_breakable() {
                            return None;
                        }
                        let held = self
                            .clients
                            .get(addr)
                            .map(|c| c.inv.held())
                            .filter(|s| !s.is_empty());
                        let tool = match held.and_then(|s| d.item_by_id(s.id)) {
                            Some(def) => VanillaItems::get(&def.name),
                            None => VanillaItems::hand(),
                        };
                        let (ench, short) = (
                            held.map(|s| s.ench).unwrap_or_default(),
                            name.trim_start_matches("minecraft:"),
                        );
                        let usual = block.drops(tool.as_ref());
                        // Toucher de soie : le bloc lui-même
                        use crate::item::enchant::{
                            fortune, silk_touch, Silk, FORTUNE, SILK_TOUCH,
                        };
                        let silk = if ench.level(SILK_TOUCH) > 0 {
                            silk_touch(short)
                        } else {
                            Silk::No
                        };
                        if silk == Silk::Always || (silk == Silk::Instead && !usual.is_empty()) {
                            if let Some(id) = d
                                .item_for_block_name(name)
                                .or_else(|| d.item(name).map(|i| i.id))
                            {
                                return Some(vec![(id, 1)]);
                            }
                        }
                        let found = usual
                            .iter()
                            .map(|drop| crate::block::Drop {
                                item: drop.item.clone(),
                                count: fortune(short, drop.count, ench.level(FORTUNE), lucky),
                            })
                            .collect::<Vec<_>>()
                            .iter()
                            .filter_map(|drop| {
                                // L'objet du même nom d'abord ; à défaut, celui que les données associent au bloc
                                // (et pour un bloc dont l'objet porte un autre nom — la canne à sucre —,
                                // celui que rend le bloc lui-même)
                                let id = d
                                    .item(&drop.item)
                                    .map(|i| i.id)
                                    .or_else(|| d.item_for_block_name(name))
                                    .or_else(|| d.drop_for_block(old));
                                id.map(|id| (id, drop.count))
                            })
                            .collect();
                        Some(found)
                    }),
                _ => None,
            }
            .unwrap_or_else(|| {
                Some(if survival {
                    self.drop_for(old)
                        .map(|id| vec![(id, 1)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                })
            });
        let loot = match loot {
            Some(l) => l,
            None => {
                // Bloc incassable : le jeu l'a déjà retiré de son côté, on le lui rend
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, old),
                );
                return;
            }
        };
        // Culture : mûre, elle rend sa récolte (sauf si un plugin a fixé le butin de ce bloc)
        let fixed = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(crate::block::overrides::has_drops)
            .unwrap_or(false);
        let tool_ench = self
            .clients
            .get(addr)
            .map(|c| c.inv.held())
            .filter(|s| !s.is_empty())
            .map(|s| s.ench)
            .unwrap_or_default();
        let (luck, silky) = (
            tool_ench.level(crate::item::enchant::FORTUNE),
            tool_ench.level(crate::item::enchant::SILK_TOUCH) > 0,
        );
        let loot = if self.cfg.vanilla.block_drops {
            loot
        } else {
            Vec::new()
        };
        let loot = match (
            survival && self.cfg.vanilla.block_drops && !fixed,
            self.crop_loot(old, luck),
        ) {
            (true, Some(harvest)) => harvest,
            _ => loot,
        };
        // Gravier : parfois du silex à sa place. Feuilles cassées sans cisailles : parfois une
        // pousse, des bâtons, une pomme. La fortune améliore ces chances.
        let short = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default();
        let mut loot = loot;
        if survival && self.cfg.vanilla.block_drops && !fixed && !silky && self.items_level == 2 {
            use crate::item::enchant::{flint_odds, leaf_odds, sapling_of};
            if short == "gravel" && !loot.is_empty() && self.mob_rng.below(flint_odds(luck)) == 0 {
                if let Some(flint) = self.item_id("flint") {
                    loot = vec![(flint, 1)];
                }
            } else if loot.is_empty()
                && (short.ends_with("_leaves") || short.ends_with("leaves_flowered"))
            {
                let (sapling, sticks, apple) = leaf_odds(&short, luck);
                if self.mob_rng.below(10_000) < sapling {
                    loot.extend(
                        sapling_of(&short)
                            .and_then(|name| self.item_id(&name))
                            .map(|id| (id, 1)),
                    );
                }
                if self.mob_rng.below(10_000) < sticks {
                    let n = 1 + self.mob_rng.below(2) as u8;
                    loot.extend(self.item_id("stick").map(|id| (id, n)));
                }
                if self.mob_rng.below(10_000) < apple {
                    loot.extend(self.item_id("apple").map(|id| (id, 1)));
                }
            }
        }
        // Culture créée par un plugin : pas encore mûre, elle ne rend que de quoi la replanter
        let mut loot = match crate::block::custom::variant_of(old) {
            Some((custom, stage))
                if survival
                    && matches!(custom.variants, crate::block::custom::Variants::Stages(_))
                    && stage + 1 < custom.variants.count() =>
            {
                self.item_id(&custom.name)
                    .map(|id| vec![(id, 1)])
                    .unwrap_or_default()
            }
            _ => loot,
        };
        // Écouteurs : annulation, butin modifié
        if self.plugins.listens("BlockBreakEvent") {
            let drops = Json::Arr(loot.iter().map(|(id, n)| self.item_json(*id, *n)).collect());
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(old, (x, y, z))),
                ("drops", drops),
            ];
            let out = self.fire("BlockBreakEvent", fields);
            if cancelled(&out) {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, old),
                );
                return;
            }
            if let Some(list) = out
                .as_ref()
                .and_then(|v| v.get("drops"))
                .and_then(|d| d.as_arr())
            {
                loot = list
                    .iter()
                    .take(64)
                    .filter_map(|d| {
                        let id = self.item_id(d.get("name")?.as_str()?)?;
                        let n = d
                            .get("count")
                            .and_then(|c| c.as_f64())
                            .unwrap_or(1.0)
                            .clamp(1.0, 64.0) as u8;
                        Some((id, n))
                    })
                    .collect();
            }
        }
        // Ruche habitée cassée : les abeilles sortent, fâchées (sauf toucher de soie)
        if self
            .world
            .tiles
            .get((x, y, z))
            .and_then(|t| t.bees())
            .map(|b| !b.is_empty())
            .unwrap_or(false)
        {
            let silk = self
                .clients
                .get(addr)
                .map(|c| c.inv.held().ench.level(crate::item::enchant::SILK_TOUCH) > 0)
                .unwrap_or(false);
            // (avec le toucher de soie, le jeu les garde dans l'objet ruche ; Basalt ne garde pas
            // de données dans les objets : elles sortent, calmes)
            if silk {
                self.release_bees((x, y, z), None, true);
            } else {
                self.anger_bees((x, y, z), *addr);
            }
        }
        // Coffre de structure jamais ouvert : son butin tombe quand on le casse
        let unopened_loot = if self.world.tiles.get((x, y, z)).is_none() {
            self.world.structure_chest((x, y, z))
        } else {
            None
        };
        // Cadre d'un navire de l'End qui porte encore son élytre
        let framed_elytra = self.world.structure_frame((x, y, z));
        // Une plante aquatique (ou un corail immergé) laisse son eau derrière elle
        let after = self.world.left_behind(x, y, z);
        if !self.world.set(x, y, z, after) {
            return;
        }
        if self.cfg.debug {
            debug!("{} : bloc cassé en {} {} {}", addr, x, y, z);
        }
        // Casser un bloc fatigue un peu et use l'outil (sauf un bloc qui cède d'un coup) ; un
        // minerai qui livre son contenu donne de l'expérience
        if survival {
            self.exhaust(addr, 0.005);
            if self
                .block_at_state(old)
                .map(|b| b.hardness() > 0.0)
                .unwrap_or(false)
            {
                self.wear_held(addr, crate::item::Usage::Mine);
            }
            // Expérience : celle des minerais du jeu, ou celle qu'un plugin a donnée à son bloc
            let ore = self
                .data
                .as_ref()
                .and_then(|d| d.block_name(old))
                .and_then(|n| {
                    survival::ore_xp(n).or_else(|| {
                        crate::block::custom::find(n)
                            .map(|b| b.xp)
                            .filter(|xp| xp.1 > 0)
                    })
                });
            if let (Some((lo, hi)), false) = (ore, loot.is_empty()) {
                let xp = self.xp_between(lo, hi);
                self.drop_xp((x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5), xp);
            }
        }
        // Bloc infesté : le poisson d'argent caché dedans en sort
        if let Some(name) = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.to_string())
        {
            self.infested_broken((x, y, z), &name);
        }
        // Ce qui s'appuyait sur ce bloc se décroche, ce qui pesait dessus tombe
        self.support_check((x, y, z));
        self.portal_broken((x, y, z));
        // Un tronc en moins : les feuilles qu'il nourrissait dépérissent
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.ends_with("_log") || n.ends_with("_wood"))
            .unwrap_or(false)
        {
            self.leaves_after_log((x, y, z));
        }
        // Miettes et bruit du bloc cassé, pour le joueur et ceux qui sont autour
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_DESTROY, centre, old as i32),
        );
        if let Some(c) = self.clients.get_mut(addr) {
            c.mining = None;
        }
        let corner = (x as f32, y as f32, z as f32);
        self.send_near(
            corner,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_STOP_BREAK, corner, 0),
        );
        self.liquid_neighbours((x, y, z));
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, after),
            Some(*addr),
        );
        if after != air {
            // L'eau du bloc revient sur la couche principale : la seconde couche se vide
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, air, 1),
                None,
            );
        }
        self.settle_stairs((x, y, z));
        self.settle_links((x, y, z));
        // Une porte part en entier : l'autre moitié disparaît avec elle
        let other_half = self.data.as_ref().and_then(|d| {
            let p = match d.prop(old, "upper_block_bit")? {
                Prop::Int(1) => (x, y - 1, z),
                _ => (x, y + 1, z),
            };
            if d.block_name(self.world.get(p.0, p.1, p.2)) == d.block_name(old) {
                Some(p)
            } else {
                None
            }
        });
        if let Some(p) = other_half {
            self.change_block(p, air);
        }
        // Une grande herbe marine aussi : l'autre moitié part avec elle, et laisse de l'eau
        let sea_half = self.data.as_ref().and_then(|d| {
            let p = match d.prop(old, "sea_grass_type")? {
                Prop::Str(kind) if kind == "double_top" => (x, y - 1, z),
                Prop::Str(kind) if kind == "double_bot" => (x, y + 1, z),
                _ => return None,
            };
            let other = self.world.get(p.0, p.1, p.2);
            (d.block_name(other) == d.block_name(old)
                && d.prop(other, "sea_grass_type") != d.prop(old, "sea_grass_type"))
            .then_some(p)
        });
        if let Some(p) = sea_half {
            let water = self.world.left_behind(p.0, p.1, p.2);
            self.change_block(p, water);
        }
        // Un lit aussi : la tête part avec le pied (et inversement), pour un seul lit rendu
        if let Some(p) = self.bed_other_half(old, (x, y, z)) {
            self.change_block(p, air);
            self.world.tiles.remove(p);
            self.bed_colors.remove(&p);
        }
        // Un coffre ou un four cassé rend ce qu'il contenait
        if let Some(kind) = unopened_loot {
            let seed = self.world.generator().seed;
            for (_, name, count) in crate::world::structures::loot(kind, seed, (x, y, z)) {
                if let Some(id) = self.item_id(name) {
                    loot.push((id, count));
                }
            }
        }
        if framed_elytra {
            self.world.take_frame((x, y, z));
            self.save_frames_taken();
            if let Some(id) = self.item_id("elytra") {
                loot.push((id, 1));
            }
        }
        self.unpair_chest((x, y, z));
        // Bannière : l'objet rendu garde sa couleur et ses motifs
        let mut banner_patterns = 0u64;
        let mut banner_base: Option<u16> = None;
        let mut kept: Vec<inventory::ItemStack> = Vec::new();
        if let Some(tile) = self.world.tiles.remove((x, y, z)) {
            // (un juke-box cassé se tait)
            if tile.tile_type() == crate::block::TileType::Jukebox {
                if let Some((_, disc)) = tile
                    .inventory()
                    .and_then(|i| i.contents().into_iter().next())
                {
                    self.stop_record((x, y, z), disc.id);
                }
            }
            // (chaque objet rendu tel qu'il était rangé : variante, usure, enchantements, nom.
            // Réduit à son seul numéro, un outil usé ressortait neuf et un livre enchanté vide)
            if let Some(inv) = tile.inventory() {
                kept.extend(
                    inv.contents()
                        .into_iter()
                        .map(|(_, item)| inventory::ItemStack { net_id: 0, ..item }),
                );
            }
            if tile.tile_type() == crate::block::TileType::Banner {
                banner_base = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "Base")
                    .and_then(|(_, v)| v.as_i64())
                    .map(|b| b.clamp(0, 15) as u16);
                banner_patterns = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "Patterns")
                    .map(|(_, v)| crate::item::banner::from_tag(&v))
                    .unwrap_or(0);
            }
        }
        let banner_item = banner_base.and_then(|_| self.item_id("banner"));
        // Lit : l'objet rendu garde sa couleur
        let bed_colour = self.bed_colors.remove(&(x, y, z));
        let bed_item = bed_colour.and_then(|_| self.item_id("bed"));
        // Le butin saute du centre du bloc et retombe (ou va dans l'inventaire si le jeu refuse
        // les objets au sol)
        let made = loot.into_iter().map(|(id, count)| {
            let meta = if Some(id) == bed_item {
                bed_colour.unwrap_or(0) as u16
            } else if Some(id) == banner_item {
                banner_base.unwrap_or(0)
            } else {
                0
            };
            let ench = if Some(id) == banner_item {
                crate::item::Ench(banner_patterns)
            } else {
                Default::default()
            };
            inventory::ItemStack {
                id,
                count,
                net_id: 0,
                meta,
                damage: 0,
                ench,
                label: 0,
            }
        });
        let stacks: Vec<inventory::ItemStack> = made.chain(kept).collect();
        for (n, stack) in stacks.into_iter().enumerate() {
            let vel = self.scatter(n as u64, 0.2);
            if !self.drop_stack(
                (x as f32 + 0.5, y as f32 + 0.25, z as f32 + 0.5),
                vel,
                stack,
                10,
            ) {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.add_kind(stack, stack.count as u32);
                }
                self.send_inventory(addr);
            }
        }
    }

    /// Bloc posé par un objet : d'après les données du jeu si elles sont chargées et
    /// annoncées au jeu, sinon d'après la petite liste connue par cœur.
    pub(super) fn block_for(&self, id: i16) -> Option<u32> {
        // (objet de plugin qui pose un bloc : réglage `block`)
        if id >= crate::item::custom::FIRST_ID {
            let block = crate::item::custom::block_of(id)?;
            return self.data.as_ref()?.default_state(&block);
        }
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.block_for_item(id),
            _ => bedrock::block_for_item(id),
        }
    }

    /// Bloc joint à l'objet quand il est envoyé au jeu (0 : aucun) : celui d'un objet-bloc
    /// seulement, pas celui que pose la redstone ou une graine.
    pub(super) fn net_block(&self, id: i16) -> u32 {
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.net_block_of_item(id).unwrap_or(0),
            _ => bedrock::block_for_item(id).unwrap_or(0),
        }
    }

    /// Objet obtenu en cassant un bloc.
    pub(super) fn drop_for(&self, block: u32) -> Option<i16> {
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.drop_for_block(block),
            _ => bedrock::drop_for_block(block),
        }
    }

    /// Identifiant d'un objet d'après son nom, parmi ceux que le jeu connaît.
    pub(super) fn item_id(&self, name: &str) -> Option<i16> {
        let short = name.trim_start_matches("minecraft:");
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.item(short).map(|i| i.id),
            (_, 0) => None,
            _ => bedrock::GIVABLE_BLOCKS
                .iter()
                .find(|(n, _)| *n == short)
                .map(|(_, id)| *id),
        }
    }

    /// Le joueur pose le bloc qu'il tient en main.
    /// Règles du bloc désigné par son identifiant réseau.
    pub(super) fn block_at_state(&self, state: u32) -> Option<&dyn Block> {
        let name = self.data.as_ref()?.block_name(state)?;
        self.blocks.as_ref()?.get(name)
    }

    /// Un joueur clique sur un bloc. Renvoie vrai si le bloc réagit au clic : dans ce cas,
    /// l'objet tenu en main n'est pas posé.
    pub(super) fn on_interact(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let state = self.world.get(pos.0, pos.1, pos.2);
        // Objet tenu désactivé (disabled.txt) : il ne sert à rien sur ce bloc (briquet, seau,
        // œuf d'apparition, houe…), mais le bloc s'ouvre ou s'actionne comme avec une main vide.
        // Sans cela, seul le clic dans le vide et la pose de blocs respectaient la liste.
        let item_off = self.held_is_disabled(addr);
        if !item_off && self.item_on_block(addr, pos, state) {
            return true;
        }
        // Accroupi avec un objet en main : le bloc cliqué n'est pas utilisé (ni ouvert, ni
        // actionné), l'objet est posé contre lui, comme dans le jeu
        if self
            .clients
            .get(addr)
            .map(|c| c.sneaking && !c.inv.held().is_empty())
            .unwrap_or(false)
        {
            // (une pièce d'armure ne se pose pas : elle s'enfile)
            return !item_off && self.equip_held(addr);
        }
        self.block_reacts(addr, pos, state, item_off)
    }

    /// L'objet tenu agit sur le bloc cliqué (briquet, seau, houe, œuf…). Vrai s'il a servi.
    pub(super) fn item_on_block(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
    ) -> bool {
        // Barrière : on y attache les animaux qu'on tient en laisse
        if self.is_fence(state) && self.tie_to_fence(addr, pos) {
            return true;
        }
        // Aventure : les objets qui changent un bloc (feu, poudre d'os, œil de l'Ender) n'y
        // servent pas, comme dans le jeu. Sans cela, un joueur d'un salon ou d'une arène en
        // aventure allumait des feux et des TNT, faisait pousser des arbres.
        let builder = self.clients.get(addr).is_some_and(|c| c.mode.can_build());
        if self.place_end_crystal(addr, pos) || self.use_spawn_egg(addr, pos) {
            return true;
        }
        // Briquet, boule de feu : un feu prend, la TNT s'amorce
        // (bougies et feux de camp éteints s'allument au briquet, au lieu d'un feu à côté)
        if builder && (self.light_block(addr, pos) || self.use_lighter(addr, pos)) {
            return true;
        }
        // Œil de l'Ender sur un cadre de portail de l'End
        if builder && self.use_ender_eye(addr, pos) {
            return true;
        }
        // Buisson à baies mûres : la cueillette
        if self.pick_berries(addr, pos) {
            return true;
        }
        // Ruche pleine : rayons de miel (cisailles) ou fiole de miel (flacon)
        if self.harvest_hive(addr, pos) {
            return true;
        }
        // Panneau : on en réécrit le texte
        if self.click_sign(addr, pos) {
            return true;
        }
        // Bateau en main : il est posé
        if self.place_boat(addr, pos) {
            return true;
        }
        // Wagonnet en main, sur un rail : il y est posé
        if self.place_cart(addr, pos) {
            return true;
        }
        // Poudre d'os : la culture, la pousse ou l'herbe grandit
        if builder && self.use_bone_meal(addr, pos) {
            return true;
        }
        // Houe : la terre est labourée
        if self.till(addr, pos) {
            return true;
        }
        // Hache, pelle, rayon de miel : bûche écorcée, cuivre gratté ou ciré, chemin
        self.tool_on_block(addr, pos)
    }

    /// Le bloc cliqué réagit (lit, cloche, coffre, porte…). `item_off` : l'objet tenu est
    /// désactivé, il ne s'enfile pas.
    pub(super) fn block_reacts(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        item_off: bool,
    ) -> bool {
        // Lit : point de réapparition, et sommeil la nuit
        if self.data.as_ref().and_then(|d| d.block_name(state)) == Some("minecraft:bed") {
            self.use_bed(addr, pos);
            return true;
        }
        // Cloche : elle sonne
        if self.data.as_ref().and_then(|d| d.block_name(state)) == Some("minecraft:bell") {
            self.ring_bell(addr, pos);
            return true;
        }
        // Chaudron, composteur, juke-box, pot de fleurs, gâteau, feu de camp, bloc musical,
        // ancre de réapparition
        // (ils se servent souvent de l'objet tenu : seau, disque, aliment… sauf s'il est désactivé)
        if !item_off && self.use_special_block(addr, pos) {
            return true;
        }
        let (name, action, kind) = match self.block_at_state(state) {
            Some(b) if b.interaction() != Interaction::None => {
                (b.short_name().to_string(), b.interaction(), b.tile())
            }
            // Clic droit en visant un bloc ordinaire, une pièce d'armure en main : elle s'enfile.
            // (Le jeu le fait de son côté ; le serveur ne le faisait que pour un clic dans le
            // vide, d'où une armure visible mais qui ne protégeait pas.)
            _ => return !item_off && self.equip_held(addr),
        };
        // Coffre marqué par un plugin (`monde:setLootTable`) : il tire sa table
        if self.loot_chests.contains_key(&pos) {
            self.fill_marked_chest(pos);
        }
        // Un bloc posé avant cette version n'a pas encore ses données : on les crée au premier clic
        if let Some(kind) = kind {
            if self.world.tiles.get(pos).is_none() {
                if let Some(mut new) = tile::create(kind) {
                    // Coffre d'un village, d'un temple ou d'une mine : son butin, tiré une fois
                    if let Some(loot) = self.world.structure_chest(pos) {
                        self.fill_loot(new.as_mut(), loot, pos);
                    }
                    self.world.tiles.insert(pos, new);
                }
            }
        }
        match action {
            Interaction::Open(container) => self.open_container(addr, pos, container, &name),
            Interaction::Toggle => self.toggle_block(addr, pos),
            other => {
                if self.cfg.debug {
                    debug!(
                        "{} : clic sur {} en {} {} {} — {:?} (pas encore géré)",
                        addr, name, pos.0, pos.1, pos.2, other
                    );
                }
            }
        }
        true
    }

    /// Change un bloc, prévient l'eau et la lave voisines, et l'envoie à tout le monde.
    /// Un joueur change un bloc avec un objet sans en poser un vrai (houe, hache, pelle, rayon
    /// de miel, feu du briquet) : les plugins le voient comme une pose (`BlockPlaceEvent`, le
    /// bloc d'après), et peuvent la refuser. Sans cela, ces objets changeaient les blocs d'une
    /// zone protégée (plugin Area) où rien ne se pose. Refusé : le joueur retrouve le bloc et
    /// son inventaire. Vrai si le changement peut se faire.
    pub(super) fn player_alters_block(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
    ) -> bool {
        if !self.plugins.listens("BlockPlaceEvent") {
            return true;
        }
        let fields = vec![
            ("player", self.name_json(addr)),
            ("block", self.block_json(state, pos)),
        ];
        let out = self.fire("BlockPlaceEvent", fields);
        if !cancelled(&out) {
            return true;
        }
        let current = self.world.get(pos.0, pos.1, pos.2);
        self.send(
            addr,
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(pos.0, pos.1, pos.2, current),
        );
        self.send_inventory(addr);
        false
    }

    pub(super) fn change_block(&mut self, pos: (i32, i32, i32), state: u32) {
        if self.world.set(pos.0, pos.1, pos.2, state) {
            self.liquid_neighbours(pos);
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, state),
                None,
            );
            if state == self.world.air {
                self.support_check(pos);
                self.portal_broken(pos);
            } else if state == self.world.generator().blocks.water {
                // (une algue cassée laisse de l'eau : ce qui reposait dessus tombe aussi)
                self.support_check(pos);
            }
        }
    }

    /// Coup de cloche : elle se balance dans le sens du regard du joueur et tinte, pour tous
    /// les joueurs des environs.
    pub(super) fn ring_bell(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) {
        // Le jeu répète le clic tant que le bouton est tenu : un coup à la fois
        let now = self.tick;
        let looks = match self.clients.get_mut(addr) {
            Some(c) => {
                let gap = now.saturating_sub(c.last_toggle);
                c.last_toggle = now;
                if gap < 5 {
                    return;
                }
                placement::facing(c.yaw)
            }
            None => return,
        };
        // Sens du balancement, dans la numérotation du jeu : sud, ouest, nord, est
        let direction = match looks {
            placement::SOUTH => 0,
            placement::WEST => 1,
            placement::NORTH => 2,
            _ => 3,
        };
        let tag = crate::nbt::Tag::compound(vec![
            ("id", crate::nbt::Tag::string("Bell")),
            ("x", crate::nbt::Tag::Int(pos.0)),
            ("y", crate::nbt::Tag::Int(pos.1)),
            ("z", crate::nbt::Tag::Int(pos.2)),
            ("Ringing", crate::nbt::Tag::Byte(1)),
            ("Direction", crate::nbt::Tag::Int(direction)),
            ("Ticks", crate::nbt::Tag::Int(0)),
            ("isMovable", crate::nbt::Tag::Byte(1)),
        ]);
        let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        let swing = bedrock::block_actor_data(pos, &tag);
        let sound = bedrock::level_sound(bedrock::SOUND_BELL, at, "", false, -1);
        let animate = !self.refused_extras.contains(&bedrock::ID_BLOCK_ACTOR_DATA);
        let near: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 48.0 * 48.0
            })
            .map(|(a, _)| *a)
            .collect();
        for a in near {
            if animate {
                self.send(&a, bedrock::ID_BLOCK_ACTOR_DATA, &swing);
            }
            self.send(&a, bedrock::ID_LEVEL_SOUND_EVENT, &sound);
        }
    }

    /// Porte, trappe, portillon, levier ou bouton actionné par un clic.
    pub(super) fn toggle_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) {
        // (porte, trappe, levier : un bruit pour les wardens)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        // Le jeu répète le clic tant que le bouton de la souris est tenu : un seul changement
        let now = self.tick;
        match self.clients.get_mut(addr) {
            Some(c) => {
                let gap = now.saturating_sub(c.last_toggle);
                c.last_toggle = now;
                if gap < 5 {
                    return;
                }
            }
            None => return,
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let looks = self
            .clients
            .get(addr)
            .map(|c| placement::facing(c.yaw))
            .unwrap_or(placement::NORTH);
        let (next, kind, other_half) = match &self.data {
            Some(d) => match placement::toggled(d, state) {
                Some((next, kind)) => {
                    let next = placement::gate_away(d, next, looks);
                    // Une porte : l'autre moitié suit
                    let other = match d.prop(state, "upper_block_bit") {
                        Some(Prop::Int(1)) => Some((pos.0, pos.1 - 1, pos.2)),
                        Some(Prop::Int(0)) => Some((pos.0, pos.1 + 1, pos.2)),
                        _ => None,
                    };
                    let other = other.and_then(|p| {
                        let s = self.world.get(p.0, p.1, p.2);
                        if d.block_name(s) != d.block_name(state) {
                            return None;
                        }
                        placement::toggled(d, s).map(|(n, _)| (p, n))
                    });
                    (next, kind, other)
                }
                None => return,
            },
            None => return,
        };
        self.change_block(pos, next);
        self.toggled_sound(pos, next);
        if let Some((p, n)) = other_half {
            self.change_block(p, n);
        }
        if kind == placement::Toggle::Momentary && self.releases.len() < 4096 {
            // Un bouton se relâche tout seul (une seconde et demie pour le bois, une pour la pierre)
            self.releases.push((self.tick + 30, pos, state));
        }
    }

    /// Relâche les boutons dont le délai est écoulé.
    pub(super) fn release_buttons(&mut self) {
        if self.releases.is_empty() {
            return;
        }
        let now = self.tick;
        let due: Vec<((i32, i32, i32), u32)> = self
            .releases
            .iter()
            .filter(|r| r.0 <= now)
            .map(|r| (r.1, r.2))
            .collect();
        self.releases.retain(|r| r.0 > now);
        for (pos, rest) in due {
            // Seulement si le bouton est toujours là
            let current = self.world.get(pos.0, pos.1, pos.2);
            let same = self
                .data
                .as_ref()
                .map(|d| d.block_name(current) == d.block_name(rest))
                .unwrap_or(false);
            if same {
                self.change_block(pos, rest);
                self.toggled_sound(pos, rest);
            }
        }
    }
}
