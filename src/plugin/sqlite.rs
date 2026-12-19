//! Bases SQLite des plugins (`server.database.sqlite`).
//!
//! Comme Lua, la bibliothèque SQLite est chargée à l'exécution (libsqlite3.so, sqlite3.dll) :
//! Basalt ne l'embarque pas. Elle est déjà présente sur macOS, sur Windows 10 et 11
//! (winsqlite3.dll) et sur la plupart des Linux ; sinon, `apt install libsqlite3-0`.
//!
//! Chaque appel envoie une seule instruction, avec ses valeurs à part (`?`), et rend toutes
//! ses lignes d'un coup dans un texte compact que le préambule Lua déplie.

use super::lua::dl;
use std::os::raw::{c_char, c_int, c_void};
use std::sync::OnceLock;

type Db = *mut c_void;
type Stmt = *mut c_void;

struct Lib {
    open_v2: unsafe extern "C" fn(*const c_char, *mut Db, c_int, *const c_char) -> c_int,
    close: unsafe extern "C" fn(Db) -> c_int,
    prepare_v2:
        unsafe extern "C" fn(Db, *const c_char, c_int, *mut Stmt, *mut *const c_char) -> c_int,
    bind_null: unsafe extern "C" fn(Stmt, c_int) -> c_int,
    bind_int64: unsafe extern "C" fn(Stmt, c_int, i64) -> c_int,
    bind_double: unsafe extern "C" fn(Stmt, c_int, f64) -> c_int,
    bind_text: unsafe extern "C" fn(Stmt, c_int, *const c_char, c_int, isize) -> c_int,
    bind_parameter_count: unsafe extern "C" fn(Stmt) -> c_int,
    step: unsafe extern "C" fn(Stmt) -> c_int,
    column_count: unsafe extern "C" fn(Stmt) -> c_int,
    column_name: unsafe extern "C" fn(Stmt, c_int) -> *const c_char,
    column_type: unsafe extern "C" fn(Stmt, c_int) -> c_int,
    column_int64: unsafe extern "C" fn(Stmt, c_int) -> i64,
    column_double: unsafe extern "C" fn(Stmt, c_int) -> f64,
    column_blob: unsafe extern "C" fn(Stmt, c_int) -> *const c_void,
    column_bytes: unsafe extern "C" fn(Stmt, c_int) -> c_int,
    finalize: unsafe extern "C" fn(Stmt) -> c_int,
    errmsg: unsafe extern "C" fn(Db) -> *const c_char,
    changes: unsafe extern "C" fn(Db) -> c_int,
    last_insert_rowid: unsafe extern "C" fn(Db) -> i64,
    busy_timeout: unsafe extern "C" fn(Db, c_int) -> c_int,
    limit: unsafe extern "C" fn(Db, c_int, c_int) -> c_int,
}

// (des adresses de fonctions d'une bibliothèque qui reste chargée : partageables entre fils)
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

#[cfg(unix)]
const NAMES: &[&str] = &[
    "libsqlite3.so.0\0",
    "libsqlite3.so\0",
    "libsqlite3.dylib\0",
    "/usr/lib/libsqlite3.dylib\0",
    "libsqlite3.0.dylib\0",
];
#[cfg(windows)]
const NAMES: &[&str] = &["sqlite3.dll\0", "winsqlite3.dll\0"];

/// Lignes rendues par une requête, et poids de la réponse, au plus.
const MAX_ROWS: usize = 10_000;
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// Taille d'une base, au plus, en pages de 4 Ko (256 Mo).
const MAX_PAGES: u32 = 65_536;
/// Bases ouvertes à la fois par un plugin.
pub const MAX_OPEN: usize = 4;

fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let handle = NAMES.iter().map(|n| dl::open(n)).find(|h| !h.is_null())?;
        macro_rules! f {
            ($name:literal) => {{
                let p = dl::sym(handle, concat!($name, "\0"));
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut std::ffi::c_void, _>(p)
            }};
        }
        Some(Lib {
            open_v2: f!("sqlite3_open_v2"),
            close: f!("sqlite3_close"),
            prepare_v2: f!("sqlite3_prepare_v2"),
            bind_null: f!("sqlite3_bind_null"),
            bind_int64: f!("sqlite3_bind_int64"),
            bind_double: f!("sqlite3_bind_double"),
            bind_text: f!("sqlite3_bind_text"),
            bind_parameter_count: f!("sqlite3_bind_parameter_count"),
            step: f!("sqlite3_step"),
            column_count: f!("sqlite3_column_count"),
            column_name: f!("sqlite3_column_name"),
            column_type: f!("sqlite3_column_type"),
            column_int64: f!("sqlite3_column_int64"),
            column_double: f!("sqlite3_column_double"),
            column_blob: f!("sqlite3_column_blob"),
            column_bytes: f!("sqlite3_column_bytes"),
            finalize: f!("sqlite3_finalize"),
            errmsg: f!("sqlite3_errmsg"),
            changes: f!("sqlite3_changes"),
            last_insert_rowid: f!("sqlite3_last_insert_rowid"),
            busy_timeout: f!("sqlite3_busy_timeout"),
            limit: f!("sqlite3_limit"),
        })
    })
    .as_ref()
}

/// La bibliothèque SQLite est-elle présente sur cette machine ?
pub fn available() -> bool {
    lib().is_some()
}

const MISSING: &str = "SQLite est introuvable sur cette machine (Linux : apt install libsqlite3-0 ; Windows : posez sqlite3.dll à côté de basalt.exe)";

unsafe fn message(lib: &Lib, db: Db) -> String {
    let p = (lib.errmsg)(db);
    if p.is_null() {
        return "erreur SQLite".into();
    }
    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
}

/// Ouvre (ou crée) la base de ce fichier. Rend une poignée, à fermer avec `close`.
pub fn open(path: &str) -> Result<usize, String> {
    let lib = lib().ok_or(MISSING)?;
    let file = std::ffi::CString::new(path).map_err(|_| "nom de base invalide".to_string())?;
    unsafe {
        let mut db: Db = std::ptr::null_mut();
        // (lecture et écriture, création, accès protégé entre fils)
        let code = (lib.open_v2)(
            file.as_ptr(),
            &mut db,
            0x2 | 0x4 | 0x10000,
            std::ptr::null(),
        );
        if code != 0 {
            let why = if db.is_null() {
                "mémoire insuffisante".to_string()
            } else {
                message(lib, db)
            };
            if !db.is_null() {
                (lib.close)(db);
            }
            return Err(format!("base impossible à ouvrir : {why}"));
        }
        (lib.busy_timeout)(db, 2000);
        // Une base de plugin reste dans son fichier : pas d'autre base attachée
        (lib.limit)(db, 7, 0);
        let handle = db as usize;
        let _ = run(
            handle,
            format!("PRAGMA max_page_count = {MAX_PAGES}").as_bytes(),
            &[],
            true,
        );
        // Les plugins écrivent depuis leur fil, que le serveur n'attend que 150 ms pour un
        // événement annulable. En journal par défaut, chaque écriture attend que le disque ait
        // tout écrit (plusieurs ms, des dizaines sur un disque partagé) : quelques écritures
        // dans un même événement suffisaient à dépasser le délai. Journal WAL et `synchronous
        // = NORMAL` : l'écriture ne bloque plus sur le disque ; une coupure de courant peut
        // perdre les dernières écritures, jamais abîmer la base. Un plugin peut revenir au
        // réglage d'origine (`PRAGMA synchronous = FULL`).
        let _ = run(handle, b"PRAGMA journal_mode = WAL", &[], true);
        let _ = run(handle, b"PRAGMA synchronous = NORMAL", &[], true);
        Ok(handle)
    }
}

pub fn close(handle: usize) {
    if let (Some(lib), true) = (lib(), handle != 0) {
        unsafe {
            (lib.close)(handle as Db);
        }
    }
}

/// Premier mot de l'instruction, en minuscules, commentaires de tête passés.
fn first_word(sql: &[u8]) -> String {
    let mut i = 0;
    loop {
        while i < sql.len() && (sql[i].is_ascii_whitespace() || sql[i] == b';') {
            i += 1;
        }
        if sql[i..].starts_with(b"--") {
            while i < sql.len() && sql[i] != b'\n' {
                i += 1;
            }
        } else if sql[i..].starts_with(b"/*") {
            i += 2;
            while i < sql.len() && !sql[i..].starts_with(b"*/") {
                i += 1;
            }
            i = (i + 2).min(sql.len());
        } else {
            break;
        }
    }
    sql[i..]
        .iter()
        .take_while(|b| b.is_ascii_alphabetic())
        .map(|b| b.to_ascii_lowercase() as char)
        .collect()
}

