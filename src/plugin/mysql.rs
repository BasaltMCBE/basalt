//! Client MySQL et MariaDB des plugins (`server.database.mysql`), écrit pour Basalt : le
//! protocole du serveur de bases de données, sans bibliothèque à installer.
//!
//! Ce qu'il sait faire : se connecter en clair (réseau local ou même machine), s'identifier
//! avec `mysql_native_password` (MariaDB, MySQL 5.7) ou `caching_sha2_password` (MySQL 8 ; le
//! mot de passe part alors chiffré par la clé publique du serveur), envoyer une instruction
//! et lire sa réponse. Les valeurs des `?` sont mises dans le texte de l'instruction ici même,
//! échappées selon les règles du serveur.
//!
//! Ce qu'il ne fait pas : la connexion chiffrée (TLS), qu'exigent la plupart des bases
//! hébergées ailleurs.

use crate::crypto::{rsa_oaep_sha1, sha1, sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Où et comment se connecter.
#[derive(Clone, Default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub database: String,
}

pub struct Conn {
    stream: Option<TcpStream>,
    seq: u8,
    /// Le serveur lit « \ » comme un caractère ordinaire (mode NO_BACKSLASH_ESCAPES)
    no_backslash: bool,
    in_transaction: bool,
    cfg: Config,
}

/// Une valeur donnée pour un « ? ».
pub enum Val<'a> {
    Null,
    Int(i64),
    Num(f64),
    Text(&'a [u8]),
}

/// Déplie les valeurs écrites par le préambule Lua : `n`, `i` + i64, `d` + f64, `s` + u32 + octets.
pub fn values(params: &[u8]) -> Result<Vec<Val<'_>>, String> {
    let bad = || "valeurs mal formées".to_string();
    let (mut at, mut out) = (0usize, Vec::new());
    while at < params.len() {
        let kind = params[at];
        at += 1;
        match kind {
            b'n' => out.push(Val::Null),
            b'i' | b'd' => {
                let raw: [u8; 8] = params.get(at..at + 8).ok_or_else(bad)?.try_into().unwrap();
                at += 8;
                out.push(if kind == b'i' {
                    Val::Int(i64::from_le_bytes(raw))
                } else {
                    Val::Num(f64::from_le_bytes(raw))
                });
            }
            b's' => {
                let len =
                    u32::from_le_bytes(params.get(at..at + 4).ok_or_else(bad)?.try_into().unwrap())
                        as usize;
                at += 4;
                out.push(Val::Text(params.get(at..at + len).ok_or_else(bad)?));
                at += len;
            }
            _ => return Err(bad()),
        }
    }
    Ok(out)
}

/// Écrit une valeur telle que MySQL la lit dans une instruction.
fn literal(out: &mut Vec<u8>, v: &Val, no_backslash: bool) -> Result<(), String> {
    match v {
        Val::Null => out.extend_from_slice(b"NULL"),
        Val::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Val::Num(n) if n.is_finite() => out.extend_from_slice(format!("{n:e}").as_bytes()),
        Val::Num(_) => return Err("un nombre infini ou indéfini ne s'enregistre pas".into()),
        // (des octets qui ne sont pas du texte : écrits en hexadécimal, sans rien à échapper)
        Val::Text(t) if std::str::from_utf8(t).is_err() => {
            out.extend_from_slice(b"X'");
            for b in t.iter() {
                out.extend_from_slice(format!("{b:02x}").as_bytes());
            }
            out.push(b'\'');
        }
        Val::Text(t) => {
            out.push(b'\'');
            for b in t.iter() {
                match *b {
                    b'\'' => out.extend_from_slice(b"''"),
                    _ if no_backslash => out.push(*b),
                    0 => out.extend_from_slice(b"\\0"),
                    b'\n' => out.extend_from_slice(b"\\n"),
                    b'\r' => out.extend_from_slice(b"\\r"),
                    b'\\' => out.extend_from_slice(b"\\\\"),
                    b'"' => out.extend_from_slice(b"\\\""),
                    0x1a => out.extend_from_slice(b"\\Z"),
                    other => out.push(other),
                }
            }
            out.push(b'\'');
        }
    }
    Ok(())
}

