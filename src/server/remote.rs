//! RCON (commandes de console à distance) et Query (sites de classement de serveurs).

use super::*;
use crate::network::{query, rcon};

/// Longueur minimale du mot de passe RCON : un mot de passe court se devine trop vite
const MIN_PASSWORD: usize = 12;

impl Server {
    /// Ouvre RCON et Query si basalt.yml le demande.
    pub(super) fn open_remote(&mut self) {
        let password = self.cfg.rcon_password.trim().to_string();
        if !password.is_empty() {
            if password.chars().count() < MIN_PASSWORD {
                warn!(
                    "RCON reste fermé : le mot de passe (rcon.password) doit faire {} caractères au moins",
                    MIN_PASSWORD
                );
            } else {
                let (tx, rx) = mpsc::channel();
                match rcon::start(&self.cfg.rcon_bind, self.cfg.rcon_port, password, tx) {
                    Ok(addr) => {
                        self.rcon_rx = Some(rx);
                        self.rcon_addr = Some(addr);
                        info!("RCON ouvert sur {} (TCP)", addr);
                        if !addr.ip().is_loopback() {
                            warn!("RCON n'est pas chiffré : réservez-le à un réseau de confiance ou à un tunnel SSH");
                        }
                    }
                    Err(e) => error!(
                        "RCON : impossible de l'ouvrir sur {}:{} ({})",
                        self.cfg.rcon_bind, self.cfg.rcon_port, e
                    ),
                }
            }
        }
        if self.cfg.query_enabled {
            let port = if self.cfg.query_port == 0 {
                self.cfg.port
            } else {
                self.cfg.query_port
            };
            let shared: query::Shared = Default::default();
            let bind = if self.cfg.ip.is_empty() {
                "0.0.0.0"
            } else {
                self.cfg.ip.as_str()
            };
            match query::start(bind, port, shared.clone()) {
                Ok(addr) => {
                    self.query_info = Some(shared);
                    self.query_refresh();
                    info!("Query ouvert sur {} (UDP)", addr);
                }
                Err(e) => error!(
                    "Query : impossible d'écouter sur le port UDP {} ({})",
                    port, e
                ),
            }
        }
    }

    /// Lance les commandes arrivées par RCON et renvoie ce qu'elles ont écrit.
    pub(super) fn rcon_tick(&mut self) {
        let Some(rx) = self.rcon_rx.as_ref() else {
            return;
        };
        let waiting: Vec<rcon::RconCommand> = rx.try_iter().take(16).collect();
        for cmd in waiting {
            crate::log::capture_begin();
            self.command(&cmd.line);
            self.enter_main();
            let out = crate::log::capture_end();
            let _ = cmd.reply.send(out);
        }
    }

    /// Met à jour ce que Query publie (chaque seconde).
    pub(super) fn query_refresh(&mut self) {
        let Some(shared) = self.query_info.clone() else {
            return;
        };
        let info = query::QueryInfo {
            motd: self.cfg.server_name.clone(),
            map: self.cfg.world_name.clone(),
            version: self.cfg.game_version.clone(),
            // (sans les joueurs rendus invisibles : Query répond à tout Internet)
            players: self.listed_players(),
            max_players: self.cfg.max_players,
            white_list: self.cfg.white_list,
            host_ip: if self.cfg.ip.is_empty() {
                "0.0.0.0".into()
            } else {
                self.cfg.ip.clone()
            },
            host_port: self.cfg.port,
        };
        if let Ok(mut slot) = shared.write() {
            *slot = info;
        };
    }
}
