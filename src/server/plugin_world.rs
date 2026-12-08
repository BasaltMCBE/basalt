//! Ce que les plugins lisent et changent du monde vanilla : les inventaires des joueurs (sac,
//! armure, seconde main, coffre de l'Ender), le contenu des blocs à données (coffres, fours,
//! entonnoirs, panneaux…), l'heure, la météo et les règles du jeu.
//!
//! Les plugins tournent sur leur propre fil : ils lisent une photo de cet état, prise à
//! chaque appel (voir `Server::info`). Les blocs à données sont recopiés chunk par chunk, et
//! seulement ceux qui ont changé depuis la photo précédente ; les inventaires d'un joueur ne
//! sont recopiés que s'ils ont changé. Leurs changements reviennent en actions (`_invset`,
//! `_tileset`, `_gameset` dans `plugin/lua.rs`), appliquées ici à la fin de l'appel.

use super::*;
use crate::lua::{GameSnap, InvSnap, ItemSnap, TileChunks, TileSnap};
use crate::tile::Tile;

type Pos = (i32, i32, i32);

/// Règles du jeu sous leur nom vanilla (`/gamerule`) et le réglage de basalt.yml qu'elles
/// changent. doDaylightCycle, doWeatherCycle, keepInventory, mobGriefing, doFireTick et
/// doMobSpawning sont traitées à part.
pub(super) const RULES: [(&str, &str); 13] = [
    ("naturalRegeneration", "natural-regeneration"),
    ("fallDamage", "fall-damage"),
    ("fireDamage", "fire-damage"),
    ("drowningDamage", "drowning"),
    ("pvp", "pvp"),
    ("doTileDrops", "block-drops"),
    ("doMobLoot", "mob-drops"),
    ("tntExplodes", "tnt"),
    ("doInsomnia", "patrols"),
    ("doLimitedCrafting", "enchant-rules"),
    ("doEntityDrops", "mob-drops"),
    ("commandBlocksEnabled", "command-blocks"),
    ("commandBlockOutput", "command-block-output"),
];

/// Les règles traitées à part, sous leur nom vanilla.
const OWN_RULES: [&str; 6] = [
    "keepInventory",
    "mobGriefing",
    "doFireTick",
    "doMobSpawning",
    "doDaylightCycle",
    "doWeatherCycle",
];

/// Le nom d'une règle tel qu'il est rangé (« keepinventory » et « keepInventory » se valent).
pub(super) fn rule_name(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if let Some(own) = OWN_RULES.iter().find(|r| r.to_ascii_lowercase() == lower) {
        return Some(own.to_string());
    }
    if let Some((vanilla, _)) = RULES.iter().find(|(r, _)| r.to_ascii_lowercase() == lower) {
        return Some(vanilla.to_string());
    }
    crate::utils::vanilla::Vanilla::KEYS
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(k, _)| k.to_string())
}

/// Une valeur NBT telle qu'un plugin la lit (texte, nombre), ou None.
fn tag_value(tag: &crate::nbt::Tag) -> Option<LVal> {
    use crate::nbt::Tag;
    Some(match tag {
        Tag::Byte(v) => LVal::Int(*v as i64),
        Tag::Short(v) => LVal::Int(*v as i64),
        Tag::Int(v) => LVal::Int(*v as i64),
        Tag::Long(v) => LVal::Int(*v),
        Tag::Float(v) => LVal::Num(*v as f64),
        Tag::Double(v) => LVal::Num(*v),
        _ => LVal::Str(tag.as_str()?.to_string()),
    })
}

