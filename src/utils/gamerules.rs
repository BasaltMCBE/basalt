//! Les règles du jeu de Minecraft Bedrock (`/gamerule`), sous leur nom vanilla.
//!
//! `ALL` en donne la liste complète, avec leur sorte (vrai/faux ou nombre) et leur valeur par
//! défaut dans le jeu. Une partie d'entre elles est rangée ailleurs dans la configuration
//! (mécaniques de la section `gameplay`, heure et météo de chaque monde) ; les autres valeurs
//! sont gardées ici, dans `GameRules`, et enregistrées dans basalt.yml (section `gameplay`,
//! sous la clé donnée par `ALL`).

/// La valeur d'une règle : vrai/faux, ou un nombre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RuleValue {
    Bool(bool),
    Int(i32),
}

impl RuleValue {
    /// Lue dans un texte, de la même sorte que `like` (« true », « false », un nombre).
    pub fn parse_like(like: RuleValue, text: &str) -> Option<RuleValue> {
        let text = text.trim();
        match like {
            RuleValue::Bool(_) => match text.to_ascii_lowercase().as_str() {
                "true" | "1" | "on" => Some(RuleValue::Bool(true)),
                "false" | "0" | "off" => Some(RuleValue::Bool(false)),
                _ => None,
            },
            RuleValue::Int(_) => text
                .parse::<i64>()
                .ok()
                .map(|n| RuleValue::Int(n.clamp(i32::MIN as i64, i32::MAX as i64) as i32)),
        }
    }

    pub fn as_bool(self) -> bool {
        match self {
            RuleValue::Bool(b) => b,
            RuleValue::Int(n) => n != 0,
        }
    }

    pub fn as_int(self) -> i32 {
        match self {
            RuleValue::Bool(b) => b as i32,
            RuleValue::Int(n) => n,
        }
    }
}

impl std::fmt::Display for RuleValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RuleValue::Bool(b) => write!(f, "{}", b),
            RuleValue::Int(n) => write!(f, "{}", n),
        }
    }
}

