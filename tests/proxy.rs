//! Proxy de bout en bout : un joueur simulé entre par NetherNet sur le proxy, arrive sur le
//! serveur « a », qui le transfère sur « b » sans écran de chargement ; puis « b » s'arrête
//! et le proxy le ramène sur « a ».
//!
//! Les deux serveurs Basalt et le proxy tournent dans ce processus, sur des ports libres.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use basalt::bedrock::{read_varu32, write_varu32};
use basalt::config::Config;
use basalt::nethernet_client::NetherLink;
use basalt::proxy::{Backend, Proxy, ProxyConfig};
use basalt::proxy_link::{Hello, LinkClient, LinkEvent};
use basalt::server::Server;

const SECRET: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// Plugin de « a » : chaque joueur part sur « b » deux secondes après son arrivée.
const PLUGIN_A: &str = r#"
local A = {}
local sent = false
function A:onPlayerJoin(event)
  local name = event:getPlayer():getName()
  if name ~= "Voyageur" or sent then return end
  sent = true
  -- (une armure sur « a » : elle ne doit pas rester à l'arrivée sur « b »)
  event:getPlayer():getArmorInventory():setHelmet("minecraft:iron_helmet")
  server.getScheduler():scheduleDelayedTask(function()
    local p = server.getPlayer(name)
    if p then p:transfer("b", 19132) end
  end, 40)
end
server.registerEvents(A)
"#;

/// Plugin de « b » : salue le joueur (on vérifie ainsi qu'il est bien arrivé).
const PLUGIN_B: &str = r#"
local B = {}
function B:onPlayerJoin(event)
  local p = event:getPlayer()
  p:sendMessage("Bienvenue sur B, " .. p:getName() .. " depuis " .. p:getAddress())
end
server.registerEvents(B)
"#;

fn write_plugin(dir: &std::path::Path, name: &str, code: &str) {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("plugin.yml"),
        format!("name: {}\nversion: 1.0.0\nmain: main.lua\napi: 1\n", name),
    )
    .unwrap();
    std::fs::write(root.join("src").join("main.lua"), code).unwrap();
}

/// Un serveur Basalt derrière le proxy ; rend l'adresse de sa liaison.
fn start_backend(
    dir: &PathBuf,
    stop: Arc<AtomicBool>,
) -> (SocketAddr, std::thread::JoinHandle<()>) {
    start_backend_with(dir, stop, |_| {})
}

/// Comme [`start_backend`], avec des réglages en plus.
#[allow(clippy::ptr_arg)]
fn start_backend_with(
    dir: &PathBuf,
    stop: Arc<AtomicBool>,
    tweak: fn(&mut Config),
) -> (SocketAddr, std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let dir = dir.clone();
    let handle = std::thread::spawn(move || {
        let mut cfg = Config::default();
        cfg.max_memory_mb = 0;
        cfg.ip = "127.0.0.1".into();
        cfg.port = 0;
        cfg.plugins_dir = dir.to_string_lossy().into_owned();
        cfg.plugin_data_dir = dir.join("plugin_data").to_string_lossy().into_owned();
        cfg.world_dir = dir.join("world").to_string_lossy().into_owned();
        cfg.root = dir.to_path_buf();
        cfg.view_distance = 3;
        cfg.xbox_auth = false;
        cfg.nethernet_udp_port = 0;
        cfg.test_transport = true;
        cfg.http_signaling = true;
        cfg.gamemode = "Creative".into();
        cfg.level_type = "flat".into();
        cfg.level_seed = "42".into();
        cfg.spawn_animals = false;
        cfg.spawn_monsters = false;
        cfg.proxy_enabled = true;
        cfg.proxy_bind = "127.0.0.1".into();
        cfg.proxy_port = 0;
        cfg.proxy_only = true;
        cfg.proxy_allowed = vec!["127.0.0.1".into()];
        cfg.proxy_secret_file = dir.join("proxy-secret.key").to_string_lossy().into_owned();
        cfg.rules
            .set("spawnRadius", basalt::utils::gamerules::RuleValue::Int(0));
        tweak(&mut cfg);
        let mut server = Server::new(cfg).unwrap();
        tx.send(server.link_addr().expect("liaison proxy fermée"))
            .unwrap();
        let (_ctx, crx) = mpsc::channel::<String>();
        server.run(&stop, &crx);
    });
    (rx.recv().unwrap(), handle)
}

/// Un joueur simulé, relié au proxy par NetherNet.
struct Player {
    link: NetherLink,
    games: std::collections::VecDeque<(u32, Vec<u8>)>,
    compressed: bool,
}

impl Player {
    fn send(&mut self, id: u32, body: &[u8]) {
        let mut inner = Vec::new();
        write_varu32(&mut inner, id);
        inner.extend_from_slice(body);
        let mut batch = Vec::new();
        if self.compressed {
            batch.push(0xff);
        }
        write_varu32(&mut batch, inner.len() as u32);
        batch.extend_from_slice(&inner);
        self.link.send(&batch).unwrap();
    }

    fn pump(&mut self) {
        for m in self.link.poll().unwrap_or_default() {
            let data = match m.first() {
                Some(0x00) => basalt::inflate::inflate(&m[1..], 64 << 20).unwrap(),
                Some(0xff) => m[1..].to_vec(),
                _ => m.clone(),
            };
            let mut pos = 0;
            while pos < data.len() {
                let len = read_varu32(&data, &mut pos).unwrap() as usize;
                let end = pos + len;
                let id = read_varu32(&data, &mut pos).unwrap() & 0x3ff;
                self.games.push_back((id, data[pos..end].to_vec()));
                pos = end;
            }
        }
    }

    /// Attend un paquet ; rend aussi tous ceux vus avant lui.
    fn wait_for(&mut self, id: u32, what: &str) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            while let Some((got, body)) = self.games.pop_front() {
                if got == id {
                    return (body, seen);
                }
                seen.push((got, body));
            }
            self.pump();
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "{} : paquet {} jamais reçu (vus : {:?})",
            what,
            id,
            seen.iter().map(|p| p.0).collect::<Vec<_>>()
        );
    }

    fn wait_spawn(&mut self, what: &str) -> Vec<(u32, Vec<u8>)> {
        let mut all = Vec::new();
        loop {
            let (body, seen) = self.wait_for(2, what);
            all.extend(seen);
            if body == [0, 0, 0, 3] {
                return all;
            }
        }
    }

    fn wait_text(&mut self, needle: &str) -> Vec<(u32, Vec<u8>)> {
        let mut all = Vec::new();
        loop {
            let (body, seen) = self.wait_for(9, needle);
            all.extend(seen);
            if String::from_utf8_lossy(&body).contains(needle) {
                return all;
            }
        }
    }
}