/// La même sorte de valeur NBT que `like`, lue dans un texte.
fn tag_like(like: &crate::nbt::Tag, text: &str) -> Option<crate::nbt::Tag> {
    use crate::nbt::Tag;
    let int = || text.trim().parse::<i64>().ok();
    Some(match like {
        Tag::Byte(_) => Tag::Byte(int()?.clamp(i8::MIN as i64, i8::MAX as i64) as i8),
        Tag::Short(_) => Tag::Short(int()?.clamp(i16::MIN as i64, i16::MAX as i64) as i16),
        Tag::Int(_) => Tag::Int(int()?.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
        Tag::Long(_) => Tag::Long(int()?),
        Tag::Float(_) => Tag::Float(text.trim().parse().ok()?),
        Tag::Double(_) => Tag::Double(text.trim().parse().ok()?),
        _ if like.as_str().is_some() => Tag::string(text),
        _ => return None,
    })
}

impl Server {
    /// Une pile telle qu'un plugin la voit.
    pub(super) fn item_snap(&self, s: &inventory::ItemStack) -> ItemSnap {
        if s.is_empty() {
            return ItemSnap::default();
        }
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(s.id))
            .map(|i| i.name.clone())
            .unwrap_or_default();
        let (custom, lore) = crate::item::label::get(s.label).unwrap_or_default();
        let ench = s
            .ench
            .list()
            .into_iter()
            .filter_map(|(id, level)| {
                crate::item::enchant::ENCHANTS
                    .iter()
                    .find(|e| e.0 == id)
                    .map(|e| (e.1.to_string(), level))
                    .or_else(|| crate::item::enchant::custom_name(id).map(|n| (n, level)))
            })
            .collect();
        ItemSnap {
            name,
            count: s.count,
            meta: s.meta,
            damage: s.damage,
            custom,
            lore,
            ench,
        }
    }

    /// La pile que décrit la fiche d'un plugin (voir `ItemSnap::from_sheet`). Une fiche vide
    /// donne une case vide ; None : objet inconnu.
    pub(super) fn plugin_stack(&self, sheet: &str, count: u8) -> Option<inventory::ItemStack> {
        let snap = ItemSnap::from_sheet(sheet, count);
        if snap.is_empty() {
            return Some(inventory::ItemStack::EMPTY);
        }
        let id = self.item_id(&snap.name)?;
        let mut ench = crate::item::Ench(0);
        for (name, level) in &snap.ench {
            let id = crate::item::enchant::ENCHANTS
                .iter()
                .find(|e| e.1 == name.as_str())
                .map(|e| e.0)
                .or_else(|| crate::item::enchant::custom_id(name));
            if let Some(id) = id {
                ench = ench.with(id, (*level).clamp(1, 31));
            }
        }
        Some(inventory::ItemStack {
            meta: snap.meta,
            damage: snap.damage,
            ench,
            label: crate::item::label::intern(&snap.custom, &snap.lore),
            ..inventory::ItemStack::new(id, snap.count.clamp(1, 64), 0)
        })
    }

    /// Les inventaires d'un joueur pour les plugins, recopiés seulement s'ils ont changé.
    pub(super) fn inv_snap(&self, c: &Client) -> Arc<InvSnap> {
        let raw: Vec<inventory::ItemStack> = c
            .inv
            .main
            .slots
            .iter()
            .chain(c.inv.armor.slots.iter())
            .chain(c.inv.offhand.slots.iter())
            .chain(c.inv.ender.iter())
            .map(|s| inventory::ItemStack { net_id: 0, ..*s })
            .collect();
        let mut cache = match c.plugin_inv.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if let Some((before, selected, snap)) = cache.as_ref() {
            if *before == raw && *selected == c.inv.selected {
                return snap.clone();
            }
        }
        let list = |slots: &[inventory::ItemStack]| -> Vec<ItemSnap> {
            slots.iter().map(|s| self.item_snap(s)).collect()
        };
        let snap = Arc::new(InvSnap {
            main: list(&c.inv.main.slots),
            armor: list(&c.inv.armor.slots),
            offhand: list(&c.inv.offhand.slots),
            ender: list(&c.inv.ender),
            selected: c.inv.selected.min(8),
        });
        *cache = Some((raw, c.inv.selected, snap.clone()));
        snap
    }

    /// Un bloc à données tel qu'un plugin le voit.
    fn tile_snap(&self, tile: &dyn Tile) -> TileSnap {
        TileSnap {
            kind: tile.network_id().to_string(),
            items: tile
                .inventory()
                .map(|inv| inv.slots().iter().map(|s| self.item_snap(s)).collect())
                .unwrap_or_default(),
            data: tile
                .save_extra()
                .into_iter()
                .filter_map(|(k, v)| Some((k.to_string(), tag_value(&v)?)))
                .collect(),
        }
    }

    /// Les blocs à données de tous les mondes ouverts, tenus à jour chunk par chunk.
    pub(super) fn plugin_tiles(&mut self) -> Arc<Vec<(String, TileChunks)>> {
        // (aucun plugin : rien à recopier)
        if self.plugins.catalog().plugins.is_empty() {
            return Arc::new(Vec::new());
        }
        let names = self.world_names();
        self.tile_mirrors.retain(|n, _| names.contains(n));
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let mut mirror = self.tile_mirrors.remove(&name);
            self.with_world(&name, |s| {
                let changed = s.world.tiles.take_changed();
                let mut chunks = match mirror.take() {
                    Some(m) => m,
                    None => {
                        // Première photo de ce monde : tous ses blocs
                        let mut all: std::collections::HashMap<
                            (i32, i32),
                            std::collections::HashMap<Pos, TileSnap>,
                        > = std::collections::HashMap::new();
                        for pos in s.world.tiles.positions() {
                            if let Some(t) = s.world.tiles.get(pos) {
                                all.entry((pos.0 >> 4, pos.2 >> 4))
                                    .or_default()
                                    .insert(pos, s.tile_snap(t));
                            }
                        }
                        mirror = Some(Arc::new(
                            all.into_iter().map(|(k, v)| (k, Arc::new(v))).collect(),
                        ));
                        return;
                    }
                };
                if !changed.is_empty() {
                    let map = Arc::make_mut(&mut chunks);
                    for pos in changed {
                        let key = (pos.0 >> 4, pos.2 >> 4);
                        let snap = s.world.tiles.get(pos).map(|t| s.tile_snap(t));
                        let chunk = Arc::make_mut(map.entry(key).or_default());
                        match snap {
                            Some(t) => {
                                chunk.insert(pos, t);
                            }
                            None => {
                                chunk.remove(&pos);
                            }
                        }
                        if chunk.is_empty() {
                            map.remove(&key);
                        }
                    }
                }
                mirror = Some(chunks);
            });
            if let Some(m) = mirror {
                self.tile_mirrors.insert(name.clone(), m.clone());
                out.push((name, m));
            }
        }
        Arc::new(out)
    }

    /// Heure, météo et règles de chaque monde ouvert.
    pub(super) fn plugin_games(&self) -> Arc<Vec<(String, GameSnap)>> {
        let mut rules: Vec<(String, LVal)> = vec![
            ("keepInventory".into(), LVal::Bool(self.cfg.keep_inventory)),
            ("mobGriefing".into(), LVal::Bool(self.cfg.mob_griefing)),
            ("doFireTick".into(), LVal::Bool(self.cfg.fire_spreads)),
            (
                "doMobSpawning".into(),
                LVal::Bool(self.cfg.spawn_animals || self.cfg.spawn_monsters),
            ),
        ];
        for (vanilla, key) in RULES {
            rules.push((
                vanilla.to_string(),
                LVal::Bool(self.cfg.vanilla.get(key).unwrap_or(true)),
            ));
        }
        for (key, _) in crate::utils::vanilla::Vanilla::KEYS {
            rules.push((
                key.to_string(),
                LVal::Bool(self.cfg.vanilla.get(key).unwrap_or(true)),
            ));
        }
        let out = self
            .world_clocks()
            .into_iter()
            .map(|(name, time, frozen, sky, until, do_weather)| {
                let mut rules = rules.clone();
                rules.push(("doDaylightCycle".into(), LVal::Bool(!frozen)));
                rules.push(("doWeatherCycle".into(), LVal::Bool(do_weather)));
                let spawn = self.spawn_of(&name);
                (
                    name,
                    GameSnap {
                        time,
                        day_cycle: !frozen,
                        weather: match sky {
                            weather::Sky::Clear => "clear",
                            weather::Sky::Rain => "rain",
                            weather::Sky::Thunder => "thunder",
                        }
                        .to_string(),
                        weather_left: until.saturating_sub(self.tick),
                        rules,
                        difficulty: self.cfg.difficulty.name().to_string(),
                        spawn,
                    },
                )
            })
            .collect();
        Arc::new(out)
    }

    /// Un plugin change un inventaire d'un joueur : `key` = « main:5 » (inventaire, case à
    /// partir de 0, -1 pour tout vider), `value` = « quantité\tfiche ».
    pub(super) fn plugin_inv_action(&mut self, plugin: &str, player: &str, key: &str, value: &str) {
        let Some((which, slot)) = key.split_once(':') else {
            return;
        };
        let Ok(slot) = slot.parse::<i32>() else {
            return;
        };
        let (count, sheet) = value.split_once('\t').unwrap_or(("0", ""));
        let count = count.parse::<u8>().unwrap_or(0);
        let Some(stack) = self.plugin_stack(sheet, count) else {
            warn!(
                "[{}] inventaire:setItem : objet inconnu « {} »",
                plugin,
                crate::log::clean(sheet.split('\t').next().unwrap_or(""), 64)
            );
            return;
        };
        let Some(addr) = self.addr_of(player) else {
            return;
        };
        let Some(c) = self.clients.get_mut(&addr) else {
            return;
        };
        let slots: &mut [inventory::ItemStack] = match which {
            "main" => &mut c.inv.main.slots,
            "armor" => &mut c.inv.armor.slots,
            "offhand" => &mut c.inv.offhand.slots,
            "ender" => &mut c.inv.ender,
            _ => return,
        };
        if slot == -1 {
            slots
                .iter_mut()
                .for_each(|s| *s = inventory::ItemStack::EMPTY);
        } else if let Some(s) = slots.get_mut(slot as usize) {
            *s = stack;
        } else {
            return;
        }
        // (des numéros de pile neufs : le jeu ne confond pas l'objet posé avec l'ancien)
        if which != "ender" {
            for i in 0..c.inv.main.slots.len() {
                if !c.inv.main.slots[i].is_empty() && c.inv.main.slots[i].net_id == 0 {
                    c.inv.main.slots[i].net_id = c.inv.fresh_net_id();
                }
            }
            for i in 0..c.inv.armor.slots.len() {
                if !c.inv.armor.slots[i].is_empty() && c.inv.armor.slots[i].net_id == 0 {
                    c.inv.armor.slots[i].net_id = c.inv.fresh_net_id();
                }
            }
            for i in 0..c.inv.offhand.slots.len() {
                if !c.inv.offhand.slots[i].is_empty() && c.inv.offhand.slots[i].net_id == 0 {
                    c.inv.offhand.slots[i].net_id = c.inv.fresh_net_id();
                }
            }
        }
        c.inv_touched = true;
        let ender_open = c.inv.ender_open;
        match which {
            "ender" if ender_open => {
                let slots = c.inv.ender.clone();
                self.send_block_content(&addr, &slots);
            }
            "ender" => {}
            "armor" | "offhand" => {
                self.send_inventory_with(&addr, true);
                self.show_held(&addr);
            }
            _ => {
                self.send_inventory(&addr);
                self.show_held(&addr);
            }
        }
    }

    /// Un plugin change les données d'un bloc : `at` = « x y z », `key` = « slot:3 »,
    /// « clear » ou « data:Text ».
    pub(super) fn plugin_tile_action(&mut self, plugin: &str, at: &str, key: &str, value: &str) {
        let v: Vec<i32> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
        let [x, y, z] = v[..] else {
            return;
        };
        let pos = (x, y, z);
        // (coffre marqué par `setLootTable` : il tire sa table avant d'être changé)
        if self.loot_chests.contains_key(&pos) {
            self.fill_marked_chest(pos);
        }
        // (coffre jamais ouvert : ses données sont créées maintenant, butin compris)
        if self.world.tiles.get(pos).is_none() {
            let state = self.world.get(x, y, z);
            let Some(kind) = self.block_at_state(state).and_then(|b| b.tile()) else {
                return;
            };
            let Some(mut new) = crate::tile::create(kind) else {
                return;
            };
            if let Some(loot) = self.world.structure_chest(pos) {
                self.fill_loot(new.as_mut(), loot, pos);
            }
            self.world.tiles.insert(pos, new);
        }
        if key == "clear" || key.starts_with("slot:") {
            let stack = if key == "clear" {
                None
            } else {
                let (count, sheet) = value.split_once('\t').unwrap_or(("0", ""));
                match self.plugin_stack(sheet, count.parse().unwrap_or(0)) {
                    Some(s) => Some(s),
                    None => {
                        warn!(
                            "[{}] tile:setItem : objet inconnu « {} »",
                            plugin,
                            crate::log::clean(sheet.split('\t').next().unwrap_or(""), 64)
                        );
                        return;
                    }
                }
            };
            // « slot:0@3 » : case 0, et pour un cadre, l'objet tourné de 3 huitièmes de tour
            let (slot_text, rotation) =
                match key.strip_prefix("slot:").unwrap_or("0").split_once('@') {
                    Some((n, r)) => (n, r.parse::<i32>().ok().map(|r| r.rem_euclid(8))),
                    None => (key.strip_prefix("slot:").unwrap_or("0"), None),
                };
            let slot: usize = slot_text.parse().unwrap_or(0);
            let net = if stack.map(|s| s.is_empty()).unwrap_or(true) {
                0
            } else {
                self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
                    1_000_000_000
                } else {
                    self.tile_net_id + 1
                };
                self.tile_net_id
            };
            let Some(inv) = self
                .world
                .tiles
                .get_mut(pos)
                .and_then(|t| t.inventory_mut())
            else {
                return;
            };
            match stack {
                None => inv.clear_all(),
                Some(s) => {
                    if slot >= inv.slots().len() {
                        return;
                    }
                    inv.set_item(slot, inventory::ItemStack { net_id: net, ..s });
                }
            }
            // Un cadre montre ce qu'il porte : le jeu reçoit l'objet (« Item »)
            if self.world.tiles.get(pos).map(|t| t.tile_type())
                == Some(crate::block::TileType::ItemFrame)
            {
                let tag = stack
                    .filter(|s| !s.is_empty())
                    .and_then(|s| self.item_tag(&s));
                if let Some(h) = self
                    .world
                    .tiles
                    .get_mut(pos)
                    .and_then(|t| t.as_holder_mut())
                {
                    h.shown = tag
                        .map(|t| vec![("Item".to_string(), t)])
                        .unwrap_or_default();
                    if let Some(r) = rotation {
                        h.number = r;
                    }
                }
                self.refresh_decor(pos);
                return;
            }
            // Ceux qui regardent ce coffre voient le changement
            let first = self.halves(pos).first().copied().unwrap_or(pos);
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.inv.block_pos == Some(first) && !c.inv.ender_open)
                .map(|(a, _)| *a)
                .collect();
            for a in viewers {
                if self.load_block_view(&a) {
                    let slots = self
                        .clients
                        .get(&a)
                        .map(|c| c.inv.block.slots.clone())
                        .unwrap_or_default();
                    self.send_block_content(&a, &slots);
                }
            }
            return;
        }
        let Some(name) = key.strip_prefix("data:") else {
            return;
        };
        let Some(tile) = self.world.tiles.get_mut(pos) else {
            return;
        };
        let current = tile.save_extra();
        let Some((_, like)) = current.iter().find(|(k, _)| *k == name) else {
            warn!(
                "[{}] tile:setData : ce bloc n'a pas de donnée « {} »",
                plugin,
                crate::log::clean(name, 32)
            );
            return;
        };
        let value = if name == "Text" {
            // (texte d'un panneau : quatre lignes, sans caractère de contrôle)
            value
                .chars()
                .filter(|c| *c == '\n' || !c.is_control())
                .take(512)
                .collect::<String>()
        } else {
            value.to_string()
        };
        let Some(tag) = tag_like(like, &value) else {
            warn!(
                "[{}] tile:setData : valeur invalide pour « {} »",
                plugin,
                crate::log::clean(name, 32)
            );
            return;
        };
        tile.load_extra(name, &tag);
        self.world.tiles.dirty = true;
        // (les joueurs revoient le bloc au prochain passage de `sync_decor`)
        for c in self.clients.values_mut() {
            c.decor_seen.remove(&pos);
        }
    }

    /// Un plugin change l'heure, la météo ou une règle du monde où l'action a été menée.
    pub(super) fn plugin_game_action(&mut self, plugin: &str, key: &str, value: &str) {
        match key {
            "time" => {
                let Ok(time) = value.parse::<i64>() else {
                    return;
                };
                let time = time.clamp(0, i32::MAX as i64);
                self.set_world_time(time);
                self.broadcast(bedrock::ID_SET_TIME, &bedrock::set_time(time as i32), None);
            }
            "daycycle" => {
                self.set_daylight_cycle(value == "true");
                self.world.dirty = true;
            }
            "spawn" => {
                let v: Vec<i32> = value
                    .split_whitespace()
                    .filter_map(|n| n.parse().ok())
                    .collect();
                if v.len() == 3 {
                    if let Err(e) = self.set_world_spawn((v[0], v[1], v[2])) {
                        warn!("[{}] monde:setSpawn : {}", plugin, e);
                    }
                }
            }
            "difficulty" => match crate::utils::difficulty::Difficulty::parse(value) {
                Some(d) => self.set_difficulty(d),
                None => warn!(
                    "[{}] server.setDifficulty : peaceful, easy, normal ou hard",
                    plugin
                ),
            },
            "weather" => {
                let mut words = value.split(' ');
                let Some(sky) = words.next().and_then(weather::Sky::parse) else {
                    warn!("[{}] world:setWeather : clear, rain ou thunder", plugin);
                    return;
                };
                let span = words
                    .next()
                    .and_then(|t| t.parse::<u64>().ok())
                    .filter(|t| *t > 0)
                    .map(|t| t.min(20 * 1_000_000));
                self.set_weather(sky, span);
            }
            k => {
                let Some(rule) = k.strip_prefix("rule:").and_then(rule_name) else {
                    warn!(
                        "[{}] setGameRule : règle inconnue « {} »",
                        plugin,
                        crate::log::clean(k.trim_start_matches("rule:"), 48)
                    );
                    return;
                };
                let on = value == "true";
                match rule.as_str() {
                    "keepInventory" => self.cfg.keep_inventory = on,
                    "mobGriefing" => self.cfg.mob_griefing = on,
                    "doFireTick" => self.cfg.fire_spreads = on,
                    "doMobSpawning" => {
                        self.cfg.spawn_animals = on;
                        self.cfg.spawn_monsters = on;
                    }
                    "doDaylightCycle" => {
                        self.set_daylight_cycle(on);
                        self.world.dirty = true;
                    }
                    "doWeatherCycle" => {
                        self.do_weather = on;
                        self.world.dirty = true;
                    }
                    other => {
                        let key = RULES
                            .iter()
                            .find(|(v, _)| *v == other)
                            .map(|(_, k)| *k)
                            .unwrap_or(other);
                        self.cfg.vanilla.set(key, on);
                    }
                }
            }
        }
    }

    /// Les mises à jour de blocs programmées par les plugins (`monde:scheduleBlockUpdate`)
    /// arrivées à échéance dans ce monde : BlockUpdateEvent, cause « scheduled ».
    pub(super) fn scheduled_block_updates(&mut self) {
        let due: Vec<u64> = self
            .block_updates
            .range(..=self.tick)
            .map(|(t, _)| *t)
            .collect();
        let mut here = Vec::new();
        for t in due {
            let Some(list) = self.block_updates.remove(&t) else {
                continue;
            };
            let (mine, others): (Vec<_>, Vec<_>) =
                list.into_iter().partition(|(w, _)| *w == self.realm);
            here.extend(mine.into_iter().map(|(_, p)| p));
            // (celles d'un monde fermé entre-temps sont oubliées ; celles d'un autre monde
            // ouvert attendent son tour)
            let open = self.world_names();
            let others: Vec<_> = others
                .into_iter()
                .filter(|(w, _)| open.contains(w))
                .collect();
            if !others.is_empty() {
                self.block_updates.entry(t).or_default().extend(others);
            }
        }
        if !self.plugins.listens("BlockUpdateEvent") {
            return;
        }
        here.sort();
        here.dedup();
        for pos in here.into_iter().take(1024) {
            if !self.world.is_ready(pos.0 >> 4, pos.2 >> 4) {
                continue;
            }
            self.block_update_event(pos, "scheduled");
        }
    }

    /// BlockUpdateEvent pour ce bloc (cause : « scheduled » ou « random »).
    pub(super) fn block_update_event(&mut self, pos: Pos, cause: &str) {
        let state = self.world.get(pos.0, pos.1, pos.2);
        let fields = vec![
            ("block", self.block_json(state, pos)),
            ("cause", Json::Str(cause.to_string())),
            ("world", Json::Str(self.realm.clone())),
        ];
        self.fire("BlockUpdateEvent", fields);
    }
}

