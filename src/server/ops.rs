//! Opérateurs et liste blanche : fichiers, commandes de console, liens avec le compte Xbox
//! et le proxy.

use super::*;

impl Server {
    /// Le joueur à cette adresse est-il opérateur ? (Cherché dans tous les mondes : une
    /// commande qui vise un joueur d'un autre monde s'exécute chez lui.)
    pub(super) fn op_at(&self, addr: &SocketAddr) -> bool {
        self.everyone()
            .into_iter()
            .find(|(_, a, _)| *a == addr)
            .and_then(|(_, _, c)| c.name.as_deref())
            .is_some_and(|n| self.is_op(n))
    }

    /// Charge les listes du serveur (opérateurs et liste blanche), rangées à côté de
    /// server.properties : elles valent pour tous les mondes.
    pub(super) fn load_ops(&mut self) {
        let path = self.cfg.root.join("ops.txt");
        // Une version précédente rangeait ops.txt dans le dossier du monde : on le déplace
        let old = std::path::Path::new(&self.cfg.world_dir).join("ops.txt");
        if !path.exists() && old.exists() {
            match std::fs::rename(&old, &path).or_else(|_| std::fs::copy(&old, &path).map(|_| ())) {
                Ok(()) => info!(
                    "Liste des opérateurs déplacée de {} vers {}",
                    old.display(),
                    path.display()
                ),
                Err(e) => warn!(
                    "Liste des opérateurs non déplacée ({}) : {}",
                    old.display(),
                    e
                ),
            }
        }
        self.ops = OpList::load(&path);
        self.whitelist = NameList::load(&self.cfg.root.join("white-list.txt"));
        self.banned_players =
            crate::permission::bans::BanList::load(&self.cfg.root.join("banned-players.txt"));
        self.banned_ips =
            crate::permission::bans::BanList::load(&self.cfg.root.join("banned-ips.txt"));
        self.refresh_bans_snap();
        if !self.banned_players.is_empty() || !self.banned_ips.is_empty() {
            info!(
                "Bannissements : {} joueur(s), {} adresse(s) IP",
                self.banned_players.len(),
                self.banned_ips.len()
            );
        }
        if self.cfg.white_list {
            info!(
                "Liste blanche active : {} joueur(s) inscrit(s), plus {} opérateur(s)",
                self.whitelist.len(),
                self.ops.len()
            );
            if !self.cfg.xbox_auth {
                warn!("Liste blanche sans authentification Xbox (xbox-auth=off) : les pseudos ne sont pas vérifiés, n'importe qui peut prendre celui d'un joueur inscrit");
            }
        }
    }

    /// Ce joueur peut-il entrer ? Toujours si la liste blanche est éteinte ; sinon il faut
    /// y être inscrit ou être opérateur.
    pub(super) fn is_whitelisted(&self, name: &str) -> bool {
        let xuid = self.verified_xuid(name);
        self.is_whitelisted_as(name, xuid.as_deref())
    }

    /// Comme [`Self::is_whitelisted`], pour un joueur dont on connaît le compte vérifié
    /// (`xuid`), même s'il n'est pas encore en jeu.
    pub(super) fn is_whitelisted_as(&self, name: &str, xuid: Option<&str>) -> bool {
        !self.cfg.white_list
            || self.whitelist.allows(name, xuid)
            || self.ops.allows(name, xuid)
            || self.link.is_network_op(name)
    }

