//! Journal : console en couleur (voir `console`) et fichier `logs/latest.log` sans couleur.

use std::fs::File;
use std::io::Write;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy)]
pub enum Level {
    /// Mise au point (`debug=true`) : toute la ligne en gris
    Debug,
    Info,
    Warn,
    Error,
}

static FILE: Mutex<Option<File>> = Mutex::new(None);

thread_local! {
    /// Lignes gardées pendant une commande lancée à distance (RCON), pour les lui renvoyer.
    static CAPTURE: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Commence à garder les lignes écrites par ce fil (une commande RCON).
pub fn capture_begin() {
    CAPTURE.with(|c| *c.borrow_mut() = Some(Vec::new()));
}

/// Rend les lignes gardées depuis `capture_begin`, sans codes de couleur.
pub fn capture_end() -> String {
    CAPTURE
        .with(|c| c.borrow_mut().take())
        .unwrap_or_default()
        .join("\n")
}

/// Enregistre aussi le journal dans `logs/latest.log` ; le journal de l'exécution
/// précédente est gardé dans `logs/previous.log`.
/// Journal de l'outil de capture : `logs/capture.log`, sans toucher au journal du serveur.
pub fn init_capture_file() {
    let _ = std::fs::create_dir_all("logs");
    if let Ok(f) = File::create("logs/capture.log") {
        if let Ok(mut slot) = FILE.lock() {
            *slot = Some(f);
        }
    }
}

/// Ouvre logs/latest.log (l'ancien devient previous.log).
pub fn init_file() {
    let _ = std::fs::create_dir_all("logs");
    let _ = std::fs::rename("logs/latest.log", "logs/previous.log");
    match File::create("logs/latest.log") {
        Ok(f) => {
            if let Ok(mut slot) = FILE.lock() {
                *slot = Some(f);
            }
        }
        Err(e) => write(
            Level::Warn,
            &format!("Journal sur disque indisponible : {}", e),
        ),
    }
}

/// Écrit un message dans la console et dans le fichier.
pub fn write(level: Level, msg: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let secs = (now + utc_offset(now) as i64).rem_euclid(86_400);
    // Heure en gris ; niveau en couleur ; le texte d'un avertissement ou d'une erreur aussi
    // (la ligne dans la langue du serveur, si elle a une traduction ; les relevés de paquets,
    // très nombreux, ne sont pas cherchés)
    let translated;
    let msg = if msg.starts_with('[') {
        msg
    } else {
        // (le retrait d'une ligne d'aide est gardé : la traduction se cherche sans lui)
        let indent = &msg[..msg.len() - msg.trim_start().len()];
        let text = crate::lang::console(msg);
        translated = if indent.is_empty() || text == msg {
            text
        } else {
            format!("{}{}", indent, text)
        };
        translated.as_str()
    };
    let english = crate::lang::console_translated();
    let (label, color, text_color) = match level {
        Level::Debug => ("DEBUG", "\x1b[90m", "\x1b[90m"),
        Level::Info => ("INFO", "\x1b[36m", ""),
        Level::Warn => (
            if english { "WARNING" } else { "ATTENTION" },
            "\x1b[1;33m",
            "\x1b[33m",
        ),
        Level::Error => (
            if english { "ERROR" } else { "ERREUR" },
            "\x1b[1;31m",
            "\x1b[31m",
        ),
    };
    let time = format!(
        "[{:02}:{:02}:{:02}]",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    );
    // L'écriture (fichier et console) se fait sur un fil à part : un terminal ou un disque
    // lent ne retarde pas le serveur. L'ordre des lignes est conservé.
    let msg = msg.to_string();
    CAPTURE.with(|c| {
        if let Some(lines) = c.borrow_mut().as_mut() {
            if lines.len() < 500 {
                lines.push(strip_game_colors(&msg));
            }
        }
    });
    crate::utils::crash::remember(&format!("{} [{}] {}", time, label, msg));
    crate::background::LOG.run(move || emit(&time, label, color, text_color, &msg));
}

/// Attend que toutes les lignes du journal soient écrites (avant de quitter).
pub fn flush() {
    crate::background::LOG.flush(std::time::Duration::from_secs(2));
}

/// Une ligne, en couleur dans la console et en texte simple dans le fichier.
fn emit(time: &str, label: &str, color: &str, text_color: &str, msg: &str) {
    if let Ok(mut slot) = FILE.lock() {
        if let Some(f) = slot.as_mut() {
            let _ = writeln!(f, "{} [{}] {}", time, label, msg);
        }
    }
    let line = if crate::console::colors() {
        format!(
            "\x1b[90m{}\x1b[0m {}[{}]\x1b[0m {}{}\x1b[0m",
            time,
            color,
            label,
            text_color,
            strip_game_colors(msg)
        )
    } else {
        format!("{} [{}] {}", time, label, msg)
    };
    crate::console::print_line(&line);
}

/// Retire d'un message les codes de couleur de Minecraft (« §e », « §6 »…), que la console
/// ne comprend pas.
pub fn strip_game_colors(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut chars = msg.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// Retire les caractères de contrôle d'un texte venu du réseau avant affichage.
pub fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

#[macro_export]
macro_rules! info {
    ($($a:tt)*) => { $crate::log::write($crate::log::Level::Info, &format!($($a)*)) };
}
/// Ligne de mise au point (relevés de paquets, traces) : écrite en gris dans la console.
#[macro_export]
macro_rules! debug {
    ($($a:tt)*) => { $crate::log::write($crate::log::Level::Debug, &format!($($a)*)) };
}
#[macro_export]
macro_rules! warn {
    ($($a:tt)*) => { $crate::log::write($crate::log::Level::Warn, &format!($($a)*)) };
}
#[macro_export]
macro_rules! error {
    ($($a:tt)*) => { $crate::log::write($crate::log::Level::Error, &format!($($a)*)) };
}

// ------------------------------------------------------------ Fuseau horaire ----

/// Fuseau des heures du journal : `i32::MIN` pour celui du système, sinon un décalage fixe
/// en secondes (`timezone` dans basalt.yml : « auto », « UTC », « +01:00 »…).
static ZONE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);
/// Décalage du système relevé, et la minute où il l'a été (il change avec l'heure d'été)
static SYSTEM_OFFSET: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static SYSTEM_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Règle le fuseau du journal. Faux si le texte n'est pas compris (le système est alors gardé).
pub fn set_timezone(text: &str) -> bool {
    use std::sync::atomic::Ordering;
    match parse_zone(text) {
        Some(z) => {
            ZONE.store(z, Ordering::Relaxed);
            true
        }
        None => {
            ZONE.store(i32::MIN, Ordering::Relaxed);
            false
        }
    }
}

/// « auto » (le système), « UTC » / « Z », ou un décalage : « +01:00 », « -05:30 », « +2 »,
/// « UTC+1 ». `Some(i32::MIN)` pour le système.
fn parse_zone(text: &str) -> Option<i32> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    if lower.is_empty() || lower == "auto" || lower == "system" || lower == "local" {
        return Some(i32::MIN);
    }
    if lower == "utc" || lower == "gmt" || lower == "z" {
        return Some(0);
    }
    let rest = lower.trim_start_matches("utc").trim_start_matches("gmt");
    let (sign, rest) = match rest.chars().next()? {
        '+' => (1, &rest[1..]),
        '-' => (-1, &rest[1..]),
        _ => return None,
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None if rest.len() == 4 => (
            rest[..2].parse::<i32>().ok()?,
            rest[2..].parse::<i32>().ok()?,
        ),
        None => (rest.parse::<i32>().ok()?, 0),
    };
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

/// Décalage à appliquer à l'heure UTC `now` (secondes depuis 1970), en secondes.
pub fn utc_offset(now: i64) -> i32 {
    use std::sync::atomic::Ordering;
    let zone = ZONE.load(Ordering::Relaxed);
    if zone != i32::MIN {
        return zone;
    }
    // (relevé une fois par minute au plus)
    let minute = now / 60;
    if SYSTEM_AT.load(Ordering::Relaxed) != minute {
        SYSTEM_OFFSET.store(system_offset(now).unwrap_or(0), Ordering::Relaxed);
        SYSTEM_AT.store(minute, Ordering::Relaxed);
    }
    SYSTEM_OFFSET.load(Ordering::Relaxed)
}

/// Décalage du fuseau du système (heure d'été comprise), en secondes.
#[cfg(windows)]
fn system_offset(_now: i64) -> Option<i32> {
    #[repr(C)]
    struct SystemTime16([u16; 8]);
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime16,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime16,
        daylight_bias: i32,
    }
    extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    let mut info = TimeZoneInformation {
        bias: 0,
        standard_name: [0; 32],
        standard_date: SystemTime16([0; 8]),
        standard_bias: 0,
        daylight_name: [0; 32],
        daylight_date: SystemTime16([0; 8]),
        daylight_bias: 0,
    };
    // 0 : pas d'heure d'été ; 1 : heure d'hiver ; 2 : heure d'été ; autre : échec
    let state = unsafe { GetTimeZoneInformation(&mut info) };
    let extra = match state {
        0 => 0,
        1 => info.standard_bias,
        2 => info.daylight_bias,
        _ => return None,
    };
    // (le biais est en minutes, à retrancher de l'heure locale pour obtenir l'heure UTC)
    Some(-(info.bias + extra) * 60)
}

