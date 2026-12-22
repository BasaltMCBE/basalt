//! Serveur placé derrière le proxy (`basalt proxy`, section `proxy` de basalt.yml).
//!
//! Le proxy vérifie le compte Xbox de chaque joueur, puis l'amène ici par une liaison signée
//! (voir `network/proxy_link.rs`) avec son identité, sa vraie adresse et un numéro d'entité
//! fixé pour tout le réseau.
//!
//! **Transfert sans écran de chargement.** Le jeu du joueur reste connecté au proxy ; seule
//! la liaison proxy → serveur change :
//!
//! 1. le serveur de départ retire de l'écran du joueur tout ce qu'il lui montrait (entités,
//!    liste des joueurs, tableau latéral, barre de boss, effets, titre, météo), puis demande
//!    au proxy de l'emmener ailleurs ;
//! 2. le serveur d'arrivée ne renvoie ni packs, ni StartGame : il fait comme un changement de
//!    monde (téléportation, état du joueur, terrain), le même numéro d'entité étant gardé.
//!    Vers la même dimension, aucun écran : les chunks gardés du serveur précédent sont
//!    effacés par des chunks vides de toute la hauteur (voir `wipe_old_chunks`). Vers une autre dimension, le jeu
//!    montre son court écran de dimension.
//!
//! Les plugins, les bans et la modération restent ceux de chaque serveur : tout ce que fait
//! le joueur passe par eux comme s'il était connecté en direct.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use super::*;
use crate::proxy_link::{Control, LinkServer, LinkSettings};

