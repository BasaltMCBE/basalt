//! Requêtes HTTP des plugins (`server.http`) : boutique livrée en jeu, webhooks Discord,
//! classements… Chaque requête part sur un fil à part, par curl (comme la vérification des
//! mises à jour), et la coroutine du plugin reprend quand la réponse est là : le serveur
//! n'attend jamais.
//!
//! Garde-fous pour un plugin protégé : http ou https seulement ; pas d'adresse de la machine
//! ni du réseau local (le tableau de bord, une base de données…) sauf celles que
//! l'administrateur a listées (`plugins.http-hosts`) ; l'adresse vérifiée est celle que curl
//! utilise (pas de changement de DNS entre les deux) ; pas de redirection suivie ; réponse de
//! 2 Mo au plus ; 30 secondes au plus.

use std::collections::VecDeque;
use std::io::Write;
use std::net::{IpAddr, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// Réponse la plus longue gardée.
pub const MAX_BODY: usize = 2 * 1024 * 1024;
/// Corps envoyé le plus long.
pub const MAX_SENT: usize = 1024 * 1024;
/// Requêtes en cours, au plus, par plugin.
pub const MAX_RUNNING: usize = 16;

static ENABLED: AtomicBool = AtomicBool::new(true);
static HOSTS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Réglages de basalt.yml : `plugins.http` et `plugins.http-hosts`.
pub fn configure(enabled: bool, hosts: &str) {
    ENABLED.store(enabled, Ordering::Relaxed);
    if let Ok(mut h) = HOSTS.write() {
        *h = hosts
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
    }
}

/// Une requête demandée par un plugin.
pub struct Request {
    pub method: String,
    pub url: String,
    /// « Nom: valeur », un par ligne
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout: u64,
}

/// Adresse de la machine, du réseau local ou réservée : interdite à un plugin protégé.
fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT, Tailscale
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // bancs d'essai
                || o[0] >= 240
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return private(IpAddr::V4(v4));
            }
            let s = v.segments();
            // Adresses IPv4 emballées : NAT64 (64:ff9b::/96) et 6to4 (2002::/16) mènent à
            // l'adresse IPv4 qu'elles portent, parfois une du réseau local
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                let o = v.octets();
                return private(IpAddr::V4(std::net::Ipv4Addr::new(
                    o[12], o[13], o[14], o[15],
                )));
            }
            if s[0] == 0x2002 {
                let o = v.octets();
                return private(IpAddr::V4(std::net::Ipv4Addr::new(o[2], o[3], o[4], o[5])));
            }
            v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // adresses locales uniques
                || (s[0] & 0xffc0) == 0xfe80 // lien local
                || (s[0] & 0xffc0) == 0xfec0 // site local (ancien)
        }
    }
}

/// Découpe une adresse : (https ?, hôte, port, reste). Refuse ce qui n'est pas simple.
pub fn split_url(url: &str) -> Result<(bool, String, u16), String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("l'adresse doit commencer par https:// ou http://".into());
    };
    if url.len() > 4096 || url.chars().any(|c| c.is_control() || c == ' ') {
        return Err("adresse invalide".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("adresse invalide (identifiants dans l'adresse)".into());
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or("adresse invalide")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| "port invalide")?,
            None if after.is_empty() => {
                if secure {
                    443
                } else {
                    80
                }
            }
            None => return Err("adresse invalide".into()),
        };
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| "port invalide")?),
            None => (authority.to_string(), if secure { 443 } else { 80 }),
        }
    };
    if host.is_empty()
        || host.len() > 253
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c))
    {
        return Err("nom d'hôte invalide".into());
    }
    Ok((secure, host.to_ascii_lowercase(), port))
}

/// L'adresse IP que curl doit utiliser, vérifiée. `None` pour un plugin de confiance (curl
/// résout lui-même).
fn resolve(protected: bool, host: &str, port: u16) -> Result<Option<IpAddr>, String> {
    let listed = HOSTS
        .read()
        .map(|h| {
            h.iter()
                .any(|x| *x == host || *x == format!("{host}:{port}"))
        })
        .unwrap_or(false);
    if !protected || listed {
        return Ok(None);
    }
    let addrs: Vec<IpAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("{host} introuvable ({e})"))?
        .map(|a| a.ip())
        .collect();
    let Some(first) = addrs.first().copied() else {
        return Err(format!("{host} introuvable"));
    };
    if addrs.iter().any(|ip| private(*ip)) {
        return Err(format!(
            "{host} est une adresse de cette machine ou du réseau local : ajoutez-la à plugins.http-hosts dans basalt.yml"
        ));
    }
    Ok(Some(first))
}

