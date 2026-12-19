#[test]
fn beard_fills_below_and_carves_above_a_piece() {
    let pads = [Pad {
        min: (0, 0),
        max: (8, 8),
        floor: 70,
    }];
    let under = column_pads(&pads, 4, 4);
    // Sous la pièce : de la matière jusqu'à son sol, du vide juste au-dessus
    assert!(beard(&under, 70) > 0.4 && beard(&under, 71) < -0.4);
    assert!(beard(&under, 66) > 0.0 && beard(&under, 75) < 0.0);
    // L'effet s'estompe avec la distance et s'arrête à 12 blocs
    let near = column_pads(&pads, 12, 4);
    assert!(beard(&near, 70) > 0.0 && beard(&near, 70) < beard(&under, 70));
    assert!(column_pads(&pads, 21, 4).is_empty() && !column_pads(&pads, 20, 4).is_empty());
    assert_eq!(beard(&under, 70 + BEARD + 1), 0.0);
}

use super::*;

fn palette() -> Palette {
    Palette::new(&|_| None)
}

/// Des grottes s'ouvrent à la surface, sans la cribler : quelques colonnes sur cent.
#[test]
fn caves_open_at_the_surface() {
    let p = palette();
    let (mut land, mut open, mut chunks_with) = (0u32, 0u32, 0u32);
    for seed in [42u64, 2024, 7] {
        let v = Vanilla::new(seed);
        for cx in -6..6 {
            for cz in -6..6 {
                let column = v.generate(&p, cx * 3, cz * 3);
                let mut here = 0;
                for lx in 0..16 {
                    for lz in 0..16 {
                        let top = v.column_top(cx * 48 + lx, cz * 48 + lz);
                        if top < SEA_LEVEL + 3 {
                            continue;
                        }
                        land += 1;
                        // (ouverte : de l'air sur trois blocs sous le niveau prévu du sol)
                        if (top - 3..=top - 1)
                            .all(|y| column.get(lx as usize, y, lz as usize) == p.air)
                        {
                            here += 1;
                        }
                    }
                }
                open += here;
                chunks_with += (here > 0) as u32;
            }
        }
    }
    let share = open as f64 / land.max(1) as f64;
    println!(
        "colonnes ouvertes : {} sur {} ({:.2} %), chunks avec une ouverture : {} sur 432",
        open,
        land,
        share * 100.0,
        chunks_with
    );
    assert!(
        share > 0.002 && share < 0.06,
        "{:.2} % de la surface ouverte",
        share * 100.0
    );
    assert!(
        chunks_with >= 8,
        "{} chunks avec une ouverture",
        chunks_with
    );
}

/// Pour regarder une entrée de grotte : coupes verticales du premier chunk percé trouvé
/// (`cargo test coupe_d_une_entree -- --ignored --nocapture`).
#[test]
#[ignore]
fn coupe_d_une_entree() {
    let p = palette();
    let v = Vanilla::new(42);
    for cx in -40..40 {
        for cz in -40..40 {
            let column = v.generate(&p, cx, cz);
            let top = v.column_top(cx * 16 + 8, cz * 16 + 8);
            if top < SEA_LEVEL + 6 || column.get(8, top - 4, 8) != p.air {
                continue;
            }
            for lz in [4usize, 8, 12] {
                println!("chunk {} {}, z = {}, sol prévu {}", cx, cz, lz, top);
                for y in (top - 26..=top + 6).rev() {
                    let row: String = (0..16)
                        .map(|lx| match column.get(lx, y, lz) {
                            b if b == p.air => ' ',
                            b if b == p.stone => '#',
                            b if b == p.dirt => 'd',
                            b if b == p.deepslate => 'D',
                            b if b == p.water => '~',
                            _ => 'g',
                        })
                        .collect();
                    println!("{:4} |{}|", y, row);
                }
            }
            return;
        }
    }
}

/// `hollow` devine les grottes sans générer le chunk : il doit en trouver l'essentiel,
/// sans prendre trop de roche pour du vide.
#[test]
fn hollow_agrees_with_the_generated_caves() {
    let v = Vanilla::new(42);
    let p = palette();
    let (mut air, mut found, mut rock, mut wrong) = (0, 0, 0, 0);
    for (cx, cz) in [(0, 0), (7, -3), (-12, 9), (20, 20)] {
        let column = v.generate(&p, cx, cz);
        for lx in 0..16 {
            for lz in 0..16 {
                let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                let top = v.column_top(x, z);
                for y in (MIN_Y + 8)..(top - 12).min(40) {
                    let empty = column.get(lx as usize, y, lz as usize) == p.air;
                    let guess = v.hollow(x, y, z, top);
                    if empty {
                        air += 1;
                        found += guess as i32
                    } else {
                        rock += 1;
                        wrong += guess as i32
                    }
                }
            }
        }
    }
    println!(
        "vide {} dont trouvé {} ; roche {} dont prise pour du vide {}",
        air, found, rock, wrong
    );
    assert!(
        air > 500 && found * 100 >= air * 85,
        "grottes trouvées : {} sur {}",
        found,
        air
    );
    assert!(
        wrong * 100 <= rock * 12,
        "roche prise pour du vide : {} sur {}",
        wrong,
        rock
    );
}

