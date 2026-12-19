//! Biomes du jeu et leur choix d'après le climat (températures, humidité, érosion…).

use super::*;

/// Biomes du jeu, avec leur identifiant Bedrock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(clippy::upper_case_acronyms)]
pub enum B {
    Ocean = 0,
    Plains = 1,
    Desert = 2,
    WindsweptHills = 3,
    Forest = 4,
    Taiga = 5,
    Swamp = 6,
    River = 7,
    FrozenRiver = 11,
    SnowyPlains = 12,
    MushroomFields = 14,
    Beach = 16,
    Jungle = 21,
    SparseJungle = 23,
    DeepOcean = 24,
    StonyShore = 25,
    SnowyBeach = 26,
    BirchForest = 27,
    DarkForest = 29,
    SnowyTaiga = 30,
    OldGrowthPineTaiga = 32,
    WindsweptForest = 34,
    Savanna = 35,
    SavannaPlateau = 36,
    Badlands = 37,
    WoodedBadlands = 38,
    WarmOcean = 40,
    LukewarmOcean = 42,
    DeepLukewarmOcean = 43,
    ColdOcean = 44,
    DeepColdOcean = 45,
    FrozenOcean = 46,
    DeepFrozenOcean = 47,
    BambooJungle = 48,
    SunflowerPlains = 129,
    WindsweptGravellyHills = 131,
    FlowerForest = 132,
    IceSpikes = 140,
    OldGrowthBirchForest = 155,
    OldGrowthSpruceTaiga = 160,
    WindsweptSavanna = 163,
    ErodedBadlands = 165,
    JaggedPeaks = 182,
    FrozenPeaks = 183,
    SnowySlopes = 184,
    Grove = 185,
    Meadow = 186,
    LushCaves = 187,
    DripstoneCaves = 188,
    StonyPeaks = 189,
    DeepDark = 190,
    MangroveSwamp = 191,
    CherryGrove = 192,
    PaleGarden = 193,
}

impl B {
    /// Identifiant du biome envoyé au client.
    pub fn id(self) -> u8 {
        self as u8
    }

    /// Biome sec : il n'y pleut jamais.
    pub fn rainless(self) -> bool {
        matches!(
            self,
            B::Desert
                | B::Savanna
                | B::SavannaPlateau
                | B::WindsweptSavanna
                | B::Badlands
                | B::WoodedBadlands
                | B::ErodedBadlands
        )
    }

    /// Biome où il neige (couche de neige au sol, eau gelée en surface).
    pub fn snowy(self) -> bool {
        matches!(
            self,
            B::SnowyPlains
                | B::SnowyTaiga
                | B::IceSpikes
                | B::SnowyBeach
                | B::Grove
                | B::SnowySlopes
                | B::JaggedPeaks
                | B::FrozenPeaks
                | B::FrozenRiver
                | B::FrozenOcean
                | B::DeepFrozenOcean
        )
    }

    /// Biomes océaniques et badlands (règles de surface particulières).
    pub(in crate::world) fn ocean(self) -> bool {
        matches!(
            self,
            B::Ocean
                | B::DeepOcean
                | B::WarmOcean
                | B::LukewarmOcean
                | B::DeepLukewarmOcean
                | B::ColdOcean
                | B::DeepColdOcean
                | B::FrozenOcean
                | B::DeepFrozenOcean
        )
    }

    pub(super) fn badlands(self) -> bool {
        matches!(self, B::Badlands | B::WoodedBadlands | B::ErodedBadlands)
    }
}

impl B {
    /// Tous les biomes, pour les recherches par nom (`/locate biome`).
    pub const ALL: [B; 54] = [
        B::Ocean,
        B::Plains,
        B::Desert,
        B::WindsweptHills,
        B::Forest,
        B::Taiga,
        B::Swamp,
        B::River,
        B::FrozenRiver,
        B::SnowyPlains,
        B::MushroomFields,
        B::Beach,
        B::Jungle,
        B::SparseJungle,
        B::DeepOcean,
        B::StonyShore,
        B::SnowyBeach,
        B::BirchForest,
        B::DarkForest,
        B::SnowyTaiga,
        B::OldGrowthPineTaiga,
        B::WindsweptForest,
        B::Savanna,
        B::SavannaPlateau,
        B::Badlands,
        B::WoodedBadlands,
        B::WarmOcean,
        B::LukewarmOcean,
        B::DeepLukewarmOcean,
        B::ColdOcean,
        B::DeepColdOcean,
        B::FrozenOcean,
        B::DeepFrozenOcean,
        B::BambooJungle,
        B::SunflowerPlains,
        B::WindsweptGravellyHills,
        B::FlowerForest,
        B::IceSpikes,
        B::OldGrowthBirchForest,
        B::OldGrowthSpruceTaiga,
        B::WindsweptSavanna,
        B::ErodedBadlands,
        B::JaggedPeaks,
        B::FrozenPeaks,
        B::SnowySlopes,
        B::Grove,
        B::Meadow,
        B::LushCaves,
        B::DripstoneCaves,
        B::StonyPeaks,
        B::DeepDark,
        B::MangroveSwamp,
        B::CherryGrove,
        B::PaleGarden,
    ];

