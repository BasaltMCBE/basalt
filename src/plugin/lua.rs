//! Plugins Lua 5.4.
//!
//! La bibliothèque Lua est chargée à l'exécution (liblua5.4.so / lua54.dll) :
//! le serveur démarre même sans elle, les plugins sont alors désactivés.

use std::collections::HashMap;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use crate::plugin::manifest::{self, CommandDecl, Manifest, PermDefault};

pub(crate) type L = *mut c_void;
pub(crate) type CFn = unsafe extern "C" fn(L) -> c_int;
/// Fonction appelée par Lua toutes les N instructions (peut lever une erreur Lua).
type Hook = unsafe extern "C-unwind" fn(L, *mut c_void);
type Alloc = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize) -> *mut c_void;

/// Code Lua du bac à sable, exécuté avant chaque plugin protégé.
const SANDBOX_BASE: &str = include_str!("sandbox.lua");

/// Le préambule complet : `sandbox.lua`, avec à leur place les événements et l'accès au
/// monde vanilla (`vanilla_events.lua`, `vanilla_api.lua`).
fn sandbox() -> &'static str {
    static FULL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FULL.get_or_init(|| {
        SANDBOX_BASE
            .replacen("--@vanilla-events\n", include_str!("vanilla_events.lua"), 1)
            .replacen("--@vanilla-api\n", include_str!("vanilla_api.lua"), 1)
    })
}
/// Temps accordé au chargement d'un plugin, puis à chacun de ses appels (millisecondes).
const LOAD_BUDGET_MS: u64 = 3000;
const CALL_BUDGET_MS: u64 = 250;
/// Marge de mémoire pour les petites allocations : le dépassement est alors signalé
/// proprement par le contrôle périodique plutôt qu'au milieu d'un appel du serveur.
const MEM_MARGIN: usize = 8 * 1024 * 1024;

/// Mémoire d'un plugin protégé.
pub(crate) struct MemState {
    pub(crate) used: usize,
    pub(crate) limit: usize,
}

extern "C" {
    /// Allocateur C, utilisé par limited_alloc.
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

/// Allocateur donné à Lua : compte la mémoire du plugin et refuse au-delà de sa limite.
pub(crate) unsafe extern "C" fn limited_alloc(
    ud: *mut c_void,
    ptr: *mut c_void,
    osize: usize,
    nsize: usize,
) -> *mut c_void {
    let mem = &mut *(ud as *mut MemState);
    let old = if ptr.is_null() { 0 } else { osize };
    if nsize == 0 {
        free(ptr);
        mem.used = mem.used.saturating_sub(old);
        return std::ptr::null_mut();
    }
    if nsize > old {
        let cap = if nsize <= 65_536 {
            mem.limit + MEM_MARGIN
        } else {
            mem.limit
        };
        if mem.used - old.min(mem.used) + nsize > cap {
            return std::ptr::null_mut();
        }
    }
    let p = realloc(ptr, nsize);
    if !p.is_null() {
        mem.used = mem.used.saturating_sub(old) + nsize;
    }
    p
}

static CLOCK: OnceLock<Instant> = OnceLock::new();
// Échéance de l'appel en cours (millisecondes depuis le démarrage) et mémoire du plugin appelé.
// Propres à chaque fil d'exécution : un plugin ne tourne que sur le fil qui l'a chargé.
thread_local! {
    /// Gestionnaire des plugins pendant qu'il les appelle : un plugin peut alors lancer son
    /// propre événement (`server.callEvent`) chez les autres, tout de suite
    static HOST: std::cell::Cell<*const PluginManager> = const { std::cell::Cell::new(std::ptr::null()) };
    /// Événements de plugin imbriqués (un écouteur qui en lance un autre…)
    static EVENT_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    pub(crate) static DEADLINE_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
    pub(crate) static CURRENT_MEM: std::cell::Cell<*mut MemState> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// Plugin en cours d'exécution (vide si aucun), pour nommer le responsable d'un retard.
static CURRENT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Nom du plugin en cours d'exécution (pour les messages d'erreur et les mesures).
pub fn current_plugin() -> String {
    CURRENT.lock().map(|c| c.clone()).unwrap_or_default()
}

/// Note le plugin qui s'exécute, sans allouer à chaque appel.
fn set_current(name: &str) {
    if let Ok(mut c) = CURRENT.lock() {
        c.clear();
        c.push_str(name);
    }
}

/// Dépassements de temps tolérés avant de désactiver un plugin.
const MAX_STRIKES: u32 = 3;

/// Millisecondes depuis le démarrage, pour les limites de temps.
pub(crate) fn now_ms() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Contrôle périodique : interrompt un plugin qui dépasse son temps ou sa mémoire.
pub(crate) unsafe extern "C-unwind" fn watchdog(l: L, _: *mut c_void) {
    let api = &*API.load(Ordering::Relaxed);
    let mem = CURRENT_MEM.with(|m| m.get());
    let message: &[u8] = if now_ms() > DEADLINE_MS.with(|d| d.get()) {
        b"basalt: limite de temps d\xc3\xa9pass\xc3\xa9e (boucle sans fin ?)"
    } else if !mem.is_null() && (*mem).used > (*mem).limit {
        b"basalt: limite de m\xc3\xa9moire d\xc3\xa9pass\xc3\xa9e"
    } else {
        return;
    };
    (api.pushlstring)(l, message.as_ptr() as *const c_char, message.len());
    (api.error)(l);
}

pub(crate) const REGISTRY: c_int = -1_001_000;
const T_BOOLEAN: c_int = 1;
pub(crate) const T_NUMBER: c_int = 3;
pub(crate) const T_STRING: c_int = 4;
pub(crate) const T_TABLE: c_int = 5;
pub(crate) const T_FUNCTION: c_int = 6;

#[cfg(unix)]
pub(crate) mod dl {
    use std::os::raw::{c_char, c_int, c_void};
    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    extern "C" {
        /// Fonctions du système pour charger la bibliothèque Lua à l'exécution.
        fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub const NAMES: &[&str] = &[
        "liblua5.4.so.0\0",
        "liblua5.4.so\0",
        "liblua.so.5.4\0",
        "liblua5.4.dylib\0",
        "liblua.5.4.dylib\0",
        "liblua.so\0",
        "liblua.dylib\0",
        // macOS : Homebrew (processeurs Apple, puis Intel) et MacPorts installent hors des
        // dossiers où le système cherche de lui-même
        #[cfg(target_os = "macos")]
        "/opt/homebrew/opt/lua/lib/liblua.5.4.dylib\0",
        #[cfg(target_os = "macos")]
        "/opt/homebrew/lib/liblua.5.4.dylib\0",
        #[cfg(target_os = "macos")]
        "/opt/homebrew/lib/liblua.dylib\0",
        #[cfg(target_os = "macos")]
        "/usr/local/opt/lua/lib/liblua.5.4.dylib\0",
        #[cfg(target_os = "macos")]
        "/usr/local/lib/liblua.5.4.dylib\0",
        #[cfg(target_os = "macos")]
        "/usr/local/lib/liblua.dylib\0",
        #[cfg(target_os = "macos")]
        "/opt/local/lib/liblua.5.4.dylib\0",
        #[cfg(target_os = "macos")]
        "/opt/local/lib/liblua.dylib\0",
    ];
    /// Ouvre une bibliothèque (nom terminé par \0) ; nul si elle est absente.
    pub unsafe fn open(name: &str) -> *mut c_void {
        dlopen(name.as_ptr() as *const c_char, 2)
    }
    /// Adresse d'une fonction de la bibliothèque (nom terminé par \0).
    pub unsafe fn sym(h: *mut c_void, name: &str) -> *mut c_void {
        dlsym(h, name.as_ptr() as *const c_char)
    }
}

#[cfg(windows)]
pub(crate) mod dl {
    use std::os::raw::{c_char, c_void};
    #[link(name = "kernel32")]
    extern "system" {
        /// Équivalents Windows.
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// Dossier du programme, System32 et dossiers ajoutés par AddDllDirectory : jamais le
    /// dossier courant ni le PATH, où n'importe quel programme (ou un dossier partagé) peut
    /// poser une fausse lua54.dll ou sqlite3.dll qui s'exécuterait dans le serveur.
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
    pub const NAMES: &[&str] = &["lua54.dll\0", "lua5.4.dll\0", "lua.dll\0"];
    /// Ouvre une bibliothèque (nom terminé par \0, ou chemin complet) ; nul si elle est absente.
    /// Le nom passe en UTF-16 : un dossier au nom accentué (« C:\Users\Zoé ») se lit bien.
    pub unsafe fn open(name: &str) -> *mut c_void {
        let wide: Vec<u16> = name
            .trim_end_matches('\0')
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    }
    /// Adresse d'une fonction de la bibliothèque (nom terminé par \0).
    pub unsafe fn sym(h: *mut c_void, name: &str) -> *mut c_void {
        GetProcAddress(h, name.as_ptr() as *const c_char)
    }
}

/// Fonctions de l'API C de Lua 5.4 dont le serveur a besoin.
pub(crate) struct Api {
    pub(crate) newstate: unsafe extern "C" fn() -> L,
    pub(crate) newstate_alloc: unsafe extern "C" fn(Alloc, *mut c_void) -> L,
    pub(crate) sethook: unsafe extern "C" fn(L, Option<Hook>, c_int, c_int),
    pub(crate) error: unsafe extern "C-unwind" fn(L) -> c_int,
    pub(crate) loadbufferx:
        unsafe extern "C" fn(L, *const c_char, usize, *const c_char, *const c_char) -> c_int,
    pub(crate) openlibs: unsafe extern "C" fn(L),
    pub(crate) close: unsafe extern "C" fn(L),
    pub(crate) loadfilex: unsafe extern "C" fn(L, *const c_char, *const c_char) -> c_int,
    pub(crate) pcallk: unsafe extern "C" fn(L, c_int, c_int, c_int, isize, *const c_void) -> c_int,
    pub(crate) tolstring: unsafe extern "C" fn(L, c_int, *mut usize) -> *const c_char,
    pub(crate) pushlstring: unsafe extern "C" fn(L, *const c_char, usize) -> *const c_char,
    pub(crate) pushinteger: unsafe extern "C" fn(L, i64),
    pub(crate) pushnumber: unsafe extern "C" fn(L, f64),
    pub(crate) pushboolean: unsafe extern "C" fn(L, c_int),
    pub(crate) pushnil: unsafe extern "C" fn(L),
    pub(crate) pushvalue: unsafe extern "C" fn(L, c_int),
    pub(crate) pushlightuserdata: unsafe extern "C" fn(L, *mut c_void),
    pub(crate) pushcclosure: unsafe extern "C" fn(L, CFn, c_int),
    pub(crate) createtable: unsafe extern "C" fn(L, c_int, c_int),
    pub(crate) setfield: unsafe extern "C" fn(L, c_int, *const c_char),
    pub(crate) setglobal: unsafe extern "C" fn(L, *const c_char),
    pub(crate) rawgeti: unsafe extern "C" fn(L, c_int, i64) -> c_int,
    pub(crate) rawseti: unsafe extern "C" fn(L, c_int, i64),
    pub(crate) settop: unsafe extern "C" fn(L, c_int),
    pub(crate) gettop: unsafe extern "C" fn(L) -> c_int,
    pub(crate) type_: unsafe extern "C" fn(L, c_int) -> c_int,
    pub(crate) toboolean: unsafe extern "C" fn(L, c_int) -> c_int,
    pub(crate) tointegerx: unsafe extern "C" fn(L, c_int, *mut c_int) -> i64,
    pub(crate) tonumberx: unsafe extern "C" fn(L, c_int, *mut c_int) -> f64,
    pub(crate) touserdata: unsafe extern "C" fn(L, c_int) -> *mut c_void,
    pub(crate) ref_: unsafe extern "C" fn(L, c_int) -> c_int,
    pub(crate) unref: unsafe extern "C" fn(L, c_int, c_int),
    pub(crate) getfield: unsafe extern "C" fn(L, c_int, *const c_char) -> c_int,
}

macro_rules! sym {
    ($h:expr, $name:literal) => {{
        let p = dl::sym($h, concat!($name, "\0"));
        if p.is_null() {
            return Err(format!("symbole {} absent de la bibliothèque Lua", $name));
        }
        std::mem::transmute::<*mut c_void, _>(p)
    }};
}

impl Api {
    /// La bibliothèque Lua, chargée une fois pour tout le serveur (`None` si absente).
    pub(crate) fn shared() -> Option<&'static Api> {
        static SHARED: OnceLock<Option<usize>> = OnceLock::new();
        let p = *SHARED.get_or_init(|| {
            let known = API.load(Ordering::Relaxed);
            if !known.is_null() {
                return Some(known as usize);
            }
            Api::load().ok().map(|a| a as *const Api as usize)
        });
        p.map(|p| unsafe { &*(p as *const Api) })
    }

    /// Cherche Lua 5.4 (à côté du serveur, puis dans le système) et lit toutes ses fonctions.
    fn load() -> Result<&'static Api, String> {
        unsafe {
            let mut h = std::ptr::null_mut();
            // D'abord la bibliothèque livrée à côté du serveur (rien à installer sur la
            // machine), puis celle du système
            if let Some(dir) = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            {
                for name in dl::NAMES {
                    let path = dir.join(name.trim_end_matches('\0'));
                    if !path.is_file() {
                        continue;
                    }
                    if let Some(text) = path.to_str() {
                        h = dl::open(&format!("{}\0", text));
                        if !h.is_null() {
                            break;
                        }
                    }
                }
            }
            for name in dl::NAMES {
                if !h.is_null() {
                    break;
                }
                h = dl::open(name);
            }
            if h.is_null() {
                // (la marche à suivre dépend du système)
                let hint = if cfg!(target_os = "macos") {
                    "installez-la avec « brew install lua » (https://brew.sh), ou placez liblua.5.4.dylib à côté de basalt"
                } else if cfg!(windows) {
                    "lua54.dll doit se trouver à côté de basalt.exe"
                } else {
                    "installez-la avec « sudo apt install liblua5.4-0 », ou placez liblua5.4.so.0 à côté de basalt"
                };
                return Err(format!("bibliothèque Lua 5.4 introuvable : {}", hint));
            }
            let api = Api {
                newstate: sym!(h, "luaL_newstate"),
                newstate_alloc: sym!(h, "lua_newstate"),
                sethook: sym!(h, "lua_sethook"),
                error: sym!(h, "lua_error"),
                loadbufferx: sym!(h, "luaL_loadbufferx"),
                openlibs: sym!(h, "luaL_openlibs"),
                close: sym!(h, "lua_close"),
                loadfilex: sym!(h, "luaL_loadfilex"),
                pcallk: sym!(h, "lua_pcallk"),
                tolstring: sym!(h, "lua_tolstring"),
                pushlstring: sym!(h, "lua_pushlstring"),
                pushinteger: sym!(h, "lua_pushinteger"),
                pushnumber: sym!(h, "lua_pushnumber"),
                pushboolean: sym!(h, "lua_pushboolean"),
                pushnil: sym!(h, "lua_pushnil"),
                pushvalue: sym!(h, "lua_pushvalue"),
                pushlightuserdata: sym!(h, "lua_pushlightuserdata"),
                pushcclosure: sym!(h, "lua_pushcclosure"),
                createtable: sym!(h, "lua_createtable"),
                setfield: sym!(h, "lua_setfield"),
                setglobal: sym!(h, "lua_setglobal"),
                rawgeti: sym!(h, "lua_rawgeti"),
                rawseti: sym!(h, "lua_rawseti"),
                settop: sym!(h, "lua_settop"),
                gettop: sym!(h, "lua_gettop"),
                type_: sym!(h, "lua_type"),
                toboolean: sym!(h, "lua_toboolean"),
                tointegerx: sym!(h, "lua_tointegerx"),
                tonumberx: sym!(h, "lua_tonumberx"),
                touserdata: sym!(h, "lua_touserdata"),
                ref_: sym!(h, "luaL_ref"),
                unref: sym!(h, "luaL_unref"),
                getfield: sym!(h, "lua_getfield"),
            };
            let api: &'static Api = Box::leak(Box::new(api));
            API.store(api as *const Api as *mut Api, Ordering::Relaxed);
            Ok(api)
        }
    }
}

/// Valeur échangée avec Lua.
#[derive(Debug, Clone, PartialEq)]
pub enum LVal {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    /// Un joueur : devient un objet `Player` côté Lua
    Player(String),
    List(Vec<LVal>),
    Map(Vec<(&'static str, LVal)>),
    /// Table aux clés quelconques (état d'un événement)
    Obj(Vec<(String, LVal)>),
}

impl LVal {
    /// Valeur Lua d'une valeur JSON.
    pub fn from_json(v: &crate::json::Value) -> LVal {
        use crate::json::Value;
        match v {
            Value::Null => LVal::Nil,
            Value::Bool(b) => LVal::Bool(*b),
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => LVal::Int(*n as i64),
            Value::Num(n) => LVal::Num(*n),
            Value::Str(s) => LVal::Str(s.clone()),
            Value::Arr(items) => LVal::List(items.iter().map(LVal::from_json).collect()),
            Value::Obj(items) => LVal::Obj(
                items
                    .iter()
                    .map(|(k, v)| (k.clone(), LVal::from_json(v)))
                    .collect(),
            ),
        }
    }
}

/// Priorités des écouteurs, dans l'ordre d'appel (comme PocketMine).
pub const PRIORITIES: [&str; 6] = ["LOWEST", "LOW", "NORMAL", "HIGH", "HIGHEST", "MONITOR"];

/// Action demandée par un plugin, appliquée par le serveur après l'appel.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    SetMotd(String),
    Kick(String, String),
    Stop,
    /// Modifie une donnée d'un joueur : (pseudo, donnée, valeur)
    PlayerSet(String, String, LVal),
    PlayerMessage(String, String),
    /// Joueur, position des yeux, et regard (lacet, tangage) s'il est donné
    PlayerTeleport(String, f32, f32, f32, Option<(f32, f32)>),
    PlayerSave(String),
    /// Effet chez un joueur : (pseudo, genre, texte, nombres). Genres : `particle` (nom ; x, y,
    /// z), `sound` (nom ; volume, hauteur, puis x, y, z s'ils sont donnés), `title` (titre et
    /// sous-titre séparés par une tabulation ; apparition, maintien, disparition en ticks),
    /// `actionbar` (texte), `cleartitle`, `armor` (objet et son nom ; case de 0 à 3)
    PlayerFx(String, String, String, Vec<f64>),
    /// Donne des objets à un joueur : (pseudo, nom de l'objet, quantité)
    PlayerGive(String, String, u16),
    /// joueur:setItemInHand : objet (vide : main vide), quantité
    PlayerHand(String, String, u8),
    /// joueur:startCooldown : catégorie, durée en ticks
    PlayerCooldown(String, String, i32),
    /// Pose des blocs : (x, y, z, état)
    SetBlocks(Vec<(i32, i32, i32, u32)>),
    /// Personnage non joueur (PNJ) : (plugin, ordre)
    Npc(String, NpcOrder),
    /// Modifie un objet ou un bloc du jeu : (plugin, `item` ou `block`, nom, valeur changée,
    /// nouvelle valeur en texte). Voir `item/overrides.rs` et `block/overrides.rs`.
    Modify(String, String, String, String, String),
    /// Une action à faire dans ce monde plutôt que dans le monde principal
    In(String, Box<Action>),
}

/// Ordres donnés aux PNJ d'un plugin (voir `server.spawnNpc`).
#[derive(Debug, Clone, PartialEq)]
pub enum NpcOrder {
    /// Fait apparaître (ou replace) un PNJ, pieds en (x, y, z)
    Spawn(String, f32, f32, f32),
    /// Marche en continu : vitesse en blocs par seconde sur x et z (0, 0 : s'arrête)
    Walk(String, f32, f32),
    Teleport(String, f32, f32, f32),
    /// Tourne le regard : direction (yaw) et inclinaison (pitch), en degrés
    Look(String, f32, f32),
    Remove(String),
    /// Retire tous les PNJ du plugin
    RemoveAll,
}

/// État d'un joueur tel que les plugins le voient pendant un appel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerSnap {
    pub name: String,
    pub display_name: String,
    pub name_tag: String,
    pub health: f32,
    pub max_health: f32,
    /// Points d'absorption (cœurs jaunes)
    pub absorption: f32,
    pub food: f32,
    pub xp_level: i32,
    pub xp_progress: f32,
    pub pos: (f32, f32, f32),
    pub first_played: u64,
    /// Direction du regard, en degrés
    pub yaw: f32,
    pub pitch: f32,
    /// Nom de l'objet tenu en main (vide : main vide)
    pub held: String,
    /// Nom propre et description de cet objet (renommé à l'enclume, nommé par un plugin)
    pub held_label: (String, Vec<String>),
    /// Armure portée : casque, plastron, jambières, bottes (vide : rien)
    pub armor: [String; 4],
    /// Identifiant Xbox du joueur (vide s'il n'est pas vérifié)
    pub xuid: String,
    /// Adresse IP de sa connexion
    pub address: String,
    /// Joueurs qui lui sont cachés (pseudos en minuscules), et caché à tous
    pub hidden: Vec<String>,
    pub vanished: bool,
    /// Immobilisé par un plugin (`joueur:setImmobile`)
    pub immobile: bool,
    /// Ligne sous le pseudo (`joueur:setScoreTag`) ; vide : aucune
    pub score_tag: String,
    /// Temps d'aller-retour entre le serveur et son jeu, en millisecondes (`joueur:getPing`) ;
    /// None tant qu'aucune mesure n'est revenue
    pub ping: Option<u32>,
    /// En selle ou dans un bateau
    pub riding: bool,
    /// En vol (créatif, spectateur, ou vol permis), et les pieds sur un bloc
    pub flying: bool,
    /// Vol permis par un plugin en survie ou en aventure (`joueur:setAllowFlight`)
    pub allow_flight: bool,
    /// Pose depuis la seconde main permise par un plugin (`joueur:setOffhandPlacing`)
    pub offhand_placing: bool,
    pub on_ground: bool,
    /// Son skin accepte les pièces ajoutées par `joueur:addSkinPart`
    pub parts_ok: bool,
    /// Opérateur du serveur
    pub op: bool,
    /// Mode de jeu : 0 survie, 1 créatif, 2 aventure, 3 spectateur
    pub gamemode: i32,
    /// Permissions fixées pour ce joueur (elles priment sur la règle par défaut)
    pub perms: Vec<(String, bool)>,
    /// Ses groupes de permissions (selon son compte vérifié, pas seulement son pseudo)
    pub groups: Vec<String>,
    /// Le monde où il se trouve
    pub world: String,
    /// Ses inventaires (sac et barre, armure, seconde main, coffre de l'Ender)
    pub inv: Option<std::sync::Arc<InvSnap>>,
    /// Le skin annoncé par son jeu à la connexion (`joueur:getSkin`)
    pub skin: Option<SkinRef>,
}

/// Un skin partagé, comparé par adresse : la photo des joueurs est comparée à chaque tour, et
/// une image de skin pèse jusqu'à 1 Mo.
#[derive(Debug, Clone)]
pub struct SkinRef(pub std::sync::Arc<crate::player::Skin>);
impl PartialEq for SkinRef {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Un objet tel qu'un plugin le voit (dans un inventaire, un coffre…).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemSnap {
    pub name: String,
    pub count: u8,
    /// Variante (couleur d'un lit…) et usure d'un outil
    pub meta: u16,
    pub damage: u16,
    /// Nom propre et description
    pub custom: String,
    pub lore: Vec<String>,
    /// Enchantements : (nom du jeu, niveau)
    pub ench: Vec<(String, u8)>,
}

impl ItemSnap {
    /// Une case vide ?
    pub fn is_empty(&self) -> bool {
        self.count == 0 || self.name.is_empty()
    }

    /// La table Lua de cet objet (nil pour une case vide).
    pub fn to_lval(&self) -> LVal {
        if self.is_empty() {
            return LVal::Nil;
        }
        let mut out = vec![
            ("name".to_string(), LVal::Str(self.name.clone())),
            ("count".to_string(), LVal::Int(self.count as i64)),
        ];
        if self.meta != 0 {
            out.push(("meta".to_string(), LVal::Int(self.meta as i64)));
        }
        if self.damage != 0 {
            out.push(("damage".to_string(), LVal::Int(self.damage as i64)));
        }
        if !self.custom.is_empty() {
            out.push(("customName".to_string(), LVal::Str(self.custom.clone())));
        }
        if !self.lore.is_empty() {
            out.push((
                "lore".to_string(),
                LVal::List(self.lore.iter().map(|l| LVal::Str(l.clone())).collect()),
            ));
        }
        if !self.ench.is_empty() {
            out.push((
                "enchantments".to_string(),
                LVal::Obj(
                    self.ench
                        .iter()
                        .map(|(n, l)| (n.clone(), LVal::Int(*l as i64)))
                        .collect(),
                ),
            ));
        }
        LVal::Obj(out)
    }

    /// Relit la fiche d'un objet envoyée par le préambule : « nom\tnom propre\tdescription
    /// (lignes séparées par \x1f)\tenchantements (nom=niveau,…)\tvariante\tusure ».
    pub fn from_sheet(sheet: &str, count: u8) -> ItemSnap {
        let mut parts = sheet.split('\t');
        let name = parts.next().unwrap_or("").trim().to_string();
        let custom = parts.next().unwrap_or("").to_string();
        let lore = parts
            .next()
            .unwrap_or("")
            .split('\u{1f}')
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect();
        let ench = parts
            .next()
            .unwrap_or("")
            .split(',')
            .filter_map(|p| p.split_once('='))
            .map(|(n, l)| (n.trim().to_string(), l.trim().parse::<u8>().unwrap_or(1)))
            .collect();
        let meta = parts
            .next()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let damage = parts
            .next()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let name = if name.is_empty() || name.contains(':') {
            name
        } else {
            format!("minecraft:{}", name)
        };
        ItemSnap {
            count: if name.is_empty() { 0 } else { count },
            name,
            meta,
            damage,
            custom,
            lore,
            ench,
        }
    }
}

/// Les inventaires d'un joueur, tels que les plugins les voient.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InvSnap {
    /// Sac et barre d'objets : 36 cases, la barre d'abord (0 à 8)
    pub main: Vec<ItemSnap>,
    /// Casque, plastron, jambières, bottes
    pub armor: Vec<ItemSnap>,
    pub offhand: Vec<ItemSnap>,
    /// Coffre de l'Ender : 27 cases
    pub ender: Vec<ItemSnap>,
    /// Case de la barre tenue en main (0 à 8)
    pub selected: u8,
}

