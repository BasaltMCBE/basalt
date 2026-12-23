//! Tests de bout en bout : un faux client parle au serveur par le transport de test (TCP,
//! cette machine seulement) : état du serveur, réglages réseau, login, jeu, plugins Lua.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use basalt::bedrock::{read_varu32, write_varu32};
use basalt::config::Config;
use basalt::lua::PluginManager;
use basalt::server::Server;
use basalt::transport::LocalClient;

const PLUGIN: &str = r#"
local Test = {}
function Test:onPlayerLogin(event)
  local p = event:getPlayer()
  if p:getName() == "Banni" then
    event:setKickMessage("Tu es banni, " .. p:getName())
    event:cancel()
  end
end
function Test:onPlayerJoin(event) server.setMotd("Bienvenue " .. event:getPlayer()) end
server.registerEvents(Test)
server.getScheduler():scheduleDelayedTask(function() server.setMotd("Motd Lua") end, 1)
"#;

fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            out.push(T[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            out.push(T[n as usize & 63] as char);
        }
    }
    out
}

struct Client {
    sock: LocalClient,
    inbox: std::collections::VecDeque<Vec<u8>>,
    games: std::collections::VecDeque<(u32, Vec<u8>)>,
}

impl Client {
    fn new(server: SocketAddr) -> Client {
        Client {
            sock: LocalClient::connect(server).unwrap(),
            inbox: Default::default(),
            games: Default::default(),
        }
    }

    /// État du serveur (nom, version, joueurs), comme la liste des serveurs le lirait.
    fn ping(&mut self) -> String {
        self.sock.send(&[0x01]).unwrap();
        loop {
            let m = self
                .sock
                .recv(Duration::from_secs(3))
                .expect("liaison perdue")
                .expect("le serveur ne répond plus");
            if m.first() == Some(&0x1c) {
                return String::from_utf8(m[1..].to_vec()).unwrap();
            }
            // Un lot du jeu arrivé entre-temps : gardé pour la suite
            self.inbox.push_back(m);
        }
    }

    /// La liaison est établie dès la connexion : rien à négocier.
    fn handshake(&mut self) {}

    fn send(&mut self, payload: &[u8]) {
        // (une liaison déjà fermée par le serveur : l'erreur se verra à la lecture)
        let _ = self.sock.send(payload);
    }

    /// Attend le prochain lot du serveur.
    fn recv(&mut self) -> Vec<u8> {
        if let Some(p) = self.inbox.pop_front() {
            return p;
        }
        self.sock
            .recv(Duration::from_secs(3))
            .expect("liaison perdue")
            .expect("pas de réponse du serveur")
    }

    fn game(&mut self, id: u32, body: &[u8], header: Option<u8>) {
        let mut inner = Vec::new();
        write_varu32(&mut inner, id);
        inner.extend_from_slice(body);
        let mut batch = Vec::new();
        write_varu32(&mut batch, inner.len() as u32);
        batch.extend_from_slice(&inner);
        let mut p = vec![0xfe];
        match header {
            None => p.extend_from_slice(&batch),
            Some(0xff) => {
                p.push(0xff);
                p.extend_from_slice(&batch);
            }
            Some(_) => {
                // « Compression » zlib en blocs stockés
                p.push(0x00);
                let n = batch.chunks(60000).count();
                for (i, c) in batch.chunks(60000).enumerate() {
                    p.push(if i + 1 == n { 1 } else { 0 });
                    p.extend_from_slice(&(c.len() as u16).to_le_bytes());
                    p.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
                    p.extend_from_slice(c);
                }
            }
        }
        self.send(&p);
    }

    /// Lit un paquet de jeu : (identifiant, corps). Un lot peut en contenir plusieurs.
    /// Comme `recv_game`, en ignorant les paquets d'état initial du joueur (vie, inventaire…).
    fn recv_after_state(&mut self) -> (u32, Vec<u8>) {
        loop {
            let (id, body) = self.recv_game(true);
            if !basalt::bedrock::EXTRA_IDS.contains(&id) {
                return (id, body);
            }
        }
    }

    /// Prochain paquet de jeu, ou rien si le serveur se tait pendant `wait`.
    fn poll_game(&mut self, wait: Duration) -> Option<(u32, Vec<u8>)> {
        loop {
            if let Some(p) = self.games.pop_front() {
                return Some(p);
            }
            if let Some(p) = self.inbox.pop_front() {
                self.unpack(&p, true);
                continue;
            }
            match self.sock.recv(wait) {
                Ok(Some(d)) => self.unpack(&d, true),
                _ => return None,
            }
        }
    }

    fn recv_game(&mut self, header: bool) -> (u32, Vec<u8>) {
        loop {
            if let Some(p) = self.games.pop_front() {
                return p;
            }
            let r = self.recv();
            self.unpack(&r, header);
        }
    }

    fn unpack(&mut self, r: &[u8], header: bool) {
        assert_eq!(r[0], 0xfe);
        let mut pos = 1;
        let inflated;
        let mut r = r;
        if header {
            match r[1] {
                0xff => pos = 2,
                // Lot compressé par le serveur (« zlib », algorithme 0)
                0x00 => {
                    inflated = basalt::inflate::inflate(&r[2..], 8 << 20)
                        .expect("lot compressé illisible");
                    r = &inflated;
                    pos = 0;
                }
                other => panic!("marqueur de compression inattendu : {:#x}", other),
            }
        }
        while pos < r.len() {
            let len = read_varu32(r, &mut pos).unwrap() as usize;
            let end = pos + len;
            let id = read_varu32(r, &mut pos).unwrap();
            self.games.push_back((id, r[pos..end].to_vec()));
            pos = end;
        }
    }

    /// Ramasse tous les paquets de jeu jusqu'à ce que le serveur se taise pendant `quiet`.
    fn drain_games(&mut self, quiet: Duration) -> Vec<(u32, Vec<u8>)> {
        while let Ok(Some(d)) = self.sock.recv(quiet) {
            self.inbox.push_back(d);
        }
        while let Some(p) = self.inbox.pop_front() {
            self.unpack(&p, true);
        }
        self.games.drain(..).collect()
    }

    /// Attend le prochain paquet de jeu ayant cet identifiant.
    fn wait_for(&mut self, id: u32) -> Vec<u8> {
        for _ in 0..2000 {
            let (got, body) = self.recv_game(true);
            if got == id {
                return body;
            }
        }
        panic!("paquet {} jamais reçu", id);
    }

    /// Paquet de déplacement du joueur vers (x, z), au niveau du sol.
    fn walk_to(&mut self, x: f32, z: f32) {
        let mut b = vec![0u8; 8];
        for v in [x, -58.38f32, z] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize(48, 0);
        self.game(144, &b, Some(0xff));
    }

    /// Paquet de déplacement du joueur vers (x, z), les yeux à la hauteur `y`.
    fn move_to(&mut self, x: f32, y: f32, z: f32) {
        let mut b = vec![0u8; 8];
        for v in [x, y, z] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize(48, 0);
        self.game(144, &b, Some(0xff));
    }

    /// Connexion complète jusqu'à l'apparition dans le monde (sans authentification).
    fn join(addr: SocketAddr, name: &str) -> Client {
        Self::join_with(addr, name, 2225, false)
    }

    /// Idem, avec le jeu d'une autre version (numéro de protocole), et un vrai skin si demandé.
    fn join_with(addr: SocketAddr, name: &str, protocol: i32, skinned: bool) -> Client {
        let mut c = Client::new(addr);
        c.handshake();
        c.game(0xc1, &protocol.to_be_bytes(), None);
        assert_eq!(c.recv_game(false).0, 0x8f);
        if skinned {
            c.login_skinned(protocol, name);
        } else {
            c.login(protocol, name, false);
        }
        c.wait_for(6);
        c.game(8, &[3, 0, 0], Some(0xff));
        c.wait_for(7);
        c.game(8, &[4, 0, 0], Some(0xff));
        c.wait_for(11);
        c.game(69, &[8, 16], Some(0xff));
        loop {
            if c.wait_for(2) == [0, 0, 0, 3] {
                break;
            }
        }
        c.game(113, &[2], Some(0xff));
        c
    }

    fn login(&mut self, protocol: i32, name: &str, compressed: bool) {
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
        let skin = "A".repeat(6000); // force la fragmentation
        let client = format!(
            "e30.{}.sig",
            b64(format!(
                r#"{{"GameVersion":"1.26.40","LanguageCode":"fr_FR","SkinData":"{}"}}"#,
                skin
            )
            .as_bytes())
        );
        self.login_raw(protocol, &chain, &client, compressed);
    }

    /// Login avec un skin que le serveur accepte (image 64×64, forme ordinaire).
    fn login_skinned(&mut self, protocol: i32, name: &str) {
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
        let patch = b64(br#"{"geometry":{"default":"geometry.humanoid.custom"}}"#);
        let client = format!(
            "e30.{}.sig",
            b64(format!(
                r#"{{"GameVersion":"1.26.70","LanguageCode":"fr_FR","SkinId":"essai.skin","SkinResourcePatch":"{}","SkinImageWidth":64,"SkinImageHeight":64,"SkinData":"{}","SkinGeometryData":"","SkinGeometryDataEngineVersion":"","SkinAnimationData":"","CapeData":""}}"#,
                patch,
                b64(&[0x77u8; 64 * 64 * 4])
            )
            .as_bytes())
        );
        self.login_raw(protocol, &chain, &client, false);
    }

    /// Envoie un login avec un JSON d'authentification et des données client fournis.
    fn login_raw(&mut self, protocol: i32, chain: &str, client: &str, compressed: bool) {
        let mut data = Vec::new();
        data.extend_from_slice(&(chain.len() as u32).to_le_bytes());
        data.extend_from_slice(chain.as_bytes());
        data.extend_from_slice(&(client.len() as u32).to_le_bytes());
        data.extend_from_slice(client.as_bytes());
        let mut body = protocol.to_be_bytes().to_vec();
        write_varu32(&mut body, data.len() as u32);
        body.extend_from_slice(&data);
        self.game(0x01, &body, Some(if compressed { 0 } else { 0xff }));
    }

    /// Attend que le serveur ferme la liaison.
    fn expect_closed(&mut self) {
        for _ in 0..5000 {
            match self.sock.recv(Duration::from_secs(3)) {
                Err(_) => return,
                Ok(Some(_)) => {}
                Ok(None) => break,
            }
        }
        panic!("le serveur n'a pas fermé la session");
    }

    fn expect_disconnect(&mut self) -> String {
        let (id, b) = self.recv_game(true);
        assert_eq!(id, 0x05, "paquet Disconnect attendu");
        let mut pos = 2;
        let len = read_varu32(&b, &mut pos).unwrap() as usize;
        String::from_utf8(b[pos..pos + len].to_vec()).unwrap()
    }
}

/// Dépose un plugin dans le dossier des plugins de test : `<nom>/plugin.yml` et
/// `<nom>/src/main.lua`.
fn write_plugin(dir: &std::path::Path, name: &str, code: &str) -> std::io::Result<()> {
    let root = dir.join(name);
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::write(
        root.join("plugin.yml"),
        format!("name: {}\nversion: 1.0.0\nmain: main.lua\napi: 1\n", name),
    )?;
    std::fs::write(root.join("src").join("main.lua"), code)
}

fn start(dir: &PathBuf) -> (SocketAddr, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    start_with(dir, 50)
}

fn start_with(
    dir: &PathBuf,
    max_per_ip: usize,
) -> (SocketAddr, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    start_opts(dir, max_per_ip, false)
}

#[allow(clippy::ptr_arg)]
fn start_opts(
    dir: &PathBuf,
    max_per_ip: usize,
    xbox_auth: bool,
) -> (SocketAddr, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let (tx, rx) = mpsc::channel();
    let dir = dir.clone();
    let handle = std::thread::spawn(move || {
        let mut cfg = Config::default();
        // (tous les serveurs des tests partagent un même programme : sa mémoire ne dit rien d'un seul)
        cfg.max_memory_mb = 0;
        // Les joueurs arrivent pile au point d'apparition (règle spawnRadius, 10 par défaut) :
        // les tests visent des blocs et des positions relevés depuis ce point
        cfg.rules
            .set("spawnRadius", basalt::utils::gamerules::RuleValue::Int(0));
        cfg.ip = "127.0.0.1".into();
        cfg.port = 0;
        cfg.plugins_dir = dir.to_string_lossy().into_owned();
        cfg.plugin_data_dir = dir.join("plugin_data").to_string_lossy().into_owned();
        cfg.world_dir = dir.join("world").to_string_lossy().into_owned();
        cfg.root = dir.to_path_buf();
        // Les tests activent la liste blanche en déposant ce fichier témoin
        cfg.white_list = dir.join("liste-blanche-active").exists();
        // Pas d'animaux (leurs paquets gêneraient les tests), sauf fichier témoin
        cfg.spawn_animals = dir.join("animaux").exists();
        cfg.spawn_monsters = dir.join("monstres").exists();
        cfg.api_test = dir.join("api").exists();
        // RCON et Query : « port-rcon port-query mot-de-passe » dans ce fichier témoin
        if let Ok(text) = std::fs::read_to_string(dir.join("rcon-query")) {
            let parts: Vec<&str> = text.split_whitespace().collect();
            cfg.rcon_bind = "127.0.0.1".into();
            cfg.rcon_port = parts[0].parse().unwrap();
            cfg.query_enabled = true;
            cfg.query_port = parts[1].parse().unwrap();
            cfg.rcon_password = parts[2].into();
        }
        // Déplacements libres (grands pas d'un coup), sur fichier témoin
        cfg.movement_check = !dir.join("deplacements-libres").exists();
        // Jeu figé repéré en 2 secondes au lieu d'une minute, sur fichier témoin
        if dir.join("gel-court").exists() {
            cfg.freeze_after = Duration::from_secs(2);
        }
        cfg.view_distance = 3;
        cfg.max_per_ip = max_per_ip;
        cfg.xbox_auth = xbox_auth;
        cfg.nethernet_udp_port = 0;
        cfg.test_transport = true;
        cfg.http_signaling = false;
        cfg.gamemode = "Creative".into();
        // Terrain plat : les tests marchent sur le sol à y = -60 (sauf fichier témoin)
        cfg.level_type = if let Ok(kind) = std::fs::read_to_string(dir.join("terrain-type")) {
            kind.trim().to_string()
        } else if dir.join("terrain-normal").exists() {
            "vanilla".into()
        } else {
            "flat".into()
        };
        cfg.level_seed = "42".into();
        cfg.debug = std::env::var("BASALT_TEST_DEBUG").is_ok();
        cfg.auth_keys_file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/auth/keys.json").into();
        let mut server = Server::new(cfg).unwrap();
        tx.send(server.local_addr().unwrap()).unwrap();
        let (_ctx, crx) = mpsc::channel::<String>();
        server.run(&stop2, &crx);
    });
    (rx.recv().unwrap(), stop, handle)
}

#[test]
fn full_connection_flow() {
    let dir = std::env::temp_dir().join(format!("basalt-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(&dir, "test", PLUGIN).unwrap();
    let lua = PluginManager::new(&dir).available();
    let (addr, stop, handle) = start(&dir);
    // Le serveur charge ses données (objets, recettes) avant son premier tick
    std::thread::sleep(Duration::from_millis(1500));

    // 1. Le serveur répond aux pings (liste des serveurs)
    let mut c = Client::new(addr);
    let pong = c.ping();
    assert!(pong.starts_with("MCPE;"), "{}", pong);
    assert!(pong.contains(";2225;1.26.65;0;20;"), "{}", pong);
    if lua {
        assert!(
            pong.contains("Motd Lua"),
            "la minuterie Lua n'a pas changé le nom : {}",
            pong
        );
    }

    // 2. Mauvaise version du jeu : statut « client trop ancien »
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &100i32.to_be_bytes(), None);
    let (id, body) = c.recv_game(false);
    assert_eq!((id, body), (0x02, vec![0, 0, 0, 1]));

    // 3. Connexion normale, login non compressé et fragmenté
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    let (id, body) = c.recv_game(false);
    assert_eq!(id, 0x8f, "NetworkSettings attendu");
    assert_eq!(body.len(), 10);
    c.login(2225, "Steve", false);
    assert_eq!(
        c.recv_game(true),
        (2, vec![0, 0, 0, 0]),
        "PlayStatus LoginSuccess attendu"
    );
    assert_eq!(c.recv_game(true).0, 6, "ResourcePacksInfo attendu");
    c.game(8, &[3, 0, 0], Some(0xff));
    assert_eq!(c.recv_game(true).0, 7, "ResourcePackStack attendu");
    c.game(8, &[4, 0, 0], Some(0xff));
    let (id, jigsaw) = c.recv_game(true);
    assert_eq!(id, 313, "JigsawStructureData attendu avant StartGame");
    assert!(
        jigsaw.windows(7).any(|w| w == b"jigsaws"),
        "listes de règles attendues"
    );
    assert_eq!(
        c.recv_game(true),
        (337, vec![0, 0, 0, 0]),
        "VoxelShapes attendu avant StartGame"
    );
    let (id, start) = c.recv_game(true);
    assert_eq!(id, 11, "StartGame attendu");
    assert!(start.len() > 150, "StartGame trop court : {}", start.len());
    assert_eq!(c.recv_game(true).0, 162);
    c.wait_for(122); // liste volumineuse : elle arrive en plusieurs morceaux

    // 4. Demande de terrain : rayon, zone publiée, chunks, puis apparition
    c.game(69, &[40, 16], Some(0xff)); // rayon demandé : 20 (zigzag), le serveur plafonne à 3
    assert_eq!(c.recv_after_state(), (70, vec![6]));
    assert_eq!(c.recv_game(true).0, 121);
    let mut chunks = 0;
    let mut listed = 0;
    let mut first_chunk_len = 0;
    loop {
        // Ce client de test ne remet pas les messages dans l'ordre : les listes volumineuses
        // (recettes, créatif), découpées en morceaux, peuvent se terminer au milieu des chunks.
        let (id, body) = c.recv_after_state();
        if id == 58 {
            if chunks == 0 {
                // premier chunk : (0, 0), dimension 0, toute la hauteur (24 sous-chunks, ceux
                // d'air vides), sans cache
                // (la suite de l'en-tête dépend de la variante en cours de mise au point avec le vrai jeu)
                assert_eq!(&body[..4], &[0, 0, 0, 24]);
                first_chunk_len = body.len();
            }
            chunks += 1;
        } else if id == 121 {
            // La zone servie, annoncée avec les chunks qui viennent de partir (comme le
            // serveur officiel) : centre (0, -59, 0), 64 blocs, puis leur nombre
            assert_eq!(&body[..4], &[0, 117, 0, 64]);
            listed += u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
        } else {
            assert_eq!(
                listed, 29,
                "tous les chunks envoyés sont annoncés dans la zone servie"
            );
            assert_eq!(
                (id, body),
                (2, vec![0, 0, 0, 3]),
                "PlayStatus PlayerSpawn attendu"
            );
            break;
        }
    }
    assert_eq!(chunks, 29, "nombre de chunks dans un rayon de 3");
    c.game(113, &[2], Some(0xff));
    std::thread::sleep(Duration::from_millis(200));
    if lua {
        assert!(
            c.ping().contains("Bienvenue Steve"),
            "événement join non reçu par le plugin"
        );
    }
    assert!(c.ping().contains(";1;20;"), "le joueur devrait être compté");

    // 4 bis. Le joueur marche jusqu'au chunk (2, 0) : le terrain manquant suit
    let mut x = 0.5f32;
    while x < 40.5 {
        x += 0.5;
        c.walk_to(x, 0.5);
    }
    let inside = |cx: i32, x: i32, z: i32| (x - cx) * (x - cx) + z * z <= 9;
    let (mut at_least, mut at_most) = (0, 0);
    for x in -10..10 {
        for z in -10..10 {
            if inside(2, x, z) && !inside(0, x, z) {
                at_least += 1;
            }
            if (inside(2, x, z) || inside(1, x, z)) && !inside(0, x, z) {
                at_most += 1;
            }
        }
    }
    // Positions aberrantes ignorées, et aucun chunk renvoyé sans changement de chunk
    c.walk_to(f32::NAN, 0.5);
    c.walk_to(1.0e12, 0.5);
    c.walk_to(41.0, 3.0);
    // (sous forte charge, le serveur peut réémettre un datagramme que ce faux client n'a pas
    // acquitté à temps, et ce client ne filtre pas les doublons : les zones sont comptées
    // une fois chacune)
    let (mut zones, mut chunk_set) = (
        std::collections::HashSet::new(),
        std::collections::HashSet::new(),
    );
    let mut listed = std::collections::HashSet::new();
    for (id, body) in c.drain_games(Duration::from_millis(500)) {
        match id {
            121 => {
                // centre (x, y, z), rayon (64 blocs), nombre de chunks annoncés, puis leurs x et z
                let mut pos = 0;
                let x = basalt::bedrock::read_vari32(&body, &mut pos);
                pos += 3;
                let count =
                    u32::from_le_bytes([body[pos], body[pos + 1], body[pos + 2], body[pos + 3]]);
                pos += 4;
                for _ in 0..count {
                    let cx = basalt::bedrock::read_vari32(&body, &mut pos);
                    let cz = basalt::bedrock::read_vari32(&body, &mut pos);
                    listed.insert((cx, cz));
                }
                zones.insert(x);
            }
            58 => {
                // x et z : entiers variables en tête du paquet
                let mut pos = 0;
                let x = basalt::bedrock::read_vari32(&body, &mut pos);
                let z = basalt::bedrock::read_vari32(&body, &mut pos);
                chunk_set.insert((x, z));
            }
            // Le reste (listes volumineuses qui finissent d'arriver, message d'arrivée, mise à
            // jour régulière de la vie…) ne concerne pas le terrain
            _ => {}
        }
    }
    // La zone servie suit la position exacte du joueur (comme le serveur officiel), et chaque
    // chunk envoyé y est annoncé
    assert!(
        zones.contains(&Some(41)),
        "la zone suit le joueur jusqu'à son arrivée : {:?}",
        zones
    );
    assert_eq!(listed, chunk_set, "les chunks annoncés sont ceux envoyés");
    let chunks = chunk_set.len();
    assert!(
        chunks >= at_least && chunks <= at_most,
        "{} chunks reçus, attendu entre {} et {}",
        chunks,
        at_least,
        at_most
    );

    // 5. Même pseudo une seconde fois : refusé
    let mut d = Client::new(addr);
    d.handshake();
    d.game(0xc1, &2225i32.to_be_bytes(), None);
    d.recv_game(false);
    d.login(2225, "steve", false);
    assert_eq!(d.expect_disconnect(), "Un joueur porte déjà ce pseudo.");

    // 5 bis. Versions d'avant la 1.26.60 : refusées (« jeu trop ancien »)
    for proto in [2168i32, 2193] {
        let mut v = Client::new(addr);
        v.handshake();
        v.game(0xc1, &proto.to_be_bytes(), None);
        assert_eq!(
            v.recv_game(false),
            (2, 1i32.to_be_bytes().to_vec()),
            "protocole {}",
            proto
        );
    }
    // Autres versions : la suite de paquets s'adapte au protocole du client
    for (proto, jigsaw, chunk_flag) in [(2259i32, true, true)] {
        let mut v = Client::new(addr);
        v.handshake();
        v.game(0xc1, &proto.to_be_bytes(), None);
        let (id, body) = v.recv_game(false);
        // le profil SCTP n'existe qu'à partir de la préversion 1.26.70
        assert_eq!(
            (id, body.len()),
            (0x8f, if proto >= 2251 { 11 } else { 10 })
        );
        v.login(proto, &format!("Joueur{}", proto), false);
        assert_eq!(v.recv_game(true).0, 2);
        assert_eq!(v.recv_game(true).0, 6);
        v.game(8, &[3, 0, 0], Some(0xff));
        assert_eq!(v.recv_game(true).0, 7);
        v.game(8, &[4, 0, 0], Some(0xff));
        let (mut id, mut body) = v.recv_game(true);
        assert_eq!(
            id == 313,
            jigsaw,
            "JigsawStructureData pour le protocole {}",
            proto
        );
        if jigsaw {
            let next = v.recv_game(true);
            id = next.0;
            body = next.1;
        }
        if id == 337 {
            let next = v.recv_game(true);
            id = next.0;
            body = next.1;
        }
        assert_eq!(id, 11);
        // la version de migration de l'éditeur ajoute un octet à partir de 1.26.60
        assert_eq!(
            body.len(),
            start.len() - if proto >= 2216 { 0 } else { 1 },
            "protocole {}",
            proto
        );
        assert_eq!(v.recv_game(true).0, 162);
        assert_eq!(v.recv_game(true).0, 122);
        v.game(69, &[4, 16], Some(0xff));
        assert_eq!(v.recv_after_state(), (70, vec![4]));
        assert_eq!(v.recv_game(true).0, 121);
        let (id, chunk) = v.recv_game(true);
        assert_eq!(id, 58);
        // Les versions récentes ajoutent des octets à l'en-tête (variante en cours de mise au point)
        if chunk_flag {
            assert_eq!(chunk.len(), first_chunk_len, "protocole {}", proto);
        } else {
            assert!(chunk.len() < first_chunk_len, "protocole {}", proto);
        }
    }

    // 6. Login compressé + refus décidé par le plugin Lua
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    c.recv_game(false);
    c.login(2225, "Banni", true);
    if lua {
        assert_eq!(c.expect_disconnect(), "Tu es banni, Banni");
    } else {
        assert_eq!(c.recv_game(true).0, 2);
    }

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn garbage_datagrams_do_not_crash() {
    let dir = std::env::temp_dir().join(format!("basalt-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut c = Client::new(addr);
    c.handshake();
    let mut x = 0x1234_5678u32;
    for i in 0..20000 {
        let len = 1 + (i % 90);
        let mut d: Vec<u8> = (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 8) as u8
            })
            .collect();
        // Tantôt un message bien formé au contenu absurde (parfois marqué comme un lot du
        // jeu), tantôt des octets bruts qui brouillent jusqu'au découpage des messages
        match i % 4 {
            0 => {
                d[0] = 0xfe;
                c.send(&d);
            }
            1 => c.send(&d),
            _ => {
                let _ = c.sock.send_raw(&d);
            }
        }
        if i % 200 == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    // Messages illisibles : la session fautive est fermée…
    c.expect_closed();
    // …et le serveur répond toujours aux autres
    let mut fresh = Client::new(addr);
    assert!(fresh.ping().starts_with("MCPE;"));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Flux DEFLATE minuscule qui se décompresse en `1 + 258 * matches` octets nuls.
fn deflate_bomb(matches: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut acc, mut n) = (0u32, 0u32);
    let mut put = |value: u32, bits: u32, msb_first: bool, out: &mut Vec<u8>| {
        for i in 0..bits {
            let bit = if msb_first {
                (value >> (bits - 1 - i)) & 1
            } else {
                (value >> i) & 1
            };
            acc |= bit << n;
            n += 1;
            if n == 8 {
                out.push(acc as u8);
                acc = 0;
                n = 0;
            }
        }
    };
    put(1, 1, false, &mut out); // dernier bloc
    put(1, 2, false, &mut out); // codes de Huffman fixes
    put(0x30, 8, true, &mut out); // littéral 0
    for _ in 0..matches {
        put(0xc5, 8, true, &mut out); // longueur 258
        put(0, 5, true, &mut out); // distance 1
    }
    put(0, 7, true, &mut out); // fin de bloc
    put(0, 7, false, &mut out); // remplissage
    out
}

#[test]
fn decompression_bomb_is_rejected() {
    // 13 Ko compressés -> 2 Mo : accepté seulement si la limite le permet
    let bomb = deflate_bomb(8000);
    assert!(bomb.len() < 14_000);
    assert_eq!(
        basalt::inflate::inflate(&bomb, 4 << 20).unwrap().len(),
        1 + 258 * 8000
    );
    assert!(basalt::inflate::inflate(&bomb, 1 << 20).is_err());

    let dir = std::env::temp_dir().join(format!("basalt-bomb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    c.recv_game(false);
    // 26 Ko compressés qui en vaudraient 4 Mo : au-delà de la limite d'un login
    let mut p = vec![0xfe, 0x00];
    p.extend_from_slice(&deflate_bomb(16000));
    let started = std::time::Instant::now();
    c.send(&p);
    c.expect_closed();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "le rejet doit être immédiat"
    );
    assert!(Client::new(addr).ping().starts_with("MCPE;"));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn packet_flood_closes_only_the_offender() {
    let dir = std::env::temp_dir().join(format!("basalt-flood-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut victim = Client::new(addr);
    victim.handshake();
    victim.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(victim.recv_game(false).0, 0x8f);

    let mut flooder = Client::new(addr);
    flooder.handshake();
    for i in 0..4000u32 {
        // Lots de jeu valides mais inutiles, en rafale
        flooder.game(0xc1, &i.to_be_bytes(), None);
    }
    flooder.expect_closed();
    // Laisse le serveur vider la rafale restante : ce faux client ne sait pas
    // réémettre un paquet perdu, contrairement à un vrai client.
    std::thread::sleep(Duration::from_millis(500));

    // Le joueur honnête poursuit sa connexion normalement
    victim.login(2225, "Honnete", false);
    assert_eq!(victim.recv_game(true), (2, vec![0, 0, 0, 0]));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn connections_per_ip_are_limited() {
    let dir = std::env::temp_dir().join(format!("basalt-ip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start_with(&dir, 2);
    let mut a = Client::new(addr);
    a.handshake();
    let mut b = Client::new(addr);
    b.handshake();
    // Les deux premières sont bien en place
    assert!(a.ping().starts_with("MCPE;") && b.ping().starts_with("MCPE;"));
    // Troisième connexion depuis la même adresse : fermée par le serveur
    let mut c = Client::new(addr);
    c.expect_closed();
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn xbox_authentication_flow() {
    let fixtures: std::collections::HashMap<&str, &str> = include_str!("auth/fixtures.txt")
        .lines()
        .filter_map(|l| l.find(' ').map(|i| (&l[..i], &l[i + 1..])))
        .collect();
    let dir = std::env::temp_dir().join(format!("basalt-auth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start_opts(&dir, 50, true);
    // Le client annonce « Imposteur » dans une ancienne chaîne auto-signée ; seul le jeton compte.
    let request = |token: &str| {
        let cert =
            format!(r#"{{"chain":["{}"]}}"#, fixtures["self_signed_chain"]).replace('"', "\\\"");
        format!(
            r#"{{"AuthenticationType":0,"Certificate":"{}","Token":"{}"}}"#,
            cert, token
        )
    };
    let connect = || {
        let mut c = Client::new(addr);
        c.handshake();
        c.game(0xc1, &2225i32.to_be_bytes(), None);
        c.recv_game(false);
        c
    };

    // Jeton valide : accepté, sous le pseudo certifié par le jeton
    let mut c = connect();
    c.login_raw(
        2225,
        &request(fixtures["token_valid"]),
        fixtures["client_valid"],
        false,
    );
    // Accepté : état « login réussi », puis les packs de ressources
    assert_eq!(
        c.recv_game(true),
        (2, vec![0, 0, 0, 0]),
        "login accepté attendu"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(c.ping().contains(";1;20;"));

    // Sans jeton (joueur non connecté à Xbox)
    let mut c = connect();
    c.login_raw(2225, &request(""), fixtures["client_valid"], false);
    assert_eq!(
        c.expect_disconnect(),
        "Connectez-vous à votre compte Xbox pour rejoindre ce serveur."
    );

    // Jeton falsifié, jeton expiré, données signées par une autre clé
    for (token, client) in [
        ("token_tampered", "client_valid"),
        ("token_expired", "client_valid"),
        ("token_other_signer", "client_valid"),
        ("token_valid", "client_other_key"),
    ] {
        let mut c = connect();
        c.login_raw(2225, &request(fixtures[token]), fixtures[client], false);
        assert_eq!(
            c.expect_disconnect(),
            "Échec de la vérification du compte Xbox.",
            "{} / {}",
            token,
            client
        );
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn players_see_each_other_without_packets_the_game_refuses() {
    let dir = std::env::temp_dir().join(format!("basalt-players-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);

    let mut alpha = Client::join(addr, "Alpha");
    let mut bravo = Client::join(addr, "Bravo");

    // Chacun voit apparaître l'autre, avec son nom
    let seen_by_alpha = alpha.wait_for(12);
    let seen_by_bravo = bravo.wait_for(12);
    assert!(seen_by_alpha.windows(5).any(|w| w == b"Bravo"));
    assert!(seen_by_bravo.windows(5).any(|w| w == b"Alpha"));
    let alpha_id = seen_by_bravo[16 + 1 + 5]; // après l'UUID et le nom : identifiant d'exécution

    // Alpha marche, puis fait un bond de 50 blocs. Bravo voit Alpha bouger par
    // MoveActorAbsolute (le paquet 19 en mode normal n'est pas connu pour ce protocole) ;
    // Alpha, lui, est replacé par une téléportation au format relevé (paquet 19).
    for step in 1..=4 {
        alpha.walk_to(0.5 + step as f32 * 0.5, 0.5);
        std::thread::sleep(Duration::from_millis(60));
    }
    alpha.walk_to(52.5, 0.5);
    let corrected = alpha.wait_for(19);
    assert_eq!(
        corrected[corrected.len() - 13..],
        [0x02, 0x00, 0x00, 0x01, 0x03, 0, 0, 0, 0x01, 0, 0, 0, 0][..],
        "téléportation au format du serveur officiel"
    );
    let x = f32::from_le_bytes([corrected[1], corrected[2], corrected[3], corrected[4]]);
    assert!(
        x < 10.0,
        "replacé à sa dernière position valide, pas à {}",
        x
    );
    std::thread::sleep(Duration::from_millis(200));

    // Alpha se déconnecte : il disparaît chez Bravo, qui n'a reçu aucun paquet 19 entre-temps
    alpha.send(&[0x15]);
    loop {
        let (id, body) = bravo.recv_game(true);
        assert_ne!(
            id, 19,
            "le paquet de déplacement ne doit pas être envoyé à un jeu 1.26.60+"
        );
        if id == 14 {
            assert_eq!(body, vec![alpha_id * 2], "identifiant d'Alpha (zigzag)");
            break;
        }
    }

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn whitelist_keeps_strangers_out() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-whitelist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("liste-blanche-active"), "").unwrap();
    std::fs::write(dir.join("white-list.txt"), "# joueurs invités\nAlice\n").unwrap();
    // Ancien emplacement des opérateurs : il doit être repris et déplacé à la racine
    std::fs::write(dir.join("world").join("ops.txt"), "bob\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(dir.join("ops.txt").exists() && !dir.join("world").join("ops.txt").exists());

    let refused = |name: &str| {
        let mut c = Client::new(addr);
        c.handshake();
        c.game(0xc1, &2225i32.to_be_bytes(), None);
        c.recv_game(false);
        c.login(2225, name, true);
        c.expect_disconnect()
    };
    // Un inconnu est refusé, quelle que soit la casse de son pseudo
    assert!(refused("Mallory").contains("liste blanche"));
    // Une inscrite et un opérateur entrent
    let _alice = Client::join(addr, "ALICE");
    let _bob = Client::join(addr, "Bob");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un opérateur bannit un joueur (expulsé aussitôt, refusé ensuite), puis une adresse ; un
/// plugin lit et lève les bannissements ; un bannissement temporaire est annoncé avec sa durée.
#[test]
fn banned_players_and_addresses_stay_out() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-bans-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "alex\n").unwrap();
    write_plugin(
        &dir,
        "moderation",
        r#"
server.command("etat", "lit les bannissements", function(args, joueur)
  local b = server.bans.get("steve")
  joueur:sendMessage("etat " .. tostring(server.bans.isBanned("Steve")) .. " " .. (b and b.reason or "-") .. " " .. tostring(b and b.expires ~= nil) .. " " .. #server.bans.list() .. " ip " .. joueur:getAddress())
end)
server.command("grace", "lève", function(args, joueur)
  server.bans.remove("steve")
  server.bans.removeIp("127.0.0.1")
end)
server.command("bannir", "bannit par plugin", function(args, joueur)
  server.getPlayer(args[1]):ban("par plugin", 600)
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let refused = |name: &str| {
        let mut c = Client::new(addr);
        c.handshake();
        c.game(0xc1, &2225i32.to_be_bytes(), None);
        c.recv_game(false);
        c.login(2225, name, true);
        c.expect_disconnect()
    };
    // (un joueur en jeu reçoit d'autres paquets avant celui de la déconnexion)
    let kicked_of = |c: &mut Client| {
        let b = c.wait_for(0x05);
        let mut pos = 2;
        let len = read_varu32(&b, &mut pos).unwrap() as usize;
        String::from_utf8(b[pos..pos + len].to_vec()).unwrap()
    };
    let mut alex = Client::join(addr, "Alex");
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut alex, "/ban Steve 2h triche au combat");
    let kicked = kicked_of(&mut steve);
    assert!(kicked.contains("banni"), "expulsé : {kicked}");
    assert!(kicked.contains("triche au combat"), "raison : {kicked}");
    assert!(
        kicked.contains("2h") || kicked.contains("1h"),
        "durée : {kicked}"
    );
    drop(steve);
    let again = refused("STEVE");
    assert!(again.contains("banni"), "refusé : {again}");
    command(&mut alex, "/etat");
    expect_text(&mut alex, "etat true triche au combat true 1 ip 127.0.0.1");
    let saved = std::fs::read_to_string(dir.join("banned-players.txt")).unwrap();
    assert!(saved.contains("steve|"), "{saved}");
    // Un plugin lève le bannissement : Steve revient
    command(&mut alex, "/grace");
    std::thread::sleep(Duration::from_millis(300));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(300));
    // Un plugin le bannit à son tour
    command(&mut alex, "/bannir Steve");
    let kicked = kicked_of(&mut steve);
    assert!(kicked.contains("par plugin"), "{kicked}");
    drop(steve);
    command(&mut alex, "/pardon steve");
    expect_text(&mut alex, "steve n'est plus banni");
    // Bannissement d'adresse : tout le monde depuis 127.0.0.1 (Alex compris) est dehors
    command(&mut alex, "/ban-ip 127.0.0.1 attaque");
    let kicked = kicked_of(&mut alex);
    assert!(kicked.contains("attaque"), "{kicked}");
    assert!(refused("Nouveau").contains("banni"));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let ips = std::fs::read_to_string(dir.join("banned-ips.txt")).unwrap();
    assert!(
        ips.contains("127.0.0.1|") && ips.contains("Forever"),
        "{ips}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les données d'un joueur vivent au niveau du serveur (`players/`), pas dans un monde ; un
/// fichier laissé dans le dossier du monde par une ancienne version est repris et déplacé.
#[test]
fn player_data_belongs_to_the_server_not_to_a_world() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-playerdata-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Ancienne disposition : world/players/steve.nbt
    let world = dir.join("world");
    let mut old = basalt::player::PlayerData::new("Steve", 1_700_000_000);
    old.display_name = "Ancien".to_string();
    old.save(&world).unwrap();
    let old_file = basalt::player::PlayerData::path(&world, "Steve");
    assert!(old_file.exists());

    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let steve = Client::join(addr, "Steve");
    let alex = Client::join(addr, "Alex");
    std::thread::sleep(Duration::from_millis(300));
    drop(steve);
    drop(alex);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();

    let new_file = basalt::player::PlayerData::path(&dir, "Steve");
    assert!(
        new_file.exists(),
        "repris dans players/ à côté de server.properties"
    );
    assert!(
        !old_file.exists() && !world.join("players").exists(),
        "l'ancien fichier est retiré du monde"
    );
    let kept = basalt::player::PlayerData::load(&dir, "Steve")
        .unwrap()
        .unwrap();
    assert_eq!(kept.display_name, "Ancien", "les données sont conservées");
    // Un nouveau joueur est enregistré directement au bon endroit
    assert!(basalt::player::PlayerData::path(&dir, "Alex").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Deux joueurs ouvrent le même coffre : ce que l'un y pose, l'autre le voit aussitôt.
#[test]
fn two_players_share_an_open_chest() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-shared-chest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let chest_content = |c: &mut Client| loop {
        let content = c.wait_for(49);
        if content[0] == 2 {
            break content;
        }
    };
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    command(&mut steve, "/setblock 1 -59 1 chest");
    steve.wait_for(21);
    command(&mut steve, "/give @s diamond 3");
    steve.wait_for(9);
    steve.wait_for(9);

    // Les deux l'ouvrent : aucun n'est refusé
    steve.game(30, &click, Some(0xff));
    assert_eq!(steve.wait_for(46), vec![2, 0, 0x02, 0x75, 0x02, 0x01]);
    chest_content(&mut steve);
    alex.game(30, &click, Some(0xff));
    assert_eq!(alex.wait_for(46), vec![2, 0, 0x02, 0x75, 0x02, 0x01]);
    let empty = chest_content(&mut alex);
    assert_eq!(empty[1], 27);

    // Steve y pose ses diamants : Alex reçoit le nouveau contenu sans rien demander
    let mut request = vec![1, 0x05, 1, 1, 1, 3];
    request.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&[7, 0, 5, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    let answer = steve.wait_for(148);
    assert_eq!(
        &answer[..4],
        &[1, 0, 0x05, 1],
        "demande acceptée : {:02x?}",
        answer
    );
    let seen = chest_content(&mut alex);
    assert!(
        seen.len() > empty.len(),
        "Alex doit voir les diamants de Steve"
    );

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un coffre que le jeu refuse d'ouvrir ne bloque pas le joueur : le serveur l'oublie au
/// refus (fermeture de la fenêtre -1), et sinon au clic suivant, pour que le coffre s'ouvre.
#[test]
fn a_refused_chest_does_not_lock_the_player_out() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-coffre-refuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    // (le même clic droit que le test du coffre, relevé avec le vrai jeu)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let opened = vec![2, 0, 0x02, 0x75, 0x02, 0x01];
    let mut steve = Client::join(addr, "Steve");
    let text = "/setblock 1 -59 1 chest";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    steve.wait_for(21);

    // Le jeu refuse l'écran : il ferme la fenêtre -1. Le clic suivant rouvre le coffre.
    steve.game(30, &click, Some(0xff));
    assert_eq!(steve.wait_for(46), opened);
    steve.game(47, &[0xff, 0, 0], Some(0xff));
    assert_eq!(steve.wait_for(47), vec![0xff, 0, 1]);
    steve.game(30, &click, Some(0xff));
    assert_eq!(
        steve.wait_for(46),
        opened,
        "le coffre se rouvre après un refus"
    );

    // Aucun signe du jeu cette fois : un clic une demi-seconde plus tard suffit à prouver
    // qu'il ne montre pas l'écran. Le serveur le ferme d'autorité, puis rouvre.
    std::thread::sleep(Duration::from_millis(900));
    steve.game(30, &click, Some(0xff));
    assert_eq!(steve.wait_for(47), vec![2, 0, 1]);
    assert_eq!(
        steve.wait_for(46),
        opened,
        "le coffre se rouvre après un écran resté ouvert"
    );

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un coffre s'ouvre, reçoit un objet, et le garde pour la prochaine ouverture.
#[test]
fn a_chest_opens_and_keeps_what_is_put_in_it() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-chest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit relevé avec le vrai jeu (1.26.65) ; bloc visé et position du joueur adaptés
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let close = |c: &mut Client| {
        c.game(47, &[2, 0, 0], Some(0xff));
        assert_eq!(c.wait_for(47), vec![2, 0, 0]);
    };

    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 chest");
    steve.wait_for(21);
    command(&mut steve, "/give @s diamond 3");
    steve.wait_for(9);
    steve.wait_for(9);

    // Ouverture : l'écran (fenêtre 2, type coffre, position), puis ses 27 emplacements vides
    steve.game(30, &click, Some(0xff));
    assert_eq!(steve.wait_for(46), vec![2, 0, 0x02, 0x75, 0x02, 0x01]);
    let empty = loop {
        let content = steve.wait_for(49);
        if content[0] == 2 {
            break content;
        }
    };
    assert_eq!(empty[1], 27);

    // Les 3 diamants passent de la barre (conteneur 28, case 0) au coffre (conteneur 7, case 5)
    let mut request = vec![1, 0x05, 1, 1, 1, 3];
    request.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&[7, 0, 5, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    let answer = steve.wait_for(148);
    assert_eq!(
        &answer[..4],
        &[1, 0, 0x05, 1],
        "demande acceptée : {:02x?}",
        answer
    );
    close(&mut steve);

    // Réouverture : le coffre n'est plus vide
    steve.game(30, &click, Some(0xff));
    steve.wait_for(46);
    let filled = loop {
        let content = steve.wait_for(49);
        if content[0] == 2 {
            break content;
        }
    };
    assert!(
        filled.len() > empty.len(),
        "le coffre doit contenir les diamants"
    );

    // Commandes propres au serveur, réservées aux opérateurs
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..20 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    command(&mut steve, "/status");
    expect_text(&mut steve, "ticks/s");
    expect_text(&mut steve, "Joueurs : §f1/");
    command(&mut steve, "/version");
    expect_text(&mut steve, &format!("Basalt {}", env!("CARGO_PKG_VERSION")));
    command(&mut steve, "/version PluginInconnu");
    expect_text(&mut steve, "Aucun plugin nommé « PluginInconnu »");
    // Mesures de temps : rien sans les avoir allumées, puis un résumé et un fichier de rapport
    command(&mut steve, "/timings on");
    expect_text(&mut steve, "Mesures allumées");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/timings report");
    expect_text(&mut steve, "Mesures sur");
    expect_text(&mut steve, "Rapport complet");
    // Le rapport est écrit en arrière-plan : on lui laisse quelques secondes
    let mut text = String::new();
    for _ in 0..100 {
        let reports: Vec<_> = std::fs::read_dir(dir.join("timings"))
            .map(|d| d.flatten().collect())
            .unwrap_or_default();
        if let Some(r) = reports.first() {
            assert_eq!(reports.len(), 1);
            text = std::fs::read_to_string(r.path()).unwrap_or_default();
            if text.contains("Tick complet") {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        text.contains("Tick complet")
            && text.contains("Réseau — lecture du transport de test")
            && text.contains("Tick — joueurs vus par les autres"),
        "{}",
        text
    );
    command(&mut steve, "/timings off");
    expect_text(&mut steve, "Mesures éteintes");

    // Reprendre plus que ce qu'il contient est refusé
    let mut request = vec![1, 0x07, 1, 1, 0, 9];
    request.extend_from_slice(&[7, 0, 5, 0, 0, 0, 0]);
    request.extend_from_slice(&[28, 0, 1, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    assert_eq!(&steve.wait_for(148)[..3], &[1, 1, 0x07]);

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_rewrites_death_messages_and_cancels_damage() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-degats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "regles",
        r#"
local Regles = {}
local bloque = true
function Regles:onEntityDamage(event)
  if bloque and event:getCause() == EntityDamageEvent.CAUSE_CUSTOM then event:cancel() end   -- les coups des plugins ne passent pas
end
server.command("libre", "laisse passer les coups", function(args, joueur)
  bloque = false
  if joueur then joueur:setGamemode(0) end   -- (en créatif, rien ne blesse)
end)
function Regles:onPlayerDeath(event)
  event:setDeathMessage("FIN DE " .. event:getPlayer():getName())
end
server.registerEvents(Regles)
server.command("fin", "tue le joueur", function(args, joueur)
  if joueur then joueur:setHealth(0) end
end)
server.command("frappe", "blesse le joueur", function(args, joueur)
  if joueur then
    joueur:damage(5)
    server.getScheduler():scheduleDelayedTask(function() joueur:sendMessage("vie " .. joueur:getHealth()) end, 6)
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..30 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let mut steve = Client::join(addr, "Steve");
    // Le coup du plugin est annulé par l'écouteur : la vie reste entière
    command(&mut steve, "/frappe");
    expect_text(&mut steve, "vie 20");
    // Sans écouteur qui l'annule, joueur:damage blesse vraiment
    command(&mut steve, "/libre");
    command(&mut steve, "/frappe");
    expect_text(&mut steve, "vie 15");
    // La mort, elle, a lieu, et son message est celui du plugin
    command(&mut steve, "/fin");
    expect_text(&mut steve, "FIN DE Steve");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancelled_move_sends_the_player_back_and_blocks_know_their_world() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-zone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    write_plugin(
        &dir,
        "zone",
        r#"
local Zone = {}
function Zone:onPlayerMove(event)
  local x = event:getTo()
  if x > 100 then
    event:cancel()
    local bloc = server.getWorld():getBlock(0, -61, 0)
    event:getPlayer():sendMessage("refus " .. bloc:getWorldName() .. " " .. bloc:getWorld():getName())
  end
end
server.registerEvents(Zone)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(200.5, 0.5);
    // Le serveur le renvoie d'où il venait (MovePlayer), et le bloc connaît son monde
    let mut seen = false;
    for _ in 0..30 {
        if String::from_utf8_lossy(&steve.wait_for(9)).contains("refus world world") {
            seen = true;
            break;
        }
    }
    assert!(seen, "message du plugin jamais reçu");
    // (le message part avant la téléportation, appliquée après l'écouteur)
    let back = steve.wait_for(0x13);
    let x = f32::from_le_bytes([back[1], back[2], back[3], back[4]]);
    assert!(x < 2.0, "renvoyé en x = {}", x);

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_inventory_opens_reports_clicks_and_gives_nothing() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "boutique",
        r#"
local menu = server.inventory("Boutique", 27)
menu:setItem(14, "minecraft:diamond", 2)
menu:setItem(1, "minecraft:emerald", 3)
menu:onClick(function(joueur, case, objet, quantite)
  joueur:sendMessage("clic " .. case .. " " .. tostring(objet) .. " " .. quantite)
end)
menu:onClose(function(joueur, contenu)
  joueur:sendMessage("ferme " .. tostring(contenu[14] and contenu[14].count))
end)
server.command("boutique", "ouvre la boutique", function(args, joueur)
  if joueur then menu:open(joueur) end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..20 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/boutique");
    // Un faux coffre apparaît chez lui, avec le titre de l'inventaire, puis l'écran s'ouvre
    let fake = steve.wait_for(21);
    let named = steve.wait_for(56);
    assert!(
        String::from_utf8_lossy(&named).contains("Boutique"),
        "le coffre porte le titre : {:02x?}",
        named
    );
    let opened = steve.wait_for(46);
    assert_eq!(&opened[..2], &[2, 0], "fenêtre 2, écran de coffre");
    let content = loop {
        let content = steve.wait_for(49);
        if content[0] == 2 {
            break content;
        }
    };
    assert_eq!(content[1], 27);
    // Prendre les diamants (conteneur 7, case 13) : refusé, et le clic est rapporté au plugin
    let mut request = vec![1, 0x05, 1, 0, 2];
    request.extend_from_slice(&[7, 0, 13, 0, 0, 0, 0]);
    request.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    assert_eq!(
        &steve.wait_for(148)[..3],
        &[1, 1, 0x05],
        "rien ne sort d'un inventaire verrouillé"
    );
    expect_text(&mut steve, "clic 14 minecraft:diamond 2");
    // Jeu modifié qui vise la case 1 par le numéro de l'entrée d'un four (conteneur 25), en
    // l'échangeant avec la case 2 de la barre :
    // refusé aussi (avant, l'émeraude sortait et restait dans l'inventaire : une copie)
    let mut request = vec![1, 0x07, 1, 0, 2];
    request.extend_from_slice(&[25, 0, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&[28, 0, 1, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    assert_eq!(
        &steve.wait_for(148)[..3],
        &[1, 1, 0x07],
        "rien ne sort d'un inventaire verrouillé, quel que soit le numéro de conteneur"
    );
    expect_text(&mut steve, "clic 1 minecraft:emerald 3");
    // Fermeture : le plugin est prévenu (les diamants y sont toujours), le vrai bloc reparaît
    steve.game(47, &[2, 0, 0], Some(0xff));
    expect_text(&mut steve, "ferme 2");
    command(&mut steve, "/boutique");
    let again = steve.wait_for(21);
    assert_eq!(
        again, fake,
        "le faux coffre revient à la même place à la réouverture"
    );
    assert_eq!(&steve.wait_for(46)[..2], &[2, 0]);

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vanilla_commands_work_like_in_the_game() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-vanilla-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..20 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };

    // Un simple joueur a les commandes de tout le monde, pas celles des opérateurs
    let mut guest = Client::join(addr, "Alex");
    command(&mut guest, "/gamemode creative");
    expect_text(&mut guest, "permission");
    command(&mut guest, "/list");
    expect_text(&mut guest, "joueurs en ligne");
    command(&mut guest, "/status");
    expect_text(&mut guest, "permission");

    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock ~ ~3 ~ glass");
    steve.wait_for(21);
    expect_text(&mut steve, "Bloc placé");
    command(&mut steve, "/fill ~ ~5 ~ ~1 ~6 ~1 minecraft:stone");
    expect_text(&mut steve, "8 blocs remplis");
    command(&mut steve, "/setblock ~ ~ ~ pas_un_bloc");
    expect_text(&mut steve, "inconnu : pas_un_bloc");
    command(&mut steve, "/time set night");
    assert_eq!(
        steve.wait_for(10),
        vec![0x90, 0xcb, 0x01],
        "13000 en entier zigzag"
    );
    expect_text(&mut steve, "Heure définie sur 13000");
    command(&mut steve, "/gamemode creative");
    steve.wait_for(62);
    expect_text(&mut steve, "Créatif");
    command(&mut steve, "/give @s diamond 3");
    expect_text(&mut steve, "Steve a reçu diamond * 3");
    command(&mut steve, "/give Personne diamond");
    expect_text(&mut steve, "Aucune cible");
    command(&mut steve, "/tell Alex \"bonjour\"");
    expect_text(&mut guest, "Steve vous chuchote : bonjour");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn easyedit_commands_typed_in_game_change_the_world() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-easyedit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let plugin = dir.join("EasyEdit");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("plugins")
        .join("EasyEdit");
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                copy_tree(&path, &to.join(entry.file_name()));
            } else {
                std::fs::copy(&path, to.join(entry.file_name())).unwrap();
            }
        }
    }
    copy_tree(&source, &plugin);
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(1500));

    // Le jeu envoie la commande tapée dans un paquet qui commence par son texte
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let text_of = |body: Vec<u8>| String::from_utf8_lossy(&body).to_string();
    // Attend le message contenant `needle` (d'autres messages, comme les arrivées, passent avant)
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..20 {
            let text = text_of(c.wait_for(9));
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };

    // Un simple joueur n'a pas la permission
    let mut guest = Client::join(addr, "Alex");
    command(&mut guest, "//set stone");
    expect_text(&mut guest, "permission");
    command(&mut guest, "/inconnue");
    expect_text(&mut guest, "Commande inconnue");

    // L'opérateur choisit deux coins là où il se tient, puis remplit : un bloc change
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "//pos1");
    expect_text(&mut steve, "Premier coin");
    command(&mut steve, "/pos2");
    expect_text(&mut steve, "1 blocs");
    command(&mut steve, "//set glass");
    let mut seen_block = false;
    let mut message = String::new();
    for _ in 0..200 {
        let (id, body) = steve.recv_game(true);
        if id == 21 {
            seen_block = true;
        }
        if id == 9 && text_of(body.clone()).contains("modifi") {
            message = text_of(body);
            break;
        }
    }
    assert!(seen_block, "le bloc changé doit être envoyé au jeu");
    assert!(message.contains("1 blocs modifi"), "{}", message);
    command(&mut steve, "//set pas_un_bloc");
    expect_text(&mut steve, "inconnu : pas_un_bloc");
    command(&mut steve, "//undo");
    expect_text(&mut steve, "1 blocs annul");
    command(&mut steve, "//undo");
    expect_text(&mut steve, "Rien à annuler");

    // Même chose tapée dans le chat avec un point : c'est la voie qui marche avec le vrai jeu,
    // qui n'envoie pas les commandes en « / » qu'il ne connaît pas
    let chat = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(5);
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    // Un message de chat qui ressemble à une commande reste un message : seules les
    // commandes du jeu (« / ») sont exécutées
    chat(&mut steve, ".set stone");
    expect_text(&mut steve, ".set stone");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn players_get_hurt_die_and_respawn() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-death-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    steve.walk_to(0.5, 0.5);
    alex.walk_to(1.5, 0.5);
    // Alex voit Steve apparaître : son identifiant suit l'UUID et le pseudo
    let seen = alex.wait_for(12);
    let steve_id = seen[16 + 1 + 5];

    // Steve passe en survie (en créatif, on ne prend pas de coups)
    let mut body = vec![18u8];
    body.extend_from_slice(b"/gamemode survival");
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));

    // Alex frappe Steve : Steve rougit (événement 2) et perd de la vie
    let mut attack = vec![0x00, 0x03, 0x00, steve_id, 0x01];
    attack.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    alex.game(30, &attack, Some(0xff));
    loop {
        let event = steve.wait_for(27);
        if event[1] == 2 {
            break;
        }
    }

    // Les quatre modes du jeu : aventure (2) puis spectateur (6), puis retour en survie
    for (mode, id) in [("adventure", 4u8), ("spectator", 12u8), ("survival", 0u8)] {
        let line = format!("/gamemode {}", mode);
        let mut body = vec![line.len() as u8];
        body.extend_from_slice(line.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        steve.game(77, &body, Some(0xff));
        let set = steve.wait_for(62);
        assert_eq!(set, vec![id], "mode {}", mode);
    }

    // Steve reçoit des pierres : elles tomberont au sol à sa mort
    let give = b"/give Steve stone 5";
    let mut body = vec![give.len() as u8];
    body.extend_from_slice(give);
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));

    // /kill : écran de mort (Respawn, état « recherche »), puis réapparition sur demande
    let mut body = vec![5u8];
    body.extend_from_slice(b"/kill");
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    // Ses pierres apparaissent au sol
    let dropped = steve.wait_for(15);
    assert!(dropped.len() > 30, "objet au sol");
    let searching = steve.wait_for(45);
    assert_eq!(
        searching[12], 0,
        "état « recherche du point de réapparition »"
    );
    let mut ready = searching.clone();
    ready[12] = 2; // le joueur clique sur « Réapparaître »
    steve.game(45, &ready, Some(0xff));
    let back = steve.wait_for(45);
    assert_eq!(back[12], 1, "état « prêt à réapparaître »");
    // Sa vie est remise au maximum
    let attributes = steve.wait_for(29);
    let health_max = 20.0f32.to_le_bytes();
    assert!(
        attributes.windows(4).filter(|w| *w == health_max).count() >= 2,
        "vie pleine après la réapparition"
    );
    // Réapparu à l'endroit de sa mort (le point de départ), il ramasse ses pierres
    let taken = steve.wait_for(17);
    // L'identifiant d'exécution suit l'identifiant unique (entier variable) dans l'apparition
    let runtime_at = dropped.iter().position(|b| b & 0x80 == 0).unwrap() + 1;
    assert_eq!(
        taken[0], dropped[runtime_at],
        "c'est bien l'objet tombé qui est ramassé"
    );

    drop(steve);
    drop(alex);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugin_listeners_change_and_cancel_what_happens() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-listeners-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "ecouteur",
        r#"
local Ecouteur = {}
function Ecouteur:onPlayerJoin(event)
  event:setJoinMessage("Salut " .. event:getPlayer():getName() .. " !")
end
function Ecouteur:onPlayerChat(event)
  if event:getMessage():find("interdit") then event:cancel() return end
  event:setMessage(event:getMessage():upper())
end
server.registerEvents(Ecouteur)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..200 {
            let body = c.wait_for(9);
            if body.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    expect_text(&mut steve, "Salut Steve !");
    let chat = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(5);
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    // Le message annulé n'arrive jamais ; le suivant arrive en majuscules
    chat(&mut steve, "mot interdit");
    chat(&mut steve, "bonjour");
    for _ in 0..200 {
        let body = steve.wait_for(9);
        assert!(
            !body.windows(8).any(|w| w == b"interdit"),
            "le message annulé a été diffusé"
        );
        if body.windows(7).any(|w| w == b"BONJOUR") {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Deux objets identiques jetés au même endroit avec la touche Q (paquet du jeu 1.26.63) ne
/// font plus qu'un tas une fois au sol.
#[test]
fn identical_items_on_the_ground_merge() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    let give = b"/give Steve stone 5";
    let mut body = vec![give.len() as u8];
    body.extend_from_slice(give);
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));
    let stone = basalt::bedrock::GIVABLE_BLOCKS
        .iter()
        .find(|(n, _)| *n == "stone")
        .unwrap()
        .1;
    let item = |count: u16| {
        let mut v = stone.to_le_bytes().to_vec();
        v.extend_from_slice(&count.to_le_bytes());
        v.extend_from_slice(&[0, 0, 0, 0]);
        v
    };
    let air = [0u8; 8];
    for left in [4u16, 3] {
        // Disposition relevée : demande ancienne, transaction normale, l'objet qui apparaît
        // dans le monde puis la case 0 de la barre qui perd un objet
        let mut q = vec![0x02, 0x01, 0x01, 0x1d, 0x01, 0x00, 0x00, 0x02];
        q.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00]);
        q.extend(item(left + 1));
        q.extend(item(left));
        q.extend_from_slice(&[0x02, 0x00, 0x01, 0x00, 0x00]);
        q.extend_from_slice(&air);
        q.extend(item(1));
        steve.game(30, &q, Some(0xff));
        let shown = steve.wait_for(15);
        assert!(shown.len() > 30, "objet jeté visible");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Une fois au sol, l'un des deux disparaît et la pile de l'autre passe à 2 (événement 69)
    steve.wait_for(14);
    loop {
        let event = steve.wait_for(27);
        if event.len() >= 3 && event[1] == 69 {
            assert_eq!(event[2], 4, "nouvelle taille : 2 (entier zigzag)");
            break;
        }
    }

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fabrication : un résultat qui correspond à une vraie recette est accepté, un résultat
/// inventé (tricherie) est refusé et la grille reste intacte.
#[test]
fn crafting_is_checked_against_real_recipes() {
    let data = match basalt::data::GameData::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
    ) {
        Ok(d) => d,
        Err(_) => return,
    };
    let dir = std::env::temp_dir().join(format!("basalt-e2e-craft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    let give = b"/give Steve oak_planks 4";
    let mut body = vec![give.len() as u8];
    body.extend_from_slice(give);
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));

    let slot = |container: u8, slot: u8| vec![container, 0, slot, 0, 0, 0, 0];
    let request = |id: u8, actions: Vec<Vec<u8>>| {
        let mut r = vec![1, id * 2, actions.len() as u8];
        for (i, a) in actions.into_iter().enumerate() {
            r.push(i as u8);
            r.extend(a);
        }
        r.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]); // textes, origine
        r
    };
    let place = |count: u8, from: Vec<u8>, to: Vec<u8>| {
        let mut a = vec![1, count];
        a.extend(from);
        a.extend(to);
        a
    };
    let results = |name: &str, count: u16| {
        let mut a = vec![20, 1, 1, 1, name.len() as u8];
        a.extend_from_slice(name.as_bytes());
        a.push(0);
        a.extend_from_slice(&count.to_le_bytes());
        a.push(0); // bloc
        a.push(0); // données
        a.push(1); // fabrications
        a
    };
    let consume = |from: Vec<u8>| {
        let mut a = vec![5, 1];
        a.extend(from);
        a
    };
    let status = |steve: &mut Client| steve.wait_for(148)[1];

    // Deux planches dans la grille 2×2 de l'inventaire, l'une au-dessus de l'autre
    steve.game(
        147,
        &request(
            1,
            vec![
                place(1, slot(12, 0), slot(13, 28)),
                place(1, slot(12, 0), slot(13, 30)),
            ],
        ),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 0, "planches posées dans la grille");

    // Tricherie : la grille annonce un bloc de diamant
    let cheat = request(
        2,
        vec![
            vec![12, 1, 1],
            results("minecraft:diamond_block", 64),
            consume(slot(13, 28)),
            consume(slot(13, 30)),
            place(64, slot(60, 50), slot(12, 5)),
        ],
    );
    steve.game(147, &cheat, Some(0xff));
    assert_eq!(status(&mut steve), 1, "résultat inventé refusé");

    // Fabrication honnête : 4 bâtons
    let honest = request(
        3,
        vec![
            vec![12, 1, 1],
            results("minecraft:stick", 4),
            consume(slot(13, 28)),
            consume(slot(13, 30)),
            place(4, slot(60, 50), slot(12, 5)),
        ],
    );
    steve.game(147, &honest, Some(0xff));
    assert_eq!(status(&mut steve), 0, "bâtons fabriqués");
    let _ = data.item("stick").unwrap();

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Recettes de plugin : une recette ajoutée se fabrique et part au jeu dans le paquet des
/// recettes ; une recette retirée (l'établi) est refusée.
#[test]
fn plugins_add_and_remove_crafting_recipes() {
    if basalt::data::GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"))
        .is_err()
    {
        return;
    }
    let dir = std::env::temp_dir().join(format!("basalt-e2e-recettes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let plugin = r##"
local crafting = server.getCraftingManager()
local id = crafting:registerShapedRecipe({ "P", "P" }, { P = "#minecraft:planks" }, server.item("minecraft:emerald", 2), "emeraude")
crafting:removeRecipe("minecraft:crafting_table")
crafting:registerFurnaceRecipe("minecraft:rotten_flesh", "minecraft:leather", { xp = 0.5 })
crafting:registerStonecutterRecipe("minecraft:dirt", server.item("minecraft:stick", 4), "taille")
crafting:registerSmithingRecipe("minecraft:netherite_upgrade_smithing_template", "minecraft:wooden_sword", "minecraft:emerald", "minecraft:diamond_sword", "forge")
server.log("recette " .. id)
server.command("tardive", "ajoute une recette", function(args, joueur)
  crafting:registerShapelessRecipe({ "minecraft:emerald", "minecraft:emerald" }, "minecraft:diamond", "tardive")
  server.trades.add("librarian", { buy = server.item("minecraft:emerald", 5), sell = "minecraft:name_tag", level = 2 })
  server.trades:remove("librarian", "minecraft:bookshelf")
  joueur:sendMessage("commerce ok")
end)
local L = {}
function L:onLootGenerate(event)
  local loot = event:getLoot()
  loot[#loot + 1] = server.item("minecraft:diamond", 3)
  event:setLoot(loot)
end
server.registerEvents(L)
"##;
    write_plugin(&dir, "recettes", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    let give = b"/give Steve oak_planks 8";
    let mut body = vec![give.len() as u8];
    body.extend_from_slice(give);
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));

    let slot = |container: u8, slot: u8| vec![container, 0, slot, 0, 0, 0, 0];
    let request = |id: u8, actions: Vec<Vec<u8>>| {
        let mut r = vec![1, id * 2, actions.len() as u8];
        for (i, a) in actions.into_iter().enumerate() {
            r.push(i as u8);
            r.extend(a);
        }
        r.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
        r
    };
    let place = |count: u8, from: Vec<u8>, to: Vec<u8>| {
        let mut a = vec![1, count];
        a.extend(from);
        a.extend(to);
        a
    };
    let results = |name: &str, count: u16| {
        let mut a = vec![20, 1, 1, 1, name.len() as u8];
        a.extend_from_slice(name.as_bytes());
        a.push(0);
        a.extend_from_slice(&count.to_le_bytes());
        a.extend_from_slice(&[0, 0, 1]);
        a
    };
    let consume = |from: Vec<u8>| {
        let mut a = vec![5, 1];
        a.extend(from);
        a
    };
    let status = |steve: &mut Client| steve.wait_for(148)[1];

    steve.game(
        147,
        &request(
            1,
            vec![
                place(1, slot(12, 0), slot(13, 28)),
                place(1, slot(12, 0), slot(13, 30)),
            ],
        ),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 0, "planches posées");
    let emeralds = request(
        2,
        vec![
            vec![12, 1, 1],
            results("minecraft:emerald", 2),
            consume(slot(13, 28)),
            consume(slot(13, 30)),
            place(2, slot(60, 50), slot(12, 5)),
        ],
    );
    steve.game(147, &emeralds, Some(0xff));
    assert_eq!(status(&mut steve), 0, "émeraudes de la recette du plugin");

    steve.game(
        147,
        &request(
            3,
            vec![
                place(1, slot(12, 0), slot(13, 28)),
                place(1, slot(12, 0), slot(13, 29)),
                place(1, slot(12, 0), slot(13, 30)),
                place(1, slot(12, 0), slot(13, 31)),
            ],
        ),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 0, "quatre planches posées");
    let table = request(
        4,
        vec![
            vec![12, 1, 1],
            results("minecraft:crafting_table", 1),
            consume(slot(13, 28)),
            consume(slot(13, 29)),
            consume(slot(13, 30)),
            consume(slot(13, 31)),
            place(1, slot(60, 50), slot(12, 6)),
        ],
    );
    steve.game(147, &table, Some(0xff));
    assert_eq!(status(&mut steve), 1, "l'établi n'a plus de recette");

    // Une recette ajoutée en cours de partie part aussitôt au jeu (paquet des recettes)
    let cmd = b"/tardive";
    let mut body = vec![cmd.len() as u8];
    body.extend_from_slice(cmd);
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    let wanted = b"recettes:tardive";
    let (mut seen, mut trades) = (false, false);
    let started = std::time::Instant::now();
    while !(seen && trades) && started.elapsed() < Duration::from_secs(5) {
        match steve.poll_game(Duration::from_millis(200)) {
            Some((52, body)) => {
                seen |= body.windows(wanted.len()).any(|w| w == wanted)
                    && body.windows(17).any(|w| w == b"recettes:emeraude")
                    && body.windows(15).any(|w| w == b"recettes:taille")
                    && body.windows(14).any(|w| w == b"recettes:forge");
            }
            Some((9, body)) => trades |= body.windows(11).any(|w| w == b"commerce ok"),
            _ => {}
        }
    }
    assert!(seen, "recettes du plugin envoyées au jeu");
    assert!(trades, "server.trades sans erreur");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Créatures de plugin : elles apparaissent d'elles-mêmes autour du joueur (règle `spawn`),
/// et leur `onTick` les fait réfléchir chaque seconde.
#[test]
fn plugin_creatures_spawn_by_themselves_and_think() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-pensee-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("animaux"), "").unwrap();
    let plugin = r#"
local dit = false
server.entities.create("essai:mouton_errant", {
  looks = "minecraft:sheep", name = "Errant",
  spawn = { weight = 1000, group = { 1, 2 }, light = "any", maxNearby = 2 },
  onTick = function(creature)
    creature:walkTo(creature.x + 3, creature.z)
    if not dit then
      dit = true
      server.broadcast("pense " .. creature:getType())
    end
  end,
})
"#;
    write_plugin(&dir, "pensee", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let wanted = b"pense essai:mouton_errant";
    let mut seen = false;
    let started = std::time::Instant::now();
    while !seen && started.elapsed() < Duration::from_secs(15) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(200)) {
            seen = body.windows(wanted.len()).any(|w| w == wanted);
        }
    }
    assert!(
        seen,
        "une créature du plugin est apparue d'elle-même et a réfléchi"
    );
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Monde généré : le joueur apparaît sur la terre ferme, au-dessus du niveau de la mer, et
/// reçoit des chunks en relief (plusieurs sous-chunks), générés en arrière-plan.
#[test]
fn generated_world_spawns_players_on_dry_land() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-terrain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("terrain-normal"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(300));
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(c.recv_game(false).0, 0x8f);
    c.login(2225, "Steve", false);
    c.wait_for(6);
    c.game(8, &[3, 0, 0], Some(0xff));
    c.wait_for(7);
    c.game(8, &[4, 0, 0], Some(0xff));
    let start_game = c.wait_for(11);
    let y = f32::from_le_bytes([start_game[7], start_game[8], start_game[9], start_game[10]]);
    assert!(
        y > 62.0 && y < 250.0,
        "apparition au-dessus de la mer, pas à {}",
        y
    );
    c.game(69, &[6, 16], Some(0xff));
    let (mut chunks, mut tall) = (0, 0);
    loop {
        let (id, body) = c.recv_after_state();
        match id {
            58 => {
                chunks += 1;
                // x, z, dimension (un octet chacun près de l'origine), puis le nombre de sous-chunks
                if body[3] > 1 {
                    tall += 1;
                }
            }
            2 => {
                assert_eq!(body, vec![0, 0, 0, 3]);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(chunks, 29, "chunks dans un rayon de 3");
    assert_eq!(
        tall, chunks,
        "terrain en relief : plusieurs sous-chunks par chunk"
    );
    assert!(
        dir.join("world").join("level.dat").exists(),
        "graine enregistrée dès la création"
    );
    drop(c);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    // Redémarrage : même monde, même graine
    let world = basalt::world::World::stored_generator(&dir.join("world")).unwrap();
    assert_eq!(world, Some((basalt::world::generator::Kind::Vanilla, 42)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le jeu oublie les chunks qui sortent de sa zone : quand le joueur revient, le serveur
/// doit les renvoyer (sinon le joueur se retrouve devant un trou, bloqué).
#[test]
fn chunks_are_sent_again_when_a_player_comes_back() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-return-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(300));
    let mut c = Client::join(addr, "Steve");
    // Aller jusqu'au chunk 2, par petits pas : les chunks à gauche sortent de la zone (rayon 3)
    let mut x = 0.5f32;
    // (au rythme d'un joueur en créatif, pour ne pas être replacé par le contrôle des déplacements)
    while x < 40.5 {
        x += 0.5;
        c.walk_to(x, 0.5);
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
    c.drain_games(Duration::from_millis(300));
    // Retour au départ
    let mut back = std::collections::HashSet::new();
    let unzig = |b: u8| ((b >> 1) as i32) ^ -((b & 1) as i32);
    while x > 0.5 {
        x -= 0.5;
        c.walk_to(x, 0.5);
        for (id, body) in c.drain_games(Duration::from_millis(20)) {
            if id == 58 && body[0] < 0x80 && body[1] < 0x80 {
                back.insert((unzig(body[0]), unzig(body[1])));
            }
        }
    }
    for (id, body) in c.drain_games(Duration::from_millis(1500)) {
        // x et z en entiers zigzag sur un octet près de l'origine
        if id == 58 && body[0] < 0x80 && body[1] < 0x80 {
            back.insert((unzig(body[0]), unzig(body[1])));
        }
    }
    // Sortis de la zone (oubliés par le jeu), puis de nouveau dedans au retour
    for chunk in [(-1, 2), (-1, -2), (-2, 1), (-3, 0)] {
        assert!(
            back.contains(&chunk),
            "chunk {:?} renvoyé au retour (reçus : {:?})",
            chunk,
            back
        );
    }
    drop(c);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Deux mondes ouverts à la fois : un joueur passe dans l'autre, l'autre joueur ne le voit
/// plus, le tchat traverse les mondes, et il revient dans son monde après un redémarrage.
#[test]
fn players_live_in_several_worlds_at_once() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-mondes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "mondes",
        r#"
server.command("creer", "crée le lobby", function(args, joueur)
  server.worlds.load("lobby", "flat", "7")
end)
server.command("aller", "change de monde", function(args, joueur)
  if joueur then joueur:setWorld(args[1]) end
end)
server.command("ou", "dit où l'on est", function(args, joueur)
  if joueur then joueur:sendMessage("monde " .. joueur:getWorld() .. " parmi " .. table.concat(server.worlds.list(), ",")) end
end)
server.command("vide", "crée un monde vide", function(args, joueur)
  server.worlds.load("vide", "void")
end)
server.command("poser", "pose une pierre dans le lobby", function(args, joueur)
  server.getWorld("lobby"):setBlock(3, -50, 3, "minecraft:stone")
end)
server.command("lire", "lit le même bloc dans les deux mondes", function(args, joueur)
  local la, ici = server.getWorld("lobby"):getBlock(3, -50, 3), server.getWorld():getBlock(3, -50, 3)
  joueur:sendMessage("blocs " .. la:getName() .. " / " .. ici:getName() .. " / " .. tostring(server.getWorld("absent")))
end)
server.command("sol", "dit sur quoi l'on se tient", function(args, joueur)
  local x, y, z = joueur:getPosition()
  local sous = server.getWorld(joueur:getWorld()):getBlock(x, y - 1, z)
  joueur:sendMessage("sol " .. sous:getName() .. " hauteur " .. math.floor(y + 0.5))
end)
server.command("crier", "parle à tous", function(args, joueur)
  server.broadcast("cri de " .. joueur.name)
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..30 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    std::fs::write(dir.join("ops.txt"), "alex\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    std::thread::sleep(Duration::from_millis(600));
    alex.drain_games(Duration::from_millis(300));
    command(&mut steve, "/ou");
    expect_text(&mut steve, "monde world parmi world");
    command(&mut steve, "/creer");
    std::thread::sleep(Duration::from_millis(400));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/aller lobby");
    // Il est replacé, et reçoit le terrain du nouveau monde
    let got = steve.drain_games(Duration::from_millis(700));
    assert!(
        got.iter().any(|(id, _)| *id == 19),
        "replacé dans le nouveau monde"
    );
    let chunks = got.iter().filter(|(id, _)| *id == 58).count();
    assert!(
        chunks >= 20,
        "terrain du nouveau monde envoyé ({} chunks)",
        chunks
    );
    command(&mut steve, "/ou");
    expect_text(&mut steve, "monde lobby parmi world,lobby");
    // Alex, resté dans le monde principal, ne le voit plus
    let seen = alex.drain_games(Duration::from_millis(400));
    assert!(
        seen.iter().any(|(id, _)| *id == 14),
        "Steve a disparu de l'écran d'Alex"
    );
    // …mais un message à tous traverse les mondes
    command(&mut alex, "/crier");
    expect_text(&mut steve, "cri de Alex");
    // Un monde inconnu : rien ne bouge
    command(&mut steve, "/aller nulle-part");
    command(&mut steve, "/ou");
    expect_text(&mut steve, "monde lobby");
    // Un plugin pose et lit des blocs dans le monde qu'il nomme, sans toucher au principal
    command(&mut alex, "/poser");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut alex, "/lire");
    expect_text(&mut alex, "blocs minecraft:stone / minecraft:air / nil");
    // Une commande du jeu atteint un joueur d'un autre monde : /tp y emmène son auteur
    command(&mut alex, "/tp Steve");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut alex, "/ou");
    expect_text(&mut alex, "monde lobby");
    // Un monde vide accueille les joueurs sur une plateforme, pas dans le vide
    command(&mut steve, "/vide");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/aller vide");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/sol");
    expect_text(&mut steve, "sol minecraft:stone hauteur 64");
    command(&mut steve, "/aller lobby");
    std::thread::sleep(Duration::from_millis(300));
    drop(steve);
    drop(alex);
    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    assert!(
        dir.join("worlds").join("lobby").join("level.dat").exists()
            && dir
                .join("worlds")
                .join("lobby")
                .join("db")
                .join("CURRENT")
                .exists(),
        "le nouveau monde est enregistré dans worlds/, au format du jeu"
    );
    let kept = basalt::player::PlayerData::load(&dir, "Steve")
        .unwrap()
        .unwrap();
    assert_eq!(
        kept.world, "lobby",
        "le monde du joueur est enregistré avec lui"
    );

    // Au redémarrage, le monde est rouvert et le joueur y revient
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/ou");
    expect_text(&mut steve, "monde lobby parmi world,lobby,vide");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin fait une requête HTTP sans bloquer : la commande se met en pause jusqu'à la
/// réponse ; une adresse de la machine est refusée à un plugin protégé ; le JSON se lit.
#[test]
fn a_plugin_makes_http_requests_without_blocking() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "web",
        r#"
server.command("web", "requête", function(args, joueur)
  local r = server.http.get("http://127.0.0.1:9/")
  joueur:sendMessage("attendu " .. tostring(r.ok) .. " " .. tostring(r.status) .. " " .. tostring(r.error))
end)
server.command("rappel", "requête avec rappel", function(args, joueur)
  local nom = joueur.name
  server.http.post("http://localhost:9/", { a = 1 }, function(r)
    local p = server.getPlayer(nom)
    if p then p:sendMessage("rappel " .. tostring(r.ok) .. " " .. tostring(r.error ~= nil)) end
  end)
  joueur:sendMessage("parti")
end)
server.command("json", "json", function(args, joueur)
  local v = server.json.decode('{"liste":[1,2.5,"x"],"o":{"b":true}}')
  joueur:sendMessage("json " .. v.liste[1] .. " " .. v.liste[2] .. " " .. v.liste[3] .. " " .. tostring(v.o.b) .. " " .. server.json.encode({ z = 1 }))
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/web");
    expect_text(&mut steve, "attendu false 0 ");
    command(&mut steve, "/rappel");
    expect_text(&mut steve, "parti");
    expect_text(&mut steve, "rappel false true");
    command(&mut steve, "/json");
    expect_text(&mut steve, "json 1 2.5 x true {\"z\":1}");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le point d'apparition se fixe avec /setworldspawn ou par un plugin, et il est gardé au
/// redémarrage.
#[test]
fn the_world_spawn_is_set_and_kept() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-spawn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "lobby",
        r#"
server.command("ou", "point d'apparition", function(args, joueur)
  local x, y, z = server.getWorld():getSpawn()
  joueur:sendMessage("spawn " .. x .. " " .. y .. " " .. z)
end)
server.command("fixer", "par plugin", function(args, joueur)
  server.getWorld():setSpawn(-7, 70, 12)
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/setworldspawn 10 65 -4");
    expect_text(&mut steve, "10 65 -4");
    command(&mut steve, "/ou");
    expect_text(&mut steve, "spawn 10 65 -4");
    command(&mut steve, "/fixer");
    std::thread::sleep(Duration::from_millis(200));
    command(&mut steve, "/ou");
    expect_text(&mut steve, "spawn -7 70 12");
    drop(steve);
    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/ou");
    expect_text(&mut steve, "spawn -7 70 12");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin cache un joueur à un autre puis le lui remontre, le cache à tous, et donne un
/// élan à un joueur ; le recul des coups se règle dans EntityDamageByEntityEvent.
#[test]
fn players_are_hidden_and_launched_by_plugins() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "cache",
        r#"
server.command("cacher", "", function(args, joueur) joueur:hidePlayer(args[1]) end)
server.command("montrer", "", function(args, joueur) joueur:showPlayer(args[1]) end)
server.command("voit", "", function(args, joueur) joueur:sendMessage("voit " .. tostring(joueur:canSee(args[1]))) end)
server.command("vanish", "", function(args, joueur) joueur:setVanished(args[1] == "on") end)
server.command("saut", "", function(args, joueur) joueur:setMotion(0, 1.5, 0) end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    steve.walk_to(0.5, 0.5);
    alex.walk_to(1.5, 0.5);
    alex.wait_for(12);
    // Caché à Alex : il disparaît de son écran
    command(&mut alex, "/cacher Steve");
    alex.wait_for(14);
    std::thread::sleep(Duration::from_millis(200));
    command(&mut alex, "/voit Steve");
    expect_text(&mut alex, "voit false");
    // Remontré : il réapparaît
    command(&mut alex, "/montrer steve");
    alex.wait_for(12);
    // Caché à tous
    command(&mut steve, "/vanish on");
    alex.wait_for(14);
    // … et introuvable par les commandes d'un joueur ordinaire : /list ne le cite pas,
    // /tell ne dit pas qu'il est là
    command(&mut alex, "/list");
    expect_text(&mut alex, "1/");
    let names = String::from_utf8_lossy(&alex.wait_for(9)).to_string();
    assert!(
        names.contains("Alex") && !names.contains("Steve"),
        "/list d'un joueur ordinaire : {}",
        names
    );
    command(&mut alex, "/tell Steve coucou");
    let answer = String::from_utf8_lossy(&alex.wait_for(9)).to_string();
    assert!(
        !answer.contains("chuchotez"),
        "/tell a révélé un joueur invisible : {}",
        answer
    );
    command(&mut steve, "/vanish off");
    alex.wait_for(12);
    // Les couleurs sont réservées aux opérateurs, dans /tell et /me comme dans le tchat
    let _ = steve.drain_games(Duration::from_millis(300));
    command(&mut alex, "/tell Steve §cfaux §lmessage");
    let whisper = loop {
        let t = String::from_utf8_lossy(&steve.wait_for(9)).to_string();
        if t.contains("chuchote") {
            break t;
        }
    };
    assert!(
        whisper.contains("chuchote : cfaux lmessage"),
        "chuchotement reçu : {}",
        whisper
    );
    // Un élan vers le haut : SetActorMotion pour lui
    command(&mut steve, "/saut");
    let motion = steve.wait_for(40);
    let y = f32::from_le_bytes([motion[5], motion[6], motion[7], motion[8]]);
    assert!(
        (y - 1.5).abs() < 1e-4,
        "élan reçu : {:?}",
        &motion[..13.min(motion.len())]
    );
    drop(steve);
    drop(alex);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une arène se remet à neuf depuis un monde modèle : le plugin la ferme, la recopie et la
/// rouvre, et ce qu'on y avait cassé est revenu.
#[test]
fn an_arena_is_reset_from_its_template_world() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-arene-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "arenes",
        r#"
local Ecoute = {}
function Ecoute:onWorldLoad(e) server.broadcast("ouvert " .. e:getWorld()) end
function Ecoute:onWorldUnload(e) server.broadcast("ferme " .. e:getWorld()) end
server.registerEvents(Ecoute)
server.command("modele", "prépare le modèle", function()
  server.worlds.load("modele", "void")
end)
server.command("bloc", "pose le bloc du modèle", function()
  server.getWorld("modele"):setBlock(5, 70, 5, "minecraft:gold_block")
end)
server.command("fermer", "ferme le modèle", function() server.worlds.unload("modele") end)
server.command("copier", "copie le modèle", function()
  server.worlds.copy("modele", "arene1")
  server.worlds.load("arene1")
end)
server.command("casser", "casse le bloc de l'arène", function()
  server.getWorld("arene1"):setBlock(5, 70, 5, "minecraft:air")
end)
server.command("lire", "lit le bloc", function(args, joueur)
  local w = server.getWorld("arene1")
  joueur:sendMessage("bloc " .. (w and w:getBlock(5, 70, 5):getName() or "absent"))
end)
server.command("reset", "remet l'arène à neuf", function() server.worlds.reset("arene1", "modele") end)
server.command("suppr", "supprime", function() server.worlds.unload("arene1") server.worlds.delete("arene1") end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/modele");
    expect_text(&mut steve, "ouvert modele");
    command(&mut steve, "/bloc");
    std::thread::sleep(Duration::from_millis(200));
    command(&mut steve, "/fermer");
    expect_text(&mut steve, "ferme modele");
    // La copie se fait en arrière-plan ; l'ouverture demandée aussitôt l'attend
    command(&mut steve, "/copier");
    expect_text(&mut steve, "ouvert arene1");
    command(&mut steve, "/lire");
    expect_text(&mut steve, "bloc minecraft:gold_block");
    command(&mut steve, "/casser");
    std::thread::sleep(Duration::from_millis(200));
    command(&mut steve, "/lire");
    expect_text(&mut steve, "bloc minecraft:air");
    // Remise à neuf : fermée, recopiée, rouverte, et le bloc cassé est revenu
    // (8 commandes au plus en 5 secondes par joueur)
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/reset");
    expect_text(&mut steve, "ferme arene1");
    expect_text(&mut steve, "ouvert arene1");
    command(&mut steve, "/lire");
    expect_text(&mut steve, "bloc minecraft:gold_block");
    command(&mut steve, "/suppr");
    std::thread::sleep(Duration::from_millis(800));
    assert!(
        !dir.join("worlds").join("arene1").exists(),
        "le monde supprimé n'a plus de dossier"
    );
    assert!(
        dir.join("worlds").join("modele").join("level.dat").exists(),
        "le modèle est intact"
    );
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le monde est rangé comme le fait le jeu (level.dat, db/) : un ancien monde de Basalt y
/// est converti, ce qu'on y construit se relit avec le format du jeu, et un monde venu du
/// jeu, déposé dans worlds/, s'ouvre tel qu'il est.
#[test]
fn worlds_are_saved_the_way_the_game_saves_them() {
    use basalt::world::generator::{Biome, Column, Generator, Kind, Palette};
    use basalt::world::mojang::{Batch, Store};
    let dir = std::env::temp_dir().join(format!("basalt-e2e-format-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = basalt::data::GameData::load(std::path::Path::new("data")).unwrap();
    let state = |name: &str| data.default_state(name).unwrap();
    let air = state("minecraft:air");
    let world_dir = dir.join("world");
    // 1. Un monde d'une version précédente : level.nbt, avec un bloc d'or posé
    {
        let mut old = basalt::world::World::with_generator(Generator::new(
            Kind::Flat,
            0,
            Palette::new(&|n| data.state_from_spec(n)),
        ));
        old.set(5, -50, 5, state("minecraft:gold_block"));
        old.save(&world_dir).unwrap();
        assert!(world_dir.join("level.nbt").exists());
    }
    // 2. Un monde venu du jeu, déposé dans worlds/ : un sol d'émeraude à y = 10 dans un chunk
    let game_dir = dir.join("worlds").join("jeu");
    {
        let store = Store::open(&game_dir, data.table.clone(), false).unwrap();
        let emerald = state("minecraft:emerald_block");
        let mut batch = Batch::new();
        let (chest_block, sign_block) =
            (state("minecraft:chest"), state("minecraft:standing_sign"));
        let block = |x: usize, y: i32, z: usize| match (x, y, z) {
            (_, 10, _) => emerald,
            (5, 11, 5) => chest_block,
            (6, 11, 5) => sign_block,
            _ => air,
        };
        store.encode(0, 0, &block, &|_, _, _| false, &|_, _, _, _| 1, &mut batch);
        // …et un coffre du jeu posé dessus, avec une épée enchantée usée et des pommes
        let tag = basalt::nbt::Tag::compound;
        let chest = tag(vec![
            ("id", basalt::nbt::Tag::string("Chest")),
            ("x", basalt::nbt::Tag::Int(5)),
            ("y", basalt::nbt::Tag::Int(11)),
            ("z", basalt::nbt::Tag::Int(5)),
            ("Findable", basalt::nbt::Tag::Byte(0)),
            (
                "Items",
                basalt::nbt::Tag::List(
                    10,
                    vec![
                        tag(vec![
                            ("Slot", basalt::nbt::Tag::Byte(0)),
                            ("Name", basalt::nbt::Tag::string("minecraft:diamond_sword")),
                            ("Count", basalt::nbt::Tag::Byte(1)),
                            ("Damage", basalt::nbt::Tag::Short(0)),
                            (
                                "tag",
                                tag(vec![
                                    ("Damage", basalt::nbt::Tag::Int(30)),
                                    (
                                        "ench",
                                        basalt::nbt::Tag::List(
                                            10,
                                            vec![tag(vec![
                                                ("id", basalt::nbt::Tag::Short(9)),
                                                ("lvl", basalt::nbt::Tag::Short(4)),
                                            ])],
                                        ),
                                    ),
                                ]),
                            ),
                        ]),
                        tag(vec![
                            ("Slot", basalt::nbt::Tag::Byte(13)),
                            ("Name", basalt::nbt::Tag::string("minecraft:apple")),
                            ("Count", basalt::nbt::Tag::Byte(7)),
                            ("Damage", basalt::nbt::Tag::Short(0)),
                        ]),
                    ],
                ),
            ),
        ]);
        let sign = tag(vec![
            ("id", basalt::nbt::Tag::string("Sign")),
            ("x", basalt::nbt::Tag::Int(6)),
            ("y", basalt::nbt::Tag::Int(11)),
            ("z", basalt::nbt::Tag::Int(5)),
            (
                "FrontText",
                tag(vec![("Text", basalt::nbt::Tag::string("Bienvenue\nici"))]),
            ),
        ]);
        let mut both = basalt::nbt::write_le(&chest);
        both.extend_from_slice(&basalt::nbt::write_le(&sign));
        store.encode_block_entities(0, 0, Some(both), &mut batch);
        store.write(batch).unwrap();
        let level = basalt::nbt::Tag::compound(vec![
            ("Time", basalt::nbt::Tag::Long(18_000)),
            ("dodaylightcycle", basalt::nbt::Tag::Byte(0)),
            ("rainLevel", basalt::nbt::Tag::Float(1.0)),
            ("lightningLevel", basalt::nbt::Tag::Float(0.0)),
            ("rainTime", basalt::nbt::Tag::Int(500_000)),
            ("Generator", basalt::nbt::Tag::Int(2)),
            ("RandomSeed", basalt::nbt::Tag::Long(5)),
            ("SpawnX", basalt::nbt::Tag::Int(3)),
            ("SpawnY", basalt::nbt::Tag::Int(11)),
            ("SpawnZ", basalt::nbt::Tag::Int(3)),
            ("LevelName", basalt::nbt::Tag::string("Carte du jeu")),
        ]);
        let body = basalt::nbt::write_le(&level);
        let mut raw = 10i32.to_le_bytes().to_vec();
        raw.extend_from_slice(&(body.len() as i32).to_le_bytes());
        raw.extend_from_slice(&body);
        std::fs::write(game_dir.join("level.dat"), raw).unwrap();
    }
    write_plugin(
        &dir,
        "blocs",
        r#"
local function nom(monde, x, y, z) return server.getWorld(monde):getBlock(x, y, z):getName() end
server.command("lire", "lit les blocs", function(args, joueur)
  joueur:sendMessage("ici " .. nom(nil, 5, -50, 5) .. " " .. nom(nil, 6, -50, 5) .. " " .. nom(nil, 0, -61, 0))
end)
server.command("poser", "pose un bloc", function(args, joueur)
  server.getWorld():setBlock(6, -50, 5, "minecraft:diamond_block")
  server.getWorld("jeu"):setBlock(3, 11, 3, "minecraft:torch")
end)
server.command("jeu", "lit le monde du jeu", function(args, joueur)
  joueur:sendMessage("jeu " .. nom("jeu", 3, 10, 3) .. " " .. nom("jeu", 3, 11, 3) .. " " .. nom("jeu", 40, -61, 40) .. " " .. joueur:getWorld())
end)
server.command("aller", "va dans le monde du jeu", function(args, joueur) joueur:setWorld("jeu") end)
server.command("ou", "hauteur", function(args, joueur)
  local x, y, z = joueur:getPosition()
  joueur:sendMessage("position " .. math.floor(x) .. " " .. math.floor(y + 0.5) .. " " .. math.floor(z))
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..30 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).into_owned();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu (reçus : {:?})", needle, seen);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/lire");
    expect_text(
        &mut steve,
        "ici minecraft:gold_block minecraft:air minecraft:grass_block",
    );
    // Le monde du jeu : ses blocs enregistrés, et du terrain généré là où il n'a rien
    command(&mut steve, "/jeu");
    expect_text(
        &mut steve,
        "jeu minecraft:emerald_block minecraft:air minecraft:grass_block world",
    );
    command(&mut steve, "/poser");
    std::thread::sleep(Duration::from_millis(300));
    // On y arrive à son point d'apparition, celui de level.dat
    command(&mut steve, "/aller");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/ou");
    expect_text(&mut steve, "position 3 11 3");
    drop(steve);
    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();

    // Sur le disque : le format du jeu, et l'ancien fichier mis de côté
    assert!(
        world_dir.join("level.dat").exists()
            && world_dir.join("levelname.txt").exists()
            && world_dir.join("db").join("CURRENT").exists()
    );
    assert!(
        !world_dir.join("level.nbt").exists() && world_dir.join("level.nbt.ancien").exists(),
        "l'ancien fichier est converti puis mis de côté"
    );
    let read = |dir: &std::path::Path, native: bool, at: (usize, i32, usize)| {
        let store = Store::open(dir, data.table.clone(), native).unwrap();
        let stored = store.load(0, 0).expect("chunk enregistré");
        let mut column = Column::from_blocks(&vec![air; 256 * 384], air, Biome::Plains);
        stored.apply(&mut column, air);
        data.block_name(column.get(at.0, at.1, at.2))
            .unwrap_or("?")
            .to_string()
    };
    assert_eq!(read(&world_dir, true, (5, -50, 5)), "minecraft:gold_block");
    assert_eq!(
        read(&world_dir, true, (6, -50, 5)),
        "minecraft:diamond_block"
    );
    assert_eq!(
        read(&world_dir, true, (0, -61, 0)),
        "minecraft:grass_block",
        "le chunk est enregistré entier, terrain compris"
    );
    assert_eq!(read(&game_dir, false, (3, 11, 3)), "minecraft:torch");
    assert_eq!(
        read(&game_dir, false, (9, 10, 9)),
        "minecraft:emerald_block",
        "le reste du chunk du jeu est intact"
    );
    let level = basalt::world::mojang::read_level(&game_dir)
        .unwrap()
        .unwrap();
    assert!(level.get("BasaltGenerator").is_none() && level.str_of("LevelName") == Some("jeu"));
    // L'heure arrêtée du monde du jeu, sa pluie et ses règles sont restées celles du jeu
    let number = |key: &str| level.get(key).and_then(|t| t.as_i64());
    assert_eq!(
        (
            number("Time"),
            number("dodaylightcycle"),
            number("doweathercycle")
        ),
        (Some(18_000), Some(0), Some(1))
    );
    assert_eq!(level.get("rainLevel").and_then(|t| t.as_f32()), Some(1.0));
    assert!(
        number("rainTime")
            .map(|t| (490_000..=500_000).contains(&t))
            .unwrap_or(false),
        "la pluie garde sa durée restante : {:?}",
        number("rainTime")
    );
    assert!(
        !game_dir.join("time.txt").exists()
            && !game_dir.join("weather.txt").exists()
            && !game_dir.join("tiles.nbt").exists(),
        "plus de fichiers à part : tout est dans level.dat et db/"
    );
    // Le coffre et le panneau du jeu sont toujours dans la base, au format du jeu ; le coffre
    // que le plugin a rempli dans le monde principal y est aussi
    let tiles = |dir: &std::path::Path| -> Vec<basalt::nbt::Tag> {
        Store::open(dir, data.table.clone(), true)
            .unwrap()
            .block_entities()
            .into_iter()
            .flat_map(|(_, e)| e)
            .collect()
    };
    let game_tiles = tiles(&game_dir);
    let chest = game_tiles
        .iter()
        .find(|t| t.str_of("id") == Some("Chest"))
        .expect("coffre du jeu gardé");
    let items = chest.get("Items").and_then(|t| t.as_list()).unwrap();
    let sword = items
        .iter()
        .find(|i| i.str_of("Name") == Some("minecraft:diamond_sword"))
        .expect("épée gardée");
    let in_tag = sword.get("tag").unwrap();
    assert_eq!(
        in_tag.get("Damage").and_then(|t| t.as_i64()),
        Some(30),
        "usure gardée"
    );
    let ench = &in_tag.get("ench").and_then(|t| t.as_list()).unwrap()[0];
    assert_eq!(
        (
            ench.get("id").and_then(|t| t.as_i64()),
            ench.get("lvl").and_then(|t| t.as_i64())
        ),
        (Some(9), Some(4)),
        "enchantement gardé"
    );
    assert!(items
        .iter()
        .any(|i| i.str_of("Name") == Some("minecraft:apple")
            && i.get("Count").and_then(|t| t.as_i64()) == Some(7)
            && i.get("Slot").and_then(|t| t.as_i64()) == Some(13)));
    let sign = game_tiles
        .iter()
        .find(|t| t.str_of("id") == Some("Sign"))
        .expect("panneau du jeu gardé");
    assert_eq!(
        sign.get("FrontText").and_then(|f| f.str_of("Text")),
        Some("Bienvenue\nici")
    );

    // Au redémarrage, tout est relu depuis la base
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/lire");
    expect_text(
        &mut steve,
        "ici minecraft:gold_block minecraft:diamond_block minecraft:grass_block",
    );
    command(&mut steve, "/jeu");
    expect_text(
        &mut steve,
        "jeu minecraft:emerald_block minecraft:torch minecraft:grass_block jeu",
    );
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un monde du jeu garde son Nether et ses animaux : le Nether devient un monde de Basalt qui
/// lit et écrit sa dimension dans la base d'origine, et les animaux repris sont réécrits dans
/// cette base (à la place des originaux) quand Basalt enregistre ; le monde rendu au jeu a
/// tout ce qui a changé.
#[test]
fn a_game_world_keeps_its_nether_and_its_animals() {
    use basalt::nbt::Tag;
    use basalt::world::generator::{Biome, Column};
    use basalt::world::mojang::{Batch, Store};
    let dir = std::env::temp_dir().join(format!("basalt-e2e-monde-du-jeu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let data = basalt::data::GameData::load(std::path::Path::new("data")).unwrap();
    let state = |name: &str| data.default_state(name).unwrap();
    let air = state("minecraft:air");
    let game_dir = dir.join("worlds").join("jeu");
    // L'entité du jeu : compteur de sessions 3, numéro 96 (l'identifiant que le jeu lui donne)
    let sheep_id = [0u8, 0, 0, 3, 0, 0, 0, 96];
    let ghast_id = [0u8, 0, 0, 3, 0, 0, 0, 97];
    let frame_id = [0u8, 0, 0, 3, 0, 0, 0, 98];
    let prefixed = |id: &[u8]| {
        let mut k = b"actorprefix".to_vec();
        k.extend_from_slice(id);
        k
    };
    let digp = |dimension: i32| {
        let mut k = b"digp".to_vec();
        k.extend_from_slice(&0i32.to_le_bytes());
        k.extend_from_slice(&0i32.to_le_bytes());
        if dimension != 0 {
            k.extend_from_slice(&dimension.to_le_bytes());
        }
        k
    };
    {
        let emerald = state("minecraft:emerald_block");
        let rack = state("minecraft:netherrack");
        let over = Store::open(&game_dir, data.table.clone(), false).unwrap();
        let nether = Store::open_dimension(&game_dir, 1, data.table.clone(), false).unwrap();
        let mut batch = Batch::new();
        over.encode(
            0,
            0,
            &|_, y, _| if y == 10 { emerald } else { air },
            &|_, _, _| false,
            &|_, _, _, _| 1,
            &mut batch,
        );
        nether.encode(
            0,
            0,
            &|_, y, _| if y <= 30 { rack } else { air },
            &|_, _, _| false,
            &|_, _, _, _| 8,
            &mut batch,
        );
        let actor = |kind: &str, pos: (f32, f32, f32), dimension: i32| {
            basalt::nbt::write_le(&Tag::compound(vec![
                ("identifier", Tag::string(kind)),
                (
                    "Pos",
                    Tag::List(
                        5,
                        vec![Tag::Float(pos.0), Tag::Float(pos.1), Tag::Float(pos.2)],
                    ),
                ),
                (
                    "Rotation",
                    Tag::List(5, vec![Tag::Float(90.0), Tag::Float(0.0)]),
                ),
                ("Color", Tag::Byte(14)),
                ("LastDimensionId", Tag::Int(dimension)),
            ]))
        };
        batch.push((
            prefixed(&sheep_id),
            Some(actor("minecraft:sheep", (8.5, 11.0, 8.5), 0)),
        ));
        // (un cadre : Basalt ne le gère pas, il reste tel quel)
        batch.push((
            prefixed(&frame_id),
            Some(actor("minecraft:painting", (2.5, 12.0, 2.5), 0)),
        ));
        batch.push((digp(0), Some([sheep_id, frame_id].concat())));
        batch.push((
            prefixed(&ghast_id),
            Some(actor("minecraft:ghast", (8.5, 40.0, 8.5), 1)),
        ));
        batch.push((digp(1), Some(ghast_id.to_vec())));
        over.write(batch).unwrap();
        let level = Tag::compound(vec![
            ("Generator", Tag::Int(2)),
            ("RandomSeed", Tag::Long(5)),
            ("SpawnX", Tag::Int(3)),
            ("SpawnY", Tag::Int(11)),
            ("SpawnZ", Tag::Int(3)),
            ("LevelName", Tag::string("Carte du jeu")),
        ]);
        let body = basalt::nbt::write_le(&level);
        let mut raw = 10i32.to_le_bytes().to_vec();
        raw.extend_from_slice(&(body.len() as i32).to_le_bytes());
        raw.extend_from_slice(&body);
        std::fs::write(game_dir.join("level.dat"), raw).unwrap();
    }
    write_plugin(
        &dir,
        "nether",
        r#"
server.command("enfer", "lit et change le Nether", function(args, joueur)
  local n = server.getWorld("jeu_nether")
  if n == nil then joueur:sendMessage("pas de nether") return end
  joueur:sendMessage("nether " .. n:getBlock(3, 30, 3):getName() .. " " .. n:getBlock(3, 31, 3):getName())
  n:setBlock(4, 31, 4, "minecraft:glowstone")
end)
server.command("aller", "va dans le monde du jeu", function(args, joueur) joueur:setWorld("jeu") end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..30 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).into_owned();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu (reçus : {:?})", needle, seen);
    };
    // Premier démarrage : le monde du jeu est ouvert, son Nether devient le monde « jeu_nether »
    let (_, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(800));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let nether_dir = dir.join("worlds").join("jeu_nether");
    assert!(
        nether_dir.join("level.dat").exists(),
        "le Nether du jeu devient un monde de Basalt"
    );
    // Second démarrage : le Nether s'ouvre avec les autres mondes
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/enfer");
    expect_text(&mut steve, "nether minecraft:netherrack minecraft:air");
    // Steve va voir le mouton : ses environs sont chargés, Basalt réécrit leurs entités en
    // partant (sans joueur autour, la région peut avoir été rangée avant, et la base du jeu
    // garderait l'original jusqu'à la prochaine visite)
    command(&mut steve, "/aller");
    std::thread::sleep(Duration::from_millis(800));
    drop(steve);
    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();

    // Le Nether est un monde de Basalt sans base à lui : il écrit dans celle du jeu
    let level = basalt::world::mojang::read_level(&nether_dir)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            level.str_of("BasaltLinkedWorld"),
            level.get("BasaltDimension").and_then(|t| t.as_i64())
        ),
        (Some("jeu"), Some(1))
    );
    assert!(!nether_dir.join("db").exists(), "pas de copie de la base");
    let nether = Store::open_dimension(&game_dir, 1, data.table.clone(), false).unwrap();
    let mut column = Column::from_blocks(&vec![air; 256 * 384], air, Biome::Plains);
    nether
        .load(0, 0)
        .expect("chunk du Nether")
        .apply(&mut column, air);
    assert_eq!(
        data.block_name(column.get(4, 31, 4)),
        Some("minecraft:glowstone"),
        "le bloc posé dans le Nether est dans la base du jeu"
    );
    assert_eq!(
        data.block_name(column.get(3, 30, 3)),
        Some("minecraft:netherrack")
    );
    // Les animaux : le mouton repris est réécrit par Basalt à la place de l'original, le cadre
    // reste ; le ghast est repris dans le monde du Nether, pas dans le monde normal
    let over = Store::open(&game_dir, data.table.clone(), false).unwrap();
    let kinds = |s: &Store| {
        let mut k: Vec<(bool, String)> = s
            .actors_with_keys()
            .into_iter()
            .map(|(id, t)| {
                (
                    id.map(|i| i[..4] == basalt::world::mojang::ACTOR_MARK.to_be_bytes())
                        .unwrap_or(false),
                    t.str_of("identifier").unwrap_or("?").to_string(),
                )
            })
            .collect();
        k.sort();
        k
    };
    assert_eq!(
        kinds(&over),
        [
            (false, "minecraft:painting".to_string()),
            (true, "minecraft:sheep".to_string())
        ]
    );
    assert!(
        over.raw(&prefixed(&sheep_id)).is_none(),
        "l'original du mouton a laissé la place"
    );
    assert!(over.raw(&prefixed(&frame_id)).is_some());
    let sheep = over
        .actors()
        .into_iter()
        .find(|t| t.str_of("identifier") == Some("minecraft:sheep"))
        .unwrap();
    assert_eq!(
        sheep.get("Color").and_then(|t| t.as_i64()),
        Some(14),
        "le mouton rouge reste rouge"
    );
    assert_eq!(
        kinds(&nether)
            .into_iter()
            .map(|(_, k)| k)
            .collect::<Vec<_>>(),
        ["minecraft:ghast"]
    );
    assert!(
        game_dir.join("entities").join("reprises.bin").exists()
            && nether_dir.join("entities").join("reprises.bin").exists()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `/locate` : la réponse (calculée sur un fil à part) arrive dans le chat du joueur.
#[test]
fn locate_answers_in_the_chat() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-locate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("terrain-normal"), "").unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let mut steve = Client::join(addr, "Steve");
    let expect = |c: &mut Client, wanted: &str| {
        for _ in 0..40 {
            let body = c.wait_for(9);
            if String::from_utf8_lossy(&body).contains(wanted) {
                return;
            }
        }
        panic!("réponse attendue : {}", wanted);
    };
    command(&mut steve, "/locate structure village");
    expect(&mut steve, "Le village le plus proche se trouve en");
    command(&mut steve, "/locate biome desert");
    expect(&mut steve, "Le biome desert le plus proche");
    command(&mut steve, "/locate structure trial_chambers");
    expect(
        &mut steve,
        "Les chambres des épreuves les plus proches se trouvent en",
    );
    command(&mut steve, "/locate structure monument");
    expect(
        &mut steve,
        "Le monument océanique le plus proche se trouve en",
    );
    command(&mut steve, "/locate structure fortress");
    expect(&mut steve, "se cherchent depuis le Nether");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un monde créé avec le générateur d'un plugin (`world.type=plugin:archipel`) : le joueur
/// apparaît sur une île, et le type de terrain est enregistré.
#[test]
fn a_plugin_generator_shapes_the_world() {
    if !PluginManager::new(std::path::Path::new("plugins")).available() {
        return; // pas de Lua sur cette machine
    }
    let dir = std::env::temp_dir().join(format!("basalt-e2e-plugingen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Archipel").join("src").join("generators")).unwrap();
    for f in ["plugin.yml", "src/main.lua", "src/generators/archipel.lua"] {
        std::fs::copy(
            format!(
                "{}/examples/plugins/Archipel/{}",
                env!("CARGO_MANIFEST_DIR"),
                f
            ),
            dir.join("Archipel").join(f),
        )
        .unwrap();
    }
    std::fs::write(dir.join("terrain-type"), "plugin:archipel").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(300));
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(c.recv_game(false).0, 0x8f);
    c.login(2225, "Steve", false);
    c.wait_for(6);
    c.game(8, &[3, 0, 0], Some(0xff));
    c.wait_for(7);
    c.game(8, &[4, 0, 0], Some(0xff));
    let start_game = c.wait_for(11);
    let y = f32::from_le_bytes([start_game[7], start_game[8], start_game[9], start_game[10]]);
    assert!(y > 63.0 && y < 200.0, "apparition sur une île, pas à {}", y);
    c.game(69, &[6, 16], Some(0xff));
    let mut chunks = 0;
    loop {
        let (id, _) = c.recv_after_state();
        match id {
            58 => chunks += 1,
            2 => break,
            _ => {}
        }
    }
    assert_eq!(chunks, 29, "chunks dans un rayon de 3");
    drop(c);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let level = basalt::world::mojang::read_level(&dir.join("world"))
        .unwrap()
        .unwrap();
    assert_eq!(level.str_of("BasaltGenerator"), Some("plugin:archipel"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// PNJ d'un plugin (`server.spawnNpc`, `server.walkNpc`) : les joueurs les voient
/// apparaître, avancer chacun dans sa direction, puis disparaître.
#[test]
fn plugin_npcs_appear_walk_and_disappear() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-npc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let plugin = dir.join("Pnj");
    std::fs::create_dir_all(plugin.join("src")).unwrap();
    std::fs::write(
        plugin.join("plugin.yml"),
        "name: Pnj\nversion: 1.0.0\nmain: main.lua\napi: 1\n",
    )
    .unwrap();
    std::fs::write(
        plugin.join("src").join("main.lua"),
        r#"
server.command("pnj", "test", function(args, joueur)
  if args[1] == "stop" then server.removeNpcs() return end
  server.spawnNpc("Bot1", 0.5, -60, 0.5)
  server.spawnNpc("Bot2", 0.5, -60, 0.5)
  server.walkNpc("Bot1", 2, 0)
  server.walkNpc("Bot2", -2, 0)
end)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(800));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/pnj");
    // Les deux PNJ apparaissent, sous leur nom
    let mut ids = Vec::new();
    while ids.len() < 2 {
        let body = steve.wait_for(12);
        for name in [&b"Bot1"[..], &b"Bot2"[..]] {
            if body.windows(4).any(|w| w == name) {
                ids.push(body[16 + 1 + 4]);
            }
        }
    }
    // Ils avancent : des déplacements arrivent pour chacun d'eux
    let mut moved = std::collections::HashSet::new();
    let started = std::time::Instant::now();
    while moved.len() < 2 && started.elapsed() < Duration::from_secs(10) {
        let (id, body) = steve.recv_game(true);
        if (id == 18 || id == 19) && ids.contains(&body[0]) {
            moved.insert(body[0]);
        }
    }
    assert_eq!(moved.len(), 2, "les deux PNJ doivent bouger");
    // Retirés : ils disparaissent
    command(&mut steve, "/pnj stop");
    let mut gone = 0;
    let started = std::time::Instant::now();
    while gone < 2 && started.elapsed() < Duration::from_secs(10) {
        let (id, body) = steve.recv_game(true);
        if id == 14 && ids.iter().any(|i| body == vec![*i * 2]) {
            gone += 1;
        }
    }
    assert_eq!(gone, 2, "les PNJ retirés disparaissent");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Plugin privé Bots (absent du dépôt public) : `/bots 4` fait apparaître quatre bots.
/// `cargo test --test e2e bots_plugin -- --ignored`
#[test]
#[ignore]
fn bots_plugin() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("plugins")
        .join("Bots");
    if !source.join("plugin.yml").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("basalt-e2e-bots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Bots").join("src")).unwrap();
    for f in ["plugin.yml", "src/main.lua"] {
        std::fs::copy(source.join(f), dir.join("Bots").join(f)).unwrap();
    }
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(800));
    let mut steve = Client::join(addr, "Steve");
    let text = "/bots 4 4 10";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    let mut names = std::collections::HashSet::new();
    let started = std::time::Instant::now();
    while names.len() < 4 && started.elapsed() < Duration::from_secs(10) {
        let (id, body) = steve.recv_game(true);
        if id == 12 {
            for n in ["Bot1", "Bot2", "Bot3", "Bot4"] {
                if body.windows(4).any(|w| w == n.as_bytes()) {
                    names.insert(n);
                }
            }
        }
    }
    assert_eq!(names.len(), 4, "quatre bots visibles");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coût des PNJ sur un vrai terrain : 50 bots qui partent loin, terrain généré à la volée.
/// `cargo test --test e2e bots_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn bots_cost() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("plugins")
        .join("Bots");
    if !source.join("plugin.yml").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("basalt-e2e-botscost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Bots").join("src")).unwrap();
    for f in ["plugin.yml", "src/main.lua"] {
        std::fs::copy(source.join(f), dir.join("Bots").join(f)).unwrap();
    }
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    std::fs::write(dir.join("terrain-normal"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(800));
    let mut steve = Client::join(addr, "Steve");
    basalt::timings::enable();
    let text = "/bots 50 10 400";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(100));
    }
    for line in basalt::timings::report(&[])
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("PNJ") || l.contains("Tick complet"))
    {
        eprintln!("{}", line);
    }
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Chat : les opérateurs écrivent en couleur (& ou §), les autres non ; les messages partent
/// comme messages du serveur, que le jeu ne passe pas à son filtre de grossièretés.
#[test]
fn operators_write_in_colour() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-couleurs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    let chat = |c: &mut Client, who: &str, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(who.len() as u8);
        body.extend_from_slice(who.as_bytes());
        let bytes = text.as_bytes();
        body.push(bytes.len() as u8);
        body.extend_from_slice(bytes);
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let expect = |c: &mut Client, needle: &str| {
        for _ in 0..300 {
            let body = c.wait_for(9);
            if body.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                assert_eq!(body[2], 0, "message envoyé comme texte du serveur (type 0)");
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    chat(&mut steve, "Steve", "&aSalut §ctout le monde, R&D");
    expect(&mut steve, "<Steve§r> §aSalut §ctout le monde, R&D");
    chat(&mut alex, "Alex", "&aSalut §ctoi");
    expect(&mut steve, "<Alex§r> &aSalut ctoi");
    drop(steve);
    drop(alex);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Des animaux apparaissent sur l'herbe autour du joueur, et se promènent.
#[test]
fn animals_appear_and_wander() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-animaux-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("animaux"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let started = std::time::Instant::now();
    let mut animal = None;
    let mut moved = false;
    // (Large délai : machine chargée par les autres tests ; la boucle s'arrête dès que c'est vu)
    let (mut x, mut last_step) = (0.5f32, std::time::Instant::now());
    while (animal.is_none() || !moved) && started.elapsed() < Duration::from_secs(90) {
        // Un chunk sur dix reçoit un troupeau : si le hasard n'en a mis aucun autour du point
        // d'apparition, Steve marche vers des chunks neufs (demi-bloc par demi-bloc)
        if animal.is_none()
            && started.elapsed() > Duration::from_secs(8)
            && last_step.elapsed() >= Duration::from_millis(100)
        {
            last_step = std::time::Instant::now();
            x += 0.5;
            steve.walk_to(x, 0.5);
        }
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(200)) {
            if id == 13 {
                for kind in [
                    "minecraft:cow",
                    "minecraft:pig",
                    "minecraft:sheep",
                    "minecraft:chicken",
                ] {
                    if body.windows(kind.len()).any(|w| w == kind.as_bytes()) {
                        animal = Some(body[0]);
                    }
                }
            }
            // Il bouge tôt ou tard (promenade)
            if id == 18 && animal.is_some() {
                moved = true;
            }
        }
    }
    assert!(animal.is_some(), "un animal doit apparaître");
    assert!(moved, "les animaux se déplacent");
    // Enregistrés avec le monde à l'arrêt du serveur, puis rechargés
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    // Rangés par région (entities/r.<x>.<z>.json), comme le jeu les range avec leur chunk
    let saved: String = std::fs::read_dir(dir.join("world").join("entities"))
        .expect("dossier entities créé")
        .filter_map(|e| e.ok())
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect();
    assert!(
        saved.contains("minecraft:") && saved.contains("\"populated\""),
        "{}",
        &saved[..saved.len().min(200)]
    );
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut alex = Client::join(addr, "Alex");
    let started = std::time::Instant::now();
    let mut again = false;
    // (si Steve a dû marcher pour en trouver, Alex refait le même chemin)
    let (mut ax, mut last_step) = (0.5f32, std::time::Instant::now());
    while !again && started.elapsed() < Duration::from_secs(if x > 0.5 { 120 } else { 20 }) {
        if ax < x && last_step.elapsed() >= Duration::from_millis(100) {
            last_step = std::time::Instant::now();
            ax += 0.5;
            alex.walk_to(ax, 0.5);
        }
        if let Some((id, _)) = alex.poll_game(Duration::from_millis(200)) {
            again = id == 13;
        }
    }
    assert!(again, "les animaux enregistrés reviennent");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
}

/// L'ancien fichier unique (`mobs.json`) est converti en régions, et ses animaux reviennent.
#[test]
fn old_mobs_file_is_converted() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-ancien-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("animaux"), "").unwrap();
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    // Un lapin (jamais tiré au sort en terrain plat) près du point d'apparition, une autre très loin (région à part)
    std::fs::write(
        dir.join("world").join("mobs.json"),
        r#"{"mobs":[{"kind":"minecraft:rabbit","x":2.5,"y":-60,"z":2.5},{"kind":"minecraft:pig","x":5000.5,"y":-60,"z":5000.5}],"chunks":["0,0"]}"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let started = std::time::Instant::now();
    let mut rabbit = false;
    while !rabbit && started.elapsed() < Duration::from_secs(20) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(500)) {
            rabbit |= body.windows(16).any(|w| w == b"minecraft:rabbit");
        }
    }
    // (Le cochon lointain, lui, reste dans sa région : vérifié dans le fichier à la fin. Des
    // troupeaux neufs peuvent apparaître autour du joueur : on ne compte pas les cochons.)
    assert!(rabbit, "le lapin convertie revient près du joueur");
    // Le joueur s'éloigne : le lapin retourne dans sa région (le jeu la retire) ; il revient : elle aussi
    // (Rend vrai si un lapin est apparue en chemin)
    let walk = |c: &mut Client, from: f32, to: f32| {
        let steps = ((to - from).abs() / 4.0).ceil() as i32;
        let mut seen = false;
        for i in 1..=steps {
            let x = from + (to - from) * i as f32 / steps as f32;
            c.walk_to(x, 0.5);
            if let Some((13, body)) = c.poll_game(Duration::from_millis(50)) {
                seen |= body.windows(16).any(|w| w == b"minecraft:rabbit");
            }
        }
        seen
    };
    // (Loin, le lapin quitte la mémoire : il n'est plus montré ; il ne peut être renvoyé au
    // retour que s'il a été rangé puis ressorti de sa région)
    walk(&mut steve, 0.5, 300.5);
    for _ in 0..6 {
        let _ = steve.poll_game(Duration::from_millis(500));
    }
    let mut back = walk(&mut steve, 300.5, 0.5);
    let started = std::time::Instant::now();
    while !back && started.elapsed() < Duration::from_secs(15) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(500)) {
            back |= body.windows(16).any(|w| w == b"minecraft:rabbit");
        }
    }
    assert!(back, "le lapin revient avec le joueur");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let world = dir.join("world");
    assert!(!world.join("mobs.json").exists() && world.join("mobs.json.ancien").exists());
    let far = std::fs::read_to_string(world.join("entities").join("r.9.9.json"))
        .expect("région du cochon");
    assert!(far.contains("minecraft:pig"), "{}", far);
    let near = std::fs::read_to_string(world.join("entities").join("r.0.0.json"))
        .expect("région de le lapin");
    assert!(
        near.contains("minecraft:rabbit") && near.contains("\"0,0\""),
        "{}",
        near
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `/summon` fait apparaître un animal (même sans animaux naturels), et refuse les inconnus.
#[test]
fn summon_makes_an_animal_appear() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-summon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let wait_for = |c: &mut Client, text: Option<&str>, kind: Option<&[u8]>| {
        let (mut said, mut shown) = (text.is_none(), kind.is_none());
        let started = std::time::Instant::now();
        while !(said && shown) && started.elapsed() < Duration::from_secs(10) {
            if let Some((id, body)) = c.poll_game(Duration::from_millis(300)) {
                said |= id == 9
                    && text
                        .map(|t| String::from_utf8_lossy(&body).contains(t))
                        .unwrap_or(false);
                shown |= id == 13
                    && kind
                        .map(|k| body.windows(k.len()).any(|w| w == k))
                        .unwrap_or(false);
            }
        }
        (said, shown)
    };
    command(
        &mut steve,
        "/summon minecraft:horse ~2 ~ ~2 minecraft:entity_born",
    );
    assert_eq!(
        wait_for(
            &mut steve,
            Some("Objet invoqué : horse"),
            Some(b"minecraft:horse")
        ),
        (true, true)
    );
    command(&mut steve, "/summon mooshroom");
    assert_eq!(
        wait_for(
            &mut steve,
            Some("Objet invoqué : mooshroom"),
            Some(b"minecraft:mooshroom")
        ),
        (true, true)
    );
    command(&mut steve, "/summon licorne");
    assert_eq!(
        wait_for(&mut steve, Some("ne sait pas encore"), None),
        (true, true)
    );
    // En selle : un clic droit sur un âne adulte, main vide, le lie au joueur (SetActorLink,
    // type 1) ; « descendre » (Interact, action 3) le délie (type 0)
    command(&mut steve, "/summon donkey ~-2 ~ ~-2");
    let mut donkey = None;
    let started = std::time::Instant::now();
    while donkey.is_none() && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(16).any(|w| w == b"minecraft:donkey") {
                donkey = Some(body[1]);
            }
        }
    }
    let donkey = donkey.expect("l'âne invoqué est montré");
    let mut click = vec![0x00, 0x03, 0x00, donkey, 0x00];
    click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    steve.game(30, &click, Some(0xff));
    let link = |c: &mut Client| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some((41, body)) = c.poll_game(Duration::from_millis(300)) {
                return Some(body);
            }
        }
        None
    };
    let on = link(&mut steve).expect("lien de monture reçu");
    assert_eq!(
        (on[0], on[2]),
        (donkey * 2, 1),
        "monture, puis type « cavalier » : {:?}",
        on
    );
    steve.game(
        33,
        &[3, donkey, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Some(0xff),
    );
    let off = link(&mut steve).expect("lien retiré à la descente");
    assert_eq!(off[2], 0, "type « retiré » : {:?}", off);
    // Laisse : une vache attachée au joueur (données « tenue par » mises à jour), puis
    // détachée main vide (la laisse tombe par terre)
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/give @s lead");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon cow ~1 ~ ~-3");
    let mut cow = None;
    let started = std::time::Instant::now();
    while cow.is_none() && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(13).any(|w| w == b"minecraft:cow") {
                cow = Some(body[1]);
            }
        }
    }
    let cow = cow.expect("vache montrée");
    // (La laisse est dans le premier emplacement, celui qu'il tient)
    let mut click = vec![0x00, 0x03, 0x00, cow, 0x00];
    click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    steve.game(30, &click, Some(0xff));
    let wait = |c: &mut Client, id: u32, first: u8| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some((got, body)) = c.poll_game(Duration::from_millis(300)) {
                if got == id && body.first() == Some(&first) {
                    return true;
                }
            }
        }
        false
    };
    assert!(
        wait(&mut steve, 39, cow),
        "la vache est tenue en laisse (données mises à jour)"
    );
    steve.game(30, &click, Some(0xff));
    assert!(wait(&mut steve, 39, cow), "détachée");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Parti en selle : ses données (objets, position) sont gardées, debout à la place de sa monture.
#[test]
fn leaving_while_riding_keeps_player_data() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-selle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/give @s diamond 5");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon donkey ~-2 ~ ~-2");
    let mut donkey = None;
    let started = std::time::Instant::now();
    while donkey.is_none() && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(16).any(|w| w == b"minecraft:donkey") {
                donkey = Some(body[1]);
            }
        }
    }
    let donkey = donkey.expect("âne montré");
    let mut click = vec![0x00, 0x03, 0x00, donkey, 0x00];
    click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    steve.game(30, &click, Some(0xff));
    let started = std::time::Instant::now();
    let mut linked = false;
    while !linked && started.elapsed() < Duration::from_secs(5) {
        linked = matches!(steve.poll_game(Duration::from_millis(300)), Some((41, _)));
    }
    assert!(linked, "en selle");
    // Son jeu annonce une position sous la monture (comme en selle) : Alex le voit pourtant
    // assis sur l'âne (posé en y = -60, siège à 2,175 au-dessus)
    steve.walk_to(-1.5, -1.5);
    let started = std::time::Instant::now();
    let mut seated = false;
    while !seated && started.elapsed() < Duration::from_secs(5) {
        steve.walk_to(-1.5, -1.5);
        if let Some((18, body)) = alex.poll_game(Duration::from_millis(100)) {
            let y = f32::from_le_bytes([body[6], body[7], body[8], body[9]]);
            seated = (y - (-60.0 + 2.175)).abs() < 0.05;
        }
    }
    assert!(seated, "Alex voit Steve sur le siège de l'âne");
    // Puis il part (son jeu le fait d'abord descendre, comme en vrai)
    steve.walk_to(3.5, 3.5);
    std::thread::sleep(Duration::from_millis(300));
    steve.game(
        33,
        &[3, donkey, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Some(0xff),
    );
    std::thread::sleep(Duration::from_millis(200));
    steve.send(&[0x15]);
    std::thread::sleep(Duration::from_millis(1500));
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let saved = basalt::player::PlayerData::load(&dir, "Steve")
        .expect("fichier lisible")
        .expect("Steve enregistré");
    // Debout à la place de l'âne (invoqué en -1,5 ; -60 ; -1,5, il a pu faire quelques pas
    // avant qu'on monte), pas là où son jeu le disait (3,5 ; 3,5)
    let p = saved.human.pos;
    assert!(
        (p.0 + 1.5).abs() < 2.0 && (p.2 + 1.5).abs() < 2.0 && (p.1 - (-60.0 + 1.62)).abs() < 0.6,
        "position enregistrée : {:?}",
        p
    );
    assert!(
        saved.items.iter().any(|i| i.2.contains("diamond")),
        "ses objets sont gardés : {:?}",
        saved.items
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Deux chevaux apprivoisés nourris d'une carotte dorée ont un poulain.
#[test]
fn tamed_horses_have_a_foal() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-poulain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/give @s golden_carrot 4");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon horse ~2 ~ ~2 minecraft:on_tame");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon horse ~-2 ~ ~2 minecraft:on_tame");
    let mut horses: Vec<u8> = Vec::new();
    let started = std::time::Instant::now();
    while horses.len() < 2 && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(15).any(|w| w == b"minecraft:horse") && !horses.contains(&body[1]) {
                horses.push(body[1]);
            }
        }
    }
    assert_eq!(horses.len(), 2, "deux chevaux montrés");
    for h in &horses {
        let mut click = vec![0x00, 0x03, 0x00, *h, 0x00];
        click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        steve.game(30, &click, Some(0xff));
        std::thread::sleep(Duration::from_millis(200));
    }
    let (mut foal, mut orb) = (false, false);
    let started = std::time::Instant::now();
    while !(foal && orb) && started.elapsed() < Duration::from_secs(40) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            foal |= body.windows(15).any(|w| w == b"minecraft:horse") && !horses.contains(&body[1]);
            orb |= body.windows(16).any(|w| w == b"minecraft:xp_orb");
        }
    }
    assert!(foal, "un poulain est né");
    assert!(
        orb,
        "l'éleveur gagne de l'expérience (une orbe tombe à la naissance)"
    );
    // Né apprivoisé : enregistré comme tel à l'arrêt
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let saved: String = std::fs::read_dir(dir.join("world").join("entities"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .collect();
    let tamed = saved.matches("\"tamed\":true").count();
    assert_eq!(
        tamed, 3,
        "les deux parents et le poulain sont apprivoisés : {}",
        saved
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cheval sauvage apprivoisé en le montant (comme ceux qui apparaissent dans la nature), puis
/// nourri d'une carotte dorée avec un autre cheval apprivoisé : un poulain naît.
#[test]
fn horses_tamed_by_riding_have_a_foal() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-dresses-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    // (Le cheval sauvage gambade avec son cavalier : le joueur le rejoint ensuite d'un pas)
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
        // (Les commandes trop rapprochées sont limitées)
        std::thread::sleep(Duration::from_millis(1300));
    };
    let click = |c: &mut Client, h: u8| {
        let mut click = vec![0x00, 0x03, 0x00, h, 0x00];
        click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        c.game(30, &click, Some(0xff));
    };
    // Positions annoncées des chevaux ; nouveaux chevaux vus ; événements (cœurs, refus)
    let mut seen: std::collections::HashMap<u8, (f32, f32)> = std::collections::HashMap::new();
    let mut horses: Vec<u8> = Vec::new();
    let mut here = (0.5f32, 0.5f32);
    let mut last_step = std::time::Instant::now();
    // Écoute un moment (et continue d'envoyer ses mouvements, sinon le serveur le croit figé) ;
    // rend les événements reçus (cheval, numéro)
    let mut listen = |c: &mut Client,
                      ms: u64,
                      seen: &mut std::collections::HashMap<u8, (f32, f32)>,
                      horses: &mut Vec<u8>,
                      here: (f32, f32)| {
        let mut events = Vec::new();
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(ms) {
            match c.poll_game(Duration::from_millis(50)) {
                Some((13, body)) if body.windows(15).any(|w| w == b"minecraft:horse") => {
                    if !horses.contains(&body[1]) {
                        horses.push(body[1]);
                    }
                }
                Some((18, body)) => {
                    let f = |i: usize| {
                        f32::from_le_bytes([body[i], body[i + 1], body[i + 2], body[i + 3]])
                    };
                    seen.insert(body[0], (f(2), f(10)));
                }
                Some((27, body)) if body.len() > 1 => events.push((body[0], body[1])),
                _ => {}
            }
            if last_step.elapsed() > Duration::from_secs(1) {
                c.walk_to(here.0, here.1);
                last_step = std::time::Instant::now();
            }
        }
        events
    };
    command(&mut steve, "/summon horse ~2 ~ ~2");
    listen(&mut steve, 1500, &mut seen, &mut horses, here);
    let wild = *horses.first().expect("cheval montré");
    // Amadoué : dix pommes dorées (patience au maximum), puis monté jusqu'au dressage
    command(&mut steve, "/give @s golden_apple 10");
    for _ in 0..10 {
        click(&mut steve, wild);
        std::thread::sleep(Duration::from_millis(60));
    }
    command(&mut steve, "/clear @s");
    click(&mut steve, wild);
    let started = std::time::Instant::now();
    let mut tamed = false;
    // Dernière nouvelle du dressage : sans rien pendant huit secondes (un essai en prend cinq
    // au plus), c'est que le clic n'a pas mis le joueur en selle (machine chargée, cheval
    // parti se promener) : on le rejoint et on remonte
    let mut news = std::time::Instant::now();
    while !tamed && started.elapsed() < Duration::from_secs(90) {
        if news.elapsed() > Duration::from_secs(8) {
            if let Some((x, z)) = seen.get(&wild) {
                here = (*x + 1.0, *z);
                steve.walk_to(here.0, here.1);
            }
            click(&mut steve, wild);
            news = std::time::Instant::now();
        }
        for (h, event) in listen(&mut steve, 200, &mut seen, &mut horses, here) {
            tamed |= h == wild && event == 7;
            if h == wild && (event == 6 || event == 7) {
                news = std::time::Instant::now();
            }
            if h == wild && event == 6 {
                // Jeté à terre : on le rejoint et on remonte
                if let Some((x, z)) = seen.get(&wild) {
                    here = (*x + 1.0, *z);
                    steve.walk_to(here.0, here.1);
                }
                click(&mut steve, wild);
            }
        }
    }
    assert!(tamed, "cheval apprivoisé en le montant");
    steve.game(33, &[3, wild, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    listen(&mut steve, 1000, &mut seen, &mut horses, here);
    // Un second cheval, apprivoisé, juste à côté du premier
    let (x, z) = seen.get(&wild).copied().unwrap_or((2.5, 2.5));
    here = (x + 1.0, z);
    steve.walk_to(here.0, here.1);
    command(
        &mut steve,
        &format!(
            "/summon horse {:.1} -60 {:.1} minecraft:on_tame",
            x + 1.5,
            z
        ),
    );
    listen(&mut steve, 1500, &mut seen, &mut horses, here);
    let other = *horses
        .iter()
        .find(|h| **h != wild)
        .expect("second cheval montré");
    command(&mut steve, "/give @s golden_carrot 4");
    for h in [wild, other] {
        click(&mut steve, h);
        std::thread::sleep(Duration::from_millis(200));
    }
    let started = std::time::Instant::now();
    let mut foal = false;
    while !foal && started.elapsed() < Duration::from_secs(60) {
        listen(&mut steve, 300, &mut seen, &mut horses, here);
        foal = horses.iter().any(|h| *h != wild && *h != other);
    }
    assert!(foal, "un poulain est né");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une vache attirée par du blé franchit un muret d'un bloc (elle saute la marche).
#[test]
fn animals_climb_one_block() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-marche-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Un muret d'un bloc de haut entre la vache et le joueur, qui tient du blé
    command(&mut steve, "/fill -6 -60 4 6 -60 4 stone");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/give @s wheat");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon cow 0.5 -60 7.5");
    let mut cow = None;
    let mut crossed = false;
    let started = std::time::Instant::now();
    while !crossed && started.elapsed() < Duration::from_secs(20) {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(300)) {
            if id == 13 && body.windows(13).any(|w| w == b"minecraft:cow") {
                cow = Some(body[1]);
            }
            if id == 18 && cow.is_some() && body.first() == cow.as_ref() {
                let z = f32::from_le_bytes([body[10], body[11], body[12], body[13]]);
                crossed = z < 4.0;
            }
        }
    }
    assert!(cow.is_some(), "vache montrée");
    assert!(crossed, "la vache a sauté le muret");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dans l'eau : une vache flotte, le corps dans l'eau et la tête dehors ; un zombie coule et
/// se retrouve au fond (où il finira par se noyer).
#[test]
fn animals_float_and_zombies_sink() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-eau-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Un bassin de pierre rempli d'eau sur cinq blocs de profondeur : le fond est à y = -60,
    // la surface de l'eau à y = -54
    command(&mut steve, "/fill 2 -60 2 8 -55 8 stone");
    std::thread::sleep(Duration::from_millis(600));
    command(&mut steve, "/fill 3 -60 3 7 -55 7 water");
    std::thread::sleep(Duration::from_millis(600));
    command(&mut steve, "/summon cow 4.5 -54 4.5");
    command(&mut steve, "/summon zombie 6.5 -54 6.5");
    let (mut cow, mut zombie) = (None, None);
    let (mut cow_y, mut zombie_y) = (Vec::new(), Vec::new());
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(200)) {
            if id == 13 && body.windows(13).any(|w| w == b"minecraft:cow") {
                cow = Some(body[1]);
            }
            if id == 13 && body.windows(16).any(|w| w == b"minecraft:zombie") {
                zombie = Some(body[1]);
            }
            if id == 18 && body.len() >= 14 {
                let y = f32::from_le_bytes([body[6], body[7], body[8], body[9]]);
                if body.first() == cow.as_ref() {
                    cow_y.push(y);
                } else if body.first() == zombie.as_ref() {
                    zombie_y.push(y);
                }
            }
        }
    }
    assert!(cow.is_some() && zombie.is_some(), "vache et zombie montrés");
    let zombie_last = zombie_y.last().copied().unwrap_or(-54.0);
    assert!(
        zombie_last < -59.5,
        "le zombie a coulé et reste au fond, tête sous l'eau (y = {})",
        zombie_last
    );
    // (surface à -54 ; une vache mesure 1,3 bloc : plus de la moitié sous l'eau, la tête dehors.
    // Elle peut ensuite nager jusqu'au bord et s'y hisser.)
    let lowest = cow_y.iter().cloned().fold(f32::MAX, f32::min);
    let floating = cow_y
        .iter()
        .filter(|y| (-54.95..=-54.5).contains(*y))
        .count();
    assert!(
        lowest > -55.0,
        "la vache ne coule pas (au plus bas : {})",
        lowest
    );
    assert!(floating >= 15, "la vache flotte le corps dans l'eau, pas posée sur la surface ({} positions à cette profondeur : {:?})", floating, cow_y);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Âne apprivoisé : un coffre posé sur son dos, puis, en selle, la touche d'inventaire ouvre
/// le sien (écran de monture, selle et armure plus 15 cases de coffre). Un mouton teint
/// change de couleur.
#[test]
fn donkey_chest_and_dyed_sheep() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-coffre-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let find = |c: &mut Client, kind: &[u8]| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Some((13, body)) = c.poll_game(Duration::from_millis(300)) {
                if body.windows(kind.len()).any(|w| w == kind) {
                    return Some(body[1]);
                }
            }
        }
        None
    };
    let wait = |c: &mut Client, id: u32| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some((got, body)) = c.poll_game(Duration::from_millis(200)) {
                if got == id {
                    return Some(body);
                }
            }
        }
        None
    };
    let click = |c: &mut Client, h: u8| {
        let mut click = vec![0x00, 0x03, 0x00, h, 0x00];
        click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        c.game(30, &click, Some(0xff));
    };
    // Mouton teint en rouge (couleur 14)
    command(&mut steve, "/summon sheep ~2 ~ ~2");
    let sheep = find(&mut steve, b"minecraft:sheep").expect("mouton montré");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/give @s red_dye");
    std::thread::sleep(Duration::from_millis(800));
    click(&mut steve, sheep);
    let data = wait(&mut steve, 39).expect("données du mouton mises à jour");
    assert_eq!(data[0], sheep);
    assert!(
        data.windows(4).any(|w| w == [3, 0, 0, 14]),
        "couleur 14 (rouge) : {:?}",
        data
    );
    // Âne apprivoisé, coffre sur le dos
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/clear @s");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon donkey ~-2 ~ ~2 minecraft:on_tame");
    let donkey = find(&mut steve, b"minecraft:donkey").expect("âne montré");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/give @s chest");
    std::thread::sleep(Duration::from_millis(800));
    click(&mut steve, donkey);
    assert!(
        wait(&mut steve, 39).is_some(),
        "coffre posé (indicateurs mis à jour)"
    );
    // En selle (main vide), puis la touche d'inventaire
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/clear @s");
    std::thread::sleep(Duration::from_millis(800));
    click(&mut steve, donkey);
    assert!(wait(&mut steve, 41).is_some(), "en selle");
    steve.game(
        33,
        &[6, donkey, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Some(0xff),
    );
    // Comme le jeu officiel : le paquet des cases d'équipement ouvre l'écran à lui seul
    let equip = wait(&mut steve, 81).expect("cases d'équipement envoyées");
    assert_eq!(
        (equip[0], equip[1]),
        (2, 12),
        "fenêtre 2, écran de monture : {:?}",
        &equip[..4]
    );
    assert!(
        equip.windows(16).any(|w| w == b"minecraft:saddle"),
        "la selle parmi les objets acceptés"
    );
    // Âne avec coffre : une seule liste, la selle en case 0 puis les 15 cases du coffre
    let content = wait(&mut steve, 49).expect("contenu envoyé");
    assert_eq!(
        (content[0], content[1]),
        (2, 16),
        "selle et 15 cases de coffre : {:?}",
        &content[..4]
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugin_items_are_declared_to_the_game() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-custom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "rubis",
        r#"
server.items.create("e2e:rubis", { name = "Rubis du test", icon = "emerald", maxStack = 16, category = "nature", group = "Gemmes du test" })
server.items.create("e2e:secret", { name = "Secret", creative = false })
server.blocks.create("e2e:pousse", { stages = { "wheat_stage_0", "wheat_stage_7" }, solid = false, transparent = true, needsFloor = true })
server.blocks.create("e2e:tronc", { texture = "log_oak", rotation = "axis" })
server.blocks.create("e2e:minerai", { name = "Minerai du test", texture = "diamond_block", hardness = 3, light = 7, drops = { ["e2e:rubis"] = 2 } })
server.items.create("e2e:galette", { name = "Galette", icon = "bread", food = 8, saturation = 9.6 })
pcall(server.items.create, "minecraft:faux", { name = "Refusé" })
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    // Connexion pas à pas, pour lire la liste des objets envoyée après StartGame
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(c.recv_game(false).0, 0x8f);
    c.login(2225, "Steve", false);
    c.wait_for(6);
    c.game(8, &[3, 0, 0], Some(0xff));
    c.wait_for(7);
    c.game(8, &[4, 0, 0], Some(0xff));
    // Le bloc du plugin est déclaré dans l'entrée dans le monde, avec son image
    let start_game = c.wait_for(11);
    let declared = |needle: &[u8]| start_game.windows(needle.len()).any(|w| w == needle);
    assert!(
        declared(b"e2e:minerai")
            && declared(b"minecraft:material_instances")
            && declared(b"diamond_block")
            && declared(b"vanilla_block_data"),
        "bloc du plugin absent de StartGame"
    );
    // Les blocs à états déclarent leur propriété et une condition par état
    assert!(
        declared(b"basalt:stage")
            && declared(b"basalt:axis")
            && declared(b"q.block_state('basalt:axis') == 2")
            && declared(b"minecraft:transformation")
    );
    let registry = c.wait_for(162);
    let has = |needle: &[u8]| registry.windows(needle.len()).any(|w| w == needle);
    assert!(
        has(b"e2e:minerai"),
        "l'objet qui pose le bloc manque à la liste"
    );
    // Les objets du jeu sont toujours là, ceux du plugin les suivent avec leurs composants
    assert!(has(b"minecraft:apple"), "la liste du jeu a disparu");
    assert!(
        has(b"e2e:rubis") && has(b"Rubis du test") && has(b"emerald"),
        "objet du plugin absent de la liste"
    );
    assert!(has(b"e2e:galette") && has(b"minecraft:food") && has(b"nutrition"));
    assert!(
        !has(b"minecraft:faux"),
        "un plugin ne crée rien sous le nom du jeu"
    );
    // Le nombre en tête compte les nouveaux venus
    let mut pos = 0;
    let count = read_varu32(&registry, &mut pos).unwrap();
    assert!(count > 2000, "{} objets annoncés", count);
    // Le menu créatif : celui du jeu, plus le groupe du plugin et ses objets (sauf l'objet caché)
    c.game(69, &[8, 16], Some(0xff));
    let menu = c.wait_for(145);
    let has = |needle: &[u8]| menu.windows(needle.len()).any(|w| w == needle);
    assert!(
        has(b"itemGroup.name.planks") && has(b"Gemmes du test"),
        "groupe du plugin absent du menu créatif"
    );
    let mut pos = 0;
    assert_eq!(
        read_varu32(&menu, &mut pos),
        Some(124 + 5),
        "les trois blocs, le groupe nommé et celui de la galette"
    );
    // (le bloc y figure avec son identifiant réseau : le hachage de son nom)
    let hash = basalt::bedrock::block_hash("e2e:minerai");
    let mut w = Vec::new();
    write_varu32(&mut w, hash);
    assert!(
        menu.windows(w.len()).any(|x| x == &w[..]),
        "bloc du plugin absent du menu créatif"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugin_creatures_appear_with_their_own_values() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-creature-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "vache",
        r#"
server.entities.create("e2e:vache_doree", {
  looks = "minecraft:cow", name = "Vache du test", health = 40, scale = 2,
  drops = { ["minecraft:gold_ingot"] = { 1, 3 } }, xp = 5,
})
pcall(server.entities.create, "e2e:sans_modele", { health = 5 })
server.entities.create("e2e:gardien", { looks = "minecraft:iron_golem", ownModel = true, width = 0.9, height = 2 })
local Arrivee = {}
function Arrivee:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  server.entities.spawn("e2e:vache_doree", x + 2, y, z)
  server.entities.spawn("e2e:gardien", x - 2, y, z)
end
server.registerEvents(Arrivee)
-- Les écouteurs voient la créature apparaître, avec sa sorte et sa vie, et peuvent agir sur elle
local Garde = {}
function Garde:onCreatureSpawn(event)
  local creature = event:getEntity()
  if creature:getType() == "e2e:vache_doree" and creature:isCustom() and creature:getLooks() == "minecraft:cow" then
    creature:setNameTag("Vue par le plugin, vie " .. math.floor(creature:getHealth()))
  end
end
function Garde:onCreatureDamage(event)
  local creature = event:getEntity()
  if creature:getType() == "e2e:vache_doree" and event:getDamager() then
    event:setDamage(3)
    creature:setNameTag("Touchée, reste " .. math.floor(creature:getHealth() - event:getDamage()))
  end
end
server.registerEvents(Garde)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    // Une vache du jeu, à la vie de la fiche, renommée par l'écouteur du plugin
    let (mut seen, mut renamed, mut own) = (false, false, false);
    let mut cow = 0u32;
    for _ in 0..3000 {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        if id == 13 && (has(b"Vache du test") || has(b"Vue par le plugin")) {
            // (identifiant unique, puis identifiant d'exécution : celui qu'on vise)
            let mut pos = 0;
            read_varu32(&body, &mut pos).unwrap();
            cow = read_varu32(&body, &mut pos).unwrap();
            assert!(has(b"minecraft:cow"), "elle garde l'apparence de la vache");
            // Sa vie : 40, celle de la fiche (attribut de santé, en flottants petit-boutistes)
            assert!(has(&40.0f32.to_le_bytes()), "vie de la fiche absente");
            seen = true;
        }
        renamed |= has("Vue par le plugin, vie 40".as_bytes());
        // Celle dont l'apparence vient du pack est annoncée sous son propre nom, pas en golem
        if id == 13 && has(b"e2e:gardien") {
            assert!(!has(b"minecraft:iron_golem"));
            own = true;
        }
        if seen && renamed && own {
            break;
        }
    }
    assert!(seen, "la créature du plugin n'est jamais apparue");
    assert!(
        renamed,
        "l'écouteur CreatureSpawnEvent n'a pas renommé la créature"
    );
    assert!(
        own,
        "la créature à l'apparence du pack n'est jamais apparue sous son nom"
    );
    // Un coup : l'écouteur ramène les dégâts à 3 et affiche la vie restante au-dessus d'elle,
    // chez un joueur qui la voit déjà
    let mut attack = vec![0x00, 0x03, 0x00];
    write_varu32(&mut attack, cow);
    attack.push(0x01);
    attack.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    c.game(30, &attack, Some(0xff));
    // Indicateurs (donnée 0) en tête d'un SetActorData : le nom n'est montré de loin que si
    // le jeu reçoit les indicateurs 14 (nom affichable) et 15 (toujours affiché)
    fn first_flags(body: &[u8]) -> Option<i64> {
        fn uvar(b: &[u8], at: &mut usize) -> Option<u64> {
            let mut v = 0u64;
            for shift in (0..70).step_by(7) {
                let x = *b.get(*at)?;
                *at += 1;
                v |= ((x & 0x7f) as u64) << shift;
                if x & 0x80 == 0 {
                    return Some(v);
                }
            }
            None
        }
        let mut at = 0;
        uvar(body, &mut at)?;
        if uvar(body, &mut at)? == 0 || uvar(body, &mut at)? != 0 || uvar(body, &mut at)? != 7 {
            return None;
        }
        at += 1;
        let z = uvar(body, &mut at)?;
        Some((z >> 1) as i64 ^ -((z & 1) as i64))
    }
    let mut told = false;
    for _ in 0..3000 {
        let (id, body) = c.recv_game(true);
        if id == 39
            && body
                .windows(18)
                .any(|w| w == "Touchée, reste 37".as_bytes())
        {
            let f = first_flags(&body).expect("le nouveau nom arrive sans les indicateurs");
            assert!(
                f & (1 << 14) != 0 && f & (1 << 15) != 0,
                "nom de créature pas montré de loin (indicateurs {f:#x})"
            );
            told = true;
            break;
        }
    }
    assert!(
        told,
        "le nom changé par CreatureDamageEvent n'est pas arrivé au joueur"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hostile_creatures_attack_players_in_survival() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-hostile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "ogre",
        r#"
server.entities.create("e2e:ogre", { looks = "minecraft:cow", name = "Ogre du test", hostile = true, attackDamage = 4, sight = 12 })
local Arrivee = {}
function Arrivee:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  server.entities.spawn("e2e:ogre", x + 1, y, z)
  event:getPlayer():setGamemode(0)
end
function Arrivee:onPlayerDeath(event)
  server.setMotd(event:getDeathMessage())
end
server.registerEvents(Arrivee)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    // Personne ne frappe l'ogre : un événement « blessé » (2) ne peut venir que du joueur
    let is_hurt = |id: u32, body: &[u8]| {
        let mut pos = 0;
        id == 27 && read_varu32(body, &mut pos).is_some() && body.get(pos) == Some(&2)
    };
    // Le plugin met le joueur en survie à son arrivée : l'ogre vient le frapper
    let mut hurt = false;
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        if is_hurt(id, &body) {
            hurt = true;
            break;
        }
    }
    assert!(
        hurt,
        "la créature hostile n'a jamais frappé le joueur en survie"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn monsters_appear_at_night_and_zombies_burn_by_day() {
    // La nuit : un monstre apparaît de lui-même autour d'un joueur en survie
    let dir = std::env::temp_dir().join(format!("basalt-e2e-nuit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("monstres"), "").unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let survival = r#"
local Arrivee = {}
function Arrivee:onPlayerJoin(event) event:getPlayer():setGamemode(0) end
server.registerEvents(Arrivee)
"#;
    write_plugin(&dir, "survie", survival).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut monster = false;
    let until = std::time::Instant::now() + Duration::from_secs(40);
    while std::time::Instant::now() < until && !monster {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        // (n'importe quel monstre de la surface : leurs parts suivent celles du jeu)
        monster = id == 13
            && [
                &b"minecraft:zombie"[..],
                b"minecraft:spider",
                b"minecraft:creeper",
                b"minecraft:skeleton",
                b"minecraft:stray",
                b"minecraft:husk",
                b"minecraft:witch",
                b"minecraft:enderman",
                b"minecraft:bogged",
                b"minecraft:slime",
            ]
            .iter()
            .any(|n| has(n));
    }
    assert!(monster, "aucun monstre n'est apparu de la nuit");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // La nuit encore, mais le sol est éclairé partout : rien n'apparaît
    let dir = std::env::temp_dir().join(format!("basalt-e2e-eclaire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("monstres"), "").unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let lit = r#"
local Arrivee = {}
function Arrivee:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  local world = server.getWorld()
  for dx = -60, 60, 6 do
    for dz = -60, 60, 6 do
      world:setBlock(x + dx, y, z + dz, "minecraft:glowstone")
    end
  end
  event:getPlayer():setGamemode(0)
end
server.registerEvents(Arrivee)
"#;
    write_plugin(&dir, "lampes", lit).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut monster = false;
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while std::time::Instant::now() < until && !monster {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        // (n'importe quel monstre de la surface : leurs parts suivent celles du jeu)
        monster = id == 13
            && [
                &b"minecraft:zombie"[..],
                b"minecraft:spider",
                b"minecraft:creeper",
                b"minecraft:skeleton",
                b"minecraft:stray",
                b"minecraft:husk",
                b"minecraft:witch",
                b"minecraft:enderman",
                b"minecraft:bogged",
                b"minecraft:slime",
            ]
            .iter()
            .any(|n| has(n));
    }
    assert!(!monster, "un monstre est apparu sur un sol éclairé");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // En plein jour, sous un grand toit : il y fait assez sombre, un monstre apparaît
    let dir = std::env::temp_dir().join(format!("basalt-e2e-toit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("monstres"), "").unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "6000").unwrap();
    let roof = r#"
local Arrivee = {}
function Arrivee:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  local world = server.getWorld()
  local stone, roof = server.blockState("minecraft:stone"), {}
  for dx = -64, 64 do
    for dz = -64, 64 do
      roof[#roof + 1] = x + dx
      roof[#roof + 1] = y + 3
      roof[#roof + 1] = z + dz
      roof[#roof + 1] = stone
    end
  end
  world:setBlocks(roof)
  event:getPlayer():setGamemode(0)
end
server.registerEvents(Arrivee)
"#;
    write_plugin(&dir, "toit", roof).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut monster = false;
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < until && !monster {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        // (n'importe quel monstre de la surface : leurs parts suivent celles du jeu)
        monster = id == 13
            && [
                &b"minecraft:zombie"[..],
                b"minecraft:spider",
                b"minecraft:creeper",
                b"minecraft:skeleton",
                b"minecraft:stray",
                b"minecraft:husk",
                b"minecraft:witch",
                b"minecraft:enderman",
                b"minecraft:bogged",
                b"minecraft:slime",
            ]
            .iter()
            .any(|n| has(n));
    }
    assert!(
        monster,
        "aucun monstre n'est apparu à l'ombre en plein jour"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // Le jour : rien n'apparaît, et un zombie à ciel ouvert brûle (il encaisse des coups
    // alors que personne ne le frappe : le joueur est en créatif)
    let dir = std::env::temp_dir().join(format!("basalt-e2e-jour-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("monstres"), "").unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "6000").unwrap();
    let summon = r#"
local Arrivee = {}
function Arrivee:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  server.entities.spawn("minecraft:zombie", x + 4, y, z)
end
server.registerEvents(Arrivee)
"#;
    write_plugin(&dir, "zombie", summon).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut zombies, mut burnt) = (0, false);
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < until && !burnt {
        let (id, body) = c.recv_game(true);
        if id == 13 && body.windows(16).any(|w| w == b"minecraft:zombie") {
            zombies += 1;
        }
        let mut pos = 0;
        burnt = id == 27 && read_varu32(&body, &mut pos).is_some() && body.get(pos) == Some(&2);
    }
    assert!(burnt, "le zombie n'a pas brûlé au soleil");
    assert_eq!(
        zombies, 1,
        "seul le zombie du plugin doit exister en plein jour"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un squelette tire des flèches sur un joueur en survie, un plugin en tire aussi et apprend
/// où la sienne tombe ; un creeper explose au contact.
#[test]
fn fire_reaches_tnt_which_falls_and_explodes() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-feu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    // Une TNT en l'air, une flamme contre elle : le feu l'amorce, elle tombe et explose
    let plugin = r#"
local Feu = {}
function Feu:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  p:setGamemode(1)
  local world = server.getWorld()
  world:setBlocks({ x + 13, y + 3, z, server.blockState("minecraft:netherrack"), x + 12, y + 4, z, server.blockState("minecraft:tnt") })
  world:setBlocks({ x + 13, y + 4, z, server.blockState("minecraft:fire") })
end
server.registerEvents(Feu)
"#;
    write_plugin(&dir, "feu", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut primed, mut fell, mut boom) = (false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(50);
    while std::time::Instant::now() < until && !boom {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        primed |= id == 13 && has(b"minecraft:tnt");
        // (MoveActorAbsolute : la TNT amorcée tombe)
        fell |= primed && id == 18;
        boom |= primed && has(b"explode");
    }
    assert!(primed, "le feu n'a pas amorcé la TNT");
    assert!(fell, "la TNT amorcée n'est pas tombée");
    assert!(boom, "la TNT n'a pas explosé");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skeletons_shoot_plugins_too_and_creepers_explode() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-tirs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let plugin = r#"
local Tirs = {}
function Tirs:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  p:setGamemode(0)
  server.entities.spawn("minecraft:skeleton", x + 8, y, z)
  -- Une boule de neige tirée vers le bas, loin du joueur : elle touche le sol
  server.entities.shoot("minecraft:snowball", x - 10, y + 3, z, 0, -1, 0, { speed = 0.5, damage = 0 })
end
function Tirs:onProjectileHit(event)
  if event:getProjectile() == "minecraft:snowball" then server.broadcast("touche " .. event:getTarget()) end
end
server.registerEvents(Tirs)
"#;
    write_plugin(&dir, "tirs", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut arrow, mut snowball, mut landed, mut poof) = (false, false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(40);
    while std::time::Instant::now() < until && !(arrow && snowball && landed && poof) {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        arrow |= id == 13 && has(b"minecraft:arrow");
        snowball |= id == 13 && has(b"minecraft:snowball");
        landed |= id == 9 && has(b"touche block");
        // LevelEvent 0x4000 | 15 : la boule de neige se brise en neige (varint signé : 0x801E)
        if id == 25 {
            let mut pos = 0;
            poof |= read_varu32(&body, &mut pos) == Some(0x801E);
        }
    }
    assert!(snowball, "le projectile du plugin n'est pas apparu");
    assert!(poof, "la boule de neige s'est brisée sans particules");
    assert!(
        landed,
        "le plugin n'a pas su que son projectile avait touché le sol"
    );
    assert!(arrow, "le squelette n'a pas tiré");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // Le creeper : il s'approche, allume sa mèche et explose (bruit, puis des blocs en moins)
    let dir = std::env::temp_dir().join(format!("basalt-e2e-creeper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let plugin = r#"
local Boum = {}
function Boum:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  p:setGamemode(0)
  server.entities.spawn("minecraft:creeper", x + 4, y, z)
end
function Boum:onExplosion(event) server.broadcast("boum " .. math.floor(event:getPower())) end
server.registerEvents(Boum)
"#;
    write_plugin(&dir, "boum", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut noise, mut told, mut holes) = (false, false, 0);
    let until = std::time::Instant::now() + Duration::from_secs(40);
    while std::time::Instant::now() < until && !(noise && told && holes >= 3) {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        noise |= id == 123 && has(b"explode");
        told |= id == 9 && has(b"boum 3");
        if id == 21 && noise {
            holes += 1;
        }
    }
    assert!(noise, "le creeper n'a pas explosé");
    assert!(told, "le plugin n'a pas été prévenu de l'explosion");
    assert!(
        holes >= 3,
        "l'explosion n'a pas creusé le sol ({} blocs changés)",
        holes
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une araignée qui poursuit un joueur escalade le mur qui les sépare.
#[test]
fn spiders_climb_walls_to_reach_players() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-mur-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let plugin = r#"
local Mur = {}
function Mur:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  local world = server.getWorld()
  for dz = -20, 20 do
    for dy = 0, 3 do world:setBlock(x + 3, y + dy, z + dz, "minecraft:stone") end
  end
  p:setGamemode(0)
  server.entities.spawn("minecraft:spider", x + 7, y, z)
  server.broadcast("sol " .. y)
end
server.registerEvents(Mur)
"#;
    write_plugin(&dir, "mur", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut ground, mut top) = (None::<f32>, f32::MIN);
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < until && !ground.map(|g| top >= g + 3.5).unwrap_or(false) {
        let (id, body) = c.recv_game(true);
        if id == 9 {
            if let Some(i) = body.windows(4).position(|w| w == b"sol ") {
                let digits: String = body[i + 4..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || **b == b'-')
                    .map(|b| *b as char)
                    .collect();
                ground = digits.parse::<f32>().ok();
            }
        }
        if id == 18 {
            let mut pos = 0;
            if read_varu32(&body, &mut pos).is_some() && body.len() >= pos + 13 {
                let y = f32::from_le_bytes([
                    body[pos + 5],
                    body[pos + 6],
                    body[pos + 7],
                    body[pos + 8],
                ]);
                top = top.max(y);
            }
        }
    }
    let ground = ground.expect("le plugin n'a pas donné la hauteur du sol");
    assert!(
        top >= ground + 3.5,
        "l'araignée n'a pas escaladé le mur (montée jusqu'à {} pour un sol à {})",
        top,
        ground
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur bande son arc (clic, puis bouton relâché une seconde plus tard) : une flèche part.
#[test]
fn players_shoot_arrows_with_a_bow() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-arc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Arc = {}
function Arc:onPlayerJoin(event)
  local p = event:getPlayer()
  if p:getName() == "Alex" then
    p:setGamemode(0)
    p:give("minecraft:bow", 1)
    p:give("minecraft:arrow", 64)
  else
    p:give("minecraft:bow", 1)
  end
end
server.registerEvents(Arc)
server.command("usure", "Usure de l'arc et flèches restantes", function(args, p)
  local inv = p:getInventory()
  p:sendMessage("usure=" .. inv:getItem(0):getDamage() .. " fleches=" .. inv:getItem(1):getCount())
end)
"#;
    write_plugin(&dir, "arc", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    // Le temps que l'arc arrive dans la main
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    // Transaction « objet utilisé, dans le vide », puis « objet relâché »
    c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let until = std::time::Instant::now() + Duration::from_millis(1300);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    c.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let mut arrow = false;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until && !arrow {
        let (id, body) = c.recv_game(true);
        arrow = id == 13 && body.windows(15).any(|w| w == b"minecraft:arrow");
    }
    assert!(arrow, "la flèche n'est pas partie");
    // En survie, le jeu joint au relâchement la flèche qu'il compte déjà dépensée (une action
    // d'inventaire) : la flèche doit partir quand même (elle restait invisible, jamais tirée)
    let mut a = Client::join(addr, "Alex");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        a.recv_game(true);
    }
    a.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let until = std::time::Instant::now() + Duration::from_millis(1300);
    while std::time::Instant::now() < until {
        a.recv_game(true);
    }
    // (une action : conteneur 0, fenêtre 0, case 1, 64 flèches → 63, abrégées)
    a.game(
        30,
        &[
            0, 0, 4, 1, 0, 0, 1, 1, 1, 0x40, 0, 1, 1, 0x3f, 0, 0, 0, 0, 0,
        ],
        Some(0xff),
    );
    let mut arrow = false;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until && !arrow {
        let (id, body) = a.recv_game(true);
        arrow = id == 13 && body.windows(15).any(|w| w == b"minecraft:arrow");
    }
    assert!(arrow, "la flèche n'est pas partie en survie");
    // L'arc s'est usé d'un cran et la flèche a été dépensée (l'arc restait neuf : il n'avait
    // pas de durabilité côté serveur)
    let text = "/usure";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    a.game(77, &body, Some(0xff));
    let mut worn = false;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until && !worn {
        let (id, body) = a.recv_game(true);
        worn = id == 9 && body.windows(18).any(|w| w == b"usure=1 fleches=63");
    }
    assert!(worn, "l'arc ne s'use pas, ou la flèche n'est pas dépensée");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// L'arbalète, comme le jeu la manie : un clic commence le chargement, le jeu renvoie un clic
/// quand il a fini de la charger (bouton toujours tenu) et c'est lui qui la charge (avec
/// l'événement 74 « fini de charger ») ; un clic suivant tire, sans relâchement entre les
/// deux. Un second clic trop tôt annule le chargement.
#[test]
fn players_load_and_fire_a_crossbow() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-arbalete-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Arbalete = {}
function Arbalete:onPlayerJoin(event)
  local p = event:getPlayer()
  p:setGamemode(0)
  p:give("minecraft:crossbow", 1)
  p:give("minecraft:arrow", 64)
end
server.registerEvents(Arbalete)
server.command("fleches", "Flèches restantes", function(args, p)
  p:sendMessage("fleches=" .. p:getInventory():getItem(1):getCount())
end)
"#;
    write_plugin(&dir, "arbalete", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Alex");
    let drain = |c: &mut Client, ms: u64| {
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            c.recv_game(true);
        }
    };
    drain(&mut c, 2000);
    let click = |c: &mut Client| c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    // (événement d'entité 74 : après l'identifiant, en entier variable)
    let charged_event = |id: u32, body: &[u8]| {
        id == 27
            && body
                .iter()
                .position(|b| *b < 0x80)
                .is_some_and(|i| body.get(i + 1) == Some(&74))
    };
    // Second clic bien trop tôt : pas chargée
    click(&mut c);
    drain(&mut c, 150);
    click(&mut c);
    let mut loaded = false;
    let until = std::time::Instant::now() + Duration::from_millis(800);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        loaded |= charged_event(id, &body);
    }
    assert!(!loaded, "l'arbalète s'est chargée en un instant");
    // Chargement complet : le second clic du jeu la charge
    click(&mut c);
    drain(&mut c, 1300);
    click(&mut c);
    let (mut event, mut item) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until && !(event && item) {
        let (id, body) = c.recv_game(true);
        event |= charged_event(id, &body);
        item |= body.windows(11).any(|w| w == b"chargedItem");
    }
    assert!(event, "le jeu n'apprend pas que l'arbalète est chargée");
    assert!(item, "l'arbalète renvoyée ne porte pas sa flèche");
    // Le clic suivant tire, sans relâchement entre les deux
    drain(&mut c, 400);
    click(&mut c);
    let mut arrow = false;
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until && !arrow {
        let (id, body) = c.recv_game(true);
        arrow = id == 13 && body.windows(15).any(|w| w == b"minecraft:arrow");
    }
    assert!(arrow, "l'arbalète chargée ne tire pas");
    // Une seule flèche dépensée (le chargement annulé n'en prend pas)
    let text = "/fleches";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    let mut count = false;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until && !count {
        let (id, body) = c.recv_game(true);
        count = id == 9 && body.windows(10).any(|w| w == b"fleches=63");
    }
    assert!(count, "il fallait une seule flèche dépensée");
    // Le jeu peut aussi achever le chargement en relâchant le bouton, sans clic de fin :
    // l'arbalète est chargée, et le clic suivant tire (elle ne marchait qu'une fois sur deux)
    drain(&mut c, 400);
    click(&mut c);
    drain(&mut c, 1300);
    c.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let mut event = false;
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until && !event {
        let (id, body) = c.recv_game(true);
        event = charged_event(id, &body);
    }
    assert!(
        event,
        "relâchée après la charge, l'arbalète n'est pas chargée"
    );
    drain(&mut c, 400);
    click(&mut c);
    let mut arrow = false;
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until && !arrow {
        let (id, body) = c.recv_game(true);
        arrow = id == 13 && body.windows(15).any(|w| w == b"minecraft:arrow");
    }
    assert!(arrow, "chargée au relâchement, l'arbalète ne tire pas");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin de cosmétiques : particule, son, titre, barre d'action et casque arrivent chez le
/// joueur, et le plugin relit ce qu'il porte.
#[test]
fn a_plugin_shows_particles_sounds_titles_and_armor() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-cosmetiques-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r##"
local Effets = {}
function Effets:onPlayerJoin(event)
  local joueur = event:getPlayer()
  joueur:spawnParticle("minecraft:heart_particle")
  joueur:playSound("random.orb", 0.8, 1.2)
  joueur:sendTitle("Bienvenue", "sur le serveur", { stay = 2 })
  joueur:sendActionBar("+5 pieces")
  joueur:setArmor("helmet", "minecraft:iron_helmet", { name = "Couronne" })
end
server.registerEvents(Effets)
server.command("tenue", "Ce que je porte", function(args, joueur)
  local a = joueur:getArmor()
  joueur:sendMessage("casque=" .. a.helmet .. " bottes=[" .. a.boots .. "] xuid=[" .. joueur:getXuid() .. "]")
  server.getWorld():spawnParticle("minecraft:heart_particle", 0, -60, 0)
  joueur:spawnParticle("monserveur:etincelle", 0, -60, 0, { color = "#ff0000", size = 0.5, speed = { 0, 1, 0 }, follow = joueur })
end)
"##;
    write_plugin(&dir, "cosmetiques", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let (mut particle, mut sound, mut title, mut subtitle, mut bar, mut times) =
        (false, false, false, false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until
        && !(particle && sound && title && subtitle && bar && times)
    {
        let (id, body) = c.recv_game(true);
        particle |= id == 118 && has(&body, b"minecraft:heart_particle");
        // (le nom, la position en huitièmes de bloc, puis volume 0,8 et hauteur 1,2)
        sound |= id == 86
            && body.starts_with(b"\x0arandom.orb")
            && body.ends_with(&[0xcd, 0xcc, 0x4c, 0x3f, 0x9a, 0x99, 0x99, 0x3f, 0, 0, 0, 0]);
        if id == 88 {
            title |= body[0] == 4 && has(&body, b"Bienvenue");
            subtitle |= body[0] == 6 && has(&body, b"sur le serveur");
            bar |= body[0] == 8 && has(&body, b"+5 pieces");
            // (durées : 10, 40 et 20 ticks, en zigzag)
            times |= body[..] == [10, 0, 20, 80, 40, 0, 0, 0];
        }
    }
    assert!(particle, "pas de particule");
    assert!(sound, "pas de son");
    assert!(
        title && subtitle && times,
        "titre incomplet : {} {} {}",
        title,
        subtitle,
        times
    );
    assert!(bar, "pas de barre d'action");
    // Le plugin relit l'armure posée et l'identifiant Xbox : vide, car le joueur de test n'est
    // pas vérifié (xbox-auth éteint) et le XUID qu'il prétend (42) n'est pas gardé
    let text = "/tenue";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    let (mut worn, mut again, mut custom) = (false, false, None);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(worn && again && custom.is_some()) {
        let (id, body) = c.recv_game(true);
        worn |= id == 9 && has(&body, b"casque=minecraft:iron_helmet bottes=[] xuid=[]");
        again |= id == 118 && has(&body, b"minecraft:heart_particle");
        if id == 118 && has(&body, b"monserveur:etincelle") {
            custom = Some(body);
        }
    }
    assert!(worn, "le plugin ne relit pas l'armure");
    assert!(again, "pas de particule du monde");
    // La particule du pack : accrochée au joueur (pas -1), avec ses variables Molang
    let custom = custom.expect("pas de particule avec options");
    assert_ne!(custom[1], 1, "la particule ne suit pas le joueur");
    let json = String::from_utf8_lossy(&custom);
    for part in [
        r#"{"name":"variable.size","value":{"type":"float","value":0.5}}"#,
        r#"{"name":"variable.color","value":{"type":"member_array","value":[{"name":".r","value":{"type":"float","value":1}},{"name":".g","value":{"type":"float","value":0}}"#,
        r#"{"name":".y","value":{"type":"float","value":1}}"#,
    ] {
        assert!(json.contains(part), "attendu {} dans {}", part, json);
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le reste de l'API des cosmétiques : format du chat, message entre plugins, commande lancée
/// par un plugin, tableau latéral, taille du joueur.
/// `spawn` rend la créature (ses ordres marchent tout de suite), `getEntities` liste celles du
/// monde, et une pièce ajoutée au skin arrive aux autres joueurs dans une forme complète.
#[test]
fn a_plugin_finds_its_creatures_and_adds_skin_parts() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-pieces-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Tout = {}
local fois = 0
function Tout:onPlayerChat(event)
  local joueur = event:getPlayer()
  fois = fois + 1
  if fois == 1 then
    local x, y, z = joueur:getPosition()
    local cochon = server.getWorld():spawnEntity("minecraft:pig", x + 1, y, z)
    cochon:setNameTag("Par ticket")
    cochon:setPersistent(false)
    joueur:addSkinPart("chapeau")
  else
    local liste = server.getWorld():getEntities("minecraft:pig")
    local nomme = 0
    for _, c in ipairs(liste) do
      if c:getNameTag() == "Par ticket" then nomme = nomme + 1 end
    end
    server.broadcast("cochons nommes " .. nomme .. " sol " .. tostring(joueur:isOnGround()) .. " vol " .. tostring(joueur:isFlying()) .. " pieces " .. tostring(joueur:canWearSkinParts()))
    joueur:clearSkinParts()
  end
end
server.registerEvents(Tout)
"#;
    write_plugin(&dir, "tout", plugin).unwrap();
    let parts = dir.join("tout").join("resources").join("parts");
    std::fs::create_dir_all(&parts).unwrap();
    std::fs::write(
        parts.join("chapeau.png"),
        basalt::utils::image::to_png(&basalt::utils::image::Image {
            w: 32,
            h: 16,
            rgba: vec![0x44; 32 * 16 * 4],
        }),
    )
    .unwrap();
    std::fs::write(
        parts.join("chapeau.geo.json"),
        br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.chapeau","texture_width":32,"texture_height":16},"bones":[{"name":"bord","parent":"head","pivot":[0,32,0],"cubes":[{"origin":[-5,32,-5],"size":[10,1,10],"uv":[0,0]}]}]}]}"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut other = Client::join(addr, "Alex");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
        other.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    say(&mut c, "un");
    let (mut hat, mut own) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(hat && own) {
        let (id, body) = other.recv_game(true);
        hat |= id == 63
            && has(&body, b"Steve")
            && has(&body, b"geometry.basalt.parts")
            && has(&body, b"p0_bord")
            && has(&body, br#""name":"head""#);
        let (id, body) = c.recv_game(true);
        own |= id == 93 && has(&body, b"p0_bord");
    }
    assert!(hat, "la pièce de skin n'arrive pas à l'autre joueur");
    assert!(own, "le joueur ne reçoit pas son skin avec la pièce");
    std::thread::sleep(Duration::from_millis(300));
    say(&mut c, "deux");
    let (mut found, mut cleared) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(found && cleared) {
        let (id, body) = c.recv_game(true);
        found |= id == 9 && has(&body, b"cochons nommes 1 sol true vol false pieces true");
        // (sans skin de son jeu ni pièce, il reprend l'apparence par défaut : retiré de la liste)
        let (id, body) = other.recv_game(true);
        cleared |= id == 63 && body.len() == 19 && body[..3] == [1, 0, 1];
    }
    assert!(
        found,
        "la créature rendue par spawn n'est pas retrouvée par getEntities"
    );
    assert!(cleared, "les pièces ne sont pas retirées");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Monter et descendre préviennent les plugins, même quand le joueur descend par le bouton du
/// jeu ; `joueur:isRiding()` dit s'il est en selle.
#[test]
fn plugins_learn_of_mounting_and_dismounting() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-selle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Tout = {}
local attendue = false
function Tout:onPlayerChat(event)
  local x, y, z = event:getPlayer():getPosition()
  attendue = true
  server.entities.spawn("minecraft:pig", x + 1, y, z)
end
function Tout:onCreatureSpawn(event)
  if attendue and event:getEntity():getType() == "minecraft:pig" then
    attendue = false
    event:getEntity():setRider("Steve")
  end
end
function Tout:onPlayerMount(event)
  local joueur = event:getPlayer()
  server.getScheduler():scheduleDelayedTask(function()
    server.broadcast("monte sur " .. event:getEntity():getType() .. " " .. tostring(joueur:isRiding()))
  end, 4)
end
function Tout:onPlayerDismount(event)
  local joueur = event:getPlayer()
  server.getScheduler():scheduleDelayedTask(function()
    server.broadcast("descend de " .. event:getEntity():getType() .. " " .. tostring(joueur:isRiding()))
  end, 4)
end
server.registerEvents(Tout)
"#;
    write_plugin(&dir, "tout", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve\x02un");
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let mut up = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !up {
        let (id, body) = c.recv_game(true);
        up |= id == 9 && has(&body, b"monte sur minecraft:pig true");
    }
    assert!(up, "le plugin n'apprend pas que le joueur est en selle");
    // Le bouton « descendre » du jeu
    c.game(33, &[3, 0], Some(0xff));
    let mut down = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !down {
        let (id, body) = c.recv_game(true);
        down |= id == 9 && has(&body, b"descend de minecraft:pig false");
    }
    assert!(
        down,
        "le plugin n'apprend pas que le joueur est descendu par le bouton du jeu"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin pose une créature sur un joueur, puis la repose à terre : le jeu reçoit le lien
/// de passager (le joueur porte, la créature est portée), la place, puis la fin du lien.
#[test]
fn a_plugin_puts_a_creature_on_a_player() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-portee-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Tout = {}
local portee, attendue = nil, false
function Tout:onPlayerChat(event)
  local joueur = event:getPlayer()
  if not portee then
    local x, y, z = joueur:getPosition()
    attendue = true
    server.entities.spawn("minecraft:parrot", x + 1, y, z)
  else
    portee:rideOn(nil)
  end
end
function Tout:onCreatureSpawn(event)
  local creature = event:getEntity()
  if attendue and creature:getType() == "minecraft:parrot" then
    attendue = false
    portee = creature
    creature:rideOn("Steve", { x = 0.4, y = -0.2, z = 0 })
  end
end
server.registerEvents(Tout)
"#;
    write_plugin(&dir, "tout", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    say(&mut c, "un");
    let (mut linked, mut seated) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(linked && seated) {
        let (id, body) = c.recv_game(true);
        // (passagère, tout de suite)
        linked |= id == 41 && body.ends_with(&[2, 1, 1, 0, 0, 0, 0]);
        // (la place : 0,4 de côté, 0,2 sous les yeux)
        let mut seat = Vec::new();
        for v in [0.4f32, -0.2, 0.0] {
            seat.extend_from_slice(&v.to_le_bytes());
        }
        seated |= id == 39 && has(&body, &seat);
    }
    assert!(linked, "pas de lien entre le joueur et la créature");
    assert!(seated, "la place de la créature n'est pas envoyée");
    say(&mut c, "deux");
    let mut freed = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !freed {
        let (id, body) = c.recv_game(true);
        freed |= id == 41 && body.ends_with(&[0, 1, 1, 0, 0, 0, 0]);
    }
    assert!(freed, "la créature n'est pas détachée");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin change le skin et la cape d'un joueur, et le skin d'un PNJ : les autres joueurs
/// reçoivent la nouvelle apparence par la liste des joueurs, puis le personnage réapparaît.
#[test]
fn a_plugin_changes_skins_and_capes() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-skins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Tout = {}
local fois = 0
function Tout:onPlayerChat(event)
  local joueur = event:getPlayer()
  fois = fois + 1
  if fois == 1 then
    local x, y, z = joueur:getPosition()
    server.spawnNpc("Garde", x + 1, y, z)
    joueur:setSkin("roi", { slim = true })
    joueur:setCape("rouge")
  elseif fois == 2 then
    server.setNpcSkin("Garde", "roi")
    joueur:setSkin("absent")
  elseif fois == 3 then
    joueur:setSkin("roi")
  elseif fois == 4 then
    joueur:resetSkin()
  elseif fois == 6 then
    -- trois demandes d'affilée : une seule apparence à montrer
    joueur:setSkin("roi")
    joueur:setCape("rouge")
    joueur:setSkin("roi", { slim = true })
  else
    -- dessiné par le plugin ; une image mal remplie est refusée sans rien changer
    assert(not pcall(joueur.setSkin, joueur, { width = 64, height = 64, data = "court" }))
    assert(not pcall(joueur.setSkin, joueur, { width = 32, height = 32, data = ("x"):rep(4096) }))
    joueur:setSkin({ width = 64, height = 64, data = ("\200\0\7\255"):rep(4096) }, { slim = true })
  end
end
server.registerEvents(Tout)
"#;
    write_plugin(&dir, "tout", plugin).unwrap();
    let png = |w: usize, h: usize, v: u8| {
        basalt::utils::image::to_png(&basalt::utils::image::Image {
            w,
            h,
            rgba: vec![v; w * h * 4],
        })
    };
    std::fs::create_dir_all(dir.join("tout").join("resources").join("skins")).unwrap();
    std::fs::create_dir_all(dir.join("tout").join("resources").join("capes")).unwrap();
    std::fs::write(
        dir.join("tout")
            .join("resources")
            .join("skins")
            .join("roi.png"),
        png(64, 64, 0x5a),
    )
    .unwrap();
    std::fs::write(
        dir.join("tout")
            .join("resources")
            .join("capes")
            .join("rouge.png"),
        png(64, 32, 0x21),
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut other = Client::join(addr, "Alex");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
        other.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    // 1. Skin à bras fins et cape : l'autre joueur les reçoit, puis revoit Steve apparaître
    say(&mut c, "un");
    let (mut listed, mut caped, mut back) = (false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(listed && caped && back) {
        let (id, body) = other.recv_game(true);
        let mine = id == 63
            && has(&body, b"Steve")
            && has(&body, b"basalt.")
            && has(&body, b"geometry.humanoid.customSlim");
        listed |= mine && has(&body, &[0x5a; 64]);
        caped |= mine && has(&body, b"basalt.cape.") && has(&body, &[0x21; 64]);
        back |= caped && id == 12 && has(&body, b"Steve");
        c.recv_game(true);
    }
    assert!(listed, "le skin du plugin n'arrive pas à l'autre joueur");
    assert!(caped, "la cape du plugin n'arrive pas à l'autre joueur");
    assert!(
        back,
        "le joueur ne réapparaît pas avec sa nouvelle apparence"
    );
    // 2. Le PNJ prend le skin ; un fichier absent ne change rien et ne casse rien
    say(&mut c, "deux");
    let mut guard = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !guard {
        let (id, body) = other.recv_game(true);
        guard |= id == 63 && has(&body, b"Garde") && has(&body, &[0x5a; 64]);
        c.recv_game(true);
    }
    assert!(guard, "le skin du PNJ n'arrive pas");
    // 3. Nouveau changement : l'autre joueur, qui l'a dans sa liste, et le joueur lui-même
    //    reçoivent le paquet de skin, sans réapparition
    say(&mut c, "trois");
    let (mut seen, mut own) = (false, false);
    let wide = b"geometry.humanoid.custom\"";
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(seen && own) {
        let (id, body) = other.recv_game(true);
        seen |= id == 93
            && has(&body, wide)
            && has(&body, b"basalt.cape.")
            && body.ends_with(b"\x04true\x00\x00\x00");
        let (id, body) = c.recv_game(true);
        own |= id == 93 && has(&body, wide) && body.ends_with(b"\x04true\x00\x00\x00");
    }
    assert!(seen, "l'autre joueur ne reçoit pas le paquet de skin");
    assert!(own, "le joueur ne reçoit pas son propre changement de skin");
    // 4. Retour à l'apparence du jeu : l'entrée du joueur est retirée de la liste
    say(&mut c, "quatre");
    let mut removed = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !removed {
        let (id, body) = other.recv_game(true);
        removed |= id == 63 && body.len() == 19 && body[..3] == [1, 0, 1];
        c.recv_game(true);
    }
    assert!(removed, "l'ancienne apparence n'est pas retirée");
    // 5. Skin dessiné par le plugin, sans fichier
    say(&mut c, "cinq");
    let mut drawn = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !drawn {
        let (id, body) = other.recv_game(true);
        drawn |= (id == 63 || id == 93)
            && has(&body, b"geometry.humanoid.customSlim")
            && has(&body, &[200u8, 0, 7, 255].repeat(64));
        c.recv_game(true);
    }
    assert!(drawn, "le skin dessiné n'arrive pas à l'autre joueur");
    // 6. Plusieurs changements demandés d'affilée : un seul paquet de skin, le dernier état
    say(&mut c, "six");
    let mut sent = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        let (id, body) = other.recv_game(true);
        if id == 93 {
            sent.push(body);
        }
        c.recv_game(true);
    }
    assert_eq!(sent.len(), 1, "un seul paquet de skin attendu");
    assert!(has(&sent[0], b"geometry.humanoid.customSlim") && has(&sent[0], b"basalt.cape."));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_formats_chat_talks_to_others_and_shows_a_sidebar() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-cosmetiques2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Tout = {}
function Tout:onPlayerChat(event)
  event:setFormat("[VIP] {name}: {message}")
  local joueur = event:getPlayer()
  server.sendPluginMessage("eco", "5")
  server.dispatchCommand("say depuis le plugin")
  joueur:setSidebar("Mon serveur", { "Pieces : 12", "Rang : VIP" })
  joueur:setScale(0.5)
  joueur:setBossBar("Evenement", 0.75, "green")
  joueur:give("minecraft:diamond_sword", 1, { name = "Lame", enchants = { sharpness = 3 } })
end
function Tout:onPluginMessage(event)
  server.broadcast("recu " .. event:getChannel() .. "=" .. event:getData() .. " de " .. event:getSender())
end
server.registerEvents(Tout)
"#;
    write_plugin(&dir, "tout", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let text = "salut";
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve");
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let (mut chat, mut message, mut said, mut board, mut lines, mut scale, mut boss) =
        (false, false, false, false, false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until
        && !(chat && message && said && board && lines && scale && boss)
    {
        let (id, body) = c.recv_game(true);
        chat |= id == 9 && has(&body, b"[VIP] Steve: salut");
        message |= id == 9 && has(&body, b"recu eco=5 de tout");
        said |= id == 9 && has(&body, b"depuis le plugin");
        board |= id == 107
            && has(&body, b"sidebar")
            && has(&body, b"Mon serveur")
            && has(&body, b"dummy");
        lines |= id == 108
            && body.starts_with(b"\x02\x03\x10changefakeplayer\x02\x06basalt")
            && has(&body, b"Pieces : 12")
            && has(&body, b"Rang : VIP");
        // (donnée 38, un nombre à virgule : 0,5)
        scale |= id == 39 && has(&body, &[38, 3, 3, 0, 0, 0, 0x3f]);
        // (afficher, le titre deux fois, 0,75, vert, barre pleine)
        boss |=
            id == 74 && body.ends_with(b"\x00\x09Evenement\x09Evenement\x00\x00\x40\x3f\x03\x00");
    }
    assert!(chat, "le format du chat n'est pas appliqué");
    assert!(message, "le message entre plugins n'arrive pas");
    assert!(said, "la commande du plugin n'est pas lancée");
    assert!(
        board && lines,
        "pas de tableau latéral : {} {}",
        board,
        lines
    );
    assert!(scale, "la taille du joueur n'est pas envoyée");
    assert!(boss, "pas de barre de boss");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin lance son propre événement : les autres l'écoutent tout de suite, par priorité,
/// le modifient et l'annulent ; le plugin qui l'a lancé l'écoute aussi.
#[test]
fn plugins_call_their_own_events() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-evperso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let boutique = r#"
local Boutique = {}
function Boutique:onPlayerChat(event)
  local ev = server.callEvent("ShopBuyEvent", { player = event:getPlayer(), price = 50, item = "pain" }, true)
  server.broadcast("achat " .. ev:getPrice() .. " " .. tostring(ev:isCancelled()) .. " " .. ev:getPlayer():getName() .. " " .. ev:get("item"))
end
Boutique.priorities = { onShopBuy = "MONITOR" }
Boutique.handleCancelled = { onShopBuy = true }
function Boutique:onShopBuy(event)
  server.broadcast("vu " .. event:getEventName() .. " de " .. event:getSender() .. " a " .. event:getPrice())
end
server.registerEvents(Boutique)
"#;
    let eco = r#"
local Eco = {}
Eco.priorities = { onShopBuy = "LOW" }
function Eco:onShopBuy(event) event:setPrice(event:getPrice() * 2) end
server.registerEvents(Eco)
server.registerEvent("ShopBuyEvent", function(event)
  if event:getPrice() > 80 then event:cancel() end
end, EventPriority.HIGH)
"#;
    write_plugin(&dir, "boutique", boutique).unwrap();
    write_plugin(&dir, "eco", eco).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve");
    body.push(5);
    body.extend_from_slice(b"achat");
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let (mut bought, mut seen) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(bought && seen) {
        let (id, body) = c.recv_game(true);
        bought |= id == 9 && has(&body, b"achat 100 true Steve pain");
        seen |= id == 9 && has(&body, b"vu ShopBuyEvent de boutique a 100");
    }
    assert!(
        bought,
        "l'événement de plugin n'est pas modifié ni annulé par l'autre plugin"
    );
    assert!(seen, "le plugin qui lance l'événement ne l'entend pas");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur téléporté loin reçoit le terrain de sa nouvelle place sans avoir à bouger.
#[test]
fn a_teleported_player_gets_chunks_without_moving() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-tploin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
server.command("loin", function(args, joueur) joueur:teleport(4000, -50, 0) end)
"#;
    write_plugin(&dir, "loin", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let text = "/loin";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    // (4000 >> 4 = chunk 250 ; le joueur ne renvoie aucun mouvement)
    let mut far = false;
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while std::time::Instant::now() < until && !far {
        let (id, body) = c.recv_game(true);
        if id == 58 {
            let mut pos = 0;
            let x = read_varu32(&body, &mut pos).unwrap();
            let x = ((x >> 1) as i32) ^ -((x & 1) as i32);
            far |= (245..=255).contains(&x);
        }
    }
    assert!(far, "pas de chunk à la nouvelle place du joueur téléporté");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une perle de l'Ender lancée part comme dans le jeu, voile l'objet une seconde, puis amène
/// son lanceur là où elle tombe, avec le bruit de la téléportation.
#[test]
fn a_thrown_ender_pearl_carries_its_thrower() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-perle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Perle = {}
function Perle:onPlayerJoin(event) event:getPlayer():give("minecraft:ender_pearl", 4) end
server.registerEvents(Perle)
"#;
    write_plugin(&dir, "perle", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let (mut pearl, mut veil, mut sound, mut moved) = (false, false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(12);
    while std::time::Instant::now() < until && !(pearl && veil && sound && moved) {
        let (id, body) = c.recv_game(true);
        pearl |= id == 13 && body.windows(21).any(|w| w == b"minecraft:ender_pearl");
        veil |= id == 176 && body.windows(11).any(|w| w == b"ender_pearl");
        if pearl {
            sound |= id == 123 && body.windows(8).any(|w| w == b"teleport");
            moved |= id == 19;
        }
    }
    assert!(pearl, "la perle n'est pas partie");
    assert!(veil, "pas de voile d'attente sur la perle");
    assert!(sound, "pas de bruit de téléportation");
    assert!(moved, "le lanceur n'a pas été déplacé");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin donne un effet à un joueur : le jeu en est prévenu (icône, décompte), puis de son retrait.
#[test]
fn players_receive_effects() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-effets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Effets = {}
function Effets:onPlayerJoin(event)
  local p = event:getPlayer()
  p:addEffect("regeneration", 10, 2)
  p:addEffect("speed", 60)
  p:removeEffect("speed")
end
server.registerEvents(Effets)
"#;
    write_plugin(&dir, "effets", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    // (opération, effet, niveau, durée) de chaque annonce reçue
    let mut seen: Vec<(u8, i32, i32, i32)> = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && seen.len() < 3 {
        let (id, body) = c.recv_game(true);
        if id == 28 {
            let mut pos = 0;
            read_varu32(&body, &mut pos).unwrap();
            let op = body[pos];
            pos += 1;
            let zig = |v: u32| ((v >> 1) as i32) ^ -((v & 1) as i32);
            let effect = zig(read_varu32(&body, &mut pos).unwrap());
            let level = zig(read_varu32(&body, &mut pos).unwrap());
            pos += 1;
            let ticks = zig(read_varu32(&body, &mut pos).unwrap());
            seen.push((op, effect, level, ticks));
        }
    }
    // Régénération II pour dix secondes, vitesse I pour une minute, puis vitesse retirée
    assert_eq!(seen, vec![(1, 10, 1, 200), (1, 1, 0, 1200), (3, 1, 0, 0)]);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les créatures volantes quittent le sol : le ghast monte et crache une boule de feu, le
/// phantom s'élève au-dessus du joueur.
#[test]
fn flying_monsters_take_off_and_ghasts_shoot() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-vol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("world").join("time.txt"), "18000").unwrap();
    let plugin = r#"
local Vol = {}
function Vol:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  p:setGamemode(0)
  server.entities.spawn("minecraft:ghast", x + 12, y, z)
  server.entities.spawn("minecraft:phantom", x - 6, y, z)
  server.broadcast("sol " .. math.floor(y))
end
server.registerEvents(Vol)
"#;
    write_plugin(&dir, "vol", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut ground, mut fireball) = (None::<f32>, false);
    // Hauteur la plus haute atteinte par chaque entité
    let mut tops: std::collections::HashMap<u32, f32> = std::collections::HashMap::new();
    let until = std::time::Instant::now() + Duration::from_secs(40);
    let high = |tops: &std::collections::HashMap<u32, f32>, g: f32| {
        tops.values().filter(|y| **y >= g + 6.0).count()
    };
    while std::time::Instant::now() < until
        && !(fireball && ground.map(|g| high(&tops, g) >= 2).unwrap_or(false))
    {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        if id == 9 {
            if let Some(i) = body.windows(4).position(|w| w == b"sol ") {
                let digits: String = body[i + 4..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit() || **b == b'-')
                    .map(|b| *b as char)
                    .collect();
                ground = digits.parse::<f32>().ok();
            }
        }
        fireball |= id == 13 && has(b"minecraft:fireball");
        if id == 18 {
            let mut pos = 0;
            if let Some(actor) = read_varu32(&body, &mut pos) {
                if body.len() >= pos + 13 {
                    let y = f32::from_le_bytes([
                        body[pos + 5],
                        body[pos + 6],
                        body[pos + 7],
                        body[pos + 8],
                    ]);
                    let top = tops.entry(actor).or_insert(f32::MIN);
                    *top = top.max(y);
                }
            }
        }
    }
    let ground = ground.expect("le plugin n'a pas donné la hauteur du sol");
    assert!(
        high(&tops, ground) >= 2,
        "le ghast et le phantom devaient s'élever de 6 blocs au moins : {:?} pour un sol à {}",
        tops,
        ground
    );
    assert!(fireball, "le ghast n'a pas craché de boule de feu");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le blaze tire ses petites boules de feu par rafales de trois.
#[test]
fn blazes_shoot_bursts_of_three() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-blaze-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Feu = {}
function Feu:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  p:setGamemode(0)
  p:addEffect("resistance", 60, 5)
  server.entities.spawn("minecraft:blaze", x + 6, y, z)
end
server.registerEvents(Feu)
"#;
    write_plugin(&dir, "feu", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    // Instants des tirs
    let mut shots: Vec<std::time::Instant> = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < until && shots.len() < 4 {
        let (id, body) = c.recv_game(true);
        if id == 13 && body.windows(24).any(|w| w == b"minecraft:small_fireball") {
            shots.push(std::time::Instant::now());
        }
    }
    assert!(
        shots.len() >= 4,
        "le blaze devait tirer au moins quatre fois ({} tirs)",
        shots.len()
    );
    // Trois tirs serrés (moins d'une seconde et demie en tout), puis une pause avant le quatrième
    assert!(
        shots[2] - shots[0] < Duration::from_millis(1500),
        "la rafale est trop lente : {:?}",
        shots[2] - shots[0]
    );
    assert!(
        shots[3] - shots[2] > Duration::from_millis(2500),
        "pas de pause après la rafale : {:?}",
        shots[3] - shots[2]
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// La sorcière lance des potions sur un joueur en survie : la fiole part, se brise, et le
/// joueur en reçoit l'effet.
#[test]
fn witches_throw_potions_that_splash_players() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-sorciere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Fiole = {}
function Fiole:onPlayerJoin(event)
  local p = event:getPlayer()
  local x, y, z = p:getPosition()
  p:setGamemode(0)
  server.entities.spawn("minecraft:witch", x + 6, y, z)
end
server.registerEvents(Fiole)
"#;
    write_plugin(&dir, "fiole", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut thrown, mut splashed, mut effect) = (false, false, None::<i32>);
    let mut colored = false;
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < until && !(thrown && splashed && effect.is_some()) {
        let (id, body) = c.recv_game(true);
        if id == 13 && body.windows(23).any(|w| w == b"minecraft:splash_potion") {
            thrown = true;
            // La fiole porte sa potion (donnée 36, entier court) : le jeu la colore en vol.
            // Clé 36, type 1 (court) répété, puis la variante d'une potion de sorcière.
            colored |= [25u8, 17, 23, 34]
                .iter()
                .any(|v| body.windows(5).any(|w| w == [0x24, 0x01, 0x01, *v, 0x00]));
        }
        // LevelEvent 2002 : les éclaboussures (varint signé : 4004)
        if id == 25 {
            let mut pos = 0;
            splashed |= read_varu32(&body, &mut pos) == Some(4004);
        }
        if id == 28 {
            let mut pos = 0;
            read_varu32(&body, &mut pos).unwrap();
            pos += 1;
            let zig = |v: u32| ((v >> 1) as i32) ^ -((v & 1) as i32);
            effect = Some(zig(read_varu32(&body, &mut pos).unwrap()));
        }
    }
    assert!(thrown, "la sorcière n'a pas lancé de potion");
    assert!(
        colored,
        "la potion lancée ne porte pas sa variante (couleur en vol)"
    );
    assert!(splashed, "la potion ne s'est pas brisée");
    // Poison (19), lenteur (2) ou faiblesse (18) : les potions à durée de la sorcière
    assert!(
        matches!(effect, Some(19) | Some(2) | Some(18)),
        "effet reçu : {:?}",
        effect
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// L'API de gestion : fermée sans jeton, en lecture seule, et elle décrit le serveur.
#[test]
fn the_management_api_answers_with_a_token_only() {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("basalt-e2e-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    std::fs::write(dir.join("api"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    // Le port et le jeton, écrits par le serveur à l'ouverture de l'API
    let until = std::time::Instant::now() + Duration::from_secs(10);
    let port: u16 = loop {
        if let Some(p) = std::fs::read_to_string(dir.join("api-port.txt"))
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            break p;
        }
        assert!(
            std::time::Instant::now() < until,
            "l'API ne s'est pas ouverte"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let token = std::fs::read_to_string(dir.join("api-token.txt"))
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(token.len(), 64);
    let send = |method: &str, path: &str, token: Option<&str>, body: &str| -> (u16, String) {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let auth = token
            .map(|t| format!("Authorization: Bearer {}\r\n", t))
            .unwrap_or_default();
        stream
            .write_all(
                format!(
                    "{} {} HTTP/1.1\r\nHost: localhost\r\n{}Content-Length: {}\r\n\r\n{}",
                    method,
                    path,
                    auth,
                    body.len(),
                    body
                )
                .as_bytes(),
            )
            .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let code = answer
            .split(' ')
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (
            code,
            answer
                .split_once("\r\n\r\n")
                .map(|(_, b)| b.to_string())
                .unwrap_or_default(),
        )
    };
    let ask = |method: &str, path: &str, token: Option<&str>| send(method, path, token, "");
    // Le tableau de bord se charge sans jeton (il le demande lui-même), avec ses garde-fous
    let (code, page) = ask("GET", "/", None);
    assert!(
        code == 200
            && page.contains("<title>Basalt, tableau de bord</title>")
            && page.contains("/panel.js"),
        "{}",
        code
    );
    assert!(
        ask("GET", "/panel.js", None).1.contains("sessionStorage")
            && ask("GET", "/panel.css", None).1.contains(".orgues")
    );
    assert!(ask("GET", "/logo.svg", None).1.starts_with("<svg"));
    assert_eq!(
        ask("GET", "/v1/me", Some(&token)),
        (200, "{\"admin\":false}".to_string())
    );
    // Sans jeton, ou avec un mauvais : rien
    assert_eq!(ask("GET", "/v1/status", None).0, 401);
    assert_eq!(
        ask(
            "GET",
            "/v1/status",
            Some("0000000000000000000000000000000000000000000000000000000000000000")
        )
        .0,
        401
    );
    // Le jeton de lecture ne permet aucune action ; les autres méthodes n'existent pas
    assert_eq!(
        send("POST", "/v1/disable", Some(&token), r#"{"name":"tnt"}"#).0,
        403
    );
    assert_eq!(ask("DELETE", "/v1/status", Some(&token)).0, 405);
    assert_eq!(ask("GET", "/v1/inconnu", Some(&token)).0, 404);
    // L'état du serveur
    let (code, body) = ask("GET", "/v1/status", Some(&token));
    assert_eq!(code, 200, "{}", body);
    assert!(
        body.contains("\"name\":\"Basalt\"")
            && body.contains("\"players_online\":0")
            && body.contains("ticks_per_second"),
        "{}",
        body
    );
    // Un joueur arrive : il apparaît dans la liste
    let _c = Client::join(addr, "Steve");
    let (code, body) = ask("GET", "/v1/players", Some(&token));
    assert_eq!(code, 200, "{}", body);
    assert!(
        body.contains("\"name\":\"Steve\"")
            && body.contains("\"gamemode\"")
            && body.contains("\"online\":1")
            && body.contains("\"total\":1"),
        "{}",
        body
    );
    // La recherche se fait côté serveur, et la liste vient par pages
    let (_, body) = ask("GET", "/v1/players?q=ste&limit=10", Some(&token));
    assert!(
        body.contains("\"name\":\"Steve\"") && body.contains("\"total\":1"),
        "{}",
        body
    );
    let (_, body) = ask("GET", "/v1/players?q=personne", Some(&token));
    assert!(
        body.contains("\"online\":1")
            && body.contains("\"total\":0")
            && body.contains("\"players\":[]"),
        "{}",
        body
    );
    let (_, body) = ask("GET", "/v1/players?offset=5", Some(&token));
    assert!(
        body.contains("\"total\":1") && body.contains("\"players\":[]"),
        "{}",
        body
    );
    // Les objets et les blocs du jeu
    let (code, body) = ask("GET", "/v1/items", Some(&token));
    assert!(
        code == 200
            && body.contains("\"name\":\"minecraft:diamond_sword\"")
            && body.contains("\"durability\":1561"),
        "objets : {} octets",
        body.len()
    );
    let (code, body) = ask("GET", "/v1/blocks", Some(&token));
    assert!(
        code == 200
            && body.contains("\"name\":\"minecraft:stone\"")
            && body.contains("\"light\":15"),
        "blocs : {} octets",
        body.len()
    );

    // Les images : aucune n'est livrée avec Basalt, et sans pack du jeu il le dit
    assert_eq!(
        ask("GET", "/v1/textures", Some(&token)).1,
        "{\"vanilla\":false,\"folder\":\"vanilla_resource_pack\"}"
    );
    assert_eq!(
        ask("GET", "/v1/texture?kind=item&name=diamond", Some(&token)).0,
        404
    );
    assert_eq!(
        ask("GET", "/v1/texture?kind=item&name=diamond", None).0,
        401
    );
    assert_eq!(
        ask(
            "GET",
            "/v1/texture?kind=autre&name=..%2F..%2Fsecret",
            Some(&token)
        )
        .0,
        404
    );
    // Les actions, avec le jeton d'administration (qui lit aussi)
    let admin = std::fs::read_to_string(dir.join("api-admin-token.txt"))
        .unwrap()
        .trim()
        .to_string();
    assert!(admin.len() == 64 && admin != token);
    assert_eq!(ask("GET", "/v1/me", Some(&admin)).1, "{\"admin\":true}");
    assert_eq!(ask("GET", "/v1/status", Some(&admin)).0, 200);
    let (code, body) = send(
        "POST",
        "/v1/disable",
        Some(&admin),
        r#"{"name":"minecraft:tnt"}"#,
    );
    assert!(
        code == 200 && body.contains("\"disabled\":true") && body.contains("\"changed\":true"),
        "{} {}",
        code,
        body
    );
    assert_eq!(
        ask("GET", "/v1/disabled", Some(&token)),
        (200, "[\"tnt\"]".to_string())
    );
    assert!(
        std::fs::read_to_string(dir.join("disabled.txt"))
            .unwrap()
            .lines()
            .any(|l| l == "tnt"),
        "la liste est enregistrée"
    );
    // Un nom inconnu, un corps illisible
    assert_eq!(
        send(
            "POST",
            "/v1/disable",
            Some(&admin),
            r#"{"name":"nimportequoi"}"#
        )
        .0,
        404
    );
    assert_eq!(
        send("POST", "/v1/disable", Some(&admin), "pas du json").0,
        400
    );
    assert_eq!(
        send("POST", "/v1/enable", Some(&admin), r#"{"name":"tnt"}"#).0,
        200
    );
    assert_eq!(ask("GET", "/v1/disabled", Some(&token)).1, "[]");
    // Agir sur un joueur : le téléporter, changer son mode ; pas avec le jeton de lecture
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&token),
            r#"{"name":"Steve","action":"kill"}"#
        )
        .0,
        403
    );
    let (code, body) = send(
        "POST",
        "/v1/players/action",
        Some(&admin),
        r#"{"name":"Steve","action":"teleport","x":100.5,"y":80,"z":-40.5}"#,
    );
    assert_eq!(code, 200, "{}", body);
    let (_, body) = ask("GET", "/v1/players", Some(&token));
    assert!(
        body.contains("\"x\":100.5") && body.contains("\"z\":-40.5"),
        "téléportation : {}",
        body
    );
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Steve","action":"gamemode","mode":"creative"}"#
        )
        .0,
        200
    );
    assert!(ask("GET", "/v1/players", Some(&token))
        .1
        .contains("\"gamemode\":\"creative\""));
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Steve","action":"effect","effect":"speed","seconds":30,"level":2}"#
        )
        .0,
        200
    );
    assert!(ask("GET", "/v1/players", Some(&token))
        .1
        .contains("\"effects\":[\"speed\"]"));
    // Un joueur absent, une action inconnue, des coordonnées hors du monde
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Fantome","action":"kill"}"#
        )
        .0,
        404
    );
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Steve","action":"danser"}"#
        )
        .0,
        400
    );
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Steve","action":"teleport","x":0,"y":9000,"z":0}"#
        )
        .0,
        400
    );
    // L'analyse de la carte : lancée par l'administration, lue par tous
    assert_eq!(
        ask("GET", "/v1/scan", Some(&token)).1,
        "{\"state\":\"idle\"}"
    );
    assert_eq!(send("POST", "/v1/scan", Some(&token), "").0, 403);
    assert_eq!(
        send(
            "POST",
            "/v1/players/action",
            Some(&admin),
            r#"{"name":"Steve","action":"give","item":"diamond_block","count":70}"#
        )
        .0,
        200
    );
    assert_eq!(send("POST", "/v1/scan", Some(&admin), "").0, 200);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    let report = loop {
        let (_, body) = ask("GET", "/v1/scan", Some(&token));
        if body.contains("\"state\":\"done\"") {
            break body;
        }
        assert!(
            std::time::Instant::now() < until,
            "l'analyse ne s'est pas terminée : {}",
            body
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        report.contains("\"players_online\":1")
            && report.contains("\"item\":\"diamond_block\",\"total\":70")
            && report.contains("joueur Steve"),
        "{}",
        report
    );
    // Une commande de console : le joueur reçoit le message
    let mut c = _c;
    assert_eq!(
        send(
            "POST",
            "/v1/command",
            Some(&admin),
            r#"{"command":"say Bonjour de l'API"}"#
        )
        .0,
        200
    );
    let mut heard = false;
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until && !heard {
        let (id, body) = c.recv_game(true);
        heard = id == 9
            && body
                .windows(17)
                .any(|w| w == b"Bonjour de l'API".as_slice() || w.starts_with(b"Bonjour de l'API"));
    }
    assert!(
        heard,
        "la commande envoyée par l'API n'a pas atteint le joueur"
    );
    assert_eq!(
        send(
            "POST",
            "/v1/command",
            Some(&admin),
            r#"{"command":"say a\nb"}"#
        )
        .0,
        400
    );

    // La carte : une tuile en octets, le bloc d'une colonne, et un bloc changé à distance
    let (_, list) = ask("GET", "/v1/players", Some(&token));
    let coord = |key: &str| -> i32 {
        let at = list.find(key).unwrap() + key.len();
        list[at..]
            .split([',', '}'])
            .next()
            .unwrap()
            .trim()
            .parse::<f64>()
            .unwrap()
            .floor() as i32
    };
    let (px, pz) = (coord("\"x\":"), coord("\"z\":"));
    let (code, found) = ask(
        "GET",
        &format!("/v1/world/block?x={}&z={}", px, pz),
        Some(&token),
    );
    assert_eq!(code, 200, "{}", found);
    let top: i32 = found
        .split("\"y\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .trim()
        .parse::<f64>()
        .unwrap() as i32;
    let spot = format!(
        r#"{{"x":{},"y":{},"z":{},"block":"gold_block"}}"#,
        px, top, pz
    );
    assert_eq!(
        send("POST", "/v1/world/block", Some(&token), &spot).0,
        403,
        "changer le monde demande le jeton d'administration"
    );
    let (code, done) = send("POST", "/v1/world/block", Some(&admin), &spot);
    assert!(
        code == 200 && done.contains("\"changed\":1"),
        "{} {}",
        code,
        done
    );
    assert!(ask(
        "GET",
        &format!("/v1/world/block?x={}&y={}&z={}", px, top, pz),
        Some(&token)
    )
    .1
    .contains("gold_block"));
    let raw = |path: &str| -> Vec<u8> {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\n\r\n",
                    path, token
                )
                .as_bytes(),
            )
            .unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let head = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        answer.split_off(head)
    };
    let tile = raw(&format!("/v1/map?cx={}&cz={}", px >> 4, pz >> 4));
    assert_eq!(
        tile.len(),
        64 * 64 * 4,
        "une tuile fait 64 colonnes de côté, quatre octets chacune"
    );
    let (lx, lz) = (
        (px - ((px >> 4) & !3) * 16) as usize,
        (pz - ((pz >> 4) & !3) * 16) as usize,
    );
    let dot = &tile[(lz * 64 + lx) * 4..(lz * 64 + lx) * 4 + 4];
    assert!(
        dot[3] == 1 && [206u8, 246, 255].contains(&dot[0]) && dot[1] > 150 && dot[2] < 80,
        "la colonne du bloc d'or doit être dorée : {:?}",
        dot
    );
    // Remplir : seul le voisin change, le premier est déjà en or
    let (code, done) = send(
        "POST",
        "/v1/world/fill",
        Some(&admin),
        &format!(
            r#"{{"x":{},"y":{},"z":{},"x2":{},"y2":{},"z2":{},"block":"gold_block"}}"#,
            px,
            top,
            pz,
            px + 1,
            top,
            pz
        ),
    );
    assert!(
        code == 200 && done.contains("\"changed\":1"),
        "{} {}",
        code,
        done
    );
    assert_eq!(
        send(
            "POST",
            "/v1/world/fill",
            Some(&admin),
            r#"{"x":0,"y":0,"z":0,"x2":100,"y2":100,"z2":100,"block":"stone"}"#
        )
        .0,
        400
    );
    // La vue en relief : le chunk du joueur arrive en entier, avec le bloc d'or à sa place ;
    // redemandé dans la même version il n'est pas renvoyé, et un chunk lointain est inconnu
    let (pcx, pcz) = (px >> 4, pz >> 4);
    let first = raw(&format!("/v1/world/chunks?list={}.{}.-1", pcx, pcz));
    let u32_at = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    assert_eq!(
        (
            u32_at(&first, 0) as i32,
            u32_at(&first, 4) as i32,
            first[12]
        ),
        (pcx, pcz, 2),
        "le chunk du joueur doit venir avec ses blocs"
    );
    let (version, len) = (u32_at(&first, 8), u32_at(&first, 13) as usize);
    let body = &first[17..17 + len];
    let (base, height, colours) = (
        i16::from_le_bytes([body[0], body[1]]) as i32,
        u16::from_le_bytes([body[2], body[3]]) as usize,
        body[4] as usize,
    );
    assert!(
        top >= base && ((top - base) as usize) < height,
        "le sommet {} doit être dans le chunk envoyé ({} + {})",
        top,
        base,
        height
    );
    let mut at = 5 + colours * 10;
    let mut gold = None;
    for column in 0..256usize {
        let mut y = 0;
        while y < height {
            let (run, entry) = (body[at] as usize, body[at + 1] as usize);
            at += 2;
            if column == ((pz & 15) * 16 + (px & 15)) as usize
                && (y..y + run).contains(&((top - base) as usize))
            {
                gold = Some(body[5 + entry * 10..5 + entry * 10 + 4].to_vec());
            }
            y += run;
        }
        assert_eq!(y, height, "chaque colonne fait la hauteur annoncée");
    }
    assert_eq!(at, body.len());
    assert_eq!(
        gold,
        Some(vec![246, 208, 61, 0]),
        "le bloc d'or doit être là où il a été posé"
    );
    let again = raw(&format!(
        "/v1/world/chunks?list={}.{}.{},56000.56000.-1",
        pcx, pcz, version
    ));
    assert_eq!(
        (again[12], u32_at(&again, 13), again[17 + 12]),
        (1, 0, 0),
        "inchangé : pas renvoyé ; lointain : inconnu"
    );
    let (code, near) = ask(
        "GET",
        &format!("/v1/entities?x={}&z={}", px, pz),
        Some(&token),
    );
    assert!(
        code == 200 && near.contains("\"player\":true") && near.contains("\"h\":1.8"),
        "{} {}",
        code,
        near
    );
    assert!(near.contains("\"yaw\":"), "{}", near);
    assert!(ask("GET", "/relief.js", None).1.contains("WebGL"));
    // Sans pack du jeu : ni planche de textures ni peau, la carte garde ses couleurs
    assert_eq!(ask("GET", "/v1/world/atlas", Some(&token)).0, 404);
    assert_eq!(ask("GET", "/v1/world/skin", Some(&token)).0, 404);
    // Loin de tout joueur, rien n'est chargé : on ne lit ni ne change, et rien n'est généré
    assert_eq!(
        ask("GET", "/v1/world/block?x=900000&z=900000", Some(&token)).0,
        409
    );
    assert_eq!(
        send(
            "POST",
            "/v1/world/block",
            Some(&admin),
            r#"{"x":900000,"y":64,"z":900000,"block":"stone"}"#
        )
        .0,
        409
    );

    // Des mauvais jetons en série, vus à travers un tunnel (l'en-tête du relais dit d'où ils
    // viennent) : cette adresse-là est écartée, même avec le bon jeton ensuite ; les autres non
    let relayed = |from: &str, token: &str| -> u16 {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(format!("GET /v1/me HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: {}\r\nAuthorization: Bearer {}\r\n\r\n", from, token).as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
            .split(' ')
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0)
    };
    for _ in 0..8 {
        assert_eq!(relayed("203.0.113.9", "mauvais-jeton"), 401);
    }
    assert_eq!(
        relayed("203.0.113.9", &admin),
        429,
        "l'adresse fautive est écartée"
    );
    assert_eq!(
        relayed("203.0.113.10", &admin),
        200,
        "une autre adresse passe"
    );
    assert_eq!(ask("GET", "/v1/me", Some(&token)).0, 200);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le Nether est un monde à part, avec sa dimension : un joueur qui se tient dans un portail
/// déclenche `PlayerPortalEvent` (le serveur ne le déplace pas), et le plugin qui l'envoie dans
/// un monde `nether` lui fait changer de dimension — paquet ChangeDimension, puis des chunks
/// de la dimension 1.
#[test]
fn a_portal_tells_plugins_and_a_nether_world_is_another_dimension() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-portail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "portail",
        r#"
server.command("enfer", "crée le nether", function() server.worlds.load("enfer", "nether", "7") end)
local Portails = {}
function Portails:onPlayerPortal(e)
  e:getPlayer():sendMessage("portail " .. e:getPortal() .. " dans " .. e:getWorld())
  e:getPlayer():setWorld("enfer")
end
server.registerEvents(Portails)
"#,
    )
    .unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/enfer");
    command(&mut steve, "/gamemode creative");
    // Un bloc de portail du Nether posé là où il marche
    command(&mut steve, "/setblock 3 -60 0 portal");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(300));
    steve.walk_to(3.5, 0.5);
    let got = steve.drain_games(Duration::from_millis(900));
    let said = got
        .iter()
        .filter(|(id, _)| *id == 9)
        .any(|(_, body)| String::from_utf8_lossy(body).contains("portail nether dans world"));
    assert!(said, "le plugin est prévenu du passage dans le portail");
    // Le changement de dimension : vers le Nether (1, en zigzag 2), sans « réapparition »
    let change = got
        .iter()
        .find(|(id, _)| *id == 61)
        .expect("paquet de changement de dimension");
    assert_eq!(change.1[0], 2, "{:?}", change.1);
    assert_eq!(change.1.len(), 19, "{:?}", change.1);
    // Puis le terrain de cette dimension : chaque chunk la porte après ses coordonnées
    let mut chunks = 0;
    for (_, body) in got.iter().filter(|(id, _)| *id == 58) {
        let mut pos = 0;
        basalt::bedrock::read_vari32(body, &mut pos);
        basalt::bedrock::read_vari32(body, &mut pos);
        assert_eq!(
            basalt::bedrock::read_vari32(body, &mut pos),
            Some(1),
            "chunk du Nether"
        );
        let count = basalt::bedrock::read_varu32(body, &mut pos).unwrap();
        assert!(
            (1..=8).contains(&count),
            "{} tranches dans un chunk du Nether",
            count
        );
        chunks += 1;
    }
    assert!(chunks > 0, "des chunks du Nether sont envoyés");
    // Et le signal qui referme l'écran de chargement
    assert!(
        got.iter()
            .any(|(id, body)| *id == 2 && body == &[0, 0, 0, 3]),
        "PlayStatus PlayerSpawn après les chunks"
    );
    // Et « changement de dimension terminé » (PlayerAction 14), sans quoi le joueur reste figé
    let spawned = got
        .iter()
        .position(|(id, body)| *id == 2 && body == &[0, 0, 0, 3])
        .unwrap();
    let done = got
        .iter()
        .skip(spawned)
        .find(|(id, _)| *id == 36)
        .expect("PlayerAction « dimension changée »");
    let mut pos = 0;
    basalt::bedrock::read_varu32(&done.1, &mut pos);
    assert_eq!(
        basalt::bedrock::read_vari32(&done.1, &mut pos),
        Some(14),
        "{:?}",
        done.1
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// L'End sans plugin : un joueur qui entre dans un portail de l'End arrive dans l'End du
/// monde (`world_the_end`, créé au premier passage) sur sa plateforme d'obsidienne, en
/// dimension 2 ; le portail de l'End pris là-bas le ramène à la surface. Un écouteur qui
/// annule `PlayerPortalEvent` le garde où il est.
#[test]
fn an_end_portal_leads_to_the_end_and_back() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-end-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "garde",
        r#"
local Garde = {}
function Garde:onPlayerPortal(e)
  e:getPlayer():sendMessage("portail " .. e:getPortal() .. " dans " .. e:getWorld())
  if e:getPlayer():getName() == "Alex" then e:cancel() end
end
server.registerEvents(Garde)
"#,
    )
    .unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\nalex\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let dimension_change = |got: &[(u32, Vec<u8>)]| {
        got.iter()
            .find(|(id, _)| *id == 61)
            .map(|(_, body)| body[0])
    };
    // Alex : l'écouteur annule, il reste à la surface
    let mut alex = Client::join(addr, "Alex");
    command(&mut alex, "/gamemode creative");
    command(&mut alex, "/setblock -3 -60 0 end_portal");
    std::thread::sleep(Duration::from_millis(500));
    alex.drain_games(Duration::from_millis(300));
    alex.walk_to(-2.5, 0.5);
    let got = alex.drain_games(Duration::from_millis(900));
    assert!(got
        .iter()
        .filter(|(id, _)| *id == 9)
        .any(|(_, b)| String::from_utf8_lossy(b).contains("portail end dans world")));
    assert_eq!(dimension_change(&got), None, "annulé : pas de voyage");
    alex.walk_to(-6.5, 0.5);
    // Steve : il part dans l'End
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/gamemode creative");
    command(&mut steve, "/setblock 3 -60 0 end_portal");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(300));
    steve.walk_to(3.5, 0.5);
    let got = steve.drain_games(Duration::from_millis(900));
    assert_eq!(
        dimension_change(&got),
        Some(4),
        "vers l'End (2, en zigzag 4)"
    );
    assert!(
        dir.join("worlds").join("world_the_end").exists(),
        "l'End du monde est créé"
    );
    let mut end_chunks = 0;
    for (_, body) in got.iter().filter(|(id, _)| *id == 58) {
        let mut pos = 0;
        basalt::bedrock::read_vari32(body, &mut pos);
        basalt::bedrock::read_vari32(body, &mut pos);
        if basalt::bedrock::read_vari32(body, &mut pos) == Some(2) {
            end_chunks += 1;
        }
    }
    assert!(end_chunks > 0, "des chunks de l'End sont envoyés");
    // Il arrive sur la plateforme d'obsidienne, en (100,5 ; 49 ; 0,5) aux pieds
    let moved = got
        .iter()
        .skip_while(|(id, _)| *id != 61)
        .find(|(id, _)| *id == 19)
        .expect("le joueur est placé");
    let mut pos = 0;
    basalt::bedrock::read_varu32(&moved.1, &mut pos);
    let f =
        |i: usize| f32::from_le_bytes(moved.1[pos + 4 * i..pos + 4 * i + 4].try_into().unwrap());
    assert!(
        (f(0) - 100.5).abs() < 0.01 && (f(1) - 50.62).abs() < 0.01 && (f(2) - 0.5).abs() < 0.01,
        "arrivée en {} {} {}",
        f(0),
        f(1),
        f(2)
    );
    // Le portail de retour : la surface (dimension 0)
    command(&mut steve, "/setblock 102 49 0 end_portal");
    std::thread::sleep(Duration::from_millis(400));
    steve.drain_games(Duration::from_millis(300));
    steve.move_to(102.5, 50.62, 0.5);
    let got = steve.drain_games(Duration::from_millis(900));
    assert!(got
        .iter()
        .filter(|(id, _)| *id == 9)
        .any(|(_, b)| String::from_utf8_lossy(b).contains("portail end dans world_the_end")));
    assert_eq!(dimension_change(&got), Some(0), "retour à la surface");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le Nether sans plugin : un joueur qui entre dans un portail du Nether arrive dans le Nether
/// du monde (`world_nether`, créé au premier passage), huit fois plus près du centre, dans un
/// portail ouvert pour l'occasion ; en reprenant ce portail, il revient à la surface par le
/// portail d'où il était parti.
#[test]
fn a_nether_portal_leads_to_the_nether_and_back() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-nether-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let dimension_change = |got: &[(u32, Vec<u8>)]| {
        got.iter()
            .find(|(id, _)| *id == 61)
            .map(|(_, body)| body[0])
    };
    let placed = |got: &[(u32, Vec<u8>)]| {
        let moved = got
            .iter()
            .skip_while(|(id, _)| *id != 61)
            .find(|(id, _)| *id == 19)
            .expect("le joueur est placé");
        let mut pos = 0;
        basalt::bedrock::read_varu32(&moved.1, &mut pos);
        let f = |i: usize| {
            f32::from_le_bytes(moved.1[pos + 4 * i..pos + 4 * i + 4].try_into().unwrap())
        };
        (f(0), f(1), f(2))
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/gamemode creative");
    command(&mut steve, "/setblock 4 -60 0 portal");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(300));
    steve.walk_to(4.5, 0.5);
    // (le Nether s'ouvre au premier passage : cela peut prendre un moment)
    let mut got = Vec::new();
    for _ in 0..10 {
        got.extend(steve.drain_games(Duration::from_millis(900)));
        if dimension_change(&got).is_some() {
            got.extend(steve.drain_games(Duration::from_millis(900)));
            break;
        }
    }
    assert_eq!(
        dimension_change(&got),
        Some(2),
        "vers le Nether (1, en zigzag 2)"
    );
    assert!(
        dir.join("worlds").join("world_nether").exists(),
        "le Nether du monde est créé"
    );
    // Il arrive à un huitième de sa distance au centre (x = 0), à 16 blocs au plus près
    let (x, y, z) = placed(&got);
    assert!(
        x.abs() <= 17.5 && z.abs() <= 17.5 && (1.0..128.0).contains(&y),
        "arrivée au Nether en {} {} {}",
        x,
        y,
        z
    );
    // (le portail ouvert pour lui est enregistré)
    std::thread::sleep(Duration::from_millis(300));
    let known =
        std::fs::read_to_string(dir.join("worlds").join("world_nether").join("portails.txt"))
            .unwrap_or_default();
    assert_eq!(known.lines().count(), 1, "{}", known);
    // Au Nether, /locate trouve les portails en ruine
    command(&mut steve, "/locate structure ruined_portal");
    let mut answer = String::new();
    for _ in 0..40 {
        answer = String::from_utf8_lossy(&steve.wait_for(9)).to_string();
        if answer.contains("portail en ruine") {
            break;
        }
    }
    assert!(
        answer.contains("Le portail en ruine le plus proche se trouve en"),
        "{}",
        answer
    );
    // Il sort du portail, puis y revient : retour à la surface, par le portail de départ
    steve.move_to(x, y, z + 1.0);
    steve.drain_games(Duration::from_millis(400));
    steve.move_to(x, y, z);
    let got = steve.drain_games(Duration::from_millis(900));
    assert_eq!(dimension_change(&got), Some(0), "retour à la surface");
    let (bx, _, bz) = placed(&got);
    assert!(
        (bx - 4.5).abs() < 0.01 && (bz - 0.5).abs() < 0.01,
        "retour en {} {}",
        bx,
        bz
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le reste du bestiaire : un poisson nage sans quitter son bassin, une chauve-souris vole
/// au-dessus du sol, un renard marche.
#[test]
fn fish_swim_bats_fly_and_foxes_walk() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-bestiaire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Un bassin de pierre de 9 × 9 rempli d'eau : fond à -60, surface à -54
    command(&mut steve, "/fill 2 -60 2 12 -55 12 stone");
    std::thread::sleep(Duration::from_millis(600));
    command(&mut steve, "/fill 3 -60 3 11 -55 11 water");
    std::thread::sleep(Duration::from_millis(600));
    // (en plein jour, le renard loin d'un joueur s'endort au hasard, comme dans le jeu, et ne
    // bouge plus : la nuit, il ne dort pas)
    command(&mut steve, "/time set midnight");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/summon cod 7.5 -58 7.5");
    command(&mut steve, "/summon bat -8.5 -58 -8.5");
    command(&mut steve, "/summon fox -8.5 -60 6.5");
    let kinds: [&[u8]; 3] = [b"minecraft:cod", b"minecraft:bat", b"minecraft:fox"];
    let mut ids: [Option<u8>; 3] = [None; 3];
    let mut seen: [Vec<(f32, f32, f32)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    // (le renard flâne quand l'envie lui en prend, comme dans le jeu : une fois toutes les
    // six secondes en moyenne ; on lui laisse jusqu'à trente secondes)
    let started = std::time::Instant::now();
    let walked = |p: &[(f32, f32, f32)]| {
        p.len() >= 3
            && p.iter()
                .any(|q| (q.0 - p[0].0).abs().max((q.2 - p[0].2).abs()) > 0.5)
    };
    while started.elapsed() < Duration::from_secs(14)
        || (!walked(&seen[2]) && started.elapsed() < Duration::from_secs(40))
    {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(200)) {
            for (i, kind) in kinds.iter().enumerate() {
                if id == 13 && body.windows(kind.len()).any(|w| w == *kind) {
                    ids[i] = Some(body[1]);
                }
                if id == 18 && body.len() >= 14 && body.first() == ids[i].as_ref() {
                    let f = |at: usize| {
                        f32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
                    };
                    seen[i].push((f(2), f(6), f(10)));
                }
            }
        }
    }
    assert!(
        ids.iter().all(|i| i.is_some()),
        "poisson, chauve-souris et renard montrés : {:?}",
        ids
    );
    let span = |p: &[(f32, f32, f32)]| {
        let (lo, hi) = p.iter().fold(
            ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)),
            |(lo, hi), q| {
                (
                    (lo.0.min(q.0), lo.1.min(q.2)),
                    (hi.0.max(q.0), hi.1.max(q.2)),
                )
            },
        );
        (hi.0 - lo.0).max(hi.1 - lo.1)
    };
    // Le poisson a nagé, et n'est jamais sorti de l'eau du bassin
    assert!(
        span(&seen[0]) > 0.8,
        "le poisson nage ({} positions)",
        seen[0].len()
    );
    assert!(
        seen[0].iter().all(|(x, y, z)| (3.0..12.0).contains(x)
            && (3.0..12.0).contains(z)
            && (-60.0..-54.0).contains(y)),
        "le poisson reste dans l'eau : {:?}",
        seen[0]
    );
    // La chauve-souris a volé, au-dessus du sol (le dessus de l'herbe est à -60)
    assert!(
        span(&seen[1]) > 1.0,
        "la chauve-souris vole ({} positions)",
        seen[1].len()
    );
    assert!(
        seen[1].iter().skip(20).all(|(_, y, _)| *y > -59.9),
        "elle vole au-dessus du sol : {:?}",
        seen[1]
    );
    // Le renard s'est promené, les pattes au sol
    assert!(
        span(&seen[2]) > 0.5,
        "le renard marche ({} positions)",
        seen[2].len()
    );
    assert!(
        seen[2].iter().all(|(_, y, _)| (-60.1..-59.0).contains(y)),
        "{:?}",
        seen[2]
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les deux numéros en tête d'une apparition (AddActor) : l'identifiant unique, puis celui de
/// la partie, tels qu'écrits (varints).
fn ids_of(body: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let unique = body.iter().position(|b| b & 0x80 == 0).unwrap() + 1;
    let runtime = unique + body[unique..].iter().position(|b| b & 0x80 == 0).unwrap() + 1;
    (body[..unique].to_vec(), body[unique..runtime].to_vec())
}

/// Comme dans le jeu : un piglin prend le lingot d'or qu'on lui tend, le montre dans sa main, et
/// jette son troc six secondes plus tard ; un seau d'eau tendu à une morue la met en seau.
#[test]
fn a_piglin_barters_gold_and_a_bucket_catches_a_fish() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-troc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/give @s gold_ingot 1");
    std::thread::sleep(Duration::from_millis(1200));
    // (un bassin à portée de main : la morue ne peut pas s'éloigner de plus de 6 blocs)
    command(&mut steve, "/fill ~3 ~-1 ~-2 ~6 ~ ~2 water");
    std::thread::sleep(Duration::from_millis(600));
    command(&mut steve, "/summon piglin ~2 ~ ~");
    command(&mut steve, "/summon cod ~4 ~-1 ~");
    // Les deux créatures apparaissent : leur numéro
    let (mut piglin, mut cod) = (None, None);
    let started = std::time::Instant::now();
    while (piglin.is_none() || cod.is_none()) && started.elapsed() < Duration::from_secs(8) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            if body.windows(16).any(|w| w == b"minecraft:piglin") {
                piglin = Some(ids_of(&body));
            }
            if body.windows(13).any(|w| w == b"minecraft:cod") {
                cod = Some(ids_of(&body));
            }
        }
    }
    let (piglin, cod) = (piglin.expect("piglin montré"), cod.expect("morue montrée"));
    let interact = |c: &mut Client, id: (Vec<u8>, Vec<u8>)| {
        let mut use_on = vec![0x00, 0x03, 0x00];
        use_on.extend_from_slice(&id.1);
        use_on.push(0x00);
        use_on.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        c.game(30, &use_on, Some(0xff));
    };
    // (ce qui était déjà en route : l'épée montrée à son apparition)
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(500) {
        let _ = steve.poll_game(Duration::from_millis(100));
    }
    interact(&mut steve, piglin.clone());
    // Il montre le lingot (équipement), puis un objet tombe au sol
    let (mut shown, mut dropped) = (false, false);
    let started = std::time::Instant::now();
    while !(shown && dropped) && started.elapsed() < Duration::from_secs(12) {
        match steve.poll_game(Duration::from_millis(200)) {
            Some((31, body)) if body.starts_with(&piglin.1) => shown = true,
            Some((15, _)) if shown => dropped = true,
            _ => {}
        }
    }
    assert!(shown, "le piglin tient le lingot");
    assert!(dropped, "le troc tombe au sol");
    // Un seau d'eau tendu à la morue : elle disparaît dans le seau
    command(&mut steve, "/clear");
    command(&mut steve, "/give @s water_bucket 1");
    std::thread::sleep(Duration::from_millis(1200));
    interact(&mut steve, cod.clone());
    let started = std::time::Instant::now();
    let mut caught = false;
    while !caught && started.elapsed() < Duration::from_secs(6) {
        if let Some((14, body)) = steve.poll_game(Duration::from_millis(200)) {
            caught |= body.starts_with(&cod.0) && body.len() == cod.0.len();
        }
    }
    assert!(caught, "la morue est dans le seau");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Comme dans le jeu : un golem de neige bombarde de boules de neige le monstre qui passe.
#[test]
fn a_snow_golem_throws_snowballs_at_monsters() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-golem-neige-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/summon snow_golem ~3 ~ ~");
    command(&mut steve, "/summon zombie ~8 ~ ~");
    let started = std::time::Instant::now();
    let mut thrown = false;
    while !thrown && started.elapsed() < Duration::from_secs(8) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            thrown |= body.windows(18).any(|w| w == b"minecraft:snowball");
        }
    }
    assert!(thrown, "une boule de neige part vers le zombie");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Comme dans le jeu : l'évocateur ne frappe pas, il fait jaillir des crocs vers sa proie.
#[test]
fn an_evoker_summons_fangs() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-evocateur-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/gamemode survival");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/summon evocation_illager ~6 ~ ~");
    let started = std::time::Instant::now();
    let mut fangs = false;
    while !fangs && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            fangs |= body.windows(24).any(|w| w == b"minecraft:evocation_fang");
        }
    }
    assert!(fangs, "des crocs jaillissent");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Comme dans le jeu : le warden invoqué sort de terre (7 s), rugit en trouvant sa cible
/// (4,2 s), puis l'atteint de son onde sonique, même de loin.
#[test]
fn a_warden_emerges_roars_and_booms() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-warden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/gamemode survival");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/summon warden ~3 ~ ~");
    let started = std::time::Instant::now();
    let (mut warden, mut hurt_at, mut hit) = (None::<(Vec<u8>, Vec<u8>)>, None, false);
    while hurt_at.is_none() && started.elapsed() < Duration::from_secs(20) {
        // Steve le frappe : aveugle, c'est à lui qu'il en voudra (il ne bouge pas, sinon)
        if let (false, Some(w)) = (hit, warden.as_ref()) {
            let mut attack = vec![0x00, 0x03, 0x00];
            attack.extend_from_slice(&w.1);
            attack.push(0x01);
            attack.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
            steve.game(30, &attack, Some(0xff));
            hit = true;
        }
        match steve.poll_game(Duration::from_millis(200)) {
            Some((13, body)) if body.windows(16).any(|w| w == b"minecraft:warden") => {
                warden = Some(ids_of(&body))
            }
            Some((27, body))
                if body.get(1) == Some(&2)
                    && warden
                        .as_ref()
                        .map(|w| !body.starts_with(&w.1))
                        .unwrap_or(false) =>
            {
                hurt_at = Some(started.elapsed())
            }
            _ => {}
        }
    }
    let hurt_at = hurt_at.expect("l'onde sonique atteint le joueur");
    // (pas avant d'être sorti de terre et d'avoir rugi)
    assert!(
        hurt_at > Duration::from_secs(10),
        "trop tôt : {:?}",
        hurt_at
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Comme dans le jeu : le warden entend ce qui bouge (ici une chauve-souris qui volète) et
/// finit par s'en prendre à elle, joueur ou pas.
#[test]
fn a_warden_hunts_what_it_hears() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-warden-entend-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // (Steve en créatif : le warden ne s'occupe pas de lui)
    command(&mut steve, "/summon warden ~6 ~ ~");
    command(&mut steve, "/summon bat ~6 ~2 ~3");
    let started = std::time::Instant::now();
    let (mut bat, mut dead) = (None::<(Vec<u8>, Vec<u8>)>, false);
    // (la chauve-souris peut s'éloigner un moment : on laisse le temps)
    while !dead && started.elapsed() < Duration::from_secs(50) {
        match steve.poll_game(Duration::from_millis(200)) {
            Some((13, body)) if body.windows(13).any(|w| w == b"minecraft:bat") => {
                bat = Some(ids_of(&body))
            }
            Some((14, body)) => dead |= bat.as_ref().map(|b| body == b.0).unwrap_or(false),
            Some((27, body)) => {
                dead |= bat
                    .as_ref()
                    .map(|b| body.starts_with(&b.1) && body.get(b.1.len()) == Some(&3))
                    .unwrap_or(false)
            }
            _ => {}
        }
    }
    assert!(bat.is_some(), "chauve-souris montrée");
    assert!(dead, "le warden a eu la chauve-souris");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `joueur:setItemInHand` remplace l'objet tenu en main ; le plugin Chaos (outil de test de
/// charge, privé) s'en sert pour armer les bots.
#[test]
fn a_plugin_puts_an_item_in_hand() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-main-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Main").join("src")).unwrap();
    std::fs::write(
        dir.join("Main").join("plugin.yml"),
        "name: Main\nversion: 1.0.0\nmain: main.lua\napi: 1\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("Main").join("src").join("main.lua"),
        r#"
local T = {}
function T:onPlayerJoin(e)
  local nom = e:getPlayer():getName()
  server.getScheduler():scheduleDelayedTask(function()
    local j = server.getPlayer(nom)
    j:give("minecraft:stone", 3)
    j:setItemInHand("minecraft:tnt", 8, { name = "Bombe", lore = { "ligne 1", "ligne 2" } })
    server.getScheduler():scheduleDelayedTask(function()
      local j2 = server.getPlayer(nom)
      j2:sendMessage("main " .. j2:getItemInHand())
      j2:sendMessage("nom [" .. j2:getItemInHandName() .. "] lignes " .. #j2:getItemInHandLore() .. " [" .. j2:getItemInHandLore()[2] .. "]")
      j2:setItemInHand()
      server.getScheduler():scheduleDelayedTask(function()
        local j3 = server.getPlayer(nom)
        j3:sendMessage("vide [" .. j3:getItemInHand() .. "]")
      end, 10)
    end, 10)
  end, 10)
end
server.registerEvents(T)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let started = std::time::Instant::now();
    let (mut tnt, mut empty, mut named) = (false, false, false);
    while !(tnt && empty && named) && started.elapsed() < Duration::from_secs(8) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(200)) {
            tnt |= body.windows(18).any(|w| w == b"main minecraft:tnt");
            // (le nom et la description donnés par le plugin se relisent sur l'objet tenu)
            let wanted = b"nom [Bombe] lignes 2 [ligne 2]";
            named |= body.windows(wanted.len()).any(|w| w == wanted);
            empty |= body.windows(7).any(|w| w == b"vide []");
        }
    }
    assert!(tnt, "la TNT est en main");
    assert!(
        named,
        "le nom et la description de l'objet tenu sont lus par le plugin"
    );
    assert!(empty, "la main est vidée");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Formulaires : le plugin ouvre un formulaire à boutons chez le joueur (ModalFormRequest),
/// le joueur clique (ModalFormResponse), et le plugin reçoit le bouton choisi.
#[test]
fn a_plugin_opens_a_form_and_gets_the_answer() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-forms-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_plugin(
        &dir,
        "Menus",
        r#"
local jeux = server.form("§g§rJEUX", "Où aller ?")
jeux:button("BEDWARS", "textures/ui/jeux/bedwars")
jeux:button("SKYWARS")
jeux:onSubmit(function(joueur, bouton) joueur:sendMessage("choix " .. bouton) end)
server.registerEvent("PlayerJoinEvent", function(event)
  local nom = event:getPlayer():getName()
  server.getScheduler():scheduleDelayedTask(function() jeux:send(nom) end, 6)
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let started = std::time::Instant::now();
    let mut form = None;
    while form.is_none() && started.elapsed() < Duration::from_secs(8) {
        if let Some((100, body)) = steve.poll_game(Duration::from_millis(200)) {
            form = Some(body);
        }
    }
    let body = form.expect("formulaire reçu");
    let mut pos = 0;
    let id = read_varu32(&body, &mut pos).unwrap();
    let len = read_varu32(&body, &mut pos).unwrap() as usize;
    let json = String::from_utf8(body[pos..pos + len].to_vec()).unwrap();
    assert!(
        json.contains(r#""type":"form""#)
            && json.contains("BEDWARS")
            && json.contains("textures/ui/jeux/bedwars"),
        "{}",
        json
    );
    // Clic sur le second bouton (numéroté 1 par le jeu), puis la réponse vide que le jeu
    // envoie parfois en fermant : elle doit être ignorée
    let mut answer = Vec::new();
    write_varu32(&mut answer, id);
    answer.extend_from_slice(&[1, 1, b'1', 0]);
    steve.game(101, &answer, Some(0xff));
    let mut closing = Vec::new();
    write_varu32(&mut closing, id);
    closing.extend_from_slice(&[0, 1, 0]);
    steve.game(101, &closing, Some(0xff));
    let started = std::time::Instant::now();
    let mut chosen = false;
    while !chosen && started.elapsed() < Duration::from_secs(5) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(200)) {
            chosen |= body.windows(7).any(|w| w == b"choix 2");
        }
    }
    assert!(chosen, "le plugin reçoit le bouton choisi");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Sécurité : un joueur connecté envoie, pour chaque numéro de paquet du jeu, des contenus
/// absurdes (au hasard, tronqués, remplis de 0xff, longueurs énormes). Le serveur ne doit
/// ni s'arrêter ni cesser de servir les autres joueurs. (Un paquet par lot, au rythme permis :
/// un joueur exclu pour un paquet illisible revient, pour que tous les paquets soient lus.)
#[test]
fn garbage_game_packets_from_a_player_do_not_crash() {
    let dir = std::env::temp_dir().join(format!("basalt-fuzz-jeu-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut x = 0x9e37_79b9u32;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut attacker = Client::join(addr, "Fuzz0");
    let (mut sent, mut rejoins) = (0, 0);
    for round in 0..6 {
        for id in 1..=330u32 {
            // (jamais la déconnexion volontaire, ni la demande de distance : elle sert de sonde)
            if id == 5 || id == 69 {
                continue;
            }
            let len = (rnd() % 160) as usize;
            let body: Vec<u8> = match round {
                0 => (0..len).map(|_| rnd() as u8).collect(),
                1 => vec![0xff; len],
                2 => vec![0; len],
                // entiers variables interminables et longueurs énormes
                3 => [0xff, 0xff, 0xff, 0xff, 0x0f]
                    .iter()
                    .cycle()
                    .take(len.max(5))
                    .copied()
                    .collect(),
                4 => {
                    let mut b: Vec<u8> = (0..len).map(|_| rnd() as u8).collect();
                    if b.len() > 2 {
                        b[0] = 0xfe;
                        b[1] = 0xff;
                    }
                    b
                }
                _ => (0..3 + len % 9).map(|_| rnd() as u8).collect(),
            };
            attacker.game(id, &body, Some(0xff));
            sent += 1;
            std::thread::sleep(Duration::from_millis(4));
            // Toutes les 20 : la session vit-elle encore ? Sinon (exclu), on revient
            if sent % 20 == 0 {
                attacker.drain_games(Duration::from_millis(5));
                attacker.game(69, &[8, 16], Some(0xff));
                let alive = (0..40).any(|_| {
                    matches!(attacker.poll_game(Duration::from_millis(25)), Some((70, _)))
                });
                if !alive {
                    rejoins += 1;
                    attacker = Client::join(addr, &format!("Fuzz{}", rejoins));
                }
            }
        }
    }
    eprintln!(
        "{} paquets absurdes envoyés, {} retours après exclusion",
        sent, rejoins
    );
    std::thread::sleep(Duration::from_millis(300));
    // Le serveur répond toujours, et un autre joueur entre et joue normalement
    let mut fresh = Client::new(addr);
    assert!(
        fresh.ping().starts_with("MCPE;"),
        "le serveur ne répond plus après {} paquets absurdes",
        sent
    );
    let _other = Client::join(addr, "Sain");
    assert!(!handle.is_finished(), "le serveur s'est arrêté");
    stop.store(true, Ordering::Relaxed);
    handle.join().expect("le serveur a paniqué");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un inventaire verrouillé (menu de plugin) : un joueur qui forge une demande pour en sortir
/// l'objet d'une case, ou y déposer le sien, est refusé ; le plugin reçoit seulement le clic.
#[test]
fn a_locked_menu_gives_nothing_to_a_forged_request() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-menu-verrou-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "menu",
        r#"
local menu = server.inventory("Boutique", 27)
menu:setItem(1, "minecraft:diamond", 64)
menu:onClick(function(joueur, case, objet, quantite)
  joueur:sendMessage("clic " .. case .. " " .. tostring(objet) .. " " .. quantite)
end)
server.command("menu", "ouvre", function(args, joueur) menu:open(joueur) end)
server.command("compte", "compte", function(args, joueur)
  joueur:sendMessage("en main [" .. joueur:getItemInHand() .. "]")
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| -> String {
        for _ in 0..40 {
            let t = String::from_utf8_lossy(&c.wait_for(9)).into_owned();
            if t.contains(needle) {
                return t;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    command(&mut steve, "/menu");
    steve.wait_for(46); // l'écran s'ouvre
                        // Demande forgée : prendre les 64 diamants de la case 1 (conteneur 7) vers l'inventaire
                        // (conteneur 12, case 0), puis une seconde qui échange les deux cases
    let slot = |container: u8, slot: u8, net: i32| {
        let mut v = vec![container, 0, slot];
        v.extend_from_slice(&net.to_le_bytes());
        v
    };
    for kind in [0u8, 2] {
        let mut body = vec![1u8, 0x03 /* id -2 en zigzag */, 1, 0, kind];
        if kind == 0 {
            body.push(64);
        }
        body.extend(slot(7, 0, 0));
        body.extend(slot(12, 0, 0));
        body.extend_from_slice(&[0, 0, 0, 0, 0]);
        steve.game(147, &body, Some(0xff));
        let answer = steve.wait_for(148);
        assert_eq!(
            answer.get(1),
            Some(&1),
            "demande refusée (réponse {:?})",
            answer
        );
        expect_text(&mut steve, "clic 1 minecraft:diamond 64");
    }
    command(&mut steve, "/compte");
    expect_text(&mut steve, "en main []");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dégâts de l'environnement : debout sur du magma, la tête dans la pierre, collé à un cactus ;
/// rien sur un sol ordinaire.
#[test]
fn cactus_magma_and_walls_hurt_players() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-contact-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "pieges",
        r#"
local Pieges = {}
function Pieges:onEntityDamage(event)
  server.broadcast("degat " .. event:getCause())
  event:cancel()
end
server.registerEvents(Pieges)
local ox, oy, oz
local poses = {}
local function pose(w, x, y, z, b)
  w:setBlock(x, y, z, b)
  poses[#poses + 1] = { x, y, z }
end
server.command("piege", "pose un piège", function(args, joueur)
  joueur:setGamemode(0)
  local w = server.getWorld()
  if not ox then
    local x, y, z = joueur:getPosition()
    ox, oy, oz = math.floor(x), math.floor(y + 0.01), math.floor(z)
  end
  for _, p in ipairs(poses) do w:setBlock(p[1], p[2], p[3], "minecraft:air") end
  poses = {}
  local kind = args[1]
  if kind == "magma" then
    pose(w, ox, oy - 1, oz, "minecraft:magma")
    joueur:teleport(ox + 0.5, oy, oz + 0.5)
  elseif kind == "mur" then
    pose(w, ox, oy + 1, oz, "minecraft:stone")
    joueur:teleport(ox + 0.5, oy, oz + 0.5)
  elseif kind == "baies" then
    pose(w, ox, oy, oz, "minecraft:sweet_berry_bush[growth=3]")
    joueur:teleport(ox + 0.3, oy, oz + 0.5)
    -- (il faut bouger dans le buisson pour s'y piquer : deux pas)
    server.getScheduler():scheduleDelayedTask(function() joueur:teleport(ox + 0.6, oy, oz + 0.5) end, 12)
    server.getScheduler():scheduleDelayedTask(function() joueur:teleport(ox + 0.35, oy, oz + 0.5) end, 24)
  elseif kind == "cactus" then
    pose(w, ox + 1, oy - 1, oz, "minecraft:sand")
    pose(w, ox + 1, oy, oz, "minecraft:cactus")
    joueur:teleport(ox + 1 + 1 / 16 - 0.3, oy, oz + 0.5)
  else
    pose(w, ox, oy - 1, oz, "minecraft:stone")
    joueur:teleport(ox + 0.5, oy, oz + 0.5)
  end
  joueur:sendMessage("pret " .. tostring(kind))
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Messages reçus pendant `wait` : le texte des messages de tchat
    let listen = |c: &mut Client, wait: Duration| -> String {
        let until = std::time::Instant::now() + wait;
        let mut seen = String::new();
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 9 {
                    seen.push_str(&String::from_utf8_lossy(&body));
                    seen.push('\n');
                }
            }
        }
        seen
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    // Un sol ordinaire : rien
    command(&mut steve, "/piege rien");
    let seen = listen(&mut steve, Duration::from_millis(1500));
    assert!(seen.contains("pret rien"), "{}", seen);
    assert!(
        !seen.contains("degat"),
        "aucun dégât sur un sol ordinaire : {}",
        seen
    );
    for (kind, cause) in [
        ("magma", "degat FIRE"),
        ("mur", "degat SUFFOCATION"),
        ("baies", "degat CONTACT"),
        ("cactus", "degat CONTACT"),
    ] {
        command(&mut steve, &format!("/piege {}", kind));
        let seen = listen(&mut steve, Duration::from_millis(2000));
        assert!(seen.contains(&format!("pret {}", kind)), "{}", seen);
        assert!(
            seen.contains(cause),
            "{} : {} attendu, reçu : {}",
            kind,
            cause,
            seen
        );
        // (une seule sorte de dégât à la fois)
        assert_eq!(
            seen.matches("degat ").filter(|_| true).count(),
            seen.matches(cause).count(),
            "{}",
            seen
        );
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur mort reste sur l'écran de mort (ou dans le tchat) sans envoyer de mouvements : il
/// n'est pas pris pour un jeu figé. Un joueur vivant muet, lui, l'est.
#[test]
fn a_dead_player_is_not_taken_for_a_frozen_game() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-gel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("gel-court"), "").unwrap();
    write_plugin(
        &dir,
        "gel",
        r#"
server.command("mort", "tue le joueur", function(args, joueur) joueur:setHealth(0) end)
server.command("la", "répond", function(args, joueur) joueur:sendMessage("toujours la " .. joueur.name) end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Vrai si le joueur répond encore (message reçu dans le délai)
    let answers = |c: &mut Client, name: &str| -> bool {
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            if let Some((9, body)) = c.poll_game(Duration::from_millis(100)) {
                if String::from_utf8_lossy(&body).contains(&format!("toujours la {}", name)) {
                    return true;
                }
            }
        }
        false
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    // Tous deux bougent une fois : le serveur sait que leur jeu envoie des mouvements
    steve.walk_to(0.5, 0.5);
    alex.walk_to(0.6, 0.6);
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/mort");
    // Plus aucun mouvement pendant 4 secondes (le double du délai)
    let until = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < until {
        steve.drain_games(Duration::from_millis(100));
        alex.drain_games(Duration::from_millis(100));
    }
    command(&mut steve, "/la");
    assert!(
        answers(&mut steve, "Steve"),
        "le joueur mort est resté connecté"
    );
    command(&mut alex, "/la");
    assert!(
        !answers(&mut alex, "Alex"),
        "le joueur vivant et muet a été coupé (jeu figé)"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coffre de l'Ender : le contenu suit le joueur d'un coffre de l'Ender à l'autre, chacun a le
/// sien, et il est enregistré avec le joueur.
#[test]
fn the_ender_chest_belongs_to_each_player() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-ender-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (x, -59, 1)
    let click = |x: u8| -> Vec<u8> {
        let hex = format!(
            "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001{:02x}7502\
             0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100",
            x * 2
        );
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let close = |c: &mut Client| {
        c.game(47, &[2, 0, 0], Some(0xff));
        assert_eq!(c.wait_for(47), vec![2, 0, 0]);
    };
    // Ouvre le coffre en (x, -59, 1) : rend le contenu envoyé (fenêtre 2)
    let open = |c: &mut Client, x: u8| -> Vec<u8> {
        c.game(30, &click(x), Some(0xff));
        let screen = c.wait_for(46);
        assert_eq!(screen[..2], [2, 0], "écran de coffre : {:02x?}", screen);
        loop {
            let content = c.wait_for(49);
            if content[0] == 2 {
                return content;
            }
        }
    };

    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 ender_chest");
    steve.wait_for(21);
    command(&mut steve, "/setblock 3 -59 1 ender_chest");
    steve.wait_for(21);
    command(&mut steve, "/give @s diamond 3");
    steve.wait_for(9);
    steve.wait_for(9);

    // Premier coffre : 27 cases vides ; les 3 diamants y passent (barre 28:0 -> coffre 7:5)
    let empty = open(&mut steve, 1);
    assert_eq!(empty[1], 27);
    let mut request = vec![1, 0x05, 1, 1, 1, 3];
    request.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]);
    request.extend_from_slice(&[7, 0, 5, 0, 0, 0, 0]);
    request.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &request, Some(0xff));
    let answer = steve.wait_for(148);
    assert_eq!(
        &answer[..4],
        &[1, 0, 0x05, 1],
        "demande acceptée : {:02x?}",
        answer
    );
    close(&mut steve);

    // L'autre coffre de l'Ender montre le même contenu
    let other = open(&mut steve, 3);
    assert!(
        other.len() > empty.len(),
        "les diamants suivent le joueur d'un coffre de l'Ender à l'autre"
    );

    // Alex, au même coffre (en même temps que Steve) : le sien, vide
    let mut alex = Client::join(addr, "Alex");
    std::thread::sleep(Duration::from_millis(300));
    let his = open(&mut alex, 3);
    assert_eq!(his.len(), empty.len(), "chacun son coffre de l'Ender");
    close(&mut alex);
    close(&mut steve);

    drop(steve);
    drop(alex);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    // Enregistré avec le joueur (case 5 : 3 diamants)
    let kept = basalt::player::PlayerData::load(&dir, "Steve")
        .unwrap()
        .unwrap();
    assert!(
        kept.items.iter().any(|(c, slot, item, count)| c == "ender"
            && *slot == 5
            && item == "minecraft:diamond"
            && *count == 3),
        "{:?}",
        kept.items
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Haut fourneau : il s'allume à l'extérieur quand il cuit (bloc « lit_blast_furnace »), et
/// le lingot qu'on en sort rapporte de l'expérience.
#[test]
fn a_furnace_lights_up_and_pays_experience() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-four-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    // Une demande d'inventaire d'une action : prendre (0) ou poser (1)
    let request = |id: u8, kind: u8, count: u8, from: (u8, u8), to: (u8, u8)| -> Vec<u8> {
        let mut r = vec![1, id, 1, 1, kind, count];
        r.extend_from_slice(&[from.0, 0, from.1, 0, 0, 0, 0]);
        r.extend_from_slice(&[to.0, 0, to.1, 0, 0, 0, 0]);
        r.extend_from_slice(&[0, 0, 0, 0, 0]);
        r
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 blast_furnace");
    steve.wait_for(21);
    command(&mut steve, "/give @s coal 1");
    steve.wait_for(9);
    command(&mut steve, "/give @s raw_gold 1");
    steve.wait_for(9);
    std::thread::sleep(Duration::from_millis(300));
    steve.drain_games(Duration::from_millis(200));

    // Charbon dans la case du combustible (24:1), or brut dans celle de l'ingrédient (25:0)
    steve.game(30, &click, Some(0xff));
    steve.wait_for(46);
    steve.game(147, &request(0x03, 1, 1, (28, 0), (24, 1)), Some(0xff));
    assert_eq!(steve.wait_for(148)[1], 0, "charbon posé");
    steve.game(147, &request(0x05, 1, 1, (28, 1), (25, 0)), Some(0xff));
    assert_eq!(steve.wait_for(148)[1], 0, "or brut posé");
    // Le four s'allume : son bloc change pour tout le monde
    let lit = steve.wait_for(21);
    assert!(!lit.is_empty());
    // Cuisson : 100 ticks dans un haut fourneau (5 s), puis le lingot sort (26:2 -> barre 28:2)
    std::thread::sleep(Duration::from_millis(5600));
    steve.drain_games(Duration::from_millis(100));
    steve.game(147, &request(0x07, 0, 1, (26, 2), (28, 2)), Some(0xff));
    // Un point d'expérience (1 par lingot d'or) : une orbe tombe aux pieds du joueur (elle
    // part avant la réponse à la demande)
    let (mut orb, mut answer) = (false, None);
    let started = std::time::Instant::now();
    while !(orb && answer.is_some()) && started.elapsed() < Duration::from_secs(3) {
        match steve.poll_game(Duration::from_millis(100)) {
            Some((13, body)) => orb |= body.windows(16).any(|w| w == b"minecraft:xp_orb"),
            Some((148, body)) => answer = Some(body),
            _ => {}
        }
    }
    assert_eq!(answer.map(|a| a[1]), Some(0), "lingot sorti");
    assert!(orb, "le lingot sorti du four rapporte de l'expérience");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Abeilles : sous la pluie, une abeille rentre dans la ruche voisine ; une ruche pleine se
/// récolte aux cisailles (le miel retombe à 0), et sans feu de camp les abeilles sortent.
#[test]
fn bees_go_home_and_a_full_hive_is_harvested() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-abeilles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "ruche",
        r#"
server.command("ruche", "pose une ruche pleine", function(args, joueur)
  server.getWorld():setBlock(1, -59, 1, "minecraft:beehive[honey_level=5,direction=0]")
end)
server.command("niveau", "dit le niveau de miel", function(args, joueur)
  local s = server.getWorld():getBlock(1, -59, 1).state
  local dit = false
  for n = 0, 5 do
    if s == server.blockState("minecraft:beehive[honey_level=" .. n .. ",direction=0]") then joueur:sendMessage("miel " .. n) dit = true end
  end
  if not dit then joueur:sendMessage("miel inconnu " .. tostring(s) .. " " .. tostring(server.blockName(s))) end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..60 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/time set 1000");
    command(&mut steve, "/ruche");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/niveau");
    expect_text(&mut steve, "miel 5");
    // Une abeille devant la porte (au sud), puis la pluie : elle rentre (elle disparaît)
    command(&mut steve, "/summon bee 1.5 -58.8 2.5");
    let mut bee = None;
    let started = std::time::Instant::now();
    while bee.is_none() && started.elapsed() < Duration::from_secs(5) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(100)) {
            if body.windows(13).any(|w| w == b"minecraft:bee") {
                bee = Some(ids_of(&body).0);
            }
        }
    }
    let bee = bee.expect("abeille montrée");
    command(&mut steve, "/weather rain");
    let mut home = false;
    let started = std::time::Instant::now();
    while !home && started.elapsed() < Duration::from_secs(20) {
        if let Some((14, body)) = steve.poll_game(Duration::from_millis(100)) {
            home = body == bee;
        }
    }
    assert!(home, "sous la pluie, l'abeille est rentrée dans la ruche");
    // Récolte aux cisailles, en survie : le miel retombe à 0, et l'abeille sort, fâchée
    command(&mut steve, "/weather clear");
    command(&mut steve, "/give @s shears");
    command(&mut steve, "/gamemode survival");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    let mut out = false;
    let started = std::time::Instant::now();
    while !out && started.elapsed() < Duration::from_secs(3) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(100)) {
            out = body.windows(13).any(|w| w == b"minecraft:bee");
        }
    }
    assert!(
        out,
        "sans feu de camp, les abeilles sortent de la ruche récoltée"
    );
    // (le jeu n'accepte que 8 commandes par 5 secondes et par joueur : on laisse passer le délai)
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/niveau");
    expect_text(&mut steve, "miel 0");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Bannière et tête posées : le jeu reçoit leurs données (couleur de la bannière, sorte et
/// orientation de la tête), sans lesquelles il les dessine sans couleur ou de face.
#[test]
fn banners_and_heads_keep_their_looks() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-banniere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le dessus du bloc (x, -59, 1)
    let click = |x: u8| -> Vec<u8> {
        let hex = format!(
            "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001{:02x}7502\
             0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100",
            x * 2
        );
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    // Données d'un bloc (BlockActorData) contenant ce mot, attendues quelques secondes
    let actor_data = |c: &mut Client, word: &[u8]| -> Option<Vec<u8>> {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if let Some((56, body)) = c.poll_game(Duration::from_millis(100)) {
                if body.windows(word.len()).any(|w| w == word) {
                    return Some(body);
                }
            }
        }
        None
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 stone");
    command(&mut steve, "/setblock 3 -59 1 stone");
    // Une bannière bleue (variante 4) posée sur la pierre
    command(&mut steve, "/give @s banner 1 4");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click(1), Some(0xff));
    let banner = actor_data(&mut steve, b"Banner").expect("données de la bannière envoyées");
    // (champ « Base », entier : la variante 4, en entier zigzag)
    assert!(
        banner.windows(5).any(|w| w == [b'B', b'a', b's', b'e', 8]),
        "couleur de la bannière : {:02x?}",
        banner
    );
    // Une tête de squelette posée au sol : sa sorte et son orientation
    command(&mut steve, "/clear");
    command(&mut steve, "/give @s skeleton_skull");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click(3), Some(0xff));
    let skull = actor_data(&mut steve, b"Skull").expect("données de la tête envoyées");
    assert!(
        skull.windows(8).any(|w| w == b"Rotation"),
        "orientation de la tête : {:02x?}",
        skull
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    // Enregistrées avec le monde : relues au redémarrage
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    assert!(
        actor_data(&mut steve, b"Banner").is_some() || actor_data(&mut steve, b"Banner").is_some(),
        "bannière renvoyée après un redémarrage"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tortues : nourries d'herbe marine, deux tortues adultes s'éprennent (cœurs).
#[test]
fn turtles_take_seagrass_and_fall_in_love() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-tortues-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/give @s seagrass 8");
    std::thread::sleep(Duration::from_millis(800));
    command(&mut steve, "/summon turtle ~2 ~ ~2");
    command(&mut steve, "/summon turtle ~-2 ~ ~2");
    let mut turtles: Vec<u8> = Vec::new();
    let started = std::time::Instant::now();
    while turtles.len() < 2 && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(16).any(|w| w == b"minecraft:turtle") && !turtles.contains(&body[1]) {
                turtles.push(body[1]);
            }
        }
    }
    assert_eq!(turtles.len(), 2, "deux tortues montrées");
    for t in &turtles {
        let mut click = vec![0x00, 0x03, 0x00, *t, 0x00];
        click.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        steve.game(30, &click, Some(0xff));
        std::thread::sleep(Duration::from_millis(200));
    }
    // Cœurs (événement 21 de l'acteur) au-dessus des tortues nourries
    let mut love = false;
    let started = std::time::Instant::now();
    while !love && started.elapsed() < Duration::from_secs(5) {
        if let Some((27, body)) = steve.poll_game(Duration::from_millis(200)) {
            love = body.len() > 1 && turtles.contains(&body[0]) && body[1] == 21;
        }
    }
    assert!(love, "les tortues nourries d'herbe marine s'éprennent");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Panneau : posé, son éditeur s'ouvre ; le texte écrit revient au serveur et part chez les
/// autres joueurs. Liane : accrochée au flanc du bloc cliqué.
#[test]
fn signs_are_written_and_vines_cling_to_the_side() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-panneau-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "liane",
        r#"
server.command("liane", "dit la liane posée", function(args, joueur)
  local s = server.getWorld():getBlock(3, -59, 0).state
  for bits = 0, 15 do
    if s == server.blockState("minecraft:vine[vine_direction_bits=" .. bits .. "]") then joueur:sendMessage("liane " .. bits) end
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit relevé avec le vrai jeu (1.26.65) sur le bloc (x, -59, 1), face au choix
    let click = |x: u8, face: u8| -> Vec<u8> {
        let hex = format!(
            "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001{:02x}7502{:02x}\
             00001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100",
            x * 2,
            face
        );
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let wait = |c: &mut Client, id: u32, word: &[u8]| -> Option<Vec<u8>> {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if let Some((got, body)) = c.poll_game(Duration::from_millis(100)) {
                if got == id && (word.is_empty() || body.windows(word.len()).any(|w| w == word)) {
                    return Some(body);
                }
            }
        }
        None
    };
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    command(&mut steve, "/setblock 1 -59 1 stone");
    command(&mut steve, "/setblock 3 -59 1 stone");
    command(&mut steve, "/give @s oak_sign");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(200));
    // Le panneau posé sur la pierre : l'éditeur s'ouvre (OpenSign, en (1, -58, 1))
    steve.game(30, &click(1, 1), Some(0xff));
    let open = wait(&mut steve, 303, &[]).expect("éditeur du panneau ouvert");
    assert_eq!(
        open,
        vec![2, 0x73, 2, 1],
        "position du panneau et face avant"
    );
    // Le texte écrit revient : Alex le reçoit
    alex.drain_games(Duration::from_millis(200));
    let tag = basalt::nbt::Tag::compound(vec![
        ("id", basalt::nbt::Tag::string("Sign")),
        (
            "FrontText",
            basalt::nbt::Tag::compound(vec![("Text", basalt::nbt::Tag::string("Bonjour Basalt"))]),
        ),
    ]);
    let mut body = vec![2, 0x73, 2];
    body.extend_from_slice(&basalt::nbt::write_network(&tag));
    steve.game(56, &body, Some(0xff));
    assert!(
        wait(&mut alex, 56, b"Bonjour Basalt").is_some(),
        "le texte du panneau part chez les autres joueurs"
    );
    // Liane posée sur la face nord de la pierre (en (3, -59, 0)) : accrochée au sud de sa case
    command(&mut steve, "/clear");
    command(&mut steve, "/give @s vine");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click(3, 2), Some(0xff));
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/liane");
    assert!(
        wait(&mut steve, 9, b"liane 1").is_some(),
        "liane accrochée au bloc cliqué (bit sud)"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Redstone : un bloc de redstone posé au bout d'une poudre allume la lampe à l'autre bout,
/// et la poudre porte son signal ; le bloc retiré, la lampe s'éteint.
#[test]
fn redstone_dust_lights_a_lamp() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-redstone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Changements de blocs reçus : position -> états successifs
    fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*at)?;
            *at += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let zig = |v: u64| ((v >> 1) as i64 ^ -((v & 1) as i64)) as i32;
    let mut states: std::collections::HashMap<(i32, i32, i32), Vec<u64>> =
        std::collections::HashMap::new();
    let listen =
        |c: &mut Client,
         ms: u64,
         states: &mut std::collections::HashMap<(i32, i32, i32), Vec<u64>>| {
            let until = std::time::Instant::now() + Duration::from_millis(ms);
            while std::time::Instant::now() < until {
                if let Some((21, body)) = c.poll_game(Duration::from_millis(50)) {
                    let mut at = 0;
                    let (Some(x), Some(y), Some(z), Some(s)) = (
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                    ) else {
                        continue;
                    };
                    states.entry((zig(x), zig(y), zig(z))).or_default().push(s);
                }
            }
        };
    command(&mut steve, "/setblock 10 -60 10 redstone_lamp");
    command(&mut steve, "/fill 11 -60 10 13 -60 10 redstone_wire");
    listen(&mut steve, 800, &mut states);
    let lamp_off = *states
        .get(&(10, -60, 10))
        .and_then(|s| s.last())
        .expect("lampe posée");
    command(&mut steve, "/setblock 14 -60 10 redstone_block");
    listen(&mut steve, 1000, &mut states);
    let lamp = states.get(&(10, -60, 10)).cloned().unwrap_or_default();
    assert!(
        lamp.last() != Some(&lamp_off),
        "la lampe s'allume : {:?}",
        lamp
    );
    assert!(
        states
            .get(&(11, -60, 10))
            .map(|s| s.len() >= 2)
            .unwrap_or(false),
        "la poudre change d'état"
    );
    command(&mut steve, "/setblock 14 -60 10 air");
    listen(&mut steve, 1000, &mut states);
    assert_eq!(
        states.get(&(10, -60, 10)).and_then(|s| s.last()),
        Some(&lamp_off),
        "la lampe s'éteint"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Clic droit sur des blocs qui servent sans écran : la hache écorce une bûche, un seau
/// remplit un chaudron, une part de gâteau se mange, une plante se pose dans un pot.
#[test]
fn blocks_answer_a_right_click() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-clics-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "clics",
        r#"
server.command("pose", "pose un bloc", function(args, joueur)
  server.getWorld():setBlock(1, -59, 1, args[1])
end)
server.command("voie", "pose une voie de x = 1 à 12", function(args, joueur)
  local w = server.getWorld()
  w:setBlock(0, -59, 1, "minecraft:stone")
  w:setBlock(1, -60, 1, "minecraft:redstone_block")
  w:setBlock(1, -59, 1, "minecraft:golden_rail[rail_direction=1,rail_data_bit=1]")
  for x = 2, 12 do w:setBlock(x, -59, 1, "minecraft:rail[rail_direction=1]") end
end)
server.command("est", "dit si le bloc est celui-ci", function(args, joueur)
  local s = server.getWorld():getBlock(1, -59, 1).state
  if s == server.blockState(args[1]) then joueur:sendMessage("oui " .. args[1]) else joueur:sendMessage("non " .. tostring(server.blockName(s))) end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..60 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ({:?})", needle, seen);
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    let step = |steve: &mut Client, give: &str, block: &str, expected: &str| {
        // (le jeu n'accepte que 8 commandes par 5 secondes et par joueur)
        std::thread::sleep(Duration::from_millis(5200));
        command(steve, "/gamemode creative");
        command(steve, "/clear");
        if !give.is_empty() {
            command(steve, &format!("/give @s {}", give));
        }
        command(steve, &format!("/pose {}", block));
        std::thread::sleep(Duration::from_millis(500));
        steve.drain_games(Duration::from_millis(200));
        steve.game(30, &click, Some(0xff));
        std::thread::sleep(Duration::from_millis(300));
        command(steve, &format!("/est {}", expected));
        expect_text(steve, &format!("oui {}", expected));
    };
    step(
        &mut steve,
        "iron_axe",
        "minecraft:oak_log",
        "minecraft:stripped_oak_log",
    );
    step(
        &mut steve,
        "water_bucket",
        "minecraft:cauldron",
        "minecraft:cauldron[fill_level=6,cauldron_liquid=water]",
    );
    step(
        &mut steve,
        "",
        "minecraft:cake",
        "minecraft:cake[bite_counter=1]",
    );
    step(
        &mut steve,
        "honeycomb",
        "minecraft:copper_block",
        "minecraft:waxed_copper",
    );
    step(
        &mut steve,
        "poppy",
        "minecraft:flower_pot",
        "minecraft:flower_pot[update_bit=1]",
    );
    // Un porte-armure posé sur le bloc cliqué : le jeu le voit apparaître
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/clear");
    command(&mut steve, "/give @s armor_stand");
    command(&mut steve, "/pose minecraft:stone");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    let mut stand = None;
    for _ in 0..40 {
        let body = steve.wait_for(13);
        if String::from_utf8_lossy(&body).contains("minecraft:armor_stand") {
            // AddActor : numéro unique, puis numéro d'exécution (varints d'un octet ici)
            stand = Some(body[1]);
            break;
        }
    }
    let stand = stand.expect("porte-armure jamais montré");
    assert!(stand < 0x80, "numéro du porte-armure sur plus d'un octet");
    // Un wagonnet posé sur un rail de propulsion alimenté, contre un mur : il part et roule
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/clear");
    command(&mut steve, "/give @s minecart");
    command(&mut steve, "/voie");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    fn varint(b: &[u8], at: &mut usize) -> u64 {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = b.get(*at).copied().unwrap_or(0);
            *at += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        v
    }
    let mut cart = None;
    for _ in 0..40 {
        let body = steve.wait_for(13);
        if String::from_utf8_lossy(&body).contains("minecraft:minecart") {
            let mut p = 0;
            let _ = varint(&body, &mut p);
            cart = Some(varint(&body, &mut p));
            break;
        }
    }
    let cart = cart.expect("wagonnet jamais montré");
    // MoveActorAbsolute : identifiant, drapeaux, x (f32)
    let mut farthest = 0.0f32;
    for _ in 0..400 {
        let body = steve.wait_for(18);
        let mut p = 0;
        if varint(&body, &mut p) != cart {
            continue;
        }
        p += 1;
        let x = f32::from_le_bytes(body[p..p + 4].try_into().unwrap());
        farthest = farthest.max(x);
        if farthest > 4.0 {
            break;
        }
    }
    assert!(
        farthest > 4.0,
        "le wagonnet n'a pas roulé (x = {})",
        farthest
    );
    // Un coup porté de loin (jeu modifié) ne le casse pas ; de près, si (créatif : un coup)
    let hit: Vec<u8> = {
        let mut b = vec![0x00, 0x03, 0x00, stand, 0x01];
        b.extend_from_slice(&[0; 9]);
        b
    };
    std::thread::sleep(Duration::from_millis(5200));
    // (à quinze blocs : toujours en vue, mais hors de portée de bras)
    command(&mut steve, "/tp 16.5 -58 1.5");
    std::thread::sleep(Duration::from_millis(400));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &hit, Some(0xff));
    let after = steve.drain_games(Duration::from_millis(500));
    assert!(
        !after.iter().any(|(id, _)| *id == 14),
        "porte-armure cassé à quinze blocs"
    );
    command(&mut steve, "/tp 1.5 -58 3.5");
    std::thread::sleep(Duration::from_millis(400));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &hit, Some(0xff));
    steve.wait_for(14);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Paquets du jeu au contenu absurde, une fois le joueur en jeu : chaque numéro de paquet
/// reçoit des corps aléatoires (vides, courts, longs, parfois plausibles). Aucun ne doit
/// arrêter le serveur ; au pire, le joueur fautif est déconnecté.
#[test]
fn garbage_game_packets_do_not_crash() {
    let dir = std::env::temp_dir().join(format!("basalt-fuzz-game-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    let (addr, stop, handle) = start(&dir);
    let rounds: usize = std::env::var("BASALT_FUZZ_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let mut x = 0x9e37_79b9u32;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut joins = 0;
    let mut c = Client::join(addr, "Fuzz0");
    for round in 0..rounds {
        for id in 1..=330u32 {
            // Plusieurs corps par numéro, dans un même lot
            let mut batch = Vec::new();
            for k in 0..12 {
                let len = match k % 4 {
                    0 => (rnd() % 4) as usize,
                    1 => (rnd() % 24) as usize,
                    2 => (rnd() % 160) as usize,
                    _ => (rnd() % 1200) as usize,
                };
                let mut body: Vec<u8> = (0..len).map(|_| (rnd() >> 8) as u8).collect();
                // Des petits nombres de temps en temps : longueurs et indices plausibles
                if k % 3 == 0 {
                    for b in body.iter_mut() {
                        if rnd() % 3 == 0 {
                            *b = (rnd() % 4) as u8;
                        }
                    }
                }
                let mut inner = Vec::new();
                write_varu32(&mut inner, id);
                inner.extend_from_slice(&body);
                write_varu32(&mut batch, inner.len() as u32);
                batch.extend_from_slice(&inner);
            }
            let mut p = vec![0xfe, 0xff];
            p.extend_from_slice(&batch);
            c.send(&p);
            std::thread::sleep(Duration::from_millis(4));
            // Joueur déconnecté (abus détecté) : un autre prend sa place
            if id % 30 == 0 {
                let _ = c.drain_games(Duration::from_millis(5));
                if c.sock.recv(Duration::from_millis(1)).is_err() {
                    joins += 1;
                    c = Client::join(addr, &format!("Fuzz{}", joins));
                }
            }
            assert!(
                !handle.is_finished(),
                "le serveur s'est arrêté (tour {}, paquet {})",
                round,
                id
            );
        }
    }
    let mut fresh = Client::new(addr);
    assert!(fresh.ping().starts_with("MCPE;"));
    stop.store(true, Ordering::Relaxed);
    handle.join().expect("le serveur a planté");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un client seul qui prétend que son jeu refuse un paquet (156) ne coupe rien pour les
/// autres : le repli pour tout le serveur attend qu'une seconde adresse le confirme.
#[test]
fn a_lone_false_refusal_does_not_degrade_the_server() {
    let dir = std::env::temp_dir().join(format!("basalt-faux-refus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut liar = Client::join(addr, "Menteur");
    // AddPlayer (12) « illisible », répété : type 0, gravité 0, paquet 12, sans contexte
    for _ in 0..50 {
        liar.game(156, &[0, 0, 24, 0], Some(0xff));
    }
    std::thread::sleep(Duration::from_millis(300));
    let mut honest = Client::join(addr, "Honnete");
    let seen = liar.wait_for(12);
    assert!(
        seen.windows(7).any(|w| w == b"Honnete"),
        "les autres joueurs apparaissent toujours"
    );
    let seen = honest.wait_for(12);
    assert!(seen.windows(7).any(|w| w == b"Menteur"));
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les plugins lisent et changent ce que le jeu garde : inventaire du joueur et coffre de
/// l'Ender, contenu d'un coffre posé et texte d'un panneau, heure, météo et règles du jeu.
#[test]
fn a_plugin_reads_and_changes_inventories_chests_signs_and_time() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-vanilla-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local T = {}
function T:onPlayerJoin(e)
  local nom = e:getPlayer():getName()
  server.getScheduler():scheduleDelayedTask(function()
    local j = server.getPlayer(nom)
    local monde = server.getWorld()
    local inv = j:getInventory()
    inv:setItem(0, server.item("minecraft:diamond_sword", 1, { customName = "Lame", enchantments = { sharpness = 3 }, unbreakable = true }))
    inv:setItem(4, "minecraft:apple", 12)
    -- (relu tout de suite, dans le même appel)
    j:sendMessage("aussitot " .. inv:getItem(4):getName() .. " " .. inv:getItem(4):getCount())
    j:getEnderInventory():setItem(2, "minecraft:emerald", 9)
    j:getArmorInventory():setHelmet("minecraft:iron_helmet")
    local x, y, z = j:getPosition()
    x, y, z = math.floor(x) + 2, math.floor(y), math.floor(z)
    monde:setBlock(x, y, z, "minecraft:chest")
    monde:setBlock(x, y, z + 2, "minecraft:standing_sign")
    monde:setTime(6000)
    monde:stopTime()
    monde:setWeather("rain", 60)
    monde:setGameRule("keepInventory", true)
    server.getScheduler():scheduleDelayedTask(function()
      local coffre = monde:getTile(x, y, z)
      coffre:getInventory():setItem(3, "minecraft:gold_ingot", 7)
      monde:getTile(x, y, z + 2):setText({ "Bonjour", "toi" })
      server.getScheduler():scheduleDelayedTask(function()
        local j2 = server.getPlayer(nom)
        local inv2 = j2:getInventory()
        local epee = inv2:getItem(0)
        j2:sendMessage("epee " .. epee:getName() .. " " .. epee:getCustomName() .. " " .. epee:getEnchantmentLevel("sharpness") .. " " .. tostring(epee:isUnbreakable()) .. " " .. #epee:getLore())
        j2:sendMessage("pomme " .. inv2:getItem(4):getCount() .. " contient " .. tostring(inv2:contains("minecraft:apple", 10)))
        j2:sendMessage("ender " .. j2:getEnderInventory():getItem(2):getName() .. " " .. j2:getEnderInventory():getItem(2):getCount())
        j2:sendMessage("casque " .. j2:getArmorInventory():getHelmet():getName())
        local c = monde:getTile(x, y, z)
        j2:sendMessage("coffre " .. c:getType() .. " " .. c:getInventory():getSize() .. " " .. c:getInventory():getItem(3):getName() .. " " .. c:getInventory():getItem(3):getCount())
        j2:sendMessage("panneau " .. monde:getTile(x, y, z + 2):getText()[1] .. "/" .. monde:getTile(x, y, z + 2):getText()[2])
        j2:sendMessage("heure " .. monde:getTimeOfDay() .. " " .. tostring(monde:isTimeStopped()) .. " " .. monde:getWeather() .. " " .. tostring(monde:getGameRule("keepInventory")))
        local reste = inv2:addItem(server.item("minecraft:apple", 60))
        j2:sendMessage("ajout " .. #reste)
      end, 10)
    end, 10)
  end, 10)
end
server.registerEvents(T)
"#;
    write_plugin(&dir, "vanille", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let wanted: [&[u8]; 9] = [
        b"aussitot minecraft:apple 12",
        b"epee minecraft:diamond_sword Lame 3 true 0",
        b"pomme 12 contient true",
        b"ender minecraft:emerald 9",
        b"casque minecraft:iron_helmet",
        b"coffre Chest 27 minecraft:gold_ingot 7",
        b"panneau Bonjour/toi",
        b"heure 6000 true rain true",
        b"ajout 0",
    ];
    let mut seen = [false; 9];
    let started = std::time::Instant::now();
    while !seen.iter().all(|s| *s) && started.elapsed() < Duration::from_secs(10) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(200)) {
            for (i, w) in wanted.iter().enumerate() {
                seen[i] |= body.windows(w.len()).any(|x| x == *w);
            }
        }
    }
    for (i, w) in wanted.iter().enumerate() {
        assert!(seen[i], "attendu : {}", String::from_utf8_lossy(w));
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Difficulté : le jeu la reçoit, `/difficulty` la change (SetDifficulty pour tous), le
/// paisible fait disparaître les monstres, et un plugin la lit et la change.
#[test]
fn difficulty_is_sent_changed_and_peaceful_clears_monsters() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-difficulty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "difficulte",
        r#"
local D = {}
function D:onPlayerChat(event)
  local m = event:getMessage()
  if m == "quelle" then
    event:getPlayer():sendMessage("diff " .. server.getDifficulty() .. " " .. server.getDifficultyLevel())
  elseif m == "facile" then
    server.setDifficulty("e")
    event:getPlayer():sendMessage("aussitot " .. server.getWorld():getDifficulty())
  end
end
server.registerEvents(D)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let chat = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(5);
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    // Attend un paquet de ce numéro dont le contenu remplit la condition
    let expect = |c: &mut Client, id: u32, what: &str, ok: &dyn Fn(&[u8]) -> bool| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Some((got, body)) = c.poll_game(Duration::from_millis(200)) {
                if got == id && ok(&body) {
                    return body;
                }
            }
        }
        panic!("jamais reçu : {}", what);
    };
    let has = |needle: &'static str| {
        move |b: &[u8]| b.windows(needle.len()).any(|w| w == needle.as_bytes())
    };

    command(&mut steve, "/difficulty");
    expect(
        &mut steve,
        9,
        "difficulté normale",
        &has("normale (normal)"),
    );
    chat(&mut steve, "quelle");
    expect(&mut steve, 9, "plugin : normal", &has("diff normal 2"));

    command(&mut steve, "/difficulty hard");
    expect(&mut steve, 60, "SetDifficulty difficile", &|b| b == [3]);
    expect(
        &mut steve,
        9,
        "réponse de /difficulty",
        &has("difficile (hard)"),
    );
    command(&mut steve, "/difficulty licorne");
    expect(&mut steve, 9, "refus", &has("inconnue"));

    // Un zombie invoqué disparaît en paisible
    command(&mut steve, "/summon zombie ~3 ~ ~3");
    let added = expect(&mut steve, 13, "le zombie", &has("minecraft:zombie"));
    command(&mut steve, "/difficulty 0");
    expect(&mut steve, 60, "SetDifficulty paisible", &|b| b == [0]);
    let zombie = added[0];
    expect(&mut steve, 14, "le zombie retiré", &|b| {
        b.first() == Some(&zombie)
    });

    // Un plugin la change
    chat(&mut steve, "facile");
    let (mut read, mut sent) = (false, false);
    let started = std::time::Instant::now();
    while !(read && sent) && started.elapsed() < Duration::from_secs(10) {
        match steve.poll_game(Duration::from_millis(200)) {
            Some((9, b)) => read |= has("aussitot easy")(&b),
            Some((60, b)) => sent |= b == [1],
            _ => {}
        }
    }
    assert!(
        read,
        "le plugin relit aussitôt la difficulté qu'il a changée"
    );
    assert!(sent, "SetDifficulty facile");
    chat(&mut steve, "quelle");
    expect(&mut steve, 9, "plugin : easy", &has("diff easy 1"));

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Blocs de plugin vivants et événements du monde : un bloc qui émet du courant allume une
/// lampe, un bloc qui écoute le courant l'apprend, une mise à jour programmée arrive, et un
/// plugin empêche l'eau de couler.
#[test]
fn plugin_blocks_feel_redstone_and_plugins_stop_water() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-courant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
server.blocks.create("essai:pile", { name = "Pile", texture = "redstone_block", power = 15, creative = false })
server.blocks.create("essai:capteur", { name = "Capteur", texture = "observer_front", creative = false,
  onRedstone = function(bloc, puissance, avant)
    server.broadcast("capteur " .. puissance .. " " .. avant)
  end,
  onScheduledUpdate = function(bloc)
    server.broadcast("programme " .. bloc:getName())
  end,
})
local T = {}
local lampe_vue = false
function T:onBlockRedstone(event)
  if event:getBlock():getName() == "minecraft:lit_redstone_lamp" and not lampe_vue then
    lampe_vue = true
    server.broadcast("lampe allumee " .. event:getPower())
  end
end
function T:onBlockSpread(event)
  if event:getNewBlock():find("water") then event:cancel() end
end
function T:onPlayerJoin(e)
  local nom = e:getPlayer():getName()
  server.getScheduler():scheduleDelayedTask(function()
    local monde = server.getWorld()
    local x, y, z = server.getPlayer(nom):getPosition()
    x, y, z = math.floor(x) + 3, math.floor(y), math.floor(z)
    monde:setBlock(x, y, z, "minecraft:redstone_lamp")
    monde:setBlock(x + 1, y, z, "essai:pile")
    monde:setBlock(x, y, z + 3, "essai:capteur")
    monde:setBlock(x - 4, y, z + 6, "minecraft:water")
    server.getScheduler():scheduleDelayedTask(function()
      monde:setBlock(x + 1, y, z + 3, "minecraft:redstone_block")
      monde:scheduleBlockUpdate(x, y, z + 3, 10)
      server.getScheduler():scheduleDelayedTask(function()
        local voisin = monde:getBlock(x - 3, y, z + 6):getName()
        server.broadcast("eau " .. voisin)
      end, 30)
    end, 10)
  end, 10)
end
server.registerEvents(T)
"#;
    write_plugin(&dir, "courant", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let wanted: [&[u8]; 4] = [
        b"lampe allumee 15",
        b"capteur 15 0",
        b"programme essai:capteur",
        b"eau minecraft:air",
    ];
    let mut seen = [false; 4];
    let started = std::time::Instant::now();
    while !seen.iter().all(|s| *s) && started.elapsed() < Duration::from_secs(10) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(200)) {
            for (i, w) in wanted.iter().enumerate() {
                seen[i] |= body.windows(w.len()).any(|x| x == *w);
            }
        }
    }
    for (i, w) in wanted.iter().enumerate() {
        assert!(seen[i], "attendu : {}", String::from_utf8_lossy(w));
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un générateur de monstres posé à la main ne fait rien ; un œuf d'apparition (en créatif)
/// lui donne sa créature, qui tourne dans la cage chez le joueur, puis naît autour de lui.
#[test]
fn a_placed_spawner_takes_a_creature_from_a_spawn_egg() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-spawner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit sur le bloc (1, -59, 1), relevé avec le vrai jeu (voir le test du coffre)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 mob_spawner");
    steve.wait_for(21);
    command(&mut steve, "/give @s parrot_spawn_egg");
    steve.wait_for(9);
    steve.wait_for(9);
    steve.game(30, &click, Some(0xff));
    // (aucun perroquet n'apparaît seul : les animaux naturels sont coupés dans ces tests)
    let (mut shown, mut born) = (false, false);
    let started = std::time::Instant::now();
    while !(shown && born) && started.elapsed() < Duration::from_secs(15) {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(300)) {
            let parrot = body.windows(16).any(|w| w == b"minecraft:parrot");
            shown |= id == 56 && parrot;
            born |= id == 13 && parrot;
        }
    }
    assert!(shown, "le générateur montre sa créature (BlockActorData)");
    assert!(born, "un perroquet naît du générateur");
    stop.store(true, Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rcon_runs_commands_and_query_lists_players() {
    use std::io::{Read, Write};
    let dir = std::env::temp_dir().join(format!("basalt-e2e-rcon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rcon_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let query_port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        dir.join("rcon-query"),
        format!("{} {} mot-de-passe-solide", rcon_port, query_port),
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut c = Client::join(addr, "steve");
    let packet = |id: i32, kind: i32, text: &str| {
        let mut out = ((text.len() + 10) as i32).to_le_bytes().to_vec();
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    };
    let read = |s: &mut std::net::TcpStream| {
        let mut len = [0u8; 4];
        s.read_exact(&mut len).unwrap();
        let mut body = vec![0u8; i32::from_le_bytes(len) as usize];
        s.read_exact(&mut body).unwrap();
        let id = i32::from_le_bytes(body[0..4].try_into().unwrap());
        (
            id,
            String::from_utf8_lossy(&body[8..body.len() - 2]).into_owned(),
        )
    };
    let mut s = std::net::TcpStream::connect(("127.0.0.1", rcon_port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(&packet(1, 3, "mot-de-passe-solide")).unwrap();
    assert_eq!(read(&mut s).0, 1);
    s.write_all(&packet(2, 2, "list")).unwrap();
    let (id, text) = read(&mut s);
    assert_eq!(id, 2);
    assert!(text.contains("steve"), "réponse RCON : {:?}", text);
    // Une commande qui touche le jeu : le message arrive au joueur
    s.write_all(&packet(3, 2, "say coucou depuis la console"))
        .unwrap();
    let _ = read(&mut s);
    let mut seen = false;
    for _ in 0..40 {
        if String::from_utf8_lossy(&c.wait_for(9)).contains("coucou depuis la console") {
            seen = true;
            break;
        }
    }
    assert!(seen, "le message de /say n'est pas arrivé");
    // Query : poignée de main puis état complet
    let q = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    q.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    q.send_to(&[0xFE, 0xFD, 9, 0, 0, 0, 5], ("127.0.0.1", query_port))
        .unwrap();
    let mut buf = [0u8; 2048];
    let n = q.recv(&mut buf).unwrap();
    let tok: i32 = std::str::from_utf8(&buf[5..n - 1])
        .unwrap()
        .parse()
        .unwrap();
    let mut req = vec![0xFE, 0xFD, 0, 0, 0, 0, 5];
    req.extend_from_slice(&tok.to_be_bytes());
    req.extend_from_slice(&[0, 0, 0, 0]);
    q.send_to(&req, ("127.0.0.1", query_port)).unwrap();
    let n = q.recv(&mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf[5..n]).into_owned();
    assert!(text.contains("numplayers\x001\0"), "{:?}", text);
    assert!(text.contains("player_\0\0steve\0"), "{:?}", text);
    // Sauvegarde lancée à distance : un dossier daté avec le monde
    s.write_all(&packet(4, 2, "backup")).unwrap();
    let (_, text) = read(&mut s);
    assert!(
        text.contains("Sauvegarde") || text.contains("Backup"),
        "{:?}",
        text
    );
    let mut saved = None;
    for _ in 0..100 {
        saved = std::fs::read_dir(dir.join("backups"))
            .ok()
            .and_then(|mut it| it.find_map(|e| e.ok()))
            .map(|e| e.path())
            .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.'));
        if saved.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let saved = saved.expect("pas de sauvegarde dans backups/");
    assert!(saved.join("world").is_dir(), "{:?}", saved);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

/// Les pistons demandent aux plugins avant de bouger : annulé, le piston ne pousse rien.
#[test]
fn a_plugin_can_stop_a_piston_before_it_moves() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-piston-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "garde",
        r#"
local permis = false
local G = {}
function G:onBlockPistonExtend(e)
  local noms = {}
  for _, b in ipairs(e:getBlocks()) do noms[#noms + 1] = b:getName() .. "@" .. b:getX() end
  local dx = e:getDirection()
  server.broadcast("piston " .. table.concat(noms, ",") .. " vers " .. dx .. " " .. e:getBlock():getWorldName())
  if not permis then e:cancel() end
end
server.registerEvents(G)
server.command("permettre", "", function() permis = true end)
server.command("poser", "", function(a) server.getWorld():setBlock(tonumber(a[1]), tonumber(a[2]), tonumber(a[3]), a[4]) end)
server.command("lire", "", function(a) server.broadcast("bloc " .. server.getWorld():getBlock(tonumber(a[1]), tonumber(a[2]), tonumber(a[3])):getName()) end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
        // (8 commandes au plus par 5 secondes et par joueur)
        std::thread::sleep(Duration::from_millis(650));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        for _ in 0..40 {
            if String::from_utf8_lossy(&c.wait_for(9)).contains(needle) {
                return;
            }
        }
        panic!("message « {} » jamais reçu", needle);
    };
    let mut steve = Client::join(addr, "Steve");
    // Piston dont la tête regarde l'est, une pierre devant lui
    command(
        &mut steve,
        "/poser 3 -60 0 minecraft:piston[facing_direction=4]",
    );
    command(&mut steve, "/poser 4 -60 0 minecraft:stone");
    command(&mut steve, "/poser 2 -60 0 minecraft:redstone_block");
    expect_text(&mut steve, "piston minecraft:stone@4 vers 1 world");
    command(&mut steve, "/lire 4 -60 0");
    expect_text(&mut steve, "bloc minecraft:stone");
    // Permis : au courant suivant, il pousse la pierre
    command(&mut steve, "/permettre");
    command(&mut steve, "/poser 2 -60 0 minecraft:air");
    command(&mut steve, "/poser 2 -60 0 minecraft:redstone_block");
    command(&mut steve, "/lire 4 -60 0");
    expect_text(&mut steve, "bloc minecraft:piston_arm_collision");
    command(&mut steve, "/lire 5 -60 0");
    expect_text(&mut steve, "bloc minecraft:stone");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le plugin d'exemple Area : zones sphère et cuboïde, flags d'interaction, d'entrée et de
/// pistons, sélection à la baguette.
#[test]
fn area_protects_zones_with_flags() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-area-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("plugins")
        .join("Area");
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                copy_tree(&path, &to.join(entry.file_name()));
            } else {
                std::fs::copy(&path, to.join(entry.file_name())).unwrap();
            }
        }
    }
    copy_tree(&source, &dir.join("Area"));
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    write_plugin(
        &dir,
        "aide",
        r#"
server.command("poser", "", function(a) server.getWorld():setBlock(tonumber(a[1]), tonumber(a[2]), tonumber(a[3]), a[4]) end)
server.command("lire", "", function(a) server.broadcast("bloc " .. server.getWorld():getBlock(tonumber(a[1]), tonumber(a[2]), tonumber(a[3])):getName()) end)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(1000));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
        // (8 commandes au plus par 5 secondes et par joueur)
        std::thread::sleep(Duration::from_millis(650));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..40 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };
    // Clic droit sur le bloc (1, -59, 1), relevé avec le vrai jeu (voir le test du coffre)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    // Une sphère autour du joueur ; l'opérateur coupe son passe-droit pour l'essayer
    command(&mut steve, "/area sphere spawn 6");
    expect_text(&mut steve, "Zone spawn cr");
    command(&mut steve, "/area contourner");
    expect_text(&mut steve, "Passe-droit coup");
    // Un levier dans la zone : l'interaction est refusée
    command(&mut steve, "/setblock 1 -59 1 lever");
    steve.wait_for(21);
    steve.game(30, &click, Some(0xff));
    expect_text(&mut steve, "spawn (interaction)");
    // Un cuboïde où l'on n'entre pas : le joueur est arrêté à sa bordure
    command(&mut steve, "/area cuboide mur 10 -64 -5 20 10 5");
    expect_text(&mut steve, "Zone mur cr");
    command(&mut steve, "/area flag mur entree off");
    expect_text(&mut steve, "entree");
    steve.walk_to(12.5, 0.5);
    expect_text(&mut steve, "mur (entree)");
    // Un piston du dehors ne pousse pas de bloc dans une zone ; permis, il pousse
    command(&mut steve, "/area cuboide boite 5 -60 0 6 -60 0");
    expect_text(&mut steve, "Zone boite cr");
    command(
        &mut steve,
        "/poser 3 -60 0 minecraft:piston[facing_direction=4]",
    );
    command(&mut steve, "/poser 4 -60 0 minecraft:stone");
    command(&mut steve, "/poser 2 -60 0 minecraft:redstone_block");
    std::thread::sleep(Duration::from_millis(500));
    command(&mut steve, "/lire 4 -60 0");
    expect_text(&mut steve, "bloc minecraft:stone");
    command(&mut steve, "/area flag boite pistons on");
    command(&mut steve, "/poser 2 -60 0 minecraft:air");
    command(&mut steve, "/poser 2 -60 0 minecraft:redstone_block");
    command(&mut steve, "/lire 4 -60 0");
    expect_text(&mut steve, "bloc minecraft:piston_arm_collision");
    // Les zones sont enregistrées
    command(&mut steve, "/area liste");
    expect_text(&mut steve, "Zones (3)");
    let saved = std::fs::read_to_string(dir.join("plugin_data/Area/zones.data")).unwrap();
    assert!(saved.contains("boite") && saved.contains("mur"));

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Modérateurs et blocs de commande : un groupe de permissions donne des commandes précises
/// à un joueur ordinaire ; un opérateur en créatif règle un bloc de commande, qui parle.
#[test]
fn moderators_and_command_blocks() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-cmdblock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    std::fs::write(
        dir.join("permissions.yml"),
        "groups:\n  modo:\n    permissions:\n      minecraft.command.time: true\n      minecraft.command.list: false\n    members: [Alex]\n",
    )
    .unwrap();
    // (une fonction lancée par un bloc garde les interdits du bloc : pas d'op ni d'arrêt)
    std::fs::create_dir_all(dir.join("functions")).unwrap();
    std::fs::write(
        dir.join("functions").join("escalade.mcfunction"),
        "op Alex\nstop\nsay fonction finie\n",
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..40 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };
    // CommandBlockUpdate pour un bloc
    let update = |c: &mut Client, pos: (i32, i32, i32), mode: u32, redstone: bool, cmd: &str| {
        let mut b = vec![1u8];
        write_varu32(&mut b, ((pos.0 << 1) ^ (pos.0 >> 31)) as u32);
        write_varu32(&mut b, pos.1 as u32);
        write_varu32(&mut b, ((pos.2 << 1) ^ (pos.2 >> 31)) as u32);
        write_varu32(&mut b, mode);
        b.push(redstone as u8);
        b.push(0);
        for s in [cmd, "", "", ""] {
            write_varu32(&mut b, s.len() as u32);
            b.extend_from_slice(s.as_bytes());
        }
        b.push(1);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.push(1);
        c.game(78, &b, Some(0xff));
    };

    // Alex est modérateur : /time oui, /list non (retirée), /gamemode non (opérateurs)
    let mut alex = Client::join(addr, "Alex");
    command(&mut alex, "/time set day");
    expect_text(&mut alex, "Heure définie");
    command(&mut alex, "/list");
    expect_text(&mut alex, "permission");
    command(&mut alex, "/gamemode creative");
    expect_text(&mut alex, "permission");

    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    command(&mut steve, "/gamemode creative");
    expect_text(&mut steve, "Créatif");
    command(&mut steve, "/perm user Alex info");
    expect_text(&mut steve, "groupes [modo]");
    command(&mut steve, "/perm group vip create");
    expect_text(&mut steve, "Groupe vip créé");
    let saved = std::fs::read_to_string(dir.join("permissions.yml")).unwrap();
    assert!(
        saved.contains("  vip:") && saved.contains("\"alex\""),
        "{}",
        saved
    );

    // Un bloc de commande « toujours actif » parle une fois, signé « ! »
    let pos = (2, -55, 2);
    command(&mut steve, "/setblock 2 -55 2 command_block");
    expect_text(&mut steve, "Bloc placé");
    // (un joueur ordinaire ne règle rien)
    update(&mut alex, pos, 0, false, "say pirate");
    update(&mut steve, pos, 0, false, "say bonjour du bloc");
    expect_text(&mut alex, "[!] bonjour du bloc");
    // Un bloc en chaîne, sous lui (le bloc posé regarde vers le bas), suit
    command(&mut steve, "/setblock 2 -56 2 chain_command_block");
    expect_text(&mut steve, "Bloc placé");
    update(&mut steve, (2, -56, 2), 2, false, "say et la chaine suit");
    update(&mut steve, pos, 0, true, "say encore");
    update(&mut steve, pos, 0, false, "say encore");
    expect_text(&mut alex, "[!] encore");
    expect_text(&mut alex, "[!] et la chaine suit");

    // /function dans un bloc : « op » et « stop » refusés, le reste passe
    command(&mut steve, "/setblock 4 -55 2 command_block");
    expect_text(&mut steve, "Bloc placé");
    update(&mut steve, (4, -55, 2), 0, false, "function escalade");
    expect_text(&mut alex, "[!] fonction finie");
    let ops = std::fs::read_to_string(dir.join("ops.txt")).unwrap_or_default();
    assert!(!ops.to_lowercase().contains("alex"), "{}", ops);
    command(&mut alex, "/gamemode creative");
    expect_text(&mut alex, "permission");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une table de butin inscrite au chargement du plugin (avant que le serveur connaisse les
/// objets du jeu) garde ses objets : elle attend qu'ils soient connus. Un objet vraiment
/// inconnu reste écarté.
#[test]
fn loot_tables_registered_while_loading_keep_their_items() {
    use basalt::world::structures::plugin_loot;
    let dir = std::env::temp_dir().join(format!("basalt-test-butin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "butin",
        r#"server.lootTables.register("e2echarge:tresor", { rolls = { 1, 2 }, entries = {
  { item = "minecraft:diamond", count = { 1, 3 }, weight = 2 },
  { item = "golden_apple" },
  { item = "minecraft:pas_un_objet" },
} })
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (_addr, stop, handle) = start(&dir);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut table = None;
    while std::time::Instant::now() < deadline && table.is_none() {
        std::thread::sleep(Duration::from_millis(100));
        table = plugin_loot::get("e2echarge:tresor");
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let table = table.expect("table inscrite");
    let items: Vec<&str> = table.entries.iter().map(|e| e.item.as_str()).collect();
    assert_eq!(items, vec!["minecraft:diamond", "minecraft:golden_apple"]);
    assert_eq!(table.rolls, (1, 2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Créature immobile et clic droit : `creature:setStatic(true)` la garde en l'air, sans
/// tomber ni reculer quand on la frappe ; son bouton d'interaction part au jeu, et un clic
/// droit déclenche `CreatureInteractEvent`, qui l'annule.
#[test]
fn static_creatures_answer_right_clicks() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-pnj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "pnj",
        r#"
server.entities.create("e2e:pnj", { looks = "minecraft:cow", name = "Marchand", health = 20 })
local L = {}
function L:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  local c = server.entities.spawn("e2e:pnj", x + 2, y + 3, z)
  c:setStatic(true)
  c:setInteractText("Parler")
end
function L:onCreatureDamage(event)
  event:setDamage(0)
end
function L:onCreatureInteract(event)
  local c, p = event:getEntity(), event:getPlayer()
  local x, y, z = c:getPosition()
  local px, py, pz = p:getPosition()
  p:sendMessage(string.format("PNJ %s dx=%d dy=%d static=%s texte=%s", c:getType(),
    math.floor(x - px + 0.5), math.floor(y - py + 0.5), tostring(c:isStatic()), c:getInteractText()))
  event:cancel()
end
server.registerEvents(L)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let (mut npc, mut button) = (0u32, false);
    for _ in 0..3000 {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        if id == 13 && has(b"Marchand") {
            let mut pos = 0;
            read_varu32(&body, &mut pos).unwrap();
            npc = read_varu32(&body, &mut pos).unwrap();
        }
        button |= (id == 13 || id == 39) && has(b"Parler");
        if npc != 0 && button {
            break;
        }
    }
    assert!(npc != 0, "le PNJ n'est jamais apparu");
    assert!(button, "le bouton d'interaction n'est pas parti au jeu");
    // Un coup, puis une seconde d'attente : ni recul, ni chute
    let mut attack = vec![0x00, 0x03, 0x00];
    write_varu32(&mut attack, npc);
    attack.push(0x01);
    attack.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    c.game(30, &attack, Some(0xff));
    std::thread::sleep(Duration::from_millis(1000));
    // Clic droit
    let mut interact = vec![0x00, 0x03, 0x00];
    write_varu32(&mut interact, npc);
    interact.push(0x00);
    interact.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
    c.game(30, &interact, Some(0xff));
    let mut answered = None;
    for _ in 0..3000 {
        let (id, body) = c.recv_game(true);
        if id == 9 {
            let text = String::from_utf8_lossy(&body).to_string();
            if let Some(at) = text.find("PNJ ") {
                answered = Some(text[at..].to_string());
                break;
            }
        }
    }
    let answered = answered.expect("CreatureInteractEvent n'a pas répondu");
    assert!(
        answered.starts_with("PNJ e2e:pnj dx=2 dy=3 static=true texte=Parler"),
        "{}",
        answered
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Orientation d'une créature immobile : `creature:setYaw(90)` la tourne, et le jeu reçoit
/// sa nouvelle orientation (dans AddActor, ou par MoveActorAbsolute : 90° = 64 sur 256).
#[test]
fn creatures_turn_with_set_yaw() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-yaw-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "yaw",
        r#"
server.entities.create("e2e:deco", { looks = "minecraft:cow", name = "Statue", health = 20 })
local L = {}
function L:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  local c = server.entities.spawn("e2e:deco", x + 2, y, z)
  c:setStatic(true)
  c:setYaw(90)
end
server.registerEvents(L)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut statue = 0u64;
    let mut turned = false;
    for _ in 0..4000 {
        let (id, body) = c.recv_game(true);
        let has = |needle: &[u8]| body.windows(needle.len()).any(|w| w == needle);
        if id == 13 && has(b"Statue") {
            let mut pos = 0;
            read_varu32(&body, &mut pos).unwrap();
            statue = read_varu32(&body, &mut pos).unwrap() as u64;
            // AddActor : type, position, mouvement, tangage, puis lacet (f32)
            let len = read_varu32(&body, &mut pos).unwrap() as usize;
            let at = pos + len + 6 * 4 + 4;
            let yaw = f32::from_le_bytes(body[at..at + 4].try_into().unwrap());
            if (yaw - 90.0).abs() < 0.5 {
                turned = true;
                break;
            }
        }
        if id == 18 && statue != 0 {
            let mut pos = 0;
            let who = read_varu32(&body, &mut pos).unwrap() as u64;
            // drapeaux, x y z, puis tangage, lacet, tête
            if who == statue && body.len() >= pos + 1 + 12 + 3 && body[pos + 1 + 12 + 1] == 64 {
                turned = true;
                break;
            }
        }
    }
    assert!(statue != 0, "la créature n'est jamais apparue");
    assert!(turned, "l'orientation n'est pas partie au jeu");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Barrières et murets posés par /fill, /setblock et par un plugin se relient à leurs voisins, comme
/// dans le jeu (avant, ils restaient dans leur état par défaut : poteaux isolés).
#[test]
fn filled_fences_and_walls_join_their_neighbours() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-liens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "liens",
        r#"
local function est(x, y, z, spec)
  return server.getWorld():getBlock(x, y, z):getState() == server.blockState(spec)
end
server.command("poser", "barrières par plugin", function(args, joueur)
  local w = server.getWorld()
  w:setBlock(1, -50, 5, server.blockState("oak_fence"))
  w:setBlock(2, -50, 5, server.blockState("oak_fence"))
end)
server.command("lien", "état des barrières", function(args, joueur)
  joueur:sendMessage("milieu " .. tostring(est(2, -50, 1, "oak_fence[minecraft:connection_east=1,minecraft:connection_north=0,minecraft:connection_south=0,minecraft:connection_west=1]")))
  joueur:sendMessage("bout " .. tostring(est(1, -50, 1, "oak_fence[minecraft:connection_east=1,minecraft:connection_north=0,minecraft:connection_south=0,minecraft:connection_west=0]")))
  joueur:sendMessage("plugin " .. tostring(est(1, -50, 5, "oak_fence[minecraft:connection_east=1,minecraft:connection_north=0,minecraft:connection_south=0,minecraft:connection_west=0]")))
  joueur:sendMessage("muret " .. tostring(est(1, -50, 8, "cobblestone_wall[wall_connection_type_east=short,wall_connection_type_north=none,wall_connection_type_south=none,wall_connection_type_west=none,wall_post_bit=1]")))
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..30 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/fill 1 -50 1 3 -50 1 oak_fence");
    expect_text(&mut steve, "3 blocs remplis");
    // Un muret posé seul, puis un bloc plein à côté : le muret s'y appuie
    command(&mut steve, "/setblock 1 -50 8 cobblestone_wall");
    expect_text(&mut steve, "Bloc placé");
    command(&mut steve, "/setblock 2 -50 8 stone");
    expect_text(&mut steve, "Bloc placé");
    command(&mut steve, "/poser");
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/lien");
    expect_text(&mut steve, "milieu true");
    expect_text(&mut steve, "bout true");
    expect_text(&mut steve, "plugin true");
    expect_text(&mut steve, "muret true");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `joueur:setNameTag` : le texte au-dessus de la tête (sur deux lignes) est montré aux autres
/// à l'apparition du joueur, puis changé chez eux sans le faire réapparaître.
#[test]
fn a_plugin_changes_the_name_tag_seen_by_others() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-nametag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Etiquette = {}
function Etiquette:onPlayerJoin(event)
  local joueur = event:getPlayer()
  joueur:setNameTag("§6Chef\n§f" .. joueur:getName())
end
function Etiquette:onPlayerChat(event)
  event:getPlayer():setNameTag("§aNouveau " .. event:getPlayer():getName())
end
server.registerEvents(Etiquette)
"#;
    write_plugin(&dir, "etiquette", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(300));
    let mut alex = Client::join(addr, "Alex");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    // (donnée 4, texte : le nom affiché)
    let shown = |body: &[u8], text: &str| {
        let mut want = vec![4u8, 4, 4, text.len() as u8];
        want.extend_from_slice(text.as_bytes());
        has(body, &want)
    };
    let mut first = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !first {
        let (id, body) = steve.recv_game(true);
        first |= id == 39 && shown(&body, "§6Chef\n§fAlex");
        alex.recv_game(true);
    }
    assert!(
        first,
        "Steve ne voit pas l'étiquette d'Alex à son apparition"
    );
    let text = "salut";
    let mut body = vec![0u8, 1, 1, 4];
    body.extend_from_slice(b"Alex");
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    alex.game(9, &body, Some(0xff));
    let mut changed = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !changed {
        let (id, body) = steve.recv_game(true);
        changed |= id == 39 && shown(&body, "§aNouveau Alex");
        alex.recv_game(true);
    }
    assert!(changed, "le changement d'étiquette n'arrive pas chez Steve");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `server.playerProperties` : la propriété est annoncée au jeu pour minecraft:player
/// (dans StartGame), sa valeur part avec l'apparition du joueur chez les autres (AddPlayer),
/// puis à chaque changement, chez lui comme chez eux (SetActorData).
#[test]
fn a_plugin_sets_a_player_property_seen_by_resource_packs() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-propriete-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
server.playerProperties.define("test:armure", 0, 3)
local Armure = {}
function Armure:onPlayerJoin(event)
  event:getPlayer():setProperty("test:armure", 2)
end
function Armure:onPlayerChat(event)
  event:getPlayer():setProperty("test:armure", 9) -- ramenée à 3
end
server.registerEvents(Armure)
"#;
    write_plugin(&dir, "armure", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    // (arrivée de Steve pas à pas, pour voir passer l'annonce des propriétés)
    let mut steve = Client::new(addr);
    steve.handshake();
    steve.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(steve.recv_game(false).0, 0x8f);
    steve.login(2225, "Steve", false);
    steve.wait_for(6);
    steve.game(8, &[3, 0, 0], Some(0xff));
    steve.wait_for(7);
    steve.game(8, &[4, 0, 0], Some(0xff));
    let mut announced = false;
    loop {
        let (id, body) = steve.recv_game(true);
        // (dans StartGame : le jeu ignore un SyncActorProperty pour minecraft:player)
        announced |= id == 11 && has(&body, b"minecraft:player") && has(&body, b"test:armure");
        if id == 11 {
            steve.game(69, &[8, 16], Some(0xff));
        }
        if id == 2 && body == [0, 0, 0, 3] {
            break;
        }
    }
    steve.game(113, &[2], Some(0xff));
    std::thread::sleep(Duration::from_millis(300));
    let mut alex = Client::join(addr, "Alex");
    let mut spawned = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !spawned {
        let (id, body) = steve.recv_game(true);
        // (après la donnée 81 : une propriété entière, n° 0, valeur 2 en zigzag, aucune décimale)
        // (avec son apparition si la valeur est déjà posée, sinon juste après)
        spawned |= id == 12 && has(&body, &[81, 0, 0, 1, 1, 0, 4, 0])
            || id == 39 && body.len() == 7 && body.ends_with(&[1, 0, 4, 0, 0]);
        alex.recv_game(true);
    }
    assert!(announced, "la propriété n'est pas annoncée au jeu");
    assert!(spawned, "Alex n'apparaît pas chez Steve avec sa propriété");
    let text = "salut";
    let mut body = vec![0u8, 1, 1, 4];
    body.extend_from_slice(b"Alex");
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    alex.game(9, &body, Some(0xff));
    let (mut others, mut own) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(others && own) {
        let (id, body) = steve.recv_game(true);
        // (changée chez Steve, ou Alex apparu chez lui avec la nouvelle valeur)
        others |= id == 39 && body.len() == 7 && body.ends_with(&[1, 0, 6, 0, 0])
            || id == 12 && has(&body, &[81, 0, 0, 1, 1, 0, 6, 0]);
        let (id, body) = alex.recv_game(true);
        own |= id == 39 && body.len() == 7 && body.ends_with(&[1, 0, 6, 0, 0]);
    }
    assert!(others, "le changement n'arrive pas chez Steve");
    assert!(own, "le changement n'arrive pas chez Alex lui-même");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `joueur:setScoreTag` : la ligne sous le pseudo (donnée 84) est montrée aux autres à
/// l'apparition du joueur, puis changée chez eux ; `getScoreTag` la relit dans le même appel.
#[test]
fn a_plugin_changes_the_score_tag_seen_by_others() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-scoretag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Score = {}
function Score:onPlayerJoin(event)
  event:getPlayer():setScoreTag("§c20 ♥")
end
function Score:onPlayerChat(event)
  local joueur = event:getPlayer()
  joueur:setScoreTag("§e3 kills")
  joueur:sendMessage("score=" .. joueur:getScoreTag())
end
server.registerEvents(Score)
"#;
    write_plugin(&dir, "score", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(300));
    let mut alex = Client::join(addr, "Alex");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    // (donnée 84, texte : la ligne sous le pseudo)
    let shown = |body: &[u8], text: &str| {
        let mut want = vec![84u8, 4, 4, text.len() as u8];
        want.extend_from_slice(text.as_bytes());
        has(body, &want)
    };
    let mut first = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !first {
        let (id, body) = steve.recv_game(true);
        first |= id == 39 && shown(&body, "§c20 ♥");
        alex.recv_game(true);
    }
    assert!(first, "Steve ne voit pas la ligne sous le pseudo d'Alex");
    let text = "salut";
    let mut body = vec![0u8, 1, 1, 4];
    body.extend_from_slice(b"Alex");
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    alex.game(9, &body, Some(0xff));
    let (mut changed, mut read) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(changed && read) {
        let (id, body) = steve.recv_game(true);
        changed |= id == 39 && shown(&body, "§e3 kills");
        let (id, body) = alex.recv_game(true);
        read |= id == 9 && has(&body, "score=§e3 kills".as_bytes());
    }
    assert!(changed, "le changement de ligne n'arrive pas chez Steve");
    assert!(read, "joueur:getScoreTag ne relit pas la nouvelle ligne");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une cinématique : le plugin bloque le regard et le saut d'un joueur, puis rend le regard. Le
/// paquet porte à chaque fois toutes les commandes encore bloquées.
#[test]
fn a_plugin_locks_and_restores_player_inputs() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-entrees-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r##"
local Scene = {}
function Scene:onPlayerJoin(event)
  local joueur = event:getPlayer()
  joueur:setInputPermission("camera", false)
  joueur:setInputPermission("jump", false)
end
server.registerEvents(Scene)
server.command("libre", "Libère", function(args, joueur)
  local inconnue = pcall(joueur.setInputPermission, joueur, "voler", false)
  joueur:sendMessage(table.concat({
    "camera=" .. tostring(joueur:hasInputPermission("camera")),
    "jump=" .. tostring(joueur:hasInputPermission("jump")),
    "sneak=" .. tostring(joueur:hasInputPermission("sneak")),
    "inconnue=" .. tostring(inconnue),
  }, " "))
  joueur:setInputPermission("camera", true)
end)
"##;
    write_plugin(&dir, "scene", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let (mut camera, mut both) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !both {
        let (id, body) = c.recv_game(true);
        camera |= id == 196 && body[..] == [0x02];
        both |= id == 196 && body[..] == [0x42];
    }
    assert!(camera, "le regard n'est pas bloqué");
    assert!(both, "le saut ne s'ajoute pas au regard");
    let text = "/libre";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    let (mut said, mut freed) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(said && freed) {
        let (id, body) = c.recv_game(true);
        said |= id == 9 && has(&body, b"camera=false jump=false sneak=true inconnue=false");
        freed |= id == 196 && body[..] == [0x40];
    }
    assert!(said, "hasInputPermission ne voit pas les blocages");
    assert!(freed, "le regard n'est pas rendu seul");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un lobby : le plugin coupe la musique d'un joueur (un son nommé, puis tout) et le fige sur
/// place sans effet, puis le libère.
#[test]
fn a_plugin_stops_sounds_and_freezes_a_player() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-immobile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r##"
local Lobby = {}
function Lobby:onPlayerJoin(event)
  local joueur = event:getPlayer()
  joueur:stopSound("music.lobby")
  joueur:stopSound()
  joueur:setImmobile(true)
end
server.registerEvents(Lobby)
server.command("libre", "Libère", function(args, joueur)
  local avant = joueur:isImmobile()
  joueur:setImmobile(false)
  joueur:sendMessage("avant=" .. tostring(avant))
end)
"##;
    write_plugin(&dir, "lobby", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    // Indicateurs (donnée 0, entier 64 bits) d'un SetActorData
    let flags = |body: &[u8]| -> Option<i64> {
        let mut i = 0;
        let varint = |i: &mut usize| -> u64 {
            let (mut v, mut shift) = (0u64, 0);
            while *i < body.len() {
                let b = body[*i];
                *i += 1;
                v |= ((b & 0x7f) as u64) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    break;
                }
            }
            v
        };
        varint(&mut i); // entité
        varint(&mut i); // nombre de données
        let (key, kind) = (varint(&mut i), varint(&mut i));
        // (puis l'octet du type d'entier, avant la valeur)
        if key != 0 || kind != 7 || varint(&mut i) != 7 {
            return None;
        }
        let z = varint(&mut i);
        Some(((z >> 1) as i64) ^ -((z & 1) as i64))
    };
    let (mut named, mut all, mut frozen) = (false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(named && all && frozen) {
        let (id, body) = c.recv_game(true);
        named |= id == 0x57 && body[..] == *b"\x0bmusic.lobby\x00\x00";
        all |= id == 0x57 && body[..] == [0, 1, 1];
        frozen |= id == 39 && flags(&body).is_some_and(|f| f & (1 << 16) != 0);
    }
    assert!(named, "le son nommé n'est pas coupé");
    assert!(all, "les sons ne sont pas tous coupés");
    assert!(frozen, "le joueur n'est pas immobilisé");
    let text = "/libre";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    let (mut said, mut freed) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(said && freed) {
        let (id, body) = c.recv_game(true);
        said |= id == 9 && has(&body, b"avant=true");
        freed |= id == 39 && flags(&body).is_some_and(|f| f & (1 << 16) == 0);
    }
    assert!(said, "isImmobile ne voit pas l'immobilisation");
    assert!(freed, "le joueur n'est pas libéré");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `joueur:getPing()` : le serveur envoie au jeu une sonde NetworkStackLatency (115) qui
/// demande une réponse ; le jeu la renvoie, et le plugin lit le temps d'aller-retour. Sans
/// réponse, `getPing` reste `nil`.
#[test]
fn a_plugin_reads_the_ping_measured_by_the_server() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-ping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
server.command("monping", "Montre le ping", function(args, joueur)
  joueur:sendMessage("ping=" .. tostring(joueur:getPing()))
end)
"#;
    write_plugin(&dir, "ping", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let ask = |c: &mut Client| {
        let text = "/monping";
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Avant toute réponse : pas de mesure (demandé une fois le joueur arrivé)
    let (mut probe, mut none) = (None, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(none && probe.is_some()) {
        let (id, body) = c.recv_game(true);
        if id == 9 && has(&body, b"a rejoint") {
            ask(&mut c);
        }
        none |= id == 9 && has(&body, b"ping=nil");
        if id == 115 && probe.is_none() {
            assert_eq!(body.len(), 9, "sonde mal formée");
            assert_eq!(body[8], 1, "la sonde doit demander une réponse");
            probe = Some(body);
        }
    }
    assert!(none, "getPing doit valoir nil avant la première réponse");
    let mut answer = probe.expect("aucune sonde de ping envoyée");
    // Le jeu répond 150 ms plus tard, avec le même horodatage
    std::thread::sleep(Duration::from_millis(150));
    answer[8] = 0;
    c.game(115, &answer, Some(0xff));
    std::thread::sleep(Duration::from_millis(200));
    ask(&mut c);
    let mut ms = None;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && ms.is_none() {
        let (id, body) = c.recv_game(true);
        if id == 9 {
            if let Some(i) = body.windows(5).position(|w| w == b"ping=") {
                let digits: String = body[i + 5..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .map(|b| *b as char)
                    .collect();
                ms = digits.parse::<u32>().ok();
            }
        }
    }
    let ms = ms.expect("getPing ne donne pas de mesure après la réponse");
    assert!(
        (150..1500).contains(&ms),
        "ping mesuré improbable : {} ms",
        ms
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Tomber dans l'eau (ou des plantes aquatiques, une colonne de bulles) ne fait pas mal, même
/// de haut ; la même chute sur la pierre, si.
#[test]
fn falling_into_water_does_not_hurt() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-plouf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "plouf",
        r#"
local Plouf = {}
function Plouf:onEntityDamage(event)
  server.broadcast("degat " .. event:getCause())
  event:cancel()
end
server.registerEvents(Plouf)
local ox, oy, oz
server.command("saut", "prépare une chute", function(args, joueur)
  joueur:setGamemode(0)
  local w = server.getWorld()
  if not ox then
    local x, y, z = joueur:getPosition()
    ox, oy, oz = math.floor(x), math.floor(y + 0.01), math.floor(z)
  end
  local fill = "minecraft:" .. args[1]
  for x = ox - 1, ox + 1 do
    for z = oz - 1, oz + 1 do
      for y = oy - 3, oy - 1 do w:setBlock(x, y, z, fill) end
    end
  end
  joueur:teleport(ox + 0.5, oy + 20, oz + 0.5)
  joueur:sendMessage("pret " .. args[1] .. " " .. ox .. " " .. oy .. " " .. oz)
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let listen = |c: &mut Client, wait: Duration| -> String {
        let until = std::time::Instant::now() + wait;
        let mut seen = String::new();
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 9 {
                    seen.push_str(&String::from_utf8_lossy(&body));
                    seen.push('\n');
                }
            }
        }
        seen
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    // L'eau, les laminaires et herbes marines (dans l'eau), une colonne de bulles : rien ;
    // la pierre : des dégâts
    for (fill, hurts) in [
        ("water", false),
        ("kelp", false),
        ("seagrass", false),
        ("bubble_column", false),
        ("stone", true),
    ] {
        command(&mut steve, &format!("/saut {}", fill));
        let seen = listen(&mut steve, Duration::from_millis(1500));
        let line = seen
            .lines()
            .find_map(|l| l.find("pret ").map(|i| l[i..].to_string()))
            .unwrap_or_else(|| panic!("{}", seen));
        let n: Vec<f32> = line
            .split_whitespace()
            .skip(2)
            .map(|v| {
                v.trim_matches(|c: char| !c.is_ascii_digit() && c != '-')
                    .parse()
                    .unwrap()
            })
            .collect();
        let (x, top, z) = (n[0] + 0.5, n[1], n[2] + 0.5);
        // Chute libre comme dans le jeu (pieds), freinée dans l'eau, jusqu'au fond ou au sol
        let floor = if hurts { top } else { top - 3.0 };
        let (mut feet, mut v) = (top + 20.0, 0.0f32);
        while feet > floor {
            v = if feet < top {
                v * 0.8 - 0.02
            } else {
                (v - 0.08) * 0.98
            };
            feet = (feet + v).max(floor);
            steve.move_to(x, feet + 1.62, z);
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = listen(&mut steve, Duration::from_millis(1000));
        assert_eq!(
            seen.contains("degat FALL"),
            hurts,
            "chute dans {} : {}",
            fill,
            seen
        );
    }
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un plugin remplace l'écran d'un coffre par son propre menu : le vrai coffre s'ouvre quand
/// même chez tous ceux qui le voient (BlockEvent), et se referme avec l'écran. Un menu peut
/// aussi désigner lui-même le coffre à animer.
#[test]
fn a_plugin_menu_opened_from_a_chest_animates_its_lid() {
    let dir =
        std::env::temp_dir().join(format!("basalt-e2e-menu-couvercle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "kits",
        r#"
local menu = server.inventory("Kits", 27)
menu:setItem(1, "minecraft:diamond", 1)
local Kits = {}
function Kits:onInventoryOpen(event)
  event:cancel()
  menu:open(event:getPlayer())
end
server.registerEvents(Kits)
server.command("kit", "ouvre", function(args, joueur)
  menu:open(joueur, { 3, -59, 1 })
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit sur le coffre en 1 -59 1 (relevé avec le vrai jeu, voir plus haut)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    command(&mut steve, "/setblock 1 -59 1 chest");
    steve.wait_for(21);
    command(&mut steve, "/setblock 3 -59 1 trapped_chest");
    steve.wait_for(21);

    // Steve clique le coffre : le menu du plugin s'ouvre, et Alex voit le couvercle s'ouvrir
    steve.game(30, &click, Some(0xff));
    assert_eq!(&steve.wait_for(46)[..2], &[2, 0], "le menu s'ouvre");
    assert_eq!(
        alex.wait_for(26),
        vec![2, 0x75, 2, 2, 2],
        "couvercle ouvert"
    );
    // Il ferme l'écran : le couvercle se referme
    steve.game(47, &[2, 0, 0], Some(0xff));
    assert_eq!(
        alex.wait_for(26),
        vec![2, 0x75, 2, 2, 0],
        "couvercle refermé"
    );

    // Menu ouvert par une commande, sur le coffre piégé désigné par le plugin
    command(&mut steve, "/kit");
    assert_eq!(&steve.wait_for(46)[..2], &[2, 0]);
    assert_eq!(
        alex.wait_for(26),
        vec![6, 0x75, 2, 2, 2],
        "coffre désigné ouvert"
    );
    steve.game(47, &[2, 0, 0], Some(0xff));
    assert_eq!(alex.wait_for(26), vec![6, 0x75, 2, 2, 0]);

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Le jeu n'annonce être prêt (SetLocalPlayerInitialized) qu'après son écran de chargement,
/// parfois plusieurs secondes après le signal « apparu » : les PNJ et les créatures autour de
/// lui partent dès ce signal, sans attendre cette annonce.
#[test]
fn npcs_and_creatures_show_before_the_game_says_it_is_ready() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-avant-pret-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "decor",
        r#"
server.entities.create("e2e:statue", { looks = "minecraft:cow", name = "Statue", health = 20 })
server.getScheduler():scheduleDelayedTask(function()
  local w = server.getWorld(server.worlds.default())
  local x, y, z = w:getSpawn()
  local c = server.entities.spawn("e2e:statue", x + 4, y + 1, z + 4)
  c:setStatic(true)
  w:spawnNpc("Guide", x - 4, y + 1, z - 4)
end, 5)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(800));
    // Connexion jusqu'au signal « apparu », sans jamais dire « prêt » (paquet 113)
    let mut c = Client::new(addr);
    c.handshake();
    c.game(0xc1, &2225i32.to_be_bytes(), None);
    assert_eq!(c.recv_game(false).0, 0x8f);
    c.login(2225, "Lent", false);
    c.wait_for(6);
    c.game(8, &[3, 0, 0], Some(0xff));
    c.wait_for(7);
    c.game(8, &[4, 0, 0], Some(0xff));
    c.wait_for(11);
    c.game(69, &[8, 16], Some(0xff));
    loop {
        if c.wait_for(2) == [0, 0, 0, 3] {
            break;
        }
    }
    let (mut creature, mut npc) = (false, false);
    let started = std::time::Instant::now();
    while !(creature && npc) && started.elapsed() < Duration::from_secs(5) {
        if let Some((id, body)) = c.poll_game(Duration::from_millis(100)) {
            let t = String::from_utf8_lossy(&body);
            creature |= id == 13 && t.contains("Statue");
            npc |= id == 12 && t.contains("Guide");
        }
    }
    assert!(
        creature,
        "la créature doit apparaître avant que le jeu se dise prêt"
    );
    assert!(npc, "le PNJ doit apparaître avant que le jeu se dise prêt");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `server.blockState` : les propriétés oui/non s'écrivent `true`/`false` ou `1`/`0`.
#[test]
fn block_state_accepts_true_and_false() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-etats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // creative = false : les objets des plugins sont communs à tous les tests du programme, et
    // ce bloc ne doit pas grossir le menu créatif que vérifie plugin_items_are_declared_to_the_game
    write_plugin(
        &dir,
        "etats",
        r#"
server.blocks.create("e2e:four", { name = "Four", texture = "stone", rotation = "facing", creative = false })
local L = {}
function L:onPlayerJoin(event)
  local a = server.blockState("minecraft:lantern[hanging=true]")
  local b = server.blockState("minecraft:lantern[hanging=1]")
  local c = server.blockState("minecraft:lantern[hanging=false]")
  local d = server.blockState("minecraft:lantern")
  local e = server.blockState("e2e:four[basalt:facing=2]")
  local f = server.blockState("e2e:four")
  event:getPlayer():sendMessage(string.format("ETATS %s %s %s", tostring(a ~= nil and a == b), tostring(c ~= nil and c == d and a ~= d),
    tostring(e ~= nil and f ~= nil and e ~= f)))
end
server.registerEvents(L)
"#,
    )
    .unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut seen = None;
    for _ in 0..3000 {
        let (id, body) = c.recv_game(true);
        if id == 9 {
            let t = String::from_utf8_lossy(&body).to_string();
            if let Some(i) = t.find("ETATS ") {
                seen = Some(t[i..].trim_end_matches('\0').to_string());
                break;
            }
        }
    }
    let seen = seen.expect("réponse du plugin");
    assert!(seen.starts_with("ETATS true true true"), "{}", seen);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un siège : créature immobile et invisible, joueur mis en selle. Le jeu du joueur a beau
/// la déplacer, elle reste en place ; et `joueur:teleport(x, y, z, lacet, tangage)` tourne
/// aussi son regard.
#[test]
fn a_static_invisible_creature_is_a_seat_and_teleport_turns_the_player() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-siege-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Siege = {}
local attendue = false
function Siege:onPlayerChat(event)
  local j = event:getPlayer()
  local x, y, z = j:getPosition()
  local m = event:getMessage()
  if m == "assis" then
    attendue = true
    server.entities.spawn("minecraft:pig", x + 1, y, z)
  elseif m == "ou" then
    for _, c in ipairs(server.getWorld():getEntities("minecraft:pig")) do
      local cx, cy, cz = c:getPosition()
      server.broadcast(string.format("cochon %.2f", cx))
    end
  elseif m == "tourne" then
    j:teleport(x, y, z, 180, 10)
  end
end
function Siege:onCreatureSpawn(event)
  local c = event:getEntity()
  if attendue and c:getType() == "minecraft:pig" then
    attendue = false
    c:setStatic(true)
    c:setInvisible(true)
    local x, y, z = c:getPosition()
    c:teleport(x, y, z, 90)
    c:setRider("Steve")
    server.broadcast(string.format("siege %d %.2f", c:getId(), x))
  end
end
server.registerEvents(Siege)
"#;
    write_plugin(&dir, "siege", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let find = |body: &[u8], text: &[u8]| {
        body.windows(text.len())
            .position(|w| w == text)
            .map(|i| String::from_utf8_lossy(&body[i..]).to_string())
    };
    say(&mut c, "assis");
    let mut seat: Option<(u64, f32)> = None;
    // Assis sur une créature immobile : corps verrouillé dans son sens (un quart de tour de
    // chaque côté, sans décalage), et la créature tournée vers l'ouest par teleport
    let lock: &[u8] = &[
        57, 0, 0, 1, 58, 3, 3, 0, 0, 0xb4, 0x42, 59, 0, 0, 1, 60, 3, 3, 0, 0, 0, 0,
    ];
    let (mut locked, mut turned) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(seat.is_some() && locked && turned) {
        let (id, body) = c.recv_game(true);
        if id == 39 && body.windows(lock.len()).any(|w| w == lock) {
            locked = true;
        }
        // (vu tourné dès son apparition, ou par un mouvement : 90° = 64 sur 256)
        let west = 90f32.to_le_bytes();
        if (id == 13 && body.windows(8).any(|w| w[..4] == west && w[4..] == west))
            || (id == 18 && body.len() >= 3 && body[body.len() - 2..] == [64, 64])
        {
            turned = true;
        }
        if id == 9 {
            if let Some(t) = find(&body, b"siege ") {
                let mut it = t[6..].split_whitespace();
                let rid: u64 = it.next().unwrap().parse().unwrap();
                let x: f32 = it
                    .next()
                    .unwrap()
                    .trim_end_matches(|ch: char| !ch.is_ascii_digit())
                    .parse()
                    .unwrap();
                seat = Some((rid, x));
            }
        }
    }
    let (rid, x0) = seat.expect("le siège n'est pas posé");
    assert!(locked, "le corps du joueur assis n'est pas verrouillé");
    assert!(turned, "teleport n'a pas tourné le siège");
    std::thread::sleep(Duration::from_millis(500));
    // Le jeu du cavalier essaie de déplacer sa monture de 3 blocs
    for _ in 0..5 {
        let mut body = Vec::new();
        let mut v = rid;
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                body.push(b);
                break;
            }
            body.push(b | 0x80);
        }
        body.push(1);
        for f in [x0 + 3.0, 70.0f32, 0.5] {
            body.extend_from_slice(&f.to_le_bytes());
        }
        body.extend_from_slice(&[0, 0, 0]);
        c.game(18, &body, Some(0xff));
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(600));
    std::thread::sleep(Duration::from_millis(5200));
    say(&mut c, "ou");
    let mut seen = None;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && seen.is_none() {
        let (id, body) = c.recv_game(true);
        if id == 9 {
            seen = find(&body, b"cochon ");
        }
    }
    let seen = seen.expect("le plugin ne voit plus le siège");
    let mut it = seen[7..].split_whitespace();
    let x: f32 = it
        .next()
        .unwrap()
        .trim_end_matches(|ch: char| !ch.is_ascii_digit())
        .parse()
        .unwrap();
    assert!(
        (x - x0).abs() < 0.1,
        "le cavalier a déplacé le siège : {x0} -> {x}"
    );
    say(&mut c, "tourne");
    let mut yaw = None;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && yaw.is_none() {
        let (id, body) = c.recv_game(true);
        if id == 19 {
            let mut p = 0;
            while body[p] & 0x80 != 0 {
                p += 1;
            }
            p += 1 + 12;
            let f = |at: usize| {
                f32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
            };
            yaw = Some((f(p), f(p + 4)));
        }
    }
    let (pitch, yaw) = yaw.expect("pas de MovePlayer après teleport");
    assert!(
        (yaw - 180.0).abs() < 0.5 && (pitch - 10.0).abs() < 0.5,
        "regard {yaw} {pitch}"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Règles du jeu : toutes celles de Bedrock dans `/gamerule` (nombres compris), envoyées au jeu
/// à chaque changement (GameRulesChanged), et leur effet : réponses des commandes,
/// `/function` et sa limite, réapparition immédiate.
#[test]
fn game_rules_are_sent_to_the_game_and_take_effect() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-gamerules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("functions")).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    std::fs::write(
        dir.join("functions").join("essai.mcfunction"),
        "# une fonction d'essai\ntime set 1000\n\nfunction suite\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("functions").join("suite.mcfunction"),
        "time set 2000\n",
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Les messages reçus jusqu'à celui qui contient `needle` (compris)
    let texts_until = |c: &mut Client, needle: &str| -> Vec<String> {
        let mut seen = Vec::new();
        for _ in 0..20 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            seen.push(text.clone());
            if text.contains(needle) {
                return seen;
            }
        }
        panic!("message « {} » jamais reçu ; reçus : {:?}", needle, seen);
    };
    // Une règle telle que GameRulesChanged la porte : nom, non modifiable, sorte, valeur
    let rule = |name: &str, kind: u8, value: &[u8]| {
        let mut b = vec![1, name.len() as u8];
        b.extend_from_slice(name.as_bytes());
        b.extend_from_slice(&[0, kind]);
        b.extend_from_slice(value);
        b
    };

    let mut steve = Client::join(addr, "Steve");
    // Une règle vrai/faux, puis une règle à nombre (sur 4 octets hors de StartGame)
    command(&mut steve, "/gamerule showCoordinates true");
    assert_eq!(steve.wait_for(72), rule("showcoordinates", 1, &[1]));
    texts_until(&mut steve, "showCoordinates mise à jour : true");
    command(&mut steve, "/gamerule randomtickspeed 3");
    assert_eq!(
        steve.wait_for(72),
        rule("randomtickspeed", 2, &3u32.to_le_bytes())
    );
    command(&mut steve, "/gamerule randomTickSpeed vite");
    texts_until(&mut steve, "nombre entier");
    command(&mut steve, "/gamerule spawnRadius");
    texts_until(&mut steve, "spawnRadius = 0");
    // sendCommandFeedback coupée : plus de réponse, sauf les erreurs
    command(&mut steve, "/gamerule sendCommandFeedback false");
    steve.wait_for(72);
    command(&mut steve, "/time set day");
    command(&mut steve, "/setblock ~ ~ ~ pas_un_bloc");
    let seen = texts_until(&mut steve, "pas_un_bloc");
    assert!(
        !seen.iter().any(|t| t.contains("Heure définie")),
        "réponse envoyée malgré sendCommandFeedback : {:?}",
        seen
    );
    // (au plus 8 commandes en 5 secondes par joueur)
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/gamerule sendCommandFeedback true");
    steve.wait_for(72);
    // /function : trois commandes en tout (dont une fonction imbriquée), deux pour la première
    command(&mut steve, "/function essai");
    texts_until(&mut steve, "2 commande(s) de la fonction essai");
    command(&mut steve, "/gamerule functionCommandLimit 1");
    steve.wait_for(72);
    command(&mut steve, "/function essai");
    texts_until(&mut steve, "1 commande(s) de la fonction essai");
    command(&mut steve, "/function ../ops");
    texts_until(&mut steve, "invalide");
    // Interrupteur des paramètres du monde : SettingsCommand (140), réponse tue
    let mut body = Vec::new();
    let line = "/gamerule naturalregeneration false";
    body.push(line.len() as u8);
    body.extend_from_slice(line.as_bytes());
    body.push(1);
    steve.game(140, &body, Some(0xff));
    assert_eq!(steve.wait_for(72), rule("naturalregeneration", 1, &[0]));
    command(&mut steve, "/gamerule naturalRegeneration");
    let seen = texts_until(&mut steve, "naturalRegeneration = false");
    assert!(
        !seen.iter().any(|t| t.contains("mise à jour")),
        "réponse envoyée malgré suppressOutput : {:?}",
        seen
    );
    std::thread::sleep(Duration::from_millis(5200));
    // doImmediateRespawn : de retour sans passer par l'écran de mort (aucune réponse du jeu)
    command(&mut steve, "/gamerule doImmediateRespawn true");
    steve.wait_for(72);
    command(&mut steve, "/gamemode survival");
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/kill");
    assert_eq!(steve.wait_for(45)[12], 0, "écran de mort annoncé");
    assert_eq!(steve.wait_for(45)[12], 1, "réapparu sans le demander");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// creature:playAnimation : ceux qui voient la créature reçoivent AnimateEntity (158) avec le
/// nom de l'animation, l'état suivant et le numéro de la créature.
#[test]
fn a_plugin_plays_an_animation_on_a_creature() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-anim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "anim",
        r#"
server.entities.create("essai:colosse", { looks = "minecraft:iron_golem", ownModel = true, width = 2, height = 3 })
local colosse
server.command("poser", "", function(args, joueur)
  local x, y, z = joueur:getPosition()
  colosse = server.entities.spawn("essai:colosse", x + 3, y, z)
  colosse:setStatic(true)
end)
server.command("frapper", "", function(args, joueur)
  colosse:playAnimation("animation.essai.colosse.frappe", { nextState = "repos", blendOut = 0.2 })
  local ok = pcall(colosse.playAnimation, colosse, "")
  joueur:sendMessage("vide refusé " .. tostring(not ok))
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    command(&mut steve, "/poser");
    // la créature arrive (AddActor, 13)
    let mut id = None;
    let started = std::time::Instant::now();
    while id.is_none() && started.elapsed() < Duration::from_secs(8) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            if body.windows(13).any(|w| w == b"essai:colosse") {
                let mut pos = 0;
                read_varu32(&body, &mut pos).unwrap();
                id = read_varu32(&body, &mut pos);
            }
        }
    }
    let id = id.expect("le colosse n'est jamais apparu");
    command(&mut steve, "/frapper");
    let anim = steve.wait_for(158);
    let mut pos = 0;
    let len = read_varu32(&anim, &mut pos).unwrap() as usize;
    assert_eq!(&anim[pos..pos + len], b"animation.essai.colosse.frappe");
    pos += len;
    let len = read_varu32(&anim, &mut pos).unwrap() as usize;
    assert_eq!(&anim[pos..pos + len], b"repos");
    pos += len;
    // arrêt vide, version 0, contrôleur vide, fondu 0,2 s, une créature
    assert_eq!(anim[pos], 0);
    pos += 1 + 4;
    assert_eq!(anim[pos], 0);
    pos += 1;
    let fondu = f32::from_le_bytes([anim[pos], anim[pos + 1], anim[pos + 2], anim[pos + 3]]);
    assert!((fondu - 0.2).abs() < 1e-4);
    pos += 4;
    assert_eq!(read_varu32(&anim, &mut pos), Some(1));
    let mut ids = Vec::new();
    write_varu32(&mut ids, id);
    assert_eq!(
        &anim[pos..],
        &ids[..],
        "numéro de la créature (AddActor : {})",
        id
    );
    let mut refus = false;
    for _ in 0..40 {
        if String::from_utf8_lossy(&steve.wait_for(9)).contains("vide refusé true") {
            refus = true;
            break;
        }
    }
    assert!(refus, "playAnimation(\"\") doit être refusé");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_creature_is_seen_up_to_its_view_distance() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-vue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "vue",
        r#"
server.entities.create("essai:repere", { looks = "minecraft:pig", ownModel = true })
server.entities.create("essai:ordinaire", { looks = "minecraft:pig", ownModel = true })
server.command("poser", "", function(args, joueur)
  local x, y, z = joueur:getPosition()
  -- (les essais envoient 3 chunks autour du joueur : l'une, ordinaire, se voit à 30 blocs ;
  -- l'autre, réglée à 20 blocs de vue, ne se voit pas)
  local loin = server.entities.spawn("essai:repere", x + 30, y, z)
  loin:setStatic(true)
  loin:setViewDistance(20)
  local proche = server.entities.spawn("essai:ordinaire", x - 30, y, z)
  proche:setStatic(true)
  joueur:sendMessage("vue " .. tostring(loin:getViewDistance()))
  local ok = pcall(loin.setViewDistance, loin, "beaucoup")
  joueur:sendMessage("refus " .. tostring(not ok))
end)
"#,
    )
    .unwrap();
    std::fs::write(dir.join("deplacements-libres"), "").unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    std::thread::sleep(Duration::from_millis(1500));
    command(&mut steve, "/poser");
    let (mut repere, mut ordinaire, mut refus) = (false, false, false);
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(6) {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(200)) {
            if id == 13 && body.windows(12).any(|w| w == b"essai:repere") {
                repere = true;
            }
            if id == 13 && body.windows(15).any(|w| w == b"essai:ordinaire") {
                ordinaire = true;
            }
            if id == 9 && body.windows(10).any(|w| w == b"refus true") {
                refus = true;
            }
        }
    }
    assert!(
        ordinaire,
        "une créature ordinaire n'est pas montrée à 30 blocs"
    );
    assert!(
        !repere,
        "une créature réglée à 20 blocs de vue est montrée à 30 blocs"
    );
    // de plus près, elle apparaît
    steve.walk_to(15.5, 0.5);
    let started = std::time::Instant::now();
    while !repere && started.elapsed() < Duration::from_secs(6) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            if body.windows(12).any(|w| w == b"essai:repere") {
                repere = true;
            }
        }
    }
    assert!(
        repere,
        "la créature n'apparaît pas une fois à sa distance de vue"
    );
    assert!(refus, "setViewDistance accepte autre chose qu'un nombre");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un feu de camp allumé crépite près des joueurs, même posé par un plugin (sans données de
/// bloc) : le jeu ne joue pas ce bruit de lui-même.
#[test]
fn a_lit_campfire_crackles() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-feu-camp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Feu = {}
function Feu:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  server.getWorld():setBlock(math.floor(x) + 2, math.floor(y), math.floor(z), "minecraft:campfire")
end
server.registerEvents(Feu)
"#;
    write_plugin(&dir, "feu", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let mut crackle = false;
    // (1,6 % par tick : trois secondes en moyenne ; 25 secondes sans bruit, une chance sur 10⁵)
    let until = std::time::Instant::now() + Duration::from_secs(25);
    while std::time::Instant::now() < until && !crackle {
        if let Some((123, body)) = c.poll_game(Duration::from_millis(200)) {
            crackle |= body.windows(22).any(|w| w == b"block.campfire.crackle");
        }
    }
    assert!(crackle, "le feu de camp ne crépite pas");
    drop(c);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lance le bouchon d'une canne à pêche (plugin `extra` en plus) et rend la hauteur où il
/// s'arrête, après avoir vérifié qu'il n'a ni disparu, ni été téléporté, ni bougé ensuite.
fn cast_fishing_hook(name: &str, extra: &str) -> f32 {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Peche = {}
function Peche:onPlayerJoin(event) event:getPlayer():give("minecraft:fishing_rod", 1) end
server.registerEvents(Peche)
"#
    .to_string()
        + extra;
    write_plugin(&dir, "peche", &plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    // Clic dans le vide : la canne lance son bouchon
    c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let f32_at = |b: &[u8], at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let mut hook: Option<u32> = None;
    let mut last_y = f32::NAN;
    let mut stopped_at: Option<f32> = None;
    let mut moves_after = 0;
    let mut teleported = false;
    let mut removed = false;
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until {
        let Some((id, body)) = c.poll_game(Duration::from_millis(100)) else {
            continue;
        };
        let mut pos = 0;
        match id {
            13 if body.windows(22).any(|w| w == b"minecraft:fishing_hook") => {
                read_varu32(&body, &mut pos).unwrap();
                hook = Some(read_varu32(&body, &mut pos).unwrap());
            }
            14 => {
                let raw = read_varu32(&body, &mut pos).unwrap();
                let unique = (raw >> 1) ^ (raw & 1).wrapping_neg();
                removed |= hook == Some(unique);
            }
            40 => {
                if hook == Some(read_varu32(&body, &mut pos).unwrap())
                    && stopped_at.is_none()
                    && (0..3).all(|i| f32_at(&body, pos + 4 * i) == 0.0)
                {
                    stopped_at = Some(last_y);
                }
            }
            18 => {
                if hook == Some(read_varu32(&body, &mut pos).unwrap()) {
                    teleported |= body[pos] & 0x02 != 0;
                    last_y = f32_at(&body, pos + 5);
                    if stopped_at.is_some() {
                        moves_after += 1;
                    }
                }
            }
            _ => {}
        }
    }
    assert!(hook.is_some(), "la canne n'a pas lancé de bouchon");
    let stopped = stopped_at.expect("le jeu n'a jamais reçu l'arrêt du bouchon");
    assert!(!removed, "le bouchon a disparu (tombé dans le vide ?)");
    assert!(!teleported, "le bouchon a été téléporté");
    assert_eq!(moves_after, 0, "le bouchon arrêté a encore été déplacé");
    drop(c);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    stopped
}

/// Le bouchon d'une canne à pêche qui touche le sol s'y arrête : le jeu reçoit une vitesse
/// nulle (sinon il le fait continuer de lui-même, à travers les blocs, jusqu'au vide), le
/// bouchon est posé pile sur le dessus du bloc, et il n'est plus jamais replacé ni téléporté
/// (une place renvoyée sans cesse le faisait sauter chez le joueur).
#[test]
fn a_fishing_hook_stops_on_the_ground() {
    let stopped = cast_fishing_hook("hamecon", "");
    assert_eq!(
        stopped.fract(),
        0.0,
        "le bouchon ne repose pas sur le dessus d'un bloc (y = {stopped})"
    );
}

/// Sur un plancher de dalles du bas, le bouchon se pose sur les dalles (à mi-hauteur du
/// bloc), au lieu d'y entrer jusqu'au bloc d'en dessous, où on le voyait sous le plancher.
#[test]
fn a_fishing_hook_rests_on_slabs() {
    let floor = r#"
local Plancher = {}
function Plancher:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  local world, cells = server.getWorld(), {}
  local slab, air = server.blockState("minecraft:oak_slab"), server.blockState("minecraft:air")
  for dx = -24, 24 do
    for dz = -24, 24 do
      if dx * dx + dz * dz > 4 then
        for dy = 0, 6 do
          cells[#cells + 1] = x + dx
          cells[#cells + 1] = y + dy
          cells[#cells + 1] = z + dz
          cells[#cells + 1] = dy == 0 and slab or air
        end
      end
    end
  end
  world:setBlocks(cells)
end
server.registerEvents(Plancher)
"#;
    let stopped = cast_fishing_hook("hamecon-dalles", floor);
    assert_eq!(
        stopped.rem_euclid(1.0),
        0.5,
        "le bouchon n'est pas posé sur la dalle (y = {stopped})"
    );
}

/// Tomber de haut en frôlant un mur ne fait pas mal : collé au mur, le joueur n'est pas porté
/// par lui (le jeu ne compte que le vrai sol). Ici il plonge dans l'eau au pied du mur, rien.
#[test]
fn falling_along_a_wall_does_not_hurt() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-mur-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "mur",
        r#"
local Mur = {}
function Mur:onEntityDamage(event)
  server.broadcast("degat " .. event:getCause())
  event:cancel()
end
server.registerEvents(Mur)
server.command("mur", "prépare une chute le long d'un mur", function(args, joueur)
  joueur:setGamemode(0)
  local w = server.getWorld()
  local x, y, z = joueur:getPosition()
  local ox, oy, oz = math.floor(x), math.floor(y + 0.01), math.floor(z)
  for x = ox - 1, ox + 1 do
    for z = oz - 1, oz + 1 do
      for y = oy - 3, oy - 1 do w:setBlock(x, y, z, "minecraft:water") end
    end
  end
  for y = oy - 3, oy + 24 do
    for z = oz - 1, oz + 1 do w:setBlock(ox + 2, y, z, "minecraft:stone") end
  end
  joueur:teleport(ox + 0.5, oy + 20, oz + 0.5)
  joueur:sendMessage("pret " .. ox .. " " .. oy .. " " .. oz)
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let listen = |c: &mut Client, wait: Duration| -> String {
        let until = std::time::Instant::now() + wait;
        let mut seen = String::new();
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 9 {
                    seen.push_str(&String::from_utf8_lossy(&body));
                    seen.push('\n');
                }
            }
        }
        seen
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/mur");
    let seen = listen(&mut steve, Duration::from_millis(1500));
    let line = seen
        .lines()
        .find_map(|l| l.find("pret ").map(|i| l[i..].to_string()))
        .unwrap_or_else(|| panic!("{}", seen));
    let n: Vec<f32> = line
        .split_whitespace()
        .skip(1)
        .map(|v| {
            v.trim_matches(|c: char| !c.is_ascii_digit() && c != '-')
                .parse()
                .unwrap()
        })
        .collect();
    // Il tombe loin du mur, puis vient s'y coller à mi-hauteur (sa face est en x = ox + 2,
    // le corps fait 0,6 de large)
    let (top, z) = (n[1], n[2] + 0.5);
    let floor = top - 3.0;
    let (mut feet, mut v) = (top + 20.0, 0.0f32);
    while feet > floor {
        v = if feet < top {
            v * 0.8 - 0.02
        } else {
            (v - 0.08) * 0.98
        };
        feet = (feet + v).max(floor);
        let x = if feet < top + 10.0 {
            n[0] + 2.0 - 0.3
        } else {
            n[0] + 0.5
        };
        steve.move_to(x, feet + 1.62, z);
        std::thread::sleep(Duration::from_millis(5));
    }
    let seen = listen(&mut steve, Duration::from_millis(1000));
    assert!(
        !seen.contains("degat FALL"),
        "chute le long du mur : {}",
        seen
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Objets qui servent : chacun respecte l'état du joueur et les règles du jeu. Le lait retire
/// les effets et rend le seau ; un aliment glissé dans la main pendant un repas n'est pas mangé à
/// la place du premier ; la malédiction du lien garde le casque ; un objet désactivé ne sert pas
/// sur un bloc ; en aventure, la boule de feu n'amorce pas de TNT ; la houe passe par
/// BlockPlaceEvent ; un joueur mort n'enfile rien.
#[test]
fn used_items_follow_the_rules_of_the_game() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-objets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("disabled.txt"), "flint_and_steel\n").unwrap();
    write_plugin(
        &dir,
        "objets",
        r#"
local T = { refuse = true }
function T:onBlockPlace(event)
  if T.refuse and event:getBlock():getName() == "minecraft:farmland" then event:cancel() end
end
server.registerEvents(T)
server.command("t", "essais d'objets", function(args, j)
  local w = server.getWorld()
  local a = args[1]
  if a == "lait" then
    j:setGamemode(0)
    j:setItemInHand("minecraft:milk_bucket", 1)
    j:addEffect("speed", 60, 1)
  elseif a == "main" then
    j:sendMessage("main " .. j:getItemInHand())
  elseif a == "pomme" then
    j:setItemInHand("minecraft:golden_apple", 1)
  elseif a == "echange" then
    j:setItemInHand("minecraft:enchanted_golden_apple", 1)
  elseif a == "lien" then
    j:setArmor("helmet", "minecraft:iron_helmet", { enchants = { binding = 1 } })
    j:setItemInHand("minecraft:diamond_helmet", 1)
  elseif a == "casque" then
    j:sendMessage("casque " .. j:getArmor().helmet)
  elseif a == "houe" then
    w:setBlock(1, -59, 1, "minecraft:grass_block")
    w:setBlock(1, -58, 1, "minecraft:air")
    -- (de l'eau à côté : sans elle, la terre labourée sèche redevient de la terre au
    -- premier tick aléatoire qui tombe dessus, comme dans le jeu)
    w:setBlock(3, -59, 1, "minecraft:water")
    j:setItemInHand("minecraft:diamond_hoe", 1)
  elseif a == "permis" then
    T.refuse = false
  elseif a == "tnt" then
    w:setBlock(1, -59, 1, "minecraft:tnt")
    j:setItemInHand(args[2], 1)
    if args[3] then j:setGamemode(tonumber(args[3])) end
  elseif a == "bloc" then
    j:sendMessage("bloc " .. tostring(server.blockName(w:getBlock(1, -59, 1).state)))
  elseif a == "mort" then
    j:setGamemode(0)
    j:setArmor("helmet", nil)
    j:setItemInHand("minecraft:golden_helmet", 1)
    j:setHealth(0)
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    // (le jeu n'accepte que 8 commandes par 5 secondes et par joueur)
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(700));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Ce que le serveur envoie pendant `wait` : textes du tchat, et effets retirés (MobEffect, 3)
    let listen = |c: &mut Client, wait: Duration| -> (String, bool) {
        let until = std::time::Instant::now() + wait;
        let (mut seen, mut removed) = (String::new(), false);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 9 {
                    seen.push_str(&String::from_utf8_lossy(&body));
                    seen.push('\n');
                }
                if id == 28 {
                    let mut pos = 0;
                    if read_varu32(&body, &mut pos).is_some() && body.get(pos) == Some(&3) {
                        removed = true;
                    }
                }
            }
        }
        (seen, removed)
    };
    let ask = |c: &mut Client, text: &str, needle: &str| -> String {
        command(c, text);
        let (seen, _) = listen(c, Duration::from_millis(800));
        seen.lines()
            .find(|l| l.contains(needle))
            .map(|l| {
                l[l.find(needle).unwrap()..]
                    .trim_end_matches(|c: char| c == '\0' || c.is_control())
                    .to_string()
            })
            .unwrap_or_else(|| panic!("« {} » sans réponse : {}", text, seen))
    };
    let click_air =
        |c: &mut Client| c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let release = |c: &mut Client| c.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));

    // Le lait : bu, il retire les effets et laisse le seau
    command(&mut steve, "/t lait");
    listen(&mut steve, Duration::from_millis(500));
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(1800));
    release(&mut steve);
    let (_, removed) = listen(&mut steve, Duration::from_millis(500));
    assert!(removed, "le lait n'a pas retiré l'effet");
    assert_eq!(ask(&mut steve, "/t main", "main "), "main minecraft:bucket");

    // Repas commencé avec une pomme dorée, pomme enchantée glissée dans la main : pas mangée
    command(&mut steve, "/t pomme");
    listen(&mut steve, Duration::from_millis(400));
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/t echange");
    std::thread::sleep(Duration::from_millis(1500));
    release(&mut steve);
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(
        ask(&mut steve, "/t main", "main "),
        "main minecraft:enchanted_golden_apple"
    );

    // Malédiction du lien : le casque porté ne s'échange pas contre celui tenu
    command(&mut steve, "/t lien");
    listen(&mut steve, Duration::from_millis(400));
    click_air(&mut steve);
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(
        ask(&mut steve, "/t casque", "casque "),
        "casque minecraft:iron_helmet"
    );

    // Houe : refusée par BlockPlaceEvent, l'herbe reste ; permise, la terre est labourée
    command(&mut steve, "/t houe");
    listen(&mut steve, Duration::from_millis(400));
    steve.game(30, &click, Some(0xff));
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(
        ask(&mut steve, "/t bloc", "bloc "),
        "bloc minecraft:grass_block"
    );
    command(&mut steve, "/t permis");
    listen(&mut steve, Duration::from_millis(300));
    steve.game(30, &click, Some(0xff));
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(
        ask(&mut steve, "/t bloc", "bloc "),
        "bloc minecraft:farmland"
    );

    // Briquet désactivé (disabled.txt) : la TNT n'est pas amorcée
    command(&mut steve, "/t tnt minecraft:flint_and_steel 1");
    listen(&mut steve, Duration::from_millis(400));
    steve.game(30, &click, Some(0xff));
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(ask(&mut steve, "/t bloc", "bloc "), "bloc minecraft:tnt");

    // Aventure : la boule de feu n'amorce pas la TNT
    command(&mut steve, "/t tnt minecraft:fire_charge 2");
    listen(&mut steve, Duration::from_millis(400));
    steve.game(30, &click, Some(0xff));
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(ask(&mut steve, "/t bloc", "bloc "), "bloc minecraft:tnt");

    // Mort, sur l'écran de réapparition : un clic n'enfile pas le casque tenu
    command(&mut steve, "/t mort");
    listen(&mut steve, Duration::from_millis(500));
    click_air(&mut steve);
    listen(&mut steve, Duration::from_millis(300));
    assert_eq!(ask(&mut steve, "/t casque", "casque"), "casque ");

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une perle de l'Ender ne fait pas entrer dans une zone interdite : son arrivée passe par
/// `PlayerMoveEvent` (le plugin Area s'en sert), et un refus annule la téléportation et rend
/// la perle au lanceur (4 perles de nouveau dans le sac).
#[test]
fn a_pearl_respects_a_refused_move() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-perle-zone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Zone = {}
function Zone:onPlayerJoin(event)
  -- (en survie : la perle lancée est prise du sac)
  event:getPlayer():setGamemode(0)
  event:getPlayer():give("minecraft:ender_pearl", 4)
end
function Zone:onPlayerMove(event)
  local fx, fy, fz = event:getFrom()
  local tx, ty, tz = event:getTo()
  if (tx - fx) ^ 2 + (tz - fz) ^ 2 > 4 then
    event:cancel()
    server.broadcast("zone interdite")
    local joueur = event:getPlayer()
    server.getScheduler():scheduleDelayedTask(function()
      if joueur:getInventory():contains("minecraft:ender_pearl", 4) then
        server.broadcast("perle rendue")
      end
    end, 2)
  end
end
server.registerEvents(Zone)
"#;
    write_plugin(&dir, "zone", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let (mut pearl, mut refused, mut moved, mut refunded) = (false, false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        pearl |= id == 13 && body.windows(21).any(|w| w == b"minecraft:ender_pearl");
        refused |= id == 9 && body.windows(14).any(|w| w == b"zone interdite");
        refunded |= id == 9 && body.windows(12).any(|w| w == b"perle rendue");
        if pearl {
            moved |= id == 19;
        }
    }
    assert!(pearl, "la perle n'est pas partie");
    assert!(
        refused,
        "l'arrivée de la perle n'est pas passée par PlayerMoveEvent"
    );
    assert!(!moved, "le lanceur a été téléporté malgré le refus");
    assert!(refunded, "la perle n'a pas été rendue après le refus");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un tapis ne fait qu'un seizième de bloc : une vache posée sur un sol de tapis s'y tient
/// à 1/16 au-dessus du sol, pas un bloc plus haut comme sur un bloc plein.
#[test]
fn mobs_stand_on_carpets_not_above_them() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-tapis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Le sol plat finit à y = -60 : un tapis de 9 × 9 posé dessus
    command(&mut steve, "/fill 0 -60 0 8 -60 8 white_carpet");
    std::thread::sleep(Duration::from_millis(1200));
    command(&mut steve, "/summon cow 4.5 -59 4.5");
    let mut cow = None;
    let mut ys = Vec::new();
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(6) {
        if let Some((id, body)) = steve.poll_game(Duration::from_millis(200)) {
            if id == 13 && body.windows(13).any(|w| w == b"minecraft:cow") {
                cow = Some(body[1]);
            }
            if id == 18 && body.len() >= 14 && body.first() == cow.as_ref() {
                let x = f32::from_le_bytes([body[2], body[3], body[4], body[5]]);
                let z = f32::from_le_bytes([body[10], body[11], body[12], body[13]]);
                // (sur le tapis seulement : elle peut s'en éloigner en se promenant)
                if (0.4..8.6).contains(&x) && (0.4..8.6).contains(&z) {
                    ys.push(f32::from_le_bytes([body[6], body[7], body[8], body[9]]));
                }
            }
        }
    }
    assert!(cow.is_some(), "vache montrée");
    let last = *ys.last().expect("positions de la vache sur le tapis");
    assert!(
        (last + 59.9375).abs() < 0.02,
        "la vache se tient sur le tapis, à 1/16 du sol (y = {}, positions : {:?})",
        last,
        ys
    );
    assert!(
        ys.iter().rev().take(5).all(|y| *y < -59.5),
        "jamais un bloc au-dessus du tapis : {:?}",
        ys
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Objet de plugin gardé enfoncé (`hold = true`, arme automatique) : PlayerItemUseEvent au
/// début de l'appui seulement, PlayerItemHoldEvent à chaque tick jusqu'au relâchement, puis
/// PlayerItemReleaseEvent. Un clic répété pendant l'appui ne le recommence pas, et changer
/// d'objet en main l'arrête.
#[test]
fn an_item_held_down_is_reported_every_tick() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-appui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "appui",
        r#"
server.items.create("essai:mitraille", { name = "Mitraille", icon = "iron_spear", hold = true, creative = false })
local T = { uses = 0, holds = 0, released = -1, last = -1, wrong = 0 }
function T:onPlayerItemUse(event) T.uses = T.uses + 1 end
function T:onPlayerItemHold(event)
  T.holds = T.holds + 1
  if event:getItem().name ~= "essai:mitraille" then T.wrong = T.wrong + 1 end
  T.last = event:getTicks()
end
function T:onPlayerItemRelease(event) T.released = event:getTicks() end
server.registerEvents(T)
server.command("t", "essais d'appui", function(args, j)
  local a = args[1]
  if a == "arme" then
    j:setItemInHand("essai:mitraille", 1)
  elseif a == "baton" then
    j:setItemInHand("minecraft:stick", 1)
  elseif a == "bilan" then
    j:sendMessage("bilan " .. T.uses .. " " .. T.holds .. " " .. T.released .. " " .. T.last .. " " .. T.wrong)
    T.uses, T.holds, T.released, T.last = 0, 0, -1, -1
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(700));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let bilan = |c: &mut Client| -> Vec<i64> {
        command(c, "/t bilan");
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                let text = String::from_utf8_lossy(&body).to_string();
                if id == 9 {
                    if let Some(at) = text.find("bilan ") {
                        return text[at + 6..]
                            .split(|ch: char| ch != '-' && !ch.is_ascii_digit())
                            .filter(|s| !s.is_empty())
                            .take(5)
                            .map(|s| s.parse().unwrap())
                            .collect();
                    }
                }
            }
        }
        panic!("pas de bilan");
    };
    let click_air =
        |c: &mut Client| c.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let release = |c: &mut Client| c.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));

    // Appui d'une seconde et demie, avec un clic répété au milieu (comme le jeu pour un
    // objet ordinaire) : un seul usage, un événement par tick, puis le relâchement
    command(&mut steve, "/t arme");
    std::thread::sleep(Duration::from_millis(400));
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(800));
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(700));
    release(&mut steve);
    std::thread::sleep(Duration::from_millis(300));
    let b = bilan(&mut steve);
    assert_eq!(b[0], 1, "un seul PlayerItemUseEvent : {:?}", b);
    assert!(
        b[1] >= 20 && b[1] <= 40,
        "un appel par tick pendant 1,5 s : {:?}",
        b
    );
    assert!(
        b[2] >= 20 && b[2] <= 40,
        "relâchement après ~30 ticks : {:?}",
        b
    );
    assert!(b[3] <= b[2], "{:?}", b);
    assert_eq!(b[4], 0, "objet de l'appui : {:?}", b);

    // L'objet quitte la main pendant l'appui : l'appui s'arrête de lui-même
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/t baton");
    std::thread::sleep(Duration::from_millis(1000));
    let b = bilan(&mut steve);
    assert!(
        b[2] >= 0,
        "relâchement annoncé au changement d'objet : {:?}",
        b
    );
    assert!(
        b[1] <= 30,
        "l'appui a continué après le changement : {:?}",
        b
    );
    std::thread::sleep(Duration::from_millis(500));
    let b = bilan(&mut steve);
    assert_eq!(b[1], 0, "plus d'appui avec un bâton : {:?}", b);

    // Un objet ordinaire : aucun appui
    click_air(&mut steve);
    std::thread::sleep(Duration::from_millis(500));
    release(&mut steve);
    let b = bilan(&mut steve);
    assert_eq!((b[0], b[1], b[2]), (1, 0, -1), "{:?}", b);

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Geste du bras (clic gauche, même dans le vide) : PlayerArmSwingEvent avec l'objet tenu,
/// une fois par geste. Un paquet d'animation d'une autre forme ne compte pas.
#[test]
fn an_arm_swing_is_reported_to_plugins() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-geste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "geste",
        r#"
local T = { n = 0, nom = "aucun", inter = 0 }
function T:onPlayerArmSwing(event)
  if event:getAction() == "interact" then T.inter = T.inter + 1 return end
  T.n = T.n + 1
  local it = event:getItem()
  T.nom = it and it.name or "vide"
end
server.registerEvents(T)
server.command("t", "essais de geste", function(args, j)
  if args[1] == "baton" then j:setItemInHand("minecraft:stick", 1)
  elseif args[1] == "bilan" then j:sendMessage("bilan " .. T.n .. " " .. T.nom .. " " .. T.inter) T.n = 0 end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(700));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let bilan = |c: &mut Client| -> String {
        command(c, "/t bilan");
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                let text = String::from_utf8_lossy(&body).to_string();
                if id == 9 {
                    if let Some(at) = text.find("bilan ") {
                        return text[at + 6..]
                            .chars()
                            .take_while(|ch| {
                                ch.is_ascii_alphanumeric() || *ch == ' ' || *ch == ':' || *ch == '_'
                            })
                            .collect::<String>()
                            .trim()
                            .to_string();
                    }
                }
            }
        }
        panic!("pas de bilan");
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/t baton");
    std::thread::sleep(Duration::from_millis(300));
    // trois gestes du bras (forme du jeu 1.26.65), puis un paquet d'animation anormal
    for _ in 0..3 {
        steve.game(44, &[1, 5, 0, 0, 0, 0, 0, 0], Some(0xff));
        std::thread::sleep(Duration::from_millis(100));
    }
    steve.game(44, &[1, 5, 0, 0, 0, 0, 7, 9, 9], Some(0xff));
    // geste d'une interaction (ouvrir un coffre) : action « interact »
    steve.game(
        44,
        &[
            1, 5, 0, 0, 0, 0, 1, 8, b'i', b'n', b't', b'e', b'r', b'a', b'c', b't', 0,
        ],
        Some(0xff),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bilan(&mut steve), "3 minecraft:stick 1");

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Mort avec des objets à la souris et dans la grille de fabrication : ils tombent avec le
/// reste. Avant, ils restaient dans la grille et revenaient au sac à la fermeture suivante :
/// un joueur gardait ainsi ses objets malgré la mort. Un jeu en retard qui envoie encore des
/// demandes d'inventaire pendant l'écran de mort est refusé.
#[test]
fn a_dying_player_drops_what_his_cursor_and_grid_held() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-mort-grille-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/gamemode survival");
    steve.wait_for(62);
    command(&mut steve, "/give Steve stone 5");
    std::thread::sleep(Duration::from_millis(300));

    let slot = |container: u8, slot: u8| vec![container, 0, slot, 0, 0, 0, 0];
    let request = |id: u8, actions: Vec<Vec<u8>>| {
        let mut r = vec![1, id * 2, actions.len() as u8];
        for (i, a) in actions.into_iter().enumerate() {
            r.push(i as u8);
            r.extend(a);
        }
        r.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]); // textes, origine
        r
    };
    let take = |count: u8, from: Vec<u8>, to: Vec<u8>| {
        let mut a = vec![0, count];
        a.extend(from);
        a.extend(to);
        a
    };
    let status = |steve: &mut Client| steve.wait_for(148)[1];

    // Deux pierres dans la grille 2×2, une à la souris
    steve.game(
        147,
        &request(
            1,
            vec![
                take(2, slot(12, 0), slot(13, 28)),
                take(1, slot(12, 0), slot(59, 0)),
            ],
        ),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 0, "pierres posées");

    // Mort : écran de réapparition
    command(&mut steve, "/kill");
    let searching = steve.wait_for(45);
    // (jeu en retard : il reprend les pierres de la grille pendant l'écran de mort)
    steve.game(
        147,
        &request(2, vec![take(2, slot(13, 28), slot(12, 3))]),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 1, "demande d'un mort refusée");

    // Réapparu : la grille est vide, ses pierres sont tombées avec le reste
    let mut ready = searching.clone();
    ready[12] = 2;
    steve.game(45, &ready, Some(0xff));
    steve.wait_for(45);
    std::thread::sleep(Duration::from_millis(300));
    steve.game(
        147,
        &request(3, vec![take(2, slot(13, 28), slot(12, 3))]),
        Some(0xff),
    );
    assert_eq!(status(&mut steve), 1, "grille vidée à la mort");

    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur qui mange ou bande son arc : ceux qui le voient reçoivent son drapeau « se sert
/// d'un objet » (4) au début du geste, puis sa fin au relâchement. Sans lui, personne ne
/// voyait un autre joueur manger, boire ou bander son arc.
#[test]
fn others_see_a_player_eat_and_draw_a_bow() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-geste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Geste = {}
function Geste:onPlayerJoin(event)
  local p = event:getPlayer()
  if p:getName() == "Steve" then
    p:give("minecraft:bread", 1)
  else
    p:give("minecraft:bow", 1)
  end
end
server.registerEvents(Geste)
"#;
    write_plugin(&dir, "geste", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    // (chacun voit l'autre, l'objet est en main)
    alex.wait_for(12);
    steve.wait_for(12);
    for c in [&mut steve, &mut alex] {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until {
            c.recv_game(true);
        }
    }
    fn uvar(b: &[u8], at: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let x = *b.get(*at)?;
            *at += 1;
            v |= ((x & 0x7f) as u64) << shift;
            if x & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    // Indicateurs (donnée 0) d'un SetActorData, s'il en porte
    fn flags(body: &[u8]) -> Option<i64> {
        let mut at = 0;
        uvar(body, &mut at)?;
        if uvar(body, &mut at)? == 0 || uvar(body, &mut at)? != 0 || uvar(body, &mut at)? != 7 {
            return None;
        }
        at += 1;
        let z = uvar(body, &mut at)?;
        Some((z >> 1) as i64 ^ -((z & 1) as i64))
    }
    // Le flag « se sert d'un objet » arrive (ou repart) chez celui qui regarde
    fn sees_using(c: &mut Client, on: bool) -> bool {
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < until {
            if let Some((39, body)) = c.poll_game(Duration::from_millis(200)) {
                if flags(&body).is_some_and(|f| (f & (1 << 4) != 0) == on) {
                    return true;
                }
            }
        }
        false
    }
    // Steve mord dans son pain (clic dans le vide), puis relâche
    steve.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    assert!(sees_using(&mut alex, true), "Alex ne voit pas Steve manger");
    steve.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    assert!(
        sees_using(&mut alex, false),
        "Steve mange toujours chez Alex"
    );
    // Alex bande son arc (créatif : sans flèche), puis relâche
    alex.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    assert!(
        sees_using(&mut steve, true),
        "Steve ne voit pas Alex bander son arc"
    );
    alex.game(30, &[0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    assert!(
        sees_using(&mut steve, false),
        "l'arc d'Alex reste bandé chez Steve"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Apparition des animaux coupée, deux mondes ouverts : le marchand ambulant déjà là repart
/// quand même. Sa visite était tenue pour tout le serveur et pas pour chaque monde : l'autre
/// monde l'effaçait à chaque passage, et le marchand restait pour toujours.
#[test]
fn wandering_trader_leaves_with_several_worlds() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-marchand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "mondes",
        r#"
server.command("creer", "crée un second monde", function(args, joueur)
  server.worlds.load("autre", "flat", "7")
  if joueur then joueur:sendMessage("monde-ouvert") end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    command(&mut steve, "/creer");
    let started = std::time::Instant::now();
    let mut opened = false;
    while !opened && started.elapsed() < Duration::from_secs(10) {
        if let Some((9, body)) = steve.poll_game(Duration::from_millis(300)) {
            opened = String::from_utf8_lossy(&body).contains("monde-ouvert");
        }
    }
    assert!(opened, "le second monde s'ouvre");
    command(&mut steve, "/summon wandering_trader ~3 ~ ~3");
    // (identifiant unique du marchand : le premier varint de AddActor, celui de RemoveActor)
    let mut trader: Option<Vec<u8>> = None;
    let started = std::time::Instant::now();
    while trader.is_none() && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(26).any(|w| w == b"minecraft:wandering_trader") {
                let end = body.iter().position(|b| b & 0x80 == 0).unwrap() + 1;
                trader = Some(body[..end].to_vec());
            }
        }
    }
    let trader = trader.expect("le marchand invoqué apparaît");
    // Animaux coupés (témoin absent) : il repart au plus tard deux passages plus tard (200 ticks)
    let mut gone = false;
    let started = std::time::Instant::now();
    while !gone && started.elapsed() < Duration::from_secs(40) {
        if let Some((14, body)) = steve.poll_game(Duration::from_millis(300)) {
            gone = body == trader;
        }
    }
    assert!(gone, "le marchand repart, même avec deux mondes ouverts");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Apparition des animaux coupée : un lama de marchand seul (relu du disque, ou ici invoqué) ne
/// reste pas. Rangés avec leur chunk pendant une visite, ils revenaient sans leur marchand.
#[test]
fn trader_llama_without_trader_leaves() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-lama-marchand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut body = Vec::new();
    let text = "/summon trader_llama ~3 ~ ~3";
    body.push(text.len() as u8);
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    let mut llama: Option<Vec<u8>> = None;
    let started = std::time::Instant::now();
    while llama.is_none() && started.elapsed() < Duration::from_secs(10) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(300)) {
            if body.windows(20).any(|w| w == b"minecraft:trader_lla") {
                let end = body.iter().position(|b| b & 0x80 == 0).unwrap() + 1;
                llama = Some(body[..end].to_vec());
            }
        }
    }
    let llama = llama.expect("le lama invoqué apparaît");
    let mut gone = false;
    let started = std::time::Instant::now();
    while !gone && started.elapsed() < Duration::from_secs(30) {
        if let Some((14, body)) = steve.poll_game(Duration::from_millis(300)) {
            gone = body == llama;
        }
    }
    assert!(gone, "le lama sans marchand repart");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Jeu 1.26.70 (protocole 2259) : la liste des joueurs, qui porte les skins, est envoyée comme
/// en 1.26.60. Sans elle, les autres joueurs n'avaient plus leur skin et les PNJ (des joueurs
/// pour le jeu) n'apparaissaient plus du tout.
#[test]
fn players_on_1_26_70_get_the_player_list_with_skins() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-liste2259-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "Pnj",
        r#"
server.command("pnj", "test", function(args, joueur)
  server.spawnNpc("Garde", 0.5, -60, 0.5)
  server.setNpcSkin("Garde", "roi")
end)
"#,
    )
    .unwrap();
    let skins = dir.join("Pnj").join("resources").join("skins");
    std::fs::create_dir_all(&skins).unwrap();
    std::fs::write(
        skins.join("roi.png"),
        basalt::utils::image::to_png(&basalt::utils::image::Image {
            w: 64,
            h: 64,
            rgba: vec![0x5a; 64 * 64 * 4],
        }),
    )
    .unwrap();
    let npcs = PluginManager::new(&dir).available();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut a = Client::join_with(addr, "Steve", 2259, true);
    let mut b = Client::join_with(addr, "Alex", 2259, true);
    if npcs {
        let mut body = vec![4u8];
        body.extend_from_slice(b"/pnj");
        body.extend_from_slice(&[0, 0, 0]);
        a.game(77, &body, Some(0xff));
    }
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    let listed = |id: u32, body: &[u8], name: &[u8]| {
        id == 63 && body.len() > 3 && body[1..3] == [1, 0] && has(body, name)
    };
    let (mut a_lists_b, mut b_lists_a, mut b_sees_a) = (false, false, false);
    let (mut npc_listed, mut npc_seen) = (!npcs, !npcs);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until
        && !(a_lists_b && b_lists_a && b_sees_a && npc_listed && npc_seen)
    {
        let (id, body) = a.recv_game(true);
        a_lists_b |= listed(id, &body, b"Alex");
        // (l'entrée de la liste arrive avant l'apparition)
        npc_listed |= listed(id, &body, b"Garde");
        npc_seen |= npc_listed && id == 12 && has(&body, b"Garde");
        let (id, body) = b.recv_game(true);
        b_lists_a |= listed(id, &body, b"Steve");
        b_sees_a |= b_lists_a && id == 12 && has(&body, b"Steve");
    }
    assert!(
        a_lists_b,
        "Steve (1.26.70) ne reçoit pas Alex dans la liste des joueurs"
    );
    assert!(
        b_lists_a,
        "Alex (1.26.70) ne reçoit pas Steve dans la liste des joueurs"
    );
    assert!(
        b_sees_a,
        "Steve n'apparaît pas après son entrée dans la liste"
    );
    assert!(
        npc_listed,
        "le PNJ n'entre pas dans la liste des joueurs (1.26.70)"
    );
    assert!(
        npc_seen,
        "le PNJ n'apparaît pas après son entrée dans la liste"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur qui apparaît chez un autre en plein repas (il arrive près de lui, ou un plugin le
/// lui montre de nouveau) arrive avec son drapeau « se sert d'un objet » (4) : sans lui, celui
/// qui regarde ne le voyait pas manger avant le repas suivant.
#[test]
fn a_player_shown_while_eating_is_seen_eating() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-repas-vu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    // Steve mange (pomme dorée : même le ventre plein) ; un tick plus tard, il est caché à
    // Alex, puis montré de nouveau cinq ticks après, toujours en plein repas
    let plugin = r#"
local Repas = {}
function Repas:onPlayerJoin(event)
  local p = event:getPlayer()
  if p:getName() == "Steve" then
    p:setGamemode(0)
    p:give("minecraft:golden_apple", 4)
  end
end
function Repas:onPlayerItemUse(event)
  if event:getPlayer():getName() ~= "Steve" then return end
  local s = server.getScheduler()
  s:scheduleDelayedTask(function()
    local alex, steve = server.getPlayer("Alex"), server.getPlayer("Steve")
    alex:hidePlayer(steve)
    s:scheduleDelayedTask(function() alex:showPlayer(steve) end, 5)
  end, 1)
end
server.registerEvents(Repas)
"#;
    write_plugin(&dir, "repas", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    alex.wait_for(12);
    steve.wait_for(12);
    for c in [&mut steve, &mut alex] {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until {
            c.recv_game(true);
        }
    }
    // Indicateurs (donnée 0, entier long) tels qu'écrits dans les données d'entité (comme
    // les lit `others_see_a_player_eat_and_draw_a_bow`)
    fn flags_entry(flags: i64) -> Vec<u8> {
        let mut out = vec![0u8, 7, 7];
        let mut v = ((flags << 1) ^ (flags >> 63)) as u64;
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
        out
    }
    let eating = flags_entry(basalt::bedrock::REMOTE_PLAYER_FLAGS | (1 << 4));
    // Steve mord dans sa pomme : Alex le revoit apparaître (AddPlayer, 12) en train de manger
    steve.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let until = std::time::Instant::now() + Duration::from_secs(3);
    let mut shown = None;
    while std::time::Instant::now() < until && shown.is_none() {
        if let Some((12, body)) = alex.poll_game(Duration::from_millis(100)) {
            shown = Some(body);
        }
    }
    let body = shown.expect("Steve n'est pas réapparu chez Alex");
    assert!(
        body.windows(eating.len()).any(|w| w == eating.as_slice()),
        "Steve réapparaît chez Alex sans son geste de repas"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Les créatures des plugins figurent dans la liste des entités (AvailableActorIdentifiers)
/// pour toutes les versions du jeu, y compris une version sans relevé du serveur officiel
/// (1.26.70 quand seul 2225 a été relevé) : sans elles, le jeu ne les dessine pas.
#[test]
fn plugin_creatures_are_announced_to_every_game_version() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-annonce-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "Annonce",
        r#"
server.entities.create("essai:annoncee", { looks = "minecraft:pig", ownModel = true, health = 10 })
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    for proto in [2225i32, 2259] {
        let mut v = Client::new(addr);
        v.handshake();
        v.game(0xc1, &proto.to_be_bytes(), None);
        v.recv_game(false);
        v.login(proto, &format!("Annonce{}", proto), false);
        assert_eq!(v.recv_game(true).0, 2);
        assert_eq!(v.recv_game(true).0, 6);
        v.game(8, &[3, 0, 0], Some(0xff));
        assert_eq!(v.recv_game(true).0, 7);
        v.game(8, &[4, 0, 0], Some(0xff));
        let mut found = None;
        for _ in 0..200 {
            let (id, body) = v.recv_game(true);
            if id == 119 {
                found = Some(body);
                break;
            }
        }
        let body = found.unwrap_or_else(|| panic!("liste des entités jamais reçue ({})", proto));
        let has = |s: &[u8]| body.windows(s.len()).any(|w| w == s);
        assert!(
            has(b"essai:annoncee"),
            "créature du plugin absente pour le protocole {}",
            proto
        );
        assert!(
            has(b"minecraft:pig"),
            "créatures du jeu absentes pour le protocole {}",
            proto
        );
    }
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
}

/// L'effet absorption donne des cœurs jaunes : le jeu les reçoit (attribut
/// minecraft:absorption), les coups les usent avant la vie, et ils disparaissent quand
/// l'effet est retiré. Les plugins les lisent avec joueur:getAbsorption().
#[test]
fn absorption_hearts_soak_damage_before_health() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-absorption-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    write_plugin(
        &dir,
        "absorption",
        r#"
local A = {}
function A:onPlayerJoin(event)
  local p = event:getPlayer()
  p:setGamemode(0)
  p:addEffect("absorption", 60, 1)
end
function A:onPlayerChat(event)
  local p, m = event:getPlayer(), event:getMessage()
  if m == "coup" then p:damage(3) end
  if m == "pomme" then p:addEffect("absorption", 60, 4) end
  if m == "dis" then server.broadcast("abs " .. p:getAbsorption()) end
  if m == "fin" then p:removeEffect("absorption") end
  event:cancel()
end
server.registerEvents(A)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    // Valeur d'un attribut dans un UpdateAttributes : six flottants, puis la longueur du nom
    // (un octet) et le nom ; la valeur est le troisième flottant
    let value = |body: &[u8], name: &str| -> Option<f32> {
        let at = body
            .windows(name.len())
            .position(|w| w == name.as_bytes())?;
        let start = at.checked_sub(1 + 24)?;
        Some(f32::from_le_bytes(
            body[start + 8..start + 12].try_into().unwrap(),
        ))
    };
    // Attend des attributs où l'absorption (et la vie, si donnée) valent ce qui est attendu
    let expect = |c: &mut Client, absorption: f32, health: Option<f32>| {
        let mut last = (None, None);
        for _ in 0..400 {
            let (id, body) = c.recv_game(true);
            if id != 29 {
                continue;
            }
            let (a, h) = (
                value(&body, "minecraft:absorption"),
                value(&body, "minecraft:health"),
            );
            last = (a, h);
            if a == Some(absorption) && health.map(|v| h == Some(v)).unwrap_or(true) {
                return;
            }
        }
        panic!(
            "absorption {} (vie {:?}) jamais reçue ; dernière : {:?}",
            absorption, health, last
        );
    };
    let chat = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(5);
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    // Absorption I : deux cœurs jaunes (4 points)
    expect(&mut steve, 4.0, Some(20.0));
    // Un coup de 3 n'entame que les cœurs jaunes
    chat(&mut steve, "coup");
    expect(&mut steve, 1.0, Some(20.0));
    // Le suivant use le dernier point d'absorption, puis 2 points de vie
    std::thread::sleep(Duration::from_millis(600));
    chat(&mut steve, "coup");
    expect(&mut steve, 0.0, Some(18.0));
    // Absorption IV (pomme dorée enchantée) : 16 points, lus par les plugins
    chat(&mut steve, "pomme");
    expect(&mut steve, 16.0, None);
    chat(&mut steve, "dis");
    let mut said = false;
    for _ in 0..400 {
        let body = steve.wait_for(9);
        if body.windows(6).any(|w| w == b"abs 16") {
            said = true;
            break;
        }
    }
    assert!(said, "joueur:getAbsorption() ne donne pas 16");
    // L'effet retiré, les cœurs jaunes s'en vont
    chat(&mut steve, "fin");
    expect(&mut steve, 0.0, None);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un joueur qui mange ne reçoit pas ses propres indicateurs au début du repas : son jeu
/// anime lui-même le geste à la première personne, et ce renvoi le coupait (bras qui porte
/// l'aliment à la bouche, arc qui se bande). Ceux qui le voient, eux, reçoivent le geste.
#[test]
fn an_eating_player_keeps_his_own_first_person_gesture() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-geste-soi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Repas = {}
function Repas:onPlayerJoin(event)
  local p = event:getPlayer()
  if p:getName() == "Steve" then
    p:setGamemode(0)
    p:give("minecraft:golden_apple", 4)
  end
end
server.registerEvents(Repas)
"#;
    write_plugin(&dir, "repas", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    alex.wait_for(12);
    steve.wait_for(12);
    for c in [&mut steve, &mut alex] {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until {
            c.recv_game(true);
        }
    }
    // Indicateurs (donnée 0) dans un SetActorData : identifiant, nombre, clé 0, type 7
    fn has_flags(body: &[u8]) -> bool {
        body.len() > 4 && body[2..5] == [0, 7, 7]
    }
    // Steve mord dans sa pomme : pendant une seconde, Alex reçoit le geste, Steve rien
    steve.game(30, &[0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], Some(0xff));
    let until = std::time::Instant::now() + Duration::from_secs(1);
    let (mut to_steve, mut to_alex) = (0, 0);
    while std::time::Instant::now() < until {
        if let Some((39, body)) = steve.poll_game(Duration::from_millis(20)) {
            to_steve += has_flags(&body) as u32;
        }
        if let Some((39, body)) = alex.poll_game(Duration::from_millis(20)) {
            to_alex += has_flags(&body) as u32;
        }
    }
    assert!(to_alex > 0, "Alex ne voit pas Steve manger");
    assert_eq!(to_steve, 0, "Steve reçoit ses indicateurs en plein repas");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// joueur:setTime : une heure du jour pour un seul joueur, que le battement du monde ne remplace pas
#[test]
fn plugin_player_own_time_of_day() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-own-time-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "Heure",
        r#"
local E = {}
function E:onPlayerChat(event)
  local m, j = event:getMessage(), event:getPlayer()
  if m == "!nuit" then j:setTime(18000); event:cancel() end
  if m == "!monde" then j:setTime(nil); event:cancel() end
end
server.registerEvents(E)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let chat = |c: &mut Client, who: &str, text: &str| {
        let mut body = vec![0u8, 1, 1];
        body.push(who.len() as u8);
        body.extend_from_slice(who.as_bytes());
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let heure = |b: &[u8]| {
        let mut pos = 0;
        basalt::network::protocol::bedrock::read_vari32(b, &mut pos).unwrap()
    };
    let mut steve = Client::join(addr, "Steve");
    let mut alex = Client::join(addr, "Alex");
    std::thread::sleep(Duration::from_millis(500));
    chat(&mut steve, "Steve", "!nuit");
    // (un battement du monde peut être parti juste avant)
    let mut ok = false;
    for _ in 0..3 {
        if heure(&steve.wait_for(10)) == 18000 {
            ok = true;
            break;
        }
    }
    assert!(ok, "Steve reçoit son heure");
    // le battement du monde (une fois par seconde) ne la remplace pas chez lui…
    let mut vus = 0;
    let debut = std::time::Instant::now();
    while debut.elapsed() < Duration::from_millis(2500) {
        let Some((id, b)) = steve.poll_game(Duration::from_millis(300)) else {
            continue;
        };
        if id == 10 {
            assert_eq!(heure(&b), 18000, "battement du monde chez Steve");
            vus += 1;
        }
    }
    assert!(vus >= 1, "aucun battement de l'heure reçu");
    // … et Alex garde celle du monde
    let debut = std::time::Instant::now();
    while debut.elapsed() < Duration::from_millis(1500) {
        let Some((id, b)) = alex.poll_game(Duration::from_millis(300)) else {
            continue;
        };
        if id == 10 {
            assert_ne!(heure(&b), 18000, "Alex ne doit pas voir l'heure de Steve");
        }
    }
    chat(&mut steve, "Steve", "!monde");
    let mut ok = false;
    for _ in 0..3 {
        if heure(&steve.wait_for(10)) != 18000 {
            ok = true;
            break;
        }
    }
    assert!(ok, "l'heure du monde revient");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un formulaire envoyé à un joueur qui n'est pas dans le monde principal lui parvient (le
/// serveur le cherche dans son monde, pas seulement dans le monde principal).
#[test]
fn a_form_reaches_a_player_in_another_world() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-form-monde-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "formmonde",
        r#"
server.command("creer", "crée le lobby", function(args, joueur)
  server.worlds.load("lobby", "flat", "7")
end)
server.command("aller", "change de monde", function(args, joueur)
  if joueur then joueur:setWorld(args[1]) end
end)
server.command("menu", "ouvre un menu", function(args, joueur)
  local f = server.form("Menu du monde", "texte")
  f:button("Bouton")
  f:send(joueur)
end)
"#,
    )
    .unwrap();
    // Un autre plugin pose un bloc dans le monde principal à chaque tick : le serveur y entre
    // pour ses actions, et c'est le monde où il se trouve quand arrive le formulaire
    write_plugin(
        &dir,
        "zbatisseur",
        r#"
server.getScheduler():scheduleRepeatingTask(function()
  server.getWorld():setBlock(40, -60, 40, "minecraft:stone")
end, 1)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_form = |c: &mut Client| -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 100 && String::from_utf8_lossy(&body).contains("Menu du monde") {
                    return true;
                }
            }
        }
        false
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(600));
    steve.drain_games(Duration::from_millis(300));
    command(&mut steve, "/menu");
    assert!(
        expect_form(&mut steve),
        "formulaire reçu dans le monde principal"
    );
    command(&mut steve, "/creer");
    std::thread::sleep(Duration::from_millis(400));
    command(&mut steve, "/aller lobby");
    std::thread::sleep(Duration::from_millis(700));
    steve.drain_games(Duration::from_millis(300));
    command(&mut steve, "/menu");
    assert!(
        expect_form(&mut steve),
        "formulaire reçu dans l'autre monde"
    );
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// monde:dropItem : l'objet tombe au sol, le joueur le voit et le ramasse
#[test]
fn a_plugin_drops_an_item_on_the_ground() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-dropitem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "lacher",
        r#"
local T = { pris = "rien" }
function T:onEntityItemPickup(event)
  local it = event:getItem()
  T.pris = it.name .. ":" .. it.count .. ":" .. (it.customName or "")
end
server.registerEvents(T)
server.command("t", "essais d'objets au sol", function(args, j)
  if args[1] == "lache" then
    local x, y, z = j:getPosition()
    server.getWorld():dropItem(server.item("minecraft:stick", 3, { name = "Baton" }), x, y + 1, z, { delay = 0 })
  elseif args[1] == "bilan" then j:sendMessage("bilan " .. T.pris) end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(700));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/t lache");
    // l'objet apparaît (AddItemActor, 15) pour le joueur qui est là
    let mut vu = false;
    let until = std::time::Instant::now() + Duration::from_millis(2500);
    while std::time::Instant::now() < until && !vu {
        vu = steve
            .drain_games(Duration::from_millis(100))
            .iter()
            .any(|(id, _)| *id == 15);
    }
    assert!(vu, "l'objet lâché n'est pas apparu");
    // il tombe sur le joueur, qui le ramasse
    std::thread::sleep(Duration::from_millis(2500));
    command(&mut steve, "/t bilan");
    let mut bilan = String::new();
    let until = std::time::Instant::now() + Duration::from_millis(1500);
    while std::time::Instant::now() < until && bilan.is_empty() {
        for (id, body) in steve.drain_games(Duration::from_millis(100)) {
            let text = String::from_utf8_lossy(&body).to_string();
            if id == 9 {
                if let Some(at) = text.find("bilan ") {
                    bilan = text[at + 6..]
                        .chars()
                        .take_while(|c| c.is_ascii_graphic())
                        .collect();
                }
            }
        }
    }
    assert_eq!(bilan, "minecraft:stick:3:Baton");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// monde:dropItem rend l'objet au sol : sa position suit sa chute, il est listé par
/// monde:getDroppedItems, et objet:remove() le retire
#[test]
fn a_plugin_follows_and_removes_an_item_it_dropped() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-suivi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "suivi",
        r#"
local T = {}
server.command("t", "suivi d'un objet au sol", function(args, j)
  local w = server.getWorld()
  if args[1] == "lance" then
    local x, y, z = j:getPosition()
    T.depart = { x + 4, y + 3, z }
    T.objet = w:dropItem("minecraft:diamond", x + 4, y + 3, z, { delay = 200, motion = { 0.3, 0.2, 0 } })
    local a, b, c = T.objet:getPosition()
    j:sendMessage("lance " .. tostring(a ~= nil and math.abs(a - x - 4) < 0.01))
  elseif args[1] == "ou" then
    local a, b, c = T.objet:getPosition()
    local bouge = a ~= nil and (math.abs(a - T.depart[1]) > 0.5 or math.abs(b - T.depart[2]) > 0.5)
    j:sendMessage("ou " .. tostring(T.objet:isValid()) .. "," .. tostring(bouge) .. "," .. T.objet:getItemName() .. "," .. #w:getDroppedItems())
    T.objet:remove()
  elseif args[1] == "fin" then
    j:sendMessage("fin " .. tostring(T.objet:isValid()) .. "," .. #w:getDroppedItems())
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let reponse = |c: &mut Client, mot: &str| -> String {
        let until = std::time::Instant::now() + Duration::from_millis(2000);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                let text = String::from_utf8_lossy(&body).to_string();
                if id == 9 {
                    if let Some(at) = text.find(&format!("{} ", mot)) {
                        return text[at + mot.len() + 1..]
                            .chars()
                            .take_while(|c| c.is_ascii_graphic())
                            .collect();
                    }
                }
            }
        }
        String::new()
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/t lance");
    assert_eq!(
        reponse(&mut steve, "lance"),
        "true",
        "position de départ tout de suite"
    );
    std::thread::sleep(Duration::from_millis(1500));
    command(&mut steve, "/t ou");
    assert_eq!(reponse(&mut steve, "ou"), "true,true,minecraft:diamond,1");
    command(&mut steve, "/t fin");
    assert_eq!(reponse(&mut steve, "fin"), "false,0");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// monde:setItemLifetime : une durée courte fait disparaître l'objet, 0 le garde au sol
#[test]
fn a_plugin_sets_how_long_ground_items_last() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-duree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "duree",
        r#"
server.command("t", "duree des objets au sol", function(args, j)
  local w = server.getWorld()
  if args[1] == "court" or args[1] == "jamais" then
    w:setItemLifetime(args[1] == "court" and 40 or 0)
    local x, y, z = j:getPosition()
    w:dropItem("minecraft:diamond", x + 3, y + 1, z, { delay = 2000 })
  else
    j:sendMessage("reste " .. #w:getDroppedItems())
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let reponse = |c: &mut Client, mot: &str| -> String {
        let until = std::time::Instant::now() + Duration::from_millis(2000);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                let text = String::from_utf8_lossy(&body).to_string();
                if id == 9 {
                    if let Some(at) = text.find(&format!("{} ", mot)) {
                        return text[at + mot.len() + 1..]
                            .chars()
                            .take_while(|c| c.is_ascii_graphic())
                            .collect();
                    }
                }
            }
        }
        String::new()
    };
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    // 40 ticks : parti au bout de 3 à 4 s
    command(&mut steve, "/t court");
    command(&mut steve, "/t voir");
    assert_eq!(reponse(&mut steve, "reste"), "1");
    std::thread::sleep(Duration::from_millis(4000));
    command(&mut steve, "/t voir");
    assert_eq!(
        reponse(&mut steve, "reste"),
        "0",
        "l'objet aurait dû disparaître"
    );
    // 0 : toujours là bien après
    command(&mut steve, "/t jamais");
    std::thread::sleep(Duration::from_millis(5000));
    command(&mut steve, "/t voir");
    assert_eq!(
        reponse(&mut steve, "reste"),
        "1",
        "l'objet ne doit plus disparaître"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// creature:pathTo : la créature contourne un mur que walkTo lui ferait heurter
#[test]
fn a_plugin_creature_walks_around_a_wall() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-chemin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "chemin",
        r#"
local but
server.entities.create("essai:marcheur", { looks = "minecraft:villager", ownModel = true,
  speed = 0.3, onTick = function(c) if but then c:pathTo(but[1], but[2], but[3]) end end })
server.command("t", "", function(args, j)
  local w = server.getWorld()
  local x, y, z = j:getPosition()
  local py = y
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  if args[1] == "poser" then
    -- un mur de 9 de large, assez haut pour qu'on ne l'enjambe pas, entre la créature et son but
    for dz = -4, 4 do for dy = -1, 4 do w:setBlock(x + 4, y + dy, z + dz, "minecraft:stone") end end
    but = { x + 8.5, py, z + 0.5 }
    server.entities.spawn("essai:marcheur", x + 2.5, py, z + 0.5)
  else
    local c = (w:getEntities("essai:marcheur") or {})[1]
    local cx = c and c:getPosition()
    j:sendMessage("passe " .. tostring(cx ~= nil and cx > x + 6))
  end
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/t poser");
    // (autour du mur : une dizaine de blocs)
    let mut passe = false;
    let started = std::time::Instant::now();
    while !passe && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(1500));
        command(&mut steve, "/t ou");
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            if let Some((9, body)) = steve.poll_game(Duration::from_millis(100)) {
                if body.windows(10).any(|w| w == b"passe true") {
                    passe = true;
                }
            }
        }
    }
    assert!(passe, "la créature n'a pas contourné le mur");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// monde:setLidOpen : le couvercle reste ouvert, aussi pour un joueur arrivé après
#[test]
fn a_plugin_holds_a_chest_lid_open() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-lid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "couvercle",
        r#"
server.command("t", "essai de couvercle", function(args, j)
  local x, y, z = j:getPosition()
  local w = server.getWorld()
  w:setBlock(math.floor(x) + 2, math.floor(y), math.floor(z), "minecraft:chest")
  w:setLidOpen(math.floor(x) + 2, math.floor(y), math.floor(z))
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(700));
    let text = "/t";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    // BlockEvent (26), sorte 1 donnée 1 : le couvercle s'ouvre
    let lid_open = |c: &mut Client, ms: u64| {
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 26 && body.len() >= 2 && body[body.len() - 2..] == [2, 2] {
                    return true;
                }
            }
        }
        false
    };
    assert!(lid_open(&mut steve, 2000), "le couvercle ne s'ouvre pas");
    // un joueur arrivé ensuite le voit ouvert lui aussi, et il ne se referme pas tout seul
    let mut alex = Client::join(addr, "Alex");
    assert!(
        lid_open(&mut alex, 3500),
        "le couvercle n'est pas redit au nouveau venu"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `creature:setRiderLook(180)` : sur un siège (créature immobile), le cavalier regarde tout
/// autour ; le verrou du regard est levé tout de suite s'il est déjà assis
#[test]
fn a_seat_can_free_the_riders_look() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-regard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local Siege = { c = nil }
local attendue = false
function Siege:onPlayerChat(event)
  local j = event:getPlayer()
  local x, y, z = j:getPosition()
  local m = event:getMessage()
  if m == "assis" then
    attendue = true
    server.entities.spawn("minecraft:pig", x + 1, y, z)
  elseif m == "libre" and Siege.c then
    Siege.c:setRiderLook(180)
  end
end
function Siege:onCreatureSpawn(event)
  local c = event:getEntity()
  if attendue and c:getType() == "minecraft:pig" then
    attendue = false
    c:setStatic(true)
    c:setInvisible(true)
    c:setRider("Steve")
    Siege.c = c
  end
end
server.registerEvents(Siege)
"#;
    write_plugin(&dir, "siege", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let lock: &[u8] = &[57, 0, 0, 1, 58, 3, 3, 0, 0, 0xb4, 0x42];
    let free: &[u8] = &[57, 0, 0, 0, 58, 3, 3, 0, 0, 0, 0];
    let wait = |c: &mut Client, pat: &[u8], secs: u64| {
        let until = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < until {
            let (id, body) = c.recv_game(true);
            if id == 39 && body.windows(pat.len()).any(|w| w == pat) {
                return true;
            }
        }
        false
    };
    say(&mut c, "assis");
    assert!(
        wait(&mut c, lock, 8),
        "assis : regard d'abord verrouillé (un quart de tour)"
    );
    say(&mut c, "libre");
    assert!(
        wait(&mut c, free, 5),
        "setRiderLook(180) ne libère pas le regard"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `creature:setHitbox(l, h)` : la nouvelle boîte part tout de suite à ceux qui voient la
/// créature (SetActorData, données 53 et 54) ; `setHitbox()` rend celle de l'espèce
#[test]
fn a_plugin_can_change_a_creatures_hitbox() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-boite-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local B = { c = nil }
local attendue = false
function B:onPlayerChat(event)
  local j = event:getPlayer()
  local x, y, z = j:getPosition()
  local m = event:getMessage()
  if m == "cochon" then
    attendue = true
    server.entities.spawn("minecraft:pig", x + 1, y, z)
  elseif m == "couche" and B.c then
    B.c:setHitbox(1.5, 0.5)
  elseif m == "debout" and B.c then
    B.c:setHitbox()
  end
end
function B:onCreatureSpawn(event)
  local c = event:getEntity()
  if attendue and c:getType() == "minecraft:pig" then
    attendue = false
    c:setStatic(true)
    B.c = c
  end
end
server.registerEvents(B)
"#;
    write_plugin(&dir, "boite", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let wait = |c: &mut Client, pat: &[u8], secs: u64| {
        let until = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < until {
            let (id, body) = c.recv_game(true);
            if id == 39 && body.windows(pat.len()).any(|w| w == pat) {
                return true;
            }
        }
        false
    };
    say(&mut c, "cochon");
    std::thread::sleep(Duration::from_secs(1));
    say(&mut c, "couche");
    // hauteur 0,5 (donnée 54, flottant : type 3)
    let low: &[u8] = &[54, 3, 3, 0, 0, 0, 0x3f];
    assert!(
        wait(&mut c, low, 5),
        "setHitbox(1.5, 0.5) : hauteur 0,5 pas envoyée"
    );
    say(&mut c, "debout");
    // le cochon du jeu : 0,9 de haut
    let pig: &[u8] = &[54, 3, 3, 0x66, 0x66, 0x66, 0x3f];
    assert!(
        wait(&mut c, pig, 5),
        "setHitbox() : la boîte du cochon ne revient pas"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// `/camera` : les préréglages arrivent avec le joueur (CameraPresets, 198), la commande est
/// annoncée et envoie CameraInstruction (300) au joueur visé ; un plugin fait de même
/// (`joueur:setCamera`, `joueur:fadeCamera`), avec ses propres préréglages
#[test]
fn camera_command_and_plugin_camera() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-camera-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "camera",
        r#"
server.camera.addPreset("essai:vue", { parent = "minecraft:free", pos = {0, 100, 0}, rot = {90, 0} })
server.command("vue", "essai de caméra", function(args, j)
  if args[1] == "fondu" then
    j:fadeCamera({ fadeIn = 1, hold = 2, fadeOut = 1, color = {255, 0, 0} })
  else
    j:setCamera("essai:vue", { ease = {2, "in_out_sine"}, default = true })
  end
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let mut presets = None;
    let mut announced = false;
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until && (presets.is_none() || !announced) {
        for (id, body) in steve.drain_games(Duration::from_millis(100)) {
            if id == 198 {
                presets = Some(body);
            } else if id == 76 && body.windows(6).any(|w| w == b"camera") {
                announced = true;
            }
        }
    }
    let presets = presets.expect("CameraPresets (198) n'arrive pas à l'entrée");
    // les six préréglages du jeu, puis celui du plugin
    assert_eq!(presets[0], 7);
    assert!(presets.windows(18).any(|w| w == b"minecraft:fixed_bo"));
    assert!(presets.windows(9).any(|w| w == b"essai:vue"));
    assert!(announced, "/camera absente de la liste des commandes");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let instruction = |c: &mut Client| {
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < until {
            for (id, body) in c.drain_games(Duration::from_millis(100)) {
                if id == 300 {
                    return Some(body);
                }
            }
        }
        None
    };
    // `set minecraft:free pos ~ ~10 ~ rot 30 0` : préréglage n° 3, position, regard
    command(
        &mut steve,
        "/camera @s set minecraft:free pos 1 80 2 rot 30 0",
    );
    let p = instruction(&mut steve).expect("/camera set n'envoie rien");
    let mut want = vec![1];
    want.extend_from_slice(&3u32.to_le_bytes());
    want.extend_from_slice(&[0, 1]); // sans adoucissement ; position
    for v in [1.0f32, 80.0, 2.0, 30.0, 0.0] {
        if v == 30.0 {
            want.push(1);
        }
        want.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(&p[..want.len()], &want[..]);
    command(&mut steve, "/camera Steve clear");
    let p = instruction(&mut steve).expect("/camera clear n'envoie rien");
    assert_eq!(&p[..3], &[0, 1, 1]);
    // le plugin : préréglage ajouté (n° 6), adoucissement 16 (in_out_sine) sur 2 s, défaut
    command(&mut steve, "/vue");
    let p = instruction(&mut steve).expect("joueur:setCamera n'envoie rien");
    let mut want = vec![1];
    want.extend_from_slice(&6u32.to_le_bytes());
    want.extend_from_slice(&[1, 16]);
    want.extend_from_slice(&2.0f32.to_le_bytes());
    want.extend_from_slice(&[0, 0, 0, 0, 0, 1, 1, 0]);
    assert_eq!(&p[..want.len()], &want[..]);
    command(&mut steve, "/vue fondu");
    let p = instruction(&mut steve).expect("joueur:fadeCamera n'envoie rien");
    // set et clear absents, fondu : temps (1, 2, 1) et rouge
    let mut want = vec![0, 0, 1, 1];
    for v in [1.0f32, 2.0, 1.0] {
        want.extend_from_slice(&v.to_le_bytes());
    }
    want.push(1);
    for v in [1.0f32, 0.0, 0.0] {
        want.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(&p[..want.len()], &want[..]);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un livre et plume modifié sans fin (un paquet BookEdit par page, des milliers par
/// seconde) ne fait plus grimper la mémoire du serveur : avant, chaque modification gardait
/// une copie du livre entier (plusieurs Go en dix secondes, serveur à 7 ticks/s).
#[test]
fn a_book_edited_without_end_does_not_eat_the_memory() {
    let dir = std::env::temp_dir().join(format!("basalt-test-livre-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "Livre",
        "local T = {}\nfunction T:onPlayerJoin(e) e:getPlayer():give(\"minecraft:writable_book\", 1) end\nserver.registerEvents(T)\n",
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    let mut c = Client::join(addr, "Ecrivain");
    c.drain_games(Duration::from_millis(300));
    let before = basalt::item::label::memory();
    // Les 50 pages remplies, puis la dernière réécrite 3 000 fois
    let mut n = 0u32;
    for _ in 0..15 {
        let mut batch = Vec::new();
        for _ in 0..200 {
            let page = n.min(49) as u8;
            n += 1;
            let mut inner = Vec::new();
            write_varu32(&mut inner, 97);
            inner.extend_from_slice(&[0, 0, page * 2]);
            let text = format!("{:0>255}", n);
            write_varu32(&mut inner, text.len() as u32);
            inner.extend_from_slice(text.as_bytes());
            write_varu32(&mut batch, inner.len() as u32);
            batch.extend_from_slice(&inner);
        }
        let mut p = vec![0xfe, 0xff];
        p.extend_from_slice(&batch);
        c.send(&p);
        std::thread::sleep(Duration::from_millis(20));
    }
    // Le serveur répond toujours, et n'a gardé que quelques modifications
    assert!(c.ping().contains("MCPE"));
    let grew = basalt::item::label::memory().saturating_sub(before);
    assert!(grew < 4 * 1024 * 1024, "{} octets gardés", grew);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

/// creature:setEquipment : ceux qui voient la créature reçoivent ce qu'elle tient
/// (MobEquipment, 31) et son armure (MobArmorEquipment, 32) ; une case inconnue est refusée.
#[test]
fn a_plugin_dresses_a_creature() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-equip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "equip",
        r#"
server.entities.create("essai:garde", { looks = "minecraft:iron_golem", ownModel = true, width = 2, height = 3 })
local garde
server.command("poser", "", function(args, joueur)
  local x, y, z = joueur:getPosition()
  garde = server.entities.spawn("essai:garde", x + 3, y, z)
  garde:setStatic(true)
end)
server.command("habiller", "", function(args, joueur)
  garde:setEquipment("head", server.item("minecraft:diamond_helmet"))
  garde:setEquipment("hand", "minecraft:iron_sword")
  garde:setEquipment("offhand", "minecraft:shield")
  local ok = pcall(garde.setEquipment, garde, "dos", "minecraft:stick")
  joueur:sendMessage("case refusée " .. tostring(not ok))
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    command(&mut steve, "/poser");
    let mut id = None;
    let started = std::time::Instant::now();
    while id.is_none() && started.elapsed() < Duration::from_secs(8) {
        if let Some((13, body)) = steve.poll_game(Duration::from_millis(200)) {
            if body.windows(11).any(|w| w == b"essai:garde") {
                let mut pos = 0;
                read_varu32(&body, &mut pos).unwrap();
                id = read_varu32(&body, &mut pos);
            }
        }
    }
    let id = id.expect("le garde n'est jamais apparu");
    command(&mut steve, "/habiller");
    let (mut armure, mut main, mut refus, mut seconde) = (false, false, false, false);
    let started = std::time::Instant::now();
    while !(armure && main && refus && seconde) && started.elapsed() < Duration::from_secs(8) {
        if let Some((p, body)) = steve.poll_game(Duration::from_millis(200)) {
            let mut pos = 0;
            let quoi = if p == 31 || p == 32 {
                read_varu32(&body, &mut pos)
            } else {
                None
            };
            if quoi == Some(id) {
                // un objet non vide : son numéro (varint signé) n'est pas 0
                if p == 32 && body[pos] != 0 {
                    armure = true;
                }
                // (fenêtre 119 : la seconde main)
                if p == 31 && body[pos] != 0 && body.last() == Some(&119) {
                    seconde = true;
                } else if p == 31 && body[pos] != 0 {
                    main = true;
                }
            }
            if p == 9
                && body
                    .windows("case refusée true".len())
                    .any(|w| w == "case refusée true".as_bytes())
            {
                refus = true;
            }
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    assert!(armure, "le casque est envoyé (MobArmorEquipment)");
    assert!(main, "l'épée est envoyée (MobEquipment)");
    assert!(refus, "une case inconnue est refusée");
    assert!(
        seconde,
        "le bouclier est envoyé en seconde main (fenêtre 119)"
    );
}

#[test]
fn a_late_plugin_answer_still_formats_chat() {
    // Le fil des plugins répond après le délai d'attente du serveur (150 ms) : le message ne part
    // pas brut (« <Steve> … »), il attend la réponse et suit la mise en forme ou l'annulation.
    let dir = std::env::temp_dir().join(format!("basalt-e2e-chat-tardif-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    // Un plugin occupe le fil à chaque tick (calcul d'environ 100 ms, sous la limite de 250 ms
    // d'un appel) : l'événement de chat attend derrière lui, au-delà de l'attente du serveur.
    let occupe = r#"
server.getScheduler():scheduleRepeatingTask(function()
  local x = 0
  for i = 1, 8000000 do x = x + i end
end, 1)
"#;
    let plugin = r#"
local E = {}
function E:onPlayerChat(event)
  if event:getMessage() == "annule" then
    event:cancel()
    server.broadcast("ANNULE PAR LE PLUGIN")
  else
    event:setFormat("[Lent] {name}: {message}")
  end
end
server.registerEvents(E)
"#;
    write_plugin(&dir, "occupe", occupe).unwrap();
    write_plugin(&dir, "lent", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, text: &str| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(text.len() as u8);
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    let has = |body: &[u8], text: &[u8]| body.windows(text.len()).any(|w| w == text);
    say(&mut c, "bonjour");
    say(&mut c, "annule");
    let (mut formatted, mut cancelled, mut raw) = (false, false, false);
    let until = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        if id != 9 {
            continue;
        }
        formatted |= has(&body, b"[Lent] Steve: bonjour");
        cancelled |= has(&body, b"ANNULE PAR LE PLUGIN");
        raw |= has(&body, b"<Steve>") || has(&body, b"Steve: annule");
    }
    assert!(
        formatted,
        "le message en retard n'a pas reçu la mise en forme du plugin"
    );
    assert!(cancelled, "le plugin n'a pas vu le second message");
    assert!(
        !raw,
        "un message est parti sans attendre la réponse du plugin"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Redstone sur le vrai serveur : une machine volante bâtie par /setblock avec états de blocs
/// avance toute seule (le joueur voit les blocs bouger), et un piston qui écrase une citrouille
/// la fait tomber en objet.
#[test]
fn a_flying_machine_built_by_commands_flies_on_the_server() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-flying-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*at)?;
            *at += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let zig = |v: u64| ((v >> 1) as i64 ^ -((v & 1) as i64)) as i32;
    // Positions où un bloc a été posé (pas de l'air), et objets tombés
    let mut placed: Vec<(i32, i32, i32)> = Vec::new();
    let mut items = 0;
    let listen = |c: &mut Client, ms: u64, placed: &mut Vec<(i32, i32, i32)>, items: &mut usize| {
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            match c.poll_game(Duration::from_millis(50)) {
                Some((21, body)) => {
                    let mut at = 0;
                    if let (Some(x), Some(y), Some(z), Some(s)) = (
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                        varint(&body, &mut at),
                    ) {
                        if s != 0 {
                            placed.push((zig(x), zig(y), zig(z)));
                        }
                    }
                }
                Some((15, _)) => *items += 1,
                _ => {}
            }
        }
    };
    let y = -50;
    for (x, dy, block) in [
        (1, 0, "slime"),
        (0, 0, "slime"),
        (1, -1, "piston [\"facing_direction\"=4]"),
        (0, -1, "observer [\"minecraft:facing_direction\"=\"west\"]"),
        (2, -1, "slime"),
        (3, -1, "slime"),
        (2, 0, "sticky_piston [\"facing_direction\"=5]"),
        (3, 0, "observer [\"minecraft:facing_direction\"=\"east\"]"),
    ] {
        command(
            &mut steve,
            &format!("/setblock {} {} 5 {}", x, y + dy, block),
        );
    }
    // (8 commandes au plus par 5 secondes et par joueur)
    listen(&mut steve, 5200, &mut placed, &mut items);
    placed.clear();
    // Départ : un bloc posé puis retiré devant l'observateur arrière
    command(&mut steve, &format!("/setblock -1 {} 5 stone", y - 1));
    listen(&mut steve, 200, &mut placed, &mut items);
    command(&mut steve, &format!("/setblock -1 {} 5 air", y - 1));
    listen(&mut steve, 3000, &mut placed, &mut items);
    let furthest = placed
        .iter()
        .filter(|p| p.1 == y - 1 && p.2 == 5)
        .map(|p| p.0)
        .max()
        .unwrap_or(0);
    assert!(
        furthest >= 8,
        "la machine avance (bloc le plus loin en x = {})",
        furthest
    );
    // Un piston écrase une citrouille : elle tombe en objet
    command(&mut steve, "/setblock 20 -60 20 pumpkin");
    command(
        &mut steve,
        "/setblock 19 -60 20 piston [\"facing_direction\"=4]",
    );
    listen(&mut steve, 400, &mut placed, &mut items);
    items = 0;
    command(&mut steve, "/setblock 18 -60 20 redstone_block");
    listen(&mut steve, 1000, &mut placed, &mut items);
    assert!(items >= 1, "la citrouille tombe en objet");
    // Le serveur répond toujours
    assert!(!steve.ping().is_empty());
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// On ne court pas en arrière : le jeu qui l'annonce reçoit sa vitesse de marche (0,1) et
/// ses indicateurs sans « court ». En avançant, la course est laissée telle quelle.
#[test]
fn sprinting_backwards_is_refused() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-backsprint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    // PlayerAuthInput : position, vecteur de déplacement (de côté, avant), drapeaux
    // 25 (début de course) et 20 (court), en zigzag
    let input = |c: &mut Client, ahead: f32| {
        let mut b = vec![0u8; 8];
        for v in [0.5f32, -58.38, 0.5, 0.0, ahead] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize(32, 0);
        b.extend_from_slice(&[2, 50, 40]);
        b.resize(52, 0);
        c.game(144, &b, Some(0xff));
    };
    let movement_speed = |games: &[(u32, Vec<u8>)]| -> Option<f32> {
        games
            .iter()
            .filter(|(id, _)| *id == 29)
            .find_map(|(_, body)| {
                let at = body.windows(18).position(|w| w == b"minecraft:movement")?;
                // (valeur : troisième flottant, 4 octets après le minimum et le maximum)
                let start = at.checked_sub(1 + 24)? + 8;
                let v = f32::from_le_bytes(body[start..start + 4].try_into().ok()?);
                Some(v)
            })
    };
    steve.drain_games(Duration::from_millis(300));
    input(&mut steve, 1.0);
    let forward = steve.drain_games(Duration::from_millis(400));
    assert_eq!(
        movement_speed(&forward),
        None,
        "la course en avant est laissée au jeu"
    );
    input(&mut steve, -1.0);
    let back = steve.drain_games(Duration::from_millis(400));
    let speed = movement_speed(&back).expect("course en arrière : vitesse de marche renvoyée");
    assert!((speed - 0.1).abs() < 1e-4, "vitesse renvoyée : {}", speed);
    assert!(
        back.iter().any(|(id, _)| *id == 39),
        "indicateurs renvoyés au joueur"
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_creature_variant_is_sent_and_read_back() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-variante-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local V = {}
local attendue = false
function V:onPlayerChat(event)
  local x, y, z = event:getPlayer():getPosition()
  if event:getMessage() == "v" then
    attendue = true
    server.entities.spawn("minecraft:pig", x + 1, y, z)
  end
end
function V:onCreatureSpawn(event)
  local c = event:getEntity()
  if attendue and c:getType() == "minecraft:pig" then
    attendue = false
    c:setStatic(true)
    c:setVariant(37)
    server.broadcast("variante " .. c:getVariant())
  end
end
server.registerEvents(V)
"#;
    write_plugin(&dir, "variante", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve");
    body.push(1);
    body.extend_from_slice(b"v");
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    // donnée 2 (variante), type entier, 37 en zigzag = 74
    let entry: &[u8] = &[2, 2, 74];
    let (mut sent, mut read) = (false, false);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until && !(sent && read) {
        let (id, body) = c.recv_game(true);
        if (id == 39 || id == 13) && body.windows(entry.len()).any(|w| w == entry) {
            sent = true;
        }
        if id == 9 && body.windows(11).any(|w| w == b"variante 37") {
            read = true;
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(read, "getVariant rend la variante donnée");
    assert!(sent, "la variante part chez le joueur (donnée 2)");
}

#[test]
fn a_creature_hurt_effect_and_a_player_swim_pose_are_sent() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-blesse-nage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local V = {}
local attendue = false
function V:onPlayerChat(event)
  local j = event:getPlayer()
  local x, y, z = j:getPosition()
  if event:getMessage() == "h" then
    attendue = true
    server.entities.spawn("minecraft:pig", x + 1, y, z)
  elseif event:getMessage() == "n" then
    j:setSwimPose(true)
  end
end
function V:onCreatureSpawn(event)
  local c = event:getEntity()
  if attendue and c:getType() == "minecraft:pig" then
    attendue = false
    c:setStatic(true)
    server.getScheduler():scheduleDelayedTask(function() c:hurt() end, 10)
  end
end
server.registerEvents(V)
"#;
    write_plugin(&dir, "blesse", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let say = |c: &mut Client, m: &[u8]| {
        let mut body = vec![0u8, 1, 1, 5];
        body.extend_from_slice(b"Steve");
        body.push(m.len() as u8);
        body.extend_from_slice(m);
        body.extend_from_slice(&[0, 0, 0]);
        c.game(9, &body, Some(0xff));
    };
    say(&mut c, b"h");
    // ActorEvent (27) : identifiant, puis l'évènement 2 (coup reçu)
    let mut hurt = false;
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < until && !hurt {
        let (id, body) = c.recv_game(true);
        if id == 27 && body.len() >= 2 && body.iter().skip(1).take(10).any(|b| *b == 2) {
            hurt = true;
        }
    }
    std::thread::sleep(Duration::from_millis(5200));
    say(&mut c, b"n");
    // SetActorData (39) de ses indicateurs (donnée 0, entier long) avec le bit 57 (nage)
    let mut swim = false;
    // … et la zone de coups d'un nageur : donnée 54 (hauteur, flottant) à 0,6
    let mut low_box = false;
    let low: Vec<u8> = [54u8, 3, 3]
        .into_iter()
        .chain(0.6f32.to_le_bytes())
        .collect();
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < until && !(swim && low_box) {
        let (id, body) = c.recv_game(true);
        if id == 39 && body.windows(low.len()).any(|w| w == low.as_slice()) {
            low_box = true;
        }
        if id == 39 {
            // donnée 0 de type 7 (long, zigzag) : on décode le varint qui suit [0, 7]
            if let Some(p) = body.windows(2).position(|w| w == [0, 7]) {
                let (mut v, mut s) = (0u64, 0);
                for b in &body[p + 2..] {
                    v |= ((b & 0x7f) as u64) << s;
                    s += 7;
                    if b & 0x80 == 0 {
                        break;
                    }
                }
                let flags = ((v >> 1) as i64) ^ -((v & 1) as i64);
                if flags & (1 << 57) != 0 {
                    swim = true;
                }
            }
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        hurt,
        "creature:hurt envoie l'évènement « coup reçu » à ceux qui la voient"
    );
    assert!(
        swim,
        "joueur:setSwimPose(true) lui envoie l'indicateur « nage »"
    );
    assert!(
        low_box,
        "joueur:setSwimPose(true) baisse sa zone de coups à celle d'un nageur (0,6)"
    );
}

#[test]
fn a_creature_variant_given_at_spawn_reaches_the_player() {
    let dir = std::env::temp_dir().join(format!(
        "basalt-e2e-variante-tout-de-suite-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
local V = {}
function V:onPlayerChat(event)
  local x, y, z = event:getPlayer():getPosition()
  if event:getMessage() == "v" then
    local c = server.entities.spawn("minecraft:pig", x + 1, y, z)
    c:setStatic(true)
    c:setViewDistance(128)
    c:setEquipment("hand", nil)
    c:setVariant(37)
  end
end
server.registerEvents(V)
"#;
    write_plugin(&dir, "variante2", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve");
    body.push(1);
    body.extend_from_slice(b"v");
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    let entry: &[u8] = &[2, 2, 74];
    let mut seen = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        if (id == 39 || id == 13) && body.windows(entry.len()).any(|w| w == entry) {
            seen.push(id);
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("VARIANTE VUE DANS : {:?}", seen);
    assert!(
        !seen.is_empty(),
        "la variante donnée juste après spawn part chez le joueur"
    );
}

#[test]
fn a_custom_creature_variant_reaches_the_player() {
    let dir =
        std::env::temp_dir().join(format!("basalt-e2e-variante-propre-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    let plugin = r#"
server.entities.create("essai:bot", { looks = "minecraft:vindicator", ownModel = true, health = 20, hostile = false, speed = 0.3, width = 0.6, height = 1.8, drops = {}, xp = 0 })
local V = {}
function V:onPlayerChat(event)
  local x, y, z = event:getPlayer():getPosition()
  if event:getMessage() == "v" then
    local c = server.entities.spawn("essai:bot", x + 1, y, z)
    c:setViewDistance(512)
    c:setEquipment("hand", nil)
    c:setVariant(37)
    c:setNameTag("§r§1")
  end
end
server.registerEvents(V)
"#;
    write_plugin(&dir, "variante3", plugin).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut c = Client::join(addr, "Steve");
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < until {
        c.recv_game(true);
    }
    let mut body = vec![0u8, 1, 1, 5];
    body.extend_from_slice(b"Steve");
    body.push(1);
    body.extend_from_slice(b"v");
    body.extend_from_slice(&[0, 0, 0]);
    c.game(9, &body, Some(0xff));
    let entry: &[u8] = &[2, 2, 74];
    let mut seen = Vec::new();
    let mut adds = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < until {
        let (id, body) = c.recv_game(true);
        if id == 13 && body.windows(9).any(|w| w == b"essai:bot") {
            adds.push(body.len());
        }
        if (id == 39 || id == 13) && body.windows(entry.len()).any(|w| w == entry) {
            seen.push(id);
        }
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("AJOUTS : {:?} ; VARIANTE VUE DANS : {:?}", adds, seen);
    assert!(
        !adds.is_empty(),
        "la créature propre apparaît chez le joueur"
    );
    assert!(!seen.is_empty(), "sa variante part chez le joueur");
}

/// Un plugin qui répond en retard à InventoryOpenEvent (fil occupé) ne laisse plus le coffre
/// s'ouvrir sans lui : la demande attend sa réponse et l'écran ne s'ouvre que s'il ne l'a pas
/// annulée. Elle est abandonnée si le joueur s'éloigne pendant l'attente.
#[test]
fn a_late_plugin_answer_still_guards_a_chest() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-coffre-tardif-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    // Un plugin occupe le fil à chaque tick : l'événement attend derrière lui, au-delà de
    // l'attente du serveur (150 ms)
    let occupe = r#"
server.getScheduler():scheduleRepeatingTask(function()
  local x = 0
  for i = 1, 8000000 do x = x + i end
end, 1)
"#;
    let garde = r#"
local ferme = true
local E = {}
function E:onInventoryOpen(event)
  -- (réponse toujours en retard : 180 ms, plus que les 150 ms d'attente du serveur et moins
  -- que la limite de 250 ms d'un appel ; sans cela, un événement qui tombe entre deux tâches
  -- du plugin « occupe » répond à temps, et le coffre s'ouvre tout de suite)
  local t = server.clock()
  while server.clock() - t < 0.18 do end
  if ferme then event:cancel() end
end
server.registerEvents(E)
server.command("garde", "ouvre ou ferme", function(args)
  ferme = args[1] == "ferme"
end)
"#;
    write_plugin(&dir, "occupe", occupe).unwrap();
    write_plugin(&dir, "garde", garde).unwrap();
    if !PluginManager::new(&dir).available() {
        return;
    }
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    // Clic droit sur le coffre en 1 -59 1 (voir `a_plugin_menu_opened_from_a_chest_animates_its_lid`)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/setblock 1 -59 1 chest");
    steve.wait_for(21);
    let opened = |c: &mut Client, secs: u64| {
        let until = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < until {
            if c.recv_game(true).0 == 46 {
                return true;
            }
        }
        false
    };

    // Sur une machine très chargée, le serveur peut ne se réveiller qu'après la réponse de
    // 180 ms (elle compte alors comme à l'heure), ou le chien de garde de 250 ms couper le
    // plugin avant son refus : l'écran s'ouvre alors sans que ce soit une faute. Une
    // vérification ne compte comme échouée qu'après trois ouvertures de suite.
    let close = |c: &mut Client| {
        c.game(47, &[2, 0, 0], Some(0xff));
        std::thread::sleep(Duration::from_millis(300));
    };

    // Le plugin refuse, en retard : l'écran ne s'ouvre pas
    let mut refused = false;
    for _ in 0..3 {
        steve.game(30, &click, Some(0xff));
        if !opened(&mut steve, 3) {
            refused = true;
            break;
        }
        close(&mut steve);
    }
    assert!(
        refused,
        "le coffre s'est ouvert sans attendre le refus du plugin"
    );

    // Le plugin laisse faire, en retard : l'écran s'ouvre quand même
    command(&mut steve, "/garde ouvre");
    std::thread::sleep(Duration::from_millis(500));
    steve.game(30, &click, Some(0xff));
    assert!(
        opened(&mut steve, 5),
        "le coffre accepté ne s'est pas ouvert"
    );
    close(&mut steve);

    // Le joueur s'éloigne pendant l'attente : la demande est abandonnée. Le clic et le /tp
    // partent dans le même lot, pour que le /tp arrive avant la réponse du plugin même si le
    // test est ralenti entre deux envois (machine chargée)
    let mut lot = vec![0xfe, 0xff];
    for (id, body) in [
        (30u32, click.clone()),
        (77, {
            let text = "/tp Steve 100 -59 100";
            let mut body = vec![text.len() as u8];
            body.extend_from_slice(text.as_bytes());
            body.extend_from_slice(&[0, 0, 0]);
            body
        }),
    ] {
        let mut inner = Vec::new();
        write_varu32(&mut inner, id);
        inner.extend_from_slice(&body);
        write_varu32(&mut lot, inner.len() as u32);
        lot.extend_from_slice(&inner);
    }
    // (retour à la place d'où le clic enregistré a été fait)
    let back = (0.5, -60.0, 0.5);
    let mut abandoned = false;
    for _ in 0..3 {
        steve.send(&lot);
        if !opened(&mut steve, 3) {
            abandoned = true;
            break;
        }
        // (ouvert avant le /tp : on revient près du coffre et on recommence)
        close(&mut steve);
        command(
            &mut steve,
            &format!("/tp Steve {} {} {}", back.0, back.1, back.2),
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        abandoned,
        "le coffre s'est ouvert chez un joueur parti loin"
    );

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// creature:pathTo vers un point hors d'atteinte (au-delà de 40 blocs, en l'air) depuis un
/// enclos ouvert dans son dos : le chemin partiel la fait sortir et contourner, au lieu de
/// marcher tout droit contre le mur du fond.
#[test]
fn a_plugin_creature_walks_out_toward_a_far_unreachable_point() {
    let dir =
        std::env::temp_dir().join(format!("basalt-e2e-chemin-partiel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "chemin",
        r#"
local but
server.entities.create("essai:marcheur", { looks = "minecraft:villager", ownModel = true,
  speed = 0.3, onTick = function(c) if but then c:pathTo(but[1], but[2], but[3]) end end })
server.command("t", "", function(args, j)
  local w = server.getWorld()
  local x, y, z = j:getPosition()
  local py = y
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  if args[1] == "poser" then
    -- un enclos en U, ouvert vers -x : mur du fond en x + 4, côtés en z - 4 et z + 4
    for dy = -1, 4 do
      for dz = -4, 4 do w:setBlock(x + 4, y + dy, z + dz, "minecraft:stone") end
      for dx = -2, 4 do
        w:setBlock(x + dx, y + dy, z - 4, "minecraft:stone")
        w:setBlock(x + dx, y + dy, z + 4, "minecraft:stone")
      end
    end
    but = { x + 70.5, py + 10, z + 0.5 }
    server.entities.spawn("essai:marcheur", x + 2.5, py, z + 0.5)
  else
    local c = (w:getEntities("essai:marcheur") or {})[1]
    local cx = c and c:getPosition()
    j:sendMessage("passe " .. tostring(cx ~= nil and cx > x + 8))
  end
end)
"#,
    )
    .unwrap();
    let command = |c: &mut Client, text: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    steve.walk_to(0.5, 0.5);
    std::thread::sleep(Duration::from_millis(500));
    steve.drain_games(Duration::from_millis(200));
    command(&mut steve, "/t poser");
    let mut passe = false;
    let started = std::time::Instant::now();
    while !passe && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(1500));
        command(&mut steve, "/t ou");
        let until = std::time::Instant::now() + Duration::from_millis(1500);
        while std::time::Instant::now() < until {
            if let Some((9, body)) = steve.poll_game(Duration::from_millis(100)) {
                if body.windows(10).any(|w| w == b"passe true") {
                    passe = true;
                }
            }
        }
    }
    assert!(passe, "la créature est restée dans l'enclos");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un totem qui sauve d'un coup mortel : le jeu ne doit jamais recevoir une vie à 0, sinon il
/// passe en écran de réapparition et le demi-cœur rendu par le totem ne l'en sort plus.
#[test]
fn totem_never_sends_zero_health() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-totem-zero-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    write_plugin(
        &dir,
        "totem",
        r#"
local T = {}
function T:onPlayerJoin(event)
  local p = event:getPlayer()
  p:setGamemode(0)
  p:setItemInHand("minecraft:totem_of_undying", 1)
end
function T:onPlayerChat(event)
  if event:getMessage() == "coup" then event:getPlayer():damage(100) end
  event:cancel()
end
server.registerEvents(T)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let value = |body: &[u8], name: &str| -> Option<f32> {
        let at = body
            .windows(name.len())
            .position(|w| w == name.as_bytes())?;
        let start = at.checked_sub(1 + 24)?;
        Some(f32::from_le_bytes(
            body[start + 8..start + 12].try_into().unwrap(),
        ))
    };
    std::thread::sleep(Duration::from_millis(800));
    let mut body = vec![0u8, 1, 1];
    body.push(5);
    body.extend_from_slice(b"Steve");
    body.push(4);
    body.extend_from_slice(b"coup");
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(9, &body, Some(0xff));
    let mut saved = false;
    for _ in 0..600 {
        let (id, body) = steve.recv_game(true);
        if id != 29 {
            continue;
        }
        let h = value(&body, "minecraft:health");
        assert_ne!(h, Some(0.0), "vie à 0 envoyée avant que le totem ne sauve");
        if h == Some(1.0) {
            saved = true;
            break;
        }
    }
    assert!(saved, "le totem rend un demi-cœur");
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
}

/// Totem tenu en seconde main : il sauve, puis la seconde main vide est renvoyée au joueur
/// (le jeu ne le retire pas de lui-même de l'écran).
#[test]
fn totem_in_the_offhand_disappears_once_used() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-totem-offhand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("world")).unwrap();
    write_plugin(
        &dir,
        "totem",
        r#"
local T = {}
function T:onPlayerJoin(event)
  local p = event:getPlayer()
  p:setGamemode(0)
  p:getOffHandInventory():setItem(0, server.item("minecraft:totem_of_undying", 1))
end
function T:onPlayerChat(event)
  if event:getMessage() == "coup" then event:getPlayer():damage(100) end
  event:cancel()
end
server.registerEvents(T)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(800));
    let _ = steve.drain_games(Duration::from_millis(200));
    let mut body = vec![0u8, 1, 1];
    body.push(5);
    body.extend_from_slice(b"Steve");
    body.push(4);
    body.extend_from_slice(b"coup");
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(9, &body, Some(0xff));
    // InventoryContent (49) de la seconde main (fenêtre 119) après le coup : la case est vide
    let mut renvoyee = false;
    let debut = std::time::Instant::now();
    while !renvoyee && debut.elapsed() < Duration::from_secs(5) {
        if let Some((49, body)) = steve.poll_game(Duration::from_millis(50)) {
            renvoyee = body.first() == Some(&119);
        }
    }
    assert!(
        renvoyee,
        "la seconde main vidée par le totem est renvoyée au joueur"
    );
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
}

/// Seconde main : avec une épée en main et des blocs dans l'autre (donnés par `/replaceitem`),
/// un clic droit sur un bloc pose un bloc de la seconde main, pour un rush, seulement si un
/// plugin l'a permis (`joueur:setOffhandPlacing`).
#[test]
fn blocks_are_placed_from_the_offhand() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-seconde-main-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "seconde",
        r#"
server.command("pose", "pose un bloc", function(args, joueur)
  server.getWorld():setBlock(1, -59, 1, args[1])
end)
server.command("rush", "pose depuis la seconde main", function(args, joueur)
  joueur:setOffhandPlacing(args[1] == "oui")
  joueur:sendMessage("rush " .. tostring(joueur:getOffhandPlacing()))
end)
server.command("voisins", "compte la pierre autour du bloc et dans la seconde main", function(args, joueur)
  local w, n = server.getWorld(), 0
  for _, d in ipairs({ {1,0,0}, {-1,0,0}, {0,1,0}, {0,-1,0}, {0,0,1}, {0,0,-1} }) do
    if w:getBlock(1 + d[1], -59 + d[2], 1 + d[3]).state == server.blockState("minecraft:stone") then n = n + 1 end
  end
  joueur:sendMessage("pierre " .. n .. " main2 " .. joueur:getOffHandInventory():getItem(0):getCount())
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..60 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ({:?})", needle, seen);
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/gamemode survival");
    command(&mut steve, "/clear");
    command(
        &mut steve,
        "/replaceitem entity @s slot.hotbar 0 diamond_sword",
    );
    expect_text(&mut steve, "remplacée par diamond_sword");
    command(
        &mut steve,
        "/replaceitem entity @s slot.weapon.offhand 0 stone 5",
    );
    expect_text(&mut steve, "remplacée par stone * 5");
    command(&mut steve, "/pose minecraft:dirt");
    std::thread::sleep(Duration::from_millis(500));
    // Pas en vanilla : sans l'accord d'un plugin, rien n'est posé
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/voisins");
    expect_text(&mut steve, "pierre 0 main2 5");
    // (le jeu n'accepte que 8 commandes par 5 secondes et par joueur)
    std::thread::sleep(Duration::from_millis(5200));
    command(&mut steve, "/rush oui");
    expect_text(&mut steve, "rush true");
    std::thread::sleep(Duration::from_millis(200));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/voisins");
    expect_text(&mut steve, "pierre 1 main2 4");
    // keep : une case occupée n'est pas remplacée
    command(
        &mut steve,
        "/replaceitem entity @s slot.weapon.offhand 0 keep dirt 3",
    );
    expect_text(&mut steve, "déjà occupée");
    stop.store(true, Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Objet de plugin qui pose un bloc (`block`) et se range dans la seconde main (`offHand`) :
/// une épée en main, il pose son bloc depuis la seconde main comme un objet-bloc du jeu.
#[test]
fn a_plugin_item_places_its_block_from_the_offhand() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-objet-bloc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(
        &dir,
        "objetbloc",
        r#"
server.items.create("essai:planches", { name = "Planches", icon = "planks_oak", offHand = true, block = "oak_planks" })
server.command("prepare", "planches en seconde main", function(args, joueur)
  server.getWorld():setBlock(1, -59, 1, "minecraft:dirt")
  joueur:getOffHandInventory():setItem(0, server.item("essai:planches", 5))
  joueur:setOffhandPlacing(true)
  joueur:sendMessage("pret")
end)
server.command("voisins", "compte les planches autour du bloc", function(args, joueur)
  local w, n = server.getWorld(), 0
  for _, d in ipairs({ {1,0,0}, {-1,0,0}, {0,1,0}, {0,-1,0}, {0,0,1}, {0,0,-1} }) do
    if w:getBlock(1 + d[1], -59 + d[2], 1 + d[3]).state == server.blockState("minecraft:oak_planks") then n = n + 1 end
  end
  joueur:sendMessage("planches " .. n .. " main2 " .. joueur:getOffHandInventory():getItem(0):getCount())
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let command = |c: &mut Client, text: &str| {
        let mut body = vec![text.len() as u8];
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(&[0, 0, 0]);
        c.game(77, &body, Some(0xff));
    };
    let expect_text = |c: &mut Client, needle: &str| {
        let mut seen = Vec::new();
        for _ in 0..60 {
            let text = String::from_utf8_lossy(&c.wait_for(9)).to_string();
            if text.contains(needle) {
                return;
            }
            seen.push(text);
        }
        panic!("message « {} » jamais reçu ({:?})", needle, seen);
    };
    // Clic droit relevé avec le vrai jeu (1.26.65), sur le bloc (1, -59, 1)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    let mut steve = Client::join(addr, "Steve");
    command(&mut steve, "/gamemode survival");
    command(&mut steve, "/clear");
    command(
        &mut steve,
        "/replaceitem entity @s slot.hotbar 0 diamond_sword",
    );
    expect_text(&mut steve, "remplacée par diamond_sword");
    command(&mut steve, "/prepare");
    expect_text(&mut steve, "pret");
    std::thread::sleep(Duration::from_millis(300));
    steve.drain_games(Duration::from_millis(200));
    steve.game(30, &click, Some(0xff));
    std::thread::sleep(Duration::from_millis(300));
    command(&mut steve, "/voisins");
    expect_text(&mut steve, "planches 1 main2 4");
    stop.store(true, Ordering::SeqCst);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Beaucoup de blocs posés d'un coup par un plugin (plus de 512) partent tout de suite, un
/// paquet par sous-chunk touché (UpdateSubChunkBlocks), au lieu de renvoyer les chunks entiers
/// par la file d'envoi (ils arrivaient plusieurs ticks plus tard : le joueur voyait encore
/// l'ancien sol).
#[test]
fn a_big_edit_is_sent_by_sub_chunk() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-souschunk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        &dir,
        "souschunk",
        r#"
server.command("piste", "pose une piste de 32 × 32 × 2", function(args, joueur)
  local x, y, z = joueur:getPosition()
  x, y, z = math.floor(x) - 16, math.floor(y) - 1, math.floor(z) - 16
  local rouge, bleu = server.blockState("minecraft:red_concrete"), server.blockState("minecraft:blue_concrete")
  local cells = {}
  for dx = 0, 31 do
    for dz = 0, 31 do
      for dy = 0, 1 do
        cells[#cells + 1] = x + dx
        cells[#cells + 1] = y + 3 * dy
        cells[#cells + 1] = z + dz
        cells[#cells + 1] = (dx + dz) % 2 == 0 and rouge or bleu
      end
    end
  end
  server.getWorld():setBlocks(cells)
  joueur:sendMessage("posee " .. rouge .. " " .. bleu)
end)
"#,
    )
    .unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    std::thread::sleep(Duration::from_millis(1500));
    steve.drain_games(Duration::from_millis(500));
    let text = "/piste";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    steve.game(77, &body, Some(0xff));
    let (mut entries, mut packets, mut chunks, mut singles) = (0usize, 0, 0, 0);
    let mut states = std::collections::HashSet::new();
    let until = std::time::Instant::now() + Duration::from_millis(1500);
    while std::time::Instant::now() < until {
        for (id, body) in steve.drain_games(Duration::from_millis(100)) {
            match id {
                172 => {
                    packets += 1;
                    let mut p = 0;
                    let sub: Vec<i32> = (0..3)
                        .map(|_| basalt::bedrock::read_vari32(&body, &mut p).unwrap())
                        .collect();
                    let n = read_varu32(&body, &mut p).unwrap();
                    for _ in 0..n {
                        let pos: Vec<i32> = (0..3)
                            .map(|_| basalt::bedrock::read_vari32(&body, &mut p).unwrap())
                            .collect();
                        assert_eq!(
                            (pos[0] >> 4, pos[1] >> 4, pos[2] >> 4),
                            (sub[0], sub[1], sub[2]),
                            "un bloc hors de son sous-chunk"
                        );
                        states.insert(read_varu32(&body, &mut p).unwrap());
                        let _flags = read_varu32(&body, &mut p).unwrap();
                        let mut synced = 0;
                        while body[p] & 0x80 != 0 {
                            p += 1;
                            synced += 1;
                            assert!(synced < 10);
                        }
                        p += 1;
                        let _kind = read_varu32(&body, &mut p).unwrap();
                        entries += 1;
                    }
                    assert_eq!(read_varu32(&body, &mut p), Some(0), "couche 1 non vide");
                    assert_eq!(p, body.len(), "paquet mal formé");
                }
                58 => chunks += 1,
                21 => singles += 1,
                _ => {}
            }
        }
    }
    assert_eq!(
        entries, 2048,
        "{packets} paquets par sous-chunk, {entries} blocs"
    );
    assert_eq!(states.len(), 2, "états reçus : {states:?}");
    assert_eq!(chunks, 0, "les chunks entiers ont encore été renvoyés");
    assert_eq!(singles, 0, "des blocs envoyés un par un");
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Plugin des tests d'objets « tels qu'ils étaient » : une épée usée, enchantée et nommée,
/// mise dans un coffre ou dans la main, puis relue dans l'inventaire du joueur.
const SWORD_PLUGIN: &str = r#"
local function epee()
  return server.item("minecraft:diamond_sword", 1, { damage = 1000, enchantments = { sharpness = 3 }, customName = "Lame" })
end
server.command("poser", "pose le coffre", function()
  server.getWorld():setBlock(1, -59, 1, "minecraft:chest")
end)
server.command("remplir", "met l'épée dans le coffre", function()
  server.getWorld():getTile(1, -59, 1):getInventory():setItem(0, epee())
end)
server.command("tenir", "met l'épée en main", function(args, joueur)
  joueur:getInventory():setItem(0, epee())
end)
server.command("plein", "remplit le sac", function(args, joueur)
  local inv = joueur:getInventory()
  for i = 0, 35 do inv:setItem(i, server.item("minecraft:stone", 64)) end
end)
server.command("vider", "vide une case", function(args, joueur)
  joueur:getInventory():setItem(tonumber(args[1]) or 0, server.air())
end)
server.command("toutvider", "vide le sac", function(args, joueur)
  joueur:getInventory():clearAll()
end)
server.command("jeter", "jette deux épées au même endroit", function()
  local w = server.getWorld()
  w:dropItem(epee(), 3.5, -59.5, 3.5, { delay = 60 })
  w:dropItem(server.item("minecraft:diamond_sword", 1, { damage = 1500 }), 3.5, -59.5, 3.5, { delay = 60 })
end)
server.command("figer", "fige l'allay", function()
  for _, c in ipairs(server.getWorld():getEntities()) do
    if string.find(tostring(c:getType()), "allay") then
      c:setStatic(true)
      c:teleport(0.5, -60, 0.5)
    end
  end
end)
server.command("lire", "lit les épées du sac", function(args, joueur)
  local n, seen = 0, ""
  local inv = joueur:getInventory()
  for i = 0, 35 do
    local it = inv:getItem(i)
    if it.name == "minecraft:diamond_sword" then
      n = n + 1
      seen = seen .. " " .. it:getDamage() .. "/" .. it:getEnchantmentLevel("sharpness") .. "/" .. it.customName
    end
  end
  joueur:sendMessage("epees " .. n .. seen)
end)
"#;

/// Envoie une commande au serveur et attend la réponse « epees … » de `/lire` (au plus 10 s).
fn read_swords(c: &mut Client) -> String {
    let text = "/lire";
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        if let Some((9, body)) = c.poll_game(Duration::from_millis(200)) {
            let said = String::from_utf8_lossy(&body).to_string();
            if let Some(at) = said.find("epees ") {
                return said[at..].trim_end_matches('\0').to_string();
            }
        }
    }
    panic!("réponse de /lire jamais reçue");
}

/// Attend que `/lire` réponde ce qui est attendu (un objet au sol met un instant à être
/// ramassé), et rend la dernière réponse.
fn swords_become(c: &mut Client, expected: &str) -> String {
    let mut last = String::new();
    for _ in 0..12 {
        last = read_swords(c);
        if last.contains(expected) {
            break;
        }
        // (8 commandes au plus en 5 secondes par joueur)
        std::thread::sleep(Duration::from_millis(700));
    }
    last
}

/// Commande tapée par un joueur des tests d'objets, au rythme permis (8 en 5 secondes).
fn slow_command(c: &mut Client, text: &str) {
    let mut body = vec![text.len() as u8];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[0, 0, 0]);
    c.game(77, &body, Some(0xff));
    std::thread::sleep(Duration::from_millis(700));
}

/// Serveur des tests d'objets : Steve, opérateur, avec le plugin de l'épée, sac vide et coffre
/// posé en 1 -59 1 qui contient l'épée.
fn sword_server(
    tag: &str,
) -> (
    PathBuf,
    Client,
    Arc<AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(&dir, "epee", SWORD_PLUGIN).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    slow_command(&mut steve, "/toutvider");
    slow_command(&mut steve, "/poser");
    slow_command(&mut steve, "/remplir");
    assert_eq!(read_swords(&mut steve), "epees 0");
    (dir, steve, stop, handle)
}

/// AUD-01 (audit du 19/12) : un coffre cassé rend ses objets tels qu'ils y étaient rangés
/// (avant : réduits à leur numéro, un outil usé ressortait neuf, sans enchantement ni nom).
#[test]
fn a_broken_chest_gives_back_its_items_as_they_were() {
    let (dir, mut steve, stop, handle) = sword_server("broken-chest");
    // PlayerAuthInput avec PerformItemInteraction : casser (2) le bloc 1 -59 1, face 1
    let mut b = vec![0u8; 8];
    for v in [0.5f32, -58.38, 0.5] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.resize(32, 0);
    b.extend_from_slice(&[1, 68]); // un drapeau : 34 (zigzag)
    b.extend_from_slice(&[0, 0, 0]); // saisie, mode, modèle d'interaction
    b.extend_from_slice(&[0; 8]); // rotation d'interaction
    b.push(0); // tick
    b.extend_from_slice(&[0; 12]); // vitesse
    b.extend_from_slice(&[1, 0, 0, 0]); // transaction : présente, sans cases ni actions
    b.extend_from_slice(&[4, 0, 2, 117, 2, 1]); // casser, origine, x 1, y -59, z 1, face
    steve.game(144, &b, Some(0xff));
    std::thread::sleep(Duration::from_millis(500));
    steve.walk_to(1.5, 1.5);
    assert_eq!(swords_become(&mut steve, "epees 1"), "epees 1 1000/3/Lame");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// AUD-03 (audit du 19/12) : ce que tient la souris à la fermeture d'un écran, sac plein, tombe
/// aux pieds du joueur (avant : il disparaissait).
#[test]
fn a_full_bag_does_not_swallow_what_the_cursor_holds() {
    let (dir, mut steve, stop, handle) = sword_server("full-bag");
    // Clic droit sur le coffre en 1 -59 1 (relevé du jeu, comme a_chest_opens_and_keeps_what_is_put_in_it)
    let click: Vec<u8> = {
        let hex = "0000020100010000001afe01000000cbced3b4020a0000000000000000000000000000000000000001\
                   027502\
                   0100001afe01000000cbced3b4020a000000000000000000000000003f1c8569c20000003f8009653f0000803f0031153ed9f6edc5030100";
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    // L'épée passe du coffre à la souris, le sac se remplit, le coffre est fermé
    steve.game(30, &click, Some(0xff));
    steve.wait_for(46);
    let mut take = vec![1, 0x09, 1, 1, 0, 1];
    take.extend_from_slice(&[7, 0, 0, 0, 0, 0, 0]);
    take.extend_from_slice(&[59, 0, 0, 0, 0, 0, 0]);
    take.extend_from_slice(&[0, 0, 0, 0, 0]);
    steve.game(147, &take, Some(0xff));
    let answer = steve.wait_for(148);
    assert_eq!(
        &answer[..3],
        &[1, 0, 0x09],
        "prise refusée : {:02x?}",
        answer
    );
    slow_command(&mut steve, "/plein");
    steve.game(47, &[2, 0, 0], Some(0xff));
    steve.wait_for(47);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        read_swords(&mut steve),
        "epees 0",
        "l'épée n'a nulle part où aller"
    );
    // Une case libérée : l'épée restée au sol est ramassée, intacte
    slow_command(&mut steve, "/vider 5");
    assert_eq!(swords_become(&mut steve, "epees 1"), "epees 1 1000/3/Lame");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// AUD-02 et AUD-06 (audit du 19/12) : un allay rend l'objet qu'on lui a confié tel qu'il l'a
/// reçu (avant : réduit à son nom, un outil usé confié puis repris ressortait neuf), même
/// après un redémarrage du serveur (avant : l'objet était perdu au rechargement).
#[test]
fn an_allay_gives_back_the_item_as_it_was_given() {
    let dir = std::env::temp_dir().join(format!("basalt-e2e-allay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ops.txt"), "steve\n").unwrap();
    write_plugin(&dir, "epee", SWORD_PLUGIN).unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    slow_command(&mut steve, "/gamemode survival");
    slow_command(&mut steve, "/toutvider");
    slow_command(&mut steve, "/summon allay ~1 ~ ~1");
    // L'allay montré au joueur, et figé près de lui : ce qu'il rend tombe à sa portée
    let find_allay = |c: &mut Client| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Some((13, body)) = c.poll_game(Duration::from_millis(300)) {
                if body.windows(15).any(|w| w == b"minecraft:allay") {
                    slow_command(c, "/figer");
                    return body[1];
                }
            }
        }
        panic!("l'allay n'est pas montré");
    };
    let click = |c: &mut Client, allay: u8| {
        let mut b = vec![0x00, 0x03, 0x00, allay, 0x00];
        b.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        c.game(30, &b, Some(0xff));
        std::thread::sleep(Duration::from_millis(300));
    };
    let allay = find_allay(&mut steve);
    // L'épée lui est confiée (elle quitte la main)
    slow_command(&mut steve, "/tenir");
    click(&mut steve, allay);
    assert_eq!(swords_become(&mut steve, "epees 0"), "epees 0");
    // AUD-06 : le serveur redémarre ; l'allay la garde (avant : perdue au rechargement, sa
    // liste d'objets étant taillée pour une monture)
    drop(steve);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let (addr, stop, handle) = start(&dir);
    std::thread::sleep(Duration::from_millis(500));
    let mut steve = Client::join(addr, "Steve");
    let allay = find_allay(&mut steve);
    // Reprise main vide : rendue telle qu'elle a été confiée
    click(&mut steve, allay);
    assert_eq!(swords_become(&mut steve, "epees 1"), "epees 1 1000/3/Lame");

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// AUD-05 (audit du 19/12) : deux objets au sol ne fusionnent que s'ils sont pareils en tout
/// (avant : seul le numéro comptait ; une épée cassée posée près d'une épée enchantée devenait
/// une seconde épée enchantée et neuve, et des objets qui ne s'empilent pas s'empilaient).
#[test]
fn different_items_on_the_ground_do_not_merge() {
    let (dir, mut steve, stop, handle) = sword_server("ground-kinds");
    slow_command(&mut steve, "/jeter");
    // (le temps qu'elles tombent, se posent et puissent fusionner)
    std::thread::sleep(Duration::from_millis(1500));
    steve.walk_to(1.5, 1.5);
    steve.walk_to(2.5, 2.5);
    steve.walk_to(3.5, 3.5);
    let seen = swords_become(&mut steve, "epees 2");
    assert!(
        seen.starts_with("epees 2 ") && seen.contains("1000/3/Lame") && seen.contains("1500/0/"),
        "{}",
        seen
    );
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