// ---- Recettes de plugin -----------------------------------------------------------------

impl Server {
    /// Le paquet de recettes, réécrit avec celles des plugins, pour chaque version du jeu ;
    /// renvoyé aux joueurs déjà là (le jeu remplace alors toutes ses recettes).
    pub(super) fn refresh_plugin_recipes(&mut self) {
        self.recipes_stamp = crate::data::plugin_recipes::stamp();
        let Some(data) = self.data.clone() else {
            return;
        };
        let originals: Vec<(i32, Vec<u8>)> = self
            .crafting_vanilla
            .iter()
            .map(|(p, b)| (*p, b.clone()))
            .collect();
        for (protocol, original) in originals {
            let item = |name: &str| {
                let id = data.item(name)?.id;
                Some((id, self.net_block(id)))
            };
            let body = crate::data::plugin_recipes::rewrite_crafting(&original, &item)
                .unwrap_or_else(|| {
                    warn!("Recettes de plugin : paquet de recettes illisible pour le protocole {}, envoyé tel quel", protocol);
                    original.clone()
                });
            if self.cfg.network_compression && body.len() >= CACHE_FROM {
                self.captured_ready.insert(
                    (protocol, 52),
                    Arc::new(bedrock::encode_packet_with(
                        52,
                        &body,
                        true,
                        crate::utils::deflate::Level::Best,
                    )),
                );
            } else {
                self.captured_ready.remove(&(protocol, 52));
            }
            if let Some(found) = self.captured.get_mut(&protocol) {
                found.insert(52, body);
            }
            let players: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.joined && c.stage == Stage::InGame && c.protocol == protocol)
                .map(|(a, _)| *a)
                .collect();
            for addr in players {
                self.send_captured(&addr, 52);
            }
        }
    }

    /// `server.getCraftingManager()` : `op` (« shaped », « shapeless », « remove »,
    /// « furnace », « nofurnace », « brew », « nobrew ») ; `id` : nom de la recette ou objet
    /// visé ; `value` : champs séparés par des tabulations.
    pub(super) fn plugin_recipe_action(&mut self, plugin: &str, id: &str, op: &str, value: &str) {
        use crate::data::plugin_recipes as pr;
        let f: Vec<&str> = value.split('\t').collect();
        let get = |i: usize| f.get(i).copied().unwrap_or("");
        let num = |i: usize| get(i).parse::<f64>().ok();
        let result = match op {
            "shaped" | "shapeless" => {
                // largeur, hauteur, objet obtenu, quantité, variante, puis les cases
                let (width, height) = if op == "shaped" {
                    (
                        num(0).unwrap_or(0.0) as usize,
                        num(1).unwrap_or(0.0) as usize,
                    )
                } else {
                    (0, 0)
                };
                let cells = f
                    .iter()
                    .skip(5)
                    .take(9)
                    .map(|c| (!c.is_empty()).then(|| c.to_string()))
                    .collect();
                let craft = pr::Craft {
                    id: id.to_string(),
                    width,
                    height,
                    cells,
                    output: get(2).to_string(),
                    count: num(3).unwrap_or(1.0).clamp(1.0, 64.0) as u8,
                    meta: num(4).unwrap_or(0.0).clamp(0.0, 32767.0) as u16,
                };
                let known = |n: &str| {
                    n.starts_with("tag:")
                        || self
                            .data
                            .as_ref()
                            .map(|d| d.item(n).is_some())
                            .unwrap_or(true)
                };
                if !known(&craft.output) {
                    Err(format!("objet inconnu : {}", craft.output))
                } else if let Some(bad) = craft.cells.iter().flatten().find(|c| !known(c)) {
                    Err(format!("objet inconnu : {}", bad))
                } else {
                    pr::add_craft(craft)
                }
            }
            "remove" => {
                pr::remove_craft(id);
                Ok(())
            }
            "furnace" => pr::add_smelt(id, get(0), get(1), num(2).unwrap_or(0.1) as f32),
            "nofurnace" => {
                pr::remove_smelt(id);
                Ok(())
            }
            "brew" => {
                let meta = |i: usize| num(i).filter(|m| *m >= 0.0).map(|m| m.min(32767.0) as u16);
                pr::add_brew(id, meta(0), get(1), get(2), meta(3))
            }
            "nobrew" => {
                pr::remove_brew(id, get(0));
                Ok(())
            }
            // tailleur : bloc, objet obtenu, quantité ; forgeron : modèle, objet, matière, résultat
            "stonecutter" => {
                let known = |n: &str| {
                    n.starts_with("tag:")
                        || self
                            .data
                            .as_ref()
                            .map(|d| d.item(n).is_some())
                            .unwrap_or(true)
                };
                if !known(get(0)) || !known(get(1)) {
                    Err(format!("objet inconnu : {} ou {}", get(0), get(1)))
                } else {
                    pr::add_cut(
                        id,
                        get(0),
                        get(1),
                        num(2).unwrap_or(1.0).clamp(1.0, 64.0) as u8,
                    )
                }
            }
            "nostonecutter" => {
                pr::remove_cut(id);
                Ok(())
            }
            "smithing" => {
                let known = |n: &str| {
                    n.starts_with("tag:")
                        || self
                            .data
                            .as_ref()
                            .map(|d| d.item(n).is_some())
                            .unwrap_or(true)
                };
                if let Some(bad) = (0..4).map(get).find(|n| !known(n)) {
                    Err(format!("objet inconnu : {}", bad))
                } else {
                    pr::add_smith(id, get(0), get(1), get(2), get(3))
                }
            }
            "nosmithing" => {
                pr::remove_smith(id);
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            warn!("[{}] recette « {} » refusée : {}", plugin, id, e);
        }
    }
}

