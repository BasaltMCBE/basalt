//! Bannissements par pseudo et par adresse IP : `/ban`, `/ban-ip`, `/pardon`, `/pardon-ip`,
//! `/banlist`, le refus à la connexion, et ce que les plugins en font (`server.bans`).

use super::*;
use crate::permission::bans::{describe, parse_duration, Ban};

/// Ce qu'un bannissement d'adresse retient d'une adresse. En IPv4, l'adresse (y compris
/// quand elle arrive écrite en IPv6, `::ffff:1.2.3.4`). En IPv6, le réseau /64 : une box
/// donne tout un /64 à ses appareils, qui y changent d'adresse d'eux-mêmes chaque jour —
/// bannir une seule adresse IPv6 ne tenait donc que jusqu'au lendemain (ou jusqu'à la
/// prochaine reconnexion d'un joueur qui le sait).
pub(super) fn ban_key(ip: std::net::IpAddr) -> String {
    match ip.to_canonical() {
        std::net::IpAddr::V6(v6) => {
            let s = v6.segments();
            std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0).to_string()
        }
        v4 => v4.to_string(),
    }
}

impl Server {
    /// Refait la photo des bannissements que lisent les plugins.
    pub(super) fn refresh_bans_snap(&mut self) {
        let snap = |list: Vec<Ban>, ip: bool| {
            list.into_iter().map(move |b| {
                (
                    b.target,
                    ip,
                    b.reason,
                    b.by,
                    b.expires.map(|e| e as i64).unwrap_or(-1),
                )
            })
        };
        self.bans_snap = Arc::new(
            snap(self.banned_players.list(), false)
                .chain(snap(self.banned_ips.list(), true))
                .collect(),
        );
    }

    /// Message de refus si ce pseudo ou cette adresse est banni, dans la langue du joueur.
    /// `xuid` : son compte Xbox, s'il a été vérifié (le bannissement suit le compte).
    pub(super) fn ban_refusal(
        &mut self,
        name: &str,
        xuid: Option<&str>,
        ip: std::net::IpAddr,
        lang: &str,
    ) -> Option<String> {
        let ban = self
            .banned_players
            .get_player(name, xuid)
            .or_else(|| self.banned_ips.get(&ban_key(ip)))
            // (un bannissement d'avant, noté à l'adresse IPv6 complète)
            .or_else(|| self.banned_ips.get(&ip.to_string()))?;
        Some(Self::ban_message(&ban, lang))
    }

    /// Ce que voit un joueur banni : la durée qui reste et la raison.
    fn ban_message(ban: &Ban, lang: &str) -> String {
        let mut text = match ban.remaining(crate::permission::bans::now()) {
            Some(left) => crate::lang::tr(lang, "login.banned_for", &[&describe(left)]),
            None => crate::lang::tr(lang, "login.banned", &[]),
        };
        if !ban.reason.is_empty() {
            text.push('\n');
            text.push_str(&crate::lang::tr(lang, "login.ban_reason", &[&ban.reason]));
        }
        text
    }

