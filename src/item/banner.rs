//! Les motifs d'une bannière (métier à tisser).
//!
//! Une bannière porte jusqu'à six motifs, chacun fait d'un dessin et d'une couleur. Une pile
//! d'objets ne garde pas de données libres : les motifs sont donc rangés, dix bits chacun,
//! dans le nombre qui sert d'habitude aux enchantements (`ItemStack::ench`) — une bannière
//! ne s'enchante pas. Ils suivent ainsi l'objet partout où ce nombre est déjà gardé
//! (inventaires, coffres, sol, sauvegardes). Les ateliers à enchantements (table, enclume,
//! meule) refusent les bannières pour ne pas le lire de travers.

use crate::nbt::Tag;
use std::sync::atomic::{AtomicI32, Ordering};

/// Motifs au plus sur une bannière.
pub const MAX_LAYERS: usize = 6;

/// Codes des dessins, tels que le jeu les écrit dans « Pattern ».
pub const PATTERNS: [&str; 42] = [
    "bo", "bri", "mc", "cre", "cr", "cbo", "lud", "ld", "rud", "rd", "flo", "gra", "gru", "hh",
    "hhb", "vh", "vhr", "moj", "mr", "sku", "ss", "bl", "br", "tl", "tr", "sc", "bs", "cs", "dls",
    "drs", "ls", "ms", "rs", "ts", "bt", "bts", "tt", "tts", "glb", "pig", "flw", "gus",
];

/// Couleurs, dans l'ordre que le jeu donne à « Color » (0 noir… 15 blanc).
const COLORS: [&str; 16] = [
    "black",
    "red",
    "green",
    "brown",
    "blue",
    "purple",
    "cyan",
    "light_gray",
    "gray",
    "pink",
    "lime",
    "yellow",
    "light_blue",
    "magenta",
    "orange",
    "white",
];

/// Numéro d'un dessin (à partir de 1 ; 0 : aucun).
pub fn index_of(code: &str) -> Option<u8> {
    PATTERNS
        .iter()
        .position(|p| *p == code)
        .map(|i| i as u8 + 1)
}

/// La couleur que donne cette teinture (nom sans `minecraft:`).
pub fn dye_color(short: &str) -> Option<u8> {
    let color = short.strip_suffix("_dye")?;
    COLORS.iter().position(|c| *c == color).map(|i| i as u8)
}

/// L'objet « motif de bannière » qu'il faut poser dans le métier pour ce dessin (aucun pour
/// les dessins ordinaires).
pub fn needs_item(code: &str) -> Option<&'static str> {
    Some(match code {
        "cre" => "creeper_banner_pattern",
        "sku" => "skull_banner_pattern",
        "flo" => "flower_banner_pattern",
        "moj" => "mojang_banner_pattern",
        "bri" => "field_masoned_banner_pattern",
        "cbo" => "bordure_indented_banner_pattern",
        "glb" => "globe_banner_pattern",
        "pig" => "piglin_banner_pattern",
        "flw" => "flow_banner_pattern",
        "gus" => "guster_banner_pattern",
        _ => return None,
    })
}

/// Les motifs rangés dans le nombre de l'objet : (dessin, couleur), du premier posé au dernier.
pub fn unpack(packed: u64) -> Vec<(u8, u8)> {
    if packed & crate::item::Ench::PATTERNS == 0 {
        return Vec::new();
    }
    (0..MAX_LAYERS)
        .map(|i| ((packed >> (i * 10)) & 0x3ff) as u16)
        .take_while(|l| *l != 0)
        .map(|l| ((l >> 4) as u8, (l & 15) as u8))
        .filter(|(p, _)| (*p as usize) <= PATTERNS.len())
        .collect()
}

/// Range ces motifs (six au plus) dans le nombre de l'objet.
pub fn pack(layers: &[(u8, u8)]) -> u64 {
    if layers.is_empty() {
        return 0;
    }
    // (marqué : ce nombre porte des motifs, aucun code ne doit y lire des enchantements)
    crate::item::Ench::PATTERNS
        | layers
            .iter()
            .take(MAX_LAYERS)
            .enumerate()
            .fold(0, |all, (i, (pattern, color))| {
                all | (((((*pattern as u64) & 63) << 4) | (*color as u64 & 15)) << (i * 10))
            })
}

/// La liste « Patterns » du jeu pour ces motifs (None : aucun motif).
pub fn to_tag(packed: u64) -> Option<Tag> {
    let layers = unpack(packed);
    if layers.is_empty() {
        return None;
    }
    Some(Tag::List(
        10,
        layers
            .iter()
            .map(|(p, c)| {
                Tag::compound(vec![
                    ("Color", Tag::Int(*c as i32)),
                    ("Pattern", Tag::string(PATTERNS[*p as usize - 1])),
                ])
            })
            .collect(),
    ))
}

/// Les motifs d'une liste « Patterns » du jeu ; 0 si l'un d'eux n'est pas connu de Basalt ou
/// s'il y en a plus de six (la bannière garde alors sa couleur seule).
pub fn from_tag(tag: &Tag) -> u64 {
    let Some(list) = tag.as_list() else { return 0 };
    let mut layers = Vec::new();
    for entry in list {
        let (Some(pattern), Some(color)) = (
            entry.str_of("Pattern").and_then(index_of),
            entry.get("Color").and_then(|c| c.as_i64()),
        ) else {
            return 0;
        };
        layers.push((pattern, color.clamp(0, 15) as u8));
    }
    if layers.len() > MAX_LAYERS {
        return 0;
    }
    pack(&layers)
}

/// Marque, dans la variante d'un bouclier, qu'il porte une bannière ; les quatre bits bas
/// donnent sa couleur de fond (« Base »). Ses motifs sont dans son nombre, comme ceux d'une
/// bannière ; ses enchantements, eux, sont dans la variante (voir `shield_enchants`).
pub const SHIELD_MARK: u16 = 0x2000;

