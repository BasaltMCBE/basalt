//! Échanges : villageois, marchand ambulant et ses lamas, troc des piglins.

use super::*;

/// Premier numéro des offres d'échange : au-dessus de tous les numéros de recettes
pub(super) const TRADE_NET_BASE: i32 = 1_000_000;

/// Un échange vérifié : le villageois, l'offre, le nombre d'échanges d'affilée, et les
/// quantités totales (objet, nombre) demandées et données.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::server) struct TradeDeal {
    pub mob: i64,
    pub index: usize,
    pub times: i32,
    /// Expérience que le villageois y gagne
    pub xp: i32,
    pub a: (i16, u8),
    pub b: Option<(i16, u8)>,
    pub sell: (i16, u8),
}

/// Expérience demandée pour chaque niveau (novice, apprenti, compagnon, expert, maître)
pub(super) const TIER_XP: [i32; 5] = [0, 10, 70, 150, 250];

/// Prix d'un villageois pour un héros du village de ce niveau (1 à 5) : 30 % de moins, et
/// 6,25 % de plus par niveau au-delà du premier, jamais moins d'un objet.
pub(in crate::server) fn hero_price(price: u8, level: i32) -> u8 {
    let off = ((0.3 + 0.0625 * (level - 1).max(0) as f32) * price as f32).floor() as u8;
    price.saturating_sub(off).max(1)
}

/// Niveau d'un villageois d'après son expérience : 0 novice … 4 maître.
pub(super) fn trade_tier(xp: i32) -> i32 {
    TIER_XP.iter().rposition(|need| xp >= *need).unwrap_or(0) as i32
}

/// Nombre de réassorts survenus avant ce moment : deux par jour, aux heures de travail
/// (2000 et 8000). Un villageois dont le compte a augmenté retrouve toutes ses offres.
pub(super) fn restocks_before(time: i64) -> i64 {
    let (day, hour) = (time.div_euclid(24_000), time.rem_euclid(24_000));
    day * 2 + (hour >= 2_000) as i64 + (hour >= 8_000) as i64
}

