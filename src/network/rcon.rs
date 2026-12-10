//! RCON (protocole « Source RCON », TCP) : lancer des commandes de console à distance, avec un
//! mot de passe. Fermé tant que `rcon.password` est vide.
//!
//! Paquet : longueur (i32 petit-boutiste, sans elle-même), numéro (i32), type (i32), texte
//! terminé par un octet nul, puis un octet nul. Types : 3 connexion, 2 commande, 0 réponse
//! (2 aussi pour la réponse à la connexion ; numéro -1 si le mot de passe est faux).

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Une commande reçue, et où renvoyer ce qu'elle a affiché.
pub struct RconCommand {
    pub line: String,
    pub reply: Sender<String>,
}

const MAX_PACKET: usize = 4096;
const MAX_CLIENTS: usize = 4;
/// Mots de passe faux tolérés par adresse et par minute
const MAX_FAILURES: u32 = 5;
/// Délai total pour s'identifier (depuis l'ouverture de la connexion). Le délai de lecture de
/// la prise (10 s) est par lecture : un client qui envoie un octet toutes les quelques secondes
/// le réarme sans fin et tenait une place sans jamais donner de mot de passe (« slowloris »).
/// Cette échéance absolue borne toute la phase d'identification, octet par octet.
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);

/// Lit exactement `buf.len()` octets sans dépasser l'échéance absolue : contrairement à
/// `read_exact`, un filet d'octets ne peut pas prolonger la lecture indéfiniment.
fn read_until(s: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> std::io::Result<()> {
    let mut got = 0;
    while got < buf.len() {
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "délai d'identification RCON dépassé",
            ));
        }
        match s.read(&mut buf[got..]) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "connexion RCON fermée",
                ))
            }
            Ok(n) => got += n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn read_packet(s: &mut TcpStream, deadline: Instant) -> std::io::Result<(i32, i32, String)> {
    let mut len = [0u8; 4];
    read_until(s, &mut len, deadline)?;
    let len = i32::from_le_bytes(len);
    if !(10..=MAX_PACKET as i32).contains(&len) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "paquet RCON de taille invalide",
        ));
    }
    let mut body = vec![0u8; len as usize];
    read_until(s, &mut body, deadline)?;
    let id = i32::from_le_bytes([body[0], body[1], body[2], body[3]]);
    let kind = i32::from_le_bytes([body[4], body[5], body[6], body[7]]);
    let text = &body[8..body.len() - 2];
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    Ok((id, kind, String::from_utf8_lossy(&text[..end]).into_owned()))
}

pub fn packet(id: i32, kind: i32, text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() + 14);
    out.extend_from_slice(&((bytes.len() + 10) as i32).to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(bytes);
    out.extend_from_slice(&[0, 0]);
    out
}

/// Adresse comptée pour les mots de passe faux : une IPv6 compte pour tout son /64 (une
/// box en donne des milliards, autant d'essais sinon).
fn source(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) if v.to_ipv4_mapped().is_none() => {
            let s = v.segments();
            IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        IpAddr::V6(v) => IpAddr::V4(
            v.to_ipv4_mapped()
                .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED),
        ),
        v4 => v4,
    }
}

/// Comparaison en temps constant (le mot de passe ne se devine pas au chronomètre).
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0xff);
    }
    diff == 0
}

/// Ouvre RCON ; les commandes arrivent par `tx`. Rend l'adresse écoutée.
pub fn start(
    bind: &str,
    port: u16,
    password: String,
    tx: Sender<RconCommand>,
) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind((bind, port))?;
    let addr = listener.local_addr()?;
    let clients = Arc::new(AtomicUsize::new(0));
    let failures: Arc<Mutex<std::collections::HashMap<IpAddr, (u32, Instant)>>> =
        Default::default();
    std::thread::Builder::new()
        .name("rcon".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let peer = match stream.peer_addr() {
                    Ok(p) => source(p.ip()),
                    Err(_) => continue,
                };
                // Trop de mots de passe faux depuis cette adresse : elle attend une minute
                let blocked = failures
                    .lock()
                    .map(|f| {
                        f.get(&peer).is_some_and(|(n, at)| {
                            *n >= MAX_FAILURES && at.elapsed() < Duration::from_secs(60)
                        })
                    })
                    .unwrap_or(false);
                if blocked || clients.load(Ordering::Relaxed) >= MAX_CLIENTS {
                    continue;
                }
                clients.fetch_add(1, Ordering::Relaxed);
                let (clients, failures, password, tx) = (
                    clients.clone(),
                    failures.clone(),
                    password.clone(),
                    tx.clone(),
                );
                let _ = std::thread::Builder::new()
                    .name("rcon-client".into())
                    .spawn(move || {
                        let _ = serve(stream, peer, &password, &tx, &failures);
                        clients.fetch_sub(1, Ordering::Relaxed);
                    });
            }
        })?;
    Ok(addr)
}

