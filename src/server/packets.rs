//! Lecture des paquets du jeu (`on_packet`) et des événements réseau (`on_event`) : c'est
//! d'ici que partent toutes les actions d'un joueur.

use super::*;

impl Server {
    /// Paquet reçu d'un joueur : décodage, puis traitement selon l'étape de sa connexion.
    pub(super) fn on_packet(&mut self, addr: SocketAddr, data: Vec<u8>) {
        let (stage, compression) = match self.clients.get(&addr) {
            Some(c) => (c.stage, c.compression),
            None => return,
        };
        if stage == Stage::Done {
            return;
        }
        // Quotas : nombre de lots et volume de données par seconde
        let now = Instant::now();
        if now.duration_since(self.global_window) >= Duration::from_secs(1) {
            self.global_window = now;
            self.global_bytes = 0;
        }
        if self.global_bytes > MAX_GLOBAL_BYTES_PER_SEC {
            return; // serveur saturé : on ignore plutôt que de ralentir tout le monde
        }
        let over = match self.clients.get_mut(&addr) {
            Some(c) => {
                if now.duration_since(c.window) >= Duration::from_secs(1) {
                    c.window = now;
                    c.batches = 0;
                    c.bad_batches = 0;
                    c.bytes = 0;
                }
                c.batches += 1;
                c.batches > MAX_BATCHES_PER_SEC
            }
            None => return,
        };
        if over {
            self.violation(&addr, "trop de paquets par seconde");
            return;
        }
        let max = if stage == Stage::Login {
            crate::transport::MAX_PACKET_LOGIN
        } else {
            crate::transport::MAX_PACKET_GAME
        };
        let batch: &[u8] = data.get(1..).unwrap_or(&[]);
        let packets = match bedrock::decode_batch(batch, compression, max) {
            Ok(p) => p,
            Err(why) => {
                // Un lot isolé illisible est ignoré (le déchiffrement est déjà fait, la suite
                // reste lisible) : un client qui rame peut en produire un. Plusieurs dans la même
                // seconde, c'est un client défaillant ou malveillant ; un lot trop gros (bombe de
                // décompression) déconnecte tout de suite.
                let bad = self.clients.get_mut(&addr).map(|c| {
                    c.bad_batches += 1;
                    c.bad_batches
                });
                let who = self
                    .clients
                    .get(&addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_else(|| addr.to_string());
                if bad.unwrap_or(0) > MAX_BAD_BATCHES_PER_SEC || why.contains("volumineu") {
                    warn!(
                        "{who} : lot illisible ({why}, {} octets reçus)",
                        batch.len()
                    );
                    self.violation(&addr, "paquet illisible ou trop volumineux");
                } else {
                    warn!(
                        "{who} : lot illisible ignoré ({why}, {} octets reçus)",
                        batch.len()
                    );
                }
                return;
            }
        };
        let size: usize = packets.iter().map(|(_, b)| b.len()).sum();
        self.global_bytes += size;
        let over = match self.clients.get_mut(&addr) {
            Some(c) => {
                c.bytes += size;
                c.bytes > MAX_BYTES_PER_SEC
            }
            None => return,
        };
        if over {
            self.violation(&addr, "trop de données par seconde");
            return;
        }
        for (id, body) in packets {
            let _t = timings::scope_with(|| format!("Paquet reçu n° {}{}", id, packet_label(id)));
            let stage = self
                .clients
                .get(&addr)
                .map(|c| c.stage)
                .unwrap_or(Stage::Done);
            if self.cfg.debug && id != 144 {
                if body.len() <= 48 {
                    let hex: String = body.iter().map(|b| format!("{:02x}", b)).collect();
                    debug!(
                        "[paquets] <- {} : id {} ({} octets) {}",
                        addr,
                        id,
                        body.len(),
                        hex
                    );
                } else {
                    debug!("[paquets] <- {} : id {} ({} octets)", addr, id, body.len());
                }
            }
            if id == super::latency::ID_NETWORK_STACK_LATENCY {
                // Réponse du jeu à une sonde de ping
                self.latency_reply(&addr, &body);
                continue;
            }
            if id == 156 {
                // PacketViolationWarning : le jeu signale qu'il n'a pas pu lire un de nos paquets.
                // C'est l'information la plus utile pour corriger le protocole : toujours journalisée.
                let mut pos = 0;
                let kind = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let severity = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let packet = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let len = bedrock::read_varu32(&body, &mut pos).unwrap_or(0) as usize;
                let context = body.get(pos..pos.saturating_add(len)).unwrap_or(&[]);
                // Un vrai signalement nomme un paquet du protocole (numéro sur 10 bits) avec un
                // type et une gravité connus ; le reste est du bruit, ignoré.
                let plausible = (-1..=8).contains(&kind)
                    && (-1..=2).contains(&severity)
                    && (0..1024).contains(&packet);
                // (le jeu n'en envoie qu'un ou deux avant de partir : quelques lignes par
                // connexion au plus, pour qu'un client ne puisse pas remplir le journal)
                let log = match self.clients.get_mut(&addr) {
                    Some(c) if c.violations_logged < MAX_VIOLATIONS_LOGGED => {
                        c.violations_logged += 1;
                        true
                    }
                    _ => false,
                };
                if log {
                    let hex: String = body
                        .iter()
                        .take(160)
                        .map(|b| format!("{:02x}", b))
                        .collect();
                    warn!(
                        "{} : le jeu n'a pas pu lire le paquet {} envoyé par le serveur (type {}, gravité {}) : {}",
                        addr,
                        packet,
                        kind,
                        severity,
                        crate::log::clean(&String::from_utf8_lossy(context), 300)
                    );
                    warn!("{} : détail brut : {}", addr, hex);
                }
                if !plausible {
                    continue;
                }
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.reported_error = true;
                }
                // Les replis qui suivent valent pour tout le serveur : il faut que deux adresses
                // différentes signalent le même paquet, ou un opérateur authentifié (ou le mode
                // mise au point). Sinon, n'importe quel client pourrait couper la liste des
                // joueurs, les animaux ou les objets au sol pour tout le monde.
                let reporters = {
                    let set = self.violation_reporters.entry(packet).or_default();
                    if set.len() < 64 {
                        set.insert(addr.ip());
                    }
                    set.len()
                };
                let confirmed = reporters >= 2
                    || self.cfg.debug
                    || (self.cfg.xbox_auth && self.is_op(&self.name_at(&addr)));
                if !confirmed {
                    if log {
                        warn!("{} : signalement noté ; le repli pour le paquet {} attend qu'un autre joueur le confirme.", addr, packet);
                    }
                    continue;
                }
                if packet == bedrock::ID_PLAYER_LIST as i32
                    && self.plugin_skins_shown
                    && !self.plugin_skins_refused
                {
                    // Le plus probable : un skin de plugin que le jeu n'accepte pas. Ils sont
                    // retirés, et la liste des joueurs continue pour tout le monde.
                    self.plugin_skins_refused = true;
                    warn!("Le jeu a refusé la liste des joueurs alors qu'un plugin avait changé un skin : les skins et capes des plugins sont retirés et ne seront plus employés.");
                    let changed: Vec<i64> = self
                        .clients
                        .values_mut()
                        .filter(|c| c.skin != c.own_skin)
                        .map(|c| {
                            c.skin = c.own_skin.clone();
                            c.plugin_skin = None;
                            c.plugin_cape = None;
                            c.skin_parts.clear();
                            c.id
                        })
                        .collect();
                    let npcs: Vec<i64> = self
                        .npcs
                        .values_mut()
                        .filter_map(|n| n.skin.take().map(|_| n.id))
                        .collect();
                    for id in changed.into_iter().chain(npcs) {
                        self.show_again(id);
                    }
                } else if packet == bedrock::ID_PLAYER_LIST as i32 && !self.player_list_refused {
                    self.player_list_refused = true;
                    warn!("La liste des joueurs (noms et skins) est refusée par le jeu : elle n'est plus envoyée. Les joueurs peuvent se reconnecter ; ils garderont l'apparence par défaut.");
                }
                if packet == bedrock::ID_MOB_EQUIPMENT as i32 && !self.equip_refused {
                    self.equip_refused = true;
                    warn!("L'objet tenu par les autres joueurs est refusé par le jeu : il n'est plus envoyé. Reconnectez-vous.");
                }
                if packet == bedrock::ID_ANIMATE as i32 && !self.animate_refused {
                    self.animate_refused = true;
                    warn!("Le geste du bras des autres joueurs est refusé par le jeu : il n'est plus envoyé. Reconnectez-vous.");
                }
                if packet == bedrock::ID_MOVE_ACTOR_ABSOLUTE as i32 && !self.move_actor_refused {
                    self.move_actor_refused = true;
                    warn!("Le déplacement des autres joueurs est refusé par le jeu : il est désactivé. Les joueurs peuvent se reconnecter ; ils se verront, immobiles.");
                }
                if packet == bedrock::ID_ADD_ACTOR as i32 && !self.mobs_refused {
                    // Signalé une fois. Les animaux ne sont plus supprimés : un seul jeu d'une
                    // autre version faisait disparaître ceux de tout le monde.
                    self.mobs_refused = true;
                    warn!("Les animaux sont refusés par le jeu de ce joueur (version {}) : signalez-le avec cette ligne.", crate::versions::name(self.clients.get(&addr).map(|c| c.protocol).unwrap_or(0)));
                }
                if packet == bedrock::ID_ADD_PLAYER as i32 && !self.add_player_refused {
                    // Sans ce repli, chaque arrivée d'un second joueur déconnecterait tout le monde
                    self.add_player_refused = true;
                    warn!("L'apparition des autres joueurs est refusée par le jeu : elle est désactivée. Les joueurs peuvent se reconnecter et jouer, mais ne se verront pas.");
                }
                let from_give = packet == 49
                    && self
                        .clients
                        .get(&addr)
                        .map(|c| c.inv_touched && c.protocol >= crate::versions::MIN_PROTOCOL)
                        .unwrap_or(false);
                let relayed = packet >= 0 && self.captured(&addr, packet as u32).is_some();
                if relayed {
                    self.refused_captured.insert(packet as u32);
                    warn!("Le paquet {} relevé auprès du serveur officiel a été refusé par le jeu : Basalt reprend sa propre version. Reconnectez-vous.", packet);
                } else if from_give && self.item_net_ids {
                    self.item_net_ids = false;
                    warn!("Inventaire refusé avec les numéros de pile : ils ne seront plus envoyés. Reconnectez-vous.");
                } else if from_give {
                    warn!("L'objet donné par « give » a été refusé par le jeu : son format reste à corriger.");
                } else if packet == 162 {
                    self.items_level = self.items_level.saturating_sub(1);
                    warn!("Liste d'objets refusée : retour à la liste vide pour les prochaines connexions.");
                } else if packet >= 0
                    && bedrock_extra(packet as u32)
                    && self.refused_extras.insert(packet as u32)
                {
                    warn!("Le paquet {} ne sera plus envoyé aux prochaines connexions. Reconnectez-vous.", packet);
                } else if (packet as u32 == bedrock::ID_ADD_ITEM_ACTOR
                    || packet as u32 == bedrock::ID_TAKE_ITEM_ACTOR)
                    && !self.drops_refused
                {
                    self.drops_refused = true;
                    self.ground.clear();
                    for c in self.clients.values_mut() {
                        c.items_seen.clear();
                    }
                    warn!("Les objets au sol sont refusés par le jeu : le butin ira de nouveau directement dans l'inventaire.");
                } else if [
                    bedrock::ID_ACTOR_EVENT,
                    bedrock::ID_SET_ACTOR_MOTION,
                    bedrock::ID_RESPAWN,
                    bedrock::ID_DEATH_INFO,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    bedrock::ID_MOB_EFFECT,
                ]
                .contains(&(packet as u32))
                    && self.refused_extras.insert(packet as u32)
                {
                    warn!("Le paquet {} (vie, mort ou sons) est refusé par le jeu : il n'est plus envoyé.", packet);
                }
                if packet == 122 && self.cfg.debug && !self.experiment_locked {
                    self.experiment = 0;
                    warn!(
                        "Liste de biomes refusée. Prochaine connexion : expérience {} ({}).",
                        self.experiment,
                        experiment_name(self.experiment)
                    );
                }
                continue;
            }
            // Mise au point : tout ce que le jeu envoie en dehors du mouvement, du chat et des
            // commandes (400 lignes au plus par joueur)
            if self.cfg.debug && stage == Stage::InGame && !matches!(id, 144 | 9 | 77) {
                if let Some(c) = self.clients.get_mut(&addr) {
                    if c.trace_left > 0 {
                        c.trace_left -= 1;
                        let hex: String = body
                            .iter()
                            .take(110)
                            .map(|b| format!("{:02x}", b))
                            .collect();
                        debug!(
                            "[trace] {} : paquet {} ({} octets) {}",
                            addr,
                            id,
                            body.len(),
                            hex
                        );
                    }
                }
            }
            match (stage, id) {
                (Stage::Handshake, bedrock::ID_REQUEST_NETWORK_SETTINGS) => {
                    let proto = match body.get(..4) {
                        Some(b) => i32::from_be_bytes([b[0], b[1], b[2], b[3]]),
                        None => return,
                    };
                    if proto < self.cfg.min_protocol || proto > self.cfg.max_protocol {
                        info!(
                            "{} : protocole {} refusé (acceptés : {} à {})",
                            addr, proto, self.cfg.min_protocol, self.cfg.max_protocol
                        );
                        let status = if proto < self.cfg.min_protocol {
                            bedrock::STATUS_CLIENT_OUTDATED
                        } else {
                            bedrock::STATUS_SERVER_OUTDATED
                        };
                        self.send(
                            &addr,
                            bedrock::ID_PLAY_STATUS,
                            &bedrock::play_status(status),
                        );
                        self.net_close(&addr, Duration::from_millis(1500));
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.stage = Stage::Done;
                        }
                        return;
                    }
                    if self.cfg.debug {
                        debug!(
                            "{} : client Bedrock {} (protocole {})",
                            addr,
                            crate::versions::name(proto),
                            proto
                        );
                    }
                    self.send(
                        &addr,
                        bedrock::ID_NETWORK_SETTINGS,
                        &bedrock::network_settings(crate::versions::features(proto)),
                    );
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.compression = true;
                        c.protocol = proto;
                        c.stage = Stage::Login;
                    }
                }
                (Stage::Login, bedrock::ID_LOGIN) => {
                    // L'analyse du login et la vérification des signatures (environ 2 ms)
                    // sont confiées aux autres cœurs : la boucle principale ne s'arrête pas.
                    if self.logins.pending >= MAX_PENDING_LOGINS {
                        self.kick(
                            &addr,
                            "Le serveur est très sollicité. Réessayez dans un instant.",
                        );
                        return;
                    }
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let job = LoginJob {
                        addr,
                        body,
                        keys: self.auth_keys.clone(),
                        xbox_auth: self.cfg.xbox_auth,
                        // Joueur simulé : depuis cette machine, et par NetherNet seulement si son
                        // offre est arrivée sans identité Xbox (sinon c'est un vrai jeu local)
                        local_bot: ((self.cfg.local_bots && addr.ip().is_loopback())
                            || self.bot_sessions.contains_key(&addr))
                            && self
                                .nether
                                .as_ref()
                                .map(|n| !n.has(&addr) || n.bound_cpk(&addr).is_none())
                                .unwrap_or(true),
                        now,
                        bound_cpk: self.nether.as_ref().and_then(|n| n.bound_cpk(&addr)),
                        trusted: self
                            .link
                            .hello(&addr)
                            .map(|h| (h.name.clone(), h.xuid.clone(), h.authenticated)),
                    };
                    if self.logins.jobs.send(job).is_err() {
                        self.kick(&addr, "Connexion impossible pour le moment.");
                        return;
                    }
                    self.logins.pending += 1;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Authenticating;
                    }
                    return;
                }
                // Le client répond deux fois : « j'ai tous les packs », puis « terminé ».
                // Le jeu demande un morceau d'un pack
                (Stage::Packs, bedrock::ID_RESOURCE_PACK_CHUNK_REQUEST) => {
                    // Chaque morceau (128 Ko) est compressé à l'envoi : un client qui en redemande
                    // sans fin ferait tourner la compression sur la boucle principale. Deux
                    // téléchargements complets sont permis (une reprise après une coupure).
                    let allowed = self
                        .packs
                        .iter()
                        .map(|p| p.chunk_count())
                        .sum::<u32>()
                        .saturating_mul(2)
                        .saturating_add(8);
                    let over = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.pack_chunks += 1;
                            c.pack_chunks > allowed
                        }
                        None => return,
                    };
                    if over {
                        self.violation(&addr, "trop de morceaux de packs demandés");
                        return;
                    }
                    // Le jeu demande souvent tous les morceaux d'un coup : les envoyer tous
                    // remplirait sa file d'envoi plus vite qu'il ne la vide (et la liaison
                    // serait coupée). Ils partent au fil des ticks (voir pack_upload_tick).
                    if let Some(request) = bedrock::read_pack_chunk_request(&body) {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.pack_queue.push_back(request);
                        }
                    }
                    continue;
                }
                // Sans pack, le client répond deux fois : « j'ai tous les packs », puis « terminé ».
                // Avec des packs, il peut d'abord les demander, ou les refuser.
                (Stage::Packs, bedrock::ID_RESOURCE_PACK_RESPONSE) => {
                    let (n, id, features) = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.pack_responses = c.pack_responses.saturating_add(1);
                            (
                                c.pack_responses,
                                c.id,
                                crate::versions::features(c.protocol),
                            )
                        }
                        None => return,
                    };
                    let stack_first = if self.packs.is_empty() {
                        n == 1
                    } else {
                        let (status, wanted) = bedrock::read_pack_response(&body)
                            .unwrap_or((bedrock::PACKS_HAVE_ALL, Vec::new()));
                        if self.cfg.debug {
                            let hex: String = body
                                .iter()
                                .take(120)
                                .map(|b| format!("{:02x}", b))
                                .collect();
                            debug!("{} : réponse aux packs de ressources : état {}, demandés {:?} — {}", addr, status, wanted, hex);
                        }
                        match status {
                            // Refusés. S'ils sont obligatoires, le joueur ne peut pas entrer ;
                            // sinon il entre sans, comme s'il n'y en avait pas
                            bedrock::PACKS_REFUSED if self.force_packs => {
                                self.kick(
                                    &addr,
                                    "Ce serveur demande d'accepter ses packs de ressources.",
                                );
                                continue;
                            }
                            bedrock::PACKS_REFUSED => {
                                info!(
                                    "{} joue sans les packs de ressources (refusés par son jeu)",
                                    self.name_at(&addr)
                                );
                                if let Some(c) = self.clients.get_mut(&addr) {
                                    c.without_packs = true;
                                }
                                true
                            }
                            bedrock::PACKS_SEND => {
                                // Annonce de chaque pack demandé ; le jeu réclame ensuite ses morceaux
                                let announces: Vec<Vec<u8>> = self
                                    .packs
                                    .iter()
                                    .filter(|p| {
                                        wanted.is_empty()
                                            || wanted.iter().any(|w| {
                                                *w == p.wire_id()
                                                    || w.to_lowercase().starts_with(&p.uuid)
                                            })
                                    })
                                    .map(bedrock::resource_pack_data_info)
                                    .collect();
                                for announce in announces {
                                    self.send(
                                        &addr,
                                        bedrock::ID_RESOURCE_PACK_DATA_INFO,
                                        &announce,
                                    );
                                }
                                continue;
                            }
                            bedrock::PACKS_COMPLETED => false,
                            _ => true,
                        }
                    };
                    // Les packs sont réglés (reçus ou refusés) : plus rien à envoyer
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.pack_queue.clear();
                    }
                    if stack_first {
                        let none = self
                            .clients
                            .get(&addr)
                            .map(|c| c.without_packs)
                            .unwrap_or(false);
                        let stack = bedrock::resource_pack_stack(
                            if none { &[] } else { &self.packs },
                            self.force_packs,
                            &self.cfg.experiments.clone(),
                        );
                        self.send(&addr, bedrock::ID_RESOURCE_PACK_STACK, &stack);
                        continue;
                    }
                    let (spawn, yaw, pitch) = self.place_for_spawn(&addr);
                    let game_rules = crate::utils::gamerules::encode(&self.game_rules(), true);
                    let player_properties = crate::player::properties::sync_packet();
                    let start = bedrock::start_game(&bedrock::StartGame {
                        game_rules: &game_rules,
                        player_properties: player_properties.as_deref(),
                        entity_id: id,
                        difficulty: self.cfg.difficulty.id(),
                        gamemode: self
                            .clients
                            .get(&addr)
                            .map(|c| c.mode.bedrock_id())
                            .unwrap_or(0),
                        position: spawn,
                        rotation: (pitch, yaw),
                        world_name: &self.cfg.world_name.clone(),
                        game_version: &self.cfg.game_version.clone(),
                        seed: self.world.generator().seed,
                        flat: self.world.generator().kind == crate::world::generator::Kind::Flat,
                        dimension: self.world.generator().kind.dimension(),
                        spawn: self.spawn,
                        features,
                        custom_blocks: &self.custom_blocks.clone(),
                        op: self.is_op(&self.name_at(&addr)),
                        experiments: &self.cfg.experiments.clone(),
                    });
                    if features.jigsaw_before_start {
                        self.send(
                            &addr,
                            bedrock::ID_JIGSAW_STRUCTURE_DATA,
                            &bedrock::jigsaw_structure_data(),
                        );
                    }
                    if features.voxel_shapes && !self.send_captured(&addr, bedrock::ID_VOXEL_SHAPES)
                    {
                        let protocol = self.clients.get(&addr).map(|c| c.protocol).unwrap_or(0);
                        self.send(
                            &addr,
                            bedrock::ID_VOXEL_SHAPES,
                            &bedrock::voxel_shapes(protocol),
                        );
                    }
                    self.send(&addr, bedrock::ID_START_GAME, &start);
                    if self.cfg.debug {
                        debug!(
                            "{} : envoi du monde, variante de chunks {} ({})",
                            addr,
                            self.chunk_variant,
                            bedrock::chunk_variant_name(self.chunk_variant)
                        );
                    }
                    let exp = if features.chunk_biome_update_flag {
                        self.experiment
                    } else {
                        0
                    };
                    if features.chunk_biome_update_flag {
                        if exp != 0 {
                            warn!("{} : expérience {} : {}", addr, exp, experiment_name(exp));
                        }
                    }
                    if !experiment_skips_items(exp) {
                        let level = if features.editor_migration_version {
                            self.items_level
                        } else {
                            0
                        };
                        // Objets créés par les plugins : ajoutés à la liste du jeu
                        let custom: Vec<(String, i16, i32, Option<Vec<u8>>)> =
                            match (&self.data, level) {
                                (Some(d), 2)
                                    if crate::item::custom::any()
                                        || crate::block::custom::any() =>
                                {
                                    let blocks: Vec<String> =
                                        self.custom_blocks.iter().map(|(n, _)| n.clone()).collect();
                                    d.items
                                        .iter()
                                        .filter(|i| {
                                            i.id >= crate::item::custom::FIRST_ID
                                                || blocks.contains(&i.name)
                                        })
                                        .map(|i| {
                                            (i.name.clone(), i.id, i.version, i.components.clone())
                                        })
                                        .collect()
                                }
                                _ => Vec::new(),
                            };
                        let extended = if custom.is_empty() {
                            None
                        } else {
                            let list: Vec<(&str, i16, i32, Option<&[u8]>)> = custom
                                .iter()
                                .map(|(n, id, v, c)| (n.as_str(), *id, *v, c.as_deref()))
                                .collect();
                            self.captured(&addr, bedrock::ID_ITEM_REGISTRY)
                                .and_then(|body| bedrock::item_registry_append(&body, &list))
                        };
                        let sent = match extended {
                            Some(body) => {
                                self.send(&addr, bedrock::ID_ITEM_REGISTRY, &body);
                                true
                            }
                            None => self.send_captured(&addr, bedrock::ID_ITEM_REGISTRY),
                        };
                        let registry = match (level, &self.data) {
                            _ if sent => Vec::new(),
                            (2, Some(d)) => {
                                let list: Vec<(&str, i16, i32, Option<&[u8]>)> = d
                                    .items
                                    .iter()
                                    .map(|i| {
                                        (i.name.as_str(), i.id, i.version, i.components.as_deref())
                                    })
                                    .collect();
                                bedrock::item_registry_full(&list)
                            }
                            (0, _) => bedrock::item_registry(),
                            _ => bedrock::item_registry_basic(),
                        };
                        if !registry.is_empty() {
                            self.send(&addr, bedrock::ID_ITEM_REGISTRY, &registry);
                        }
                    }
                    match exp {
                        0 => {
                            if !self.send_captured(&addr, bedrock::ID_BIOME_DEFINITION_LIST) {
                                self.send(
                                    &addr,
                                    bedrock::ID_BIOME_DEFINITION_LIST,
                                    &bedrock::biome_definition_list(),
                                )
                            }
                        }
                        _ => self.send(
                            &addr,
                            bedrock::ID_BIOME_DEFINITION_LIST,
                            &bedrock::biome_definition_list_plains(),
                        ),
                    }
                    if !experiment_skips_state(exp) {
                        self.send_player_state(&addr, features, false);
                    }
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Spawning;
                    }
                }
                (Stage::Spawning, bedrock::ID_REQUEST_CHUNK_RADIUS)
                | (Stage::InGame, bedrock::ID_REQUEST_CHUNK_RADIUS) => {
                    let mut pos = 0;
                    let asked = bedrock::read_vari32(&body, &mut pos).unwrap_or(4);
                    let radius = asked.max(1).min(self.cfg.view_distance);
                    self.send(
                        &addr,
                        bedrock::ID_CHUNK_RADIUS_UPDATED,
                        &bedrock::chunk_radius_updated(radius),
                    );
                    if !self.clients.contains_key(&addr) {
                        return;
                    }
                    let first = match self.clients.get_mut(&addr) {
                        Some(c) => !std::mem::replace(&mut c.chunks_sent, true),
                        None => return,
                    };
                    if first {
                        // Autour de l'endroit où le joueur apparaît
                        let at = self
                            .clients
                            .get(&addr)
                            .map(|c| c.pos)
                            .unwrap_or((0.5, 0.0, 0.5));
                        let center = ((at.0.floor() as i32) >> 4, (at.2.floor() as i32) >> 4);
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.zone = (
                                at.0.floor() as i32,
                                at.1.floor() as i32,
                                at.2.floor() as i32,
                            );
                        }
                        self.send(
                            &addr,
                            bedrock::ID_CHUNK_PUBLISHER_UPDATE,
                            &bedrock::chunk_publisher_update(
                                at.0.floor() as i32,
                                at.1.floor() as i32,
                                at.2.floor() as i32,
                                (radius as u32 + 1) * 16,
                            ),
                        );
                        // Du centre vers l'extérieur, pour que le sol sous le joueur arrive d'abord.
                        // Les chunks partent au fil de leur génération (voir send_queued_chunks).
                        let coords = Self::chunks_around(center, radius);
                        for (x, z) in &coords {
                            self.world.prepare(*x, *z);
                        }
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.radius = radius;
                            c.center = center;
                            c.loaded.clear();
                            c.delivered.clear();
                            c.queue = coords.into_iter().collect();
                        }
                        // Le signal d'apparition part quand tout le terrain initial est envoyé
                        // (voir send_queued_chunks) : le joueur doit apparaître dans un monde chargé.
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.spawn_pending = true;
                        }
                    }
                }
                (Stage::Spawning, bedrock::ID_PLAYER_AUTH_INPUT)
                | (Stage::InGame, bedrock::ID_PLAYER_AUTH_INPUT) => {
                    let parsed = bedrock::read_input(&body);
                    // Accroupi (8) et en course (20) : état annoncé par le jeu à chaque mouvement
                    let moves = bedrock::input_flags(&body);
                    let mut posture = (moves.contains(&8), moves.contains(&20));
                    // (42 et 43 : le jeu annonce qu'il s'envole, puis qu'il se pose)
                    if moves.contains(&42) || moves.contains(&43) {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.flying = moves.contains(&42);
                        }
                    }
                    // (32 et 33 : le jeu commence à planer en élytres, cesse de planer)
                    self.glide_input(&addr, &moves);
                    let mut changed_posture = None;
                    // (31 : le jeu annonce le début d'un saut)
                    let jumped = moves.contains(&31)
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.stage == Stage::InGame)
                            .unwrap_or(false);
                    let was_sneaking = self.clients.get(&addr).map(|c| c.sneaking).unwrap_or(false);
                    let mut deny_sprint = false;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        // La course se lit à ses débuts (25) et à ses fins (26), comme la nage :
                        // la touche relâchée, le joueur court encore tant qu'il avance. La suivre
                        // à la touche faisait croire au serveur qu'il marchait, et sa vitesse
                        // était alors ramenée à celle de la marche.
                        posture.1 = if moves.contains(&26) {
                            false
                        } else {
                            posture.1 || moves.contains(&25) || c.sprinting
                        };
                        // Affamé (6 de faim ou moins), on ne court pas : le jeu arrête la course
                        // de lui-même sans toujours le dire, et la garder ici la lui imposait
                        // (vitesse de course renvoyée) même touche relâchée
                        if c.mode.takes_damage()
                            && c.data.as_ref().map(|d| d.food <= 6.0).unwrap_or(false)
                        {
                            posture.1 = false;
                        }
                        // On ne court qu'en avançant, comme dans le jeu : à reculer ou à
                        // marcher de côté seulement, la course cesse. Le jeu la gardait,
                        // touche de course enfoncée, et le joueur reculait à toute allure.
                        // (Pas à la nage, en selle ni en élytres, qui ont leurs propres règles.)
                        if !c.swimming && !c.gliding && c.riding.is_none() {
                            if let Some((side, ahead)) = bedrock::move_vector(&body) {
                                let backwards = ahead < 0.0 || (ahead == 0.0 && side != 0.0);
                                if backwards
                                    && (posture.1 || moves.contains(&20) || moves.contains(&25))
                                {
                                    posture.1 = false;
                                    if self.tick >= c.sprint_denied_at + 10 || c.sprinting {
                                        c.sprint_denied_at = self.tick;
                                        deny_sprint = true;
                                    }
                                }
                            }
                        }
                        // (29 et 30 : le jeu commence à nager, cesse de nager)
                        if moves.contains(&29) {
                            c.swimming = true;
                        }
                        // (lâcher la touche de sprint ne fait pas cesser de nager : seul le jeu le dit)
                        if moves.contains(&30) {
                            c.swimming = false;
                        }
                        if (c.sneaking, c.sprinting) != posture && c.stage == Stage::InGame {
                            if posture.0 && !c.sneaking {
                                c.sneak_since = self.tick;
                            }
                            c.sneaking = posture.0;
                            c.sprinting = posture.1;
                            changed_posture = Some(c.id);
                        }
                    }
                    // Les plugins : le joueur s'accroupit ou se relève, il saute
                    if changed_posture.is_some()
                        && posture.0 != was_sneaking
                        && self.plugins.listens("PlayerToggleSneakEvent")
                    {
                        self.fire(
                            "PlayerToggleSneakEvent",
                            vec![
                                ("player", self.name_json(&addr)),
                                ("sneaking", Json::Bool(posture.0)),
                            ],
                        );
                    }
                    if jumped && self.plugins.listens("PlayerJumpEvent") {
                        self.fire("PlayerJumpEvent", vec![("player", self.name_json(&addr))]);
                    }
                    // S'accroupir en selle : on descend
                    if changed_posture.is_some()
                        && posture.0
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.riding.is_some())
                            .unwrap_or(false)
                    {
                        self.dismount(&addr);
                    }
                    // Course refusée : le jeu la quitte quand il reçoit sa vitesse de marche, et
                    // ses indicateurs sans « court » (comme quand un plugin l'annule)
                    if deny_sprint
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.stage == Stage::InGame)
                            .unwrap_or(false)
                    {
                        self.sync_speed(&addr);
                        self.show_using(&addr);
                    }
                    // Un jeu qui a déjà reçu sa vitesse du serveur (effet de rapidité ou de
                    // lenteur) l'attend à chaque changement d'allure, sprint compris
                    if changed_posture.is_some()
                        && !deny_sprint
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.speed_managed)
                            .unwrap_or(false)
                    {
                        self.sync_speed(&addr);
                    }
                    if let Some(id) = changed_posture {
                        // Les joueurs qui le voient reçoivent sa nouvelle posture
                        let using = self.clients.get(&addr).map(Self::using_flag).unwrap_or(0);
                        let flags = Self::remote_flags(posture.0, posture.1) | using;
                        let packet = bedrock::set_actor_flags(id as u64, flags);
                        let viewers: Vec<SocketAddr> = self
                            .clients
                            .iter()
                            .filter(|(a, c)| **a != addr && c.visible.contains(&id))
                            .map(|(a, _)| *a)
                            .collect();
                        for viewer in viewers {
                            self.send(&viewer, bedrock::ID_SET_ACTOR_DATA, &packet);
                        }
                    }
                    self.sync_blocking(&addr);
                    let debug = self.cfg.debug;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.inputs += 1;
                        c.last_input = Instant::now();
                        if debug && c.inputs % 100 == 0 {
                            if let Some(i) = &parsed {
                                debug!("{} : position envoyée par le jeu : {:.2} {:.2} {:.2} ({} mouvements)", addr, i.pos.0, i.pos.1, i.pos.2, c.inputs);
                            }
                        }
                        if debug && c.inputs == 1 {
                            let hex: String =
                                body.iter().take(64).map(|b| format!("{:02x}", b)).collect();
                            debug!(
                                "{} : premier paquet de mouvement reçu (après la sonde {}, lisible : {}, {} octets) {}",
                                addr,
                                c.probe,
                                parsed.is_some(),
                                body.len(),
                                hex
                            );
                        }
                    }
                    // (position des pieds avant ce mouvement : point de départ du premier
                    // PlayerMoveEvent, où le renvoyer si un plugin l'annule)
                    let before = self
                        .clients
                        .get(&addr)
                        .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2));
                    if let Some(input) = parsed {
                        let _t = timings::scope("Mouvement — déplacement (contrôle, chute)");
                        self.on_move(&addr, input);
                    }
                    // Les plugins : le joueur a changé de bloc (jamais plus souvent : un
                    // événement par mouvement reçu en ferait vingt par seconde et par joueur)
                    if self.plugins.listens("PlayerMoveEvent") {
                        let step = self
                            .clients
                            .get_mut(&addr)
                            .filter(|c| c.stage == Stage::InGame && c.joined)
                            .and_then(|c| {
                                let feet = (c.pos.0, c.pos.1 - EYE, c.pos.2);
                                let block = (
                                    feet.0.floor() as i32,
                                    feet.1.floor() as i32,
                                    feet.2.floor() as i32,
                                );
                                let from = c.event_pos.or(before);
                                (from.map(|f| {
                                    (f.0.floor() as i32, f.1.floor() as i32, f.2.floor() as i32)
                                }) != Some(block))
                                .then(|| {
                                    c.event_pos = Some(feet);
                                    (from.unwrap_or(feet), feet)
                                })
                            });
                        if let Some((from, to)) = step {
                            let at = |p: (f32, f32, f32)| {
                                Json::Obj(vec![
                                    ("x".into(), Json::Num(p.0 as f64)),
                                    ("y".into(), Json::Num(p.1 as f64)),
                                    ("z".into(), Json::Num(p.2 as f64)),
                                ])
                            };
                            let out = self.fire(
                                "PlayerMoveEvent",
                                vec![
                                    ("player", self.name_json(&addr)),
                                    ("from", at(from)),
                                    ("to", at(to)),
                                ],
                            );
                            // Annulé (entrée interdite dans une zone, par exemple) : le joueur
                            // revient là d'où il venait, comme sur PocketMine
                            if cancelled(&out) {
                                if let Some(c) = self.clients.get_mut(&addr) {
                                    c.event_pos = Some(from);
                                }
                                self.teleport(&addr, (from.0, from.1 + EYE, from.2));
                            }
                        }
                    }
                    if self.cfg.debug {
                        // Mise au point : gestes sur les blocs (35) et demandes d'objets (36) joints au mouvement
                        let flags = bedrock::input_flags(&body);
                        // … et chaque changement des drapeaux du mouvement (début d'un geste, d'un repas)
                        if let Some(c) = self.clients.get_mut(&addr) {
                            if c.trace_left > 0 && c.trace_flags != flags {
                                c.trace_left -= 1;
                                c.trace_flags = flags.clone();
                                let hex: String = body
                                    .iter()
                                    .skip(32)
                                    .take(160)
                                    .map(|b| format!("{:02x}", b))
                                    .collect();
                                debug!(
                                    "[trace] {} : mouvement, drapeaux {:?} ({} octets) {}",
                                    addr,
                                    flags,
                                    body.len(),
                                    hex
                                );
                            }
                        }
                        if flags.contains(&35) && !flags.contains(&34) && !flags.contains(&36) {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if c.gesture_logged < 12 {
                                    c.gesture_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .skip(32)
                                        .take(120)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : minage, drapeaux {:?}, lu comme {:?} ({} octets) {}",
                                        addr,
                                        flags,
                                        bedrock::read_block_actions(&body),
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                        if flags.contains(&34) || flags.contains(&36) {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if c.gesture_logged < 12 {
                                    c.gesture_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .skip(32)
                                        .take(300)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : mouvement avec gestes, drapeaux {:?} ({} octets) {}",
                                        addr,
                                        flags,
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                    }
                    {
                        let _t = timings::scope("Mouvement — minage");
                        self.on_mining(&addr, &body);
                    }
                    if bedrock::input_has_interaction(&body) {
                        let _t = timings::scope("Mouvement — clic sur un bloc");
                        // Lecture directe, puis recherche du geste par la position du joueur qu'il
                        // contient : avec un outil en main, le début du geste varie.
                        let player = self
                            .clients
                            .get(&addr)
                            .map(|c| c.pos)
                            .unwrap_or((0.0, 0.0, 0.0));
                        let close = |u: &bedrock::BlockUse| {
                            (u.pos.0 as f32 - player.0).abs() < 9.0
                                && (u.pos.1 as f32 - player.1).abs() < 9.0
                                && (u.pos.2 as f32 - player.2).abs() < 9.0
                        };
                        let block_use = bedrock::read_block_use(&body)
                            .filter(|u| close(u))
                            .or_else(|| bedrock::read_use_item_in_input(&body, player));
                        if self.cfg.debug {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if block_use.is_none() && c.unread_logged < 8 {
                                    c.unread_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .take(400)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : interaction reçue, lue comme {:?} ({} octets) {}",
                                        addr,
                                        block_use,
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                        if let Some(u) = block_use {
                            self.on_block_use(&addr, u);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_TEXT) => self.on_chat(&addr, &body),
                // LecternUpdate : une page tournée sur un lutrin
                (Stage::InGame, 125) => self.on_lectern_update(&addr, &body),
                // PositionTrackingDBClientRequest : où mène une boussole de magnétite
                (Stage::InGame, 154) => self.on_tracking_request(&addr, &body),
                (Stage::InGame, books::ID_BOOK_EDIT) => self.on_book_edit(&addr, &body),
                (Stage::InGame, maps::ID_MAP_REQUEST) => self.on_map_request(&addr, &body),
                // PlayerToggleCrafterSlotRequest
                (Stage::InGame, 306) => self.on_crafter_slot(&addr, &body),
                (Stage::InGame, 77) => self.on_command_request(&addr, &body),
                // SettingsCommand : un réglage du monde changé dans les paramètres du jeu
                (Stage::InGame, 140) => self.on_settings_command(&addr, &body),
                (Stage::InGame, command_blocks::ID_COMMAND_BLOCK_UPDATE) => {
                    self.on_command_block_update(&addr, &body)
                }
                (Stage::InGame, pick::ID_BLOCK_PICK_REQUEST) => self.on_block_pick(&addr, &body),
                (Stage::InGame, bedrock::ID_MOB_EQUIPMENT) => {
                    if let (Some(slot), Some(c)) = (
                        bedrock::read_selected_slot(&body),
                        self.clients.get_mut(&addr),
                    ) {
                        // (changer d'objet abandonne le repas en cours)
                        if c.inv.selected != slot {
                            c.eating = None;
                        }
                        c.inv.selected = slot;
                    }
                    self.show_held(&addr);
                }
                (Stage::InGame, bedrock::ID_ANIMATE) => {
                    // Geste du bras (frapper, miner, poser) : montré aux joueurs qui le voient,
                    // au plus quatre fois par seconde
                    let now = self.tick;
                    // PlayerArmSwingEvent : chaque geste du bras (clic gauche, même dans le vide)
                    if body.first() == Some(&1) && self.plugins.listens("PlayerArmSwingEvent") {
                        if let Some(action) = bedrock::swing_action(&body) {
                            self.arm_swing_event(&addr, action);
                        }
                    }
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.last_gesture = now;
                    }
                    let relayed = match self.clients.get_mut(&addr) {
                        Some(c)
                            if !self.animate_refused && now.saturating_sub(c.last_swing) >= 5 =>
                        {
                            c.last_swing = now;
                            // (la fin du paquet sert de modèle pour l'animation du réveil)
                            if let Some(tail) = bedrock::animate_tail(&body) {
                                c.animate_tail = tail;
                            }
                            bedrock::relay_arm_swing(&body, c.id).map(|p| (c.id, p))
                        }
                        _ => None,
                    };
                    if let Some((id, packet)) = relayed {
                        let viewers: Vec<SocketAddr> = self
                            .clients
                            .iter()
                            .filter(|(a, c)| **a != addr && c.visible.contains(&id))
                            .map(|(a, _)| *a)
                            .collect();
                        for viewer in viewers {
                            self.send(&viewer, bedrock::ID_ANIMATE, &packet);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_INTERACT) => {
                    if bedrock::read_open_inventory(&body) {
                        self.on_open_inventory(&addr);
                    } else if body.first() == Some(&3) {
                        // Descendre de sa monture
                        self.dismount(&addr);
                    }
                }
                (Stage::InGame, bedrock::ID_MOVE_ACTOR_ABSOLUTE) => {
                    self.on_rider_move(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_BLOCK_ACTOR_DATA) => self.on_sign_text(&addr, &body),
                (Stage::InGame, bedrock::ID_CONTAINER_CLOSE) => {
                    self.on_close_container(&addr, &body)
                }
                (Stage::InGame, forms::ID_FORM_RESPONSE) => self.on_form_response(&addr, &body),
                (Stage::InGame, bedrock::ID_ITEM_STACK_REQUEST) => {
                    self.on_stack_request(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_attack(&body).is_some() =>
                {
                    // Coup porté à un autre joueur
                    if let Some((target, action)) = bedrock::read_attack(&body) {
                        // Un PNJ cliqué ou frappé : aux plugins d'en faire quelque chose
                        if let Some(npc) = self
                            .npcs
                            .values()
                            .find(|n| n.id as u64 == target)
                            .map(|n| n.name.clone())
                        {
                            let how = if bedrock::is_attack(action) {
                                "attack"
                            } else {
                                "interact"
                            };
                            self.fire(
                                "NpcInteractEvent",
                                vec![
                                    ("player", self.name_json(&addr)),
                                    ("npc", Json::Str(npc)),
                                    ("action", Json::Str(how.to_string())),
                                ],
                            );
                        } else if bedrock::is_attack(action) {
                            self.on_attack(&addr, target);
                        } else if action == 0
                            && !self.clients.get(&addr).is_some_and(|c| {
                                c.joined && c.dead.is_none() && !c.mode.is_spectator()
                            })
                        {
                            // (mort ou spectateur : il ne nourrit, ne monte ni n'attache rien)
                        } else if action == 0 {
                            // Clic droit sur une créature : les plugins d'abord (PNJ, coffre…),
                            // qui peuvent empêcher ce que fait le jeu
                            // Clic droit sur une entité : nourrir, tondre, traire un animal,
                            // détacher les laisses d'un nœud
                            // (wagonnet à coffre, porte-armure : mêmes conditions que pour
                            // les frapper — à portée, pas spectateur, plugins consultés)
                            let fixture = self
                                .fixture_pos(target as i64)
                                .filter(|_| !self.boats.contains_key(&(target as i64)));
                            if let Some(at) = fixture {
                                if !self.may_touch_fixture(&addr, at) {
                                    return;
                                }
                            }
                            // (objet désactivé : ni laisse, ni étiquette, ni seau, ni selle…)
                            if self.held_disabled(&addr) {
                                return;
                            }
                            if !self.creature_interact(&addr, target as i64)
                                && !self.knot_clicked(target as i64)
                                && !self.mount_boat(&addr, target as i64)
                                && !self.open_cart(&addr, target as i64)
                                && !self.mount_cart(&addr, target as i64)
                                && !self.use_stand(&addr, target as i64)
                            {
                                self.interact_mob(&addr, target as i64);
                            }
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_world_drop(&body).is_some() =>
                {
                    // Objet jeté avec la touche « lâcher » (Q)
                    if let Some(d) = bedrock::read_world_drop(&body) {
                        self.on_key_drop(&addr, d);
                    }
                }
                // Le jeu annonce qu'il s'en va : la liaison est fermée tout de suite, sans
                // attendre qu'elle s'éteigne d'elle-même
                (Stage::InGame, bedrock::ID_DISCONNECT) => self.net_close(&addr, Duration::ZERO),
                (Stage::InGame, bedrock::ID_ACTOR_EVENT) => self.relay_eating(&addr, &body),
                (Stage::InGame, bedrock::ID_LEVEL_SOUND_EVENT) => {
                    self.relay_hit_sound(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_PLAYER_ACTION) => {
                    match bedrock::read_player_action(&body) {
                        Some((_, bedrock::ACTION_RESPAWN)) => self.respawn(&addr),
                        Some((_, bedrock::ACTION_STOP_SLEEPING)) => self.wake(&addr),
                        _ => {}
                    }
                }
                (Stage::InGame, bedrock::ID_ITEM_FRAME_DROP_ITEM) => {
                    // Le joueur frappe un cadre : l'élytre d'un navire de l'End en tombe
                    if let Some(pos) = bedrock::read_item_frame_drop(&body) {
                        // Les plugins de protection ont leur mot à dire, comme pour un clic
                        // sur le bloc : sans cela, on vidait les cadres d'une zone protégée
                        let near = self.clients.get(&addr).is_some_and(|c| {
                            (c.pos.0 - pos.0 as f32 - 0.5).powi(2)
                                + (c.pos.1 - pos.1 as f32 - 0.5).powi(2)
                                + (c.pos.2 - pos.2 as f32 - 0.5).powi(2)
                                <= 8.0 * 8.0
                        });
                        if !near
                            || !self.block_event("block_click", &addr, pos)
                            || self.interact_cancelled(&addr, pos)
                        {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.decor_seen.remove(&pos);
                            }
                            return;
                        }
                        // (un cadre garni par un joueur, sinon celui d'un navire de l'End)
                        if !self.knock_item_frame(&addr, pos) {
                            self.take_from_frame(&addr, pos);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_RESPAWN) => {
                    // Le joueur a cliqué sur « Réapparaître »
                    if bedrock::read_respawn_state(&body) == Some(bedrock::RESPAWN_CLIENT_READY) {
                        self.respawn(&addr);
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_item_gesture(&body).is_some() =>
                {
                    // Geste fait avec l'objet tenu, sans viser de bloc
                    match bedrock::read_item_gesture(&body) {
                        Some(bedrock::ItemGesture::ClickAir) => {
                            // Mort (écran de réapparition) ou spectateur : aucun objet ne sert.
                            // Le jeu ne l'envoie pas ; un client modifié, si, et chaque objet
                            // ne vérifiait pas l'état du joueur (manger, enfiler, pêcher…)
                            let able = self.clients.get(&addr).is_some_and(|c| {
                                c.joined && c.dead.is_none() && !c.mode.is_spectator()
                            });
                            if !able {
                                self.send_inventory(&addr);
                            } else if self.held_disabled(&addr) {
                                // (objet désactivé : rien ne se passe)
                            } else if self.already_holding(&addr) {
                                // (clic répété pendant qu'un objet est gardé enfoncé : rien)
                            } else if self.item_use_cancelled(&addr) {
                                self.send_inventory(&addr);
                            } else if self.start_holding(&addr) {
                                // (objet de plugin gardé enfoncé : PlayerItemHoldEvent à
                                // chaque tick jusqu'au relâchement)
                            } else if self.equip_held(&addr) {
                                // (l'armure tenue en main est enfilée)
                            } else if self.use_rod(&addr) {
                                // (la canne lance son bouchon, ou le relève)
                            } else if self.throw_potion(&addr) || self.throw_item(&addr) {
                                // (la potion, la fiole d'expérience ou la charge de vent est partie)
                            } else if self.use_rocket(&addr)
                                || self.use_empty_map(&addr)
                                || self.use_bundle(&addr)
                            {
                                // (fusée en plein vol plané : le joueur est poussé)
                            } else if self.use_held_long(&addr) {
                                // (longue-vue portée à l'œil, corne de chèvre qui sonne)
                            } else if self.draw_bow(&addr) {
                                // (l'arc se bande : la flèche part quand le bouton est relâché)
                            } else if !self.eat_in_air(&addr) && !self.boost_mount(&addr) {
                                // (manger, accélérer sa monture, remplir un seau à une source)
                                self.bucket_in_air(&addr);
                            }
                        }
                        Some(bedrock::ItemGesture::Release) => {
                            if !self.stop_holding(&addr)
                                && !self.release_bow(&addr)
                                && !self.stop_using(&addr)
                            {
                                self.stop_eating(&addr)
                            }
                        }
                        None => {}
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION) => {
                    // Une transaction par bloc posé, y compris quand le clic droit reste appuyé
                    let player = self
                        .clients
                        .get(&addr)
                        .map(|c| c.pos)
                        .unwrap_or((0.0, 0.0, 0.0));
                    // La lecture directe peut se tromper quand la transaction commence par des
                    // objets (seau rempli ou vidé…) : un bloc hors de portée du joueur est
                    // écarté au profit de la lecture de secours, qui se cale sur sa position.
                    let in_reach = |u: &bedrock::BlockUse| {
                        let (x, y, z) = u.pos;
                        u.action == 1
                            || ((x as f32 - player.0).abs() < 9.0
                                && (y as f32 - player.1).abs() < 9.0
                                && (z as f32 - player.2).abs() < 9.0)
                    };
                    let block_use = bedrock::read_use_item(&body)
                        .filter(|u| in_reach(u))
                        .or_else(|| bedrock::read_use_item_scan(&body, player));
                    if self.cfg.debug {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            // Les transactions longues (avec des objets) sont les plus instructives
                            if body.len() > 60 && c.interactions_logged < 40 {
                                c.interactions_logged += 1;
                                let hex: String = body
                                    .iter()
                                    .take(260)
                                    .map(|b| format!("{:02x}", b))
                                    .collect();
                                debug!(
                                    "{} : transaction reçue, lue comme {:?} ({} octets) {}",
                                    addr,
                                    block_use,
                                    body.len(),
                                    hex
                                );
                            }
                        }
                    }
                    if let Some(u) = block_use {
                        if u.action == 0 {
                            self.brush_block(&addr);
                            self.brush_at(&addr, u.pos);
                            // Herbe cliquée : comme dans le jeu, le bloc posé la remplace (au
                            // lieu de se mettre devant, où le jeu ne l'attend pas : il
                            // dessinait alors un second bloc que lui seul voyait)
                            let clicked = self.world.get(u.pos.0, u.pos.1, u.pos.2);
                            let over_grass = clicked != self.world.air
                                && !self.replaceable(clicked)
                                && self.placeable_over(clicked);
                            let target = if over_grass {
                                Some(u.pos)
                            } else {
                                bedrock::place_target(u.pos, u.face)
                            };
                            let now = self.tick;
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.last_click = Some((u.pos, now));
                            }
                            if !self.block_event("block_click", &addr, u.pos)
                                || self.interact_cancelled(&addr, u.pos)
                            {
                                // Refusé par un plugin : le joueur retrouve son inventaire et le bloc d'origine
                                self.send_inventory(&addr);
                                if let Some((x, y, z)) = target {
                                    let current = self.world.get(x, y, z);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(x, y, z, current),
                                    );
                                }
                            } else if self.on_interact(&addr, u.pos) {
                                let now = self.tick;
                                let (first, holds_block) = match self.clients.get_mut(&addr) {
                                    Some(c) => {
                                        let first = now.saturating_sub(c.last_interact) >= 6;
                                        c.last_interact = now;
                                        (first, !c.inv.held().is_empty())
                                    }
                                    None => (false, false),
                                };
                                // Si le jeu a quand même dessiné un bloc contre celui-ci, on le
                                // lui retire : le serveur n'a rien posé
                                if let (Some(target), true) = (target, holds_block) {
                                    let current = self.world.get(target.0, target.1, target.2);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(
                                            target.0, target.1, target.2, current,
                                        ),
                                    );
                                    if first {
                                        self.send_inventory(&addr);
                                    }
                                }
                            } else if !self.held_is_disabled(&addr)
                                && ((self.clients.get(&addr).is_some_and(|c| c.mode.can_build())
                                    && (self.place_stand(&addr, u.pos, u.face)
                                        || self.hang_painting(&addr, u.pos, u.face)))
                                    || self.launch_rocket(&addr, u.pos, u.face))
                            {
                                // Porte-armure ou tableau : une entité, pas un bloc
                            } else if let Some(target) = target {
                                // Le jeu répète le clic à chaque tick tant que le bouton est tenu.
                                // Juste après avoir ouvert une porte, le clic suivant traverse
                                // l'ouverture et viserait un autre bloc : comme dans le jeu, on
                                // ne pose rien pendant un court instant après une interaction.
                                let just_interacted = self
                                    .clients
                                    .get(&addr)
                                    .map(|c| self.tick.saturating_sub(c.last_interact) < 6)
                                    .unwrap_or(false);
                                if just_interacted {
                                    // Le jeu a déjà dessiné le bloc de son côté : on le lui retire
                                    self.send_inventory(&addr);
                                    let current = self.world.get(target.0, target.1, target.2);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(
                                            target.0, target.1, target.2, current,
                                        ),
                                    );
                                } else {
                                    if !self.grow_patch(&addr, u.pos) {
                                        let before = self.world.get(target.0, target.1, target.2);
                                        self.on_place(&addr, target, u.face, u.click);
                                        // (plante de deux blocs remplacée : son autre moitié part avec elle)
                                        if over_grass
                                            && self.world.get(target.0, target.1, target.2)
                                                != before
                                        {
                                            self.clear_other_half_of(target, before);
                                        }
                                    }
                                }
                            }
                        } else if u.action == 1 {
                            // Clic dans le vide : un seau vide peut viser une source d'eau ou de lave ;
                            // en selle sur un cochon, la carotte sur un bâton l'accélère
                            if !self.eat_in_air(&addr) && !self.boost_mount(&addr) {
                                self.bucket_in_air(&addr);
                            }
                        }
                    }
                }
                (Stage::Spawning, bedrock::ID_SET_LOCAL_PLAYER_INITIALIZED) => {
                    // (le proxy apprend que le joueur est arrivé : transfert réussi)
                    self.arriving.remove(&addr);
                    if self.link.has(&addr) {
                        self.link.control(&addr, &crate::proxy_link::Control::Ready);
                    }
                    let name = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.stage = Stage::InGame;
                            c.joined = true;
                            c.name.clone().unwrap_or_default()
                        }
                        None => return,
                    };
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.probe_tick = self.tick;
                    }
                    // Chargement (ou initialisation) du joueur, puis les plugins ont la main
                    self.load_player(&addr);
                    let fresh = self
                        .clients
                        .get(&addr)
                        .map(|c| c.first_visit)
                        .unwrap_or(false);
                    self.emit("load", &[LVal::Player(name.clone()), LVal::Bool(fresh)]);
                    self.send_attributes(&addr, true);
                    // Les effets qu'il avait en partant reprennent où ils en étaient
                    let kept: Vec<i32> = self
                        .clients
                        .get_mut(&addr)
                        .and_then(|c| c.data.as_mut())
                        .map(|d| std::mem::take(&mut d.effects))
                        .unwrap_or_default();
                    // (un instant plus tard : son jeu n'affiche pas un effet reçu pendant qu'il charge ;
                    // sa vie et sa faim lui sont redonnées au même moment, pour la même raison)
                    let selected = self
                        .clients
                        .get(&addr)
                        .and_then(|c| c.data.as_ref())
                        .map(|d| d.selected.min(8))
                        .unwrap_or(0);
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.returning = kept;
                        c.resync_at = self.tick + 40;
                        // Il retrouve en main la case qu'il avait en partant
                        c.inv.selected = selected as _;
                    }
                    self.send(
                        &addr,
                        bedrock::ID_PLAYER_HOTBAR,
                        &bedrock::player_hotbar(selected as u32),
                    );
                    self.show_held(&addr);
                    if self
                        .clients
                        .get(&addr)
                        .map(|c| c.inv_touched)
                        .unwrap_or(false)
                    {
                        self.send_inventory(&addr);
                    }
                    let shown = self
                        .clients
                        .get(&addr)
                        .and_then(|c| c.data.as_ref())
                        .map(|d| d.display_name.clone())
                        .unwrap_or_else(|| name.clone());
                    info!("{} a rejoint la partie", name);
                    let default = crate::lang::tr("", "player.joined", &[shown.as_str()]);
                    let mut message = default.clone();
                    let out = self.fire(
                        "PlayerJoinEvent",
                        vec![
                            ("player", Json::Str(name.clone())),
                            ("joinMessage", Json::Str(message.clone())),
                        ],
                    );
                    if let Some(m) = text_of(&out, "joinMessage", 512) {
                        message = m;
                    }
                    // (inchangé par un plugin : chacun le lit dans sa langue)
                    if message == default {
                        self.broadcast_tr("player.joined", std::slice::from_ref(&shown));
                    } else if !message.is_empty() {
                        self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
                    }
                    self.send_camera_presets(&addr);
                    self.send_commands(&addr);
                }
                _ => {}
            }
        }
    }

    /// Événements réseau : connexion, paquet, déconnexion.
    pub(super) fn on_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Connected(addr) => {
                if self.cfg.debug {
                    debug!("{} : connexion réseau établie", addr);
                }
                // Transport de test : la limite de connexions par adresse s'y applique aussi
                // (NetherNet l'applique dès la demande d'entrée)
                let nether = self.nether.as_ref().map(|n| n.has(&addr)).unwrap_or(false);
                if !nether
                    && self.clients.keys().filter(|a| a.ip() == addr.ip()).count()
                        >= self.cfg.max_per_ip
                {
                    self.net_abort(&addr, "trop de connexions depuis cette adresse");
                    return;
                }
                self.clients.insert(
                    addr,
                    Client {
                        plugin_inv: std::sync::Mutex::new(None),
                        plugin_open: None,
                        stage: Stage::Handshake,
                        compression: false,
                        name: None,
                        xuid: String::new(),
                        scale: 1.0,
                        event_pos: None,
                        protocol: 0,
                        connected_at: Instant::now(),
                        window: Instant::now(),
                        batches: 0,
                        bad_batches: 0,
                        bytes: 0,
                        id: self.next_id,
                        pack_responses: 0,
                        without_packs: false,
                        chunks_sent: false,
                        joined: false,
                        pos: self.spawn_point(),
                        center: (0, 0),
                        zone: (i32::MIN, 0, 0),
                        radius: 0,
                        loaded: HashSet::new(),
                        delivered: HashSet::new(),
                        queue: VecDeque::new(),
                        pitch: 0.0,
                        yaw: 0.0,
                        head_yaw: 0.0,
                        moved_tick: 0,
                        shown_look: (0.0, 0.0, 0.0),
                        inputs: 0,
                        inv: PlayerWindows::new(),
                        inv_touched: false,
                        mode: GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival),
                        dead: None,
                        hurt_at: 0,
                        falling: false,
                        grounded: true,
                        flying: false,
                        allow_flight: false,
                        offhand_placing: false,
                        sneak_since: 0,
                        shield_off_until: 0,
                        shown_blocking: false,
                        screen_tick: 0,
                        fall_peak: None,
                        last_toggle: 0,
                        last_interact: 0,
                        last_click: None,
                        sneaking: false,
                        sprinting: false,
                        swimming: false,
                        lang: String::new(),
                        shown_under: false,
                        immobile: false,
                        input_locks: 0,
                        swim_pose: false,
                        ping_probe: None,
                        ping_seq: 0,
                        ping_next: 0,
                        ping_ms: None,
                        score_tag: String::new(),
                        time_override: None,
                        player_props: Vec::new(),
                        contact_at: None,
                        in_wall: 0,
                        frozen: 0,
                        recipes_sent: false,
                        recipe_key: 0,
                        skin: None,
                        last_swing: 0,
                        last_gesture: 0,
                        transfer_pending: None,
                        shown_held: None,
                        shown_off: None,
                        shown_armor: [(0, 0, 0); 4],
                        drawing: None,
                        effects: Vec::new(),
                        burn_until: 0,
                        returning: Vec::new(),
                        own_skin: None,
                        plugin_skin: None,
                        plugin_cape: None,
                        skin_parts: Vec::new(),
                        uuid: None,
                        resync_at: 0,
                        air: 300,
                        threw_at: 0,
                        armor_at: 0,
                        armor_asked_at: 0,
                        armor_before: [0; 4],
                        station: None,
                        enchant_options: Vec::new(),
                        enchant_for: inventory::ItemStack::EMPTY,
                        enchant_seed: 0,
                        enchant_next: 0,
                        using_until: 0,
                        horn_at: 0,
                        gliding: false,
                        rocket_until: 0,
                        vel: (0.0, 0.0, 0.0),
                        speed_managed: false,
                        sprint_denied_at: 0,
                        told_off_at: 0,
                        rested_at: self.world_time(),
                        hurt_amount: 0.0,
                        chat_window: Instant::now(),
                        chat_count: 0,
                        book_window: 0,
                        book_count: 0,
                        rename_window: 0,
                        rename_count: 0,
                        interactions_logged: 0,
                        unread_logged: 0,
                        gesture_logged: 0,
                        last_input: Instant::now(),
                        spawn_pending: false,
                        spawn_quick: 0,
                        spawn_dimension: false,
                        in_portal: 0,
                        chunk_next: 0,
                        chunk_sent: 0,
                        chunk_ready: std::collections::BTreeMap::new(),
                        probe: 0,
                        probe_tick: 0,
                        synced_tick: 0,
                        synced_mid: 0,
                        synced_far: 0,
                        ring_counts: (0, 0, 0),
                        saturation: 5.0,
                        absorption: 0.0,
                        exhaustion: 0.0,
                        food_timer: 0,
                        eating: None,
                        eating_what: (0, 0),
                        using_shown: false,
                        holding: None,
                        beds_seen: HashSet::new(),
                        decor_seen: HashSet::new(),
                        pistons_seen: HashSet::new(),
                        pairs_seen: HashSet::new(),
                        pairs_stale: HashSet::new(),
                        sleeping: None,
                        slept_at: 0,
                        mining: None,
                        punched_at: 0,
                        hit_sound_at: 0,
                        sign_edit: None,
                        animate_tail: Vec::new(),
                        trace_left: 400,
                        trace_flags: Vec::new(),
                        corrections: 0,
                        visible: HashSet::new(),
                        listed: HashMap::new(),
                        items_seen: HashSet::new(),
                        mobs_seen: HashSet::new(),
                        riding: None,
                        data: None,
                        first_visit: false,
                        reported_error: false,
                        violations_logged: 0,
                        pack_chunks: 0,
                        join_progress: Instant::now(),
                        pack_queue: VecDeque::new(),
                    },
                );
                self.next_id += 1;
                // Venu du proxy : déjà au login, avec le numéro d'entité que le proxy lui a donné
                if !self.link_connected(&addr) {
                    return;
                }
                self.emit("connect", &[LVal::Str(addr.ip().to_string())]);
            }
            NetEvent::Packet(addr, data) => self.on_packet(addr, data),
            NetEvent::Disconnected(addr, fault) => self.client_gone(addr, fault),
        }
    }
}
