//! Boucle principale : relie le réseau, la console et les plugins.

mod actors;
mod api;
mod archaeology;
mod backups;
mod bans;
mod beacon;
mod block_use;
mod blocks;
mod boats;
mod books;
mod bundles;
mod camera;
mod carts;
mod chat;
mod chests;
mod combat;
mod command_blocks;
mod contact;
mod dripstone;
mod effects;
mod fire;
mod fishing;
mod flight;
mod forms;
mod gamerules;
mod ground_items;
mod growth;
mod handwork;
mod holding;
mod inventories;
mod latency;
mod lodestone;
mod login;
mod map;
mod maps;
mod menus;
mod mob_store;
mod mobs;
mod movement;
mod nature;
mod network;
mod ops;
mod packets;
mod pick;
mod placing;
mod players;
mod plugin_bridge;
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
mod ticks;
mod using;
mod visibility;
mod weather;
mod worlds;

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
        140 => " (réglage du monde)",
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

/// Blocs changés en une fois : envoyés un par un s'ils sont peu nombreux (jusqu'à
/// `EDIT_ONE_BY_ONE`), par sous-chunk (un paquet par sous-chunk touché) jusqu'à
/// `EDIT_BY_SUB_CHUNK`, sinon en renvoyant les chunks entiers. `blocks` vide = chunks entiers.
#[derive(Debug, Default)]
struct Outcome {
    changed: usize,
    chunks: Vec<(i32, i32)>,
    blocks: Vec<((i32, i32, i32), u32)>,
}

