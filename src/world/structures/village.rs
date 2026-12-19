//! Villages du jeu actuel (depuis la 1.14), reconstruits à la main.

use super::*;

// --- Villages ---------------------------------------------------------------------------
//
// Villages du jeu actuel (depuis la 1.14) : une place centrale avec sa cloche, des rues qui
// suivent le relief, des maisons aux matériaux du biome (plaines, désert, savane, taïga,
// neige), des maisons de métier avec leur bloc (forgeron, bibliothécaire, cartographe…),
// des fermes, des enclos et des lampadaires.

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Theme {
    Plains,
    Desert,
    Savanna,
    Taiga,
    Snowy,
}

/// Matériaux d'un village, selon le biome.
pub(super) struct Style {
    pub(super) theme: Theme,
    pub(super) planks: &'static str,
    pub(super) log: &'static str,
    pub(super) stripped: &'static str,
    /// Préfixe des escaliers et des dalles du toit
    pub(super) wood: &'static str,
    pub(super) door: &'static str,
    pub(super) fence: &'static str,
    /// Soubassement des murs et socle
    pub(super) base: &'static str,
    /// Murs (entre les poteaux)
    pub(super) wall: &'static str,
    pub(super) floor: &'static str,
    pub(super) path: &'static str,
    /// Couleur d'accent (laine des lits, tapis, terre cuite)
    pub(super) accent: &'static str,
    pub(super) flat_roof: bool,
    pub(super) snow: bool,
}

impl Style {
    /// Matériaux du village selon le biome ; None si le biome n'a pas de village.
    pub(super) fn for_biome(b: B) -> Option<Style> {
        let plains = Style {
            theme: Theme::Plains,
            planks: "oak_planks",
            log: "oak_log",
            stripped: "stripped_oak_log",
            wood: "oak",
            door: "wooden_door",
            fence: "oak_fence",
            base: "cobblestone",
            wall: "oak_planks",
            floor: "oak_planks",
            path: "grass_path",
            accent: "yellow_wool",
            flat_roof: false,
            snow: false,
        };
        Some(match b {
            B::Plains | B::SunflowerPlains | B::Meadow => plains,
            B::Savanna | B::SavannaPlateau => Style {
                theme: Theme::Savanna,
                planks: "acacia_planks",
                log: "acacia_log",
                stripped: "stripped_acacia_log",
                wood: "acacia",
                door: "acacia_door",
                fence: "acacia_fence",
                base: "orange_terracotta",
                wall: "acacia_planks",
                floor: "orange_terracotta",
                accent: "orange_terracotta",
                ..plains
            },
            B::Taiga => Style {
                theme: Theme::Taiga,
                planks: "spruce_planks",
                log: "spruce_log",
                stripped: "stripped_spruce_log",
                wood: "spruce",
                door: "spruce_door",
                fence: "spruce_fence",
                base: "mossy_cobblestone",
                wall: "spruce_planks",
                floor: "spruce_planks",
                accent: "light_gray_wool",
                ..plains
            },
            B::SnowyPlains => Style {
                theme: Theme::Snowy,
                planks: "spruce_planks",
                log: "stripped_spruce_log",
                stripped: "stripped_spruce_log",
                wood: "spruce",
                door: "spruce_door",
                fence: "spruce_fence",
                base: "stone_bricks",
                wall: "snow",
                floor: "spruce_planks",
                accent: "white_wool",
                snow: true,
                ..plains
            },
            B::Desert => Style {
                theme: Theme::Desert,
                planks: "cut_sandstone",
                log: "smooth_sandstone",
                stripped: "smooth_sandstone",
                wood: "sandstone",
                door: "wooden_door",
                fence: "oak_fence",
                base: "sandstone",
                wall: "cut_sandstone",
                floor: "smooth_sandstone",
                path: "smooth_sandstone",
                accent: "lime_terracotta",
                flat_roof: true,
                snow: false,
            },
            _ => return None,
        })
    }
}

/// Métiers : le bloc qui fait d'une maison celle d'un artisan.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Job {
    Armorer,
    Butcher,
    Cartographer,
    Cleric,
    Fisherman,
    Fletcher,
    Leatherworker,
    Librarian,
    Mason,
    Shepherd,
    Toolsmith,
    Weaponsmith,
}

pub(super) const JOBS: [Job; 12] = [
    Job::Armorer,
    Job::Butcher,
    Job::Cartographer,
    Job::Cleric,
    Job::Fisherman,
    Job::Fletcher,
    Job::Leatherworker,
    Job::Librarian,
    Job::Mason,
    Job::Shepherd,
    Job::Toolsmith,
    Job::Weaponsmith,
];