fn serve(
    mut s: TcpStream,
    peer: IpAddr,
    password: &str,
    tx: &Sender<RconCommand>,
    failures: &Mutex<std::collections::HashMap<IpAddr, (u32, Instant)>>,
) -> std::io::Result<()> {
    // (10 s pour donner le mot de passe : quatre connexions muettes ne bloquent pas RCON)
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    let opened = Instant::now();
    let mut authed = false;
    loop {
        // Avant l'identification, toute la lecture doit tenir dans AUTH_TIMEOUT depuis
        // l'ouverture ; une fois identifié, chaque commande a tout le temps (le délai de prise
        // de 120 s ferme une connexion vraiment inactive).
        let deadline = if authed {
            Instant::now() + Duration::from_secs(300)
        } else {
            opened + AUTH_TIMEOUT
        };
        let (id, kind, text) = read_packet(&mut s, deadline)?;
        match kind {
            3 => {
                if same(&text, password) {
                    authed = true;
                    s.set_read_timeout(Some(Duration::from_secs(120)))?;
                    s.write_all(&packet(id, 2, ""))?;
                    info!("RCON : connexion acceptée depuis {}", peer);
                } else {
                    if let Ok(mut f) = failures.lock() {
                        let e = f.entry(peer).or_insert((0, Instant::now()));
                        if e.1.elapsed() > Duration::from_secs(60) {
                            *e = (0, Instant::now());
                        }
                        e.0 += 1;
                        if f.len() > 10_000 {
                            // (on oublie les adresses dont la minute est passée, pas les autres :
                            // sinon beaucoup d'adresses effaceraient le blocage de toutes)
                            f.retain(|_, (_, at)| at.elapsed() <= Duration::from_secs(60));
                        }
                    }
                    warn!("RCON : mot de passe faux depuis {}", peer);
                    s.write_all(&packet(-1, 2, ""))?;
                    return Ok(());
                }
            }
            2 if authed => {
                let (reply, answer) = channel();
                let line = text.trim().trim_start_matches('/').to_string();
                if line.is_empty() {
                    s.write_all(&packet(id, 0, ""))?;
                    continue;
                }
                info!("RCON ({}) : {}", peer, crate::log::clean(&line, 256));
                if tx.send(RconCommand { line, reply }).is_err() {
                    return Ok(());
                }
                let out = answer
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap_or_else(|_| "(pas de réponse du serveur)".into());
                // (une longue réponse part en plusieurs paquets, comme le jeu de référence)
                let mut rest = out.as_str();
                loop {
                    let mut cut = rest.len().min(MAX_PACKET - 20);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    s.write_all(&packet(id, 0, &rest[..cut]))?;
                    rest = &rest[cut..];
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            _ => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcon_logs_in_and_runs_commands() {
        let (tx, rx) = channel::<RconCommand>();
        let addr = start("127.0.0.1", 0, "secret-123".into(), tx).unwrap();
        std::thread::spawn(move || {
            for cmd in rx {
                let _ = cmd.reply.send(format!("fait : {}", cmd.line));
            }
        });
        let soon = || Instant::now() + Duration::from_secs(5);
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(&packet(7, 3, "secret-123")).unwrap();
        let (id, kind, _) = read_packet(&mut s, soon()).unwrap();
        assert_eq!((id, kind), (7, 2));
        s.write_all(&packet(8, 2, "/list")).unwrap();
        let (id, kind, text) = read_packet(&mut s, soon()).unwrap();
        assert_eq!((id, kind, text.as_str()), (8, 0, "fait : list"));
        // Mauvais mot de passe : numéro -1, et la connexion se ferme
        let mut bad = TcpStream::connect(addr).unwrap();
        bad.write_all(&packet(1, 3, "faux")).unwrap();
        let (id, _, _) = read_packet(&mut bad, soon()).unwrap();
        assert_eq!(id, -1);
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "abcd"));
        assert_eq!(
            source("2001:db8:1:2:3:4:5:6".parse().unwrap()),
            "2001:db8:1:2::".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            source("::ffff:1.2.3.4".parse().unwrap()),
            "1.2.3.4".parse::<IpAddr>().unwrap()
        );
    }

    /// Un client « slowloris » envoie un octet toutes les 120 ms sans jamais s'identifier :
    /// le délai de lecture par prise (réarmé à chaque octet) ne l'arrête pas, mais l'échéance
    /// absolue de `read_until` coupe la lecture à temps. Sans ce correctif, la connexion
    /// occupait une place de RCON indéfiniment.
    #[test]
    fn a_trickle_of_bytes_cannot_hold_the_connection_open() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // Le client envoie un octet toutes les 100 ms : bien plus souvent que le délai de prise
        // (1 s), donc ce délai ne se déclenche jamais — seule l'échéance absolue peut couper.
        // (Avec 200 ms, un retard d'ordonnancement sur macOS déclenchait le délai de prise
        // avant l'échéance : la compilation de v0.3.1 a échoué à 318 ms.)
        std::thread::spawn(move || {
            let mut c = TcpStream::connect(addr).unwrap();
            for _ in 0..40 {
                if c.write_all(&[0u8]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let began = Instant::now();
        // 20 octets attendus : à un octet / 100 ms, il en manquera encore à l'échéance (500 ms).
        let mut buf = [0u8; 20];
        let r = read_until(&mut s, &mut buf, began + Duration::from_millis(500));
        let waited = began.elapsed();
        assert!(r.is_err(), "la lecture au filet aurait dû être coupée");
        // Coupée peu après l'échéance, pas après les 4 s de filet.
        assert!(
            (Duration::from_millis(400)..Duration::from_secs(2)).contains(&waited),
            "coupée au mauvais moment : {:?}",
            waited
        );
    }
}
