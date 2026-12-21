//! Objets créés par les plugins (l'équivalent de Customies pour PocketMine).
//!
//! Un plugin déclare un objet au nom nouveau
//! (`server.items.create("monserveur:rubis", { name = "Rubis", icon = "emerald" })`, voir
//! `docs/PLUGINS.md`). Deux choses en découlent :
//!
//! - côté serveur, `CustomItem` est un gabarit comme les autres : il implémente `Item`, et
//!   `VanillaItems::get` le rend quand on demande son nom. Faim, usure, dégâts : le serveur
//!   l'interroge sans savoir qu'il vient d'un plugin ;
//! - côté joueur, l'objet est **déclaré au jeu** à la connexion, avec ses composants
//!   (`components`) : taille de pile, durée de vie, valeur nutritive, icône. Le jeu les
//!   applique lui-même, donc l'écran et le serveur disent la même chose — ce qu'on ne peut
//!   pas obtenir en modifiant un objet du jeu.
//!
//! L'icône est celle d'un objet du jeu (`emerald`, `diamond_sword`…) : aucune image n'est
//! envoyée aux joueurs. Des images propres demanderont un pack de ressources.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use super::consumable::EAT_TICKS;
use super::durable::Usage;
use super::item::{BaseItem, FoodValues, Item};
use super::tool::{ToolTier, ToolType};
use crate::nbt::Tag;

/// Premier identifiant donné aux objets des plugins (ceux du jeu sont bien en dessous).
pub const FIRST_ID: i16 = 20000;
/// Nombre d'objets que les plugins peuvent créer.
pub const MAX_ITEMS: usize = 2000;
/// Durée d'usage déclarée au jeu pour un objet qu'on garde enfoncé : celle de la lance.
const HOLD_SECONDS: f32 = 72000.0;

/// Fiche d'un objet créé par un plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomDef {
    /// Nom complet, avec son espace de noms (`monserveur:rubis`)
    pub name: String,
    /// Nom affiché au joueur
    pub display: String,
    /// Icône : le nom de texture d'un objet du jeu (`emerald`)
    pub icon: String,
    pub max_stack: u8,
    /// Se mange : ce qu'il rend
    pub food: Option<FoodValues>,
    /// Utilisations avant de casser (0 : ne s'use pas)
    pub durability: u32,
    /// Dégâts d'un coup
    pub attack_damage: f32,
    /// Tenu comme un outil
    pub hand_equipped: bool,
    /// Brille comme un objet enchanté
    pub glint: bool,
    /// Onglet du menu créatif : 1 construction, 2 nature, 3 équipement, 4 objets ; 0 : absent
    /// du menu
    pub category: u8,
    /// Groupe du menu créatif (les objets d'un même groupe se replient sous une seule case) ;
    /// vide : l'objet est seul
    pub group: String,
    /// Temps de recharge : catégorie (les objets d'une même catégorie se rechargent ensemble)
    /// et durée en secondes. Vide : pas de recharge affichée. Le jeu montre le voile qui se
    /// retire sur l'icône quand le serveur lance la recharge (`joueur:startCooldown`).
    pub cooldown: String,
    pub cooldown_time: f32,
    /// Se garde enfoncé (`hold`) : déclaré au jeu comme une lance, qui annonce le début et la
    /// fin de l'appui ; le serveur appelle PlayerItemHoldEvent à chaque tick entre les deux.
    pub hold: bool,
    /// Vitesse de marche pendant l'appui (1 : normale ; 0,35 : comme en mangeant)
    pub hold_speed: f32,
    /// Pièce d'armure : case où elle se porte (0 tête, 1 torse, 2 jambes, 3 pieds)
    pub armor: Option<u8>,
    /// Points d'armure de la pièce (chacun retire 4 % des coups, 20 au plus en tout)
    pub armor_points: u8,
    /// Outil (`tool`) : pioche, hache, pelle, houe, épée ou cisailles. Il mine les blocs de sa
    /// sorte à la vitesse de son matériau (`tier`), comme l'outil du jeu, et en récolte le butin.
    pub tool: ToolType,
    /// Matériau de l'outil (`tier`) : vitesse de minage et blocs qu'il récolte
    pub tier: Option<ToolTier>,
    /// Se range dans la seconde main (le jeu la refuse sinon, et ne l'y dessine pas)
    pub off_hand: bool,
    /// Bloc que l'objet pose, comme un objet-bloc du jeu (`minecraft:oak_planks`) ; vide : aucun
    pub block: String,
}

