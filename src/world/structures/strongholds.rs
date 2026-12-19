//! Forts : leurs 128 emplacements par monde et leur construction.

use super::*;

// --- Forts ------------------------------------------------------------------------------
//
// Les 128 forts du monde sont posés en huit anneaux autour du centre, comme dans le jeu :
// trois sur le premier (entre 1 280 et 2 816 blocs), puis de plus en plus. Chacun a un
// couloir à autel, un carrefour avec sa réserve, une bibliothèque, une prison, et la salle du
// portail de l'End : douze cadres autour d'un bassin de lave, un générateur de poissons
// d'argent au pied de l'escalier.

/// Un fort déborde d'au plus ce nombre de chunks autour de son chunk de départ.
pub(super) const STRONGHOLD_REACH: i32 = 3;

/// Les chunks des 128 forts de ce monde.
pub(super) fn strongholds<'c>(v: &Vanilla, cache: &'c PlanCache) -> &'c [(i32, i32)] {
    cache
        .strongholds
        .get_or_init(|| stronghold_chunks(v.seed()))
}

/// Les chunks des 128 forts d'une graine, anneau par anneau.
pub fn stronghold_chunks(seed: u64) -> Vec<(i32, i32)> {
    let mut rng = Rng::new(mix(seed, 0, 0, 0x5354_524f));
    let mut out = Vec::with_capacity(128);
    let (mut ring, mut per_ring, mut placed_in_ring) = (0, 3, 0);
    let mut angle = rng.unit() * std::f64::consts::TAU;
    const SPREAD: f64 = 32.0;
    while out.len() < 128 {
        let dist = 4.0 * SPREAD + SPREAD * ring as f64 * 6.0 + (rng.unit() - 0.5) * SPREAD * 2.5;
        out.push((
            (angle.cos() * dist).round() as i32,
            (angle.sin() * dist).round() as i32,
        ));
        angle += std::f64::consts::TAU / per_ring as f64;
        placed_in_ring += 1;
        if placed_in_ring == per_ring {
            ring += 1;
            placed_in_ring = 0;
            per_ring += 2 * per_ring / (ring + 1);
            per_ring = per_ring.min(128 - out.len());
            angle += rng.unit() * std::f64::consts::PI;
        }
    }
    out
}

/// Pierre taillée, moussue ou fissurée.
pub(super) fn brick(b: &mut Builder, rng: &mut Rng, pos: (i32, i32, i32)) {
    let n = match rng.below(10) {
        0..=4 => "stone_bricks",
        5..=7 => "mossy_stone_bricks",
        _ => "cracked_stone_bricks",
    };
    b.set(pos, n);
}

/// Une pièce fermée de pierre taillée (bornes incluses, murs compris), vidée dedans.
pub(super) fn brick_room(b: &mut Builder, rng: &mut Rng, a: (i32, i32, i32), c: (i32, i32, i32)) {
    for x in a.0..=c.0 {
        for y in a.1..=c.1 {
            for z in a.2..=c.2 {
                if x == a.0 || x == c.0 || y == a.1 || y == c.1 || z == a.2 || z == c.2 {
                    brick(b, rng, (x, y, z));
                } else {
                    b.air((x, y, z));
                }
            }
        }
    }
}

