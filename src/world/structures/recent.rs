//! Structures récentes : avant-postes de pillards, ruines de piste, chambres des
//! épreuves, cités antiques.

use super::*;

// --- Structures récentes ----------------------------------------------------------------
//
// Avant-postes de pillards (1.14), cités antiques (1.19), ruines de piste (1.20) et chambres
// des épreuves (1.21). Comme les autres, reconstruites à la main d'après celles du jeu.

/// Biomes des avant-postes de pillards.
pub(super) fn outpost_biome(b: B) -> bool {
    matches!(
        b,
        B::Plains
            | B::SunflowerPlains
            | B::Desert
            | B::Savanna
            | B::SavannaPlateau
            | B::SnowyPlains
            | B::Taiga
            | B::SnowyTaiga
            | B::Grove
            | B::Meadow
            | B::CherryGrove
            | B::SnowySlopes
    )
}

/// Biomes des ruines de piste.
pub(super) fn trail_ruins_biome(b: B) -> bool {
    matches!(
        b,
        B::Taiga
            | B::SnowyTaiga
            | B::OldGrowthPineTaiga
            | B::OldGrowthSpruceTaiga
            | B::OldGrowthBirchForest
            | B::Jungle
    )
}

impl<'a> Builder<'a> {
    /// Remplit un pavé (bornes incluses).
    pub(super) fn fill(&mut self, a: (i32, i32, i32), c: (i32, i32, i32), name: &str) {
        for x in a.0.min(c.0)..=a.0.max(c.0) {
            for y in a.1.min(c.1)..=a.1.max(c.1) {
                for z in a.2.min(c.2)..=a.2.max(c.2) {
                    self.set((x, y, z), name);
                }
            }
        }
    }

    /// Vide un pavé (bornes incluses).
    pub(super) fn fill_air(&mut self, a: (i32, i32, i32), c: (i32, i32, i32)) {
        for x in a.0.min(c.0)..=a.0.max(c.0) {
            for y in a.1.min(c.1)..=a.1.max(c.1) {
                for z in a.2.min(c.2)..=a.2.max(c.2) {
                    self.air((x, y, z));
                }
            }
        }
    }

    /// Conteneur (coffre, tonneau) dont le butin est tiré au premier clic.
    pub(super) fn container(&mut self, pos: (i32, i32, i32), spec: &str, loot: Loot) {
        self.set(pos, spec);
        self.chests.push((pos, loot));
    }
}

/// Un élément au hasard dans une liste.
pub(super) fn pick<'s>(rng: &mut Rng, list: &[&'s str]) -> &'s str {
    list[rng.below(list.len() as u32) as usize]
}