/// Texte d'un fichier de configuration curl, entre guillemets.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Marque qui sépare le corps de la réponse de son code, à la fin de la sortie de curl.
const MARK: &str = "\n\u{1}basalt-http\u{1}";

/// Fait la requête (sur le fil de l'appelant). Rend (code, type du contenu, corps).
pub fn perform(protected: bool, req: &Request) -> Result<(u16, String, Vec<u8>), String> {
    if !ENABLED.load(Ordering::Relaxed) {
        return Err(
            "les requêtes HTTP des plugins sont coupées (plugins.http dans basalt.yml)".into(),
        );
    }
    let (_, host, port) = split_url(&req.url)?;
    let pinned = resolve(protected, &host, port)?;
    // Tout passe par un fichier de configuration lu sur l'entrée de curl : ni les en-têtes
    // (un jeton Tebex, un webhook) ni le corps n'apparaissent dans la liste des processus.
    let mut cfg = String::new();
    cfg.push_str(&format!("url = {}\n", quoted(&req.url)));
    cfg.push_str(&format!("request = {}\n", quoted(&req.method)));
    cfg.push_str("silent\nshow-error\nproto = \"=http,https\"\nmax-redirs = 0\n");
    cfg.push_str(&format!("max-time = {}\n", req.timeout.clamp(1, 30)));
    cfg.push_str("connect-timeout = 10\n");
    cfg.push_str(&format!("max-filesize = {}\n", MAX_BODY));
    if let Some(ip) = pinned {
        let ip = match ip {
            IpAddr::V6(v) => format!("[{v}]"),
            v => v.to_string(),
        };
        cfg.push_str(&format!(
            "resolve = {}\n",
            quoted(&format!("{host}:{port}:{ip}"))
        ));
    }
    let mut agent = false;
    for (k, v) in &req.headers {
        agent |= k.eq_ignore_ascii_case("user-agent");
        cfg.push_str(&format!("header = {}\n", quoted(&format!("{k}: {v}"))));
    }
    if !agent {
        cfg.push_str("user-agent = \"Basalt\"\n");
    }
    if !req.body.is_empty() {
        let body = std::str::from_utf8(&req.body)
            .map_err(|_| "le corps envoyé doit être du texte (UTF-8)".to_string())?;
        // (data-raw, jamais data-binary : avec celui-ci, un corps qui commence par « @ » ferait
        // lire à curl le fichier de ce nom et l'enverrait, secrets du serveur compris)
        cfg.push_str(&format!("data-raw = {}\n", quoted(body)));
    }
    cfg.push_str(&format!(
        "write-out = {}\n",
        quoted(&format!("{MARK}%{{http_code}} %{{content_type}}"))
    ));
    let mut child = Command::new("curl")
        .args(["--disable", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("impossible de lancer curl ({e})"))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(cfg.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("curl : {e}"))?;
    let raw = out.stdout;
    let mark = MARK.as_bytes();
    let at = raw
        .windows(mark.len())
        .rposition(|w| w == mark)
        .ok_or_else(|| {
            let err = String::from_utf8_lossy(&out.stderr);
            format!(
                "échec de la requête : {}",
                crate::log::clean(err.trim().trim_start_matches("curl: "), 200)
            )
        })?;
    let tail = String::from_utf8_lossy(&raw[at + mark.len()..]).into_owned();
    let (code, kind) = tail.split_once(' ').unwrap_or((tail.as_str(), ""));
    let code: u16 = code.trim().parse().unwrap_or(0);
    if code == 0 {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "échec de la requête : {}",
            crate::log::clean(err.trim().trim_start_matches("curl: "), 200)
        ));
    }
    let mut body = raw[..at].to_vec();
    body.truncate(MAX_BODY);
    Ok((code, kind.trim().to_string(), body))
}

/// Réponse rangée pour le plugin : « R », code (u16), type du contenu, corps ; ou « E » et
/// la raison.
pub fn encode(result: Result<(u16, String, Vec<u8>), String>) -> Vec<u8> {
    match result {
        Ok((code, kind, body)) => {
            let mut out = vec![b'R'];
            out.extend_from_slice(&code.to_le_bytes());
            out.extend_from_slice(&(kind.len() as u32).to_le_bytes());
            out.extend_from_slice(kind.as_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&body);
            out
        }
        Err(why) => {
            let mut out = vec![b'E'];
            out.extend_from_slice(why.as_bytes());
            out
        }
    }
}

