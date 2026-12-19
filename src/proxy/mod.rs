//! Proxy Basalt (`basalt proxy`) : une seule adresse pour tout un réseau de serveurs Basalt,
//! et des transferts entre serveurs sans écran de chargement.
//!
//! Les joueurs se connectent au proxy par NetherNet, comme à un serveur. Le proxy vérifie
//! leur compte Xbox (offre de connexion signée, puis login lié à la même clé), puis ouvre pour
//! chacun une liaison signée vers un serveur Basalt (voir `network/proxy_link.rs`), qui reçoit
//! son identité vérifiée, sa vraie adresse et son numéro d'entité.
//!
//! Les serveurs placés derrière (`proxy.enabled` et `proxy.only` dans basalt.yml) ne sont plus
//! joignables en direct : impossible de contourner le proxy ou de se faire passer pour un autre
//! joueur sans le secret partagé.
//!
//! Le proxy ne décode pas le jeu : il passe les lots tels quels. Les plugins, les bans et les
//! limites de chaque serveur s'appliquent donc comme sans proxy. Le proxy ajoute ses propres
//! protections en amont : demandes de connexion limitées par adresse, connexions par adresse,
//! un seul exemplaire de chaque compte, délai pour se connecter, débit par joueur.
//!
//! Réglages : `proxy.yml` (créé au premier démarrage). Commandes de la console : `list`,
//! `servers`, `send <joueur> <serveur>`, `kick <joueur> [motif]`, `alert <message>`,
//! `addserver <nom> <adresse> [alias…]`, `removeserver <nom>`, `whitelist …`, `op <joueur>`,
//! `deop <joueur>`, `ops`, `reload`, `stop`.
//!
//! Liste blanche du réseau : avec `white-list: true`, seuls les comptes inscrits dans
//! `white-list.txt` (même format que celui des serveurs) entrent, refusés au proxy avant toute
//! liaison vers un serveur. Le fichier est relu tout seul quand il change.
//!
//! Opérateurs du réseau : `op <joueur>` / `deop <joueur>` (fichier `ops.txt` du proxy, relu
//! tout seul). Un opérateur du réseau est opérateur sur chaque serveur où il joue, en plus des
//! opérateurs de l'`ops.txt` de ce serveur : le proxy le dit au serveur dans la présentation
//! signée de la liaison, puis par un ordre `op` quand ça change.
//!
//! Serveurs à chaud : la liste des serveurs (et `default`, `fallback`, `motd`, `max-players`,
//! `protection`) se change sans redémarrer, par la console ou en modifiant `proxy.yml`, relu
//! tout seul. Un serveur retiré ne reçoit plus personne ; ses joueurs y restent jusqu'à ce
//! qu'ils en partent ou qu'il s'arrête (retour sur `fallback`).

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::auth::{self, AuthError, KeyFetcher, KeySet};
use crate::bedrock;
use crate::json::Value;
use crate::network::nethernet::NetherNet;
use crate::network::nethernet_thread::NetherNetHandle;
use crate::permission::NameList;
use crate::proxy_link::{Control, Hello, LinkClient, LinkEvent};
use crate::signaling::{
    json_string, sdp_fingerprints, sdp_identity, sdp_without_identity, Request, Signaling,
};
use crate::transport::NetEvent;

/// Intervalle de lecture de la date de proxy.yml (relu quand il change).
const CONFIG_CHECK: Duration = Duration::from_secs(2);
/// Délai pour se connecter (de la liaison ouverte au login vérifié).
const LOGIN_TIMEOUT: Duration = Duration::from_secs(20);
/// Délai pour qu'un serveur accueille un joueur transféré. À la première arrivée, c'est le
/// silence toléré du serveur : le jeu y télécharge les packs de ressources, ce qui peut
/// prendre plusieurs minutes sur une connexion lente.
const ARRIVAL_TIMEOUT: Duration = Duration::from_secs(15);
/// Durée maximale d'une première arrivée (packs compris), même si elle avance encore.
const FIRST_ARRIVAL_MAX: Duration = Duration::from_secs(600);
/// Délai d'ouverture d'une liaison vers un serveur.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
/// Fenêtre des demandes de connexion par adresse.
const JOIN_WINDOW: Duration = Duration::from_secs(10);
/// Lots par seconde et par joueur (le jeu en envoie environ 20, plus ses actions).
const MAX_BATCHES_PER_SEC: u32 = 400;
/// Octets reçus par seconde et par joueur, tels quels (compressés).
const MAX_BYTES_PER_SEC: usize = 4 * 1024 * 1024;
/// Lots acceptés avant le login : réglages réseau, login, et un de marge. Le jeu n'envoie
/// rien d'autre à ce moment ; au-delà, la liaison est fermée.
const MAX_PRELOGIN_BATCHES: u32 = 3;
/// Octets décompressés au total avant le login (le login lui-même, skin comprise, tient
/// dedans) : la décompression se fait dans la boucle unique du proxy, elle ne doit pas
/// pouvoir y être répétée lot après lot.
const MAX_PRELOGIN_BYTES: usize = crate::transport::MAX_PACKET_LOGIN;
/// Données en attente vers un serveur ; au-delà, le joueur est déconnecté.
const MAX_LINK_BACKLOG: usize = 32 * 1024 * 1024;

/// File NetherNet d'un joueur au-delà de laquelle sa liaison au serveur n'est plus lue
/// (le serveur attend alors, freiné par TCP)
const LINK_PAUSE: usize = 2 * 1024 * 1024;

const ID_DISCONNECT: u32 = 5;

/// Un serveur derrière le proxy.
#[derive(Clone, Debug)]
pub struct Backend {
    pub name: String,
    /// Adresse de sa liaison proxy (`proxy.bind:proxy.port` de son basalt.yml)
    pub address: String,
    /// Autres noms sous lesquels les plugins le désignent (« play.exemple.fr:19133 »…)
    pub aliases: Vec<String>,
}

/// Réglages du proxy (proxy.yml).
#[derive(Clone, Debug)]
pub struct ProxyConfig {
    pub ip: String,
    pub port: u16,
    pub udp_port: u16,
    pub public_ip: String,
    pub threads: usize,
    pub motd: String,
    pub max_players: usize,
    pub xbox_auth: bool,
    pub secret_file: String,
    /// Numéro de ce proxy (0 à 255) : les numéros d'entité des joueurs ne se croisent pas
    /// entre plusieurs proxys
    pub proxy_id: u8,
    pub max_per_ip: usize,
    pub joins_per_ip: usize,
    pub servers: Vec<Backend>,
    /// Serveur d'arrivée
    pub default: String,
    /// Serveur de repli quand un serveur s'arrête ou refuse un transfert
    pub fallback: String,
    /// Liste blanche du réseau : seuls les joueurs de `white_list_file` entrent
    pub white_list: bool,
    /// Fichier de la liste blanche (un pseudo par ligne, comme white-list.txt des serveurs)
    pub white_list_file: String,
    /// Opérateurs du réseau (un pseudo par ligne, comme ops.txt des serveurs)
    pub ops_file: String,
}

const TEMPLATE: &str = "# Proxy Basalt : l'adresse unique du réseau. Les joueurs s'y connectent, et le proxy les\n# amène sur les serveurs ci-dessous, qu'ils peuvent ensuite changer sans écran de chargement.\n# Après une modification, redémarrez le proxy.\n\nnetwork:\n  # Adresse et port de connexion (TCP, signalisation NetherNet) : à ouvrir au public\n  ip: \"0.0.0.0\"\n  port: 19132\n  # Port UDP de la liaison NetherNet : à ouvrir au public aussi\n  udp-port: 19140\n  # Adresse publique de la machine (derrière une box : celle de la box)\n  public-ip: \"\"\n  # Fils NetherNet (0 : selon le nombre de places et de cœurs)\n  threads: 0\n\n# Nom affiché dans la liste des serveurs du jeu\nmotd: \"Serveur Basalt\"\nmax-players: 200\n# true : seuls les comptes Xbox vérifiés entrent (à garder en production)\nxbox-auth: true\n# Secret partagé avec les serveurs (le même fichier sur chacun, proxy.secret-file dans\n# leur basalt.yml). Créé au premier démarrage : copiez-le, ne le publiez jamais\nsecret-file: \"proxy-secret.key\"\n# Numéro de ce proxy (0 à 255), différent pour chaque proxy si vous en avez plusieurs\nproxy-id: 0\n\n# Liste blanche du réseau : true, seuls les joueurs de white-list.txt (un pseudo par ligne)\n# entrent, refusés ici avant d'atteindre un serveur. Console : whitelist on | off | add | remove\nwhite-list: false\n\nprotection:\n  # Joueurs connectés en même temps depuis une même adresse\n  max-connections-per-ip: 4\n  # Demandes de connexion par adresse toutes les 10 secondes\n  joins-per-ip: 8\n\n# Serveurs Basalt derrière le proxy : nom, adresse de leur liaison (section proxy de leur\n# basalt.yml) et, si besoin, les autres adresses sous lesquelles les plugins les désignent\nservers:\n  lobby:\n    address: \"127.0.0.1:19150\"\n    aliases: []\n\n# Serveur où arrivent les joueurs\ndefault: lobby\n# Serveur où ils reviennent si le leur s'arrête ou refuse un transfert\nfallback: lobby\n";

