//! `PlayerWindows` : tous les inventaires d'un joueur (sac, curseur, armure, seconde main,
//! grille de fabrication) et l'application des demandes du jeu sur cet ensemble.

use super::base_inventory::BaseInventory;
use super::containers::{
    ArmorInventory, CraftingGrid, CraftingResultInventory, PlayerCursorInventory,
    PlayerOffHandInventory,
};
use super::inventory::Inventory;
use super::player_inventory::{HeldSlot, PlayerInventory};
use super::transaction::{Action, Target};
use crate::item::{ItemStack, MAX_STACK};

/// Cases du coffre de l'Ender
pub const ENDER_SLOTS: usize = 27;

#[derive(Debug, Clone)]
pub struct PlayerWindows {
    pub main: PlayerInventory,
    pub cursor: PlayerCursorInventory,
    pub armor: ArmorInventory,
    pub offhand: PlayerOffHandInventory,
    /// Objet créé par la demande en cours (vidé à la fin de chaque demande)
    pub created: CraftingResultInventory,
    /// Grille de fabrication (inventaire ou établi)
    pub craft: CraftingGrid,
    /// Emplacement de la barre tenu en main
    pub selected: u8,
    /// Fenêtre ouverte chez le joueur (0 : aucune)
    pub open_window: u8,
    /// Copie de l'inventaire du bloc ouvert (coffre, four) ; le serveur la recopie depuis et
    /// vers le bloc autour de chaque demande du jeu
    pub block: BaseInventory,
    /// Position du bloc ouvert
    pub block_pos: Option<(i32, i32, i32)>,
    /// Le bloc ouvert est un coffre de l'Ender : sa vue est `ender`, l'inventaire du joueur
    pub ender_open: bool,
    /// Coffre de l'Ender du joueur : 27 cases, les mêmes dans tous les coffres de l'Ender
    pub ender: Vec<ItemStack>,
    /// Monture dont l'inventaire est ouvert (selle, armure ou tapis, coffre) : il prend la
    /// place de celui d'un bloc
    pub block_mob: Option<i64>,
    /// Monture ouverte sans selle (lama) : sa seule case d'équipement, le tapis, est la
    /// case 0 pour le jeu et la case 1 de son inventaire
    pub block_mob_carpet: bool,
    /// Wagonnet à coffre ou à entonnoir ouvert : son contenu prend la place de celui d'un bloc
    pub block_cart: Option<i64>,
    /// Le sac que vise la demande en cours, et son contenu (le temps de la demande)
    pub bundle_id: Option<u32>,
    pub bundle: BaseInventory,
    /// Villageois avec qui le joueur est en train d'échanger
    pub trade_mob: Option<i64>,
    /// Le bloc ouvert est un four (ingrédient, combustible, résultat)
    pub block_is_furnace: bool,
    /// Le bloc ouvert est un alambic (ingrédient, trois flacons, poudre de blaze)
    pub block_is_brewing: bool,
    /// Le bloc ouvert est un crafter (le jeu nomme sa grille à part)
    pub block_is_crafter: bool,
    /// Inventaire créé par un plugin, ouvert à la place de celui d'un bloc
    pub menu: Option<String>,
    /// Les faux coffres montrés au joueur pour afficher cet inventaire
    pub menu_blocks: Vec<(i32, i32, i32)>,
    /// Inventaire de plugin à ouvrir, et le tick où l'ouvrir
    pub menu_due: Option<(String, u64)>,
    /// Le vrai coffre dont le couvercle s'ouvre pendant que l'inventaire de plugin est ouvert
    pub menu_lid: Option<(i32, i32, i32)>,
    /// Case d'où vient l'objet tenu à la souris (pour l'y remettre si son lâcher est annulé)
    pub cursor_from: Option<(Target, usize)>,
    next_net_id: i32,
}

impl Default for PlayerWindows {
    /// Inventaires vides.
    fn default() -> PlayerWindows {
        PlayerWindows::new()
    }
}

