//! Nom et description propres à un objet (renommé à l'enclume, ou nommé par un plugin).
//!
//! Une pile d'objets reste une valeur simple à copier : elle ne porte qu'un numéro, qui
//! désigne ici son nom et ses lignes de description. Le numéro ne vaut que pour la durée du
//! serveur : les sauvegardes écrivent le texte lui-même, jamais le numéro.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

/// Un texte gardé une seule fois, partagé par toutes les étiquettes qui le portent.
type Shared = Arc<str>;
type Label = (Shared, Vec<Shared>);

/// (nom, lignes de description) ; le numéro d'une étiquette est son rang plus un. À côté, le
/// numéro de chaque étiquette déjà connue : sans lui, chaque nouveau nom obligeait à relire
/// toute la table, et un joueur renommant sans fin aurait ralenti le serveur.
///
/// Chaque texte (nom, ligne, page de livre) n'est gardé qu'une fois : un livre de 50 pages
/// dont on change une page ne coûte que la page changée. Avant, chaque modification d'un
/// livre et plume recopiait le livre entier dans une nouvelle étiquette, jamais libérée : un
/// joueur faisait grimper la mémoire du serveur de plusieurs Go en quelques secondes.
#[derive(Default)]
struct Table {
    labels: Vec<Label>,
    index: HashMap<Label, u32>,
    texts: HashSet<Shared>,
    /// Mémoire occupée (approximative), pour la plafonner
    bytes: usize,
}

static TABLE: RwLock<Option<Table>> = RwLock::new(None);

/// Étiquettes différentes gardées au plus (au-delà, l'objet reste sans nom).
const LIMIT: usize = 1_000_000;
/// Mémoire occupée par les étiquettes, au plus (au-delà, plus de nouvelle étiquette).
const BYTES_LIMIT: usize = 256 * 1024 * 1024;
/// Longueur d'un nom ou d'une ligne, et nombre de lignes, au plus.
pub const NAME_MAX: usize = 50;
pub const LORE_MAX: usize = 16;

/// Un livre (livre et plume, ou livre écrit et signé). Il voyage dans les lignes de
/// description de l'objet, sous une forme que seul Basalt lit (`book_lore`) : ainsi toutes les
/// sauvegardes qui gardent le nom et la description d'un objet gardent aussi ses pages, et le
/// jeu ne voit que les pages (voir `bedrock::item_extra_with`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Book {
    pub signed: bool,
    pub title: String,
    pub author: String,
    pub pages: Vec<String>,
    /// Livre écrit : 0 l'original, 1 sa copie, 2 la copie d'une copie (qui ne se copie plus)
    pub generation: u8,
}

/// Première ligne d'un livre rangé dans la description (caractères à usage privé : jamais
/// tapés ni montrés).
const BOOK_MARK: &str = "\u{E000}book";
const SIGNED_MARK: &str = "\u{E000}signed";
/// Saut de ligne dans une page (la description n'en garde pas).
const NEWLINE: char = '\u{E001}';
/// Pages et longueur d'une page, au plus (comme le jeu Bedrock) ; titre.
pub const PAGES_MAX: usize = 50;
pub const PAGE_MAX: usize = 256;
pub const TITLE_MAX: usize = 32;

/// Les lignes de description qui portent ce livre.
pub fn book_lore(b: &Book) -> Vec<String> {
    let clip = |s: &str, n: usize| {
        s.chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .take(n)
            .map(|c| if c == '\n' { NEWLINE } else { c })
            .collect::<String>()
    };
    // (une copie porte sa génération après la marque : « signed1 », « signed2 »)
    let mark = match (b.signed, b.generation) {
        (false, _) => BOOK_MARK.to_string(),
        (true, 0) => SIGNED_MARK.to_string(),
        (true, g) => format!("{SIGNED_MARK}{}", g.min(3)),
    };
    let mut lore = vec![mark, clip(&b.title, TITLE_MAX), clip(&b.author, NAME_MAX)];
    lore.extend(b.pages.iter().take(PAGES_MAX).map(|p| clip(p, PAGE_MAX)));
    lore
}