impl InvSnap {
    /// L'inventaire nommé : main, armor, offhand, ender.
    pub fn part(&self, which: &str) -> Option<&Vec<ItemSnap>> {
        match which {
            "main" => Some(&self.main),
            "armor" => Some(&self.armor),
            "offhand" => Some(&self.offhand),
            "ender" => Some(&self.ender),
            _ => None,
        }
    }

    pub fn part_mut(&mut self, which: &str) -> Option<&mut Vec<ItemSnap>> {
        match which {
            "main" => Some(&mut self.main),
            "armor" => Some(&mut self.armor),
            "offhand" => Some(&mut self.offhand),
            "ender" => Some(&mut self.ender),
            _ => None,
        }
    }
}

/// Un bloc porteur de données (coffre, four, panneau…), tel qu'un plugin le voit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TileSnap {
    /// Sorte de données, nom du jeu : « Chest », « Furnace », « Sign »…
    pub kind: String,
    /// Contenu, case par case (vide : le bloc n'a pas d'inventaire)
    pub items: Vec<ItemSnap>,
    /// Autres données : texte d'un panneau, cuisson d'un four… (clé, valeur)
    pub data: Vec<(String, LVal)>,
}

impl TileSnap {
    pub fn to_lval(&self) -> LVal {
        LVal::Obj(vec![
            ("kind".to_string(), LVal::Str(self.kind.clone())),
            ("size".to_string(), LVal::Int(self.items.len() as i64)),
            (
                "items".to_string(),
                LVal::List(self.items.iter().map(|i| i.to_lval()).collect()),
            ),
            ("data".to_string(), LVal::Obj(self.data.clone())),
        ])
    }
}

/// Les blocs à données d'un monde, rangés par chunk (x >> 4, z >> 4). Chaque chunk est
/// partagé : le serveur ne recopie que ceux qui ont changé.
pub type TileChunks = std::sync::Arc<
    std::collections::HashMap<
        (i32, i32),
        std::sync::Arc<std::collections::HashMap<(i32, i32, i32), TileSnap>>,
    >,
>;

/// L'état d'un monde que les plugins lisent : heure, météo, règles du jeu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameSnap {
    /// Heure du monde en ticks depuis sa création (le jour fait 24 000 ticks)
    pub time: i64,
    /// L'heure avance (règle doDaylightCycle)
    pub day_cycle: bool,
    /// « clear », « rain » ou « thunder », et ticks avant le prochain changement naturel
    pub weather: String,
    pub weather_left: u64,
    /// Règles du jeu : (nom, valeur)
    pub rules: Vec<(String, LVal)>,
    /// Difficulté du serveur : « peaceful », « easy », « normal » ou « hard »
    pub difficulty: String,
    /// Point d'apparition du monde (bloc sous les pieds + 1)
    pub spawn: (i32, i32, i32),
}

/// Informations du serveur visibles depuis les plugins. Les listes sont partagées (Arc) :
/// cet état est recopié à chaque événement, pour chaque plugin, et le recopier pour de bon
/// coûtait plus d'une milliseconde par événement avec quelques centaines de joueurs.
/// Une créature, telle qu'un plugin la voit dans la liste d'un monde.
#[derive(Debug, Clone, Default)]
pub struct MobSnap {
    pub id: i64,
    /// Créature du jeu dont elle a l'apparence
    pub looks: &'static str,
    /// Nom de sa fiche, pour une créature créée par un plugin
    pub custom: Option<String>,
    pub pos: (f32, f32, f32),
    pub health: f32,
    pub max_health: f32,
    pub baby: bool,
    pub name: String,
}

/// Un objet au sol, tel qu'un plugin le voit dans la liste d'un monde.
#[derive(Debug, Clone, Default)]
pub struct GroundSnap {
    pub id: i64,
    /// Nom de l'objet (« minecraft:diamond »)
    pub name: String,
    pub count: u8,
    pub pos: (f32, f32, f32),
    /// Plugin qui l'a lâché et son numéro de suivi (objet rendu par `monde:dropItem`)
    pub owner: Option<(std::sync::Arc<str>, i64)>,
}

#[derive(Clone, Default)]
pub struct Info {
    pub motd: String,
    pub players: std::sync::Arc<Vec<String>>,
    /// Position de chaque joueur, dans le même ordre que `players`.
    pub positions: std::sync::Arc<Vec<(f32, f32, f32)>>,
    /// Données des joueurs en jeu
    pub pdata: std::sync::Arc<Vec<PlayerSnap>>,
    /// Permissions déclarées par les plugins, avec leur règle par défaut
    pub perms: std::sync::Arc<Vec<(String, PermDefault)>>,
    /// Vue du monde, le temps d'un appel (lecture des blocs)
    pub world: Option<crate::world::WorldView>,
    /// Mondes ouverts, le principal en premier
    pub worlds: std::sync::Arc<Vec<String>>,
    /// Vue des autres mondes ouverts, le temps d'un appel
    pub others: Vec<(String, crate::world::WorldView)>,
    /// Noms des blocs et de leurs états
    pub blocks: Option<std::sync::Arc<crate::data::BlockNames>>,
    /// Créatures de chaque monde ouvert (photo du début du tick)
    pub mobs: std::sync::Arc<Vec<(String, Vec<MobSnap>)>>,
    /// Objets au sol de chaque monde ouvert (photo du début du tick)
    pub ground: std::sync::Arc<Vec<(String, Vec<GroundSnap>)>>,
    /// Blocs à données de chaque monde ouvert
    pub tiles: std::sync::Arc<Vec<(String, TileChunks)>>,
    /// Heure, météo et règles de chaque monde ouvert
    pub games: std::sync::Arc<Vec<(String, GameSnap)>>,
    /// Changements faits par le plugin pendant cet appel, pas encore appliqués par le
    /// serveur : ses propres lectures les voient déjà (monde, position → données ; None :
    /// plus de données)
    pub tile_edits: std::collections::HashMap<(String, (i32, i32, i32)), Option<TileSnap>>,
    /// Bannissements en cours : (cible, adresse IP ?, raison, par, fin en secondes ou -1)
    pub bans: std::sync::Arc<Vec<(String, bool, String, String, i64)>>,
    /// Groupes de permissions
    pub groups: std::sync::Arc<Vec<GroupSnap>>,
}

/// Un groupe de permissions (`permissions.yml`) tel que les plugins le voient.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupSnap {
    pub name: String,
    pub permissions: Vec<(String, bool)>,
    pub inherits: Vec<String>,
    /// Pseudos des membres, en minuscules
    pub members: Vec<String>,
    /// Groupe de tous les joueurs
    pub default: bool,
}

/// Un joueur a-t-il cette permission ? Réglage propre au joueur d'abord, puis règle par
/// défaut de la permission ; une permission inconnue est réservée aux opérateurs.
pub fn has_permission(p: &PlayerSnap, declared: &[(String, PermDefault)], node: &str) -> bool {
    crate::permission::check(p.op, &p.perms, declared, node)
}

struct Timer {
    at: u64,
    every: u64,
    func: c_int,
}

