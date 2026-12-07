//! Sous-sol à la manière du jeu depuis la 1.18 :
//! - **aquifères** : nappes d'eau (et de lave en profondeur) à leur propre niveau dans les
//!   grottes, séparées des grottes sèches par des parois de roche ; les grottes sous la mer
//!   et près des côtes se remplissent au niveau de la mer ;
//! - **filons** : longues veines de cuivre dans le granite (y 0 à 50) et de fer dans le tuf
//!   (y -60 à -8), avec quelques blocs de minerai brut ;
//! - **minerais** : les mêmes gisements que le jeu (nombre par chunk, taille, répartition en
//!   hauteur uniforme ou triangulaire, minerais « enfouis » qui fuient l'air), plus l'or des
//!   badlands, l'émeraude des montagnes et le gros cuivre des grottes de concrétions ;
//! - **géodes d'améthyste** : coque de basalte lisse, calcite, améthyste et améthyste
//!   bourgeonnante, avec bourgeons et amas ;
//! - **ravins** : longues failles étroites et profondes ;
//! - **décor des grottes** : mousse, azalées, lianes à baies lumineuses, sporanges, grandes
//!   et petites dendrelles, mares d'argile des grottes luxuriantes ; blocs de concrétion,
//!   stalactites et stalagmites des grottes de concrétions ; sculk, capteurs, hurleurs et
//!   catalyseurs du deep dark ; lichen lumineux partout ailleurs.
//!
//! Comme pour le relief, les constantes suivent celles du jeu quand elles sont connues, mais
//! une graine ne redonne pas le même monde que dans Minecraft. Tout ce qui déborde d'un chunk
//! (gisements, géodes, ravins) est calculé d'après la seule position, pour que deux chunks
//! voisins soient d'accord.

use super::{Normal, Vanilla, B, CELL_H, CELL_W};
use crate::world::generator::{lerp, mix, Palette, Rng, SEA_LEVEL};
use crate::world::{MAX_Y, MIN_Y};
use std::collections::HashMap;
use std::f64::consts::PI;

/// Bruits du sous-sol.
pub(crate) struct Underground {
    floodedness: Normal,
    spread: Normal,
    lava: Normal,
    vein_toggle: Normal,
    vein_a: Normal,
    vein_b: Normal,
    vein_gap: Normal,
    geode: Normal,
    decor: Normal,
}

impl Underground {
    pub(super) fn new(seed: u64) -> Underground {
        Underground {
            floodedness: Normal::new(seed, 40, -7, &[1.0]),
            spread: Normal::new(seed, 41, -5, &[1.0]),
            lava: Normal::new(seed, 42, -1, &[1.0]),
            vein_toggle: Normal::new(seed, 43, -8, &[1.0]),
            vein_a: Normal::new(seed, 44, -7, &[1.0]),
            vein_b: Normal::new(seed, 45, -7, &[1.0]),
            vein_gap: Normal::new(seed, 46, -5, &[1.0]),
            geode: Normal::new(seed, 47, -4, &[1.0]),
            decor: Normal::new(seed, 48, -4, &[1.0, 1.0]),
        }
    }
}

/// Blocs (avec leurs états) dont le sous-sol a besoin, à ajouter à la palette.
pub fn block_specs() -> Vec<String> {
    let mut out: Vec<String> = [
        "moss_block",
        "moss_carpet",
        "azalea",
        "flowering_azalea",
        "spore_blossom",
        "cave_vines",
        "cave_vines_body_with_berries",
        "cave_vines_head_with_berries",
        "big_dripleaf[big_dripleaf_head=0]",
        "big_dripleaf[big_dripleaf_head=1]",
        "small_dripleaf_block[upper_block_bit=0]",
        "small_dripleaf_block[upper_block_bit=1]",
        "dripstone_block",
        "sculk",
        "sculk_sensor",
        "sculk_shrieker[can_summon=1]",
        "sculk_catalyst",
        "amethyst_block",
        "budding_amethyst",
        "calcite",
        "smooth_basalt",
        "raw_iron_block",
        "raw_copper_block",
        "dirt_with_roots",
        "hanging_roots",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for thickness in ["tip", "frustum", "middle", "base"] {
        for hanging in [0, 1] {
            out.push(format!(
                "pointed_dripstone[dripstone_thickness={},hanging={}]",
                thickness, hanging
            ));
        }
    }
    for bits in [1, 2, 4, 8, 16, 32] {
        out.push(format!("glow_lichen[multi_face_direction_bits={}]", bits));
        out.push(format!("sculk_vein[multi_face_direction_bits={}]", bits));
    }
    for bud in [
        "small_amethyst_bud",
        "medium_amethyst_bud",
        "large_amethyst_bud",
        "amethyst_cluster",
    ] {
        for face in FACES {
            out.push(format!("{}[minecraft:block_face={}]", bud, face.3));
        }
    }
    out
}

/// Les six faces : (dx, dy, dz, nom Bedrock, bit de `multi_face_direction_bits` de la face
/// opposée, celle qui touche le bloc voisin).
const FACES: [(i32, i32, i32, &str); 6] = [
    (0, -1, 0, "down"),
    (0, 1, 0, "up"),
    (0, 0, -1, "north"),
    (0, 0, 1, "south"),
    (-1, 0, 0, "west"),
    (1, 0, 0, "east"),
];

/// Tirage reproductible propre à un bloc (0..1).
fn chance(seed: u64, x: i32, y: i32, z: i32, salt: u64) -> f64 {
    (mix(
        seed,
        x as i64,
        ((y as i64) << 32) ^ (z as i64 & 0xffff_ffff),
        salt,
    ) >> 11) as f64
        / (1u64 << 53) as f64
}

/// Projection bornée de `v` de [a, b] vers [c, d].
fn clamped_map(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    lerp(((v - a) / (b - a)).clamp(0.0, 1.0), c, d)
}

// --- Aquifères -------------------------------------------------------------------------

/// Contenu d'une case creusée (grotte ou ravin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    Air,
    Water,
    Lava,
    /// Paroi entre deux nappes différentes : la roche reste
    Barrier,
}

/// Nappe d'une cellule d'aquifère : niveau du liquide (rien au-dessus) et sa nature.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    y: i32,
    lava: bool,
}

impl Level {
    fn at(self, y: i32) -> Fill {
        if y > self.y {
            Fill::Air
        } else if self.lava || y < LAVA_LEVEL {
            Fill::Lava
        } else {
            Fill::Water
        }
    }
}

/// Sous cette hauteur, le liquide de tout le monde est la lave (comme dans le jeu).
pub(crate) const LAVA_LEVEL: i32 = -54;

/// Aquifères d'un chunk : les centres des cellules (16 × 12 × 16 blocs, décalés au hasard)
/// et leur nappe, gardés le temps du chunk.
pub(crate) struct Aquifer<'a> {
    v: &'a Vanilla,
    cells: HashMap<(i32, i32, i32), ((i32, i32, i32), Level)>,
}