/// La couleur de fond de la bannière que porte ce bouclier, d'après sa variante.
pub fn shield_base(meta: u16) -> Option<u8> {
    (meta & SHIELD_MARK != 0 && meta & 0xc000 == 0).then_some((meta & 15) as u8)
}

/// Les enchantements d'un bouclier décoré. Son nombre étant pris par les motifs, ils sont
/// rangés dans sa variante : solidité (bits 4 et 5), raccommodage (bit 6), disparition (bit 7)
/// — les seuls qu'un bouclier puisse porter.
pub fn shield_enchants(meta: u16) -> crate::item::Ench {
    let mut ench = crate::item::Ench(0);
    if shield_base(meta).is_some() {
        ench = ench.with(17, ((meta >> 4) & 3) as u8);
        ench = ench.with(26, ((meta >> 6) & 1) as u8);
        ench = ench.with(28, ((meta >> 7) & 1) as u8);
    }
    ench
}

/// La variante d'un bouclier décoré : couleur de fond et enchantements.
pub fn shield_meta(base: u8, ench: crate::item::Ench) -> u16 {
    SHIELD_MARK
        | (base as u16 & 15)
        | ((ench.level(17).min(3) as u16) << 4)
        | ((ench.level(26).min(1) as u16) << 6)
        | ((ench.level(28).min(1) as u16) << 7)
}

/// Les enchantements réels d'un objet : ceux de son nombre, sauf pour un bouclier décoré
/// (dans sa variante) et une bannière (aucun).
pub fn enchants_of(stack: &crate::item::ItemStack) -> crate::item::Ench {
    if is_shield(stack.id) && shield_base(stack.meta).is_some() {
        shield_enchants(stack.meta)
    } else {
        crate::item::Ench(if stack.ench.0 & crate::item::Ench::PATTERNS != 0 {
            0
        } else {
            stack.ench.0
        })
    }
}

/// Le même objet avec ces enchantements, rangés là où il les garde.
pub fn with_enchants(
    stack: crate::item::ItemStack,
    ench: crate::item::Ench,
) -> crate::item::ItemStack {
    match shield_base(stack.meta).filter(|_| is_shield(stack.id)) {
        // (le compte des passages à l'enclume, dans d'autres bits de la variante, est gardé)
        Some(base) => crate::item::ItemStack {
            meta: shield_meta(base, ench) | (stack.meta & crate::item::work::MASK),
            ..stack
        },
        None => crate::item::ItemStack { ench, ..stack },
    }
}

static SHIELD_ID: AtomicI32 = AtomicI32::new(0);

pub fn set_shield_id(id: i16) {
    SHIELD_ID.store(id as i32, Ordering::Relaxed);
}

/// Cet objet est-il un bouclier ?
pub fn is_shield(id: i16) -> bool {
    let shield = SHIELD_ID.load(Ordering::Relaxed);
    shield != 0 && shield == id as i32
}

/// Identifiant de l'objet « bannière » dans les données du jeu chargées (0 : inconnu).
static BANNER_ID: AtomicI32 = AtomicI32::new(0);

pub fn set_banner_id(id: i16) {
    BANNER_ID.store(id as i32, Ordering::Relaxed);
}

/// Cet objet est-il une bannière ?
pub fn is_banner(id: i16) -> bool {
    let banner = BANNER_ID.load(Ordering::Relaxed);
    banner != 0 && banner == id as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_survive_packing_and_the_format_of_the_game() {
        let flow = index_of("flw").unwrap();
        let layers = vec![
            (flow, 15),
            (index_of("bo").unwrap(), 1),
            (index_of("gus").unwrap(), 0),
        ];
        let packed = pack(&layers);
        assert_eq!(unpack(packed), layers);
        // (le bit « arbalète chargée » reste libre)
        assert_eq!(pack(&[(63, 15); 6]) >> 60, 4);
        // Personne n'y lit d'enchantements, et on ne peut pas en ajouter
        assert!(
            crate::item::Ench(packed).list().is_empty() && !crate::item::Ench(packed).charged()
        );
        assert_eq!(crate::item::Ench(packed).with(9, 5).0, packed);
        let tag = to_tag(packed).unwrap();
        assert_eq!(tag.as_list().unwrap()[0].str_of("Pattern"), Some("flw"));
        assert_eq!(from_tag(&tag), packed);
        assert_eq!((to_tag(0), unpack(0).len()), (None, 0));
        // Un dessin inconnu : rien n'est gardé plutôt qu'une bannière fausse
        let odd = Tag::List(
            10,
            vec![Tag::compound(vec![
                ("Color", Tag::Int(3)),
                ("Pattern", Tag::string("zzz")),
            ])],
        );
        assert_eq!(from_tag(&odd), 0);
        assert_eq!(
            (
                dye_color("white_dye"),
                dye_color("black_dye"),
                dye_color("stick")
            ),
            (Some(15), Some(0), None)
        );
        assert_eq!(
            (needs_item("flw"), needs_item("bo")),
            (Some("flow_banner_pattern"), None)
        );
        // Bouclier décoré : couleur de fond et enchantements tiennent dans sa variante
        let ench = crate::item::Ench(0).with(17, 3).with(26, 1);
        let meta = shield_meta(4, ench);
        assert_eq!(
            (
                shield_base(meta),
                shield_enchants(meta).level(17),
                shield_enchants(meta).level(26),
                shield_enchants(meta).level(28)
            ),
            (Some(4), 3, 1, 0)
        );
        assert_eq!(
            (shield_base(0), shield_base(SHIELD_MARK | 0x4000)),
            (None, None)
        );
    }
}
