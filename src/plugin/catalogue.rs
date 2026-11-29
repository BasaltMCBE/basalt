//! Installation d'un plugin depuis le catalogue du site de Basalt.
//!
//! `plugin install <Nom>` dans la console : le serveur demande au site (`catalogue` dans la
//! section `plugins` de basalt.yml) la dernière version **validée** du plugin, la télécharge,
//! vérifie son empreinte SHA-256, et la range dans `plugins/<Nom>/`. Le site ne publie un
//! plugin qu'après relecture ; l'empreinte garantit que l'archive reçue est bien celle-là.
//!
//! Le téléchargement passe par `curl`, comme celui des clés Xbox. Il se fait sur un fil à part :
//! le jeu continue pendant ce temps. Les fichiers déjà présents d'un plugin mis à jour sont
//! remplacés, ses données (`plugin_data/`) ne sont jamais touchées.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::{self, Value};

/// Taille maximale de l'archive d'un plugin
const MAX_ZIP: usize = 10 * 1024 * 1024;

/// Ce que le site dit d'un plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Fiche {
    pub nom: String,
    pub version: String,
    pub sha256: String,
    /// Chemin du téléchargement sur le site (« /api/plugins/Nom/1.0.0/telecharger »)
    pub telecharger: String,
}

/// Un nom de plugin acceptable : lettres, chiffres, « _ » et « - ».
pub fn nom_valide(nom: &str) -> bool {
    !nom.is_empty() && nom.len() <= 64 && nom.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// L'adresse du site, propre : https, ou http pour la machine elle-même (essais).
pub fn site_valide(site: &str) -> Result<String, String> {
    let site = site.trim().trim_end_matches('/');
    let local = site.starts_with("http://127.0.0.1") || site.starts_with("http://localhost");
    if site.is_empty() {
        return Err("aucun catalogue : mettez l'adresse du site dans basalt.yml (section plugins, catalogue)".into());
    }
    if !(site.starts_with("https://") || local) || site.contains('@') || site.contains('\\') || site.len() > 200 || !site.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!("adresse du catalogue refusée : {} (https:// attendu)", crate::log::clean(site, 100)));
    }
    Ok(site.to_string())
}

/// Lit la réponse du site pour un plugin.
pub fn lire_fiche(doc: &Value) -> Result<Fiche, String> {
    if let Some(e) = doc.get("erreur").and_then(|e| e.as_str()) {
        return Err(e.to_string());
    }
    let champ = |k: &str| doc.get(k).and_then(|v| v.as_str()).map(|s| s.to_string()).ok_or_else(|| format!("réponse du catalogue incomplète ({} absent)", k));
    let fiche = Fiche { nom: champ("nom")?, version: champ("version")?, sha256: champ("sha256")?.to_ascii_lowercase(), telecharger: champ("telecharger")? };
    if !nom_valide(&fiche.nom) || fiche.sha256.len() != 64 || !fiche.sha256.bytes().all(|b| b.is_ascii_hexdigit()) || !fiche.telecharger.starts_with("/api/plugins/") || fiche.telecharger.contains("..") {
        return Err("réponse du catalogue invalide".into());
    }
    Ok(fiche)
}

fn curl(url: &str, limite: usize) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https,http", "--max-time", "60", "--max-filesize"])
        .arg(limite.to_string())
        .arg(url)
        .output()
        .map_err(|e| format!("impossible de lancer curl ({})", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // (404 : le site ne connaît pas ce plugin, ou il n'a pas encore de version validée)
        if err.contains("404") {
            return Err("plugin introuvable dans le catalogue (ou aucune version validée)".into());
        }
        return Err(format!("échec du téléchargement : {}", crate::log::clean(err.trim(), 200)));
    }
    Ok(out.stdout)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// Les fichiers de l'archive, vérifiés : une fiche `plugin.yml` à la racine, son code dans
/// `src/`, et rien qui sorte du dossier.
pub fn verifier_archive(zip: &[u8], nom: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let fichiers = crate::utils::pack_crypt::zip_entries(zip)?;
    let fiche = fichiers.iter().find(|(n, _)| n == "plugin.yml").ok_or("archive sans plugin.yml à la racine")?;
    let texte = String::from_utf8_lossy(&fiche.1);
    let declare = texte.lines().find_map(|l| l.strip_prefix("name:")).map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string()).unwrap_or_default();
    if declare != nom {
        return Err(format!("l'archive contient le plugin « {} », pas « {} »", crate::log::clean(&declare, 64), nom));
    }
    if !fichiers.iter().any(|(n, _)| n.starts_with("src/") && n.ends_with(".lua")) {
        return Err("archive sans code dans src/".into());
    }
    Ok(fichiers)
}

