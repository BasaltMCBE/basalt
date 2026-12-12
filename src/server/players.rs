//! État d'un joueur : attributs, mode de jeu, capacités, objets désactivés.

use super::*;

impl Server {
    /// Envoie au joueur sa vie, sa faim et son expérience.
    pub(super) fn sync_attributes(&mut self, addr: &SocketAddr) {
        self.send_attributes(addr, false);
    }

    /// Tous les attributs (vitesses comprises) : seulement à l'arrivée et à la réapparition,
    /// sinon le sprint en cours serait annulé.
    pub(super) fn send_attributes(&mut self, addr: &SocketAddr, full: bool) {
        let packet = match self.clients.get(addr) {
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL => match &c.data {
                Some(d) if full => bedrock::update_attributes_with(
                    c.id as u64,
                    d.health,
                    d.max_health,
                    d.food,
                    d.xp_level,
                    d.xp_progress,
                    c.absorption,
                ),
                Some(d) => bedrock::update_vitals(
                    c.id as u64,
                    d.health,
                    d.max_health,
                    d.food,
                    d.xp_level,
                    d.xp_progress,
                    c.absorption,
                ),
                None => return,
            },
            _ => return,
        };
        if !self.refused_extras.contains(&bedrock::ID_UPDATE_ATTRIBUTES) {
            self.send(addr, bedrock::ID_UPDATE_ATTRIBUTES, &packet);
        }
    }

    /// Change le mode de jeu d'un joueur et l'en informe. Faux si un plugin s'y oppose.
    pub(super) fn set_gamemode(&mut self, addr: &SocketAddr, mode: GameMode) -> bool {
        let out = self.fire(
            "PlayerGameModeChangeEvent",
            vec![
                ("player", self.name_json(addr)),
                ("newGamemode", Json::Num(mode.save_id() as f64)),
            ],
        );
        if cancelled(&out) {
            return false;
        }
        match self.clients.get_mut(addr) {
            Some(c) => {
                c.mode = mode;
                c.fall_peak = None;
            }
            None => return false,
        }
        self.send(
            addr,
            bedrock::ID_SET_PLAYER_GAME_TYPE,
            &bedrock::set_time(mode.bedrock_id()),
        );
        self.send_abilities(addr);
        true
    }

    /// Envoie au jeu ses capacités : mode de jeu, opérateur, vol permis par un plugin.
    pub(super) fn send_abilities(&mut self, addr: &SocketAddr) {
        let Some((id, mode, fly, flying)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.mode, c.allow_flight, c.flying))
        else {
            return;
        };
        let op = self.is_op(&self.name_at(addr));
        self.send(
            addr,
            bedrock::ID_UPDATE_ABILITIES,
            &bedrock::update_abilities_fly(id, mode, op, fly, flying),
        );
    }

    /// `joueur:setAllowFlight` : vol permis (ou retiré) en survie et en aventure. Retiré en
    /// plein vol, le joueur tombe : sa chute compte à partir de là.
    pub(super) fn set_allow_flight(&mut self, addr: &SocketAddr, allow: bool) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        if c.allow_flight == allow {
            return;
        }
        c.allow_flight = allow;
        if !allow {
            if c.flying && !c.mode.may_fly() {
                c.flying = false;
                c.fall_peak = None;
            }
        }
        self.send_abilities(addr);
    }

    /// Relit la liste des objets et blocs désactivés.
    pub(super) fn load_disabled(&mut self) {
        if let Ok(text) = std::fs::read_to_string(self.cfg.root.join("disabled.txt")) {
            self.disabled = text
                .lines()
                .map(|l| {
                    l.trim()
                        .trim_start_matches("minecraft:")
                        .to_ascii_lowercase()
                })
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            if !self.disabled.is_empty() {
                info!(
                    "{} objet(s) ou bloc(s) désactivé(s) (disabled.txt)",
                    self.disabled.len()
                );
            }
        }
    }

    /// Enregistre la liste des objets et blocs désactivés.
    pub(super) fn save_disabled(&self) {
        let mut names: Vec<&String> = self.disabled.iter().collect();
        names.sort_unstable();
        let text: String = std::iter::once(
            "# Objets et blocs désactivés : un nom par ligne (voir docs/API.md)".to_string(),
        )
        .chain(names.into_iter().cloned())
        .map(|l| l + "\n")
        .collect();
        if let Err(e) = std::fs::write(self.cfg.root.join("disabled.txt"), text) {
            warn!("disabled.txt : {}", e);
        }
    }

    /// L'objet tenu par ce joueur est-il désactivé (sans le prévenir) ?
    pub(super) fn held_is_disabled(&self, addr: &SocketAddr) -> bool {
        if self.disabled.is_empty() {
            return false;
        }
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let name = self.held_name(c);
        !name.is_empty()
            && self
                .disabled
                .contains(name.trim_start_matches("minecraft:"))
    }

    /// L'objet tenu par ce joueur est-il désactivé ? Si oui, il en est prévenu et son
    /// inventaire lui est renvoyé (le jeu a pu mimer l'action).
    pub(super) fn held_disabled(&mut self, addr: &SocketAddr) -> bool {
        if !self.held_is_disabled(addr) {
            return false;
        }
        // (un même geste arrive souvent en plusieurs paquets : le joueur n'est prévenu qu'une
        // fois par seconde)
        let tick = self.tick;
        let tell = match self.clients.get_mut(addr) {
            Some(c) if tick.saturating_sub(c.told_off_at) >= 20 || c.told_off_at == 0 => {
                c.told_off_at = tick.max(1);
                true
            }
            _ => false,
        };
        if tell {
            self.reply(Some(*addr), "§cCet objet est désactivé sur ce serveur");
        }
        self.send_inventory(addr);
        true
    }
}
