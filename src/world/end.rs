//! L'End : l'île centrale et ses piliers, les îles lointaines, leurs arbres de chorus, les
//! cités de l'End et leurs navires.
//!
//! Comme le reste du terrain, tout se déduit de la graine : une cité se calcule en entier
//! une fois (son plan est gardé en mémoire), puis chaque chunk y prend les blocs qui tombent
//! chez lui. Les shulkers et l'élytre du navire sont notés dans le plan : le serveur fait
//! apparaître les uns quand un joueur découvre le chunk, et donne l'autre à qui le prend.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::generator::{mix, Biome, Column, Palette, Perlin, Rng, END_BIOME, SECTIONS};
use super::structures::{Loot, D};
use super::{MAX_Y, MIN_Y};

/// Rayon de l'île centrale.
pub const CENTRAL_RADIUS: f64 = 130.0;
/// Distance au centre à partir de laquelle commencent les îles lointaines.
pub const OUTER_FROM: f64 = 700.0;
/// Les dix piliers d'obsidienne, à 42 blocs du centre.
pub const PILLARS: usize = 10;
pub const PILLAR_RADIUS: f64 = 42.0;
/// Piliers dont le cristal est protégé par une cage de barreaux de fer (deux, comme dans le jeu).
pub const CAGED: [usize; 2] = [3, 6];
/// Hauteur des passerelles (gateways) autour de l'île centrale, et leur distance au centre.
pub const GATEWAY_Y: i32 = 75;
pub const GATEWAY_RADIUS: f64 = 96.0;
/// Distance au centre où mène une passerelle de l'île centrale.
pub const GATEWAY_REACH: f64 = 1024.0;
/// Plateforme d'obsidienne où l'on arrive par le portail de l'End : (centre, hauteur du sol).
pub const PLATFORM: (i32, i32, i32) = (100, 48, 0);
/// Grille des cités de l'End, en chunks : espacement et séparation (ceux du jeu).
const CITY_SPACING: i32 = 20;
const CITY_SEPARATION: i32 = 11;
const CITY_SALT: u64 = 10_387_313;
/// Une cité déborde d'au plus ce nombre de chunks autour de son chunk de départ.
const CITY_REACH: i32 = 5;
/// Les cités ne se bâtissent qu'à partir de cette distance au centre.
const CITY_FROM: f64 = 1000.0;
/// Plans de cités gardés en mémoire, au plus.
const CACHE_CITIES: usize = 256;

/// Le sommet du pilier `i` (là où repose son cristal), et son rayon.
pub fn pillar(i: usize) -> ((i32, i32, i32), i32) {
    let angle = i as f64 * std::f64::consts::TAU / PILLARS as f64;
    (
        (
            (PILLAR_RADIUS * angle.cos()).round() as i32,
            76 + 3 * i as i32,
            (PILLAR_RADIUS * angle.sin()).round() as i32,
        ),
        2 + (i % 3) as i32,
    )
}

/// Position de la passerelle `i` (de 0 à 19) autour de l'île centrale.
pub fn gateway(i: usize) -> (i32, i32, i32) {
    let angle = i as f64 * std::f64::consts::TAU / 20.0;
    (
        (GATEWAY_RADIUS * angle.cos()).floor() as i32,
        GATEWAY_Y,
        (GATEWAY_RADIUS * angle.sin()).floor() as i32,
    )
}

/// L'ordre dans lequel les vingt passerelles s'ouvrent, un dragon vaincu après l'autre (tiré
/// de la graine, comme dans le jeu).
pub fn gateway_order(seed: u64) -> [usize; 20] {
    let mut order: [usize; 20] = std::array::from_fn(|i| i);
    let mut rng = Rng::new(mix(seed, 0, 0, 0x6761_7465));
    for i in (1..20).rev() {
        order.swap(i, rng.below(i as u32 + 1) as usize);
    }
    order
}

/// Ce que l'End garde pour un monde : son bruit de relief et les plans de ses cités.
pub struct End {
    seed: u64,
    shape: Perlin,
    cities: Mutex<HashMap<(i32, i32), Arc<City>>>,
}

/// Une cité calculée : ses blocs, coffres, shulkers et cadres, rangés par chunk.
#[derive(Default)]
pub struct City {
    blocks: HashMap<(i32, i32), Vec<(u8, i16, u8, u32)>>,
    chests: HashMap<(i32, i32), Vec<(u8, i16, u8, Loot)>>,
    shulkers: HashMap<(i32, i32), Vec<(i32, i32, i32)>>,
    frames: HashMap<(i32, i32), Vec<(u8, i16, u8)>>,
    /// Le pied de la première tour (None : pas de cité à cet emplacement)
    pub centre: Option<(i32, i32, i32)>,
    /// La cité a un navire (et son élytre)
    pub ship: bool,
}