/// Où la valeur d'une règle est gardée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Store {
    /// Dans `GameRules`, sous cette clé de la section `gameplay` de basalt.yml
    Own(&'static str),
    /// Une mécanique de la section `gameplay` (`Vanilla`), sous cette clé
    Mechanic(&'static str),
    /// Un réglage à part de la configuration (keepInventory, mobGriefing, doFireTick,
    /// doMobSpawning), ou de chaque monde (doDaylightCycle, doWeatherCycle)
    Special,
}

/// Une règle du jeu.
pub struct Rule {
    /// Nom vanilla (« keepInventory »)
    pub name: &'static str,
    pub default: RuleValue,
    pub store: Store,
    /// Explication (modèle de basalt.yml)
    pub doc: &'static str,
}

const fn rule(name: &'static str, default: RuleValue, store: Store, doc: &'static str) -> Rule {
    Rule {
        name,
        default,
        store,
        doc,
    }
}

use RuleValue::{Bool, Int};
use Store::{Mechanic, Own, Special};

/// Toutes les règles de Minecraft Bedrock (1.26), dans l'ordre alphabétique du jeu.
pub const ALL: [Rule; 38] = [
    rule("commandBlockOutput", Bool(true), Mechanic("command-block-output"), ""),
    rule("commandBlocksEnabled", Bool(true), Mechanic("command-blocks"), ""),
    rule("doDaylightCycle", Bool(true), Special, ""),
    rule("doEntityDrops", Bool(true), Own("entity-drops"), "Les bateaux, wagonnets, porte-armures et tableaux cassés rendent leur objet."),
    rule("doFireTick", Bool(true), Special, ""),
    rule("doImmediateRespawn", Bool(false), Own("immediate-respawn"), "Les joueurs réapparaissent tout de suite, sans écran de mort."),
    rule("doInsomnia", Bool(true), Own("insomnia"), "Les phantoms viennent chercher les joueurs restés trois nuits sans dormir."),
    rule("doLimitedCrafting", Bool(false), Own("limited-crafting"), "En survie, seules les recettes débloquées peuvent être fabriquées."),
    rule("doMobLoot", Bool(true), Mechanic("mob-drops"), ""),
    rule("doMobSpawning", Bool(true), Special, ""),
    rule("doTileDrops", Bool(true), Mechanic("block-drops"), ""),
    rule("doWeatherCycle", Bool(true), Special, ""),
    rule("drowningDamage", Bool(true), Mechanic("drowning"), ""),
    rule("fallDamage", Bool(true), Mechanic("fall-damage"), ""),
    rule("fireDamage", Bool(true), Mechanic("fire-damage"), ""),
    rule("freezeDamage", Bool(true), Own("freeze-damage"), "La neige poudreuse gèle et blesse les joueurs qui y restent."),
    rule("functionCommandLimit", Int(10000), Own("function-command-limit"), "Nombre de commandes qu'un /function peut lancer en tout (fonctions imbriquées comprises)."),
    rule("keepInventory", Bool(false), Special, ""),
    rule("locatorBar", Bool(true), Own("locator-bar"), "La barre de localisation montre où sont les autres joueurs."),
    rule("maxCommandChainLength", Int(65536), Own("max-command-chain-length"), "Nombre de blocs de commande « chaîne » exécutés d'affilée au plus."),
    rule("mobGriefing", Bool(true), Special, ""),
    rule("naturalRegeneration", Bool(true), Mechanic("natural-regeneration"), ""),
    rule("playersSleepingPercentage", Int(100), Own("players-sleeping-percentage"), "Part des joueurs (en %) qui doivent dormir pour passer la nuit."),
    rule("projectilesCanBreakBlocks", Bool(true), Own("projectiles-break-blocks"), "Flèches et tridents cassent les pots décorés, les fleurs de chorus et les pointes de spéléothème."),
    rule("pvp", Bool(true), Mechanic("pvp"), ""),
    rule("randomTickSpeed", Int(1), Own("random-tick-speed"), "Vitesse des ticks aléatoires (pousse des cultures, feuilles, herbe…) : 0 les arrête."),
    rule("recipesUnlock", Bool(true), Own("recipes-unlock"), "Le livre de recettes ne montre que les recettes débloquées (en ramassant leurs ingrédients)."),
    rule("respawnBlocksExplode", Bool(true), Own("respawn-blocks-explode"), "Un lit hors de la surface, ou une ancre de réapparition hors du Nether, explose."),
    rule("sendCommandFeedback", Bool(true), Own("command-feedback"), "Les joueurs voient la réponse de leurs commandes (les erreurs restent affichées)."),
    rule("showBorderEffect", Bool(true), Own("show-border-effect"), "Les blocs de bordure font des particules rouges."),
    rule("showCoordinates", Bool(false), Own("show-coordinates"), "Les joueurs voient leurs coordonnées à l'écran."),
    rule("showDaysPlayed", Bool(false), Own("show-days-played"), "Les joueurs voient le nombre de jours passés dans le monde."),
    rule("showDeathMessages", Bool(true), Own("death-messages"), "Les messages de mort sont envoyés à tous les joueurs."),
    rule("showRecipeMessages", Bool(true), Own("recipe-messages"), "Une notification annonce chaque recette débloquée."),
    rule("showTags", Bool(true), Own("show-tags"), "Les objets montrent « Peut être posé sur » / « Peut casser »."),
    rule("spawnRadius", Int(10), Own("spawn-radius"), "Rayon (en blocs) autour du point d'apparition où les joueurs arrivent et réapparaissent."),
    rule("tntExplodes", Bool(true), Mechanic("tnt"), ""),
    rule("tntExplosionDropDecay", Bool(false), Own("tnt-drop-decay"), "Une partie seulement des blocs soufflés par la TNT laisse son butin."),
];

/// La règle de ce nom (sans tenir compte des majuscules).
pub fn find(name: &str) -> Option<&'static Rule> {
    ALL.iter().find(|r| r.name.eq_ignore_ascii_case(name))
}

/// Les valeurs des règles gardées ici (`Store::Own`).
#[derive(Debug, Clone, PartialEq)]
pub struct GameRules {
    values: Vec<(&'static str, RuleValue)>,
}

impl Default for GameRules {
    fn default() -> Self {
        GameRules {
            values: ALL
                .iter()
                .filter(|r| matches!(r.store, Own(_)))
                .map(|r| (r.name, r.default))
                .collect(),
        }
    }
}

impl GameRules {
    /// Valeur d'une règle gardée ici (None : règle inconnue, ou gardée ailleurs).
    pub fn get(&self, name: &str) -> Option<RuleValue> {
        self.values
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    }

