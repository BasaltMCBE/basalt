//! Nom et description propres à un objet (renommé à l'enclume, ou nommé par un plugin).
//!
//! Une pile d'objets reste une valeur simple à copier : elle ne porte qu'un numéro, qui
//! désigne ici son nom et ses lignes de description. Le numéro ne vaut que pour la durée du
//! serveur : les sauvegardes écrivent le texte lui-même, jamais le numéro.

use std::sync::RwLock;

/// (nom, lignes de description) ; le numéro d'une étiquette est son rang plus un.
static TABLE: RwLock<Vec<(String, Vec<String>)>> = RwLock::new(Vec::new());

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
    let Ok(mut table) = TABLE.write() else { return 0 };
    if let Some(i) = table.iter().position(|e| e.0 == name && e.1 == lore) {
        return i as u32 + 1;
    }
    if table.len() >= LIMIT {
        return 0;
    }
    table.push((name, lore));
    table.len() as u32
}

/// Le nom et la description que désigne ce numéro.
pub fn get(id: u32) -> Option<(String, Vec<String>)> {
    if id == 0 {
        return None;
    }
    TABLE.read().ok()?.get(id as usize - 1).cloned()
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
