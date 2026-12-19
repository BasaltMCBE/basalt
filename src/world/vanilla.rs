//! Terrain à la manière du jeu depuis la 1.18.
//!
//! Même principe que le générateur de Minecraft :
//! - cinq bruits de **climat** : continentalité (océans / terres), érosion (montagnes /
//!   plaines), étrangeté (d'où sortent pics et vallées), température et humidité ;
//! - la **hauteur** du relief découle de la continentalité, de l'érosion et des pics et
//!   vallées ; une densité 3D (bruit de base, « fromage » des montagnes) donne surplombs et
//!   falaises, calculée sur une grille de 4 × 8 × 4 blocs puis interpolée ;
//! - les **biomes** sont choisis d'après ces cinq valeurs, avec les tableaux du jeu
//!   (température × humidité pour les terres, les plateaux, les reliefs tourmentés, les pics,
//!   les pentes, les plages, les rivières, les marais), plus les biomes souterrains (grottes
//!   luxuriantes, grottes de stalactites, abîmes) ;
//! - **grottes** : cavités « fromage », galeries « spaghettis », boyaux « nouilles », lave
//!   tout en bas ;
//! - **surface** selon le biome (sable, grès, terre cuite des badlands, neige, glace,
//!   mycélium, boue, gravier, pierre sur les pentes raides…) ;
//! - **arbres** de chaque biome (chêne, bouleau, sapin, sapin géant, chêne noir, acacia,
//!   jungle, cerisier, palétuvier), fleurs, herbes, fougères, cactus, cannes à sucre,
//!   nénuphars, pics de glace ;
//! - **sous-sol** (voir `underground`) : aquifères, filons, minerais répartis comme dans le
//!   jeu, géodes d'améthyste, ravins, et décor des grottes luxuriantes, des grottes de
//!   concrétions et du deep dark.
//!
//! Les constantes ne sont pas celles du jeu : le terrain a la même allure, mais une graine
//! ne redonne pas le même monde que dans Minecraft.

use super::generator::{lerp, mix, Column, Palette, Perlin, Rng, SEA_LEVEL, SECTIONS};
use super::{MAX_Y, MIN_Y};

mod biomes;
mod lakes;
mod noise;
mod surface;
mod trees;
mod underground;
pub use biomes::*;
use noise::*;
pub use trees::*;
pub use underground::block_specs as underground_block_specs;

// --- Générateur ------------------------------------------------------------------------

thread_local! {
    /// Petit cache du climat aux coins de grille (graine, x, z) : les chunks voisins,
    /// les structures et `/locate` retombent souvent sur les mêmes coins.
    static GRID_CLIMATE: std::cell::RefCell<Vec<Option<(u64, i32, i32, Climate)>>> = std::cell::RefCell::new(vec![None; 1 << 13]);
}

pub struct Vanilla {
    seed: u64,
    temperature: Normal,
    humidity: Normal,
    continentalness: Normal,
    erosion: Normal,
    weirdness: Normal,
    shift: Normal,
    jagged: Normal,
    base: Octaves,
    cheese: Normal,
    spaghetti_a: Normal,
    spaghetti_b: Normal,
    spaghetti_rarity: Normal,
    noodle: Normal,
    noodle_a: Normal,
    noodle_b: Normal,
    entrances: Normal,
    surface: Normal,
    badlands_bands: Normal,
    patches: Normal,
    /// Bruits du sous-sol (aquifères, filons, géodes, décor des grottes)
    under: underground::Underground,
    /// Villages, temples et mines déjà calculés
    pub(super) structures: super::structures::PlanCache,
}

/// Taille des cellules de la grille de densité (comme dans le jeu).
/// Emprise d'une pièce rigide de structure (une maison de village) dont le terrain doit
/// épouser la base : rectangle au sol et hauteur du dernier bloc plein sous la pièce.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad {
    pub min: (i32, i32),
    pub max: (i32, i32),
    pub floor: i32,
}

/// Portée de l'adaptation du terrain autour d'une pièce (celle du jeu).
pub const BEARD: i32 = 12;

/// Pièces assez proches de cette colonne pour en modeler le sol : (distance horizontale au
/// carré jusqu'à l'emprise, hauteur du sol de la pièce).
pub fn column_pads(pads: &[Pad], x: i32, z: i32) -> Vec<(f64, i32)> {
    pads.iter()
        .filter_map(|p| {
            let dx = (p.min.0 - x).max(x - p.max.0).max(0);
            let dz = (p.min.1 - z).max(z - p.max.1).max(0);
            (dx <= BEARD && dz <= BEARD).then_some(((dx * dx + dz * dz) as f64, p.floor))
        })
        .collect()
}

/// Ce que les pièces proches ajoutent à la densité du terrain à cette hauteur, comme le
/// fait le jeu (« beard_thin » des villages) : de la matière sous le sol de la pièce, du
/// vide au-dessus, de moins en moins loin d'elle. Le relief vient ainsi mourir en douceur
/// au pied des maisons au lieu d'être entaillé.
pub fn beard(near: &[(f64, i32)], y: i32) -> f64 {
    let mut sum = 0.0;
    for &(d2, floor) in near {
        // Hauteur comptée depuis le premier bloc libre au-dessus du sol de la pièce
        let dy = y - (floor + 1);
        if !(-BEARD..BEARD).contains(&dy) {
            continue;
        }
        let e = dy as f64 + 0.5;
        let f = d2 + e * e;
        sum += 0.8 * (-e / (f / 2.0).sqrt() / 2.0) * (-f / 16.0).exp();
    }
    sum
}

/// Seuil des entrées de grottes : le bruit doit descendre sous son opposé pour ouvrir le sol
/// (0,37 dans le jeu ; un peu moins ici, où il n'y a ni ravins ni aquifères pour ouvrir le
/// sous-sol autrement : 1 % de la surface environ)
const ENTRANCE_BIAS: f64 = 0.345;
/// Seuils des biomes souterrains (ceux du jeu, 0,7 et 0,8, ramenés à l'étendue de nos
/// bruits, plus étroite : environ un dixième du sous-sol chacun, comme dans le jeu)
const LUSH_HUMIDITY: f64 = 0.28;
const DRIPSTONE_CONTINENTALNESS: f64 = 0.42;
const CELL_W: i32 = 4;
const CELL_H: i32 = 8;
const GRID_Y: usize = ((MAX_Y - MIN_Y + 1) / CELL_H) as usize + 1;

/// Forme du relief d'une colonne : hauteur de surface prévue, « raideur » (grande : relief
/// lisse ; petite : surplombs) et dentelure des sommets.
#[derive(Clone, Copy, Debug)]
struct Shape {
    height: f64,
    factor: f64,
    jagged: f64,
}

/// Interpolation linéaire par morceaux.
fn spline(x: f64, points: &[(f64, f64)]) -> f64 {
    if x <= points[0].0 {
        return points[0].1;
    }
    for w in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if x <= x1 {
            let t = (x - x0) / (x1 - x0);
            // Raccord adouci (comme les splines du jeu)
            let t = t * t * (3.0 - 2.0 * t);
            return y0 + (y1 - y0) * t;
        }
    }
    points[points.len() - 1].1
}

