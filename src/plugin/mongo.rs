//! Client MongoDB des plugins (`server.database.mongodb`), écrit pour Basalt.
//!
//! Il se connecte en clair (même machine ou réseau local), s'identifie par SCRAM-SHA-256
//! (ou SCRAM-SHA-1 pour un vieux serveur) et envoie des commandes : un document BSON dans un
//! message OP_MSG, auquel le serveur répond par un autre document. Le préambule Lua écrit et
//! lit ces documents ; ici, seuls ceux de l'identification sont fabriqués.
//!
//! Pas de connexion chiffrée (TLS) ni d'adresse « mongodb+srv » : MongoDB Atlas, qui exige
//! les deux, n'est pas joignable.

use crate::crypto::{hmac, md5, os_random, pbkdf2, sha1, sha256};
use crate::json::{base64_decode, base64_encode};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// Base où l'utilisateur est défini (« admin » le plus souvent)
    pub auth_source: String,
}

pub struct Conn {
    stream: Option<TcpStream>,
    request: i32,
    cfg: Config,
}

/// Document BSON en cours d'écriture.
struct Doc(Vec<u8>);

impl Doc {
    fn new() -> Doc {
        Doc(vec![0, 0, 0, 0])
    }
    fn key(&mut self, kind: u8, key: &str) {
        self.0.push(kind);
        self.0.extend_from_slice(key.as_bytes());
        self.0.push(0);
    }
    fn int(mut self, key: &str, v: i32) -> Doc {
        self.key(0x10, key);
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn text(mut self, key: &str, v: &str) -> Doc {
        self.key(0x02, key);
        self.0
            .extend_from_slice(&(v.len() as i32 + 1).to_le_bytes());
        self.0.extend_from_slice(v.as_bytes());
        self.0.push(0);
        self
    }
    fn binary(mut self, key: &str, v: &[u8]) -> Doc {
        self.key(0x05, key);
        self.0.extend_from_slice(&(v.len() as i32).to_le_bytes());
        self.0.push(0);
        self.0.extend_from_slice(v);
        self
    }
    fn truth(mut self, key: &str, v: bool) -> Doc {
        self.key(0x08, key);
        self.0.push(v as u8);
        self
    }
    fn doc(mut self, key: &str, v: Doc) -> Doc {
        self.key(0x03, key);
        self.0.extend_from_slice(&v.done());
        self
    }
    fn done(mut self) -> Vec<u8> {
        self.0.push(0);
        let len = (self.0.len() as i32).to_le_bytes();
        self.0[..4].copy_from_slice(&len);
        self.0
    }
}

/// Valeur d'un champ du premier niveau d'un document reçu : (type, octets de la valeur).
pub fn field<'a>(doc: &'a [u8], wanted: &str) -> Option<(u8, &'a [u8])> {
    let mut at = 4;
    while at < doc.len() {
        let kind = doc[at];
        if kind == 0 {
            return None;
        }
        at += 1;
        let end = at + doc[at..].iter().position(|b| *b == 0)?;
        let key = &doc[at..end];
        at = end + 1;
        let int = |at: usize| {
            doc.get(at..at + 4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()) as usize)
        };
        let size = match kind {
            0x01 | 0x09 | 0x11 | 0x12 => 8,
            0x02 | 0x0d | 0x0e => 4 + int(at)?,
            0x03 | 0x04 => int(at)?,
            0x05 => 5 + int(at)?,
            0x07 => 12,
            0x08 => 1,
            0x0a | 0x06 | 0xff | 0x7f => 0,
            0x10 => 4,
            0x13 => 16,
            _ => return None,
        };
        let value = doc.get(at..at.checked_add(size)?)?;
        if key == wanted.as_bytes() {
            return Some((kind, value));
        }
        at += size;
    }
    None
}

fn text_field(doc: &[u8], key: &str) -> Option<String> {
    match field(doc, key)? {
        (0x02, v) if v.len() >= 5 => Some(String::from_utf8_lossy(&v[4..v.len() - 1]).into_owned()),
        _ => None,
    }
}

fn number_field(doc: &[u8], key: &str) -> Option<f64> {
    match field(doc, key)? {
        (0x01, v) => Some(f64::from_le_bytes(v.try_into().ok()?)),
        (0x10, v) => Some(i32::from_le_bytes(v.try_into().ok()?) as f64),
        (0x12, v) => Some(i64::from_le_bytes(v.try_into().ok()?) as f64),
        (0x08, v) => Some(v[0] as f64),
        _ => None,
    }
}