/// Le livre que portent ces lignes de description, s'il y en a un.
pub fn read_book(lore: &[String]) -> Option<Book> {
    let first = lore.first().map(|l| l.as_str()).unwrap_or("");
    let (signed, generation) = match first {
        BOOK_MARK => (false, 0),
        SIGNED_MARK => (true, 0),
        _ => match first
            .strip_prefix(SIGNED_MARK)
            .and_then(|g| g.parse::<u8>().ok())
        {
            Some(g) => (true, g.min(3)),
            None => return None,
        },
    };
    let line = |i: usize| lore.get(i).cloned().unwrap_or_default();
    Some(Book {
        signed,
        title: line(1),
        author: line(2),
        pages: lore
            .iter()
            .skip(3)
            .take(PAGES_MAX)
            .map(|p| p.replace(NEWLINE, "\n"))
            .collect(),
        generation,
    })
}

/// Le livre de l'objet qui porte cette étiquette.
pub fn book(id: u32) -> Option<Book> {
    get(id).and_then(|(_, lore)| read_book(&lore))
}

/// L'étiquette d'un objet qui garde son nom et porte désormais ce livre.
/// Table des étiquettes pleine : l'objet garde son étiquette d'avant (le livre ne perd pas
/// ses pages).
pub fn with_book(id: u32, b: &Book) -> u32 {
    let name = get(id).map(|l| l.0).unwrap_or_default();
    match intern(&name, &book_lore(b)) {
        0 => id,
        n => n,
    }
}

/// Couleur d'une armure de cuir teinte : une ligne de description que seul Basalt lit
/// (« \u{E000}color RRGGBB ») ; le jeu reçoit « customColor » à la place.
const COLOR_MARK: &str = "\u{E000}color ";

/// Numéro de carte d'une carte remplie : une ligne « \u{E000}map N » ; le jeu reçoit
/// « map_uuid » à la place.
const MAP_MARK: &str = "\u{E000}map ";

/// Numéro de suivi d'une boussole de magnétite : une ligne « \u{E000}lodestone N » ; le jeu
/// reçoit « trackingHandle ».
const LODESTONE_MARK: &str = "\u{E000}lodestone ";

pub fn read_lodestone(lore: &[String]) -> Option<i32> {
    lore.iter()
        .find_map(|l| l.strip_prefix(LODESTONE_MARK))
        .and_then(|n| n.parse().ok())
}

/// L'étiquette d'une boussole de magnétite qui porte ce numéro de suivi.
pub fn with_lodestone(id: u32, handle: i32) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!("{}{}", LODESTONE_MARK, handle));
    intern(&name, &lore)
}

/// Fusée et étoile de feu d'artifice : « \u{E000}rocket vol explosion… » et
/// « \u{E000}star explosion » (voir `item::firework`) ; le jeu reçoit « Fireworks » et
/// « FireworksItem ».
const ROCKET_MARK: &str = "\u{E000}rocket ";
const STAR_MARK: &str = "\u{E000}star ";

pub fn read_rocket(lore: &[String]) -> Option<crate::item::firework::Rocket> {
    lore.iter()
        .find_map(|l| l.strip_prefix(ROCKET_MARK))
        .and_then(crate::item::firework::rocket_from)
}

pub fn read_star(lore: &[String]) -> Option<crate::item::firework::Explosion> {
    lore.iter()
        .find_map(|l| l.strip_prefix(STAR_MARK))
        .and_then(crate::item::firework::explosion_from)
}

/// La fusée de l'objet qui porte cette étiquette.
pub fn rocket(id: u32) -> Option<crate::item::firework::Rocket> {
    get(id).and_then(|(_, lore)| read_rocket(&lore))
}

/// L'étoile de l'objet qui porte cette étiquette.
pub fn star(id: u32) -> Option<crate::item::firework::Explosion> {
    get(id).and_then(|(_, lore)| read_star(&lore))
}

/// L'étiquette d'une fusée qui garde son nom et sa description.
pub fn with_rocket(id: u32, r: &crate::item::firework::Rocket) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!(
        "{}{}",
        ROCKET_MARK,
        crate::item::firework::rocket_text(r)
    ));
    intern(&name, &lore)
}

/// L'étiquette d'une étoile qui garde son nom et sa description.
pub fn with_star(id: u32, e: &crate::item::firework::Explosion) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!(
        "{}{}",
        STAR_MARK,
        crate::item::firework::explosion_text(e)
    ));
    intern(&name, &lore)
}

/// Objet incassable : une ligne « \u{E000}unbreakable » ; il ne s'use plus. Le jeu reçoit
/// « Unbreakable ».
pub const UNBREAKABLE_MARK: &str = "\u{E000}unbreakable";

pub fn read_unbreakable(lore: &[String]) -> bool {
    lore.iter().any(|l| l == UNBREAKABLE_MARK)
}

