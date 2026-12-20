//! Butin des coffres de structure : tables du jeu, tables des plugins
//! (`server.lootTables`), tirage au premier clic du joueur.

use super::*;

/// Ce que contient un coffre de structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loot {
    Village,
    DesertPyramid,
    JungleTemple,
    Mineshaft,
    PillagerOutpost,
    AncientCity,
    TrialCorridor,
    TrialSupply,
    ShipwreckSupply,
    ShipwreckTreasure,
    ShipwreckMap,
    OceanRuin,
    Igloo,
    RuinedPortal,
    WoodlandMansion,
    /// Coffres des forteresses du Nether
    NetherFortress,
    /// Vestiges de bastion : logements (et coffres ordinaires), pont, écuries, trésor
    BastionOther,
    BastionBridge,
    BastionHoglinStable,
    BastionTreasure,
    /// Forts : l'autel d'un couloir, la réserve d'un carrefour, la bibliothèque
    StrongholdCorridor,
    StrongholdCrossing,
    StrongholdLibrary,
    /// Coffres des cités et des navires de l'End
    EndCity,
    /// Trésor enfoui sous une plage (le cœur de la mer toujours)
    BuriedTreasure,
    /// Coffres des donjons
    Dungeon,
    /// Sable et gravier suspects, au pinceau : un seul objet tiré (pyramide du désert, puits
    /// du désert, ruines océaniques froides et chaudes, ruines de piste communes et rares)
    ArchaeologyDesertPyramid,
    ArchaeologyDesertWell,
    ArchaeologyOceanRuinCold,
    ArchaeologyOceanRuinWarm,
    ArchaeologyTrailCommon,
    ArchaeologyTrailRare,
    /// Coffres-forts des chambres des épreuves (ouverts d'une clé), et sinistres (clé sinistre)
    TrialVault,
    TrialVaultOminous,
    /// Table de butin d'un plugin (`server.lootTables.register`), par son numéro (voir
    /// `plugin_loot::intern`)
    Plugin(u16),
}

impl Loot {
    /// Toutes les sortes de butin, avec le nom que voient les plugins (`LootGenerateEvent`).
    pub const ALL: [(Loot, &'static str); 34] = [
        (Loot::Village, "village"),
        (Loot::DesertPyramid, "desert_pyramid"),
        (Loot::JungleTemple, "jungle_temple"),
        (Loot::Mineshaft, "mineshaft"),
        (Loot::PillagerOutpost, "pillager_outpost"),
        (Loot::AncientCity, "ancient_city"),
        (Loot::TrialCorridor, "trial_corridor"),
        (Loot::TrialSupply, "trial_supply"),
        (Loot::ShipwreckSupply, "shipwreck_supply"),
        (Loot::ShipwreckTreasure, "shipwreck_treasure"),
        (Loot::ShipwreckMap, "shipwreck_map"),
        (Loot::OceanRuin, "ocean_ruin"),
        (Loot::Igloo, "igloo"),
        (Loot::RuinedPortal, "ruined_portal"),
        (Loot::WoodlandMansion, "woodland_mansion"),
        (Loot::NetherFortress, "nether_fortress"),
        (Loot::BastionOther, "bastion_other"),
        (Loot::BastionBridge, "bastion_bridge"),
        (Loot::BastionHoglinStable, "bastion_hoglin_stable"),
        (Loot::BastionTreasure, "bastion_treasure"),
        (Loot::StrongholdCorridor, "stronghold_corridor"),
        (Loot::StrongholdCrossing, "stronghold_crossing"),
        (Loot::StrongholdLibrary, "stronghold_library"),
        (Loot::EndCity, "end_city"),
        (Loot::BuriedTreasure, "buried_treasure"),
        (Loot::Dungeon, "dungeon"),
        (Loot::ArchaeologyDesertPyramid, "archaeology_desert_pyramid"),
        (Loot::ArchaeologyDesertWell, "archaeology_desert_well"),
        (
            Loot::ArchaeologyOceanRuinCold,
            "archaeology_ocean_ruin_cold",
        ),
        (
            Loot::ArchaeologyOceanRuinWarm,
            "archaeology_ocean_ruin_warm",
        ),
        (
            Loot::ArchaeologyTrailCommon,
            "archaeology_trail_ruins_common",
        ),
        (Loot::ArchaeologyTrailRare, "archaeology_trail_ruins_rare"),
        (Loot::TrialVault, "trial_vault"),
        (Loot::TrialVaultOminous, "trial_vault_ominous"),
    ];

    /// Le nom de ce butin (« desert_pyramid »).
    pub fn name(self) -> &'static str {
        if let Loot::Plugin(i) = self {
            return plugin_loot::name_of(i);
        }
        Self::ALL
            .iter()
            .find(|(l, _)| *l == self)
            .map(|(_, n)| *n)
            .unwrap_or("?")
    }

