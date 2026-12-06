//! Bannissements, comme dans PocketMine : par pseudo (`banned-players.txt`) et par adresse IP
//! (`banned-ips.txt`), à côté de server.properties. Une ligne par entrée :
//! `cible|créé (secondes)|par|expire (secondes, ou « Forever »)|raison`.
//! Un bannissement temporaire tombe tout seul à son expiration.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Entrées gardées au plus par liste.
const MAX_ENTRIES: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Ban {
    /// Pseudo (en minuscules) ou adresse IP
    pub target: String,
    pub created: u64,
    pub by: String,
    /// Fin du bannissement (secondes depuis 1970) ; `None` : définitif
    pub expires: Option<u64>,
    pub reason: String,
}

impl Ban {
    /// Secondes restantes (`None` : définitif).
    pub fn remaining(&self, now: u64) -> Option<u64> {
        self.expires.map(|e| e.saturating_sub(now))
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Texte sans le séparateur ni retour à la ligne.
fn field(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| *c != '|' && !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Debug, Default)]
pub struct BanList {
    entries: HashMap<String, Ban>,
    path: PathBuf,
}

impl BanList {
    /// Lit la liste ; fichier absent : liste vide. Les lignes illisibles et les
    /// bannissements expirés sont écartés.
    pub fn load(path: &Path) -> BanList {
        let now = now();
        let mut entries = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines().map(str::trim) {
                if line.is_empty() || line.starts_with('#') || entries.len() >= MAX_ENTRIES {
                    continue;
                }
                let parts: Vec<&str> = line.splitn(5, '|').collect();
                let target = parts[0].trim().to_lowercase();
                if target.is_empty() || target.len() > 64 {
                    continue;
                }
                let expires = match parts.get(3).map(|s| s.trim()) {
                    None | Some("") | Some("Forever") | Some("forever") => None,
                    Some(t) => match t.parse::<u64>() {
                        Ok(v) => Some(v),
                        Err(_) => continue,
                    },
                };
                if expires.is_some_and(|e| e <= now) {
                    continue;
                }
                entries.insert(
                    target.clone(),
                    Ban {
                        target,
                        created: parts
                            .get(1)
                            .and_then(|s| s.trim().parse().ok())
                            .unwrap_or(0),
                        by: parts
                            .get(2)
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default(),
                        expires,
                        reason: parts
                            .get(4)
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default(),
                    },
                );
            }
        }
        BanList {
            entries,
            path: path.to_path_buf(),
        }
    }

    /// Relit le fichier (après une modification à la main).
    pub fn reload(&mut self) {
        *self = BanList::load(&self.path.clone());
    }

    /// Le bannissement en cours de cette cible, s'il y en a un (un bannissement expiré est
    /// retiré au passage).
    pub fn get(&mut self, target: &str) -> Option<Ban> {
        let key = target.trim().to_lowercase();
        let ban = self.entries.get(&key)?.clone();
        if ban.expires.is_some_and(|e| e <= now()) {
            self.entries.remove(&key);
            let _ = self.save();
            return None;
        }
        Some(ban)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Les bannissements en cours, triés par cible.
    pub fn list(&self) -> Vec<Ban> {
        let now = now();
        let mut list: Vec<Ban> = self
            .entries
            .values()
            .filter(|b| !b.expires.is_some_and(|e| e <= now))
            .cloned()
            .collect();
        list.sort_by(|a, b| a.target.cmp(&b.target));
        list
    }

    /// Bannit (ou remplace le bannissement en cours). `seconds` : durée, `None` : définitif.
    pub fn add(
        &mut self,
        target: &str,
        by: &str,
        reason: &str,
        seconds: Option<u64>,
    ) -> std::io::Result<Ban> {
        let key = field(&target.to_lowercase(), 64);
        if key.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "cible vide",
            ));
        }
        let now = now();
        let ban = Ban {
            target: key.clone(),
            created: now,
            by: field(by, 64),
            expires: seconds.map(|s| now.saturating_add(s.max(1))),
            reason: field(reason, 256),
        };
        if self.entries.len() >= MAX_ENTRIES && !self.entries.contains_key(&key) {
            return Err(std::io::Error::other("liste pleine"));
        }
        // (si le fichier ne s'écrit pas, le bannissement n'est pas gardé en mémoire non plus :
        // la commande dit qu'il n'est pas enregistré, il ne doit pas agir)
        let before = self.entries.insert(key.clone(), ban.clone());
        if let Err(e) = self.save() {
            match before {
                Some(old) => self.entries.insert(key, old),
                None => self.entries.remove(&key),
            };
            return Err(e);
        }
        Ok(ban)
    }

    /// Lève un bannissement. Vrai s'il y en avait un.
    pub fn remove(&mut self, target: &str) -> std::io::Result<bool> {
        let key = target.trim().to_lowercase();
        let Some(old) = self.entries.remove(&key) else {
            return Ok(false);
        };
        if let Err(e) = self.save() {
            self.entries.insert(key, old);
            return Err(e);
        }
        Ok(true)
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = String::from(
            "# Bannissements de Basalt : cible|créé|par|expire (secondes depuis 1970, ou Forever)|raison\n",
        );
        for b in self.list() {
            text.push_str(&format!(
                "{}|{}|{}|{}|{}\n",
                b.target,
                b.created,
                b.by,
                b.expires
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Forever".into()),
                b.reason
            ));
        }
        let tmp = self.path.with_extension("txt.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
    }
}

