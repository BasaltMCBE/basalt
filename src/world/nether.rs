//! Le Nether : la caverne et ses biomes, les forteresses, les vestiges de bastion et les
//! fossiles de la vallée des âmes.
//!
//! Comme le reste du terrain, tout se déduit de la graine. Les forteresses et les bastions
//! se partagent une même grille, comme dans le jeu (Java : « nether_complexes », une case de
//! 27 chunks de côté, au moins 4 chunks entre deux départs) : chaque case reçoit une
//! forteresse (deux fois sur cinq) ou un bastion (trois fois sur cinq, jamais dans les deltas
//! de basalte). Une structure se calcule en entier une fois (son « plan », gardé en mémoire),
//! puis chaque chunk qu'elle touche y prend sa part.
//!
//! Les pièces ne sont pas celles des plans officiels du jeu (qui appartiennent à Mojang) :
//! elles sont faites à la main dans leur esprit. Une forteresse est un réseau de ponts entre
//! des carrefours, avec un château de couloirs fermés, une salle aux verrues et des trônes où
//! veillent les générateurs de blazes. Un bastion est l'un des quatre vestiges du jeu :
//! logements, écuries des hoglins, salle du trésor ou pont.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::generator::{
    mix, Biome, Column, Palette, Perlin, Rng, NETHER_CRIMSON, NETHER_DELTAS, NETHER_SOUL_VALLEY,
    NETHER_WARPED, NETHER_WASTES, SECTIONS,
};
use super::structures::{Loot, D};
use super::{MAX_Y, MIN_Y};

/// Grille des forteresses et des bastions, en chunks (celle du jeu Java).
const SPACING: i32 = 27;
const SEPARATION: i32 = 4;
const SALT: u64 = 30_084_232;
/// Une structure déborde d'au plus ce nombre de chunks autour de son chunk de départ.
const REACH: i32 = 6;
/// Grille des portails en ruine, en chunks (la même qu'à la surface dans le jeu Java).
const PORTAL_SPACING: i32 = 40;
const PORTAL_SEPARATION: i32 = 15;
const PORTAL_SALT: u64 = 34_222_645;
/// Plans gardés en mémoire, au plus.
const CACHE: usize = 256;
/// Pas entre deux carrefours d'une forteresse, en blocs.
const CELL: i32 = 19;
/// Une forteresse s'étend d'au plus ce nombre de pas autour de son départ.
const CELLS: i32 = 3;

/// Ce qui se dresse sur une case de la grille.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Site {
    Fortress,
    Bastion(Bastion),
    /// Portail en ruine : un cadre d'obsidienne brisé sur un socle de pierre noire
    RuinedPortal,
}

/// Les quatre vestiges de bastion du jeu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bastion {
    /// Logements : trois étages de cellules autour d'une cour
    Housing,
    /// Écuries : des enclos de hoglins sous une grande halle
    Stables,
    /// Salle du trésor : un bloc d'or et de pierre noire entouré de lave
    Treasure,
    /// Pont : une longue passerelle jusqu'à une tour de garde
    Bridge,
}

/// Une structure calculée : ses blocs, coffres, générateurs et habitants, rangés par chunk.
#[derive(Default)]
pub struct Complex {
    /// Ce qui est bâti, et où (None : rien sur cette case)
    pub site: Option<(Site, (i32, i32, i32))>,
    blocks: HashMap<(i32, i32), Vec<(u8, i16, u8, u32)>>,
    chests: HashMap<(i32, i32), Vec<(u8, i16, u8, Loot)>>,
    spawners: HashMap<(i32, i32), Vec<(u8, i16, u8, &'static str)>>,
    mobs: HashMap<(i32, i32), Vec<((i32, i32, i32), &'static str)>>,
    /// Volumes des pièces (x0, y0, z0, x1, y1, z1) : c'est là qu'apparaissent les créatures
    /// propres à la forteresse
    boxes: Vec<[i32; 6]>,
    /// Sols où peut naître une créature de la forteresse
    floors: Vec<(i32, i32, i32)>,
}

impl Complex {
    /// Ce point est-il dans une pièce de la structure ?
    pub fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        self.boxes
            .iter()
            .any(|b| x >= b[0] && y >= b[1] && z >= b[2] && x <= b[3] && y <= b[4] && z <= b[5])
    }
}

/// Le Nether d'un monde : ses bruits et les plans de ses structures.
pub struct Nether {
    seed: u64,
    shape: Perlin,
    patch: Perlin,
    climate: Perlin,
    plans: Mutex<HashMap<(bool, i32, i32), Arc<Complex>>>,
}

impl Nether {
    pub fn new(seed: u64) -> Nether {
        Nether {
            seed,
            shape: Perlin::new(seed ^ 0x4e45),
            patch: Perlin::new(seed ^ 0x534f),
            climate: Perlin::new(seed ^ 0x4249),
            plans: Mutex::new(HashMap::new()),
        }
    }

    /// Biome à cet endroit : de grandes régions, tirées de deux bruits lents.
    pub fn biome(&self, x: i32, z: i32) -> u8 {
        let n = &self.climate;
        let (t, h) = (
            n.noise2(x as f64 / 230.0, z as f64 / 230.0),
            n.noise2(x as f64 / 230.0 + 500.0, z as f64 / 230.0 - 300.0),
        );
        match (t, h) {
            (t, h) if t > 0.18 && h > 0.0 => NETHER_CRIMSON,
            (t, _) if t > 0.18 => NETHER_DELTAS,
            (t, h) if t < -0.18 && h > 0.0 => NETHER_WARPED,
            (t, _) if t < -0.18 => NETHER_SOUL_VALLEY,
            _ => NETHER_WASTES,
        }
    }

    /// La roche de la caverne (avant structures) : pleine près du sol et du plafond, creusée
    /// de grandes salles entre les deux. Sous la lave (y ≤ 31), « vide » veut dire lave.
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool {
        if y <= 0 || y >= 127 {
            return true;
        }
        let (wx, wz, yf) = (x as f64, z as f64, y as f64);
        let edge = ((20.0 - yf) / 20.0).max(0.0) + ((yf - 104.0) / 20.0).max(0.0);
        let density = self.shape.noise3(wx / 56.0, yf / 30.0, wz / 56.0)
            + 0.45 * self.shape.noise3(wx / 21.0, yf / 14.0, wz / 21.0)
            + edge * 1.6
            - 0.05;
        density > 0.0
    }

    /// Premier sol au-dessus de la lave en (x, z), entre `from` et 110, avec trois blocs
    /// d'air au-dessus : la hauteur où l'on s'y tient.
    pub fn floor(&self, x: i32, z: i32, from: i32) -> Option<i32> {
        (from.max(32)..110)
            .find(|y| {
                self.solid(x, *y, z)
                    && !self.solid(x, y + 1, z)
                    && !self.solid(x, y + 2, z)
                    && !self.solid(x, y + 3, z)
            })
            .map(|y| y + 1)
    }

