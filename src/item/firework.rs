//! Feux d'artifice : étoiles et fusées.
//!
//! Une étoile porte une explosion (forme, couleurs, couleurs de fondu, scintillement,
//! traînée) ; une fusée porte sa durée de vol (1 à 3, la poudre à canon) et les explosions de
//! ses étoiles. Les deux voyagent dans une ligne de description que seul Basalt lit
//! (`label`), et le jeu reçoit les données du jeu Bedrock : « FireworksItem » pour une étoile,
//! « Fireworks » (« Explosions », « Flight ») pour une fusée.
//!
//! Couleurs : numéro de teinture du jeu Bedrock (0 noir, 1 rouge, … 15 blanc), le même que la
//! variante d'une étoile simple et que « FireworkColor ».

use crate::nbt::Tag;

/// Couleur de chaque numéro (0xRRGGBB), relevée dans les recettes du jeu (« customColor »
/// d'une étoile d'une seule couleur).
pub const COLORS: [u32; 16] = [
    0x1D1D21, 0xB02E26, 0x5E7C16, 0x835432, 0x3C44AA, 0x8932B8, 0x169C9C, 0x9D9D97, 0x474F52,
    0xF38BAA, 0x80C71F, 0xFED83D, 0x3AB3DA, 0xC74EBD, 0xF9801D, 0xF0F0F0,
];

/// Formes d'explosion : petite boule, grosse boule, étoile, creeper, gerbe.
pub const SMALL_BALL: u8 = 0;

