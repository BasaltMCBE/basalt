//! Blocs dont on se sert d'un clic droit sans ouvrir d'écran : chaudron, composteur,
//! juke-box, pot de fleurs, gâteau (et bougies), feu de camp, bloc musical, ancre de
//! réapparition ; et le briquet qui allume bougies et feux de camp.

use std::net::SocketAddr;

use super::*;
use crate::tile::Tile;

/// Arrêt de la musique d'un juke-box (RECORD_NULL de pmmp/BedrockProtocol ; « stop.record »
/// n'existe pas : vu en jeu, la musique continuait).
pub(super) const SOUND_STOP_RECORD: &str = "record.null";

/// Chances (sur 100) qu'un objet fasse monter le composteur d'un niveau, comme dans le jeu.
pub(super) fn compost_chance(short: &str) -> Option<u32> {
    let flower = matches!(
        short,
        "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "open_eyeblossom"
            | "closed_eyeblossom"
            | "cactus_flower"
    );
    Some(match short {
        _ if short.ends_with("_leaves")
            || short.ends_with("leaves_flowered")
            || short.ends_with("_sapling")
            || short.ends_with("_seeds") =>
        {
            30
        }
        "short_grass"
        | "kelp"
        | "sweet_berries"
        | "glow_berries"
        | "seagrass"
        | "small_dripleaf_block"
        | "hanging_roots"
        | "mangrove_roots"
        | "moss_carpet"
        | "pink_petals"
        | "pitcher_pod"
        | "mangrove_propagule"
        | "leaf_litter"
        | "wildflowers"
        | "short_dry_grass"
        | "bush"
        | "pale_moss_carpet" => 30,
        "cactus" | "reeds" | "sugar_cane" | "melon_slice" | "vine" | "tall_grass"
        | "tall_dry_grass" | "dried_kelp_block" | "nether_sprouts" | "twisting_vines"
        | "weeping_vines" | "glow_lichen" | "firefly_bush" => 50,
        _ if flower => 65,
        "apple" | "beetroot" | "carrot" | "potato" | "wheat" | "cocoa_beans" | "fern"
        | "large_fern" | "waterlily" | "lily_pad" | "melon_block" | "pumpkin"
        | "carved_pumpkin" | "brown_mushroom" | "red_mushroom" | "sea_pickle" | "nether_wart"
        | "crimson_fungus" | "warped_fungus" | "crimson_roots" | "warped_roots" | "shroomlight"
        | "moss_block" | "pale_moss_block" | "azalea" | "big_dripleaf" | "spore_blossom"
        | "hay_block" => 65,
        "baked_potato"
        | "bread"
        | "cookie"
        | "brown_mushroom_block"
        | "red_mushroom_block"
        | "mushroom_stem"
        | "nether_wart_block"
        | "warped_wart_block"
        | "flowering_azalea"
        | "torchflower"
        | "pitcher_plant" => 85,
        "cake" | "pumpkin_pie" => 100,
        _ => return None,
    })
}

/// Instrument d'un bloc musical d'après le bloc posé dessous (numérotation du jeu).
pub(super) fn instrument(below: &str) -> i32 {
    let b = below.trim_start_matches("minecraft:");
    match b {
        "gold_block" => 5,
        "clay" => 6,
        "packed_ice" => 7,
        "bone_block" => 9,
        "iron_block" => 10,
        "soul_sand" => 11,
        "pumpkin" => 12,
        "emerald_block" => 13,
        "hay_block" => 14,
        "glowstone" => 15,
        _ if b.ends_with("_wool") => 8,
        _ if b == "sand" || b == "red_sand" || b == "gravel" || b.ends_with("concrete_powder") => 2,
        _ if b.contains("glass") || b == "sea_lantern" || b == "beacon" => 3,
        _ if b.ends_with("_planks")
            || b.ends_with("_log")
            || b.ends_with("_wood")
            || b.contains("stripped_")
            || b == "bookshelf"
            || b == "chest"
            || b == "crafting_table"
            || b == "noteblock"
            || b == "jukebox" =>
        {
            4
        }
        _ if b.contains("stone")
            || b.contains("deepslate")
            || b.contains("brick")
            || b.contains("ore")
            || b == "netherrack"
            || b == "obsidian"
            || b.contains("blackstone")
            || b.contains("basalt")
            || b.contains("terracotta")
            || b.contains("concrete") && !b.ends_with("powder") =>
        {
            1
        }
        _ => 0,
    }
}

/// Nom du bruit d'un disque (`music_disc_cat` → `record.cat`).
/// Nom du disque pour le bandeau « En cours de lecture » (clé de traduction du jeu).
pub(super) fn record_title(disc: &str) -> Option<String> {
    disc.strip_prefix("music_disc_")
        .map(|n| format!("%item.record_{}.desc", n))
}

pub(super) fn record_sound(disc: &str) -> Option<String> {
    disc.strip_prefix("music_disc_")
        .map(|n| format!("record.{}", n))
}

