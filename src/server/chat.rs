//! Tchat, messages traduits, commandes tapées par les joueurs et à la console.

use super::*;

impl Server {
    /// Commande tapée en jeu par un joueur (« /set stone », « //set stone »).
    pub(super) fn run_player_command(&mut self, addr: &SocketAddr, line: &str) {
        let name = match self.clients.get(addr).and_then(|c| c.name.clone()) {
            Some(n) => n,
            None => return,
        };
        let mut parts = line.trim().trim_start_matches('/').split_whitespace();
        let command = match parts.next() {
            Some(c) => c.to_lowercase(),
            None => return,
        };
        if let Some(def) = VanillaCommands::get(&command) {
            if !self.may_run(&name, def) {
                {
                    let text = self.t(addr, "command.no_permission", &[]);
                    self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
                return;
            }
            if self.cfg.debug {
                debug!(
                    "{} lance la commande /{}",
                    name,
                    crate::log::clean(line.trim().trim_start_matches('/'), 200)
                );
            }
            let words = crate::command::tokens(line.trim().trim_start_matches('/'));
            // Règle sendCommandFeedback coupée : seules les erreurs lui reviennent
            let feedback = self.rule_on("sendCommandFeedback");
            let quiet =
                std::mem::replace(&mut self.quiet_feedback, !feedback || self.quiet_suppressed);
            self.run_vanilla(Some(*addr), &command, &words[1.min(words.len())..]);
            self.quiet_feedback = quiet;
            return;
        }
        let args: Vec<&str> = parts.take(32).collect();
        if !self.plugins.commands().iter().any(|c| c.0 == command) {
            let text = self.t(
                addr,
                "command.unknown",
                &[crate::log::clean(&command, 32).as_str()],
            );
            self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            return;
        }
        // La permission exigée par le plugin.yml du plugin, si la commande en a une
        if let Some(node) = self.plugins.command_permission(&command) {
            if !self.has_permission(&name, &node) {
                {
                    let text = self.t(addr, "command.no_permission", &[]);
                    self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
                return;
            }
        }
        if self.cfg.debug {
            debug!(
                "{} lance la commande /{} {}",
                name,
                command,
                crate::log::clean(&args.join(" "), 200)
            );
        }
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        self.plugins.run_command_as(&command, &args, Some(&name));
        self.apply_actions();
    }

    /// Présentation des réponses du serveur dans le tchat : un chevron de couleur en tête
    /// (verte : fait, rouge : refusé, jaune : mode d'emploi, grise : simple information), puis
    /// le texte en clair. Tous les messages de commandes passent par ici : ils se ressemblent.
    pub(super) fn styled(message: &str) -> String {
        // (déjà mis en forme par un plugin ou par le serveur : laissé tel quel)
        if message.chars().nth(2) == Some('»') || message.starts_with("§r") {
            return message.to_string();
        }
        let (kind, text) = match message {
            m if m.starts_with("§c") => (
                if m[3..].trim_start().starts_with("Usage") {
                    'e'
                } else {
                    'c'
                },
                &m[3..],
            ),
            m if m.starts_with("§7") => ('7', &m[3..]),
            m if m.starts_with("§a") => ('a', &m[3..]),
            m if m.starts_with("§e") => ('e', &m[3..]),
            m => ('a', m),
        };
        let body = match kind {
            'c' => "§c",
            '7' => "§7",
            'e' => "§7",
            _ => "§f",
        };
        // Mode d'emploi : la commande elle-même ressort en blanc
        let text = match (kind, text.split_once(": ")) {
            ('e', Some((label, usage))) if label.trim_end().ends_with("Usage") => {
                format!("{}: §f{}", label, usage)
            }
            _ => text.to_string(),
        };
        format!("§{}» §r{}{}", kind, body, text)
    }

    /// Réponse à l'auteur d'une commande : dans son chat, ou dans la console.
    /// Un texte des fichiers de langue (lang/) dans la langue de ce joueur (celle du serveur
    /// s'il n'est pas là, ou si Basalt n'a pas la sienne).
    pub(super) fn t(&self, addr: &SocketAddr, key: &str, args: &[&str]) -> String {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.as_str())
            .unwrap_or("");
        crate::lang::tr(lang, key, args)
    }

    /// Les joueurs en jeu de tous les mondes (ceux qui reçoivent le tchat) et leur langue.
    pub(super) fn readers(&self) -> Vec<(SocketAddr, String)> {
        self.everyone()
            .into_iter()
            .filter(|(_, _, c)| {
                c.stage == Stage::InGame && c.protocol >= crate::versions::MIN_PROTOCOL
            })
            .map(|(_, a, c)| (*a, c.lang.clone()))
            .collect()
    }

    /// Un message des fichiers de langue à tous les joueurs, chacun dans sa langue.
    pub(super) fn broadcast_tr(&mut self, key: &str, args: &[String]) {
        let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
        let readers: Vec<(SocketAddr, String)> = self
            .readers()
            .into_iter()
            .map(|(a, lang)| (a, crate::lang::tr(&lang, key, &args)))
            .collect();
        for (a, text) in readers {
            self.send(&a, bedrock::ID_TEXT, &bedrock::text_raw(&text));
        }
    }

    /// Une phrase écrite en français dans le code, envoyée à un joueur dans sa langue.
    pub(super) fn say(&mut self, addr: &SocketAddr, french: &str) {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        self.send(
            addr,
            bedrock::ID_TEXT,
            &bedrock::text_raw(&crate::lang::phrase(&lang, french)),
        );
    }

    pub(super) fn reply(&mut self, sender: Option<SocketAddr>, message: &str) {
        // Les réponses sont écrites en français dans le code : chacun les lit dans sa langue
        // (la console, dans celle du serveur), voir `lang::phrase`
        let lang = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        let message = &crate::lang::phrase(&lang, message);
        // (réponse à un bloc de commande : gardée pour son dernier résultat)
        if sender.is_none() {
            if let Some(out) = self.cmd_output.as_mut() {
                if out.len() < 64 {
                    out.push(message.to_string());
                }
                return;
            }
        }
        match sender {
            Some(_) if self.quiet_feedback && !message.starts_with("§c") => {}
            Some(addr) => self.send(
                &addr,
                bedrock::ID_TEXT,
                &bedrock::text_raw(&Self::styled(message)),
            ),
            None => {
                // Sans les codes de couleur du jeu
                let mut plain = String::new();
                let mut skip = false;
                for c in message.chars() {
                    if skip {
                        skip = false;
                    } else if c == '§' {
                        skip = true;
                    } else {
                        plain.push(c);
                    }
                }
                info!("{}", plain);
            }
        }
    }

    /// Joueurs désignés par un argument : un pseudo, ou un sélecteur (`@a`, `@p`, `@r`, `@s`,
    /// `@e`) avec ses filtres entre crochets (voir `command::selector`).
    pub(super) fn targets(&self, sender: Option<SocketAddr>, word: &str) -> Vec<SocketAddr> {
        let in_game = |c: &Client| c.joined && c.stage == Stage::InGame;
        let Some(sel) = crate::command::selector::parse(word) else {
            return self
                .clients
                .iter()
                .filter(|(_, c)| {
                    in_game(c)
                        && c.name
                            .as_deref()
                            .map(|n| n.eq_ignore_ascii_case(word))
                            .unwrap_or(false)
                })
                .map(|(a, _)| *a)
                .collect();
        };
        let origin = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| c.pos)
            .or(self.cmd_origin)
            .unwrap_or_else(|| self.spawn_point());
        let candidates = self
            .clients
            .iter()
            .filter(|(_, c)| in_game(c))
            .map(|(a, c)| crate::command::selector::Candidate {
                id: *a,
                name: c.name.as_deref().unwrap_or(""),
                pos: c.pos,
                mode: c.mode,
                level: c.data.as_ref().map(|d| d.xp_level).unwrap_or(0),
                is_sender: Some(*a) == sender,
            })
            .collect();
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        crate::command::selector::pick(&sel, candidates, origin, |n| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        })
    }

    /// Texte tapé par celui qui lance une commande : comme dans le tchat, les codes de
    /// couleur (`§`) sont réservés aux opérateurs et à la console.
    pub(super) fn plain_for(&self, sender: Option<SocketAddr>, text: &str) -> String {
        match sender {
            Some(a) if !self.op_at(&a) => text.replace('§', ""),
            _ => text.to_string(),
        }
    }

    /// Pseudo du joueur à cette adresse (vide avant le login).
    pub(super) fn name_at(&self, addr: &SocketAddr) -> String {
        self.clients
            .get(addr)
            .and_then(|c| c.name.clone())
            .unwrap_or_default()
    }

    /// Annonce au jeu les commandes que ce joueur a le droit d'utiliser.
    pub(super) fn send_commands(&mut self, addr: &SocketAddr) {
        let name = match self.clients.get(addr) {
            // Format relevé auprès du serveur officiel (voir `versions::Features`)
            Some(c)
                if c.stage == Stage::InGame
                    && crate::versions::features(c.protocol).available_commands
                    && self.cfg.commands_in_game =>
            {
                match &c.name {
                    Some(n) => n.clone(),
                    None => return,
                }
            }
            _ => return,
        };
        let op = self.is_op(&name);
        // Les commandes du jeu d'abord, puis celles des plugins (qui ne les remplacent pas)
        let mut list: Vec<(String, String, Option<Vec<bedrock::Overload>>)> =
            VanillaCommands::all()
                .iter()
                .filter(|c| self.may_run(&name, c))
                .map(|c| {
                    // (les préréglages de caméra des plugins s'ajoutent à ceux du jeu)
                    let usage = match c.name {
                        "camera" => self.camera_usage(),
                        _ => c.usage.to_string(),
                    };
                    (
                        c.name.to_string(),
                        c.description.to_string(),
                        Some(bedrock::command_overloads(&usage)),
                    )
                })
                .collect();
        let from_plugins: Vec<(String, String, Option<Vec<bedrock::Overload>>)> = self
            .plugins
            .commands()
            .into_iter()
            .filter(|c| VanillaCommands::get(&c.0).is_none())
            .filter(|c| match self.plugins.command_permission(&c.0) {
                Some(node) => self.has_permission(&name, &node),
                None => true,
            })
            .map(|c| match self.plugins.command_decl(&c.0) {
                // Décrite dans un plugin.yml : sa description et ses vrais paramètres
                Some((description, usage)) => {
                    let args = bedrock::command_overloads(&usage);
                    (
                        c.0,
                        if description.is_empty() {
                            c.1
                        } else {
                            description
                        },
                        Some(args),
                    )
                }
                None => (c.0, c.1, None),
            })
            .collect();
        list.extend(from_plugins);
        if list.is_empty() && !op {
            return;
        }
        let (blocks, items) = match &self.data {
            Some(d) => (d.block_name_list(), d.item_name_list()),
            None => (Vec::new(), Vec::new()),
        };
        self.send(
            addr,
            bedrock::ID_AVAILABLE_COMMANDS,
            &bedrock::available_commands(&list, &blocks, &items),
        );
    }

    /// Paquet envoyé par le jeu quand un joueur tape une commande : il commence par le texte tapé.
    pub(super) fn on_command_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let allowed = match self.clients.get_mut(addr) {
            Some(c) => {
                if c.chat_window.elapsed() > Duration::from_secs(5) {
                    c.chat_window = Instant::now();
                    c.chat_count = 0;
                }
                c.chat_count += 1;
                c.chat_count <= 8
            }
            None => return,
        };
        let mut pos = 0;
        let len = bedrock::read_varu32(body, &mut pos).unwrap_or(0) as usize;
        let line = match body
            .get(pos..pos + len)
            .map(|b| String::from_utf8_lossy(b).to_string())
        {
            Some(l) if allowed && (1..=256).contains(&len) => l,
            _ => return,
        };
        self.player_command_line(addr, &line, false);
    }

    /// SettingsCommand (140) : le jeu l'envoie quand un opérateur change un réglage du monde
    /// dans ses paramètres (règles du jeu, difficulté…) : la commande correspondante
    /// (« /gamerule naturalregeneration false »), puis s'il faut taire sa réponse. Sans lui,
    /// les interrupteurs bougeaient dans le menu du joueur sans rien changer au serveur.
    pub(super) fn on_settings_command(&mut self, addr: &SocketAddr, body: &[u8]) {
        let allowed = match self.clients.get_mut(addr) {
            Some(c) => {
                if c.chat_window.elapsed() > Duration::from_secs(5) {
                    c.chat_window = Instant::now();
                    c.chat_count = 0;
                }
                c.chat_count += 1;
                // (un menu envoie un réglage par interrupteur touché, parfois plusieurs d'un coup)
                c.chat_count <= 24
            }
            None => return,
        };
        let mut pos = 0;
        let len = bedrock::read_varu32(body, &mut pos).unwrap_or(0) as usize;
        let Some(line) = body
            .get(pos..pos + len)
            .filter(|_| allowed && (1..=256).contains(&len))
            .map(|b| String::from_utf8_lossy(b).to_string())
        else {
            return;
        };
        let suppress = body.get(pos + len).is_some_and(|b| *b != 0);
        self.player_command_line(addr, &line, suppress);
    }

    /// Une commande venue du jeu d'un joueur (tapée, ou réglage de ses paramètres), après
    /// PlayerCommandPreprocessEvent. `suppress` : sans réponse, sauf les erreurs.
    fn player_command_line(&mut self, addr: &SocketAddr, line: &str, suppress: bool) {
        let line: String = line.chars().filter(|c| !c.is_control()).collect();
        let out = self.fire(
            "PlayerCommandPreprocessEvent",
            vec![
                ("player", self.name_json(addr)),
                ("message", Json::Str(line.clone())),
            ],
        );
        if cancelled(&out) {
            return;
        }
        let line = text_of(&out, "message", 256).unwrap_or(line);
        let quiet = std::mem::replace(&mut self.quiet_suppressed, suppress);
        self.run_player_command(addr, &line);
        self.quiet_suppressed = quiet;
    }

    /// Envoie un paquet à tous les joueurs en jeu, sauf éventuellement un.
    pub(super) fn broadcast(&mut self, id: u32, body: &[u8], except: Option<SocketAddr>) {
        // Un bloc qui change ne concerne que ceux qui ont son chunk chargé, comme dans le jeu :
        // le dire aux 500 joueurs du serveur coûtait plus de 10 ms par bloc cassé dans une foule
        let chunk = if id == bedrock::ID_UPDATE_BLOCK {
            let mut pos = 0;
            match (
                bedrock::read_vari32(body, &mut pos),
                bedrock::read_varu32(body, &mut pos),
                bedrock::read_vari32(body, &mut pos),
            ) {
                (Some(x), Some(_), Some(z)) => Some((x >> 4, z >> 4)),
                _ => None,
            }
        } else if id == bedrock::ID_UPDATE_SUB_CHUNK_BLOCKS {
            // (la position est déjà celle du sous-chunk)
            let mut pos = 0;
            match (
                bedrock::read_vari32(body, &mut pos),
                bedrock::read_vari32(body, &mut pos),
                bedrock::read_vari32(body, &mut pos),
            ) {
                (Some(x), Some(_), Some(z)) => Some((x, z)),
                _ => None,
            }
        } else {
            None
        };
        let targets: Vec<(SocketAddr, bool)> = self
            .clients
            .iter()
            .filter(|(a, c)| {
                c.stage == Stage::InGame
                    && c.protocol >= crate::versions::MIN_PROTOCOL
                    && Some(**a) != except
            })
            .filter(|(_, c)| match chunk {
                Some((cx, cz)) => {
                    let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
                    (cx - me.0).abs() <= c.radius + 2 && (cz - me.1).abs() <= c.radius + 2
                }
                None => true,
            })
            .map(|(a, c)| (*a, c.compression))
            .collect();
        // (l'heure passe par `send`, qui remplace celle du monde pour qui a la sienne)
        if body.len() >= CACHE_FROM || self.cfg.debug || id == bedrock::ID_SET_TIME {
            for (addr, _) in targets {
                self.send(&addr, id, body);
            }
            return;
        }
        // (mis en forme une seule fois pour tous)
        let framed = bedrock::frame_packet(id, body);
        for (addr, compression) in targets {
            self.queue_framed(&addr, &framed, compression);
        }
    }

    /// Message de chat d'un joueur : limité en fréquence et en longueur, nettoyé, puis diffusé.
    pub(super) fn on_chat(&mut self, addr: &SocketAddr, body: &[u8]) {
        let (name, allowed) = match self.clients.get_mut(addr) {
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL => {
                if c.chat_window.elapsed() > Duration::from_secs(5) {
                    c.chat_window = Instant::now();
                    c.chat_count = 0;
                }
                c.chat_count += 1;
                (c.name.clone().unwrap_or_default(), c.chat_count <= 8)
            }
            _ => return,
        };
        if !allowed {
            return; // plus de 8 messages en 5 secondes : ignorés
        }
        let message = match bedrock::read_chat(body) {
            Some(m) => m,
            None => {
                if self.cfg.debug {
                    let hex: String = body.iter().take(96).map(|b| format!("{:02x}", b)).collect();
                    debug!(
                        "{} : message de chat illisible ({} octets) {}",
                        addr,
                        body.len(),
                        hex
                    );
                }
                return;
            }
        };
        // Pas de caractères de contrôle. Les couleurs (§a, ou &a plus facile à taper) sont
        // réservées aux opérateurs ; chez les autres, les § sont retirés.
        let op = self.is_op(&name);
        let clean: String = message
            .chars()
            .filter(|c| !c.is_control() && (op || *c != '§'))
            .take(256)
            .collect();
        let clean = if op { ampersand_colors(&clean) } else { clean };
        let clean = clean.trim().to_string();
        if clean.is_empty() {
            return;
        }
        // Un plugin qui répond en retard (fil occupé) ne fait pas partir le message brut : il
        // attend sa réponse (`finish_late_events`), puis suit sa mise en forme ou son annulation.
        let fired = self.fire_or_later(
            "PlayerChatEvent",
            vec![
                ("player", Json::Str(name.clone())),
                ("message", Json::Str(clean.clone())),
                ("format", Json::Str(CHAT_FORMAT.to_string())),
            ],
        );
        let out = match fired {
            crate::plugin::host::Fired::Unheard => None,
            crate::plugin::host::Fired::Now(out) => out,
            crate::plugin::host::Fired::Later(id) => {
                self.late_chats.insert(id, (name, clean, Instant::now()));
                return;
            }
        };
        self.finish_chat(&name, &clean, out);
    }

    /// Fin d'un message de chat, une fois connue la réponse des plugins (`out`).
    pub(super) fn finish_chat(&mut self, name: &str, clean: &str, out: Option<Json>) {
        let name = name.to_string();
        let clean = clean.to_string();
        if cancelled(&out) {
            return;
        }
        let clean = match text_of(&out, "message", 256) {
            Some(m) if !m.trim().is_empty() => m,
            Some(_) => return,
            None => clean,
        };
        info!("<{}> {}", name, clean);
        // Le nom affiché a pu être changé par un plugin (y compris pendant cet événement)
        let shown = self
            .addr_of(&name)
            .and_then(|a| self.clients.get(&a))
            .and_then(|c| c.data.as_ref())
            .map(|d| d.display_name.clone())
            .unwrap_or(name);
        // Envoyé comme un message du serveur, « <pseudo> message », et non comme un message de
        // joueur : le jeu applique aux messages de joueurs son filtre de grossièretés (mots
        // remplacés par des #), que le serveur ne veut pas.
        // La mise en forme, qu'un plugin a pu changer (`event:setFormat`) : {name} et {message}
        let format = text_of(&out, "format", 256)
            .filter(|f| f.contains("{message}"))
            .unwrap_or_else(|| CHAT_FORMAT.to_string());
        self.broadcast_all(
            bedrock::ID_TEXT,
            &bedrock::text_raw(
                &format
                    .replace("{name}", &shown)
                    .replace("{message}", &clean),
            ),
        );
    }

    /// Commande de la console (ou d'un plugin).
    pub fn command(&mut self, line: &str) {
        let out = self.fire(
            "ServerCommandEvent",
            vec![(
                "command",
                Json::Str(line.trim().trim_start_matches('/').to_string()),
            )],
        );
        if cancelled(&out) {
            return;
        }
        let changed = text_of(&out, "command", 1024);
        let line = changed.as_deref().unwrap_or(line);
        let line = line.trim().trim_start_matches('/');
        // « /op Enzo » est accepté comme « op Enzo » : l'habitude du jeu
        let mut parts = line.trim().trim_start_matches('/').split_whitespace();
        let name = match parts.next() {
            Some(n) => n.to_lowercase(),
            None => return,
        };
        let args: Vec<&str> = parts.collect();
        match name.as_str() {
            "stop" => {
                info!("Arrêt du serveur…");
                self.running = false;
            }
            // Pour essayer le rapport de plantage (crashdumps/) : arrête le serveur sur une
            // erreur interne volontaire, après l'enregistrement de secours
            "debug-crash" => panic!("plantage demandé depuis la console (debug-crash)"),
            "help" | "aide" | "?" => {
                info!("Commandes disponibles :");
                info!("  help      affiche cette aide");
                info!("  list      joueurs connectés");
                info!("  give      give <joueur> <objet> [quantité] : donne des objets");
                info!("  status    charge du serveur (ticks/s, trafic)");
                info!("  plugins   plugins chargés");
                info!("  reload    recharge les plugins");
                info!("  op        op <joueur> : donne le rang d'opérateur (deop pour le retirer, ops pour la liste)");
                info!("  whitelist whitelist on | off | add <joueur> | remove <joueur> | list | reload");
                info!("  motd      affiche ou change le nom du serveur");
                info!("  version   version du serveur");
                info!("  timings   timings on | off | reset | report : mesure où passe le temps du serveur");
                info!("  stop      arrête le serveur");
                for (n, d, p) in self.plugins.commands() {
                    info!("  {:<9} {} [{}]", n, d, p);
                }
            }
            "give" => {
                let wanted = args.get(1).copied().unwrap_or("stone");
                let count: u16 = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(64).clamp(1, 2304);
                let id = match (args.is_empty(), self.item_id(wanted)) {
                    (false, Some(id)) => id,
                    _ => {
                        info!("Usage : give <joueur> <objet> [quantité] — exemple : give Alex diamond_pickaxe 1");
                        if !args.is_empty() {
                            info!("Objet inconnu : {}", wanted);
                        }
                        return;
                    }
                };
                let target = self
                    .clients
                    .iter()
                    .find(|(_, c)| c.stage == Stage::InGame && c.name.as_deref().map(|n| n.eq_ignore_ascii_case(args[0])).unwrap_or(false))
                    .map(|(a, c)| (*a, c.protocol));
                match target {
                    Some((addr, protocol)) if protocol >= crate::versions::MIN_PROTOCOL => {
                        if self.add_item(&addr, id, count) {
                            info!("{} × {} donnés à {}", count, wanted, args[0]);
                        } else {
                            info!("Inventaire de {} plein : tout n'a pas pu être donné.", args[0]);
                        }
                    }
                    Some(_) => info!("Ce joueur utilise une version du jeu trop ancienne pour cette commande."),
                    None => info!("Joueur introuvable : {}", args[0]),
                }
            }
            "list" => {
                let p = self.players();
                info!("{}/{} joueur(s) : {}", p.len(), self.cfg.max_players, p.join(", "));
            }
            "status" | "tps" => self.run_vanilla(None, "status", &[]),
            "backup" => self.backup_command(),
            "apitoken" => {
                // Renouvelle les deux jetons de l'API : les anciens ne valent plus rien aussitôt
                if args.first().copied() != Some("reset") {
                    info!("Usage : apitoken reset — crée deux nouveaux jetons pour l'API de gestion (les anciens cessent de fonctionner)");
                } else if let Some(shared) = self.api_tokens.clone() {
                    let _ = std::fs::remove_file(self.cfg.root.join("api-token.txt"));
                    let _ = std::fs::remove_file(self.cfg.root.join("api-admin-token.txt"));
                    match (api::load_token(&self.cfg.root, "api-token.txt"), api::load_token(&self.cfg.root, "api-admin-token.txt")) {
                        (Ok(reader), Ok(admin)) => {
                            if let Ok(mut t) = shared.write() {
                                *t = (reader, admin);
                            }
                            info!("Jetons de l'API renouvelés : les nouveaux sont dans api-token.txt et api-admin-token.txt");
                        }
                        (Err(e), _) | (_, Err(e)) => warn!("Jetons de l'API : {}", e),
                    }
                } else {
                    info!("L'API de gestion est éteinte (port de l'API à 0 dans basalt.yml) : rien à renouveler");
                }
            }
            "encryptpack" => match args.first() {
                Some(file) => match self.encrypt_pack_file(file) {
                    Ok(()) => info!("Chiffrement de {} lancé : le résultat s'affichera ici", crate::log::clean(file, 128)),
                    Err(e) => info!("Chiffrement impossible : {}", e),
                },
                None => info!("Usage : encryptpack <fichier de resource_packs/> — exemple : encryptpack monpack.mcpack"),
            },
            "plugins" => {
                if !self.plugins.available() {
                    info!("Plugins désactivés (Lua 5.4 introuvable)");
                } else {
                    info!("{} plugin(s) :", self.plugins.catalog().plugins.len());
                    for (m, _) in &self.plugins.catalog().plugins {
                        let by = if m.authors.is_empty() { String::new() } else { format!(" par {}", m.authors.join(", ")) };
                        let about = if m.description.is_empty() { String::new() } else { format!(" — {}", m.description) };
                        info!("  {} v{}{}{}", m.name, m.version, by, about);
                    }
                }
            }
            "op" | "deop" => {
                let grant = name == "op";
                match args.first() {
                    Some(player) => self.set_op(player, grant),
                    None => info!("Usage : {} <joueur>", if grant { "op" } else { "deop" }),
                }
            }
            "whitelist" => self.whitelist_command(&args),
            "ops" => {
                let list = self.ops.list();
                info!("{} opérateur(s) : {}", list.len(), list.join(", "));
            }
            "reload" => {
                self.api_cache.clear();
                // (de nouveaux plugins, ou de nouvelles versions : on revérifie bientôt)
                self.updates_next = Some(Instant::now() + Duration::from_secs(10));
                self.updates_reload = true;
                self.textures = None;
                self.plugins.unload_all();
                self.npcs.clear();
                // Objets et blocs retrouvent les règles du jeu ; les plugins rechargés
                // refont leurs modifications
                crate::item::overrides::clear();
                crate::block::overrides::clear();
                crate::entity::custom::clear();
                crate::item::custom::clear();
                let blocks: Vec<String> = crate::block::custom::all().into_iter().map(|(b, _)| b.name).collect();
                crate::block::custom::clear();
                crate::block::custom::clear_behaviours();
                crate::data::plugin_recipes::clear();
                mobs::plugin_trades::clear_all();
                crate::world::structures::plugin_loot::clear_all();
                crate::item::trim::plugin::clear_all();
                crate::player::properties::clear_all();
                crate::item::enchant::clear_custom();
                self.custom_blocks = Arc::new(Vec::new());
                if let Some(data) = self.data.as_mut() {
                    let data = Arc::make_mut(data);
                    data.remove_items_from(crate::item::custom::FIRST_ID);
                    data.remove_blocks(&blocks);
                }
                self.refresh_templates();
                self.load_plugins();
                info!("Plugins rechargés");
            }
            "motd" => {
                if !args.is_empty() {
                    self.motd = crate::log::clean(&args.join(" "), 64);
                    self.update_pong();
                }
                info!("Nom du serveur : {}", self.motd);
            }
            "version" | "ver" | "about" if !args.is_empty() => {
                // version <plugin> : la fiche du plugin, comme en jeu
                let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
                self.run_vanilla(None, "version", &args);
            }
            "version" | "ver" | "about" => {
                // Même contenu que /version en jeu, puis le détail des protocoles
                self.run_vanilla(None, "version", &[]);
                info!("Version annoncée aux jeux : Bedrock {}", self.cfg.game_version);
                for (p, n) in crate::versions::all() {
                    if p >= self.cfg.min_protocol && p <= self.cfg.max_protocol {
                        info!("  {} = Bedrock {}", p, n);
                    }
                }
            }
            other if VanillaCommands::get(other).is_some() => {
                let words = crate::command::tokens(line.trim().trim_start_matches('/'));
                self.run_vanilla(None, other, &words[1.min(words.len())..]);
            }
            other => {
                let info = self.info();
                self.plugins.set_info(&info, self.tick);
                if !self.plugins.run_command(other, &args) {
                    warn!("Commande inconnue : {} (tapez « help »)", other);
                }
                self.apply_actions();
            }
        }
    }
}
