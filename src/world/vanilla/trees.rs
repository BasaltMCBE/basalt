//! Arbres : leurs formes, et leur pousse (génération et pousses plantées par un joueur).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tree {
    Oak,
    FancyOak,
    SwampOak,
    Birch,
    TallBirch,
    Spruce,
    MegaSpruce,
    DarkOak,
    PaleOak,
    Acacia,
    Jungle,
    MegaJungle,
    JungleBush,
    Cherry,
    Mangrove,
    IceSpike,
}

/// Une liane accrochée au bloc qui se trouve dans cette direction (dx, dz). Sans direction,
/// une liane n'a aucune face : le jeu ne dessine rien.
pub(super) fn vine_towards(named: &dyn Fn(&str) -> u32, dx: i32, dz: i32) -> u32 {
    // (bits de `vine_direction_bits` : 1 sud, 2 ouest, 4 nord, 8 est)
    let bits = match (dx, dz) {
        (_, 1) => 1,
        (-1, _) => 2,
        (_, -1) => 4,
        _ => 8,
    };
    named(&format!("vine[vine_direction_bits={}]", bits))
}

/// Fait pousser un arbre à partir d'une pousse : le même arbre que ceux du terrain généré.
/// `wood` est l'essence (« oak », « spruce »…), `wide` dit si quatre pousses forment un carré
/// (grands arbres), (x, y, z) la pousse (le coin nord-ouest du carré). `get` lit le monde ;
/// le résultat liste les blocs que l'arbre pose. `None` : cette essence ne pousse pas ainsi.
pub fn grow_tree(
    p: &Palette,
    wood: &str,
    wide: bool,
    (x, y, z): (i32, i32, i32),
    seed: u64,
    get: &dyn Fn(i32, i32, i32) -> u32,
) -> Option<Vec<(i32, i32, i32, u32)>> {
    let kind = match (wood, wide) {
        ("oak", false) => {
            if seed.is_multiple_of(10) {
                Tree::FancyOak
            } else {
                Tree::Oak
            }
        }
        ("birch", false) => Tree::Birch,
        ("spruce", false) => Tree::Spruce,
        ("spruce", true) => Tree::MegaSpruce,
        ("jungle", false) => Tree::Jungle,
        ("jungle", true) => Tree::MegaJungle,
        ("acacia", false) => Tree::Acacia,
        ("cherry", false) => Tree::Cherry,
        // (comme dans le jeu : le chêne noir et le chêne pâle ne poussent que par quatre)
        ("dark_oak", true) => Tree::DarkOak,
        ("pale_oak", true) => Tree::PaleOak,
        _ => return None,
    };
    let plant = Plant {
        x,
        z,
        ground: y - 1,
        kind,
        seed,
        bees: false,
    };
    let height = (MAX_Y - MIN_Y + 1) as usize;
    let at = |lx: usize, lz: usize, yy: i32| (lx * 16 + lz) * height + (yy - MIN_Y) as usize;
    let mut out = Vec::new();
    // L'arbre déborde sur les chunks voisins : chacun reçoit sa part
    for cx in ((x - 12) >> 4)..=((x + 12) >> 4) {
        for cz in ((z - 12) >> 4)..=((z + 12) >> 4) {
            let (bx, bz) = (cx * 16, cz * 16);
            let mut blocks = vec![0u32; 256 * height];
            for lx in 0..16usize {
                for lz in 0..16usize {
                    for yy in (y - 2).max(MIN_Y)..=(y + 40).min(MAX_Y) {
                        blocks[at(lx, lz, yy)] = get(bx + lx as i32, yy, bz + lz as i32);
                    }
                }
            }
            let before = blocks.clone();
            plant.paint(&mut blocks, at, bx, bz, p);
            for lx in 0..16usize {
                for lz in 0..16usize {
                    for yy in y.max(MIN_Y)..=(y + 40).min(MAX_Y) {
                        let i = at(lx, lz, yy);
                        if blocks[i] != before[i] {
                            out.push((bx + lx as i32, yy, bz + lz as i32, blocks[i]));
                        }
                    }
                }
            }
        }
    }
    Some(out)
}