impl ProxyConfig {
    /// Lit proxy.yml (créé avec les valeurs par défaut s'il n'existe pas).
    pub fn load(path: &Path) -> Result<ProxyConfig, String> {
        if !path.exists() {
            std::fs::write(path, TEMPLATE)
                .map_err(|e| format!("{} : écriture impossible ({})", path.display(), e))?;
            info!(
                "{} créé : renseignez vos serveurs, puis redémarrez",
                path.display()
            );
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("{} : lecture impossible ({})", path.display(), e))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<ProxyConfig, String> {
        let v = crate::yaml::parse(text).map_err(|e| format!("proxy.yml : {}", e))?;
        let get = |path: &str| -> Option<&Value> {
            let mut at = &v;
            for part in path.split('.') {
                at = at.get(part)?;
            }
            Some(at)
        };
        let text_of = |path: &str, d: &str| -> String {
            match get(path) {
                Some(Value::Str(s)) => s.clone(),
                Some(Value::Num(n)) => crate::utils::yaml::format_number(*n),
                _ => d.to_string(),
            }
        };
        let num = |path: &str, d: f64| -> f64 {
            match get(path) {
                Some(Value::Num(n)) => *n,
                Some(Value::Str(s)) => s.trim().parse().unwrap_or(d),
                _ => d,
            }
        };
        let flag = |path: &str, d: bool| -> bool {
            match get(path) {
                Some(Value::Bool(b)) => *b,
                Some(Value::Str(s)) => matches!(s.trim(), "on" | "true" | "yes" | "1"),
                _ => d,
            }
        };
        let mut servers = Vec::new();
        if let Some(Value::Obj(list)) = get("servers") {
            for (name, s) in list {
                let address = match s.get("address") {
                    Some(Value::Str(a)) => a.trim().to_string(),
                    _ => return Err(format!("proxy.yml : serveur {} sans address", name)),
                };
                let aliases = match s.get("aliases") {
                    Some(Value::Arr(a)) => a
                        .iter()
                        .filter_map(|x| x.as_str().map(|t| t.trim().to_string()))
                        .filter(|t| !t.is_empty())
                        .collect(),
                    _ => Vec::new(),
                };
                servers.push(Backend {
                    name: name.clone(),
                    address,
                    aliases,
                });
            }
        }
        if servers.is_empty() {
            return Err("proxy.yml : aucun serveur dans servers".into());
        }
        let default = text_of("default", &servers[0].name);
        let fallback = text_of("fallback", &default);
        for n in [&default, &fallback] {
            if !servers.iter().any(|s| s.name.eq_ignore_ascii_case(n)) {
                return Err(format!(
                    "proxy.yml : serveur {} inconnu (default/fallback)",
                    n
                ));
            }
        }
        Ok(ProxyConfig {
            ip: text_of("network.ip", "0.0.0.0"),
            port: num("network.port", 19132.0) as u16,
            udp_port: num("network.udp-port", 19140.0) as u16,
            public_ip: text_of("network.public-ip", ""),
            threads: num("network.threads", 0.0) as usize,
            motd: text_of("motd", "Serveur Basalt"),
            max_players: num("max-players", 200.0).max(1.0) as usize,
            xbox_auth: flag("xbox-auth", true),
            secret_file: text_of("secret-file", "proxy-secret.key"),
            proxy_id: num("proxy-id", 0.0).clamp(0.0, 255.0) as u8,
            max_per_ip: num("protection.max-connections-per-ip", 4.0).max(1.0) as usize,
            joins_per_ip: num("protection.joins-per-ip", 8.0).max(1.0) as usize,
            servers,
            default,
            fallback,
            white_list: flag("white-list", false),
            white_list_file: text_of("white-list-file", "white-list.txt"),
            ops_file: text_of("ops-file", "ops.txt"),
        })
    }

    /// Ajoute un serveur (ou change l'adresse et les alias d'un serveur déjà connu).
    pub fn add_server(
        &mut self,
        name: &str,
        address: &str,
        aliases: Vec<String>,
    ) -> Result<bool, String> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 64
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(format!(
                "nom de serveur invalide : {} (lettres, chiffres, - _ .)",
                crate::log::clean(name, 64)
            ));
        }
        let address = address.trim();
        match address.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {}
            _ => {
                return Err(format!(
                    "adresse invalide : {} (attendu hôte:port)",
                    crate::log::clean(address, 80)
                ))
            }
        }
        let backend = Backend {
            name: name.to_string(),
            address: address.to_string(),
            aliases,
        };
        match self
            .servers
            .iter_mut()
            .find(|s| s.name.eq_ignore_ascii_case(name))
        {
            Some(s) => {
                *s = backend;
                Ok(false)
            }
            None => {
                self.servers.push(backend);
                Ok(true)
            }
        }
    }

    /// Retire un serveur. Le serveur d'arrivée et celui de repli ne peuvent pas l'être.
    pub fn remove_server(&mut self, name: &str) -> Result<Backend, String> {
        let name = name.trim();
        if self.default.eq_ignore_ascii_case(name) || self.fallback.eq_ignore_ascii_case(name) {
            return Err(format!(
                "{} est le serveur d'arrivée ou de repli : changez default/fallback dans proxy.yml d'abord",
                name
            ));
        }
        let at = self
            .servers
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("serveur inconnu : {}", crate::log::clean(name, 64)))?;
        Ok(self.servers.remove(at))
    }

    /// Le serveur désigné par un plugin : son nom, l'un de ses alias ou son adresse, avec ou
    /// sans port (« survie », « survie:19132 », « 127.0.0.1:19151 »).
    pub fn find(&self, target: &str) -> Option<&Backend> {
        let target = target.trim();
        let host = target
            .rsplit_once(':')
            .map(|(h, _)| h)
            .unwrap_or(target)
            .trim_matches(|c| c == '[' || c == ']');
        self.servers
            .iter()
            .find(|s| {
                s.address.eq_ignore_ascii_case(target)
                    || s.aliases.iter().any(|a| a.eq_ignore_ascii_case(target))
            })
            .or_else(|| {
                self.servers.iter().find(|s| {
                    s.name.eq_ignore_ascii_case(target)
                        || s.name.eq_ignore_ascii_case(host)
                        || s.aliases.iter().any(|a| a.eq_ignore_ascii_case(host))
                })
            })
    }
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Stage {
    /// Attend RequestNetworkSettings
    Handshake,
    /// Attend le login
    Login,
    /// Relié à un serveur
    Linked,
}

impl Session {
    /// Son compte Xbox, s'il a été vérifié.
    fn account(&self) -> Option<&str> {
        Some(self.xuid.as_str()).filter(|x| self.authenticated && !x.is_empty())
    }
}

/// Un joueur connecté au proxy.
struct Session {
    stage: Stage,
    protocol: i32,
    connected_at: Instant,
    name: String,
    xuid: String,
    authenticated: bool,
    /// Le lot qui portait le login : rejoué à chaque serveur
    login_batch: Vec<u8>,
    entity: i64,
    /// Opérateur du réseau, tel que le serveur actuel le sait
    op: bool,
    /// Serveur actuel et sa liaison
    server: String,
    link: Option<LinkClient>,
    /// Arrivée en cours (premier serveur ou transfert) : pas encore « prêt »
    arriving: Option<Arrival>,
    /// Le serveur a fermé la liaison normalement (exclusion, arrêt) : le joueur part aussi
    closing: bool,
    window: Instant,
    batches: u32,
    bytes: usize,
    /// Lots reçus et octets décompressés avant le login (voir `MAX_PRELOGIN_BATCHES`)
    prelogin_batches: u32,
    prelogin_bytes: usize,
}

struct Arrival {
    since: Instant,
    /// Dernière avancée : un lot du serveur passé au jeu, ou une file d'envoi pas encore vide
    progress: Instant,
    transfer: bool,
    /// Serveur quitté (pour revenir en arrière si l'arrivée échoue)
    from: Option<String>,
    /// Lots retenus pendant l'arrivée s'ils portent une déconnexion
    refusal: Option<String>,
}

/// Arrivée qui a trop duré. Un transfert (sans packs à télécharger) a ARRIVAL_TIMEOUT en
/// tout ; une première arrivée, pendant laquelle le jeu télécharge les packs, n'est coupée
/// que si rien n'avance depuis ARRIVAL_TIMEOUT, ou au bout de FIRST_ARRIVAL_MAX.
fn arrival_late(a: &Arrival, now: Instant) -> bool {
    if a.transfer {
        now.duration_since(a.since) > ARRIVAL_TIMEOUT
    } else {
        now.duration_since(a.since) > FIRST_ARRIVAL_MAX
            || now.duration_since(a.progress) > ARRIVAL_TIMEOUT
    }
}

/// Le proxy.
pub struct Proxy {
    cfg: ProxyConfig,
    secret: Vec<u8>,
    signaling: Signaling,
    nether: NetherNetHandle,
    sessions: HashMap<SocketAddr, Session>,
    join_waiting: HashMap<SocketAddr, Request>,
    join_recent: VecDeque<(IpAddr, Instant)>,
    refused_logged: Option<Instant>,
    keys: Option<Arc<KeySet>>,
    key_fetcher: Option<KeyFetcher>,
    next_entity: i64,
    min_protocol: i32,
    max_protocol: i32,
    /// proxy.yml, relu quand sa date change
    config_path: Option<PathBuf>,
    config_stamp: Option<std::time::SystemTime>,
    config_checked: Instant,
    /// Liste blanche du réseau, relue quand son fichier change
    whitelist: NameList,
    whitelist_stamp: Option<std::time::SystemTime>,
    /// Opérateurs du réseau, relus quand leur fichier change
    ops: NameList,
    ops_stamp: Option<std::time::SystemTime>,
}

