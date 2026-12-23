//! Lien avec les plugins : actions demandées (`apply_actions`), événements envoyés et leur
//! annulation, objets et blocs décrits en JSON, objets créés par les plugins.

use super::visibility::Look;
use super::*;

impl Server {
    /// Photo de l'état du serveur donnée aux plugins à chaque appel.
    pub(super) fn info(&mut self) -> Info {
        let tiles = self.plugin_tiles();
        let games = self.plugin_games();
        let (mut players, mut positions, mut pdata) = (Vec::new(), Vec::new(), Vec::new());
        for (world, addr, c) in self.everyone() {
            if let Some(n) = &c.name {
                players.push(n.clone());
                positions.push(c.pos);
            }
            if let Some(d) = &c.data {
                pdata.push(PlayerSnap {
                    name: d.name.clone(),
                    display_name: d.display_name.clone(),
                    name_tag: d.name_tag.clone(),
                    health: d.health,
                    max_health: d.max_health,
                    absorption: c.absorption,
                    food: d.food,
                    xp_level: d.xp_level,
                    xp_progress: d.xp_progress,
                    pos: c.pos,
                    first_played: d.first_played,
                    yaw: c.yaw,
                    pitch: c.pitch,
                    held: Some(c.inv.held())
                        .filter(|s| !s.is_empty())
                        .and_then(|s| self.data.as_ref().and_then(|g| g.item_by_id(s.id)))
                        .map(|i| i.name.clone())
                        .unwrap_or_default(),
                    held_label: crate::item::label::get(c.inv.held().label).unwrap_or_default(),
                    armor: std::array::from_fn(|i| {
                        Some(c.inv.armor.slots[i])
                            .filter(|s| !s.is_empty())
                            .and_then(|s| self.data.as_ref().and_then(|g| g.item_by_id(s.id)))
                            .map(|i| i.name.clone())
                            .unwrap_or_default()
                    }),
                    xuid: c.xuid.clone(),
                    address: addr.ip().to_string(),
                    hidden: c
                        .name
                        .as_ref()
                        .and_then(|n| self.hidden_from.get(&n.to_lowercase()))
                        .map(|set| set.iter().cloned().collect())
                        .unwrap_or_default(),
                    vanished: c
                        .name
                        .as_ref()
                        .is_some_and(|n| self.vanished.contains(&n.to_lowercase())),
                    immobile: c.immobile,
                    input_locks: c.input_locks,
                    ping: c.ping_now(),
                    score_tag: c.score_tag.clone(),
                    riding: c.riding.is_some(),
                    flying: c.mode.is_spectator()
                        || (c.flying && (c.mode.may_fly() || c.allow_flight)),
                    allow_flight: c.allow_flight,
                    offhand_placing: c.offhand_placing,
                    on_ground: c.grounded,
                    skin: c.own_skin.clone().map(crate::plugin::lua::SkinRef),
                    parts_ok: c
                        .plugin_skin
                        .as_ref()
                        .or(c.own_skin.as_ref())
                        .map(|s| s.takes_parts())
                        .unwrap_or(true),
                    op: self.is_op(&d.name),
                    gamemode: c.mode.save_id(),
                    perms: self.groups.effective(
                        &d.name,
                        Some(c.xuid.as_str()).filter(|x| !x.is_empty()),
                        &d.permissions,
                    ),
                    groups: self
                        .groups
                        .groups_of(&d.name, Some(c.xuid.as_str()).filter(|x| !x.is_empty())),
                    world: world.to_string(),
                    inv: Some(self.inv_snap(c)),
                });
            }
        }

        Info {
            motd: self.motd.clone(),
            players: Arc::new(players),
            positions: Arc::new(positions),
            pdata: Arc::new(pdata),
            perms: Arc::new(self.declared_permissions()),
            world: Some(self.main_view()),
            worlds: Arc::new(self.world_names()),
            others: self.other_views(),
            blocks: self.plugin_blocks.clone(),
            mobs: self.all_mob_snaps(),
            ground: self.all_ground_snaps(),
            tiles,
            games,
            tile_edits: HashMap::new(),
            bans: self.bans_snap.clone(),
            groups: self.groups_snap.clone(),
        }
    }

    /// Charge les plugins avec les constantes du serveur (version, protocole…).
    pub(super) fn load_plugins(&mut self) {
        let info = self.info();
        let constants = [
            ("version", LVal::Str(crate::VERSION.to_string())),
            ("game_version", LVal::Str(self.cfg.game_version.clone())),
            ("protocol", LVal::Int(self.cfg.protocol as i64)),
            ("max_players", LVal::Int(self.cfg.max_players as i64)),
        ];
        self.plugins.load_all(&info, &constants);
        self.apply_actions();
    }

    /// Reconstruit ce qui est calculé d'avance à partir des gabarits (registre des blocs,
    /// limites des objets), après qu'un plugin en a modifié un.
    pub(super) fn refresh_templates(&mut self) {
        if let Some(d) = self.data.clone() {
            self.blocks = Some(d.block_registry());
            crate::item::set_limits(d.items.iter().map(|i| (i.id, i.name.as_str())));
        }
    }

    /// Le menu créatif du jeu, complété des objets créés par les plugins. None s'il n'y en a
    /// pas (le menu relevé part alors tel quel).
    pub(super) fn creative_with_plugin_items(&self, addr: &SocketAddr) -> Option<Vec<u8>> {
        // Le contenu expérimental du jeu n'y figure que si une expérience est activée :
        // sans elle, le jeu l'affiche sans image ni nom
        let trimmed = if self.cfg.experiments.is_empty() {
            self.captured(addr, bedrock::ID_CREATIVE_CONTENT)
                .and_then(|body| {
                    let d = self.data.as_ref()?;
                    bedrock::creative_content_without(&body, &|id, aux| {
                        let Some(name) = i16::try_from(id)
                            .ok()
                            .and_then(|id| d.item_by_id(id))
                            .map(|i| i.name.as_str())
                        else {
                            return false;
                        };
                        experimental_item(name.trim_start_matches("minecraft:"), aux)
                    })
                })
        } else {
            None
        };
        if !crate::item::custom::any() && !crate::block::custom::any() {
            return trimmed;
        }
        // (onglet, groupe, objet, bloc posé) : les blocs d'abord, puis les objets
        let mut entries: Vec<(u8, String, i16, u32)> = Vec::new();
        for (block, id) in crate::block::custom::all() {
            entries.push((
                block.category,
                block.group.clone(),
                crate::block::custom::item_id_of(id),
                block.network_id(),
            ));
        }
        for (item, id) in crate::item::custom::all() {
            entries.push((item.category, item.group.clone(), id, 0));
        }
        // Un contenu sans groupe reçoit un groupe sans nom à lui, comme le fait le jeu pour
        // ses objets isolés ; un groupe nommé montre son premier contenu
        let mut groups: Vec<(u8, String, i16, u32)> = Vec::new();
        let mut items: Vec<(i16, u32, usize)> = Vec::new();
        for (category, group, id, block) in entries.into_iter().filter(|e| e.0 != 0) {
            let found = if group.is_empty() {
                None
            } else {
                groups
                    .iter()
                    .position(|(c, n, _, _)| *c == category && *n == group)
            };
            let index = found.unwrap_or_else(|| {
                groups.push(if group.is_empty() {
                    (category, String::new(), 0, 0)
                } else {
                    (category, group.clone(), id, block)
                });
                groups.len() - 1
            });
            items.push((id, block, index));
        }
        if items.is_empty() {
            return trimmed;
        }
        let body = match trimmed {
            Some(body) => body,
            None => self.captured(addr, bedrock::ID_CREATIVE_CONTENT)?,
        };
        bedrock::creative_content_append(&body, &groups, &items)
    }

