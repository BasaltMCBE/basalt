//! Connexion d'un joueur : authentification Xbox, login, chargement et enregistrement de
//! ses données, contrôles de délai, départ, expulsion.

use super::*;

impl Server {
    /// Charge les clés de vérification Xbox et lance leur mise à jour en tâche de fond.
    pub(super) fn start_auth(&mut self) {
        if !self.cfg.xbox_auth {
            warn!("Authentification Xbox désactivée (xbox-auth=off) : les pseudos ne sont pas vérifiés");
            return;
        }
        if !self.cfg.auth_keys_file.is_empty() {
            match KeySet::load(Path::new(&self.cfg.auth_keys_file)) {
                Ok(k) => {
                    info!(
                        "Authentification Xbox : {} clé(s) lue(s) dans {}",
                        k.len(),
                        self.cfg.auth_keys_file
                    );
                    self.auth_keys = Some(Arc::new(k));
                }
                Err(e) => error!(
                    "Authentification Xbox : {} — aucun joueur ne pourra se connecter",
                    e
                ),
            }
            return;
        }
        let cache = Path::new("auth-keys.json");
        if let Ok(k) = KeySet::load(cache) {
            info!(
                "Authentification Xbox : {} clé(s) reprise(s) du cache",
                k.len()
            );
            self.auth_keys = Some(Arc::new(k));
        }
        self.key_fetcher = Some(KeyFetcher::spawn(
            self.cfg.game_version.clone(),
            cache.to_path_buf(),
        ));
    }

    /// Clés Xbox téléchargées en arrière-plan : à prendre si elles sont arrivées.
    pub(super) fn poll_auth(&mut self) {
        let result = match &self.key_fetcher {
            Some(f) => f.poll(),
            None => return,
        };
        match result {
            Some(Ok(keys)) => {
                if self.auth_keys.is_none() || !self.last_key_error.is_empty() {
                    info!(
                        "Authentification Xbox prête : {} clé(s) de vérification",
                        keys.len()
                    );
                }
                self.last_key_error.clear();
                self.auth_keys = Some(Arc::new(keys));
            }
            Some(Err(e)) => {
                if e != self.last_key_error {
                    let effect = if self.auth_keys.is_some() {
                        "les clés en cache restent utilisées"
                    } else {
                        "les joueurs sont refusés en attendant"
                    };
                    warn!(
                        "Clés d'authentification Xbox indisponibles ({}) ; {}",
                        e, effect
                    );
                    self.last_key_error = e;
                }
            }
            None => {}
        }
    }