/// Erreur d'une réponse dont « ok » n'est pas 1.
fn refusal(reply: &[u8]) -> Option<String> {
    (number_field(reply, "ok") != Some(1.0))
        .then(|| text_field(reply, "errmsg").unwrap_or_else(|| "commande refusée".into()))
}

/// Les trois messages d'une identification SCRAM, côté client.
pub struct Scram {
    sha256: bool,
    first_bare: String,
    nonce: String,
    password: String,
    server_signature: Vec<u8>,
}

impl Scram {
    pub fn new(sha256: bool, user: &str, password: &str, nonce: &str) -> (Scram, String) {
        let name = user.replace('=', "=3D").replace(',', "=2C");
        let first_bare = format!("n={name},r={nonce}");
        // (SCRAM-SHA-1 de MongoDB : le mot de passe est d'abord mêlé au nom, à l'ancienne)
        let password = if sha256 {
            password.to_string()
        } else {
            md5(format!("{user}:mongo:{password}").as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        };
        let first = format!("n,,{first_bare}");
        (
            Scram {
                sha256,
                first_bare,
                nonce: nonce.to_string(),
                password,
                server_signature: Vec::new(),
            },
            first,
        )
    }

    /// Réponse au premier message du serveur (« r=…,s=…,i=… ») : la preuve du mot de passe.
    pub fn answer(&mut self, server_first: &str) -> Result<String, String> {
        let part = |key: &str| server_first.split(',').find_map(|p| p.strip_prefix(key));
        let (Some(nonce), Some(salt), Some(rounds)) = (
            part("r="),
            part("s=").and_then(base64_decode),
            part("i=").and_then(|i| i.parse::<u32>().ok()),
        ) else {
            return Err("réponse d'identification illisible".into());
        };
        if !nonce.starts_with(&self.nonce)
            || nonce.len() <= self.nonce.len()
            || !(1..=1_000_000).contains(&rounds)
        {
            return Err("réponse d'identification incohérente".into());
        }
        let hash: Box<dyn Fn(&[u8]) -> Vec<u8>> = if self.sha256 {
            Box::new(|d| sha256(d).to_vec())
        } else {
            Box::new(|d| sha1(d).to_vec())
        };
        let salted = pbkdf2(&*hash, self.password.as_bytes(), &salt, rounds);
        let client_key = hmac(&*hash, &salted, b"Client Key");
        let without_proof = format!("c=biws,r={nonce}");
        let message = format!("{},{server_first},{without_proof}", self.first_bare);
        let signature = hmac(&*hash, &hash(&client_key), message.as_bytes());
        let proof: Vec<u8> = client_key
            .iter()
            .zip(&signature)
            .map(|(a, b)| a ^ b)
            .collect();
        self.server_signature = hmac(
            &*hash,
            &hmac(&*hash, &salted, b"Server Key"),
            message.as_bytes(),
        );
        Ok(format!(
            "{without_proof},p={}",
            base64_encode(&proof, false, true)
        ))
    }

    /// Le dernier message du serveur (« v=… ») prouve qu'il connaît lui aussi le mot de passe.
    pub fn check(&self, server_final: &str) -> bool {
        server_final
            .split(',')
            .find_map(|p| p.strip_prefix("v="))
            .and_then(base64_decode)
            .map(|v| v == self.server_signature)
            .unwrap_or(false)
    }
}

impl Conn {
    pub fn connect(cfg: Config) -> Result<Conn, String> {
        let mut conn = Conn {
            stream: None,
            request: 0,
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
        let done = self.login();
        if done.is_err() {
            self.stream = None;
        }
        done
    }

    /// Envoie un document de commande et rend le document de réponse. L'erreur dit aussi si
    /// la connexion est tombée avant toute réponse.
    fn exchange(&mut self, command: &[u8]) -> Result<Vec<u8>, (String, bool)> {
        let lost = |e: std::io::Error| (format!("connexion perdue : {e}"), true);
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| ("connexion fermée".to_string(), true))?;
        self.request = self.request.wrapping_add(1);
        let mut out = Vec::with_capacity(command.len() + 21);
        out.extend_from_slice(&(command.len() as i32 + 21).to_le_bytes());
        out.extend_from_slice(&self.request.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&2013i32.to_le_bytes()); // OP_MSG
        out.extend_from_slice(&0u32.to_le_bytes());
        out.push(0); // une section : le document
        out.extend_from_slice(command);
        stream.write_all(&out).map_err(lost)?;
        let mut head = [0u8; 16];
        stream.read_exact(&mut head).map_err(lost)?;
        let len = i32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
        if !(21 + 5..=48 * 1024 * 1024).contains(&len)
            || i32::from_le_bytes(head[12..16].try_into().unwrap()) != 2013
        {
            self.stream = None;
            return Err(("réponse du serveur illisible".into(), false));
        }
        let mut body = vec![0u8; len - 16];
        if let Err(e) = self.stream.as_mut().unwrap().read_exact(&mut body) {
            self.stream = None;
            return Err((format!("connexion perdue : {e}"), false));
        }
        // (drapeaux, puis la section 0 : le document de réponse)
        if body[4] != 0 {
            self.stream = None;
            return Err(("réponse du serveur illisible".into(), false));
        }
        let doc_len = i32::from_le_bytes(body[5..9].try_into().unwrap()) as usize;
        match body.get(5..5 + doc_len) {
            Some(doc) => Ok(doc.to_vec()),
            None => {
                self.stream = None;
                Err(("réponse du serveur illisible".into(), false))
            }
        }
    }