impl Job {
    /// Bloc de métier, tourné vers `front` quand il a une orientation.
    pub(super) fn block(self, front: D) -> String {
        match self {
            Job::Armorer => format!(
                "blast_furnace[minecraft:cardinal_direction={}]",
                front.name()
            ),
            Job::Butcher => format!("smoker[minecraft:cardinal_direction={}]", front.name()),
            Job::Cartographer => "cartography_table".into(),
            Job::Cleric => "brewing_stand".into(),
            Job::Fisherman => "barrel[facing_direction=1]".into(),
            Job::Fletcher => "fletching_table".into(),
            Job::Leatherworker => "cauldron[cauldron_liquid=water,fill_level=6]".into(),
            Job::Librarian => format!("lectern[minecraft:cardinal_direction={}]", front.name()),
            Job::Mason => format!(
                "stonecutter_block[minecraft:cardinal_direction={}]",
                front.name()
            ),
            Job::Shepherd => format!("loom[direction={}]", legacy(front)),
            Job::Toolsmith => "smithing_table".into(),
            Job::Weaponsmith => format!(
                "grindstone[attachment=standing,direction={}]",
                legacy(front)
            ),
        }
    }
}

/// Orientation « direction » des anciens blocs (lit, métier à tisser, cloche…) : 0 sud,
/// 1 ouest, 2 nord, 3 est.
pub(super) fn legacy(d: D) -> u8 {
    match d {
        D::S => 0,
        D::W => 1,
        D::N => 2,
        D::E => 3,
    }
}

/// Sorte de bâtiment, avec sa taille (largeur, profondeur).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Building {
    SmallHouse,
    MediumHouse,
    BigHouse,
    Workshop(Job),
    Library,
    Farm,
    BigFarm,
    Pen,
    Lamp,
    Decoration,
}

impl Building {
    /// Emprise du bâtiment, façade comprise.
    pub(super) fn size(self) -> (i32, i32) {
        match self {
            Building::SmallHouse => (5, 5),
            Building::MediumHouse => (7, 6),
            Building::BigHouse => (9, 7),
            Building::Workshop(_) => (7, 7),
            Building::Library => (9, 9),
            Building::Farm => (7, 9),
            Building::BigFarm => (13, 9),
            Building::Pen => (7, 7),
            Building::Lamp => (1, 1),
            Building::Decoration => (3, 3),
        }
    }
}

/// Rayon maximal d'un village autour de sa place.
pub(super) const VILLAGE_RADIUS: i32 = 72;