/// Met les valeurs à la place des « ? » de l'instruction. Un « ? » dans un texte entre
/// guillemets, un nom entre accents graves ou un commentaire est laissé tel quel.
pub fn interpolate(sql: &[u8], vals: &[Val], no_backslash: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(sql.len() + 16 * vals.len());
    let (mut i, mut used) = (0usize, 0usize);
    while i < sql.len() {
        let b = sql[i];
        match b {
            b'\'' | b'"' | b'`' => {
                let start = i;
                i += 1;
                while i < sql.len() {
                    if sql[i] == b'\\' && b != b'`' && !no_backslash {
                        i += 2;
                    } else if sql[i] == b {
                        i += 1;
                        if sql.get(i) == Some(&b) {
                            i += 1; // guillemet doublé : il fait partie du texte
                        } else {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                out.extend_from_slice(&sql[start..i.min(sql.len())]);
            }
            b'#' => {
                let start = i;
                while i < sql.len() && sql[i] != b'\n' {
                    i += 1;
                }
                out.extend_from_slice(&sql[start..i]);
            }
            b'-' if sql[i..].starts_with(b"-- ")
                || sql[i..].starts_with(b"--\t")
                || sql[i..].starts_with(b"--\n") =>
            {
                let start = i;
                while i < sql.len() && sql[i] != b'\n' {
                    i += 1;
                }
                out.extend_from_slice(&sql[start..i]);
            }
            b'/' if sql[i..].starts_with(b"/*") => {
                let start = i;
                i += 2;
                while i < sql.len() && !sql[i..].starts_with(b"*/") {
                    i += 1;
                }
                i = (i + 2).min(sql.len());
                out.extend_from_slice(&sql[start..i]);
            }
            b'?' => {
                let v = vals.get(used).ok_or_else(|| {
                    format!(
                        "l'instruction attend plus de valeurs que les {} données",
                        vals.len()
                    )
                })?;
                literal(&mut out, v, no_backslash)?;
                used += 1;
                i += 1;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    if used != vals.len() {
        return Err(format!(
            "l'instruction attend {used} valeur(s), {} donnée(s)",
            vals.len()
        ));
    }
    Ok(out)
}

/// Lecteur d'un paquet reçu.
struct Reader<'a>(&'a [u8], usize);

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.0.get(self.1)?;
        self.1 += 1;
        Some(v)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let v = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// Entier de longueur variable du protocole.
    fn lenenc(&mut self) -> Option<u64> {
        Some(match self.u8()? {
            0xfc => self.u16()? as u64,
            0xfd => {
                let b = self.bytes(3)?;
                b[0] as u64 | (b[1] as u64) << 8 | (b[2] as u64) << 16
            }
            0xfe => u64::from_le_bytes(self.bytes(8)?.try_into().ok()?),
            small => small as u64,
        })
    }
    fn lenenc_bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.lenenc()? as usize;
        self.bytes(n)
    }
    /// Texte terminé par un octet nul.
    fn cstr(&mut self) -> Option<&'a [u8]> {
        let end = self.0[self.1..].iter().position(|b| *b == 0)?;
        let v = &self.0[self.1..self.1 + end];
        self.1 += end + 1;
        Some(v)
    }
    fn rest(&mut self) -> &'a [u8] {
        let v = &self.0[self.1.min(self.0.len())..];
        self.1 = self.0.len();
        v
    }
}

/// Message d'un paquet d'erreur du serveur : « (code) texte ».
fn server_error(packet: &[u8]) -> String {
    let mut r = Reader(packet, 1);
    let code = r.u16().unwrap_or(0);
    let mut text = r.rest();
    if text.first() == Some(&b'#') && text.len() >= 6 {
        text = &text[6..];
    }
    format!("({code}) {}", String::from_utf8_lossy(text))
}

const MALFORMED: &str = "réponse du serveur illisible";

/// Réponse au défi du serveur, selon sa méthode d'identification.
fn scramble(plugin: &[u8], password: &str, nonce: &[u8]) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Ok(Vec::new());
    }
    let nonce = &nonce[..nonce.len().min(20)];
    match plugin {
        // SHA1(mot de passe) XOR SHA1(défi + SHA1(SHA1(mot de passe)))
        b"mysql_native_password" => {
            let first = sha1(password.as_bytes());
            let mut second = nonce.to_vec();
            second.extend_from_slice(&sha1(&first));
            Ok(first.iter().zip(sha1(&second)).map(|(a, b)| a ^ b).collect())
        }
        // SHA256(mot de passe) XOR SHA256(SHA256(SHA256(mot de passe)) + défi)
        b"caching_sha2_password" => {
            let first = sha256(password.as_bytes());
            let mut second = sha256(&first).to_vec();
            second.extend_from_slice(nonce);
            Ok(first.iter().zip(sha256(&second)).map(|(a, b)| a ^ b).collect())
        }
        other => Err(format!(
            "méthode d'identification « {} » non prise en charge (créez l'utilisateur avec mysql_native_password ou caching_sha2_password)",
            String::from_utf8_lossy(other)
        )),
    }
}