    /// Compte Xbox vérifié du joueur en jeu sous ce pseudo, dans n'importe quel monde (`None`
    /// s'il n'est pas en jeu ou si son compte n'a pas été vérifié). Les opérateurs, la liste
    /// blanche, les groupes et les bannissements suivent ce compte plutôt que le pseudo.
    pub(crate) fn verified_xuid(&self, name: &str) -> Option<String> {
        let found = |c: &Client| {
            c.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name.trim()))
        };
        self.clients
            .values()
            .find(|c| found(c))
            .or_else(|| {
                self.realms
                    .values()
                    .find_map(|r| r.clients.values().find(|c| found(c)))
            })
            .map(|c| c.xuid.clone())
            .filter(|x| !x.is_empty())
    }

    /// Un joueur au compte Xbox vérifié arrive : les listes où il est inscrit (opérateurs,
    /// liste blanche, groupes) suivent son pseudo actuel, et ses inscriptions par pseudo seul
    /// sont liées à son compte.
    pub(super) fn remember_account(&mut self, name: &str, xuid: &str) {
        for (list, file) in [
            (&mut self.ops, "ops.txt"),
            (&mut self.whitelist, "white-list.txt"),
        ] {
            match list.remember(name, xuid) {
                Ok(Some(old)) => info!(
                    "{} : « {} » s'appelle maintenant « {} » (même compte Xbox), entrée mise à jour",
                    file, old, name
                ),
                Ok(None) => {}
                Err(e) => warn!("{} non enregistré : {}", file, e),
            }
        }
        if self.groups.remember(name, xuid) {
            self.refresh_groups_snap();
            if let Err(e) = self.groups.save() {
                warn!("permissions.yml non enregistré : {}", e);
            }
        }
    }

    /// Charge le joueur et le place où il apparaîtra : là où il s'était arrêté, ou au point
    /// d'apparition. Rend la position et le regard (lacet, tangage).
    pub(super) fn place_for_spawn(&mut self, addr: &SocketAddr) -> ((f32, f32, f32), f32, f32) {
        // Le joueur est chargé dès maintenant : il apparaît directement là où il
        // s'était arrêté, sans qu'il faille le déplacer après coup
        self.load_player(addr);
        let spawn = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .filter(|d| d.has_pos && d.pos.0.abs() < 3.0e7 && d.pos.2.abs() < 3.0e7)
            // Hauteur exacte, même dans un trou creusé sous le niveau du sol
            .map(|d| (d.pos.0, d.pos.1.clamp(-64.0 + 1.62, 400.0), d.pos.2))
            // Un peu enfoncé (parti en selle, bloc posé depuis) : il remonte jusqu'à
            // 8 blocs pour trouver de la place, au même endroit
            .and_then(|p| {
                let (x, z) = (p.0.floor() as i32, p.2.floor() as i32);
                let feet = (p.1 - 1.62 + 0.01).floor() as i32;
                (0..=8)
                    .map(|up| feet + up)
                    .find(|&y| {
                        !self.blocks_movement(self.world.get(x, y, z))
                            && !self.blocks_movement(self.world.get(x, y + 1, z))
                    })
                    .map(|y| {
                        if y == feet {
                            p
                        } else {
                            (p.0, y as f32 + 1.62, p.2)
                        }
                    })
            })
            // Position enregistrée dans un autre monde (ou bouchée depuis) : un joueur
            // n'apparaît jamais coincé dans la roche
            ;
        // Première visite : autour du point d'apparition (règle spawnRadius)
        let first = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| !d.has_pos)
            .unwrap_or(true);
        let mode = self
            .clients
            .get(addr)
            .map(|c| c.mode)
            .unwrap_or(GameMode::Survival);
        let spawn = match spawn {
            Some(p) => p,
            None if first => self.spread_spawn(mode),
            None => self.spawn_point(),
        };
        // Il regarde aussi dans la direction où il regardait en partant
        let (yaw, pitch) = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| d.rotation)
            .unwrap_or((0.0, 0.0));
        if let Some(c) = self.clients.get_mut(addr) {
            c.pos = spawn;
            c.yaw = yaw;
            c.head_yaw = yaw;
            c.pitch = pitch;
        }
        (spawn, yaw, pitch)
    }

    /// Chargement d'un joueur à son entrée (ou initialisation à sa première visite).
    /// Renvoie vrai s'il vient pour la première fois.
    pub(super) fn load_player(&mut self, addr: &SocketAddr) -> bool {
        let (name, xuid) = match self.clients.get(addr) {
            Some(c) if c.data.is_none() => match &c.name {
                // (`xuid` n'est rempli que pour un compte Xbox vérifié : le fichier d'un
                // joueur non vérifié reste rangé à son pseudo)
                Some(n) => (n.clone(), c.xuid.clone()),
                None => return false,
            },
            _ => return false,
        };
        // Les données d'un joueur appartiennent au serveur, pas à un monde : elles sont rangées
        // dans `players/`, à côté de server.properties (comme ops.txt et la liste blanche).
        let dir = self.cfg.root.clone();
        let old_dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let now = Self::now_unix();
        // Sa dernière sauvegarde (départ juste avant) peut être encore en cours d'écriture :
        // on l'attend, pour ne pas relire un fichier dépassé
        // (seulement si c'est bien la sienne qui attend : patienter derrière la sauvegarde
        // périodique de tous les joueurs figeait le serveur une demi-seconde à chaque arrivée)
        let mine = self
            .saving
            .lock()
            .map(|s| s.contains(&name.to_lowercase()))
            .unwrap_or(true);
        if mine && crate::background::DISK.pending() > 0 {
            let _t = timings::scope("Connexion — attente d'une sauvegarde en cours");
            crate::background::DISK.flush(Duration::from_secs(5));
        }
        let mut moved = false;
        let found = match PlayerData::load_for(&dir, &name, &xuid) {
            // Rien ici : peut-être un fichier d'avant, rangé dans le dossier du monde
            Ok(None) if old_dir != dir => {
                let old = PlayerData::load(&old_dir, &name).map(|found| {
                    found.map(|mut d| {
                        d.xuid = xuid.clone();
                        d
                    })
                });
                moved = matches!(old, Ok(Some(_)));
                old
            }
            other => other,
        };
        let (mut data, fresh) = match found {
            Ok(Some(d)) => {
                if moved {
                    // Repris de l'ancien emplacement : réenregistré au nouveau, l'ancien est retiré
                    match d.save(&dir) {
                        Ok(()) => {
                            let old = PlayerData::path(&old_dir, &name);
                            let _ = std::fs::remove_file(&old);
                            let _ = std::fs::remove_file(old.with_extension("nbt"));
                            let _ = std::fs::remove_file(old.with_extension("txt"));
                            // Le dossier disparaît s'il est vide (sans effet sinon)
                            let _ = std::fs::remove_dir(old_dir.join("players"));
                            info!(
                                "Données de {} déplacées du dossier du monde vers players/",
                                name
                            );
                        }
                        Err(e) => warn!(
                            "Données de {} : déplacement vers players/ impossible ({})",
                            name, e
                        ),
                    }
                }
                (d, false)
            }
            Ok(None) => (PlayerData::new(&name, now), true),
            Err(e) => {
                warn!(
                    "Données de {} illisibles ({}) : le joueur repart de zéro",
                    name, e
                );
                (PlayerData::new(&name, now), true)
            }
        };
        data.name = name.clone();
        data.xuid = xuid;
        data.last_played = now;
        // Parti mort (fichier d'une version précédente, ou arrêt brutal) : il revient en pleine santé
        if data.is_dead() {
            data.health = data.max_health;
        }
        // Le joueur retrouve le mode de jeu qu'il avait en partant
        let saved_mode = data.game_type;
        // Inventaire : les objets sont retrouvés par leur nom
        let items: Vec<(String, usize, inventory::ItemStack)> = data
            .items
            .iter()
            .filter_map(|(container, slot, item, count)| {
                let id = self.item_id(item)?;
                // Variante et usure enregistrées avec l'objet
                let (meta, damage, ench) = data
                    .kinds
                    .iter()
                    .find(|k| k.0 == *container && k.1 == *slot)
                    .map(|k| (k.2, k.3, k.4))
                    .unwrap_or((0, 0, 0));
                // … et son nom, s'il en porte un
                let label = data
                    .labels
                    .iter()
                    .find(|l| l.0 == *container && l.1 == *slot)
                    .map(|l| crate::item::label::intern(&l.2, &l.3))
                    .unwrap_or(0);
                Some((
                    container.clone(),
                    *slot as usize,
                    inventory::ItemStack {
                        id,
                        count: *count,
                        net_id: 0,
                        meta,
                        damage,
                        ench: crate::item::Ench(ench),
                        label,
                    },
                ))
            })
            .collect();
        if let Some(c) = self.clients.get_mut(addr) {
            for (container, slot, stack) in items {
                // Sac et barre à leur place, armure et seconde main sur le joueur
                match container.as_str() {
                    "main" => c.inv.restore_kind(slot, stack),
                    other => c.inv.restore_worn_kind(other, slot, stack),
                }
                c.inv_touched = true;
            }
            if let (Some(mode), false) = (saved_mode, fresh) {
                c.mode = GameMode::from_save_id(mode);
            }
            c.data = Some(data);
            c.first_visit = fresh;
        }
        // Son monde : celui où il s'était arrêté s'il est ouvert, sinon le monde principal
        // (à son point d'apparition : sa position enregistrée était celle d'un autre monde)
        let saved = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| d.world.clone())
            .unwrap_or_default();
        // Réglage `join-at-spawn` (lobby) : chaque connexion arrive au point d'apparition du
        // monde principal, quel que soit l'endroit où le joueur s'était arrêté
        if self.cfg.join_at_spawn {
            if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.has_pos = false;
            }
            return fresh;
        }
        if !fresh && !saved.is_empty() && saved != self.realm {
            if self.world_names().contains(&saved) {
                if let Some(c) = self.clients.remove(addr) {
                    self.homes.insert(*addr, saved.clone());
                    self.enter(&saved);
                    self.clients.insert(*addr, c);
                }
            } else if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.has_pos = false;
            }
        }
        fresh
    }

    /// État à jour d'un joueur, prêt à être enregistré.
    pub(super) fn snapshot_player(&self, c: &Client) -> Option<PlayerData> {
        let mut d = c.data.clone()?;
        d.selected = c.inv.selected.min(8);
        // Les effets en cours partent avec lui, pour le temps qu'il leur reste (la mort les efface)
        d.absorption = if c.dead.is_some() { 0.0 } else { c.absorption };
        d.effects = if c.dead.is_some() {
            Vec::new()
        } else {
            c.effects
                .iter()
                .filter(|e| e.2 > self.tick)
                .flat_map(|e| [e.0, e.1, (e.2 - self.tick).min(i32::MAX as u64) as i32])
                .chain(c.returning.iter().copied())
                .collect()
        };
        if c.joined && c.dead.is_some() {
            // Parti pendant l'écran de mort : il revient au point de réapparition, en pleine santé
            d.pos = self.spawn_point();
            d.health = d.max_health;
            d.has_pos = true;
        } else if c.joined {
            d.pos = c.pos;
            // En selle, la position donnée par son jeu est sous la monture (dans le sol) : il
            // est enregistré debout à la place de sa monture
            if let Some(m) = c.riding.and_then(|id| self.mobs.get(&id)) {
                d.pos = (m.pos.0, m.pos.1 + player_eye_height(), m.pos.2);
            }
            d.rotation = (c.yaw.rem_euclid(360.0), c.pitch.clamp(-90.0, 90.0));
            d.has_pos = true;
        }
        d.last_played = Self::now_unix();
        d.game_type = Some(c.mode.save_id());
        // Dossier du monde, comme PocketMine le note
        d.world = std::path::Path::new(&self.cfg.world_dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        d.items.clear();
        d.kinds.clear();
        d.labels.clear();
        let name_of = |id: i16| {
            self.data
                .as_ref()
                .and_then(|g| g.item_by_id(id))
                .map(|i| i.name.clone())
        };
        let groups: [(&str, &[inventory::ItemStack]); 4] = [
            ("main", &c.inv.main.slots),
            ("armor", &c.inv.armor.slots),
            ("offhand", &c.inv.offhand.slots),
            ("ender", &c.inv.ender),
        ];
        for (container, slots) in groups {
            for (i, s) in slots.iter().enumerate() {
                if !s.is_empty() {
                    if let Some(item) = name_of(s.id) {
                        d.items
                            .push((container.to_string(), i as u8, item, s.count));
                        if s.meta != 0 || s.damage != 0 || !s.ench.is_empty() {
                            d.kinds.push((
                                container.to_string(),
                                i as u8,
                                s.meta,
                                s.damage,
                                s.ench.0,
                            ));
                        }
                        if let Some((name, lore)) = crate::item::label::get(s.label) {
                            d.labels.push((container.to_string(), i as u8, name, lore));
                        }
                    }
                }
            }
        }
        Some(d)
    }

    /// Sauvegarde d'un joueur : l'état est relevé ici, l'écriture se fait sur le fil des écritures.
    pub(super) fn store_player(&self, c: &Client) {
        if let Some(d) = self.snapshot_player(c) {
            let root = self.cfg.root.clone();
            // Noté « en cours d'écriture » jusqu'à la fin : s'il revient entre-temps, son
            // chargement attendra ce fichier
            let key = d.name.to_lowercase();
            let saving = self.saving.clone();
            if let Ok(mut s) = saving.lock() {
                s.insert(key.clone());
            }
            crate::background::DISK.run(move || {
                if let Err(e) = d.save(&root) {
                    warn!("Sauvegarde de {} impossible : {}", d.name, e);
                }
                if let Ok(mut s) = saving.lock() {
                    s.remove(&key);
                }
            });
        }
    }

    /// Sauvegarde de tous les joueurs en jeu (les plugins sont prévenus par l'événement « save »).
    pub(super) fn save_players(&mut self) {
        let names: Vec<String> = self
            .clients
            .values()
            .filter(|c| c.joined && c.data.is_some())
            .filter_map(|c| c.name.clone())
            .collect();
        for name in names {
            self.emit("save", &[LVal::Player(name.clone())]);
            if let Some(c) = self.addr_of(&name).and_then(|a| self.clients.get(&a)) {
                self.store_player(c);
            }
        }
    }

    /// Expulse un joueur d'après son pseudo (sans effet s'il n'est pas en jeu).
    pub(super) fn kick_player(&mut self, name: &str, message: &str) {
        let addr = self
            .clients
            .iter()
            .find(|(_, c)| {
                c.name
                    .as_deref()
                    .map(|n| n.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
            .map(|(a, _)| *a);
        if let Some(a) = addr {
            self.kick(&a, message);
        }
    }

    /// Message de déconnexion, puis fermeture un peu plus tard pour qu'il arrive.
    pub(super) fn kick(&mut self, addr: &SocketAddr, message: &str) {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        let message = &crate::lang::phrase(&lang, message);
        self.send(addr, bedrock::ID_DISCONNECT, &bedrock::disconnect(message));
        self.net_close(addr, Duration::from_millis(1500));
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Done;
        }
    }

    /// Coupe immédiatement un client qui dépasse une limite ou envoie des données invalides.
    pub(super) fn violation(&mut self, addr: &SocketAddr, reason: &'static str) {
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Done;
        }
        self.net_abort(addr, reason);
    }

    /// Ferme les connexions qui traînent sans s'identifier ni entrer en jeu.
    /// Mise au point : toutes les 6 secondes après l'entrée d'un joueur, envoie la sonde
    /// suivante. Le joueur indique à quel moment l'écran de chargement s'est fermé, et le
    /// journal montre ce que le jeu a envoyé après chaque sonde.
    pub(super) fn run_probes(&mut self) {
        if !self.cfg.probes {
            return;
        }
        let tick = self.tick;
        let due: Vec<(SocketAddr, u8, (i32, i32), i32, u64)> = self
            .clients
            .iter_mut()
            .filter(|(_, c)| {
                c.stage == Stage::InGame
                    && c.protocol >= crate::versions::MIN_PROTOCOL
                    && c.probe < bedrock::PROBES
            })
            .filter(|(_, c)| tick >= c.probe_tick + 120)
            .map(|(a, c)| {
                c.probe += 1;
                c.probe_tick = tick;
                (*a, c.probe, c.center, c.radius.min(3).max(1), c.inputs)
            })
            .collect();
        for (addr, probe, center, radius, inputs) in due {
            warn!(
                "{} : sonde {} : {} ({} mouvements reçus jusqu'ici)",
                addr,
                probe,
                bedrock::probe_name(probe),
                inputs
            );
            if let Some((count, payload, flag)) = bedrock::probe_chunk(probe) {
                for (x, z) in Self::chunks_around(center, radius) {
                    let pk = bedrock::level_chunk_probe(x, z, count, &payload, flag);
                    self.send(&addr, bedrock::ID_LEVEL_CHUNK, &pk);
                }
            }
        }
    }

    /// Repère un jeu figé (plus aucun mouvement alors que la liaison tient).
    pub(super) fn watch_freezes(&mut self) {
        let now = Instant::now();
        let mut frozen = Vec::new();
        for (addr, c) in self.clients.iter() {
            if c.protocol < crate::versions::MIN_PROTOCOL
                || c.inputs == 0
                || !(c.stage == Stage::Spawning || c.stage == Stage::InGame)
            {
                continue;
            }
            // Mort : sur l'écran de mort (ou encore dans le tchat), le jeu n'envoie plus de
            // mouvements jusqu'à « Réapparaître ». Ce n'est pas un jeu figé : il restait
            // connecté une minute, puis était coupé.
            if c.dead.is_some() {
                continue;
            }
            if now.duration_since(c.last_input) > self.cfg.freeze_after {
                frozen.push((*addr, c.inputs));
            }
        }
        for (addr, inputs) in frozen {
            warn!(
                "{} : le jeu s'est figé après {} mouvements — expérience {} ({})",
                addr,
                inputs,
                self.experiment,
                experiment_name(self.experiment)
            );
            // (Un gel ne dit rien de sa cause : ne plus en déduire que la liste d'objets est
            // fautive. Ce repli valait pour tout le serveur jusqu'au redémarrage et privait
            // tout le monde du menu créatif et des échanges après un simple jeu en pause.)
            if !self.experiment_locked && self.cfg.debug {
                self.experiment = (self.experiment + 1) % EXPERIMENTS;
                warn!("Prochaine connexion : expérience {} ({}). Relancez le jeu et reconnectez-vous.", self.experiment, experiment_name(self.experiment));
            }
            self.net_abort(&addr, "jeu figé");
            // (la coupure met quelques ticks à revenir du fil réseau : sans cela le même
            // avertissement était écrit à chaque tick d'ici là)
            if let Some(c) = self.clients.get_mut(&addr) {
                c.last_input = now;
            }
        }
    }

    /// Joueurs bloqués trop longtemps à une étape de la connexion : déconnectés.
    pub(super) fn check_deadlines(&mut self) {
        let now = Instant::now();
        let late: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                let age = now.duration_since(c.connected_at);
                match c.stage {
                    Stage::Handshake | Stage::Login | Stage::Authenticating => age > LOGIN_DEADLINE,
                    Stage::Packs | Stage::Spawning => {
                        age > JOIN_DEADLINE_MAX
                            || now.duration_since(c.join_progress) > SPAWN_DEADLINE
                    }
                    _ => false,
                }
            })
            .map(|(a, _)| *a)
            .collect();
        for a in late {
            self.violation(&a, "connexion trop lente");
        }
    }

    /// Le skin classique qui remplace un skin du créateur de personnage (`persona-skins:
    /// false`) : l'image de `persona-replacement`, sinon Steve ou Alex (selon ses bras) du pack
    /// du jeu, sinon un personnage gris.
    pub(super) fn persona_stand_in(&mut self, own: &crate::player::Skin) -> crate::player::Skin {
        let file = self.cfg.persona_replacement.trim().to_string();
        let mut image = None;
        if !file.is_empty() {
            let path = self.cfg.root.join(&file);
            let png = std::fs::metadata(&path)
                .ok()
                .filter(|m| m.len() <= 2 * 1024 * 1024)
                .and_then(|_| std::fs::read(&path).ok());
            image = png.as_deref().and_then(crate::utils::image::decode);
            if image.is_none() {
                warn!(
                    "persona-replacement : {} introuvable ou illisible (PNG de 64 × 64 points attendu)",
                    path.display()
                );
            }
        }
        if image.is_none() {
            let textures = self.textures();
            let png = if own.wide_arms {
                textures.steve()
            } else {
                textures.alex().or_else(|| textures.steve())
            };
            image = png.and_then(|p| crate::utils::image::decode(&p));
        }
        own.persona_stand_in(image)
    }

    /// Suite du login une fois l'identité établie par un fil de travail.
    pub(super) fn finish_login(
        &mut self,
        addr: SocketAddr,
        login: bedrock::Login,
        authenticated: bool,
    ) {
        if self.cfg.debug {
            // Modèle pour l'outil de capture : les données client d'un vrai jeu (skin, appareil).
            // Ce fichier reste sur cette machine.
            if let Some(payload) = login.client_jwt.split('.').nth(1) {
                let _ = std::fs::create_dir_all("logs");
                let _ = std::fs::write("logs/client-data.b64", payload);
            }
        }
        // Apparence du joueur, gardée pour la montrer aux autres (ignorée si elle est incohérente)
        let mut skin = crate::player::Skin::from_client_jwt(&login.client_jwt).map(Arc::new);
        // Skins du créateur de personnage refusés : un skin classique à la place
        if let Some(own) = skin
            .clone()
            .filter(|s| s.persona && !self.cfg.persona_skins)
        {
            skin = Some(Arc::new(self.persona_stand_in(&own)));
            info!(
                "Skin de {} : skin du créateur de personnage remplacé par un skin classique (persona-skins: false)",
                login.name
            );
        }
        if let Some(why) = skin.as_ref().and_then(|s| s.parts_refusal()) {
            info!(
                "Skin de {} : pas de pièces de skin possibles ({})",
                login.name, why
            );
        }
        if let Some(c) = self.clients.get_mut(&addr) {
            c.own_skin = skin.clone();
            c.skin = skin;
            c.lang = login.language.clone();
        }
        let lang = login.language.clone();
        let proto = self.clients.get(&addr).map(|c| c.protocol).unwrap_or(0);
        info!(
            "{} se connecte depuis {} (Bedrock {}, protocole {}, {})",
            login.name,
            addr,
            if login.game_version.is_empty() {
                crate::versions::name(proto)
            } else {
                &login.game_version
            },
            proto,
            if authenticated {
                "compte Xbox vérifié"
            } else {
                "non authentifié"
            }
        );
        // Compte Xbox vérifié : c'est lui, et non le pseudo, qui compte pour les listes (un
        // joueur qui prend l'ancien pseudo d'un opérateur ne devient pas opérateur)
        let xuid = Some(login.xuid.clone()).filter(|x| authenticated && !x.is_empty());
        if let Some(x) = &xuid {
            self.remember_account(&login.name, x);
        }
        let mut refusal = None;
        if let Some(text) = self.ban_refusal(&login.name, xuid.as_deref(), addr.ip(), &lang) {
            info!("{} refusé : banni", login.name);
            refusal = Some(text);
        }
        if refusal.is_none() && !self.is_whitelisted_as(&login.name, xuid.as_deref()) {
            info!("{} refusé : absent de la liste blanche", login.name);
            refusal = Some(crate::lang::tr(&lang, "login.whitelist", &[]));
        }
        if refusal.is_none() {
            let refused = crate::lang::tr(&lang, "login.refused", &[]);
            let out = self.fire(
                "PlayerLoginEvent",
                vec![
                    ("player", Json::Str(login.name.clone())),
                    ("kickMessage", Json::Str(refused.clone())),
                ],
            );
            if cancelled(&out) {
                refusal = Some(text_of(&out, "kickMessage", 256).unwrap_or(refused));
            }
        }
        // Même pseudo déjà en jeu, et les deux arrivent par le proxy : le proxy a déjà
        // remplacé l'ancienne session (compte Xbox vérifié identique), seule la fermeture
        // de l'ancienne liaison n'est pas encore arrivée ici. L'ancien joueur part.
        if refusal.is_none() && self.link.has(&addr) {
            let old = self
                .clients
                .iter()
                .find(|(a, c)| {
                    **a != addr
                        && c.name
                            .as_deref()
                            .map(|n| n.eq_ignore_ascii_case(&login.name))
                            .unwrap_or(false)
                })
                .map(|(a, _)| *a);
            if let Some(old) = old.filter(|o| self.link.has(o)) {
                info!(
                    "{} : remplacé par sa nouvelle connexion au proxy",
                    login.name
                );
                self.net_abort(&old, "remplacé par une nouvelle connexion du joueur");
                self.client_gone(old, None);
            }
        }
        let names = self.players();
        if refusal.is_none() && names.len() >= self.cfg.max_players as usize {
            refusal = Some(crate::lang::tr(&lang, "login.full", &[]));
        }
        // (comparés comme ops.txt et la liste blanche les comparent : « ÉRIC » et « éric »
        // sont le même joueur)
        let wanted = login.name.to_lowercase();
        if refusal.is_none() && names.iter().any(|n| n.to_lowercase() == wanted) {
            refusal = Some(crate::lang::tr(&lang, "login.name_taken", &[]));
        }
        if let Some(message) = refusal {
            info!(
                "{} : connexion refusée ({})",
                login.name,
                crate::log::clean(&message, 200)
            );
            self.kick(&addr, &message);
            return;
        }
        if let Some(c) = self.clients.get_mut(&addr) {
            c.name = Some(login.name.clone());
            // (le XUID d'un compte non vérifié n'est que ce que prétend le jeu : pas gardé)
            c.xuid = xuid.clone().unwrap_or_default();
            c.uuid = login.uuid;
            c.stage = Stage::Packs;
        }
        self.net_set_game_limits(&addr);
        self.update_pong();
        if self.link.hello(&addr).map(|h| h.transfer).unwrap_or(false) {
            // Venu d'un autre serveur du proxy : son jeu a déjà tout chargé
            self.transfer_in(&addr);
            return;
        }
        // (pas de chiffrement propre au jeu : la liaison NetherNet est déjà chiffrée par DTLS,
        // et l'offre de connexion prouve que le joueur possède la clé de son jeton)
        self.send_login_success(&addr, login.protocol);
    }

    /// Login accepté : début des packs de ressources.
    pub(super) fn send_login_success(&mut self, addr: &SocketAddr, _protocol: i32) {
        self.send(
            addr,
            bedrock::ID_PLAY_STATUS,
            &bedrock::play_status(bedrock::STATUS_LOGIN_SUCCESS),
        );
        let info = bedrock::resource_packs_info(&self.packs, self.force_packs);
        if self.cfg.debug && !self.packs.is_empty() {
            let hex: String = info
                .iter()
                .take(200)
                .map(|b| format!("{:02x}", b))
                .collect();
            debug!(
                "{} : packs de ressources proposés ({} octets) — {}",
                addr,
                info.len(),
                hex
            );
        }
        self.send(addr, bedrock::ID_RESOURCE_PACKS_INFO, &info);
    }

    /// Traite les logins analysés et vérifiés en arrière-plan.
    pub(super) fn poll_logins(&mut self) {
        while let Ok((addr, outcome)) = self.logins.results.try_recv() {
            self.logins.pending = self.logins.pending.saturating_sub(1);
            self.enter_home(&addr);
            let waiting = self
                .clients
                .get(&addr)
                .map(|c| c.stage == Stage::Authenticating)
                .unwrap_or(false);
            if !waiting {
                continue; // le client est parti entre-temps
            }
            match outcome {
                LoginOutcome::Accepted(login, authenticated) => {
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Login;
                    }
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.finish_login(addr, *login, authenticated)
                    }));
                    if res.is_err() {
                        error!(
                            "Erreur interne pendant le login de {} : joueur déconnecté",
                            addr
                        );
                        self.violation(&addr, "erreur interne");
                    }
                }
                LoginOutcome::Refused {
                    message,
                    log,
                    refresh_keys,
                } => {
                    if let Some(text) = log {
                        warn!("{} : {}", addr, text);
                    }
                    if refresh_keys {
                        if let Some(f) = &self.key_fetcher {
                            f.refresh();
                        }
                    }
                    self.kick(&addr, message);
                }
            }
        }
    }

    /// Départ d'un client : sauvegarde du joueur, annonce, événements des plugins.
    pub(super) fn client_gone(&mut self, addr: SocketAddr, fault: Option<&'static str>) {
        let _t = timings::scope("Départ d'un joueur (sauvegarde, annonce)");
        self.arriving.remove(&addr);
        self.homes.remove(&addr);
        self.forget_forms(&addr);
        // Écran ouvert au départ : ce que tenait la souris et ce qui restait dans la grille de
        // fabrication ou un atelier retourne dans le sac avant la sauvegarde (sinon c'était
        // perdu), et un inventaire de plugin est fermé
        if self.clients.get(&addr).is_some_and(|c| c.joined) {
            self.reset_screen(&addr);
        }
        // (ses perles en vol ne téléporteront personne d'autre sur cette adresse)
        self.drop_pearls(&addr);
        if let Some(c) = self.clients.remove(&addr) {
            if c.joined {
                *self
                    .leaves
                    .entry(fault.unwrap_or("parti de lui-même (liaison fermée par le joueur)"))
                    .or_insert(0) += 1;
            }
            // En selle : la monture est libérée
            if let Some(mob) = c.riding {
                self.release_mount(mob, c.id);
            }
            // Mise au point : le jeu est parti de lui-même juste après l'apparition
            // (écran d'erreur « Block ») : on passe à l'expérience suivante.
            if self.cfg.debug
                && !self.experiment_locked
                && fault.is_none()
                && c.protocol >= crate::versions::MIN_PROTOCOL
                && c.inputs > 0
                && c.inputs < 400
                && (c.stage == Stage::Spawning || c.stage == Stage::InGame)
            {
                warn!(
                    "{} : le jeu s'est déconnecté après {} mouvements — expérience {} ({})",
                    addr,
                    c.inputs,
                    self.experiment,
                    experiment_name(self.experiment)
                );
                self.experiment = (self.experiment + 1) % EXPERIMENTS;
                warn!(
                    "Prochaine connexion : expérience {} ({}).",
                    self.experiment,
                    experiment_name(self.experiment)
                );
            }
            // Sur un serveur public, des inconnus sondent le port sans arrêt : seuls les
            // joueurs identifiés sont signalés hors mise au point
            if !c.joined && fault.is_none() && (self.cfg.debug || c.name.is_some()) {
                let step = match c.stage {
                    Stage::Handshake => "avant l'annonce de sa version",
                    Stage::Login => "après les réglages réseau, avant le login",
                    Stage::Authenticating => "pendant la vérification du login",
                    Stage::Packs => "pendant l'échange des packs de ressources",
                    Stage::Spawning => "pendant le chargement du monde",
                    Stage::InGame => "en jeu",
                    Stage::Done => "après un refus du serveur",
                };
                debug!(
                    "{} ({}) : connexion terminée {}",
                    c.name.as_deref().unwrap_or("client non identifié"),
                    addr,
                    step
                );
            }
            if let Some(reason) = fault {
                warn!(
                    "{} ({}) déconnecté par sécurité : {}",
                    c.name.as_deref().unwrap_or("client non identifié"),
                    addr,
                    reason
                );
            }
            if let (true, Some(n)) = (c.joined, &c.name) {
                self.store_player(&c);
                let shown = c
                    .data
                    .as_ref()
                    .map(|d| d.display_name.clone())
                    .unwrap_or_else(|| n.clone());
                info!("{} a quitté la partie", n);
                // (ce qu'il cachait, et le fait d'être caché, ne survivent pas à son départ)
                let key = n.to_lowercase();
                self.hidden_from.remove(&key);
                self.vanished.remove(&key);
                let default = crate::lang::tr("", "player.left", &[shown.as_str()]);
                let mut message = default.clone();
                let reason = fault
                    .map(|f| f.to_string())
                    .unwrap_or_else(|| "Déconnexion".into());
                let out = self.fire(
                    "PlayerQuitEvent",
                    vec![
                        ("player", Json::Str(n.clone())),
                        ("quitMessage", Json::Str(message.clone())),
                        ("quitReason", Json::Str(reason)),
                    ],
                );
                if let Some(m) = text_of(&out, "quitMessage", 512) {
                    message = m;
                }
                if message == default {
                    self.broadcast_tr("player.left", std::slice::from_ref(&shown));
                } else if !message.is_empty() {
                    self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
                }
            }
            let name = c.name.map(LVal::Str).unwrap_or(LVal::Nil);
            self.update_pong();
            self.emit("disconnect", &[LVal::Str(addr.ip().to_string()), name]);
        }
    }

    /// État initial du joueur (vie, capacités, inventaire vide…), envoyé avant le terrain.
    /// `transfer` : le joueur arrive d'un autre serveur par le proxy (le jeu garde ce qu'il a
    /// reçu une fois pour toutes, comme les ornements d'armure).
    pub(super) fn send_player_state(
        &mut self,
        addr: &SocketAddr,
        features: crate::versions::Features,
        transfer: bool,
    ) {
        if !features.editor_migration_version {
            return; // formats vérifiés uniquement pour les jeux 1.26.60 et plus
        }
        let id = match self.clients.get(addr) {
            Some(c) => c.id,
            None => return,
        };
        let mode = self
            .clients
            .get(addr)
            .map(|c| c.mode)
            .unwrap_or(GameMode::Survival);
        let op = self.is_op(&self.name_at(addr));
        // `None` : paquet relevé auprès du serveur officiel, envoyé déjà compressé
        let list: Vec<(u32, Option<Vec<u8>>)> = vec![
            (
                bedrock::ID_UPDATE_ATTRIBUTES,
                Some(bedrock::update_attributes(id as u64)),
            ),
            (
                bedrock::ID_UPDATE_ABILITIES,
                Some(bedrock::update_abilities_fly(
                    id,
                    mode,
                    op,
                    self.clients
                        .get(addr)
                        .map(|c| c.allow_flight)
                        .unwrap_or(false),
                    false,
                )),
            ),
            (
                bedrock::ID_SET_ACTOR_DATA,
                Some(bedrock::set_actor_data_player(id as u64)),
            ),
            (
                bedrock::ID_SET_TIME,
                Some(bedrock::set_time(self.world_time() as i32)),
            ),
            (
                bedrock::ID_CREATIVE_CONTENT,
                match self.creative_with_plugin_items(addr) {
                    Some(menu) => Some(menu),
                    None if self.has_captured(addr, bedrock::ID_CREATIVE_CONTENT) => None,
                    None => Some(bedrock::creative_content_empty()),
                },
            ),
            (
                bedrock::ID_INVENTORY_CONTENT,
                Some(bedrock::inventory_content_empty(0, 36, features)),
            ),
            (bedrock::ID_PLAYER_HOTBAR, Some(bedrock::player_hotbar(0))),
            (
                bedrock::ID_SET_PLAYER_GAME_TYPE,
                Some(bedrock::set_time(mode.bedrock_id())),
            ),
            (
                bedrock::ID_SET_DIFFICULTY,
                Some(bedrock::set_difficulty(self.cfg.difficulty.id())),
            ),
            (bedrock::ID_SET_COMMANDS_ENABLED, Some(vec![1])),
            (
                bedrock::ID_UPDATE_ADVENTURE_SETTINGS,
                Some(bedrock::update_adventure_settings(self.cfg.vanilla.pvp)),
            ),
            (
                bedrock::ID_GAME_RULES_CHANGED,
                Some(crate::utils::gamerules::encode(&self.game_rules(), false)),
            ),
        ];
        let mut list = list;
        // Liste complète des entités, d'après les données du jeu
        // (avec, à la suite, les créatures des plugins : le jeu ne laisse taper dans
        // `/summon` que les noms de cette liste)
        let own = crate::entity::custom::declared();
        // (une version du jeu sans relevé, comme 1.26.70 quand seul 2225 a été relevé : la
        // liste des données du jeu, complétée elle aussi. Sans les créatures des plugins, le
        // jeu ne les dessinait pas du tout.)
        let extended = if own.is_empty() {
            None
        } else {
            self.captured(addr, bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS)
                .or_else(|| {
                    if self.items_level == 2 {
                        self.data
                            .as_ref()
                            .and_then(|d| d.entity_identifiers.clone())
                    } else {
                        None
                    }
                })
                .and_then(|body| bedrock::actor_identifiers_append(&body, &own))
        };
        if let Some(ids) = extended {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, Some(ids)));
        } else if self.has_captured(addr, bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS) {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, None));
        } else if let (Some(ids), 2) = (
            self.data
                .as_ref()
                .and_then(|d| d.entity_identifiers.clone()),
            self.items_level,
        ) {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, Some(ids)));
        }
        // Propriété « état » du tatou : sans elle, le jeu le dessine toujours enroulé
        list.push((
            bedrock::ID_SYNC_ACTOR_PROPERTY,
            Some(bedrock::actor_property_armadillo()),
        ));
        // (et celles du grinceur et du golem de cuivre, puis celles que le jeu lit pour ses
        // textures et ses sons : climat et voix du cochon, de la vache, de la poule…)
        for body in bedrock::actor_properties_more()
            .into_iter()
            .chain(bedrock::vanilla_actor_properties())
        {
            list.push((bedrock::ID_SYNC_ACTOR_PROPERTY, Some(body)));
        }
        // (celles que les plugins déclarent pour les joueurs partent dans StartGame)
        // Recettes et ornements d'armure, tels que le serveur officiel les envoie (avec les
        // motifs et matières ajoutés par les plugins). Après un transfert par le proxy, le jeu
        // a déjà les ornements : les renvoyer les inscrirait en double (« Overwriting pattern
        // template. Duplicate entries »).
        for id in [52u32, 302] {
            if id == 302 && transfer {
                continue;
            }
            if self.has_captured(addr, id) {
                let extended = (id == 302)
                    .then(|| self.captured(addr, id))
                    .flatten()
                    .and_then(|b| crate::item::trim::plugin::extend_trim_data(&b));
                list.push((id, extended));
            }
        }
        for (packet, body) in list {
            if !self.refused_extras.contains(&packet) {
                match body {
                    Some(body) => self.send(addr, packet, &body),
                    None => {
                        self.send_captured(addr, packet);
                    }
                }
            }
        }
    }
}
