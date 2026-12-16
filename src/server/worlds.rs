//! Mondes : ouverture, enregistrement, heure, point d'apparition, passage d'un monde à
//! l'autre, tick du monde.

use super::*;

/// Erreurs internes dans le tick des mondes, en une minute, avant l'arrêt du serveur.
const TICK_FAULTS_MAX: usize = 5;

/// Note une erreur de tick ; vrai s'il y en a eu `TICK_FAULTS_MAX` dans la dernière minute.
pub(super) fn too_many_faults(
    faults: &mut std::collections::VecDeque<Instant>,
    now: Instant,
) -> bool {
    while faults
        .front()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
    {
        faults.pop_front();
    }
    faults.push_back(now);
    faults.len() >= TICK_FAULTS_MAX
}

impl Server {
    /// Heure du monde, en ticks de jeu (20 par seconde).
    pub(super) fn world_time(&self) -> i64 {
        self.time_frozen
            .unwrap_or_else(|| self.time_base + (self.started.elapsed().as_millis() / 50) as i64)
    }

    /// Fixe l'heure du monde (arrêtée ou non).
    pub(super) fn set_world_time(&mut self, time: i64) {
        match self.time_frozen.as_mut() {
            Some(frozen) => *frozen = time,
            None => self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64,
        }
    }

    /// La règle `dodaylightcycle` : l'heure avance, ou reste où elle est.
    pub(super) fn set_daylight_cycle(&mut self, on: bool) {
        let now = self.world_time();
        self.time_frozen = if on { None } else { Some(now) };
        self.set_world_time(now);
    }

