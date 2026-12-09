//! Cartes : une carte vierge utilisée devient une carte remplie, qui montre 128 × 128 blocs
//! autour de l'endroit où elle a été faite (grille du jeu, échelle 1:1). Le jeu demande son
//! contenu (MapInfoRequest) ; le serveur le dessine d'après le monde, avec les couleurs de la
//! carte du tableau de bord, et le redessine pour ceux qui la tiennent en main.

use super::*;

/// MapInfoRequest et ClientboundMapItemData (BedrockProtocol).
pub(super) const ID_MAP_REQUEST: u32 = 68;
const ID_MAP_DATA: u32 = 67;
/// Côté d'une carte, en pixels (un bloc par pixel à l'échelle 0).
const SIDE: i32 = 128;
const MAX_MAPS: usize = 100_000;

/// Une carte : son centre et son échelle (0 à 4 : un pixel pour 2^échelle blocs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MapInfo {
    pub centre: (i32, i32),
    pub scale: u8,
}

/// Le centre de la carte faite en (x, z) à cette échelle : la grille du jeu, alignée sur −64.
pub(super) fn map_centre(x: i32, z: i32, scale: u8) -> (i32, i32) {
    let size = SIDE << scale.min(4);
    let snap = |v: i32| (v + 64).div_euclid(size) * size + size / 2 - 64;
    (snap(x), snap(z))
}

/// ClientboundMapItemData : tout le dessin d'une carte. `pixels` : RGBA ligne par ligne.
fn map_data(id: i64, centre: (i32, i32), scale: u8, pixels: &[u32]) -> Vec<u8> {
    // Format du protocole 2225 (1.26.60) : plus de champ de drapeaux, chaque partie
    // facultative est précédée d'un booléen ; position en trois entiers signés ; couleurs en
    // entiers de 4 octets gros-boutistes (B, V, R, alpha). L'ancien format faisait quitter le jeu
    // (« invalid enum value … packetId: 67 »).
    let mut w = bedrock::W::default();
    w.vari64(id);
    w.u8(0); // dimension
    w.bool(false); // pas verrouillée
    w.vari32(centre.0);
    w.vari32(64);
    w.vari32(centre.1);
    // Cartes qui la contiennent : au moins elle-même. Sans cette liste, le jeu ne crée pas la
    // carte de son côté et ignore le dessin (carte vide en main et dans les cadres) ; c'est
    // l'ancien drapeau « création » du format d'avant 1.26.40.
    w.bool(true);
    w.varu32(1);
    w.vari64(id);
    w.bool(true);
    w.u8(scale);
    w.bool(false); // objets suivis : aucun
    w.bool(false); // décorations : aucune
    for v in [SIDE, SIDE, 0, 0] {
        // largeur, hauteur, décalages x et y
        w.bool(true);
        w.vari32(v);
    }
    w.bool(true);
    w.varu32(pixels.len() as u32);
    for p in pixels {
        let (r, g, b, a) = (
            p & 0xff,
            (p >> 8) & 0xff,
            (p >> 16) & 0xff,
            (p >> 24) & 0xff,
        );
        w.0.extend_from_slice(&[b as u8, g as u8, r as u8, a as u8]);
    }
    w.0
}