    fn ask(&mut self, command: Vec<u8>) -> Result<Vec<u8>, String> {
        let reply = self.exchange(&command).map_err(|(e, _)| e)?;
        match refusal(&reply) {
            Some(why) => Err(why),
            None => Ok(reply),
        }
    }

    fn login(&mut self) -> Result<(), String> {
        let source = if self.cfg.auth_source.is_empty() {
            "admin".to_string()
        } else {
            self.cfg.auth_source.clone()
        };
        let mut hello = Doc::new().int("hello", 1);
        if !self.cfg.user.is_empty() {
            hello = hello.text("saslSupportedMechs", &format!("{source}.{}", self.cfg.user));
        }
        let reply = self.ask(hello.text("$db", "admin").done()).map_err(|e| {
            format!("ce serveur ne répond pas comme MongoDB (version 3.6 au moins) : {e}")
        })?;
        if self.cfg.user.is_empty() {
            return Ok(());
        }
        // SCRAM-SHA-256 si le serveur le propose pour cet utilisateur (MongoDB 4.0 et plus)
        let sha256 = match field(&reply, "saslSupportedMechs") {
            Some((0x04, list)) => list.windows(13).any(|w| w == b"SCRAM-SHA-256"),
            _ => true,
        };
        let mut raw = [0u8; 18];
        if !os_random(&mut raw) {
            return Err("pas d'aléa disponible pour l'identification".into());
        }
        let (mut scram, first) = Scram::new(
            sha256,
            &self.cfg.user,
            &self.cfg.password,
            &base64_encode(&raw, false, true),
        );
        let start = Doc::new()
            .int("saslStart", 1)
            .text(
                "mechanism",
                if sha256 {
                    "SCRAM-SHA-256"
                } else {
                    "SCRAM-SHA-1"
                },
            )
            .binary("payload", first.as_bytes())
            .doc("options", Doc::new().truth("skipEmptyExchange", true))
            .text("$db", &source);
        let refused = |e: String| format!("identification refusée : {e}");
        let reply = self.ask(start.done()).map_err(refused)?;
        let payload = |reply: &[u8]| match field(reply, "payload") {
            Some((0x05, v)) if v.len() >= 5 => Ok(String::from_utf8_lossy(&v[5..]).into_owned()),
            _ => Err("réponse d'identification illisible".to_string()),
        };
        let conversation = number_field(&reply, "conversationId").unwrap_or(1.0) as i32;
        let answer = scram.answer(&payload(&reply)?)?;
        let mut reply = self
            .ask(
                Doc::new()
                    .int("saslContinue", 1)
                    .int("conversationId", conversation)
                    .binary("payload", answer.as_bytes())
                    .text("$db", &source)
                    .done(),
            )
            .map_err(refused)?;
        if !scram.check(&payload(&reply)?) {
            return Err(
                "le serveur n'a pas prouvé qu'il connaît le mot de passe : connexion abandonnée"
                    .into(),
            );
        }
        // (un vieux serveur attend encore un message vide avant de conclure)
        for _ in 0..3 {
            if number_field(&reply, "done") == Some(1.0) {
                return Ok(());
            }
            reply = self
                .ask(
                    Doc::new()
                        .int("saslContinue", 1)
                        .int("conversationId", conversation)
                        .binary("payload", b"")
                        .text("$db", &source)
                        .done(),
                )
                .map_err(refused)?;
        }
        Err("identification interminable".into())
    }

