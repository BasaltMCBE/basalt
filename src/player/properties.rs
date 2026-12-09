//! Propriétés de joueur déclarées par les plugins (`server.playerProperties.define`).
//!
//! Le jeu connaît des propriétés d'entité (des nombres entiers bornés) que les packs de
//! ressources lisent en Molang avec `query.property('nom')`. Basalt annonce au jeu, à
//! l'arrivée de chaque joueur, celles déclarées pour `minecraft:player` (dans StartGame : le jeu
//! ignore un SyncActorProperty pour `minecraft:player`),
//! puis envoie leur valeur pour chaque joueur : à son apparition chez les autres (AddPlayer)
//! et à chaque changement (SetActorData), à lui-même comme aux autres. Un pack peut ainsi
//! dessiner un joueur autrement selon une valeur choisie par un plugin.

use std::sync::Mutex;

/// Au plus 32 propriétés de joueur
pub const MAX: usize = 32;

/// (nom, minimum, maximum), dans l'ordre de déclaration : c'est leur numéro pour le jeu.
static LIST: Mutex<Vec<(String, i32, i32)>> = Mutex::new(Vec::new());

fn valid_name(name: &str) -> bool {
    let Some((ns, rest)) = name.split_once(':') else {
        return false;
    };
    !ns.is_empty()
        && !rest.is_empty()
        && ns != "minecraft"
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ':' | '.'))
}

/// Déclare (ou redéclare avec d'autres bornes) une propriété entière. Refusée : nom sans
/// espace de noms (`monplugin:nom`), espace `minecraft`, bornes inversées, plus de place.
pub fn define(name: &str, min: i32, max: i32) -> bool {
    if !valid_name(name) || min > max {
        return false;
    }
    let mut list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = list.iter_mut().find(|e| e.0 == name) {
        e.1 = min;
        e.2 = max;
        return true;
    }
    if list.len() >= MAX {
        return false;
    }
    list.push((name.to_string(), min, max));
    true
}

/// Numéro de la propriété pour le jeu, et la valeur ramenée dans ses bornes.
pub fn resolve(name: &str, value: f64) -> Option<(u32, i32)> {
    let list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let i = list.iter().position(|e| e.0 == name)?;
    let (_, min, max) = list[i];
    let v = if value.is_finite() {
        value.round()
    } else {
        0.0
    };
    Some((i as u32, (v.clamp(min as f64, max as f64)) as i32))
}

/// `reload` : les propriétés des plugins sont oubliées.
pub fn clear_all() {
    LIST.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Les propriétés de `minecraft:player`, s'il y en a : le compound NBT réseau qui va dans
/// StartGame (même forme que le corps d'un SyncActorProperty).
pub fn sync_packet() -> Option<Vec<u8>> {
    let list = LIST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if list.is_empty() {
        return None;
    }
    let ints: Vec<(&str, i32, i32)> = list.iter().map(|(n, a, b)| (n.as_str(), *a, *b)).collect();
    Some(crate::network::protocol::bedrock::actor_property_ints(
        "minecraft:player",
        &ints,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_bounds() {
        assert!(!define("sans_espace", 0, 3));
        assert!(!define("minecraft:x", 0, 3));
        assert!(!define("test:inverse", 3, 0));
        assert!(define("test:armure", 0, 3));
        let (i, v) = resolve("test:armure", 9.0).unwrap();
        assert_eq!(v, 3);
        assert_eq!(resolve("test:armure", -2.0).unwrap(), (i, 0));
        assert!(resolve("test:inconnue", 1.0).is_none());
        assert!(sync_packet().is_some());
    }
}
