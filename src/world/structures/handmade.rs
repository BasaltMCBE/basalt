//! Structures de la surface faites à la main : monuments océaniques, cabanes de sorcière,
//! trésors enfouis, puits du désert, donjons, et, quand les plans officiels du jeu ne sont
//! pas fournis, épaves, ruines océaniques, igloos, portails en ruine, fossiles et manoirs.
//!
//! Le jeu Java les construit pièce par pièce, ou à partir de ses plans (qui appartiennent à
//! Mojang) : ce qui suit reprend leur allure, leur taille, leurs coffres et leurs habitants,
//! sans recopier ni leurs plans ni leur code.

use super::*;

/// Position à `t` blocs de `from` dans la direction `d`, décalée de `off` sur le côté.
fn along(from: (i32, i32), d: D, t: i32, off: i32) -> (i32, i32) {
    let (sx, sz) = d.step();
    let (ox, oz) = d.turn(1).step();
    (from.0 + sx * t + ox * off, from.1 + sz * t + oz * off)
}

/// Matériaux des murs d'un monument : surtout des briques, un peu de prismarine brute.
fn prismarine(rng: &mut Rng) -> &'static str {
    if rng.below(10) < 7 {
        "prismarine_bricks"
    } else {
        "prismarine"
    }
}

/// Une boîte de prismarine (de `a` à `c`) pleine d'eau : sol, plafond et murs, des lanternes
/// de mer sur les murs, de la prismarine sombre au bord du toit.
fn sea_box(b: &mut Builder, rng: &mut Rng, a: (i32, i32, i32), c: (i32, i32, i32)) {
    for x in a.0..=c.0 {
        for y in a.1..=c.1 {
            for z in a.2..=c.2 {
                let side = x == a.0 || x == c.0 || z == a.2 || z == c.2;
                let edge = y == a.1 || y == c.1;
                if !side && !edge {
                    b.water((x, y, z));
                } else if y == c.1 && side {
                    b.set((x, y, z), "dark_prismarine");
                } else if side && !edge && (y - a.1) % 6 == 3 && ((x - a.0) + (z - a.2)) % 4 == 2 {
                    b.set((x, y, z), "sea_lantern");
                } else {
                    let m = prismarine(rng);
                    b.set((x, y, z), m);
                }
            }
        }
    }
}

/// Monument océanique : posé sur le fond d'un océan profond, son toit juste sous la surface.
/// Une entrée voûtée au sud, deux ailes et un corps central de trois étages, un penthouse ;
/// au cœur, huit blocs d'or dans une gaine de prismarine sombre, et des éponges mouillées
/// sous un plafond. Trois grands gardiens (un par aile, un dans le penthouse) ; les gardiens
/// naissent dans l'eau du monument.
pub(super) fn monument(b: &mut Builder, rng: &mut Rng, cx: i32, cz: i32) {
    let y0 = SEA_LEVEL - 23;
    let at = |dx: i32, dy: i32, dz: i32| (cx + dx, y0 + dy, cz + dz);
    // L'emprise : de l'eau jusqu'à la surface, un socle, des piliers jusqu'au fond
    for dx in -29..=28 {
        for dz in -29..=28 {
            let (x, z) = (cx + dx, cz + dz);
            let ground = b.top(x, z);
            for y in y0..SEA_LEVEL {
                b.water((x, y, z));
            }
            let m = prismarine(rng);
            b.set((x, y0 - 1, z), m);
            let edge = dx == -29 || dx == 28 || dz == -29 || dz == 28;
            if edge || (dx % 5 == 0 && dz % 5 == 0) {
                for y in ground + 1..y0 - 1 {
                    b.set((x, y, z), "prismarine");
                }
            }
        }
    }
    // Les ailes, le corps, l'entrée, les deux passages vers les ailes
    sea_box(b, rng, at(-28, 0, -28), at(-16, 14, -4));
    sea_box(b, rng, at(16, 0, -28), at(28, 14, -4));
    sea_box(b, rng, at(-17, 0, -12), at(-13, 5, -6));
    sea_box(b, rng, at(13, 0, -12), at(17, 5, -6));
    sea_box(b, rng, at(-14, 0, -22), at(14, 18, 12));
    sea_box(b, rng, at(-6, 0, 12), at(6, 11, 27));
    sea_box(b, rng, at(-8, 18, -14), at(8, 23, 2));
    // Les étages du corps, ouverts sur un atrium
    for dy in [6, 12] {
        for dx in -13i32..=13 {
            for dz in -21..=11 {
                if !(dx.abs() <= 4 && (2..=8).contains(&dz)) {
                    let m = prismarine(rng);
                    b.set(at(dx, dy, dz), m);
                }
            }
        }
    }
    // Les ouvertures : l'arche de l'entrée, puis d'une pièce à l'autre
    for (a, c) in [
        (at(-2, 1, 27), at(2, 7, 27)),
        (at(-2, 1, 12), at(2, 5, 12)),
        (at(-17, 1, -11), at(-13, 4, -7)),
        (at(13, 1, -11), at(17, 4, -7)),
        (at(-1, 18, -7), at(1, 18, -5)),
        (at(-1, 6, 4), at(1, 12, 6)),
    ] {
        for x in a.0..=c.0 {
            for y in a.1..=c.1 {
                for z in a.2..=c.2 {
                    b.water((x, y, z));
                }
            }
        }
    }
    // Le cœur : huit blocs d'or dans une gaine de prismarine sombre
    for dx in -2..=1 {
        for dy in 7..=10 {
            for dz in -6..=-3 {
                let core =
                    (-1..=0).contains(&dx) && (8..=9).contains(&dy) && (-5..=-4).contains(&dz);
                b.set(
                    at(dx, dy, dz),
                    if core {
                        "gold_block"
                    } else {
                        "dark_prismarine"
                    },
                );
            }
        }
    }
    // Des éponges mouillées sous le plafond du dernier étage
    for dx in 6..=9 {
        for dz in -19..=-16 {
            if rng.below(3) != 0 {
                b.set(at(dx, 17, dz), "wet_sponge");
            }
        }
    }
    // Les colonnes de la façade, coiffées de lanternes
    for dx in [-12, -8, 8, 12] {
        for dy in 0..=10 {
            b.set(
                at(dx, dy, 14),
                if dy == 10 {
                    "sea_lantern"
                } else {
                    "prismarine_bricks"
                },
            );
        }
    }
    // Les habitants : trois grands gardiens ; les gardiens naissent dans toute l'eau du monument
    for (dx, dy, dz) in [(-22, 7, -16), (22, 7, -16), (0, 20, -6)] {
        b.mobs.push((at(dx, dy, dz), "minecraft:elder_guardian"));
    }
    for dx in (-26..=26).step_by(6) {
        for dz in (-26..=26).step_by(6) {
            for dy in [2, 8, 14] {
                let pos = at(dx, dy, dz);
                if b.blocks.get(&pos) == Some(&b.p.water) {
                    b.spawns.push((pos, "minecraft:guardian"));
                }
            }
        }
    }
    b.no_trees.push((cx - 29, cz - 29, cx + 28, cz + 28));
}

