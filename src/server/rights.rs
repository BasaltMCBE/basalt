//! Droits fins des joueurs : chaque commande du jeu a sa permission
//! (`minecraft.command.<nom>`), les groupes de `permissions.yml` (modérateur, vip…) en
//! accordent ou en retirent, et `/perm` les gère en jeu ou depuis la console. Les plugins y
//! ont accès (`server.permissions`, `joueur:getGroups()`…).

use super::*;
use crate::permission::groups::{valid_group, valid_node};
use crate::permission::{command_node, PermDefault};

impl Server {
    /// Charge `permissions.yml`.
    pub(super) fn load_groups(&mut self) {
        self.groups =
            crate::permission::groups::Groups::load(&self.cfg.root.join("permissions.yml"));
        if !self.groups.list.is_empty() {
            info!(
                "Groupes de permissions : {}",
                self.groups
                    .list
                    .iter()
                    .map(|g| g.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        self.refresh_groups_snap();
    }

    /// Ce que les plugins voient des groupes.
    pub(super) fn refresh_groups_snap(&mut self) {
        let list = self
            .groups
            .list
            .iter()
            .map(|g| crate::lua::GroupSnap {
                name: g.name.clone(),
                permissions: g.permissions.clone(),
                inherits: g.inherits.clone(),
                members: g.members.clone(),
                default: self.groups.default.as_deref() == Some(g.name.as_str()),
            })
            .collect();
        self.groups_snap = Arc::new(list);
    }

    /// Permissions propres à un joueur en jeu (réglées par `/perm` ou un plugin).
    fn own_permissions(&self, name: &str) -> Vec<(String, bool)> {
        self.addr_of(name)
            .and_then(|a| self.clients.get(&a))
            .and_then(|c| c.data.as_ref())
            .map(|d| d.permissions.clone())
            .unwrap_or_default()
    }

    /// Toutes les permissions d'un joueur : celles de ses groupes, puis les siennes.
    pub(super) fn effective_permissions(&self, name: &str) -> Vec<(String, bool)> {
        let xuid = self.verified_xuid(name);
        self.groups
            .effective(name, xuid.as_deref(), &self.own_permissions(name))
    }

    /// Permissions connues, avec leur règle par défaut : celles des plugins et celles des
    /// commandes du jeu.
    pub(super) fn declared_permissions(&self) -> Vec<(String, PermDefault)> {
        let mut all = self.plugins.permissions();
        for c in VanillaCommands::all() {
            let node = command_node(c.name);
            if !all.iter().any(|(n, _)| *n == node) {
                all.push((
                    node,
                    if c.op {
                        PermDefault::Op
                    } else {
                        PermDefault::Everyone
                    },
                ));
            }
        }
        all
    }

    /// Ce joueur a-t-il cette permission ?
    pub(super) fn has_permission(&self, name: &str, node: &str) -> bool {
        permission::check(
            self.is_op(name),
            &self.effective_permissions(name),
            &self.declared_permissions(),
            node,
        )
    }

    /// Ce joueur peut-il lancer cette commande du jeu ? Les opérateurs ont toutes les
    /// commandes réservées aux opérateurs, sauf celles qu'un groupe ou un réglage leur retire ;
    /// un joueur ordinaire a celles que ses groupes lui donnent.
    pub(super) fn may_run(&self, name: &str, def: &crate::command::CommandDef) -> bool {
        let own = self.effective_permissions(name);
        let node = command_node(def.name);
        match permission::matching(&own, &node) {
            Some(granted) => granted,
            None => !def.op || self.is_op(name),
        }
    }

    /// Les droits de ce joueur ont changé : le jeu reçoit la nouvelle liste de ses commandes.
    pub(super) fn rights_changed(&mut self, name: &str) {
        if let Some(addr) = self.addr_of(name) {
            self.send_commands(&addr);
        }
    }

    /// Tous les joueurs en jeu reçoivent de nouveau leurs commandes (un groupe a changé).
    fn rights_changed_all(&mut self) {
        let all: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined)
            .map(|(a, _)| *a)
            .collect();
        for a in all {
            self.send_commands(&a);
        }
    }

    /// Enregistre les groupes après un changement et prévient les joueurs.
    fn groups_changed(&mut self) -> Result<(), String> {
        self.refresh_groups_snap();
        self.rights_changed_all();
        self.groups
            .save()
            .map_err(|e| format!("permissions.yml non enregistré : {}", e))
    }

    /// Une permission tapée : « a.b » (accordée), « -a.b » (retirée).
    fn read_value(word: &str) -> Option<Option<bool>> {
        match word.to_ascii_lowercase().as_str() {
            "true" | "oui" | "yes" | "allow" | "1" => Some(Some(true)),
            "false" | "non" | "no" | "deny" | "0" => Some(Some(false)),
            "default" | "reset" | "unset" | "none" => Some(None),
            _ => None,
        }
    }

    /// `/perm …` : renvoie la réponse à afficher.
    pub(super) fn perm_command(&mut self, args: &[String]) -> String {
        const USAGE: &str = "§cUsage : /perm groups | group <groupe> create|delete|info | group <groupe> set <permission> <true|false|default> | group <groupe> inherit|uninherit <autre> | group <groupe> default | user <joueur> info | user <joueur> add|remove <groupe> | user <joueur> set <permission> <true|false|default> | check <joueur> <permission> | reload";
        let arg = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
        let lower = |i: usize| arg(i).to_ascii_lowercase();
        match lower(0).as_str() {
            "groups" | "list" => {
                if self.groups.list.is_empty() {
                    return "Aucun groupe. Créez-en un : /perm group <nom> create".into();
                }
                let names: Vec<String> = self
                    .groups
                    .list
                    .iter()
                    .map(|g| {
                        let d = if self.groups.default.as_deref() == Some(g.name.as_str()) {
                            " (tous)"
                        } else {
                            ""
                        };
                        format!("{}{} : {} membre(s)", g.name, d, g.members.len())
                    })
                    .collect();
                format!("§2Groupes : §f{}", names.join(", "))
            }
            "reload" => {
                self.load_groups();
                self.rights_changed_all();
                format!(
                    "§2permissions.yml relu : {} groupe(s)",
                    self.groups.list.len()
                )
            }
            "check" => {
                let (who, node) = (arg(1), lower(2));
                if who.is_empty() || node.is_empty() {
                    return USAGE.into();
                }
                let yes = self.has_permission(who, &node);
                format!(
                    "{} {} la permission {}",
                    who,
                    if yes { "§aa" } else { "§cn'a pas" },
                    node
                )
            }
            "group" => {
                let group = lower(1);
                if !valid_group(&group) {
                    return "§cNom de groupe invalide (minuscules, chiffres, _ et -)".into();
                }
                let action = lower(2);
                if action != "create" && self.groups.get(&group).is_none() {
                    return format!("§cGroupe inconnu : {}", group);
                }
                let result = match action.as_str() {
                    "create" => {
                        if !self.groups.create(&group) {
                            return format!("§cLe groupe {} existe déjà", group);
                        }
                        format!("§2Groupe {} créé", group)
                    }
                    "delete" => {
                        self.groups.delete(&group);
                        format!("§2Groupe {} supprimé", group)
                    }
                    "info" | "" => {
                        let g = self.groups.get(&group).cloned().unwrap_or_default();
                        let perms: Vec<String> = g
                            .permissions
                            .iter()
                            .map(|(n, v)| if *v { n.clone() } else { format!("-{}", n) })
                            .collect();
                        return format!(
                            "§2Groupe {}§f : hérite de [{}] ; permissions [{}] ; membres [{}]",
                            g.name,
                            g.inherits.join(", "),
                            perms.join(", "),
                            g.members.join(", ")
                        );
                    }
                    "set" => {
                        let node = lower(3);
                        let Some(value) = Self::read_value(arg(4)) else {
                            return USAGE.into();
                        };
                        if !valid_node(&node) {
                            return format!("§cPermission invalide : {}", node);
                        }
                        self.groups.set_permission(&group, &node, value);
                        match value {
                            Some(true) => format!("§2{} accordée au groupe {}", node, group),
                            Some(false) => format!("§2{} retirée au groupe {}", node, group),
                            None => {
                                format!("§2{} : le groupe {} suit la règle par défaut", node, group)
                            }
                        }
                    }
                    "inherit" | "uninherit" => {
                        let parent = lower(3);
                        let on = action == "inherit";
                        if !self.groups.set_inherit(&group, &parent, on) {
                            return format!(
                                "§cImpossible : le groupe {} n'existe pas, ou l'héritage ferait une boucle",
                                parent
                            );
                        }
                        if on {
                            format!("§2{} hérite maintenant de {}", group, parent)
                        } else {
                            format!("§2{} n'hérite plus de {}", group, parent)
                        }
                    }
                    "default" => {
                        self.groups.set_default(Some(&group));
                        format!(
                            "§2Tous les joueurs sont maintenant dans le groupe {}",
                            group
                        )
                    }
                    "nodefault" => {
                        self.groups.set_default(None);
                        "§2Plus de groupe pour tous les joueurs".to_string()
                    }
                    _ => return USAGE.into(),
                };
                match self.groups_changed() {
                    Ok(()) => result,
                    Err(e) => format!("{} §c({})", result, e),
                }
            }
            "user" | "player" => {
                let who = arg(1).to_string();
                if who.is_empty() || who.len() > 32 {
                    return USAGE.into();
                }
                match lower(2).as_str() {
                    "info" | "" => {
                        let xuid = self.verified_xuid(&who);
                        let groups = self.groups.groups_of(&who, xuid.as_deref());
                        let own: Vec<String> = self
                            .own_permissions(&who)
                            .iter()
                            .map(|(n, v)| if *v { n.clone() } else { format!("-{}", n) })
                            .collect();
                        format!(
                            "§2{}§f : opérateur {} ; groupes [{}] ; permissions propres [{}]",
                            who,
                            if self.is_op(&who) { "oui" } else { "non" },
                            groups.join(", "),
                            own.join(", ")
                        )
                    }
                    "add" | "remove" => {
                        let group = lower(3);
                        let on = lower(2) == "add";
                        let xuid = self.verified_xuid(&who);
                        if !self.groups.set_member(&group, &who, xuid.as_deref(), on) {
                            return format!("§cGroupe inconnu : {}", group);
                        }
                        let text = if on {
                            format!("§2{} ajouté au groupe {}", who, group)
                        } else {
                            format!("§2{} retiré du groupe {}", who, group)
                        };
                        self.refresh_groups_snap();
                        self.rights_changed(&who);
                        match self.groups.save() {
                            Ok(()) => text,
                            Err(e) => {
                                format!("{} §c(permissions.yml non enregistré : {})", text, e)
                            }
                        }
                    }
                    "set" => {
                        let node = lower(3);
                        let Some(value) = Self::read_value(arg(4)) else {
                            return USAGE.into();
                        };
                        if !valid_node(&node) {
                            return format!("§cPermission invalide : {}", node);
                        }
                        let Some(d) = self
                            .addr_of(&who)
                            .and_then(|a| self.clients.get_mut(&a))
                            .and_then(|c| c.data.as_mut())
                        else {
                            return format!(
                                "§c{} n'est pas en jeu : ses permissions propres se règlent quand il est là (ou passez par un groupe)",
                                who
                            );
                        };
                        d.permissions.retain(|(n, _)| *n != node);
                        if let Some(v) = value {
                            if d.permissions.len() >= 256 {
                                return "§cTrop de permissions propres pour ce joueur".into();
                            }
                            d.permissions.push((node.clone(), v));
                        }
                        self.rights_changed(&who);
                        match value {
                            Some(true) => format!("§2{} accordée à {}", node, who),
                            Some(false) => format!("§2{} retirée à {}", node, who),
                            None => format!("§2{} : {} suit ses groupes", node, who),
                        }
                    }
                    _ => USAGE.into(),
                }
            }
            _ => USAGE.into(),
        }
    }

    /// `server.permissions` d'un plugin : (ordre, groupe, suite).
    pub(super) fn plugin_perm_action(
        &mut self,
        plugin: &str,
        order: &str,
        group: &str,
        extra: &str,
    ) {
        let mut words: Vec<String> = Vec::new();
        match order {
            "nodefault" => {
                self.groups.set_default(None);
                if let Err(e) = self.groups_changed() {
                    warn!("Plugin {} : {}", plugin, e);
                }
                return;
            }
            "create" | "delete" | "default" => {
                words.extend(["group".into(), group.into(), order.into()]);
            }
            "set" | "inherit" | "uninherit" => {
                words.extend(["group".into(), group.into(), order.into()]);
                words.extend(extra.split('|').map(|s| s.to_string()));
            }
            "add" | "remove" => {
                // (extra : le pseudo)
                words.extend(["user".into(), extra.into(), order.into(), group.into()]);
            }
            _ => return,
        }
        let answer = self.perm_command(&words);
        if answer.starts_with("§c") {
            warn!(
                "Plugin {} : {}",
                plugin,
                crate::log::clean(answer.trim_start_matches("§c"), 200)
            );
        }
    }
}
