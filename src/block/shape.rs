//! Forme des blocs pour ceux qui marchent dessus (créatures, projectiles) : les blocs qu'on
//! traverse sans les heurter, et la hauteur du dessus des blocs bas.
//!
//! Hauteurs du jeu (« Block height » du wiki Minecraft) : un tapis ne fait qu'un seizième de
//! bloc, une plaque de pression ne se heurte pas du tout. Sans elles, une créature traitait
//! un tapis comme un bloc plein et marchait un bloc au-dessus.

use crate::data::Prop;

/// Un bloc que l'on traverse sans le heurter : plaques de pression, boutons, panneaux,
/// bannières, crochets, cadres. (Les plantes, torches, rails et fils sont déjà traversés.)
pub fn no_collision(short: &str) -> bool {
    short.contains("pressure_plate")
        || short.ends_with("_button")
        || short.ends_with("_sign")
        || short.ends_with("_banner")
        || matches!(
            short,
            "standing_sign" | "wall_sign" | "tripwire_hook" | "frame" | "glow_frame" | "lever"
        )
}

/// Hauteur du dessus d'un bloc bas, en fraction de bloc (entre 0 et 1 exclus) ; None pour
/// un bloc plein ou un bloc sans collision. `short` : le nom sans « minecraft: » ;
/// `prop` lit une propriété de l'état.
pub fn low_top(short: &str, prop: &dyn Fn(&str) -> Option<Prop>) -> Option<f32> {
    let int = |k: &str| match prop(k) {
        Some(Prop::Int(v)) => v,
        _ => 0,
    };
    let h = match short {
        _ if short.ends_with("carpet") => 0.0625,
        // (une couche : rien à heurter ; ensuite un huitième de moins que ce qu'on voit)
        "snow_layer" => {
            let layers = int("height").clamp(0, 7);
            return (layers > 0).then_some(layers as f32 / 8.0);
        }
        "bed" => 0.5625,
        _ if short.ends_with("_slab") && !short.contains("double") => {
            return match prop("minecraft:vertical_half") {
                Some(Prop::Str(s)) if s == "top" => None,
                _ => Some(0.5),
            };
        }
        "waterlily" => 0.09375,
        "unpowered_repeater"
        | "powered_repeater"
        | "unpowered_comparator"
        | "powered_comparator" => 0.125,
        _ if short.ends_with("trapdoor") => {
            // (fermée et posée en bas seulement : ouverte, c'est une paroi)
            return (int("open_bit") == 0 && int("upside_down_bit") == 0).then_some(0.1875);
        }
        "daylight_detector" | "daylight_detector_inverted" | "flower_pot" => 0.375,
        _ if short == "candle" || short.ends_with("_candle") => 0.375,
        "sea_pickle" => {
            if int("cluster_count") >= 3 {
                0.4375
            } else {
                0.375
            }
        }
        "campfire" | "soul_campfire" => 0.4375,
        _ if short == "cake" || short.ends_with("candle_cake") => 0.5,
        // (tête posée au sol ; au mur elle flotte à mi-hauteur, laissée pleine)
        _ if short.ends_with("_skull") || short.ends_with("_head") || short == "skull" => {
            return (int("facing_direction") == 1).then_some(0.5);
        }
        "stonecutter_block" | "stonecutter" => 0.5625,
        _ => return None,
    };
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<Prop> {
        None
    }

    #[test]
    fn thin_blocks_have_the_game_heights() {
        assert_eq!(low_top("white_carpet", &none), Some(0.0625));
        assert_eq!(low_top("moss_carpet", &none), Some(0.0625));
        assert_eq!(low_top("waterlily", &none), Some(0.09375));
        assert_eq!(low_top("unpowered_repeater", &none), Some(0.125));
        assert_eq!(low_top("oak_trapdoor", &none), Some(0.1875));
        assert_eq!(low_top("cake", &none), Some(0.5));
        assert_eq!(low_top("red_candle_cake", &none), Some(0.5));
        assert_eq!(low_top("stone_slab", &none), Some(0.5));
        // Blocs pleins : rien
        assert_eq!(low_top("stone", &none), None);
        assert_eq!(low_top("stone_double_slab", &none), None);
        assert_eq!(low_top("oak_stairs", &none), None);
    }

    #[test]
    fn states_change_the_height() {
        let snow = |h: i32| {
            low_top("snow_layer", &move |k| {
                (k == "height").then_some(Prop::Int(h))
            })
        };
        assert_eq!(snow(0), None, "une couche de neige ne se heurte pas");
        assert_eq!(snow(1), Some(0.125));
        assert_eq!(snow(7), Some(0.875));
        let open = |k: &str| (k == "open_bit").then_some(Prop::Int(1));
        assert_eq!(
            low_top("oak_trapdoor", &open),
            None,
            "trappe ouverte : une paroi"
        );
        let up = |k: &str| (k == "upside_down_bit").then_some(Prop::Int(1));
        assert_eq!(low_top("iron_trapdoor", &up), None);
        let top = |k: &str| (k == "minecraft:vertical_half").then_some(Prop::Str("top".into()));
        assert_eq!(low_top("oak_slab", &top), None);
        let floor = |k: &str| (k == "facing_direction").then_some(Prop::Int(1));
        assert_eq!(low_top("zombie_head", &floor), Some(0.5));
        assert_eq!(low_top("zombie_head", &none), None);
    }

    #[test]
    fn plates_and_signs_are_walked_through() {
        for n in [
            "stone_pressure_plate",
            "light_weighted_pressure_plate",
            "oak_hanging_sign",
            "standing_sign",
            "darkoak_wall_sign",
            "standing_banner",
            "stone_button",
            "tripwire_hook",
        ] {
            assert!(no_collision(n), "{}", n);
        }
        assert!(!no_collision("stone") && !no_collision("white_carpet"));
    }
}
