//! Les mécaniques du jeu que l'on peut couper une à une (section `gameplay` de basalt.yml,
//! et `pvp` de server.properties). Tout est activé par défaut ; un serveur de mini-jeux, par
//! exemple, coupe la faim, la météo ou la pousse des cultures.

macro_rules! vanilla {
    ($( $field:ident, $key:literal, $doc:literal; )*) => {
        /// Les mécaniques du jeu, activées (vrai) ou coupées.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Vanilla { $(pub $field: bool,)* }

        impl Default for Vanilla {
            fn default() -> Self {
                Vanilla { $($field: true,)* }
            }
        }

        impl Vanilla {
            /// Chaque réglage : (clé, explication).
            pub const KEYS: &'static [(&'static str, &'static str)] = &[$(($key, $doc),)*];

            /// Change un réglage. Faux si la clé n'existe pas.
            pub fn set(&mut self, key: &str, on: bool) -> bool {
                match key {
                    $($key => self.$field = on,)*
                    _ => return false,
                }
                true
            }

            pub fn get(&self, key: &str) -> Option<bool> {
                match key {
                    $($key => Some(self.$field),)*
                    _ => None,
                }
            }
        }
    };
}

vanilla! {
    hunger, "hunger", "La faim : la barre baisse en courant, en sautant, en se battant.";
    natural_regeneration, "natural-regeneration", "La vie remonte toute seule quand on a le ventre plein.";
    fall_damage, "fall-damage", "Les dégâts de chute.";
    fire_damage, "fire-damage", "Les dégâts du feu et de la lave.";
    drowning, "drowning", "La noyade des joueurs et des créatures.";
    block_damage, "block-damage", "Le cactus, le bloc de magma et les buissons de baies blessent ; on étouffe la tête dans un bloc.";
    pvp, "pvp", "Les joueurs peuvent se blesser entre eux.";
    critical_hits, "critical-hits", "Un coup porté en retombant d'un saut fait moitié de dégâts en plus.";
    shields, "shields", "Accroupi, un bouclier pare les coups venus de face.";
    daylight_burn, "daylight-burn", "Zombies et squelettes brûlent au soleil.";
    lightning, "lightning", "La foudre tombe pendant les orages.";
    snow_and_ice, "snow-and-ice", "Sous la pluie, la neige se dépose et l'eau gèle dans les biomes froids ; les chaudrons se remplissent.";
    crop_growth, "crop-growth", "Les cultures poussent.";
    melting, "melting", "La glace et la couche de neige fondent près d'une lumière vive.";
    tree_growth, "tree-growth", "Les pousses deviennent des arbres (la poudre d'os agit toujours).";
    grass_spread, "grass-spread", "L'herbe gagne la terre voisine.";
    leaf_decay, "leaf-decay", "Les feuilles d'un arbre abattu disparaissent.";
    liquid_flow, "liquid-flow", "L'eau et la lave coulent.";
    redstone, "redstone", "La redstone : poudre, torches, répéteurs, comparateurs, pistons, lampes, entonnoirs…";
    tnt, "tnt", "La TNT s'amorce et explose.";
    fishing, "fishing", "La canne à pêche lance son bouchon.";
    boats, "boats", "Les bateaux se posent.";
    double_chests, "double-chests", "Deux coffres voisins s'unissent en un grand coffre.";
    enchant_rules, "enchant-rules", "/enchant refuse un enchantement qui ne va pas sur l'objet, ou qui en exclut un autre.";
    mob_drops, "mob-drops", "Les créatures lâchent leur butin en mourant.";
    block_drops, "block-drops", "Les blocs cassés en survie lâchent leur objet.";
    experience, "experience", "Les orbes d'expérience (créatures, minerais, pêche, élevage).";
    durability, "durability", "Les outils, les armes et les armures s'usent.";
    trading, "trading", "Les échanges avec les villageois.";
    sleeping, "sleeping", "Dormir dans un lit fait passer la nuit.";
    bone_meal, "bone-meal", "La poudre d'os fait pousser cultures, pousses et herbe.";
    village_animals, "village-animals", "Les enclos et les étables des villages sont peuplés d'animaux.";
    patrols, "patrols", "Des patrouilles de pillards apparaissent à partir du cinquième jour.";
    raids, "raids", "Un joueur au mauvais présage qui entre dans un village déclenche un raid.";
    command_blocks, "command-blocks", "Les blocs de commande exécutent leur commande (seuls les opérateurs en créatif les posent et les règlent).";
    command_block_output, "command-block-output", "Les opérateurs voient dans le chat ce que répondent les blocs de commande.";
}

/// Les autres réglages de la section `gameplay` de basalt.yml, rangés à part dans la
/// configuration : (clé, explication).
pub const MOVED: [(&str, &str); 6] = [
    ("spawn-animals", "Les animaux apparaissent dans le monde."),
    (
        "spawn-monsters",
        "Les monstres apparaissent la nuit et dans le noir.",
    ),
    (
        "mob-griefing",
        "Les créatures (creepers, endermen…) abîment le monde ; la TNT creuse toujours (règle tntExplodes).",
    ),
    (
        "fire-spreads",
        "Le feu brûle les blocs et gagne du terrain.",
    ),
    (
        "weather-cycle",
        "La pluie et l'orage viennent et repartent d'eux-mêmes.",
    ),
    (
        "keep-inventory",
        "Les joueurs gardent leur inventaire en mourant.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mechanics_are_on_by_default_and_turn_off_one_by_one() {
        let mut v = Vanilla::default();
        assert!(Vanilla::KEYS.iter().all(|(k, _)| v.get(k) == Some(true)));
        assert!(v.set("hunger", false) && !v.set("rien", false));
        assert_eq!(
            (v.get("hunger"), v.get("pvp"), v.get("rien")),
            (Some(false), Some(true), None)
        );
    }
}