impl PlayerWindows {
    /// Inventaires d'un joueur qui arrive : principal, curseur, armure, fabrication, main gauche.
    pub fn new() -> PlayerWindows {
        PlayerWindows {
            main: PlayerInventory::new(),
            cursor: PlayerCursorInventory::new(),
            armor: ArmorInventory::new(),
            offhand: PlayerOffHandInventory::new(),
            created: CraftingResultInventory::new(),
            craft: CraftingGrid::new(),
            selected: 0,
            open_window: 0,
            block: BaseInventory::new("bloc", 0),
            block_pos: None,
            ender_open: false,
            ender: vec![ItemStack::EMPTY; ENDER_SLOTS],
            block_mob: None,
            block_mob_carpet: false,
            block_cart: None,
            bundle_id: None,
            bundle: BaseInventory::new("sac", 0),
            trade_mob: None,
            block_is_furnace: false,
            block_is_brewing: false,
            block_is_crafter: false,
            menu: None,
            menu_blocks: Vec::new(),
            menu_due: None,
            menu_lid: None,
            cursor_from: None,
            next_net_id: 1,
        }
    }

    /// Identifiant réseau pour une pile d'objets créée par le serveur.
    pub fn fresh_net_id(&mut self) -> i32 {
        let id = self.next_net_id;
        self.next_net_id = if id >= i32::MAX - 1 { 1 } else { id + 1 };
        id
    }

    /// Inventaire désigné par une demande du jeu.
    pub fn inventory(&self, target: Target) -> Option<&dyn Inventory> {
        match target {
            Target::Player => Some(&self.main),
            Target::Cursor => Some(&self.cursor),
            Target::Armor => Some(&self.armor),
            Target::Offhand => Some(&self.offhand),
            Target::Created => Some(&self.created),
            Target::Craft => Some(&self.craft),
            Target::Bundle if self.bundle_id.is_some() => Some(&self.bundle),
            Target::Bundle => None,
            Target::Block
                if self.block_pos.is_some()
                    || self.block_mob.is_some()
                    || self.block_cart.is_some()
                    || self.menu.is_some() =>
            {
                Some(&self.block)
            }
            Target::Block => None,
        }
    }

    /// Inventaire désigné par le client dans une demande.
    pub fn inventory_mut(&mut self, target: Target) -> Option<&mut dyn Inventory> {
        match target {
            Target::Player => Some(&mut self.main),
            Target::Cursor => Some(&mut self.cursor),
            Target::Armor => Some(&mut self.armor),
            Target::Offhand => Some(&mut self.offhand),
            Target::Created => Some(&mut self.created),
            Target::Craft => Some(&mut self.craft),
            Target::Bundle if self.bundle_id.is_some() => Some(&mut self.bundle),
            Target::Bundle => None,
            Target::Block
                if self.block_pos.is_some()
                    || self.block_mob.is_some()
                    || self.block_cart.is_some()
                    || self.menu.is_some() =>
            {
                Some(&mut self.block)
            }
            Target::Block => None,
        }
    }

    /// Pile à cet emplacement.
    pub fn get(&self, at: (Target, usize)) -> Option<ItemStack> {
        self.inventory(at.0)?.get_item(at.1)
    }

    /// Pose une pile ; faux si l'emplacement la refuse.
    fn set(&mut self, at: (Target, usize), stack: ItemStack) -> bool {
        // On ne dépose rien dans la case « résultat » d'un four : on ne peut qu'y prendre
        if at == (Target::Block, 2) && self.block_is_furnace && !stack.is_empty() {
            let current = self.block.slots.get(2).copied().unwrap_or(ItemStack::EMPTY);
            if current.is_empty() || stack.id != current.id || stack.count > current.count {
                return false;
            }
        }
        match self.inventory_mut(at.0) {
            Some(inv) => inv.set_item(at.1, stack),
            None => false,
        }
    }

