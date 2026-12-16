//! Inventaires : demandes d'inventaire du jeu, fabrication vérifiée, conteneurs ouverts
//! et blocs regardés par plusieurs joueurs.

use super::*;

/// Grille de fabrication du jeu : 2×2 de l'inventaire (28 à 31) et 3×3 de l'établi (32 à 40).
const CRAFT_GRID: [usize; 13] = [28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40];

/// Distance au-delà de laquelle une ouverture en attente des plugins est abandonnée : celle
/// d'un clic sur un bloc (`on_block_use`).
const OPEN_REACH: f32 = 8.0;

/// Ouverture de bloc en attente de la réponse en retard des plugins (InventoryOpenEvent).
pub(super) struct LateOpen {
    pub(super) addr: SocketAddr,
    /// Pseudo du joueur (une adresse reprise par une nouvelle connexion n'hérite de rien)
    pub(super) player: String,
    /// Monde du bloc
    pub(super) realm: String,
    pub(super) pos: (i32, i32, i32),
    /// Bloc cliqué : changé entre-temps (cassé, remplacé), l'ouverture est abandonnée
    pub(super) state: u32,
    pub(super) container: crate::block::ContainerType,
    pub(super) name: String,
    pub(super) since: Instant,
}

/// Écran du jeu d'un bloc : (type d'écran, four, atelier sans inventaire propre) ; None :
/// écran pas encore géré par le serveur.
fn screen_of(container: crate::block::ContainerType) -> Option<(u8, bool, bool)> {
    use crate::block::ContainerType as C;
    let (screen, furnace) = match container {
        C::Chest | C::Barrel | C::ShulkerBox | C::EnderChest => (Some(0u8), false),
        C::CraftingTable => (Some(1), false),
        C::Furnace => (Some(2), true),
        C::BlastFurnace => (Some(27), true),
        C::Smoker => (Some(28), true),
        C::Dispenser => (Some(6), false),
        C::Dropper => (Some(7), false),
        C::Hopper => (Some(8), false),
        C::EnchantingTable => (Some(3), false),
        C::BrewingStand => (Some(4), false),
        C::Stonecutter => (Some(29), false),
        C::SmithingTable => (Some(33), false),
        C::Anvil => (Some(5), false),
        C::Grindstone => (Some(26), false),
        C::Loom => (Some(24), false),
        C::Beacon => (Some(13), false),
        C::Crafter => (Some(36), false),
        C::CartographyTable => (Some(30), false),
        _ => (None, false),
    };
    // Ateliers sans inventaire propre : leurs cases sont celles de l'écran du joueur
    let station = matches!(
        container,
        C::EnchantingTable
            | C::Stonecutter
            | C::SmithingTable
            | C::Anvil
            | C::Grindstone
            | C::Loom
            | C::Beacon
            | C::CartographyTable
    );
    screen.map(|s| (s, furnace, station))
}

impl Server {
    pub(super) fn add_item(&mut self, addr: &SocketAddr, id: i16, count: u16) -> bool {
        let left = match self.clients.get_mut(addr) {
            Some(c) => {
                c.inv_touched = true;
                c.inv.add(id, count as u32)
            }
            None => return false,
        };
        self.send_inventory(addr);
        left == 0
    }

    /// Envoie au joueur le contenu de son sac et de sa barre d'objets, de son armure et de sa
    /// seconde main.
    pub(super) fn send_inventory(&mut self, addr: &SocketAddr) {
        self.send_inventory_with(addr, false);
    }

    /// Idem ; `worn` : l'armure et la seconde main sont envoyées même vides (après les avoir vidées).
    pub(super) fn send_inventory_with(&mut self, addr: &SocketAddr, worn: bool) {
        // (un sac sans numéro n'est utilisable par le jeu qu'une fois numéroté)
        self.number_bundles(addr);
        let (windows, protocol) = match self.clients.get(addr) {
            // Objets : écriture relevée en 1.26.60 et plus seulement (avant, un objet vide et
            // l'identifiant du conteneur s'écrivent autrement : le jeu 1.26.40 quittait la partie)
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL => {
                let of = |slots: &[inventory::ItemStack]| -> Vec<inventory::ItemStack> {
                    slots.to_vec()
                };
                let mut windows = vec![(0u32, of(&c.inv.main.slots))];
                // Armure et seconde main : envoyées seulement si elles portent quelque chose
                if worn || c.inv.armor.slots.iter().any(|s| !s.is_empty()) {
                    windows.push((120, of(&c.inv.armor.slots)));
                }
                if worn || c.inv.offhand.slots.iter().any(|s| !s.is_empty()) {
                    windows.push((119, of(&c.inv.offhand.slots)));
                }
                (windows, c.protocol)
            }
            _ => return,
        };
        for (window, slots) in windows {
            let slots: Vec<bedrock::Slot> = slots
                .iter()
                .map(|s| {
                    (
                        s.id,
                        s.count,
                        s.net_id,
                        self.net_block(s.id),
                        s.meta,
                        s.damage,
                        s.ench.0,
                        s.label,
                    )
                })
                .collect();
            let pk = bedrock::container_items(
                window,
                &slots,
                self.item_net_ids,
                crate::versions::features(protocol),
            );
            self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
        }
        // (… et ce que portent ses sacs)
        self.send_bundles(addr);
    }