/// Une offre telle que le jeu la définit : (objet, quantité) demandés, second lot éventuel,
/// (objet, quantité) donnés, nombre d'échanges avant épuisement, niveau qui la débloque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Offer {
    pub(super) buy_a: (&'static str, u8),
    pub(super) buy_b: Option<(&'static str, u8)>,
    pub(super) sell: (&'static str, u8),
    pub(super) max_uses: i32,
    pub(super) tier: i32,
}

impl Offer {
    /// Expérience gagnée par le villageois (celle du jeu) : plus au fil des niveaux, et le
    /// double quand c'est lui qui achète.
    pub(super) fn xp(&self) -> i32 {
        let buying = self.sell.0 == "emerald";
        match (self.tier, buying) {
            (0, true) => 2,
            (0, false) => 1,
            (1, true) => 10,
            (1, false) => 5,
            (2, true) => 20,
            (2, false) => 10,
            (_, true) => 30,
            (_, false) => 15,
        }
    }
}

/// Métier d'un marchand pour ses offres et le titre de son écran.
pub(super) fn trade_job(m: &Mob) -> i32 {
    if m.species == Species::WanderingTrader {
        TRADER_JOB
    } else {
        m.variant
    }
}

/// « Métier » du marchand ambulant dans les tables d'offres.
pub(super) const TRADER_JOB: i32 = 100;
/// Durée de sa visite : quarante minutes, comme dans le jeu.
pub(super) const TRADER_STAY: u64 = 48_000;

/// Le marchand ambulant et ses deux lamas viennent seulement si les animaux apparaissent
/// (réglage `spawn-animals`, ou règle doMobSpawning qui le règle aussi) et si les échanges sont
/// permis. Bedrock n'a pas de règle doTraderSpawning (elle n'existe que sur Java) : sans ce
/// lien, couper les animaux laissait venir marchands et lamas.
pub(super) fn trader_comes(cfg: &crate::utils::config::Config) -> bool {
    cfg.spawn_animals && cfg.vanilla.trading
}

/// Métier que donne un poste de travail (d'après le nom du bloc).
pub(super) fn station_job(block: &str) -> Option<i32> {
    Some(match block.trim_start_matches("minecraft:") {
        "composter" => 1,
        "barrel" => 2,
        "loom" => 3,
        "fletching_table" => 4,
        "lectern" => 5,
        "cartography_table" => 6,
        "brewing_stand" => 7,
        "blast_furnace" | "lit_blast_furnace" => 8,
        "grindstone" => 9,
        "smithing_table" => 10,
        "smoker" | "lit_smoker" => 11,
        "cauldron" => 12,
        "stonecutter_block" | "stonecutter" => 13,
        _ => return None,
    })
}

/// Titre de l'écran d'échange selon le métier (clé de traduction du jeu). None : sans
/// métier, ou simplet — il n'échange rien.
pub(super) fn villager_title(job: i32) -> Option<&'static str> {
    Some(match job {
        1 => "entity.villager.farmer",
        2 => "entity.villager.fisherman",
        3 => "entity.villager.shepherd",
        4 => "entity.villager.fletcher",
        5 => "entity.villager.librarian",
        6 => "entity.villager.cartographer",
        7 => "entity.villager.cleric",
        8 => "entity.villager.armor",
        9 => "entity.villager.weapon",
        10 => "entity.villager.tool",
        11 => "entity.villager.butcher",
        12 => "entity.villager.leather",
        13 => "entity.villager.mason",
        TRADER_JOB => "entity.wandering_trader.name",
        _ => return None,
    })
}

/// Offres d'un métier, niveau par niveau : deux par niveau, comme dans le jeu — en général
/// il achète une matière première contre une émeraude et vend un produit contre des
/// émeraudes. Quand le jeu tire au sort entre plusieurs offres, `seed` choisit. Les objets
/// enchantés du jeu (livres, outils en diamant enchantés) sont vendus ici sans enchantement.
pub(super) fn job_offers(job: i32, seed: u64) -> Vec<Offer> {
    let mut list = vanilla_job_offers(job, seed);
    plugin_trades::apply(job, &mut list);
    list
}

/// Les échanges ajoutés ou retirés par les plugins, par métier (`server.trades`). Commun à
/// tout le processus, comme les recettes de plugin.
pub(crate) mod plugin_trades {
    use super::Offer;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, RwLock};

    #[derive(Default)]
    struct Job {
        /// Les offres du jeu sont retirées
        cleared: bool,
        /// Offres du jeu retirées, par objet vendu
        removed: HashSet<&'static str>,
        added: Vec<Offer>,
    }

    static JOBS: RwLock<Option<HashMap<i32, Job>>> = RwLock::new(None);
    const MAX_OFFERS: usize = 1024;

    /// Métier d'après son nom (« librarian », « wandering_trader »…).
    pub fn job_of(name: &str) -> Option<i32> {
        Some(
            match name
                .trim_start_matches("minecraft:")
                .to_ascii_lowercase()
                .as_str()
            {
                "farmer" => 1,
                "fisherman" => 2,
                "shepherd" => 3,
                "fletcher" => 4,
                "librarian" => 5,
                "cartographer" => 6,
                "cleric" => 7,
                "armorer" | "armor" => 8,
                "weaponsmith" | "weapon" => 9,
                "toolsmith" | "tool" => 10,
                "butcher" => 11,
                "leatherworker" | "leather" => 12,
                "mason" | "stone_mason" => 13,
                "wandering_trader" | "trader" => super::TRADER_JOB,
                _ => return None,
            },
        )
    }

    /// Nom court d'objet gardé une fois pour toutes (les offres citent des noms statiques).
    fn intern(name: &str) -> Option<&'static str> {
        static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
        let name = name.trim().to_ascii_lowercase();
        let name = name.strip_prefix("minecraft:").unwrap_or(&name).to_string();
        if name.is_empty() {
            return None;
        }
        let mut guard = NAMES.lock().ok()?;
        let names = guard.get_or_insert_with(HashMap::new);
        if let Some(n) = names.get(&name) {
            return Some(n);
        }
        if names.len() >= 4096 {
            return None;
        }
        let leaked: &'static str = Box::leak(name.clone().into_boxed_str());
        names.insert(name, leaked);
        Some(leaked)
    }

    fn change(job: i32, f: impl FnOnce(&mut Job)) {
        if let Ok(mut guard) = JOBS.write() {
            f(guard
                .get_or_insert_with(HashMap::new)
                .entry(job)
                .or_default());
        }
    }

    /// Ajoute une offre : (objet, quantité) demandés, second objet demandé, (objet, quantité)
    /// vendus, nombre d'échanges, niveau (1 à 5).
    pub fn add(
        job: i32,
        buy_a: (&str, u8),
        buy_b: Option<(&str, u8)>,
        sell: (&str, u8),
        max_uses: i32,
        level: i32,
    ) -> Result<(), String> {
        let name = |n: &str| intern(n).ok_or_else(|| format!("objet refusé : {}", n));
        let offer = Offer {
            buy_a: (name(buy_a.0)?, buy_a.1.clamp(1, 64)),
            buy_b: match buy_b {
                Some((n, c)) => Some((name(n)?, c.clamp(1, 64))),
                None => None,
            },
            sell: (name(sell.0)?, sell.1.clamp(1, 64)),
            max_uses: max_uses.clamp(1, 10_000),
            tier: (level - 1).clamp(0, 4),
        };
        let mut result = Ok(());
        change(job, |j| {
            if j.added.len() >= MAX_OFFERS {
                result = Err(format!("au plus {} offres par métier", MAX_OFFERS));
            } else {
                j.added.push(offer);
            }
        });
        result
    }

    /// Retire les offres (du jeu et des plugins) qui vendent cet objet.
    pub fn remove(job: i32, sold: &str) {
        if let Some(n) = intern(sold) {
            change(job, |j| {
                j.added.retain(|o| o.sell.0 != n);
                j.removed.insert(n);
            });
        }
    }

    /// Retire toutes les offres du jeu et des plugins (`reset` : revient à celles du jeu).
    pub fn clear(job: i32, reset: bool) {
        change(job, |j| {
            *j = Job {
                cleared: !reset,
                ..Job::default()
            }
        });
    }

    /// Plugins rechargés : les offres du jeu reviennent.
    pub fn clear_all() {
        if let Ok(mut guard) = JOBS.write() {
            *guard = None;
        }
    }

    pub(in crate::server::mobs) fn apply(job: i32, list: &mut Vec<Offer>) {
        let Ok(guard) = JOBS.read() else { return };
        let Some(j) = guard.as_ref().and_then(|m| m.get(&job)) else {
            return;
        };
        if j.cleared {
            list.clear();
        }
        list.retain(|o| !j.removed.contains(o.sell.0));
        list.extend(j.added.iter().copied());
        list.sort_by_key(|o| o.tier);
    }
}