struct Ctx {
    api: &'static Api,
    name: String,
    handlers: HashMap<String, Vec<c_int>>,
    commands: Vec<(String, String, c_int)>,
    timers: Vec<Timer>,
    actions: Vec<Action>,
    tick: u64,
    info: Info,
    /// Fonction Lua qui fabrique un objet Player à partir d'un pseudo (0 : absente)
    wrap: c_int,
    /// Commandes annoncées dans plugin.yml
    declared: Vec<CommandDecl>,
    /// Monde visé par le prochain appel (`server.getWorld(nom)`) ; vide : le monde principal
    target: String,
    /// Bases de données ouvertes par le plugin ; fermées avec lui
    dbs: Vec<Db>,
    /// Réponses des requêtes parties sans attendre (numéro, réponse), déposées par les fils
    /// des connexions ; et le nombre de requêtes dont la réponse n'a pas encore été reprise
    db_done: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(u64, Vec<u8>)>>>,
    db_waiting: usize,
    db_ticket: u64,
    /// Fonctions du préambule : celle qui lance un écouteur dans sa coroutine, et celle qui
    /// reprend les coroutines dont la requête a reçu sa réponse (0 : pas encore données)
    run_ref: c_int,
    poll_ref: c_int,
    /// Fonction du préambule qui reçoit ce que rend le fichier principal du plugin : une
    /// classe héritée de PluginBase y devient l'objet du plugin
    adopt_ref: c_int,
    /// Permissions annoncées par le code du plugin (celles des commandes écrites en classe)
    code_perms: Vec<(String, PermDefault)>,
    /// Compte les changements apportés aux commandes du plugin (inscription, nouvelle fiche)
    cmd_stamp: u64,
    /// Plugin protégé par le bac à sable (il ne joint que les bases permises)
    protected: bool,
    /// Dossier src/ du plugin (terminé par « / ») et mémoire accordée, pour ses AsyncTask
    src: String,
    memory: usize,
    /// Ce que ses AsyncTask renvoient (nouvelles, fins), déposé par les fils de travail ;
    /// le numéro de la dernière tâche soumise et le nombre de tâches pas encore finies
    async_out: super::worker::Outbox,
    async_next: u64,
    async_running: usize,
    /// Requêtes HTTP du plugin pas encore revenues (`server.http`)
    http_running: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

/// Une base de données ouverte par un plugin.
enum Db {
    Closed,
    /// Un fichier local : les appels sont immédiats
    Sqlite(usize),
    /// Un serveur (MySQL, MongoDB) : sa connexion vit sur son propre fil, qui reçoit les
    /// requêtes dans l'ordre et y répond ; le plugin n'attend pas le réseau
    Remote(std::sync::mpsc::Sender<DbRequest>),
}

/// Une requête pour le fil d'une connexion : ses deux textes (instruction et valeurs, ou
/// commande), et où porter la réponse — à celui qui attend, ou dans la file du plugin.
struct DbRequest {
    a: Vec<u8>,
    b: Vec<u8>,
    reply: DbReply,
}

enum DbReply {
    Wait(std::sync::mpsc::Sender<Vec<u8>>),
    Later(u64),
}

type DbDone = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(u64, Vec<u8>)>>>;

/// Ce qu'une connexion à un serveur de bases de données sait faire.
trait Backend: Send {
    /// Rend « R » et la réponse, ou l'erreur.
    fn run(&mut self, a: &[u8], b: &[u8]) -> Result<Vec<u8>, String>;
    fn close(&mut self);
}

impl Backend for super::mysql::Conn {
    fn run(&mut self, sql: &[u8], params: &[u8]) -> Result<Vec<u8>, String> {
        super::mysql::Conn::run(self, sql, params)
    }
    fn close(&mut self) {
        super::mysql::Conn::close(self)
    }
}

impl Backend for super::mongo::Conn {
    fn run(&mut self, command: &[u8], _: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = vec![b'R'];
        out.extend_from_slice(&self.command(command)?);
        Ok(out)
    }
    fn close(&mut self) {
        super::mongo::Conn::close(self)
    }
}

/// Lance le fil d'une connexion. Il s'arrête, et ferme la connexion, quand le plugin la lâche.
fn remote_db(mut conn: Box<dyn Backend>, done: DbDone) -> Result<Db, String> {
    let (tx, rx) = std::sync::mpsc::channel::<DbRequest>();
    std::thread::Builder::new()
        .name("plugin-db".into())
        .spawn(move || {
            for request in rx {
                let reply = match conn.run(&request.a, &request.b) {
                    Ok(reply) => reply,
                    Err(why) => format!("E{why}").into_bytes(),
                };
                match request.reply {
                    DbReply::Wait(to) => {
                        let _ = to.send(reply);
                    }
                    DbReply::Later(ticket) => {
                        if let Ok(mut queue) = done.lock() {
                            queue.push_back((ticket, reply));
                        }
                    }
                }
            }
            conn.close();
        })
        .map_err(|e| format!("fil de la connexion impossible à lancer : {e}"))?;
    Ok(Db::Remote(tx))
}

impl Db {
    fn close(&mut self) {
        match std::mem::replace(self, Db::Closed) {
            Db::Sqlite(handle) => super::sqlite::close(handle),
            // (lâcher l'émetteur arrête le fil, qui ferme la connexion après ses requêtes en cours)
            Db::Remote(_) | Db::Closed => {}
        }
    }

    /// Exécute et attend la réponse (« R… » ou « E… »).
    fn run_now(&mut self, a: &[u8], b: &[u8]) -> Vec<u8> {
        let done = match self {
            Db::Sqlite(handle) => super::sqlite::run(*handle, a, b, false),
            Db::Remote(tx) => {
                let (to, from) = std::sync::mpsc::channel();
                match tx.send(DbRequest {
                    a: a.to_vec(),
                    b: b.to_vec(),
                    reply: DbReply::Wait(to),
                }) {
                    Ok(()) => {
                        return from
                            .recv()
                            .unwrap_or_else(|_| "Econnexion fermée".as_bytes().to_vec())
                    }
                    Err(_) => Err("connexion fermée".to_string()),
                }
            }
            Db::Closed => Err("cette base est fermée".to_string()),
        };
        match done {
            Ok(reply) => reply,
            Err(why) => format!("E{why}").into_bytes(),
        }
    }
}

impl Ctx {
    /// Range une action, dans le monde visé s'il y en a un.
    fn push_in_world(&mut self, action: Action) {
        let target = std::mem::take(&mut self.target);
        self.actions.push(if target.is_empty() {
            action
        } else {
            Action::In(target, Box::new(action))
        });
    }

    /// La vue du monde visé (le principal par défaut).
    fn view(&mut self) -> Option<crate::world::WorldView> {
        let target = std::mem::take(&mut self.target);
        if target.is_empty()
            || self
                .info
                .worlds
                .first()
                .map(|w| w.eq_ignore_ascii_case(&target))
                .unwrap_or(false)
        {
            return self.info.world.clone();
        }
        self.info
            .others
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&target))
            .map(|(_, v)| v.clone())
    }
}

static API: AtomicPtr<Api> = AtomicPtr::new(std::ptr::null_mut());

impl Ctx {
    /// Le monde visé par l'appel (le principal par défaut), par son nom.
    fn target_world(&mut self) -> String {
        let target = std::mem::take(&mut self.target);
        let main = self.info.worlds.first().cloned().unwrap_or_default();
        if target.is_empty() {
            return main;
        }
        self.info
            .worlds
            .iter()
            .find(|w| w.eq_ignore_ascii_case(&target))
            .cloned()
            .unwrap_or(target)
    }

    /// Les données du bloc à cette position, avec les changements faits pendant l'appel.
    fn tile_at(&self, world: &str, pos: (i32, i32, i32)) -> Option<TileSnap> {
        if let Some(edit) = self.info.tile_edits.get(&(world.to_string(), pos)) {
            return edit.clone();
        }
        self.info
            .tiles
            .iter()
            .find(|(w, _)| w.eq_ignore_ascii_case(world))
            .and_then(|(_, chunks)| chunks.get(&(pos.0 >> 4, pos.2 >> 4)))
            .and_then(|chunk| chunk.get(&pos))
            .cloned()
    }
}

/// Pose une valeur sur la pile Lua (un joueur y devient son pseudo).
unsafe fn push_val(c: &Ctx, l: L, v: &LVal) {
    let a = c.api;
    match v {
        LVal::Nil => (a.pushnil)(l),
        LVal::Bool(b) => (a.pushboolean)(l, *b as c_int),
        LVal::Int(i) => (a.pushinteger)(l, *i),
        LVal::Num(n) => (a.pushnumber)(l, *n),
        LVal::Str(s) | LVal::Player(s) => {
            (a.pushlstring)(l, s.as_ptr() as *const c_char, s.len());
        }
        LVal::List(items) => {
            (a.createtable)(l, items.len() as c_int, 0);
            for (i, it) in items.iter().enumerate() {
                push_val(c, l, it);
                (a.rawseti)(l, -2, i as i64 + 1);
            }
        }
        LVal::Map(items) => {
            (a.createtable)(l, 0, items.len() as c_int);
            for (k, it) in items {
                push_val(c, l, it);
                let key = CString::new(k.as_bytes()).unwrap_or_default();
                (a.setfield)(l, -2, key.as_ptr());
            }
        }
        LVal::Obj(items) => {
            (a.createtable)(l, 0, items.len() as c_int);
            for (k, it) in items {
                push_val(c, l, it);
                let key = CString::new(k.as_bytes()).unwrap_or_default();
                (a.setfield)(l, -2, key.as_ptr());
            }
        }
    }
}

/// `server._inv(pseudo, inventaire)` : le contenu d'un inventaire du joueur (main, armor,
/// offhand, ender), case par case (nil : case vide), puis son nombre de cases et la case
/// tenue en main. Rien si le joueur n'est pas en jeu.
unsafe extern "C" fn l_inv(l: L) -> c_int {
    let c = ctx(l);
    let (Some(name), Some(which)) = (arg_str(c, l, 1), arg_str(c, l, 2)) else {
        return bad_call(c, "joueur:getInventory()");
    };
    let Some(inv) = c
        .info
        .pdata
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| p.inv.clone())
    else {
        return 0;
    };
    let Some(part) = inv.part(&which) else {
        return 0;
    };
    push_val(
        c,
        l,
        &LVal::List(part.iter().map(|i| i.to_lval()).collect()),
    );
    (c.api.pushinteger)(l, part.len() as i64);
    (c.api.pushinteger)(l, inv.selected as i64);
    3
}

/// `server._invset(pseudo, inventaire, case, fiche, quantité)` : met un objet dans une case
/// (comptée à partir de 0 ; fiche vide : la case se vide). Case -1 : vide tout l'inventaire.
/// La copie du plugin change tout de suite ; le serveur applique à la fin de l'appel.
unsafe extern "C" fn l_invset(l: L) -> c_int {
    let c = ctx(l);
    let (Some(name), Some(which), Some(slot)) =
        (arg_str(c, l, 1), arg_str(c, l, 2), arg_int(c, l, 3))
    else {
        return bad_call(c, "inventaire:setItem(case, objet)");
    };
    let sheet = arg_str(c, l, 4).unwrap_or_default();
    let count = arg_int(c, l, 5).unwrap_or(1).clamp(0, 64) as u8;
    let item = ItemSnap::from_sheet(&sheet, count);
    let Some(p) = std::sync::Arc::make_mut(&mut c.info.pdata)
        .iter_mut()
        .find(|p| p.name == name)
    else {
        return 0; // joueur parti entre-temps
    };
    let Some(inv) = p.inv.as_mut() else {
        return 0;
    };
    let Some(part) = std::sync::Arc::make_mut(inv).part_mut(&which) else {
        return bad_call(c, "inventaire inconnu");
    };
    if slot == -1 {
        part.iter_mut().for_each(|i| *i = ItemSnap::default());
    } else if slot < 0 || slot as usize >= part.len() {
        return bad_call(c, "inventaire:setItem : case hors de l'inventaire");
    } else {
        part[slot as usize] = item;
    }
    if c.actions.len() < 4096 {
        c.actions.push(Action::Modify(
            c.name.clone(),
            "inv".into(),
            name,
            format!("{}:{}", which, slot),
            format!("{}\t{}", count, sheet),
        ));
    }
    0
}

/// `server._tile(x, y, z)` : les données du bloc (sorte, contenu, autres données), ou nil.
unsafe extern "C" fn l_tile(l: L) -> c_int {
    let c = ctx(l);
    let (Some(x), Some(y), Some(z)) = (arg_int(c, l, 1), arg_int(c, l, 2), arg_int(c, l, 3)) else {
        return bad_call(c, "world:getTile(x, y, z)");
    };
    let world = c.target_world();
    match c.tile_at(&world, (x, y, z)) {
        Some(t) => {
            push_val(c, l, &t.to_lval());
            1
        }
        None => 0,
    }
}

/// `server._tiles(x1, y1, z1, x2, y2, z2)` : les blocs à données du volume, en liste de
/// { x, y, z, tile }.
unsafe extern "C" fn l_tiles(l: L) -> c_int {
    let c = ctx(l);
    let mut v = [0i32; 6];
    for (i, slot) in v.iter_mut().enumerate() {
        match arg_int(c, l, i as c_int + 1) {
            Some(n) => *slot = n,
            None => return bad_call(c, "world:getTiles(x1, y1, z1, x2, y2, z2)"),
        }
    }
    let lo = (v[0].min(v[3]), v[1].min(v[4]), v[2].min(v[5]));
    let hi = (v[0].max(v[3]), v[1].max(v[4]), v[2].max(v[5]));
    let world = c.target_world();
    let inside = |p: &(i32, i32, i32)| {
        (lo.0..=hi.0).contains(&p.0) && (lo.1..=hi.1).contains(&p.1) && (lo.2..=hi.2).contains(&p.2)
    };
    let mut found: Vec<((i32, i32, i32), TileSnap)> = Vec::new();
    if let Some((_, chunks)) = c
        .info
        .tiles
        .iter()
        .find(|(w, _)| w.eq_ignore_ascii_case(&world))
    {
        for cx in (lo.0 >> 4)..=(hi.0 >> 4) {
            for cz in (lo.2 >> 4)..=(hi.2 >> 4) {
                if let Some(chunk) = chunks.get(&(cx, cz)) {
                    for (p, t) in chunk.iter() {
                        if inside(p) && !c.info.tile_edits.contains_key(&(world.clone(), *p)) {
                            found.push((*p, t.clone()));
                        }
                    }
                }
                if found.len() > 100_000 {
                    break;
                }
            }
        }
    }
    for ((w, p), t) in &c.info.tile_edits {
        if w == &world && inside(p) {
            if let Some(t) = t {
                found.push((*p, t.clone()));
            }
        }
    }
    found.sort_by_key(|(p, _)| (p.1, p.0, p.2));
    let list = found
        .into_iter()
        .map(|(p, t)| {
            LVal::Obj(vec![
                ("x".into(), LVal::Int(p.0 as i64)),
                ("y".into(), LVal::Int(p.1 as i64)),
                ("z".into(), LVal::Int(p.2 as i64)),
                ("tile".into(), t.to_lval()),
            ])
        })
        .collect();
    push_val(c, l, &LVal::List(list));
    1
}

/// `server._tileset(x, y, z, quoi, a, b, c)` : change les données d'un bloc. quoi = « slot »
/// (a : case à partir de 0, b : fiche de l'objet, c : quantité), « clear » (vide le
/// contenu), « data » (a : clé, b : valeur en texte, par exemple le texte d'un panneau).
unsafe extern "C" fn l_tileset(l: L) -> c_int {
    let c = ctx(l);
    let (Some(x), Some(y), Some(z), Some(what)) = (
        arg_int(c, l, 1),
        arg_int(c, l, 2),
        arg_int(c, l, 3),
        arg_str(c, l, 4),
    ) else {
        return bad_call(c, "tile:setItem(case, objet)");
    };
    let world = c.target_world();
    let Some(mut tile) = c.tile_at(&world, (x, y, z)) else {
        return bad_call(c, "pas de bloc à données à cette position");
    };
    let (key, value) = match what.as_str() {
        "slot" => {
            let Some(slot) = arg_int(c, l, 5) else {
                return bad_call(c, "tile:setItem(case, objet)");
            };
            if slot < 0 || slot as usize >= tile.items.len() {
                return bad_call(c, "tile:setItem : case hors du contenu");
            }
            let sheet = arg_str(c, l, 6).unwrap_or_default();
            let count = arg_int(c, l, 7).unwrap_or(1).clamp(0, 64) as u8;
            tile.items[slot as usize] = ItemSnap::from_sheet(&sheet, count);
            (format!("slot:{}", slot), format!("{}\t{}", count, sheet))
        }
        "clear" => {
            tile.items.iter_mut().for_each(|i| *i = ItemSnap::default());
            ("clear".to_string(), String::new())
        }
        "data" => {
            let (Some(k), Some(v)) = (arg_str(c, l, 5), arg_str(c, l, 6)) else {
                return bad_call(c, "tile:setData(clé, valeur)");
            };
            tile.data.retain(|(key, _)| *key != k);
            tile.data.push((k.clone(), LVal::Str(v.clone())));
            (format!("data:{}", k), v)
        }
        _ => return bad_call(c, "tile : changement inconnu"),
    };
    c.info
        .tile_edits
        .insert((world.clone(), (x, y, z)), Some(tile));
    if c.actions.len() < 4096 {
        let action = Action::Modify(
            c.name.clone(),
            "tile".into(),
            format!("{} {} {}", x, y, z),
            key,
            value,
        );
        c.actions.push(Action::In(world, Box::new(action)));
    }
    0
}

/// `server._tileinit(x, y, z, sorte, cases, texte)` : un bloc à données que le serveur n'a
/// pas encore créé (coffre jamais ouvert) : le plugin le voit vide, de cette sorte et de
/// cette taille, jusqu'à ce que le serveur le crée (au premier changement). Un panneau
/// (« Sign ») reçoit un texte vide.
unsafe extern "C" fn l_tileinit(l: L) -> c_int {
    let c = ctx(l);
    let (Some(x), Some(y), Some(z), Some(kind)) = (
        arg_int(c, l, 1),
        arg_int(c, l, 2),
        arg_int(c, l, 3),
        arg_str(c, l, 4),
    ) else {
        return 0;
    };
    let size = arg_int(c, l, 5).unwrap_or(0).clamp(0, 54) as usize;
    let world = c.target_world();
    if c.tile_at(&world, (x, y, z)).is_none() {
        let data = if kind == "Sign" {
            vec![("Text".to_string(), LVal::Str(String::new()))]
        } else {
            Vec::new()
        };
        c.info.tile_edits.insert(
            (world, (x, y, z)),
            Some(TileSnap {
                kind,
                items: vec![ItemSnap::default(); size],
                data,
            }),
        );
    }
    0
}

