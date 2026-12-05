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
const BUILT_IN: &[(&str, &str)] = &[
    ("en", include_str!("../../lang/en.lang")),
    ("fr", include_str!("../../lang/fr.lang")),
];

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
        RwLock::new(Store {
            langs,
            default: "en".into(),
        })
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
    code.trim()
        .replace('-', "_")
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect()
}

/// Langue du serveur (`language` dans basalt.yml).
pub fn set_default(code: &str) {
    let code = normalize(code);
    let mut s = store().write().unwrap_or_else(|e| e.into_inner());
    let known =
        s.langs.contains_key(&code) || s.langs.contains_key(code.split('_').next().unwrap_or(""));
    if !known {
        warn!(
            "Langue « {} » inconnue (fichiers dans lang/) : anglais",
            code
        );
        s.default = "en".into();
    } else {
        s.default = code;
    }
}

/// La console parle-t-elle une autre langue que le français ? (sans attendre, comme `console`)
pub fn console_translated() -> bool {
    store()
        .try_read()
        .map(|s| !s.default.starts_with("fr"))
        .unwrap_or(false)
}

/// Langue du serveur.
pub fn default_lang() -> String {
    store()
        .read()
        .map(|s| s.default.clone())
        .unwrap_or_else(|_| "en".into())
}

/// Lit les fichiers `.lang` du dossier `dir` (s'il existe) : leurs lignes remplacent ou
/// complètent celles de Basalt. Renvoie les langues lues.
pub fn load_dir(dir: &std::path::Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut read = Vec::new();
    let mut s = store().write().unwrap_or_else(|e| e.into_inner());
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("lang") {
            continue;
        }
        let Some(code) = path.file_stem().and_then(|n| n.to_str()).map(normalize) else {
            continue;
        };
        if std::fs::metadata(&path)
            .map(|m| m.len() > 4 * 1024 * 1024)
            .unwrap_or(true)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        s.langs
            .entry(code.clone())
            .or_default()
            .extend(parse(&text));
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
    [lang, base]
        .iter()
        .find_map(|l| s.langs.get(l).and_then(|m| m.get(key)).cloned())
}

/// Le texte de `key` dans la langue `lang` (vide : celle du serveur), `{0}`, `{1}`…
/// remplacés par `args`.
pub fn tr(lang: &str, key: &str, args: &[&str]) -> String {
    let template = {
        let Ok(s) = store().read() else {
            return key.to_string();
        };
        let lang = normalize(lang);
        let base = lang.split('_').next().unwrap_or("").to_string();
        let default = s.default.clone();
        [lang, base, default, "en".to_string()]
            .iter()
            .find_map(|l| s.langs.get(l).and_then(|m| m.get(key)).cloned())
            .unwrap_or_else(|| key.to_string())
    };
    fill(&template, args)
}

/// Une phrase écrite en français dans le code (réponse de commande, refus…) rendue dans la
/// langue `lang` (vide : celle du serveur). Les fichiers de langue la décrivent par une ligne
/// `say.<phrase française>=<traduction>`, où chaque `{}` de la phrase française tient lieu
/// d'une valeur (pseudo, nombre…), reprise dans la traduction par `{0}`, `{1}`… Sans ligne
/// qui corresponde, la phrase est rendue telle quelle.
pub fn phrase(lang: &str, french: &str) -> String {
    translate("say.", lang, french)
}

/// Une ligne du journal de la console, dans la langue du serveur (`server.language`). Même
/// principe que `phrase`, avec des lignes `log.<phrase française>=<traduction>`. Une ligne
/// sans traduction reste en français.
pub fn console(french: &str) -> String {
    translate("log.", "", french)
}

fn translate(prefix: &str, lang: &str, french: &str) -> String {
    // (sans attendre : le journal peut être écrit pendant que les langues se chargent)
    let Ok(s) = store().try_read() else {
        return french.to_string();
    };
    let lang = normalize(if lang.is_empty() { &s.default } else { lang });
    let base = lang.split('_').next().unwrap_or("").to_string();
    if base == "fr"
        && !s
            .langs
            .get(&lang)
            .or_else(|| s.langs.get(&base))
            .map(|m| m.keys().any(|k| k.starts_with(prefix)))
            .unwrap_or(false)
    {
        return french.to_string();
    }
    // (la langue exacte, sa langue de base, puis l'anglais — sauf pour un joueur français)
    let tables: Vec<&HashMap<String, String>> = [
        lang.as_str(),
        base.as_str(),
        if base == "fr" { "" } else { "en" },
    ]
    .iter()
    .filter_map(|l| s.langs.get(*l))
    .collect();
    let text = french.trim();
    for table in tables {
        if let Some(exact) = table.get(&format!("{}{}", prefix, text)) {
            return exact.clone();
        }
        // La phrase à trous qui colle le mieux : celle qui a le plus de texte fixe
        let mut best: Option<(usize, &String, Vec<&str>)> = None;
        for (key, value) in table.iter() {
            let Some(pattern) = key.strip_prefix(prefix) else {
                continue;
            };
            if !pattern.contains("{}") {
                continue;
            }
            let fixed = pattern.len() - 2 * pattern.matches("{}").count();
            if best.as_ref().map(|b| b.0 >= fixed).unwrap_or(false) {
                continue;
            }
            if let Some(values) = holes(pattern, text) {
                best = Some((fixed, value, values));
            }
        }
        if let Some((_, value, values)) = best {
            // (une valeur peut être elle-même un bout de phrase : « , cycle naturel arrêté »)
            // (ou, dans le journal seulement, une suite de mots : « ramené au sol » ; ce qu'un joueur
            // a écrit n'est jamais traduit)
            let values: Vec<String> = values
                .iter()
                .map(|v| {
                    if v.starts_with(", ") || (prefix == "log." && v.contains(' ')) {
                        table
                            .get(&format!("{}{}", prefix, v.trim()))
                            .cloned()
                            .unwrap_or_else(|| v.to_string())
                    } else {
                        v.to_string()
                    }
                })
                .collect();
            let refs: Vec<&str> = values.iter().map(|v| v.as_str()).collect();
            return fill(value, &refs);
        }
    }
    french.to_string()
}

