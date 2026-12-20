//! Recherche des structures et des biomes (/locate).

use super::*;

// --- Recherche (/locate) ----------------------------------------------------------------

/// Ce que `/locate structure` sait trouver.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Village,
    DesertPyramid,
    JungleTemple,
    /// Pyramide du désert ou temple de la jungle, comme `temple` dans le jeu
    Temple,
    Mineshaft,
    PillagerOutpost,
    TrailRuins,
    TrialChambers,
    AncientCity,
    Shipwreck,
    OceanRuin,
    Igloo,
    RuinedPortal,
    Mansion,
    Stronghold,
    Monument,
    SwampHut,
    BuriedTreasure,
}

impl Target {
    /// Nom donné à la commande (ceux du jeu, et quelques variantes).
    pub fn parse(name: &str) -> Option<Target> {
        Some(
            match name
                .trim()
                .trim_start_matches("minecraft:")
                .to_ascii_lowercase()
                .as_str()
            {
                "village" => Target::Village,
                "desert_pyramid" | "desert_temple" | "pyramid" => Target::DesertPyramid,
                "jungle_temple" | "jungle_pyramid" => Target::JungleTemple,
                "temple" => Target::Temple,
                "mineshaft" => Target::Mineshaft,
                "pillager_outpost" | "outpost" => Target::PillagerOutpost,
                "trail_ruins" => Target::TrailRuins,
                "trial_chambers" | "trial_chamber" => Target::TrialChambers,
                "ancient_city" => Target::AncientCity,
                "shipwreck" => Target::Shipwreck,
                "ocean_ruin" | "ocean_ruins" => Target::OceanRuin,
                "igloo" => Target::Igloo,
                "ruined_portal" => Target::RuinedPortal,
                "mansion" | "woodland_mansion" => Target::Mansion,
                "monument" | "ocean_monument" => Target::Monument,
                "swamp_hut" | "witch_hut" => Target::SwampHut,
                "buried_treasure" => Target::BuriedTreasure,
                "stronghold" => Target::Stronghold,
                _ => return None,
            },
        )
    }

    /// « se trouve » ou « se trouvent », selon le nom.
    pub fn verb(self) -> &'static str {
        match self {
            Target::TrailRuins | Target::TrialChambers | Target::OceanRuin => "se trouvent",
            _ => "se trouve",
        }
    }

    /// Début de la réponse de `/locate`.
    pub fn label(self) -> &'static str {
        match self {
            Target::Village => "Le village le plus proche",
            Target::DesertPyramid => "La pyramide du désert la plus proche",
            Target::JungleTemple => "Le temple de la jungle le plus proche",
            Target::Temple => "Le temple le plus proche",
            Target::Mineshaft => "La mine abandonnée la plus proche",
            Target::PillagerOutpost => "L'avant-poste de pillards le plus proche",
            Target::TrailRuins => "Les ruines de piste les plus proches",
            Target::TrialChambers => "Les chambres des épreuves les plus proches",
            Target::AncientCity => "La cité antique la plus proche",
            Target::Shipwreck => "L'épave la plus proche",
            Target::OceanRuin => "Les ruines océaniques les plus proches",
            Target::Igloo => "L'igloo le plus proche",
            Target::RuinedPortal => "Le portail en ruine le plus proche",
            Target::Mansion => "Le manoir le plus proche",
            Target::Monument => "Le monument océanique le plus proche",
            Target::SwampHut => "La cabane de sorcière la plus proche",
            Target::BuriedTreasure => "Le trésor enfoui le plus proche",
            Target::Stronghold => "Le fort le plus proche",
        }
    }
}

/// Structures du jeu que la commande connaît mais que Basalt ne génère pas encore.
pub const NOT_GENERATED: [&str; 0] = [];

/// Cases d'une couronne carrée de rayon `r` autour de l'origine.
pub(super) fn ring(r: i32) -> impl Iterator<Item = (i32, i32)> {
    (-r..=r)
        .flat_map(move |dx| (-r..=r).map(move |dz| (dx, dz)))
        .filter(move |(dx, dz)| dx.abs().max(dz.abs()) == r)
}

