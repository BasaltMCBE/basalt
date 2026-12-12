//! Gabarit « durable » : un objet qui s'use et finit par casser (l'équivalent de `Durable`
//! dans PocketMine, dont héritent les outils et les armures).
//!
//! Deux choses décrivent l'usure d'un objet, toutes deux dans le trait `Item` :
//!
//! - `max_durability()` : le nombre d'utilisations avant de casser (0 : ne s'use pas) ;
//! - `wear(usage)` : ce que coûte un usage. Une pioche s'use d'un cran en minant et de deux
//!   en frappant ; une épée, l'inverse.
//!
//! L'usure elle-même est portée par la pile (`ItemStack::damage`), pas par l'objet : deux
//! pioches en fer sont le même objet, usées différemment. `apply_wear` fait le calcul ; le
//! serveur (`server/survival.rs`) l'appelle quand un bloc casse ou qu'un coup porte, sans
//! rien savoir des outils.
//!
//! Rendre un objet durable : redéfinir `max_durability()` et `wear()` dans son `impl Item`.

use super::item::Item;
use super::stack::ItemStack;

/// Ce qu'on vient de faire avec l'objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usage {
    /// Un bloc a été cassé avec
    Mine,
    /// Un coup a été porté avec
    Strike,
}

/// Use la pile d'un usage. Renvoie vrai si l'objet vient de casser (la pile est alors vide).
/// Sans effet sur un objet qui ne s'use pas.
pub fn apply_wear(stack: &mut ItemStack, item: &dyn Item, usage: Usage) -> bool {
    let max = item.max_durability().min(u16::MAX as u32) as u16;
    let cost = item.wear(usage);
    if stack.is_empty() || max == 0 || cost == 0 || crate::item::label::unbreakable(stack.label) {
        return false;
    }
    stack.damage = stack.damage.saturating_add(cost);
    if stack.damage >= max {
        *stack = ItemStack::EMPTY;
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::VanillaItems;

    #[test]
    fn tools_wear_out_and_break() {
        let pickaxe = VanillaItems::get("wooden_pickaxe");
        let sword = VanillaItems::get("iron_sword");
        // Une pioche : un cran en minant, deux en frappant ; une épée, l'inverse
        assert_eq!(
            (pickaxe.wear(Usage::Mine), pickaxe.wear(Usage::Strike)),
            (1, 2)
        );
        assert_eq!((sword.wear(Usage::Mine), sword.wear(Usage::Strike)), (2, 1));
        // 59 utilisations pour une pioche en bois, puis elle casse
        let mut stack = ItemStack::new(1, 1, 0);
        for _ in 0..58 {
            assert!(!apply_wear(&mut stack, pickaxe.as_ref(), Usage::Mine));
        }
        assert_eq!(stack.damage, 58);
        assert!(apply_wear(&mut stack, pickaxe.as_ref(), Usage::Mine));
        assert!(stack.is_empty());
        // Un objet ordinaire ne s'use pas
        let mut bread = ItemStack::new(2, 3, 0);
        assert!(!apply_wear(
            &mut bread,
            VanillaItems::get("bread").as_ref(),
            Usage::Strike
        ));
        assert_eq!((bread.count, bread.damage), (3, 0));
    }

    #[test]
    fn bows_and_other_gear_wear_out_too() {
        // Arc, arbalète, canne à pêche… ne sont ni des outils ni des armures, mais s'usent
        // d'un cran par usage, comme dans le jeu
        for (name, max) in [
            ("bow", 385),
            ("minecraft:crossbow", 464),
            ("fishing_rod", 384),
            ("flint_and_steel", 65),
        ] {
            let item = VanillaItems::get(name);
            assert_eq!(item.max_durability(), max, "{name}");
            let mut stack = ItemStack::new(1, 1, 0);
            assert!(!apply_wear(&mut stack, item.as_ref(), Usage::Strike));
            assert!(!apply_wear(&mut stack, item.as_ref(), Usage::Mine));
            assert_eq!(stack.damage, 2, "{name}");
        }
        // Un arc à un cran de casser casse au tir suivant
        let bow = VanillaItems::get("bow");
        let mut stack = ItemStack::new(1, 1, 0);
        stack.damage = 384;
        assert!(apply_wear(&mut stack, bow.as_ref(), Usage::Strike));
        assert!(stack.is_empty());
    }
}

#[cfg(test)]
mod unbreakable_tests {
    use super::*;
    use crate::item::VanillaItems;

    #[test]
    fn an_unbreakable_item_never_wears() {
        let pickaxe = VanillaItems::get("wooden_pickaxe");
        let mut stack = ItemStack::new(1, 1, 0);
        stack.label = crate::item::label::with_unbreakable(0, true);
        for _ in 0..200 {
            assert!(!apply_wear(&mut stack, pickaxe.as_ref(), Usage::Mine));
        }
        assert_eq!(stack.damage, 0);
        // (la marque reste quand une autre donnée change, et ne se voit pas)
        let dyed = crate::item::label::with_color(stack.label, 0xff0000);
        assert!(crate::item::label::unbreakable(dyed));
        assert!(
            crate::item::label::shown_lore(&crate::item::label::get(dyed).unwrap().1).is_empty()
        );
        // De nouveau cassable : il s'use
        stack.label = crate::item::label::with_unbreakable(stack.label, false);
        apply_wear(&mut stack, pickaxe.as_ref(), Usage::Mine);
        assert_eq!(stack.damage, 1);
    }
}
