//! Configuration : `server.properties` (les réglages de PocketMine-MP, sous le même nom) et
//! `basalt.yml` (tout le reste, par section, mécaniques du jeu comprises). Les deux sont créés
//! avec les valeurs par défaut s'ils manquent.

use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Config {
    pub server_name: String,
    pub sub_motd: String,
    /// Langue des messages du serveur (`server.language`), celle des joueurs dont la langue
    /// du jeu n'est pas traduite
    pub language: String,
    /// Fuseau des heures du journal (`server.timezone`) : auto, UTC, +01:00…
    pub timezone: String,
    /// Prévenir dans la console quand une version plus récente de Basalt est publiée
    pub update_check: bool,
    /// Mémoire à ne pas dépasser, en Mo (0 : pas de limite)
    pub max_memory_mb: u64,
    pub ip: String,
    pub port: u16,
    pub max_players: u32,
    pub game_version: String,
    pub protocol: i32,
    pub min_protocol: i32,
    pub max_protocol: i32,
    pub gamemode: String,
    pub world_name: String,
    pub view_distance: i32,
    /// Distance de simulation (en chunks) : au-delà, les créatures restent figées (`tick-distance`)
    pub tick_distance: i32,
    pub debug: bool,
    /// Mise au point : renvoie le terrain sous d'autres formes aux joueurs entrés (`debug-probes`)
    pub probes: bool,
    pub max_per_ip: usize,
    pub xbox_auth: bool,
    /// Joueurs simulés acceptés sans compte Xbox, depuis la machine du serveur seulement
    pub local_bots: bool,
    /// Clé qui laisse entrer des joueurs simulés depuis une autre machine (vide : personne)
    pub bot_key: String,
    /// Expériences du jeu annoncées aux joueurs (`server.experiments`), par leur nom
    pub experiments: Vec<String>,
    /// Liste blanche : seuls les joueurs de `white-list.txt` (et les opérateurs) peuvent entrer
    pub white_list: bool,
    /// Inventaire gardé à la mort (règle « keepInventory » du jeu). Non : il tombe au sol.
    pub keep_inventory: bool,
    /// Compresser ce que le serveur envoie (chunks, gros paquets)
    pub network_compression: bool,
    /// Terrain des nouveaux mondes : « vanilla » (relief, biomes, grottes), « flat » (plat) ou
    /// « plugin:<nom> »
    pub level_type: String,
    /// Graine des nouveaux mondes (vide : au hasard)
    pub level_seed: String,
    /// Dossier du serveur : celui de `server.properties`, où vivent `ops.txt` et `white-list.txt`
    pub root: std::path::PathBuf,
    /// Fichier de configuration, quand elle en vient (pour y enregistrer un changement)
    pub file: Option<std::path::PathBuf>,
    pub http_signaling: bool,
    pub nethernet_udp_port: u16,
    /// Fils entre lesquels les liaisons NetherNet sont réparties (1 à 16)
    /// 0 : « auto » (d'après max-players et les cœurs, voir `nethernet_threads_for`)
    pub nethernet_threads: usize,
    pub public_ip: String,
    pub identity_domain: String,
    pub identity_cpk_jwk: bool,
    pub movement_check: bool,
    /// Refuser un bloc dur cassé sans avoir été miné le temps qu'il faut (`players.break-check`)
    pub break_check: bool,
    /// Ramener au sol un joueur en survie qui tient en l'air sans raison (`players.fly-check`)
    pub fly_check: bool,
    /// Replacer un joueur qui entre dans un bloc plein (`players.wall-check`)
    pub wall_check: bool,
    /// Vitesse au sol acceptée en survie, en blocs par seconde (`players.max-speed`)
    pub max_speed: f32,
    /// Chaque connexion arrive au point d'apparition du monde principal (`players.join-at-spawn`)
    pub join_at_spawn: bool,
    /// Recul d'un coup entre joueurs : poussée horizontale et vers le haut
    /// (`players.knockback`, `players.knockback-vertical`)
    pub knockback: f32,
    pub knockback_vertical: f32,
    /// Ticks d'invulnérabilité après un coup entre joueurs (`players.hit-delay`, le jeu : 10)
    pub hit_delay: u64,
    /// Portée d'un coup entre joueurs, des yeux à la boîte de la cible (`players.combat-reach`,
    /// 0 : pas de contrôle)
    pub combat_reach: f32,
    /// Coups par seconde au plus (`players.max-cps`, 0 : pas de limite)
    pub max_cps: u32,
    /// Écart au plus entre le regard et la cible, en degrés (`players.combat-angle`, 0 : pas
    /// de contrôle)
    pub combat_angle: f32,
    /// Un joueur vivant qui n'envoie plus aucun mouvement pendant ce temps a un jeu figé et
    /// est déconnecté. Large : un jeu mis en pause ou réduit dans la barre des tâches se tait
    /// un moment (pas de réglage dans les fichiers : 60 s ; les tests le raccourcissent).
    pub freeze_after: std::time::Duration,
    pub show_players: bool,
    /// Animaux (vaches, cochons, moutons, poules) autour des joueurs
    pub spawn_animals: bool,
    /// Des monstres apparaissent la nuit autour des joueurs en survie
    pub spawn_monsters: bool,
    /// Difficulté du jeu (`difficulty` dans server.properties), changée en jeu par `/difficulty`
    pub difficulty: crate::utils::difficulty::Difficulty,
    /// Port de l'API de gestion à distance (0 : éteinte)
    pub api_port: u16,
    /// Adresse sur laquelle l'API écoute (127.0.0.1 : la machine elle-même seulement)
    pub api_bind: String,
    /// Tests : ouvre l'API sur un port choisi par le système, écrit dans api-port.txt
    pub api_test: bool,
    /// Port RCON (TCP) ; fermé tant que `rcon_password` est vide
    pub rcon_port: u16,
    pub rcon_bind: String,
    pub rcon_password: String,
    /// Derrière le proxy (`basalt proxy`) : liaison où le proxy amène les joueurs
    pub proxy_enabled: bool,
    pub proxy_bind: String,
    pub proxy_port: u16,
    /// Fichier du secret partagé avec le proxy
    pub proxy_secret_file: String,
    /// Les joueurs n'entrent que par le proxy : signalisation et NetherNet fermés
    pub proxy_only: bool,
    /// Adresses autorisées à ouvrir une liaison (vide : toutes)
    pub proxy_allowed: Vec<String>,
    /// Query (UDP, sites de classement) ; port 0 : celui du serveur
    pub query_enabled: bool,
    pub query_port: u16,
    /// Sauvegardes planifiées : toutes les N minutes (0 : jamais), en gardant les K dernières
    pub backup_interval: u32,
    pub backup_keep: usize,
    pub backup_dir: String,
    /// Les explosions des monstres cassent les blocs
    pub mob_griefing: bool,
    /// Le feu brûle les blocs et gagne du terrain (`fire-spreads`)
    pub fire_spreads: bool,
    /// Les mécaniques du jeu, coupées une à une dans basalt.yml (section gameplay)
    pub vanilla: crate::utils::vanilla::Vanilla,
    /// La pluie et l'orage viennent et repartent d'eux-mêmes (`weather-cycle`)
    pub weather_cycle: bool,
    pub player_view: i32,
    pub max_visible: usize,
    /// Positions d'autres joueurs envoyées à chacun, par seconde au plus (`players.position-budget`)
    pub position_budget: u64,
    /// Rayon, en blocs, des joueurs suivis au plus près (`players.close-range`)
    pub close_range: u32,
    pub auth_keys_file: String,
    pub plugins_dir: String,
    /// Dossier des données des plugins : `plugin_data/<plugin>/`
    pub plugin_data_dir: String,
    /// Dossier où le monde est enregistré
    pub world_dir: String,
    /// Nom du monde principal : son dossier est `worlds/<level-name>` (comme le serveur du jeu)
    pub level_name: String,
    /// Bac à sable des plugins
    pub plugin_sandbox: bool,
    /// Annoncer les commandes des plugins au jeu (« / » avec autocomplétion)
    pub commands_in_game: bool,
    /// Prévenir quand le catalogue du site publie une version plus récente d'un plugin installé
    pub plugin_update_check: bool,
    /// Plugins dispensés du bac à sable (noms séparés par des virgules)
    pub plugin_trusted: String,
    /// Serveurs de bases de données que les plugins protégés peuvent joindre, en plus de
    /// cette machine (« hôte » ou « hôte:port », séparés par des virgules)
    pub plugin_database_hosts: String,
    /// Les plugins peuvent faire des requêtes HTTP (`plugins.http`)
    pub plugin_http: bool,
    /// Adresses de cette machine ou du réseau local que les plugins protégés peuvent joindre
    /// en HTTP (« hôte » ou « hôte:port », séparés par des virgules)
    pub plugin_http_hosts: String,
    /// Mémoire maximale d'un plugin protégé, en Mo
    pub plugin_memory_mb: usize,
    pub timeout_secs: u64,
    /// Transport de test (TCP, cette machine seulement) : ouvert par les tests de bout en
    /// bout, jamais par server.properties
    pub test_transport: bool,
}