/// Cabane de sorcière : une pièce de planches de sapin sur pilotis de chêne au-dessus du
/// marais, un porche, un chaudron et un établi. Une sorcière et un chat noir y vivent ; les
/// sorcières y naissent la nuit.
pub(super) fn swamp_hut(b: &mut Builder, rng: &mut Rng, cx: i32, cz: i32) {
    let (x0, z0) = (cx - 3, cz - 4);
    let ground = (0..7)
        .flat_map(|dx| (0..9).map(move |dz| (dx, dz)))
        .map(|(dx, dz)| b.top(x0 + dx, z0 + dz))
        .max()
        .unwrap_or(SEA_LEVEL);
    let y = ground.max(SEA_LEVEL) + 3;
    // Pilotis aux quatre coins de la pièce et du porche
    for (dx, dz) in [(1, 2), (5, 2), (1, 8), (5, 8), (1, 0), (5, 0)] {
        let (x, z) = (x0 + dx, z0 + dz);
        let low = b.top(x, z);
        for yy in low + 1..y {
            b.set((x, yy, z), "oak_log");
        }
    }
    // Le plancher, la pièce, le porche
    b.fill((x0, y, z0), (x0 + 6, y, z0 + 8), "spruce_planks");
    for dx in 1..=5 {
        for dz in 2..=8 {
            let wall = dx == 1 || dx == 5 || dz == 2 || dz == 8;
            for h in 1..=3 {
                let window =
                    wall && h == 2 && ((dz == 5 && (dx == 1 || dx == 5)) || (dz == 8 && dx == 3));
                let door = dz == 2 && dx == 3 && h <= 2;
                let name = if !wall || door {
                    "air"
                } else if window {
                    "oak_fence"
                } else if (dx == 1 || dx == 5) && (dz == 2 || dz == 8) {
                    "oak_log"
                } else {
                    "spruce_planks"
                };
                if name == "air" {
                    b.air((x0 + dx, y + h, z0 + dz));
                } else {
                    b.set((x0 + dx, y + h, z0 + dz), name);
                }
            }
        }
    }
    for dx in [1, 5] {
        b.set((x0 + dx, y + 1, z0), "oak_fence");
    }
    // Le toit, débordant d'un bloc
    b.fill(
        (x0, y + 4, z0 + 1),
        (x0 + 6, y + 4, z0 + 9),
        "spruce_planks",
    );
    b.fill(
        (x0 + 1, y + 5, z0 + 2),
        (x0 + 5, y + 5, z0 + 8),
        "spruce_planks",
    );
    // Le mobilier
    b.set((x0 + 4, y + 1, z0 + 7), "cauldron");
    b.set((x0 + 2, y + 1, z0 + 7), "crafting_table");
    if rng.below(2) == 0 {
        b.set((x0 + 2, y + 1, z0 + 3), "red_mushroom");
    }
    b.mobs.push(((x0 + 3, y + 1, z0 + 5), "minecraft:witch"));
    b.mobs
        .push(((x0 + 3, y + 1, z0 + 4), "minecraft:cat#black"));
    for (dx, dz) in [(2, 4), (3, 6), (4, 4)] {
        b.spawns
            .push(((x0 + dx, y + 1, z0 + dz), "minecraft:witch"));
    }
    for dx in 0..7 {
        for dz in 0..10 {
            b.clear.push((x0 + dx, z0 + dz, y));
        }
    }
    b.no_trees.push((x0 - 1, z0 - 1, x0 + 7, z0 + 9));
}