    /// Expulse, dans tous les mondes, les joueurs que ce bannissement vise.
    fn kick_banned(&mut self, ban: &Ban, by_ip: bool) {
        let back = self.realm.clone();
        let hit: Vec<(String, SocketAddr, String)> = self
            .everyone()
            .into_iter()
            .filter(|(_, a, c)| {
                if by_ip {
                    ban_key(a.ip()) == ban.target || a.ip().to_string() == ban.target
                } else {
                    c.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&ban.target))
                        || ban.xuid.as_deref().is_some_and(|x| x == c.xuid)
                }
            })
            .map(|(w, a, c)| (w.to_string(), *a, c.lang.clone()))
            .collect();
        for (world, addr, lang) in hit {
            self.enter(&world);
            let message = Self::ban_message(ban, &lang);
            self.kick(&addr, &message);
        }
        self.enter(&back);
    }

    /// Adresse IP d'un joueur en jeu, dans n'importe quel monde.
    fn ip_of_player(&self, name: &str) -> Option<String> {
        self.everyone()
            .into_iter()
            .find(|(_, _, c)| {
                c.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
            .map(|(_, a, _)| ban_key(a.ip()))
    }

    /// Bannit un pseudo ou une adresse. `seconds` : durée (`None` : définitif). Rend le texte
    /// de la réponse.
    pub(super) fn ban(
        &mut self,
        by: &str,
        target: &str,
        by_ip: bool,
        seconds: Option<u64>,
        reason: &str,
    ) -> Result<String, String> {
        let target = target.trim();
        let ip = if by_ip {
            match target.parse::<std::net::IpAddr>() {
                Ok(ip) => ban_key(ip),
                // (le pseudo d'un joueur en jeu : son adresse)
                Err(_) => self.ip_of_player(target).ok_or_else(|| {
                    format!(
                        "« {} » n'est ni une adresse IP ni un joueur en jeu",
                        crate::log::clean(target, 40)
                    )
                })?,
            }
        } else {
            if target.is_empty()
                || target.len() > 32
                || target.chars().any(|c| c.is_control() || c == '|')
            {
                return Err("pseudo invalide".into());
            }
            target.to_string()
        };
        // (joueur en jeu au compte vérifié : le bannissement suit son compte)
        let xuid = if by_ip { None } else { self.verified_xuid(&ip) };
        let list = if by_ip {
            &mut self.banned_ips
        } else {
            &mut self.banned_players
        };
        let ban = list
            .add_player(&ip, xuid.as_deref(), by, reason, seconds)
            .map_err(|e| format!("bannissement non enregistré : {}", e))?;
        let what = if by_ip {
            format!("L'adresse {}", ban.target)
        } else {
            target.to_string()
        };
        let span = match seconds {
            Some(s) => format!(" pour {}", describe(s)),
            None => String::new(),
        };
        let why = if ban.reason.is_empty() {
            String::new()
        } else {
            format!(" ({})", ban.reason)
        };
        info!("{} banni{} par {}{}", what, span, by, why);
        self.refresh_bans_snap();
        self.kick_banned(&ban, by_ip);
        Ok(format!("{} est banni{}{}", what, span, why))
    }

    /// Lève un bannissement. Vrai s'il y en avait un.
    pub(super) fn pardon(&mut self, target: &str, by_ip: bool) -> Result<bool, String> {
        let list = if by_ip {
            &mut self.banned_ips
        } else {
            &mut self.banned_players
        };
        let mut removed = list.remove(target).map_err(|e| e.to_string())?;
        // (une adresse tapée en entier lève aussi le bannissement de son réseau /64)
        if let (true, Ok(ip)) = (by_ip, target.trim().parse::<std::net::IpAddr>()) {
            removed |= list.remove(&ban_key(ip)).map_err(|e| e.to_string())?;
        }
        if removed {
            self.refresh_bans_snap();
        }
        Ok(removed)
    }

    /// Les commandes de bannissement. `who` : qui les tape (pseudo, ou « Serveur »).
    pub(super) fn ban_command(&mut self, who: &str, command: &str, args: &[String]) -> String {
        match command {
            "ban" | "ban-ip" => {
                // /ban <cible> [durée] [raison…]
                let target = args[0].clone();
                let (seconds, rest) = match args.get(1).and_then(|d| parse_duration(d)) {
                    Some(s) => (Some(s), &args[2.min(args.len())..]),
                    None => (None, &args[1.min(args.len())..]),
                };
                let reason = crate::log::clean(&rest.join(" "), 200);
                match self.ban(who, &target, command == "ban-ip", seconds, &reason) {
                    Ok(text) => text,
                    Err(e) => format!("§c{}", e),
                }
            }
            "pardon" | "unban" | "pardon-ip" | "unban-ip" => {
                let by_ip = command.ends_with("-ip");
                let target = args[0].trim();
                match self.pardon(target, by_ip) {
                    Ok(true) => {
                        info!("{} n'est plus banni (par {})", target, who);
                        format!("{} n'est plus banni", target)
                    }
                    Ok(false) => format!("§c{} n'est pas banni", crate::log::clean(target, 40)),
                    Err(e) => format!("§cBannissement non levé : {}", e),
                }
            }
            _ => {
                let now = crate::permission::bans::now();
                let show = |list: Vec<Ban>| -> String {
                    if list.is_empty() {
                        return "aucun".into();
                    }
                    list.iter()
                        .take(100)
                        .map(|b| match b.remaining(now) {
                            Some(left) => format!("{} ({})", b.target, describe(left)),
                            None => b.target.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                match args.first().map(|s| s.as_str()) {
                    Some("ips") => format!(
                        "Adresses bannies ({}) : {}",
                        self.banned_ips.len(),
                        show(self.banned_ips.list())
                    ),
                    _ => format!(
                        "Joueurs bannis ({}) : {}",
                        self.banned_players.len(),
                        show(self.banned_players.list())
                    ),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ban_key;

    #[test]
    fn an_address_ban_covers_what_the_player_can_change() {
        let key = |s: &str| ban_key(s.parse().unwrap());
        assert_eq!(key("203.0.113.7"), "203.0.113.7");
        // IPv4 arrivée par une écoute IPv6
        assert_eq!(key("::ffff:203.0.113.7"), "203.0.113.7");
        // IPv6 : tout le /64 de la box, quelle que soit l'adresse du jour de l'appareil
        assert_eq!(key("2001:db8:12:34:a1b2:c3d4:e5f6:1"), "2001:db8:12:34::");
        assert_eq!(key("2001:db8:12:34::99"), key("2001:db8:12:34:ffff:1:2:3"));
        assert_ne!(key("2001:db8:12:35::99"), key("2001:db8:12:34::99"));
    }
}