impl Default for Config {
    /// Valeurs par défaut, celles du fichier server.properties créé au premier démarrage.
    fn default() -> Self {
        Config {
            server_name: "Serveur Basalt".into(),
            sub_motd: "Basalt".into(),
            language: "en".into(),
            timezone: "auto".into(),
            update_check: true,
            max_memory_mb: 1024,
            ip: "0.0.0.0".into(),
            port: 19132,
            max_players: 20,
            game_version: "1.26.65".into(),
            protocol: 2225,
            min_protocol: crate::versions::MIN_PROTOCOL,
            max_protocol: crate::versions::max_protocol(),
            gamemode: "survival".into(),
            world_name: "Monde".into(),
            view_distance: 6,
            tick_distance: 4,
            debug: false,
            probes: false,
            max_per_ip: 5,
            xbox_auth: true,
            local_bots: false,
            bot_key: String::new(),
            experiments: Vec::new(),
            white_list: false,
            keep_inventory: false,
            network_compression: true,
            level_type: "vanilla".into(),
            level_seed: String::new(),
            root: std::path::PathBuf::from("."),
            file: None,
            http_signaling: true,
            nethernet_udp_port: 19140,
            nethernet_threads: 0,
            public_ip: String::new(),
            identity_domain: "basalt.local".into(),
            identity_cpk_jwk: true,
            movement_check: true,
            break_check: true,
            fly_check: false,
            wall_check: false,
            max_speed: 10.0,
            join_at_spawn: false,
            knockback: 0.4,
            knockback_vertical: 0.4,
            hit_delay: 10,
            combat_reach: 3.6,
            max_cps: 20,
            combat_angle: 90.0,
            freeze_after: std::time::Duration::from_secs(60),
            show_players: true,
            spawn_animals: true,
            spawn_monsters: true,
            difficulty: crate::utils::difficulty::Difficulty::Normal,
            api_port: 0,
            api_bind: "127.0.0.1".into(),
            rcon_port: 25575,
            rcon_bind: "0.0.0.0".into(),
            rcon_password: String::new(),
            proxy_enabled: false,
            proxy_bind: "127.0.0.1".into(),
            proxy_port: 19150,
            proxy_secret_file: "proxy-secret.key".into(),
            proxy_only: true,
            proxy_allowed: vec!["127.0.0.1".into()],
            query_enabled: false,
            query_port: 0,
            backup_interval: 0,
            backup_keep: 5,
            backup_dir: "backups".into(),
            api_test: false,
            mob_griefing: true,
            fire_spreads: true,
            vanilla: crate::utils::vanilla::Vanilla::default(),
            weather_cycle: true,
            player_view: 4,
            max_visible: usize::MAX,
            position_budget: 900,
            close_range: 24,
            auth_keys_file: String::new(),
            plugins_dir: "plugins".into(),
            plugin_data_dir: "plugin_data".into(),
            world_dir: "worlds/world".into(),
            level_name: "world".into(),
            plugin_sandbox: true,
            commands_in_game: true,
            plugin_update_check: true,
            plugin_trusted: String::new(),
            plugin_database_hosts: String::new(),
            plugin_http: true,
            plugin_http_hosts: String::new(),
            plugin_memory_mb: 64,
            timeout_secs: 10,
            test_transport: false,
        }
    }
}

/// `server.properties` : les réglages de PocketMine-MP que Basalt reprend, sous le même nom.
/// (clé du fichier, nom interne : la section et la clé de basalt.yml pour tout le reste).
const PROPERTIES: &[(&str, &str, &str)] = &[
    (
        "motd",
        "server.name",
        "Nom du serveur, affiché dans la liste des serveurs du jeu",
    ),
    (
        "server-ip",
        "network.ip",
        "Adresse d'écoute (0.0.0.0 : toutes les adresses de la machine)",
    ),
    (
        "server-port",
        "network.port",
        "Port de connexion (TCP, signalisation NetherNet) : à ouvrir dans le pare-feu",
    ),
    ("max-players", "server.max-players", "Places"),
    (
        "gamemode",
        "server.gamemode",
        "Mode de jeu des nouveaux joueurs : survival, creative, adventure ou spectator",
    ),
    (
        "white-list",
        "players.white-list",
        "on : seuls les joueurs de white-list.txt (et les opérateurs) entrent",
    ),
    (
        "xbox-auth",
        "players.xbox-auth",
        "on : seuls les joueurs connectés à leur compte Xbox entrent, pseudo vérifié",
    ),
    (
        "difficulty",
        "world.difficulty",
        "Difficulté : peaceful, easy, normal ou hard (ou 0 à 3)",
    ),
    (
        "pvp",
        "gameplay.pvp",
        "on : les joueurs peuvent se blesser entre eux",
    ),
    (
        "level-name",
        "world.name",
        "Monde principal : son dossier est worlds/<level-name>",
    ),
    (
        "level-type",
        "world.type",
        "Terrain d'un nouveau monde : vanilla, flat, void, ou plugin:<nom>",
    ),
    (
        "level-seed",
        "world.seed",
        "Graine d'un nouveau monde : un nombre ou un texte ; vide : au hasard",
    ),
    (
        "view-distance",
        "world.view-distance",
        "Distance de vue, en chunks (2 à 16)",
    ),
];

