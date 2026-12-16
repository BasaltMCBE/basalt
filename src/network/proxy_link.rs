//! Liaison entre le proxy (`basalt proxy`) et les serveurs Basalt placés derrière lui.
//!
//! Le proxy reçoit les joueurs (NetherNet, compte Xbox vérifié), puis ouvre pour chacun une
//! liaison TCP vers le serveur où il joue. Ce fichier décrit cette liaison des deux côtés :
//! `LinkServer` sur le serveur Basalt (même interface que le transport de test), et
//! `LinkClient` côté proxy.
//!
//! Format : comme le transport de test, chaque message est précédé de sa longueur (4 octets,
//! petit-boutiste). Messages :
//!
//! | Octet | Sens | Contenu |
//! |---|---|---|
//! | 0x70 | serveur → proxy | défi : version (1 octet), puis 32 octets aléatoires |
//! | 0x71 | proxy → serveur | présentation : HMAC-SHA256 (32 octets), puis l'identité en JSON |
//! | 0xfe | les deux | un lot de paquets du jeu, tel que le jeu l'envoie |
//! | 0x74 | les deux | ordre en JSON (`transfer`, `ready`, `close` ; `op` du proxy) |
//!
//! Après la présentation, chaque message (lots et ordres, dans les deux sens) est précédé de
//! sa signature : 16 octets de HMAC-SHA256, avec une clé propre à la liaison et au sens
//! (tirée du secret et du défi), sur le numéro du message puis son contenu. Le numéro n'est
//! pas envoyé : chaque côté compte. Un message modifié, ajouté, rejoué, retiré ou déplacé
//! ferme la liaison.
//!
//! **Sécurité.** Le serveur n'écoute que sur l'adresse réglée (`proxy.bind`, 127.0.0.1 par
//! défaut) et n'accepte que les adresses de `proxy.allowed`. Chaque liaison doit prouver
//! qu'elle connaît le secret partagé : la présentation est signée (HMAC-SHA256) avec le défi,
//! tiré au hasard pour cette liaison, donc une présentation interceptée ne peut pas être
//! rejouée. Sans présentation valable dans les 5 secondes, la liaison est fermée. Ensuite,
//! la signature de chaque message empêche d'y glisser un paquet ou un ordre (par exemple
//! « opérateur du réseau ») et prouve au proxy que le serveur connaît, lui aussi, le secret.
//! Les messages ne sont pas chiffrés : entre deux machines, un tunnel (WireGuard, SSH) garde
//! le trafic des joueurs confidentiel.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::json::{self, Value};
use crate::transport::{NetEvent, Traffic, MAX_PACKET_GAME, MAX_PACKET_LOGIN};

/// Version de la liaison : un proxy et un serveur de versions différentes refusent de se parler.
pub const LINK_VERSION: u8 = 2;
pub const MSG_CHALLENGE: u8 = 0x70;
pub const MSG_HELLO: u8 = 0x71;
pub const MSG_CONTROL: u8 = 0x74;
pub const MSG_BATCH: u8 = 0xfe;

/// Délai pour se présenter, une fois la liaison ouverte.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Taille maximale de la présentation.
const MAX_HELLO: usize = 16 * 1024;
/// Données en attente d'envoi ; au-delà, la liaison est fermée.
const MAX_BACKLOG: usize = 64 * 1024 * 1024;
/// Liaisons qui ne se sont pas encore présentées ; au-delà, les nouvelles sont refusées.
const MAX_UNVERIFIED: usize = 64;

/// Contexte signé avec le défi : une signature faite pour autre chose ne vaut pas ici.
const HMAC_CONTEXT: &[u8] = b"basalt-proxy-link-1";
/// Longueur de la signature placée devant chaque message après la présentation.
pub const TAG: usize = 16;

/// Signatures des messages d'une liaison présentée : une clé par sens, tirée du secret et du
/// défi de cette liaison, et le nombre de messages déjà passés dans chaque sens.
struct Seal {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    sent: u64,
    received: u64,
}

impl Seal {
    /// `proxy` : vrai du côté du proxy (il envoie avec la clé « proxy → serveur »).
    fn new(secret: &[u8], nonce: &[u8], proxy: bool) -> Seal {
        let key = |direction: &[u8]| {
            let mut label = b"basalt-proxy-link-2 ".to_vec();
            label.extend_from_slice(direction);
            label.extend_from_slice(nonce);
            let mac = crate::security::crypto::hmac(
                &|d: &[u8]| crate::security::crypto::sha256(d).to_vec(),
                secret,
                &label,
            );
            let mut out = [0u8; 32];
            out.copy_from_slice(&mac[..32]);
            out
        };
        let (to_server, to_proxy) = (key(b"proxy->server"), key(b"server->proxy"));
        Seal {
            send_key: if proxy { to_server } else { to_proxy },
            recv_key: if proxy { to_proxy } else { to_server },
            sent: 0,
            received: 0,
        }
    }

    fn tag(key: &[u8; 32], number: u64, payload: &[u8]) -> [u8; TAG] {
        let mut message = Vec::with_capacity(8 + payload.len());
        message.extend_from_slice(&number.to_le_bytes());
        message.extend_from_slice(payload);
        let mac = crate::security::crypto::hmac(
            &|d: &[u8]| crate::security::crypto::sha256(d).to_vec(),
            key,
            &message,
        );
        let mut out = [0u8; TAG];
        out.copy_from_slice(&mac[..TAG]);
        out
    }

