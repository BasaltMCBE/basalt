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
/// Motifs et matières au plus (cinq bits chacun, zéro réservé).
const MAX_PATTERNS: usize = 31;
const MAX_MATERIALS: usize = 31;

/// Motifs et matières ajoutés par les plugins (`server.trims`), à la suite de ceux du jeu.
/// Leur numéro est leur rang d'ajout : un plugin les ajoute toujours dans le même ordre.
pub mod plugin {
    use std::sync::Mutex;

    /// (motif, objet modèle sans `minecraft:`)
    pub(super) static PATTERNS: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
    /// (matière, objet sans `minecraft:`, couleur du texte « §c »)
    pub(super) static MATERIALS: Mutex<Vec<(&'static str, String, String)>> =
        Mutex::new(Vec::new());

    fn short(item: &str) -> String {
        item.trim_start_matches("minecraft:").to_string()
    }

    /// Ajoute un motif tiré de cet objet modèle. Faux s'il n'y a plus de place ou si le
    /// nom est déjà pris.
    pub fn add_pattern(name: &str, template: &str) -> bool {
        let mut list = PATTERNS.lock().unwrap_or_else(|e| e.into_inner());
        let name = name.to_ascii_lowercase();
        if super::PATTERNS.contains(&name.as_str()) {
            return false;
        }
        if let Some(e) = list.iter_mut().find(|e| e.0 == name) {
            e.1 = short(template);
            return true;
        }
        if super::PATTERNS.len() + list.len() >= super::MAX_PATTERNS {
            return false;
        }
        list.push((Box::leak(name.into_boxed_str()), short(template)));
        true
    }

    /// Ajoute une matière donnée par cet objet, de cette couleur (« §c », ou « c »).
    pub fn add_material(name: &str, item: &str, color: &str) -> bool {
        let mut list = MATERIALS.lock().unwrap_or_else(|e| e.into_inner());
        let name = name.to_ascii_lowercase();
        if super::MATERIALS.iter().any(|m| m.0 == name) {
            return false;
        }
        let code = color.trim_start_matches('§').chars().next().unwrap_or('f');
        let color = format!("§{}", code);
        if let Some(e) = list.iter_mut().find(|e| e.0 == name) {
            e.1 = short(item);
            e.2 = color;
            return true;
        }
        if super::MATERIALS.len() + list.len() >= super::MAX_MATERIALS {
            return false;
        }
        list.push((Box::leak(name.into_boxed_str()), short(item), color));
        true
    }

    /// `reload` : les motifs et matières des plugins sont oubliés.
    pub fn clear_all() {
        PATTERNS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        MATERIALS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Le paquet TrimData relevé sur le serveur officiel, avec ceux des plugins à la suite.
    pub fn extend_trim_data(body: &[u8]) -> Option<Vec<u8>> {
        let patterns = PATTERNS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let materials = MATERIALS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if patterns.is_empty() && materials.is_empty() {
            return None;
        }
        let mut pos = 0;
        let varint = |pos: &mut usize| -> Option<u32> {
            let mut v = 0u32;
            for shift in (0..35).step_by(7) {
                let b = *body.get(*pos)?;
                *pos += 1;
                v |= ((b & 0x7f) as u32) << shift;
                if b & 0x80 == 0 {
                    return Some(v);
                }
            }
            None
        };
        let string = |pos: &mut usize| -> Option<Vec<u8>> {
            let n = varint(pos)? as usize;
            let s = body.get(*pos..*pos + n)?.to_vec();
            *pos += n;
            Some(s)
        };
        let mut old_patterns = Vec::new();
        for _ in 0..varint(&mut pos)? {
            old_patterns.push((string(&mut pos)?, string(&mut pos)?));
        }
        let mut old_materials = Vec::new();
        for _ in 0..varint(&mut pos)? {
            old_materials.push((string(&mut pos)?, string(&mut pos)?, string(&mut pos)?));
        }
        let mut out = Vec::new();
        let put_varint = |out: &mut Vec<u8>, mut v: u32| loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        };
        let put = |out: &mut Vec<u8>, s: &[u8]| {
            put_varint(out, s.len() as u32);
            out.extend_from_slice(s);
        };
        let full = |item: &str| {
            if item.contains(':') {
                item.to_string()
            } else {
                format!("minecraft:{}", item)
            }
        };
        put_varint(&mut out, (old_patterns.len() + patterns.len()) as u32);
        for (item, pattern) in &old_patterns {
            put(&mut out, item);
            put(&mut out, pattern);
        }
        for (pattern, item) in &patterns {
            put(&mut out, full(item).as_bytes());
            put(&mut out, pattern.as_bytes());
        }
        put_varint(&mut out, (old_materials.len() + materials.len()) as u32);
        for (m, color, item) in &old_materials {
            put(&mut out, m);
            put(&mut out, color);
            put(&mut out, item);
        }
        for (m, item, color) in &materials {
            put(&mut out, m.as_bytes());
            put(&mut out, color.as_bytes());
            put(&mut out, full(item).as_bytes());
        }
        out.extend_from_slice(body.get(pos..).unwrap_or(&[]));
        Some(out)
    }
}

fn pattern_name(i: usize) -> Option<&'static str> {
    PATTERNS.get(i).copied().or_else(|| {
        plugin::PATTERNS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(i - PATTERNS.len())
            .map(|e| e.0)
    })
}

