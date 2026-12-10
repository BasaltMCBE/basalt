//! Permissions, comme dans PocketMine et Altay : chaque permission a une règle par défaut,
//! peut être réglée joueur par joueur, et certains joueurs sont opérateurs.

pub mod bans;
pub mod groups;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// À qui une permission est accordée quand rien d'autre n'est précisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermDefault {
    /// Aux opérateurs seulement
    Op,
    /// À tous sauf aux opérateurs
    NotOp,
    Everyone,
    Nobody,
}

/// Une permission enregistrée (par le `plugin.yml` d'un plugin).
#[derive(Debug, Clone, PartialEq)]
pub struct Permission {
    pub name: String,
    pub description: String,
    pub default: PermDefault,
}

/// Nom de permission valide : minuscules, chiffres, `.`, `_`, `-`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// Un joueur a-t-il cette permission ? Son réglage propre d'abord, puis la règle par défaut ;
/// une permission que personne n'a déclarée est réservée aux opérateurs.
pub fn check(
    op: bool,
    own: &[(String, bool)],
    declared: &[(String, PermDefault)],
    node: &str,
) -> bool {
    if let Some(granted) = matching(own, node) {
        return granted;
    }
    match declared
        .iter()
        .find(|(n, _)| n == node)
        .map(|(_, d)| *d)
        .unwrap_or(PermDefault::Op)
    {
        PermDefault::Op => op,
        PermDefault::NotOp => !op,
        PermDefault::Everyone => true,
        PermDefault::Nobody => false,
    }
}

/// La valeur la plus précise que donne cette liste pour une permission : son nom exact,
/// puis le joker le plus long qui la couvre (`a.b.*` avant `a.*`, puis `*`). None : la
/// liste n'en dit rien.
pub fn matching(own: &[(String, bool)], node: &str) -> Option<bool> {
    let mut best: Option<(usize, bool)> = None;
    for (n, granted) in own {
        let rank = if n == node {
            usize::MAX
        } else if n == "*" {
            0
        } else if let Some(prefix) = n.strip_suffix('*') {
            if prefix.ends_with('.') && node.starts_with(prefix) {
                prefix.len()
            } else {
                continue;
            }
        } else {
            continue;
        };
        // (à précision égale, la dernière ligne l'emporte)
        if best.map(|(r, _)| rank >= r).unwrap_or(true) {
            best = Some((rank, *granted));
        }
    }
    best.map(|(_, g)| g)
}

/// Permission qui donne droit à une commande du jeu (`minecraft.command.kick`).
pub fn command_node(command: &str) -> String {
    format!("minecraft.command.{}", command.to_lowercase())
}

/// XUID valide (identifiant Xbox : des chiffres).
pub fn valid_xuid(xuid: &str) -> bool {
    !xuid.is_empty() && xuid.len() <= 32 && xuid.bytes().all(|b| b.is_ascii_digit())
}

/// Liste de joueurs enregistrée dans un fichier, un par ligne : les opérateurs (`ops.txt`)
/// et la liste blanche (`white-list.txt`). Elle vaut pour tout le serveur, quel que soit le monde.
///
/// Une ligne est un pseudo (`steve`), ou un pseudo et le compte Xbox auquel il appartient
/// (`steve|2535412345678901`). Une entrée liée à un compte suit le joueur quand il change de
/// pseudo, et ne vaut plus pour quelqu'un d'autre qui prendrait l'ancien. Une entrée par
/// pseudo seul est liée au compte du premier joueur vérifié (xbox-auth) qui arrive sous ce
/// pseudo.
#[derive(Debug, Default)]
pub struct NameList {
    /// Pseudos (en minuscules) pas encore liés à un compte
    names: HashSet<String>,
    /// Comptes vérifiés (XUID) → pseudo (en minuscules) sous lequel ils ont été vus en dernier
    accounts: HashMap<String, String>,
    path: PathBuf,
}

/// Liste des opérateurs.
pub type OpList = NameList;

impl NameList {
    /// Lit une liste (ops.txt, white-list.txt) ; fichier absent : liste vide.
    pub fn load(path: &Path) -> NameList {
        let mut list = NameList {
            path: path.to_path_buf(),
            ..Default::default()
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return list;
        };
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .take(10_000)
        {
            let (name, xuid) = match line.rsplit_once('|') {
                Some((n, x)) => (n.trim().to_lowercase(), Some(x.trim())),
                None => (line.to_lowercase(), None),
            };
            if name.is_empty() || name.len() > 32 {
                continue;
            }
            match xuid {
                Some(x) if valid_xuid(x) => {
                    list.accounts.insert(x.to_string(), name);
                }
                // (XUID illisible : l'entrée reste valable par le pseudo seul)
                _ => {
                    list.names.insert(name);
                }
            }
        }
        list
    }

