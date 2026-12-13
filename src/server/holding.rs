//! Objets de plugin qu'on garde enfoncés (réglage `hold` de `server.items.create`) : armes
//! automatiques, lance-flammes, objets qu'on charge…
//!
//! Pour un objet ordinaire, le jeu n'envoie qu'un clic dans le vide, puis le répète toutes
//! les 32 ticks (1,6 seconde) tant que le bouton reste tenu : impossible d'en faire une arme
//! automatique. Un objet `hold` est déclaré au jeu comme la lance (une heure d'usage, voir
//! `item::custom`) : le jeu annonce l'appui (clic dans le vide) puis le relâchement
//! (transaction « objet relâché »). Entre les deux, le serveur appelle PlayerItemHoldEvent à
//! chaque tick, et PlayerItemReleaseEvent à la fin.

use super::*;

impl Server {
    /// L'identifiant de l'objet tenu, s'il se garde enfoncé.
    fn held_down_item(&self, c: &Client) -> Option<i16> {
        let held = c.inv.held();
        if held.is_empty() || !crate::item::custom::any() {
            return None;
        }
        let name = &self.data.as_ref()?.item_by_id(held.id)?.name;
        crate::item::custom::holds(name).then_some(held.id)
    }

    /// Clic dans le vide : l'appui commence si l'objet tenu se garde enfoncé. Vrai dans ce
    /// cas (le clic n'a pas d'autre effet), y compris quand l'appui était déjà en cours.
    pub(super) fn start_holding(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(id) = self.clients.get(addr).and_then(|c| self.held_down_item(c)) else {
            return false;
        };
        if let Some(c) = self.clients.get_mut(addr) {
            // (un clic répété pendant l'appui ne le recommence pas)
            if c.holding.map(|(_, held)| held) != Some(id) {
                c.holding = Some((tick, id));
            }
        }
        true
    }

    /// Vrai si l'objet tenu se garde enfoncé : son clic dans le vide n'est pas un usage
    /// ordinaire répété (PlayerItemUseEvent n'est appelé qu'au début de l'appui).
    pub(super) fn already_holding(&self, addr: &SocketAddr) -> bool {
        self.clients.get(addr).is_some_and(|c| {
            c.holding.is_some() && c.holding.map(|(_, id)| id) == self.held_down_item(c)
        })
    }

    /// Le bouton est relâché (ou l'appui s'interrompt) : PlayerItemReleaseEvent. Vrai si un
    /// appui était en cours.
    pub(super) fn stop_holding(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some((since, id)) = self.clients.get_mut(addr).and_then(|c| c.holding.take()) else {
            return false;
        };
        if self.plugins.listens("PlayerItemReleaseEvent") {
            let item = self.held_or_named(addr, id);
            self.fire(
                "PlayerItemReleaseEvent",
                vec![
                    ("player", self.name_json(addr)),
                    ("item", item),
                    ("ticks", Json::Num(tick.saturating_sub(since) as f64)),
                ],
            );
        }
        true
    }

    /// L'objet tenu, s'il est toujours celui de l'appui ; sinon l'objet de l'appui, seul (il
    /// vient de quitter la main).
    fn held_or_named(&self, addr: &SocketAddr, id: i16) -> Json {
        match self.clients.get(addr).map(|c| c.inv.held()) {
            Some(h) if h.id == id && !h.is_empty() => self.stack_json(&h, h.count),
            _ => self.stack_json(&inventory::ItemStack::new(id, 1, 0), 1),
        }
    }

    /// Chaque tick : PlayerItemHoldEvent pour chaque joueur qui garde un objet enfoncé. L'appui
    /// cesse quand l'objet quitte la main, à la mort, en spectateur ou au départ du joueur.
    pub(super) fn holding_tick(&mut self) {
        let tick = self.tick;
        let mut held = Vec::new();
        let mut over = Vec::new();
        for (addr, c) in &self.clients {
            let Some((since, id)) = c.holding else {
                continue;
            };
            let still = c.joined
                && c.dead.is_none()
                && !c.mode.is_spectator()
                && self.held_down_item(c) == Some(id);
            if still {
                held.push((*addr, since));
            } else {
                over.push(*addr);
            }
        }
        for addr in over {
            self.stop_holding(&addr);
        }
        if held.is_empty() || !self.plugins.listens("PlayerItemHoldEvent") {
            return;
        }
        for (addr, since) in held {
            let Some(h) = self.clients.get(&addr).map(|c| c.inv.held()) else {
                continue;
            };
            let item = self.stack_json(&h, h.count);
            self.fire(
                "PlayerItemHoldEvent",
                vec![
                    ("player", self.name_json(&addr)),
                    ("item", item),
                    ("ticks", Json::Num(tick.saturating_sub(since) as f64)),
                ],
            );
        }
    }

    /// Le joueur balance le bras (clic gauche : frapper, miner, ou cliquer dans le vide) :
    /// PlayerArmSwingEvent, avec l'objet tenu. Le jeu répète le geste tant que le clic reste
    /// enfoncé, ce qui permet d'en faire une arme qui tire au clic gauche.
    pub(super) fn arm_swing_event(&mut self, addr: &SocketAddr, action: String) {
        let Some(item) = self.clients.get(addr).map(|c| {
            let h = c.inv.held();
            if h.is_empty() {
                Json::Null
            } else {
                self.stack_json(&h, h.count)
            }
        }) else {
            return;
        };
        self.fire(
            "PlayerArmSwingEvent",
            vec![
                ("player", self.name_json(addr)),
                ("item", item),
                ("action", Json::Str(action)),
            ],
        );
    }
}
