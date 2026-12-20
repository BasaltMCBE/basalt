//! Réseau : envoi des paquets et file de sortie, NetherNet et signalisation, paquets
//! relevés auprès du serveur officiel, packs de ressources.

use super::*;

impl Server {
    /// État du serveur rendu par le transport de test (nom, version, joueurs).
    pub(super) fn update_pong(&mut self) {
        let clean = |s: &str| s.replace(';', ",").replace('\n', " ");
        self.local.status = format!(
            "MCPE;{};{};{};{};{};0;{};{};1;{};{};",
            clean(&self.motd),
            self.cfg.protocol,
            clean(&self.cfg.game_version),
            self.players().len(),
            self.cfg.max_players,
            clean(&self.cfg.sub_motd),
            clean(&self.cfg.gamemode),
            self.cfg.port,
            self.cfg.port
        );
    }

    /// Envoie un paquet de jeu à un joueur (compressé si sa session le demande).
    pub(super) fn send(&mut self, addr: &SocketAddr, id: u32, body: &[u8]) {
        // Un joueur qui a sa propre heure (`joueur:setTime`) la reçoit à la place de celle du monde
        let own;
        let body = match (id == bedrock::ID_SET_TIME)
            .then(|| self.client_anywhere(addr).and_then(|c| c.time_override))
            .flatten()
        {
            Some(t) => {
                own = bedrock::set_time(t);
                &own[..]
            }
            None => body,
        };
        // Un jeu très en retard ne reçoit plus les positions des créatures et des projectiles :
        // elles seraient périmées à l'arrivée, et la prochaine les remplace de toute façon
        if id == bedrock::ID_MOVE_ACTOR_ABSOLUTE
            && !self.slow.is_empty()
            && self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
        {
            return;
        }
        let compression = self
            .client_anywhere(addr)
            .map(|c| c.compression)
            .unwrap_or(false);
        if id == bedrock::ID_CONTAINER_OPEN {
            let tick = self.tick;
            if let Some(c) = self.clients.get_mut(addr) {
                c.screen_tick = tick;
            }
        }
        if self.cfg.debug {
            if id != bedrock::ID_LEVEL_CHUNK {
                debug!("[paquets] -> {} : id {} ({} octets)", addr, id, body.len());
            }
        }
        // Gros paquets identiques pour tous (recettes, objets, biomes, menu créatif : plus
        // d'un mégaoctet à chaque connexion) : compressés une fois, gardés pour les suivants
        if compression && body.len() >= CACHE_FROM && self.cfg.network_compression {
            let key = (id, body.len(), quick_hash(body));
            let packet = match self.packet_cache.get(&key) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(bedrock::encode_packet_with(
                        id,
                        body,
                        true,
                        crate::utils::deflate::Level::Best,
                    ));
                    if self.packet_cache.len() >= 64 {
                        self.packet_cache.clear();
                    }
                    self.packet_cache.insert(key, p.clone());
                    p
                }
            };
            if timings::is_enabled() {
                let e = self.sent_stats.entry(id).or_insert((0, 0));
                (e.0, e.1) = (e.0 + 1, e.1 + packet.len() as u64);
            }
            return self.net_send(addr, &packet);
        }
        self.queue_framed(addr, &bedrock::frame_packet(id, body), compression);
    }

    /// Pendant les mesures : compte par type les paquets d'une suite déjà mise en forme
    /// (longueur, numéro, contenu, l'un derrière l'autre).
    pub(super) fn count_framed(&mut self, framed: &[u8]) {
        let mut pos = 0;
        while pos < framed.len() {
            let start = pos;
            let Some(len) = bedrock::read_varu32(framed, &mut pos) else {
                return;
            };
            let body = pos;
            let Some(head) = bedrock::read_varu32(framed, &mut pos) else {
                return;
            };
            pos = body + len as usize;
            let e = self.sent_stats.entry(head & 0x3ff).or_insert((0, 0));
            (e.0, e.1) = (e.0 + 1, e.1 + (pos - start) as u64);
        }
    }

    /// La part de chaque type de paquet dans ce que le serveur envoie, pour le rapport de
    /// mesures : ce qui pèse sur la connexion des joueurs.
    pub(super) fn sent_report(&self) -> String {
        let seconds = self.sent_since.elapsed().as_secs_f64().max(1.0);
        let players = self.players().len().max(1) as f64;
        let total: u64 = self.sent_stats.values().map(|v| v.1).sum();
        let mut rows: Vec<(&u32, &(u64, u64))> = self.sent_stats.iter().collect();
        rows.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(b.0)));
        let mut text = format!(
            "\nCe que le serveur envoie (avant compression ; le terrain est compté compressé)\n  {:.1} Mo en {:.0} s, soit {:.1} Ko/s par joueur\n\n{:<44} {:>12} {:>10} {:>8} {:>16}\n{}\n",
            total as f64 / 1_048_576.0,
            seconds,
            total as f64 / 1024.0 / seconds / players,
            "Paquet envoyé",
            "paquets",
            "Mo",
            "part",
            "Ko/s par joueur",
            "-".repeat(94)
        );
        for (id, (count, bytes)) in rows.into_iter().take(25) {
            let name = match id {
                9 => "texte (chat, messages)",
                10 => "heure",
                12 => "apparition d'un joueur",
                13 => "apparition d'une créature ou entité",
                14 => "retrait d'une entité",
                15 => "apparition d'un objet au sol",
                18 => "position d'une entité (absolue)",
                19 => "position d'un joueur",
                21 => "bloc changé",
                25 => "événement du monde (particules, sons)",
                27 => "événement d'entité",
                29 => "attributs (vie, faim)",
                31 => "objet en main",
                32 => "armure",
                39 => "données d'entité",
                40 => "élan d'une entité",
                44 => "geste (bras, critique)",
                49 => "contenu d'inventaire",
                50 => "case d'inventaire",
                56 => "données de bloc (coffre, panneau)",
                58 => "terrain (chunk)",
                63 => "liste des joueurs",
                111 => "position d'une entité (écart)",
                118 => "particules",
                121 => "zone de terrain chargée",
                123 => "son",
                _ => "",
            };
            text.push_str(&format!(
                "{:<44} {:>12} {:>10.1} {:>7.1}% {:>16.2}\n",
                format!("n° {} {}", id, name),
                count,
                *bytes as f64 / 1_048_576.0,
                *bytes as f64 * 100.0 / total.max(1) as f64,
                *bytes as f64 / 1024.0 / seconds / players
            ));
        }
        text
    }

    /// Met en attente des paquets déjà mis en forme (`frame_packet`) pour un joueur.
    pub(super) fn queue_framed(&mut self, addr: &SocketAddr, framed: &[u8], compression: bool) {
        if timings::is_enabled() {
            self.count_framed(framed);
        }
        if self
            .outbox
            .get(addr)
            .map(|e| e.1 != compression)
            .unwrap_or(false)
        {
            // (la compression vient de changer : ce qui attend part d'abord, tel quel)
            self.flush_outbox(addr);
        }
        let entry = self
            .outbox
            .entry(*addr)
            .or_insert_with(|| (Vec::new(), compression));
        entry.0.extend_from_slice(framed);
        if entry.0.len() >= OUTBOX_FLUSH_AT {
            self.flush_outbox(addr);
        }
    }

    /// Envoie en un lot les paquets en attente d'un joueur.
    pub(super) fn flush_outbox(&mut self, addr: &SocketAddr) {
        if let Some((framed, compression)) = self.outbox.remove(addr) {
            if framed.is_empty() {
                return;
            }
            match self.nether.as_mut() {
                // (mis en lot et compressé sur le fil NetherNet du joueur)
                Some(n) if n.has(addr) => n.send_framed(addr, framed, compression),
                _ => {
                    let batch = bedrock::encode_batch_with(&[], &framed, compression);
                    if self.link.has(addr) {
                        self.link.send(addr, &batch);
                    } else {
                        self.local.send(addr, &batch);
                    }
                }
            }
        }
    }

    /// Envoie les paquets en attente de tous les joueurs.
    pub(super) fn flush_outboxes(&mut self) {
        let addrs: Vec<SocketAddr> = self.outbox.keys().copied().collect();
        for addr in addrs {
            self.flush_outbox(&addr);
        }
    }

    /// Ouvre la signalisation HTTP de NetherNet sur le port TCP du serveur.
    pub(super) fn start_signaling(&mut self) {
        if !self.cfg.http_signaling {
            return;
        }
        if self.cfg.proxy_enabled && !self.link.is_on() {
            self.start_failed = true;
        }
        if self.cfg.proxy_enabled && self.cfg.proxy_only {
            info!("Joueurs admis par le proxy seulement (proxy.only) : signalisation et NetherNet fermés, le serveur n'est pas joignable en direct");
            if !self.link.is_on() {
                self.start_failed = true;
            }
            return;
        }
        let port = self.cfg.port;
        match Signaling::bind(&self.cfg.ip, port) {
            Ok(mut sig) => {
                sig.debug = self.cfg.debug;
                info!("Signalisation NetherNet active sur le port {} (TCP)", port);
                self.signaling = Some(sig);
                self.start_nethernet();
            }
            Err(e) => {
                error!("Signalisation NetherNet impossible sur le port TCP {} ({}) : les jeux récents ne verront pas le serveur", port, e);
                self.start_failed = true;
            }
        }
    }

    /// Ouvre la liaison WebRTC de NetherNet, par laquelle passent les jeux récents.
    pub(super) fn start_nethernet(&mut self) {
        if !NetherNet::AVAILABLE {
            warn!("Basalt est compilé sans le transport NetherNet : les jeux 1.26.60 et plus ne pourront pas entrer");
            return;
        }
        let c = &self.cfg;
        match NetherNet::bind(
            &c.ip,
            c.nethernet_udp_port,
            &c.public_ip,
            &c.identity_domain,
            c.identity_cpk_jwk,
        ) {
            Ok(mut n) => {
                n.max_peers = c.max_players as usize + 32;
                n.debug = c.debug;
                info!(
                    "Transport NetherNet prêt (UDP, port {}) — empreinte de la clé du serveur : {}",
                    c.nethernet_udp_port,
                    n.key_fingerprint()
                );
                // La liaison WebRTC tourne sur son propre fil (voir nethernet_thread)
                self.nether = Some(crate::network::nethernet_thread::NetherNetHandle::start(
                    n,
                    crate::config::nethernet_threads_for(
                        c.nethernet_threads,
                        c.max_players as usize,
                        std::thread::available_parallelism()
                            .map(|n| n.get())
                            .unwrap_or(2),
                    ),
                ));
            }
            Err(e) => {
                error!("Transport NetherNet indisponible : {}", e);
                self.start_failed = true;
            }
        }
    }

    /// Envoie les morceaux de packs en attente, au rythme de chaque joueur : au plus
    /// PACK_CHUNKS_PER_TICK par tick, et seulement si ce qui attend encore de partir vers lui
    /// (file NetherNet, ou liaison du proxy) reste sous PACK_BACKLOG_MAX. La file NetherNet
    /// est lue à jour (`NetherNetHandle::backlog`) : `slow`, relevé tous les 4 ticks, laisse
    /// passer plusieurs Mo entre deux relevés.
    pub(super) fn pack_upload_tick(&mut self) {
        let waiting: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| !c.pack_queue.is_empty())
            .map(|(a, _)| *a)
            .collect();
        for addr in waiting {
            let nether = match self.nether.as_ref() {
                Some(n) if n.has(&addr) => n.backlog(&addr),
                _ => 0,
            };
            let backlog = nether + self.link.backlog(&addr);
            if backlog >= PACK_BACKLOG_MAX {
                continue;
            }
            for _ in 0..PACK_CHUNKS_PER_TICK {
                let Some((id, index)) = self
                    .clients
                    .get_mut(&addr)
                    .and_then(|c| c.pack_queue.pop_front())
                else {
                    break;
                };
                self.send_pack_chunk(&addr, &id, index);
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.join_progress = Instant::now();
                }
            }
        }
    }

    /// Un morceau de pack demandé par le jeu.
    pub(super) fn send_pack_chunk(&mut self, addr: &SocketAddr, id: &str, index: u32) {
        // Le cas courant : le morceau tout prêt (voir prepare_pack_batches)
        let ready = self.pack_batches.get().and_then(|batches| {
            let at = self.packs.iter().position(|p| p.wire_id() == id)?;
            batches.get(at)?.get(index as usize).cloned()
        });
        let compressed = self
            .clients
            .get(addr)
            .map(|c| c.compression)
            .unwrap_or(false);
        if let Some(batch) = ready.filter(|_| compressed) {
            self.net_send(addr, &batch);
            return;
        }
        let chunk = self
            .packs
            .iter()
            .find(|p| p.wire_id() == id || p.uuid == id)
            .and_then(|p| {
                p.chunk(index).map(|(offset, data)| {
                    bedrock::resource_pack_chunk_data(id, index, offset, data)
                })
            });
        match chunk {
            Some(packet) => self.send(addr, bedrock::ID_RESOURCE_PACK_CHUNK_DATA, &packet),
            None => {
                if self.cfg.debug {
                    debug!(
                        "{} : morceau {} du pack {} demandé, mais il n'existe pas",
                        addr, index, id
                    );
                }
            }
        }
    }

    /// Emballe et compresse une fois pour toutes, sur un fil à part, chaque morceau de chaque
    /// pack de ressources : la boucle principale n'a plus qu'à les copier quand un joueur les
    /// télécharge (et ils ne chassent plus les gros paquets du cache des envois).
    pub(super) fn prepare_pack_batches(&mut self) {
        self.pack_batches = Arc::new(std::sync::OnceLock::new());
        if self.packs.is_empty() {
            return;
        }
        let packs: Vec<(String, Arc<Vec<u8>>)> = self
            .packs
            .iter()
            .map(|p| (p.wire_id(), p.data.clone()))
            .collect();
        let target = self.pack_batches.clone();
        let spawned = std::thread::Builder::new()
            .name("packs".into())
            .spawn(move || {
                let batches = packs
                    .iter()
                    .map(|(id, data)| {
                        data.chunks(crate::utils::packs::CHUNK_SIZE)
                            .enumerate()
                            .map(|(i, part)| {
                                let body = bedrock::resource_pack_chunk_data(
                                    id,
                                    i as u32,
                                    (i * crate::utils::packs::CHUNK_SIZE) as u64,
                                    part,
                                );
                                bedrock::encode_packet_with(
                                    bedrock::ID_RESOURCE_PACK_CHUNK_DATA,
                                    &body,
                                    true,
                                    crate::utils::deflate::Level::Best,
                                )
                            })
                            .collect()
                    })
                    .collect();
                let _ = target.set(batches);
            });
        if spawned.is_err() {
            warn!("Packs de ressources : préparation en arrière-plan impossible, ils seront compressés à la demande");
        }
    }

    /// Envoi d'un lot, après les paquets qui attendaient (l'ordre est gardé).
    pub(super) fn net_send(&mut self, addr: &SocketAddr, packet: &[u8]) {
        if self.outbox.contains_key(addr) {
            self.flush_outbox(addr);
        }
        self.net_send_now(addr, packet);
    }

    /// Envoi par NetherNet, ou par le transport de test.
    pub(super) fn net_send_now(&mut self, addr: &SocketAddr, packet: &[u8]) {
        match self.nether.as_mut() {
            // NetherNet transporte les lots sans leur octet 0xfe de tête
            Some(n) if n.has(addr) => n.send(addr, &packet[1..]),
            _ if self.link.has(addr) => self.link.send(addr, packet),
            _ => self.local.send(addr, packet),
        }
    }

    /// Fermeture, coupure et limites de jeu : même chose, sur le bon réseau.
    pub(super) fn net_close(&mut self, addr: &SocketAddr, delay: Duration) {
        // (le message de départ et ce qui le précède partent avant la fermeture)
        self.flush_outbox(addr);
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.close(addr, delay),
            _ if self.link.has(addr) => {
                // (fin normale : le proxy fait partir le joueur au lieu de le ramener au lobby)
                self.link.control(addr, &crate::proxy_link::Control::Close);
                self.link.close(addr, delay)
            }
            _ => self.local.close(addr, delay),
        }
    }

    pub(super) fn net_abort(&mut self, addr: &SocketAddr, reason: &'static str) {
        self.outbox.remove(addr);
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.abort(addr, reason),
            _ if self.link.has(addr) => self.link.abort(addr, reason),
            _ => self.local.abort(addr, reason),
        }
    }

    pub(super) fn net_set_game_limits(&mut self, addr: &SocketAddr) {
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.set_game_limits(addr),
            _ if self.link.has(addr) => self.link.set_game_limits(addr),
            _ => self.local.set_game_limits(addr),
        }
    }

    /// Demande d'entrée d'un joueur : vérifie son identité, puis ouvre la liaison WebRTC.
    pub(super) fn on_join_request(&mut self, req: Request) {
        let offer = match std::str::from_utf8(&req.body) {
            Ok(text) => text.to_string(),
            Err(_) => return req.respond(400, "text/plain", b"invalid offer"),
        };
        if self.cfg.debug {
            let _ = std::fs::create_dir_all("logs");
            let _ = std::fs::write("logs/last-offer.sdp", &req.body);
        }
        if self.nether.is_none() {
            info!(
                "{} : demande de connexion NetherNet refusée (transport indisponible)",
                req.addr
            );
            return req.respond(503, "text/plain", b"NetherNet transport not available");
        }
        // Joueurs simulés (local-bots dans basalt.yml) : ils arrivent tous de cette machine, sans compte
        // ou d'une autre machine s'ils présentent la clé du serveur (bot-key, « ?bots=<clé> »)
        let keyed = bot_key_ok(&self.cfg.bot_key, req.param("bots"));
        let local_bots = (self.cfg.local_bots && req.addr.ip().is_loopback()) || keyed;
        // Limite de connexions par adresse
        // (les joueurs simulés entrés avec la clé ne comptent pas : lancés depuis la machine
        // du propriétaire, ils lui fermaient la porte de son propre serveur — « monde plein »)
        let same_ip = self
            .clients
            .keys()
            .filter(|a| a.ip() == req.addr.ip() && !self.bot_sessions.contains_key(a))
            .count();
        if same_ip >= self.cfg.max_per_ip && !local_bots {
            // (dit dans le journal : le jeu, lui, n'affiche que « monde plein »)
            let now = Instant::now();
            if self
                .join_refused_at
                .map(|at| now.duration_since(at) >= Duration::from_secs(10))
                .unwrap_or(true)
            {
                self.join_refused_at = Some(now);
                warn!("{} : déjà {} connexions depuis cette adresse (max-connections-per-ip), demande refusée", req.addr.ip(), same_ip);
            }
            return req.respond(503, "text/plain", b"too many connections");
        }
        // Et de demandes par adresse : sans cela, une seule machine remplissait la file des
        // liaisons en préparation et fermait la porte à tout le monde. Jugé avant de vérifier
        // l'identité, qui coûte du calcul.
        if !local_bots
            && !join_allowed(
                &mut self.join_recent,
                req.addr.ip(),
                Instant::now(),
                self.cfg.max_per_ip * 4,
            )
        {
            // (une ligne toutes les 10 secondes au plus : une avalanche ne noie pas le journal)
            let now = Instant::now();
            if self
                .join_refused_at
                .map(|at| now.duration_since(at) >= Duration::from_secs(10))
                .unwrap_or(true)
            {
                self.join_refused_at = Some(now);
                warn!(
                    "{} : trop de demandes de connexion en peu de temps, refusées",
                    req.addr.ip()
                );
            }
            return req.respond(429, "text/plain", b"too many requests");
        }
        // (jugée après la limite ci-dessus : on ne cherche pas la clé à tâtons)
        if req.param("bots").is_some() && !keyed {
            warn!("{} : clé de joueurs simulés refusée", req.addr.ip());
            return req.respond(403, "text/plain", b"bot key rejected");
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        // Identité : le jeton Xbox et la signature qui le lie à la liaison chiffrée
        let mut cpk = None;
        // (un joueur simulé local n'a pas d'identité : son offre passe sans, et son login
        // sera traité comme celui d'un bot — pseudo en « Bot… » exigé)
        if self.cfg.xbox_auth && !(local_bots && sdp_identity(&offer).is_none()) {
            let keys = match &self.auth_keys {
                Some(k) => k.clone(),
                None => return req.respond(503, "text/plain", b"authentication keys not ready"),
            };
            let identity = match sdp_identity(&offer) {
                Some(i) => i,
                None => {
                    warn!("{} : offre sans identité Xbox, refusée", req.addr);
                    return req.respond(403, "text/plain", b"identity required");
                }
            };
            match auth::verify_offer(identity, &sdp_fingerprints(&offer), &keys, now) {
                Ok(id) => {
                    if self.cfg.debug {
                        debug!(
                            "[nethernet] {} : identité de {} vérifiée",
                            req.addr, id.name
                        );
                    }
                    cpk = Some(id.cpk);
                }
                Err(AuthError::UnknownKey) => {
                    if let Some(f) = &self.key_fetcher {
                        f.refresh();
                    }
                    warn!(
                        "{} : jeton signé par une clé inconnue, mise à jour des clés demandée",
                        req.addr
                    );
                    return req.respond(503, "text/plain", b"authentication keys not ready");
                }
                Err(e) => {
                    warn!("{} : identité de l'offre refusée ({:?})", req.addr, e);
                    return req.respond(403, "text/plain", b"identity rejected");
                }
            }
        }
        let local_ip = match req.local_ip {
            Some(ip) => ip,
            None => return req.respond(503, "text/plain", b"no local address"),
        };
        let clean = sdp_without_identity(&offer);
        // La session est désignée par l'adresse de la demande (TCP). Le système réutilise ces
        // numéros de port : une nouvelle demande peut arriver de l'adresse d'un joueur déjà en
        // jeu — elle prenait alors sa place et le coupait (« retry », 86 départs à 800 bots).
        // Elle reçoit dans ce cas un autre numéro, libre, à la même adresse IP.
        let key = self.free_session_key(req.addr);
        if keyed {
            // (les sessions restées sans suite sont oubliées après deux minutes)
            let now = Instant::now();
            let clients = &self.clients;
            self.bot_sessions.retain(|a, at| {
                clients.contains_key(a) || now.duration_since(*at) < Duration::from_secs(120)
            });
            self.bot_sessions.insert(key, now);
        }
        let result = match self.nether.as_mut() {
            Some(n) => n.accept(key, local_ip, &clean, cpk, now),
            None => Err((503, "NetherNet transport not available")),
        };
        match result {
            // La session se prépare sur un fil à part : la réponse partira de `answer_joins`
            Ok(()) => {
                self.join_waiting.insert(key, req);
            }
            Err((status, why)) => {
                warn!(
                    "{} : demande de connexion NetherNet refusée ({})",
                    req.addr, why
                );
                req.respond(status, "text/plain", why.as_bytes());
            }
        }
    }

    /// Adresse libre pour désigner une nouvelle session (voir `on_join_request`).
    pub(super) fn free_session_key(&self, asked: SocketAddr) -> SocketAddr {
        let taken = |s: &Self, a: &SocketAddr| {
            s.client_anywhere(a).is_some()
                || s.join_waiting.contains_key(a)
                || s.nether.as_ref().map(|n| n.in_use(a)).unwrap_or(false)
        };
        if !taken(self, &asked) {
            return asked;
        }
        // (des numéros qu'aucun système n'attribue aux connexions sortantes : sous 1024)
        for port in 1..1024u16 {
            let key = SocketAddr::new(asked.ip(), port);
            if !taken(self, &key) {
                return key;
            }
        }
        asked
    }

    /// Répond aux demandes d'entrée dont la session WebRTC est prête.
    pub(super) fn answer_joins(&mut self) {
        let done = match self.nether.as_mut() {
            Some(n) => n.prepared(),
            None => return,
        };
        for (key, result) in done {
            let req = match self.join_waiting.remove(&key) {
                Some(r) => r,
                None => continue,
            };
            match result {
                Ok(answer) => {
                    info!(
                        "{} : demande de connexion NetherNet acceptée, liaison en cours",
                        key
                    );
                    if self.cfg.debug {
                        let _ = std::fs::write("logs/last-answer.sdp", answer.as_bytes());
                    }
                    req.respond(200, "application/sdp", answer.as_bytes());
                }
                Err((status, why)) => {
                    warn!("{} : demande de connexion NetherNet refusée ({})", key, why);
                    req.respond(status, "text/plain", why.as_bytes());
                }
            }
        }
    }

    /// Traite les requêtes HTTP du jeu : informations du serveur et demandes de connexion.
    pub(super) fn poll_signaling(&mut self) {
        let requests = match self.signaling.as_mut() {
            Some(sig) => sig.poll(),
            None => return,
        };
        for req in requests {
            if self.cfg.debug {
                debug!(
                    "[signalisation] {} : {} {}{}{}",
                    req.addr,
                    crate::log::clean(&req.method, 8),
                    crate::log::clean(&req.path, 80),
                    if req.query.is_empty() { "" } else { "?" },
                    crate::log::clean(&req.query, 120)
                );
            }
            let join = req.path == "/v1/join" || req.path == "/v1/join/";
            if join && req.method == "GET" {
                // Le jeu annonce sa version : on lui répond dans la sienne si elle est acceptée.
                let asked: Option<i32> = req.param("protocol").and_then(|p| p.parse().ok());
                let (protocol, version) = match asked {
                    Some(p) if p >= self.cfg.min_protocol && p <= self.cfg.max_protocol => {
                        let v = req.param("version").unwrap_or("");
                        let sane = !v.is_empty()
                            && v.len() <= 16
                            && v.bytes().all(|b| b.is_ascii_digit() || b == b'.');
                        (
                            p,
                            if sane {
                                v.to_string()
                            } else {
                                self.cfg.game_version.clone()
                            },
                        )
                    }
                    _ => (self.cfg.protocol, self.cfg.game_version.clone()),
                };
                let body = format!(
                    "{{\"name\":{},\"protocol\":{},\"version\":{},\"level\":{},\"players\":{},\"maxPlayers\":{},\"gameType\":{}}}",
                    json_string(&self.motd),
                    protocol,
                    json_string(&version),
                    json_string(&self.cfg.world_name),
                    self.players().len(),
                    self.cfg.max_players,
                    GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival).bedrock_id()
                );
                req.respond(200, "application/json", body.as_bytes());
            } else if req.path.starts_with("/v1/join/") && req.method == "POST" {
                self.on_join_request(req);
            } else if join || req.path.starts_with("/v1/join/") {
                req.respond(405, "text/plain", b"");
            } else {
                req.respond(404, "text/plain", b"");
            }
        }
    }

    /// Paquet relevé auprès du serveur officiel pour la version de ce joueur, s'il existe
    /// et que le jeu ne l'a pas refusé.
    /// Envoie un paquet relevé auprès du serveur officiel, déjà compressé s'il est gros.
    /// Faux s'il n'y en a pas pour la version du joueur.
    pub(super) fn send_captured(&mut self, addr: &SocketAddr, id: u32) -> bool {
        if self.items_level != 2 || self.refused_captured.contains(&id) {
            return false;
        }
        let (protocol, compression) = match self.clients.get(addr) {
            Some(c) => (c.protocol, c.compression),
            None => return false,
        };
        if compression {
            if let Some(ready) = self.captured_ready.get(&(protocol, id)).cloned() {
                if self.cfg.debug {
                    debug!(
                        "[paquets] -> {} : id {} (relevé, {} octets compressés)",
                        addr,
                        id,
                        ready.len()
                    );
                }
                self.net_send(addr, &ready);
                return true;
            }
        }
        match self.captured(addr, id) {
            Some(body) => {
                self.send(addr, id, &body);
                true
            }
            None => false,
        }
    }

    /// Ce paquet relevé sur un vrai serveur peut-il être envoyé à ce joueur ?
    pub(super) fn has_captured(&self, addr: &SocketAddr, id: u32) -> bool {
        self.items_level == 2
            && !self.refused_captured.contains(&id)
            && self
                .clients
                .get(addr)
                .and_then(|c| self.captured.get(&c.protocol))
                .map(|m| m.contains_key(&id))
                .unwrap_or(false)
    }

    /// Paquet relevé, si le jeu ne l'a pas refusé et que la version du joueur correspond.
    pub(super) fn captured(&self, addr: &SocketAddr, id: u32) -> Option<Vec<u8>> {
        if self.items_level != 2 || self.refused_captured.contains(&id) {
            return None;
        }
        let protocol = self.clients.get(addr)?.protocol;
        self.captured.get(&protocol)?.get(&id).cloned()
    }

    /// Charge `data/<protocole>/packets/*.bin`.
    pub(super) fn load_captured(&mut self, dir: &std::path::Path) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        for entry in entries.flatten() {
            let protocol: i32 = match entry.file_name().to_string_lossy().parse() {
                Ok(p) => p,
                Err(_) => continue,
            };
            let mut found = HashMap::new();
            for (id, name) in crate::tools::capture::WANTED.iter() {
                if *id == bedrock::ID_START_GAME
                    || *id == bedrock::ID_AVAILABLE_COMMANDS
                    || *id == bedrock::ID_ADD_PLAYER
                    || *id == 63
                    || *id == bedrock::ID_ADD_ITEM_ACTOR
                    || *id == 19
                    || *id == 161
                {
                    continue; // propre au monde du serveur officiel
                }
                if let Ok(body) =
                    std::fs::read(entry.path().join("packets").join(format!("{}.bin", name)))
                {
                    if !body.is_empty() && body.len() < 64 * 1024 * 1024 {
                        found.insert(*id, body);
                    }
                }
            }
            if !found.is_empty() {
                info!("Données relevées auprès du serveur officiel pour le protocole {} : {} paquets (recettes, objets, biomes…)", protocol, found.len());
                // Compressés une fois pour toutes (plus d'un mégaoctet par connexion sinon)
                if self.cfg.network_compression {
                    for (id, body) in &found {
                        if body.len() >= CACHE_FROM {
                            self.captured_ready.insert(
                                (protocol, *id),
                                Arc::new(bedrock::encode_packet_with(
                                    *id,
                                    body,
                                    true,
                                    crate::utils::deflate::Level::Best,
                                )),
                            );
                        }
                    }
                }
                // Recettes du tailleur de pierre : le jeu ne cite que leur numéro
                if let Some(packet) = found.get(&52) {
                    self.crafting_vanilla.insert(protocol, packet.clone());
                }
                if let (Some(d), Some(packet)) = (&self.data, found.get(&52)) {
                    let ids = d.recipes.cut_net_ids(packet);
                    if !ids.is_empty() {
                        self.cut_ids.insert(protocol, ids);
                    }
                }
                self.captured.insert(protocol, found);
            }
        }
    }

    /// Fait tourner le serveur jusqu'à `stop`, la commande `stop` ou un plugin.
    /// Chiffre un pack de `resource_packs/`, en arrière-plan (un gros pack prend plusieurs
    /// secondes). Écrit `<nom>-chiffre.mcpack` et sa clé à côté ; l'original n'est pas touché.
    pub(super) fn encrypt_pack_file(&self, file: &str) -> Result<(), String> {
        // (un simple nom de fichier : rien qui sorte du dossier des packs)
        if file.is_empty()
            || file.len() > 128
            || file.contains(['/', '\\'])
            || file.contains("..")
            || file.starts_with('.')
        {
            return Err(
                "donnez le nom d'un fichier du dossier resource_packs/, sans chemin".into(),
            );
        }
        let path = self.cfg.root.join("resource_packs").join(file);
        if !path.is_file() {
            return Err(format!(
                "resource_packs/{} introuvable",
                crate::log::clean(file, 128)
            ));
        }
        let shown = file.to_string();
        std::thread::Builder::new()
            .name("chiffrement".into())
            .spawn(move || match crate::utils::pack_crypt::encrypt_file(&path) {
                Ok((out, count)) => {
                    let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    info!("Pack chiffré : resource_packs/{} ({} fichiers chiffrés), clé dans {}.key", name, count, name);
                    info!("Pour l'envoyer aux joueurs : mettez {} dans resource_packs.yml à la place de {}, puis redémarrez", name, shown);
                }
                Err(e) => warn!("Chiffrement de {} : {}", shown, e),
            })
            .map(|_| ())
            .map_err(|e| format!("impossible de lancer le chiffrement : {}", e))
    }
}
