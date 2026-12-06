//! Sauvegardes : copie des mondes, des données des plugins et des fichiers de réglage dans
//! `backups/<date>/`, à la demande (`/backup`) ou à intervalle régulier (`backups.interval`).
//! La copie se fait sur le fil du disque, après l'enregistrement des mondes : la file garde
//! l'ordre, rien n'écrit dans un monde pendant qu'on le copie.

use super::*;
use std::path::{Path, PathBuf};

/// Fichiers de réglage copiés avec les mondes (ceux qui existent).
const FILES: &[&str] = &[
    "basalt.yml",
    "server.properties",
    "ops.txt",
    "white-list.txt",
    "banned-players.txt",
    "banned-ips.txt",
    "permissions.yml",
    "resource_packs.yml",
];

/// Nom de dossier d'une sauvegarde : la date et l'heure locales.
pub(super) fn stamp(secs: u64) -> String {
    let local = secs as i64 + crate::log::utc_offset(secs as i64) as i64;
    let (y, mo, d, h, mi, s) = crate::utils::crash::civil(local.max(0) as u64);
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", y, mo, d, h, mi, s)
}

/// Garde les `keep` sauvegardes les plus récentes (les noms se trient comme les dates).
pub(super) fn prune(dir: &Path, keep: usize) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                // (seuls les dossiers nommés comme une date : rien d'autre n'est effacé)
                .filter(|n| n.len() == 19 && n.as_bytes()[..4].iter().all(|b| b.is_ascii_digit()))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    let mut removed = Vec::new();
    while found.len() > keep.max(1) {
        let old = found.remove(0);
        if std::fs::remove_dir_all(dir.join(&old)).is_ok() {
            removed.push(old);
        }
    }
    removed
}

impl Server {
    /// Lance une sauvegarde complète. Faux si une sauvegarde est déjà en cours.
    pub(super) fn backup(&mut self, why: &str) -> bool {
        if self
            .backup_running
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return false;
        }
        self.backup_running
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.backup_at = Instant::now();
        self.save_worlds();
        let root = self.cfg.root.clone();
        let dir = root.join(&self.cfg.backup_dir);
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let name = stamp(secs);
        let target = dir.join(&name);
        let worlds = root.join("worlds");
        let main = PathBuf::from(&self.cfg.world_dir);
        let plugins = PathBuf::from(&self.cfg.plugin_data_dir);
        let keep = self.cfg.backup_keep;
        let running = self.backup_running.clone();
        let why = why.to_string();
        info!("Sauvegarde « {} » commencée ({})", name, why);
        crate::background::DISK.run(move || {
            let started = Instant::now();
            let staging = dir.join(format!(".{}", name));
            let result = (|| -> std::io::Result<u64> {
                let _ = std::fs::remove_dir_all(&staging);
                std::fs::create_dir_all(&staging)?;
                let mut bytes = 0;
                if worlds.is_dir() {
                    std::fs::create_dir_all(staging.join("worlds"))?;
                    for entry in std::fs::read_dir(&worlds)?.flatten() {
                        let n = entry.file_name();
                        // (les copies d'arène en cours, « .nom.copie », ne sont pas gardées)
                        if n.to_string_lossy().starts_with('.') || !entry.file_type()?.is_dir() {
                            continue;
                        }
                        bytes +=
                            realms::copy_dir(&entry.path(), &staging.join("worlds").join(&n), 0)?;
                    }
                }
                // Monde principal rangé ailleurs que dans worlds/
                if main.is_dir() && !main.starts_with("worlds") && !main.starts_with(&worlds) {
                    bytes += realms::copy_dir(&main, &staging.join("world"), 0)?;
                }
                if plugins.is_dir() {
                    bytes += realms::copy_dir(&plugins, &staging.join("plugin_data"), 0)?;
                }
                for f in FILES {
                    let from = root.join(f);
                    if from.is_file() {
                        bytes += std::fs::copy(&from, staging.join(f))?;
                    }
                }
                std::fs::rename(&staging, &target)?;
                Ok(bytes)
            })();
            match result {
                Ok(bytes) => {
                    let removed = prune(&dir, keep);
                    info!(
                        "Sauvegarde « {} » finie : {} Mo en {:.1} s{}",
                        name,
                        (bytes + 524_287) / 1_048_576,
                        started.elapsed().as_secs_f32(),
                        if removed.is_empty() {
                            String::new()
                        } else {
                            format!(" ({} ancienne(s) effacée(s))", removed.len())
                        }
                    );
                }
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&staging);
                    error!("Sauvegarde « {} » ratée : {}", name, e);
                }
            }
            running.store(false, std::sync::atomic::Ordering::Relaxed);
        });
        true
    }

    /// Sauvegarde planifiée (`backups.interval`, en minutes ; 0 : jamais).
    pub(super) fn backup_tick(&mut self) {
        let every = self.cfg.backup_interval;
        if every == 0 || self.backup_at.elapsed() < Duration::from_secs(every as u64 * 60) {
            return;
        }
        self.backup("planifiée");
    }

    /// `/backup` : une sauvegarde tout de suite.
    pub(super) fn backup_command(&mut self) {
        if !self.backup("demandée") {
            info!("Une sauvegarde est déjà en cours");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backups_are_named_by_date_and_pruned() {
        assert_eq!(stamp(0).len(), 19);
        let dir = std::env::temp_dir().join(format!("basalt-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for n in [
            "2026-12-01_10-00-00",
            "2026-12-02_10-00-00",
            "2026-12-03_10-00-00",
            "notes",
        ] {
            std::fs::create_dir_all(dir.join(n)).unwrap();
        }
        assert_eq!(prune(&dir, 2), vec!["2026-12-01_10-00-00".to_string()]);
        assert!(dir.join("notes").exists() && dir.join("2026-12-03_10-00-00").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