    /// Range les objets créés par les plugins parmi les objets connus, avec les composants
    /// qui seront déclarés aux joueurs. Sans effet tant que les données du jeu manquent.
    pub(super) fn register_custom_items(&mut self) {
        self.cell_kinds.borrow_mut().clear();
        let Some(data) = self.data.as_mut() else {
            return;
        };
        for (def, id) in crate::item::custom::all() {
            let components = crate::nbt::write_network(&def.components());
            if data
                .item(&def.name)
                .map(|i| i.id == id && i.components.as_deref() == Some(&components[..]))
                .unwrap_or(false)
            {
                continue;
            }
            Arc::make_mut(data).add_item(crate::data::ItemDef {
                name: def.name.clone(),
                id,
                version: 1,
                components: Some(components),
            });
        }
        // Blocs créés : leur état, leurs propriétés, l'objet qui les pose, et leur
        // déclaration prête pour l'entrée des joueurs dans le monde
        let blocks = crate::block::custom::all();
        for (block, id) in &blocks {
            let (states, item) = (block.states(), crate::block::custom::item_id_of(*id));
            let known = states
                .iter()
                .all(|s| data.block_name(*s) == Some(block.name.as_str()));
            if known
                && data.default_state(&block.name) == Some(states[0])
                && data.item(&block.name).map(|i| i.id) == Some(item)
                && data.hardness(states[0]) == Some(block.hardness)
            {
                continue;
            }
            Arc::make_mut(data).add_block(&block.name, &states, block.props(), item);
        }
        self.custom_blocks = Arc::new(
            blocks
                .iter()
                .map(|(block, id)| {
                    (
                        block.name.clone(),
                        crate::nbt::write_network(&block.definition(*id)),
                    )
                })
                .collect(),
        );
        if !blocks.is_empty() {
            self.plugin_blocks = Some(Arc::new(data.block_names_for_plugins()));
        }
    }