/// Trésor enfoui : un coffre sous le sable d'une plage, avec le cœur de la mer.
pub(super) fn buried_treasure(b: &mut Builder, x: i32, z: i32) {
    let top = b.top(x, z);
    b.chest((x, top - 2, z), D::N, Loot::BuriedTreasure);
}

/// Puits du désert : un socle de grès, un bassin d'eau en croix, quatre piliers et un toit.
pub(super) fn desert_well(b: &mut Builder, x: i32, z: i32) {
    let y = b.top(x, z);
    b.fill((x - 2, y - 1, z - 2), (x + 2, y, z + 2), "sandstone");
    for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
        b.water((x + dx, y, z + dz));
    }
    b.water((x, y - 1, z));
    // (sous l'eau, un bloc de sable suspect, comme dans le jeu)
    b.set((x, y - 2, z), "suspicious_sand");
    for dx in -2i32..=2 {
        for dz in -2i32..=2 {
            if dx.abs() == 2 || dz.abs() == 2 {
                if (dx == 0 || dz == 0) && (dx.abs() == 2 || dz.abs() == 2) {
                    b.set(
                        (x + dx, y + 1, z + dz),
                        "sandstone_slab[minecraft:vertical_half=bottom]",
                    );
                } else {
                    b.set((x + dx, y + 1, z + dz), "sandstone");
                }
            }
        }
    }
    for (dx, dz) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        for h in 1..=3 {
            b.set((x + dx, y + h, z + dz), "sandstone");
        }
    }
    b.fill(
        (x - 1, y + 4, z - 1),
        (x + 1, y + 4, z + 1),
        "sandstone_slab[minecraft:vertical_half=bottom]",
    );
    b.set((x, y + 4, z), "sandstone");
    b.no_trees.push((x - 3, z - 3, x + 3, z + 3));
}

/// Donjon : une salle de pierre moussue sous terre, un générateur (zombie une fois sur deux,
/// squelette ou araignée sinon) et un ou deux coffres contre les murs.
pub(super) fn dungeon(b: &mut Builder, rng: &mut Rng, x: i32, y: i32, z: i32) {
    let (hx, hz) = (2 + rng.below(2) as i32, 2 + rng.below(2) as i32);
    for dx in -hx - 1..=hx + 1 {
        for dz in -hz - 1..=hz + 1 {
            for dy in -1..=4 {
                let wall = dx.abs() == hx + 1 || dz.abs() == hz + 1 || dy == -1 || dy == 4;
                let pos = (x + dx, y + dy, z + dz);
                if !wall {
                    b.air(pos);
                } else if dy == -1 && rng.below(4) == 0 {
                    b.set(pos, "mossy_cobblestone");
                } else {
                    b.set(
                        pos,
                        if dy == -1 {
                            "mossy_cobblestone"
                        } else {
                            "cobblestone"
                        },
                    );
                }
            }
        }
    }
    let mob = match rng.below(4) {
        0 | 1 => "minecraft:zombie",
        2 => "minecraft:skeleton",
        _ => "minecraft:spider",
    };
    b.set((x, y, z), "mob_spawner");
    b.spawners.push(((x, y, z), mob));
    let chests = 1 + rng.below(2);
    for i in 0..chests {
        let (pos, front) = if i == 0 {
            ((x - hx, y, z), D::E)
        } else {
            ((x + hx, y, z), D::W)
        };
        b.chest(pos, front, Loot::Dungeon);
    }
}

const SHIP_WOODS: [&str; 6] = ["oak", "spruce", "dark_oak", "jungle", "birch", "acacia"];

