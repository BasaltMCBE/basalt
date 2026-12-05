//! Tâches asynchrones des plugins, comme les AsyncTask de PocketMine.
//!
//! Un plugin soumet une tâche avec `server.getAsyncPool():submitTask(tache)`. Sa méthode
//! `onRun` tourne sur un fil du groupe de travail, dans un Lua neuf qui ne voit que le fichier
//! de la tâche (et les fichiers que celui-ci charge avec `require`), les champs de la tâche et
//! la bibliothèque standard : ni `server`, ni joueurs, ni monde. Le résultat (`setResult`) et
//! les nouvelles (`publishProgress`) reviennent au plugin, qui les reçoit sur son propre fil
//! (`onCompletion`, `onProgressUpdate`).
//!
//! Le Lua de la tâche est limité en mémoire comme son plugin, et en temps (cinq minutes) :
//! une boucle sans fin ne bloque pas un fil pour toujours.

use std::collections::VecDeque;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use super::lua::{self, Api, MemState, L, REGISTRY};

/// Code exécuté sur le fil de travail : il charge la classe de la tâche et appelle onRun.
const WORKER: &str = include_str!("worker.lua");
/// Temps accordé à une tâche (millisecondes).
const TASK_BUDGET_MS: u64 = 5 * 60 * 1000;
/// Messages en attente par plugin, au plus : au-delà, les nouvelles (progression) sont
/// perdues, jamais les fins de tâche.
const MAX_WAITING: usize = 4096;

/// Ce qu'une tâche renvoie au plugin : `p` une nouvelle (publishProgress), `d` la fin (le
/// texte est le résultat écrit en Lua, vide s'il n'y en a pas), `e` une erreur.
pub(crate) struct Done {
    pub(crate) id: u64,
    pub(crate) kind: u8,
    pub(crate) text: String,
}

pub(crate) type Outbox = Arc<Mutex<VecDeque<Done>>>;

/// Une tâche à exécuter.
pub(crate) struct Job {
    pub(crate) plugin: String,
    /// Dossier src/ du plugin, terminé par « / »
    pub(crate) src: String,
    pub(crate) protected: bool,
    pub(crate) memory: usize,
    /// Nom du fichier de la tâche, tel que donné à require (« taches.calcul »)
    pub(crate) module: String,
    /// Champs de la tâche, écrits en Lua
    pub(crate) data: String,
    pub(crate) id: u64,
    pub(crate) out: Outbox,
}

/// Nombre de fils du groupe de travail : la moitié des cœurs, de 1 à 4.
pub fn workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get() / 2)
        .unwrap_or(1)
        .clamp(1, 4)
}

/// Envoie la tâche au groupe de travail, lancé au premier appel.
pub(crate) fn submit(job: Job) -> bool {
    static POOL: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..workers() {
            let rx = rx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("basalt-async-{i}"))
                .spawn(move || work(rx));
        }
        Mutex::new(tx)
    });
    pool.lock().map(|tx| tx.send(job).is_ok()).unwrap_or(false)
}

fn work(rx: Arc<Mutex<Receiver<Job>>>) {
    loop {
        let job = match rx.lock() {
            Ok(r) => match r.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
            Err(_) => return,
        };
        let (kind, text) = unsafe { run(&job) };
        if let Ok(mut q) = job.out.lock() {
            q.push_back(Done {
                id: job.id,
                kind,
                text,
            });
        };
    }
}

/// Ce que voit la fonction `__emit` d'un état de travail.
struct Ctx {
    api: &'static Api,
    id: u64,
    out: Outbox,
}

unsafe fn error_text(api: &Api, l: L) -> String {
    let mut len = 0usize;
    let p = (api.tolstring)(l, -1, &mut len);
    if p.is_null() {
        return "erreur inconnue".into();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned()
}

/// __emit(texte) : une nouvelle de la tâche (publishProgress), déjà écrite en Lua. Rend
/// faux si la file du plugin est pleine.
unsafe extern "C" fn w_emit(l: L) -> c_int {
    let api = Api::shared().unwrap_or_else(|| unreachable!());
    let c = &*((api.touserdata)(l, REGISTRY - 1) as *const Ctx);
    let mut len = 0usize;
    let p = (c.api.tolstring)(l, 1, &mut len);
    let text = if p.is_null() {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned()
    };
    let sent = match c.out.lock() {
        Ok(mut q) if q.len() < MAX_WAITING => {
            q.push_back(Done {
                id: c.id,
                kind: b'p',
                text,
            });
            true
        }
        _ => false,
    };
    (c.api.pushboolean)(l, sent as c_int);
    1
}

/// Exécute la tâche dans un Lua neuf : (`d`, résultat) ou (`e`, erreur).
unsafe fn run(job: &Job) -> (u8, String) {
    let Some(api) = Api::shared() else {
        return (b'e', "bibliothèque Lua 5.4 introuvable".into());
    };
    let mem = Box::into_raw(Box::new(MemState {
        used: 0,
        limit: if job.protected {
            job.memory
        } else {
            usize::MAX / 4
        },
    }));
    let l = (api.newstate_alloc)(lua::limited_alloc, mem as *mut c_void);
    if l.is_null() {
        drop(Box::from_raw(mem));
        return (b'e', "mémoire insuffisante".into());
    }
    (api.openlibs)(l);
    let ctx = Box::into_raw(Box::new(Ctx {
        api,
        id: job.id,
        out: job.out.clone(),
    }));
    (api.pushlightuserdata)(l, ctx as *mut c_void);
    (api.pushcclosure)(l, w_emit, 1);
    (api.setglobal)(l, c"__emit".as_ptr());
    for (value, global) in [
        (&job.src, c"__src"),
        (&job.module, c"__module"),
        (&job.data, c"__data"),
        (&job.plugin, c"__plugin"),
    ] {
        (api.pushlstring)(l, value.as_ptr() as *const c_char, value.len());
        (api.setglobal)(l, global.as_ptr());
    }
    (api.pushboolean)(l, job.protected as c_int);
    (api.setglobal)(l, c"__protected".as_ptr());
    (api.sethook)(l, Some(lua::watchdog), 8, 10_000);
    lua::DEADLINE_MS.with(|d| d.set(lua::now_ms() + TASK_BUDGET_MS));
    lua::CURRENT_MEM.with(|m| {
        m.set(if job.protected {
            mem
        } else {
            std::ptr::null_mut()
        })
    });
    let name = CString::new(format!("=asynctask {}", job.module)).unwrap_or_default();
    let failed = (api.loadbufferx)(
        l,
        WORKER.as_ptr() as *const c_char,
        WORKER.len(),
        name.as_ptr(),
        c"t".as_ptr(),
    ) != 0
        || (api.pcallk)(l, 0, 1, 0, 0, std::ptr::null()) != 0;
    let result = if failed {
        (b'e', error_text(api, l))
    } else {
        let mut len = 0usize;
        let p = (api.tolstring)(l, -1, &mut len);
        let text = if p.is_null() {
            String::new()
        } else {
            String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned()
        };
        (b'd', text)
    };
    lua::DEADLINE_MS.with(|d| d.set(u64::MAX));
    lua::CURRENT_MEM.with(|m| m.set(std::ptr::null_mut()));
    (api.close)(l);
    drop(Box::from_raw(ctx));
    drop(Box::from_raw(mem));
    result
}