impl End {
    pub fn new(seed: u64) -> End {
        End {
            seed,
            shape: Perlin::new(seed ^ 0x454e),
            cities: Mutex::new(HashMap::new()),
        }
    }

    /// Le sol de l'End en (x, z) : (hauteur de son dernier bloc, hauteur de son premier
    /// bloc), ou None au-dessus du vide.
    pub fn land(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        let (wx, wz) = (x as f64, z as f64);
        let far = (wx * wx + wz * wz).sqrt();
        let bump = self.shape.noise2(wx / 36.0, wz / 36.0);
        // L'île centrale : un disque bombé, plus épais au milieu ; les îles lointaines
        let (top, thick) = if far < CENTRAL_RADIUS {
            (
                58.0 + bump * 3.0,
                (1.0 - (far / CENTRAL_RADIUS).powi(2)) * 42.0 + bump * 5.0,
            )
        } else if far > OUTER_FROM {
            let n = self.shape.noise2(wx / 95.0 + 50.0, wz / 95.0) + 0.3 * bump;
            (62.0 + bump * 4.0, (n - 0.2) * 90.0)
        } else {
            return None;
        };
        (thick > 0.5).then(|| (top.floor() as i32, (top - thick).floor().max(1.0) as i32))
    }

    /// Le haut de la fontaine de roche mère, au centre de l'île (le portail de retour est
    /// trois blocs plus bas).
    pub fn fountain_base(&self) -> i32 {
        (58.0 + self.shape.noise2(0.0, 0.0) * 3.0).floor() as i32 + 1
    }

