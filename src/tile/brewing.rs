//! `BrewingTile` : l'alambic. Bâti sur `Tile`, il y ajoute la préparation des potions.
//!
//! Cases : 0 l'ingrédient, 1 à 3 les flacons, 4 la poudre de blaze. Une poudre permet vingt
//! préparations ; une préparation dure vingt secondes et transforme d'un coup tous les flacons
//! que l'ingrédient sait changer (recettes du jeu : `potionMixes` et `containerMixes`).

use super::tile::{Tile, TileContext};
use crate::block::TileType;
use crate::inventory::{BaseInventory, Inventory};
use crate::item::ItemStack;
use crate::nbt::Tag;

/// Durée d'une préparation, en ticks
pub const BREW_TIME: u32 = 400;
/// Préparations permises par une poudre de blaze
pub const FUEL_USES: u32 = 20;

pub struct BrewingTile {
    inventory: BaseInventory,
    /// Ticks restants de la préparation en cours (0 : au repos)
    brew: u32,
    /// Préparations encore permises par la poudre déjà consommée
    fuel: u32,
    /// Ingrédient de la préparation en cours : s'il change, elle s'arrête
    reagent: i16,
}

impl BrewingTile {
    /// Alambic vide.
    pub fn new() -> BrewingTile {
        BrewingTile { inventory: BaseInventory::new("alambic", 5), brew: 0, fuel: 0, reagent: 0 }
    }

    /// Ce que devient le flacon de cette case avec l'ingrédient présent.
    fn result(&self, slot: usize, ctx: &dyn TileContext) -> Option<(i16, u16)> {
        let (reagent, bottle) = (self.inventory.slots[0], self.inventory.slots[slot]);
        if reagent.is_empty() || bottle.is_empty() {
            return None;
        }
        ctx.brew((bottle.id, bottle.meta), reagent.id)
    }
}

impl Default for BrewingTile {
    fn default() -> BrewingTile {
        BrewingTile::new()
    }
}

impl Tile for BrewingTile {
    fn tile_type(&self) -> TileType {
        TileType::BrewingStand
    }
    fn network_id(&self) -> &'static str {
        "BrewingStand"
    }
    fn inventory(&self) -> Option<&dyn Inventory> {
        Some(&self.inventory)
    }
    fn inventory_mut(&mut self) -> Option<&mut dyn Inventory> {
        Some(&mut self.inventory)
    }

    /// Un tick de préparation ; vrai si quelque chose a changé.
    fn tick(&mut self, ctx: &mut dyn TileContext) -> bool {
        let reagent = self.inventory.slots[0];
        let useful = (1..=3).any(|slot| self.result(slot, &*ctx).is_some());
        if self.brew > 0 {
            // (préparation relue du fichier : elle reprend avec l'ingrédient présent)
            if self.reagent == 0 {
                self.reagent = reagent.id;
            }
            // Ingrédient retiré ou changé, flacons retirés : la préparation est perdue
            if !useful || reagent.id != self.reagent {
                self.brew = 0;
                return true;
            }
            self.brew -= 1;
            if self.brew == 0 {
                for slot in 1..=3 {
                    if let Some((id, meta)) = self.result(slot, &*ctx) {
                        let bottle = self.inventory.slots[slot];
                        let net_id = ctx.next_net_id();
                        self.inventory.set_item(slot, ItemStack { id, meta, net_id, ..bottle });
                    }
                }
                self.inventory.set_item(0, ItemStack { count: reagent.count - 1, ..reagent });
            }
            return true;
        }
        if !useful {
            return false;
        }
        // Une poudre de blaze n'est entamée que s'il y a quelque chose à préparer
        if self.fuel == 0 {
            let powder = self.inventory.slots[4];
            let is_powder = !powder.is_empty() && ctx.name_of(powder.id).map(|n| n.trim_start_matches("minecraft:") == "blaze_powder").unwrap_or(false);
            if !is_powder {
                return false;
            }
            self.inventory.set_item(4, ItemStack { count: powder.count - 1, ..powder });
            self.fuel = FUEL_USES;
        }
        self.fuel -= 1;
        self.brew = BREW_TIME;
        self.reagent = reagent.id;
        true
    }

    /// Jauges de l'écran : (ticks restants de la préparation, préparations restantes).
    fn brewing(&self) -> Option<(u32, u32)> {
        Some((self.brew, self.fuel))
    }

    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        vec![("CookTime", Tag::Int(self.brew as i32)), ("FuelAmount", Tag::Int(self.fuel as i32))]
    }

    /// Relit ces valeurs (bornées au cas où le fichier serait faux). Une préparation
    /// enregistrée en cours reprend avec l'ingrédient présent.
    fn load_extra(&mut self, key: &str, value: &Tag) {
        let n = value.as_i64().unwrap_or(0).max(0) as u32;
        match key {
            "CookTime" => self.brew = n.min(BREW_TIME),
            "FuelAmount" => self.fuel = n.min(FUEL_USES),
            _ => {}
        }
    }
}