/// Le fort dont l'anneau du portail est centré en (x, y, z) (y : hauteur des cadres).
pub(super) fn stronghold(b: &mut Builder, rng: &mut Rng, rx: i32, ry: i32, rz: i32) {
    let (x0, y0, z0) = (rx - 56, ry - 4, rz);
    // Le couloir de l'autel, d'ouest en est
    brick_room(b, rng, (x0, y0, z0 - 2), (x0 + 23, y0 + 4, z0 + 2));
    b.chest((x0 + 11, y0 + 1, z0 - 1), D::S, Loot::StrongholdCorridor);
    b.set((x0 + 11, y0 + 1, z0 - 2), "chiseled_stone_bricks");
    b.set(
        (x0 + 5, y0 + 1, z0 + 1),
        "torch[torch_facing_direction=top]",
    );
    b.set(
        (x0 + 18, y0 + 1, z0 - 1),
        "torch[torch_facing_direction=top]",
    );
    // Le carrefour et sa réserve
    let (cx, cz) = (x0 + 29, z0);
    brick_room(b, rng, (x0 + 24, y0, z0 - 5), (x0 + 34, y0 + 7, z0 + 5));
    for (dx, dz) in [(-4, -4), (4, -4), (-4, 4), (4, 4)] {
        b.set(
            (cx + dx, y0 + 1, cz + dz),
            "torch[torch_facing_direction=top]",
        );
    }
    for y in y0 + 1..y0 + 7 {
        b.set((cx, y, cz), "stone_bricks");
    }
    b.chest((x0 + 33, y0 + 1, z0 + 3), D::W, Loot::StrongholdCrossing);
    // La bibliothèque, au nord
    brick_room(b, rng, (x0 + 22, y0, z0 - 17), (x0 + 36, y0 + 7, z0 - 6));
    b.fill((x0 + 23, y0, z0 - 16), (x0 + 35, y0, z0 - 7), "oak_planks");
    for y in y0 + 1..=y0 + 5 {
        for x in x0 + 23..=x0 + 35 {
            b.set((x, y, z0 - 16), "bookshelf");
            if x != cx && y <= y0 + 3 && !(cx - 1..=cx + 1).contains(&x) {
                b.set((x, y, z0 - 12), "bookshelf");
                b.set((x, y, z0 - 9), "bookshelf");
            }
        }
        for z in z0 - 16..=z0 - 7 {
            b.set((x0 + 23, y, z), "bookshelf");
            b.set((x0 + 35, y, z), "bookshelf");
        }
    }
    for _ in 0..6 {
        let pos = (
            x0 + 24 + rng.below(11) as i32,
            y0 + 4 + rng.below(3) as i32,
            z0 - 15 + rng.below(8) as i32,
        );
        b.set(pos, "web");
    }
    b.chest((x0 + 34, y0 + 1, z0 - 14), D::W, Loot::StrongholdLibrary);
    for y in y0 + 1..=y0 + 3 {
        b.air((cx, y, z0 - 6));
        b.air((cx, y, z0 - 5));
    }
    // La prison, au sud
    brick_room(b, rng, (x0 + 25, y0, z0 + 6), (x0 + 33, y0 + 4, z0 + 12));
    for y in y0 + 1..=y0 + 3 {
        for x in x0 + 26..=x0 + 32 {
            b.set((x, y, z0 + 9), "iron_bars");
        }
        for z in z0 + 9..=z0 + 11 {
            b.set((cx, y, z), "iron_bars");
        }
    }
    for y in y0 + 1..=y0 + 2 {
        b.air((cx, y, z0 + 5));
        b.air((cx, y, z0 + 6));
    }
    // Le couloir du portail, puis la salle
    brick_room(b, rng, (x0 + 35, y0, z0 - 2), (x0 + 44, y0 + 4, z0 + 2));
    brick_room(b, rng, (x0 + 45, y0, z0 - 6), (x0 + 62, y0 + 9, z0 + 6));
    for y in y0 + 1..=y0 + 3 {
        for z in z0 - 1..=z0 + 1 {
            for x in [x0 + 23, x0 + 24, x0 + 34, x0 + 35, x0 + 44, x0 + 45] {
                b.air((x, y, z));
            }
        }
    }
    // L'estrade : pierre jusque sous les cadres, la lave au milieu, l'escalier à l'ouest
    b.fill(
        (rx - 3, y0 + 1, rz - 3),
        (rx + 3, ry - 1, rz + 3),
        "stone_bricks",
    );
    b.fill((rx - 1, ry - 1, rz - 1), (rx + 1, ry - 1, rz + 1), "lava");
    for (i, x) in (rx - 6..=rx - 4).enumerate() {
        let top = y0 + 1 + i as i32;
        for z in rz - 1..=rz + 1 {
            if top > y0 + 1 {
                b.fill((x, y0 + 1, z), (x, top - 1, z), "stone_bricks");
            }
            b.set(
                (x, top, z),
                &format!(
                    "stone_brick_stairs[weirdo_direction={},upside_down_bit=0]",
                    D::E.stairs()
                ),
            );
        }
    }
    // Les douze cadres, tournés vers le bassin ; chacun a une chance sur dix d'avoir son œil
    for i in -1..=1 {
        for (pos, facing) in [
            ((rx + i, ry, rz - 2), D::S),
            ((rx + i, ry, rz + 2), D::N),
            ((rx - 2, ry, rz + i), D::E),
            ((rx + 2, ry, rz + i), D::W),
        ] {
            let eye = u8::from(rng.below(10) == 0);
            b.set(
                pos,
                &format!(
                    "end_portal_frame[minecraft:cardinal_direction={},end_portal_eye_bit={}]",
                    facing.name(),
                    eye
                ),
            );
        }
    }
    for i in -1..=1 {
        for j in -1..=1 {
            b.air((rx + i, ry, rz + j));
        }
    }
    // Le générateur de poissons d'argent, au pied de l'escalier
    b.set((rx - 6, y0 + 1, rz + 3), "mob_spawner");
    b.spawners
        .push(((rx - 6, y0 + 1, rz + 3), "minecraft:silverfish"));
    for (dx, dz) in [(-8, -5), (-8, 5), (5, -5), (5, 5)] {
        b.set(
            (rx + dx, y0 + 1, rz + dz),
            "torch[torch_facing_direction=top]",
        );
    }
}