    /// Ajoute des objets au sac. Renvoie ce qui n'a pas pu entrer.
    pub fn add(&mut self, id: i16, count: u32) -> u32 {
        self.add_kind(ItemStack::new(id, 0, 0), count)
    }

    /// Idem avec la variante et l'usure de l'objet (portées par `kind`).
    pub fn add_kind(&mut self, kind: ItemStack, count: u32) -> u32 {
        let mut next = self.next_net_id;
        let left = self.main.add_kind(kind, count, &mut || {
            let id = next;
            next = if next >= i32::MAX - 1 { 1 } else { next + 1 };
            id
        });
        self.next_net_id = next;
        left
    }

    /// Remet un objet sauvegardé à sa place dans le sac (ou ailleurs dans le sac si la place est prise).
    pub fn restore(&mut self, slot: usize, id: i16, count: u8) {
        self.restore_kind(slot, ItemStack::new(id, count, 0));
    }

    /// Pose une pièce d'armure (0 casque, 1 plastron, 2 jambières, 3 bottes) ; objet 0 : la
    /// case se vide. Rend ce qui s'y trouvait.
    pub fn set_armor(&mut self, slot: usize, id: i16, label: u32) -> ItemStack {
        let slot = slot.min(3);
        let old = self.armor.slots[slot];
        let stack = if id == 0 {
            ItemStack::EMPTY
        } else {
            let net_id = self.fresh_net_id();
            ItemStack {
                count: 1,
                net_id,
                label,
                ..ItemStack::new(id, 0, 0)
            }
        };
        self.armor.set_item(slot, stack);
        old
    }

    /// Remplace l'objet tenu en main (la case choisie de la barre) ; quantité 0 : main vide.
    pub fn set_held(&mut self, id: i16, count: u8) {
        let slot = (self.selected as usize).min(8);
        let stack = if count == 0 || id == 0 {
            ItemStack::EMPTY
        } else {
            let net_id = self.fresh_net_id();
            ItemStack {
                count: count.min(MAX_STACK),
                net_id,
                ..ItemStack::new(id, 0, 0)
            }
        };
        self.main.set_item(slot, stack);
    }

    /// Idem avec la variante et l'usure de l'objet.
    pub fn restore_kind(&mut self, slot: usize, stack: ItemStack) {
        let count = stack.count.min(MAX_STACK);
        if count == 0 {
            return;
        }
        if slot < self.main.size() && self.main.slots[slot].is_empty() {
            let net_id = self.fresh_net_id();
            self.main.set_item(
                slot,
                ItemStack {
                    count,
                    net_id,
                    ..stack
                },
            );
        } else {
            self.add_kind(stack, count as u32);
        }
    }

    /// Remet un objet sauvegardé dans l'armure ou la seconde main. Si la place est prise (ou
    /// le numéro invalide), l'objet va dans le sac, pour ne jamais être perdu.
    pub fn restore_worn(&mut self, container: &str, slot: usize, id: i16, count: u8) {
        self.restore_worn_kind(container, slot, ItemStack::new(id, count, 0));
    }

    /// Idem avec la variante et l'usure de l'objet.
    pub fn restore_worn_kind(&mut self, container: &str, slot: usize, stack: ItemStack) {
        let count = stack.count.min(MAX_STACK);
        if count == 0 {
            return;
        }
        let free = |inv: &dyn Inventory| inv.get_item(slot).map(|s| s.is_empty()).unwrap_or(false);
        let placed = match container {
            "armor" if slot < self.armor.size() && free(&self.armor) => {
                let net_id = self.fresh_net_id();
                self.armor.set_item(
                    slot,
                    ItemStack {
                        count,
                        net_id,
                        ..stack
                    },
                )
            }
            "offhand" if slot < self.offhand.size() && free(&self.offhand) => {
                let net_id = self.fresh_net_id();
                self.offhand.set_item(
                    slot,
                    ItemStack {
                        count,
                        net_id,
                        ..stack
                    },
                )
            }
            // (le coffre de l'Ender : ses numéros de pile sont donnés à l'ouverture)
            "ender" if slot < self.ender.len() && self.ender[slot].is_empty() => {
                self.ender[slot] = ItemStack {
                    count,
                    net_id: 0,
                    ..stack
                };
                true
            }
            _ => false,
        };
        if !placed {
            self.add_kind(stack, count as u32);
        }
    }