    /// Le message à envoyer : signature, puis contenu.
    fn seal(&mut self, payload: &[u8]) -> Vec<u8> {
        let mut out = Self::tag(&self.send_key, self.sent, payload).to_vec();
        self.sent += 1;
        out.extend_from_slice(payload);
        out
    }

    /// Le contenu d'un message reçu, si sa signature est la bonne pour son rang.
    fn open(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        if message.len() <= TAG {
            return None;
        }
        let (tag, payload) = message.split_at(TAG);
        if !same(tag, &Self::tag(&self.recv_key, self.received, payload)) {
            return None;
        }
        self.received += 1;
        Some(payload.to_vec())
    }
}

/// Signature d'une présentation.
pub fn sign(secret: &[u8], nonce: &[u8], hello: &[u8]) -> [u8; 32] {
    let mut message = Vec::with_capacity(HMAC_CONTEXT.len() + nonce.len() + hello.len());
    message.extend_from_slice(HMAC_CONTEXT);
    message.extend_from_slice(nonce);
    message.extend_from_slice(hello);
    let mac = crate::security::crypto::hmac(
        &|d: &[u8]| crate::security::crypto::sha256(d).to_vec(),
        secret,
        &message,
    );
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac[..32]);
    out
}

/// Comparaison qui prend le même temps quel que soit le premier octet différent.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Lit (ou crée au premier démarrage) le secret partagé : 32 octets aléatoires, en hexadécimal.
/// Le même fichier est copié sur le proxy et sur chaque serveur.
pub fn load_or_create_secret(path: &std::path::Path) -> Result<Vec<u8>, String> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let hex = text.trim();
        let bytes: Option<Vec<u8>> = (0..hex.len())
            .step_by(2)
            .map(|i| {
                hex.get(i..i + 2)
                    .and_then(|p| u8::from_str_radix(p, 16).ok())
            })
            .collect();
        return match bytes {
            Some(b) if b.len() >= 16 => Ok(b),
            _ => Err(format!(
                "{} : secret illisible (64 caractères hexadécimaux attendus)",
                path.display()
            )),
        };
    }
    let mut secret = [0u8; 32];
    if !crate::security::crypto::os_random(&mut secret) {
        return Err("tirage aléatoire du secret impossible".into());
    }
    let hex: String = secret.iter().map(|b| format!("{:02x}", b)).collect();
    std::fs::write(path, format!("{}\n", hex))
        .map_err(|e| format!("{} : écriture impossible ({})", path.display(), e))?;
    restrict_permissions(path);
    Ok(secret.to_vec())
}

/// Fichier secret lisible par son propriétaire seulement (Unix).
fn restrict_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Identité d'un joueur, vérifiée par le proxy et transmise au serveur.
#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    pub name: String,
    pub xuid: String,
    /// Adresse réelle du joueur (celle que le proxy voit)
    pub address: SocketAddr,
    pub protocol: i32,
    /// Numéro d'entité du joueur, fixé par le proxy et le même sur tous les serveurs : le jeu
    /// garde celui du premier serveur, les suivants doivent le reprendre.
    pub entity: i64,
    /// Arrivée par transfert : le jeu du joueur a déjà un monde chargé (pas d'écran de
    /// chargement, pas de packs ni de StartGame).
    pub transfer: bool,
    /// Dimension où se trouve le jeu du joueur (transfert seulement)
    pub dimension: i32,
    /// Compte Xbox vérifié par le proxy
    pub authenticated: bool,
    /// Opérateur du réseau (ops.txt du proxy) : opérateur sur ce serveur aussi, en plus des
    /// opérateurs de son propre ops.txt
    pub op: bool,
}

impl Hello {
    pub fn to_json(&self) -> String {
        let mut v = Value::Obj(Vec::new());
        v.set("name", Value::Str(self.name.clone()));
        v.set("xuid", Value::Str(self.xuid.clone()));
        v.set("address", Value::Str(self.address.to_string()));
        v.set("protocol", Value::Num(self.protocol as f64));
        v.set("entity", Value::Str(self.entity.to_string()));
        v.set("transfer", Value::Bool(self.transfer));
        v.set("dimension", Value::Num(self.dimension as f64));
        v.set("authenticated", Value::Bool(self.authenticated));
        v.set("op", Value::Bool(self.op));
        v.to_json()
    }

    pub fn from_json(text: &str) -> Option<Hello> {
        let v = json::parse(text).ok()?;
        let name = v.get("name")?.as_str()?.to_string();
        let xuid = v.get("xuid")?.as_str()?.to_string();
        // Mêmes règles que le jeu : 1 à 16 caractères, sans caractère de contrôle
        if name.is_empty()
            || name.chars().count() > 16
            || name.chars().any(|c| c.is_control())
            || xuid.len() > 32
            || !xuid.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let address: SocketAddr = v.get("address")?.as_str()?.parse().ok()?;
        let entity: i64 = v.get("entity")?.as_str()?.parse().ok()?;
        if entity <= 0 {
            return None;
        }
        Some(Hello {
            name,
            xuid,
            address,
            protocol: v.get("protocol")?.as_f64()? as i32,
            entity,
            transfer: v.get("transfer").and_then(|b| b.as_bool()).unwrap_or(false),
            dimension: v.get("dimension").and_then(|d| d.as_f64()).unwrap_or(0.0) as i32,
            authenticated: v
                .get("authenticated")
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            op: v.get("op").and_then(|b| b.as_bool()).unwrap_or(false),
        })
    }
}

