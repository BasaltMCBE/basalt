//! Ornements d'armure (table de forgeron) : un motif et une matière, portés par la pièce.
//!
//! Une pile d'objets n'a pas de place pour des données libres : l'ornement est rangé dans la
//! variante de la pièce d'armure (`ItemStack::meta`), qui ne sert à rien d'autre pour une
//! armure. Le bit 14 marque un ornement, puis viennent le motif et la matière. Sur le réseau
//! et dans le jeu, c'est le document « Trim » de l'objet (« Pattern », « Material »), et la
//! variante vaut 0.

/// Les motifs du jeu, dans un ordre qui ne doit plus changer (il est enregistré)
pub const PATTERNS: [&str; 18] = [
    "sentry",
    "dune",
    "coast",
    "wild",
    "ward",
    "eye",
    "vex",
    "tide",
    "snout",
    "rib",
    "spire",
    "wayfinder",
    "shaper",
    "silence",
    "raiser",
    "host",
    "flow",
    "bolt",
];
/// Les matières du jeu, dans un ordre qui ne doit plus changer : (nom dans l'ornement, objet)
pub const MATERIALS: [(&str, &str); 11] = [
    ("quartz", "quartz"),
    ("iron", "iron_ingot"),
    ("netherite", "netherite_ingot"),
    ("redstone", "redstone"),
    ("copper", "copper_ingot"),
    ("gold", "gold_ingot"),
    ("emerald", "emerald"),
    ("diamond", "diamond"),
    ("lapis", "lapis_lazuli"),
    ("amethyst", "amethyst_shard"),
    ("resin", "resin_brick"),
];

const MARK: u16 = 0x4000;

/// La variante qui porte cet ornement.
pub fn encode(pattern: usize, material: usize) -> u16 {
    MARK | (((pattern as u16) + 1) << 5) | ((material as u16) + 1)
}

/// L'ornement porté par cette variante : (motif, matière), ou None si ce n'en est pas un.
pub fn decode(meta: u16) -> Option<(&'static str, &'static str)> {
    if meta & MARK == 0 || meta & 0x8000 != 0 {
        return None;
    }
    // (cinq bits : les suivants comptent les passages à l'enclume, voir `item::work`)
    let pattern = (((meta >> 5) & 0x1f) as usize).checked_sub(1)?;
    let material = ((meta & 31) as usize).checked_sub(1)?;
    Some((PATTERNS.get(pattern)?, MATERIALS.get(material)?.0))
}

/// Le motif d'un modèle de forge (« sentry_armor_trim_smithing_template »), nom sans `minecraft:`.
pub fn pattern_of(template: &str) -> Option<usize> {
    let name = template.strip_suffix("_armor_trim_smithing_template")?;
    PATTERNS.iter().position(|p| *p == name)
}

/// La matière que donne cet objet (lingot, gemme…), nom sans `minecraft:`.
pub fn material_of(item: &str) -> Option<usize> {
    MATERIALS.iter().position(|m| m.1 == item)
}

/// Cette pièce reçoit-elle un ornement ? Casque, plastron, jambières, bottes.
pub fn trimmable(item: &str) -> bool {
    ["_helmet", "_chestplate", "_leggings", "_boots"]
        .iter()
        .any(|t| item.ends_with(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_fit_in_the_variant_and_come_back() {
        for p in 0..PATTERNS.len() {
            for m in 0..MATERIALS.len() {
                let meta = encode(p, m);
                assert!(meta <= 32767, "la variante enregistrée va jusqu'à 32767");
                assert_eq!(decode(meta), Some((PATTERNS[p], MATERIALS[m].0)));
            }
        }
        // Les variantes ordinaires (couleur d'un lit, potion) et la variante « n'importe
        // laquelle » du jeu (32767) ne sont pas des ornements
        for meta in [0u16, 1, 15, 42, 0x4000, 32767, 0xffff] {
            assert_eq!(decode(meta), None, "{}", meta);
        }
        assert_eq!(
            (
                pattern_of("sentry_armor_trim_smithing_template"),
                pattern_of("netherite_upgrade_smithing_template")
            ),
            (Some(0), None)
        );
        assert_eq!(
            (material_of("netherite_ingot"), material_of("stick")),
            (Some(2), None)
        );
        assert!(
            trimmable("diamond_helmet")
                && trimmable("turtle_helmet")
                && !trimmable("diamond_pickaxe")
        );
        // Sur le réseau : la variante vaut 0, et l'objet porte le document « Trim »
        let wire = crate::bedrock::item_extra_full(0, 0, None, encode(0, 2));
        assert!(
            wire.windows(4).any(|w| w == b"Trim")
                && wire.windows(6).any(|w| w == b"sentry")
                && wire.windows(9).any(|w| w == b"netherite")
        );
        assert!(crate::bedrock::item_extra_full(0, 0, None, 3).is_empty());
    }
}