    /// Relit le fichier (après une modification à la main).
    pub fn reload(&mut self) {
        *self = NameList::load(&self.path.clone());
    }

    /// Pseudo présent (sans tenir compte des majuscules), qu'il soit lié à un compte ou non ?
    /// Pour un joueur dont on ne connaît que le pseudo.
    pub fn contains(&self, name: &str) -> bool {
        let key = name.trim().to_lowercase();
        self.names.contains(&key) || self.accounts.values().any(|n| *n == key)
    }

    /// Ce joueur est-il dans la liste ? `xuid` : son compte Xbox, s'il a été vérifié.
    ///
    /// Compte vérifié : il y est si son compte y est (quel que soit son pseudo actuel), ou si
    /// son pseudo y est sans être lié à un compte. Un pseudo lié au compte de quelqu'un
    /// d'autre ne compte pas : c'est un joueur qui a pris l'ancien pseudo d'un inscrit.
    /// Sans compte vérifié, seul le pseudo compte (rien d'autre n'est sûr).
    pub fn allows(&self, name: &str, xuid: Option<&str>) -> bool {
        let key = name.trim().to_lowercase();
        match xuid.filter(|x| !x.is_empty()) {
            Some(x) => self.accounts.contains_key(x) || self.names.contains(&key),
            None => self.contains(&key),
        }
    }

    /// Un joueur au compte vérifié arrive : son entrée suit son nouveau pseudo s'il en a
    /// changé, et une entrée par pseudo seul est liée à son compte. Renvoie l'ancien pseudo
    /// s'il en a changé. Enregistre la liste si quelque chose a changé.
    pub fn remember(&mut self, name: &str, xuid: &str) -> std::io::Result<Option<String>> {
        let key = name.trim().to_lowercase();
        if key.is_empty() || key.len() > 32 || !valid_xuid(xuid) {
            return Ok(None);
        }
        let renamed = match self.accounts.get(xuid) {
            Some(old) if *old == key => return Ok(None),
            Some(old) => {
                let old = old.clone();
                // (une entrée par pseudo seul sous son nouveau pseudo est la sienne aussi)
                self.names.remove(&key);
                self.accounts.insert(xuid.to_string(), key);
                Some(old)
            }
            None if self.names.remove(&key) => {
                self.accounts.insert(xuid.to_string(), key);
                None
            }
            None => return Ok(None),
        };
        self.save()?;
        Ok(renamed)
    }

    /// Nombre d'entrées.
    pub fn len(&self) -> usize {
        self.names.len() + self.accounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.accounts.is_empty()
    }

    /// Pseudos de la liste, triés.
    pub fn list(&self) -> Vec<String> {
        let mut list: Vec<String> = self
            .names
            .iter()
            .chain(self.accounts.values())
            .cloned()
            .collect();
        list.sort();
        list.dedup();
        list
    }