/// Noms des versions précédentes de Basalt (fichier sans sections, puis réglages « à
/// points ») -> nom interne. Un ancien fichier est converti au démarrage.
const LEGACY: &[(&str, &str)] = &[
    ("server-name", "server.name"),
    ("sub-motd", "server.sub-motd"),
    ("server.motd", "server.sub-motd"),
    ("world-name", "world.display-name"),
    ("public-ip", "network.public-ip"),
    ("nethernet-signaling", "network.signaling"),
    ("nethernet-udp-port", "network.udp-port"),
    ("nethernet-threads", "network.threads"),
    ("network-compression", "network.compression"),
    ("max-connections-per-ip", "network.max-connections-per-ip"),
    ("timeout", "network.timeout"),
    ("identity-domain", "network.identity-domain"),
    ("identity-cpk-format", "network.identity-cpk-format"),
    ("game-version", "versions.game-version"),
    ("protocol", "versions.protocol"),
    ("min-protocol", "versions.min-protocol"),
    ("max-protocol", "versions.max-protocol"),
    ("world-dir", "world.dir"),
    ("tick-distance", "world.tick-distance"),
    ("auth-keys-file", "players.auth-keys-file"),
    ("local-bots", "players.local-bots"),
    ("bot-key", "players.bot-key"),
    ("movement-check", "players.movement-check"),
    ("fly-check", "players.fly-check"),
    ("wall-check", "players.wall-check"),
    ("max-speed", "players.max-speed"),
    ("join-at-spawn", "players.join-at-spawn"),
    ("knockback", "players.knockback"),
    ("knockback-vertical", "players.knockback-vertical"),
    ("hit-delay", "players.hit-delay"),
    ("combat-reach", "players.combat-reach"),
    ("max-cps", "players.max-cps"),
    ("combat-angle", "players.combat-angle"),
    ("show-players", "players.show-players"),
    ("player-view-distance", "players.view-distance"),
    ("max-visible-players", "players.max-visible"),
    ("plugins-dir", "plugins.dir"),
    ("plugin-data-dir", "plugins.data-dir"),
    ("plugin-sandbox", "plugins.sandbox"),
    ("plugin-trusted", "plugins.trusted"),
    ("plugin-memory-mb", "plugins.memory-mb"),
    ("plugin-database-hosts", "plugins.database-hosts"),
    ("plugin-http", "plugins.http"),
    ("plugin-http-hosts", "plugins.http-hosts"),
    ("commands-in-game", "plugins.commands-in-game"),
    ("api-port", "api.port"),
    ("api-bind", "api.bind"),
    ("rcon.port", "rcon.port"),
    ("rcon.password", "rcon.password"),
    ("enable-rcon", "rcon.enabled"),
    ("enable-query", "query.enabled"),
    ("query.port", "query.port"),
    ("debug-packets", "debug.packets"),
    ("debug-probes", "debug.probes"),
    ("keep-inventory", "gameplay.keep-inventory"),
    ("spawn-animals", "gameplay.spawn-animals"),
    ("spawn-monsters", "gameplay.spawn-monsters"),
    ("mob-griefing", "gameplay.mob-griefing"),
    ("fire-spreads", "gameplay.fire-spreads"),
    ("weather-cycle", "gameplay.weather-cycle"),
];

/// Réglages de basalt.yml que le modèle ne montre pas (rares, de diagnostic).
const HIDDEN: &[&str] = &[
    "world.dir",
    "debug.probes",
    "network.identity-domain",
    "network.identity-cpk-format",
];

/// Nom interne d'une clé lue dans un fichier (PocketMine, ancien Basalt ou déjà interne).
fn internal(key: &str) -> String {
    if let Some(p) = PROPERTIES.iter().find(|p| p.0 == key) {
        return p.1.to_string();
    }
    if let Some(l) = LEGACY.iter().find(|l| l.0 == key) {
        return l.1.to_string();
    }
    key.to_string()
}

/// basalt.yml : tout ce qui n'est pas dans server.properties, rangé par section. La section
/// `gameplay` (les mécaniques du jeu) est ajoutée à la fin par `yml_template`.
const YML: &str = "\
# Réglages de Basalt. Les réglages principaux (nom, port, places, monde…) sont dans
# server.properties, avec les mêmes noms que PocketMine-MP ; tout le reste est ici.
# Après une modification, redémarrez le serveur.

server:
  # Seconde ligne affichée dans la liste des serveurs
  sub-motd: \"Basalt\"
  # Langue des messages (en, fr, ou un fichier ajouté dans le dossier lang). Chaque joueur
  # reçoit ceux du jeu dans la langue de son jeu quand Basalt l'a ; sinon, celle-ci
  language: en
  # Fuseau horaire des heures du journal : auto (celui du système, heure d'été comprise),
  # UTC, ou un décalage comme +01:00
  timezone: auto
  # Prévient dans la console quand une version plus récente de Basalt est publiée
  check-updates: true
  # Expériences du jeu à activer chez les joueurs, séparées par des virgules (vide : aucune).
  # Exemple : y_2026_drop_4. Sans elle, le contenu expérimental est retiré du menu créatif.
  # Ce contenu n'est pas fini côté Mojang, et Basalt ne lui donne aucun comportement propre
  experiments: \"\"
  # Mémoire que le serveur s'efforce de ne pas dépasser, en Mo (0 : pas de limite). Au-delà,
  # il garde moins de terrain en mémoire (régénéré ou relu au besoin) et le dit dans la console
  max-memory: 1024

network:
  # Port UDP de la liaison WebRTC (transport NetherNet) : à ouvrir aussi dans le pare-feu
  udp-port: 19140
  # Adresse IP publique, si le serveur est derrière une box ou un NAT
  # (vide : l'adresse sur laquelle le joueur s'est connecté)
  public-ip: \"\"
  # false : ferme la signalisation (plus aucun joueur ne peut entrer)
  signaling: true
  # Fils qui se partagent les liaisons des joueurs (chiffrement, lecture, envoi), de 1 à 16,
  # ou auto : un fil pour 150 places, sans dépasser la moitié des cœurs
  threads: auto
  # Compression de ce que le serveur envoie (les chunks sont environ 8 fois plus petits).
  # false : moins de calcul, beaucoup plus de bande passante (réseau local)
  compression: true
  # Connexions simultanées autorisées depuis une même adresse IP
  max-connections-per-ip: 5
  # Secondes sans nouvelles avant de considérer un joueur comme parti
  timeout: 10

versions:
  # Version annoncée dans la liste des serveurs (la plus courante chez vos joueurs)
  game-version: \"1.26.65\"
  protocol: 2225
  # Versions acceptées, par numéro de protocole :
  #   2225 = 1.26.60 à 1.26.66    2259 = préversion 1.26.70
  # max-protocol: auto accepte aussi les versions publiées depuis par bedrock-data (données
  # téléchargées par ./update.sh) ; un numéro fixe la limite
  min-protocol: 2225
  max-protocol: auto

world:
  # Nom du monde affiché en jeu
  display-name: \"Monde\"
  # Distance de simulation, en chunks (4 à 12) : au-delà, les créatures restent figées
  tick-distance: 4