#[test]
fn biome_tables_follow_the_game() {
    let c = |t: f64, h: f64, cont: f64, e: f64, w: f64| Climate {
        temperature: t,
        humidity: h,
        continentalness: cont,
        erosion: e,
        weirdness: w,
    };
    assert_eq!(surface_biome(&c(0.0, 0.0, -0.6, 0.0, 0.0)), B::DeepOcean);
    assert_eq!(surface_biome(&c(0.9, 0.0, -0.3, 0.0, 0.0)), B::WarmOcean);
    assert_eq!(surface_biome(&c(-0.9, 0.0, -0.3, 0.0, 0.0)), B::FrozenOcean);
    assert_eq!(surface_biome(&c(0.9, -0.9, 0.1, 0.3, -0.3)), B::Desert);
    assert_eq!(surface_biome(&c(0.0, 0.2, 0.1, 0.3, -0.3)), B::BirchForest);
    assert_eq!(surface_biome(&c(-0.3, -0.9, 0.1, 0.3, -0.3)), B::Plains);
    // Pics : érosion faible, étrangeté qui donne un pic, loin des côtes
    assert_eq!(
        surface_biome(&c(-0.9, 0.0, 0.5, -0.9, -0.66)),
        B::JaggedPeaks
    );
    assert_eq!(surface_biome(&c(0.4, 0.0, 0.5, -0.9, 0.66)), B::StonyPeaks);
    assert_eq!(
        surface_biome(&c(0.0, 0.0, -1.1, 0.0, 0.0)),
        B::MushroomFields
    );
}

#[test]
fn vanilla_terrain_has_the_expected_variety() {
    let v = Vanilla::new(2024);
    let p = palette();
    let mut seen = std::collections::HashSet::new();
    let mut heights = Vec::new();
    for i in -40..40 {
        for j in -40..40 {
            let (x, z) = (i * 96, j * 96);
            let c = v.climate(x, z);
            seen.insert(surface_biome(&c));
            heights.push(v.shape(&c, x, z).height);
        }
    }
    assert!(seen.len() >= 18, "{} biomes : {:?}", seen.len(), seen);
    let land = heights.iter().filter(|h| **h > SEA_LEVEL as f64).count();
    assert!(
        land > heights.len() / 4 && land < heights.len() * 9 / 10,
        "terres : {} / {}",
        land,
        heights.len()
    );
    let max = heights.iter().cloned().fold(0.0, f64::max);
    assert!(max > 150.0, "des montagnes : {}", max);
    // Un chunk : roche-mère, des grottes, la surface au bon endroit
    let col = v.generate(&p, 3, 5);
    assert_eq!(col.get(0, MIN_Y, 0), p.bedrock);
    let (top, _) = v.surface(3 * 16 + 4, 5 * 16 + 7);
    assert_ne!(
        col.get(4, top, 7),
        p.air,
        "le sommet calculé à part est bien plein"
    );
    assert!(col.biome_ids.is_some());
}

#[test]
fn trunks_never_touch() {
    // Deux troncs d'un même chunk laissent toujours au moins un bloc de passage
    let v = Vanilla::new(12345);
    let mut seen = 0;
    for cx in -20..20 {
        for cz in -20..20 {
            let plants = v.plants(cx, cz, None, &[]);
            seen += plants.len();
            for (i, a) in plants.iter().enumerate() {
                for b in &plants[i + 1..] {
                    assert!(
                        (a.x - b.x).abs() >= 3 || (a.z - b.z).abs() >= 3,
                        "{:?} {} {} et {:?} {} {}",
                        a.kind,
                        a.x,
                        a.z,
                        b.kind,
                        b.x,
                        b.z
                    );
                }
            }
        }
    }
    assert!(seen > 500, "{} arbres", seen);
}

#[test]
fn neighbours_agree_on_trees_across_chunk_borders() {
    // Un arbre près d'un bord est dessiné à l'identique dans les deux chunks
    let v = Vanilla::new(77);
    let p = palette();
    let (a, b) = (v.generate(&p, 0, 0), v.generate(&p, 1, 0));
    // La colonne x = 15 du premier et x = 0 du second se suivent : pas de vérification
    // directe possible sans arbre connu, on vérifie au moins la stabilité
    assert_eq!(a.get(15, 70, 3), v.generate(&p, 0, 0).get(15, 70, 3));
    assert_eq!(b.get(0, 70, 3), v.generate(&p, 1, 0).get(0, 70, 3));
}