/// Lance la requête sur un fil à part ; la réponse rejoint la file `done` sous ce numéro.
pub fn spawn(
    protected: bool,
    req: Request,
    ticket: u64,
    done: Arc<Mutex<VecDeque<(u64, Vec<u8>)>>>,
    running: Arc<AtomicUsize>,
) -> bool {
    running.fetch_add(1, Ordering::Relaxed);
    let r2 = running.clone();
    let d2 = done.clone();
    let spawned = std::thread::Builder::new()
        .name("plugin-http".into())
        .spawn(move || {
            let result = perform(protected, &req);
            if let Ok(mut q) = d2.lock() {
                q.push_back((ticket, encode(result)));
            }
            r2.fetch_sub(1, Ordering::Relaxed);
        });
    if spawned.is_err() {
        running.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_split_and_checked() {
        assert_eq!(
            split_url("https://plugin.tebex.io/queue?x=1").unwrap(),
            (true, "plugin.tebex.io".into(), 443)
        );
        assert_eq!(
            split_url("http://Exemple.fr:8080/a").unwrap(),
            (false, "exemple.fr".into(), 8080)
        );
        assert_eq!(
            split_url("http://[::1]:9/").unwrap(),
            (false, "::1".into(), 9)
        );
        assert!(split_url("ftp://exemple.fr").is_err());
        assert!(split_url("https://user:pass@exemple.fr/").is_err());
        assert!(split_url("https://exem ple.fr/").is_err());
        assert!(split_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn local_addresses_are_refused_to_protected_plugins() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b::a00:1",
            "2002:c0a8:101::1",
            "fec0::1",
        ] {
            assert!(private(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "2606:4700::1111",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(!private(ip.parse().unwrap()), "{ip}");
        }
        assert!(resolve(true, "127.0.0.1", 80).is_err());
        assert!(resolve(true, "localhost", 8080).is_err());
        assert!(resolve(false, "localhost", 8080).unwrap().is_none());
    }

    #[test]
    fn a_request_reaches_a_server_and_brings_back_its_answer() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            // (en-têtes puis corps : on lit jusqu'au corps attendu)
            while !String::from_utf8_lossy(&got).contains("{\"a\":1}") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let body = "{\"ok\":true}";
            write!(
                s,
                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        let req = Request {
            method: "POST".into(),
            url: format!("http://127.0.0.1:{port}/webhook"),
            headers: vec![("X-Secret".into(), "abc \"def\"".into())],
            body: b"{\"a\":1}".to_vec(),
            timeout: 5,
        };
        // (un plugin protégé n'a pas le droit de joindre la machine elle-même)
        assert!(perform(true, &req)
            .unwrap_err()
            .contains("plugins.http-hosts"));
        let (code, kind, body) = perform(false, &req).unwrap();
        let seen = server.join().unwrap();
        assert_eq!(code, 201);
        assert_eq!(kind, "application/json");
        assert_eq!(body, b"{\"ok\":true}");
        assert!(seen.starts_with("POST /webhook HTTP/1.1"), "{seen}");
        assert!(seen.contains("X-Secret: abc \"def\""), "{seen}");
        assert!(seen.contains("User-Agent: Basalt"), "{seen}");
    }

    #[test]
    fn config_text_is_quoted() {
        assert_eq!(quoted("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }

    #[test]
    fn a_body_starting_with_at_is_sent_as_is_never_read_as_a_file() {
        use std::io::{BufRead, BufReader, Read};
        let secret =
            std::env::temp_dir().join(format!("basalt-http-secret-{}", std::process::id()));
        std::fs::write(&secret, "SECRET-DU-SERVEUR").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = stream.write_all(&body);
            body
        });
        let at = format!("@{}", secret.display());
        let req = Request {
            method: "POST".into(),
            url: format!("http://127.0.0.1:{port}/"),
            headers: Vec::new(),
            body: at.clone().into_bytes(),
            timeout: 5,
        };
        // (plugin de confiance : la machine elle-même est joignable)
        let result = perform(false, &req);
        let received = server.join().unwrap();
        let _ = std::fs::remove_file(&secret);
        assert_eq!(String::from_utf8_lossy(&received), at);
        assert_eq!(result.unwrap().2, at.into_bytes());
    }
}