/// Village complet : place, rues, bâtiments le long des rues.
pub(super) fn village(b: &mut Builder, rng: &mut Rng, cx: i32, cz: i32, style: &Style) {
    let y0 = b.top(cx, cz);
    if y0 <= SEA_LEVEL || y0 > SEA_LEVEL + 60 {
        return;
    }
    let mut taken: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    // Place centrale (7×7) avec sa cloche
    meeting_point(
        b,
        rng,
        Frame {
            x: cx - 3,
            y: y0,
            z: cz - 3,
            rot: 0,
        },
        style,
    );
    for x in cx - 4..=cx + 4 {
        for z in cz - 4..=cz + 4 {
            taken.insert((x, z));
        }
    }
    // Métiers : chacun une fois avant qu'un deuxième n'apparaisse
    let mut jobs: Vec<Job> = JOBS.to_vec();
    for i in (1..jobs.len()).rev() {
        let j = rng.below(i as u32 + 1) as usize;
        jobs.swap(i, j);
    }
    // Rues : trois à cinq depuis la place, puis des rues secondaires
    let mut streets: Vec<(i32, i32, D, i32, u8)> = Vec::new();
    let mut sides = [D::N, D::E, D::S, D::W];
    let first = rng.below(4) as usize;
    sides.rotate_left(first);
    for (k, d) in sides.iter().enumerate() {
        if k == 3 && rng.below(3) == 0 {
            continue;
        }
        let (dx, dz) = d.step();
        streets.push((cx + dx * 4, cz + dz * 4, *d, 18 + rng.below(22) as i32, 0));
    }
    let mut buildings = 0;
    let mut job_index = 0;
    while let Some((sx, sz, dir, len, depth)) = streets.pop() {
        let (dx, dz) = dir.step();
        let (px, pz) = dir.turn(1).step(); // perpendiculaire
        let mut next_plot = 3 + rng.below(3) as i32;
        for i in 0..len {
            let (x, z) = (sx + dx * i, sz + dz * i);
            if (x - cx).abs() > VILLAGE_RADIUS || (z - cz).abs() > VILLAGE_RADIUS {
                break;
            }
            // Pas de rue dans l'eau, ni trop haut ou trop bas par rapport à la place
            let ground = b.top(x, z);
            if ground < SEA_LEVEL || (ground - y0).abs() > 14 {
                break;
            }
            for w in -1..=1 {
                let (rx, rz) = (x + px * w, z + pz * w);
                if taken.contains(&(rx, rz)) && i > 1 {
                    continue;
                }
                taken.insert((rx, rz));
                let t = b.top(rx, rz);
                if t >= SEA_LEVEL {
                    // La rue suit le relief : chemin sur le sol, rien au-dessus
                    let path = if style.theme == Theme::Taiga && rng.below(6) == 0 {
                        "coarse_dirt"
                    } else {
                        style.path
                    };
                    b.set((rx, t, rz), path);
                    b.air((rx, t + 1, rz));
                    b.air((rx, t + 2, rz));
                }
            }
            if i == next_plot {
                next_plot = i + 6 + rng.below(4) as i32;
                for side in [1i32, -1] {
                    if buildings >= 28 {
                        break;
                    }
                    let mut kind = pick_building(rng);
                    if let Building::Workshop(_) = kind {
                        kind = Building::Workshop(jobs[job_index % jobs.len()]);
                    }
                    // Façade tournée vers la rue
                    let towards = if side == 1 { dir.turn(3) } else { dir.turn(1) };
                    if try_building(
                        b,
                        &mut taken,
                        kind,
                        style,
                        rng,
                        (x + px * side * 2, z + pz * side * 2),
                        towards,
                        y0,
                    ) {
                        buildings += 1;
                        if let Building::Workshop(_) = kind {
                            job_index += 1;
                        }
                    }
                }
                // Rue secondaire
                if depth < 2 && rng.below(3) == 0 {
                    let side = if rng.below(2) == 0 {
                        dir.turn(1)
                    } else {
                        dir.turn(3)
                    };
                    let (ox, oz) = side.step();
                    streets.push((
                        x + ox * 2,
                        z + oz * 2,
                        side,
                        10 + rng.below(16) as i32,
                        depth + 1,
                    ));
                }
            } else if i % 10 == 5 && rng.below(2) == 0 {
                let side = if rng.below(2) == 0 { 1 } else { -1 };
                let towards = if side == 1 { dir.turn(3) } else { dir.turn(1) };
                let kind = if rng.below(3) == 0 {
                    Building::Decoration
                } else {
                    Building::Lamp
                };
                try_building(
                    b,
                    &mut taken,
                    kind,
                    style,
                    rng,
                    (x + px * side * 2, z + pz * side * 2),
                    towards,
                    y0,
                );
            }
        }
    }
}

/// Tirage de la sorte de bâtiment (le métier est choisi ensuite).
pub(super) fn pick_building(rng: &mut Rng) -> Building {
    match rng.below(100) {
        0..=19 => Building::SmallHouse,
        20..=31 => Building::MediumHouse,
        32..=39 => Building::BigHouse,
        40..=66 => Building::Workshop(Job::Armorer),
        67..=71 => Building::Library,
        72..=82 => Building::Farm,
        83..=88 => Building::BigFarm,
        _ => Building::Pen,
    }
}