    /// Choisit le terrain du monde (celui déjà enregistré, sinon `level-type` et `level-seed`),
    /// recharge les modifications et place le point d'apparition.
    pub(super) fn open_world(&mut self) {
        use crate::world::generator::{parse_seed, Generator, Kind, Palette};
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let (kind, seed, created) = match crate::world::World::stored_generator(&dir) {
            Ok(Some((kind, seed))) => {
                if crate::world::World::stored_was_legacy(&dir) {
                    warn!("Ce monde a été créé avec l'ancien terrain de Basalt, qui n'existe plus : il continue avec le terrain du jeu (vanilla). Vos constructions sont gardées, mais le relief autour d'elles a changé ; pour repartir d'un monde neuf, changez level-name.");
                }
                (kind, seed, false)
            }
            Ok(None) => (
                Kind::from_config(&self.cfg.level_type),
                parse_seed(&self.cfg.level_seed),
                true,
            ),
            Err(e) => {
                warn!("Monde illisible ({}) : terrain plat, l'ancien fichier sera remplacé au prochain enregistrement", e);
                (Kind::Flat, 0, false)
            }
        };
        let palette = {
            let data = &self.data;
            let resolve = |name: &str| data.as_ref().and_then(|d| d.state_from_spec(name));
            // Plans officiels des structures (fichiers du serveur de Mojang), s'ils sont là
            let templates = ["structures", "structures.zip"].iter().map(Path::new).find(|p| p.exists()).and_then(|p| {
                match crate::world::templates::Templates::load(p, &resolve) {
                    Ok(t) => {
                        info!("Structures : {} plans officiels chargés depuis {}", t.count(), p.display());
                        Some(std::sync::Arc::new(t))
                    }
                    Err(e) => {
                        warn!("Structures : plans de {} illisibles ({}) ; structures faites à la main", p.display(), e);
                        None
                    }
                }
            });
            Palette::new(&resolve).with_templates(templates)
        };
        let generator = if kind == Kind::Plugin {
            // Générateur fourni par un plugin : plugins/<plugin>/generators/<nom>.lua
            let name = if created {
                self.cfg
                    .level_type
                    .trim()
                    .split_once(':')
                    .map(|x| x.1)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            } else {
                crate::world::World::stored_plugin(&dir).unwrap_or_default()
            };
            let loaded = match self.data.clone() {
                Some(data) => crate::plugin::generator::LuaGenerator::load(
                    Path::new(&self.cfg.plugins_dir),
                    &name,
                    seed,
                    data,
                    self.cfg.plugin_memory_mb,
                ),
                None => Err("données du jeu absentes".to_string()),
            };
            let loaded = match loaded {
                Ok(g) => {
                    info!(
                        "Générateur « {} » fourni par le plugin {}",
                        g.name, g.plugin
                    );
                    Some(g)
                }
                Err(e) => {
                    error!("Générateur « {} » : {} — le terrain reste vide tant qu'il manque (rien n'est perdu : le terrain n'est jamais enregistré)", name, e);
                    None
                }
            };
            Generator::with_plugin(&name, seed, palette, loaded)
        } else {
            Generator::new(kind, seed, palette)
        };
        let stored = generator.stored_name();
        let tiles = std::mem::take(&mut self.world.tiles);
        self.world = crate::world::World::with_generator(generator);
        self.world.tiles = tiles;
        // Le monde est rangé comme le fait le jeu : level.dat, et les chunks dans db/. Un monde
        // venu du jeu (sans la marque de Basalt dans level.dat) est servi tel qu'il est.
        let level = crate::world::mojang::read_level(&dir).ok().flatten();
        // Nether ou End d'un monde du jeu : ce monde-ci lit et écrit sa dimension directement
        // dans la base du monde d'origine (voir `import_dimensions`)
        let linked = level
            .as_ref()
            .and_then(|l| {
                Some((
                    l.str_of("BasaltLinkedWorld")?.to_string(),
                    l.get("BasaltDimension")?.as_int()?,
                ))
            })
            .filter(|(name, d)| realms::valid_name(name) && (1..=2).contains(d));
        let native = linked.is_none()
            && level
                .as_ref()
                .map(|l| l.get("BasaltGenerator").is_some())
                .unwrap_or(true);
        if let Some(data) = self.data.clone() {
            self.world.attach_game_data(data.clone());
            let opened = match &linked {
                Some((name, dimension)) => match dir
                    .parent()
                    .map(|p| p.join(name))
                    .filter(|source| source.join("db").is_dir())
                {
                    Some(source) => crate::world::mojang::Store::open_dimension(
                        &source,
                        *dimension,
                        data.table.clone(),
                        false,
                    ),
                    None => Err(format!(
                        "le monde d'origine « {} » est introuvable à côté de ce dossier",
                        name
                    )),
                },
                None => crate::world::mojang::Store::open(&dir, data.table.clone(), native),
            };
            match opened {
                Ok(store) => self.world.attach_store(store),
                Err(e) => error!("Base du monde illisible dans {} ({}) : le monde repart du terrain généré, sans ce qui y était enregistré", dir.join("db").display(), e),
            }
        }
        if let Some((name, dimension)) = &linked {
            info!("{} du monde du jeu « {} » : ses chunks sont lus et enregistrés dans la base de ce monde", if *dimension == 1 { "Nether" } else { "End" }, name);
        } else if !native {
            info!("Monde venu du jeu : ses chunks enregistrés sont repris tels quels (blocs, coffres, fours, panneaux, heure, météo et créatures), et les changements y sont enregistrés au format du jeu");
        }
        match self.world.load(&dir) {
            Ok(0) => {}
            Ok(n) if self.world.db_store().is_some() => info!("Ancien format repris : {} blocs modifiés, convertis au format du jeu au prochain enregistrement", n),
            Ok(n) => info!("Monde rechargé : {} blocs modifiés", n),
            Err(e) => warn!("Monde non rechargé ({}) : le serveur repart d'un terrain neuf, l'ancien fichier sera remplacé au prochain enregistrement", e),
        }
        if created {
            info!("Nouveau monde : terrain {}, graine {}", stored, seed as i64);
        } else {
            info!("Terrain du monde : {}, graine {}", stored, seed as i64);
        }
        self.spawn = self.find_spawn();
        // Le Nether est fermé par un plafond : on y arrive dans une salle dégagée au milieu de
        // la caverne (creusée à la création du monde), pas sur le toit
        if self.world.generator().kind == crate::world::generator::Kind::Nether {
            let (x, _, z) = self.spawn;
            if let (true, Some(floor)) = (
                created,
                self.data
                    .as_ref()
                    .and_then(|d| d.state_from_spec("minecraft:netherrack")),
            ) {
                let air = self.world.air;
                for dx in -3..=3 {
                    for dz in -3..=3 {
                        self.world.set(x + dx, 63, z + dz, floor);
                        for y in 64..=67 {
                            self.world.set(x + dx, y, z + dz, air);
                        }
                    }
                }
            }
            self.spawn = (x, 64, z);
            if !created {
                // (monde déjà enregistré, ou Nether repris d'un monde du jeu : le point gardé dans
                // level.dat, déplacé au besoin vers le sol dégagé le plus proche dans sa colonne)
                let int = |key: &str| {
                    level
                        .as_ref()
                        .and_then(|l| l.get(key))
                        .and_then(|t| t.as_i64())
                        .filter(|v| v.abs() < 30_000_000)
                        .map(|v| v as i32)
                };
                if let (Some(sx), Some(sz)) = (int("SpawnX"), int("SpawnZ")) {
                    let free = |s: &Self, y: i32| !s.blocks_movement(s.world.get(sx, y, sz));
                    let stand = |s: &Self, y: i32| {
                        s.blocks_movement(s.world.get(sx, y - 1, sz))
                            && free(s, y)
                            && free(s, y + 1)
                    };
                    let wanted = int("SpawnY").unwrap_or(64).clamp(32, 120);
                    let y = (0..90)
                        .flat_map(|d| [wanted + d, wanted - d])
                        .find(|y| (32..=120).contains(y) && stand(self, *y))
                        .unwrap_or(wanted);
                    self.spawn = (sx, y, sz);
                }
            }
        }
        // Un monde sans sol (void) : à sa création, une petite plateforme attend les joueurs
        // au point d'apparition, sinon ils tomberaient dans le vide dès leur arrivée
        if self.spawn.1 < crate::world::MIN_Y + 1 {
            let (x, _, z) = self.spawn;
            if let (true, Some(stone)) = (
                created,
                self.data
                    .as_ref()
                    .and_then(|d| d.state_from_spec("minecraft:stone")),
            ) {
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        self.world.set(x + dx, 63, z + dz, stone);
                    }
                }
            }
            self.spawn = (x, 64, z);
        }
        // Un monde venu du jeu garde son point d'apparition (la hauteur est recalculée si le
        // jeu ne l'avait pas fixée)
        if let (false, Some(level)) = (native, &level) {
            let int = |key: &str| {
                level
                    .get(key)
                    .and_then(|t| t.as_i64())
                    .filter(|v| v.abs() < 30_000_000)
                    .map(|v| v as i32)
            };
            if let (Some(x), Some(z)) = (int("SpawnX"), int("SpawnZ")) {
                let top = self.world.highest(x, z, &|state| {
                    self.blocks_movement(state) && !self.is_leaves(state)
                }) + 1;
                let y = int("SpawnY")
                    .filter(|y| (crate::world::MIN_Y..=crate::world::MAX_Y).contains(y))
                    .unwrap_or(top);
                self.spawn = (
                    x,
                    if top > crate::world::MIN_Y {
                        y
                    } else {
                        y.max(64)
                    },
                    z,
                );
            }
        }
        // Point d'apparition choisi avec /setworldspawn (ou par un plugin) : il passe avant
        // celui que le serveur calcule
        if let Some(fixed) = std::fs::read_to_string(dir.join("spawn.txt"))
            .ok()
            .and_then(|t| {
                let v: Vec<i32> = t
                    .split_whitespace()
                    .filter_map(|n| n.parse().ok())
                    .collect();
                (v.len() == 3
                    && v[0].abs() < 30_000_000
                    && v[2].abs() < 30_000_000
                    && (crate::world::MIN_Y..=crate::world::MAX_Y).contains(&v[1]))
                .then(|| (v[0], v[1], v[2]))
            })
        {
            self.spawn = fixed;
        }
        if created {
            // Le type de terrain, la graine et le point d'apparition sont enregistrés tout de suite
            self.world.dirty = true;
            let _ = std::fs::create_dir_all(&dir);
            let info = self.level_info();
            if let Err(e) = self.world.plan_save(info).write(&dir) {
                warn!(
                    "Nouveau monde non enregistré dans {} : {}",
                    dir.display(),
                    e
                );
            }
        }
        self.liquids = self
            .data
            .as_deref()
            .and_then(crate::world::liquid::Liquids::new);
        self.redstone = self
            .data
            .as_ref()
            .map(|_| crate::world::redstone::Redstone::new(self.world.air));
        self.pistons.clear();
    }

    /// Envoie un joueur sur un autre serveur (réseau de serveurs) : ses données sont
    /// enregistrées, puis son jeu se connecte à l'adresse donnée.
    pub(super) fn transfer_player(
        &mut self,
        addr: &SocketAddr,
        host: &str,
        port: i64,
    ) -> Result<(), String> {
        let host = host.trim();
        if host.is_empty()
            || host.len() > 253
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:[]_".contains(c))
        {
            return Err(format!(
                "adresse invalide : {}",
                crate::log::clean(host, 64)
            ));
        }
        if !(1..=65535).contains(&port) {
            return Err("port invalide (1 à 65535)".into());
        }
        let Some(c) = self.clients.get(addr) else {
            return Err("joueur absent".into());
        };
        if self.link.has(addr) && self.gesture_held(c) {
            // Derrière le proxy, en plein geste (un coup qui le transfère) : le transfert
            // attend qu'il ait relâché (voir `proxied::GESTURE_SETTLE`)
            let until = self.tick + proxied::GESTURE_WAIT_MAX;
            if let Some(c) = self.clients.get_mut(addr) {
                c.transfer_pending = Some((host.to_string(), port, until));
            }
            return Ok(());
        }
        self.store_player(c);
        if self.link.has(addr) {
            // Derrière le proxy : transfert sans écran de chargement
            if let Some(c) = self.clients.get_mut(addr) {
                c.transfer_pending = None;
            }
            return self.transfer_by_proxy(addr, host, port);
        }
        info!(
            "{} part vers {}:{}",
            c.name.as_deref().unwrap_or("?"),
            host,
            port
        );
        self.send(
            addr,
            bedrock::ID_TRANSFER,
            &bedrock::transfer(host, port as u16),
        );
        Ok(())
    }

    /// Fixe le point d'apparition du monde où se trouve le serveur, pour tous : enregistré
    /// avec le monde (`spawn.txt`, et dans level.dat pour le jeu).
    pub(super) fn set_world_spawn(&mut self, at: (i32, i32, i32)) -> Result<(), String> {
        if at.0.abs() >= 30_000_000
            || at.2.abs() >= 30_000_000
            || !(crate::world::MIN_Y..=crate::world::MAX_Y).contains(&at.1)
        {
            return Err("coordonnées hors du monde".into());
        }
        self.spawn = at;
        self.world.dirty = true;
        let players: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.stage == Stage::InGame)
            .map(|(a, _)| *a)
            .collect();
        for a in players {
            self.send_world_spawn(&a);
        }
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("spawn.txt");
        let text = format!("{} {} {}\n", at.0, at.1, at.2);
        crate::background::DISK.run(move || {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
            if let Err(e) = std::fs::write(&path, text) {
                warn!("Point d'apparition non enregistré : {}", e);
            }
        });
        info!(
            "Point d'apparition du monde « {} » : {} {} {}",
            self.realm, at.0, at.1, at.2
        );
        Ok(())
    }

    /// Dit au jeu où est le point d'apparition du monde (ce que vise la boussole). Il est
    /// toujours dans le monde normal : au Nether et dans l'End, la boussole tourne, comme en
    /// vanilla.
    pub(super) fn send_world_spawn(&mut self, addr: &SocketAddr) {
        let (x, y, z) = self.spawn;
        self.send(
            addr,
            bedrock::ID_SET_SPAWN_POSITION,
            &bedrock::world_spawn(x, y, z, 0),
        );
    }

    /// Point de réapparition (à hauteur des yeux).
    pub(super) fn spawn_point(&self) -> (f32, f32, f32) {
        (
            self.spawn.0 as f32 + 0.5,
            self.spawn.1 as f32 + player_eye_height(),
            self.spawn.2 as f32 + 0.5,
        )
    }

    /// Point d'apparition du monde : sur le terrain généré, au-dessus du premier bloc plein
    /// (pas sur les feuilles d'un arbre), près de l'origine.
    pub(super) fn find_spawn(&self) -> (i32, i32, i32) {
        let (x, _, z) = self.world.generator().spawn();
        let y = self.world.highest(x, z, &|state| {
            self.blocks_movement(state) && !self.is_leaves(state)
        });
        (x, y + 1, z)
    }

    /// Reprend l'heure du monde là où le dernier enregistrement l'a laissée (jours écoulés
    /// compris) : sans cela chaque redémarrage ramenait le monde au premier matin.
    pub(super) fn load_world_time(&mut self) {
        let path = std::path::Path::new(&self.cfg.world_dir).join("time.txt");
        if let Some(time) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok())
        {
            if (0..i64::MAX / 4).contains(&time) {
                self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64;
            }
        }
        // L'heure et les règles du monde sont dans level.dat, comme dans le jeu (time.txt, des
        // versions précédentes, n'est relu que si level.dat n'a pas encore d'heure)
        if let Ok(Some(level)) =
            crate::world::mojang::read_level(std::path::Path::new(&self.cfg.world_dir))
        {
            if let Some(time) = level
                .get("Time")
                .and_then(|t| t.as_i64())
                .filter(|t| (0..i64::MAX / 4).contains(t))
                .filter(|_| !path.exists())
            {
                self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64;
            }
            let rule = |key: &str| {
                level
                    .get(key)
                    .and_then(|t| t.as_i64())
                    .map(|v| v != 0)
                    .unwrap_or(true)
            };
            self.do_weather = rule("doweathercycle");
            self.time_frozen = None;
            if !rule("dodaylightcycle") {
                self.set_daylight_cycle(false);
            }
        }
    }

    /// Enregistre le monde. Le document est préparé ici ; la compression et l'écriture se
    /// font sur le fil des écritures, sans retenir les joueurs.
    pub(super) fn save_world(&mut self) {
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        // Objets au sol (petit fichier, réécrit à chaque enregistrement)
        if let Some(text) = self.ground_items_json() {
            let path = dir.join("items.json");
            crate::background::DISK.run(move || {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                let tmp = path.with_extension("json.tmp");
                if let Err(e) =
                    std::fs::write(&tmp, text.as_bytes()).and_then(|_| std::fs::rename(&tmp, &path))
                {
                    warn!("Objets au sol non enregistrés : {}", e);
                }
            });
        }
        // Heure du monde (jours écoulés compris) : dans level.dat, comme la météo ; ce fichier
        // ne sert plus qu'aux mondes sans base (données du jeu absentes)
        if self.world.db_store().is_none() {
            let (path, time) = (dir.join("time.txt"), self.world_time());
            crate::background::DISK.run(move || {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                let tmp = path.with_extension("txt.tmp");
                if let Err(e) = std::fs::write(&tmp, time.to_string())
                    .and_then(|_| std::fs::rename(&tmp, &path))
                {
                    warn!("Heure du monde non enregistrée : {}", e);
                }
            });
        }
        // Animaux : les régions changées (toutes à l'arrêt)
        let last = !self.running;
        {
            let _t = timings::scope("Sauvegarde — créatures et entités");
            self.save_mobs(last);
            self.save_boats();
            self.save_fixtures();
            self.save_carts();
            self.save_beacons();
            self.save_maps();
            self.save_bundles();
            self.save_lodestones();
            self.save_vaults();
            self.save_loot_chests();
            self.save_crafters();
        }
        if self.world.db_store().is_none() {
            self.save_weather();
        }
        // Coffres, fours, panneaux : dans la base du monde, comme le jeu ; sans base, tiles.nbt
        let mut tile_chunks = None;
        if let (true, Some(d), true) = (
            self.world.tiles.dirty,
            &self.data,
            self.world.db_store().is_some(),
        ) {
            let ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            tile_chunks = Some(self.world.tiles.snapshot_chunks(&ctx));
        }
        if let (true, Some(d)) = (self.world.tiles.dirty, &self.data) {
            let ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            let doc = self.world.tiles.snapshot(&ctx);
            let path = dir.join("tiles.nbt");
            crate::background::DISK.run(move || {
                if let Err(e) = crate::nbt::save_file(&path, &doc) {
                    warn!("Contenu des coffres et des fours non enregistré : {}", e);
                }
            });
        }
        if !self.world.dirty && self.world.db_store().is_none() {
            return;
        }
        // Un enregistrement précédent encore en cours (disque très lent) : on attend le suivant
        // plutôt que d'empiler des copies du monde en mémoire
        if self.running && crate::background::DISK.pending() > 4 {
            // (les coffres préparés plus haut seront repris au prochain enregistrement)
            self.world.tiles.dirty |= tile_chunks.is_some();
            return;
        }
        let info = self.level_info();
        let _t = timings::scope("Sauvegarde — préparation des chunks");
        let mut plan = self.world.plan_save(info);
        if let Some(chunks) = tile_chunks {
            self.world.plan_tiles(chunks, &mut plan);
        }
        let (count, chunks, announce, name) = (
            self.world.edit_count(),
            plan.chunks(),
            self.cfg.debug || !self.running,
            self.realm.clone(),
        );
        let in_db = self.world.db_store().is_some();
        crate::background::DISK.run(move || {
            match plan.write(&dir).map(|()| {
                if in_db {
                    // (l'heure et la météo sont désormais dans level.dat)
                    let _ = std::fs::remove_file(dir.join("time.txt"));
                    let _ = std::fs::remove_file(dir.join("weather.txt"));
                }
            }) {
                Ok(()) if announce && chunks > 0 => {
                    info!("Monde « {} » enregistré ({} chunks écrits)", name, chunks)
                }
                Ok(()) if announce && count > 0 && chunks == 0 => {
                    info!("Monde « {} » enregistré", name)
                }
                Ok(()) => {}
                Err(e) => warn!(
                    "Enregistrement du monde impossible dans {} : {}",
                    dir.display(),
                    e
                ),
            }
        });
        if let Some((names, overflow)) = self
            .world
            .db_store()
            .map(|s| s.losses())
            .filter(|(n, o)| n.len() + o != self.losses_told)
        {
            self.losses_told = names.len() + overflow;
            if !names.is_empty() {
                warn!(
                    "Monde « {} » : blocs inconnus de cette version, remplacés par de l'air : {}",
                    self.realm,
                    names.join(", ")
                );
            }
            if overflow > 0 {
                warn!("Monde « {} » : {} sous-chunks illisibles (format d'avant la 1.2.13 du jeu, ou abîmés), remplacés par de l'air ; ouvrir le monde une fois dans le jeu les convertit", self.realm, overflow);
            }
        }
    }

    /// Après une erreur interne : enregistre ce qui peut l'être (joueurs, mondes) et prévient
    /// les joueurs. Le serveur ne reprend pas après cela.
    pub fn emergency_save(&mut self) {
        self.running = false;
        let addrs: Vec<SocketAddr> = self.everyone().into_iter().map(|(_, a, _)| *a).collect();
        for a in addrs {
            self.send(
                &a,
                bedrock::ID_DISCONNECT,
                &bedrock::disconnect("Le serveur a rencontré une erreur interne et redémarre."),
            );
        }
        self.each_world(|s| {
            s.save_players();
            s.melt_frost();
            s.save_world();
        });
        crate::background::DISK.flush_all(|_| {});
        self.local.flush();
        self.link.flush();
    }

    /// Ce que le serveur sait du monde, pour `level.dat`.
    pub(super) fn level_info(&self) -> crate::world::mojang::LevelInfo {
        crate::world::mojang::LevelInfo {
            name: self.realm.clone(),
            spawn: self.spawn,
            time: self.world_time(),
            raining: self.weather.sky.rains(),
            thundering: self.weather.sky == weather::Sky::Thunder,
            weather_time: self
                .weather
                .until
                .saturating_sub(self.tick)
                .min(i32::MAX as u64) as i32,
            daylight_cycle: self.time_frozen.is_none(),
            weather_cycle: self.do_weather,
            protocol: self.cfg.protocol,
            game_version: self.cfg.game_version.clone(),
            ..Default::default()
        }
    }

    /// Monde venu du jeu, ouvert pour la première fois : son Nether et son End, rangés dans la
    /// même base, deviennent deux mondes de Basalt (`<nom>_nether`, `<nom>_the_end`), ouverts
    /// au prochain démarrage ou par `/world load`. Ces mondes n'ont pas de base à eux : ils
    /// lisent et écrivent leur dimension dans celle du monde d'origine, si bien que le monde
    /// rendu au jeu garde ce qui a changé dans son Nether et son End.
    pub(super) fn import_dimensions(&mut self) {
        let Some(store) = self
            .world
            .db_store()
            .cloned()
            .filter(|s| !s.native && s.dimension == 0)
        else {
            return;
        };
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let mark = dir.join("dimensions-reprises.txt");
        if mark.exists() {
            return;
        }
        let Some(own) = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| realms::valid_name(n))
        else {
            warn!("Nether et End de ce monde non repris : le nom de son dossier doit se composer de lettres, de chiffres, de « - » et de « _ »");
            return;
        };
        let seed = self.world.generator().seed;
        for (dimension, suffix, kind) in [(1, "_nether", "nether"), (2, "_the_end", "end")] {
            let name = format!("{}{}", self.realm, suffix);
            let Some(target) = dir.parent().map(|p| p.join(&name)) else {
                continue;
            };
            if !realms::valid_name(&name) || target.exists() {
                continue;
            }
            let chunks = match crate::world::mojang::Store::open_dimension(
                &dir,
                dimension,
                store.table.clone(),
                false,
            ) {
                Ok(s) => s.chunks(),
                Err(e) => {
                    warn!("Dimension « {} » de ce monde non reprise : {}", kind, e);
                    continue;
                }
            };
            // (le point d'arrivée : le chunk enregistré le plus proche de l'origine)
            let Some((cx, cz)) = chunks
                .iter()
                .copied()
                .min_by_key(|(x, z)| (*x as i64).pow(2) + (*z as i64).pow(2))
            else {
                continue;
            };
            let info = crate::world::mojang::LevelInfo {
                name: name.clone(),
                generator: kind.to_string(),
                seed,
                spawn: (cx * 16 + 8, 64, cz * 16 + 8),
                daylight_cycle: true,
                weather_cycle: false,
                protocol: self.cfg.protocol,
                game_version: self.cfg.game_version.clone(),
                linked: Some((own.clone(), dimension)),
                ..Default::default()
            };
            match crate::world::mojang::write_level(&target, &info) {
                Ok(()) => info!("Monde venu du jeu : sa dimension « {} » ({} chunks) devient le monde « {} », enregistré dans la base d'origine (ouvert au prochain démarrage, ou par /world load {})", kind, chunks.len(), name, name),
                Err(e) => warn!("Monde « {} » non créé : {}", name, e),
            }
        }
        let _ = std::fs::write(
            &mark,
            "Le Nether et l'End du monde d'origine ont été repris une fois.\n",
        );
    }

    /// Ouvre le monde du dossier `world.dir` : terrain, coffres, objets au sol, heure, créatures…
    pub(super) fn load_world_files(&mut self) {
        self.open_world();
        if let Some(d) = &self.data {
            let mut ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            match self
                .world
                .tiles
                .load(std::path::Path::new(&self.cfg.world_dir), &mut ctx)
            {
                Ok(0) => {}
                Ok(n) => {
                    info!("Coffres, fours et panneaux rechargés : {}", n);
                    // (ancien fichier : il passe dans la base au prochain enregistrement)
                    self.world.tiles.dirty = self.world.db_store().is_some();
                }
                Err(e) => warn!("Contenu des coffres et des fours non rechargé : {}", e),
            }
            // Ceux de la base du monde (format du jeu), tant qu'un ancien tiles.nbt ne les remplace pas
            let legacy = std::path::Path::new(&self.cfg.world_dir)
                .join("tiles.nbt")
                .exists();
            if let Some(store) = self.world.db_store().cloned() {
                let mut ctx = ItemCatalog {
                    data: d,
                    next: &mut self.tile_net_id,
                };
                let (mut read, mut skipped) = (0, 0);
                for (chunk, entries) in store.block_entities() {
                    self.world.note_tile_chunk(chunk);
                    for entry in entries.iter().filter(|_| !legacy) {
                        if self.world.tiles.restore(entry, &mut ctx) {
                            read += 1;
                        } else {
                            skipped += 1;
                            self.world.keep_foreign_tile(chunk, entry);
                        }
                    }
                }
                if read + skipped > 0 {
                    info!("Coffres, fours et panneaux lus dans la base du monde : {} ({} d'une sorte que Basalt ne gère pas encore, gardés tels quels)", read, skipped);
                }
                if !legacy {
                    self.world.tiles.dirty = false;
                }
            }
        }
        // Couleur des lits posés, retrouvée dans les données des blocs
        for pos in self.world.tiles.positions() {
            if let Some(tile) = self
                .world
                .tiles
                .get(pos)
                .filter(|t| t.tile_type() == crate::block::TileType::Bed)
            {
                let colour = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "color")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(14);
                self.bed_colors.insert(pos, colour.clamp(0, 15) as u8);
            }
        }
        self.load_ground_items();
        self.load_world_time();
        self.load_mobs();
        self.import_actors();
        self.import_dimensions();
        self.load_frames_taken();
        self.load_portals();
        self.load_boats();
        self.load_fixtures();
        self.load_carts();
        self.load_beacons();
        self.load_maps();
        self.load_bundles();
        self.load_lodestones();
        self.load_vaults();
        self.load_loot_chests();
        self.load_crafters();
        self.load_pairs();
        self.load_weather();
    }

    /// `world_tick` sous filet de sécurité : une erreur interne (déclenchée par exemple par
    /// un bloc ou une créature qu'un joueur a mis dans un état imprévu) ne fait plus tomber
    /// tout le serveur. Elle est notée (rapport dans crashdumps/) et le tick suivant reprend.
    /// Si elles se répètent (`TICK_FAULTS_MAX` en une minute), le monde est sans doute abîmé :
    /// le serveur s'arrête proprement, avec sauvegarde, plutôt que de tourner en boucle.
    pub(super) fn guarded_world_tick(&mut self) {
        if crate::utils::crash::guarded(|| self.world_tick()).is_ok() {
            return;
        }
        let now = Instant::now();
        if too_many_faults(&mut self.tick_faults, now) {
            error!(
                "Erreurs internes répétées dans le tick du monde {} : arrêt du serveur avec sauvegarde (rapports dans crashdumps/)",
                self.realm
            );
            self.running = false;
        } else {
            error!(
                "Erreur interne dans le tick du monde {} : tick sauté, le serveur continue (rapport dans crashdumps/)",
                self.realm
            );
        }
    }

    /// Le travail d'un tick dans le monde où le serveur se trouve (voir `realms.rs`).
    pub(super) fn world_tick(&mut self) {
        if let Some(d) = &self.data {
            // Les fours cuisent, qu'un joueur les regarde ou non
            let _t = timings::scope("Tick — blocs à données (fours…)");
            let mut ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            let flips = self.world.tiles.tick(&mut ctx);
            for (pos, lit) in flips {
                self.furnace_lit(pos, lit);
            }
            // (feux de camp et fours allumés : leur crépitement)
            self.crackle_tick();
            // Alambics : les flacons posés se voient sur le bloc, la préparation finie s'entend
            let looks = std::mem::take(&mut self.world.tiles.looks);
            for (pos, bottles, brewed) in looks {
                self.show_brewing_stand(pos, bottles, brewed);
            }
        }
        self.portals_tick();
        self.latency_tick();
        self.pack_upload_tick();
        self.using_tick();
        self.holding_tick();
        self.brushing_tick();
        self.vaults_tick();
        self.watch_memory();
        // Les jeux qui ne suivent plus, d'après les fils du réseau
        if self.tick.is_multiple_of(4) {
            self.slow = self
                .nether
                .as_ref()
                .map(|n| n.slow_sessions())
                .unwrap_or_default();
            // Joueurs venus par le proxy : leur retard s'entasse dans la liaison (le proxy ne
            // la lit plus tant que le jeu n'a pas rattrapé). Sans eux ici, le serveur leur
            // envoyait tout le terrain à pleine vitesse, et le reste (objets ramassés,
            // créatures, réponses) arrivait des secondes plus tard derrière des Mo de chunks.
            for (addr, n) in self.link.slow_sessions(SLOW_LINK_FLOOR) {
                let e = self.slow.entry(addr).or_insert(0);
                *e = (*e).max(n);
            }
        }
        if !self.ground.is_empty() {
            let _t = timings::scope("Tick — objets au sol (physique)");
            self.move_ground_items();
        }
        if self.tick.is_multiple_of(2) {
            let _t = timings::scope("Tick — objets au sol (ramassage, fusion)");
            self.update_ground_items();
        }
        if !self.ground.is_empty() {
            let _t = timings::scope("Tick — objets au sol (affichage)");
            self.show_ground_items();
        }
        {
            let _t = timings::scope("Tick — faim et sommeil");
            self.hunger_tick();
            if self.tick.is_multiple_of(20) {
                self.sleep_tick();
            }
        }
        {
            let _t = timings::scope("Tick — projectiles et potions");
            self.shots_tick();
            self.potions_tick();
        }
        if self.tick.is_multiple_of(2) {
            let _t = timings::scope("Tick — orbes d'expérience et blocs qui tombent");
            self.orb_tick();
            self.fall_tick();
        }
        if self.tick.is_multiple_of(5) {
            let _t = timings::scope("Tick — feuilles qui dépérissent");
            self.decay_tick();
        }
        if self.tick.is_multiple_of(10) {
            let _t = timings::scope("Tick — lits et décor montrés aux joueurs");
            self.sync_beds();
            self.sync_decor();
            self.sync_pistons();
        }
        {
            let _t = timings::scope("Tick — croissance (ticks aléatoires)");
            self.random_ticks();
        }
        if self.tick % 20 == 11 {
            let _t = timings::scope("Tick — recettes débloquées");
            self.recipes_tick();
        }
        if !self.block_updates.is_empty() {
            let _t = timings::scope("Plugins — mises à jour de blocs programmées");
            self.scheduled_block_updates();
        }
        if crate::data::plugin_recipes::stamp() != self.recipes_stamp {
            let _t = timings::scope("Plugins — recettes envoyées aux joueurs");
            self.refresh_plugin_recipes();
        }
        {
            let _t = timings::scope("Tick — eau et lave");
            self.flow_liquids();
        }
        {
            let _t = timings::scope("Tick — redstone");
            self.redstone_tick();
        }
        {
            let _t = timings::scope("Tick — blocs de commande");
            self.command_blocks_tick();
        }
        if !self.npcs.is_empty() {
            let _t = timings::scope("Tick — PNJ des plugins");
            self.move_npcs();
        }
        {
            let _t = timings::scope("Tick — animaux");
            if self.tick.is_multiple_of(20) {
                // Chunks vus par les joueurs : le cache de terrain en garde au moins autant
                let wanted: usize = self
                    .clients
                    .values()
                    .filter(|c| c.joined)
                    .map(|c| ((2 * c.radius + 3) * (2 * c.radius + 3)) as usize)
                    .sum();
                self.world.keep_chunks(wanted);
            }
            // Générateurs de monstres : leur attente se compte en ticks, comme dans le jeu
            self.spawners_tick();
            if self.tick % 20 == 7 {
                self.stream_mobs();
                self.populate_chunks();
            }
            if self.tick % 20 == 13 {
                self.monsters_tick();
            }
            self.kin_world_tick();
            if !self.mobs.is_empty() {
                self.move_mobs();
            }
            self.hives_tick();
            if !self.spits.is_empty() {
                self.move_spits();
            }
            if self.tick % 10 == 3 {
                self.show_mobs();
            }
        }
        if self.tick.is_multiple_of(4) {
            let _t = timings::scope("Tick — écrans ouverts (coffres, fours)");
            self.watch_containers();
            self.lids_tick();
            self.sync_pairs();
            self.menus_tick();
        }
        self.release_buttons();
        if self.tick % 5 == 2 {
            self.show_armor();
        }
        {
            let _t = timings::scope("Tick — effets des joueurs");
            self.effects_tick();
            self.flight_tick();
            self.composters_tick();
            self.campfires_tick();
            if self.tick % 20 == 9 {
                self.fire_tick();
                self.query_refresh();
            }
        }
        {
            let _t = timings::scope("Tick — TNT et explosions");
            self.tnt_tick();
            self.fangs_tick();
            self.vibrations_tick();
        }
        {
            let _t = timings::scope("Tick — feu (flammes)");
            self.fires_tick(self.tick % 10);
        }
        if self.tick % 10 == 4 {
            let _t = timings::scope("Tick — feu (brûlures)");
            self.burn_tick();
        }
        if self.tick % 5 == 1 {
            self.air_tick();
        }
        if self.tick % 10 == 6 {
            let _t = timings::scope("Tick — cactus, magma, étouffement");
            self.contact_tick();
        }
        if self.tick.is_multiple_of(2) {
            self.frost_tick();
            self.trader_tick();
        }
        self.boats_tick();
        self.fixtures_tick();
        self.carts_tick();
        self.beacons_tick();
        self.maps_tick();
        self.fishing_tick();
        self.crossbows_tick();
        if self.tick % 20 == 7 {
            let _t = timings::scope("Tick — météo et noyade des créatures");
            self.weather_tick();
            self.mob_air_tick();
        }
        // Le jour et la nuit : l'heure avance chez tous les joueurs (le jeu ne la fait
        // pas avancer seul), une fois par seconde
        if self.tick.is_multiple_of(20) {
            self.broadcast(
                bedrock::ID_SET_TIME,
                &bedrock::set_time(self.world_time().rem_euclid(i32::MAX as i64) as i32),
                None,
            );
        }
        {
            let _t = timings::scope("Tick — envoi du terrain (chunks)");
            self.pending_transfers();
            self.send_queued_chunks();
        }
        {
            let _t = timings::scope("Tick — surveillance des connexions");
            self.watch_freezes();
            self.run_probes();
        }
        {
            let _t = timings::scope("Tick — joueurs vus par les autres");
            self.broadcast_players();
        }
        if self.tick.is_multiple_of(20) {
            self.check_deadlines();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une erreur isolée dans le tick laisse le serveur tourner ; cinq en une minute l'arrêtent.
    #[test]
    fn repeated_tick_faults_stop_the_server_but_one_does_not() {
        let mut faults = std::collections::VecDeque::new();
        let start = Instant::now();
        for i in 0..4 {
            assert!(!too_many_faults(
                &mut faults,
                start + Duration::from_secs(i)
            ));
        }
        assert!(too_many_faults(&mut faults, start + Duration::from_secs(5)));
        // Une par minute et demie : jamais assez pour arrêter
        let mut faults = std::collections::VecDeque::new();
        for i in 0..20 {
            assert!(!too_many_faults(
                &mut faults,
                start + Duration::from_secs(90 * i)
            ));
        }
    }
}