players:
  # Vide : les clés de vérification Xbox sont téléchargées automatiquement ; sinon, chemin
  # d'un fichier de clés fourni à la main
  auth-keys-file: \"\"
  # true : des joueurs simulés (outil basalt-bots) entrent sans compte Xbox, depuis cette
  # machine seulement (127.0.0.1) et avec un pseudo qui commence par « Bot »
  local-bots: false
  # Clé (16 caractères au moins, lettres et chiffres) qui laisse entrer des joueurs simulés
  # depuis une autre machine, sans compte Xbox. Vide : personne. À vider après un test de charge
  bot-key: \"\"
  # true : les déplacements impossibles (vitesse, téléportation) sont refusés
  movement-check: true
  # true : un joueur en survie qui tient en l'air sans raison est ramené au sol.
  # À l'essai : coupé par défaut, à activer d'abord sur un serveur de test
  fly-check: false
  # true : un joueur qui entre dans un bloc plein (traversée des murs) est replacé. À l'essai
  wall-check: false
  # true : chaque connexion arrive au point d'apparition du monde principal (un lobby), au lieu
  # de l'endroit où le joueur s'était arrêté. Le point se règle avec /setworldspawn
  join-at-spawn: false
  # Vitesse au sol acceptée en survie (blocs par seconde ; courir en sautant : environ 7).
  # Rapidité, glace et élans donnés par le serveur (recul, tremplins) sont comptés en plus
  max-speed: 10
  # Recul d'un coup entre joueurs : poussée horizontale et vers le haut (le jeu : 0.4 et 0.4)
  knockback: 0.4
  knockback-vertical: 0.4
  # Ticks d'invulnérabilité après un coup entre joueurs (le jeu : 10, une demi-seconde ;
  # moins pour un PvP en combo)
  hit-delay: 10
  # Anti-triche au combat entre joueurs. Portée d'un coup, des yeux à la cible (le jeu : 3) ;
  # 0 : pas de contrôle
  combat-reach: 3.6
  # Coups par seconde au plus (autoclic) ; au-delà, les coups ne comptent pas. 0 : pas de limite
  max-cps: 20
  # Écart au plus entre le regard et la cible, en degrés (killaura) ; 0 : pas de contrôle
  combat-angle: 90
  # true : les joueurs se voient entre eux
  show-players: true
  # Distance, en chunks, jusqu'à laquelle un joueur voit les autres
  view-distance: 4
  # Autres joueurs affichés à chacun, au plus (0 : pas de plafond). Dans une très grosse
  # foule, un plafond (48 par exemple, 500 au plus) réduit fortement le trafic
  max-visible: 0
  # Positions des autres joueurs envoyées à chacun, par seconde au plus (0 : sans limite).
  # Elles vont d'abord aux plus proches ; dans une foule, les plus lointains sont rafraîchis
  # moins souvent. 900 demande environ 18 Ko/s par joueur dans la plus grosse foule. Pour du
  # combat entre joueurs en masse, montez à 2500 ou plus (50 Ko/s par joueur : vérifiez le
  # débit du serveur)
  position-budget: 900
  # Rayon, en blocs, dans lequel les autres joueurs sont suivis au plus près (20 fois par
  # seconde tant que le budget le permet). Au-delà et jusqu'à 2,7 fois ce rayon : de 3 à 10
  # fois par seconde. 32 ou 48 pour du combat à l'arc
  close-range: 24

plugins:
  # Dossier des plugins : un dossier par plugin (plugin.yml, src/, resources/)
  dir: \"plugins\"
  # Dossier des données des plugins : plugin_data/<plugin>/ (config.yml, sauvegardes)
  data-dir: \"plugin_data\"
  # true : chaque plugin est protégé (pas d'accès au système, temps et mémoire plafonnés)
  sandbox: true
  # Plugins de confiance, dispensés de cette protection : [NomA, NomB]
  trusted: []
  # Mémoire maximale d'un plugin protégé, en Mo
  memory-mb: 64
  # Serveurs de bases de données (MySQL) que les plugins protégés peuvent joindre, en plus de
  # cette machine : [db.exemple.fr, 10.0.0.5:3306]
  database-hosts: []
  # Requêtes HTTP des plugins (boutique, webhooks Discord…). Vers Internet seulement : une
  # adresse de cette machine ou du réseau local doit être listée dans http-hosts
  http: true
  http-hosts: []
  # Annonce les commandes des plugins au jeu (autocomplétion de /commande). Si le jeu se
  # déconnecte à l'entrée, mettez false le temps du diagnostic
  commands-in-game: true
  # Prévient (console et tableau de bord) quand le catalogue du site de Basalt publie une
  # version plus récente d'un plugin installé. Rien n'est installé tout seul ; seuls le nom et
  # la version des plugins partent vers le site
  check-updates: true

api:
  # Port de l'API de gestion à distance (0 : éteinte, voir docs/API.md). Les jetons sont
  # créés au premier démarrage : api-token.txt (lecture) et api-admin-token.txt (actions)
  port: 0
  # 127.0.0.1 : accessible depuis cette machine seulement. Les échanges ne sont pas
  # chiffrés : pour un accès distant, passez par un tunnel SSH ou un serveur HTTPS
  bind: \"127.0.0.1\"

rcon:
  # Mot de passe RCON (12 caractères au moins) ; vide : RCON fermé. Les échanges ne sont pas
  # chiffrés : réservez-le à un réseau de confiance ou à un tunnel
  password: \"\"
  port: 25575
  bind: \"0.0.0.0\"

backups:
  # Sauvegarde des mondes, des données des plugins et des réglages toutes les N minutes
  # (0 : jamais ; « backup » à la console en fait une tout de suite), dans backups/<date>/
  interval: 0
  # Nombre de sauvegardes gardées (les plus anciennes sont effacées)
  keep: 5
  dir: \"backups\"

query:
  # Répond aux sites de classement (protocole Query, UDP) : nom, joueurs, version
  enabled: false
  # 0 : le port du serveur
  port: 0

proxy:
  # true : ce serveur est placé derrière le proxy (« basalt proxy ») : le proxy vérifie le
  # compte Xbox des joueurs et les amène ici par une liaison signée, avec leur vraie adresse.
  # Les transferts entre serveurs du proxy se font alors sans écran de chargement
  enabled: false
  # Adresse et port (TCP) de la liaison. 127.0.0.1 : proxy sur cette machine ; sinon
  # l'adresse du réseau privé, jamais une adresse publique
  bind: \"127.0.0.1\"
  port: 19150
  # Secret partagé (créé au premier démarrage) : copiez ce même fichier sur le proxy et sur
  # chaque serveur. Gardez-le secret : il permet de se faire passer pour n'importe quel joueur
  secret-file: \"proxy-secret.key\"
  # true : les joueurs n'entrent QUE par le proxy (signalisation et NetherNet fermés) : le
  # serveur n'est pas joignable en direct, on ne peut pas contourner le proxy
  only: true
  # Adresses du proxy autorisées à ouvrir une liaison (vide : toutes ; le secret reste exigé)
  allowed: [127.0.0.1]

debug:
  # true : journalise chaque paquet reçu et envoyé
  packets: false
";

/// Le modèle complet de basalt.yml, section des mécaniques du jeu comprise.
fn yml_template() -> String {
    let mut t = YML.to_string();
    t.push_str("\n# Mécaniques du jeu : true (activée) ou false (coupée), pour tout le serveur. Un plugin\n# peut aller plus loin au cas par cas (annuler un dégât, changer un message de mort).\n# (Les coups entre joueurs se règlent avec pvp, dans server.properties.)\ngameplay:\n");
    for (key, doc) in crate::utils::vanilla::MOVED {
        let default = if key == "keep-inventory" {
            "false"
        } else {
            "true"
        };
        t.push_str(&format!("  # {}\n  {}: {}\n", doc, key, default));
    }
    for (key, doc) in crate::utils::vanilla::Vanilla::KEYS {
        if *key == "pvp" {
            continue;
        }
        t.push_str(&format!("  # {}\n  {}: true\n", doc, key));
    }
    t
}

/// Le modèle de server.properties.
fn properties_template() -> String {
    let mut t = String::from(
        "# Réglages principaux du serveur, avec les mêmes noms que PocketMine-MP.\n# Tous les autres (réseau, versions, plugins, API, mécaniques du jeu…) sont dans basalt.yml.\n# Après une modification, redémarrez le serveur.\n",
    );
    for (key, name, doc) in PROPERTIES {
        t.push_str(&format!("# {}\n{}={}\n", doc, key, default_of(name)));
    }
    t
}