/// Exécute une instruction et rend sa réponse : `R`, lignes changées et dernier identifiant
/// inséré (i64), nombre de colonnes (u32) et leurs noms, nombre de lignes (u32), puis chaque
/// valeur — `n` (rien), `i` + i64, `d` + f64, `s` + longueur u32 + octets. Tout est petit-boutiste.
///
/// `params` porte les valeurs des `?`, écrites de la même façon.
pub fn run(handle: usize, sql: &[u8], params: &[u8], internal: bool) -> Result<Vec<u8>, String> {
    let lib = lib().ok_or(MISSING)?;
    if handle == 0 {
        return Err("cette base est fermée".into());
    }
    if sql.len() > 1024 * 1024 {
        return Err("instruction trop longue".into());
    }
    if !internal {
        let lower = String::from_utf8_lossy(sql).to_ascii_lowercase();
        // (VACUUM INTO écrirait un fichier n'importe où ; la limite de taille est celle du serveur)
        if first_word(sql) == "vacuum" && lower.contains("into") {
            return Err("VACUUM INTO n'est pas permis".into());
        }
        if lower.contains("max_page_count") {
            return Err("la taille maximale de la base est fixée par le serveur".into());
        }
    }
    let db = handle as Db;
    unsafe {
        let mut stmt: Stmt = std::ptr::null_mut();
        let mut tail: *const c_char = std::ptr::null();
        if (lib.prepare_v2)(
            db,
            sql.as_ptr() as *const c_char,
            sql.len() as c_int,
            &mut stmt,
            &mut tail,
        ) != 0
        {
            return Err(message(lib, db));
        }
        if stmt.is_null() {
            return Err("instruction vide".into());
        }
        let done = |stmt: Stmt, why: String| {
            (lib.finalize)(stmt);
            Err(why)
        };
        // Une seule instruction par appel : ce qui suit serait ignoré sans le dire
        if !tail.is_null() {
            let used = tail as usize - sql.as_ptr() as usize;
            if !first_word(&sql[used.min(sql.len())..]).is_empty() {
                return done(stmt, "une seule instruction par appel (utilisez db:transaction pour en grouper plusieurs)".into());
            }
        }
        // Les valeurs des « ? »
        let wanted = (lib.bind_parameter_count)(stmt);
        let (mut at, mut rank) = (0usize, 0);
        while at < params.len() {
            rank += 1;
            let kind = params[at];
            at += 1;
            let code = match kind {
                b'n' => (lib.bind_null)(stmt, rank),
                b'i' if at + 8 <= params.len() => {
                    at += 8;
                    (lib.bind_int64)(
                        stmt,
                        rank,
                        i64::from_le_bytes(params[at - 8..at].try_into().unwrap()),
                    )
                }
                b'd' if at + 8 <= params.len() => {
                    at += 8;
                    (lib.bind_double)(
                        stmt,
                        rank,
                        f64::from_le_bytes(params[at - 8..at].try_into().unwrap()),
                    )
                }
                b's' if at + 4 <= params.len() => {
                    let len = u32::from_le_bytes(params[at..at + 4].try_into().unwrap()) as usize;
                    at += 4;
                    if at + len > params.len() {
                        return done(stmt, "valeurs mal formées".into());
                    }
                    at += len;
                    // (-1 : SQLite garde sa propre copie du texte)
                    (lib.bind_text)(
                        stmt,
                        rank,
                        params[at - len..].as_ptr() as *const c_char,
                        len as c_int,
                        -1,
                    )
                }
                _ => return done(stmt, "valeurs mal formées".into()),
            };
            if code != 0 {
                return done(stmt, format!("valeur n° {rank} : {}", message(lib, db)));
            }
        }
        if rank != wanted {
            return done(
                stmt,
                format!("l'instruction attend {wanted} valeur(s), {rank} donnée(s)"),
            );
        }
        let columns = (lib.column_count)(stmt).max(0);
        let mut out = vec![b'R'];
        out.extend_from_slice(&[0u8; 16]); // lignes changées et dernier identifiant, écrits à la fin
        out.extend_from_slice(&(columns as u32).to_le_bytes());
        for c in 0..columns {
            let p = (lib.column_name)(stmt, c);
            let name = if p.is_null() {
                &b""[..]
            } else {
                std::ffi::CStr::from_ptr(p).to_bytes()
            };
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name);
        }
        let count_at = out.len();
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut rows = 0usize;
        loop {
            match (lib.step)(stmt) {
                100 => {
                    rows += 1;
                    if rows > MAX_ROWS || out.len() > MAX_REPLY {
                        return done(stmt, format!("réponse trop grosse (plus de {MAX_ROWS} lignes ou de {} Mo) : ajoutez LIMIT à la requête", MAX_REPLY / 1024 / 1024));
                    }
                    for c in 0..columns {
                        match (lib.column_type)(stmt, c) {
                            1 => {
                                out.push(b'i');
                                out.extend_from_slice(&(lib.column_int64)(stmt, c).to_le_bytes());
                            }
                            2 => {
                                out.push(b'd');
                                out.extend_from_slice(&(lib.column_double)(stmt, c).to_le_bytes());
                            }
                            3 | 4 => {
                                let p = (lib.column_blob)(stmt, c) as *const u8;
                                let len = (lib.column_bytes)(stmt, c).max(0) as usize;
                                out.push(b's');
                                out.extend_from_slice(&(len as u32).to_le_bytes());
                                if !p.is_null() {
                                    out.extend_from_slice(std::slice::from_raw_parts(p, len));
                                }
                            }
                            _ => out.push(b'n'),
                        }
                    }
                }
                101 => break,
                _ => return done(stmt, message(lib, db)),
            }
        }
        (lib.finalize)(stmt);
        out[1..9].copy_from_slice(&((lib.changes)(db) as i64).to_le_bytes());
        out[9..17].copy_from_slice(&(lib.last_insert_rowid)(db).to_le_bytes());
        out[count_at..count_at + 4].copy_from_slice(&(rows as u32).to_le_bytes());
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_word_skips_comments() {
        assert_eq!(first_word(b"  -- note\n /* x */ VACUUM INTO 'a'"), "vacuum");
        assert_eq!(first_word(b" ; \n"), "");
        assert_eq!(first_word(b"select 1"), "select");
    }

    #[test]
    fn a_base_keeps_values_and_refuses_what_leaves_its_file() {
        if !available() {
            return; // pas de SQLite sur cette machine
        }
        let file = std::env::temp_dir().join(format!("basalt-sqlite-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let db = open(&file.to_string_lossy()).unwrap();
        run(
            db,
            b"CREATE TABLE t (nom TEXT, points INTEGER, taux REAL)",
            &[],
            false,
        )
        .unwrap();
        let mut params = vec![b's'];
        params.extend_from_slice(&5u32.to_le_bytes());
        params.extend_from_slice(b"Steve");
        params.push(b'i');
        params.extend_from_slice(&42i64.to_le_bytes());
        params.push(b'n');
        let reply = run(db, b"INSERT INTO t VALUES (?, ?, ?)", &params, false).unwrap();
        assert_eq!(
            (
                reply[0],
                i64::from_le_bytes(reply[1..9].try_into().unwrap()),
                i64::from_le_bytes(reply[9..17].try_into().unwrap())
            ),
            (b'R', 1, 1)
        );
        let reply = run(db, b"SELECT nom, points, taux FROM t", &[], false).unwrap();
        assert!(reply.windows(5).any(|w| w == b"Steve") && reply.ends_with(b"n"));
        // Journal WAL d'office (les écritures n'attendent pas le disque)
        let reply = run(db, b"PRAGMA journal_mode", &[], false).unwrap();
        assert!(reply.windows(3).any(|w| w == b"wal"));
        // Refus : mauvais nombre de valeurs, deux instructions, sortie du fichier, limite de taille
        assert!(run(db, b"INSERT INTO t VALUES (?, ?, ?)", b"n", false).is_err());
        assert!(run(db, b"SELECT 1; DROP TABLE t", &[], false).is_err());
        assert!(run(db, b"SELECT 1; -- fin\n", &[], false).is_ok());
        assert!(run(db, b"ATTACH DATABASE '/tmp/autre.db' AS autre", &[], false).is_err());
        assert!(run(db, b"/* x */ VACUUM INTO '/tmp/copie.db'", &[], false).is_err());
        assert!(run(db, b"PRAGMA max_page_count = 999999999", &[], false).is_err());
        assert!(run(db, b"SELECT * FROM absente", &[], false).is_err());
        close(db);
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(format!("{}-wal", file.display()));
        let _ = std::fs::remove_file(format!("{}-shm", file.display()));
    }
}