/// Pose un bâtiment dont la porte donne sur `door` (la case qui touche la rue), façade
/// tournée vers `facing`. Faux si la place est prise ou le terrain trop accidenté.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_building(
    b: &mut Builder,
    taken: &mut std::collections::HashSet<(i32, i32)>,
    kind: Building,
    style: &Style,
    rng: &mut Rng,
    door: (i32, i32),
    facing: D,
    y0: i32,
) -> bool {
    let (w, d) = kind.size();
    let rot = (facing as u8 + 2) & 3; // la façade locale (sud) tournée vers `facing`
    let probe = Frame {
        x: 0,
        y: 0,
        z: 0,
        rot,
    };
    let (ox, _, oz) = probe.at(w / 2, 0, d - 1);
    let frame0 = Frame {
        x: door.0 - ox,
        y: 0,
        z: door.1 - oz,
        rot,
    };
    // Emprise (avec une case de marge, sauf côté façade qui donne sur la rue) libre
    let mut cells = Vec::new();
    for lx in -1..=w {
        for lz in -1..d {
            let (x, _, z) = frame0.at(lx, 0, lz);
            if taken.contains(&(x, z)) {
                return false;
            }
            cells.push((x, z));
        }
    }
    let corners = [
        frame0.at(0, 0, 0),
        frame0.at(w - 1, 0, 0),
        frame0.at(0, 0, d - 1),
        frame0.at(w - 1, 0, d - 1),
        frame0.at(w / 2, 0, d / 2),
    ];
    let tops: Vec<i32> = corners.iter().map(|(x, _, z)| b.top(*x, *z)).collect();
    let (lo, hi) = (
        *tops.iter().min().unwrap_or(&0),
        *tops.iter().max().unwrap_or(&0),
    );
    if lo < SEA_LEVEL || hi - lo > 5 || (b.top(door.0, door.1) - y0).abs() > 12 {
        return false;
    }
    let (cx, _, cz) = corners[4];
    if matches!(b.biome(cx, cz), B::River | B::FrozenRiver | B::Beach) {
        return false;
    }
    for c in cells {
        taken.insert(c);
    }
    let floor = b.top(door.0, door.1).max(SEA_LEVEL);
    let f = Frame { y: floor, ..frame0 };
    match kind {
        Building::SmallHouse => house(b, f, style, rng, 5, 5, None),
        Building::MediumHouse => house(b, f, style, rng, 7, 6, None),
        Building::BigHouse => house(b, f, style, rng, 9, 7, None),
        Building::Workshop(job) => house(b, f, style, rng, 7, 7, Some(job)),
        Building::Library => library(b, f, style, rng),
        Building::Farm => farm(b, f, style, rng, 7),
        Building::BigFarm => farm(b, f, style, rng, 13),
        Building::Pen => pen(b, f, style, rng),
        Building::Lamp => lamp(b, f, style),
        Building::Decoration => decoration(b, f, style, rng),
    }
    true
}

/// Dégage le volume d'un bâtiment et pose son socle.
pub(super) fn prepare(b: &mut Builder, f: Frame, w: i32, d: i32, height: i32, base: &str) {
    for lx in -1..=w {
        for lz in -1..=d {
            for ly in 1..=height {
                b.air(f.at(lx, ly, lz));
            }
        }
    }
    for lx in 0..w {
        for lz in 0..d {
            b.foundation(f.at(lx, 0, lz), base);
        }
    }
}

/// Cloche posée au sol, tournée vers la façade.
pub(super) fn bell(f: &Frame) -> String {
    format!(
        "bell[attachment=standing,direction={}]",
        legacy(f.dir(D::S))
    )
}

