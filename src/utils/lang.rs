//! Langues des messages : fichiers `lang/<code>.lang` (« clé=valeur »).
//!
//! L'anglais et le français sont intégrés à Basalt. Un dossier `lang` à côté du serveur
//! peut les compléter ou les remplacer ligne par ligne, et ajouter d'autres langues
//! (`de.lang`, `es.lang`…). Chaque joueur reçoit les messages dans la langue de son jeu
//! (« LanguageCode » qu'il envoie à la connexion, `fr_FR` par exemple) si Basalt l'a, sinon
//! dans celle du serveur (`language` dans basalt.yml, anglais par défaut).
//!
//! Ordre de recherche d'un texte : la langue exacte (`fr_ca`), sa langue de base (`fr`), la
//! langue du serveur, l'anglais, puis la clé elle-même.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Langues intégrées
const BUILT_IN: &[(&str, &str)] = &[("en", include_str!("../../lang/en.lang")), ("fr", include_str!("../../lang/fr.lang"))];

struct Store {
    langs: HashMap<String, HashMap<String, String>>,
    default: String,
}

fn store() -> &'static RwLock<Store> {
    static STORE: OnceLock<RwLock<Store>> = OnceLock::new();
    STORE.get_or_init(|| {
        let mut langs = HashMap::new();
        for (code, text) in BUILT_IN {
            langs.insert(code.to_string(), parse(text));
        }
        RwLock::new(Store { langs, default: "en".into() })
    })
}

/// Lignes « clé=valeur » d'un fichier (commentaires `#` et lignes vides ignorés).
fn parse(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim_start().starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if !k.is_empty() {
                out.insert(k.to_string(), v.to_string());
            }
        }
    }
    out
}

/// Code de langue sous sa forme commune : « fr_FR » -> « fr_fr », « en-US » -> « en_us ».
pub fn normalize(code: &str) -> String {
    code.trim().replace('-', "_").to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(16).collect()
}

/// Langue du serveur (`language` dans basalt.yml).
pub fn set_default(code: &str) {
    let code = normalize(code);
    let mut s = store().write().unwrap_or_else(|e| e.into_inner());
    let known = s.langs.contains_key(&code) || s.langs.contains_key(code.split('_').next().unwrap_or(""));
    if !known {
        warn!("Langue « {} » inconnue (fichiers dans lang/) : anglais", code);
        s.default = "en".into();
    } else {
        s.default = code;
    }
}

/// Langue du serveur.
pub fn default_lang() -> String {
    store().read().map(|s| s.default.clone()).unwrap_or_else(|_| "en".into())
}

/// Lit les fichiers `.lang` du dossier `dir` (s'il existe) : leurs lignes remplacent ou
/// complètent celles de Basalt. Renvoie les langues lues.
pub fn load_dir(dir: &std::path::Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut read = Vec::new();
    let mut s = store().write().unwrap_or_else(|e| e.into_inner());
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("lang") {
            continue;
        }
        let Some(code) = path.file_stem().and_then(|n| n.to_str()).map(normalize) else { continue };
        if std::fs::metadata(&path).map(|m| m.len() > 4 * 1024 * 1024).unwrap_or(true) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        s.langs.entry(code.clone()).or_default().extend(parse(&text));
        read.push(code);
    }
    read.sort();
    read
}

/// Le texte de `key` dans cette langue, sans repli sur une autre (pour les noms).
pub fn exact(lang: &str, key: &str) -> Option<String> {
    let s = store().read().ok()?;
    let lang = normalize(lang);
    let base = lang.split('_').next().unwrap_or("").to_string();
    [lang, base].iter().find_map(|l| s.langs.get(l).and_then(|m| m.get(key)).cloned())
}

/// Le texte de `key` dans la langue `lang` (vide : celle du serveur), `{0}`, `{1}`…
/// remplacés par `args`.
pub fn tr(lang: &str, key: &str, args: &[&str]) -> String {
    let template = {
        let Ok(s) = store().read() else { return key.to_string() };
        let lang = normalize(lang);
        let base = lang.split('_').next().unwrap_or("").to_string();
        let default = s.default.clone();
        [lang, base, default, "en".to_string()].iter().find_map(|l| s.langs.get(l).and_then(|m| m.get(key)).cloned()).unwrap_or_else(|| key.to_string())
    };
    fill(&template, args)
}

/// Remplace `{0}`, `{1}`… (une seule passe : un nom qui contient « {1} » reste tel quel).
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}').and_then(|j| after[..j].parse::<usize>().ok().map(|n| (j, n))) {
            Some((j, n)) if n < args.len() => {
                out.push_str(args[n]);
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_follow_the_language_with_fallbacks() {
        assert_eq!(tr("fr_FR", "death.drown", &["Alex"]), "Alex s'est noyé");
        assert_eq!(tr("en_US", "death.drown", &["Alex"]), "Alex drowned");
        // Langue inconnue : celle du serveur (anglais par défaut)
        assert_eq!(tr("xx_YY", "death.drown", &["Alex"]), "Alex drowned");
        assert_eq!(tr("fr", "pas.une.clef", &[]), "pas.une.clef");
        // Les noms ne passent pas d'une langue à l'autre
        assert_eq!(exact("en_GB", "killer.un zombie").as_deref(), Some("Zombie"));
        assert_eq!(exact("fr_FR", "killer.un zombie"), None);
    }

    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(fill("{0} a tué {1}", &["A{1}", "B"]), "A{1} a tué B");
        assert_eq!(fill("{x} {9} {0}", &["a"]), "{x} {9} a");
        assert_eq!(normalize("en-US"), "en_us");
    }

    #[test]
    fn every_language_has_every_key() {
        let s = store().read().unwrap();
        let en = &s.langs["en"];
        let fr = &s.langs["fr"];
        for k in en.keys().filter(|k| !k.starts_with("killer.")) {
            assert!(fr.contains_key(k), "fr.lang : {} manque", k);
        }
    }
}