/// Ordre échangé sur la liaison : du serveur au proxy, sauf `Op` (du proxy au serveur).
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// Le joueur part vers un autre serveur : `target` est le nom d'un serveur du proxy ou
    /// son adresse « hôte:port ». Le serveur a déjà retiré de l'écran du joueur tout ce qu'il
    /// lui montrait.
    Transfer { target: String, dimension: i32 },
    /// Le joueur est apparu (fin d'une arrivée) : le proxy peut considérer le transfert réussi.
    Ready,
    /// Le serveur ferme normalement la liaison (exclusion, arrêt) : le joueur quitte le
    /// réseau. Une liaison coupée sans cet ordre est un serveur arrêté net : le proxy ramène
    /// alors le joueur sur le serveur de repli.
    Close,
    /// Du proxy au serveur : le joueur devient (ou n'est plus) opérateur du réseau.
    Op(bool),
}

impl Control {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Value::Obj(Vec::new());
        match self {
            Control::Transfer { target, dimension } => {
                v.set("type", Value::Str("transfer".into()));
                v.set("target", Value::Str(target.clone()));
                v.set("dimension", Value::Num(*dimension as f64));
            }
            Control::Ready => v.set("type", Value::Str("ready".into())),
            Control::Close => v.set("type", Value::Str("close".into())),
            Control::Op(op) => {
                v.set("type", Value::Str("op".into()));
                v.set("op", Value::Bool(*op));
            }
        }
        let mut out = vec![MSG_CONTROL];
        out.extend_from_slice(v.to_json().as_bytes());
        out
    }

    pub fn decode(message: &[u8]) -> Option<Control> {
        if message.first() != Some(&MSG_CONTROL) {
            return None;
        }
        let v = json::parse(std::str::from_utf8(&message[1..]).ok()?).ok()?;
        match v.get("type")?.as_str()? {
            "transfer" => Some(Control::Transfer {
                target: v.get("target")?.as_str()?.chars().take(300).collect(),
                dimension: v.get("dimension").and_then(|d| d.as_f64()).unwrap_or(0.0) as i32,
            }),
            "ready" => Some(Control::Ready),
            "close" => Some(Control::Close),
            "op" => Some(Control::Op(v.get("op")?.as_bool()?)),
            _ => None,
        }
    }
}

/// Lit les messages complets d'un tampon (longueur sur 4 octets puis contenu).
/// `Err` : longueur absurde, la liaison est à fermer.
fn take_messages(
    inbuf: &mut Vec<u8>,
    max: usize,
    out: &mut Vec<Vec<u8>>,
) -> Result<(), &'static str> {
    let mut at = 0;
    let mut fault = Ok(());
    while inbuf.len() - at >= 4 {
        let len =
            u32::from_le_bytes([inbuf[at], inbuf[at + 1], inbuf[at + 2], inbuf[at + 3]]) as usize;
        if len == 0 || len > max {
            fault = Err("message trop gros");
            break;
        }
        if inbuf.len() - at - 4 < len {
            break;
        }
        out.push(inbuf[at + 4..at + 4 + len].to_vec());
        at += 4 + len;
    }
    inbuf.drain(..at);
    fault
}

/// Lit sans bloquer ce qui est arrivé. Renvoie vrai si la liaison est fermée.
fn read_into(stream: &mut TcpStream, inbuf: &mut Vec<u8>, limit: usize, bytes: &mut u64) -> bool {
    read_upto(stream, inbuf, limit, bytes, usize::MAX)
}