/// Place centrale (7×7) : la cloche, et un décor propre au biome.
pub(super) fn meeting_point(b: &mut Builder, rng: &mut Rng, f: Frame, s: &Style) {
    prepare(b, f, 7, 7, 7, s.base);
    for lx in 0..7 {
        for lz in 0..7 {
            b.set(f.at(lx, 0, lz), s.path);
        }
    }
    match s.theme {
        // Plaines : la cloche sur un poteau, entourée de massifs de fleurs
        Theme::Plains => {
            b.set(f.at(3, 0, 3), "cobblestone");
            b.set(f.at(3, 1, 3), "oak_log");
            b.set(f.at(3, 2, 3), &bell(&f));
            for (lx, lz) in [(1, 1), (5, 1), (1, 5), (5, 5)] {
                b.set(f.at(lx, 0, lz), "grass_block");
                b.set(
                    f.at(lx, 1, lz),
                    if rng.below(2) == 0 {
                        "poppy"
                    } else {
                        "dandelion"
                    },
                );
            }
            for (lx, lz) in [(0, 3), (6, 3)] {
                b.set(f.at(lx, 1, lz), "oak_fence");
                b.set(f.at(lx, 2, lz), "lantern[hanging=0]");
            }
        }
        // Désert : un puits de grès, la cloche à côté
        Theme::Desert => {
            for lx in 1..=5 {
                for lz in 1..=5 {
                    let edge = lx == 1 || lx == 5 || lz == 1 || lz == 5;
                    b.set(
                        f.at(lx, 0, lz),
                        if edge { "cut_sandstone" } else { "water" },
                    );
                    if !edge {
                        b.set(f.at(lx, -1, lz), "water");
                        b.set(f.at(lx, -2, lz), "sandstone");
                    } else {
                        b.set(
                            f.at(lx, 1, lz),
                            "sandstone_slab[minecraft:vertical_half=bottom]",
                        );
                    }
                }
            }
            b.set(f.at(0, 1, 3), "cut_sandstone");
            b.set(f.at(0, 2, 3), &bell(&f));
            b.set(f.at(6, 1, 3), "cut_sandstone");
            b.set(f.at(6, 2, 3), "torch[torch_facing_direction=top]");
        }
        // Savane : estrade de terre cuite et d'acacia sous la cloche
        Theme::Savanna => {
            for lx in 1..=5 {
                for lz in 1..=5 {
                    b.set(
                        f.at(lx, 0, lz),
                        if (lx + lz) % 2 == 0 {
                            "orange_terracotta"
                        } else {
                            "yellow_terracotta"
                        },
                    );
                }
            }
            for (lx, lz) in [(1, 1), (5, 1), (1, 5), (5, 5)] {
                b.fill(f.at(lx, 1, lz), f.at(lx, 3, lz), "acacia_fence");
            }
            for lx in 1..=5 {
                for lz in 1..=5 {
                    b.set(
                        f.at(lx, 4, lz),
                        "acacia_slab[minecraft:vertical_half=bottom]",
                    );
                }
            }
            b.set(f.at(3, 1, 3), "acacia_log");
            b.set(f.at(3, 2, 3), &bell(&f));
        }
        // Taïga : feu de camp, bûches pour s'asseoir, cloche sous un abri
        Theme::Taiga => {
            b.set(f.at(3, 1, 3), "campfire[extinguished=0]");
            for (lx, lz, axis) in [(3, 1, "x"), (3, 5, "x"), (1, 3, "z"), (5, 3, "z")] {
                b.set(
                    f.at(lx, 1, lz),
                    &format!(
                        "spruce_log[pillar_axis={}]",
                        if f.rot.is_multiple_of(2) == (axis == "x") {
                            "x"
                        } else {
                            "z"
                        }
                    ),
                );
            }
            b.fill(f.at(0, 1, 0), f.at(0, 3, 0), "spruce_log");
            b.set(f.at(0, 4, 0), "spruce_planks");
            b.set(f.at(0, 5, 0), &bell(&f));
            b.set(f.at(6, 1, 6), "pumpkin[minecraft:cardinal_direction=south]");
            b.set(f.at(6, 1, 0), "sweet_berry_bush[growth=3]");
        }
        // Neige : dalle de glace tassée, cloche sous un toit d'épicéa, lanternes
        Theme::Snowy => {
            for lx in 1..=5 {
                for lz in 1..=5 {
                    b.set(
                        f.at(lx, 0, lz),
                        if lx == 3 || lz == 3 {
                            "blue_ice"
                        } else {
                            "packed_ice"
                        },
                    );
                }
            }
            for (lx, lz) in [(2, 2), (4, 2), (2, 4), (4, 4)] {
                b.fill(f.at(lx, 1, lz), f.at(lx, 3, lz), "stripped_spruce_log");
            }
            for lx in 2..=4 {
                for lz in 2..=4 {
                    b.set(
                        f.at(lx, 4, lz),
                        "spruce_slab[minecraft:vertical_half=bottom]",
                    );
                    b.set(f.at(lx, 5, lz), "snow_layer[height=0]");
                }
            }
            b.set(f.at(3, 3, 3), "lantern[hanging=1]");
            b.set(f.at(3, 1, 3), "stone_bricks");
            b.set(f.at(3, 2, 3), &bell(&f));
        }
    }
}