/// `server._game()` : heure, météo et règles du monde visé.
unsafe extern "C" fn l_game(l: L) -> c_int {
    let c = ctx(l);
    let world = c.target_world();
    let Some(g) = c
        .info
        .games
        .iter()
        .find(|(w, _)| w.eq_ignore_ascii_case(&world))
        .map(|(_, g)| g.clone())
    else {
        return 0;
    };
    push_val(
        c,
        l,
        &LVal::Obj(vec![
            ("time".into(), LVal::Int(g.time)),
            ("dayCycle".into(), LVal::Bool(g.day_cycle)),
            ("weather".into(), LVal::Str(g.weather)),
            ("weatherLeft".into(), LVal::Int(g.weather_left as i64)),
            ("rules".into(), LVal::Obj(g.rules)),
            ("difficulty".into(), LVal::Str(g.difficulty)),
            ("spawnX".into(), LVal::Int(g.spawn.0 as i64)),
            ("spawnY".into(), LVal::Int(g.spawn.1 as i64)),
            ("spawnZ".into(), LVal::Int(g.spawn.2 as i64)),
        ]),
    );
    1
}

/// `server._gameset(clé, valeur)` : change l'heure (« time »), son cours (« daycycle »), la
/// météo (« weather », valeur « rain 600 » : temps et durée en ticks), une règle
/// (« rule:keepInventory ») ou la difficulté de tout le serveur (« difficulty »). Appliqué par le serveur à la fin de l'appel, dans le monde visé.
unsafe extern "C" fn l_gameset(l: L) -> c_int {
    let c = ctx(l);
    let (Some(key), Some(value)) = (arg_str(c, l, 1), arg_str(c, l, 2)) else {
        return bad_call(c, "world:setTime(heure)");
    };
    let world = c.target_world();
    // (la difficulté vaut pour tous les mondes)
    if key == "difficulty" {
        for (_, g) in std::sync::Arc::make_mut(&mut c.info.games).iter_mut() {
            g.difficulty = value.clone();
        }
    }
    if let Some((_, g)) = std::sync::Arc::make_mut(&mut c.info.games)
        .iter_mut()
        .find(|(w, _)| w.eq_ignore_ascii_case(&world))
    {
        match key.as_str() {
            "difficulty" => {}
            "time" => {
                if let Ok(t) = value.parse() {
                    g.time = t;
                }
            }
            "daycycle" => g.day_cycle = value == "true",
            "spawn" => {
                let v: Vec<i32> = value
                    .split_whitespace()
                    .filter_map(|n| n.parse().ok())
                    .collect();
                if v.len() == 3 {
                    g.spawn = (v[0], v[1], v[2]);
                }
            }
            "weather" => {
                g.weather = value.split(' ').next().unwrap_or("clear").to_string();
            }
            k => {
                if let Some(rule) = k.strip_prefix("rule:") {
                    let v = match value.as_str() {
                        "true" => LVal::Bool(true),
                        "false" => LVal::Bool(false),
                        n => n.parse().map(LVal::Int).unwrap_or(LVal::Str(n.to_string())),
                    };
                    match g
                        .rules
                        .iter_mut()
                        .find(|(r, _)| r.eq_ignore_ascii_case(rule))
                    {
                        Some(r) => r.1 = v,
                        None => g.rules.push((rule.to_string(), v)),
                    }
                }
            }
        }
    }
    if c.actions.len() < 4096 {
        let action = Action::Modify(c.name.clone(), "game".into(), key, String::new(), value);
        c.actions.push(Action::In(world, Box::new(action)));
    }
    0
}

/// Retrouve le contexte du plugin, passé en première « upvalue » de chaque fonction.
unsafe fn ctx<'a>(l: L) -> &'a mut Ctx {
    let api = &*API.load(Ordering::Relaxed);
    &mut *((api.touserdata)(l, REGISTRY - 1) as *mut Ctx)
}

/// Arguments des fonctions de l'API : texte (un nombre est converti), fonction gardée dans
/// le registre.
unsafe fn arg_str(c: &Ctx, l: L, i: c_int) -> Option<String> {
    let t = (c.api.type_)(l, i);
    if t != T_STRING && t != T_NUMBER {
        return None;
    }
    let mut len = 0usize;
    let p = (c.api.tolstring)(l, i, &mut len);
    if p.is_null() {
        return None;
    }
    Some(String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned())
}

unsafe fn arg_fn(c: &Ctx, l: L, i: c_int) -> Option<c_int> {
    if (c.api.type_)(l, i) != T_FUNCTION {
        return None;
    }
    (c.api.pushvalue)(l, i);
    Some((c.api.ref_)(l, REGISTRY))
}

/// Signale un appel mal formé dans la console, sans erreur Lua.
fn bad_call(c: &Ctx, what: &str) -> c_int {
    warn!("[{}] appel invalide : {}", c.name, what);
    0
}

/// server.log / server.warn : ligne de console préfixée du nom du plugin.
unsafe extern "C" fn l_log(l: L) -> c_int {
    let c = ctx(l);
    let msg = arg_str(c, l, 1).unwrap_or_default();
    info!("[{}] {}", c.name, msg);
    0
}

unsafe extern "C" fn l_warn(l: L) -> c_int {
    let c = ctx(l);
    let msg = arg_str(c, l, 1).unwrap_or_default();
    warn!("[{}] {}", c.name, msg);
    0
}

/// server.on(événement, fonction)
unsafe extern "C" fn l_on(l: L) -> c_int {
    let c = ctx(l);
    match (arg_str(c, l, 1), arg_fn(c, l, 2)) {
        (Some(ev), Some(f)) => {
            c.handlers.entry(ev).or_insert_with(Vec::new).push(f);
            0
        }
        _ => bad_call(c, "server.on(événement, fonction)"),
    }
}

/// server.command(nom, [description,] fonction)
unsafe extern "C" fn l_command(l: L) -> c_int {
    let c = ctx(l);
    c.cmd_stamp += 1;
    // Forme courte : server.command(nom, fonction), la description vient de plugin.yml
    if (c.api.type_)(l, 2) == T_FUNCTION {
        if let (Some(name), Some(f)) = (arg_str(c, l, 1), arg_fn(c, l, 2)) {
            let name = name.trim_start_matches('/').to_lowercase();
            let desc = c
                .declared
                .iter()
                .find(|d| d.name == name)
                .map(|d| d.description.clone())
                .unwrap_or_default();
            c.commands.push((name, desc, f));
            return 0;
        }
    }
    match (arg_str(c, l, 1), arg_str(c, l, 2), arg_fn(c, l, 3)) {
        (Some(name), Some(desc), Some(f)) => {
            c.commands
                .push((name.trim_start_matches('/').to_lowercase(), desc, f));
            0
        }
        _ => bad_call(c, "server.command(nom, description, fonction)"),
    }
}

/// server._cmddecl(nom, description, usage, permission, défaut) : la fiche d'une commande
/// écrite dans le code (une classe Command) — ce qu'un plugin.yml dirait sous `commands:`.
/// Elle remplace celle du plugin.yml si la commande y figure aussi.
unsafe extern "C" fn l_command_decl(l: L) -> c_int {
    let c = ctx(l);
    let text = |i: c_int| arg_str(c, l, i).unwrap_or_default();
    let name = text(1).trim_start_matches('/').to_lowercase();
    if name.is_empty()
        || name.len() > 32
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return bad_call(c, "commande : nom fait de lettres, chiffres, _ et -");
    }
    let (description, usage, permission, default) = (text(2), text(3), text(4), text(5));
    if !permission.is_empty() && !c.code_perms.iter().any(|(n, _)| *n == permission) {
        let default = match default.as_str() {
            "true" | "all" | "everyone" => PermDefault::Everyone,
            "false" | "none" | "nobody" => PermDefault::Nobody,
            "notop" => PermDefault::NotOp,
            _ => PermDefault::Op,
        };
        c.code_perms.push((permission.clone(), default));
    }
    c.cmd_stamp += 1;
    let decl = CommandDecl {
        name: name.clone(),
        description,
        usage,
        permission: (!permission.is_empty()).then_some(permission),
    };
    match c.declared.iter_mut().find(|d| d.name == name) {
        Some(existing) => *existing = decl,
        None => c.declared.push(decl),
    }
    0
}

/// Minuteries en ticks, utilisées par le planificateur des plugins (getScheduler).
unsafe fn add_timer(l: L, repeat: bool) -> c_int {
    let c = ctx(l);
    let mut ok = 0;
    let ticks = (c.api.tointegerx)(l, 1, &mut ok);
    match arg_fn(c, l, 2) {
        Some(f) if ok != 0 && ticks >= 1 => {
            let ticks = ticks as u64;
            c.timers.push(Timer {
                at: c.tick + ticks,
                every: if repeat { ticks } else { 0 },
                func: f,
            });
            0
        }
        _ => bad_call(c, "getScheduler() : tâche et nombre de ticks attendus"),
    }
}

unsafe extern "C" fn l_after(l: L) -> c_int {
    add_timer(l, false)
}

unsafe extern "C" fn l_every(l: L) -> c_int {
    add_timer(l, true)
}

/// server._modify(sorte, nom, clé, valeur) : derrière `server.items.modify` et
/// `server.blocks.modify` (le préambule a déjà vérifié les types).
unsafe extern "C" fn l_modify(l: L) -> c_int {
    let c = ctx(l);
    if c.actions.len() >= 4096 {
        return 0;
    }
    match (
        arg_str(c, l, 1),
        arg_str(c, l, 2),
        arg_str(c, l, 3),
        arg_str(c, l, 4),
    ) {
        (Some(kind), Some(name), Some(key), Some(value)) => {
            let action = Action::Modify(c.name.clone(), kind, name, key, value);
            c.push_in_world(action)
        }
        _ => return bad_call(c, "server.items.modify(nom, valeurs)"),
    }
    0
}

/// server.setMotd(texte) / server.getMotd()
unsafe extern "C" fn l_set_motd(l: L) -> c_int {
    let c = ctx(l);
    match arg_str(c, l, 1) {
        Some(m) => {
            c.info.motd = m.clone();
            c.actions.push(Action::SetMotd(m));
            0
        }
        None => bad_call(c, "server.setMotd(texte)"),
    }
}

unsafe extern "C" fn l_motd(l: L) -> c_int {
    let c = ctx(l);
    (c.api.pushlstring)(l, c.info.motd.as_ptr() as *const c_char, c.info.motd.len());
    1
}

/// Pseudos des joueurs en jeu (utilisé par getOnlinePlayers).
unsafe extern "C" fn l_players(l: L) -> c_int {
    let c = ctx(l);
    (c.api.createtable)(l, c.info.players.len() as c_int, 0);
    for (i, p) in c.info.players.iter().enumerate() {
        (c.api.pushlstring)(l, p.as_ptr() as *const c_char, p.len());
        (c.api.rawseti)(l, -2, i as i64 + 1);
    }
    1
}

/// Les mondes ouverts, le principal en premier.
unsafe extern "C" fn l_worlds(l: L) -> c_int {
    let c = ctx(l);
    (c.api.createtable)(l, c.info.worlds.len() as c_int, 0);
    for (i, w) in c.info.worlds.iter().enumerate() {
        (c.api.pushlstring)(l, w.as_ptr() as *const c_char, w.len());
        (c.api.rawseti)(l, -2, i as i64 + 1);
    }
    1
}

/// `server._bans()` : les bannissements en cours, { cible, ip, raison, par, fin } (fin : -1
/// pour un bannissement définitif).
unsafe extern "C" fn l_bans(l: L) -> c_int {
    let c = ctx(l);
    let list: Vec<LVal> = c
        .info
        .bans
        .iter()
        .map(|(target, ip, reason, by, until)| {
            LVal::Map(vec![
                ("target", LVal::Str(target.clone())),
                ("ip", LVal::Bool(*ip)),
                ("reason", LVal::Str(reason.clone())),
                ("by", LVal::Str(by.clone())),
                ("expires", LVal::Int(*until)),
            ])
        })
        .collect();
    push_val(c, l, &LVal::List(list));
    1
}

/// `server._groups()` : les groupes de permissions, { name, permissions = { [n] = bool },
/// inherits, members, default }.
unsafe extern "C" fn l_groups(l: L) -> c_int {
    let c = ctx(l);
    let list: Vec<LVal> = c
        .info
        .groups
        .iter()
        .map(|g| {
            LVal::Map(vec![
                ("name", LVal::Str(g.name.clone())),
                (
                    "permissions",
                    LVal::List(
                        g.permissions
                            .iter()
                            .map(|(n, v)| {
                                LVal::Map(vec![
                                    ("node", LVal::Str(n.clone())),
                                    ("value", LVal::Bool(*v)),
                                ])
                            })
                            .collect(),
                    ),
                ),
                (
                    "inherits",
                    LVal::List(g.inherits.iter().map(|s| LVal::Str(s.clone())).collect()),
                ),
                (
                    "members",
                    LVal::List(g.members.iter().map(|s| LVal::Str(s.clone())).collect()),
                ),
                ("default", LVal::Bool(g.default)),
            ])
        })
        .collect();
    push_val(c, l, &LVal::List(list));
    1
}

/// `server._useworld(nom)` : le prochain appel (lecture, pose de blocs, créature, PNJ) vise ce monde.
unsafe extern "C" fn l_use_world(l: L) -> c_int {
    let c = ctx(l);
    c.target = arg_str(c, l, 1).unwrap_or_default();
    0
}

/// Hauteur des pieds d'après celle des yeux, arrondie au dix-millième (les positions
/// voyagent en nombres à virgule simple : sans arrondi, 64 deviendrait 64,0000027…).
fn feet(eye: f32) -> f64 {
    ((eye as f64 - 1.62) * 10_000.0).round() / 10_000.0
}

/// Nombre fini à cette position.
unsafe fn arg_num(c: &Ctx, l: L, i: c_int) -> Option<f64> {
    let mut ok = 0;
    let v = (c.api.tonumberx)(l, i, &mut ok);
    if ok != 0 && v.is_finite() {
        Some(v)
    } else {
        None
    }
}

/// `server._wrap(fonction)` : enregistre la fabrique d'objets Player (appelé par le préambule).
unsafe extern "C" fn l_set_wrap(l: L) -> c_int {
    let c = ctx(l);
    if let Some(f) = arg_fn(c, l, 1) {
        c.wrap = f;
    }
    0
}

/// server._ground(monde) : les objets au sol d'un monde (vide : le principal), un par ligne,
/// champs séparés par des tabulations — identifiant, numéro de suivi (0 si l'objet n'a pas été
/// lâché par ce plugin), objet, nombre, x, y, z.
unsafe extern "C" fn l_ground(l: L) -> c_int {
    let c = ctx(l);
    let world = arg_str(c, l, 1).unwrap_or_default();
    let main = c.info.worlds.first().cloned().unwrap_or_default();
    let wanted = if world.is_empty() { main } else { world };
    let mut out = String::new();
    if let Some((_, items)) = c
        .info
        .ground
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(&wanted))
    {
        for g in items {
            use std::fmt::Write;
            let ticket = match &g.owner {
                Some((p, t)) if **p == *c.name => *t,
                _ => 0,
            };
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                g.id, ticket, g.name, g.count, g.pos.0, g.pos.1, g.pos.2
            );
        }
    }
    (c.api.pushlstring)(l, out.as_ptr() as *const c_char, out.len());
    1
}

/// `server._pget(pseudo, donnée)` : lit une donnée d'un joueur en jeu.
/// server._mobs(monde) : les créatures d'un monde (vide : le principal), une par ligne, champs
/// séparés par des tabulations — identifiant, sorte, apparence, fiche de plugin (0 ou 1),
/// x, y, z, vie, vie maximale, petit (0 ou 1), nom. Le préambule en fait des objets Creature.
unsafe extern "C" fn l_mobs(l: L) -> c_int {
    let c = ctx(l);
    let world = arg_str(c, l, 1).unwrap_or_default();
    let main = c.info.worlds.first().cloned().unwrap_or_default();
    let wanted = if world.is_empty() { main } else { world };
    let mut out = String::new();
    if let Some((_, mobs)) = c
        .info
        .mobs
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(&wanted))
    {
        for m in mobs {
            use std::fmt::Write;
            let name: String = m
                .name
                .chars()
                // (retour à la ligne d'un nom sur plusieurs lignes : \x1f ici, rendu par le bac à sable)
                .map(|ch| {
                    if ch == '\n' {
                        '\x1f'
                    } else if ch.is_control() {
                        ' '
                    } else {
                        ch
                    }
                })
                .collect();
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                m.id,
                m.custom.as_deref().unwrap_or(m.looks),
                m.looks,
                m.custom.is_some() as u8,
                m.pos.0,
                m.pos.1,
                m.pos.2,
                m.health,
                m.max_health,
                m.baby as u8,
                name
            );
        }
    }
    (c.api.pushlstring)(l, out.as_ptr() as *const c_char, out.len());
    1
}