// ---- Butin des coffres de structure --------------------------------------------------------

impl Server {
    /// Les objets tirés d'une table de butin : (case, nom, nombre, variante).
    pub(super) fn loot_lines(
        &self,
        loot: crate::world::structures::Loot,
        seed: u64,
        pos: (i32, i32, i32),
    ) -> Vec<(usize, String, u8, u16)> {
        use crate::world::structures::plugin_loot;
        // (une table de plugin du même nom prend la place de celle du jeu)
        if let Some(t) = plugin_loot::get(loot.name()) {
            return plugin_loot::roll(&t, seed, pos);
        }
        crate::world::structures::loot(loot, seed, pos)
            .into_iter()
            .map(|(slot, name, count)| (slot, name.to_string(), count, 0))
            .collect()
    }

    /// `server.lootTables` : `op` « register » (valeur : tirages min et max, puis une ligne
    /// par objet : nom, min, max, poids, variante) ou « remove » ; `lootchest` : le coffre
    /// en (x, y, z) de ce monde tire cette table à sa première ouverture.
    pub(super) fn plugin_loot_action(&mut self, plugin: &str, name: &str, op: &str, value: &str) {
        use crate::world::structures::plugin_loot;
        match op {
            // (au chargement des plugins, les objets du jeu ne sont pas encore connus : la
            // table attend qu'ils le soient, dans l'ordre des appels)
            "register" | "remove" if self.data.is_none() && !self.items_checked => {
                if self.loot_waiting.len() < 4096 {
                    self.loot_waiting.push((
                        plugin.to_string(),
                        name.to_string(),
                        op.to_string(),
                        value.to_string(),
                    ));
                }
            }
            "register" => {
                let mut lines = value.lines();
                let rolls: Vec<u32> = lines
                    .next()
                    .unwrap_or("1 1")
                    .split_whitespace()
                    .filter_map(|v| v.parse().ok())
                    .collect();
                let mut entries = Vec::new();
                for line in lines.take(256) {
                    let f: Vec<&str> = line.split('\t').collect();
                    let num = |i: usize, d: u32| {
                        f.get(i).and_then(|v| v.parse::<u32>().ok()).unwrap_or(d)
                    };
                    let item = f.first().copied().unwrap_or("");
                    if self
                        .item_id(item.trim_start_matches("minecraft:"))
                        .is_none()
                    {
                        warn!(
                            "[{}] server.lootTables.register : objet inconnu « {} »",
                            plugin, item
                        );
                        continue;
                    }
                    entries.push(plugin_loot::Entry {
                        item: item.to_string(),
                        min: num(1, 1).min(64) as u8,
                        max: num(2, 1).min(64) as u8,
                        weight: num(3, 1).min(1_000_000),
                        meta: num(4, 0).min(u16::MAX as u32) as u16,
                    });
                }
                let table = plugin_loot::Table {
                    rolls: (
                        rolls.first().copied().unwrap_or(1),
                        rolls.get(1).copied().unwrap_or(1),
                    ),
                    entries,
                };
                if !plugin_loot::register(name, table) {
                    warn!("[{}] server.lootTables.register : trop de tables", plugin);
                }
            }
            "remove" => plugin_loot::remove(name),
            "chest" => {
                let v: Vec<i32> = value.split(' ').filter_map(|n| n.parse().ok()).collect();
                let Some(loot) = crate::world::structures::Loot::from_name(name) else {
                    warn!(
                        "[{}] monde:setLootTable : table inconnue « {} »",
                        plugin, name
                    );
                    return;
                };
                if let [x, y, z] = v[..] {
                    if self.loot_chests.len() < 100_000 {
                        self.loot_chests.insert((x, y, z), loot);
                        self.loot_chests_dirty = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// Les objets du jeu et des plugins sont connus (ou ne le seront pas) : les tables de
    /// butin inscrites pendant le chargement des plugins sont vérifiées et inscrites.
    pub(super) fn items_ready(&mut self) {
        self.items_checked = true;
        for (plugin, name, op, value) in std::mem::take(&mut self.loot_waiting) {
            self.plugin_loot_action(&plugin, &name, &op, &value);
        }
    }

    /// Un coffre que `monde:setLootTable` a marqué : il tire sa table maintenant (première
    /// ouverture, ou lecture par un plugin).
    pub(super) fn fill_marked_chest(&mut self, pos: (i32, i32, i32)) {
        let Some(loot) = self.loot_chests.remove(&pos) else {
            return;
        };
        self.loot_chests_dirty = true;
        if let Some(mut tile) = self.world.tiles.remove(pos) {
            if let Some(inv) = tile.inventory_mut() {
                for i in 0..inv.slots().len() {
                    inv.set_item(i, inventory::ItemStack::EMPTY);
                }
            }
            self.fill_loot(tile.as_mut(), loot, pos);
            self.world.tiles.insert(pos, tile);
        } else {
            let state = self.world.get(pos.0, pos.1, pos.2);
            if let Some(kind) = self.block_at_state(state).and_then(|b| b.tile()) {
                if let Some(mut new) = crate::tile::create(kind) {
                    self.fill_loot(new.as_mut(), loot, pos);
                    self.world.tiles.insert(pos, new);
                }
            }
        }
    }

    pub(super) fn save_loot_chests(&mut self) {
        if !std::mem::take(&mut self.loot_chests_dirty) {
            return;
        }
        let text: String = self
            .loot_chests
            .iter()
            .map(|(p, l)| format!("{} {} {} {}\n", p.0, p.1, p.2, l.name()))
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("loot_chests.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_loot_chests(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("loot_chests.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(100_000) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if let [x, y, z, name] = f[..] {
                if let (Ok(x), Ok(y), Ok(z), Some(l)) = (
                    x.parse(),
                    y.parse(),
                    z.parse(),
                    crate::world::structures::Loot::from_name(name),
                ) {
                    self.loot_chests.insert((x, y, z), l);
                }
            }
        }
    }

    /// LootGenerateEvent : le butin d'un coffre de structure, ouvert pour la première fois.
    pub(super) fn loot_event(
        &mut self,
        loot: crate::world::structures::Loot,
        pos: (i32, i32, i32),
        items: Vec<(usize, inventory::ItemStack)>,
    ) -> Vec<(usize, inventory::ItemStack)> {
        let table = loot.name().to_string();
        let list = items
            .iter()
            .map(|(slot, s)| {
                let snap = self.item_snap(s);
                Json::Obj(vec![
                    ("slot".into(), Json::Num(*slot as f64)),
                    ("name".into(), Json::Str(snap.name)),
                    ("count".into(), Json::Num(snap.count as f64)),
                ])
            })
            .collect();
        let out = self.fire(
            "LootGenerateEvent",
            vec![
                ("lootTable", Json::Str(table)),
                ("x", Json::Num(pos.0 as f64)),
                ("y", Json::Num(pos.1 as f64)),
                ("z", Json::Num(pos.2 as f64)),
                ("items", Json::Arr(list)),
                ("world", Json::Str(self.realm.clone())),
            ],
        );
        if cancelled(&out) {
            return Vec::new();
        }
        let Some(changed) = out
            .as_ref()
            .and_then(|v| v.get("loot"))
            .and_then(|b| b.as_arr())
        else {
            return items;
        };
        let mut result = Vec::new();
        for e in changed.iter().take(256) {
            let (Some(slot), Some(sheet)) = (
                e.get("slot").and_then(|v| v.as_f64()),
                e.get("sheet").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            let count = e.get("count").and_then(|v| v.as_f64()).unwrap_or(1.0);
            if let Some(stack) = self.plugin_stack(sheet, count.clamp(1.0, 64.0) as u8) {
                if !stack.is_empty() && slot >= 0.0 {
                    result.push((slot as usize, stack));
                }
            }
        }
        result
    }
}

// ---- Échanges des villageois ----------------------------------------------------------------

impl Server {
    /// `server.trades` : `op` « add » (champs : objet demandé, quantité, second objet,
    /// quantité, objet vendu, quantité, échanges, niveau), « remove » (objet vendu), « clear »
    /// ou « reset ».
    pub(super) fn plugin_trade_action(&mut self, plugin: &str, job: &str, op: &str, value: &str) {
        use super::mobs::plugin_trades as pt;
        let Some(id) = pt::job_of(job) else {
            warn!("[{}] server.trades : métier inconnu « {} »", plugin, job);
            return;
        };
        let f: Vec<&str> = value.split('\t').collect();
        let get = |i: usize| f.get(i).copied().unwrap_or("");
        let num = |i: usize, d: f64| get(i).parse::<f64>().unwrap_or(d);
        let result = match op {
            "add" => {
                let known = |n: &str| self.item_id(n.trim_start_matches("minecraft:")).is_some();
                let b = get(2);
                if !known(get(0)) || !known(get(4)) || (!b.is_empty() && !known(b)) {
                    Err(format!(
                        "objet inconnu dans l'offre : {}",
                        value.replace('\t', " ")
                    ))
                } else {
                    pt::add(
                        id,
                        (get(0), num(1, 1.0).clamp(1.0, 64.0) as u8),
                        (!b.is_empty()).then(|| (b, num(3, 1.0).clamp(1.0, 64.0) as u8)),
                        (get(4), num(5, 1.0).clamp(1.0, 64.0) as u8),
                        num(6, 12.0) as i32,
                        num(7, 1.0) as i32,
                    )
                }
            }
            "remove" => {
                pt::remove(id, get(0));
                Ok(())
            }
            "clear" | "reset" => {
                pt::clear(id, op == "reset");
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            warn!("[{}] server.trades : {}", plugin, e);
        }
    }
}