    /// Place un objet tout neuf dans l'emplacement de création (menu créatif, fabrication).
    pub fn create(&mut self, id: i16, count: u8) {
        self.create_kind(id, 0, count);
    }

    /// Idem avec la variante de l'objet (la couleur d'un lit pris au menu créatif).
    pub fn create_kind(&mut self, id: i16, meta: u16, count: u8) {
        let net_id = self.fresh_net_id();
        self.created.set_item(
            0,
            ItemStack {
                id,
                count: count.min(MAX_STACK).min(crate::item::max_stack_of(id)),
                net_id,
                meta,
                damage: 0,
                ench: Default::default(),
                label: 0,
            },
        );
    }

    /// Donne ses enchantements à l'objet qui vient d'être créé.
    pub fn enchant_created(&mut self, ench: crate::item::Ench) {
        let stack = self.created.slots()[0];
        if !stack.is_empty() {
            self.created.set_item(0, ItemStack { ench, ..stack });
        }
    }

    /// Place dans l'emplacement de création un objet complet (variante, usure, enchantements) :
    /// le résultat d'un atelier.
    pub fn create_stack(&mut self, stack: ItemStack) {
        let net_id = self.fresh_net_id();
        self.created.set_item(
            0,
            ItemStack {
                net_id,
                count: stack.count.min(MAX_STACK),
                ..stack
            },
        );
    }

    /// Jette ce qui reste dans l'emplacement de création.
    pub fn clear_created(&mut self) {
        self.created.clear_all();
    }

    /// Objet tenu en main.
    pub fn held(&self) -> ItemStack {
        self.main.item_in_hand(HeldSlot(self.selected))
    }

    /// Échange un exemplaire de l'objet tenu contre un autre (seau rempli ou vidé). Une pile
    /// de plusieurs objets garde le reste en main ; le nouvel objet va dans le sac.
    pub fn replace_held(&mut self, id: i16) {
        let slot = (self.selected as usize).min(8);
        if self.held().count <= 1 {
            let net_id = self.fresh_net_id();
            self.main.set_item(slot, ItemStack::new(id, 1, net_id));
        } else {
            self.consume_held();
            self.add(id, 1);
        }
    }

    /// Retire un objet de la pile tenue en main (bloc posé). Faux si la main est vide.
    pub fn consume_held(&mut self) -> bool {
        self.main.consume_in_hand(HeldSlot(self.selected))
    }

    /// Retire un objet de la pile de la seconde main (bloc posé de cette main). Faux si elle
    /// est vide.
    pub fn consume_offhand(&mut self) -> bool {
        let stack = self.offhand.get_item(0).unwrap_or(ItemStack::EMPTY);
        if stack.count == 0 {
            return false;
        }
        let left = if stack.count == 1 {
            ItemStack::EMPTY
        } else {
            ItemStack {
                count: stack.count - 1,
                ..stack
            }
        };
        self.offhand.set_item(0, left)
    }