/// Durée écrite comme dans les plugins de modération : `30s`, `10m`, `2h`, `7d`, `2w`, ou
/// plusieurs collées (`1d12h`). `None` si ce n'est pas une durée.
pub fn parse_duration(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    if text.is_empty() || text.len() > 24 {
        return None;
    }
    let mut total: u64 = 0;
    let mut number = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' | 'j' => 86_400,
            'w' => 604_800,
            _ => return None,
        };
        let n: u64 = number.parse().ok()?;
        number.clear();
        total = total.checked_add(n.checked_mul(unit)?)?;
    }
    if !number.is_empty() || total == 0 {
        return None;
    }
    Some(total)
}

/// Durée lisible, dans toutes les langues : « 2d 3h », « 45min », « 30s ».
pub fn describe(seconds: u64) -> String {
    let (d, h, m, s) = (
        seconds / 86_400,
        seconds % 86_400 / 3600,
        seconds % 3600 / 60,
        seconds % 60,
    );
    match (d, h, m) {
        (0, 0, 0) => format!("{}s", s),
        (0, 0, m) => format!("{}min", m),
        (0, h, m) if m > 0 => format!("{}h {}min", h, m),
        (0, h, _) => format!("{}h", h),
        (d, 0, _) => format!("{}d", d),
        (d, h, _) => format!("{}d {}h", d, h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_read() {
        assert_eq!(parse_duration("30s"), Some(30));
        assert_eq!(parse_duration("10m"), Some(600));
        assert_eq!(parse_duration("1d12h"), Some(129_600));
        assert_eq!(parse_duration("7j"), Some(604_800));
        assert_eq!(parse_duration("triche"), None);
        assert_eq!(parse_duration("12"), None);
        assert_eq!(parse_duration("0m"), None);
        assert_eq!(describe(93_600), "1d 2h");
        assert_eq!(describe(2_700), "45min");
    }

    #[test]
    fn a_ban_that_cannot_be_saved_does_not_apply() {
        // Le dossier du fichier est un fichier : l'écriture échoue
        let blocker =
            std::env::temp_dir().join(format!("basalt-bans-bloque-{}", std::process::id()));
        std::fs::write(&blocker, "x").unwrap();
        let mut list = BanList::load(&blocker.join("banned-players.txt"));
        assert!(list.add("Steve", "console", "", None).is_err());
        assert!(list.list().is_empty());
        let _ = std::fs::remove_file(&blocker);
    }

    #[test]
    fn bans_are_saved_and_expire() {
        let dir = std::env::temp_dir().join(format!("basalt-bans-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("banned-players.txt");
        let mut list = BanList::load(&path);
        list.add("Steve", "console", "triche | aimbot", None)
            .unwrap();
        list.add("alex", "Modo", "spam", Some(3600)).unwrap();
        let mut again = BanList::load(&path);
        let steve = again.get("STEVE").unwrap();
        assert_eq!(steve.reason, "triche  aimbot");
        assert_eq!(steve.expires, None);
        assert!(again.get("alex").unwrap().remaining(now()).unwrap() > 3500);
        assert!(again.remove("steve").unwrap());
        assert!(again.get("steve").is_none());
        // Un bannissement déjà expiré n'est pas relu
        std::fs::write(&path, "bob|1|console|2|vieux\nalex|1|x|Forever|r\n").unwrap();
        let mut old = BanList::load(&path);
        assert!(old.get("bob").is_none());
        assert!(old.get("alex").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
