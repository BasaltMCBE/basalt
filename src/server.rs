//! Boucle principale : relie le réseau, la console et les plugins.

mod actors;
mod api;
mod archaeology;
mod backups;
mod bans;
mod beacon;
mod block_use;
mod boats;
mod books;
mod bundles;
mod carts;
mod chests;
mod command_blocks;
mod contact;
mod dripstone;
mod effects;
mod fire;
mod fishing;
mod flight;
mod forms;
mod gamerules;
mod growth;
mod handwork;
mod lodestone;
mod map;
mod maps;
mod menus;
mod mob_store;
mod mobs;
mod nature;
mod pick;
mod plugin_world;
mod portals;
mod proxied;
mod realms;
mod redstone;
mod remote;
mod rights;
mod scan;
mod shots;
mod spawn_rules;
mod stands;
mod stations;
mod survival;
mod textures;
mod using;
mod weather;

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::auth::{self, AuthError, KeyFetcher, KeySet};
use crate::bedrock;
use crate::block::{placement, Block, BlockRegistry, Interaction};
use crate::command::VanillaCommands;
use crate::config::Config;
use crate::data::GameData;
use crate::data::Prop;
use crate::entity::item_physics::{self, Cell, Step};
use crate::inventory::{self, PlayerWindows, Target};
use crate::item::VanillaItems;
use crate::json::Value as Json;
use crate::lua::{Action, Info, LVal, NpcOrder, PlayerSnap};
use crate::nethernet::NetherNet;
use crate::permission::{self, NameList, OpList};
use crate::player::{clean_text, GameMode, PlayerData};
use crate::plugin::host::PluginHost;
use crate::signaling::{
    json_string, sdp_fingerprints, sdp_identity, sdp_without_identity, Request, Signaling,
};
use crate::tile::{self, TileContext};
use crate::timings;
use crate::transport::{LocalServer, NetEvent};
use crate::utils::difficulty::Difficulty;

const TICK: Duration = Duration::from_millis(50);

/// Les quatre coins du corps d'un joueur autour de son centre, pour savoir sur quoi il se tient.
/// Son corps fait 0,6 bloc de large, mais collé à un mur il est à 0,3 bloc pile de sa face :
/// ses coins à 0,3 tombaient dans le mur, et le bloc du mur sous ses pieds le portait (une
/// chute le long d'un mur faisait mal à mi-hauteur). Un rien plus étroit, il ne touche que les
/// blocs où il est vraiment.
const BODY_CORNERS: [(f32, f32); 4] = [
    (-0.295, -0.295),
    (0.295, -0.295),
    (-0.295, 0.295),
    (0.295, 0.295),
];

/// Premier numéro d'entité de ce serveur.
///
/// Derrière un proxy, le jeu du joueur ne change pas de connexion d'un serveur à l'autre : il
/// garde les numéros d'entités qu'il connaît, et il ignore un AddActor dont le numéro existe
/// déjà chez lui (une flèche, un objet ou une créature restaient alors invisibles s'ils
/// reprenaient le numéro d'une entité d'un autre serveur). Chaque serveur relié à un proxy
/// tire donc une plage à lui : 16 millions de numéros à partir d'un multiple de 2^24 pris au
/// hasard, sous 2^39 (les joueurs ont les numéros du proxy, à partir de 2^40).
fn first_entity_id(cfg: &Config) -> i64 {
    if !cfg.proxy_enabled {
        return 1;
    }
    let mut h = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ (std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (cfg.port as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ (cfg.proxy_port as u64).rotate_left(29);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 29;
    ((1 + h % 32_767) as i64) << 24
}
/// Retard rattrapé au plus (ticks enchaînés sans pause) ; au-delà, il est abandonné.
const MAX_CATCH_UP: Duration = Duration::from_secs(1);

/// Couleur d'un joueur dans la liste (AARRGGBB), choisie d'après son identifiant.
fn list_colour(id: i64) -> u32 {
    const COLOURS: [u32; 8] = [
        0xffed_eded,
        0xff54_ffff,
        0xfff7_0c0c,
        0xff00_c800,
        0xfff9_a602,
        0xffb1_54ff,
        0xff40_a0ff,
        0xffff_82c8,
    ];
    COLOURS[(id.unsigned_abs() % COLOURS.len() as u64) as usize]
}

/// Nom courant d'un paquet du jeu, pour les rapports de mesures.
fn packet_label(id: u32) -> &'static str {
    match id {
        1 => " (login)",
        9 => " (chat)",
        30 => " (clic sur un bloc)",
        31 => " (objet en main)",
        33 => " (interaction)",
        44 => " (geste du bras)",
        47 => " (fermeture d'écran)",
        77 => " (commande)",
        123 => " (son)",
        144 => " (mouvement)",
        147 => " (inventaire)",
        156 => " (paquet refusé par le jeu)",
        193 => " (réglages réseau)",
        _ => "",
    }
}

/// Mémoire et fils d'exécution du serveur sous Windows, demandés au système.
#[cfg(windows)]
mod win_process {
    type Handle = *mut std::ffi::c_void;

    /// `PROCESS_MEMORY_COUNTERS` (<psapi.h>)
    #[repr(C)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_non_paged: usize,
        quota_non_paged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }

    /// `THREADENTRY32` (<tlhelp32.h>)
    #[repr(C)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        thread_id: u32,
        owner_process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn GetCurrentProcessId() -> u32;
        fn K32GetProcessMemoryInfo(
            process: Handle,
            counters: *mut MemoryCounters,
            size: u32,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
        fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
        fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    /// Mémoire occupée (« working set »), en Mo.
    pub fn memory_mb() -> Option<u64> {
        let size = std::mem::size_of::<MemoryCounters>() as u32;
        let mut counters = MemoryCounters {
            size,
            page_faults: 0,
            peak_working_set: 0,
            working_set: 0,
            quota_peak_paged: 0,
            quota_paged: 0,
            quota_peak_non_paged: 0,
            quota_non_paged: 0,
            pagefile: 0,
            peak_pagefile: 0,
        };
        // SAFETY : le système écrit au plus `size` octets dans `counters`, qui a cette taille
        let done = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        (done != 0 && counters.working_set > 0).then(|| counters.working_set as u64 / (1024 * 1024))
    }

    /// Nombre de fils d'exécution du serveur : ceux de la liste du système qui lui appartiennent.
    pub fn thread_count() -> Option<usize> {
        const SNAP_THREADS: u32 = 0x4;
        // SAFETY : fonctions du système appelées avec une structure de la taille annoncée ; la
        // liste est refermée avant de sortir
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(SNAP_THREADS, 0);
            if snapshot.is_null() || snapshot as isize == -1 {
                return None;
            }
            let me = GetCurrentProcessId();
            let mut entry = ThreadEntry {
                size: std::mem::size_of::<ThreadEntry>() as u32,
                usage: 0,
                thread_id: 0,
                owner_process_id: 0,
                base_priority: 0,
                delta_priority: 0,
                flags: 0,
            };
            let mut count = 0usize;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more {
                if entry.owner_process_id == me {
                    count += 1;
                }
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            (count > 0).then_some(count)
        }
    }
}

#[cfg(windows)]
fn memory_mb() -> Option<u64> {
    win_process::memory_mb()
}

/// Nombre de fils d'exécution du serveur (Linux : lu dans /proc ; Windows : demandé au
/// système ; pas mesuré ailleurs).
fn thread_count() -> Option<usize> {
    #[cfg(windows)]
    {
        win_process::thread_count()
    }
    #[cfg(not(windows))]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        status
            .lines()
            .find(|l| l.starts_with("Threads:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }
}

/// Mémoire occupée par le serveur, en Mo (Linux : lue dans /proc ; macOS : demandée au noyau).
#[cfg(not(any(target_os = "macos", windows)))]
fn memory_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// Mémoire occupée par le serveur, en Mo : `task_info(MACH_TASK_BASIC_INFO)` de macOS.
#[cfg(target_os = "macos")]
fn memory_mb() -> Option<u64> {
    /// `mach_task_basic_info` (<mach/task_info.h>), 12 entiers de 4 octets
    #[repr(C)]
    struct Info {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [i32; 2],
        system_time: [i32; 2],
        policy: i32,
        suspend_count: i32,
    }
    extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }
    const MACH_TASK_BASIC_INFO: i32 = 20;
    let mut info = Info {
        virtual_size: 0,
        resident_size: 0,
        resident_size_max: 0,
        user_time: [0; 2],
        system_time: [0; 2],
        policy: 0,
        suspend_count: 0,
    };
    let mut count = (std::mem::size_of::<Info>() / 4) as u32;
    // SAFETY : le noyau écrit au plus `count` entiers dans `info`, qui a cette taille
    let done = unsafe {
        task_info(
            mach_task_self_,
            MACH_TASK_BASIC_INFO,
            &mut info as *mut Info as *mut i32,
            &mut count,
        )
    };
    (done == 0 && info.resident_size > 0).then(|| info.resident_size / (1024 * 1024))
}

/// Le paquet de déplacement (MovePlayer) en mode normal (déplacement d'un autre joueur) n'est
/// connu que pour les protocoles d'avant la 1.26.60 : ces versions reçoivent MoveActorAbsolute.
/// La téléportation, elle, a été relevée (`bedrock::teleport_player`).
fn move_player_known(protocol: i32) -> bool {
    protocol < 2225
}

/// Blocs désignés par un texte de commande (« stone », « minecraft:stone », « stone,dirt »),
/// pour /setblock et /fill : leur état par défaut.
fn parse_pattern(data: Option<&GameData>, text: &str) -> Result<Vec<u32>, String> {
    let data = data.ok_or("les données du jeu ne sont pas chargées")?;
    let mut out = Vec::new();
    for part in text
        .split(',')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .take(16)
    {
        let full = if part.contains(':') {
            part.clone()
        } else {
            format!("minecraft:{}", part)
        };
        match data.default_state(&full) {
            Some(state) => out.push(state),
            None => return Err(format!("bloc inconnu : {}", part)),
        }
    }
    if out.is_empty() {
        return Err("aucun bloc indiqué".into());
    }
    Ok(out)
}

/// Blocs changés en une fois : envoyés un par un s'ils sont peu nombreux, sinon par chunks.
#[derive(Debug, Default)]
struct Outcome {
    changed: usize,
    chunks: Vec<(i32, i32)>,
    blocks: Vec<((i32, i32, i32), u32)>,
}

/// Catalogue des objets pour les données attachées aux blocs : noms, numéros, numéros de pile.
struct ItemCatalog<'a> {
    data: &'a GameData,
    next: &'a mut i32,
}

impl TileContext for ItemCatalog<'_> {
    /// Les blocs à données (fours, coffres) passent par ce catalogue pour nommer leurs objets.
    fn name_of(&self, id: i16) -> Option<String> {
        self.data.item_by_id(id).map(|i| i.name.clone())
    }
    fn id_of(&self, name: &str) -> Option<i16> {
        self.data.item(name).map(|i| i.id)
    }
    /// Identifiant réseau unique pour un objet d'inventaire.
    fn next_net_id(&mut self) -> i32 {
        *self.next = if *self.next >= i32::MAX - 1 {
            1_000_000_000
        } else {
            *self.next + 1
        };
        *self.next
    }
    /// Alambic : les recettes du jeu (`potionMixes`, `containerMixes`).
    fn brew(&self, bottle: (i16, u16), reagent: i16) -> Option<(i16, u16)> {
        let (input, reagent) = (
            self.data.item_by_id(bottle.0)?,
            self.data.item_by_id(reagent)?,
        );
        let (out, meta) = self
            .data
            .recipes
            .brew(&input.name, bottle.1, &reagent.name)?;
        Some((self.data.item(&out)?.id, meta))
    }
}

// --- Limites anti-abus par joueur ---------------------------------------------
/// Lots de paquets acceptés par seconde.
const MAX_BATCHES_PER_SEC: u32 = 300;
/// Taille des paquets en attente d'un joueur au-delà de laquelle ils partent sans attendre
const OUTBOX_FLUSH_AT: usize = 256 * 1024;
/// Octets de paquets (après décompression) acceptés par seconde.
const MAX_BYTES_PER_SEC: usize = 6 * 1024 * 1024;
/// Octets décompressés par seconde, tous joueurs confondus ; au-delà, les lots sont ignorés.
/// Lots illisibles tolérés par seconde avant de déconnecter le client
const MAX_BAD_BATCHES_PER_SEC: u32 = 3;
/// Signalements de paquets illisibles (156) écrits dans le journal, par connexion.
const MAX_VIOLATIONS_LOGGED: u8 = 6;
const MAX_GLOBAL_BYTES_PER_SEC: usize = 64 * 1024 * 1024;
/// Délai pour envoyer le login après la connexion.
const LOGIN_DEADLINE: Duration = Duration::from_secs(30);
/// Délai pour apparaître dans le monde après la connexion.
const SPAWN_DEADLINE: Duration = Duration::from_secs(90);
/// Chunks envoyés par joueur et par tick quand il se déplace (4 = 80 par seconde).
const CHUNKS_PER_TICK: usize = 4;
/// Chunks d'un joueur confiés aux fils d'encodage et pas encore envoyés, au plus.
const MAX_CHUNKS_IN_FLIGHT: u64 = 16;
/// Déplacement maximal accepté en un seul paquet, en blocs : au-delà, la position annoncée
/// est invalide (et ferait préparer du terrain au loin à chaque paquet).
const MAX_STEP: f32 = 5.0;
const MAX_STEP_VERTICAL: f32 = 8.0;
/// Octets en attente d'envoi à partir desquels un jeu est jugé très en retard (terrain et
/// nouveaux objets en pause, positions deux fois par seconde), puis bloqué (une fois par seconde).
const SLOW_HEAVY: usize = 1024 * 1024;
const SLOW_STUCK: usize = 3 * 1024 * 1024;
/// Morceaux de packs envoyés au plus par joueur et par tick (128 Ko chacun)
const PACK_CHUNKS_PER_TICK: usize = 4;
/// Au-delà de ce qui attend encore d'être envoyé à un joueur, ses morceaux de packs
/// attendent le tick suivant
const PACK_BACKLOG_MAX: usize = 1024 * 1024;
/// Mise en forme d'un message de chat, qu'un plugin peut changer pendant `PlayerChatEvent`.
const CHAT_FORMAT: &str = "<{name}§r> {message}";

/// Ticks entre deux positions pour les joueurs à moyenne distance et pour les lointains,
/// d'après le budget (positions par seconde), la cadence des voisins et le nombre de joueurs
/// dans chaque cercle. Tant que le budget le permet, tout le monde est suivi comme les voisins ;
/// sinon le milieu descend jusqu'à 3 fois par seconde et les lointains jusqu'à une fois
/// toutes les 2 secondes.
fn ring_cadence(budget: u64, near_every: u64, near_n: u64, mid_n: u64, far_n: u64) -> (u64, u64) {
    let near_rate = near_n * 20 / near_every.max(1);
    let rest = budget.saturating_sub(near_rate).max(budget / 4).max(1);
    let mid = (mid_n * 20)
        .div_ceil((rest * 7 / 10).max(1))
        .min(6)
        .max(near_every);
    let far = (far_n * 20)
        .div_ceil((rest * 3 / 10).max(1))
        .min(40)
        .max(mid);
    (mid, far)
}
/// Ticks après l'ouverture d'un écran pendant lesquels une fermeture de la fenêtre -1 est le
/// refus de cet écran par le jeu.
const SCREEN_REFUSAL: u64 = 60;
/// Ticks après l'ouverture d'un écran pendant lesquels un clic est encore la répétition de
/// celui qui l'a ouvert, pas la preuve que le jeu ne le montre pas.
const SCREEN_SETTLE: u64 = 10;
/// Les listes de joueurs visibles sont recalculées tous les N ticks.
const VISIBILITY_EVERY: u64 = 5;
/// Logins en attente de vérification ; au-delà, les nouveaux sont refusés poliment.
const MAX_PENDING_LOGINS: usize = 512;

struct LoginJob {
    addr: SocketAddr,
    body: Vec<u8>,
    keys: Option<Arc<KeySet>>,
    xbox_auth: bool,
    /// Joueur simulé admis sans compte Xbox (local-bots dans basalt.yml, depuis cette machine)
    local_bot: bool,
    now: u64,
    /// Clé prouvée par le joueur à l'ouverture de sa liaison NetherNet
    bound_cpk: Option<String>,
    /// Arrivé par le proxy : identité déjà vérifiée par lui (pseudo, xuid, compte vérifié)
    trusted: Option<(String, String, bool)>,
}

enum LoginOutcome {
    /// Login lu ; le booléen indique si le compte Xbox a été vérifié.
    Accepted(Box<bedrock::Login>, bool),
    Refused {
        message: &'static str,
        log: Option<String>,
        refresh_keys: bool,
    },
}

/// Analyse un login et vérifie l'identité du joueur. S'exécute hors de la boucle principale.
fn process_login(job: &LoginJob) -> LoginOutcome {
    let refused = |message, log| LoginOutcome::Refused {
        message,
        log,
        refresh_keys: false,
    };
    let mut login = match bedrock::parse_login(&job.body) {
        Ok(l) => l,
        Err(e) => {
            return refused(
                "Connexion invalide.",
                Some(format!("connexion refusée ({})", e)),
            )
        }
    };
    // Un pseudo que rien ne prouve (pas de compte Xbox vérifié) doit au moins être sans piège
    let unsound = |name: &str| {
        refused(
            "Ce pseudo n'est pas accepté sur ce serveur.",
            Some(format!(
                "pseudo non vérifié refusé (espace en trop, caractère invisible ou trompeur) : « {} »",
                crate::log::clean(name, 32)
            )),
        )
    };
    if let Some((name, xuid, verified)) = &job.trusted {
        // (le proxy a vérifié le jeton Xbox et la clé de la liaison : on reprend son identité,
        // jamais celle que le login prétend)
        // Ce serveur exige un compte Xbox vérifié (xbox-auth) : un proxy qui ne vérifie pas
        // (xbox-auth: false dans proxy.yml) ne lui amène pas n'importe quel pseudo
        if job.xbox_auth && !*verified {
            return refused(
                "Ce serveur n'accepte que les comptes Xbox vérifiés.",
                Some(format!(
                    "« {} » arrive par un proxy qui n'a pas vérifié son compte Xbox : mettez xbox-auth: true dans proxy.yml (ou xbox-auth: false dans basalt.yml)",
                    crate::log::clean(name, 32)
                )),
            );
        }
        if !*verified && !bedrock::sound_name(name) {
            return unsound(name);
        }
        login.name = name.clone();
        login.xuid = xuid.clone();
        if *verified && !xuid.is_empty() {
            login.uuid = Some(crate::security::crypto::player_uuid(xuid));
        }
        return LoginOutcome::Accepted(Box::new(login), *verified);
    }
    if !job.xbox_auth {
        if !bedrock::sound_name(&login.name) {
            return unsound(&login.name);
        }
        return LoginOutcome::Accepted(Box::new(login), false);
    }
    if job.local_bot
        && login.name.len() > 3
        && login
            .name
            .get(..3)
            .map(|p| p.eq_ignore_ascii_case("bot"))
            .unwrap_or(false)
    {
        if !bedrock::sound_name(&login.name) {
            return unsound(&login.name);
        }
        return LoginOutcome::Accepted(Box::new(login), false);
    }
    let keys = match &job.keys {
        Some(k) => k,
        None => {
            return refused(
                "Le serveur ne peut pas vérifier les comptes Xbox pour le moment. Réessayez dans une minute.",
                None,
            )
        }
    };
    match auth::verify(login.token.as_deref(), &login.client_jwt, keys, job.now) {
        Ok(id) => {
            // Sur NetherNet, le login doit porter la clé déjà prouvée par la liaison chiffrée :
            // le login d'un autre joueur, même authentique, ne peut donc pas être rejoué.
            if let Some(bound) = &job.bound_cpk {
                if *bound != id.cpk {
                    return refused(
                        "Échec de la vérification du compte Xbox.",
                        Some(format!(
                            "login de « {} » : la clé ne correspond pas à celle de la liaison",
                            id.name
                        )),
                    );
                }
            }
            login.name = id.name;
            login.xuid = id.xuid;
            LoginOutcome::Accepted(Box::new(login), true)
        }
        Err(AuthError::NotSignedIn) => refused(
            "Connectez-vous à votre compte Xbox pour rejoindre ce serveur.",
            None,
        ),
        Err(AuthError::UnknownKey) => LoginOutcome::Refused {
            message:
                "Vérification du compte Xbox impossible pour le moment. Réessayez dans une minute.",
            log: Some(
                "jeton Xbox signé par une clé inconnue : mise à jour des clés demandée".to_string(),
            ),
            refresh_keys: true,
        },
        Err(AuthError::Invalid(why)) => refused(
            "Échec de la vérification du compte Xbox.",
            Some(format!(
                "authentification Xbox refusée pour « {} » : {}",
                login.name, why
            )),
        ),
    }
}

/// Fils de travail qui traitent les logins en parallèle de la boucle principale.
struct LoginWorkers {
    jobs: Sender<LoginJob>,
    results: Receiver<(SocketAddr, LoginOutcome)>,
    pending: usize,
    threads: usize,
}

impl LoginWorkers {
    /// Fils de vérification des logins : la signature Xbox coûte cher, elle ne passe pas
    /// par la boucle du serveur.
    fn start() -> LoginWorkers {
        let (jobs, job_rx) = mpsc::channel::<LoginJob>();
        let (result_tx, results) = mpsc::channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        // Un cœur reste à la boucle principale
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        let threads = cores.saturating_sub(1).max(1).min(8);
        for _ in 0..threads {
            let job_rx = job_rx.clone();
            let result_tx = result_tx.clone();
            std::thread::spawn(move || loop {
                let job = match job_rx.lock() {
                    Ok(rx) => rx.recv(),
                    Err(_) => return,
                };
                let job = match job {
                    Ok(j) => j,
                    Err(_) => return, // serveur arrêté
                };
                let outcome = std::panic::catch_unwind(|| process_login(&job)).unwrap_or(
                    LoginOutcome::Refused {
                        message: "Connexion invalide.",
                        log: Some("erreur interne pendant l'analyse du login".to_string()),
                        refresh_keys: false,
                    },
                );
                if result_tx.send((job.addr, outcome)).is_err() {
                    return;
                }
            });
        }
        LoginWorkers {
            jobs,
            results,
            pending: 0,
            threads,
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Stage {
    Handshake,
    Login,
    /// Login reçu, vérification en cours sur un autre cœur
    Authenticating,
    /// Échange sur les packs de ressources
    Packs,
    /// StartGame envoyé, en attente de la demande de terrain
    Spawning,
    InGame,
    Done,
}

impl Client {
    /// Le jeu affiche le monde : il reçoit les autres joueurs, les PNJ et les créatures. Dès
    /// le signal « apparu » (le terrain autour de lui est parti), sans attendre qu'il annonce
    /// être prêt (SetLocalPlayerInitialized) : le vrai jeu ne l'annonce qu'après son écran
    /// de chargement, parfois plusieurs secondes plus tard, et tout ce qui l'entoure
    /// n'apparaissait qu'à ce moment-là.
    fn sees_world(&self) -> bool {
        (self.joined && self.stage == Stage::InGame)
            || (self.stage == Stage::Spawning && self.chunks_sent && !self.spawn_pending)
    }
}

struct Client {
    /// Photo de ses inventaires donnée aux plugins, et ce dont elle a été tirée (elle n'est
    /// refaite que s'ils ont changé)
    plugin_inv: std::sync::Mutex<Option<(Vec<inventory::ItemStack>, u8, Arc<crate::lua::InvSnap>)>>,
    /// Conteneur ouvert annoncé aux plugins (InventoryOpenEvent) : sa position et sa sorte
    plugin_open: Option<((i32, i32, i32), String)>,
    stage: Stage,
    compression: bool,
    /// Jeton de chiffrement envoyé, réponse du jeu attendue : rien d'autre n'est accepté
    name: Option<String>,
    /// Identifiant Xbox, quand le compte a été vérifié (vide sinon)
    xuid: String,
    /// Taille donnée par un plugin (1 : normale)
    scale: f32,
    /// Position des pieds au dernier `PlayerMoveEvent`
    event_pos: Option<(f32, f32, f32)>,
    protocol: i32,
    connected_at: Instant,
    window: Instant,
    batches: u32,
    /// Lots illisibles reçus dans la fenêtre d'une seconde (ignorés, puis déconnexion)
    bad_batches: u32,
    bytes: usize,
    id: i64,
    pack_responses: u8,
    /// Son jeu a refusé les packs de ressources : il joue sans
    without_packs: bool,
    chunks_sent: bool,
    joined: bool,
    /// Monture sur laquelle il est en selle
    riding: Option<i64>,
    /// Dernière position annoncée par le jeu
    pos: (f32, f32, f32),
    /// Chunk au centre de la zone chargée, et rayon accordé
    center: (i32, i32),
    /// Dernière position (en blocs) annoncée au jeu comme centre de la zone servie
    zone: (i32, i32, i32),
    radius: i32,
    /// Chunks déjà envoyés, et chunks restant à envoyer (les plus proches d'abord)
    loaded: HashSet<(i32, i32)>,
    /// Chunks réellement partis vers le jeu (le jeu ignore une créature posée dans un chunk
    /// qu'il n'a pas encore : elle ne lui est montrée qu'ensuite)
    delivered: HashSet<(i32, i32)>,
    queue: VecDeque<(i32, i32)>,
    pitch: f32,
    yaw: f32,
    head_yaw: f32,
    /// Tick du dernier déplacement, et tick de la dernière diffusion reçue des autres
    moved_tick: u64,
    /// Dernière orientation (regard, corps, tête) diffusée aux autres joueurs
    shown_look: (f32, f32, f32),
    /// Mise au point : paquets de mouvement reçus, sonde en cours et tick de la dernière sonde
    inputs: u64,
    /// Bloc donné par la commande « give », posé par les clics droits (inventaire provisoire)
    /// Inventaire complet du joueur (sac, barre, curseur, armure, seconde main)
    inv: PlayerWindows,
    /// Un inventaire non vide a déjà été envoyé (sert à interpréter un refus du jeu)
    inv_touched: bool,
    /// Mode de jeu du joueur (celui du serveur à son arrivée, puis /gamemode)
    mode: GameMode,
    /// Mort, en attente de réapparition (tick de la mort)
    dead: Option<u64>,
    /// Tick du dernier coup reçu : un joueur ne peut pas être frappé plus de 2 fois par seconde
    hurt_at: u64,
    /// Hauteur des pieds la plus haute depuis qu'il a quitté le sol (dégâts de chute)
    fall_peak: Option<f32>,
    /// Tick du dernier bloc actionné (porte, levier), pour ignorer les clics répétés
    last_toggle: u64,
    /// Tick de la dernière interaction avec un bloc (porte, coffre…)
    last_interact: u64,
    /// Le dernier bloc cliqué (clic droit) et son tick : un inventaire de plugin ouvert juste
    /// après anime le couvercle de ce coffre
    last_click: Option<((i32, i32, i32), u64)>,
    /// Accroupi / en course, d'après les mouvements envoyés par le jeu
    sneaking: bool,
    sprinting: bool,
    /// Nage (sprint dans l'eau), d'après ce que son jeu annonce
    swimming: bool,
    /// Langue de son jeu (`fr_fr`…), vide avant la connexion : celle du serveur
    lang: String,
    /// Tête sous l'eau, telle que son jeu l'a reçue en dernier (indicateur « respire »)
    shown_under: bool,
    /// Immobilisé par un plugin (`joueur:setImmobile`) : indicateur « immobile » (16) envoyé à
    /// son jeu, qui ne le laisse plus avancer ni sauter (il peut encore tourner la tête)
    immobile: bool,
    /// Ligne sous le pseudo, vue par les autres (`joueur:setScoreTag`) ; vide : aucune
    score_tag: String,
    /// Propriétés de joueur posées par les plugins (`joueur:setProperty`) : (numéro, valeur)
    player_props: Vec<(u32, i32)>,
    /// Position au dernier tour des contacts (buissons de baies : il faut bouger pour s'y piquer)
    contact_at: Option<(f32, f32, f32)>,
    /// Tours de suite passés la tête dans un bloc plein (étouffement)
    in_wall: u8,
    /// Gel dans la neige poudreuse, en ticks (140 : gelé, il prend des dégâts)
    frozen: u16,
    /// Son livre de recettes a reçu la liste de ses recettes débloquées (recipesUnlock)
    recipes_sent: bool,
    /// Empreinte de son inventaire (et d'être dans l'eau) au dernier tour des recettes
    recipe_key: u64,
    /// Apparence montrée aux autres : celle du jeu, ou celle qu'un plugin a donnée
    /// (None : apparence par défaut)
    skin: Option<Arc<crate::player::Skin>>,
    /// Ce que les plugins ont demandé pour son apparence : un skin, une cape (son fichier),
    /// des pièces ajoutées au skin (leurs fichiers). `skin` est refait à partir de là.
    plugin_skin: Option<Arc<crate::player::Skin>>,
    plugin_cape: Option<String>,
    skin_parts: Vec<String>,
    /// Identifiant universel que le jeu se donne (None : inconnu, jeu hors ligne sans identité)
    uuid: Option<[u8; 16]>,
    /// Apparence annoncée par le jeu à la connexion, pour y revenir (`joueur:resetSkin`)
    own_skin: Option<Arc<crate::player::Skin>>,
    /// Tick du dernier geste du bras relayé aux autres joueurs
    last_swing: u64,
    /// Tick du dernier geste du joueur (bras, coup) : un transfert par le proxy attend
    /// qu'il ait relâché (voir `proxied::GESTURE_SETTLE`)
    last_gesture: u64,
    /// Transfert par le proxy demandé pendant un geste : serveur, port, tick limite
    transfer_pending: Option<(String, i64, u64)>,
    /// Objet en main tel que les autres joueurs le voient (identifiant, présent ou non)
    shown_held: Option<(i16, u8, u16, u64)>,
    /// … et dans sa seconde main
    shown_off: Option<(i16, u8, u16, u64)>,
    /// Armure montrée aux autres joueurs au dernier envoi
    shown_armor: [(i16, u8, u16); 4],
    /// Arc : tick où il a commencé à le bander
    drawing: Option<u64>,
    /// Effets en cours : (numéro, niveau à partir de 0, tick de fin)
    effects: Vec<effects::Effect>,
    /// En feu jusqu'à ce tick (0 : non)
    burn_until: u64,
    /// Air qu'il lui reste, en ticks (300 : plein) ; négatif : il se noie
    air: i32,
    /// Tick où lui redonner sa vie et sa faim après son arrivée (0 : rien à faire)
    resync_at: u64,
    /// Effets à lui rendre peu après son arrivée : (effet, niveau, ticks restants) à la suite
    returning: Vec<i32>,
    /// Tick de sa dernière potion lancée
    threw_at: u64,
    /// Dernier tick où une pièce d'armure a été enfilée d'un clic droit, et dernier tick où
    /// le jeu a demandé un changement d'armure
    armor_at: u64,
    armor_asked_at: u64,
    /// Pièces portées juste avant cette demande : si elles n'ont pas changé, la demande a échoué
    armor_before: [i16; 4],
    /// Atelier ouvert (tailleur de pierre, table de forgeron ou d'enchantement) et sa position
    station: Option<(crate::block::ContainerType, (i32, i32, i32))>,
    /// Table d'enchantement : les propositions envoyées (niveaux demandés, enchantements,
    /// numéro que le jeu renvoie), l'objet pour lequel elles ont été faites, la graine du
    /// joueur (elle change à chaque enchantement) et le prochain numéro de proposition
    enchant_options: Vec<(u32, Vec<(u8, u8)>, u32)>,
    enchant_for: inventory::ItemStack,
    enchant_seed: u32,
    enchant_next: u32,
    /// Geste en cours avec l'objet tenu (longue-vue, corne, pinceau) : le tick où il s'arrête
    /// de lui-même (0 : aucun ; le plus grand nombre : jusqu'au relâchement du bouton)
    using_until: u64,
    /// Dernier appel de corne de chèvre
    horn_at: u64,
    /// Plane en élytres ; fusée qui le pousse jusqu'à ce tick ; dernier déplacement (blocs par tick)
    gliding: bool,
    rocket_until: u64,
    vel: (f32, f32, f32),
    /// Le jeu de ce joueur a reçu sa vitesse du serveur : il l'attend désormais à chaque changement d'allure
    speed_managed: bool,
    /// Tick du dernier message « objet désactivé » qu'il a reçu
    told_off_at: u64,
    /// Heure du monde de son dernier repos (nuit dormie, mort ou arrivée) : au bout de trois
    /// jours sans dormir, les phantoms viennent le chercher
    rested_at: i64,
    /// Dégâts du dernier coup reçu (avant armure) : pendant la demi-seconde
    /// d'invulnérabilité qui suit, seul un coup plus fort passe
    hurt_amount: f32,
    /// En train de tomber (dernier déplacement) : son coup est critique
    falling: bool,
    /// Les pieds sur un bloc (dernier déplacement), et en vol (annoncé par son jeu)
    grounded: bool,
    flying: bool,
    /// Vol permis par un plugin en survie ou en aventure
    allow_flight: bool,
    /// Tick où il s'est accroupi (le bouclier se lève cinq ticks après)
    sneak_since: u64,
    /// Bouclier abaissé de force jusqu'à ce tick (frappé à la hache)
    shield_off_until: u64,
    /// Bouclier levé, tel que les autres joueurs le voient
    shown_blocking: bool,
    /// Tick de la dernière ouverture d'écran envoyée à ce joueur
    screen_tick: u64,
    /// Anti-abus du chat : début de la fenêtre et messages envoyés dedans
    chat_window: Instant,
    chat_count: u32,
    /// Diagnostic : interactions déjà journalisées
    interactions_logged: u8,
    /// Diagnostic : interactions illisibles déjà journalisées
    unread_logged: u8,
    gesture_logged: u8,
    /// Mise au point (debug=true) : lignes « [trace] » encore permises, et derniers drapeaux
    /// de mouvement notés
    trace_left: u16,
    trace_flags: Vec<i32>,
    last_input: Instant,
    /// Le signal d'apparition reste à envoyer, une fois le terrain initial parti
    spawn_pending: bool,
    /// Changement de dimension : le signal « apparu » part dès ce numéro de chunk envoyé (les
    /// neuf autour du joueur), sans attendre tout le terrain. 0 : pas de raccourci.
    spawn_quick: u64,
    /// Arrivée par transfert dans la même dimension : faux passage par une autre dimension
    /// en cours (le jeu y jette tous les chunks du serveur précédent). Tick limite, puis
    /// place, lacet et tangage d'arrivée ; la suite part quand le jeu confirme ce passage.
    transfer_wait: Option<(u64, (f32, f32, f32), f32, f32)>,
    /// Ticks passés dans un portail (65535 : déjà franchi, tant qu'il n'en sort pas)
    in_portal: u16,
    /// Chunks confiés aux fils d'encodage : numéro du prochain, du prochain à envoyer, et
    /// ceux déjà prêts (envoyés dans l'ordre, du centre vers l'extérieur)
    chunk_next: u64,
    chunk_sent: u64,
    chunk_ready: std::collections::BTreeMap<u64, EncodedChunk>,
    probe: u8,
    probe_tick: u64,
    synced_tick: u64,
    /// Idem pour les joueurs à moyenne distance et pour les lointains (voir `broadcast_players`)
    synced_mid: u64,
    synced_far: u64,
    /// Joueurs visibles proches, à moyenne distance et lointains, au dernier passage
    ring_counts: (u32, u32, u32),
    /// Faim : satiété (réserve invisible), fatigue accumulée, minuterie de la vie regagnée
    saturation: f32,
    exhaustion: f32,
    food_timer: u32,
    /// Tick du début du repas en cours
    eating: Option<u64>,
    /// L'aliment (objet, variante) dont le repas en cours a commencé
    eating_what: (i16, u16),
    /// Lits de couleur déjà annoncés à ce joueur
    beds_seen: HashSet<(i32, i32, i32)>,
    /// Têtes et bannières dont le joueur a reçu les données
    decor_seen: HashSet<(i32, i32, i32)>,
    /// Pistons sortis déjà montrés à ce joueur
    pistons_seen: HashSet<(i32, i32, i32)>,
    /// Coffres doubles déjà annoncés à ce joueur, et coffres dont l'union vient de changer
    pairs_seen: HashSet<(i32, i32, i32)>,
    pairs_stale: HashSet<(i32, i32, i32)>,
    /// Lit où le joueur dort, et depuis quel tick
    sleeping: Option<(i32, i32, i32)>,
    slept_at: u64,
    /// Bloc en cours de minage, et tick des derniers éclats montrés
    mining: Option<(i32, i32, i32)>,
    punched_at: u64,
    /// Dernier bruit de frappe relayé, panneau dont l'éditeur est ouvert
    hit_sound_at: u64,
    sign_edit: Option<(i32, i32, i32)>,
    /// Fin du dernier paquet d'animation reçu de ce joueur (voir `wake`)
    animate_tail: Vec<u8>,
    /// Déplacements invalides refusés (plus de `MAX_STEP` blocs d'un coup)
    corrections: u32,
    /// Autres joueurs actuellement affichés chez ce client
    visible: HashSet<i64>,
    /// Joueurs inscrits dans sa liste des joueurs : identifiant d'entité → identifiant universel
    listed: HashMap<i64, [u8; 16]>,
    /// Objets au sol que son jeu affiche
    items_seen: HashSet<i64>,
    /// Créatures que son jeu affiche
    mobs_seen: HashSet<i64>,
    /// Données du joueur (vie, expérience, noms…), chargées à son entrée
    data: Option<PlayerData>,
    /// Vrai si le joueur vient pour la première fois (aucune sauvegarde trouvée)
    first_visit: bool,
    /// Le jeu a signalé un paquet illisible : son départ ne dit rien sur la liste d'objets
    reported_error: bool,
    /// Signalements de paquets illisibles (156) déjà écrits dans le journal pour cette connexion
    violations_logged: u8,
    /// Morceaux de packs de ressources envoyés à cette connexion
    pack_chunks: u32,
    /// Morceaux de packs demandés, pas encore envoyés : ils partent au rythme du joueur
    /// (voir `pack_upload_tick`)
    pack_queue: VecDeque<(String, u32)>,
}

pub struct Server {
    pub cfg: Config,
    /// Transport de test (fermé hors des tests) ; les joueurs entrent par NetherNet
    local: LocalServer,
    /// Joueurs amenés par le proxy (`proxy` dans basalt.yml ; fermé sinon)
    link: crate::proxy_link::LinkServer,
    /// Joueurs arrivés par transfert depuis un autre serveur du proxy, pas encore apparus
    arriving: HashSet<SocketAddr>,
    clients: HashMap<SocketAddr, Client>,
    /// Le monde où le serveur se trouve en ce moment (voir `realms.rs`)
    realm: String,
    /// Le monde principal, celui de `world.dir`
    main_realm: String,
    /// Les autres mondes ouverts, rangés
    realms: HashMap<String, realms::Realm>,
    /// Copies et suppressions de mondes en cours sur le fil du disque (voir `realms.rs`)
    world_jobs: Vec<realms::WorldJob>,
    /// Mondes à ouvrir dès que leur copie sera terminée : (nom, type, graine)
    deferred_loads: Vec<(String, Option<String>, Option<String>)>,
    /// Le monde de chaque joueur connecté
    homes: HashMap<SocketAddr, String>,
    /// Pertes déjà signalées à la lecture d'un monde venu du jeu (pour ne pas les répéter)
    losses_told: usize,
    /// Règle `dodaylightcycle` à faux dans ce monde : l'heure est arrêtée sur cette valeur
    time_frozen: Option<i64>,
    /// Règle `doweathercycle` de ce monde : la météo change d'elle-même
    do_weather: bool,
    plugins: PluginHost,
    /// Photo des blocs à données de chaque monde, telle que les plugins la lisent
    tile_mirrors: HashMap<String, crate::lua::TileChunks>,
    /// Mises à jour de blocs demandées par les plugins : tick → (monde, position)
    block_updates: std::collections::BTreeMap<u64, Vec<(String, (i32, i32, i32))>>,
    /// Paquet de recettes du serveur officiel par protocole, avant les changements des
    /// plugins, et l'état du registre des recettes de plugin déjà envoyé
    crafting_vanilla: HashMap<i32, Vec<u8>>,
    recipes_stamp: u64,
    motd: String,
    tick: u64,
    running: bool,
    next_id: i64,
    /// Personnages non joueurs des plugins, par nom en minuscules
    npcs: HashMap<String, Npc>,
    /// Créatures (animaux) du monde
    mobs: HashMap<i64, mobs::Mob>,
    mob_rng: crate::world::generator::Rng,
    /// Tailleur de pierre : par protocole, les numéros de recette du serveur officiel (ceux
    /// que le jeu cite) et le nom de la recette
    cut_ids: HashMap<i32, HashMap<u32, String>>,
    /// Limite de mémoire : plafond courant du cache de terrain, et tick du dernier avertissement
    memory_cap: usize,
    memory_warned: u64,
    /// Le jeu a refusé l'apparition d'une créature : plus d'animaux
    mobs_refused: bool,
    /// Chunks déjà peuplés d'animaux (une fois par chunk, à la première visite)
    /// Régions d'enregistrement des créatures, et chunks dont les créatures sont en mémoire
    mob_store: mob_store::MobStore,
    mob_chunks: HashSet<(i32, i32)>,
    /// Nœuds de laisse attachés aux barrières : identifiant → bloc de la barrière
    knots: HashMap<i64, (i32, i32, i32)>,
    /// Crachats de lama en vol
    spits: Vec<mobs::Spit>,
    /// Animaux changés depuis le dernier enregistrement
    mobs_dirty: bool,
    /// Objets posés au sol
    ground: HashMap<i64, GroundItem>,
    /// Noms des blocs, partagés avec les plugins
    plugin_blocks: Option<Arc<crate::data::BlockNames>>,
    /// Le jeu refuse les objets au sol : le butin retourne directement dans l'inventaire
    drops_refused: bool,
    /// Écriture de LevelChunk en cours d'essai (mise au point avec le vrai jeu)
    chunk_variant: u8,
    /// Paquets d'état du joueur que le jeu a refusés : ils ne sont plus envoyés
    refused_extras: HashSet<u32>,
    /// Paquet refusé (signalement 156) → adresses des joueurs qui l'ont signalé. Un repli
    /// pour tout le serveur demande deux adresses différentes (ou un opérateur authentifié) :
    /// un seul client ne peut pas dégrader le jeu des autres avec de faux signalements.
    violation_reporters: HashMap<i32, HashSet<std::net::IpAddr>>,
    /// Paquets relevés auprès du serveur officiel : protocole -> identifiant -> contenu
    captured: HashMap<i32, HashMap<u32, Vec<u8>>>,
    /// Les mêmes, déjà emballés et compressés (protocole, identifiant) : envoyés tels quels
    captured_ready: HashMap<(i32, u32), Arc<Vec<u8>>>,
    /// Packs de ressources proposés aux joueurs (dossier `resource_packs/`)
    /// Blocs créés par les plugins, tels que déclarés aux joueurs : (nom, NBT réseau)
    custom_blocks: Arc<Vec<(String, Vec<u8>)>>,
    packs: Vec<crate::utils::packs::ResourcePack>,
    /// Morceaux des packs déjà emballés et compressés, prêts à partir ([pack][morceau]) :
    /// préparés une fois au démarrage sur un autre fil, ils ne coûtent ensuite qu'une copie.
    pack_batches: Arc<std::sync::OnceLock<Vec<Vec<Vec<u8>>>>>,
    /// Un joueur qui refuse les packs ne peut pas entrer (`force_resources`)
    force_packs: bool,
    /// Paquets relevés que le jeu a refusés : ils ne sont plus envoyés
    refused_captured: HashSet<u32>,
    last_save: Instant,
    /// Opérateurs du serveur (pseudos en minuscules), enregistrés dans ops.txt
    ops: OpList,
    /// Liste blanche (pseudos en minuscules), enregistrée dans white-list.txt
    whitelist: NameList,
    /// Bannissements par pseudo et par adresse IP (`banned-players.txt`, `banned-ips.txt`)
    banned_players: crate::permission::bans::BanList,
    banned_ips: crate::permission::bans::BanList,
    /// Les deux listes, telles que les plugins les lisent (refaites à chaque changement)
    bans_snap: Arc<Vec<(String, bool, String, String, i64)>>,
    /// Commande lancée par un bloc de commande : d'où elle part, qui la signe, et ce qu'elle
    /// répond (recueilli au lieu d'être écrit dans la console)
    cmd_origin: Option<(f32, f32, f32)>,
    cmd_signer: Option<String>,
    cmd_output: Option<Vec<String>>,
    /// `/function` en cours : (commandes qu'il peut encore lancer, imbrication)
    fn_budget: Option<(u64, u32)>,
    /// Commande d'un joueur en cours, règle sendCommandFeedback coupée : seules ses erreurs
    /// lui sont répondues
    quiet_feedback: bool,
    /// Groupes de permissions (`permissions.yml`), et ce que les plugins en voient
    groups: crate::permission::groups::Groups,
    groups_snap: Arc<Vec<crate::lua::GroupSnap>>,
    /// Recul choisi par un écouteur de EntityDamageByEntityEvent pour le coup en cours
    pvp_knock: Option<(f32, f32)>,
    /// Joueurs cachés à un autre (`joueur:hidePlayer`) : pseudo de celui qui ne voit pas (en
    /// minuscules) -> pseudos cachés ; et joueurs cachés à tous (`joueur:setVanished`)
    hidden_from: HashMap<String, HashSet<String>>,
    vanished: HashSet<String>,
    /// Édition du monde en volume : presse-papiers et historique de chaque joueur (pseudo en minuscules)
    /// L'avertissement « téléportation indisponible » a déjà été affiché
    /// Heure du monde au démarrage (en ticks de jeu), décalée par /time
    time_base: i64,
    /// Le jeu a refusé le paquet qui fait apparaître un autre joueur : il n'est plus envoyé
    add_player_refused: bool,
    /// Couleur des lits posés par les joueurs (rangée aussi avec les données des blocs)
    bed_colors: HashMap<(i32, i32, i32), u8>,
    /// Blocs en train de tomber (sable, gravier…)
    falling: HashSet<(i32, i32, i32)>,
    /// Flammes suivies (voir `fire.rs`)
    fires: HashSet<(i32, i32, i32)>,
    /// TNT amorcées
    tnt: HashMap<i64, fire::Tnt>,
    /// Objets et blocs désactivés par l'administration (noms sans « minecraft: ») : on ne
    /// peut ni les poser ni s'en servir. Enregistrés dans disabled.txt.
    disabled: HashSet<String>,
    /// Analyse de la carte, partagée avec le fil qui la fait
    scan: Arc<std::sync::Mutex<scan::ScanState>>,
    /// Images des objets et des blocs, lues dans les packs à la première demande
    textures: Option<textures::Textures>,
    /// Réponses longues de l'API gardées en réserve (listes des objets et des blocs)
    api_cache: HashMap<String, String>,
    /// Versions plus récentes des plugins installés, publiées sur le catalogue du site
    plugin_updates: crate::plugin::updates::Updates,
    /// Vérification de ces mises à jour à faire (au démarrage, après un reload)
    updates_next: Option<Instant>,
    /// (vérification avancée par un reload : celle de Basalt n'a pas à être refaite)
    updates_reload: bool,
    /// Couleurs des blocs tirées des textures, pour la carte (voir `map_colours`)
    map_colours: map::Colours,
    map_colours_started: bool,
    /// Jetons de l'API, partagés avec son fil (None : API éteinte)
    api_tokens: Option<api::Tokens>,
    /// Questions arrivées par l'API de gestion (None : API éteinte)
    api_rx: Option<Receiver<api::ApiRequest>>,
    /// Adresse écoutée par l'API, une fois ouverte
    pub api_addr: Option<SocketAddr>,
    /// Commandes arrivées par RCON (None : fermé)
    rcon_rx: Option<Receiver<crate::network::rcon::RconCommand>>,
    pub rcon_addr: Option<SocketAddr>,
    /// Ce que Query publie (None : fermé)
    query_info: Option<crate::network::query::Shared>,
    /// Une sauvegarde est en cours sur le fil du disque
    backup_running: Arc<std::sync::atomic::AtomicBool>,
    /// Début de la dernière sauvegarde (ou démarrage du serveur)
    backup_at: Instant,
    /// Projectiles en vol
    shots: HashMap<i64, shots::Shot>,
    /// Nuages des potions persistantes : (lieu, potion, tick de fin, lanceur)
    clouds: Vec<((f32, f32, f32), u16, u64, Option<i64>)>,
    /// Marchand ambulant en visite : lui et ses lamas, et le tick de son départ
    trader_visit: Option<(Vec<i64>, u64)>,
    /// Creepers arrivés au bout de leur mèche : (créature, centre, puissance, nom)
    booms: Vec<(i64, (f32, f32, f32), f32, &'static str)>,
    /// Feuilles privées de tronc, et le tick où chacune tombera
    decaying: HashMap<(i32, i32, i32), u64>,
    /// Orbes d'expérience au sol
    orbs: HashMap<i64, survival::Orb>,
    /// Créatures blessées par une armure à épines, à traiter après leur tour : (créature, dégâts)
    thorned: Vec<(i64, f32)>,
    /// Abeilles arrivées devant leur ruche ce tick : (créature, ruche, chargée de nectar)
    bees_home: Vec<(i64, (i32, i32, i32), bool)>,
    /// Règles d'apparition du jeu, si ses fichiers sont posés dans `spawn_rules`
    spawn_rules: Option<std::sync::Arc<spawn_rules::SpawnRules>>,
    /// Crocs d'évocateur : (tick d'apparition, identifiant, position, lanceur)
    fangs: Vec<(u64, i64, (f32, f32, f32), i64)>,
    /// Bruits du tick pour les wardens : (où, qui, colère qu'il suscite)
    vibrations: Vec<((f32, f32, f32), Option<mobs::Prey>, u32)>,
    /// Générateurs des épreuves, cœurs de grinceur, raids, combat contre l'Ender Dragon
    kin: mobs::KinWorld,
    /// Bruits en route vers un warden : (tick d'arrivée, warden, où, qui, colère)
    heard_later: Vec<(u64, i64, (f32, f32, f32), Option<mobs::Prey>, u32)>,
    /// Le temps qu'il fait
    weather: weather::Weather,
    /// Éclairs montrés aux joueurs, à retirer à la seconde suivante
    bolts: Vec<i64>,
    /// Les bateaux du monde
    boats: HashMap<i64, boats::Boat>,
    boats_dirty: bool,
    /// Porte-armures et tableaux (voir `stands`)
    stands: HashMap<i64, stands::Stand>,
    paintings: HashMap<i64, stands::Painting>,
    fixtures_dirty: bool,
    /// Wagonnets (voir `carts`)
    carts: HashMap<i64, carts::Cart>,
    carts_dirty: bool,
    /// Balises réglées : position -> (effet principal, second effet)
    beacons: HashMap<(i32, i32, i32), (i32, i32)>,
    beacons_dirty: bool,
    /// Cartes remplies : numéro -> centre
    maps: HashMap<i64, maps::MapInfo>,
    /// Carte agrandie à l'établi, proposée par la dernière vérification de fabrication :
    /// (ancienne carte, nouvelle), enregistrée si la fabrication passe
    zoom_offer: std::cell::Cell<Option<(i64, i64)>>,
    /// Dessin gardé des cartes verrouillées
    map_locked: HashMap<i64, Vec<u32>>,
    /// Dessins de cartes récents (tick, pixels) : un jeu qui redemande une carte en boucle ne
    /// fait pas redessiner 128 × 128 colonnes à chaque fois
    map_drawn: HashMap<i64, (u64, std::sync::Arc<Vec<u32>>)>,
    /// Demandes de cartes par joueur dans la seconde en cours (début, nombre)
    map_asks: HashMap<SocketAddr, (u64, u32)>,
    /// Images dessinées par les plugins (`server.maps.draw`) : numéro -> pixels. Pas
    /// enregistrées : le plugin les redessine à chaque démarrage.
    map_images: HashMap<i64, Vec<u32>>,
    maps_dirty: bool,
    /// Contenu des sacs, par numéro (voir `bundles`)
    bundles: HashMap<u32, Vec<inventory::ItemStack>>,
    bundles_dirty: bool,
    /// Boussoles de magnétite : numéro de suivi → magnétite visée
    lodestones: HashMap<i32, (i32, i32, i32)>,
    lodestones_dirty: bool,
    /// Cases désactivées des crafters (un bit par case)
    crafter_off: HashMap<(i32, i32, i32), u16>,
    crafters_dirty: bool,
    /// Fusées lancées du sol : (identifiant, position, vitesse, tick où elles éclatent)
    rockets: Vec<(
        i64,
        (f32, f32, f32),
        (f32, f32, f32),
        u64,
        crate::item::firework::Rocket,
    )>,
    /// Conteneurs dont le couvercle est ouvert
    lids: HashSet<(i32, i32, i32)>,
    /// Joueurs qui passent le pinceau sur un bloc suspect
    brushing: HashMap<SocketAddr, archaeology::Brushing>,
    /// Coffres-forts : les joueurs déjà servis (`vaults.txt`)
    vaults: HashMap<(i32, i32, i32), Vec<String>>,
    vaults_dirty: bool,
    /// Coffres marqués par `monde:setLootTable`, remplis à leur première ouverture
    /// (`loot_chests.txt`)
    loot_chests: HashMap<(i32, i32, i32), crate::world::structures::Loot>,
    loot_chests_dirty: bool,
    /// Tables de butin des plugins inscrites avant que les objets du jeu soient connus
    /// (pendant le chargement des plugins) : vérifiées et inscrites juste après
    loot_waiting: Vec<(String, String, String, String)>,
    /// Vrai une fois les objets du jeu chargés (ou leur chargement manqué)
    items_checked: bool,
    /// Coffres-forts ouverts : les objets qui restent à sortir, et quand sort le prochain
    vault_ejects: Vec<((i32, i32, i32), Vec<inventory::ItemStack>, u64)>,
    /// Le bouchon de chaque pêcheur
    hooks: HashMap<SocketAddr, fishing::Hook>,
    /// Coffres doubles : chaque moitié → (x, z) de l'autre
    pairs: HashMap<(i32, i32, i32), (i32, i32)>,
    /// Inventaires créés par les plugins
    menus: HashMap<String, menus::Menu>,
    /// Formulaires des plugins en attente de réponse, par joueur
    forms: HashMap<SocketAddr, Vec<forms::Pending>>,
    /// Dernier numéro de formulaire donné
    form_seq: u32,
    /// Eau gelée par les semelles givrantes : (bloc) → tick où elle fond
    frost: HashMap<(i32, i32, i32), u64>,
    /// Ce qui porte le coup en cours : 1 un projectile, 2 une explosion (0 : autre chose)
    hurt_by: u8,
    /// Précision sur le coup en cours pour le message de mort (clé de lang/ : « death.lava »),
    /// vide d'ordinaire
    hurt_kind: &'static str,
    /// D'où vient le coup en cours (pieds de l'attaquant, lieu de l'explosion) : un bouclier
    /// levé de ce côté le pare. Aucun : le coup ne se pare pas.
    hurt_from: Option<(f32, f32, f32)>,
    /// Le dernier coup porté par `hurt` a été paré au bouclier
    hurt_blocked: bool,
    /// Départs de joueurs en jeu depuis le démarrage, par cause (pour le rapport de mesures)
    leaves: HashMap<&'static str, u64>,
    /// Le jeu a refusé le paquet de déplacement des autres joueurs : il n'est plus envoyé
    move_actor_refused: bool,
    /// Idem pour l'objet tenu en main et pour le geste du bras des autres joueurs
    equip_refused: bool,
    animate_refused: bool,
    /// Idem pour la liste des joueurs (noms et skins)
    player_list_refused: bool,
    /// Photo des créatures pour les plugins, et le tick où elle a été prise
    mob_snaps: std::cell::RefCell<(u64, Arc<Vec<(String, Vec<crate::lua::MobSnap>)>>)>,
    /// Dernière créature apparue par `summon_mob`
    last_summoned: Option<i64>,
    /// Créatures qu'un plugin vient de faire apparaître : (plugin, son numéro d'attente) →
    /// identifiant. `server.entities.spawn` rend la créature avant qu'elle n'existe ; ses
    /// ordres portent ce numéro (négatif), traduit ici.
    tickets: HashMap<(String, i64), i64>,
    /// Un skin de plugin a été montré ; et le jeu en a refusé un (ils ne sont plus employés)
    plugin_skins_shown: bool,
    plugin_skins_refused: bool,
    /// Boutons enfoncés à relâcher : (tick, position, état au repos)
    releases: Vec<(u64, (i32, i32, i32), u32)>,
    /// Portes ouvertes par un villageois : (position, tick où la refermer)
    open_doors: Vec<((i32, i32, i32), u64)>,
    /// Joueurs dont la sauvegarde est en cours d'écriture (pseudos en minuscules)
    saving: Arc<std::sync::Mutex<HashSet<String>>>,
    started: Instant,
    world: crate::world::World,
    /// Point d'apparition du monde (bloc où se tiennent les pieds)
    spawn: (i32, i32, i32),
    /// Envoie la liste d'objets réduite (nécessaire à « give ») ; repasse à la liste vide
    /// si le jeu la refuse ou décroche juste après l'apparition.
    /// Liste d'objets envoyée : 2 complète (données du jeu), 1 réduite, 0 vide. Le serveur
    /// descend d'un cran si le jeu refuse la liste, gèle ou décroche juste après l'apparition.
    items_level: u8,
    /// Données du jeu (objets, blocs), si le dossier `data/` est présent
    data: Option<Arc<GameData>>,
    /// Tous les blocs du jeu, avec leurs règles (construit à partir des données)
    blocks: Option<BlockRegistry>,
    /// Eau et lave qui s'écoulent (absent sans les données du jeu)
    liquids: Option<crate::world::liquid::Liquids>,
    /// La redstone du monde (absente sans les données du jeu)
    redstone: Option<crate::world::redstone::Redstone>,
    /// Pistons sortis : position -> collant (pour les montrer aux joueurs qui arrivent)
    pistons: HashMap<(i32, i32, i32), bool>,
    /// Prochain numéro de pile pour les objets créés par les blocs (fours)
    tile_net_id: i32,
    /// Composteurs pleins qui mûrissent : (position, tick où ils sont prêts)
    composters: Vec<((i32, i32, i32), u64)>,
    /// Gros paquets déjà compressés, par (identifiant, taille, empreinte du contenu)
    packet_cache: HashMap<(u32, usize, u64), Arc<Vec<u8>>>,
    /// Paquets en attente pour chaque joueur, déjà mis en forme (et sa compression) : envoyés
    /// en un seul lot à la fin du tour de boucle, comme le serveur officiel regroupe ses
    /// paquets. Un lot par paquet faisait, avec une foule, des centaines de milliers d'envois
    /// par seconde à chiffrer : les fils NetherNet saturaient vers 250 joueurs et toutes les
    /// liaisons tombaient. Global (pas propre à un monde).
    outbox: HashMap<SocketAddr, (Vec<u8>, bool)>,
    /// Ce qu'est chaque état de bloc pour un objet au sol (voir `cell`)
    cell_kinds: std::cell::RefCell<HashMap<u32, Cell>>,
    /// Résultats des recherches `/locate`, faites sur un fil à part : (destinataire, message)
    locate_tx: std::sync::mpsc::Sender<(Option<SocketAddr>, String)>,
    locate_rx: std::sync::mpsc::Receiver<(Option<SocketAddr>, String)>,
    /// Recherches `/locate` en cours
    locate_busy: Arc<std::sync::atomic::AtomicUsize>,
    /// Envoie les numéros de pile avec les objets ; coupé si le jeu refuse ce format
    item_net_ids: bool,
    /// Expérience en cours (voir `experiment_name`) et verrou une fois qu'une expérience tient
    experiment: u8,
    experiment_locked: bool,
    /// Un port n'a pas pu être ouvert au démarrage : le serveur s'arrête aussitôt
    start_failed: bool,
    global_window: Instant,
    global_bytes: usize,
    auth_keys: Option<Arc<KeySet>>,
    logins: LoginWorkers,
    key_fetcher: Option<KeyFetcher>,
    last_key_error: String,
    perf: Perf,
    /// Signalisation HTTP de NetherNet (port TCP du serveur)
    signaling: Option<Signaling>,
    /// Transport NetherNet (liaison WebRTC), si disponible
    nether: Option<crate::network::nethernet_thread::NetherNetHandle>,
    /// Joueurs dont le jeu ne suit plus : octets en attente d'envoi (rafraîchi tous les 4 ticks)
    slow: HashMap<SocketAddr, usize>,
    /// Pendant les mesures : paquets et octets envoyés par type de paquet, et depuis quand
    sent_stats: HashMap<u32, (u64, u64)>,
    sent_since: Instant,
    chunk_pool: ChunkPool,
    /// Demandes d'entrée NetherNet en attente de leur session (préparée sur un fil à part)
    join_waiting: HashMap<SocketAddr, Request>,
    /// Demandes d'entrée récentes, par adresse (voir `join_allowed`)
    join_recent: VecDeque<(std::net::IpAddr, Instant)>,
    join_refused_at: Option<Instant>,
    /// Sessions admises comme joueurs simulés venus d'une autre machine (clé `players.bot-key`)
    bot_sessions: HashMap<SocketAddr, Instant>,
}

/// Mesure de la charge : le serveur vise 20 ticks par seconde.
struct Perf {
    window: Instant,
    ticks: u32,
    worst_late: Duration,
    /// Dernière fenêtre terminée : (ticks par seconde, pire retard d'un tick)
    last: (f32, Duration),
    traffic: crate::transport::Traffic,
    /// Trafic par seconde sur la dernière fenêtre
    rates: (u64, u64, u64, u64),
    warned: Option<Instant>,
}

/// Mise au point du blocage du jeu après l'apparition : chaque expérience retire une
/// partie de ce que le serveur envoie, pour trouver laquelle fige le jeu.
const EXPERIMENTS: u8 = 6;

/// Nom d'une expérience, pour le journal.
fn experiment_name(exp: u8) -> &'static str {
    match exp {
        0 => "envoi complet, listes vides",
        1 => "plaines, terrain vide (aucun bloc)",
        2 => "plaines, sans les paquets d'état du joueur",
        3 => "plaines, sans la liste d'objets",
        4 => "plaines, terrain vide, sans état du joueur ni liste d'objets",
        _ => "plaines, envoi complet",
    }
}

/// Objet (nom court, variante) que le jeu ne connaît vraiment qu'avec une expérience activée :
/// escaliers et dalles de laine et de béton, et le contenu du pack « Drop 4 of 2026 » du serveur officiel
/// (glace, engelure, potions et flèches 47 à 49).
fn experimental_item(name: &str, aux: u32) -> bool {
    [
        "_wool_stairs",
        "_wool_slab",
        "_concrete_stairs",
        "_concrete_slab",
    ]
    .iter()
    .any(|end| name.ends_with(end))
        || matches!(
            name,
            "frostbite_spawn_egg" | "icicle" | "ice_crystal" | "ice_ball"
        )
        || (matches!(name, "potion" | "splash_potion" | "lingering_potion")
            && matches!(aux, 47 | 48))
        || (name == "arrow" && matches!(aux, 48 | 49))
}

/// Expériences qui retirent la liste des objets, ou l'état du joueur.
fn experiment_skips_items(exp: u8) -> bool {
    exp == 3 || exp == 4
}

fn experiment_skips_state(exp: u8) -> bool {
    exp == 2 || exp == 4
}

/// Objet posé au sol.
struct GroundItem {
    item: i16,
    /// Variante (couleur d'un lit) et usure (outil entamé)
    meta: u16,
    damage: u16,
    ench: crate::item::Ench,
    /// Nom et description propres à l'objet (voir `item::label`)
    label: u32,
    /// Bloc correspondant à l'objet (pour son affichage)
    block: u32,
    count: u8,
    /// Position (centre de la base), vitesse, contact avec le sol
    body: item_physics::Body,
    /// Immobile au sol : recalculé seulement de temps en temps
    resting: bool,
    /// Dernière position envoyée aux joueurs
    sent: (f32, f32, f32),
    /// Tick d'apparition
    born: u64,
    /// Âge en ticks, compté seulement quand un joueur est assez près (comme dans le jeu, où un
    /// objet ne vieillit que dans une zone chargée) : disparition à 5 minutes
    age: u64,
    /// Ramassable à partir de ce tick
    pickup_at: u64,
}

/// Durée de vie d'un objet au sol : 5 minutes.
const ITEM_LIFETIME: u64 = 6000;
/// Objets au sol au plus : au-delà, les plus anciens disparaissent.
const MAX_GROUND_ITEMS: usize = 2000;

/// La clé présentée par des joueurs simulés est-elle celle du serveur (`players.bot-key`) ?
/// Une clé de moins de 16 caractères n'ouvre rien : elle se devinerait.
fn bot_key_ok(wanted: &str, given: Option<&str>) -> bool {
    match given {
        Some(g) if wanted.len() >= 16 => api::same_token(wanted.as_bytes(), g.as_bytes()),
        _ => false,
    }
}

/// Durée pendant laquelle une demande d'entrée compte contre son adresse.
const JOIN_WINDOW: Duration = Duration::from_secs(30);

/// Une adresse peut-elle encore demander à entrer : au plus `max` demandes par fenêtre de
/// 30 secondes. La demande acceptée est notée ; les anciennes sont oubliées.
fn join_allowed(
    recent: &mut VecDeque<(std::net::IpAddr, Instant)>,
    ip: std::net::IpAddr,
    now: Instant,
    max: usize,
) -> bool {
    while recent
        .front()
        .map(|(_, at)| now.duration_since(*at) >= JOIN_WINDOW)
        .unwrap_or(false)
    {
        recent.pop_front();
    }
    // (file bornée : sous une avalanche venue de mille adresses, les plus anciennes sortent)
    if recent.len() >= 4096 {
        recent.pop_front();
    }
    if recent.iter().filter(|(a, _)| *a == ip).count() >= max {
        return false;
    }
    recent.push_back((ip, now));
    true
}

/// Un joueur tourné vers `yaw` (degrés, 0 = sud) fait-il face à ce qui se trouve dans la
/// direction `to` (écart en x et en z) ? Le demi-cercle devant lui compte.
fn facing(yaw: f32, to: (f32, f32)) -> bool {
    let (sin, cos) = yaw.to_radians().sin_cos();
    // (regard : x = -sin, z = cos ; un coup venu d'exactement au-dessus ou en dessous passe)
    -sin * to.0 + cos * to.1 > 0.0
}

/// Ce qui se trouve sous les pieds d'un joueur.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Footing {
    Air,
    Solid,
    Liquid,
    /// Chunk pas encore en mémoire : on ne sait pas (rien ne change pour la chute)
    Unknown,
}

/// Cause d'un dégât ou d'une mort.
#[derive(Clone, PartialEq, Debug)]
enum Cause {
    Fall,
    Void,
    /// Frappé par ce joueur (nom affiché)
    Player(String),
    Command,
    Plugin,
    /// Une créature (son nom pour le message : « une chèvre »)
    Mob(&'static str),
    /// Le ventre vide
    Hunger,
    /// Un effet qui tue (dégâts instantanés, flétrissement) : l'armure n'y fait rien
    Magic,
    /// En feu
    Fire,
    /// À court d'air sous l'eau
    Drown,
    /// Empoisonné (araignée venimeuse) : l'armure n'y fait rien, et il ne tue pas
    Poison,
    /// Un bloc : cactus, magma, buisson de baies, étouffement (voir `contact`)
    Block(contact::Hazard),
}

/// Données d'un lit pour le jeu : sa couleur (sans elle, il est dessiné rouge).
fn bed_tag(pos: (i32, i32, i32), colour: u8) -> crate::nbt::Tag {
    crate::nbt::Tag::compound(vec![
        ("id", crate::nbt::Tag::string("Bed")),
        ("x", crate::nbt::Tag::Int(pos.0)),
        ("y", crate::nbt::Tag::Int(pos.1)),
        ("z", crate::nbt::Tag::Int(pos.2)),
        ("color", crate::nbt::Tag::Byte(colour as i8)),
        ("isMovable", crate::nbt::Tag::Byte(1)),
    ])
}

/// Sens d'un lit, du pied vers l'oreiller, d'après sa propriété `direction` (numérotation du
/// jeu : 0 sud, 1 ouest, 2 nord, 3 est).
fn bed_step(direction: Option<Prop>) -> (i32, i32) {
    match direction {
        Some(Prop::Int(1)) => (-1, 0),
        Some(Prop::Int(2)) => (0, -1),
        Some(Prop::Int(3)) => (1, 0),
        _ => (0, 1),
    }
}

/// L'événement a-t-il été annulé par un écouteur ?
fn cancelled(out: &Option<Json>) -> bool {
    out.as_ref()
        .and_then(|v| v.get("cancelled"))
        .and_then(|c| c.as_bool())
        .unwrap_or(false)
}

/// Texte rendu par les écouteurs (sans caractères de contrôle, longueur bornée).
fn text_of(out: &Option<Json>, key: &str, max: usize) -> Option<String> {
    let s = out.as_ref()?.get(key)?.as_str()?;
    Some(s.chars().filter(|c| !c.is_control()).take(max).collect())
}

/// Hauteur des yeux au-dessus des pieds.
fn player_eye_height() -> f32 {
    crate::player::EYE_HEIGHT
}

/// Dégâts d'une chute de `distance` blocs : un demi-cœur par bloc au-delà de 3.
fn fall_damage(distance: f32) -> f32 {
    (distance - 3.0).ceil().max(0.0)
}

/// Chunk encodé (contenu, puis paquet compressé) par un fil d'encodage.
struct EncodedChunk {
    x: i32,
    z: i32,
    /// Version du chunk au moment de l'encodage (voir `World::chunk_version`)
    version: u64,
    packet: Vec<u8>,
}

struct ChunkJob {
    addr: SocketAddr,
    /// Identifiant du joueur : une nouvelle connexion depuis la même adresse ne reçoit pas
    /// les chunks encodés pour l'ancienne
    owner: i64,
    seq: u64,
    x: i32,
    z: i32,
    version: u64,
    view: crate::world::WorldView,
    exp: u8,
    features: crate::versions::Features,
    compression: bool,
}

/// Fils qui encodent et compressent les chunks à envoyer (le terrain y est aussi généré au
/// besoin), pour que la boucle du jeu n'ait plus qu'à les expédier.
struct ChunkPool {
    jobs: Sender<ChunkJob>,
    done: Receiver<(SocketAddr, i64, u64, EncodedChunk)>,
}

impl ChunkPool {
    /// Fils qui encodent et compressent les chunks à envoyer.
    fn new() -> ChunkPool {
        let (jobs, inbox) = mpsc::channel::<ChunkJob>();
        let (outbox, done) = mpsc::channel();
        let inbox = Arc::new(Mutex::new(inbox));
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .saturating_sub(1)
            .clamp(1, 4);
        for i in 0..threads {
            let (inbox, outbox): (
                Arc<Mutex<Receiver<ChunkJob>>>,
                Sender<(SocketAddr, i64, u64, EncodedChunk)>,
            ) = (inbox.clone(), outbox.clone());
            let _ = std::thread::Builder::new()
                .name(format!("chunks-{}", i))
                .spawn(move || {
                    crate::utils::lower_thread_priority();
                    loop {
                        let job = match inbox.lock().unwrap_or_else(|e| e.into_inner()).recv() {
                            Ok(j) => j,
                            Err(_) => return,
                        };
                        let payload = job.view.chunk_payload(job.x, job.z);
                        let pk = build_chunk(
                            job.exp,
                            job.view.dimension(),
                            job.x,
                            job.z,
                            payload,
                            job.features,
                        );
                        // Hors de la boucle du jeu : compression la plus forte (8 fois plus petit environ)
                        let packet = bedrock::encode_packet_with(
                            bedrock::ID_LEVEL_CHUNK,
                            &pk,
                            job.compression,
                            crate::utils::deflate::Level::Best,
                        );
                        if outbox
                            .send((
                                job.addr,
                                job.owner,
                                job.seq,
                                EncodedChunk {
                                    x: job.x,
                                    z: job.z,
                                    version: job.version,
                                    packet,
                                },
                            ))
                            .is_err()
                        {
                            return;
                        }
                    }
                });
        }
        ChunkPool { jobs, done }
    }
}

/// Paquet LevelChunk complet, selon ce que gère la version du joueur.
fn build_chunk(
    exp: u8,
    dimension: i32,
    x: i32,
    z: i32,
    payload: (u32, Vec<u8>),
    features: crate::versions::Features,
) -> Vec<u8> {
    if features.chunk_biome_update_flag && (exp == 1 || exp == 4) {
        // Expérience de mise au point : aucun sous-chunk, seulement les biomes et l'octet des
        // blocs de bordure
        let mut payload = Vec::new();
        for _ in 0..24 {
            payload.extend_from_slice(&[1, 2]);
        }
        payload.push(0);
        return bedrock::level_chunk_probe(x, z, 0, &payload, false);
    }
    let (sections, payload) = payload;
    if features.chunk_biome_update_flag {
        return bedrock::level_chunk_probe_in(dimension, x, z, sections, &payload, false);
    }
    bedrock::level_chunk_in(dimension, x, z, sections, &payload, features)
}

/// Paquets propres à Bedrock, que la version Java ne connaît pas.
fn bedrock_extra(id: u32) -> bool {
    bedrock::EXTRA_IDS.contains(&id)
}

impl Server {
    /// Ouvre le réseau, charge les données du jeu et le monde, puis les plugins.
    pub fn new(cfg: Config) -> std::io::Result<Server> {
        // Les joueurs entrent par NetherNet. Le transport de test (TCP, cette machine
        // seulement) ne s'ouvre que par programme, pour les tests de bout en bout.
        let rak = if cfg.test_transport {
            LocalServer::bind_local(cfg.max_players as usize + 32)?
        } else {
            LocalServer::off()
        };
        let link = proxied::open_link(&cfg);
        let first_id = first_entity_id(&cfg);
        crate::plugin::set_database_hosts(&cfg.plugin_database_hosts);
        crate::plugin::http::configure(cfg.plugin_http, &cfg.plugin_http_hosts);
        let plugins = PluginHost::new(
            Path::new(&cfg.plugins_dir),
            Path::new(&cfg.plugin_data_dir),
            cfg.plugin_sandbox,
            &cfg.plugin_trusted,
            cfg.plugin_memory_mb,
        );
        let (locate_tx, locate_rx) = std::sync::mpsc::channel();
        bedrock::COMPRESS.store(
            cfg.network_compression,
            std::sync::atomic::Ordering::Relaxed,
        );
        let main_realm = Path::new(&cfg.world_dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "world".to_string());
        let mut s = Server {
            motd: cfg.server_name.clone(),
            cfg,
            local: rak,
            link,
            arriving: HashSet::new(),
            clients: HashMap::new(),
            realm: main_realm.clone(),
            main_realm,
            realms: HashMap::new(),
            world_jobs: Vec::new(),
            deferred_loads: Vec::new(),
            homes: HashMap::new(),
            losses_told: 0,
            time_frozen: None,
            do_weather: true,
            plugins,
            tile_mirrors: HashMap::new(),
            block_updates: std::collections::BTreeMap::new(),
            crafting_vanilla: HashMap::new(),
            recipes_stamp: 0,
            tick: 0,
            running: true,
            next_id: first_id,
            npcs: HashMap::new(),
            mobs: HashMap::new(),
            mob_rng: mobs::mob_rng(),
            cut_ids: HashMap::new(),
            memory_cap: usize::MAX,
            memory_warned: 0,
            mobs_refused: false,
            // Dossier provisoire : le vrai est fixé à l'ouverture du monde (load_mobs)
            mob_store: mob_store::MobStore::new(std::path::PathBuf::from("world").join("entities")),
            mob_chunks: HashSet::new(),
            knots: HashMap::new(),
            spits: Vec::new(),
            mobs_dirty: false,
            ground: HashMap::new(),
            plugin_blocks: None,
            drops_refused: false,
            global_window: Instant::now(),
            global_bytes: 0,
            chunk_variant: 1, // la variante 0 a déjà été refusée par le jeu 1.26.65
            refused_extras: HashSet::new(),
            violation_reporters: HashMap::new(),
            captured: HashMap::new(),
            captured_ready: HashMap::new(),
            custom_blocks: Arc::new(Vec::new()),
            packs: Vec::new(),
            pack_batches: Arc::new(std::sync::OnceLock::new()),
            force_packs: false,
            refused_captured: HashSet::new(),
            last_save: Instant::now(),
            ops: OpList::default(),
            whitelist: NameList::default(),
            banned_players: Default::default(),
            banned_ips: Default::default(),
            bans_snap: Default::default(),
            cmd_origin: None,
            cmd_signer: None,
            cmd_output: None,
            fn_budget: None,
            quiet_feedback: false,
            groups: Default::default(),
            groups_snap: Default::default(),
            pvp_knock: None,
            hidden_from: HashMap::new(),
            vanished: HashSet::new(),
            time_base: 6000,
            add_player_refused: false,
            leaves: HashMap::new(),
            orbs: HashMap::new(),
            thorned: Vec::new(),
            bees_home: Vec::new(),
            spawn_rules: spawn_rules::SpawnRules::load(
                std::path::Path::new("spawn_rules"),
                std::path::Path::new("data"),
            )
            .map(std::sync::Arc::new),
            fangs: Vec::new(),
            vibrations: Vec::new(),
            kin: mobs::KinWorld::default(),
            heard_later: Vec::new(),
            weather: weather::Weather {
                sky: weather::Sky::Clear,
                until: 12_000,
            },
            bolts: Vec::new(),
            boats: HashMap::new(),
            boats_dirty: false,
            stands: HashMap::new(),
            paintings: HashMap::new(),
            fixtures_dirty: false,
            carts: HashMap::new(),
            carts_dirty: false,
            beacons: HashMap::new(),
            beacons_dirty: false,
            maps: HashMap::new(),
            zoom_offer: std::cell::Cell::new(None),
            map_locked: HashMap::new(),
            map_drawn: HashMap::new(),
            map_asks: HashMap::new(),
            map_images: HashMap::new(),
            maps_dirty: false,
            bundles: HashMap::new(),
            bundles_dirty: false,
            lodestones: HashMap::new(),
            lodestones_dirty: false,
            crafter_off: HashMap::new(),
            crafters_dirty: false,
            rockets: Vec::new(),
            lids: HashSet::new(),
            brushing: HashMap::new(),
            vaults: HashMap::new(),
            vaults_dirty: false,
            loot_chests: HashMap::new(),
            loot_chests_dirty: false,
            loot_waiting: Vec::new(),
            items_checked: false,
            vault_ejects: Vec::new(),
            hooks: HashMap::new(),
            pairs: HashMap::new(),
            menus: HashMap::new(),
            forms: HashMap::new(),
            form_seq: 0,
            frost: HashMap::new(),
            hurt_by: 0,
            hurt_kind: "",
            hurt_from: None,
            hurt_blocked: false,
            decaying: HashMap::new(),
            falling: HashSet::new(),
            fires: HashSet::new(),
            tnt: HashMap::new(),
            disabled: HashSet::new(),
            scan: scan::new_state(),
            textures: None,
            api_cache: HashMap::new(),
            plugin_updates: crate::plugin::updates::Updates::default(),
            updates_next: Some(Instant::now() + Duration::from_secs(5)),
            updates_reload: false,
            map_colours: Default::default(),
            map_colours_started: false,
            api_tokens: None,
            api_rx: None,
            api_addr: None,
            rcon_rx: None,
            rcon_addr: None,
            query_info: None,
            backup_running: Default::default(),
            backup_at: Instant::now(),
            shots: HashMap::new(),
            clouds: Vec::new(),
            trader_visit: None,
            booms: Vec::new(),
            bed_colors: HashMap::new(),
            move_actor_refused: false,
            equip_refused: false,
            animate_refused: false,
            player_list_refused: false,
            mob_snaps: std::cell::RefCell::new((0, Arc::new(Vec::new()))),
            last_summoned: None,
            tickets: HashMap::new(),
            plugin_skins_shown: false,
            plugin_skins_refused: false,
            releases: Vec::new(),
            open_doors: Vec::new(),
            saving: Arc::new(std::sync::Mutex::new(HashSet::new())),
            started: Instant::now(),
            world: crate::world::World::new(),
            spawn: (0, -60, 0),
            items_level: 1,
            data: None,
            blocks: None,
            liquids: None,
            redstone: None,
            pistons: HashMap::new(),
            tile_net_id: 1_000_000_000,
            composters: Vec::new(),
            packet_cache: HashMap::new(),
            outbox: HashMap::new(),
            cell_kinds: std::cell::RefCell::new(HashMap::new()),
            locate_tx,
            locate_rx,
            locate_busy: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            item_net_ids: true,
            experiment: 0,
            // Réglage retenu après essais avec le jeu 1.26.65 : l'expérience 0. Les listes
            // d'objets et de biomes doivent être envoyées, même vides ; sans elles le jeu gèle.
            // Une liste de biomes mal formée, ou une liste d'entités vide, le font décrocher.
            experiment_locked: true,
            start_failed: false,
            auth_keys: None,
            logins: LoginWorkers::start(),
            key_fetcher: None,
            last_key_error: String::new(),
            signaling: None,
            nether: None,
            slow: HashMap::new(),
            sent_stats: HashMap::new(),
            sent_since: Instant::now(),
            chunk_pool: ChunkPool::new(),
            join_waiting: HashMap::new(),
            join_recent: VecDeque::new(),
            join_refused_at: None,
            bot_sessions: HashMap::new(),
            perf: Perf {
                window: Instant::now(),
                ticks: 0,
                worst_late: Duration::from_millis(0),
                last: (20.0, Duration::from_millis(0)),
                traffic: Default::default(),
                rates: (0, 0, 0, 0),
                warned: None,
            },
        };
        s.start_auth();
        s.update_pong();
        Ok(s)
    }

    /// Charge les clés de vérification Xbox et lance leur mise à jour en tâche de fond.
    fn start_auth(&mut self) {
        if !self.cfg.xbox_auth {
            warn!("Authentification Xbox désactivée (xbox-auth=off) : les pseudos ne sont pas vérifiés");
            return;
        }
        if !self.cfg.auth_keys_file.is_empty() {
            match KeySet::load(Path::new(&self.cfg.auth_keys_file)) {
                Ok(k) => {
                    info!(
                        "Authentification Xbox : {} clé(s) lue(s) dans {}",
                        k.len(),
                        self.cfg.auth_keys_file
                    );
                    self.auth_keys = Some(Arc::new(k));
                }
                Err(e) => error!(
                    "Authentification Xbox : {} — aucun joueur ne pourra se connecter",
                    e
                ),
            }
            return;
        }
        let cache = Path::new("auth-keys.json");
        if let Ok(k) = KeySet::load(cache) {
            info!(
                "Authentification Xbox : {} clé(s) reprise(s) du cache",
                k.len()
            );
            self.auth_keys = Some(Arc::new(k));
        }
        self.key_fetcher = Some(KeyFetcher::spawn(
            self.cfg.game_version.clone(),
            cache.to_path_buf(),
        ));
    }

    /// Clés Xbox téléchargées en arrière-plan : à prendre si elles sont arrivées.
    fn poll_auth(&mut self) {
        let result = match &self.key_fetcher {
            Some(f) => f.poll(),
            None => return,
        };
        match result {
            Some(Ok(keys)) => {
                if self.auth_keys.is_none() || !self.last_key_error.is_empty() {
                    info!(
                        "Authentification Xbox prête : {} clé(s) de vérification",
                        keys.len()
                    );
                }
                self.last_key_error.clear();
                self.auth_keys = Some(Arc::new(keys));
            }
            Some(Err(e)) => {
                if e != self.last_key_error {
                    let effect = if self.auth_keys.is_some() {
                        "les clés en cache restent utilisées"
                    } else {
                        "les joueurs sont refusés en attendant"
                    };
                    warn!(
                        "Clés d'authentification Xbox indisponibles ({}) ; {}",
                        e, effect
                    );
                    self.last_key_error = e;
                }
            }
            None => {}
        }
    }

    /// Adresse du transport de test, s'il est ouvert (tests de bout en bout).
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.local.local_addr().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotConnected, "transport de test fermé")
        })
    }

    /// Adresse de la liaison avec le proxy, si elle est ouverte (`proxy.enabled`).
    pub fn link_addr(&self) -> Option<SocketAddr> {
        self.link.local_addr()
    }

    /// Pseudos des joueurs connectés.
    fn players(&self) -> Vec<String> {
        self.everyone()
            .into_iter()
            .filter_map(|(_, _, c)| c.name.clone())
            .collect()
    }

    /// Les pseudos que tout le monde a le droit de connaître : sans les joueurs qu'un plugin
    /// a rendus invisibles (`joueur:setVanished`), que `/list`, `/tell` et Query révélaient.
    fn listed_players(&self) -> Vec<String> {
        let mut names = self.players();
        names.retain(|n| !self.vanished.contains(&n.to_lowercase()));
        names
    }

    /// Ce joueur est-il invisible pour celui qui lance la commande ? Jamais pour la console,
    /// un opérateur, ou lui-même.
    fn unseen_by(&self, sender: Option<SocketAddr>, target: &SocketAddr) -> bool {
        let Some(sender) = sender.filter(|s| s != target) else {
            return false;
        };
        let hidden = self
            .clients
            .get(target)
            .and_then(|c| c.name.as_deref())
            .is_some_and(|n| self.vanished.contains(&n.to_lowercase()));
        hidden && !self.op_at(&sender)
    }

    /// Le joueur à cette adresse est-il opérateur ? (Cherché dans tous les mondes : une
    /// commande qui vise un joueur d'un autre monde s'exécute chez lui.)
    fn op_at(&self, addr: &SocketAddr) -> bool {
        self.everyone()
            .into_iter()
            .find(|(_, a, _)| *a == addr)
            .and_then(|(_, _, c)| c.name.as_deref())
            .is_some_and(|n| self.is_op(n))
    }

    /// Photo de l'état du serveur donnée aux plugins à chaque appel.
    fn info(&mut self) -> Info {
        let tiles = self.plugin_tiles();
        let games = self.plugin_games();
        let (mut players, mut positions, mut pdata) = (Vec::new(), Vec::new(), Vec::new());
        for (world, addr, c) in self.everyone() {
            if let Some(n) = &c.name {
                players.push(n.clone());
                positions.push(c.pos);
            }
            if let Some(d) = &c.data {
                pdata.push(PlayerSnap {
                    name: d.name.clone(),
                    display_name: d.display_name.clone(),
                    name_tag: d.name_tag.clone(),
                    health: d.health,
                    max_health: d.max_health,
                    food: d.food,
                    xp_level: d.xp_level,
                    xp_progress: d.xp_progress,
                    pos: c.pos,
                    first_played: d.first_played,
                    yaw: c.yaw,
                    pitch: c.pitch,
                    held: Some(c.inv.held())
                        .filter(|s| !s.is_empty())
                        .and_then(|s| self.data.as_ref().and_then(|g| g.item_by_id(s.id)))
                        .map(|i| i.name.clone())
                        .unwrap_or_default(),
                    held_label: crate::item::label::get(c.inv.held().label).unwrap_or_default(),
                    armor: std::array::from_fn(|i| {
                        Some(c.inv.armor.slots[i])
                            .filter(|s| !s.is_empty())
                            .and_then(|s| self.data.as_ref().and_then(|g| g.item_by_id(s.id)))
                            .map(|i| i.name.clone())
                            .unwrap_or_default()
                    }),
                    xuid: c.xuid.clone(),
                    address: addr.ip().to_string(),
                    hidden: c
                        .name
                        .as_ref()
                        .and_then(|n| self.hidden_from.get(&n.to_lowercase()))
                        .map(|set| set.iter().cloned().collect())
                        .unwrap_or_default(),
                    vanished: c
                        .name
                        .as_ref()
                        .is_some_and(|n| self.vanished.contains(&n.to_lowercase())),
                    immobile: c.immobile,
                    score_tag: c.score_tag.clone(),
                    riding: c.riding.is_some(),
                    flying: c.mode.is_spectator()
                        || (c.flying && (c.mode.may_fly() || c.allow_flight)),
                    allow_flight: c.allow_flight,
                    on_ground: c.grounded,
                    skin: c.own_skin.clone().map(crate::plugin::lua::SkinRef),
                    parts_ok: c
                        .plugin_skin
                        .as_ref()
                        .or(c.own_skin.as_ref())
                        .map(|s| s.takes_parts())
                        .unwrap_or(true),
                    op: self.is_op(&d.name),
                    gamemode: c.mode.save_id(),
                    perms: self.groups.effective(
                        &d.name,
                        Some(c.xuid.as_str()).filter(|x| !x.is_empty()),
                        &d.permissions,
                    ),
                    groups: self
                        .groups
                        .groups_of(&d.name, Some(c.xuid.as_str()).filter(|x| !x.is_empty())),
                    world: world.to_string(),
                    inv: Some(self.inv_snap(c)),
                });
            }
        }

        Info {
            motd: self.motd.clone(),
            players: Arc::new(players),
            positions: Arc::new(positions),
            pdata: Arc::new(pdata),
            perms: Arc::new(self.declared_permissions()),
            world: Some(self.main_view()),
            worlds: Arc::new(self.world_names()),
            others: self.other_views(),
            blocks: self.plugin_blocks.clone(),
            mobs: self.all_mob_snaps(),
            tiles,
            games,
            tile_edits: HashMap::new(),
            bans: self.bans_snap.clone(),
            groups: self.groups_snap.clone(),
        }
    }

    /// Charge les listes du serveur (opérateurs et liste blanche), rangées à côté de
    /// server.properties : elles valent pour tous les mondes.
    fn load_ops(&mut self) {
        let path = self.cfg.root.join("ops.txt");
        // Une version précédente rangeait ops.txt dans le dossier du monde : on le déplace
        let old = std::path::Path::new(&self.cfg.world_dir).join("ops.txt");
        if !path.exists() && old.exists() {
            match std::fs::rename(&old, &path).or_else(|_| std::fs::copy(&old, &path).map(|_| ())) {
                Ok(()) => info!(
                    "Liste des opérateurs déplacée de {} vers {}",
                    old.display(),
                    path.display()
                ),
                Err(e) => warn!(
                    "Liste des opérateurs non déplacée ({}) : {}",
                    old.display(),
                    e
                ),
            }
        }
        self.ops = OpList::load(&path);
        self.whitelist = NameList::load(&self.cfg.root.join("white-list.txt"));
        self.banned_players =
            crate::permission::bans::BanList::load(&self.cfg.root.join("banned-players.txt"));
        self.banned_ips =
            crate::permission::bans::BanList::load(&self.cfg.root.join("banned-ips.txt"));
        self.refresh_bans_snap();
        if !self.banned_players.is_empty() || !self.banned_ips.is_empty() {
            info!(
                "Bannissements : {} joueur(s), {} adresse(s) IP",
                self.banned_players.len(),
                self.banned_ips.len()
            );
        }
        if self.cfg.white_list {
            info!(
                "Liste blanche active : {} joueur(s) inscrit(s), plus {} opérateur(s)",
                self.whitelist.len(),
                self.ops.len()
            );
            if !self.cfg.xbox_auth {
                warn!("Liste blanche sans authentification Xbox (xbox-auth=off) : les pseudos ne sont pas vérifiés, n'importe qui peut prendre celui d'un joueur inscrit");
            }
        }
    }

    /// Ce joueur peut-il entrer ? Toujours si la liste blanche est éteinte ; sinon il faut
    /// y être inscrit ou être opérateur.
    fn is_whitelisted(&self, name: &str) -> bool {
        let xuid = self.verified_xuid(name);
        self.is_whitelisted_as(name, xuid.as_deref())
    }

    /// Comme [`Self::is_whitelisted`], pour un joueur dont on connaît le compte vérifié
    /// (`xuid`), même s'il n'est pas encore en jeu.
    fn is_whitelisted_as(&self, name: &str, xuid: Option<&str>) -> bool {
        !self.cfg.white_list
            || self.whitelist.allows(name, xuid)
            || self.ops.allows(name, xuid)
            || self.link.is_network_op(name)
    }

    /// Compte Xbox vérifié du joueur en jeu sous ce pseudo, dans n'importe quel monde (`None`
    /// s'il n'est pas en jeu ou si son compte n'a pas été vérifié). Les opérateurs, la liste
    /// blanche, les groupes et les bannissements suivent ce compte plutôt que le pseudo.
    pub(crate) fn verified_xuid(&self, name: &str) -> Option<String> {
        let found = |c: &Client| {
            c.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name.trim()))
        };
        self.clients
            .values()
            .find(|c| found(c))
            .or_else(|| {
                self.realms
                    .values()
                    .find_map(|r| r.clients.values().find(|c| found(c)))
            })
            .map(|c| c.xuid.clone())
            .filter(|x| !x.is_empty())
    }

    /// Un joueur au compte Xbox vérifié arrive : les listes où il est inscrit (opérateurs,
    /// liste blanche, groupes) suivent son pseudo actuel, et ses inscriptions par pseudo seul
    /// sont liées à son compte.
    fn remember_account(&mut self, name: &str, xuid: &str) {
        for (list, file) in [
            (&mut self.ops, "ops.txt"),
            (&mut self.whitelist, "white-list.txt"),
        ] {
            match list.remember(name, xuid) {
                Ok(Some(old)) => info!(
                    "{} : « {} » s'appelle maintenant « {} » (même compte Xbox), entrée mise à jour",
                    file, old, name
                ),
                Ok(None) => {}
                Err(e) => warn!("{} non enregistré : {}", file, e),
            }
        }
        if self.groups.remember(name, xuid) {
            self.refresh_groups_snap();
            if let Err(e) = self.groups.save() {
                warn!("permissions.yml non enregistré : {}", e);
            }
        }
    }

    /// Change la difficulté de tout le serveur : appliquée aussitôt, annoncée à tous les
    /// joueurs (dans tous les mondes) et enregistrée dans server.properties.
    fn set_difficulty(&mut self, d: Difficulty) {
        if self.cfg.difficulty == d {
            return;
        }
        self.cfg.difficulty = d;
        if let Err(e) = self.cfg.store("world.difficulty", d.name()) {
            warn!("Difficulté non enregistrée dans server.properties : {}", e);
        }
        self.broadcast_all(bedrock::ID_SET_DIFFICULTY, &bedrock::set_difficulty(d.id()));
        info!("Difficulté : {}", d.label());
    }

    /// Commande `whitelist` de la console.
    fn whitelist_command(&mut self, args: &[&str]) {
        match (args.first().copied().unwrap_or(""), args.get(1)) {
            (state @ ("on" | "off"), _) => {
                self.cfg.white_list = state == "on";
                if let Err(e) = self.cfg.store(
                    "players.white-list",
                    if self.cfg.white_list { "true" } else { "false" },
                ) {
                    warn!("Réglage non enregistré dans server.properties : {}", e);
                }
                info!(
                    "Liste blanche {}",
                    if self.cfg.white_list {
                        "activée : seuls les joueurs inscrits et les opérateurs peuvent entrer"
                    } else {
                        "désactivée : tout le monde peut entrer"
                    }
                );
                if self.cfg.white_list {
                    if !self.cfg.xbox_auth {
                        warn!("xbox-auth=off : les pseudos ne sont pas vérifiés, la liste blanche peut être contournée");
                    }
                    // Les joueurs déjà en jeu qui n'y figurent pas sont expulsés
                    let out: Vec<String> = self
                        .players()
                        .into_iter()
                        .filter(|n| !self.is_whitelisted(n))
                        .collect();
                    for name in out {
                        self.kick_player(&name, "Le serveur vient de passer en liste blanche.");
                    }
                }
            }
            (verb @ ("add" | "remove"), Some(name)) => {
                let xuid = self.verified_xuid(name);
                match self
                    .whitelist
                    .set_player(name, xuid.as_deref(), verb == "add")
                {
                    Ok(true) => {
                        info!(
                            "{} {} la liste blanche",
                            name,
                            if verb == "add" {
                                "ajouté à"
                            } else {
                                "retiré de"
                            }
                        );
                        if verb == "remove" && !self.is_whitelisted(name) {
                            self.kick_player(name, "Vous avez été retiré de la liste blanche.");
                        }
                    }
                    Ok(false) => info!(
                        "{} {} la liste blanche",
                        name,
                        if verb == "add" {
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
                    "Liste blanche {} — {} joueur(s) : {}",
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
                self.whitelist.reload();
                info!("Liste blanche relue : {} joueur(s)", self.whitelist.len());
            }
            _ => {
                info!("Usage : whitelist on | off | add <joueur> | remove <joueur> | list | reload")
            }
        }
    }

    /// Opérateur ici : inscrit dans ops.txt, ou opérateur du réseau (ops.txt du proxy, pour
    /// un joueur arrivé par le proxy).
    /// Un pseudo inscrit dans ops.txt mais lié à un autre compte Xbox ne compte pas : c'est
    /// quelqu'un qui a pris l'ancien pseudo d'un opérateur.
    pub(crate) fn is_op(&self, name: &str) -> bool {
        let xuid = self.verified_xuid(name);
        self.ops.allows(name, xuid.as_deref()) || self.link.is_network_op(name)
    }

    /// Le proxy a changé le rang d'opérateur du réseau d'un joueur : ses capacités et ses
    /// commandes suivent tout de suite, et il est prévenu.
    fn apply_network_ops(&mut self) {
        for (addr, op) in self.link.take_op_changes() {
            let Some(name) = self.clients.get(&addr).and_then(|c| c.name.clone()) else {
                continue;
            };
            if op {
                info!("{} est maintenant opérateur du réseau (proxy)", name);
            } else {
                info!("{} n'est plus opérateur du réseau (proxy)", name);
            }
            if !self.clients.get(&addr).is_some_and(|c| c.joined) {
                continue;
            }
            self.send_abilities(&addr);
            self.send_commands(&addr);
            // (rien à dire s'il reste opérateur par l'ops.txt de ce serveur)
            let xuid = self.verified_xuid(&name);
            if !self.ops.allows(&name, xuid.as_deref()) {
                let text = self.t(&addr, if op { "op.granted" } else { "op.revoked" }, &[]);
                self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            }
        }
    }

    /// Donne ou retire le rang d'opérateur, et l'enregistre.
    fn set_op(&mut self, name: &str, op: bool) {
        // (joueur en jeu au compte vérifié : l'entrée est liée à son compte)
        let xuid = self.verified_xuid(name);
        match self.ops.set_player(name, xuid.as_deref(), op) {
            Ok(true) => {
                info!(
                    "{} {} opérateur",
                    name,
                    if op { "est maintenant" } else { "n'est plus" }
                );
                // Ses droits et ses commandes changent tout de suite : le jeu reçoit ses
                // nouvelles capacités (le « / » du chat) et la nouvelle liste de commandes
                if let Some(addr) = self.addr_of(name) {
                    self.send_abilities(&addr);
                    self.send_commands(&addr);
                    // Le joueur concerné est prévenu, dans sa langue
                    let text = self.t(&addr, if op { "op.granted" } else { "op.revoked" }, &[]);
                    self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
            }
            // Rien n'a changé : on le dit, sinon la commande semble sans effet
            Ok(false) => info!(
                "{} {}",
                name,
                if op {
                    "est déjà opérateur"
                } else {
                    "n'est pas opérateur"
                }
            ),
            Err(e) => warn!("Liste des opérateurs non enregistrée : {}", e),
        }
    }

    /// Heure en secondes depuis 1970.
    fn now_unix() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Adresse réseau du joueur qui porte ce pseudo.
    fn addr_of(&self, name: &str) -> Option<SocketAddr> {
        // (sans tenir compte des majuscules : « op steve » vise aussi Steve)
        self.clients
            .iter()
            .find(|(_, c)| {
                c.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
            .map(|(a, _)| *a)
    }

    /// Charge le joueur et le place où il apparaîtra : là où il s'était arrêté, ou au point
    /// d'apparition. Rend la position et le regard (lacet, tangage).
    fn place_for_spawn(&mut self, addr: &SocketAddr) -> ((f32, f32, f32), f32, f32) {
        // Le joueur est chargé dès maintenant : il apparaît directement là où il
        // s'était arrêté, sans qu'il faille le déplacer après coup
        self.load_player(addr);
        let spawn = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .filter(|d| d.has_pos && d.pos.0.abs() < 3.0e7 && d.pos.2.abs() < 3.0e7)
            // Hauteur exacte, même dans un trou creusé sous le niveau du sol
            .map(|d| (d.pos.0, d.pos.1.clamp(-64.0 + 1.62, 400.0), d.pos.2))
            // Un peu enfoncé (parti en selle, bloc posé depuis) : il remonte jusqu'à
            // 8 blocs pour trouver de la place, au même endroit
            .and_then(|p| {
                let (x, z) = (p.0.floor() as i32, p.2.floor() as i32);
                let feet = (p.1 - 1.62 + 0.01).floor() as i32;
                (0..=8)
                    .map(|up| feet + up)
                    .find(|&y| {
                        !self.blocks_movement(self.world.get(x, y, z))
                            && !self.blocks_movement(self.world.get(x, y + 1, z))
                    })
                    .map(|y| {
                        if y == feet {
                            p
                        } else {
                            (p.0, y as f32 + 1.62, p.2)
                        }
                    })
            })
            // Position enregistrée dans un autre monde (ou bouchée depuis) : un joueur
            // n'apparaît jamais coincé dans la roche
            ;
        // Première visite : autour du point d'apparition (règle spawnRadius)
        let first = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| !d.has_pos)
            .unwrap_or(true);
        let mode = self
            .clients
            .get(addr)
            .map(|c| c.mode)
            .unwrap_or(GameMode::Survival);
        let spawn = match spawn {
            Some(p) => p,
            None if first => self.spread_spawn(mode),
            None => self.spawn_point(),
        };
        // Il regarde aussi dans la direction où il regardait en partant
        let (yaw, pitch) = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| d.rotation)
            .unwrap_or((0.0, 0.0));
        if let Some(c) = self.clients.get_mut(addr) {
            c.pos = spawn;
            c.yaw = yaw;
            c.head_yaw = yaw;
            c.pitch = pitch;
        }
        (spawn, yaw, pitch)
    }

    /// Chargement d'un joueur à son entrée (ou initialisation à sa première visite).
    /// Renvoie vrai s'il vient pour la première fois.
    fn load_player(&mut self, addr: &SocketAddr) -> bool {
        let (name, xuid) = match self.clients.get(addr) {
            Some(c) if c.data.is_none() => match &c.name {
                // (`xuid` n'est rempli que pour un compte Xbox vérifié : le fichier d'un
                // joueur non vérifié reste rangé à son pseudo)
                Some(n) => (n.clone(), c.xuid.clone()),
                None => return false,
            },
            _ => return false,
        };
        // Les données d'un joueur appartiennent au serveur, pas à un monde : elles sont rangées
        // dans `players/`, à côté de server.properties (comme ops.txt et la liste blanche).
        let dir = self.cfg.root.clone();
        let old_dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let now = Self::now_unix();
        // Sa dernière sauvegarde (départ juste avant) peut être encore en cours d'écriture :
        // on l'attend, pour ne pas relire un fichier dépassé
        // (seulement si c'est bien la sienne qui attend : patienter derrière la sauvegarde
        // périodique de tous les joueurs figeait le serveur une demi-seconde à chaque arrivée)
        let mine = self
            .saving
            .lock()
            .map(|s| s.contains(&name.to_lowercase()))
            .unwrap_or(true);
        if mine && crate::background::DISK.pending() > 0 {
            let _t = timings::scope("Connexion — attente d'une sauvegarde en cours");
            crate::background::DISK.flush(Duration::from_secs(5));
        }
        let mut moved = false;
        let found = match PlayerData::load_for(&dir, &name, &xuid) {
            // Rien ici : peut-être un fichier d'avant, rangé dans le dossier du monde
            Ok(None) if old_dir != dir => {
                let old = PlayerData::load(&old_dir, &name).map(|found| {
                    found.map(|mut d| {
                        d.xuid = xuid.clone();
                        d
                    })
                });
                moved = matches!(old, Ok(Some(_)));
                old
            }
            other => other,
        };
        let (mut data, fresh) = match found {
            Ok(Some(d)) => {
                if moved {
                    // Repris de l'ancien emplacement : réenregistré au nouveau, l'ancien est retiré
                    match d.save(&dir) {
                        Ok(()) => {
                            let old = PlayerData::path(&old_dir, &name);
                            let _ = std::fs::remove_file(&old);
                            let _ = std::fs::remove_file(old.with_extension("nbt"));
                            let _ = std::fs::remove_file(old.with_extension("txt"));
                            // Le dossier disparaît s'il est vide (sans effet sinon)
                            let _ = std::fs::remove_dir(old_dir.join("players"));
                            info!(
                                "Données de {} déplacées du dossier du monde vers players/",
                                name
                            );
                        }
                        Err(e) => warn!(
                            "Données de {} : déplacement vers players/ impossible ({})",
                            name, e
                        ),
                    }
                }
                (d, false)
            }
            Ok(None) => (PlayerData::new(&name, now), true),
            Err(e) => {
                warn!(
                    "Données de {} illisibles ({}) : le joueur repart de zéro",
                    name, e
                );
                (PlayerData::new(&name, now), true)
            }
        };
        data.name = name.clone();
        data.xuid = xuid;
        data.last_played = now;
        // Parti mort (fichier d'une version précédente, ou arrêt brutal) : il revient en pleine santé
        if data.is_dead() {
            data.health = data.max_health;
        }
        // Le joueur retrouve le mode de jeu qu'il avait en partant
        let saved_mode = data.game_type;
        // Inventaire : les objets sont retrouvés par leur nom
        let items: Vec<(String, usize, inventory::ItemStack)> = data
            .items
            .iter()
            .filter_map(|(container, slot, item, count)| {
                let id = self.item_id(item)?;
                // Variante et usure enregistrées avec l'objet
                let (meta, damage, ench) = data
                    .kinds
                    .iter()
                    .find(|k| k.0 == *container && k.1 == *slot)
                    .map(|k| (k.2, k.3, k.4))
                    .unwrap_or((0, 0, 0));
                // … et son nom, s'il en porte un
                let label = data
                    .labels
                    .iter()
                    .find(|l| l.0 == *container && l.1 == *slot)
                    .map(|l| crate::item::label::intern(&l.2, &l.3))
                    .unwrap_or(0);
                Some((
                    container.clone(),
                    *slot as usize,
                    inventory::ItemStack {
                        id,
                        count: *count,
                        net_id: 0,
                        meta,
                        damage,
                        ench: crate::item::Ench(ench),
                        label,
                    },
                ))
            })
            .collect();
        if let Some(c) = self.clients.get_mut(addr) {
            for (container, slot, stack) in items {
                // Sac et barre à leur place, armure et seconde main sur le joueur
                match container.as_str() {
                    "main" => c.inv.restore_kind(slot, stack),
                    other => c.inv.restore_worn_kind(other, slot, stack),
                }
                c.inv_touched = true;
            }
            if let (Some(mode), false) = (saved_mode, fresh) {
                c.mode = GameMode::from_save_id(mode);
            }
            c.data = Some(data);
            c.first_visit = fresh;
        }
        // Son monde : celui où il s'était arrêté s'il est ouvert, sinon le monde principal
        // (à son point d'apparition : sa position enregistrée était celle d'un autre monde)
        let saved = self
            .clients
            .get(addr)
            .and_then(|c| c.data.as_ref())
            .map(|d| d.world.clone())
            .unwrap_or_default();
        // Réglage `join-at-spawn` (lobby) : chaque connexion arrive au point d'apparition du
        // monde principal, quel que soit l'endroit où le joueur s'était arrêté
        if self.cfg.join_at_spawn {
            if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.has_pos = false;
            }
            return fresh;
        }
        if !fresh && !saved.is_empty() && saved != self.realm {
            if self.world_names().contains(&saved) {
                if let Some(c) = self.clients.remove(addr) {
                    self.homes.insert(*addr, saved.clone());
                    self.enter(&saved);
                    self.clients.insert(*addr, c);
                }
            } else if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.has_pos = false;
            }
        }
        fresh
    }

    /// État à jour d'un joueur, prêt à être enregistré.
    fn snapshot_player(&self, c: &Client) -> Option<PlayerData> {
        let mut d = c.data.clone()?;
        d.selected = c.inv.selected.min(8);
        // Les effets en cours partent avec lui, pour le temps qu'il leur reste (la mort les efface)
        d.effects = if c.dead.is_some() {
            Vec::new()
        } else {
            c.effects
                .iter()
                .filter(|e| e.2 > self.tick)
                .flat_map(|e| [e.0, e.1, (e.2 - self.tick).min(i32::MAX as u64) as i32])
                .chain(c.returning.iter().copied())
                .collect()
        };
        if c.joined && c.dead.is_some() {
            // Parti pendant l'écran de mort : il revient au point de réapparition, en pleine santé
            d.pos = self.spawn_point();
            d.health = d.max_health;
            d.has_pos = true;
        } else if c.joined {
            d.pos = c.pos;
            // En selle, la position donnée par son jeu est sous la monture (dans le sol) : il
            // est enregistré debout à la place de sa monture
            if let Some(m) = c.riding.and_then(|id| self.mobs.get(&id)) {
                d.pos = (m.pos.0, m.pos.1 + player_eye_height(), m.pos.2);
            }
            d.rotation = (c.yaw.rem_euclid(360.0), c.pitch.clamp(-90.0, 90.0));
            d.has_pos = true;
        }
        d.last_played = Self::now_unix();
        d.game_type = Some(c.mode.save_id());
        // Dossier du monde, comme PocketMine le note
        d.world = std::path::Path::new(&self.cfg.world_dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        d.items.clear();
        d.kinds.clear();
        d.labels.clear();
        let name_of = |id: i16| {
            self.data
                .as_ref()
                .and_then(|g| g.item_by_id(id))
                .map(|i| i.name.clone())
        };
        let groups: [(&str, &[inventory::ItemStack]); 4] = [
            ("main", &c.inv.main.slots),
            ("armor", &c.inv.armor.slots),
            ("offhand", &c.inv.offhand.slots),
            ("ender", &c.inv.ender),
        ];
        for (container, slots) in groups {
            for (i, s) in slots.iter().enumerate() {
                if !s.is_empty() {
                    if let Some(item) = name_of(s.id) {
                        d.items
                            .push((container.to_string(), i as u8, item, s.count));
                        if s.meta != 0 || s.damage != 0 || !s.ench.is_empty() {
                            d.kinds.push((
                                container.to_string(),
                                i as u8,
                                s.meta,
                                s.damage,
                                s.ench.0,
                            ));
                        }
                        if let Some((name, lore)) = crate::item::label::get(s.label) {
                            d.labels.push((container.to_string(), i as u8, name, lore));
                        }
                    }
                }
            }
        }
        Some(d)
    }

    /// Sauvegarde d'un joueur : l'état est relevé ici, l'écriture se fait sur le fil des écritures.
    fn store_player(&self, c: &Client) {
        if let Some(d) = self.snapshot_player(c) {
            let root = self.cfg.root.clone();
            // Noté « en cours d'écriture » jusqu'à la fin : s'il revient entre-temps, son
            // chargement attendra ce fichier
            let key = d.name.to_lowercase();
            let saving = self.saving.clone();
            if let Ok(mut s) = saving.lock() {
                s.insert(key.clone());
            }
            crate::background::DISK.run(move || {
                if let Err(e) = d.save(&root) {
                    warn!("Sauvegarde de {} impossible : {}", d.name, e);
                }
                if let Ok(mut s) = saving.lock() {
                    s.remove(&key);
                }
            });
        }
    }

    /// Sauvegarde de tous les joueurs en jeu (les plugins sont prévenus par l'événement « save »).
    fn save_players(&mut self) {
        let names: Vec<String> = self
            .clients
            .values()
            .filter(|c| c.joined && c.data.is_some())
            .filter_map(|c| c.name.clone())
            .collect();
        for name in names {
            self.emit("save", &[LVal::Player(name.clone())]);
            if let Some(c) = self.addr_of(&name).and_then(|a| self.clients.get(&a)) {
                self.store_player(c);
            }
        }
    }

    /// Envoie au joueur sa vie, sa faim et son expérience.
    fn sync_attributes(&mut self, addr: &SocketAddr) {
        self.send_attributes(addr, false);
    }

    /// Tous les attributs (vitesses comprises) : seulement à l'arrivée et à la réapparition,
    /// sinon le sprint en cours serait annulé.
    fn send_attributes(&mut self, addr: &SocketAddr, full: bool) {
        let packet = match self.clients.get(addr) {
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL => match &c.data {
                Some(d) if full => bedrock::update_attributes_with(
                    c.id as u64,
                    d.health,
                    d.max_health,
                    d.food,
                    d.xp_level,
                    d.xp_progress,
                ),
                Some(d) => bedrock::update_vitals(
                    c.id as u64,
                    d.health,
                    d.max_health,
                    d.food,
                    d.xp_level,
                    d.xp_progress,
                ),
                None => return,
            },
            _ => return,
        };
        if !self.refused_extras.contains(&bedrock::ID_UPDATE_ATTRIBUTES) {
            self.send(addr, bedrock::ID_UPDATE_ATTRIBUTES, &packet);
        }
    }

    /// Déplace un joueur (plugin, ou retour à sa dernière position).
    fn teleport(&mut self, addr: &SocketAddr, pos: (f32, f32, f32)) {
        if !(pos.0.is_finite() && pos.1.is_finite() && pos.2.is_finite())
            || pos.0.abs() > 3.0e7
            || pos.2.abs() > 3.0e7
        {
            return;
        }
        let pos = (pos.0, pos.1.clamp(-64.0, 400.0), pos.2);
        let packet = match self.clients.get_mut(addr) {
            Some(c) => {
                c.pos = pos;
                // (le prochain PlayerMoveEvent part d'ici, pas d'avant la téléportation)
                c.event_pos = Some((pos.0, pos.1 - EYE, pos.2));
                c.fall_peak = None;
                // Les autres joueurs le voient à sa nouvelle place, même s'il ne bouge plus
                c.moved_tick = self.tick + 1;
                // Le terrain de sa nouvelle place part tout de suite, sans attendre qu'il bouge
                Self::recenter_chunks(c, pos);
                bedrock::teleport_player(c.protocol, c.id, pos, c.pitch, c.yaw, c.head_yaw)
            }
            None => return,
        };
        self.send(addr, bedrock::ID_MOVE_PLAYER, &packet);
    }

    /// Le joueur a changé de chunk (en marchant, ou téléporté) : les chunks de sa nouvelle zone
    /// partent, ceux qui en sortent sont oubliés.
    fn recenter_chunks(c: &mut Client, pos: (f32, f32, f32)) {
        let center = ((pos.0.floor() as i32) >> 4, (pos.2.floor() as i32) >> 4);
        if c.chunks_sent && center != c.center {
            c.center = center;
            // Le jeu oublie les chunks qui sortent de sa zone : le serveur aussi, pour
            // les renvoyer si le joueur revient. (La zone annoncée au jeu dépasse d'un
            // chunk celle-ci : il ne jette jamais un chunk que le serveur croit chargé.)
            let r = c.radius;
            c.loaded.retain(|(x, z)| {
                (x - center.0) * (x - center.0) + (z - center.1) * (z - center.1) <= r * r
            });
            let loaded = &c.loaded;
            c.delivered.retain(|xz| loaded.contains(xz));
            let wanted = Self::chunks_around(center, c.radius);
            c.queue = wanted
                .into_iter()
                .filter(|xz| !c.loaded.contains(xz))
                .collect();
        }
    }

    /// Chunks d'un disque de rayon donné, du centre vers l'extérieur.
    fn chunks_around(center: (i32, i32), radius: i32) -> Vec<(i32, i32)> {
        let mut coords = Vec::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx * dx + dz * dz <= radius * radius {
                    coords.push((dx * dx + dz * dz, center.0 + dx, center.1 + dz));
                }
            }
        }
        coords.sort();
        coords.into_iter().map(|(_, x, z)| (x, z)).collect()
    }

    /// Le joueur annonce une nouvelle position. Une position invalide (plus de `MAX_STEP`
    /// blocs d'un coup) est refusée et le joueur est replacé ; sinon le terrain manquant est
    /// préparé.
    fn on_move(&mut self, addr: &SocketAddr, input: bedrock::Input) {
        // Mort : il attend sur l'écran de mort, ses mouvements sont ignorés
        if self
            .clients
            .get(addr)
            .map(|c| c.dead.is_some())
            .unwrap_or(true)
        {
            return;
        }
        let footing = self.footing(input.pos);
        // Une chute qui traverse de l'eau s'arrête là, même si l'eau est restée entre deux
        // mouvements ou n'était qu'au niveau du corps (voir `fall_meets_water`)
        let wet = self
            .clients
            .get(addr)
            .and_then(|c| c.fall_peak.map(|_| c.pos.1))
            .map(|from| self.fall_meets_water(from, input.pos))
            .unwrap_or(false);
        let mut fall: Option<Cause> = None;
        let mut fall_amount = 0.0;
        let mut landed: Option<(f32, (f32, f32, f32))> = None;
        // En élytres : le jeu plane et pique bien plus vite qu'il ne court ; au sol ou dans
        // l'eau, le vol cesse
        let gliding = self.clients.get(addr).map(|c| c.gliding).unwrap_or(false);
        if gliding && matches!(footing, Footing::Liquid | Footing::Solid) {
            self.stop_gliding(addr);
        }
        let gliding = gliding && !matches!(footing, Footing::Liquid | Footing::Solid);
        // En selle : la vitesse est celle de la monture, et pas de chute
        let riding = self
            .clients
            .get(addr)
            .map(|c| c.riding.is_some())
            .unwrap_or(false);
        let check = self.cfg.movement_check && !riding;
        // Le déplacement sera diffusé au prochain tick
        let tick = self.tick + 1;
        let mut correction = None;
        match self.clients.get_mut(addr) {
            Some(c) => {
                // Tourner la tête sans avancer se voit aussi chez les autres joueurs
                let turn =
                    |a: f32, b: f32| ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs() >= 1.0;
                if turn(input.pitch, c.shown_look.0)
                    || turn(input.yaw, c.shown_look.1)
                    || turn(input.head_yaw, c.shown_look.2)
                {
                    c.shown_look = (input.pitch, input.yaw, input.head_yaw);
                    c.moved_tick = tick;
                }
                c.pitch = input.pitch;
                c.yaw = input.yaw;
                c.head_yaw = input.head_yaw;
                let pos = input.pos;
                let (dx, dy, dz) = (pos.0 - c.pos.0, pos.1 - c.pos.1, pos.2 - c.pos.2);
                let horizontal = (dx * dx + dz * dz).sqrt();
                c.vel = (dx, dy, dz);
                if gliding {
                    c.fall_peak = None;
                }
                if check && c.chunks_sent && (horizontal > MAX_STEP || dy.abs() > MAX_STEP_VERTICAL)
                {
                    c.corrections += 1;
                    if c.corrections == 1 || c.corrections % 200 == 0 {
                        warn!(
                            "{} : déplacement invalide ({:.1} blocs d'un coup, {} fois) — joueur replacé",
                            c.name.as_deref().unwrap_or("?"),
                            horizontal.max(dy.abs()),
                            c.corrections,
                        );
                    }
                    correction = Some(bedrock::teleport_player(
                        c.protocol, c.id, c.pos, c.pitch, c.yaw, c.head_yaw,
                    ));
                }
                if correction.is_none() {
                    if horizontal > 0.0 || dy != 0.0 {
                        c.moved_tick = tick;
                    }
                    // Chute : hauteur la plus haute en l'air, dégâts à l'arrivée au sol
                    let feet = pos.1 - player_eye_height();
                    if feet < -128.0 {
                        fall = Some(Cause::Void);
                    } else if footing == Footing::Unknown {
                        // (terrain pas encore là : la chute en cours reste en suspens)
                    } else if !c.mode.takes_damage()
                        || footing == Footing::Liquid
                        || wet
                        || riding
                        || gliding
                        || (c.allow_flight && c.flying)
                    {
                        c.fall_peak = None;
                    } else if footing == Footing::Air {
                        // Départ d'un saut : il fatigue (davantage en courant)
                        if c.fall_peak.is_none() && dy > 0.0 {
                            c.exhaustion += if c.sprinting { 0.2 } else { 0.05 };
                        }
                        c.fall_peak = Some(c.fall_peak.map(|p| p.max(feet)).unwrap_or(feet));
                    } else if let Some(peak) = c.fall_peak.take() {
                        landed = Some((peak - feet, (pos.0, feet, pos.2)));
                        let damage = fall_damage(peak - feet);
                        if damage > 0.0 {
                            fall = Some(Cause::Fall);
                            fall_amount = damage;
                        }
                    }
                    // Courir et nager fatiguent (marcher, non) ; un joueur couché ne bouge pas
                    if c.mode.takes_damage() && horizontal < MAX_STEP {
                        c.exhaustion += horizontal
                            * if footing == Footing::Liquid {
                                0.01
                            } else if c.sprinting {
                                0.1
                            } else {
                                0.0
                            };
                    }
                    c.pos = pos;
                    // (en chute dès qu'il est sous le sommet de son saut, comme le juge le jeu :
                    // un seuil sur le dernier mouvement ratait des coups critiques)
                    c.grounded = footing != Footing::Air;
                    c.falling = footing == Footing::Air
                        && (dy < 0.0 || c.fall_peak.map(|p| feet < p - 0.001).unwrap_or(false));
                    Self::recenter_chunks(c, pos);
                }
            }
            None => return,
        }
        if let Some(packet) = correction {
            self.send(addr, bedrock::ID_MOVE_PLAYER, &packet);
        }
        if riding {
            self.follow_rider(addr);
        }
        // Sur la pointe d'une stalagmite : deux fois plus mal, et dès la moindre chute
        if let Some((distance, feet)) = landed {
            if self.on_stalagmite(feet) {
                let damage = fall_damage(distance + 2.5) * 2.0;
                if damage > 0.0 {
                    fall = Some(Cause::Block(contact::Hazard::Stalagmite));
                    fall_amount = damage;
                }
            }
        }
        if let Some(cause) = fall {
            // (une chute qui fait mal s'entend : les wardens l'entendent)
            self.vibrate(addr, 35);
            self.hurt(addr, fall_amount, cause);
        }
    }

    /// Ordre d'un plugin à ses PNJ. Un PNJ appartient au plugin qui l'a créé : les autres
    /// ne peuvent ni le déplacer ni le retirer.
    fn npc_order(&mut self, owner: String, order: NpcOrder) {
        const MAX_NPCS: usize = 512;
        let mine = |n: &Npc| n.owner == owner;
        match order {
            NpcOrder::Spawn(name, x, y, z) => {
                let key = name.to_lowercase();
                if let Some(n) = self.npcs.get(&key) {
                    if !mine(n) {
                        warn!(
                            "[{}] le PNJ « {} » appartient déjà au plugin {}",
                            owner, name, n.owner
                        );
                        return;
                    }
                }
                if !self.npcs.contains_key(&key) && self.npcs.len() >= MAX_NPCS {
                    warn!("[{}] trop de PNJ ({} au plus)", owner, MAX_NPCS);
                    return;
                }
                // Un PNJ replacé change d'identifiant : les joueurs le voient réapparaître
                let id = self.next_id;
                self.next_id += 1;
                self.npcs.insert(
                    key,
                    Npc {
                        id,
                        owner,
                        name,
                        pos: (x, y, z),
                        velocity: (0.0, 0.0),
                        fall: 0.0,
                        yaw: 0.0,
                        pitch: 0.0,
                        moved_tick: self.tick,
                        skin: None,
                    },
                );
            }
            NpcOrder::Walk(name, vx, vz) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.velocity = (vx / 20.0, vz / 20.0);
                    if vx != 0.0 || vz != 0.0 {
                        n.yaw = (-vx).atan2(vz).to_degrees();
                    }
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Teleport(name, x, y, z) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.pos = (x, y, z);
                    n.fall = 0.0;
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Look(name, yaw, pitch) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.yaw = yaw;
                    n.pitch = pitch;
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Remove(name) => {
                let key = name.to_lowercase();
                if self.npcs.get(&key).map(mine).unwrap_or(false) {
                    self.npcs.remove(&key);
                }
            }
            NpcOrder::RemoveAll => self.npcs.retain(|_, n| n.owner != owner),
        }
    }

    /// Peut-on traverser ce bloc à pied (air, eau, herbes, fleurs…) ?
    fn npc_passable(&self, state: u32) -> bool {
        // (le feu ne porte rien : une créature le traverse, elle ne monte pas dessus)
        self.replaceable(state)
            || self
                .data
                .as_ref()
                .and_then(|d| d.block_name(state))
                .map(|n| washed_away(n) || n == "minecraft:fire" || n == "minecraft:soul_fire")
                .unwrap_or(false)
    }

    /// Fait avancer les PNJ qui marchent : ils montent les marches d'un bloc, tombent dans
    /// les trous et s'arrêtent devant un mur.
    fn move_npcs(&mut self) {
        let keys: Vec<String> = self.npcs.keys().cloned().collect();
        for key in keys {
            let n = match self.npcs.get(&key) {
                Some(n) => n.clone(),
                None => continue,
            };
            let (mut x, mut y, mut z) = n.pos;
            let mut fall = n.fall;
            // Jamais de génération de terrain dans le tick : le chunk où il se trouve et celui
            // où il va sont demandés aux fils de génération, et le PNJ attend qu'ils soient prêts
            let ahead = (x + n.velocity.0 * 60.0, z + n.velocity.1 * 60.0);
            let here = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
            let next = (
                ((x + n.velocity.0).floor() as i32) >> 4,
                ((z + n.velocity.1).floor() as i32) >> 4,
            );
            let far = ((ahead.0.floor() as i32) >> 4, (ahead.1.floor() as i32) >> 4);
            for (cx, cz) in [here, next, far] {
                self.world.prepare(cx, cz);
            }
            if !self.world.is_ready(here.0, here.1) || !self.world.is_ready(next.0, next.1) {
                continue;
            }
            let free = |s: &Self, x: f32, y: f32, z: f32| {
                let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                s.npc_passable(s.world.get(bx, by, bz))
                    && s.npc_passable(s.world.get(bx, by + 1, bz))
            };
            let mut moved = false;
            if n.velocity != (0.0, 0.0) {
                let (nx, nz) = (x + n.velocity.0, z + n.velocity.1);
                if free(self, nx, y, nz) {
                    x = nx;
                    z = nz;
                    moved = true;
                } else if fall == 0.0 && free(self, nx, y.floor() + 1.0, nz) {
                    // Marche d'un bloc
                    x = nx;
                    z = nz;
                    y = y.floor() + 1.0;
                    moved = true;
                }
            }
            // Chute : le sol est-il sous les pieds ?
            let below = self.world.get(
                x.floor() as i32,
                (y - 0.01).floor() as i32,
                z.floor() as i32,
            );
            if self.npc_passable(below) && y > -64.0 {
                fall = (fall + 0.08).min(3.0);
                let mut ny = y - fall;
                // Atterrit sur le premier bloc solide rencontré
                let mut by = (y - 0.01).floor() as i32;
                while by as f32 >= ny.floor() {
                    if !self.npc_passable(self.world.get(x.floor() as i32, by, z.floor() as i32)) {
                        ny = (by + 1) as f32;
                        fall = 0.0;
                        break;
                    }
                    by -= 1;
                }
                y = ny.max(-64.0);
                moved = true;
            } else {
                fall = 0.0;
                // Coincé dans un bloc (posé sur lui, terrain qui change) : remonte
                if !self.npc_passable(self.world.get(
                    x.floor() as i32,
                    y.floor() as i32,
                    z.floor() as i32,
                )) {
                    y = y.floor() + 1.0;
                    moved = true;
                }
            }
            if let Some(m) = self.npcs.get_mut(&key) {
                m.pos = (x, y, z);
                m.fall = fall;
                if moved {
                    m.moved_tick = self.tick;
                }
            }
        }
    }

    /// Montre à chaque joueur les joueurs proches de lui, et seulement ceux-là :
    /// c'est ce qui permet de tenir avec beaucoup de monde.
    fn broadcast_players(&mut self) {
        if !self.cfg.show_players {
            return;
        }
        struct Seen {
            id: i64,
            chunk: (i32, i32),
            pos: (f32, f32, f32),
            pitch: f32,
            yaw: f32,
            head_yaw: f32,
            moved_tick: u64,
            name: String,
            /// Texte au-dessus de la tête (`joueur:setNameTag`) ; le pseudo par défaut
            tag: String,
            /// Ligne sous le pseudo (`joueur:setScoreTag`) ; vide : aucune
            score: String,
            /// Propriétés posées par les plugins (`joueur:setProperty`)
            props: Vec<(u32, i32)>,
            sneaking: bool,
            scale: f32,
            sprinting: bool,
            held: (i16, u8, u32),
            /// (avec ce qu'ils ont en propre : main, seconde main)
            held_full: bedrock::Slot,
            offhand: bedrock::Slot,
            /// Armure portée : casque, plastron, jambières, bottes
            armor: [(i16, u8, u16); 4],
            skin: Option<Arc<crate::player::Skin>>,
            mode: i32,
            npc: bool,
            /// En selle : la monture, la position du siège et celle de la monture
            riding: Option<(i64, (f32, f32, f32), (f32, f32, f32))>,
        }
        let mut players: Vec<Seen> = Vec::new();
        // Joueurs connectés, même morts : seuls ceux qui ont quitté le serveur sortent de la liste
        // (la liste des joueurs est celle du serveur entier, tous mondes confondus)
        let everyone: Vec<(i64, String, Option<Arc<crate::player::Skin>>)> = self
            .everyone()
            .into_iter()
            .filter(|(_, _, c)| c.joined && c.stage == Stage::InGame)
            .filter_map(|(_, _, c)| Some((c.id, c.name.clone()?, c.skin.clone())))
            .collect();
        let online: HashSet<i64> = everyone.iter().map(|e| e.0).collect();
        let now_tick = self.tick;
        for c in self.clients.values() {
            // Un mort reste visible le temps de sa chute (1 seconde), puis disparaît
            let shown = c
                .dead
                .map(|t| now_tick.saturating_sub(t) <= 20)
                .unwrap_or(true)
                && !c.mode.is_spectator();
            if c.joined && c.stage == Stage::InGame && shown {
                players.push(Seen {
                    id: c.id,
                    chunk: ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4),
                    pos: c.pos,
                    pitch: c.pitch,
                    yaw: c.yaw,
                    head_yaw: c.head_yaw,
                    moved_tick: c.moved_tick,
                    name: c.name.clone().unwrap_or_default(),
                    tag: c
                        .data
                        .as_ref()
                        .map(|d| d.name_tag.clone())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| c.name.clone().unwrap_or_default()),
                    score: c.score_tag.clone(),
                    props: c.player_props.clone(),
                    sneaking: c.sneaking,
                    scale: c.scale,
                    sprinting: c.sprinting,
                    skin: c.skin.clone(),
                    mode: c.mode.bedrock_id(),
                    npc: false,
                    riding: c
                        .riding
                        .and_then(|m| self.mob_seat(m).map(|(seat, at)| (m, seat, at))),
                    armor: Self::worn(c),
                    held: {
                        let h = c.inv.held();
                        (
                            h.id,
                            h.count.min(1),
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                        )
                    },
                    held_full: {
                        let h = c.inv.held();
                        (
                            h.id,
                            h.count.min(1),
                            0,
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                            h.meta,
                            h.damage,
                            h.ench.0,
                            h.label,
                        )
                    },
                    offhand: {
                        let h = c
                            .inv
                            .offhand
                            .slots
                            .first()
                            .copied()
                            .unwrap_or(inventory::ItemStack::EMPTY);
                        (
                            h.id,
                            h.count.min(1),
                            0,
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                            h.meta,
                            h.damage,
                            h.ench.0,
                            h.label,
                        )
                    },
                });
            }
        }
        let mut online = online;
        // Un PNJ ne reste dans la liste des joueurs que le temps d'apparaître : le jeu y prend
        // son apparence, et son nom ne s'ajoute pas au menu des joueurs connectés
        let npc_ids: HashSet<i64> = self.npcs.values().map(|n| n.id).collect();
        for n in self.npcs.values() {
            online.insert(n.id);
            players.push(Seen {
                id: n.id,
                chunk: ((n.pos.0.floor() as i32) >> 4, (n.pos.2.floor() as i32) >> 4),
                pos: (n.pos.0, n.pos.1 + EYE, n.pos.2),
                pitch: n.pitch,
                yaw: n.yaw,
                head_yaw: n.yaw,
                moved_tick: n.moved_tick,
                riding: None,
                armor: [(0, 0, 0); 4],
                name: n.name.clone(),
                tag: n.name.clone(),
                score: String::new(),
                props: Vec::new(),
                sneaking: false,
                scale: 1.0,
                sprinting: false,
                // Sans skin donné par le plugin, pas d'entrée dans la liste des joueurs : le
                // jeu le montre avec l'apparence par défaut
                skin: n.skin.clone(),
                mode: 0,
                npc: true,
                held: (0, 0, 0),
                held_full: (0, 0, 0, 0, 0, 0, 0, 0),
                offhand: (0, 0, 0, 0, 0, 0, 0, 0),
            });
        }
        if players.is_empty() {
            return;
        }
        let tick = self.tick;
        let by_id: HashMap<i64, usize> =
            players.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, p) in players.iter().enumerate() {
            grid.entry(p.chunk).or_default().push(i);
        }
        // Déplacement de chaque joueur, mis en forme une seule fois (à la première demande)
        // puis recopié dans le lot de tous ceux qui le voient : [format joueur, format entité]
        let mut moves: Vec<[Option<Vec<u8>>; 2]> =
            (0..players.len()).map(|_| [None, None]).collect();
        let range = self.cfg.player_view;
        let cap = self.cfg.max_visible;
        let (full_budget, close) = (self.cfg.position_budget, self.cfg.close_range as f32);
        let hidden = self.add_player_refused;
        let still = self.move_actor_refused;
        let no_equipment = self.equip_refused;
        let no_list = self.player_list_refused;
        let mut out: Vec<(SocketAddr, Vec<u8>, bool)> = Vec::new();
        // Joueurs cachés : à tous (vanish) ou à certains (hidePlayer) ; un PNJ ne l'est jamais
        let (hidden_from, vanished) = (&self.hidden_from, &self.vanished);
        let masked = |viewer: &str, o: &Seen| -> bool {
            if o.npc || (vanished.is_empty() && hidden_from.is_empty()) {
                return false;
            }
            let key = o.name.to_lowercase();
            vanished.contains(&key)
                || hidden_from
                    .get(&viewer.to_lowercase())
                    .is_some_and(|set| set.contains(&key))
        };
        for (addr, c) in self.clients.iter_mut() {
            if !c.sees_world() {
                continue;
            }
            let mut packets: Vec<(u32, Vec<u8>)> = Vec::new();
            let mut tail: Vec<u8> = Vec::new();
            let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
            // Chaque joueur a son propre tour (d'après son numéro) : dans une foule, les
            // listes ne sont pas toutes refaites au même tick
            let phase = tick.wrapping_add(c.id as u64);
            if phase.is_multiple_of(VISIBILITY_EVERY) {
                // Retire ceux qui sont partis ou trop loin (avec une marge pour éviter le clignotement)
                let gone: Vec<i64> = c
                    .visible
                    .iter()
                    .copied()
                    .filter(|id| match by_id.get(id) {
                        Some(&i) => {
                            let o = players[i].chunk;
                            (o.0 - me.0).abs() > range + 1
                                || (o.1 - me.1).abs() > range + 1
                                || masked(c.name.as_deref().unwrap_or(""), &players[i])
                        }
                        None => true,
                    })
                    .collect();
                for id in gone {
                    c.visible.remove(&id);
                    packets.push((bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(id)));
                }
                // Ceux qui ont quitté le serveur sortent aussi de la liste des joueurs
                let departed: Vec<i64> = c
                    .listed
                    .keys()
                    .copied()
                    .filter(|id| !online.contains(id) || npc_ids.contains(id))
                    .collect();
                if !departed.is_empty() {
                    let uuids: Vec<[u8; 16]> = departed
                        .iter()
                        .filter_map(|id| c.listed.remove(id))
                        .collect();
                    packets.push((bedrock::ID_PLAYER_LIST, bedrock::player_list_remove(&uuids)));
                }
                // Tous les joueurs du serveur figurent dans la liste (celle qu'ouvre « @ » dans le
                // tchat et que proposent les commandes), pas seulement ceux qu'on voit de près ;
                // par petits groupes, un skin pesant lourd
                if !no_list && c.protocol == 2225 {
                    let mut added = 0;
                    // Lui-même d'abord, sous l'identifiant que son jeu se donne : c'est par
                    // cette entrée que son jeu accepte ensuite un changement de son propre skin
                    if let (Some(skin), false) = (&c.skin, c.listed.contains_key(&c.id)) {
                        let id16 = match c.uuid {
                            Some(u) => {
                                // (écrit en deux moitiés retournées, comme partout dans le protocole)
                                let mut wire = [0u8; 16];
                                for i in 0..8 {
                                    wire[i] = u[7 - i];
                                    wire[8 + i] = u[15 - i];
                                }
                                wire
                            }
                            None => {
                                let hash = crate::crypto::sha256(
                                    c.name.as_deref().unwrap_or("").to_lowercase().as_bytes(),
                                );
                                let mut id16 = [0u8; 16];
                                id16.copy_from_slice(&hash[..16]);
                                id16
                            }
                        };
                        c.listed.insert(c.id, id16);
                        packets.push((
                            bedrock::ID_PLAYER_LIST,
                            bedrock::player_list_add(&[(
                                &id16,
                                c.id,
                                c.name.as_deref().unwrap_or(""),
                                skin,
                                list_colour(c.id),
                            )]),
                        ));
                        added += 1;
                    }
                    for (oid, oname, oskin) in everyone.iter().filter(|e| e.0 != c.id) {
                        if added >= 3 {
                            break;
                        }
                        if let (Some(skin), false) = (oskin, c.listed.contains_key(oid)) {
                            let uuid = crate::crypto::sha256(oname.to_lowercase().as_bytes());
                            let mut id16 = [0u8; 16];
                            id16.copy_from_slice(&uuid[..16]);
                            c.listed.insert(*oid, id16);
                            packets.push((
                                bedrock::ID_PLAYER_LIST,
                                bedrock::player_list_add(&[(
                                    &id16,
                                    *oid,
                                    oname,
                                    skin,
                                    list_colour(*oid),
                                )]),
                            ));
                            added += 1;
                        }
                    }
                }
                // Ajoute les joueurs proches, dans la limite du plafond
                let mut appeared = 0;
                'scan: for dx in -range..=range {
                    for dz in -range..=range {
                        if let Some(cell) = grid.get(&(me.0 + dx, me.1 + dz)) {
                            for &i in cell {
                                // Un skin pèse jusqu'à plusieurs centaines de Ko : dans une foule, les
                                // nouveaux joueurs apparaissent par petits groupes, pas tous d'un coup
                                if c.visible.len() >= cap || appeared >= 3 {
                                    break 'scan;
                                }
                                let o = &players[i];
                                if o.id != c.id
                                    && !hidden
                                    && !masked(c.name.as_deref().unwrap_or(""), o)
                                    && c.visible.insert(o.id)
                                {
                                    appeared += 1;
                                    let key = if o.npc {
                                        format!("npc:{}", o.name.to_lowercase())
                                    } else {
                                        o.name.to_lowercase()
                                    };
                                    let uuid = crate::crypto::sha256(key.as_bytes());
                                    let mut id16 = [0u8; 16];
                                    id16.copy_from_slice(&uuid[..16]);
                                    // Son apparence d'abord : le jeu l'associe au joueur qui
                                    // apparaît ensuite sous le même identifiant
                                    if let (Some(skin), false) =
                                        (&o.skin, no_list || c.protocol != 2225)
                                    {
                                        if c.listed.insert(o.id, id16).is_none() {
                                            packets.push((
                                                bedrock::ID_PLAYER_LIST,
                                                bedrock::player_list_add(&[(
                                                    &id16,
                                                    o.id,
                                                    &o.name,
                                                    skin,
                                                    list_colour(o.id),
                                                )]),
                                            ));
                                        }
                                    }
                                    packets.push((
                                        bedrock::ID_ADD_PLAYER,
                                        bedrock::add_player(
                                            &id16,
                                            &o.name,
                                            o.id,
                                            o.riding
                                                .map(|(_, seat, at)| {
                                                    (at.0, at.1 + seat.1 - 1.62, at.2)
                                                })
                                                .unwrap_or((o.pos.0, o.pos.1 - 1.62, o.pos.2)),
                                            o.pitch,
                                            o.yaw,
                                            o.head_yaw,
                                            o.mode,
                                            Self::remote_flags(o.sneaking, o.sprinting),
                                            (0, 0, 0),
                                            &o.props,
                                        ),
                                    ));
                                    // (le texte au-dessus de sa tête, si un plugin l'a changé)
                                    if o.tag != o.name {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[(4u32, bedrock::Meta::Text(o.tag.clone()))],
                                            ),
                                        ));
                                    }
                                    // (la ligne sous son pseudo, si un plugin en a mis une)
                                    if !o.score.is_empty() {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[(84u32, bedrock::Meta::Text(o.score.clone()))],
                                            ),
                                        ));
                                    }
                                    // (sa taille, si un plugin l'a changée)
                                    if o.scale != 1.0 {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[
                                                    (38u32, bedrock::Meta::Float(o.scale)),
                                                    (53, bedrock::Meta::Float(0.6 * o.scale)),
                                                    (54, bedrock::Meta::Float(1.8 * o.scale)),
                                                ],
                                            ),
                                        ));
                                    }
                                    // L'objet qu'il tient suit dans un paquet à part : s'il était
                                    // refusé par le jeu, l'apparition du joueur ne le serait pas
                                    if o.held.1 > 0 && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_EQUIPMENT,
                                            bedrock::mob_equipment_full(o.id, o.held_full, 0, 0),
                                        ));
                                    }
                                    // … et ce qu'il tient dans sa seconde main (un bouclier)
                                    if o.offhand.1 > 0 && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_EQUIPMENT,
                                            bedrock::mob_equipment_full(
                                                o.id,
                                                o.offhand,
                                                0,
                                                bedrock::WINDOW_OFFHAND,
                                            ),
                                        ));
                                    }
                                    // Son armure, de la même façon
                                    if o.armor.iter().any(|p| p.1 > 0) && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_ARMOR_EQUIPMENT,
                                            bedrock::player_armor(o.id, o.armor),
                                        ));
                                    }
                                    // Déjà en selle : assis sur sa monture
                                    if let Some((mount, seat, _)) = o.riding {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_LINK,
                                            bedrock::set_actor_link(
                                                mount,
                                                o.id,
                                                bedrock::LINK_RIDER,
                                                true,
                                            ),
                                        ));
                                        let flags = Self::remote_flags(o.sneaking, o.sprinting)
                                            | bedrock::FLAG_RIDING;
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[
                                                    (0, bedrock::Meta::Long(flags)),
                                                    (
                                                        bedrock::META_SEAT_POSITION,
                                                        bedrock::Meta::Vec3(seat.0, seat.1, seat.2),
                                                    ),
                                                ],
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Les positions des autres joueurs, selon un budget : au plus `players.position-budget`
            // positions par seconde pour ce joueur, données d'abord à ceux qui sont près de lui.
            // Un jeu qui ne suit plus (données en attente d'envoi) a un budget réduit : toujours
            // la dernière position, jamais une pile de positions périmées.
            let (budget, floor): (u64, u64) = match self.slow.get(addr).copied().unwrap_or(0) {
                0 => (full_budget, 1),
                n if n < SLOW_HEAVY => (full_budget / 2, 2),
                n if n < SLOW_STUCK => (full_budget / 4, 5),
                _ => (full_budget / 8, 10),
            };
            // Les voisins (`players.close-range`) : 20 fois par seconde tant qu'ils tiennent
            // dans les six dixièmes du budget, sinon 10 puis environ 7 fois (d'après le compte
            // du dernier passage)
            let every: u64 = (c.ring_counts.0 as u64 * 20)
                .div_ceil((budget * 6 / 10).max(1))
                .clamp(1, 3)
                .max(floor);
            // (chacun son tick, sinon toutes les positions de tout le monde partiraient au même
            // tick et rien aux suivants)
            if tick > c.synced_tick && (phase.is_multiple_of(every) || tick > c.synced_tick + every)
            {
                let format = if move_player_known(c.protocol) { 0 } else { 1 };
                // Trois cercles autour du joueur : les voisins à la cadence ci-dessus ; ceux du
                // milieu (moins de 64 blocs) et les lointains se partagent ce qui reste du
                // budget, sept dixièmes pour le milieu. Dans une foule de mille joueurs, donner
                // la position de chacun à chacun sept fois par seconde demandait plus de 25 Ko
                // par seconde et par joueur ; le jeu fait glisser un personnage d'une position
                // à la suivante.
                let me = c.pos;
                let rings: Vec<(usize, u8)> = c
                    .visible
                    .iter()
                    .filter_map(|id| by_id.get(id).copied())
                    .map(|i| {
                        let (dx, dz) = (players[i].pos.0 - me.0, players[i].pos.2 - me.2);
                        let d = dx * dx + dz * dz;
                        (
                            i,
                            if d < close * close {
                                0
                            } else if d < close * close * 7.1 {
                                1
                            } else {
                                2
                            },
                        )
                    })
                    .collect();
                let count = |ring: u8| rings.iter().filter(|r| r.1 == ring).count() as u64;
                let (near_n, mid_n, far_n) = (count(0), count(1), count(2));
                c.ring_counts = (near_n as u32, mid_n as u32, far_n as u32);
                let (mid_every, far_every) = ring_cadence(budget, every, near_n, mid_n, far_n);
                let mid_due = tick >= c.synced_mid + mid_every;
                let far_due = tick >= c.synced_far + far_every;
                for (i, ring) in rings {
                    let since = match ring {
                        0 => c.synced_tick,
                        1 if mid_due => c.synced_mid,
                        2 if far_due => c.synced_far,
                        _ => continue,
                    };
                    {
                        let o = &players[i];
                        if o.moved_tick > since && (format == 0 || !still) {
                            let framed = moves[i][format].get_or_insert_with(|| {
                                // En selle, la position que donne son jeu le placerait sous sa
                                // monture : il est montré sur le siège de celle-ci
                                let pos = match o.riding {
                                    Some((_, seat, at)) => (at.0, at.1 + seat.1, at.2),
                                    None => o.pos,
                                };
                                if format == 0 {
                                    bedrock::frame_packet(
                                        bedrock::ID_MOVE_PLAYER,
                                        &bedrock::move_player(
                                            o.id, pos, o.pitch, o.yaw, o.head_yaw, false,
                                        ),
                                    )
                                } else {
                                    // Jeux récents : le paquet de déplacement des joueurs a changé de
                                    // format ; celui des entités, plus simple, déplace aussi les joueurs
                                    bedrock::frame_packet(
                                        bedrock::ID_MOVE_ACTOR_ABSOLUTE,
                                        &bedrock::move_actor_absolute(
                                            o.id, pos, o.pitch, o.yaw, o.head_yaw, true,
                                        ),
                                    )
                                }
                            });
                            tail.extend_from_slice(framed);
                        }
                    }
                }
                c.synced_tick = tick;
                if mid_due {
                    c.synced_mid = tick;
                }
                if far_due {
                    c.synced_far = tick;
                }
            }
            if !packets.is_empty() || !tail.is_empty() {
                // (mis en forme ici, emballé et compressé avec les autres paquets du joueur
                // sur son fil NetherNet : voir `outbox`)
                let mut framed = Vec::with_capacity(
                    packets.iter().map(|p| p.1.len() + 8).sum::<usize>() + tail.len(),
                );
                for (id, body) in &packets {
                    framed.extend_from_slice(&bedrock::frame_packet(*id, body));
                }
                framed.extend_from_slice(&tail);
                out.push((*addr, framed, c.compression));
            }
        }
        for (addr, framed, compression) in out {
            self.queue_framed(&addr, &framed, compression);
        }
    }

    /// Range les chunks encodés par les fils chez leur joueur, quel que soit son monde. Un
    /// chunk demandé avant un changement de monde porte un numéro dépassé : il est jeté.
    fn collect_chunks(&mut self) {
        while let Ok((addr, owner, seq, chunk)) = self.chunk_pool.done.try_recv() {
            if let Some(c) = self
                .client_mut_anywhere(&addr)
                .filter(|c| c.id == owner && seq >= c.chunk_sent)
            {
                c.chunk_ready.insert(seq, chunk);
            }
        }
    }

    /// Envoie quelques chunks en attente à chaque joueur, pour étaler la charge.
    fn send_queued_chunks(&mut self) {
        // 2. Nouveaux chunks à encoder (quelques-uns par tick et par joueur, sans trop d'avance)
        let exp = self.experiment;
        let mut jobs = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            // (un jeu très en retard : son terrain attend qu'il ait rattrapé)
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            let features = crate::versions::features(c.protocol);
            for _ in 0..CHUNKS_PER_TICK {
                if c.chunk_next - c.chunk_sent >= MAX_CHUNKS_IN_FLIGHT {
                    break;
                }
                let (x, z) = match c.queue.pop_front() {
                    Some(xz) => xz,
                    None => break,
                };
                c.loaded.insert((x, z));
                jobs.push(ChunkJob {
                    addr: *addr,
                    owner: c.id,
                    seq: c.chunk_next,
                    x,
                    z,
                    version: self.world.chunk_version(x, z),
                    view: self.world.view(),
                    exp,
                    features,
                    compression: c.compression,
                });
                c.chunk_next += 1;
            }
        }
        for job in jobs {
            let _ = self.chunk_pool.jobs.send(job);
        }
        // 3. Envoi, dans l'ordre, de ceux qui sont prêts. Un chunk modifié pendant son
        // encodage est réencodé ici, pour ne jamais effacer un bloc déjà envoyé à part.
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        let mut stale: Vec<(SocketAddr, i32, i32, crate::versions::Features, bool)> = Vec::new();
        let mut spawn: Vec<(SocketAddr, bool, i64)> = Vec::new();
        let mut zones: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            let mut wave: Vec<(i32, i32)> = Vec::new();
            while let Some(chunk) = c.chunk_ready.remove(&c.chunk_sent) {
                c.chunk_sent += 1;
                if c.loaded.contains(&(chunk.x, chunk.z)) {
                    c.delivered.insert((chunk.x, chunk.z));
                    wave.push((chunk.x, chunk.z));
                }
                if chunk.version != self.world.chunk_version(chunk.x, chunk.z) {
                    stale.push((
                        *addr,
                        chunk.x,
                        chunk.z,
                        crate::versions::features(c.protocol),
                        c.compression,
                    ));
                } else {
                    out.push((*addr, chunk.packet));
                }
            }
            if c.spawn_pending
                && ((c.queue.is_empty() && c.chunk_sent == c.chunk_next)
                    || (c.spawn_quick != 0 && c.chunk_sent >= c.spawn_quick))
            {
                c.spawn_pending = false;
                // (spawn_quick n'est posé que pour un changement de dimension)
                spawn.push((*addr, c.spawn_quick != 0, c.id));
                c.spawn_quick = 0;
            }
            // Comme le serveur officiel (relevé par capture) : la zone servie suit la position
            // exacte du joueur, et l'annonce porte les chunks qui viennent de partir. Annoncée
            // seulement au passage d'un chunk, elle restait centrée sur un bord : le jeu
            // pouvait jeter des chunks lointains que le serveur croyait chargés. (Le serveur
            // officiel la répète à chaque tick ; ici, seulement quand elle change.)
            let at = (
                c.pos.0.floor() as i32,
                c.pos.1.floor() as i32,
                c.pos.2.floor() as i32,
            );
            if c.chunks_sent && (at != c.zone || !wave.is_empty()) {
                c.zone = at;
                zones.push((
                    *addr,
                    bedrock::chunk_publisher_update_with(
                        c.pos.0.floor() as i32,
                        c.pos.1.floor() as i32,
                        c.pos.2.floor() as i32,
                        (c.radius as u32 + 1) * 16,
                        &wave,
                    ),
                ));
            }
        }
        for (addr, x, z, features, compression) in stale {
            let pk = build_chunk(
                self.experiment,
                self.world.generator().kind.dimension(),
                x,
                z,
                self.world.chunk_payload(x, z),
                features,
            );
            out.push((
                addr,
                bedrock::encode_packet(bedrock::ID_LEVEL_CHUNK, &pk, compression),
            ));
        }
        for (addr, packet) in out {
            if timings::is_enabled() {
                let e = self
                    .sent_stats
                    .entry(bedrock::ID_LEVEL_CHUNK)
                    .or_insert((0, 0));
                (e.0, e.1) = (e.0 + 1, e.1 + packet.len() as u64);
            }
            self.net_send(&addr, &packet);
        }
        for (addr, zone) in zones {
            self.send(&addr, bedrock::ID_CHUNK_PUBLISHER_UPDATE, &zone);
        }
        for (addr, changed_dimension, runtime) in spawn {
            self.send(
                &addr,
                bedrock::ID_PLAY_STATUS,
                &bedrock::play_status(bedrock::STATUS_PLAYER_SPAWN),
            );
            // Le point d'apparition du monde : sans lui la boussole n'a rien à viser et tourne
            // sans fin dans la main
            self.send_world_spawn(&addr);
            // D'une dimension à l'autre, le jeu attend aussi « changement terminé » : sans lui
            // le joueur ne peut plus bouger
            if changed_dimension {
                self.send(
                    &addr,
                    bedrock::ID_PLAYER_ACTION,
                    &bedrock::player_action(runtime as u64, bedrock::ACTION_DIMENSION_CHANGE_DONE),
                );
            }
            // Arrivé par transfert : son jeu n'annoncera pas qu'il est prêt (il l'a déjà fait
            // sur le serveur précédent), le serveur le fait à sa place
            if self.arriving.contains(&addr) {
                self.arrived(&addr, runtime);
            }
        }
    }

    /// État du serveur rendu par le transport de test (nom, version, joueurs).
    fn update_pong(&mut self) {
        let clean = |s: &str| s.replace(';', ",").replace('\n', " ");
        self.local.status = format!(
            "MCPE;{};{};{};{};{};0;{};{};1;{};{};",
            clean(&self.motd),
            self.cfg.protocol,
            clean(&self.cfg.game_version),
            self.players().len(),
            self.cfg.max_players,
            clean(&self.cfg.sub_motd),
            clean(&self.cfg.gamemode),
            self.cfg.port,
            self.cfg.port
        );
    }

    /// Charge les plugins avec les constantes du serveur (version, protocole…).
    fn load_plugins(&mut self) {
        let info = self.info();
        let constants = [
            ("version", LVal::Str(crate::VERSION.to_string())),
            ("game_version", LVal::Str(self.cfg.game_version.clone())),
            ("protocol", LVal::Int(self.cfg.protocol as i64)),
            ("max_players", LVal::Int(self.cfg.max_players as i64)),
        ];
        self.plugins.load_all(&info, &constants);
        self.apply_actions();
    }

    /// Reconstruit ce qui est calculé d'avance à partir des gabarits (registre des blocs,
    /// limites des objets), après qu'un plugin en a modifié un.
    fn refresh_templates(&mut self) {
        if let Some(d) = self.data.clone() {
            self.blocks = Some(d.block_registry());
            crate::item::set_limits(d.items.iter().map(|i| (i.id, i.name.as_str())));
        }
    }

    /// Le menu créatif du jeu, complété des objets créés par les plugins. None s'il n'y en a
    /// pas (le menu relevé part alors tel quel).
    fn creative_with_plugin_items(&self, addr: &SocketAddr) -> Option<Vec<u8>> {
        // Le contenu expérimental du jeu n'y figure que si une expérience est activée :
        // sans elle, le jeu l'affiche sans image ni nom
        let trimmed = if self.cfg.experiments.is_empty() {
            self.captured(addr, bedrock::ID_CREATIVE_CONTENT)
                .and_then(|body| {
                    let d = self.data.as_ref()?;
                    bedrock::creative_content_without(&body, &|id, aux| {
                        let Some(name) = i16::try_from(id)
                            .ok()
                            .and_then(|id| d.item_by_id(id))
                            .map(|i| i.name.as_str())
                        else {
                            return false;
                        };
                        experimental_item(name.trim_start_matches("minecraft:"), aux)
                    })
                })
        } else {
            None
        };
        if !crate::item::custom::any() && !crate::block::custom::any() {
            return trimmed;
        }
        // (onglet, groupe, objet, bloc posé) : les blocs d'abord, puis les objets
        let mut entries: Vec<(u8, String, i16, u32)> = Vec::new();
        for (block, id) in crate::block::custom::all() {
            entries.push((
                block.category,
                block.group.clone(),
                crate::block::custom::item_id_of(id),
                block.network_id(),
            ));
        }
        for (item, id) in crate::item::custom::all() {
            entries.push((item.category, item.group.clone(), id, 0));
        }
        // Un contenu sans groupe reçoit un groupe sans nom à lui, comme le fait le jeu pour
        // ses objets isolés ; un groupe nommé montre son premier contenu
        let mut groups: Vec<(u8, String, i16, u32)> = Vec::new();
        let mut items: Vec<(i16, u32, usize)> = Vec::new();
        for (category, group, id, block) in entries.into_iter().filter(|e| e.0 != 0) {
            let found = if group.is_empty() {
                None
            } else {
                groups
                    .iter()
                    .position(|(c, n, _, _)| *c == category && *n == group)
            };
            let index = found.unwrap_or_else(|| {
                groups.push(if group.is_empty() {
                    (category, String::new(), 0, 0)
                } else {
                    (category, group.clone(), id, block)
                });
                groups.len() - 1
            });
            items.push((id, block, index));
        }
        if items.is_empty() {
            return trimmed;
        }
        let body = match trimmed {
            Some(body) => body,
            None => self.captured(addr, bedrock::ID_CREATIVE_CONTENT)?,
        };
        bedrock::creative_content_append(&body, &groups, &items)
    }

    /// Range les objets créés par les plugins parmi les objets connus, avec les composants
    /// qui seront déclarés aux joueurs. Sans effet tant que les données du jeu manquent.
    fn register_custom_items(&mut self) {
        self.cell_kinds.borrow_mut().clear();
        let Some(data) = self.data.as_mut() else {
            return;
        };
        for (def, id) in crate::item::custom::all() {
            let components = crate::nbt::write_network(&def.components());
            if data
                .item(&def.name)
                .map(|i| i.id == id && i.components.as_deref() == Some(&components[..]))
                .unwrap_or(false)
            {
                continue;
            }
            Arc::make_mut(data).add_item(crate::data::ItemDef {
                name: def.name.clone(),
                id,
                version: 1,
                components: Some(components),
            });
        }
        // Blocs créés : leur état, leurs propriétés, l'objet qui les pose, et leur
        // déclaration prête pour l'entrée des joueurs dans le monde
        let blocks = crate::block::custom::all();
        for (block, id) in &blocks {
            let (states, item) = (block.states(), crate::block::custom::item_id_of(*id));
            let known = states
                .iter()
                .all(|s| data.block_name(*s) == Some(block.name.as_str()));
            if known
                && data.default_state(&block.name) == Some(states[0])
                && data.item(&block.name).map(|i| i.id) == Some(item)
                && data.hardness(states[0]) == Some(block.hardness)
            {
                continue;
            }
            Arc::make_mut(data).add_block(&block.name, &states, block.props(), item);
        }
        self.custom_blocks = Arc::new(
            blocks
                .iter()
                .map(|(block, id)| {
                    (
                        block.name.clone(),
                        crate::nbt::write_network(&block.definition(*id)),
                    )
                })
                .collect(),
        );
        if !blocks.is_empty() {
            self.plugin_blocks = Some(Arc::new(data.block_names_for_plugins()));
        }
    }

    /// Applique ce que les plugins ont demandé pendant leurs appels.
    fn apply_actions(&mut self) {
        let mut modified = false;
        let back = self.realm.clone();
        let actions = self.plugins.take_actions();
        // Un plugin a inscrit une commande ou changé ses arguments : les joueurs connectés
        // reçoivent la nouvelle liste (sinon le jeu proposerait l'ancienne jusqu'à leur retour)
        if self.plugins.take_commands_changed() {
            let online: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.stage == Stage::InGame && c.joined)
                .map(|(a, _)| *a)
                .collect();
            for addr in online {
                self.send_commands(&addr);
            }
        }
        for a in actions {
            // Une action sur un joueur se fait dans son monde ; les blocs et les PNJ des
            // plugins sont ceux du monde principal
            // …sauf si le plugin a visé un autre monde (`server.getWorld(nom)`)
            let (a, target) = match a {
                Action::In(world, inner) => (*inner, Some(world)),
                a => (a, None),
            };
            let go = |s: &mut Self| match &target {
                Some(w) => {
                    let found = s
                        .world_names()
                        .into_iter()
                        .find(|n| n.eq_ignore_ascii_case(w));
                    found.map(|n| s.enter(&n)).unwrap_or(false)
                }
                None => {
                    s.enter_main();
                    true
                }
            };
            let reached = match &a {
                Action::Kick(n, _)
                | Action::PlayerSet(n, _, _)
                | Action::PlayerMessage(n, _)
                | Action::PlayerTeleport(n, ..)
                | Action::PlayerSave(n)
                | Action::PlayerGive(n, _, _)
                | Action::PlayerHand(n, _, _)
                | Action::PlayerCooldown(n, _, _)
                | Action::PlayerFx(n, _, _, _) => {
                    self.enter_player(n);
                    true
                }
                Action::SetBlocks(_) => go(self),
                Action::Modify(_, kind, _, _, _)
                    if kind == "spawn-entity"
                        || kind == "shoot"
                        || kind == "tile"
                        || kind == "game"
                        || kind == "schedule" =>
                {
                    go(self)
                }
                Action::Modify(_, kind, n, _, _) if kind == "inv" => {
                    self.enter_player(n);
                    true
                }
                // Une créature est là où elle est : l'ordre la suit dans son monde
                Action::Modify(plugin, kind, id, _, _) if kind == "mob-act" => {
                    if let Ok(id) = id.parse::<i64>() {
                        let id = if id < 0 {
                            self.tickets
                                .get(&(plugin.clone(), id))
                                .copied()
                                .unwrap_or(id)
                        } else {
                            id
                        };
                        self.enter_mob(id);
                    }
                    true
                }
                Action::Npc(owner, order) => {
                    match order {
                        // Un PNJ replacé dans un autre monde quitte celui où il était
                        NpcOrder::Spawn(name, ..) => {
                            let ok = go(self);
                            if ok {
                                let here = self.realm.clone();
                                if let Some(old) = self.world_of_npc(name).filter(|w| *w != here) {
                                    self.enter(&old);
                                    self.npc_order(owner.clone(), NpcOrder::Remove(name.clone()));
                                    self.enter(&here);
                                }
                            }
                            ok
                        }
                        NpcOrder::Walk(name, ..)
                        | NpcOrder::Teleport(name, ..)
                        | NpcOrder::Look(name, ..)
                        | NpcOrder::Remove(name) => {
                            if let Some(w) = self.world_of_npc(name) {
                                self.enter(&w);
                            }
                            true
                        }
                        NpcOrder::RemoveAll => {
                            let owner = owner.clone();
                            self.each_world(|s| s.npc_order(owner.clone(), NpcOrder::RemoveAll));
                            continue;
                        }
                    }
                }
                _ => true,
            };
            if !reached {
                warn!(
                    "Plugin : le monde « {} » n'est pas ouvert, action ignorée",
                    crate::log::clean(target.as_deref().unwrap_or(""), 64)
                );
                continue;
            }
            match a {
                Action::Modify(plugin, kind, order, name, extra) if kind == "perm" => {
                    self.plugin_perm_action(&plugin, &order, &name, &extra);
                }
                Action::Modify(plugin, kind, order, name, extra) if kind == "ban" => {
                    // extra : « secondes|raison » (secondes à 0 : définitif)
                    let (secs, reason) = extra.split_once('|').unwrap_or(("0", ""));
                    let secs = secs.parse::<u64>().ok().filter(|s| *s > 0);
                    let by = format!("plugin {}", plugin);
                    let result = match order.as_str() {
                        "add" => self.ban(&by, &name, false, secs, reason).map(|_| ()),
                        "add-ip" => self.ban(&by, &name, true, secs, reason).map(|_| ()),
                        "remove" => self.pardon(&name, false).map(|_| ()),
                        "remove-ip" => self.pardon(&name, true).map(|_| ()),
                        _ => Ok(()),
                    };
                    if let Err(e) = result {
                        warn!("Plugin {} : {}", plugin, e);
                    }
                }
                Action::Modify(_, kind, order, name, extra) if kind == "world" => {
                    let mut words = extra.split_whitespace();
                    let result = match order.as_str() {
                        "load" => {
                            // (monde en cours de copie : il s'ouvrira, et l'événement partira, à la fin)
                            let busy = self.world_busy(&name);
                            self.load_realm(&name, words.next(), words.next())
                                .map(|created| {
                                    if !busy {
                                        self.world_event_load(&name, created);
                                    }
                                })
                        }
                        "unload" => self.unload_realm(&name).map(|_| {
                            self.world_event_unload(&name);
                        }),
                        "copy" => self.copy_world(&name, words.next().unwrap_or(""), false),
                        "delete" => self.delete_world(&name),
                        "reset" => self.reset_world(&name, words.next().unwrap_or("")),
                        _ => Ok(()),
                    };
                    if let Err(e) = result {
                        warn!(
                            "Plugin : monde « {} » : {}",
                            crate::log::clean(&name, 64),
                            e
                        );
                    }
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-item" => {
                    // Objet créé par le plugin : gabarit côté serveur, et fiche ajoutée aux
                    // objets connus pour qu'il soit déclaré aux joueurs à leur connexion
                    // (au démarrage, les plugins sont chargés avant les données du jeu : la fiche
                    // attend alors dans la table, et rejoint les objets connus au chargement)
                    let taken = self
                        .data
                        .as_ref()
                        .and_then(|d| d.item(&name))
                        .map(|i| i.id < crate::item::custom::FIRST_ID)
                        .unwrap_or(false);
                    let made = if taken {
                        Err("ce nom est déjà celui d'un objet du jeu".to_string())
                    } else {
                        crate::item::custom::CustomDef::parse(&name, &sheet)
                            .and_then(crate::item::custom::define)
                    };
                    match made {
                        Ok(_) => {
                            let icon = sheet
                                .lines()
                                .find_map(|l| l.strip_prefix("icon\t"))
                                .unwrap_or("");
                            if crate::item::custom::icon_advice(icon) {
                                warn!("[{}] {} : l'image « {} » risque de ne pas s'afficher (les outils et armures du jeu n'ont pas d'image à leur nom) ; fournissez la vôtre par un pack de ressources, voir docs/PACKS.md", plugin, name, icon);
                            }
                            self.register_custom_items();
                            modified = true;
                            if self.clients.values().any(|c| c.joined) {
                                warn!("[{}] {} créé alors que des joueurs sont en jeu : ils ne le verront qu'à leur prochaine connexion", plugin, name);
                            }
                        }
                        Err(why) => {
                            warn!("[{}] server.items.create(\"{}\") : {}", plugin, name, why)
                        }
                    }
                }
                Action::Modify(plugin, kind, name, key, value) if kind == "inv" => {
                    self.plugin_inv_action(&plugin, &name, &key, &value)
                }
                Action::Modify(plugin, kind, at, key, value) if kind == "tile" => {
                    self.plugin_tile_action(&plugin, &at, &key, &value)
                }
                Action::Modify(plugin, kind, key, _, value) if kind == "game" => {
                    self.plugin_game_action(&plugin, &key, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "enchant" => {
                    let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                    let ok = match op.as_str() {
                        "register" => {
                            let (display, max) = value.split_once('\t').unwrap_or((&value, "1"));
                            crate::item::enchant::register_custom(
                                &short,
                                if display.is_empty() { &short } else { display },
                                max.parse().unwrap_or(1),
                            )
                            .is_some()
                        }
                        "disable" => crate::item::enchant::set_disabled(&short, true),
                        "enable" => crate::item::enchant::set_disabled(&short, false),
                        _ => true,
                    };
                    if !ok {
                        warn!("[{}] server.enchantments.{} : « {} » refusé (enchantement du jeu, inconnu, ou plus de place)", plugin, op, name);
                    }
                }
                Action::Modify(plugin, kind, job, op, value) if kind == "trade" => {
                    self.plugin_trade_action(&plugin, &job, &op, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "trim" => {
                    let (item, color) = value.split_once('\t').unwrap_or((&value, "f"));
                    let ok = match op.as_str() {
                        "pattern" => crate::item::trim::plugin::add_pattern(&name, item),
                        "material" => crate::item::trim::plugin::add_material(&name, item, color),
                        _ => true,
                    };
                    if !ok {
                        warn!("[{}] server.trims : « {} » refusé (nom du jeu, ou plus de place : 13 motifs et 20 matières de plugins au plus)", plugin, name);
                    }
                }
                Action::Modify(plugin, kind, name, _, value) if kind == "playerprop" => {
                    let (min, max) = value.split_once('\t').unwrap_or(("0", "0"));
                    let (min, max) = (min.parse().unwrap_or(0), max.parse().unwrap_or(0));
                    if !crate::player::properties::define(&name, min, max) {
                        warn!("[{}] server.playerProperties.define : « {} » refusée (nom « monplugin:nom », bornes, ou plus de place : 32 au plus)", plugin, name);
                    }
                }
                Action::Modify(plugin, kind, id, op, value) if kind == "map" => {
                    self.plugin_map_action(&plugin, &id, &op, &value)
                }
                Action::Modify(plugin, kind, name, op, value) if kind == "loot" => {
                    self.plugin_loot_action(&plugin, &name, &op, &value)
                }
                Action::Modify(plugin, kind, id, op, value) if kind == "recipe" => {
                    self.plugin_recipe_action(&plugin, &id, &op, &value)
                }
                Action::Modify(_, kind, name, _, value) if kind == "block-behaviour" => {
                    let mut b = crate::block::custom::Behaviour::default();
                    for word in value.split_whitespace() {
                        match word.split_once('=') {
                            Some(("power", n)) => b.power = n.parse::<u8>().unwrap_or(0).min(15),
                            Some(("redstone", v)) => b.redstone = v == "1",
                            Some(("random", v)) => b.random_tick = v == "1",
                            _ => {}
                        }
                    }
                    crate::block::custom::set_behaviour(&name, b);
                }
                Action::Modify(plugin, kind, at, _, ticks) if kind == "schedule" => {
                    let v: Vec<i32> = at.split(' ').filter_map(|n| n.parse().ok()).collect();
                    let ticks = ticks.parse::<u64>().unwrap_or(1).clamp(1, 20 * 3600);
                    let queued: usize = self.block_updates.values().map(|v| v.len()).sum();
                    if let (&[x, y, z], true) = (&v[..], queued < 65_536) {
                        self.block_updates
                            .entry(self.tick + ticks)
                            .or_default()
                            .push((self.realm.clone(), (x, y, z)));
                    } else {
                        warn!(
                            "[{}] scheduleBlockUpdate : trop de mises à jour en attente",
                            plugin
                        );
                    }
                }
                Action::Modify(plugin, kind, name, key, sheet) if kind == "menu" => {
                    self.menu_action(&plugin, &name, &key, &sheet)
                }
                // Un plugin parle aux autres : tous ceux qui écoutent PluginMessageEvent le reçoivent
                Action::Modify(plugin, kind, channel, _, data) if kind == "plugin-message" => {
                    self.fire(
                        "PluginMessageEvent",
                        vec![
                            ("sender", Json::Str(plugin)),
                            ("channel", Json::Str(channel)),
                            ("data", Json::Str(data)),
                        ],
                    );
                }
                // Apparence d'un PNJ : server.setNpcSkin(nom, skin)
                Action::Modify(plugin, kind, name, slim, path) if kind == "npc-skin" => {
                    let refused = self.plugin_skins_refused;
                    let Some(n) = self
                        .npcs
                        .get_mut(&name.to_lowercase())
                        .filter(|n| n.owner == plugin)
                    else {
                        warn!(
                            "[{}] server.setNpcSkin : pas de PNJ « {} » à ce plugin",
                            plugin, name
                        );
                        continue;
                    };
                    let next = match path.is_empty() {
                        true => None,
                        false if refused => continue,
                        false => {
                            match crate::player::Skin::standard().with_files(&path, slim == "1") {
                                Ok(skin) => Some(Arc::new(skin)),
                                Err(why) => {
                                    warn!("[{}] server.setNpcSkin(\"{}\") : {}", plugin, name, why);
                                    continue;
                                }
                            }
                        }
                    };
                    let id = n.id;
                    if n.skin != next {
                        self.plugin_skins_shown |= next.is_some();
                        n.skin = next;
                        self.show_again(id);
                    }
                }
                // Un plugin lance une commande, comme depuis la console
                Action::Modify(plugin, kind, line, _, _) if kind == "command" => {
                    let line: String = line.chars().filter(|c| !c.is_control()).take(256).collect();
                    info!("[{}] lance la commande : {}", plugin, line);
                    self.command(&line);
                }
                Action::Modify(plugin, kind, name, key, sheet) if kind == "form" => {
                    self.form_action(&plugin, &name, &key, &sheet)
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-entity" => {
                    let made = crate::entity::custom::CustomEntity::parse(&name, &sheet).and_then(|def| {
                        if mobs::species_known(&def.looks) {
                            crate::entity::custom::define(def)
                        } else {
                            Err(format!("Basalt ne sait pas encore faire vivre « {} » ; créatures possibles : {}", def.looks, mobs::species_names().join(", ")))
                        }
                    });
                    if let Err(why) = made {
                        warn!(
                            "[{}] server.entities.create(\"{}\") : {}",
                            plugin, name, why
                        );
                    }
                }
                Action::Modify(plugin, kind, id, verb, value) if kind == "mob-act" => {
                    let done = match id.parse::<i64>() {
                        Ok(id) if id < 0 => {
                            match self.tickets.get(&(plugin.clone(), id)).copied() {
                                Some(real) => self.mob_order(real, &verb, &value),
                                None => Err("cette créature n'est pas apparue".to_string()),
                            }
                        }
                        Ok(id) => self.mob_order(id, &verb, &value),
                        Err(_) => Err("créature invalide".to_string()),
                    };
                    if let Err(why) = done {
                        warn!("[{}] créature : {}", plugin, why);
                    }
                }
                Action::Modify(plugin, kind, name, _, shot) if kind == "shoot" => {
                    // x y z, direction (vx vy vz), vitesse, dégâts, gravité, explosion
                    let v: Vec<f32> = shot
                        .split('\t')
                        .filter_map(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .collect();
                    let done = match v[..] {
                        [x, y, z, dx, dy, dz, speed, damage, gravity, power] => {
                            let d = (dx * dx + dy * dy + dz * dz).sqrt();
                            let name_ok = !name.is_empty()
                                && name.len() <= 64
                                && name.bytes().all(|b| {
                                    b.is_ascii_lowercase()
                                        || b.is_ascii_digit()
                                        || b == b'_'
                                        || b == b':'
                                });
                            if d < 1.0e-4 {
                                Err("direction nulle".to_string())
                            } else if !name_ok {
                                Err("nom de projectile invalide".to_string())
                            } else {
                                let speed = speed.clamp(0.05, 4.0);
                                let cause: &'static str = "un projectile";
                                self.shoot(
                                    &name,
                                    (x, y, z),
                                    (dx / d * speed, dy / d * speed, dz / d * speed),
                                    damage.clamp(0.0, 1000.0),
                                    gravity.clamp(0.0, 1.0),
                                    power.clamp(0.0, 8.0),
                                    None,
                                    cause,
                                )
                                .map(|_| ())
                                .ok_or_else(|| "trop de projectiles en vol".to_string())
                            }
                        }
                        _ => Err("position ou direction invalide".to_string()),
                    };
                    if let Err(why) = done {
                        warn!("[{}] server.entities.shoot(\"{}\") : {}", plugin, name, why);
                    }
                }
                Action::Modify(plugin, kind, name, ticket, place) if kind == "spawn-entity" => {
                    let at: Vec<f32> = place
                        .split('\t')
                        .filter_map(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .collect();
                    self.last_summoned = None;
                    let done = match at[..] {
                        [x, y, z] => self.summon_mob(&name, (x, y, z), false, false),
                        _ => Err("position invalide".to_string()),
                    };
                    // La créature que `spawn` a rendue au plugin prend son identifiant
                    if let (Ok(ticket), Some(id)) = (
                        ticket.parse::<i64>(),
                        self.last_summoned.filter(|id| self.mobs.contains_key(id)),
                    ) {
                        if self.tickets.len() >= 4096 {
                            let alive: HashSet<i64> = self
                                .mobs
                                .keys()
                                .copied()
                                .chain(self.realms_mob_ids())
                                .collect();
                            self.tickets.retain(|_, id| alive.contains(id));
                        }
                        if ticket < 0 && self.tickets.len() < 65536 {
                            self.tickets.insert((plugin.clone(), ticket), id);
                        }
                    }
                    if let Err(why) = done {
                        warn!("[{}] server.entities.spawn(\"{}\") : {}", plugin, name, why);
                    }
                }
                Action::Modify(plugin, kind, name, _, sheet) if kind == "new-block" => {
                    let taken = self
                        .data
                        .as_ref()
                        .map(|d| {
                            d.default_state(&name).is_some()
                                && !crate::block::custom::all()
                                    .iter()
                                    .any(|(b, _)| b.name == name)
                        })
                        .unwrap_or(false);
                    let made = if taken {
                        Err("ce nom est déjà celui d'un bloc du jeu".to_string())
                    } else {
                        crate::block::custom::CustomBlock::parse(&name, &sheet)
                            .and_then(crate::block::custom::define)
                    };
                    match made {
                        Ok(_) => {
                            self.register_custom_items();
                            modified = true;
                            if self.clients.values().any(|c| c.joined) {
                                warn!("[{}] {} créé alors que des joueurs sont en jeu : ils ne le verront qu'à leur prochaine connexion", plugin, name);
                            }
                        }
                        Err(why) => {
                            warn!("[{}] server.blocks.create(\"{}\") : {}", plugin, name, why)
                        }
                    }
                }
                Action::Modify(plugin, kind, name, key, value) => {
                    // Le nom doit désigner quelque chose du jeu : une faute de frappe se voit
                    let full = if name.contains(':') {
                        name.clone()
                    } else {
                        format!("minecraft:{}", name)
                    };
                    let known = match (kind.as_str(), &self.data) {
                        ("item", Some(d)) => d.item(&full).is_some(),
                        ("block", Some(_)) => {
                            self.blocks
                                .as_ref()
                                .map(|b| b.get(&full).is_some())
                                .unwrap_or(true)
                                || crate::block::custom::all()
                                    .iter()
                                    .any(|(b, _)| b.name == full)
                        }
                        _ => true,
                    };
                    let done = match (known, kind.as_str()) {
                        (false, "item") => Err(format!("objet inconnu « {} »", name)),
                        (false, _) => Err(format!("bloc inconnu « {} »", name)),
                        (true, "item") => crate::item::overrides::set(&name, &key, &value),
                        (true, _) => crate::block::overrides::set(&name, &key, &value),
                    };
                    match done {
                        Ok(()) => modified = true,
                        Err(why) => warn!(
                            "[{}] {}.modify : {}",
                            plugin,
                            if kind == "item" {
                                "server.items"
                            } else {
                                "server.blocks"
                            },
                            why
                        ),
                    }
                }
                Action::SetMotd(m) => {
                    self.motd = crate::log::clean(&m, 64);
                    self.update_pong();
                }
                Action::Kick(name, reason) => {
                    let addr = self
                        .clients
                        .iter()
                        .find(|(_, c)| c.name.as_deref() == Some(name.as_str()))
                        .map(|(a, _)| *a);
                    if let Some(a) = addr {
                        info!("{} est expulsé : {}", name, crate::log::clean(&reason, 200));
                        self.kick(&a, &reason);
                    }
                }
                Action::Stop => self.running = false,
                Action::PlayerSet(name, key, value) => {
                    let addr = match self.addr_of(&name) {
                        Some(a) => a,
                        None => continue,
                    };
                    if let ("menu", LVal::Str(id)) = (key.as_str(), &value) {
                        self.open_menu(&addr, id);
                        continue;
                    }
                    if let ("world", LVal::Str(world)) = (key.as_str(), &value) {
                        if !self.move_player(&addr, world, None) {
                            warn!("Plugin : {} ne peut pas aller dans le monde « {} » (il n'est pas ouvert)", name, crate::log::clean(world, 64));
                        }
                        continue;
                    }
                    // joueur:damage(n) : un coup comme un autre (armure, effets, écouteurs)
                    if let ("damage", LVal::Num(amount)) = (key.as_str(), &value) {
                        if amount.is_finite() && *amount > 0.0 {
                            self.hurt(&addr, (*amount).min(1.0e6) as f32, Cause::Plugin);
                        }
                        continue;
                    }
                    if let ("op", LVal::Bool(b)) = (key.as_str(), &value) {
                        self.set_op(&name, *b);
                        continue;
                    }
                    if let ("gamemode", LVal::Num(v)) = (key.as_str(), &value) {
                        self.set_gamemode(&addr, GameMode::from_save_id(*v as i32));
                        continue;
                    }
                    if let ("allow_flight", LVal::Bool(b)) = (key.as_str(), &value) {
                        self.set_allow_flight(&addr, *b);
                        continue;
                    }
                    // joueur:setProperty : une propriété déclarée par server.playerProperties
                    if let (Some(prop), LVal::Num(v)) = (key.strip_prefix("prop:"), &value) {
                        match crate::player::properties::resolve(prop, *v) {
                            Some((index, value)) => self.player_property_changed(&addr, index, value),
                            None => warn!(
                                "[plugin] joueur:setProperty : propriété « {} » non déclarée (server.playerProperties.define)",
                                crate::log::clean(prop, 64)
                            ),
                        }
                        continue;
                    }
                    // Effet : « nom<TAB>niveau<TAB>secondes » ; zéro seconde le retire, « clear » les retire tous
                    if let ("effect", LVal::Str(sheet)) = (key.as_str(), &value) {
                        let parts: Vec<&str> = sheet.split('\t').collect();
                        let (level, seconds) = (
                            parts
                                .get(1)
                                .and_then(|v| v.parse::<f64>().ok())
                                .unwrap_or(0.0),
                            parts
                                .get(2)
                                .and_then(|v| v.parse::<f64>().ok())
                                .unwrap_or(0.0),
                        );
                        match (
                            parts.first().copied(),
                            parts.first().and_then(|w| effects::effect_id(w)),
                        ) {
                            (Some("clear"), _) => {
                                self.clear_effects(&addr, None);
                            }
                            (_, Some(effect)) if seconds * 20.0 >= 1.0 => self.give_effect(
                                &addr,
                                effect,
                                level.clamp(0.0, 255.0) as i32,
                                (seconds * 20.0).min(1.0e9) as u64,
                                true,
                            ),
                            (_, Some(effect)) => {
                                self.clear_effects(&addr, Some(effect));
                            }
                            (other, None) => warn!(
                                "[plugin] effet inconnu : {}",
                                crate::log::clean(other.unwrap_or(""), 64)
                            ),
                        }
                        continue;
                    }
                    let mut attributes = false;
                    let mut tag = None;
                    if let Some(d) = self.clients.get_mut(&addr).and_then(|c| c.data.as_mut()) {
                        match (key.as_str(), &value) {
                            (k, v) if k.starts_with("perm:") => {
                                let node = k[5..].to_string();
                                if crate::permission::groups::valid_node(&node) {
                                    d.permissions.retain(|(n, _)| *n != node);
                                    if let (LVal::Bool(b), true) = (v, d.permissions.len() < 256) {
                                        d.permissions.push((node, *b));
                                    }
                                }
                                // (ses commandes changent peut-être)
                                self.rights_changed(&name);
                                continue;
                            }
                            ("display", LVal::Str(s)) => d.display_name = clean_text(s, 64),
                            ("tag", LVal::Str(s)) => {
                                d.name_tag =
                                    crate::entity::clean_tag(s, crate::entity::NAME_TAG_MAX);
                                tag = Some(d.name_tag.clone());
                            }
                            ("health", LVal::Num(v)) => d.health = *v as f32,
                            ("max_health", LVal::Num(v)) => d.max_health = *v as f32,
                            ("food", LVal::Num(v)) => d.food = *v as f32,
                            ("xp_level", LVal::Num(v)) => {
                                d.xp_level = v.clamp(0.0, 24_791.0) as i32
                            }
                            ("xp_progress", LVal::Num(v)) => d.xp_progress = *v as f32,
                            _ => continue,
                        }
                        d.sanitize();
                        attributes = key != "display" && key != "tag";
                    }
                    // joueur:setNameTag : ceux qui le voient déjà reçoivent le nouveau texte
                    if let Some(text) = tag {
                        self.name_tag_changed(&addr, &text);
                    }
                    if attributes {
                        self.sync_attributes(&addr);
                        // Vie mise à zéro par un plugin : le joueur meurt
                        let dead = self
                            .clients
                            .get(&addr)
                            .and_then(|c| c.data.as_ref())
                            .map(|d| d.is_dead())
                            .unwrap_or(false);
                        if dead {
                            self.die(&addr, Cause::Plugin);
                        }
                    }
                }
                Action::PlayerMessage(name, text) => {
                    if let Some(addr) = self.addr_of(&name) {
                        let text: String = text
                            .chars()
                            .filter(|c| !c.is_control() || *c == '\n')
                            .take(512)
                            .collect();
                        self.send(&addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                    }
                }
                Action::PlayerTeleport(name, x, y, z, look) => {
                    if let Some(addr) = self.addr_of(&name) {
                        if let (Some((yaw, pitch)), Some(c)) = (look, self.clients.get_mut(&addr)) {
                            c.yaw = yaw;
                            c.head_yaw = yaw;
                            c.pitch = pitch;
                        }
                        self.teleport(&addr, (x, y, z));
                    }
                }
                Action::SetBlocks(list) => self.set_blocks_from_plugin(list),
                // (déjà déballée plus haut : un monde visé n'en contient pas un autre)
                Action::In(_, _) => {}
                Action::Npc(owner, order) => self.npc_order(owner, order),
                Action::PlayerGive(name, item, count) => {
                    let ench = Self::plugin_ench(&item);
                    let (item, label) = Self::plugin_item(&item);
                    if let (Some(addr), Some(id)) = (self.addr_of(&name), self.item_id(item)) {
                        if label == 0 && ench.is_empty() {
                            self.add_item(&addr, id, count);
                        } else {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.inv_touched = true;
                                c.inv.add_kind(
                                    inventory::ItemStack {
                                        label,
                                        ench,
                                        ..inventory::ItemStack::new(id, 0, 0)
                                    },
                                    count as u32,
                                );
                            }
                            self.send_inventory(&addr);
                        }
                    }
                }
                Action::PlayerCooldown(name, category, ticks) => {
                    if let Some(addr) = self.addr_of(&name) {
                        if !self
                            .refused_extras
                            .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
                        {
                            self.send(
                                &addr,
                                bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                                &bedrock::item_cooldown(&category, ticks),
                            );
                        }
                    }
                }
                Action::PlayerHand(name, item, count) => {
                    if let Some(addr) = self.addr_of(&name) {
                        // (un objet inconnu laisse la main telle quelle ; vide : la main se vide)
                        let ench = Self::plugin_ench(&item);
                        let (item, label) = Self::plugin_item(&item);
                        let id = if item.is_empty() {
                            Some(0)
                        } else {
                            self.item_id(item)
                        };
                        if let (Some(id), Some(c)) = (id, self.clients.get_mut(&addr)) {
                            c.inv.set_held(id, count);
                            if id != 0 && count > 0 {
                                let slot = (c.inv.selected as usize).min(8);
                                c.inv.main.slots[slot].label = label;
                                c.inv.main.slots[slot].ench = ench;
                            }
                            c.inv_touched = true;
                            self.send_inventory(&addr);
                            self.show_held(&addr);
                        }
                    }
                }
                Action::PlayerFx(name, kind, text, n) => {
                    if let Some(addr) = self.addr_of(&name) {
                        self.player_fx(&addr, &kind, &text, &n);
                    }
                }
                Action::PlayerSave(name) => {
                    if let Some(c) = self.addr_of(&name).and_then(|a| self.clients.get(&a)) {
                        self.store_player(c);
                    }
                }
            }
        }
        self.enter(&back);
        if modified {
            self.refresh_templates();
        }
    }

    /// Après une édition en volume : les joueurs reçoivent les blocs changés, un par un s'ils
    /// sont peu nombreux, sinon par chunks entiers.
    /// Blocs posés par un plugin (`world:setBlock`, `world:setBlocks`). Les états inconnus du
    /// jeu sont ignorés.
    fn set_blocks_from_plugin(&mut self, list: Vec<(i32, i32, i32, u32)>) {
        let mut outcome = Outcome::default();
        let mut linked: Vec<(i32, i32, i32)> = Vec::new();
        let mut placed: Vec<(i32, i32, i32)> = Vec::new();
        let mut chunks: HashSet<(i32, i32)> = HashSet::new();
        for (x, y, z, state) in list {
            let known = self
                .data
                .as_ref()
                .map(|d| d.block_name(state).is_some())
                .unwrap_or(false);
            if !known || self.world.get(x, y, z) == state || !self.world.set(x, y, z, state) {
                continue;
            }
            // (un feu posé par un plugin ou par l'API brûle comme un autre)
            if self.is_fire(state) {
                self.fires.insert((x, y, z));
            }
            outcome.changed += 1;
            placed.push((x, y, z));
            if outcome.changed <= 4096 {
                linked.push((x, y, z));
            }
            chunks.insert((x >> 4, z >> 4));
            if outcome.blocks.len() <= 512 {
                outcome.blocks.push(((x, y, z), state));
            }
        }
        if outcome.changed == 0 {
            return;
        }
        // (barrières, murets, vitres et escaliers posés ou voisins se relient)
        for (p, state) in self.settle_area(&placed) {
            chunks.insert((p.0 >> 4, p.2 >> 4));
            outcome.blocks.push((p, state));
        }
        if outcome.changed > 512 || outcome.blocks.len() > 512 {
            outcome.blocks.clear();
        }
        outcome.chunks = chunks.into_iter().collect();
        self.refresh_after_edit(&outcome);
        for p in linked {
            // (de l'eau ou de la lave posée par un plugin coule, comme avec /setblock)
            self.liquid_neighbours(p);
        }
    }

    /// Après une édition de plugin : envoie les blocs changés, ou les chunks entiers s'ils
    /// sont nombreux.
    fn refresh_after_edit(&mut self, outcome: &Outcome) {
        if !outcome.blocks.is_empty() {
            for ((x, y, z), block) in &outcome.blocks {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(*x, *y, *z, *block),
                    None,
                );
            }
        } else {
            for c in self.clients.values_mut() {
                for chunk in &outcome.chunks {
                    if c.loaded.contains(chunk) && !c.queue.contains(chunk) {
                        c.queue.push_back(*chunk);
                    }
                }
            }
        }
        // Les coffres et fours dont le bloc a disparu perdent leurs données
        if !self.world.tiles.is_empty() {
            let world = &self.world;
            let (data, blocks) = (&self.data, &self.blocks);
            let still_there = |pos: (i32, i32, i32)| {
                let state = world.get(pos.0, pos.1, pos.2);
                match (data, blocks) {
                    (Some(d), Some(b)) => d
                        .block_name(state)
                        .and_then(|n| b.get(n))
                        .map(|b| b.tile().is_some())
                        .unwrap_or(false),
                    _ => true,
                }
            };
            let doomed: Vec<(i32, i32, i32)> = self
                .world
                .tiles
                .positions()
                .into_iter()
                .filter(|p| !still_there(*p))
                .collect();
            for pos in doomed {
                self.unpair_chest(pos);
                self.world.tiles.remove(pos);
            }
        }
    }

    /// Commande tapée en jeu par un joueur (« /set stone », « //set stone »).
    fn run_player_command(&mut self, addr: &SocketAddr, line: &str) {
        let name = match self.clients.get(addr).and_then(|c| c.name.clone()) {
            Some(n) => n,
            None => return,
        };
        let mut parts = line.trim().trim_start_matches('/').split_whitespace();
        let command = match parts.next() {
            Some(c) => c.to_lowercase(),
            None => return,
        };
        if let Some(def) = VanillaCommands::get(&command) {
            if !self.may_run(&name, def) {
                {
                    let text = self.t(addr, "command.no_permission", &[]);
                    self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
                return;
            }
            if self.cfg.debug {
                debug!(
                    "{} lance la commande /{}",
                    name,
                    crate::log::clean(line.trim().trim_start_matches('/'), 200)
                );
            }
            let words = crate::command::tokens(line.trim().trim_start_matches('/'));
            // Règle sendCommandFeedback coupée : seules les erreurs lui reviennent
            let feedback = self.rule_on("sendCommandFeedback");
            let quiet = std::mem::replace(&mut self.quiet_feedback, !feedback);
            self.run_vanilla(Some(*addr), &command, &words[1.min(words.len())..]);
            self.quiet_feedback = quiet;
            return;
        }
        let args: Vec<&str> = parts.take(32).collect();
        if !self.plugins.commands().iter().any(|c| c.0 == command) {
            let text = self.t(
                addr,
                "command.unknown",
                &[crate::log::clean(&command, 32).as_str()],
            );
            self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            return;
        }
        // La permission exigée par le plugin.yml du plugin, si la commande en a une
        if let Some(node) = self.plugins.command_permission(&command) {
            if !self.has_permission(&name, &node) {
                {
                    let text = self.t(addr, "command.no_permission", &[]);
                    self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
                }
                return;
            }
        }
        if self.cfg.debug {
            debug!(
                "{} lance la commande /{} {}",
                name,
                command,
                crate::log::clean(&args.join(" "), 200)
            );
        }
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        self.plugins.run_command_as(&command, &args, Some(&name));
        self.apply_actions();
    }

    /// Heure du monde, en ticks de jeu (20 par seconde).
    fn world_time(&self) -> i64 {
        self.time_frozen
            .unwrap_or_else(|| self.time_base + (self.started.elapsed().as_millis() / 50) as i64)
    }

    /// Fixe l'heure du monde (arrêtée ou non).
    fn set_world_time(&mut self, time: i64) {
        match self.time_frozen.as_mut() {
            Some(frozen) => *frozen = time,
            None => self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64,
        }
    }

    /// La règle `dodaylightcycle` : l'heure avance, ou reste où elle est.
    fn set_daylight_cycle(&mut self, on: bool) {
        let now = self.world_time();
        self.time_frozen = if on { None } else { Some(now) };
        self.set_world_time(now);
    }

    /// Présentation des réponses du serveur dans le tchat : un chevron de couleur en tête
    /// (verte : fait, rouge : refusé, jaune : mode d'emploi, grise : simple information), puis
    /// le texte en clair. Tous les messages de commandes passent par ici : ils se ressemblent.
    fn styled(message: &str) -> String {
        // (déjà mis en forme par un plugin ou par le serveur : laissé tel quel)
        if message.chars().nth(2) == Some('»') || message.starts_with("§r") {
            return message.to_string();
        }
        let (kind, text) = match message {
            m if m.starts_with("§c") => (
                if m[3..].trim_start().starts_with("Usage") {
                    'e'
                } else {
                    'c'
                },
                &m[3..],
            ),
            m if m.starts_with("§7") => ('7', &m[3..]),
            m if m.starts_with("§a") => ('a', &m[3..]),
            m if m.starts_with("§e") => ('e', &m[3..]),
            m => ('a', m),
        };
        let body = match kind {
            'c' => "§c",
            '7' => "§7",
            'e' => "§7",
            _ => "§f",
        };
        // Mode d'emploi : la commande elle-même ressort en blanc
        let text = match (kind, text.split_once(": ")) {
            ('e', Some((label, usage))) if label.trim_end().ends_with("Usage") => {
                format!("{}: §f{}", label, usage)
            }
            _ => text.to_string(),
        };
        format!("§{}» §r{}{}", kind, body, text)
    }

    /// Réponse à l'auteur d'une commande : dans son chat, ou dans la console.
    /// Un texte des fichiers de langue (lang/) dans la langue de ce joueur (celle du serveur
    /// s'il n'est pas là, ou si Basalt n'a pas la sienne).
    fn t(&self, addr: &SocketAddr, key: &str, args: &[&str]) -> String {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.as_str())
            .unwrap_or("");
        crate::lang::tr(lang, key, args)
    }

    /// Les joueurs en jeu de tous les mondes (ceux qui reçoivent le tchat) et leur langue.
    fn readers(&self) -> Vec<(SocketAddr, String)> {
        self.everyone()
            .into_iter()
            .filter(|(_, _, c)| {
                c.stage == Stage::InGame && c.protocol >= crate::versions::MIN_PROTOCOL
            })
            .map(|(_, a, c)| (*a, c.lang.clone()))
            .collect()
    }

    /// Un message des fichiers de langue à tous les joueurs, chacun dans sa langue.
    fn broadcast_tr(&mut self, key: &str, args: &[String]) {
        let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
        let readers: Vec<(SocketAddr, String)> = self
            .readers()
            .into_iter()
            .map(|(a, lang)| (a, crate::lang::tr(&lang, key, &args)))
            .collect();
        for (a, text) in readers {
            self.send(&a, bedrock::ID_TEXT, &bedrock::text_raw(&text));
        }
    }

    /// Une phrase écrite en français dans le code, envoyée à un joueur dans sa langue.
    fn say(&mut self, addr: &SocketAddr, french: &str) {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        self.send(
            addr,
            bedrock::ID_TEXT,
            &bedrock::text_raw(&crate::lang::phrase(&lang, french)),
        );
    }

    fn reply(&mut self, sender: Option<SocketAddr>, message: &str) {
        // Les réponses sont écrites en français dans le code : chacun les lit dans sa langue
        // (la console, dans celle du serveur), voir `lang::phrase`
        let lang = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        let message = &crate::lang::phrase(&lang, message);
        // (réponse à un bloc de commande : gardée pour son dernier résultat)
        if sender.is_none() {
            if let Some(out) = self.cmd_output.as_mut() {
                if out.len() < 64 {
                    out.push(message.to_string());
                }
                return;
            }
        }
        match sender {
            Some(_) if self.quiet_feedback && !message.starts_with("§c") => {}
            Some(addr) => self.send(
                &addr,
                bedrock::ID_TEXT,
                &bedrock::text_raw(&Self::styled(message)),
            ),
            None => {
                // Sans les codes de couleur du jeu
                let mut plain = String::new();
                let mut skip = false;
                for c in message.chars() {
                    if skip {
                        skip = false;
                    } else if c == '§' {
                        skip = true;
                    } else {
                        plain.push(c);
                    }
                }
                info!("{}", plain);
            }
        }
    }

    /// Joueurs désignés par un argument : un pseudo, ou un sélecteur (`@a`, `@p`, `@r`, `@s`,
    /// `@e`) avec ses filtres entre crochets (voir `command::selector`).
    fn targets(&self, sender: Option<SocketAddr>, word: &str) -> Vec<SocketAddr> {
        let in_game = |c: &Client| c.joined && c.stage == Stage::InGame;
        let Some(sel) = crate::command::selector::parse(word) else {
            return self
                .clients
                .iter()
                .filter(|(_, c)| {
                    in_game(c)
                        && c.name
                            .as_deref()
                            .map(|n| n.eq_ignore_ascii_case(word))
                            .unwrap_or(false)
                })
                .map(|(a, _)| *a)
                .collect();
        };
        let origin = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| c.pos)
            .or(self.cmd_origin)
            .unwrap_or_else(|| self.spawn_point());
        let candidates = self
            .clients
            .iter()
            .filter(|(_, c)| in_game(c))
            .map(|(a, c)| crate::command::selector::Candidate {
                id: *a,
                name: c.name.as_deref().unwrap_or(""),
                pos: c.pos,
                mode: c.mode,
                level: c.data.as_ref().map(|d| d.xp_level).unwrap_or(0),
                is_sender: Some(*a) == sender,
            })
            .collect();
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        crate::command::selector::pick(&sel, candidates, origin, |n| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        })
    }

    /// Texte tapé par celui qui lance une commande : comme dans le tchat, les codes de
    /// couleur (`§`) sont réservés aux opérateurs et à la console.
    fn plain_for(&self, sender: Option<SocketAddr>, text: &str) -> String {
        match sender {
            Some(a) if !self.op_at(&a) => text.replace('§', ""),
            _ => text.to_string(),
        }
    }

    /// Pseudo du joueur à cette adresse (vide avant le login).
    fn name_at(&self, addr: &SocketAddr) -> String {
        self.clients
            .get(addr)
            .and_then(|c| c.name.clone())
            .unwrap_or_default()
    }

    /// Change le mode de jeu d'un joueur et l'en informe. Faux si un plugin s'y oppose.
    fn set_gamemode(&mut self, addr: &SocketAddr, mode: GameMode) -> bool {
        let out = self.fire(
            "PlayerGameModeChangeEvent",
            vec![
                ("player", self.name_json(addr)),
                ("newGamemode", Json::Num(mode.save_id() as f64)),
            ],
        );
        if cancelled(&out) {
            return false;
        }
        match self.clients.get_mut(addr) {
            Some(c) => {
                c.mode = mode;
                c.fall_peak = None;
            }
            None => return false,
        }
        self.send(
            addr,
            bedrock::ID_SET_PLAYER_GAME_TYPE,
            &bedrock::set_time(mode.bedrock_id()),
        );
        self.send_abilities(addr);
        true
    }

    /// Envoie au jeu ses capacités : mode de jeu, opérateur, vol permis par un plugin.
    fn send_abilities(&mut self, addr: &SocketAddr) {
        let Some((id, mode, fly, flying)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.mode, c.allow_flight, c.flying))
        else {
            return;
        };
        let op = self.is_op(&self.name_at(addr));
        self.send(
            addr,
            bedrock::ID_UPDATE_ABILITIES,
            &bedrock::update_abilities_fly(id, mode, op, fly, flying),
        );
    }

    /// `joueur:setAllowFlight` : vol permis (ou retiré) en survie et en aventure. Retiré en
    /// plein vol, le joueur tombe : sa chute compte à partir de là.
    fn set_allow_flight(&mut self, addr: &SocketAddr, allow: bool) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        if c.allow_flight == allow {
            return;
        }
        c.allow_flight = allow;
        if !allow {
            if c.flying && !c.mode.may_fly() {
                c.flying = false;
                c.fall_peak = None;
            }
        }
        self.send_abilities(addr);
    }

    /// Exécute une commande du jeu pour un joueur (`sender`) ou pour la console (`None`).
    /// Les droits ont déjà été vérifiés.
    fn run_vanilla(&mut self, sender: Option<SocketAddr>, command: &str, args: &[String]) {
        let _t = timings::scope_with(|| format!("Commande /{}", command));
        const NO_TARGET: &str = "§cAucune cible ne correspond au sélecteur";
        if command == "world" {
            let words: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
            let answer = self.world_command(sender, &words);
            return self.reply(sender, &answer);
        }
        if command == "perm" {
            let answer = self.perm_command(args);
            return self.reply(sender, &answer);
        }

        let who = match sender {
            Some(a) => self.name_at(&a),
            None => self
                .cmd_signer
                .clone()
                .unwrap_or_else(|| "Serveur".to_string()),
        };
        let here = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2))
            .or(self.cmd_origin)
            .unwrap_or((0.0, 0.0, 0.0));
        // Un joueur nommé qui se trouve dans un autre monde : `/tp <joueur>` y emmène celui qui
        // tape la commande ; les autres commandes (give, kill, gamemode…) s'exécutent chez lui
        if let Some((world, pos)) = args
            .iter()
            .find_map(|a| self.locate_player(a))
            .filter(|(w, _)| *w != self.realm)
        {
            match sender {
                Some(me) if matches!(command, "tp" | "teleport") && args.len() == 1 => {
                    self.move_player(&me, &world, Some(pos));
                    return self.reply(
                        sender,
                        &format!("Téléporté auprès de {} (monde « {} »)", args[0], world),
                    );
                }
                _ => {
                    self.enter(&world);
                }
            }
        }
        let usage = |s: &mut Self| {
            let text = VanillaCommands::get(command).map(|c| c.usage).unwrap_or("");
            s.reply(sender, &format!("§cErreur de syntaxe. Usage : {}", text));
        };
        let arg = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
        match command {
            "help" => {
                let who = sender.map(|a| self.name_at(&a));
                let mut names: Vec<String> = VanillaCommands::all()
                    .iter()
                    .filter(|c| who.as_deref().map(|n| self.may_run(n, c)).unwrap_or(true))
                    .map(|c| c.usage.split(" | ").next().unwrap_or(c.usage).to_string())
                    .collect();
                names.extend(
                    self.plugins
                        .commands()
                        .into_iter()
                        .map(|c| format!("/{}", c.0)),
                );
                self.reply(
                    sender,
                    &format!("§2--- Aide : {} commandes ---", names.len()),
                );
                for line in names.chunks(4) {
                    self.reply(sender, &line.join("§7  ·  §f"));
                }
            }
            "list" => {
                // (un joueur ordinaire ne voit pas les joueurs rendus invisibles)
                let staff = sender.is_none_or(|a| self.op_at(&a));
                let p = if staff {
                    self.players()
                } else {
                    self.listed_players()
                };
                self.reply(
                    sender,
                    &format!(
                        "Il y a {}/{} joueurs en ligne :",
                        p.len(),
                        self.cfg.max_players
                    ),
                );
                self.reply(sender, &p.join(", "));
            }
            "me" => {
                let text = self.plain_for(sender, &crate::log::clean(&args.join(" "), 256));
                self.broadcast_all(
                    bedrock::ID_TEXT,
                    &bedrock::text_raw(&format!("* {} {}", who, text)),
                );
            }
            "say" => {
                let text = crate::log::clean(&args.join(" "), 256);
                info!("[{}] {}", who, text);
                self.broadcast_all(
                    bedrock::ID_TEXT,
                    &bedrock::text_raw(&format!("[{}] {}", who, text)),
                );
            }
            "tell" | "msg" | "w" => {
                // (un joueur invisible ne répond pas présent : ni par son pseudo, ni par @a)
                let mut targets = self.targets(sender, arg(0));
                targets.retain(|t| !self.unseen_by(sender, t));
                let text = self.plain_for(
                    sender,
                    &crate::log::clean(&args.get(1..).unwrap_or(&[]).join(" "), 256),
                );
                if args.len() < 2 {
                    usage(self);
                } else if targets.is_empty() {
                    self.reply(sender, NO_TARGET);
                } else {
                    for t in targets {
                        let to = self.name_at(&t);
                        self.say(&t, &format!("§7§o{} vous chuchote : {}", who, text));
                        self.reply(sender, &format!("§7§oVous chuchotez à {} : {}", to, text));
                    }
                }
            }
            "gamemode" => {
                let mode = match arg(0).to_lowercase().as_str() {
                    // « default » : le mode du serveur (server.properties)
                    "default" | "d" | "5" => {
                        GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival)
                    }
                    other => match GameMode::parse(other) {
                        Some(m) => m,
                        None => return usage(self),
                    },
                };
                let targets = if args.len() > 1 {
                    self.targets(sender, arg(1))
                } else {
                    sender.into_iter().collect()
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let label = mode.label();
                for t in targets {
                    if !self.set_gamemode(&t, mode) {
                        continue;
                    }
                    let mode = label;
                    if Some(t) == sender {
                        self.reply(
                            sender,
                            &format!("Votre mode de jeu a été mis à jour : {}", mode),
                        );
                    } else {
                        let name = self.name_at(&t);
                        self.say(
                            &t,
                            &format!("Votre mode de jeu a été mis à jour : {}", mode),
                        );
                        self.reply(
                            sender,
                            &format!("Mode de jeu de {} défini sur {}", name, mode),
                        );
                    }
                }
            }
            "give" => {
                let targets = self.targets(sender, arg(0));
                let count: u16 = match args.get(2) {
                    Some(c) => match c.parse::<u16>() {
                        Ok(n) if (1..=32767).contains(&n) => n.min(2304),
                        _ => return usage(self),
                    },
                    None => 1,
                };
                let item = arg(1).to_lowercase();
                let id = match self.item_id(&item) {
                    Some(id) if args.len() >= 2 => id,
                    _ if args.len() < 2 => return usage(self),
                    _ => {
                        return self.reply(
                            sender,
                            &format!("§cObjet inconnu : {}", crate::log::clean(&item, 64)),
                        )
                    }
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                // Variante : un numéro, ou pour une potion son nom (« poison », « strong_healing »)
                let potion = item.trim_start_matches("minecraft:").ends_with("potion");
                let meta: u16 = match args.get(3) {
                    Some(w) => match w
                        .parse::<u16>()
                        .ok()
                        .or_else(|| potion.then(|| crate::item::potion::potion_id(w)).flatten())
                    {
                        Some(m) => m,
                        None => {
                            return self.reply(
                                sender,
                                &format!("§cVariante inconnue : {}", crate::log::clean(w, 64)),
                            )
                        }
                    },
                    None => 0,
                };
                for t in targets {
                    if let Some(c) = self.clients.get_mut(&t) {
                        c.inv_touched = true;
                        c.inv.add_kind(
                            inventory::ItemStack {
                                id,
                                count: 0,
                                net_id: 0,
                                meta,
                                damage: 0,
                                ench: Default::default(),
                                label: 0,
                            },
                            count as u32,
                        );
                    }
                    self.send_inventory(&t);
                    let name = self.name_at(&t);
                    let what = if potion && meta > 0 {
                        format!(
                            "{} ({})",
                            item.trim_start_matches("minecraft:"),
                            crate::item::potion::potion_name(meta)
                        )
                    } else {
                        item.trim_start_matches("minecraft:").to_string()
                    };
                    self.reply(sender, &format!("{} a reçu {} * {}", name, what, count));
                }
            }
            "enchant" => {
                // Enchante l'objet tenu en main (niveau 0 : retire l'enchantement)
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(
                        sender,
                        if args.is_empty() {
                            "§cUsage : /enchant <joueur> <enchantement> [niveau]"
                        } else {
                            NO_TARGET
                        },
                    );
                }
                let Some((id, max)) = args
                    .get(1)
                    .and_then(|w| crate::item::enchant::enchant_of(w))
                else {
                    return self.reply(
                        sender,
                        &format!(
                            "§cEnchantement inconnu : {}",
                            crate::log::clean(args.get(1).map(|w| w.as_str()).unwrap_or(""), 64)
                        ),
                    );
                };
                let level = match args.get(2).map(|w| w.parse::<u8>()) {
                    None => 1,
                    Some(Ok(l)) if l <= max => l,
                    _ => {
                        return self.reply(
                            sender,
                            &format!(
                                "§cLe niveau va de 0 à {} pour {}",
                                max,
                                crate::item::enchant::enchant_name(id)
                            ),
                        )
                    }
                };
                let mut done = 0;
                let mut refused: Option<String> = None;
                for addr in targets {
                    let items = self.data.clone();
                    let changed = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            let slot = (c.inv.selected as usize).min(8);
                            let stack = &mut c.inv.main.slots[slot];
                            // (enchantements réels : ceux d'un bouclier décoré sont dans sa variante)
                            let whole = *stack;
                            let before = crate::item::banner::enchants_of(stack);
                            // Les règles du jeu : l'enchantement doit aller sur cet objet, et ne pas
                            // en exclure un qu'il porte déjà (les objets de plugins acceptent tout)
                            let full = items
                                .as_ref()
                                .and_then(|d| d.item_by_id(stack.id))
                                .map(|def| def.name.clone())
                                .unwrap_or_default();
                            let short = full.trim_start_matches("minecraft:");
                            let vanilla =
                                full.starts_with("minecraft:") && self.cfg.vanilla.enchant_rules;
                            let clash = before
                                .list()
                                .into_iter()
                                .map(|(other, _)| other)
                                .find(|&other| crate::item::enchant::conflict(id, other));
                            if stack.is_empty() {
                                refused = Some("§cIl ne tient rien en main".into());
                            } else if crate::item::banner::is_banner(stack.id) {
                                refused = Some("§cUne bannière ne s'enchante pas".into());
                            } else if level > 0 && vanilla && !crate::item::enchant::fits(id, short)
                            {
                                refused = Some(format!(
                                    "§c{} ne va pas sur {}",
                                    crate::item::enchant::enchant_name(id),
                                    short
                                ));
                            } else if let Some(other) = clash.filter(|_| level > 0) {
                                refused = Some(format!(
                                    "§c{} ne va pas avec {}, déjà sur l'objet",
                                    crate::item::enchant::enchant_name(id),
                                    crate::item::enchant::enchant_name(other)
                                ));
                            } else if level > 0 && before.level(id) == 0 && before.list().len() >= 5
                            {
                                refused = Some("§cCet objet porte déjà cinq enchantements".into());
                            } else {
                                *stack = crate::item::banner::with_enchants(
                                    *stack,
                                    before.with(id, level),
                                );
                                // (un bouclier décoré ne garde que solidité, raccommodage et disparition)
                                if crate::item::banner::enchants_of(stack).level(id) != level {
                                    refused = Some(format!(
                                        "§c{} ne va pas sur {}",
                                        crate::item::enchant::enchant_name(id),
                                        short
                                    ));
                                }
                            }
                            c.inv_touched |= *stack != whole;
                            *stack != whole
                        }
                        None => false,
                    };
                    if changed {
                        done += 1;
                        self.send_inventory(&addr);
                        self.show_held(&addr);
                    }
                }
                let name = crate::item::enchant::enchant_name(id);
                self.reply(sender, &if done == 0 { refused.unwrap_or_else(|| "§cRien n'a changé : l'objet porte déjà cet enchantement à ce niveau".to_string()) } else { format!("{} {} sur l'objet tenu par {} joueur(s)", name, level, done) });
            }
            "unbreakable" => {
                // L'objet tenu en main ne s'use plus (false : il s'use de nouveau)
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(
                        sender,
                        if args.is_empty() {
                            "§cUsage : /unbreakable <joueur> [true|false]"
                        } else {
                            NO_TARGET
                        },
                    );
                }
                let on = match args.get(1).map(|w| w.to_lowercase()) {
                    None => true,
                    Some(w) if w == "true" || w == "1" || w == "on" => true,
                    Some(w) if w == "false" || w == "0" || w == "off" => false,
                    Some(_) => {
                        return self.reply(sender, "§cUsage : /unbreakable <joueur> [true|false]")
                    }
                };
                let mut done = 0;
                for addr in targets {
                    let changed = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            let slot = (c.inv.selected as usize).min(8);
                            let stack = &mut c.inv.main.slots[slot];
                            if stack.is_empty() {
                                false
                            } else {
                                let label = crate::item::label::with_unbreakable(stack.label, on);
                                let changed = label != stack.label;
                                stack.label = label;
                                c.inv_touched |= changed;
                                changed
                            }
                        }
                        None => false,
                    };
                    if changed {
                        done += 1;
                        self.send_inventory(&addr);
                        self.show_held(&addr);
                    }
                }
                let what = if on {
                    "incassable"
                } else {
                    "de nouveau cassable"
                };
                self.reply(
                    sender,
                    &if done == 0 {
                        "§cRien n'a changé (main vide, ou objet déjà dans cet état)".to_string()
                    } else {
                        format!("Objet tenu rendu {} pour {} joueur(s)", what, done)
                    },
                );
            }
            "effect" => {
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, if args.is_empty() { "§cUsage : /effect <joueur> <effet|clear> [secondes] [niveau] [true : sans particules]" } else { NO_TARGET });
                }
                let word = args.get(1).map(|w| w.to_lowercase()).unwrap_or_default();
                if word == "clear" || word.is_empty() {
                    // « /effect joueur clear » (tous) ou « /effect joueur clear effet »
                    let only = match args.get(2) {
                        Some(w) => match effects::effect_id(w) {
                            Some(id) => Some(id),
                            None => {
                                return self.reply(
                                    sender,
                                    &format!("§cEffet inconnu : {}", crate::log::clean(w, 64)),
                                )
                            }
                        },
                        None => None,
                    };
                    for t in targets {
                        let n = self.clear_effects(&t, only);
                        let name = self.name_at(&t);
                        self.reply(sender, &format!("{} effet(s) retiré(s) à {}", n, name));
                    }
                    return;
                }
                let Some(effect) = effects::effect_id(&word) else {
                    return self.reply(sender, &format!("§cEffet inconnu : {} (speed, slowness, haste, strength, regeneration, poison, night_vision…)", crate::log::clean(&word, 64)));
                };
                let number = |i: usize, default: i64, max: i64| match args.get(i) {
                    Some(w) => w.parse::<i64>().ok().filter(|n| (0..=max).contains(n)),
                    None => Some(default),
                };
                let (Some(seconds), Some(level)) = (number(2, 30, 1_000_000), number(3, 0, 255))
                else {
                    return self.reply(
                        sender,
                        "§cLes secondes vont de 0 à 1000000 et le niveau de 0 à 255",
                    );
                };
                let hidden = args
                    .get(4)
                    .map(|w| w.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                for t in targets {
                    let name = self.name_at(&t);
                    if seconds == 0 {
                        // (zéro seconde : l'effet est retiré, comme dans le jeu)
                        self.clear_effects(&t, Some(effect));
                        self.reply(
                            sender,
                            &format!("Effet {} retiré à {}", effects::effect_name(effect), name),
                        );
                    } else {
                        self.give_effect(&t, effect, level as i32, seconds as u64 * 20, !hidden);
                        self.reply(
                            sender,
                            &format!(
                                "Effet {} (niveau {}) donné à {} pour {} s",
                                effects::effect_name(effect),
                                level + 1,
                                name,
                                seconds
                            ),
                        );
                    }
                }
            }
            "clear" => {
                let targets = if args.is_empty() {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let only = match args.get(1) {
                    Some(item) => match self.item_id(&item.to_lowercase()) {
                        Some(id) => Some(id),
                        None => {
                            return self.reply(
                                sender,
                                &format!("§cObjet inconnu : {}", crate::log::clean(item, 64)),
                            )
                        }
                    },
                    None => None,
                };
                for t in targets {
                    let mut removed = 0u32;
                    if let Some(c) = self.clients.get_mut(&t) {
                        c.inv_touched = true;
                        for slot in c
                            .inv
                            .main
                            .slots
                            .iter_mut()
                            .chain(c.inv.armor.slots.iter_mut())
                            .chain(c.inv.offhand.slots.iter_mut())
                        {
                            if slot.count > 0 && only.map(|id| id == slot.id).unwrap_or(true) {
                                removed += slot.count as u32;
                                *slot = crate::item::ItemStack::default();
                            }
                        }
                    }
                    self.send_inventory(&t);
                    let name = self.name_at(&t);
                    self.reply(
                        sender,
                        &format!(
                            "Inventaire de {} vidé : {} objet(s) retiré(s)",
                            name, removed
                        ),
                    );
                }
            }
            "setblock" | "fill" => {
                let fill = command == "fill";
                let from = match crate::command::position(args, 0, here) {
                    Some(p) => p,
                    None => return usage(self),
                };
                let to = if fill {
                    match crate::command::position(args, 3, here) {
                        Some(p) => p,
                        None => return usage(self),
                    }
                } else {
                    from
                };
                let block = match parse_pattern(self.data.as_deref(), arg(if fill { 6 } else { 3 }))
                {
                    Ok(b) if b.len() == 1 => b[0],
                    Ok(_) => return usage(self),
                    Err(e) => return self.reply(sender, &format!("§c{}", e)),
                };
                let cell = |p: (f32, f32, f32)| {
                    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
                };
                let (a, b) = (cell(from), cell(to));
                let (lo, hi) = (
                    (a.0.min(b.0), a.1.min(b.1), a.2.min(b.2)),
                    (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)),
                );
                if lo.1 < -64 || hi.1 > 319 {
                    return self.reply(
                        sender,
                        "§cImpossible de placer des blocs en dehors du monde",
                    );
                }
                let volume =
                    (hi.0 - lo.0 + 1) as i64 * (hi.1 - lo.1 + 1) as i64 * (hi.2 - lo.2 + 1) as i64;
                if volume > 32768 {
                    return self.reply(
                        sender,
                        &format!("§cTrop de blocs dans la zone indiquée ({} > 32768)", volume),
                    );
                }
                let mut changed: Vec<((i32, i32, i32), u32)> = Vec::new();
                let mut chunks: Vec<(i32, i32)> = Vec::new();
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            if self.world.get(x, y, z) != block && self.world.set(x, y, z, block) {
                                changed.push(((x, y, z), block));
                                if !chunks.contains(&(x >> 4, z >> 4)) {
                                    chunks.push((x >> 4, z >> 4));
                                }
                            }
                        }
                    }
                }
                let count = changed.len();
                // Comme dans le jeu, barrières, murets, vitres et escaliers posés (et leurs
                // voisins) se relient
                let cells: Vec<(i32, i32, i32)> = changed.iter().map(|(p, _)| *p).collect();
                for (p, state) in self.settle_area(&cells) {
                    if !chunks.contains(&(p.0 >> 4, p.2 >> 4)) {
                        chunks.push((p.0 >> 4, p.2 >> 4));
                    }
                    changed.push((p, state));
                }
                let outcome = Outcome {
                    changed: count,
                    blocks: if changed.len() <= 512 {
                        changed
                    } else {
                        Vec::new()
                    },
                    chunks,
                };
                if count > 0 {
                    self.refresh_after_edit(&outcome);
                }
                match (fill, count) {
                    (_, 0) if !fill => self.reply(sender, "§cLe bloc n'a pas pu être placé"),
                    (false, _) => self.reply(sender, "Bloc placé"),
                    (true, n) => self.reply(sender, &format!("{} blocs remplis", n)),
                }
            }
            "gamerule" => self.gamerule_command(sender, args),
            "function" => self.function_command(sender, args),
            "difficulty" => {
                // Sans argument : la difficulté actuelle
                if arg(0).is_empty() {
                    let d = self.cfg.difficulty;
                    return self.reply(
                        sender,
                        &format!("Difficulté : {} ({})", d.label(), d.name()),
                    );
                }
                let Some(d) = Difficulty::parse(arg(0)) else {
                    return self.reply(
                        sender,
                        "§cDifficulté inconnue : peaceful, easy, normal ou hard (ou 0 à 3)",
                    );
                };
                self.set_difficulty(d);
                self.reply(
                    sender,
                    &format!("Difficulté réglée sur {} ({})", d.label(), d.name()),
                );
            }
            "weather" => {
                if arg(0) == "query" {
                    let left = self.weather.until.saturating_sub(self.tick) / 20;
                    return self.reply(
                        sender,
                        &format!(
                            "Météo : {} (encore {} s{})",
                            self.weather.sky.name(),
                            left,
                            if self.cfg.weather_cycle {
                                ""
                            } else {
                                ", cycle naturel arrêté"
                            }
                        ),
                    );
                }
                let Some(sky) = weather::Sky::parse(arg(0)) else {
                    return usage(self);
                };
                // (durée en secondes, comme dans le jeu ; sans durée, une durée naturelle)
                let span = match args.get(1).map(|w| w.parse::<u64>()) {
                    None => None,
                    Some(Ok(seconds)) if (1..=1_000_000).contains(&seconds) => Some(seconds * 20),
                    _ => {
                        return self
                            .reply(sender, "§cLa durée se donne en secondes, de 1 à 1 000 000")
                    }
                };
                self.set_weather(sky, span);
                self.reply(sender, &format!("Météo : {}", sky.name()));
            }
            "time" => {
                let now = self.world_time();
                let wanted = match (arg(0), args.get(1)) {
                    ("query", _) => {
                        return self.reply(
                            sender,
                            &format!("L'heure du jour est {}", now.rem_euclid(24000)),
                        )
                    }
                    ("set", Some(w)) => crate::command::time_of(w),
                    ("add", Some(w)) => w
                        .parse::<i64>()
                        .ok()
                        .filter(|n| (0..=i32::MAX as i64).contains(n))
                        .map(|n| now + n),
                    _ => None,
                };
                match wanted {
                    Some(time) => {
                        self.set_world_time(time);
                        self.broadcast(bedrock::ID_SET_TIME, &bedrock::set_time(time as i32), None);
                        self.reply(sender, &format!("Heure définie sur {}", time));
                    }
                    None => usage(self),
                }
            }
            "tp" | "teleport" => {
                // Formes : <position> | <joueur> | <victime> <position> | <victime> <joueur>
                // (vers un joueur : le message le nomme, plutôt que sa position)
                let mut toward: Option<String> = None;
                let (victims, destination) =
                    if let Some(p) = crate::command::position(args, 0, here) {
                        (sender.into_iter().collect::<Vec<_>>(), Some(p))
                    } else if args.len() == 1 {
                        let target = self.targets(sender, arg(0)).first().copied();
                        toward = target.map(|a| self.name_at(&a));
                        let to = target
                            .and_then(|a| self.clients.get(&a))
                            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2));
                        (sender.into_iter().collect(), to)
                    } else if args.len() >= 4 {
                        (
                            self.targets(sender, arg(0)),
                            crate::command::position(args, 1, here),
                        )
                    } else if args.len() == 2 {
                        // Un joueur (ou plusieurs : @a) auprès d'un autre
                        let target = self.targets(sender, arg(1)).first().copied();
                        toward = target.map(|a| self.name_at(&a));
                        let to = target
                            .and_then(|a| self.clients.get(&a))
                            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2));
                        (self.targets(sender, arg(0)), to)
                    } else {
                        return usage(self);
                    };
                let destination = match destination {
                    Some(d) => d,
                    None => return self.reply(sender, NO_TARGET),
                };
                if victims.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for v in victims {
                    let name = self.name_at(&v);
                    self.teleport(&v, (destination.0, destination.1 + 1.62, destination.2));
                    let text = match &toward {
                        Some(to) => format!("{} téléporté vers {}", name, to),
                        None => format!(
                            "{} téléporté en {:.2}, {:.2}, {:.2}",
                            name, destination.0, destination.1, destination.2
                        ),
                    };
                    self.reply(sender, &text);
                }
            }
            "summon" => {
                // /summon <animal> [x y z] [minecraft:entity_born] : un animal (un petit avec l'événement)
                if args.is_empty() {
                    return usage(self);
                }
                let pos = if args.len() >= 4 {
                    crate::command::position(args, 1, here)
                } else {
                    Some(here)
                };
                let Some(pos) = pos else { return usage(self) };
                let baby = args
                    .iter()
                    .skip(1)
                    .any(|a| a == "minecraft:entity_born" || a == "entity_born");
                let tamed = args
                    .iter()
                    .skip(1)
                    .any(|a| a == "minecraft:on_tame" || a == "on_tame");
                // (la foudre n'est pas une créature : elle tombe, et c'est tout)
                if arg(0).trim_start_matches("minecraft:") == "lightning_bolt" {
                    self.strike((
                        pos.0.floor() as i32,
                        pos.1.floor() as i32,
                        pos.2.floor() as i32,
                    ));
                    return self.reply(sender, "Objet invoqué : lightning_bolt");
                }
                match self.summon_mob(arg(0), pos, baby, tamed) {
                    Ok(()) => self.reply(
                        sender,
                        &format!(
                            "Objet invoqué : {}",
                            arg(0).trim_start_matches("minecraft:")
                        ),
                    ),
                    Err(e) => self.reply(sender, &format!("§c{}", e)),
                }
            }
            "locate" => {
                use crate::world::structures::{self as st, Target};
                use std::sync::atomic::Ordering;
                let (mode, name) = (arg(0).to_ascii_lowercase(), arg(1).to_string());
                if name.is_empty() || (mode != "structure" && mode != "biome") {
                    return usage(self);
                }
                // L'End : ses cités
                if let Some(end) = self.world.generator().end() {
                    if mode != "structure" || name.trim_start_matches("minecraft:") != "end_city" {
                        return self.reply(sender, "§cDans l'End, seule la recherche des cités est possible : /locate structure end_city");
                    }
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match end.locate_city(x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            format!("La cité de l'End la plus proche se trouve en {}, {}, {} (à {} blocs)", px, py, pz, d)
                        }
                        None => "§cAucune cité de l'End dans un rayon de 12 000 blocs".to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                // Le Nether : ses forteresses et ses bastions
                let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                let nether_kind = match short.as_str() {
                    "fortress" | "nether_fortress" => Some(true),
                    "bastion_remnant" | "bastion" => Some(false),
                    _ => None,
                };
                if let Some(nether) = self.world.generator().nether().filter(|_| {
                    mode == "structure"
                        && matches!(short.as_str(), "ruined_portal" | "ruined_portal_nether")
                }) {
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match nether.locate_portal(x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            format!("Le portail en ruine le plus proche se trouve en {}, {}, {} (à {} blocs)", px, py, pz, d)
                        }
                        None => "§cAucun portail en ruine à proximité".to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                if let Some(nether) = self.world.generator().nether() {
                    let Some(fortress) = nether_kind.filter(|_| mode == "structure") else {
                        return self.reply(sender, "§cAu Nether, seuls les forteresses, les bastions et les portails en ruine se cherchent : /locate structure fortress | bastion_remnant | ruined_portal");
                    };
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match nether.locate(fortress, x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            let what = if fortress {
                                "La forteresse la plus proche se trouve"
                            } else {
                                "Le vestige de bastion le plus proche se trouve"
                            };
                            format!("{} en {}, {}, {} (à {} blocs)", what, px, py, pz, d)
                        }
                        None => "§cAucune structure de ce type dans un rayon de 10 000 blocs"
                            .to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                if nether_kind.is_some() && mode == "structure" {
                    return self.reply(
                        sender,
                        "§cLes forteresses et les bastions se cherchent depuis le Nether",
                    );
                }
                if self.world.generator().vanilla().is_none() {
                    return self.reply(
                        sender,
                        "§cCe monde n'a ni structures ni biomes du jeu (terrain plat ou de plugin)",
                    );
                }
                enum Wanted {
                    Structure(Target),
                    Biome(crate::world::vanilla::B),
                }
                let wanted = if mode == "structure" {
                    match Target::parse(&name) {
                        Some(t) => Wanted::Structure(t),
                        None if name.trim_start_matches("minecraft:") == "end_city" => {
                            return self
                                .reply(sender, "§cLes cités de l'End se cherchent depuis l'End");
                        }
                        None if st::NOT_GENERATED
                            .contains(&name.trim_start_matches("minecraft:")) =>
                        {
                            return self.reply(
                                sender,
                                &format!(
                                    "§cBasalt ne génère pas encore cette structure : {}",
                                    name
                                ),
                            );
                        }
                        None => {
                            return self.reply(sender, &format!("§cStructure inconnue : {}", name))
                        }
                    }
                } else {
                    let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                    match crate::world::vanilla::B::ALL
                        .iter()
                        .find(|b| b.name() == short)
                    {
                        Some(b) => Wanted::Biome(*b),
                        None => return self.reply(sender, &format!("§cBiome inconnu : {}", name)),
                    }
                };
                // La recherche peut parcourir des milliers de positions : sur un fil à part,
                // le résultat arrive quelques instants plus tard
                if self.locate_busy.load(Ordering::Relaxed) >= 4 {
                    return self.reply(
                        sender,
                        "§cTrop de recherches en cours, réessayez dans un instant",
                    );
                }
                self.locate_busy.fetch_add(1, Ordering::Relaxed);
                let (view, tx, busy) = (
                    self.world.view(),
                    self.locate_tx.clone(),
                    self.locate_busy.clone(),
                );
                let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                let spawned = std::thread::Builder::new().name("locate".into()).spawn(move || {
                    crate::utils::lower_thread_priority();
                    let message = match (view.vanilla(), wanted) {
                        (Some(v), Wanted::Structure(t)) => match st::locate(v, t, x, z) {
                            Some((px, py, pz)) => {
                                let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2)).sqrt().round();
                                format!("{} {} en {}, {}, {} (à {} blocs)", t.label(), t.verb(), px, py, pz, d)
                            }
                            None => "§cAucune structure de ce type dans un rayon de 10 000 blocs".to_string(),
                        },
                        (Some(v), Wanted::Biome(b)) => match st::locate_biome(v, b, x, z) {
                            Some((px, py, pz)) => {
                                let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2)).sqrt().round();
                                format!("Le biome {} le plus proche se trouve en {}, {}, {} (à {} blocs)", b.name(), px, py, pz, d)
                            }
                            None => format!("§cAucun biome {} dans un rayon de 6 400 blocs", b.name()),
                        },
                        (None, _) => "§cRecherche impossible sur ce monde".to_string(),
                    };
                    let _ = tx.send((sender, message));
                    busy.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_err() {
                    self.locate_busy.fetch_sub(1, Ordering::Relaxed);
                    self.reply(sender, "§cRecherche impossible pour le moment");
                }
            }
            "kill" => {
                let targets = if args.is_empty() {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    self.hurt(&t, 0.0, Cause::Command);
                    if Some(t) != sender {
                        self.reply(sender, &format!("{} a été tué", name));
                    }
                }
            }
            "itemname" | "lore" => {
                // Nom ou description de l'objet tenu : « /itemname §bLame » ; « /lore ligne 1|ligne 2 »
                // (codes de couleur permis ; sans texte, le nom ou la description est retiré)
                let Some(addr) = sender else {
                    return self.reply(sender, "§cCette commande se tape en jeu, l'objet en main.");
                };
                let text = args.join(" ");
                let done = match self.clients.get_mut(&addr) {
                    Some(c) if !c.inv.held().is_empty() => {
                        let held = c.inv.held();
                        let (old_name, old_lore) =
                            crate::item::label::get(held.label).unwrap_or_default();
                        let label = if command == "itemname" {
                            crate::item::label::intern(&text, &old_lore)
                        } else {
                            let lines: Vec<String> = text
                                .split('|')
                                .map(|l| l.trim().to_string())
                                .filter(|l| !l.is_empty())
                                .collect();
                            crate::item::label::intern(&old_name, &lines)
                        };
                        let slot = (c.inv.selected as usize).min(8);
                        c.inv.main.slots[slot] = inventory::ItemStack { label, ..held };
                        c.inv_touched = true;
                        true
                    }
                    _ => false,
                };
                if !done {
                    return self.reply(sender, "§cPrenez d'abord un objet en main.");
                }
                self.send_inventory(&addr);
                self.reply(
                    sender,
                    if command == "itemname" {
                        "Nom de l'objet changé."
                    } else {
                        "Description de l'objet changée."
                    },
                );
            }
            "xp" => {
                // « /xp 30 » : des points ; « /xp 5L » : des niveaux (« -3L » en retire)
                let word = arg(0).to_ascii_lowercase();
                let levels = word.ends_with('l');
                let amount: Option<i32> = word
                    .trim_end_matches('l')
                    .parse()
                    .ok()
                    .filter(|n: &i32| n.abs() <= 1_000_000);
                let Some(amount) = amount.filter(|n| levels || *n >= 0) else {
                    return self.reply(sender, "§cUsage : /xp <points> [joueur] ou /xp <niveaux>L [joueur] (-3L retire trois niveaux)");
                };
                let targets = if args.len() < 2 {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(1))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    self.command_xp(&t, amount, levels);
                    // (le tintement de l'expérience reçue)
                    if amount > 0 {
                        let at = self
                            .clients
                            .get(&t)
                            .map(|c| c.pos)
                            .unwrap_or((0.0, 0.0, 0.0));
                        self.send(
                            &t,
                            bedrock::ID_LEVEL_EVENT,
                            &bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_ORB, at, 0),
                        );
                        if levels {
                            self.send(
                                &t,
                                bedrock::ID_LEVEL_SOUND_EVENT,
                                &bedrock::level_sound_with(
                                    bedrock::SOUND_LEVELUP,
                                    at,
                                    0x1000_0000,
                                    "",
                                    false,
                                    -1,
                                ),
                            );
                        }
                    }
                    if levels {
                        self.reply(
                            sender,
                            &format!("{} niveau(x) d'expérience donné(s) à {}", amount, name),
                        );
                    } else {
                        self.reply(
                            sender,
                            &format!("{} point(s) d'expérience donné(s) à {}", amount, name),
                        );
                    }
                }
            }
            "kick" => {
                let targets = self.targets(sender, arg(0));
                if args.is_empty() {
                    return usage(self);
                }
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let reason = crate::log::clean(&args[1..].join(" "), 128);
                for t in targets {
                    let name = self.name_at(&t);
                    let message = if reason.is_empty() {
                        "Vous avez été expulsé du jeu".to_string()
                    } else {
                        format!("Vous avez été expulsé du jeu : {}", reason)
                    };
                    self.kick(&t, &message);
                    info!("{} expulsé par {}", name, who);
                    self.reply(sender, &format!("{} a été expulsé du jeu", name));
                }
            }
            "transfer" => {
                // /transfer <joueur> <adresse> [port]
                if args.len() < 2 {
                    return usage(self);
                }
                let port = args
                    .get(2)
                    .and_then(|p| p.parse::<i64>().ok())
                    .unwrap_or(19132);
                let targets = self.targets(sender, arg(0));
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    match self.transfer_player(&t, arg(1), port) {
                        Ok(()) => {
                            self.reply(sender, &format!("{} envoyé vers {}:{}", name, arg(1), port))
                        }
                        Err(e) => self.reply(sender, &format!("§c{}", e)),
                    }
                }
            }
            "setworldspawn" => {
                // Sans coordonnées : là où se tient celui qui tape la commande (dans son monde)
                let at = if args.len() >= 3 {
                    let n = |i: usize| args[i].trim_start_matches('~').parse::<f32>().ok();
                    match (n(0), n(1), n(2)) {
                        (Some(x), Some(y), Some(z)) => {
                            Some((x.floor() as i32, y.floor() as i32, z.floor() as i32))
                        }
                        _ => return usage(self),
                    }
                } else {
                    sender.and_then(|a| self.clients.get(&a)).map(|c| {
                        (
                            c.pos.0.floor() as i32,
                            (c.pos.1 - player_eye_height() + 0.01).floor() as i32,
                            c.pos.2.floor() as i32,
                        )
                    })
                };
                let Some(at) = at else {
                    return self.reply(
                        sender,
                        "§cDepuis la console, donnez les coordonnées : setworldspawn <x> <y> <z>",
                    );
                };
                let answer = match self.set_world_spawn(at) {
                    Ok(()) => format!(
                        "Point d'apparition du monde « {} » : {} {} {}",
                        self.realm, at.0, at.1, at.2
                    ),
                    Err(e) => format!("§c{}", e),
                };
                self.reply(sender, &answer);
            }
            "ban" | "ban-ip" | "pardon" | "unban" | "pardon-ip" | "unban-ip" | "banlist" => {
                if command != "banlist" && args.is_empty() {
                    return usage(self);
                }
                let answer = self.ban_command(&who, command, args);
                self.reply(sender, &answer);
            }
            "op" | "deop" => {
                if args.is_empty() {
                    return usage(self);
                }
                let grant = command == "op";
                let name = crate::log::clean(arg(0), 32);
                let xuid = self.verified_xuid(&name);
                let was = self.ops.allows(&name, xuid.as_deref());
                self.set_op(&name, grant);
                let text = match (grant, was) {
                    (true, false) => format!("Opérateur : {}", name),
                    (true, true) => format!("§c{} est déjà opérateur", name),
                    (false, true) => format!("{} n'est plus opérateur", name),
                    (false, false) => format!("§c{} n'est pas opérateur", name),
                };
                if sender.is_some() {
                    self.reply(sender, &text);
                }
                if let (Some(t), true) = (self.addr_of(&name), grant != was) {
                    let told = if grant {
                        "Vous êtes maintenant opérateur"
                    } else {
                        "Vous n'êtes plus opérateur"
                    };
                    self.send(&t, bedrock::ID_TEXT, &bedrock::text_raw(told));
                }
            }
            "allowlist" | "whitelist" => {
                let words: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                self.whitelist_command(&words);
                if sender.is_some() {
                    self.reply(
                        sender,
                        "Liste blanche mise à jour (détail dans la console du serveur)",
                    );
                }
            }
            "status" => {
                let (tps, worst) = (self.perf.last.0, self.perf.last.1.as_millis());
                // Tant qu'aucune mesure n'a été faite (première seconde), le serveur est à l'heure
                let tps = if tps <= 0.0 { 20.0 } else { tps.min(20.0) };
                let color = if tps >= 19.0 {
                    "§a"
                } else if tps >= 15.0 {
                    "§e"
                } else {
                    "§c"
                };
                let up = self.started.elapsed().as_secs();
                let uptime = match (up / 86_400, up / 3600 % 24, up / 60 % 60, up % 60) {
                    (0, 0, m, s) => format!("{} min {} s", m, s),
                    (0, h, m, _) => format!("{} h {} min", h, m),
                    (d, h, m, _) => format!("{} j {} h {} min", d, h, m),
                };
                let rates = self.perf.rates;
                let sessions = (
                    self.local.len(),
                    self.nether.as_ref().map(|n| n.len()).unwrap_or(0),
                );
                let lines = vec![
                    "§2---- §fÉtat du serveur §2----".to_string(),
                    format!("§6En marche depuis : §f{}", uptime),
                    format!(
                        "§6Charge : {}{:.1} ticks/s §7(objectif 20, pire retard {} ms)",
                        color, tps, worst
                    ),
                    format!(
                        "§6Joueurs : §f{}/{} §7({} sessions de test, {} NetherNet)",
                        self.players().len(),
                        self.cfg.max_players,
                        sessions.0,
                        sessions.1
                    ),
                    format!(
                        "§6Réseau : §f{} Ko/s reçus, {} Ko/s envoyés §7({} et {} datagrammes/s)",
                        rates.2 / 1024,
                        rates.3 / 1024,
                        rates.0,
                        rates.1
                    ),
                    match (memory_mb(), self.cfg.max_memory_mb) {
                        (Some(mb), 0) => format!("§6Mémoire : §f{} Mo §7(sans limite)", mb),
                        (Some(mb), limit) => format!(
                            "§6Mémoire : {}{} Mo §7(limite {} Mo, max-memory)",
                            if mb > limit { "§c" } else { "§f" },
                            mb,
                            limit
                        ),
                        (None, _) => "§6Mémoire : §7non mesurée sur ce système".to_string(),
                    },
                    match thread_count() {
                        Some(n) => format!(
                            "§6Fils d'exécution : §f{} §7({} cœurs sur cette machine)",
                            n,
                            std::thread::available_parallelism()
                                .map(|c| c.get())
                                .unwrap_or(1)
                        ),
                        None => format!(
                            "§6Fils d'exécution : §7non mesurés sur ce système ({} cœurs)",
                            std::thread::available_parallelism()
                                .map(|c| c.get())
                                .unwrap_or(1)
                        ),
                    },
                    format!(
                        "§6Monde : §f{} blocs modifiés, {} blocs à données (coffres, fours…)",
                        self.world.edit_count(),
                        self.world.tiles.len()
                    ),
                    format!(
                        "§6Plugins : §f{} §7— vérification des logins : {} fil(s), {} en attente",
                        self.plugins.catalog().plugins.len(),
                        self.logins.threads,
                        self.logins.pending
                    ),
                ];
                for line in lines {
                    self.reply(sender, &line);
                }
            }
            "version" => {
                let build = match crate::BUILD {
                    Some(b) if !b.is_empty() => format!(" §7({})", b),
                    _ => String::new(),
                };
                let lines = vec![
                    format!("§fCe serveur utilise §aBasalt {}{}", crate::VERSION, build),
                    format!(
                        "§fVersions du jeu acceptées : §aBedrock {} à {} §7(protocoles {} à {})",
                        crate::versions::name(self.cfg.min_protocol),
                        crate::versions::name(self.cfg.max_protocol),
                        self.cfg.min_protocol,
                        self.cfg.max_protocol
                    ),
                    format!(
                        "§fSystème : §a{} {}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                ];
                for line in lines {
                    self.reply(sender, &line);
                }
            }
            "timings" => match arg(0) {
                "on" => {
                    if !timings::is_enabled() {
                        self.sent_stats.clear();
                        self.sent_since = Instant::now();
                    }
                    if timings::enable() {
                        self.reply(sender, "§aMesures allumées. Laissez tourner le serveur, puis lancez §f/timings report§a.");
                    } else {
                        // Déjà en marche : rien à faire, ce n'est pas une erreur
                        self.reply(sender, "§aLes mesures tournent déjà. §f/timings report§a pour le rapport, §f/timings reset§a pour repartir de zéro.");
                    }
                }
                "off" => {
                    if timings::disable() {
                        self.reply(sender, "§aMesures éteintes. Les chiffres relevés restent disponibles : §f/timings report§a.");
                    } else {
                        self.reply(sender, "§eLes mesures sont déjà éteintes.");
                    }
                }
                "reset" => {
                    timings::reset();
                    self.sent_stats.clear();
                    self.sent_since = Instant::now();
                    if timings::is_enabled() {
                        self.reply(sender, "§aCompteurs remis à zéro. Les mesures continuent : inutile de refaire §f/timings on§a.");
                    } else {
                        self.reply(sender, "§aCompteurs remis à zéro. Les mesures sont éteintes : §f/timings on§a pour les relancer.");
                    }
                }
                "report" | "paste" => {
                    let header = vec![
                        format!(
                            "Basalt {}{}",
                            crate::VERSION,
                            crate::BUILD
                                .map(|b| format!(" ({})", b))
                                .unwrap_or_default()
                        ),
                        format!(
                            "Système : {} {} — mémoire : {}",
                            std::env::consts::OS,
                            std::env::consts::ARCH,
                            memory_mb()
                                .map(|m| format!("{} Mo", m))
                                .unwrap_or_else(|| "non mesurée".into())
                        ),
                        format!(
                            "Joueurs : {}/{} — plugins : {} — blocs modifiés : {}",
                            self.players().len(),
                            self.cfg.max_players,
                            self.plugins.catalog().plugins.len(),
                            self.world.edit_count()
                        ),
                        format!(
                            "Mesures {}",
                            if timings::is_enabled() {
                                "en cours"
                            } else {
                                "arrêtées"
                            }
                        ),
                        {
                            let mut causes: Vec<(&&'static str, &u64)> =
                                self.leaves.iter().collect();
                            causes.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                            let list: Vec<String> = causes
                                .iter()
                                .map(|(why, n)| format!("{} × {}", n, why))
                                .collect();
                            format!(
                                "Départs depuis le démarrage : {}",
                                if list.is_empty() {
                                    "aucun".to_string()
                                } else {
                                    list.join(" ; ")
                                }
                            )
                        },
                        {
                            // Les jeux qui ne suivent plus : le serveur leur envoie moins
                            let (late, heavy) = (
                                self.slow.len(),
                                self.slow.values().filter(|n| **n >= SLOW_HEAVY).count(),
                            );
                            let (total, worst) = (
                                self.slow.values().sum::<usize>(),
                                self.slow.values().copied().max().unwrap_or(0),
                            );
                            if late == 0 {
                                "Joueurs en retard (données en attente d'envoi) : aucun".to_string()
                            } else {
                                // (les dix pires, par leur nom)
                                let mut who: Vec<(&SocketAddr, &usize)> =
                                    self.slow.iter().collect();
                                who.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                                let names: Vec<String> = who
                                    .iter()
                                    .take(10)
                                    .map(|(addr, n)| {
                                        format!("{} {} Ko", self.name_at(addr), **n / 1024)
                                    })
                                    .collect();
                                format!(
                                    "Joueurs en retard (données en attente d'envoi) : {} dont {} très en retard — {} Ko en attente, {} Ko pour le pire\n  Les pires : {}",
                                    late,
                                    heavy,
                                    total / 1024,
                                    worst / 1024,
                                    names.join(", ")
                                )
                            }
                        },
                    ];
                    let (text, top) = match (timings::report(&header), timings::snapshot()) {
                        (Some(t), Some(s)) if !s.2.is_empty() => (t, s),
                        _ => return self.reply(sender, "§cAucune mesure : lancez d'abord §f/timings on§c et laissez tourner le serveur."),
                    };
                    let text = format!("{}{}", text, self.sent_report());
                    // Le rapport complet va dans un fichier ; l'essentiel est affiché tout de suite
                    let dir = self.cfg.root.join("timings");
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let path = dir.join(format!("timings-{}.txt", stamp));
                    // Écrit sur le fil des écritures : le rapport peut être long
                    let target = path.clone();
                    crate::background::DISK.run(move || {
                        if let Err(e) = std::fs::create_dir_all(&dir)
                            .and_then(|_| std::fs::write(&target, text.as_bytes()))
                        {
                            warn!(
                                "Rapport de mesures non enregistré dans {} : {}",
                                target.display(),
                                e
                            );
                        }
                    });
                    self.reply(
                        sender,
                        &format!(
                            "§2---- §fMesures sur {:.0} s §7({} ticks, {:.1} ticks/s) §2----",
                            top.0,
                            top.1,
                            top.1 as f64 / top.0
                        ),
                    );
                    for line in top.2.iter().take(8) {
                        let per_tick = if top.1 == 0 {
                            0.0
                        } else {
                            line.total_ms / top.1 as f64
                        };
                        let color = if per_tick >= 25.0 {
                            "§c"
                        } else if per_tick >= 5.0 {
                            "§e"
                        } else {
                            "§a"
                        };
                        self.reply(
                            sender,
                            &format!(
                                "{}{:>5.1} %§f  {} §7({:.2} ms par tick, pire {:.1} ms)",
                                color, line.share, line.name, per_tick, line.worst_ms
                            ),
                        );
                    }
                    if let Some(p) = top
                        .2
                        .iter()
                        .find(|l| l.name.starts_with("Pause de 1 ms"))
                        .filter(|l| l.worst_ms >= 50.0)
                    {
                        self.reply(sender, &format!("§cÀ-coups venant de la machine : une pause de 1 ms a duré jusqu'à {:.0} ms. Détails dans le rapport.", p.worst_ms));
                    }
                    self.reply(sender, &format!("§6Rapport complet : §f{}", path.display()));
                }
                _ => usage(self),
            },
            "stop" => {
                self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw("Arrêt du serveur…"));
                info!("Arrêt du serveur demandé par {}", who);
                self.running = false;
            }
            _ => {}
        }
    }

    /// Annonce au jeu les commandes que ce joueur a le droit d'utiliser.
    fn send_commands(&mut self, addr: &SocketAddr) {
        let name = match self.clients.get(addr) {
            // Format connu pour ce seul protocole (relevé auprès du serveur officiel)
            Some(c)
                if c.stage == Stage::InGame && c.protocol == 2225 && self.cfg.commands_in_game =>
            {
                match &c.name {
                    Some(n) => n.clone(),
                    None => return,
                }
            }
            _ => return,
        };
        let op = self.is_op(&name);
        // Les commandes du jeu d'abord, puis celles des plugins (qui ne les remplacent pas)
        let mut list: Vec<(String, String, Option<Vec<bedrock::Overload>>)> =
            VanillaCommands::all()
                .iter()
                .filter(|c| self.may_run(&name, c))
                .map(|c| {
                    (
                        c.name.to_string(),
                        c.description.to_string(),
                        Some(bedrock::command_overloads(c.usage)),
                    )
                })
                .collect();
        let from_plugins: Vec<(String, String, Option<Vec<bedrock::Overload>>)> = self
            .plugins
            .commands()
            .into_iter()
            .filter(|c| VanillaCommands::get(&c.0).is_none())
            .filter(|c| match self.plugins.command_permission(&c.0) {
                Some(node) => self.has_permission(&name, &node),
                None => true,
            })
            .map(|c| match self.plugins.command_decl(&c.0) {
                // Décrite dans un plugin.yml : sa description et ses vrais paramètres
                Some((description, usage)) => {
                    let args = bedrock::command_overloads(&usage);
                    (
                        c.0,
                        if description.is_empty() {
                            c.1
                        } else {
                            description
                        },
                        Some(args),
                    )
                }
                None => (c.0, c.1, None),
            })
            .collect();
        list.extend(from_plugins);
        if list.is_empty() && !op {
            return;
        }
        let (blocks, items) = match &self.data {
            Some(d) => (d.block_name_list(), d.item_name_list()),
            None => (Vec::new(), Vec::new()),
        };
        self.send(
            addr,
            bedrock::ID_AVAILABLE_COMMANDS,
            &bedrock::available_commands(&list, &blocks, &items),
        );
    }

    /// Paquet envoyé par le jeu quand un joueur tape une commande : il commence par le texte tapé.
    fn on_command_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let allowed = match self.clients.get_mut(addr) {
            Some(c) => {
                if c.chat_window.elapsed() > Duration::from_secs(5) {
                    c.chat_window = Instant::now();
                    c.chat_count = 0;
                }
                c.chat_count += 1;
                c.chat_count <= 8
            }
            None => return,
        };
        let mut pos = 0;
        let len = bedrock::read_varu32(body, &mut pos).unwrap_or(0) as usize;
        let line = match body
            .get(pos..pos + len)
            .map(|b| String::from_utf8_lossy(b).to_string())
        {
            Some(l) if allowed && (1..=256).contains(&len) => l,
            _ => return,
        };
        let line: String = line.chars().filter(|c| !c.is_control()).collect();
        let out = self.fire(
            "PlayerCommandPreprocessEvent",
            vec![
                ("player", self.name_json(addr)),
                ("message", Json::Str(line.clone())),
            ],
        );
        if cancelled(&out) {
            return;
        }
        let line = text_of(&out, "message", 256).unwrap_or(line);
        self.run_player_command(addr, &line);
    }

    /// Demande aux plugins s'ils laissent faire une action sur un bloc. Faux si l'un d'eux
    /// répond `false`.
    /// Un bruit que fait ce joueur, là où il se tient (pour les wardens).
    fn vibrate(&mut self, addr: &SocketAddr, annoy: u32) {
        if let Some(c) = self.clients.get(addr) {
            if c.mode.takes_damage() {
                self.vibrations.push((
                    (c.pos.0, c.pos.1 - EYE, c.pos.2),
                    Some(mobs::Prey::Player(*addr)),
                    annoy,
                ));
            }
        }
    }

    fn block_event(&mut self, event: &str, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        // (un bloc cassé ou posé fait du bruit : les wardens l'entendent)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        if !self.plugins.available() || self.plugins.catalog().plugins.is_empty() {
            return true;
        }
        let name = match self.clients.get(addr).and_then(|c| c.name.clone()) {
            Some(n) => n,
            None => return true,
        };
        let state = self.world.get(pos.0, pos.1, pos.2);
        let block = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .unwrap_or("")
            .to_string();
        let answers = self.emit(
            event,
            &[
                LVal::Player(name),
                LVal::Int(pos.0 as i64),
                LVal::Int(pos.1 as i64),
                LVal::Int(pos.2 as i64),
                LVal::Str(block),
            ],
        );
        !answers.contains(&LVal::Bool(false))
    }

    /// Événement à la PocketMine (écouteurs des plugins, voir docs/PLUGINS.md). Renvoie l'état
    /// final, ou None si aucun plugin n'écoute cet événement (rien n'est alors calculé).
    fn fire(&mut self, event: &str, fields: Vec<(&str, Json)>) -> Option<Json> {
        if !self.plugins.listens(event) {
            return None;
        }
        let _t = timings::scope_with(|| format!("Plugins — {}", event));
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        let state = Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        );
        let out = self.plugins.fire(event, &state);
        self.apply_actions();
        out
    }

    /// Objet tel que les écouteurs le voient : { name, count }.
    fn item_json(&self, id: i16, count: u8) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(id))
            .map(|i| i.name.clone())
            .unwrap_or_default();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("count".into(), Json::Num(count as f64)),
        ])
    }

    /// Une pile d'objets telle que les écouteurs la voient : { name, count, customName, lore }.
    /// `customName` est le nom propre à l'objet (renommé à l'enclume, nommé par un plugin),
    /// vide s'il n'en a pas ; `lore`, ses lignes de description.
    fn stack_json(&self, stack: &inventory::ItemStack, count: u8) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(stack.id))
            .map(|i| i.name.clone())
            .unwrap_or_default();
        let (custom, lore) = crate::item::label::get(stack.label).unwrap_or_default();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("count".into(), Json::Num(count as f64)),
            ("customName".into(), Json::Str(custom)),
            (
                "lore".into(),
                Json::Arr(lore.into_iter().map(Json::Str).collect()),
            ),
        ])
    }

    /// Bloc tel que les écouteurs le voient : { name, x, y, z }.
    fn block_json(&self, state: u32, pos: (i32, i32, i32)) -> Json {
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .unwrap_or("")
            .to_string();
        Json::Obj(vec![
            ("name".into(), Json::Str(name)),
            ("x".into(), Json::Num(pos.0 as f64)),
            ("y".into(), Json::Num(pos.1 as f64)),
            ("z".into(), Json::Num(pos.2 as f64)),
            ("world".into(), Json::Str(self.realm.clone())),
        ])
    }

    /// Pseudo d'un joueur, pour les écouteurs.
    fn name_json(&self, addr: &SocketAddr) -> Json {
        Json::Str(
            self.clients
                .get(addr)
                .and_then(|c| c.name.clone())
                .unwrap_or_default(),
        )
    }

    /// PlayerInteractEvent (clic droit sur un bloc) : vrai si un écouteur l'annule.
    fn interact_cancelled(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        // Un spectateur n'ouvre ni porte ni coffre ; un mort (écran de réapparition) non plus
        if self
            .clients
            .get(addr)
            .map(|c| c.mode.is_spectator() || c.dead.is_some() || !c.joined)
            .unwrap_or(true)
        {
            return true;
        }
        if !self.plugins.listens("PlayerInteractEvent") {
            return false;
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let fields = vec![
            ("player", self.name_json(addr)),
            ("block", self.block_json(state, pos)),
            ("action", Json::Num(1.0)),
        ];
        let out = self.fire("PlayerInteractEvent", fields);
        cancelled(&out)
    }

    /// Un plugin refuse-t-il que le joueur utilise l'objet qu'il tient (clic dans le vide) ?
    fn item_use_cancelled(&mut self, addr: &SocketAddr) -> bool {
        if !self.plugins.listens("PlayerItemUseEvent") {
            return false;
        }
        let held = match self.clients.get(addr).map(|c| c.inv.held()) {
            Some(h) if !h.is_empty() => h,
            _ => return false,
        };
        let item = self.stack_json(&held, held.count);
        let out = self.fire(
            "PlayerItemUseEvent",
            vec![("player", self.name_json(addr)), ("item", item)],
        );
        cancelled(&out)
    }

    /// Événement simple vers les plugins (server.on) ; renvoie leurs réponses.
    fn emit(&mut self, event: &str, args: &[LVal]) -> Vec<LVal> {
        // Personne n'écoute : rien à préparer (l'état du serveur à transmettre coûte à lui
        // seul un parcours de tous les joueurs)
        if !self.plugins.hears(event) {
            return Vec::new();
        }
        let _t = timings::scope_with(|| format!("Plugins — événement {}", event));
        let info = self.info();
        self.plugins.set_info(&info, self.tick);
        let res = self.plugins.dispatch(event, args);
        self.apply_actions();
        res
    }

    /// Fixe la couleur d'un lit posé et l'annonce aux joueurs proches.
    fn set_bed_color(&mut self, pos: (i32, i32, i32), colour: u8) {
        if let Some(tile) = self.world.tiles.get_mut(pos) {
            tile.load_extra("color", &crate::nbt::Tag::Byte(colour as i8));
        }
        self.world.tiles.dirty = true;
        self.bed_colors.insert(pos, colour);
        // (ceux qui ne l'ont pas encore reçue l'auront au prochain passage de `sync_beds`)
        for c in self.clients.values_mut() {
            c.beds_seen.remove(&pos);
        }
    }

    /// Envoie tout de suite la couleur d'un lit aux joueurs qui ont son chunk, juste après le
    /// bloc lui-même : le jeu dessine un lit rouge tant qu'il ne la connaît pas, et attendre le
    /// prochain passage de `sync_beds` le montrait rouge pendant un tick (issue #3).
    fn send_bed_color(&mut self, pos: (i32, i32, i32)) {
        let Some(&colour) = self.bed_colors.get(&pos) else {
            return;
        };
        let packet = bedrock::block_actor_data(pos, &bed_tag(pos, colour));
        let mut to = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if c.joined
                && c.stage == Stage::InGame
                && c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4))
            {
                c.beds_seen.insert(pos);
                to.push(*addr);
            }
        }
        for addr in to {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Annonce à chaque joueur les têtes et les bannières des chunks qu'il a reçus : sans
    /// leurs données, le jeu dessine une tête de face et une bannière sans couleur.
    fn sync_decor(&mut self) {
        if self.world.tiles.decor().is_empty() {
            return;
        }
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        let decor: Vec<(i32, i32, i32)> = self.world.tiles.decor().iter().copied().collect();
        for (addr, c) in self.clients.iter_mut() {
            if !(c.joined && c.stage == Stage::InGame) {
                continue;
            }
            let delivered = &c.delivered;
            c.decor_seen
                .retain(|p| delivered.contains(&(p.0 >> 4, p.2 >> 4)));
            for pos in &decor {
                if c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4)) && !c.decor_seen.contains(pos) {
                    if let Some(tag) = self.world.tiles.get(*pos).and_then(|t| t.client_tag(*pos)) {
                        c.decor_seen.insert(*pos);
                        out.push((*addr, bedrock::block_actor_data(*pos, &tag)));
                    }
                }
            }
        }
        for (addr, packet) in out {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Annonce à chaque joueur la couleur des lits posés dans les chunks qu'il a reçus (le
    /// jeu dessine un lit rouge tant qu'il ne la connaît pas).
    fn sync_beds(&mut self) {
        if self.bed_colors.is_empty() {
            return;
        }
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if !(c.joined && c.stage == Stage::InGame) {
                continue;
            }
            let delivered = &c.delivered;
            c.beds_seen
                .retain(|p| delivered.contains(&(p.0 >> 4, p.2 >> 4)));
            for (pos, colour) in &self.bed_colors {
                if c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4)) && c.beds_seen.insert(*pos) {
                    out.push((
                        *addr,
                        bedrock::block_actor_data(*pos, &bed_tag(*pos, *colour)),
                    ));
                }
            }
        }
        for (addr, packet) in out {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// Autre moitié d'un lit (tête pour un pied, pied pour une tête), si elle est bien là.
    fn bed_other_half(&self, state: u32, (x, y, z): (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let d = self.data.as_ref()?;
        if d.block_name(state) != Some("minecraft:bed") {
            return None;
        }
        let (dx, dz) = bed_step(d.prop(state, "direction"));
        let head = d.prop(state, "head_piece_bit") == Some(Prop::Int(1));
        let p = if head {
            (x - dx, y, z - dz)
        } else {
            (x + dx, y, z + dz)
        };
        let other = self.world.get(p.0, p.1, p.2);
        let pairs = d.block_name(other) == Some("minecraft:bed")
            && d.prop(other, "direction") == d.prop(state, "direction")
            && (d.prop(other, "head_piece_bit") == Some(Prop::Int(1))) != head;
        pairs.then_some(p)
    }

    /// Envoie un paquet de jeu à un joueur (compressé si sa session le demande).
    fn send(&mut self, addr: &SocketAddr, id: u32, body: &[u8]) {
        // Un jeu très en retard ne reçoit plus les positions des créatures et des projectiles :
        // elles seraient périmées à l'arrivée, et la prochaine les remplace de toute façon
        if id == bedrock::ID_MOVE_ACTOR_ABSOLUTE
            && !self.slow.is_empty()
            && self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
        {
            return;
        }
        let compression = self
            .client_anywhere(addr)
            .map(|c| c.compression)
            .unwrap_or(false);
        if id == bedrock::ID_CONTAINER_OPEN {
            let tick = self.tick;
            if let Some(c) = self.clients.get_mut(addr) {
                c.screen_tick = tick;
            }
        }
        if self.cfg.debug {
            if id != bedrock::ID_LEVEL_CHUNK {
                debug!("[paquets] -> {} : id {} ({} octets)", addr, id, body.len());
            }
        }
        // Gros paquets identiques pour tous (recettes, objets, biomes, menu créatif : plus
        // d'un mégaoctet à chaque connexion) : compressés une fois, gardés pour les suivants
        if compression && body.len() >= CACHE_FROM && self.cfg.network_compression {
            let key = (id, body.len(), quick_hash(body));
            let packet = match self.packet_cache.get(&key) {
                Some(p) => p.clone(),
                None => {
                    let p = Arc::new(bedrock::encode_packet_with(
                        id,
                        body,
                        true,
                        crate::utils::deflate::Level::Best,
                    ));
                    if self.packet_cache.len() >= 64 {
                        self.packet_cache.clear();
                    }
                    self.packet_cache.insert(key, p.clone());
                    p
                }
            };
            if timings::is_enabled() {
                let e = self.sent_stats.entry(id).or_insert((0, 0));
                (e.0, e.1) = (e.0 + 1, e.1 + packet.len() as u64);
            }
            return self.net_send(addr, &packet);
        }
        self.queue_framed(addr, &bedrock::frame_packet(id, body), compression);
    }

    /// Pendant les mesures : compte par type les paquets d'une suite déjà mise en forme
    /// (longueur, numéro, contenu, l'un derrière l'autre).
    fn count_framed(&mut self, framed: &[u8]) {
        let mut pos = 0;
        while pos < framed.len() {
            let start = pos;
            let Some(len) = bedrock::read_varu32(framed, &mut pos) else {
                return;
            };
            let body = pos;
            let Some(head) = bedrock::read_varu32(framed, &mut pos) else {
                return;
            };
            pos = body + len as usize;
            let e = self.sent_stats.entry(head & 0x3ff).or_insert((0, 0));
            (e.0, e.1) = (e.0 + 1, e.1 + (pos - start) as u64);
        }
    }

    /// La part de chaque type de paquet dans ce que le serveur envoie, pour le rapport de
    /// mesures : ce qui pèse sur la connexion des joueurs.
    fn sent_report(&self) -> String {
        let seconds = self.sent_since.elapsed().as_secs_f64().max(1.0);
        let players = self.players().len().max(1) as f64;
        let total: u64 = self.sent_stats.values().map(|v| v.1).sum();
        let mut rows: Vec<(&u32, &(u64, u64))> = self.sent_stats.iter().collect();
        rows.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then(a.0.cmp(b.0)));
        let mut text = format!(
            "\nCe que le serveur envoie (avant compression ; le terrain est compté compressé)\n  {:.1} Mo en {:.0} s, soit {:.1} Ko/s par joueur\n\n{:<44} {:>12} {:>10} {:>8} {:>16}\n{}\n",
            total as f64 / 1_048_576.0,
            seconds,
            total as f64 / 1024.0 / seconds / players,
            "Paquet envoyé",
            "paquets",
            "Mo",
            "part",
            "Ko/s par joueur",
            "-".repeat(94)
        );
        for (id, (count, bytes)) in rows.into_iter().take(25) {
            let name = match id {
                9 => "texte (chat, messages)",
                10 => "heure",
                12 => "apparition d'un joueur",
                13 => "apparition d'une créature ou entité",
                14 => "retrait d'une entité",
                15 => "apparition d'un objet au sol",
                18 => "position d'une entité (absolue)",
                19 => "position d'un joueur",
                21 => "bloc changé",
                25 => "événement du monde (particules, sons)",
                27 => "événement d'entité",
                29 => "attributs (vie, faim)",
                31 => "objet en main",
                32 => "armure",
                39 => "données d'entité",
                40 => "élan d'une entité",
                44 => "geste (bras, critique)",
                49 => "contenu d'inventaire",
                50 => "case d'inventaire",
                56 => "données de bloc (coffre, panneau)",
                58 => "terrain (chunk)",
                63 => "liste des joueurs",
                111 => "position d'une entité (écart)",
                118 => "particules",
                121 => "zone de terrain chargée",
                123 => "son",
                _ => "",
            };
            text.push_str(&format!(
                "{:<44} {:>12} {:>10.1} {:>7.1}% {:>16.2}\n",
                format!("n° {} {}", id, name),
                count,
                *bytes as f64 / 1_048_576.0,
                *bytes as f64 * 100.0 / total.max(1) as f64,
                *bytes as f64 / 1024.0 / seconds / players
            ));
        }
        text
    }

    /// Met en attente des paquets déjà mis en forme (`frame_packet`) pour un joueur.
    fn queue_framed(&mut self, addr: &SocketAddr, framed: &[u8], compression: bool) {
        if timings::is_enabled() {
            self.count_framed(framed);
        }
        if self
            .outbox
            .get(addr)
            .map(|e| e.1 != compression)
            .unwrap_or(false)
        {
            // (la compression vient de changer : ce qui attend part d'abord, tel quel)
            self.flush_outbox(addr);
        }
        let entry = self
            .outbox
            .entry(*addr)
            .or_insert_with(|| (Vec::new(), compression));
        entry.0.extend_from_slice(framed);
        if entry.0.len() >= OUTBOX_FLUSH_AT {
            self.flush_outbox(addr);
        }
    }

    /// Envoie en un lot les paquets en attente d'un joueur.
    fn flush_outbox(&mut self, addr: &SocketAddr) {
        if let Some((framed, compression)) = self.outbox.remove(addr) {
            if framed.is_empty() {
                return;
            }
            match self.nether.as_mut() {
                // (mis en lot et compressé sur le fil NetherNet du joueur)
                Some(n) if n.has(addr) => n.send_framed(addr, framed, compression),
                _ => {
                    let batch = bedrock::encode_batch_with(&[], &framed, compression);
                    if self.link.has(addr) {
                        self.link.send(addr, &batch);
                    } else {
                        self.local.send(addr, &batch);
                    }
                }
            }
        }
    }

    /// Envoie les paquets en attente de tous les joueurs.
    fn flush_outboxes(&mut self) {
        let addrs: Vec<SocketAddr> = self.outbox.keys().copied().collect();
        for addr in addrs {
            self.flush_outbox(&addr);
        }
    }

    /// Expulse un joueur d'après son pseudo (sans effet s'il n'est pas en jeu).
    fn kick_player(&mut self, name: &str, message: &str) {
        let addr = self
            .clients
            .iter()
            .find(|(_, c)| {
                c.name
                    .as_deref()
                    .map(|n| n.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
            .map(|(a, _)| *a);
        if let Some(a) = addr {
            self.kick(&a, message);
        }
    }

    /// Message de déconnexion, puis fermeture un peu plus tard pour qu'il arrive.
    fn kick(&mut self, addr: &SocketAddr, message: &str) {
        let lang = self
            .clients
            .get(addr)
            .map(|c| c.lang.clone())
            .unwrap_or_default();
        let message = &crate::lang::phrase(&lang, message);
        self.send(addr, bedrock::ID_DISCONNECT, &bedrock::disconnect(message));
        self.net_close(addr, Duration::from_millis(1500));
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Done;
        }
    }

    /// Coupe immédiatement un client qui dépasse une limite ou envoie des données invalides.
    fn violation(&mut self, addr: &SocketAddr, reason: &'static str) {
        if let Some(c) = self.clients.get_mut(addr) {
            c.stage = Stage::Done;
        }
        self.net_abort(addr, reason);
    }

    /// Ferme les connexions qui traînent sans s'identifier ni entrer en jeu.
    /// Mise au point : toutes les 6 secondes après l'entrée d'un joueur, envoie la sonde
    /// suivante. Le joueur indique à quel moment l'écran de chargement s'est fermé, et le
    /// journal montre ce que le jeu a envoyé après chaque sonde.
    fn run_probes(&mut self) {
        if !self.cfg.probes {
            return;
        }
        let tick = self.tick;
        let due: Vec<(SocketAddr, u8, (i32, i32), i32, u64)> = self
            .clients
            .iter_mut()
            .filter(|(_, c)| {
                c.stage == Stage::InGame && c.protocol >= 2225 && c.probe < bedrock::PROBES
            })
            .filter(|(_, c)| tick >= c.probe_tick + 120)
            .map(|(a, c)| {
                c.probe += 1;
                c.probe_tick = tick;
                (*a, c.probe, c.center, c.radius.min(3).max(1), c.inputs)
            })
            .collect();
        for (addr, probe, center, radius, inputs) in due {
            warn!(
                "{} : sonde {} : {} ({} mouvements reçus jusqu'ici)",
                addr,
                probe,
                bedrock::probe_name(probe),
                inputs
            );
            if let Some((count, payload, flag)) = bedrock::probe_chunk(probe) {
                for (x, z) in Self::chunks_around(center, radius) {
                    let pk = bedrock::level_chunk_probe(x, z, count, &payload, flag);
                    self.send(&addr, bedrock::ID_LEVEL_CHUNK, &pk);
                }
            }
        }
    }

    /// Envoie un paquet à tous les joueurs en jeu, sauf éventuellement un.
    fn broadcast(&mut self, id: u32, body: &[u8], except: Option<SocketAddr>) {
        // Un bloc qui change ne concerne que ceux qui ont son chunk chargé, comme dans le jeu :
        // le dire aux 500 joueurs du serveur coûtait plus de 10 ms par bloc cassé dans une foule
        let chunk = if id == bedrock::ID_UPDATE_BLOCK {
            let mut pos = 0;
            match (
                bedrock::read_vari32(body, &mut pos),
                bedrock::read_varu32(body, &mut pos),
                bedrock::read_vari32(body, &mut pos),
            ) {
                (Some(x), Some(_), Some(z)) => Some((x >> 4, z >> 4)),
                _ => None,
            }
        } else {
            None
        };
        let targets: Vec<(SocketAddr, bool)> = self
            .clients
            .iter()
            .filter(|(a, c)| {
                c.stage == Stage::InGame
                    && c.protocol >= crate::versions::MIN_PROTOCOL
                    && Some(**a) != except
            })
            .filter(|(_, c)| match chunk {
                Some((cx, cz)) => {
                    let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
                    (cx - me.0).abs() <= c.radius + 2 && (cz - me.1).abs() <= c.radius + 2
                }
                None => true,
            })
            .map(|(a, c)| (*a, c.compression))
            .collect();
        if body.len() >= CACHE_FROM || self.cfg.debug {
            for (addr, _) in targets {
                self.send(&addr, id, body);
            }
            return;
        }
        // (mis en forme une seule fois pour tous)
        let framed = bedrock::frame_packet(id, body);
        for (addr, compression) in targets {
            self.queue_framed(&addr, &framed, compression);
        }
    }

    /// Message de chat d'un joueur : limité en fréquence et en longueur, nettoyé, puis diffusé.
    fn on_chat(&mut self, addr: &SocketAddr, body: &[u8]) {
        let (name, allowed) = match self.clients.get_mut(addr) {
            Some(c) if c.protocol >= crate::versions::MIN_PROTOCOL => {
                if c.chat_window.elapsed() > Duration::from_secs(5) {
                    c.chat_window = Instant::now();
                    c.chat_count = 0;
                }
                c.chat_count += 1;
                (c.name.clone().unwrap_or_default(), c.chat_count <= 8)
            }
            _ => return,
        };
        if !allowed {
            return; // plus de 8 messages en 5 secondes : ignorés
        }
        let message = match bedrock::read_chat(body) {
            Some(m) => m,
            None => {
                if self.cfg.debug {
                    let hex: String = body.iter().take(96).map(|b| format!("{:02x}", b)).collect();
                    debug!(
                        "{} : message de chat illisible ({} octets) {}",
                        addr,
                        body.len(),
                        hex
                    );
                }
                return;
            }
        };
        // Pas de caractères de contrôle. Les couleurs (§a, ou &a plus facile à taper) sont
        // réservées aux opérateurs ; chez les autres, les § sont retirés.
        let op = self.is_op(&name);
        let clean: String = message
            .chars()
            .filter(|c| !c.is_control() && (op || *c != '§'))
            .take(256)
            .collect();
        let clean = if op { ampersand_colors(&clean) } else { clean };
        let clean = clean.trim().to_string();
        if clean.is_empty() {
            return;
        }
        let out = self.fire(
            "PlayerChatEvent",
            vec![
                ("player", Json::Str(name.clone())),
                ("message", Json::Str(clean.clone())),
                ("format", Json::Str(CHAT_FORMAT.to_string())),
            ],
        );
        if cancelled(&out) {
            return;
        }
        let clean = match text_of(&out, "message", 256) {
            Some(m) if !m.trim().is_empty() => m,
            Some(_) => return,
            None => clean,
        };
        info!("<{}> {}", name, clean);
        // Le nom affiché a pu être changé par un plugin (y compris pendant cet événement)
        let shown = self
            .addr_of(&name)
            .and_then(|a| self.clients.get(&a))
            .and_then(|c| c.data.as_ref())
            .map(|d| d.display_name.clone())
            .unwrap_or(name);
        // Envoyé comme un message du serveur, « <pseudo> message », et non comme un message de
        // joueur : le jeu applique aux messages de joueurs son filtre de grossièretés (mots
        // remplacés par des #), que le serveur ne veut pas.
        // La mise en forme, qu'un plugin a pu changer (`event:setFormat`) : {name} et {message}
        let format = text_of(&out, "format", 256)
            .filter(|f| f.contains("{message}"))
            .unwrap_or_else(|| CHAT_FORMAT.to_string());
        self.broadcast_all(
            bedrock::ID_TEXT,
            &bedrock::text_raw(
                &format
                    .replace("{name}", &shown)
                    .replace("{message}", &clean),
            ),
        );
    }

    /// Végétation qu'on traverse sans s'y appuyer : herbes, fougères, fleurs, pousses.
    fn is_plant(&self, state: u32) -> bool {
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return false;
        };
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        [
            "short_grass",
            "tall_grass",
            "fern",
            "flower",
            "sapling",
            "dead_bush",
            "tulip",
            "bush",
            "orchid",
            "petals",
            "sprouts",
            "roots",
        ]
        .iter()
        .any(|w| short.contains(w))
            && !short.contains("mangrove_roots")
            && !short.contains("pot")
            || matches!(
                short,
                "dandelion"
                    | "poppy"
                    | "allium"
                    | "azure_bluet"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "peony"
                    | "lilac"
                    | "torchflower"
                    | "wheat"
                    | "carrots"
                    | "potatoes"
                    | "beetroot"
                    | "brown_mushroom"
                    | "red_mushroom"
                    | "leaf_litter"
            )
    }

    /// L'eau arrête une chute : vrai si le corps du joueur (position à hauteur des yeux)
    /// touche de l'eau, ou en a traversé depuis sa position précédente (`from`, yeux) : eau
    /// immobile ou courante, colonne de bulles, plantes aquatiques et blocs gorgés d'eau.
    /// Comme dans le jeu, plonger de n'importe quelle hauteur ne fait pas mal.
    fn fall_meets_water(&self, from: f32, eye: (f32, f32, f32)) -> bool {
        let feet = eye.1 - player_eye_height();
        let low = (feet + 0.01).floor() as i32;
        // (du bas des pieds au haut de la tête, et jusqu'où il était avant ce mouvement)
        let high = (from.max(eye.1) - player_eye_height() + 1.79).floor() as i32;
        let high = high.min(low + 12);
        let p = &self.world.generator().blocks;
        for (dx, dz) in BODY_CORNERS {
            let (x, z) = ((eye.0 + dx).floor() as i32, (eye.2 + dz).floor() as i32);
            for y in low..=high {
                let Some(state) = self.world.get_loaded(x, y, z) else {
                    continue;
                };
                if state == self.world.air {
                    continue;
                }
                if state == p.water || p.aquatic.contains(&state) || self.world.is_wet(x, y, z) {
                    return true;
                }
                let water = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(state))
                    .map(|n| {
                        let n = n.strip_prefix("minecraft:").unwrap_or(n);
                        matches!(n, "water" | "flowing_water" | "bubble_column")
                    })
                    .unwrap_or(false);
                if water {
                    return true;
                }
            }
        }
        false
    }

    /// Sous les pieds d'un joueur (position à hauteur des yeux) : sol, liquide ou vide.
    fn footing(&self, eye: (f32, f32, f32)) -> Footing {
        let feet = eye.1 - player_eye_height();
        let air = self.world.air;
        let mut found = Footing::Air;
        // Les quatre coins du joueur (un peu moins de 0,3 bloc autour de son centre, voir
        // `BODY_CORNERS`), juste sous ses pieds et à hauteur de ses pieds (liquide)
        for (dx, dz) in BODY_CORNERS {
            let (x, z) = ((eye.0 + dx).floor() as i32, (eye.2 + dz).floor() as i32);
            for (y, below) in [
                ((feet + 0.01).floor() as i32, false),
                ((feet - 0.05).floor() as i32, true),
            ] {
                // (sans jamais générer de chunk ici : à 500 joueurs qui explorent, les
                // générer pendant le traitement des mouvements figeait la boucle du jeu)
                let Some(state) = self.world.get_loaded(x, y, z) else {
                    return Footing::Unknown;
                };
                // (une herbe ou une fleur ne porte personne : sauter dedans, c'est être en l'air)
                if state == air || self.is_plant(state) {
                    continue;
                }
                let liquid = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(state))
                    .map(|n| n.contains("water") || n.contains("lava"))
                    .unwrap_or(false);
                if liquid {
                    return Footing::Liquid;
                }
                if below {
                    found = Footing::Solid;
                }
            }
        }
        found
    }

    /// Un joueur perd de la vie. Sans effet en créatif (sauf chute hors du monde et /kill),
    /// sur un joueur déjà mort, ou sur un joueur frappé il y a moins d'une demi-seconde.
    /// Un coup arrive sur l'armure du joueur : chaque pièce s'use, et les dégâts qui passent
    /// sont rendus (4 % de moins par point d'armure).
    fn armour_takes(&mut self, addr: &SocketAddr, amount: f32) -> f32 {
        let Some(d) = self.data.clone() else {
            return amount;
        };
        let wear = crate::item::armor::armor_wear(amount);
        let (points, broke) = match self.clients.get_mut(addr) {
            Some(c) => {
                let (mut points, mut broke, mut worn) = (0u32, false, false);
                for stack in c.inv.armor.slots.iter_mut().filter(|s| !s.is_empty()) {
                    let Some(def) = d.item_by_id(stack.id) else {
                        continue;
                    };
                    let item = VanillaItems::get(&def.name);
                    if item.armor_points() == 0 {
                        continue;
                    }
                    points += item.armor_points() as u32;
                    let max = item.max_durability().min(u16::MAX as u32) as u16;
                    // (solidité : une usure sur (niveau + 1) seulement)
                    let spared = self.mob_rng.below(
                        crate::item::banner::enchants_of(stack)
                            .level(crate::item::enchant::UNBREAKING) as u32
                            + 1,
                    ) != 0;
                    if max > 0 && !spared && !crate::item::label::unbreakable(stack.label) {
                        worn = true;
                        stack.damage = stack.damage.saturating_add(wear);
                        if stack.damage >= max {
                            *stack = inventory::ItemStack::EMPTY;
                            broke = true;
                        }
                    }
                }
                if worn {
                    c.inv_touched = true;
                }
                if points == 0 {
                    return amount;
                }
                (points, broke.then_some(c.pos))
            }
            None => return amount,
        };
        self.send_inventory(addr);
        if let Some(at) = broke {
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(bedrock::SOUND_BREAK, at, "", false, -1),
            );
        }
        amount * crate::item::armor::armor_factor(points)
    }

    /// Le bouclier levé ou baissé d'un joueur, montré à ceux qui le voient (et à lui-même).
    /// Indicateurs 72 (pare) et 73 (lève son bouclier) de la seconde série, donnée 92 — les
    /// numéros publiés (71 et 72) décalés d'un rang, comme le sont « endormi », « nage » et
    /// « rugit », relevés avec le jeu.
    fn sync_blocking(&mut self, addr: &SocketAddr) {
        if !self.cfg.vanilla.shields {
            return;
        }
        let tick = self.tick;
        let (id, up) = match self.clients.get_mut(addr) {
            Some(c) if c.stage == Stage::InGame => {
                let up = c.sneaking
                    && tick >= c.shield_off_until
                    && c.riding.is_none()
                    && c.dead.is_none()
                    && {
                        let hand = (c.inv.selected as usize).min(8);
                        let held = c.inv.main.slots[hand];
                        (!held.is_empty() && crate::item::banner::is_shield(held.id))
                            || c.inv
                                .offhand
                                .slots
                                .first()
                                .map(|s| !s.is_empty() && crate::item::banner::is_shield(s.id))
                                .unwrap_or(false)
                    };
                if up == c.shown_blocking {
                    return;
                }
                c.shown_blocking = up;
                (c.id, up)
            }
            _ => return,
        };
        // (indicateur 89, « caché quand invisible » : celui que le serveur officiel donne à tous)
        let second: i64 = (1 << (89 - 64))
            | if up {
                (1 << (72 - 64)) | (1 << (73 - 64))
            } else {
                0
            };
        let packet = bedrock::set_actor_data(id, &[(92u32, bedrock::Meta::Long(second))]);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for viewer in viewers {
            self.send(&viewer, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Un coup qui vient d'un endroit précis : un bouclier levé de ce côté le pare.
    fn hurt_from(&mut self, addr: &SocketAddr, amount: f32, cause: Cause, from: (f32, f32, f32)) {
        self.hurt_from = Some(from);
        self.hurt(addr, amount, cause);
        self.hurt_from = None;
    }

    /// Le voile d'attente sur le bouclier abattu par une hache, cinq secondes.
    pub(super) fn shield_veil(&mut self, addr: &SocketAddr) {
        if !self
            .refused_extras
            .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
        {
            self.send(
                addr,
                bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                &bedrock::item_cooldown("shield", 100),
            );
        }
    }

    /// Le joueur pare-t-il ce coup ? Il faut être accroupi depuis un quart de seconde, un
    /// bouclier en main ou en seconde main, et faire face au coup (demi-cercle devant soi).
    /// Le bouclier s'use des dégâts arrêtés (à partir de 3), et peut casser.
    fn shield_parries(&mut self, addr: &SocketAddr, from: (f32, f32, f32), amount: f32) -> bool {
        let tick = self.tick;
        let Some(data) = self.data.clone() else {
            return false;
        };
        let spared_roll = self.mob_rng.unit() as f32;
        let (at, broke) = match self.clients.get_mut(addr) {
            Some(c)
                if c.sneaking
                    && tick.saturating_sub(c.sneak_since) >= 5
                    && tick >= c.shield_off_until
                    && c.riding.is_none() =>
            {
                let hand = (c.inv.selected as usize).min(8);
                let in_hand = crate::item::banner::is_shield(c.inv.main.slots[hand].id)
                    && !c.inv.main.slots[hand].is_empty();
                let in_off = c
                    .inv
                    .offhand
                    .slots
                    .first()
                    .map(|s| !s.is_empty() && crate::item::banner::is_shield(s.id))
                    .unwrap_or(false);
                if !in_hand && !in_off {
                    return false;
                }
                if !facing(c.yaw, (from.0 - c.pos.0, from.2 - c.pos.2)) {
                    return false;
                }
                let mut broke = false;
                if amount >= 3.0 && self.cfg.vanilla.durability {
                    let stack = if in_hand {
                        &mut c.inv.main.slots[hand]
                    } else {
                        &mut c.inv.offhand.slots[0]
                    };
                    let max = data
                        .item_by_id(stack.id)
                        .map(|d| {
                            VanillaItems::get(&d.name)
                                .max_durability()
                                .min(u16::MAX as u32) as u16
                        })
                        .filter(|m| *m > 0)
                        .unwrap_or(336);
                    // (solidité : une usure sur (niveau + 1) seulement)
                    let level = crate::item::banner::enchants_of(stack)
                        .level(crate::item::enchant::UNBREAKING)
                        as f32;
                    if spared_roll < 1.0 / (level + 1.0)
                        && !crate::item::label::unbreakable(stack.label)
                    {
                        stack.damage = stack
                            .damage
                            .saturating_add(amount.floor().min(1000.0) as u16 + 1);
                        if stack.damage >= max {
                            *stack = inventory::ItemStack::EMPTY;
                            broke = true;
                        }
                        c.inv_touched = true;
                    }
                }
                (c.pos, broke)
            }
            _ => return false,
        };
        self.send_inventory(addr);
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(
                if broke {
                    bedrock::SOUND_BREAK
                } else {
                    "item.shield.block"
                },
                at,
                "",
                false,
                -1,
            ),
        );
        if broke {
            self.show_held(addr);
        }
        true
    }

    fn hurt(&mut self, addr: &SocketAddr, amount: f32, cause: Cause) {
        // Mécaniques coupées dans basalt.yml (section gameplay) ou par pvp=off
        let rules = &self.cfg.vanilla;
        let off = match &cause {
            Cause::Fall => !rules.fall_damage,
            Cause::Fire => !rules.fire_damage,
            Cause::Drown => !rules.drowning,
            Cause::Block(contact::Hazard::Freeze) => !self.cfg.rules.flag("freezeDamage"),
            Cause::Block(_) => !rules.block_damage,
            Cause::Player(_) => !rules.pvp,
            _ => false,
        };
        if off {
            return;
        }
        // Les coups des créatures suivent la difficulté (pas la foudre) ; en paisible, ils ne
        // font rien
        let amount = match &cause {
            Cause::Mob(by) if *by != weather::BOLT_NAME => {
                if self.cfg.difficulty == Difficulty::Peaceful {
                    return;
                }
                self.cfg.difficulty.scale_damage(amount)
            }
            _ => amount,
        };
        let tick = self.tick;
        let unstoppable = matches!(cause, Cause::Void | Cause::Command);
        // Coup reçu pendant l'invulnérabilité : ce que le coup précédent avait déjà fait
        let mut shielded: Option<f32> = None;
        match self.clients.get(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                if c.mode.is_spectator() || (!c.mode.takes_damage() && !unstoppable) {
                    return;
                }
                // Une demi-seconde d'invulnérabilité après un coup, comme dans le jeu : entouré
                // de monstres, on n'encaisse pas un coup par monstre et par seconde. Seul un
                // coup plus fort que le précédent passe, pour la différence.
                // (entre joueurs, le délai se règle : `players.hit-delay`, pour le PvP en combo)
                let delay = if matches!(cause, Cause::Player(_)) {
                    self.cfg.hit_delay
                } else {
                    10
                };
                if matches!(cause, Cause::Player(_) | Cause::Mob(_))
                    && c.hurt_at > 0
                    && tick.saturating_sub(c.hurt_at) < delay
                {
                    if matches!(cause, Cause::Player(_)) || amount <= c.hurt_amount {
                        return;
                    }
                    shielded = Some(c.hurt_amount);
                }
            }
            _ => return,
        }
        // Un coup fatigue, et réveille
        if !matches!(cause, Cause::Hunger) {
            self.exhaust(addr, 0.1);
            self.wake(addr);
        }
        // Écouteurs : annulation, dégâts modifiés
        let mut amount = amount;
        let (label, damager) = match &cause {
            Cause::Fall => ("FALL", None),
            Cause::Void => ("VOID", None),
            Cause::Player(by) => ("ENTITY_ATTACK", Some(by.clone())),
            Cause::Command => ("SUICIDE", None),
            Cause::Plugin => ("CUSTOM", None),
            Cause::Mob(_) => ("ENTITY_ATTACK", None),
            Cause::Hunger => ("STARVATION", None),
            Cause::Poison | Cause::Magic => ("MAGIC", None),
            Cause::Fire => ("FIRE_TICK", None),
            Cause::Drown => ("DROWNING", None),
            Cause::Block(contact::Hazard::Cactus | contact::Hazard::Berries) => ("CONTACT", None),
            Cause::Block(contact::Hazard::Magma) => ("FIRE", None),
            Cause::Block(contact::Hazard::Wall) => ("SUFFOCATION", None),
            Cause::Block(contact::Hazard::Stalactite) => ("FALLING_BLOCK", None),
            Cause::Block(contact::Hazard::Stalagmite) => ("FALL", None),
            Cause::Block(contact::Hazard::Freeze) => ("FREEZE", None),
        };
        if self.plugins.listens("EntityDamageEvent") {
            let mut fields = vec![
                ("entity", self.name_json(addr)),
                ("cause", Json::Str(label.into())),
                ("baseDamage", Json::Num(amount as f64)),
            ];
            let pvp = damager.is_some();
            if let Some(by) = damager {
                fields.push(("damager", Json::Str(by)));
                // Recul du coup, réglable par l'écouteur (setKnockback, setKnockbackVertical)
                fields.push(("knockback", Json::Num(self.cfg.knockback as f64)));
                fields.push((
                    "knockbackVertical",
                    Json::Num(self.cfg.knockback_vertical as f64),
                ));
            }
            let out = self.fire("EntityDamageEvent", fields);
            if cancelled(&out) {
                return;
            }
            if pvp {
                let num = |k: &str| {
                    out.as_ref()
                        .and_then(|v| v.get(k))
                        .and_then(|n| n.as_f64())
                        .map(|n| n.clamp(-10.0, 10.0) as f32)
                };
                if let (Some(h), Some(v)) = (num("knockback"), num("knockbackVertical")) {
                    self.pvp_knock = Some((h, v));
                }
            }
            if let Some(n) = out
                .as_ref()
                .and_then(|v| v.get("baseDamage"))
                .and_then(|n| n.as_f64())
            {
                amount = n.clamp(0.0, 1.0e6) as f32;
            }
        }
        // Bouclier levé du côté d'où vient le coup : rien ne passe, le bouclier s'use
        self.hurt_blocked = false;
        if let Some(from) = self.hurt_from.take() {
            if self.cfg.vanilla.shields && self.shield_parries(addr, from, amount) {
                self.hurt_blocked = true;
                return;
            }
        }
        // Résistance : un cinquième de moins par niveau (sauf le vide, les commandes et la faim)
        if !unstoppable && !matches!(cause, Cause::Hunger) {
            let level = self.effect_level(addr, effects::RESISTANCE);
            amount *= (1.0 - 0.2 * level as f32).max(0.0);
        }
        let full = amount;
        if let Some(already) = shielded {
            amount = (amount - already).max(0.0);
        }
        // L'armure absorbe une part des coups (pas la chute, la faim, le vide ni l'étouffement),
        // et s'use ; le cactus, le magma et les baies comptent comme des coups
        let blow = matches!(
            cause,
            Cause::Player(_)
                | Cause::Mob(_)
                | Cause::Block(
                    contact::Hazard::Cactus | contact::Hazard::Magma | contact::Hazard::Berries
                )
        );
        if blow && amount > 0.0 {
            amount = self.armour_takes(addr, amount);
        }
        // Armure enchantée : chaque point de protection retire 4 % (80 % au plus). La
        // protection vaut un point par niveau contre tout ; la protection contre le feu deux
        // contre le feu, la chute amortie trois contre les chutes, les protections contre les
        // projectiles et les explosions deux contre les leurs.
        if (blow || matches!(cause, Cause::Fire | Cause::Fall)) && amount > 0.0 {
            use crate::item::enchant::{
                BLAST_PROTECTION, FEATHER_FALLING, FIRE_PROTECTION, PROJECTILE_PROTECTION,
                PROTECTION,
            };
            let by = self.hurt_by;
            let points: u32 = self
                .clients
                .get(addr)
                .map(|c| {
                    c.inv
                        .armor
                        .slots
                        .iter()
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            s.ench.level(PROTECTION) as u32
                                + if matches!(
                                    cause,
                                    Cause::Fire | Cause::Block(contact::Hazard::Magma)
                                ) {
                                    2 * s.ench.level(FIRE_PROTECTION) as u32
                                } else {
                                    0
                                }
                                + if matches!(cause, Cause::Fall) {
                                    3 * s.ench.level(FEATHER_FALLING) as u32
                                } else {
                                    0
                                }
                                + if by == 1 {
                                    2 * s.ench.level(PROJECTILE_PROTECTION) as u32
                                } else {
                                    0
                                }
                                + if by == 2 {
                                    2 * s.ench.level(BLAST_PROTECTION) as u32
                                } else {
                                    0
                                }
                        })
                        .sum()
                })
                .unwrap_or(0);
            amount *= 1.0 - points.min(20) as f32 * 0.04;
        }
        let (id, dead) = match self.clients.get_mut(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                // (un coup plus fort pendant l'invulnérabilité ne la prolonge pas)
                if shielded.is_none() {
                    c.hurt_at = tick;
                }
                c.hurt_amount = full;
                let d = match c.data.as_mut() {
                    Some(d) => d,
                    None => return,
                };
                if unstoppable {
                    d.health = 0.0;
                } else {
                    d.damage(amount);
                }
                (c.id, d.is_dead())
            }
            _ => return,
        };
        // Le joueur rougit, chez lui et chez ceux qui le voient
        self.actor_event_around(addr, id, bedrock::EVENT_HURT);
        self.sync_attributes(addr);
        if dead {
            // (le totem ne sauve ni du vide ni d'une commande)
            if !unstoppable && self.totem_saves(addr) {
                return;
            }
            self.die(addr, cause);
        }
    }

    /// Événement d'un joueur (dégât, mort…) envoyé à lui-même et à ceux qui le voient.
    fn actor_event_around(&mut self, addr: &SocketAddr, id: i64, event: u8) {
        if self.refused_extras.contains(&bedrock::ID_ACTOR_EVENT) {
            return;
        }
        let packet = bedrock::actor_event(id, event, 0);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ACTOR_EVENT, &packet);
        }
    }

    /// Mort d'un joueur : écran de mort chez lui, chute du personnage chez les autres, message
    /// à tous. Son inventaire tombe au sol, comme dans le jeu.
    fn die(&mut self, addr: &SocketAddr, cause: Cause) {
        self.dismount(addr);
        self.drop_pearls(addr);
        let tick = self.tick;
        let (id, name) = match self.clients.get_mut(addr) {
            Some(c) if c.dead.is_none() => {
                c.dead = Some(tick);
                c.fall_peak = None;
                c.sleeping = None;
                c.eating = None;
                if let Some(d) = c.data.as_mut() {
                    d.health = 0.0;
                }
                let shown = c
                    .data
                    .as_ref()
                    .map(|d| d.display_name.clone())
                    .or_else(|| c.name.clone())
                    .unwrap_or_default();
                (c.id, shown)
            }
            _ => return,
        };
        // Message de mort : une clé des fichiers de langue (lang/), et le tueur
        let (key, other, mob) = match &cause {
            Cause::Fall => ("death.fall", None, false),
            Cause::Void => ("death.void", None, false),
            Cause::Player(by) => {
                let shown = self
                    .addr_of(by)
                    .and_then(|a| self.clients.get(&a))
                    .and_then(|c| c.data.as_ref())
                    .map(|d| d.display_name.clone())
                    .unwrap_or_else(|| by.clone());
                ("death.player", Some(shown), false)
            }
            Cause::Command | Cause::Plugin => ("death.generic", None, false),
            Cause::Hunger => ("death.hunger", None, false),
            Cause::Poison => ("death.poison", None, false),
            Cause::Magic => ("death.magic", None, false),
            Cause::Fire => ("death.fire", None, false),
            Cause::Drown => ("death.drown", None, false),
            Cause::Mob(by) => ("death.mob", Some(by.to_string()), true),
            Cause::Block(contact::Hazard::Cactus) => ("death.cactus", None, false),
            Cause::Block(contact::Hazard::Magma) => ("death.magma", None, false),
            Cause::Block(contact::Hazard::Berries) => ("death.berries", None, false),
            Cause::Block(contact::Hazard::Wall) => ("death.wall", None, false),
            Cause::Block(contact::Hazard::Stalactite) => ("death.stalactite", None, false),
            Cause::Block(contact::Hazard::Stalagmite) => ("death.stalagmite", None, false),
            Cause::Block(contact::Hazard::Freeze) => ("death.freeze", None, false),
        };
        // Précisions : la lave plutôt que le feu, la flèche plutôt que le coup, l'explosion…
        let key = if self.hurt_kind.is_empty() {
            key
        } else {
            self.hurt_kind
        };
        // Tué par un joueur avec un objet qui porte un nom : le message le dit
        let weapon = match &cause {
            Cause::Player(by) if key == "death.player" => self
                .addr_of(by)
                .and_then(|a| self.clients.get(&a))
                .map(|c| c.inv.held())
                .filter(|h| !h.is_empty() && h.label != 0)
                .and_then(|h| crate::item::label::get(h.label))
                .map(|(n, _)| n)
                .filter(|n| !n.is_empty()),
            _ => None,
        };
        let key = if weapon.is_some() {
            "death.player.item"
        } else {
            key
        };
        // (le tueur d'une créature est nommé en français dans Basalt : son nom dans la langue
        // du lecteur vient des lignes « killer. » de lang/, sinon il reste tel quel)
        let render = |lang: &str| -> String {
            let reader = if lang.is_empty() {
                crate::lang::default_lang()
            } else {
                lang.to_string()
            };
            let other = other.as_deref().map(|o| {
                if mob {
                    crate::lang::exact(&reader, &format!("killer.{}", o))
                        .unwrap_or_else(|| o.to_string())
                } else {
                    o.to_string()
                }
            });
            match &other {
                Some(o) if weapon.is_some() => crate::lang::tr(
                    lang,
                    key,
                    &[name.as_str(), o.as_str(), weapon.as_deref().unwrap_or("")],
                ),
                Some(o) => crate::lang::tr(lang, key, &[name.as_str(), o.as_str()]),
                None => crate::lang::tr(lang, key, &[name.as_str()]),
            }
        };
        let message = render("");
        let default = message.clone();
        // Écouteurs : message de mort, inventaire gardé
        let out = self.fire(
            "PlayerDeathEvent",
            vec![
                ("player", self.name_json(addr)),
                ("deathMessage", Json::Str(message.clone())),
                ("keepInventory", Json::Bool(self.cfg.keep_inventory)),
            ],
        );
        let message = text_of(&out, "deathMessage", 512).unwrap_or(message);
        let keep = out
            .as_ref()
            .and_then(|v| v.get("keepInventory"))
            .and_then(|k| k.as_bool())
            .unwrap_or(self.cfg.keep_inventory);
        self.actor_event_around(addr, id, bedrock::EVENT_DEATH);
        // Son inventaire tombe au sol autour de lui, sauf avec keep-inventory=true. Si le jeu
        // refuse les objets au sol, il est perdu (comme un objet tombé dans la lave).
        if !keep {
            // L'expérience est perdue avec le reste
            if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.xp_level = 0;
                d.xp_progress = 0.0;
            }
            let mut stuff: Vec<inventory::ItemStack> = Vec::new();
            let at = match self.clients.get_mut(addr) {
                Some(c) => {
                    for slots in [
                        &mut c.inv.main.slots,
                        &mut c.inv.armor.slots,
                        &mut c.inv.offhand.slots,
                    ] {
                        for s in slots.iter_mut() {
                            if !s.is_empty() {
                                // (malédiction de disparition : l'objet ne tombe pas, il disparaît)
                                if crate::item::banner::enchants_of(s)
                                    .level(crate::item::enchant::VANISHING)
                                    == 0
                                {
                                    stuff.push(*s);
                                }
                                *s = inventory::ItemStack::EMPTY;
                            }
                        }
                    }
                    c.inv_touched = true;
                    c.pos
                }
                None => return,
            };
            if !stuff.is_empty() {
                for (n, stack) in stuff.into_iter().enumerate() {
                    // Éparpillés autour du corps, avec un petit élan au hasard
                    let spot = (at.0, at.1 - player_eye_height() + 0.5, at.2);
                    let vel = self.scatter(n as u64, 0.2);
                    self.drop_stack(spot, vel, stack, 40);
                }
                self.send_inventory_with(addr, true);
            }
        }
        // (inchangé par un plugin : chacun le lit dans sa langue)
        let translated = message == default;
        if !self.refused_extras.contains(&bedrock::ID_DEATH_INFO) {
            let own = if translated {
                render(
                    &self
                        .clients
                        .get(addr)
                        .map(|c| c.lang.clone())
                        .unwrap_or_default(),
                )
            } else {
                message.clone()
            };
            self.send(addr, bedrock::ID_DEATH_INFO, &bedrock::death_info(&own));
        }
        if !self.refused_extras.contains(&bedrock::ID_RESPAWN) {
            let spawn = self.spawn_point();
            self.send(
                addr,
                bedrock::ID_RESPAWN,
                &bedrock::respawn(spawn, bedrock::RESPAWN_SEARCHING, id),
            );
        }
        // (règle showDeathMessages coupée : la console le note, le tchat n'en dit rien)
        if !message.is_empty() {
            info!("{}", crate::log::clean(&message, 128));
        }
        if !message.is_empty() && self.rule_on("showDeathMessages") {
            if translated {
                let readers = self.readers();
                for (a, lang) in readers {
                    self.send(&a, bedrock::ID_TEXT, &bedrock::text_raw(&render(&lang)));
                }
            } else {
                self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
            }
        }
        // Règle doImmediateRespawn : pas d'écran de mort, il revient tout de suite
        if self.rule_on("doImmediateRespawn") {
            self.respawn(addr);
        }
    }

    /// Choisit le terrain du monde (celui déjà enregistré, sinon `level-type` et `level-seed`),
    /// recharge les modifications et place le point d'apparition.
    fn open_world(&mut self) {
        use crate::world::generator::{parse_seed, Generator, Kind, Palette};
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let (kind, seed, created) = match crate::world::World::stored_generator(&dir) {
            Ok(Some((kind, seed))) => {
                if crate::world::World::stored_was_legacy(&dir) {
                    warn!("Ce monde a été créé avec l'ancien terrain de Basalt, qui n'existe plus : il continue avec le terrain du jeu (vanilla). Vos constructions sont gardées, mais le relief autour d'elles a changé ; pour repartir d'un monde neuf, changez level-name.");
                }
                (kind, seed, false)
            }
            Ok(None) => (
                Kind::from_config(&self.cfg.level_type),
                parse_seed(&self.cfg.level_seed),
                true,
            ),
            Err(e) => {
                warn!("Monde illisible ({}) : terrain plat, l'ancien fichier sera remplacé au prochain enregistrement", e);
                (Kind::Flat, 0, false)
            }
        };
        let palette = {
            let data = &self.data;
            let resolve = |name: &str| data.as_ref().and_then(|d| d.state_from_spec(name));
            // Plans officiels des structures (fichiers du serveur de Mojang), s'ils sont là
            let templates = ["structures", "structures.zip"].iter().map(Path::new).find(|p| p.exists()).and_then(|p| {
                match crate::world::templates::Templates::load(p, &resolve) {
                    Ok(t) => {
                        info!("Structures : {} plans officiels chargés depuis {}", t.count(), p.display());
                        Some(std::sync::Arc::new(t))
                    }
                    Err(e) => {
                        warn!("Structures : plans de {} illisibles ({}) ; structures faites à la main", p.display(), e);
                        None
                    }
                }
            });
            Palette::new(&resolve).with_templates(templates)
        };
        let generator = if kind == Kind::Plugin {
            // Générateur fourni par un plugin : plugins/<plugin>/generators/<nom>.lua
            let name = if created {
                self.cfg
                    .level_type
                    .trim()
                    .split_once(':')
                    .map(|x| x.1)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            } else {
                crate::world::World::stored_plugin(&dir).unwrap_or_default()
            };
            let loaded = match self.data.clone() {
                Some(data) => crate::plugin::generator::LuaGenerator::load(
                    Path::new(&self.cfg.plugins_dir),
                    &name,
                    seed,
                    data,
                    self.cfg.plugin_memory_mb,
                ),
                None => Err("données du jeu absentes".to_string()),
            };
            let loaded = match loaded {
                Ok(g) => {
                    info!(
                        "Générateur « {} » fourni par le plugin {}",
                        g.name, g.plugin
                    );
                    Some(g)
                }
                Err(e) => {
                    error!("Générateur « {} » : {} — le terrain reste vide tant qu'il manque (rien n'est perdu : le terrain n'est jamais enregistré)", name, e);
                    None
                }
            };
            Generator::with_plugin(&name, seed, palette, loaded)
        } else {
            Generator::new(kind, seed, palette)
        };
        let stored = generator.stored_name();
        let tiles = std::mem::take(&mut self.world.tiles);
        self.world = crate::world::World::with_generator(generator);
        self.world.tiles = tiles;
        // Le monde est rangé comme le fait le jeu : level.dat, et les chunks dans db/. Un monde
        // venu du jeu (sans la marque de Basalt dans level.dat) est servi tel qu'il est.
        let level = crate::world::mojang::read_level(&dir).ok().flatten();
        // Nether ou End d'un monde du jeu : ce monde-ci lit et écrit sa dimension directement
        // dans la base du monde d'origine (voir `import_dimensions`)
        let linked = level
            .as_ref()
            .and_then(|l| {
                Some((
                    l.str_of("BasaltLinkedWorld")?.to_string(),
                    l.get("BasaltDimension")?.as_int()?,
                ))
            })
            .filter(|(name, d)| realms::valid_name(name) && (1..=2).contains(d));
        let native = linked.is_none()
            && level
                .as_ref()
                .map(|l| l.get("BasaltGenerator").is_some())
                .unwrap_or(true);
        if let Some(data) = self.data.clone() {
            self.world.attach_game_data(data.clone());
            let opened = match &linked {
                Some((name, dimension)) => match dir
                    .parent()
                    .map(|p| p.join(name))
                    .filter(|source| source.join("db").is_dir())
                {
                    Some(source) => crate::world::mojang::Store::open_dimension(
                        &source,
                        *dimension,
                        data.table.clone(),
                        false,
                    ),
                    None => Err(format!(
                        "le monde d'origine « {} » est introuvable à côté de ce dossier",
                        name
                    )),
                },
                None => crate::world::mojang::Store::open(&dir, data.table.clone(), native),
            };
            match opened {
                Ok(store) => self.world.attach_store(store),
                Err(e) => error!("Base du monde illisible dans {} ({}) : le monde repart du terrain généré, sans ce qui y était enregistré", dir.join("db").display(), e),
            }
        }
        if let Some((name, dimension)) = &linked {
            info!("{} du monde du jeu « {} » : ses chunks sont lus et enregistrés dans la base de ce monde", if *dimension == 1 { "Nether" } else { "End" }, name);
        } else if !native {
            info!("Monde venu du jeu : ses chunks enregistrés sont repris tels quels (blocs, coffres, fours, panneaux, heure, météo et créatures), et les changements y sont enregistrés au format du jeu");
        }
        match self.world.load(&dir) {
            Ok(0) => {}
            Ok(n) if self.world.db_store().is_some() => info!("Ancien format repris : {} blocs modifiés, convertis au format du jeu au prochain enregistrement", n),
            Ok(n) => info!("Monde rechargé : {} blocs modifiés", n),
            Err(e) => warn!("Monde non rechargé ({}) : le serveur repart d'un terrain neuf, l'ancien fichier sera remplacé au prochain enregistrement", e),
        }
        if created {
            info!("Nouveau monde : terrain {}, graine {}", stored, seed as i64);
        } else {
            info!("Terrain du monde : {}, graine {}", stored, seed as i64);
        }
        self.spawn = self.find_spawn();
        // Le Nether est fermé par un plafond : on y arrive dans une salle dégagée au milieu de
        // la caverne (creusée à la création du monde), pas sur le toit
        if self.world.generator().kind == crate::world::generator::Kind::Nether {
            let (x, _, z) = self.spawn;
            if let (true, Some(floor)) = (
                created,
                self.data
                    .as_ref()
                    .and_then(|d| d.state_from_spec("minecraft:netherrack")),
            ) {
                let air = self.world.air;
                for dx in -3..=3 {
                    for dz in -3..=3 {
                        self.world.set(x + dx, 63, z + dz, floor);
                        for y in 64..=67 {
                            self.world.set(x + dx, y, z + dz, air);
                        }
                    }
                }
            }
            self.spawn = (x, 64, z);
            if !created {
                // (monde déjà enregistré, ou Nether repris d'un monde du jeu : le point gardé dans
                // level.dat, déplacé au besoin vers le sol dégagé le plus proche dans sa colonne)
                let int = |key: &str| {
                    level
                        .as_ref()
                        .and_then(|l| l.get(key))
                        .and_then(|t| t.as_i64())
                        .filter(|v| v.abs() < 30_000_000)
                        .map(|v| v as i32)
                };
                if let (Some(sx), Some(sz)) = (int("SpawnX"), int("SpawnZ")) {
                    let free = |s: &Self, y: i32| !s.blocks_movement(s.world.get(sx, y, sz));
                    let stand = |s: &Self, y: i32| {
                        s.blocks_movement(s.world.get(sx, y - 1, sz))
                            && free(s, y)
                            && free(s, y + 1)
                    };
                    let wanted = int("SpawnY").unwrap_or(64).clamp(32, 120);
                    let y = (0..90)
                        .flat_map(|d| [wanted + d, wanted - d])
                        .find(|y| (32..=120).contains(y) && stand(self, *y))
                        .unwrap_or(wanted);
                    self.spawn = (sx, y, sz);
                }
            }
        }
        // Un monde sans sol (void) : à sa création, une petite plateforme attend les joueurs
        // au point d'apparition, sinon ils tomberaient dans le vide dès leur arrivée
        if self.spawn.1 < crate::world::MIN_Y + 1 {
            let (x, _, z) = self.spawn;
            if let (true, Some(stone)) = (
                created,
                self.data
                    .as_ref()
                    .and_then(|d| d.state_from_spec("minecraft:stone")),
            ) {
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        self.world.set(x + dx, 63, z + dz, stone);
                    }
                }
            }
            self.spawn = (x, 64, z);
        }
        // Un monde venu du jeu garde son point d'apparition (la hauteur est recalculée si le
        // jeu ne l'avait pas fixée)
        if let (false, Some(level)) = (native, &level) {
            let int = |key: &str| {
                level
                    .get(key)
                    .and_then(|t| t.as_i64())
                    .filter(|v| v.abs() < 30_000_000)
                    .map(|v| v as i32)
            };
            if let (Some(x), Some(z)) = (int("SpawnX"), int("SpawnZ")) {
                let top = self.world.highest(x, z, &|state| {
                    self.blocks_movement(state) && !self.is_leaves(state)
                }) + 1;
                let y = int("SpawnY")
                    .filter(|y| (crate::world::MIN_Y..=crate::world::MAX_Y).contains(y))
                    .unwrap_or(top);
                self.spawn = (
                    x,
                    if top > crate::world::MIN_Y {
                        y
                    } else {
                        y.max(64)
                    },
                    z,
                );
            }
        }
        // Point d'apparition choisi avec /setworldspawn (ou par un plugin) : il passe avant
        // celui que le serveur calcule
        if let Some(fixed) = std::fs::read_to_string(dir.join("spawn.txt"))
            .ok()
            .and_then(|t| {
                let v: Vec<i32> = t
                    .split_whitespace()
                    .filter_map(|n| n.parse().ok())
                    .collect();
                (v.len() == 3
                    && v[0].abs() < 30_000_000
                    && v[2].abs() < 30_000_000
                    && (crate::world::MIN_Y..=crate::world::MAX_Y).contains(&v[1]))
                .then(|| (v[0], v[1], v[2]))
            })
        {
            self.spawn = fixed;
        }
        if created {
            // Le type de terrain, la graine et le point d'apparition sont enregistrés tout de suite
            self.world.dirty = true;
            let _ = std::fs::create_dir_all(&dir);
            let info = self.level_info();
            if let Err(e) = self.world.plan_save(info).write(&dir) {
                warn!(
                    "Nouveau monde non enregistré dans {} : {}",
                    dir.display(),
                    e
                );
            }
        }
        self.liquids = self
            .data
            .as_deref()
            .and_then(crate::world::liquid::Liquids::new);
        self.redstone = self
            .data
            .as_ref()
            .map(|_| crate::world::redstone::Redstone::new(self.world.air));
        self.pistons.clear();
    }

    /// Un bloc a changé : l'eau et la lave voisines seront recalculées.
    fn liquid_neighbours(&mut self, pos: (i32, i32, i32)) {
        if let Some(l) = self.liquids.as_mut() {
            l.block_changed(&self.world, self.tick, pos);
        }
    }

    /// Fait couler l'eau et la lave dont la mise à jour est arrivée à échéance.
    fn flow_liquids(&mut self) {
        if !self.cfg.vanilla.liquid_flow {
            return;
        }
        let Some(mut liquids) = self.liquids.take() else {
            return;
        };
        let changed = {
            let data = self.data.as_ref();
            let washable = |state: u32| {
                data.and_then(|d| d.block_name(state))
                    .map(washed_away)
                    .unwrap_or(false)
            };
            liquids.tick(&mut self.world, self.tick, &washable)
        };
        let before = std::mem::take(&mut liquids.before);
        self.liquids = Some(liquids);
        // Les plugins peuvent refuser que l'eau ou la lave gagne un bloc (BlockSpreadEvent) :
        // le bloc redevient ce qu'il était
        let changed: Vec<(i32, i32, i32, u32)> =
            if self.plugins.listens("BlockSpreadEvent") && before.len() == changed.len() {
                let mut kept = Vec::with_capacity(changed.len());
                for ((x, y, z, state), old) in changed.into_iter().zip(before) {
                    let name = self
                        .data
                        .as_ref()
                        .and_then(|d| d.block_name(state))
                        .unwrap_or("")
                        .to_string();
                    let fields = vec![
                        ("block", self.block_json(old, (x, y, z))),
                        ("newBlock", Json::Str(name)),
                        ("world", Json::Str(self.realm.clone())),
                    ];
                    if cancelled(&self.fire("BlockSpreadEvent", fields)) {
                        self.world.set(x, y, z, old);
                    } else {
                        kept.push((x, y, z, state));
                    }
                }
                kept
            } else {
                changed
            };
        for (x, y, z, state) in changed {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, state),
                None,
            );
        }
    }

    /// Envoie un joueur sur un autre serveur (réseau de serveurs) : ses données sont
    /// enregistrées, puis son jeu se connecte à l'adresse donnée.
    fn transfer_player(&mut self, addr: &SocketAddr, host: &str, port: i64) -> Result<(), String> {
        let host = host.trim();
        if host.is_empty()
            || host.len() > 253
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:[]_".contains(c))
        {
            return Err(format!(
                "adresse invalide : {}",
                crate::log::clean(host, 64)
            ));
        }
        if !(1..=65535).contains(&port) {
            return Err("port invalide (1 à 65535)".into());
        }
        let Some(c) = self.clients.get(addr) else {
            return Err("joueur absent".into());
        };
        if self.link.has(addr) && self.gesture_held(c) {
            // Derrière le proxy, en plein geste (un coup qui le transfère) : le transfert
            // attend qu'il ait relâché (voir `proxied::GESTURE_SETTLE`)
            let until = self.tick + proxied::GESTURE_WAIT_MAX;
            if let Some(c) = self.clients.get_mut(addr) {
                c.transfer_pending = Some((host.to_string(), port, until));
            }
            return Ok(());
        }
        self.store_player(c);
        if self.link.has(addr) {
            // Derrière le proxy : transfert sans écran de chargement
            if let Some(c) = self.clients.get_mut(addr) {
                c.transfer_pending = None;
            }
            return self.transfer_by_proxy(addr, host, port);
        }
        info!(
            "{} part vers {}:{}",
            c.name.as_deref().unwrap_or("?"),
            host,
            port
        );
        self.send(
            addr,
            bedrock::ID_TRANSFER,
            &bedrock::transfer(host, port as u16),
        );
        Ok(())
    }

    /// Fixe le point d'apparition du monde où se trouve le serveur, pour tous : enregistré
    /// avec le monde (`spawn.txt`, et dans level.dat pour le jeu).
    fn set_world_spawn(&mut self, at: (i32, i32, i32)) -> Result<(), String> {
        if at.0.abs() >= 30_000_000
            || at.2.abs() >= 30_000_000
            || !(crate::world::MIN_Y..=crate::world::MAX_Y).contains(&at.1)
        {
            return Err("coordonnées hors du monde".into());
        }
        self.spawn = at;
        self.world.dirty = true;
        let players: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.stage == Stage::InGame)
            .map(|(a, _)| *a)
            .collect();
        for a in players {
            self.send_world_spawn(&a);
        }
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("spawn.txt");
        let text = format!("{} {} {}\n", at.0, at.1, at.2);
        crate::background::DISK.run(move || {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
            if let Err(e) = std::fs::write(&path, text) {
                warn!("Point d'apparition non enregistré : {}", e);
            }
        });
        info!(
            "Point d'apparition du monde « {} » : {} {} {}",
            self.realm, at.0, at.1, at.2
        );
        Ok(())
    }

    /// Dit au jeu où est le point d'apparition du monde (ce que vise la boussole). Il est
    /// toujours dans le monde normal : au Nether et dans l'End, la boussole tourne, comme en
    /// vanilla.
    fn send_world_spawn(&mut self, addr: &SocketAddr) {
        let (x, y, z) = self.spawn;
        self.send(
            addr,
            bedrock::ID_SET_SPAWN_POSITION,
            &bedrock::world_spawn(x, y, z, 0),
        );
    }

    /// Point de réapparition (à hauteur des yeux).
    fn spawn_point(&self) -> (f32, f32, f32) {
        (
            self.spawn.0 as f32 + 0.5,
            self.spawn.1 as f32 + player_eye_height(),
            self.spawn.2 as f32 + 0.5,
        )
    }

    /// Point d'apparition du monde : sur le terrain généré, au-dessus du premier bloc plein
    /// (pas sur les feuilles d'un arbre), près de l'origine.
    fn find_spawn(&self) -> (i32, i32, i32) {
        let (x, _, z) = self.world.generator().spawn();
        let y = self.world.highest(x, z, &|state| {
            self.blocks_movement(state) && !self.is_leaves(state)
        });
        (x, y + 1, z)
    }

    /// Bloc dans lequel on ne peut pas se tenir (ni air, ni liquide, ni plante, ni neige fine).
    fn blocks_movement(&self, state: u32) -> bool {
        if state == self.world.air {
            return false;
        }
        match self.data.as_ref().and_then(|d| d.block_name(state)) {
            Some(n) if !n.starts_with("minecraft:") => crate::block::custom::find(n)
                .map(|b| b.solid)
                .unwrap_or(true),
            Some(n) => {
                !(n.contains("water")
                    || n.contains("lava")
                    || n == "minecraft:fire"
                    || n == "minecraft:soul_fire"
                    || (n.contains("grass") && !n.contains("grass_block"))
                    || n.contains("snow_layer")
                    || n.contains("dandelion")
                    || n.contains("poppy")
                    || n.contains("sapling"))
            }
            None => true,
        }
    }

    /// Bloc de feuilles ?
    fn is_leaves(&self, state: u32) -> bool {
        self.data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .map(|n| n.contains("leaves"))
            .unwrap_or(false)
    }

    /// Le joueur a cliqué sur « Réapparaître » : il revient au point de réapparition, en pleine
    /// santé. Ceux qui le voyaient le voient disparaître, puis réapparaître là-bas.
    fn respawn(&mut self, addr: &SocketAddr) {
        if let Some(c) = self.clients.get_mut(addr) {
            c.drawing = None;
            // (le temps passé mort ne compte pas pour la surveillance des jeux figés)
            c.last_input = Instant::now();
        }
        // La mort efface tous les effets, éteint le feu et repose le joueur
        self.clear_effects(addr, None);
        self.extinguish(addr);
        let now = self.world_time();
        if let Some(c) = self.clients.get_mut(addr) {
            c.rested_at = now;
        }
        if self
            .clients
            .get(addr)
            .map(|c| c.dead.is_none())
            .unwrap_or(true)
        {
            return;
        }
        // (ancre de réapparition chargée dans ce monde, au Nether : on y revient, sans quitter le Nether)
        let anchored = self.anchored_here(addr);
        let mut spawn = self.respawn_point(addr);
        let mut placed_by_plugin = false;
        // Écouteurs : point de réapparition (aux pieds du joueur, comme dans PocketMine)
        if self.plugins.listens("PlayerRespawnEvent") {
            let feet = Json::Obj(vec![
                ("x".into(), Json::Num(spawn.0 as f64)),
                (
                    "y".into(),
                    Json::Num((spawn.1 - player_eye_height()) as f64),
                ),
                ("z".into(), Json::Num(spawn.2 as f64)),
            ]);
            let out = self.fire(
                "PlayerRespawnEvent",
                vec![("player", self.name_json(addr)), ("respawnPosition", feet)],
            );
            let at = out.as_ref().and_then(|v| v.get("respawnPosition"));
            let coord = |k: &str| {
                at.and_then(|p| p.get(k))
                    .and_then(|n| n.as_f64())
                    .filter(|n| n.abs() < 3.0e7)
            };
            if let (Some(x), Some(y), Some(z)) = (coord("x"), coord("y"), coord("z")) {
                spawn = (
                    x as f32,
                    (y as f32).clamp(-64.0, 320.0) + player_eye_height(),
                    z as f32,
                );
                placed_by_plugin = true;
            }
        }
        let id = match self.clients.get_mut(addr) {
            Some(c) if c.dead.is_some() => {
                c.dead = None;
                c.fall_peak = None;
                c.saturation = 5.0;
                c.exhaustion = 0.0;
                c.food_timer = 0;
                c.pos = spawn;
                c.moved_tick = self.tick + 1;
                if let Some(d) = c.data.as_mut() {
                    d.health = d.max_health;
                    d.food = 20.0;
                }
                c.id
            }
            _ => return,
        };
        if !self.refused_extras.contains(&bedrock::ID_RESPAWN) {
            self.send(
                addr,
                bedrock::ID_RESPAWN,
                &bedrock::respawn(spawn, bedrock::RESPAWN_READY, id),
            );
        }
        // Le jeu garde la petite boîte du corps tombé à terre : sans ce rappel de ses
        // indicateurs, de sa boîte (0,6 sur 1,8) et de sa taille, le joueur revenu à la vie
        // passait sous un bloc comme s'il rampait ou nageait
        // (air plein et son maximum : sans eux, le jeu montrait les bulles hors de l'eau)
        if let Some(c) = self.clients.get_mut(addr) {
            c.air = bedrock::PLAYER_AIR as i32;
            c.shown_under = false;
        }
        let body = [
            (0u32, bedrock::Meta::Long(bedrock::OWN_PLAYER_FLAGS)),
            (7, bedrock::Meta::Short(bedrock::PLAYER_AIR)),
            (42, bedrock::Meta::Short(bedrock::PLAYER_AIR)),
            (38, bedrock::Meta::Float(1.0)),
            (53, bedrock::Meta::Float(0.6)),
            (54, bedrock::Meta::Float(1.8)),
        ];
        self.send(
            addr,
            bedrock::ID_SET_ACTOR_DATA,
            &bedrock::set_actor_data(id, &body),
        );
        self.send_attributes(addr, true);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            if let Some(c) = self.clients.get_mut(&v) {
                c.visible.remove(&id);
            }
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
        // Mort dans l'End ou au Nether : on revient à son lit (ou au point d'apparition) dans
        // le monde d'où l'on était parti, comme dans le jeu
        if !placed_by_plugin
            && !anchored
            && matches!(
                self.world.generator().kind,
                crate::world::generator::Kind::End | crate::world::generator::Kind::Nether
            )
        {
            self.leave_end(addr);
        }
    }

    /// Dégâts ajoutés par une masse tenue en main (voir `on_attack`).
    fn mace_bonus(&mut self, addr: &SocketAddr, eye: (f32, f32, f32)) -> f32 {
        let Some(c) = self.clients.get(addr) else {
            return 0.0;
        };
        if self.held_name(c) != "mace" {
            return 0.0;
        }
        let fall = c
            .fall_peak
            .map(|p| p - (eye.1 - player_eye_height()))
            .unwrap_or(0.0)
            .max(0.0);
        let mut bonus = 5.0; // (6 au lieu du coup de poing)
        if fall > 1.5 {
            bonus +=
                4.0 * fall.min(3.0) + 2.0 * (fall - 3.0).clamp(0.0, 5.0) + (fall - 8.0).max(0.0);
            if let Some(c) = self.clients.get_mut(addr) {
                c.fall_peak = None;
            }
            let at = (eye.0, eye.1 - player_eye_height(), eye.2);
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(
                    if fall > 5.0 {
                        "mace.heavy_smash_ground"
                    } else {
                        "mace.smash_ground"
                    },
                    at,
                    "",
                    false,
                    -1,
                ),
            );
        }
        bonus
    }

    /// Les étoiles d'un coup critique, autour de l'entité frappée, pour ceux qui la voient.
    fn critical_stars(&mut self, id: i64) {
        if self.refused_extras.contains(&bedrock::ID_ANIMATE) {
            return;
        }
        let packet = bedrock::animate_critical(id);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && (c.id == id || c.visible.contains(&id) || c.mobs_seen.contains(&id))
            })
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ANIMATE, &packet);
        }
    }

    /// Où se trouve ce bateau, ce wagonnet, ce porte-armure ou ce tableau.
    fn fixture_pos(&self, id: i64) -> Option<(f32, f32, f32)> {
        self.boats
            .get(&id)
            .map(|b| b.pos)
            .or_else(|| self.carts.get(&id).map(|k| k.pos))
            .or_else(|| self.stands.get(&id).map(|s| s.pos))
            .or_else(|| {
                self.paintings
                    .get(&id)
                    .map(|p| (p.at.0 as f32 + 0.5, p.at.1 as f32, p.at.2 as f32 + 0.5))
            })
    }

    /// Ce joueur peut-il toucher à l'objet posé là (le casser, l'ouvrir, le dégarnir) ? Il
    /// doit être en jeu, en vie, pas spectateur, à huit blocs au plus, et les plugins de
    /// protection sont consultés comme pour un clic sur le bloc à cet endroit.
    fn may_touch_fixture(&mut self, addr: &SocketAddr, at: (f32, f32, f32)) -> bool {
        let near = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
            .is_some_and(|c| {
                (c.pos.0 - at.0).powi(2) + (c.pos.1 - at.1).powi(2) + (c.pos.2 - at.2).powi(2)
                    <= 8.0 * 8.0
            });
        let block = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        near && !self.interact_cancelled(addr, block)
    }

    /// Un joueur en frappe un autre.
    fn on_attack(&mut self, addr: &SocketAddr, target: u64) {
        let now = self.tick;
        if let Some(c) = self.clients.get_mut(addr) {
            c.last_gesture = now;
        }
        if self.cfg.debug {
            let found = self
                .clients
                .values()
                .find(|c| c.id as u64 == target)
                .map(|c| (c.name.clone().unwrap_or_default(), c.mode.label(), c.pos));
            debug!("[combat] {} frappe l'entité {} : {:?}", addr, target, found);
        }
        // Une boule de feu frappée repart dans l'autre sens
        if self.deflect(addr, target as i64) {
            return;
        }
        // Bateau, wagonnet, porte-armure, tableau : il faut être en vie, à portée de bras, pas
        // spectateur, et qu'aucun plugin de protection ne s'y oppose. Sans cela, un jeu modifié
        // les cassait (et ramassait leur contenu) de n'importe où, zone protégée comprise.
        if let Some(at) = self.fixture_pos(target as i64) {
            if !self.may_touch_fixture(addr, at) {
                return;
            }
        }
        // Un bateau frappé se casse
        if self.hit_boat(addr, target as i64) {
            return;
        }
        // Un porte-armure ou un tableau frappé
        if self.hit_fixture(addr, target as i64) || self.hit_cart(addr, target as i64) {
            return;
        }
        let prey = self.mobs.get(&(target as i64)).map(|m| m.species);
        let (from, eye, name, damage, weapon) = match self.clients.get(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                let held = c.inv.held();
                let tool = match (
                    held.is_empty(),
                    self.data.as_ref().and_then(|d| d.item_by_id(held.id)),
                ) {
                    (false, Some(def)) => VanillaItems::get(&def.name),
                    _ => VanillaItems::hand(),
                };
                // (tranchant : 1,25 de dégâts en plus par niveau)
                // (châtiment contre les morts-vivants, fléau contre les arthropodes : 2,5 par niveau)
                use crate::item::enchant::{BANE_OF_ARTHROPODS, SHARPNESS, SMITE};
                let special = match prey {
                    Some(s) if s.undead() => 2.5 * held.ench.level(SMITE) as f32,
                    Some(s) if s.arthropod() => 2.5 * held.ench.level(BANE_OF_ARTHROPODS) as f32,
                    _ => 0.0,
                };
                let damage = tool.attack_damage().max(1.0)
                    + 1.25 * held.ench.level(SHARPNESS) as f32
                    + special;
                (
                    c.id,
                    c.pos,
                    c.name.clone().unwrap_or_default(),
                    damage,
                    crate::item::banner::enchants_of(&held),
                )
            }
            _ => return,
        };
        // Coup critique : porté en retombant d'un saut (pas en selle, pas dans l'eau ni sur une
        // échelle, pas aveuglé ni en chute lente) — moitié de dégâts en plus
        let critical = self.cfg.vanilla.critical_hits
            && self
                .clients
                .get(addr)
                .map(|c| c.falling && c.riding.is_none() && !c.swimming)
                .unwrap_or(false)
            && self
                .world
                .get_loaded(
                    eye.0.floor() as i32,
                    (eye.1 - player_eye_height()).floor() as i32,
                    eye.2.floor() as i32,
                )
                .map(|s| s == self.world.air || self.is_plant(s))
                .unwrap_or(false)
            && self.effect_level(addr, effects::BLINDNESS) == 0
            && self.effect_level(addr, effects::SLOW_FALLING) == 0;
        let axe = self
            .clients
            .get(addr)
            .map(|c| c.inv.held())
            .filter(|h| !h.is_empty())
            .and_then(|h| {
                self.data
                    .as_ref()
                    .and_then(|d| d.item_by_id(h.id))
                    .map(|i| i.name.ends_with("_axe"))
            })
            .unwrap_or(false);
        // Force : 3 points de plus par niveau ; faiblesse : 4 de moins
        let damage = (damage + 3.0 * self.effect_level(addr, effects::STRENGTH) as f32
            - 4.0 * self.effect_level(addr, effects::WEAKNESS) as f32)
            .max(0.0);
        let damage = if critical { damage * 1.5 } else { damage };
        // Masse : 6 de base, et le coup écrasé en retombant (4 par bloc de chute pour les
        // trois premiers, 2 pour les cinq suivants, 1 au-delà) ; la chute est alors amortie
        let damage = damage + self.mace_bonus(addr, eye);
        if self
            .clients
            .get(addr)
            .map(|c| c.mode.is_spectator())
            .unwrap_or(true)
        {
            return;
        }
        // Une créature, un nœud de laisse ?
        if self.knot_clicked(target as i64) {
            return;
        }
        // (butin : le niveau de l'arme compte si ce coup tue)
        if let Some(m) = self.mobs.get_mut(&(target as i64)) {
            m.looting = weapon.level(crate::item::enchant::LOOTING);
        }
        let knock = 0.5 * weapon.level(crate::item::enchant::KNOCKBACK) as f32;
        // Aura de feu : la créature frappée brûle quatre secondes par niveau. Elle s'enflamme
        // avant que le coup ne compte : tuée d'un seul coup, elle meurt en flammes, et sa
        // viande tombe cuite.
        let fiery = weapon.level(crate::item::enchant::FIRE_ASPECT);
        if fiery > 0 {
            self.set_mob_fire(target as i64, self.tick + 80 * fiery as u64);
        }
        if self.hit_mob(
            target as i64,
            (eye.0, eye.1 - EYE, eye.2),
            damage,
            mobs::Attacker::Player(*addr),
        ) {
            if critical {
                self.critical_stars(target as i64);
            }
            self.boost_knock(target as i64, knock);
            // Le coup use l'arme
            self.wear_held(addr, crate::item::Usage::Strike);
            return;
        }
        let victim = self
            .clients
            .iter()
            .find(|(_, c)| c.id as u64 == target && c.id != from && c.joined)
            .map(|(a, c)| (*a, c.pos, !c.mode.takes_damage(), c.id));
        let (victim, pos, creative, victim_id) = match victim {
            Some(v) => v,
            None => return,
        };
        let (dx, dy, dz) = (pos.0 - eye.0, pos.1 - eye.1, pos.2 - eye.2);
        // (une cible à plus de 8 blocs : donnée invalide, comme un bloc touché de trop loin)
        if creative || dx * dx + dy * dy + dz * dz > 8.0 * 8.0 {
            return;
        }
        self.pvp_knock = None;
        let before = self.clients.get(&victim).map(|c| c.hurt_at).unwrap_or(0);
        self.hurt_from(
            &victim,
            damage,
            Cause::Player(name),
            (eye.0, eye.1 - EYE, eye.2),
        );
        // Une hache abat le bouclier qui l'a parée : cinq secondes sans pouvoir le lever
        if self.hurt_blocked && axe {
            let until = self.tick + 100;
            if let Some(c) = self.clients.get_mut(&victim) {
                c.shield_off_until = until;
            }
            self.shield_veil(&victim);
            self.sync_blocking(&victim);
        }
        let hit = self
            .clients
            .get(&victim)
            .map(|c| c.hurt_at != before)
            .unwrap_or(false);
        if hit && critical {
            self.critical_stars(victim_id);
        }
        // Armure à épines : l'agresseur se blesse
        if hit {
            if let Some(back) = self.thorns_roll(&victim) {
                let wearer = self
                    .clients
                    .get(&victim)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default();
                self.hurt(addr, back, Cause::Player(wearer));
            }
            let fiery = weapon.level(crate::item::enchant::FIRE_ASPECT);
            if fiery > 0 {
                self.ignite(&victim, 80 * fiery as u64);
            }
        }
        // Recul : poussé dans le sens du coup, et un peu vers le haut (`players.knockback`,
        // `players.knockback-vertical`, ou ce qu'un écouteur de EntityDamageByEntityEvent a choisi)
        let flat = (dx * dx + dz * dz).sqrt();
        let (push, lift) = self
            .pvp_knock
            .take()
            .unwrap_or((self.cfg.knockback, self.cfg.knockback_vertical));
        if hit
            && flat > 0.01
            && (push != 0.0 || lift != 0.0)
            && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
        {
            let motion = (dx / flat * (push + knock), lift, dz / flat * (push + knock));
            self.send(
                &victim,
                bedrock::ID_SET_ACTOR_MOTION,
                &bedrock::set_actor_motion(victim_id, motion),
            );
        }
    }

    /// Ce qu'un objet au sol trouve à un endroit du monde.
    fn cell(&self, x: i32, y: i32, z: i32) -> Cell {
        if !crate::world::World::in_bounds(y) {
            // Sous le monde, c'est le vide : un objet y tombe, puis disparaît un peu plus bas
            return if y < crate::world::MIN_Y - 8 {
                Cell::Deadly
            } else {
                Cell::Empty
            };
        }
        // (chunk pas en mémoire : l'objet reste où il est, comme dans le jeu, plutôt que de
        // faire générer le chunk sur place)
        let Some(state) = self.world.get_loaded(x, y, z) else {
            return Cell::Solid(1.0);
        };
        if state == self.world.air {
            return Cell::Empty;
        }
        // (ce qu'est un bloc pour un objet ne change pas : calculé une fois par état — la
        // recherche par le nom coûtait l'essentiel de la physique des objets au sol)
        if let Some(k) = self.cell_kinds.borrow().get(&state) {
            return *k;
        }
        let k = self.cell_kind(state);
        let mut kinds = self.cell_kinds.borrow_mut();
        if kinds.len() < 100_000 {
            kinds.insert(state, k);
        }
        k
    }

    /// Ce qu'est un état de bloc pour un objet au sol.
    fn cell_kind(&self, state: u32) -> Cell {
        let d = match &self.data {
            Some(d) => d,
            None => return Cell::Solid(1.0),
        };
        let name = d.block_name(state).unwrap_or("");
        let short = name.trim_start_matches("minecraft:");
        if short.contains("water") {
            return Cell::Water;
        }
        if short == "bubble_column" {
            return Cell::Bubbles(
                matches!(d.prop(state, "drag_down"), Some(crate::data::Prop::Int(v)) if v != 0),
            );
        }
        if short.contains("lava") || short == "fire" || short == "soul_fire" || short == "cactus" {
            return Cell::Deadly;
        }
        // Ce qu'un objet traverse : plantes, torches, rails, panneaux…
        const THROUGH: [&str; 20] = [
            "flower",
            "sapling",
            "torch",
            "button",
            "lever",
            "rail",
            "sign",
            "vine",
            "short_grass",
            "tall_grass",
            "fern",
            "dead_bush",
            "redstone_wire",
            "tripwire",
            "seagrass",
            "kelp",
            "pressure_plate",
            "web",
            "banner",
            "tulip",
        ];
        if THROUGH.iter().any(|w| short.contains(w))
            || matches!(
                short,
                "dandelion"
                    | "poppy"
                    | "allium"
                    | "azure_bluet"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "wheat"
                    | "carrots"
                    | "potatoes"
                    | "beetroot"
                    | "brown_mushroom"
                    | "red_mushroom"
            )
        {
            return Cell::Empty;
        }
        if short.ends_with("_slab") && !short.contains("double") {
            let top = matches!(d.prop(state, "minecraft:vertical_half"), Some(crate::data::Prop::Str(s)) if s == "top");
            return Cell::Solid(if top { 1.0 } else { 0.5 });
        }
        if short.ends_with("carpet") {
            return Cell::Solid(0.0625);
        }
        if short == "snow_layer" {
            let h = match d.prop(state, "height") {
                Some(crate::data::Prop::Int(h)) => h as f32,
                _ => 0.0,
            };
            return Cell::Solid((h + 1.0) / 8.0);
        }
        Cell::Solid(1.0)
    }

    /// Fait tomber un objet. Faux si le jeu refuse les objets au sol (l'appelant le garde
    /// alors ailleurs). `delay` : ticks avant de pouvoir être ramassé.
    fn drop_item(
        &mut self,
        at: (f32, f32, f32),
        vel: (f32, f32, f32),
        item: i16,
        count: u8,
        delay: u64,
    ) -> bool {
        self.drop_stack(at, vel, inventory::ItemStack::new(item, count, 0), delay)
    }

    /// Idem pour une pile entière, avec sa variante et son usure.
    fn drop_stack(
        &mut self,
        at: (f32, f32, f32),
        vel: (f32, f32, f32),
        stack: inventory::ItemStack,
        delay: u64,
    ) -> bool {
        let (item, count) = (stack.id, stack.count);
        if self.drops_refused {
            return false;
        }
        if count == 0 {
            return true;
        }
        // Trop d'objets au sol : le plus ancien disparaît
        if self.ground.len() >= MAX_GROUND_ITEMS {
            if let Some(oldest) = self
                .ground
                .iter()
                .min_by_key(|(_, g)| g.born)
                .map(|(id, _)| *id)
            {
                self.remove_ground_item(oldest, None);
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let block = self.net_block(item);
        if self.cfg.debug {
            debug!(
                "[objets] objet {} lâché : objet n°{} ×{} en {:.1} {:.1} {:.1}",
                id, item, count, at.0, at.1, at.2
            );
        }
        let body = item_physics::Body {
            pos: at,
            vel,
            on_ground: false,
        };
        self.ground.insert(
            id,
            GroundItem {
                item,
                meta: stack.meta,
                damage: stack.damage,
                ench: stack.ench,
                label: stack.label,
                block,
                count,
                body,
                resting: false,
                sent: at,
                born: self.tick,
                age: 0,
                pickup_at: self.tick + delay,
            },
        );
        // (seul ce nouvel objet est montré : refaire le tour de tous les objets au sol pour
        // chaque joueur coûtait plus de 10 ms par bloc cassé à 500 joueurs)
        self.show_ground_item(id);
        true
    }

    /// Montre un objet au sol à ceux qui sont assez près (et ont son chunk).
    fn show_ground_item(&mut self, id: i64) {
        let g = match self.ground.get(&id) {
            Some(g) => g,
            None => return,
        };
        let chunk = (
            (g.body.pos.0.floor() as i32) >> 4,
            (g.body.pos.2.floor() as i32) >> 4,
        );
        let mut packet: Option<Vec<u8>> = None;
        let mut out: Vec<SocketAddr> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if !c.joined || c.stage != Stage::InGame {
                continue;
            }
            let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
            if dx * dx + dz * dz < 64.0 * 64.0
                && c.delivered.contains(&chunk)
                && c.items_seen.insert(id)
            {
                out.push(*addr);
            }
        }
        if out.is_empty() {
            return;
        }
        let p = packet.get_or_insert_with(|| {
            bedrock::add_item_actor_kind(
                id, g.item, g.count, g.block, g.meta, g.damage, g.ench.0, g.body.pos, g.body.vel,
            )
        });
        let p = p.clone();
        for addr in out {
            self.send(&addr, bedrock::ID_ADD_ITEM_ACTOR, &p);
        }
    }

    /// Petit élan au hasard (butin d'un bloc, inventaire lâché à la mort), comme dans le jeu.
    fn scatter(&self, salt: u64, strength: f32) -> (f32, f32, f32) {
        let r = |k: u64| -> f32 {
            let mut h = (self.next_id as u64
                ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ k.wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
            .wrapping_add(self.tick);
            h ^= h >> 31;
            h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
            h ^= h >> 29;
            (h % 10_000) as f32 / 10_000.0
        };
        ((r(1) - 0.5) * strength, 0.2, (r(2) - 0.5) * strength)
    }

    /// Retire un objet du sol ; `taker` : le joueur qui l'a ramassé (l'objet vole vers lui).
    fn remove_ground_item(&mut self, id: i64, taker: Option<i64>) {
        if self.ground.remove(&id).is_none() {
            return;
        }
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| {
                if c.items_seen.remove(&id) {
                    Some(*a)
                } else {
                    None
                }
            })
            .collect();
        for v in viewers {
            if let Some(by) = taker {
                self.send(
                    &v,
                    bedrock::ID_TAKE_ITEM_ACTOR,
                    &bedrock::take_item_actor(id, by),
                );
            }
            self.send(
                &v,
                bedrock::ID_REMOVE_ACTOR,
                &bedrock::remove_actor(bedrock::item_unique_id(id)),
            );
        }
    }

    /// Montre à chaque joueur les objets au sol proches de lui (64 blocs), retire les lointains.
    fn show_ground_items(&mut self) {
        let mut out: Vec<(SocketAddr, u32, Vec<u8>)> = Vec::new();
        // Les objets rangés par chunk : chaque joueur ne regarde que ceux de son voisinage et
        // ceux qu'il voit déjà (au lieu de tous les objets pour chaque joueur)
        let mut grid: HashMap<(i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            grid.entry((
                (g.body.pos.0.floor() as i32) >> 4,
                (g.body.pos.2.floor() as i32) >> 4,
            ))
            .or_default()
            .push(*id);
        }
        // (au-delà de 200 joueurs, les nouveaux objets ne sont montrés qu'à 32 blocs au lieu
        // de 64 : dans une foule qui casse tout, ils pesaient un quart de ce qui est envoyé)
        let reach: f32 = if self.clients.len() > 200 { 32.0 } else { 64.0 };
        // Deux fois par seconde pour chacun, mais un dixième des joueurs par tick : avec un
        // millier de joueurs, tous au même tick le faisaient dépasser
        let turn = self.tick;
        for (addr, c) in self.clients.iter_mut() {
            if !c.joined
                || c.stage != Stage::InGame
                || !(c.id as u64).wrapping_add(turn).is_multiple_of(10)
            {
                continue;
            }
            let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
            // Ceux qu'il voit : retirés s'ils sont partis loin (ou disparus de son terrain)
            let seen: Vec<i64> = c.items_seen.iter().copied().collect();
            for id in seen {
                let Some(g) = self.ground.get(&id) else {
                    continue;
                };
                let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                let has_chunk = c.delivered.contains(&(
                    (g.body.pos.0.floor() as i32) >> 4,
                    (g.body.pos.2.floor() as i32) >> 4,
                ));
                if (dx * dx + dz * dz > 80.0 * 80.0 || !has_chunk) && c.items_seen.remove(&id) {
                    out.push((
                        *addr,
                        bedrock::ID_REMOVE_ACTOR,
                        bedrock::remove_actor(bedrock::item_unique_id(id)),
                    ));
                }
            }
            // (un jeu très en retard ne reçoit pas de nouveaux objets tant qu'il n'a pas rattrapé)
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            // Ceux d'à côté (64 blocs : 4 chunks autour, et la case en cours)
            for cx in me.0 - 4..=me.0 + 4 {
                for cz in me.1 - 4..=me.1 + 4 {
                    let Some(ids) = grid.get(&(cx, cz)) else {
                        continue;
                    };
                    // Comme les créatures : montré seulement une fois son chunk arrivé chez le jeu
                    if !c.delivered.contains(&(cx, cz)) {
                        continue;
                    }
                    for id in ids {
                        let Some(g) = self.ground.get(id) else {
                            continue;
                        };
                        let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                        if dx * dx + dz * dz < reach * reach && c.items_seen.insert(*id) {
                            out.push((
                                *addr,
                                bedrock::ID_ADD_ITEM_ACTOR,
                                bedrock::add_item_actor_kind(
                                    *id, g.item, g.count, g.block, g.meta, g.damage, g.ench.0,
                                    g.body.pos, g.body.vel,
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for (addr, id, packet) in out {
            self.send(&addr, id, &packet);
        }
    }

    /// Physique des objets au sol (chaque tick) : ceux qui bougent sont recalculés et leur
    /// position envoyée ; ceux au repos sont vérifiés deux fois par seconde (bloc cassé en
    /// dessous, bloc posé dessus).
    fn move_ground_items(&mut self) {
        let recheck = self.tick.is_multiple_of(10);
        let even = self.tick.is_multiple_of(2);
        let ids: Vec<i64> = self
            .ground
            .iter()
            .filter(|(_, g)| !g.resting || recheck)
            .map(|(id, _)| *id)
            .collect();
        let mut destroyed = Vec::new();
        let mut moves: Vec<(i64, (f32, f32, f32), bool)> = Vec::new();
        for id in ids {
            let mut body = match self.ground.get(&id) {
                Some(g) => g.body,
                None => continue,
            };
            let outcome = item_physics::step(&mut body, &|x, y, z| self.cell(x, y, z));
            if let Some(g) = self.ground.get_mut(&id) {
                g.body = body;
                g.resting = outcome == Step::Resting;
                let (dx, dy, dz) = (
                    body.pos.0 - g.sent.0,
                    body.pos.1 - g.sent.1,
                    body.pos.2 - g.sent.2,
                );
                // (position envoyée un tick sur deux, et toujours à l'arrêt : le jeu fait
                // lui-même glisser l'objet entre deux positions)
                if dx * dx + dy * dy + dz * dz > 0.0001 && (even || g.resting) {
                    g.sent = body.pos;
                    moves.push((id, body.pos, body.on_ground));
                }
            }
            if outcome == Step::Destroyed {
                destroyed.push((id, body.pos));
            }
        }
        for (id, at) in destroyed {
            self.remove_ground_item(id, None);
            // Brûlé par la lave ou le feu : il grésille (tombé dans le vide : rien)
            if at.1 >= crate::world::MIN_Y as f32 {
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("fizz", at, "", false, -1),
                );
            }
        }
        if moves.is_empty() {
            return;
        }
        // Chaque déplacement mis en forme une fois ; chaque joueur reçoit ceux des objets qu'il
        // voit (parcourir les joueurs pour chaque objet coûtait cher à 800 joueurs)
        let framed: HashMap<i64, Vec<u8>> = moves
            .iter()
            .map(|(id, pos, on_ground)| {
                (
                    *id,
                    bedrock::frame_packet(
                        bedrock::ID_MOVE_ACTOR_ABSOLUTE,
                        &bedrock::move_actor_absolute(*id, *pos, 0.0, 0.0, 0.0, *on_ground),
                    ),
                )
            })
            .collect();
        let mut out: Vec<(SocketAddr, Vec<u8>, bool)> = Vec::new();
        for (addr, c) in self.clients.iter() {
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            let mut mine: Vec<u8> = Vec::new();
            if c.items_seen.len() < framed.len() {
                for id in &c.items_seen {
                    if let Some(f) = framed.get(id) {
                        mine.extend_from_slice(f);
                    }
                }
            } else {
                for (id, f) in &framed {
                    if c.items_seen.contains(id) {
                        mine.extend_from_slice(f);
                    }
                }
            }
            if !mine.is_empty() {
                out.push((*addr, mine, c.compression));
            }
        }
        for (addr, mine, compression) in out {
            self.queue_framed(&addr, &mine, compression);
        }
    }

    /// Objets au sol : vieillissement et disparition, fusion des tas identiques, ramassage.
    fn update_ground_items(&mut self) {
        if self.ground.is_empty() {
            return;
        }
        let tick = self.tick;
        // Vieillissement (toutes les secondes) : seulement près d'un joueur
        if tick.is_multiple_of(20) {
            // (par cases de 128 blocs : celle d'un joueur et ses voisines — comparer chaque
            // objet à chaque joueur coûtait deux millions de calculs avec un millier de joueurs)
            let mut near: HashSet<(i32, i32)> = HashSet::new();
            for c in self.clients.values().filter(|c| c.joined) {
                let (cx, cz) = ((c.pos.0.floor() as i32) >> 7, (c.pos.2.floor() as i32) >> 7);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        near.insert((cx + dx, cz + dz));
                    }
                }
            }
            let mut expired = Vec::new();
            for (id, g) in self.ground.iter_mut() {
                if near.contains(&(
                    (g.body.pos.0.floor() as i32) >> 7,
                    (g.body.pos.2.floor() as i32) >> 7,
                )) {
                    g.age += 20;
                }
                if g.age > ITEM_LIFETIME {
                    expired.push(*id);
                }
            }
            for id in expired {
                self.remove_ground_item(id, None);
            }
        }
        // Fusion (quatre fois par seconde) : deux tas du même objet posés au sol, à moins d'un
        // bloc l'un de l'autre, ne font plus qu'un, dans la limite de 64
        if tick.is_multiple_of(5) {
            self.merge_ground_items();
        }
        // Ramassage : objet dans la zone du joueur élargie d'un bloc (et d'un demi en hauteur)
        // (les objets rangés par cases de 2 blocs : chaque joueur ne regarde que les siennes)
        let mut cells: HashMap<(i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            if tick >= g.pickup_at {
                cells
                    .entry((
                        (g.body.pos.0.floor() as i32) >> 1,
                        (g.body.pos.2.floor() as i32) >> 1,
                    ))
                    .or_default()
                    .push(*id);
            }
        }
        let mut taken: Vec<(SocketAddr, i64, i64)> = Vec::new();
        let mut claimed: HashSet<i64> = HashSet::new();
        for (addr, c) in self.clients.iter() {
            // Un spectateur ne ramasse rien
            if !c.joined || c.stage != Stage::InGame || c.dead.is_some() || c.mode.is_spectator() {
                continue;
            }
            let feet = c.pos.1 - player_eye_height();
            let (x0, x1) = (
                ((c.pos.0 - 1.3).floor() as i32) >> 1,
                ((c.pos.0 + 1.3).floor() as i32) >> 1,
            );
            let (z0, z1) = (
                ((c.pos.2 - 1.3).floor() as i32) >> 1,
                ((c.pos.2 + 1.3).floor() as i32) >> 1,
            );
            for cx in x0..=x1 {
                for cz in z0..=z1 {
                    let Some(ids) = cells.get(&(cx, cz)) else {
                        continue;
                    };
                    for id in ids {
                        let Some(g) = self.ground.get(id) else {
                            continue;
                        };
                        let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                        let y = g.body.pos.1;
                        if dx.abs() <= 1.3
                            && dz.abs() <= 1.3
                            && y >= feet - 0.75
                            && y <= feet + 2.3
                            && claimed.insert(*id)
                        {
                            taken.push((*addr, *id, c.id));
                        }
                    }
                }
            }
        }
        for (addr, id, by) in taken {
            let (count, kind) = match self.ground.get(&id) {
                Some(g) => (
                    g.count,
                    inventory::ItemStack {
                        id: g.item,
                        count: 0,
                        net_id: 0,
                        meta: g.meta,
                        damage: g.damage,
                        ench: g.ench,
                        label: g.label,
                    },
                ),
                None => continue,
            };
            if self.plugins.listens("EntityItemPickupEvent") {
                let out = self.fire(
                    "EntityItemPickupEvent",
                    vec![
                        ("entity", self.name_json(&addr)),
                        ("item", self.stack_json(&kind, count)),
                    ],
                );
                if cancelled(&out) {
                    continue;
                }
            }
            let left = match self.clients.get_mut(&addr) {
                Some(c) => {
                    c.inv_touched = true;
                    c.inv.add_kind(kind, count as u32)
                }
                None => continue,
            };
            if left as u8 == count {
                continue; // inventaire plein : l'objet reste au sol
            }
            self.send_inventory(&addr);
            self.show_held(&addr);
            if left == 0 {
                self.remove_ground_item(id, Some(by));
            } else {
                self.recount_ground_item(id, left as u8);
            }
        }
    }

    /// Change la quantité d'un tas au sol : le jeu ne sait pas la mettre à jour, l'objet est
    /// donc retiré puis réaffiché chez ceux qui le voient.
    fn recount_ground_item(&mut self, id: i64, count: u8) {
        match self.ground.get_mut(&id) {
            Some(g) => g.count = count,
            None => return,
        }
        // Comme le jeu officiel : l'objet reste en place, seule la taille de sa pile change
        // (un objet retiré puis recréé aussitôt clignoterait)
        let packet = bedrock::actor_event(id, bedrock::EVENT_ITEM_STACK_SIZE, count as i32);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.items_seen.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ACTOR_EVENT, &packet);
        }
    }

    /// Fusionne les tas identiques et proches, posés au sol. Le plus ancien absorbe les autres.
    fn merge_ground_items(&mut self) {
        /// Écart maximal sur x et sur z entre deux tas qui fusionnent
        const MERGE_RADIUS: f32 = 1.0;
        // Rangés par bloc : seuls les tas d'un même bloc ou de blocs voisins sont comparés
        let mut cells: HashMap<(i32, i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            if g.body.on_ground && g.count < 64 {
                let p = g.body.pos;
                cells
                    .entry((p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32))
                    .or_default()
                    .push(*id);
            }
        }
        let mut gone: HashSet<i64> = HashSet::new();
        let mut grown: Vec<(i64, u8)> = Vec::new();
        let mut ids: Vec<i64> = cells.values().flatten().copied().collect();
        ids.sort_unstable();
        for a in ids {
            if gone.contains(&a) {
                continue;
            }
            let (pa, item, mut count) = match self.ground.get(&a) {
                Some(g) => (g.body.pos, g.item, g.count),
                None => continue,
            };
            let base = (
                pa.0.floor() as i32,
                pa.1.floor() as i32,
                pa.2.floor() as i32,
            );
            let mut absorbed = false;
            for (dx, dy, dz) in (-1..=1)
                .flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (dx, dy, dz))))
            {
                {
                    for b in cells
                        .get(&(base.0 + dx, base.1 + dy, base.2 + dz))
                        .into_iter()
                        .flatten()
                    {
                        if *b <= a || gone.contains(b) {
                            continue;
                        }
                        let g = match self.ground.get(b) {
                            Some(g) => g,
                            None => continue,
                        };
                        let (ex, ey, ez) = (
                            g.body.pos.0 - pa.0,
                            g.body.pos.1 - pa.1,
                            g.body.pos.2 - pa.2,
                        );
                        if g.item == item
                            && ex.abs() <= MERGE_RADIUS
                            && ez.abs() <= MERGE_RADIUS
                            && ey.abs() <= 0.5
                            && count as u16 + g.count as u16 <= 64
                        {
                            count += g.count;
                            gone.insert(*b);
                            absorbed = true;
                        }
                    }
                }
            }
            if absorbed {
                grown.push((a, count));
            }
        }
        for id in gone {
            self.remove_ground_item(id, None);
        }
        for (id, count) in grown {
            self.recount_ground_item(id, count);
        }
    }

    /// Enregistre les objets au sol dans le dossier du monde (`items.json`), pour les retrouver
    /// après un redémarrage.
    fn ground_items_json(&self) -> Option<String> {
        let d = self.data.as_ref()?;
        let list: Vec<Json> = self
            .ground
            .values()
            .filter_map(|g| {
                let name = d.item_by_id(g.item)?.name.clone();
                let n = |v: f32| Json::Num((v as f64 * 1000.0).round() / 1000.0);
                let (label, lore) = crate::item::label::get(g.label).unwrap_or_default();
                Some(Json::Obj(vec![
                    ("item".into(), Json::Str(name)),
                    ("name".into(), Json::Str(label)),
                    (
                        "lore".into(),
                        Json::Arr(lore.into_iter().map(Json::Str).collect()),
                    ),
                    ("count".into(), Json::Num(g.count as f64)),
                    ("meta".into(), Json::Num(g.meta as f64)),
                    ("damage".into(), Json::Num(g.damage as f64)),
                    ("ench_lo".into(), Json::Num((g.ench.0 & 0x3fff_ffff) as f64)),
                    ("ench_hi".into(), Json::Num((g.ench.0 >> 30) as f64)),
                    ("x".into(), n(g.body.pos.0)),
                    ("y".into(), n(g.body.pos.1)),
                    ("z".into(), n(g.body.pos.2)),
                    ("age".into(), Json::Num(g.age as f64)),
                ]))
            })
            .collect();
        Some(Json::Arr(list).to_json())
    }

    /// Reprend l'heure du monde là où le dernier enregistrement l'a laissée (jours écoulés
    /// compris) : sans cela chaque redémarrage ramenait le monde au premier matin.
    fn load_world_time(&mut self) {
        let path = std::path::Path::new(&self.cfg.world_dir).join("time.txt");
        if let Some(time) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok())
        {
            if (0..i64::MAX / 4).contains(&time) {
                self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64;
            }
        }
        // L'heure et les règles du monde sont dans level.dat, comme dans le jeu (time.txt, des
        // versions précédentes, n'est relu que si level.dat n'a pas encore d'heure)
        if let Ok(Some(level)) =
            crate::world::mojang::read_level(std::path::Path::new(&self.cfg.world_dir))
        {
            if let Some(time) = level
                .get("Time")
                .and_then(|t| t.as_i64())
                .filter(|t| (0..i64::MAX / 4).contains(t))
                .filter(|_| !path.exists())
            {
                self.time_base = time - (self.started.elapsed().as_millis() / 50) as i64;
            }
            let rule = |key: &str| {
                level
                    .get(key)
                    .and_then(|t| t.as_i64())
                    .map(|v| v != 0)
                    .unwrap_or(true)
            };
            self.do_weather = rule("doweathercycle");
            self.time_frozen = None;
            if !rule("dodaylightcycle") {
                self.set_daylight_cycle(false);
            }
        }
    }

    /// Recharge les objets au sol enregistrés.
    fn load_ground_items(&mut self) {
        let path = std::path::Path::new(&self.cfg.world_dir).join("items.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => return,
        };
        let list = match crate::json::parse(&text) {
            Ok(Json::Arr(list)) => list,
            _ => {
                warn!("{} illisible : objets au sol non rechargés", path.display());
                return;
            }
        };
        let mut loaded = 0;
        for v in list.iter().take(MAX_GROUND_ITEMS) {
            let item = match v
                .get("item")
                .and_then(|i| i.as_str())
                .and_then(|n| self.item_id(n))
            {
                Some(i) => i,
                None => continue,
            };
            let num = |k: &str| {
                v.get(k)
                    .and_then(|n| n.as_f64())
                    .filter(|n| n.abs() < 3.0e7)
                    .map(|n| n as f32)
            };
            let (x, y, z) = match (num("x"), num("y"), num("z")) {
                (Some(x), Some(y), Some(z)) => (x, y, z),
                _ => continue,
            };
            let count = num("count").unwrap_or(1.0).clamp(1.0, 64.0) as u8;
            let id = self.next_id;
            self.next_id += 1;
            let block = self.net_block(item);
            let body = item_physics::Body {
                pos: (x, y, z),
                vel: (0.0, 0.0, 0.0),
                on_ground: true,
            };
            let age = num("age").unwrap_or(0.0).max(0.0) as u64;
            let meta = num("meta").unwrap_or(0.0).clamp(0.0, 32767.0) as u16;
            let damage = num("damage").unwrap_or(0.0).clamp(0.0, 65535.0) as u16;
            // (en deux moitiés : un nombre JSON ne garde pas 60 bits)
            // (lues sans la borne des positions : la moitié haute dépasse trente millions dès
            // le cinquième enchantement, ou pour les motifs d'une bannière)
            let half = |k: &str| {
                v.get(k)
                    .and_then(|n| n.as_f64())
                    .filter(|n| (0.0..1.8e10).contains(n))
                    .unwrap_or(0.0) as u64
            };
            let ench = crate::item::Ench(half("ench_lo") | (half("ench_hi") << 30));
            // (nom et description, pour un objet renommé)
            let lore: Vec<String> = v
                .get("lore")
                .and_then(|l| l.as_arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|l| l.as_str().map(|s| s.to_string()))
                .collect();
            let label = crate::item::label::intern(
                v.get("name").and_then(|n| n.as_str()).unwrap_or(""),
                &lore,
            );
            self.ground.insert(
                id,
                GroundItem {
                    item,
                    meta,
                    damage,
                    ench,
                    label,
                    block,
                    count,
                    body,
                    resting: false,
                    sent: (x, y, z),
                    born: self.tick,
                    age,
                    pickup_at: 0,
                },
            );
            loaded += 1;
        }
        if loaded > 0 {
            info!("Objets au sol rechargés : {}", loaded);
        }
    }

    /// Un joueur casse (ou tente de poser) un bloc.
    fn on_block_use(&mut self, addr: &SocketAddr, block_use: bedrock::BlockUse) {
        let (x, y, z) = block_use.pos;
        let near = match self.clients.get(addr) {
            // Aventure et spectateur ne cassent rien
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && c.mode.can_build() => {
                let (dx, dy, dz) = (
                    c.pos.0 - x as f32 - 0.5,
                    c.pos.1 - y as f32 - 0.5,
                    c.pos.2 - z as f32 - 0.5,
                );
                dx * dx + dy * dy + dz * dz <= 8.0 * 8.0
            }
            _ => return,
        };
        if !near || !crate::world::World::in_bounds(y) {
            return; // trop loin ou hors du monde : ignoré
        }
        if block_use.action != 2 {
            return;
        }
        let air = self.world.air;
        let old = self.world.get(x, y, z);
        if old == air {
            return;
        }
        // Les plugins peuvent s'y opposer (terrain protégé, baguette d'EasyEdit…)
        if !self.block_event("block_break", addr, (x, y, z)) {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        let old = self.world.get(x, y, z);
        if old == air {
            return;
        }
        // La bedrock, les barrières et leurs pareils : seul un joueur en créatif les casse
        let creative = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Creative)
            .unwrap_or(false);
        // Bloc de commande : seul un opérateur en créatif le casse
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .is_some_and(|n| n.ends_with("command_block"))
            && !self.may_edit_command_blocks(addr)
        {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        if !creative
            && self
                .data
                .as_ref()
                .and_then(|d| d.block_name(old))
                .map(shots::indestructible)
                .unwrap_or(false)
        {
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, old),
            );
            return;
        }
        // En survie, les règles du bloc s'appliquent : incassable ou non, butin selon l'outil
        let survival = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Survival)
            .unwrap_or(false);
        let lucky = self.mob_rng.below(60_060);
        let loot: Option<Vec<(i16, u8)>> =
            match (&self.data, &self.blocks, self.items_level, survival) {
                (Some(d), Some(blocks), 2, true) => d
                    .block_name(old)
                    .and_then(|name| blocks.get(name).map(|b| (name, b)))
                    .map(|(name, block)| {
                        if !block.is_breakable() {
                            return None;
                        }
                        let held = self
                            .clients
                            .get(addr)
                            .map(|c| c.inv.held())
                            .filter(|s| !s.is_empty());
                        let tool = match held.and_then(|s| d.item_by_id(s.id)) {
                            Some(def) => VanillaItems::get(&def.name),
                            None => VanillaItems::hand(),
                        };
                        let (ench, short) = (
                            held.map(|s| s.ench).unwrap_or_default(),
                            name.trim_start_matches("minecraft:"),
                        );
                        let usual = block.drops(tool.as_ref());
                        // Toucher de soie : le bloc lui-même
                        use crate::item::enchant::{
                            fortune, silk_touch, Silk, FORTUNE, SILK_TOUCH,
                        };
                        let silk = if ench.level(SILK_TOUCH) > 0 {
                            silk_touch(short)
                        } else {
                            Silk::No
                        };
                        if silk == Silk::Always || (silk == Silk::Instead && !usual.is_empty()) {
                            if let Some(id) = d
                                .item_for_block_name(name)
                                .or_else(|| d.item(name).map(|i| i.id))
                            {
                                return Some(vec![(id, 1)]);
                            }
                        }
                        let found = usual
                            .iter()
                            .map(|drop| crate::block::Drop {
                                item: drop.item.clone(),
                                count: fortune(short, drop.count, ench.level(FORTUNE), lucky),
                            })
                            .collect::<Vec<_>>()
                            .iter()
                            .filter_map(|drop| {
                                // L'objet du même nom d'abord ; à défaut, celui que les données associent au bloc
                                // (et pour un bloc dont l'objet porte un autre nom — la canne à sucre —,
                                // celui que rend le bloc lui-même)
                                let id = d
                                    .item(&drop.item)
                                    .map(|i| i.id)
                                    .or_else(|| d.item_for_block_name(name))
                                    .or_else(|| d.drop_for_block(old));
                                id.map(|id| (id, drop.count))
                            })
                            .collect();
                        Some(found)
                    }),
                _ => None,
            }
            .unwrap_or_else(|| {
                Some(if survival {
                    self.drop_for(old)
                        .map(|id| vec![(id, 1)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                })
            });
        let loot = match loot {
            Some(l) => l,
            None => {
                // Bloc incassable : le jeu l'a déjà retiré de son côté, on le lui rend
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, old),
                );
                return;
            }
        };
        // Culture : mûre, elle rend sa récolte (sauf si un plugin a fixé le butin de ce bloc)
        let fixed = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(crate::block::overrides::has_drops)
            .unwrap_or(false);
        let tool_ench = self
            .clients
            .get(addr)
            .map(|c| c.inv.held())
            .filter(|s| !s.is_empty())
            .map(|s| s.ench)
            .unwrap_or_default();
        let (luck, silky) = (
            tool_ench.level(crate::item::enchant::FORTUNE),
            tool_ench.level(crate::item::enchant::SILK_TOUCH) > 0,
        );
        let loot = if self.cfg.vanilla.block_drops {
            loot
        } else {
            Vec::new()
        };
        let loot = match (
            survival && self.cfg.vanilla.block_drops && !fixed,
            self.crop_loot(old, luck),
        ) {
            (true, Some(harvest)) => harvest,
            _ => loot,
        };
        // Gravier : parfois du silex à sa place. Feuilles cassées sans cisailles : parfois une
        // pousse, des bâtons, une pomme. La fortune améliore ces chances.
        let short = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default();
        let mut loot = loot;
        if survival && self.cfg.vanilla.block_drops && !fixed && !silky && self.items_level == 2 {
            use crate::item::enchant::{flint_odds, leaf_odds, sapling_of};
            if short == "gravel" && !loot.is_empty() && self.mob_rng.below(flint_odds(luck)) == 0 {
                if let Some(flint) = self.item_id("flint") {
                    loot = vec![(flint, 1)];
                }
            } else if loot.is_empty()
                && (short.ends_with("_leaves") || short.ends_with("leaves_flowered"))
            {
                let (sapling, sticks, apple) = leaf_odds(&short, luck);
                if self.mob_rng.below(10_000) < sapling {
                    loot.extend(
                        sapling_of(&short)
                            .and_then(|name| self.item_id(&name))
                            .map(|id| (id, 1)),
                    );
                }
                if self.mob_rng.below(10_000) < sticks {
                    let n = 1 + self.mob_rng.below(2) as u8;
                    loot.extend(self.item_id("stick").map(|id| (id, n)));
                }
                if self.mob_rng.below(10_000) < apple {
                    loot.extend(self.item_id("apple").map(|id| (id, 1)));
                }
            }
        }
        // Culture créée par un plugin : pas encore mûre, elle ne rend que de quoi la replanter
        let mut loot = match crate::block::custom::variant_of(old) {
            Some((custom, stage))
                if survival
                    && matches!(custom.variants, crate::block::custom::Variants::Stages(_))
                    && stage + 1 < custom.variants.count() =>
            {
                self.item_id(&custom.name)
                    .map(|id| vec![(id, 1)])
                    .unwrap_or_default()
            }
            _ => loot,
        };
        // Écouteurs : annulation, butin modifié
        if self.plugins.listens("BlockBreakEvent") {
            let drops = Json::Arr(loot.iter().map(|(id, n)| self.item_json(*id, *n)).collect());
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(old, (x, y, z))),
                ("drops", drops),
            ];
            let out = self.fire("BlockBreakEvent", fields);
            if cancelled(&out) {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, old),
                );
                return;
            }
            if let Some(list) = out
                .as_ref()
                .and_then(|v| v.get("drops"))
                .and_then(|d| d.as_arr())
            {
                loot = list
                    .iter()
                    .take(64)
                    .filter_map(|d| {
                        let id = self.item_id(d.get("name")?.as_str()?)?;
                        let n = d
                            .get("count")
                            .and_then(|c| c.as_f64())
                            .unwrap_or(1.0)
                            .clamp(1.0, 64.0) as u8;
                        Some((id, n))
                    })
                    .collect();
            }
        }
        // Ruche habitée cassée : les abeilles sortent, fâchées (sauf toucher de soie)
        if self
            .world
            .tiles
            .get((x, y, z))
            .and_then(|t| t.bees())
            .map(|b| !b.is_empty())
            .unwrap_or(false)
        {
            let silk = self
                .clients
                .get(addr)
                .map(|c| c.inv.held().ench.level(crate::item::enchant::SILK_TOUCH) > 0)
                .unwrap_or(false);
            // (avec le toucher de soie, le jeu les garde dans l'objet ruche ; Basalt ne garde pas
            // de données dans les objets : elles sortent, calmes)
            if silk {
                self.release_bees((x, y, z), None, true);
            } else {
                self.anger_bees((x, y, z), *addr);
            }
        }
        // Coffre de structure jamais ouvert : son butin tombe quand on le casse
        let unopened_loot = if self.world.tiles.get((x, y, z)).is_none() {
            self.world.structure_chest((x, y, z))
        } else {
            None
        };
        // Cadre d'un navire de l'End qui porte encore son élytre
        let framed_elytra = self.world.structure_frame((x, y, z));
        // Une plante aquatique (ou un corail immergé) laisse son eau derrière elle
        let after = self.world.left_behind(x, y, z);
        if !self.world.set(x, y, z, after) {
            return;
        }
        if self.cfg.debug {
            debug!("{} : bloc cassé en {} {} {}", addr, x, y, z);
        }
        // Casser un bloc fatigue un peu et use l'outil (sauf un bloc qui cède d'un coup) ; un
        // minerai qui livre son contenu donne de l'expérience
        if survival {
            self.exhaust(addr, 0.005);
            if self
                .block_at_state(old)
                .map(|b| b.hardness() > 0.0)
                .unwrap_or(false)
            {
                self.wear_held(addr, crate::item::Usage::Mine);
            }
            // Expérience : celle des minerais du jeu, ou celle qu'un plugin a donnée à son bloc
            let ore = self
                .data
                .as_ref()
                .and_then(|d| d.block_name(old))
                .and_then(|n| {
                    survival::ore_xp(n).or_else(|| {
                        crate::block::custom::find(n)
                            .map(|b| b.xp)
                            .filter(|xp| xp.1 > 0)
                    })
                });
            if let (Some((lo, hi)), false) = (ore, loot.is_empty()) {
                let xp = self.xp_between(lo, hi);
                self.drop_xp((x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5), xp);
            }
        }
        // Bloc infesté : le poisson d'argent caché dedans en sort
        if let Some(name) = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.to_string())
        {
            self.infested_broken((x, y, z), &name);
        }
        // Ce qui s'appuyait sur ce bloc se décroche, ce qui pesait dessus tombe
        self.support_check((x, y, z));
        self.portal_broken((x, y, z));
        // Un tronc en moins : les feuilles qu'il nourrissait dépérissent
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(old))
            .map(|n| n.ends_with("_log") || n.ends_with("_wood"))
            .unwrap_or(false)
        {
            self.leaves_after_log((x, y, z));
        }
        // Miettes et bruit du bloc cassé, pour le joueur et ceux qui sont autour
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_DESTROY, centre, old as i32),
        );
        if let Some(c) = self.clients.get_mut(addr) {
            c.mining = None;
        }
        let corner = (x as f32, y as f32, z as f32);
        self.send_near(
            corner,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_STOP_BREAK, corner, 0),
        );
        self.liquid_neighbours((x, y, z));
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, after),
            Some(*addr),
        );
        if after != air {
            // L'eau du bloc revient sur la couche principale : la seconde couche se vide
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, air, 1),
                None,
            );
        }
        self.settle_stairs((x, y, z));
        self.settle_links((x, y, z));
        // Une porte part en entier : l'autre moitié disparaît avec elle
        let other_half = self.data.as_ref().and_then(|d| {
            let p = match d.prop(old, "upper_block_bit")? {
                Prop::Int(1) => (x, y - 1, z),
                _ => (x, y + 1, z),
            };
            if d.block_name(self.world.get(p.0, p.1, p.2)) == d.block_name(old) {
                Some(p)
            } else {
                None
            }
        });
        if let Some(p) = other_half {
            self.change_block(p, air);
        }
        // Une grande herbe marine aussi : l'autre moitié part avec elle, et laisse de l'eau
        let sea_half = self.data.as_ref().and_then(|d| {
            let p = match d.prop(old, "sea_grass_type")? {
                Prop::Str(kind) if kind == "double_top" => (x, y - 1, z),
                Prop::Str(kind) if kind == "double_bot" => (x, y + 1, z),
                _ => return None,
            };
            let other = self.world.get(p.0, p.1, p.2);
            (d.block_name(other) == d.block_name(old)
                && d.prop(other, "sea_grass_type") != d.prop(old, "sea_grass_type"))
            .then_some(p)
        });
        if let Some(p) = sea_half {
            let water = self.world.left_behind(p.0, p.1, p.2);
            self.change_block(p, water);
        }
        // Un lit aussi : la tête part avec le pied (et inversement), pour un seul lit rendu
        if let Some(p) = self.bed_other_half(old, (x, y, z)) {
            self.change_block(p, air);
            self.world.tiles.remove(p);
            self.bed_colors.remove(&p);
        }
        // Un coffre ou un four cassé rend ce qu'il contenait
        let mut loot = loot;
        if let Some(kind) = unopened_loot {
            let seed = self.world.generator().seed;
            for (_, name, count) in crate::world::structures::loot(kind, seed, (x, y, z)) {
                if let Some(id) = self.item_id(name) {
                    loot.push((id, count));
                }
            }
        }
        if framed_elytra {
            self.world.take_frame((x, y, z));
            self.save_frames_taken();
            if let Some(id) = self.item_id("elytra") {
                loot.push((id, 1));
            }
        }
        self.unpair_chest((x, y, z));
        // Bannière : l'objet rendu garde sa couleur et ses motifs
        let mut banner_patterns = 0u64;
        let mut banner_base: Option<u16> = None;
        if let Some(tile) = self.world.tiles.remove((x, y, z)) {
            // (un juke-box cassé se tait)
            if tile.tile_type() == crate::block::TileType::Jukebox {
                if let Some((_, disc)) = tile
                    .inventory()
                    .and_then(|i| i.contents().into_iter().next())
                {
                    self.stop_record((x, y, z), disc.id);
                }
            }
            if let Some(inv) = tile.inventory() {
                loot.extend(
                    inv.contents()
                        .into_iter()
                        .map(|(_, item)| (item.id, item.count)),
                );
            }
            if tile.tile_type() == crate::block::TileType::Banner {
                banner_base = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "Base")
                    .and_then(|(_, v)| v.as_i64())
                    .map(|b| b.clamp(0, 15) as u16);
                banner_patterns = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "Patterns")
                    .map(|(_, v)| crate::item::banner::from_tag(&v))
                    .unwrap_or(0);
            }
        }
        let banner_item = banner_base.and_then(|_| self.item_id("banner"));
        // Lit : l'objet rendu garde sa couleur
        let bed_colour = self.bed_colors.remove(&(x, y, z));
        let bed_item = bed_colour.and_then(|_| self.item_id("bed"));
        // Le butin saute du centre du bloc et retombe (ou va dans l'inventaire si le jeu refuse
        // les objets au sol)
        for (n, (id, count)) in loot.into_iter().enumerate() {
            let vel = self.scatter(n as u64, 0.2);
            let meta = if Some(id) == bed_item {
                bed_colour.unwrap_or(0) as u16
            } else if Some(id) == banner_item {
                banner_base.unwrap_or(0)
            } else {
                0
            };
            let ench = if Some(id) == banner_item {
                crate::item::Ench(banner_patterns)
            } else {
                Default::default()
            };
            let stack = inventory::ItemStack {
                id,
                count,
                net_id: 0,
                meta,
                damage: 0,
                ench,
                label: 0,
            };
            if !self.drop_stack(
                (x as f32 + 0.5, y as f32 + 0.25, z as f32 + 0.5),
                vel,
                stack,
                10,
            ) {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.add_kind(stack, count as u32);
                }
                self.send_inventory(addr);
            }
        }
    }

    /// Bloc posé par un objet : d'après les données du jeu si elles sont chargées et
    /// annoncées au jeu, sinon d'après la petite liste connue par cœur.
    fn block_for(&self, id: i16) -> Option<u32> {
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.block_for_item(id),
            _ => bedrock::block_for_item(id),
        }
    }

    /// Bloc joint à l'objet quand il est envoyé au jeu (0 : aucun) : celui d'un objet-bloc
    /// seulement, pas celui que pose la redstone ou une graine.
    fn net_block(&self, id: i16) -> u32 {
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.net_block_of_item(id).unwrap_or(0),
            _ => bedrock::block_for_item(id).unwrap_or(0),
        }
    }

    /// Objet obtenu en cassant un bloc.
    fn drop_for(&self, block: u32) -> Option<i16> {
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.drop_for_block(block),
            _ => bedrock::drop_for_block(block),
        }
    }

    /// Identifiant d'un objet d'après son nom, parmi ceux que le jeu connaît.
    fn item_id(&self, name: &str) -> Option<i16> {
        let short = name.trim_start_matches("minecraft:");
        match (&self.data, self.items_level) {
            (Some(d), 2) => d.item(short).map(|i| i.id),
            (_, 0) => None,
            _ => bedrock::GIVABLE_BLOCKS
                .iter()
                .find(|(n, _)| *n == short)
                .map(|(_, id)| *id),
        }
    }

    /// Ajoute des objets à l'inventaire d'un joueur et lui renvoie son inventaire.
    /// Faux si tout n'a pas pu être rangé.
    /// Annonce la nouvelle apparence d'un joueur : à lui-même et à ceux qui l'ont dans leur
    /// liste, par le paquet de skin (rien ne clignote) ; aux autres, en le faisant réapparaître.
    fn skin_changed(&mut self, addr: &SocketAddr) {
        let Some((id, skin, uuid)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.skin.clone(), c.uuid))
        else {
            return;
        };
        let Some(skin) = skin.filter(|_| !self.refused_extras.contains(&bedrock::ID_PLAYER_SKIN))
        else {
            // (sans skin à annoncer : il sort de la liste et reprend l'apparence par défaut)
            return self.show_again(id);
        };
        // Tous ceux qui l'ont dans leur liste, lui compris, sous l'identifiant qu'il y porte
        let listed: Vec<(SocketAddr, [u8; 16])> = self
            .clients
            .iter()
            .filter_map(|(a, c)| c.listed.get(&id).map(|u| (*a, *u)))
            .collect();
        let knows_self = listed.iter().any(|(a, _)| a == addr);
        for (viewer, uuid) in listed {
            self.send(
                &viewer,
                bedrock::ID_PLAYER_SKIN,
                &bedrock::player_skin(&uuid, true, &skin),
            );
        }
        // Pas encore dans sa propre liste (il n'avait pas de skin, ou vient d'arriver) : le
        // paquet part quand même sous l'identifiant de son jeu, et la liste suivra
        if let (false, Some(uuid)) = (knows_self, uuid) {
            self.send(
                addr,
                bedrock::ID_PLAYER_SKIN,
                &bedrock::player_skin(&uuid, false, &skin),
            );
        }
        // Ceux qui le voient sans l'avoir dans leur liste (il n'avait pas de skin jusque-là)
        let unlisted: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id) && !c.listed.contains_key(&id))
            .map(|(a, _)| *a)
            .collect();
        for viewer in unlisted {
            if let Some(c) = self.clients.get_mut(&viewer) {
                c.visible.remove(&id);
            }
            self.send(
                &viewer,
                bedrock::ID_REMOVE_ACTOR,
                &bedrock::remove_actor(id),
            );
        }
    }

    /// Nouveau texte au-dessus de la tête d'un joueur (`joueur:setNameTag`) : envoyé à ceux qui
    /// le voient déjà ; les autres le reçoivent à son apparition.
    fn name_tag_changed(&mut self, addr: &SocketAddr, text: &str) {
        let Some((id, name)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.name.clone().unwrap_or_default()))
        else {
            return;
        };
        let shown = if text.is_empty() {
            name
        } else {
            text.to_string()
        };
        let packet = bedrock::set_actor_data(id, &[(4u32, bedrock::Meta::Text(shown))]);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// `joueur:setProperty` : la valeur est gardée (pour ceux qui le verront apparaître) et
    /// envoyée au joueur lui-même et à ceux qui le voient déjà.
    fn player_property_changed(&mut self, addr: &SocketAddr, index: u32, value: i32) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        match c.player_props.iter_mut().find(|p| p.0 == index) {
            Some(p) if p.1 == value => return,
            Some(p) => p.1 = value,
            None => c.player_props.push((index, value)),
        }
        let id = c.id;
        let packet = bedrock::set_actor_property(id, index, value);
        let to: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in to {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Fait réapparaître un joueur ou un PNJ chez ceux qui le voient, après un changement
    /// d'apparence : le jeu ne prend le skin qu'à l'apparition, dans la liste des joueurs.
    /// Retiré ici, il revient au prochain tour de visibilité avec sa nouvelle entrée.
    fn show_again(&mut self, id: i64) {
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&id) || c.listed.contains_key(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            let Some(c) = self.clients.get_mut(&v) else {
                continue;
            };
            let (seen, listed) = (c.visible.remove(&id), c.listed.remove(&id));
            if seen {
                self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
            }
            if let Some(uuid) = listed {
                self.send(
                    &v,
                    bedrock::ID_PLAYER_LIST,
                    &bedrock::player_list_remove(&[uuid]),
                );
            }
        }
    }

    /// Un effet demandé par un plugin pour un joueur : particule, son, titre, pièce d'armure.
    fn player_fx(&mut self, addr: &SocketAddr, kind: &str, text: &str, n: &[f64]) {
        let Some(me) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.stage == Stage::InGame)
            .map(|c| c.pos)
        else {
            return;
        };
        let at = |from: usize| match (n.get(from), n.get(from + 1), n.get(from + 2)) {
            (Some(x), Some(y), Some(z)) => (*x as f32, *y as f32, *z as f32),
            _ => me,
        };
        match kind {
            "transfer" => {
                let port = n.first().map(|p| *p as i64).unwrap_or(19132);
                if let Err(e) = self.transfer_player(addr, text, port) {
                    warn!("joueur:transfer : {}", e);
                }
            }
            // Cacher un joueur à celui-ci, le lui remontrer ; le cacher à tous
            "hide" | "show" => {
                let viewer = self
                    .clients
                    .get(addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default()
                    .to_lowercase();
                let target = text.trim().to_lowercase();
                if target.is_empty() || target == viewer {
                    return;
                }
                if kind == "hide" {
                    let set = self.hidden_from.entry(viewer).or_default();
                    if set.len() < 10_000 {
                        set.insert(target);
                    }
                } else if let Some(set) = self.hidden_from.get_mut(&viewer) {
                    set.remove(&target);
                    if set.is_empty() {
                        self.hidden_from.remove(&viewer);
                    }
                }
            }
            "vanish" => {
                let me = self
                    .clients
                    .get(addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default()
                    .to_lowercase();
                if text == "true" {
                    self.vanished.insert(me);
                } else {
                    self.vanished.remove(&me);
                }
            }
            // Élan donné au joueur (tremplin, boule de feu, recul sur mesure) : son jeu l'applique
            "motion" => {
                let (Some(x), Some(y), Some(z)) = (n.first(), n.get(1), n.get(2)) else {
                    return;
                };
                let v = |a: &f64| (*a as f32).clamp(-10.0, 10.0);
                let id = self.clients.get(addr).map(|c| c.id).unwrap_or(0);
                if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                    self.send(
                        addr,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(id, (v(x), v(y), v(z))),
                    );
                }
                // (la chute se compte de nouveau depuis le sommet de l'élan)
                if let Some(c) = self.clients.get_mut(addr) {
                    c.fall_peak = None;
                }
            }
            "particle"
                if !text.is_empty()
                    && !self
                        .refused_extras
                        .contains(&bedrock::ID_SPAWN_PARTICLE_EFFECT) =>
            {
                let dim = self.world.generator().kind.dimension() as u8;
                // « nom », ou « nom \t variables Molang (JSON) \t joueur suivi » et la créature
                // suivie en quatrième nombre
                let mut parts = text.splitn(3, '\t');
                let name = parts.next().unwrap_or_default();
                let molang = parts
                    .next()
                    .filter(|j| !j.is_empty() && crate::json::parse(j).is_ok());
                let follow_player = parts.next().filter(|p| !p.is_empty());
                let actor = match (follow_player, n.get(3).copied().unwrap_or(0.0) as i64) {
                    (Some(p), _) => self
                        .clients
                        .values()
                        .find(|c| c.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(p)))
                        .map(|c| c.id as i64)
                        .unwrap_or(-1),
                    (None, id) if id > 0 => id,
                    _ => -1,
                };
                self.send(
                    addr,
                    bedrock::ID_SPAWN_PARTICLE_EFFECT,
                    &bedrock::spawn_particle_effect_with(dim, actor, at(0), name, molang),
                );
            }
            "sound"
                if !text.is_empty() && !self.refused_extras.contains(&bedrock::ID_PLAY_SOUND) =>
            {
                let volume = n
                    .first()
                    .map(|v| (*v as f32).clamp(0.0, 16.0))
                    .unwrap_or(1.0);
                let pitch = n
                    .get(1)
                    .map(|v| (*v as f32).clamp(0.01, 4.0))
                    .unwrap_or(1.0);
                let newer = self
                    .clients
                    .get(addr)
                    .is_some_and(|c| crate::versions::features(c.protocol).sound_delay_and_attach);
                self.send(
                    addr,
                    bedrock::ID_PLAY_SOUND,
                    &bedrock::play_sound(text, at(2), volume, pitch, newer),
                );
            }
            // Couper un bruit nommé chez ce joueur ; sans nom, tous ses bruits et sa musique
            "stopsound" if !self.refused_extras.contains(&bedrock::ID_STOP_SOUND) => {
                let name = text.trim();
                self.send(
                    addr,
                    bedrock::ID_STOP_SOUND,
                    &bedrock::stop_sound(name, name.is_empty()),
                );
            }
            // Immobiliser le joueur (son jeu ne le laisse plus bouger), ou le libérer
            "immobile" => {
                let on = text == "true";
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                if c.immobile != on {
                    c.immobile = on;
                    self.show_using(addr);
                }
            }
            // Ligne sous le pseudo (donnée 84, SCORE_TAG), vue par les autres : envoyée à ceux
            // qui le voient déjà ; les autres la reçoivent à son apparition
            "scoretag" => {
                let text = crate::entity::clean_tag(text, crate::entity::NAME_TAG_MAX);
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                if c.score_tag == text {
                    return;
                }
                c.score_tag = text.clone();
                let id = c.id;
                let packet = bedrock::set_actor_data(id, &[(84u32, bedrock::Meta::Text(text))]);
                let viewers: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(a, c)| *a != addr && c.visible.contains(&id))
                    .map(|(a, _)| *a)
                    .collect();
                for v in viewers {
                    self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
                }
            }
            "tip" => self.send(addr, bedrock::ID_TEXT, &bedrock::text_tip(text)),
            "title" | "actionbar" | "cleartitle"
                if !self.refused_extras.contains(&bedrock::ID_SET_TITLE) =>
            {
                let ticks = |i: usize, default: i32| {
                    n.get(i)
                        .map(|v| (*v as i32).clamp(0, 72_000))
                        .unwrap_or(default)
                };
                match kind {
                    "cleartitle" => self.send(
                        addr,
                        bedrock::ID_SET_TITLE,
                        &bedrock::set_title(0, "", 0, 0, 0),
                    ),
                    "actionbar" => self.send(
                        addr,
                        bedrock::ID_SET_TITLE,
                        &bedrock::set_title(4, text, 0, 0, 0),
                    ),
                    _ => {
                        let (title, subtitle) = text.split_once('\t').unwrap_or((text, ""));
                        self.send(
                            addr,
                            bedrock::ID_SET_TITLE,
                            &bedrock::set_title(5, "", ticks(0, 10), ticks(1, 70), ticks(2, 20)),
                        );
                        // (le sous-titre d'abord : il s'affiche avec le titre qui le suit)
                        if !subtitle.is_empty() {
                            self.send(
                                addr,
                                bedrock::ID_SET_TITLE,
                                &bedrock::set_title(3, subtitle, 0, 0, 0),
                            );
                        }
                        self.send(
                            addr,
                            bedrock::ID_SET_TITLE,
                            &bedrock::set_title(2, title, 0, 0, 0),
                        );
                    }
                }
            }
            "scale" => {
                let scale = n
                    .first()
                    .map(|v| (*v as f32).clamp(0.1, 10.0))
                    .unwrap_or(1.0);
                let Some(id) = self.clients.get_mut(addr).map(|c| {
                    c.scale = scale;
                    c.id
                }) else {
                    return;
                };
                // Lui-même, et ceux qui le voient ; les autres l'apprendront en le voyant
                // (la taille, et la zone de coups qui va avec : 0,6 sur 1,8 à taille normale)
                let packet = bedrock::set_actor_data(
                    id,
                    &[
                        (38u32, bedrock::Meta::Float(scale)),
                        (53, bedrock::Meta::Float(0.6 * scale)),
                        (54, bedrock::Meta::Float(1.8 * scale)),
                    ],
                );
                let viewers: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(a, c)| *a == addr || c.visible.contains(&id))
                    .map(|(a, _)| *a)
                    .collect();
                for v in viewers {
                    self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
                }
            }
            "sidebar" | "clearsidebar"
                if !self
                    .refused_extras
                    .contains(&bedrock::ID_SET_DISPLAY_OBJECTIVE) =>
            {
                // (toujours retiré d'abord : le jeu garde les anciennes lignes sinon)
                self.send(
                    addr,
                    bedrock::ID_REMOVE_OBJECTIVE,
                    &bedrock::remove_objective("basalt"),
                );
                if kind == "sidebar" {
                    let mut lines = text.split('\t');
                    let title = lines.next().unwrap_or("");
                    let lines: Vec<&str> = lines.take(15).collect();
                    self.send(
                        addr,
                        bedrock::ID_SET_DISPLAY_OBJECTIVE,
                        &bedrock::set_display_objective("sidebar", "basalt", title),
                    );
                    if !lines.is_empty() {
                        self.send(
                            addr,
                            bedrock::ID_SET_SCORE,
                            &bedrock::set_score_lines("basalt", &lines),
                        );
                    }
                }
            }
            "bossbar" | "clearbossbar"
                if !self.refused_extras.contains(&bedrock::ID_BOSS_EVENT) =>
            {
                let Some(id) = self.clients.get(addr).map(|c| c.id) else {
                    return;
                };
                // (retirée d'abord : le jeu ne remplace pas une barre déjà affichée)
                self.send(addr, bedrock::ID_BOSS_EVENT, &bedrock::boss_hide(id));
                if kind == "bossbar" {
                    let progress = n
                        .first()
                        .map(|v| (*v as f32).clamp(0.0, 1.0))
                        .unwrap_or(1.0);
                    let color = n.get(1).map(|v| (*v as u32).min(6)).unwrap_or(5);
                    self.send(
                        addr,
                        bedrock::ID_BOSS_EVENT,
                        &bedrock::boss_show(id, text, progress, color),
                    );
                }
            }
            "skin" | "cape" | "resetskin" | "part" | "unpart" | "noparts" => {
                if self.plugin_skins_refused && kind != "resetskin" {
                    return;
                }
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                let name = c.name.clone().unwrap_or_default();
                // Ce que les plugins ont demandé pour ce joueur : un skin, une cape, des pièces.
                // L'apparence montrée est refaite à partir de là ; si elle ne peut pas l'être
                // (fichier absent, skin qui n'accepte pas de pièces), la demande est oubliée.
                let before = (
                    c.plugin_skin.clone(),
                    c.plugin_cape.clone(),
                    c.skin_parts.clone(),
                );
                match kind {
                    "skin" => {
                        let base = c
                            .own_skin
                            .as_deref()
                            .cloned()
                            .unwrap_or_else(crate::player::Skin::standard);
                        match base.with_files(text, n.first() == Some(&1.0)) {
                            Ok(skin) => c.plugin_skin = Some(Arc::new(skin)),
                            Err(why) => return warn!("Skin de plugin pour {} : {}", name, why),
                        }
                    }
                    "cape" => c.plugin_cape = Some(text.to_string()),
                    "part" if c.skin_parts.iter().any(|p| p == text) => return,
                    "part" if c.skin_parts.len() >= 8 => {
                        return warn!("Pièce de skin pour {} : 8 pièces au plus", name)
                    }
                    "part" => c.skin_parts.push(text.to_string()),
                    "unpart" => c.skin_parts.retain(|p| p != text),
                    "noparts" => c.skin_parts.clear(),
                    _ => {
                        c.plugin_skin = None;
                        c.plugin_cape = None;
                        c.skin_parts.clear();
                    }
                }
                let made: Result<Option<Arc<crate::player::Skin>>, String> = if c
                    .plugin_skin
                    .is_none()
                    && c.plugin_cape.is_none()
                    && c.skin_parts.is_empty()
                {
                    Ok(c.own_skin.clone())
                } else {
                    let base = c
                        .plugin_skin
                        .as_deref()
                        .or(c.own_skin.as_deref())
                        .cloned()
                        .unwrap_or_else(crate::player::Skin::standard);
                    let with_parts = if c.skin_parts.is_empty() {
                        Ok(base)
                    } else {
                        base.with_parts(&c.skin_parts)
                    };
                    with_parts
                        .and_then(|s| match &c.plugin_cape {
                            Some(cape) => s.with_cape(cape),
                            None => Ok(s),
                        })
                        .map(|s| Some(Arc::new(s)))
                };
                let next = match made {
                    Ok(next) => next,
                    Err(why) => {
                        (c.plugin_skin, c.plugin_cape, c.skin_parts) = before;
                        return warn!("Skin de plugin pour {} : {}", name, why);
                    }
                };
                if c.skin == next {
                    return;
                }
                c.skin = next;
                self.plugin_skins_shown |= kind != "resetskin";
                self.skin_changed(addr);
            }
            "armor" => {
                let slot = n.first().map(|v| *v as usize).unwrap_or(0).min(3);
                // (un objet inconnu laisse la pièce telle quelle ; vide : la case se vide)
                let ench = Self::plugin_ench(text);
                let (item, label) = Self::plugin_item(text);
                let id = if item.is_empty() {
                    Some(0)
                } else {
                    self.item_id(item)
                };
                if let (Some(id), Some(c)) = (id, self.clients.get_mut(addr)) {
                    c.inv.set_armor(slot, id, if id == 0 { 0 } else { label });
                    if id != 0 {
                        c.inv.armor.slots[slot].ench = ench;
                    }
                    c.inv_touched = true;
                    self.send_inventory(addr);
                }
            }
            _ => {}
        }
    }

    /// L'objet qu'un plugin donne : « objet » ou « objet<TAB>nom<TAB>lignes » (voir
    /// `Player:give` dans sandbox.lua). Renvoie le nom de l'objet et son étiquette.
    fn plugin_item(sheet: &str) -> (&str, u32) {
        let mut parts = sheet.splitn(4, '\t');
        let item = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let lore: Vec<String> = parts
            .next()
            .unwrap_or("")
            .split('\u{1f}')
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect();
        (item, crate::item::label::intern(name, &lore))
    }

    /// Les enchantements qu'un plugin donne à un objet : quatrième champ de sa fiche,
    /// « sharpness=3,unbreaking=1 » (noms du jeu ; un nom inconnu est ignoré, le niveau est
    /// ramené entre 1 et 31).
    fn plugin_ench(sheet: &str) -> crate::item::Ench {
        crate::item::enchant::parse_list(sheet.split('\t').nth(3).unwrap_or(""))
    }

    fn add_item(&mut self, addr: &SocketAddr, id: i16, count: u16) -> bool {
        let left = match self.clients.get_mut(addr) {
            Some(c) => {
                c.inv_touched = true;
                c.inv.add(id, count as u32)
            }
            None => return false,
        };
        self.send_inventory(addr);
        left == 0
    }

    /// Envoie au joueur le contenu de son sac et de sa barre d'objets, de son armure et de sa
    /// seconde main.
    fn send_inventory(&mut self, addr: &SocketAddr) {
        self.send_inventory_with(addr, false);
    }

    /// Idem ; `worn` : l'armure et la seconde main sont envoyées même vides (après les avoir vidées).
    fn send_inventory_with(&mut self, addr: &SocketAddr, worn: bool) {
        // (un sac sans numéro n'est utilisable par le jeu qu'une fois numéroté)
        self.number_bundles(addr);
        let (windows, protocol) = match self.clients.get(addr) {
            // Objets : écriture relevée en 1.26.60 et plus seulement (avant, un objet vide et
            // l'identifiant du conteneur s'écrivent autrement : le jeu 1.26.40 quittait la partie)
            Some(c) if c.protocol >= 2225 => {
                let of = |slots: &[inventory::ItemStack]| -> Vec<inventory::ItemStack> {
                    slots.to_vec()
                };
                let mut windows = vec![(0u32, of(&c.inv.main.slots))];
                // Armure et seconde main : envoyées seulement si elles portent quelque chose
                if worn || c.inv.armor.slots.iter().any(|s| !s.is_empty()) {
                    windows.push((120, of(&c.inv.armor.slots)));
                }
                if worn || c.inv.offhand.slots.iter().any(|s| !s.is_empty()) {
                    windows.push((119, of(&c.inv.offhand.slots)));
                }
                (windows, c.protocol)
            }
            _ => return,
        };
        for (window, slots) in windows {
            let slots: Vec<bedrock::Slot> = slots
                .iter()
                .map(|s| {
                    (
                        s.id,
                        s.count,
                        s.net_id,
                        self.net_block(s.id),
                        s.meta,
                        s.damage,
                        s.ench.0,
                        s.label,
                    )
                })
                .collect();
            let pk = bedrock::container_items(
                window,
                &slots,
                self.item_net_ids,
                crate::versions::features(protocol),
            );
            self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
        }
        // (… et ce que portent ses sacs)
        self.send_bundles(addr);
    }

    /// Le joueur ouvre son inventaire : le serveur confirme l'ouverture de l'écran.
    fn on_open_inventory(&mut self, addr: &SocketAddr) {
        // Écran de monture resté ouvert chez nous alors que le jeu ne l'a pas montré : oublié
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window != 0 && c.inv.block_mob.is_some())
            .unwrap_or(false)
        {
            self.force_close(addr);
        }
        // Écran d'échange resté ouvert chez nous alors que le jeu demande l'inventaire : il est
        // fermé de son côté. On l'oublie, et ce qui restait devant le villageois revient au sac.
        let mut resend = false;
        if let Some(c) = self
            .clients
            .get_mut(addr)
            .filter(|c| c.inv.trade_mob.is_some())
        {
            c.inv.open_window = 0;
            c.inv.trade_mob = None;
            for i in [4usize, 5] {
                let left = c.inv.craft.slots[i];
                if !left.is_empty() {
                    c.inv.craft.slots[i] = inventory::ItemStack::EMPTY;
                    c.inv.add(left.id, left.count as u32);
                    resend = true;
                }
            }
        }
        if resend {
            self.send_inventory(addr);
        }
        // Tout autre écran resté ouvert chez nous (coffre refusé par le jeu…) : oublié aussi
        self.forget_stale_screen(addr);
        // En selle sur une monture apprivoisée : c'est son inventaire qui s'ouvre
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.riding) {
            if self.open_mob_inventory(addr, mob) {
                return;
            }
        }
        let id = match self.clients.get_mut(addr) {
            Some(c) if c.protocol >= 2225 && c.inv.open_window == 0 => {
                c.inv.open_window = 1;
                c.id
            }
            _ => return,
        };
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_inventory(1, id),
        );
    }

    /// Le joueur ferme un écran de conteneur : le serveur confirme. Un objet resté au bout
    /// du curseur retourne dans l'inventaire.
    fn on_close_container(&mut self, addr: &SocketAddr, body: &[u8]) {
        let (window, kind) = match bedrock::read_container_close(body) {
            Some(v) => v,
            None => return,
        };
        // Fermeture d'une autre fenêtre que celle ouverte (le jeu ferme la fenêtre -1 en
        // préparant l'écran de monture) : l'écran ouvert reste ouvert. La répondre comme une
        // fermeture ordinaire vidait l'écran côté serveur (objets du coffre de l'âne refusés)
        // et le jeu signalait une réponse du mauvais type.
        // (l'écran d'échange, lui, se ferme quel que soit le numéro que le jeu annonce : sans
        // réponse à sa fermeture, le jeu n'ouvre plus aucun écran, pas même l'inventaire)
        let open = self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window)
            .unwrap_or(0);
        let trading = self
            .clients
            .get(addr)
            .map(|c| c.inv.trade_mob.is_some())
            .unwrap_or(false);
        if self.cfg.debug {
            debug!(
                "{} : fermeture de la fenêtre {} (type {}), fenêtre ouverte {}, échange {}",
                addr, window, kind, open, trading
            );
        }
        if open != 0 && window != open && !trading {
            self.send(
                addr,
                bedrock::ID_CONTAINER_CLOSE,
                &bedrock::container_close(window, kind, true),
            );
            // Fenêtre -1 juste après l'ouverture d'un bloc (coffre, four, établi…) : le jeu
            // refuse cet écran. Sans l'oublier ici, le joueur resterait « dans » ce coffre et
            // plus aucun écran ne s'ouvrirait jusqu'à sa reconnexion. (Pour une monture, cette
            // même fermeture prépare son écran : celui-là reste ouvert.)
            let refused = window == 0xff
                && self
                    .clients
                    .get(addr)
                    .map(|c| {
                        c.inv.block_mob.is_none()
                            && self.tick.saturating_sub(c.screen_tick) <= SCREEN_REFUSAL
                    })
                    .unwrap_or(false);
            if refused {
                if self.cfg.debug {
                    debug!("{} : écran {} refusé par le jeu, oublié", addr, open);
                }
                self.reset_screen(addr);
            }
            return;
        }
        self.reset_screen(addr);
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, kind, false),
        );
    }

    /// Un écran resté ouvert chez nous alors que le jeu ne le montre pas (il l'a refusé, ou sa
    /// fermeture s'est perdue) : oublié, pour que le suivant puisse s'ouvrir. `true` s'il y en
    /// avait un. À n'appeler que sur un geste que le jeu ne permet pas avec un écran ouvert
    /// (clic sur un bloc ou une créature, demande d'inventaire) ; un écran ouvert à l'instant
    /// est laissé, le jeu répétant son clic tant que le bouton est tenu.
    pub(super) fn forget_stale_screen(&mut self, addr: &SocketAddr) -> bool {
        let window = match self.clients.get(addr) {
            Some(c)
                if c.inv.open_window != 0
                    && self.tick.saturating_sub(c.screen_tick) > SCREEN_SETTLE =>
            {
                c.inv.open_window
            }
            _ => return false,
        };
        if self.cfg.debug {
            debug!(
                "{} : écran {} resté ouvert sans que le jeu le montre, oublié",
                addr, window
            );
        }
        self.reset_screen(addr);
        // (au cas où le jeu l'aurait tout de même : il le ferme)
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, 0, true),
        );
        true
    }

    /// Remet à zéro l'écran ouvert d'un joueur : plus de bloc ni de créature regardés, et ce
    /// que tenait la souris ou la grille de fabrication retourne dans son sac.
    fn reset_screen(&mut self, addr: &SocketAddr) {
        // Fin d'un échange : le villageois n'échange plus avec personne
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.inv.trade_mob) {
            self.send(
                addr,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_data(mob, &[(68, bedrock::Meta::Long(0))]),
            );
        }
        self.menu_closed(addr);
        if let Some((pos, kind)) = self
            .clients
            .get_mut(addr)
            .and_then(|c| c.plugin_open.take())
        {
            if self.plugins.listens("InventoryCloseEvent") {
                let state = self.world.get(pos.0, pos.1, pos.2);
                let fields = vec![
                    ("player", self.name_json(addr)),
                    ("block", self.block_json(state, pos)),
                    ("inventoryType", Json::Str(kind)),
                    ("world", Json::Str(self.realm.clone())),
                ];
                self.fire("InventoryCloseEvent", fields);
            }
        }
        let mut resend = false;
        let mut cursor = false;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = 0;
            c.inv.block_pos = None;
            c.inv.ender_open = false;
            c.inv.block_mob = None;
            c.inv.block_cart = None;
            c.inv.trade_mob = None;
            c.inv.block.slots.clear();
            c.inv.block_is_furnace = false;
            c.inv.block_is_brewing = false;
            c.inv.block_is_crafter = false;
            c.station = None;
            c.enchant_options.clear();
            c.enchant_for = inventory::ItemStack::EMPTY;
            // (objets rendus tels quels : variante, usure et enchantements gardés)
            let held = c.inv.cursor.slots[0];
            if !held.is_empty() {
                c.inv.cursor.slots[0] = inventory::ItemStack::EMPTY;
                c.inv.add_kind(held, held.count as u32);
                resend = true;
                cursor = true;
            }
            // Ce qui reste dans la grille de fabrication ou dans un atelier retourne dans le sac
            for i in 0..c.inv.craft.slots.len() {
                let left = c.inv.craft.slots[i];
                if !left.is_empty() {
                    c.inv.craft.slots[i] = inventory::ItemStack::EMPTY;
                    c.inv.add_kind(left, left.count as u32);
                    resend = true;
                }
            }
        }
        if resend {
            self.send_inventory(addr);
        }
        // Ce que tenait la souris est retourné dans le sac : le jeu doit le savoir, sinon il
        // garde l'objet « collé » à la souris et toutes ses demandes suivantes sont refusées
        if cursor && !self.refused_extras.contains(&bedrock::ID_INVENTORY_SLOT) {
            self.send(addr, bedrock::ID_INVENTORY_SLOT, &bedrock::cursor_cleared());
        }
    }

    /// Demandes de déplacement d'objets : chacune est vérifiée et appliquée en entier, ou refusée.
    fn on_stack_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let requests = match bedrock::read_stack_requests(body) {
            Some(r) => r,
            None => {
                if self.cfg.debug {
                    let hex: String = body
                        .iter()
                        .take(200)
                        .map(|b| format!("{:02x}", b))
                        .collect();
                    debug!(
                        "{} : demande d'inventaire illisible ({} octets) {}",
                        addr,
                        body.len(),
                        hex
                    );
                }
                // Le jeu a déjà appliqué sa demande de son côté : on lui renvoie l'état réel
                self.send_inventory(addr);
                if self.load_block_view(addr) {
                    let view = self
                        .clients
                        .get(addr)
                        .filter(|c| {
                            c.inv.block_pos.is_some()
                                || c.inv.block_mob.is_some()
                                || c.inv.block_cart.is_some()
                                || c.inv.menu.is_some()
                        })
                        .map(|c| c.inv.block.slots.clone());
                    if let Some(slots) = view {
                        self.send_block_content(addr, &slots);
                    }
                }
                return;
            }
        };
        if self.cfg.debug {
            let hex: String = body
                .iter()
                .take(200)
                .map(|b| format!("{:02x}", b))
                .collect();
            debug!("{} : demande d'inventaire {:?} — {}", addr, requests, hex);
        }
        for request in requests {
            // Inventaire d'un plugin : les clics lui sont rapportés, et rien n'en sort s'il est verrouillé
            if self.menu_request(addr, &request) {
                continue;
            }
            // Armure enfilée d'un clic droit : le serveur vient de faire l'échange. Si le jeu
            // envoie en plus sa propre demande pour le même geste, l'appliquer déferait tout.
            const ARMOR_CONTAINER: u8 = 6;
            let debug = self.cfg.debug;
            let on_armor = request.actions.iter().any(|a| match a {
                bedrock::StackAction::Take { from, to, .. }
                | bedrock::StackAction::Place { from, to, .. } => {
                    from.container == ARMOR_CONTAINER || to.container == ARMOR_CONTAINER
                }
                bedrock::StackAction::Swap { a, b } => {
                    a.container == ARMOR_CONTAINER || b.container == ARMOR_CONTAINER
                }
                _ => false,
            });
            // Malédiction du lien : hors créatif, une pièce maudite ne quitte pas son emplacement
            let bound = on_armor
                && self.clients.get(addr).is_some_and(|c| {
                    c.mode != GameMode::Creative
                        && request.actions.iter().any(|a| {
                            let from_armor = |r: &bedrock::SlotRef| {
                                r.container == ARMOR_CONTAINER
                                    && c.inv.armor.slots.get(r.slot as usize).is_some_and(|s| {
                                        !s.is_empty()
                                            && crate::item::banner::enchants_of(s)
                                                .level(crate::item::enchant::BINDING)
                                                > 0
                                    })
                            };
                            match a {
                                bedrock::StackAction::Take { from, .. }
                                | bedrock::StackAction::Place { from, .. }
                                | bedrock::StackAction::Drop { from, .. }
                                | bedrock::StackAction::Destroy { from, .. } => from_armor(from),
                                bedrock::StackAction::Swap { a, b } => {
                                    from_armor(a) || from_armor(b)
                                }
                                _ => false,
                            }
                        })
                });
            if bound {
                self.send(
                    addr,
                    bedrock::ID_ITEM_STACK_RESPONSE,
                    &bedrock::item_stack_response(request.id, None),
                );
                self.send_inventory_with(addr, true);
                continue;
            }
            if on_armor {
                let tick = self.tick;
                let just_equipped = self
                    .clients
                    .get(addr)
                    .map(|c| tick.saturating_sub(c.armor_at) < 6)
                    .unwrap_or(false);
                if debug {
                    debug!(
                        "demande d'inventaire sur l'armure{} : {:?}",
                        if just_equipped {
                            " (ignorée : pièce enfilée à l'instant d'un clic droit)"
                        } else {
                            ""
                        },
                        request.actions
                    );
                }
                if just_equipped {
                    self.send(
                        addr,
                        bedrock::ID_ITEM_STACK_RESPONSE,
                        &bedrock::item_stack_response(request.id, None),
                    );
                    self.send_inventory_with(addr, true);
                    continue;
                }
                if let Some(c) = self.clients.get_mut(addr) {
                    c.armor_asked_at = tick;
                    c.armor_before = [0, 1, 2, 3].map(|i| c.inv.armor.slots[i].id);
                }
            }
            // Menu créatif : l'objet demandé doit exister, et le serveur être en mode créatif
            let creative = self
                .clients
                .get(addr)
                .map(|c| c.mode == GameMode::Creative)
                .unwrap_or(false);
            let from_menu = request
                .actions
                .iter()
                .any(|a| matches!(a, bedrock::StackAction::CraftCreative { .. }));
            let created = match &request.created {
                Some(name) if creative || !from_menu => self.item_id(name),
                _ => None,
            };
            // Le bloc ouvert (four qui cuit…) peut avoir changé depuis la dernière demande
            if !self.load_block_view(addr) {
                return;
            }
            // Fabrication : le résultat annoncé doit venir d'une vraie recette qui correspond à la
            // grille ; le serveur en déduit ce que chaque case doit perdre
            let crafting = request.actions.iter().any(|a| {
                matches!(
                    a,
                    bedrock::StackAction::CraftRecipe { .. } | bedrock::StackAction::Beacon { .. }
                )
            });
            // (devant un villageois, c'est un échange : l'offre qui porte ce numéro)
            let trade = if crafting {
                self.check_trade(addr, &request)
            } else {
                None
            };
            let created = trade.as_ref().map(|t| t.sell.0).or(created);
            // (devant un atelier : tailleur de pierre, table de forgeron ou d'enchantement)
            let station = if crafting && trade.is_none() {
                self.check_station(addr, &request)
            } else {
                None
            };
            let craft = if crafting && trade.is_none() && station.is_none() {
                self.check_craft(addr, &request)
            } else {
                None
            };
            if crafting && craft.is_none() && trade.is_none() && station.is_none() && self.cfg.debug
            {
                debug!("{} : fabrication refusée ({:?} ×{} ne correspond à aucune recette pour cette grille)", addr, request.created, request.created_count);
            }
            // Contenu d'un sac : chargé le temps de la demande
            let bundle = match self.prepare_bundle(addr, &request) {
                Ok(b) => b,
                Err(()) => {
                    self.send(
                        addr,
                        bedrock::ID_ITEM_STACK_RESPONSE,
                        &bedrock::item_stack_response(request.id, None),
                    );
                    self.send_inventory(addr);
                    continue;
                }
            };
            let mut dropped: Vec<(inventory::ItemStack, (Target, usize))> = Vec::new();
            let outcome = match self.clients.get_mut(addr) {
                Some(c) if c.stage == Stage::InGame => Self::run_stack_request(
                    &mut c.inv,
                    &request,
                    created,
                    craft.as_ref(),
                    trade.as_ref(),
                    station.as_ref(),
                    &mut dropped,
                    &self.bundles,
                ),
                _ => return,
            };
            // (lâcher annulé : l'inventaire est renvoyé après la réponse, qui montre la case vidée)
            let mut put_back = false;
            if !dropped.is_empty() {
                // Lancé depuis les yeux du joueur, dans la direction de son regard
                let at = self.throw_from(addr);
                if let Some((at, vel)) = at {
                    for (stack, from) in dropped {
                        let count = stack.count;
                        // Écouteurs : un objet dont le lâcher est annulé revient à sa case
                        let out = self.fire(
                            "PlayerDropItemEvent",
                            vec![
                                ("player", self.name_json(addr)),
                                ("item", self.stack_json(&stack, count)),
                            ],
                        );
                        if cancelled(&out) {
                            if let Some(c) = self.clients.get_mut(addr) {
                                c.inv.put_back(from, stack);
                                c.inv_touched = true;
                            }
                            put_back = true;
                            continue;
                        }
                        // Jeu qui refuse les objets au sol : l'objet est perdu, comme avant
                        self.drop_stack(at, vel, stack, 40);
                    }
                }
            }
            if let (Some(_), Some(deal)) = (&outcome, &trade) {
                self.trade_done(deal);
                // Chaque échange conclu rapporte un peu d'expérience au joueur
                let xp = self.xp_between(3, 6);
                self.give_xp(addr, xp);
            }
            if let (Some(_), Some(made)) = (&outcome, &station) {
                self.station_done(addr, made);
                // (balise payée : ses effets sont choisis)
                if let Some((primary, secondary)) = request.actions.iter().find_map(|a| match a {
                    bedrock::StackAction::Beacon { primary, secondary } => {
                        Some((*primary, *secondary))
                    }
                    _ => None,
                }) {
                    self.beacon_paid(addr, primary, secondary);
                }
            }
            // Carte agrandie à l'établi : la nouvelle carte est enregistrée
            if let Some((old, fresh)) = self.zoom_offer.take() {
                if outcome.is_some() && craft.is_some() {
                    self.zoom_map(addr, old, fresh);
                }
            }
            if outcome.is_some() {
                self.store_block_view(addr);
                self.sync_block_viewers(addr);
                // L'objet en main a pu changer (pile déplacée dans la barre)
                self.show_held(addr);
                // Table d'enchantement : l'objet posé a pu changer
                self.refresh_enchant_options(addr);
            }
            let response = match &outcome {
                Some(changed) => bedrock::item_stack_response_in(request.id, Some(changed), bundle),
                None => bedrock::item_stack_response(request.id, None),
            };
            self.send(addr, bedrock::ID_ITEM_STACK_RESPONSE, &response);
            if put_back {
                self.send_inventory(addr);
                self.show_held(addr);
            }
            if bundle.is_some() {
                // (un sac neuf vient de recevoir son numéro : le jeu le reçoit avec lui)
                let fresh = bundle == Some(0);
                self.finish_bundle(addr, outcome.is_some());
                if fresh {
                    self.send_inventory(addr);
                    self.send_bundles(addr);
                }
            } else if outcome.is_some() && self.number_bundles(addr) {
                // (un sac neuf vient d'arriver, de l'inventaire créatif par exemple : le jeu
                // reçoit son numéro, sans quoi il ne laisse rien y mettre)
                self.send_inventory(addr);
            }
            if outcome.is_none() {
                // Refus : la souris est vidée des deux côtés (ce qu'elle tenait retourne dans le
                // sac). Sans cela le jeu pouvait garder à la souris un objet que le serveur
                // n'y voyait plus, et rester bloqué : chaque demande suivante était refusée.
                if let Some(c) = self.clients.get_mut(addr) {
                    let held = c.inv.cursor.slots[0];
                    if !held.is_empty() {
                        c.inv.cursor.slots[0] = inventory::ItemStack::EMPTY;
                        c.inv.add_kind(held, held.count as u32);
                        c.inv_touched = true;
                    }
                }
                if !self.refused_extras.contains(&bedrock::ID_INVENTORY_SLOT) {
                    self.send(addr, bedrock::ID_INVENTORY_SLOT, &bedrock::cursor_cleared());
                }
                // Refus : on renvoie l'état exact pour que le jeu et le serveur restent d'accord
                // (armure et seconde main comprises, même vides : sinon un objet que le jeu
                // croyait y avoir mis y reste affiché)
                self.send_inventory_with(addr, true);
                let view = self
                    .clients
                    .get(addr)
                    .filter(|c| {
                        c.inv.block_pos.is_some()
                            || c.inv.block_mob.is_some()
                            || c.inv.block_cart.is_some()
                            || c.inv.menu.is_some()
                    })
                    .map(|c| c.inv.block.slots.clone());
                if let Some(slots) = view {
                    self.send_block_content(addr, &slots);
                }
            }
        }
    }

    /// Point de départ et élan d'un objet lancé par un joueur : juste devant ses yeux, un peu
    /// plus bas, dans la direction du regard. Si ce point est dans un bloc (joueur collé à un
    /// mur), l'objet part de sa tête.
    fn throw_from(&self, addr: &SocketAddr) -> Option<((f32, f32, f32), (f32, f32, f32))> {
        let c = self.clients.get(addr)?;
        let (y, p) = (c.yaw.to_radians(), c.pitch.to_radians());
        let look = (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
        let ahead = (
            c.pos.0 + look.0 * 0.4,
            c.pos.1 - 0.3 + look.1 * 0.4,
            c.pos.2 + look.2 * 0.4,
        );
        let free = |q: (f32, f32, f32)| {
            matches!(
                self.cell(q.0.floor() as i32, q.1.floor() as i32, q.2.floor() as i32),
                item_physics::Cell::Empty
                    | item_physics::Cell::Water
                    | item_physics::Cell::Bubbles(_)
            )
        };
        let at = if free(ahead) {
            ahead
        } else {
            (c.pos.0, c.pos.1 - 0.3, c.pos.2)
        };
        if self.cfg.debug {
            debug!("[objets] lancer : yeux {:.2} {:.2} {:.2}, regard {:.0}° / {:.0}°, départ {:.2} {:.2} {:.2}", c.pos.0, c.pos.1, c.pos.2, c.yaw, c.pitch, at.0, at.1, at.2);
        }
        Some((at, item_physics::throw_velocity(c.yaw, c.pitch)))
    }

    /// Touche « lâcher » (Q) : l'objet doit être dans la case indiquée (ou en main), en
    /// quantité suffisante ; sinon le joueur retrouve l'inventaire exact du serveur.
    fn on_key_drop(&mut self, addr: &SocketAddr, d: bedrock::WorldDrop) {
        // (un objet jeté : un bruit pour les wardens)
        self.vibrate(addr, 35);
        let debug = self.cfg.debug;
        let taken = match self.clients.get_mut(addr) {
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator() => {
                // Q jette l'objet en main : la case tenue d'abord, puis celle lue dans le paquet
                // (sa place exacte dans le paquet n'est pas certaine), puis toute case qui porte
                // cet objet en quantité suffisante
                let fits = |s: usize| {
                    c.inv
                        .get((Target::Player, s))
                        .map(|st| {
                            !st.is_empty()
                                && st.id == d.id
                                && d.count >= 1
                                && d.count <= st.count as u16
                        })
                        .unwrap_or(false)
                };
                let held = c.inv.selected as usize;
                let slot = [Some(held), d.slot]
                    .into_iter()
                    .flatten()
                    .find(|s| fits(*s))
                    .or_else(|| (0..36).find(|s| fits(*s)))
                    .unwrap_or(held);
                if debug {
                    debug!("[objets] Q : objet n°{} ×{}, case lue {:?}, case tenue {}, case retenue {}", d.id, d.count, d.slot, held, slot);
                }
                match c.inv.get((Target::Player, slot)) {
                    Some(stack)
                        if !stack.is_empty()
                            && stack.id == d.id
                            && d.count >= 1
                            && d.count as u8 <= stack.count
                            && d.count <= 255 =>
                    {
                        let ok = c
                            .inv
                            .apply(inventory::Action::Remove {
                                count: d.count as u8,
                                from: (Target::Player, slot),
                            })
                            .is_some();
                        if ok {
                            c.inv_touched = true;
                        }
                        // (la pile jetée garde sa variante et son usure)
                        ok.then_some((
                            inventory::ItemStack {
                                count: d.count as u8,
                                net_id: 0,
                                ..stack
                            },
                            slot,
                        ))
                    }
                    _ => None,
                }
            }
            _ => return,
        };
        let Some((thrown, thrown_from)) = taken else {
            self.send_inventory(addr);
            return;
        };
        // Le jeu a déjà retiré l'objet de son côté ; on renvoie l'état du serveur (même
        // contenu, identifiants de piles à jour)
        self.send_inventory(addr);
        self.show_held(addr);
        let out = self.fire(
            "PlayerDropItemEvent",
            vec![
                ("player", self.name_json(addr)),
                ("item", self.stack_json(&thrown, d.count as u8)),
            ],
        );
        if cancelled(&out) {
            // (l'objet revient dans la case d'où il a été jeté, pas dans la première libre)
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.put_back((Target::Player, thrown_from), thrown);
                c.inv_touched = true;
            }
            self.send_inventory(addr);
            return;
        }
        let at = self.throw_from(addr);
        if let Some((at, vel)) = at {
            self.drop_stack(at, vel, thrown, 40);
        }
    }

    /// Étoile ou fusée de feu d'artifice composée à l'établi (une à la fois).
    fn firework_craft(
        &self,
        c: &Client,
        output: &str,
        request: &bedrock::StackRequest,
    ) -> Option<crate::data::Craft> {
        use crate::item::firework;
        let data = self.data.as_ref()?;
        if Self::craft_times(request) != 1 {
            return None;
        }
        let filled: Vec<(usize, inventory::ItemStack, String)> = (28..41)
            .filter_map(|i| {
                let s = c
                    .inv
                    .craft
                    .slots
                    .get(i)
                    .copied()
                    .filter(|s| !s.is_empty())?;
                let name = data
                    .item_by_id(s.id)?
                    .name
                    .trim_start_matches("minecraft:")
                    .to_string();
                Some((i, s, name))
            })
            .collect();
        let star_of = |s: &inventory::ItemStack| {
            crate::item::label::star(s.label).unwrap_or_else(|| firework::plain_star(s.meta))
        };
        let stars: Vec<&(usize, inventory::ItemStack, String)> =
            filled.iter().filter(|f| f.2 == "firework_star").collect();
        let (label, meta, count) = if output == "minecraft:firework_star" {
            if request.created_count != 1 {
                return None;
            }
            let others: Vec<&str> = filled
                .iter()
                .filter(|f| f.2 != "firework_star")
                .map(|f| f.2.as_str())
                .collect();
            let star = match stars.as_slice() {
                // une étoile et des teintures : les couleurs de fondu
                [one] => firework::fade_star(&star_of(&one.1), &others)?,
                [] => firework::compose_star(&others)?,
                _ => return None,
            };
            let meta = star.colors.first().copied().unwrap_or(0) as u16;
            let model = stars.first().map(|s| s.1.label).unwrap_or(0);
            (crate::item::label::with_star(model, &star), meta, 1)
        } else {
            if request.created_count != 3 {
                return None;
            }
            let paper = filled.iter().filter(|f| f.2 == "paper").count();
            let gunpowder = filled.iter().filter(|f| f.2 == "gunpowder").count();
            if paper + gunpowder + stars.len() != filled.len() {
                return None;
            }
            let rocket = firework::compose_rocket(
                paper,
                gunpowder,
                stars.iter().map(|s| star_of(&s.1)).collect(),
            )?;
            // (la fusée simple reste sans étiquette : elle s'empile avec celles du menu créatif)
            let label = if rocket == firework::Rocket::default() {
                0
            } else {
                crate::item::label::with_rocket(0, &rocket)
            };
            (label, 0, 3)
        };
        let result = inventory::ItemStack {
            id: data.item(output)?.id,
            count,
            net_id: 0,
            meta,
            damage: 0,
            ench: Default::default(),
            label,
        };
        Some(crate::data::Craft {
            times: 1,
            consumed: filled.iter().map(|f| (f.0, 1)).collect(),
            result: Some(result),
        })
    }

    /// Applique une demande sur une copie de l'inventaire ; rien n'est gardé si une action échoue.
    /// Recette correspondant à la grille de fabrication du joueur et au résultat annoncé.
    fn check_craft(
        &self,
        addr: &SocketAddr,
        request: &bedrock::StackRequest,
    ) -> Option<crate::data::Craft> {
        let data = self.data.as_ref()?;
        let output = request.created.as_deref()?;
        let c = self.clients.get(addr)?;
        let mut grid: [Option<(String, u8)>; 13] = Default::default();
        for (i, cell) in grid.iter_mut().enumerate() {
            let stack = c
                .inv
                .craft
                .slots
                .get(28 + i)
                .copied()
                .unwrap_or(inventory::ItemStack::EMPTY);
            if !stack.is_empty() {
                *cell = Some((data.item_by_id(stack.id)?.name.clone(), stack.count));
            }
        }
        // Bouclier + bannière : le bouclier prend la couleur et les motifs de la bannière. Ce
        // n'est pas une recette de la liste : le serveur compose lui-même le résultat.
        if output == "minecraft:shield" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            if let [a, b] = filled.as_slice() {
                let (shield, banner) = if crate::item::banner::is_shield(a.1.id) {
                    (a, b)
                } else {
                    (b, a)
                };
                if crate::item::banner::is_shield(shield.1.id)
                    && crate::item::banner::is_banner(banner.1.id)
                    && request.created_count == 1
                    && Self::craft_times(request) == 1
                {
                    // (déjà décoré : refusé, comme dans le jeu)
                    if crate::item::banner::shield_base(shield.1.meta).is_some() {
                        return None;
                    }
                    // Ses enchantements passent dans sa variante, ses motifs prennent son nombre
                    let meta =
                        crate::item::banner::shield_meta((banner.1.meta & 15) as u8, shield.1.ench);
                    let patterns = crate::item::Ench(crate::item::banner::pack(
                        &crate::item::banner::unpack(banner.1.ench.0),
                    ));
                    let result = inventory::ItemStack {
                        count: 1,
                        net_id: 0,
                        meta,
                        ench: patterns,
                        ..shield.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: vec![(shield.0, 1), (banner.0, 1)],
                        result: Some(result),
                    });
                }
            }
        }
        // Copie d'une bannière : une bannière à motifs et une vierge de la même couleur donnent
        // deux bannières à motifs. Les deux sont consommées (relevé du jeu 1.26.65 : il annonce
        // deux bannières créées et retire un objet de chacune des deux cases).
        if output == "minecraft:banner" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            if let [a, b] = filled.as_slice() {
                let banners = crate::item::banner::is_banner(a.1.id)
                    && crate::item::banner::is_banner(b.1.id)
                    && a.1.meta == b.1.meta;
                let (model, blank) = if a.1.ench.is_empty() { (b, a) } else { (a, b) };
                if banners
                    && !model.1.ench.is_empty()
                    && blank.1.ench.is_empty()
                    && request.created_count == 2
                    && Self::craft_times(request) == 1
                {
                    let result = inventory::ItemStack {
                        count: 2,
                        net_id: 0,
                        ..model.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: vec![(model.0, 1), (blank.0, 1)],
                        result: Some(result),
                    });
                }
            }
        }
        // Feux d'artifice : l'étoile et la fusée prennent ce que porte la grille (couleurs,
        // forme, étoiles, durée de vol). Le serveur compose lui-même le résultat.
        if output == "minecraft:firework_star" || output == "minecraft:firework_rocket" {
            if let Some(craft) = self.firework_craft(c, output, request) {
                return Some(craft);
            }
        }
        // Flèches à potion : huit flèches autour d'une potion persistante donnent huit
        // flèches de la variante de la potion plus un (recette spéciale du jeu, hors liste)
        if output == "minecraft:arrow" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let arrow = data.item("minecraft:arrow").map(|i| i.id);
            let lingering = data.item("minecraft:lingering_potion").map(|i| i.id);
            let potions: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == lingering)
                .collect();
            let arrows = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == arrow && s.meta == 0)
                .count();
            if filled.len() == 9
                && potions.len() == 1
                && arrows == 8
                && request.created_count == 8
                && Self::craft_times(request) == 1
            {
                let meta = potions[0].1.meta + 1;
                let result = inventory::ItemStack {
                    id: arrow?,
                    count: 8,
                    net_id: 0,
                    meta,
                    damage: 0,
                    ench: Default::default(),
                    label: 0,
                };
                return Some(crate::data::Craft {
                    times: 1,
                    consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                    result: Some(result),
                });
            }
        }
        // Armure de cuir teinte : une pièce et des teintures (recette spéciale du jeu, hors
        // liste). Couleur mélangée comme le fait le jeu.
        if crate::item::dye::leather(output.trim_start_matches("minecraft:")) {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let name = |s: &inventory::ItemStack| {
                data.item_by_id(s.id)
                    .map(|i| i.name.trim_start_matches("minecraft:").to_string())
                    .unwrap_or_default()
            };
            let pieces: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| crate::item::dye::leather(&name(s)))
                .collect();
            let dyes: Vec<u32> = filled
                .iter()
                .filter_map(|(_, s)| crate::item::dye::rgb(&name(s)))
                .collect();
            if pieces.len() == 1
                && !dyes.is_empty()
                && dyes.len() + 1 == filled.len()
                && request.created_count == 1
                && Self::craft_times(request) == 1
                && name(&pieces[0].1) == output.trim_start_matches("minecraft:")
            {
                let piece = pieces[0].1;
                let rgb = crate::item::dye::mix(crate::item::label::color(piece.label), &dyes);
                let result = inventory::ItemStack {
                    count: 1,
                    net_id: 0,
                    label: crate::item::label::with_color(piece.label, rgb),
                    ..piece
                };
                return Some(crate::data::Craft {
                    times: 1,
                    consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                    result: Some(result),
                });
            }
        }
        // Copie d'un livre écrit : le livre et des livres et plumes donnent autant de copies.
        // L'original reste dans la grille ; la copie d'une copie ne se copie plus (recette
        // spéciale du jeu, hors liste)
        if output == "minecraft:written_book" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let writable = data.item("minecraft:writable_book").map(|i| i.id);
            let written = data.item("minecraft:written_book").map(|i| i.id);
            let originals: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == written)
                .collect();
            let blanks: Vec<usize> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == writable)
                .map(|(i, _)| *i)
                .collect();
            if let [original] = originals.as_slice() {
                let book = crate::item::label::book(original.1.label)
                    .filter(|b| b.signed && b.generation < 2);
                if let Some(mut book) = book {
                    let copies = blanks.len() as u16;
                    if copies > 0
                        && blanks.len() + 1 == filled.len()
                        && request.created_count == copies
                        && Self::craft_times(request) == 1
                    {
                        book.generation += 1;
                        let label = crate::item::label::with_book(original.1.label, &book);
                        let result = inventory::ItemStack {
                            count: copies as u8,
                            net_id: 0,
                            label,
                            ..original.1
                        };
                        return Some(crate::data::Craft {
                            times: 1,
                            consumed: blanks.iter().map(|i| (*i, 1)).collect(),
                            result: Some(result),
                        });
                    }
                }
            }
        }
        // Copie d'une carte : une carte remplie et des cartes vierges donnent autant de cartes
        // de plus, qui montrent la même chose (recette spéciale du jeu, hors liste)
        if output == "minecraft:filled_map" {
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let map = data.item("minecraft:filled_map").map(|i| i.id);
            let empty = data.item("minecraft:empty_map").map(|i| i.id);
            let models: Vec<&(usize, inventory::ItemStack)> = filled
                .iter()
                .filter(|(_, s)| Some(s.id) == map && crate::item::label::map(s.label).is_some())
                .collect();
            let blanks = filled.iter().filter(|(_, s)| Some(s.id) == empty).count();
            if let [model] = models.as_slice() {
                let total = blanks as u16 + 1;
                if blanks > 0
                    && blanks + 1 == filled.len()
                    && request.created_count == total
                    && Self::craft_times(request) == 1
                {
                    let result = inventory::ItemStack {
                        count: total as u8,
                        net_id: 0,
                        ..model.1
                    };
                    return Some(crate::data::Craft {
                        times: 1,
                        consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                        result: Some(result),
                    });
                }
            }
        }
        // Agrandir une carte : une carte remplie au centre, huit papiers autour (échelle
        // suivante, jusqu'à 1:16 ; pas une carte verrouillée)
        if output == "minecraft:filled_map" {
            let map = data.item("minecraft:filled_map").map(|i| i.id);
            let paper = data.item("minecraft:paper").map(|i| i.id);
            let filled: Vec<(usize, inventory::ItemStack)> = (28..41)
                .filter_map(|i| {
                    c.inv
                        .craft
                        .slots
                        .get(i)
                        .copied()
                        .filter(|s| !s.is_empty())
                        .map(|s| (i, s))
                })
                .collect();
            let models: Vec<&(usize, inventory::ItemStack)> =
                filled.iter().filter(|(_, s)| Some(s.id) == map).collect();
            let papers = filled.iter().filter(|(_, s)| Some(s.id) == paper).count();
            if let [model] = models.as_slice() {
                let old = crate::item::label::map(model.1.label);
                let info = old.and_then(|o| self.maps.get(&o).copied());
                if let (Some(old), Some(info)) = (old, info) {
                    if papers == 8
                        && filled.len() == 9
                        && info.scale < 4
                        && !self.map_locked.contains_key(&old)
                        && request.created_count == 1
                        && Self::craft_times(request) == 1
                    {
                        let fresh = self.maps.keys().max().copied().unwrap_or(0) + 1;
                        self.zoom_offer.set(Some((old, fresh)));
                        let result = inventory::ItemStack {
                            count: 1,
                            net_id: 0,
                            label: crate::item::label::with_map(model.1.label, fresh),
                            ..model.1
                        };
                        return Some(crate::data::Craft {
                            times: 1,
                            consumed: filled.iter().map(|(i, _)| (*i, 1)).collect(),
                            result: Some(result),
                        });
                    }
                }
            }
        }
        // Le jeu annonce la quantité d'une fabrication, et le nombre de fabrications à part.
        // Règle doLimitedCrafting : en survie, seulement les recettes que le joueur a débloquées
        let count = request
            .created_count
            .saturating_mul(Self::craft_times(request));
        if self.limited_crafting(c) {
            let known = c.data.as_ref().map(|d| &d.recipes);
            let locked = |id: &str| data.recipes.unlocks.iter().any(|(r, _)| r == id);
            return data.recipes.check_allowed(&grid, output, count, &|id| {
                !locked(id)
                    || known
                        .map(|k| k.binary_search_by(|r| r.as_str().cmp(id)).is_ok())
                        .unwrap_or(false)
            });
        }
        data.recipes.check(&grid, output, count)
    }

    /// Nombre de fabrications d'affilée demandées (fabriquer tout d'un coup), 1 au moins.
    fn craft_times(request: &bedrock::StackRequest) -> u16 {
        request
            .actions
            .iter()
            .find_map(|a| match a {
                bedrock::StackAction::CraftRecipe { times, .. } => Some((*times).max(1) as u16),
                _ => None,
            })
            .unwrap_or(1)
    }

    /// Applique une demande d'inventaire sur une copie ; le joueur n'est modifié que si
    /// tout est valide.
    fn run_stack_request(
        inv: &mut PlayerWindows,
        request: &bedrock::StackRequest,
        created: Option<i16>,
        craft: Option<&crate::data::Craft>,
        trade: Option<&mobs::TradeDeal>,
        station: Option<&stations::StationCraft>,
        dropped: &mut Vec<(inventory::ItemStack, (Target, usize))>,
        bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    ) -> Option<Vec<(u8, u8, u8, i32, u16, u32)>> {
        // Une seule fabrication (recette, échange, atelier, balise) par demande : le jeu n'en
        // envoie jamais plus (« tout fabriquer » passe par `times`), et la grille n'est
        // vérifiée qu'une fois à la fin ; deux actions recréeraient le résultat pour un seul prix
        let crafts = request
            .actions
            .iter()
            .filter(|a| {
                matches!(
                    a,
                    bedrock::StackAction::CraftRecipe { .. } | bedrock::StackAction::Beacon { .. }
                )
            })
            .count();
        if crafts > 1 {
            return None;
        }
        let mut work = inv.clone();
        let mut thrown: Vec<(inventory::ItemStack, (Target, usize))> = Vec::new();
        let mut touched: Vec<(Target, usize)> = Vec::new();
        // Coffre d'une monture : le jeu compte ses cases à partir de 1 (la case 0 est la selle
        // ou le tapis, tenue à part) ; dans l'inventaire de la monture, le coffre commence
        // après les deux cases d'équipement
        let mount = work.block_mob.is_some();
        let carpet = mount && work.block_mob_carpet;
        let at = |r: &bedrock::SlotRef| match (mount, r.container) {
            (true, 7) if r.slot >= 1 => inventory::resolve(7, r.slot + 1),
            // Lama : son tapis, que le jeu désigne par la case d'équipement 0 (ou la case 0
            // de la liste du coffre)
            (true, 7) | (true, 27) if carpet => Some((Target::Block, 1)),
            (true, 7) => Some((Target::Block, 0)),
            _ => inventory::resolve(r.container, r.slot),
        };
        for action in &request.actions {
            let step = match action {
                bedrock::StackAction::Take { count, from, to }
                | bedrock::StackAction::Place { count, from, to } => inventory::Action::Move {
                    count: *count,
                    from: at(from)?,
                    to: at(to)?,
                },
                bedrock::StackAction::Swap { a, b } => inventory::Action::Swap {
                    a: at(a)?,
                    b: at(b)?,
                },
                // Objets jetés : ils tomberont au sol devant le joueur
                bedrock::StackAction::Drop { count, from } => {
                    let slot = at(from)?;
                    let stack = work.get(slot)?;
                    if !stack.is_empty() {
                        thrown.push((
                            inventory::ItemStack {
                                count: (*count).min(stack.count),
                                ..stack
                            },
                            slot,
                        ));
                    }
                    inventory::Action::Remove {
                        count: *count,
                        from: slot,
                    }
                }
                bedrock::StackAction::Destroy { count, from } => inventory::Action::Remove {
                    count: *count,
                    from: at(from)?,
                },
                bedrock::StackAction::CraftCreative { .. } => {
                    // (avec sa variante : la couleur d'un lit pris au menu créatif)
                    work.create_kind(created?, request.created_meta, inventory::MAX_STACK);
                    // (… et ses enchantements : un livre enchanté du menu créatif)
                    if request.created_ench != 0 {
                        work.enchant_created(crate::item::Ench(request.created_ench));
                    }
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } if trade.is_some() => {
                    // Échange : ce que donne le villageois, pour tous les échanges d'affilée
                    work.create(created?, trade?.sell.1);
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } if station.is_some() => {
                    // Atelier : l'objet que le serveur a calculé, pas celui que le jeu annonce
                    work.create_stack(station?.result);
                    continue;
                }
                bedrock::StackAction::CraftRecipe { .. } => {
                    // Vérifiée avant (`check_craft`) : sans recette correspondante, refus
                    // (un bouclier décoré : l'objet que le serveur a composé)
                    if let Some(stack) = craft?.result {
                        work.create_stack(stack);
                        continue;
                    }
                    let total = (request.created_count as u32 * Self::craft_times(request) as u32)
                        .clamp(1, 255) as u8;
                    work.create(created?, total);
                    continue;
                }
                bedrock::StackAction::Results | bedrock::StackAction::Beacon { .. } => continue,
                bedrock::StackAction::Unsupported(_) => return None,
            };
            for slot in work.apply(step)? {
                if !touched.contains(&slot) {
                    touched.push(slot);
                }
            }
        }
        // Après une fabrication, chaque case de la grille doit avoir perdu exactement ce que la
        // recette consomme : ni plus (objets détruits pour rien), ni moins (fabrication gratuite)
        if let Some(craft) = craft {
            for slot in 28..=40usize {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let lose = craft
                    .consumed
                    .iter()
                    .find(|(s, _)| *s == slot)
                    .map(|(_, n)| *n)
                    .unwrap_or(0);
                let expected = before.count.saturating_sub(lose);
                if after.count != expected || (expected > 0 && after.id != before.id) {
                    return None;
                }
            }
        }
        // Après le travail d'un atelier, chacune de ses cases doit avoir perdu ce qu'il consomme
        // (ou porter le résultat, quand le jeu le repose à la place de l'objet consommé)
        if let Some(made) = station {
            for slot in stations::STATION_SLOTS {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (min, max) = made
                    .consumed
                    .iter()
                    .find(|c| c.0 == slot)
                    .map(|c| (c.1, c.2))
                    .unwrap_or((0, 0));
                let lost = before.count.checked_sub(after.count);
                let plain = matches!(lost, Some(l) if l >= min && l <= max)
                    && (after.count == 0 || after.id == before.id);
                let holds_result = max > 0
                    && before.count <= max
                    && after.count == made.result.count
                    && after.id == made.result.id
                    && after.ench == made.result.ench;
                if !plain && !holds_result {
                    return None;
                }
            }
        }
        // Après un échange, les deux cases du villageois doivent avoir perdu exactement le prix
        if let Some(deal) = trade {
            for (slot, price) in [(4usize, Some(deal.a)), (5, deal.b)] {
                let before = inv
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let after = work
                    .craft
                    .slots
                    .get(slot)
                    .copied()
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (id, lose) = price.unwrap_or((before.id, 0));
                if before.count < lose
                    || (lose > 0 && before.id != id)
                    || after.count != before.count - lose
                    || (after.count > 0 && after.id != before.id)
                {
                    return None;
                }
            }
        }
        // Un sac ne porte que 64 parts (un sac dedans pèse 4 parts plus son contenu)
        if work
            .bundle_id
            .is_some_and(|id| !bundles::bundle_fits(&work.bundle.slots, bags, id))
        {
            return None;
        }
        work.clear_created();
        let changed = touched
            .iter()
            .filter(|(target, _)| *target != Target::Created)
            .map(|(target, slot)| {
                let stack = work
                    .get((*target, *slot))
                    .unwrap_or(inventory::ItemStack::EMPTY);
                let (name, shown) = match (*target, work.block_is_furnace) {
                    // alambic : ingrédient, trois flacons, poudre de blaze
                    (Target::Block, false) if work.block_is_crafter => (62, *slot),
                    (Target::Block, false) if work.block_is_brewing => {
                        ([9u8, 10, 10, 10, 11][(*slot).min(4)], *slot)
                    }
                    // four : ingrédient, combustible, résultat
                    (Target::Block, true) => ([25u8, 24, 26][(*slot).min(2)], *slot),
                    // monture : selle et armure (ou tapis), puis le coffre, compté à partir de 1
                    (Target::Block, false)
                        if work.block_mob.is_some() && work.block_mob_carpet && *slot < 2 =>
                    {
                        (27, 0)
                    }
                    (Target::Block, false) if work.block_mob.is_some() && *slot < 2 => (27, *slot),
                    (Target::Block, false) if work.block_mob.is_some() => (7, *slot - 1),
                    // Seconde main : le jeu la désigne par la case 1 de son conteneur (relevé
                    // du jeu 1.26.65). Répondre « case 0 » lui faisait annuler le dépôt.
                    (Target::Offhand, _) => (inventory::protocol_name(*target, *slot), 1),
                    _ => (inventory::protocol_name(*target, *slot), *slot),
                };
                (
                    name,
                    shown as u8,
                    stack.count,
                    stack.net_id,
                    stack.damage,
                    stack.label,
                )
            })
            .collect();
        *inv = work;
        dropped.extend(thrown);
        Some(changed)
    }

    /// Le joueur pose le bloc qu'il tient en main.
    /// Règles du bloc désigné par son identifiant réseau.
    fn block_at_state(&self, state: u32) -> Option<&dyn Block> {
        let name = self.data.as_ref()?.block_name(state)?;
        self.blocks.as_ref()?.get(name)
    }

    /// Un joueur clique sur un bloc. Renvoie vrai si le bloc réagit au clic : dans ce cas,
    /// l'objet tenu en main n'est pas posé.
    fn on_interact(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let state = self.world.get(pos.0, pos.1, pos.2);
        // Objet tenu désactivé (disabled.txt) : il ne sert à rien sur ce bloc (briquet, seau,
        // œuf d'apparition, houe…), mais le bloc s'ouvre ou s'actionne comme avec une main vide.
        // Sans cela, seul le clic dans le vide et la pose de blocs respectaient la liste.
        let item_off = self.held_is_disabled(addr);
        if !item_off && self.item_on_block(addr, pos, state) {
            return true;
        }
        // Accroupi avec un objet en main : le bloc cliqué n'est pas utilisé (ni ouvert, ni
        // actionné), l'objet est posé contre lui, comme dans le jeu
        if self
            .clients
            .get(addr)
            .map(|c| c.sneaking && !c.inv.held().is_empty())
            .unwrap_or(false)
        {
            // (une pièce d'armure ne se pose pas : elle s'enfile)
            return !item_off && self.equip_held(addr);
        }
        self.block_reacts(addr, pos, state, item_off)
    }

    /// L'objet tenu agit sur le bloc cliqué (briquet, seau, houe, œuf…). Vrai s'il a servi.
    fn item_on_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32), state: u32) -> bool {
        // Barrière : on y attache les animaux qu'on tient en laisse
        if self.is_fence(state) && self.tie_to_fence(addr, pos) {
            return true;
        }
        // Aventure : les objets qui changent un bloc (feu, poudre d'os, œil de l'Ender) n'y
        // servent pas, comme dans le jeu. Sans cela, un joueur d'un salon ou d'une arène en
        // aventure allumait des feux et des TNT, faisait pousser des arbres.
        let builder = self.clients.get(addr).is_some_and(|c| c.mode.can_build());
        if self.place_end_crystal(addr, pos) || self.use_spawn_egg(addr, pos) {
            return true;
        }
        // Briquet, boule de feu : un feu prend, la TNT s'amorce
        // (bougies et feux de camp éteints s'allument au briquet, au lieu d'un feu à côté)
        if builder && (self.light_block(addr, pos) || self.use_lighter(addr, pos)) {
            return true;
        }
        // Œil de l'Ender sur un cadre de portail de l'End
        if builder && self.use_ender_eye(addr, pos) {
            return true;
        }
        // Buisson à baies mûres : la cueillette
        if self.pick_berries(addr, pos) {
            return true;
        }
        // Ruche pleine : rayons de miel (cisailles) ou fiole de miel (flacon)
        if self.harvest_hive(addr, pos) {
            return true;
        }
        // Panneau : on en réécrit le texte
        if self.click_sign(addr, pos) {
            return true;
        }
        // Bateau en main : il est posé
        if self.place_boat(addr, pos) {
            return true;
        }
        // Wagonnet en main, sur un rail : il y est posé
        if self.place_cart(addr, pos) {
            return true;
        }
        // Poudre d'os : la culture, la pousse ou l'herbe grandit
        if builder && self.use_bone_meal(addr, pos) {
            return true;
        }
        // Houe : la terre est labourée
        if self.till(addr, pos) {
            return true;
        }
        // Hache, pelle, rayon de miel : bûche écorcée, cuivre gratté ou ciré, chemin
        self.tool_on_block(addr, pos)
    }

    /// Le bloc cliqué réagit (lit, cloche, coffre, porte…). `item_off` : l'objet tenu est
    /// désactivé, il ne s'enfile pas.
    fn block_reacts(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
        item_off: bool,
    ) -> bool {
        // Lit : point de réapparition, et sommeil la nuit
        if self.data.as_ref().and_then(|d| d.block_name(state)) == Some("minecraft:bed") {
            self.use_bed(addr, pos);
            return true;
        }
        // Cloche : elle sonne
        if self.data.as_ref().and_then(|d| d.block_name(state)) == Some("minecraft:bell") {
            self.ring_bell(addr, pos);
            return true;
        }
        // Chaudron, composteur, juke-box, pot de fleurs, gâteau, feu de camp, bloc musical,
        // ancre de réapparition
        // (ils se servent souvent de l'objet tenu : seau, disque, aliment… sauf s'il est désactivé)
        if !item_off && self.use_special_block(addr, pos) {
            return true;
        }
        let (name, action, kind) = match self.block_at_state(state) {
            Some(b) if b.interaction() != Interaction::None => {
                (b.short_name().to_string(), b.interaction(), b.tile())
            }
            // Clic droit en visant un bloc ordinaire, une pièce d'armure en main : elle s'enfile.
            // (Le jeu le fait de son côté ; le serveur ne le faisait que pour un clic dans le
            // vide, d'où une armure visible mais qui ne protégeait pas.)
            _ => return !item_off && self.equip_held(addr),
        };
        // Coffre marqué par un plugin (`monde:setLootTable`) : il tire sa table
        if self.loot_chests.contains_key(&pos) {
            self.fill_marked_chest(pos);
        }
        // Un bloc posé avant cette version n'a pas encore ses données : on les crée au premier clic
        if let Some(kind) = kind {
            if self.world.tiles.get(pos).is_none() {
                if let Some(mut new) = tile::create(kind) {
                    // Coffre d'un village, d'un temple ou d'une mine : son butin, tiré une fois
                    if let Some(loot) = self.world.structure_chest(pos) {
                        self.fill_loot(new.as_mut(), loot, pos);
                    }
                    self.world.tiles.insert(pos, new);
                }
            }
        }
        match action {
            Interaction::Open(container) => self.open_container(addr, pos, container, &name),
            Interaction::Toggle => self.toggle_block(addr, pos),
            other => {
                if self.cfg.debug {
                    debug!(
                        "{} : clic sur {} en {} {} {} — {:?} (pas encore géré)",
                        addr, name, pos.0, pos.1, pos.2, other
                    );
                }
            }
        }
        true
    }

    /// Remplit un coffre de structure avec son butin (le même pour une graine et une place
    /// données). Les objets inconnus de cette version du jeu sont ignorés.
    fn fill_loot(
        &mut self,
        tile: &mut dyn tile::Tile,
        loot: crate::world::structures::Loot,
        pos: (i32, i32, i32),
    ) {
        let seed = self.world.generator().seed;
        let mut items: Vec<(usize, crate::item::ItemStack)> = self
            .loot_lines(loot, seed, pos)
            .into_iter()
            .filter_map(|(slot, name, count, meta)| {
                Some((
                    slot,
                    crate::item::ItemStack {
                        meta,
                        ..crate::item::ItemStack::new(self.item_id(&name)?, count, 0)
                    },
                ))
            })
            .collect();
        // Les plugins voient le butin avant qu'il soit rangé : ils peuvent le changer, ou
        // laisser le coffre vide (LootGenerateEvent annulé)
        if self.plugins.listens("LootGenerateEvent") {
            items = self.loot_event(loot, pos, items);
        }
        if let Some(inv) = tile.inventory_mut() {
            let size = inv.slots().len();
            for (slot, stack) in items {
                if slot >= size || stack.is_empty() {
                    continue;
                }
                self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
                    1_000_000_000
                } else {
                    self.tile_net_id + 1
                };
                inv.set_item(
                    slot,
                    crate::item::ItemStack {
                        net_id: self.tile_net_id,
                        ..stack
                    },
                );
            }
        }
        if self.cfg.debug {
            debug!(
                "Coffre de structure ({:?}) ouvert pour la première fois en {} {} {}",
                loot, pos.0, pos.1, pos.2
            );
        }
    }

    /// Ouvre chez le joueur l'écran d'un bloc : coffre, tonneau, four, établi…
    fn open_container(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        container: crate::block::ContainerType,
        name: &str,
    ) {
        // (un coffre qu'on ouvre : un bruit pour les wardens)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        use crate::block::ContainerType as C;
        // Type d'écran du jeu ; None : écran pas encore géré par le serveur
        let (screen, furnace) = match container {
            C::Chest | C::Barrel | C::ShulkerBox | C::EnderChest => (Some(0u8), false),
            C::CraftingTable => (Some(1), false),
            C::Furnace => (Some(2), true),
            C::BlastFurnace => (Some(27), true),
            C::Smoker => (Some(28), true),
            C::Dispenser => (Some(6), false),
            C::Dropper => (Some(7), false),
            C::Hopper => (Some(8), false),
            C::EnchantingTable => (Some(3), false),
            C::BrewingStand => (Some(4), false),
            C::Stonecutter => (Some(29), false),
            C::SmithingTable => (Some(33), false),
            C::Anvil => (Some(5), false),
            C::Grindstone => (Some(26), false),
            C::Loom => (Some(24), false),
            C::Beacon => (Some(13), false),
            C::Crafter => (Some(36), false),
            C::CartographyTable => (Some(30), false),
            _ => (None, false),
        };
        // Ateliers sans inventaire propre : leurs cases sont celles de l'écran du joueur
        let station = matches!(
            container,
            C::EnchantingTable
                | C::Stonecutter
                | C::SmithingTable
                | C::Anvil
                | C::Grindstone
                | C::Loom
                | C::Beacon
                | C::CartographyTable
        );
        let screen = match screen {
            Some(s) => s,
            None => {
                if self.cfg.debug {
                    debug!(
                        "{} : clic sur {} — cet écran n'est pas encore géré",
                        addr, name
                    );
                }
                return;
            }
        };
        // Un clic sur un bloc alors qu'un écran serait ouvert : le jeu ne le montre pas
        self.forget_stale_screen(addr);
        match self.clients.get(addr) {
            // Le jeu répète le clic tant que le bouton est tenu : un seul écran à la fois
            Some(c) if c.stage == Stage::InGame && c.inv.open_window == 0 => {}
            _ => return,
        }
        // Les plugins peuvent refuser l'ouverture (coffre protégé…)
        if self.plugins.listens("InventoryOpenEvent") {
            let state = self.world.get(pos.0, pos.1, pos.2);
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(state, pos)),
                ("inventoryType", Json::Str(format!("{:?}", container))),
                ("world", Json::Str(self.realm.clone())),
            ];
            if cancelled(&self.fire("InventoryOpenEvent", fields)) {
                return;
            }
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.plugin_open = Some((pos, format!("{:?}", container)));
        }
        // Coffre de l'Ender : l'inventaire du joueur lui-même, quel que soit le coffre ; chacun
        // ouvre le sien, à plusieurs en même temps
        if container == C::EnderChest {
            self.open_ender_chest(addr, pos);
            return;
        }
        // Un seul joueur à la fois dans un même bloc, pour que personne ne voie un contenu périmé
        let has_inventory = container != C::CraftingTable && !station;
        // (deux coffres voisins arrivés sans être posés à la main s'unissent à la première ouverture)
        if has_inventory {
            self.pair_chest_at(pos);
        }
        // (un coffre double s'ouvre toujours par sa première moitié, quelle que soit celle cliquée)
        let halves = if has_inventory {
            self.halves(pos)
        } else {
            vec![pos]
        };
        let pos = halves[0];
        // Plusieurs joueurs peuvent regarder le même bloc, comme dans le jeu : chacun voit
        // aussitôt ce que l'autre y change (voir `sync_block_viewers`)
        let shared = has_inventory && self.clients.values().any(|c| c.inv.block_pos == Some(pos));
        let mut slots: Vec<inventory::ItemStack> = Vec::new();
        if has_inventory {
            // Numéros de pile propres au serveur : aucun risque de doublon avec ceux du joueur
            let next = &mut self.tile_net_id;
            for half in &halves {
                match self
                    .world
                    .tiles
                    .get_mut(*half)
                    .and_then(|t| t.inventory_mut())
                {
                    Some(inv) => {
                        for i in 0..inv.slots().len() {
                            let mut s = inv.slots()[i];
                            // (déjà regardé par un autre : les piles gardent le numéro qu'il connaît)
                            if !s.is_empty() && (!shared || s.net_id == 0) {
                                *next = if *next >= i32::MAX - 1 {
                                    1_000_000_000
                                } else {
                                    *next + 1
                                };
                                s.net_id = *next;
                                inv.set_item(i, s);
                            }
                            slots.push(s);
                        }
                    }
                    None => return,
                }
            }
        }
        const WINDOW: u8 = 2;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = WINDOW;
            c.inv.block_is_furnace = furnace;
            c.inv.block_is_brewing = container == C::BrewingStand;
            c.inv.block_is_crafter = container == C::Crafter;
            c.station = station.then_some((container, pos));
            c.enchant_options.clear();
            c.enchant_for = inventory::ItemStack::EMPTY;
            if has_inventory {
                c.inv.block.slots = slots.clone();
                c.inv.block_pos = Some(pos);
            }
        }
        if self.cfg.debug {
            debug!(
                "{} : ouverture de {} en {} {} {} (écran {}, {} emplacements)",
                addr,
                name,
                pos.0,
                pos.1,
                pos.2,
                screen,
                slots.len()
            );
        }
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_block(WINDOW, screen, pos),
        );
        if has_inventory {
            self.send_block_content(addr, &slots);
            // Le couvercle s'ouvre, avec son bruit (une fois : il l'est déjà pour le second joueur)
            if !self.lids.contains(&pos) {
                self.lid(pos, true);
            }
        }
    }

    /// Envoie au joueur le contenu du bloc qu'il a ouvert.
    fn send_block_content(&mut self, addr: &SocketAddr, slots: &[inventory::ItemStack]) {
        let (protocol, window) = match self.clients.get(addr) {
            Some(c) => (c.protocol, c.inv.open_window),
            None => return,
        };
        let list: Vec<bedrock::Slot> = slots
            .iter()
            .map(|s| {
                (
                    s.id,
                    s.count,
                    s.net_id,
                    self.net_block(s.id),
                    s.meta,
                    s.damage,
                    s.ench.0,
                    s.label,
                )
            })
            .collect();
        let features = crate::versions::features(protocol);
        let species = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_mob)
            .and_then(|id| self.mobs.get(&id))
            .map(|m| m.species);
        // Monture, comme le jeu officiel : chaque partie de l'écran a son conteneur nommé.
        // « Équipement de monture » : la selle (case 0), l'armure ou le tapis (case 1) ; l'âne
        // et la mule n'ont que la selle. « Conteneur d'entité » : le coffre, dont le jeu
        // compte les cases à partir de 1.
        if let Some(species) = species {
            let equip = match species {
                mobs::Species::Horse => 2,
                _ => 1,
            }
            .min(list.len());
            if list.len() > 2 {
                // Avec un coffre, une seule liste : la selle (ou le tapis du lama) en case 0,
                // puis le coffre. Envoyée à part, la case 0 vide de cette liste effaçait la
                // selle à l'écran.
                let first = if species == mobs::Species::Llama {
                    list[1]
                } else {
                    list[0]
                };
                let mut chest = vec![first];
                chest.extend_from_slice(&list[2..]);
                let pk = bedrock::container_items_named(
                    window as u32,
                    bedrock::CONTAINER_LEVEL_ENTITY,
                    &chest,
                    self.item_net_ids,
                    features,
                );
                self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
            } else {
                // (lama : le tapis seul, en case 0)
                let cells = if species == mobs::Species::Llama {
                    &list[1..2.min(list.len())]
                } else {
                    &list[..equip]
                };
                let pk = bedrock::container_items_named(
                    window as u32,
                    bedrock::CONTAINER_HORSE_EQUIP,
                    cells,
                    self.item_net_ids,
                    features,
                );
                self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
            }
            return;
        }
        let pk = bedrock::container_items(window as u32, &list, self.item_net_ids, features);
        self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
    }

    /// Recopie le contenu réel du bloc ouvert dans la vue du joueur. Faux si le bloc a
    /// disparu : l'écran est alors fermé.
    fn load_block_view(&mut self, addr: &SocketAddr) -> bool {
        // Inventaire d'un plugin : recopié depuis lui
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.menu.is_some())
            .unwrap_or(false)
        {
            return self.load_menu_view(addr);
        }
        // Inventaire d'une monture : recopié depuis elle (fermé si elle a disparu)
        if let Some(mob) = self.clients.get(addr).and_then(|c| c.inv.block_mob) {
            return match self.mob_inventory_view(mob) {
                Some(mut slots) => {
                    if let Some(c) = self.clients.get_mut(addr) {
                        // Les piles inchangées gardent le numéro que le jeu connaît : sinon
                        // chacune de ses demandes (retirer la selle…) visait une pile inconnue
                        for (i, s) in slots.iter_mut().enumerate() {
                            if let Some(old) = c.inv.block.slots.get(i) {
                                if !s.is_empty()
                                    && old.id == s.id
                                    && old.count == s.count
                                    && old.same_kind(s)
                                {
                                    s.net_id = old.net_id;
                                }
                            }
                        }
                        c.inv.block.slots = slots;
                    }
                    true
                }
                None => {
                    self.force_close(addr);
                    false
                }
            };
        }
        // Wagonnet à coffre ou à entonnoir : son contenu
        if let Some(cart) = self.clients.get(addr).and_then(|c| c.inv.block_cart) {
            return match self.carts.get(&cart).map(|k| k.items.clone()) {
                Some(slots) => {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.block.slots = slots;
                    }
                    true
                }
                None => {
                    self.force_close(addr);
                    false
                }
            };
        }
        let pos = match self.clients.get(addr).and_then(|c| c.inv.block_pos) {
            Some(p) => p,
            None => return true,
        };
        if let Some(c) = self.clients.get_mut(addr).filter(|c| c.inv.ender_open) {
            c.inv.block.slots = c.inv.ender.clone();
            return true;
        }
        let slots: Option<Vec<inventory::ItemStack>> = self.container_view(pos);
        match (slots, self.clients.get_mut(addr)) {
            (Some(slots), Some(c)) => {
                c.inv.block.slots = slots;
                true
            }
            _ => {
                self.force_close(addr);
                false
            }
        }
    }

    /// Recopie la vue du joueur dans le bloc, après une demande acceptée.
    fn store_block_view(&mut self, addr: &SocketAddr) {
        if self.store_menu_view(addr) {
            return;
        }
        if let Some((mob, slots)) = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_mob.map(|m| (m, c.inv.block.slots.clone())))
        {
            self.store_mob_inventory(addr, mob, &slots);
            return;
        }
        if let Some((cart, slots)) = self
            .clients
            .get(addr)
            .and_then(|c| c.inv.block_cart.map(|k| (k, c.inv.block.slots.clone())))
        {
            if let Some(k) = self.carts.get_mut(&cart) {
                k.items = slots;
                self.carts_dirty = true;
            }
            return;
        }
        if let Some(c) = self.clients.get_mut(addr).filter(|c| c.inv.ender_open) {
            c.inv.ender = c.inv.block.slots.clone();
            c.inv
                .ender
                .resize(inventory::ENDER_SLOTS, inventory::ItemStack::EMPTY);
            c.inv_touched = true;
            return;
        }
        let (pos, slots, furnace) = match self.clients.get(addr) {
            Some(c) => match c.inv.block_pos {
                Some(p) => (p, c.inv.block.slots.clone(), c.inv.block_is_furnace),
                None => return,
            },
            None => return,
        };
        // Four : ce qui sort de la case du résultat rapporte de l'expérience
        let result_before = if furnace {
            self.container_view(pos).and_then(|v| v.get(2).copied())
        } else {
            None
        };
        self.container_store(pos, &slots);
        if let (Some(before), Some(after)) = (result_before, slots.get(2).copied()) {
            self.furnace_taken(addr, before, after);
        }
    }

    /// Un joueur vient de changer le contenu de ce qu'il regarde (bloc, coffre d'une monture,
    /// inventaire d'un plugin) : les autres joueurs qui ont le même écran ouvert le voient
    /// aussitôt. (`watch_containers` rattrape le reste : entonnoir, four qui cuit.)
    fn sync_block_viewers(&mut self, addr: &SocketAddr) {
        let Some(c) = self.clients.get(addr).filter(|c| !c.inv.ender_open) else {
            return;
        };
        let (pos, mob, cart, menu) = (
            c.inv.block_pos,
            c.inv.block_mob,
            c.inv.block_cart,
            c.inv.menu.clone(),
        );
        if pos.is_none() && mob.is_none() && cart.is_none() && menu.is_none() {
            return;
        }
        let others: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, o)| {
                *a != addr
                    && !o.inv.ender_open
                    && o.inv.block_pos == pos
                    && o.inv.block_mob == mob
                    && o.inv.block_cart == cart
                    && o.inv.menu == menu
            })
            .map(|(a, _)| *a)
            .collect();
        for other in others {
            let before = self
                .clients
                .get(&other)
                .map(|o| o.inv.block.slots.clone())
                .unwrap_or_default();
            // (la vue est relue à la source ; les piles inchangées gardent leur numéro)
            if !self.load_block_view(&other) {
                continue;
            }
            let now = self
                .clients
                .get(&other)
                .map(|o| o.inv.block.slots.clone())
                .unwrap_or_default();
            if now != before {
                self.send_block_content(&other, &now);
            }
        }
    }

    /// Ferme d'autorité l'écran ouvert chez un joueur (bloc cassé, joueur trop loin).
    fn force_close(&mut self, addr: &SocketAddr) {
        self.menu_closed(addr);
        let window = match self.clients.get_mut(addr) {
            Some(c) if c.inv.open_window != 0 => c.inv.open_window,
            _ => return,
        };
        // (oublié tout de suite, sans attendre que le jeu confirme : s'il ne montrait pas cet
        // écran, sa confirmation ne viendrait jamais)
        self.reset_screen(addr);
        self.send(
            addr,
            bedrock::ID_CONTAINER_CLOSE,
            &bedrock::container_close(window, 0, true),
        );
    }

    /// Tient à jour les écrans ouverts : contenu du four qui change, jauges, joueur parti
    /// trop loin ou bloc disparu.
    fn watch_containers(&mut self) {
        let viewers: Vec<(
            SocketAddr,
            (i32, i32, i32),
            (f32, f32, f32),
            Vec<inventory::ItemStack>,
            bool,
            u8,
        )> = self
            .clients
            .iter()
            .filter_map(|(a, c)| {
                c.inv.block_pos.map(|p| {
                    (
                        *a,
                        p,
                        c.pos,
                        c.inv.block.slots.clone(),
                        c.inv.block_is_furnace,
                        c.inv.open_window,
                    )
                })
            })
            .collect();
        for (addr, pos, at, seen, furnace, window) in viewers {
            let (dx, dy, dz) = (
                at.0 - pos.0 as f32 - 0.5,
                at.1 - pos.1 as f32 - 0.5,
                at.2 - pos.2 as f32 - 0.5,
            );
            // Coffre de l'Ender : seuls comptent la distance et le coffre toujours là
            if self
                .clients
                .get(&addr)
                .map(|c| c.inv.ender_open)
                .unwrap_or(false)
            {
                let state = self.world.get(pos.0, pos.1, pos.2);
                if dx * dx + dy * dy + dz * dz > 10.0 * 10.0
                    || !self.block_is(state, &["ender_chest"])
                {
                    self.force_close(&addr);
                }
                continue;
            }
            let state = self
                .container_view(pos)
                .map(|slots| (slots, self.world.tiles.get(pos).and_then(|t| t.gauges())));
            let (now, gauges) = match state {
                Some(s) if dx * dx + dy * dy + dz * dz <= 10.0 * 10.0 => s,
                _ => {
                    self.force_close(&addr);
                    continue;
                }
            };
            if now != seen {
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.inv.block.slots = now.clone();
                }
                self.send_block_content(&addr, &now);
            }
            if let (true, Some((cook, _total, burn, burn_total))) = (furnace, gauges) {
                // Propriétés de l'écran du four : 0 cuisson, 1 feu restant, 2 durée du feu
                if self.tick.is_multiple_of(10) {
                    for (property, value) in [(0, cook), (1, burn), (2, burn_total)] {
                        self.send(
                            &addr,
                            bedrock::ID_CONTAINER_SET_DATA,
                            &bedrock::container_set_data(window, property, value as i32),
                        );
                    }
                }
            }
            // Propriétés de l'écran de l'alambic : 0 préparation restante, 1 et 2 la poudre
            if self.tick.is_multiple_of(10) {
                if let Some((brew, fuel)) = self.world.tiles.get(pos).and_then(|t| t.brewing()) {
                    for (property, value) in [(0, brew), (1, fuel), (2, tile::FUEL_USES)] {
                        self.send(
                            &addr,
                            bedrock::ID_CONTAINER_SET_DATA,
                            &bedrock::container_set_data(window, property, value as i32),
                        );
                    }
                }
            }
        }
    }

    /// Clic droit sur un bloc : ouvrir, utiliser un objet ou poser un bloc.
    fn on_place(
        &mut self,
        addr: &SocketAddr,
        target: (i32, i32, i32),
        face: u8,
        click: (f32, f32, f32),
    ) {
        let (x, y, z) = target;
        let (near, item, looks, yaw) = match self.clients.get(addr) {
            // Aventure et spectateur ne posent rien
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && c.mode.can_build() => {
                let (dx, dy, dz) = (
                    c.pos.0 - x as f32 - 0.5,
                    c.pos.1 - y as f32 - 0.5,
                    c.pos.2 - z as f32 - 0.5,
                );
                // Sens du regard : l'angle annoncé par le jeu, comme en vanilla. C'est ce qui permet
                // de poser un escalier de biais par rapport au bloc visé, pour former un coin.
                let looks = placement::facing(c.yaw);
                (
                    dx * dx + dy * dy + dz * dz <= 8.0 * 8.0,
                    c.inv.held(),
                    looks,
                    c.yaw,
                )
            }
            _ => return,
        };
        // Seau : remplir à une source, ou vider de l'eau ou de la lave
        // (objet désactivé : refusé plus bas, avec le message)
        let item_off = self.held_is_disabled(addr);
        if near && item.count > 0 && !item_off && self.use_bucket(addr, item.id, (x, y, z), face) {
            return;
        }
        // Flacon vide sur de l'eau : une bouteille d'eau
        if near && item.count > 0 && !item_off && self.fill_bottle(addr, item.id, (x, y, z), face) {
            return;
        }
        let block = match self.block_for(item.id) {
            Some(b) if item.count > 0 => b,
            _ => {
                // Rien de posable en main. Si le jeu a quand même dessiné un bloc, il
                // retrouve ce qu'il y a vraiment à cet endroit.
                if item.count > 0 && near && crate::world::World::in_bounds(y) {
                    let current = self.world.get(x, y, z);
                    self.send(
                        addr,
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(x, y, z, current),
                    );
                }
                return;
            }
        };
        // Bloc de commande : seul un opérateur en créatif le pose
        if !self.may_edit_command_blocks(addr)
            && self
                .data
                .as_ref()
                .and_then(|d| d.block_name(block))
                .is_some_and(|n| n.ends_with("command_block"))
        {
            if crate::world::World::in_bounds(y) {
                let current = self.world.get(x, y, z);
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, current),
                );
            }
            return;
        }
        let air = self.world.air;
        // Orientation selon la face cliquée et le regard du joueur ; une porte prend deux blocs
        let default = block;
        let (block, upper) = match (&self.data, self.items_level) {
            (Some(d), 2) => {
                let mut placed = placement::placed_state(
                    d,
                    default,
                    placement::Placement { face, click, looks },
                );
                // Piston, observateur, distributeur : tournés vers le joueur, vers le haut ou le
                // bas seulement s'il se tient tout près (règle de Bedrock)
                let eyes = self.clients.get(addr).map(|c| c.pos).unwrap_or_default();
                let stance = placement::stance(eyes, (x, y, z));
                if let Some(p) = placement::facing_player(d, placed, looks, stance) {
                    placed = p;
                }
                // Bloc créé par un plugin : son orientation, d'après la face cliquée et le regard
                if let Some((custom, _)) = crate::block::custom::variant_of(default) {
                    placed = custom.placed_state(face, looks);
                }
                // Orientation au sol par seizièmes de tour, face au joueur (panneau, bannière)
                let sixteenth = (((yaw + 180.0) * 16.0 / 360.0 + 0.5).floor() as i32) & 15;
                if d.prop(placed, "ground_sign_direction").is_some() {
                    placed = d
                        .with_props(placed, &[("ground_sign_direction", Prop::Int(sixteenth))])
                        .unwrap_or(placed);
                }
                // Panneau : contre un mur, c'est le panneau mural ; pas sous un plafond
                if let Some(wood) = d
                    .block_name(placed)
                    .and_then(|n| n.strip_suffix("standing_sign"))
                    .map(|w| w.to_string())
                {
                    match face {
                        2..=5 => {
                            if let Some(wall) = d.state_from_spec(&format!(
                                "{}wall_sign[facing_direction={}]",
                                wood, face
                            )) {
                                placed = wall;
                            }
                        }
                        0 => {
                            self.send_inventory(addr);
                            return;
                        }
                        _ => {}
                    }
                }
                // Bannière : contre un mur, c'est la bannière murale ; pas sous un plafond
                if d.block_name(placed) == Some("minecraft:standing_banner") {
                    match face {
                        2..=5 => {
                            if let Some(wall) = d.state_from_spec(&format!(
                                "minecraft:wall_banner[facing_direction={}]",
                                face
                            )) {
                                placed = wall;
                            }
                        }
                        0 => {
                            self.send_inventory(addr);
                            return;
                        }
                        _ => {}
                    }
                }
                // Liane : accrochée au bloc cliqué, sur le flanc de sa case qui le touche (bits de
                // `vine_direction_bits` : 1 sud, 2 ouest, 4 nord, 8 est) ; pas sur le dessus ni
                // le dessous d'un bloc
                if d.block_name(placed) == Some("minecraft:vine") {
                    let bits = match face {
                        2 => 1, // face nord cliquée : le bloc est au sud de la liane
                        3 => 4,
                        4 => 8,
                        5 => 2,
                        _ => {
                            self.send_inventory(addr);
                            let current = self.world.get(x, y, z);
                            self.send(
                                addr,
                                bedrock::ID_UPDATE_BLOCK,
                                &bedrock::update_block(x, y, z, current),
                            );
                            return;
                        }
                    };
                    placed = d
                        .with_props(placed, &[("vine_direction_bits", Prop::Int(bits))])
                        .unwrap_or(placed);
                }
                // Tête : pas sous un plafond (le jeu non plus)
                if face == 0
                    && d.block_name(placed)
                        .map(|n| n.ends_with("_head") || n.ends_with("_skull"))
                        .unwrap_or(false)
                {
                    self.send_inventory(addr);
                    return;
                }
                // Feuilles posées à la main : elles ne dépérissent pas
                if d.block_name(placed)
                    .map(|n| n.contains("leaves"))
                    .unwrap_or(false)
                {
                    placed = d
                        .with_props(placed, &[("persistent_bit", Prop::Int(1))])
                        .unwrap_or(placed);
                }
                let mut upper = None;
                if placement::is_door(d, placed) {
                    // Charnière : à droite si une porte se trouve à gauche (double porte), ou si
                    // le côté droit offre plus d'appui que le gauche
                    let left = placement::step(placement::left_of(looks));
                    let door_at = |dx: i32, dz: i32| {
                        d.block_name(self.world.get(x + dx, y, z + dz))
                            .map(|n| n.ends_with("door") && !n.ends_with("trapdoor"))
                            .unwrap_or(false)
                    };
                    let solid = |dx: i32, dz: i32| {
                        (0..2)
                            .filter(|h| self.world.get(x + dx, y + h, z + dz) != air)
                            .count()
                    };
                    let right_hinge = door_at(left.0, left.1)
                        || (!door_at(-left.0, -left.1)
                            && solid(-left.0, -left.1) > solid(left.0, left.1));
                    if right_hinge {
                        placed = d
                            .with_props(placed, &[("door_hinge_bit", Prop::Int(1))])
                            .unwrap_or(placed);
                    }
                    upper = d.with_props(placed, &[("upper_block_bit", Prop::Int(1))]);
                }
                (placed, upper)
            }
            _ => (default, None),
        };
        // Dalle posée sur une dalle du même bois ou de la même pierre : une double dalle
        if near {
            if let Some((pos, double)) = self.double_slab_for(block, (x, y, z), face) {
                self.make_double_slab(addr, pos, double);
                return;
            }
        }
        let same_block = |s: &Self, state: u32| match &s.data {
            Some(d) => {
                d.block_name(state).is_some() && d.block_name(state) == d.block_name(default)
            }
            None => state == default,
        };
        if near && same_block(self, self.world.get(x, y, z)) {
            // Le jeu répète parfois la même pose : elle est déjà enregistrée. Mais en la
            // répétant, il a pu redessiner le bloc avec sa propre orientation : il reçoit de
            // nouveau celle que le serveur a retenue, pour que l'affichage reste fidèle.
            let (current, above) = (self.world.get(x, y, z), self.world.get(x, y + 1, z));
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            if upper.is_some() {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y + 1, z, above),
                );
            }
            return;
        }
        let room_above =
            upper.is_none() || (y < 319 && self.placeable_over(self.world.get(x, y + 1, z)));
        // Lit : la case de la tête (dans le sens du lit) doit être libre aussi, comme dans le jeu
        // (une fleur, un bloc ou un autre lit empêchent de le poser, au lieu d'un demi-lit)
        let bed_head = self.data.as_ref().and_then(|d| {
            (d.block_name(block) == Some("minecraft:bed")).then(|| {
                let (dx, dz) = bed_step(d.prop(block, "direction"));
                (x + dx, y, z + dz)
            })
        });
        let room_above = room_above
            && bed_head.is_none_or(|h| self.placeable_over(self.world.get(h.0, h.1, h.2)));
        let refused = near && room_above && self.plugins.listens("BlockPlaceEvent") && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(block, (x, y, z))),
            ];
            let out = self.fire("BlockPlaceEvent", fields);
            cancelled(&out)
        };
        // Posé dans de l'eau : le bloc la garde s'il le peut (dalle, escalier, clôture…)
        let was = self.world.get(x, y, z);
        let soak = self.is_water_source(was) && self.holds_water(block);
        // Le support que le bloc exige (terre labourée pour une culture, bloc plein pour une torche…)
        let stands = self.can_stand(block, (x, y, z));
        // Un bloc plein ne se pose pas là où se tient quelqu'un (le poseur compris : pour
        // monter, il saute d'abord)
        let refused = refused || (!self.npc_passable(block) && self.body_in((x, y, z)));
        // Bloc ou objet désactivé par l'administration
        let off = !self.disabled.is_empty()
            && (self.held_disabled(addr)
                || self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(block))
                    .map(|n| self.disabled.contains(n.trim_start_matches("minecraft:")))
                    .unwrap_or(false));
        let refused = refused || off;
        if refused
            || !near
            || !room_above
            || !stands
            || !self.placeable_over(was)
            || !self.world.set(x, y, z, block)
        {
            // Pose refusée : le joueur retrouve son inventaire exact et le bloc d'origine
            self.send_inventory(addr);
            let current = self.world.get(x, y, z);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            // (le jeu a pu dessiner la tête du lit de son côté : elle reprend son vrai bloc)
            if let Some(h) = bed_head {
                let there = self.world.get(h.0, h.1, h.2);
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(h.0, h.1, h.2, there),
                );
            }
            return;
        }
        // En créatif, poser un bloc ne le retire pas de la main (comme dans le jeu : le jeu ne
        // le retire pas non plus de son côté, et les deux inventaires resteraient d'accord)
        if let Some(c) = self.clients.get_mut(addr) {
            if c.mode != GameMode::Creative {
                c.inv.consume_held();
            }
        }
        // Dernier bloc de la pile posé : les autres joueurs voient la main vide
        self.show_held(addr);
        // Coffre, four, panneau… : le bloc reçoit ses données
        if let Some(kind) = self.block_at_state(block).and_then(|b| b.tile()) {
            if let Some(new) = tile::create(kind) {
                self.world.tiles.insert((x, y, z), new);
            }
            // Coffre : il s'unit à son voisin
            self.pair_chest(addr, (x, y, z));
            // Panneau : son éditeur s'ouvre chez le poseur
            if kind == crate::block::TileType::Sign {
                self.open_sign_editor(addr, (x, y, z));
            }
            // Lit : il prend la couleur de l'objet posé
            if kind == crate::block::TileType::Bed {
                self.set_bed_color((x, y, z), item.meta.min(15) as u8);
            }
            // Tête : sa sorte, et au sol l'orientation face au joueur ; bannière : sa couleur
            if matches!(
                kind,
                crate::block::TileType::Skull | crate::block::TileType::Banner
            ) {
                let short = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(block))
                    .unwrap_or("")
                    .trim_start_matches("minecraft:")
                    .to_string();
                // (une tête se règle sur le regard même du joueur, sans le demi-tour d'un panneau :
                // avec, elle tournait le dos au joueur, constaté en jeu)
                let facing_player = ((yaw * 16.0 / 360.0 + 0.5).floor() as i32) & 15;
                if let Some(t) = self.world.tiles.get_mut((x, y, z)) {
                    if kind == crate::block::TileType::Skull {
                        t.load_extra(
                            "SkullType",
                            &crate::nbt::Tag::Byte(tile::skull_kind(&short)),
                        );
                        if face == 1 {
                            t.load_extra("Rot", &crate::nbt::Tag::Byte(facing_player as i8));
                        }
                    } else {
                        t.load_extra("Base", &crate::nbt::Tag::Int(item.meta.min(15) as i32));
                        // (… et ses motifs, tissés au métier)
                        if let Some(patterns) = crate::item::banner::to_tag(item.ench.0) {
                            t.load_extra("Patterns", &patterns);
                        }
                    }
                }
                for c in self.clients.values_mut() {
                    c.decor_seen.remove(&(x, y, z));
                }
            }
        }
        if self.cfg.debug {
            let name = self
                .data
                .as_ref()
                .and_then(|d| d.block_name(block))
                .unwrap_or("?")
                .to_string();
            let side = ["bas", "haut", "nord", "sud", "ouest", "est"][looks.min(5) as usize];
            debug!("{} : bloc posé en {} {} {} — {}, face cliquée {}, regard vers {} (angle annoncé {:.0})", addr, x, y, z, name, face, side, yaw);
        }
        // Poudre de redstone : reliée à ses voisines dès la pose
        self.shape_wires_now((x, y, z));
        let block = self.world.get(x, y, z);
        // Le poseur reçoit aussi l'état retenu : son jeu a pu prévoir une autre orientation
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, block),
            None,
        );
        // Lit : sa couleur suit le bloc dans le même tick (sinon il paraît rouge un instant)
        self.send_bed_color((x, y, z));
        // Tête, bannière : leurs données suivent le bloc dans le même tick, et APRÈS lui —
        // envoyées avant, le jeu les oubliait en recevant le bloc et la tête restait de face.
        self.sync_decor();
        self.world.set_wet(x, y, z, soak);
        self.liquid_neighbours((x, y, z));
        if soak {
            let water = self.world.generator().blocks.water;
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, water, 1),
                None,
            );
        }
        self.settle_stairs((x, y, z));
        self.settle_links((x, y, z));
        self.placed_may_fall((x, y, z), block);
        // (une éponge posée boit l'eau autour d'elle)
        if self.data.as_ref().and_then(|d| d.block_name(block)) == Some("minecraft:sponge") {
            self.sponge_absorb((x, y, z));
        }
        // (un rail se raccorde à ses voisins)
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(block))
            .map(|n| n.ends_with("rail"))
            .unwrap_or(false)
        {
            self.shape_rails((x, y, z));
        }
        // (un spéléothème pend ou monte, et sa colonne s'épaissit)
        if self.data.as_ref().and_then(|d| d.block_name(block))
            == Some("minecraft:pointed_dripstone")
        {
            self.place_dripstone((x, y, z), face as i32);
        }
        // Bruit de la matière posée
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound_with(bedrock::SOUND_PLACE, centre, block as i32, "", false, -1),
        );
        if let Some(upper) = upper {
            if self.world.set(x, y + 1, z, upper) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y + 1, z, upper),
                    None,
                );
            }
        }
        // Lit : le pied vient d'être posé, la tête le prolonge dans le sens du lit
        let head = self.data.as_ref().and_then(|d| {
            if d.block_name(block) != Some("minecraft:bed") {
                return None;
            }
            let (dx, dz) = bed_step(d.prop(block, "direction"));
            Some((
                (x + dx, y, z + dz),
                d.with_props(block, &[("head_piece_bit", Prop::Int(1))])?,
            ))
        });
        if let Some((at, state)) = head {
            if self.placeable_over(self.world.get(at.0, at.1, at.2))
                && self.world.set(at.0, at.1, at.2, state)
            {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(at.0, at.1, at.2, state),
                    None,
                );
                if let Some(new) = tile::create(crate::block::TileType::Bed) {
                    self.world.tiles.insert(at, new);
                }
                self.set_bed_color(at, item.meta.min(15) as u8);
                self.send_bed_color(at);
            }
        }
        // Citrouille posée sur un T de blocs de fer : un golem ; sur un bloc de cuivre : un
        // golem de cuivre ; crâne de wither squelette sur un T de sable des âmes : le Wither
        if !self.try_build_golem((x, y, z)) && !self.try_build_copper_golem((x, y, z)) {
            self.try_build_wither((x, y, z));
        }
    }

    /// Montre aux joueurs qui le voient l'objet qu'un joueur tient en main, s'il a changé.
    /// Armure portée par un joueur : (objet, quantité) pour le casque, le plastron, les
    /// jambières et les bottes.
    fn worn(c: &Client) -> [(i16, u8, u16); 4] {
        let mut out = [(0i16, 0u8, 0u16); 4];
        for (i, s) in c.inv.armor.slots.iter().take(4).enumerate() {
            if !s.is_empty() {
                out[i] = (s.id, 1, s.meta);
            }
        }
        out
    }

    /// Montre aux autres joueurs l'armure de ceux qui viennent d'en changer.
    fn show_armor(&mut self) {
        if self.equip_refused {
            return;
        }
        let mut changed = Vec::new();
        let mut equipped: Vec<((f32, f32, f32), i16)> = Vec::new();
        for c in self
            .clients
            .values_mut()
            .filter(|c| c.joined && c.stage == Stage::InGame)
        {
            let now = Self::worn(c);
            if now != c.shown_armor {
                // Une pièce vient d'être enfilée (clic droit, inventaire, plugin) : son bruit,
                // sauf à l'arrivée du joueur, qui porte déjà son armure
                if self.tick > c.resync_at {
                    if let Some(piece) =
                        (0..4).find(|i| now[*i].1 > 0 && now[*i].0 != c.shown_armor[*i].0)
                    {
                        equipped.push((c.pos, now[piece].0));
                    }
                }
                c.shown_armor = now;
                changed.push((c.id, now));
            }
        }
        for (pos, item) in equipped {
            let name = self
                .data
                .as_ref()
                .and_then(|d| d.item_by_id(item))
                .map(|i| i.name.trim_start_matches("minecraft:").to_string())
                .unwrap_or_default();
            let sound = match name.split('_').next().unwrap_or("") {
                "leather" => "armor.equip_leather",
                "chainmail" => "armor.equip_chain",
                "iron" => "armor.equip_iron",
                "golden" => "armor.equip_gold",
                "diamond" => "armor.equip_diamond",
                "netherite" => "armor.equip_netherite",
                "copper" => "armor.equip_copper",
                "elytra" => "armor.equip_elytra",
                _ => "armor.equip_generic",
            };
            self.send_near(
                pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, pos, "", false, -1),
            );
        }
        for (id, armor) in changed {
            let packet = bedrock::player_armor(id, armor);
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.id != id && c.visible.contains(&id))
                .map(|(a, _)| *a)
                .collect();
            for viewer in viewers {
                self.send(&viewer, bedrock::ID_MOB_ARMOR_EQUIPMENT, &packet);
            }
        }
    }

    fn show_held(&mut self, addr: &SocketAddr) {
        if self.equip_refused {
            return;
        }
        // La main, puis la seconde main : chacune n'est renvoyée que si elle a changé. L'objet
        // part avec ce qu'il a en propre (il brille s'il est enchanté, un bouclier montre sa
        // bannière).
        for off in [false, true] {
            let (id, stack, slot) = match self.clients.get(addr) {
                Some(c) if c.stage == Stage::InGame => {
                    let h = if off {
                        c.inv
                            .offhand
                            .slots
                            .first()
                            .copied()
                            .unwrap_or(inventory::ItemStack::EMPTY)
                    } else {
                        c.inv.held()
                    };
                    (c.id, h, if off { 0 } else { c.inv.selected })
                }
                _ => return,
            };
            let key = (stack.id, stack.count.min(1), stack.meta, stack.ench.0);
            match self.clients.get_mut(addr) {
                Some(c)
                    if off
                        && (c.shown_off == Some(key)
                            || (c.shown_off.is_none() && stack.is_empty())) =>
                {
                    continue
                }
                Some(c) if off => c.shown_off = Some(key),
                // Même objet qu'au dernier envoi : rien à redire
                Some(c) if c.shown_held == Some(key) => continue,
                Some(c) => c.shown_held = Some(key),
                None => return,
            }
            let block = if stack.is_empty() {
                0
            } else {
                self.net_block(stack.id)
            };
            let shown: bedrock::Slot = (
                stack.id,
                stack.count.min(1),
                0,
                block,
                stack.meta,
                stack.damage,
                stack.ench.0,
                stack.label,
            );
            let packet = bedrock::mob_equipment_full(
                id,
                shown,
                slot,
                if off { bedrock::WINDOW_OFFHAND } else { 0 },
            );
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(a, c)| *a != addr && c.visible.contains(&id))
                .map(|(a, _)| *a)
                .collect();
            for viewer in viewers {
                self.send(&viewer, bedrock::ID_MOB_EQUIPMENT, &packet);
            }
        }
    }

    /// Indicateurs d'un joueur vu par les autres, selon sa posture.
    /// Allure d'un joueur, à joindre aux indicateurs que le serveur lui renvoie : sans elle,
    /// chaque mise à jour (l'air sous l'eau, cinq fois par seconde) annulait son sprint et sa nage.
    fn posture_flags(c: &Client) -> i64 {
        // (4 : il se sert d'un objet — il mange, boit ou bande son arc ; sans lui, manger sous
        // l'eau était interrompu à chaque mise à jour de l'air)
        // (… ou regarde dans sa longue-vue, souffle dans une corne, passe le pinceau)
        let using = Self::using_flag(c) & (1 << 4) != 0;
        (Self::using_flag(c) & flight::FLAG_GLIDING)
            | (if c.sneaking {
                bedrock::FLAG_SNEAKING
            } else {
                0
            })
            | (if c.sprinting {
                bedrock::FLAG_SPRINTING
            } else {
                0
            })
            | (if c.swimming {
                bedrock::FLAG_SWIMMING
            } else {
                0
            })
            | (if using { 1 << 4 } else { 0 })
            | (if c.immobile {
                bedrock::FLAG_IMMOBILE
            } else {
                0
            })
    }

    /// Indicateurs qu'un joueur reçoit pour lui-même : les siens, sa posture, et « respire »
    /// retiré tant qu'il a la tête sous l'eau (sinon ses bulles d'air disparaissent)
    fn own_flags(c: &Client) -> i64 {
        (bedrock::OWN_PLAYER_FLAGS | Self::posture_flags(c))
            & !(if c.shown_under { 1i64 << 35 } else { 0 })
    }

    fn remote_flags(sneaking: bool, sprinting: bool) -> i64 {
        bedrock::REMOTE_PLAYER_FLAGS
            | if sneaking { bedrock::FLAG_SNEAKING } else { 0 }
            | if sprinting {
                bedrock::FLAG_SPRINTING
            } else {
                0
            }
    }

    /// Change un bloc et l'annonce à tout le monde.
    /// Coins d'escaliers : le bloc qui vient de changer et ses quatre voisins prennent la forme
    /// que leur donne leur entourage. Depuis la 1.26, le coin fait partie de l'état du bloc :
    /// c'est au serveur de le calculer, sinon il disparaît au prochain chargement du terrain.
    fn settle_stairs(&mut self, pos: (i32, i32, i32)) {
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        if let Some(d) = &self.data {
            for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, y, z) = (pos.0 + dx, pos.1, pos.2 + dz);
                let at = |ax: i32, az: i32| {
                    placement::stair_of(d, self.world.get(x + ax, y, z + az))
                        .map(|(f, top, _)| (f, top))
                };
                if let Some(new) = placement::settled_stair(d, self.world.get(x, y, z), &at) {
                    changes.push(((x, y, z), new));
                }
            }
        }
        for (p, state) in changes {
            self.change_block(p, state);
        }
    }

    /// Après une édition en volume (`/fill`, plugin) : les barrières, murets, vitres, barreaux
    /// et escaliers des cases changées et de leurs voisines prennent la forme que leur donne
    /// leur entourage. Les états sont posés sans être envoyés ; rend ce qui a changé.
    fn settle_area(&mut self, cells: &[(i32, i32, i32)]) -> Vec<((i32, i32, i32), u32)> {
        let Some(d) = self.data.clone() else {
            return Vec::new();
        };
        // (chaque état n'est examiné qu'une fois : la plupart des blocs ne se relient pas)
        let mut shaped: HashMap<u32, bool> = HashMap::new();
        let mut seen: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        for &(x, y, z) in cells {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (-1, 0, 0),
                (0, 0, 1),
                (0, 0, -1),
                (0, -1, 0),
            ] {
                let p = (x + dx, y + dy, z + dz);
                if !seen.insert(p) {
                    continue;
                }
                let here = self.world.get(p.0, p.1, p.2);
                let wanted = *shaped.entry(here).or_insert_with(|| {
                    placement::link_of(&d, here).is_some()
                        || placement::stair_of(&d, here).is_some()
                });
                if !wanted {
                    continue;
                }
                let at = |ax: i32, ay: i32, az: i32| self.world.get(p.0 + ax, p.1 + ay, p.2 + az);
                let new = if placement::stair_of(&d, here).is_some() {
                    let near = |ax: i32, az: i32| {
                        placement::stair_of(&d, at(ax, 0, az)).map(|(f, top, _)| (f, top))
                    };
                    placement::settled_stair(&d, here, &near)
                } else {
                    placement::linked_state(&d, here, &at)
                };
                if let Some(new) = new {
                    changes.push((p, new));
                }
            }
        }
        changes.retain(|(p, state)| self.world.set(p.0, p.1, p.2, *state));
        changes
    }

    /// Barrières, murets, vitres et barreaux autour d'un bloc changé : chacun se relie (ou se
    /// détache) de ses voisins. Le bloc lui-même, ses quatre voisins, et celui du dessous (un
    /// muret devient haut ou garde son poteau selon ce qu'il porte).
    fn settle_links(&mut self, pos: (i32, i32, i32)) {
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        if let Some(d) = &self.data {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (-1, 0, 0),
                (0, 0, 1),
                (0, 0, -1),
                (0, -1, 0),
            ] {
                let (x, y, z) = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                let at = |ax: i32, ay: i32, az: i32| self.world.get(x + ax, y + ay, z + az);
                if let Some(new) = placement::linked_state(d, self.world.get(x, y, z), &at) {
                    changes.push(((x, y, z), new));
                }
            }
        }
        for (p, state) in changes {
            self.change_block(p, state);
        }
    }

    /// Un joueur ou une créature occupe-t-il ce bloc ? (les pieds à moins de 0,6 bloc du haut
    /// ne comptent pas : c'est le joueur qui saute pour poser sous lui)
    fn body_in(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let hits = |feet: (f32, f32, f32), width: f32, height: f32| {
            let half = width / 2.0 - 0.05;
            (feet.0 - (x as f32 + 0.5)).abs() < 0.5 + half
                && (feet.2 - (z as f32 + 0.5)).abs() < 0.5 + half
                && feet.1 < y as f32 + 0.6
                && feet.1 + height > y as f32 + 0.05
        };
        self.clients.values().any(|c| {
            c.joined
                && c.stage == Stage::InGame
                && c.dead.is_none()
                && !c.mode.is_spectator()
                && hits((c.pos.0, c.pos.1 - EYE, c.pos.2), 0.6, 1.8)
        }) || self.mobs_in_block(&hits)
    }

    /// Double dalle formée par cette dalle posée (`placed` : état prévu à la place `target`,
    /// contre la face `face`) : sur la dalle cliquée (face du dessus d'une dalle du bas, ou
    /// du dessous d'une dalle du haut), ou dans la moitié libre d'une dalle déjà là.
    fn double_slab_for(
        &self,
        placed: u32,
        target: (i32, i32, i32),
        face: u8,
    ) -> Option<((i32, i32, i32), u32)> {
        let d = self.data.as_ref()?;
        let name = d.block_name(placed)?;
        let double = placement::double_slab_of(d, placed)?;
        let half = |s: u32| match d.prop(s, "minecraft:vertical_half") {
            Some(Prop::Str(h)) => Some(h == "top"),
            _ => None,
        };
        let same = |s: u32| d.block_name(s) == Some(name);
        // 1. La dalle cliquée elle-même
        let clicked = bedrock::unplace_target(target, face);
        let c = self.world.get(clicked.0, clicked.1, clicked.2);
        if same(c)
            && ((face == 1 && half(c) == Some(false)) || (face == 0 && half(c) == Some(true)))
        {
            return Some((clicked, double));
        }
        // 2. Une dalle déjà à l'endroit visé, dont la moitié libre est celle que vise le joueur
        let t = self.world.get(target.0, target.1, target.2);
        if same(t) && half(t).is_some() && half(t) != half(placed) {
            return Some((target, double));
        }
        None
    }

    /// Transforme une dalle en double dalle (la dalle tenue est consommée).
    fn make_double_slab(&mut self, addr: &SocketAddr, pos: (i32, i32, i32), double: u32) {
        let (x, y, z) = pos;
        let current = self.world.get(x, y, z);
        let refused = self.plugins.listens("BlockPlaceEvent") && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(double, pos)),
            ];
            let out = self.fire("BlockPlaceEvent", fields);
            cancelled(&out)
        };
        if refused || !self.world.set(x, y, z, double) {
            self.send_inventory(addr);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            return;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            if c.mode != GameMode::Creative {
                c.inv.consume_held();
            }
        }
        self.show_held(addr);
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, double),
            None,
        );
        self.liquid_neighbours((x, y, z));
        // Une double dalle est un bloc plein : elle ne garde pas d'eau
        if self.world.is_wet(x, y, z) {
            self.world.set_wet(x, y, z, false);
            let air = self.world.air;
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, air, 1),
                None,
            );
        }
        if self.cfg.debug {
            debug!("{} : double dalle en {} {} {}", addr, x, y, z);
        }
    }

    /// Seau tenu en main, clic sur un bloc (`target` : la case devant la face cliquée).
    /// Renvoie vrai si le seau a servi (ou si l'objet tenu est un seau, même sans effet).
    fn use_bucket(
        &mut self,
        addr: &SocketAddr,
        item: i16,
        target: (i32, i32, i32),
        face: u8,
    ) -> bool {
        use crate::world::liquid::Fluid;
        let name = match self.data.as_ref().and_then(|d| d.item_by_id(item)) {
            Some(def) => def.name.trim_start_matches("minecraft:").to_string(),
            None => return false,
        };
        let filled = match name.as_str() {
            "bucket" => None,
            // (un seau de poisson, d'axolotl ou de têtard verse son eau, et la créature avec)
            "water_bucket"
            | "cod_bucket"
            | "salmon_bucket"
            | "tropical_fish_bucket"
            | "pufferfish_bucket"
            | "axolotl_bucket"
            | "tadpole_bucket" => Some(Fluid::Water),
            "lava_bucket" => Some(Fluid::Lava),
            _ => return false,
        };
        let Some(liquids) = self.liquids.as_ref() else {
            return true;
        };
        let clicked = bedrock::unplace_target(target, face);
        let creative = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Creative)
            .unwrap_or(false);
        let at = |s: &Self, p: (i32, i32, i32)| s.world.get(p.0, p.1, p.2);
        // Ce que l'opération change : (position, nouveau bloc, eau gardée dans le bloc ?)
        let (pos, state, wet, give): ((i32, i32, i32), u32, Option<bool>, &str) = match filled {
            None => {
                // Remplir : la source cliquée, sinon celle devant la face (le jeu vise parfois
                // le bloc sous l'eau), ou l'eau d'un bloc posé dans l'eau
                let source =
                    [clicked, target]
                        .into_iter()
                        .find_map(|p| match liquids.fluid(at(self, p)) {
                            Some((f, 0)) => Some((p, f)),
                            _ => None,
                        });
                match source {
                    Some((p, f)) => (
                        p,
                        self.world.air,
                        None,
                        if f == Fluid::Water {
                            "water_bucket"
                        } else {
                            "lava_bucket"
                        },
                    ),
                    None if self.world.is_wet(clicked.0, clicked.1, clicked.2) => {
                        (clicked, at(self, clicked), Some(false), "water_bucket")
                    }
                    None => {
                        self.send_inventory(addr);
                        return true;
                    }
                }
            }
            Some(fluid) => {
                let source = liquids.source(fluid);
                let c = at(self, clicked);
                if fluid == Fluid::Water
                    && self.holds_water(c)
                    && !self.world.is_wet(clicked.0, clicked.1, clicked.2)
                {
                    // Vidé sur une dalle, un escalier… : le bloc garde l'eau
                    (clicked, c, Some(true), "bucket")
                } else if self.replaceable(c) && liquids.fluid(c) != Some((fluid, 0)) {
                    (clicked, source, None, "bucket")
                } else if self.replaceable(at(self, target)) {
                    (target, source, None, "bucket")
                } else {
                    self.send_inventory(addr);
                    let current = at(self, target);
                    self.send(
                        addr,
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(target.0, target.1, target.2, current),
                    );
                    return true;
                }
            }
        };
        let event_block = if filled.is_some() {
            state
        } else {
            at(self, pos)
        };
        let event = if filled.is_some() {
            "BlockPlaceEvent"
        } else {
            "BlockBreakEvent"
        };
        let refused = self.plugins.listens(event) && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(event_block, pos)),
            ];
            let out = self.fire(event, fields);
            cancelled(&out)
        };
        let before = at(self, pos);
        // Dans le Nether, l'eau versée s'évapore aussitôt (même dans une dalle) : le seau se
        // vide sans rien poser, comme dans le jeu. Un poisson versé arrive quand même.
        if !refused && filled == Some(Fluid::Water) && self.world.generator().kind.dimension() == 1
        {
            let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(
                centre,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("fizz", centre, "", false, -1),
            );
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, before),
            );
            if wet.is_some() {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block_layer(pos.0, pos.1, pos.2, self.world.air, 1),
                );
            }
            if name != "water_bucket" {
                self.bucket_release(&name, pos);
            }
            if !creative {
                if let Some(id) = self.item_id("bucket") {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.replace_held(id);
                    }
                }
            }
            self.send_inventory(addr);
            self.show_held(addr);
            return true;
        }
        if refused || (state != before && !self.world.set(pos.0, pos.1, pos.2, state)) {
            self.send_inventory(addr);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, before),
            );
            return true;
        }
        if state != before {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, state),
                None,
            );
        }
        if let Some(wet) = wet {
            self.world.set_wet(pos.0, pos.1, pos.2, wet);
            let layer = if wet {
                self.world.generator().blocks.water
            } else {
                self.world.air
            };
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(pos.0, pos.1, pos.2, layer, 1),
                None,
            );
        }
        self.liquid_neighbours(pos);
        if name != "water_bucket" && filled == Some(Fluid::Water) {
            self.bucket_release(&name, pos);
        }
        // En survie, le seau change ; en créatif, il reste tel quel
        if !creative {
            if let Some(id) = self.item_id(give) {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.replace_held(id);
                }
            }
        }
        self.send_inventory(addr);
        self.show_held(addr);
        if self.cfg.debug {
            debug!(
                "{} : seau ({}) en {} {} {}",
                addr, name, pos.0, pos.1, pos.2
            );
        }
        true
    }

    /// Seau vide utilisé sans viser de bloc : la première source de liquide sur la ligne du
    /// regard (5 blocs au plus) est ramassée.
    fn bucket_in_air(&mut self, addr: &SocketAddr) {
        let Some((eye, pitch, yaw, item)) = self
            .clients
            .get(addr)
            .map(|c| (c.pos, c.pitch, c.yaw, c.inv.held()))
        else {
            return;
        };
        let empty_bucket = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(item.id))
            .map(|d| d.name == "minecraft:bucket")
            .unwrap_or(false);
        let Some(liquids) = self.liquids.as_ref() else {
            return;
        };
        if !empty_bucket || item.count == 0 {
            return;
        }
        let (p, y) = (pitch.to_radians(), yaw.to_radians());
        let dir = (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
        let mut hit = None;
        for i in 1..=50 {
            let d = i as f32 * 0.1;
            let b = (
                (eye.0 + dir.0 * d).floor() as i32,
                (eye.1 + dir.1 * d).floor() as i32,
                (eye.2 + dir.2 * d).floor() as i32,
            );
            let s = self.world.get(b.0, b.1, b.2);
            if let Some((_, depth)) = liquids.fluid(s) {
                if depth == 0 {
                    hit = Some(b);
                    break;
                }
            } else if s != self.world.air {
                break;
            }
        }
        if let Some(b) = hit {
            // Même chemin qu'un clic sur la face du dessus de la source
            self.use_bucket(addr, item.id, (b.0, b.1 + 1, b.2), 1);
        }
    }

    /// Un bloc peut-il être posé à la place de celui-ci (air, eau, lave) ?
    fn replaceable(&self, state: u32) -> bool {
        if state == self.world.air {
            return true;
        }
        match self.data.as_ref().and_then(|d| d.block_name(state)) {
            Some(n) => matches!(
                n,
                "minecraft:water"
                    | "minecraft:flowing_water"
                    | "minecraft:lava"
                    | "minecraft:flowing_lava"
                    | "minecraft:bubble_column"
            ),
            None => state == self.world.generator().blocks.water,
        }
    }

    /// Eau immobile (une source) : c'est elle qu'un bloc posé dedans peut garder.
    fn is_water_source(&self, state: u32) -> bool {
        match &self.data {
            Some(d) => match d.block_name(state) {
                Some("minecraft:bubble_column") => true,
                Some("minecraft:water" | "minecraft:flowing_water") => {
                    matches!(d.prop(state, "liquid_depth"), Some(Prop::Int(0)) | None)
                }
                _ => false,
            },
            None => state == self.world.generator().blocks.water,
        }
    }

    /// Le bloc peut-il contenir de l'eau, comme dans le jeu ?
    fn holds_water(&self, state: u32) -> bool {
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return false;
        };
        let n = name.trim_start_matches("minecraft:");
        if n.contains("double_slab") || n.ends_with("_double_slab") {
            return false;
        }
        const ENDS: [&str; 18] = [
            "_slab",
            "_stairs",
            "_fence",
            "_fence_gate",
            "_wall",
            "_trapdoor",
            "_sign",
            "_hanging_sign",
            "_coral",
            "_coral_fan",
            "glass_pane",
            "_bars",
            "lantern",
            "chain",
            "_candle",
            "_rod",
            "_grate",
            "_bud",
        ];
        ENDS.iter().any(|e| n.ends_with(e))
            || matches!(
                n,
                "ladder"
                    | "chest"
                    | "trapped_chest"
                    | "ender_chest"
                    | "scaffolding"
                    | "sea_pickle"
                    | "conduit"
                    | "candle"
                    | "hopper"
                    | "amethyst_cluster"
                    | "pointed_dripstone"
                    | "mangrove_roots"
                    | "heavy_core"
                    | "barrier"
                    | "copper_chain"
                    | "decorated_pot"
            )
    }

    /// Change un bloc, prévient l'eau et la lave voisines, et l'envoie à tout le monde.
    /// Un joueur change un bloc avec un objet sans en poser un vrai (houe, hache, pelle, rayon
    /// de miel, feu du briquet) : les plugins le voient comme une pose (`BlockPlaceEvent`, le
    /// bloc d'après), et peuvent la refuser. Sans cela, ces objets changeaient les blocs d'une
    /// zone protégée (plugin Area) où rien ne se pose. Refusé : le joueur retrouve le bloc et
    /// son inventaire. Vrai si le changement peut se faire.
    pub(super) fn player_alters_block(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        state: u32,
    ) -> bool {
        if !self.plugins.listens("BlockPlaceEvent") {
            return true;
        }
        let fields = vec![
            ("player", self.name_json(addr)),
            ("block", self.block_json(state, pos)),
        ];
        let out = self.fire("BlockPlaceEvent", fields);
        if !cancelled(&out) {
            return true;
        }
        let current = self.world.get(pos.0, pos.1, pos.2);
        self.send(
            addr,
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(pos.0, pos.1, pos.2, current),
        );
        self.send_inventory(addr);
        false
    }

    fn change_block(&mut self, pos: (i32, i32, i32), state: u32) {
        if self.world.set(pos.0, pos.1, pos.2, state) {
            self.liquid_neighbours(pos);
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, state),
                None,
            );
            if state == self.world.air {
                self.support_check(pos);
                self.portal_broken(pos);
            } else if state == self.world.generator().blocks.water {
                // (une algue cassée laisse de l'eau : ce qui reposait dessus tombe aussi)
                self.support_check(pos);
            }
        }
    }

    /// Coup de cloche : elle se balance dans le sens du regard du joueur et tinte, pour tous
    /// les joueurs des environs.
    fn ring_bell(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) {
        // Le jeu répète le clic tant que le bouton est tenu : un coup à la fois
        let now = self.tick;
        let looks = match self.clients.get_mut(addr) {
            Some(c) => {
                let gap = now.saturating_sub(c.last_toggle);
                c.last_toggle = now;
                if gap < 5 {
                    return;
                }
                placement::facing(c.yaw)
            }
            None => return,
        };
        // Sens du balancement, dans la numérotation du jeu : sud, ouest, nord, est
        let direction = match looks {
            placement::SOUTH => 0,
            placement::WEST => 1,
            placement::NORTH => 2,
            _ => 3,
        };
        let tag = crate::nbt::Tag::compound(vec![
            ("id", crate::nbt::Tag::string("Bell")),
            ("x", crate::nbt::Tag::Int(pos.0)),
            ("y", crate::nbt::Tag::Int(pos.1)),
            ("z", crate::nbt::Tag::Int(pos.2)),
            ("Ringing", crate::nbt::Tag::Byte(1)),
            ("Direction", crate::nbt::Tag::Int(direction)),
            ("Ticks", crate::nbt::Tag::Int(0)),
            ("isMovable", crate::nbt::Tag::Byte(1)),
        ]);
        let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        let swing = bedrock::block_actor_data(pos, &tag);
        let sound = bedrock::level_sound(bedrock::SOUND_BELL, at, "", false, -1);
        let animate = !self.refused_extras.contains(&bedrock::ID_BLOCK_ACTOR_DATA);
        let near: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 48.0 * 48.0
            })
            .map(|(a, _)| *a)
            .collect();
        for a in near {
            if animate {
                self.send(&a, bedrock::ID_BLOCK_ACTOR_DATA, &swing);
            }
            self.send(&a, bedrock::ID_LEVEL_SOUND_EVENT, &sound);
        }
    }

    /// Porte, trappe, portillon, levier ou bouton actionné par un clic.
    fn toggle_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) {
        // (porte, trappe, levier : un bruit pour les wardens)
        self.vibrations.push((
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
            Some(mobs::Prey::Player(*addr)),
            35,
        ));
        // Le jeu répète le clic tant que le bouton de la souris est tenu : un seul changement
        let now = self.tick;
        match self.clients.get_mut(addr) {
            Some(c) => {
                let gap = now.saturating_sub(c.last_toggle);
                c.last_toggle = now;
                if gap < 5 {
                    return;
                }
            }
            None => return,
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let looks = self
            .clients
            .get(addr)
            .map(|c| placement::facing(c.yaw))
            .unwrap_or(placement::NORTH);
        let (next, kind, other_half) = match &self.data {
            Some(d) => match placement::toggled(d, state) {
                Some((next, kind)) => {
                    let next = placement::gate_away(d, next, looks);
                    // Une porte : l'autre moitié suit
                    let other = match d.prop(state, "upper_block_bit") {
                        Some(Prop::Int(1)) => Some((pos.0, pos.1 - 1, pos.2)),
                        Some(Prop::Int(0)) => Some((pos.0, pos.1 + 1, pos.2)),
                        _ => None,
                    };
                    let other = other.and_then(|p| {
                        let s = self.world.get(p.0, p.1, p.2);
                        if d.block_name(s) != d.block_name(state) {
                            return None;
                        }
                        placement::toggled(d, s).map(|(n, _)| (p, n))
                    });
                    (next, kind, other)
                }
                None => return,
            },
            None => return,
        };
        self.change_block(pos, next);
        self.toggled_sound(pos, next);
        if let Some((p, n)) = other_half {
            self.change_block(p, n);
        }
        if kind == placement::Toggle::Momentary && self.releases.len() < 4096 {
            // Un bouton se relâche tout seul (une seconde et demie pour le bois, une pour la pierre)
            self.releases.push((self.tick + 30, pos, state));
        }
    }

    /// Relâche les boutons dont le délai est écoulé.
    fn release_buttons(&mut self) {
        if self.releases.is_empty() {
            return;
        }
        let now = self.tick;
        let due: Vec<((i32, i32, i32), u32)> = self
            .releases
            .iter()
            .filter(|r| r.0 <= now)
            .map(|r| (r.1, r.2))
            .collect();
        self.releases.retain(|r| r.0 > now);
        for (pos, rest) in due {
            // Seulement si le bouton est toujours là
            let current = self.world.get(pos.0, pos.1, pos.2);
            let same = self
                .data
                .as_ref()
                .map(|d| d.block_name(current) == d.block_name(rest))
                .unwrap_or(false);
            if same {
                self.change_block(pos, rest);
                self.toggled_sound(pos, rest);
            }
        }
    }

    /// Repère un jeu figé (plus aucun mouvement alors que la liaison tient).
    fn watch_freezes(&mut self) {
        let now = Instant::now();
        let mut frozen = Vec::new();
        for (addr, c) in self.clients.iter() {
            if c.protocol < 2225
                || c.inputs == 0
                || !(c.stage == Stage::Spawning || c.stage == Stage::InGame)
            {
                continue;
            }
            // Mort : sur l'écran de mort (ou encore dans le tchat), le jeu n'envoie plus de
            // mouvements jusqu'à « Réapparaître ». Ce n'est pas un jeu figé : il restait
            // connecté une minute, puis était coupé.
            if c.dead.is_some() {
                continue;
            }
            if now.duration_since(c.last_input) > self.cfg.freeze_after {
                frozen.push((*addr, c.inputs));
            }
        }
        for (addr, inputs) in frozen {
            warn!(
                "{} : le jeu s'est figé après {} mouvements — expérience {} ({})",
                addr,
                inputs,
                self.experiment,
                experiment_name(self.experiment)
            );
            // (Un gel ne dit rien de sa cause : ne plus en déduire que la liste d'objets est
            // fautive. Ce repli valait pour tout le serveur jusqu'au redémarrage et privait
            // tout le monde du menu créatif et des échanges après un simple jeu en pause.)
            if !self.experiment_locked && self.cfg.debug {
                self.experiment = (self.experiment + 1) % EXPERIMENTS;
                warn!("Prochaine connexion : expérience {} ({}). Relancez le jeu et reconnectez-vous.", self.experiment, experiment_name(self.experiment));
            }
            self.net_abort(&addr, "jeu figé");
            // (la coupure met quelques ticks à revenir du fil réseau : sans cela le même
            // avertissement était écrit à chaque tick d'ici là)
            if let Some(c) = self.clients.get_mut(&addr) {
                c.last_input = now;
            }
        }
    }

    /// Joueurs bloqués trop longtemps à une étape de la connexion : déconnectés.
    fn check_deadlines(&mut self) {
        let now = Instant::now();
        let late: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                let age = now.duration_since(c.connected_at);
                match c.stage {
                    Stage::Handshake | Stage::Login | Stage::Authenticating => age > LOGIN_DEADLINE,
                    Stage::Packs | Stage::Spawning => age > SPAWN_DEADLINE,
                    _ => false,
                }
            })
            .map(|(a, _)| *a)
            .collect();
        for a in late {
            self.violation(&a, "connexion trop lente");
        }
    }

    /// Le skin classique qui remplace un skin du créateur de personnage (`persona-skins:
    /// false`) : l'image de `persona-replacement`, sinon Steve ou Alex (selon ses bras) du pack
    /// du jeu, sinon un personnage gris.
    fn persona_stand_in(&mut self, own: &crate::player::Skin) -> crate::player::Skin {
        let file = self.cfg.persona_replacement.trim().to_string();
        let mut image = None;
        if !file.is_empty() {
            let path = self.cfg.root.join(&file);
            let png = std::fs::metadata(&path)
                .ok()
                .filter(|m| m.len() <= 2 * 1024 * 1024)
                .and_then(|_| std::fs::read(&path).ok());
            image = png.as_deref().and_then(crate::utils::image::decode);
            if image.is_none() {
                warn!(
                    "persona-replacement : {} introuvable ou illisible (PNG de 64 × 64 points attendu)",
                    path.display()
                );
            }
        }
        if image.is_none() {
            let textures = self.textures();
            let png = if own.wide_arms {
                textures.steve()
            } else {
                textures.alex().or_else(|| textures.steve())
            };
            image = png.and_then(|p| crate::utils::image::decode(&p));
        }
        own.persona_stand_in(image)
    }

    /// Suite du login une fois l'identité établie par un fil de travail.
    fn finish_login(&mut self, addr: SocketAddr, login: bedrock::Login, authenticated: bool) {
        if self.cfg.debug {
            // Modèle pour l'outil de capture : les données client d'un vrai jeu (skin, appareil).
            // Ce fichier reste sur cette machine.
            if let Some(payload) = login.client_jwt.split('.').nth(1) {
                let _ = std::fs::create_dir_all("logs");
                let _ = std::fs::write("logs/client-data.b64", payload);
            }
        }
        // Apparence du joueur, gardée pour la montrer aux autres (ignorée si elle est incohérente)
        let mut skin = crate::player::Skin::from_client_jwt(&login.client_jwt).map(Arc::new);
        // Skins du créateur de personnage refusés : un skin classique à la place
        if let Some(own) = skin
            .clone()
            .filter(|s| s.persona && !self.cfg.persona_skins)
        {
            skin = Some(Arc::new(self.persona_stand_in(&own)));
            info!(
                "Skin de {} : skin du créateur de personnage remplacé par un skin classique (persona-skins: false)",
                login.name
            );
        }
        if let Some(why) = skin.as_ref().and_then(|s| s.parts_refusal()) {
            info!(
                "Skin de {} : pas de pièces de skin possibles ({})",
                login.name, why
            );
        }
        if let Some(c) = self.clients.get_mut(&addr) {
            c.own_skin = skin.clone();
            c.skin = skin;
            c.lang = login.language.clone();
        }
        let lang = login.language.clone();
        let proto = self.clients.get(&addr).map(|c| c.protocol).unwrap_or(0);
        info!(
            "{} se connecte depuis {} (Bedrock {}, protocole {}, {})",
            login.name,
            addr,
            if login.game_version.is_empty() {
                crate::versions::name(proto)
            } else {
                &login.game_version
            },
            proto,
            if authenticated {
                "compte Xbox vérifié"
            } else {
                "non authentifié"
            }
        );
        // Compte Xbox vérifié : c'est lui, et non le pseudo, qui compte pour les listes (un
        // joueur qui prend l'ancien pseudo d'un opérateur ne devient pas opérateur)
        let xuid = Some(login.xuid.clone()).filter(|x| authenticated && !x.is_empty());
        if let Some(x) = &xuid {
            self.remember_account(&login.name, x);
        }
        let mut refusal = None;
        if let Some(text) = self.ban_refusal(&login.name, xuid.as_deref(), addr.ip(), &lang) {
            info!("{} refusé : banni", login.name);
            refusal = Some(text);
        }
        if refusal.is_none() && !self.is_whitelisted_as(&login.name, xuid.as_deref()) {
            info!("{} refusé : absent de la liste blanche", login.name);
            refusal = Some(crate::lang::tr(&lang, "login.whitelist", &[]));
        }
        if refusal.is_none() {
            let refused = crate::lang::tr(&lang, "login.refused", &[]);
            let out = self.fire(
                "PlayerLoginEvent",
                vec![
                    ("player", Json::Str(login.name.clone())),
                    ("kickMessage", Json::Str(refused.clone())),
                ],
            );
            if cancelled(&out) {
                refusal = Some(text_of(&out, "kickMessage", 256).unwrap_or(refused));
            }
        }
        // Même pseudo déjà en jeu, et les deux arrivent par le proxy : le proxy a déjà
        // remplacé l'ancienne session (compte Xbox vérifié identique), seule la fermeture
        // de l'ancienne liaison n'est pas encore arrivée ici. L'ancien joueur part.
        if refusal.is_none() && self.link.has(&addr) {
            let old = self
                .clients
                .iter()
                .find(|(a, c)| {
                    **a != addr
                        && c.name
                            .as_deref()
                            .map(|n| n.eq_ignore_ascii_case(&login.name))
                            .unwrap_or(false)
                })
                .map(|(a, _)| *a);
            if let Some(old) = old.filter(|o| self.link.has(o)) {
                info!(
                    "{} : remplacé par sa nouvelle connexion au proxy",
                    login.name
                );
                self.net_abort(&old, "remplacé par une nouvelle connexion du joueur");
                self.client_gone(old, None);
            }
        }
        let names = self.players();
        if refusal.is_none() && names.len() >= self.cfg.max_players as usize {
            refusal = Some(crate::lang::tr(&lang, "login.full", &[]));
        }
        // (comparés comme ops.txt et la liste blanche les comparent : « ÉRIC » et « éric »
        // sont le même joueur)
        let wanted = login.name.to_lowercase();
        if refusal.is_none() && names.iter().any(|n| n.to_lowercase() == wanted) {
            refusal = Some(crate::lang::tr(&lang, "login.name_taken", &[]));
        }
        if let Some(message) = refusal {
            info!(
                "{} : connexion refusée ({})",
                login.name,
                crate::log::clean(&message, 200)
            );
            self.kick(&addr, &message);
            return;
        }
        if let Some(c) = self.clients.get_mut(&addr) {
            c.name = Some(login.name.clone());
            // (le XUID d'un compte non vérifié n'est que ce que prétend le jeu : pas gardé)
            c.xuid = xuid.clone().unwrap_or_default();
            c.uuid = login.uuid;
            c.stage = Stage::Packs;
        }
        self.net_set_game_limits(&addr);
        self.update_pong();
        if self.link.hello(&addr).map(|h| h.transfer).unwrap_or(false) {
            // Venu d'un autre serveur du proxy : son jeu a déjà tout chargé
            self.transfer_in(&addr);
            return;
        }
        // (pas de chiffrement propre au jeu : la liaison NetherNet est déjà chiffrée par DTLS,
        // et l'offre de connexion prouve que le joueur possède la clé de son jeton)
        self.send_login_success(&addr, login.protocol);
    }

    /// Login accepté : début des packs de ressources.
    fn send_login_success(&mut self, addr: &SocketAddr, _protocol: i32) {
        self.send(
            addr,
            bedrock::ID_PLAY_STATUS,
            &bedrock::play_status(bedrock::STATUS_LOGIN_SUCCESS),
        );
        let info = bedrock::resource_packs_info(&self.packs, self.force_packs);
        if self.cfg.debug && !self.packs.is_empty() {
            let hex: String = info
                .iter()
                .take(200)
                .map(|b| format!("{:02x}", b))
                .collect();
            debug!(
                "{} : packs de ressources proposés ({} octets) — {}",
                addr,
                info.len(),
                hex
            );
        }
        self.send(addr, bedrock::ID_RESOURCE_PACKS_INFO, &info);
    }

    /// Traite les logins analysés et vérifiés en arrière-plan.
    fn poll_logins(&mut self) {
        while let Ok((addr, outcome)) = self.logins.results.try_recv() {
            self.logins.pending = self.logins.pending.saturating_sub(1);
            self.enter_home(&addr);
            let waiting = self
                .clients
                .get(&addr)
                .map(|c| c.stage == Stage::Authenticating)
                .unwrap_or(false);
            if !waiting {
                continue; // le client est parti entre-temps
            }
            match outcome {
                LoginOutcome::Accepted(login, authenticated) => {
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Login;
                    }
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.finish_login(addr, *login, authenticated)
                    }));
                    if res.is_err() {
                        error!(
                            "Erreur interne pendant le login de {} : joueur déconnecté",
                            addr
                        );
                        self.violation(&addr, "erreur interne");
                    }
                }
                LoginOutcome::Refused {
                    message,
                    log,
                    refresh_keys,
                } => {
                    if let Some(text) = log {
                        warn!("{} : {}", addr, text);
                    }
                    if refresh_keys {
                        if let Some(f) = &self.key_fetcher {
                            f.refresh();
                        }
                    }
                    self.kick(&addr, message);
                }
            }
        }
    }

    /// Paquet reçu d'un joueur : décodage, puis traitement selon l'étape de sa connexion.
    fn on_packet(&mut self, addr: SocketAddr, data: Vec<u8>) {
        let (stage, compression) = match self.clients.get(&addr) {
            Some(c) => (c.stage, c.compression),
            None => return,
        };
        if stage == Stage::Done {
            return;
        }
        // Quotas : nombre de lots et volume de données par seconde
        let now = Instant::now();
        if now.duration_since(self.global_window) >= Duration::from_secs(1) {
            self.global_window = now;
            self.global_bytes = 0;
        }
        if self.global_bytes > MAX_GLOBAL_BYTES_PER_SEC {
            return; // serveur saturé : on ignore plutôt que de ralentir tout le monde
        }
        let over = match self.clients.get_mut(&addr) {
            Some(c) => {
                if now.duration_since(c.window) >= Duration::from_secs(1) {
                    c.window = now;
                    c.batches = 0;
                    c.bad_batches = 0;
                    c.bytes = 0;
                }
                c.batches += 1;
                c.batches > MAX_BATCHES_PER_SEC
            }
            None => return,
        };
        if over {
            self.violation(&addr, "trop de paquets par seconde");
            return;
        }
        let max = if stage == Stage::Login {
            crate::transport::MAX_PACKET_LOGIN
        } else {
            crate::transport::MAX_PACKET_GAME
        };
        let batch: &[u8] = data.get(1..).unwrap_or(&[]);
        let packets = match bedrock::decode_batch(batch, compression, max) {
            Ok(p) => p,
            Err(why) => {
                // Un lot isolé illisible est ignoré (le déchiffrement est déjà fait, la suite
                // reste lisible) : un client qui rame peut en produire un. Plusieurs dans la même
                // seconde, c'est un client défaillant ou malveillant ; un lot trop gros (bombe de
                // décompression) déconnecte tout de suite.
                let bad = self.clients.get_mut(&addr).map(|c| {
                    c.bad_batches += 1;
                    c.bad_batches
                });
                let who = self
                    .clients
                    .get(&addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_else(|| addr.to_string());
                if bad.unwrap_or(0) > MAX_BAD_BATCHES_PER_SEC || why.contains("volumineu") {
                    warn!(
                        "{who} : lot illisible ({why}, {} octets reçus)",
                        batch.len()
                    );
                    self.violation(&addr, "paquet illisible ou trop volumineux");
                } else {
                    warn!(
                        "{who} : lot illisible ignoré ({why}, {} octets reçus)",
                        batch.len()
                    );
                }
                return;
            }
        };
        let size: usize = packets.iter().map(|(_, b)| b.len()).sum();
        self.global_bytes += size;
        let over = match self.clients.get_mut(&addr) {
            Some(c) => {
                c.bytes += size;
                c.bytes > MAX_BYTES_PER_SEC
            }
            None => return,
        };
        if over {
            self.violation(&addr, "trop de données par seconde");
            return;
        }
        for (id, body) in packets {
            let _t = timings::scope_with(|| format!("Paquet reçu n° {}{}", id, packet_label(id)));
            let stage = self
                .clients
                .get(&addr)
                .map(|c| c.stage)
                .unwrap_or(Stage::Done);
            if self.cfg.debug && id != 144 {
                if body.len() <= 48 {
                    let hex: String = body.iter().map(|b| format!("{:02x}", b)).collect();
                    debug!(
                        "[paquets] <- {} : id {} ({} octets) {}",
                        addr,
                        id,
                        body.len(),
                        hex
                    );
                } else {
                    debug!("[paquets] <- {} : id {} ({} octets)", addr, id, body.len());
                }
            }
            // Faux passage d'un transfert : le jeu confirme qu'il est dans l'autre dimension
            // (PlayerAction « changement terminé », ou fin de l'écran de chargement)
            if (id == bedrock::ID_PLAYER_ACTION || id == bedrock::ID_SERVERBOUND_LOADING_SCREEN)
                && self
                    .clients
                    .get(&addr)
                    .map(|c| c.transfer_wait.is_some())
                    .unwrap_or(false)
            {
                let done = if id == bedrock::ID_PLAYER_ACTION {
                    matches!(
                        bedrock::read_player_action(&body),
                        Some((_, bedrock::ACTION_DIMENSION_CHANGE_DONE))
                    )
                } else {
                    // (type 2 : fin de l'écran)
                    let mut pos = 0;
                    bedrock::read_vari32(&body, &mut pos) == Some(2)
                };
                if done {
                    self.transfer_settle(&addr);
                }
                continue;
            }
            if id == 156 {
                // PacketViolationWarning : le jeu signale qu'il n'a pas pu lire un de nos paquets.
                // C'est l'information la plus utile pour corriger le protocole : toujours journalisée.
                let mut pos = 0;
                let kind = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let severity = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let packet = bedrock::read_vari32(&body, &mut pos).unwrap_or(-99);
                let len = bedrock::read_varu32(&body, &mut pos).unwrap_or(0) as usize;
                let context = body.get(pos..pos.saturating_add(len)).unwrap_or(&[]);
                // Un vrai signalement nomme un paquet du protocole (numéro sur 10 bits) avec un
                // type et une gravité connus ; le reste est du bruit, ignoré.
                let plausible = (-1..=8).contains(&kind)
                    && (-1..=2).contains(&severity)
                    && (0..1024).contains(&packet);
                // (le jeu n'en envoie qu'un ou deux avant de partir : quelques lignes par
                // connexion au plus, pour qu'un client ne puisse pas remplir le journal)
                let log = match self.clients.get_mut(&addr) {
                    Some(c) if c.violations_logged < MAX_VIOLATIONS_LOGGED => {
                        c.violations_logged += 1;
                        true
                    }
                    _ => false,
                };
                if log {
                    let hex: String = body
                        .iter()
                        .take(160)
                        .map(|b| format!("{:02x}", b))
                        .collect();
                    warn!(
                        "{} : le jeu n'a pas pu lire le paquet {} envoyé par le serveur (type {}, gravité {}) : {}",
                        addr,
                        packet,
                        kind,
                        severity,
                        crate::log::clean(&String::from_utf8_lossy(context), 300)
                    );
                    warn!("{} : détail brut : {}", addr, hex);
                }
                if !plausible {
                    continue;
                }
                if let Some(c) = self.clients.get_mut(&addr) {
                    c.reported_error = true;
                }
                // Les replis qui suivent valent pour tout le serveur : il faut que deux adresses
                // différentes signalent le même paquet, ou un opérateur authentifié (ou le mode
                // mise au point). Sinon, n'importe quel client pourrait couper la liste des
                // joueurs, les animaux ou les objets au sol pour tout le monde.
                let reporters = {
                    let set = self.violation_reporters.entry(packet).or_default();
                    if set.len() < 64 {
                        set.insert(addr.ip());
                    }
                    set.len()
                };
                let confirmed = reporters >= 2
                    || self.cfg.debug
                    || (self.cfg.xbox_auth && self.is_op(&self.name_at(&addr)));
                if !confirmed {
                    if log {
                        warn!("{} : signalement noté ; le repli pour le paquet {} attend qu'un autre joueur le confirme.", addr, packet);
                    }
                    continue;
                }
                if packet == bedrock::ID_PLAYER_LIST as i32
                    && self.plugin_skins_shown
                    && !self.plugin_skins_refused
                {
                    // Le plus probable : un skin de plugin que le jeu n'accepte pas. Ils sont
                    // retirés, et la liste des joueurs continue pour tout le monde.
                    self.plugin_skins_refused = true;
                    warn!("Le jeu a refusé la liste des joueurs alors qu'un plugin avait changé un skin : les skins et capes des plugins sont retirés et ne seront plus employés.");
                    let changed: Vec<i64> = self
                        .clients
                        .values_mut()
                        .filter(|c| c.skin != c.own_skin)
                        .map(|c| {
                            c.skin = c.own_skin.clone();
                            c.plugin_skin = None;
                            c.plugin_cape = None;
                            c.skin_parts.clear();
                            c.id
                        })
                        .collect();
                    let npcs: Vec<i64> = self
                        .npcs
                        .values_mut()
                        .filter_map(|n| n.skin.take().map(|_| n.id))
                        .collect();
                    for id in changed.into_iter().chain(npcs) {
                        self.show_again(id);
                    }
                } else if packet == bedrock::ID_PLAYER_LIST as i32 && !self.player_list_refused {
                    self.player_list_refused = true;
                    warn!("La liste des joueurs (noms et skins) est refusée par le jeu : elle n'est plus envoyée. Les joueurs peuvent se reconnecter ; ils garderont l'apparence par défaut.");
                }
                if packet == bedrock::ID_MOB_EQUIPMENT as i32 && !self.equip_refused {
                    self.equip_refused = true;
                    warn!("L'objet tenu par les autres joueurs est refusé par le jeu : il n'est plus envoyé. Reconnectez-vous.");
                }
                if packet == bedrock::ID_ANIMATE as i32 && !self.animate_refused {
                    self.animate_refused = true;
                    warn!("Le geste du bras des autres joueurs est refusé par le jeu : il n'est plus envoyé. Reconnectez-vous.");
                }
                if packet == bedrock::ID_MOVE_ACTOR_ABSOLUTE as i32 && !self.move_actor_refused {
                    self.move_actor_refused = true;
                    warn!("Le déplacement des autres joueurs est refusé par le jeu : il est désactivé. Les joueurs peuvent se reconnecter ; ils se verront, immobiles.");
                }
                if packet == bedrock::ID_ADD_ACTOR as i32 && !self.mobs_refused {
                    // Signalé une fois. Les animaux ne sont plus supprimés : un seul jeu d'une
                    // autre version faisait disparaître ceux de tout le monde.
                    self.mobs_refused = true;
                    warn!("Les animaux sont refusés par le jeu de ce joueur (version {}) : signalez-le avec cette ligne.", crate::versions::name(self.clients.get(&addr).map(|c| c.protocol).unwrap_or(0)));
                }
                if packet == bedrock::ID_ADD_PLAYER as i32 && !self.add_player_refused {
                    // Sans ce repli, chaque arrivée d'un second joueur déconnecterait tout le monde
                    self.add_player_refused = true;
                    warn!("L'apparition des autres joueurs est refusée par le jeu : elle est désactivée. Les joueurs peuvent se reconnecter et jouer, mais ne se verront pas.");
                }
                let from_give = packet == 49
                    && self
                        .clients
                        .get(&addr)
                        .map(|c| c.inv_touched && c.protocol >= 2225)
                        .unwrap_or(false);
                let relayed = packet >= 0 && self.captured(&addr, packet as u32).is_some();
                if relayed {
                    self.refused_captured.insert(packet as u32);
                    warn!("Le paquet {} relevé auprès du serveur officiel a été refusé par le jeu : Basalt reprend sa propre version. Reconnectez-vous.", packet);
                } else if from_give && self.item_net_ids {
                    self.item_net_ids = false;
                    warn!("Inventaire refusé avec les numéros de pile : ils ne seront plus envoyés. Reconnectez-vous.");
                } else if from_give {
                    warn!("L'objet donné par « give » a été refusé par le jeu : son format reste à corriger.");
                } else if packet == 162 {
                    self.items_level = self.items_level.saturating_sub(1);
                    warn!("Liste d'objets refusée : retour à la liste vide pour les prochaines connexions.");
                } else if packet >= 0
                    && bedrock_extra(packet as u32)
                    && self.refused_extras.insert(packet as u32)
                {
                    warn!("Le paquet {} ne sera plus envoyé aux prochaines connexions. Reconnectez-vous.", packet);
                } else if (packet as u32 == bedrock::ID_ADD_ITEM_ACTOR
                    || packet as u32 == bedrock::ID_TAKE_ITEM_ACTOR)
                    && !self.drops_refused
                {
                    self.drops_refused = true;
                    self.ground.clear();
                    for c in self.clients.values_mut() {
                        c.items_seen.clear();
                    }
                    warn!("Les objets au sol sont refusés par le jeu : le butin ira de nouveau directement dans l'inventaire.");
                } else if [
                    bedrock::ID_ACTOR_EVENT,
                    bedrock::ID_SET_ACTOR_MOTION,
                    bedrock::ID_RESPAWN,
                    bedrock::ID_DEATH_INFO,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    bedrock::ID_MOB_EFFECT,
                ]
                .contains(&(packet as u32))
                    && self.refused_extras.insert(packet as u32)
                {
                    warn!("Le paquet {} (vie, mort ou sons) est refusé par le jeu : il n'est plus envoyé.", packet);
                }
                if packet == 122 && self.cfg.debug && !self.experiment_locked {
                    self.experiment = 0;
                    warn!(
                        "Liste de biomes refusée. Prochaine connexion : expérience {} ({}).",
                        self.experiment,
                        experiment_name(self.experiment)
                    );
                }
                continue;
            }
            // Mise au point : tout ce que le jeu envoie en dehors du mouvement, du chat et des
            // commandes (400 lignes au plus par joueur)
            if self.cfg.debug && stage == Stage::InGame && !matches!(id, 144 | 9 | 77) {
                if let Some(c) = self.clients.get_mut(&addr) {
                    if c.trace_left > 0 {
                        c.trace_left -= 1;
                        let hex: String = body
                            .iter()
                            .take(110)
                            .map(|b| format!("{:02x}", b))
                            .collect();
                        debug!(
                            "[trace] {} : paquet {} ({} octets) {}",
                            addr,
                            id,
                            body.len(),
                            hex
                        );
                    }
                }
            }
            match (stage, id) {
                (Stage::Handshake, bedrock::ID_REQUEST_NETWORK_SETTINGS) => {
                    let proto = match body.get(..4) {
                        Some(b) => i32::from_be_bytes([b[0], b[1], b[2], b[3]]),
                        None => return,
                    };
                    if proto < self.cfg.min_protocol || proto > self.cfg.max_protocol {
                        info!(
                            "{} : protocole {} refusé (acceptés : {} à {})",
                            addr, proto, self.cfg.min_protocol, self.cfg.max_protocol
                        );
                        let status = if proto < self.cfg.min_protocol {
                            bedrock::STATUS_CLIENT_OUTDATED
                        } else {
                            bedrock::STATUS_SERVER_OUTDATED
                        };
                        self.send(
                            &addr,
                            bedrock::ID_PLAY_STATUS,
                            &bedrock::play_status(status),
                        );
                        self.net_close(&addr, Duration::from_millis(1500));
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.stage = Stage::Done;
                        }
                        return;
                    }
                    if self.cfg.debug {
                        debug!(
                            "{} : client Bedrock {} (protocole {})",
                            addr,
                            crate::versions::name(proto),
                            proto
                        );
                    }
                    self.send(
                        &addr,
                        bedrock::ID_NETWORK_SETTINGS,
                        &bedrock::network_settings(crate::versions::features(proto)),
                    );
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.compression = true;
                        c.protocol = proto;
                        c.stage = Stage::Login;
                    }
                }
                (Stage::Login, bedrock::ID_LOGIN) => {
                    // L'analyse du login et la vérification des signatures (environ 2 ms)
                    // sont confiées aux autres cœurs : la boucle principale ne s'arrête pas.
                    if self.logins.pending >= MAX_PENDING_LOGINS {
                        self.kick(
                            &addr,
                            "Le serveur est très sollicité. Réessayez dans un instant.",
                        );
                        return;
                    }
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let job = LoginJob {
                        addr,
                        body,
                        keys: self.auth_keys.clone(),
                        xbox_auth: self.cfg.xbox_auth,
                        // Joueur simulé : depuis cette machine, et par NetherNet seulement si son
                        // offre est arrivée sans identité Xbox (sinon c'est un vrai jeu local)
                        local_bot: ((self.cfg.local_bots && addr.ip().is_loopback())
                            || self.bot_sessions.contains_key(&addr))
                            && self
                                .nether
                                .as_ref()
                                .map(|n| !n.has(&addr) || n.bound_cpk(&addr).is_none())
                                .unwrap_or(true),
                        now,
                        bound_cpk: self.nether.as_ref().and_then(|n| n.bound_cpk(&addr)),
                        trusted: self
                            .link
                            .hello(&addr)
                            .map(|h| (h.name.clone(), h.xuid.clone(), h.authenticated)),
                    };
                    if self.logins.jobs.send(job).is_err() {
                        self.kick(&addr, "Connexion impossible pour le moment.");
                        return;
                    }
                    self.logins.pending += 1;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Authenticating;
                    }
                    return;
                }
                // Le client répond deux fois : « j'ai tous les packs », puis « terminé ».
                // Le jeu demande un morceau d'un pack
                (Stage::Packs, bedrock::ID_RESOURCE_PACK_CHUNK_REQUEST) => {
                    // Chaque morceau (128 Ko) est compressé à l'envoi : un client qui en redemande
                    // sans fin ferait tourner la compression sur la boucle principale. Deux
                    // téléchargements complets sont permis (une reprise après une coupure).
                    let allowed = self
                        .packs
                        .iter()
                        .map(|p| p.chunk_count())
                        .sum::<u32>()
                        .saturating_mul(2)
                        .saturating_add(8);
                    let over = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.pack_chunks += 1;
                            c.pack_chunks > allowed
                        }
                        None => return,
                    };
                    if over {
                        self.violation(&addr, "trop de morceaux de packs demandés");
                        return;
                    }
                    // Le jeu demande souvent tous les morceaux d'un coup : les envoyer tous
                    // remplirait sa file d'envoi plus vite qu'il ne la vide (et la liaison
                    // serait coupée). Ils partent au fil des ticks (voir pack_upload_tick).
                    if let Some(request) = bedrock::read_pack_chunk_request(&body) {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.pack_queue.push_back(request);
                        }
                    }
                    continue;
                }
                // Sans pack, le client répond deux fois : « j'ai tous les packs », puis « terminé ».
                // Avec des packs, il peut d'abord les demander, ou les refuser.
                (Stage::Packs, bedrock::ID_RESOURCE_PACK_RESPONSE) => {
                    let (n, id, features) = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.pack_responses = c.pack_responses.saturating_add(1);
                            (
                                c.pack_responses,
                                c.id,
                                crate::versions::features(c.protocol),
                            )
                        }
                        None => return,
                    };
                    let stack_first = if self.packs.is_empty() {
                        n == 1
                    } else {
                        let (status, wanted) = bedrock::read_pack_response(&body)
                            .unwrap_or((bedrock::PACKS_HAVE_ALL, Vec::new()));
                        if self.cfg.debug {
                            let hex: String = body
                                .iter()
                                .take(120)
                                .map(|b| format!("{:02x}", b))
                                .collect();
                            debug!("{} : réponse aux packs de ressources : état {}, demandés {:?} — {}", addr, status, wanted, hex);
                        }
                        match status {
                            // Refusés. S'ils sont obligatoires, le joueur ne peut pas entrer ;
                            // sinon il entre sans, comme s'il n'y en avait pas
                            bedrock::PACKS_REFUSED if self.force_packs => {
                                self.kick(
                                    &addr,
                                    "Ce serveur demande d'accepter ses packs de ressources.",
                                );
                                continue;
                            }
                            bedrock::PACKS_REFUSED => {
                                info!(
                                    "{} joue sans les packs de ressources (refusés par son jeu)",
                                    self.name_at(&addr)
                                );
                                if let Some(c) = self.clients.get_mut(&addr) {
                                    c.without_packs = true;
                                }
                                true
                            }
                            bedrock::PACKS_SEND => {
                                // Annonce de chaque pack demandé ; le jeu réclame ensuite ses morceaux
                                let announces: Vec<Vec<u8>> = self
                                    .packs
                                    .iter()
                                    .filter(|p| {
                                        wanted.is_empty()
                                            || wanted.iter().any(|w| {
                                                *w == p.wire_id()
                                                    || w.to_lowercase().starts_with(&p.uuid)
                                            })
                                    })
                                    .map(bedrock::resource_pack_data_info)
                                    .collect();
                                for announce in announces {
                                    self.send(
                                        &addr,
                                        bedrock::ID_RESOURCE_PACK_DATA_INFO,
                                        &announce,
                                    );
                                }
                                continue;
                            }
                            bedrock::PACKS_COMPLETED => false,
                            _ => true,
                        }
                    };
                    // Les packs sont réglés (reçus ou refusés) : plus rien à envoyer
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.pack_queue.clear();
                    }
                    if stack_first {
                        let none = self
                            .clients
                            .get(&addr)
                            .map(|c| c.without_packs)
                            .unwrap_or(false);
                        let stack = bedrock::resource_pack_stack(
                            if none { &[] } else { &self.packs },
                            self.force_packs,
                            &self.cfg.experiments.clone(),
                        );
                        self.send(&addr, bedrock::ID_RESOURCE_PACK_STACK, &stack);
                        continue;
                    }
                    let (spawn, yaw, pitch) = self.place_for_spawn(&addr);
                    let game_rules = crate::utils::gamerules::encode(&self.game_rules(), true);
                    let player_properties = crate::player::properties::sync_packet();
                    let start = bedrock::start_game(&bedrock::StartGame {
                        game_rules: &game_rules,
                        player_properties: player_properties.as_deref(),
                        entity_id: id,
                        difficulty: self.cfg.difficulty.id(),
                        gamemode: self
                            .clients
                            .get(&addr)
                            .map(|c| c.mode.bedrock_id())
                            .unwrap_or(0),
                        position: spawn,
                        rotation: (pitch, yaw),
                        world_name: &self.cfg.world_name.clone(),
                        game_version: &self.cfg.game_version.clone(),
                        seed: self.world.generator().seed,
                        flat: self.world.generator().kind == crate::world::generator::Kind::Flat,
                        dimension: self.world.generator().kind.dimension(),
                        spawn: self.spawn,
                        features,
                        custom_blocks: &self.custom_blocks.clone(),
                        op: self.is_op(&self.name_at(&addr)),
                        experiments: &self.cfg.experiments.clone(),
                    });
                    if features.jigsaw_before_start {
                        self.send(
                            &addr,
                            bedrock::ID_JIGSAW_STRUCTURE_DATA,
                            &bedrock::jigsaw_structure_data(),
                        );
                    }
                    if features.voxel_shapes {
                        self.send(&addr, bedrock::ID_VOXEL_SHAPES, &bedrock::voxel_shapes());
                    }
                    self.send(&addr, bedrock::ID_START_GAME, &start);
                    if self.cfg.debug {
                        debug!(
                            "{} : envoi du monde, variante de chunks {} ({})",
                            addr,
                            self.chunk_variant,
                            bedrock::chunk_variant_name(self.chunk_variant)
                        );
                    }
                    let exp = if features.chunk_biome_update_flag {
                        self.experiment
                    } else {
                        0
                    };
                    if features.chunk_biome_update_flag {
                        if exp != 0 {
                            warn!("{} : expérience {} : {}", addr, exp, experiment_name(exp));
                        }
                    }
                    if !experiment_skips_items(exp) {
                        let level = if features.editor_migration_version {
                            self.items_level
                        } else {
                            0
                        };
                        // Objets créés par les plugins : ajoutés à la liste du jeu
                        let custom: Vec<(String, i16, i32, Option<Vec<u8>>)> =
                            match (&self.data, level) {
                                (Some(d), 2)
                                    if crate::item::custom::any()
                                        || crate::block::custom::any() =>
                                {
                                    let blocks: Vec<String> =
                                        self.custom_blocks.iter().map(|(n, _)| n.clone()).collect();
                                    d.items
                                        .iter()
                                        .filter(|i| {
                                            i.id >= crate::item::custom::FIRST_ID
                                                || blocks.contains(&i.name)
                                        })
                                        .map(|i| {
                                            (i.name.clone(), i.id, i.version, i.components.clone())
                                        })
                                        .collect()
                                }
                                _ => Vec::new(),
                            };
                        let extended = if custom.is_empty() {
                            None
                        } else {
                            let list: Vec<(&str, i16, i32, Option<&[u8]>)> = custom
                                .iter()
                                .map(|(n, id, v, c)| (n.as_str(), *id, *v, c.as_deref()))
                                .collect();
                            self.captured(&addr, bedrock::ID_ITEM_REGISTRY)
                                .and_then(|body| bedrock::item_registry_append(&body, &list))
                        };
                        let sent = match extended {
                            Some(body) => {
                                self.send(&addr, bedrock::ID_ITEM_REGISTRY, &body);
                                true
                            }
                            None => self.send_captured(&addr, bedrock::ID_ITEM_REGISTRY),
                        };
                        let registry = match (level, &self.data) {
                            _ if sent => Vec::new(),
                            (2, Some(d)) => {
                                let list: Vec<(&str, i16, i32, Option<&[u8]>)> = d
                                    .items
                                    .iter()
                                    .map(|i| {
                                        (i.name.as_str(), i.id, i.version, i.components.as_deref())
                                    })
                                    .collect();
                                bedrock::item_registry_full(&list)
                            }
                            (0, _) => bedrock::item_registry(),
                            _ => bedrock::item_registry_basic(),
                        };
                        if !registry.is_empty() {
                            self.send(&addr, bedrock::ID_ITEM_REGISTRY, &registry);
                        }
                    }
                    match exp {
                        0 => {
                            if !self.send_captured(&addr, bedrock::ID_BIOME_DEFINITION_LIST) {
                                self.send(
                                    &addr,
                                    bedrock::ID_BIOME_DEFINITION_LIST,
                                    &bedrock::biome_definition_list(),
                                )
                            }
                        }
                        _ => self.send(
                            &addr,
                            bedrock::ID_BIOME_DEFINITION_LIST,
                            &bedrock::biome_definition_list_plains(),
                        ),
                    }
                    if !experiment_skips_state(exp) {
                        self.send_player_state(&addr, features, false);
                    }
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.stage = Stage::Spawning;
                    }
                }
                (Stage::Spawning, bedrock::ID_REQUEST_CHUNK_RADIUS)
                | (Stage::InGame, bedrock::ID_REQUEST_CHUNK_RADIUS) => {
                    let mut pos = 0;
                    let asked = bedrock::read_vari32(&body, &mut pos).unwrap_or(4);
                    let radius = asked.max(1).min(self.cfg.view_distance);
                    self.send(
                        &addr,
                        bedrock::ID_CHUNK_RADIUS_UPDATED,
                        &bedrock::chunk_radius_updated(radius),
                    );
                    if !self.clients.contains_key(&addr) {
                        return;
                    }
                    let first = match self.clients.get_mut(&addr) {
                        Some(c) => !std::mem::replace(&mut c.chunks_sent, true),
                        None => return,
                    };
                    if first {
                        // Autour de l'endroit où le joueur apparaît
                        let at = self
                            .clients
                            .get(&addr)
                            .map(|c| c.pos)
                            .unwrap_or((0.5, 0.0, 0.5));
                        let center = ((at.0.floor() as i32) >> 4, (at.2.floor() as i32) >> 4);
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.zone = (
                                at.0.floor() as i32,
                                at.1.floor() as i32,
                                at.2.floor() as i32,
                            );
                        }
                        self.send(
                            &addr,
                            bedrock::ID_CHUNK_PUBLISHER_UPDATE,
                            &bedrock::chunk_publisher_update(
                                at.0.floor() as i32,
                                at.1.floor() as i32,
                                at.2.floor() as i32,
                                (radius as u32 + 1) * 16,
                            ),
                        );
                        // Du centre vers l'extérieur, pour que le sol sous le joueur arrive d'abord.
                        // Les chunks partent au fil de leur génération (voir send_queued_chunks).
                        let coords = Self::chunks_around(center, radius);
                        for (x, z) in &coords {
                            self.world.prepare(*x, *z);
                        }
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.radius = radius;
                            c.center = center;
                            c.loaded.clear();
                            c.delivered.clear();
                            c.queue = coords.into_iter().collect();
                        }
                        // Le signal d'apparition part quand tout le terrain initial est envoyé
                        // (voir send_queued_chunks) : le joueur doit apparaître dans un monde chargé.
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.spawn_pending = true;
                        }
                    }
                }
                (Stage::Spawning, bedrock::ID_PLAYER_AUTH_INPUT)
                | (Stage::InGame, bedrock::ID_PLAYER_AUTH_INPUT) => {
                    let parsed = bedrock::read_input(&body);
                    // Accroupi (8) et en course (20) : état annoncé par le jeu à chaque mouvement
                    let moves = bedrock::input_flags(&body);
                    let mut posture = (moves.contains(&8), moves.contains(&20));
                    // (42 et 43 : le jeu annonce qu'il s'envole, puis qu'il se pose)
                    if moves.contains(&42) || moves.contains(&43) {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            c.flying = moves.contains(&42);
                        }
                    }
                    // (32 et 33 : le jeu commence à planer en élytres, cesse de planer)
                    self.glide_input(&addr, &moves);
                    let mut changed_posture = None;
                    // (31 : le jeu annonce le début d'un saut)
                    let jumped = moves.contains(&31)
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.stage == Stage::InGame)
                            .unwrap_or(false);
                    let was_sneaking = self.clients.get(&addr).map(|c| c.sneaking).unwrap_or(false);
                    if let Some(c) = self.clients.get_mut(&addr) {
                        // La course se lit à ses débuts (25) et à ses fins (26), comme la nage :
                        // la touche relâchée, le joueur court encore tant qu'il avance. La suivre
                        // à la touche faisait croire au serveur qu'il marchait, et sa vitesse
                        // était alors ramenée à celle de la marche.
                        posture.1 = if moves.contains(&26) {
                            false
                        } else {
                            posture.1 || moves.contains(&25) || c.sprinting
                        };
                        // Affamé (6 de faim ou moins), on ne court pas : le jeu arrête la course
                        // de lui-même sans toujours le dire, et la garder ici la lui imposait
                        // (vitesse de course renvoyée) même touche relâchée
                        if c.mode.takes_damage()
                            && c.data.as_ref().map(|d| d.food <= 6.0).unwrap_or(false)
                        {
                            posture.1 = false;
                        }
                        // (29 et 30 : le jeu commence à nager, cesse de nager)
                        if moves.contains(&29) {
                            c.swimming = true;
                        }
                        // (lâcher la touche de sprint ne fait pas cesser de nager : seul le jeu le dit)
                        if moves.contains(&30) {
                            c.swimming = false;
                        }
                        if (c.sneaking, c.sprinting) != posture && c.stage == Stage::InGame {
                            if posture.0 && !c.sneaking {
                                c.sneak_since = self.tick;
                            }
                            c.sneaking = posture.0;
                            c.sprinting = posture.1;
                            changed_posture = Some(c.id);
                        }
                    }
                    // Les plugins : le joueur s'accroupit ou se relève, il saute
                    if changed_posture.is_some()
                        && posture.0 != was_sneaking
                        && self.plugins.listens("PlayerToggleSneakEvent")
                    {
                        self.fire(
                            "PlayerToggleSneakEvent",
                            vec![
                                ("player", self.name_json(&addr)),
                                ("sneaking", Json::Bool(posture.0)),
                            ],
                        );
                    }
                    if jumped && self.plugins.listens("PlayerJumpEvent") {
                        self.fire("PlayerJumpEvent", vec![("player", self.name_json(&addr))]);
                    }
                    // S'accroupir en selle : on descend
                    if changed_posture.is_some()
                        && posture.0
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.riding.is_some())
                            .unwrap_or(false)
                    {
                        self.dismount(&addr);
                    }
                    // Un jeu qui a déjà reçu sa vitesse du serveur (effet de rapidité ou de
                    // lenteur) l'attend à chaque changement d'allure, sprint compris
                    if changed_posture.is_some()
                        && self
                            .clients
                            .get(&addr)
                            .map(|c| c.speed_managed)
                            .unwrap_or(false)
                    {
                        self.sync_speed(&addr);
                    }
                    if let Some(id) = changed_posture {
                        // Les joueurs qui le voient reçoivent sa nouvelle posture
                        let using = self.clients.get(&addr).map(Self::using_flag).unwrap_or(0);
                        let flags = Self::remote_flags(posture.0, posture.1) | using;
                        let packet = bedrock::set_actor_flags(id as u64, flags);
                        let viewers: Vec<SocketAddr> = self
                            .clients
                            .iter()
                            .filter(|(a, c)| **a != addr && c.visible.contains(&id))
                            .map(|(a, _)| *a)
                            .collect();
                        for viewer in viewers {
                            self.send(&viewer, bedrock::ID_SET_ACTOR_DATA, &packet);
                        }
                    }
                    self.sync_blocking(&addr);
                    let debug = self.cfg.debug;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.inputs += 1;
                        c.last_input = Instant::now();
                        if debug && c.inputs % 100 == 0 {
                            if let Some(i) = &parsed {
                                debug!("{} : position envoyée par le jeu : {:.2} {:.2} {:.2} ({} mouvements)", addr, i.pos.0, i.pos.1, i.pos.2, c.inputs);
                            }
                        }
                        if debug && c.inputs == 1 {
                            let hex: String =
                                body.iter().take(64).map(|b| format!("{:02x}", b)).collect();
                            debug!(
                                "{} : premier paquet de mouvement reçu (après la sonde {}, lisible : {}, {} octets) {}",
                                addr,
                                c.probe,
                                parsed.is_some(),
                                body.len(),
                                hex
                            );
                        }
                    }
                    // (position des pieds avant ce mouvement : point de départ du premier
                    // PlayerMoveEvent, où le renvoyer si un plugin l'annule)
                    let before = self
                        .clients
                        .get(&addr)
                        .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2));
                    if let Some(input) = parsed {
                        let _t = timings::scope("Mouvement — déplacement (contrôle, chute)");
                        self.on_move(&addr, input);
                    }
                    // Les plugins : le joueur a changé de bloc (jamais plus souvent : un
                    // événement par mouvement reçu en ferait vingt par seconde et par joueur)
                    if self.plugins.listens("PlayerMoveEvent") {
                        let step = self
                            .clients
                            .get_mut(&addr)
                            .filter(|c| c.stage == Stage::InGame && c.joined)
                            .and_then(|c| {
                                let feet = (c.pos.0, c.pos.1 - EYE, c.pos.2);
                                let block = (
                                    feet.0.floor() as i32,
                                    feet.1.floor() as i32,
                                    feet.2.floor() as i32,
                                );
                                let from = c.event_pos.or(before);
                                (from.map(|f| {
                                    (f.0.floor() as i32, f.1.floor() as i32, f.2.floor() as i32)
                                }) != Some(block))
                                .then(|| {
                                    c.event_pos = Some(feet);
                                    (from.unwrap_or(feet), feet)
                                })
                            });
                        if let Some((from, to)) = step {
                            let at = |p: (f32, f32, f32)| {
                                Json::Obj(vec![
                                    ("x".into(), Json::Num(p.0 as f64)),
                                    ("y".into(), Json::Num(p.1 as f64)),
                                    ("z".into(), Json::Num(p.2 as f64)),
                                ])
                            };
                            let out = self.fire(
                                "PlayerMoveEvent",
                                vec![
                                    ("player", self.name_json(&addr)),
                                    ("from", at(from)),
                                    ("to", at(to)),
                                ],
                            );
                            // Annulé (entrée interdite dans une zone, par exemple) : le joueur
                            // revient là d'où il venait, comme sur PocketMine
                            if cancelled(&out) {
                                if let Some(c) = self.clients.get_mut(&addr) {
                                    c.event_pos = Some(from);
                                }
                                self.teleport(&addr, (from.0, from.1 + EYE, from.2));
                            }
                        }
                    }
                    if self.cfg.debug {
                        // Mise au point : gestes sur les blocs (35) et demandes d'objets (36) joints au mouvement
                        let flags = bedrock::input_flags(&body);
                        // … et chaque changement des drapeaux du mouvement (début d'un geste, d'un repas)
                        if let Some(c) = self.clients.get_mut(&addr) {
                            if c.trace_left > 0 && c.trace_flags != flags {
                                c.trace_left -= 1;
                                c.trace_flags = flags.clone();
                                let hex: String = body
                                    .iter()
                                    .skip(32)
                                    .take(160)
                                    .map(|b| format!("{:02x}", b))
                                    .collect();
                                debug!(
                                    "[trace] {} : mouvement, drapeaux {:?} ({} octets) {}",
                                    addr,
                                    flags,
                                    body.len(),
                                    hex
                                );
                            }
                        }
                        if flags.contains(&35) && !flags.contains(&34) && !flags.contains(&36) {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if c.gesture_logged < 12 {
                                    c.gesture_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .skip(32)
                                        .take(120)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : minage, drapeaux {:?}, lu comme {:?} ({} octets) {}",
                                        addr,
                                        flags,
                                        bedrock::read_block_actions(&body),
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                        if flags.contains(&34) || flags.contains(&36) {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if c.gesture_logged < 12 {
                                    c.gesture_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .skip(32)
                                        .take(300)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : mouvement avec gestes, drapeaux {:?} ({} octets) {}",
                                        addr,
                                        flags,
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                    }
                    {
                        let _t = timings::scope("Mouvement — minage");
                        self.on_mining(&addr, &body);
                    }
                    if bedrock::input_has_interaction(&body) {
                        let _t = timings::scope("Mouvement — clic sur un bloc");
                        // Lecture directe, puis recherche du geste par la position du joueur qu'il
                        // contient : avec un outil en main, le début du geste varie.
                        let player = self
                            .clients
                            .get(&addr)
                            .map(|c| c.pos)
                            .unwrap_or((0.0, 0.0, 0.0));
                        let close = |u: &bedrock::BlockUse| {
                            (u.pos.0 as f32 - player.0).abs() < 9.0
                                && (u.pos.1 as f32 - player.1).abs() < 9.0
                                && (u.pos.2 as f32 - player.2).abs() < 9.0
                        };
                        let block_use = bedrock::read_block_use(&body)
                            .filter(|u| close(u))
                            .or_else(|| bedrock::read_use_item_in_input(&body, player));
                        if self.cfg.debug {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                if block_use.is_none() && c.unread_logged < 8 {
                                    c.unread_logged += 1;
                                    let hex: String = body
                                        .iter()
                                        .take(400)
                                        .map(|b| format!("{:02x}", b))
                                        .collect();
                                    debug!(
                                        "{} : interaction reçue, lue comme {:?} ({} octets) {}",
                                        addr,
                                        block_use,
                                        body.len(),
                                        hex
                                    );
                                }
                            }
                        }
                        if let Some(u) = block_use {
                            self.on_block_use(&addr, u);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_TEXT) => self.on_chat(&addr, &body),
                // LecternUpdate : une page tournée sur un lutrin
                (Stage::InGame, 125) => self.on_lectern_update(&addr, &body),
                // PositionTrackingDBClientRequest : où mène une boussole de magnétite
                (Stage::InGame, 154) => self.on_tracking_request(&addr, &body),
                (Stage::InGame, books::ID_BOOK_EDIT) => self.on_book_edit(&addr, &body),
                (Stage::InGame, maps::ID_MAP_REQUEST) => self.on_map_request(&addr, &body),
                // PlayerToggleCrafterSlotRequest
                (Stage::InGame, 306) => self.on_crafter_slot(&addr, &body),
                (Stage::InGame, 77) => self.on_command_request(&addr, &body),
                (Stage::InGame, command_blocks::ID_COMMAND_BLOCK_UPDATE) => {
                    self.on_command_block_update(&addr, &body)
                }
                (Stage::InGame, pick::ID_BLOCK_PICK_REQUEST) => self.on_block_pick(&addr, &body),
                (Stage::InGame, bedrock::ID_MOB_EQUIPMENT) => {
                    if let (Some(slot), Some(c)) = (
                        bedrock::read_selected_slot(&body),
                        self.clients.get_mut(&addr),
                    ) {
                        // (changer d'objet abandonne le repas en cours)
                        if c.inv.selected != slot {
                            c.eating = None;
                        }
                        c.inv.selected = slot;
                    }
                    self.show_held(&addr);
                }
                (Stage::InGame, bedrock::ID_ANIMATE) => {
                    // Geste du bras (frapper, miner, poser) : montré aux joueurs qui le voient,
                    // au plus quatre fois par seconde
                    let now = self.tick;
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.last_gesture = now;
                    }
                    let relayed = match self.clients.get_mut(&addr) {
                        Some(c)
                            if !self.animate_refused && now.saturating_sub(c.last_swing) >= 5 =>
                        {
                            c.last_swing = now;
                            // (la fin du paquet sert de modèle pour l'animation du réveil)
                            if let Some(tail) = bedrock::animate_tail(&body) {
                                c.animate_tail = tail;
                            }
                            bedrock::relay_arm_swing(&body, c.id).map(|p| (c.id, p))
                        }
                        _ => None,
                    };
                    if let Some((id, packet)) = relayed {
                        let viewers: Vec<SocketAddr> = self
                            .clients
                            .iter()
                            .filter(|(a, c)| **a != addr && c.visible.contains(&id))
                            .map(|(a, _)| *a)
                            .collect();
                        for viewer in viewers {
                            self.send(&viewer, bedrock::ID_ANIMATE, &packet);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_INTERACT) => {
                    if bedrock::read_open_inventory(&body) {
                        self.on_open_inventory(&addr);
                    } else if body.first() == Some(&3) {
                        // Descendre de sa monture
                        self.dismount(&addr);
                    }
                }
                (Stage::InGame, bedrock::ID_MOVE_ACTOR_ABSOLUTE) => {
                    self.on_rider_move(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_BLOCK_ACTOR_DATA) => self.on_sign_text(&addr, &body),
                (Stage::InGame, bedrock::ID_CONTAINER_CLOSE) => {
                    self.on_close_container(&addr, &body)
                }
                (Stage::InGame, forms::ID_FORM_RESPONSE) => self.on_form_response(&addr, &body),
                (Stage::InGame, bedrock::ID_ITEM_STACK_REQUEST) => {
                    self.on_stack_request(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_attack(&body).is_some() =>
                {
                    // Coup porté à un autre joueur
                    if let Some((target, action)) = bedrock::read_attack(&body) {
                        // Un PNJ cliqué ou frappé : aux plugins d'en faire quelque chose
                        if let Some(npc) = self
                            .npcs
                            .values()
                            .find(|n| n.id as u64 == target)
                            .map(|n| n.name.clone())
                        {
                            let how = if bedrock::is_attack(action) {
                                "attack"
                            } else {
                                "interact"
                            };
                            self.fire(
                                "NpcInteractEvent",
                                vec![
                                    ("player", self.name_json(&addr)),
                                    ("npc", Json::Str(npc)),
                                    ("action", Json::Str(how.to_string())),
                                ],
                            );
                        } else if bedrock::is_attack(action) {
                            self.on_attack(&addr, target);
                        } else if action == 0
                            && !self.clients.get(&addr).is_some_and(|c| {
                                c.joined && c.dead.is_none() && !c.mode.is_spectator()
                            })
                        {
                            // (mort ou spectateur : il ne nourrit, ne monte ni n'attache rien)
                        } else if action == 0 {
                            // Clic droit sur une créature : les plugins d'abord (PNJ, coffre…),
                            // qui peuvent empêcher ce que fait le jeu
                            // Clic droit sur une entité : nourrir, tondre, traire un animal,
                            // détacher les laisses d'un nœud
                            // (wagonnet à coffre, porte-armure : mêmes conditions que pour
                            // les frapper — à portée, pas spectateur, plugins consultés)
                            let fixture = self
                                .fixture_pos(target as i64)
                                .filter(|_| !self.boats.contains_key(&(target as i64)));
                            if let Some(at) = fixture {
                                if !self.may_touch_fixture(&addr, at) {
                                    return;
                                }
                            }
                            // (objet désactivé : ni laisse, ni étiquette, ni seau, ni selle…)
                            if self.held_disabled(&addr) {
                                return;
                            }
                            if !self.creature_interact(&addr, target as i64)
                                && !self.knot_clicked(target as i64)
                                && !self.mount_boat(&addr, target as i64)
                                && !self.open_cart(&addr, target as i64)
                                && !self.mount_cart(&addr, target as i64)
                                && !self.use_stand(&addr, target as i64)
                            {
                                self.interact_mob(&addr, target as i64);
                            }
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_world_drop(&body).is_some() =>
                {
                    // Objet jeté avec la touche « lâcher » (Q)
                    if let Some(d) = bedrock::read_world_drop(&body) {
                        self.on_key_drop(&addr, d);
                    }
                }
                // Le jeu annonce qu'il s'en va : la liaison est fermée tout de suite, sans
                // attendre qu'elle s'éteigne d'elle-même
                (Stage::InGame, bedrock::ID_DISCONNECT) => self.net_close(&addr, Duration::ZERO),
                (Stage::InGame, bedrock::ID_ACTOR_EVENT) => self.relay_eating(&addr, &body),
                (Stage::InGame, bedrock::ID_LEVEL_SOUND_EVENT) => {
                    self.relay_hit_sound(&addr, &body)
                }
                (Stage::InGame, bedrock::ID_PLAYER_ACTION) => {
                    match bedrock::read_player_action(&body) {
                        Some((_, bedrock::ACTION_RESPAWN)) => self.respawn(&addr),
                        Some((_, bedrock::ACTION_STOP_SLEEPING)) => self.wake(&addr),
                        _ => {}
                    }
                }
                (Stage::InGame, bedrock::ID_ITEM_FRAME_DROP_ITEM) => {
                    // Le joueur frappe un cadre : l'élytre d'un navire de l'End en tombe
                    if let Some(pos) = bedrock::read_item_frame_drop(&body) {
                        // Les plugins de protection ont leur mot à dire, comme pour un clic
                        // sur le bloc : sans cela, on vidait les cadres d'une zone protégée
                        let near = self.clients.get(&addr).is_some_and(|c| {
                            (c.pos.0 - pos.0 as f32 - 0.5).powi(2)
                                + (c.pos.1 - pos.1 as f32 - 0.5).powi(2)
                                + (c.pos.2 - pos.2 as f32 - 0.5).powi(2)
                                <= 8.0 * 8.0
                        });
                        if !near
                            || !self.block_event("block_click", &addr, pos)
                            || self.interact_cancelled(&addr, pos)
                        {
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.decor_seen.remove(&pos);
                            }
                            return;
                        }
                        // (un cadre garni par un joueur, sinon celui d'un navire de l'End)
                        if !self.knock_item_frame(&addr, pos) {
                            self.take_from_frame(&addr, pos);
                        }
                    }
                }
                (Stage::InGame, bedrock::ID_RESPAWN) => {
                    // Le joueur a cliqué sur « Réapparaître »
                    if bedrock::read_respawn_state(&body) == Some(bedrock::RESPAWN_CLIENT_READY) {
                        self.respawn(&addr);
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION)
                    if bedrock::read_item_gesture(&body).is_some() =>
                {
                    // Geste fait avec l'objet tenu, sans viser de bloc
                    match bedrock::read_item_gesture(&body) {
                        Some(bedrock::ItemGesture::ClickAir) => {
                            // Mort (écran de réapparition) ou spectateur : aucun objet ne sert.
                            // Le jeu ne l'envoie pas ; un client modifié, si, et chaque objet
                            // ne vérifiait pas l'état du joueur (manger, enfiler, pêcher…)
                            let able = self.clients.get(&addr).is_some_and(|c| {
                                c.joined && c.dead.is_none() && !c.mode.is_spectator()
                            });
                            if !able {
                                self.send_inventory(&addr);
                            } else if self.held_disabled(&addr) {
                                // (objet désactivé : rien ne se passe)
                            } else if self.item_use_cancelled(&addr) {
                                self.send_inventory(&addr);
                            } else if self.equip_held(&addr) {
                                // (l'armure tenue en main est enfilée)
                            } else if self.use_rod(&addr) {
                                // (la canne lance son bouchon, ou le relève)
                            } else if self.throw_potion(&addr) || self.throw_item(&addr) {
                                // (la potion, la fiole d'expérience ou la charge de vent est partie)
                            } else if self.use_rocket(&addr)
                                || self.use_empty_map(&addr)
                                || self.use_bundle(&addr)
                            {
                                // (fusée en plein vol plané : le joueur est poussé)
                            } else if self.use_held_long(&addr) {
                                // (longue-vue portée à l'œil, corne de chèvre qui sonne)
                            } else if self.draw_bow(&addr) {
                                // (l'arc se bande : la flèche part quand le bouton est relâché)
                            } else if !self.eat_in_air(&addr) && !self.boost_mount(&addr) {
                                // (manger, accélérer sa monture, remplir un seau à une source)
                                self.bucket_in_air(&addr);
                            }
                        }
                        Some(bedrock::ItemGesture::Release) => {
                            if !self.release_bow(&addr) && !self.stop_using(&addr) {
                                self.stop_eating(&addr)
                            }
                        }
                        None => {}
                    }
                }
                (Stage::InGame, bedrock::ID_INVENTORY_TRANSACTION) => {
                    // Une transaction par bloc posé, y compris quand le clic droit reste appuyé
                    let player = self
                        .clients
                        .get(&addr)
                        .map(|c| c.pos)
                        .unwrap_or((0.0, 0.0, 0.0));
                    // La lecture directe peut se tromper quand la transaction commence par des
                    // objets (seau rempli ou vidé…) : un bloc hors de portée du joueur est
                    // écarté au profit de la lecture de secours, qui se cale sur sa position.
                    let in_reach = |u: &bedrock::BlockUse| {
                        let (x, y, z) = u.pos;
                        u.action == 1
                            || ((x as f32 - player.0).abs() < 9.0
                                && (y as f32 - player.1).abs() < 9.0
                                && (z as f32 - player.2).abs() < 9.0)
                    };
                    let block_use = bedrock::read_use_item(&body)
                        .filter(|u| in_reach(u))
                        .or_else(|| bedrock::read_use_item_scan(&body, player));
                    if self.cfg.debug {
                        if let Some(c) = self.clients.get_mut(&addr) {
                            // Les transactions longues (avec des objets) sont les plus instructives
                            if body.len() > 60 && c.interactions_logged < 40 {
                                c.interactions_logged += 1;
                                let hex: String = body
                                    .iter()
                                    .take(260)
                                    .map(|b| format!("{:02x}", b))
                                    .collect();
                                debug!(
                                    "{} : transaction reçue, lue comme {:?} ({} octets) {}",
                                    addr,
                                    block_use,
                                    body.len(),
                                    hex
                                );
                            }
                        }
                    }
                    if let Some(u) = block_use {
                        if u.action == 0 {
                            self.brush_block(&addr);
                            self.brush_at(&addr, u.pos);
                            // Herbe cliquée : comme dans le jeu, le bloc posé la remplace (au
                            // lieu de se mettre devant, où le jeu ne l'attend pas : il
                            // dessinait alors un second bloc que lui seul voyait)
                            let clicked = self.world.get(u.pos.0, u.pos.1, u.pos.2);
                            let over_grass = clicked != self.world.air
                                && !self.replaceable(clicked)
                                && self.placeable_over(clicked);
                            let target = if over_grass {
                                Some(u.pos)
                            } else {
                                bedrock::place_target(u.pos, u.face)
                            };
                            let now = self.tick;
                            if let Some(c) = self.clients.get_mut(&addr) {
                                c.last_click = Some((u.pos, now));
                            }
                            if !self.block_event("block_click", &addr, u.pos)
                                || self.interact_cancelled(&addr, u.pos)
                            {
                                // Refusé par un plugin : le joueur retrouve son inventaire et le bloc d'origine
                                self.send_inventory(&addr);
                                if let Some((x, y, z)) = target {
                                    let current = self.world.get(x, y, z);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(x, y, z, current),
                                    );
                                }
                            } else if self.on_interact(&addr, u.pos) {
                                let now = self.tick;
                                let (first, holds_block) = match self.clients.get_mut(&addr) {
                                    Some(c) => {
                                        let first = now.saturating_sub(c.last_interact) >= 6;
                                        c.last_interact = now;
                                        (first, !c.inv.held().is_empty())
                                    }
                                    None => (false, false),
                                };
                                // Si le jeu a quand même dessiné un bloc contre celui-ci, on le
                                // lui retire : le serveur n'a rien posé
                                if let (Some(target), true) = (target, holds_block) {
                                    let current = self.world.get(target.0, target.1, target.2);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(
                                            target.0, target.1, target.2, current,
                                        ),
                                    );
                                    if first {
                                        self.send_inventory(&addr);
                                    }
                                }
                            } else if !self.held_is_disabled(&addr)
                                && ((self.clients.get(&addr).is_some_and(|c| c.mode.can_build())
                                    && (self.place_stand(&addr, u.pos, u.face)
                                        || self.hang_painting(&addr, u.pos, u.face)))
                                    || self.launch_rocket(&addr, u.pos, u.face))
                            {
                                // Porte-armure ou tableau : une entité, pas un bloc
                            } else if let Some(target) = target {
                                // Le jeu répète le clic à chaque tick tant que le bouton est tenu.
                                // Juste après avoir ouvert une porte, le clic suivant traverse
                                // l'ouverture et viserait un autre bloc : comme dans le jeu, on
                                // ne pose rien pendant un court instant après une interaction.
                                let just_interacted = self
                                    .clients
                                    .get(&addr)
                                    .map(|c| self.tick.saturating_sub(c.last_interact) < 6)
                                    .unwrap_or(false);
                                if just_interacted {
                                    // Le jeu a déjà dessiné le bloc de son côté : on le lui retire
                                    self.send_inventory(&addr);
                                    let current = self.world.get(target.0, target.1, target.2);
                                    self.send(
                                        &addr,
                                        bedrock::ID_UPDATE_BLOCK,
                                        &bedrock::update_block(
                                            target.0, target.1, target.2, current,
                                        ),
                                    );
                                } else {
                                    if !self.grow_patch(&addr, u.pos) {
                                        let before = self.world.get(target.0, target.1, target.2);
                                        self.on_place(&addr, target, u.face, u.click);
                                        // (plante de deux blocs remplacée : son autre moitié part avec elle)
                                        if over_grass
                                            && self.world.get(target.0, target.1, target.2)
                                                != before
                                        {
                                            self.clear_other_half_of(target, before);
                                        }
                                    }
                                }
                            }
                        } else if u.action == 1 {
                            // Clic dans le vide : un seau vide peut viser une source d'eau ou de lave ;
                            // en selle sur un cochon, la carotte sur un bâton l'accélère
                            if !self.eat_in_air(&addr) && !self.boost_mount(&addr) {
                                self.bucket_in_air(&addr);
                            }
                        }
                    }
                }
                (Stage::Spawning, bedrock::ID_SET_LOCAL_PLAYER_INITIALIZED) => {
                    // (le proxy apprend que le joueur est arrivé : transfert réussi)
                    self.arriving.remove(&addr);
                    if self.link.has(&addr) {
                        self.link.control(&addr, &crate::proxy_link::Control::Ready);
                    }
                    let name = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            c.stage = Stage::InGame;
                            c.joined = true;
                            c.name.clone().unwrap_or_default()
                        }
                        None => return,
                    };
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.probe_tick = self.tick;
                    }
                    // Chargement (ou initialisation) du joueur, puis les plugins ont la main
                    self.load_player(&addr);
                    let fresh = self
                        .clients
                        .get(&addr)
                        .map(|c| c.first_visit)
                        .unwrap_or(false);
                    self.emit("load", &[LVal::Player(name.clone()), LVal::Bool(fresh)]);
                    self.send_attributes(&addr, true);
                    // Les effets qu'il avait en partant reprennent où ils en étaient
                    let kept: Vec<i32> = self
                        .clients
                        .get_mut(&addr)
                        .and_then(|c| c.data.as_mut())
                        .map(|d| std::mem::take(&mut d.effects))
                        .unwrap_or_default();
                    // (un instant plus tard : son jeu n'affiche pas un effet reçu pendant qu'il charge ;
                    // sa vie et sa faim lui sont redonnées au même moment, pour la même raison)
                    let selected = self
                        .clients
                        .get(&addr)
                        .and_then(|c| c.data.as_ref())
                        .map(|d| d.selected.min(8))
                        .unwrap_or(0);
                    if let Some(c) = self.clients.get_mut(&addr) {
                        c.returning = kept;
                        c.resync_at = self.tick + 40;
                        // Il retrouve en main la case qu'il avait en partant
                        c.inv.selected = selected as _;
                    }
                    self.send(
                        &addr,
                        bedrock::ID_PLAYER_HOTBAR,
                        &bedrock::player_hotbar(selected as u32),
                    );
                    self.show_held(&addr);
                    if self
                        .clients
                        .get(&addr)
                        .map(|c| c.inv_touched)
                        .unwrap_or(false)
                    {
                        self.send_inventory(&addr);
                    }
                    let shown = self
                        .clients
                        .get(&addr)
                        .and_then(|c| c.data.as_ref())
                        .map(|d| d.display_name.clone())
                        .unwrap_or_else(|| name.clone());
                    info!("{} a rejoint la partie", name);
                    let default = crate::lang::tr("", "player.joined", &[shown.as_str()]);
                    let mut message = default.clone();
                    let out = self.fire(
                        "PlayerJoinEvent",
                        vec![
                            ("player", Json::Str(name.clone())),
                            ("joinMessage", Json::Str(message.clone())),
                        ],
                    );
                    if let Some(m) = text_of(&out, "joinMessage", 512) {
                        message = m;
                    }
                    // (inchangé par un plugin : chacun le lit dans sa langue)
                    if message == default {
                        self.broadcast_tr("player.joined", std::slice::from_ref(&shown));
                    } else if !message.is_empty() {
                        self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
                    }
                    self.send_commands(&addr);
                }
                _ => {}
            }
        }
    }

    /// Événements réseau : connexion, paquet, déconnexion.
    fn on_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Connected(addr) => {
                if self.cfg.debug {
                    debug!("{} : connexion réseau établie", addr);
                }
                // Transport de test : la limite de connexions par adresse s'y applique aussi
                // (NetherNet l'applique dès la demande d'entrée)
                let nether = self.nether.as_ref().map(|n| n.has(&addr)).unwrap_or(false);
                if !nether
                    && self.clients.keys().filter(|a| a.ip() == addr.ip()).count()
                        >= self.cfg.max_per_ip
                {
                    self.net_abort(&addr, "trop de connexions depuis cette adresse");
                    return;
                }
                self.clients.insert(
                    addr,
                    Client {
                        plugin_inv: std::sync::Mutex::new(None),
                        plugin_open: None,
                        stage: Stage::Handshake,
                        compression: false,
                        name: None,
                        xuid: String::new(),
                        scale: 1.0,
                        event_pos: None,
                        protocol: 0,
                        connected_at: Instant::now(),
                        window: Instant::now(),
                        batches: 0,
                        bad_batches: 0,
                        bytes: 0,
                        id: self.next_id,
                        pack_responses: 0,
                        without_packs: false,
                        chunks_sent: false,
                        joined: false,
                        pos: self.spawn_point(),
                        center: (0, 0),
                        zone: (i32::MIN, 0, 0),
                        radius: 0,
                        loaded: HashSet::new(),
                        delivered: HashSet::new(),
                        queue: VecDeque::new(),
                        pitch: 0.0,
                        yaw: 0.0,
                        head_yaw: 0.0,
                        moved_tick: 0,
                        shown_look: (0.0, 0.0, 0.0),
                        inputs: 0,
                        inv: PlayerWindows::new(),
                        inv_touched: false,
                        mode: GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival),
                        dead: None,
                        hurt_at: 0,
                        falling: false,
                        grounded: true,
                        flying: false,
                        allow_flight: false,
                        sneak_since: 0,
                        shield_off_until: 0,
                        shown_blocking: false,
                        screen_tick: 0,
                        fall_peak: None,
                        last_toggle: 0,
                        last_interact: 0,
                        last_click: None,
                        sneaking: false,
                        sprinting: false,
                        swimming: false,
                        lang: String::new(),
                        shown_under: false,
                        immobile: false,
                        score_tag: String::new(),
                        player_props: Vec::new(),
                        contact_at: None,
                        in_wall: 0,
                        frozen: 0,
                        recipes_sent: false,
                        recipe_key: 0,
                        skin: None,
                        last_swing: 0,
                        last_gesture: 0,
                        transfer_pending: None,
                        shown_held: None,
                        shown_off: None,
                        shown_armor: [(0, 0, 0); 4],
                        drawing: None,
                        effects: Vec::new(),
                        burn_until: 0,
                        returning: Vec::new(),
                        own_skin: None,
                        plugin_skin: None,
                        plugin_cape: None,
                        skin_parts: Vec::new(),
                        uuid: None,
                        resync_at: 0,
                        air: 300,
                        threw_at: 0,
                        armor_at: 0,
                        armor_asked_at: 0,
                        armor_before: [0; 4],
                        station: None,
                        enchant_options: Vec::new(),
                        enchant_for: inventory::ItemStack::EMPTY,
                        enchant_seed: 0,
                        enchant_next: 0,
                        using_until: 0,
                        horn_at: 0,
                        gliding: false,
                        rocket_until: 0,
                        vel: (0.0, 0.0, 0.0),
                        speed_managed: false,
                        told_off_at: 0,
                        rested_at: self.world_time(),
                        hurt_amount: 0.0,
                        chat_window: Instant::now(),
                        chat_count: 0,
                        interactions_logged: 0,
                        unread_logged: 0,
                        gesture_logged: 0,
                        last_input: Instant::now(),
                        spawn_pending: false,
                        spawn_quick: 0,
                        transfer_wait: None,
                        in_portal: 0,
                        chunk_next: 0,
                        chunk_sent: 0,
                        chunk_ready: std::collections::BTreeMap::new(),
                        probe: 0,
                        probe_tick: 0,
                        synced_tick: 0,
                        synced_mid: 0,
                        synced_far: 0,
                        ring_counts: (0, 0, 0),
                        saturation: 5.0,
                        exhaustion: 0.0,
                        food_timer: 0,
                        eating: None,
                        eating_what: (0, 0),
                        beds_seen: HashSet::new(),
                        decor_seen: HashSet::new(),
                        pistons_seen: HashSet::new(),
                        pairs_seen: HashSet::new(),
                        pairs_stale: HashSet::new(),
                        sleeping: None,
                        slept_at: 0,
                        mining: None,
                        punched_at: 0,
                        hit_sound_at: 0,
                        sign_edit: None,
                        animate_tail: Vec::new(),
                        trace_left: 400,
                        trace_flags: Vec::new(),
                        corrections: 0,
                        visible: HashSet::new(),
                        listed: HashMap::new(),
                        items_seen: HashSet::new(),
                        mobs_seen: HashSet::new(),
                        riding: None,
                        data: None,
                        first_visit: false,
                        reported_error: false,
                        violations_logged: 0,
                        pack_chunks: 0,
                        pack_queue: VecDeque::new(),
                    },
                );
                self.next_id += 1;
                // Venu du proxy : déjà au login, avec le numéro d'entité que le proxy lui a donné
                if !self.link_connected(&addr) {
                    return;
                }
                self.emit("connect", &[LVal::Str(addr.ip().to_string())]);
            }
            NetEvent::Packet(addr, data) => self.on_packet(addr, data),
            NetEvent::Disconnected(addr, fault) => self.client_gone(addr, fault),
        }
    }

    /// Départ d'un client : sauvegarde du joueur, annonce, événements des plugins.
    fn client_gone(&mut self, addr: SocketAddr, fault: Option<&'static str>) {
        let _t = timings::scope("Départ d'un joueur (sauvegarde, annonce)");
        self.arriving.remove(&addr);
        self.homes.remove(&addr);
        self.forget_forms(&addr);
        // Écran ouvert au départ : ce que tenait la souris et ce qui restait dans la grille de
        // fabrication ou un atelier retourne dans le sac avant la sauvegarde (sinon c'était
        // perdu), et un inventaire de plugin est fermé
        if self.clients.get(&addr).is_some_and(|c| c.joined) {
            self.reset_screen(&addr);
        }
        // (ses perles en vol ne téléporteront personne d'autre sur cette adresse)
        self.drop_pearls(&addr);
        if let Some(c) = self.clients.remove(&addr) {
            if c.joined {
                *self
                    .leaves
                    .entry(fault.unwrap_or("parti de lui-même (liaison fermée par le joueur)"))
                    .or_insert(0) += 1;
            }
            // En selle : la monture est libérée
            if let Some(mob) = c.riding {
                self.release_mount(mob, c.id);
            }
            // Mise au point : le jeu est parti de lui-même juste après l'apparition
            // (écran d'erreur « Block ») : on passe à l'expérience suivante.
            if self.cfg.debug
                && !self.experiment_locked
                && fault.is_none()
                && c.protocol >= 2225
                && c.inputs > 0
                && c.inputs < 400
                && (c.stage == Stage::Spawning || c.stage == Stage::InGame)
            {
                warn!(
                    "{} : le jeu s'est déconnecté après {} mouvements — expérience {} ({})",
                    addr,
                    c.inputs,
                    self.experiment,
                    experiment_name(self.experiment)
                );
                self.experiment = (self.experiment + 1) % EXPERIMENTS;
                warn!(
                    "Prochaine connexion : expérience {} ({}).",
                    self.experiment,
                    experiment_name(self.experiment)
                );
            }
            // Sur un serveur public, des inconnus sondent le port sans arrêt : seuls les
            // joueurs identifiés sont signalés hors mise au point
            if !c.joined && fault.is_none() && (self.cfg.debug || c.name.is_some()) {
                let step = match c.stage {
                    Stage::Handshake => "avant l'annonce de sa version",
                    Stage::Login => "après les réglages réseau, avant le login",
                    Stage::Authenticating => "pendant la vérification du login",
                    Stage::Packs => "pendant l'échange des packs de ressources",
                    Stage::Spawning => "pendant le chargement du monde",
                    Stage::InGame => "en jeu",
                    Stage::Done => "après un refus du serveur",
                };
                debug!(
                    "{} ({}) : connexion terminée {}",
                    c.name.as_deref().unwrap_or("client non identifié"),
                    addr,
                    step
                );
            }
            if let Some(reason) = fault {
                warn!(
                    "{} ({}) déconnecté par sécurité : {}",
                    c.name.as_deref().unwrap_or("client non identifié"),
                    addr,
                    reason
                );
            }
            if let (true, Some(n)) = (c.joined, &c.name) {
                self.store_player(&c);
                let shown = c
                    .data
                    .as_ref()
                    .map(|d| d.display_name.clone())
                    .unwrap_or_else(|| n.clone());
                info!("{} a quitté la partie", n);
                // (ce qu'il cachait, et le fait d'être caché, ne survivent pas à son départ)
                let key = n.to_lowercase();
                self.hidden_from.remove(&key);
                self.vanished.remove(&key);
                let default = crate::lang::tr("", "player.left", &[shown.as_str()]);
                let mut message = default.clone();
                let reason = fault
                    .map(|f| f.to_string())
                    .unwrap_or_else(|| "Déconnexion".into());
                let out = self.fire(
                    "PlayerQuitEvent",
                    vec![
                        ("player", Json::Str(n.clone())),
                        ("quitMessage", Json::Str(message.clone())),
                        ("quitReason", Json::Str(reason)),
                    ],
                );
                if let Some(m) = text_of(&out, "quitMessage", 512) {
                    message = m;
                }
                if message == default {
                    self.broadcast_tr("player.left", std::slice::from_ref(&shown));
                } else if !message.is_empty() {
                    self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
                }
            }
            let name = c.name.map(LVal::Str).unwrap_or(LVal::Nil);
            self.update_pong();
            self.emit("disconnect", &[LVal::Str(addr.ip().to_string()), name]);
        }
    }

    /// Commande de la console (ou d'un plugin).
    pub fn command(&mut self, line: &str) {
        let out = self.fire(
            "ServerCommandEvent",
            vec![(
                "command",
                Json::Str(line.trim().trim_start_matches('/').to_string()),
            )],
        );
        if cancelled(&out) {
            return;
        }
        let changed = text_of(&out, "command", 1024);
        let line = changed.as_deref().unwrap_or(line);
        let line = line.trim().trim_start_matches('/');
        // « /op Enzo » est accepté comme « op Enzo » : l'habitude du jeu
        let mut parts = line.trim().trim_start_matches('/').split_whitespace();
        let name = match parts.next() {
            Some(n) => n.to_lowercase(),
            None => return,
        };
        let args: Vec<&str> = parts.collect();
        match name.as_str() {
            "stop" => {
                info!("Arrêt du serveur…");
                self.running = false;
            }
            // Pour essayer le rapport de plantage (crashdumps/) : arrête le serveur sur une
            // erreur interne volontaire, après l'enregistrement de secours
            "debug-crash" => panic!("plantage demandé depuis la console (debug-crash)"),
            "help" | "aide" | "?" => {
                info!("Commandes disponibles :");
                info!("  help      affiche cette aide");
                info!("  list      joueurs connectés");
                info!("  give      give <joueur> <objet> [quantité] : donne des objets");
                info!("  status    charge du serveur (ticks/s, trafic)");
                info!("  plugins   plugins chargés");
                info!("  reload    recharge les plugins");
                info!("  op        op <joueur> : donne le rang d'opérateur (deop pour le retirer, ops pour la liste)");
                info!("  whitelist whitelist on | off | add <joueur> | remove <joueur> | list | reload");
                info!("  motd      affiche ou change le nom du serveur");
                info!("  version   version du serveur");
                info!("  timings   timings on | off | reset | report : mesure où passe le temps du serveur");
                info!("  stop      arrête le serveur");
                for (n, d, p) in self.plugins.commands() {
                    info!("  {:<9} {} [{}]", n, d, p);
                }
            }
            "give" => {
                let wanted = args.get(1).copied().unwrap_or("stone");
                let count: u16 = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(64).clamp(1, 2304);
                let id = match (args.is_empty(), self.item_id(wanted)) {
                    (false, Some(id)) => id,
                    _ => {
                        info!("Usage : give <joueur> <objet> [quantité] — exemple : give Alex diamond_pickaxe 1");
                        if !args.is_empty() {
                            info!("Objet inconnu : {}", wanted);
                        }
                        return;
                    }
                };
                let target = self
                    .clients
                    .iter()
                    .find(|(_, c)| c.stage == Stage::InGame && c.name.as_deref().map(|n| n.eq_ignore_ascii_case(args[0])).unwrap_or(false))
                    .map(|(a, c)| (*a, c.protocol));
                match target {
                    Some((addr, protocol)) if protocol >= 2225 => {
                        if self.add_item(&addr, id, count) {
                            info!("{} × {} donnés à {}", count, wanted, args[0]);
                        } else {
                            info!("Inventaire de {} plein : tout n'a pas pu être donné.", args[0]);
                        }
                    }
                    Some(_) => info!("Ce joueur utilise une version du jeu trop ancienne pour cette commande."),
                    None => info!("Joueur introuvable : {}", args[0]),
                }
            }
            "list" => {
                let p = self.players();
                info!("{}/{} joueur(s) : {}", p.len(), self.cfg.max_players, p.join(", "));
            }
            "status" | "tps" => self.run_vanilla(None, "status", &[]),
            "backup" => self.backup_command(),
            "apitoken" => {
                // Renouvelle les deux jetons de l'API : les anciens ne valent plus rien aussitôt
                if args.first().copied() != Some("reset") {
                    info!("Usage : apitoken reset — crée deux nouveaux jetons pour l'API de gestion (les anciens cessent de fonctionner)");
                } else if let Some(shared) = self.api_tokens.clone() {
                    let _ = std::fs::remove_file(self.cfg.root.join("api-token.txt"));
                    let _ = std::fs::remove_file(self.cfg.root.join("api-admin-token.txt"));
                    match (api::load_token(&self.cfg.root, "api-token.txt"), api::load_token(&self.cfg.root, "api-admin-token.txt")) {
                        (Ok(reader), Ok(admin)) => {
                            if let Ok(mut t) = shared.write() {
                                *t = (reader, admin);
                            }
                            info!("Jetons de l'API renouvelés : les nouveaux sont dans api-token.txt et api-admin-token.txt");
                        }
                        (Err(e), _) | (_, Err(e)) => warn!("Jetons de l'API : {}", e),
                    }
                } else {
                    info!("L'API de gestion est éteinte (port de l'API à 0 dans basalt.yml) : rien à renouveler");
                }
            }
            "encryptpack" => match args.first() {
                Some(file) => match self.encrypt_pack_file(file) {
                    Ok(()) => info!("Chiffrement de {} lancé : le résultat s'affichera ici", crate::log::clean(file, 128)),
                    Err(e) => info!("Chiffrement impossible : {}", e),
                },
                None => info!("Usage : encryptpack <fichier de resource_packs/> — exemple : encryptpack monpack.mcpack"),
            },
            "plugins" => {
                if !self.plugins.available() {
                    info!("Plugins désactivés (Lua 5.4 introuvable)");
                } else {
                    info!("{} plugin(s) :", self.plugins.catalog().plugins.len());
                    for (m, _) in &self.plugins.catalog().plugins {
                        let by = if m.authors.is_empty() { String::new() } else { format!(" par {}", m.authors.join(", ")) };
                        let about = if m.description.is_empty() { String::new() } else { format!(" — {}", m.description) };
                        info!("  {} v{}{}{}", m.name, m.version, by, about);
                    }
                }
            }
            "op" | "deop" => {
                let grant = name == "op";
                match args.first() {
                    Some(player) => self.set_op(player, grant),
                    None => info!("Usage : {} <joueur>", if grant { "op" } else { "deop" }),
                }
            }
            "whitelist" => self.whitelist_command(&args),
            "ops" => {
                let list = self.ops.list();
                info!("{} opérateur(s) : {}", list.len(), list.join(", "));
            }
            "reload" => {
                self.api_cache.clear();
                // (de nouveaux plugins, ou de nouvelles versions : on revérifie bientôt)
                self.updates_next = Some(Instant::now() + Duration::from_secs(10));
                self.updates_reload = true;
                self.textures = None;
                self.plugins.unload_all();
                self.npcs.clear();
                // Objets et blocs retrouvent les règles du jeu ; les plugins rechargés
                // refont leurs modifications
                crate::item::overrides::clear();
                crate::block::overrides::clear();
                crate::entity::custom::clear();
                crate::item::custom::clear();
                let blocks: Vec<String> = crate::block::custom::all().into_iter().map(|(b, _)| b.name).collect();
                crate::block::custom::clear();
                crate::block::custom::clear_behaviours();
                crate::data::plugin_recipes::clear();
                mobs::plugin_trades::clear_all();
                crate::world::structures::plugin_loot::clear_all();
                crate::item::trim::plugin::clear_all();
                crate::player::properties::clear_all();
                crate::item::enchant::clear_custom();
                self.custom_blocks = Arc::new(Vec::new());
                if let Some(data) = self.data.as_mut() {
                    let data = Arc::make_mut(data);
                    data.remove_items_from(crate::item::custom::FIRST_ID);
                    data.remove_blocks(&blocks);
                }
                self.refresh_templates();
                self.load_plugins();
                info!("Plugins rechargés");
            }
            "motd" => {
                if !args.is_empty() {
                    self.motd = crate::log::clean(&args.join(" "), 64);
                    self.update_pong();
                }
                info!("Nom du serveur : {}", self.motd);
            }
            "version" | "ver" | "about" => {
                // Même contenu que /version en jeu, puis le détail des protocoles
                self.run_vanilla(None, "version", &[]);
                info!("Version annoncée aux jeux : Bedrock {}", self.cfg.game_version);
                for (p, n) in crate::versions::all() {
                    if p >= self.cfg.min_protocol && p <= self.cfg.max_protocol {
                        info!("  {} = Bedrock {}", p, n);
                    }
                }
            }
            other if VanillaCommands::get(other).is_some() => {
                let words = crate::command::tokens(line.trim().trim_start_matches('/'));
                self.run_vanilla(None, other, &words[1.min(words.len())..]);
            }
            other => {
                let info = self.info();
                self.plugins.set_info(&info, self.tick);
                if !self.plugins.run_command(other, &args) {
                    warn!("Commande inconnue : {} (tapez « help »)", other);
                }
                self.apply_actions();
            }
        }
    }

    /// Ouvre la signalisation HTTP de NetherNet sur le port TCP du serveur.
    fn start_signaling(&mut self) {
        if !self.cfg.http_signaling {
            return;
        }
        if self.cfg.proxy_enabled && !self.link.is_on() {
            self.start_failed = true;
        }
        if self.cfg.proxy_enabled && self.cfg.proxy_only {
            info!("Joueurs admis par le proxy seulement (proxy.only) : signalisation et NetherNet fermés, le serveur n'est pas joignable en direct");
            if !self.link.is_on() {
                self.start_failed = true;
            }
            return;
        }
        let port = self.cfg.port;
        match Signaling::bind(&self.cfg.ip, port) {
            Ok(mut sig) => {
                sig.debug = self.cfg.debug;
                info!("Signalisation NetherNet active sur le port {} (TCP)", port);
                self.signaling = Some(sig);
                self.start_nethernet();
            }
            Err(e) => {
                error!("Signalisation NetherNet impossible sur le port TCP {} ({}) : les jeux récents ne verront pas le serveur", port, e);
                self.start_failed = true;
            }
        }
    }

    /// Ouvre la liaison WebRTC de NetherNet, par laquelle passent les jeux récents.
    fn start_nethernet(&mut self) {
        if !NetherNet::AVAILABLE {
            warn!("Basalt est compilé sans le transport NetherNet : les jeux 1.26.60 et plus ne pourront pas entrer");
            return;
        }
        let c = &self.cfg;
        match NetherNet::bind(
            &c.ip,
            c.nethernet_udp_port,
            &c.public_ip,
            &c.identity_domain,
            c.identity_cpk_jwk,
        ) {
            Ok(mut n) => {
                n.max_peers = c.max_players as usize + 32;
                n.debug = c.debug;
                info!(
                    "Transport NetherNet prêt (UDP, port {}) — empreinte de la clé du serveur : {}",
                    c.nethernet_udp_port,
                    n.key_fingerprint()
                );
                // La liaison WebRTC tourne sur son propre fil (voir nethernet_thread)
                self.nether = Some(crate::network::nethernet_thread::NetherNetHandle::start(
                    n,
                    crate::config::nethernet_threads_for(
                        c.nethernet_threads,
                        c.max_players as usize,
                        std::thread::available_parallelism()
                            .map(|n| n.get())
                            .unwrap_or(2),
                    ),
                ));
            }
            Err(e) => {
                error!("Transport NetherNet indisponible : {}", e);
                self.start_failed = true;
            }
        }
    }

    /// Envoie les morceaux de packs en attente, au rythme de chaque joueur : au plus
    /// PACK_CHUNKS_PER_TICK par tick, et seulement si ce qui attend encore de partir vers lui
    /// (file NetherNet, ou liaison du proxy) reste sous PACK_BACKLOG_MAX. La file NetherNet
    /// est lue à jour (`NetherNetHandle::backlog`) : `slow`, relevé tous les 4 ticks, laisse
    /// passer plusieurs Mo entre deux relevés.
    fn pack_upload_tick(&mut self) {
        let waiting: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| !c.pack_queue.is_empty())
            .map(|(a, _)| *a)
            .collect();
        for addr in waiting {
            let nether = match self.nether.as_ref() {
                Some(n) if n.has(&addr) => n.backlog(&addr),
                _ => 0,
            };
            let backlog = nether + self.link.backlog(&addr);
            if backlog >= PACK_BACKLOG_MAX {
                continue;
            }
            for _ in 0..PACK_CHUNKS_PER_TICK {
                let Some((id, index)) = self
                    .clients
                    .get_mut(&addr)
                    .and_then(|c| c.pack_queue.pop_front())
                else {
                    break;
                };
                self.send_pack_chunk(&addr, &id, index);
            }
        }
    }

    /// Un morceau de pack demandé par le jeu.
    fn send_pack_chunk(&mut self, addr: &SocketAddr, id: &str, index: u32) {
        // Le cas courant : le morceau tout prêt (voir prepare_pack_batches)
        let ready = self.pack_batches.get().and_then(|batches| {
            let at = self.packs.iter().position(|p| p.wire_id() == id)?;
            batches.get(at)?.get(index as usize).cloned()
        });
        let compressed = self
            .clients
            .get(addr)
            .map(|c| c.compression)
            .unwrap_or(false);
        if let Some(batch) = ready.filter(|_| compressed) {
            self.net_send(addr, &batch);
            return;
        }
        let chunk = self
            .packs
            .iter()
            .find(|p| p.wire_id() == id || p.uuid == id)
            .and_then(|p| {
                p.chunk(index).map(|(offset, data)| {
                    bedrock::resource_pack_chunk_data(id, index, offset, data)
                })
            });
        match chunk {
            Some(packet) => self.send(addr, bedrock::ID_RESOURCE_PACK_CHUNK_DATA, &packet),
            None => {
                if self.cfg.debug {
                    debug!(
                        "{} : morceau {} du pack {} demandé, mais il n'existe pas",
                        addr, index, id
                    );
                }
            }
        }
    }

    /// Emballe et compresse une fois pour toutes, sur un fil à part, chaque morceau de chaque
    /// pack de ressources : la boucle principale n'a plus qu'à les copier quand un joueur les
    /// télécharge (et ils ne chassent plus les gros paquets du cache des envois).
    fn prepare_pack_batches(&mut self) {
        self.pack_batches = Arc::new(std::sync::OnceLock::new());
        if self.packs.is_empty() {
            return;
        }
        let packs: Vec<(String, Arc<Vec<u8>>)> = self
            .packs
            .iter()
            .map(|p| (p.wire_id(), p.data.clone()))
            .collect();
        let target = self.pack_batches.clone();
        let spawned = std::thread::Builder::new()
            .name("packs".into())
            .spawn(move || {
                let batches = packs
                    .iter()
                    .map(|(id, data)| {
                        data.chunks(crate::utils::packs::CHUNK_SIZE)
                            .enumerate()
                            .map(|(i, part)| {
                                let body = bedrock::resource_pack_chunk_data(
                                    id,
                                    i as u32,
                                    (i * crate::utils::packs::CHUNK_SIZE) as u64,
                                    part,
                                );
                                bedrock::encode_packet_with(
                                    bedrock::ID_RESOURCE_PACK_CHUNK_DATA,
                                    &body,
                                    true,
                                    crate::utils::deflate::Level::Best,
                                )
                            })
                            .collect()
                    })
                    .collect();
                let _ = target.set(batches);
            });
        if spawned.is_err() {
            warn!("Packs de ressources : préparation en arrière-plan impossible, ils seront compressés à la demande");
        }
    }

    /// Envoi d'un lot, après les paquets qui attendaient (l'ordre est gardé).
    fn net_send(&mut self, addr: &SocketAddr, packet: &[u8]) {
        if self.outbox.contains_key(addr) {
            self.flush_outbox(addr);
        }
        self.net_send_now(addr, packet);
    }

    /// Envoi par NetherNet, ou par le transport de test.
    fn net_send_now(&mut self, addr: &SocketAddr, packet: &[u8]) {
        match self.nether.as_mut() {
            // NetherNet transporte les lots sans leur octet 0xfe de tête
            Some(n) if n.has(addr) => n.send(addr, &packet[1..]),
            _ if self.link.has(addr) => self.link.send(addr, packet),
            _ => self.local.send(addr, packet),
        }
    }

    /// Fermeture, coupure et limites de jeu : même chose, sur le bon réseau.
    fn net_close(&mut self, addr: &SocketAddr, delay: Duration) {
        // (le message de départ et ce qui le précède partent avant la fermeture)
        self.flush_outbox(addr);
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.close(addr, delay),
            _ if self.link.has(addr) => {
                // (fin normale : le proxy fait partir le joueur au lieu de le ramener au lobby)
                self.link.control(addr, &crate::proxy_link::Control::Close);
                self.link.close(addr, delay)
            }
            _ => self.local.close(addr, delay),
        }
    }

    fn net_abort(&mut self, addr: &SocketAddr, reason: &'static str) {
        self.outbox.remove(addr);
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.abort(addr, reason),
            _ if self.link.has(addr) => self.link.abort(addr, reason),
            _ => self.local.abort(addr, reason),
        }
    }

    fn net_set_game_limits(&mut self, addr: &SocketAddr) {
        match self.nether.as_mut() {
            Some(n) if n.has(addr) => n.set_game_limits(addr),
            _ if self.link.has(addr) => self.link.set_game_limits(addr),
            _ => self.local.set_game_limits(addr),
        }
    }

    /// État initial du joueur (vie, capacités, inventaire vide…), envoyé avant le terrain.
    /// `transfer` : le joueur arrive d'un autre serveur par le proxy (le jeu garde ce qu'il a
    /// reçu une fois pour toutes, comme les ornements d'armure).
    fn send_player_state(
        &mut self,
        addr: &SocketAddr,
        features: crate::versions::Features,
        transfer: bool,
    ) {
        if !features.editor_migration_version {
            return; // formats vérifiés uniquement pour les jeux 1.26.60 et plus
        }
        let id = match self.clients.get(addr) {
            Some(c) => c.id,
            None => return,
        };
        let mode = self
            .clients
            .get(addr)
            .map(|c| c.mode)
            .unwrap_or(GameMode::Survival);
        let op = self.is_op(&self.name_at(addr));
        // `None` : paquet relevé auprès du serveur officiel, envoyé déjà compressé
        let list: Vec<(u32, Option<Vec<u8>>)> = vec![
            (
                bedrock::ID_UPDATE_ATTRIBUTES,
                Some(bedrock::update_attributes(id as u64)),
            ),
            (
                bedrock::ID_UPDATE_ABILITIES,
                Some(bedrock::update_abilities_fly(
                    id,
                    mode,
                    op,
                    self.clients
                        .get(addr)
                        .map(|c| c.allow_flight)
                        .unwrap_or(false),
                    false,
                )),
            ),
            (
                bedrock::ID_SET_ACTOR_DATA,
                Some(bedrock::set_actor_data_player(id as u64)),
            ),
            (
                bedrock::ID_SET_TIME,
                Some(bedrock::set_time(self.world_time() as i32)),
            ),
            (
                bedrock::ID_CREATIVE_CONTENT,
                match self.creative_with_plugin_items(addr) {
                    Some(menu) => Some(menu),
                    None if self.has_captured(addr, bedrock::ID_CREATIVE_CONTENT) => None,
                    None => Some(bedrock::creative_content_empty()),
                },
            ),
            (
                bedrock::ID_INVENTORY_CONTENT,
                Some(bedrock::inventory_content_empty(0, 36, features)),
            ),
            (bedrock::ID_PLAYER_HOTBAR, Some(bedrock::player_hotbar(0))),
            (
                bedrock::ID_SET_PLAYER_GAME_TYPE,
                Some(bedrock::set_time(mode.bedrock_id())),
            ),
            (
                bedrock::ID_SET_DIFFICULTY,
                Some(bedrock::set_difficulty(self.cfg.difficulty.id())),
            ),
            (bedrock::ID_SET_COMMANDS_ENABLED, Some(vec![1])),
            (
                bedrock::ID_UPDATE_ADVENTURE_SETTINGS,
                Some(bedrock::update_adventure_settings(self.cfg.vanilla.pvp)),
            ),
            (
                bedrock::ID_GAME_RULES_CHANGED,
                Some(crate::utils::gamerules::encode(&self.game_rules(), false)),
            ),
        ];
        let mut list = list;
        // Liste complète des entités, d'après les données du jeu
        // (avec, à la suite, les créatures des plugins : le jeu ne laisse taper dans
        // `/summon` que les noms de cette liste)
        let own = crate::entity::custom::declared();
        let extended = if own.is_empty() {
            None
        } else {
            self.captured(addr, bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS)
                .and_then(|body| bedrock::actor_identifiers_append(&body, &own))
        };
        if let Some(ids) = extended {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, Some(ids)));
        } else if self.has_captured(addr, bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS) {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, None));
        } else if let (Some(ids), 2) = (
            self.data
                .as_ref()
                .and_then(|d| d.entity_identifiers.clone()),
            self.items_level,
        ) {
            list.push((bedrock::ID_AVAILABLE_ACTOR_IDENTIFIERS, Some(ids)));
        }
        // Propriété « état » du tatou : sans elle, le jeu le dessine toujours enroulé
        list.push((
            bedrock::ID_SYNC_ACTOR_PROPERTY,
            Some(bedrock::actor_property_armadillo()),
        ));
        // (et celles du grinceur et du golem de cuivre, puis celles que le jeu lit pour ses
        // textures et ses sons : climat et voix du cochon, de la vache, de la poule…)
        for body in bedrock::actor_properties_more()
            .into_iter()
            .chain(bedrock::vanilla_actor_properties())
        {
            list.push((bedrock::ID_SYNC_ACTOR_PROPERTY, Some(body)));
        }
        // (celles que les plugins déclarent pour les joueurs partent dans StartGame)
        // Recettes et ornements d'armure, tels que le serveur officiel les envoie (avec les
        // motifs et matières ajoutés par les plugins). Après un transfert par le proxy, le jeu
        // a déjà les ornements : les renvoyer les inscrirait en double (« Overwriting pattern
        // template. Duplicate entries »).
        for id in [52u32, 302] {
            if id == 302 && transfer {
                continue;
            }
            if self.has_captured(addr, id) {
                let extended = (id == 302)
                    .then(|| self.captured(addr, id))
                    .flatten()
                    .and_then(|b| crate::item::trim::plugin::extend_trim_data(&b));
                list.push((id, extended));
            }
        }
        for (packet, body) in list {
            if !self.refused_extras.contains(&packet) {
                match body {
                    Some(body) => self.send(addr, packet, &body),
                    None => {
                        self.send_captured(addr, packet);
                    }
                }
            }
        }
    }

    /// Demande d'entrée d'un joueur : vérifie son identité, puis ouvre la liaison WebRTC.
    fn on_join_request(&mut self, req: Request) {
        let offer = match std::str::from_utf8(&req.body) {
            Ok(text) => text.to_string(),
            Err(_) => return req.respond(400, "text/plain", b"invalid offer"),
        };
        if self.cfg.debug {
            let _ = std::fs::create_dir_all("logs");
            let _ = std::fs::write("logs/last-offer.sdp", &req.body);
        }
        if self.nether.is_none() {
            info!(
                "{} : demande de connexion NetherNet refusée (transport indisponible)",
                req.addr
            );
            return req.respond(503, "text/plain", b"NetherNet transport not available");
        }
        // Joueurs simulés (local-bots dans basalt.yml) : ils arrivent tous de cette machine, sans compte
        // ou d'une autre machine s'ils présentent la clé du serveur (bot-key, « ?bots=<clé> »)
        let keyed = bot_key_ok(&self.cfg.bot_key, req.param("bots"));
        let local_bots = (self.cfg.local_bots && req.addr.ip().is_loopback()) || keyed;
        // Limite de connexions par adresse
        // (les joueurs simulés entrés avec la clé ne comptent pas : lancés depuis la machine
        // du propriétaire, ils lui fermaient la porte de son propre serveur — « monde plein »)
        let same_ip = self
            .clients
            .keys()
            .filter(|a| a.ip() == req.addr.ip() && !self.bot_sessions.contains_key(a))
            .count();
        if same_ip >= self.cfg.max_per_ip && !local_bots {
            // (dit dans le journal : le jeu, lui, n'affiche que « monde plein »)
            let now = Instant::now();
            if self
                .join_refused_at
                .map(|at| now.duration_since(at) >= Duration::from_secs(10))
                .unwrap_or(true)
            {
                self.join_refused_at = Some(now);
                warn!("{} : déjà {} connexions depuis cette adresse (max-connections-per-ip), demande refusée", req.addr.ip(), same_ip);
            }
            return req.respond(503, "text/plain", b"too many connections");
        }
        // Et de demandes par adresse : sans cela, une seule machine remplissait la file des
        // liaisons en préparation et fermait la porte à tout le monde. Jugé avant de vérifier
        // l'identité, qui coûte du calcul.
        if !local_bots
            && !join_allowed(
                &mut self.join_recent,
                req.addr.ip(),
                Instant::now(),
                self.cfg.max_per_ip * 4,
            )
        {
            // (une ligne toutes les 10 secondes au plus : une avalanche ne noie pas le journal)
            let now = Instant::now();
            if self
                .join_refused_at
                .map(|at| now.duration_since(at) >= Duration::from_secs(10))
                .unwrap_or(true)
            {
                self.join_refused_at = Some(now);
                warn!(
                    "{} : trop de demandes de connexion en peu de temps, refusées",
                    req.addr.ip()
                );
            }
            return req.respond(429, "text/plain", b"too many requests");
        }
        // (jugée après la limite ci-dessus : on ne cherche pas la clé à tâtons)
        if req.param("bots").is_some() && !keyed {
            warn!("{} : clé de joueurs simulés refusée", req.addr.ip());
            return req.respond(403, "text/plain", b"bot key rejected");
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        // Identité : le jeton Xbox et la signature qui le lie à la liaison chiffrée
        let mut cpk = None;
        // (un joueur simulé local n'a pas d'identité : son offre passe sans, et son login
        // sera traité comme celui d'un bot — pseudo en « Bot… » exigé)
        if self.cfg.xbox_auth && !(local_bots && sdp_identity(&offer).is_none()) {
            let keys = match &self.auth_keys {
                Some(k) => k.clone(),
                None => return req.respond(503, "text/plain", b"authentication keys not ready"),
            };
            let identity = match sdp_identity(&offer) {
                Some(i) => i,
                None => {
                    warn!("{} : offre sans identité Xbox, refusée", req.addr);
                    return req.respond(403, "text/plain", b"identity required");
                }
            };
            match auth::verify_offer(identity, &sdp_fingerprints(&offer), &keys, now) {
                Ok(id) => {
                    if self.cfg.debug {
                        debug!(
                            "[nethernet] {} : identité de {} vérifiée",
                            req.addr, id.name
                        );
                    }
                    cpk = Some(id.cpk);
                }
                Err(AuthError::UnknownKey) => {
                    if let Some(f) = &self.key_fetcher {
                        f.refresh();
                    }
                    warn!(
                        "{} : jeton signé par une clé inconnue, mise à jour des clés demandée",
                        req.addr
                    );
                    return req.respond(503, "text/plain", b"authentication keys not ready");
                }
                Err(e) => {
                    warn!("{} : identité de l'offre refusée ({:?})", req.addr, e);
                    return req.respond(403, "text/plain", b"identity rejected");
                }
            }
        }
        let local_ip = match req.local_ip {
            Some(ip) => ip,
            None => return req.respond(503, "text/plain", b"no local address"),
        };
        let clean = sdp_without_identity(&offer);
        // La session est désignée par l'adresse de la demande (TCP). Le système réutilise ces
        // numéros de port : une nouvelle demande peut arriver de l'adresse d'un joueur déjà en
        // jeu — elle prenait alors sa place et le coupait (« retry », 86 départs à 800 bots).
        // Elle reçoit dans ce cas un autre numéro, libre, à la même adresse IP.
        let key = self.free_session_key(req.addr);
        if keyed {
            // (les sessions restées sans suite sont oubliées après deux minutes)
            let now = Instant::now();
            let clients = &self.clients;
            self.bot_sessions.retain(|a, at| {
                clients.contains_key(a) || now.duration_since(*at) < Duration::from_secs(120)
            });
            self.bot_sessions.insert(key, now);
        }
        let result = match self.nether.as_mut() {
            Some(n) => n.accept(key, local_ip, &clean, cpk, now),
            None => Err((503, "NetherNet transport not available")),
        };
        match result {
            // La session se prépare sur un fil à part : la réponse partira de `answer_joins`
            Ok(()) => {
                self.join_waiting.insert(key, req);
            }
            Err((status, why)) => {
                warn!(
                    "{} : demande de connexion NetherNet refusée ({})",
                    req.addr, why
                );
                req.respond(status, "text/plain", why.as_bytes());
            }
        }
    }

    /// Adresse libre pour désigner une nouvelle session (voir `on_join_request`).
    fn free_session_key(&self, asked: SocketAddr) -> SocketAddr {
        let taken = |s: &Self, a: &SocketAddr| {
            s.client_anywhere(a).is_some()
                || s.join_waiting.contains_key(a)
                || s.nether.as_ref().map(|n| n.in_use(a)).unwrap_or(false)
        };
        if !taken(self, &asked) {
            return asked;
        }
        // (des numéros qu'aucun système n'attribue aux connexions sortantes : sous 1024)
        for port in 1..1024u16 {
            let key = SocketAddr::new(asked.ip(), port);
            if !taken(self, &key) {
                return key;
            }
        }
        asked
    }

    /// Répond aux demandes d'entrée dont la session WebRTC est prête.
    fn answer_joins(&mut self) {
        let done = match self.nether.as_mut() {
            Some(n) => n.prepared(),
            None => return,
        };
        for (key, result) in done {
            let req = match self.join_waiting.remove(&key) {
                Some(r) => r,
                None => continue,
            };
            match result {
                Ok(answer) => {
                    info!(
                        "{} : demande de connexion NetherNet acceptée, liaison en cours",
                        key
                    );
                    if self.cfg.debug {
                        let _ = std::fs::write("logs/last-answer.sdp", answer.as_bytes());
                    }
                    req.respond(200, "application/sdp", answer.as_bytes());
                }
                Err((status, why)) => {
                    warn!("{} : demande de connexion NetherNet refusée ({})", key, why);
                    req.respond(status, "text/plain", why.as_bytes());
                }
            }
        }
    }

    /// Traite les requêtes HTTP du jeu : informations du serveur et demandes de connexion.
    fn poll_signaling(&mut self) {
        let requests = match self.signaling.as_mut() {
            Some(sig) => sig.poll(),
            None => return,
        };
        for req in requests {
            if self.cfg.debug {
                debug!(
                    "[signalisation] {} : {} {}{}{}",
                    req.addr,
                    crate::log::clean(&req.method, 8),
                    crate::log::clean(&req.path, 80),
                    if req.query.is_empty() { "" } else { "?" },
                    crate::log::clean(&req.query, 120)
                );
            }
            let join = req.path == "/v1/join" || req.path == "/v1/join/";
            if join && req.method == "GET" {
                // Le jeu annonce sa version : on lui répond dans la sienne si elle est acceptée.
                let asked: Option<i32> = req.param("protocol").and_then(|p| p.parse().ok());
                let (protocol, version) = match asked {
                    Some(p) if p >= self.cfg.min_protocol && p <= self.cfg.max_protocol => {
                        let v = req.param("version").unwrap_or("");
                        let sane = !v.is_empty()
                            && v.len() <= 16
                            && v.bytes().all(|b| b.is_ascii_digit() || b == b'.');
                        (
                            p,
                            if sane {
                                v.to_string()
                            } else {
                                self.cfg.game_version.clone()
                            },
                        )
                    }
                    _ => (self.cfg.protocol, self.cfg.game_version.clone()),
                };
                let body = format!(
                    "{{\"name\":{},\"protocol\":{},\"version\":{},\"level\":{},\"players\":{},\"maxPlayers\":{},\"gameType\":{}}}",
                    json_string(&self.motd),
                    protocol,
                    json_string(&version),
                    json_string(&self.cfg.world_name),
                    self.players().len(),
                    self.cfg.max_players,
                    GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival).bedrock_id()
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
    }

    /// Auto-test au démarrage : un ping envoyé au serveur depuis cette machine.

    /// Tient les statistiques de charge et avertit si le serveur ne suit plus.
    fn measure(&mut self, now: Instant, late: Duration) {
        let p = &mut self.perf;
        p.ticks += 1;
        p.worst_late = p.worst_late.max(late);
        let elapsed = now.duration_since(p.window);
        if elapsed < Duration::from_secs(5) {
            return;
        }
        let secs = elapsed.as_secs_f32();
        p.last = (p.ticks as f32 / secs, p.worst_late);
        let t = self.local.traffic;
        let per = |a: u64, b: u64| ((a - b) as f32 / secs) as u64;
        p.rates = (
            per(t.datagrams_in, p.traffic.datagrams_in),
            per(t.datagrams_out, p.traffic.datagrams_out),
            per(t.bytes_in, p.traffic.bytes_in),
            per(t.bytes_out, p.traffic.bytes_out),
        );
        p.traffic = t;
        p.window = now;
        p.ticks = 0;
        p.worst_late = Duration::from_millis(0);
        let quiet = p
            .warned
            .map(|w| now.duration_since(w) > Duration::from_secs(30))
            .unwrap_or(true);
        if p.last.0 < 18.0 && quiet {
            p.warned = Some(now);
            warn!(
                "Serveur en surcharge : {:.1} ticks/s au lieu de 20 (pire retard {} ms, {} sessions)",
                p.last.0,
                p.last.1.as_millis(),
                self.local.len() + self.nether.as_ref().map(|n| n.len()).unwrap_or(0)
            );
        }
    }

    /// Paquet relevé auprès du serveur officiel pour la version de ce joueur, s'il existe
    /// et que le jeu ne l'a pas refusé.
    /// Envoie un paquet relevé auprès du serveur officiel, déjà compressé s'il est gros.
    /// Faux s'il n'y en a pas pour la version du joueur.
    fn send_captured(&mut self, addr: &SocketAddr, id: u32) -> bool {
        if self.items_level != 2 || self.refused_captured.contains(&id) {
            return false;
        }
        let (protocol, compression) = match self.clients.get(addr) {
            Some(c) => (c.protocol, c.compression),
            None => return false,
        };
        if compression {
            if let Some(ready) = self.captured_ready.get(&(protocol, id)).cloned() {
                if self.cfg.debug {
                    debug!(
                        "[paquets] -> {} : id {} (relevé, {} octets compressés)",
                        addr,
                        id,
                        ready.len()
                    );
                }
                self.net_send(addr, &ready);
                return true;
            }
        }
        match self.captured(addr, id) {
            Some(body) => {
                self.send(addr, id, &body);
                true
            }
            None => false,
        }
    }

    /// Ce paquet relevé sur un vrai serveur peut-il être envoyé à ce joueur ?
    fn has_captured(&self, addr: &SocketAddr, id: u32) -> bool {
        self.items_level == 2
            && !self.refused_captured.contains(&id)
            && self
                .clients
                .get(addr)
                .and_then(|c| self.captured.get(&c.protocol))
                .map(|m| m.contains_key(&id))
                .unwrap_or(false)
    }

    /// Paquet relevé, si le jeu ne l'a pas refusé et que la version du joueur correspond.
    fn captured(&self, addr: &SocketAddr, id: u32) -> Option<Vec<u8>> {
        if self.items_level != 2 || self.refused_captured.contains(&id) {
            return None;
        }
        let protocol = self.clients.get(addr)?.protocol;
        self.captured.get(&protocol)?.get(&id).cloned()
    }

    /// Charge `data/<protocole>/packets/*.bin`.
    fn load_captured(&mut self, dir: &std::path::Path) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        for entry in entries.flatten() {
            let protocol: i32 = match entry.file_name().to_string_lossy().parse() {
                Ok(p) => p,
                Err(_) => continue,
            };
            let mut found = HashMap::new();
            for (id, name) in crate::tools::capture::WANTED.iter() {
                if *id == bedrock::ID_START_GAME
                    || *id == bedrock::ID_AVAILABLE_COMMANDS
                    || *id == bedrock::ID_ADD_PLAYER
                    || *id == 63
                    || *id == bedrock::ID_ADD_ITEM_ACTOR
                    || *id == 19
                    || *id == 161
                {
                    continue; // propre au monde du serveur officiel
                }
                if let Ok(body) =
                    std::fs::read(entry.path().join("packets").join(format!("{}.bin", name)))
                {
                    if !body.is_empty() && body.len() < 64 * 1024 * 1024 {
                        found.insert(*id, body);
                    }
                }
            }
            if !found.is_empty() {
                info!("Données relevées auprès du serveur officiel pour le protocole {} : {} paquets (recettes, objets, biomes…)", protocol, found.len());
                // Compressés une fois pour toutes (plus d'un mégaoctet par connexion sinon)
                if self.cfg.network_compression {
                    for (id, body) in &found {
                        if body.len() >= CACHE_FROM {
                            self.captured_ready.insert(
                                (protocol, *id),
                                Arc::new(bedrock::encode_packet_with(
                                    *id,
                                    body,
                                    true,
                                    crate::utils::deflate::Level::Best,
                                )),
                            );
                        }
                    }
                }
                // Recettes du tailleur de pierre : le jeu ne cite que leur numéro
                if let Some(packet) = found.get(&52) {
                    self.crafting_vanilla.insert(protocol, packet.clone());
                }
                if let (Some(d), Some(packet)) = (&self.data, found.get(&52)) {
                    let ids = d.recipes.cut_net_ids(packet);
                    if !ids.is_empty() {
                        self.cut_ids.insert(protocol, ids);
                    }
                }
                self.captured.insert(protocol, found);
            }
        }
    }

    /// Enregistre le monde. Le document est préparé ici ; la compression et l'écriture se
    /// font sur le fil des écritures, sans retenir les joueurs.
    fn save_world(&mut self) {
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        // Objets au sol (petit fichier, réécrit à chaque enregistrement)
        if let Some(text) = self.ground_items_json() {
            let path = dir.join("items.json");
            crate::background::DISK.run(move || {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                let tmp = path.with_extension("json.tmp");
                if let Err(e) =
                    std::fs::write(&tmp, text.as_bytes()).and_then(|_| std::fs::rename(&tmp, &path))
                {
                    warn!("Objets au sol non enregistrés : {}", e);
                }
            });
        }
        // Heure du monde (jours écoulés compris) : dans level.dat, comme la météo ; ce fichier
        // ne sert plus qu'aux mondes sans base (données du jeu absentes)
        if self.world.db_store().is_none() {
            let (path, time) = (dir.join("time.txt"), self.world_time());
            crate::background::DISK.run(move || {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
                let tmp = path.with_extension("txt.tmp");
                if let Err(e) = std::fs::write(&tmp, time.to_string())
                    .and_then(|_| std::fs::rename(&tmp, &path))
                {
                    warn!("Heure du monde non enregistrée : {}", e);
                }
            });
        }
        // Animaux : les régions changées (toutes à l'arrêt)
        let last = !self.running;
        {
            let _t = timings::scope("Sauvegarde — créatures et entités");
            self.save_mobs(last);
            self.save_boats();
            self.save_fixtures();
            self.save_carts();
            self.save_beacons();
            self.save_maps();
            self.save_bundles();
            self.save_lodestones();
            self.save_vaults();
            self.save_loot_chests();
            self.save_crafters();
        }
        if self.world.db_store().is_none() {
            self.save_weather();
        }
        // Coffres, fours, panneaux : dans la base du monde, comme le jeu ; sans base, tiles.nbt
        let mut tile_chunks = None;
        if let (true, Some(d), true) = (
            self.world.tiles.dirty,
            &self.data,
            self.world.db_store().is_some(),
        ) {
            let ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            tile_chunks = Some(self.world.tiles.snapshot_chunks(&ctx));
        }
        if let (true, Some(d)) = (self.world.tiles.dirty, &self.data) {
            let ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            let doc = self.world.tiles.snapshot(&ctx);
            let path = dir.join("tiles.nbt");
            crate::background::DISK.run(move || {
                if let Err(e) = crate::nbt::save_file(&path, &doc) {
                    warn!("Contenu des coffres et des fours non enregistré : {}", e);
                }
            });
        }
        if !self.world.dirty && self.world.db_store().is_none() {
            return;
        }
        // Un enregistrement précédent encore en cours (disque très lent) : on attend le suivant
        // plutôt que d'empiler des copies du monde en mémoire
        if self.running && crate::background::DISK.pending() > 4 {
            // (les coffres préparés plus haut seront repris au prochain enregistrement)
            self.world.tiles.dirty |= tile_chunks.is_some();
            return;
        }
        let info = self.level_info();
        let _t = timings::scope("Sauvegarde — préparation des chunks");
        let mut plan = self.world.plan_save(info);
        if let Some(chunks) = tile_chunks {
            self.world.plan_tiles(chunks, &mut plan);
        }
        let (count, chunks, announce, name) = (
            self.world.edit_count(),
            plan.chunks(),
            self.cfg.debug || !self.running,
            self.realm.clone(),
        );
        let in_db = self.world.db_store().is_some();
        crate::background::DISK.run(move || {
            match plan.write(&dir).map(|()| {
                if in_db {
                    // (l'heure et la météo sont désormais dans level.dat)
                    let _ = std::fs::remove_file(dir.join("time.txt"));
                    let _ = std::fs::remove_file(dir.join("weather.txt"));
                }
            }) {
                Ok(()) if announce && chunks > 0 => {
                    info!("Monde « {} » enregistré ({} chunks écrits)", name, chunks)
                }
                Ok(()) if announce && count > 0 && chunks == 0 => {
                    info!("Monde « {} » enregistré", name)
                }
                Ok(()) => {}
                Err(e) => warn!(
                    "Enregistrement du monde impossible dans {} : {}",
                    dir.display(),
                    e
                ),
            }
        });
        if let Some((names, overflow)) = self
            .world
            .db_store()
            .map(|s| s.losses())
            .filter(|(n, o)| n.len() + o != self.losses_told)
        {
            self.losses_told = names.len() + overflow;
            if !names.is_empty() {
                warn!(
                    "Monde « {} » : blocs inconnus de cette version, remplacés par de l'air : {}",
                    self.realm,
                    names.join(", ")
                );
            }
            if overflow > 0 {
                warn!("Monde « {} » : {} sous-chunks illisibles (format d'avant la 1.2.13 du jeu, ou abîmés), remplacés par de l'air ; ouvrir le monde une fois dans le jeu les convertit", self.realm, overflow);
            }
        }
    }

    /// Après une erreur interne : enregistre ce qui peut l'être (joueurs, mondes) et prévient
    /// les joueurs. Le serveur ne reprend pas après cela.
    pub fn emergency_save(&mut self) {
        self.running = false;
        let addrs: Vec<SocketAddr> = self.everyone().into_iter().map(|(_, a, _)| *a).collect();
        for a in addrs {
            self.send(
                &a,
                bedrock::ID_DISCONNECT,
                &bedrock::disconnect("Le serveur a rencontré une erreur interne et redémarre."),
            );
        }
        self.each_world(|s| {
            s.save_players();
            s.melt_frost();
            s.save_world();
        });
        crate::background::DISK.flush_all(|_| {});
        self.local.flush();
        self.link.flush();
    }

    /// Ce que le serveur sait du monde, pour `level.dat`.
    fn level_info(&self) -> crate::world::mojang::LevelInfo {
        crate::world::mojang::LevelInfo {
            name: self.realm.clone(),
            spawn: self.spawn,
            time: self.world_time(),
            raining: self.weather.sky.rains(),
            thundering: self.weather.sky == weather::Sky::Thunder,
            weather_time: self
                .weather
                .until
                .saturating_sub(self.tick)
                .min(i32::MAX as u64) as i32,
            daylight_cycle: self.time_frozen.is_none(),
            weather_cycle: self.do_weather,
            protocol: self.cfg.protocol,
            game_version: self.cfg.game_version.clone(),
            ..Default::default()
        }
    }

    /// Monde venu du jeu, ouvert pour la première fois : son Nether et son End, rangés dans la
    /// même base, deviennent deux mondes de Basalt (`<nom>_nether`, `<nom>_the_end`), ouverts
    /// au prochain démarrage ou par `/world load`. Ces mondes n'ont pas de base à eux : ils
    /// lisent et écrivent leur dimension dans celle du monde d'origine, si bien que le monde
    /// rendu au jeu garde ce qui a changé dans son Nether et son End.
    fn import_dimensions(&mut self) {
        let Some(store) = self
            .world
            .db_store()
            .cloned()
            .filter(|s| !s.native && s.dimension == 0)
        else {
            return;
        };
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        let mark = dir.join("dimensions-reprises.txt");
        if mark.exists() {
            return;
        }
        let Some(own) = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| realms::valid_name(n))
        else {
            warn!("Nether et End de ce monde non repris : le nom de son dossier doit se composer de lettres, de chiffres, de « - » et de « _ »");
            return;
        };
        let seed = self.world.generator().seed;
        for (dimension, suffix, kind) in [(1, "_nether", "nether"), (2, "_the_end", "end")] {
            let name = format!("{}{}", self.realm, suffix);
            let Some(target) = dir.parent().map(|p| p.join(&name)) else {
                continue;
            };
            if !realms::valid_name(&name) || target.exists() {
                continue;
            }
            let chunks = match crate::world::mojang::Store::open_dimension(
                &dir,
                dimension,
                store.table.clone(),
                false,
            ) {
                Ok(s) => s.chunks(),
                Err(e) => {
                    warn!("Dimension « {} » de ce monde non reprise : {}", kind, e);
                    continue;
                }
            };
            // (le point d'arrivée : le chunk enregistré le plus proche de l'origine)
            let Some((cx, cz)) = chunks
                .iter()
                .copied()
                .min_by_key(|(x, z)| (*x as i64).pow(2) + (*z as i64).pow(2))
            else {
                continue;
            };
            let info = crate::world::mojang::LevelInfo {
                name: name.clone(),
                generator: kind.to_string(),
                seed,
                spawn: (cx * 16 + 8, 64, cz * 16 + 8),
                daylight_cycle: true,
                weather_cycle: false,
                protocol: self.cfg.protocol,
                game_version: self.cfg.game_version.clone(),
                linked: Some((own.clone(), dimension)),
                ..Default::default()
            };
            match crate::world::mojang::write_level(&target, &info) {
                Ok(()) => info!("Monde venu du jeu : sa dimension « {} » ({} chunks) devient le monde « {} », enregistré dans la base d'origine (ouvert au prochain démarrage, ou par /world load {})", kind, chunks.len(), name, name),
                Err(e) => warn!("Monde « {} » non créé : {}", name, e),
            }
        }
        let _ = std::fs::write(
            &mark,
            "Le Nether et l'End du monde d'origine ont été repris une fois.\n",
        );
    }

    /// Ouvre le monde du dossier `world.dir` : terrain, coffres, objets au sol, heure, créatures…
    fn load_world_files(&mut self) {
        self.open_world();
        if let Some(d) = &self.data {
            let mut ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            match self
                .world
                .tiles
                .load(std::path::Path::new(&self.cfg.world_dir), &mut ctx)
            {
                Ok(0) => {}
                Ok(n) => {
                    info!("Coffres, fours et panneaux rechargés : {}", n);
                    // (ancien fichier : il passe dans la base au prochain enregistrement)
                    self.world.tiles.dirty = self.world.db_store().is_some();
                }
                Err(e) => warn!("Contenu des coffres et des fours non rechargé : {}", e),
            }
            // Ceux de la base du monde (format du jeu), tant qu'un ancien tiles.nbt ne les remplace pas
            let legacy = std::path::Path::new(&self.cfg.world_dir)
                .join("tiles.nbt")
                .exists();
            if let Some(store) = self.world.db_store().cloned() {
                let mut ctx = ItemCatalog {
                    data: d,
                    next: &mut self.tile_net_id,
                };
                let (mut read, mut skipped) = (0, 0);
                for (chunk, entries) in store.block_entities() {
                    self.world.note_tile_chunk(chunk);
                    for entry in entries.iter().filter(|_| !legacy) {
                        if self.world.tiles.restore(entry, &mut ctx) {
                            read += 1;
                        } else {
                            skipped += 1;
                            self.world.keep_foreign_tile(chunk, entry);
                        }
                    }
                }
                if read + skipped > 0 {
                    info!("Coffres, fours et panneaux lus dans la base du monde : {} ({} d'une sorte que Basalt ne gère pas encore, gardés tels quels)", read, skipped);
                }
                if !legacy {
                    self.world.tiles.dirty = false;
                }
            }
        }
        // Couleur des lits posés, retrouvée dans les données des blocs
        for pos in self.world.tiles.positions() {
            if let Some(tile) = self
                .world
                .tiles
                .get(pos)
                .filter(|t| t.tile_type() == crate::block::TileType::Bed)
            {
                let colour = tile
                    .save_extra()
                    .into_iter()
                    .find(|(k, _)| *k == "color")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(14);
                self.bed_colors.insert(pos, colour.clamp(0, 15) as u8);
            }
        }
        self.load_ground_items();
        self.load_world_time();
        self.load_mobs();
        self.import_actors();
        self.import_dimensions();
        self.load_frames_taken();
        self.load_portals();
        self.load_boats();
        self.load_fixtures();
        self.load_carts();
        self.load_beacons();
        self.load_maps();
        self.load_bundles();
        self.load_lodestones();
        self.load_vaults();
        self.load_loot_chests();
        self.load_crafters();
        self.load_pairs();
        self.load_weather();
    }

    /// Le travail d'un tick dans le monde où le serveur se trouve (voir `realms.rs`).
    fn world_tick(&mut self) {
        if let Some(d) = &self.data {
            // Les fours cuisent, qu'un joueur les regarde ou non
            let _t = timings::scope("Tick — blocs à données (fours…)");
            let mut ctx = ItemCatalog {
                data: d,
                next: &mut self.tile_net_id,
            };
            let flips = self.world.tiles.tick(&mut ctx);
            for (pos, lit) in flips {
                self.furnace_lit(pos, lit);
            }
            // (feux de camp et fours allumés : leur crépitement)
            self.crackle_tick();
            // Alambics : les flacons posés se voient sur le bloc, la préparation finie s'entend
            let looks = std::mem::take(&mut self.world.tiles.looks);
            for (pos, bottles, brewed) in looks {
                self.show_brewing_stand(pos, bottles, brewed);
            }
        }
        self.portals_tick();
        self.pack_upload_tick();
        self.using_tick();
        self.brushing_tick();
        self.vaults_tick();
        self.watch_memory();
        // Les jeux qui ne suivent plus, d'après les fils du réseau
        if self.tick.is_multiple_of(4) {
            self.slow = self
                .nether
                .as_ref()
                .map(|n| n.slow_sessions())
                .unwrap_or_default();
        }
        if !self.ground.is_empty() {
            let _t = timings::scope("Tick — objets au sol (physique)");
            self.move_ground_items();
        }
        if self.tick.is_multiple_of(2) {
            let _t = timings::scope("Tick — objets au sol (ramassage, fusion)");
            self.update_ground_items();
        }
        if !self.ground.is_empty() {
            let _t = timings::scope("Tick — objets au sol (affichage)");
            self.show_ground_items();
        }
        {
            let _t = timings::scope("Tick — faim et sommeil");
            self.hunger_tick();
            if self.tick.is_multiple_of(20) {
                self.sleep_tick();
            }
        }
        {
            let _t = timings::scope("Tick — projectiles et potions");
            self.shots_tick();
            self.potions_tick();
        }
        if self.tick.is_multiple_of(2) {
            let _t = timings::scope("Tick — orbes d'expérience et blocs qui tombent");
            self.orb_tick();
            self.fall_tick();
        }
        if self.tick.is_multiple_of(5) {
            let _t = timings::scope("Tick — feuilles qui dépérissent");
            self.decay_tick();
        }
        if self.tick.is_multiple_of(10) {
            let _t = timings::scope("Tick — lits et décor montrés aux joueurs");
            self.sync_beds();
            self.sync_decor();
            self.sync_pistons();
        }
        {
            let _t = timings::scope("Tick — croissance (ticks aléatoires)");
            self.random_ticks();
        }
        if self.tick % 20 == 11 {
            let _t = timings::scope("Tick — recettes débloquées");
            self.recipes_tick();
        }
        if !self.block_updates.is_empty() {
            let _t = timings::scope("Plugins — mises à jour de blocs programmées");
            self.scheduled_block_updates();
        }
        if crate::data::plugin_recipes::stamp() != self.recipes_stamp {
            let _t = timings::scope("Plugins — recettes envoyées aux joueurs");
            self.refresh_plugin_recipes();
        }
        {
            let _t = timings::scope("Tick — eau et lave");
            self.flow_liquids();
        }
        {
            let _t = timings::scope("Tick — redstone");
            self.redstone_tick();
        }
        {
            let _t = timings::scope("Tick — blocs de commande");
            self.command_blocks_tick();
        }
        if !self.npcs.is_empty() {
            let _t = timings::scope("Tick — PNJ des plugins");
            self.move_npcs();
        }
        {
            let _t = timings::scope("Tick — animaux");
            if self.tick.is_multiple_of(20) {
                // Chunks vus par les joueurs : le cache de terrain en garde au moins autant
                let wanted: usize = self
                    .clients
                    .values()
                    .filter(|c| c.joined)
                    .map(|c| ((2 * c.radius + 3) * (2 * c.radius + 3)) as usize)
                    .sum();
                self.world.keep_chunks(wanted);
            }
            // Générateurs de monstres : leur attente se compte en ticks, comme dans le jeu
            self.spawners_tick();
            if self.tick % 20 == 7 {
                self.stream_mobs();
                self.populate_chunks();
            }
            if self.tick % 20 == 13 {
                self.monsters_tick();
            }
            self.kin_world_tick();
            if !self.mobs.is_empty() {
                self.move_mobs();
            }
            self.hives_tick();
            if !self.spits.is_empty() {
                self.move_spits();
            }
            if self.tick % 10 == 3 {
                self.show_mobs();
            }
        }
        if self.tick.is_multiple_of(4) {
            let _t = timings::scope("Tick — écrans ouverts (coffres, fours)");
            self.watch_containers();
            self.lids_tick();
            self.sync_pairs();
            self.menus_tick();
        }
        self.release_buttons();
        if self.tick % 5 == 2 {
            self.show_armor();
        }
        {
            let _t = timings::scope("Tick — effets des joueurs");
            self.effects_tick();
            self.flight_tick();
            self.composters_tick();
            self.campfires_tick();
            if self.tick % 20 == 9 {
                self.fire_tick();
                self.query_refresh();
            }
        }
        {
            let _t = timings::scope("Tick — TNT et explosions");
            self.tnt_tick();
            self.fangs_tick();
            self.vibrations_tick();
        }
        {
            let _t = timings::scope("Tick — feu (flammes)");
            self.fires_tick(self.tick % 10);
        }
        if self.tick % 10 == 4 {
            let _t = timings::scope("Tick — feu (brûlures)");
            self.burn_tick();
        }
        if self.tick % 5 == 1 {
            self.air_tick();
        }
        if self.tick % 10 == 6 {
            let _t = timings::scope("Tick — cactus, magma, étouffement");
            self.contact_tick();
        }
        if self.tick.is_multiple_of(2) {
            self.frost_tick();
            self.trader_tick();
        }
        self.boats_tick();
        self.fixtures_tick();
        self.carts_tick();
        self.beacons_tick();
        self.maps_tick();
        self.fishing_tick();
        self.crossbows_tick();
        if self.tick % 20 == 7 {
            let _t = timings::scope("Tick — météo et noyade des créatures");
            self.weather_tick();
            self.mob_air_tick();
        }
        // Le jour et la nuit : l'heure avance chez tous les joueurs (le jeu ne la fait
        // pas avancer seul), une fois par seconde
        if self.tick.is_multiple_of(20) {
            self.broadcast(
                bedrock::ID_SET_TIME,
                &bedrock::set_time(self.world_time().rem_euclid(i32::MAX as i64) as i32),
                None,
            );
        }
        {
            let _t = timings::scope("Tick — envoi du terrain (chunks)");
            self.transfer_timeouts();
            self.pending_transfers();
            self.send_queued_chunks();
        }
        {
            let _t = timings::scope("Tick — surveillance des connexions");
            self.watch_freezes();
            self.run_probes();
        }
        {
            let _t = timings::scope("Tick — joueurs vus par les autres");
            self.broadcast_players();
        }
        if self.tick.is_multiple_of(20) {
            self.check_deadlines();
        }
    }

    /// Fait tourner le serveur jusqu'à `stop`, la commande `stop` ou un plugin.
    /// Chiffre un pack de `resource_packs/`, en arrière-plan (un gros pack prend plusieurs
    /// secondes). Écrit `<nom>-chiffre.mcpack` et sa clé à côté ; l'original n'est pas touché.
    fn encrypt_pack_file(&self, file: &str) -> Result<(), String> {
        // (un simple nom de fichier : rien qui sorte du dossier des packs)
        if file.is_empty()
            || file.len() > 128
            || file.contains(['/', '\\'])
            || file.contains("..")
            || file.starts_with('.')
        {
            return Err(
                "donnez le nom d'un fichier du dossier resource_packs/, sans chemin".into(),
            );
        }
        let path = self.cfg.root.join("resource_packs").join(file);
        if !path.is_file() {
            return Err(format!(
                "resource_packs/{} introuvable",
                crate::log::clean(file, 128)
            ));
        }
        let shown = file.to_string();
        std::thread::Builder::new()
            .name("chiffrement".into())
            .spawn(move || match crate::utils::pack_crypt::encrypt_file(&path) {
                Ok((out, count)) => {
                    let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    info!("Pack chiffré : resource_packs/{} ({} fichiers chiffrés), clé dans {}.key", name, count, name);
                    info!("Pour l'envoyer aux joueurs : mettez {} dans resource_packs.yml à la place de {}, puis redémarrez", name, shown);
                }
                Err(e) => warn!("Chiffrement de {} : {}", shown, e),
            })
            .map(|_| ())
            .map_err(|e| format!("impossible de lancer le chiffrement : {}", e))
    }

    /// Relit la liste des objets et blocs désactivés.
    fn load_disabled(&mut self) {
        if let Ok(text) = std::fs::read_to_string(self.cfg.root.join("disabled.txt")) {
            self.disabled = text
                .lines()
                .map(|l| {
                    l.trim()
                        .trim_start_matches("minecraft:")
                        .to_ascii_lowercase()
                })
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            if !self.disabled.is_empty() {
                info!(
                    "{} objet(s) ou bloc(s) désactivé(s) (disabled.txt)",
                    self.disabled.len()
                );
            }
        }
    }

    /// Enregistre la liste des objets et blocs désactivés.
    fn save_disabled(&self) {
        let mut names: Vec<&String> = self.disabled.iter().collect();
        names.sort_unstable();
        let text: String = std::iter::once(
            "# Objets et blocs désactivés : un nom par ligne (voir docs/API.md)".to_string(),
        )
        .chain(names.into_iter().cloned())
        .map(|l| l + "\n")
        .collect();
        if let Err(e) = std::fs::write(self.cfg.root.join("disabled.txt"), text) {
            warn!("disabled.txt : {}", e);
        }
    }

    /// L'objet tenu par ce joueur est-il désactivé (sans le prévenir) ?
    fn held_is_disabled(&self, addr: &SocketAddr) -> bool {
        if self.disabled.is_empty() {
            return false;
        }
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let name = self.held_name(c);
        !name.is_empty()
            && self
                .disabled
                .contains(name.trim_start_matches("minecraft:"))
    }

    /// L'objet tenu par ce joueur est-il désactivé ? Si oui, il en est prévenu et son
    /// inventaire lui est renvoyé (le jeu a pu mimer l'action).
    fn held_disabled(&mut self, addr: &SocketAddr) -> bool {
        if !self.held_is_disabled(addr) {
            return false;
        }
        // (un même geste arrive souvent en plusieurs paquets : le joueur n'est prévenu qu'une
        // fois par seconde)
        let tick = self.tick;
        let tell = match self.clients.get_mut(addr) {
            Some(c) if tick.saturating_sub(c.told_off_at) >= 20 || c.told_off_at == 0 => {
                c.told_off_at = tick.max(1);
                true
            }
            _ => false,
        };
        if tell {
            self.reply(Some(*addr), "§cCet objet est désactivé sur ce serveur");
        }
        self.send_inventory(addr);
        true
    }

    /// Ouvre l'API de gestion si `api.port` le demande.
    fn open_api(&mut self) {
        if self.cfg.api_port == 0 && !self.cfg.api_test {
            return;
        }
        let opened = api::load_token(&self.cfg.root, "api-token.txt")
            .and_then(|token| {
                Ok((
                    token,
                    api::load_token(&self.cfg.root, "api-admin-token.txt")?,
                ))
            })
            .and_then(|tokens| {
                let tokens: api::Tokens = Arc::new(std::sync::RwLock::new(tokens));
                self.api_tokens = Some(tokens.clone());
                let (tx, rx) = mpsc::channel();
                let addr = api::start(&self.cfg.api_bind, self.cfg.api_port, tokens, tx)?;
                self.api_rx = Some(rx);
                Ok(addr)
            });
        match opened {
            Ok(addr) => {
                self.api_addr = Some(addr);
                info!("Tableau de bord et API de gestion sur http://{} — jetons dans api-token.txt (lecture) et api-admin-token.txt (actions)", addr);
                if !addr.ip().is_loopback() {
                    warn!("L'API écoute hors de cette machine sans chiffrement : placez-la derrière un tunnel SSH ou un serveur HTTPS");
                }
                // (les tests lisent ici le port choisi par le système)
                if self.cfg.api_test {
                    let _ =
                        std::fs::write(self.cfg.root.join("api-port.txt"), addr.port().to_string());
                }
            }
            Err(e) => {
                error!(
                    "API de gestion : impossible de l'ouvrir sur {}:{} ({})",
                    self.cfg.api_bind, self.cfg.api_port, e
                );
                self.start_failed = true;
            }
        }
    }

    /// Vrai si le serveur s'est arrêté faute d'avoir pu ouvrir un de ses ports.
    pub fn start_failed(&self) -> bool {
        self.start_failed
    }

    pub fn run(&mut self, stop: &AtomicBool, console: &Receiver<String>) {
        self.load_disabled();
        self.open_api();
        self.open_remote();
        self.load_plugins();
        info!("Serveur prêt — tapez « help » pour l'aide");
        if let Ok(a) = self.local_addr() {
            info!(
                "Transport de test ouvert sur {} (cette machine seulement)",
                a
            );
        }
        match GameData::load(std::path::Path::new("data")) {
            Ok(d) => {
                info!("Données du jeu chargées : {} objets, {} blocs ({} états)", d.items.len(), d.block_count(), d.state_count());
                if let Some((proto, _)) = crate::data::newest_published(std::path::Path::new("data")) {
                    info!("Données du jeu : celles du protocole {} (Bedrock {}), téléchargées depuis bedrock-data", proto, crate::versions::name(proto));
                }
                self.blocks = Some(d.block_registry());
                self.plugin_blocks = Some(Arc::new(d.block_names_for_plugins()));
                crate::item::set_limits(d.items.iter().map(|i| (i.id, i.name.as_str())));
                if let Some(banner) = d.item("banner") {
                    crate::item::banner::set_banner_id(banner.id);
                }
                if let Some(shield) = d.item("shield") {
                    crate::item::banner::set_shield_id(shield.id);
                }
                self.data = Some(Arc::new(d));
                self.items_level = 2;
                // Objets créés par les plugins, chargés juste avant
                self.register_custom_items();
                self.refresh_templates();
            }
            Err(e) => warn!("Données du jeu absentes ({}) : seuls quelques blocs sont disponibles. Placez le dossier « data » à côté du serveur.", e),
        }
        // Les tables de butin inscrites au chargement des plugins, maintenant que les objets
        // (du jeu et des plugins) sont connus
        self.items_ready();
        self.load_captured(std::path::Path::new("data"));
        (self.packs, self.force_packs) =
            crate::utils::packs::load_dir(&self.cfg.root.join("resource_packs"));
        self.prepare_pack_batches();
        self.load_ops();
        self.load_groups();
        self.load_world_files();
        self.autoload_realms();
        self.start_signaling();
        // Un port déjà pris (un autre serveur tourne ?) : inutile de rester ouvert à moitié
        if self.start_failed {
            error!("Un port du serveur n'a pas pu être ouvert (déjà pris par un autre programme ?) : le serveur s'arrête");
            self.running = false;
        }
        let mut events = Vec::new();
        let mut next_tick = Instant::now() + TICK;
        while self.running && !stop.load(Ordering::Relaxed) {
            let read = {
                let mut read = {
                    let _t = timings::scope("Réseau — lecture du transport de test");
                    self.local.poll(&mut events)
                };
                if let Some(n) = self.nether.as_mut() {
                    let _t = timings::scope("Réseau — lecture NetherNet");
                    read += n.poll(&mut events);
                }
                if self.link.is_on() {
                    let _t = timings::scope("Réseau — lecture de la liaison proxy");
                    let (nether, clients) = (&self.nether, &self.clients);
                    read += self.link.poll(&mut events, &|a| {
                        clients.contains_key(a)
                            || nether.as_ref().map(|n| n.in_use(a)).unwrap_or(false)
                    });
                    self.apply_network_ops();
                }
                read
            };
            let _received = if events.is_empty() {
                None
            } else {
                Some(timings::scope("Paquets reçus — traitement"))
            };
            for ev in std::mem::take(&mut events) {
                let addr = match &ev {
                    NetEvent::Connected(a)
                    | NetEvent::Packet(a, _)
                    | NetEvent::Disconnected(a, _) => *a,
                };
                self.enter_home(&addr);
                // Filet de sécurité : un bug déclenché par un paquet ne ferme que ce joueur.
                let res = crate::utils::crash::guarded(|| self.on_event(ev));
                if res.is_err() {
                    error!(
                        "Erreur interne en traitant un paquet de {} : joueur déconnecté",
                        addr
                    );
                    self.violation(&addr, "erreur interne");
                }
            }
            self.enter_main();
            drop(_received);
            {
                let _t = timings::scope("Logins — vérification");
                self.poll_logins();
            }
            while let Ok(line) = console.try_recv() {
                let _t = timings::scope("Console");
                self.command(&line);
                self.enter_main();
            }
            self.rcon_tick();
            let now = Instant::now();
            if now >= next_tick {
                let _tick = timings::scope("Tick complet");
                timings::tick();
                self.measure(now, now.duration_since(next_tick));
                self.tick += 1;
                next_tick += TICK;
                // Mises à jour de Basalt et des plugins : une seule vérification, juste après le
                // démarrage (et celle des plugins après un reload), sur un fil à part
                if self.updates_next.is_some_and(|t| now >= t) {
                    self.updates_next = None;
                    if self.cfg.update_check && !self.updates_reload {
                        crate::plugin::updates::check_basalt();
                    }
                    self.updates_reload = false;
                    if self.cfg.plugin_update_check {
                        let installed = self
                            .plugins
                            .catalog()
                            .plugins
                            .iter()
                            .map(|(m, _)| (m.name.clone(), m.version.clone()))
                            .collect();
                        self.plugin_updates.check(installed);
                    }
                }
                if now.duration_since(self.last_save) > Duration::from_secs(60) {
                    let _t = timings::scope("Tick — sauvegarde du monde et des joueurs");
                    self.last_save = now;
                    self.save_worlds();
                    self.each_world(|s| s.save_players());
                }
                // Retard de quelques ticks (pause du système, pic de travail) : les ticks manqués
                // sont rattrapés aussitôt, l'un après l'autre, comme dans le jeu. Au-delà d'une
                // seconde de retard, on repart de maintenant plutôt que d'enchaîner les ticks.
                if next_tick + MAX_CATCH_UP < now {
                    next_tick = now + TICK;
                }
                self.poll_world_jobs();
                self.backup_tick();
                let info = self.info();
                self.plugins.set_info(&info, self.tick);
                self.collect_chunks();
                self.each_world(|s| s.world_tick());
                {
                    let _t = timings::scope("Tick — API de gestion");
                    self.api_tick();
                    self.enter_main();
                }
                // Résultats des recherches /locate
                while let Ok((to, message)) = self.locate_rx.try_recv() {
                    if to
                        .map(|a| self.client_anywhere(&a).is_some())
                        .unwrap_or(true)
                    {
                        self.reply(to, &message);
                    }
                }
                {
                    let _t = timings::scope("Tick — minuteries des plugins");
                    self.plugins.run_timers(self.tick);
                }
                {
                    let _t = timings::scope("Tick — actions demandées par les plugins");
                    self.apply_actions();
                }
                {
                    let _t = timings::scope("Tick — signalisation NetherNet");
                    self.poll_signaling();
                    self.answer_joins();
                }
                if self.tick.is_multiple_of(20) {
                    let players: Vec<String> = self
                        .everyone()
                        .into_iter()
                        .filter(|(_, _, c)| c.joined)
                        .map(|(w, _, c)| format!("{} ({})", c.name.clone().unwrap_or_default(), w))
                        .take(40)
                        .collect();
                    let plugins: Vec<String> = self
                        .plugins
                        .catalog()
                        .plugins
                        .iter()
                        .map(|(m, _)| format!("{} {}", m.name, m.version))
                        .collect();
                    crate::utils::crash::set_context(format!("Tick : {}\nMondes ouverts : {}\nJoueurs ({}) : {}\nPlugins ({}) : {}\nProtocole : {} ({})", self.tick, self.world_names().join(", "), players.len(), players.join(", "), plugins.len(), plugins.join(", "), self.cfg.protocol, self.cfg.game_version));
                }
                if self.tick.is_multiple_of(20) {
                    let _t = timings::scope("Tick — clés Xbox et délais de connexion");
                    self.poll_auth();
                }
            }
            {
                let _t = timings::scope("Réseau — envoi");
                self.flush_outboxes();
                self.local.flush();
                self.link.flush();
                if let Some(n) = self.nether.as_mut() {
                    n.flush(&mut events);
                }
            }
            if read == 0 {
                // Rien à lire : on rend la main au système au lieu de tourner à vide.
                // Cette pause est mesurée : si le système met bien plus d'une milliseconde à
                // rendre la main, c'est la machine (processeur partagé) qui cause les à-coups.
                let _t = timings::scope("Pause de 1 ms (au-delà : la machine fait attendre)");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // Arrêt (commande ou signal), dans l'ordre de PocketMine : les données des joueurs
        // sont enregistrées, les plugins désactivés (et attendus), puis le monde écrit.
        self.running = false;
        info!("Enregistrement des joueurs…");
        self.each_world(|s| s.save_players());
        // Les plugins finissent ce qu'ils faisaient et reçoivent leur événement disable ; ce
        // qu'ils demandent à ce moment-là (messages, données des joueurs) est encore appliqué
        let count = self.plugins.catalog().plugins.len();
        if count > 0 {
            info!("Désactivation des plugins ({})…", count);
            if self.plugins.shutdown() {
                info!("Plugins désactivés");
            } else {
                warn!("Le fil des plugins s'est arrêté avant la fin de leur désactivation");
            }
            self.apply_actions();
            // Un plugin a pu modifier un joueur en se désactivant : dernière écriture
            self.each_world(|s| {
                for c in s.clients.values().filter(|c| c.joined && c.data.is_some()) {
                    s.store_player(c);
                }
            });
        }
        // Les joueurs encore là (ceux qu'aucun plugin n'a renvoyés ailleurs) sont déconnectés,
        // chacun dans sa langue ; le message part tout de suite, avant l'enregistrement
        let addrs: Vec<(SocketAddr, String)> = self
            .everyone()
            .into_iter()
            .filter(|(_, _, c)| c.stage != Stage::Done)
            .map(|(_, a, c)| (*a, c.lang.clone()))
            .collect();
        let leaving = addrs.len();
        for (a, lang) in &addrs {
            if self.link.has(a) {
                // Derrière le proxy : pas de déconnexion, le proxy ramène le joueur sur le
                // serveur de repli (écran vidé d'abord, comme pour un transfert)
                self.enter_home(a);
                self.clear_screen(a);
                continue;
            }
            self.send(
                a,
                bedrock::ID_DISCONNECT,
                &bedrock::disconnect(&crate::lang::phrase(lang, "Serveur arrêté.")),
            );
        }
        self.flush_outboxes();
        if leaving > 0 {
            info!("{} joueur(s) déconnecté(s)", leaving);
        }
        info!("Enregistrement du monde…");
        // (la glace des semelles givrantes ne doit pas rester dans le monde enregistré)
        self.each_world(|s| {
            s.melt_frost();
            s.save_world();
        });
        // Tout ce qui attend d'être écrit sur le disque l'est avant de s'arrêter, sans limite
        // de temps : rien ne doit rester à moitié enregistré
        crate::background::DISK
            .flush_all(|secs| info!("Écriture sur le disque en cours ({} s)…", secs));
        info!("Tout est enregistré");
        // (le temps que le message de déconnexion parte, si l'enregistrement a été immédiat)
        if leaving > 0 {
            std::thread::sleep(Duration::from_millis(400));
        }
        self.local.shutdown();
        self.link.shutdown();
        if let Some(n) = self.nether.as_mut() {
            n.shutdown();
        }
        info!("Serveur arrêté");
    }
}

#[cfg(test)]
mod tests {
    /// Derrière un proxy, chaque serveur a sa propre plage de numéros d'entités, sous ceux
    /// des joueurs ; seul, il commence à 1.
    #[test]
    fn proxied_servers_take_their_own_entity_ids() {
        let mut cfg = crate::config::Config::default();
        assert_eq!(super::first_entity_id(&cfg), 1);
        cfg.proxy_enabled = true;
        let mut seen = std::collections::HashSet::new();
        for port in 0..64u16 {
            cfg.port = 20_000 + port;
            let id = super::first_entity_id(&cfg);
            assert!(id >= 1 << 24 && id + (1 << 24) <= 1 << 39, "{}", id);
            assert_eq!(id % (1 << 24), 0);
            seen.insert(id);
        }
        assert!(
            seen.len() > 50,
            "plages trop souvent les mêmes : {}",
            seen.len()
        );
    }

    /// Le budget de positions : peu de monde, tout le monde est suivi de près ; dans une
    /// foule, le milieu et les lointains ralentissent, sans jamais passer devant les voisins.
    #[test]
    fn position_rings_follow_the_budget() {
        // Dix joueurs autour : tous suivis 20 fois par seconde
        assert_eq!(super::ring_cadence(900, 1, 4, 4, 2), (1, 1));
        // Sans limite (0 dans la config), même mille joueurs le sont
        assert_eq!(super::ring_cadence(1_000_000, 1, 25, 155, 820), (1, 1));
        // Budget de combat en masse (2500) à mille joueurs : le milieu environ 7 fois par seconde
        assert_eq!(super::ring_cadence(2500, 1, 45, 137, 818).0, 3);
        // Cinq cents joueurs : le milieu environ 5 fois par seconde, les lointains toutes les 2 s
        let (mid, far) = super::ring_cadence(900, 1, 12, 75, 400);
        assert!((3..=5).contains(&mid) && far == 40, "{} {}", mid, far);
        // Mille joueurs : le milieu au plus lent (3 fois par seconde), les lointains aussi
        assert_eq!(super::ring_cadence(900, 2, 25, 155, 820), (6, 40));
        // Un jeu en retard (voisins toutes les 10 ticks) : rien ne va plus vite que les voisins
        let (mid, far) = super::ring_cadence(112, 10, 3, 3, 3);
        assert!(mid >= 10 && far >= mid);
    }

    #[test]
    fn bots_from_elsewhere_need_the_key_of_the_server() {
        let key = "une-cle-bien-longue-0123";
        assert!(super::bot_key_ok(key, Some(key)));
        assert!(!super::bot_key_ok(key, Some("une-cle-bien-longue-0124")));
        assert!(!super::bot_key_ok(key, None));
        assert!(
            !super::bot_key_ok("", Some("")),
            "sans clé réglée, rien n'entre"
        );
        assert!(
            !super::bot_key_ok("courte", Some("courte")),
            "une clé trop courte n'ouvre rien"
        );
    }

    #[test]
    fn a_shield_only_covers_what_is_in_front() {
        // Tourné vers le sud (z croissant)
        assert!(super::facing(0.0, (0.0, 3.0)));
        assert!(super::facing(0.0, (2.0, 0.5)));
        assert!(
            !super::facing(0.0, (0.0, -3.0)),
            "dans le dos, rien n'est paré"
        );
        // Tourné vers l'ouest (x décroissant) : 90 degrés
        assert!(super::facing(90.0, (-3.0, 0.0)));
        assert!(!super::facing(90.0, (3.0, 0.0)));
        assert!(!super::facing(0.0, (0.0, 0.0)));
    }

    #[test]
    fn join_requests_are_capped_per_address() {
        let mut recent = std::collections::VecDeque::new();
        let (a, b): (std::net::IpAddr, std::net::IpAddr) = (
            "203.0.113.7".parse().unwrap(),
            "203.0.113.8".parse().unwrap(),
        );
        let start = std::time::Instant::now();
        for _ in 0..10 {
            assert!(super::join_allowed(&mut recent, a, start, 10));
        }
        assert!(
            !super::join_allowed(&mut recent, a, start, 10),
            "la onzième est refusée"
        );
        assert!(
            super::join_allowed(&mut recent, b, start, 10),
            "une autre adresse n'est pas gênée"
        );
        let later = start + super::JOIN_WINDOW;
        assert!(
            super::join_allowed(&mut recent, a, later, 10),
            "la fenêtre passée, l'adresse revient"
        );
        assert_eq!(recent.len(), 1);
    }

    use super::*;

    /// La mémoire du serveur se mesure sous Linux et macOS (« status », API, rapports).
    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn the_server_memory_is_measured() {
        let mb = memory_mb().expect("mémoire mesurée");
        assert!(mb < 1 << 20, "{} Mo", mb);
    }

    /// Objets jetés par une demande d'inventaire (glissés hors de l'inventaire, ou depuis une
    /// case) : chacun garde la case d'où il vient, pour l'y remettre si un plugin annule.
    #[test]
    fn a_dropped_stack_remembers_where_it_came_from() {
        use bedrock::{SlotRef, StackAction, StackRequest};
        let at = |container: u8, slot: u8| SlotRef {
            container,
            slot,
            net_id: 0,
            dynamic: None,
        };
        let request = |actions: Vec<StackAction>| StackRequest {
            id: -1,
            actions,
            created: None,
            created_count: 0,
            created_meta: 0,
            texts: Vec::new(),
            created_ench: 0,
        };
        let mut inv = PlayerWindows::new();
        inv.main.slots[14] = inventory::ItemStack::new(1, 8, 3);
        inv.main.slots[22] = inventory::ItemStack::new(2, 5, 4);
        let mut dropped = Vec::new();
        // La souris prend la case 22, puis la jette hors de l'inventaire
        Server::run_stack_request(
            &mut inv,
            &request(vec![StackAction::Take {
                count: 5,
                from: at(12, 22),
                to: at(59, 0),
            }]),
            None,
            None,
            None,
            None,
            &mut dropped,
            &HashMap::new(),
        )
        .unwrap();
        Server::run_stack_request(
            &mut inv,
            &request(vec![
                StackAction::Drop {
                    count: 5,
                    from: at(59, 0),
                },
                StackAction::Drop {
                    count: 2,
                    from: at(12, 14),
                },
            ]),
            None,
            None,
            None,
            None,
            &mut dropped,
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(dropped.len(), 2);
        assert_eq!(dropped[0].1, (Target::Cursor, 0));
        assert_eq!(dropped[1].1, (Target::Player, 14));
        // Annulés : chacun revient dans sa case, rien dans la première case libre
        for (stack, from) in dropped {
            inv.put_back(from, stack);
        }
        assert!(inv.main.slots[0].is_empty());
        assert!(inv.cursor.slots[0].is_empty());
        assert_eq!((inv.main.slots[22].id, inv.main.slots[22].count), (2, 5));
        assert_eq!((inv.main.slots[14].id, inv.main.slots[14].count), (1, 8));
    }

    /// Échange avec un villageois : le prix quitte la case du villageois, le produit arrive ;
    /// payer moins que le prix, ou une autre monnaie, est refusé.
    #[test]
    fn a_trade_takes_the_price_and_gives_the_goods() {
        use bedrock::{SlotRef, StackAction, StackRequest};
        let at = |container: u8, slot: u8| SlotRef {
            container,
            slot,
            net_id: 0,
            dynamic: None,
        };
        let deal = mobs::TradeDeal {
            mob: 7,
            index: 0,
            times: 1,
            xp: 2,
            a: (500, 3),
            b: None,
            sell: (600, 1),
        };
        let request = |pay: u8| StackRequest {
            id: -1,
            actions: vec![
                StackAction::CraftRecipe {
                    recipe: 1_000_000,
                    times: 1,
                },
                StackAction::Results,
                StackAction::Destroy {
                    count: pay,
                    from: at(47, 4),
                },
                StackAction::Take {
                    count: 1,
                    from: at(60, 50),
                    to: at(59, 0),
                },
            ],
            created: None,
            created_count: 0,
            created_meta: 0,
            texts: Vec::new(),
            created_ench: 0,
        };
        let mut inv = PlayerWindows::new();
        inv.add(500, 5);
        // Le joueur dépose ses émeraudes dans la case du villageois
        assert!(inv
            .apply(inventory::Action::Move {
                count: 5,
                from: (Target::Player, 0),
                to: inventory::resolve(47, 4).unwrap()
            })
            .is_some());
        let mut dropped = Vec::new();
        // Payer deux quand il en faut trois : refusé, rien ne bouge
        assert!(Server::run_stack_request(
            &mut inv,
            &request(2),
            Some(600),
            None,
            Some(&deal),
            None,
            &mut dropped,
            &HashMap::new()
        )
        .is_none());
        assert_eq!(inv.craft.slots[4].count, 5);
        // Le juste prix : trois émeraudes en moins, l'objet au bout du curseur
        let changed = Server::run_stack_request(
            &mut inv,
            &request(3),
            Some(600),
            None,
            Some(&deal),
            None,
            &mut dropped,
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            (
                inv.craft.slots[4].count,
                inv.cursor.slots[0].id,
                inv.cursor.slots[0].count
            ),
            (2, 600, 1)
        );
        // La case du villageois est annoncée au jeu sous son nom (47, case 4)
        assert!(changed.iter().any(|c| (c.0, c.1, c.2) == (47, 4, 2)));
        // Une autre monnaie dans la case : refusé
        let wrong = mobs::TradeDeal {
            a: (501, 2),
            ..deal.clone()
        };
        assert!(Server::run_stack_request(
            &mut inv,
            &request(2),
            Some(600),
            None,
            Some(&wrong),
            None,
            &mut dropped,
            &HashMap::new()
        )
        .is_none());
    }

    /// Plusieurs actions « fabriquer » dans une même demande : chacune recréait le résultat
    /// (pris entre les deux), la grille ou la case du villageois n'étant vérifiée qu'une fois
    /// à la fin. Deux échanges pour le prix d'un : refusé.
    #[test]
    fn two_craft_actions_in_one_request_are_refused() {
        use bedrock::{SlotRef, StackAction, StackRequest};
        let at = |container: u8, slot: u8| SlotRef {
            container,
            slot,
            net_id: 0,
            dynamic: None,
        };
        let deal = mobs::TradeDeal {
            mob: 7,
            index: 0,
            times: 1,
            xp: 2,
            a: (500, 3),
            b: None,
            sell: (600, 1),
        };
        let craft = StackAction::CraftRecipe {
            recipe: 1_000_000,
            times: 1,
        };
        let take = StackAction::Take {
            count: 1,
            from: at(60, 50),
            to: at(59, 0),
        };
        let request = StackRequest {
            id: -1,
            actions: vec![
                craft,
                StackAction::Results,
                StackAction::Destroy {
                    count: 3,
                    from: at(47, 4),
                },
                take,
                // (le résultat, recréé après avoir été pris)
                craft,
                take,
            ],
            created: None,
            created_count: 0,
            created_meta: 0,
            texts: Vec::new(),
            created_ench: 0,
        };
        let mut inv = PlayerWindows::new();
        inv.add(500, 5);
        assert!(inv
            .apply(inventory::Action::Move {
                count: 5,
                from: (Target::Player, 0),
                to: inventory::resolve(47, 4).unwrap()
            })
            .is_some());
        let mut dropped = Vec::new();
        assert!(Server::run_stack_request(
            &mut inv,
            &request,
            Some(600),
            None,
            Some(&deal),
            None,
            &mut dropped,
            &HashMap::new()
        )
        .is_none());
        assert_eq!(
            (inv.craft.slots[4].count, inv.cursor.slots[0].count),
            (5, 0)
        );
    }

    /// Ateliers : le résultat calculé par le serveur n'est donné que si les cases de l'atelier
    /// perdent ce qu'il consomme.
    /// L'objet qu'un plugin donne, avec ou sans nom et description.
    #[test]
    fn a_plugin_item_carries_its_name_and_lore() {
        assert_eq!(
            Server::plugin_item("minecraft:diamond"),
            ("minecraft:diamond", 0)
        );
        let (item, label) =
            Server::plugin_item("minecraft:diamond_sword\t§bLame de plugin\tligne 1\u{1f}ligne 2");
        assert_eq!(item, "minecraft:diamond_sword");
        assert_eq!(
            crate::item::label::get(label),
            Some((
                "§bLame de plugin".to_string(),
                vec!["ligne 1".to_string(), "ligne 2".to_string()]
            ))
        );
        // (une description seule, sans nom)
        // Les enchantements, quatrième champ : noms du jeu, les inconnus sont ignorés
        let sheet = "minecraft:diamond_sword\tLame\t\tsharpness=3,unbreaking=1,inconnu=2";
        assert_eq!(Server::plugin_item(sheet).0, "minecraft:diamond_sword");
        let ench = Server::plugin_ench(sheet);
        assert_eq!(
            (
                ench.level(crate::item::enchant::SHARPNESS),
                ench.level(crate::item::enchant::UNBREAKING),
                ench.list().len()
            ),
            (3, 1, 2)
        );
        assert!(Server::plugin_ench("minecraft:stick").is_empty());
        let (_, only_lore) = Server::plugin_item("minecraft:stick\t\tune ligne");
        assert_eq!(
            crate::item::label::get(only_lore).map(|l| l.1.len()),
            Some(1)
        );
    }

    #[test]
    fn stations_consume_what_they_use() {
        use bedrock::{SlotRef, StackAction, StackRequest};
        use inventory::ItemStack;
        let at = |container: u8, slot: u8| SlotRef {
            container,
            slot,
            net_id: 0,
            dynamic: None,
        };
        let request = |actions: Vec<StackAction>| StackRequest {
            id: -1,
            actions,
            created: None,
            created_count: 0,
            created_meta: 0,
            texts: Vec::new(),
            created_ench: 0,
        };
        let mut dropped = Vec::new();
        // Tailleur de pierre : un bloc (700) donne deux dalles (701)
        let mut inv = PlayerWindows::new();
        inv.add(700, 4);
        assert!(inv
            .apply(inventory::Action::Move {
                count: 4,
                from: (Target::Player, 0),
                to: inventory::resolve(53, 3).unwrap()
            })
            .is_some());
        let cut = stations::StationCraft {
            result: ItemStack::new(701, 2, 0),
            consumed: vec![(3, 1, 1)],
            levels: 0,
            enchanted: false,
            xp: 0,
            map_job: None,
        };
        let take = StackAction::Take {
            count: 2,
            from: at(60, 50),
            to: at(59, 0),
        };
        let free = request(vec![
            StackAction::CraftRecipe {
                recipe: 5,
                times: 1,
            },
            StackAction::Results,
            take,
        ]);
        assert!(
            Server::run_stack_request(
                &mut inv,
                &free,
                None,
                None,
                None,
                Some(&cut),
                &mut dropped,
                &HashMap::new()
            )
            .is_none(),
            "résultat pris sans rien consommer"
        );
        let paid = request(vec![
            StackAction::CraftRecipe {
                recipe: 5,
                times: 1,
            },
            StackAction::Results,
            StackAction::Destroy {
                count: 1,
                from: at(53, 3),
            },
            take,
        ]);
        let changed = Server::run_stack_request(
            &mut inv,
            &paid,
            None,
            None,
            None,
            Some(&cut),
            &mut dropped,
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            (
                inv.craft.slots[3].count,
                inv.cursor.slots[0].id,
                inv.cursor.slots[0].count
            ),
            (3, 701, 2)
        );
        assert!(
            changed.iter().any(|c| (c.0, c.1, c.2) == (53, 3, 3)),
            "{:?}",
            changed
        );
        // Table d'enchantement : l'épée (800) revient enchantée à sa place, deux lapis (801) partent
        let mut inv = PlayerWindows::new();
        inv.add(800, 1);
        inv.add(801, 3);
        assert!(inv
            .apply(inventory::Action::Move {
                count: 1,
                from: (Target::Player, 0),
                to: inventory::resolve(22, 14).unwrap()
            })
            .is_some());
        assert!(inv
            .apply(inventory::Action::Move {
                count: 3,
                from: (Target::Player, 1),
                to: inventory::resolve(23, 15).unwrap()
            })
            .is_some());
        let result = ItemStack {
            ench: crate::item::Ench::default().with(9, 3),
            ..inv.craft.slots[14]
        };
        let made = stations::StationCraft {
            result,
            consumed: vec![(14, 1, 1), (15, 2, 2)],
            levels: 2,
            enchanted: true,
            xp: 0,
            map_job: None,
        };
        let enchant = |lapis: u8| {
            request(vec![
                StackAction::CraftRecipe {
                    recipe: 100_001,
                    times: 1,
                },
                StackAction::Results,
                StackAction::Destroy {
                    count: 1,
                    from: at(22, 14),
                },
                StackAction::Destroy {
                    count: lapis,
                    from: at(23, 15),
                },
                StackAction::Place {
                    count: 1,
                    from: at(60, 50),
                    to: at(22, 14),
                },
            ])
        };
        assert!(
            Server::run_stack_request(
                &mut inv,
                &enchant(1),
                None,
                None,
                None,
                Some(&made),
                &mut dropped,
                &HashMap::new()
            )
            .is_none(),
            "un lapis au lieu de deux"
        );
        assert!(inv.craft.slots[14].ench.is_empty());
        assert!(Server::run_stack_request(
            &mut inv,
            &enchant(2),
            None,
            None,
            None,
            Some(&made),
            &mut dropped,
            &HashMap::new()
        )
        .is_some());
        assert_eq!(
            (
                inv.craft.slots[14].id,
                inv.craft.slots[14].ench.level(9),
                inv.craft.slots[15].count
            ),
            (800, 3, 1)
        );
    }

    #[test]
    fn falls_hurt_like_in_the_game() {
        // Un demi-cœur par bloc au-delà de 3 blocs
        assert_eq!(fall_damage(2.0), 0.0);
        assert_eq!(fall_damage(3.0), 0.0);
        assert_eq!(fall_damage(3.4), 1.0);
        assert_eq!(fall_damage(10.0), 7.0);
        assert_eq!(fall_damage(23.0), 20.0);
    }
}

/// Blocs emportés par l'eau ou brûlés par la lave qui coule : herbes, fleurs, torches,
/// pousses, cultures, rails, poudre de redstone…
/// Codes de couleur tapés avec & (« &aBonjour ») -> codes du jeu (« §aBonjour »). Seuls
/// les codes connus, en minuscules, sont convertis : « R&D » reste tel quel.
fn ampersand_colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(&next) = chars.peek() {
                if "0123456789abcdefghijklmnopqrstuv".contains(next) {
                    out.push('§');
                    out.push(next);
                    chars.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

/// Hauteur des yeux d'un joueur au-dessus de ses pieds.
const EYE: f32 = crate::player::EYE_HEIGHT;

/// Personnage non joueur créé par un plugin : vu par les joueurs comme un joueur.
#[derive(Clone)]
struct Npc {
    id: i64,
    owner: String,
    name: String,
    /// Position des pieds
    pos: (f32, f32, f32),
    /// Déplacement par tick sur x et z
    velocity: (f32, f32),
    /// Vitesse de chute (blocs par tick)
    fall: f32,
    yaw: f32,
    /// Inclinaison du regard, en degrés
    pitch: f32,
    moved_tick: u64,
    /// Apparence donnée par le plugin (None : celle par défaut)
    skin: Option<Arc<crate::player::Skin>>,
}

fn washed_away(name: &str) -> bool {
    let n = name.trim_start_matches("minecraft:");
    if n.contains("seagrass") || n.contains("kelp") || n.contains("coral") || n == "sea_pickle" {
        return false; // plantes aquatiques : déjà dans l'eau
    }
    const PARTS: [&str; 16] = [
        "flower",
        "sapling",
        "torch",
        "rail",
        "short_grass",
        "tall_grass",
        "fern",
        "deadbush",
        "dead_bush",
        "redstone_wire",
        "tripwire",
        "tulip",
        "mushroom",
        "petals",
        "leaf_litter",
        "dry_grass",
    ];
    PARTS.iter().any(|p| n.contains(p))
        || matches!(
            n,
            "dandelion"
                | "poppy"
                | "allium"
                | "azure_bluet"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "wheat"
                | "carrots"
                | "potatoes"
                | "beetroot"
                | "snow_layer"
                | "web"
                | "bush"
                | "firefly_bush"
                | "wildflowers"
                | "sweet_berry_bush"
                | "lever"
                | "unpowered_repeater"
                | "unpowered_comparator"
        )
}

/// Paquets à partir de cette taille : compressés une fois et gardés (voir `Server::send`).
const CACHE_FROM: usize = 16 * 1024;

/// Empreinte rapide d'un contenu (FNV-1a sur des mots de 8 octets) : assez pour
/// reconnaître un paquet déjà compressé, avec sa taille et son identifiant.
fn quick_hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        h = (h ^ u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
            .wrapping_mul(0x0100_0000_01b3);
    }
    for &b in chunks.remainder() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}