fn b64(data: &[u8]) -> String {
    basalt::json::base64_encode(data, true, false)
}

fn login_body(name: &str) -> Vec<u8> {
    let payload = format!(
        r#"{{"extraData":{{"displayName":"{}","XUID":"42"}}}}"#,
        name
    );
    let jwt = format!("e30.{}.sig", b64(payload.as_bytes()));
    let cert = format!(r#"{{"chain":["{}"]}}"#, jwt).replace('"', "\\\"");
    let chain = format!(
        r#"{{"AuthenticationType":0,"Certificate":"{}","Token":""}}"#,
        cert
    );
    let client = format!(
        "e30.{}.sig",
        b64(r#"{"GameVersion":"1.26.60","LanguageCode":"fr_FR"}"#.as_bytes())
    );
    let mut data = Vec::new();
    data.extend_from_slice(&(chain.len() as u32).to_le_bytes());
    data.extend_from_slice(chain.as_bytes());
    data.extend_from_slice(&(client.len() as u32).to_le_bytes());
    data.extend_from_slice(client.as_bytes());
    let mut body = 2225i32.to_be_bytes().to_vec();
    write_varu32(&mut body, data.len() as u32);
    body.extend_from_slice(&data);
    body
}

#[test]
fn a_player_moves_between_servers_through_the_proxy() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (dir_a, dir_b) = (root.join("a"), root.join("b"));
    for (dir, code) in [(&dir_a, PLUGIN_A), (&dir_b, PLUGIN_B)] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("proxy-secret.key"), SECRET).unwrap();
        write_plugin(dir, "test", code);
    }
    let (stop_a, stop_b) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (link_a, handle_a) = start_backend(&dir_a, stop_a.clone());
    let (link_b, handle_b) = start_backend(&dir_b, stop_b.clone());

    // Un serveur derrière le proxy n'accepte qu'une liaison signée avec le secret
    {
        let hello = Hello {
            name: "Pirate".into(),
            xuid: "1".into(),
            address: "198.51.100.1:4000".parse().unwrap(),
            protocol: 2225,
            entity: 99,
            transfer: false,
            dimension: 0,
            authenticated: true,
            op: true,
        };
        let mut fake =
            LinkClient::connect(link_a, &[1u8; 32], &hello, Duration::from_secs(2)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut closed = false;
        while Instant::now() < deadline && !closed {
            let mut ev = Vec::new();
            fake.poll(&mut ev);
            fake.flush();
            closed = ev.iter().any(|e| matches!(e, LinkEvent::Closed(_)));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(closed, "une liaison au mauvais secret doit être fermée");
    }

    // Le proxy
    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![Backend {
            name: "a".into(),
            address: link_a.to_string(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    // « b » est ajouté à chaud, proxy lancé, par la console
    console.send(format!("addserver b {}", link_b)).unwrap();
    // (les serveurs chargent leurs données avant leur premier tick)
    std::thread::sleep(Duration::from_millis(1500));

    // 1. Arrivée sur « a » par le proxy : connexion complète, comme le vrai jeu
    let info = basalt::nethernet_client::server_info(signal).unwrap();
    assert!(info.contains("\"name\":\"Serveur de test\""), "{}", info);
    let mut p = Player {
        link: NetherLink::connect(signal, 4242).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body("Voyageur"));
    let (status, _) = p.wait_for(2, "login accepté");
    assert_eq!(status, vec![0, 0, 0, 0]);
    p.wait_for(6, "packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(7, "pile de packs");
    p.send(8, &[4, 0, 0]);
    let (start, _) = p.wait_for(11, "StartGame");
    // Le numéro d'entité vient du proxy (1 << 40 et plus), le même partout
    let mut pos = 0;
    let unique = {
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let b = start[pos];
            pos += 1;
            v |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        ((v >> 1) as i64) ^ -((v & 1) as i64)
    };
    assert!(unique >= 1 << 40, "numéro d'entité {}", unique);
    p.send(69, &[6, 16]);
    p.wait_spawn("apparition sur a");
    p.send(113, &[2]);

    // 2. Deux secondes plus tard, « a » l'envoie sur « b » : pas de nouveau StartGame, pas de
    // packs, mais un déplacement, le terrain et le signal d'apparition
    // Même dimension des deux côtés : aucun changement de dimension (donc aucun écran de
    // chargement). Les chunks gardés de « a » sont effacés par des chunks vides, puis le vrai
    // terrain de « b » arrive.
    let before = p.wait_text("Bienvenue sur B, Voyageur");
    let ids: Vec<u32> = before.iter().map(|x| x.0).collect();
    assert!(
        !ids.contains(&11),
        "StartGame renvoyé pendant le transfert : {:?}",
        ids
    );
    assert!(
        !ids.contains(&6),
        "packs renvoyés pendant le transfert : {:?}",
        ids
    );
    assert!(
        !ids.contains(&5),
        "déconnexion pendant le transfert : {:?}",
        ids
    );
    assert!(
        ids.contains(&19),
        "pas de téléportation à l'arrivée : {:?}",
        ids
    );
    assert!(ids.contains(&58), "pas de terrain à l'arrivée : {:?}", ids);
    assert!(
        !ids.contains(&61),
        "changement de dimension (écran de chargement) entre deux surfaces : {:?}",
        ids
    );
    // Les chunks vides partent avant le terrain. Ils décrivent les 24 sous-chunks de la surface
    // (chacun sans couche de blocs : 8, 0 ; 97 octets en tout) : un LevelChunk ne remplace que
    // les sous-chunks qu'il compte, le jeu garderait sinon ceux du dessus
    let chunk_bodies: Vec<&Vec<u8>> = before
        .iter()
        .filter(|(id, _)| *id == 58)
        .map(|(_, b)| b)
        .collect();
    let empty = |b: &Vec<u8>| b.len() < 130 && b.windows(5).any(|w| w == [97, 8, 0, 8, 0]);
    let first_real = chunk_bodies.iter().position(|b| !empty(b));
    let empties = chunk_bodies.iter().filter(|b| empty(b)).count();
    assert!(
        empties > 0,
        "les chunks de « a » ne sont pas effacés à l'arrivée sur « b »"
    );
    if let Some(first_real) = first_real {
        assert!(
            chunk_bodies[..first_real].iter().all(|b| empty(b)) && first_real > 0,
            "un chunk vide est parti après le vrai terrain"
        );
    }
    // L'armure de « a » est effacée : « b » envoie la fenêtre d'armure (120), même vide
    let mut armor_window = false;
    for _ in 0..16 {
        let (body, _) = p.wait_for(49, "inventaire à l'arrivée sur b");
        let mut pos = 0;
        let window = read_varu32(&body, &mut pos).unwrap();
        if window == 120 {
            let count = read_varu32(&body, &mut pos).unwrap();
            assert_eq!(count, 4, "fenêtre d'armure de b : {} cases", count);
            armor_window = true;
            break;
        }
    }
    assert!(
        armor_window,
        "pas de fenêtre d'armure (120) à l'arrivée sur b"
    );
    // L'adresse vue par « b » est celle du joueur, pas celle du proxy
    // (ici les deux sont 127.0.0.1 ; le message est vérifié pour son contenu complet)

    // 3. « b » s'arrête : le proxy ramène le joueur sur « a », toujours sans le déconnecter
    stop_b.store(true, Ordering::Relaxed);
    handle_b.join().unwrap();
    let seen = p.wait_text("s'est arrêté");
    let ids: Vec<u32> = seen.iter().map(|x| x.0).collect();
    assert!(!ids.contains(&5), "déconnexion à l'arrêt de b : {:?}", ids);
    p.wait_spawn("retour sur a");

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    stop_a.store(true, Ordering::Relaxed);
    handle_a.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Texte d'un paquet Disconnect (raison, caché, message).
fn disconnect_text(body: &[u8]) -> String {
    let mut pos = 0;
    let _ = basalt::bedrock::read_vari32(body, &mut pos);
    pos += 1;
    let len = read_varu32(body, &mut pos).unwrap() as usize;
    String::from_utf8_lossy(&body[pos..pos + len]).into_owned()
}

/// Joueur qui se présente au proxy ; rend le message de sa déconnexion.
fn try_join(signal: SocketAddr, name: &str, id: u64) -> String {
    let mut p = Player {
        link: NetherLink::connect(signal, id).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body(name));
    let (body, _) = p.wait_for(5, "déconnexion");
    disconnect_text(&body)
}

#[test]
fn the_proxy_whitelist_refuses_before_any_server() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-wl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let list = root.join("white-list.txt");
    std::fs::write(&list, "# inscrits\nAmi\n").unwrap();
    // Aucun serveur n'écoute derrière : un joueur admis est arrêté plus loin, faute de serveur
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 50,
        servers: vec![Backend {
            name: "a".into(),
            address: "127.0.0.1:1".into(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: true,
        white_list_file: list.to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (console, crx) = mpsc::channel::<String>();
    let stop2 = stop.clone();
    let handle = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop2, &crx);
    });
    let signal = prx.recv().unwrap();

    // Pas inscrit : refusé par le proxy, avec le message de la liste blanche
    let refused = try_join(signal, "Intrus", 5001);
    assert!(refused.contains("liste blanche"), "{}", refused);
    // Inscrit (majuscules ignorées) : admis, puis arrêté faute de serveur
    let admitted = try_join(signal, "ami", 5002);
    assert!(!admitted.contains("liste blanche"), "{}", admitted);

    // Ajouté par la console : admis, et inscrit dans le fichier
    console.send("whitelist add Intrus".into()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let text = std::fs::read_to_string(&list).unwrap();
    assert!(text.lines().any(|l| l == "intrus"), "{}", text);
    let admitted = try_join(signal, "Intrus", 5003);
    assert!(!admitted.contains("liste blanche"), "{}", admitted);

    // Fichier modifié à la main : relu tout seul (toutes les 2 s)
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(&list, "Ami\n").unwrap();
    std::thread::sleep(Duration::from_millis(2600));
    let refused = try_join(signal, "Intrus", 5004);
    assert!(refused.contains("liste blanche"), "{}", refused);

    // Liste blanche éteinte par la console : tout le monde passe
    console.send("whitelist off".into()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let admitted = try_join(signal, "Inconnu", 5005);
    assert!(!admitted.contains("liste blanche"), "{}", admitted);

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Un gros pack de ressources, demandé d'un bloc par un jeu qui lit lentement : le proxy
/// le relayait aussi vite que le serveur l'envoyait, sa file NetherNet dépassait 6 Mo et le
/// joueur était coupé (« le joueur ne lit plus les données envoyées »). Le serveur envoie
/// maintenant les morceaux au rythme du joueur, et le proxy ne lit plus la liaison d'un
/// joueur en retard.
#[test]
fn a_big_pack_reaches_a_slow_player_through_the_proxy() {
    big_pack_through_the_proxy("packs", None);
}

/// Un jeu sur une connexion lente : il demande les morceaux un par un et met plus de 15 s
/// (délai d'arrivée du proxy) à tout télécharger. Il ne doit pas être coupé.
#[test]
fn a_pack_download_longer_than_the_arrival_timeout_is_not_cut() {
    big_pack_through_the_proxy("packs-longs", Some(Duration::from_millis(200)));
}

/// `pace` : le jeu demande chaque morceau après avoir reçu le précédent, en attendant `pace`
/// entre deux (sinon : tout d'un coup, puis il traîne avant de lire).
fn big_pack_through_the_proxy(tag: &str, pace: Option<Duration>) {
    let root = std::env::temp_dir().join(format!("basalt-proxy-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("a");
    std::fs::create_dir_all(dir.join("resource_packs")).unwrap();
    std::fs::write(dir.join("proxy-secret.key"), SECRET).unwrap();
    // 12 Mo qui ne se compressent pas : près de 100 morceaux de 128 Ko
    let mut noise = vec![0u8; 12 * 1024 * 1024];
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for b in noise.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    let manifest = r#"{"header":{"name":"Gros","uuid":"12345678-2222-4333-8444-555555555555","version":[1,0,0]}}"#;
    std::fs::write(
        dir.join("resource_packs").join("gros.mcpack"),
        basalt::utils::packs::zip_store(&[
            ("manifest.json", manifest.as_bytes()),
            ("textures/bruit.bin", &noise),
        ]),
    )
    .unwrap();
    std::fs::write(
        dir.join("resource_packs").join("resource_packs.yml"),
        "force_resources: true\nresource_stack:\n  - gros.mcpack\n",
    )
    .unwrap();
    let stop_a = Arc::new(AtomicBool::new(false));
    let (link_a, handle_a) = start_backend(&dir, stop_a.clone());

    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![Backend {
            name: "a".into(),
            address: link_a.to_string(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (_console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    // (le serveur charge ses données et prépare les morceaux du pack)
    std::thread::sleep(Duration::from_millis(3000));

    let mut p = Player {
        link: NetherLink::connect(signal, 4343).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body("Lent"));
    let (status, _) = p.wait_for(2, "login accepté");
    assert_eq!(status, vec![0, 0, 0, 0]);
    p.wait_for(6, "packs");
    // « downloading », sans liste : tous les packs
    let mut want = vec![1u8];
    write_varu32(&mut want, 11);
    want.extend_from_slice(b"downloading");
    want.push(0);
    p.send(8, &want);
    let (info, _) = p.wait_for(82, "annonce du pack");
    let mut pos = 0;
    let len = read_varu32(&info, &mut pos).unwrap() as usize;
    let id = info[pos..pos + len].to_vec();
    pos += len + 4;
    let count = u32::from_le_bytes(info[pos..pos + 4].try_into().unwrap());
    assert!(count > 90, "{} morceaux", count);

    let request = |p: &mut Player, index: u32| {
        let mut req = Vec::new();
        write_varu32(&mut req, id.len() as u32);
        req.extend_from_slice(&id);
        req.extend_from_slice(&index.to_le_bytes());
        p.send(84, &req);
    };
    if let Some(pace) = pace {
        let started = Instant::now();
        for index in 0..count {
            request(&mut p, index);
            let (_, seen) = p.wait_for(83, "morceau du pack");
            assert!(
                !seen.iter().any(|x| x.0 == 5),
                "joueur déconnecté pendant le téléchargement (morceau {}, {:?})",
                index,
                started.elapsed()
            );
            let until = Instant::now() + pace;
            while Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
                p.pump();
            }
        }
        assert!(
            started.elapsed() > Duration::from_secs(16),
            "{:?}",
            started.elapsed()
        );
    }
    // Le jeu demande tous les morceaux d'un coup, puis traîne avant de lire
    for index in (0..count).filter(|_| pace.is_none()) {
        let mut req = Vec::new();
        write_varu32(&mut req, id.len() as u32);
        req.extend_from_slice(&id);
        req.extend_from_slice(&index.to_le_bytes());
        p.send(84, &req);
    }
    let pause = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < pause {
        // (la liaison reste en vie, mais le jeu lit peu)
        std::thread::sleep(Duration::from_millis(250));
        p.pump();
    }
    let mut received = vec![pace.is_some(); count as usize];
    let deadline = Instant::now() + Duration::from_secs(60);
    while received.iter().any(|r| !r) {
        assert!(Instant::now() < deadline, "pack incomplet");
        let (body, seen) = p.wait_for(83, "morceau du pack");
        assert!(
            !seen.iter().any(|x| x.0 == 5),
            "joueur déconnecté pendant le téléchargement"
        );
        let mut pos = 0;
        let len = read_varu32(&body, &mut pos).unwrap() as usize;
        pos += len;
        let index = u32::from_le_bytes(body[pos..pos + 4].try_into().unwrap());
        received[index as usize] = true;
    }
    assert!(
        !p.link.is_closed(),
        "liaison coupée pendant le téléchargement"
    );

    // Téléchargement fini : le joueur entre
    let mut done = vec![2u8];
    write_varu32(&mut done, 19);
    done.extend_from_slice(b"downloadingfinished");
    p.send(8, &done);
    p.wait_for(7, "pile de packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(11, "StartGame");

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    stop_a.store(true, Ordering::Relaxed);
    handle_a.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

// --- Reconnexion d'un compte Xbox vérifié ------------------------------------------------

/// Clé RSA d'essai (module, base64url) : le « service d'autorisation » de ce test.
const TEST_RSA_N: &str = "lVhXTnlq5b31ibrezKW0j7sSs3YZgEmfCwHAHiIAE9sH4khaxA-PLUYd2N6sy3EbIU-KKley1DskE67NeBHfZF94Rkv2HdF6xNQW-4q_XMOhMhHJh2enbuNbwNhx_6-IRs7ih7L25d3vn__Ue6KyTzTrmXQBC4GpRM9Y1Fp0wMRAPUFOUizNR7BXCpYwJvCsAdIbUo8sVs-2FU3BTF0zEYPx22o-7eeLIgS8b2UBKalf9SYcwwJMfWF3usNuTStEpBlueH_VHtS8Fpmrqa9B7Uk4-lYlT0yQWzUh9TcCin4xZXpb6W2byWddsBZXsGLl3jcSDExXvhvkXmq_q17qMw";

/// Deux appareils du même compte (XUID 2535400000000042, « Nomade ») : la clé P-384 de
/// chacun, et son jeton signé en RS256 par la clé d'essai (valable jusqu'en 2100).
const DEVICES: [(&str, &str); 2] = [
    (
        "224c00438fa112dcd822febb181d8f583ca421c43581216c7bf8c65e12434fa248374c0140c17f072a8a8972d18a5a59",
        "eyJhbGciOiJSUzI1NiIsImtpZCI6ImVzc2FpIn0.eyJpc3MiOiJodHRwczovL2Vzc2FpLmJhc2FsdCIsImF1ZCI6ImFwaTovL2F1dGgtbWluZWNyYWZ0LXNlcnZpY2VzL211bHRpcGxheWVyIiwiZXhwIjo0MTAyNDQ0ODAwLCJ4aWQiOiIyNTM1NDAwMDAwMDAwMDQyIiwieG5hbWUiOiJOb21hZGUiLCJjcGsiOiJNSFl3RUFZSEtvWkl6ajBDQVFZRks0RUVBQ0lEWWdBRWwxU0paRzVkNzRTajBvSmtzRUxGZ1hoT1k1c2svQy9YN2dUUVlXYnRPYTlMRUJnSTZNWitwbUFRdG9BUGs3em5LczFodmxRZzFDazd2NGQyNEtKcXlJUE1PYTI1SXQ5WGtDTnNETDIyTVBYS2g4enoxZDRUZjlmQmNGL2N3Z1BrIn0.NJJafxYHNnuK2SmuormT1HcdGjM3MUKLo68WpiS8KuZLIWJosGb6014INBmq4G79lvMNvwqbKGhprE8KpJQuyt0xqZQWnHb2HJPI2V-b6xFsb-LByd_7EveLWD8qPiwge7h988BAy21qjhkPNjKjoLGOf4v5WDVDRU9uhj7pweQUUgrHFSQOBVu28ccJE1hxy0w5_VVlkqJHNxvZfv47K7I6M0x2FqMI89viqO2RNUIi3gHSz9-EjdGg_kXDKCwXhPY4805NoWh85ASVKqQK6AY2gwlMJZwS09qBFO8JcL7-LHc96Z1BCgJWUIkfy1IBetBWKuq9_sHdKEFkQAtrjA",
    ),
    (
        "01d326dddff78e0bc819a9eb2166e3c5f9bf6e65b13bff069d81517525733aa67ba36de9e4adfee738a1ba3e8b1e1177",
        "eyJhbGciOiJSUzI1NiIsImtpZCI6ImVzc2FpIn0.eyJpc3MiOiJodHRwczovL2Vzc2FpLmJhc2FsdCIsImF1ZCI6ImFwaTovL2F1dGgtbWluZWNyYWZ0LXNlcnZpY2VzL211bHRpcGxheWVyIiwiZXhwIjo0MTAyNDQ0ODAwLCJ4aWQiOiIyNTM1NDAwMDAwMDAwMDQyIiwieG5hbWUiOiJOb21hZGUiLCJjcGsiOiJNSFl3RUFZSEtvWkl6ajBDQVFZRks0RUVBQ0lEWWdBRWxqUlE5Yjc1aTkxYTRuMnpYcWZicVNtUkYyVm8zdWZoSEZlNERnYkwrVmFSQS9DV3JRNzc1eGp3M3BNVlF1ME5rV2dORXYzMFNpVHNqdVduU25QeDlFVi9ocFg5Z3JpbVRIVXR6cldHU3NlMEVYYkF6U0FGSE12WnhSczBESEVVIn0.DFrK3QSI40UIMr8dfAK9yKMlMamCTMMYoVSnHJ7-BW-jAXiwcnrmqgflY4dDwp1_ecAX7QU677S1pa4qGdXZeFj4Kqvh6qf8Ui2hPnydf7HRGeRKk-GUhMl5aWdwALFb4jMJh3w0vGnNB1myhB3bGNvOL6U7EnPyAiMsloQiL7Vi2UOyuDpwUNPAyvyIbdAtdLTPmN-iwlYXj_YaLmBBzfb9yNEe4T6I1yZ5KqdcHGefTU_xbLUd3_iM53gcoQkdm8i5h-DdGOSm72ghodhl2lW0KbcENTX3k3QvTZYYk6CF49NijuGB4my7sTUpbzU3sQezssk12-qaNK6NhACgjQ",
    ),
];

/// Plugin du lobby : annonce combien de joueurs sont en jeu à chaque arrivée.
const PLUGIN_COUNT: &str = r#"
local C = {}
function C:onPlayerJoin(event)
  event:getPlayer():sendMessage("En jeu : " .. #server.getOnlinePlayers())
end
server.registerEvents(C)
"#;

fn es384(key: &p384::ecdsa::SigningKey, data: &[u8]) -> Vec<u8> {
    use p384::ecdsa::signature::Signer;
    let sig: p384::ecdsa::Signature = key.sign(data);
    sig.to_bytes().to_vec()
}

/// Login signé comme le vrai jeu : jeton Xbox, puis données du client signées par la clé
/// du jeton.
fn signed_login_body(key: &p384::ecdsa::SigningKey, token: &str) -> Vec<u8> {
    let chain = format!(
        r#"{{"AuthenticationType":0,"Certificate":"","Token":"{}"}}"#,
        token
    );
    let header = b64(br#"{"alg":"ES384"}"#);
    let payload = b64(r#"{"GameVersion":"1.26.60","LanguageCode":"fr_FR"}"#.as_bytes());
    let signed = format!("{}.{}", header, payload);
    let client = format!("{}.{}", signed, b64(&es384(key, signed.as_bytes())));
    let mut data = Vec::new();
    data.extend_from_slice(&(chain.len() as u32).to_le_bytes());
    data.extend_from_slice(chain.as_bytes());
    data.extend_from_slice(&(client.len() as u32).to_le_bytes());
    data.extend_from_slice(client.as_bytes());
    let mut body = 2225i32.to_be_bytes().to_vec();
    write_varu32(&mut body, data.len() as u32);
    body.extend_from_slice(&data);
    body
}

/// Un appareil du compte d'essai entre par le proxy jusqu'à l'apparition sur le lobby.
fn join_signed(signal: SocketAddr, id: u64, device: usize) -> Player {
    let (d, token) = DEVICES[device];
    let bytes: Vec<u8> = (0..d.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&d[i..i + 2], 16).unwrap())
        .collect();
    let key = p384::ecdsa::SigningKey::from_slice(&bytes).unwrap();
    let sign = |m: &[u8]| es384(&key, m);
    let mut p = Player {
        link: NetherLink::connect_with_token(signal, id, &sign, token).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &signed_login_body(&key, token));
    let (status, _) = p.wait_for(2, "login accepté");
    assert_eq!(status, vec![0, 0, 0, 0]);
    p.wait_for(6, "packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(7, "pile de packs");
    p.send(8, &[4, 0, 0]);
    p.wait_for(11, "StartGame");
    p.send(69, &[6, 16]);
    p.wait_spawn("apparition sur le lobby");
    p.send(113, &[2]);
    p
}

#[test]
fn a_verified_player_reconnecting_replaces_the_old_session() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-re-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let lobby = root.join("lobby");
    std::fs::create_dir_all(&lobby).unwrap();
    std::fs::write(lobby.join("proxy-secret.key"), SECRET).unwrap();
    write_plugin(&lobby, "compte", PLUGIN_COUNT);
    let stop_l = Arc::new(AtomicBool::new(false));
    let (link_l, handle_l) = start_backend(&lobby, stop_l.clone());

    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: true,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![Backend {
            name: "lobby".into(),
            address: link_l.to_string(),
            aliases: vec![],
        }],
        default: "lobby".into(),
        fallback: "lobby".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let jwks = basalt::json::parse(&format!(
        r#"{{"keys":[{{"kty":"RSA","kid":"essai","n":"{}","e":"AQAB"}}]}}"#,
        TEST_RSA_N
    ))
    .unwrap();
    let keys = basalt::auth::KeySet::from_jwks("https://essai.basalt", &jwks).unwrap();
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (_console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start_with_keys(cfg, Some(keys)).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(1500));

    // Premier appareil : en jeu sur le lobby
    let mut first = join_signed(signal, 7001, 0);
    first.wait_text("En jeu : 1");

    // Second appareil, même XUID, sans fermer le premier : il arrive sur le lobby, seul
    let mut second = join_signed(signal, 7002, 1);
    second.wait_text("En jeu : 1");

    // Le premier a été renvoyé, avec le message du proxy
    let (body, _) = first.wait_for(5, "déconnexion du premier appareil");
    let text = disconnect_text(&body);
    assert!(text.contains("autre appareil"), "{}", text);

    // Côté serveur : le proxy a déjà remplacé la session, mais le lobby n'a pas encore vu
    // l'ancienne liaison se fermer. Les deux liaisons arrivent par le proxy : l'ancienne
    // part, la nouvelle est acceptée (et non « Un joueur porte déjà ce pseudo »).
    let secret = basalt::proxy_link::load_or_create_secret(&secret_file).unwrap();
    let mut old = link_login(link_l, &secret, "Double", 7101);
    let (ids, texts) = link_wait(&mut old, 2);
    assert!(
        ids.contains(&2),
        "premier login refusé : {:?} {:?}",
        ids,
        texts
    );
    let mut new = link_login(link_l, &secret, "Double", 7102);
    let (ids, texts) = link_wait(&mut new, 2);
    assert!(
        ids.contains(&2) && !ids.contains(&5),
        "second login refusé : {:?} {:?}",
        ids,
        texts
    );
    let (_, closed) = link_wait(&mut old, u32::MAX);
    assert!(
        closed.iter().any(|t| t == "fermée"),
        "l'ancienne liaison reste ouverte"
    );

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    stop_l.store(true, Ordering::Relaxed);
    handle_l.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Liaison directe au serveur, comme le proxy : présentation, puis le lot du login.
fn link_login(server: SocketAddr, secret: &[u8], name: &str, port: u16) -> LinkClient {
    link_login_as(server, secret, name, "77", port)
}

/// Comme [`link_login`], pour un compte Xbox vérifié précis.
fn link_login_as(
    server: SocketAddr,
    secret: &[u8],
    name: &str,
    xuid: &str,
    port: u16,
) -> LinkClient {
    let hello = Hello {
        name: name.into(),
        xuid: xuid.into(),
        address: SocketAddr::from(([198, 51, 100, 7], port)),
        protocol: 2225,
        entity: (1 << 40) + port as i64,
        transfer: false,
        dimension: 0,
        authenticated: true,
        op: false,
    };
    let mut link = LinkClient::connect(server, secret, &hello, Duration::from_secs(2)).unwrap();
    let mut inner = Vec::new();
    write_varu32(&mut inner, 1);
    inner.extend_from_slice(&login_body(name));
    let mut batch = vec![0xfe, 0xff];
    write_varu32(&mut batch, inner.len() as u32);
    batch.extend_from_slice(&inner);
    link.send(&batch);
    link.flush();
    link
}

/// Lit la liaison jusqu'au paquet `id` (ou sa fermeture) ; rend les paquets vus, et les
/// textes de déconnexion (« fermée » si la liaison s'est fermée).
fn link_wait(link: &mut LinkClient, id: u32) -> (Vec<u32>, Vec<String>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut ids, mut texts) = (Vec::new(), Vec::new());
    while Instant::now() < deadline {
        let mut ev = Vec::new();
        link.poll(&mut ev);
        link.flush();
        for e in ev {
            match e {
                LinkEvent::Batch(b) => {
                    let b = b.strip_prefix(&[0xfe]).unwrap_or(&b);
                    let data = match b.first() {
                        Some(0x00) => basalt::inflate::inflate(&b[1..], 64 << 20).unwrap(),
                        Some(0xff) => b[1..].to_vec(),
                        _ => b.to_vec(),
                    };
                    let mut pos = 0;
                    while pos < data.len() {
                        let len = read_varu32(&data, &mut pos).unwrap() as usize;
                        let end = pos + len;
                        let got = read_varu32(&data, &mut pos).unwrap() & 0x3ff;
                        if got == 5 {
                            texts.push(disconnect_text(&data[pos..end]));
                        }
                        ids.push(got);
                        pos = end;
                    }
                }
                LinkEvent::Closed(_) => {
                    texts.push("fermée".into());
                    return (ids, texts);
                }
                LinkEvent::Control(_) => {}
            }
        }
        if ids.contains(&id) {
            return (ids, texts);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (ids, texts)
}

/// Plugin du serveur : dit au joueur, à son arrivée, s'il est opérateur.
const PLUGIN_OP: &str = r#"
local O = {}
function O:onPlayerJoin(event)
  local p = event:getPlayer()
  p:sendMessage("op=" .. tostring(p:isOp()))
end
server.registerEvents(O)
"#;

/// Opérateurs du réseau : `op`/`deop` à la console du proxy rendent un joueur opérateur sur le
/// serveur où il joue, sans toucher à l'ops.txt de ce serveur.
#[test]
fn network_operators_are_set_from_the_proxy() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir_a = root.join("a");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(dir_a.join("proxy-secret.key"), SECRET).unwrap();
    write_plugin(&dir_a, "OpCheck", PLUGIN_OP);
    let stop_a = Arc::new(AtomicBool::new(false));
    let (link_a, handle_a) = start_backend(&dir_a, stop_a.clone());

    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let ops = root.join("ops.txt");
    std::fs::write(&ops, "# opérateurs du réseau\nChef\n").unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![Backend {
            name: "a".into(),
            address: link_a.to_string(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: ops.to_string_lossy().into_owned(),
    };
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(1500));

    let mut p = Player {
        link: NetherLink::connect(signal, 4343).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body("chef"));
    let (status, _) = p.wait_for(2, "login accepté");
    assert_eq!(status, vec![0, 0, 0, 0]);
    p.wait_for(6, "packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(7, "pile de packs");
    p.send(8, &[4, 0, 0]);
    p.wait_for(11, "StartGame");
    p.send(69, &[6, 16]);
    p.wait_spawn("apparition sur a");
    p.send(113, &[2]);
    // Inscrit dans l'ops.txt du proxy (majuscules ignorées) : opérateur dès l'arrivée
    p.wait_text("op=true");

    // Retiré par la console du proxy : le serveur le sait tout de suite et le prévient
    console.send("deop Chef".into()).unwrap();
    p.wait_text("n'êtes plus opérateur");
    let text = std::fs::read_to_string(&ops).unwrap();
    assert!(!text.lines().any(|l| l == "chef"), "{}", text);

    // Rendu par la console : opérateur à nouveau, enregistré dans l'ops.txt du proxy
    console.send("op Chef".into()).unwrap();
    p.wait_text("maintenant opérateur");
    let text = std::fs::read_to_string(&ops).unwrap();
    assert!(text.lines().any(|l| l == "chef"), "{}", text);
    // L'ops.txt du serveur n'est pas touché
    let local = std::fs::read_to_string(dir_a.join("ops.txt")).unwrap_or_default();
    assert!(!local.contains("chef"), "ops.txt du serveur : {}", local);

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    stop_a.store(true, Ordering::Relaxed);
    handle_a.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Les opérateurs suivent le compte Xbox vérifié, pas le pseudo : un autre compte qui prend le
/// pseudo d'un opérateur n'a rien, et l'opérateur qui change de pseudo le reste (son entrée
/// d'ops.txt prend son nouveau pseudo). Vérifié par la liste blanche, qui laisse entrer les
/// opérateurs.
#[test]
fn an_operator_name_taken_by_another_account_gives_nothing() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-xuid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("proxy-secret.key"), SECRET).unwrap();
    let ops = root.join("ops.txt");
    // Ancien format : le pseudo seul ; lié au compte du premier joueur vérifié qui arrive
    std::fs::write(&ops, "Chef\n").unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (link, handle) = start_backend_with(&root, stop.clone(), |cfg| cfg.white_list = true);
    let secret = basalt::proxy_link::load_or_create_secret(&root.join("proxy-secret.key")).unwrap();

    // Le vrai chef arrive : son compte est noté dans ops.txt
    let mut chef = link_login_as(link, &secret, "Chef", "2535400000000001", 7301);
    let (ids, texts) = link_wait(&mut chef, 2);
    assert!(ids.contains(&2), "chef refusé : {:?} {:?}", ids, texts);
    let text = std::fs::read_to_string(&ops).unwrap();
    assert!(text.contains("chef|2535400000000001"), "{}", text);
    drop(chef);
    std::thread::sleep(Duration::from_millis(300));

    // Il change de pseudo, et un autre compte prend « Chef » : refusé (pas opérateur)
    let mut other = link_login_as(link, &secret, "Chef", "2535400000000009", 7302);
    let (ids, texts) = link_wait(&mut other, 5);
    assert!(
        !ids.contains(&2) && texts.iter().any(|t| t.contains("liste blanche")),
        "l'autre compte est entré : {:?} {:?}",
        ids,
        texts
    );

    // Le chef sous son nouveau pseudo : toujours opérateur, ops.txt suit
    let mut chef = link_login_as(link, &secret, "Patron", "2535400000000001", 7303);
    let (ids, texts) = link_wait(&mut chef, 2);
    assert!(
        ids.contains(&2),
        "chef renommé refusé : {:?} {:?}",
        ids,
        texts
    );
    let text = std::fs::read_to_string(&ops).unwrap();
    assert!(
        text.contains("patron|2535400000000001") && !text.contains("chef"),
        "{}",
        text
    );

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Le proxy répond-il encore à un login ? (Il ne prévient pas quand il coupe : la liaison
/// WebRTC n'annonce pas toujours sa fin au jeu, mais plus rien n'y est lu.)
fn answers_login(p: &mut Player, name: &str) -> bool {
    let _ = p.link.send(&{
        let mut inner = Vec::new();
        write_varu32(&mut inner, 1);
        inner.extend_from_slice(&login_body(name));
        let mut batch = vec![0xff];
        write_varu32(&mut batch, inner.len() as u32);
        batch.extend_from_slice(&inner);
        batch
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        p.pump();
        if p.games.iter().any(|(id, _)| *id == 5) {
            return true;
        }
        if p.link.is_closed() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Avant le login, le proxy décompressait chaque lot (jusqu'à 3 Mo) dans sa boucle unique et
/// ignorait sans sanction tout paquet autre que le login : 400 petits lots par seconde
/// figeaient tout le réseau. Il n'accepte plus que quelques lots, et coupe au premier paquet
/// inattendu.
#[test]
fn the_proxy_closes_a_player_who_floods_before_login() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-flood-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 50,
        servers: vec![Backend {
            name: "a".into(),
            address: "127.0.0.1:1".into(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (_console, crx) = mpsc::channel::<String>();
    let stop2 = stop.clone();
    let handle = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop2, &crx);
    });
    let signal = prx.recv().unwrap();
    let settled = |signal, id| {
        let mut p = Player {
            link: NetherLink::connect(signal, id).unwrap(),
            games: Default::default(),
            compressed: false,
        };
        p.send(0xc1, &2225i32.to_be_bytes());
        p.wait_for(0x8f, "réglages réseau");
        p.compressed = true;
        p
    };

    // Un paquet autre que le login (ici un message de discussion) : coupé tout de suite
    let mut p = settled(signal, 6001);
    p.send(9, &vec![b'a'; 64 * 1024]);
    assert!(
        !answers_login(&mut p, "Bavard"),
        "paquet inattendu toléré avant le login"
    );

    // Des lots vides à la chaîne : coupé après la marge
    let mut p = settled(signal, 6002);
    for _ in 0..6 {
        let _ = p.link.send(&[0xff]);
    }
    assert!(
        !answers_login(&mut p, "Rafale"),
        "lots en rafale tolérés avant le login"
    );

    // Un vrai jeu passe toujours (puis s'arrête, faute de serveur derrière)
    let mut p = settled(signal, 6003);
    assert!(
        answers_login(&mut p, "Honnete"),
        "le login honnête n'a pas eu de réponse"
    );

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Plugin de « a » pour le test du geste : « go » dans la discussion envoie sur « b ».
const PLUGIN_GESTE: &str = r#"
local G = {}
function G:onPlayerChat(event)
  if event:getMessage() == "go" then
    event:cancel()
    event:getPlayer():transfer("b", 19132)
  end
end
server.registerEvents(G)
"#;

/// Un coup qui transfère (un PNJ qui envoie ailleurs) : le jeu reste relié au proxy, et un
/// transfert parti pendant que le joueur appuie encore ouvrait l'écran de changement de
/// dimension avant le relâchement. Le jeu ne le voyait jamais, croyait le bouton toujours
/// enfoncé et frappait en boucle sur « b ». Le transfert attend désormais la fin du geste.
#[test]
fn a_transfer_waits_for_the_end_of_a_swing() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-geste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (dir_a, dir_b) = (root.join("a"), root.join("b"));
    for (dir, code) in [(&dir_a, PLUGIN_GESTE), (&dir_b, PLUGIN_B)] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("proxy-secret.key"), SECRET).unwrap();
        write_plugin(dir, "test", code);
    }
    let (stop_a, stop_b) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (link_a, handle_a) = start_backend(&dir_a, stop_a.clone());
    let (link_b, handle_b) = start_backend(&dir_b, stop_b.clone());
    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![
            Backend {
                name: "a".into(),
                address: link_a.to_string(),
                aliases: vec![],
            },
            Backend {
                name: "b".into(),
                address: link_b.to_string(),
                aliases: vec![],
            },
        ],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (_console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(1500));

    let mut p = Player {
        link: NetherLink::connect(signal, 4343).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body("Frappeur"));
    p.wait_for(2, "login accepté");
    p.wait_for(6, "packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(7, "pile de packs");
    p.send(8, &[4, 0, 0]);
    let (start, _) = p.wait_for(11, "StartGame");
    // (numéro d'entité : le premier nombre de StartGame, signé en zigzag)
    let entity = {
        let mut pos = 0;
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let b = start[pos];
            pos += 1;
            v |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        (v >> 1) ^ (v & 1).wrapping_neg()
    };
    p.send(69, &[6, 16]);
    p.wait_spawn("apparition sur a");
    p.send(113, &[2]);
    std::thread::sleep(Duration::from_millis(500));

    // Geste du bras comme le jeu l'envoie : [1][entité][nombre][pas de précision][main]
    let swing = {
        let mut b = vec![1u8];
        let mut v = entity;
        loop {
            let x = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                b.push(x);
                break;
            }
            b.push(x | 0x80);
        }
        b.extend_from_slice(&0f32.to_le_bytes());
        b.extend_from_slice(&[0, 0]);
        b
    };
    let chat = |p: &mut Player, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(8);
        body.extend_from_slice(b"Frappeur");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        p.send(9, &body);
    };
    // (« b » est arrivé quand ses chunks vides, qui effacent le terrain de « a », arrivent)
    let changed = |p: &mut Player| {
        p.pump();
        p.games.iter().any(|(id, b)| {
            *id == 58 && b.len() < 130 && b.windows(5).any(|w| w == [97, 8, 0, 8, 0])
        })
    };

    // Il frappe, et le transfert est demandé pendant le geste : il ne part pas tant que le
    // bras bouge (un geste tous les dixièmes de seconde, pendant une seconde)
    p.send(44, &swing);
    chat(&mut p, "go");
    let mut last = Instant::now();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(100));
        assert!(!changed(&mut p), "transfert parti en plein geste");
        p.send(44, &swing);
        last = Instant::now();
    }
    // Bras au repos : il part, pas avant 0,3 s environ, et bien avant la limite de 3 s
    let deadline = Instant::now() + Duration::from_secs(20);
    while !changed(&mut p) {
        assert!(Instant::now() < deadline, "pas de transfert après le geste");
        std::thread::sleep(Duration::from_millis(2));
    }
    let waited = last.elapsed();
    assert!(
        waited >= Duration::from_millis(250) && waited < Duration::from_millis(2500),
        "transfert {:?} après le dernier geste",
        waited
    );
    p.wait_text("Bienvenue sur B, Frappeur");

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    for (stop, handle) in [(stop_a, handle_a), (stop_b, handle_b)] {
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Plugin du test de ping : répond au chat par le ping que le serveur a mesuré.
const PLUGIN_PING: &str = r#"
local P = {}
function P:onPlayerChat(event)
  local p = event:getPlayer()
  event:cancel()
  p:sendMessage("ping=" .. tostring(p:getPing()))
end
server.registerEvents(P)
"#;

/// `joueur:getPing()` derrière le proxy : la sonde du serveur (NetworkStackLatency) traverse
/// le proxy jusqu'au jeu, et sa réponse revient par le même chemin. Le ping lu par le plugin
/// est donc celui du joueur (ici, 150 ms de réponse), pas celui de la liaison proxy-serveur.
#[test]
fn the_ping_is_measured_up_to_the_player_through_the_proxy() {
    let root = std::env::temp_dir().join(format!("basalt-proxy-ping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir_a = root.join("a");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(dir_a.join("proxy-secret.key"), SECRET).unwrap();
    write_plugin(&dir_a, "test", PLUGIN_PING);
    let stop_a = Arc::new(AtomicBool::new(false));
    let (link_a, handle_a) = start_backend(&dir_a, stop_a.clone());
    let secret_file = root.join("proxy-secret.key");
    std::fs::write(&secret_file, SECRET).unwrap();
    let cfg = ProxyConfig {
        ip: "127.0.0.1".into(),
        port: 0,
        udp_port: 0,
        public_ip: String::new(),
        threads: 1,
        motd: "Serveur de test".into(),
        max_players: 20,
        xbox_auth: false,
        secret_file: secret_file.to_string_lossy().into_owned(),
        proxy_id: 0,
        max_per_ip: 10,
        joins_per_ip: 10,
        servers: vec![Backend {
            name: "a".into(),
            address: link_a.to_string(),
            aliases: vec![],
        }],
        default: "a".into(),
        fallback: "a".into(),
        white_list: false,
        white_list_file: root.join("white-list.txt").to_string_lossy().into_owned(),
        ops_file: root.join("ops.txt").to_string_lossy().into_owned(),
    };
    let stop_p = Arc::new(AtomicBool::new(false));
    let (ptx, prx) = mpsc::channel();
    let (_console, crx) = mpsc::channel::<String>();
    let stop_p2 = stop_p.clone();
    let handle_p = std::thread::spawn(move || {
        let mut proxy = Proxy::start(cfg).unwrap();
        ptx.send(proxy.signal_addr().unwrap()).unwrap();
        proxy.run_until(&stop_p2, &crx);
    });
    let signal = prx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(1500));

    let mut p = Player {
        link: NetherLink::connect(signal, 4545).unwrap(),
        games: Default::default(),
        compressed: false,
    };
    p.send(0xc1, &2225i32.to_be_bytes());
    p.wait_for(0x8f, "réglages réseau");
    p.compressed = true;
    p.send(1, &login_body("Pingueur"));
    p.wait_for(2, "login accepté");
    p.wait_for(6, "packs");
    p.send(8, &[3, 0, 0]);
    p.wait_for(7, "pile de packs");
    p.send(8, &[4, 0, 0]);
    p.wait_for(11, "StartGame");
    p.send(69, &[6, 16]);
    p.wait_spawn("apparition sur a");
    p.send(113, &[2]);

    // La sonde arrive par le proxy ; le « jeu » met 150 ms à répondre
    let (mut probe, _) = p.wait_for(115, "sonde de ping");
    assert_eq!(probe.len(), 9, "sonde mal formée");
    assert_eq!(probe[8], 1, "la sonde doit demander une réponse");
    std::thread::sleep(Duration::from_millis(150));
    probe[8] = 0;
    p.send(115, &probe);
    std::thread::sleep(Duration::from_millis(200));
    let text = "ping?";
    let mut body = vec![0u8, 1, 1];
    body.push(8);
    body.extend_from_slice(b"Pingueur");
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    p.send(9, &body);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ms = None;
    while Instant::now() < deadline && ms.is_none() {
        let (body, _) = p.wait_for(9, "réponse du plugin");
        let s = String::from_utf8_lossy(&body).into_owned();
        if let Some(i) = s.find("ping=") {
            ms = Some(
                s[i + 5..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect::<String>(),
            );
        }
    }
    let ms: u32 = ms
        .expect("le plugin n'a pas répondu")
        .parse()
        .expect("getPing ne donne pas de mesure derrière le proxy");
    assert!(
        (150..1500).contains(&ms),
        "ping mesuré improbable : {} ms",
        ms
    );

    stop_p.store(true, Ordering::Relaxed);
    handle_p.join().unwrap();
    stop_a.store(true, Ordering::Relaxed);
    handle_a.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}
