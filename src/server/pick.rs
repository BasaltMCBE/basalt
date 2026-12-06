//! « Choisir le bloc » (clic molette, ou appui long sur mobile) : BlockPickRequest.
//!
//! Le jeu envoie la position du bloc visé, s'il veut aussi ses données (Ctrl + clic molette) et
//! la case de la barre tenue. Comme dans le jeu (et PowerNukkitX) :
//! - l'objet déjà dans la barre est simplement pris en main ;
//! - s'il est dans le sac, il passe dans une case vide de la barre (la case tenue d'abord), ou
//!   s'échange avec l'objet tenu ;
//! - sinon, en créatif seulement, un exemplaire est créé dans cette case ; barre pleine, l'objet
//!   tenu part dans le sac.

use super::*;

/// BlockPickRequest.
pub(super) const ID_BLOCK_PICK_REQUEST: u32 = 34;

/// Position du bloc et case tenue, lues dans BlockPickRequest.
pub(super) fn read_block_pick(body: &[u8]) -> Option<((i32, i32, i32), u8)> {
    let mut pos = 0;
    let x = bedrock::read_vari32(body, &mut pos)?;
    let y = bedrock::read_vari32(body, &mut pos)?;
    let z = bedrock::read_vari32(body, &mut pos)?;
    let _with_data = *body.get(pos)?;
    let slot = *body.get(pos + 1)?;
    Some(((x, y, z), slot))
}

/// Où va l'objet choisi : la case de la barre à prendre en main, et ce qu'il faut y faire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pick {
    /// Déjà dans la barre, à cette case
    Select(usize),
    /// Créé (créatif) dans cette case de la barre
    Create(usize),
    /// Tiré du sac (case `from`) vers cette case de la barre, échangé avec ce qui s'y trouve
    Move { from: usize, to: usize },
}

/// Décide où va l'objet `id` ; None : rien à faire (survie sans l'objet).
pub(super) fn plan_pick(
    slots: &[inventory::ItemStack],
    selected: usize,
    id: i16,
    creative: bool,
) -> Option<Pick> {
    const HOTBAR: usize = 9;
    let selected = selected.min(HOTBAR - 1);
    let same = |s: &inventory::ItemStack| !s.is_empty() && s.id == id;
    if same(&slots[selected]) {
        return Some(Pick::Select(selected));
    }
    if let Some(i) = slots.iter().take(HOTBAR).position(same) {
        return Some(Pick::Select(i));
    }
    let empty = if slots[selected].is_empty() {
        Some(selected)
    } else {
        slots.iter().take(HOTBAR).position(|s| s.is_empty())
    };
    let to = empty.unwrap_or(selected);
    match slots.iter().enumerate().skip(HOTBAR).find(|(_, s)| same(s)) {
        Some((from, _)) => Some(Pick::Move { from, to }),
        None if creative => Some(Pick::Create(to)),
        None => None,
    }
}

impl Server {
    pub(super) fn on_block_pick(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some((at, _slot)) = read_block_pick(body) else {
            return;
        };
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        if c.stage != Stage::InGame || c.dead.is_some() || !crate::world::World::in_bounds(at.1) {
            return;
        }
        // (pas plus loin que la portée d'un bras de créatif)
        let (dx, dy, dz) = (
            c.pos.0 - at.0 as f32 - 0.5,
            c.pos.1 - at.1 as f32 - 0.5,
            c.pos.2 - at.2 as f32 - 0.5,
        );
        if dx * dx + dy * dy + dz * dz > 12.0 * 12.0 {
            return;
        }
        let creative = c.mode == GameMode::Creative;
        let state = self.world.get(at.0, at.1, at.2);
        let Some(id) = self.data.as_ref().and_then(|d| d.pick_item_for(state)) else {
            return;
        };
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let selected = c.inv.selected as usize;
        let Some(plan) = plan_pick(&c.inv.main.slots, selected, id, creative) else {
            return;
        };
        let slot = match plan {
            Pick::Select(i) => i,
            Pick::Create(i) => {
                // (l'objet remplacé, barre pleine, va dans le sac ; sac plein aussi : rien
                // n'est fait, plutôt que de perdre l'objet tenu)
                let old = c.inv.main.slots[i];
                if !old.is_empty() {
                    match c.inv.main.slots.iter().skip(9).position(|s| s.is_empty()) {
                        Some(free) => c.inv.main.slots[9 + free] = old,
                        None => return,
                    }
                }
                let net_id = c.inv.fresh_net_id();
                c.inv.main.slots[i] = inventory::ItemStack::new(id, 1, net_id);
                c.inv_touched = true;
                i
            }
            Pick::Move { from, to } => {
                c.inv.main.slots.swap(from, to);
                c.inv_touched = true;
                to
            }
        };
        if c.inv.selected as usize != slot {
            c.eating = None;
        }
        c.inv.selected = slot as u8;
        if !matches!(plan, Pick::Select(_)) {
            self.send_inventory(addr);
        }
        self.send(
            addr,
            bedrock::ID_PLAYER_HOTBAR,
            &bedrock::player_hotbar(slot as u32),
        );
        self.show_held(addr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bag(items: &[(usize, i16)]) -> Vec<inventory::ItemStack> {
        let mut slots = vec![inventory::ItemStack::EMPTY; 36];
        for (i, id) in items {
            slots[*i] = inventory::ItemStack::new(*id, 1, 1);
        }
        slots
    }

    #[test]
    fn an_item_already_in_the_hotbar_is_selected() {
        let slots = bag(&[(0, 7), (4, 9)]);
        assert_eq!(plan_pick(&slots, 0, 9, false), Some(Pick::Select(4)));
        assert_eq!(plan_pick(&slots, 0, 9, true), Some(Pick::Select(4)));
    }

    #[test]
    fn creative_fills_an_empty_slot_or_replaces_the_held_one() {
        // La case tenue est vide : l'objet y va
        assert_eq!(
            plan_pick(&bag(&[(0, 7)]), 2, 9, true),
            Some(Pick::Create(2))
        );
        // Sinon la première case vide
        assert_eq!(
            plan_pick(&bag(&[(0, 7)]), 0, 9, true),
            Some(Pick::Create(1))
        );
        // Barre pleine : l'objet tenu est remplacé
        let full: Vec<(usize, i16)> = (0..9).map(|i| (i, 7)).collect();
        assert_eq!(plan_pick(&bag(&full), 3, 9, true), Some(Pick::Create(3)));
    }

    #[test]
    fn survival_takes_the_item_from_the_bag_only() {
        assert_eq!(plan_pick(&bag(&[(0, 7)]), 0, 9, false), None);
        assert_eq!(
            plan_pick(&bag(&[(0, 7), (20, 9)]), 0, 9, false),
            Some(Pick::Move { from: 20, to: 1 })
        );
        let full: Vec<(usize, i16)> = (0..9).map(|i| (i, 7)).chain([(30, 9)]).collect();
        assert_eq!(
            plan_pick(&bag(&full), 5, 9, false),
            Some(Pick::Move { from: 30, to: 5 })
        );
    }
}
