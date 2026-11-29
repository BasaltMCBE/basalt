//! Nom et description propres à un objet (renommé à l'enclume, ou nommé par un plugin).
//!
//! Une pile d'objets reste une valeur simple à copier : elle ne porte qu'un numéro, qui
//! désigne ici son nom et ses lignes de description. Le numéro ne vaut que pour la durée du
//! serveur : les sauvegardes écrivent le texte lui-même, jamais le numéro.

use std::collections::HashMap;
use std::sync::RwLock;

type Label = (String, Vec<String>);

/// (nom, lignes de description) ; le numéro d'une étiquette est son rang plus un. À côté, le
/// numéro de chaque étiquette déjà connue : sans lui, chaque nouveau nom obligeait à relire
/// toute la table, et un joueur renommant sans fin aurait ralenti le serveur.
static TABLE: RwLock<(Vec<Label>, Option<HashMap<Label, u32>>)> = RwLock::new((Vec::new(), None));

/// Étiquettes différentes gardées au plus (au-delà, l'objet reste sans nom).
const LIMIT: usize = 1_000_000;
/// Longueur d'un nom ou d'une ligne, et nombre de lignes, au plus.
pub const NAME_MAX: usize = 50;
pub const LORE_MAX: usize = 16;

/// Le numéro de cette étiquette (0 : ni nom ni description).
pub fn intern(name: &str, lore: &[String]) -> u32 {
    let clip = |s: &str| s.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect::<String>();
    let name = clip(name.trim());
    let lore: Vec<String> = lore.iter().take(LORE_MAX).map(|l| clip(l)).collect();
    if name.is_empty() && lore.is_empty() {
        return 0;
    }
    let Ok(mut guard) = TABLE.write() else { return 0 };
    let (table, index) = &mut *guard;
    let index = index.get_or_insert_with(HashMap::new);
    let key = (name, lore);
    if let Some(id) = index.get(&key) {
        return *id;
    }
    if table.len() >= LIMIT {
        return 0;
    }
    table.push(key.clone());
    let id = table.len() as u32;
    index.insert(key, id);
    id
}

/// Le nom et la description que désigne ce numéro.
pub fn get(id: u32) -> Option<(String, Vec<String>)> {
    if id == 0 {
        return None;
    }
    TABLE.read().ok()?.0.get(id as usize - 1).cloned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_label_keeps_its_number_and_its_text() {
        let a = super::intern("  Lame de test 91  ", &[]);
        assert!(a > 0);
        assert_eq!(super::intern("Lame de test 91", &[]), a);
        assert_eq!(super::get(a), Some(("Lame de test 91".to_string(), vec![])));
        let b = super::intern("Lame de test 91", &["ligne".to_string()]);
        assert_ne!(a, b);
        assert_eq!(super::intern("", &[]), 0);
        assert_eq!(super::get(0), None);
        // (un nom trop long est coupé)
        let long = super::intern(&"x".repeat(200), &[]);
        assert_eq!(super::get(long).unwrap().0.chars().count(), super::NAME_MAX);
    }
}