/// Maison : socle, poteaux d'angle, murs du biome, fenêtres, porte, lit, toit. Avec un
/// métier, son bloc est posé près de la porte (et la maison sert d'atelier).
pub(super) fn house(
    b: &mut Builder,
    f: Frame,
    s: &Style,
    rng: &mut Rng,
    w: i32,
    d: i32,
    job: Option<Job>,
) {
    let wall_top = if w >= 9 { 4 } else { 3 };
    prepare(b, f, w, d, wall_top + (w + 1) / 2 + 3, s.base);
    for lx in 0..w {
        for lz in 0..d {
            let corner = (lx == 0 || lx == w - 1) && (lz == 0 || lz == d - 1);
            let edge = lx == 0 || lx == w - 1 || lz == 0 || lz == d - 1;
            // Plancher (bordure du socle, intérieur dans la matière du biome)
            b.set(
                f.at(lx, 0, lz),
                if edge {
                    s.base
                } else if s.theme == Theme::Desert && (lx + lz) % 4 == 0 {
                    s.accent
                } else {
                    s.floor
                },
            );
            for ly in 1..=wall_top {
                if corner {
                    b.set(f.at(lx, ly, lz), s.log);
                } else if edge {
                    let window = ly == 2
                        && ((lx == 0 || lx == w - 1) && lz % 2 == 0 && lz > 0 && lz < d - 1
                            || (lz == 0 && lx % 2 == 1));
                    if window {
                        let along_x = lz == 0 || lz == d - 1;
                        let pane = match f.rot.is_multiple_of(2) == along_x {
                            true => "glass_pane[minecraft:connection_east=1,minecraft:connection_west=1]",
                            false => "glass_pane[minecraft:connection_north=1,minecraft:connection_south=1]",
                        };
                        b.set(f.at(lx, ly, lz), pane);
                    } else if ly == 1
                        && matches!(s.theme, Theme::Plains | Theme::Taiga | Theme::Snowy)
                    {
                        b.set(f.at(lx, ly, lz), s.base);
                    } else if s.theme == Theme::Savanna && ly == wall_top {
                        b.set(f.at(lx, ly, lz), s.stripped);
                    } else if s.theme == Theme::Desert && ly == wall_top {
                        b.set(f.at(lx, ly, lz), s.accent);
                    } else {
                        b.set(f.at(lx, ly, lz), s.wall);
                    }
                }
            }
        }
    }
    // Porte au milieu de la façade (au désert, une simple ouverture une fois sur deux)
    let out = f.dir(D::S);
    if s.theme == Theme::Desert && rng.below(2) == 0 {
        b.air(f.at(w / 2, 1, d - 1));
        b.air(f.at(w / 2, 2, d - 1));
    } else {
        b.set(
            f.at(w / 2, 1, d - 1),
            &format!(
                "{}[minecraft:cardinal_direction={},upper_block_bit=0]",
                s.door,
                out.door()
            ),
        );
        b.set(
            f.at(w / 2, 2, d - 1),
            &format!(
                "{}[minecraft:cardinal_direction={},upper_block_bit=1]",
                s.door,
                out.door()
            ),
        );
    }
    let step = f.at(w / 2, 0, d);
    if b.top(step.0, step.2) < step.1 {
        b.set(step, s.base);
    }
    // Lit contre le mur du fond (tête au nord local), et un second dans les grandes maisons
    let head = f.dir(D::N);
    let beds: &[i32] = if w >= 9 {
        &[1, w - 2]
    } else if w >= 7 && job.is_none() {
        &[1, 2]
    } else {
        &[1]
    };
    for lx in beds {
        b.set(
            f.at(*lx, 1, 1),
            &format!("bed[direction={},head_piece_bit=1]", legacy(head)),
        );
        b.set(
            f.at(*lx, 1, 2),
            &format!("bed[direction={},head_piece_bit=0]", legacy(head)),
        );
    }
    // Mobilier
    let inside = f.dir(D::N);
    match job {
        Some(job) => {
            b.set(f.at(w - 2, 1, d - 2), &job.block(out));
            match job {
                Job::Armorer | Job::Toolsmith | Job::Weaponsmith => {
                    b.set(
                        f.at(w - 2, 1, 1),
                        &format!("anvil[minecraft:cardinal_direction={}]", f.dir(D::E).name()),
                    );
                    b.chest(f.at(w - 2, 1, 2), f.dir(D::W), Loot::Village);
                }
                Job::Cartographer => b.set(f.at(w - 2, 1, 1), "bookshelf"),
                Job::Fletcher | Job::Fisherman | Job::Butcher | Job::Leatherworker => {
                    b.set(f.at(w - 2, 1, 1), "barrel[facing_direction=1]");
                    b.set(f.at(w - 3, 1, 1), "hay_block[pillar_axis=y]");
                }
                Job::Shepherd => {
                    b.set(f.at(w - 2, 1, 1), "white_wool");
                    b.set(f.at(w - 3, 1, 1), "light_gray_wool");
                }
                Job::Librarian | Job::Cleric | Job::Mason => b.set(f.at(w - 2, 1, 1), "bookshelf"),
            }
        }
        None => {
            b.set(f.at(w - 2, 1, 1), "crafting_table");
            if w >= 7 {
                b.set(
                    f.at(w - 2, 1, 2),
                    &format!(
                        "furnace[minecraft:cardinal_direction={}]",
                        f.dir(D::W).name()
                    ),
                );
            }
            if rng.below(3) == 0 || w >= 9 {
                b.chest(f.at(w - 2, 1, d - 2), inside, Loot::Village);
            }
        }
    }
    // Tapis au milieu, lanterne au plafond, pot de fleurs
    if w >= 7 {
        let carpet = match s.theme {
            Theme::Desert => "red_carpet",
            Theme::Savanna => "yellow_carpet",
            _ => "white_carpet",
        };
        b.set(f.at(w / 2, 1, d / 2), carpet);
    }
    b.set(f.at(w / 2, wall_top, d / 2 - 1), "lantern[hanging=1]");
    b.set(f.at(1, 1, d - 2), "flower_pot");
    roof(b, f, s, w, d, wall_top + 1);
}