    /// Commande `whitelist` de la console.
    pub(super) fn whitelist_command(&mut self, args: &[&str]) {
        match (args.first().copied().unwrap_or(""), args.get(1)) {
            (state @ ("on" | "off"), _) => {
                self.cfg.white_list = state == "on";
                if let Err(e) = self.cfg.store(
                    "players.white-list",
                    if self.cfg.white_list { "true" } else { "false" },
                ) {
                    warn!("Réglage non enregistré dans server.properties : {}", e);
                }
                info!(
                    "Liste blanche {}",
                    if self.cfg.white_list {
                        "activée : seuls les joueurs inscrits et les opérateurs peuvent entrer"
                    } else {
                        "désactivée : tout le monde peut entrer"
                    }
                );
                if self.cfg.white_list {
                    if !self.cfg.xbox_auth {
                        warn!("xbox-auth=off : les pseudos ne sont pas vérifiés, la liste blanche peut être contournée");
                    }
                    // Les joueurs déjà en jeu qui n'y figurent pas sont expulsés
                    let out: Vec<String> = self
                        .players()
                        .into_iter()
                        .filter(|n| !self.is_whitelisted(n))
                        .collect();
                    for name in out {
                        self.kick_player(&name, "Le serveur vient de passer en liste blanche.");
                    }
                }
            }
            (verb @ ("add" | "remove"), Some(name)) => {
                let xuid = self.verified_xuid(name);
                match self
                    .whitelist
                    .set_player(name, xuid.as_deref(), verb == "add")
                {
                    Ok(true) => {
                        info!(
                            "{} {} la liste blanche",
                            name,
                            if verb == "add" {
                                "ajouté à"
                            } else {
                                "retiré de"
                            }
                        );
                        if verb == "remove" && !self.is_whitelisted(name) {
                            self.kick_player(name, "Vous avez été retiré de la liste blanche.");
                        }
                    }
                    Ok(false) => info!(
                        "{} {} la liste blanche",
                        name,
                        if verb == "add" {
                            "est déjà dans"
                        } else {
                            "n'est pas dans"
                        }
                    ),
                    Err(e) => warn!("Liste blanche non enregistrée : {}", e),
                }
            }
            ("list", _) => {
                let list = self.whitelist.list();
                info!(
                    "Liste blanche {} — {} joueur(s) : {}",
                    if self.cfg.white_list {
                        "active"
                    } else {
                        "éteinte"
                    },
                    list.len(),
                    list.join(", ")
                );
            }
            ("reload", _) => {
                self.whitelist.reload();
                info!("Liste blanche relue : {} joueur(s)", self.whitelist.len());
            }
            _ => {
                info!("Usage : whitelist on | off | add <joueur> | remove <joueur> | list | reload")
            }
        }
    }

    /// Opérateur ici : inscrit dans ops.txt, ou opérateur du réseau (ops.txt du proxy, pour
    /// un joueur arrivé par le proxy).
    /// Un pseudo inscrit dans ops.txt mais lié à un autre compte Xbox ne compte pas : c'est
    /// quelqu'un qui a pris l'ancien pseudo d'un opérateur.
    pub(crate) fn is_op(&self, name: &str) -> bool {
        let xuid = self.verified_xuid(name);
        self.ops.allows(name, xuid.as_deref()) || self.link.is_network_op(name)
    }

    /// Le proxy a changé le rang d'opérateur du réseau d'un joueur : ses capacités et ses
    /// commandes suivent tout de suite, et il est prévenu.
    pub(super) fn apply_network_ops(&mut self) {
        for (addr, op) in self.link.take_op_changes() {
            let Some(name) = self.clients.get(&addr).and_then(|c| c.name.clone()) else {
                continue;
            };
            if op {
                info!("{} est maintenant opérateur du réseau (proxy)", name);
            } else {
                info!("{} n'est plus opérateur du réseau (proxy)", name);
            }
            if !self.clients.get(&addr).is_some_and(|c| c.joined) {
                continue;
            }
            self.send_abilities(&addr);
            self.send_commands(&addr);
            // (rien à dire s'il reste opérateur par l'ops.txt de ce serveur)
            let xuid = self.verified_xuid(&name);
            if !self.ops.allows(&name, xuid.as_deref()) {
                let text = self.t(&addr, if op { "op.granted" } else { "op.revoked" }, &[]);
                self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            }
        }
    }

    /// Donne ou retire le rang d'opérateur, et l'enregistre.
    pub(super) fn set_op(&mut self, name: &str, op: bool) {
        // (joueur en jeu au compte vérifié : l'entrée est liée à son compte)
        let xuid = self.verified_xuid(name);
        match self.ops.set_player(name, xuid.as_deref(), op) {
            Ok(true) => {
                info!(
                    "{} {} opérateur",
                    name,
                    if op { "est maintenant" } else { "n'est plus" }
                );
                // Ses droits et ses commandes changent tout de suite : le jeu reçoit ses
                // nouvelles capacités (le « / » du chat) et la nouvelle liste de commandes
                if let Some(addr) = self.addr_of(name) {
                    self.send_abilities(&addr);
                    self.send_commands(&addr);
                    // Le joueur concerné est prévenu, dans sa langue
                    let text = self.t(&addr, if op { "op.granted" } else { "op.revoked" }, &[]);
                    self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
            }
            // Rien n'a changé : on le dit, sinon la commande semble sans effet
            Ok(false) => info!(
                "{} {}",
                name,
                if op {
                    "est déjà opérateur"
                } else {
                    "n'est pas opérateur"
                }
            ),
            Err(e) => warn!("Liste des opérateurs non enregistrée : {}", e),
        }
    }
}
