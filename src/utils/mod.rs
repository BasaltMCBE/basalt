//! Outils communs : journal, configuration, JSON, décompression.

#[macro_use]
pub mod log;
pub mod background;
pub mod config;
pub mod console;
pub mod crash;
pub mod deflate;
pub mod difficulty;
pub mod gamerules;
pub mod image;
pub mod inflate;
pub mod json;
pub mod lang;
pub mod pack_crypt;
pub mod packs;
pub mod timings;
pub mod vanilla;
pub mod varint;
pub mod yaml;

/// Passe le fil courant en priorité basse (Linux : « nice 10 »). Pour les fils de fond
/// (terrain, chunks, disque) : quand la machine est chargée, la boucle du jeu et le réseau
/// passent avant eux. Sans effet ailleurs.
pub fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // Sous Linux, PRIO_PROCESS (0) avec who = 0 ne touche que le fil appelant
        unsafe {
            setpriority(0, 0, 10);
        }
    }
}

/// Les 16 octets d'un UUID écrit en hexadécimal, avec ou sans tirets.
pub fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let hex: Vec<u8> = text.bytes().filter(|b| *b != b'-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, pair) in hex.chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}
