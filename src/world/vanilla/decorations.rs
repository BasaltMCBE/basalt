use super::*;

/// Une pousse donne le même arbre que la génération : un tronc à sa place, des feuilles,
/// rien sous terre ; un grand sapin (quatre pousses) a des feuilles jusqu'au sommet.
#[test]
fn saplings_grow_into_the_trees_of_the_terrain() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let Ok(data) = crate::data::GameData::load(&dir) else {
        return;
    };
    let p = Palette::new(&|n| data.state_from_spec(n));
    let name = |s: u32| data.block_names.get(&s).cloned().unwrap_or_default();
    let get = |_x: i32, y: i32, _z: i32| if y < 64 { p.grass } else { p.air };
    for (wood, wide) in [
        ("oak", false),
        ("birch", false),
        ("spruce", false),
        ("acacia", false),
        ("cherry", false),
        ("jungle", false),
        ("jungle", true),
        ("spruce", true),
        ("dark_oak", true),
        ("pale_oak", true),
    ] {
        for seed in [1u64, 10, 77] {
            let tree = grow_tree(&p, wood, wide, (5, 64, -3), seed, &get)
                .unwrap_or_else(|| panic!("{} ne pousse pas", wood));
            let logs = tree.iter().filter(|b| name(b.3).ends_with("_log")).count();
            let leaves = tree.iter().filter(|b| name(b.3).contains("leaves")).count();
            assert!(
                logs >= 4 && leaves >= 20,
                "{} (carré : {}) : {} troncs, {} feuilles",
                wood,
                wide,
                logs,
                leaves
            );
            assert!(
                tree.iter()
                    .any(|b| (b.0, b.1, b.2) == (5, 64, -3) && name(b.3).ends_with("_log")),
                "{} : le tronc remplace la pousse",
                wood
            );
            assert!(
                tree.iter().all(|b| b.1 >= 64),
                "{} : rien sous la pousse",
                wood
            );
            // Au-dessus du plus haut tronc, il y a des feuilles (la cime n'est pas nue)
            let top = tree
                .iter()
                .filter(|b| name(b.3).ends_with("_log"))
                .map(|b| b.1)
                .max()
                .unwrap();
            assert!(
                tree.iter()
                    .any(|b| b.1 > top && name(b.3).contains("leaves")),
                "{} (carré : {}) : cime nue",
                wood,
                wide
            );
        }
    }
    // Comme dans le jeu, le chêne noir ne pousse pas d'une seule pousse
    assert!(grow_tree(&p, "dark_oak", false, (0, 64, 0), 1, &get).is_none());
}

/// Chaque bloc de décoration existe dans la palette du jeu, et sur une grande zone on
/// trouve pétales, feuilles mortes, laminaires, herbes marines, coraux et nids d'abeilles.
#[test]
fn decorations_exist_and_appear() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let Ok(data) = crate::data::GameData::load(&dir) else {
        return;
    };
    for n in super::super::generator::EXTRA_BLOCKS
        .iter()
        .map(|s| s.to_string())
        .chain(super::super::structures::block_specs())
    {
        assert!(
            data.state_from_spec(&format!("minecraft:{}", n)).is_some(),
            "bloc absent du jeu : {}",
            n
        );
    }
    let p = Palette::new(&|n| data.state_from_spec(n));
    let v = Vanilla::new(12345);
    let mut seen = std::collections::HashSet::new();
    for cx in -40..40 {
        for cz in -40..40 {
            let col = v.generate(&p, cx * 4, cz * 4);
            for s in &col.sections {
                seen.extend(s.palette().iter().copied());
            }
        }
    }
    let names: std::collections::HashSet<String> = seen
        .iter()
        .filter_map(|s| data.block_names.get(s).cloned())
        .collect();
    for want in [
        "pink_petals",
        "leaf_litter",
        "kelp",
        "seagrass",
        "tube_coral_block",
        "sea_pickle",
        "packed_ice",
    ] {
        assert!(
            names.iter().any(|n| n.ends_with(want)),
            "aucun bloc {} généré",
            want
        );
    }
}