    /// Applique ce que les plugins ont demandé pendant leurs appels.
    pub(super) fn apply_actions(&mut self) {
        let mut modified = false;
        let back = self.realm.clone();
        let actions = self.plugins.take_actions();
        // Un plugin a inscrit une commande ou changé ses arguments : les joueurs connectés
        // reçoivent la nouvelle liste (sinon le jeu proposerait l'ancienne jusqu'à leur retour)
        if self.plugins.take_commands_changed() {
            let online: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.stage == Stage::InGame && c.joined)
                .map(|(a, _)| *a)
                .collect();
            for addr in online {
                self.send_commands(&addr);
            }
        }
        for a in actions {
            // Une action sur un joueur se fait dans son monde ; les blocs et les PNJ des
            // plugins sont ceux du monde principal
            // …sauf si le plugin a visé un autre monde (`server.getWorld(nom)`)
            let (a, target) = match a {
                Action::In(world, inner) => (*inner, Some(world)),
                a => (a, None),
            };
            let go = |s: &mut Self| match &target {
                Some(w) => {
                    let found = s
                        .world_names()
                        .into_iter()
                        .find(|n| n.eq_ignore_ascii_case(w));
                    found.map(|n| s.enter(&n)).unwrap_or(false)
                }
                None => {
                    s.enter_main();
                    true
                }
            };
            let reached = match &a {
                Action::Kick(n, _)
                | Action::PlayerSet(n, _, _)
                | Action::PlayerMessage(n, _)
                | Action::PlayerTeleport(n, ..)
                | Action::PlayerSave(n)
                | Action::PlayerGive(n, _, _)
                | Action::PlayerHand(n, _, _)
                | Action::PlayerCooldown(n, _, _)
                | Action::PlayerSkin(n, _, _)
                | Action::PlayerFx(n, _, _, _) => {
                    self.enter_player(n);
                    true
                }
                Action::SetBlocks(_) => go(self),
                Action::Modify(_, kind, _, _, _)
                    if kind == "spawn-entity"
                        || kind == "shoot"
                        || kind == "tile"
                        || kind == "game"
                        || kind == "schedule"
                        || kind == "drop-item"
                        || kind == "ground-remove"
                        || kind == "lid"
                        || kind == "item-life" =>
                {
                    go(self)
                }
                Action::Modify(_, kind, n, _, _) if kind == "inv" => {
                    self.enter_player(n);
                    true
                }
                // Un formulaire part vers le joueur, dans le monde où il est (sinon il n'est
                // trouvé que s'il se trouve dans le monde où le serveur est entré en dernier)
                Action::Modify(_, kind, _, _, sheet) if kind == "form" => {
                    if let Some((player, _)) = sheet.split_once('\t') {
                        self.enter_player(player);
                    }
                    true
                }
                // Une créature est là où elle est : l'ordre la suit dans son monde
                Action::Modify(plugin, kind, id, _, _) if kind == "mob-act" => {
                    if let Ok(id) = id.parse::<i64>() {
                        let id = if id < 0 {
                            self.tickets
                                .get(&(plugin.clone(), id))
                                .copied()
                                .unwrap_or(id)
                        } else {
                            id
                        };
                        self.enter_mob(id);
                    }
                    true
                }
                Action::Npc(owner, order) => {
                    match order {
                        // Un PNJ replacé dans un autre monde quitte celui où il était
                        NpcOrder::Spawn(name, ..) => {
                            let ok = go(self);
                            if ok {
                                let here = self.realm.clone();
                                if let Some(old) = self.world_of_npc(name).filter(|w| *w != here) {
                                    self.enter(&old);
                                    self.npc_order(owner.clone(), NpcOrder::Remove(name.clone()));
                                    self.enter(&here);
                                }
                            }
                            ok
                        }
                        NpcOrder::Walk(name, ..)
                        | NpcOrder::Teleport(name, ..)
                        | NpcOrder::Look(name, ..)
                        | NpcOrder::Remove(name) => {
                            if let Some(w) = self.world_of_npc(name) {
                                self.enter(&w);
                            }
                            true
                        }
                        NpcOrder::RemoveAll => {
                            let owner = owner.clone();
                            self.each_world(|s| s.npc_order(owner.clone(), NpcOrder::RemoveAll));
                            continue;
                        }
                    }
                }
                _ => true,
            };
            if !reached {
                warn!(
                    "Plugin : le monde « {} » n'est pas ouvert, action ignorée",
                    crate::log::clean(target.as_deref().unwrap_or(""), 64)
                );
                continue;
            }
            match a {
                Action::Modify(plugin, kind, order, name, extra) if kind == "perm" => {
                    self.plugin_perm_action(&plugin, &order, &name, &extra);
                }
                Action::Modify(plugin, kind, order, name, extra) if kind == "ban" => {
                    // extra : « secondes|raison » (secondes à 0 : définitif)
                    let (secs, reason) = extra.split_once('|').unwrap_or(("0", ""));
                    let secs = secs.parse::<u64>().ok().filter(|s| *s > 0);
                    let by = format!("plugin {}", plugin);
                    let result = match order.as_str() {
                        "add" => self.ban(&by, &name, false, secs, reason).map(|_| ()),
                        "add-ip" => self.ban(&by, &name, true, secs, reason).map(|_| ()),
                        "remove" => self.pardon(&name, false).map(|_| ()),
                        "remove-ip" => self.pardon(&name, true).map(|_| ()),
                        _ => Ok(()),
                    };
                    if let Err(e) = result {
                        warn!("Plugin {} : {}", plugin, e);
                    }
                }
                Action::Modify(_, kind, order, name, extra) if kind == "world" => {
                    let mut words = extra.split_whitespace();
                    let result = match order.as_str() {
                        "load" => {
                            // (monde en cours de copie : il s'ouvrira, et l'événement partira, à la fin)
                            let busy = self.world_busy(&name);
                            self.load_realm(&name, words.next(), words.next())
                                .map(|created| {
                                    if !busy {
                                        self.world_event_load(&name, created);
                                    }
                                })
                        }
                        "unload" => self.unload_realm(&name).map(|_| {
                            self.world_event_unload(&name);
                        }),
                        "copy" => self.copy_world(&name, words.next().unwrap_or(""), false),
                        "delete" => self.delete_world(&name),
                        "reset" => self.reset_world(&name, words.next().unwrap_or("")),
                        _ => Ok(()),
                    };
                    if let Err(e) = result {
                        warn!(
                            "Plugin : monde « {} » : {}",
                            crate::log::clean(&name, 64),
                            e
                        );
                    }
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-item" => {
                    // Objet créé par le plugin : gabarit côté serveur, et fiche ajoutée aux
                    // objets connus pour qu'il soit déclaré aux joueurs à leur connexion
                    // (au démarrage, les plugins sont chargés avant les données du jeu : la fiche
                    // attend alors dans la table, et rejoint les objets connus au chargement)
                    let taken = self
                        .data
                        .as_ref()
                        .and_then(|d| d.item(&name))
                        .map(|i| i.id < crate::item::custom::FIRST_ID)
                        .unwrap_or(false);
                    let made = if taken {
                        Err("ce nom est déjà celui d'un objet du jeu".to_string())
                    } else {
                        crate::item::custom::CustomDef::parse(&name, &sheet)
                            .and_then(crate::item::custom::define)
                    };
                    match made {
                        Ok(_) => {
                            let icon = sheet
                                .lines()
                                .find_map(|l| l.strip_prefix("icon\t"))
                                .unwrap_or("");
                            if crate::item::custom::icon_advice(icon) {
                                warn!("[{}] {} : l'image « {} » risque de ne pas s'afficher (les outils et armures du jeu n'ont pas d'image à leur nom) ; fournissez la vôtre par un pack de ressources, voir docs/PACKS.md", plugin, name, icon);
                            }
                            self.register_custom_items();
                            modified = true;
                            if self.clients.values().any(|c| c.joined) {
                                warn!("[{}] {} créé alors que des joueurs sont en jeu : ils ne le verront qu'à leur prochaine connexion", plugin, name);
                            }
                        }
                        Err(why) => {
                            warn!("[{}] server.items.create(\"{}\") : {}", plugin, name, why)
                        }
                    }
                }
                Action::Modify(plugin, kind, name, key, value) if kind == "inv" => {
                    self.plugin_inv_action(&plugin, &name, &key, &value)
                }
                Action::Modify(plugin, kind, at, key, value) if kind == "tile" => {
                    self.plugin_tile_action(&plugin, &at, &key, &value)
                }
                Action::Modify(plugin, kind, key, _, value) if kind == "game" => {
                    self.plugin_game_action(&plugin, &key, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "enchant" => {
                    let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                    let ok = match op.as_str() {
                        "register" => {
                            let (display, max) = value.split_once('\t').unwrap_or((&value, "1"));
                            crate::item::enchant::register_custom(
                                &short,
                                if display.is_empty() { &short } else { display },
                                max.parse().unwrap_or(1),
                            )
                            .is_some()
                        }
                        "disable" => crate::item::enchant::set_disabled(&short, true),
                        "enable" => crate::item::enchant::set_disabled(&short, false),
                        _ => true,
                    };
                    if !ok {
                        warn!("[{}] server.enchantments.{} : « {} » refusé (enchantement du jeu, inconnu, ou plus de place)", plugin, op, name);
                    }
                }
                Action::Modify(plugin, kind, job, op, value) if kind == "trade" => {
                    self.plugin_trade_action(&plugin, &job, &op, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "trim" => {
                    let (item, color) = value.split_once('\t').unwrap_or((&value, "f"));
                    let ok = match op.as_str() {
                        "pattern" => crate::item::trim::plugin::add_pattern(&name, item),
                        "material" => crate::item::trim::plugin::add_material(&name, item, color),
                        _ => true,
                    };
                    if !ok {
                        warn!("[{}] server.trims : « {} » refusé (nom du jeu, ou plus de place : 13 motifs et 20 matières de plugins au plus)", plugin, name);
                    }
                }
                Action::Modify(plugin, kind, name, _, value) if kind == "playerprop" => {
                    let (min, max) = value.split_once('\t').unwrap_or(("0", "0"));
                    let (min, max) = (min.parse().unwrap_or(0), max.parse().unwrap_or(0));
                    if !crate::player::properties::define(&name, min, max) {
                        warn!("[{}] server.playerProperties.define : « {} » refusée (nom « monplugin:nom », bornes, ou plus de place : 32 au plus)", plugin, name);
                    }
                }
                Action::Modify(plugin, kind, name, _, value)
                    if matches!(kind.as_str(), "camera" | "camera-preset" | "camera-spline") =>
                {
                    self.plugin_camera_action(&plugin, &kind, &name, &value)
                }
                Action::Modify(plugin, kind, id, op, value) if kind == "map" => {
                    self.plugin_map_action(&plugin, &id, &op, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "loot" => {
                    self.plugin_loot_action(&plugin, &name, &op, &value)
                }
                Action::Modify(plugin, kind, id, op, value) if kind == "recipe" => {
                    self.plugin_recipe_action(&plugin, &id, &op, &value)
                }
                Action::Modify(_, kind, name, _, value) if kind == "block-behaviour" => {
                    let mut b = crate::block::custom::Behaviour::default();
                    for word in value.split_whitespace() {
                        match word.split_once('=') {
                            Some(("power", n)) => b.power = n.parse::<u8>().unwrap_or(0).min(15),
                            Some(("redstone", v)) => b.redstone = v == "1",
                            Some(("random", v)) => b.random_tick = v == "1",
                            _ => {}
                        }
                    }
                    crate::block::custom::set_behaviour(&name, b);
                }
                // monde:setLidOpen : couvercle tenu ouvert (ou refermé)
                Action::Modify(_, kind, at, _, open) if kind == "lid" => {
                    let v: Vec<i32> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
                    if let &[x, y, z] = &v[..] {
                        self.hold_lid((x, y, z), open == "1");
                    }
                }
                // monde:setItemLifetime : durée de vie des objets au sol (0 : jamais)
                Action::Modify(_, kind, _, _, ticks) if kind == "item-life" => {
                    self.item_lifetime = ticks.parse::<u64>().unwrap_or(ITEM_LIFETIME);
                }
                // monde:dropItem : un objet tombe au sol
                Action::Modify(plugin, kind, at, delay, value) if kind == "drop-item" => {
                    let v: Vec<f32> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
                    let (count, sheet) = value.split_once('\t').unwrap_or(("0", ""));
                    let count = count.parse::<u8>().unwrap_or(0).min(64);
                    // « délai numéro » : le numéro de suivi de l'objet rendu au plugin
                    let (delay, ticket) = delay.split_once(' ').unwrap_or((&delay, "0"));
                    let ticket = ticket.parse::<i64>().unwrap_or(0);
                    let delay = delay.parse::<u64>().unwrap_or(10).min(20 * 60);
                    match (&v[..], self.plugin_stack(sheet, count)) {
                        (&[x, y, z, vx, vy, vz], Some(stack))
                            if v.iter().all(|n| n.is_finite()) =>
                        {
                            let clamp = |n: f32| n.clamp(-4.0, 4.0);
                            let id = self.next_id;
                            let dropped = self.drop_stack(
                                (x, y, z),
                                (clamp(vx), clamp(vy), clamp(vz)),
                                stack,
                                delay,
                            );
                            if dropped && ticket > 0 {
                                if let Some(g) = self.ground.get_mut(&id) {
                                    g.owner = Some((Arc::from(plugin.as_str()), ticket));
                                }
                            }
                        }
                        _ => warn!(
                            "[{}] monde:dropItem : objet inconnu « {} »",
                            plugin,
                            crate::log::clean(sheet.split('\t').next().unwrap_or(""), 64)
                        ),
                    }
                }
                // Retire un objet au sol : « #identifiant » (monde:getDroppedItems) ou le numéro
                // de suivi d'un objet lâché par ce plugin
                Action::Modify(plugin, kind, which, _, _) if kind == "ground-remove" => {
                    let id = match which.strip_prefix('#') {
                        Some(n) => n.parse::<i64>().ok(),
                        None => which.parse::<i64>().ok().and_then(|t| {
                            self.ground.iter().find_map(|(id, g)| match &g.owner {
                                Some((p, n)) if **p == *plugin && *n == t => Some(*id),
                                _ => None,
                            })
                        }),
                    };
                    if let Some(id) = id {
                        self.remove_ground_item(id, None);
                    }
                }
                Action::Modify(plugin, kind, at, _, ticks) if kind == "schedule" => {
                    let v: Vec<i32> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
                    let ticks = ticks.parse::<u64>().unwrap_or(1).clamp(1, 20 * 3600);
                    let queued: usize = self.block_updates.values().map(|v| v.len()).sum();
                    if let (&[x, y, z], true) = (&v[..], queued < 65_536) {
                        self.block_updates
                            .entry(self.tick + ticks)
                            .or_default()
                            .push((self.realm.clone(), (x, y, z)));
                    } else {
                        warn!(
                            "[{}] scheduleBlockUpdate : trop de mises à jour en attente",
                            plugin
                        );
                    }
                }
                Action::Modify(plugin, kind, name, key, sheet) if kind == "menu" => {
                    self.menu_action(&plugin, &name, &key, &sheet)
                }
                // Un plugin parle aux autres : tous ceux qui écoutent PluginMessageEvent le reçoivent
                Action::Modify(plugin, kind, channel, _, data) if kind == "plugin-message" => {
                    self.fire(
                        "PluginMessageEvent",
                        vec![
                            ("sender", Json::Str(plugin)),
                            ("channel", Json::Str(channel)),
                            ("data", Json::Str(data)),
                        ],
                    );
                }
                // Apparence d'un PNJ : server.setNpcSkin(nom, skin)
                Action::Modify(plugin, kind, name, slim, path) if kind == "npc-skin" => {
                    let refused = self.plugin_skins_refused;
                    let Some(n) = self
                        .npcs
                        .get_mut(&name.to_lowercase())
                        .filter(|n| n.owner == plugin)
                    else {
                        warn!(
                            "[{}] server.setNpcSkin : pas de PNJ « {} » à ce plugin",
                            plugin, name
                        );
                        continue;
                    };
                    let next = match path.is_empty() {
                        true => None,
                        false if refused => continue,
                        false => {
                            match crate::player::Skin::standard().with_files(&path, slim == "1") {
                                Ok(skin) => Some(Arc::new(skin)),
                                Err(why) => {
                                    warn!("[{}] server.setNpcSkin(\"{}\") : {}", plugin, name, why);
                                    continue;
                                }
                            }
                        }
                    };
                    let id = n.id;
                    if n.skin != next {
                        self.plugin_skins_shown |= next.is_some();
                        n.skin = next;
                        self.show_again(id);
                    }
                }
                // Un plugin lance une commande, comme depuis la console
                Action::Modify(plugin, kind, line, _, _) if kind == "command" => {
                    let line: String = line.chars().filter(|c| !c.is_control()).take(256).collect();
                    info!("[{}] lance la commande : {}", plugin, line);
                    self.command(&line);
                }
                Action::Modify(plugin, kind, name, key, sheet) if kind == "form" => {
                    self.form_action(&plugin, &name, &key, &sheet)
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-entity" => {
                    let made = crate::entity::custom::CustomEntity::parse(&name, &sheet).and_then(|def| {
                        if mobs::species_known(&def.looks) {
                            crate::entity::custom::define(def)
                        } else {
                            Err(format!("Basalt ne sait pas encore faire vivre « {} » ; créatures possibles : {}", def.looks, mobs::species_names().join(", ")))
                        }
                    });
                    if let Err(why) = made {
                        warn!(
                            "[{}] server.entities.create(\"{}\") : {}",
                            plugin, name, why
                        );
                    }
                }
                Action::Modify(plugin, kind, id, verb, value) if kind == "mob-act" => {
                    let done = match id.parse::<i64>() {
                        Ok(id) if id < 0 => {
                            match self.tickets.get(&(plugin.clone(), id)).copied() {
                                Some(real) => self.mob_order(real, &verb, &value),
                                None => Err("cette créature n'est pas apparue".to_string()),
                            }
                        }
                        Ok(id) => self.mob_order(id, &verb, &value),
                        Err(_) => Err("créature invalide".to_string()),
                    };
                    if let Err(why) = done {
                        warn!("[{}] créature : {}", plugin, why);
                    }
                }
                Action::Modify(plugin, kind, name, _, shot) if kind == "shoot" => {
                    // x y z, direction (vx vy vz), vitesse, dégâts, gravité, explosion
                    let v: Vec<f32> = shot
                        .split('\t')
                        .filter_map(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .collect();
                    let done = match v[..] {
                        [x, y, z, dx, dy, dz, speed, damage, gravity, power] => {
                            let d = (dx * dx + dy * dy + dz * dz).sqrt();
                            let name_ok = !name.is_empty()
                                && name.len() <= 64
                                && name.bytes().all(|b| {
                                    b.is_ascii_lowercase()
                                        || b.is_ascii_digit()
                                        || b == b'_'
                                        || b == b':'
                                });
                            if d < 1.0e-4 {
                                Err("direction nulle".to_string())
                            } else if !name_ok {
                                Err("nom de projectile invalide".to_string())
                            } else {
                                let speed = speed.clamp(0.05, 4.0);
                                let cause: &'static str = "un projectile";
                                self.shoot(
                                    &name,
                                    (x, y, z),
                                    (dx / d * speed, dy / d * speed, dz / d * speed),
                                    damage.clamp(0.0, 1000.0),
                                    gravity.clamp(0.0, 1.0),
                                    power.clamp(0.0, 8.0),
                                    None,
                                    cause,
                                )
                                .map(|_| ())
                                .ok_or_else(|| "trop de projectiles en vol".to_string())
                            }
                        }
                        _ => Err("position ou direction invalide".to_string()),
                    };
                    if let Err(why) = done {
                        warn!("[{}] server.entities.shoot(\"{}\") : {}", plugin, name, why);
                    }
                }
                Action::Modify(plugin, kind, name, ticket, place) if kind == "spawn-entity" => {
                    let at: Vec<f32> = place
                        .split('\t')
                        .filter_map(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .collect();
                    self.last_summoned = None;
                    let done = match at[..] {
                        [x, y, z] => self.summon_mob(&name, (x, y, z), false, false),
                        _ => Err("position invalide".to_string()),
                    };
                    // La créature que `spawn` a rendue au plugin prend son identifiant
                    if let (Ok(ticket), Some(id)) = (
                        ticket.parse::<i64>(),
                        self.last_summoned.filter(|id| self.mobs.contains_key(id)),
                    ) {
                        if self.tickets.len() >= 4096 {
                            let alive: HashSet<i64> = self
                                .mobs
                                .keys()
                                .copied()
                                .chain(self.realms_mob_ids())
                                .collect();
                            self.tickets.retain(|_, id| alive.contains(id));
                        }
                        if ticket < 0 && self.tickets.len() < 65536 {
                            self.tickets.insert((plugin.clone(), ticket), id);
                        }
                    }
                    if let Err(why) = done {
                        warn!("[{}] server.entities.spawn(\"{}\") : {}", plugin, name, why);
                    }
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-block" => {
                    let taken = self
                        .data
                        .as_ref()
                        .map(|d| {
                            d.default_state(&name).is_some()
                                && !crate::block::custom::all()
                                    .iter()
                                    .any(|(b, _)| b.name == name)
                        })
                        .unwrap_or(false);
                    let made = if taken {
                        Err("ce nom est déjà celui d'un bloc du jeu".to_string())
                    } else {
                        crate::block::custom::CustomBlock::parse(&name, &sheet)
                            .and_then(crate::block::custom::define)
                    };
                    match made {
                        Ok(_) => {
                            self.register_custom_items();
                            modified = true;
                            if self.clients.values().any(|c| c.joined) {
                                warn!("[{}] {} créé alors que des joueurs sont en jeu : ils ne le verront qu'à leur prochaine connexion", plugin, name);
                            }
                        }
                        Err(why) => {
                            warn!("[{}] server.blocks.create(\"{}\") : {}", plugin, name, why)
                        }
                    }
                }
                Action::Modify(plugin, kind, name, key, value) => {
                    // Le nom doit désigner quelque chose du jeu : une faute de frappe se voit
                    let full = if name.contains(':') {
                        name.clone()
                    } else {
                        format!("minecraft:{}", name)
                    };
                    let known = match (kind.as_str(), &self.data) {
                        ("item", Some(d)) => d.item(&full).is_some(),
                        ("block", Some(_)) => {
                            self.blocks
                                .as_ref()
                                .map(|b| b.get(&full).is_some())
                                .unwrap_or(true)
                                || crate::block::custom::all()
                                    .iter()
                                    .any(|(b, _)| b.name == full)
                        }
                        _ => true,
                    };
                    let done = match (known, kind.as_str()) {
                        (false, "item") => Err(format!("objet inconnu « {} »", name)),
                        (false, _) => Err(format!("bloc inconnu « {} »", name)),
                        (true, "item") => crate::item::overrides::set(&name, &key, &value),
                        (true, _) => crate::block::overrides::set(&name, &key, &value),
                    };
                    match done {
                        Ok(()) => modified = true,
                        Err(why) => warn!(
                            "[{}] {}.modify : {}",
                            plugin,
                            if kind == "item" {
                                "server.items"
                            } else {
                                "server.blocks"
                            },
                            why
                        ),
                    }
                }
                Action::SetMotd(m) => {
                    self.motd = crate::log::clean(&m, 64);
                    self.update_pong();
                }
                Action::Kick(name, reason) => {
                    let addr = self
                        .clients
                        .iter()
                        .find(|(_, c)| c.name.as_deref() == Some(name.as_str()))
                        .map(|(a, _)| *a);
                    if let Some(a) = addr {
                        info!("{} est expulsé : {}", name, crate::log::clean(&reason, 200));
                        self.kick(&a, &reason);
                    }
                }
                Action::Stop => self.running = false,
                Action::PlayerSet(name, key, value) => {
                    let addr = match self.addr_of(&name) {
                        Some(a) => a,
                        None => continue,
                    };
                    if let ("menu", LVal::Str(id)) = (key.as_str(), &value) {
                        self.open_menu(&addr, id);
                        continue;
                    }
                    if let ("world", LVal::Str(world)) = (key.as_str(), &value) {
                        if !self.move_player(&addr, world, None) {
                            warn!("Plugin : {} ne peut pas aller dans le monde « {} » (il n'est pas ouvert)", name, crate::log::clean(world, 64));
                        }
                        continue;
                    }
                    // joueur:damage(n) : un coup comme un autre (armure, effets, écouteurs)
                    if let ("damage", LVal::Num(amount)) = (key.as_str(), &value) {
                        if amount.is_finite() && *amount > 0.0 {
                            self.hurt(&addr, (*amount).min(1.0e6) as f32, Cause::Plugin);
                        }
                        continue;
                    }
                    if let ("op", LVal::Bool(b)) = (key.as_str(), &value) {
                        self.set_op(&name, *b);
                        continue;
                    }
                    if let ("gamemode", LVal::Num(v)) = (key.as_str(), &value) {
                        self.set_gamemode(&addr, GameMode::from_save_id(*v as i32));
                        continue;
                    }
                    if let ("offhand_placing", LVal::Bool(b)) = (key.as_str(), &value) {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.offhand_placing = *b;
                        }
                        continue;
                    }
                    if let ("allow_flight", LVal::Bool(b)) = (key.as_str(), &value) {
                        self.set_allow_flight(&addr, *b);
                        continue;
                    }
                    // joueur:setProperty : une propriété déclarée par server.playerProperties
                    if let (Some(prop), LVal::Num(v)) = (key.strip_prefix("prop:"), &value) {
                        match crate::player::properties::resolve(prop, *v) {
                            Some((index, value)) => self.player_property_changed(&addr, index, value),
                            None => warn!(
                                "[plugin] joueur:setProperty : propriété « {} » non déclarée (server.playerProperties.define)",
                                crate::log::clean(prop, 64)
                            ),
                        }
                        continue;
                    }
                    // Effet : « nom<TAB>niveau<TAB>secondes » ; zéro seconde le retire, « clear » les retire tous
                    if let ("effect", LVal::Str(sheet)) = (key.as_str(), &value) {
                        let parts: Vec<&str> = sheet.split('\t').collect();
                        let (level, seconds) = (
                            parts
                                .get(1)
                                .and_then(|v| v.parse::<f64>().ok())
                                .unwrap_or(0.0),
                            parts
                                .get(2)
                                .and_then(|v| v.parse::<f64>().ok())
                                .unwrap_or(0.0),
                        );
                        match (
                            parts.first().copied(),
                            parts.first().and_then(|w| effects::effect_id(w)),
                        ) {
                            (Some("clear"), _) => {
                                self.clear_effects(&addr, None);
                            }
                            (_, Some(effect)) if seconds * 20.0 >= 1.0 => self.give_effect(
                                &addr,
                                effect,
                                level.clamp(0.0, 255.0) as i32,
                                (seconds * 20.0).min(1.0e9) as u64,
                                true,
                            ),
                            (_, Some(effect)) => {
                                self.clear_effects(&addr, Some(effect));
                            }
                            (other, None) => warn!(
                                "[plugin] effet inconnu : {}",
                                crate::log::clean(other.unwrap_or(""), 64)
                            ),
                        }
                        continue;
                    }
                    let mut attributes = false;
                    let mut tag = None;
                    if let Some(d) = self.clients.get_mut(&addr).and_then(|c| c.data.as_mut()) {
                        match (key.as_str(), &value) {
                            (k, v) if k.starts_with("perm:") => {
                                let node = k[5..].to_string();
                                if crate::permission::groups::valid_node(&node) {
                                    d.permissions.retain(|(n, _)| *n != node);
                                    if let (LVal::Bool(b), true) = (v, d.permissions.len() < 256) {
                                        d.permissions.push((node, *b));
                                    }
                                }
                                // (ses commandes changent peut-être)
                                self.rights_changed(&name);
                                continue;
                            }
                            ("display", LVal::Str(s)) => d.display_name = clean_text(s, 64),
                            ("tag", LVal::Str(s)) => {
                                d.name_tag =
                                    crate::entity::clean_tag(s, crate::entity::NAME_TAG_MAX);
                                tag = Some(d.name_tag.clone());
                            }
                            ("health", LVal::Num(v)) => d.health = *v as f32,
                            ("max_health", LVal::Num(v)) => d.max_health = *v as f32,
                            ("food", LVal::Num(v)) => d.food = *v as f32,
                            ("xp_level", LVal::Num(v)) => {
                                d.xp_level = v.clamp(0.0, 24_791.0) as i32
                            }
                            ("xp_progress", LVal::Num(v)) => d.xp_progress = *v as f32,
                            _ => continue,
                        }
                        d.sanitize();
                        attributes = key != "display" && key != "tag";
                    }
                    // joueur:setNameTag : ceux qui le voient déjà reçoivent le nouveau texte
                    if let Some(text) = tag {
                        self.name_tag_changed(&addr, &text);
                    }
                    if attributes {
                        self.sync_attributes(&addr);
                        // Vie mise à zéro par un plugin : le joueur meurt
                        let dead = self
                            .clients
                            .get(&addr)
                            .and_then(|c| c.data.as_ref())
                            .map(|d| d.is_dead())
                            .unwrap_or(false);
                        if dead {
                            self.die(&addr, Cause::Plugin);
                        }
                    }
                }
                Action::PlayerMessage(name, text) => {
                    if let Some(addr) = self.addr_of(&name) {
                        let text: String = text
                            .chars()
                            .filter(|c| !c.is_control() || *c == '\n')
                            .take(512)
                            .collect();
                        self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                    }
                }
                Action::PlayerTeleport(name, x, y, z, look) => {
                    if let Some(addr) = self.addr_of(&name) {
                        if let (Some((yaw, pitch)), Some(c)) = (look, self.clients.get_mut(&addr)) {
                            c.yaw = yaw;
                            c.head_yaw = yaw;
                            c.pitch = pitch;
                        }
                        self.teleport(&addr, (x, y, z));
                    }
                }
                Action::SetBlocks(list) => self.set_blocks_from_plugin(list),
                // (déjà déballée plus haut : un monde visé n'en contient pas un autre)
                Action::In(_, _) => {}
                Action::Npc(owner, order) => self.npc_order(owner, order),
                Action::PlayerGive(name, item, count) => {
                    let ench = Self::plugin_ench(&item);
                    let (item, label) = Self::plugin_item(&item);
                    if let (Some(addr), Some(id)) = (self.addr_of(&name), self.item_id(item)) {
                        if label == 0 && ench.is_empty() {
                            self.add_item(&addr, id, count);
                        } else {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.inv_touched = true;
                                c.inv.add_kind(
                                    inventory::ItemStack {
                                        label,
                                        ench,
                                        ..inventory::ItemStack::new(id, 0, 0)
                                    },
                                    count as u32,
                                );
                            }
                            self.send_inventory(&addr);
                        }
                    }
                }
                Action::PlayerCooldown(name, category, ticks) => {
                    if let Some(addr) = self.addr_of(&name) {
                        if !self
                            .refused_extras
                            .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
                        {
                            self.send(
                                &addr,
                                bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                                &bedrock::item_cooldown(&category, ticks),
                            );
                        }
                    }
                }
                Action::PlayerHand(name, item, count) => {
                    if let Some(addr) = self.addr_of(&name) {
                        // (un objet inconnu laisse la main telle quelle ; vide : la main se vide)
                        let ench = Self::plugin_ench(&item);
                        let (item, label) = Self::plugin_item(&item);
                        let id = if item.is_empty() {
                            Some(0)
                        } else {
                            self.item_id(item)
                        };
                        if let (Some(id), Some(c)) = (id, self.clients.get_mut(&addr)) {
                            c.inv.set_held(id, count);
                            if id != 0 && count > 0 {
                                let slot = (c.inv.selected as usize).min(8);
                                c.inv.main.slots[slot].label = label;
                                c.inv.main.slots[slot].ench = ench;
                            }
                            c.inv_touched = true;
                            self.send_inventory(&addr);
                            self.show_held(&addr);
                        }
                    }
                }
                Action::PlayerFx(name, kind, text, n) => {
                    if let Some(addr) = self.addr_of(&name) {
                        self.player_fx(&addr, &kind, &text, &n);
                    }
                }
                Action::PlayerSkin(name, image, slim) => {
                    if let Some(addr) = self.addr_of(&name) {
                        self.player_look(&addr, Look::Image(image, slim));
                    }
                }
                Action::PlayerSave(name) => {
                    if let Some(c) = self.addr_of(&name).and_then(|a| self.clients.get(&a)) {
                        self.store_player(c);
                    }
                }
            }
        }
        self.show_changed_looks();
        self.enter(&back);
        if modified {
            self.refresh_templates();
        }
    }

    /// Après une édition en volume : les joueurs reçoivent les blocs changés (voir
    /// `refresh_after_edit`).
    /// Blocs posés par un plugin (`world:setBlock`, `world:setBlocks`). Les états inconnus du
    /// jeu sont ignorés.
    pub(super) fn set_blocks_from_plugin(&mut self, list: Vec<(i32, i32, i32, u32)>) {
        let mut outcome = Outcome::default();
        let mut linked: Vec<(i32, i32, i32)> = Vec::new();
        let mut placed: Vec<(i32, i32, i32)> = Vec::new();
        let mut chunks: HashSet<(i32, i32)> = HashSet::new();
        for (x, y, z, state) in list {
            let known = self
                .data
                .as_ref()
                .map(|d| d.block_name(state).is_some())
                .unwrap_or(false);
            if !known || self.world.get(x, y, z) == state || !self.world.set(x, y, z, state) {
                continue;
            }
            // (un feu posé par un plugin ou par l'API brûle comme un autre)
            if self.is_fire(state) {
                self.fires.insert((x, y, z));
            }
            outcome.changed += 1;
            placed.push((x, y, z));
            if outcome.changed <= 4096 {
                linked.push((x, y, z));
            }
            chunks.insert((x >> 4, z >> 4));
            if outcome.blocks.len() <= EDIT_BY_SUB_CHUNK {
                outcome.blocks.push(((x, y, z), state));
            }
        }
        if outcome.changed == 0 {
            return;
        }
        // (barrières, murets, vitres et escaliers posés ou voisins se relient)
        for (p, state) in self.settle_area(&placed) {
            chunks.insert((p.0 >> 4, p.2 >> 4));
            outcome.blocks.push((p, state));
        }
        if outcome.changed > EDIT_BY_SUB_CHUNK || outcome.blocks.len() > EDIT_BY_SUB_CHUNK {
            outcome.blocks.clear();
        }
        outcome.chunks = chunks.into_iter().collect();
        self.refresh_after_edit(&outcome);
        for p in linked {
            // (de l'eau ou de la lave posée par un plugin coule, comme avec /setblock)
            self.liquid_neighbours(p);
        }
    }

    /// Après une édition de plugin : envoie les blocs changés, un par un s'ils sont peu
    /// nombreux, sinon un paquet par sous-chunk touché ; ou les chunks entiers s'ils sont très
    /// nombreux (`blocks` vide). Les deux premiers partent tout de suite ; les chunks entiers
    /// passent par la file d'envoi de chaque joueur et peuvent arriver plusieurs ticks après.
    pub(super) fn refresh_after_edit(&mut self, outcome: &Outcome) {
        if !outcome.blocks.is_empty() && outcome.blocks.len() <= EDIT_ONE_BY_ONE {
            for ((x, y, z), block) in &outcome.blocks {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(*x, *y, *z, *block),
                    None,
                );
            }
        } else if !outcome.blocks.is_empty() {
            // (regroupés par sous-chunk, dans l'ordre où ils ont changé)
            let mut subs: Vec<((i32, i32, i32), Vec<((i32, i32, i32), u32)>)> = Vec::new();
            let mut index: HashMap<(i32, i32, i32), usize> = HashMap::new();
            for (p, block) in &outcome.blocks {
                let sub = (p.0 >> 4, p.1 >> 4, p.2 >> 4);
                let i = *index.entry(sub).or_insert_with(|| {
                    subs.push((sub, Vec::new()));
                    subs.len() - 1
                });
                subs[i].1.push((*p, *block));
            }
            for (sub, blocks) in subs {
                self.broadcast(
                    bedrock::ID_UPDATE_SUB_CHUNK_BLOCKS,
                    &bedrock::update_sub_chunk_blocks(sub, &blocks),
                    None,
                );
            }
        } else {
            for c in self.clients.values_mut() {
                for chunk in &outcome.chunks {
                    if c.loaded.contains(chunk) && !c.queue.contains(chunk) {
                        c.queue.push_back(*chunk);
                    }
                }
            }
        }
        // Les coffres et fours dont le bloc a disparu perdent leurs données
        if !self.world.tiles.is_empty() {
            let world = &self.world;
            let (data, blocks) = (&self.data, &self.blocks);
            let still_there = |pos: (i32, i32, i32)| {
                let state = world.get(pos.0, pos.1, pos.2);
                match (data, blocks) {
                    (Some(d), Some(b)) => d
                        .block_name(state)
                        .and_then(|n| b.get(n))
                        .map(|b| b.tile().is_some())
                        .unwrap_or(false),
                    _ => true,
                }
            };
            let doomed: Vec<(i32, i32, i32)> = self
                .world
                .tiles
                .positions()
                .into_iter()
                .filter(|p| !still_there(*p))
                .collect();
            for pos in doomed {
                self.unpair_chest(pos);
                self.world.tiles.remove(pos);
            }
        }
    }

    /// Événement à la PocketMine (écouteurs des plugins, voir docs/PLUGINS.md). Renvoie l'état
    /// final, ou None si aucun plugin n'écoute cet événement (rien n'est alors calculé).
    pub(super) fn fire(&mut self, event: &str, fields: Vec<(&str, Json)>) -> Option<Json> {
        if !self.plugins.listens(event) {
            return None;
        }
        let _t = timings::scope_with(|| format!("Plugins — {}", event));
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        let state = Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        );
        let out = self.plugins.fire(event, &state);
        self.apply_actions();
        out
    }

    /// Comme `fire`, mais une réponse en retard des plugins arrive plus tard au lieu d'être
    /// perdue (voir `PluginHost::fire_or_later`) ; le serveur la reprend dans `finish_late_events`.
    pub(super) fn fire_or_later(
        &mut self,
        event: &str,
        fields: Vec<(&str, Json)>,
    ) -> crate::plugin::host::Fired {
        if !self.plugins.listens(event) {
            return crate::plugin::host::Fired::Unheard;
        }
        let _t = timings::scope_with(|| format!("Plugins — {}", event));
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        let state = Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        );
        let out = self.plugins.fire_or_later(event, &state);
        self.apply_actions();
        out
    }

    /// Événements finis en retard par les plugins (chaque tick) : un message de chat part
    /// seulement maintenant, avec la mise en forme ou l'annulation qu'ils ont choisie. Au bout
    /// de 10 s sans réponse (fil des plugins bloqué), le message part tel quel. Un coffre (ou
    /// tout autre bloc à écran) ne s'ouvre que si les plugins n'ont pas annulé l'ouverture ;
    /// sans réponse au bout de 10 s, la demande est abandonnée.
    pub(super) fn finish_late_events(&mut self) {
        for (id, out) in self.plugins.take_later() {
            if let Some((name, message, _)) = self.late_chats.remove(&id) {
                self.finish_chat(&name, &message, out);
            } else if let Some(open) = self.late_opens.remove(&id) {
                if !cancelled(&out) {
                    let realm = open.realm.clone();
                    self.with_world(&realm, |s| s.resume_open(open));
                }
            }
        }
        self.late_opens
            .retain(|_, o| o.since.elapsed() <= Duration::from_secs(10));
        let stale: Vec<u64> = self
            .late_chats
            .iter()
            .filter(|(_, (_, _, since))| since.elapsed() > Duration::from_secs(10))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some((name, message, _)) = self.late_chats.remove(&id) {
                warn!(
                    "Les plugins n'ont pas répondu au message de chat de {} : envoyé sans eux",
                    name
                );
                self.finish_chat(&name, &message, None);
            }
        }
    }

    /// Objet tel que les écouteurs le voient : { name, count }.
    pub(super) fn item_json(&self, id: i16, count: u8) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(id))
            .map(|i| i.name.clone())
            .unwrap_or_default();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("count".into(), Json::Num(count as f64)),
        ])
    }

    /// Une pile d'objets telle que les écouteurs la voient : { name, count, customName, lore }.
    /// `customName` est le nom propre à l'objet (renommé à l'enclume, nommé par un plugin),
    /// vide s'il n'en a pas ; `lore`, ses lignes de description.
    pub(super) fn stack_json(&self, stack: &inventory::ItemStack, count: u8) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(stack.id))
            .map(|i| i.name.clone())
            .unwrap_or_default();
        let (custom, lore) = crate::item::label::get(stack.label).unwrap_or_default();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("count".into(), Json::Num(count as f64)),
            ("customName".into(), Json::Str(custom)),
            (
                "lore".into(),
                Json::Arr(lore.into_iter().map(Json::Str).collect()),
            ),
        ])
    }

    /// Bloc tel que les écouteurs le voient : { name, x, y, z }.
    pub(super) fn block_json(&self, state: u32, pos: (i32, i32, i32)) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .unwrap_or("")
            .to_string();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("x".into(), Json::Num(pos.0 as f64)),
            ("y".into(), Json::Num(pos.1 as f64)),
            ("z".into(), Json::Num(pos.2 as f64)),
            ("world".into(), Json::Str(self.realm.clone())),
        ])
    }

    /// Pseudo d'un joueur, pour les écouteurs.
    pub(super) fn name_json(&self, addr: &SocketAddr) -> Json {
        Json::Str(
            self.clients
                .get(addr)
                .and_then(|c| c.name.clone())
                .unwrap_or_default(),
        )
    }

    /// PlayerInteractEvent (clic droit sur un bloc) : vrai si un écouteur l'annule.
    pub(super) fn interact_cancelled(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        // Un spectateur n'ouvre ni porte ni coffre ; un mort (écran de réapparition) non plus
        if self
            .clients
            .get(addr)
            .map(|c| c.mode.is_spectator() || c.dead.is_some() || !c.joined)
            .unwrap_or(true)
        {
            return true;
        }
        if !self.plugins.listens("PlayerInteractEvent") {
            return false;
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let fields = vec![
            ("player", self.name_json(addr)),
            ("block", self.block_json(state, pos)),
            ("action", Json::Num(1.0)),
        ];
        let out = self.fire("PlayerInteractEvent", fields);
        cancelled(&out)
    }

    /// Un plugin refuse-t-il que le joueur utilise l'objet qu'il tient (clic dans le vide) ?
    pub(super) fn item_use_cancelled(&mut self, addr: &SocketAddr) -> bool {
        if !self.plugins.listens("PlayerItemUseEvent") {
            return false;
        }
        let held = match self.clients.get(addr).map(|c| c.inv.held()) {
            Some(h) if !h.is_empty() => h,
            _ => return false,
        };
        let item = self.stack_json(&held, held.count);
        let out = self.fire(
            "PlayerItemUseEvent",
            vec![("player", self.name_json(addr)), ("item", item)],
        );
        cancelled(&out)
    }

    /// Événement simple vers les plugins (server.on) ; renvoie leurs réponses.
    pub(super) fn emit(&mut self, event: &str, args: &[LVal]) -> Vec<LVal> {
        // Personne n'écoute : rien à préparer (l'état du serveur à transmettre coûte à lui
        // seul un parcours de tous les joueurs)
        if !self.plugins.hears(event) {
            return Vec::new();
        }
        let _t = timings::scope_with(|| format!("Plugins — événement {}", event));
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        let res = self.plugins.dispatch(event, args);
        self.apply_actions();
        res
    }

    /// L'objet qu'un plugin donne : « objet » ou « objet<TAB>nom<TAB>lignes » (voir
    /// `Player:give` dans sandbox.lua). Renvoie le nom de l'objet et son étiquette.
    pub(super) fn plugin_item(sheet: &str) -> (&str, u32) {
        let mut parts = sheet.splitn(4, '\t');
        let item = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let lore: Vec<String> = parts
            .next()
            .unwrap_or("")
            .split('\u{1f}')
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect();
        (item, crate::item::label::intern(name, &lore))
    }

    /// Les enchantements qu'un plugin donne à un objet : quatrième champ de sa fiche,
    /// « sharpness=3,unbreaking=1 » (noms du jeu ; un nom inconnu est ignoré, le niveau est
    /// ramené entre 1 et 31).
    pub(super) fn plugin_ench(sheet: &str) -> crate::item::Ench {
        crate::item::enchant::parse_list(sheet.split('\t').nth(3).unwrap_or(""))
    }
}