    /// Change une règle gardée ici, convertie à sa sorte. Faux si elle n'est pas d'ici.
    pub fn set(&mut self, name: &str, value: RuleValue) -> bool {
        let Some(slot) = self
            .values
            .iter_mut()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        slot.1 = match slot.1 {
            Bool(_) => Bool(value.as_bool()),
            Int(_) => Int(value.as_int()),
        };
        true
    }

    pub fn flag(&self, name: &str) -> bool {
        self.get(name).map(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn number(&self, name: &str) -> i32 {
        self.get(name).map(|v| v.as_int()).unwrap_or(0)
    }

    /// Lit la section `gameplay` de basalt.yml (clés `gameplay.<clé>`).
    pub fn read(&mut self, get: &dyn Fn(&str) -> Option<String>) {
        for r in ALL.iter() {
            if let Own(key) = r.store {
                if let Some(v) = get(&format!("gameplay.{}", key))
                    .and_then(|text| RuleValue::parse_like(r.default, &text))
                {
                    self.set(r.name, v);
                }
            }
        }
    }
}

/// GameRulesChanged et la liste des règles de StartGame : (nom en minuscules, valeur) à la
/// suite. Les nombres sont sur 4 octets dans les deux paquets (jeu 1.26 ; voir le lecteur de
/// Sandertv/gophertunnel). `_start_game` ne change plus rien.
pub fn encode(rules: &[(&str, RuleValue)], _start_game: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let varu = |out: &mut Vec<u8>, mut v: u32| loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    };
    varu(&mut out, rules.len() as u32);
    for (name, value) in rules {
        // Le jeu nomme ses règles en minuscules (« showcoordinates »)
        let name = name.to_ascii_lowercase();
        varu(&mut out, name.len() as u32);
        out.extend_from_slice(name.as_bytes());
        out.push(0); // modifiable par le joueur : non
        match value {
            Bool(b) => {
                varu(&mut out, 1);
                out.push(*b as u8);
            }
            Int(n) => {
                // Sur 4 octets, StartGame compris : un varint y décale tout ce qui suit et le
                // jeu refuse le paquet (« Invalid element index », déconnexion au chargement)
                varu(&mut out, 2);
                out.extend_from_slice(&(*n as u32).to_le_bytes());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bedrock_rule_is_listed_once_with_its_default() {
        let mut names: Vec<&str> = ALL.iter().map(|r| r.name).collect();
        names.sort_by_key(|n| n.to_ascii_lowercase());
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        assert_eq!(find("KEEPINVENTORY").map(|r| r.default), Some(Bool(false)));
        assert_eq!(find("randomtickspeed").map(|r| r.default), Some(Int(1)));
        assert_eq!(find("spawnRadius").map(|r| r.default), Some(Int(10)));
        assert!(find("rien").is_none());
        // (chaque règle gardée ici a son explication pour basalt.yml)
        assert!(ALL
            .iter()
            .filter(|r| matches!(r.store, Own(_)))
            .all(|r| !r.doc.is_empty()));
    }

    #[test]
    fn own_rules_are_read_from_the_gameplay_section_and_converted() {
        let mut g = GameRules::default();
        assert!(!g.flag("showCoordinates") && g.number("functionCommandLimit") == 10000);
        g.read(&|k| match k {
            "gameplay.show-coordinates" => Some("true".into()),
            "gameplay.random-tick-speed" => Some("3".into()),
            "gameplay.spawn-radius" => Some("beaucoup".into()),
            _ => None,
        });
        assert!(g.flag("showcoordinates"));
        assert_eq!(g.number("randomTickSpeed"), 3);
        assert_eq!(
            g.number("spawnRadius"),
            10,
            "valeur illisible : défaut gardé"
        );
        assert!(g.set("spawnRadius", Bool(true)) && g.number("spawnRadius") == 1);
        assert!(!g.set("keepInventory", Bool(true)), "gardée ailleurs");
    }

    #[test]
    fn rules_are_encoded_like_the_official_server() {
        let rules = [("pvp", Bool(false)), ("spawnRadius", Int(300))];
        let mut want = vec![2, 3];
        want.extend_from_slice(b"pvp");
        want.extend_from_slice(&[0, 1, 0, 11]);
        want.extend_from_slice(b"spawnradius");
        want.extend_from_slice(&[0, 2]);
        want.extend_from_slice(&300u32.to_le_bytes());
        assert_eq!(encode(&rules, false), want);
        // StartGame : même chose (un varint y faisait refuser le paquet par le jeu)
        assert_eq!(encode(&rules, true), want);
    }
}