/// Une image de plugin : 128 × 128 groupes de six chiffres hexadécimaux (RRGGBB), ou
/// « ------ » pour un pixel transparent. Rend les pixels tels que le jeu les attend.
fn parse_image(text: &str) -> Option<Vec<u32>> {
    let b = text.as_bytes();
    if b.len() != (SIDE * SIDE * 6) as usize {
        return None;
    }
    let mut out = Vec::with_capacity((SIDE * SIDE) as usize);
    for chunk in b.chunks(6) {
        if chunk == b"------" {
            out.push(0);
            continue;
        }
        let v = u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        let (r, g, bl) = ((v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff);
        out.push(r | (g << 8) | (bl << 16) | (0xff << 24));
    }
    Some(out)
}

/// Ticks pendant lesquels un dessin de carte resservi tel quel
const MAP_REDRAW: u64 = 40;
/// Demandes de cartes acceptées par seconde et par joueur
const MAP_ASKS: u32 = 16;

impl Server {
    /// Clic dans le vide avec une carte vierge : elle devient une carte de l'endroit. Vrai si
    /// l'objet tenu était une carte vierge.
    pub(super) fn use_empty_map(&mut self, addr: &SocketAddr) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let held = self.held_name(c);
        if held != "empty_map" && held != "map" {
            return false;
        }
        let (pos, survival) = (c.pos, c.mode.takes_damage());
        let Some(filled) = self.item_id("filled_map") else {
            return true;
        };
        if self.maps.len() >= MAX_MAPS {
            return true;
        }
        let id = self.maps.keys().max().copied().unwrap_or(0) + 1;
        self.maps.insert(
            id,
            MapInfo {
                centre: map_centre(pos.0.floor() as i32, pos.2.floor() as i32, 0),
                scale: 0,
            },
        );
        self.maps_dirty = true;
        let mut map = inventory::ItemStack::new(filled, 1, 0);
        map.label = crate::item::label::with_map(0, id);
        if survival {
            self.use_one_held(addr, true);
            self.give_or_drop(addr, map);
        } else {
            self.give_or_drop(addr, map);
        }
        self.send_inventory(addr);
        self.send_map(addr, id);
        true
    }

    /// Carte agrandie (table de cartographie ou établi) : `fresh` montre ce qui entoure
    /// `old` à l'échelle suivante.
    pub(super) fn zoom_map(&mut self, addr: &SocketAddr, old: i64, fresh: i64) {
        let Some(info) = self.maps.get(&old).copied() else {
            return;
        };
        let scale = (info.scale + 1).min(4);
        let info = MapInfo {
            centre: map_centre(info.centre.0, info.centre.1, scale),
            scale,
        };
        self.maps.insert(fresh, info);
        self.maps_dirty = true;
        self.send_map(addr, fresh);
    }

    /// Le dessin d'une carte, d'après les chunks en mémoire (rien d'inconnu n'est généré) :
    /// un pixel tous les 2^échelle blocs, ombré selon la pente vers le nord.
    pub(super) fn draw_map(&self, centre: (i32, i32), scale: u8) -> Vec<u32> {
        let mut pixels = vec![0u32; (SIDE * SIDE) as usize];
        let Some(data) = self.data.clone() else {
            return pixels;
        };
        let real = self
            .map_colours
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .map(|l| l.colours.clone())
            .unwrap_or_default();
        let view = self.world.view();
        let step = 1i32 << scale.min(4);
        let half = SIDE * step / 2;
        let (x0, z0) = (centre.0 - half, centre.1 - half);
        let mut chunks: HashMap<(i32, i32), Option<Vec<(u32, i16)>>> = HashMap::new();
        let mut colours: HashMap<u32, [u8; 3]> = HashMap::new();
        let mut above: Vec<Option<i16>> = vec![None; SIDE as usize];
        for pz in 0..SIDE {
            for px in 0..SIDE {
                let (bx, bz) = (x0 + px * step, z0 + pz * step);
                let column = chunks
                    .entry((bx >> 4, bz >> 4))
                    .or_insert_with(|| view.surface(bx >> 4, bz >> 4));
                let Some((state, y)) = column
                    .as_ref()
                    .and_then(|c| c.get(((bz & 15) * 16 + (bx & 15)) as usize).copied())
                else {
                    above[px as usize] = None;
                    continue;
                };
                let base = *colours.entry(state).or_insert_with(|| {
                    let name = data.block_name(state).unwrap_or("");
                    real.get(name.trim_start_matches("minecraft:"))
                        .copied()
                        .unwrap_or_else(|| map::colour(name))
                });
                let shade: u32 = match above[px as usize] {
                    Some(n) if y > n => 114,
                    Some(n) if y < n => 84,
                    _ => 100,
                };
                above[px as usize] = Some(y);
                let c = base.map(|v| (v as u32 * shade / 100).min(255));
                pixels[(pz * SIDE + px) as usize] =
                    c[0] | (c[1] << 8) | (c[2] << 16) | (0xff << 24);
            }
        }
        pixels
    }

    pub(super) fn send_map(&mut self, addr: &SocketAddr, id: i64) {
        if let Some(pixels) = self.map_images.get(&id) {
            let body = map_data(id, (0, 0), 0, pixels);
            self.send(addr, ID_MAP_DATA, &body);
            return;
        }
        let Some(m) = self.maps.get(&id).copied() else {
            return;
        };
        // (une carte verrouillée garde le dessin d'alors : celui qui est gardé)
        let pixels = match self.map_locked.get(&id) {
            Some(p) => std::sync::Arc::new(p.clone()),
            None => match self.map_drawn.get(&id) {
                // (un dessin d'il y a moins de deux secondes sert encore)
                Some((at, p)) if self.tick.saturating_sub(*at) < MAP_REDRAW => p.clone(),
                _ => {
                    let p = std::sync::Arc::new(self.draw_map(m.centre, m.scale));
                    if self.map_drawn.len() >= 1024 {
                        let now = self.tick;
                        self.map_drawn
                            .retain(|_, (at, _)| now.saturating_sub(*at) < MAP_REDRAW);
                    }
                    self.map_drawn.insert(id, (self.tick, p.clone()));
                    p
                }
            },
        };
        self.send(addr, ID_MAP_DATA, &map_data(id, m.centre, m.scale, &pixels));
    }

    /// Le jeu demande le contenu d'une carte.
    pub(super) fn on_map_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let mut p = 0;
        let Some(raw) = bedrock::read_varu64(body, &mut p) else {
            return;
        };
        // (entier signé en zigzag)
        let id = ((raw >> 1) as i64) ^ -((raw & 1) as i64);
        // Au plus MAP_ASKS demandes par seconde et par joueur : dessiner une carte coûte cher
        // (jusqu'à 2 048 × 2 048 blocs à l'échelle 4), un jeu modifié ne fige pas le serveur
        let now = self.tick;
        if self.map_asks.len() > 4096 {
            self.map_asks
                .retain(|_, (at, _)| now.saturating_sub(*at) < 20);
        }
        let ask = self.map_asks.entry(*addr).or_insert((now, 0));
        if now.saturating_sub(ask.0) >= 20 {
            *ask = (now, 0);
        }
        ask.1 += 1;
        if ask.1 > MAP_ASKS {
            return;
        }
        self.send_map(addr, id);
    }

    /// `server.maps.draw` d'un plugin : « draw » avec 128 × 128 pixels, chacun en six chiffres
    /// hexadécimaux RRGGBB (« ------ » : transparent), ou « remove ». Ceux qui sont en ligne
    /// reçoivent aussitôt le nouveau dessin.
    pub(super) fn plugin_map_action(&mut self, plugin: &str, id: &str, op: &str, value: &str) {
        let Ok(id) = id.parse::<i64>() else {
            return;
        };
        match op {
            "draw" => {
                let Some(pixels) = parse_image(value) else {
                    warn!(
                        "[{}] server.maps.draw : il faut 128 × 128 couleurs 0xRRGGBB",
                        plugin
                    );
                    return;
                };
                if !self.map_images.contains_key(&id) && self.map_images.len() >= 4096 {
                    warn!("[{}] server.maps.draw : 4 096 images au plus", plugin);
                    return;
                }
                self.map_images.insert(id, pixels);
                let joined: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| c.joined)
                    .map(|(a, _)| *a)
                    .collect();
                for addr in joined {
                    self.send_map(&addr, id);
                }
            }
            "remove" => {
                self.map_images.remove(&id);
            }
            _ => {}
        }
    }

    /// Toutes les 5 secondes, la carte tenue en main est redessinée.
    pub(super) fn maps_tick(&mut self) {
        if self.maps.is_empty() || self.tick % 100 != 50 {
            return;
        }
        let holders: Vec<(SocketAddr, i64)> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined)
            .filter_map(|(a, c)| crate::item::label::map(c.inv.held().label).map(|m| (*a, m)))
            .collect();
        for (addr, id) in holders {
            self.send_map(&addr, id);
        }
    }

    /// `maps.txt` : « numéro x z » par carte.
    pub(super) fn save_maps(&mut self) {
        if !std::mem::take(&mut self.maps_dirty) {
            return;
        }
        let text: String = self
            .maps
            .iter()
            .map(|(id, m)| {
                format!(
                    "{} {} {} {} {}\n",
                    id,
                    m.centre.0,
                    m.centre.1,
                    m.scale,
                    self.map_locked.contains_key(id) as u8
                )
            })
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("maps.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_maps(&mut self) {
        let Ok(text) =
            std::fs::read_to_string(std::path::PathBuf::from(&self.cfg.world_dir).join("maps.txt"))
        else {
            return;
        };
        let mut locked_ids = Vec::new();
        for line in text.lines().take(MAX_MAPS) {
            let n: Vec<i64> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            let (id, x, z, scale, locked) = match n[..] {
                [id, x, z] => (id, x, z, 0, 0),
                [id, x, z, s, l] => (id, x, z, s.clamp(0, 4), l),
                _ => continue,
            };
            self.maps.insert(
                id,
                MapInfo {
                    centre: (x as i32, z as i32),
                    scale: scale as u8,
                },
            );
            if locked != 0 {
                locked_ids.push(id);
            }
        }
        // (le dessin d'une carte verrouillée n'est pas gardé : refait au chargement)
        for id in locked_ids {
            let m = self.maps[&id];
            let pixels = self.draw_map(m.centre, m.scale);
            self.map_locked.insert(id, pixels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_follow_the_grid_of_the_game() {
        assert_eq!(map_centre(0, 0, 0), (0, 0));
        assert_eq!(map_centre(63, -64, 0), (0, 0));
        assert_eq!(map_centre(64, -65, 0), (128, -128));
        // Échelle 1 : 256 blocs, centre sur la grille du jeu (64, 64 près de l'origine)
        assert_eq!(map_centre(0, 0, 1), (64, 64));
        let id = crate::item::label::with_map(0, 42);
        assert_eq!(crate::item::label::map(id), Some(42));
        // Le paquet (protocole 2225) : identifiant, dimension, verrou, position, puis les
        // parties facultatives ; 128 × 128 pixels de 4 octets à la fin
        let body = map_data(1, (0, 0), 0, &vec![0xff00_00ff; 128 * 128]);
        assert_eq!(&body[..7], &[2, 0, 0, 0, 128, 1, 0]);
        // cartes qui la contiennent : elle-même (sans quoi le jeu ignore le dessin)
        assert_eq!(&body[7..10], &[1, 1, 2]);
        assert_eq!(&body[10..14], &[1, 0, 0, 0]); // échelle, puis ni objets ni décorations
        assert_eq!(
            body.len(),
            7 + 3 + 2 + 2 + 3 + 3 + 2 + 2 + 1 + 3 + 4 * 128 * 128
        );
        assert_eq!(&body[body.len() - 4..], &[0, 0, 0xff, 0xff]); // rouge opaque : B, V, R, A
                                                                  // Image de plugin : rouge opaque, puis un pixel transparent
        let mut text = "ff0000".repeat(128 * 128);
        text.replace_range(6..12, "------");
        let px = parse_image(&text).unwrap();
        assert_eq!(px[0], 0xff00_00ff);
        assert_eq!(px[1], 0);
        assert!(parse_image("ff0000").is_none());
    }
}