unsafe extern "C" fn l_pget(l: L) -> c_int {
    let c = ctx(l);
    let (name, key) = match (arg_str(c, l, 1), arg_str(c, l, 2)) {
        (Some(n), Some(k)) => (n, k),
        _ => return 0,
    };
    let p = match c.info.pdata.iter().find(|p| p.name == name) {
        Some(p) => p,
        None => return 0,
    };
    let text = |s: &str| {
        (c.api.pushlstring)(l, s.as_ptr() as *const c_char, s.len());
        1
    };
    let num = |v: f64| {
        (c.api.pushnumber)(l, v);
        1
    };
    match key.as_str() {
        "online" => {
            (c.api.pushboolean)(l, 1);
            1
        }
        "op" => {
            (c.api.pushboolean)(l, p.op as c_int);
            1
        }
        "perm" => {
            let node = arg_str(c, l, 3).unwrap_or_default().to_lowercase();
            (c.api.pushboolean)(l, has_permission(p, &c.info.perms, &node) as c_int);
            1
        }
        "display" => text(&p.display_name),
        "world" => text(&p.world),
        "tag" => text(&p.name_tag),
        "score_tag" => text(&p.score_tag),
        "health" => num(p.health as f64),
        "max_health" => num(p.max_health as f64),
        "absorption" => num(p.absorption as f64),
        "food" => num(p.food as f64),
        "xp_level" => {
            (c.api.pushinteger)(l, p.xp_level as i64);
            1
        }
        "xp_progress" => num(p.xp_progress as f64),
        "first_played" => {
            (c.api.pushinteger)(l, p.first_played as i64);
            1
        }
        "yaw" => num(p.yaw as f64),
        "pitch" => num(p.pitch as f64),
        "held" => text(&p.held),
        "armor" => text(&p.armor.join("\n")),
        "xuid" => text(&p.xuid),
        "groups" => text(&p.groups.join("\n")),
        "address" => text(&p.address),
        "vanished" => {
            (c.api.pushboolean)(l, p.vanished as c_int);
            1
        }
        "hidden" => text(&p.hidden.join("\n")),
        "ping" => match p.ping {
            Some(ms) => {
                (c.api.pushinteger)(l, ms as i64);
                1
            }
            None => 0,
        },
        "riding" | "flying" | "on_ground" | "parts_ok" | "allow_flight" | "immobile"
        | "offhand_placing" => {
            let v = match key.as_str() {
                "riding" => p.riding,
                "offhand_placing" => p.offhand_placing,
                "immobile" => p.immobile,
                "flying" => p.flying,
                "allow_flight" => p.allow_flight,
                "on_ground" => p.on_ground,
                _ => p.parts_ok,
            };
            (c.api.pushboolean)(l, v as c_int);
            1
        }
        "held_name" => text(&p.held_label.0),
        // (les lignes, séparées par un retour à la ligne : découpées côté Lua)
        "held_lore" => text(&p.held_label.1.join("\n")),
        // joueur:getSkin() : { id, width, height, data = points RGBA, persona }
        "skin" => {
            let Some(SkinRef(s)) = &p.skin else {
                return 0;
            };
            (c.api.createtable)(l, 0, 5);
            (c.api.pushlstring)(l, s.id.as_ptr() as *const c_char, s.id.len());
            (c.api.setfield)(l, -2, c"id".as_ptr());
            (c.api.pushinteger)(l, s.width as i64);
            (c.api.setfield)(l, -2, c"width".as_ptr());
            (c.api.pushinteger)(l, s.height as i64);
            (c.api.setfield)(l, -2, c"height".as_ptr());
            (c.api.pushlstring)(l, s.data.as_ptr() as *const c_char, s.data.len());
            (c.api.setfield)(l, -2, c"data".as_ptr());
            (c.api.pushboolean)(l, s.persona as c_int);
            (c.api.setfield)(l, -2, c"persona".as_ptr());
            1
        }
        "gamemode" => {
            (c.api.pushinteger)(l, p.gamemode as i64);
            1
        }
        "pos" => {
            // Les plugins voient la position des pieds (le serveur garde celle des yeux)
            (c.api.pushnumber)(l, p.pos.0 as f64);
            (c.api.pushnumber)(l, feet(p.pos.1));
            (c.api.pushnumber)(l, p.pos.2 as f64);
            3
        }
        _ => 0,
    }
}

/// `server._pset(pseudo, donnée, valeur)` : demande au serveur de changer une donnée.
/// La copie visible par le plugin est mise à jour tout de suite ; le serveur applique
/// (et borne) le changement à la fin de l'appel.
unsafe extern "C" fn l_pset(l: L) -> c_int {
    let c = ctx(l);
    let (name, key) = match (arg_str(c, l, 1), arg_str(c, l, 2)) {
        (Some(n), Some(k)) => (n, k),
        _ => return bad_call(c, "joueur:setXxx(valeur)"),
    };
    if !c.info.pdata.iter().any(|p| p.name == name) {
        return 0; // joueur parti entre-temps
    }
    let flag = match (c.api.type_)(l, 3) {
        T_BOOLEAN => LVal::Bool((c.api.toboolean)(l, 3) != 0),
        _ => LVal::Nil,
    };
    let value = match key.as_str() {
        "op" => match flag {
            LVal::Bool(_) => flag,
            _ => return bad_call(c, "joueur:setOp(true ou false)"),
        },
        k if k.starts_with("perm:") && k.len() > 5 && k.len() <= 69 => flag,
        "allow_flight" => match flag {
            LVal::Bool(_) => flag,
            _ => return bad_call(c, "joueur:setAllowFlight(true ou false)"),
        },
        "offhand_placing" => match flag {
            LVal::Bool(_) => flag,
            _ => return bad_call(c, "joueur:setOffhandPlacing(true ou false)"),
        },
        "display" | "tag" | "effect" | "menu" | "world" => match arg_str(c, l, 3) {
            Some(s) => LVal::Str(s),
            None => return bad_call(c, "un texte est attendu"),
        },
        "gamemode" => match arg_num(c, l, 3) {
            Some(v) if [0.0, 1.0, 2.0, 3.0].contains(&v) => LVal::Num(v),
            _ => {
                return bad_call(
                    c,
                    "joueur:setGamemode(0 à 3) : 0 survie, 1 créatif, 2 aventure, 3 spectateur",
                )
            }
        },
        // joueur:setProperty (propriété déclarée par server.playerProperties.define)
        k if k.starts_with("prop:") && k.len() > 5 && k.len() <= 69 => match arg_num(c, l, 3) {
            Some(v) => LVal::Num(v),
            None => return bad_call(c, "joueur:setProperty(\"monplugin:nom\", nombre)"),
        },
        "health" | "max_health" | "food" | "xp_level" | "xp_progress" => match arg_num(c, l, 3) {
            Some(v) => LVal::Num(v),
            None => return bad_call(c, "un nombre est attendu"),
        },
        // joueur:damage(n) : un coup (armure, effets, écouteurs), appliqué par le serveur
        "damage" => match arg_num(c, l, 3) {
            Some(v) if v.is_finite() && v > 0.0 => LVal::Num(v),
            _ => return bad_call(c, "joueur:damage(dégâts) : un nombre positif attendu"),
        },
        _ => return 0,
    };
    if let Some(p) = std::sync::Arc::make_mut(&mut c.info.pdata)
        .iter_mut()
        .find(|p| p.name == name)
    {
        match (key.as_str(), &value) {
            ("display", LVal::Str(s)) => p.display_name = s.clone(),
            ("tag", LVal::Str(s)) => p.name_tag = s.clone(),
            ("health", LVal::Num(v)) => p.health = *v as f32,
            ("max_health", LVal::Num(v)) => p.max_health = *v as f32,
            ("food", LVal::Num(v)) => p.food = *v as f32,
            ("xp_level", LVal::Num(v)) => p.xp_level = *v as i32,
            ("xp_progress", LVal::Num(v)) => p.xp_progress = *v as f32,
            ("gamemode", LVal::Num(v)) => p.gamemode = *v as i32,
            ("op", LVal::Bool(b)) => p.op = *b,
            ("offhand_placing", LVal::Bool(b)) => p.offhand_placing = *b,
            ("allow_flight", LVal::Bool(b)) => {
                p.allow_flight = *b;
                if !*b {
                    p.flying = false;
                }
            }
            (k, v) if k.starts_with("perm:") => {
                let node = &k[5..];
                p.perms.retain(|(n, _)| n != node);
                if let LVal::Bool(b) = v {
                    p.perms.push((node.to_string(), *b));
                }
            }
            _ => {}
        }
    }
    if c.actions.len() < 4096 {
        c.actions.push(Action::PlayerSet(name, key, value));
    }
    0
}

/// Plus grand volume lu d'un coup par `server._blocks`.
const MAX_READ: i64 = 1_000_000;
/// Plus grand nombre de blocs posés d'un coup (`server._setblocks`).
const MAX_WRITE: usize = 1_000_000;

/// Coordonnée entière, dans les limites du monde.
unsafe fn arg_int(c: &Ctx, l: L, i: c_int) -> Option<i32> {
    arg_num(c, l, i)
        .filter(|v| v.abs() < 3.0e7)
        .map(|v| v.floor() as i32)
}

/// `server._block(x, y, z)` : état du bloc (entier), ou nil hors d'un appel.
unsafe extern "C" fn l_block(l: L) -> c_int {
    let c = ctx(l);
    let (x, y, z) = match (arg_int(c, l, 1), arg_int(c, l, 2), arg_int(c, l, 3)) {
        (Some(x), Some(y), Some(z)) => (x, y, z),
        _ => return bad_call(c, "world:getBlock(x, y, z)"),
    };
    match c.view() {
        Some(w) => {
            (c.api.pushinteger)(l, w.get(x, y, z) as i64);
            1
        }
        None => 0,
    }
}

/// `server._blocks(x1, y1, z1, x2, y2, z2)` : états de tous les blocs du volume, dans une
/// table plate rangée par y, puis x, puis z (comme on lit les étages d'un bâtiment).
unsafe extern "C" fn l_blocks(l: L) -> c_int {
    let c = ctx(l);
    let mut v = [0i32; 6];
    for (i, slot) in v.iter_mut().enumerate() {
        match arg_int(c, l, i as c_int + 1) {
            Some(n) => *slot = n,
            None => return bad_call(c, "world:getBlocks(x1, y1, z1, x2, y2, z2)"),
        }
    }
    let (x1, x2) = (v[0].min(v[3]), v[0].max(v[3]));
    let (y1, y2) = (v[1].min(v[4]), v[1].max(v[4]));
    let (z1, z2) = (v[2].min(v[5]), v[2].max(v[5]));
    let volume =
        (x2 as i64 - x1 as i64 + 1) * (y2 as i64 - y1 as i64 + 1) * (z2 as i64 - z1 as i64 + 1);
    if volume > MAX_READ {
        return bad_call(
            c,
            "world:getBlocks : volume trop grand (1 000 000 blocs au plus)",
        );
    }
    let w = match c.view() {
        Some(w) => w,
        None => return 0,
    };
    (c.api.createtable)(l, volume as c_int, 0);
    let mut n = 0i64;
    for y in y1..=y2 {
        for x in x1..=x2 {
            for z in z1..=z2 {
                n += 1;
                (c.api.pushinteger)(l, w.get(x, y, z) as i64);
                (c.api.rawseti)(l, -2, n);
            }
        }
    }
    1
}

/// `server._setblocks(t)` : pose des blocs, `t` étant une table plate { x, y, z, état, x, y, z,
/// état, … }. Appliqué par le serveur à la fin de l'appel.
unsafe extern "C" fn l_setblocks(l: L) -> c_int {
    let c = ctx(l);
    if (c.api.type_)(l, 1) != T_TABLE {
        return bad_call(c, "world:setBlocks({ x, y, z, état, … })");
    }
    let mut list: Vec<(i32, i32, i32, u32)> = Vec::new();
    let mut i = 1i64;
    loop {
        let mut q = [0i64; 4];
        for (k, slot) in q.iter_mut().enumerate() {
            (c.api.rawgeti)(l, 1, i + k as i64);
            let mut ok = 0;
            *slot = (c.api.tointegerx)(l, -1, &mut ok);
            (c.api.settop)(l, -2);
            if ok == 0 {
                if k == 0 {
                    // fin de la table
                    if !list.is_empty() && c.actions.len() < 4096 {
                        c.push_in_world(Action::SetBlocks(list));
                    }
                    return 0;
                }
                return bad_call(c, "world:setBlocks : entrée incomplète (x, y, z, état)");
            }
        }
        if list.len() >= MAX_WRITE {
            return bad_call(
                c,
                "world:setBlocks : trop de blocs d'un coup (1 000 000 au plus)",
            );
        }
        let fits = |v: i64| v.abs() < 30_000_000;
        if fits(q[0]) && fits(q[1]) && fits(q[2]) && (0..=u32::MAX as i64).contains(&q[3]) {
            list.push((q[0] as i32, q[1] as i32, q[2] as i32, q[3] as u32));
        }
        i += 4;
    }
}

/// `server.blockState(nom)` : état par défaut d'un bloc (« stone » ou « minecraft:stone »),
/// ou un état précis : « minecraft:sweet_berry_bush[growth=3] ».
unsafe extern "C" fn l_block_state(l: L) -> c_int {
    let c = ctx(l);
    let name = match arg_str(c, l, 1) {
        Some(n) => n.trim().to_lowercase(),
        None => return 0,
    };
    let bare = name.split('[').next().unwrap_or("");
    let full = if bare.contains(':') {
        name
    } else {
        format!("minecraft:{}", name)
    };
    // (un bloc créé par un plugin : son état d'après sa propriété, « nexus:banc[basalt:facing=2] »)
    let custom = || {
        let (bare, props) = full.split_once('[')?;
        let def = crate::block::custom::find(bare)?;
        let property = def.variants.property()?;
        let (key, value) = props.trim_end_matches(']').split_once('=')?;
        if key.trim() != property {
            return None;
        }
        let variant: usize = value.trim().parse().ok()?;
        (variant < def.variants.count()).then(|| def.state(variant))
    };
    match c
        .info
        .blocks
        .as_ref()
        .and_then(|b| b.state_from_spec(&full))
        .or_else(custom)
    {
        Some(s) => {
            (c.api.pushinteger)(l, s as i64);
            1
        }
        None => 0,
    }
}

/// Octets bruts d'un argument texte (vide s'il n'en est pas un).
unsafe fn arg_bytes<'a>(c: &Ctx, l: L, i: c_int) -> &'a [u8] {
    if (c.api.type_)(l, i) != T_STRING {
        return &[];
    }
    let mut len = 0usize;
    let p = (c.api.tolstring)(l, i, &mut len);
    if p.is_null() {
        return &[];
    }
    std::slice::from_raw_parts(p as *const u8, len)
}

unsafe fn push_bytes(c: &Ctx, l: L, data: &[u8]) -> c_int {
    (c.api.pushlstring)(l, data.as_ptr() as *const c_char, data.len());
    1
}

/// Range une base ouverte ; rend « H » et son numéro.
unsafe fn keep_db(c: &mut Ctx, l: L, db: Db) -> c_int {
    let slot = match c.dbs.iter().position(|d| matches!(d, Db::Closed)) {
        Some(i) => {
            c.dbs[i] = db;
            i
        }
        None => {
            c.dbs.push(db);
            c.dbs.len() - 1
        }
    };
    push_bytes(c, l, format!("H{}", slot + 1).as_bytes())
}

unsafe fn too_many_dbs(c: &Ctx, l: L) -> Option<c_int> {
    (c.dbs.iter().filter(|d| !matches!(d, Db::Closed)).count() >= super::sqlite::MAX_OPEN).then(
        || {
            push_bytes(
                c,
                l,
                format!(
                    "E{} bases ouvertes au plus par plugin : fermez-en une (db:close())",
                    super::sqlite::MAX_OPEN
                )
                .as_bytes(),
            )
        },
    )
}

/// server._sqlopen(chemin) : ouvre une base SQLite. Rend « H » et son numéro, ou « E » et
/// la raison du refus.
unsafe extern "C" fn l_sql_open(l: L) -> c_int {
    let c = ctx(l);
    let path = String::from_utf8_lossy(arg_bytes(c, l, 1)).into_owned();
    if let Some(refusal) = too_many_dbs(c, l) {
        return refusal;
    }
    match super::sqlite::open(&path) {
        Ok(db) => keep_db(c, l, Db::Sqlite(db)),
        Err(why) => push_bytes(c, l, format!("E{why}").as_bytes()),
    }
}

/// server._mysqlopen(hôte, port, utilisateur, mot de passe, base) : se connecte à un serveur
/// MySQL ou MariaDB. Même réponse que `_sqlopen`.
unsafe extern "C" fn l_mysql_open(l: L) -> c_int {
    let c = ctx(l);
    let text = |i: c_int| arg_str(c, l, i).unwrap_or_default();
    let cfg = super::mysql::Config {
        host: text(1),
        port: text(2).parse().unwrap_or(3306),
        user: text(3),
        password: text(4),
        database: text(5),
    };
    if let Some(refusal) = too_many_dbs(c, l) {
        return refusal;
    }
    if !super::database_host_allowed(c.protected, &cfg.host, cfg.port) {
        return push_bytes(c, l, format!("Ece plugin n'a pas le droit de joindre {} : ajoutez cette adresse à plugins.database-hosts dans basalt.yml", crate::log::clean(&cfg.host, 64)).as_bytes());
    }
    match super::mysql::Conn::connect(cfg)
        .and_then(|conn| remote_db(Box::new(conn), c.db_done.clone()))
    {
        Ok(db) => keep_db(c, l, db),
        Err(why) => push_bytes(c, l, format!("E{why}").as_bytes()),
    }
}