    /// Le joueur ouvre son inventaire : le serveur confirme l'ouverture de l'écran.
    pub(super) fn on_open_inventory(&mut self, addr: &SocketAddr) {
        // Écran de monture resté ouvert chez nous alors que le jeu ne l'a pas montré : oublié
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window != 0 && c.inv.block_mob.is_some())
            .unwrap_or(false)
        {
            self.force_close(addr);
        }
        // Écran d'échange resté ouvert chez nous alors que le jeu demande l'inventaire : il est
        // fermé de son côté. On l'oublie, et ce qui restait devant le villageois revient au sac.
        let mut resend = false;
        if let Some(c) = self
            .clients
            .get_mut(addr)
            .filter(|c| c.inv.trade_mob.is_some())
        {
            c.inv.open_window = 0;
            c.inv.trade_mob = None;
            for i in [4usize, 5] {
                let left = c.inv.craft.slots[i];
                if !left.is_empty() {
                    c.inv.craft.slots[i] = inventory::ItemStack::EMPTY;
                    c.inv.add(left.id, left.count as u32);
                    resend = true;
                }
            }
        }
        if resend {
            self.send_inventory(addr);
        }
        // Tout autre écran resté ouvert chez nous (coffre refusé par le jeu…) : oublié aussi
        self.forget_stale_screen(addr);
        // En selle sur une monture apprivoisée : c'est son inventaire qui s'ouvre
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.riding) {
            if self.open_mob_inventory(addr, mob) {
                return;
            }
        }
        let id = match self.clients.get_mut(addr) {
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL && c.inv.open_window == 0 => {
                c.inv.open_window = 1;
                c.id
            }
            _ => return,
        };
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_inventory(1, id),
        );
    }

    /// Le joueur ferme un écran de conteneur : le serveur confirme. Un objet resté au bout
    /// du curseur retourne dans l'inventaire.
    pub(super) fn on_close_container(&mut self, addr: &SocketAddr, body: &[u8]) {
        let (window, kind) = match bedrock::read_container_close(body) {
            Some(v) => v,
            None => return,
        };
        // Fermeture d'une autre fenêtre que celle ouverte (le jeu ferme la fenêtre -1 en
        // préparant l'écran de monture) : l'écran ouvert reste ouvert. La répondre comme une
        // fermeture ordinaire vidait l'écran côté serveur (objets du coffre de l'âne refusés)
        // et le jeu signalait une réponse du mauvais type.
        // (l'écran d'échange, lui, se ferme quel que soit le numéro que le jeu annonce : sans
        // réponse à sa fermeture, le jeu n'ouvre plus aucun écran, pas même l'inventaire)
        let open = self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window)
            .unwrap_or(0);
        let trading = self
            .clients
            .get(addr)
            .map(|c| c.inv.trade_mob.is_some())
            .unwrap_or(false);
        if self.cfg.debug {
            debug!(
                "{} : fermeture de la fenêtre {} (type {}), fenêtre ouverte {}, échange {}",
                addr, window, kind, open, trading
            );
        }
        if open != 0 && window != open && !trading {
            self.send(
                addr,
                bedrock::ID_CONTAINER_CLOSE,
                &bedrock::container_close(window, kind, true),
            );
            // Fenêtre -1 juste après l'ouverture d'un bloc (coffre, four, établi…) : le jeu
            // refuse cet écran. Sans l'oublier ici, le joueur resterait « dans » ce coffre et
            // plus aucun écran ne s'ouvrirait jusqu'à sa reconnexion. (Pour une monture, cette
            // même fermeture prépare son écran : celui-là reste ouvert.)
            let refused = window == 0xff
                && self
                    .clients
                    .get(addr)
                    .map(|c| {
                        c.inv.block_mob.is_none()
                            && self.tick.saturating_sub(c.screen_tick) <= SCREEN_REFUSAL
                    })
                    .unwrap_or(false);
            if refused {
                if self.cfg.debug {
                    debug!("{} : écran {} refusé par le jeu, oublié", addr, open);
                }
                self.reset_screen(addr);
            }
            return;
        }
        self.reset_screen(addr);
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, kind, false),
        );
    }

    /// Un écran resté ouvert chez nous alors que le jeu ne le montre pas (il l'a refusé, ou sa
    /// fermeture s'est perdue) : oublié, pour que le suivant puisse s'ouvrir. `true` s'il y en
    /// avait un. À n'appeler que sur un geste que le jeu ne permet pas avec un écran ouvert
    /// (clic sur un bloc ou une créature, demande d'inventaire) ; un écran ouvert à l'instant
    /// est laissé, le jeu répétant son clic tant que le bouton est tenu.
    pub(super) fn forget_stale_screen(&mut self, addr: &SocketAddr) -> bool {
        let window = match self.clients.get(addr) {
            Some(c)
                if c.inv.open_window != 0
                    && self.tick.saturating_sub(c.screen_tick) > SCREEN_SETTLE =>
            {
                c.inv.open_window
            }
            _ => return false,
        };
        if self.cfg.debug {
            debug!(
                "{} : écran {} resté ouvert sans que le jeu le montre, oublié",
                addr, window
            );
        }
        self.reset_screen(addr);
        // (au cas où le jeu l'aurait tout de même : il le ferme)
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, 0, true),
        );
        true
    }

    /// Remet à zéro l'écran ouvert d'un joueur : plus de bloc ni de créature regardés, et ce
    /// que tenait la souris ou la grille de fabrication retourne dans son sac.
    pub(super) fn reset_screen(&mut self, addr: &SocketAddr) {
        // Fin d'un échange : le villageois n'échange plus avec personne
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.inv.trade_mob) {
            self.send(
                addr,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_data(mob, &[(68, bedrock::Meta::Long(0))]),
            );
        }
        self.menu_closed(addr);
        if let Some((pos, kind)) = self
            .clients
            .get_mut(addr)
            .and_then(|c| c.plugin_open.take())
        {
            if self.plugins.listens("InventoryCloseEvent") {
                let state = self.world.get(pos.0, pos.1, pos.2);
                let fields = vec![
                    ("player", self.name_json(addr)),
                    ("block", self.block_json(state, pos)),
                    ("inventoryType", Json::Str(kind)),
                    ("world", Json::Str(self.realm.clone())),
                ];
                self.fire("InventoryCloseEvent", fields);
            }
        }
        let mut resend = false;
        let mut cursor = false;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = 0;
            c.inv.block_pos = None;
            c.inv.ender_open = false;
            c.inv.block_mob = None;
            c.inv.block_cart = None;
            c.inv.trade_mob = None;
            c.inv.block.slots.clear();
            c.inv.block_is_furnace = false;
            c.inv.block_is_brewing = false;
            c.inv.block_is_crafter = false;
            c.station = None;
            c.enchant_options.clear();
            c.enchant_for = inventory::ItemStack::EMPTY;
            // (objets rendus tels quels : variante, usure et enchantements gardés)
            let held = c.inv.cursor.slots[0];
            if !held.is_empty() {
                c.inv.cursor.slots[0] = inventory::ItemStack::EMPTY;
                c.inv.add_kind(held, held.count as u32);
                resend = true;
                cursor = true;
            }
            // Ce qui reste dans la grille de fabrication ou dans un atelier retourne dans le sac
            for i in 0..c.inv.craft.slots.len() {
                let left = c.inv.craft.slots[i];
                if !left.is_empty() {
                    c.inv.craft.slots[i] = inventory::ItemStack::EMPTY;
                    c.inv.add_kind(left, left.count as u32);
                    resend = true;
                }
            }
        }
        if resend {
            self.send_inventory(addr);
        }
        // Ce que tenait la souris est retourné dans le sac : le jeu doit le savoir, sinon il
        // garde l'objet « collé » à la souris et toutes ses demandes suivantes sont refusées
        if cursor && !self.refused_extras.contains(&bedrock::ID_INVENTORY_SLOT) {
            self.send(addr, bedrock::ID_INVENTORY_SLOT, &bedrock::cursor_cleared());
        }
    }

    /// Demandes de déplacement d'objets : chacune est vérifiée et appliquée en entier, ou refusée.
    pub(super) fn on_stack_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let requests = match bedrock::read_stack_requests(body) {
            Some(r) => r,
            None => {
                if self.cfg.debug {
                    let hex: String = body
                        .iter()
                        .take(200)
                        .map(|b| format!("{:02x}", b))
                        .collect();
                    debug!(
                        "{} : demande d'inventaire illisible ({} octets) {}",
                        addr,
                        body.len(),
                        hex
                    );
                }
                // Le jeu a déjà appliqué sa demande de son côté : on lui renvoie l'état réel
                self.send_inventory(addr);
                if self.load_block_view(addr) {
                    let view = self
                        .clients
                        .get(addr)
                        .filter(|c| {
                            c.inv.block_pos.is_some()
                                || c.inv.block_mob.is_some()
                                || c.inv.block_cart.is_some()
                                || c.inv.menu.is_some()
                        })
                        .map(|c| c.inv.block.slots.clone());
                    if let Some(slots) = view {
                        self.send_block_content(addr, &slots);
                    }
                }
                return;
            }
        };
        if self.cfg.debug {
            let hex: String = body
                .iter()
                .take(200)
                .map(|b| format!("{:02x}", b))
                .collect();
            debug!("{} : demande d'inventaire {:?} — {}", addr, requests, hex);
        }
        for request in requests {
            // Mort (écran de réapparition) : rien ne bouge. Un jeu en retard envoie encore les
            // gestes d'avant sa mort ; ils arrivent après que son sac est tombé au sol.
            if self.clients.get(addr).is_some_and(|c| c.dead.is_some()) {
                self.send(
                    addr,
                    bedrock::ID_ITEM_STACK_RESPONSE,
                    &bedrock::item_stack_response(request.id, None),
                );
                self.send_inventory_with(addr, true);
                continue;
            }
            // Inventaire d'un plugin : les clics lui sont rapportés, et rien n'en sort s'il est verrouillé
            if self.menu_request(addr, &request) {
                continue;
            }
            // Armure enfilée d'un clic droit : le serveur vient de faire l'échange. Si le jeu
            // envoie en plus sa propre demande pour le même geste, l'appliquer déferait tout.
            const ARMOR_CONTAINER: u8 = 6;
            let debug = self.cfg.debug;
            let on_armor = request.actions.iter().any(|a| match a {
                bedrock::StackAction::Take { from, to, .. }
                | bedrock::StackAction::Place { from, to, .. } => {
                    from.container == ARMOR_CONTAINER || to.container == ARMOR_CONTAINER
                }
                bedrock::StackAction::Swap { a, b } => {
                    a.container == ARMOR_CONTAINER || b.container == ARMOR_CONTAINER
                }
                _ => false,
            });
            // Malédiction du lien : hors créatif, une pièce maudite ne quitte pas son emplacement
            let bound = on_armor
                && self.clients.get(addr).is_some_and(|c| {
                    c.mode != GameMode::Creative
                        && request.actions.iter().any(|a| {
                            let from_armor = |r: &bedrock::SlotRef| {
                                r.container == ARMOR_CONTAINER
                                    && c.inv.armor.slots.get(r.slot as usize).is_some_and(|s| {
                                        !s.is_empty()
                                            && crate::item::banner::enchants_of(s)
                                                .level(crate::item::enchant::BINDING)
                                                > 0
                                    })
                            };
                            match a {
                                bedrock::StackAction::Take { from, .. }
                                | bedrock::StackAction::Place { from, .. }
                                | bedrock::StackAction::Drop { from, .. }
                                | bedrock::StackAction::Destroy { from, .. } => from_armor(from),
                                bedrock::StackAction::Swap { a, b } => {
                                    from_armor(a) || from_armor(b)
                                }
                                _ => false,
                            }
                        })
                });
            if bound {
                self.send(
                    addr,
                    bedrock::ID_ITEM_STACK_RESPONSE,
                    &bedrock::item_stack_response(request.id, None),
                );
                self.send_inventory_with(addr, true);
                continue;
            }
            if on_armor {
                let tick = self.tick;
                let just_equipped = self
                    .clients
                    .get(addr)
                    .map(|c| tick.saturating_sub(c.armor_at) < 6)
                    .unwrap_or(false);
                if debug {
                    debug!(
                        "demande d'inventaire sur l'armure{} : {:?}",
                        if just_equipped {
                            " (ignorée : pièce enfilée à l'instant d'un clic droit)"
                        } else {
                            ""
                        },
                        request.actions
                    );
                }
                if just_equipped {
                    self.send(
                        addr,
                        bedrock::ID_ITEM_STACK_RESPONSE,
                        &bedrock::item_stack_response(request.id, None),
                    );
                    self.send_inventory_with(addr, true);
                    continue;
                }
                if let Some(c) = self.clients.get_mut(addr) {
                    c.armor_asked_at = tick;
                    c.armor_before = [0, 1, 2, 3].map(|i| c.inv.armor.slots[i].id);
                }
            }
            // Menu créatif : l'objet demandé doit exister, et le serveur être en mode créatif
            let creative = self
                .clients
                .get(addr)
                .map(|c| c.mode == GameMode::Creative)
                .unwrap_or(false);
            let from_menu = request
                .actions
                .iter()
                .any(|a| matches!(a, bedrock::StackAction::CraftCreative { .. }));
            let created = match &request.created {
                Some(name) if creative || !from_menu => self.item_id(name),
                _ => None,
            };
            // Le bloc ouvert (four qui cuit…) peut avoir changé depuis la dernière demande
            if !self.load_block_view(addr) {
                return;
            }
            // Fabrication : le résultat annoncé doit venir d'une vraie recette qui correspond à la
            // grille ; le serveur en déduit ce que chaque case doit perdre
            let crafting = request.actions.iter().any(|a| {
                matches!(
                    a,
                    bedrock::StackAction::CraftRecipe { .. } | bedrock::StackAction::Beacon { .. }
                )
            });
            // (devant un villageois, c'est un échange : l'offre qui porte ce numéro)
            let trade = if crafting {
                self.check_trade(addr, &request)
            } else {
                None
            };
            let created = trade.as_ref().map(|t| t.sell.0).or(created);
            // (devant un atelier : tailleur de pierre, table de forgeron ou d'enchantement)
            // Renommage (enclume, table de cartographie) : chaque nom tapé devient une étiquette
            // gardée jusqu'à l'arrêt du serveur ; un flot de renommages remplirait la table des
            // étiquettes et les nouveaux noms, livres et cartes ne marcheraient plus
            let renames_left = !crafting || request.texts.is_empty() || self.rename_allowed(addr);
            let station = if crafting && trade.is_none() && renames_left {
                self.check_station(addr, &request)
            } else {
                None
            };
            let craft = if crafting && trade.is_none() && station.is_none() {
                self.check_craft(addr, &request)
            } else {
                None
            };
            if crafting && craft.is_none() && trade.is_none() && station.is_none() && self.cfg.debug
            {
                debug!("{} : fabrication refusée ({:?} ×{} ne correspond à aucune recette pour cette grille)", addr, request.created, request.created_count);
            }
            // Contenu d'un sac : chargé le temps de la demande
            let bundle = match self.prepare_bundle(addr, &request) {
                Ok(b) => b,
                Err(()) => {
                    self.send(
                        addr,
                        bedrock::ID_ITEM_STACK_RESPONSE,
                        &bedrock::item_stack_response(request.id, None),
                    );
                    self.send_inventory(addr);
                    continue;
                }
            };
            let mut dropped: Vec<(inventory::ItemStack, (Target, usize))> = Vec::new();
            let outcome = match self.clients.get_mut(addr) {
                Some(c) if c.stage == Stage::InGame => Self::run_stack_request(
                    &mut c.inv,
                    &request,
                    created,
                    craft.as_ref(),
                    trade.as_ref(),
                    station.as_ref(),
                    &mut dropped,
                    &self.bundles,
                ),
                _ => return,
            };
            // Le bloc ouvert reçoit aussitôt ce qui a changé, avant tout écouteur : un plugin
            // qui, pendant PlayerDropItemEvent, emmène le joueur ailleurs (autre monde, autre
            // écran) laissait sinon le coffre intact alors que le sac avait déjà reçu ses objets.
            if outcome.is_some() {
                self.store_block_view(addr);
            }
            // (lâcher annulé : l'inventaire est renvoyé après la réponse, qui montre la case vidée)
            let mut put_back = false;
            if !dropped.is_empty() {
                // Lancé depuis les yeux du joueur, dans la direction de son regard
                let at = self.throw_from(addr);
                if let Some((at, vel)) = at {
                    for (stack, from) in dropped {
                        let count = stack.count;
                        // Écouteurs : un objet dont le lâcher est annulé revient à sa case
                        let out = self.fire(
                            "PlayerDropItemEvent",
                            vec![
                                ("player", self.name_json(addr)),
                                ("item", self.stack_json(&stack, count)),
                            ],
                        );
                        if cancelled(&out) {
                            if let Some(c) = self.clients.get_mut(addr) {
                                c.inv.put_back(from, stack);
                                c.inv_touched = true;
                            }
                            put_back = true;
                            continue;
                        }
                        // Jeu qui refuse les objets au sol : l'objet est perdu, comme avant
                        self.drop_stack(at, vel, stack, 40);
                    }
                }
            }
            if let (Some(_), Some(deal)) = (&outcome, &trade) {
                self.trade_done(deal);
                // Chaque échange conclu rapporte un peu d'expérience au joueur
                let xp = self.xp_between(3, 6);
                self.give_xp(addr, xp);
            }
            if let (Some(_), Some(made)) = (&outcome, &station) {
                self.station_done(addr, made);
                // (balise payée : ses effets sont choisis)
                if let Some((primary, secondary)) = request.actions.iter().find_map(|a| match a {
                    bedrock::StackAction::Beacon { primary, secondary } => {
                        Some((*primary, *secondary))
                    }
                    _ => None,
                }) {
                    self.beacon_paid(addr, primary, secondary);
                }
            }
            // Carte agrandie à l'établi : la nouvelle carte est enregistrée
            if let Some((old, fresh)) = self.zoom_offer.take() {
                if outcome.is_some() && craft.is_some() {
                    self.zoom_map(addr, old, fresh);
                }
            }
            if outcome.is_some() {
                // (un lâcher annulé a pu rendre un objet à une case du bloc)
                if put_back {
                    self.store_block_view(addr);
                }
                self.sync_block_viewers(addr);
                // L'objet en main a pu changer (pile déplacée dans la barre)
                self.show_held(addr);
                // Table d'enchantement : l'objet posé a pu changer
                self.refresh_enchant_options(addr);
            }
            let response = match &outcome {
                Some(changed) => bedrock::item_stack_response_in(request.id, Some(changed), bundle),
                None => bedrock::item_stack_response(request.id, None),
            };
            self.send(addr, bedrock::ID_ITEM_STACK_RESPONSE, &response);
            if put_back {
                self.send_inventory(addr);
                self.show_held(addr);
            }
            if bundle.is_some() {
                // (un sac neuf vient de recevoir son numéro : le jeu le reçoit avec lui)
                let fresh = bundle == Some(0);
                self.finish_bundle(addr, outcome.is_some());
                if fresh {
                    self.send_inventory(addr);
                    self.send_bundles(addr);
                }
            } else if outcome.is_some() && self.number_bundles(addr) {
                // (un sac neuf vient d'arriver, de l'inventaire créatif par exemple : le jeu
                // reçoit son numéro, sans quoi il ne laisse rien y mettre)
                self.send_inventory(addr);
            }
            if outcome.is_none() {
                // Refus : la souris est vidée des deux côtés (ce qu'elle tenait retourne dans le
                // sac). Sans cela le jeu pouvait garder à la souris un objet que le serveur
                // n'y voyait plus, et rester bloqué : chaque demande suivante était refusée.
                if let Some(c) = self.clients.get_mut(addr) {
                    let held = c.inv.cursor.slots[0];
                    if !held.is_empty() {
                        c.inv.cursor.slots[0] = inventory::ItemStack::EMPTY;
                        c.inv.add_kind(held, held.count as u32);
                        c.inv_touched = true;
                    }
                }
                if !self.refused_extras.contains(&bedrock::ID_INVENTORY_SLOT) {
                    self.send(addr, bedrock::ID_INVENTORY_SLOT, &bedrock::cursor_cleared());
                }
                // Refus : on renvoie l'état exact pour que le jeu et le serveur restent d'accord
                // (armure et seconde main comprises, même vides : sinon un objet que le jeu
                // croyait y avoir mis y reste affiché)
                self.send_inventory_with(addr, true);
                let view = self
                    .clients
                    .get(addr)
                    .filter(|c| {
                        c.inv.block_pos.is_some()
                            || c.inv.block_mob.is_some()
                            || c.inv.block_cart.is_some()
                            || c.inv.menu.is_some()
                    })
                    .map(|c| c.inv.block.slots.clone());
                if let Some(slots) = view {
                    self.send_block_content(addr, &slots);
                }
            }
        }
    }

    /// Un renommage de plus pour ce joueur : au plus `RENAMES_PER_WINDOW` par tranche de
    /// 5 secondes.
    pub(super) fn rename_allowed(&mut self, addr: &SocketAddr) -> bool {
        const WINDOW: u64 = 100;
        const RENAMES_PER_WINDOW: u32 = 20;
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return false;
        };
        if tick.saturating_sub(c.rename_window) >= WINDOW {
            c.rename_window = tick;
            c.rename_count = 0;
        }
        c.rename_count += 1;
        c.rename_count <= RENAMES_PER_WINDOW
    }

    /// Point de départ et élan d'un objet lancé par un joueur : juste devant ses yeux, un peu
    /// plus bas, dans la direction du regard. Si ce point est dans un bloc (joueur collé à un
    /// mur), l'objet part de sa tête.
    pub(super) fn throw_from(
        &self,
        addr: &SocketAddr,
    ) -> Option<((f32, f32, f32), (f32, f32, f32))> {
        let c = self.clients.get(addr)?;
        let (y, p) = (c.yaw.to_radians(), c.pitch.to_radians());
        let look = (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
        let ahead = (
            c.pos.0 + look.0 * 0.4,
            c.pos.1 - 0.3 + look.1 * 0.4,
            c.pos.2 + look.2 * 0.4,
        );
        let free = |q: (f32, f32, f32)| {
            matches!(
                self.cell(q.0.floor() as i32, q.1.floor() as i32, q.2.floor() as i32),
                item_physics::Cell::Empty
                    | item_physics::Cell::Water
                    | item_physics::Cell::Bubbles(_)
            )
        };
        let at = if free(ahead) {
            ahead
        } else {
            (c.pos.0, c.pos.1 - 0.3, c.pos.2)
        };
        if self.cfg.debug {
            debug!("[objets] lancer : yeux {:.2} {:.2} {:.2}, regard {:.0}° / {:.0}°, départ {:.2} {:.2} {:.2}", c.pos.0, c.pos.1, c.pos.2, c.yaw, c.pitch, at.0, at.1, at.2);
        }
        Some((at, item_physics::throw_velocity(c.yaw, c.pitch)))
    }

    /// Touche « lâcher » (Q) : l'objet doit être dans la case indiquée (ou en main), en
    /// quantité suffisante ; sinon le joueur retrouve l'inventaire exact du serveur.
    pub(super) fn on_key_drop(&mut self, addr: &SocketAddr, d: bedrock::WorldDrop) {
        // (un objet jeté : un bruit pour les wardens)
        self.vibrate(addr, 35);
        let debug = self.cfg.debug;
        let taken = match self.clients.get_mut(addr) {
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator() => {
                // Q jette l'objet en main : la case tenue d'abord, puis celle lue dans le paquet
                // (sa place exacte dans le paquet n'est pas certaine), puis toute case qui porte
                // cet objet en quantité suffisante
                let fits = |s: usize| {
                    c.inv
                        .get((Target::Player, s))
                        .map(|st| {
                            !st.is_empty()
                                && st.id == d.id
                                && d.count >= 1
                                && d.count <= st.count as u16
                        })
                        .unwrap_or(false)
                };
                let held = c.inv.selected as usize;
                let slot = [Some(held), d.slot]
                    .into_iter()
                    .flatten()
                    .find(|s| fits(*s))
                    .or_else(|| (0..36).find(|s| fits(*s)))
                    .unwrap_or(held);
                if debug {
                    debug!("[objets] Q : objet n°{} ×{}, case lue {:?}, case tenue {}, case retenue {}", d.id, d.count, d.slot, held, slot);
                }
                match c.inv.get((Target::Player, slot)) {
                    Some(stack)
                        if !stack.is_empty()
                            && stack.id == d.id
                            && d.count >= 1
                            && d.count as u8 <= stack.count
                            && d.count <= 255 =>
                    {
                        let ok = c
                            .inv
                            .apply(inventory::Action::Remove {
                                count: d.count as u8,
                                from: (Target::Player, slot),
                            })
                            .is_some();
                        if ok {
                            c.inv_touched = true;
                        }
                        // (la pile jetée garde sa variante et son usure)
                        ok.then_some((
                            inventory::ItemStack {
                                count: d.count as u8,
                                net_id: 0,
                                ..stack
                            },
                            slot,
                        ))
                    }
                    _ => None,
                }
            }
            _ => return,
        };
        let Some((thrown, thrown_from)) = taken else {
            self.send_inventory(addr);
            return;
        };
        // Le jeu a déjà retiré l'objet de son côté ; on renvoie l'état du serveur (même
        // contenu, identifiants de piles à jour)
        self.send_inventory(addr);
        self.show_held(addr);
        let out = self.fire(
            "PlayerDropItemEvent",
            vec![
                ("player", self.name_json(addr)),
                ("item", self.stack_json(&thrown, d.count as u8)),
            ],
        );
        if cancelled(&out) {
            // (l'objet revient dans la case d'où il a été jeté, pas dans la première libre)
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.put_back((Target::Player, thrown_from), thrown);
                c.inv_touched = true;
            }
            self.send_inventory(addr);
            return;
        }
        let at = self.throw_from(addr);
        if let Some((at, vel)) = at {
            self.drop_stack(at, vel, thrown, 40);
        }
    }

    /// Étoile ou fusée de feu d'artifice composée à l'établi (une à la fois).
    pub(super) fn firework_craft(
        &self,
        c: &Client,
        output: &str,
        request: &bedrock::StackRequest,
    ) -> Option<crate::data::Craft> {
        use crate::item::firework;
        let data = self.data.as_ref()?;
        if Self::craft_times(request) != 1 {
            return None;
        }
        let filled: Vec<(usize, inventory::ItemStack, String)> = (28..41)
            .filter_map(|i| {
                let s = c
                    .inv
                    .craft
                    .slots
                    .get(i)
                    .copied()
                    .filter(|s| !s.is_empty())?;
                let name = data
                    .item_by_id(s.id)?
                    .name
                    .trim_start_matches("minecraft:")
                    .to_string();
                Some((i, s, name))
            })
            .collect();
        let star_of = |s: &inventory::ItemStack| {
            crate::item::label::star(s.label).unwrap_or_else(|| firework::plain_star(s.meta))
        };
        let stars: Vec<&(usize, inventory::ItemStack, String)> =
            filled.iter().filter(|f| f.2 == "firework_star").collect();
        let (label, meta, count) = if output == "minecraft:firework_star" {
            if request.created_count != 1 {
                return None;
            }
            let others: Vec<&str> = filled
                .iter()
                .filter(|f| f.2 != "firework_star")
                .map(|f| f.2.as_str())
                .collect();
            let star = match stars.as_slice() {
                // une étoile et des teintures : les couleurs de fondu
                [one] => firework::fade_star(&star_of(&one.1), &others)?,
                [] => firework::compose_star(&others)?,
                _ => return None,
            };
            let meta = star.colors.first().copied().unwrap_or(0) as u16;
            let model = stars.first().map(|s| s.1.label).unwrap_or(0);
            (crate::item::label::with_star(model, &star), meta, 1)
        } else {
            if request.created_count != 3 {
                return None;
            }
            let paper = filled.iter().filter(|f| f.2 == "paper").count();
            let gunpowder = filled.iter().filter(|f| f.2 == "gunpowder").count();
            if paper + gunpowder + stars.len() != filled.len() {
                return None;
            }
            let rocket = firework::compose_rocket(
                paper,
                gunpowder,
                stars.iter().map(|s| star_of(&s.1)).collect(),
            )?;
            // (la fusée simple reste sans étiquette : elle s'empile avec celles du menu créatif)
            let label = if rocket == firework::Rocket::default() {
                0
            } else {
                crate::item::label::with_rocket(0, &rocket)
            };
            (label, 0, 3)
        };
        let result = inventory::ItemStack {
            id: data.item(output)?.id,
            count,
            net_id: 0,
            meta,
            damage: 0,
            ench: Default::default(),
            label,
        };
        Some(crate::data::Craft {
            times: 1,
            consumed: filled.iter().map(|f| (f.0, 1)).collect(),
            result: Some(result),
        })
    }

    /// Applique une demande sur une copie de l'inventaire ; rien n'est gardé si une action échoue.
    /// Recette correspondant à la grille de fabrication du joueur et au résultat annoncé.
    pub(super) fn check_craft(
        &self,
        addr: &SocketAddr,
        request: &bedrock::StackRequest,
    ) -> Option<crate::data::Craft> {
        let data = self.data.as_ref()?;
        let output = request.created.as_deref()?;
        let c = self.clients.get(addr)?;
        let mut grid: [Option<(String, u8)>; 13] = Default::default();
        for (i, cell) in grid.iter_mut().enumerate() {
            let stack = c
                .inv
                .craft
                .slots
                .get(28 + i)
                .copied()
                .unwrap_or(inventory::ItemStack::EMPTY);
            if !stack.is_empty() {
                *cell = Some((data.item_by_id(stack.id)?.name.clone(), stack.count));
            }
        }
        // Bouclier + bannière : le bouclier prend la couleur et les motifs de la bannière. Ce
        // n'est pas une recette de la liste : le serveur compose lui-même le résultat.
        if output == "minecraft:shield" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            if let [a, b] = filled.as_slice() {
                let (shield, banner) = if crate::item::banner::is_shield(a.1.id) {
                    (a, b)
                } else {
                    (b, a)
                };
                if crate::item::banner::is_shield(shield.1.id)
                    && crate::item::banner::is_banner(banner.1.id)
                    && request.created_count == 1
                    && Self::craft_times(request) == 1
                {
                    // (déjà décoré : refusé, comme dans le jeu)
                    if crate::item::banner::shield_base(shield.1.meta).is_some() {
                        return None;
                    }
                    // Ses enchantements passent dans sa variante, ses motifs prennent son nombre
                    let meta =
                        crate::item::banner::shield_meta((banner.1.meta & 15) as u8, shield.1.ench);
                    let patterns = crate::item::Ench(crate::item::banner::pack(
                        &crate::item::banner::unpack(banner.1.ench.0),
                    ));
                    let result = inventory::ItemStack {
                        count: 1,
                        net_id: 0,
                        meta,
                        ench: patterns,
                        ..shield.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: vec![(shield.0, 1), (banner.0, 1)],
                        result: Some(result),
                    });
                }
            }
        }
        // Copie d'une bannière : une bannière à motifs et une vierge de la même couleur donnent
        // deux bannières à motifs. Les deux sont consommées (relevé du jeu 1.26.65 : il annonce
        // deux bannières créées et retire un objet de chacune des deux cases).
        if output == "minecraft:banner" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            if let [a, b] = filled.as_slice() {
                let banners = crate::item::banner::is_banner(a.1.id)
                    && crate::item::banner::is_banner(b.1.id)
                    && a.1.meta == b.1.meta;
                let (model, blank) = if a.1.ench.is_empty() { (b, a) } else { (a, b) };
                if banners
                    && !model.1.ench.is_empty()
                    && blank.1.ench.is_empty()
                    && request.created_count == 2
                    && Self::craft_times(request) == 1
                {
                    let result = inventory::ItemStack {
                        count: 2,
                        net_id: 0,
                        ..model.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: vec![(model.0, 1), (blank.0, 1)],
                        result: Some(result),
                    });
                }
            }
        }
        // Feux d'artifice : l'étoile et la fusée prennent ce que porte la grille (couleurs,
        // forme, étoiles, durée de vol). Le serveur compose lui-même le résultat.
        if output == "minecraft:firework_star" || output == "minecraft:firework_rocket" {
            if let Some(craft) = self.firework_craft(c, output, request) {
                return Some(craft);
            }
        }
        // Flèches à potion : huit flèches autour d'une potion persistante donnent huit
        // flèches de la variante de la potion plus un (recette spéciale du jeu, hors liste)
        if output == "minecraft:arrow" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let arrow = data.item("minecraft:arrow").map(|i| i.id);
            let lingering = data.item("minecraft:lingering_potion").map(|i| i.id);
            let potions: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == lingering)
                .collect();
            let arrows = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == arrow && s.meta == 0)
                .count();
            if filled.len() == 9
                && potions.len() == 1
                && arrows == 8
                && request.created_count == 8
                && Self::craft_times(request) == 1
            {
                let meta = potions[0].1.meta + 1;
                let result = inventory::ItemStack {
                    id: arrow?,
                    count: 8,
                    net_id: 0,
                    meta,
                    damage: 0,
                    ench: Default::default(),
                    label: 0,
                };
                return Some(crate::data::Craft {
                    times: 1,
                    consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                    result: Some(result),
                });
            }
        }
        // Armure de cuir teinte : une pièce et des teintures (recette spéciale du jeu, hors
        // liste). Couleur mélangée comme le fait le jeu.
        if crate::item::dye::leather(output.trim_start_matches("minecraft:")) {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let name = |s: &inventory::ItemStack| {
                data.item_by_id(s.id)
                    .map(|i| i.name.trim_start_matches("minecraft:").to_string())
                    .unwrap_or_default()
            };
            let pieces: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| crate::item::dye::leather(&name(s)))
                .collect();
            let dyes: Vec<u32> = filled
                .iter()
                .filter_map(|(_, s)| crate::item::dye::rgb(&name(s)))
                .collect();
            if pieces.len() == 1
                && !dyes.is_empty()
                && dyes.len() + 1 == filled.len()
                && request.created_count == 1
                && Self::craft_times(request) == 1
                && name(&pieces[0].1) == output.trim_start_matches("minecraft:")
            {
                let piece = pieces[0].1;
                let rgb = crate::item::dye::mix(crate::item::label::color(piece.label), &dyes);
                let result = inventory::ItemStack {
                    count: 1,
                    net_id: 0,
                    label: crate::item::label::with_color(piece.label, rgb),
                    ..piece
                };
                return Some(crate::data::Craft {
                    times: 1,
                    consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                    result: Some(result),
                });
            }
        }
        // Copie d'un livre écrit : le livre et des livres et plumes donnent autant de copies.
        // L'original reste dans la grille ; la copie d'une copie ne se copie plus (recette
        // spéciale du jeu, hors liste)
        if output == "minecraft:written_book" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let writable = data.item("minecraft:writable_book").map(|i| i.id);
            let written = data.item("minecraft:written_book").map(|i| i.id);
            let originals: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == written)
                .collect();
            let blanks: Vec<usize> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == writable)
                .map(|(i, _)| *i)
                .collect();
            if let [original] = originals.as_slice() {
                let book = crate::item::label::book(original.1.label)
                    .filter(|b| b.signed && b.generation < 2);
                if let Some(mut book) = book {
                    let copies = blanks.len() as u16;
                    if copies > 0
                        && blanks.len() + 1 == filled.len()
                        && request.created_count == copies
                        && Self::craft_times(request) == 1
                    {
                        book.generation += 1;
                        let label = crate::item::label::with_book(original.1.label, &book);
                        let result = inventory::ItemStack {
                            count: copies as u8,
                            net_id: 0,
                            label,
                            ..original.1
                        };
                        return Some(crate::data::Craft {
                            times: 1,
                            consumed: blanks.iter().map(|i| (*i, 1)).collect(),
                            result: Some(result),
                        });
                    }
                }
            }
        }
        // Copie d'une carte : une carte remplie et des cartes vierges donnent autant de cartes
        // de plus, qui montrent la même chose (recette spéciale du jeu, hors liste)
        if output == "minecraft:filled_map" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let map = data.item("minecraft:filled_map").map(|i| i.id);
            let empty = data.item("minecraft:empty_map").map(|i| i.id);
            let models: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == map && crate::item::label::map(s.label).is_some())
                .collect();
            let blanks = filled.iter().filter(|(_, s)| Some(s.id) == empty).count();
            if let [model] = models.as_slice() {
                let total = blanks as u16 + 1;
                if blanks > 0
                    && blanks + 1 == filled.len()
                    && request.created_count == total
                    && Self::craft_times(request) == 1
                {
                    let result = inventory::ItemStack {
                        count: total as u8,
                        net_id: 0,
                        ..model.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                        result: Some(result),
                    });
                }
            }
        }
        // Agrandir une carte : une carte remplie au centre, huit papiers autour (échelle
        // suivante, jusqu'à 1:16 ; pas une carte verrouillée)
        if output == "minecraft:filled_map" {
            let map = data.item("minecraft:filled_map").map(|i| i.id);
            let paper = data.item("minecraft:paper").map(|i| i.id);
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let models: Vec<&(usize, inventory::ItemStack)> =
                filled.iter().filter(|(_, s)| Some(s.id) == map).collect();
            let papers = filled.iter().filter(|(_, s)| Some(s.id) == paper).count();
            if let [model] = models.as_slice() {
                let old = crate::item::label::map(model.1.label);
                let info = old.and_then(|o| self.maps.get(&o).copied());
                if let (Some(old), Some(info)) = (old, info) {
                    if papers == 8
                        && filled.len() == 9
                        && info.scale < 4
                        && !self.map_locked.contains_key(&old)
                        && request.created_count == 1
                        && Self::craft_times(request) == 1
                    {
                        let fresh = self.maps.keys().max().copied().unwrap_or(0) + 1;
                        self.zoom_offer.set(Some((old, fresh)));
                        let result = inventory::ItemStack {
                            count: 1,
                            net_id: 0,
                            label: crate::item::label::with_map(model.1.label, fresh),
                            ..model.1
                        };
                        return Some(crate::data::Craft {
                            times: 1,
                            consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                            result: Some(result),
                        });
                    }
                }
            }
        }
        // Le jeu annonce la quantité d'une fabrication, et le nombre de fabrications à part.
        // Règle doLimitedCrafting : en survie, seulement les recettes que le joueur a débloquées
        let count = request
            .created_count
            .saturating_mul(Self::craft_times(request));
        if self.limited_crafting(c) {
            let known = c.data.as_ref().map(|d| &d.recipes);
            let locked = |id: &str| data.recipes.unlocks.iter().any(|(r, _)| r == id);
            return data.recipes.check_allowed(&grid, output, count, &|id| {
                !locked(id)
                    || known
                        .map(|k| k.binary_search_by(|r| r.as_str().cmp(id)).is_ok())
                        .unwrap_or(false)
            });
        }
        data.recipes.check(&grid, output, count)
    }

    /// Nombre de fabrications d'affilée demandées (fabriquer tout d'un coup), 1 au moins.
    pub(super) fn craft_times(request: &bedrock::StackRequest) -> u16 {
        request
            .actions
            .iter()
            .find_map(|a| match a {
                bedrock::StackAction::CraftRecipe { times, .. } => Some((*times).max(1) as u16),
                _ => None,
            })
            .unwrap_or(1)
    }

    /// Applique une demande d'inventaire sur une copie ; le joueur n'est modifié que si
    /// tout est valide.
    pub(super) fn run_stack_request(
        inv: &mut PlayerWindows,
        request: &bedrock::StackRequest,
        created: Option<i16>,
        craft: Option<&crate::data::Craft>,
        trade: Option<&mobs::TradeDeal>,
        station: Option<&stations::StationCraft>,
        dropped: &mut Vec<(inventory::ItemStack, (Target, usize))>,
        bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    ) -> Option<Vec<(u8, u8, u8, i32, u16, u32)>> {
        // Une seule fabrication (recette, échange, atelier, balise) par demande : le jeu n'en
        // envoie jamais plus (« tout fabriquer » passe par `times`), et la grille n'est
        // vérifiée qu'une fois à la fin ; deux actions recréeraient le résultat pour un seul prix
        let crafts = request
            .actions
            .iter()
            .filter(|a| {
                matches!(
                    a,
                    bedrock::StackAction::CraftRecipe { .. } | bedrock::StackAction::Beacon { .. }
                )
            })
            .count();
        if crafts > 1 {
            return None;
        }
        let mut work = inv.clone();
        let mut thrown: Vec<(inventory::ItemStack, (Target, usize))> = Vec::new();
        let mut touched: Vec<(Target, usize)> = Vec::new();
        // Coffre d'une monture : le jeu compte ses cases à partir de 1 (la case 0 est la selle
        // ou le tapis, tenue à part) ; dans l'inventaire de la monture, le coffre commence
        // après les deux cases d'équipement
        let mount = work.block_mob.is_some();
        let carpet = mount && work.block_mob_carpet;
        let at = |r: &bedrock::SlotRef| match (mount, r.container) {
            (true, 7) if r.slot >= 1 => inventory::resolve(7, r.slot + 1),
            // Lama : son tapis, que le jeu désigne par la case d'équipement 0 (ou la case 0
            // de la liste du coffre)
            (true, 7) | (true, 27) if carpet => Some((Target::Block, 1)),
            (true, 7) => Some((Target::Block, 0)),
            _ => inventory::resolve(r.container, r.slot),
        };
        // Cases dont la perte est vérifiée à la fin (grille, atelier, prix du villageois) : ce
        // qu'elles perdent doit être consommé, jamais déplacé. La vérification ne compare que
        // l'avant et l'après de chaque case : un objet « pris » de la grille vers le sac au lieu
        // d'être consommé passait pour payé, et le joueur gardait l'ingrédient et le résultat
        // (fabrication, tailleur de pierre, échange : objets dupliqués à chaque demande).
        let paid: &[usize] = if craft.is_some() {
            &CRAFT_GRID
        } else if station.is_some() {
            &stations::STATION_SLOTS
        } else if trade.is_some() {
            &[4, 5]
        } else {
            &[]
        };
        let leaves_paid = |s: (Target, usize)| s.0 == Target::Craft && paid.contains(&s.1);
        for action in &request.actions {
            let step = match action {
                bedrock::StackAction::Take { from, .. }
                | bedrock::StackAction::Place { from, .. }
                | bedrock::StackAction::Drop { from, .. }
                    if leaves_paid(at(from)?) =>
                {
                    return None;
                }
                bedrock::StackAction::Swap { a, b }
                    if leaves_paid(at(a)?) || leaves_paid(at(b)?) =>
                {
                    return None;
                }
                bedrock::StackAction::Take { count, from, to }
                | bedrock::StackAction::Place { count, from, to } => inventory::Action::Move {
                    count: *count,
                    from: at(from)?,
                    to: at(to)?,
                },
                bedrock::StackAction::Swap { a, b } => inventory::Action::Swap {
                    a: at(a)?,
                    b: at(b)?,
                },
                // Objets jetés : ils tomberont au sol devant le joueur
                bedrock::StackAction::Drop { count, from } => {
                    let slot = at(from)?;
                    let stack = work.get(slot)?;
                    if !stack.is_empty() {
                        thrown.push((
                            inventory::ItemStack {
                                count: (*count).min(stack.count),
                                ..stack
                            },
                            slot,
                        ));
                    }
                    inventory::Action::Remove {
                        count: *count,
                        from: slot,
                    }
                }
                bedrock::StackAction::Destroy { count, from } => inventory::Action::Remove {
                    count: *count,
                    from: at(from)?,
                },
                bedrock::StackAction::CraftCreative { .. } => {
                    // (avec sa variante : la couleur d'un lit pris au menu créatif)
                    work.create_kind(created?, request.created_meta, inventory::MAX_STACK);
                    // (… et ses enchantements : un livre enchanté du menu créatif)
                    if request.created_ench != 0 {
                        work.enchant_created(crate::item::Ench(request.created_ench));
                    }
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } if trade.is_some() => {
                    // Échange : ce que donne le villageois, pour tous les échanges d'affilée
                    work.create(created?, trade?.sell.1);
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } if station.is_some() => {
                    // Atelier : l'objet que le serveur a calculé, pas celui que le jeu annonce
                    work.create_stack(station?.result);
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } => {
                    // Vérifiée avant (`check_craft`) : sans recette correspondante, refus
                    // (un bouclier décoré : l'objet que le serveur a composé)
                    if let Some(stack) = craft?.result {
                        work.create_stack(stack);
                        continue;
                    }
                    let total = (request.created_count as u32 * Self::craft_times(request) as u32)
                        .clamp(1, 255) as u8;
                    work.create(created?, total);
                    continue;
                }
                bedrock::StackAction::Results | bedrock::StackAction::Beacon { .. } => continue,
                bedrock::StackAction::Unsupported(_) => return None,
            };
            for slot in work.apply(step)? {
                if !touched.contains(&slot) {
                    touched.push(slot);
                }
            }
        }
        // Après une fabrication, chaque case de la grille doit avoir perdu exactement ce que la
        // recette consomme : ni plus (objets détruits pour rien), ni moins (fabrication gratuite)
        if let Some(craft) = craft {
            for slot in 28..=40usize {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let lose = craft
                    .consumed
                    .iter()
                    .find(|(s, _)| *s == slot)
                    .map(|(_, n)| *n)
                    .unwrap_or(0);
                let expected = before.count.saturating_sub(lose);
                if after.count != expected || (expected > 0 && after.id != before.id) {
                    return None;
                }
            }
        }
        // Après le travail d'un atelier, chacune de ses cases doit avoir perdu ce qu'il consomme
        // (ou porter le résultat, quand le jeu le repose à la place de l'objet consommé)
        if let Some(made) = station {
            for slot in stations::STATION_SLOTS {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (min, max) = made
                    .consumed
                    .iter()
                    .find(|c| c.0 == slot)
                    .map(|c| (c.1, c.2))
                    .unwrap_or((0, 0));
                let lost = before.count.checked_sub(after.count);
                let plain = matches!(lost, Some(l) if l >= min && l <= max)
                    && (after.count == 0 || after.id == before.id);
                let holds_result = max > 0
                    && before.count <= max
                    && after.count == made.result.count
                    && after.id == made.result.id
                    && after.ench == made.result.ench;
                if !plain && !holds_result {
                    return None;
                }
            }
        }
        // Après un échange, les deux cases du villageois doivent avoir perdu exactement le prix
        if let Some(deal) = trade {
            for (slot, price) in [(4usize, Some(deal.a)), (5, deal.b)] {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (id, lose) = price.unwrap_or((before.id, 0));
                if before.count < lose
                    || (lose > 0 && before.id != id)
                    || after.count != before.count - lose
                    || (after.count > 0 && after.id != before.id)
                {
                    return None;
                }
            }
        }
        // Un sac ne porte que 64 parts (un sac dedans pèse 4 parts plus son contenu)
        if work
            .bundle_id
            .is_some_and(|id| !bundles::bundle_fits(&work.bundle.slots, bags, id))
        {
            return None;
        }
        work.clear_created();
        let changed = touched
            .iter()
            .filter(|(target, _)| *target != Target::Created)
            .map(|(target, slot)| {
                let stack = work
                    .get((*target, *slot))
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (name, shown) = match (*target, work.block_is_furnace) {
                    // alambic : ingrédient, trois flacons, poudre de blaze
                    (Target::Block, false) if work.block_is_crafter => (62, *slot),
                    (Target::Block, false) if work.block_is_brewing => {
                        ([9u8, 10, 10, 10, 11][(*slot).min(4)], *slot)
                    }
                    // four : ingrédient, combustible, résultat
                    (Target::Block, true) => ([25u8, 24, 26][(*slot).min(2)], *slot),
                    // monture : selle et armure (ou tapis), puis le coffre, compté à partir de 1
                    (Target::Block, false)
                        if work.block_mob.is_some() && work.block_mob_carpet && *slot < 2 =>
                    {
                        (27, 0)
                    }
                    (Target::Block, false) if work.block_mob.is_some() && *slot < 2 => (27, *slot),
                    (Target::Block, false) if work.block_mob.is_some() => (7, *slot - 1),
                    // Seconde main : le jeu la désigne par la case 1 de son conteneur (relevé
                    // du jeu 1.26.65). Répondre « case 0 » lui faisait annuler le dépôt.
                    (Target::Offhand, _) => (inventory::protocol_name(*target, *slot), 1),
                    _ => (inventory::protocol_name(*target, *slot), *slot),
                };
                (
                    name,
                    shown as u8,
                    stack.count,
                    stack.net_id,
                    stack.damage,
                    stack.label,
                )
            })
            .collect();
        *inv = work;
        dropped.extend(thrown);
        Some(changed)
    }

    /// Remplit un coffre de structure avec son butin (le même pour une graine et une place
    /// données). Les objets inconnus de cette version du jeu sont ignorés.
    pub(super) fn fill_loot(
        &mut self,
        tile: &mut dyn tile::Tile,
        loot: crate::world::structures::Loot,
        pos: (i32, i32, i32),
    ) {
        let seed = self.world.generator().seed;
        let mut items: Vec<(usize, crate::item::ItemStack)> = self
            .loot_lines(loot, seed, pos)
            .into_iter()
            .filter_map(|(slot, name, count, meta)| {
                Some((
                    slot,
                    crate::item::ItemStack {
                        meta,
                        ..crate::item::ItemStack::new(self.item_id(&name)?, count, 0)
                    },
                ))
            })
            .collect();
        // Les plugins voient le butin avant qu'il soit rangé : ils peuvent le changer, ou
        // laisser le coffre vide (LootGenerateEvent annulé)
        if self.plugins.listens("LootGenerateEvent") {
            items = self.loot_event(loot, pos, items);
        }
        if let Some(inv) = tile.inventory_mut() {
            let size = inv.slots().len();
            for (slot, stack) in items {
                if slot >= size || stack.is_empty() {
                    continue;
                }
                self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
                    1_000_000_000
                } else {
                    self.tile_net_id + 1
                };
                inv.set_item(
                    slot,
                    crate::item::ItemStack {
                        net_id: self.tile_net_id,
                        ..stack
                    },
                );
            }
        }
        if self.cfg.debug {
            debug!(
                "Coffre de structure ({:?}) ouvert pour la première fois en {} {} {}",
                loot, pos.0, pos.1, pos.2
            );
        }
    }

    /// Ouvre chez le joueur l'écran d'un bloc : coffre, tonneau, four, établi…
    pub(super) fn open_container(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        container: crate::block::ContainerType,
        name: &str,
    ) {
        // (un coffre qu'on ouvre : un bruit pour les wardens)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        // Type d'écran du jeu ; None : écran pas encore géré par le serveur
        let (screen, furnace, station) = match screen_of(container) {
            Some(s) => s,
            None => {
                if self.cfg.debug {
                    debug!(
                        "{} : clic sur {} — cet écran n'est pas encore géré",
                        addr, name
                    );
                }
                return;
            }
        };
        // Un clic sur un bloc alors qu'un écran serait ouvert : le jeu ne le montre pas
        self.forget_stale_screen(addr);
        match self.clients.get(addr) {
            // Le jeu répète le clic tant que le bouton est tenu : un seul écran à la fois
            Some(c) if c.stage == Stage::InGame && c.inv.open_window == 0 => {}
            _ => return,
        }
        // Une ouverture déjà en attente de la réponse des plugins : le clic répété du jeu
        // (bouton tenu) ne refait pas d'événement
        if self.late_opens.values().any(|o| o.addr == *addr) {
            return;
        }
        // Les plugins peuvent refuser l'ouverture (coffre protégé…). Un plugin qui répond en
        // retard (fil occupé) ne fait pas ouvrir l'écran sans lui : la demande attend sa réponse
        // (`finish_late_events`), et l'écran ne s'ouvre que s'il ne l'a pas annulée.
        let state = self.world.get(pos.0, pos.1, pos.2);
        let fields = vec![
            ("player", self.name_json(addr)),
            ("block", self.block_json(state, pos)),
            ("inventoryType", Json::Str(format!("{:?}", container))),
            ("world", Json::Str(self.realm.clone())),
        ];
        match self.fire_or_later("InventoryOpenEvent", fields) {
            crate::plugin::host::Fired::Unheard => {}
            crate::plugin::host::Fired::Now(out) => {
                if cancelled(&out) {
                    return;
                }
            }
            crate::plugin::host::Fired::Later(id) => {
                let player = self
                    .clients
                    .get(addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default();
                self.late_opens.insert(
                    id,
                    LateOpen {
                        addr: *addr,
                        player,
                        realm: self.realm.clone(),
                        pos,
                        state,
                        container,
                        name: name.to_string(),
                        since: Instant::now(),
                    },
                );
                return;
            }
        }
        self.open_container_now(addr, pos, container, name, screen, furnace, station);
    }

    /// Ouverture différée, une fois la réponse des plugins arrivée sans annulation. Abandonnée
    /// si le joueur est parti, mort, a changé de monde, a ouvert autre chose ou s'est éloigné,
    /// ou si le bloc a changé entre-temps.
    pub(super) fn resume_open(&mut self, open: LateOpen) {
        let ok = match self.clients.get(&open.addr) {
            Some(c) => {
                let (dx, dy, dz) = (
                    c.pos.0 - open.pos.0 as f32 - 0.5,
                    c.pos.1 - open.pos.1 as f32 - 0.5,
                    c.pos.2 - open.pos.2 as f32 - 0.5,
                );
                c.stage == Stage::InGame
                    && c.dead.is_none()
                    && c.inv.open_window == 0
                    && c.name.as_deref().unwrap_or_default() == open.player
                    && dx * dx + dy * dy + dz * dz <= OPEN_REACH * OPEN_REACH
            }
            None => false,
        };
        if !ok || self.world.get(open.pos.0, open.pos.1, open.pos.2) != open.state {
            if self.cfg.debug {
                debug!(
                    "{} : ouverture de {} abandonnée (joueur éloigné ou bloc changé pendant l'attente des plugins)",
                    open.addr, open.name
                );
            }
            return;
        }
        let Some((screen, furnace, station)) = screen_of(open.container) else {
            return;
        };
        self.open_container_now(
            &open.addr,
            open.pos,
            open.container,
            &open.name,
            screen,
            furnace,
            station,
        );
    }

    /// Ouvre l'écran, les plugins ayant laissé faire.
    #[allow(clippy::too_many_arguments)]
    fn open_container_now(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        container: crate::block::ContainerType,
        name: &str,
        screen: u8,
        furnace: bool,
        station: bool,
    ) {
        use crate::block::ContainerType as C;
        if let Some(c) = self.clients.get_mut(addr) {
            c.plugin_open = Some((pos, format!("{:?}", container)));
        }
        // Coffre de l'Ender : l'inventaire du joueur lui-même, quel que soit le coffre ; chacun
        // ouvre le sien, à plusieurs en même temps
        if container == C::EnderChest {
            self.open_ender_chest(addr, pos);
            return;
        }
        // Un seul joueur à la fois dans un même bloc, pour que personne ne voie un contenu périmé
        let has_inventory = container != C::CraftingTable && !station;
        // (deux coffres voisins arrivés sans être posés à la main s'unissent à la première ouverture)
        if has_inventory {
            self.pair_chest_at(pos);
        }
        // (un coffre double s'ouvre toujours par sa première moitié, quelle que soit celle cliquée)
        let halves = if has_inventory {
            self.halves(pos)
        } else {
            vec![pos]
        };
        let pos = halves[0];
        // Plusieurs joueurs peuvent regarder le même bloc, comme dans le jeu : chacun voit
        // aussitôt ce que l'autre y change (voir `sync_block_viewers`)
        let shared = has_inventory && self.clients.values().any(|c| c.inv.block_pos == Some(pos));
        let mut slots: Vec<inventory::ItemStack> = Vec::new();
        if has_inventory {
            // Numéros de pile propres au serveur : aucun risque de doublon avec ceux du joueur
            let next = &mut self.tile_net_id;
            for half in &halves {
                match self
                    .world
                    .tiles
                    .get_mut(*half)
                    .and_then(|t| t.inventory_mut())
                {
                    Some(inv) => {
                        for i in 0..inv.slots().len() {
                            let mut s = inv.slots()[i];
                            // (déjà regardé par un autre : les piles gardent le numéro qu'il connaît)
                            if !s.is_empty() && (!shared || s.net_id == 0) {
                                *next = if *next >= i32::MAX - 1 {
                                    1_000_000_000
                                } else {
                                    *next + 1
                                };
                                s.net_id = *next;
                                inv.set_item(i, s);
                            }
                            slots.push(s);
                        }
                    }
                    None => return,
                }
            }
        }
        const WINDOW: u8 = 2;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = WINDOW;
            c.inv.block_is_furnace = furnace;
            c.inv.block_is_brewing = container == C::BrewingStand;
            c.inv.block_is_crafter = container == C::Crafter;
            c.station = station.then_some((container, pos));
            c.enchant_options.clear();
            c.enchant_for = inventory::ItemStack::EMPTY;
            if has_inventory {
                c.inv.block.slots = slots.clone();
                c.inv.block_pos = Some(pos);
            }
        }
        if self.cfg.debug {
            debug!(
                "{} : ouverture de {} en {} {} {} (écran {}, {} emplacements)",
                addr,
                name,
                pos.0,
                pos.1,
                pos.2,
                screen,
                slots.len()
            );
        }
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_block(WINDOW, screen, pos),
        );
        if has_inventory {
            self.send_block_content(addr, &slots);
            // Le couvercle s'ouvre, avec son bruit (une fois : il l'est déjà pour le second joueur)
            if !self.lids.contains(&pos) {
                self.lid(pos, true);
            }
        }
    }

    /// Envoie au joueur le contenu du bloc qu'il a ouvert.
    pub(super) fn send_block_content(&mut self, addr: &SocketAddr, slots: &[inventory::ItemStack]) {
        let (protocol, window) = match self.clients.get(addr) {
            Some(c) => (c.protocol, c.inv.open_window),
            None => return,
        };
        let list: Vec<bedrock::Slot> = slots
            .iter()
            .map(|s| {
                (
                    s.id,
                    s.count,
                    s.net_id,
                    self.net_block(s.id),
                    s.meta,
                    s.damage,
                    s.ench.0,
                    s.label,
                )
            })
            .collect();
        let features = crate::versions::features(protocol);
        let species = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_mob)
            .and_then(|id| self.mobs.get(&id))
            .map(|m| m.species);
        // Monture, comme le jeu officiel : chaque partie de l'écran a son conteneur nommé.
        // « Équipement de monture » : la selle (case 0), l'armure ou le tapis (case 1) ; l'âne
        // et la mule n'ont que la selle. « Conteneur d'entité » : le coffre, dont le jeu
        // compte les cases à partir de 1.
        if let Some(species) = species {
            let equip = match species {
                mobs::Species::Horse => 2,
                _ => 1,
            }
            .min(list.len());
            if list.len() > 2 {
                // Avec un coffre, une seule liste : la selle (ou le tapis du lama) en case 0,
                // puis le coffre. Envoyée à part, la case 0 vide de cette liste effaçait la
                // selle à l'écran.
                let first = if species == mobs::Species::Llama {
                    list[1]
                } else {
                    list[0]
                };
                let mut chest = vec![first];
                chest.extend_from_slice(&list[2..]);
                let pk = bedrock::container_items_named(
                    window as u32,
                    bedrock::CONTAINER_LEVEL_ENTITY,
                    &chest,
                    self.item_net_ids,
                    features,
                );
                self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
            } else {
                // (lama : le tapis seul, en case 0)
                let cells = if species == mobs::Species::Llama {
                    &list[1..2.min(list.len())]
                } else {
                    &list[..equip]
                };
                let pk = bedrock::container_items_named(
                    window as u32,
                    bedrock::CONTAINER_HORSE_EQUIP,
                    cells,
                    self.item_net_ids,
                    features,
                );
                self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
            }
            return;
        }
        let pk = bedrock::container_items(window as u32, &list, self.item_net_ids, features);
        self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
    }

    /// Recopie le contenu réel du bloc ouvert dans la vue du joueur. Faux si le bloc a
    /// disparu : l'écran est alors fermé.
    pub(super) fn load_block_view(&mut self, addr: &SocketAddr) -> bool {
        // Inventaire d'un plugin : recopié depuis lui
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.menu.is_some())
            .unwrap_or(false)
        {
            return self.load_menu_view(addr);
        }
        // Inventaire d'une monture : recopié depuis elle (fermé si elle a disparu)
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.inv.block_mob) {
            return match self.mob_inventory_view(mob) {
                Some(mut slots) => {
                    if let Some(c) = self.clients.get_mut(addr) {
                        // Les piles inchangées gardent le numéro que le jeu connaît : sinon
                        // chacune de ses demandes (retirer la selle…) visait une pile inconnue
                        for (i, s) in slots.iter_mut().enumerate() {
                            if let Some(old) = c.inv.block.slots.get(i) {
                                if !s.is_empty()
                                    && old.id == s.id
                                    && old.count == s.count
                                    && old.same_kind(s)
                                {
                                    s.net_id = old.net_id;
                                }
                            }
                        }
                        c.inv.block.slots = slots;
                    }
                    true
                }
                None => {
                    self.force_close(addr);
                    false
                }
            };
        }
        // Wagonnet à coffre ou à entonnoir : son contenu
        if let Some(cart) = self.clients.get(addr).and_then(|c| c.inv.block_cart) {
            return match self.carts.get(&cart).map(|k| k.items.clone()) {
                Some(slots) => {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.block.slots = slots;
                    }
                    true
                }
                None => {
                    self.force_close(addr);
                    false
                }
            };
        }
        let pos = match self.clients.get(addr).and_then(|c| c.inv.block_pos) {
            Some(p) => p,
            None => return true,
        };
        if let Some(c) = self.clients.get_mut(addr).filter(|c| c.inv.ender_open) {
            c.inv.block.slots = c.inv.ender.clone();
            return true;
        }
        let slots: Option<Vec<inventory::ItemStack>> = self.container_view(pos);
        match (slots, self.clients.get_mut(addr)) {
            (Some(slots), Some(c)) => {
                c.inv.block.slots = slots;
                true
            }
            _ => {
                self.force_close(addr);
                false
            }
        }
    }

    /// Recopie la vue du joueur dans le bloc, après une demande acceptée.
    pub(super) fn store_block_view(&mut self, addr: &SocketAddr) {
        if self.store_menu_view(addr) {
            return;
        }
        if let Some((mob, slots)) = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_mob.map(|m| (m, c.inv.block.slots.clone())))
        {
            self.store_mob_inventory(addr, mob, &slots);
            return;
        }
        if let Some((cart, slots)) = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_cart.map(|k| (k, c.inv.block.slots.clone())))
        {
            if let Some(k) = self.carts.get_mut(&cart) {
                k.items = slots;
                self.carts_dirty = true;
            }
            return;
        }
        if let Some(c) = self.clients.get_mut(addr).filter(|c| c.inv.ender_open) {
            c.inv.ender = c.inv.block.slots.clone();
            c.inv
                .ender
                .resize(inventory::ENDER_SLOTS, inventory::ItemStack::EMPTY);
            c.inv_touched = true;
            return;
        }
        let (pos, slots, furnace) = match self.clients.get(addr) {
            Some(c) => match c.inv.block_pos {
                Some(p) => (p, c.inv.block.slots.clone(), c.inv.block_is_furnace),
                None => return,
            },
            None => return,
        };
        // Four : ce qui sort de la case du résultat rapporte de l'expérience
        let result_before = if furnace {
            self.container_view(pos).and_then(|v| v.get(2).copied())
        } else {
            None
        };
        self.container_store(pos, &slots);
        if let (Some(before), Some(after)) = (result_before, slots.get(2).copied()) {
            self.furnace_taken(addr, before, after);
        }
    }

    /// Un joueur vient de changer le contenu de ce qu'il regarde (bloc, coffre d'une monture,
    /// inventaire d'un plugin) : les autres joueurs qui ont le même écran ouvert le voient
    /// aussitôt. (`watch_containers` rattrape le reste : entonnoir, four qui cuit.)
    pub(super) fn sync_block_viewers(&mut self, addr: &SocketAddr) {
        let Some(c) = self.clients.get(addr).filter(|c| !c.inv.ender_open) else {
            return;
        };
        let (pos, mob, cart, menu) = (
            c.inv.block_pos,
            c.inv.block_mob,
            c.inv.block_cart,
            c.inv.menu.clone(),
        );
        if pos.is_none() && mob.is_none() && cart.is_none() && menu.is_none() {
            return;
        }
        let others: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, o)| {
                *a != addr
                    && !o.inv.ender_open
                    && o.inv.block_pos == pos
                    && o.inv.block_mob == mob
                    && o.inv.block_cart == cart
                    && o.inv.menu == menu
            })
            .map(|(a, _)| *a)
            .collect();
        for other in others {
            let before = self
                .clients
                .get(&other)
                .map(|o| o.inv.block.slots.clone())
                .unwrap_or_default();
            // (la vue est relue à la source ; les piles inchangées gardent leur numéro)
            if !self.load_block_view(&other) {
                continue;
            }
            let now = self
                .clients
                .get(&other)
                .map(|o| o.inv.block.slots.clone())
                .unwrap_or_default();
            if now != before {
                self.send_block_content(&other, &now);
            }
        }
    }

    /// Ferme d'autorité l'écran ouvert chez un joueur (bloc cassé, joueur trop loin).
    pub(super) fn force_close(&mut self, addr: &SocketAddr) {
        self.menu_closed(addr);
        let window = match self.clients.get_mut(addr) {
            Some(c) if c.inv.open_window != 0 => c.inv.open_window,
            _ => return,
        };
        // (oublié tout de suite, sans attendre que le jeu confirme : s'il ne montrait pas cet
        // écran, sa confirmation ne viendrait jamais)
        self.reset_screen(addr);
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, 0, true),
        );
    }

    /// Tient à jour les écrans ouverts : contenu du four qui change, jauges, joueur parti
    /// trop loin ou bloc disparu.
    pub(super) fn watch_containers(&mut self) {
        let viewers: Vec<(
            SocketAddr,
            (i32, i32, i32),
            (f32, f32, f32),
            Vec<inventory::ItemStack>,
            bool,
            u8,
        )> = self
            .clients
            .iter()
            .filter_map(|(a, c)| {
                c.inv.block_pos.map(|p| {
                    (
                        *a,
                        p,
                        c.pos,
                        c.inv.block.slots.clone(),
                        c.inv.block_is_furnace,
                        c.inv.open_window,
                    )
                })
            })
            .collect();
        for (addr, pos, at, seen, furnace, window) in viewers {
            let (dx, dy, dz) = (
                at.0 - pos.0 as f32 - 0.5,
                at.1 - pos.1 as f32 - 0.5,
                at.2 - pos.2 as f32 - 0.5,
            );
            // Coffre de l'Ender : seuls comptent la distance et le coffre toujours là
            if self
                .clients
                .get(&addr)
                .map(|c| c.inv.ender_open)
                .unwrap_or(false)
            {
                let state = self.world.get(pos.0, pos.1, pos.2);
                if dx * dx + dy * dy + dz * dz > 10.0 * 10.0
                    || !self.block_is(state, &["ender_chest"])
                {
                    self.force_close(&addr);
                }
                continue;
            }
            let state = self
                .container_view(pos)
                .map(|slots| (slots, self.world.tiles.get(pos).and_then(|t| t.gauges())));
            let (now, gauges) = match state {
                Some(s) if dx * dx + dy * dy + dz * dz <= 10.0 * 10.0 => s,
                _ => {
                    self.force_close(&addr);
                    continue;
                }
            };
            if now != seen {
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.inv.block.slots = now.clone();
                }
                self.send_block_content(&addr, &now);
            }
            if let (true, Some((cook, _total, burn, burn_total))) = (furnace, gauges) {
                // Propriétés de l'écran du four : 0 cuisson, 1 feu restant, 2 durée du feu
                if self.tick.is_multiple_of(10) {
                    for (property, value) in [(0, cook), (1, burn), (2, burn_total)] {
                        self.send(
                            &addr,
                            bedrock::ID_CONTAINER_SET_DATA,
                            &bedrock::container_set_data(window, property, value as i32),
                        );
                    }
                }
            }
            // Propriétés de l'écran de l'alambic : 0 préparation restante, 1 et 2 la poudre
            if self.tick.is_multiple_of(10) {
                if let Some((brew, fuel)) = self.world.tiles.get(pos).and_then(|t| t.brewing()) {
                    for (property, value) in [(0, brew), (1, fuel), (2, tile::FUEL_USES)] {
                        self.send(
                            &addr,
                            bedrock::ID_CONTAINER_SET_DATA,
                            &bedrock::container_set_data(window, property, value as i32),
                        );
                    }
                }
            }
        }
    }
}