    /// Nom du biome dans le jeu (« plains », « cherry_grove »…).
    pub fn name(self) -> &'static str {
        match self {
            B::Ocean => "ocean",
            B::Plains => "plains",
            B::Desert => "desert",
            B::WindsweptHills => "windswept_hills",
            B::Forest => "forest",
            B::Taiga => "taiga",
            B::Swamp => "swamp",
            B::River => "river",
            B::FrozenRiver => "frozen_river",
            B::SnowyPlains => "snowy_plains",
            B::MushroomFields => "mushroom_fields",
            B::Beach => "beach",
            B::Jungle => "jungle",
            B::SparseJungle => "sparse_jungle",
            B::DeepOcean => "deep_ocean",
            B::StonyShore => "stony_shore",
            B::SnowyBeach => "snowy_beach",
            B::BirchForest => "birch_forest",
            B::DarkForest => "dark_forest",
            B::SnowyTaiga => "snowy_taiga",
            B::OldGrowthPineTaiga => "old_growth_pine_taiga",
            B::WindsweptForest => "windswept_forest",
            B::Savanna => "savanna",
            B::SavannaPlateau => "savanna_plateau",
            B::Badlands => "badlands",
            B::WoodedBadlands => "wooded_badlands",
            B::WarmOcean => "warm_ocean",
            B::LukewarmOcean => "lukewarm_ocean",
            B::DeepLukewarmOcean => "deep_lukewarm_ocean",
            B::ColdOcean => "cold_ocean",
            B::DeepColdOcean => "deep_cold_ocean",
            B::FrozenOcean => "frozen_ocean",
            B::DeepFrozenOcean => "deep_frozen_ocean",
            B::BambooJungle => "bamboo_jungle",
            B::SunflowerPlains => "sunflower_plains",
            B::WindsweptGravellyHills => "windswept_gravelly_hills",
            B::FlowerForest => "flower_forest",
            B::IceSpikes => "ice_spikes",
            B::OldGrowthBirchForest => "old_growth_birch_forest",
            B::OldGrowthSpruceTaiga => "old_growth_spruce_taiga",
            B::WindsweptSavanna => "windswept_savanna",
            B::ErodedBadlands => "eroded_badlands",
            B::JaggedPeaks => "jagged_peaks",
            B::FrozenPeaks => "frozen_peaks",
            B::SnowySlopes => "snowy_slopes",
            B::Grove => "grove",
            B::Meadow => "meadow",
            B::LushCaves => "lush_caves",
            B::DripstoneCaves => "dripstone_caves",
            B::StonyPeaks => "stony_peaks",
            B::DeepDark => "deep_dark",
            B::MangroveSwamp => "mangrove_swamp",
            B::CherryGrove => "cherry_grove",
            B::PaleGarden => "pale_garden",
        }
    }
}

/// Les valeurs de climat d'une position.
#[derive(Clone, Copy, Debug)]
pub(super) struct Climate {
    pub(super) temperature: f64,
    pub(super) humidity: f64,
    pub(super) continentalness: f64,
    pub(super) erosion: f64,
    pub(super) weirdness: f64,
}

/// Climat entre quatre coins de grille (a = (x0, z0), b = (x0, z1), c = (x1, z0), d = (x1, z1)).
#[inline]
pub(super) fn blend(
    a: &Climate,
    b: &Climate,
    c: &Climate,
    d: &Climate,
    fx: f64,
    fz: f64,
) -> Climate {
    let mix4 = |f: fn(&Climate) -> f64| lerp(fx, lerp(fz, f(a), f(b)), lerp(fz, f(c), f(d)));
    Climate {
        temperature: mix4(|c| c.temperature),
        humidity: mix4(|c| c.humidity),
        continentalness: mix4(|c| c.continentalness),
        erosion: mix4(|c| c.erosion),
        weirdness: mix4(|c| c.weirdness),
    }
}

