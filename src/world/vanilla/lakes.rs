//! Lacs de surface : des mares d'eau (gelées en surface dans le froid) et, plus rarement,
//! des lacs de lave bordés de pierre, comme le « lake » du jeu.
//!
//! La forme suit celle du jeu : dans une boîte de 16 × 8 × 16, de quatre à sept ellipsoïdes
//! réunis ; la moitié basse est du liquide, la moitié haute de l'air. Le lac est abandonné
//! s'il toucherait un autre liquide par le haut, ou s'il fuirait (une paroi basse qui n'est
//! pas pleine). La boîte reste dans son chunk : rien à demander aux voisins.

use super::{Vanilla, B};
use crate::world::generator::{mix, Palette, Rng, SEA_LEVEL};
use crate::world::{MAX_Y, MIN_Y};

/// Un chunk sur combien porte un lac d'eau, un lac de lave.
const WATER_RARITY: u32 = 48;
const LAVA_RARITY: u32 = 200;

/// Hauteur de la boîte, et niveau (dans la boîte) sous lequel c'est du liquide.
const BOX_H: i32 = 8;
const LIQUID_BELOW: i32 = 4;

/// Les cases d'un lac : vrai = creusé.
type Mask = [[[bool; 16]; BOX_H as usize]; 16];

impl Vanilla {
    /// Forme d'un lac (les ellipsoïdes du jeu).
    fn lake_mask(rng: &mut Rng) -> Mask {
        let mut mask = [[[false; 16]; BOX_H as usize]; 16];
        let blobs = 4 + rng.below(4);
        for _ in 0..blobs {
            let rx = rng.unit() * 6.0 + 3.0;
            let ry = rng.unit() * 4.0 + 2.0;
            let rz = rng.unit() * 6.0 + 3.0;
            let cx = rng.unit() * (16.0 - rx - 2.0) + 1.0 + rx / 2.0;
            let cy = rng.unit() * (BOX_H as f64 - ry - 4.0) + 2.0 + ry / 2.0;
            let cz = rng.unit() * (16.0 - rz - 2.0) + 1.0 + rz / 2.0;
            for (x, plane) in mask.iter_mut().enumerate().take(15).skip(1) {
                for (y, row) in plane
                    .iter_mut()
                    .enumerate()
                    .take(BOX_H as usize - 1)
                    .skip(1)
                {
                    for (z, cell) in row.iter_mut().enumerate().take(15).skip(1) {
                        let dx = (x as f64 - cx) / (rx / 2.0);
                        let dy = (y as f64 - cy) / (ry / 2.0);
                        let dz = (z as f64 - cz) / (rz / 2.0);
                        if dx * dx + dy * dy + dz * dz < 1.0 {
                            *cell = true;
                        }
                    }
                }
            }
        }
        mask
    }