// Avant-poste de pillards : tour de bouleau et de chêne noir sur socle de pierre, terrasse
// à balustrade sous un toit, coffre au sommet ; autour, une cage, des mannequins, du bois.
pub(super) fn pillager_outpost(b: &mut Builder, rng: &mut Rng, x0: i32, y0: i32, z0: i32) {
    for dx in -1..=7 {
        for dz in -1..=7 {
            b.foundation((x0 + dx, y0, z0 + dz), "cobblestone");
        }
    }
    b.fill_air((x0 - 2, y0 + 1, z0 - 2), (x0 + 8, y0 + 21, z0 + 8));
    b.fill((x0 - 1, y0, z0 - 1), (x0 + 7, y0, z0 + 7), "cobblestone");
    for y in y0 + 1..=y0 + 15 {
        for i in 0..=6 {
            for (x, z) in [
                (x0 + i, z0),
                (x0 + i, z0 + 6),
                (x0, z0 + i),
                (x0 + 6, z0 + i),
            ] {
                let corner = (x == x0 || x == x0 + 6) && (z == z0 || z == z0 + 6);
                b.set(
                    (x, y, z),
                    if corner {
                        "dark_oak_log"
                    } else if y <= y0 + 1 {
                        "cobblestone"
                    } else {
                        "birch_planks"
                    },
                );
            }
        }
    }
    // Fenêtres sur chaque face, à chaque étage, et la porte au sud
    for base in [y0 + 2, y0 + 7, y0 + 12] {
        for y in base..=base + 1 {
            for (x, z) in [(x0 + 3, z0 + 6), (x0, z0 + 3), (x0 + 6, z0 + 3)] {
                b.air((x, y, z));
            }
            if base != y0 + 2 {
                b.air((x0 + 3, y, z0));
            }
        }
    }
    b.air((x0 + 3, y0 + 1, z0));
    b.air((x0 + 3, y0 + 2, z0));
    // Planchers, avec la trémie de l'échelle
    for y in [y0 + 5, y0 + 10] {
        b.fill((x0 + 1, y, z0 + 1), (x0 + 5, y, z0 + 5), "dark_oak_planks");
        b.air((x0 + 1, y, z0 + 5));
    }
    for y in y0 + 1..=y0 + 15 {
        b.set(
            (x0 + 1, y, z0 + 5),
            &format!("ladder[facing_direction={}]", D::S.facing()),
        );
    }
    // Terrasse
    b.fill(
        (x0 - 1, y0 + 15, z0 - 1),
        (x0 + 7, y0 + 15, z0 + 7),
        "dark_oak_planks",
    );
    b.set(
        (x0 + 1, y0 + 15, z0 + 5),
        &format!("ladder[facing_direction={}]", D::S.facing()),
    );
    for i in -1..=7 {
        for (x, z) in [
            (x0 + i, z0 - 1),
            (x0 + i, z0 + 7),
            (x0 - 1, z0 + i),
            (x0 + 7, z0 + i),
        ] {
            let corner = (x == x0 - 1 || x == x0 + 7) && (z == z0 - 1 || z == z0 + 7);
            if corner {
                b.fill((x, y0 + 16, z), (x, y0 + 18, z), "dark_oak_log");
            } else {
                b.set((x, y0 + 16, z), "dark_oak_fence");
            }
        }
    }
    // Toit : rebord en dalles, centre en planches, sommet en dalles
    for dx in -1..=7 {
        for dz in -1..=7 {
            let rim = dx == -1 || dx == 7 || dz == -1 || dz == 7;
            b.set(
                (x0 + dx, y0 + 19, z0 + dz),
                if rim {
                    "dark_oak_slab[minecraft:vertical_half=bottom]"
                } else {
                    "dark_oak_planks"
                },
            );
        }
    }
    b.fill(
        (x0 + 1, y0 + 20, z0 + 1),
        (x0 + 5, y0 + 20, z0 + 5),
        "dark_oak_slab[minecraft:vertical_half=bottom]",
    );
    b.container(
        (x0 + 4, y0 + 16, z0 + 3),
        &format!("chest[minecraft:cardinal_direction={}]", D::S.name()),
        Loot::PillagerOutpost,
    );
    b.set((x0 + 5, y0 + 16, z0 + 1), "crafting_table");
    // Alentours : deux ou trois installations
    let features = 2 + rng.below(2) as i32;
    for k in 0..features {
        let angle =
            (k as f64 + rng.below(100) as f64 / 100.0) * std::f64::consts::TAU / features as f64;
        let d = 11.0 + rng.below(4) as f64;
        let (fx, fz) = (
            x0 + 3 + (angle.cos() * d) as i32,
            z0 + 3 + (angle.sin() * d) as i32,
        );
        let gy = b.top(fx, fz) + 1;
        match rng.below(4) {
            // Cage de chêne noir
            0 => {
                for dx in 0..5 {
                    for dz in 0..5 {
                        b.foundation((fx + dx, gy, fz + dz), "dirt");
                        b.set((fx + dx, gy - 1, fz + dz), "dark_oak_planks");
                        let edge = dx == 0 || dx == 4 || dz == 0 || dz == 4;
                        let corner = (dx == 0 || dx == 4) && (dz == 0 || dz == 4);
                        for y in gy..=gy + 2 {
                            if corner {
                                b.set((fx + dx, y, fz + dz), "dark_oak_log");
                            } else if edge {
                                b.set((fx + dx, y, fz + dz), "dark_oak_fence");
                            } else {
                                b.air((fx + dx, y, fz + dz));
                            }
                        }
                        b.set(
                            (fx + dx, gy + 3, fz + dz),
                            "dark_oak_slab[minecraft:vertical_half=bottom]",
                        );
                    }
                }
            }
            // Mannequins d'entraînement : piquet, botte de foin, citrouille
            1 => {
                for (dx, dz) in [(0, 0), (3, 1), (1, 3)] {
                    let (x, z) = (fx + dx, fz + dz);
                    let y = b.top(x, z) + 1;
                    b.set((x, y, z), "dark_oak_fence");
                    b.set((x, y + 1, z), "hay_block[pillar_axis=y]");
                    b.set(
                        (x, y + 2, z),
                        &format!(
                            "carved_pumpkin[minecraft:cardinal_direction={}]",
                            D::S.name()
                        ),
                    );
                }
            }
            // Tas de bûches
            2 => {
                for dz in 0..3 {
                    for dx in 0..4 {
                        let (x, z) = (fx + dx, fz + dz);
                        let y = b.top(x, z) + 1;
                        b.set((x, y, z), "dark_oak_log[pillar_axis=x]");
                        if dz == 1 && dx < 3 {
                            b.set((x, y + 1, z), "dark_oak_log[pillar_axis=x]");
                        }
                    }
                }
            }
            // Tente
            _ => {
                for dx in 0..5 {
                    let x = fx + dx;
                    let y = b.top(x, fz + 2) + 1;
                    for (dz, h) in [(0, 0), (1, 1), (2, 2), (3, 1), (4, 0)] {
                        b.set((x, y + h, fz + dz), "white_wool");
                        for yy in y..y + h {
                            if dx != 0 && dx != 4 {
                                b.air((x, yy, fz + dz));
                            }
                        }
                    }
                }
                let y = b.top(fx + 2, fz - 2) + 1;
                b.set((fx + 2, y, fz - 2), "campfire[extinguished=0]");
            }
        }
    }
}