    /// Remet à sa case un objet dont le lâcher a été annulé (par un plugin) : dans la case
    /// d'où il a été jeté, ajouté à ce qui y reste ; jeté depuis la souris, dans la case d'où
    /// la souris l'avait pris. Ce qui n'y tient pas (case prise entre-temps par un autre objet,
    /// ou fermée) va dans le sac, comme avant.
    pub fn put_back(&mut self, from: (Target, usize), stack: ItemStack) {
        if stack.is_empty() {
            return;
        }
        let at = if from.0 == Target::Cursor {
            self.cursor_from.unwrap_or(from)
        } else {
            from
        };
        let mut left = stack.count;
        if let (Some(cur), Some(room)) = (self.get(at), self.inventory(at.0).map(|i| i.max_stack()))
        {
            let max = room.min(crate::item::max_stack_of(stack.id));
            if cur.is_empty() {
                let count = left.min(max);
                let net_id = self.fresh_net_id();
                if count > 0
                    && self.set(
                        at,
                        ItemStack {
                            count,
                            net_id,
                            ..stack
                        },
                    )
                {
                    left -= count;
                }
            } else if cur.same_kind(&stack) && cur.count < max {
                let moved = left.min(max - cur.count);
                if self.set(
                    at,
                    ItemStack {
                        count: cur.count + moved,
                        ..cur
                    },
                ) {
                    left -= moved;
                }
            }
        }
        if left > 0 {
            self.add_kind(stack, left as u32);
        }
    }