    /// Génère un chunk du Nether.
    pub fn column(&self, b: &Palette, cx: i32, cz: i32) -> Column {
        let height = (MAX_Y - MIN_Y + 1) as usize;
        let mut blocks = vec![b.air; 16 * 16 * height];
        let at = |x: usize, z: usize, y: i32| (x * 16 + z) * height + (y - MIN_Y) as usize;
        let n = |name: &str| b.named.get(name).copied().unwrap_or(b.stone);
        let (rack, glow, quartz, gold, debris, magma, gravel) = (
            n("netherrack"),
            n("glowstone"),
            n("quartz_ore"),
            n("nether_gold_ore"),
            n("ancient_debris"),
            n("magma"),
            b.gravel,
        );
        let (soul_sand, soul_soil, basalt, blackstone) =
            (n("soul_sand"), n("soul_soil"), n("basalt"), n("blackstone"));
        // La forme de la caverne, avec deux colonnes de marge : les grands champignons
        // débordent sur les colonnes voisines, il faut connaître leur sol
        const M: i32 = 2;
        const W: usize = 20;
        let mut solid = vec![false; W * W * 128];
        let cell = |x: i32, z: i32, y: usize| ((x + M) as usize * W + (z + M) as usize) * 128 + y;
        for x in -M..16 + M {
            for z in -M..16 + M {
                for y in 0..128usize {
                    solid[cell(x, z, y)] = self.solid(cx * 16 + x, y as i32, cz * 16 + z);
                }
            }
        }
        // Le premier sol au-dessus de la lave, avec au moins trois blocs d'air dessus
        let floor_of = |x: i32, z: i32| {
            (32..110usize).find(|y| {
                solid[cell(x, z, *y)]
                    && !solid[cell(x, z, *y + 1)]
                    && !solid[cell(x, z, *y + 2)]
                    && !solid[cell(x, z, *y + 3)]
            })
        };
        let roll_at = |wx: i32, wz: i32, salt: u64| mix(self.seed, wx as i64, wz as i64, salt);
        for x in 0..16usize {
            for z in 0..16usize {
                let (bx, bz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                let (wx, wz) = (bx as f64, bz as f64);
                let biome = self.biome(bx, bz);
                let sandy = self.patch.noise2(wx / 40.0, wz / 40.0) > 0.35;
                let gravelly = self.patch.noise2(wx / 30.0 - 90.0, wz / 30.0) > 0.45;
                let lit = self.patch.noise2(wx / 9.0 + 300.0, wz / 9.0) > 0.55;
                let here = |y: usize| solid[cell(x as i32, z as i32, y)];
                for y in 0..128usize {
                    let roll = mix(self.seed, bx as i64, bz as i64, y as u64) % 1000;
                    let floor = here(y) && y < 127 && !here(y + 1);
                    let under = here(y) && y < 126 && !floor && !here(y + 2);
                    let block = if y == 0
                        || y == 127
                        || (!(4..=123).contains(&y) && roll.is_multiple_of(3))
                    {
                        b.bedrock
                    } else if !here(y) {
                        // (mer de lave au fond ; grappes de pierre lumineuse sous les plafonds)
                        if y <= 31 {
                            b.lava
                        } else if lit && y > 45 && here(y + 1) {
                            glow
                        } else {
                            b.air
                        }
                    } else if floor && (27..=36).contains(&y) && roll < 300 {
                        magma
                    } else if (floor || under) && y > 31 {
                        // Le sol de chaque biome
                        match biome {
                            NETHER_CRIMSON if floor => n("crimson_nylium"),
                            NETHER_WARPED if floor => n("warped_nylium"),
                            NETHER_SOUL_VALLEY => {
                                if roll.is_multiple_of(2) {
                                    soul_sand
                                } else {
                                    soul_soil
                                }
                            }
                            NETHER_DELTAS => match roll % 10 {
                                0 => magma,
                                1..=4 => blackstone,
                                _ => basalt,
                            },
                            NETHER_WASTES if sandy && y < 45 => soul_sand,
                            NETHER_WASTES if gravelly && y < 70 => gravel,
                            _ => rack,
                        }
                    } else if (8..=22).contains(&y) && roll == 999 {
                        debris
                    } else if roll < 9 {
                        quartz
                    } else if roll < 12 {
                        gold
                    } else if biome == NETHER_DELTAS && roll.is_multiple_of(7) {
                        blackstone
                    } else {
                        rack
                    };
                    blocks[at(x, z, y as i32)] = block;
                }
                // Ce qui pousse sur le sol
                if let Some(f) = floor_of(x as i32, z as i32) {
                    let roll = roll_at(bx, bz, 7) % 100;
                    let plant = match biome {
                        NETHER_CRIMSON => match roll {
                            0..=11 => Some(n("crimson_roots")),
                            12..=14 => Some(n("crimson_fungus")),
                            _ => None,
                        },
                        NETHER_WARPED => match roll {
                            0..=9 => Some(n("warped_roots")),
                            10..=15 => Some(n("nether_sprouts")),
                            16..=18 => Some(n("warped_fungus")),
                            _ => None,
                        },
                        NETHER_WASTES => match roll {
                            0 => Some(n("brown_mushroom")),
                            1 => Some(n("red_mushroom")),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(plant) = plant {
                        blocks[at(x, z, f as i32 + 1)] = plant;
                    }
                    // Vallée des âmes : des colonnes de basalte, du sol au plafond
                    if biome == NETHER_SOUL_VALLEY && roll_at(bx >> 1, bz >> 1, 11) % 70 == 0 {
                        let mut y = f + 1;
                        while y < 126 && !here(y) {
                            blocks[at(x, z, y as i32)] = basalt;
                            y += 1;
                        }
                    }
                }
                // Les grands champignons des forêts : un pied, un chapeau de trois couches
                for tx in x as i32 - M..=x as i32 + M {
                    for tz in z as i32 - M..=z as i32 + M {
                        let (wtx, wtz) = (cx * 16 + tx, cz * 16 + tz);
                        let kind = self.biome(wtx, wtz);
                        if !matches!(kind, NETHER_CRIMSON | NETHER_WARPED)
                            || roll_at(wtx, wtz, 21) % 42 != 0
                        {
                            continue;
                        }
                        let Some(f) = floor_of(tx, tz) else { continue };
                        let room = (f + 1..126)
                            .take_while(|y| !solid[cell(tx, tz, *y)])
                            .count();
                        let tall = (4 + roll_at(wtx, wtz, 22) % 6) as usize;
                        if room < tall + 4 {
                            continue;
                        }
                        let (stem, cap) = if kind == NETHER_CRIMSON {
                            (n("crimson_stem"), n("nether_wart_block"))
                        } else {
                            (n("warped_stem"), n("warped_wart_block"))
                        };
                        let (dx, dz) = ((tx - x as i32).abs(), (tz - z as i32).abs());
                        let top = f + tall;
                        if dx == 0 && dz == 0 {
                            for y in f + 1..=top {
                                blocks[at(x, z, y as i32)] = stem;
                            }
                            blocks[at(x, z, top as i32 + 1)] = cap;
                            continue;
                        }
                        // (chapeau : large de 5 en bas, de 3 au sommet, coins arrondis)
                        for (layer, radius) in [(top - 1, 2), (top, 2), (top + 1, 1)] {
                            if dx.max(dz) <= radius
                                && !(dx == radius && dz == radius && radius == 2)
                                && (layer != top - 1 || dx.max(dz) == 2)
                            {
                                let slot = at(x, z, layer as i32);
                                if blocks[slot] == b.air {
                                    blocks[slot] = if roll_at(bx, bz, layer as u64 + 40) % 9 == 0 {
                                        n("shroomlight")
                                    } else {
                                        cap
                                    };
                                }
                            }
                        }
                    }
                }
            }
        }
        // Fossiles de la vallée des âmes : un squelette d'os à moitié enfoui
        if self.biome(cx * 16 + 8, cz * 16 + 8) == NETHER_SOUL_VALLEY
            && roll_at(cx, cz, 0x666f) % 4 == 0
        {
            if let Some(f) = floor_of(8, 8) {
                for ((x, y, z), name) in fossil(&mut Rng::new(roll_at(cx, cz, 0x6670)), f as i32) {
                    blocks[at(x as usize, z as usize, y)] = n(name);
                }
            }
        }
        // Forteresses et bastions
        let mut chests = Vec::new();
        let mut spawners = Vec::new();
        for plan in self.near(b, cx, cz) {
            for &(x, y, z, s) in plan
                .blocks
                .get(&(cx, cz))
                .map(|v| v.as_slice())
                .unwrap_or(&[])
            {
                blocks[at(x as usize, z as usize, y as i32)] = s;
            }
            chests.extend_from_slice(
                plan.chests
                    .get(&(cx, cz))
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
            );
            spawners.extend_from_slice(
                plan.spawners
                    .get(&(cx, cz))
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
            );
        }
        let mut column = Column::from_blocks(&blocks, b.air, Biome::Desert);
        column.chests = chests;
        column.spawners = spawners;
        column.biome_ids = Some(vec![self.biome(cx * 16 + 8, cz * 16 + 8); SECTIONS * 64]);
        column
    }

    /// Chunk de départ de la structure dans cette case de la grille.
    fn start(&self, rx: i32, rz: i32) -> (i32, i32) {
        let mut r = Rng::new(mix(self.seed, rx as i64, rz as i64, SALT));
        let range = (SPACING - SEPARATION) as u32;
        (
            rx * SPACING + r.below(range) as i32,
            rz * SPACING + r.below(range) as i32,
        )
    }

    /// Ce qui se bâtit à partir de ce chunk de départ, et où (même calcul que le plan, sans
    /// le bâtir) : une forteresse deux fois sur cinq, sinon un bastion, sauf dans les deltas.
    pub fn site(&self, sx: i32, sz: i32) -> Option<(Site, (i32, i32, i32))> {
        let mut r = Rng::new(mix(self.seed, sx as i64, sz as i64, SALT + 1));
        let (x, z) = (sx * 16 + 8, sz * 16 + 8);
        if r.below(5) < 2 {
            // (hauteur du sol des ponts : de 48 à 70, comme dans le jeu)
            return Some((Site::Fortress, (x, 48 + r.below(23) as i32, z)));
        }
        if self.biome(x, z) == NETHER_DELTAS {
            return None;
        }
        let kind = [
            Bastion::Housing,
            Bastion::Stables,
            Bastion::Treasure,
            Bastion::Bridge,
        ][r.below(4) as usize];
        // (posé sur le premier sol au-dessus de la lave, ou enfoui dans la roche)
        let y = self.floor(x, z, 33).filter(|y| *y <= 80).unwrap_or(40);
        Some((Site::Bastion(kind), (x, y, z)))
    }

    /// Les structures dont un morceau tombe dans ce chunk (calculées au besoin).
    pub fn near(&self, p: &Palette, cx: i32, cz: i32) -> Vec<Arc<Complex>> {
        let mut out = Vec::new();
        let (rx0, rz0) = (cx.div_euclid(SPACING), cz.div_euclid(SPACING));
        for rx in rx0 - 1..=rx0 + 1 {
            for rz in rz0 - 1..=rz0 + 1 {
                let (sx, sz) = self.start(rx, rz);
                if (sx - cx).abs() > REACH || (sz - cz).abs() > REACH {
                    continue;
                }
                let plan = self.plan(p, false, sx, sz);
                if plan.site.is_some() {
                    out.push(plan);
                }
            }
        }
        // (un portail en ruine tient dans les chunks voisins du sien)
        let (rx0, rz0) = (cx.div_euclid(PORTAL_SPACING), cz.div_euclid(PORTAL_SPACING));
        for rx in rx0 - 1..=rx0 + 1 {
            for rz in rz0 - 1..=rz0 + 1 {
                let (sx, sz) = self.portal_start(rx, rz);
                if (sx - cx).abs() <= 1 && (sz - cz).abs() <= 1 {
                    out.push(self.plan(p, true, sx, sz));
                }
            }
        }
        out
    }

    /// Le plan qui part de ce chunk, sur la grille des portails ou sur l'autre.
    fn plan(&self, p: &Palette, portal: bool, sx: i32, sz: i32) -> Arc<Complex> {
        if let Some(c) = self
            .plans
            .lock()
            .ok()
            .and_then(|m| m.get(&(portal, sx, sz)).cloned())
        {
            return c;
        }
        let c = Arc::new(if portal {
            self.build_at(p, sx, sz, Site::RuinedPortal, self.portal_site(sx, sz))
        } else {
            self.build(p, sx, sz)
        });
        if let Ok(mut m) = self.plans.lock() {
            if m.len() >= CACHE {
                m.clear();
            }
            m.insert((portal, sx, sz), c.clone());
        }
        c
    }

    /// Chunk de départ du portail en ruine dans cette case de sa grille.
    fn portal_start(&self, rx: i32, rz: i32) -> (i32, i32) {
        let mut r = Rng::new(mix(self.seed, rx as i64, rz as i64, PORTAL_SALT));
        let range = (PORTAL_SPACING - PORTAL_SEPARATION) as u32;
        (
            rx * PORTAL_SPACING + r.below(range) as i32,
            rz * PORTAL_SPACING + r.below(range) as i32,
        )
    }

    /// Où se pose le portail en ruine qui part de ce chunk : comme dans le jeu, à une hauteur
    /// tirée entre 32 et 100, puis descendu jusqu'au premier sol ; sur la lave s'il n'y en a pas.
    pub fn portal_site(&self, sx: i32, sz: i32) -> (i32, i32, i32) {
        let mut r = Rng::new(mix(self.seed, sx as i64, sz as i64, PORTAL_SALT + 1));
        let (x, z) = (
            sx * 16 + 4 + r.below(8) as i32,
            sz * 16 + 4 + r.below(8) as i32,
        );
        let from = 32 + r.below(69) as i32;
        let y = (32..=from)
            .rev()
            .find(|y| self.solid(x, *y, z) && !self.solid(x, y + 1, z))
            .map(|y| y + 1)
            .unwrap_or(32);
        (x, y, z)
    }

    /// Le plan de la structure qui part de ce chunk (vide s'il n'y a rien).
    pub fn build(&self, p: &Palette, sx: i32, sz: i32) -> Complex {
        let Some((site, at)) = self.site(sx, sz) else {
            return Complex::default();
        };
        self.build_at(p, sx, sz, site, at)
    }

    /// Bâtit cette structure en `at` (le chunk de départ fixe le tirage).
    fn build_at(&self, p: &Palette, sx: i32, sz: i32, site: Site, at: (i32, i32, i32)) -> Complex {
        let mut b = Builder {
            p,
            n: self,
            blocks: HashMap::new(),
            chests: Vec::new(),
            spawners: Vec::new(),
            mobs: Vec::new(),
            boxes: Vec::new(),
            floors: Vec::new(),
        };
        let mut rng = Rng::new(mix(self.seed, sx as i64, sz as i64, 0x6e65_7468));
        match site {
            Site::Fortress => fortress(&mut b, &mut rng, at),
            Site::Bastion(Bastion::Housing) => housing(&mut b, &mut rng, at),
            Site::Bastion(Bastion::Stables) => stables(&mut b, &mut rng, at),
            Site::Bastion(Bastion::Treasure) => treasure(&mut b, &mut rng, at),
            Site::Bastion(Bastion::Bridge) => bridge(&mut b, &mut rng, at),
            Site::RuinedPortal => ruined_portal(&mut b, &mut rng, at),
        }
        let mut out = Complex {
            site: Some((site, at)),
            boxes: b.boxes,
            floors: b.floors,
            ..Complex::default()
        };
        let key =
            |x: i32, y: i32, z: i32| ((x >> 4, z >> 4), ((x & 15) as u8, y as i16, (z & 15) as u8));
        for ((x, y, z), s) in b.blocks {
            let (chunk, (lx, ly, lz)) = key(x, y, z);
            out.blocks.entry(chunk).or_default().push((lx, ly, lz, s));
        }
        for ((x, y, z), loot) in b.chests {
            let (chunk, (lx, ly, lz)) = key(x, y, z);
            out.chests
                .entry(chunk)
                .or_default()
                .push((lx, ly, lz, loot));
        }
        for ((x, y, z), mob) in b.spawners {
            let (chunk, (lx, ly, lz)) = key(x, y, z);
            out.spawners
                .entry(chunk)
                .or_default()
                .push((lx, ly, lz, mob));
        }
        for (pos, mob) in b.mobs {
            out.mobs
                .entry((pos.0 >> 4, pos.2 >> 4))
                .or_default()
                .push((pos, mob));
        }
        out
    }

    /// Les habitants des bastions posés dans ce chunk (piglins, brutes, hoglins) : le serveur
    /// les fait apparaître quand un joueur découvre le chunk.
    pub fn mobs(&self, p: &Palette, cx: i32, cz: i32) -> Vec<((i32, i32, i32), &'static str)> {
        self.near(p, cx, cz)
            .iter()
            .flat_map(|c| c.mobs.get(&(cx, cz)).cloned().unwrap_or_default())
            .collect()
    }

    /// La forteresse dont une pièce contient ce point, s'il y en a une.
    pub fn fortress_at(&self, p: &Palette, x: i32, y: i32, z: i32) -> Option<Arc<Complex>> {
        self.near(p, x >> 4, z >> 4)
            .into_iter()
            .find(|c| matches!(c.site, Some((Site::Fortress, _))) && c.contains(x, y, z))
    }

    /// Un sol de forteresse proche de (x, z) où faire naître une de ses créatures (`pick`
    /// choisit lequel), s'il y a une forteresse à moins de 100 blocs environ.
    pub fn fortress_floor(
        &self,
        p: &Palette,
        x: i32,
        z: i32,
        pick: u32,
    ) -> Option<(i32, i32, i32)> {
        let plan = self
            .near(p, x >> 4, z >> 4)
            .into_iter()
            .find(|c| matches!(c.site, Some((Site::Fortress, _))))?;
        let close: Vec<&(i32, i32, i32)> = plan
            .floors
            .iter()
            .filter(|f| (f.0 - x).abs() <= 64 && (f.2 - z).abs() <= 64)
            .collect();
        (!close.is_empty()).then(|| *close[pick as usize % close.len()])
    }

    /// La structure de cette sorte (`fortress` : forteresse, sinon bastion) la plus proche de
    /// (x, z), dans un rayon d'environ 10 000 blocs.
    pub fn locate(&self, fortress: bool, x: i32, z: i32) -> Option<(i32, i32, i32)> {
        let (rx0, rz0) = ((x >> 4).div_euclid(SPACING), (z >> 4).div_euclid(SPACING));
        let dist = |p: &(i32, i32, i32)| ((p.0 - x) as i64).pow(2) + ((p.2 - z) as i64).pow(2);
        let mut best: Option<(i32, i32, i32)> = None;
        let mut found_at = None;
        for r in 0..=24 {
            if matches!(found_at, Some(f) if r > f + 1) {
                break;
            }
            for dx in -r..=r {
                let dx: i32 = dx;
                for dz in -r..=r {
                    if dx.abs().max(i32::abs(dz)) != r {
                        continue;
                    }
                    let (sx, sz) = self.start(rx0 + dx, rz0 + dz);
                    let Some((site, at)) = self.site(sx, sz) else {
                        continue;
                    };
                    if (site == Site::Fortress) != fortress {
                        continue;
                    }
                    found_at.get_or_insert(r);
                    if best.map(|b| dist(&at) < dist(&b)).unwrap_or(true) {
                        best = Some(at);
                    }
                }
            }
        }
        best
    }
}

impl Nether {
    /// Le portail en ruine le plus proche de (x, z) (cherché dans les 25 cases de 640 blocs autour).
    pub fn locate_portal(&self, x: i32, z: i32) -> Option<(i32, i32, i32)> {
        let (rx0, rz0) = (
            (x >> 4).div_euclid(PORTAL_SPACING),
            (z >> 4).div_euclid(PORTAL_SPACING),
        );
        let dist = |p: &(i32, i32, i32)| ((p.0 - x) as i64).pow(2) + ((p.2 - z) as i64).pow(2);
        (-2..=2i32)
            .flat_map(|dx| (-2..=2i32).map(move |dz| (dx, dz)))
            .map(|(dx, dz)| {
                let (sx, sz) = self.portal_start(rx0 + dx, rz0 + dz);
                self.portal_site(sx, sz)
            })
            .min_by_key(dist)
    }
}

/// Portail en ruine du Nether : un cadre d'obsidienne (et d'obsidienne pleureuse) à moitié
/// écroulé, debout ou couché, parfois géant, sur un socle troué de pierre noire, de briques,
/// de magma et de lave, avec un bloc d'or et un coffre.
fn ruined_portal(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    let giant = rng.below(20) == 0;
    let (w, h) = if giant {
        (6 + rng.below(3) as i32, 8 + rng.below(3) as i32)
    } else {
        (4, 5)
    };
    let along_x = rng.below(2) == 0;
    let lying = !giant && rng.below(8) == 0;
    let reach = if giant { 40 } else { 20 };
    // Le socle, et de l'air au-dessus pour que le portail se voie dans la roche
    for dx in -6i32..=6 {
        for dz in -6i32..=6 {
            let d = dx * dx + dz * dz;
            if d > reach {
                continue;
            }
            let (px, pz) = (x + dx, z + dz);
            if d <= 8 {
                b.pillar(px, y - 2, pz, "blackstone");
            }
            if rng.below(5) != 0 {
                let floor = match rng.below(10) {
                    0..=3 => "blackstone",
                    4 | 5 => "polished_blackstone_bricks",
                    6 => "cracked_polished_blackstone_bricks",
                    7 => "magma",
                    _ => "netherrack",
                };
                b.set((px, y - 1, pz), floor);
            }
            if d < reach {
                for dy in 0..=h {
                    if b.n.solid(px, y + dy, pz) {
                        b.set((px, y + dy, pz), "air");
                    }
                }
            }
        }
    }
    // Quelques flaques de lave dans le socle
    for _ in 0..2 + rng.below(3) {
        let (dx, dz) = (rng.below(9) as i32 - 4, rng.below(9) as i32 - 4);
        if dx * dx + dz * dz <= reach && (dx.abs() > 1 || dz.abs() > 1) {
            b.set((x + dx, y - 1, z + dz), "lava");
        }
    }
    // Le cadre : un quart des blocs manquent, tombés au pied du portail
    for i in 0..w {
        for j in 0..h {
            if i != 0 && i != w - 1 && j != 0 && j != h - 1 {
                continue;
            }
            let (a, c) = (i - w / 2, j);
            let pos = match (lying, along_x) {
                (false, true) => (x + a, y + c, z),
                (false, false) => (x, y + c, z + a),
                (true, true) => (x + a, y, z + c - h / 2),
                (true, false) => (x + c - h / 2, y, z + a),
            };
            if rng.below(100) < 25 {
                if rng.below(2) == 0 {
                    let (dx, dz) = (rng.below(7) as i32 - 3, rng.below(7) as i32 - 3);
                    b.set((x + dx, y, z + dz), "obsidian");
                }
                continue;
            }
            b.set(
                pos,
                if rng.below(100) < 12 {
                    "crying_obsidian"
                } else {
                    "obsidian"
                },
            );
        }
    }
    // Le bloc d'or et le coffre, posés sur un socle intact
    b.set((x - 3, y - 1, z - 3), "blackstone");
    b.set((x - 3, y, z - 3), "gold_block");
    b.set((x + 3, y - 1, z + 3), "blackstone");
    b.chest(
        (x + 3, y, z + 3),
        DIRS[rng.below(4) as usize],
        Loot::RuinedPortal,
    );
}

/// Un fossile de la vallée des âmes, au milieu d'un chunk (x, z locaux) posé sur le sol en
/// `floor` : une échine et ses côtes, ou un crâne, d'os blanchis en partie enfouis.
pub(crate) fn fossil(rng: &mut Rng, floor: i32) -> Vec<((i32, i32, i32), &'static str)> {
    let mut out = Vec::new();
    let sink = rng.below(3) as i32;
    let along_x = rng.below(2) == 0;
    let spine = |i: i32, side: i32| if along_x { (i, side) } else { (side, i) };
    let (axis, across) = if along_x {
        ("bone_block[pillar_axis=x]", "bone_block[pillar_axis=z]")
    } else {
        ("bone_block[pillar_axis=z]", "bone_block[pillar_axis=x]")
    };
    if rng.below(3) == 0 {
        // Un crâne : un bloc creux de 4 × 4 × 4, les orbites ouvertes
        for i in 0..4 {
            for j in 0..4 {
                for h in 0..4 {
                    let shell = i == 0 || i == 3 || j == 0 || j == 3 || h == 0 || h == 3;
                    let eye = h == 2 && j == 0 && (i == 1 || i == 2);
                    if shell && !eye && rng.below(8) != 0 {
                        let (x, z) = spine(6 + i, 6 + j);
                        out.push(((x, floor - sink + h, z), "bone_block"));
                    }
                }
            }
        }
        return out;
    }
    // Une échine longue de 8 à 10 blocs, des côtes tous les deux blocs qui retombent
    let len = 8 + rng.below(3) as i32;
    let top = floor + 3 - sink;
    for i in 0..len {
        let (x, z) = spine(3 + i, 8);
        out.push(((x, top, z), axis));
        if i % 2 == 1 && i < len - 1 {
            for side in [-1, 1] {
                for k in 1..=3 {
                    if rng.below(7) == 0 {
                        continue;
                    }
                    let (x, z) = spine(3 + i, 8 + side * k);
                    let y = top - (k - 1).max(0) - (k == 3) as i32;
                    out.push(((x, y, z), if k == 1 { across } else { "bone_block" }));
                }
            }
        }
    }
    out
}

// --- Construction ------------------------------------------------------------------------

struct Builder<'a> {
    p: &'a Palette,
    n: &'a Nether,
    blocks: HashMap<(i32, i32, i32), u32>,
    chests: Vec<((i32, i32, i32), Loot)>,
    spawners: Vec<((i32, i32, i32), &'static str)>,
    mobs: Vec<((i32, i32, i32), &'static str)>,
    boxes: Vec<[i32; 6]>,
    floors: Vec<(i32, i32, i32)>,
}

impl Builder<'_> {
    fn state(&self, name: &str) -> u32 {
        if name == "air" {
            return self.p.air;
        }
        match self.p.named.get(name) {
            Some(s) => *s,
            None => {
                debug_assert!(false, "bloc du Nether non déclaré : {}", name);
                self.p.stone
            }
        }
    }
    /// (entre la roche mère du fond et celle du plafond)
    fn set(&mut self, pos: (i32, i32, i32), name: &str) {
        if (1..=126).contains(&pos.1) {
            let s = self.state(name);
            self.blocks.insert(pos, s);
        }
    }
    fn fill(&mut self, a: (i32, i32, i32), c: (i32, i32, i32), name: &str) {
        let s = self.state(name);
        for x in a.0.min(c.0)..=a.0.max(c.0) {
            for y in a.1.min(c.1).max(1)..=a.1.max(c.1).min(126) {
                for z in a.2.min(c.2)..=a.2.max(c.2) {
                    self.blocks.insert((x, y, z), s);
                }
            }
        }
    }
    /// Le bloc posé ici par la structure, s'il y en a un.
    fn has(&self, pos: (i32, i32, i32)) -> bool {
        self.blocks
            .get(&pos)
            .map(|s| *s != self.p.air)
            .unwrap_or(false)
    }
    /// Un pilier qui descend de `top` jusqu'à la roche (à travers la lave).
    fn pillar(&mut self, x: i32, top: i32, z: i32, name: &str) {
        let mut y = top;
        while y > 1 && !self.n.solid(x, y, z) && !self.has((x, y, z)) {
            self.set((x, y, z), name);
            y -= 1;
        }
    }
    fn chest(&mut self, pos: (i32, i32, i32), front: D, loot: Loot) {
        self.set(
            pos,
            &format!("chest[minecraft:cardinal_direction={}]", front.name()),
        );
        self.chests.push((pos, loot));
    }
    fn spawner(&mut self, pos: (i32, i32, i32), mob: &'static str) {
        self.set(pos, "mob_spawner");
        self.spawners.push((pos, mob));
    }
    fn room(&mut self, a: (i32, i32, i32), c: (i32, i32, i32)) {
        self.boxes.push([
            a.0.min(c.0),
            a.1.min(c.1),
            a.2.min(c.2),
            a.0.max(c.0),
            a.1.max(c.1),
            a.2.max(c.2),
        ]);
    }
}

/// Position à `t` blocs de `from` dans la direction `d`, décalée de `off` sur le côté.
fn along(from: (i32, i32), d: D, t: i32, off: i32) -> (i32, i32) {
    let (sx, sz) = d.step();
    let (ox, oz) = d.turn(1).step();
    (from.0 + sx * t + ox * off, from.1 + sz * t + oz * off)
}

// --- Forteresse ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Node {
    /// Carrefour de ponts, à ciel ouvert
    Crossing,
    /// Salle du château, fermée
    Hall,
    /// Salle aux verrues du Nether
    Wart,
    /// Trône d'un générateur de blazes
    Throne,
}

impl Node {
    fn castle(self) -> bool {
        matches!(self, Node::Hall | Node::Wart)
    }
    /// Demi-côté de la pièce.
    fn half(self) -> i32 {
        match self {
            Node::Crossing => 3,
            Node::Hall | Node::Throne => 4,
            Node::Wart => 6,
        }
    }
}

const DIRS: [D; 4] = [D::N, D::E, D::S, D::W];

fn dir_between(a: (i32, i32), c: (i32, i32)) -> D {
    match (c.0 - a.0, c.1 - a.1) {
        (1, _) => D::E,
        (-1, _) => D::W,
        (_, 1) => D::S,
        _ => D::N,
    }
}

/// Une forteresse du Nether : des carrefours reliés par des ponts, un château de couloirs
/// fermés (dont une salle aux verrues), et un ou deux trônes de blazes au bout des ponts.
fn fortress(b: &mut Builder, rng: &mut Rng, (fx, y, fz): (i32, i32, i32)) {
    // 1. Le réseau : un arbre de carrefours sur une grille de pas CELL
    let mut order: Vec<(i32, i32)> = vec![(0, 0)];
    let mut kind: HashMap<(i32, i32), Node> = HashMap::from([((0, 0), Node::Crossing)]);
    let mut links: Vec<((i32, i32), (i32, i32))> = Vec::new();
    let target = 9 + rng.below(7) as usize;
    for _ in 0..400 {
        if order.len() >= target {
            break;
        }
        let from = order[rng.below(order.len() as u32) as usize];
        let (dx, dz) = DIRS[rng.below(4) as usize].step();
        let next = (from.0 + dx, from.1 + dz);
        if next.0.abs() > CELLS || next.1.abs() > CELLS || kind.contains_key(&next) {
            continue;
        }
        kind.insert(next, Node::Crossing);
        order.push(next);
        links.push((from, next));
    }
    let degree = |links: &[((i32, i32), (i32, i32))], n: (i32, i32)| {
        links.iter().filter(|(a, c)| *a == n || *c == n).count()
    };
    // 2. Le château : trois ou quatre salles voisines, loin du départ ; la plus reculée
    // abrite les verrues
    let far = *order
        .iter()
        .skip(1)
        .max_by_key(|n| (n.0.abs() + n.1.abs(), degree(&links, **n)))
        .unwrap_or(&(0, 0));
    if far != (0, 0) {
        let mut castle = vec![far];
        let want = 3 + rng.below(2) as usize;
        let mut i = 0;
        while i < castle.len() && castle.len() < want {
            let at = castle[i];
            for (a, c) in &links {
                let other = if *a == at {
                    *c
                } else if *c == at {
                    *a
                } else {
                    continue;
                };
                if other != (0, 0) && !castle.contains(&other) && castle.len() < want {
                    castle.push(other);
                }
            }
            i += 1;
        }
        for n in &castle {
            kind.insert(*n, Node::Hall);
        }
        let wart = castle
            .iter()
            .copied()
            .find(|n| degree(&links, *n) == 1)
            .unwrap_or(far);
        kind.insert(wart, Node::Wart);
    }
    // 3. Les trônes des blazes : au bout des ponts (un ou deux)
    let mut thrones = 0;
    for n in order.clone() {
        if thrones < 2 && n != (0, 0) && kind[&n] == Node::Crossing && degree(&links, n) == 1 {
            kind.insert(n, Node::Throne);
            thrones += 1;
        }
    }
    if thrones == 0 {
        // (aucun bout de pont libre : un trône de plus, accroché à un carrefour)
        'add: for n in order.clone() {
            if kind[&n] != Node::Crossing {
                continue;
            }
            for d in DIRS {
                let (dx, dz) = d.step();
                let next = (n.0 + dx, n.1 + dz);
                if next.0.abs() <= CELLS + 1
                    && next.1.abs() <= CELLS + 1
                    && !kind.contains_key(&next)
                {
                    kind.insert(next, Node::Throne);
                    order.push(next);
                    links.push((n, next));
                    break 'add;
                }
            }
        }
    }
    let centre = |n: (i32, i32)| (fx + n.0 * CELL, fz + n.1 * CELL);
    // 4. Les piliers d'abord (les pièces passent par-dessus)
    for n in &order {
        let (cx, cz) = centre(*n);
        let h = kind[n].half();
        for (dx, dz) in [(-h, -h), (h, -h), (-h, h), (h, h)] {
            b.pillar(cx + dx, y - 1, cz + dz, "nether_brick");
        }
        if kind[n] == Node::Crossing {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    b.pillar(cx + dx, y - 2, cz + dz, "nether_brick");
                }
            }
        }
    }
    for (a, c) in &links {
        if kind[a].castle() && kind[c].castle() {
            continue;
        }
        let d = dir_between(*a, *c);
        for t in [6, 13] {
            for off in -1..=1 {
                let (x, z) = along(centre(*a), d, t, off);
                b.pillar(x, y - 2, z, "nether_brick");
            }
        }
    }
    // 5. Les liens : couloirs fermés dans le château, ponts ailleurs
    let mut chests = 0;
    for (a, c) in links.clone() {
        let d = dir_between(a, c);
        let corridor = kind[&a].castle() && kind[&c].castle();
        let from = centre(a);
        for t in 0..=CELL {
            for off in -2..=2 {
                let (x, z) = along(from, d, t, off);
                b.set((x, y, z), "nether_brick");
                if corridor {
                    let side = off.abs() == 2;
                    for h in 1..=4 {
                        let window = side && t % 4 == 2 && (2..=3).contains(&h);
                        b.set(
                            (x, y + h, z),
                            if !side {
                                "air"
                            } else if window {
                                "nether_brick_fence"
                            } else {
                                "nether_brick"
                            },
                        );
                    }
                    b.set((x, y + 5, z), "nether_brick");
                } else {
                    b.set((x, y - 1, z), "nether_brick");
                    b.set(
                        (x, y + 1, z),
                        if off.abs() == 2 {
                            "nether_brick_fence"
                        } else {
                            "air"
                        },
                    );
                    for h in 2..=4 {
                        b.set((x, y + h, z), "air");
                    }
                }
            }
            if t % 3 == 0 {
                let (x, z) = along(from, d, t, 0);
                b.floors.push((x, y + 1, z));
            }
        }
        let (x0, z0) = along(from, d, 0, -2);
        let (x1, z1) = along(from, d, CELL, 2);
        b.room((x0, y + 1, z0), (x1, y + 4, z1));
        // (un coffre dans un couloir du château, contre le mur, une fois sur deux)
        if corridor && rng.below(2) == 0 {
            let t = 7 + rng.below(6) as i32;
            let side = if rng.below(2) == 0 { 1 } else { -1 };
            let (x, z) = along(from, d, t, side);
            b.chest(
                (x, y + 1, z),
                d.turn(if side == 1 { 3 } else { 1 }),
                Loot::NetherFortress,
            );
            chests += 1;
        }
    }
    // 6. Les pièces
    for n in order.clone() {
        let (cx, cz) = centre(n);
        let node = kind[&n];
        let h = node.half();
        let open: Vec<D> = links
            .iter()
            .filter_map(|(a, c)| {
                if *a == n {
                    Some(dir_between(n, *c))
                } else if *c == n {
                    Some(dir_between(n, *a))
                } else {
                    None
                }
            })
            .collect();
        // (le mur ou le bord de ce côté est-il ouvert sur un lien, à cet endroit ?)
        let gap = |dx: i32, dz: i32, width: i32| {
            open.iter().any(|d| match d {
                D::E => dx == h && dz.abs() <= width,
                D::W => dx == -h && dz.abs() <= width,
                D::S => dz == h && dx.abs() <= width,
                D::N => dz == -h && dx.abs() <= width,
            })
        };
        match node {
            Node::Crossing | Node::Throne => {
                b.fill((cx - h, y - 1, cz - h), (cx + h, y, cz + h), "nether_brick");
                b.fill((cx - h, y + 1, cz - h), (cx + h, y + 5, cz + h), "air");
                for dx in -h..=h {
                    for dz in -h..=h {
                        if (dx.abs() == h || dz.abs() == h) && !gap(dx, dz, 1) {
                            b.set((cx + dx, y + 1, cz + dz), "nether_brick_fence");
                        }
                    }
                }
                if node == Node::Throne {
                    // L'estrade : deux marches, le générateur au sommet, une couronne de barrières
                    b.fill(
                        (cx - 2, y + 1, cz - 2),
                        (cx + 2, y + 1, cz + 2),
                        "nether_brick",
                    );
                    b.fill(
                        (cx - 1, y + 2, cz - 1),
                        (cx + 1, y + 2, cz + 1),
                        "nether_brick",
                    );
                    b.spawner((cx, y + 3, cz), "minecraft:blaze");
                    for (dx, dz) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                        b.set((cx + dx, y + 3, cz + dz), "nether_brick_fence");
                    }
                    b.floors.extend([
                        (cx + 3, y + 1, cz),
                        (cx - 3, y + 1, cz),
                        (cx, y + 1, cz + 3),
                        (cx, y + 1, cz - 3),
                    ]);
                } else {
                    b.floors.push((cx, y + 1, cz));
                    // (un bout de pont brisé vers une direction sans lien, de temps en temps)
                    for d in DIRS {
                        if open.contains(&d) || rng.below(3) != 0 {
                            continue;
                        }
                        let len = 3 + rng.below(6) as i32;
                        for t in h + 1..=h + len {
                            for off in -2..=2 {
                                if t > h + len - 2 && rng.below(2) == 0 {
                                    continue;
                                }
                                let (x, z) = along((cx, cz), d, t, off);
                                b.set((x, y, z), "nether_brick");
                                b.set(
                                    (x, y + 1, z),
                                    if off.abs() == 2 {
                                        "nether_brick_fence"
                                    } else {
                                        "air"
                                    },
                                );
                                for hh in 2..=4 {
                                    b.set((x, y + hh, z), "air");
                                }
                            }
                        }
                    }
                }
                b.room((cx - h, y + 1, cz - h), (cx + h, y + 5, cz + h));
            }
            Node::Hall | Node::Wart => {
                let top = if node == Node::Wart { 8 } else { 6 };
                b.fill((cx - h, y, cz - h), (cx + h, y, cz + h), "nether_brick");
                b.fill(
                    (cx - h, y + top, cz - h),
                    (cx + h, y + top, cz + h),
                    "nether_brick",
                );
                for dx in -h..=h {
                    for dz in -h..=h {
                        let wall = dx.abs() == h || dz.abs() == h;
                        for hh in 1..top {
                            let name = if !wall {
                                "air"
                            } else if gap(dx, dz, 1) && hh <= 4 {
                                "air"
                            } else if (2..=3).contains(&hh)
                                && (dx.abs() == 2 || dz.abs() == 2)
                                && !(dx.abs() == h && dz.abs() == h)
                            {
                                "nether_brick_fence"
                            } else {
                                "nether_brick"
                            };
                            b.set((cx + dx, y + hh, cz + dz), name);
                        }
                    }
                }
                if node == Node::Wart {
                    // Deux jardins de sable des âmes, bordés de briques, et leurs verrues
                    for side in [-1, 1] {
                        for dx in -4..=4 {
                            for dz in 1..=5 {
                                let (x, z) = (cx + dx, cz + side * dz);
                                if dx.abs() == 4 || dz == 1 || dz == 5 {
                                    b.set((x, y + 1, z), "nether_brick");
                                } else {
                                    b.set((x, y + 1, z), "soul_sand");
                                    b.set(
                                        (x, y + 2, z),
                                        if rng.below(3) == 0 {
                                            "nether_wart[age=3]"
                                        } else {
                                            "nether_wart"
                                        },
                                    );
                                }
                            }
                        }
                    }
                    b.floors
                        .extend([(cx, y + 1, cz), (cx + 3, y + 1, cz), (cx - 3, y + 1, cz)]);
                } else {
                    b.floors.push((cx, y + 1, cz));
                    // (une salle sur trois garde un coffre dans un coin)
                    if rng.below(3) == 0 || chests == 0 {
                        b.chest((cx + h - 1, y + 1, cz + h - 1), D::N, Loot::NetherFortress);
                        chests += 1;
                    }
                }
                b.room(
                    (cx - h + 1, y + 1, cz - h + 1),
                    (cx + h - 1, y + top - 1, cz + h - 1),
                );
            }
        }
    }
    // (au moins deux coffres par forteresse : un de plus au bord d'un carrefour)
    for n in order {
        if chests >= 2 {
            break;
        }
        if kind[&n] == Node::Crossing {
            let (cx, cz) = centre(n);
            b.chest((cx - 2, y + 1, cz - 2), D::S, Loot::NetherFortress);
            chests += 1;
        }
    }
}