// Ruines de piste : salles de briques de boue et de terre cuite enfouies sous le sol, reliées
// par des routes de terre cuite colorée, remplies de gravier où se cache du gravier suspect.
// Seul le haut d'une tour dépasse.
pub(super) fn trail_ruins(b: &mut Builder, rng: &mut Rng, cx: i32, cz: i32) {
    const FLOOR: [&str; 6] = [
        "mud_bricks",
        "hardened_clay",
        "brown_terracotta",
        "red_terracotta",
        "yellow_terracotta",
        "light_gray_terracotta",
    ];
    const WALL: [&str; 5] = [
        "mud_bricks",
        "mud_bricks",
        "packed_mud",
        "hardened_clay",
        "brown_terracotta",
    ];
    const ROAD: [&str; 5] = [
        "red_terracotta",
        "yellow_terracotta",
        "light_blue_terracotta",
        "cyan_terracotta",
        "purple_terracotta",
    ];
    let top = b.top(cx, cz);
    let floor = top - 9 - rng.below(3) as i32;
    // Salles : la première au centre, les autres en chaîne
    let mut rooms: Vec<(i32, i32, i32, i32)> = vec![(cx - 4, cz - 4, 9, 9)];
    let count = 3 + rng.below(3);
    for _ in 1..count {
        let (px, pz, pw, pd) = rooms[rng.below(rooms.len() as u32) as usize];
        let (w, d) = (5 + rng.below(5) as i32, 5 + rng.below(5) as i32);
        let gap = 4 + rng.below(5) as i32;
        let (x, z) = match rng.below(4) {
            0 => (px + pw + gap, pz + rng.below(pd as u32) as i32 - d / 2),
            1 => (px - gap - w, pz + rng.below(pd as u32) as i32 - d / 2),
            2 => (px + rng.below(pw as u32) as i32 - w / 2, pz + pd + gap),
            _ => (px + rng.below(pw as u32) as i32 - w / 2, pz - gap - d),
        };
        if rooms.iter().any(|(ox, oz, ow, od)| {
            x < ox + ow + 1 && x + w + 1 > *ox && z < oz + od + 1 && z + d + 1 > *oz
        }) {
            continue;
        }
        // Route depuis la salle d'origine : trois de large, en terre cuite colorée
        let colour = pick(rng, &ROAD);
        let (ax, az) = (px + pw / 2, pz + pd / 2);
        let (bx, bz) = (x + w / 2, z + d / 2);
        let steps = (bx - ax).abs().max((bz - az).abs()).max(1);
        for s in 0..=steps {
            let (rx, rz) = (ax + (bx - ax) * s / steps, az + (bz - az) * s / steps);
            for o in -1..=1 {
                let (qx, qz) = if (bx - ax).abs() > (bz - az).abs() {
                    (rx, rz + o)
                } else {
                    (rx + o, rz)
                };
                b.set(
                    (qx, floor, qz),
                    if rng.below(5) == 0 { "gravel" } else { colour },
                );
                for y in floor + 1..=floor + 3 {
                    b.set(
                        (qx, y, qz),
                        if rng.below(3) == 0 { "dirt" } else { "gravel" },
                    );
                }
            }
        }
        rooms.push((x, z, w, d));
    }
    let tower = rng.below(rooms.len() as u32) as usize;
    for (i, (x0, z0, w, d)) in rooms.iter().copied().enumerate() {
        let height = if i == tower {
            (top - floor + 2).max(6)
        } else {
            4 + rng.below(3) as i32
        };
        let wall = pick(rng, &WALL);
        for dx in 0..w {
            for dz in 0..d {
                let (x, z) = (x0 + dx, z0 + dz);
                b.set((x, floor, z), pick(rng, &FLOOR));
                let edge = dx == 0 || dx == w - 1 || dz == 0 || dz == d - 1;
                for y in floor + 1..=floor + height {
                    if edge {
                        // Murs usés : des briques manquent, plus souvent vers le haut
                        let broken = rng.below(100) < 4 + ((y - floor) * 3) as u32;
                        b.set(
                            (x, y, z),
                            if broken {
                                "gravel"
                            } else if rng.below(6) == 0 {
                                pick(rng, &FLOOR)
                            } else {
                                wall
                            },
                        );
                    } else if y <= floor + 2 && rng.below(100) < 7 {
                        b.set((x, y, z), "suspicious_gravel");
                    } else if y <= floor + 4 {
                        b.set((x, y, z), if rng.below(4) == 0 { "dirt" } else { "gravel" });
                    }
                }
            }
        }
        // Ouverture vers la route
        let (mx, mz) = (x0 + w / 2, z0 + d / 2);
        for (x, z) in [(mx, z0), (mx, z0 + d - 1), (x0, mz), (x0 + w - 1, mz)] {
            for y in floor + 1..=floor + 2 {
                b.set((x, y, z), "gravel");
            }
        }
    }
}