/// La structure de cette sorte est-elle bien générée à cet emplacement de départ ?
/// Renvoie sa position (bloc) — mêmes règles que `build`.
pub(super) fn placed(v: &Vanilla, kind: Kind, sx: i32, sz: i32) -> Option<(i32, i32, i32)> {
    let (x, z) = (sx * 16 + 8, sz * 16 + 8);
    // Le biome d'abord (rapide), la hauteur du sol seulement s'il convient
    let biome = v.surface_biome_at(x, z);
    match kind {
        // Le fort : sous terre, à 35 blocs sous la surface (entre -40 et 20) ; rend le centre
        // de l'anneau de son portail
        Kind::Stronghold => {
            let y = (v.surface(x, z).0 - 35).clamp(-40, 20);
            Some((x + 25, y + 4, z))
        }
        Kind::Village => {
            Style::for_biome(biome)?;
            let top = v.surface(x, z).0;
            // Pas de village au bord d'une falaise : la place du centre doit être à peu près plane
            let around: Vec<i32> = [(-8, -8), (8, -8), (-8, 8), (8, 8)]
                .iter()
                .map(|(dx, dz)| v.surface(x + dx, z + dz).0)
                .collect();
            let flat = around.iter().all(|h| (h - top).abs() <= 6);
            (flat && top > SEA_LEVEL && top <= SEA_LEVEL + 60).then_some((x, top + 1, z))
        }
        Kind::DesertPyramid => {
            if biome != B::Desert {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top + 1, z))
        }
        Kind::JungleTemple => {
            if !matches!(biome, B::Jungle | B::BambooJungle) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top + 1, z))
        }
        Kind::Mineshaft => {
            let top = v.surface(x, z).0;
            let highest = (top - 20).min(30);
            if highest < -40 {
                return None;
            }
            // Même tirage que `mineshaft` : la hauteur de la salle de départ
            let mut rng = Rng::new(mix(v.seed(), sx as i64, sz as i64, 31_337 + kind as u64));
            Some((x, -40 + rng.below((highest + 40) as u32 + 1) as i32, z))
        }
        Kind::PillagerOutpost => {
            // Un emplacement sur cinq, comme le jeu, et jamais à moins de 10 chunks d'un village
            if !mix(v.seed(), sx as i64, sz as i64, 165_745_297).is_multiple_of(5)
                || !outpost_biome(biome)
            {
                return None;
            }
            let (rx0, rz0) = (sx.div_euclid(34), sz.div_euclid(34));
            for rx in rx0 - 1..=rx0 + 1 {
                for rz in rz0 - 1..=rz0 + 1 {
                    let (vx, vz) = grid_start(v.seed(), rx, rz, 34, 8, 10_387_312);
                    if (vx - sx).abs() <= 10
                        && (vz - sz).abs() <= 10
                        && Style::for_biome(v.surface_biome_at(vx * 16 + 8, vz * 16 + 8)).is_some()
                    {
                        return None;
                    }
                }
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL && top < SEA_LEVEL + 90).then_some((x, top + 1, z))
        }
        Kind::TrailRuins => {
            if !trail_ruins_biome(biome) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top - 9, z))
        }
        Kind::TrialChambers => {
            if v.deep_dark_at(x, z) {
                return None;
            }
            let mut rng = Rng::new(mix(v.seed(), sx as i64, sz as i64, 94_251_328));
            let y = -40 + rng.below(21) as i32;
            // Assez de roche au-dessus
            (v.surface(x, z).0 > y + 30).then_some((x, y, z))
        }
        Kind::AncientCity => {
            (v.deep_dark_at(x, z) && v.surface(x, z).0 > -10).then_some((x, -50, z))
        }
        // Épave : au fond de l'océan, ou échouée sur une plage
        Kind::Shipwreck => {
            if !biome.ocean() && !matches!(biome, B::Beach | B::SnowyBeach) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top < SEA_LEVEL + 3).then_some((x, top + 1, z))
        }
        Kind::OceanRuin => {
            if !biome.ocean() {
                return None;
            }
            let top = v.surface(x, z).0;
            (top < SEA_LEVEL - 3).then_some((x, top + 1, z))
        }
        Kind::Igloo => {
            if !matches!(biome, B::SnowyPlains | B::SnowyTaiga | B::SnowySlopes) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top + 1, z))
        }
        Kind::RuinedPortal => {
            if biome.ocean() || matches!(biome, B::River | B::FrozenRiver) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top + 1, z))
        }
        // Manoir : forêt sombre (ou jardin pâle), sur le point le plus bas de son emprise
        Kind::Mansion => {
            if !matches!(biome, B::DarkForest | B::PaleGarden) {
                return None;
            }
            let low = [(-16, -16), (16, -16), (-16, 16), (16, 16), (0, 0)]
                .iter()
                .map(|(dx, dz)| v.surface(x + dx, z + dz).0)
                .min()
                .unwrap_or(0);
            (low > SEA_LEVEL).then_some((x, low + 1, z))
        }
        Kind::Fossil => {
            if !matches!(biome, B::Desert | B::Swamp | B::MangroveSwamp) {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top - 15, z))
        }
        // Monument : au milieu d'un océan profond, entouré d'océan sur 29 blocs
        Kind::Monument => {
            if !matches!(
                biome,
                B::DeepOcean | B::DeepColdOcean | B::DeepLukewarmOcean | B::DeepFrozenOcean
            ) {
                return None;
            }
            let wet = [
                (-29, -29),
                (29, -29),
                (-29, 29),
                (29, 29),
                (0, -29),
                (0, 29),
                (-29, 0),
                (29, 0),
            ]
            .iter()
            .all(|(dx, dz)| v.surface_biome_at(x + dx, z + dz).ocean());
            let top = v.surface(x, z).0;
            (wet && top < SEA_LEVEL - 20).then_some((x, SEA_LEVEL - 23, z))
        }
        Kind::SwampHut => {
            if biome != B::Swamp {
                return None;
            }
            let top = v.surface(x, z).0;
            Some((x, top.max(SEA_LEVEL) + 3, z))
        }
        // Le trésor : au point (9, 9) du chunk, sous le sable d'une plage
        Kind::BuriedTreasure => {
            let (tx, tz) = (sx * 16 + 9, sz * 16 + 9);
            if !matches!(v.surface_biome_at(tx, tz), B::Beach | B::SnowyBeach) {
                return None;
            }
            let top = v.surface(tx, tz).0;
            Some((tx, top - 2, tz))
        }
        Kind::DesertWell => {
            if biome != B::Desert {
                return None;
            }
            let top = v.surface(x, z).0;
            (top > SEA_LEVEL).then_some((x, top, z))
        }
        // Donjon : sous terre, à une hauteur tirée au hasard, loin sous la surface
        Kind::Dungeon => {
            let top = v.surface(x, z).0;
            let mut rng = Rng::new(mix(v.seed(), sx as i64, sz as i64, 77_006));
            let y = -56 + rng.below(110) as i32;
            (y < top - 12).then_some((x - 2 + rng.below(5) as i32, y, z - 2 + rng.below(5) as i32))
        }
    }
}