impl Climate {
    /// Pics et vallées, tirés de l'étrangeté comme dans le jeu (-1 : vallée, 1 : pic).
    pub(super) fn peaks_valleys(&self) -> f64 {
        -((self.weirdness.abs() - 2.0 / 3.0).abs() - 1.0 / 3.0) * 3.0
    }
}

/// Rang de `value` parmi des seuils croissants.
pub(super) fn index(value: f64, bounds: &[f64]) -> usize {
    bounds.iter().take_while(|b| value > **b).count()
}

/// Indices de température (0 à 4), d'humidité (0 à 4) et d'érosion (0 à 6), comme le jeu.
pub(super) fn temperature_index(t: f64) -> usize {
    index(t, &[-0.45, -0.15, 0.2, 0.55])
}
pub(super) fn humidity_index(h: f64) -> usize {
    index(h, &[-0.35, -0.1, 0.1, 0.3])
}
pub(super) fn erosion_index(e: f64) -> usize {
    index(e, &[-0.78, -0.375, -0.2225, 0.05, 0.45, 0.55])
}

pub(super) const OCEANS: [[B; 5]; 2] = [
    [
        B::DeepFrozenOcean,
        B::DeepColdOcean,
        B::DeepOcean,
        B::DeepLukewarmOcean,
        B::WarmOcean,
    ],
    [
        B::FrozenOcean,
        B::ColdOcean,
        B::Ocean,
        B::LukewarmOcean,
        B::WarmOcean,
    ],
];
pub(super) const MIDDLE: [[B; 5]; 5] = [
    [
        B::SnowyPlains,
        B::SnowyPlains,
        B::SnowyPlains,
        B::SnowyTaiga,
        B::Taiga,
    ],
    [
        B::Plains,
        B::Plains,
        B::Forest,
        B::Taiga,
        B::OldGrowthSpruceTaiga,
    ],
    [
        B::FlowerForest,
        B::Plains,
        B::Forest,
        B::BirchForest,
        B::DarkForest,
    ],
    [B::Savanna, B::Savanna, B::Forest, B::Jungle, B::Jungle],
    [B::Desert, B::Desert, B::Desert, B::Desert, B::Desert],
];
pub(super) const MIDDLE_VARIANT: [[Option<B>; 5]; 5] = [
    [Some(B::IceSpikes), None, Some(B::SnowyTaiga), None, None],
    [None, None, None, None, Some(B::OldGrowthPineTaiga)],
    [
        Some(B::SunflowerPlains),
        None,
        None,
        Some(B::OldGrowthBirchForest),
        Some(B::PaleGarden),
    ],
    [
        None,
        None,
        Some(B::Plains),
        Some(B::SparseJungle),
        Some(B::BambooJungle),
    ],
    [None, None, None, None, None],
];
pub(super) const PLATEAU: [[B; 5]; 5] = [
    [
        B::SnowyPlains,
        B::SnowyPlains,
        B::SnowyPlains,
        B::SnowyTaiga,
        B::SnowyTaiga,
    ],
    [
        B::Meadow,
        B::Meadow,
        B::Forest,
        B::Taiga,
        B::OldGrowthSpruceTaiga,
    ],
    [B::Meadow, B::Meadow, B::Meadow, B::Meadow, B::DarkForest],
    [
        B::SavannaPlateau,
        B::SavannaPlateau,
        B::Forest,
        B::Forest,
        B::Jungle,
    ],
    [
        B::Badlands,
        B::Badlands,
        B::Badlands,
        B::WoodedBadlands,
        B::WoodedBadlands,
    ],
];
pub(super) const PLATEAU_VARIANT: [[Option<B>; 5]; 5] = [
    [Some(B::IceSpikes), None, None, None, None],
    [
        Some(B::CherryGrove),
        None,
        Some(B::Meadow),
        Some(B::Meadow),
        Some(B::OldGrowthPineTaiga),
    ],
    [
        Some(B::CherryGrove),
        Some(B::CherryGrove),
        Some(B::Forest),
        Some(B::BirchForest),
        None,
    ],
    [None, None, None, None, None],
    [
        Some(B::ErodedBadlands),
        Some(B::ErodedBadlands),
        None,
        None,
        None,
    ],
];
pub(super) const SHATTERED: [[Option<B>; 5]; 5] = [
    [
        Some(B::WindsweptGravellyHills),
        Some(B::WindsweptGravellyHills),
        Some(B::WindsweptHills),
        Some(B::WindsweptForest),
        Some(B::WindsweptForest),
    ],
    [
        Some(B::WindsweptGravellyHills),
        Some(B::WindsweptGravellyHills),
        Some(B::WindsweptHills),
        Some(B::WindsweptForest),
        Some(B::WindsweptForest),
    ],
    [
        Some(B::WindsweptHills),
        Some(B::WindsweptHills),
        Some(B::WindsweptHills),
        Some(B::WindsweptForest),
        Some(B::WindsweptForest),
    ],
    [None, None, None, None, None],
    [None, None, None, None, None],
];