// Chambres des épreuves : sous terre, en tuf et en cuivre. Un hall central, des couloirs
// éclairés d'ampoules de cuivre, et au bout des salles : générateurs d'épreuves, coffres-forts
// (« vaults »), réserves.
pub(super) fn trial_chambers(b: &mut Builder, rng: &mut Rng, cx: i32, y0: i32, cz: i32) {
    // Hall central (17 × 17, 9 de haut)
    room_shell(b, (cx - 9, y0, cz - 9), (cx + 9, y0 + 10, cz + 9));
    for x in cx - 8..=cx + 8 {
        for z in cz - 8..=cz + 8 {
            let ring = (x - cx).abs().max((z - cz).abs());
            let name = match ring {
                0..=1 => "chiseled_tuff",
                3 | 6 => "waxed_cut_copper",
                _ => "polished_tuff",
            };
            b.set((x, y0, z), name);
        }
    }
    // Piliers et lumières
    for (sx, sz) in [(-5, -5), (5, -5), (-5, 5), (5, 5)] {
        for y in y0 + 1..=y0 + 9 {
            b.set(
                (cx + sx, y, cz + sz),
                if y % 3 == 0 {
                    "waxed_copper"
                } else {
                    "chiseled_tuff_bricks"
                },
            );
        }
    }
    for (lx, lz) in [
        (-3, -3),
        (3, -3),
        (-3, 3),
        (3, 3),
        (0, -6),
        (0, 6),
        (-6, 0),
        (6, 0),
    ] {
        b.set((cx + lx, y0 + 10, cz + lz), "waxed_copper_bulb[lit=1]");
    }
    b.set((cx, y0 + 1, cz), "chiseled_tuff_bricks");
    b.set((cx, y0 + 2, cz), "trial_spawner");
    for (px, pz) in [(-7, -7), (7, -7), (-7, 7), (7, 7)] {
        b.set((cx + px, y0 + 1, cz + pz), "decorated_pot");
    }
    // Quatre couloirs ; au bout, une salle de chaque sorte (l'ordre change)
    let mut kinds = [0u8, 1, 2, 3];
    for i in (1..4).rev() {
        let j = rng.below(i as u32 + 1) as usize;
        kinds.swap(i, j);
    }
    for (side, kind) in [D::N, D::E, D::S, D::W].into_iter().zip(kinds) {
        let (dx, dz) = side.step();
        let len = 12 + rng.below(10) as i32;
        let (px, pz) = (-dz, dx);
        // Couloir : 3 de large, 4 de haut à l'intérieur
        for s in 9..9 + len {
            let (x, z) = (cx + dx * s, cz + dz * s);
            for o in -2..=2 {
                let (qx, qz) = (x + px * o, z + pz * o);
                for y in y0..=y0 + 5 {
                    let wall = o.abs() == 2 || y == y0 || y == y0 + 5;
                    if !wall {
                        b.air((qx, y, qz));
                        continue;
                    }
                    let name = if y == y0 {
                        if o == 0 && s % 4 == 0 {
                            "waxed_cut_copper"
                        } else {
                            "polished_tuff"
                        }
                    } else if y == y0 + 5 {
                        if o == 0 && s % 3 == 0 {
                            "waxed_copper_grate"
                        } else {
                            "tuff_bricks"
                        }
                    } else if y == y0 + 1 {
                        "waxed_cut_copper"
                    } else {
                        "tuff_bricks"
                    };
                    b.set((qx, y, qz), name);
                }
            }
            if s % 6 == 0 {
                b.set((x + px * 2, y0 + 3, z + pz * 2), "waxed_copper_bulb[lit=1]");
                b.set((x - px * 2, y0 + 3, z - pz * 2), "waxed_copper_bulb[lit=1]");
            }
        }
        // Ouverture dans le mur du hall
        for o in -1..=1 {
            for y in y0 + 1..=y0 + 4 {
                b.air((cx + dx * 9 + px * o, y, cz + dz * 9 + pz * o));
            }
        }
        // Un coffre dans le couloir, parfois
        if rng.below(2) == 0 {
            let s = 9 + 2 + rng.below((len - 4) as u32) as i32;
            b.container(
                (cx + dx * s + px, y0 + 1, cz + dz * s + pz),
                &format!(
                    "chest[minecraft:cardinal_direction={}]",
                    side.turn(2).name()
                ),
                Loot::TrialCorridor,
            );
        }
        // La salle (13 × 13, 8 de haut)
        let (rx, rz) = (cx + dx * (9 + len + 6), cz + dz * (9 + len + 6));
        room_shell(b, (rx - 7, y0, rz - 7), (rx + 7, y0 + 9, rz + 7));
        for o in -1..=1 {
            for y in y0 + 1..=y0 + 4 {
                b.air((rx - dx * 7 + px * o, y, rz - dz * 7 + pz * o));
            }
        }
        for (lx, lz) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
            b.set((rx + lx, y0 + 9, rz + lz), "waxed_copper_bulb[lit=1]");
        }
        let facing = side.turn(2);
        match kind {
            // Salle des générateurs
            0 => {
                for o in [-3, 3] {
                    let (x, z) = (rx + px * o, rz + pz * o);
                    b.set((x, y0 + 1, z), "chiseled_tuff");
                    b.set((x, y0 + 2, z), "trial_spawner");
                }
                for (ox, oz) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
                    b.set((rx + ox, y0 + 1, rz + oz), "decorated_pot");
                }
                b.container(
                    (rx + dx * 5, y0 + 1, rz + dz * 5),
                    &format!("chest[minecraft:cardinal_direction={}]", facing.name()),
                    Loot::TrialCorridor,
                );
            }
            // Salle des coffres-forts : estrade et deux « vaults » tournés vers l'entrée
            1 => {
                let (bx, bz) = (rx + dx * 4, rz + dz * 4);
                for o in -3..=3 {
                    for k in -1..=2 {
                        b.set(
                            (bx + px * o + dx * k, y0 + 1, bz + pz * o + dz * k),
                            "polished_tuff",
                        );
                    }
                }
                for o in [-2, 2] {
                    b.set(
                        (bx + px * o, y0 + 2, bz + pz * o),
                        &format!("vault[minecraft:cardinal_direction={}]", facing.name()),
                    );
                }
                b.set((bx, y0 + 2, bz), "chiseled_copper");
                for (ox, oz) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
                    b.set((rx + ox, y0 + 1, rz + oz), "decorated_pot");
                }
            }
            // Réserve : tonneaux, coffres, foin
            2 => {
                for o in -5..=5 {
                    let (x, z) = (rx + dx * 6 + px * o, rz + dz * 6 + pz * o);
                    if o % 2 == 0 {
                        b.container(
                            (x, y0 + 1, z),
                            "barrel[facing_direction=1]",
                            Loot::TrialSupply,
                        );
                    } else {
                        b.set((x, y0 + 1, z), "hay_block[pillar_axis=y]");
                    }
                }
                for o in [-5, 5] {
                    b.container(
                        (rx + px * o * 6 / 5 + dx, y0 + 1, rz + pz * o * 6 / 5 + dz),
                        &format!("chest[minecraft:cardinal_direction={}]", facing.name()),
                        Loot::TrialSupply,
                    );
                }
                b.set((rx - px * 6, y0 + 1, rz - pz * 6), "crafting_table");
                b.set((rx, y0 + 1, rz), "decorated_pot");
            }
            // Salle de combat à deux niveaux : balcon et générateur au centre
            _ => {
                for o in -6..=6 {
                    for k in 4..=6 {
                        b.set(
                            (rx + px * o + dx * k, y0 + 4, rz + pz * o + dz * k),
                            "tuff_bricks",
                        );
                    }
                    b.set(
                        (rx + px * o + dx * 4, y0 + 5, rz + pz * o + dz * 4),
                        "waxed_copper_grate",
                    );
                }
                for k in 1..=3 {
                    b.set(
                        (rx + px * 6 + dx * k, y0 + k, rz + pz * 6 + dz * k),
                        "tuff_bricks",
                    );
                }
                b.set((rx, y0 + 1, rz), "chiseled_tuff_bricks");
                b.set((rx, y0 + 2, rz), "trial_spawner");
                b.container(
                    (rx + dx * 6, y0 + 5, rz + dz * 6),
                    &format!("chest[minecraft:cardinal_direction={}]", facing.name()),
                    Loot::TrialSupply,
                );
            }
        }
    }
}