/// Valeur par défaut d'un réglage de server.properties.
fn default_of(name: &str) -> &'static str {
    match name {
        "server.name" => "Serveur Basalt",
        "network.ip" => "0.0.0.0",
        "network.port" => "19132",
        "server.max-players" => "20",
        "server.gamemode" => "survival",
        "players.white-list" => "off",
        "players.xbox-auth" => "on",
        "gameplay.pvp" => "on",
        "world.difficulty" => "normal",
        "world.name" => "world",
        "world.type" => "vanilla",
        "world.seed" => "",
        "world.view-distance" => "6",
        _ => "",
    }
}

/// Toutes les clés que basalt.yml peut contenir (nom interne).
fn yml_keys() -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut section = String::new();
    for line in yml_template().lines() {
        if line.trim_start().starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            section = line.trim_end_matches(':').trim().to_string();
        } else if let Some((k, _)) = line.trim().split_once(':') {
            keys.push(format!("{}.{}", section, k.trim()));
        }
    }
    keys.extend(HIDDEN.iter().map(|k| k.to_string()));
    keys
}

/// « clé=valeur » par ligne (commentaires et lignes vides ignorés).
fn pairs(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        if let Some(i) = line.find('=') {
            map.insert(
                line[..i].trim().to_string(),
                line[i + 1..].trim().to_string(),
            );
        }
    }
    map
}

/// Les valeurs de basalt.yml, à plat : `network.udp-port` -> "19140". Une liste devient
/// « a,b ».
fn flatten(v: &crate::json::Value, prefix: &str, out: &mut HashMap<String, String>) {
    use crate::json::Value;
    match v {
        Value::Obj(fields) => {
            for (k, x) in fields {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{}.{}", prefix, k)
                };
                flatten(x, &key, out);
            }
        }
        Value::Arr(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|x| match x {
                    Value::Str(s) => s.clone(),
                    Value::Num(n) => crate::utils::yaml::format_number(*n),
                    Value::Bool(b) => b.to_string(),
                    _ => String::new(),
                })
                .filter(|s| !s.is_empty())
                .collect();
            out.insert(prefix.to_string(), parts.join(","));
        }
        Value::Str(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        Value::Num(n) => {
            out.insert(prefix.to_string(), crate::utils::yaml::format_number(*n));
        }
        Value::Bool(b) => {
            out.insert(prefix.to_string(), b.to_string());
        }
        Value::Null => {
            out.insert(prefix.to_string(), String::new());
        }
    }
}

