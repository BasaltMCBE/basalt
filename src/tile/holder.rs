//! Blocs qui portent un ou quelques objets à montrer : juke-box (son disque), feu de camp
//! (quatre aliments qui cuisent), pot de fleurs (sa plante), lutrin (son livre), et le bloc
//! musical (sa note).
//!
//! Les objets sont dans un petit inventaire, enregistré comme celui d'un coffre et rendu
//! quand le bloc est cassé ; les entonnoirs ne s'en servent pas (voir `holds_display`). Ce
//! que le jeu doit recevoir pour dessiner le bloc (disque, aliments, plante, livre) est
//! préparé par le serveur, qui connaît les noms des objets et des blocs, et gardé ici tel quel.

use super::tile::Tile;
use crate::block::TileType;
use crate::inventory::{BaseInventory, Inventory};
use crate::item::ItemStack;
use crate::nbt::Tag;

/// Temps de cuisson sur un feu de camp, en ticks (30 secondes)
pub const CAMPFIRE_COOK: u32 = 600;

pub struct HolderTile {
    kind: TileType,
    inventory: BaseInventory,
    /// Feu de camp : ticks de cuisson de chaque case ; allumé ou non
    pub times: [u32; 4],
    pub lit: bool,
    /// Bloc musical : la note ; lutrin : la page ouverte
    pub number: i32,
    /// Ce que le jeu reçoit pour dessiner le bloc (préparé par le serveur)
    pub shown: Vec<(String, Tag)>,
    /// Feu de camp : aliments cuits, à faire sauter du bloc
    cooked: Vec<ItemStack>,
    /// Cadre lumineux (et non un cadre ordinaire)
    pub glow: bool,
}

impl HolderTile {
    pub fn new(kind: TileType) -> HolderTile {
        let size = if kind == TileType::Campfire {
            4
        } else if kind == TileType::Noteblock {
            0
        } else {
            1
        };
        HolderTile {
            kind,
            inventory: BaseInventory::new("objet posé", size),
            times: [0; 4],
            lit: true,
            number: 0,
            shown: Vec::new(),
            cooked: Vec::new(),
            glow: false,
        }
    }
}

/// Ces données sont-elles celles d'un bloc qui porte des objets à montrer (et non un
/// conteneur où les entonnoirs puisent) ?
pub fn holds_display(kind: TileType) -> bool {
    matches!(
        kind,
        TileType::Jukebox
            | TileType::Campfire
            | TileType::FlowerPot
            | TileType::Lectern
            | TileType::Noteblock
            | TileType::ItemFrame
    )
}