/// Bibliothèque : grande salle tapissée d'étagères, pupitre au centre.
pub(super) fn library(b: &mut Builder, f: Frame, s: &Style, rng: &mut Rng) {
    house(b, f, s, rng, 9, 9, Some(Job::Librarian));
    for lx in 1..=7 {
        if lx != 4 {
            b.set(f.at(lx, 1, 1), "bookshelf");
            b.set(f.at(lx, 2, 1), "bookshelf");
        }
    }
    for lz in 3..=5 {
        b.set(f.at(1, 1, lz), "bookshelf");
        b.set(f.at(7, 1, lz), "bookshelf");
    }
    b.set(
        f.at(4, 1, 4),
        &format!(
            "lectern[minecraft:cardinal_direction={}]",
            f.dir(D::S).name()
        ),
    );
    b.set(
        f.at(4, 1, 1),
        &format!("bed[direction={},head_piece_bit=1]", legacy(f.dir(D::N))),
    );
    b.set(
        f.at(4, 1, 2),
        &format!("bed[direction={},head_piece_bit=0]", legacy(f.dir(D::N))),
    );
}

/// Toit à deux pentes (faîte dans la profondeur), avec débord ; plat au désert.
pub(super) fn roof(b: &mut Builder, f: Frame, s: &Style, w: i32, d: i32, base: i32) {
    if s.flat_roof {
        for lx in 0..w {
            for lz in 0..d {
                b.set(f.at(lx, base, lz), "smooth_sandstone");
                let edge = lx == 0 || lx == w - 1 || lz == 0 || lz == d - 1;
                if edge {
                    b.set(
                        f.at(lx, base + 1, lz),
                        "sandstone_slab[minecraft:vertical_half=bottom]",
                    );
                }
            }
        }
        return;
    }
    let (left, right) = (f.dir(D::E), f.dir(D::W));
    for k in 0..=(w + 1) / 2 {
        let ly = base + k;
        let (xl, xr) = (k - 1, w - k);
        if xl > xr {
            break;
        }
        for lz in -1..=d {
            if xl == xr {
                b.set(
                    f.at(xl, ly, lz),
                    &format!("{}_slab[minecraft:vertical_half=bottom]", s.wood),
                );
            } else {
                b.set(
                    f.at(xl, ly, lz),
                    &format!(
                        "{}_stairs[weirdo_direction={},upside_down_bit=0]",
                        s.wood,
                        left.stairs()
                    ),
                );
                b.set(
                    f.at(xr, ly, lz),
                    &format!(
                        "{}_stairs[weirdo_direction={},upside_down_bit=0]",
                        s.wood,
                        right.stairs()
                    ),
                );
            }
            if s.snow {
                b.set(f.at(xl, ly + 1, lz), "snow_layer[height=0]");
                b.set(f.at(xr, ly + 1, lz), "snow_layer[height=0]");
            }
        }
        // Pignons, avec une poutre au faîte
        for lx in (xl + 1)..xr {
            let gable = if s.theme == Theme::Snowy {
                "spruce_planks"
            } else {
                s.planks
            };
            b.set(f.at(lx, ly, 0), gable);
            b.set(f.at(lx, ly, d - 1), gable);
        }
    }
}