    /// Envoie une commande (un document BSON complet, écrit par le préambule Lua) et rend le
    /// document de réponse. Connexion tombée : une nouvelle, et la commande repart une fois.
    pub fn command(&mut self, command: &[u8]) -> Result<Vec<u8>, String> {
        let declared = command
            .get(..4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()) as usize);
        if declared != Some(command.len()) || command.len() < 5 || command.len() > 16 * 1024 * 1024
        {
            return Err("commande mal formée ou trop grosse (16 Mo au plus)".into());
        }
        if self.stream.is_none() {
            self.open()?;
        }
        match self.exchange(command) {
            Err((why, true)) => {
                self.stream = None;
                self.open().map_err(|_| why)?;
                self.exchange(command).map_err(|(why, _)| why)
            }
            other => other.map_err(|(why, _)| why),
        }
    }

    pub fn close(&mut self) {
        self.stream = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'exemple de la spécification de MongoDB (utilisateur « user », mot de passe « pencil »).
    #[test]
    fn scram_sha_256_matches_the_specification() {
        let (mut scram, first) = Scram::new(true, "user", "pencil", "rOprNGfwEbeRWgbNEkqO");
        assert_eq!(first, "n,,n=user,r=rOprNGfwEbeRWgbNEkqO");
        let answer = scram.answer("r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096").unwrap();
        assert_eq!(answer, "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ=");
        assert!(scram.check("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4="));
        assert!(!scram.check("v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl85G4="));
        // Un serveur qui ne reprend pas notre aléa est refusé
        let (mut other, _) = Scram::new(true, "user", "pencil", "abc");
        assert!(other
            .answer("r=xyz123,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096")
            .is_err());
    }

    /// L'exemple SCRAM-SHA-1 de la même spécification.
    #[test]
    fn scram_sha_1_matches_the_specification() {
        let (mut scram, first) = Scram::new(false, "user", "pencil", "fyko+d2lbbFgONRv9qkxdawL");
        assert_eq!(first, "n,,n=user,r=fyko+d2lbbFgONRv9qkxdawL");
        let answer = scram.answer("r=fyko+d2lbbFgONRv9qkxdawLHo+Vgk7qvUOKUwuWLIWg4l/9SraGMHEE,s=rQ9ZY3MntBeuP3E1TDVC4w==,i=10000").unwrap();
        assert_eq!(answer, "c=biws,r=fyko+d2lbbFgONRv9qkxdawLHo+Vgk7qvUOKUwuWLIWg4l/9SraGMHEE,p=MC2T8BvbmWRckDw8oWl5IVghwCY=");
        assert!(scram.check("v=UMWeI25JD1yNYZRMpZ4VHvhZ9e0="));
    }

    #[test]
    fn documents_are_written_and_read_back() {
        let doc = Doc::new()
            .int("saslStart", 1)
            .text("mechanism", "SCRAM-SHA-256")
            .binary("payload", b"abc")
            .doc("options", Doc::new().truth("skip", true))
            .done();
        assert_eq!(
            i32::from_le_bytes(doc[..4].try_into().unwrap()) as usize,
            doc.len()
        );
        assert_eq!(
            text_field(&doc, "mechanism").as_deref(),
            Some("SCRAM-SHA-256")
        );
        assert_eq!(number_field(&doc, "saslStart"), Some(1.0));
        assert_eq!(
            field(&doc, "payload").map(|(k, v)| (k, v[5..].to_vec())),
            Some((0x05, b"abc".to_vec()))
        );
        assert!(field(&doc, "absent").is_none() && refusal(&doc).is_some());
        assert!(refusal(&Doc::new().int("ok", 1).done()).is_none());
    }
}