    /// Le butin d'après son nom (« desert_pyramid », ou « monplugin:tresor » pour une table
    /// de plugin).
    pub fn from_name(name: &str) -> Option<Loot> {
        let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
        if let Some(l) = Self::ALL.iter().find(|(_, n)| *n == short).map(|(l, _)| *l) {
            return Some(l);
        }
        // (une table de plugin porte l'espace de noms de son plugin)
        if name.contains(':') && !name.starts_with("minecraft:") {
            return plugin_loot::intern(name).map(Loot::Plugin);
        }
        None
    }
}

/// Tables de butin des plugins (`server.lootTables`) : elles s'ajoutent aux tables du jeu ou
/// en prennent la place (même nom). Partagées par tout le processus ; `reload` les vide.
pub mod plugin_loot {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Une ligne : objet (nom complet), quantité de `min` à `max`, poids, variante.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Entry {
        pub item: String,
        pub min: u8,
        pub max: u8,
        pub weight: u32,
        pub meta: u16,
    }

    /// Une table : nombre de tirages (de… à…), lignes.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Table {
        pub rolls: (u32, u32),
        pub entries: Vec<Entry>,
    }

    /// Tables au plus, et noms retenus au plus.
    pub const MAX_TABLES: usize = 1024;
    const MAX_NAMES: usize = 4096;

    static TABLES: Mutex<Option<HashMap<String, Arc<Table>>>> = Mutex::new(None);
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    fn key(name: &str) -> String {
        name.trim_start_matches("minecraft:").to_ascii_lowercase()
    }

    /// Numéro d'un nom de table de plugin (le même pour toute la vie du processus).
    pub fn intern(name: &str) -> Option<u16> {
        let name = key(name);
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = names.iter().position(|n| *n == name) {
            return Some(i as u16);
        }
        if names.len() >= MAX_NAMES {
            return None;
        }
        names.push(Box::leak(name.into_boxed_str()));
        Some((names.len() - 1) as u16)
    }

    pub fn name_of(i: u16) -> &'static str {
        NAMES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(i as usize)
            .copied()
            .unwrap_or("?")
    }

    /// Enregistre (ou remplace) une table. Faux s'il y en a déjà trop.
    pub fn register(name: &str, table: Table) -> bool {
        let mut all = TABLES.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        let name = key(name);
        if all.len() >= MAX_TABLES && !all.contains_key(&name) {
            return false;
        }
        all.insert(name, Arc::new(table));
        true
    }

    pub fn remove(name: &str) {
        if let Some(all) = TABLES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.remove(&key(name));
        }
    }

    pub fn clear_all() {
        *TABLES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn get(name: &str) -> Option<Arc<Table>> {
        TABLES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .get(&key(name))
            .cloned()
    }

    /// Tire une table comme celles du jeu : (case 0 à 26, objet, nombre, variante). Le même
    /// tirage pour une graine et une position données.
    pub fn roll(t: &Table, seed: u64, pos: (i32, i32, i32)) -> Vec<(usize, String, u8, u16)> {
        let mut rng = super::Rng::new(super::mix(
            seed ^ (pos.1 as u64).wrapping_mul(0x9e37),
            pos.0 as i64,
            pos.2 as i64,
            4243,
        ));
        let total: u32 = t.entries.iter().map(|e| e.weight).sum();
        if total == 0 {
            return Vec::new();
        }
        let (lo, hi) = (t.rolls.0.min(t.rolls.1), t.rolls.0.max(t.rolls.1).min(27));
        let rolls = lo.min(27) + rng.below(hi - lo.min(hi) + 1);
        let mut used = [false; 27];
        let mut out = Vec::new();
        for _ in 0..rolls {
            let mut pick = rng.below(total);
            let Some(e) = t.entries.iter().find(|e| {
                if pick < e.weight {
                    true
                } else {
                    pick -= e.weight;
                    false
                }
            }) else {
                continue;
            };
            let (a, b) = (e.min.min(e.max), e.min.max(e.max));
            let count = a + rng.below((b - a) as u32 + 1) as u8;
            if count == 0 {
                continue;
            }
            let mut slot = rng.below(27) as usize;
            while used[slot] {
                slot = (slot + 1) % 27;
            }
            used[slot] = true;
            out.push((slot, e.item.clone(), count, e.meta));
        }
        out
    }
}

// --- Butin ------------------------------------------------------------------------------