/// Ouvre la liaison avec le proxy si `proxy.enabled` (sinon : fermée).
pub(super) fn open_link(cfg: &Config) -> LinkServer {
    if !cfg.proxy_enabled {
        return LinkServer::off();
    }
    let secret = match crate::proxy_link::load_or_create_secret(Path::new(&cfg.proxy_secret_file)) {
        Ok(s) => s,
        Err(e) => {
            error!("Proxy : {}", e);
            return LinkServer::off();
        }
    };
    let mut allowed = Vec::new();
    for a in &cfg.proxy_allowed {
        match a.parse::<IpAddr>() {
            Ok(ip) => allowed.push(ip),
            Err(_) => warn!(
                "Proxy : adresse invalide dans proxy.allowed : {}",
                crate::log::clean(a, 64)
            ),
        }
    }
    let settings = LinkSettings {
        bind: cfg.proxy_bind.clone(),
        port: cfg.proxy_port,
        secret,
        allowed: allowed.clone(),
    };
    match LinkServer::bind(settings, cfg.max_players as usize + 32) {
        Ok(link) => {
            info!(
                "Liaison avec le proxy ouverte sur {}:{} (TCP), secret {} ; adresses admises : {}",
                cfg.proxy_bind,
                cfg.proxy_port,
                cfg.proxy_secret_file,
                if allowed.is_empty() {
                    "toutes".to_string()
                } else {
                    allowed
                        .iter()
                        .map(|a| a.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            );
            let public = cfg
                .proxy_bind
                .parse::<IpAddr>()
                .map(|ip| match ip {
                    IpAddr::V4(v4) => !(v4.is_loopback() || v4.is_private()),
                    IpAddr::V6(v6) => !v6.is_loopback(),
                })
                .unwrap_or(true);
            if public && allowed.is_empty() {
                warn!("Proxy : la liaison écoute sur {} sans liste proxy.allowed. Le secret reste exigé, mais fermez ce port au public (pare-feu)", cfg.proxy_bind);
            }
            link
        }
        Err(e) => {
            error!(
                "Proxy : liaison impossible sur {}:{} ({})",
                cfg.proxy_bind, cfg.proxy_port, e
            );
            LinkServer::off()
        }
    }
}

/// Ticks sans geste (coup, bras) avant qu'un transfert par le proxy parte. Le jeu reste
/// connecté au proxy : un transfert parti pendant qu'il appuie encore (un coup sur un PNJ qui
/// envoie ailleurs) ouvre l'écran de changement de dimension avant le relâchement, que le jeu
/// ne voit alors jamais. Il croit le bouton (ou le doigt) toujours enfoncé et frappe en boucle
/// sur le serveur d'arrivée. Un clic dure bien moins de 0,4 s.
pub(super) const GESTURE_SETTLE: u64 = 8;
/// Attente la plus longue (3 s) : un joueur qui frappe sans arrêt part quand même.
pub(super) const GESTURE_WAIT_MAX: u64 = 60;

/// Numéro de l'écran de changement de dimension (le jeu attend un numéro nouveau à chaque fois).
static SCREEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1 << 20);

impl Server {
    /// Un joueur vient d'arriver par le proxy : il est déjà au login (le proxy a négocié les
    /// réglages réseau avec son jeu), avec le numéro d'entité donné par le proxy. Faux : la
    /// liaison est refusée.
    pub(super) fn link_connected(&mut self, addr: &SocketAddr) -> bool {
        let Some(hello) = self.link.hello(addr).cloned() else {
            return true; // pas venu du proxy
        };
        if hello.protocol < self.cfg.min_protocol || hello.protocol > self.cfg.max_protocol {
            info!(
                "{} : protocole {} refusé (acceptés : {} à {})",
                hello.name, hello.protocol, self.cfg.min_protocol, self.cfg.max_protocol
            );
            self.clients.remove(addr);
            self.link.abort(addr, "version du jeu refusée");
            return false;
        }
        // Le même numéro sur tous les serveurs : deux joueurs ne peuvent pas le partager
        if self
            .clients
            .iter()
            .any(|(a, c)| a != addr && c.id == hello.entity)
        {
            warn!(
                "{} : numéro d'entité {} déjà pris, liaison refusée",
                hello.name, hello.entity
            );
            self.clients.remove(addr);
            self.link.abort(addr, "numéro d'entité déjà pris");
            return false;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Login;
            c.compression = true;
            c.protocol = hello.protocol;
            c.id = hello.entity;
        }
        if hello.transfer {
            self.arriving.insert(*addr);
        }
        true
    }

    /// Arrivée par transfert, une fois le login vérifié : comme un changement de monde.
    ///
    /// Vers la même dimension, aucun changement de dimension (donc aucun écran de chargement) :
    /// le joueur est déplacé, les chunks qu'il garde du serveur précédent sont effacés par des
    /// chunks vides, et le vrai terrain les remplace, du centre vers l'extérieur. Vers une autre
    /// dimension, le jeu montre son court écran de dimension (inévitable), qui jette aussi les
    /// anciens chunks.
    pub(super) fn transfer_in(&mut self, addr: &SocketAddr) {
        let Some(hello) = self.link.hello(addr).cloned() else {
            return;
        };
        if !self.clients.contains_key(addr) {
            return;
        }
        let (spawn, yaw, pitch) = self.place_for_spawn(addr);
        let dimension = self.world.generator().kind.dimension();
        self.transfer_land(addr, spawn, yaw, pitch, dimension != hello.dimension);
    }

    /// Efface les chunks que le jeu garde du serveur précédent, dans la même dimension.
    ///
    /// Le jeu ne jette pas ses chunks d'un serveur à l'autre : sans ce ménage, les bâtiments
    /// du serveur précédent restaient à l'écran tant que le vrai terrain ne les avait pas
    /// remplacés (quelques secondes au loin). La zone servie est annoncée autour du point
    /// d'arrivée (le jeu oublie ce qui est hors de cette zone), puis chaque chunk de la zone
    /// reçoit un chunk vide, y compris les neuf du centre.
    ///
    /// Le chunk vide décrit **tous** les sous-chunks de la dimension : un LevelChunk ne
    /// remplace que les sous-chunks qu'il compte, et le jeu garde ceux du dessus. Le vrai
    /// terrain ne compte que les sous-chunks jusqu'au plus haut bloc : sans ce chunk vide
    /// complet, un bâtiment du serveur précédent plus haut que le terrain d'arrivée restait
    /// affiché au-dessus de lui (murs et plafond « fantômes », traversables).
    fn wipe_old_chunks(&mut self, addr: &SocketAddr, at: (f32, f32, f32)) {
        let Some(protocol) = self.clients.get(addr).map(|c| c.protocol) else {
            return;
        };
        let features = crate::versions::features(protocol);
        let dimension = self.world.generator().kind.dimension();
        let radius = self.cfg.view_distance.max(2) + 1;
        let (bx, by, bz) = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        self.send(
            addr,
            bedrock::ID_CHUNK_PUBLISHER_UPDATE,
            &bedrock::chunk_publisher_update(bx, by, bz, (radius as u32) * 16),
        );
        let (count, payload) = empty_chunk(dimension);
        let center = (bx >> 4, bz >> 4);
        for (x, z) in Self::chunks_around(center, radius) {
            let pk = bedrock::level_chunk_in(dimension, x, z, count, &payload, features);
            self.send(addr, bedrock::ID_LEVEL_CHUNK, &pk);
        }
    }

    /// Arrivée sur ce serveur : changement de dimension si `new_dimension`, téléportation, état
    /// du joueur, terrain.
    fn transfer_land(
        &mut self,
        addr: &SocketAddr,
        spawn: (f32, f32, f32),
        yaw: f32,
        pitch: f32,
        new_dimension: bool,
    ) {
        let Some(hello) = self.link.hello(addr).cloned() else {
            return;
        };
        let Some((id, protocol, compression)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.protocol, c.compression))
        else {
            return;
        };
        let features = crate::versions::features(protocol);
        let dimension = self.world.generator().kind.dimension();
        if new_dimension {
            let screen = SCREEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.send(
                addr,
                bedrock::ID_CHANGE_DIMENSION,
                &bedrock::change_dimension(dimension, spawn, screen),
            );
            // (le jeu joue le bruit du portail à chaque changement de dimension)
            if !self.refused_extras.contains(&bedrock::ID_STOP_SOUND) {
                self.send(addr, bedrock::ID_STOP_SOUND, &bedrock::stop_sound("", true));
            }
        }
        // Le jeu garde les commandes bloquées par le serveur précédent, que celui-ci ignore
        if !self.refused_extras.contains(&bedrock::ID_INPUT_LOCKS) {
            self.send(addr, bedrock::ID_INPUT_LOCKS, &bedrock::input_locks(0));
        }
        self.send(
            addr,
            bedrock::ID_MOVE_PLAYER,
            &bedrock::teleport_player(protocol, id, spawn, pitch, yaw, yaw),
        );
        if !new_dimension {
            self.wipe_old_chunks(addr, spawn);
        }
        // Mode de jeu, capacités, inventaire, commandes autorisées, entités connues…
        self.send_player_state(addr, features, true);
        for packet in weather::packets(weather::Sky::Clear, self.weather.sky) {
            self.send(addr, bedrock::ID_LEVEL_EVENT, &packet);
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Spawning;
        }
        // Le jeu ne redemande pas sa distance de vue : on lui sert celle du serveur, comme
        // s'il l'avait demandée (ce qui envoie aussi le terrain)
        let mut body = Vec::new();
        bedrock::write_varu32(&mut body, (self.cfg.view_distance as u32) << 1);
        body.push(self.cfg.view_distance.clamp(0, 255) as u8);
        let batch = bedrock::encode_packet(bedrock::ID_REQUEST_CHUNK_RADIUS, &body, compression);
        self.on_packet(*addr, batch);
        // Le joueur est déclaré arrivé dès les neuf chunks autour de lui partis ; l'écran de
        // dimension, s'il y en a un, se referme alors
        if let Some(c) = self.clients.get_mut(addr) {
            c.spawn_quick = c.chunk_next + 9;
            c.spawn_dimension = new_dimension;
        }
        info!(
            "{} arrive par transfert (dimension {} ; depuis la dimension {})",
            hello.name, dimension, hello.dimension
        );
    }

    /// Le terrain d'un joueur arrivé par transfert est envoyé : il est déclaré prêt à sa place.
    pub(super) fn arrived(&mut self, addr: &SocketAddr, runtime: i64) {
        let compression = self
            .clients
            .get(addr)
            .map(|c| c.compression)
            .unwrap_or(true);
        let mut body = Vec::new();
        let mut v = runtime as u64;
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                body.push(b);
                break;
            }
            body.push(b | 0x80);
        }
        let batch =
            bedrock::encode_packet(bedrock::ID_SET_LOCAL_PLAYER_INITIALIZED, &body, compression);
        self.on_packet(*addr, batch);
        // Le jeu garde l'inventaire du serveur précédent : tout est renvoyé, même vide
        // (armure et seconde main comprises), et l'armure dessinée en vue à la 3e personne
        self.send_inventory_with(addr, true);
        if let Some(c) = self.clients.get(addr) {
            let (id, armor) = (c.id, Self::worn(c));
            self.send(
                addr,
                bedrock::ID_MOB_ARMOR_EQUIPMENT,
                &bedrock::player_armor(id, armor),
            );
        }
    }

    /// Le joueur est-il en plein geste (coup ou bras levé il y a moins de `GESTURE_SETTLE`) ?
    pub(super) fn gesture_held(&self, c: &Client) -> bool {
        c.last_gesture > 0 && self.tick.saturating_sub(c.last_gesture) < GESTURE_SETTLE
    }

    /// Transferts retenus pendant un geste : ils partent une fois le geste fini (ou au bout
    /// de `GESTURE_WAIT_MAX`).
    pub(super) fn pending_transfers(&mut self) {
        let tick = self.tick;
        let ready: Vec<(SocketAddr, String, i64)> = self
            .clients
            .iter()
            .filter_map(|(a, c)| {
                let (host, port, until) = c.transfer_pending.as_ref()?;
                (tick >= *until || !self.gesture_held(c)).then(|| (*a, host.clone(), *port))
            })
            .collect();
        for (addr, host, port) in ready {
            let live = match self.clients.get_mut(&addr) {
                Some(c) => {
                    c.transfer_pending = None;
                    // (attente écoulée : il part même s'il frappe encore)
                    c.last_gesture = 0;
                    c.stage == Stage::InGame
                }
                None => false,
            };
            if !live {
                continue;
            }
            if let Err(e) = self.transfer_player(&addr, &host, port) {
                warn!(
                    "{} : transfert retenu impossible ({})",
                    self.name_at(&addr),
                    e
                );
            }
        }
    }

    /// Transfert par le proxy : l'écran du joueur est vidé, puis le proxy l'emmène.
    /// `host` est le nom d'un serveur du proxy (« survie ») ou son adresse.
    pub(super) fn transfer_by_proxy(
        &mut self,
        addr: &SocketAddr,
        host: &str,
        port: i64,
    ) -> Result<(), String> {
        let name = self.name_at(addr);
        self.clear_screen(addr);
        let dimension = self.world.generator().kind.dimension();
        let target = format!("{}:{}", host, port);
        info!("{} part vers {} par le proxy", name, target);
        // (ce qui attendait part d'abord, l'ordre ensuite ; puis la liaison se ferme)
        self.flush_outbox(addr);
        self.link
            .control(addr, &Control::Transfer { target, dimension });
        self.link.close(addr, std::time::Duration::ZERO);
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Done;
        }
        Ok(())
    }

    /// Retire de l'écran du joueur tout ce que ce serveur lui montrait.
    pub(super) fn clear_screen(&mut self, addr: &SocketAddr) {
        self.dismount(addr);
        self.force_close(addr);
        self.drop_hook(addr);
        let Some((id, listed, effects)) = self.clients.get(addr).map(|c| {
            (
                c.id,
                c.listed.values().copied().collect::<Vec<[u8; 16]>>(),
                c.effects.iter().map(|e| e.0).collect::<Vec<i32>>(),
            )
        }) else {
            return;
        };
        // Entités : celles qu'il voit, et tout ce qui bouge autour (tirs, orbes…)
        let mut seen: Vec<i64> = self
            .clients
            .get(addr)
            .map(|c| {
                c.visible
                    .iter()
                    .chain(c.mobs_seen.iter())
                    .chain(c.items_seen.iter())
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        seen.extend(
            self.orbs
                .keys()
                .chain(self.shots.keys())
                .chain(self.tnt.keys())
                .copied(),
        );
        seen.extend(self.hooks.values().map(|h| h.id));
        seen.extend(self.clients.values().filter(|c| c.id != id).map(|c| c.id));
        seen.extend(self.npcs.values().map(|n| n.id));
        seen.sort_unstable();
        seen.dedup();
        for entity in seen.into_iter().take(8192) {
            self.send(
                addr,
                bedrock::ID_REMOVE_ACTOR,
                &bedrock::remove_actor(entity),
            );
        }
        if !listed.is_empty() {
            for part in listed.chunks(64) {
                self.send(
                    addr,
                    bedrock::ID_PLAYER_LIST,
                    &bedrock::player_list_remove(part),
                );
            }
        }
        self.send(
            addr,
            bedrock::ID_REMOVE_OBJECTIVE,
            &bedrock::remove_objective("basalt"),
        );
        self.send(addr, bedrock::ID_BOSS_EVENT, &bedrock::boss_hide(id));
        for effect in effects {
            self.send(
                addr,
                bedrock::ID_MOB_EFFECT,
                &bedrock::mob_effect(id, bedrock::EFFECT_REMOVE, effect, 0, 0, false),
            );
        }
        self.send(
            addr,
            bedrock::ID_SET_TITLE,
            &bedrock::set_title(0, "", 0, 0, 0),
        );
        // Inventaire, armure et seconde main vidés : le serveur suivant n'envoie que ce qu'il a
        if let Some(protocol) = self.clients.get(addr).map(|c| c.protocol) {
            if protocol >= crate::versions::MIN_PROTOCOL {
                for window in [0u32, 119, 120] {
                    let pk = bedrock::container_items(
                        window,
                        &[],
                        self.item_net_ids,
                        crate::versions::features(protocol),
                    );
                    self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
                }
            }
        }
        for packet in weather::packets(self.weather.sky, weather::Sky::Clear) {
            self.send(addr, bedrock::ID_LEVEL_EVENT, &packet);
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.visible.clear();
            c.mobs_seen.clear();
            c.items_seen.clear();
            c.listed.clear();
        }
    }
}

/// Chunk vide d'une dimension : (nombre de sous-chunks, données). Tous les sous-chunks de la
/// dimension y sont, vides (version 8, aucune couche de blocs), puis un biome par tranche.
fn empty_chunk(dimension: i32) -> (u32, Vec<u8>) {
    let sections = match dimension {
        1 => 8,
        2 => 16,
        _ => 24,
    };
    let mut payload = Vec::with_capacity(sections * 4 + 1);
    for _ in 0..sections {
        payload.extend_from_slice(&[8, 0]); // sous-chunk version 8, aucune couche de blocs
    }
    for _ in 0..sections {
        payload.extend_from_slice(&[1, 2]); // une seule valeur : plaines
    }
    payload.push(0);
    (sections as u32, payload)
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_chunks_cover_every_section_of_their_dimension() {
        // chaque sous-chunk (2 octets) et chaque biome (2 octets), puis l'octet des bordures
        for (dimension, sections) in [(0, 24), (1, 8), (2, 16)] {
            let (count, payload) = super::empty_chunk(dimension);
            assert_eq!(count, sections);
            assert_eq!(payload.len(), sections as usize * 4 + 1);
            assert_eq!(&payload[..4], &[8, 0, 8, 0]);
        }
    }
}
