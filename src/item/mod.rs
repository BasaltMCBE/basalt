//! Objets, organisés comme dans PocketMine et Altay.
//!
//! - `Item` : la base de tous les objets (nom, taille de pile, usure, minage, dégâts…) ;
//! - `Tool`, `Armor`, `Food`, `BlockItem`, `DurableItem`, `GenericItem` : les objets vanilla, bâtis dessus ;
//! - `VanillaItems` : le registre des objets vanilla, comme dans PocketMine 5 —
//!   `VanillaItems::diamond_pickaxe()`, ou `VanillaItems::get(nom)` d'après un nom ;
//! - `ItemStack` : une pile d'objets dans un inventaire.
//!
//! Ajouter un objet particulier revient à écrire une structure qui contient un `BaseItem`
//! et à redéfinir, dans son `impl Item`, les seules méthodes qui le distinguent.

pub mod armor;
pub mod banner;
mod consumable;
pub mod custom;
mod durable;
pub mod dye;
pub mod enchant;
pub mod firework;
#[allow(clippy::module_inception)]
mod item;
pub mod label;
pub mod overrides;
pub mod potion;
mod stack;
mod tool;
pub mod trim;
mod vanilla_items;
pub mod work;

pub use self::armor::Armor;
pub use self::consumable::{Food, EAT_TICKS};
pub use self::durable::{apply_wear, Usage};
pub use self::item::{BaseItem, BlockItem, DurableItem, FoodValues, GenericItem, Item};
pub use self::stack::{Ench, ItemStack, MAX_STACK};
pub use self::tool::{Tool, ToolTier, ToolType};
#[cfg(test)]
pub(crate) use self::vanilla_items::stack_rule;
pub use self::vanilla_items::{set_game_stack_sizes, VanillaItems};

use std::collections::HashMap;
use std::sync::RwLock;

/// Par objet du jeu chargé : (taille de pile, usure maximale). Rempli au chargement des
/// données ; sans données, tout s'empile par 64 et rien ne s'use.
static LIMITS: RwLock<Option<HashMap<i16, (u8, u16)>>> = RwLock::new(None);
/// Les sacs (« bundle », et ceux de chaque couleur)
static BUNDLES: RwLock<Vec<i16>> = RwLock::new(Vec::new());
/// Numéro de l'étoile de feu d'artifice (0 : inconnu)
static FIREWORK_STAR: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Numéro de la fusée de feu d'artifice (0 : inconnu)
static FIREWORK_ROCKET: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Enregistre les limites de chaque objet d'après son nom (voir `VanillaItems`).
pub fn set_limits<'a>(items: impl Iterator<Item = (i16, &'a str)>) {
    if let Ok(mut b) = BUNDLES.write() {
        b.clear();
    }
    let table: HashMap<i16, (u8, u16)> = items
        .map(|(id, name)| {
            if name.trim_start_matches("minecraft:") == "firework_star" {
                FIREWORK_STAR.store(id as i32, std::sync::atomic::Ordering::Relaxed);
            }
            if name.trim_start_matches("minecraft:") == "firework_rocket" {
                FIREWORK_ROCKET.store(id as i32, std::sync::atomic::Ordering::Relaxed);
            }
            if name.ends_with("bundle") {
                if let Ok(mut b) = BUNDLES.write() {
                    b.push(id);
                }
            }
            let item = VanillaItems::get(name);
            (
                id,
                (
                    item.max_stack_size(),
                    item.max_durability().min(u16::MAX as u32) as u16,
                ),
            )
        })
        .collect();
    if let Ok(mut limits) = LIMITS.write() {
        *limits = Some(table);
    }
}

/// Cet objet est-il une étoile de feu d'artifice ?
pub fn is_firework_star(id: i16) -> bool {
    id != 0 && FIREWORK_STAR.load(std::sync::atomic::Ordering::Relaxed) == id as i32
}

/// Cet objet est-il une fusée de feu d'artifice ?
pub fn is_firework_rocket(id: i16) -> bool {
    id != 0 && FIREWORK_ROCKET.load(std::sync::atomic::Ordering::Relaxed) == id as i32
}