/// Champ : rangs de cultures arrosés par des rigoles, bordure de bûches, composteur
/// (le bloc du fermier).
pub(super) fn farm(b: &mut Builder, f: Frame, s: &Style, rng: &mut Rng, w: i32) {
    let d = 9;
    prepare(b, f, w, d, 3, "dirt");
    let crops = match s.theme {
        Theme::Taiga | Theme::Snowy => {
            ["potatoes[growth=7]", "carrots[growth=7]", "wheat[growth=7]"]
        }
        Theme::Desert => [
            "wheat[growth=7]",
            "potatoes[growth=7]",
            "beetroot[growth=7]",
        ],
        _ => ["wheat[growth=7]", "carrots[growth=7]", "beetroot[growth=7]"],
    };
    let border = if s.theme == Theme::Desert {
        "sandstone".to_string()
    } else {
        format!(
            "{}[pillar_axis={}]",
            s.log,
            if f.rot.is_multiple_of(2) { "x" } else { "z" }
        )
    };
    let channels: Vec<i32> = if w >= 13 { vec![3, 9] } else { vec![3] };
    for (plot, lx0) in [(0, 1), (1, 7)] {
        if plot == 1 && w < 13 {
            break;
        }
        let crop = crops[rng.below(crops.len() as u32) as usize];
        for lx in lx0..lx0 + 5 {
            for lz in 1..d - 1 {
                if channels.contains(&lx) {
                    b.set(f.at(lx, 0, lz), "water");
                } else {
                    b.set(f.at(lx, 0, lz), "farmland[moisturized_amount=7]");
                    b.set(
                        f.at(lx, 1, lz),
                        if rng.below(5) == 0 {
                            "wheat[growth=4]"
                        } else {
                            crop
                        },
                    );
                }
            }
        }
    }
    for lx in 0..w {
        for lz in 0..d {
            if lx == 0 || lx == w - 1 || lz == 0 || lz == d - 1 || (w >= 13 && lx == 6) {
                b.set(f.at(lx, 0, lz), &border);
            }
        }
    }
    b.set(f.at(0, 1, d - 1), "composter");
    if rng.below(2) == 0 {
        b.set(f.at(w - 1, 1, d - 1), "hay_block[pillar_axis=y]");
    }
}

/// Enclos : barrières, foin, abreuvoir.
pub(super) fn pen(b: &mut Builder, f: Frame, s: &Style, rng: &mut Rng) {
    prepare(b, f, 7, 7, 3, "dirt");
    let fence = if s.theme == Theme::Desert {
        "oak_fence"
    } else {
        s.fence
    };
    for lx in 0..7 {
        for lz in 0..7 {
            b.set(
                f.at(lx, 0, lz),
                if rng.below(4) == 0 {
                    "coarse_dirt"
                } else {
                    "grass_block"
                },
            );
            let edge = lx == 0 || lx == 6 || lz == 0 || lz == 6;
            if edge && !(lz == 6 && lx == 3) {
                b.set(f.at(lx, 1, lz), fence);
            }
        }
    }
    b.set(f.at(1, 1, 1), "hay_block[pillar_axis=y]");
    b.set(f.at(2, 1, 1), "hay_block[pillar_axis=x]");
    b.set(f.at(1, 2, 1), "hay_block[pillar_axis=y]");
    b.set(
        f.at(5, 1, 1),
        "cauldron[cauldron_liquid=water,fill_level=6]",
    );
}

/// Lampadaire, selon le biome.
pub(super) fn lamp(b: &mut Builder, f: Frame, s: &Style) {
    prepare(b, f, 1, 1, 4, s.base);
    b.set(f.at(0, 0, 0), s.base);
    match s.theme {
        Theme::Desert => {
            b.set(f.at(0, 1, 0), "cut_sandstone");
            b.set(f.at(0, 2, 0), "orange_terracotta");
            b.set(f.at(0, 3, 0), "torch[torch_facing_direction=top]");
        }
        Theme::Snowy => {
            b.fill(f.at(0, 1, 0), f.at(0, 2, 0), "stripped_spruce_log");
            b.set(f.at(0, 3, 0), "lantern[hanging=0]");
        }
        _ => {
            b.set(f.at(0, 1, 0), s.fence);
            b.set(f.at(0, 2, 0), s.fence);
            b.set(f.at(0, 3, 0), "lantern[hanging=0]");
        }
    }
}

/// Petit décor de rue : bottes de foin, citrouilles, baies, fleurs.
pub(super) fn decoration(b: &mut Builder, f: Frame, s: &Style, rng: &mut Rng) {
    for lx in 0..3 {
        for lz in 0..3 {
            let p = f.at(lx, 0, lz);
            let top = b.top(p.0, p.2);
            if top < p.1 - 1 || top > p.1 + 1 || rng.below(3) == 0 {
                continue;
            }
            let item = match (s.theme, rng.below(3)) {
                (Theme::Taiga, 0) => "sweet_berry_bush[growth=3]",
                (Theme::Taiga | Theme::Snowy, _) => "pumpkin[minecraft:cardinal_direction=south]",
                (Theme::Desert, 0) => "cactus",
                (Theme::Desert, _) => "hay_block[pillar_axis=y]",
                (_, 0) => "poppy",
                (_, 1) => "dandelion",
                _ => "hay_block[pillar_axis=y]",
            };
            b.set((p.0, top + 1, p.2), item);
        }
    }
}
