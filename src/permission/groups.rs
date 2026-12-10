//! Groupes de permissions (rôles) : « modérateur », « vip », « constructeur »… Chaque groupe
//! accorde ou retire des permissions, peut hériter d'autres groupes, et a ses membres. Ils
//! sont rangés dans `permissions.yml`, à la racine du serveur, que l'on peut écrire à la main :
//!
//! ```yaml
//! default: joueur            # groupe de tous les joueurs (facultatif)
//! groups:
//!   joueur:
//!     permissions:
//!       minecraft.command.me: true
//!   moderateur:
//!     inherits: [joueur]
//!     permissions:
//!       minecraft.command.kick: true
//!       minecraft.command.ban: true
//!       minecraft.command.tp: true
//!       "boutique.*": true      # toutes les permissions qui commencent par « boutique. »
//!     members: [Steve, Alex]
//! ```
//!
//! Un membre peut être lié à son compte Xbox (`"steve|2535412345678901"`) : il le reste s'il
//! change de pseudo, et un autre compte qui prend son ancien pseudo n'en est pas. Un membre
//! inscrit par son pseudo seul est lié au premier compte vérifié qui arrive sous ce pseudo.
//!
//! Une permission vaut `true` (accordée) ou `false` (retirée, même à un opérateur). Les
//! permissions propres à un joueur passent avant celles de ses groupes ; un groupe passe
//! avant ceux dont il hérite. `*` désigne toutes les permissions, `a.b.*` toutes celles qui
//! commencent par `a.b.`.

use crate::json::Value;
use std::path::{Path, PathBuf};

/// Plus de groupes que cela : le reste du fichier est ignoré.
const MAX_GROUPS: usize = 256;
/// Permissions par groupe, membres par groupe.
const MAX_ENTRIES: usize = 4096;
/// Profondeur d'héritage suivie au plus.
const MAX_DEPTH: usize = 16;

/// Un groupe de permissions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub name: String,
    /// Permissions accordées (vrai) ou retirées (faux), dans l'ordre du fichier
    pub permissions: Vec<(String, bool)>,
    /// Groupes dont il hérite
    pub inherits: Vec<String>,
    /// Pseudos des membres, en minuscules
    pub members: Vec<String>,
    /// Comptes Xbox des membres qui y sont liés : pseudo (en minuscules) → XUID
    pub accounts: std::collections::BTreeMap<String, String>,
}

impl Group {
    /// Ce joueur est-il membre ? `xuid` : son compte Xbox, s'il a été vérifié. Compte
    /// vérifié : membre si son compte y est lié (quel que soit son pseudo), ou si son pseudo y
    /// est sans être lié à un autre compte. Sans compte vérifié, le pseudo seul compte.
    pub fn has(&self, player: &str, xuid: Option<&str>) -> bool {
        let key = player.trim().to_lowercase();
        match xuid.filter(|x| !x.is_empty()) {
            Some(x) => {
                self.accounts.values().any(|a| a == x)
                    || (self.members.contains(&key) && !self.accounts.contains_key(&key))
            }
            None => self.members.contains(&key),
        }
    }
}

/// Les groupes du serveur et le fichier où ils sont rangés.
#[derive(Debug, Default)]
pub struct Groups {
    pub list: Vec<Group>,
    /// Groupe auquel appartiennent tous les joueurs
    pub default: Option<String>,
    path: PathBuf,
}