impl Server {
    /// L'objet tenu par ce joueur : (nom court, pile, survie). None s'il ne peut rien faire.
    pub(super) fn holding(
        &self,
        addr: &SocketAddr,
    ) -> Option<(String, inventory::ItemStack, bool)> {
        let c = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())?;
        Some((self.held_name(c), c.inv.held(), c.mode.takes_damage()))
    }

    /// Un exemplaire de l'objet tenu est utilisé (hors créatif).
    pub(super) fn use_one_held(&mut self, addr: &SocketAddr, survival: bool) {
        if !survival {
            return;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.consume_held();
            c.inv_touched = true;
        }
        self.send_inventory(addr);
        self.show_held(addr);
    }

    /// L'objet tenu est échangé contre un autre (seau rempli, flacon vidé…), hors créatif.
    fn swap_held(&mut self, addr: &SocketAddr, survival: bool, other: &str) {
        if !survival {
            return;
        }
        let Some(id) = self.item_id(other) else {
            return;
        };
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.replace_held(id);
            c.inv_touched = true;
        }
        self.send_inventory(addr);
        self.show_held(addr);
    }

    /// Donne une pile au joueur, ou la fait tomber à ses pieds si son sac est plein.
    pub(super) fn give_or_drop(&mut self, addr: &SocketAddr, stack: inventory::ItemStack) {
        let (left, at) = match self.clients.get_mut(addr) {
            Some(c) => (c.inv.add_kind(stack, stack.count as u32), c.pos),
            None => return,
        };
        if left > 0 {
            let mut rest = stack;
            rest.count = left as u8;
            self.drop_stack((at.0, at.1 - 1.0, at.2), (0.0, 0.1, 0.0), rest, 10);
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv_touched = true;
        }
        self.send_inventory(addr);
    }

    /// La musique d'un juke-box s'arrête (disque `disc` retiré, ou juke-box cassé) : le bruit
    /// d'arrêt du jeu, et StopSound (0x57, disposition de pmmp/BedrockProtocol) qui coupe le
    /// morceau lui-même. Vu en jeu : le bruit d'arrêt seul ne suffisait pas.
    pub(super) fn stop_record(&mut self, pos: (i32, i32, i32), disc: i16) {
        self.sound_at(pos, SOUND_STOP_RECORD, -1);
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(disc))
            .map(|d| d.name.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default();
        if let Some(sound) = record_sound(&name) {
            let w = bedrock::stop_sound(&sound, false);
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(at, bedrock::ID_STOP_SOUND, &w);
        }
    }

    /// Un bruit au centre d'un bloc, pour ceux qui sont autour.
    pub(super) fn sound_at(&mut self, (x, y, z): (i32, i32, i32), sound: &str, data: i32) {
        let at = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound_with(sound, at, data, "", false, -1),
        );
    }

    /// Les données montrées d'un bloc ont changé : chacun les reçoit de nouveau.
    pub(super) fn refresh_decor(&mut self, pos: (i32, i32, i32)) {
        if let Some(tile) = self.world.tiles.remove(pos) {
            self.world.tiles.insert(pos, tile);
        }
        for c in self.clients.values_mut() {
            c.decor_seen.remove(&pos);
        }
    }

    /// Les données de ce bloc, créées au besoin (bloc posé avant cette version).
    fn holder_at(
        &mut self,
        pos: (i32, i32, i32),
        kind: crate::block::TileType,
    ) -> Option<&mut crate::tile::HolderTile> {
        if self
            .world
            .tiles
            .get(pos)
            .map(|t| t.tile_type() != kind)
            .unwrap_or(true)
        {
            self.world
                .tiles
                .insert(pos, Box::new(crate::tile::HolderTile::new(kind)));
        }
        self.world.tiles.get_mut(pos)?.as_holder_mut()
    }

    /// Une pile vue par le jeu, comme dans les données d'un bloc (`Item1`, `RecordItem`…).
    pub(super) fn item_tag(&self, stack: &inventory::ItemStack) -> Option<crate::nbt::Tag> {
        use crate::nbt::Tag;
        let name = self.data.as_ref()?.item_by_id(stack.id)?.name.clone();
        let mut fields = vec![
            ("Name", Tag::string(&name)),
            ("Count", Tag::Byte(stack.count.max(1) as i8)),
            ("Damage", Tag::Short(stack.meta as i16)),
            ("WasPickedUp", Tag::Byte(0)),
        ];
        // (un livre : ses pages, que le lutrin montre)
        if let Some(b) = crate::item::label::book(stack.label) {
            let pages: Vec<Tag> = b
                .pages
                .iter()
                .map(|p| {
                    Tag::compound(vec![
                        ("text", Tag::string(p)),
                        ("photoname", Tag::string("")),
                    ])
                })
                .collect();
            let mut tag = vec![(
                "pages",
                if pages.is_empty() {
                    Tag::List(10, Vec::new())
                } else {
                    Tag::list_of(pages)
                },
            )];
            if b.signed {
                tag.push(("title", Tag::string(&b.title)));
                tag.push(("author", Tag::string(&b.author)));
                tag.push(("generation", Tag::Int(b.generation as i32)));
            }
            fields.push(("tag", Tag::compound(tag)));
        }
        // (une carte remplie : son numéro, pour qu'un cadre montre son dessin)
        if let Some(map) = crate::item::label::map(stack.label) {
            fields.push(("tag", Tag::compound(vec![("map_uuid", Tag::Long(map))])));
        }
        Some(Tag::compound(fields))
    }

    /// Clic droit sur un bloc qui sert sans écran. Vrai si le clic a été pris ici.
    pub(super) fn use_special_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let state = self.world.get(pos.0, pos.1, pos.2);
        let Some(short) = d
            .block_name(state)
            .map(|n| n.trim_start_matches("minecraft:").to_string())
        else {
            return false;
        };
        let Some((held, stack, survival)) = self.holding(addr) else {
            return false;
        };
        match short.as_str() {
            "cauldron" => self.use_cauldron(addr, pos, state, &held, survival),
            "composter" => self.use_composter(addr, pos, state, &held, survival),
            "jukebox" => self.use_jukebox(addr, pos, &held, stack, survival),
            "flower_pot" => self.use_flower_pot(addr, pos, state, stack, survival),
            "cake" => self.eat_cake(addr, pos, state, &held, survival),
            s if s.ends_with("candle_cake") => self.eat_cake(addr, pos, state, &held, survival),
            "campfire" | "soul_campfire" => self.cook_on_campfire(addr, pos, stack, survival),
            "noteblock" => self.tune_note_block(pos),
            "command_block" | "chain_command_block" | "repeating_command_block" => {
                self.open_command_block(addr, pos)
            }
            // Capteur de lumière : un clic l'inverse (de jour à nuit)
            "daylight_detector" | "daylight_detector_inverted" => {
                let other = if short == "daylight_detector" {
                    "minecraft:daylight_detector_inverted"
                } else {
                    "minecraft:daylight_detector"
                };
                let Some(next) = d.renamed(state, other) else {
                    return false;
                };
                self.change_block(pos, next);
                self.redstone_changed(pos);
                // (relu tout de suite, sans attendre la seconde suivante)
                self.daylight_tick();
                true
            }
            "respawn_anchor" => self.use_respawn_anchor(addr, pos, state, &held, survival),
            "lodestone" => self.use_lodestone(addr, pos, &held, stack, survival),
            "vault" => self.use_vault(addr, pos, state, &held, survival),
            "lectern" => self.put_book_on_lectern(addr, pos, &held, stack, survival),
            "frame" | "glow_frame" if !self.world.structure_frame(pos) => {
                self.use_item_frame(addr, pos, short == "glow_frame", stack, survival)
            }
            _ => false,
        }
    }

    // --- Chaudron -------------------------------------------------------------------------

    /// Seaux d'eau, de lave et de neige poudreuse, seau vide, flacons et bouteilles d'eau.
    fn use_cauldron(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        held: &str,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let level = match d.prop(state, "fill_level") {
            Some(Prop::Int(v)) => v,
            _ => 0,
        };
        let liquid = match d.prop(state, "cauldron_liquid") {
            Some(Prop::Str(s)) => s,
            _ => "water".to_string(),
        };
        let set = |s: &mut Self, level: i32, liquid: &str| {
            let next = d.with_props(
                state,
                &[
                    ("fill_level", Prop::Int(level)),
                    ("cauldron_liquid", Prop::Str(liquid.to_string())),
                ],
            );
            if let Some(next) = next {
                s.change_block(pos, next);
            }
        };
        match held {
            "water_bucket" | "lava_bucket" | "powder_snow_bucket" => {
                let new = match held {
                    "water_bucket" => "water",
                    "lava_bucket" => "lava",
                    _ => "powder_snow",
                };
                if level == 6 && liquid == new {
                    return true;
                }
                set(self, 6, new);
                self.sound_at(pos, &format!("bucket.empty.{}", new), -1);
                self.swap_held(addr, survival, "bucket");
                true
            }
            "bucket" if level == 6 => {
                set(self, 0, "water");
                self.sound_at(pos, &format!("bucket.fill.{}", liquid), -1);
                self.swap_held(addr, survival, &format!("{}_bucket", liquid));
                true
            }
            "glass_bottle" if liquid == "water" && level >= 2 => {
                set(self, level - 2, "water");
                self.sound_at(pos, "bottle.fill", -1);
                // (une bouteille d'eau : la potion de variante 0)
                self.swap_held(addr, survival, "potion");
                true
            }
            "potion" if (liquid == "water" || level == 0) && level < 6 => {
                let water = self
                    .clients
                    .get(addr)
                    .map(|c| c.inv.held().meta == 0)
                    .unwrap_or(false);
                if !water {
                    return false;
                }
                set(self, (level + 2).min(6), "water");
                self.sound_at(pos, "bottle.empty", -1);
                self.swap_held(addr, survival, "glass_bottle");
                true
            }
            _ => false,
        }
    }

    // --- Composteur ------------------------------------------------------------------------

    /// Un objet compostable le fait monter d'un niveau, selon sa chance ; plein (niveau 8),
    /// il rend une poudre d'os.
    fn use_composter(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        held: &str,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let level = match d.prop(state, "composter_fill_level") {
            Some(Prop::Int(v)) => v,
            _ => 0,
        };
        let set = |s: &mut Self, level: i32| {
            if let Some(next) = d.with_props(state, &[("composter_fill_level", Prop::Int(level))]) {
                s.change_block(pos, next);
            }
        };
        if level >= 8 {
            set(self, 0);
            self.sound_at(pos, "block.composter.empty", -1);
            if let Some(id) = self.item_id("bone_meal") {
                let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 1.1, pos.2 as f32 + 0.5);
                self.drop_stack(at, (0.0, 0.2, 0.0), inventory::ItemStack::new(id, 1, 0), 10);
            }
            return true;
        }
        if level == 7 {
            return true; // (il mûrit : rien n'y entre)
        }
        let Some(chance) = compost_chance(held) else {
            return false;
        };
        self.use_one_held(addr, survival);
        // (le premier objet fait toujours monter un composteur vide)
        if level == 0 || self.mob_rng.below(100) < chance {
            set(self, level + 1);
            self.sound_at(pos, "block.composter.fill_success", -1);
            if level + 1 == 7 {
                self.composters.push((pos, self.tick + 20));
            }
        } else {
            self.sound_at(pos, "block.composter.fill", -1);
        }
        true
    }

    /// Les composteurs pleins mûrissent une seconde après : prêts (niveau 8).
    pub(super) fn composters_tick(&mut self) {
        if self.composters.is_empty() {
            return;
        }
        let tick = self.tick;
        let ready: Vec<(i32, i32, i32)> = self
            .composters
            .iter()
            .filter(|(_, t)| *t <= tick)
            .map(|(p, _)| *p)
            .collect();
        self.composters.retain(|(_, t)| *t > tick);
        let Some(d) = self.data.clone() else { return };
        for pos in ready {
            let state = self.world.get(pos.0, pos.1, pos.2);
            if d.block_name(state) != Some("minecraft:composter")
                || d.prop(state, "composter_fill_level") != Some(Prop::Int(7))
            {
                continue;
            }
            if let Some(next) = d.with_props(state, &[("composter_fill_level", Prop::Int(8))]) {
                self.change_block(pos, next);
                self.sound_at(pos, "block.composter.ready", -1);
            }
        }
    }

    // --- Juke-box --------------------------------------------------------------------------

    /// Un disque entre et joue ; un clic sur un juke-box qui joue le fait ressortir.
    fn use_jukebox(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        held: &str,
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        let inside = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .and_then(|i| i.get_item(0))
            .filter(|s| !s.is_empty());
        if let Some(disc) = inside {
            if let Some(t) = self.holder_at(pos, crate::block::TileType::Jukebox) {
                t.inventory_mut()
                    .map(|i| i.set_item(0, inventory::ItemStack::EMPTY));
                t.shown.clear();
            }
            self.refresh_decor(pos);
            self.stop_record(pos, disc.id);
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 1.1, pos.2 as f32 + 0.5);
            self.drop_stack(at, (0.0, 0.2, 0.0), disc, 10);
            self.redstone_changed(pos);
            return true;
        }
        let Some(sound) = record_sound(held) else {
            return false;
        };
        let mut one = stack;
        one.count = 1;
        let tag = self.item_tag(&one);
        if let Some(t) = self.holder_at(pos, crate::block::TileType::Jukebox) {
            t.inventory_mut().map(|i| i.set_item(0, one));
            t.shown = tag
                .map(|tag| vec![("RecordItem".to_string(), tag)])
                .unwrap_or_default();
        }
        self.refresh_decor(pos);
        self.use_one_held(addr, survival);
        self.sound_at(pos, &sound, -1);
        // « En cours de lecture : … » pour ceux qui l'entendent
        if let Some(title) = record_title(held) {
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(
                at,
                bedrock::ID_TEXT,
                &bedrock::jukebox_popup("record.nowPlaying", &[&title]),
            );
        }
        self.redstone_changed(pos);
        true
    }

    // --- Pot de fleurs ---------------------------------------------------------------------

    /// Une plante se pose dans le pot vide ; main vide sur un pot garni, elle revient.
    fn use_flower_pot(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let inside = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .and_then(|i| i.get_item(0))
            .filter(|s| !s.is_empty());
        if let Some(plant) = inside {
            if !stack.is_empty() {
                return true; // (le pot est pris : rien ne se passe)
            }
            if let Some(t) = self.holder_at(pos, crate::block::TileType::FlowerPot) {
                t.inventory_mut()
                    .map(|i| i.set_item(0, inventory::ItemStack::EMPTY));
                t.shown.clear();
            }
            if let Some(next) = d.with_props(state, &[("update_bit", Prop::Int(0))]) {
                self.change_block(pos, next);
            }
            self.refresh_decor(pos);
            self.give_or_drop(addr, plant);
            return true;
        }
        if stack.is_empty() {
            return false;
        }
        let Some(plant_state) = d.block_for_item(stack.id) else {
            return false;
        };
        let Some(plant) = d.block_name(plant_state).map(|n| n.to_string()) else {
            return false;
        };
        if !pottable(plant.trim_start_matches("minecraft:")) {
            return false;
        }
        let mut states = Vec::new();
        for key in d.prop_keys(plant_state) {
            let value = match d.prop(plant_state, &key) {
                Some(Prop::Int(v)) if key.ends_with("_bit") => crate::nbt::Tag::Byte(v as i8),
                Some(Prop::Int(v)) => crate::nbt::Tag::Int(v),
                Some(Prop::Str(s)) => crate::nbt::Tag::string(&s),
                None => continue,
            };
            states.push((key, value));
        }
        let tag = crate::nbt::Tag::Compound(vec![
            ("name".into(), crate::nbt::Tag::string(&plant)),
            ("states".into(), crate::nbt::Tag::Compound(states)),
        ]);
        let mut one = stack;
        one.count = 1;
        if let Some(t) = self.holder_at(pos, crate::block::TileType::FlowerPot) {
            t.inventory_mut().map(|i| i.set_item(0, one));
            t.shown = vec![("PlantBlock".to_string(), tag)];
        }
        if let Some(next) = d.with_props(state, &[("update_bit", Prop::Int(1))]) {
            self.change_block(pos, next);
        }
        self.refresh_decor(pos);
        self.use_one_held(addr, survival);
        true
    }

    // --- Gâteau ------------------------------------------------------------------------------

    /// Une part de gâteau (2 de faim, 0,4 de satiété) si l'on a faim, ou en créatif ; une
    /// bougie se plante dans un gâteau entier.
    fn eat_cake(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        held: &str,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let name = d
            .block_name(state)
            .unwrap_or("")
            .trim_start_matches("minecraft:")
            .to_string();
        // Bougie sur un gâteau entier
        if name == "cake"
            && d.prop(state, "bite_counter") == Some(Prop::Int(0))
            && (held == "candle" || held.ends_with("_candle"))
        {
            if let Some(next) = d.default_state(&format!("minecraft:{}_cake", held)) {
                self.change_block(pos, next);
                self.sound_at(pos, "cake.add_candle", -1);
                self.use_one_held(addr, survival);
                return true;
            }
        }
        // Briquet sur un gâteau à bougie : laissé au briquet (voir `light_block`)
        if held == "flint_and_steel" || held == "fire_charge" {
            return false;
        }
        let hungry = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| d.food < 20.0)
            .unwrap_or(false);
        if survival && !hungry {
            return true;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            if let Some(data) = c.data.as_mut() {
                data.food = (data.food + 2.0).min(20.0);
                c.saturation = (c.saturation + 0.4).min(data.food);
            }
        }
        self.sync_attributes(addr);
        self.sound_at(pos, bedrock::SOUND_BURP, -1);
        let bites = match d.prop(state, "bite_counter") {
            Some(Prop::Int(v)) => v,
            _ => 0,
        };
        // (gâteau à bougie : la bougie tombe, il reste un gâteau entamé)
        if name.ends_with("candle_cake") {
            let candle = name.trim_end_matches("_cake").to_string();
            if let Some(id) = self.item_id(&candle) {
                let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.6, pos.2 as f32 + 0.5);
                self.drop_stack(
                    at,
                    (0.0, 0.15, 0.0),
                    inventory::ItemStack::new(id, 1, 0),
                    10,
                );
            }
            if let Some(cake) = d.state_from_spec("minecraft:cake[bite_counter=1]") {
                self.change_block(pos, cake);
            }
        } else if bites >= 6 {
            let air = self.world.air;
            self.change_block(pos, air);
        } else if let Some(next) = d.with_props(state, &[("bite_counter", Prop::Int(bites + 1))]) {
            self.change_block(pos, next);
        }
        true
    }

    // --- Feu de camp -----------------------------------------------------------------------

    /// Un aliment cru se pose sur une des quatre places du feu de camp.
    fn cook_on_campfire(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let Some(short) = d
            .item_by_id(stack.id)
            .filter(|_| !stack.is_empty())
            .map(|i| i.name.trim_start_matches("minecraft:").to_string())
        else {
            return false;
        };
        if !matches!(crate::tile::smelt_result(&short), Some((_, false, true))) {
            return false;
        }
        let mut one = stack;
        one.count = 1;
        let tag = self.item_tag(&one);
        let state = self.world.get(pos.0, pos.1, pos.2);
        let lit = d.prop(state, "extinguished") != Some(Prop::Int(1));
        let Some(t) = self.holder_at(pos, crate::block::TileType::Campfire) else {
            return false;
        };
        t.lit = lit;
        let Some(slot) = (0..4).find(|i| {
            t.inventory()
                .and_then(|inv| inv.get_item(*i))
                .map(|s| s.is_empty())
                .unwrap_or(false)
        }) else {
            return true;
        };
        t.inventory_mut().map(|i| i.set_item(slot, one));
        t.times[slot] = 0;
        let key = format!("Item{}", slot + 1);
        t.shown.retain(|(k, _)| *k != key);
        if let Some(tag) = tag {
            t.shown.push((key, tag));
        }
        self.refresh_decor(pos);
        self.use_one_held(addr, survival);
        self.sound_at(
            pos,
            bedrock::SOUND_PLACE,
            self.world.get(pos.0, pos.1, pos.2) as i32,
        );
        true
    }

    /// Aliments cuits sur les feux de camp : ils sautent du feu.
    pub(super) fn campfires_tick(&mut self) {
        let done = std::mem::take(&mut self.world.tiles.cooked);
        for (pos, raw) in done {
            let short = self
                .data
                .as_ref()
                .and_then(|d| d.item_by_id(raw.id))
                .map(|i| i.name.trim_start_matches("minecraft:").to_string())
                .unwrap_or_default();
            if let Some(t) = self.holder_at(pos, crate::block::TileType::Campfire) {
                let filled: Vec<usize> = (0..4)
                    .filter(|i| {
                        t.inventory()
                            .and_then(|inv| inv.get_item(*i))
                            .map(|s| !s.is_empty())
                            .unwrap_or(false)
                    })
                    .collect();
                t.shown.retain(|(k, _)| {
                    k.strip_prefix("Item")
                        .and_then(|n| n.parse::<usize>().ok())
                        .map(|n| filled.contains(&(n - 1)))
                        .unwrap_or(true)
                });
            }
            self.refresh_decor(pos);
            if let Some((cooked, _, _)) = crate::tile::smelt_result(&short) {
                if let Some(id) = self.item_id(cooked) {
                    let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 1.0, pos.2 as f32 + 0.5);
                    self.drop_stack(
                        at,
                        (0.0, 0.15, 0.0),
                        inventory::ItemStack::new(id, 1, 0),
                        10,
                    );
                }
            }
        }
    }

    /// Bruit d'ambiance des feux allumés autour des joueurs : un feu de camp crépite, un
    /// four ronfle, à peu près toutes les trois secondes (1,6 % par tick, comme Dragonfly).
    /// Le jeu ne les joue pas de lui-même : c'est le serveur qui les envoie. Les blocs sont
    /// cherchés tous les 5 ticks dans les chunks voisins des joueurs (un sous-chunk dont la
    /// palette n'a aucun feu est sauté), feux de village et blocs posés par plugin compris.
    pub(super) fn crackle_tick(&mut self) {
        if !self.tick.is_multiple_of(5) || self.clients.is_empty() {
            return;
        }
        let Some(d) = self.data.clone() else {
            return;
        };
        let mut chunks = std::collections::BTreeSet::new();
        for c in self.clients.values().filter(|c| c.joined) {
            let (cx, cz) = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    chunks.insert((cx + dx, cz + dz));
                }
            }
        }
        let mut found = Vec::new();
        for (cx, cz) in chunks {
            found.extend(
                self.world
                    .find_blocks(cx, cz, &|st| crackle_sound(&d, st).is_some()),
            );
        }
        for pos in found {
            // (5 ticks à 1,6 % : 8 %)
            if self.mob_rng.below(1000) >= 80 {
                continue;
            }
            if let Some(sound) = crackle_sound(&d, self.world.get(pos.0, pos.1, pos.2)) {
                self.sound_at(pos, sound, -1);
            }
        }
    }

    /// Briquet ou boule de feu sur un feu de camp éteint, une bougie ou un gâteau à bougie :
    /// ils s'allument. Vrai si c'était le cas.
    pub(super) fn light_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let Some((held, _, survival)) = self.holding(addr) else {
            return false;
        };
        if held != "flint_and_steel" && held != "fire_charge" {
            return false;
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let name = d
            .block_name(state)
            .unwrap_or("")
            .trim_start_matches("minecraft:")
            .to_string();
        let next = if name == "campfire" || name == "soul_campfire" {
            d.with_props(state, &[("extinguished", Prop::Int(0))])
                .filter(|n| *n != state)
        } else if name == "candle" || name.ends_with("_candle") || name.ends_with("candle_cake") {
            d.with_props(state, &[("lit", Prop::Int(1))])
                .filter(|n| *n != state)
        } else {
            None
        };
        let Some(next) = next else { return false };
        // (sous l'eau, une bougie ne s'allume pas)
        self.change_block(pos, next);
        if name.ends_with("campfire") {
            if let Some(t) = self.holder_at(pos, crate::block::TileType::Campfire) {
                t.lit = true;
            }
        }
        self.sound_at(pos, "ignite", -1);
        if held == "flint_and_steel" {
            if survival {
                self.wear_held(addr, crate::item::Usage::Mine);
            }
        } else {
            self.use_one_held(addr, survival);
        }
        true
    }

    /// Feu de camp éteint (pelle, eau) ou rallumé : la cuisson s'arrête ou reprend.
    pub(super) fn campfire_lit(&mut self, pos: (i32, i32, i32), lit: bool) {
        if self
            .world
            .tiles
            .get(pos)
            .map(|t| t.tile_type() == crate::block::TileType::Campfire)
            .unwrap_or(false)
        {
            if let Some(t) = self.holder_at(pos, crate::block::TileType::Campfire) {
                t.lit = lit;
            }
        }
    }

    // --- Bloc musical ----------------------------------------------------------------------

    /// Un clic monte la note d'un demi-ton (25 notes, puis on revient à la première), et la
    /// joue avec l'instrument du bloc posé dessous.
    fn tune_note_block(&mut self, pos: (i32, i32, i32)) -> bool {
        let note = match self.holder_at(pos, crate::block::TileType::Noteblock) {
            Some(t) => {
                t.number = (t.number + 1) % 25;
                t.number
            }
            None => return false,
        };
        self.refresh_decor(pos);
        self.note_sound(pos, note);
        true
    }

    /// La note d'un bloc musical (0 sans données).
    pub(super) fn note_of(&self, pos: (i32, i32, i32)) -> i32 {
        match self.world.tiles.get(pos) {
            Some(t) if t.tile_type() == crate::block::TileType::Noteblock => {
                t.save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "BasaltNumber")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(0) as i32
            }
            _ => 0,
        }
    }

    /// Joue la note d'un bloc musical (un bloc posé dessus l'étouffe).
    pub(super) fn note_sound(&mut self, pos: (i32, i32, i32), note: i32) {
        if self.world.get(pos.0, pos.1 + 1, pos.2) != self.world.air {
            return;
        }
        let below = self.world.get(pos.0, pos.1 - 1, pos.2);
        let instrument = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(below))
            .map(instrument)
            .unwrap_or(0);
        self.sound_at(pos, "note", (instrument << 8) | note.clamp(0, 24));
    }

    // --- Lutrin ------------------------------------------------------------------------------

    /// Un livre et plume ou un livre écrit se pose, ouvert, sur un lutrin vide. Lutrin garni :
    /// rien ici, le jeu ouvre lui-même le livre posé.
    fn put_book_on_lectern(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        held: &str,
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        let has_book = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .and_then(|i| i.get_item(0))
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if has_book {
            return true;
        }
        if held != "writable_book" && held != "written_book" {
            return false;
        }
        let mut one = stack;
        one.count = 1;
        let tag = self.item_tag(&one);
        if let Some(t) = self.holder_at(pos, crate::block::TileType::Lectern) {
            t.inventory_mut().map(|i| i.set_item(0, one));
            t.number = 0;
            t.shown = vec![
                ("hasBook".to_string(), crate::nbt::Tag::Byte(1)),
                (
                    "totalPages".to_string(),
                    crate::nbt::Tag::Int(
                        crate::item::label::book(one.label)
                            .map(|b| b.pages.len().max(1) as i32)
                            .unwrap_or(1),
                    ),
                ),
            ];
            if let Some(tag) = tag {
                t.shown.push(("book".to_string(), tag));
            }
        }
        self.refresh_decor(pos);
        self.use_one_held(addr, survival);
        self.sound_at(pos, "item.book.put", -1);
        self.redstone_changed(pos);
        true
    }

    /// Un joueur frappe un lutrin qui porte un livre (c'est aussi ce qu'envoie le bouton
    /// « Prendre le livre » de son écran) : le livre lui revient, le lutrin ne casse pas.
    /// Vrai si c'était un tel lutrin.
    pub(super) fn take_lectern_book(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        if (c.pos.0 - centre.0).powi(2)
            + (c.pos.1 - centre.1).powi(2)
            + (c.pos.2 - centre.2).powi(2)
            > 8.0 * 8.0
        {
            return false;
        }
        let book = match self.world.tiles.get(pos) {
            Some(t) if t.tile_type() == crate::block::TileType::Lectern => t
                .inventory()
                .and_then(|i| i.get_item(0))
                .filter(|s| !s.is_empty()),
            _ => return false,
        };
        let Some(book) = book else { return false };
        if let Some(t) = self.holder_at(pos, crate::block::TileType::Lectern) {
            t.inventory_mut()
                .map(|i| i.set_item(0, inventory::ItemStack::EMPTY));
            t.number = 0;
            t.shown = vec![("hasBook".to_string(), crate::nbt::Tag::Byte(0))];
        }
        self.refresh_decor(pos);
        self.give_or_drop(addr, book);
        self.send_inventory(addr);
        self.sound_at(pos, "item.book.put", -1);
        self.redstone_changed(pos);
        true
    }

    /// LecternUpdate : le joueur tourne une page du livre posé sur un lutrin. Disposition
    /// d'après les serveurs existants (page, nombre de pages, position), pas relevée.
    pub(super) fn on_lectern_update(&mut self, addr: &SocketAddr, body: &[u8]) {
        let mut p = 2usize;
        let (Some(&page), Some(x), Some(y), Some(z)) = (
            body.first(),
            bedrock::read_vari32(body, &mut p),
            bedrock::read_varu32(body, &mut p),
            bedrock::read_vari32(body, &mut p),
        ) else {
            return;
        };
        let pos = (x, y as i32, z);
        let near = self
            .clients
            .get(addr)
            .map(|c| {
                (c.pos.0 - x as f32).abs() < 8.0
                    && (c.pos.1 - y as f32).abs() < 8.0
                    && (c.pos.2 - z as f32).abs() < 8.0
            })
            .unwrap_or(false);
        if !near
            || self
                .world
                .tiles
                .get(pos)
                .map(|t| t.tile_type() != crate::block::TileType::Lectern)
                .unwrap_or(true)
        {
            return;
        }
        // Tourner la page change le signal d'un comparateur : un spectateur, un mort ou un
        // joueur qu'un plugin de protection arrête (PlayerInteractEvent) ne le peut pas.
        // Son jeu retrouve la page du serveur.
        if self.interact_cancelled(addr, pos) {
            self.refresh_decor(pos);
            return;
        }
        if let Some(t) = self.holder_at(pos, crate::block::TileType::Lectern) {
            t.number = page.min(50) as i32;
        }
        self.refresh_decor(pos);
        self.redstone_changed(pos);
    }

    // --- Cadres ------------------------------------------------------------------------------

    /// Un objet se pose dans un cadre vide ; un cadre garni tourne son objet d'un huitième de tour.
    fn use_item_frame(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        glow: bool,
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        let filled = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .and_then(|i| i.get_item(0))
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if filled {
            if let Some(t) = self.holder_at(pos, crate::block::TileType::ItemFrame) {
                t.number = (t.number + 1) % 8;
            }
            self.refresh_decor(pos);
            self.sound_at(pos, "block.itemframe.rotate_item", -1);
            self.redstone_changed(pos);
            return true;
        }
        if stack.is_empty() {
            return false;
        }
        let mut one = stack;
        one.count = 1;
        let tag = self.item_tag(&one);
        if let Some(t) = self.holder_at(pos, crate::block::TileType::ItemFrame) {
            t.glow = glow;
            t.number = 0;
            t.inventory_mut().map(|i| i.set_item(0, one));
            t.shown = tag
                .map(|tag| vec![("Item".to_string(), tag)])
                .unwrap_or_default();
        }
        self.refresh_decor(pos);
        self.use_one_held(addr, survival);
        self.sound_at(pos, "block.itemframe.add_item", -1);
        self.redstone_changed(pos);
        true
    }

    /// Un joueur frappe un cadre garni : l'objet en tombe. Vrai si c'était un tel cadre.
    pub(super) fn knock_item_frame(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        if (c.pos.0 - centre.0).powi(2)
            + (c.pos.1 - centre.1).powi(2)
            + (c.pos.2 - centre.2).powi(2)
            > 8.0 * 8.0
        {
            return false;
        }
        let inside = match self.world.tiles.get(pos) {
            Some(t) if t.tile_type() == crate::block::TileType::ItemFrame => t
                .inventory()
                .and_then(|i| i.get_item(0))
                .filter(|s| !s.is_empty()),
            _ => return false,
        };
        let Some(item) = inside else { return true };
        if let Some(t) = self.holder_at(pos, crate::block::TileType::ItemFrame) {
            t.inventory_mut()
                .map(|i| i.set_item(0, inventory::ItemStack::EMPTY));
            t.shown.clear();
            t.number = 0;
        }
        self.refresh_decor(pos);
        self.sound_at(pos, "block.itemframe.remove_item", -1);
        self.drop_stack(centre, (0.0, 0.1, 0.0), item, 10);
        self.redstone_changed(pos);
        true
    }

    // --- Ancre de réapparition -------------------------------------------------------------

    /// Pierre lumineuse : une charge de plus (quatre au plus). Chargée, au Nether : le point
    /// de réapparition ; ailleurs, elle explose.
    fn use_respawn_anchor(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        held: &str,
        survival: bool,
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let charge = match d.prop(state, "respawn_anchor_charge") {
            Some(Prop::Int(v)) => v,
            _ => 0,
        };
        if held == "glowstone" && charge < 4 {
            if let Some(next) =
                d.with_props(state, &[("respawn_anchor_charge", Prop::Int(charge + 1))])
            {
                self.change_block(pos, next);
            }
            self.sound_at(pos, "respawn_anchor.charge", -1);
            self.use_one_held(addr, survival);
            self.redstone_changed(pos);
            return true;
        }
        if charge == 0 {
            return false;
        }
        if self.world.generator().kind != crate::world::generator::Kind::Nether {
            // (règle respawnBlocksExplode coupée : elle ne fait rien hors du Nether)
            if !self.rule_on("respawnBlocksExplode") {
                return false;
            }
            let air = self.world.air;
            self.change_block(pos, air);
            self.explode(
                (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5),
                5.0,
                None,
                "death.explosion",
            );
            return true;
        }
        let realm = self.realm.clone();
        let changed = match self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
            Some(data) if data.spawn != Some(pos) || data.spawn_world != realm => {
                data.spawn = Some(pos);
                data.spawn_world = realm;
                true
            }
            _ => false,
        };
        if changed {
            self.sound_at(pos, "respawn_anchor.set_spawn", -1);
            self.reply(Some(*addr), "§7Point de réapparition défini");
        }
        true
    }

    /// Le point de réapparition de ce joueur est une ancre chargée dans ce monde-ci ?
    pub(super) fn anchored_here(&self, addr: &SocketAddr) -> bool {
        let Some(data) = self.clients.get(addr).and_then(|c| c.data.as_ref()) else {
            return false;
        };
        let Some((x, y, z)) = data.spawn.filter(|_| data.spawn_world == self.realm) else {
            return false;
        };
        let Some(d) = self.data.as_ref() else {
            return false;
        };
        let state = self.world.get(x, y, z);
        d.block_name(state) == Some("minecraft:respawn_anchor")
            && matches!(d.prop(state, "respawn_anchor_charge"), Some(Prop::Int(c)) if c > 0)
    }

    /// Réapparition à une ancre : elle perd une charge ; le joueur se tient à côté.
    pub(super) fn respawn_at_anchor(
        &mut self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<(f32, f32, f32)> {
        let d = self.data.clone()?;
        let state = self.world.get(x, y, z);
        let charge = match d.prop(state, "respawn_anchor_charge") {
            Some(Prop::Int(c))
                if d.block_name(state) == Some("minecraft:respawn_anchor") && c > 0 =>
            {
                c
            }
            _ => return None,
        };
        if let Some(next) = d.with_props(state, &[("respawn_anchor_charge", Prop::Int(charge - 1))])
        {
            self.change_block((x, y, z), next);
        }
        self.sound_at((x, y, z), "respawn_anchor.deplete", -1);
        // (une place libre autour, sinon dessus)
        let air = self.world.air;
        let spot = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
        ]
        .iter()
        .map(|(dx, dz)| (x + dx, y, z + dz))
        .find(|p| {
            self.world.get(p.0, p.1, p.2) == air
                && self.world.get(p.0, p.1 + 1, p.2) == air
                && self.blocks_movement(self.world.get(p.0, p.1 - 1, p.2))
        })
        .unwrap_or((x, y + 1, z));
        Some((
            spot.0 as f32 + 0.5,
            spot.1 as f32 + player_eye_height(),
            spot.2 as f32 + 0.5,
        ))
    }
}

