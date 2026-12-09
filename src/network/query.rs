//! Query (protocole « GameSpy 4 », UDP) : ce que lisent les sites de classement de serveurs
//! (nom, joueurs connectés, version). Ne donne rien d'autre que ce que voit déjà un joueur.
//!
//! Demande : FE FD, type (9 : poignée de main, 0 : état), numéro de session (4 octets), puis
//! pour l'état le jeton reçu (i32 gros-boutiste) et, pour l'état complet, 4 octets de remplissage.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Ce que le serveur publie, mis à jour chaque seconde.
#[derive(Clone, Default)]
pub struct QueryInfo {
    pub motd: String,
    pub map: String,
    pub version: String,
    pub players: Vec<String>,
    pub max_players: u32,
    pub white_list: bool,
    pub host_ip: String,
    pub host_port: u16,
}

pub type Shared = Arc<RwLock<QueryInfo>>;

/// Jeton de la poignée de main : dépend de l'adresse et d'un secret qui change toutes les
/// 30 secondes (le précédent reste valable), sans rien garder en mémoire par adresse.
fn token(secret: u64, ip: IpAddr, period: u64) -> i32 {
    let mut h: u64 = secret ^ period.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let bytes: Vec<u8> = match ip {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    };
    for b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01B3);
        h ^= h >> 29;
    }
    (h as i32) & 0x7fff_ffff
}

fn period(start: Instant) -> u64 {
    start.elapsed().as_secs() / 30
}

fn cstr(out: &mut Vec<u8>, s: &str) {
    out.extend(s.bytes().filter(|b| *b != 0));
    out.push(0);
}

/// Réponse à une demande (None : demande ignorée).
pub fn answer(
    req: &[u8],
    from: IpAddr,
    secret: u64,
    now: u64,
    info: &QueryInfo,
) -> Option<Vec<u8>> {
    if req.len() < 7 || req[0] != 0xFE || req[1] != 0xFD {
        return None;
    }
    let session = &req[3..7];
    let mut out = vec![req[2]];
    out.extend_from_slice(session);
    match req[2] {
        9 => {
            cstr(&mut out, &token(secret, from, now).to_string());
            Some(out)
        }
        0 if req.len() >= 11 => {
            let got = i32::from_be_bytes([req[7], req[8], req[9], req[10]]);
            let ok =
                got == token(secret, from, now) || (now > 0 && got == token(secret, from, now - 1));
            if !ok {
                return None;
            }
            let count = info.players.len().to_string();
            let max = info.max_players.to_string();
            if req.len() >= 15 {
                // État complet : paires clé/valeur puis la liste des joueurs
                out.extend_from_slice(b"splitnum\0\x80\0");
                let pairs = [
                    ("hostname", info.motd.as_str()),
                    ("gametype", "SMP"),
                    ("game_id", "MINECRAFTPE"),
                    ("version", info.version.as_str()),
                    ("server_engine", &format!("Basalt {}", crate::VERSION)),
                    ("plugins", &format!("Basalt {}", crate::VERSION)),
                    ("map", info.map.as_str()),
                    ("numplayers", &count),
                    ("maxplayers", &max),
                    ("whitelist", if info.white_list { "on" } else { "off" }),
                    ("hostip", info.host_ip.as_str()),
                    ("hostport", &info.host_port.to_string()),
                ];
                for (k, v) in pairs {
                    cstr(&mut out, k);
                    cstr(&mut out, v);
                }
                out.extend_from_slice(b"\0\x01player_\0\0");
                for name in &info.players {
                    cstr(&mut out, name);
                }
                out.push(0);
            } else {
                cstr(&mut out, &info.motd);
                cstr(&mut out, "SMP");
                cstr(&mut out, &info.map);
                cstr(&mut out, &count);
                cstr(&mut out, &max);
                out.extend_from_slice(&info.host_port.to_le_bytes());
                cstr(&mut out, &info.host_ip);
            }
            Some(out)
        }
        _ => None,
    }
}

/// Ouvre Query sur ce port UDP. Rend l'adresse écoutée.
pub fn start(bind: &str, port: u16, info: Shared) -> std::io::Result<SocketAddr> {
    let socket = UdpSocket::bind((bind, port))?;
    let addr = socket.local_addr()?;
    // (tiré au hasard : un secret devinable laisserait calculer le jeton d'une autre adresse,
    // et servir de Query pour renvoyer des réponses vers elle)
    let mut bytes = [0u8; 8];
    let secret = if crate::security::crypto::os_random(&mut bytes) {
        u64::from_le_bytes(bytes)
    } else {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ (Arc::as_ptr(&info) as u64).rotate_left(17)
    };
    let start = Instant::now();
    std::thread::Builder::new()
        .name("query".into())
        .spawn(move || {
            let mut buf = [0u8; 64];
            // Au plus 200 réponses par seconde : le port ne sert pas d'amplificateur
            let mut window = (Instant::now(), 0u32);
            loop {
                let Ok((n, from)) = socket.recv_from(&mut buf) else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                if window.0.elapsed() >= Duration::from_secs(1) {
                    window = (Instant::now(), 0);
                }
                if window.1 >= 200 {
                    continue;
                }
                window.1 += 1;
                let reply = match info.read() {
                    Ok(i) => answer(&buf[..n], from.ip(), secret, period(start), &i),
                    Err(_) => None,
                };
                if let Some(r) = reply {
                    let _ = socket.send_to(&r, from);
                }
            }
        })?;
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_answers_handshake_then_stats() {
        let info: Shared = Arc::new(RwLock::new(QueryInfo {
            motd: "Mon serveur".into(),
            map: "world".into(),
            version: "1.26.60".into(),
            players: vec!["Zoe".into(), "Alex".into()],
            max_players: 20,
            white_list: false,
            host_ip: "0.0.0.0".into(),
            host_port: 19132,
        }));
        let addr = start("127.0.0.1", 0, info).unwrap();
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.send_to(&[0xFE, 0xFD, 9, 0, 0, 0, 1], addr).unwrap();
        let mut buf = [0u8; 1500];
        let n = s.recv(&mut buf).unwrap();
        assert_eq!(&buf[..5], &[9, 0, 0, 0, 1]);
        let tok: i32 = std::str::from_utf8(&buf[5..n - 1])
            .unwrap()
            .parse()
            .unwrap();
        let mut req = vec![0xFE, 0xFD, 0, 0, 0, 0, 1];
        req.extend_from_slice(&tok.to_be_bytes());
        // État simple
        s.send_to(&req, addr).unwrap();
        let n = s.recv(&mut buf).unwrap();
        let text = String::from_utf8_lossy(&buf[5..n]);
        assert!(
            text.starts_with("Mon serveur\0SMP\0world\x002\x0020\0"),
            "{:?}",
            text
        );
        // État complet
        req.extend_from_slice(&[0, 0, 0, 0]);
        s.send_to(&req, addr).unwrap();
        let n = s.recv(&mut buf).unwrap();
        let text = String::from_utf8_lossy(&buf[5..n]);
        assert!(text.contains("numplayers\x002\0") && text.contains("player_\0\0Zoe\0Alex\0\0"));
        // Mauvais jeton : pas de réponse
        let mut bad = vec![0xFE, 0xFD, 0, 0, 0, 0, 1];
        bad.extend_from_slice(&(tok ^ 1).to_be_bytes());
        s.send_to(&bad, addr).unwrap();
        assert!(s.recv(&mut buf).is_err());
    }
}