// --- Bastions ----------------------------------------------------------------------------

/// Une brique du bastion : surtout des briques de pierre noire polie, parfois fendues, de la
/// pierre noire brute, et çà et là de la pierre noire dorée.
fn brick(rng: &mut Rng) -> &'static str {
    match rng.below(100) {
        0..=69 => "polished_blackstone_bricks",
        70..=83 => "cracked_polished_blackstone_bricks",
        84..=95 => "blackstone",
        _ => "gilded_blackstone",
    }
}

/// Une boîte de murs (de `a` à `c`), vidée à l'intérieur : sol, plafond et quatre murs.
fn shell(b: &mut Builder, rng: &mut Rng, a: (i32, i32, i32), c: (i32, i32, i32)) {
    for x in a.0..=c.0 {
        for y in a.1..=c.1 {
            for z in a.2..=c.2 {
                let edge = x == a.0 || x == c.0 || y == a.1 || y == c.1 || z == a.2 || z == c.2;
                let name = if edge { brick(rng) } else { "air" };
                b.set((x, y, z), name);
            }
        }
    }
}

/// Fondations sous un rectangle : un pilier tous les quatre blocs sur le pourtour.
fn foundations(b: &mut Builder, a: (i32, i32), c: (i32, i32), top: i32) {
    for x in a.0..=c.0 {
        for z in a.1..=c.1 {
            let edge = x == a.0 || x == c.0 || z == a.1 || z == c.1;
            if edge && (x - a.0) % 4 == 0 || edge && (z - a.1) % 4 == 0 {
                b.pillar(x, top, z, "blackstone");
            }
        }
    }
}

