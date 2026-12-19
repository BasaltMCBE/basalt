//! Montures et laisses : monter, diriger, descendre, dresser, nœuds aux barrières, coffre
//! et selle des montures.

use super::*;

impl Server {
    /// Clic dans le vide : sur un cochon sellé, la carotte sur un bâton le fait accélérer
    /// (le double de sa vitesse pendant 3 secondes, comme dans le jeu). Vrai si c'est le cas.
    pub(in crate::server) fn boost_mount(&mut self, addr: &SocketAddr) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let Some(id) = c.riding else { return false };
        let held = self.held_name(c);
        match self.mobs.get_mut(&id) {
            Some(m) if m.species.stick() == Some(held.as_str()) && m.saddled && m.boost == 0 => {
                m.boost = 60;
                true
            }
            _ => false,
        }
    }

    /// Ouvre l'inventaire d'une monture apprivoisée (selle, armure ou tapis, coffre). Faux
    /// si ce n'est pas possible (sauvage, petit, un autre écran ouvert).
    pub(in crate::server) fn open_mob_inventory(&mut self, addr: &SocketAddr, id: i64) -> bool {
        match self.mobs.get(&id) {
            Some(m) if m.species.mount() && m.tamed && !m.baby() && m.dead.is_none() => {}
            _ => return false,
        }
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window != 0)
            .unwrap_or(true)
        {
            return false;
        }
        // (plusieurs joueurs peuvent regarder la même monture : voir `sync_block_viewers`)
        let Some(slots) = self.mob_inventory_view(id) else {
            return false;
        };
        let llama = self
            .mobs
            .get(&id)
            .map(|m| m.species == Species::Llama)
            .unwrap_or(false);
        const WINDOW: u8 = 2;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = WINDOW;
            c.inv.block_mob = Some(id);
            c.inv.block_is_furnace = false;
            c.inv.block_is_brewing = false;
            c.inv.block_mob_carpet = llama;
            c.inv.block.slots = slots.clone();
        }
        // Les cases d'équipement et ce qu'elles acceptent (selle ; armure du cheval, tapis du lama)
        let species = self.mobs.get(&id).map(|m| m.species);
        const COLORS: [&str; 16] = [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "gray",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ];
        let carpets: Vec<String> = COLORS.iter().map(|c| format!("{}_carpet", c)).collect();
        // Icônes des cases vides
        let (saddle_icon, armor_icon, carpet_icon) = ("saddle", "iron_horse_armor", "white_carpet");
        let mut equip: Vec<(i32, &str, Vec<&str>)> = Vec::new();
        match species {
            Some(Species::Horse) => {
                equip.push((0, saddle_icon, vec!["saddle"]));
                equip.push((
                    1,
                    armor_icon,
                    vec![
                        "leather_horse_armor",
                        "iron_horse_armor",
                        "golden_horse_armor",
                        "diamond_horse_armor",
                    ],
                ));
            }
            Some(Species::Donkey | Species::Mule) => equip.push((0, saddle_icon, vec!["saddle"])),
            Some(Species::Llama) => {
                equip.push((1, carpet_icon, carpets.iter().map(|s| s.as_str()).collect()))
            }
            _ => {}
        }
        // Taille annoncée, comptée comme le jeu : l'équipement, puis le coffre à partir de 1
        let size = if slots.len() > 2 {
            slots.len() as i32 - 1
        } else {
            2
        };
        // Comme le jeu officiel : ce paquet seul ouvre l'écran de monture. Accompagné d'une
        // ouverture de conteneur, le jeu recevait deux ouvertures : cases sans icône à la
        // première, puis refus (« fermeture de la fenêtre -1 ») et écran figé.
        self.send(
            addr,
            bedrock::ID_UPDATE_EQUIP,
            &bedrock::update_equip(WINDOW, id, size, &equip),
        );
        self.send_block_content(addr, &slots);
        true
    }

    /// L'inventaire d'une monture, en piles d'objets (numérotées pour le jeu).
    pub(in crate::server) fn mob_inventory_view(
        &mut self,
        id: i64,
    ) -> Option<Vec<inventory::ItemStack>> {
        let m = self.mobs.get_mut(&id).filter(|m| m.dead.is_none())?;
        m.fit_items();
        let items = m.items.clone();
        let kinds: Vec<Option<ItemKind>> = (0..items.len()).map(|i| m.kind_at(i)).collect();
        let mut slots = Vec::with_capacity(items.len());
        for (i, cell) in items.into_iter().enumerate() {
            let stack = match cell.and_then(|(name, count)| self.item_id(&name).map(|i| (i, count)))
            {
                Some((item, count)) => {
                    self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
                        1_000_000_000
                    } else {
                        self.tile_net_id + 1
                    };
                    let plain = inventory::ItemStack::new(item, count, self.tile_net_id);
                    // (usure, enchantements, nom : l'objet ressort comme il est entré)
                    match &kinds[i] {
                        Some((_, meta, damage, ench, label)) => inventory::ItemStack {
                            meta: *meta,
                            damage: *damage,
                            ench: crate::item::Ench(*ench),
                            label: *label,
                            ..plain
                        },
                        None => plain,
                    }
                }
                None => inventory::ItemStack::EMPTY,
            };
            slots.push(stack);
        }
        Some(slots)
    }

    /// Reprend l'inventaire d'une monture après une demande du jeu. Selle et armure ne
    /// prennent que ce qui leur va : le reste retourne dans le sac du joueur.
    pub(in crate::server) fn store_mob_inventory(
        &mut self,
        addr: &SocketAddr,
        id: i64,
        slots: &[inventory::ItemStack],
    ) {
        let names: Vec<Option<(String, u8)>> = slots
            .iter()
            .map(|s| {
                if s.is_empty() {
                    None
                } else {
                    self.data
                        .as_ref()
                        .and_then(|d| d.item_by_id(s.id))
                        .map(|d| (d.name.trim_start_matches("minecraft:").to_string(), s.count))
                }
            })
            .collect();
        // Ce que chaque objet a en propre (usure, enchantements, nom), gardé à côté
        let kinds: Vec<Option<ItemKind>> = slots
            .iter()
            .zip(names.iter())
            .map(|(s, n)| {
                n.as_ref()
                    .filter(|_| s.meta != 0 || s.damage != 0 || !s.ench.is_empty() || s.label != 0)
                    .map(|(name, _)| (name.clone(), s.meta, s.damage, s.ench.0, s.label))
            })
            .collect();
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        let (species, before_body, before_saddle) =
            (m.species, m.body_item().map(|s| s.to_string()), m.saddled);
        let mut refused: Vec<(String, u8)> = Vec::new();
        let mut items = names;
        items.resize(m.inventory_size(), None);
        let fits = |slot: usize, name: &str| match slot {
            0 => name == "saddle" && species.steerable(),
            1 => match species {
                Species::Horse => name.ends_with("_horse_armor"),
                Species::Llama => name.ends_with("_carpet"),
                _ => false,
            },
            _ => true,
        };
        for (slot, cell) in items.iter_mut().enumerate() {
            if let Some((name, count)) = cell.clone() {
                if !fits(slot, &name) || (slot < 2 && count > 1) {
                    refused.push((name, count));
                    *cell = None;
                }
            }
        }
        m.items = items;
        m.item_kinds = kinds;
        m.item_kinds.resize(m.items.len(), None);
        m.saddled = m.items.first().map(|i| i.is_some()).unwrap_or(false);
        let after_body = m.body_item().map(|s| s.to_string());
        let after_saddle = m.saddled;
        self.mobs_dirty = true;
        if before_body != after_body {
            let body = after_body
                .as_deref()
                .and_then(|n| self.item_id(n))
                .map(|i| (i, 1));
            self.send_to_viewers(
                id,
                bedrock::ID_MOB_ARMOR_EQUIPMENT,
                &bedrock::mob_armor(id, body),
            );
            self.mob_sound(id, bedrock::SOUND_ARMOR, None);
        }
        if before_saddle != after_saddle {
            if after_saddle {
                self.mob_sound(id, bedrock::SOUND_SADDLE, None);
            }
            self.mob_changed(id);
        }
        if !refused.is_empty() {
            for (name, count) in refused {
                if let Some(item) = self.item_id(&name) {
                    self.add_item(addr, item, count as u16);
                }
            }
            if let Some(view) = self.mob_inventory_view(id) {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.block.slots = view.clone();
                }
                self.send_block_content(addr, &view);
            }
            self.send_inventory(addr);
        }
    }

    /// Nœud de laisse de la barrière de ce bloc (créé s'il n'y en a pas encore).
    pub(super) fn knot_at(&mut self, pos: (i32, i32, i32)) -> i64 {
        if let Some((k, _)) = self.knots.iter().find(|(_, p)| **p == pos) {
            return *k;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.knots.insert(id, pos);
        id
    }

    /// Retire un nœud de laisse (chez tous ceux qui le voient).
    pub(super) fn remove_knot(&mut self, k: i64) {
        self.knots.remove(&k);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| c.mobs_seen.remove(&k).then_some(*a))
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(k));
        }
    }

    /// Détache une créature ; `drop` : la laisse tombe par terre (rompue, ou détachée à la main).
    pub(super) fn unleash(&mut self, id: i64, drop: bool) {
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        if m.leash.take().is_none() {
            return;
        }
        let pos = m.pos;
        if drop {
            if let Some(lead) = self.item_id("lead") {
                self.drop_item((pos.0, pos.1 + 0.5, pos.2), (0.0, 0.2, 0.0), lead, 1, 10);
            }
            self.mob_sound(id, bedrock::SOUND_LEASH_BREAK, None);
        }
        self.mob_changed(id);
    }

    /// Clic sur un nœud de laisse : les animaux attachés sont libérés (les laisses tombent),
    /// le nœud disparaît. Rend vrai si c'était un nœud.
    pub(in crate::server) fn knot_clicked(&mut self, k: i64) -> bool {
        if !self.knots.contains_key(&k) {
            return false;
        }
        let tied: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| matches!(m.leash, Some(Leash::Knot(id, _)) if id == k))
            .map(|m| m.id)
            .collect();
        for id in tied {
            self.unleash(id, true);
        }
        self.remove_knot(k);
        true
    }

    /// Clic droit sur une barrière : les animaux que le joueur tient en laisse (à moins de
    /// 10 blocs) y sont attachés, par un nœud. Rend vrai si au moins un l'a été.
    pub(in crate::server) fn tie_to_fence(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
    ) -> bool {
        let held: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| m.leash == Some(Leash::Player(*addr)))
            .filter(|m| {
                (m.pos.0 - pos.0 as f32 - 0.5).powi(2)
                    + (m.pos.1 - pos.1 as f32).powi(2)
                    + (m.pos.2 - pos.2 as f32 - 0.5).powi(2)
                    < LEASH_MAX * LEASH_MAX
            })
            .map(|m| m.id)
            .collect();
        if held.is_empty() {
            return false;
        }
        let k = self.knot_at(pos);
        // Le nœud doit exister chez les joueurs avant que les laisses s'y accrochent
        self.show_mobs();
        for id in held {
            if let Some(m) = self.mobs.get_mut(&id) {
                m.leash = Some(Leash::Knot(k, pos));
            }
            self.mob_changed(id);
            self.mob_sound(id, bedrock::SOUND_LEASH_PLACE, None);
        }
        true
    }

    /// Laisses à vérifier de temps en temps : joueur parti ou mort, barrière cassée, nœud
    /// qui ne retient plus personne.
    pub(super) fn check_leashes(&mut self) {
        // (Chunk pas encore prêt : la barrière est supposée toujours là)
        let fence = |s: &Self, p: (i32, i32, i32)| {
            !s.world.is_ready(p.0 >> 4, p.2 >> 4) || s.is_fence(s.world.get(p.0, p.1, p.2))
        };
        let broken: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| match m.leash {
                Some(Leash::Player(a)) => self
                    .clients
                    .get(&a)
                    .map(|c| c.dead.is_some() || !c.joined)
                    .unwrap_or(true),
                Some(Leash::Knot(_, p)) => !fence(self, p),
                None => false,
            })
            .map(|m| m.id)
            .collect();
        for id in broken {
            self.unleash(id, true);
        }
        let used: HashSet<i64> = self
            .mobs
            .values()
            .filter_map(|m| match m.leash {
                Some(Leash::Knot(k, _)) => Some(k),
                _ => None,
            })
            .collect();
        let unused: Vec<i64> = self
            .knots
            .keys()
            .filter(|k| !used.contains(k))
            .copied()
            .collect();
        for k in unused {
            self.remove_knot(k);
        }
    }

    /// Le joueur monte sur la monture : lien envoyé à tous ceux qui la voient, et le joueur
    /// devient cavalier (assis sur le siège). Une monture sauvage tente ensuite de le jeter.
    pub(in crate::server) fn mount_mob(&mut self, addr: &SocketAddr, id: i64) {
        let Some(player) = self.clients.get(addr).map(|c| c.id) else {
            return;
        };
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        if m.rider.is_some() || m.dead.is_some() {
            return;
        }
        m.rider = Some(*addr);
        m.ride_offset = None;
        m.target = None;
        m.vel = (0.0, 0.0, 0.0);
        // (le cochon sellé n'a pas à être apprivoisé)
        let (seat, wild) = (m.species.seat(), !m.tamed && m.species.mount());
        if wild {
            // Quelques secondes avant de décider : apprivoisée ou jeté à terre
            m.tame_in = 40 + self.mob_rng.below(60);
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.riding = Some(id);
            c.fall_peak = None;
        }
        let link = bedrock::set_actor_link(id, player, bedrock::LINK_RIDER, false);
        self.send_to_viewers(id, bedrock::ID_SET_ACTOR_LINK, &link);
        if self.plugins.listens("PlayerMountEvent") {
            self.fire(
                "PlayerMountEvent",
                vec![
                    ("player", self.name_json(addr)),
                    ("entity", self.mob_json(id)),
                ],
            );
        }
        if let Some(m) = self.mobs.get(&id) {
            let attributes = bedrock::mount_attributes(id, m.movement(), m.jump);
            self.send_to_viewers(id, bedrock::ID_UPDATE_ATTRIBUTES, &attributes);
        }
        self.rider_data(addr, Some(seat));
        self.mob_changed(id);
    }

    /// Siège d'une monture (pour montrer son cavalier aux autres joueurs).
    pub(in crate::server) fn mob_seat(
        &self,
        id: i64,
    ) -> Option<((f32, f32, f32), (f32, f32, f32))> {
        self.mobs
            .get(&id)
            .map(|m| (m.species.seat(), m.pos))
            .or_else(|| self.boat_seat(id))
            .or_else(|| self.cart_seat(id))
    }

    /// Le cavalier descend (de lui-même, jeté par une monture sauvage, mort ou parti).
    pub(in crate::server) fn dismount(&mut self, addr: &SocketAddr) {
        // Son inventaire ouvert se ferme
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.block_mob.is_some())
            .unwrap_or(false)
        {
            self.force_close(addr);
        }
        let tick = self.tick + 1;
        // Il descend debout à la place de sa monture : la position que donnait son jeu en selle
        // est sous elle, dans le sol (enregistrée telle quelle, il reviendrait ailleurs)
        let stand = self
            .clients
            .get(addr)
            .and_then(|c| c.riding)
            .and_then(|id| {
                self.mobs.get(&id).map(|m| m.pos).or_else(|| {
                    self.boat_seat(id)
                        .or_else(|| self.cart_seat(id))
                        .map(|(_, p)| p)
                })
            })
            .map(|p| (p.0, p.1 + crate::player::EYE_HEIGHT, p.2));
        let (mob, player) = match self.clients.get_mut(addr) {
            Some(c) => match c.riding.take() {
                // Sa position est de nouveau envoyée aux autres
                Some(m) => {
                    c.moved_tick = tick;
                    if let Some(p) = stand {
                        c.pos = p;
                    }
                    (m, c.id)
                }
                None => return,
            },
            None => return,
        };
        self.release_mount(mob, player);
        self.rider_data(addr, None);
        // Les plugins : quelle que soit la façon de descendre (bouton du jeu, accroupi, mort,
        // ordre d'un plugin). D'un bateau, il n'y a pas de créature à donner.
        if self.plugins.listens("PlayerDismountEvent") {
            let mut fields = vec![("player", self.name_json(addr))];
            if self.mobs.contains_key(&mob) {
                fields.push(("entity", self.mob_json(mob)));
            }
            self.fire("PlayerDismountEvent", fields);
        }
    }

    /// La monture n'a plus de cavalier (lien retiré chez tous ceux qui la voient).
    pub(in crate::server) fn release_mount(&mut self, mob: i64, player: i64) {
        if self.release_cart(mob, player) {
            return;
        }
        if self.release_boat(mob, player) {
            let link = bedrock::set_actor_link(mob, player, bedrock::LINK_REMOVE, false);
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.visible.contains(&player))
                .map(|(a, _)| *a)
                .collect();
            for v in viewers {
                self.send(&v, bedrock::ID_SET_ACTOR_LINK, &link);
            }
            return;
        }
        if let Some(m) = self.mobs.get_mut(&mob) {
            m.rider = None;
            m.plugin_ridden = false;
            m.tame_in = 0;
            m.sent = (f32::MAX, 0.0, 0.0); // position renvoyée à tous au prochain tick
                                           // En l'air : c'est le serveur qui la fait retomber, à partir d'ici
            if m.airborne {
                m.on_ground = false;
                m.vel = (0.0, 0.0, 0.0);
            }
        }
        let link = bedrock::set_actor_link(mob, player, bedrock::LINK_REMOVE, false);
        self.send_to_viewers(mob, bedrock::ID_SET_ACTOR_LINK, &link);
        // Son état est renvoyé à tous : le jeu du cavalier, qui la dirigeait, garde sinon la
        // pose du saut
        self.mob_changed(mob);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&player))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_LINK, &link);
        }
    }

    /// Données du joueur cavalier (ou redevenu piéton, `seat` à None), chez lui et chez ceux
    /// qui le voient : indicateur « en selle » et position du siège.
    pub(in crate::server) fn rider_data(
        &mut self,
        addr: &SocketAddr,
        seat: Option<(f32, f32, f32)>,
    ) {
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        let (id, sneaking, sprinting, using) = (c.id, c.sneaking, c.sprinting, Self::using_flag(c));
        let riding = if seat.is_some() {
            bedrock::FLAG_RIDING
        } else {
            0
        };
        // Dans un bateau, le serveur officiel verrouille aussi le regard du passager : un
        // quart de tour de chaque côté, siège tourné de -90° (relevé à la montée). À la
        // descente, tout est remis à zéro.
        let aboard = seat.is_some()
            && c.riding
                .map(|r| self.boats.contains_key(&r))
                .unwrap_or(false);
        // Sur une créature immobile (un siège posé par un plugin), même verrou mais face à
        // la créature : le corps et les jambes du cavalier restent dans son sens, seule la
        // tête tourne d'un quart de tour de chaque côté.
        let seated_mob = c
            .riding
            .and_then(|r| self.mobs.get(&r))
            .filter(|m| seat.is_some() && m.fixed);
        let seated = seated_mob.is_some();
        // (un plugin peut desserrer ce verrou : creature:setRiderLook ; 180 = regard libre)
        let look = seated_mob
            .map(|m| {
                if m.rider_look > 0.0 {
                    m.rider_look
                } else {
                    90.0
                }
            })
            .unwrap_or(90.0);
        let mut extra: Vec<(u32, bedrock::Meta)> = Vec::new();
        if aboard || seated || seat.is_none() {
            let on = ((aboard || seated) && (aboard || look < 180.0)) as u8;
            let offset = if aboard { -90.0 } else { 0.0 };
            let degrees = if aboard { 90.0 } else { look };
            extra = vec![
                (57, bedrock::Meta::Byte(on)),
                (58, bedrock::Meta::Float(degrees * on as f32)),
                (59, bedrock::Meta::Byte(on)),
                (60, bedrock::Meta::Float(offset * on as f32)),
            ];
        }
        let seat = seat.unwrap_or((0.0, 0.0, 0.0));
        let own = Self::own_flags(c) | riding;
        let mut entries = vec![
            (0, bedrock::Meta::Long(own)),
            (
                bedrock::META_SEAT_POSITION,
                bedrock::Meta::Vec3(seat.0, seat.1, seat.2),
            ),
        ];
        entries.extend(extra);
        let packet = bedrock::set_actor_data(id, &entries);
        self.send(addr, bedrock::ID_SET_ACTOR_DATA, &packet);
        let others = Self::remote_flags(sneaking, sprinting) | riding | using;
        entries[0] = (0, bedrock::Meta::Long(others));
        let packet = bedrock::set_actor_data(id, &entries);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Essai de dressage d'une monture sauvage montée : réussi si le hasard tombe sous sa
    /// patience (comme le jeu) ; sinon elle jette son cavalier et sera plus patiente ensuite.
    pub(super) fn try_tame(&mut self, id: i64) {
        let Some(m) = self.mobs.get(&id) else { return };
        let (max, temper, rider) = (m.species.max_temper(), m.temper, m.rider);
        if self.mob_rng.below(max) < temper {
            if let Some(m) = self.mobs.get_mut(&id) {
                m.tamed = true;
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_TAME_SUCCESS, 0),
            );
            self.mob_changed(id);
        } else {
            if let Some(m) = self.mobs.get_mut(&id) {
                m.temper = (m.temper + 5).min(max);
                // Elle se cabre une seconde
                m.rearing = 20;
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_TAME_FAIL, 0),
            );
            self.mob_sound(id, bedrock::SOUND_MAD, None);
            self.mob_changed(id);
            if let Some(r) = rider {
                self.dismount(&r);
            }
        }
    }

    /// Position de sa monture envoyée par le jeu du cavalier (il la dirige lui-même) : elle
    /// est reprise et montrée aux autres joueurs.
    pub(in crate::server) fn on_rider_move(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some((runtime, pos, _pitch, yaw)) = bedrock::read_move_actor(body) else {
            return;
        };
        if self.cfg.debug && self.tick.is_multiple_of(20) {
            debug!(
                "[selle] le jeu déplace sa monture {} en {:.2} {:.2} {:.2}",
                runtime, pos.0, pos.1, pos.2
            );
        }
        let Some((riding, player)) = self.clients.get(addr).map(|c| (c.riding, c.pos)) else {
            return;
        };
        if riding != Some(runtime as i64) {
            return;
        }
        // (un wagonnet : c'est le serveur qui le fait rouler)
        if self.carts.contains_key(&(runtime as i64)) {
            return;
        }
        // (un bateau : seul celui qui rame le dirige)
        if self.boat_seat(runtime as i64).is_some() {
            if self.rows(addr, runtime as i64) {
                self.steer_boat(runtime as i64, pos, yaw, Some(player));
            }
            return;
        }
        self.steer_mount(runtime as i64, pos, yaw, Some(player));
    }

    /// Déplace une monture dirigée par son cavalier (refus si elle s'écarte de lui).
    pub(in crate::server) fn steer_mount(
        &mut self,
        id: i64,
        pos: (f32, f32, f32),
        yaw: f32,
        player: Option<(f32, f32, f32)>,
    ) {
        let tick = self.tick;
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        if !m.driven_by_rider() {
            return;
        }
        if let Some(p) = player {
            if (p.0 - pos.0).powi(2) + (p.2 - pos.2).powi(2) > 8.0 * 8.0 {
                return;
            }
        }
        m.pos = pos;
        m.yaw = yaw.rem_euclid(360.0);
        m.driven = tick;
        let rider = m.rider;
        let was_airborne = m.airborne;
        // Au sol si un bloc la porte (sinon le jeu des autres la montre en plein saut)
        let (bx, bz) = (pos.0.floor() as i32, pos.2.floor() as i32);
        // (au moins un demi-bloc de vide dessous : une marche descendue n'est pas un saut)
        let airborne = self.mob_free(bx, (pos.1 - 0.05).floor() as i32, bz)
            && self.mob_free(bx, (pos.1 - 0.6).floor() as i32, bz);
        // Chute : la plus haute position en l'air ; à l'atterrissage, des dégâts comme dans le
        // jeu (au-delà de 3 blocs, moins 5 pour les chevaux, ânes et mules ; aucun dans l'eau)
        let mut landed_from = None;
        let in_water =
            self.mob_water(pos.0, pos.1 + 0.1, pos.2) || self.mob_water(pos.0, pos.1 - 0.5, pos.2);
        if let Some(m) = self.mobs.get_mut(&id) {
            m.airborne = airborne;
            if in_water {
                m.fall_peak = None;
            } else if airborne {
                m.fall_peak = Some(m.fall_peak.map(|p| p.max(pos.1)).unwrap_or(pos.1));
            } else if let Some(peak) = m.fall_peak.take() {
                landed_from = Some(peak - pos.1);
            }
        }
        if let Some(distance) = landed_from {
            let horse_like = self
                .mobs
                .get(&id)
                .map(|m| matches!(m.species, Species::Horse | Species::Donkey | Species::Mule))
                .unwrap_or(false);
            let damage = if horse_like {
                mount_fall_damage(distance)
            } else {
                ((distance - 3.0).ceil()).max(0.0)
            };
            if damage > 0.0 && !in_water {
                self.fall_hurt_mob(id, damage);
            }
        }
        if airborne != was_airborne {
            // Saut et atterrissage : son jeu les joue pour lui, pas pour les autres
            self.mob_sound(
                id,
                if airborne {
                    bedrock::SOUND_JUMP
                } else {
                    bedrock::SOUND_LAND
                },
                rider,
            );
        }
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        let moved =
            (m.pos.0 - m.sent.0).abs() + (m.pos.1 - m.sent.1).abs() + (m.pos.2 - m.sent.2).abs()
                > 0.01
                || (m.yaw - m.sent_yaw).abs() > 3.0;
        if !moved {
            return;
        }
        m.sent = m.pos;
        m.sent_yaw = m.yaw;
        let packet = bedrock::move_actor_absolute(id, pos, 0.0, m.yaw, m.yaw, !airborne);
        self.mobs_dirty = true;
        // Le cavalier la déplace lui-même : on ne la lui renvoie pas
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| Some(**a) != rider && c.mobs_seen.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
        }
    }

    /// Le cavalier a bougé : si son jeu n'a pas envoyé la position de la monture depuis un
    /// moment, elle est déduite de la sienne (sous le siège).
    pub(in crate::server) fn follow_rider(&mut self, addr: &SocketAddr) {
        let Some((Some(id), pos, yaw)) = self.clients.get(addr).map(|c| (c.riding, c.pos, c.yaw))
        else {
            return;
        };
        let tick = self.tick;
        if self.boat_follows(addr, id, pos, yaw) || self.carts.contains_key(&id) {
            return;
        }
        let Some(m) = self.mobs.get(&id) else { return };
        if !m.driven_by_rider() || tick.saturating_sub(m.driven) < 10 {
            return;
        }
        let driven = m.driven;
        // Sous le cavalier, posée sur le sol : la hauteur que donne son jeu en selle n'est pas
        // fiable (elle mettait la monture sous terre)
        let (x, z) = (pos.0.floor() as i32, pos.2.floor() as i32);
        let offset = m.ride_offset;
        // Hauteur d'après l'écart mesuré au sol : un saut se voit. Inconnu, ou la monture se
        // retrouverait dans un bloc (marche, pente) : elle est reposée sur le sol et l'écart
        // remesuré.
        let y = match offset.map(|o| pos.1 - o) {
            Some(y) if self.mob_free(x, y.floor() as i32, z) => y,
            _ => {
                let top = match offset {
                    Some(o) => (pos.1 - o).floor() as i32 + 2,
                    None => pos.1.floor() as i32 + 1,
                };
                let ground = (top - 6..=top)
                    .rev()
                    .find(|&y| !self.mob_free(x, y - 1, z) && self.mob_free(x, y, z))
                    .unwrap_or(m.pos.1.floor() as i32) as f32;
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.ride_offset = Some(pos.1 - ground);
                }
                ground
            }
        };
        if self.cfg.debug && tick.is_multiple_of(20) {
            debug!(
                "[selle] cavalier en {:.2} {:.2} {:.2}, monture en y={:.2}",
                pos.0, pos.1, pos.2, y
            );
        }
        self.steer_mount(id, (pos.0, y, pos.2), yaw, None);
        // (Position déduite : n'empêche pas une vraie position du jeu d'arriver ensuite)
        if let Some(m) = self.mobs.get_mut(&id) {
            m.driven = driven;
        }
    }
}