/// Objets possibles : (nom, minimum, maximum, poids).
pub(super) fn table(kind: Loot) -> (&'static [(&'static str, u8, u8, u32)], (u32, u32)) {
    match kind {
        // (les tables des plugins sont tirées par `plugin_loot::roll`)
        Loot::Plugin(_) => (&[], (0, 0)),
        // Archéologie (tables du jeu) : un objet par bloc
        Loot::ArchaeologyDesertPyramid => (
            &[
                ("archer_pottery_sherd", 1, 1, 1),
                ("miner_pottery_sherd", 1, 1, 1),
                ("prize_pottery_sherd", 1, 1, 1),
                ("skull_pottery_sherd", 1, 1, 1),
                ("diamond", 1, 1, 1),
                ("tnt", 1, 1, 1),
                ("gunpowder", 1, 1, 1),
                ("emerald", 1, 1, 1),
            ],
            (1, 1),
        ),
        Loot::ArchaeologyDesertWell => (
            &[
                ("arms_up_pottery_sherd", 1, 1, 2),
                ("brewer_pottery_sherd", 1, 1, 2),
                ("brick", 1, 1, 1),
                ("emerald", 1, 1, 1),
                ("stick", 1, 1, 1),
                ("suspicious_stew", 1, 1, 1),
            ],
            (1, 1),
        ),
        Loot::ArchaeologyOceanRuinCold => (
            &[
                ("blade_pottery_sherd", 1, 1, 1),
                ("explorer_pottery_sherd", 1, 1, 1),
                ("mourner_pottery_sherd", 1, 1, 1),
                ("plenty_pottery_sherd", 1, 1, 1),
                ("iron_axe", 1, 1, 1),
                ("emerald", 1, 1, 2),
                ("wheat", 1, 1, 2),
                ("wooden_hoe", 1, 1, 2),
                ("coal", 1, 1, 2),
                ("gold_nugget", 1, 1, 2),
            ],
            (1, 1),
        ),
        Loot::ArchaeologyOceanRuinWarm => (
            &[
                ("angler_pottery_sherd", 1, 1, 1),
                ("shelter_pottery_sherd", 1, 1, 1),
                ("snort_pottery_sherd", 1, 1, 1),
                ("sniffer_egg", 1, 1, 1),
                ("iron_axe", 1, 1, 1),
                ("emerald", 1, 1, 2),
                ("wheat", 1, 1, 2),
                ("wooden_hoe", 1, 1, 2),
                ("coal", 1, 1, 2),
                ("gold_nugget", 1, 1, 2),
            ],
            (1, 1),
        ),
        Loot::ArchaeologyTrailCommon => (
            &[
                ("emerald", 1, 1, 2),
                ("wheat", 1, 1, 2),
                ("wooden_hoe", 1, 1, 2),
                ("clay_ball", 1, 1, 2),
                ("brick", 1, 1, 2),
                ("yellow_dye", 1, 1, 2),
                ("blue_dye", 1, 1, 2),
                ("light_blue_dye", 1, 1, 2),
                ("white_dye", 1, 1, 2),
                ("orange_dye", 1, 1, 2),
                ("red_candle", 1, 1, 2),
                ("green_candle", 1, 1, 2),
                ("purple_candle", 1, 1, 2),
                ("brown_candle", 1, 1, 2),
                ("magenta_stained_glass_pane", 1, 1, 1),
                ("pink_stained_glass_pane", 1, 1, 1),
                ("blue_stained_glass_pane", 1, 1, 1),
                ("light_blue_stained_glass_pane", 1, 1, 1),
                ("red_stained_glass_pane", 1, 1, 1),
                ("yellow_stained_glass_pane", 1, 1, 1),
                ("purple_stained_glass_pane", 1, 1, 1),
                ("spruce_hanging_sign", 1, 1, 1),
                ("oak_hanging_sign", 1, 1, 1),
                ("gold_nugget", 1, 1, 1),
                ("coal", 1, 1, 1),
                ("wheat_seeds", 1, 1, 1),
                ("beetroot_seeds", 1, 1, 1),
                ("deadbush", 1, 1, 1),
                ("flower_pot", 1, 1, 1),
                ("string", 1, 1, 1),
                ("lead", 1, 1, 1),
            ],
            (1, 1),
        ),
        Loot::ArchaeologyTrailRare => (
            &[
                ("burn_pottery_sherd", 1, 1, 1),
                ("danger_pottery_sherd", 1, 1, 1),
                ("friend_pottery_sherd", 1, 1, 1),
                ("heart_pottery_sherd", 1, 1, 1),
                ("heartbreak_pottery_sherd", 1, 1, 1),
                ("howl_pottery_sherd", 1, 1, 1),
                ("sheaf_pottery_sherd", 1, 1, 1),
                ("wayfinder_armor_trim_smithing_template", 1, 1, 1),
                ("raiser_armor_trim_smithing_template", 1, 1, 1),
                ("shaper_armor_trim_smithing_template", 1, 1, 1),
                ("host_armor_trim_smithing_template", 1, 1, 1),
                ("music_disc_relic", 1, 1, 1),
            ],
            (1, 1),
        ),
        // Coffres-forts : ce que donne une clé (deux à quatre tirages)
        Loot::TrialVault => (
            &[
                ("emerald", 2, 4, 5),
                ("arrow", 2, 8, 4),
                ("iron_ingot", 1, 2, 3),
                ("wind_charge", 1, 3, 4),
                ("honey_bottle", 1, 2, 3),
                ("ominous_bottle", 1, 1, 2),
                ("diamond", 1, 2, 1),
                ("shield", 1, 1, 2),
                ("bow", 1, 1, 2),
                ("crossbow", 1, 1, 2),
                ("iron_axe", 1, 1, 2),
                ("iron_chestplate", 1, 1, 2),
                ("golden_carrot", 1, 1, 2),
                ("golden_apple", 1, 1, 1),
                ("diamond_chestplate", 1, 1, 1),
                ("diamond_axe", 1, 1, 1),
                ("bolt_armor_trim_smithing_template", 1, 1, 1),
                ("guster_pottery_sherd", 1, 1, 1),
                ("scrape_pottery_sherd", 1, 1, 1),
                ("music_disc_precipice", 1, 1, 1),
            ],
            (2, 4),
        ),
        Loot::TrialVaultOminous => (
            &[
                ("emerald", 4, 10, 5),
                ("wind_charge", 4, 12, 4),
                ("diamond", 2, 3, 3),
                ("emerald_block", 1, 1, 2),
                ("iron_block", 1, 1, 2),
                ("crossbow", 1, 1, 2),
                ("golden_apple", 1, 1, 2),
                ("diamond_axe", 1, 1, 2),
                ("diamond_chestplate", 1, 1, 2),
                ("diamond_block", 1, 1, 1),
                ("enchanted_golden_apple", 1, 1, 1),
                ("flow_armor_trim_smithing_template", 1, 1, 1),
                ("flow_banner_pattern", 1, 1, 1),
                ("music_disc_creator", 1, 1, 1),
                ("heavy_core", 1, 1, 1),
            ],
            (2, 4),
        ),
        Loot::Village => (
            &[
                ("bread", 1, 4, 15),
                ("apple", 1, 5, 15),
                ("wheat", 2, 7, 10),
                ("potato", 1, 5, 10),
                ("carrot", 1, 5, 10),
                ("iron_ingot", 1, 3, 8),
                ("emerald", 1, 2, 5),
                ("oak_sapling", 1, 3, 8),
                ("torch", 2, 8, 8),
                ("coal", 1, 5, 8),
                ("leather", 1, 3, 5),
            ],
            (3, 7),
        ),
        Loot::DesertPyramid => (
            &[
                ("bone", 4, 6, 25),
                ("rotten_flesh", 3, 7, 16),
                ("gunpowder", 1, 8, 10),
                ("sand", 1, 8, 10),
                ("string", 1, 8, 10),
                ("spider_eye", 1, 3, 16),
                ("gold_ingot", 2, 7, 15),
                ("iron_ingot", 1, 5, 15),
                ("emerald", 1, 3, 15),
                ("diamond", 1, 3, 5),
                ("golden_apple", 1, 1, 15),
                ("saddle", 1, 1, 20),
                ("iron_horse_armor", 1, 1, 15),
                ("golden_horse_armor", 1, 1, 10),
                ("diamond_horse_armor", 1, 1, 5),
                ("book", 1, 1, 20),
            ],
            (2, 6),
        ),
        Loot::JungleTemple => (
            &[
                ("bamboo", 1, 3, 15),
                ("gold_ingot", 2, 7, 15),
                ("iron_ingot", 1, 5, 15),
                ("emerald", 1, 3, 2),
                ("diamond", 1, 3, 3),
                ("bone", 4, 6, 20),
                ("rotten_flesh", 3, 7, 16),
                ("saddle", 1, 1, 3),
                ("iron_horse_armor", 1, 1, 1),
                ("golden_horse_armor", 1, 1, 1),
                ("book", 1, 1, 1),
            ],
            (2, 6),
        ),
        Loot::Mineshaft => (
            &[
                ("rail", 4, 8, 20),
                ("torch", 1, 16, 15),
                ("bread", 1, 3, 15),
                ("coal", 3, 8, 10),
                ("iron_ingot", 1, 5, 10),
                ("gold_ingot", 1, 3, 5),
                ("redstone", 4, 9, 5),
                ("lapis_lazuli", 4, 9, 5),
                ("diamond", 1, 2, 3),
                ("name_tag", 1, 1, 30),
                ("golden_apple", 1, 1, 20),
                ("melon_seeds", 2, 4, 10),
                ("pumpkin_seeds", 2, 4, 10),
                ("beetroot_seeds", 2, 4, 10),
                ("iron_pickaxe", 1, 1, 5),
            ],
            (3, 7),
        ),
        Loot::PillagerOutpost => (
            &[
                ("crossbow", 1, 1, 2),
                ("wheat", 3, 5, 7),
                ("potato", 2, 5, 5),
                ("carrot", 3, 5, 5),
                ("dark_oak_log", 2, 3, 10),
                ("experience_bottle", 1, 1, 7),
                ("string", 1, 6, 4),
                ("arrow", 2, 7, 4),
                ("tripwire_hook", 1, 3, 3),
                ("iron_ingot", 1, 3, 3),
                ("goat_horn", 1, 1, 1),
            ],
            (2, 5),
        ),
        Loot::AncientCity => (
            &[
                ("enchanted_golden_apple", 1, 2, 1),
                ("music_disc_otherside", 1, 1, 1),
                ("compass", 1, 1, 2),
                ("sculk_catalyst", 1, 2, 2),
                ("name_tag", 1, 1, 2),
                ("diamond_hoe", 1, 1, 2),
                ("lead", 1, 1, 2),
                ("diamond_horse_armor", 1, 1, 2),
                ("saddle", 1, 1, 2),
                ("music_disc_13", 1, 1, 2),
                ("music_disc_cat", 1, 1, 2),
                ("diamond_leggings", 1, 1, 2),
                ("echo_shard", 1, 3, 4),
                ("disc_fragment_5", 1, 3, 4),
                ("experience_bottle", 1, 3, 3),
                ("golden_apple", 1, 2, 3),
                ("iron_leggings", 1, 1, 3),
                ("sculk_sensor", 1, 3, 3),
                ("candle", 1, 4, 3),
                ("amethyst_shard", 1, 15, 3),
                ("soul_torch", 1, 15, 3),
                ("sculk", 4, 10, 3),
                ("coal", 6, 15, 7),
                ("bone", 1, 15, 5),
            ],
            (5, 10),
        ),
        Loot::TrialCorridor => (
            &[
                ("iron_axe", 1, 1, 1),
                ("honeycomb", 1, 8, 1),
                ("stone_axe", 1, 1, 2),
                ("stone_pickaxe", 1, 1, 2),
                ("ender_pearl", 1, 2, 2),
                ("bamboo_hanging_sign", 1, 4, 2),
                ("bamboo_planks", 3, 6, 2),
                ("scaffolding", 2, 10, 2),
                ("torch", 3, 6, 2),
                ("tuff", 8, 20, 3),
                ("wind_charge", 1, 3, 2),
                ("emerald", 1, 3, 1),
            ],
            (1, 3),
        ),
        Loot::ShipwreckSupply => (
            &[
                ("paper", 1, 12, 8),
                ("potato", 2, 6, 7),
                ("poisonous_potato", 2, 6, 7),
                ("carrot", 4, 8, 7),
                ("wheat", 8, 21, 7),
                ("coal", 2, 8, 6),
                ("rotten_flesh", 5, 24, 5),
                ("pumpkin", 1, 3, 2),
                ("bamboo", 1, 3, 2),
                ("gunpowder", 1, 5, 3),
                ("tnt", 1, 2, 1),
                ("moss_block", 1, 4, 2),
            ],
            (3, 10),
        ),
        Loot::ShipwreckTreasure => (
            &[
                ("iron_ingot", 1, 5, 90),
                ("gold_ingot", 1, 5, 10),
                ("emerald", 1, 5, 40),
                ("diamond", 1, 1, 5),
                ("experience_bottle", 1, 1, 5),
                ("iron_nugget", 1, 10, 50),
                ("gold_nugget", 1, 10, 10),
                ("lapis_lazuli", 1, 10, 20),
            ],
            (3, 6),
        ),
        Loot::ShipwreckMap => (
            &[
                ("paper", 1, 10, 20),
                ("feather", 1, 5, 10),
                ("book", 1, 5, 5),
                ("clock", 1, 1, 1),
                ("compass", 1, 1, 1),
            ],
            (3, 6),
        ),
        Loot::OceanRuin => (
            &[
                ("coal", 1, 4, 10),
                ("stone_axe", 1, 1, 2),
                ("rotten_flesh", 1, 1, 5),
                ("emerald", 1, 1, 1),
                ("wheat", 2, 3, 10),
                ("gold_nugget", 1, 3, 5),
                ("golden_apple", 1, 1, 1),
                ("fishing_rod", 1, 1, 2),
            ],
            (2, 8),
        ),
        Loot::Igloo => (
            &[
                ("apple", 1, 3, 15),
                ("coal", 1, 4, 15),
                ("gold_nugget", 1, 3, 10),
                ("stone_axe", 1, 1, 2),
                ("rotten_flesh", 1, 1, 10),
                ("emerald", 1, 1, 1),
                ("wheat", 2, 3, 10),
                ("golden_apple", 1, 1, 1),
            ],
            (2, 8),
        ),
        Loot::RuinedPortal => (
            &[
                ("obsidian", 1, 2, 40),
                ("flint", 1, 4, 40),
                ("iron_nugget", 9, 18, 40),
                ("flint_and_steel", 1, 1, 40),
                ("fire_charge", 1, 1, 40),
                ("golden_apple", 1, 1, 15),
                ("gold_nugget", 4, 24, 15),
                ("golden_sword", 1, 1, 15),
                ("golden_axe", 1, 1, 15),
                ("golden_pickaxe", 1, 1, 15),
                ("golden_helmet", 1, 1, 15),
                ("golden_boots", 1, 1, 15),
                ("glistering_melon_slice", 4, 12, 5),
                ("golden_carrot", 4, 12, 5),
                ("gold_ingot", 2, 8, 5),
                ("clock", 1, 1, 5),
                ("bell", 1, 1, 1),
                ("enchanted_golden_apple", 1, 1, 1),
                ("gold_block", 1, 2, 1),
            ],
            (4, 8),
        ),
        Loot::NetherFortress => (
            &[
                ("diamond", 1, 3, 5),
                ("iron_ingot", 1, 5, 5),
                ("gold_ingot", 1, 3, 15),
                ("golden_sword", 1, 1, 5),
                ("golden_chestplate", 1, 1, 5),
                ("flint_and_steel", 1, 1, 5),
                ("nether_wart", 3, 7, 5),
                ("saddle", 1, 1, 10),
                ("golden_horse_armor", 1, 1, 8),
                ("iron_horse_armor", 1, 1, 5),
                ("diamond_horse_armor", 1, 1, 3),
                ("obsidian", 2, 4, 2),
            ],
            (2, 4),
        ),
        Loot::BuriedTreasure => (
            &[
                ("iron_ingot", 1, 4, 20),
                ("gold_ingot", 1, 4, 10),
                ("tnt", 1, 2, 5),
                ("emerald", 4, 8, 5),
                ("diamond", 1, 2, 5),
                ("prismarine_crystals", 1, 5, 5),
                ("cooked_cod", 2, 4, 10),
                ("cooked_salmon", 2, 4, 10),
                ("leather_chestplate", 1, 1, 1),
                ("iron_sword", 1, 1, 1),
            ],
            (5, 10),
        ),
        Loot::Dungeon => (
            &[
                ("saddle", 1, 1, 20),
                ("golden_apple", 1, 1, 15),
                ("enchanted_golden_apple", 1, 1, 2),
                ("music_disc_otherside", 1, 1, 2),
                ("music_disc_13", 1, 1, 15),
                ("music_disc_cat", 1, 1, 15),
                ("name_tag", 1, 1, 20),
                ("golden_horse_armor", 1, 1, 10),
                ("iron_horse_armor", 1, 1, 15),
                ("diamond_horse_armor", 1, 1, 5),
                ("book", 1, 1, 10),
                ("iron_ingot", 1, 4, 10),
                ("gold_ingot", 1, 4, 5),
                ("bread", 1, 1, 20),
                ("wheat", 1, 4, 20),
                ("bucket", 1, 1, 10),
                ("redstone", 1, 4, 15),
                ("coal", 1, 4, 15),
                ("melon_seeds", 2, 4, 10),
                ("pumpkin_seeds", 2, 4, 10),
                ("beetroot_seeds", 2, 4, 10),
                ("bone", 1, 8, 10),
                ("gunpowder", 1, 8, 10),
                ("rotten_flesh", 1, 8, 10),
                ("string", 1, 8, 10),
            ],
            (3, 8),
        ),
        // Vestiges de bastion (tables du jeu, réduites à un seul tirage pondéré)
        Loot::BastionOther => (
            &[
                ("diamond_pickaxe", 1, 1, 6),
                ("diamond_shovel", 1, 1, 6),
                ("crossbow", 1, 1, 6),
                ("ancient_debris", 1, 1, 12),
                ("netherite_scrap", 1, 1, 4),
                ("arrow", 10, 22, 10),
                ("piglin_banner_pattern", 1, 1, 9),
                ("music_disc_pigstep", 1, 1, 5),
                ("golden_carrot", 6, 17, 12),
                ("golden_apple", 1, 1, 9),
                ("book", 1, 1, 10),
                ("iron_sword", 1, 1, 2),
                ("iron_block", 1, 1, 2),
                ("golden_boots", 1, 1, 1),
                ("golden_axe", 1, 1, 1),
                ("gold_block", 1, 1, 2),
                ("crying_obsidian", 1, 5, 2),
                ("gold_ingot", 2, 6, 2),
                ("iron_ingot", 1, 6, 2),
                ("golden_sword", 1, 1, 2),
                ("golden_chestplate", 1, 1, 2),
                ("golden_helmet", 1, 1, 2),
                ("golden_leggings", 1, 1, 2),
                ("string", 4, 6, 4),
                ("leather", 1, 3, 4),
                ("arrow", 5, 17, 4),
                ("iron_nugget", 2, 6, 4),
                ("gold_nugget", 2, 6, 4),
                ("cooked_porkchop", 2, 5, 4),
                ("magma_cream", 2, 6, 4),
                ("obsidian", 4, 6, 4),
                ("gilded_blackstone", 1, 5, 2),
            ],
            (2, 6),
        ),
        Loot::BastionBridge => (
            &[
                ("lodestone", 1, 1, 6),
                ("crossbow", 1, 1, 6),
                ("arrow", 10, 28, 6),
                ("gilded_blackstone", 8, 12, 6),
                ("crying_obsidian", 3, 8, 6),
                ("gold_block", 1, 1, 6),
                ("gold_ingot", 4, 9, 6),
                ("iron_ingot", 4, 9, 6),
                ("golden_sword", 1, 1, 6),
                ("golden_chestplate", 1, 1, 6),
                ("golden_helmet", 1, 1, 6),
                ("golden_leggings", 1, 1, 6),
                ("golden_boots", 1, 1, 6),
                ("golden_axe", 1, 1, 6),
                ("string", 1, 6, 6),
                ("leather", 1, 3, 6),
                ("arrow", 5, 17, 6),
                ("iron_nugget", 2, 6, 6),
                ("gold_nugget", 2, 6, 6),
            ],
            (3, 7),
        ),
        Loot::BastionHoglinStable => (
            &[
                ("diamond_shovel", 1, 1, 15),
                ("diamond_pickaxe", 1, 1, 12),
                ("netherite_scrap", 1, 1, 8),
                ("ancient_debris", 1, 1, 12),
                ("ancient_debris", 2, 2, 5),
                ("saddle", 1, 1, 12),
                ("gold_block", 2, 4, 16),
                ("golden_carrot", 8, 17, 10),
                ("golden_apple", 1, 1, 10),
                ("golden_axe", 1, 1, 6),
                ("crying_obsidian", 1, 5, 6),
                ("glowstone", 3, 6, 6),
                ("gilded_blackstone", 2, 5, 6),
                ("soul_sand", 2, 7, 6),
                ("crimson_nylium", 2, 7, 6),
                ("gold_nugget", 2, 8, 6),
                ("leather", 1, 3, 6),
                ("arrow", 5, 17, 6),
                ("string", 3, 8, 6),
                ("porkchop", 2, 5, 6),
                ("cooked_porkchop", 2, 5, 6),
                ("crimson_fungus", 2, 7, 6),
                ("crimson_roots", 2, 7, 6),
            ],
            (3, 7),
        ),
        Loot::BastionTreasure => (
            &[
                ("netherite_ingot", 1, 1, 15),
                ("ancient_debris", 1, 1, 10),
                ("netherite_scrap", 1, 1, 8),
                ("ancient_debris", 2, 2, 4),
                ("diamond_sword", 1, 1, 6),
                ("diamond_chestplate", 1, 1, 6),
                ("diamond_helmet", 1, 1, 6),
                ("diamond_leggings", 1, 1, 6),
                ("diamond_boots", 1, 1, 6),
                ("diamond", 2, 6, 5),
                ("enchanted_golden_apple", 1, 1, 2),
                ("arrow", 12, 25, 12),
                ("gold_block", 2, 5, 12),
                ("iron_block", 2, 5, 12),
                ("gold_ingot", 3, 9, 12),
                ("iron_ingot", 3, 9, 12),
                ("crying_obsidian", 3, 5, 12),
                ("quartz", 8, 23, 12),
                ("gilded_blackstone", 5, 15, 12),
                ("magma_cream", 3, 8, 12),
            ],
            (4, 8),
        ),
        Loot::WoodlandMansion => (
            &[
                ("lead", 1, 1, 20),
                ("golden_apple", 1, 1, 15),
                ("music_disc_13", 1, 1, 15),
                ("music_disc_cat", 1, 1, 15),
                ("name_tag", 1, 1, 20),
                ("chainmail_chestplate", 1, 1, 10),
                ("diamond_hoe", 1, 1, 15),
                ("diamond_chestplate", 1, 1, 5),
                ("book", 1, 1, 10),
                ("iron_ingot", 1, 4, 10),
                ("bread", 1, 1, 20),
                ("wheat", 1, 4, 20),
                ("bucket", 1, 1, 10),
                ("redstone", 1, 4, 15),
                ("coal", 1, 4, 15),
                ("melon_seeds", 2, 4, 10),
                ("pumpkin_seeds", 2, 4, 10),
                ("beetroot_seeds", 2, 4, 10),
                ("bone", 1, 8, 10),
                ("gunpowder", 1, 8, 10),
                ("rotten_flesh", 1, 8, 10),
                ("string", 1, 8, 10),
            ],
            (2, 7),
        ),
        Loot::StrongholdCorridor => (
            &[
                ("ender_pearl", 1, 1, 10),
                ("diamond", 1, 3, 3),
                ("iron_ingot", 1, 5, 10),
                ("gold_ingot", 1, 3, 5),
                ("redstone", 4, 9, 5),
                ("bread", 1, 3, 15),
                ("apple", 1, 3, 15),
                ("iron_pickaxe", 1, 1, 5),
                ("iron_sword", 1, 1, 5),
                ("iron_chestplate", 1, 1, 5),
                ("iron_helmet", 1, 1, 5),
                ("iron_leggings", 1, 1, 5),
                ("iron_boots", 1, 1, 5),
                ("golden_apple", 1, 1, 1),
                ("saddle", 1, 1, 1),
                ("iron_horse_armor", 1, 1, 1),
                ("golden_horse_armor", 1, 1, 1),
                ("diamond_horse_armor", 1, 1, 1),
                ("book", 1, 1, 1),
            ],
            (2, 3),
        ),
        Loot::StrongholdCrossing => (
            &[
                ("iron_ingot", 1, 5, 10),
                ("gold_ingot", 1, 3, 5),
                ("redstone", 4, 9, 5),
                ("coal", 3, 8, 10),
                ("bread", 1, 3, 15),
                ("apple", 1, 3, 15),
                ("iron_pickaxe", 1, 1, 1),
                ("book", 1, 1, 1),
            ],
            (1, 4),
        ),
        Loot::StrongholdLibrary => (
            &[
                ("book", 1, 3, 20),
                ("paper", 2, 7, 20),
                ("empty_map", 1, 1, 1),
                ("compass", 1, 1, 1),
                ("bookshelf", 1, 1, 2),
            ],
            (2, 10),
        ),
        Loot::EndCity => (
            &[
                ("diamond", 2, 7, 5),
                ("iron_ingot", 4, 8, 10),
                ("gold_ingot", 2, 7, 15),
                ("emerald", 2, 6, 2),
                ("beetroot_seeds", 1, 10, 5),
                ("saddle", 1, 1, 3),
                ("iron_horse_armor", 1, 1, 1),
                ("golden_horse_armor", 1, 1, 1),
                ("diamond_horse_armor", 1, 1, 1),
                ("diamond_sword", 1, 1, 3),
                ("diamond_boots", 1, 1, 3),
                ("diamond_chestplate", 1, 1, 3),
                ("diamond_leggings", 1, 1, 3),
                ("diamond_helmet", 1, 1, 3),
                ("diamond_pickaxe", 1, 1, 3),
                ("diamond_shovel", 1, 1, 3),
                ("iron_sword", 1, 1, 3),
                ("iron_boots", 1, 1, 3),
                ("iron_chestplate", 1, 1, 3),
                ("iron_leggings", 1, 1, 3),
                ("iron_helmet", 1, 1, 3),
                ("iron_pickaxe", 1, 1, 3),
                ("iron_shovel", 1, 1, 3),
            ],
            (2, 6),
        ),
        Loot::TrialSupply => (
            &[
                ("arrow", 4, 14, 2),
                ("baked_potato", 2, 4, 2),
                ("glow_berries", 2, 10, 2),
                ("acacia_planks", 3, 6, 1),
                ("moss_block", 2, 5, 1),
                ("bone_meal", 2, 5, 1),
                ("tuff", 5, 10, 1),
                ("torch", 3, 6, 1),
                ("potion", 1, 1, 1),
                ("milk_bucket", 1, 1, 1),
                ("bread", 2, 4, 2),
                ("wind_charge", 1, 2, 1),
            ],
            (3, 5),
        ),
    }
}

