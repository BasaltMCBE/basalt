//! Passages d'un objet à l'enclume.
//!
//! Chaque travail à l'enclume alourdit le suivant : un objet déjà passé `n` fois coûte
//! `2^n - 1` niveaux de plus (« RepairCost » du jeu). Ce compte est rangé dans trois bits de la
//! variante des objets qui s'usent (outils, armes, armures : leur variante ne sert à rien
//! d'autre, sinon à l'ornement d'une armure ou à la bannière d'un bouclier, qui occupent
//! d'autres bits). Il suit donc l'objet partout où sa variante est déjà gardée.

use super::ItemStack;

/// Les trois bits de la variante qui portent le compte.
pub const MASK: u16 = 0x1c00;
const SHIFT: u16 = 10;

/// Cet objet garde-t-il un compte de passages ? (ceux qui s'usent)
fn counted(id: i16) -> bool {
    super::max_durability_of(id) > 0
}

/// Nombre de passages déjà faits (0 à 7).
pub fn uses(stack: &ItemStack) -> u8 {
    if counted(stack.id) {
        ((stack.meta & MASK) >> SHIFT) as u8
    } else {
        0
    }
}

/// Le même objet après `uses` passages (7 au plus).
pub fn with_uses(stack: ItemStack, uses: u8) -> ItemStack {
    if counted(stack.id) {
        ItemStack {
            meta: (stack.meta & !MASK) | ((uses.min(7) as u16) << SHIFT),
            ..stack
        }
    } else {
        stack
    }
}

/// Niveaux en plus pour un objet déjà passé `uses` fois.
pub fn penalty(uses: u8) -> u32 {
    (1u32 << uses.min(7)) - 1
}

/// La variante à annoncer au jeu, et son « RepairCost » : le compte n'est pas une variante.
pub fn wire(id: i16, meta: u16) -> (u16, u32) {
    if counted(id) && meta & MASK != 0 {
        (meta & !MASK, penalty(((meta & MASK) >> SHIFT) as u8))
    } else {
        (meta, 0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_penalty_doubles_with_each_use() {
        assert_eq!(
            (
                super::penalty(0),
                super::penalty(1),
                super::penalty(2),
                super::penalty(5)
            ),
            (0, 1, 3, 31)
        );
        // (un objet qui ne s'use pas ne compte rien : sa variante reste intacte)
        let plain = super::super::ItemStack {
            meta: 14,
            ..super::super::ItemStack::new(1, 1, 0)
        };
        assert_eq!(
            (
                super::uses(&plain),
                super::with_uses(plain, 3).meta,
                super::wire(1, 14)
            ),
            (0, 14, (14, 0))
        );
    }
}