/// Les offres d'un métier dans le jeu normal.
pub(super) fn vanilla_job_offers(job: i32, seed: u64) -> Vec<Offer> {
    const E: &str = "emerald";
    type Pool = Vec<Offer>;
    let buys = |item: &'static str, count: u8| Offer {
        buy_a: (item, count),
        buy_b: None,
        sell: (E, 1),
        max_uses: 16,
        tier: 0,
    };
    let sells = |price: u8, item: &'static str, count: u8| Offer {
        buy_a: (E, price),
        buy_b: None,
        sell: (item, count),
        max_uses: 12,
        tier: 0,
    };
    let with = |price: u8, extra: (&'static str, u8), item: &'static str, count: u8| Offer {
        buy_a: (E, price),
        buy_b: Some(extra),
        sell: (item, count),
        max_uses: 12,
        tier: 0,
    };
    // Marchand ambulant : six offres d'un seul niveau, tirées dans ses réserves — plantes,
    // pousses et curiosités contre des émeraudes, peu de stock
    if job == TRADER_JOB {
        let few = |price: u8, item: &'static str, count: u8, max: i32| Offer {
            buy_a: (E, price),
            buy_b: None,
            sell: (item, count),
            max_uses: max,
            tier: 0,
        };
        let common = [
            few(1, "fern", 1, 12),
            few(1, "sugar_cane", 1, 8),
            few(1, "pumpkin", 1, 4),
            few(3, "kelp", 1, 12),
            few(3, "cactus", 1, 8),
            few(1, "dandelion", 1, 12),
            few(1, "poppy", 1, 12),
            few(1, "blue_orchid", 1, 8),
            few(1, "allium", 1, 12),
            few(1, "azure_bluet", 1, 12),
            few(1, "oxeye_daisy", 1, 12),
            few(1, "cornflower", 1, 12),
            few(1, "lily_of_the_valley", 1, 7),
            few(1, "wheat_seeds", 1, 12),
            few(1, "beetroot_seeds", 1, 12),
            few(1, "pumpkin_seeds", 1, 12),
            few(1, "melon_seeds", 1, 12),
            few(5, "oak_sapling", 1, 8),
            few(5, "spruce_sapling", 1, 8),
            few(5, "birch_sapling", 1, 8),
            few(5, "jungle_sapling", 1, 8),
            few(5, "acacia_sapling", 1, 8),
            few(5, "dark_oak_sapling", 1, 8),
            few(5, "cherry_sapling", 1, 8),
            few(5, "mangrove_propagule", 1, 8),
            few(1, "vine", 3, 4),
            few(1, "brown_mushroom", 3, 4),
            few(1, "red_mushroom", 3, 4),
            few(1, "waterlily", 5, 2),
            few(1, "small_dripleaf_block", 2, 5),
            few(1, "sand", 8, 8),
            few(1, "red_sand", 4, 6),
            few(1, "pointed_dripstone", 2, 5),
            few(1, "dirt_with_roots", 2, 5),
            few(1, "moss_block", 2, 5),
            few(4, "sea_pickle", 1, 5),
            few(5, "glowstone", 1, 5),
            few(5, "nautilus_shell", 1, 5),
        ];
        let rare = [
            few(3, "packed_ice", 1, 6),
            few(6, "blue_ice", 1, 6),
            few(1, "gunpowder", 4, 2),
            few(3, "podzol", 3, 6),
            few(5, "tropical_fish_bucket", 1, 4),
            few(5, "pufferfish_bucket", 1, 4),
            few(4, "slime_ball", 1, 5),
        ];
        let mut out: Vec<Offer> = Vec::new();
        let mut state = seed | 1;
        while out.len() < 5 {
            state = state
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            let pick = common[((state >> 33) % common.len() as u64) as usize];
            if !out.contains(&pick) {
                out.push(pick);
            }
        }
        state = state
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        out.push(rare[((state >> 33) % rare.len() as u64) as usize]);
        return out;
    }
    // Par niveau : deux réserves, une offre tirée dans chacune (une réserve vide : rien)
    let tiers: Vec<(Pool, Pool)> = match job {
        1 => vec![
            (
                vec![
                    buys("wheat", 20),
                    buys("potato", 26),
                    buys("carrot", 22),
                    buys("beetroot", 15),
                ],
                vec![sells(1, "bread", 6)],
            ),
            (
                vec![buys("pumpkin", 6)],
                vec![sells(1, "pumpkin_pie", 4), sells(1, "apple", 4)],
            ),
            (vec![buys("melon_block", 4)], vec![sells(3, "cookie", 18)]),
            (vec![sells(1, "cake", 1)], vec![buys("egg", 16)]),
            (
                vec![sells(3, "golden_carrot", 3)],
                vec![sells(4, "glistering_melon_slice", 3)],
            ),
        ],
        2 => vec![
            (
                vec![buys("string", 20), buys("coal", 10)],
                vec![
                    with(1, ("cod", 6), "cooked_cod", 6),
                    sells(3, "cod_bucket", 1),
                ],
            ),
            (
                vec![buys("cod", 15)],
                vec![
                    with(1, ("salmon", 6), "cooked_salmon", 6),
                    sells(2, "campfire", 1),
                ],
            ),
            (vec![buys("salmon", 13)], vec![sells(3, "fishing_rod", 1)]),
            (vec![buys("tropical_fish", 6)], vec![]),
            (vec![buys("pufferfish", 4)], vec![buys("oak_boat", 1)]),
        ],
        3 => vec![
            (
                vec![
                    buys("white_wool", 18),
                    buys("brown_wool", 18),
                    buys("black_wool", 18),
                    buys("gray_wool", 18),
                ],
                vec![sells(2, "shears", 1)],
            ),
            (
                vec![
                    buys("white_dye", 12),
                    buys("gray_dye", 12),
                    buys("black_dye", 12),
                    buys("light_blue_dye", 12),
                    buys("lime_dye", 12),
                ],
                vec![sells(1, "white_wool", 1), sells(1, "white_carpet", 4)],
            ),
            (
                vec![
                    buys("yellow_dye", 12),
                    buys("light_gray_dye", 12),
                    buys("orange_dye", 12),
                    buys("red_dye", 12),
                    buys("pink_dye", 12),
                ],
                vec![sells(1, "red_carpet", 4), sells(1, "blue_wool", 1)],
            ),
            (
                vec![
                    buys("brown_dye", 12),
                    buys("purple_dye", 12),
                    buys("blue_dye", 12),
                    buys("green_dye", 12),
                    buys("magenta_dye", 12),
                    buys("cyan_dye", 12),
                ],
                vec![],
            ),
            (vec![sells(2, "painting", 3)], vec![]),
        ],
        4 => vec![
            (
                vec![buys("stick", 32)],
                vec![sells(1, "arrow", 16), with(1, ("gravel", 10), "flint", 10)],
            ),
            (vec![buys("flint", 26)], vec![sells(2, "bow", 1)]),
            (vec![buys("string", 14)], vec![sells(3, "crossbow", 1)]),
            (vec![buys("feather", 24)], vec![sells(7, "bow", 1)]),
            (
                vec![buys("tripwire_hook", 8)],
                vec![sells(8, "crossbow", 1)],
            ),
        ],
        5 => vec![
            (vec![buys("paper", 24)], vec![sells(9, "bookshelf", 1)]),
            (vec![buys("book", 4)], vec![sells(1, "lantern", 1)]),
            (vec![buys("ink_sac", 5)], vec![sells(1, "glass", 4)]),
            (
                vec![buys("writable_book", 2)],
                vec![sells(5, "clock", 1), sells(4, "compass", 1)],
            ),
            (vec![sells(20, "name_tag", 1)], vec![]),
        ],
        6 => vec![
            (vec![buys("paper", 24)], vec![sells(7, "empty_map", 1)]),
            (vec![buys("glass_pane", 11)], vec![]),
            (vec![buys("compass", 1)], vec![]),
            (vec![sells(7, "frame", 1)], vec![]),
            (vec![sells(8, "globe_banner_pattern", 1)], vec![]),
        ],
        7 => vec![
            (
                vec![buys("rotten_flesh", 32)],
                vec![sells(1, "redstone", 2)],
            ),
            (
                vec![buys("gold_ingot", 3)],
                vec![sells(1, "lapis_lazuli", 1)],
            ),
            (vec![buys("rabbit_foot", 2)], vec![sells(4, "glowstone", 1)]),
            (
                vec![buys("turtle_scute", 4), buys("glass_bottle", 9)],
                vec![sells(5, "ender_pearl", 1)],
            ),
            (
                vec![buys("nether_wart", 22)],
                vec![sells(3, "experience_bottle", 1)],
            ),
        ],
        8 => vec![
            (
                vec![buys("coal", 15)],
                vec![
                    sells(5, "iron_helmet", 1),
                    sells(9, "iron_chestplate", 1),
                    sells(7, "iron_leggings", 1),
                    sells(4, "iron_boots", 1),
                ],
            ),
            (
                vec![buys("iron_ingot", 4)],
                vec![
                    sells(36, "bell", 1),
                    sells(3, "chainmail_leggings", 1),
                    sells(1, "chainmail_boots", 1),
                ],
            ),
            (
                vec![buys("lava_bucket", 1), buys("diamond", 1)],
                vec![
                    sells(1, "chainmail_helmet", 1),
                    sells(4, "chainmail_chestplate", 1),
                    sells(5, "shield", 1),
                ],
            ),
            (
                vec![sells(19, "diamond_leggings", 1)],
                vec![sells(13, "diamond_boots", 1)],
            ),
            (
                vec![sells(13, "diamond_helmet", 1)],
                vec![sells(21, "diamond_chestplate", 1)],
            ),
        ],
        9 => vec![
            (vec![buys("coal", 15)], vec![sells(3, "iron_axe", 1)]),
            (vec![buys("iron_ingot", 4)], vec![sells(36, "bell", 1)]),
            (vec![buys("flint", 24)], vec![sells(2, "iron_sword", 1)]),
            (vec![buys("diamond", 1)], vec![sells(12, "diamond_axe", 1)]),
            (vec![sells(8, "diamond_sword", 1)], vec![]),
        ],
        10 => vec![
            (
                vec![buys("coal", 15)],
                vec![
                    sells(1, "stone_axe", 1),
                    sells(1, "stone_shovel", 1),
                    sells(1, "stone_pickaxe", 1),
                    sells(1, "stone_hoe", 1),
                ],
            ),
            (vec![buys("iron_ingot", 4)], vec![sells(36, "bell", 1)]),
            (
                vec![buys("flint", 30)],
                vec![
                    sells(1, "iron_axe", 1),
                    sells(2, "iron_shovel", 1),
                    sells(3, "iron_pickaxe", 1),
                    sells(4, "diamond_hoe", 1),
                ],
            ),
            (
                vec![buys("diamond", 1)],
                vec![sells(12, "diamond_axe", 1), sells(5, "diamond_shovel", 1)],
            ),
            (vec![sells(13, "diamond_pickaxe", 1)], vec![]),
        ],
        11 => vec![
            (
                vec![buys("chicken", 14), buys("porkchop", 7), buys("rabbit", 4)],
                vec![sells(1, "rabbit_stew", 1)],
            ),
            (
                vec![buys("coal", 15)],
                vec![
                    sells(1, "cooked_porkchop", 5),
                    sells(1, "cooked_chicken", 8),
                ],
            ),
            (vec![buys("mutton", 7)], vec![buys("beef", 10)]),
            (vec![buys("dried_kelp_block", 10)], vec![]),
            (vec![buys("sweet_berries", 10)], vec![]),
        ],
        12 => vec![
            (
                vec![buys("leather", 6)],
                vec![
                    sells(7, "leather_chestplate", 1),
                    sells(3, "leather_leggings", 1),
                ],
            ),
            (
                vec![buys("flint", 26)],
                vec![sells(5, "leather_helmet", 1), sells(4, "leather_boots", 1)],
            ),
            (
                vec![buys("rabbit_hide", 9)],
                vec![sells(7, "leather_chestplate", 1)],
            ),
            (
                vec![buys("turtle_scute", 4)],
                vec![sells(6, "leather_horse_armor", 1)],
            ),
            (
                vec![sells(6, "saddle", 1)],
                vec![sells(5, "leather_helmet", 1)],
            ),
        ],
        13 => vec![
            (vec![buys("clay_ball", 10)], vec![sells(1, "brick", 10)]),
            (
                vec![buys("stone", 20)],
                vec![sells(1, "chiseled_stone_bricks", 4)],
            ),
            (
                vec![
                    buys("granite", 16),
                    buys("andesite", 16),
                    buys("diorite", 16),
                ],
                vec![
                    sells(1, "polished_andesite", 4),
                    sells(1, "polished_granite", 4),
                    sells(1, "polished_diorite", 4),
                ],
            ),
            (vec![buys("quartz", 12)], vec![sells(1, "hardened_clay", 1)]),
            (
                vec![sells(1, "quartz_block", 1)],
                vec![sells(1, "quartz_pillar", 1)],
            ),
        ],
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for (tier, (first, second)) in tiers.into_iter().enumerate() {
        let mixed =
            (seed ^ (tier as u64).wrapping_mul(0x9E37_79B9)).wrapping_mul(0x2545_F491_4F6C_DD1D);
        let mixed = mixed ^ (mixed >> 29);
        for (pool, pick) in [(first, mixed), (second, mixed >> 20)] {
            if !pool.is_empty() {
                out.push(Offer {
                    tier: tier as i32,
                    ..pool[(pick % pool.len() as u64) as usize]
                });
            }
        }
    }
    out
}