impl CustomDef {
    /// Lit la fiche envoyée par un plugin : une ligne `clé<TAB>valeur` par réglage.
    pub fn parse(name: &str, text: &str) -> Result<CustomDef, String> {
        let (space, short) = name
            .split_once(':')
            .ok_or("le nom doit avoir un espace de noms, par exemple « monserveur:rubis »")?;
        let plain = |s: &str| {
            !s.is_empty()
                && s.len() <= 48
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        if !plain(space) || !plain(short) {
            return Err("le nom n'accepte que des minuscules, des chiffres et « _ », de part et d'autre de « : »".into());
        }
        if space == "minecraft" {
            return Err(
                "l'espace de noms « minecraft » est réservé au jeu : choisissez le vôtre".into(),
            );
        }
        let mut def = CustomDef {
            name: name.to_string(),
            display: short.to_string(),
            icon: "stick".to_string(),
            max_stack: 64,
            food: None,
            durability: 0,
            attack_damage: 1.0,
            hand_equipped: false,
            glint: false,
            category: 0,
            group: String::new(),
            cooldown: String::new(),
            cooldown_time: 1.0,
            hold: false,
            hold_speed: 1.0,
            armor: None,
            armor_points: 0,
            tool: ToolType::None,
            tier: None,
            off_hand: false,
            block: String::new(),
        };
        let (mut category, mut listed) = (None, true);
        let (mut food, mut saturation, mut always, mut leftover, mut stack) =
            (None, None, false, None, None);
        for line in text.lines().filter(|l| !l.is_empty()) {
            let (key, value) = line.split_once('\t').unwrap_or((line, ""));
            let number = || {
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .ok_or_else(|| format!("{} attend un nombre positif, reçu « {} »", key, value))
            };
            let flag = || match value {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(format!("{} attend true ou false, reçu « {} »", key, value)),
            };
            match key {
                "name" => {
                    def.display = value.chars().filter(|c| !c.is_control()).take(64).collect()
                }
                "icon" => {
                    if !plain(value) {
                        return Err(format!("icône invalide « {} » : donnez le nom d'un objet du jeu, par exemple « emerald »", value));
                    }
                    def.icon = value.to_string();
                }
                "maxStack" => stack = Some(number()?.clamp(1.0, 64.0) as u8),
                "food" => food = Some(number()?.min(20.0) as u8),
                "saturation" => saturation = Some(number()?.min(20.0) as f32),
                "alwaysEdible" => always = flag()?,
                "leftover" => {
                    leftover = Some(
                        value
                            .strip_prefix("minecraft:")
                            .unwrap_or(value)
                            .to_string(),
                    )
                }
                "durability" => def.durability = number()?.min(u16::MAX as f64) as u32,
                "attackDamage" => def.attack_damage = number()?.min(1000.0) as f32,
                "handEquipped" => def.hand_equipped = flag()?,
                "glint" => def.glint = flag()?,
                "creative" => listed = flag()?,
                "category" => {
                    category = Some(match value {
                        "construction" => 1,
                        "nature" => 2,
                        "equipment" => 3,
                        "items" => 4,
                        _ => {
                            return Err(format!(
                            "catégorie inconnue « {} » (construction, nature, equipment, items)",
                            value
                        ))
                        }
                    })
                }
                "group" => def.group = value.chars().filter(|c| !c.is_control()).take(48).collect(),
                "cooldown" => {
                    if !plain(value) {
                        return Err(format!(
                            "catégorie de recharge invalide « {} » : minuscules, chiffres et « _ »",
                            value
                        ));
                    }
                    def.cooldown = value.to_string();
                }
                "cooldownTime" => def.cooldown_time = number()?.min(3600.0) as f32,
                "hold" => def.hold = flag()?,
                "holdSpeed" => def.hold_speed = number()?.min(1.0) as f32,
                "armor" => {
                    def.armor = Some(match value {
                        "head" => 0,
                        "chest" => 1,
                        "legs" => 2,
                        "feet" => 3,
                        _ => {
                            return Err(format!(
                                "armor attend head, chest, legs ou feet, reçu « {} »",
                                value
                            ))
                        }
                    })
                }
                "armorPoints" => def.armor_points = number()?.min(20.0).round() as u8,
                "tool" => {
                    def.tool = ToolType::from_name(value).ok_or_else(|| {
                        format!(
                            "tool attend pickaxe, axe, shovel, hoe, sword ou shears, reçu « {} »",
                            value
                        )
                    })?
                }
                "tier" => {
                    def.tier = Some(ToolTier::from_name(value).ok_or_else(|| {
                        format!(
                            "tier attend wood, stone, copper, iron, gold, diamond ou netherite, reçu « {} »",
                            value
                        )
                    })?)
                }
                "offHand" => def.off_hand = flag()?,
                "block" => {
                    let bare = value.strip_prefix("minecraft:").unwrap_or(value);
                    if !plain(bare) {
                        return Err(format!(
                            "bloc invalide « {} » : le nom d'un bloc du jeu, par exemple « oak_planks »",
                            value
                        ));
                    }
                    def.block = format!("minecraft:{}", bare);
                }
                _ => return Err(format!("réglage inconnu « {} »", key)),
            }
        }
        if let Some(hunger) = food {
            def.food = Some(FoodValues {
                hunger,
                saturation: saturation.unwrap_or(hunger as f32 * 0.6),
                always_edible: always,
                eat_ticks: EAT_TICKS,
                // Le nom vit autant que le serveur : une poignée d'octets par objet créé
                leftover: leftover
                    .filter(|l| !l.is_empty())
                    .map(|l| &*Box::leak(l.into_boxed_str())),
            });
        } else if saturation.is_some() || always || leftover.is_some() {
            return Err("saturation, alwaysEdible et leftover demandent aussi « food »".into());
        }
        if def.tier.is_some() && def.tool == ToolType::None {
            return Err(
                "tier demande aussi « tool » (pickaxe, axe, shovel, hoe, sword ou shears)".into(),
            );
        }
        if def.tool != ToolType::None && (def.armor.is_some() || def.food.is_some()) {
            return Err("un outil (tool) ne peut pas être une pièce d'armure ni se manger".into());
        }
        if def.armor.is_none() && def.armor_points > 0 {
            return Err("armorPoints demande aussi « armor » (head, chest, legs ou feet)".into());
        }
        if def.armor.is_some() && (def.food.is_some() || def.hold) {
            return Err(
                "une pièce d'armure (armor) ne peut pas se manger ni se garder enfoncée".into(),
            );
        }
        if def.hold && def.food.is_some() {
            return Err(
                "un objet ne peut pas à la fois se manger (food) et se garder enfoncé (hold)"
                    .into(),
            );
        }
        // Un objet qui s'use ne s'empile pas, comme dans le jeu
        def.max_stack = if def.durability > 0 {
            1
        } else {
            stack.unwrap_or(64)
        };
        if (def.durability > 0 && def.armor.is_none()) || def.tool != ToolType::None {
            def.hand_equipped = true;
        }
        if def.armor.is_some() {
            def.max_stack = 1;
        }
        // Par défaut : avec l'équipement pour ce qui s'use ou frappe, avec les objets sinon
        def.category = match (listed, category) {
            (false, _) => 0,
            (true, Some(c)) => c,
            (true, None)
                if def.durability > 0
                    || def.attack_damage > 1.0
                    || def.armor.is_some()
                    || def.tool != ToolType::None =>
            {
                3
            }
            (true, None) => 4,
        };
        Ok(def)
    }

    /// Vitesse de minage de l'outil sur les blocs de sa sorte (1 : pas un outil).
    fn speed(&self) -> f32 {
        super::tool::efficiency(self.tool, self.tier, self.tool)
    }

    /// Les composants déclarés au jeu du joueur, calqués sur ceux que le serveur officiel
    /// envoie pour ses propres objets (la pomme pour un aliment, la lance pour un outil).
    pub fn components(&self) -> Tag {
        let byte = |b: bool| Tag::Byte(b as i8);
        let text = |s: &str| Tag::Str(s.to_string());
        let mut properties = vec![
            ("allow_off_hand", byte(self.off_hand)),
            ("can_destroy_in_creative", byte(true)),
            (
                "creative_category",
                Tag::Int(if self.category == 0 {
                    4
                } else {
                    self.category as i32
                }),
            ),
            ("creative_group", text(&self.group)),
            // (0 : le jeu n'affiche « points d'attaque » que pour une arme)
            (
                "damage",
                Tag::Int(if self.attack_damage > 1.0 {
                    self.attack_damage.round() as i32
                } else {
                    0
                }),
            ),
            (
                "enchantable_slot",
                text(match self.armor {
                    Some(0) => "armor_head",
                    Some(1) => "armor_torso",
                    Some(2) => "armor_legs",
                    Some(3) => "armor_feet",
                    _ => "none",
                }),
            ),
            (
                "enchantable_value",
                Tag::Int(if self.armor.is_some() { 10 } else { 0 }),
            ),
            ("foil", byte(self.glint)),
            ("frame_count", Tag::Int(1)),
            ("hand_equipped", byte(self.hand_equipped)),
            ("hidden_in_commands", Tag::Byte(0)),
            ("liquid_clipped", byte(false)),
            ("max_stack_size", Tag::Int(self.max_stack as i32)),
            (
                "minecraft:icon",
                Tag::compound(vec![(
                    "textures",
                    Tag::compound(vec![("default", text(&self.icon))]),
                )]),
            ),
            ("mining_speed", Tag::Float(self.speed())),
            ("should_despawn", byte(true)),
            ("stacked_by_data", byte(false)),
        ];
        let mut tags: Vec<Tag> = Vec::new();
        let mut components: Vec<(&str, Tag)> = Vec::new();
        match self.food {
            Some(f) => {
                properties.push(("use_animation", Tag::Int(1)));
                properties.push(("use_duration", Tag::Int(f.eat_ticks as i32)));
                tags.push(text("minecraft:is_food"));
                // (le jeu calcule la satiété : faim × coefficient × 2)
                let modifier = if f.hunger > 0 {
                    f.saturation / (2.0 * f.hunger as f32)
                } else {
                    0.0
                };
                components.push((
                    "minecraft:food",
                    Tag::compound(vec![
                        ("can_always_eat", byte(f.always_edible)),
                        ("nutrition", Tag::Int(f.hunger as i32)),
                        ("saturation_modifier", Tag::Float(modifier)),
                        ("using_converts_to", Tag::compound(vec![])),
                    ]),
                ));
                components.push((
                    "minecraft:use_animation",
                    Tag::compound(vec![("value", text("eat"))]),
                ));
                components.push((
                    "minecraft:use_modifiers",
                    Tag::compound(vec![
                        ("emit_vibrations", byte(true)),
                        ("movement_modifier", Tag::Float(0.35)),
                        ("start_using", text("always")),
                        ("use_duration", Tag::Float(f.eat_ticks as f32 / 20.0)),
                    ]),
                ));
            }
            // Objet qu'on garde enfoncé : déclaré comme la lance du jeu (relevé dans
            // item_components.nbt de 1.26.70). Pour le jeu, l'objet « s'utilise » pendant une
            // heure : il annonce l'appui (clic dans le vide), puis le relâchement, au lieu de
            // répéter le clic toutes les 32 ticks.
            None if self.hold => {
                properties.push(("use_animation", Tag::Int(0)));
                properties.push(("use_duration", Tag::Int(HOLD_SECONDS as i32 * 20)));
                components.push((
                    "minecraft:use_modifiers",
                    Tag::compound(vec![
                        ("emit_vibrations", byte(false)),
                        ("movement_modifier", Tag::Float(self.hold_speed)),
                        ("start_using", text("always")),
                        ("use_duration", Tag::Float(HOLD_SECONDS)),
                    ]),
                ));
            }
            None => {
                properties.push(("use_animation", Tag::Int(0)));
                properties.push(("use_duration", Tag::Int(0)));
            }
        }
        if self.durability > 0 {
            components.push((
                "minecraft:durability",
                Tag::compound(vec![
                    (
                        "damage_chance",
                        Tag::compound(vec![("max", Tag::Int(100)), ("min", Tag::Int(0))]),
                    ),
                    ("max_durability", Tag::Int(self.durability as i32)),
                ]),
            ));
        }
        // Pièce d'armure : le jeu la laisse poser dans sa case d'armure et compte ses points
        // dans la barre d'armure. Son dessin sur le joueur vient d'un « attachable » du pack.
        if let Some(slot) = self.armor {
            components.push((
                "minecraft:wearable",
                Tag::compound(vec![
                    ("protection", Tag::Int(self.armor_points as i32)),
                    (
                        "slot",
                        text(
                            [
                                "slot.armor.head",
                                "slot.armor.chest",
                                "slot.armor.legs",
                                "slot.armor.feet",
                            ][slot as usize],
                        ),
                    ),
                ]),
            ));
            tags.push(text("minecraft:is_armor"));
        }
        // Outil : le jeu mine les blocs de sa sorte (étiquette `…_item_destructible`) à sa
        // vitesse, et les étiquettes de sorte et de matériau lui font récolter leur butin
        // (le minerai de fer demande une pioche de pierre ou mieux, comme dans le jeu)
        if self.tool != ToolType::None {
            let kind = self.tool.name();
            tags.push(text(&format!("minecraft:is_{}", kind)));
            tags.push(text("minecraft:is_tool"));
            if let Some(tier) = self.tier {
                tags.push(text(tier.tag()));
            }
            components.push((
                "minecraft:digger",
                Tag::compound(vec![
                    (
                        "destroy_speeds",
                        Tag::List(
                            10,
                            vec![Tag::compound(vec![
                                (
                                    "block",
                                    Tag::compound(vec![(
                                        "tags",
                                        text(&format!(
                                            "query.any_tag('minecraft:is_{}_item_destructible')",
                                            kind
                                        )),
                                    )]),
                                ),
                                ("speed", Tag::Int(self.speed().round() as i32)),
                            ])],
                        ),
                    ),
                    ("use_efficiency", byte(true)),
                ]),
            ));
        }
        if self.attack_damage > 1.0 {
            components.push((
                "minecraft:damage",
                Tag::compound(vec![(
                    "value",
                    Tag::Short(self.attack_damage.round() as i16),
                )]),
            ));
        }
        if !self.cooldown.is_empty() {
            components.push((
                "minecraft:cooldown",
                Tag::compound(vec![
                    ("category", text(&self.cooldown)),
                    ("duration", Tag::Float(self.cooldown_time)),
                ]),
            ));
        }
        if self.hand_equipped {
            components.push((
                "minecraft:hand_equipped",
                Tag::compound(vec![("value", byte(true))]),
            ));
        }
        components.push((
            "minecraft:display_name",
            Tag::compound(vec![("value", text(&self.display))]),
        ));
        components.push((
            "minecraft:max_stack_size",
            Tag::compound(vec![("value", Tag::Byte(self.max_stack as i8))]),
        ));
        if !tags.is_empty() {
            components.push((
                "minecraft:tags",
                Tag::compound(vec![("tags", Tag::List(8, tags.clone()))]),
            ));
        }
        let mut all = vec![
            ("item_properties", Tag::compound(properties)),
            ("item_tags", Tag::List(8, tags)),
        ];
        all.extend(components);
        Tag::compound(vec![("components", Tag::compound(all))])
    }
}

/// Les images des outils et armures du jeu ne portent pas le nom de leur objet (le jeu les
/// range autrement, et dit `gold` ou `wood` là où l'objet dit `golden` ou `wooden`) : un tel
/// nom donne un objet sans image. Vrai si `icon` en est un, pour prévenir le plugin.
pub fn icon_advice(icon: &str) -> bool {
    let Some((material, kind)) = icon.split_once('_') else {
        return false;
    };
    matches!(
        material,
        "wooden"
            | "wood"
            | "stone"
            | "iron"
            | "golden"
            | "gold"
            | "diamond"
            | "netherite"
            | "copper"
            | "leather"
            | "chainmail"
    ) && matches!(
        kind,
        "sword"
            | "pickaxe"
            | "axe"
            | "shovel"
            | "hoe"
            | "helmet"
            | "chestplate"
            | "leggings"
            | "boots"
    )
}

/// Gabarit d'un objet créé par un plugin.
pub struct CustomItem {
    base: BaseItem,
    def: CustomDef,
}

impl Item for CustomItem {
    fn base(&self) -> &BaseItem {
        &self.base
    }
    fn max_durability(&self) -> u32 {
        self.def.durability
    }
    /// Un cran par usage, qu'on mine ou qu'on frappe.
    fn wear(&self, _usage: Usage) -> u16 {
        (self.def.durability > 0) as u16
    }
    fn attack_damage(&self) -> f32 {
        self.def.attack_damage
    }
    fn food(&self) -> Option<FoodValues> {
        self.def.food
    }
    fn armor_points(&self) -> u8 {
        if self.def.armor.is_some() {
            self.def.armor_points
        } else {
            0
        }
    }
    fn tool_type(&self) -> ToolType {
        self.def.tool
    }
    fn tool_tier(&self) -> Option<ToolTier> {
        self.def.tier
    }
    fn mining_efficiency(&self, block_tool: ToolType) -> f32 {
        super::tool::efficiency(self.def.tool, self.def.tier, block_tool)
    }
}

static ANY: AtomicBool = AtomicBool::new(false);
static TABLE: RwLock<Option<HashMap<String, (CustomDef, i16)>>> = RwLock::new(None);
/// Identifiant donné à chaque nom : gardé d'un rechargement des plugins à l'autre, pour que
/// les joueurs déjà en jeu continuent de désigner le même objet.
static IDS: RwLock<Option<HashMap<String, i16>>> = RwLock::new(None);

/// Enregistre un objet (ou remplace celui du même nom) et renvoie son identifiant.
pub fn define(def: CustomDef) -> Result<i16, String> {
    let mut ids = IDS
        .write()
        .map_err(|_| "table des objets indisponible".to_string())?;
    let ids = ids.get_or_insert_with(HashMap::new);
    let id = match ids.get(&def.name) {
        Some(id) => *id,
        None => {
            if ids.len() >= MAX_ITEMS {
                return Err(format!("trop d'objets créés ({} au plus)", MAX_ITEMS));
            }
            let id = FIRST_ID + ids.len() as i16;
            ids.insert(def.name.clone(), id);
            id
        }
    };
    let mut table = TABLE
        .write()
        .map_err(|_| "table des objets indisponible".to_string())?;
    table
        .get_or_insert_with(HashMap::new)
        .insert(def.name.clone(), (def, id));
    ANY.store(true, Ordering::Relaxed);
    Ok(id)
}

/// Oublie les objets créés (rechargement des plugins) ; leurs identifiants restent réservés.
pub fn clear() {
    if let Ok(mut table) = TABLE.write() {
        *table = None;
    }
    ANY.store(false, Ordering::Relaxed);
}

/// Tous les objets créés, avec leur identifiant, dans l'ordre de celui-ci.
pub fn all() -> Vec<(CustomDef, i16)> {
    let mut list: Vec<(CustomDef, i16)> = TABLE
        .read()
        .ok()
        .and_then(|t| t.as_ref().map(|m| m.values().cloned().collect()))
        .unwrap_or_default();
    list.sort_by_key(|(_, id)| *id);
    list
}

/// Y a-t-il des objets créés par les plugins ?
pub fn any() -> bool {
    ANY.load(Ordering::Relaxed)
}

/// Vrai si l'objet créé sous ce nom se garde enfoncé (réglage `hold`).
pub fn holds(name: &str) -> bool {
    any()
        && TABLE
            .read()
            .ok()
            .and_then(|t| t.as_ref().and_then(|m| m.get(name).map(|(d, _)| d.hold)))
            .unwrap_or(false)
}

/// Case d'armure de l'objet créé sous ce nom (0 tête … 3 pieds), si c'est une pièce d'armure.
pub fn armor_slot(name: &str) -> Option<u8> {
    if !any() {
        return None;
    }
    TABLE
        .read()
        .ok()?
        .as_ref()?
        .get(name)
        .and_then(|(d, _)| d.armor)
}

/// Bloc que pose l'objet de plugin de cet identifiant (réglage `block`), s'il en pose un.
pub fn block_of(id: i16) -> Option<String> {
    if !any() || id < FIRST_ID {
        return None;
    }
    TABLE
        .read()
        .ok()?
        .as_ref()?
        .values()
        .find(|(_, i)| *i == id)
        .map(|(d, _)| d.block.clone())
        .filter(|b| !b.is_empty())
}

/// L'objet créé sous ce nom complet, s'il existe.
pub fn get(name: &str) -> Option<Box<dyn Item>> {
    if !any() || !name.contains(':') {
        return None;
    }
    let def = TABLE
        .read()
        .ok()?
        .as_ref()?
        .get(name)
        .map(|(def, _)| def.clone())?;
    Some(Box::new(CustomItem {
        base: BaseItem::new(&def.name, def.max_stack),
        def,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{apply_wear, ItemStack, VanillaItems};

    #[test]
    fn an_item_can_go_in_the_offhand_and_place_a_block() {
        let planks = CustomDef::parse(
            "essai:planches_main2",
            "offHand\ttrue\nblock\tminecraft:oak_planks",
        )
        .unwrap();
        assert!(planks.off_hand);
        assert_eq!(planks.block, "minecraft:oak_planks");
        let tag = planks.components();
        let props = tag
            .get("components")
            .and_then(|c| c.get("item_properties"))
            .unwrap();
        assert_eq!(props.get("allow_off_hand"), Some(&Tag::Byte(1)));
        let id = define(planks).unwrap();
        assert_eq!(block_of(id).as_deref(), Some("minecraft:oak_planks"));
        assert!(CustomDef::parse("essai:x", "block\tOak Planks").is_err());
    }

    #[test]
    fn plugins_create_items_the_server_treats_like_any_other() {
        let ruby = CustomDef::parse(
            "essai:rubis",
            "name\tRubis\nicon\temerald\nmaxStack\t16\nglint\ttrue",
        )
        .unwrap();
        assert_eq!(
            (
                ruby.display.as_str(),
                ruby.icon.as_str(),
                ruby.max_stack,
                ruby.glint
            ),
            ("Rubis", "emerald", 16, true)
        );
        let id = define(ruby).unwrap();
        assert!(id >= FIRST_ID);
        let item = VanillaItems::get("essai:rubis");
        assert_eq!(
            (item.name(), item.max_stack_size(), item.max_durability()),
            ("essai:rubis", 16, 0)
        );
        // Un aliment et une arme : mêmes questions que pour les objets du jeu
        define(
            CustomDef::parse(
                "essai:galette",
                "food\t8\nsaturation\t9.6\nalwaysEdible\ttrue\nleftover\tminecraft:bowl",
            )
            .unwrap(),
        )
        .unwrap();
        let food = VanillaItems::get("essai:galette").food().unwrap();
        assert_eq!(
            (
                food.hunger,
                food.saturation,
                food.always_edible,
                food.leftover
            ),
            (8, 9.6, true, Some("bowl"))
        );
        define(
            CustomDef::parse(
                "essai:lame",
                "durability\t2\nattackDamage\t11\nmaxStack\t64",
            )
            .unwrap(),
        )
        .unwrap();
        let blade = VanillaItems::get("essai:lame");
        assert_eq!((blade.max_stack_size(), blade.attack_damage()), (1, 11.0));
        let mut stack = ItemStack::new(1, 1, 0);
        assert!(!apply_wear(&mut stack, blade.as_ref(), Usage::Strike));
        assert!(apply_wear(&mut stack, blade.as_ref(), Usage::Strike));
        // Redéfini, un objet garde son identifiant
        assert_eq!(
            define(CustomDef::parse("essai:rubis", "").unwrap()).unwrap(),
            id
        );
        // Noms et réglages refusés
        for (name, text) in [
            ("rubis", ""),
            ("minecraft:rubis", ""),
            ("Essai:Rubis", ""),
            ("essai:x", "couleur\trouge"),
            ("essai:x", "saturation\t3"),
            ("essai:x", "icon\tMa Texture"),
        ] {
            assert!(CustomDef::parse(name, text).is_err(), "{} {}", name, text);
        }
    }

    #[test]
    fn an_armor_piece_goes_in_its_slot_and_counts_its_points() {
        let def = CustomDef::parse(
            "essai:casque",
            "name\tCasque\narmor\thead\narmorPoints\t3\ndurability\t400",
        )
        .unwrap();
        assert_eq!(
            (def.armor, def.armor_points, def.max_stack),
            (Some(0), 3, 1)
        );
        assert!(!def.hand_equipped);
        let tag = def.components();
        let inner = tag.get("components").unwrap();
        let wearable = inner.get("minecraft:wearable").unwrap();
        assert_eq!(wearable.get("protection").and_then(|t| t.as_int()), Some(3));
        let text = format!("{:?}", tag);
        assert!(
            text.contains("slot.armor.head")
                && text.contains("armor_head")
                && text.contains("minecraft:is_armor"),
            "{}",
            text
        );
        assert!(CustomDef::parse("essai:x", "armor\tdos").is_err());
        assert!(CustomDef::parse("essai:x", "armorPoints\t2").is_err());
        assert!(CustomDef::parse("essai:x", "armor\tchest\nfood\t2").is_err());
        let def = CustomDef::parse("essai:plastron", "armor\tchest\narmorPoints\t8").unwrap();
        let item = CustomItem {
            base: BaseItem::new(&def.name, def.max_stack),
            def,
        };
        assert_eq!(item.armor_points(), 8);
    }

    #[test]
    fn a_cooldown_category_is_declared_to_the_game() {
        let def = CustomDef::parse("essai:dash", "cooldown\tessai_dash\ncooldownTime\t8").unwrap();
        assert_eq!(
            (def.cooldown.as_str(), def.cooldown_time),
            ("essai_dash", 8.0)
        );
        let text = format!("{:?}", def.components());
        assert!(
            text.contains("minecraft:cooldown") && text.contains("essai_dash"),
            "{}",
            text
        );
        // sans recharge : pas de composant
        let plain = CustomDef::parse("essai:baton", "").unwrap();
        assert!(!format!("{:?}", plain.components()).contains("minecraft:cooldown"));
        assert!(CustomDef::parse("essai:x", "cooldown\tDash!").is_err());
    }

    /// Un objet qu'on garde enfoncé (arme automatique) est déclaré comme la lance du jeu :
    /// une heure d'usage, sans animation. Le jeu annonce alors l'appui puis le relâchement au
    /// lieu de répéter le clic toutes les 1,6 seconde.
    #[test]
    fn an_item_held_down_is_declared_like_the_spear() {
        let def = CustomDef::parse("essai:mitraillette", "hold\ttrue\nholdSpeed\t0.5").unwrap();
        assert!(def.hold);
        let tag = def.components();
        let inner = tag.get("components").unwrap();
        let props = inner.get("item_properties").unwrap();
        assert_eq!(
            props.get("use_duration").and_then(|t| t.as_int()),
            Some(1_440_000)
        );
        assert_eq!(props.get("use_animation").and_then(|t| t.as_int()), Some(0));
        let usage = inner.get("minecraft:use_modifiers").unwrap();
        assert_eq!(
            usage.get("use_duration").and_then(|t| t.as_f32()),
            Some(72000.0)
        );
        assert_eq!(
            usage.get("movement_modifier").and_then(|t| t.as_f32()),
            Some(0.5)
        );
        assert_eq!(usage.str_of("start_using"), Some("always"));
        assert!(inner.get("minecraft:use_animation").is_none());
        // Par défaut, rien de tout cela ; et un aliment ne se garde pas enfoncé
        let plain = CustomDef::parse("essai:baton", "").unwrap().components();
        assert!(plain
            .get("components")
            .unwrap()
            .get("minecraft:use_modifiers")
            .is_none());
        assert!(CustomDef::parse("essai:x", "hold\ttrue\nfood\t4").is_err());
        // Le serveur sait qu'il se garde enfoncé
        define(CustomDef::parse("essai:fusil_auto", "hold\ttrue").unwrap()).unwrap();
        assert!(holds("essai:fusil_auto"));
        assert!(!holds("essai:baton_inconnu"));
    }

    #[test]
    fn a_plugin_pickaxe_mines_like_the_game_one() {
        let def = CustomDef::parse(
            "essai:pioche_fer",
            "tool\tpickaxe\ntier\tiron\ndurability\t800",
        )
        .unwrap();
        assert_eq!(
            (def.tool, def.tier),
            (ToolType::Pickaxe, Some(ToolTier::Iron))
        );
        assert!(def.hand_equipped && def.max_stack == 1 && def.category == 3);
        // côté serveur : la vitesse et la récolte de la pioche en fer du jeu
        let item = CustomItem {
            base: BaseItem::new("essai:pioche_fer", 1),
            def: def.clone(),
        };
        assert_eq!(item.mining_efficiency(ToolType::Pickaxe), 6.0);
        assert_eq!(item.mining_efficiency(ToolType::Axe), 1.0);
        assert_eq!(item.tool_tier().map(|t| t.harvest_level()), Some(3));
        // côté jeu : le composant de minage et les étiquettes de sorte et de matériau
        let tag = def.components();
        let inner = tag.get("components").unwrap();
        let speeds = inner
            .get("minecraft:digger")
            .and_then(|d| d.get("destroy_speeds"))
            .and_then(|l| l.as_list())
            .unwrap();
        assert_eq!(speeds[0].get("speed").and_then(|t| t.as_int()), Some(6));
        assert_eq!(
            speeds[0]
                .get("block")
                .and_then(|b| b.get("tags"))
                .and_then(|t| t.as_str()),
            Some("query.any_tag('minecraft:is_pickaxe_item_destructible')")
        );
        let tags: Vec<&str> = inner
            .get("item_tags")
            .and_then(|l| l.as_list())
            .unwrap()
            .iter()
            .filter_map(|t| t.as_str())
            .collect();
        assert!(
            tags.contains(&"minecraft:is_pickaxe") && tags.contains(&"minecraft:iron_tier"),
            "{:?}",
            tags
        );
        assert!(!crate::nbt::write_network(&tag).is_empty());
        // erreurs lisibles
        assert!(CustomDef::parse("essai:x", "tier\tiron").is_err());
        assert!(CustomDef::parse("essai:x", "tool\tmarteau").is_err());
        assert!(CustomDef::parse("essai:x", "tool\tpickaxe\ntier\tmithril").is_err());
        // sans outil : comme avant
        let simple = CustomDef::parse("essai:baton", "").unwrap();
        assert!(simple
            .components()
            .get("components")
            .unwrap()
            .get("minecraft:digger")
            .is_none());
    }

    #[test]
    fn components_follow_what_the_official_server_sends() {
        let def = CustomDef::parse(
            "essai:tarte",
            "name\tTarte\nicon\tpumpkin_pie\nfood\t4\nsaturation\t2.4",
        )
        .unwrap();
        let tag = def.components();
        let inner = tag.get("components").unwrap();
        let props = inner.get("item_properties").unwrap();
        assert_eq!(
            props.get("max_stack_size").and_then(|t| t.as_int()),
            Some(64)
        );
        // Pas une arme : aucun « point d'attaque » affiché
        assert_eq!(props.get("damage").and_then(|t| t.as_int()), Some(0));
        assert_eq!(
            (
                icon_advice("diamond_sword"),
                icon_advice("netherite_pickaxe"),
                icon_advice("emerald"),
                icon_advice("diamond_spear")
            ),
            (true, true, false, false)
        );
        assert_eq!(props.get("use_duration").and_then(|t| t.as_int()), Some(32));
        assert_eq!(
            props
                .get("minecraft:icon")
                .and_then(|i| i.get("textures"))
                .and_then(|t| t.str_of("default")),
            Some("pumpkin_pie")
        );
        let food = inner.get("minecraft:food").unwrap();
        assert_eq!(food.get("nutrition").and_then(|t| t.as_int()), Some(4));
        // Le coefficient de la pomme du jeu : 4 de faim, 2,4 de satiété → 0,3
        assert!(
            (food
                .get("saturation_modifier")
                .and_then(|t| t.as_f32())
                .unwrap()
                - 0.3)
                .abs()
                < 1e-6
        );
        assert_eq!(
            inner
                .get("minecraft:display_name")
                .and_then(|d| d.str_of("value")),
            Some("Tarte")
        );
        // Un outil : usure déclarée au jeu, pile de 1
        let tool = CustomDef::parse("essai:pic", "durability\t500")
            .unwrap()
            .components();
        let inner = tool.get("components").unwrap();
        assert_eq!(
            inner
                .get("minecraft:durability")
                .and_then(|d| d.get("max_durability"))
                .and_then(|t| t.as_int()),
            Some(500)
        );
        assert_eq!(
            inner
                .get("item_properties")
                .and_then(|p| p.get("max_stack_size"))
                .and_then(|t| t.as_int()),
            Some(1)
        );
        assert!(!crate::nbt::write_network(&tool).is_empty());
    }
}