/// Plantes qui tiennent dans un pot de fleurs.
fn pottable(block: &str) -> bool {
    block.ends_with("_sapling")
        || block.ends_with("_mushroom")
        || block.ends_with("_tulip")
        || block.ends_with("_fungus")
        || block.ends_with("_roots")
            && !block.starts_with("mangrove")
            && !block.starts_with("hanging")
        || matches!(
            block,
            "dandelion"
                | "poppy"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "fern"
                | "deadbush"
                | "cactus"
                | "bamboo"
                | "azalea"
                | "flowering_azalea"
                | "mangrove_propagule"
                | "torchflower"
                | "open_eyeblossom"
                | "closed_eyeblossom"
                | "cactus_flower"
                | "red_flower"
                | "yellow_flower"
        )
}

/// Le bruit d'ambiance d'un bloc allumé (noms de LevelSoundEvent, d'après pmmp/BedrockProtocol) :
/// feu de camp non éteint, four, haut fourneau ou fumoir allumés.
pub(super) fn crackle_sound(d: &crate::data::GameData, state: u32) -> Option<&'static str> {
    let name = d.block_name(state)?.trim_start_matches("minecraft:");
    match name {
        "campfire" | "soul_campfire" => (d.prop(state, "extinguished") != Some(Prop::Int(1)))
            .then_some("block.campfire.crackle"),
        "lit_furnace" => Some("block.furnace.lit"),
        "lit_blast_furnace" => Some("block.blastfurnace.fire_crackle"),
        "lit_smoker" => Some("block.smoker.smoke"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compost_and_music_follow_the_game() {
        assert_eq!(compost_chance("wheat_seeds"), Some(30));
        assert_eq!(compost_chance("oak_leaves"), Some(30));
        assert_eq!(compost_chance("cactus"), Some(50));
        assert_eq!(compost_chance("poppy"), Some(65));
        assert_eq!(compost_chance("bread"), Some(85));
        assert_eq!(compost_chance("pumpkin_pie"), Some(100));
        assert_eq!(compost_chance("stone"), None);
        assert_eq!(instrument("minecraft:gold_block"), 5);
        assert_eq!(instrument("minecraft:oak_planks"), 4);
        assert_eq!(instrument("minecraft:stone"), 1);
        assert_eq!(instrument("minecraft:white_wool"), 8);
        assert_eq!(instrument("minecraft:dirt"), 0);
        assert_eq!(
            record_sound("music_disc_cat").as_deref(),
            Some("record.cat")
        );
        assert_eq!(
            record_sound("music_disc_creator_music_box").as_deref(),
            Some("record.creator_music_box")
        );
        assert!(record_sound("diamond").is_none());
        assert!(
            pottable("oak_sapling")
                && pottable("red_mushroom")
                && pottable("crimson_roots")
                && !pottable("mangrove_roots")
                && !pottable("stone")
        );
    }
}
