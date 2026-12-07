//! Réseau : NetherNet (le transport des joueurs), sa signalisation HTTP, la liaison avec le
//! proxy et le transport de test.

pub mod framing;
#[cfg(feature = "nethernet")]
pub mod nethernet;
#[cfg(not(feature = "nethernet"))]
#[path = "nethernet_stub.rs"]
pub mod nethernet;
#[cfg(feature = "nethernet")]
pub mod nethernet_client;
pub mod nethernet_thread;
pub mod protocol;
pub mod proxy_link;
pub mod query;
pub mod rcon;
pub mod signaling;
pub mod sockbuf;
pub mod transport;