/// Couleurs d'une étoile, au plus (8 teintures dans la grille avec la poudre).
const COLORS_MAX: usize = 8;
/// Étoiles d'une fusée, au plus (la grille a 9 cases : papier et poudre en prennent au moins 2).
pub const STARS_MAX: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Explosion {
    pub kind: u8,
    pub colors: Vec<u8>,
    pub fades: Vec<u8>,
    pub flicker: bool,
    pub trail: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rocket {
    pub flight: u8,
    pub explosions: Vec<Explosion>,
}

impl Default for Rocket {
    fn default() -> Self {
        Rocket {
            flight: 1,
            explosions: Vec::new(),
        }
    }
}

/// Le numéro de couleur d'une teinture (nom sans `minecraft:`).
pub fn dye_color(name: &str) -> Option<u8> {
    Some(match name {
        "black_dye" | "ink_sac" => 0,
        "red_dye" => 1,
        "green_dye" => 2,
        "brown_dye" | "cocoa_beans" => 3,
        "blue_dye" | "lapis_lazuli" => 4,
        "purple_dye" => 5,
        "cyan_dye" => 6,
        "light_gray_dye" => 7,
        "gray_dye" => 8,
        "pink_dye" => 9,
        "lime_dye" => 10,
        "yellow_dye" => 11,
        "light_blue_dye" => 12,
        "magenta_dye" => 13,
        "orange_dye" => 14,
        "white_dye" | "bone_meal" => 15,
        _ => return None,
    })
}

/// La forme que donne cet ingrédient d'étoile.
fn shape_of(name: &str) -> Option<u8> {
    Some(match name {
        "fire_charge" => 1,
        "gold_nugget" => 2,
        "feather" => 4,
        n if n.ends_with("_head") || n.ends_with("_skull") => 3,
        _ => return None,
    })
}

/// La couleur d'une étoile (« customColor ») : celle de sa teinture, ou leur mélange.
pub fn star_rgb(e: &Explosion) -> u32 {
    let rgb: Vec<u32> = e
        .colors
        .iter()
        .map(|c| COLORS[(*c & 15) as usize])
        .collect();
    match rgb.as_slice() {
        [] => COLORS[0],
        [one] => *one,
        many => crate::item::dye::mix(None, many),
    }
}

/// Une étoile composée à l'établi : poudre à canon, 1 à 8 teintures, au plus une forme, un
/// diamant (traînée) et de la poudre lumineuse (scintillement). None si la grille n'en est
/// pas une. Noms sans `minecraft:`.
pub fn compose_star(items: &[&str]) -> Option<Explosion> {
    let mut e = Explosion::default();
    let (mut gunpowder, mut shaped) = (0, false);
    for name in items {
        if *name == "gunpowder" {
            gunpowder += 1;
        } else if let Some(c) = dye_color(name) {
            e.colors.push(c);
        } else if let Some(s) = shape_of(name) {
            if shaped {
                return None;
            }
            shaped = true;
            e.kind = s;
        } else if *name == "diamond" && !e.trail {
            e.trail = true;
        } else if *name == "glowstone_dust" && !e.flicker {
            e.flicker = true;
        } else {
            return None;
        }
    }
    (gunpowder == 1 && !e.colors.is_empty() && e.colors.len() <= COLORS_MAX).then_some(e)
}

/// Une étoile et des teintures : l'étoile prend ces couleurs de fondu.
pub fn fade_star(star: &Explosion, dyes: &[&str]) -> Option<Explosion> {
    let fades: Vec<u8> = dyes.iter().map(|d| dye_color(d)).collect::<Option<_>>()?;
    if fades.is_empty() || fades.len() > COLORS_MAX {
        return None;
    }
    Some(Explosion {
        fades,
        ..star.clone()
    })
}

/// Une fusée composée à l'établi : un papier, 1 à 3 poudres (la durée de vol), 0 à 7 étoiles.
pub fn compose_rocket(paper: usize, gunpowder: usize, stars: Vec<Explosion>) -> Option<Rocket> {
    (paper == 1 && (1..=3).contains(&gunpowder) && stars.len() <= STARS_MAX).then_some(Rocket {
        flight: gunpowder as u8,
        explosions: stars,
    })
}

/// Une étoile sans données (menu créatif, ancienne sauvegarde) : une petite boule de la
/// couleur de sa variante.
pub fn plain_star(meta: u16) -> Explosion {
    Explosion {
        kind: SMALL_BALL,
        colors: vec![(meta & 15) as u8],
        ..Default::default()
    }
}

fn list(v: &[u8]) -> String {
    v.iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

fn unlist(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() {
        return Some(Vec::new());
    }
    s.split('.')
        .map(|c| c.parse::<u8>().ok().filter(|c| *c < 16))
        .take(COLORS_MAX)
        .collect()
}

/// « forme,couleurs,fondus,scintille,traînée » (couleurs séparées par des points).
pub fn explosion_text(e: &Explosion) -> String {
    format!(
        "{},{},{},{},{}",
        e.kind.min(4),
        list(&e.colors),
        list(&e.fades),
        e.flicker as u8,
        e.trail as u8
    )
}

pub fn explosion_from(s: &str) -> Option<Explosion> {
    let parts: Vec<&str> = s.split(',').collect();
    let [kind, colors, fades, flicker, trail] = parts.as_slice() else {
        return None;
    };
    Some(Explosion {
        kind: kind.parse::<u8>().ok()?.min(4),
        colors: unlist(colors)?,
        fades: unlist(fades)?,
        flicker: *flicker == "1",
        trail: *trail == "1",
    })
}

/// « vol explosion explosion… ».
pub fn rocket_text(r: &Rocket) -> String {
    let mut s = r.flight.clamp(1, 3).to_string();
    for e in r.explosions.iter().take(STARS_MAX) {
        s.push(' ');
        s.push_str(&explosion_text(e));
    }
    s
}

pub fn rocket_from(s: &str) -> Option<Rocket> {
    let mut words = s.split(' ');
    let flight = words.next()?.parse::<u8>().ok()?.clamp(1, 3);
    let explosions = words
        .take(STARS_MAX)
        .map(explosion_from)
        .collect::<Option<Vec<_>>>()?;
    Some(Rocket { flight, explosions })
}

/// Une explosion au format du jeu.
pub fn explosion_tag(e: &Explosion) -> Tag {
    Tag::Compound(vec![
        ("FireworkColor".into(), Tag::ByteArray(e.colors.clone())),
        ("FireworkFade".into(), Tag::ByteArray(e.fades.clone())),
        ("FireworkFlicker".into(), Tag::Byte(e.flicker as i8)),
        ("FireworkTrail".into(), Tag::Byte(e.trail as i8)),
        ("FireworkType".into(), Tag::Byte(e.kind as i8)),
    ])
}

/// « Fireworks » d'une fusée.
pub fn rocket_tag(r: &Rocket) -> Tag {
    Tag::Compound(vec![
        (
            "Explosions".into(),
            Tag::List(10, r.explosions.iter().map(explosion_tag).collect()),
        ),
        ("Flight".into(), Tag::Byte(r.flight as i8)),
    ])
}

/// Durée de combustion en ticks (sans le hasard) : 10 × (vol + 1).
pub fn burn_ticks(r: &Rocket) -> u64 {
    10 * (r.flight as u64 + 1)
}

/// Dégâts de l'éclatement à cette distance : 5 + 2 par étoile, décroissant jusqu'à 5 blocs.
/// Une fusée sans étoile ne blesse pas.
pub fn blast_damage(r: &Rocket, dist: f32) -> f32 {
    if r.explosions.is_empty() || dist >= 5.0 {
        return 0.0;
    }
    (5.0 + 2.0 * r.explosions.len() as f32) * ((5.0 - dist) / 5.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_and_rockets_follow_the_crafting_grid() {
        let star = compose_star(&["gunpowder", "red_dye", "gold_nugget", "diamond"]).unwrap();
        assert_eq!(star.colors, vec![1]);
        assert_eq!(star.kind, 2);
        assert!(star.trail && !star.flicker);
        assert!(compose_star(&["gunpowder"]).is_none());
        assert!(compose_star(&["gunpowder", "gunpowder", "red_dye"]).is_none());
        assert!(compose_star(&["gunpowder", "red_dye", "feather", "fire_charge"]).is_none());
        let faded = fade_star(&star, &["white_dye"]).unwrap();
        assert_eq!(faded.fades, vec![15]);
        let rocket = compose_rocket(1, 2, vec![faded.clone()]).unwrap();
        assert_eq!(rocket.flight, 2);
        assert!(compose_rocket(1, 4, vec![]).is_none());
        assert!(compose_rocket(0, 1, vec![]).is_none());
        // (gardée telle quelle dans sa ligne de description)
        assert_eq!(rocket_from(&rocket_text(&rocket)), Some(rocket));
        assert_eq!(explosion_from(&explosion_text(&faded)), Some(faded));
    }

    #[test]
    fn a_rocket_without_stars_does_not_hurt() {
        let plain = Rocket::default();
        assert_eq!(blast_damage(&plain, 0.0), 0.0);
        let loaded = Rocket {
            flight: 1,
            explosions: vec![plain_star(1), plain_star(2)],
        };
        assert_eq!(blast_damage(&loaded, 0.0), 9.0);
        assert_eq!(blast_damage(&loaded, 5.0), 0.0);
        assert_eq!(burn_ticks(&loaded), 20);
    }

    #[test]
    fn star_colors_are_those_of_the_game() {
        assert_eq!(star_rgb(&plain_star(15)), 0xF0F0F0);
        assert_eq!(dye_color("lapis_lazuli"), Some(4));
    }
}