/// Épave : une coque de planches longue de 16 à 23 blocs, un pont percé, un mât brisé, et
/// trois coffres (vivres à la poupe, trésor au milieu, cartes à la proue). Au fond de l'eau,
/// la cale est pleine d'eau ; une épave échouée sur une plage n'en a pas.
pub(super) fn shipwreck(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    let wood = SHIP_WOODS[rng.below(SHIP_WOODS.len() as u32) as usize];
    let (planks, log) = (format!("{}_planks", wood), format!("{}_log", wood));
    let d = if rng.below(2) == 0 { D::E } else { D::S };
    let len = 16 + rng.below(8) as i32;
    let start = (x - d.step().0 * len / 2, z - d.step().1 * len / 2);
    let y = y - 1;
    let fill = |b: &mut Builder, pos: (i32, i32, i32)| {
        if pos.1 < SEA_LEVEL {
            b.water(pos)
        } else {
            b.air(pos)
        }
    };
    for t in 0..len {
        // (la coque s'affine aux deux bouts)
        let half = if t < 2 || t >= len - 2 { 1 } else { 2 };
        for off in -half..=half {
            let (px, pz) = along(start, d, t, off);
            for h in 0..=4 {
                let pos = (px, y + h, pz);
                let hull = (h == 0 && off.abs() < half) || (off.abs() == half && h <= 3) || h == 3;
                let broken = rng.below(100) < 12 && h >= 2;
                if hull && !broken {
                    b.set(pos, &planks);
                } else if h < 3 || (h == 4 && off.abs() < half) {
                    fill(b, pos);
                }
            }
        }
    }
    // Le mât, cassé à mi-hauteur une fois sur deux
    let (mx, mz) = along(start, d, len / 2, 0);
    let mast = if rng.below(2) == 0 { 4 } else { 8 };
    for h in 4..4 + mast {
        b.set((mx, y + h, mz), &log);
    }
    let back = d.turn(2);
    let (sx, sz) = along(start, d, 2, 0);
    b.chest((sx, y + 1, sz), d, Loot::ShipwreckSupply);
    let (tx, tz) = along(start, d, len / 2 + 2, 0);
    b.chest((tx, y + 1, tz), back, Loot::ShipwreckTreasure);
    let (cx, cz) = along(start, d, len - 3, 0);
    b.chest((cx, y + 1, cz), back, Loot::ShipwreckMap);
}

/// Ruine océanique : murs effondrés de briques de pierre (eaux froides) ou de grès (eaux
/// chaudes) sur le fond, souvent un coffre. Une sur cinq est grande, avec des pièces.
pub(super) fn ocean_ruin(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    let warm = matches!(
        b.biome(x, z),
        B::WarmOcean | B::LukewarmOcean | B::DeepLukewarmOcean
    );
    let stones: &[&str] = if warm {
        &[
            "sandstone",
            "cut_sandstone",
            "chiseled_sandstone",
            "smooth_sandstone",
        ]
    } else {
        &[
            "stone_bricks",
            "mossy_stone_bricks",
            "cracked_stone_bricks",
            "cobblestone",
        ]
    };
    let big = rng.below(5) == 0;
    let h = if big { 6 } else { 3 };
    let y = y - 1;
    for dx in -h..=h {
        for dz in -h..=h {
            let pos = (x + dx, y, z + dz);
            let m = pick(rng, stones);
            b.set(pos, m);
            let wall = dx.abs() == h
                || dz.abs() == h
                || (big && (dx == 0 || dz == 0) && (dx.abs() + dz.abs()) % 5 != 2);
            if wall {
                let tall = 1 + rng.below(4) as i32;
                for k in 1..=tall {
                    if rng.below(6) != 0 {
                        let m = pick(rng, stones);
                        b.set((x + dx, y + k, z + dz), m);
                    }
                }
            } else {
                for k in 1..=3 {
                    if y + k < SEA_LEVEL {
                        b.water((x + dx, y + k, z + dz));
                    }
                }
            }
        }
    }
    if big || rng.below(2) == 0 {
        b.chest((x + 1, y + 1, z + 1), D::N, Loot::OceanRuin);
    }
    if big {
        b.chest((x - h + 2, y + 1, z - h + 2), D::S, Loot::OceanRuin);
    }
}