impl<'a> Aquifer<'a> {
    pub(crate) fn new(v: &'a Vanilla) -> Aquifer<'a> {
        Aquifer {
            v,
            cells: HashMap::new(),
        }
    }

    /// Centre et nappe d'une cellule.
    fn cell(&mut self, i: i32, j: i32, k: i32) -> ((i32, i32, i32), Level) {
        if let Some(c) = self.cells.get(&(i, j, k)) {
            return *c;
        }
        let v = self.v;
        let h = mix(
            v.seed,
            i as i64,
            ((j as i64) << 32) ^ (k as i64 & 0xffff_ffff),
            900,
        );
        let (x, y, z) = (
            i * 16 + (h % 10) as i32,
            j * 12 + ((h >> 8) % 9) as i32,
            k * 16 + ((h >> 16) % 10) as i32,
        );
        let surface = v
            .shape(
                &v.grid_climate(x.div_euclid(CELL_W) * CELL_W, z.div_euclid(CELL_W) * CELL_W),
                x,
                z,
            )
            .height as i32;
        let u = &v.under;
        // Près de la surface, et sous la mer : la nappe de tout le monde, au niveau de la mer
        let global = Level {
            y: SEA_LEVEL.min(surface - 1),
            lava: false,
        };
        let level = if y + 12 > surface {
            global
        } else {
            let (fx, fy, fz) = (x as f64, y as f64, z as f64);
            let flood = u.floodedness.sample(fx, fy * 0.67, fz);
            if flood > 0.6 {
                Level {
                    y: SEA_LEVEL.min(surface - 12),
                    lava: false,
                }
            } else if flood < 0.15 {
                Level {
                    y: MIN_Y - 1,
                    lava: false,
                }
            } else {
                // Nappe locale : un niveau par tranche de 40 blocs, ondulé par le bruit
                let spread = u.spread.sample(fx / 16.0, fy / 40.0, fz / 16.0) * 10.0;
                let base = y.div_euclid(40) * 40 + 20;
                let level = (base + (spread / 3.0).floor() as i32 * 3).min(surface - 12);
                let lava =
                    level < -10 && u.lava.sample(fx / 64.0, fy / 40.0, fz / 64.0).abs() > 0.3;
                Level { y: level, lava }
            }
        };
        self.cells.insert((i, j, k), ((x, y, z), level));
        ((x, y, z), level)
    }

    /// Ce que contient une case creusée à cette position.
    pub(crate) fn fill(&mut self, x: i32, y: i32, z: i32) -> Fill {
        if y < LAVA_LEVEL {
            return Fill::Lava;
        }
        let (gi, gj, gk) = (
            (x - 5).div_euclid(16),
            (y + 1).div_euclid(12),
            (z - 5).div_euclid(16),
        );
        let mut best = [(i64::MAX, Level { y: 0, lava: false }); 2];
        for i in gi..=gi + 1 {
            for j in gj - 1..=gj + 1 {
                for k in gk..=gk + 1 {
                    let ((cx, cy, cz), level) = self.cell(i, j, k);
                    let d = ((cx - x) as i64).pow(2)
                        + ((cy - y) as i64).pow(2)
                        + ((cz - z) as i64).pow(2);
                    if d < best[0].0 {
                        best[1] = best[0];
                        best[0] = (d, level);
                    } else if d < best[1].0 {
                        best[1] = (d, level);
                    }
                }
            }
        }
        let (first, second) = (best[0].1.at(y), best[1].1.at(y));
        // Deux nappes qui ne s'accordent pas : une paroi de roche à leur frontière
        if first != second && best[1].0 - best[0].0 < 36 {
            return Fill::Barrier;
        }
        first
    }
}

// --- Filons ----------------------------------------------------------------------------

/// Grille du bruit qui choisit les filons (cuivre ou fer), interpolée comme le relief.
pub(crate) struct Veins {
    grid: Vec<f64>,
}

/// Hauteurs couvertes par la grille des filons.
const VEIN_LOW: i32 = -64;
const VEIN_LEVELS: usize = 15; // jusqu'à y = 56

impl Veins {
    pub(crate) fn new(v: &Vanilla, bx: i32, bz: i32) -> Veins {
        let mut grid = vec![0.0; 25 * VEIN_LEVELS];
        for i in 0..5 {
            for j in 0..5 {
                for gy in 0..VEIN_LEVELS {
                    let (x, y, z) = (
                        (bx + i as i32 * CELL_W) as f64,
                        (VEIN_LOW + gy as i32 * CELL_H) as f64,
                        (bz + j as i32 * CELL_W) as f64,
                    );
                    grid[(i * 5 + j) * VEIN_LEVELS + gy] =
                        v.under.vein_toggle.sample(x * 1.5, y * 1.5, z * 1.5);
                }
            }
        }
        Veins { grid }
    }

    fn toggle(&self, x: usize, y: i32, z: usize) -> f64 {
        let (i, fx) = (x / 4, (x % 4) as f64 / 4.0);
        let (j, fz) = (z / 4, (z % 4) as f64 / 4.0);
        let gy = (((y - VEIN_LOW) / CELL_H) as usize).min(VEIN_LEVELS - 2);
        let fy = ((y - VEIN_LOW) - gy as i32 * CELL_H) as f64 / CELL_H as f64;
        let g = |i: usize, j: usize, gy: usize| self.grid[(i * 5 + j) * VEIN_LEVELS + gy];
        let layer = |gy: usize| {
            lerp(
                fx,
                lerp(fz, g(i, j, gy), g(i, j + 1, gy)),
                lerp(fz, g(i + 1, j, gy), g(i + 1, j + 1, gy)),
            )
        };
        lerp(fy, layer(gy), layer(gy + 1))
    }

    /// Bloc de filon à cette position (dans la roche pleine), s'il y en a un.
    pub(crate) fn block(
        &self,
        v: &Vanilla,
        p: &Palette,
        lx: usize,
        y: i32,
        lz: usize,
        wx: i32,
        wz: i32,
    ) -> Option<u32> {
        if !(-60..=50).contains(&y) {
            return None;
        }
        let t = self.toggle(lx, y, lz);
        let copper = t > 0.0;
        let (low, high) = if copper { (0, 50) } else { (-60, -8) };
        if y < low || y > high {
            return None;
        }
        let h = t.abs();
        let edge = (y - low).min(high - y) as f64;
        if h + clamped_map(edge, 0.0, 20.0, -0.2, 0.0) < 0.4 {
            return None;
        }
        if chance(v.seed, wx, y, wz, 910) > 0.7 {
            return None;
        }
        let (fx, fy, fz) = (wx as f64, y as f64, wz as f64);
        let a = v.under.vein_a.sample(fx * 4.0, fy * 4.0, fz * 4.0);
        let b = v.under.vein_b.sample(fx * 4.0, fy * 4.0, fz * 4.0);
        if a.abs().max(b.abs()) - 0.08 >= 0.0 {
            return None;
        }
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.stone);
        let k = clamped_map(h, 0.4, 0.6, 0.1, 0.3);
        if chance(v.seed, wx, y, wz, 911) < k && v.under.vein_gap.sample(fx, fy, fz) > -0.3 {
            return Some(if chance(v.seed, wx, y, wz, 912) < 0.02 {
                named(if copper {
                    "raw_copper_block"
                } else {
                    "raw_iron_block"
                })
            } else if copper {
                if y < 0 {
                    p.copper.1
                } else {
                    p.copper.0
                }
            } else {
                p.iron.1
            });
        }
        Some(if copper { p.granite } else { p.tuff })
    }
}

// --- Gisements de minerai --------------------------------------------------------------

/// Répartition en hauteur d'un gisement.
#[derive(Clone, Copy)]
enum Height {
    Uniform(i32, i32),
    /// Triangulaire entre les deux bornes, la plus forte densité au milieu
    Triangle(i32, i32),
}

impl Height {
    fn sample(self, rng: &mut Rng) -> i32 {
        match self {
            Height::Uniform(a, b) => a + rng.below((b - a + 1) as u32) as i32,
            Height::Triangle(a, b) => {
                let half = (b - a) / 2;
                let rest = (b - a) - half;
                a + rng.below(rest as u32 + 1) as i32 + rng.below(half as u32 + 1) as i32
            }
        }
    }
}

/// Où un gisement peut naître.
#[derive(Clone, Copy, PartialEq)]
enum Where {
    Everywhere,
    Mountains,
    Badlands,
    DripstoneCaves,
}

/// Ce qu'un gisement remplace et par quoi.
#[derive(Clone, Copy)]
enum What {
    /// Une roche ou de la terre, de la gravier : remplace toutes les roches
    Rock(u32),
    /// Un minerai (version pierre, version roche profonde)
    Ore((u32, u32)),
}