impl Tile for HolderTile {
    fn tile_type(&self) -> TileType {
        self.kind
    }
    fn network_id(&self) -> &'static str {
        match self.kind {
            TileType::Jukebox => "Jukebox",
            TileType::Campfire => "Campfire",
            TileType::FlowerPot => "FlowerPot",
            TileType::Lectern => "Lectern",
            TileType::ItemFrame if self.glow => "GlowItemFrame",
            TileType::ItemFrame => "ItemFrame",
            _ => "Music",
        }
    }
    fn inventory(&self) -> Option<&dyn Inventory> {
        (self.inventory.size() > 0).then_some(&self.inventory as &dyn Inventory)
    }
    fn inventory_mut(&mut self) -> Option<&mut dyn Inventory> {
        if self.inventory.size() > 0 {
            Some(&mut self.inventory)
        } else {
            None
        }
    }
    /// Feu de camp allumé : chaque aliment cuit, et saute du feu au bout de 30 secondes.
    fn tick(&mut self, _ctx: &mut dyn super::TileContext) -> bool {
        if self.kind != TileType::Campfire || !self.lit {
            return false;
        }
        let mut changed = false;
        for slot in 0..4 {
            let Some(item) = self.inventory.get_item(slot).filter(|s| !s.is_empty()) else {
                self.times[slot] = 0;
                continue;
            };
            self.times[slot] += 1;
            if self.times[slot] >= CAMPFIRE_COOK {
                self.times[slot] = 0;
                self.inventory.set_item(slot, ItemStack::EMPTY);
                self.cooked.push(item);
                changed = true;
            }
        }
        changed
    }
    fn as_holder_mut(&mut self) -> Option<&mut HolderTile> {
        Some(self)
    }
    fn take_cooked(&mut self) -> Vec<ItemStack> {
        std::mem::take(&mut self.cooked)
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        let mut out = vec![
            ("BasaltNumber", Tag::Int(self.number)),
            ("BasaltLit", Tag::Byte(self.lit as i8)),
            ("BasaltGlow", Tag::Byte(self.glow as i8)),
        ];
        if self.kind == TileType::Campfire {
            out.push((
                "BasaltTimes",
                Tag::list_of(self.times.iter().map(|t| Tag::Int(*t as i32)).collect()),
            ));
        }
        if !self.shown.is_empty() {
            out.push(("BasaltShown", Tag::Compound(self.shown.clone())));
        }
        out
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        match key {
            "BasaltNumber" => self.number = value.as_i64().unwrap_or(0).clamp(0, 10_000) as i32,
            "BasaltLit" => self.lit = value.as_i64().unwrap_or(1) != 0,
            "BasaltGlow" => self.glow = value.as_i64().unwrap_or(0) != 0,
            "BasaltTimes" => {
                if let Some(list) = value.as_list() {
                    for (i, t) in list.iter().take(4).enumerate() {
                        self.times[i] =
                            t.as_i64().unwrap_or(0).clamp(0, CAMPFIRE_COOK as i64) as u32;
                    }
                }
            }
            "BasaltShown" => {
                if let Tag::Compound(fields) = value {
                    self.shown = fields.iter().take(16).cloned().collect();
                }
            }
            _ => {}
        }
    }
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        let mut fields: Vec<(String, Tag)> = vec![
            ("id".into(), Tag::string(self.network_id())),
            ("x".into(), Tag::Int(pos.0)),
            ("y".into(), Tag::Int(pos.1)),
            ("z".into(), Tag::Int(pos.2)),
            ("isMovable".into(), Tag::Byte(1)),
        ];
        match self.kind {
            TileType::Noteblock => fields.push(("note".into(), Tag::Byte(self.number as i8))),
            TileType::Campfire => {
                for (i, t) in self.times.iter().enumerate() {
                    fields.push((format!("ItemTime{}", i + 1), Tag::Int(*t as i32)));
                }
            }
            TileType::Lectern => fields.push(("page".into(), Tag::Int(self.number))),
            TileType::ItemFrame if !self.shown.is_empty() => {
                fields.push(("ItemRotation".into(), Tag::Float(self.number as f32 * 45.0)));
                fields.push(("ItemDropChance".into(), Tag::Float(1.0)));
            }
            _ => {}
        }
        fields.extend(self.shown.iter().cloned());
        Some(Tag::Compound(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoNames;
    impl super::super::TileContext for NoNames {
        fn name_of(&self, _id: i16) -> Option<String> {
            None
        }
        fn id_of(&self, _name: &str) -> Option<i16> {
            None
        }
        fn next_net_id(&mut self) -> i32 {
            1
        }
    }

    #[test]
    fn a_campfire_cooks_four_things_in_thirty_seconds_while_lit() {
        let mut fire = HolderTile::new(TileType::Campfire);
        fire.inventory_mut()
            .unwrap()
            .set_item(0, ItemStack::new(3, 1, 1));
        fire.inventory_mut()
            .unwrap()
            .set_item(2, ItemStack::new(4, 1, 2));
        for _ in 0..CAMPFIRE_COOK - 1 {
            fire.tick(&mut NoNames);
        }
        assert!(fire.take_cooked().is_empty());
        fire.lit = false;
        fire.tick(&mut NoNames);
        assert!(fire.take_cooked().is_empty(), "éteint, rien ne cuit");
        fire.lit = true;
        assert!(fire.tick(&mut NoNames));
        assert_eq!(
            fire.take_cooked().iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![3, 4]
        );
        assert!(fire.inventory().unwrap().contents().is_empty());
        assert!(holds_display(TileType::Campfire) && !holds_display(TileType::Chest));
    }
}