/// Igloo : un dôme de neige, un tapis blanc, un lit, un four et un établi. Une fois sur deux,
/// une échelle cachée sous le tapis descend vers un laboratoire : un coffre, un alambic, un
/// chaudron, un villageois et un zombie villageois derrière des barreaux.
pub(super) fn igloo(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    for dx in -3i32..=3 {
        for dz in -3i32..=3 {
            for dy in 0i32..=4 {
                let r = |rr: f64| {
                    (dx * dx + dz * dz) as f64 / (rr * rr)
                        + (dy * dy) as f64 / ((rr + 1.0) * (rr + 1.0))
                        <= 1.0
                };
                if !r(3.4) {
                    continue;
                }
                let pos = (x + dx, y + dy, z + dz);
                if r(2.4) && dy >= 0 {
                    if dy == 0 {
                        b.set(pos, "white_carpet");
                    } else {
                        b.air(pos);
                    }
                } else {
                    b.set(pos, "snow");
                }
            }
            b.set((x + dx, y - 1, z + dz), "snow");
        }
    }
    // L'entrée, au sud
    for dz in 3..=4 {
        b.air((x, y, z + dz));
        b.air((x, y + 1, z + dz));
        for dx in [-1, 1] {
            b.set((x + dx, y, z + dz), "snow");
            b.set((x + dx, y + 1, z + dz), "snow");
        }
        b.set((x, y + 2, z + dz), "snow");
    }
    // Le mobilier
    b.set(
        (x - 1, y, z - 2),
        &format!("bed[direction={},head_piece_bit=1]", legacy(D::N)),
    );
    b.set(
        (x - 1, y, z - 1),
        &format!("bed[direction={},head_piece_bit=0]", legacy(D::N)),
    );
    b.set(
        (x + 2, y, z),
        &format!("furnace[minecraft:cardinal_direction={}]", D::W.name()),
    );
    b.set((x + 1, y, z - 2), "crafting_table");
    if rng.below(2) == 0 {
        return;
    }
    // Le laboratoire, sous le tapis
    let depth = 4 + rng.below(6) as i32;
    let lab = y - depth - 4;
    for h in lab + 1..y {
        b.set(
            (x + 1, h, z + 1),
            &format!("ladder[facing_direction={}]", D::S.facing()),
        );
    }
    b.set((x + 1, y, z + 1), "white_carpet");
    for dx in -3i32..=3 {
        for dz in 1..=9 {
            for dy in 0..=4 {
                let wall = dx.abs() == 3 || dz == 1 || dz == 9 || dy == 0 || dy == 4;
                let pos = (x + dx, lab + dy, z + dz);
                if wall {
                    b.set(pos, "stone_bricks");
                } else {
                    b.air(pos);
                }
            }
        }
    }
    b.air((x + 1, lab + 4, z + 1));
    b.air((x + 1, lab + 3, z + 1));
    b.set(
        (x + 1, lab + 1, z + 1),
        &format!("ladder[facing_direction={}]", D::S.facing()),
    );
    b.set(
        (x + 1, lab + 2, z + 1),
        &format!("ladder[facing_direction={}]", D::S.facing()),
    );
    b.set(
        (x + 1, lab + 3, z + 1),
        &format!("ladder[facing_direction={}]", D::S.facing()),
    );
    b.chest((x - 2, lab + 1, z + 3), D::E, Loot::Igloo);
    b.set((x - 2, lab + 1, z + 4), "brewing_stand");
    b.set((x - 2, lab + 1, z + 5), "cauldron");
    // Deux cellules au fond, fermées de barreaux
    for (cell, mob) in [(-1, "minecraft:villager"), (1, "minecraft:zombie_villager")] {
        let cx = x + cell;
        b.set((cx, lab + 1, z + 6), "iron_bars");
        b.set((cx, lab + 2, z + 6), "iron_bars");
        b.mobs.push(((cx, lab + 1, z + 7), mob));
    }
    b.set((x, lab + 1, z + 6), "stone_bricks");
    b.set((x, lab + 2, z + 6), "stone_bricks");
    b.set((x, lab + 1, z + 7), "stone_bricks");
    b.set((x, lab + 2, z + 7), "stone_bricks");
}

/// Portail en ruine : un cadre d'obsidienne incomplet (un peu d'obsidienne pleureuse), debout
/// ou couché, une tache de netherrack et de magma autour, de l'or et un coffre.
pub(super) fn ruined_portal(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    let lying = rng.below(4) == 0;
    let along_x = rng.below(2) == 0;
    for i in -1..=2 {
        for j in -1..=3 {
            let frame = i == -1 || i == 2 || j == -1 || j == 3;
            if !frame || rng.below(100) < 28 {
                continue;
            }
            let name = if rng.below(100) < 15 {
                "crying_obsidian"
            } else {
                "obsidian"
            };
            let pos = match (lying, along_x) {
                (false, true) => (x + i, y + j + 1, z),
                (false, false) => (x, y + j + 1, z + i),
                (true, true) => (x + i, y, z + j),
                (true, false) => (x + j, y, z + i),
            };
            b.set(pos, name);
        }
    }
    // La tache du Nether sur le sol
    for dx in -4i32..=5 {
        for dz in -4i32..=5 {
            if dx * dx + dz * dz > 20 || rng.below(3) == 0 {
                continue;
            }
            let (px, pz) = (x + dx, z + dz);
            let ground = b.top(px, pz);
            b.set(
                (px, ground, pz),
                if rng.below(6) == 0 {
                    "magma"
                } else {
                    "netherrack"
                },
            );
        }
    }
    let gold = b.top(x + 3, z - 2) + 1;
    b.set((x + 3, gold, z - 2), "gold_block");
    let gy = b.top(x - 2, z + 2) + 1;
    b.chest((x - 2, gy, z + 2), D::S, Loot::RuinedPortal);
    b.no_trees.push((x - 5, z - 5, x + 6, z + 6));
}

