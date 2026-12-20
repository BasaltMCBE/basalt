use super::*;

#[test]
#[ignore]
fn vanilla_speed() {
    let v = Vanilla::new(5);
    let data =
        crate::data::GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"))
            .unwrap();
    let mut p = Palette::new(&|n| data.state_from_spec(n));
    if let Ok(t) =
        crate::world::templates::Templates::load(std::path::Path::new("/tmp/vs/structures"), &|n| {
            data.state_from_spec(n)
        })
    {
        p = p.with_templates(Some(std::sync::Arc::new(t)));
    }
    let start = std::time::Instant::now();
    for cx in 0..10 {
        for cz in 0..10 {
            v.generate(&p, cx, cz);
        }
    }
    eprintln!("100 chunks vanilla en {:?}", start.elapsed());
    // Autour d'un village (graine 12345, chunk 46 -17) : le plan est calculé une fois
    let v = Vanilla::new(12345);
    let start = std::time::Instant::now();
    for cx in 41..51 {
        for cz in -22..-12 {
            v.generate(&p, cx, cz);
        }
    }
    eprintln!("100 chunks autour d'un village en {:?}", start.elapsed());
}

/// Vue de dessus avec les vrais blocs (`cargo test dump_top -- --ignored`).
#[test]
#[ignore]
fn dump_top() {
    let data =
        crate::data::GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"))
            .unwrap();
    let p = Palette::new(&|n| data.state_from_spec(n));
    let v = Vanilla::new(
        std::env::var("SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12345),
    );
    let (ox, oz) = (
        std::env::var("CUTX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0i32)
            >> 4,
        std::env::var("CUTZ")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0i32)
            >> 4,
    );
    let mut out = String::new();
    for cz in 0..16 {
        let row: Vec<Column> = (0..16)
            .map(|cx| v.generate(&p, ox - 8 + cx, oz - 8 + cz))
            .collect();
        for z in 0..16 {
            for col in &row {
                for x in 0..16 {
                    let mut y = MAX_Y;
                    while y > MIN_Y && col.get(x, y, z) == p.air {
                        y -= 1;
                    }
                    let name = data
                        .block_name(col.get(x, y, z))
                        .unwrap_or("?")
                        .trim_start_matches("minecraft:");
                    out.push_str(&format!("{}:{} ", name, y));
                }
            }
            out.push('\n');
        }
    }
    std::fs::write("/tmp/top.txt", out).unwrap();
}

/// Troncs qui flottent ou qui pendent dans le vide (`cargo test tree_audit -- --ignored`).
#[test]
#[ignore]
fn tree_audit() {
    let data =
        crate::data::GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"))
            .unwrap();
    let p = Palette::new(&|n| data.state_from_spec(n));
    let seed = std::env::var("SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12345);
    let v = Vanilla::new(seed);
    let mut bad = std::collections::BTreeMap::<String, (usize, String)>::new();
    let mut total = 0;
    for cx in -12..12 {
        for cz in -12..12 {
            let col = v.generate(&p, cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in (MIN_Y + 1)..MAX_Y {
                        let b = col.get(x, y, z);
                        let name = data.block_name(b).unwrap_or("?");
                        if !name.ends_with("_log") {
                            continue;
                        }
                        let below = data.block_name(col.get(x, y - 1, z)).unwrap_or("?");
                        let above = data.block_name(col.get(x, y + 1, z)).unwrap_or("?");
                        // Bas d'un tronc vertical (au moins 2 blocs) posé sur rien de solide
                        let a2 = data.block_name(col.get(x, y + 2, z)).unwrap_or("?");
                        let gap = (1..6)
                            .find(|d| {
                                let n = data.block_name(col.get(x, y - d, z)).unwrap_or("?");
                                !n.ends_with("air")
                            })
                            .unwrap_or(9);
                        let ground = data.block_name(col.get(x, y - gap, z)).unwrap_or("?");
                        if above.ends_with("_log")
                            && a2.ends_with("_log")
                            && !below.ends_with("_log")
                            && below.ends_with("air")
                            && !ground.contains("leaves")
                            && !ground.ends_with("_log")
                        {
                            let below = format!("vide de {} puis {}", gap - 1, ground);
                            total += 1;
                            let e = bad
                                .entry(format!("{} sur {}", name, below))
                                .or_insert((0, String::new()));
                            e.0 += 1;
                            if e.1.is_empty() {
                                e.1 =
                                    format!("{} {} {}", cx * 16 + x as i32, y, cz * 16 + z as i32);
                            }
                        }
                    }
                }
            }
        }
    }
    for (k, (n, at)) in &bad {
        eprintln!("{:5} {} (ex. {})", n, k, at);
    }
    eprintln!("total {}", total);
}

/// Carte et coupe du terrain, pour la mise au point (`cargo test dump_map -- --ignored`).
#[test]
#[ignore]
fn dump_map() {
    let v = Vanilla::new(
        std::env::var("SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12345),
    );
    let size = 512i32;
    let step = std::env::var("STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(16i32);
    let mut out = String::new();
    for j in 0..size {
        for i in 0..size {
            let (x, z) = ((i - size / 2) * step, (j - size / 2) * step);
            let c = v.climate(x, z);
            let s = v.shape(&c, x, z);
            out.push_str(&format!("{} {} ", surface_biome(&c).id(), s.height as i32));
        }
        out.push('\n');
    }
    std::fs::write("/tmp/map.txt", out).unwrap();
    // Coupe : un chunk de 16 de large sur 256 de long, à z = 0
    let p = Palette::new(&|_| None);
    let mut cut = String::new();
    let (ox, oz) = (
        std::env::var("CUTX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0i32),
        std::env::var("CUTZ")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0i32),
    );
    for cx in -8..8 {
        let col = v.generate(&p, (ox >> 4) + cx, oz >> 4);
        for x in 0..16 {
            for y in MIN_Y..=MAX_Y {
                cut.push_str(&format!("{} ", col.get(x, y, (oz & 15) as usize)));
            }
            cut.push('\n');
        }
    }
    std::fs::write("/tmp/cut.txt", cut).unwrap();
}
