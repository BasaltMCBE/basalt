//! Structures assemblées avec les plans officiels du jeu (voir `templates`).

use super::*;

// --- Plans officiels ---------------------------------------------------------------------

/// Construit une structure avec les plans du jeu. Faux si cette sorte n'en a pas (ou si le
/// lieu ne convient pas : rien n'est alors construit, comme avec les plans faits à la main).
pub(super) fn official(
    b: &mut Builder,
    t: &Templates,
    rng: &mut Rng,
    kind: Kind,
    sx: i32,
    sz: i32,
) -> bool {
    let (x, z) = (sx * 16 + 8, sz * 16 + 8);
    match kind {
        Kind::Village => {
            let Some(style) = Style::for_biome(b.biome(x, z)) else {
                return true;
            };
            let theme = match style.theme {
                Theme::Plains => "plains",
                Theme::Desert => "desert",
                Theme::Savanna => "savanna",
                Theme::Taiga => "taiga",
                Theme::Snowy => "snowy",
            };
            // Pas de village dans l'eau
            if b.top(x, z) <= SEA_LEVEL {
                return true;
            }
            let Some(start) = pick_plan(&t.pool(&format!("village/{}/town_centers", theme)), rng)
            else {
                return false;
            };
            let rot = rng.below(4) as u8;
            let y = ground(b, x, z);
            let terminators = format!("village/{}/terminators", theme);
            let rules = Rules {
                depth: 6,
                reach: 80,
                follows_ground: &|pool| {
                    pool.ends_with("/streets") || pool.ends_with("/terminators")
                },
                fallback: &|pool| pool.ends_with("/streets").then(|| terminators.clone()),
                empty_chance: &|pool| {
                    if pool.ends_with("/houses") {
                        0.15
                    } else if pool.ends_with("/decor") {
                        0.7
                    } else if pool.ends_with("/streets")
                        || pool.ends_with("/town_centers")
                        || pool.ends_with("/well_bottoms")
                    {
                        0.0
                    } else {
                        // Animaux, chats, villageois, arbres : pas de blocs à poser
                        1.0
                    }
                },
                max_drop: Some((4, 6)),
            };
            let layout = t.assemble(start, rot, (x, z), y, &rules, rng, &mut |x, z| {
                (ground(b, x, z), b.top(x, z))
            });
            let under = if style.theme == Theme::Desert {
                "sandstone"
            } else {
                "dirt"
            };
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: Some(under),
                    air: true,
                    planks: Some(style.planks),
                    clear_trees: true,
                    archaeology: false,
                    carve: false,
                    integrity: 1.0,
                    markers: no_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::PillagerOutpost => {
            let Some((x, y, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            let tower = if rng.below(4) == 0 {
                "pillageroutpost/watchtower_overgrown"
            } else {
                "pillageroutpost/watchtower"
            };
            let Some(tower) = t.get(tower) else {
                return false;
            };
            let rules = Rules {
                depth: 0,
                reach: 40,
                follows_ground: &|_| false,
                fallback: &|_| None,
                empty_chance: &|_| 1.0,
                max_drop: None,
            };
            let mut layout = t.assemble(
                tower,
                rng.below(4) as u8,
                (x, z),
                y - 1,
                &rules,
                rng,
                &mut |x, z| (ground(b, x, z), b.top(x, z)),
            );
            // Tentes, cages, rondins et cibles autour de la tour, posés sur le sol
            let features = t.pool("pillager_outpost/features");
            for _ in 0..(3 + rng.below(3)) {
                let Some(f) = pick_plan(&features, rng) else {
                    break;
                };
                let angle = rng.unit() * std::f64::consts::TAU;
                let dist = 13.0 + rng.unit() * 8.0;
                let (fx, fz) = (
                    x + (angle.cos() * dist) as i32,
                    z + (angle.sin() * dist) as i32,
                );
                let fy = ground(b, fx, fz) + 1;
                let piece = t.assemble(
                    f,
                    rng.below(4) as u8,
                    (fx, fz),
                    fy,
                    &rules,
                    rng,
                    &mut |x, z| (ground(b, x, z), b.top(x, z)),
                );
                if piece
                    .pieces
                    .iter()
                    .all(|p| layout.pieces.iter().all(|q| !overlap(&p.bbox, &q.bbox)))
                {
                    layout.pieces.extend(piece.pieces);
                }
            }
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: Some("dirt"),
                    air: true,
                    planks: None,
                    clear_trees: true,
                    archaeology: false,
                    carve: false,
                    integrity: 1.0,
                    markers: no_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::AncientCity => {
            if placed(b.v, kind, sx, sz).is_none() {
                return true;
            }
            let Some(start) = pick_plan(&t.pool("ancient_city/city_center"), rng) else {
                return false;
            };
            let rot = rng.below(4) as u8;
            // Le point d'ancrage du centre est à y = -27, comme dans le jeu
            let anchor = start.anchor_y("minecraft:city_anchor").unwrap_or(24);
            let rules = Rules {
                depth: 7,
                reach: 116,
                follows_ground: &|_| false,
                fallback: &|_| None,
                empty_chance: &|_| 0.0,
                max_drop: None,
            };
            let layout = t.assemble(
                start,
                rot,
                (x, z),
                -27 - anchor,
                &rules,
                rng,
                &mut |x, z| (ground(b, x, z), b.top(x, z)),
            );
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: true,
                    planks: None,
                    clear_trees: false,
                    archaeology: false,
                    carve: true,
                    integrity: 1.0,
                    markers: no_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::TrailRuins => {
            if placed(b.v, kind, sx, sz).is_none() {
                return true;
            }
            let Some(start) = pick_plan(&t.pool("trail_ruins/tower"), rng) else {
                return false;
            };
            let rot = rng.below(4) as u8;
            // Enfouies : le bas de la tour est 15 blocs sous la surface
            let y = ground(b, x, z) - 15;
            let rules = Rules {
                depth: 7,
                reach: 80,
                follows_ground: &|_| false,
                fallback: &|_| None,
                empty_chance: &|_| 0.0,
                max_drop: None,
            };
            let layout = t.assemble(start, rot, (x, z), y, &rules, rng, &mut |x, z| {
                (ground(b, x, z), b.top(x, z))
            });
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: false,
                    planks: None,
                    clear_trees: false,
                    archaeology: true,
                    carve: false,
                    integrity: 1.0,
                    markers: no_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::Shipwreck => {
            let Some((x, _, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            let beached = matches!(b.biome(x, z), B::Beach | B::SnowyBeach);
            // Échouée : jamais à l'envers
            let list: Vec<_> = t
                .pool("shipwreck")
                .into_iter()
                .filter(|p| !beached || !p.path.contains("upsidedown"))
                .collect();
            let Some(ship) = pick_plan(&list, rng) else {
                return false;
            };
            let rot = rng.below(4) as u8;
            let (sx_, _, sz_) = ship.size();
            let (w, d) = if rot & 1 == 1 { (sz_, sx_) } else { (sx_, sz_) };
            // Hauteur du fond sous la coque : moyenne au large, plus basse échouée (à demi
            // enfouie), comme le jeu
            let mut floors = Vec::new();
            for dx in [-w / 2, 0, w / 2 - 1] {
                for dz in [-d / 2, 0, d / 2 - 1] {
                    floors.push(b.top(x + dx, z + dz));
                }
            }
            let y = if beached {
                floors.iter().min().copied().unwrap_or(SEA_LEVEL) + 1
                    - ship.size().1 / 2
                    - rng.below(3) as i32
            } else {
                floors.iter().sum::<i32>() / floors.len() as i32 + 1
            };
            let layout = single(t, ship, rot, (x, z), y, rng, b);
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: false,
                    planks: None,
                    clear_trees: false,
                    archaeology: false,
                    carve: false,
                    integrity: 1.0,
                    markers: shipwreck_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::OceanRuin => {
            let Some((x, _, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            let warm = matches!(
                b.biome(x, z),
                B::WarmOcean | B::LukewarmOcean | B::DeepLukewarmOcean
            );
            let all = t.pool("ruin");
            let name = |p: &str| p.rsplit('/').next().unwrap_or("").to_string();
            let of = |big: bool| -> Vec<_> {
                all.iter()
                    .filter(|p| {
                        let n = name(&p.path);
                        n.starts_with("big_") == big && n.contains("warm") == warm
                    })
                    .cloned()
                    .collect()
            };
            let big = rng.below(10) < 3;
            let Some(main) = pick_plan(&of(big), rng) else {
                return false;
            };
            let mut layout = single(
                t,
                main,
                rng.below(4) as u8,
                (x, z),
                ruin_floor(b, x, z),
                rng,
                b,
            );
            let integrity = if big { 0.9 } else { 0.8 };
            // Autour d'une grande ruine, souvent quelques petites (un hameau englouti)
            if big && rng.below(10) < 9 {
                let small = of(false);
                for _ in 0..(4 + rng.below(5)) {
                    let Some(r) = pick_plan(&small, rng) else {
                        break;
                    };
                    let angle = rng.unit() * std::f64::consts::TAU;
                    let dist = 14.0 + rng.unit() * 14.0;
                    let (rx, rz) = (
                        x + (angle.cos() * dist) as i32,
                        z + (angle.sin() * dist) as i32,
                    );
                    let piece = single(
                        t,
                        r,
                        rng.below(4) as u8,
                        (rx, rz),
                        ruin_floor(b, rx, rz),
                        rng,
                        b,
                    );
                    if piece
                        .pieces
                        .iter()
                        .all(|p| layout.pieces.iter().all(|q| !overlap(&p.bbox, &q.bbox)))
                    {
                        layout.pieces.extend(piece.pieces);
                    }
                }
            }
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: false,
                    planks: None,
                    clear_trees: false,
                    archaeology: true,
                    carve: false,
                    integrity,
                    markers: ruin_markers,
                    slopes: true,
                },
            );
            true
        }
        Kind::Igloo => {
            let Some((x, y, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            igloo(b, t, rng, x, y - 1, z)
        }
        Kind::RuinedPortal => {
            let Some((x, y, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            let all = t.pool("ruined_portal");
            let giant = rng.below(20) == 0;
            let list: Vec<_> = all
                .iter()
                .filter(|p| p.path.contains("giant") == giant)
                .cloned()
                .collect();
            let Some(portal) = pick_plan(&list, rng) else {
                return false;
            };
            // Souvent un peu enfoui
            let y = y - rng.below(3) as i32;
            let layout = single(t, portal, rng.below(4) as u8, (x, z), y, rng, b);
            ruined_portal_ground(b, rng, &layout);
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: false,
                    planks: None,
                    clear_trees: true,
                    archaeology: false,
                    carve: false,
                    integrity: 1.0,
                    markers: no_markers,
                    slopes: true,
                },
            );
            weather_portal(b, rng, &layout);
            true
        }
        Kind::Mansion => {
            let Some((x, y, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            mansion(b, t, rng, x, y, z)
        }
        Kind::Fossil => {
            let Some((x, y, z)) = placed(b.v, kind, sx, sz) else {
                return true;
            };
            let Some(f) = pick_plan(&t.pool("fossils"), rng) else {
                return false;
            };
            let layout = single(
                t,
                f,
                rng.below(4) as u8,
                (x, z),
                y - rng.below(6) as i32,
                rng,
                b,
            );
            place_layout(
                b,
                rng,
                &layout,
                Placing {
                    under: None,
                    air: false,
                    planks: None,
                    clear_trees: false,
                    archaeology: false,
                    carve: false,
                    integrity: 0.9,
                    markers: no_markers,
                    slopes: true,
                },
            );
            true
        }
        _ => false,
    }
}

/// Une pièce seule (sans jigsaw), centrée sur (x, z), le bas à `y`.
pub(super) fn single(
    t: &Templates,
    piece: std::sync::Arc<crate::world::templates::Template>,
    rot: u8,
    (x, z): (i32, i32),
    y: i32,
    rng: &mut Rng,
    b: &mut Builder,
) -> Layout {
    let rules = Rules {
        depth: 0,
        reach: 64,
        follows_ground: &|_| false,
        fallback: &|_| None,
        empty_chance: &|_| 1.0,
        max_drop: None,
    };
    t.assemble(piece, rot, (x, z), y, &rules, rng, &mut |x, z| {
        (ground(b, x, z), b.top(x, z))
    })
}

/// Fond de l'océan sous une ruine : le plus bas autour du centre (la ruine s'y enfonce).
pub(super) fn ruin_floor(b: &mut Builder, x: i32, z: i32) -> i32 {
    [(0, 0), (-4, -4), (4, -4), (-4, 4), (4, 4)]
        .iter()
        .map(|(dx, dz)| b.top(x + dx, z + dz))
        .min()
        .unwrap_or(SEA_LEVEL - 10)
}

/// Repères des épaves : le coffre est sous le repère.
pub(super) fn shipwreck_markers(m: &str) -> Option<(i32, Loot, bool)> {
    match m {
        "supplyChest" => Some((-1, Loot::ShipwreckSupply, false)),
        "treasureChest" => Some((-1, Loot::ShipwreckTreasure, false)),
        "mapChest" => Some((-1, Loot::ShipwreckMap, false)),
        _ => None,
    }
}

/// Repères des ruines océaniques : un coffre à poser à leur place.
pub(super) fn ruin_markers(m: &str) -> Option<(i32, Loot, bool)> {
    (m == "chest").then_some((0, Loot::OceanRuin, true))
}

/// Repère du laboratoire de l'igloo : le coffre est sous le repère.
pub(super) fn igloo_markers(m: &str) -> Option<(i32, Loot, bool)> {
    (m == "chest").then_some((-1, Loot::Igloo, false))
}

/// Igloo : la hutte de neige, et une fois sur deux une trappe, une échelle de 4 à 11
/// tronçons et le laboratoire caché dessous (décalages du jeu).
pub(super) fn igloo(b: &mut Builder, t: &Templates, rng: &mut Rng, x: i32, y: i32, z: i32) -> bool {
    let cellar = rng.below(2) == 0;
    let top = if cellar {
        "igloo/igloo_top_trapdoor"
    } else {
        "igloo/igloo_top_no_trapdoor"
    };
    let (Some(top), Some(ladder), Some(lab)) = (
        t.get(top),
        t.get("igloo/igloo_middle"),
        t.get("igloo/igloo_bottom"),
    ) else {
        return false;
    };
    let rot = rng.below(4) as u8;
    // (plan, coin dans le repère de la hutte non tournée)
    let mut parts = vec![(top.clone(), (0, 0, 0))];
    if cellar {
        let depth = 4 + rng.below(8) as i32;
        for j in 0..depth - 1 {
            parts.push((ladder.clone(), (2, -3 - 3 * j, 4)));
        }
        parts.push((lab, (0, -3 - 3 * depth, -2)));
    }
    // Le tout tourne d'un bloc autour du coin de la hutte, placée au centre de l'emplacement
    let turn = |(px, pz): (i32, i32)| match rot & 3 {
        0 => (px, pz),
        1 => (-pz, px),
        2 => (-px, -pz),
        _ => (pz, -px),
    };
    let (ox, oz) = (x - 3, z - 4);
    let mut layout = Layout::default();
    for (tpl, (dx, dy, dz)) in parts {
        let (sx, sy, sz) = tpl.size();
        let corners = [(0, 0), (sx - 1, 0), (0, sz - 1), (sx - 1, sz - 1)].map(turn);
        let (mx, mz) = (
            corners.iter().map(|c| c.0).min().unwrap_or(0),
            corners.iter().map(|c| c.1).min().unwrap_or(0),
        );
        let (rx, rz) = turn((dx, dz));
        let at = (ox + rx + mx, y + dy, oz + rz + mz);
        let (w, d) = if rot & 1 == 1 { (sz, sx) } else { (sx, sz) };
        let bbox = crate::world::templates::Box3 {
            min: at,
            max: (at.0 + w - 1, at.1 + sy - 1, at.2 + d - 1),
        };
        layout.pieces.push(crate::world::templates::Piece {
            template: tpl,
            rot,
            at,
            follows_ground: false,
            bbox,
            ground_delta: 1,
        });
    }
    place_layout(
        b,
        rng,
        &layout,
        Placing {
            under: Some("dirt"),
            air: true,
            planks: None,
            clear_trees: true,
            archaeology: false,
            carve: false,
            integrity: 1.0,
            markers: igloo_markers,
            slopes: false,
        },
    );
    true
}

/// Sol d'un portail en ruine : une plaque de netherrack et de magma autour, qui s'effiloche
/// vers l'extérieur.
pub(super) fn ruined_portal_ground(b: &mut Builder, rng: &mut Rng, layout: &Layout) {
    let Some(p) = layout.pieces.first() else {
        return;
    };
    let (netherrack, magma) = (b.id("netherrack"), b.id("magma"));
    let (lo, hi) = (p.bbox.min, p.bbox.max);
    let (cx, cz) = ((lo.0 + hi.0) as f64 / 2.0, (lo.2 + hi.2) as f64 / 2.0);
    let radius = ((hi.0 - lo.0).max(hi.2 - lo.2) as f64 / 2.0 + 3.0).max(5.0);
    for x in lo.0 - 4..=hi.0 + 4 {
        for z in lo.2 - 4..=hi.2 + 4 {
            let d = ((x as f64 - cx).powi(2) + (z as f64 - cz).powi(2)).sqrt() / radius;
            if d > 1.0 || rng.unit() < d * d {
                continue;
            }
            let g = b.top(x, z);
            b.put(
                (x, g, z),
                if rng.below(12) == 0 {
                    magma
                } else {
                    netherrack
                },
            );
        }
    }
}

/// Portail en ruine : une partie de l'obsidienne devient de l'obsidienne pleureuse.
pub(super) fn weather_portal(b: &mut Builder, rng: &mut Rng, layout: &Layout) {
    let (obsidian, crying) = (b.id("obsidian"), b.id("crying_obsidian"));
    for p in &layout.pieces {
        for (rel, state) in p.template.blocks(p.rot) {
            if state == obsidian && rng.below(7) == 0 {
                b.put((p.at.0 + rel.0, p.at.1 + rel.1, p.at.2 + rel.2), crying);
            }
        }
    }
}

/// Hauteur du sol, l'eau comptant comme sol (une rue passe sur l'eau en pont de planches).
pub(super) fn ground(b: &mut Builder, x: i32, z: i32) -> i32 {
    b.top(x, z).max(SEA_LEVEL)
}

pub(super) fn overlap(
    a: &crate::world::templates::Box3,
    c: &crate::world::templates::Box3,
) -> bool {
    a.min.0 <= c.max.0 && a.max.0 >= c.min.0 && a.min.2 <= c.max.2 && a.max.2 >= c.min.2
}

/// Façon de poser les pièces d'un assemblage.
pub(super) struct Placing {
    /// Remblai sous les pièces rigides, jusqu'au sol
    under: Option<&'static str>,
    /// Poser l'air des plans (qui creuse le terrain) ; sinon les pièces restent enfouies
    air: bool,
    /// Planches qui remplacent les chemins posés sur l'eau
    planks: Option<&'static str>,
    /// Abattre les arbres qui poussent dans la structure
    clear_trees: bool,
    /// Ruines de piste : une partie du gravier devient du gravier suspect
    archaeology: bool,
    /// Cité antique : le volume de chaque pièce est d'abord vidé (la grande caverne)
    carve: bool,
    /// Part des blocs posés (les ruines sont incomplètes) ; les coffres restent toujours
    integrity: f64,
    /// Repères des plans : (décalage vertical du coffre, butin, coffre à poser) ou rien
    markers: fn(&str) -> Option<(i32, Loot, bool)>,
    /// Le relief épouse la base des pièces rigides (avec `under`), comme dans le jeu
    slopes: bool,
}

pub(super) fn no_markers(_: &str) -> Option<(i32, Loot, bool)> {
    None
}

/// Pose les pièces d'un assemblage dans le chantier.
pub(super) fn place_layout(b: &mut Builder, rng: &mut Rng, layout: &Layout, how: Placing) {
    let air = b.p.air;
    let path = b.id("grass_path");
    let gravel = b.p.gravel;
    let suspicious = b.id("suspicious_gravel");
    let suspicious_sand = b.id("suspicious_sand");
    let (grass, dirt) = (b.p.grass, b.p.dirt);
    let sand = b.p.sand;
    let planks = how.planks.map(|n| b.id(n));
    // Cité antique : la caverne. Le volume de chaque pièce est vidé, et ses bords rongés
    // irrégulièrement sur quelques blocs, pour des parois de grotte plutôt que des murs droits
    let mut floors: Vec<(i32, i32, i32)> = Vec::new();
    if how.carve {
        let seed = b.v.seed();
        for piece in &layout.pieces {
            let (lo, hi) = (piece.bbox.min, piece.bbox.max);
            const M: i32 = 5;
            for x in lo.0 - M..=hi.0 + M {
                for z in lo.2 - M..=hi.2 + M {
                    let dx = (lo.0 - x).max(x - hi.0).max(0);
                    let dz = (lo.2 - z).max(z - hi.2).max(0);
                    let dh = ((dx * dx + dz * dz) as f64).sqrt();
                    let mut lowest = None;
                    for y in lo.1..=hi.1 + M {
                        let dv = (y - hi.1).max(0) as f64;
                        let d = (dh * dh + dv * dv).sqrt();
                        // Profondeur rongée : de 1 à 5 blocs selon un bruit lisse
                        if d == 0.0 || d < 1.0 + 4.0 * soft_noise(seed, x, y, z) {
                            b.put((x, y, z), air);
                            lowest.get_or_insert(y);
                        }
                    }
                    // Sol naturel de la caverne, autour des pièces
                    if dh > 0.0 && lowest == Some(lo.1) {
                        floors.push((x, lo.1 - 1, z));
                    }
                }
            }
        }
    }
    // Comme dans le jeu : le relief s'adapte d'abord à la base des pièces rigides (maisons),
    // puis les pièces qui suivent le sol (rues) sont posées sur ce relief adapté
    if how.slopes && how.under.is_some() {
        for piece in layout.pieces.iter().filter(|p| !p.follows_ground) {
            let (lo, hi) = (piece.bbox.min, piece.bbox.max);
            // (dernier bloc plein sous la pièce : sa couche du bas si elle est le sol, sinon
            // le bloc du dessous)
            b.pads.push(crate::world::vanilla::Pad {
                min: (lo.0, lo.2),
                max: (hi.0, hi.2),
                floor: lo.1 + piece.ground_delta - 1,
            });
        }
        b.tops.clear();
    }
    for piece in &layout.pieces {
        let (ax, ay, az) = piece.at;
        let mut columns: HashMap<(i32, i32), i32> = HashMap::new();
        // Coffres et repères : jamais retirés par l'usure
        let mut keep: std::collections::HashSet<(i32, i32, i32)> =
            piece.template.chests(piece.rot).map(|(p, _)| p).collect();
        for ((rx, ry, rz), m) in piece.template.markers(piece.rot) {
            if let Some((dy, loot, put_chest)) = (how.markers)(m) {
                let pos = (ax + rx, ay + ry + dy, az + rz);
                keep.insert((rx, ry + dy, rz));
                if put_chest {
                    b.chest(pos, D::N, loot);
                } else {
                    b.chests.push((pos, loot));
                }
            }
        }
        for ((rx, ry, rz), state) in piece.template.blocks(piece.rot) {
            let (x, z) = (ax + rx, az + rz);
            if state == air && !how.air {
                continue;
            }
            let y = if piece.follows_ground {
                let top = b.top(x, z);
                let g = top.max(SEA_LEVEL);
                // Chemin sur l'eau : un pont de planches
                let s = if top < SEA_LEVEL
                    && (state == path || state == grass || state == dirt)
                    && ry == 0
                {
                    planks.unwrap_or(state)
                } else {
                    state
                };
                b.put((x, g + ry, z), s);
                columns.entry((x, z)).or_insert(g + 1);
                continue;
            } else {
                ay + ry
            };
            if how.integrity < 1.0
                && state != air
                && !keep.contains(&(rx, ry, rz))
                && rng.unit() > how.integrity
            {
                continue;
            }
            let s = if how.archaeology && state == gravel && rng.below(6) == 0 {
                suspicious
            } else if how.archaeology && state == sand && rng.below(6) == 0 {
                suspicious_sand
            } else {
                state
            };
            b.put((x, y, z), s);
            if ry == 0 && state != air {
                if let Some(under) = how.under {
                    // Remblai jusqu'au sol (jamais suspendu dans le vide)
                    b.foundation((x, y, z), under);
                }
            }
            columns.entry((x, z)).or_insert(ay);
        }
        for ((rx, ry, rz), color) in piece.template.beds(piece.rot) {
            if !piece.follows_ground {
                b.beds.push(((ax + rx, ay + ry, az + rz), color));
            }
        }
        for ((rx, ry, rz), loot) in piece.template.chests(piece.rot) {
            if !piece.follows_ground {
                b.chests.push(((ax + rx, ay + ry, az + rz), loot_of(loot)));
            }
        }
        if how.clear_trees {
            for ((x, z), from) in columns {
                b.clear.push((x, z, from));
            }
            // Pas d'arbre dont le pied est sur la pièce ou tout près (sa couronne la toucherait)
            const M: i32 = 3;
            b.no_trees.push((
                piece.bbox.min.0 - M,
                piece.bbox.min.2 - M,
                piece.bbox.max.0 + M,
                piece.bbox.max.2 + M,
            ));
        }
    }
    for &((x, y, z), state, follows) in &layout.finals {
        if state == air && !how.air {
            continue;
        }
        let (y, state) = if follows {
            // Bout de chemin d'une rue posée sur l'eau : en planches aussi
            let top = b.top(x, z);
            let s = if top < SEA_LEVEL
                && y == 0
                && (state == path || state == grass || state == dirt)
            {
                planks.unwrap_or(state)
            } else {
                state
            };
            (top.max(SEA_LEVEL) + y, s)
        } else {
            (y, state)
        };
        b.put((x, y, z), state);
    }
    // Terre mise à nu : là où une pièce a creusé le terrain (l'air de son plan), la terre du
    // sous-sol restait apparente en plaques autour des maisons. Elle se couvre d'herbe.
    if how.under.map(|u| u != "sandstone").unwrap_or(false) && how.air {
        let dug: Vec<(i32, i32, i32)> = b
            .blocks
            .iter()
            .filter(|(_, s)| **s == air)
            .map(|(p, _)| *p)
            .collect();
        for (x, y, z) in dug {
            if b.blocks.contains_key(&(x, y - 1, z)) {
                continue;
            }
            let top = b.top(x, z);
            if top >= SEA_LEVEL && y - 1 < top && y > top - 3 {
                let cover = b.cover(x, z, grass);
                b.put((x, y - 1, z), cover);
            }
        }
        // … et la terre que les plans posent eux-mêmes à l'air libre (sous un point d'attache,
        // au pied d'un mur) : dans le jeu l'herbe la gagne vite ; ici elle ne pousse pas seule
        let bare: Vec<(i32, i32, i32)> = b
            .blocks
            .iter()
            .filter(|(_, s)| **s == dirt)
            .map(|(p, _)| *p)
            .collect();
        for (x, y, z) in bare {
            let open = match b.blocks.get(&(x, y + 1, z)) {
                Some(s) => *s == air,
                None => y + 1 > b.top(x, z),
            };
            if open && y >= SEA_LEVEL {
                let cover = b.cover(x, z, grass);
                b.put((x, y, z), cover);
            }
        }
    }
    if how.carve {
        sculk_patches(b, rng, layout, floors);
    }
}

/// Bruit lisse (0 à 1), grille de 5 blocs : bords de caverne irréguliers mais continus.
pub(super) fn soft_noise(seed: u64, x: i32, y: i32, z: i32) -> f64 {
    const S: i32 = 5;
    let (gx, gy, gz) = (x.div_euclid(S), y.div_euclid(S), z.div_euclid(S));
    let f = |v: i32| {
        let t = v.rem_euclid(S) as f64 / S as f64;
        t * t * (3.0 - 2.0 * t)
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    let at = |i: i32, j: i32, k: i32| {
        (mix(
            seed,
            (gx + i) as i64,
            (gy + j) as i64 * 1_000_003 + (gz + k) as i64,
            4_242,
        ) % 1000) as f64
            / 1000.0
    };
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let plane = |j: i32| {
        lerp(
            lerp(at(0, j, 0), at(1, j, 0), fx),
            lerp(at(0, j, 1), at(1, j, 1), fx),
            fz,
        )
    };
    lerp(plane(0), plane(1), fy)
}

/// Sculk de la cité antique : des plaques sur les sols (ceux des pièces et celui de la
/// caverne), avec des capteurs, des hurleurs qui appellent le Warden, et quelques
/// catalyseurs, comme les plaques de sculk que le jeu ajoute autour des cités.
pub(super) fn sculk_patches(
    b: &mut Builder,
    rng: &mut Rng,
    layout: &Layout,
    mut floors: Vec<(i32, i32, i32)>,
) {
    let air = b.p.air;
    // Sols des pièces : bloc de roche avec de l'air au-dessus
    let rock: Vec<u32> = [
        "deepslate",
        "cobbled_deepslate",
        "polished_deepslate",
        "deepslate_bricks",
        "deepslate_tiles",
        "cracked_deepslate_bricks",
        "cracked_deepslate_tiles",
        "smooth_basalt",
        "chiseled_deepslate",
    ]
    .iter()
    .filter_map(|n| b.p.named.get(*n).copied())
    .chain([b.p.deepslate])
    .collect();
    for (&(x, y, z), s) in &b.blocks {
        if rock.contains(s) && b.blocks.get(&(x, y + 1, z)) == Some(&air) {
            floors.push((x, y, z));
        }
    }
    if floors.is_empty() {
        return;
    }
    floors.sort_unstable();
    floors.dedup();
    let floor_set: std::collections::HashSet<(i32, i32, i32)> = floors.iter().copied().collect();
    let (sculk, sensor, shrieker, catalyst) = (
        b.id("sculk"),
        b.id("sculk_sensor"),
        b.id("sculk_shrieker[can_summon=1]"),
        b.id("sculk_catalyst"),
    );
    let patches = 12 + layout.pieces.len() as u32 * 2;
    for n in 0..patches {
        let (cx, cy, cz) = floors[rng.below(floors.len() as u32) as usize];
        let radius = 2 + rng.below(5) as i32;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx * dx + dz * dz > radius * radius || rng.below(5) == 0 {
                    continue;
                }
                // Le sol voisin peut être un peu plus haut ou plus bas
                for dy in -2..=2 {
                    let at = (cx + dx, cy + dy, cz + dz);
                    if !floor_set.contains(&at) {
                        continue;
                    }
                    b.put(at, sculk);
                    let above = (at.0, at.1 + 1, at.2);
                    match rng.below(70) {
                        0..=2 => b.put(above, sensor),
                        3 => b.put(above, shrieker),
                        _ => {}
                    }
                    break;
                }
            }
        }
        // Un catalyseur au cœur d'une plaque sur quatre
        if n % 4 == 0 {
            b.put((cx, cy + 1, cz), catalyst);
        }
    }
}

/// Table de butin du jeu -> butin de Basalt.
pub(super) fn loot_of(table: &str) -> Loot {
    if table.contains("pillager_outpost") {
        Loot::PillagerOutpost
    } else if table.contains("ancient_city") {
        Loot::AncientCity
    } else if table.contains("ruined_portal") {
        Loot::RuinedPortal
    } else {
        Loot::Village
    }
}
