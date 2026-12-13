//! Ping des joueurs : temps d'aller-retour entre le serveur et le jeu de chaque joueur.
//!
//! Toutes les deux secondes, le serveur envoie au jeu un `NetworkStackLatency` (numéro 115)
//! qui demande une réponse ; le jeu renvoie le même paquet dès qu'il l'a traité. Le temps
//! écoulé entre l'envoi et la réponse est le ping, lissé sur les dernières mesures, et lu par
//! les plugins avec `joueur:getPing()`.
//!
//! La mesure passe par toute la chaîne : derrière `basalt proxy`, la sonde traverse la
//! liaison puis la connexion du proxy au jeu, aller et retour. C'est donc bien le ping du
//! joueur, pas celui de la liaison entre le proxy et le serveur.

use super::*;

/// Paquet NetworkStackLatency : horodatage (entier 64 bits, petit-boutiste), puis « réponse
/// demandée » (un octet)
pub(super) const ID_NETWORK_STACK_LATENCY: u32 = 115;
/// Une sonde toutes les deux secondes
const PROBE_EVERY: u64 = 40;
/// Sans réponse après dix secondes, une nouvelle sonde remplace l'ancienne
const PROBE_GIVE_UP: Duration = Duration::from_secs(10);

impl Client {
    /// Le ping à montrer : la valeur lissée, ou le temps d'attente de la sonde en cours s'il
    /// est déjà plus long (un jeu qui ne répond plus n'a pas un bon ping)
    pub(super) fn ping_now(&self) -> Option<u32> {
        let ms = self.ping_ms?;
        let waiting = self
            .ping_probe
            .map(|(_, at)| at.elapsed().as_millis().min(u32::MAX as u128) as u32)
            .unwrap_or(0);
        Some(ms.max(waiting))
    }
}

/// La réponse du jeu porte-t-elle le numéro de cette sonde ? Le jeu ne renvoie pas toujours
/// l'horodatage tel quel : selon la version et l'appareil, il le multiplie ou le divise par
/// une puissance de dix (×1 000 000 relevé en jeu avec Bedrock 1.26.70, ×1000 ou ÷1000
/// ailleurs). On accepte donc le numéro envoyé à un facteur 10^k près (k ≤ 9).
fn answers_probe(sent: i64, stamp: i64) -> bool {
    if sent == 0 {
        return stamp == 0;
    }
    let mut factor: i64 = 1;
    for _ in 0..=9 {
        if stamp == sent.wrapping_mul(factor) || (sent % factor == 0 && stamp == sent / factor) {
            return true;
        }
        factor *= 10;
    }
    false
}

impl Server {
    /// Envoie une sonde aux joueurs dont c'est le tour.
    pub(super) fn latency_tick(&mut self) {
        let tick = self.tick;
        let due: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.stage == Stage::InGame && c.ping_next <= tick)
            .filter(|(_, c)| {
                c.ping_probe
                    .is_none_or(|(_, at)| at.elapsed() >= PROBE_GIVE_UP)
            })
            .map(|(a, _)| *a)
            .collect();
        for addr in due {
            let Some(c) = self.clients.get_mut(&addr) else {
                continue;
            };
            c.ping_seq += 1;
            // (des multiples de 1000 : les jeux renvoient l'horodatage multiplié ou divisé par
            // une puissance de dix, voir answers_probe)
            let stamp = c.ping_seq * 1000;
            c.ping_next = tick + PROBE_EVERY;
            let mut body = Vec::with_capacity(9);
            body.extend_from_slice(&stamp.to_le_bytes());
            body.push(1);
            self.send(&addr, ID_NETWORK_STACK_LATENCY, &body);
            // (envoyée tout de suite, pas en fin de tick : le temps mesuré est celui du réseau)
            self.flush_outbox(&addr);
            if let Some(c) = self.clients.get_mut(&addr) {
                c.ping_probe = Some((stamp, Instant::now()));
            }
        }
    }

    /// Réponse du jeu à une sonde.
    pub(super) fn latency_reply(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some(raw) = body.get(..8) else {
            return;
        };
        let stamp = i64::from_le_bytes(raw.try_into().unwrap_or([0; 8]));
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let Some((sent, at)) = c.ping_probe else {
            return;
        };
        if !answers_probe(sent, stamp) {
            return;
        }
        c.ping_probe = None;
        let sample = at.elapsed().as_millis().min(60_000) as u32;
        // (lissé : la moitié de l'ancienne valeur, la moitié de la nouvelle mesure)
        c.ping_ms = Some(match c.ping_ms {
            Some(old) => (old + sample).div_ceil(2),
            None => sample,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::answers_probe;

    #[test]
    fn the_game_may_scale_the_timestamp() {
        // Relevé en jeu (Bedrock 1.26.70) : sonde 1000, réponse 00ca9a3b00000000 = 10^9
        assert!(answers_probe(1000, 1_000_000_000));
        assert!(answers_probe(5000, 5000));
        assert!(answers_probe(5000, 5_000_000));
        assert!(answers_probe(5000, 5));
        assert!(!answers_probe(5000, 6000));
        assert!(!answers_probe(5000, 6_000_000_000));
    }
}