impl Conn {
    pub fn connect(cfg: Config) -> Result<Conn, String> {
        let mut conn = Conn {
            stream: None,
            seq: 0,
            no_backslash: false,
            in_transaction: false,
            cfg,
        };
        conn.open()?;
        Ok(conn)
    }

    fn open(&mut self) -> Result<(), String> {
        let target = format!("{}:{}", self.cfg.host, self.cfg.port);
        let addr = (self.cfg.host.as_str(), self.cfg.port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
            .ok_or_else(|| format!("adresse introuvable : {target}"))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
            .map_err(|e| format!("connexion à {target} impossible : {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_nodelay(true);
        self.stream = Some(stream);
        self.seq = 0;
        self.in_transaction = false;
        let done = self.handshake();
        if done.is_err() {
            self.stream = None;
        }
        done
    }

    /// Lit un paquet : longueur sur trois octets, numéro d'ordre, contenu.
    fn read(&mut self) -> Result<Vec<u8>, String> {
        let stream = self.stream.as_mut().ok_or("connexion fermée")?;
        let mut head = [0u8; 4];
        stream
            .read_exact(&mut head)
            .map_err(|e| format!("connexion perdue : {e}"))?;
        let len = head[0] as usize | (head[1] as usize) << 8 | (head[2] as usize) << 16;
        if len == 0xff_ffff {
            return Err("réponse de plus de 16 Mo : ajoutez LIMIT à la requête".into());
        }
        self.seq = head[3].wrapping_add(1);
        let mut body = vec![0u8; len];
        stream
            .read_exact(&mut body)
            .map_err(|e| format!("connexion perdue : {e}"))?;
        Ok(body)
    }

    fn write(&mut self, body: &[u8]) -> Result<(), String> {
        if body.len() >= 0xff_ffff {
            return Err("instruction de plus de 16 Mo".into());
        }
        let stream = self.stream.as_mut().ok_or("connexion fermée")?;
        let mut packet = Vec::with_capacity(body.len() + 4);
        packet.extend_from_slice(&(body.len() as u32).to_le_bytes()[..3]);
        packet.push(self.seq);
        packet.extend_from_slice(body);
        self.seq = self.seq.wrapping_add(1);
        stream
            .write_all(&packet)
            .map_err(|e| format!("connexion perdue : {e}"))
    }

    fn handshake(&mut self) -> Result<(), String> {
        let hello = self.read()?;
        if hello.first() == Some(&0xff) {
            return Err(format!(
                "le serveur refuse la connexion : {}",
                server_error(&hello)
            ));
        }
        let mut r = Reader(&hello, 0);
        if r.u8() != Some(10) {
            return Err("ce serveur ne parle pas le protocole MySQL attendu (version 10)".into());
        }
        r.cstr().ok_or(MALFORMED)?; // version du serveur
        r.u32().ok_or(MALFORMED)?; // numéro de connexion
        let mut nonce = r.bytes(8).ok_or(MALFORMED)?.to_vec();
        r.u8();
        let low = r.u16().ok_or(MALFORMED)? as u32;
        r.u8(); // jeu de caractères du serveur
        let status = r.u16().unwrap_or(0);
        let caps = low | (r.u16().unwrap_or(0) as u32) << 16;
        let nonce_len = r.u8().unwrap_or(0) as usize;
        r.bytes(10);
        if caps & 0x8000 != 0 {
            let more = nonce_len.saturating_sub(8).max(13);
            let part = r.bytes(more).ok_or(MALFORMED)?;
            nonce.extend_from_slice(&part[..part.len() - 1]); // (terminé par un octet nul)
        }
        let mut plugin = if caps & 0x80000 != 0 {
            r.cstr().unwrap_or_else(|| r.rest()).to_vec()
        } else {
            b"mysql_native_password".to_vec()
        };
        if caps & 0x200 == 0 {
            return Err("serveur MySQL trop ancien (protocole 4.1 exigé)".into());
        }
        self.no_backslash = status & 0x200 != 0;
        // Réponse : ce que ce client sait faire, l'utilisateur, la preuve du mot de passe, la base
        let mut flags: u32 = 0x1 | 0x4 | 0x200 | 0x2000 | 0x8000 | 0x20000 | 0x80000;
        if !self.cfg.database.is_empty() {
            flags |= 0x8;
        }
        let proof = scramble(&plugin, &self.cfg.password, &nonce)?;
        let mut out = Vec::new();
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0x0100_0000u32.to_le_bytes()); // paquets de 16 Mo au plus
        out.push(45); // utf8mb4
        out.extend_from_slice(&[0u8; 23]);
        out.extend_from_slice(self.cfg.user.as_bytes());
        out.push(0);
        out.push(proof.len() as u8);
        out.extend_from_slice(&proof);
        if !self.cfg.database.is_empty() {
            out.extend_from_slice(self.cfg.database.as_bytes());
            out.push(0);
        }
        out.extend_from_slice(&plugin);
        out.push(0);
        self.write(&out)?;
        // La suite dépend de la méthode : accepté, refusé, autre méthode demandée, ou étape de plus
        let mut key_asked = false;
        for _ in 0..8 {
            let reply = self.read()?;
            match reply.first() {
                Some(0x00) => {
                    let mut r = Reader(&reply, 1);
                    r.lenenc();
                    r.lenenc();
                    self.no_backslash = r.u16().unwrap_or(status) & 0x200 != 0;
                    return Ok(());
                }
                Some(0xff) => {
                    return Err(format!("identification refusée : {}", server_error(&reply)))
                }
                Some(0xfe) => {
                    let mut r = Reader(&reply, 1);
                    plugin = r.cstr().ok_or(MALFORMED)?.to_vec();
                    nonce = r.rest().to_vec();
                    if nonce.last() == Some(&0) {
                        nonce.pop();
                    }
                    let proof = scramble(&plugin, &self.cfg.password, &nonce)?;
                    self.write(&proof)?;
                }
                // caching_sha2_password : 3, le serveur connaît déjà ce mot de passe ; 4, il le
                // veut entier — chiffré par sa clé publique, qu'on lui demande
                Some(0x01) if plugin == b"caching_sha2_password" => match (reply.get(1), key_asked)
                {
                    (Some(3), false) if reply.len() == 2 => {}
                    (Some(4), false) if reply.len() == 2 => {
                        key_asked = true;
                        self.write(&[2])?;
                    }
                    (_, true) => {
                        let pem = String::from_utf8_lossy(&reply[1..]).into_owned();
                        let mut plain = self.cfg.password.as_bytes().to_vec();
                        plain.push(0);
                        for (i, b) in plain.iter_mut().enumerate() {
                            *b ^= nonce[i % nonce.len().clamp(1, 20)];
                        }
                        let sealed = rsa_oaep_sha1(&pem, &plain)
                            .ok_or("clé publique du serveur illisible")?;
                        key_asked = false;
                        self.write(&sealed)?;
                    }
                    _ => return Err(MALFORMED.into()),
                },
                _ => return Err(MALFORMED.into()),
            }
        }
        Err("identification interminable".into())
    }

    /// Exécute une instruction ; même réponse que `sqlite::run`.
    pub fn run(&mut self, sql: &[u8], params: &[u8]) -> Result<Vec<u8>, String> {
        if sql.len() > 1024 * 1024 {
            return Err("instruction trop longue".into());
        }
        let vals = values(params)?;
        // Connexion tombée (serveur redémarré, trop longue inactivité) : une nouvelle, sauf au
        // milieu d'une transaction, dont le début serait perdu sans qu'on le sache
        if self.stream.is_none() {
            self.open()?;
        }
        let was_in_transaction = self.in_transaction;
        match self.query(sql, &vals) {
            Err((why, true)) if !was_in_transaction => {
                self.stream = None;
                self.open().map_err(|_| why)?;
                self.query(sql, &vals).map_err(|(why, _)| why)
            }
            Err((why, lost)) => {
                if lost {
                    self.stream = None;
                    self.in_transaction = false;
                }
                Err(why)
            }
            Ok(reply) => Ok(reply),
        }
    }

    /// (l'erreur dit aussi si la connexion est tombée avant toute réponse : on peut alors
    /// renvoyer l'instruction sans risque qu'elle ait été exécutée deux fois… sauf si elle
    /// l'a été juste avant la coupure, ce que rien ne permet de savoir)
    fn query(&mut self, sql: &[u8], vals: &[Val]) -> Result<Vec<u8>, (String, bool)> {
        let text = interpolate(sql, vals, self.no_backslash).map_err(|e| (e, false))?;
        self.seq = 0;
        let mut command = vec![0x03];
        command.extend_from_slice(&text);
        self.write(&command).map_err(|e| (e, true))?;
        let mut first = self.read().map_err(|e| (e, true))?;
        let (mut changes, mut insert_id) = (0i64, 0i64);
        let mut table: Option<Vec<u8>> = None;
        loop {
            let more;
            match first.first() {
                Some(0xff) => return Err((server_error(&first), false)),
                Some(0x00) => {
                    let mut r = Reader(&first, 1);
                    changes = r.lenenc().unwrap_or(0) as i64;
                    insert_id = r.lenenc().unwrap_or(0) as i64;
                    let status = r.u16().unwrap_or(0);
                    self.note(status);
                    more = status & 0x8 != 0;
                }
                Some(0xfb) => {
                    // (le serveur demande un fichier de cette machine : jamais)
                    self.stream = None;
                    return Err(("LOAD DATA LOCAL n'est pas permis".into(), false));
                }
                Some(_) => {
                    let (rows, status) = self.result_set(&first).map_err(|e| (e, false))?;
                    self.note(status);
                    more = status & 0x8 != 0;
                    table.get_or_insert(rows);
                }
                None => return Err((MALFORMED.into(), false)),
            }
            if !more {
                break;
            }
            first = self.read().map_err(|e| (e, false))?;
        }
        let mut out = vec![b'R'];
        out.extend_from_slice(&changes.to_le_bytes());
        out.extend_from_slice(&insert_id.to_le_bytes());
        match table {
            Some(t) => out.extend_from_slice(&t),
            None => out.extend_from_slice(&[0u8; 8]), // ni colonnes ni lignes
        }
        Ok(out)
    }

    fn note(&mut self, status: u16) {
        self.in_transaction = status & 0x1 != 0;
        self.no_backslash = status & 0x200 != 0;
    }

    /// Lit un tableau de résultats : les colonnes, puis les lignes. Rend sa partie de la
    /// réponse (colonnes, lignes) et l'état du serveur.
    fn result_set(&mut self, first: &[u8]) -> Result<(Vec<u8>, u16), String> {
        let columns = Reader(first, 0).lenenc().ok_or(MALFORMED)? as usize;
        if columns == 0 || columns > 4096 {
            return Err(MALFORMED.into());
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(columns as u32).to_le_bytes());
        let mut kinds = Vec::with_capacity(columns);
        for _ in 0..columns {
            let def = self.read()?;
            let mut r = Reader(&def, 0);
            for _ in 0..4 {
                r.lenenc_bytes().ok_or(MALFORMED)?; // catalogue, base, table, table d'origine
            }
            let name = r.lenenc_bytes().ok_or(MALFORMED)?;
            r.lenenc_bytes().ok_or(MALFORMED)?; // nom d'origine
            r.lenenc();
            r.u16();
            r.u32();
            kinds.push(r.u8().ok_or(MALFORMED)?);
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name);
        }
        let end = self.read()?;
        if end.first() != Some(&0xfe) {
            return Err(MALFORMED.into());
        }
        let count_at = out.len();
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut rows = 0u32;
        let mut too_big = false;
        loop {
            let row = self.read()?;
            match row.first() {
                Some(0xfe) if row.len() < 9 => {
                    if too_big {
                        return Err("réponse trop grosse (plus de 10 000 lignes ou de 16 Mo) : ajoutez LIMIT à la requête".into());
                    }
                    out[count_at..count_at + 4].copy_from_slice(&rows.to_le_bytes());
                    return Ok((out, Reader(&row, 3).u16().unwrap_or(0)));
                }
                Some(0xff) => return Err(server_error(&row)),
                _ => {}
            }
            // (trop de lignes : le reste est lu quand même, pour laisser la connexion utilisable)
            too_big |= rows >= 10_000 || out.len() > 16 * 1024 * 1024;
            if too_big {
                continue;
            }
            rows += 1;
            let mut r = Reader(&row, 0);
            for kind in &kinds {
                if row.get(r.1) == Some(&0xfb) {
                    r.1 += 1;
                    out.push(b'n');
                    continue;
                }
                let cell = r.lenenc_bytes().ok_or(MALFORMED)?;
                let text = std::str::from_utf8(cell).unwrap_or("");
                // Entiers (TINY, SHORT, LONG, LONGLONG, INT24, YEAR) et nombres à virgule
                // (FLOAT, DOUBLE, DECIMAL) ; tout le reste est rendu en texte
                let whole = matches!(kind, 1 | 2 | 3 | 8 | 9 | 13)
                    .then(|| text.parse::<i64>().ok())
                    .flatten();
                let real = matches!(kind, 0 | 1 | 2 | 3 | 4 | 5 | 8 | 9 | 13 | 246)
                    .then(|| text.parse::<f64>().ok())
                    .flatten();
                match (whole, real) {
                    (Some(i), _) => {
                        out.push(b'i');
                        out.extend_from_slice(&i.to_le_bytes());
                    }
                    (None, Some(d)) => {
                        out.push(b'd');
                        out.extend_from_slice(&d.to_le_bytes());
                    }
                    _ => {
                        out.push(b's');
                        out.extend_from_slice(&(cell.len() as u32).to_le_bytes());
                        out.extend_from_slice(cell);
                    }
                }
            }
        }
    }

    pub fn close(&mut self) {
        if self.stream.is_some() {
            self.seq = 0;
            let _ = self.write(&[0x01]); // « au revoir »
        }
        self.stream = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_take_the_place_of_question_marks_safely() {
        let vals = [
            Val::Text(b"O'Brien \\ \"x\"\n"),
            Val::Int(-7),
            Val::Null,
            Val::Num(1.5),
            Val::Text(&[0xff, 0x00]),
        ];
        let sql = b"SELECT '?' AS a, `b?` FROM t WHERE n = ? AND i = ? /* ? */ AND z <=> ? AND f = ? AND x = ? -- ?";
        let out = String::from_utf8(interpolate(sql, &vals, false).unwrap()).unwrap();
        assert_eq!(out, "SELECT '?' AS a, `b?` FROM t WHERE n = 'O''Brien \\\\ \\\"x\\\"\\n' AND i = -7 /* ? */ AND z <=> NULL AND f = 1.5e0 AND x = X'ff00' -- ?");
        // Serveur réglé pour lire « \ » tel quel : seul le guillemet est doublé
        assert_eq!(
            interpolate(b"?", &[Val::Text(b"a\\'b")], true).unwrap(),
            b"'a\\''b'"
        );
        assert_eq!(
            interpolate(b"'it\\'s ?' ?", &[Val::Int(1)], false).unwrap(),
            b"'it\\'s ?' 1"
        );
        assert!(interpolate(b"? ?", &[Val::Int(1)], false).is_err());
        assert!(interpolate(b"SELECT 1", &[Val::Int(1)], false).is_err());
        assert!(interpolate(b"?", &[Val::Num(f64::NAN)], false).is_err());
    }

    #[test]
    fn the_password_proofs_match_the_reference_values() {
        let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let nonce: Vec<u8> = (1..=20).collect();
        // (valeurs calculées à part, avec les formules de la documentation de MySQL)
        assert_eq!(
            hex(&scramble(b"mysql_native_password", "secret", &nonce).unwrap()),
            "b32bb3a583e1340c0a1108d58b1be49781ad8c2f"
        );
        assert_eq!(
            hex(&scramble(b"caching_sha2_password", "secret", &nonce).unwrap()),
            "746ebe205d56a0707acb3e796e834e0dd7b1d61743b26bd5202c7a623230c7c9"
        );
        assert!(scramble(b"mysql_native_password", "", &nonce)
            .unwrap()
            .is_empty());
        assert!(scramble(b"sha256_password", "secret", &nonce).is_err());
    }

    /// Un faux serveur, écrit d'après la documentation du protocole : il vérifie la preuve du
    /// mot de passe, puis répond à trois instructions.
    #[test]
    fn a_conversation_with_a_server_goes_through() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let nonce: Vec<u8> = (30..50).collect();
        let expected = scramble(b"mysql_native_password", "secret", &nonce).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let send = |s: &mut TcpStream, seq: u8, body: &[u8]| {
                let mut p = (body.len() as u32).to_le_bytes()[..3].to_vec();
                p.push(seq);
                p.extend_from_slice(body);
                s.write_all(&p).unwrap();
            };
            let recv = |s: &mut TcpStream| {
                let mut head = [0u8; 4];
                s.read_exact(&mut head).unwrap();
                let mut body =
                    vec![
                        0u8;
                        head[0] as usize | (head[1] as usize) << 8 | (head[2] as usize) << 16
                    ];
                s.read_exact(&mut body).unwrap();
                (head[3], body)
            };
            let mut hello = vec![10];
            hello.extend_from_slice(b"8.0.0-faux\0");
            hello.extend_from_slice(&7u32.to_le_bytes());
            hello.extend_from_slice(&nonce[..8]);
            hello.push(0);
            hello.extend_from_slice(&0xf7ffu16.to_le_bytes());
            hello.push(45);
            hello.extend_from_slice(&2u16.to_le_bytes());
            hello.extend_from_slice(&0x000fu16.to_le_bytes());
            hello.push(21);
            hello.extend_from_slice(&[0u8; 10]);
            hello.extend_from_slice(&nonce[8..]);
            hello.push(0);
            hello.extend_from_slice(b"mysql_native_password\0");
            send(&mut s, 0, &hello);
            let (seq, login) = recv(&mut s);
            assert_eq!(seq, 1);
            let user_at = 32;
            assert_eq!(&login[user_at..user_at + 6], b"basalt");
            assert_eq!(login[user_at + 7] as usize, expected.len());
            assert_eq!(&login[user_at + 8..user_at + 8 + 20], &expected[..]);
            assert!(login[user_at + 28..].starts_with(b"jeu\0mysql_native_password\0"));
            send(&mut s, 2, &[0, 0, 0, 2, 0, 0, 0]);
            // 1. une écriture : 3 lignes changées, identifiant 9
            let (seq, q) = recv(&mut s);
            assert_eq!(
                (seq, q[0], &q[1..]),
                (0, 3, &b"UPDATE t SET a = 'x''y'"[..])
            );
            send(&mut s, 1, &[0, 3, 9, 2, 0, 0, 0]);
            // 2. une lecture : deux colonnes (texte, entier), deux lignes dont une valeur absente
            let (_, q) = recv(&mut s);
            assert_eq!(&q[1..], b"SELECT nom, points FROM t");
            send(&mut s, 1, &[2]);
            let column = |name: &[u8], kind: u8| {
                let mut c = b"\x03def\x00\x01t\x01t".to_vec();
                c.push(name.len() as u8);
                c.extend_from_slice(name);
                c.push(name.len() as u8);
                c.extend_from_slice(name);
                c.extend_from_slice(&[0x0c, 45, 0, 255, 0, 0, 0, kind, 0, 0, 0, 0, 0]);
                c
            };
            send(&mut s, 2, &column(b"nom", 253));
            send(&mut s, 3, &column(b"points", 3));
            send(&mut s, 4, &[0xfe, 0, 0, 2, 0]);
            send(&mut s, 5, b"\x05Steve\x0242");
            send(&mut s, 6, b"\x04Alex\xfb");
            send(&mut s, 7, &[0xfe, 0, 0, 2, 0]);
            // 3. une erreur
            recv(&mut s);
            let mut err = vec![0xff];
            err.extend_from_slice(&1146u16.to_le_bytes());
            err.extend_from_slice(b"#42S02Table 'jeu.absente' doesn't exist");
            send(&mut s, 1, &err);
            recv(&mut s); // « au revoir »
        });
        let mut conn = Conn::connect(Config {
            host: "127.0.0.1".into(),
            port,
            user: "basalt".into(),
            password: "secret".into(),
            database: "jeu".into(),
        })
        .unwrap();
        let mut params = vec![b's'];
        params.extend_from_slice(&3u32.to_le_bytes());
        params.extend_from_slice(b"x'y");
        let reply = conn.run(b"UPDATE t SET a = ?", &params).unwrap();
        assert_eq!(
            (
                i64::from_le_bytes(reply[1..9].try_into().unwrap()),
                i64::from_le_bytes(reply[9..17].try_into().unwrap())
            ),
            (3, 9)
        );
        let reply = conn.run(b"SELECT nom, points FROM t", &[]).unwrap();
        let mut expected = vec![b'R'];
        expected.extend_from_slice(&[0u8; 16]);
        expected.extend_from_slice(
            b"\x02\0\0\0\x03\0\0\0nom\x06\0\0\0points\x02\0\0\0s\x05\0\0\0Stevei",
        );
        expected.extend_from_slice(&42i64.to_le_bytes());
        expected.extend_from_slice(b"s\x04\0\0\0Alexn");
        assert_eq!(reply, expected);
        let err = conn.run(b"SELECT * FROM absente", &[]).unwrap_err();
        assert!(err.contains("1146") && err.contains("absente"), "{err}");
        conn.close();
        server.join().unwrap();
    }
}