    /// Ajoute ou retire un pseudo et enregistre la liste. Renvoie `Ok(true)` si
    /// quelque chose a changé. `xuid` : le compte vérifié du joueur, s'il est en jeu (l'entrée
    /// lui est liée tout de suite ; pour un retrait, son compte est retiré quel que soit le
    /// pseudo sous lequel il était inscrit).
    pub fn set_player(
        &mut self,
        name: &str,
        xuid: Option<&str>,
        on: bool,
    ) -> std::io::Result<bool> {
        let key = name.trim().to_lowercase();
        if key.is_empty() || key.len() > 32 {
            return Ok(false);
        }
        let xuid = xuid.filter(|x| valid_xuid(x));
        let changed = if on {
            match xuid {
                Some(x) => {
                    let unbound = self.names.remove(&key);
                    let before = self.accounts.insert(x.to_string(), key.clone());
                    unbound || before.as_ref() != Some(&key)
                }
                None if self.contains(&key) => false,
                None => self.names.insert(key),
            }
        } else {
            let mut changed = self.names.remove(&key);
            let before = self.accounts.len();
            // (par le pseudo : toutes les entrées sous ce pseudo ; par le compte : la sienne)
            self.accounts
                .retain(|x, n| *n != key && Some(x.as_str()) != xuid);
            changed |= self.accounts.len() != before;
            changed
        };
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    /// Ajoute ou retire un pseudo (sans compte connu) et enregistre la liste.
    pub fn set(&mut self, name: &str, on: bool) -> std::io::Result<bool> {
        self.set_player(name, None, on)
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut lines: Vec<String> = self
            .names
            .iter()
            .cloned()
            .chain(self.accounts.iter().map(|(x, n)| format!("{}|{}", n, x)))
            .collect();
        lines.sort();
        let text: String = lines.iter().map(|l| format!("{}\n", l)).collect();
        std::fs::write(&self.path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_overrides_and_operators() {
        let declared = vec![
            ("a.tous".to_string(), PermDefault::Everyone),
            ("a.op".to_string(), PermDefault::Op),
            ("a.simple".to_string(), PermDefault::NotOp),
            ("a.personne".to_string(), PermDefault::Nobody),
        ];
        let none: Vec<(String, bool)> = Vec::new();
        assert!(check(false, &none, &declared, "a.tous"));
        assert!(!check(false, &none, &declared, "a.op") && check(true, &none, &declared, "a.op"));
        assert!(
            check(false, &none, &declared, "a.simple")
                && !check(true, &none, &declared, "a.simple")
        );
        assert!(!check(true, &none, &declared, "a.personne"));
        assert!(
            !check(false, &none, &declared, "inconnue")
                && check(true, &none, &declared, "inconnue")
        );
        let own = vec![("a.op".to_string(), true), ("a.tous".to_string(), false)];
        assert!(check(false, &own, &declared, "a.op") && !check(true, &own, &declared, "a.tous"));
        // Jokers : le plus précis l'emporte
        let own = vec![
            ("*".to_string(), true),
            ("a.*".to_string(), false),
            ("a.tous".to_string(), true),
        ];
        assert!(check(false, &own, &declared, "z.y"));
        assert!(!check(true, &own, &declared, "a.op"));
        assert!(check(false, &own, &declared, "a.tous"));
        assert_eq!(matching(&own, "ab.c"), Some(true));
        assert_eq!(command_node("Kick"), "minecraft.command.kick");

        let path = std::env::temp_dir()
            .join(format!("basalt-ops-test-{}", std::process::id()))
            .join("ops.txt");
        let mut ops = OpList::load(&path);
        assert!(!ops.contains("Enzo"));
        assert!(ops.set("Enzo", true).unwrap());
        assert!(!ops.set("enzo", true).unwrap());
        assert!(OpList::load(&path).contains("ENZO"));
        assert!(ops.set("Enzo", false).unwrap());
        assert!(OpList::load(&path).list().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn entries_follow_the_account_not_the_name() {
        let dir = std::env::temp_dir().join(format!("basalt-ops-xuid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ops.txt");
        // Ancien fichier : un pseudo par ligne
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            "# opérateurs\nSteve\nalex|2535400000000002\nbob|12a\n",
        )
        .unwrap();
        let mut ops = OpList::load(&path);
        assert_eq!(ops.list(), vec!["alex", "bob", "steve"]);
        // Pseudo seul : lié au premier compte vérifié qui arrive sous ce pseudo
        assert!(ops.allows("steve", Some("2535400000000001")));
        assert_eq!(ops.remember("Steve", "2535400000000001").unwrap(), None);
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("steve|2535400000000001"));
        // Steve change de pseudo : toujours opérateur, et l'entrée suit son nouveau pseudo
        assert!(ops.allows("Steve2", Some("2535400000000001")));
        assert_eq!(
            ops.remember("Steve2", "2535400000000001").unwrap(),
            Some("steve".to_string())
        );
        let mut ops = OpList::load(&path);
        assert_eq!(ops.list(), vec!["alex", "bob", "steve2"]);
        // Un autre compte qui prend son ancien pseudo (ou le nouveau) n'est pas opérateur
        assert!(!ops.allows("Steve", Some("2535400000000009")));
        assert!(!ops.allows("Steve2", Some("2535400000000009")));
        assert!(!ops.allows("alex", Some("2535400000000009")));
        assert_eq!(ops.remember("alex", "2535400000000009").unwrap(), None);
        assert!(ops.allows("alex", Some("2535400000000002")));
        // Sans compte vérifié (xbox-auth éteint), seul le pseudo compte
        assert!(ops.allows("steve2", None) && !ops.allows("steve", None));
        // XUID illisible : l'entrée vaut par le pseudo
        assert!(ops.allows("bob", Some("2535400000000003")));
        // Op d'un joueur en jeu : lié tout de suite à son compte ; deop par son compte
        assert!(ops
            .set_player("Zoe", Some("2535400000000004"), true)
            .unwrap());
        assert!(!ops.allows("zoe", Some("2535400000000005")));
        assert!(ops
            .set_player("Zoe2", Some("2535400000000004"), false)
            .unwrap());
        assert!(!ops.allows("zoe", None));
        // Deop par le pseudo : toutes ses entrées
        assert!(ops.set("ALEX", false).unwrap());
        assert!(!ops.allows("alex", Some("2535400000000002")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