/// Salle de tuf : murs, sol et plafond, intérieur vidé.
pub(super) fn room_shell(b: &mut Builder, a: (i32, i32, i32), c: (i32, i32, i32)) {
    for x in a.0..=c.0 {
        for z in a.2..=c.2 {
            for y in a.1..=c.1 {
                let edge = x == a.0 || x == c.0 || z == a.2 || z == c.2;
                if y == a.1 {
                    b.set((x, y, z), "polished_tuff");
                } else if y == c.1 {
                    b.set((x, y, z), "tuff_bricks");
                } else if edge {
                    let name = if y == a.1 + 1 {
                        "waxed_cut_copper"
                    } else if (x + z + y) % 7 == 0 {
                        "chiseled_tuff_bricks"
                    } else {
                        "tuff_bricks"
                    };
                    b.set((x, y, z), name);
                } else {
                    b.air((x, y, z));
                }
            }
        }
    }
}

// Cité antique : une grande caverne au fond du deep dark (y = -51), sol de tuiles d'ardoise
// des abîmes, le grand cadre de deepslate renforcé, des maisons, des colonnes à lanternes
// d'âmes, et du sculk partout (capteurs, hurleurs).
pub(super) fn ancient_city(b: &mut Builder, rng: &mut Rng, cx: i32, cz: i32) {
    let fy = -51;
    let (hw, hd) = (40, 32);
    // Caverne en dôme
    for dx in -hw..=hw {
        for dz in -hd..=hd {
            let r = (dx as f64 / hw as f64).powi(2) + (dz as f64 / hd as f64).powi(2);
            if r > 1.0 {
                continue;
            }
            let h = (8.0 + 14.0 * (1.0 - r).sqrt()) as i32;
            let (x, z) = (cx + dx, cz + dz);
            let floor = match rng.below(10) {
                0 => "cracked_deepslate_tiles",
                1 | 2 => "polished_deepslate",
                _ => "deepslate_tiles",
            };
            b.set((x, fy, z), floor);
            b.set((x, fy - 1, z), "cobbled_deepslate");
            for y in fy + 1..=fy + h {
                b.air((x, y, z));
            }
        }
    }
    // Le grand cadre, au nord
    let (px, pz) = (cx, cz - 20);
    b.fill(
        (px - 15, fy + 1, pz - 4),
        (px + 15, fy + 2, pz + 4),
        "deepslate_bricks",
    );
    for x in px - 15..=px + 15 {
        b.set(
            (x, fy + 2, pz + 5),
            &format!(
                "deepslate_brick_stairs[weirdo_direction={},upside_down_bit=0]",
                D::N.stairs()
            ),
        );
    }
    for x in px - 9..=px + 9 {
        for y in fy + 3..=fy + 15 {
            let edge = x == px - 9 || x == px + 9 || y == fy + 3 || y == fy + 15;
            if edge {
                b.set((x, y, pz), "reinforced_deepslate");
            }
        }
    }
    for side in [-1, 1] {
        let tx = px + side * 12;
        b.fill(
            (tx - 1, fy + 3, pz - 2),
            (tx + 1, fy + 17, pz + 2),
            "deepslate_bricks",
        );
        b.fill(
            (tx - 1, fy + 18, pz - 2),
            (tx + 1, fy + 18, pz + 2),
            "chiseled_deepslate",
        );
        b.set((tx, fy + 19, pz), "soul_lantern[hanging=0]");
        for y in (fy + 5..=fy + 15).step_by(5) {
            b.set((tx, y, pz + 3), "soul_lantern[hanging=0]");
        }
    }
    // Grande allée vers le sud, bordée de colonnes
    for z in pz + 6..=cz + hd - 4 {
        for dx in -2..=2 {
            b.set(
                (cx + dx, fy, z),
                if dx.abs() == 2 {
                    "polished_deepslate"
                } else {
                    "deepslate_bricks"
                },
            );
        }
        if (z - pz) % 7 == 0 {
            for side in [-4, 4] {
                for y in fy + 1..=fy + 4 {
                    b.set((cx + side, y, z), "deepslate_brick_wall[wall_post_bit=1]");
                }
                b.set((cx + side, fy + 5, z), "soul_lantern[hanging=0]");
            }
        }
    }
    // Maisons, de part et d'autre de l'allée
    let mut taken: Vec<(i32, i32, i32, i32)> =
        vec![(px - 16, pz - 5, 33, 11), (cx - 5, pz + 6, 11, hd + 30)];
    for _ in 0..40 {
        if taken.len() >= 16 {
            break;
        }
        let (w, d) = (5 + rng.below(5) as i32, 5 + rng.below(5) as i32);
        let x0 = cx - hw + 3 + rng.below((2 * hw - 6 - w) as u32) as i32;
        let z0 = cz - hd + 3 + rng.below((2 * hd - 6 - d) as u32) as i32;
        // Dans la caverne, et à l'écart des autres
        let inside = |x: i32, z: i32| {
            ((x - cx) as f64 / hw as f64).powi(2) + ((z - cz) as f64 / hd as f64).powi(2) < 0.8
        };
        if !(inside(x0, z0) && inside(x0 + w, z0) && inside(x0, z0 + d) && inside(x0 + w, z0 + d)) {
            continue;
        }
        if taken.iter().any(|(ox, oz, ow, od)| {
            x0 < ox + ow + 2 && x0 + w + 2 > *ox && z0 < oz + od + 2 && z0 + d + 2 > *oz
        }) {
            continue;
        }
        taken.push((x0, z0, w, d));
        city_house(b, rng, x0, fy, z0, w, d, cz);
    }
    // Sculk : des plaques sur le sol, avec capteurs et hurleurs
    for _ in 0..34 {
        let (sx, sz) = (
            cx - hw + rng.below((2 * hw) as u32) as i32,
            cz - hd + rng.below((2 * hd) as u32) as i32,
        );
        let radius = 2 + rng.below(4) as i32;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx * dx + dz * dz > radius * radius || rng.below(4) == 0 {
                    continue;
                }
                let (x, z) = (sx + dx, sz + dz);
                let r =
                    ((x - cx) as f64 / hw as f64).powi(2) + ((z - cz) as f64 / hd as f64).powi(2);
                if r > 0.95
                    || taken
                        .iter()
                        .any(|(ox, oz, ow, od)| x >= *ox && x < ox + ow && z >= *oz && z < oz + od)
                {
                    continue;
                }
                b.set((x, fy, z), "sculk");
                match rng.below(60) {
                    0..=2 => b.set((x, fy + 1, z), "sculk_sensor"),
                    3 => b.set((x, fy + 1, z), "sculk_shrieker[can_summon=1]"),
                    _ => {}
                }
            }
        }
    }
    b.set((cx + 7, fy + 1, cz + 5), "sculk_catalyst");
    b.set((cx - 7, fy + 1, cz - 3), "sculk_catalyst");
}