/// Contenu tiré pour un coffre de structure : (emplacement 0 à 26, nom, nombre). Le même
/// pour une graine et une position données.
pub fn loot(kind: Loot, seed: u64, pos: (i32, i32, i32)) -> Vec<(usize, &'static str, u8)> {
    let (items, (lo, hi)) = table(kind);
    if items.is_empty() {
        return Vec::new();
    }
    let mut rng = Rng::new(mix(
        seed ^ (pos.1 as u64).wrapping_mul(0x9e37),
        pos.0 as i64,
        pos.2 as i64,
        4242,
    ));
    let total: u32 = items.iter().map(|i| i.3).sum();
    let rolls = lo + rng.below(hi - lo + 1);
    let mut used = [false; 27];
    let mut out = Vec::new();
    for _ in 0..rolls {
        let mut pick = rng.below(total);
        let item = items.iter().find(|i| {
            if pick < i.3 {
                true
            } else {
                pick -= i.3;
                false
            }
        });
        let Some((name, min, max, _)) = item else {
            continue;
        };
        let count = min + rng.below((max - min + 1) as u32) as u8;
        let mut slot = rng.below(27) as usize;
        while used[slot] {
            slot = (slot + 1) % 27;
        }
        used[slot] = true;
        out.push((slot, *name, count));
    }
    // Le trésor enfoui garde toujours le cœur de la mer
    if kind == Loot::BuriedTreasure {
        let slot = (0..27)
            .find(|s| !used[(s + 13) % 27])
            .map(|s| (s + 13) % 27)
            .unwrap_or(13);
        out.retain(|i| i.0 != slot);
        out.push((slot, "heart_of_the_sea", 1));
    }
    out
}