/// L'objet qui porte cette étiquette est-il incassable ?
pub fn unbreakable(id: u32) -> bool {
    id != 0
        && get(id)
            .map(|(_, lore)| read_unbreakable(&lore))
            .unwrap_or(false)
}

/// La même étiquette, l'objet rendu incassable (ou de nouveau cassable). Les autres données
/// (nom, description, livre, couleur…) restent.
pub fn with_unbreakable(id: u32, on: bool) -> u32 {
    let (name, mut lore) = get(id).unwrap_or_default();
    lore.retain(|l| l != UNBREAKABLE_MARK);
    if on {
        lore.truncate(LORE_MAX - 1);
        lore.push(UNBREAKABLE_MARK.to_string());
    }
    intern(&name, &lore)
}

/// Numéro d'un sac : une ligne « \u{E000}bundle N » ; son contenu est gardé par le serveur
/// (`bundles.txt`), le jeu reçoit « bundle_id ».
const BUNDLE_MARK: &str = "\u{E000}bundle ";

/// Le numéro de sac rangé dans ces lignes de description.
pub fn read_bundle(lore: &[String]) -> Option<u32> {
    lore.iter()
        .find_map(|l| l.strip_prefix(BUNDLE_MARK))
        .and_then(|n| n.parse().ok())
}

/// L'étiquette d'un sac qui porte ce numéro.
pub fn with_bundle(id: u32, bundle: u32) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!("{}{}", BUNDLE_MARK, bundle));
    intern(&name, &lore)
}

/// Le numéro du sac qui porte cette étiquette.
pub fn bundle(id: u32) -> Option<u32> {
    get(id).and_then(|(_, lore)| read_bundle(&lore))
}

/// Ces lignes de description avec la marque d'un sac (numéro 0 : pas encore servi).
pub fn bundle_lore(lore: &[String], bundle: u32) -> Vec<String> {
    let mut lore = kept_lore(lore);
    lore.push(format!("{}{}", BUNDLE_MARK, bundle));
    lore
}

/// Le numéro de carte rangé dans ces lignes de description.
pub fn read_map(lore: &[String]) -> Option<i64> {
    lore.iter()
        .find_map(|l| l.strip_prefix(MAP_MARK))
        .and_then(|n| n.parse().ok())
}

/// L'étiquette d'une carte remplie qui porte ce numéro.
pub fn with_map(id: u32, map: i64) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!("{}{}", MAP_MARK, map));
    intern(&name, &lore)
}

/// Le numéro de la carte qui porte cette étiquette.
pub fn map(id: u32) -> Option<i64> {
    get(id).and_then(|(_, lore)| read_map(&lore))
}

/// La couleur (0xRRGGBB) rangée dans ces lignes de description.
pub fn read_color(lore: &[String]) -> Option<u32> {
    lore.iter()
        .find_map(|l| l.strip_prefix(COLOR_MARK))
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .map(|c| c & 0xffffff)
}

/// Les lignes visibles, et la marque « incassable » si l'objet la porte : ce qu'on garde
/// quand une autre donnée de l'objet change (couleur, numéro de sac…).
fn kept_lore(lore: &[String]) -> Vec<String> {
    let mut kept = shown_lore(lore);
    if read_unbreakable(lore) {
        kept.push(UNBREAKABLE_MARK.to_string());
    }
    kept
}

/// Les lignes de description sans celles que seul Basalt lit.
pub fn shown_lore(lore: &[String]) -> Vec<String> {
    lore.iter()
        .filter(|l| {
            !l.starts_with(COLOR_MARK)
                && !l.starts_with(MAP_MARK)
                && !l.starts_with(BUNDLE_MARK)
                && !l.starts_with(LODESTONE_MARK)
                && !l.starts_with(ROCKET_MARK)
                && !l.starts_with(STAR_MARK)
                && l.as_str() != UNBREAKABLE_MARK
        })
        .cloned()
        .collect()
}

/// La couleur de l'objet qui porte cette étiquette.
pub fn color(id: u32) -> Option<u32> {
    get(id).and_then(|(_, lore)| read_color(&lore))
}

/// L'étiquette d'un objet qui garde son nom et sa description, teint de cette couleur.
pub fn with_color(id: u32, rgb: u32) -> u32 {
    let (name, lore) = get(id).unwrap_or_default();
    let mut lore = kept_lore(&lore);
    lore.truncate(LORE_MAX - 1);
    lore.push(format!("{}{:06x}", COLOR_MARK, rgb & 0xffffff));
    intern(&name, &lore)
}