/// Comme `read_into`, mais s'arrête après `budget` octets lus (le reste attend dans TCP).
fn read_upto(
    stream: &mut TcpStream,
    inbuf: &mut Vec<u8>,
    limit: usize,
    bytes: &mut u64,
    budget: usize,
) -> bool {
    let mut chunk = [0u8; 16 * 1024];
    let mut taken = 0usize;
    loop {
        if taken >= budget {
            return false;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return true,
            Ok(n) => {
                inbuf.extend_from_slice(&chunk[..n]);
                *bytes += n as u64;
                taken += n;
                if inbuf.len() > limit {
                    return false; // de quoi juger le message en attente
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => return false,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return true,
        }
    }
}

/// Écrit sans bloquer ce qui attend.
fn write_out(stream: &mut TcpStream, outbuf: &mut Vec<u8>) {
    while !outbuf.is_empty() {
        match stream.write(outbuf) {
            Ok(0) => break,
            Ok(n) => {
                outbuf.drain(..n);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn push_message(outbuf: &mut Vec<u8>, payload: &[u8]) {
    outbuf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    outbuf.extend_from_slice(payload);
}

/// Réglages du côté serveur (section `proxy` de basalt.yml).
#[derive(Clone, Debug, Default)]
pub struct LinkSettings {
    pub bind: String,
    pub port: u16,
    pub secret: Vec<u8>,
    /// Adresses autorisées à ouvrir une liaison (vide : toutes, le secret reste exigé)
    pub allowed: Vec<IpAddr>,
}

/// Liaison qui ne s'est pas encore présentée.
struct Pending {
    stream: TcpStream,
    nonce: [u8; 32],
    inbuf: Vec<u8>,
    outbuf: Vec<u8>,
    since: Instant,
}

/// Liaison d'un joueur, présentée et vérifiée.
struct Conn {
    stream: TcpStream,
    inbuf: Vec<u8>,
    outbuf: Vec<u8>,
    max_packet: usize,
    close_at: Option<Instant>,
    aborted: Option<&'static str>,
    hello: Hello,
    seal: Seal,
}

/// Côté serveur : les joueurs qui arrivent par le proxy.
pub struct LinkServer {
    listener: Option<TcpListener>,
    settings: LinkSettings,
    pending: Vec<Pending>,
    /// Clé de chaque joueur = son adresse réelle (celle du jeu, vue par le proxy) : les bans
    /// par adresse, la limite par adresse et `getAddress` des plugins restent justes.
    conns: HashMap<SocketAddr, Conn>,
    max_sessions: usize,
    pub traffic: Traffic,
    refused_logged: Option<Instant>,
    /// Rangs d'opérateur du réseau changés par le proxy, pas encore vus par le serveur
    op_changes: Vec<(SocketAddr, bool)>,
}

impl LinkServer {
    /// Pas de proxy : c'est le cas par défaut.
    pub fn off() -> LinkServer {
        LinkServer {
            listener: None,
            settings: LinkSettings::default(),
            pending: Vec::new(),
            conns: HashMap::new(),
            max_sessions: 0,
            traffic: Traffic::default(),
            refused_logged: None,
            op_changes: Vec::new(),
        }
    }

    pub fn bind(settings: LinkSettings, max_sessions: usize) -> std::io::Result<LinkServer> {
        let listener = TcpListener::bind((settings.bind.as_str(), settings.port))?;
        listener.set_nonblocking(true)?;
        Ok(LinkServer {
            listener: Some(listener),
            settings,
            pending: Vec::new(),
            conns: HashMap::new(),
            max_sessions,
            traffic: Traffic::default(),
            refused_logged: None,
            op_changes: Vec::new(),
        })
    }

    pub fn is_on(&self) -> bool {
        self.listener.is_some()
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.listener.as_ref().and_then(|l| l.local_addr().ok())
    }

    pub fn has(&self, key: &SocketAddr) -> bool {
        self.conns.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.conns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.conns.is_empty()
    }

    /// Identité transmise par le proxy pour ce joueur.
    pub fn hello(&self, key: &SocketAddr) -> Option<&Hello> {
        self.conns.get(key).map(|c| &c.hello)
    }

    fn log_refusal(&mut self, text: String) {
        let now = Instant::now();
        if self
            .refused_logged
            .map(|at| now.duration_since(at) >= Duration::from_secs(10))
            .unwrap_or(true)
        {
            self.refused_logged = Some(now);
            warn!("Liaison proxy refusée : {}", text);
        }
    }

    /// Clé libre pour un joueur : son adresse, ou la même IP avec un autre port si elle est prise.
    fn free_key(&self, asked: SocketAddr, taken: &dyn Fn(&SocketAddr) -> bool) -> SocketAddr {
        let busy = |a: &SocketAddr| self.conns.contains_key(a) || taken(a);
        if !busy(&asked) {
            return asked;
        }
        for port in 1..1024u16 {
            let key = SocketAddr::new(asked.ip(), port);
            if !busy(&key) {
                return key;
            }
        }
        asked
    }

    /// Accepte les liaisons, vérifie les présentations, lit les lots. `taken` dit si une
    /// adresse désigne déjà un joueur arrivé autrement (NetherNet en direct).
    pub fn poll(
        &mut self,
        events: &mut Vec<NetEvent>,
        taken: &dyn Fn(&SocketAddr) -> bool,
    ) -> usize {
        let Some(listener) = &self.listener else {
            return 0;
        };
        let mut accepted = Vec::new();
        while let Ok((stream, addr)) = listener.accept() {
            accepted.push((stream, addr));
        }
        for (stream, addr) in accepted {
            if !self.settings.allowed.is_empty() && !self.settings.allowed.contains(&addr.ip()) {
                self.log_refusal(format!("{} n'est pas dans proxy.allowed", addr.ip()));
                continue;
            }
            if self.pending.len() >= MAX_UNVERIFIED
                || self.conns.len() >= self.max_sessions
                || stream.set_nonblocking(true).is_err()
            {
                continue;
            }
            let _ = stream.set_nodelay(true);
            let mut nonce = [0u8; 32];
            if !crate::security::crypto::os_random(&mut nonce) {
                continue;
            }
            let mut outbuf = Vec::new();
            let mut challenge = vec![MSG_CHALLENGE, LINK_VERSION];
            challenge.extend_from_slice(&nonce);
            push_message(&mut outbuf, &challenge);
            self.pending.push(Pending {
                stream,
                nonce,
                inbuf: Vec::new(),
                outbuf,
                since: Instant::now(),
            });
        }
        // Présentations
        let now = Instant::now();
        let mut i = 0;
        while i < self.pending.len() {
            let p = &mut self.pending[i];
            write_out(&mut p.stream, &mut p.outbuf);
            let closed = read_into(
                &mut p.stream,
                &mut p.inbuf,
                MAX_HELLO + 4,
                &mut self.traffic.bytes_in,
            );
            let mut messages = Vec::new();
            let fault = take_messages(&mut p.inbuf, MAX_HELLO, &mut messages).is_err();
            if let Some(first) = messages.first() {
                let p = self.pending.swap_remove(i);
                let peer = p.stream.peer_addr().ok();
                let verdict = check_hello(&self.settings.secret, &p.nonce, first);
                match verdict {
                    Ok(hello) => {
                        let key = self.free_key(hello.address, taken);
                        let seal = Seal::new(&self.settings.secret, &p.nonce, false);
                        let mut conn = Conn {
                            stream: p.stream,
                            inbuf: p.inbuf,
                            outbuf: p.outbuf,
                            max_packet: MAX_PACKET_LOGIN,
                            close_at: None,
                            aborted: None,
                            hello,
                            seal,
                        };
                        // (ce qui suit la présentation, déjà arrivé, est gardé pour le serveur)
                        let rest: Vec<Vec<u8>> = messages.into_iter().skip(1).collect();
                        let mut prefix = Vec::new();
                        for m in rest {
                            push_message(&mut prefix, &m);
                        }
                        prefix.extend_from_slice(&conn.inbuf);
                        conn.inbuf = prefix;
                        self.conns.insert(key, conn);
                        events.push(NetEvent::Connected(key));
                    }
                    Err(why) => {
                        self.log_refusal(format!(
                            "{} : {}",
                            peer.map(|a| a.to_string()).unwrap_or_default(),
                            why
                        ));
                        let _ = p.stream.shutdown(std::net::Shutdown::Both);
                    }
                }
                continue;
            }
            if closed || fault || now.duration_since(p.since) > HELLO_TIMEOUT {
                let p = self.pending.swap_remove(i);
                if fault || !closed {
                    self.log_refusal(format!(
                        "{} : pas de présentation valable à temps",
                        p.stream
                            .peer_addr()
                            .map(|a| a.to_string())
                            .unwrap_or_default()
                    ));
                }
                let _ = p.stream.shutdown(std::net::Shutdown::Both);
                continue;
            }
            i += 1;
        }
        // Joueurs
        let mut read = 0;
        let mut gone: Vec<(SocketAddr, Option<&'static str>)> = Vec::new();
        for (addr, c) in self.conns.iter_mut() {
            if let Some(reason) = c.aborted {
                gone.push((*addr, Some(reason)));
                continue;
            }
            if matches!(c.close_at, Some(at) if at <= now) {
                gone.push((*addr, None));
                continue;
            }
            let closed = read_into(
                &mut c.stream,
                &mut c.inbuf,
                c.max_packet + TAG + 4,
                &mut self.traffic.bytes_in,
            );
            let mut messages = Vec::new();
            let mut fault = take_messages(&mut c.inbuf, c.max_packet + TAG, &mut messages).err();
            for m in messages {
                // Message modifié, glissé, rejoué ou retiré en route : la liaison est fermée
                let Some(m) = c.seal.open(&m) else {
                    fault = Some("message de la liaison proxy mal signé");
                    break;
                };
                read += 1;
                self.traffic.datagrams_in += 1;
                // Les lots du jeu, et le rang d'opérateur du réseau : le proxy n'a rien
                // d'autre à dire
                if m.first() == Some(&MSG_BATCH) {
                    events.push(NetEvent::Packet(*addr, m));
                } else if let Some(Control::Op(op)) = Control::decode(&m) {
                    if c.hello.op != op {
                        c.hello.op = op;
                        self.op_changes.push((*addr, op));
                    }
                }
            }
            if let Some(reason) = fault {
                gone.push((*addr, Some(reason)));
            } else if closed {
                gone.push((*addr, None));
            }
        }
        for (addr, reason) in gone {
            if let Some(mut c) = self.conns.remove(&addr) {
                let _ = c.stream.set_nonblocking(false);
                let _ = c.stream.set_write_timeout(Some(Duration::from_millis(200)));
                let _ = c.stream.write_all(&c.outbuf);
                let _ = c.stream.shutdown(std::net::Shutdown::Both);
            }
            events.push(NetEvent::Disconnected(addr, reason));
        }
        read
    }

    /// Met un lot (avec son 0xfe) en attente d'envoi.
    pub fn send(&mut self, addr: &SocketAddr, payload: &[u8]) {
        if let Some(c) = self.conns.get_mut(addr) {
            let sealed = c.seal.seal(payload);
            push_message(&mut c.outbuf, &sealed);
            self.traffic.datagrams_out += 1;
            self.traffic.bytes_out += payload.len() as u64;
            if c.outbuf.len() > MAX_BACKLOG {
                c.aborted = Some("le proxy ne lit plus ce qu'on lui envoie");
            }
        }
    }

    /// Octets en attente d'envoi vers le proxy pour ce joueur.
    pub fn backlog(&self, addr: &SocketAddr) -> usize {
        self.conns.get(addr).map(|c| c.outbuf.len()).unwrap_or(0)
    }

    /// Joueurs reliés par le proxy dont la file d'envoi dépasse `floor` octets, avec sa taille.
    /// Le proxy cesse de lire la liaison d'un jeu qui ne suit plus (sa file NetherNet est
    /// pleine) : c'est donc ici, côté serveur, que s'entasse ce qui attend ce jeu.
    pub fn slow_sessions(&self, floor: usize) -> impl Iterator<Item = (SocketAddr, usize)> + '_ {
        self.conns
            .iter()
            .filter(move |(_, c)| c.outbuf.len() > floor)
            .map(|(a, c)| (*a, c.outbuf.len()))
    }

    /// Opérateur du réseau : un joueur de ce pseudo, relié par le proxy, en a le rang.
    pub fn is_network_op(&self, name: &str) -> bool {
        self.conns
            .values()
            .any(|c| c.hello.op && c.hello.name.eq_ignore_ascii_case(name))
    }

    /// Joueurs dont le proxy vient de changer le rang d'opérateur du réseau.
    pub fn take_op_changes(&mut self) -> Vec<(SocketAddr, bool)> {
        std::mem::take(&mut self.op_changes)
    }

    /// Ordre pour le proxy (transfert, arrivée terminée).
    pub fn control(&mut self, addr: &SocketAddr, control: &Control) {
        let payload = control.encode();
        self.send(addr, &payload);
    }

    pub fn set_game_limits(&mut self, addr: &SocketAddr) {
        if let Some(c) = self.conns.get_mut(addr) {
            c.max_packet = MAX_PACKET_GAME;
        }
    }

    pub fn abort(&mut self, addr: &SocketAddr, reason: &'static str) {
        if let Some(c) = self.conns.get_mut(addr) {
            c.aborted.get_or_insert(reason);
        }
    }

    pub fn close(&mut self, addr: &SocketAddr, delay: Duration) {
        if let Some(c) = self.conns.get_mut(addr) {
            if c.close_at.is_none() {
                c.close_at = Some(Instant::now() + delay);
            }
        }
    }

    pub fn flush(&mut self) {
        for p in self.pending.iter_mut() {
            write_out(&mut p.stream, &mut p.outbuf);
        }
        for c in self.conns.values_mut() {
            write_out(&mut c.stream, &mut c.outbuf);
        }
    }

    pub fn shutdown(&mut self) {
        for (_, mut c) in self.conns.drain() {
            let _ = c.stream.set_nonblocking(false);
            let _ = c.stream.set_write_timeout(Some(Duration::from_millis(200)));
            let _ = c.stream.write_all(&c.outbuf);
            let _ = c.stream.shutdown(std::net::Shutdown::Both);
        }
        self.pending.clear();
    }
}

/// Vérifie une présentation : signature, puis identité lisible.
fn check_hello(secret: &[u8], nonce: &[u8], message: &[u8]) -> Result<Hello, &'static str> {
    if secret.len() < 16 {
        return Err("secret du proxy absent");
    }
    if message.first() != Some(&MSG_HELLO) || message.len() < 1 + 32 + 2 {
        return Err("présentation mal formée");
    }
    let (mac, body) = message[1..].split_at(32);
    if !same(mac, &sign(secret, nonce, body)) {
        return Err("signature invalide (secret différent ?)");
    }
    let text = std::str::from_utf8(body).map_err(|_| "identité illisible")?;
    Hello::from_json(text).ok_or("identité incomplète ou invalide")
}

/// Côté proxy : la liaison d'un joueur vers un serveur.
pub struct LinkClient {
    stream: TcpStream,
    inbuf: Vec<u8>,
    outbuf: Vec<u8>,
    /// Présentation à signer dès l'arrivée du défi
    hello: Option<Vec<u8>>,
    secret: Vec<u8>,
    /// Lots du jeu reçus avant le défi : ils partent après la présentation
    queued: Vec<Vec<u8>>,
    /// Signatures des messages, dès le défi reçu
    seal: Option<Seal>,
    pub opened_at: Instant,
    pub bytes_in: u64,
}

/// Ce que rend `LinkClient::poll`.
pub enum LinkEvent {
    Batch(Vec<u8>),
    Control(Control),
    Closed(Option<&'static str>),
}

impl LinkClient {
    /// Ouvre la liaison (avec un délai court : le serveur est sur le même réseau).
    pub fn connect(
        server: SocketAddr,
        secret: &[u8],
        hello: &Hello,
        timeout: Duration,
    ) -> std::io::Result<LinkClient> {
        let stream = TcpStream::connect_timeout(&server, timeout)?;
        stream.set_nonblocking(true)?;
        let _ = stream.set_nodelay(true);
        Ok(LinkClient {
            stream,
            inbuf: Vec::new(),
            outbuf: Vec::new(),
            hello: Some(hello.to_json().into_bytes()),
            secret: secret.to_vec(),
            queued: Vec::new(),
            seal: None,
            opened_at: Instant::now(),
            bytes_in: 0,
        })
    }

    /// Présenté (le défi est arrivé et la présentation est partie).
    pub fn introduced(&self) -> bool {
        self.hello.is_none()
    }

    /// Ordre pour le serveur (rang d'opérateur du réseau).
    pub fn control(&mut self, control: &Control) {
        self.send(&control.encode());
    }

    /// Lot du jeu (avec son 0xfe) vers le serveur.
    pub fn send(&mut self, batch: &[u8]) {
        match self.seal.as_mut() {
            Some(seal) => {
                let sealed = seal.seal(batch);
                push_message(&mut self.outbuf, &sealed);
            }
            None => self.queued.push(batch.to_vec()),
        }
    }

    pub fn backlog(&self) -> usize {
        self.outbuf.len() + self.queued.iter().map(|q| q.len()).sum::<usize>()
    }

    /// Lit ce qui est arrivé du serveur.
    pub fn poll(&mut self, out: &mut Vec<LinkEvent>) {
        self.poll_upto(out, usize::MAX);
    }

    /// Lit ce qui est arrivé du serveur, au plus `budget` octets : le reste attend dans TCP,
    /// qui freine le serveur quand il est plein.
    pub fn poll_upto(&mut self, out: &mut Vec<LinkEvent>, budget: usize) {
        let closed = read_upto(
            &mut self.stream,
            &mut self.inbuf,
            64 * 1024 * 1024,
            &mut self.bytes_in,
            budget,
        );
        let mut messages = Vec::new();
        if take_messages(&mut self.inbuf, 64 * 1024 * 1024, &mut messages).is_err() {
            out.push(LinkEvent::Closed(Some("message trop gros")));
            return;
        }
        for m in messages {
            // Après le défi, tout message du serveur porte sa signature
            let m = match self.seal.as_mut() {
                None => m,
                Some(seal) => match seal.open(&m) {
                    Some(m) => m,
                    None => {
                        out.push(LinkEvent::Closed(Some(
                            "message du serveur mal signé (secret différent, ou liaison modifiée en route)",
                        )));
                        return;
                    }
                },
            };
            match m.first() {
                Some(&MSG_CHALLENGE) if self.hello.is_some() => {
                    if m.get(1) != Some(&LINK_VERSION) || m.len() != 2 + 32 {
                        out.push(LinkEvent::Closed(Some(
                            "version de liaison différente (mettez à jour Basalt et le proxy)",
                        )));
                        return;
                    }
                    let hello = self.hello.take().unwrap_or_default();
                    let mac = sign(&self.secret, &m[2..], &hello);
                    let mut msg = vec![MSG_HELLO];
                    msg.extend_from_slice(&mac);
                    msg.extend_from_slice(&hello);
                    push_message(&mut self.outbuf, &msg);
                    let mut seal = Seal::new(&self.secret, &m[2..], true);
                    for q in std::mem::take(&mut self.queued) {
                        let sealed = seal.seal(&q);
                        push_message(&mut self.outbuf, &sealed);
                    }
                    self.seal = Some(seal);
                }
                Some(&MSG_BATCH) if self.seal.is_some() => out.push(LinkEvent::Batch(m)),
                Some(&MSG_CONTROL) if self.seal.is_some() => {
                    if let Some(c) = Control::decode(&m) {
                        out.push(LinkEvent::Control(c));
                    }
                }
                _ => {}
            }
        }
        if closed {
            out.push(LinkEvent::Closed(None));
        }
    }

    pub fn flush(&mut self) {
        write_out(&mut self.stream, &mut self.outbuf);
    }

    pub fn close(mut self) {
        let _ = self.stream.set_nonblocking(false);
        let _ = self
            .stream
            .set_write_timeout(Some(Duration::from_millis(200)));
        let _ = self.stream.write_all(&self.outbuf);
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        Hello {
            name: "Steve".into(),
            xuid: "2535400000000000".into(),
            address: "203.0.113.7:50123".parse().unwrap(),
            protocol: 2225,
            entity: (1i64 << 40) + 3,
            transfer: true,
            dimension: 0,
            authenticated: true,
            op: true,
        }
    }

    #[test]
    fn hello_round_trips_and_rejects_bad_names() {
        let h = hello();
        assert_eq!(Hello::from_json(&h.to_json()), Some(h.clone()));
        let mut bad = h.clone();
        bad.name = "a\nb".into();
        assert_eq!(Hello::from_json(&bad.to_json()), None);
        let mut bad = h;
        bad.xuid = "12a".into();
        assert_eq!(Hello::from_json(&bad.to_json()), None);
    }

    #[test]
    fn control_round_trips() {
        for c in [
            Control::Op(true),
            Control::Op(false),
            Control::Ready,
            Control::Close,
            Control::Transfer {
                target: "survie".into(),
                dimension: 1,
            },
        ] {
            assert_eq!(Control::decode(&c.encode()), Some(c));
        }
    }

    fn pump(server: &mut LinkServer, client: &mut LinkClient, events: &mut Vec<NetEvent>) {
        let mut ev = Vec::new();
        for _ in 0..200 {
            server.poll(events, &|_| false);
            server.flush();
            client.poll(&mut ev);
            client.flush();
            if !events.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_signed_hello_is_accepted_under_the_real_address() {
        let secret = vec![7u8; 32];
        let mut server = LinkServer::bind(
            LinkSettings {
                bind: "127.0.0.1".into(),
                port: 0,
                secret: secret.clone(),
                allowed: vec![],
            },
            8,
        )
        .unwrap();
        let addr = server.local_addr().unwrap();
        let h = hello();
        let mut client = LinkClient::connect(addr, &secret, &h, Duration::from_secs(2)).unwrap();
        client.send(&[0xfe, 0xff, 1, 2]);
        let mut events = Vec::new();
        pump(&mut server, &mut client, &mut events);
        let key = match events.first() {
            Some(NetEvent::Connected(a)) => *a,
            _ => panic!("pas de connexion"),
        };
        assert_eq!(key, h.address);
        assert_eq!(server.hello(&key), Some(&h));
        // Le lot envoyé avant le défi arrive
        if events.len() < 2 {
            pump(&mut server, &mut client, &mut events);
        }
        let events: Vec<NetEvent> = events.into_iter().skip(1).collect();
        assert!(
            matches!(events.first(), Some(NetEvent::Packet(_, m)) if m == &vec![0xfe, 0xff, 1, 2])
        );
        // Et l'ordre de transfert revient au proxy
        server.control(
            &key,
            &Control::Transfer {
                target: "lobby".into(),
                dimension: 0,
            },
        );
        server.flush();
        let mut got = None;
        for _ in 0..200 {
            let mut ev = Vec::new();
            client.poll(&mut ev);
            if let Some(LinkEvent::Control(c)) = ev.into_iter().next() {
                got = Some(c);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            got,
            Some(Control::Transfer {
                target: "lobby".into(),
                dimension: 0
            })
        );
    }

    #[test]
    fn a_wrong_secret_is_refused() {
        let mut server = LinkServer::bind(
            LinkSettings {
                bind: "127.0.0.1".into(),
                port: 0,
                secret: vec![7u8; 32],
                allowed: vec![],
            },
            8,
        )
        .unwrap();
        let addr = server.local_addr().unwrap();
        let mut client =
            LinkClient::connect(addr, &[8u8; 32], &hello(), Duration::from_secs(2)).unwrap();
        let mut events = Vec::new();
        let mut closed = false;
        for _ in 0..200 {
            server.poll(&mut events, &|_| false);
            server.flush();
            let mut ev = Vec::new();
            client.poll(&mut ev);
            client.flush();
            if ev.iter().any(|e| matches!(e, LinkEvent::Closed(_))) {
                closed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(closed);
        assert!(events.is_empty());
        assert!(server.is_empty());
    }

    /// Chaque message porte une signature liée à son sens et à son rang : un message modifié,
    /// rejoué, sauté ou renvoyé dans l'autre sens est refusé.
    #[test]
    fn sealed_messages_refuse_tampering_replay_and_reordering() {
        let (secret, nonce) = ([7u8; 32], [3u8; 32]);
        let mut proxy = Seal::new(&secret, &nonce, true);
        let mut server = Seal::new(&secret, &nonce, false);
        let a = proxy.seal(&[0xfe, 1, 2, 3]);
        let b = proxy.seal(&[0xfe, 4, 5, 6]);
        let c = proxy.seal(&[0xfe, 7, 8, 9]);
        // Modifié
        let mut bad = a.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(server.open(&bad), None);
        assert_eq!(server.open(&a), Some(vec![0xfe, 1, 2, 3]));
        // Rejoué
        assert_eq!(server.open(&a), None);
        // Sauté (c avant b)
        assert_eq!(server.open(&c), None);
        assert_eq!(server.open(&b), Some(vec![0xfe, 4, 5, 6]));
        assert_eq!(server.open(&c), Some(vec![0xfe, 7, 8, 9]));
        // Un message du serveur ne passe pas pour un message du proxy (et inversement)
        let mut proxy2 = Seal::new(&secret, &nonce, true);
        let echo = Seal::new(&secret, &nonce, false).seal(&[0xfe, 1]);
        assert_eq!(Seal::new(&secret, &nonce, false).open(&echo), None);
        assert_eq!(proxy2.open(&echo), Some(vec![0xfe, 1]));
        // Une autre liaison (autre défi) ou un autre secret : refusé
        let other = Seal::new(&secret, &[4u8; 32], true).seal(&[0xfe, 1]);
        assert_eq!(Seal::new(&secret, &nonce, false).open(&other), None);
        let other = Seal::new(&[8u8; 32], &nonce, true).seal(&[0xfe, 1]);
        assert_eq!(Seal::new(&secret, &nonce, false).open(&other), None);
        // Trop court pour porter une signature
        assert_eq!(server.open(&[0xfe]), None);
    }

    /// Quelqu'un sur le chemin glisse un lot et un ordre « opérateur » non signés après une
    /// présentation valable : le serveur ne les lit pas et ferme la liaison.
    #[test]
    fn messages_slipped_into_the_link_are_refused() {
        use std::io::{Read, Write};
        let secret = vec![7u8; 32];
        let mut server = LinkServer::bind(
            LinkSettings {
                bind: "127.0.0.1".into(),
                port: 0,
                secret: secret.clone(),
                allowed: vec![],
            },
            8,
        )
        .unwrap();
        let addr = server.local_addr().unwrap();
        let mut raw = TcpStream::connect(addr).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut events = Vec::new();
        // Le défi
        let mut challenge = [0u8; 4 + 2 + 32];
        let mut got = 0;
        for _ in 0..200 {
            server.poll(&mut events, &|_| false);
            server.flush();
            raw.set_nonblocking(true).unwrap();
            if let Ok(n) = raw.read(&mut challenge[got..]) {
                got += n;
            }
            if got == challenge.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, challenge.len());
        assert_eq!(challenge[5], LINK_VERSION);
        // Présentation valable (un joueur ordinaire), puis un ordre « op » et un lot en clair
        let mut h = hello();
        h.op = false;
        let body = h.to_json().into_bytes();
        let mut msg = vec![MSG_HELLO];
        msg.extend_from_slice(&sign(&secret, &challenge[6..], &body));
        msg.extend_from_slice(&body);
        let mut out = Vec::new();
        push_message(&mut out, &msg);
        push_message(&mut out, &Control::Op(true).encode());
        push_message(&mut out, &[0xfe, 0xff, 1, 2]);
        raw.set_nonblocking(false).unwrap();
        raw.write_all(&out).unwrap();
        let mut gone = false;
        for _ in 0..200 {
            server.poll(&mut events, &|_| false);
            server.flush();
            if events
                .iter()
                .any(|e| matches!(e, NetEvent::Disconnected(_, Some(_))))
            {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(gone, "liaison non fermée : {:?}", events.len());
        assert!(!events.iter().any(|e| matches!(e, NetEvent::Packet(..))));
        assert!(server.take_op_changes().is_empty());
        assert!(!server.is_network_op(&h.name));
    }
}