    /// Creuse les lacs de ce chunk (au plus un). Rend les colonnes touchées, où rien ne
    /// doit pousser ensuite.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_lakes(
        &self,
        p: &Palette,
        blocks: &mut [u32],
        at: &dyn Fn(usize, usize, i32) -> usize,
        cx: i32,
        cz: i32,
        tops: &[[i32; 16]; 16],
        biomes: &[[B; 16]; 16],
    ) -> [[bool; 16]; 16] {
        let mut wet = [[false; 16]; 16];
        let mut rng = Rng::new(mix(self.seed, cx as i64, cz as i64, 4_400));
        let lava = if rng.below(LAVA_RARITY) == 0 {
            true
        } else if rng.below(WATER_RARITY) == 0 {
            false
        } else {
            return wet;
        };
        let biome = biomes[8][8];
        if biome.ocean()
            || matches!(
                biome,
                B::River | B::FrozenRiver | B::Beach | B::SnowyBeach | B::StonyShore
            )
            || (!lava && biome.rainless())
        {
            return wet;
        }
        // Le niveau du lac : la surface au centre ; le terrain autour doit être à peu près plat
        let top = tops[8][8];
        if top <= SEA_LEVEL + 1 || top + BOX_H > MAX_Y {
            return wet;
        }
        let corners = [tops[2][2], tops[2][13], tops[13][2], tops[13][13]];
        if corners.iter().any(|c| (c - top).abs() > 3) {
            return wet;
        }
        let mask = Self::lake_mask(&mut rng);
        let y0 = top - LIQUID_BELOW;
        if y0 <= MIN_Y + 1 {
            return wet;
        }
        let inside = |x: i32, y: i32, z: i32| {
            (0..16).contains(&x)
                && (0..BOX_H).contains(&y)
                && (0..16).contains(&z)
                && mask[x as usize][y as usize][z as usize]
        };
        let liquid = if lava { p.lava } else { p.water };
        let is_liquid = |s: u32| s == p.water || s == p.lava;
        // Bords : pas d'autre liquide au-dessus du niveau, pas de fuite en dessous
        for x in 0..16i32 {
            for z in 0..16i32 {
                for y in 0..BOX_H {
                    if inside(x, y, z) {
                        continue;
                    }
                    let edge = [
                        (1, 0, 0),
                        (-1, 0, 0),
                        (0, 1, 0),
                        (0, -1, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                    ]
                    .iter()
                    .any(|(dx, dy, dz)| inside(x + dx, y + dy, z + dz));
                    if !edge {
                        continue;
                    }
                    let s = blocks[at(x as usize, z as usize, y0 + y)];
                    if y >= LIQUID_BELOW && is_liquid(s) {
                        return wet;
                    }
                    if y < LIQUID_BELOW && (s == p.air || (is_liquid(s) && s != liquid)) {
                        return wet;
                    }
                }
            }
        }
        // Les cases : du liquide en bas, de l'air en haut (et ce qui dépassait au-dessus,
        // herbes et neige, s'en va)
        let frozen = !lava && biome.snowy();
        for x in 0..16usize {
            for z in 0..16usize {
                let mut any = false;
                for y in 0..BOX_H {
                    if !mask[x][y as usize][z] {
                        continue;
                    }
                    any = true;
                    let i = at(x, z, y0 + y);
                    blocks[i] = if y < LIQUID_BELOW {
                        if frozen && y == LIQUID_BELOW - 1 {
                            p.ice
                        } else {
                            liquid
                        }
                    } else {
                        p.air
                    };
                }
                if any {
                    wet[x][z] = true;
                    for y in y0 + BOX_H..=(y0 + BOX_H + 2).min(MAX_Y) {
                        let i = at(x, z, y);
                        if blocks[i] == p.snow_layer || blocks[i] == p.short_grass {
                            blocks[i] = p.air;
                        }
                    }
                }
            }
        }
        // Rive : la terre mise à nu au-dessus de l'eau redevient de l'herbe ; un lac de lave
        // est bordé de pierre
        for x in 0..16i32 {
            for z in 0..16i32 {
                for y in 0..BOX_H {
                    if inside(x, y, z) {
                        continue;
                    }
                    let i = at(x as usize, z as usize, y0 + y);
                    if lava {
                        let touches = [(1, 0, 0), (-1, 0, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                            .iter()
                            .any(|(dx, dy, dz)| inside(x + dx, y + dy, z + dz));
                        if touches
                            && (y < LIQUID_BELOW || rng.below(2) == 0)
                            && blocks[i] != p.air
                            && !is_liquid(blocks[i])
                        {
                            blocks[i] = p.stone;
                        }
                    } else if y >= LIQUID_BELOW && blocks[i] == p.dirt && inside(x, y + 1, z) {
                        blocks[i] = p.grass;
                    }
                }
            }
        }
        wet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_chunks_hold_a_lake_with_water_below_and_air_above() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let mut lakes = 0;
        for cx in -40..40 {
            for cz in -40..40 {
                let mut rng = Rng::new(mix(v.seed, cx as i64, cz as i64, 4_400));
                let lava = rng.below(LAVA_RARITY) == 0;
                if !lava && rng.below(WATER_RARITY) != 0 {
                    continue;
                }
                let col = v.generate(&p, cx, cz);
                // Un lac : de l'eau ou de la lave au-dessus du niveau de la mer, à l'air libre
                let found = (0..16).any(|x| {
                    (0..16).any(|z| {
                        (SEA_LEVEL + 2..MAX_Y).any(|y| {
                            let s = col.get(x, y, z);
                            (s == p.water || s == p.lava || s == p.ice)
                                && col.get(x, y + 1, z) == p.air
                        })
                    })
                });
                lakes += found as u32;
            }
        }
        assert!(lakes >= 20, "{} lacs sur 6 400 chunks", lakes);
    }
}