/// Maison de la cité antique : murs de briques d'ardoise (parfois fissurées), toit de dalles,
/// laine grise au sol, bougies, lanterne d'âme, et souvent un coffre.
#[allow(clippy::too_many_arguments)]
pub(super) fn city_house(
    b: &mut Builder,
    rng: &mut Rng,
    x0: i32,
    fy: i32,
    z0: i32,
    w: i32,
    d: i32,
    cz: i32,
) {
    let h = 4 + rng.below(3) as i32;
    for dx in 0..w {
        for dz in 0..d {
            let (x, z) = (x0 + dx, z0 + dz);
            let edge = dx == 0 || dx == w - 1 || dz == 0 || dz == d - 1;
            b.set(
                (x, fy, z),
                if edge {
                    "deepslate_bricks"
                } else if rng.below(3) == 0 {
                    "light_blue_wool"
                } else {
                    "gray_wool"
                },
            );
            for y in fy + 1..=fy + h {
                if edge {
                    b.set(
                        (x, y, z),
                        if rng.below(7) == 0 {
                            "cracked_deepslate_bricks"
                        } else {
                            "deepslate_bricks"
                        },
                    );
                } else {
                    b.air((x, y, z));
                }
            }
            b.set(
                (x, fy + h + 1, z),
                if edge {
                    "deepslate_tile_slab[minecraft:vertical_half=bottom]"
                } else {
                    "deepslate_tiles"
                },
            );
        }
    }
    // Porte du côté de l'allée centrale, fenêtres
    let door_z = if z0 + d / 2 < cz { z0 + d - 1 } else { z0 };
    for y in fy + 1..=fy + 2 {
        b.air((x0 + w / 2, y, door_z));
    }
    for (x, z) in [(x0, z0 + d / 2), (x0 + w - 1, z0 + d / 2)] {
        b.air((x, fy + 2, z));
    }
    // Intérieur
    for _ in 0..3 {
        let (x, z) = (
            x0 + 1 + rng.below((w - 2) as u32) as i32,
            z0 + 1 + rng.below((d - 2) as u32) as i32,
        );
        b.set(
            (x, fy + 1, z),
            &format!("candle[candles={},lit=0]", rng.below(4)),
        );
    }
    b.set((x0 + 1, fy + h, z0 + 1), "soul_lantern[hanging=1]");
    if rng.below(3) != 0 {
        let front = if door_z == z0 { D::N } else { D::S };
        let z = if door_z == z0 { z0 + d - 2 } else { z0 + 1 };
        b.container(
            (x0 + w - 2, fy + 1, z),
            &format!("chest[minecraft:cardinal_direction={}]", front.name()),
            Loot::AncientCity,
        );
    }
    if rng.below(2) == 0 {
        b.set((x0 + 1, fy + 1, z0 + d - 2), "sculk_shrieker[can_summon=1]");
    }
}