/// Logements : un bloc de trois étages autour d'une cour, quatre cellules par étage (des
/// coffres, de l'or, un piglin dans la plupart), des rampes d'un étage à l'autre.
fn housing(b: &mut Builder, rng: &mut Rng, (cx, y, cz): (i32, i32, i32)) {
    const H: i32 = 16;
    foundations(b, (cx - H, cz - H), (cx + H, cz + H), y - 2);
    shell(b, rng, (cx - H, y - 1, cz - H), (cx + H, y + 18, cz + H));
    // (portes au rez-de-chaussée, au milieu de chaque mur)
    for d in DIRS {
        for off in -1..=1 {
            let (x, z) = along((cx, cz), d, H, off);
            b.fill((x, y, z), (x, y + 2, z), "air");
        }
    }
    for floor in 0..3 {
        let fy = y + floor * 6;
        if floor > 0 {
            // Le plancher de l'étage, ouvert sur la cour
            for dx in -H + 1..H {
                for dz in -H + 1..H {
                    if dx.abs() > 4 || dz.abs() > 4 {
                        let name = brick(rng);
                        b.set((cx + dx, fy - 1, cz + dz), name);
                    }
                }
            }
        }
        // Les quatre cellules, porte tournée vers la cour
        for (sx, sz) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (ux, uz) = (cx + sx * 9, cz + sz * 9);
            for dx in -4i32..=4 {
                for dz in -4i32..=4 {
                    if dx.abs() == 4 || dz.abs() == 4 {
                        b.fill(
                            (ux + dx, fy, uz + dz),
                            (ux + dx, fy + 4, uz + dz),
                            "polished_blackstone_bricks",
                        );
                    }
                }
            }
            let door = (ux - sx * 4, uz);
            b.fill((door.0, fy, door.1), (door.0, fy + 1, door.1), "air");
            if rng.below(2) == 0 {
                let front = if sz < 0 { D::S } else { D::N };
                b.chest((ux + sx * 2, fy, uz + sz * 3), front, Loot::BastionOther);
            }
            if rng.below(4) == 0 {
                b.set((ux + sx * 3, fy, uz - sz * 3), "gold_block");
            }
            if rng.below(5) != 0 {
                b.mobs.push(((ux, fy, uz), "minecraft:piglin"));
            }
        }
        b.room(
            (cx - H + 1, fy, cz - H + 1),
            (cx + H - 1, fy + 4, cz + H - 1),
        );
    }
    // Les rampes de la cour : du rez-de-chaussée au premier, du premier au second
    for k in 0..6 {
        b.set((cx - 3 + k, y + k, cz + 4), "polished_blackstone");
        b.set((cx + 3 - k, y + 6 + k, cz - 4), "polished_blackstone");
    }
    // (au moins un coffre ; les brutes gardent la cour)
    b.chest((cx + 2, y, cz - 3), D::S, Loot::BastionOther);
    b.mobs.push(((cx, y, cz), "minecraft:piglin_brute"));
    if rng.below(2) == 0 {
        b.mobs.push(((cx - 2, y, cz - 2), "minecraft:piglin_brute"));
    }
}