/// Vrai ou faux, sous toutes les formes admises (true/on/yes, false/off/no).
fn truth(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// Valeur écrite dans basalt.yml : nombres, booléens et `auto` tels quels, le reste entre
/// guillemets ; une liste (`plugins.trusted`) entre crochets.
fn yml_value(key: &str, v: &str) -> String {
    if key == "plugins.trusted" || key == "plugins.database-hosts" || key == "plugins.http-hosts" {
        let parts: Vec<String> = v
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        return format!("[{}]", parts.join(", "));
    }
    if truth(v).is_some() && !v.trim().chars().all(|c| c.is_ascii_digit()) {
        return truth(v).unwrap().to_string();
    }
    if v == "auto" || (!v.is_empty() && v.parse::<f64>().is_ok() && !v.contains('.')) {
        return v.to_string();
    }
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Écrit `values` dans un modèle de basalt.yml (les valeurs absentes gardent celle du modèle).
/// Les réglages rares présents sont ajoutés à la fin de leur section.
fn render_yml(values: &HashMap<String, String>) -> String {
    let hidden_in = |section: &str| -> String {
        HIDDEN
            .iter()
            .filter(|k| k.split('.').next() == Some(section))
            .filter_map(|k| {
                values
                    .get(*k)
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("  {}: {}\n", &k[section.len() + 1..], yml_value(k, v)))
            })
            .collect()
    };
    let mut out = String::new();
    let mut section = String::new();
    let template = yml_template();
    for line in template.lines() {
        let trimmed = line.trim();
        if !line.starts_with(' ') && trimmed.ends_with(':') && !trimmed.starts_with('#') {
            section = trimmed.trim_end_matches(':').to_string();
        } else if line.starts_with("  ") && !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once(':') {
                let key = format!("{}.{}", section, k.trim());
                if let Some(v) = values.get(&key) {
                    out.push_str(&format!("  {}: {}\n", k.trim(), yml_value(&key, v)));
                    continue;
                }
            }
        } else if trimmed.is_empty() && !section.is_empty() {
            out.push_str(&hidden_in(&section));
            section.clear();
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&hidden_in(&section));
    out
}

/// Écrit `values` dans le modèle de server.properties.
fn render_properties(values: &HashMap<String, String>) -> String {
    let mut out = String::new();
    for line in properties_template().lines() {
        if let Some((key, _)) = line.split_once('=').filter(|_| !line.starts_with('#')) {
            let name = internal(key);
            if let Some(v) = values.get(&name) {
                let v = match truth(v) {
                    Some(b) if default_of(&name) == "on" || default_of(&name) == "off" => {
                        if b { "on" } else { "off" }.to_string()
                    }
                    _ => v.clone(),
                };
                out.push_str(&format!("{}={}\n", key, v));
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Écrit un fichier, en gardant une copie de l'ancien en `<nom>.old` (`<nom>.old2`… si une
/// copie plus ancienne est déjà là).
fn replace_file(path: &Path, old: Option<&str>, text: &str) {
    if let Some(old) = old {
        for n in 1..100 {
            let mut backup = path.as_os_str().to_owned();
            backup.push(if n == 1 {
                ".old".to_string()
            } else {
                format!(".old{}", n)
            });
            let backup = std::path::PathBuf::from(backup);
            if !backup.exists() {
                let _ = std::fs::write(&backup, old);
                break;
            }
        }
    }
    if let Err(e) = std::fs::write(path, text) {
        warn!("Impossible d'écrire {} : {}", path.display(), e);
    }
}

impl Config {
    /// Lit server.properties et basalt.yml (à côté), et les crée s'ils manquent. Les fichiers
    /// des versions précédentes (server.properties avec tous les réglages, vanilla.properties)
    /// sont convertis : leurs valeurs passent dans la nouvelle forme, les originaux sont
    /// gardés en `.old`.
    pub fn load(path: &Path) -> Config {
        let root = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let yml_path = root.join("basalt.yml");
        let vanilla_path = root.join("vanilla.properties");
        let props_text = std::fs::read_to_string(path).ok();
        let yml_text = std::fs::read_to_string(&yml_path).ok();
        let vanilla_text = std::fs::read_to_string(&vanilla_path).ok();

        let mut values: HashMap<String, String> = HashMap::new();
        if let Some(t) = &yml_text {
            match crate::utils::yaml::parse(t) {
                Ok(v) => flatten(&v, "", &mut values),
                Err(e) => warn!(
                    "basalt.yml illisible ({}) : valeurs par défaut utilisées pour ses réglages",
                    e
                ),
            }
            let known = yml_keys();
            let mut unknown: Vec<&String> = values.keys().filter(|k| !known.contains(k)).collect();
            unknown.sort();
            for k in unknown {
                warn!(
                    "basalt.yml : réglage inconnu « {} », ignoré",
                    crate::log::clean(k, 64)
                );
            }
        }
        // server.properties : ses réglages, et ceux qu'un ancien fichier y gardait
        let mut legacy = false;
        if let Some(t) = &props_text {
            for (k, v) in pairs(t) {
                if PROPERTIES.iter().any(|p| p.0 == k) {
                    values.insert(internal(&k), v);
                } else if LEGACY.iter().any(|l| l.0 == k)
                    || yml_keys().contains(&k)
                    || PROPERTIES.iter().any(|p| p.1 == k)
                {
                    legacy = true;
                    values.entry(internal(&k)).or_insert(v);
                } else {
                    warn!(
                        "server.properties : réglage inconnu « {} », ignoré",
                        crate::log::clean(&k, 64)
                    );
                }
            }
        }
        // vanilla.properties (versions précédentes) : ses mécaniques passent dans basalt.yml
        if let Some(t) = &vanilla_text {
            for (k, v) in pairs(t) {
                let name = if k == "pvp" {
                    "gameplay.pvp".to_string()
                } else {
                    format!("gameplay.{}", k)
                };
                values.entry(name).or_insert(v);
            }
        }

        if props_text.is_none() || legacy {
            replace_file(path, props_text.as_deref(), &render_properties(&values));
            match &props_text {
                None => info!("{} créé avec les valeurs par défaut", path.display()),
                Some(_) => info!("{} converti : il garde les réglages de PocketMine-MP, les autres sont passés dans basalt.yml (l'ancien est copié à côté, en .old)", path.display()),
            }
        }
        if yml_text.is_none() || legacy || vanilla_text.is_some() {
            replace_file(&yml_path, yml_text.as_deref(), &render_yml(&values));
            if yml_text.is_none() {
                info!(
                    "{} créé : réseau, versions, plugins, API et mécaniques du jeu s'y règlent",
                    yml_path.display()
                );
            }
        }
        if vanilla_text.is_some() {
            let mut old = vanilla_path.as_os_str().to_owned();
            old.push(".old");
            if std::fs::rename(&vanilla_path, std::path::PathBuf::from(old)).is_ok() {
                info!("vanilla.properties est remplacé par la section gameplay de basalt.yml (ancien fichier : vanilla.properties.old)");
            }
        }

        let mut c = Config::from_values(&values);
        let off: Vec<&str> = crate::utils::vanilla::Vanilla::KEYS
            .iter()
            .map(|k| k.0)
            .filter(|k| c.vanilla.get(k) == Some(false))
            .collect();
        if !off.is_empty() {
            info!(
                "Mécaniques du jeu coupées (basalt.yml, pvp) : {}",
                off.join(", ")
            );
        }
        c.root = root;
        c.file = Some(path.to_path_buf());
        let explicit = values
            .get("world.dir")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if !explicit {
            // Tous les mondes sont rangés au même endroit : worlds/<nom>. Le dossier `world`
            // des versions précédentes y est déplacé, une fois.
            let target = c.root.join("worlds").join(&c.level_name);
            let old = c.root.join("world");
            if old.is_dir() && !target.exists() {
                let moved = std::fs::create_dir_all(c.root.join("worlds"))
                    .and_then(|_| std::fs::rename(&old, &target));
                match moved {
                    Ok(()) => info!("Le monde a été déplacé de {} vers {} : tous les mondes sont désormais rangés dans worlds/", old.display(), target.display()),
                    Err(e) => warn!("Le dossier {} n'a pas pu être déplacé vers {} ({}) : déplacez-le à la main, serveur arrêté", old.display(), target.display(), e),
                }
            }
            c.world_dir = target.to_string_lossy().into_owned();
        }
        // Données des plugins : à côté de server.properties, sauf chemin absolu
        let data = std::path::Path::new(&c.plugin_data_dir);
        if data.is_relative() && c.root != std::path::Path::new(".") {
            c.plugin_data_dir = c.root.join(data).to_string_lossy().into_owned();
        }
        c
    }

    /// Enregistre un réglage (nom interne, par exemple `players.white-list`) dans son fichier :
    /// server.properties s'il en fait partie, sinon basalt.yml. Le reste est conservé.
    pub fn store(&self, key: &str, value: &str) -> std::io::Result<()> {
        let path = match &self.file {
            Some(p) => p,
            None => return Ok(()), // configuration construite en mémoire (tests)
        };
        if let Some((prop, name, _)) = PROPERTIES.iter().find(|p| p.1 == key) {
            let value = match truth(value) {
                Some(b) if matches!(default_of(name), "on" | "off") => {
                    if b { "on" } else { "off" }.to_string()
                }
                _ => value.to_string(),
            };
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let mut found = false;
            let mut lines: Vec<String> = text
                .lines()
                .map(|line| {
                    if !line.trim_start().starts_with('#')
                        && line
                            .split_once('=')
                            .map(|(k, _)| k.trim() == *prop)
                            .unwrap_or(false)
                    {
                        found = true;
                        format!("{}={}", prop, value)
                    } else {
                        line.to_string()
                    }
                })
                .collect();
            if !found {
                lines.push(format!("{}={}", prop, value));
            }
            return std::fs::write(path, lines.join("\n") + "\n");
        }
        // basalt.yml : la ligne « clé: valeur » de la bonne section
        let yml = self.root.join("basalt.yml");
        let (section, name) = key.split_once('.').unwrap_or(("", key));
        let text = std::fs::read_to_string(&yml).unwrap_or_default();
        let mut current = String::new();
        let mut found = false;
        let mut lines: Vec<String> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if !line.starts_with(' ') && trimmed.ends_with(':') && !trimmed.starts_with('#') {
                current = trimmed.trim_end_matches(':').to_string();
            } else if current == section
                && line.starts_with("  ")
                && trimmed
                    .split_once(':')
                    .map(|(k, _)| k.trim() == name)
                    .unwrap_or(false)
                && !trimmed.starts_with('#')
            {
                found = true;
                lines.push(format!("  {}: {}", name, yml_value(key, value)));
                continue;
            }
            lines.push(line.to_string());
        }
        if !found {
            lines.push(format!(
                "{}:\n  {}: {}",
                section,
                name,
                yml_value(key, value)
            ));
        }
        std::fs::write(&yml, lines.join("\n") + "\n")
    }

    /// Lit un texte de réglages « clé=valeur » (noms de PocketMine, des versions précédentes
    /// ou noms internes), pour les tests et les outils.
    pub fn parse(text: &str) -> Config {
        let values: HashMap<String, String> = pairs(text)
            .into_iter()
            .map(|(k, v)| (internal(&k), v))
            .collect();
        Config::from_values(&values)
    }

    /// Construit la configuration à partir des réglages, sous leur nom interne.
    fn from_values(map: &HashMap<String, String>) -> Config {
        let mut c = Config::default();
        let text_of = |k: &str, d: &str| map.get(k).cloned().unwrap_or_else(|| d.to_string());
        let on = |k: &str, d: bool| map.get(k).and_then(|v| truth(v)).unwrap_or(d);
        c.server_name = text_of("server.name", &c.server_name);
        c.sub_motd = text_of("server.sub-motd", &c.sub_motd);
        c.language = text_of("server.language", &c.language);
        c.timezone = text_of("server.timezone", &c.timezone);
        c.update_check = on("server.check-updates", true);
        c.max_memory_mb = map
            .get("server.max-memory")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(c.max_memory_mb);
        c.ip = text_of("network.ip", &c.ip);
        c.game_version = text_of("versions.game-version", &c.game_version);
        c.gamemode = text_of("server.gamemode", &c.gamemode);
        c.world_name = text_of("world.display-name", &c.world_name);
        c.movement_check = on("players.movement-check", true);
        c.break_check = on("players.break-check", true);
        c.fly_check = on("players.fly-check", false);
        c.wall_check = on("players.wall-check", false);
        c.join_at_spawn = on("players.join-at-spawn", false);
        c.show_players = on("players.show-players", true);
        c.spawn_animals = on("gameplay.spawn-animals", true);
        c.api_port = map
            .get("api.port")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if let Some(v) = map.get("api.bind").filter(|v| !v.is_empty()) {
            c.api_bind = v.clone();
        }
        if let Some(p) = map.get("rcon.port").and_then(|v| v.parse().ok()) {
            c.rcon_port = p;
        }
        if let Some(v) = map.get("rcon.bind").filter(|v| !v.is_empty()) {
            c.rcon_bind = v.clone();
        }
        if on("rcon.enabled", true) {
            c.rcon_password = map.get("rcon.password").cloned().unwrap_or_default();
        }
        c.query_enabled = on("query.enabled", false);
        c.proxy_enabled = on("proxy.enabled", false);
        if let Some(v) = map.get("proxy.bind").filter(|v| !v.trim().is_empty()) {
            c.proxy_bind = v.trim().to_string();
        }
        if let Some(p) = map.get("proxy.port").and_then(|v| v.trim().parse().ok()) {
            c.proxy_port = p;
        }
        if let Some(v) = map
            .get("proxy.secret-file")
            .filter(|v| !v.trim().is_empty())
        {
            c.proxy_secret_file = v.trim().to_string();
        }
        c.proxy_only = on("proxy.only", true);
        if let Some(v) = map.get("proxy.allowed") {
            c.proxy_allowed = v
                .split(',')
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty())
                .collect();
        }
        c.query_port = map
            .get("query.port")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        c.backup_interval = map
            .get("backups.interval")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        c.backup_keep = map
            .get("backups.keep")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(5)
            .clamp(1, 1000);
        if let Some(v) = map.get("backups.dir").filter(|v| !v.is_empty()) {
            c.backup_dir = v.clone();
        }
        c.spawn_monsters = on("gameplay.spawn-monsters", true);
        if let Some(v) = map.get("world.difficulty") {
            match crate::utils::difficulty::Difficulty::parse(v) {
                Some(d) => c.difficulty = d,
                None => warn!(
                    "difficulty : « {} » inconnue (peaceful, easy, normal ou hard), normal gardée",
                    crate::log::clean(v, 32)
                ),
            }
        }
        c.mob_griefing = on("gameplay.mob-griefing", true);
        c.fire_spreads = on("gameplay.fire-spreads", true);
        c.weather_cycle = on("gameplay.weather-cycle", true);
        c.keep_inventory = on("gameplay.keep-inventory", false);
        for (key, _) in crate::utils::vanilla::Vanilla::KEYS {
            if let Some(b) = map.get(&format!("gameplay.{}", key)).and_then(|v| truth(v)) {
                c.vanilla.set(key, b);
            }
        }
        c.http_signaling = on("network.signaling", true);
        c.xbox_auth = on("players.xbox-auth", true);
        c.local_bots = on("players.local-bots", false);
        c.bot_key = text_of("players.bot-key", "").trim().to_string();
        c.experiments = text_of("server.experiments", "")
            .split(',')
            .map(|e| e.trim().to_string())
            .filter(|e| {
                !e.is_empty()
                    && e.len() <= 64
                    && e.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            })
            .take(16)
            .collect();
        c.white_list = on("players.white-list", false);
        c.network_compression = on("network.compression", true);
        c.level_type = text_of("world.type", "vanilla");
        c.level_seed = map.get("world.seed").cloned().unwrap_or_default();
        c.auth_keys_file = text_of("players.auth-keys-file", "");
        c.debug = on("debug.packets", false);
        c.probes = on("debug.probes", false);
        c.plugins_dir = text_of("plugins.dir", &c.plugins_dir);
        c.plugin_data_dir = text_of("plugins.data-dir", &c.plugin_data_dir);
        // Le monde principal est rangé avec les autres, dans worlds/<level-name>. (Un réglage
        // `world.dir` reste respecté tel quel.)
        let name: String = text_of("world.name", "world")
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
            .take(32)
            .collect();
        c.level_name = if name.is_empty() {
            "world".to_string()
        } else {
            name
        };
        c.world_dir = match map.get("world.dir") {
            Some(dir) if !dir.trim().is_empty() => dir.trim().to_string(),
            _ => format!("worlds/{}", c.level_name),
        };
        c.commands_in_game = on("plugins.commands-in-game", true);
        c.plugin_update_check = on("plugins.check-updates", true);
        c.plugin_sandbox = on("plugins.sandbox", true);
        c.plugin_trusted = text_of("plugins.trusted", "");
        c.plugin_database_hosts = text_of("plugins.database-hosts", "");
        c.plugin_http = on("plugins.http", true);
        c.plugin_http_hosts = text_of("plugins.http-hosts", "");
        c.plugin_memory_mb = map
            .get("plugins.memory-mb")
            .and_then(|v| v.parse().ok())
            .unwrap_or(64);
        macro_rules! num {
            ($key:literal, $field:ident) => {
                if let Some(v) = map.get($key).filter(|v| !v.trim().is_empty()) {
                    match v.trim().parse() {
                        Ok(n) => c.$field = n,
                        Err(_) => warn!(
                            "Configuration : valeur invalide pour {} : {}",
                            $key,
                            crate::log::clean(v, 32)
                        ),
                    }
                }
            };
        }
        num!("network.port", port);
        num!("network.udp-port", nethernet_udp_port);
        if map
            .get("network.threads")
            .map(|v| v.trim().eq_ignore_ascii_case("auto"))
            .unwrap_or(false)
        {
            c.nethernet_threads = 0;
        } else {
            num!("network.threads", nethernet_threads);
            c.nethernet_threads = c.nethernet_threads.min(16);
        }
        c.public_ip = text_of("network.public-ip", "");
        c.identity_domain = text_of("network.identity-domain", &c.identity_domain);
        c.identity_cpk_jwk = map
            .get("network.identity-cpk-format")
            .map(|v| v != "spki")
            .unwrap_or(true);
        num!("server.max-players", max_players);
        num!("versions.protocol", protocol);
        num!("versions.min-protocol", min_protocol);
        // « auto » : la plus récente connue, y compris celles publiées depuis par bedrock-data
        if !map
            .get("versions.max-protocol")
            .map(|v| v.trim().eq_ignore_ascii_case("auto"))
            .unwrap_or(false)
        {
            num!("versions.max-protocol", max_protocol);
        }
        if c.min_protocol < crate::versions::MIN_PROTOCOL {
            warn!(
                "basalt.yml : versions.min-protocol={} n'est plus pris en charge, {} ({}) est utilisé",
                c.min_protocol,
                crate::versions::MIN_PROTOCOL,
                crate::versions::name(crate::versions::MIN_PROTOCOL)
            );
            c.min_protocol = crate::versions::MIN_PROTOCOL;
        }
        if c.min_protocol > c.max_protocol {
            warn!("basalt.yml : versions.min-protocol est supérieur à versions.max-protocol");
            c.max_protocol = c.min_protocol;
        }
        num!("network.timeout", timeout_secs);
        num!("players.max-speed", max_speed);
        num!("players.combat-reach", combat_reach);
        num!("players.max-cps", max_cps);
        num!("players.combat-angle", combat_angle);
        num!("players.knockback", knockback);
        num!("players.knockback-vertical", knockback_vertical);
        num!("players.hit-delay", hit_delay);
        c.knockback = c.knockback.clamp(-5.0, 5.0);
        c.knockback_vertical = c.knockback_vertical.clamp(-5.0, 5.0);
        c.hit_delay = c.hit_delay.min(100);
        c.max_speed = c.max_speed.clamp(5.0, 100.0);
        num!("world.view-distance", view_distance);
        num!("world.tick-distance", tick_distance);
        num!("network.max-connections-per-ip", max_per_ip);
        num!("players.view-distance", player_view);
        num!("players.max-visible", max_visible);
        num!("players.position-budget", position_budget);
        num!("players.close-range", close_range);
        c.position_budget = if c.position_budget == 0 {
            1_000_000
        } else {
            c.position_budget.clamp(100, 1_000_000)
        };
        c.close_range = c.close_range.clamp(8, 128);
        c.player_view = c.player_view.clamp(1, 16);
        // 0 : pas de plafond, chacun voit tous les joueurs à portée de vue
        c.max_visible = if c.max_visible == 0 {
            usize::MAX
        } else {
            c.max_visible.min(500)
        };
        c.max_per_ip = c.max_per_ip.max(1);
        c.view_distance = c.view_distance.clamp(2, 16);
        c.tick_distance = c.tick_distance.clamp(4, 12);
        if c.timeout_secs == 0 {
            c.timeout_secs = 10;
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difficulty_is_normal_unless_asked() {
        use crate::utils::difficulty::Difficulty;
        assert_eq!(Config::parse("").difficulty, Difficulty::Normal);
        assert_eq!(
            Config::parse("difficulty=hard").difficulty,
            Difficulty::Hard
        );
        assert_eq!(
            Config::parse("difficulty=0").difficulty,
            Difficulty::Peaceful
        );
        assert_eq!(
            Config::parse("difficulty=nope").difficulty,
            Difficulty::Normal
        );
    }

    #[test]
    fn keep_inventory_is_off_unless_asked() {
        assert!(!Config::parse("").keep_inventory);
        assert!(Config::parse("keep-inventory=true").keep_inventory);
        assert!(Config::parse("gameplay.keep-inventory=true").keep_inventory);
    }

    /// Les deux modèles se relisent avec les valeurs par défaut ; server.properties ne garde
    /// que des noms de PocketMine-MP.
    #[test]
    fn the_templates_read_back_as_the_defaults() {
        let mut values = HashMap::new();
        flatten(
            &crate::utils::yaml::parse(&yml_template()).unwrap(),
            "",
            &mut values,
        );
        for (k, v) in pairs(&properties_template()) {
            assert!(PROPERTIES.iter().any(|p| p.0 == k), "{}", k);
            values.insert(internal(&k), v);
        }
        let c = Config::from_values(&values);
        let d = Config::default();
        assert_eq!(
            (
                c.port,
                c.max_players,
                c.level_type.as_str(),
                c.plugins_dir.as_str(),
                c.nethernet_udp_port,
                c.sub_motd.as_str()
            ),
            (
                d.port,
                d.max_players,
                "vanilla",
                "plugins",
                d.nethernet_udp_port,
                "Basalt"
            )
        );
        assert!(
            !c.keep_inventory
                && c.vanilla == crate::utils::vanilla::Vanilla::default()
                && c.nethernet_threads == 0
        );
        let known = yml_keys();
        assert!(
            known.contains(&"gameplay.hunger".to_string())
                && known.contains(&"network.udp-port".to_string())
                && !known.contains(&"gameplay.pvp".to_string())
        );
    }

    /// Les anciens fichiers (tout dans server.properties, puis vanilla.properties) sont
    /// convertis sans rien perdre, et `store` écrit dans le bon fichier.
    #[test]
    fn old_files_are_converted() {
        let dir = std::env::temp_dir().join(format!("basalt-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let props = dir.join("server.properties");
        std::fs::write(&props, "server-name=Chez moi\nnetwork.port=19200\nlevel-type=flat\nwhite-list=true\nnethernet-udp-port=19300\nplugin-trusted=A,B\nsub-motd=Salut\nweather-cycle=false\n").unwrap();
        std::fs::write(dir.join("vanilla.properties"), "hunger=false\npvp=false\n").unwrap();
        let c = Config::load(&props);
        assert_eq!(
            (
                c.server_name.as_str(),
                c.port,
                c.level_type.as_str(),
                c.white_list,
                c.nethernet_udp_port
            ),
            ("Chez moi", 19200, "flat", true, 19300)
        );
        assert_eq!(
            (
                c.plugin_trusted.as_str(),
                c.sub_motd.as_str(),
                c.weather_cycle,
                c.vanilla.hunger,
                c.vanilla.pvp
            ),
            ("A,B", "Salut", false, false, false)
        );
        let text = std::fs::read_to_string(&props).unwrap();
        assert!(
            text.contains("motd=Chez moi")
                && text.contains("white-list=on")
                && text.contains("pvp=off")
                && !text.contains("nethernet"),
            "{}",
            text
        );
        let yml = std::fs::read_to_string(dir.join("basalt.yml")).unwrap();
        assert!(
            yml.contains("udp-port: 19300")
                && yml.contains("trusted: [A, B]")
                && yml.contains("hunger: false")
                && yml.contains("weather-cycle: false"),
            "{}",
            yml
        );
        assert!(
            dir.join("server.properties.old").is_file()
                && dir.join("vanilla.properties.old").is_file()
                && !dir.join("vanilla.properties").exists()
        );
        // Relu tel quel, sans nouvelle conversion
        let again = Config::load(&props);
        assert_eq!(
            (
                again.port,
                again.nethernet_udp_port,
                again.vanilla.hunger,
                again.white_list
            ),
            (19200, 19300, false, true)
        );
        again.store("players.white-list", "false").unwrap();
        again.store("api.port", "8765").unwrap();
        let after = Config::load(&props);
        assert_eq!((after.white_list, after.api_port), (false, 8765));
        assert!(std::fs::read_to_string(&props)
            .unwrap()
            .contains("white-list=off"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Nombre de fils NetherNet : celui demandé, ou en « auto » (0) un pour 150 places, sans
/// dépasser la moitié des cœurs de la machine (le reste pour la boucle du jeu et le système).
pub fn nethernet_threads_for(asked: usize, max_players: usize, cores: usize) -> usize {
    if asked > 0 {
        return asked.clamp(1, 16);
    }
    let wanted = max_players.div_ceil(150).max(1);
    // La moitié des cœurs, ou tous sauf deux (la boucle du jeu et le terrain) s'il y en a
    // assez : à 330 sessions par fil, les fils du réseau ne suivaient plus
    wanted
        .min((cores / 2).max(cores.saturating_sub(2)).max(1))
        .clamp(1, 16)
}

#[cfg(test)]
mod nethernet_threads_tests {
    use super::nethernet_threads_for;

    #[test]
    fn auto_follows_places_and_cores() {
        assert_eq!(nethernet_threads_for(0, 20, 8), 1);
        assert_eq!(nethernet_threads_for(0, 520, 24), 4);
        assert_eq!(nethernet_threads_for(0, 520, 4), 2);
        assert_eq!(nethernet_threads_for(0, 1050, 6), 4);
        assert_eq!(nethernet_threads_for(0, 1050, 2), 1);
        assert_eq!(nethernet_threads_for(3, 20, 2), 3);
        assert_eq!(nethernet_threads_for(40, 20, 64), 16);
    }
}
