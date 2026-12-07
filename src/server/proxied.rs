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
//!    Si la dimension diffère, le jeu affiche son court écran de dimension, sinon rien.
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
    pub(super) fn transfer_in(&mut self, addr: &SocketAddr) {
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
        let (spawn, yaw, pitch) = self.place_for_spawn(addr);
        let dimension = self.world.generator().kind.dimension();
        let changed = dimension != hello.dimension;
        if changed {
            let screen = SCREEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.send(
                addr,
                bedrock::ID_CHANGE_DIMENSION,
                &bedrock::change_dimension(dimension, spawn, screen),
            );
        }
        self.send(
            addr,
            bedrock::ID_MOVE_PLAYER,
            &bedrock::teleport_player(protocol, id, spawn, pitch, yaw, yaw),
        );
        // Mode de jeu, capacités, inventaire, commandes autorisées, entités connues…
        self.send_player_state(addr, features);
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
        if changed {
            if let Some(c) = self.clients.get_mut(addr) {
                c.spawn_quick = c.chunk_next + 9;
            }
        }
        info!(
            "{} arrive par transfert (sans écran de chargement{})",
            hello.name,
            if changed {
                ", changement de dimension"
            } else {
                ""
            }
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
            if protocol >= 2225 {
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