/// Écuries des hoglins : une grande halle, deux enclos creusés de part et d'autre d'une
/// allée centrale, des hoglins dans les enclos et des coffres au bout de l'allée.
fn stables(b: &mut Builder, rng: &mut Rng, (cx, y, cz): (i32, i32, i32)) {
    const HX: i32 = 20;
    const HZ: i32 = 13;
    foundations(b, (cx - HX, cz - HZ), (cx + HX, cz + HZ), y - 4);
    shell(
        b,
        rng,
        (cx - HX, y - 1, cz - HZ),
        (cx + HX, y + 14, cz + HZ),
    );
    for off in -1..=1 {
        b.fill((cx - HX, y, cz + off), (cx - HX, y + 3, cz + off), "air");
        b.fill((cx + HX, y, cz + off), (cx + HX, y + 3, cz + off), "air");
    }
    for side in [-1, 1] {
        // L'enclos : deux blocs plus bas que l'allée, sur de la terre des âmes
        let (z0, z1) = if side < 0 {
            (cz - HZ + 2, cz - 5)
        } else {
            (cz + 5, cz + HZ - 2)
        };
        b.fill(
            (cx - HX + 3, y - 3, z0),
            (cx + HX - 3, y - 3, z1),
            "soul_soil",
        );
        b.fill((cx - HX + 3, y - 2, z0), (cx + HX - 3, y - 1, z1), "air");
        for i in 0..3 {
            let x = cx - 12 + i * 12;
            b.mobs.push(((x, y - 2, (z0 + z1) / 2), "minecraft:hoglin"));
        }
        // (un coffre dans un coin de l'enclos, une fois sur deux)
        if rng.below(2) == 0 {
            b.chest(
                (cx - HX + 3, y - 2, if side < 0 { z0 } else { z1 }),
                if side < 0 { D::S } else { D::N },
                Loot::BastionHoglinStable,
            );
        }
        b.room((cx - HX + 3, y - 2, z0), (cx + HX - 3, y + 8, z1));
    }
    // L'allée : murets de part et d'autre, deux coffres à ses bouts
    for x in cx - HX + 1..cx + HX {
        b.set((x, y, cz - 4), "polished_blackstone_bricks");
        b.set((x, y, cz + 4), "polished_blackstone_bricks");
    }
    b.chest((cx - HX + 2, y, cz - 2), D::E, Loot::BastionHoglinStable);
    b.chest((cx + HX - 2, y, cz + 2), D::W, Loot::BastionHoglinStable);
    for i in 0..2 {
        let x = cx - HX + 4 + rng.below((2 * HX - 8) as u32) as i32;
        b.set(
            (x, y + 13, cz + if i == 0 { -HZ } else { HZ }),
            "gold_block",
        );
    }
    b.room((cx - HX + 1, y, cz - 3), (cx + HX - 1, y + 12, cz + 3));
    for x in [cx - 8, cx, cx + 8] {
        b.mobs.push(((x, y, cz), "minecraft:piglin"));
    }
    b.mobs.push(((cx + 4, y, cz + 1), "minecraft:piglin_brute"));
}