/// server._mongoopen(hôte, port, utilisateur, mot de passe, base de l'utilisateur) : se
/// connecte à un serveur MongoDB. Même réponse que `_sqlopen`.
unsafe extern "C" fn l_mongo_open(l: L) -> c_int {
    let c = ctx(l);
    let text = |i: c_int| arg_str(c, l, i).unwrap_or_default();
    let cfg = super::mongo::Config {
        host: text(1),
        port: text(2).parse().unwrap_or(27017),
        user: text(3),
        password: text(4),
        auth_source: text(5),
    };
    if let Some(refusal) = too_many_dbs(c, l) {
        return refusal;
    }
    if !super::database_host_allowed(c.protected, &cfg.host, cfg.port) {
        return push_bytes(c, l, format!("Ece plugin n'a pas le droit de joindre {} : ajoutez cette adresse à plugins.database-hosts dans basalt.yml", crate::log::clean(&cfg.host, 64)).as_bytes());
    }
    match super::mongo::Conn::connect(cfg)
        .and_then(|conn| remote_db(Box::new(conn), c.db_done.clone()))
    {
        Ok(db) => keep_db(c, l, db),
        Err(why) => push_bytes(c, l, format!("E{why}").as_bytes()),
    }
}

/// server._sqlrun(numéro, a, b) : exécute et attend. Pour SQLite et MySQL, `a` est
/// l'instruction et `b` ses valeurs (voir `sqlite::run` pour la réponse) ; pour MongoDB, `a` est
/// le document de commande et la réponse le document rendu. « E » et la raison en cas d'erreur.
unsafe extern "C" fn l_sql_run(l: L) -> c_int {
    let c = ctx(l);
    let slot = std::str::from_utf8(arg_bytes(c, l, 1))
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(0);
    let (a, b) = (arg_bytes(c, l, 2), arg_bytes(c, l, 3));
    let reply = match slot.checked_sub(1).and_then(|s| c.dbs.get_mut(s)) {
        Some(db) => db.run_now(a, b),
        None => "Ecette base est fermée".as_bytes().to_vec(),
    };
    push_bytes(c, l, &reply)
}

/// server._dbsubmit(numéro, a, b) : envoie la requête à un serveur de bases de données sans
/// attendre. Rend « T » et le numéro sous lequel la réponse reviendra par `_dbtake`, ou « E »
/// et la raison. Une base locale (SQLite) n'a pas de fil : rend « S », à exécuter sur place.
unsafe extern "C" fn l_db_submit(l: L) -> c_int {
    let c = ctx(l);
    let slot = std::str::from_utf8(arg_bytes(c, l, 1))
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(0);
    let (a, b) = (arg_bytes(c, l, 2).to_vec(), arg_bytes(c, l, 3).to_vec());
    let ticket = c.db_ticket + 1;
    let sent = match slot.checked_sub(1).and_then(|s| c.dbs.get(s)) {
        Some(Db::Remote(tx)) => tx
            .send(DbRequest {
                a,
                b,
                reply: DbReply::Later(ticket),
            })
            .map_err(|_| "Econnexion fermée"),
        Some(Db::Sqlite(_)) => Err("S"),
        _ => Err("Ecette base est fermée"),
    };
    match sent {
        Ok(()) => {
            c.db_ticket = ticket;
            c.db_waiting += 1;
            push_bytes(c, l, format!("T{ticket}").as_bytes())
        }
        Err(why) => push_bytes(c, l, why.as_bytes()),
    }
}

/// server._dbtake() : la prochaine réponse arrivée — son numéro sur huit octets, puis la
/// réponse — ou un texte vide s'il n'y en a pas.
unsafe extern "C" fn l_db_take(l: L) -> c_int {
    let c = ctx(l);
    let next = c.db_done.lock().ok().and_then(|mut q| q.pop_front());
    match next {
        Some((ticket, reply)) => {
            c.db_waiting = c.db_waiting.saturating_sub(1);
            let mut out = ticket.to_le_bytes().to_vec();
            out.extend_from_slice(&reply);
            push_bytes(c, l, &out)
        }
        None => push_bytes(c, l, b""),
    }
}

/// server._http(méthode, adresse, en-têtes, corps, délai) : lance une requête HTTP sur un fil
/// à part. Rend « T<numéro> » (la réponse arrivera comme celle d'une base de données) ou
/// « E<raison> ». Les en-têtes : « Nom: valeur », un par ligne.
unsafe extern "C" fn l_http(l: L) -> c_int {
    let c = ctx(l);
    let (Some(method), Some(url)) = (arg_str(c, l, 1), arg_str(c, l, 2)) else {
        return bad_call(c, "server.http.request({ url = ..., method = ... })");
    };
    let headers_text = arg_str(c, l, 3).unwrap_or_default();
    let body = arg_bytes(c, l, 4).to_vec();
    let timeout = arg_num(c, l, 5).unwrap_or(10.0).clamp(1.0, 30.0) as u64;
    let refuse = |why: String| push_bytes(c, l, format!("E{why}").as_bytes());
    if method.is_empty() || method.len() > 16 || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return refuse("méthode invalide (GET, POST, PUT, PATCH, DELETE…)".into());
    }
    if let Err(why) = super::http::split_url(&url) {
        return refuse(why);
    }
    if body.len() > super::http::MAX_SENT {
        return refuse("corps trop long (1 Mo au plus)".into());
    }
    let mut headers = Vec::new();
    for line in headers_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(64)
    {
        let Some((k, v)) = line.split_once(':') else {
            return refuse(format!(
                "en-tête invalide : {}",
                crate::log::clean(line, 64)
            ));
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty()
            || !k
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || v.chars().any(|ch| ch.is_control())
            || v.len() > 8192
        {
            return refuse(format!("en-tête invalide : {}", crate::log::clean(k, 64)));
        }
        headers.push((k.to_string(), v.to_string()));
    }
    if c.http_running.load(std::sync::atomic::Ordering::Relaxed) >= super::http::MAX_RUNNING {
        return refuse(format!(
            "trop de requêtes HTTP en cours ({} au plus par plugin)",
            super::http::MAX_RUNNING
        ));
    }
    let ticket = c.db_ticket + 1;
    let req = super::http::Request {
        method,
        url,
        headers,
        body,
        timeout,
    };
    if !super::http::spawn(
        c.protected,
        req,
        ticket,
        c.db_done.clone(),
        c.http_running.clone(),
    ) {
        return refuse("fil de la requête impossible à lancer".into());
    }
    c.db_ticket = ticket;
    c.db_waiting += 1;
    push_bytes(c, l, format!("T{ticket}").as_bytes())
}

/// server._jsondecode(texte) : la valeur Lua, ou nil et la raison.
unsafe extern "C" fn l_json_decode(l: L) -> c_int {
    let c = ctx(l);
    let text = String::from_utf8_lossy(arg_bytes(c, l, 1)).into_owned();
    // (imbrication bornée : un texte hostile ne fait pas déborder la pile)
    let mut depth = 0i32;
    let mut deepest = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for b in text.bytes() {
        if in_str {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    let parsed = if deepest > 128 {
        Err("JSON trop imbriqué (128 niveaux au plus)")
    } else {
        crate::utils::json::parse(&text)
    };
    match parsed {
        Ok(v) => {
            push_val(c, l, &LVal::from_json(&v));
            1
        }
        Err(why) => {
            (c.api.pushnil)(l);
            (c.api.pushlstring)(l, why.as_ptr() as *const c_char, why.len());
            2
        }
    }
}

/// Tâches asynchrones pas encore finies, au plus, par plugin.
const MAX_ASYNC: usize = 1024;

/// server._async(fichier, champs) : envoie une AsyncTask au groupe de travail. Rend son
/// numéro, ou nil et la raison.
unsafe extern "C" fn l_async(l: L) -> c_int {
    let c = ctx(l);
    let (Some(module), Some(data)) = (arg_str(c, l, 1), arg_str(c, l, 2)) else {
        return bad_call(c, "server._async(fichier, champs)");
    };
    let refuse = |why: &str| {
        (c.api.pushnil)(l);
        (c.api.pushlstring)(l, why.as_ptr() as *const c_char, why.len());
        2
    };
    if c.async_running >= MAX_ASYNC {
        return refuse("trop de tâches en cours (1024 au plus)");
    }
    let id = c.async_next + 1;
    let job = super::worker::Job {
        plugin: c.name.clone(),
        src: c.src.clone(),
        protected: c.protected,
        memory: c.memory,
        module,
        data,
        id,
        out: c.async_out.clone(),
    };
    if !super::worker::submit(job) {
        return refuse("groupe de travail indisponible");
    }
    c.async_next = id;
    c.async_running += 1;
    (c.api.pushinteger)(l, id as i64);
    1
}

/// server._asynctake() : le prochain message d'une AsyncTask — numéro, sorte (« p » une
/// nouvelle, « d » la fin, « e » une erreur) et texte — ou rien.
unsafe extern "C" fn l_async_take(l: L) -> c_int {
    let c = ctx(l);
    let next = c.async_out.lock().ok().and_then(|mut q| q.pop_front());
    let Some(done) = next else { return 0 };
    if done.kind != b'p' {
        c.async_running = c.async_running.saturating_sub(1);
    }
    (c.api.pushinteger)(l, done.id as i64);
    let kind = [done.kind];
    (c.api.pushlstring)(l, kind.as_ptr() as *const c_char, 1);
    (c.api.pushlstring)(l, done.text.as_ptr() as *const c_char, done.text.len());
    3
}

/// server._asyncsize() : nombre de fils du groupe de travail.
unsafe extern "C" fn l_async_size(l: L) -> c_int {
    let c = ctx(l);
    (c.api.pushinteger)(l, super::worker::workers() as i64);
    1
}

/// server._hooks(lancer, reprendre) : le préambule confie au serveur la fonction qui lance
/// chaque écouteur dans sa coroutine, et celle qui reprend les coroutines en attente.
unsafe extern "C" fn l_hooks(l: L) -> c_int {
    let c = ctx(l);
    if c.run_ref == 0 {
        if let (Some(run), Some(poll), Some(adopt)) =
            (arg_fn(c, l, 1), arg_fn(c, l, 2), arg_fn(c, l, 3))
        {
            c.run_ref = run;
            c.poll_ref = poll;
            c.adopt_ref = adopt;
        }
    }
    0
}

unsafe extern "C" fn l_sql_close(l: L) -> c_int {
    let c = ctx(l);
    let slot = std::str::from_utf8(arg_bytes(c, l, 1))
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(0);
    if let Some(db) = slot.checked_sub(1).and_then(|s| c.dbs.get_mut(s)) {
        db.close();
    }
    0
}

/// `server.millis()` : une horloge murale en millisecondes (seul l'écart entre deux valeurs
/// compte), pour mesurer une durée ou découper un long travail en tranches.
unsafe extern "C" fn l_millis(l: L) -> c_int {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ms = START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0;
    (ctx(l).api.pushnumber)(l, ms);
    1
}

/// `server.blockName(état)` : nom du bloc d'un état (« minecraft:stone »).
unsafe extern "C" fn l_block_name(l: L) -> c_int {
    let c = ctx(l);
    let mut ok = 0;
    let state = (c.api.tointegerx)(l, 1, &mut ok);
    if ok == 0 {
        return 0;
    }
    match c
        .info
        .blocks
        .as_ref()
        .and_then(|b| b.names.get(&(state as u32)))
    {
        Some(n) => {
            (c.api.pushlstring)(l, n.as_ptr() as *const c_char, n.len());
            1
        }
        None => 0,
    }
}

/// `server._pdo(pseudo, action, …)` : message, téléportation, sauvegarde.
unsafe extern "C" fn l_pdo(l: L) -> c_int {
    let c = ctx(l);
    let (name, verb) = match (arg_str(c, l, 1), arg_str(c, l, 2)) {
        (Some(n), Some(v)) => (n, v),
        _ => return 0,
    };
    if c.actions.len() >= 4096 {
        return 0;
    }
    match verb.as_str() {
        "message" => match arg_str(c, l, 3) {
            Some(text) => c.actions.push(Action::PlayerMessage(name, text)),
            None => return bad_call(c, "joueur:sendMessage(texte)"),
        },
        "teleport" => match (arg_num(c, l, 3), arg_num(c, l, 4), arg_num(c, l, 5)) {
            (Some(x), Some(y), Some(z)) => {
                // Le plugin donne les pieds ; le serveur place les yeux au-dessus
                let eye = y as f32 + crate::player::EYE_HEIGHT;
                if let Some(p) = std::sync::Arc::make_mut(&mut c.info.pdata)
                    .iter_mut()
                    .find(|p| p.name == name)
                {
                    p.pos = (x as f32, eye, z as f32);
                }
                // Regard facultatif : lacet (0 sud, 90 ouest, 180 nord, -90 est) et tangage
                let look = arg_num(c, l, 6).map(|yaw| {
                    let pitch = arg_num(c, l, 7).unwrap_or(0.0).clamp(-90.0, 90.0);
                    (yaw as f32, pitch as f32)
                });
                let look = look.filter(|(y, p)| y.is_finite() && p.is_finite());
                c.actions
                    .push(Action::PlayerTeleport(name, x as f32, eye, z as f32, look))
            }
            _ => return bad_call(c, "joueur:teleport(x, y, z[, lacet, tangage])"),
        },
        "save" => c.actions.push(Action::PlayerSave(name)),
        "particle" | "sound" | "title" | "actionbar" | "tip" | "cleartitle" | "armor" | "scale"
        | "sidebar" | "clearsidebar" | "bossbar" | "clearbossbar" | "skin" | "cape"
        | "resetskin" | "part" | "unpart" | "noparts" | "motion" | "hide" | "show" | "vanish"
        | "transfer" | "stopsound" | "immobile" | "swimpose" | "scoretag" | "time" => {
            let text: String = arg_str(c, l, 3)
                .unwrap_or_default()
                .chars()
                .filter(|ch| *ch == '\t' || *ch == '\u{1f}' || !ch.is_control())
                // (une particule porte aussi ses variables Molang)
                .take(if verb == "particle" { 4096 } else { 1024 })
                .collect();
            // (lu tout de suite par joueur:getScoreTag dans le même appel)
            if verb == "scoretag" {
                if let Some(p) = std::sync::Arc::make_mut(&mut c.info.pdata)
                    .iter_mut()
                    .find(|p| p.name == name)
                {
                    p.score_tag = crate::entity::clean_tag(&text, crate::entity::NAME_TAG_MAX);
                }
            }
            let numbers: Vec<f64> = (4..=8)
                .map_while(|i| arg_num(c, l, i))
                .filter(|n| n.is_finite())
                .collect();
            c.actions.push(Action::PlayerFx(name, verb, text, numbers))
        }
        "give" => match arg_str(c, l, 3) {
            Some(item) => {
                let count = arg_num(c, l, 4).unwrap_or(1.0).clamp(1.0, 2304.0) as u16;
                c.actions.push(Action::PlayerGive(name, item, count))
            }
            None => return bad_call(c, "joueur:give(objet, quantité)"),
        },
        "hand" => {
            let item = arg_str(c, l, 3).unwrap_or_default();
            let count = arg_num(c, l, 4).unwrap_or(1.0).clamp(0.0, 64.0) as u8;
            c.actions.push(Action::PlayerHand(name, item, count))
        }
        "cooldown" => match arg_str(c, l, 3) {
            Some(category) if !category.is_empty() && category.len() <= 64 => {
                let ticks = arg_num(c, l, 4).unwrap_or(0.0).clamp(0.0, 72_000.0) as i32;
                c.actions
                    .push(Action::PlayerCooldown(name, category, ticks))
            }
            _ => return bad_call(c, "joueur:startCooldown(catégorie, secondes)"),
        },
        _ => {}
    }
    0
}

/// Expulse un joueur (joueur:kick).
unsafe extern "C" fn l_kick(l: L) -> c_int {
    let c = ctx(l);
    match arg_str(c, l, 1) {
        Some(name) => {
            let reason = arg_str(c, l, 2).unwrap_or_else(|| "Expulsé du serveur.".to_string());
            c.actions.push(Action::Kick(name, reason));
            0
        }
        None => bad_call(c, "joueur:kick(raison)"),
    }
}

/// `server.spawnNpc(nom, x, y, z)`, `server.walkNpc(nom, vx, vz)`, `server.teleportNpc(nom, x, y, z)`,
/// `server.removeNpc(nom)`, `server.removeNpcs()`.
unsafe fn npc_order(l: L, verb: &str) -> c_int {
    let c = ctx(l);
    if c.actions.len() >= 4096 {
        return 0;
    }
    let name = arg_str(c, l, 1).map(|n| {
        n.chars()
            .filter(|c| !c.is_control())
            .take(32)
            .collect::<String>()
    });
    let n = |i| arg_num(c, l, i).map(|v| v as f32);
    let order = match (verb, name) {
        ("spawn", Some(name)) => match (n(2), n(3), n(4)) {
            (Some(x), Some(y), Some(z)) if !name.is_empty() => NpcOrder::Spawn(name, x, y, z),
            _ => return bad_call(c, "server.spawnNpc(nom, x, y, z)"),
        },
        ("walk", Some(name)) => match (n(2), n(3)) {
            (Some(vx), Some(vz)) => {
                NpcOrder::Walk(name, vx.clamp(-20.0, 20.0), vz.clamp(-20.0, 20.0))
            }
            _ => return bad_call(c, "server.walkNpc(nom, vx, vz)"),
        },
        ("teleport", Some(name)) => match (n(2), n(3), n(4)) {
            (Some(x), Some(y), Some(z)) => NpcOrder::Teleport(name, x, y, z),
            _ => return bad_call(c, "server.teleportNpc(nom, x, y, z)"),
        },
        ("look", Some(name)) => match (n(2), n(3)) {
            (Some(yaw), pitch) if yaw.is_finite() => NpcOrder::Look(
                name,
                yaw,
                pitch
                    .filter(|p| p.is_finite())
                    .unwrap_or(0.0)
                    .clamp(-90.0, 90.0),
            ),
            _ => return bad_call(c, "server.lookNpc(nom, direction, inclinaison)"),
        },
        ("remove", Some(name)) => NpcOrder::Remove(name),
        ("remove_all", _) => NpcOrder::RemoveAll,
        _ => return bad_call(c, "server.removeNpc(nom)"),
    };
    let action = Action::Npc(c.name.clone(), order);
    c.push_in_world(action);
    0
}

/// Fonctions des PNJ, toutes traitées par npc_order.
unsafe extern "C" fn l_npc_spawn(l: L) -> c_int {
    npc_order(l, "spawn")
}
unsafe extern "C" fn l_npc_look(l: L) -> c_int {
    npc_order(l, "look")
}
unsafe extern "C" fn l_npc_walk(l: L) -> c_int {
    npc_order(l, "walk")
}
unsafe extern "C" fn l_npc_teleport(l: L) -> c_int {
    npc_order(l, "teleport")
}
unsafe extern "C" fn l_npc_remove(l: L) -> c_int {
    npc_order(l, "remove")
}
unsafe extern "C" fn l_npc_remove_all(l: L) -> c_int {
    npc_order(l, "remove_all")
}

/// server.stop()
unsafe extern "C" fn l_stop(l: L) -> c_int {
    ctx(l).actions.push(Action::Stop);
    0
}

pub struct Plugin {
    pub name: String,
    /// Fiche du plugin (plugin.yml, ou fiche par défaut pour un simple script)
    pub manifest: Manifest,
    api: &'static Api,
    state: L,
    ctx: *mut Ctx,
    /// Compteur de mémoire d'un plugin protégé (nul pour un plugin de confiance)
    mem: *mut MemState,
    /// Dépassements de temps constatés ; au-delà de la limite, le plugin n'est plus appelé
    strikes: std::cell::Cell<u32>,
    /// Le plugin est en train de tourner (un événement de plugin ne le rappelle pas)
    busy: std::cell::Cell<bool>,
}

impl Plugin {
    /// Vrai si le plugin tourne dans le bac à sable.
    pub fn sandboxed(&self) -> bool {
        !self.mem.is_null()
    }

    /// Arme les limites pour l'appel qui suit.
    fn arm(&self, budget_ms: u64) {
        let deadline = if self.mem.is_null() {
            u64::MAX
        } else {
            now_ms() + budget_ms
        };
        DEADLINE_MS.with(|d| d.set(deadline));
        CURRENT_MEM.with(|m| m.set(self.mem));
        set_current(&self.name);
    }

    /// Fin d'un appel : plus de limite de temps ni de compte de mémoire.
    fn disarm(&self) {
        DEADLINE_MS.with(|d| d.set(u64::MAX));
        CURRENT_MEM.with(|m| m.set(std::ptr::null_mut()));
        set_current("");
    }

    /// Pose une valeur Rust sur la pile Lua.
    unsafe fn push(&self, v: &LVal) {
        let a = self.api;
        match v {
            LVal::Nil => (a.pushnil)(self.state),
            LVal::Bool(b) => (a.pushboolean)(self.state, *b as c_int),
            LVal::Int(i) => (a.pushinteger)(self.state, *i),
            LVal::Num(n) => (a.pushnumber)(self.state, *n),
            LVal::Player(name) => {
                // L'objet est fabriqué par le préambule Lua ; à défaut, on donne le pseudo
                let wrap = (*self.ctx).wrap;
                if wrap != 0 {
                    (a.rawgeti)(self.state, REGISTRY, wrap as i64);
                    (a.pushlstring)(self.state, name.as_ptr() as *const c_char, name.len());
                    if (a.pcallk)(self.state, 1, 1, 0, 0, std::ptr::null()) != 0 {
                        (a.settop)(self.state, -2);
                        (a.pushlstring)(self.state, name.as_ptr() as *const c_char, name.len());
                    }
                } else {
                    (a.pushlstring)(self.state, name.as_ptr() as *const c_char, name.len());
                }
            }
            LVal::Str(s) => {
                (a.pushlstring)(self.state, s.as_ptr() as *const c_char, s.len());
            }
            LVal::List(items) => {
                (a.createtable)(self.state, items.len() as c_int, 0);
                for (i, it) in items.iter().enumerate() {
                    self.push(it);
                    (a.rawseti)(self.state, -2, i as i64 + 1);
                }
            }
            LVal::Map(items) => {
                (a.createtable)(self.state, 0, items.len() as c_int);
                for (k, it) in items {
                    self.push(it);
                    let key = CString::new(*k).unwrap_or_default();
                    (a.setfield)(self.state, -2, key.as_ptr());
                }
            }
            LVal::Obj(items) => {
                (a.createtable)(self.state, 0, items.len() as c_int);
                for (k, it) in items {
                    self.push(it);
                    let key = CString::new(k.as_str()).unwrap_or_default();
                    (a.setfield)(self.state, -2, key.as_ptr());
                }
            }
        }
    }

    /// Message d'erreur en haut de la pile.
    unsafe fn error_text(&self) -> String {
        let mut len = 0usize;
        let p = (self.api.tolstring)(self.state, -1, &mut len);
        if p.is_null() {
            "erreur inconnue".to_string()
        } else {
            String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned()
        }
    }

    /// Appelle une fonction Lua référencée ; les erreurs sont journalisées.
    fn call(&self, func: c_int, args: &[LVal]) -> LVal {
        if self.strikes.get() >= MAX_STRIKES || self.busy.get() {
            return LVal::Nil; // plugin désactivé, ou déjà en train de tourner
        }
        // (appel imbriqué, depuis l'événement d'un autre plugin : ses limites reviennent après)
        let outer = (
            DEADLINE_MS.with(|d| d.get()),
            CURRENT_MEM.with(|m| m.get()),
            CURRENT.lock().map(|c| c.clone()).unwrap_or_default(),
        );
        self.busy.set(true);
        let res = self.call_inner(func, args);
        self.busy.set(false);
        if !outer.2.is_empty() {
            DEADLINE_MS.with(|d| d.set(outer.0));
            CURRENT_MEM.with(|m| m.set(outer.1));
            set_current(&outer.2);
        }
        res
    }

    fn call_inner(&self, func: c_int, args: &[LVal]) -> LVal {
        unsafe {
            let a = self.api;
            let base = (a.gettop)(self.state);
            // L'écouteur tourne dans sa propre coroutine (lancée par le préambule) : une
            // requête à une base de données peut alors le mettre en pause sans rien bloquer
            let run = (*self.ctx).run_ref;
            if run != 0 {
                (a.rawgeti)(self.state, REGISTRY, run as i64);
            }
            (a.rawgeti)(self.state, REGISTRY, func as i64);
            for v in args {
                self.push(v);
            }
            self.arm(CALL_BUDGET_MS);
            let status = (a.pcallk)(
                self.state,
                args.len() as c_int + (run != 0) as c_int,
                1,
                0,
                0,
                std::ptr::null(),
            );
            self.disarm();
            let res = if status != 0 {
                let text = self.error_text();
                error!("[{}] {}", self.name, text);
                if text.starts_with("basalt: limite de temps") {
                    self.strikes.set(self.strikes.get() + 1);
                    if self.strikes.get() >= MAX_STRIKES {
                        error!("[{}] plugin désactivé : il a dépassé son temps {} fois. Corrigez-le puis tapez « reload ».", self.name, MAX_STRIKES);
                    }
                }
                LVal::Nil
            } else {
                match (a.type_)(self.state, -1) {
                    T_BOOLEAN => LVal::Bool((a.toboolean)(self.state, -1) != 0),
                    T_STRING => LVal::Str(self.error_text()),
                    _ => LVal::Nil,
                }
            };
            (a.settop)(self.state, base);
            res
        }
    }

    /// Fonctions abonnées à cet événement.
    fn handlers(&self, event: &str) -> Vec<c_int> {
        unsafe { (*self.ctx).handlers.get(event).cloned().unwrap_or_default() }
    }
}

impl Drop for Plugin {
    /// Ferme l'état Lua (les finaliseurs du plugin tournent avec une limite de temps).
    fn drop(&mut self) {
        unsafe {
            self.arm(CALL_BUDGET_MS); // les finaliseurs du plugin sont limités eux aussi
            (self.api.close)(self.state);
            self.disarm();
            for mut db in std::mem::take(&mut (*self.ctx).dbs) {
                db.close();
            }
            drop(Box::from_raw(self.ctx));
            if !self.mem.is_null() {
                drop(Box::from_raw(self.mem));
            }
        }
    }
}

/// Plugin repéré sur le disque, avant chargement.
struct Found {
    manifest: Manifest,
    /// Dossier du plugin : plugin.yml, src/ et resources/
    dir: PathBuf,
    /// Fichier principal (dans src/)
    script: PathBuf,
    /// Dossier de ses données : plugin_data/<nom>/
    data: PathBuf,
}

pub struct PluginManager {
    api: Option<&'static Api>,
    dir: PathBuf,
    /// Dossier des données des plugins (`plugin_data/`)
    data_dir: PathBuf,
    pub plugins: Vec<Plugin>,
    /// Bac à sable actif pour tous les plugins sauf ceux de `trusted`
    sandbox: bool,
    trusted: Vec<String>,
    memory_limit: usize,
}

/// Dossier des données quand le serveur n'en donne pas (tests) : à côté du dossier des
/// plugins, `<dossier>-data`.
fn default_data_dir(plugins: &Path) -> PathBuf {
    let name = plugins
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "plugins".into());
    plugins.with_file_name(format!("{}-data", name))
}

/// Les fichiers qu'un plugin des versions précédentes gardait dans son propre dossier
/// (config.yml, *.data) passent dans plugin_data/<nom>/, une fois.
fn adopt_old_data(root: &Path, data: &Path) {
    if data.exists() {
        return;
    }
    let old: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|rd| rd.flatten().map(|e| e.path()).collect::<Vec<PathBuf>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            name == "config.yml" || name.ends_with(".data")
        })
        .collect();
    if old.is_empty() || std::fs::create_dir_all(data).is_err() {
        return;
    }
    for f in old {
        let target = data.join(f.file_name().unwrap());
        if std::fs::rename(&f, &target)
            .or_else(|_| std::fs::copy(&f, &target).map(|_| ()))
            .is_ok()
        {
            info!(
                "Données de plugin déplacées : {} -> {}",
                f.display(),
                target.display()
            );
        }
    }
}