/// Cet objet est-il un sac ?
pub fn is_bundle(id: i16) -> bool {
    id != 0 && BUNDLES.read().map(|b| b.contains(&id)).unwrap_or(false)
}

/// Taille de pile d'un objet (64 s'il est inconnu).
pub fn max_stack_of(id: i16) -> u8 {
    LIMITS
        .read()
        .ok()
        .and_then(|l| l.as_ref().and_then(|t| t.get(&id).map(|v| v.0)))
        .unwrap_or(MAX_STACK)
}

/// Usure qu'un outil supporte avant de casser (0 : l'objet ne s'use pas).
pub fn max_durability_of(id: i16) -> u16 {
    LIMITS
        .read()
        .ok()
        .and_then(|l| l.as_ref().and_then(|t| t.get(&id).map(|v| v.1)))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_items_inherit_from_the_same_base() {
        let pick = VanillaItems::get("minecraft:iron_pickaxe");
        assert_eq!(
            (pick.name(), pick.short_name(), pick.max_stack_size()),
            ("minecraft:iron_pickaxe", "iron_pickaxe", 1)
        );
        assert_eq!(
            (pick.tool_type(), pick.tool_tier(), pick.max_durability()),
            (ToolType::Pickaxe, Some(ToolTier::Iron), 250)
        );
        assert_eq!(pick.mining_efficiency(ToolType::Pickaxe), 6.0);
        assert_eq!(pick.mining_efficiency(ToolType::Axe), 1.0);
        assert!(pick.is_tool());

        let sword = VanillaItems::get("diamond_sword");
        assert_eq!((sword.attack_damage(), sword.max_durability()), (8.0, 1561));
        // L'or mine vite mais ne récolte pas mieux que le bois
        let gold = VanillaItems::get("golden_pickaxe");
        assert_eq!(gold.mining_efficiency(ToolType::Pickaxe), 12.0);
        assert!(gold.tool_tier().unwrap().harvest_level() < ToolTier::Stone.harvest_level());
        assert_eq!(VanillaItems::get("shears").tool_type(), ToolType::Shears);

        let chest = VanillaItems::get("diamond_chestplate");
        assert_eq!(
            (
                chest.armor_points(),
                chest.max_durability(),
                chest.max_stack_size()
            ),
            (8, 528, 1)
        );
        let bread = VanillaItems::get("bread");
        assert_eq!(bread.food().map(|f| f.hunger), Some(5));
        assert!(!bread.is_tool());

        // Tailles de pile, et objet inconnu traité comme un objet ordinaire
        assert_eq!(VanillaItems::get("ender_pearl").max_stack_size(), 16);
        assert_eq!(VanillaItems::get("oak_sign").max_stack_size(), 16);
        assert_eq!(VanillaItems::get("water_bucket").max_stack_size(), 1);
        assert_eq!(VanillaItems::get("stick").max_stack_size(), 64);
        let unknown = VanillaItems::get("monplugin:rubis");
        assert_eq!(
            (
                unknown.name(),
                unknown.max_stack_size(),
                unknown.tool_type()
            ),
            ("monplugin:rubis", 64, ToolType::None)
        );
        assert_eq!(
            VanillaItems::block_item("oak_planks").block(),
            Some("minecraft:oak_planks")
        );
        assert_eq!(
            VanillaItems::hand().mining_efficiency(ToolType::Pickaxe),
            1.0
        );
    }

    #[test]
    fn items_are_reachable_by_name_like_in_pocketmine() {
        assert_eq!(
            VanillaItems::diamond_pickaxe().tool_tier(),
            Some(ToolTier::Diamond)
        );
        assert_eq!(VanillaItems::iron_sword().attack_damage(), 7.0);
        assert_eq!(VanillaItems::stick().max_stack_size(), 64);
        assert_eq!(VanillaItems::bread().food().map(|f| f.hunger), Some(5));
        assert_eq!(VanillaItems::ender_pearl().max_stack_size(), 16);
        for (label, item) in VanillaItems::all() {
            assert_eq!(item.short_name(), label);
        }
        assert!(VanillaItems::all().len() >= 40);
    }
}
