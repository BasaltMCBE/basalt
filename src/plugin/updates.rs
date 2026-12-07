//! Mises à jour de Basalt et des plugins.
//!
//! Basalt : au démarrage, une seule fois, le serveur demande à GitHub la dernière
//! version publiée ; si elle est plus récente que la sienne, la console le dit, avec les liens
//! et la commande de mise à jour. `server.check-updates: false` l'arrête.
//!
//! Plugins : le serveur demande au catalogue du site de Basalt si une version
//! plus récente de chaque plugin installé y est publiée. Il ne télécharge et n'installe rien : il
//! prévient (console, tableau de bord) et l'administrateur met à jour lui-même.
//!
//! La vérification se fait sur un fil à part (le jeu ne l'attend jamais), au démarrage et
//! après un `reload`. Seuls le nom et la version des plugins installés
//! partent vers le site. `plugins.check-updates: false` dans basalt.yml l'arrête.

use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::json::{self, Value};

/// Le catalogue de plugins du site de Basalt.
pub const CATALOGUE: &str = "https://basalt-mcbe.net";

/// Une version plus récente d'un plugin installé.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub name: String,
    pub installed: String,
    pub latest: String,
    /// Page du plugin sur le catalogue
    pub url: String,
}

/// Les dernières mises à jour trouvées, partagées avec le fil qui les cherche.
#[derive(Default, Clone)]
pub struct Updates {
    found: Arc<Mutex<Vec<Update>>>,
    running: Arc<Mutex<bool>>,
}

impl Updates {
    pub fn list(&self) -> Vec<Update> {
        self.found.lock().map(|f| f.clone()).unwrap_or_default()
    }

    /// Lance une vérification des plugins (nom, version installée), si aucune n'est en cours.
    pub fn check(&self, plugins: Vec<(String, String)>) {
        {
            let Ok(mut running) = self.running.lock() else {
                return;
            };
            if *running {
                return;
            }
            *running = true;
        }
        let (found, running) = (self.found.clone(), self.running.clone());
        let spawned = std::thread::Builder::new()
            .name("plugin-updates".into())
            .spawn(move || {
                let mut updates = Vec::new();
                for (name, installed) in plugins {
                    // (un plugin absent du catalogue, ou le site injoignable : rien à signaler)
                    let Some(latest) = latest_version(&name) else {
                        continue;
                    };
                    if newer(&latest, &installed) {
                        updates.push(Update {
                            url: format!("{}/plugins.html?nom={}", CATALOGUE, name),
                            name,
                            installed,
                            latest,
                        });
                    }
                }
                if let Ok(mut f) = found.lock() {
                    let before: Vec<String> = f
                        .iter()
                        .map(|u| format!("{} {}", u.name, u.latest))
                        .collect();
                    for u in updates
                        .iter()
                        .filter(|u| !before.contains(&format!("{} {}", u.name, u.latest)))
                    {
                        info!(
                            "Mise à jour disponible : {} {} (installé : {}) — {}",
                            u.name, u.latest, u.installed, u.url
                        );
                    }
                    *f = updates;
                }
                if let Ok(mut r) = running.lock() {
                    *r = false;
                }
            });
        if spawned.is_err() {
            if let Ok(mut r) = self.running.lock() {
                *r = false;
            }
        }
    }
}

/// Le dépôt de Basalt sur GitHub (ses versions publiées).
pub const DEPOT: &str = "BasaltMCBE/basalt";

/// Vérifie, sur un fil à part, si une version de Basalt plus récente que celle-ci est publiée ;
/// si oui, la console le dit. Les compilations de la branche dev ne sont pas comparées.
pub fn check_basalt() {
    if crate::VERSION.contains("-dev") {
        return;
    }
    let _ = std::thread::Builder::new().name("basalt-update".into()).spawn(|| {
        let Some(latest) = latest_basalt() else { return };
        if newer(&latest, crate::VERSION) {
            let tag = if latest.starts_with('v') { latest.clone() } else { format!("v{}", latest) };
            warn!("Une nouvelle version de Basalt est disponible : {} (vous avez {}).", latest.trim_start_matches('v'), crate::VERSION);
            warn!("  Nouveautés : https://github.com/{}/releases/tag/{}", DEPOT, tag);
            warn!("  Mettre à jour : arrêtez le serveur (stop), puis lancez ./update.sh (Linux, macOS) ou Mettre-a-jour.cmd (Windows). Réglages, mondes et plugins sont conservés.");
            warn!("  Aide : {}/docs/installer.html", CATALOGUE);
        }
    });
}

/// L'étiquette de la dernière version de Basalt publiée sur GitHub.
fn latest_basalt() -> Option<String> {
    let out = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--max-filesize",
            "1048576",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: basalt",
        ])
        .arg(format!(
            "https://api.github.com/repos/{}/releases/latest",
            DEPOT
        ))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let doc: Value = json::parse(std::str::from_utf8(&out.stdout).ok()?).ok()?;
    let tag = doc.get("tag_name").and_then(|v| v.as_str())?;
    (!tag.is_empty()
        && tag.len() <= 40
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-+_".contains(c)))
    .then(|| tag.to_string())
}

/// La dernière version validée d'un plugin sur le catalogue, s'il y est.
fn latest_version(name: &str) -> Option<String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    let out = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--max-filesize",
            "1048576",
            "-H",
            "Accept: application/json",
        ])
        .arg(format!("{}/api/plugins/{}", CATALOGUE, name))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let doc: Value = json::parse(std::str::from_utf8(&out.stdout).ok()?).ok()?;
    // (le catalogue ne distingue pas la casse : on vérifie que c'est bien le même plugin)
    let same = doc
        .get("nom")
        .and_then(|v| v.as_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(name));
    let version = doc.get("version").and_then(|v| v.as_str())?;
    (same && !version.is_empty() && version.len() <= 32).then(|| version.to_string())
}

/// `a` est-elle plus récente que `b` ? Les nombres se comparent un à un (1.10 > 1.9) ; à
/// nombres égaux, une version sans suffixe passe devant sa préversion (1.0.0 > 1.0.0-beta).
pub fn newer(a: &str, b: &str) -> bool {
    let a = a.trim_start_matches(['v', 'V']);
    let b = b.trim_start_matches(['v', 'V']);
    let parts = |v: &str| -> (Vec<u64>, String) {
        let (numbers, suffix) = v.split_once(['-', '+']).unwrap_or((v, ""));
        (
            numbers
                .split('.')
                .map(|p| p.trim().parse::<u64>().unwrap_or(0))
                .collect(),
            suffix.to_ascii_lowercase(),
        )
    };
    let ((mut na, sa), (mut nb, sb)) = (parts(a), parts(b));
    let longest = na.len().max(nb.len());
    na.resize(longest, 0);
    nb.resize(longest, 0);
    match na.cmp(&nb) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (sa.is_empty(), sb.is_empty()) {
            (true, false) => true,
            (false, true) => false,
            _ => sa > sb,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compared_number_by_number() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("1.10.0", "1.9.9"));
        assert!(newer("v2.0", "1.9"));
        assert!(newer("1.0.0", "1.0.0-BETA"));
        assert!(newer("1.0.1-beta", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("1.0.0-beta", "1.0.0"));
        assert!(!newer("0.9", "1.0"));
        assert!(!newer("1.0", "1.0.0"));
    }
}