/// Fossile : un squelette d'os blanchis enfoui sous le désert ou le marais (parfois veiné de
/// charbon).
pub(super) fn fossil(b: &mut Builder, rng: &mut Rng, (x, y, z): (i32, i32, i32)) {
    for ((lx, ly, lz), name) in crate::world::nether::fossil(rng, y) {
        let name = if rng.below(10) == 0 { "coal_ore" } else { name };
        b.set((x - 8 + lx, ly, z - 8 + lz), name);
    }
}

/// Manoir des bois : deux étages de chêne noir sur un socle de pierre, des pièces en
/// enfilade derrière des portes, un toit en gradins, des coffres, des vindicateurs et deux
/// évocateurs.
pub(super) fn mansion(b: &mut Builder, rng: &mut Rng, (cx, y, cz): (i32, i32, i32)) {
    const HX: i32 = 18;
    const HZ: i32 = 14;
    for dx in -HX..=HX {
        for dz in -HZ..=HZ {
            b.foundation((cx + dx, y, cz + dz), "cobblestone");
            b.clear.push((cx + dx, cz + dz, y));
        }
    }
    b.no_trees
        .push((cx - HX - 2, cz - HZ - 2, cx + HX + 2, cz + HZ + 2));
    for floor in 0..2 {
        let fy = y + floor * 7;
        b.fill(
            (cx - HX, fy - 1, cz - HZ),
            (cx + HX, fy - 1, cz + HZ),
            if floor == 0 {
                "cobblestone"
            } else {
                "birch_planks"
            },
        );
        for dx in -HX..=HX {
            for dz in -HZ..=HZ {
                let outer = dx.abs() == HX || dz.abs() == HZ;
                // (cloisons : deux murs en travers, un en long ; des portes au milieu de chaque pièce)
                let inner = dx == -6 || dx == 6 || dz == 0;
                let door = (dz == 0 && (dx - 12).rem_euclid(12) == 0)
                    || ((dx == -6 || dx == 6) && (dz == -7 || dz == 7));
                for h in 0..6 {
                    let pos = (cx + dx, fy + h, cz + dz);
                    if outer {
                        let post =
                            (dx.abs() == HX && dz % 6 == 0) || (dz.abs() == HZ && dx % 6 == 0);
                        let window = !post && (2..=3).contains(&h) && (dx + dz).rem_euclid(3) == 0;
                        let entrance = floor == 0 && dz == HZ && dx.abs() <= 1 && h <= 2;
                        if entrance {
                            b.air(pos);
                        } else if post {
                            b.set(pos, "dark_oak_log");
                        } else if window {
                            let pane = if dx.abs() == HX {
                                "glass_pane[minecraft:connection_north=1,minecraft:connection_south=1]"
                            } else {
                                "glass_pane[minecraft:connection_east=1,minecraft:connection_west=1]"
                            };
                            b.set(pos, pane);
                        } else {
                            b.set(pos, "dark_oak_planks");
                        }
                    } else if inner && !(door && h <= 2) {
                        b.set(pos, "dark_oak_planks");
                    } else {
                        b.air(pos);
                    }
                }
            }
        }
        // Les six pièces de l'étage : un tapis, parfois un coffre, souvent un vindicateur
        for (rx, rz) in [(-12, -7), (0, -7), (12, -7), (-12, 7), (0, 7), (12, 7)] {
            let (px, pz) = (cx + rx, cz + rz);
            let carpet = ["red_carpet", "white_carpet", "gray_carpet"][rng.below(3) as usize];
            b.fill((px - 2, fy, pz - 2), (px + 2, fy, pz + 2), carpet);
            match rng.below(4) {
                0 => {
                    b.fill(
                        (px - 4, fy, pz - 6 * rz.signum()),
                        (px + 4, fy + 2, pz - 6 * rz.signum()),
                        "bookshelf",
                    );
                }
                1 => {
                    b.set((px + 3, fy, pz), "crafting_table");
                }
                _ => {}
            }
            if rng.below(3) == 0 {
                b.chest(
                    (px - 3, fy, pz + 5 * rz.signum()),
                    if rz > 0 { D::N } else { D::S },
                    Loot::WoodlandMansion,
                );
            }
            if rng.below(3) != 0 {
                b.mobs.push(((px, fy + 1, pz), "minecraft:vindicator"));
            }
        }
    }
    // L'escalier, dans la pièce du sud-est
    for k in 0..7 {
        b.set((cx + 9 + k, y + k, cz + 12), "dark_oak_planks");
        b.air((cx + 9 + k, y + 6, cz + 12));
        b.air((cx + 9 + k, y + 6, cz + 13));
    }
    // Le toit en gradins
    for (i, inset) in [0, 2, 4, 6].iter().enumerate() {
        b.fill(
            (cx - HX + inset, y + 13 + i as i32, cz - HZ + inset),
            (cx + HX - inset, y + 13 + i as i32, cz + HZ - inset),
            "dark_oak_planks",
        );
    }
    // Au moins deux coffres ; deux évocateurs à l'étage
    b.chest((cx - 16, y, cz - 12), D::S, Loot::WoodlandMansion);
    b.chest((cx + 16, y + 7, cz + 12), D::N, Loot::WoodlandMansion);
    b.mobs
        .push(((cx - 12, y + 8, cz - 7), "minecraft:evocation_illager"));
    b.mobs
        .push(((cx + 12, y + 8, cz + 7), "minecraft:evocation_illager"));
}

