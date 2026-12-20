//! Plugins : moteur Lua et interface offerte aux scripts.

pub mod http;
pub mod lua;
pub mod mongo;
pub mod mysql;
pub mod sqlite;

/// Serveurs de bases de données qu'un plugin protégé peut joindre, en plus de la machine
/// elle-même (`plugins.database-hosts` : « hôte » ou « hôte:port »).
static DATABASE_HOSTS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn set_database_hosts(list: &str) {
    if let Ok(mut hosts) = DATABASE_HOSTS.write() {
        *hosts = list
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
    }
}

/// Ce plugin peut-il se connecter à cette adresse ? Un plugin de confiance, partout ; un
/// plugin protégé, à la machine elle-même et aux adresses que l'administrateur a listées.
pub fn database_host_allowed(protected: bool, host: &str, port: u16) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if !protected || matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return true;
    }
    DATABASE_HOSTS
        .read()
        .map(|hosts| {
            hosts
                .iter()
                .any(|h| *h == host || *h == format!("{host}:{port}"))
        })
        .unwrap_or(false)
}
pub mod generator;
pub mod host;
pub mod manifest;
pub mod snapshots;
pub mod updates;
pub mod worker;
