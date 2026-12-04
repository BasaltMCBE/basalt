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

/// Le centre de la carte faite en (x, z) : la grille du jeu, alignée sur −64.
pub(super) fn map_centre(x: i32, z: i32) -> (i32, i32) {
    let snap = |v: i32| (v + 64).div_euclid(SIDE) * SIDE;
    (snap(x), snap(z))
}

/// ClientboundMapItemData : tout le dessin d'une carte. `pixels` : RGBA ligne par ligne.
fn map_data(id: i64, centre: (i32, i32), pixels: &[u32]) -> Vec<u8> {
    let mut w = bedrock::W::default();
    w.vari64(id);
    w.varu32(0x02); // le dessin
    w.u8(0); // dimension
    w.bool(false); // pas verrouillée
    w.vari32(centre.0);
    w.varu32(64);
    w.vari32(centre.1);
    w.u8(0); // échelle
    w.vari32(SIDE);
    w.vari32(SIDE);
    w.vari32(0);
    w.vari32(0);
    w.varu32(pixels.len() as u32);
    for p in pixels {
        w.varu32(*p);
    }
    w.0
}

impl Server {
    /// Clic dans le vide avec une carte vierge : elle devient une carte de l'endroit. Vrai si
    /// l'objet tenu était une carte vierge.
    pub(super) fn use_empty_map(&mut self, addr: &SocketAddr) -> bool {
        let Some(c) = self.clients.get(addr) else { return false };
        let held = self.held_name(c);
        if held != "empty_map" && held != "map" {
            return false;
        }
        let (pos, survival) = (c.pos, c.mode.takes_damage());
        let Some(filled) = self.item_id("filled_map") else { return true };
        if self.maps.len() >= MAX_MAPS {
            return true;
        }
        let id = self.maps.keys().max().copied().unwrap_or(0) + 1;
        self.maps.insert(id, map_centre(pos.0.floor() as i32, pos.2.floor() as i32));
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

    /// Le dessin d'une carte, d'après les chunks en mémoire (rien d'inconnu n'est généré).
    fn draw_map(&self, centre: (i32, i32)) -> Vec<u32> {
        let Some(data) = self.data.clone() else { return vec![0; (SIDE * SIDE) as usize] };
        let real = self.map_colours.lock().ok().and_then(|g| g.clone()).map(|l| l.colours.clone()).unwrap_or_default();
        let view = self.world.view();
        let (x0, z0) = (centre.0 - SIDE / 2, centre.1 - SIDE / 2);
        let tile_side = map::TILE * 16;
        let mut pixels = vec![0u32; (SIDE * SIDE) as usize];
        for ty in 0..SIDE / tile_side {
            for tx in 0..SIDE / tile_side {
                let rgba = map::tile(&view, &data, &real, (x0 >> 4) + tx * map::TILE, (z0 >> 4) + ty * map::TILE);
                for z in 0..tile_side {
                    for x in 0..tile_side {
                        let at = ((z * tile_side + x) * 4) as usize;
                        if rgba.get(at + 3).copied().unwrap_or(0) == 0 {
                            continue;
                        }
                        let (r, g, b) = (rgba[at] as u32, rgba[at + 1] as u32, rgba[at + 2] as u32);
                        let (px, pz) = (tx * tile_side + x, ty * tile_side + z);
                        pixels[(pz * SIDE + px) as usize] = r | (g << 8) | (b << 16) | (0xff << 24);
                    }
                }
            }
        }
        pixels
    }

    fn send_map(&mut self, addr: &SocketAddr, id: i64) {
        let Some(centre) = self.maps.get(&id).copied() else { return };
        let pixels = self.draw_map(centre);
        self.send(addr, ID_MAP_DATA, &map_data(id, centre, &pixels));
    }

    /// Le jeu demande le contenu d'une carte.
    pub(super) fn on_map_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let mut p = 0;
        let Some(raw) = bedrock::read_varu64(body, &mut p) else { return };
        // (entier signé en zigzag)
        let id = ((raw >> 1) as i64) ^ -((raw & 1) as i64);
        self.send_map(addr, id);
    }

    /// Toutes les 5 secondes, la carte tenue en main est redessinée.
    pub(super) fn maps_tick(&mut self) {
        if self.maps.is_empty() || self.tick % 100 != 50 {
            return;
        }
        let holders: Vec<(SocketAddr, i64)> = self.clients.iter().filter(|(_, c)| c.joined).filter_map(|(a, c)| crate::item::label::map(c.inv.held().label).map(|m| (*a, m))).collect();
        for (addr, id) in holders {
            self.send_map(&addr, id);
        }
    }

    /// `maps.txt` : « numéro x z » par carte.
    pub(super) fn save_maps(&mut self) {
        if !std::mem::take(&mut self.maps_dirty) {
            return;
        }
        let text: String = self.maps.iter().map(|(id, c)| format!("{} {} {}\n", id, c.0, c.1)).collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("maps.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_maps(&mut self) {
        let Ok(text) = std::fs::read_to_string(std::path::PathBuf::from(&self.cfg.world_dir).join("maps.txt")) else { return };
        for line in text.lines().take(MAX_MAPS) {
            let n: Vec<i64> = line.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            if let [id, x, z] = n[..] {
                self.maps.insert(id, (x as i32, z as i32));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_follow_the_grid_of_the_game() {
        assert_eq!(map_centre(0, 0), (0, 0));
        assert_eq!(map_centre(63, -64), (0, 0));
        assert_eq!(map_centre(64, -65), (128, -128));
        let id = crate::item::label::with_map(0, 42);
        assert_eq!(crate::item::label::map(id), Some(42));
        // Le paquet : identifiant, drapeau du dessin, puis 128 × 128 pixels à la fin
        let body = map_data(1, (0, 0), &vec![0; 128 * 128]);
        assert_eq!(&body[..2], &[2, 2]);
    }
}