    /// Applique une action demandée par le jeu. Renvoie les emplacements modifiés,
    /// ou None si l'action est impossible (rien n'est alors changé).
    pub fn apply(&mut self, action: Action) -> Option<Vec<(Target, usize)>> {
        // La souris prend un objet : on retient d'où il vient
        let origin = |s: (Target, usize)| {
            (!matches!(s.0, Target::Cursor | Target::Created | Target::Bundle)).then_some(s)
        };
        match action {
            Action::Move { to, from, .. } if to.0 == Target::Cursor && from.0 != Target::Cursor => {
                if self.get(to).is_some_and(|c| c.is_empty()) {
                    self.cursor_from = origin(from);
                }
            }
            Action::Swap { a, b } if a.0 == Target::Cursor || b.0 == Target::Cursor => {
                let other = if a.0 == Target::Cursor { b } else { a };
                self.cursor_from = origin(other);
            }
            _ => {}
        }
        match action {
            Action::Move { count, from, to } => {
                if count == 0 || from == to {
                    return None;
                }
                let src = self.get(from)?;
                let dst = self.get(to)?;
                if src.count < count {
                    return None;
                }
                let max = self.inventory(to.0)?.max_stack();
                let max = max.min(crate::item::max_stack_of(src.id));
                if !dst.is_empty()
                    && (!dst.same_kind(&src) || dst.count as u16 + count as u16 > max as u16)
                {
                    return None;
                }
                let moved_all = src.count == count;
                let new_dst = if dst.is_empty() {
                    // Une pile déplacée en entier garde son numéro ; une pile coupée en reçoit un nouveau
                    let net_id = if moved_all {
                        src.net_id
                    } else {
                        self.fresh_net_id()
                    };
                    ItemStack {
                        count,
                        net_id,
                        ..src
                    }
                } else {
                    ItemStack {
                        count: dst.count + count,
                        ..dst
                    }
                };
                // L'inventaire d'arrivée a le dernier mot (règles propres : four, armure…)
                if !self.set(to, new_dst) {
                    return None;
                }
                self.set(
                    from,
                    ItemStack {
                        count: src.count - count,
                        ..src
                    },
                );
                Some(vec![from, to])
            }
            Action::Swap { a, b } => {
                if a == b {
                    return None;
                }
                let (sa, sb) = (self.get(a)?, self.get(b)?);
                if !self.set(a, sb) {
                    return None;
                }
                if !self.set(b, sa) {
                    self.set(a, sa);
                    return None;
                }
                Some(vec![a, b])
            }
            Action::Remove { count, from } => {
                let src = self.get(from)?;
                if count == 0 || src.count < count {
                    return None;
                }
                self.set(
                    from,
                    ItemStack {
                        count: src.count - count,
                        ..src
                    },
                );
                Some(vec![from])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lâcher annulé : l'objet revient dans sa case, pas dans la première case libre.
    #[test]
    fn cancelled_drop_goes_back_to_its_slot() {
        let mut inv = PlayerWindows::new();
        // Touche Q sur la case 5 : toute la pile jetée, les cases 0 à 4 libres
        inv.main.set_item(5, ItemStack::new(1, 10, 7));
        inv.apply(Action::Remove {
            count: 10,
            from: (Target::Player, 5),
        })
        .unwrap();
        inv.put_back((Target::Player, 5), ItemStack::new(1, 10, 0));
        assert!(inv.main.slots[0].is_empty());
        assert_eq!((inv.main.slots[5].id, inv.main.slots[5].count), (1, 10));
        // Une partie jetée : elle rejoint ce qui reste dans la case
        inv.apply(Action::Remove {
            count: 3,
            from: (Target::Player, 5),
        })
        .unwrap();
        inv.put_back((Target::Player, 5), ItemStack::new(1, 3, 0));
        assert_eq!(inv.main.slots[5].count, 10);
        assert!(inv.main.slots[0].is_empty());
        // Glissé hors de l'inventaire : pris à la souris depuis la case 20, jeté depuis la souris
        inv.main.set_item(20, ItemStack::new(2, 4, 9));
        inv.apply(Action::Move {
            count: 4,
            from: (Target::Player, 20),
            to: (Target::Cursor, 0),
        })
        .unwrap();
        assert_eq!(inv.cursor_from, Some((Target::Player, 20)));
        inv.apply(Action::Remove {
            count: 4,
            from: (Target::Cursor, 0),
        })
        .unwrap();
        inv.put_back((Target::Cursor, 0), ItemStack::new(2, 4, 0));
        assert!(inv.cursor.slots[0].is_empty());
        assert_eq!((inv.main.slots[20].id, inv.main.slots[20].count), (2, 4));
        assert!(inv.main.slots[0].is_empty());
        // Case prise entre-temps par un autre objet : le sac, comme avant
        inv.put_back((Target::Player, 20), ItemStack::new(3, 1, 0));
        assert_eq!(inv.main.slots[0].id, 3);
    }

    /// Deux lits de couleurs différentes ne se mélangent pas ; un outil usé reste seul.
    #[test]
    fn variants_and_worn_tools_keep_to_themselves() {
        let mut inv = PlayerWindows::new();
        let red = ItemStack {
            id: 700,
            count: 0,
            net_id: 0,
            meta: 14,
            damage: 0,
            ench: Default::default(),
            label: 0,
        };
        let blue = ItemStack { meta: 11, ..red };
        assert_eq!(inv.add_kind(red, 1), 0);
        assert_eq!(inv.add_kind(blue, 1), 0);
        let filled: Vec<ItemStack> = inv
            .main
            .slots
            .iter()
            .copied()
            .filter(|s| !s.is_empty())
            .collect();
        assert_eq!(
            filled.iter().map(|s| (s.meta, s.count)).collect::<Vec<_>>(),
            vec![(14, 1), (11, 1)]
        );
        // Le même objet sans variante s'empile toujours
        assert_eq!(inv.add(5, 10), 0);
        assert_eq!(inv.add(5, 10), 0);
        assert_eq!(
            inv.main
                .slots
                .iter()
                .filter(|s| s.id == 5)
                .map(|s| s.count)
                .collect::<Vec<_>>(),
            vec![20]
        );
    }

    #[test]
    fn worn_items_come_back_on_the_player() {
        let mut w = PlayerWindows::new();
        w.restore_worn("armor", 1, 300, 1);
        w.restore_worn("offhand", 0, 355, 1);
        assert_eq!(w.armor.get_item(1).map(|s| s.id), Some(300));
        assert_eq!(w.offhand.get_item(0).map(|s| s.id), Some(355));
        // Place déjà prise ou numéro invalide : l'objet va dans le sac, il n'est pas perdu
        w.restore_worn("armor", 1, 301, 1);
        w.restore_worn("armor", 9, 302, 1);
        w.restore_worn("autre", 0, 303, 1);
        let in_bag: Vec<i16> = w
            .main
            .slots
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.id)
            .collect();
        assert_eq!(in_bag, vec![301, 302, 303]);
    }
}