/// Rend le gestionnaire joignable par `server.callEvent` le temps d'un appel aux plugins.
struct HostGuard(*const PluginManager);

impl HostGuard {
    fn enter(host: &PluginManager) -> HostGuard {
        HostGuard(HOST.with(|h| h.replace(host as *const PluginManager)))
    }
}

impl Drop for HostGuard {
    fn drop(&mut self) {
        HOST.with(|h| h.set(self.0));
    }
}

/// Événements de plugin imbriqués, au plus.
const MAX_EVENT_DEPTH: u32 = 8;

/// server._callevent(nom, priorité, état JSON) : appelle, chez les autres plugins, les
/// écouteurs de cet événement de plugin à cette priorité, et rend l'état qu'ils laissent.
unsafe extern "C" fn l_call_event(l: L) -> c_int {
    let c = ctx(l);
    let (Some(name), Some(prio)) = (arg_str(c, l, 1), arg_str(c, l, 2)) else {
        return bad_call(c, "server._callevent(nom, priorité, état)");
    };
    let state = String::from_utf8_lossy(arg_bytes(c, l, 3)).into_owned();
    let host = HOST.with(|h| h.get());
    let depth = EVENT_DEPTH.with(|d| d.get());
    let out = if host.is_null() || depth >= MAX_EVENT_DEPTH {
        state
    } else {
        EVENT_DEPTH.with(|d| d.set(depth + 1));
        let out = (*host).fire_at(&format!("{}#{}", name, prio), state);
        EVENT_DEPTH.with(|d| d.set(depth));
        out
    };
    push_bytes(c, l, out.as_bytes())
}

impl PluginManager {
    /// Cherche la bibliothèque Lua ; les plugins eux-mêmes sont chargés par load_all.
    pub fn new(dir: &Path) -> PluginManager {
        let api = match Api::load() {
            Ok(a) => Some(a),
            Err(e) => {
                warn!("Plugins désactivés : {}", e);
                None
            }
        };
        PluginManager {
            api,
            dir: dir.to_path_buf(),
            data_dir: default_data_dir(dir),
            plugins: Vec::new(),
            sandbox: true,
            trusted: Vec::new(),
            memory_limit: 64 * 1024 * 1024,
        }
    }

    /// Dossier des données des plugins (`plugin_data/` à côté de server.properties).
    pub fn set_data_dir(&mut self, dir: &Path) {
        self.data_dir = dir.to_path_buf();
    }

    /// Règle la protection : `sandbox` l'active, `trusted` nomme les plugins qui en sont
    /// dispensés, `memory_mb` plafonne la mémoire de chaque plugin protégé.
    pub fn set_sandbox(&mut self, sandbox: bool, trusted: &str, memory_mb: usize) {
        self.sandbox = sandbox;
        self.trusted = trusted
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.memory_limit = memory_mb.clamp(4, 4096) * 1024 * 1024;
    }

    /// Lua est-il installé ? Sans lui, le serveur tourne sans plugins.
    pub fn available(&self) -> bool {
        self.api.is_some()
    }