/// Structure de cette sorte la plus proche de (`x`, `z`), dans un rayon d'environ 10 000
/// blocs. Renvoie sa position (bloc).
pub fn locate(v: &Vanilla, what: Target, x: i32, z: i32) -> Option<(i32, i32, i32)> {
    let kinds: &[Kind] = match what {
        Target::Village => &[Kind::Village],
        Target::DesertPyramid => &[Kind::DesertPyramid],
        Target::JungleTemple => &[Kind::JungleTemple],
        Target::Temple => &[Kind::DesertPyramid, Kind::JungleTemple],
        Target::Mineshaft => &[Kind::Mineshaft],
        Target::PillagerOutpost => &[Kind::PillagerOutpost],
        Target::TrailRuins => &[Kind::TrailRuins],
        Target::TrialChambers => &[Kind::TrialChambers],
        Target::AncientCity => &[Kind::AncientCity],
        Target::Shipwreck => &[Kind::Shipwreck],
        Target::OceanRuin => &[Kind::OceanRuin],
        Target::Igloo => &[Kind::Igloo],
        Target::RuinedPortal => &[Kind::RuinedPortal],
        Target::Mansion => &[Kind::Mansion],
        Target::Monument => &[Kind::Monument],
        Target::SwampHut => &[Kind::SwampHut],
        Target::BuriedTreasure => &[Kind::BuriedTreasure],
        Target::Stronghold => {
            let dist = |&&(sx, sz): &&(i32, i32)| {
                ((sx * 16 + 8 - x) as i64).pow(2) + ((sz * 16 + 8 - z) as i64).pow(2)
            };
            let &(sx, sz) = strongholds(v, &v.structures).iter().min_by_key(dist)?;
            return placed(v, Kind::Stronghold, sx, sz);
        }
    };
    let dist = |p: &(i32, i32, i32)| ((p.0 - x) as i64).pow(2) + ((p.2 - z) as i64).pow(2);
    let mut best: Option<(i32, i32, i32)> = None;
    for kind in kinds {
        // (espacement de la grille en chunks, séparation, sel ; 1 pour les mines : chaque chunk)
        let (spacing, separation, salt) = GRID
            .iter()
            .find(|g| g.0 == *kind)
            .map(|g| (g.1, g.2, g.3))
            .unwrap_or((1, 0, 0));
        let rings = (10_000 / (spacing * 16)).clamp(20, 640);
        let (rx0, rz0) = ((x >> 4).div_euclid(spacing), (z >> 4).div_euclid(spacing));
        let mut found_at = None;
        for r in 0..=rings {
            // Une couronne de plus après la première trouvaille : elle peut cacher plus près
            if matches!(found_at, Some(f) if r > f + 1) {
                break;
            }
            for (dx, dz) in ring(r) {
                let (rx, rz) = (rx0 + dx, rz0 + dz);
                let (sx, sz) = if *kind == Kind::Mineshaft {
                    if mix(v.seed(), rx as i64, rz as i64, 77_001) % 1000 >= 4 {
                        continue;
                    }
                    (rx, rz)
                } else if *kind == Kind::BuriedTreasure {
                    if !mix(v.seed(), rx as i64, rz as i64, 77_003).is_multiple_of(100) {
                        continue;
                    }
                    (rx, rz)
                } else {
                    grid_start(v.seed(), rx, rz, spacing, separation, salt)
                };
                if let Some(p) = placed(v, *kind, sx, sz) {
                    found_at.get_or_insert(r);
                    if best.map(|b| dist(&p) < dist(&b)).unwrap_or(true) {
                        best = Some(p);
                    }
                }
            }
        }
    }
    best
}

/// Colonne la plus proche de (`x`, `z`) où ce biome est en surface, dans un rayon d'environ
/// 6 400 blocs (un point tous les 32 blocs, comme le jeu).
pub fn locate_biome(v: &Vanilla, biome: B, x: i32, z: i32) -> Option<(i32, i32, i32)> {
    const STEP: i32 = 32;
    let mut best: Option<(i64, i32, i32)> = None;
    let mut found_at = None;
    for r in 0..=200 {
        if matches!(found_at, Some(f) if r > f + 1) {
            break;
        }
        for (dx, dz) in ring(r) {
            let (px, pz) = (x + dx * STEP, z + dz * STEP);
            if v.surface_biome_at(px, pz) == biome {
                found_at.get_or_insert(r);
                let d = ((px - x) as i64).pow(2) + ((pz - z) as i64).pow(2);
                if best.map(|b| d < b.0).unwrap_or(true) {
                    best = Some((d, px, pz));
                }
            }
        }
    }
    best.map(|(_, px, pz)| (px, v.surface(px, pz).0 + 1, pz))
}