/// Le numéro de cette étiquette (0 : ni nom ni description).
pub fn intern(name: &str, lore: &[String]) -> u32 {
    let clip = |s: &str| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(NAME_MAX)
            .collect::<String>()
    };
    let name = clip(name.trim());
    // (un livre garde toutes ses pages)
    let lore: Vec<String> = match read_book(lore) {
        Some(b) => book_lore(&b),
        None => lore.iter().take(LORE_MAX).map(|l| clip(l)).collect(),
    };
    if name.is_empty() && lore.is_empty() {
        return 0;
    }
    let Ok(mut guard) = TABLE.write() else {
        return 0;
    };
    let table = guard.get_or_insert_with(Table::default);
    // Les textes déjà connus sont repris tels quels ; les nouveaux ne sont comptés (et
    // gardés) que si l'étiquette est vraiment nouvelle
    let mut fresh = 0;
    let mut share = |t: String| match table.texts.get(t.as_str()) {
        Some(known) => known.clone(),
        None => {
            fresh += t.len() + 32;
            Shared::from(t)
        }
    };
    let name = share(name);
    let lore: Vec<Shared> = lore.into_iter().map(&mut share).collect();
    let key = (name, lore);
    if let Some(id) = table.index.get(&key) {
        return *id;
    }
    // (le nom, la liste des lignes, et l'entrée de l'index)
    let cost = fresh + 96 + key.1.len() * 32;
    if table.labels.len() >= LIMIT || table.bytes + cost > BYTES_LIMIT {
        return 0;
    }
    table.bytes += cost;
    for t in std::iter::once(&key.0).chain(key.1.iter()) {
        if !table.texts.contains(t) {
            table.texts.insert(t.clone());
        }
    }
    table.labels.push(key.clone());
    let id = table.labels.len() as u32;
    table.index.insert(key, id);
    id
}

/// Le nom et la description que désigne ce numéro.
pub fn get(id: u32) -> Option<(String, Vec<String>)> {
    if id == 0 {
        return None;
    }
    let guard = TABLE.read().ok()?;
    let (name, lore) = guard.as_ref()?.labels.get(id as usize - 1)?;
    Some((
        name.to_string(),
        lore.iter().map(|l| l.to_string()).collect(),
    ))
}

/// Mémoire occupée par les étiquettes (approximative, en octets).
pub fn memory() -> usize {
    TABLE
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(|t| t.bytes))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn editing_one_page_of_a_long_book_only_costs_that_page() {
        let mut b = super::Book::default();
        b.pages = (0..super::PAGES_MAX)
            .map(|i| format!("{:x<255}", format!("page partagée {} ", i)))
            .collect();
        let first = super::with_book(0, &b);
        assert!(first != 0);
        let before = super::memory();
        for n in 0..1000 {
            b.pages[49] = format!("{:y<255}", n);
            assert!(super::with_book(first, &b) != 0);
        }
        // (avant : chaque modification gardait une copie du livre entier, plus de 25 Ko)
        let grew = super::memory() - before;
        assert!(
            grew < 1000 * 2500,
            "{} octets pour 1000 modifications",
            grew
        );
        // Le livre se relit en entier
        assert_eq!(
            super::book(super::with_book(first, &b)).unwrap().pages,
            b.pages
        );
    }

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
        // Un livre : toutes ses pages, et ses sauts de ligne
        let mut pages: Vec<String> = (0..30).map(|i| format!("page {}", i)).collect();
        pages[0] = "ligne 1\nligne 2".into();
        let b = super::Book {
            signed: true,
            title: "Titre".into(),
            author: "Steve".into(),
            pages,
            generation: 0,
        };
        let id = super::intern("", &super::book_lore(&b));
        assert_eq!(super::book(id), Some(b.clone()));
        // Une copie de copie garde sa génération
        let copy = super::Book {
            generation: 2,
            ..b.clone()
        };
        assert_eq!(
            super::book(super::intern("", &super::book_lore(&copy))).map(|b| b.generation),
            Some(2)
        );
        assert_eq!(super::read_book(&super::get(id).unwrap().1), Some(b));
        assert_eq!(super::book(a), None);
        let long = super::intern(&"x".repeat(200), &[]);
        assert_eq!(super::get(long).unwrap().0.chars().count(), super::NAME_MAX);
    }
}