    /// Charge les plugins : `plugins/<nom>/plugin.yml` et `plugins/<nom>/src/<main>`.
    pub fn load_all(&mut self, info: &Info, constants: &[(&'static str, LVal)]) {
        let api = match self.api {
            Some(a) => a,
            None => return,
        };
        let _ = std::fs::create_dir_all(&self.dir);
        // 1. Inventaire : un plugin est un dossier avec plugin.yml, son code dans src/ et ses
        // fichiers par défaut dans resources/. Les formes d'avant sont refusées, avec la marche
        // à suivre.
        let mut found: Vec<Found> = Vec::new();
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&self.dir)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        const LAYOUT: &str = "attendu : plugins/<Nom>/plugin.yml, plugins/<Nom>/src/main.lua et, au besoin, plugins/<Nom>/resources/ (voir docs/PLUGINS.md)";
        for p in entries {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if p.is_file() {
                if p.extension().map(|x| x == "lua").unwrap_or(false) {
                    error!(
                        "Plugin {} non chargé : un plugin n'est plus un simple fichier .lua — {}",
                        stem, LAYOUT
                    );
                }
                continue;
            }
            if !p.is_dir() || stem.starts_with('.') {
                continue;
            }
            if !p.join("plugin.yml").is_file() {
                let has_code = p.join("main.lua").is_file() || p.join("src").is_dir();
                if has_code {
                    error!(
                        "Plugin {} non chargé : plugin.yml manquant — {}",
                        stem, LAYOUT
                    );
                }
                continue;
            }
            let source = match std::fs::read_to_string(p.join("plugin.yml")) {
                Ok(s) => s,
                Err(e) => {
                    error!("Plugin {} : plugin.yml illisible ({})", stem, e);
                    continue;
                }
            };
            let candidate = match Manifest::parse(&source) {
                Ok(m) => {
                    let script = p.join("src").join(&m.main);
                    if !script.is_file() {
                        if p.join(&m.main).is_file() {
                            error!("Plugin {} non chargé : le code doit être dans src/ (déplacez {} dans src/{}, et les modules avec lui) — {}", m.name, m.main, m.main, LAYOUT);
                        } else {
                            error!(
                                "Plugin {} : fichier principal « src/{} » introuvable",
                                m.name, m.main
                            );
                        }
                        continue;
                    }
                    let data = self.data_dir.join(&m.name);
                    Found {
                        manifest: m,
                        dir: p.clone(),
                        script,
                        data,
                    }
                }
                Err(e) => {
                    error!("Plugin {} : plugin.yml refusé — {}", stem, e);
                    continue;
                }
            };
            if !manifest::valid_name(&candidate.manifest.name) {
                error!(
                    "Plugin {} : nom invalide (lettres, chiffres, _ et - seulement)",
                    candidate.manifest.name
                );
                continue;
            }
            if found.iter().any(|f| {
                f.manifest
                    .name
                    .eq_ignore_ascii_case(&candidate.manifest.name)
            }) {
                error!(
                    "Plugin {} : un autre plugin porte déjà ce nom, celui de {} est ignoré",
                    candidate.manifest.name,
                    p.display()
                );
                continue;
            }
            found.push(candidate);
        }
        // 2. Ordre : chaque plugin après ceux dont il dépend
        let manifests: Vec<Manifest> = found.iter().map(|f| f.manifest.clone()).collect();
        let (order, rejected) = manifest::load_order(&manifests);
        for (i, why) in rejected {
            error!("Plugin {} non chargé : {}", manifests[i].name, why);
        }
        for i in order {
            let f = &found[i];
            let name = f.manifest.name.clone();
            // Une dépendance qui a échoué au chargement entraîne ceux qui en ont besoin
            if let Some(missing) = f
                .manifest
                .depend
                .iter()
                .find(|d| !self.plugins.iter().any(|p| p.name.eq_ignore_ascii_case(d)))
            {
                error!(
                    "Plugin {} non chargé : sa dépendance « {} » n'a pas pu être chargée",
                    name, missing
                );
                continue;
            }
            match self.load_one(api, f, info, constants) {
                Ok(p) => {
                    let label = if f.manifest.version == "0" {
                        name.clone()
                    } else {
                        format!("{} v{}", name, f.manifest.version)
                    };
                    if p.sandboxed() {
                        info!("Plugin chargé : {} (protégé)", label);
                    } else {
                        warn!("Plugin chargé : {} — SANS protection : il a les mêmes droits que le serveur", label);
                    }
                    let handled: Vec<String> =
                        unsafe { (*p.ctx).commands.iter().map(|c| c.0.clone()).collect() };
                    for c in &f.manifest.commands {
                        if !handled.contains(&c.name) {
                            warn!("[{}] la commande « {} » est annoncée dans plugin.yml mais le plugin ne la traite pas", name, c.name);
                        }
                    }
                    self.plugins.push(p);
                }
                Err(e) => error!("Plugin {} : {}", name, e),
            }
        }
        self.dispatch("enable", &[]);
    }

    /// Charge un plugin : état Lua neuf, préambule, puis son fichier principal.
    fn load_one(
        &self,
        api: &'static Api,
        found: &Found,
        info: &Info,
        constants: &[(&'static str, LVal)],
    ) -> Result<Plugin, String> {
        let name = found.manifest.name.as_str();
        let path: &Path = &found.script;
        unsafe {
            let protected = self.sandbox && !self.trusted.iter().any(|t| t == name);
            let mem = if protected {
                Box::into_raw(Box::new(MemState {
                    used: 0,
                    limit: self.memory_limit,
                }))
            } else {
                std::ptr::null_mut()
            };
            let state = if protected {
                (api.newstate_alloc)(limited_alloc, mem as *mut c_void)
            } else {
                (api.newstate)()
            };
            if state.is_null() {
                if !mem.is_null() {
                    drop(Box::from_raw(mem));
                }
                return Err("mémoire insuffisante".into());
            }
            (api.openlibs)(state);
            let ctx = Box::into_raw(Box::new(Ctx {
                api,
                name: name.to_string(),
                handlers: HashMap::new(),
                commands: Vec::new(),
                timers: Vec::new(),
                actions: Vec::new(),
                tick: 0,
                info: info.clone(),
                target: String::new(),
                dbs: Vec::new(),
                db_done: Default::default(),
                db_waiting: 0,
                db_ticket: 0,
                run_ref: 0,
                poll_ref: 0,
                adopt_ref: 0,
                code_perms: Vec::new(),
                cmd_stamp: 0,
                protected: true,
                src: String::new(),
                memory: self.memory_limit,
                async_out: Default::default(),
                async_next: 0,
                async_running: 0,
                http_running: Default::default(),
                wrap: 0,
                declared: found.manifest.commands.clone(),
            }));
            let plugin = Plugin {
                name: name.to_string(),
                manifest: found.manifest.clone(),
                api,
                state,
                ctx,
                mem,
                strikes: std::cell::Cell::new(0),
                busy: std::cell::Cell::new(false),
            };

            (api.createtable)(state, 0, 24);
            let funcs: [(&str, CFn); 57] = [
                ("_tileinit\0", l_tileinit),
                ("_inv\0", l_inv),
                ("_invset\0", l_invset),
                ("_tile\0", l_tile),
                ("_tiles\0", l_tiles),
                ("_tileset\0", l_tileset),
                ("_game\0", l_game),
                ("_gameset\0", l_gameset),
                ("millis\0", l_millis),
                ("spawnNpc\0", l_npc_spawn),
                ("walkNpc\0", l_npc_walk),
                ("teleportNpc\0", l_npc_teleport),
                ("lookNpc\0", l_npc_look),
                ("removeNpc\0", l_npc_remove),
                ("removeNpcs\0", l_npc_remove_all),
                ("_block\0", l_block),
                ("_blocks\0", l_blocks),
                ("_setblocks\0", l_setblocks),
                ("blockState\0", l_block_state),
                ("blockName\0", l_block_name),
                ("_wrap\0", l_set_wrap),
                ("_pget\0", l_pget),
                ("_mobs\0", l_mobs),
                ("_ground\0", l_ground),
                ("_sqlopen\0", l_sql_open),
                ("_mysqlopen\0", l_mysql_open),
                ("_mongoopen\0", l_mongo_open),
                ("_dbsubmit\0", l_db_submit),
                ("_dbtake\0", l_db_take),
                ("_hooks\0", l_hooks),
                ("_cmddecl\0", l_command_decl),
                ("_sqlrun\0", l_sql_run),
                ("_sqlclose\0", l_sql_close),
                ("_pset\0", l_pset),
                ("_pdo\0", l_pdo),
                ("_modify\0", l_modify),
                ("log\0", l_log),
                ("warn\0", l_warn),
                ("on\0", l_on),
                ("command\0", l_command),
                ("_after\0", l_after),
                ("_async\0", l_async),
                ("_asynctake\0", l_async_take),
                ("_asyncsize\0", l_async_size),
                ("_http\0", l_http),
                ("_jsondecode\0", l_json_decode),
                ("_callevent\0", l_call_event),
                ("_bans\0", l_bans),
                ("_groups\0", l_groups),
                ("_every\0", l_every),
                ("setMotd\0", l_set_motd),
                ("getMotd\0", l_motd),
                ("_players\0", l_players),
                ("_worlds\0", l_worlds),
                ("_useworld\0", l_use_world),
                ("_kick\0", l_kick),
                ("stop\0", l_stop),
            ];
            for (fname, f) in funcs.iter() {
                (api.pushlightuserdata)(state, ctx as *mut c_void);
                (api.pushcclosure)(state, *f, 1);
                (api.setfield)(state, -2, fname.as_ptr() as *const c_char);
            }
            for (k, v) in constants {
                plugin.push(v);
                let key = CString::new(*k).unwrap_or_default();
                (api.setfield)(state, -2, key.as_ptr());
            }
            // server.plugin : la fiche du plugin, telle que lue dans plugin.yml
            let m = &found.manifest;
            plugin.push(&LVal::Map(vec![
                ("name", LVal::Str(m.name.clone())),
                ("version", LVal::Str(m.version.clone())),
                ("description", LVal::Str(m.description.clone())),
                ("website", LVal::Str(m.website.clone())),
                (
                    "authors",
                    LVal::List(m.authors.iter().map(|a| LVal::Str(a.clone())).collect()),
                ),
                (
                    "depend",
                    LVal::List(m.depend.iter().map(|a| LVal::Str(a.clone())).collect()),
                ),
                (
                    "commands",
                    LVal::List(
                        m.commands
                            .iter()
                            .map(|c| LVal::Str(c.name.clone()))
                            .collect(),
                    ),
                ),
            ]));
            (api.setfield)(state, -2, "plugin\0".as_ptr() as *const c_char);
            (api.setglobal)(state, "server\0".as_ptr() as *const c_char);

            {
                // Dossiers du plugin : son code (src/), ses fichiers par défaut (resources/) et
                // ses données (plugin_data/<nom>/, le seul où il peut écrire)
                adopt_old_data(&found.dir, &found.data);
                let _ = std::fs::create_dir_all(&found.data);
                let slash = |p: &Path| {
                    let mut t = p.to_string_lossy().replace('\\', "/");
                    if !t.ends_with('/') {
                        t.push('/');
                    }
                    t
                };
                for (path, global) in [
                    (found.dir.join("src"), "__basalt_src\0"),
                    (found.dir.join("resources"), "__basalt_res\0"),
                    (found.data.clone(), "__basalt_data\0"),
                ] {
                    let text = slash(&path);
                    (api.pushlstring)(state, text.as_ptr() as *const c_char, text.len());
                    (api.setglobal)(state, global.as_ptr() as *const c_char);
                }
                (*plugin.ctx).protected = protected;
                (*plugin.ctx).src = slash(&found.dir.join("src"));
                (api.pushboolean)(state, protected as c_int);
                (api.setglobal)(state, "__basalt_protected\0".as_ptr() as *const c_char);
                plugin.arm(LOAD_BUDGET_MS);
                let failed = (api.loadbufferx)(
                    state,
                    sandbox().as_ptr() as *const c_char,
                    sandbox().len(),
                    "=preambule\0".as_ptr() as *const c_char,
                    "t\0".as_ptr() as *const c_char,
                ) != 0
                    || (api.pcallk)(state, 0, 0, 0, 0, std::ptr::null()) != 0;
                plugin.disarm();
                if failed {
                    return Err(format!("préambule : {}", plugin.error_text()));
                }
            }
            if protected {
                // 8 = contrôle toutes les N instructions
                (api.sethook)(state, Some(watchdog), 8, 10_000);
            }
            let cpath =
                CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "chemin invalide")?;
            // Mode « t » : du texte Lua seulement, jamais de code compilé
            let mode = if protected {
                "t\0".as_ptr() as *const c_char
            } else {
                std::ptr::null()
            };
            if (api.loadfilex)(state, cpath.as_ptr(), mode) != 0 {
                return Err(plugin.error_text());
            }
            plugin.arm(LOAD_BUDGET_MS);
            let mut status = (api.pcallk)(state, 0, 1, 0, 0, std::ptr::null());
            // Ce que le fichier rend (une classe héritée de PluginBase, à la façon de
            // PocketMine) est confié au préambule, qui en fait l'objet du plugin
            let adopt = (*plugin.ctx).adopt_ref;
            if status == 0 && adopt != 0 {
                (api.rawgeti)(state, REGISTRY, adopt as i64);
                (api.pushvalue)(state, -2);
                status = (api.pcallk)(state, 1, 0, 0, 0, std::ptr::null());
            }
            plugin.disarm();
            if status != 0 {
                return Err(plugin.error_text());
            }
            (api.settop)(state, 0);
            Ok(plugin)
        }
    }

    /// Événement disable, puis fermeture de tous les plugins.
    pub fn unload_all(&mut self) {
        self.dispatch("disable", &[]);
        self.plugins.clear();
    }

    /// Oublie la vue du monde à la fin d'un appel : le serveur peut alors modifier ses blocs
    /// sans les recopier.
    pub fn clear_world(&mut self) {
        for p in &self.plugins {
            unsafe {
                (*p.ctx).info.world = None;
                (*p.ctx).info.others.clear();
            }
        }
    }

    /// Donne aux plugins l'état du serveur (joueurs, monde) pour les prochains appels.
    pub fn set_info(&mut self, info: &Info, tick: u64) {
        for p in &self.plugins {
            unsafe {
                (*p.ctx).info = info.clone();
                (*p.ctx).tick = tick;
            }
        }
    }

    /// Appelle tous les gestionnaires d'un événement et renvoie leurs résultats.
    pub fn dispatch(&mut self, event: &str, args: &[LVal]) -> Vec<LVal> {
        let _host = HostGuard::enter(self);
        let mut out = Vec::new();
        for p in &self.plugins {
            for f in p.handlers(event) {
                out.push(p.call(f, args));
            }
        }
        out
    }

    /// Événement à la manière de PocketMine : chaque écouteur, par ordre de priorité puis de
    /// chargement des plugins, reçoit l'état laissé par le précédent (JSON) et renvoie l'état
    /// modifié. Renvoie l'état final, ou None si personne n'écoute.
    pub fn fire(&mut self, event: &str, state: &str) -> Option<String> {
        let _host = HostGuard::enter(self);
        let mut current = state.to_string();
        let mut heard = false;
        for prio in PRIORITIES {
            let key = format!("{}#{}", event, prio);
            for p in &self.plugins {
                for f in p.handlers(&key) {
                    heard = true;
                    let arg = match crate::json::parse(&current) {
                        Ok(v) => LVal::from_json(&v),
                        Err(_) => return Some(current),
                    };
                    // L'écouteur renvoie le nouvel état ; nil (MONITOR, erreur) le laisse tel quel
                    if let LVal::Str(next) = p.call(f, &[arg]) {
                        if next.len() <= 1 << 20 && crate::json::parse(&next).is_ok() {
                            current = next;
                        }
                    }
                }
            }
        }
        if heard {
            Some(current)
        } else {
            None
        }
    }

    /// Un événement de plugin, à une priorité : chaque écouteur des plugins qui ne tournent pas
    /// déjà reçoit l'état laissé par le précédent. Rend l'état final.
    fn fire_at(&self, key: &str, state: String) -> String {
        let mut current = state;
        for p in &self.plugins {
            if p.busy.get() {
                continue;
            }
            for f in p.handlers(key) {
                let arg = match crate::json::parse(&current) {
                    Ok(v) => LVal::from_json(&v),
                    Err(_) => return current,
                };
                if let LVal::Str(next) = p.call(f, &[arg]) {
                    if next.len() <= 1 << 20 && crate::json::parse(&next).is_ok() {
                        current = next;
                    }
                }
            }
        }
        current
    }

    /// Événements écoutés (sans la priorité), pour ne pas déranger les plugins pour rien.
    pub fn listening(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in &self.plugins {
            for k in unsafe { (*p.ctx).handlers.keys() } {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
        out
    }

    /// Exécute les minuteries arrivées à échéance.
    pub fn run_timers(&mut self, tick: u64) {
        let _host = HostGuard::enter(self);
        for p in &self.plugins {
            // Les réponses des bases de données arrivées depuis le dernier tick : leurs
            // coroutines reprennent
            let (waiting, poll) = unsafe { ((*p.ctx).db_waiting, (*p.ctx).poll_ref) };
            if waiting > 0 && poll != 0 {
                p.call(poll, &[]);
            }
            // Les tâches planifiées pendant ce passage comptent à partir de ce tick
            unsafe { (*p.ctx).tick = tick };
            let timers = unsafe { std::mem::take(&mut (*p.ctx).timers) };
            let mut keep = Vec::new();
            for t in timers {
                if t.at > tick {
                    keep.push(t);
                    continue;
                }
                p.call(t.func, &[]);
                if t.every > 0 {
                    keep.push(Timer {
                        at: tick + t.every,
                        every: t.every,
                        func: t.func,
                    });
                } else {
                    unsafe { (p.api.unref)(p.state, REGISTRY, t.func) };
                }
            }
            unsafe { (*p.ctx).timers.extend(keep) };
        }
    }

    /// Commandes déclarées par les plugins : (nom, description, plugin).
    pub fn commands(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for (n, d, _) in unsafe { (*p.ctx).commands.iter() } {
                out.push((n.clone(), d.clone(), p.name.clone()));
            }
        }
        out
    }

    /// Exécute une commande de plugin ; renvoie `false` si elle n'existe pas.
    /// Lance une commande de plugin. `sender` est le joueur qui l'a tapée, ou `None` pour la
    /// console ; la fonction du plugin reçoit `(arguments, joueur ou nil)`.
    pub fn run_command(&mut self, name: &str, args: &[&str]) -> bool {
        self.run_command_as(name, args, None)
    }

    /// Lance la commande d'un plugin ; `sender` est le joueur, ou None pour la console.
    pub fn run_command_as(&mut self, name: &str, args: &[&str], sender: Option<&str>) -> bool {
        let _host = HostGuard::enter(self);
        for p in &self.plugins {
            let found = unsafe { (*p.ctx).commands.iter().find(|c| c.0 == name).map(|c| c.2) };
            if let Some(f) = found {
                let list = LVal::List(args.iter().map(|a| LVal::Str(a.to_string())).collect());
                let who = sender
                    .map(|s| LVal::Player(s.to_string()))
                    .unwrap_or(LVal::Nil);
                p.call(f, &[list, who]);
                return true;
            }
        }
        false
    }

    /// Permissions déclarées par les plugins chargés : celles de leur plugin.yml, puis celles
    /// que leur code annonce avec ses commandes.
    pub fn permissions(&self) -> Vec<(String, PermDefault)> {
        let mut out: Vec<(String, PermDefault)> = Vec::new();
        for p in &self.plugins {
            for d in &p.manifest.permissions {
                if !out.iter().any(|(n, _)| *n == d.name) {
                    out.push((d.name.clone(), d.default));
                }
            }
        }
        for p in &self.plugins {
            for (name, default) in unsafe { (*p.ctx).code_perms.iter() } {
                if !out.iter().any(|(n, _)| n == name) {
                    out.push((name.clone(), *default));
                }
            }
        }
        out
    }

    /// Change chaque fois qu'un plugin inscrit une commande ou en refait la fiche.
    pub fn commands_stamp(&self) -> u64 {
        self.plugins
            .iter()
            .map(|p| unsafe { (*p.ctx).cmd_stamp })
            .sum()
    }

    /// Fiches des commandes des plugins : celles des plugin.yml et celles écrites dans le code.
    pub fn command_decls(&self) -> Vec<CommandDecl> {
        self.plugins
            .iter()
            .flat_map(|p| unsafe { (*p.ctx).declared.iter().cloned() })
            .collect()
    }

    /// Permission exigée par une commande de plugin.
    pub fn command_permission(&self, command: &str) -> Option<String> {
        self.command_decls()
            .into_iter()
            .find(|c| c.name == command)
            .and_then(|c| c.permission)
    }

    /// Récupère les actions demandées par les plugins depuis le dernier appel.
    pub fn take_actions(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        for p in &self.plugins {
            out.append(unsafe { &mut (*p.ctx).actions });
        }
        out
    }
}