/// Lance le proxy et tourne jusqu'à `stop` (ou la commande `stop`).
pub fn run(stop: &AtomicBool, commands: &Receiver<String>) -> Result<(), String> {
    let path = Path::new("proxy.yml");
    let cfg = ProxyConfig::load(path)?;
    let mut proxy = Proxy::start(cfg)?;
    proxy.watch_config(path);
    proxy.run_until(stop, commands);
    Ok(())
}

impl Proxy {
    pub fn start(cfg: ProxyConfig) -> Result<Proxy, String> {
        Proxy::start_with_keys(cfg, None)
    }

    /// Comme `start`, avec des clés d'authentification fournies (essais) : elles remplacent le
    /// cache et le téléchargement des clés officielles quand `xbox-auth` est actif.
    #[doc(hidden)]
    pub fn start_with_keys(cfg: ProxyConfig, keys: Option<KeySet>) -> Result<Proxy, String> {
        let secret = crate::proxy_link::load_or_create_secret(Path::new(&cfg.secret_file))?;
        let signaling = Signaling::bind(&cfg.ip, cfg.port)
            .map_err(|e| format!("signalisation sur le port TCP {} : {}", cfg.port, e))?;
        if !NetherNet::AVAILABLE {
            return Err(
                "Basalt est compilé sans NetherNet : le proxy ne peut pas fonctionner".into(),
            );
        }
        let mut net = NetherNet::bind(&cfg.ip, cfg.udp_port, &cfg.public_ip, "", true)?;
        net.max_peers = cfg.max_players + 32;
        info!(
            "Proxy : connexion sur le port {} (TCP) et {} (UDP), empreinte de la clé : {}",
            cfg.port,
            cfg.udp_port,
            net.key_fingerprint()
        );
        let threads = crate::config::nethernet_threads_for(
            cfg.threads,
            cfg.max_players,
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2),
        );
        let nether = NetherNetHandle::start(net, threads);
        let max_protocol = crate::versions::published()
            .iter()
            .map(|p| p.protocol)
            .chain(std::iter::once(crate::versions::MAX_PROTOCOL))
            .max()
            .unwrap_or(crate::versions::MAX_PROTOCOL);
        let mut proxy = Proxy {
            secret,
            signaling,
            nether,
            sessions: HashMap::new(),
            join_waiting: HashMap::new(),
            join_recent: VecDeque::new(),
            refused_logged: None,
            keys: None,
            key_fetcher: None,
            next_entity: 1,
            min_protocol: crate::versions::MIN_PROTOCOL,
            max_protocol,
            cfg,
            config_path: None,
            config_stamp: None,
            config_checked: Instant::now(),
            whitelist: NameList::default(),
            whitelist_stamp: None,
            ops: NameList::default(),
            ops_stamp: None,
        };
        proxy.load_whitelist();
        proxy.load_ops();
        if let (true, Some(k)) = (proxy.cfg.xbox_auth, keys) {
            proxy.keys = Some(Arc::new(k));
        } else if proxy.cfg.xbox_auth {
            let cache = Path::new("auth-keys.json");
            if let Ok(k) = KeySet::load(cache) {
                proxy.keys = Some(Arc::new(k));
            }
            proxy.key_fetcher = Some(KeyFetcher::spawn(
                crate::versions::name(max_protocol).to_string(),
                cache.to_path_buf(),
            ));
        } else {
            warn!("Proxy : xbox-auth désactivé, les pseudos ne sont pas vérifiés (réservé aux essais)");
        }
        for s in &proxy.cfg.servers {
            info!("Serveur {} : liaison {}", s.name, s.address);
        }
        Ok(proxy)
    }

    /// Relit `path` à chaque changement (serveurs, default, fallback, motd, places, protection).
    pub fn watch_config(&mut self, path: &Path) {
        self.config_stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        self.config_path = Some(path.to_path_buf());
    }

    /// Les serveurs connus en ce moment.
    pub fn servers(&self) -> &[Backend] {
        &self.cfg.servers
    }

    fn check_config(&mut self) {
        if self.config_checked.elapsed() < CONFIG_CHECK {
            return;
        }
        self.config_checked = Instant::now();
        let stamp = file_stamp(Path::new(&self.cfg.white_list_file));
        if stamp != self.whitelist_stamp {
            info!("{} a changé : relecture", self.cfg.white_list_file);
            self.load_whitelist();
            self.enforce_whitelist("Vous avez été retiré de la liste blanche du réseau.");
        }
        let stamp = file_stamp(Path::new(&self.cfg.ops_file));
        if stamp != self.ops_stamp {
            info!("{} a changé : relecture", self.cfg.ops_file);
            self.load_ops();
            self.sync_ops();
        }
        let Some(path) = self.config_path.clone() else {
            return;
        };
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if stamp.is_some() && stamp != self.config_stamp {
            self.config_stamp = stamp;
            info!("proxy.yml a changé : relecture");
            self.reload();
        }
    }

    /// Relit proxy.yml et applique ce qui se change sans redémarrer.
    fn reload(&mut self) {
        let Some(path) = self.config_path.clone() else {
            info!("Pas de proxy.yml à relire");
            return;
        };
        let new = match ProxyConfig::load(&path) {
            Ok(c) => c,
            Err(e) => {
                warn!("{} : rien n'est changé", e);
                return;
            }
        };
        self.apply_config(new);
    }

    /// Applique une nouvelle configuration : serveurs ajoutés, changés ou retirés, arrivée,
    /// repli, nom, places, protection. Le réseau (ports, adresse, secret) demande un redémarrage.
    pub fn apply_config(&mut self, new: ProxyConfig) {
        for b in &new.servers {
            match self
                .cfg
                .servers
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&b.name))
            {
                None => info!("Serveur ajouté : {} ({})", b.name, b.address),
                Some(old) if old.address != b.address || old.aliases != b.aliases => {
                    info!("Serveur changé : {} ({})", b.name, b.address)
                }
                _ => {}
            }
        }
        for old in &self.cfg.servers {
            if !new
                .servers
                .iter()
                .any(|b| b.name.eq_ignore_ascii_case(&old.name))
            {
                let n = self.players_on(&old.name);
                info!(
                    "Serveur retiré : {} ({} joueur(s) y restent jusqu'à leur départ)",
                    old.name, n
                );
            }
        }
        if new.ip != self.cfg.ip
            || new.port != self.cfg.port
            || new.udp_port != self.cfg.udp_port
            || new.public_ip != self.cfg.public_ip
            || new.secret_file != self.cfg.secret_file
            || new.proxy_id != self.cfg.proxy_id
            || new.xbox_auth != self.cfg.xbox_auth
            || new.threads != self.cfg.threads
        {
            warn!("proxy.yml : network, secret-file, proxy-id et xbox-auth ne changent qu'au redémarrage du proxy");
        }
        let keep = self.cfg.clone();
        let list_moved = new.white_list_file != keep.white_list_file;
        let ops_moved = new.ops_file != keep.ops_file;
        let turned_on = new.white_list && !keep.white_list;
        if new.white_list != keep.white_list {
            info!(
                "Liste blanche du réseau {}",
                if new.white_list {
                    "activée"
                } else {
                    "désactivée"
                }
            );
        }
        self.cfg = ProxyConfig {
            ip: keep.ip,
            port: keep.port,
            udp_port: keep.udp_port,
            public_ip: keep.public_ip,
            threads: keep.threads,
            xbox_auth: keep.xbox_auth,
            secret_file: keep.secret_file,
            proxy_id: keep.proxy_id,
            ..new
        };
        if list_moved {
            self.load_whitelist();
        }
        if ops_moved {
            self.load_ops();
            self.sync_ops();
        }
        if turned_on || list_moved {
            self.enforce_whitelist("Le réseau vient de passer en liste blanche.");
        }
    }

    // --- Liste blanche -------------------------------------------------------------------

    /// (Re)lit le fichier de la liste blanche.
    fn load_whitelist(&mut self) {
        let path = PathBuf::from(&self.cfg.white_list_file);
        self.whitelist_stamp = file_stamp(&path);
        self.whitelist = NameList::load(&path);
        if self.cfg.white_list {
            info!(
                "Liste blanche du réseau active : {} joueur(s) inscrit(s)",
                self.whitelist.len()
            );
            if !self.cfg.xbox_auth {
                warn!("Liste blanche sans authentification Xbox (xbox-auth: false) : les pseudos ne sont pas vérifiés, n'importe qui peut prendre celui d'un joueur inscrit");
            }
        }
    }

    /// Ce joueur peut-il entrer sur le réseau ? Toujours si la liste blanche est éteinte ;
    /// sinon il faut y être inscrit ou être opérateur du réseau (comme sur un serveur).
    /// `xuid` : son compte Xbox, s'il a été vérifié (une inscription liée à un autre compte
    /// ne vaut pas pour lui : il a pris l'ancien pseudo d'un inscrit).
    pub fn is_whitelisted(&self, name: &str, xuid: Option<&str>) -> bool {
        !self.cfg.white_list || self.whitelist.allows(name, xuid) || self.ops.allows(name, xuid)
    }

    /// Compte Xbox vérifié du joueur connecté sous ce pseudo, s'il y en a un.
    fn verified_xuid(&self, name: &str) -> Option<String> {
        self.sessions
            .values()
            .find(|s| !s.closing && s.name.eq_ignore_ascii_case(name.trim()))
            .and_then(|s| s.account().map(str::to_string))
    }

    /// Déconnecte les joueurs du réseau qui ne sont pas (ou plus) sur la liste blanche.
    fn enforce_whitelist(&mut self, message: &str) {
        if !self.cfg.white_list {
            return;
        }
        let out: Vec<(SocketAddr, String)> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.stage == Stage::Linked && !s.closing)
            .filter(|(_, s)| !self.is_whitelisted(&s.name, s.account()))
            .map(|(k, s)| (*k, s.name.clone()))
            .collect();
        for (key, name) in out {
            info!(
                "{} n'est pas sur la liste blanche du réseau : déconnecté",
                name
            );
            self.disconnect(&key, message);
        }
    }

    /// Enregistre `white-list: true|false` dans proxy.yml sans relire le reste du fichier
    /// (les serveurs ajoutés par la console sont gardés).
    fn store_white_list_flag(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let value = if self.cfg.white_list { "true" } else { "false" };
        let mut found = false;
        let mut lines: Vec<String> = text
            .lines()
            .map(|line| {
                let is_key = line
                    .split_once(':')
                    .map(|(k, _)| k == "white-list")
                    .unwrap_or(false);
                if is_key && !found {
                    found = true;
                    format!("white-list: {}", value)
                } else {
                    line.to_string()
                }
            })
            .collect();
        if !found {
            lines.push(format!("white-list: {}", value));
        }
        match std::fs::write(&path, lines.join("\n") + "\n") {
            Ok(()) => self.config_stamp = file_stamp(&path),
            Err(e) => warn!("Réglage non enregistré dans {} : {}", path.display(), e),
        }
    }

    /// Commande `whitelist` de la console du proxy.
    fn whitelist_command(&mut self, args: &[&str]) {
        match (args.first().copied().unwrap_or(""), args.get(1)) {
            (state @ ("on" | "off"), _) => {
                self.cfg.white_list = state == "on";
                self.store_white_list_flag();
                info!(
                    "Liste blanche du réseau {}",
                    if self.cfg.white_list {
                        "activée : seuls les joueurs inscrits peuvent entrer"
                    } else {
                        "désactivée : tout le monde peut entrer"
                    }
                );
                if self.cfg.white_list {
                    if !self.cfg.xbox_auth {
                        warn!("xbox-auth: false : les pseudos ne sont pas vérifiés, la liste blanche peut être contournée");
                    }
                    self.enforce_whitelist("Le réseau vient de passer en liste blanche.");
                }
            }
            (verb @ ("add" | "remove"), Some(name)) => {
                let add = verb == "add";
                let xuid = self.verified_xuid(name);
                match self.whitelist.set_player(name, xuid.as_deref(), add) {
                    Ok(true) => {
                        self.whitelist_stamp = file_stamp(Path::new(&self.cfg.white_list_file));
                        info!(
                            "{} {} la liste blanche du réseau",
                            name,
                            if add { "ajouté à" } else { "retiré de" }
                        );
                        if !add {
                            self.enforce_whitelist(
                                "Vous avez été retiré de la liste blanche du réseau.",
                            );
                        }
                    }
                    Ok(false) => info!(
                        "{} {} la liste blanche du réseau",
                        name,
                        if add {
                            "est déjà dans"
                        } else {
                            "n'est pas dans"
                        }
                    ),
                    Err(e) => warn!("Liste blanche non enregistrée : {}", e),
                }
            }
            ("list", _) => {
                let list = self.whitelist.list();
                info!(
                    "Liste blanche du réseau {} — {} joueur(s) : {}",
                    if self.cfg.white_list {
                        "active"
                    } else {
                        "éteinte"
                    },
                    list.len(),
                    list.join(", ")
                );
            }
            ("reload", _) => {
                self.load_whitelist();
                info!("Liste blanche relue : {} joueur(s)", self.whitelist.len());
                self.enforce_whitelist("Vous avez été retiré de la liste blanche du réseau.");
            }
            _ => {
                info!("Usage : whitelist on | off | add <joueur> | remove <joueur> | list | reload")
            }
        }
    }

    // --- Opérateurs du réseau -------------------------------------------------------------

    /// (Re)lit le fichier des opérateurs du réseau.
    fn load_ops(&mut self) {
        let path = PathBuf::from(&self.cfg.ops_file);
        self.ops_stamp = file_stamp(&path);
        self.ops = NameList::load(&path);
        if !self.ops.is_empty() {
            info!("{} opérateur(s) du réseau", self.ops.len());
            if !self.cfg.xbox_auth {
                warn!("Opérateurs du réseau sans authentification Xbox (xbox-auth: false) : les pseudos ne sont pas vérifiés, n'importe qui peut prendre celui d'un opérateur");
            }
        }
    }

    /// Opérateur du réseau ? `xuid` : son compte Xbox, s'il a été vérifié.
    pub fn is_network_op(&self, name: &str, xuid: Option<&str>) -> bool {
        self.ops.allows(name, xuid)
    }

    /// Dit aux serveurs le rang de chaque joueur relié dont il a changé.
    fn sync_ops(&mut self) {
        let ops = &self.ops;
        for s in self.sessions.values_mut() {
            let want = ops.allows(&s.name, s.account());
            if want == s.op {
                continue;
            }
            if let Some(link) = s.link.as_mut() {
                link.control(&Control::Op(want));
                s.op = want;
            }
        }
    }

    /// Commandes `op`, `deop` et `ops` de la console du proxy.
    fn op_command(&mut self, command: &str, name: Option<&str>) {
        if command == "ops" {
            match name {
                Some("reload") => {
                    self.load_ops();
                    self.sync_ops();
                    info!("Opérateurs du réseau relus : {}", self.ops.len());
                }
                _ => {
                    let list = self.ops.list();
                    info!(
                        "{} opérateur(s) du réseau : {}",
                        list.len(),
                        list.join(", ")
                    );
                }
            }
            return;
        }
        let Some(name) = name else {
            info!("Usage : {} <joueur>", command);
            return;
        };
        let name = crate::log::clean(name, 32);
        let grant = command == "op";
        // (joueur connecté au compte vérifié : l'entrée est liée à son compte)
        let xuid = self.verified_xuid(&name);
        match self.ops.set_player(&name, xuid.as_deref(), grant) {
            Ok(true) => {
                self.ops_stamp = file_stamp(Path::new(&self.cfg.ops_file));
                if grant {
                    info!("{} est maintenant opérateur du réseau", name);
                } else {
                    info!("{} n'est plus opérateur du réseau", name);
                }
                self.sync_ops();
            }
            Ok(false) if grant => info!("{} est déjà opérateur du réseau", name),
            Ok(false) => info!("{} n'est pas opérateur du réseau", name),
            Err(e) => warn!("{} non enregistré : {}", self.cfg.ops_file, e),
        }
    }

    fn players_on(&self, server: &str) -> usize {
        self.sessions
            .values()
            .filter(|s| s.server.eq_ignore_ascii_case(server))
            .count()
    }

    /// Adresse de la signalisation (celle que les joueurs entrent dans le jeu).
    pub fn signal_addr(&self) -> Option<SocketAddr> {
        self.signaling.local_addr()
    }

    /// Joueurs connectés au proxy.
    pub fn players(&self) -> usize {
        self.sessions.len()
    }

    /// Tourne jusqu'à `stop` ou la commande `stop`.
    pub fn run_until(&mut self, stop: &AtomicBool, commands: &Receiver<String>) {
        let mut events = Vec::new();
        let mut running = true;
        while running && !stop.load(Ordering::Relaxed) {
            let mut busy = false;
            self.poll_keys();
            for req in self.signaling.poll() {
                busy = true;
                self.on_request(req);
            }
            self.answer_joins();
            if self.nether.poll(&mut events) > 0 {
                busy = true;
            }
            for ev in std::mem::take(&mut events) {
                busy = true;
                let res = crate::utils::crash::guarded(|| self.on_event(ev));
                if res.is_err() {
                    error!("Proxy : erreur interne en traitant un paquet");
                }
            }
            if self.poll_links() {
                busy = true;
            }
            self.check_timeouts();
            self.check_config();
            while let Ok(line) = commands.try_recv() {
                if !self.command(line.trim()) {
                    running = false;
                }
            }
            if !busy {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        info!("Arrêt du proxy");
        let keys: Vec<SocketAddr> = self.sessions.keys().copied().collect();
        for key in keys {
            self.disconnect(
                &key,
                "Le réseau redémarre. Reconnectez-vous dans un instant.",
            );
        }
        std::thread::sleep(Duration::from_millis(300));
        self.nether.shutdown();
    }

    fn poll_keys(&mut self) {
        if let Some(Some(r)) = self.key_fetcher.as_ref().map(|f| f.poll()) {
            match r {
                Ok(k) => {
                    if self.keys.is_none() {
                        info!("Authentification Xbox prête : {} clé(s)", k.len());
                    }
                    self.keys = Some(Arc::new(k));
                }
                Err(e) => warn!("Clés d'authentification Xbox indisponibles ({})", e),
            }
        }
    }

    fn log_limited(&mut self, text: String) {
        let now = Instant::now();
        if self
            .refused_logged
            .map(|at| now.duration_since(at) >= Duration::from_secs(10))
            .unwrap_or(true)
        {
            self.refused_logged = Some(now);
            warn!("{}", text);
        }
    }

    // --- Signalisation -------------------------------------------------------------------

    fn on_request(&mut self, req: Request) {
        let join = req.path == "/v1/join" || req.path == "/v1/join/";
        if join && req.method == "GET" {
            let asked: Option<i32> = req.param("protocol").and_then(|p| p.parse().ok());
            let protocol = match asked {
                Some(p) if p >= self.min_protocol && p <= self.max_protocol => p,
                _ => self.max_protocol,
            };
            let body = format!(
                "{{\"name\":{},\"protocol\":{},\"version\":{},\"level\":{},\"players\":{},\"maxPlayers\":{},\"gameType\":0}}",
                json_string(&self.cfg.motd),
                protocol,
                json_string(crate::versions::name(protocol)),
                json_string("Basalt"),
                self.sessions.len(),
                self.cfg.max_players,
            );
            req.respond(200, "application/json", body.as_bytes());
        } else if req.path.starts_with("/v1/join/") && req.method == "POST" {
            self.on_join_request(req);
        } else if join || req.path.starts_with("/v1/join/") {
            req.respond(405, "text/plain", b"");
        } else {
            req.respond(404, "text/plain", b"");
        }
    }

    fn on_join_request(&mut self, req: Request) {
        let ip = req.addr.ip();
        // Demandes par adresse, jugées avant toute vérification coûteuse
        let now = Instant::now();
        while self
            .join_recent
            .front()
            .map(|(_, at)| now.duration_since(*at) >= JOIN_WINDOW)
            .unwrap_or(false)
        {
            self.join_recent.pop_front();
        }
        if self.join_recent.len() >= 8192 {
            self.join_recent.pop_front();
        }
        if self.join_recent.iter().filter(|(a, _)| *a == ip).count() >= self.cfg.joins_per_ip {
            self.log_limited(format!("{} : trop de demandes de connexion, refusées", ip));
            return req.respond(429, "text/plain", b"too many requests");
        }
        self.join_recent.push_back((ip, now));
        let same_ip = self.sessions.keys().filter(|a| a.ip() == ip).count()
            + self.join_waiting.keys().filter(|a| a.ip() == ip).count();
        if same_ip >= self.cfg.max_per_ip {
            self.log_limited(format!(
                "{} : déjà {} connexions depuis cette adresse, demande refusée",
                ip, same_ip
            ));
            return req.respond(503, "text/plain", b"too many connections");
        }
        if self.sessions.len() + self.join_waiting.len() >= self.cfg.max_players {
            return req.respond(503, "text/plain", b"server full");
        }
        let offer = match std::str::from_utf8(&req.body) {
            Ok(t) => t.to_string(),
            Err(_) => return req.respond(400, "text/plain", b"invalid offer"),
        };
        let unix = unix_now();
        let mut cpk = None;
        if self.cfg.xbox_auth {
            let Some(keys) = self.keys.clone() else {
                return req.respond(503, "text/plain", b"authentication keys not ready");
            };
            let Some(identity) = sdp_identity(&offer) else {
                return req.respond(403, "text/plain", b"identity required");
            };
            match auth::verify_offer(identity, &sdp_fingerprints(&offer), &keys, unix) {
                Ok(id) => cpk = Some(id.cpk),
                Err(AuthError::UnknownKey) => {
                    if let Some(f) = &self.key_fetcher {
                        f.refresh();
                    }
                    return req.respond(503, "text/plain", b"authentication keys not ready");
                }
                Err(e) => {
                    self.log_limited(format!("{} : identité de l'offre refusée ({:?})", ip, e));
                    return req.respond(403, "text/plain", b"identity rejected");
                }
            }
        }
        let Some(local_ip) = req.local_ip else {
            return req.respond(503, "text/plain", b"no local address");
        };
        let key = self.free_key(req.addr);
        match self
            .nether
            .accept(key, local_ip, &sdp_without_identity(&offer), cpk, unix)
        {
            Ok(()) => {
                self.join_waiting.insert(key, req);
            }
            Err((status, why)) => req.respond(status, "text/plain", why.as_bytes()),
        }
    }

    fn free_key(&self, asked: SocketAddr) -> SocketAddr {
        let taken = |a: &SocketAddr| {
            self.sessions.contains_key(a)
                || self.join_waiting.contains_key(a)
                || self.nether.in_use(a)
        };
        if !taken(&asked) {
            return asked;
        }
        (1..1024u16)
            .map(|p| SocketAddr::new(asked.ip(), p))
            .find(|k| !taken(k))
            .unwrap_or(asked)
    }

    fn answer_joins(&mut self) {
        for (key, result) in self.nether.prepared() {
            let Some(req) = self.join_waiting.remove(&key) else {
                continue;
            };
            match result {
                Ok(answer) => req.respond(200, "application/sdp", answer.as_bytes()),
                Err((status, why)) => req.respond(status, "text/plain", why.as_bytes()),
            }
        }
    }

    // --- Joueurs -------------------------------------------------------------------------

    fn on_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Connected(key) => {
                self.sessions.insert(
                    key,
                    Session {
                        stage: Stage::Handshake,
                        protocol: 0,
                        connected_at: Instant::now(),
                        name: String::new(),
                        xuid: String::new(),
                        authenticated: false,
                        login_batch: Vec::new(),
                        entity: 0,
                        op: false,
                        server: String::new(),
                        link: None,
                        arriving: None,
                        closing: false,
                        window: Instant::now(),
                        batches: 0,
                        bytes: 0,
                        prelogin_batches: 0,
                        prelogin_bytes: 0,
                    },
                );
            }
            NetEvent::Packet(key, data) => self.on_batch(key, data),
            NetEvent::Disconnected(key, _) => {
                if let Some(s) = self.sessions.remove(&key) {
                    if !s.name.is_empty() {
                        info!("{} a quitté le réseau ({})", s.name, s.server);
                    }
                    if let Some(link) = s.link {
                        link.close();
                    }
                }
            }
        }
    }

    /// Envoie un paquet au jeu d'un joueur.
    fn send_game(&mut self, key: &SocketAddr, id: u32, body: &[u8]) {
        let compression = self
            .sessions
            .get(key)
            .map(|s| s.stage != Stage::Handshake)
            .unwrap_or(true);
        let batch = bedrock::encode_packet(id, body, compression);
        self.nether.send(key, &batch[1..]);
    }

    /// Message de déconnexion, puis fermeture.
    fn disconnect(&mut self, key: &SocketAddr, message: &str) {
        self.send_game(key, ID_DISCONNECT, &bedrock::disconnect(message));
        self.nether.close(key, Duration::from_millis(500));
        if let Some(s) = self.sessions.get_mut(key) {
            s.closing = true;
            if let Some(link) = s.link.take() {
                link.close();
            }
        }
    }

    fn on_batch(&mut self, key: SocketAddr, data: Vec<u8>) {
        let Some(s) = self.sessions.get_mut(&key) else {
            return;
        };
        if s.closing {
            return;
        }
        // Débit par joueur (le serveur applique en plus ses propres limites)
        let now = Instant::now();
        if now.duration_since(s.window) >= Duration::from_secs(1) {
            s.window = now;
            s.batches = 0;
            s.bytes = 0;
        }
        s.batches += 1;
        s.bytes += data.len();
        if s.batches > MAX_BATCHES_PER_SEC || s.bytes > MAX_BYTES_PER_SEC {
            let name = s.name.clone();
            self.log_limited(format!(
                "{} ({}) : débit excessif, déconnecté",
                if name.is_empty() { "?".into() } else { name },
                key.ip()
            ));
            self.drop_prelogin(&key, "débit excessif");
            return;
        }
        match s.stage {
            Stage::Linked => {
                // Pendant un changement de serveur, ce que le jeu envoie n'a plus de destinataire
                if let Some(link) = s.link.as_mut() {
                    link.send(&data);
                    if link.backlog() > MAX_LINK_BACKLOG {
                        self.nether.abort(&key, "serveur saturé");
                    }
                }
            }
            Stage::Handshake | Stage::Login => self.on_prelogin(key, data),
        }
    }

    /// Avant le login : réglages réseau, puis vérification du compte.
    fn on_prelogin(&mut self, key: SocketAddr, data: Vec<u8>) {
        let Some(s) = self.sessions.get_mut(&key) else {
            return;
        };
        let stage = s.stage;
        // Peu de lots, et un budget de décompression pour toute la connexion (pas par lot) :
        // sinon de petits lots qui se décompressent chacun en 3 Mo figent tout le réseau
        s.prelogin_batches += 1;
        if s.prelogin_batches > MAX_PRELOGIN_BATCHES {
            self.log_limited(format!(
                "{} : trop de lots avant le login, déconnecté",
                key.ip()
            ));
            return self.drop_prelogin(&key, "trop de lots avant le login");
        }
        let budget = MAX_PRELOGIN_BYTES.saturating_sub(s.prelogin_bytes);
        let compression = stage == Stage::Login;
        let packets = match bedrock::decode_batch(data.get(1..).unwrap_or(&[]), compression, budget)
        {
            Ok(p) => p,
            Err(_) => {
                return self.drop_prelogin(&key, "lot illisible");
            }
        };
        let size: usize = packets.iter().map(|(_, b)| b.len() + 2).sum();
        if let Some(s) = self.sessions.get_mut(&key) {
            s.prelogin_bytes += size;
        }
        // (seul le premier paquet du lot compte : chaque cas répond puis s'arrête)
        #[allow(clippy::never_loop)]
        for (id, body) in packets {
            match (stage, id) {
                (Stage::Handshake, bedrock::ID_REQUEST_NETWORK_SETTINGS) => {
                    let proto = match body.get(..4) {
                        Some(b) => i32::from_be_bytes([b[0], b[1], b[2], b[3]]),
                        None => return self.drop_prelogin(&key, "réglages illisibles"),
                    };
                    if proto < self.min_protocol || proto > self.max_protocol {
                        let status = if proto < self.min_protocol {
                            bedrock::STATUS_CLIENT_OUTDATED
                        } else {
                            bedrock::STATUS_SERVER_OUTDATED
                        };
                        self.send_game(
                            &key,
                            bedrock::ID_PLAY_STATUS,
                            &bedrock::play_status(status),
                        );
                        self.nether.close(&key, Duration::from_millis(1500));
                        return;
                    }
                    self.send_game(
                        &key,
                        bedrock::ID_NETWORK_SETTINGS,
                        &bedrock::network_settings(crate::versions::features(proto)),
                    );
                    if let Some(s) = self.sessions.get_mut(&key) {
                        s.protocol = proto;
                        s.stage = Stage::Login;
                    }
                    return;
                }
                (Stage::Login, bedrock::ID_LOGIN) => {
                    self.on_login(key, &body, data);
                    return;
                }
                // Rien d'autre n'est attendu avant le login : le jeu ne l'envoie pas, et le
                // laisser passer offrirait de la décompression gratuite
                _ => {
                    self.log_limited(format!(
                        "{} : paquet {} inattendu avant le login, déconnecté",
                        key.ip(),
                        id
                    ));
                    return self.drop_prelogin(&key, "paquet inattendu avant le login");
                }
            }
        }
    }

    /// Coupe un joueur (avant son login, ou pour son débit) ; ce qu'il envoie encore n'est
    /// plus lu.
    fn drop_prelogin(&mut self, key: &SocketAddr, reason: &'static str) {
        if let Some(s) = self.sessions.get_mut(key) {
            s.closing = true;
        }
        self.nether.abort(key, reason);
    }

    fn on_login(&mut self, key: SocketAddr, body: &[u8], batch: Vec<u8>) {
        let login = match bedrock::parse_login(body) {
            Ok(l) => l,
            Err(_) => return self.disconnect(&key, "Connexion invalide."),
        };
        let (name, xuid, authenticated) = if self.cfg.xbox_auth {
            let Some(keys) = self.keys.clone() else {
                return self.disconnect(
                    &key,
                    "Vérification du compte Xbox impossible pour le moment. Réessayez dans une minute.",
                );
            };
            match auth::verify(login.token.as_deref(), &login.client_jwt, &keys, unix_now()) {
                Ok(id) => {
                    // Le login doit porter la clé prouvée à l'ouverture de la liaison : le
                    // login d'un autre joueur ne peut pas être rejoué
                    if self.nether.bound_cpk(&key).as_deref() != Some(id.cpk.as_str()) {
                        warn!(
                            "{} : login de « {} » avec une autre clé que celle de la liaison, refusé",
                            key.ip(),
                            id.name
                        );
                        return self.disconnect(&key, "Échec de la vérification du compte Xbox.");
                    }
                    (id.name, id.xuid, true)
                }
                Err(AuthError::NotSignedIn) => {
                    return self.disconnect(
                        &key,
                        "Connectez-vous à votre compte Xbox pour rejoindre ce serveur.",
                    )
                }
                Err(AuthError::UnknownKey) => {
                    if let Some(f) = &self.key_fetcher {
                        f.refresh();
                    }
                    return self.disconnect(
                        &key,
                        "Vérification du compte Xbox impossible pour le moment. Réessayez dans une minute.",
                    );
                }
                Err(AuthError::Invalid(why)) => {
                    warn!("{} : compte Xbox refusé ({})", key.ip(), why);
                    return self.disconnect(&key, "Échec de la vérification du compte Xbox.");
                }
            }
        } else {
            // (pseudo que rien ne prouve : au moins sans piège, voir `sound_name`)
            if !bedrock::sound_name(&login.name) {
                warn!(
                    "{} : pseudo non vérifié refusé (espace en trop, caractère invisible ou trompeur) : « {} »",
                    key.ip(),
                    crate::log::clean(&login.name, 32)
                );
                return self.disconnect(&key, "Ce pseudo n'est pas accepté sur ce serveur.");
            }
            (login.name.clone(), login.xuid.clone(), false)
        };
        // Compte vérifié : les opérateurs et la liste blanche du réseau suivent son compte (son
        // entrée prend son nouveau pseudo ; une entrée par pseudo seul est liée à son compte)
        let account = Some(xuid.as_str()).filter(|x| authenticated && !x.is_empty());
        if let Some(x) = account {
            for (list, file) in [
                (&mut self.ops, self.cfg.ops_file.as_str()),
                (&mut self.whitelist, self.cfg.white_list_file.as_str()),
            ] {
                match list.remember(&name, x) {
                    Ok(Some(old)) => info!(
                        "{} : « {} » s'appelle maintenant « {} » (même compte Xbox), entrée mise à jour",
                        file,
                        old,
                        crate::log::clean(&name, 32)
                    ),
                    Ok(None) => {}
                    Err(e) => warn!("{} non enregistré : {}", file, e),
                }
            }
            self.ops_stamp = file_stamp(Path::new(&self.cfg.ops_file));
            self.whitelist_stamp = file_stamp(Path::new(&self.cfg.white_list_file));
        }
        // Liste blanche du réseau : refusé ici, avant toute liaison vers un serveur
        if !self.is_whitelisted(&name, account) {
            self.log_limited(format!(
                "{} ({}) : pas sur la liste blanche du réseau, refusé",
                crate::log::clean(&name, 32),
                key.ip()
            ));
            return self.disconnect(
                &key,
                &crate::lang::tr(&login.language, "login.whitelist", &[]),
            );
        }
        // Un même compte une seule fois sur le réseau. Compte Xbox vérifié déjà connecté (même
        // XUID) : c'est le joueur qui revient depuis un autre appareil, ou dont l'ancienne
        // liaison n'est pas encore tombée ; la nouvelle session remplace l'ancienne. Sans
        // vérification (xbox-auth coupé), on refuse : sinon n'importe qui expulserait un
        // joueur en prenant son pseudo.
        let mut replaced = None;
        let mut twice = false;
        for (k, s) in &self.sessions {
            if *k == key || s.stage != Stage::Linked || s.closing {
                continue;
            }
            if authenticated && s.authenticated && !xuid.is_empty() && s.xuid == xuid {
                replaced = Some(*k);
            } else if s.name.eq_ignore_ascii_case(&name) || (!xuid.is_empty() && s.xuid == xuid) {
                twice = true;
            }
        }
        if twice {
            info!("{} : déjà connecté au réseau, refusé", name);
            return self.disconnect(&key, "Vous êtes déjà connecté au réseau.");
        }
        if let Some(old) = replaced {
            info!(
                "{} : reconnecté depuis {}, l'ancienne session ({}) est fermée",
                name,
                key.ip(),
                old.ip()
            );
            self.disconnect(&old, "Connecté depuis un autre appareil.");
            if let Some(s) = self.sessions.remove(&old) {
                if let Some(link) = s.link {
                    link.close();
                }
            }
        }
        let entity = ((self.cfg.proxy_id as i64 + 1) << 40) + self.next_entity;
        self.next_entity += 1;
        let server = self.cfg.default.clone();
        if let Some(s) = self.sessions.get_mut(&key) {
            s.name = name.clone();
            s.xuid = xuid;
            s.authenticated = authenticated;
            s.login_batch = batch;
            s.entity = entity;
            s.stage = Stage::Linked;
        }
        self.nether.set_game_limits(&key);
        info!(
            "{} rejoint le réseau depuis {} ({})",
            name,
            key.ip(),
            if authenticated {
                "compte Xbox vérifié"
            } else {
                "non authentifié"
            }
        );
        if let Err(e) = self.connect(&key, &server, 0, None) {
            warn!("{} : {}", name, e);
            self.disconnect(
                &key,
                "Le réseau est momentanément indisponible. Réessayez dans un instant.",
            );
        }
    }

    /// Relie un joueur à un serveur. `from` : serveur quitté (transfert), sinon première arrivée.
    fn connect(
        &mut self,
        key: &SocketAddr,
        server: &str,
        dimension: i32,
        from: Option<String>,
    ) -> Result<(), String> {
        let backend = self
            .cfg
            .find(server)
            .cloned()
            .ok_or_else(|| format!("serveur inconnu : {}", server))?;
        let Some(s) = self.sessions.get(key) else {
            return Err("joueur parti".into());
        };
        let hello = Hello {
            name: s.name.clone(),
            xuid: s.xuid.clone(),
            address: *key,
            protocol: s.protocol,
            entity: s.entity,
            transfer: from.is_some(),
            dimension,
            authenticated: s.authenticated,
            op: self.ops.allows(&s.name, s.account()),
        };
        let op = hello.op;
        let login = s.login_batch.clone();
        let address = backend
            .address
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
            .ok_or_else(|| {
                format!(
                    "adresse invalide pour {} : {}",
                    backend.name, backend.address
                )
            })?;
        let mut link = LinkClient::connect(address, &self.secret, &hello, CONNECT_TIMEOUT)
            .map_err(|e| format!("serveur {} injoignable ({})", backend.name, e))?;
        link.send(&login);
        if let Some(s) = self.sessions.get_mut(key) {
            if let Some(old) = s.link.take() {
                old.close();
            }
            s.link = Some(link);
            s.op = op;
            s.server = backend.name.clone();
            s.arriving = Some(Arrival {
                since: Instant::now(),
                progress: Instant::now(),
                transfer: from.is_some(),
                from,
                refusal: None,
            });
        }
        Ok(())
    }

    /// Lit les liaisons vers les serveurs. Vrai s'il s'est passé quelque chose.
    fn poll_links(&mut self) -> bool {
        let mut busy = false;
        let keys: Vec<SocketAddr> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.link.is_some())
            .map(|(k, _)| *k)
            .collect();
        // Un jeu qui ne suit plus : sa liaison n'est plus lue tant que sa file NetherNet
        // atteint LINK_PAUSE, et jamais plus que ce qu'il reste en dessous. TCP freine alors
        // le serveur de lui-même, au lieu que tout s'entasse ici jusqu'à couper le joueur.
        let mut out = Vec::new();
        for key in keys {
            out.clear();
            let room = LINK_PAUSE.saturating_sub(self.nether.backlog(&key));
            if let Some(link) = self.sessions.get_mut(&key).and_then(|s| s.link.as_mut()) {
                if room > 0 {
                    link.poll_upto(&mut out, room);
                }
                link.flush();
            }
            for ev in out.drain(..) {
                busy = true;
                match ev {
                    LinkEvent::Batch(batch) => self.relay_from_server(&key, batch),
                    LinkEvent::Control(c) => {
                        // (après un transfert, la suite venait de l'ancienne liaison : ignorée)
                        let moved = matches!(c, Control::Transfer { .. });
                        self.on_control(&key, c);
                        if moved {
                            break;
                        }
                    }
                    LinkEvent::Closed(why) => {
                        self.link_closed(&key, why);
                        break;
                    }
                }
            }
        }
        busy
    }

    /// Lot venu du serveur : passé au jeu tel quel. Pendant un transfert, une déconnexion
    /// est retenue (le joueur sera ramené ailleurs plutôt qu'éjecté du réseau).
    fn relay_from_server(&mut self, key: &SocketAddr, batch: Vec<u8>) {
        let Some(s) = self.sessions.get_mut(key) else {
            return;
        };
        if let Some(a) = s.arriving.as_mut() {
            a.progress = Instant::now();
        }
        if let Some(a) = s.arriving.as_mut().filter(|a| a.transfer) {
            if let Ok(packets) = bedrock::decode_batch(&batch[1..], true, 8 * 1024 * 1024) {
                if let Some((_, body)) = packets.iter().find(|(id, _)| *id == ID_DISCONNECT) {
                    a.refusal = Some(read_disconnect(body));
                    return;
                }
            }
        }
        self.nether.send(key, &batch[1..]);
    }

    fn on_control(&mut self, key: &SocketAddr, control: Control) {
        match control {
            // (ordre du proxy vers les serveurs : un serveur n'a pas à l'envoyer)
            Control::Op(_) => {}
            Control::Ready => {
                if let Some(s) = self.sessions.get_mut(key) {
                    if s.arriving.take().is_some() {
                        info!("{} est sur {}", s.name, s.server);
                    }
                }
            }
            Control::Close => {
                if let Some(s) = self.sessions.get_mut(key) {
                    // Pendant une arrivée par transfert : refus du serveur, on revient en arrière
                    if s.arriving.as_ref().map(|a| a.transfer).unwrap_or(false) {
                        return;
                    }
                    s.closing = true;
                    self.nether.close(key, Duration::from_millis(1500));
                }
            }
            Control::Transfer { target, dimension } => {
                let Some(from) = self.sessions.get(key).map(|s| s.server.clone()) else {
                    return;
                };
                let name = self
                    .sessions
                    .get(key)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let found = self.cfg.find(&target).map(|b| b.name.clone());
                let Some(to) = found else {
                    warn!(
                        "{} : transfert vers {} refusé (serveur absent de proxy.yml), retour sur {}",
                        name,
                        crate::log::clean(&target, 80),
                        from
                    );
                    self.reroute(
                        key,
                        &from,
                        dimension,
                        Some(from.clone()),
                        "Ce serveur n'existe pas.",
                    );
                    return;
                };
                info!("{} : {} → {}", name, from, to);
                if let Err(e) = self.connect(key, &to, dimension, Some(from.clone())) {
                    warn!("{} : {}", name, e);
                    self.reroute(
                        key,
                        &from,
                        dimension,
                        Some(from.clone()),
                        "Ce serveur est indisponible pour le moment.",
                    );
                }
            }
        }
    }

    /// Ramène un joueur sur `server` après un échec, avec un message dans le tchat.
    fn reroute(
        &mut self,
        key: &SocketAddr,
        server: &str,
        dimension: i32,
        from: Option<String>,
        message: &str,
    ) {
        let name = self
            .sessions
            .get(key)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        match self.connect(
            key,
            server,
            dimension,
            from.or_else(|| Some(server.to_string())),
        ) {
            Ok(()) => {
                let text = format!("§c{}", message);
                self.send_game(key, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            }
            Err(e) if !server.eq_ignore_ascii_case(&self.cfg.fallback) => {
                // (serveur retiré ou injoignable : le serveur de repli, en dernier recours)
                let fallback = self.cfg.fallback.clone();
                warn!(
                    "{} : retour sur {} impossible ({}), essai sur {}",
                    name, server, e, fallback
                );
                self.reroute(key, &fallback, 0, Some(server.to_string()), message);
            }
            Err(e) => {
                warn!("{} : repli impossible ({})", name, e);
                self.disconnect(
                    key,
                    &format!("{}\nLe réseau est momentanément indisponible.", message),
                );
            }
        }
    }

    /// La liaison vers le serveur s'est fermée.
    fn link_closed(&mut self, key: &SocketAddr, why: Option<&'static str>) {
        let Some(s) = self.sessions.get_mut(key) else {
            return;
        };
        if let Some(link) = s.link.take() {
            link.close();
        }
        if s.closing {
            return;
        }
        let name = s.name.clone();
        let server = s.server.clone();
        let fallback = self.cfg.fallback.clone();
        match s.arriving.take() {
            // Le serveur visé a refusé le transfert (complet, banni…) ou ne répond pas : retour
            // au serveur quitté, sinon au serveur de repli
            Some(a) if a.transfer => {
                let reason = a
                    .refusal
                    .unwrap_or_else(|| "Ce serveur est indisponible pour le moment.".into());
                info!(
                    "{} : arrivée sur {} refusée ({})",
                    name,
                    server,
                    crate::log::clean(&reason, 120)
                );
                let back = a
                    .from
                    .filter(|f| !f.eq_ignore_ascii_case(&server))
                    .unwrap_or(fallback.clone());
                if back.eq_ignore_ascii_case(&server) {
                    self.disconnect(key, &reason);
                } else {
                    self.reroute(key, &back, 0, Some(server), &reason);
                }
            }
            // Première arrivée : rien n'est encore affiché, le serveur a dit pourquoi
            Some(_) => {
                info!("{} : refusé par {}", name, server);
                self.nether.close(key, Duration::from_millis(1500));
                if let Some(s) = self.sessions.get_mut(key) {
                    s.closing = true;
                }
            }
            // En jeu, liaison coupée sans fin normale : le serveur s'est arrêté ou a planté
            None => {
                warn!(
                    "{} : liaison avec {} coupée ({}), retour sur {}",
                    name,
                    server,
                    why.unwrap_or("serveur arrêté"),
                    fallback
                );
                if fallback.eq_ignore_ascii_case(&server) {
                    self.disconnect(
                        key,
                        "Le serveur redémarre. Reconnectez-vous dans un instant.",
                    );
                } else {
                    self.reroute(
                        key,
                        &fallback,
                        0,
                        Some(server),
                        "Le serveur où vous étiez s'est arrêté : retour au lobby.",
                    );
                }
            }
        }
    }

    fn check_timeouts(&mut self) {
        let now = Instant::now();
        let mut late_login = Vec::new();
        let mut late_arrival = Vec::new();
        for (k, s) in self.sessions.iter_mut() {
            if s.closing {
                continue;
            }
            if s.stage != Stage::Linked && now.duration_since(s.connected_at) > LOGIN_TIMEOUT {
                late_login.push(*k);
            }
            if let Some(a) = s.arriving.as_mut() {
                // (le jeu n'a pas fini de recevoir ce qui lui est destiné : ça avance encore)
                if self.nether.backlog(k) > 0 {
                    a.progress = now;
                }
                if arrival_late(a, now) {
                    late_arrival.push(*k);
                }
            }
        }
        for k in late_login {
            self.nether.abort(&k, "connexion trop lente");
        }
        for k in late_arrival {
            // (comme une liaison fermée pendant l'arrivée)
            if let Some(a) = self.sessions.get_mut(&k).and_then(|s| s.arriving.as_mut()) {
                a.refusal
                    .get_or_insert_with(|| "Ce serveur met trop de temps à répondre.".into());
            }
            let transfer = self
                .sessions
                .get(&k)
                .and_then(|s| s.arriving.as_ref())
                .map(|a| a.transfer)
                .unwrap_or(false);
            if transfer {
                self.link_closed(&k, Some("délai dépassé"));
            } else {
                self.disconnect(&k, "Le serveur met trop de temps à répondre. Réessayez.");
            }
        }
    }

    // --- Console -------------------------------------------------------------------------

    /// Une commande de la console. Faux : arrêt demandé.
    fn command(&mut self, line: &str) -> bool {
        let mut words = line.split_whitespace();
        match words.next().unwrap_or("") {
            "" => {}
            "stop" | "end" => return false,
            "list" => {
                let mut by_server: HashMap<String, Vec<String>> = HashMap::new();
                for s in self.sessions.values().filter(|s| s.stage == Stage::Linked) {
                    by_server
                        .entry(s.server.clone())
                        .or_default()
                        .push(s.name.clone());
                }
                info!("{} joueur(s) sur le réseau", self.sessions.len());
                for (server, mut names) in by_server {
                    names.sort();
                    info!("  {} ({}) : {}", server, names.len(), names.join(", "));
                }
            }
            "addserver" => {
                let (Some(name), Some(address)) = (words.next(), words.next()) else {
                    info!("Usage : addserver <nom> <adresse:port> [alias…]");
                    return true;
                };
                let aliases = words.map(|w| w.to_string()).collect();
                match self.cfg.add_server(name, address, aliases) {
                    Ok(true) => info!(
                        "Serveur ajouté : {} ({}) — pour le garder au redémarrage, ajoutez-le à proxy.yml",
                        name, address
                    ),
                    Ok(false) => info!("Serveur changé : {} ({})", name, address),
                    Err(e) => info!("{}", e),
                }
            }
            "removeserver" => {
                let Some(name) = words.next() else {
                    info!("Usage : removeserver <nom>");
                    return true;
                };
                match self.cfg.remove_server(name) {
                    Ok(b) => info!(
                        "Serveur retiré : {} ({} joueur(s) y restent jusqu'à leur départ)",
                        b.name,
                        self.players_on(&b.name)
                    ),
                    Err(e) => info!("{}", e),
                }
            }
            "reload" => self.reload(),
            cmd @ ("op" | "deop" | "ops") => self.op_command(cmd, words.next()),
            "whitelist" | "allowlist" => {
                let args: Vec<&str> = words.collect();
                self.whitelist_command(&args);
            }
            "servers" => {
                for b in &self.cfg.servers {
                    let n = self
                        .sessions
                        .values()
                        .filter(|s| s.server.eq_ignore_ascii_case(&b.name))
                        .count();
                    info!("  {} — {} — {} joueur(s)", b.name, b.address, n);
                }
            }
            "send" => {
                let (Some(player), Some(server)) = (words.next(), words.next()) else {
                    info!("Usage : send <joueur> <serveur>");
                    return true;
                };
                let Some(key) = self.find_player(player) else {
                    info!("{} n'est pas connecté", player);
                    return true;
                };
                if self.cfg.find(server).is_none() {
                    info!("Serveur inconnu : {}", server);
                    return true;
                }
                // (sans passer par le serveur actuel : l'écran n'est pas vidé, c'est le
                // serveur d'arrivée qui reprend tout ; pour un transfert propre, passer par
                // un plugin)
                let from = self.sessions.get(&key).map(|s| s.server.clone());
                if let Err(e) = self.connect(&key, server, 0, from) {
                    info!("{}", e);
                }
            }
            "kick" => {
                let Some(player) = words.next() else {
                    info!("Usage : kick <joueur> [motif]");
                    return true;
                };
                let reason: Vec<&str> = words.collect();
                let reason = if reason.is_empty() {
                    "Exclu du réseau.".to_string()
                } else {
                    reason.join(" ")
                };
                match self.find_player(player) {
                    Some(key) => self.disconnect(&key, &reason),
                    None => info!("{} n'est pas connecté", player),
                }
            }
            "alert" => {
                let text: Vec<&str> = words.collect();
                let text = format!("§d[Réseau] §f{}", text.join(" "));
                let keys: Vec<SocketAddr> = self
                    .sessions
                    .iter()
                    .filter(|(_, s)| s.stage == Stage::Linked)
                    .map(|(k, _)| *k)
                    .collect();
                for k in keys {
                    self.send_game(&k, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
            }
            other => info!(
                "Commande inconnue : {} (list, servers, send, kick, alert, addserver, removeserver, whitelist, op, deop, ops, reload, stop)",
                crate::log::clean(other, 32)
            ),
        }
        true
    }

    fn find_player(&self, name: &str) -> Option<SocketAddr> {
        self.sessions
            .iter()
            .find(|(_, s)| s.name.eq_ignore_ascii_case(name))
            .map(|(k, _)| *k)
    }
}

/// Texte d'un paquet Disconnect (raison, caché ?, message).
fn read_disconnect(body: &[u8]) -> String {
    let mut pos = 0;
    let _ = bedrock::read_vari32(body, &mut pos);
    let hidden = body.get(pos).copied().unwrap_or(1) != 0;
    pos += 1;
    if hidden {
        return "Ce serveur a refusé votre arrivée.".into();
    }
    let len = bedrock::read_varu32(body, &mut pos).unwrap_or(0) as usize;
    body.get(pos..pos.saturating_add(len))
        .map(|b| String::from_utf8_lossy(b).chars().take(256).collect())
        .unwrap_or_else(|| "Ce serveur a refusé votre arrivée.".into())
}

/// Date de modification d'un fichier (None s'il n'existe pas).
fn file_stamp(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_reads_back() {
        let c = ProxyConfig::parse(TEMPLATE).unwrap();
        assert_eq!(c.port, 19132);
        assert_eq!(c.servers.len(), 1);
        assert_eq!(c.default, "lobby");
        assert!(c.xbox_auth);
        assert!(!c.white_list);
        assert_eq!(c.white_list_file, "white-list.txt");
        let on =
            ProxyConfig::parse(&TEMPLATE.replace("white-list: false", "white-list: true")).unwrap();
        assert!(on.white_list);
    }

    #[test]
    fn servers_are_found_by_name_alias_or_address() {
        let c = ProxyConfig::parse(
            "servers:\n  lobby:\n    address: \"127.0.0.1:19150\"\n  survie:\n    address: \"127.0.0.1:19151\"\n    aliases: [\"play.exemple.fr:19133\"]\ndefault: lobby\n",
        )
        .unwrap();
        assert_eq!(c.find("survie").unwrap().name, "survie");
        assert_eq!(c.find("Survie:19132").unwrap().name, "survie");
        assert_eq!(c.find("127.0.0.1:19151").unwrap().name, "survie");
        assert_eq!(c.find("play.exemple.fr:19133").unwrap().name, "survie");
        assert_eq!(c.find("lobby:1").unwrap().name, "lobby");
        assert!(c.find("autre:19132").is_none());
    }

    #[test]
    fn servers_are_added_and_removed_while_running() {
        let mut c = ProxyConfig::parse(TEMPLATE).unwrap();
        assert_eq!(
            c.add_server("bedwars-1", "127.0.0.1:19160", vec![]),
            Ok(true)
        );
        assert_eq!(c.find("bedwars-1").unwrap().address, "127.0.0.1:19160");
        assert_eq!(
            c.add_server("BedWars-1", "127.0.0.1:19161", vec!["bw".into()]),
            Ok(false)
        );
        assert_eq!(c.find("bw:19132").unwrap().address, "127.0.0.1:19161");
        assert!(c.add_server("mauvais nom", "127.0.0.1:1", vec![]).is_err());
        assert!(c.add_server("x", "sans-port", vec![]).is_err());
        assert!(
            c.remove_server("lobby").is_err(),
            "le serveur d'arrivée reste"
        );
        assert_eq!(c.remove_server("bedwars-1").unwrap().name, "BedWars-1");
        assert!(c.find("bedwars-1").is_none());
        assert!(c.remove_server("bedwars-1").is_err());
    }

    #[test]
    fn disconnect_messages_are_read() {
        assert_eq!(read_disconnect(&bedrock::disconnect("Banni")), "Banni");
    }

    #[test]
    fn a_first_arrival_downloading_packs_is_not_cut_at_fifteen_seconds() {
        let t0 = Instant::now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        let arrival = |transfer: bool, progress: u64| Arrival {
            since: t0,
            progress: at(progress),
            transfer,
            from: None,
            refusal: None,
        };
        // Première arrivée : 40 s de packs qui avancent encore, puis 15 s de silence
        assert!(!arrival_late(&arrival(false, 38), at(40)));
        assert!(!arrival_late(&arrival(false, 30), at(45)));
        assert!(arrival_late(&arrival(false, 30), at(46)));
        // … jamais au-delà de FIRST_ARRIVAL_MAX
        assert!(arrival_late(&arrival(false, 600), at(601)));
        // Transfert : 15 s en tout, même si le serveur parle
        assert!(!arrival_late(&arrival(true, 14), at(14)));
        assert!(arrival_late(&arrival(true, 16), at(16)));
    }
}