/// Un gisement : sel, nombre par chunk (en pour mille quand `rarity`), répartition, taille,
/// part des blocs qui renoncent au contact de l'air, biomes.
struct Deposit {
    salt: u64,
    count: u32,
    /// Un chunk sur `rarity` seulement (0 : tous)
    rarity: u32,
    height: Height,
    size: u32,
    discard: f64,
    what: What,
    place: Where,
}

impl Vanilla {
    /// Les gisements du jeu (« OrePlacements »).
    fn deposits(&self, p: &Palette) -> Vec<Deposit> {
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.stone);
        let d = |salt, count, rarity, height, size, discard, what, place| Deposit {
            salt,
            count,
            rarity,
            height,
            size,
            discard,
            what,
            place,
        };
        use Height::*;
        use What::*;
        use Where::*;
        vec![
            d(1, 7, 0, Uniform(0, 160), 33, 0.0, Rock(p.dirt), Everywhere),
            d(
                2,
                14,
                0,
                Uniform(MIN_Y, MAX_Y),
                33,
                0.0,
                Rock(p.gravel),
                Everywhere,
            ),
            d(
                3,
                1,
                6,
                Uniform(64, 128),
                64,
                0.0,
                Rock(p.granite),
                Everywhere,
            ),
            d(
                4,
                2,
                0,
                Uniform(0, 60),
                64,
                0.0,
                Rock(p.granite),
                Everywhere,
            ),
            d(
                5,
                1,
                6,
                Uniform(64, 128),
                64,
                0.0,
                Rock(p.diorite),
                Everywhere,
            ),
            d(
                6,
                2,
                0,
                Uniform(0, 60),
                64,
                0.0,
                Rock(p.diorite),
                Everywhere,
            ),
            d(
                7,
                1,
                6,
                Uniform(64, 128),
                64,
                0.0,
                Rock(p.andesite),
                Everywhere,
            ),
            d(
                8,
                2,
                0,
                Uniform(0, 60),
                64,
                0.0,
                Rock(p.andesite),
                Everywhere,
            ),
            d(
                9,
                2,
                0,
                Uniform(MIN_Y, 0),
                64,
                0.0,
                Rock(p.tuff),
                Everywhere,
            ),
            d(
                10,
                30,
                0,
                Uniform(136, MAX_Y),
                17,
                0.0,
                Ore(p.coal),
                Everywhere,
            ),
            d(
                11,
                20,
                0,
                Triangle(0, 192),
                17,
                0.5,
                Ore(p.coal),
                Everywhere,
            ),
            d(
                12,
                90,
                0,
                Triangle(80, 384),
                9,
                0.0,
                Ore(p.iron),
                Everywhere,
            ),
            d(
                13,
                10,
                0,
                Triangle(-24, 56),
                9,
                0.0,
                Ore(p.iron),
                Everywhere,
            ),
            d(
                14,
                10,
                0,
                Uniform(MIN_Y, 72),
                4,
                0.0,
                Ore(p.iron),
                Everywhere,
            ),
            d(15, 4, 0, Triangle(-64, 32), 9, 0.5, Ore(p.gold), Everywhere),
            d(16, 1, 2, Uniform(-64, -48), 9, 0.5, Ore(p.gold), Everywhere),
            d(17, 50, 0, Uniform(32, 256), 9, 0.0, Ore(p.gold), Badlands),
            d(
                18,
                4,
                0,
                Uniform(MIN_Y, 15),
                8,
                0.0,
                Ore(p.redstone),
                Everywhere,
            ),
            d(
                19,
                8,
                0,
                Triangle(-96, -32),
                8,
                0.0,
                Ore(p.redstone),
                Everywhere,
            ),
            d(
                20,
                7,
                0,
                Triangle(-144, 16),
                4,
                0.5,
                Ore(p.diamond),
                Everywhere,
            ),
            d(
                21,
                1,
                9,
                Triangle(-144, 16),
                12,
                0.7,
                Ore(p.diamond),
                Everywhere,
            ),
            d(
                22,
                4,
                0,
                Triangle(-144, 16),
                8,
                1.0,
                Ore(p.diamond),
                Everywhere,
            ),
            d(
                23,
                2,
                0,
                Triangle(-32, 32),
                7,
                0.0,
                Ore(p.lapis),
                Everywhere,
            ),
            d(
                24,
                4,
                0,
                Uniform(MIN_Y, 64),
                7,
                1.0,
                Ore(p.lapis),
                Everywhere,
            ),
            d(
                25,
                16,
                0,
                Triangle(-16, 112),
                10,
                0.0,
                Ore(p.copper),
                Everywhere,
            ),
            d(
                26,
                16,
                0,
                Triangle(-16, 112),
                20,
                0.0,
                Ore(p.copper),
                DripstoneCaves,
            ),
            d(
                27,
                100,
                0,
                Triangle(-16, 480),
                3,
                0.0,
                Ore((named("emerald_ore"), named("deepslate_emerald_ore"))),
                Mountains,
            ),
        ]
    }

    /// Pose les gisements qui touchent ce chunk (y compris ceux nés dans les chunks voisins).
    pub(super) fn deposit_ores(
        &self,
        p: &Palette,
        blocks: &mut [u32],
        at: &dyn Fn(usize, usize, i32) -> usize,
        cx: i32,
        cz: i32,
        highest: i32,
    ) {
        let (bx, bz) = (cx * 16, cz * 16);
        let stones = [p.stone, p.granite, p.diorite, p.andesite];
        let deep = [p.deepslate, p.tuff];
        let rocks = [
            p.stone,
            p.deepslate,
            p.granite,
            p.diorite,
            p.andesite,
            p.tuff,
        ];
        let deposits = self.deposits(p);
        let mut biomes: HashMap<(i32, i32), B> = HashMap::new();
        for dep in &deposits {
            for ocx in cx - 1..=cx + 1 {
                for ocz in cz - 1..=cz + 1 {
                    let mut rng = Rng::new(mix(self.seed, ocx as i64, ocz as i64, 1000 + dep.salt));
                    if dep.rarity > 0 && rng.below(dep.rarity) != 0 {
                        continue;
                    }
                    if dep.place != Where::Everywhere {
                        let center = *biomes
                            .entry((ocx, ocz))
                            .or_insert_with(|| self.surface_biome_at(ocx * 16 + 8, ocz * 16 + 8));
                        let ok = match dep.place {
                            Where::Mountains => matches!(
                                center,
                                B::WindsweptHills
                                    | B::WindsweptGravellyHills
                                    | B::WindsweptForest
                                    | B::JaggedPeaks
                                    | B::FrozenPeaks
                                    | B::StonyPeaks
                                    | B::Meadow
                                    | B::Grove
                                    | B::SnowySlopes
                                    | B::CherryGrove
                            ),
                            Where::Badlands => center.badlands(),
                            Where::DripstoneCaves => {
                                self.blended_climate(ocx * 16 + 8, ocz * 16 + 8)
                                    .continentalness
                                    > super::DRIPSTONE_CONTINENTALNESS
                            }
                            Where::Everywhere => true,
                        };
                        if !ok {
                            continue;
                        }
                    }
                    for _ in 0..dep.count {
                        let (ox, oz) = (
                            ocx * 16 + rng.below(16) as i32,
                            ocz * 16 + rng.below(16) as i32,
                        );
                        let oy = dep.height.sample(&mut rng);
                        let mut shape = Rng::new(rng.next());
                        // Trop loin de ce chunk, ou au-dessus de toute sa roche : rien à faire ici
                        let reach = dep.size as i32 / 8 + 4;
                        if !(MIN_Y..=MAX_Y).contains(&oy)
                            || oy - reach > highest
                            || ox + reach < bx
                            || ox - reach > bx + 15
                            || oz + reach < bz
                            || oz - reach > bz + 15
                        {
                            continue;
                        }
                        // Forme du gisement (« OreFeature ») : une suite de boules le long d'un segment
                        let size = dep.size as f64;
                        let f = shape.unit() * PI;
                        let g = size / 8.0;
                        let (x0, x1) = (ox as f64 + f.sin() * g, ox as f64 - f.sin() * g);
                        let (z0, z1) = (oz as f64 + f.cos() * g, oz as f64 - f.cos() * g);
                        let (y0, y1) = (
                            (oy + shape.below(3) as i32 - 2) as f64,
                            (oy + shape.below(3) as i32 - 2) as f64,
                        );
                        for n in 0..dep.size {
                            let t = n as f64 / size;
                            let (px, py, pz) = (lerp(t, x0, x1), lerp(t, y0, y1), lerp(t, z0, z1));
                            let q = shape.unit() * size / 16.0;
                            let r = (((PI * t).sin() + 1.0) * q + 1.0) / 2.0;
                            let (lx0, lx1) = (
                                ((px - r).floor() as i32).max(bx),
                                ((px + r).floor() as i32).min(bx + 15),
                            );
                            let (lz0, lz1) = (
                                ((pz - r).floor() as i32).max(bz),
                                ((pz + r).floor() as i32).min(bz + 15),
                            );
                            let (ly0, ly1) = (
                                ((py - r).floor() as i32).max(MIN_Y + 1),
                                ((py + r).floor() as i32).min(MAX_Y),
                            );
                            for wx in lx0..=lx1 {
                                let dx = (wx as f64 + 0.5 - px) / r;
                                for wz in lz0..=lz1 {
                                    let dz = (wz as f64 + 0.5 - pz) / r;
                                    if dx * dx + dz * dz >= 1.0 {
                                        continue;
                                    }
                                    for wy in ly0..=ly1 {
                                        let dy = (wy as f64 + 0.5 - py) / r;
                                        if dx * dx + dy * dy + dz * dz >= 1.0 {
                                            continue;
                                        }
                                        let (lx, lz) = ((wx - bx) as usize, (wz - bz) as usize);
                                        let i = at(lx, lz, wy);
                                        let here = blocks[i];
                                        let block = match dep.what {
                                            What::Rock(b) if rocks.contains(&here) => b,
                                            What::Ore((s, _)) if stones.contains(&here) => s,
                                            What::Ore((_, d)) if deep.contains(&here) => d,
                                            _ => continue,
                                        };
                                        if dep.discard > 0.0
                                            && chance(self.seed, wx, wy, wz, 1100 + dep.salt)
                                                < dep.discard
                                            && touches_air(blocks, at, p, lx, wy, lz)
                                        {
                                            continue;
                                        }
                                        blocks[i] = block;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Ce bloc touche-t-il de l'air (ou un liquide) ? Hors du chunk : supposé plein.
fn touches_air(
    blocks: &[u32],
    at: &dyn Fn(usize, usize, i32) -> usize,
    p: &Palette,
    x: usize,
    y: i32,
    z: usize,
) -> bool {
    FACES.iter().any(|(dx, dy, dz, _)| {
        let (nx, ny, nz) = (x as i32 + dx, y + dy, z as i32 + dz);
        if !(0..16).contains(&nx) || !(0..16).contains(&nz) || !(MIN_Y..=MAX_Y).contains(&ny) {
            return false;
        }
        let b = blocks[at(nx as usize, nz as usize, ny)];
        b == p.air || b == p.water || b == p.lava
    })
}

// --- Géodes ----------------------------------------------------------------------------

/// Une géode d'améthyste : ses points de distribution (position, décalage).
struct Geode {
    points: Vec<((f64, f64, f64), f64)>,
    center: (i32, i32, i32),
}

/// Couches de la géode : vide, améthyste, calcite, basalte lisse (comme le jeu).
const GEODE_LAYERS: [f64; 4] = [1.7, 2.2, 3.2, 4.2];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Hollow,
    Amethyst,
    Calcite,
    Basalt,
    Outside,
}

impl Vanilla {
    /// Géodes nées dans ce chunk et ses huit voisins : une sur 24 chunks, entre y = -58 et 30,
    /// et pas au milieu d'une grotte.
    fn geodes_near(&self, cx: i32, cz: i32) -> Vec<Geode> {
        let mut out = Vec::new();
        for ocx in cx - 1..=cx + 1 {
            for ocz in cz - 1..=cz + 1 {
                let mut rng = Rng::new(mix(self.seed, ocx as i64, ocz as i64, 960));
                if rng.below(24) != 0 {
                    continue;
                }
                let (x, y, z) = (
                    ocx * 16 + rng.below(16) as i32,
                    MIN_Y + 6 + rng.below(89) as i32,
                    ocz * 16 + rng.below(16) as i32,
                );
                let top = self.column_top(x, z);
                if y > top - 16 {
                    continue;
                }
                let open = [
                    (0, 0, 0),
                    (4, 0, 0),
                    (-4, 0, 0),
                    (0, 4, 0),
                    (0, -4, 0),
                    (0, 0, 4),
                    (0, 0, -4),
                ]
                .iter()
                .any(|(dx, dy, dz)| {
                    self.caves(x + dx, y + dy, z + dz, (top - y - dy) as f64) < 0.0
                });
                if open {
                    continue;
                }
                let n = 3 + rng.below(2);
                let points = (0..n)
                    .map(|_| {
                        let p = (
                            x as f64 + rng.below(5) as f64 - 2.0,
                            y as f64 + rng.below(5) as f64 - 2.0,
                            z as f64 + rng.below(5) as f64 - 2.0,
                        );
                        (p, 1.0 + rng.below(2) as f64)
                    })
                    .collect();
                out.push(Geode {
                    points,
                    center: (x, y, z),
                });
            }
        }
        out
    }

    /// Couche de la géode en ce bloc.
    fn geode_layer(&self, g: &Geode, x: i32, y: i32, z: i32) -> Layer {
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        let r = self.under.geode.sample(fx, fy, fz) * 0.05;
        let s: f64 = g
            .points
            .iter()
            .map(|((px, py, pz), off)| {
                1.0 / (((fx - px).powi(2) + (fy - py).powi(2) + (fz - pz).powi(2)) + off).sqrt() + r
            })
            .sum::<f64>()
            / g.points.len() as f64
            * 3.0;
        let threshold = |layer: f64| 1.0 / layer.sqrt();
        if s >= threshold(GEODE_LAYERS[0]) {
            Layer::Hollow
        } else if s >= threshold(GEODE_LAYERS[1]) {
            Layer::Amethyst
        } else if s >= threshold(GEODE_LAYERS[2]) {
            Layer::Calcite
        } else if s >= threshold(GEODE_LAYERS[3]) {
            Layer::Basalt
        } else {
            Layer::Outside
        }
    }

    /// Une case d'améthyste est-elle bourgeonnante ?
    fn budding(&self, x: i32, y: i32, z: i32) -> bool {
        chance(self.seed, x, y, z, 961) < 0.083
    }

    /// Pose les géodes qui touchent ce chunk.
    pub(super) fn place_geodes(
        &self,
        p: &Palette,
        blocks: &mut [u32],
        at: &dyn Fn(usize, usize, i32) -> usize,
        cx: i32,
        cz: i32,
    ) {
        let (bx, bz) = (cx * 16, cz * 16);
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.stone);
        let (amethyst, budding, calcite, basalt) = (
            named("amethyst_block"),
            named("budding_amethyst"),
            named("calcite"),
            named("smooth_basalt"),
        );
        const BUDS: [&str; 4] = [
            "small_amethyst_bud",
            "medium_amethyst_bud",
            "large_amethyst_bud",
            "amethyst_cluster",
        ];
        for g in self.geodes_near(cx, cz) {
            let (gx, gy, gz) = g.center;
            for x in (gx - 9).max(bx)..=(gx + 9).min(bx + 15) {
                for z in (gz - 9).max(bz)..=(gz + 9).min(bz + 15) {
                    for y in (gy - 9).max(MIN_Y + 1)..=(gy + 9).min(MAX_Y) {
                        let i = at((x - bx) as usize, (z - bz) as usize, y);
                        if blocks[i] == p.bedrock {
                            continue;
                        }
                        blocks[i] = match self.geode_layer(&g, x, y, z) {
                            Layer::Outside => continue,
                            Layer::Basalt => basalt,
                            Layer::Calcite => calcite,
                            Layer::Amethyst => {
                                if self.budding(x, y, z) {
                                    budding
                                } else {
                                    amethyst
                                }
                            }
                            Layer::Hollow => {
                                // Bourgeons et amas sur l'améthyste bourgeonnante voisine
                                let mut out = p.air;
                                for (dx, dy, dz, face) in FACES {
                                    let (nx, ny, nz) = (x - dx, y - dy, z - dz);
                                    if self.geode_layer(&g, nx, ny, nz) == Layer::Amethyst
                                        && self.budding(nx, ny, nz)
                                        && chance(self.seed, x, y, z, 962) < 0.35
                                    {
                                        let bud = BUDS
                                            [(chance(self.seed, x, y, z, 963) * 4.0) as usize % 4];
                                        out = named(&format!(
                                            "{}[minecraft:block_face={}]",
                                            bud, face
                                        ));
                                        break;
                                    }
                                }
                                out
                            }
                        };
                    }
                }
            }
        }
    }
}

// --- Ravins ----------------------------------------------------------------------------

/// Une boule d'un ravin : centre, rayon horizontal, rayon vertical, et l'indice du ravin
/// (pour ses facteurs de largeur).
#[derive(Clone, Copy)]
struct Cut {
    x: f64,
    y: f64,
    z: f64,
    r: f64,
    h: f64,
    ravine: usize,
}

/// Les ravins qui passent près d'un chunk : leurs boules et la rugosité de leurs parois.
pub(crate) struct Ravines {
    cuts: Vec<Cut>,
    widths: Vec<Vec<f64>>,
}

/// Les ravins naissent dans un chunk sur cent et s'étendent jusqu'à 8 chunks (comme le jeu).
const RAVINE_RANGE: i32 = 8;

impl Ravines {
    /// Ce bloc est-il dans un ravin ?
    fn inside(&self, x: i32, y: i32, z: i32) -> bool {
        self.cuts.iter().any(|c| {
            let dx = (x as f64 + 0.5 - c.x) / c.r;
            let dz = (z as f64 + 0.5 - c.z) / c.r;
            let dy = (y as f64 + 0.5 - c.y) / c.h;
            if dy <= -0.7 || dx * dx + dz * dz >= 1.0 {
                return false;
            }
            let w =
                self.widths[c.ravine][((y - MIN_Y) as usize).min(self.widths[c.ravine].len() - 1)];
            (dx * dx + dz * dz) * w + dy * dy / 6.0 < 1.0
        })
    }

    /// Un ravin entaille-t-il le sol de cette colonne ? (pas d'arbre à cet endroit)
    pub(crate) fn cuts_ground(&self, x: i32, top: i32, z: i32) -> bool {
        self.inside(x, top, z) || self.inside(x, top - 1, z)
    }
}

impl Vanilla {
    /// Ravins qui touchent ce chunk.
    pub(crate) fn ravines(&self, cx: i32, cz: i32) -> Ravines {
        let (bx, bz) = (cx * 16, cz * 16);
        let mut out = Ravines {
            cuts: Vec::new(),
            widths: Vec::new(),
        };
        for ocx in cx - RAVINE_RANGE..=cx + RAVINE_RANGE {
            for ocz in cz - RAVINE_RANGE..=cz + RAVINE_RANGE {
                let mut rng = Rng::new(mix(self.seed, ocx as i64, ocz as i64, 950));
                if rng.below(100) != 0 {
                    continue;
                }
                let index = out.widths.len();
                let (mut x, mut y, mut z) = (
                    (ocx * 16 + rng.below(16) as i32) as f64,
                    (10 + rng.below(58) as i32) as f64,
                    (ocz * 16 + rng.below(16) as i32) as f64,
                );
                let mut yaw = rng.unit() * PI * 2.0;
                let mut pitch = (rng.unit() - 0.5) * 2.0 / 8.0;
                let thickness = (rng.unit() * 2.0 + rng.unit()) * 2.0;
                let length = 112 - rng.below(28) as i32;
                let vertical = 3.0 * (0.75 + rng.unit() * 0.25);
                // Parois rugueuses : la largeur change par tranches de hauteur
                let mut widths = vec![1.0; (MAX_Y - MIN_Y + 1) as usize];
                let mut w = 1.0;
                for (i, slot) in widths.iter_mut().enumerate() {
                    if i == 0 || rng.below(3) == 0 {
                        w = 1.0 + rng.unit() * rng.unit();
                    }
                    *slot = w * w;
                }
                out.widths.push(widths);
                let (mut yaw_change, mut pitch_change) = (0.0f64, 0.0f64);
                for step in 0..length {
                    let mut r = 1.5 + (step as f64 * PI / length as f64).sin() * thickness;
                    let mut h = r * vertical;
                    r *= rng.unit() * 0.25 + 0.75;
                    h *= rng.unit() * 0.25 + 0.75;
                    x += pitch.cos() * yaw.cos();
                    y += pitch.sin();
                    z += pitch.cos() * yaw.sin();
                    pitch *= 0.7;
                    pitch += pitch_change * 0.05;
                    yaw += yaw_change * 0.05;
                    pitch_change *= 0.8;
                    yaw_change *= 0.5;
                    pitch_change += (rng.unit() - rng.unit()) * rng.unit() * 2.0;
                    yaw_change += (rng.unit() - rng.unit()) * rng.unit() * 4.0;
                    if rng.below(4) == 0 {
                        continue;
                    }
                    if x + r < bx as f64
                        || x - r > (bx + 16) as f64
                        || z + r < bz as f64
                        || z - r > (bz + 16) as f64
                    {
                        continue;
                    }
                    out.cuts.push(Cut {
                        x,
                        y,
                        z,
                        r,
                        h,
                        ravine: index,
                    });
                }
            }
        }
        out
    }

    /// Creuse les ravins de ce chunk ; rend vrai pour les colonnes dont le sol a été entaillé.
    pub(super) fn carve_ravines(
        &self,
        p: &Palette,
        blocks: &mut [u32],
        at: &dyn Fn(usize, usize, i32) -> usize,
        cx: i32,
        cz: i32,
        aquifer: &mut Aquifer,
        ravines: &Ravines,
    ) -> bool {
        let (bx, bz) = (cx * 16, cz * 16);
        let mut any = false;
        for c in &ravines.cuts {
            for x in
                ((c.x - c.r).floor() as i32).max(bx)..=((c.x + c.r).floor() as i32).min(bx + 15)
            {
                for z in
                    ((c.z - c.r).floor() as i32).max(bz)..=((c.z + c.r).floor() as i32).min(bz + 15)
                {
                    for y in ((c.y - c.h).floor() as i32).max(MIN_Y + 1)
                        ..=((c.y + c.h).floor() as i32).min(MAX_Y)
                    {
                        let dx = (x as f64 + 0.5 - c.x) / c.r;
                        let dz = (z as f64 + 0.5 - c.z) / c.r;
                        let dy = (y as f64 + 0.5 - c.y) / c.h;
                        if dy <= -0.7 {
                            continue;
                        }
                        let w = ravines.widths[c.ravine][(y - MIN_Y) as usize];
                        if (dx * dx + dz * dz) * w + dy * dy / 6.0 >= 1.0 {
                            continue;
                        }
                        let i = at((x - bx) as usize, (z - bz) as usize, y);
                        let here = blocks[i];
                        if here == p.air || here == p.water || here == p.lava || here == p.bedrock {
                            continue;
                        }
                        // (pas de trou dans le fond de la mer ou d'une rivière : l'eau au-dessus resterait suspendue)
                        if y < MAX_Y
                            && blocks[at((x - bx) as usize, (z - bz) as usize, y + 1)] == p.water
                        {
                            continue;
                        }
                        let fill = if y <= MIN_Y + 8 {
                            Fill::Lava
                        } else {
                            aquifer.fill(x, y, z)
                        };
                        blocks[i] = match fill {
                            Fill::Air => p.air,
                            Fill::Water => p.water,
                            Fill::Lava => p.lava,
                            Fill::Barrier => continue,
                        };
                        any = true;
                    }
                }
            }
        }
        any
    }
}

// --- Décor des grottes -----------------------------------------------------------------

impl Vanilla {
    /// Garnit les grottes selon leur biome souterrain. `tops` : sol de chaque colonne,
    /// `climates` : climat de chaque colonne (x * 16 + z).
    pub(super) fn decorate_caves(
        &self,
        p: &Palette,
        blocks: &mut [u32],
        at: &dyn Fn(usize, usize, i32) -> usize,
        cx: i32,
        cz: i32,
        tops: &[[i32; 16]; 16],
        climates: &[super::Climate],
    ) {
        let (bx, bz) = (cx * 16, cz * 16);
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.air);
        let solid = |b: u32| b != p.air && b != p.water && b != p.lava;
        // Relevé d'abord (sols, plafonds, parois), sur les blocs du terrain seul
        struct Spot {
            x: usize,
            z: usize,
            y: i32,
            floor: bool,
            ceiling: bool,
            /// Faces de roche voisines à l'horizontale (bits de `multi_face_direction_bits`)
            walls: i32,
            /// Hauteur libre sous ce bloc (pour les plafonds)
            below: i32,
            biome: B,
        }
        let mut spots = Vec::new();
        for x in 0..16usize {
            for z in 0..16usize {
                let top = tops[x][z];
                let c = &climates[x * 16 + z];
                for y in (MIN_Y + 2)..(top - 4).min(MAX_Y - 1) {
                    if blocks[at(x, z, y)] != p.air {
                        continue;
                    }
                    let floor = solid(blocks[at(x, z, y - 1)]);
                    let ceiling = solid(blocks[at(x, z, y + 1)]);
                    let mut walls = 0;
                    for (dx, dz, bit) in [(0i32, 1i32, 4), (-1, 0, 8), (0, -1, 16), (1, 0, 32)] {
                        let (nx, nz) = (x as i32 + dx, z as i32 + dz);
                        if (0..16).contains(&nx)
                            && (0..16).contains(&nz)
                            && solid(blocks[at(nx as usize, nz as usize, y)])
                        {
                            walls |= bit;
                        }
                    }
                    if !floor && !ceiling && walls == 0 {
                        continue;
                    }
                    let mut below = 0;
                    if ceiling {
                        while below < 12
                            && y - below - 1 > MIN_Y
                            && blocks[at(x, z, y - below - 1)] == p.air
                        {
                            below += 1;
                        }
                    }
                    spots.push(Spot {
                        x,
                        z,
                        y,
                        floor,
                        ceiling,
                        walls,
                        below,
                        biome: self.biome_at(c, y, top),
                    });
                }
            }
        }
        let (moss, carpet, grass) = (named("moss_block"), named("moss_carpet"), p.short_grass);
        let (vines, vines_berries, vines_tip_berries) = (
            named("cave_vines"),
            named("cave_vines_body_with_berries"),
            named("cave_vines_head_with_berries"),
        );
        let dripstone = named("dripstone_block");
        let pointed = |thickness: &str, hanging: bool| {
            named(&format!(
                "pointed_dripstone[dripstone_thickness={},hanging={}]",
                thickness, hanging as u8
            ))
        };
        let sculk = named("sculk");
        let rock_like = |b: u32| solid(b) && b != p.bedrock;
        for s in spots {
            let (wx, wz, y) = (bx + s.x as i32, bz + s.z as i32, s.y);
            let i = at(s.x, s.z, y);
            if blocks[i] != p.air {
                continue;
            }
            let patch = self
                .under
                .decor
                .sample(wx as f64, y as f64 * 1.5, wz as f64);
            let roll = chance(self.seed, wx, y, wz, 970);
            match s.biome {
                B::LushCaves => {
                    if s.floor && rock_like(blocks[at(s.x, s.z, y - 1)]) {
                        let pool = patch < -0.45
                            && y - 2 > MIN_Y
                            && s.x > 0
                            && s.x < 15
                            && s.z > 0
                            && s.z < 15
                            && [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                                .iter()
                                .all(|(dx, dz)| {
                                    rock_like(
                                        blocks[at(
                                            (s.x as i32 + dx) as usize,
                                            (s.z as i32 + dz) as usize,
                                            y - 1,
                                        )],
                                    )
                                })
                            && rock_like(blocks[at(s.x, s.z, y - 2)]);
                        if pool {
                            // Mare d'argile : de l'eau dans le sol, de l'argile tout autour
                            blocks[at(s.x, s.z, y - 1)] = p.water;
                            blocks[at(s.x, s.z, y - 2)] = p.clay;
                            continue;
                        }
                        if patch > -0.3 {
                            blocks[at(s.x, s.z, y - 1)] = moss;
                            let free = (1..=4)
                                .take_while(|d| {
                                    y + d <= MAX_Y && blocks[at(s.x, s.z, y + d - 1)] == p.air
                                })
                                .count() as i32;
                            blocks[i] = if roll < 0.25 {
                                carpet
                            } else if roll < 0.55 {
                                grass
                            } else if roll < 0.60 {
                                named("azalea")
                            } else if roll < 0.62 {
                                named("flowering_azalea")
                            } else if roll < 0.64 && free >= 3 {
                                // Grande dendrelle : une tige, une feuille au sommet
                                let stem = 1
                                    + (chance(self.seed, wx, y, wz, 971) * (free - 1).min(3) as f64)
                                        as i32;
                                for d in 0..stem {
                                    blocks[at(s.x, s.z, y + d)] =
                                        named("big_dripleaf[big_dripleaf_head=0]");
                                }
                                blocks[at(s.x, s.z, y + stem)] =
                                    named("big_dripleaf[big_dripleaf_head=1]");
                                continue;
                            } else if roll < 0.66 && free >= 2 {
                                blocks[at(s.x, s.z, y + 1)] =
                                    named("small_dripleaf_block[upper_block_bit=1]");
                                named("small_dripleaf_block[upper_block_bit=0]")
                            } else {
                                p.air
                            };
                        } else if patch < -0.4 {
                            // Bords des mares : de l'argile
                            blocks[at(s.x, s.z, y - 1)] = p.clay;
                        }
                    } else if s.ceiling && rock_like(blocks[at(s.x, s.z, y + 1)]) && patch > -0.2 {
                        blocks[at(s.x, s.z, y + 1)] = moss;
                        if roll < 0.17 && s.below >= 1 {
                            // Lianes : jusqu'à 2 blocs du sol, des baies lumineuses par endroits
                            let len = 1 + (chance(self.seed, wx, y, wz, 972) * 10.0) as i32;
                            let len = len.min(s.below - 1).max(1);
                            for d in 0..len {
                                let last = d == len - 1;
                                let berries = chance(self.seed, wx, y - d, wz, 973) < 0.11;
                                blocks[at(s.x, s.z, y - d)] = match (last, berries) {
                                    (true, true) => vines_tip_berries,
                                    (false, true) => vines_berries,
                                    _ => vines,
                                };
                            }
                        } else if roll < 0.18 {
                            blocks[i] = named("spore_blossom");
                        }
                    }
                }
                B::DripstoneCaves => {
                    if s.floor && rock_like(blocks[at(s.x, s.z, y - 1)]) && patch > -0.15 {
                        blocks[at(s.x, s.z, y - 1)] = dripstone;
                        if roll < 0.12 {
                            let free = (0..6)
                                .take_while(|d| {
                                    y + d < MAX_Y
                                        && blocks[at(s.x, s.z, y + d)] == p.air
                                        && blocks[at(s.x, s.z, y + d + 1)] == p.air
                                })
                                .count() as i32;
                            let len = (1 + (chance(self.seed, wx, y, wz, 974) * 4.0) as i32)
                                .min(free / 2)
                                .max(0);
                            for (d, b) in dripstone_column(len).into_iter().enumerate() {
                                blocks[at(s.x, s.z, y + d as i32)] = pointed(b, false);
                            }
                        }
                    } else if s.ceiling && rock_like(blocks[at(s.x, s.z, y + 1)]) && patch > -0.15 {
                        blocks[at(s.x, s.z, y + 1)] = dripstone;
                        if roll < 0.15 {
                            let len = (1 + (chance(self.seed, wx, y, wz, 975) * 5.0) as i32)
                                .min(s.below / 2)
                                .max(1);
                            for (d, b) in dripstone_column(len).into_iter().enumerate() {
                                blocks[at(s.x, s.z, y - d as i32)] = pointed(b, true);
                            }
                        }
                    }
                }
                B::DeepDark => {
                    if s.floor && rock_like(blocks[at(s.x, s.z, y - 1)]) {
                        if patch > -0.3 {
                            blocks[at(s.x, s.z, y - 1)] = sculk;
                            blocks[i] = if roll < 0.012 {
                                named("sculk_sensor")
                            } else if roll < 0.016 {
                                named("sculk_shrieker[can_summon=1]")
                            } else if roll < 0.0168 {
                                named("sculk_catalyst")
                            } else {
                                p.air
                            };
                        } else if patch > -0.45 {
                            blocks[i] = named("sculk_vein[multi_face_direction_bits=1]");
                        }
                    } else if s.ceiling && rock_like(blocks[at(s.x, s.z, y + 1)]) {
                        if patch > 0.1 {
                            blocks[at(s.x, s.z, y + 1)] = sculk;
                        } else if patch > -0.1 {
                            blocks[i] = named("sculk_vein[multi_face_direction_bits=2]");
                        }
                    }
                }
                _ => {
                    // Lichen lumineux, au plafond et sur les parois
                    if roll < 0.04 {
                        let bits = if s.ceiling {
                            2
                        } else if s.walls != 0 {
                            [4, 8, 16, 32]
                                .into_iter()
                                .find(|b| s.walls & b != 0)
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        if bits != 0 {
                            blocks[i] =
                                named(&format!("glow_lichen[multi_face_direction_bits={}]", bits));
                        }
                    }
                }
            }
        }
    }
}

/// Épaisseurs d'une concrétion de `len` blocs, du bloc qui la porte jusqu'à la pointe.
fn dripstone_column(len: i32) -> Vec<&'static str> {
    match len {
        n if n <= 0 => vec![],
        1 => vec!["tip"],
        2 => vec!["frustum", "tip"],
        n => {
            let mut v = vec!["base"];
            v.extend(std::iter::repeat_n("middle", (n - 3) as usize));
            v.extend(["frustum", "tip"]);
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::generator::Column;

    fn palette() -> (crate::data::GameData, Palette) {
        let data = crate::data::GameData::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
        )
        .unwrap();
        let p = Palette::new(&|n| data.state_from_spec(n));
        (data, p)
    }

    /// Nombre de blocs de chaque sorte (nom court) dans ces chunks, sous le sol.
    fn census(
        data: &crate::data::GameData,
        columns: &[(Column, [[i32; 16]; 16])],
    ) -> HashMap<String, usize> {
        let mut out = HashMap::new();
        for (c, tops) in columns {
            for x in 0..16 {
                for z in 0..16 {
                    for y in MIN_Y..tops[x][z] - 6 {
                        let name = data
                            .block_name(c.get(x, y, z))
                            .unwrap_or("?")
                            .trim_start_matches("minecraft:")
                            .to_string();
                        *out.entry(name).or_insert(0) += 1;
                    }
                }
            }
        }
        out
    }

    fn chunks(v: &Vanilla, p: &Palette, list: &[(i32, i32)]) -> Vec<(Column, [[i32; 16]; 16])> {
        list.iter()
            .map(|&(cx, cz)| {
                let c = v.generate(p, cx, cz);
                let mut tops = [[0; 16]; 16];
                for (x, row) in tops.iter_mut().enumerate() {
                    for (z, t) in row.iter_mut().enumerate() {
                        *t = v.column_top(cx * 16 + x as i32, cz * 16 + z as i32);
                    }
                }
                (c, tops)
            })
            .collect()
    }

    /// Le sous-sol a ce qu'on attend : nappes, filons, minerais du jeu, et chaque sorte de
    /// grotte a son décor.
    #[test]
    fn underground_has_the_game_features() {
        let (data, p) = palette();
        let v = Vanilla::new(42);
        let list: Vec<(i32, i32)> = (0..64)
            .map(|i| ((i % 8) * 5 - 20, (i / 8) * 5 - 20))
            .collect();
        let n = census(&data, &chunks(&v, &p, &list));
        let get = |k: &str| *n.get(k).unwrap_or(&0);
        let mut sorted: Vec<_> = n.iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(a.1));
        for (k, c) in sorted.iter().take(60) {
            println!("{:>9} {}", c, k);
        }
        for ore in [
            "coal_ore",
            "iron_ore",
            "copper_ore",
            "deepslate_iron_ore",
            "deepslate_gold_ore",
            "deepslate_redstone_ore",
            "deepslate_diamond_ore",
            "deepslate_lapis_ore",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "gravel",
        ] {
            assert!(get(ore) > 0, "pas de {}", ore);
        }
        // Part des grottes noyées, sous la terre ferme seulement
        let (mut wet, mut dry) = (0, 0);
        for (c, tops) in chunks(&v, &p, &list) {
            for x in 0..16 {
                for z in 0..16 {
                    if tops[x][z] < SEA_LEVEL + 3 {
                        continue;
                    }
                    for y in LAVA_LEVEL..tops[x][z] - 12 {
                        let b = c.get(x, y, z);
                        if b == p.water {
                            wet += 1;
                        } else if b == p.air {
                            dry += 1;
                        }
                    }
                }
            }
        }
        println!(
            "grottes sous la terre ferme : {} blocs d'eau, {} d'air",
            wet, dry
        );
        assert!(
            get("water") > 1000,
            "pas de nappes d'eau : {}",
            get("water")
        );
        assert!(
            get("raw_copper_block") + get("raw_iron_block") > 0,
            "pas de filon"
        );
        // Du diamant mais rare (de l'ordre de 4 par chunk dans le jeu, une partie fuit l'air)
        let diamonds = get("diamond_ore") + get("deepslate_diamond_ore");
        assert!(diamonds > 64 && diamonds < 64 * 30, "{} diamants", diamonds);
        assert!(get("air") > 0);
    }

    /// Tous les blocs du sous-sol existent sous ce nom et avec ces états dans les données du jeu.
    #[test]
    fn underground_blocks_exist_in_the_game_data() {
        let (data, _) = palette();
        for spec in block_specs() {
            assert!(
                data.state_from_spec(&format!("minecraft:{}", spec))
                    .is_some(),
                "bloc inconnu des données du jeu : {}",
                spec
            );
        }
    }

    /// Les décors des grottes : on cherche un chunk de chaque biome souterrain.
    #[test]
    fn cave_biomes_are_decorated() {
        let (data, p) = palette();
        let v = Vanilla::new(42);
        let want: [(B, &[&str]); 3] = [
            (B::LushCaves, &["moss_block", "cave_vines"]),
            (B::DripstoneCaves, &["dripstone_block", "pointed_dripstone"]),
            (B::DeepDark, &["sculk"]),
        ];
        for (biome, blocks) in want {
            let mut found = None;
            'search: for r in 0..100 {
                for (dx, dz) in super::super::ring(r) {
                    let (x, z) = (dx * 48 + 8, dz * 48 + 8);
                    let c = v.blended_climate(x, z);
                    let top = v.column_top(x, z);
                    if v.biome_at(&c, top - 40, top) == biome || v.biome_at(&c, -40, top) == biome {
                        found = Some((x.div_euclid(16), z.div_euclid(16)));
                        break 'search;
                    }
                }
            }
            let (cx, cz) = found.unwrap_or_else(|| panic!("pas de {:?}", biome));
            let list: Vec<(i32, i32)> = (-3..=3)
                .flat_map(|a| (-3..=3).map(move |b| (cx + a, cz + b)))
                .collect();
            let n = census(&data, &chunks(&v, &p, &list));
            for b in blocks {
                let count = *n.get(*b).unwrap_or(&0);
                println!(
                    "{:?} autour du chunk {} {} : {} {}",
                    biome, cx, cz, count, b
                );
                assert!(count > 0, "pas de {} dans {:?}", b, biome);
            }
        }
    }

    /// Les géodes et les ravins existent, et sont les mêmes vus de deux chunks voisins.
    #[test]
    fn geodes_and_ravines_exist() {
        let (data, p) = palette();
        let v = Vanilla::new(42);
        let mut geode = None;
        'g: for cx in -20..20 {
            for cz in -20..20 {
                if let Some(g) = v
                    .geodes_near(cx, cz)
                    .into_iter()
                    .find(|g| g.center.0.div_euclid(16) == cx && g.center.2.div_euclid(16) == cz)
                {
                    geode = Some((cx, cz, g.center));
                    break 'g;
                }
            }
        }
        let (cx, cz, (gx, gy, gz)) = geode.expect("aucune géode");
        let c = v.generate(&p, cx, cz);
        let name = |c: &Column, x: i32, y: i32, z: i32| {
            data.block_name(c.get(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize))
                .unwrap_or("?")
                .to_string()
        };
        let mut seen = std::collections::HashSet::new();
        for x in (gx - 7).max(cx * 16)..=(gx + 7).min(cx * 16 + 15) {
            for z in (gz - 7).max(cz * 16)..=(gz + 7).min(cz * 16 + 15) {
                for y in gy - 7..=gy + 7 {
                    seen.insert(name(&c, x, y, z));
                }
            }
        }
        for b in [
            "minecraft:amethyst_block",
            "minecraft:calcite",
            "minecraft:smooth_basalt",
        ] {
            assert!(seen.contains(b), "géode sans {} : {:?}", b, seen);
        }
        let mut ravine = None;
        'r: for cx in -40..40 {
            for cz in -40..40 {
                if !v.ravines(cx, cz).cuts.is_empty() {
                    ravine = Some((cx, cz));
                    break 'r;
                }
            }
        }
        assert!(ravine.is_some(), "aucun ravin");
    }
}
#[cfg(test)]
mod stats {
    use super::*;
    #[test]
    #[ignore]
    fn climate_stats() {
        let v = Vanilla::new(42);
        let (mut n, mut lush, mut drip, mut dark) = (0, 0, 0, 0);
        for i in -100..100 {
            for j in -100..100 {
                let c = v.climate(i * 64, j * 64);
                n += 1;
                lush += (c.humidity > super::super::LUSH_HUMIDITY) as i32;
                drip += (c.continentalness > super::super::DRIPSTONE_CONTINENTALNESS) as i32;
                dark += (c.erosion < -0.225 && c.continentalness > 0.0) as i32;
            }
        }
        let mut hs = Vec::new();
        let mut cs = Vec::new();
        for i in -100..100 {
            for j in -100..100 {
                let c = v.climate(i * 64, j * 64);
                hs.push(c.humidity);
                cs.push(c.continentalness);
            }
        }
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |v: &Vec<f64>, f: f64| v[(v.len() as f64 * f) as usize];
        println!(
            "humidité 50/80/90/95 : {:.2} {:.2} {:.2} {:.2}",
            q(&hs, 0.5),
            q(&hs, 0.8),
            q(&hs, 0.9),
            q(&hs, 0.95)
        );
        println!(
            "continentalité 50/80/90/95 : {:.2} {:.2} {:.2} {:.2}",
            q(&cs, 0.5),
            q(&cs, 0.8),
            q(&cs, 0.9),
            q(&cs, 0.95)
        );
        println!(
            "lush {:.1}% drip {:.1}% dark {:.1}%",
            lush as f64 * 100.0 / n as f64,
            drip as f64 * 100.0 / n as f64,
            dark as f64 * 100.0 / n as f64
        );
    }
}
#[cfg(test)]
mod picture {
    use super::*;
    /// Coupe verticale en image (`COUPE_Z`, `COUPE_GRAINE`) : /tmp/coupe.ppm
    #[test]
    #[ignore]
    fn coupe() {
        let data = crate::data::GameData::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
        )
        .unwrap();
        let p = Palette::new(&|n| data.state_from_spec(n));
        let seed: u64 = std::env::var("COUPE_GRAINE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(42);
        let z: i32 = std::env::var("COUPE_Z")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(8);
        let x0: i32 = std::env::var("COUPE_X")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(-256);
        let v = Vanilla::new(seed);
        let (w, h) = (512i32, (MAX_Y - MIN_Y + 1) - 100);
        let mut img = vec![0u8; (w * h * 3) as usize];
        for cx in x0.div_euclid(16)..(x0 + w).div_euclid(16) {
            let c = v.generate(&p, cx, z.div_euclid(16));
            for lx in 0..16 {
                let x = cx * 16 + lx - x0;
                if !(0..w).contains(&x) {
                    continue;
                }
                for y in MIN_Y..MIN_Y + h {
                    let name = data
                        .block_name(c.get(lx as usize, y, z.rem_euclid(16) as usize))
                        .unwrap_or("?")
                        .trim_start_matches("minecraft:");
                    let col: [u8; 3] = match name {
                        "air" => [200, 230, 255],
                        "water" => [40, 80, 220],
                        "lava" => [255, 110, 0],
                        "stone" => [125, 125, 125],
                        "deepslate" => [70, 70, 75],
                        "tuff" => [100, 105, 90],
                        "granite" => [160, 110, 90],
                        "diorite" => [200, 200, 200],
                        "andesite" => [140, 140, 140],
                        "dirt" | "grass_block" => [120, 80, 40],
                        "moss_block" | "moss_carpet" => [80, 160, 40],
                        "dripstone_block" | "pointed_dripstone" => [160, 120, 90],
                        "sculk" | "sculk_vein" => [10, 40, 60],
                        "calcite" | "amethyst_block" | "budding_amethyst" | "smooth_basalt" => {
                            [180, 80, 220]
                        }
                        "bedrock" => [0, 0, 0],
                        n if n.ends_with("_ore") || n.starts_with("raw_") => [255, 220, 0],
                        n if n.contains("leaves") || n.contains("log") => [20, 120, 20],
                        "sand" | "sandstone" | "gravel" => [220, 210, 150],
                        _ => [255, 0, 255],
                    };
                    let i = (((h - 1 - (y - MIN_Y)) * w + x) * 3) as usize;
                    img[i..i + 3].copy_from_slice(&col);
                }
            }
        }
        let mut out = format!("P6 {} {} 255\n", w, h).into_bytes();
        out.extend(img);
        std::fs::write("/tmp/coupe.ppm", out).unwrap();
    }
}