/// Télécharge, vérifie et installe un plugin. Renvoie sa fiche.
pub fn installer(site: &str, nom: &str, dossier: &Path) -> Result<Fiche, String> {
    if !nom_valide(nom) {
        return Err(format!("nom de plugin invalide : {}", crate::log::clean(nom, 64)));
    }
    let site = site_valide(site)?;
    let brut = curl(&format!("{}/api/plugins/{}", site, nom), 1024 * 1024)?;
    let doc = json::parse(std::str::from_utf8(&brut).map_err(|_| "réponse du catalogue illisible")?).map_err(|e| e.to_string())?;
    let fiche = lire_fiche(&doc)?;
    let zip = curl(&format!("{}{}", site, fiche.telecharger), MAX_ZIP)?;
    let empreinte = hex(&crate::crypto::sha256(&zip));
    if empreinte != fiche.sha256 {
        return Err("l'archive reçue ne correspond pas à celle validée (empreinte SHA-256 différente) : rien n'est installé".into());
    }
    let fichiers = verifier_archive(&zip, &fiche.nom)?;
    // Écrit à côté, puis remplace l'ancien dossier d'un coup
    let cible = dossier.join(&fiche.nom);
    let neuf: PathBuf = dossier.join(format!(".{}.installation", fiche.nom));
    let _ = std::fs::remove_dir_all(&neuf);
    for (n, data) in &fichiers {
        let chemin = neuf.join(n);
        if let Some(parent) = chemin.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&chemin, data).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&cible);
    std::fs::rename(&neuf, &cible).map_err(|e| format!("{} : {}", cible.display(), e))?;
    Ok(fiche)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sites_and_answers_are_checked() {
        assert!(nom_valide("EasyEdit") && nom_valide("mon_plugin-2") && !nom_valide("../x") && !nom_valide("") && !nom_valide("a b"));
        assert!(site_valide("https://basalt.exemple.fr/").is_ok());
        assert!(site_valide("http://127.0.0.1:8080").is_ok());
        assert!(site_valide("http://basalt.exemple.fr").is_err() && site_valide("").is_err() && site_valide("https://x@y").is_err());
        let ok = json::parse(r#"{"nom":"Accueil","version":"1.0.0","sha256":"AB01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01","telecharger":"/api/plugins/Accueil/1.0.0/telecharger"}"#).unwrap();
        assert_eq!(lire_fiche(&ok).unwrap().sha256, "ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01ab01");
        let mauvais = json::parse(r#"{"nom":"Accueil","version":"1","sha256":"x","telecharger":"/ailleurs"}"#).unwrap();
        assert!(lire_fiche(&mauvais).is_err());
        assert_eq!(lire_fiche(&json::parse(r#"{"erreur":"Plugin inconnu."}"#).unwrap()), Err("Plugin inconnu.".to_string()));
    }

    #[test]
    fn an_archive_must_hold_the_named_plugin() {
        let bon = crate::utils::packs::zip_store(&[("plugin.yml", &b"name: Accueil\nversion: 1.0.0\nmain: main.lua\napi: 1\n"[..]), ("src/main.lua", &b"-- rien\n"[..])]);
        assert_eq!(verifier_archive(&bon, "Accueil").unwrap().len(), 2);
        assert!(verifier_archive(&bon, "Autre").is_err());
        let sans_code = crate::utils::packs::zip_store(&[("plugin.yml", &b"name: Accueil\n"[..])]);
        assert!(verifier_archive(&sans_code, "Accueil").is_err());
    }
}