/// États de blocs employés par ces structures.
pub(super) fn block_specs() -> Vec<String> {
    let mut out: Vec<String> = [
        "prismarine",
        "prismarine_bricks",
        "dark_prismarine",
        "sea_lantern",
        "wet_sponge",
        "gold_block",
        "water",
        "spruce_planks",
        "oak_log",
        "oak_fence",
        "cauldron",
        "crafting_table",
        "red_mushroom",
        "sandstone",
        "sandstone_slab[minecraft:vertical_half=bottom]",
        "cobblestone",
        "mossy_cobblestone",
        "mob_spawner",
        "smooth_sandstone",
        "cut_sandstone",
        "chiseled_sandstone",
        "stone_bricks",
        "mossy_stone_bricks",
        "cracked_stone_bricks",
        "snow",
        "white_carpet",
        "red_carpet",
        "gray_carpet",
        "iron_bars",
        "brewing_stand",
        "obsidian",
        "crying_obsidian",
        "netherrack",
        "magma",
        "bone_block",
        "bone_block[pillar_axis=x]",
        "bone_block[pillar_axis=z]",
        "coal_ore",
        "dark_oak_planks",
        "dark_oak_log",
        "birch_planks",
        "bookshelf",
        "glass_pane[minecraft:connection_north=1,minecraft:connection_south=1]",
        "glass_pane[minecraft:connection_east=1,minecraft:connection_west=1]",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for w in SHIP_WOODS {
        out.push(format!("{}_planks", w));
        out.push(format!("{}_log", w));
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

    /// Le premier plan non vide de cette sorte autour de l'origine (grille, ou chunk par chunk).
    fn find(v: &Vanilla, p: &Palette, kind: Kind, rings: i32) -> Option<Plan> {
        let grid = GRID.iter().find(|g| g.0 == kind).copied();
        for r in 0..rings {
            for (dx, dz) in ring(r) {
                let (sx, sz) = match (grid, kind) {
                    (Some((_, spacing, separation, salt, _)), _) => {
                        grid_start(v.seed(), dx, dz, spacing, separation, salt)
                    }
                    (None, Kind::BuriedTreasure)
                        if !mix(v.seed(), dx as i64, dz as i64, 77_003).is_multiple_of(100) =>
                    {
                        continue
                    }
                    (None, Kind::DesertWell)
                        if !mix(v.seed(), dx as i64, dz as i64, 77_004).is_multiple_of(1000) =>
                    {
                        continue
                    }
                    (None, Kind::Dungeon)
                        if !mix(v.seed(), dx as i64, dz as i64, 77_005).is_multiple_of(8) =>
                    {
                        continue
                    }
                    (None, Kind::Fossil)
                        if !mix(v.seed(), dx as i64, dz as i64, 77_002).is_multiple_of(64) =>
                    {
                        continue
                    }
                    _ => (dx, dz),
                };
                if placed(v, kind, sx, sz).is_none() {
                    continue;
                }
                let plan = build(v, p, (kind, sx, sz));
                if !plan.is_empty() {
                    return Some(plan);
                }
            }
        }
        None
    }

    fn count(plan: &Plan, p: &Palette, name: &str) -> usize {
        let s = p.named[name];
        plan.blocks.values().flatten().filter(|b| b.3 == s).count()
    }

    fn chests(plan: &Plan) -> Vec<Loot> {
        plan.chests.values().flatten().map(|c| c.3).collect()
    }

    fn mobs(plan: &Plan) -> Vec<&'static str> {
        plan.mobs.values().flatten().map(|m| m.1).collect()
    }

    #[test]
    fn every_handmade_block_exists_in_the_game_data() {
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
    fn buried_treasure_always_holds_the_heart_of_the_sea() {
        for i in 0..20 {
            let items = loot(Loot::BuriedTreasure, 7, (i * 31, 60, -i * 17));
            assert_eq!(
                items.iter().filter(|it| it.1 == "heart_of_the_sea").count(),
                1
            );
            let mut slots: Vec<usize> = items.iter().map(|it| it.0).collect();
            slots.sort();
            slots.dedup();
            assert_eq!(slots.len(), items.len(), "un objet par case");
        }
    }

    #[test]
    fn handmade_structures_have_their_blocks_chests_and_dwellers() {
        let data = data();
        // (sans les plans officiels : les versions faites à la main)
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let monument = find(&v, &p, Kind::Monument, 40).expect("monument");
        assert_eq!(count(&monument, &p, "gold_block"), 8);
        assert!(
            count(&monument, &p, "prismarine_bricks") > 2000
                && count(&monument, &p, "sea_lantern") > 10
                && count(&monument, &p, "wet_sponge") > 3
        );
        assert_eq!(
            mobs(&monument)
                .iter()
                .filter(|m| **m == "minecraft:elder_guardian")
                .count(),
            3
        );
        assert!(
            monument.spawns().len() > 20
                && monument
                    .spawns()
                    .iter()
                    .all(|s| s.1 == "minecraft:guardian")
        );
        assert!(
            chests(&monument).is_empty(),
            "pas de coffre dans un monument"
        );
        let (mx, _, mz) = locate(&v, Target::Monument, 0, 0).expect("/locate monument");
        assert!(placed(&v, Kind::Monument, mx >> 4, mz >> 4).is_some());

        let hut = find(&v, &p, Kind::SwampHut, 40).expect("cabane");
        assert!(count(&hut, &p, "cauldron") == 1 && count(&hut, &p, "spruce_planks") > 60);
        assert!(
            mobs(&hut).contains(&"minecraft:witch") && mobs(&hut).contains(&"minecraft:cat#black")
        );
        assert!(hut.spawns().iter().all(|s| s.1 == "minecraft:witch"));

        let treasure = find(&v, &p, Kind::BuriedTreasure, 120).expect("trésor");
        assert_eq!(chests(&treasure), vec![Loot::BuriedTreasure]);

        let dungeon = find(&v, &p, Kind::Dungeon, 10).expect("donjon");
        assert_eq!(dungeon.spawners.values().flatten().count(), 1);
        assert!(
            !chests(&dungeon).is_empty() && chests(&dungeon).iter().all(|c| *c == Loot::Dungeon)
        );
        assert!(count(&dungeon, &p, "mossy_cobblestone") + count(&dungeon, &p, "cobblestone") > 60);

        let wreck = find(&v, &p, Kind::Shipwreck, 30).expect("épave");
        let mut loots = chests(&wreck);
        loots.sort_by_key(|l| l.name());
        assert_eq!(
            loots,
            vec![
                Loot::ShipwreckMap,
                Loot::ShipwreckSupply,
                Loot::ShipwreckTreasure
            ]
        );

        let ruin = find(&v, &p, Kind::OceanRuin, 30).expect("ruine");
        assert!(ruin.blocks.values().flatten().count() > 40);
        assert!(chests(&ruin).iter().all(|c| *c == Loot::OceanRuin));

        let igloo = find(&v, &p, Kind::Igloo, 40).expect("igloo");
        assert!(count(&igloo, &p, "snow") > 40 && count(&igloo, &p, "white_carpet") > 3);

        let portal = find(&v, &p, Kind::RuinedPortal, 30).expect("portail en ruine");
        assert!(
            count(&portal, &p, "obsidian") + count(&portal, &p, "crying_obsidian") >= 5
                && count(&portal, &p, "gold_block") == 1
        );
        assert_eq!(chests(&portal), vec![Loot::RuinedPortal]);

        let mansion = find(&v, &p, Kind::Mansion, 20).expect("manoir");
        assert!(
            chests(&mansion).len() >= 2
                && chests(&mansion).iter().all(|c| *c == Loot::WoodlandMansion)
        );
        assert_eq!(
            mobs(&mansion)
                .iter()
                .filter(|m| **m == "minecraft:evocation_illager")
                .count(),
            2
        );
        assert!(count(&mansion, &p, "dark_oak_planks") > 1000);
    }

    #[test]
    fn outposts_breed_pillagers() {
        let data = data();
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let outpost = find(&v, &p, Kind::PillagerOutpost, 40).expect("avant-poste");
        assert_eq!(outpost.spawns().len(), 12);
        assert!(outpost.spawns().iter().all(|s| s.1 == "minecraft:pillager"));
    }
}