/// Un arbre à dessiner : position du pied, hauteur du sol et essence.
pub(super) struct Plant {
    pub(super) x: i32,
    pub(super) z: i32,
    pub(super) ground: i32,
    pub(super) kind: Tree,
    pub(super) seed: u64,
    /// Biome à abeilles (plaines, forêts fleuries) : nid possible sous les feuilles
    pub(super) bees: bool,
}

impl Plant {
    /// Dessine la partie de l'arbre qui tombe dans le chunk dont le coin est (bx, bz).
    pub(super) fn paint(
        &self,
        blocks: &mut [u32],
        at: impl Fn(usize, usize, i32) -> usize,
        bx: i32,
        bz: i32,
        p: &Palette,
    ) {
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.air);
        let mut rng = Rng::new(self.seed);
        let soft = [
            p.air,
            p.snow_layer,
            p.short_grass,
            p.water,
            named("fern"),
            named("seagrass"),
        ];
        // Pose un bloc (seulement sur de l'air, de l'herbe… sauf si `force`) ; vrai si posé
        let mut put = |x: i32, y: i32, z: i32, block: u32, force: bool| -> bool {
            let (lx, lz) = (x - bx, z - bz);
            if !(0..16).contains(&lx) || !(0..16).contains(&lz) || y <= MIN_Y || y > MAX_Y {
                return false;
            }
            let i = at(lx as usize, lz as usize, y);
            if force || soft.contains(&blocks[i]) {
                blocks[i] = block;
                return true;
            }
            false
        };
        let (x, z, base) = (self.x, self.z, self.ground + 1);
        let blob = |put: &mut dyn FnMut(i32, i32, i32, u32, bool) -> bool,
                    cx: i32,
                    cy: i32,
                    cz: i32,
                    r: i32,
                    h: i32,
                    leaves: u32,
                    rng: &mut Rng| {
            for dy in 0..h {
                let rr = if dy == h - 1 { r - 1 } else { r };
                for dx in -rr..=rr {
                    for dz in -rr..=rr {
                        if dx.abs() == rr && dz.abs() == rr && (dy == h - 1 || rng.below(2) == 0) {
                            continue;
                        }
                        put(cx + dx, cy + dy, cz + dz, leaves, false);
                    }
                }
            }
        };
        match self.kind {
            Tree::IceSpike => {
                let h = 6 + rng.below(10) as i32;
                let ice = named("packed_ice");
                for dy in 0..h {
                    let r: i32 = if dy < h / 3 { 1 } else { 0 };
                    for dx in -r..=r {
                        for dz in -r..=r {
                            if dx.abs() + dz.abs() <= r {
                                put(x + dx, base - 1 + dy, z + dz, ice, true);
                            }
                        }
                    }
                }
            }
            Tree::Oak | Tree::SwampOak | Tree::Birch | Tree::TallBirch => {
                // Forme du jeu (« blob ») : tronc de h blocs ; quatre couches de feuilles, les
                // deux du bas de rayon 2 (3 pour le chêne des marais), les deux du haut de
                // rayon 1 ; coins retirés en haut, et au hasard en dessous
                let (log, leaves, trunk) = match self.kind {
                    Tree::Birch => (p.birch_log, p.birch_leaves, 5 + rng.below(3) as i32),
                    Tree::TallBirch => (p.birch_log, p.birch_leaves, 10 + rng.below(4) as i32),
                    _ => (p.oak_log, p.oak_leaves, 4 + rng.below(3) as i32),
                };
                let wide = if self.kind == Tree::SwampOak { 3 } else { 2 };
                let top = base + trunk; // couche de feuilles la plus haute (au-dessus du tronc)
                for layer in 0..4 {
                    let y = top - 3 + layer;
                    let r: i32 = if layer < 2 { wide } else { 1 };
                    for dx in -r..=r {
                        for dz in -r..=r {
                            if dx.abs() == r && dz.abs() == r && (layer == 3 || rng.below(2) == 0) {
                                continue;
                            }
                            put(x + dx, y, z + dz, leaves, false);
                        }
                    }
                }
                for y in base..top {
                    put(x, y, z, log, true);
                }
                put(x, base - 1, z, p.dirt, true);
                if self.kind == Tree::SwampOak {
                    for _ in 0..8 {
                        let (dx, dz) = (rng.below(9) as i32 - 4, rng.below(9) as i32 - 4);
                        if dx.abs() == 4 || dz.abs() == 4 {
                            let vine = vine_towards(
                                &named,
                                -dx.signum() * (dx.abs() == 4) as i32,
                                -dz.signum() * (dx.abs() != 4) as i32,
                            );
                            for dy in 0..(1 + rng.below(4) as i32) {
                                put(x + dx, top - 3 - dy, z + dz, vine, false);
                            }
                        }
                    }
                }
                // Nid d'abeilles, parfois, sous les feuilles
                if self.bees && rng.below(20) == 0 {
                    put(x, top - 4, z + 1, named("bee_nest"), false);
                }
            }
            Tree::FancyOak => {
                // Grand chêne : tronc haut, branches en diagonale, boules de feuilles au bout
                let trunk = 8 + rng.below(5) as i32;
                let top = base + trunk;
                let ball = |put: &mut dyn FnMut(i32, i32, i32, u32, bool) -> bool,
                            cx: i32,
                            cy: i32,
                            cz: i32| {
                    for dy in 0..4i32 {
                        let r: i32 = if dy == 0 || dy == 3 { 2 } else { 3 };
                        for dx in -r..=r {
                            for dz in -r..=r {
                                if dx * dx + dz * dz <= r * r - (dy == 0 || dy == 3) as i32 {
                                    put(cx + dx, cy + dy, cz + dz, p.oak_leaves, false);
                                }
                            }
                        }
                    }
                };
                ball(&mut put, x, top - 2, z);
                for i in 0..(2 + rng.below(2) as i32) {
                    let (dx, dz) =
                        [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1)][rng.below(6) as usize];
                    let y0 = base + trunk / 2 + i;
                    for k in 1..=3 {
                        put(x + dx * k, y0 + k, z + dz * k, p.oak_log, true);
                    }
                    ball(&mut put, x + dx * 3, y0 + 2, z + dz * 3);
                }
                for y in base..top {
                    put(x, y, z, p.oak_log, true);
                }
                put(x, base - 1, z, p.dirt, true);
            }
            Tree::Spruce => {
                let trunk = 6 + rng.below(5) as i32;
                let top = base + trunk;
                let mut r: i32 = 0;
                for y in ((base + 2)..=(top + 1)).rev() {
                    for dx in -r..=r {
                        for dz in -r..=r {
                            if dx.abs() + dz.abs() <= r + 1 {
                                put(x + dx, y, z + dz, p.spruce_leaves, false);
                            }
                        }
                    }
                    r = if r >= 2 + (trunk > 8) as i32 {
                        1
                    } else {
                        r + 1
                    };
                }
                for y in base..top {
                    put(x, y, z, p.spruce_log, true);
                }
            }
            Tree::MegaSpruce => {
                let trunk = 14 + rng.below(12) as i32;
                let top = base + trunk;
                let mut r: i32 = 0;
                for y in ((top - trunk / 2)..=(top + 1)).rev() {
                    for dx in -r..=r + 1 {
                        for dz in -r..=r + 1 {
                            let d = (dx as f64 - 0.5).powi(2) + (dz as f64 - 0.5).powi(2);
                            // (0,75 : au sommet, le rayon nul couvre encore les quatre blocs du tronc —
                            // sinon la cime restait nue, le tronc dépassant du feuillage)
                            if d <= ((r as f64) + 0.75).powi(2) {
                                put(x + dx, y, z + dz, p.spruce_leaves, false);
                            }
                        }
                    }
                    r = if (top - y).rem_euclid(3) == 2 {
                        (r + 1).min(4)
                    } else {
                        r
                    };
                }
                for y in base..top {
                    for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        put(x + dx, y, z + dz, p.spruce_log, true);
                    }
                }
                for (dx, dz) in [(-1, -1), (2, 0), (0, 2), (-1, 1), (1, -1), (2, 2)] {
                    put(x + dx, base - 1, z + dz, named("podzol"), true);
                }
            }
            Tree::DarkOak | Tree::PaleOak => {
                let (log, leaves) = if self.kind == Tree::PaleOak {
                    (named("pale_oak_log"), named("pale_oak_leaves"))
                } else {
                    (named("dark_oak_log"), named("dark_oak_leaves"))
                };
                let trunk = 6 + rng.below(3) as i32;
                let top = base + trunk;
                for dy in -1..=1 {
                    let r = if dy == 1 { 2 } else { 3 };
                    for dx in -r..=r + 1 {
                        for dz in -r..=r + 1 {
                            if (dx == -r || dx == r + 1) && (dz == -r || dz == r + 1) {
                                continue;
                            }
                            put(x + dx, top + dy, z + dz, leaves, false);
                        }
                    }
                }
                for y in base..top {
                    for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        put(x + dx, y, z + dz, log, true);
                    }
                }
                // Un chêne pâle sur douze cache un cœur de grinceur dans son tronc, entre deux
                // bûches (choisi d'après sa place : le reste de la forêt ne change pas)
                let h = (x as i64).wrapping_mul(73_856_093) ^ (z as i64).wrapping_mul(19_349_663);
                if self.kind == Tree::PaleOak && h.rem_euclid(12) == 0 {
                    put(
                        x,
                        base + 2,
                        z,
                        named("creaking_heart[creaking_heart_state=dormant,natural=1]"),
                        true,
                    );
                }
                // Sur une pente, les colonnes du tronc plus basses descendent jusqu'au sol
                for (dx, dz) in [(1, 0), (0, 1), (1, 1)] {
                    for y in (base - 3..base).rev() {
                        if !put(x + dx, y, z + dz, log, false) {
                            break;
                        }
                    }
                }
            }
            Tree::Acacia => {
                let trunk = 5 + rng.below(3) as i32;
                let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][rng.below(4) as usize];
                let bend = trunk - 2 - rng.below(2) as i32;
                let (mut tx, mut tz) = (x, z);
                for i in 0..trunk {
                    if i >= bend {
                        tx += dx;
                        tz += dz;
                    }
                    put(tx, base + i, tz, named("acacia_log"), true);
                }
                let top = base + trunk;
                for (r, y) in [(3i32, top - 1), (1i32, top)] {
                    for ox in -r..=r {
                        for oz in -r..=r {
                            if ox.abs() + oz.abs() <= r + 1 && !(ox.abs() == r && oz.abs() == r) {
                                put(tx + ox, y, tz + oz, named("acacia_leaves"), false);
                            }
                        }
                    }
                }
            }
            Tree::Jungle | Tree::JungleBush => {
                let (log, leaves) = (named("jungle_log"), named("jungle_leaves"));
                if self.kind == Tree::JungleBush {
                    put(x, base, z, log, true);
                    blob(&mut put, x, base, z, 2, 2, p.oak_leaves, &mut rng);
                    return;
                }
                let trunk = 7 + rng.below(6) as i32;
                let top = base + trunk;
                blob(&mut put, x, top - 2, z, 2, 3, leaves, &mut rng);
                for y in base..top {
                    put(x, y, z, log, true);
                }
                for _ in 0..4 {
                    let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][rng.below(4) as usize];
                    let vine = vine_towards(&named, -dx, -dz);
                    for dy in 0..(2 + rng.below(4) as i32) {
                        put(x + dx, top - 3 - dy, z + dz, vine, false);
                    }
                }
            }
            Tree::MegaJungle => {
                let (log, leaves) = (named("jungle_log"), named("jungle_leaves"));
                let trunk = 18 + rng.below(12) as i32;
                let top = base + trunk;
                for dy in 0..3 {
                    let r = 4 - dy;
                    for dx in -r..=r + 1 {
                        for dz in -r..=r + 1 {
                            let d = (dx as f64 - 0.5).powi(2) + (dz as f64 - 0.5).powi(2);
                            if d <= (r as f64 + 0.5).powi(2) {
                                put(x + dx, top - 1 + dy, z + dz, leaves, false);
                            }
                        }
                    }
                }
                // Branches avec un peu de feuillage, le long du tronc
                for i in 0..3 {
                    let y = top - 6 - i * 4;
                    let (dx, dz) = [(3, 0), (-2, 0), (0, 3), (0, -2)][rng.below(4) as usize];
                    put(x + dx / 2, y, z + dz / 2, log, true);
                    blob(&mut put, x + dx, y, z + dz, 2, 2, leaves, &mut rng);
                }
                for y in base..top {
                    for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        put(x + dx, y, z + dz, log, true);
                    }
                }
                // Sur une pente, les colonnes du tronc plus basses descendent jusqu'au sol
                for (dx, dz) in [(1, 0), (0, 1), (1, 1)] {
                    for y in (base - 3..base).rev() {
                        if !put(x + dx, y, z + dz, log, false) {
                            break;
                        }
                    }
                }
            }
            Tree::Cherry => {
                // Cerisier : tronc qui se divise en deux branches obliques ; chacune porte une
                // large couronne aplatie dont le bord retombe en feuilles pendantes
                let (log, leaves) = (named("cherry_log"), named("cherry_leaves"));
                let trunk = 3 + rng.below(2) as i32;
                for y in base..(base + trunk) {
                    put(x, y, z, log, true);
                }
                let branches: &[(i32, i32)] = if rng.below(3) == 0 {
                    &[(1, 0)]
                } else {
                    &[(1, 0), (-1, 0)]
                };
                let flip = rng.below(2) == 0;
                for (bx2, bz2) in branches {
                    let (dx, dz) = if flip { (*bz2, *bx2) } else { (*bx2, *bz2) };
                    let len = 3 + rng.below(2) as i32;
                    let (mut cx, mut cy, mut cz) = (x, base + trunk - 1, z);
                    for k in 0..len {
                        cx += dx;
                        cz += dz;
                        if k > 0 {
                            cy += 1;
                        }
                        put(cx, cy, cz, log, true);
                    }
                    cy += 1;
                    put(cx, cy, cz, log, true);
                    // Couronne : ellipse de rayon 4, sur 4 couches
                    for dy in -1..=2i32 {
                        let r: i32 = match dy {
                            -1 => 3,
                            0 | 1 => 4,
                            _ => 2,
                        };
                        for ox in -r..=r {
                            for oz in -r..=r {
                                let d = ox * ox + oz * oz;
                                if d <= r * r && !(d > (r - 1) * (r - 1) && rng.below(3) == 0) {
                                    put(cx + ox, cy + dy, cz + oz, leaves, false);
                                }
                            }
                        }
                    }
                    // Feuilles pendantes sous le bord
                    for _ in 0..10 {
                        let (ox, oz) = (rng.below(7) as i32 - 3, rng.below(7) as i32 - 3);
                        if ox * ox + oz * oz >= 7 {
                            for dy in 1..=(1 + rng.below(2) as i32) {
                                put(cx + ox, cy - 1 - dy, cz + oz, leaves, false);
                            }
                        }
                    }
                }
            }
            Tree::Mangrove => {
                let (log, leaves, roots) = (
                    named("mangrove_log"),
                    named("mangrove_leaves"),
                    named("mangrove_roots"),
                );
                let trunk = 6 + rng.below(4) as i32;
                let lift = 2 + rng.below(2) as i32;
                let start = base.max(SEA_LEVEL + 1) + lift;
                let top = start + trunk;
                // Racines : de la base du tronc jusqu'au sol, en diagonale
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    for i in 0..=(start - base + 1) {
                        put(
                            x + dx * (1 + i / 2),
                            start - i,
                            z + dz * (1 + i / 2),
                            roots,
                            false,
                        );
                    }
                }
                blob(&mut put, x, top - 2, z, 3, 3, leaves, &mut rng);
                for y in (base - 1)..top {
                    put(x, y, z, if y < start { roots } else { log }, true);
                }
            }
        }
    }
}
