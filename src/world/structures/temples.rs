//! Temples : pyramide du désert et temple de la jungle.

use super::*;

// --- Temples ----------------------------------------------------------------------------

/// Pyramide du désert (21×21), comme dans le jeu : salle centrale au sol de terre cuite,
/// deux tours en façade, sous le centre une chambre secrète à quatre coffres piégée de TNT
/// sous une plaque de pression, et (depuis la 1.20) une pièce enfouie de sable suspect.
pub(super) fn desert_pyramid(b: &mut Builder, x0: i32, z0: i32) {
    let y0 = b.top(x0 + 10, z0 + 10);
    let f = Frame {
        x: x0,
        y: y0,
        z: z0,
        rot: 0,
    };
    for lx in 0..21 {
        for lz in 0..21 {
            b.foundation(f.at(lx, 0, lz), "sandstone");
            for ly in 1..=16 {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    // Gradins pleins
    for k in 0..=10 {
        for lx in k..=20 - k {
            for lz in k..=20 - k {
                b.set(
                    f.at(lx, k, lz),
                    if k == 10 {
                        "chiseled_sandstone"
                    } else {
                        "sandstone"
                    },
                );
            }
        }
    }
    // Salle centrale et couloir d'entrée (façade au sud)
    for lx in 5..=15 {
        for lz in 5..=15 {
            for ly in 1..=4 {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    for lz in 15..=20 {
        for lx in 9..=11 {
            for ly in 1..=3 {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    for lz in 5..=15 {
        for lx in 5..=15 {
            b.set(f.at(lx, 0, lz), "sandstone");
        }
    }
    // Motif de terre cuite au centre
    {
        let (dx, dz) = (0, 0);
        b.set(f.at(10 + dx, 0, 10 + dz), "blue_terracotta");
    }
    for (dx, dz) in [
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
        (0, -2),
        (0, 2),
        (-2, 0),
        (2, 0),
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
    ] {
        b.set(f.at(10 + dx, 0, 10 + dz), "orange_terracotta");
    }
    // Tours en façade
    for tx in [0, 16] {
        for lx in tx..tx + 5 {
            for lz in 16..21 {
                let edge = lx == tx || lx == tx + 4 || lz == 16 || lz == 20;
                for ly in 1..=9 {
                    let name = if ly == 9 {
                        "cut_sandstone"
                    } else if ly == 7 && edge {
                        "orange_terracotta"
                    } else if edge {
                        "sandstone"
                    } else {
                        ""
                    };
                    if !name.is_empty() {
                        b.set(f.at(lx, ly, lz), name);
                    } else {
                        b.air(f.at(lx, ly, lz));
                    }
                }
            }
        }
        b.set(f.at(tx + 2, 10, 18), "chiseled_sandstone");
    }
    // Décor de la façade
    for lx in [8, 12] {
        for ly in 1..=4 {
            b.set(f.at(lx, ly, 20 - (ly.min(3))), "cut_sandstone");
        }
    }
    b.set(f.at(10, 4, 18), "orange_terracotta");
    // Chambre secrète sous le centre
    for lx in 7..=13 {
        for lz in 7..=13 {
            for ly in -15..=-9 {
                b.set(f.at(lx, ly, lz), "sandstone");
            }
        }
    }
    for lx in 8..=12 {
        for lz in 8..=12 {
            for ly in -13..=-10 {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    for lx in 9..=11 {
        for lz in 9..=11 {
            b.set(f.at(lx, -14, lz), "tnt");
        }
    }
    b.set(f.at(10, -13, 10), "stone_pressure_plate");
    b.chest(f.at(10, -13, 8), D::S, Loot::DesertPyramid);
    b.chest(f.at(10, -13, 12), D::N, Loot::DesertPyramid);
    b.chest(f.at(8, -13, 10), D::E, Loot::DesertPyramid);
    b.chest(f.at(12, -13, 10), D::W, Loot::DesertPyramid);
    // Archéologie (1.20) : sous le sol de la salle, une pièce enfouie remplie de sable où se
    // cachent quelques blocs de sable suspect
    for lx in 4..=16 {
        for lz in 2..=6 {
            for ly in -5..=-2 {
                let edge = lx == 4 || lx == 16 || lz == 2 || lz == 6 || ly == -5 || ly == -2;
                b.set(
                    f.at(lx, ly, lz),
                    if edge { "cut_sandstone" } else { "sand" },
                );
            }
        }
    }
    let mut placed = 0;
    let mut k = (x0 as i64 * 31 + z0 as i64 * 17).rem_euclid(9973) as i32;
    while placed < 4 {
        k = (k * 1103 + 12345) % 9973;
        let (lx, lz, ly) = (5 + k % 11, 3 + (k / 11) % 3, -4 + (k / 33) % 2);
        b.set(f.at(lx, ly, lz), "suspicious_sand");
        placed += 1;
    }
    // Puits d'accès sous la terre cuite bleue, comme les joueurs le creusent
    for ly in -12..=-1 {
        b.set(f.at(10, ly, 10), "sandstone");
    }
    for lx in [8, 12] {
        for lz in [8, 12] {
            b.set(f.at(lx, -13, lz), "orange_terracotta");
        }
    }
}

/// Temple de la jungle (12×15) : pierre et pierre moussue, deux étages, toit en gradins,
/// lianes, un coffre à chaque étage et un piège à flèches.
pub(super) fn jungle_temple(b: &mut Builder, rng: &mut Rng, x0: i32, z0: i32) {
    let y0 = b.top(x0 + 6, z0 + 7);
    let f = Frame {
        x: x0,
        y: y0,
        z: z0,
        rot: 0,
    };
    let stone = |rng: &mut Rng| {
        if rng.below(3) == 0 {
            "mossy_cobblestone"
        } else {
            "cobblestone"
        }
    };
    for lx in 0..12 {
        for lz in 0..15 {
            b.foundation(f.at(lx, 0, lz), "cobblestone");
            for ly in 1..=14 {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    for lx in 0..12 {
        for lz in 0..15 {
            let edge = lx == 0 || lx == 11 || lz == 0 || lz == 14;
            b.set(f.at(lx, 0, lz), stone(rng));
            b.set(f.at(lx, 5, lz), stone(rng));
            b.set(f.at(lx, 9, lz), stone(rng));
            if edge {
                for ly in 1..=8 {
                    if ly != 5 {
                        b.set(f.at(lx, ly, lz), stone(rng));
                    }
                }
            }
        }
    }
    // Gradins du toit
    for (inset, ly) in [(2, 10), (4, 11)] {
        for lx in inset..12 - inset {
            for lz in inset..15 - inset {
                b.set(f.at(lx, ly, lz), stone(rng));
            }
        }
    }
    b.set(f.at(5, 12, 7), "chiseled_stone_bricks");
    b.set(f.at(6, 12, 7), "chiseled_stone_bricks");
    // Entrée (sud), fenêtres
    for lx in 5..=6 {
        for ly in 1..=3 {
            b.air(f.at(lx, ly, 14));
        }
        b.set(
            f.at(lx, 0, 15),
            &format!(
                "stone_stairs[weirdo_direction={},upside_down_bit=0]",
                D::N.stairs()
            ),
        );
    }
    for (lx, lz) in [(0, 4), (0, 10), (11, 4), (11, 10)] {
        b.air(f.at(lx, 7, lz));
    }
    // Échelle vers l'étage, trou dans le plancher
    for ly in 1..=5 {
        b.set(
            f.at(1, ly, 7),
            &format!("ladder[facing_direction={}]", D::E.facing()),
        );
    }
    // Coffres
    b.chest(f.at(9, 6, 2), D::S, Loot::JungleTemple);
    b.chest(f.at(10, 1, 2), D::W, Loot::JungleTemple);
    b.set(f.at(8, 1, 1), "lever[lever_direction=north]");
    b.set(f.at(7, 1, 1), "lever[lever_direction=north]");
    b.set(f.at(6, 1, 1), "lever[lever_direction=north]");
    // Piège : distributeur face au couloir, fil tendu
    b.set(
        f.at(10, 1, 7),
        &format!("dispenser[facing_direction={}]", D::W.facing()),
    );
    b.set(f.at(1, 1, 9), "tripwire_hook[direction=0]");
    // Lianes sur les murs extérieurs
    for _ in 0..40 {
        let side = rng.below(4);
        let ly = 1 + rng.below(9) as i32;
        let (pos, bits) = match side {
            0 => (f.at(rng.below(12) as i32, ly, -1), 1), // devant le mur nord, accrochée au sud
            1 => (f.at(rng.below(12) as i32, ly, 15), 4), // devant le mur sud, accrochée au nord
            2 => (f.at(-1, ly, rng.below(15) as i32), 8), // à l'ouest, accrochée à l'est
            _ => (f.at(12, ly, rng.below(15) as i32), 2), // à l'est, accrochée à l'ouest
        };
        let top = b.top(pos.0, pos.2);
        if pos.1 > top {
            b.set(pos, &format!("vine[vine_direction_bits={}]", bits));
        }
    }
}