/// Salle du trésor : une haute salle carrée, un fossé de lave autour d'une estrade de
/// pierre noire, et sur l'estrade l'or, deux coffres, deux générateurs de cubes de magma et
/// quatre brutes. Une coursive en hauteur, reliée à l'estrade par quatre passerelles.
fn treasure(b: &mut Builder, rng: &mut Rng, (cx, y, cz): (i32, i32, i32)) {
    const H: i32 = 18;
    foundations(b, (cx - H, cz - H), (cx + H, cz + H), y - 3);
    shell(b, rng, (cx - H, y - 2, cz - H), (cx + H, y + 24, cz + H));
    for dx in -H + 1..H {
        for dz in -H + 1..H {
            let ring = dx.abs().max(dz.abs());
            let (x, z) = (cx + dx, cz + dz);
            if (8..=12).contains(&ring) {
                // Le fossé de lave
                b.set((x, y - 1, z), "lava");
            } else if ring <= 7 {
                // L'estrade, pleine, de six blocs de haut
                for h in -1..=5 {
                    let name = if h == 5 && ring <= 1 {
                        "gilded_blackstone"
                    } else if ring == 7 {
                        brick(rng)
                    } else {
                        "polished_blackstone_bricks"
                    };
                    b.set((x, y + h, z), name);
                }
            } else {
                // Sous la coursive (ring 13 à 17) : le sol, le plafond de la coursive à y + 5
                b.set((x, y - 1, z), "polished_blackstone_bricks");
                b.set((x, y + 5, z), "polished_blackstone_bricks");
            }
        }
    }
    // Les passerelles de la coursive à l'estrade, au-dessus de la lave
    for d in DIRS {
        for t in 8..=12 {
            for off in -1..=1 {
                let (x, z) = along((cx, cz), d, t, off);
                b.set((x, y + 5, z), "polished_blackstone_bricks");
            }
        }
    }
    // L'entrée au sud, une échelle vers la coursive
    for off in -1..=1 {
        b.fill((cx + off, y, cz + H), (cx + off, y + 3, cz + H), "air");
    }
    b.set((cx + 10, y + 5, cz + H - 1), "air");
    for h in 0..=5 {
        b.set(
            (cx + 10, y + h, cz + H - 1),
            &format!("ladder[facing_direction={}]", D::N.facing()),
        );
    }
    // Le trésor : de l'or aux quatre coins, le coffre au centre, l'autre près d'un générateur
    let top = y + 6;
    for (dx, dz) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
        b.set((cx + dx, top, cz + dz), "gold_block");
    }
    b.fill((cx - 1, top, cz - 1), (cx + 1, top, cz + 1), "gold_block");
    b.chest((cx, top + 1, cz), D::S, Loot::BastionTreasure);
    b.chest((cx + 4, top, cz + 4), D::N, Loot::BastionTreasure);
    b.spawner((cx - 4, top, cz - 4), "minecraft:magma_cube");
    b.spawner((cx - 4, top, cz + 4), "minecraft:magma_cube");
    for i in 0..6 {
        b.set(
            (
                cx - H + 1 + rng.below(2 * H as u32 - 1) as i32,
                y + 10 + i,
                cz - H,
            ),
            "gold_block",
        );
    }
    for (dx, dz) in [(-3, 0), (3, 0), (0, -3), (0, 3)] {
        b.mobs
            .push(((cx + dx, top, cz + dz), "minecraft:piglin_brute"));
    }
    b.mobs.push(((cx, y, cz + 15), "minecraft:piglin"));
    b.mobs.push(((cx + 15, y + 6, cz), "minecraft:piglin"));
    b.room(
        (cx - H + 1, y, cz - H + 1),
        (cx + H - 1, y + 23, cz + H - 1),
    );
}