impl Vanilla {
    /// Générateur vanilla pour cette graine : tous les bruits sont tirés d'elle.
    pub fn new(seed: u64) -> Vanilla {
        Vanilla {
            seed,
            temperature: Normal::new(seed, 1, -10, &[1.5, 0.0, 1.0, 0.0, 0.0, 0.0]),
            humidity: Normal::new(seed, 2, -8, &[1.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
            continentalness: Normal::new(
                seed,
                3,
                -9,
                &[1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0],
            ),
            erosion: Normal::new(seed, 4, -9, &[1.0, 1.0, 0.0, 1.0, 1.0]),
            weirdness: Normal::new(seed, 5, -7, &[1.0, 2.0, 1.0, 0.0, 0.0, 0.0]),
            shift: Normal::new(seed, 6, -3, &[1.0, 1.0, 1.0, 0.0]),
            jagged: Normal::new(seed, 7, -9, &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
            base: Octaves::new(seed, 8, -7, &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
            cheese: Normal::new(seed, 9, -8, &[0.5, 1.0, 2.0, 1.0, 2.0, 1.0, 0.0, 2.0, 0.0]),
            spaghetti_a: Normal::new(seed, 10, -7, &[1.0]),
            spaghetti_b: Normal::new(seed, 11, -7, &[1.0]),
            spaghetti_rarity: Normal::new(seed, 12, -11, &[1.0]),
            noodle: Normal::new(seed, 13, -8, &[1.0]),
            noodle_a: Normal::new(seed, 14, -7, &[1.0]),
            noodle_b: Normal::new(seed, 15, -7, &[1.0]),
            entrances: Normal::new(seed, 16, -7, &[0.4, 0.5, 1.0]),
            surface: Normal::new(seed, 17, -6, &[1.0, 1.0, 1.0]),
            badlands_bands: Normal::new(seed, 18, -9, &[1.0]),
            patches: Normal::new(seed, 19, -5, &[1.0, 1.0]),
            under: underground::Underground::new(seed),
            structures: Default::default(),
        }
    }

    /// Graine du monde.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Biome de surface d'une colonne, sans calculer sa hauteur (rapide).
    /// Le deep dark s'étend-il sous cette colonne (vers y = -51) ?
    pub fn deep_dark_at(&self, x: i32, z: i32) -> bool {
        let c = self.blended_climate(x, z);
        c.erosion < -0.225 && c.continentalness > 0.0
    }

    /// Les grottes luxuriantes s'étendent-elles sous cette colonne (à plus de 18 blocs sous
    /// le relief) ? Même règle que `biome_at`.
    pub fn lush_caves_at(&self, x: i32, z: i32) -> bool {
        let c = self.blended_climate(x, z);
        c.humidity > LUSH_HUMIDITY && c.continentalness <= DRIPSTONE_CONTINENTALNESS
    }

    /// Biome de surface d'une colonne, comme la génération le calcule.
    pub fn surface_biome_at(&self, x: i32, z: i32) -> B {
        surface_biome(&self.blended_climate(x, z))
    }

    /// Climat à un coin de la grille du relief (x et z multiples de CELL_W), en cache.
    fn grid_climate(&self, x: i32, z: i32) -> Climate {
        let key = self.seed;
        let slot = ((x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663)) as u32 as usize)
            & ((1 << 13) - 1);
        if let Some(c) = GRID_CLIMATE.with(|g| match g.borrow()[slot] {
            Some((s, gx, gz, c)) if s == key && gx == x && gz == z => Some(c),
            _ => None,
        }) {
            return c;
        }
        let c = self.climate(x, z);
        GRID_CLIMATE.with(|g| g.borrow_mut()[slot] = Some((key, x, z, c)));
        c
    }

    /// Climat d'une colonne tel que la génération le voit : interpolé entre les coins de
    /// la grille (identique au bit près à celui de `generate`).
    fn blended_climate(&self, x: i32, z: i32) -> Climate {
        let (gx, gz) = (x.div_euclid(CELL_W) * CELL_W, z.div_euclid(CELL_W) * CELL_W);
        let (fx, fz) = (
            (x - gx) as f64 / CELL_W as f64,
            (z - gz) as f64 / CELL_W as f64,
        );
        blend(
            &self.grid_climate(gx, gz),
            &self.grid_climate(gx, gz + CELL_W),
            &self.grid_climate(gx + CELL_W, gz),
            &self.grid_climate(gx + CELL_W, gz + CELL_W),
            fx,
            fz,
        )
    }

    /// Climat exact en un point (les colonnes du chunk utilisent la version interpolée).
    fn climate(&self, x: i32, z: i32) -> Climate {
        // Décalage des coordonnées (comme le jeu) : des frontières moins régulières
        let (fx, fz) = (x as f64, z as f64);
        let sx = fx + self.shift.sample(fx * 0.25, 0.0, fz * 0.25) * 4.0;
        let sz = fz + self.shift.sample(fz * 0.25, fx * 0.25, 0.0) * 4.0;
        let (qx, qz) = (sx * 0.25, sz * 0.25);
        Climate {
            temperature: self.temperature.sample(qx, 0.0, qz),
            humidity: self.humidity.sample(qx, 0.0, qz),
            continentalness: self.continentalness.sample(qx, 0.0, qz),
            erosion: self.erosion.sample(qx, 0.0, qz),
            weirdness: self.weirdness.sample(qx, 0.0, qz),
        }
    }

    /// Forme du relief d'après le climat.
    fn shape(&self, c: &Climate, x: i32, z: i32) -> Shape {
        let cont = c.continentalness;
        let e = c.erosion;
        let pv = c.peaks_valleys();
        // Hauteur de base selon la distance à la côte
        let base = spline(
            cont,
            &[
                (-1.2, 30.0),
                (-1.05, 42.0),
                (-0.455, 34.0),
                (-0.42, 44.0),
                (-0.19, 50.0),
                (-0.16, 61.0),
                (-0.11, 64.0),
                (0.03, 66.0),
                (0.3, 72.0),
                (0.6, 80.0),
                (1.0, 86.0),
            ],
        );
        let inland = spline(cont, &[(-0.2, 0.0), (-0.11, 0.25), (0.03, 0.6), (0.3, 1.0)]);
        // Montagnes : peu d'érosion et pics hauts, loin des côtes
        let rugged = spline(
            e,
            &[
                (-0.8, 1.0),
                (-0.375, 0.65),
                (-0.2225, 0.3),
                (0.05, 0.12),
                (0.45, 0.0),
            ],
        );
        let peaks = spline(
            pv,
            &[
                (-1.0, -0.6),
                (-0.85, -0.45),
                (-0.6, -0.05),
                (0.2, 0.25),
                (0.7, 0.75),
                (1.0, 1.0),
            ],
        );
        let mut height = base + inland * (peaks * (8.0 + rugged * 150.0) + rugged * 25.0);
        // Vallées : rivières creusées juste sous le niveau de la mer
        if pv < -0.6 && cont > -0.19 {
            let depth = ((-0.6 - pv) / 0.25).clamp(0.0, 1.0);
            let river = SEA_LEVEL as f64 - 3.0 - (1.0 - rugged) * 2.0;
            if height > river {
                height = lerp(depth * (1.0 - rugged * 0.7), height, river);
            }
        }
        // Plateaux : terres loin des côtes et moyennement érodées
        if cont > 0.3 && (-0.375..0.05).contains(&e) && pv > -0.6 {
            height += 20.0
                * spline(cont, &[(0.3, 0.0), (0.6, 1.0)])
                * spline(e, &[(-0.375, 1.0), (0.05, 0.0)]);
        }
        // Marais : très érodé, tout près du niveau de la mer
        if e > 0.55 && cont > -0.11 {
            height = lerp(
                spline(e, &[(0.55, 0.0), (0.7, 1.0)]),
                height,
                SEA_LEVEL as f64 + 0.5,
            );
        }
        let factor = 2.0 + 5.0 * (1.0 - rugged * inland);
        let jagged = if pv > 0.4 && rugged > 0.6 {
            (pv - 0.4)
                * rugged
                * 30.0
                * self
                    .jagged
                    .sample(x as f64 * 1500.0 / 4096.0, 0.0, z as f64 * 1500.0 / 4096.0)
                    .abs()
        } else {
            0.0
        };
        Shape {
            height: height.clamp((MIN_Y + 8) as f64, (MAX_Y - 30) as f64),
            factor,
            jagged,
        }
    }

    /// Densité du relief (positive : plein), sans les grottes.
    fn terrain_density(&self, s: &Shape, x: i32, y: i32, z: i32) -> f64 {
        let depth = (s.height + s.jagged - y as f64) / 128.0;
        let mut d = depth * s.factor;
        if d < 0.0 {
            d *= 0.25;
        }
        d *= 4.0;
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        d + self.base.sample(fx / 3.0, fy / 6.0, fz / 3.0) * 0.18
    }

    /// Cette case est-elle (à peu près) dans une grotte ? `top` : hauteur du sol de la colonne.
    /// Sert aux structures souterraines, qui posent un plancher au-dessus du vide.
    pub(crate) fn hollow(&self, x: i32, y: i32, z: i32, top: i32) -> bool {
        self.caves(x, y, z, (top - y) as f64) < 0.03
    }

    /// Une grotte perce-t-elle la surface dans cette colonne (ou juste à côté) ? `top` : le sol
    /// prévu par le relief.
    fn opens_at(&self, x: i32, z: i32, top: i32) -> bool {
        if top < SEA_LEVEL + 3 {
            return false;
        }
        [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2)]
            .iter()
            .any(|(dx, dz)| {
                [1, 3, 6]
                    .iter()
                    .any(|d| self.caves(x + dx, top - d, z + dz, *d as f64) < 0.04)
            })
    }

    /// Valeur des grottes (négative : vide). `depth` : profondeur sous le relief prévu.
    fn caves(&self, x: i32, y: i32, z: i32, depth: f64) -> f64 {
        if y < MIN_Y + 6 {
            return 1.0;
        }
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        let mut open: f64 = 1.0;
        // Entrées : de grandes ouvertures qui percent la surface et descendent rejoindre les
        // grottes (le bruit « cave_entrance » du jeu : plus larges en profondeur, où s'ajoute
        // jusqu'à 0,3 entre y = 30 et y = -10). Sans elles, aucune grotte ne se voyait d'en haut.
        // (la bouche est plus étroite que la grotte : le seuil se durcit dans les huit derniers blocs)
        let mouth = ((8.0 - depth) / 8.0).clamp(0.0, 1.0) * 0.12;
        // (un grain plus fin par-dessus : sans lui, les parois sont des pentes trop régulières)
        let rough = self.noodle_a.sample(fx * 7.0, fy * 5.0, fz * 7.0) * 0.07;
        let entrance = ENTRANCE_BIAS
            + self.entrances.sample(fx * 0.75, fy * 0.5, fz * 0.75)
            + ((30.0 - fy) / 40.0).clamp(0.0, 1.0) * 0.3
            + rough
            + mouth;
        open = open.min(entrance);
        // Grandes cavités (« fromage »), seulement en profondeur
        if depth > 10.0 {
            let fade = ((depth - 10.0) / 20.0).min(1.0);
            open = open.min(0.34 - self.cheese.sample(fx, fy * 0.8, fz) * fade);
        }
        // Galeries (« spaghettis ») : là où deux bruits passent tous deux par zéro. Près de la
        // surface, seulement là où le bruit des entrées le permet.
        let rarity = 0.75 + self.spaghetti_rarity.sample(fx * 2.0, fy, fz * 2.0).abs() * 0.5;
        let a = self
            .spaghetti_a
            .sample(fx / rarity, fy / rarity, fz / rarity);
        let b = self
            .spaghetti_b
            .sample(fx / rarity, fy / rarity, fz / rarity);
        let spaghetti = a.abs().max(b.abs()) - 0.085;
        if depth > 8.0 || self.entrances.sample(fx, fy, fz) > 0.1 {
            open = open.min(spaghetti);
        }
        // (les deux blocs sous la surface ne s'ouvrent que par une entrée ou une galerie)
        // Boyaux étroits (« nouilles »), entre y = -60 et 64
        if (-60..=64).contains(&y) && depth > 8.0 && self.noodle.sample(fx, fy, fz) > 0.0 {
            let n = self
                .noodle_a
                .sample(fx * 2.0, fy * 2.0, fz * 2.0)
                .abs()
                .max(self.noodle_b.sample(fx * 2.0, fy * 2.0, fz * 2.0).abs())
                - 0.04;
            open = open.min(n);
        }
        open
    }

    /// Biome d'une position (les biomes souterrains apparaissent sous le relief).
    fn biome_at(&self, c: &Climate, y: i32, surface: i32) -> B {
        let below = surface - y;
        if below > 18 {
            if c.erosion < -0.225 && y < -16 && c.continentalness > 0.0 {
                return B::DeepDark;
            }
            if c.continentalness > DRIPSTONE_CONTINENTALNESS {
                return B::DripstoneCaves;
            }
            if c.humidity > LUSH_HUMIDITY {
                return B::LushCaves;
            }
        }
        surface_biome(c)
    }

    /// Hauteur réelle du sol d'une colonne (dernier bloc plein du relief, grottes exclues),
    /// calculée comme dans `generate` : même grille, même interpolation.
    pub(crate) fn column_top_with(&self, x: i32, z: i32, pads: &[Pad]) -> i32 {
        let near = column_pads(pads, x, z);
        if near.is_empty() {
            return self.column_top(x, z);
        }
        let (gx0, gz0) = (x.div_euclid(CELL_W) * CELL_W, z.div_euclid(CELL_W) * CELL_W);
        let (fx, fz) = (
            (x - gx0) as f64 / CELL_W as f64,
            (z - gz0) as f64 / CELL_W as f64,
        );
        const OFFSETS: [(i32, i32); 4] = [(0, 0), (CELL_W, 0), (0, CELL_W), (CELL_W, CELL_W)];
        let corners: [Shape; 4] = OFFSETS.map(|(dx, dz)| {
            let (cx, cz) = (gx0 + dx, gz0 + dz);
            self.shape(&self.grid_climate(cx, cz), cx, cz)
        });
        let top_guess = corners
            .iter()
            .map(|s| s.height + s.jagged)
            .fold(0.0f64, f64::max) as i32
            + 48;
        let mut grid: Vec<Option<f64>> = vec![None; GRID_Y];
        let mut density = |gy: usize| -> f64 {
            if let Some(d) = grid[gy] {
                return d;
            }
            let y = MIN_Y + gy as i32 * CELL_H;
            let d: [f64; 4] = std::array::from_fn(|k| {
                self.terrain_density(&corners[k], gx0 + OFFSETS[k].0, y, gz0 + OFFSETS[k].1)
            });
            let v = lerp(fz, lerp(fx, d[0], d[1]), lerp(fx, d[2], d[3]));
            grid[gy] = Some(v);
            v
        };
        for y in (MIN_Y + 1..=top_guess.min(MAX_Y)).rev() {
            let gy = ((y - MIN_Y) / CELL_H) as usize;
            let fy = ((y - MIN_Y) % CELL_H) as f64 / CELL_H as f64;
            let (a, b) = (density(gy), density((gy + 1).min(GRID_Y - 1)));
            if lerp(fy, a, b) + beard(&near, y) > 0.0 {
                return y;
            }
        }
        MIN_Y
    }

    /// Hauteur du relief naturel d'une colonne, sans l'adaptation autour des structures.
    fn column_top(&self, x: i32, z: i32) -> i32 {
        let (gx0, gz0) = (x.div_euclid(CELL_W) * CELL_W, z.div_euclid(CELL_W) * CELL_W);
        let (fx, fz) = (
            (x - gx0) as f64 / CELL_W as f64,
            (z - gz0) as f64 / CELL_W as f64,
        );
        const OFFSETS: [(i32, i32); 4] = [(0, 0), (CELL_W, 0), (0, CELL_W), (CELL_W, CELL_W)];
        let corners: [Shape; 4] = OFFSETS.map(|(dx, dz)| {
            let (cx, cz) = (gx0 + dx, gz0 + dz);
            self.shape(&self.grid_climate(cx, cz), cx, cz)
        });
        let top_guess = corners
            .iter()
            .map(|s| s.height + s.jagged)
            .fold(0.0f64, f64::max) as i32
            + 48;
        let start = (top_guess.min(MAX_Y) - MIN_Y) / CELL_H + 1;
        let density = |gy: i32| {
            let y = MIN_Y + gy * CELL_H;
            let d: [f64; 4] = std::array::from_fn(|k| {
                self.terrain_density(&corners[k], gx0 + OFFSETS[k].0, y, gz0 + OFFSETS[k].1)
            });
            lerp(fz, lerp(fx, d[0], d[1]), lerp(fx, d[2], d[3]))
        };
        let mut gy = start.min(GRID_Y as i32 - 1);
        let mut upper = density(gy);
        while gy > 0 {
            let lower = density(gy - 1);
            if lower > 0.0 {
                // Le sol est dans cette cellule : on cherche le bloc exact
                for dy in (0..CELL_H).rev() {
                    let t = dy as f64 / CELL_H as f64;
                    if lerp(t, lower, upper) > 0.0 {
                        return MIN_Y + (gy - 1) * CELL_H + dy;
                    }
                }
            }
            upper = lower;
            gy -= 1;
        }
        MIN_Y
    }

    /// Hauteur du sol et biome de surface d'une colonne.
    pub fn surface(&self, x: i32, z: i32) -> (i32, B) {
        (self.column_top(x, z), self.surface_biome_at(x, z))
    }

    /// Point d'apparition : terre ferme ni enneigée ni montagneuse, près de l'origine.
    pub fn spawn(&self) -> (i32, i32, i32) {
        for r in 0..96i32 {
            for (dx, dz) in ring(r) {
                let (x, z) = (dx * 16 + 8, dz * 16 + 8);
                let biome = self.surface_biome_at(x, z);
                if biome.ocean()
                    || matches!(
                        biome,
                        B::River
                            | B::FrozenRiver
                            | B::JaggedPeaks
                            | B::FrozenPeaks
                            | B::StonyPeaks
                            | B::Swamp
                            | B::MangroveSwamp
                    )
                {
                    continue;
                }
                let y = self.column_top(x, z);
                if y > SEA_LEVEL && y < SEA_LEVEL + 60 {
                    return (x, y, z);
                }
            }
        }
        (0, self.column_top(0, 0).max(SEA_LEVEL), 0)
    }

    /// Génère un chunk.
    pub fn generate(&self, p: &Palette, cx: i32, cz: i32) -> Column {
        let (bx, bz) = (cx * 16, cz * 16);
        let height = (MAX_Y - MIN_Y + 1) as usize;
        let at = |x: usize, z: usize, y: i32| (x * 16 + z) * height + (y - MIN_Y) as usize;
        let mut blocks = vec![p.air; 16 * 16 * height];
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.air);

        // 1. Climat et forme du relief aux coins de la grille (5 × 5 colonnes)
        let mut shapes = [[Shape {
            height: 0.0,
            factor: 1.0,
            jagged: 0.0,
        }; 5]; 5];
        let mut corner_climate = [[Climate {
            temperature: 0.0,
            humidity: 0.0,
            continentalness: 0.0,
            erosion: 0.0,
            weirdness: 0.0,
        }; 5]; 5];
        for (i, row) in shapes.iter_mut().enumerate() {
            for (j, s) in row.iter_mut().enumerate() {
                let (x, z) = (bx + i as i32 * CELL_W, bz + j as i32 * CELL_W);
                let c = self.grid_climate(x, z);
                corner_climate[i][j] = c;
                *s = self.shape(&c, x, z);
            }
        }
        // Climat d'une colonne : interpolé entre les coins de la grille (déjà calculés pour
        // le relief) plutôt que recalculé 256 fois ; les frontières de biomes restent
        // douces, au bloc près
        let climate_at = |x: usize, z: usize| -> Climate {
            let (i, j) = (x / 4, z / 4);
            let (fx, fz) = ((x % 4) as f64 / 4.0, (z % 4) as f64 / 4.0);
            blend(
                &corner_climate[i][j],
                &corner_climate[i][j + 1],
                &corner_climate[i + 1][j],
                &corner_climate[i + 1][j + 1],
                fx,
                fz,
            )
        };
        // 2. Densité du relief et des grottes sur la grille, puis interpolée bloc par bloc
        let mut terrain = vec![0f64; 25 * GRID_Y];
        let mut caves = vec![0f64; 25 * GRID_Y];
        let top_cell = shapes
            .iter()
            .flatten()
            .map(|s| s.height + s.jagged)
            .fold(0.0f64, f64::max) as i32
            + 48;
        let top_gy = (((top_cell.min(MAX_Y) - MIN_Y) / CELL_H) as usize + 1).min(GRID_Y - 1);
        for i in 0..5 {
            for j in 0..5 {
                let s = shapes[i][j];
                let (x, z) = (bx + i as i32 * CELL_W, bz + j as i32 * CELL_W);
                for gy in 0..GRID_Y {
                    let y = MIN_Y + gy as i32 * CELL_H;
                    let k = (i * 5 + j) * GRID_Y + gy;
                    if gy > top_gy {
                        terrain[k] = -1.0;
                        caves[k] = 1.0;
                        continue;
                    }
                    terrain[k] = self.terrain_density(&s, x, y, z);
                    caves[k] = self.caves(x, y, z, s.height - y as f64);
                }
            }
        }
        // Densités d'une colonne aux hauteurs de la grille (interpolées en x et z une seule
        // fois), puis le long de y pour chaque bloc : même résultat qu'une interpolation
        // trilinéaire complète, environ huit fois moins de calcul
        let column_of = |grid: &[f64], x: usize, z: usize, out: &mut [f64; GRID_Y]| {
            let (i, fx) = (x / 4, (x % 4) as f64 / 4.0);
            let (j, fz) = (z / 4, (z % 4) as f64 / 4.0);
            let (c00, c01, c10, c11) = (
                (i * 5 + j) * GRID_Y,
                (i * 5 + j + 1) * GRID_Y,
                ((i + 1) * 5 + j) * GRID_Y,
                ((i + 1) * 5 + j + 1) * GRID_Y,
            );
            for gy in 0..GRID_Y {
                out[gy] = lerp(
                    fx,
                    lerp(fz, grid[c00 + gy], grid[c01 + gy]),
                    lerp(fz, grid[c10 + gy], grid[c11 + gy]),
                );
            }
        };
        let along = |col: &[f64; GRID_Y], y: i32| -> f64 {
            let gy = ((y - MIN_Y) / CELL_H) as usize;
            let fy = ((y - MIN_Y) % CELL_H) as f64 / CELL_H as f64;
            lerp(fy, col[gy], col[(gy + 1).min(GRID_Y - 1)])
        };
        let mut terrain_col = [0f64; GRID_Y];
        let mut caves_col = [0f64; GRID_Y];

        // Maisons de structures proches : le relief épouse leur base (comme dans le jeu)
        let pads: Vec<Pad> = super::structures::near(self, p, &self.structures, cx, cz)
            .iter()
            .flat_map(|plan| plan.pads().iter().copied())
            .filter(|pad| {
                pad.max.0 >= bx - BEARD
                    && pad.min.0 <= bx + 15 + BEARD
                    && pad.max.1 >= bz - BEARD
                    && pad.min.1 <= bz + 15 + BEARD
            })
            .collect();

        // 3. Roche, eau et lave ; sommet du relief de chaque colonne
        let mut tops = [[MIN_Y; 16]; 16];
        // Colonnes percées par une entrée de grotte : de combien leur sol est descendu
        let mut drops = [[0i32; 16]; 16];
        let mut climates = vec![
            Climate {
                temperature: 0.0,
                humidity: 0.0,
                continentalness: 0.0,
                erosion: 0.0,
                weirdness: 0.0
            };
            256
        ];
        let mut biomes = [[B::Plains; 16]; 16];
        let mut rng = Rng::new(mix(self.seed, cx as i64, cz as i64, 500));
        let mut aquifer = underground::Aquifer::new(self);
        let veins = underground::Veins::new(self, bx, bz);
        // Liquides des nappes, pour vérifier ensuite qu'aucun ne touche le vide
        let mut pooled: Vec<(usize, i32, usize)> = Vec::new();
        for x in 0..16usize {
            for z in 0..16usize {
                let c = climate_at(x, z);
                climates[x * 16 + z] = c;
                biomes[x][z] = surface_biome(&c);
                column_of(&terrain, x, z, &mut terrain_col);
                column_of(&caves, x, z, &mut caves_col);
                let shaped = if pads.is_empty() {
                    Vec::new()
                } else {
                    column_pads(&pads, bx + x as i32, bz + z as i32)
                };
                let mut top = MIN_Y;
                for y in (MIN_Y..=MAX_Y.min(top_cell)).rev() {
                    if along(&terrain_col, y) + beard(&shaped, y) > 0.0 {
                        top = y;
                        break;
                    }
                }
                let under_sea = top < SEA_LEVEL;
                // Une grotte ne perce la surface que sur la terre ferme, au-dessus du niveau de
                // la mer (sinon elle s'ouvrirait sur l'eau d'à côté sans se remplir), et pas
                // sous une structure
                let may_breach = shaped.is_empty() && top >= SEA_LEVEL + 3;
                for y in MIN_Y..=top {
                    let solid = along(&terrain_col, y) + beard(&shaped, y) > 0.0;
                    let shallow = y > top - 8;
                    let cave = along(&caves_col, y) < 0.0
                        && !(under_sea && y > top - 5)
                        && (!shallow || (may_breach && y > SEA_LEVEL + 1));
                    let rock = |rng: &mut Rng| {
                        if y < 0 || (y < 8 && (rng.below(8) as i32) > y) {
                            p.deepslate
                        } else {
                            p.stone
                        }
                    };
                    let block =
                        if y == MIN_Y || (y < MIN_Y + 5 && (rng.below(5) as i32) >= y - MIN_Y) {
                            p.bedrock
                        } else if !solid || cave {
                            if y < underground::LAVA_LEVEL {
                                p.lava
                            } else if !solid && y <= SEA_LEVEL && !cave {
                                p.water
                            } else if cave && y <= SEA_LEVEL.max(top - 12) {
                                // Grottes : nappes d'eau ou de lave, ou parois entre deux nappes
                                match aquifer.fill(bx + x as i32, y, bz + z as i32) {
                                    underground::Fill::Air => p.air,
                                    underground::Fill::Water => {
                                        pooled.push((x, y, z));
                                        p.water
                                    }
                                    underground::Fill::Lava => {
                                        pooled.push((x, y, z));
                                        p.lava
                                    }
                                    underground::Fill::Barrier => rock(&mut rng),
                                }
                            } else {
                                p.air
                            }
                        } else {
                            let base = rock(&mut rng);
                            veins
                                .block(self, p, x, y, z, bx + x as i32, bz + z as i32)
                                .unwrap_or(base)
                        };
                    blocks[at(x, z, y)] = block;
                }
                for y in (top + 1)..=SEA_LEVEL {
                    blocks[at(x, z, y)] = p.water;
                }
                // Surface percée par une grotte : le sol de la colonne est le fond de
                // l'ouverture (herbe, neige et arbres s'y posent), s'il n'est pas trop bas
                if may_breach && blocks[at(x, z, top)] == p.air {
                    if let Some(floor) = ((top - 24).max(SEA_LEVEL + 1)..top)
                        .rev()
                        .find(|y| blocks[at(x, z, *y)] != p.air)
                    {
                        drops[x][z] = top - floor;
                        top = floor;
                    }
                }
                tops[x][z] = top;
            }
        }

        // Nappe qui touche une grotte sèche (au-dessous, ou à côté) : le liquide coulerait ;
        // il devient de la roche, comme les parois que le jeu laisse entre deux nappes
        for _ in 0..2 {
            let mut changed = false;
            for &(x, y, z) in &pooled {
                let i = at(x, z, y);
                if blocks[i] != p.water && blocks[i] != p.lava {
                    continue;
                }
                // (la lave contre l'eau ferait de l'obsidienne : séparées aussi)
                let other = if blocks[i] == p.lava { p.water } else { p.lava };
                let open = blocks[at(x, z, y - 1)] == p.air
                    || [
                        (0i32, -1i32, 0i32),
                        (0, 1, 0),
                        (1, 0, 0),
                        (-1, 0, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                    ]
                    .iter()
                    .any(|(dx, dy, dz)| {
                        let (nx, ny, nz) = (x as i32 + dx, y + dy, z as i32 + dz);
                        (0..16).contains(&nx) && (0..16).contains(&nz) && ny <= MAX_Y && {
                            let b = blocks[at(nx as usize, nz as usize, ny)];
                            (b == p.air && *dy == 0) || b == other
                        }
                    });
                if open {
                    blocks[i] = if y < 0 { p.deepslate } else { p.stone };
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 4. Surface selon le biome
        for x in 0..16usize {
            for z in 0..16usize {
                let top = tops[x][z];
                let biome = biomes[x][z];
                let (wx, wz) = (bx + x as i32, bz + z as i32);
                let noise = self.surface.sample(wx as f64, 0.0, wz as f64);
                let depth = (3.0 + noise * 2.0 + 0.5).max(1.0) as i32;
                // Pente : écart de hauteur avec les voisins (dans le chunk)
                let neighbour = |dx: i32, dz: i32| {
                    let (nx, nz) = (x as i32 + dx, z as i32 + dz);
                    if (0..16).contains(&nx) && (0..16).contains(&nz) {
                        tops[nx as usize][nz as usize]
                    } else {
                        top
                    }
                };
                let steep = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .map(|(dx, dz)| (neighbour(*dx * 2, *dz * 2) - top).abs())
                    .max()
                    .unwrap_or(0)
                    >= 4;
                let underwater = top < SEA_LEVEL;
                let (top_block, filler, under) =
                    self.surface_blocks(p, biome, underwater, steep, top, noise, wx, wz);
                // Dans une entrée de grotte, la terre ne descend pas le long des parois : une
                // mince couche près de la surface, puis la roche nue, comme dans le jeu
                let drop = drops[x][z];
                let depth = if drop > 0 { 1 } else { depth };
                let mut d = 0;
                let mut y = top;
                while drop <= 5 && y > MIN_Y + 1 && d < depth + if drop > 0 { 0 } else { 4 } {
                    let i = at(x, z, y);
                    let current = blocks[i];
                    if current != p.stone && current != p.deepslate {
                        if current == p.air || current == p.water || current == p.lava {
                            break; // grotte sous la surface : la suite reste de la roche
                        }
                        y -= 1;
                        continue;
                    }
                    blocks[i] = if d == 0 {
                        top_block
                    } else if d <= depth {
                        filler
                    } else {
                        under
                    };
                    if biome.badlands() && d > 0 && top >= SEA_LEVEL - 4 {
                        blocks[i] = self.terracotta(p, y, wx, wz);
                    }
                    d += 1;
                    y -= 1;
                }
                // Badlands : bandes de terre cuite sur toute la hauteur des falaises
                if biome.badlands() && top > SEA_LEVEL {
                    for y in (SEA_LEVEL - 4)..(top - 3) {
                        let i = at(x, z, y);
                        if blocks[i] == p.stone {
                            blocks[i] = self.terracotta(p, y, wx, wz);
                        }
                    }
                }
                // Neige et glace dans les biomes froids
                if biome.snowy() && top < MAX_Y {
                    if top < SEA_LEVEL {
                        blocks[at(x, z, SEA_LEVEL)] = p.ice;
                    } else if drop <= 5
                        && blocks[at(x, z, top)] != p.snow
                        && blocks[at(x, z, top)] != named("packed_ice")
                        && blocks[at(x, z, top)] != named("powder_snow")
                    {
                        blocks[at(x, z, top + 1)] = p.snow_layer;
                    }
                }
            }
        }

        // 5. Ravins, puis roches et minerais, géodes et décor des grottes (comme le jeu :
        // les creusements avant les gisements)
        let ravines = self.ravines(cx, cz);
        if self.carve_ravines(p, &mut blocks, &at, cx, cz, &mut aquifer, &ravines) {
            // Sol entaillé par un ravin : le nouveau sol de la colonne est son fond
            for x in 0..16usize {
                for z in 0..16usize {
                    let top = tops[x][z];
                    if blocks[at(x, z, top)] != p.air && blocks[at(x, z, top)] != p.water {
                        continue;
                    }
                    if top < MAX_Y && blocks[at(x, z, top + 1)] == p.snow_layer {
                        blocks[at(x, z, top + 1)] = p.air;
                    }
                    if let Some(floor) = (MIN_Y..top)
                        .rev()
                        .find(|y| blocks[at(x, z, *y)] != p.air && blocks[at(x, z, *y)] != p.water)
                    {
                        tops[x][z] = floor;
                    }
                }
            }
        }
        let highest = tops.iter().flatten().copied().max().unwrap_or(MIN_Y);
        self.deposit_ores(p, &mut blocks, &at, cx, cz, highest);
        self.place_geodes(p, &mut blocks, &at, cx, cz);
        self.decorate_caves(p, &mut blocks, &at, cx, cz, &tops, &climates);
        // Lacs de surface (un chunk sur quelques dizaines), loin des structures
        let lake_ok = super::structures::near(self, p, &self.structures, cx, cz)
            .iter()
            .all(|plan| !plan.blocks_tree(bx + 8, bz + 8));
        let lake = if lake_ok {
            self.place_lakes(p, &mut blocks, &at, cx, cz, &tops, &biomes)
        } else {
            [[false; 16]; 16]
        };

        // 6. Arbres et végétation : ceux des chunks voisins qui débordent ici aussi
        for ncx in (cx - 1)..=(cx + 1) {
            for ncz in (cz - 1)..=(cz + 1) {
                let own = if (ncx, ncz) == (cx, cz) {
                    Some((&tops, &biomes))
                } else {
                    None
                };
                // Les structures proches du chunk de l'arbre : un arbre qui les gênerait n'est
                // pas dessiné (dans tous les chunks à la fois, puisque tous font ce calcul)
                let plans = super::structures::near(self, p, &self.structures, ncx, ncz);
                let plant_pads: Vec<Pad> = plans
                    .iter()
                    .flat_map(|plan| plan.pads().iter().copied())
                    .collect();
                for plant in self.plants(ncx, ncz, own, &plant_pads) {
                    if plans.iter().any(|plan| plan.blocks_tree(plant.x, plant.z)) {
                        continue;
                    }
                    // (pas d'arbre planté dans un lac ; ceux des voisins n'ont pas leur pied ici)
                    if (ncx, ncz) == (cx, cz)
                        && lake[(plant.x - bx) as usize & 15][(plant.z - bz) as usize & 15]
                    {
                        continue;
                    }
                    plant.paint(&mut blocks, at, bx, bz, p);
                }
            }
        }
        // Plantes basses de ce chunk (herbes, fleurs, champignons…) et fonds marins
        let mut plants = Rng::new(mix(self.seed, cx as i64, cz as i64, 600));
        let corals = ["tube", "brain", "bubble", "fire", "horn"];
        for x in 0..16usize {
            for z in 0..16usize {
                let top = tops[x][z];
                if top + 2 > MAX_Y {
                    continue;
                }
                let biome = biomes[x][z];
                let ground = blocks[at(x, z, top)];
                if top < SEA_LEVEL {
                    // Nénuphars à la surface des marais
                    let surface = at(x, z, SEA_LEVEL + 1);
                    if matches!(biome, B::Swamp | B::MangroveSwamp)
                        && plants.below(10) == 0
                        && blocks[surface] == p.air
                    {
                        blocks[surface] = named("waterlily");
                    }
                    if blocks[at(x, z, top + 1)] != p.water {
                        continue;
                    }
                    let depth = SEA_LEVEL - top;
                    let (wx, wz) = (bx + x as i32, bz + z as i32);
                    let roll = plants.below(1000);
                    let warm = biome == B::WarmOcean;
                    // Récifs de corail des océans chauds : buttes de blocs de corail, coraux et
                    // gorgones au sommet, cornichons de mer
                    let reef = warm
                        && depth >= 4
                        && self.patches.sample(wx as f64 * 0.8, 50.0, wz as f64 * 0.8) > 0.05;
                    if reef {
                        let kind = corals
                            [(mix(self.seed, wx as i64 / 3, wz as i64 / 3, 800) % 5) as usize];
                        let height = 1 + plants.below(3) as i32;
                        for dy in 1..=height {
                            blocks[at(x, z, top + dy)] = named(&format!("{}_coral_block", kind));
                        }
                        let crown = top + height + 1;
                        if crown < SEA_LEVEL {
                            let r = plants.below(10);
                            let deco = if r < 4 {
                                Some(format!("{}_coral", corals[plants.below(5) as usize]))
                            } else if r < 7 {
                                Some(format!("{}_coral_fan", corals[plants.below(5) as usize]))
                            } else if r < 8 {
                                Some("sea_pickle[cluster_count=3]".to_string())
                            } else {
                                None
                            };
                            if let Some(d) = deco {
                                blocks[at(x, z, crown)] = named(&d);
                            }
                        }
                        continue;
                    }
                    let kelp_ok = matches!(
                        biome,
                        B::Ocean
                            | B::DeepOcean
                            | B::ColdOcean
                            | B::DeepColdOcean
                            | B::LukewarmOcean
                            | B::DeepLukewarmOcean
                    );
                    if kelp_ok && depth >= 4 && roll < 90 {
                        // Laminaires : une colonne qui monte presque jusqu'à la surface
                        let height = (2 + plants.below((depth - 2) as u32) as i32).min(depth - 1);
                        for dy in 1..=height {
                            blocks[at(x, z, top + dy)] = named("kelp");
                        }
                    } else if roll < if warm { 450 } else { 300 } {
                        // Herbes marines, parfois hautes (deux blocs)
                        if depth >= 3 && plants.below(4) == 0 {
                            blocks[at(x, z, top + 1)] =
                                named("seagrass[sea_grass_type=double_bot]");
                            blocks[at(x, z, top + 2)] =
                                named("seagrass[sea_grass_type=double_top]");
                        } else {
                            blocks[at(x, z, top + 1)] = named("seagrass");
                        }
                    } else if (warm || biome == B::LukewarmOcean) && roll < 320 {
                        blocks[at(x, z, top + 1)] = named("sea_pickle[cluster_count=1]");
                    } else if matches!(
                        biome,
                        B::DeepOcean | B::DeepColdOcean | B::DeepLukewarmOcean
                    ) && roll < 304
                        && (ground == p.gravel || ground == p.sand)
                    {
                        blocks[at(x, z, top)] = named("magma");
                    }
                    continue;
                }
                if blocks[at(x, z, top + 1)] != p.air || lake[x][z] {
                    continue;
                }
                let roll = plants.below(1000);
                if let Some(block) = self.ground_plant(p, biome, ground, roll, &mut plants) {
                    blocks[at(x, z, top + 1)] = block;
                    if block == p.cactus || block == named("reeds") {
                        let tall = 1 + plants.below(3) as i32;
                        for dy in 2..=tall {
                            if top + dy <= MAX_Y && blocks[at(x, z, top + dy)] == p.air {
                                blocks[at(x, z, top + dy)] = block;
                            }
                        }
                        // Fleur de cactus, parfois, au sommet
                        if block == p.cactus
                            && plants.below(6) == 0
                            && top + tall < MAX_Y
                            && blocks[at(x, z, top + tall + 1)] == p.air
                        {
                            blocks[at(x, z, top + tall + 1)] = named("cactus_flower");
                        }
                    }
                }
            }
        }
        // Icebergs des océans gelés
        if matches!(biomes[8][8], B::FrozenOcean | B::DeepFrozenOcean) && plants.below(6) == 0 {
            let (packed, blue) = (named("packed_ice"), named("blue_ice"));
            let up = 4 + plants.below(10) as i32;
            for dy in -6..=up {
                let r = if dy <= 0 {
                    6 + dy / 2
                } else {
                    (6 * (up - dy) / up).max(0)
                };
                for dx in -r..=r {
                    for dz in -r..=r {
                        if dx * dx + dz * dz > r * r {
                            continue;
                        }
                        let (x, z, y) = ((8 + dx) as usize, (8 + dz) as usize, SEA_LEVEL + dy);
                        let i = at(x, z, y);
                        if blocks[i] == p.water || blocks[i] == p.air || blocks[i] == p.ice {
                            blocks[i] = if dx * dx + dz * dz < 2 && dy < 2 && plants.below(3) == 0 {
                                blue
                            } else {
                                packed
                            };
                        }
                    }
                }
            }
        }
        // Cannes à sucre au bord de l'eau
        for _ in 0..3 {
            let (x, z) = (plants.below(14) as usize + 1, plants.below(14) as usize + 1);
            let top = tops[x][z];
            if top != SEA_LEVEL || top + 4 > MAX_Y {
                continue;
            }
            let near_water = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
                .iter()
                .any(|(a, b)| blocks[at(*a, *b, top)] == p.water);
            let ground = blocks[at(x, z, top)];
            if near_water
                && (ground == p.grass || ground == p.sand || ground == p.dirt)
                && blocks[at(x, z, top + 1)] == p.air
            {
                for dy in 1..=(1 + plants.below(3) as i32) {
                    blocks[at(x, z, top + dy)] = named("reeds");
                }
            }
        }

        // 7. Structures : villages, temples, mines (la part qui tombe dans ce chunk)
        let mut chests = Vec::new();
        let mut beds = Vec::new();
        let mut bells = Vec::new();
        let mut spawners = Vec::new();
        let plans = super::structures::near(self, p, &self.structures, cx, cz);
        // Arbres du terrain qui poussent dans une structure : abattus avant de la poser
        if plans.iter().any(|plan| !plan.clear_in(cx, cz).is_empty()) {
            let wood: std::collections::HashSet<u32> = p
                .named
                .iter()
                .filter(|(n, _)| {
                    n.ends_with("_log") || n.ends_with("_leaves") || n.contains("leaves[")
                })
                .map(|(_, s)| *s)
                .chain([
                    p.oak_log,
                    p.oak_leaves,
                    p.birch_log,
                    p.birch_leaves,
                    p.spruce_log,
                    p.spruce_leaves,
                ])
                .collect();
            for plan in &plans {
                for (x, z, from) in plan.clear_in(cx, cz) {
                    for y in (*from as i32).max(MIN_Y)..=(*from as i32 + 28).min(MAX_Y) {
                        let i = at(*x as usize, *z as usize, y);
                        if wood.contains(&blocks[i]) {
                            blocks[i] = p.air;
                        }
                    }
                }
            }
        }
        let mut wet = Vec::new();
        let mut touched: Vec<(u8, i16, u8)> = Vec::new();
        for plan in plans {
            for (x, y, z, s) in plan.blocks_in(cx, cz) {
                touched.push((*x, *y, *z));
                let i = at(*x as usize, *z as usize, *y as i32);
                // Bloc posé à la place de l'eau : il la garde (pas de bulle d'air autour)
                if blocks[i] == p.water && *s != p.air && *s != p.water {
                    wet.push((*x, *y, *z));
                } else if *s == p.air || *s == p.water {
                    wet.retain(|w| *w != (*x, *y, *z));
                }
                blocks[i] = *s;
            }
            chests.extend_from_slice(plan.chests_in(cx, cz));
            beds.extend_from_slice(plan.beds_in(cx, cz));
            bells.extend_from_slice(plan.bells_in(cx, cz));
            spawners.extend_from_slice(plan.spawners_in(cx, cz));
        }

        // Blocs de structure sous l'eau qui n'ont pas pris la place de l'eau (enfoncés dans
        // le sable, ou posés contre un autre bloc de la structure) : s'ils touchent l'eau, ils
        // en sont pleins aussi, comme dans le jeu
        if !touched.is_empty() {
            let mut wet_set: std::collections::HashSet<(u8, i16, u8)> =
                wet.iter().copied().collect();
            for _ in 0..4 {
                let mut added = false;
                for &(x, y, z) in &touched {
                    let yy = y as i32;
                    if yy > SEA_LEVEL || wet_set.contains(&(x, y, z)) {
                        continue;
                    }
                    let s = blocks[at(x as usize, z as usize, yy)];
                    if s == p.air || s == p.water {
                        continue;
                    }
                    let near_water = [
                        (1i32, 0i32, 0i32),
                        (-1, 0, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                        (0, 1, 0),
                    ]
                    .iter()
                    .any(|(dx, dy, dz)| {
                        let (nx, ny, nz) = (x as i32 + dx, yy + dy, z as i32 + dz);
                        (0..16).contains(&nx)
                            && (0..16).contains(&nz)
                            && ny <= MAX_Y
                            && (blocks[at(nx as usize, nz as usize, ny)] == p.water
                                || wet_set.contains(&(nx as u8, ny as i16, nz as u8)))
                    });
                    if near_water {
                        wet_set.insert((x, y, z));
                        wet.push((x, y, z));
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
        }

        // Plantes restées en l'air au-dessus d'un bloc de structure (moitié haute d'une
        // grande herbe dont le bas a été remplacé par un chemin, fleur sur du vide…) : retirées
        if !touched.is_empty() {
            const LOOSE: [&str; 24] = [
                "short_grass",
                "tall_grass",
                "fern",
                "large_fern",
                "dandelion",
                "poppy",
                "blue_orchid",
                "allium",
                "azure_bluet",
                "red_tulip",
                "orange_tulip",
                "white_tulip",
                "pink_tulip",
                "oxeye_daisy",
                "cornflower",
                "lily_of_the_valley",
                "sunflower",
                "lilac",
                "rose_bush",
                "peony",
                "reeds",
                "cactus",
                "pink_petals",
                "snow_layer",
            ];
            let loose: std::collections::HashSet<u32> = p
                .named
                .iter()
                .filter(|(n, _)| {
                    let base = n.split('[').next().unwrap_or(n);
                    LOOSE.contains(&base)
                        || base.ends_with("_mushroom")
                        || base.ends_with("bush")
                        || base.ends_with("leaf_litter")
                        || base.ends_with("wildflowers")
                })
                .map(|(_, s)| *s)
                .chain([p.short_grass, p.dandelion, p.poppy, p.cactus, p.snow_layer])
                .filter(|s| *s != p.air)
                .collect();
            // … et celles restées posées sur un bloc de la structure qui n'est pas de l'herbe
            // (herbes, fleurs et feuilles mortes sur les chemins) ; les plantes que la
            // structure pose elle-même (jardinières, champs) restent
            let placed: std::collections::HashSet<(u8, i16, u8)> =
                touched.iter().copied().collect();
            for (x, y, z) in touched {
                let own = (x, y, z);
                let (x, z) = (x as usize, z as usize);
                let mut yy = y as i32 + 1;
                while yy <= MAX_Y && yy <= y as i32 + 4 {
                    let i = at(x, z, yy);
                    let below = blocks[at(x, z, yy - 1)];
                    let on_structure = yy == y as i32 + 1
                        && below != p.grass
                        && below != p.dirt
                        && below != p.sand;
                    if !loose.contains(&blocks[i])
                        || placed.contains(&(own.0, yy as i16, own.2))
                        || (below != p.air && below != p.water && !on_structure)
                    {
                        break;
                    }
                    blocks[i] = p.air;
                    yy += 1;
                }
            }
        }

        // Tapis de pétales, fleurs sauvages et feuilles mortes : ils ne tiennent que sur le sol.
        // Une structure ou une autre plante venue se glisser dessous (herbe d'un jardin de
        // village, par exemple) les laisserait perchés : ceux-là sont retirés.
        {
            let carpets: std::collections::HashSet<u32> = p
                .named
                .iter()
                .filter(|(n, _)| {
                    matches!(
                        n.split('[').next().unwrap_or(n),
                        "pink_petals" | "wildflowers" | "leaf_litter"
                    )
                })
                .map(|(_, s)| *s)
                .collect();
            let soil: std::collections::HashSet<u32> = [
                "podzol",
                "coarse_dirt",
                "moss_block",
                "mud",
                "rooted_dirt",
                "mycelium",
                "farmland",
            ]
            .iter()
            .filter_map(|n| p.named.get(*n).copied())
            .chain([p.grass, p.dirt])
            .collect();
            for x in 0..16 {
                for z in 0..16 {
                    let top = tops[x][z];
                    for y in (top - 4).max(MIN_Y + 1)..=(top + 24).min(MAX_Y) {
                        let i = at(x, z, y);
                        if carpets.contains(&blocks[i]) && !soil.contains(&blocks[at(x, z, y - 1)])
                        {
                            blocks[i] = p.air;
                        }
                    }
                }
            }
        }

        // 8. Biomes en 3D (cases de 4 blocs), y compris les biomes souterrains
        let mut ids = vec![0u8; SECTIONS * 64];
        for qx in 0..4usize {
            for qz in 0..4usize {
                let (x, z) = (qx * 4 + 2, qz * 4 + 2);
                let c = climates[x * 16 + z];
                let top = tops[x][z];
                for qy in 0..(SECTIONS * 4) {
                    let y = MIN_Y + qy as i32 * 4 + 2;
                    let id = self.biome_at(&c, y, top).id();
                    ids[(qy / 4) * 64 + qx * 16 + qz * 4 + (qy % 4)] = id;
                }
            }
        }
        let mut column = Column::from_blocks(&blocks, p.air, super::generator::Biome::Plains);
        column.biome_ids = Some(ids);
        column.chests = chests;
        column.beds = beds;
        column.bells = bells;
        column.spawners = spawners;
        column.wet = wet;
        column
    }
}

/// Chunks sur le bord du carré de rayon r (r = 0 : le centre seul).
fn ring(r: i32) -> Vec<(i32, i32)> {
    if r == 0 {
        return vec![(0, 0)];
    }
    let mut out = Vec::new();
    for i in -r..=r {
        out.push((i, -r));
        out.push((i, r));
    }
    for i in (-r + 1)..r {
        out.push((-r, i));
        out.push((r, i));
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pictures;

#[cfg(test)]
mod decorations;