    /// Génère un chunk de l'End.
    pub fn column(&self, p: &Palette, cx: i32, cz: i32) -> Column {
        let height = (MAX_Y - MIN_Y + 1) as usize;
        let mut blocks = vec![p.air; 16 * 16 * height];
        let at = |x: usize, z: usize, y: i32| (x * 16 + z) * height + (y - MIN_Y) as usize;
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.stone);
        let (stone, obsidian, bars) = (named("end_stone"), named("obsidian"), named("iron_bars"));
        let base = self.fountain_base();
        for x in 0..16 {
            for z in 0..16 {
                let (bx, bz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                let far = ((bx as f64).powi(2) + (bz as f64).powi(2)).sqrt();
                let land = self.land(bx, bz);
                if let Some((top, bottom)) = land {
                    for y in bottom..=top {
                        blocks[at(x, z, y)] = stone;
                    }
                }
                // Au centre : la fontaine de roche mère (le portail de retour, éteint)
                if far < 3.6 {
                    let top = land.map(|l| l.0).unwrap_or(base - 1);
                    for y in (top + 1).min(base)..base {
                        blocks[at(x, z, y)] = p.bedrock;
                    }
                    blocks[at(x, z, base - 1)] = p.bedrock;
                    if far > 2.5 {
                        blocks[at(x, z, base)] = p.bedrock;
                    } else {
                        blocks[at(x, z, base)] = p.air;
                    }
                    if bx == 0 && bz == 0 {
                        for y in base..base + 4 {
                            blocks[at(x, z, y)] = p.bedrock;
                        }
                    }
                }
                // Les dix piliers d'obsidienne, en cercle autour du centre ; deux ont une cage
                if far > 30.0 && far < 55.0 {
                    for i in 0..PILLARS {
                        let ((px, top, pz), radius) = pillar(i);
                        let (dx, dz) = (bx - px, bz - pz);
                        if (dx * dx + dz * dz) as f64 <= (radius * radius) as f64 + 0.5 {
                            for y in 40..=top {
                                blocks[at(x, z, y)] = obsidian;
                            }
                        }
                        if CAGED.contains(&i) && dx.abs() <= 2 && dz.abs() <= 2 {
                            let side = dx.abs() == 2 || dz.abs() == 2;
                            for y in top + 1..=top + 5 {
                                if side || y == top + 5 {
                                    blocks[at(x, z, y)] = bars;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Sur les îles lointaines : des arbres de chorus
        if (cx as f64 * 16.0).hypot(cz as f64 * 16.0) > OUTER_FROM - 32.0 {
            let mut rng = Rng::new(mix(self.seed, cx as i64, cz as i64, 0x6368));
            for _ in 0..4 {
                let (x, z) = (3 + rng.below(10) as i32, 3 + rng.below(10) as i32);
                let roll = rng.below(3);
                let (bx, bz) = (cx * 16 + x, cz * 16 + z);
                let Some((top, bottom)) = self.land(bx, bz) else {
                    continue;
                };
                if roll != 0 || top - bottom < 4 || (bx as f64).hypot(bz as f64) < OUTER_FROM {
                    continue;
                }
                for ((dx, dy, dz), flower) in chorus_tree(&mut rng) {
                    let (lx, lz) = ((x + dx) as usize, (z + dz) as usize);
                    let slot = at(lx, lz, top + 1 + dy);
                    if blocks[slot] == p.air {
                        blocks[slot] = named(if flower {
                            "chorus_flower"
                        } else {
                            "chorus_plant"
                        });
                    }
                }
            }
        }
        // Les cités de l'End dont un morceau tombe ici
        let mut chests = Vec::new();
        let mut frames = Vec::new();
        for city in self.cities_near(p, cx, cz) {
            for (x, y, z, s) in city
                .blocks
                .get(&(cx, cz))
                .map(|v| v.as_slice())
                .unwrap_or(&[])
            {
                blocks[at(*x as usize, *z as usize, *y as i32)] = *s;
            }
            chests.extend_from_slice(
                city.chests
                    .get(&(cx, cz))
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
            );
            frames.extend_from_slice(
                city.frames
                    .get(&(cx, cz))
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]),
            );
        }
        let mut column = Column::from_blocks(&blocks, p.air, Biome::Desert);
        column.biome_ids = Some(vec![END_BIOME; SECTIONS * 64]);
        column.chests = chests;
        column.frames = frames;
        column
    }

    /// Shulkers des cités posés dans ce chunk : où ils apparaissent.
    pub fn shulkers(&self, p: &Palette, cx: i32, cz: i32) -> Vec<(i32, i32, i32)> {
        self.cities_near(p, cx, cz)
            .iter()
            .flat_map(|c| c.shulkers.get(&(cx, cz)).cloned().unwrap_or_default())
            .collect()
    }

    /// Chunk de départ de la cité dans cette case de la grille.
    fn city_start(&self, rx: i32, rz: i32) -> (i32, i32) {
        let mut r = Rng::new(mix(self.seed, rx as i64, rz as i64, CITY_SALT));
        let range = (CITY_SPACING - CITY_SEPARATION) as u32;
        (
            rx * CITY_SPACING + r.below(range) as i32,
            rz * CITY_SPACING + r.below(range) as i32,
        )
    }

    /// Pied de la cité qui part de ce chunk, si le sol s'y prête : loin du centre, sur une
    /// île assez large (ses quatre coins tiennent sur la pierre).
    pub fn city_site(&self, sx: i32, sz: i32) -> Option<(i32, i32, i32)> {
        let (x, z) = (sx * 16 + 8, sz * 16 + 8);
        if (x as f64).hypot(z as f64) < CITY_FROM {
            return None;
        }
        let (top, bottom) = self.land(x, z)?;
        if top - bottom < 8 {
            return None;
        }
        for (dx, dz) in [(-5, -5), (5, -5), (-5, 5), (5, 5)] {
            let (t, _) = self.land(x + dx, z + dz)?;
            if (t - top).abs() > 4 {
                return None;
            }
        }
        Some((x, top + 1, z))
    }

    /// Les cités dont un morceau tombe dans ce chunk (calculées au besoin).
    fn cities_near(&self, p: &Palette, cx: i32, cz: i32) -> Vec<Arc<City>> {
        let mut out = Vec::new();
        if (cx as f64 * 16.0).hypot(cz as f64 * 16.0) < CITY_FROM - 16.0 * (CITY_REACH + 1) as f64 {
            return out;
        }
        let (rx0, rz0) = (cx.div_euclid(CITY_SPACING), cz.div_euclid(CITY_SPACING));
        for rx in rx0 - 1..=rx0 + 1 {
            for rz in rz0 - 1..=rz0 + 1 {
                let (sx, sz) = self.city_start(rx, rz);
                if (sx - cx).abs() > CITY_REACH || (sz - cz).abs() > CITY_REACH {
                    continue;
                }
                let known = self
                    .cities
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&(sx, sz)).cloned());
                let city = match known {
                    Some(c) => c,
                    None => {
                        let c = Arc::new(self.build_city(p, sx, sz));
                        if let Ok(mut m) = self.cities.lock() {
                            if m.len() >= CACHE_CITIES {
                                m.clear();
                            }
                            m.insert((sx, sz), c.clone());
                        }
                        c
                    }
                };
                if city.centre.is_some() {
                    out.push(city);
                }
            }
        }
        out
    }

    /// La cité de ce chunk de départ (vide si le lieu ne convient pas).
    pub fn build_city(&self, p: &Palette, sx: i32, sz: i32) -> City {
        let Some(site) = self.city_site(sx, sz) else {
            return City::default();
        };
        let mut b = Builder {
            p,
            blocks: HashMap::new(),
            chests: Vec::new(),
            shulkers: Vec::new(),
            frames: Vec::new(),
        };
        let mut rng = Rng::new(mix(self.seed, sx as i64, sz as i64, 0x6369_7479));
        let ship = city(&mut b, &mut rng, site);
        let mut out = City {
            centre: Some(site),
            ship,
            ..City::default()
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
        for (x, y, z) in b.frames {
            let (chunk, local) = key(x, y, z);
            out.frames.entry(chunk).or_default().push(local);
        }
        for pos in b.shulkers {
            out.shulkers
                .entry((pos.0 >> 4, pos.2 >> 4))
                .or_default()
                .push(pos);
        }
        out
    }

    /// La cité de l'End la plus proche de (x, z), dans un rayon d'environ 12 000 blocs.
    pub fn locate_city(&self, x: i32, z: i32) -> Option<(i32, i32, i32)> {
        let (rx0, rz0) = (
            (x >> 4).div_euclid(CITY_SPACING),
            (z >> 4).div_euclid(CITY_SPACING),
        );
        let dist = |p: &(i32, i32, i32)| ((p.0 - x) as i64).pow(2) + ((p.2 - z) as i64).pow(2);
        let mut best: Option<(i32, i32, i32)> = None;
        let mut found_at = None;
        for r in 0..=40 {
            if matches!(found_at, Some(f) if r > f + 1) {
                break;
            }
            for dx in -r..=r {
                for dz in -r..=r {
                    if i32::max(i32::abs(dx), i32::abs(dz)) != r {
                        continue;
                    }
                    let (sx, sz) = self.city_start(rx0 + dx, rz0 + dz);
                    if let Some(site) = self.city_site(sx, sz) {
                        found_at.get_or_insert(r);
                        if best.map(|b| dist(&site) < dist(&b)).unwrap_or(true) {
                            best = Some(site);
                        }
                    }
                }
            }
        }
        best
    }

    /// Où mène la passerelle de l'île centrale tournée vers (dx, dz) : un point sur une île
    /// lointaine, à un peu plus de 1 024 blocs du centre. (point d'arrivée, et None s'il faut
    /// y créer une petite île faute de terre).
    pub fn gateway_exit(&self, dir: (f64, f64)) -> ((i32, i32, i32), bool) {
        let len = dir.0.hypot(dir.1).max(1e-6);
        let (ux, uz) = (dir.0 / len, dir.1 / len);
        for step in 0..48 {
            let d = GATEWAY_REACH + 16.0 * step as f64;
            let (x, z) = ((ux * d).floor() as i32, (uz * d).floor() as i32);
            if self.land(x, z).map(|(t, b)| t - b >= 3).unwrap_or(false) {
                // Le point le plus haut alentour
                let mut best = (x, self.land(x, z).map(|l| l.0).unwrap_or(0), z);
                for ox in (-8..=8).step_by(2) {
                    for oz in (-8..=8).step_by(2) {
                        if let Some((t, b)) = self.land(x + ox, z + oz) {
                            if t - b >= 3 && t > best.1 {
                                best = (x + ox, t, z + oz);
                            }
                        }
                    }
                }
                return ((best.0, best.1 + 1, best.2), false);
            }
        }
        let (x, z) = (
            (ux * GATEWAY_REACH).floor() as i32,
            (uz * GATEWAY_REACH).floor() as i32,
        );
        ((x, 71, z), true)
    }
}

/// Un arbre de chorus : une tige qui monte, se divise en branches, et des fleurs au bout.
/// Rend les blocs (décalage depuis le pied, fleur ?), dans un rayon de trois blocs.
pub fn chorus_tree(rng: &mut Rng) -> Vec<((i32, i32, i32), bool)> {
    fn grow(
        rng: &mut Rng,
        at: (i32, i32, i32),
        depth: u32,
        out: &mut Vec<((i32, i32, i32), bool)>,
    ) {
        let free = |out: &Vec<((i32, i32, i32), bool)>, p: (i32, i32, i32)| {
            !out.iter().any(|(q, _)| *q == p)
        };
        let mut tall = 0;
        for i in 0..1 + rng.below(if depth == 0 { 4 } else { 3 }) as i32 {
            if !free(out, (at.0, at.1 + i, at.2)) {
                break;
            }
            out.push(((at.0, at.1 + i, at.2), false));
            tall += 1;
        }
        if tall == 0 {
            return;
        }
        let top = (at.0, at.1 + tall - 1, at.2);
        let mut grown = false;
        if depth < 4 {
            let branches = rng.below(4) + u32::from(depth == 0);
            for _ in 0..branches {
                let (dx, dz) = D::from(rng.below(4) as u8).step();
                let side = (top.0 + dx, top.1, top.2 + dz);
                if side.0.abs() > 3
                    || side.2.abs() > 3
                    || !free(out, side)
                    || !free(out, (side.0, side.1 + 1, side.2))
                {
                    continue;
                }
                out.push((side, false));
                grow(rng, (side.0, side.1 + 1, side.2), depth + 1, out);
                grown = true;
            }
        }
        if !grown && free(out, (top.0, top.1 + 1, top.2)) {
            out.push(((top.0, top.1 + 1, top.2), true));
        }
    }
    let mut out = Vec::new();
    grow(rng, (0, 0, 0), 0, &mut out);
    out
}

// --- Les cités ---------------------------------------------------------------------------

struct Builder<'a> {
    p: &'a Palette,
    blocks: HashMap<(i32, i32, i32), u32>,
    chests: Vec<((i32, i32, i32), Loot)>,
    shulkers: Vec<(i32, i32, i32)>,
    frames: Vec<(i32, i32, i32)>,
}

impl Builder<'_> {
    fn set(&mut self, pos: (i32, i32, i32), name: &str) {
        let state = match self.p.named.get(name) {
            Some(s) => *s,
            None => {
                debug_assert!(false, "bloc de l'End non déclaré : {}", name);
                self.p.stone
            }
        };
        if (MIN_Y + 1..=MAX_Y).contains(&pos.1) {
            self.blocks.insert(pos, state);
        }
    }
    fn air(&mut self, pos: (i32, i32, i32)) {
        if (MIN_Y + 1..=MAX_Y).contains(&pos.1) {
            self.blocks.insert(pos, self.p.air);
        }
    }
    fn fill(&mut self, a: (i32, i32, i32), c: (i32, i32, i32), name: &str) {
        for x in a.0.min(c.0)..=a.0.max(c.0) {
            for y in a.1.min(c.1)..=a.1.max(c.1) {
                for z in a.2.min(c.2)..=a.2.max(c.2) {
                    if name == "air" {
                        self.air((x, y, z));
                    } else {
                        self.set((x, y, z), name);
                    }
                }
            }
        }
    }
    fn chest(&mut self, pos: (i32, i32, i32), front: D) {
        self.set(
            pos,
            &format!("chest[minecraft:cardinal_direction={}]", front.name()),
        );
        self.chests.push((pos, Loot::EndCity));
    }
}

/// Une pièce carrée de demi-côté `half` : plancher en `y`, murs de quatre blocs, fenêtres
/// de verre magenta, intérieur vidé.
fn room(b: &mut Builder, (x, y, z): (i32, i32, i32), half: i32) {
    b.fill(
        (x - half, y, z - half),
        (x + half, y, z + half),
        "purpur_block",
    );
    for dy in 1..=4 {
        for dx in -half..=half {
            for dz in -half..=half {
                let (ax, az) = (dx.abs(), dz.abs());
                let pos = (x + dx, y + dy, z + dz);
                if ax < half && az < half {
                    b.air(pos);
                } else if ax == half && az == half {
                    b.set(pos, "purpur_pillar");
                } else if (dy == 2 || dy == 3)
                    && (ax == 0 || az == 0 || (half > 3 && (ax == 2 || az == 2)))
                {
                    b.set(pos, "magenta_stained_glass");
                } else {
                    b.set(pos, "purpur_block");
                }
            }
        }
    }
}

/// Une ouverture de deux blocs de haut dans le mur `side` d'une pièce.
fn doorway(b: &mut Builder, (x, y, z): (i32, i32, i32), half: i32, side: D) {
    let (dx, dz) = side.step();
    for dy in 1..=2 {
        b.air((x + dx * half, y + dy, z + dz * half));
    }
}

/// Une tour : `floors` étages de 7 × 7 empilés, une échelle contre le mur nord qui traverse
/// les planchers jusqu'à la salle du haut. Rend la hauteur du plancher de cette salle.
fn tower(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32), floors: i32, door: D) -> i32 {
    for f in 0..floors {
        let fy = y + 5 * f;
        room(b, (x, fy, z), 3);
        b.set((x, fy + 4, z), "end_rod[facing_direction=0]");
        // Un shulker par étage, dans un coin
        let (sx, sz) = [(2, 2), (-2, 2), (2, -2), (-2, -2)][rng.below(4) as usize];
        if (sx, sz) != (0, -2) {
            b.shulkers.push((x + sx, fy + 1, z + sz));
        }
    }
    doorway(b, (x, y, z), 3, door);
    let top = y + 5 * floors;
    for ly in y + 1..=top {
        b.set(
            (x, ly, z - 2),
            &format!("ladder[facing_direction={}]", D::S.facing()),
        );
    }
    top
}

/// La salle au sommet d'une tour : 11 × 11, deux coffres, deux shulkers, un toit à rebord
/// et des barres de l'End aux coins.
fn top_room(b: &mut Builder, (x, y, z): (i32, i32, i32), exits: &[D]) {
    room(b, (x, y, z), 5);
    b.fill((x - 5, y + 5, z - 5), (x + 5, y + 5, z + 5), "purpur_block");
    for d in -4..=4 {
        for (dx, dz) in [(d, -5), (d, 5), (-5, d), (5, d)] {
            b.set(
                (x + dx, y + 6, z + dz),
                "purpur_slab[minecraft:vertical_half=bottom]",
            );
        }
    }
    for (dx, dz) in [(-5, -5), (5, -5), (-5, 5), (5, 5)] {
        b.set((x + dx, y + 6, z + dz), "end_rod[facing_direction=1]");
    }
    b.set((x, y + 4, z), "end_rod[facing_direction=0]");
    b.chest((x + 4, y + 1, z + 4), D::N);
    b.chest((x - 4, y + 1, z + 4), D::N);
    b.shulkers.push((x + 4, y + 1, z - 4));
    b.shulkers.push((x - 4, y + 1, z - 4));
    for d in exits {
        doorway(b, (x, y, z), 5, *d);
    }
}

/// Un pont de trois blocs de large qui part de `start` vers `d`, éclairé de barres de l'End.
/// Rend sa dernière case.
fn bridge(b: &mut Builder, start: (i32, i32, i32), d: D, len: i32) -> (i32, i32, i32) {
    let (dx, dz) = d.step();
    let (rx, rz) = d.turn(1).step();
    for i in 0..len {
        let c = (start.0 + dx * i, start.1, start.2 + dz * i);
        for side in -1..=1 {
            b.set(
                (c.0 + rx * side, c.1, c.2 + rz * side),
                if side == 0 {
                    "end_bricks"
                } else {
                    "purpur_block"
                },
            );
            for up in 1..=3 {
                b.air((c.0 + rx * side, c.1 + up, c.2 + rz * side));
            }
        }
        b.set((c.0, c.1 - 1, c.2), "purpur_block");
        if i % 5 == 2 {
            for side in [-2, 2] {
                b.set((c.0 + rx * side, c.1, c.2 + rz * side), "purpur_block");
                b.set(
                    (c.0 + rx * side, c.1 + 1, c.2 + rz * side),
                    "end_rod[facing_direction=1]",
                );
            }
        }
    }
    (start.0 + dx * (len - 1), start.1, start.2 + dz * (len - 1))
}

/// Le navire de l'End : coque de purpur, cale avec deux coffres, l'élytre dans son cadre,
/// une tête de dragon à la proue, trois shulkers. `stern` : sa poupe, au niveau du pont.
fn ship(b: &mut Builder, stern: (i32, i32, i32), d: D) {
    let (dx, dz) = d.step();
    let (rx, rz) = d.turn(1).step();
    let at = |u: i32, v: i32, h: i32| {
        (
            stern.0 + dx * u + rx * v,
            stern.1 + h,
            stern.2 + dz * u + rz * v,
        )
    };
    let width = |u: i32| match u {
        0..=1 | 19..=20 => 1,
        2 | 17..=18 => 2,
        _ => 3,
    };
    for u in 0..=20 {
        let w = width(u);
        for v in -w..=w {
            b.set(at(u, v, 0), "purpur_block");
            if v.abs() <= w {
                b.set(at(u, v, -1), "purpur_block");
            }
            if v.abs() < w {
                b.set(at(u, v, -2), "purpur_block");
            }
            if v.abs() < w - 1 {
                b.set(at(u, v, -3), "end_bricks");
            }
            if v.abs() == w && !(u == 0 && v == 0) {
                b.set(at(u, v, 1), "purpur_slab[minecraft:vertical_half=bottom]");
            }
        }
    }
    // La cale
    for u in 4..=15 {
        for v in -1..=1 {
            b.air(at(u, v, -1));
            b.air(at(u, v, -2));
        }
    }
    // L'écoutille et son échelle, contre la cloison arrière
    let ladder = format!("ladder[facing_direction={}]", d.facing());
    for h in [0, -1, -2] {
        b.set(at(4, 0, h), &ladder);
    }
    // Le mât, sa vergue et ses barres de l'End
    for h in 1..=10 {
        b.set(at(10, 0, h), "purpur_pillar");
    }
    for v in -3..=3 {
        if v != 0 {
            b.set(at(10, v, 8), "purpur_block");
        }
    }
    b.set(at(10, -3, 9), "end_rod[facing_direction=1]");
    b.set(at(10, 3, 9), "end_rod[facing_direction=1]");
    b.set(at(10, 0, 11), "end_rod[facing_direction=1]");
    // La proue : une tête de dragon accrochée à l'avant
    b.set(at(20, 0, 1), "purpur_block");
    b.set(
        at(21, 0, 1),
        &format!("dragon_head[facing_direction={}]", d.facing()),
    );
    // Le trésor : deux coffres, un alambic, et l'élytre dans un cadre contre la cloison avant
    let back = d.turn(2);
    b.chest(at(14, -1, -2), back);
    b.chest(at(14, 1, -2), back);
    b.set(at(15, 0, -2), "brewing_stand");
    let frame = at(15, 0, -1);
    b.set(frame, &format!("frame[facing_direction={}]", back.facing()));
    b.frames.push(frame);
    b.shulkers.push(at(7, -2, 1));
    b.shulkers.push(at(14, 2, 1));
    b.shulkers.push(at(9, 0, -2));
}

/// Une cité : une tour au pied, un pont vers une seconde tour flottante, et une fois sur deux
/// un pont vers un navire. Vrai s'il y a un navire.
fn city(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) -> bool {
    // Un socle sous la première tour, pour qu'elle ne flotte pas au-dessus d'un creux
    for dx in -3..=3 {
        for dz in -3..=3 {
            for dy in 1..=4 {
                b.set((x + dx, y - dy, z + dz), "end_stone");
            }
        }
    }
    let d1 = D::from(rng.below(4) as u8);
    let floors = 2 + rng.below(3) as i32;
    let top = tower(b, rng, (x, y, z), floors, d1.turn(2));
    top_room(b, (x, top, z), &[d1]);
    let (sx, sz) = d1.step();
    let end = bridge(
        b,
        (x + sx * 6, top, z + sz * 6),
        d1,
        8 + rng.below(6) as i32,
    );
    // La seconde tour, au bout du pont
    let (x2, z2) = (end.0 + sx * 4, end.2 + sz * 4);
    let floors = 2 + rng.below(3) as i32;
    let top2 = tower(b, rng, (x2, top, z2), floors, d1.turn(2));
    let d2 = d1.turn([0, 1, 3][rng.below(3) as usize]);
    let ship_here = rng.below(2) == 0;
    let exits = [d2];
    top_room(b, (x2, top2, z2), if ship_here { &exits[..] } else { &[] });
    if ship_here {
        let (tx, tz) = d2.step();
        let end = bridge(
            b,
            (x2 + tx * 6, top2, z2 + tz * 6),
            d2,
            6 + rng.below(5) as i32,
        );
        ship(b, (end.0 + tx, end.1, end.2 + tz), d2);
    }
    ship_here
}

/// Tous les états de blocs que l'End emploie.
pub fn block_specs() -> Vec<String> {
    let mut out: Vec<String> = [
        "end_stone",
        "obsidian",
        "iron_bars",
        "chorus_plant",
        "chorus_flower",
        "purpur_block",
        "purpur_pillar",
        "end_bricks",
        "magenta_stained_glass",
        "brewing_stand",
        "purpur_slab[minecraft:vertical_half=bottom]",
        "end_rod[facing_direction=0]",
        "end_rod[facing_direction=1]",
        "end_gateway",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for d in [D::N, D::E, D::S, D::W] {
        out.push(format!("chest[minecraft:cardinal_direction={}]", d.name()));
        out.push(format!("ladder[facing_direction={}]", d.facing()));
        out.push(format!("frame[facing_direction={}]", d.facing()));
        out.push(format!("dragon_head[facing_direction={}]", d.facing()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Option<Palette> {
        let data = crate::data::GameData::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data")
                .as_path(),
        )
        .ok()?;
        Some(Palette::new(&|n| data.state_from_spec(n)))
    }

    #[test]
    fn every_end_block_exists_in_the_game_data() {
        let data = crate::data::GameData::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data")
                .as_path(),
        )
        .unwrap();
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
    fn pillars_gateways_and_platform_follow_the_game() {
        assert_eq!(pillar(0), ((42, 76, 0), 2));
        for i in 0..PILLARS {
            let ((x, _, z), r) = pillar(i);
            assert!(((x * x + z * z) as f64).sqrt() - PILLAR_RADIUS < 1.0 && (2..=4).contains(&r));
        }
        let mut order = gateway_order(7).to_vec();
        order.sort_unstable();
        assert_eq!(order, (0..20).collect::<Vec<_>>());
        assert_ne!(gateway_order(7), gateway_order(8));
        for i in 0..20 {
            let (x, y, z) = gateway(i);
            assert_eq!(y, GATEWAY_Y);
            assert!((((x * x + z * z) as f64).sqrt() - GATEWAY_RADIUS).abs() < 1.5);
        }
        // La plateforme d'arrivée est au-dessus de l'île centrale, loin des piliers
        assert!((PLATFORM.0 as f64) < CENTRAL_RADIUS);
    }

    #[test]
    fn chorus_trees_branch_and_flower_within_reach() {
        let mut rng = Rng::new(3);
        for _ in 0..200 {
            let tree = chorus_tree(&mut rng);
            assert!(tree.iter().any(|t| t.1), "un arbre sans fleur");
            assert!(tree
                .iter()
                .all(|((x, y, z), _)| x.abs() <= 3 && z.abs() <= 3 && *y >= 0 && *y < 24));
            let mut cells: Vec<_> = tree.iter().map(|t| t.0).collect();
            cells.sort_unstable();
            cells.dedup();
            assert_eq!(cells.len(), tree.len(), "deux blocs au même endroit");
        }
    }

    #[test]
    fn cities_stand_on_outer_islands_with_shulkers_and_sometimes_a_ship() {
        let Some(p) = palette() else { return };
        let end = End::new(12345);
        assert!(
            end.city_site(0, 0).is_none(),
            "pas de cité sur l'île centrale"
        );
        let mut cities = 0;
        let mut ships = 0;
        for rx in -6..=6 {
            for rz in -6..=6 {
                let (sx, sz) = end.city_start(rx, rz);
                let city = end.build_city(&p, sx, sz);
                let Some((x, y, z)) = city.centre else {
                    continue;
                };
                cities += 1;
                assert!((x as f64).hypot(z as f64) >= CITY_FROM);
                assert!(end.land(x, z).map(|l| l.0 + 1) == Some(y));
                let blocks: usize = city.blocks.values().map(|v| v.len()).sum();
                assert!(blocks > 1500, "cité trop petite : {}", blocks);
                let chests: usize = city.chests.values().map(|v| v.len()).sum();
                let shulkers: usize = city.shulkers.values().map(|v| v.len()).sum();
                let frames: usize = city.frames.values().map(|v| v.len()).sum();
                assert!(
                    chests >= 4 && shulkers >= 6,
                    "{} coffres, {} shulkers",
                    chests,
                    shulkers
                );
                assert!(city.chests.values().flatten().all(|c| c.3 == Loot::EndCity));
                // Le navire et son élytre vont ensemble
                assert_eq!(frames, usize::from(city.ship));
                ships += usize::from(city.ship);
                // Toute la cité tient dans la portée annoncée
                assert!(
                    city.blocks
                        .keys()
                        .all(|(cx, cz)| (cx - sx).abs() <= CITY_REACH
                            && (cz - sz).abs() <= CITY_REACH)
                );
            }
        }
        assert!(cities >= 10, "{} cités seulement", cities);
        assert!(
            ships >= 2 && ships < cities,
            "{} navires pour {} cités",
            ships,
            cities
        );
        // /locate trouve une cité qui se construit
        let found = end.locate_city(2000, 0).expect("une cité");
        let (sx, sz) = (found.0 >> 4, found.2 >> 4);
        assert!(end.build_city(&p, sx, sz).centre == Some(found));
    }

    #[test]
    fn city_blocks_show_up_in_their_chunks() {
        let Some(p) = palette() else { return };
        let end = End::new(12345);
        let found = end.locate_city(3000, 3000).expect("une cité");
        let (cx, cz) = (found.0 >> 4, found.2 >> 4);
        let column = end.column(&p, cx, cz);
        let purpur = p.named["purpur_block"];
        let count = (MIN_Y..=MAX_Y)
            .flat_map(|y| (0..16).flat_map(move |x| (0..16).map(move |z| (x, y, z))))
            .filter(|(x, y, z)| column.get(*x, *y, *z) == purpur)
            .count();
        assert!(count > 50, "{} blocs de purpur", count);
        let shulkers = end.shulkers(&p, cx, cz);
        assert!(!shulkers.is_empty());
        assert!(shulkers.iter().all(|s| s.0 >> 4 == cx && s.2 >> 4 == cz));
    }

    #[test]
    fn gateways_lead_to_outer_land() {
        let end = End::new(12345);
        for i in 0..20 {
            let (x, _, z) = gateway(i);
            let ((ex, ey, ez), made) = end.gateway_exit((x as f64, z as f64));
            let far = (ex as f64).hypot(ez as f64);
            assert!(
                (GATEWAY_REACH - 12.0..GATEWAY_REACH + 16.0 * 49.0).contains(&far),
                "passerelle {} : {}",
                i,
                far
            );
            if !made {
                assert_eq!(end.land(ex, ez).map(|l| l.0 + 1), Some(ey));
            }
            // Dans la même direction que la passerelle
            assert!((ex as f64 * x as f64 + ez as f64 * z as f64) > 0.0);
        }
    }
}