/// Pont : une passerelle de 60 blocs au-dessus du vide, un palier à un bout et une tour de
/// garde à l'autre, avec ses coffres.
fn bridge(b: &mut Builder, rng: &mut Rng, (cx, y, cz): (i32, i32, i32)) {
    let d = if rng.below(2) == 0 { D::E } else { D::S };
    let start = along((cx, cz), d, -30, 0);
    for t in 0..=60 {
        for off in -3..=3 {
            let (x, z) = along(start, d, t, off);
            b.set((x, y - 1, z), "polished_blackstone_bricks");
            if off.abs() == 3 {
                let rail = if rng.below(6) == 0 { "air" } else { brick(rng) };
                b.set((x, y, z), rail);
            } else {
                b.set((x, y, z), "air");
            }
            for h in 1..=5 {
                b.set((x, y + h, z), "air");
            }
        }
        if t % 10 == 5 {
            for off in -1..=1 {
                let (x, z) = along(start, d, t, off);
                b.pillar(x, y - 2, z, "blackstone");
            }
        }
    }
    // Le palier de départ
    for t in -5..=0 {
        for off in -4..=4 {
            let (x, z) = along(start, d, t, off);
            b.set((x, y - 1, z), "polished_blackstone");
            b.pillar(x, y - 2, z, "blackstone");
        }
    }
    // La tour de garde : 11 × 11, deux niveaux, ouverte vers le pont
    let tower = along(start, d, 66, 0);
    shell(
        b,
        rng,
        (tower.0 - 5, y - 1, tower.1 - 5),
        (tower.0 + 5, y + 12, tower.1 + 5),
    );
    b.fill(
        (tower.0 - 4, y + 5, tower.1 - 4),
        (tower.0 + 4, y + 5, tower.1 + 4),
        "polished_blackstone_bricks",
    );
    foundations(
        b,
        (tower.0 - 5, tower.1 - 5),
        (tower.0 + 5, tower.1 + 5),
        y - 2,
    );
    for off in -1..=1 {
        let (x, z) = along(tower, d, -5, off);
        b.fill((x, y, z), (x, y + 2, z), "air");
    }
    let side = d.turn(1);
    let (ax, az) = along(tower, d, 2, 3);
    b.chest((ax, y, az), side.turn(2), Loot::BastionBridge);
    let (ax, az) = along(tower, d, 2, -3);
    b.chest((ax, y, az), side, Loot::BastionBridge);
    b.set((tower.0, y + 13, tower.1), "gold_block");
    b.room(
        (tower.0 - 4, y, tower.1 - 4),
        (tower.0 + 4, y + 11, tower.1 + 4),
    );
    let (x0, z0) = along(start, d, 0, -2);
    let (x1, z1) = along(start, d, 60, 2);
    b.room((x0, y, z0), (x1, y + 4, z1));
    for t in [10, 25, 40, 52] {
        let (x, z) = along(start, d, t, 0);
        b.mobs.push(((x, y, z), "minecraft:piglin"));
    }
    b.mobs
        .push(((tower.0, y, tower.1), "minecraft:piglin_brute"));
}