/// Décalage du fuseau du système (heure d'été comprise), en secondes.
#[cfg(all(unix, target_pointer_width = "64"))]
fn system_offset(now: i64) -> Option<i32> {
    // `struct tm` de glibc, musl et macOS : neuf entiers, puis le décalage et le nom du fuseau
    #[repr(C)]
    struct Tm {
        fields: [i32; 9],
        gmtoff: i64,
        zone: *const u8,
    }
    extern "C" {
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm {
        fields: [0; 9],
        gmtoff: 0,
        zone: std::ptr::null(),
    };
    let ok = unsafe { !localtime_r(&now, &mut tm).is_null() };
    ok.then_some(tm.gmtoff as i32)
}

/// (systèmes 32 bits : l'heure UTC, réglable avec `timezone` dans basalt.yml)
#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
fn system_offset(_now: i64) -> Option<i32> {
    None
}

#[cfg(test)]
mod zone_tests {
    use super::*;

    #[test]
    fn zones_are_parsed() {
        assert_eq!(parse_zone("auto"), Some(i32::MIN));
        assert_eq!(parse_zone("UTC"), Some(0));
        assert_eq!(parse_zone("+01:00"), Some(3600));
        assert_eq!(parse_zone("-05:30"), Some(-(5 * 3600 + 30 * 60)));
        assert_eq!(parse_zone("UTC+2"), Some(7200));
        assert_eq!(parse_zone("+0530"), Some(5 * 3600 + 30 * 60));
        assert_eq!(parse_zone("Europe/Paris"), None);
        assert_eq!(parse_zone("+15:00"), None);
    }

    #[test]
    fn the_system_offset_is_sane() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let off = system_offset(now).unwrap_or(0);
        assert!((-14 * 3600..=14 * 3600).contains(&off));
    }
}