/// Nom de groupe valide : lettres minuscules, chiffres, `_` et `-`.
pub fn valid_group(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

/// Nom de permission valide, joker compris (`*`, `a.b.*`).
pub fn valid_node(node: &str) -> bool {
    node == "*"
        || node
            .strip_suffix(".*")
            .map(super::valid_name)
            .unwrap_or_else(|| super::valid_name(node))
}

fn texts(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Arr(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::Str(s) => Some(s.clone()),
                Value::Num(n) => Some(crate::yaml::format_number(*n)),
                _ => None,
            })
            .collect(),
        Some(Value::Str(s)) => s
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

impl Groups {
    /// Lit `permissions.yml` ; fichier absent : aucun groupe. Un fichier mal écrit est
    /// signalé et ignoré (les groupes restent vides).
    pub fn load(path: &Path) -> Groups {
        let mut groups = Groups {
            path: path.to_path_buf(),
            ..Default::default()
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return groups;
        };
        match Groups::parse(&text) {
            Ok((list, default)) => {
                groups.list = list;
                groups.default = default;
            }
            Err(e) => crate::warn!("{} : {} (groupes ignorés)", path.display(), e),
        }
        groups
    }

    /// Relit le fichier (après une modification à la main).
    pub fn reload(&mut self) {
        *self = Groups::load(&self.path.clone());
    }

    /// Lit le texte de `permissions.yml`.
    pub fn parse(text: &str) -> Result<(Vec<Group>, Option<String>), String> {
        let doc = crate::yaml::parse(text)?;
        let default = doc
            .get("default")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_lowercase())
            .filter(|s| valid_group(s));
        let mut list: Vec<Group> = Vec::new();
        if let Some(Value::Obj(items)) = doc.get("groups") {
            for (name, body) in items.iter().take(MAX_GROUPS) {
                let name = name.trim().to_lowercase();
                if !valid_group(&name) {
                    return Err(format!("nom de groupe invalide : « {} »", name));
                }
                if list.iter().any(|g| g.name == name) {
                    continue;
                }
                let mut g = Group {
                    name,
                    ..Default::default()
                };
                match body.get("permissions") {
                    // permissions: { a.b: true, c.d: false }
                    Some(Value::Obj(perms)) => {
                        for (node, v) in perms.iter().take(MAX_ENTRIES) {
                            let node = node.trim().to_lowercase();
                            let granted = match v {
                                Value::Bool(b) => *b,
                                Value::Str(s) => !matches!(s.as_str(), "false" | "non" | "no"),
                                _ => true,
                            };
                            if !valid_node(&node) {
                                return Err(format!("permission invalide : « {} »", node));
                            }
                            g.permissions.retain(|(n, _)| *n != node);
                            g.permissions.push((node, granted));
                        }
                    }
                    // permissions: [a.b, -c.d]
                    other => {
                        for raw in texts(other).into_iter().take(MAX_ENTRIES) {
                            let raw = raw.trim().to_lowercase();
                            let (node, granted) = match raw.strip_prefix('-') {
                                Some(n) => (n.to_string(), false),
                                None => (raw, true),
                            };
                            if !valid_node(&node) {
                                return Err(format!("permission invalide : « {} »", node));
                            }
                            g.permissions.retain(|(n, _)| *n != node);
                            g.permissions.push((node, granted));
                        }
                    }
                }
                g.inherits = texts(body.get("inherits"))
                    .into_iter()
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| valid_group(s))
                    .take(32)
                    .collect();
                for raw in texts(body.get("members")).into_iter().take(MAX_ENTRIES) {
                    let (name, xuid) = match raw.rsplit_once('|') {
                        Some((n, x)) => (n.trim().to_lowercase(), Some(x.trim().to_string())),
                        None => (raw.trim().to_lowercase(), None),
                    };
                    if name.is_empty() || name.len() > 32 || g.members.contains(&name) {
                        continue;
                    }
                    if let Some(x) = xuid.filter(|x| super::valid_xuid(x)) {
                        g.accounts.insert(name.clone(), x);
                    }
                    g.members.push(name);
                }
                list.push(g);
            }
        }
        Ok((list, default))
    }

    /// Texte de `permissions.yml`.
    pub fn render(&self) -> String {
        let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let mut out = String::from(
            "# Groupes de permissions (rôles). Voir docs/PLUGINS.md, « Groupes de permissions ».\n\
             # Une permission vaut true (accordée) ou false (retirée, même à un opérateur).\n\
             # « * » : toutes les permissions ; « a.b.* » : celles qui commencent par « a.b. ».\n\
             # Les commandes du jeu ont la permission minecraft.command.<nom>.\n",
        );
        if let Some(d) = &self.default {
            out.push_str(&format!("default: {}\n", d));
        }
        out.push_str("groups:\n");
        for g in &self.list {
            out.push_str(&format!("  {}:\n", g.name));
            if !g.inherits.is_empty() {
                out.push_str(&format!("    inherits: [{}]\n", g.inherits.join(", ")));
            }
            if g.permissions.is_empty() {
                out.push_str("    permissions: {}\n");
            } else {
                out.push_str("    permissions:\n");
                for (node, granted) in &g.permissions {
                    out.push_str(&format!("      {}: {}\n", q(node), granted));
                }
            }
            if !g.members.is_empty() {
                let names: Vec<String> = g
                    .members
                    .iter()
                    .map(|m| match g.accounts.get(m) {
                        Some(x) => q(&format!("{}|{}", m, x)),
                        None => q(m),
                    })
                    .collect();
                out.push_str(&format!("    members: [{}]\n", names.join(", ")));
            }
        }
        out
    }

    /// Enregistre `permissions.yml`.
    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(&self.path, self.render())
    }

    pub fn get(&self, name: &str) -> Option<&Group> {
        let name = name.to_lowercase();
        self.list.iter().find(|g| g.name == name)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut Group> {
        let name = name.to_lowercase();
        self.list.iter_mut().find(|g| g.name == name)
    }

    /// Groupes dont ce joueur est membre (le groupe par défaut en premier, s'il existe).
    /// `xuid` : son compte Xbox, s'il a été vérifié (voir [`Group::has`]).
    pub fn groups_of(&self, player: &str, xuid: Option<&str>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(d) = &self.default {
            if self.get(d).is_some() {
                out.push(d.clone());
            }
        }
        for g in &self.list {
            if g.has(player, xuid) && !out.contains(&g.name) {
                out.push(g.name.clone());
            }
        }
        out
    }

    /// Permissions d'un groupe, héritage compris : celles des groupes hérités d'abord, puis
    /// les siennes, qui les remplacent.
    fn collect(
        &self,
        name: &str,
        depth: usize,
        seen: &mut Vec<String>,
        out: &mut Vec<(String, bool)>,
    ) {
        if depth > MAX_DEPTH || seen.iter().any(|s| s == name) {
            return;
        }
        seen.push(name.to_string());
        let Some(g) = self.get(name) else {
            return;
        };
        for parent in &g.inherits {
            self.collect(parent, depth + 1, seen, out);
        }
        for (node, granted) in &g.permissions {
            out.retain(|(n, _)| n != node);
            out.push((node.clone(), *granted));
        }
    }

    /// Permissions d'un groupe, héritage compris.
    pub fn group_permissions(&self, name: &str) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        self.collect(&name.to_lowercase(), 0, &mut Vec::new(), &mut out);
        out
    }

    /// Permissions d'un joueur : celles de ses groupes (dans l'ordre), puis les siennes, qui
    /// passent avant.
    pub fn effective(
        &self,
        player: &str,
        xuid: Option<&str>,
        own: &[(String, bool)],
    ) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        for g in self.groups_of(player, xuid) {
            for (node, granted) in self.group_permissions(&g) {
                out.retain(|(n, _)| *n != node);
                out.push((node, granted));
            }
        }
        for (node, granted) in own {
            out.retain(|(n, _)| n != node);
            out.push((node.clone(), *granted));
        }
        out
    }

    /// Crée un groupe. Faux s'il existe déjà ou si le nom ne va pas.
    pub fn create(&mut self, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        if !valid_group(&name) || self.get(&name).is_some() || self.list.len() >= MAX_GROUPS {
            return false;
        }
        self.list.push(Group {
            name,
            ..Default::default()
        });
        true
    }

    /// Supprime un groupe (et les héritages qui le nomment). Faux s'il n'existait pas.
    pub fn delete(&mut self, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        let before = self.list.len();
        self.list.retain(|g| g.name != name);
        if self.list.len() == before {
            return false;
        }
        for g in &mut self.list {
            g.inherits.retain(|i| *i != name);
        }
        if self.default.as_deref() == Some(name.as_str()) {
            self.default = None;
        }
        true
    }

    /// Accorde (vrai), retire (faux) ou oublie (None) une permission dans un groupe.
    pub fn set_permission(&mut self, group: &str, node: &str, value: Option<bool>) -> bool {
        let node = node.trim().to_lowercase();
        if !valid_node(&node) {
            return false;
        }
        let Some(g) = self.get_mut(group) else {
            return false;
        };
        g.permissions.retain(|(n, _)| *n != node);
        if let Some(v) = value {
            if g.permissions.len() >= MAX_ENTRIES {
                return false;
            }
            g.permissions.push((node, v));
        }
        true
    }

    /// Ajoute (vrai) ou retire un groupe hérité. Faux si l'un des deux n'existe pas, ou si
    /// l'héritage ferait une boucle.
    pub fn set_inherit(&mut self, group: &str, parent: &str, on: bool) -> bool {
        let (group, parent) = (group.to_lowercase(), parent.to_lowercase());
        if self.get(&parent).is_none() || group == parent {
            return false;
        }
        if on {
            // (le parent ne doit pas déjà hériter de ce groupe)
            let mut seen = Vec::new();
            let mut tmp = Vec::new();
            self.collect(&parent, 0, &mut seen, &mut tmp);
            if seen.contains(&group) {
                return false;
            }
        }
        let Some(g) = self.get_mut(&group) else {
            return false;
        };
        g.inherits.retain(|i| *i != parent);
        if on {
            g.inherits.push(parent);
        }
        true
    }

    /// Ajoute (vrai) ou retire un joueur d'un groupe. Faux si le groupe n'existe pas.
    /// `xuid` : son compte vérifié, s'il est en jeu (il est lié tout de suite ; pour un
    /// retrait, son compte est retiré quel que soit le pseudo sous lequel il était inscrit).
    pub fn set_member(&mut self, group: &str, player: &str, xuid: Option<&str>, on: bool) -> bool {
        let key = player.trim().to_lowercase();
        if key.is_empty() || key.len() > 32 {
            return false;
        }
        let xuid = xuid.filter(|x| super::valid_xuid(x));
        let Some(g) = self.get_mut(group) else {
            return false;
        };
        let gone: Vec<String> = g
            .accounts
            .iter()
            .filter(|(n, x)| **n == key || Some(x.as_str()) == xuid)
            .map(|(n, _)| n.clone())
            .collect();
        for n in gone {
            g.accounts.remove(&n);
            g.members.retain(|m| *m != n);
        }
        g.members.retain(|m| *m != key);
        if on {
            if g.members.len() >= MAX_ENTRIES {
                return false;
            }
            g.members.push(key.clone());
            if let Some(x) = xuid {
                g.accounts.insert(key, x.to_string());
            }
        }
        true
    }

    /// Un joueur au compte vérifié arrive : ses inscriptions suivent son nouveau pseudo s'il
    /// en a changé, et celles par pseudo seul sont liées à son compte. Vrai si quelque chose
    /// a changé (à enregistrer).
    pub fn remember(&mut self, player: &str, xuid: &str) -> bool {
        let key = player.trim().to_lowercase();
        if key.is_empty() || key.len() > 32 || !super::valid_xuid(xuid) {
            return false;
        }
        let mut changed = false;
        for g in &mut self.list {
            let old = g
                .accounts
                .iter()
                .find(|(_, x)| x.as_str() == xuid)
                .map(|(n, _)| n.clone());
            match old {
                Some(old) if old == key => {}
                Some(old) => {
                    // (son nouveau pseudo déjà inscrit pour un autre compte : on n'y touche pas)
                    if g.accounts.contains_key(&key) {
                        continue;
                    }
                    g.accounts.remove(&old);
                    g.members.retain(|m| *m != key);
                    if let Some(m) = g.members.iter_mut().find(|m| **m == old) {
                        *m = key.clone();
                    }
                    g.accounts.insert(key.clone(), xuid.to_string());
                    changed = true;
                }
                None if g.members.contains(&key) && !g.accounts.contains_key(&key) => {
                    g.accounts.insert(key.clone(), xuid.to_string());
                    changed = true;
                }
                None => {}
            }
        }
        changed
    }

    /// Change le groupe de tous les joueurs (None : aucun). Faux si le groupe n'existe pas.
    pub fn set_default(&mut self, group: Option<&str>) -> bool {
        match group {
            Some(g) => {
                let g = g.to_lowercase();
                if self.get(&g).is_none() {
                    return false;
                }
                self.default = Some(g);
            }
            None => self.default = None,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "default: joueur\ngroups:\n  joueur:\n    permissions:\n      minecraft.command.me: true\n  moderateur:\n    inherits: [joueur]\n    permissions:\n      minecraft.command.kick: true\n      \"boutique.*\": true\n      minecraft.command.me: false\n    members: [Steve, alex]\n  vip:\n    permissions: [vip.chapeau, -vip.vol]\n";

    #[test]
    fn groups_are_read_inherited_and_written_back() {
        let (list, default) = Groups::parse(SAMPLE).unwrap();
        assert_eq!(default.as_deref(), Some("joueur"));
        assert_eq!(list.len(), 3);
        let g = Groups {
            list,
            default,
            path: PathBuf::new(),
        };
        assert_eq!(g.groups_of("STEVE", None), vec!["joueur", "moderateur"]);
        assert_eq!(g.groups_of("Enzo", None), vec!["joueur"]);
        let eff = g.effective("steve", None, &[]);
        // le groupe enfant remplace son parent
        assert!(eff.contains(&("minecraft.command.me".into(), false)));
        assert!(eff.contains(&("minecraft.command.kick".into(), true)));
        assert_eq!(
            g.get("vip").unwrap().permissions,
            vec![("vip.chapeau".into(), true), ("vip.vol".into(), false)]
        );
        // les permissions du joueur passent avant
        let eff = g.effective("steve", None, &[("minecraft.command.kick".into(), false)]);
        assert!(eff.contains(&("minecraft.command.kick".into(), false)));
        // relu à l'identique après écriture
        let (again, d2) = Groups::parse(&g.render()).unwrap();
        assert_eq!(again, g.list);
        assert_eq!(d2, g.default);
    }

    #[test]
    fn groups_change_and_refuse_loops() {
        let mut g = Groups::default();
        assert!(g.create("Modo") && !g.create("modo") && !g.create("mauvais nom"));
        assert!(g.create("aide"));
        assert!(g.set_inherit("modo", "aide", true));
        assert!(!g.set_inherit("aide", "modo", true), "boucle refusée");
        assert!(g.set_permission("aide", "minecraft.command.tp", Some(true)));
        assert!(!g.set_permission("aide", "Pas Valide", Some(true)));
        assert!(g.set_member("modo", "Lea", None, true));
        assert_eq!(g.groups_of("lea", None), vec!["modo"]);
        assert!(g
            .effective("lea", None, &[])
            .contains(&("minecraft.command.tp".into(), true)));
        assert!(g.delete("aide"));
        assert!(g.get("modo").unwrap().inherits.is_empty());
        assert!(g.effective("lea", None, &[]).is_empty());
        assert!(Groups::parse("groups:\n  modo:\n    permissions: [\"a b\"]\n").is_err());
    }

    #[test]
    fn members_follow_their_account() {
        let text = "groups:\n  modo:\n    permissions: [minecraft.command.kick]\n    members: [Steve, \"alex|2535400000000002\"]\n";
        let (list, default) = Groups::parse(text).unwrap();
        let mut g = Groups {
            list,
            default,
            path: PathBuf::new(),
        };
        // Membre par pseudo seul : lié au compte vérifié qui arrive sous ce pseudo
        assert!(g.remember("Steve", "2535400000000001"));
        assert!(!g.remember("Steve", "2535400000000001"));
        // Il change de pseudo : toujours membre, sous son nouveau pseudo
        assert!(g.remember("Steve2", "2535400000000001"));
        assert_eq!(
            g.groups_of("steve2", Some("2535400000000001")),
            vec!["modo"]
        );
        assert_eq!(g.get("modo").unwrap().members, vec!["steve2", "alex"]);
        // Un autre compte qui prend son ancien pseudo, ou celui d'Alex, n'en est pas
        assert!(g.groups_of("steve", Some("2535400000000009")).is_empty());
        assert!(g.groups_of("alex", Some("2535400000000009")).is_empty());
        assert!(!g.remember("alex", "2535400000000009"));
        // Sans compte vérifié : le pseudo seul
        assert_eq!(g.groups_of("alex", None), vec!["modo"]);
        // Écrit puis relu à l'identique
        let (again, _) = Groups::parse(&g.render()).unwrap();
        assert_eq!(again, g.list);
        // Retrait par le compte, quel que soit le pseudo
        assert!(g.set_member("modo", "Autre", Some("2535400000000001"), false));
        assert_eq!(g.get("modo").unwrap().members, vec!["alex"]);
    }
}