/// Tous les états de blocs que le Nether emploie (en plus de ceux du terrain).
pub fn block_specs() -> Vec<String> {
    let mut out: Vec<String> = [
        "nether_brick",
        "nether_brick_fence",
        "nether_wart",
        "nether_wart[age=3]",
        "soul_sand",
        "soul_soil",
        "mob_spawner",
        "polished_blackstone_bricks",
        "cracked_polished_blackstone_bricks",
        "polished_blackstone",
        "gilded_blackstone",
        "blackstone",
        "gold_block",
        "lava",
        "bone_block",
        "bone_block[pillar_axis=x]",
        "bone_block[pillar_axis=z]",
        "obsidian",
        "crying_obsidian",
        "magma",
        "netherrack",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for d in DIRS {
        out.push(format!("chest[minecraft:cardinal_direction={}]", d.name()));
        out.push(format!("ladder[facing_direction={}]", d.facing()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> crate::data::GameData {
        crate::data::GameData::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data")
                .as_path(),
        )
        .unwrap()
    }

    fn palette() -> Palette {
        let data = data();
        Palette::new(&|n| data.state_from_spec(n))
    }

    /// Le premier départ de cette sorte autour de l'origine.
    fn first(n: &Nether, want: impl Fn(Site) -> bool) -> (i32, i32) {
        (0..30i32)
            .flat_map(|r| {
                (-r..=r)
                    .flat_map(move |a| (-r..=r).map(move |c| (a, c)))
                    .filter(move |(a, c)| a.abs().max(c.abs()) == r)
            })
            .map(|(a, c)| n.start(a, c))
            .find(|(sx, sz)| n.site(*sx, *sz).map(|(s, _)| want(s)).unwrap_or(false))
            .expect("aucune structure de cette sorte")
    }

    #[test]
    fn every_nether_block_exists_in_the_game_data() {
        let data = data();
        for spec in block_specs() {
            assert!(
                data.state_from_spec(&format!("minecraft:{}", spec))
                    .is_some(),
                "{}",
                spec
            );
        }
    }

    #[test]
    fn fortresses_and_bastions_share_the_grid() {
        let n = Nether::new(42);
        let (mut forts, mut bastions, mut none) = (0, 0, 0);
        let mut kinds = std::collections::HashSet::new();
        for rx in -12..12 {
            for rz in -12..12 {
                let (sx, sz) = n.start(rx, rz);
                assert!(sx.div_euclid(SPACING) == rx && sz.div_euclid(SPACING) == rz);
                assert!(sx - rx * SPACING < SPACING - SEPARATION);
                match n.site(sx, sz) {
                    Some((Site::Fortress, (_, y, _))) => {
                        forts += 1;
                        assert!((48..=70).contains(&y));
                    }
                    Some((Site::Bastion(k), (x, _, z))) => {
                        bastions += 1;
                        kinds.insert(k as u8);
                        assert_ne!(n.biome(x, z), NETHER_DELTAS);
                    }
                    Some((Site::RuinedPortal, _)) => panic!("pas de portail sur cette grille"),
                    None => none += 1,
                }
            }
        }
        // (deux sur cinq, trois sur cinq moins les deltas)
        assert!(forts > 150 && forts < 300, "{} forteresses", forts);
        assert!(
            bastions > 200,
            "{} bastions ({} cases vides)",
            bastions,
            none
        );
        assert_eq!(kinds.len(), 4);
    }

    #[test]
    fn a_fortress_has_bridges_a_castle_wart_thrones_and_chests() {
        let p = palette();
        for seed in [1u64, 7, 99] {
            let n = Nether::new(seed);
            let (sx, sz) = first(&n, |s| s == Site::Fortress);
            let plan = n.build(&p, sx, sz);
            let Some((Site::Fortress, (fx, y, fz))) = plan.site else {
                panic!()
            };
            let all: Vec<(i32, i32, i32, u32)> = plan
                .blocks
                .iter()
                .flat_map(|((cx, cz), v)| {
                    v.iter().map(move |(x, yy, z, s)| {
                        (cx * 16 + *x as i32, *yy as i32, cz * 16 + *z as i32, *s)
                    })
                })
                .collect();
            let count = |name: &str| all.iter().filter(|b| b.3 == p.named[name]).count();
            assert!(
                count("nether_brick") > 1500,
                "{} briques",
                count("nether_brick")
            );
            assert!(count("nether_brick_fence") > 50);
            assert!(
                count("soul_sand") >= 20
                    && count("nether_wart") + count("nether_wart[age=3]") >= 20,
                "jardin de verrues"
            );
            let spawners: Vec<_> = plan.spawners.values().flatten().collect();
            assert!(
                !spawners.is_empty()
                    && spawners.len() <= 3
                    && spawners.iter().all(|s| s.3 == "minecraft:blaze")
            );
            let chests: Vec<_> = plan.chests.values().flatten().collect();
            assert!(chests.len() >= 2 && chests.iter().all(|c| c.3 == Loot::NetherFortress));
            // Chaque coffre est bien posé là où il est déclaré
            for ((cx, cz), list) in &plan.chests {
                for c in list {
                    let s = all
                        .iter()
                        .find(|b| {
                            (b.0, b.1, b.2)
                                == (cx * 16 + c.0 as i32, c.1 as i32, cz * 16 + c.2 as i32)
                        })
                        .map(|b| b.3);
                    assert!(s.is_some() && s != Some(p.air));
                }
            }
            // Le départ est un carrefour, sur lequel on peut marcher ; les créatures y naissent
            assert_eq!(
                plan.blocks[&(fx >> 4, fz >> 4)]
                    .iter()
                    .find(|b| (b.0 as i32, b.1 as i32, b.2 as i32) == (fx & 15, y, fz & 15))
                    .map(|b| b.3),
                Some(p.named["nether_brick"])
            );
            assert!(plan.contains(fx, y + 1, fz) && !plan.contains(fx, y + 30, fz));
            assert!(plan.floors.len() > 20);
            // Elle tient dans sa portée
            for (cx, cz) in plan.blocks.keys() {
                assert!(
                    (cx - sx).abs() <= REACH && (cz - sz).abs() <= REACH,
                    "chunk {} {} hors de portée",
                    cx,
                    cz
                );
            }
            // Ses piliers descendent jusqu'à la roche
            let pillar = all
                .iter()
                .filter(|b| b.1 < y - 3 && b.3 == p.named["nether_brick"])
                .count();
            assert!(pillar > 20);
        }
    }

    #[test]
    fn each_bastion_has_its_loot_gold_and_dwellers() {
        let p = palette();
        let n = Nether::new(5);
        for kind in [
            Bastion::Housing,
            Bastion::Stables,
            Bastion::Treasure,
            Bastion::Bridge,
        ] {
            let (sx, sz) = first(&n, |s| s == Site::Bastion(kind));
            let plan = n.build(&p, sx, sz);
            let chests: Vec<Loot> = plan.chests.values().flatten().map(|c| c.3).collect();
            let want = match kind {
                Bastion::Housing => Loot::BastionOther,
                Bastion::Stables => Loot::BastionHoglinStable,
                Bastion::Treasure => Loot::BastionTreasure,
                Bastion::Bridge => Loot::BastionBridge,
            };
            assert!(
                !chests.is_empty() && chests.iter().all(|c| *c == want),
                "{:?} : {:?}",
                kind,
                chests
            );
            let gold = plan
                .blocks
                .values()
                .flatten()
                .filter(|b| b.3 == p.named["gold_block"])
                .count();
            assert!(gold >= 1, "{:?} sans or", kind);
            let mobs: Vec<&str> = plan.mobs.values().flatten().map(|m| m.1).collect();
            assert!(
                mobs.contains(&"minecraft:piglin_brute"),
                "{:?} sans brute",
                kind
            );
            if kind == Bastion::Stables {
                assert!(mobs.iter().filter(|m| **m == "minecraft:hoglin").count() >= 4);
            }
            if kind == Bastion::Treasure {
                assert_eq!(
                    plan.spawners
                        .values()
                        .flatten()
                        .filter(|s| s.3 == "minecraft:magma_cube")
                        .count(),
                    2
                );
                assert!(plan.blocks.values().flatten().any(|b| b.3 == p.lava));
            }
            for (cx, cz) in plan.blocks.keys() {
                assert!(
                    (cx - sx).abs() <= REACH && (cz - sz).abs() <= REACH,
                    "{:?} : chunk {} {} hors de portée",
                    kind,
                    cx,
                    cz
                );
            }
            // Les habitants sont rangés dans le chunk où ils se tiennent, et le serveur les y trouve
            let (mx, my, mz) = plan.mobs.values().flatten().next().unwrap().0;
            assert!(n
                .mobs(&p, mx >> 4, mz >> 4)
                .iter()
                .any(|m| m.0 == (mx, my, mz)));
        }
    }

    #[test]
    fn structures_show_up_in_their_chunks_and_locate_finds_them() {
        let p = palette();
        let n = Nether::new(77);
        let (sx, sz) = first(&n, |s| s == Site::Fortress);
        let Some((_, (fx, y, fz))) = n.site(sx, sz) else {
            panic!()
        };
        let column = n.column(&p, fx >> 4, fz >> 4);
        assert_eq!(
            column.get((fx & 15) as usize, y, (fz & 15) as usize),
            p.named["nether_brick"]
        );
        assert_eq!(
            column.get((fx & 15) as usize, y + 2, (fz & 15) as usize),
            p.air
        );
        assert!(n.fortress_at(&p, fx, y + 1, fz).is_some());
        assert!(n.fortress_floor(&p, fx + 5, fz, 3).is_some());
        let found = n.locate(true, fx + 40, fz - 30).unwrap();
        assert_eq!((found.0, found.2), (fx, fz));
        let (bx, bz) = first(&n, |s| matches!(s, Site::Bastion(_)));
        let Some((_, at)) = n.site(bx, bz) else {
            panic!()
        };
        let near = n.locate(false, at.0, at.2).unwrap();
        assert_eq!(near, at);
    }

    #[test]
    fn ruined_portals_stand_in_the_nether_with_their_chest() {
        let p = palette();
        let (obsidian, crying, gold) = (
            p.named["obsidian"],
            p.named["crying_obsidian"],
            p.named["gold_block"],
        );
        for seed in [1u64, 42, 777] {
            let n = Nether::new(seed);
            let (sx, sz) = n.portal_start(0, 0);
            let (x, y, z) = n.portal_site(sx, sz);
            assert!((32..=101).contains(&y), "hauteur {}", y);
            let plan = n.plan(&p, true, sx, sz);
            assert_eq!(plan.site, Some((Site::RuinedPortal, (x, y, z))));
            // le cadre et l'or dans les chunks, le coffre au bon butin
            let mut frame = 0;
            let mut found_gold = false;
            let mut loot = Vec::new();
            for cx in sx - 1..=sx + 1 {
                for cz in sz - 1..=sz + 1 {
                    let column = n.column(&p, cx, cz);
                    for lx in 0..16 {
                        for lz in 0..16 {
                            for ly in y - 1..y + 12 {
                                let s = column.get(lx, ly, lz);
                                frame += (s == obsidian || s == crying) as usize;
                                found_gold |= s == gold
                                    && (cx * 16 + lx as i32, ly, cz * 16 + lz as i32)
                                        == (x - 3, y, z - 3);
                            }
                        }
                    }
                    loot.extend(column.chests.iter().map(|c| c.3));
                }
            }
            assert!(frame >= 6, "graine {} : {} blocs d'obsidienne", seed, frame);
            assert!(found_gold, "graine {} : pas d'or", seed);
            assert!(
                loot.contains(&Loot::RuinedPortal),
                "graine {} : pas de coffre",
                seed
            );
            // /locate le retrouve, de près comme de loin
            assert_eq!(n.locate_portal(x + 30, z - 20), Some((x, y, z)));
            assert!(n.locate_portal(x + 3000, z + 3000).is_some());
        }
    }

    #[test]
    fn soul_valleys_have_fossils() {
        let p = palette();
        let n = Nether::new(3);
        let bone = [
            p.named["bone_block"],
            p.named["bone_block[pillar_axis=x]"],
            p.named["bone_block[pillar_axis=z]"],
        ];
        let mut found = 0;
        'search: for cx in -40..40 {
            for cz in -40..40 {
                if n.biome(cx * 16 + 8, cz * 16 + 8) != NETHER_SOUL_VALLEY
                    || !mix(3, cx as i64, cz as i64, 0x666f).is_multiple_of(4)
                {
                    continue;
                }
                let column = n.column(&p, cx, cz);
                let bones = (0..16)
                    .flat_map(|x| (0..16).flat_map(move |z| (32..120).map(move |y| (x, y, z))))
                    .filter(|(x, y, z)| bone.contains(&column.get(*x, *y, *z)))
                    .count();
                if bones > 6 {
                    found += 1;
                    if found >= 2 {
                        break 'search;
                    }
                }
            }
        }
        assert!(found >= 2);
    }
}