impl Server {
    /// Le marchand ambulant : de temps en temps il arrive près d'un joueur avec deux lamas,
    /// reste quarante minutes, puis repart. Un seul à la fois par monde (la visite est rangée
    /// avec le monde : voir `Realm`). Il ne vient que si les animaux apparaissent (voir
    /// [`trader_comes`]) et jamais dans le Nether ni l'End ; sinon celui qui est là repart.
    pub(in crate::server) fn trader_tick(&mut self) {
        let tick = self.tick;
        if !tick.is_multiple_of(200) {
            return;
        }
        let allowed = trader_comes(&self.cfg);
        // Départ : lui et ses lamas disparaissent (pas pendant un échange)
        if let Some((ids, until)) = self.trader_visit.clone() {
            let busy = self
                .clients
                .values()
                .any(|c| c.inv.trade_mob == Some(ids[0]));
            if !self.mobs.contains_key(&ids[0]) || ((tick >= until || !allowed) && !busy) {
                for id in ids {
                    if self.mobs.contains_key(&id) {
                        self.remove_mob(id);
                    }
                }
                self.trader_visit = None;
            }
            self.stray_trader_llamas();
            return;
        }
        // Un marchand resté d'avant un redémarrage : sa visite reprend, puis il repartira
        if let Some(old) = self
            .mobs
            .values()
            .find(|m| m.species == Species::WanderingTrader && m.dead.is_none())
            .map(|m| (m.id, m.pos))
        {
            let mut ids = vec![old.0];
            ids.extend(
                self.mobs
                    .values()
                    .filter(|m| {
                        m.species == Species::TraderLlama
                            && (m.pos.0 - old.1 .0).powi(2) + (m.pos.2 - old.1 .2).powi(2) < 256.0
                    })
                    .map(|m| m.id),
            );
            for id in &ids {
                if let Some(m) = self.mobs.get_mut(id) {
                    m.transient = true;
                }
            }
            // (apparition coupée : il repart au passage suivant)
            let until = if allowed {
                tick + TRADER_STAY / 2
            } else {
                tick
            };
            self.trader_visit = Some((ids, until));
            self.stray_trader_llamas();
            return;
        }
        self.stray_trader_llamas();
        // (dans le monde normal seulement : jamais dans le Nether ni dans l'End)
        if !allowed || self.other_dimension() {
            return;
        }
        // Arrivée : une chance sur quatre toutes les vingt minutes
        if tick % 24_000 != 6_000 || self.mob_rng.below(4) != 0 || self.mobs.len() + 3 > MAX_MOBS {
            return;
        }
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && c.mode.takes_damage()
            })
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        if players.is_empty() {
            return;
        }
        let (px, py, pz) = players[self.mob_rng.below(players.len() as u32) as usize];
        // À une douzaine de blocs, sur le sol à ciel ouvert le plus proche de sa hauteur
        for _ in 0..8 {
            let angle = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
            let (x, z) = (
                (px + angle.cos() * 12.0).floor() as i32,
                (pz + angle.sin() * 12.0).floor() as i32,
            );
            if !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            let Some(y) = self.surface_y(x, z, py.floor() as i32) else {
                continue;
            };
            if !self.mob_free(x, y, z) || !self.mob_free(x, y + 1, z) {
                continue;
            }
            let at = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
            let trader = self.add_mob(Species::WanderingTrader, at);
            let llamas = [
                self.add_mob(Species::TraderLlama, (at.0 + 1.0, at.1, at.2)),
                self.add_mob(Species::TraderLlama, (at.0, at.1, at.2 + 1.0)),
            ];
            // (de passage : jamais rangés sur le disque, ils ne reviennent pas sans leur visite)
            for id in [trader, llamas[0], llamas[1]] {
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.transient = true;
                }
            }
            self.trader_visit = Some((vec![trader, llamas[0], llamas[1]], tick + TRADER_STAY));
            return;
        }
    }

    /// Les lamas du marchand n'existent qu'avec lui : un lama de marchand qui n'est pas dans la
    /// visite en cours disparaît. C'étaient ceux rangés sur le disque avec un chunk quitté
    /// pendant la visite, ou trop loin du marchand pour repartir avec lui : relus plus tard, ils
    /// restaient seuls, même apparition des animaux coupée. Restent ceux qu'un joueur a gardés
    /// (apprivoisé, attaché, nommé) et ceux d'un plugin.
    pub(super) fn stray_trader_llamas(&mut self) {
        let visit: &[i64] = self
            .trader_visit
            .as_ref()
            .map(|(ids, _)| ids.as_slice())
            .unwrap_or(&[]);
        let stray: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::TraderLlama
                    && m.dead.is_none()
                    && !visit.contains(&m.id)
                    && !m.tamed
                    && m.owner.is_none()
                    && m.leash.is_none()
                    && m.label.is_empty()
                    && m.custom.is_none()
            })
            .map(|m| m.id)
            .collect();
        for id in stray {
            self.remove_mob(id);
        }
    }

    /// Niveau (101), niveau le plus haut (102) et expérience (103) d'un villageois, tels que
    /// le jeu les lit dans ses données d'entité : c'est d'eux qu'il tire le titre de l'écran,
    /// la barre d'expérience et les offres encore verrouillées.
    pub(super) fn trade_meta(m: &Mob) -> [(u32, bedrock::Meta); 3] {
        [
            (101, bedrock::Meta::Int(trade_tier(m.trade_xp))),
            (102, bedrock::Meta::Int(4)),
            (103, bedrock::Meta::Int(m.trade_xp)),
        ]
    }

    /// Toutes les offres d'un villageois (le jeu verrouille lui-même celles des niveaux qu'il
    /// n'a pas encore), avec leur usure et l'expérience que chacune
    /// lui rapporte. Tirées une fois pour toutes d'après sa maison et son métier : les mêmes
    /// à chaque ouverture, et après un redémarrage.
    pub(super) fn villager_offers(
        &self,
        id: i64,
        addr: &SocketAddr,
    ) -> Vec<(bedrock::TradeOffer, i32)> {
        let mut offers = self.base_offers(id);
        // Héros du village : les villageois font un prix (30 %, plus 6,25 % par niveau en plus,
        // un objet au moins), pas le marchand ambulant
        let hero = self.effect_level(addr, super::effects::VILLAGE_HERO);
        if hero > 0
            && self
                .mobs
                .get(&id)
                .map(|m| m.species == Species::Villager)
                .unwrap_or(false)
        {
            for (o, _) in offers.iter_mut() {
                o.buy_a.1 = hero_price(o.buy_a.1, hero);
            }
        }
        offers
    }

    pub(super) fn base_offers(&self, id: i64) -> Vec<(bedrock::TradeOffer, i32)> {
        let Some(m) = self.mobs.get(&id) else {
            return Vec::new();
        };
        // (le marchand ambulant n'a pas de maison : ses offres tiennent à lui seul)
        if m.species == Species::WanderingTrader {
            return self.offers_from(
                m,
                job_offers(
                    TRADER_JOB,
                    (m.id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                ),
            );
        }
        let home = m.home.unwrap_or(m.pos);
        let seed = (home.0.floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (home.2.floor() as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ (home.1.floor() as i64 as u64).rotate_left(17)
            ^ m.variant as u64;
        self.offers_from(m, job_offers(m.variant, seed))
    }

    /// Les offres telles que le jeu les reçoit, avec l'usure de chacune chez ce marchand.
    pub(super) fn offers_from(
        &self,
        m: &Mob,
        offers: Vec<Offer>,
    ) -> Vec<(bedrock::TradeOffer, i32)> {
        offers
            .into_iter()
            // (un objet inconnu de cette version du jeu : l'offre est laissée de côté)
            .filter(|o| {
                self.item_id(o.buy_a.0).is_some()
                    && self.item_id(o.sell.0).is_some()
                    && o.buy_b.map(|b| self.item_id(b.0).is_some()).unwrap_or(true)
            })
            .enumerate()
            .map(|(i, o)| {
                let offer = bedrock::TradeOffer {
                    buy_a: (o.buy_a.0.to_string(), o.buy_a.1),
                    buy_b: o.buy_b.map(|b| (b.0.to_string(), b.1)),
                    sell: (o.sell.0.to_string(), o.sell.1),
                    max_uses: o.max_uses,
                    uses: m.trade_uses.get(i).copied().unwrap_or(0),
                    net_id: TRADE_NET_BASE + i as i32,
                    tier: o.tier,
                    trader_exp: o.xp(),
                };
                (offer, o.xp())
            })
            .collect()
    }

    /// Ouvre l'écran d'échange d'un villageois qui a un métier. Vrai si l'écran s'ouvre.
    pub(super) fn open_trade(&mut self, addr: &SocketAddr, id: i64) -> bool {
        if !self.cfg.vanilla.trading {
            return false;
        }
        let Some(title) = self
            .mobs
            .get(&id)
            .filter(|m| {
                matches!(m.species, Species::Villager | Species::WanderingTrader)
                    && !m.baby()
                    && m.dead.is_none()
                    && m.asleep.is_none()
            })
            .and_then(|m| villager_title(trade_job(m)))
        else {
            return false;
        };
        // (un clic sur une créature alors qu'un écran serait ouvert : le jeu ne le montre pas)
        self.forget_stale_screen(addr);
        if self.refused_extras.contains(&bedrock::ID_UPDATE_TRADE)
            || self
                .clients
                .get(addr)
                .map(|c| c.inv.open_window != 0)
                .unwrap_or(true)
        {
            return false;
        }
        // Un seul joueur à la fois devant un même villageois
        if self.clients.values().any(|c| c.inv.trade_mob == Some(id)) {
            return false;
        }
        // Avant d'ouvrir : le réassort s'il a eu lieu depuis la dernière fois (deux fois par
        // jour, aux heures de travail)
        let restocks = restocks_before(self.world_time());
        if let Some(m) = self.mobs.get_mut(&id) {
            // (un compte différent, pas seulement plus grand : si l'heure du monde a reculé —
            // commande time, monde d'avant l'enregistrement de l'heure — le villageois se
            // réassortit plutôt que d'attendre de la rattraper)
            // (le marchand ambulant ne se réassortit pas : il repart)
            if m.trade_restock >= 0 && restocks != m.trade_restock && m.species == Species::Villager
            {
                m.trade_uses.clear();
            }
            m.trade_restock = restocks;
        }
        let offers: Vec<bedrock::TradeOffer> = self
            .villager_offers(id, addr)
            .into_iter()
            .map(|(o, _)| o)
            .collect();
        if offers.is_empty() {
            return false;
        }
        const WINDOW: u8 = 3;
        let player = match self.clients.get_mut(addr) {
            Some(c) => {
                c.inv.open_window = WINDOW;
                c.inv.trade_mob = Some(id);
                c.id
            }
            None => return false,
        };
        let (tier, meta) = match self.mobs.get_mut(&id) {
            Some(m) => {
                m.target = None;
                (trade_tier(m.trade_xp), Self::trade_meta(m))
            }
            None => return false,
        };
        if self.cfg.debug {
            if let Some(m) = self.mobs.get(&id) {
                debug!("{} : échange avec le villageois {} — métier {}, expérience {}, niveau {}, usure {:?}, {} offres", addr, id, m.variant, m.trade_xp, tier, m.trade_uses, offers.len());
            }
        }
        // Niveau du villageois, niveau le plus haut, expérience : l'en-tête de l'écran, et
        // l'insigne à sa ceinture pour tous ceux qui le voient
        self.send_to_viewers(
            id,
            bedrock::ID_SET_ACTOR_DATA,
            &bedrock::set_actor_data(id, &meta),
        );
        // Avec qui il échange (donnée 68)
        self.send(
            addr,
            bedrock::ID_SET_ACTOR_DATA,
            &bedrock::set_actor_data(id, &[(68, bedrock::Meta::Long(player))]),
        );
        self.send(
            addr,
            bedrock::ID_UPDATE_TRADE,
            &bedrock::update_trade(WINDOW, tier, id, player, title, &offers),
        );
        self.mob_sound(id, bedrock::SOUND_HAGGLE, None);
        true
    }

    /// Échange demandé par le jeu : l'offre du villageois ouvert qui porte ce numéro, si
    /// elle n'est pas épuisée. Les quantités sont celles de tous les échanges d'affilée.
    pub(in crate::server) fn check_trade(
        &self,
        addr: &SocketAddr,
        request: &bedrock::StackRequest,
    ) -> Option<TradeDeal> {
        let mob = self.clients.get(addr)?.inv.trade_mob?;
        let (recipe, times) = request.actions.iter().find_map(|a| match a {
            bedrock::StackAction::CraftRecipe { recipe, times } => {
                Some((*recipe as i64, (*times).max(1) as i32))
            }
            _ => None,
        })?;
        let index = usize::try_from(recipe - TRADE_NET_BASE as i64).ok()?;
        let offers = self.villager_offers(mob, addr);
        let (o, xp) = offers.get(index)?;
        // Épuisée, ou d'un niveau que le villageois n'a pas encore : refus (et plus d'échange
        // avec un villageois mort pendant que l'écran restait ouvert chez un jeu en retard)
        let tier = self
            .mobs
            .get(&mob)
            .filter(|m| m.dead.is_none())
            .map(|m| trade_tier(m.trade_xp))?;
        if o.uses + times > o.max_uses || o.tier > tier {
            return None;
        }
        let total = |count: u8| u8::try_from(count as i32 * times).ok().filter(|t| *t <= 64);
        Some(TradeDeal {
            mob,
            index,
            times,
            xp: xp * times,
            a: (self.item_id(&o.buy_a.0)?, total(o.buy_a.1)?),
            b: match &o.buy_b {
                Some(b) => Some((self.item_id(&b.0)?, total(b.1)?)),
                None => None,
            },
            sell: (self.item_id(&o.sell.0)?, total(o.sell.1)?),
        })
    }

    /// Échange conclu : l'offre s'use, le villageois gagne de l'expérience. Sa barre avance
    /// et, au niveau suivant, ses nouvelles offres se déverrouillent dans l'écran ouvert ;
    /// son insigne change pour tous ceux qui le voient.
    pub(in crate::server) fn trade_done(&mut self, deal: &TradeDeal) {
        let meta = match self.mobs.get_mut(&deal.mob) {
            Some(m) => {
                if m.trade_uses.len() <= deal.index {
                    m.trade_uses.resize(deal.index + 1, 0);
                }
                m.trade_uses[deal.index] += deal.times;
                m.trade_xp = (m.trade_xp + deal.xp).min(TIER_XP[4]);
                Self::trade_meta(m)
            }
            None => return,
        };
        self.mobs_dirty = true;
        self.send_to_viewers(
            deal.mob,
            bedrock::ID_SET_ACTOR_DATA,
            &bedrock::set_actor_data(deal.mob, &meta),
        );
        self.mob_sound(deal.mob, bedrock::SOUND_HAGGLE_YES, None);
    }

    /// Fin du troc : un lot tiré dans la table du jeu tombe devant le piglin, qui reprend son épée.
    pub(super) fn piglin_barter(&mut self, m: &Mob) {
        let total: u32 = BARTER.iter().map(|b| b.0).sum();
        let mut roll = self.mob_rng.below(total);
        let (_, item, lo, hi) = *BARTER
            .iter()
            .find(|b| {
                if roll < b.0 {
                    true
                } else {
                    roll -= b.0;
                    false
                }
            })
            .unwrap_or(&BARTER[0]);
        let count = lo + self.mob_rng.below((hi - lo) as u32 + 1) as u8;
        if let Some(id) = self.item_id(item) {
            let (dx, dz) = (-m.yaw.to_radians().sin(), m.yaw.to_radians().cos());
            self.drop_item(
                (m.pos.0 + dx * 0.5, m.pos.1 + 1.2, m.pos.2 + dz * 0.5),
                (dx * 0.2, 0.2, dz * 0.2),
                id,
                count,
                20,
            );
        }
        if let Some(sword) = self.item_id("minecraft:golden_sword") {
            self.send_to_viewers(
                m.id,
                bedrock::ID_MOB_EQUIPMENT,
                &bedrock::mob_equipment(m.id, (sword, 1, 0), 0),
            );
        }
    }
}