/// Au plus tant de blocs changés d'un coup envoyés un par un (paquet UpdateBlock chacun).
const EDIT_ONE_BY_ONE: usize = 512;
/// Au plus tant de blocs changés d'un coup envoyés par sous-chunk (UpdateSubChunkBlocks) ;
/// au-delà, renvoyer les chunks entiers coûte moins.
const EDIT_BY_SUB_CHUNK: usize = 16384;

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
/// Délai pour apparaître dans le monde après la connexion, ou après le dernier morceau de
/// pack envoyé : un jeu qui télécharge encore ses packs n'est pas « trop lent », seulement
/// un jeu qui n'avance plus.
const SPAWN_DEADLINE: Duration = Duration::from_secs(90);
/// Durée maximale de la connexion (packs compris), même pour un jeu qui avance encore :
/// au-delà, il occupe la place pour rien.
const JOIN_DEADLINE_MAX: Duration = Duration::from_secs(600);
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
/// File de la liaison du proxy à partir de laquelle un joueur relié est compté en retard
/// (comme SLOW_FLOOR pour NetherNet)
const SLOW_LINK_FLOOR: usize = 256 * 1024;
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

    /// Hauteur du corps, sans la taille : 0,6 couché par un plugin (`joueur:setSwimPose`), comme
    /// la zone de coups envoyée au jeu, sinon 1,8. Les projectiles, les poussées et la pose
    /// d'un bloc s'en servent : sans elle, une flèche touchait le vide au-dessus d'un joueur
    /// couché.
    fn body_height(&self) -> f32 {
        if self.swim_pose {
            0.6
        } else {
            1.8
        }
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
    /// Commandes bloquées par un plugin (`joueur:setInputPermission`), bits de
    /// `bedrock::INPUT_LOCKS`
    input_locks: u32,
    /// Couché comme à la nage, même hors de l'eau, à la demande d'un plugin
    /// (`joueur:setSwimPose`) : indicateur « nage » envoyé à lui et à ceux qui le voient
    swim_pose: bool,
    /// Ping mesuré (`latency.rs`) : sonde en attente (numéro, heure d'envoi), numéro de la
    /// suivante, tick où l'envoyer, et ping lissé en millisecondes (None : pas encore mesuré)
    ping_probe: Option<(i64, Instant)>,
    ping_seq: i64,
    ping_next: u64,
    ping_ms: Option<u32>,
    /// Ligne sous le pseudo, vue par les autres (`joueur:setScoreTag`) ; vide : aucune
    score_tag: String,
    /// Heure du jour propre à ce joueur (`joueur:setTime`) : envoyée à la place de celle du
    /// monde ; None : il voit l'heure du monde
    time_override: Option<i32>,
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
    /// Points d'absorption (cœurs jaunes) que l'effet absorption lui a donnés : les coups les
    /// usent avant la vie ; ils disparaissent à la fin de l'effet
    absorption: f32,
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
    /// Tick de la dernière course refusée (en arrière ou de côté), pour ne pas la lui
    /// redire à chaque mouvement
    sprint_denied_at: u64,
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
    /// Pose depuis la seconde main permise par un plugin (`joueur:setOffhandPlacing`)
    offhand_placing: bool,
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
    /// Modifications de livre : début de la fenêtre (tick) et modifications reçues dedans
    book_window: u64,
    book_count: u32,
    /// Renommages (enclume, cartographie) : début de la fenêtre (tick) et renommages dedans
    rename_window: u64,
    rename_count: u32,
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
    /// Le raccourci `spawn_quick` suit un changement de dimension : le jeu attend aussi
    /// « changement terminé ». (Faux pour une arrivée par transfert dans la même dimension.)
    spawn_dimension: bool,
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
    /// Objet gardé enfoncé (réglage `hold` d'un objet de plugin) : tick du début de l'appui
    /// et objet tenu. Vidé au relâchement, ou quand l'objet quitte la main.
    holding: Option<(u64, i16)>,
    /// Drapeau « se sert d'un objet » (manger, boire, bander l'arc…) tel que les autres joueurs
    /// l'ont reçu en dernier : `using_tick` le renvoie dès qu'il change
    using_shown: bool,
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
    /// Dernier signe d'avancée de la connexion (son début, puis chaque morceau de pack
    /// envoyé) : point de départ de SPAWN_DEADLINE
    join_progress: Instant,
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
    /// Messages de chat qui attendent la réponse en retard des plugins : id → (pseudo, message, depuis)
    late_chats: HashMap<u64, (String, String, Instant)>,
    /// Ouvertures de blocs (coffres…) qui attendent la réponse en retard des plugins : id → demande
    late_opens: HashMap<u64, inventories::LateOpen>,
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
    /// Durée de vie d'un objet au sol, en ticks (`monde:setItemLifetime`) ; 0 : ils ne
    /// disparaissent jamais d'eux-mêmes
    item_lifetime: u64,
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
    /// Commande d'un réglage des paramètres du jeu (SettingsCommand) : sans réponse
    quiet_suppressed: bool,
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
    /// Erreurs internes rattrapées dans le tick des mondes (instants), pour s'arrêter si
    /// elles se répètent au lieu de tourner en boucle sur un monde abîmé
    tick_faults: std::collections::VecDeque<Instant>,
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
    /// Couvercles tenus ouverts par un plugin (monde:setLidOpen)
    held_lids: HashSet<(i32, i32, i32)>,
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
    /// Objets au sol de chaque monde, pour les plugins (même cache que les créatures)
    ground_snaps: std::cell::RefCell<(u64, Arc<Vec<(String, Vec<crate::lua::GroundSnap>)>>)>,
    /// Dernière créature apparue par `summon_mob`
    last_summoned: Option<i64>,
    /// Créatures qu'un plugin vient de faire apparaître : (plugin, son numéro d'attente) →
    /// identifiant. `server.entities.spawn` rend la créature avant qu'elle n'existe ; ses
    /// ordres portent ce numéro (négatif), traduit ici.
    tickets: HashMap<(String, i64), i64>,
    /// Préréglages et chemins de caméra (ceux du jeu, puis ceux des plugins)
    cameras: camera::Cameras,
    /// Un skin de plugin a été montré ; et le jeu en a refusé un (ils ne sont plus employés)
    plugin_skins_shown: bool,
    /// Joueurs dont un plugin vient de changer l'apparence, à montrer après ses autres demandes.
    looks_changed: Vec<SocketAddr>,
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
    /// Plugin qui l'a lâché (`monde:dropItem`) et son numéro de suivi chez ce plugin
    owner: Option<(Arc<str>, i64)>,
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
            late_chats: HashMap::new(),
            late_opens: HashMap::new(),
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
            item_lifetime: ITEM_LIFETIME,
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
            quiet_suppressed: false,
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
            held_lids: HashSet::new(),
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
            tick_faults: std::collections::VecDeque::new(),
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
            ground_snaps: std::cell::RefCell::new((0, Arc::new(Vec::new()))),
            last_summoned: None,
            tickets: HashMap::new(),
            cameras: camera::Cameras::default(),
            plugin_skins_shown: false,
            looks_changed: Vec::new(),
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
        // La mesure de charge part du premier tick : le chargement (données, mondes, plugins)
        // compté dans la première fenêtre de cinq secondes donnait un faux « 4.0 ticks/s ».
        self.perf.window = Instant::now();
        self.perf.ticks = 0;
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
                self.each_world(|s| s.guarded_world_tick());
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
                    self.finish_late_events();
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

    /// Ce qu'une fabrication, un atelier ou un échange fait perdre à ses cases doit être
    /// consommé : un ingrédient « pris » vers le sac (ou jeté, ou échangé) au lieu d'être
    /// consommé passait la vérification case par case, et le joueur gardait l'ingrédient en
    /// plus du résultat. Refusé ; la même demande honnête (consommation) passe.
    #[test]
    fn ingredients_moved_out_instead_of_consumed_are_refused() {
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
            created_count: 4,
            created_meta: 0,
            texts: Vec::new(),
            created_ench: 0,
        };
        let craft = StackAction::CraftRecipe {
            recipe: 1_000_000,
            times: 1,
        };
        let take = |from: SlotRef, to: SlotRef| StackAction::Take { count: 1, from, to };
        let consume = |from: SlotRef| StackAction::Destroy { count: 1, from };
        let result = |to: SlotRef| StackAction::Take {
            count: 4,
            from: at(60, 50),
            to,
        };
        let bags = HashMap::new();

        // Établi : deux planches (500) donnent quatre bâtons (600)
        let planks = || {
            let mut inv = PlayerWindows::new();
            inv.craft.slots[28] = inventory::ItemStack::new(500, 1, 3);
            inv.craft.slots[30] = inventory::ItemStack::new(500, 1, 4);
            inv
        };
        let recipe = crate::data::Craft {
            times: 1,
            consumed: vec![(28, 1), (30, 1)],
            result: None,
        };
        let cheats = [
            // les planches vont au sac, les bâtons au curseur
            vec![
                craft,
                take(at(13, 28), at(12, 6)),
                take(at(13, 30), at(12, 7)),
                result(at(59, 0)),
            ],
            // une consommée, l'autre jetée
            vec![
                craft,
                consume(at(13, 28)),
                StackAction::Drop {
                    count: 1,
                    from: at(13, 30),
                },
                result(at(59, 0)),
            ],
            // une consommée, l'autre échangée contre la case vide du sac
            vec![
                craft,
                consume(at(13, 28)),
                StackAction::Swap {
                    a: at(13, 30),
                    b: at(12, 8),
                },
                result(at(59, 0)),
            ],
        ];
        for cheat in cheats {
            let mut inv = planks();
            let mut dropped = Vec::new();
            assert!(
                Server::run_stack_request(
                    &mut inv,
                    &request(cheat.clone()),
                    Some(600),
                    Some(&recipe),
                    None,
                    None,
                    &mut dropped,
                    &bags
                )
                .is_none(),
                "{:?}",
                cheat
            );
            assert_eq!(
                (inv.craft.slots[28].count, inv.craft.slots[30].count),
                (1, 1)
            );
            assert!(inv.main.slots.iter().all(|s| s.is_empty()) && dropped.is_empty());
        }
        let mut inv = planks();
        let mut dropped = Vec::new();
        assert!(Server::run_stack_request(
            &mut inv,
            &request(vec![
                craft,
                consume(at(13, 28)),
                consume(at(13, 30)),
                result(at(59, 0)),
            ]),
            Some(600),
            Some(&recipe),
            None,
            None,
            &mut dropped,
            &bags
        )
        .is_some());
        assert_eq!(
            (inv.cursor.slots[0].id, inv.cursor.slots[0].count),
            (600, 4)
        );
        assert!(inv.main.slots.iter().all(|s| s.is_empty()));

        // Tailleur de pierre : la pierre sortie de sa case, le résultat posé à sa place
        let stone = || {
            let mut inv = PlayerWindows::new();
            inv.craft.slots[3] = inventory::ItemStack::new(500, 1, 5);
            inv
        };
        let cut = stations::StationCraft {
            result: inventory::ItemStack::new(600, 2, 0),
            consumed: vec![(3, 1, 1)],
            levels: 0,
            enchanted: false,
            xp: 0,
            map_job: None,
        };
        let mut inv = stone();
        assert!(Server::run_stack_request(
            &mut inv,
            &request(vec![
                craft,
                take(at(53, 3), at(12, 0)),
                StackAction::Place {
                    count: 2,
                    from: at(60, 50),
                    to: at(53, 3),
                },
            ]),
            None,
            None,
            None,
            Some(&cut),
            &mut dropped,
            &bags
        )
        .is_none());
        assert_eq!(inv.craft.slots[3].id, 500);
        assert!(inv.main.slots[0].is_empty());
        let mut inv = stone();
        assert!(Server::run_stack_request(
            &mut inv,
            &request(vec![
                craft,
                consume(at(53, 3)),
                StackAction::Take {
                    count: 2,
                    from: at(60, 50),
                    to: at(12, 0),
                },
            ]),
            None,
            None,
            None,
            Some(&cut),
            &mut dropped,
            &bags
        )
        .is_some());
        assert_eq!((inv.main.slots[0].id, inv.main.slots[0].count), (600, 2));
        assert!(inv.craft.slots[3].is_empty());

        // Villageois : les émeraudes reprises de sa case au lieu d'être payées
        let deal = mobs::TradeDeal {
            mob: 7,
            index: 0,
            times: 1,
            xp: 2,
            a: (500, 3),
            b: None,
            sell: (600, 1),
        };
        let mut inv = PlayerWindows::new();
        inv.craft.slots[4] = inventory::ItemStack::new(500, 3, 6);
        assert!(Server::run_stack_request(
            &mut inv,
            &request(vec![
                craft,
                StackAction::Take {
                    count: 3,
                    from: at(47, 4),
                    to: at(12, 0),
                },
                StackAction::Take {
                    count: 1,
                    from: at(60, 50),
                    to: at(59, 0),
                },
            ]),
            Some(600),
            None,
            Some(&deal),
            None,
            &mut dropped,
            &bags
        )
        .is_none());
        assert_eq!(inv.craft.slots[4].count, 3);
        assert!(inv.cursor.slots[0].is_empty());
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