/// Biome de surface d'après le climat, à la manière de `OverworldBiomeBuilder`.
pub(super) fn surface_biome(c: &Climate) -> B {
    let (t, h) = (temperature_index(c.temperature), humidity_index(c.humidity));
    let e = erosion_index(c.erosion);
    let pv = c.peaks_valleys();
    let weird = c.weirdness > 0.0;
    let cont = c.continentalness;
    if cont < -1.05 {
        return B::MushroomFields;
    }
    if cont < -0.455 {
        return OCEANS[0][t];
    }
    if cont < -0.19 {
        return OCEANS[1][t];
    }
    let middle = || {
        if weird {
            MIDDLE_VARIANT[t][h].unwrap_or(MIDDLE[t][h])
        } else {
            MIDDLE[t][h]
        }
    };
    let badlands = || {
        if h < 2 {
            if weird {
                B::ErodedBadlands
            } else {
                B::Badlands
            }
        } else {
            B::WoodedBadlands
        }
    };
    // Terres chaudes et sèches, loin des côtes, peu érodées : badlands plutôt que désert
    let middle_or_badlands = || if t == 4 { badlands() } else { middle() };
    let plateau = || {
        if weird {
            PLATEAU_VARIANT[t][h].unwrap_or(PLATEAU[t][h])
        } else {
            PLATEAU[t][h]
        }
    };
    let shattered = || SHATTERED[t][h].unwrap_or_else(middle);
    let peak = || match t {
        0..=2 => {
            if weird {
                B::FrozenPeaks
            } else {
                B::JaggedPeaks
            }
        }
        3 => B::StonyPeaks,
        _ => badlands(),
    };
    let slope = || {
        if t >= 3 {
            plateau()
        } else if h <= 1 {
            B::SnowySlopes
        } else {
            B::Grove
        }
    };
    let beach = || match t {
        0 => B::SnowyBeach,
        4 => B::Desert,
        _ => B::Beach,
    };
    let river = || if t == 0 { B::FrozenRiver } else { B::River };
    let swamp = || match t {
        0 => middle(),
        1 | 2 => B::Swamp,
        _ => B::MangroveSwamp,
    };
    let coast = cont < -0.11;
    let near = cont < 0.03;
    let far = cont >= 0.3;
    if coast {
        if pv < -0.85 {
            return river();
        }
        return match e {
            0..=1 => {
                if pv > 0.2 {
                    B::StonyShore
                } else {
                    middle()
                }
            }
            2..=4 => beach(),
            5 => {
                if weird && pv > 0.2 {
                    shattered()
                } else {
                    beach()
                }
            }
            _ => beach(),
        };
    }
    if pv < -0.85 {
        // Vallées : rivières (le relief les creuse sous le niveau de la mer), ou marais
        return match e {
            0..=1 => {
                if far {
                    middle_or_badlands()
                } else {
                    river()
                }
            }
            6 => swamp(),
            _ => river(),
        };
    }
    if pv < -0.6 {
        return match e {
            0..=1 => {
                if far {
                    plateau()
                } else {
                    middle_or_badlands()
                }
            }
            2 | 3 => middle_or_badlands(),
            4 | 5 => middle(),
            _ => swamp(),
        };
    }
    if pv < 0.2 {
        return match e {
            0 => {
                if near {
                    middle()
                } else {
                    slope()
                }
            }
            1 => {
                if near {
                    middle_or_badlands()
                } else if far {
                    plateau()
                } else {
                    slope()
                }
            }
            2 | 3 => {
                if far {
                    plateau()
                } else if e == 2 {
                    middle_or_badlands()
                } else {
                    middle()
                }
            }
            4 => middle(),
            5 => {
                if weird {
                    shattered()
                } else {
                    middle()
                }
            }
            _ => swamp(),
        };
    }
    if pv < 0.7 {
        return match e {
            0 => {
                if near {
                    slope()
                } else {
                    peak()
                }
            }
            1 => slope(),
            2 => plateau(),
            3 => {
                if far {
                    plateau()
                } else {
                    middle_or_badlands()
                }
            }
            4 => middle(),
            5 => shattered(),
            _ => middle(),
        };
    }
    match e {
        0 | 1 => peak(),
        2 | 3 => plateau(),
        4 => middle(),
        5 => shattered(),
        _ => middle(),
    }
}