fn material_name(i: usize) -> Option<&'static str> {
    MATERIALS.get(i).map(|m| m.0).or_else(|| {
        plugin::MATERIALS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(i - MATERIALS.len())
            .map(|e| e.0)
    })
}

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
    Some((pattern_name(pattern)?, material_name(material)?))
}

/// Le motif d'un modèle de forge (« sentry_armor_trim_smithing_template »), nom sans `minecraft:`.
pub fn pattern_of(template: &str) -> Option<usize> {
    let template = template.trim_start_matches("minecraft:");
    if let Some(i) = plugin::PATTERNS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .position(|e| e.1 == template)
    {
        return Some(PATTERNS.len() + i);
    }
    let name = template.strip_suffix("_armor_trim_smithing_template")?;
    PATTERNS.iter().position(|p| *p == name)
}

/// La matière que donne cet objet (lingot, gemme…), nom sans `minecraft:`.
pub fn material_of(item: &str) -> Option<usize> {
    let item = item.trim_start_matches("minecraft:");
    MATERIALS.iter().position(|m| m.1 == item).or_else(|| {
        plugin::MATERIALS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .position(|e| e.1 == item)
            .map(|i| MATERIALS.len() + i)
    })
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

    #[test]
    fn plugins_add_patterns_and_materials() {
        assert!(plugin::add_pattern("essai_etoile", "essai:modele_etoile"));
        assert!(plugin::add_material("essai_rubis", "essai:rubis", "c"));
        assert!(
            !plugin::add_pattern("sentry", "essai:autre"),
            "nom du jeu réservé"
        );
        let p = pattern_of("essai:modele_etoile").expect("motif de plugin");
        let m = material_of("essai:rubis").expect("matière de plugin");
        assert!(p >= PATTERNS.len() && m >= MATERIALS.len());
        assert_eq!(decode(encode(p, m)), Some(("essai_etoile", "essai_rubis")));
        // Le paquet du jeu garde les siens et reçoit ceux des plugins
        let base = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data/2225/packets/trim_data.bin"),
        );
        if let Ok(base) = base {
            let out = plugin::extend_trim_data(&base).expect("paquet");
            assert!(out.len() > base.len());
            assert_eq!(out[0], base[0] + 1);
            assert!(out.windows(12).any(|w| w == b"essai_etoile"));
            assert!(out.windows(3).any(|w| w == "§c".as_bytes()));
        }
    }
}