/// Les valeurs qui remplissent les `{}` de `pattern` pour donner `text` (None : pas la même phrase).
fn holes<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = pattern.split("{}").collect();
    let mut rest = text.strip_prefix(parts[0])?;
    let mut values = Vec::with_capacity(parts.len() - 1);
    for (i, part) in parts.iter().enumerate().skip(1) {
        if i == parts.len() - 1 {
            // (le dernier morceau fixe termine la phrase)
            let value = rest.strip_suffix(part)?;
            values.push(value);
            rest = "";
        } else {
            let at = if part.is_empty() {
                return None;
            } else {
                rest.find(part)?
            };
            values.push(&rest[..at]);
            rest = &rest[at + part.len()..];
        }
    }
    (parts.len() > 1 || rest.is_empty()).then_some(values)
}

/// Remplace `{0}`, `{1}`… (une seule passe : un nom qui contient « {1} » reste tel quel).
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after
            .find('}')
            .and_then(|j| after[..j].parse::<usize>().ok().map(|n| (j, n)))
        {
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

    /// Le journal de la console suit la langue du serveur (l'anglais par défaut) ; une ligne
    /// sans traduction reste telle quelle.
    #[test]
    fn console_lines_follow_the_language_of_the_server() {
        assert_eq!(console("Alex a rejoint la partie"), "Alex joined the game");
        assert_eq!(console("Alex : tient en l'air sans raison (pieds à la hauteur 71.5, 1 fois) — ramené au sol"), "Alex: stays in the air for no reason (feet at height 71.5, seen 1 time(s)) — brought back to the ground");
        assert_eq!(
            console("Joueur introuvable : Alex"),
            "Player not found: Alex"
        );
        assert_eq!(
            console("  stop      arrête le serveur"),
            "stop      stops the server"
        );
        assert_eq!(
            console("Monde « world » enregistré (12 chunks écrits)"),
            "World \"world\" saved (12 chunks written)"
        );
        assert_eq!(
            console("Basalt 0.1.1 — serveur Minecraft Bedrock"),
            "Basalt 0.1.1 — Minecraft Bedrock server"
        );
        assert_eq!(
            console("Une ligne que personne n'a traduite"),
            "Une ligne que personne n'a traduite"
        );
    }

    #[test]
    fn french_sentences_are_translated_with_their_values() {
        assert_eq!(
            phrase("en_US", "Mode de jeu de Alex défini sur creative"),
            "Set Alex's game mode to creative"
        );
        assert_eq!(
            phrase("en", "§cObjet inconnu : truc"),
            "§cUnknown item: truc"
        );
        // La phrase la plus précise l'emporte, et un bout de phrase en valeur est traduit
        assert_eq!(
            phrase("en", "Météo : rain (encore 12 s, cycle naturel arrêté)"),
            "Weather: rain (12 s left, natural cycle stopped)"
        );
        assert_eq!(phrase("en", "Météo : rain"), "Weather: rain");
        assert_eq!(
            phrase("en", "Alex téléporté en 1.50, 64.00, -3.25"),
            "Teleported Alex to 1.50, 64.00, -3.25"
        );
        // Un joueur français, ou une phrase inconnue : telle quelle
        assert_eq!(
            phrase("fr_FR", "§cObjet inconnu : truc"),
            "§cObjet inconnu : truc"
        );
        assert_eq!(
            phrase("en", "Une phrase que personne n'a traduite"),
            "Une phrase que personne n'a traduite"
        );
        // Langue sans traduction : l'anglais
        assert_eq!(phrase("de_DE", "Bloc placé"), "Block placed");
        // Ce qu'un joueur écrit n'est pas traduit
        assert_eq!(
            phrase("en", "§7§oAlex vous chuchote : Bloc placé"),
            "§7§oAlex whispers to you: Bloc placé"
        );
    }

    #[test]
    fn texts_follow_the_language_with_fallbacks() {
        assert_eq!(tr("fr_FR", "death.drown", &["Alex"]), "Alex s'est noyé");
        assert_eq!(tr("en_US", "death.drown", &["Alex"]), "Alex drowned");
        // Langue inconnue : celle du serveur (anglais par défaut)
        assert_eq!(tr("xx_YY", "death.drown", &["Alex"]), "Alex drowned");
        assert_eq!(tr("fr", "pas.une.clef", &[]), "pas.une.clef");
        // Les noms ne passent pas d'une langue à l'autre
        assert_eq!(
            exact("en_GB", "killer.un zombie").as_deref(),
            Some("Zombie")
        );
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
        for k in en.keys().filter(|k| {
            !k.starts_with("killer.") && !k.starts_with("say.") && !k.starts_with("log.")
        }) {
            assert!(fr.contains_key(k), "fr.lang : {} manque", k);
        }
    }
}
