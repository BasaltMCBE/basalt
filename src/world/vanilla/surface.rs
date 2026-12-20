//! Surface du terrain : blocs de surface selon le biome, terre cuite des badlands, plantes
//! et fleurs posées sur le sol.

use super::*;

impl Vanilla {
    /// Bloc de surface, bloc de dessous, et bloc encore en dessous.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn surface_blocks(
        &self,
        p: &Palette,
        biome: B,
        underwater: bool,
        steep: bool,
        top: i32,
        noise: f64,
        x: i32,
        z: i32,
    ) -> (u32, u32, u32) {
        let named = |n: &str| p.named.get(n).copied().unwrap_or(p.stone);
        let patch = self.patches.sample(x as f64, 0.0, z as f64);
        if underwater {
            return match biome {
                B::DeepOcean | B::DeepColdOcean | B::DeepFrozenOcean => {
                    (p.gravel, p.gravel, p.stone)
                }
                B::Swamp => (p.dirt, p.dirt, p.dirt),
                B::MangroveSwamp => (named("mud"), named("mud"), p.dirt),
                B::River | B::FrozenRiver => {
                    if patch > 0.2 {
                        (p.gravel, p.gravel, p.stone)
                    } else if patch < -0.4 {
                        (p.clay, p.clay, p.dirt)
                    } else {
                        (p.sand, p.sand, p.sandstone)
                    }
                }
                B::WarmOcean | B::LukewarmOcean | B::DeepLukewarmOcean => {
                    (p.sand, p.sand, p.sandstone)
                }
                _ if biome.badlands() => (named("red_sand"), named("red_sand"), p.stone),
                _ if top < SEA_LEVEL - 12 => (p.gravel, p.gravel, p.stone),
                _ => {
                    if patch < -0.45 {
                        (p.clay, p.clay, p.dirt)
                    } else {
                        (p.sand, p.sand, p.sandstone)
                    }
                }
            };
        }
        match biome {
            B::Desert | B::Beach => (p.sand, p.sand, p.sandstone),
            B::SnowyBeach => (p.sand, p.sand, p.sandstone),
            B::StonyShore => (p.stone, p.stone, p.stone),
            B::MushroomFields => (named("mycelium"), p.dirt, p.dirt),
            B::Badlands | B::ErodedBadlands => (
                named("red_sand"),
                named("hardened_clay"),
                named("hardened_clay"),
            ),
            B::WoodedBadlands => {
                if top > SEA_LEVEL + 35 {
                    (
                        if patch > 0.0 {
                            named("coarse_dirt")
                        } else {
                            p.grass
                        },
                        p.dirt,
                        named("hardened_clay"),
                    )
                } else {
                    (
                        named("red_sand"),
                        named("hardened_clay"),
                        named("hardened_clay"),
                    )
                }
            }
            B::StonyPeaks => {
                if patch > 0.3 {
                    (named("calcite"), named("calcite"), p.stone)
                } else {
                    (p.stone, p.stone, p.stone)
                }
            }
            B::JaggedPeaks => {
                if steep {
                    (p.stone, p.stone, p.stone)
                } else {
                    (p.snow, p.snow, p.stone)
                }
            }
            B::FrozenPeaks => {
                if steep {
                    (named("packed_ice"), named("packed_ice"), p.stone)
                } else if patch > 0.3 {
                    (named("packed_ice"), p.snow, p.stone)
                } else {
                    (p.snow, p.snow, p.stone)
                }
            }
            B::SnowySlopes => {
                if steep {
                    (p.stone, p.stone, p.stone)
                } else if patch > 0.35 {
                    (named("powder_snow"), p.snow, p.stone)
                } else {
                    (p.snow, p.snow, p.stone)
                }
            }
            B::WindsweptGravellyHills => {
                if patch > 0.1 || steep {
                    (p.gravel, p.gravel, p.stone)
                } else if patch < -0.3 {
                    (p.stone, p.stone, p.stone)
                } else {
                    (p.grass, p.dirt, p.dirt)
                }
            }
            B::WindsweptHills | B::WindsweptForest if steep || patch > 0.4 => {
                (p.stone, p.stone, p.stone)
            }
            B::WindsweptSavanna if steep || patch > 0.3 => (p.stone, p.stone, p.stone),
            B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga => {
                if patch > 0.2 {
                    (named("podzol"), p.dirt, p.dirt)
                } else if patch < -0.3 {
                    (named("coarse_dirt"), p.dirt, p.dirt)
                } else {
                    (p.grass, p.dirt, p.dirt)
                }
            }
            B::MangroveSwamp => (named("mud"), named("mud"), p.dirt),
            B::Savanna | B::SavannaPlateau if patch > 0.45 => {
                (named("coarse_dirt"), p.dirt, p.dirt)
            }
            _ if steep && top > SEA_LEVEL + 60 => (p.stone, p.stone, p.stone),
            _ => {
                let _ = noise;
                (p.grass, p.dirt, p.dirt)
            }
        }
    }

    /// Bandes de terre cuite des badlands (couleur selon la hauteur, ondulée par un bruit).
    pub(super) fn terracotta(&self, p: &Palette, y: i32, x: i32, z: i32) -> u32 {
        const BANDS: [&str; 12] = [
            "hardened_clay",
            "orange_terracotta",
            "hardened_clay",
            "yellow_terracotta",
            "hardened_clay",
            "hardened_clay",
            "brown_terracotta",
            "hardened_clay",
            "red_terracotta",
            "white_terracotta",
            "hardened_clay",
            "light_gray_terracotta",
        ];
        let shift = (self.badlands_bands.sample(x as f64, 0.0, z as f64) * 4.0).round() as i32;
        let band = BANDS[((y + shift).rem_euclid(BANDS.len() as i32 * 2) / 2) as usize];
        p.named.get(band).copied().unwrap_or(p.stone)
    }

    /// Plante basse posée sur le sol d'un biome (`roll` : de 0 à 999).
    pub(super) fn ground_plant(
        &self,
        p: &Palette,
        biome: B,
        ground: u32,
        roll: u32,
        rng: &mut Rng,
    ) -> Option<u32> {
        let named = |n: &str| p.named.get(n).copied();
        let flowers = |rng: &mut Rng| {
            const FLOWERS: [&str; 7] = [
                "dandelion",
                "poppy",
                "azure_bluet",
                "red_tulip",
                "oxeye_daisy",
                "cornflower",
                "allium",
            ];
            let n = FLOWERS[rng.below(FLOWERS.len() as u32) as usize];
            p.named.get(n).copied().or(Some(p.dandelion))
        };
        // Tapis à quatre orientations (pétales de cerisier, feuilles mortes, fleurs sauvages)
        let carpet = |kind: &str, rng: &mut Rng| {
            let variants: Vec<&&str> = crate::world::generator::EXTRA_BLOCKS
                .iter()
                .filter(|n| n.starts_with(kind))
                .collect();
            named(variants[rng.below(variants.len() as u32) as usize])
        };
        let on_grass = ground == p.grass;
        let red_sand = p.named.get("red_sand").copied().unwrap_or(0);
        match biome {
            B::Desert | B::Badlands | B::ErodedBadlands | B::WoodedBadlands
                if ground == p.sand || ground == red_sand =>
            {
                if roll < 6 {
                    Some(p.cactus)
                } else if roll < 14 {
                    named("deadbush")
                } else if roll < 40 {
                    named("short_dry_grass")
                } else if roll < 48 {
                    named("tall_dry_grass")
                } else {
                    None
                }
            }
            B::CherryGrove if on_grass => {
                if roll < 300 {
                    carpet("pink_petals", rng)
                } else if roll < 360 {
                    Some(p.short_grass)
                } else {
                    None
                }
            }
            B::Plains | B::SunflowerPlains | B::Meadow if on_grass => {
                if roll < 220 {
                    Some(p.short_grass)
                } else if roll < if biome == B::Meadow { 300 } else { 240 } {
                    flowers(rng)
                } else if biome == B::Meadow && roll < 340 {
                    carpet("wildflowers", rng)
                } else if roll < 250 {
                    named("bush")
                } else {
                    None
                }
            }
            B::FlowerForest if on_grass => {
                if roll < 200 {
                    flowers(rng)
                } else if roll < 260 {
                    Some(p.short_grass)
                } else {
                    None
                }
            }
            B::Forest
            | B::BirchForest
            | B::OldGrowthBirchForest
            | B::DarkForest
            | B::WindsweptForest
            | B::PaleGarden
                if on_grass =>
            {
                let litter = if biome == B::DarkForest { 160 } else { 80 };
                if roll < litter {
                    carpet("leaf_litter", rng)
                } else if roll < litter + 90 {
                    Some(p.short_grass)
                } else if roll < litter + 100 {
                    flowers(rng)
                } else if roll < litter + 140
                    && matches!(biome, B::BirchForest | B::OldGrowthBirchForest)
                {
                    carpet("wildflowers", rng)
                } else if roll < litter + 108 {
                    named("bush")
                } else if roll < litter + 112 && biome == B::DarkForest {
                    named(if rng.below(2) == 0 {
                        "red_mushroom"
                    } else {
                        "brown_mushroom"
                    })
                } else {
                    None
                }
            }
            B::WoodedBadlands
                if on_grass || ground == p.named.get("coarse_dirt").copied().unwrap_or(0) =>
            {
                if roll < 100 {
                    carpet("leaf_litter", rng)
                } else if roll < 160 {
                    named("short_dry_grass")
                } else {
                    None
                }
            }
            B::Taiga
            | B::SnowyTaiga
            | B::OldGrowthPineTaiga
            | B::OldGrowthSpruceTaiga
            | B::Grove => {
                if roll < 100 && (on_grass || ground == p.named.get("podzol").copied().unwrap_or(0))
                {
                    named("fern")
                } else if roll < 110 && biome != B::SnowyTaiga && on_grass {
                    // (comme dans le jeu, les buissons naissent poussés, avec leurs baies : à leur
                    // premier stade ils ne donnaient rien et ne piquaient pas)
                    named("sweet_berry_bush[growth=3]").or_else(|| named("sweet_berry_bush"))
                } else if roll < 115 && on_grass {
                    named("brown_mushroom")
                } else {
                    None
                }
            }
            B::Jungle | B::SparseJungle | B::BambooJungle if on_grass => {
                if roll < 250 {
                    named(if rng.below(4) == 0 {
                        "fern"
                    } else {
                        "short_grass"
                    })
                    .or(Some(p.short_grass))
                } else if roll < 270 && biome == B::BambooJungle {
                    named("bamboo")
                } else if roll < 255 {
                    named("bush")
                } else {
                    None
                }
            }
            B::Savanna | B::SavannaPlateau | B::WindsweptSavanna if on_grass => {
                if roll < 300 {
                    Some(p.short_grass)
                } else {
                    None
                }
            }
            B::Swamp | B::MangroveSwamp
                if on_grass || ground == p.named.get("mud").copied().unwrap_or(0) =>
            {
                if roll < 60 && on_grass {
                    Some(p.short_grass)
                } else if roll < 70 && on_grass {
                    named("blue_orchid")
                } else if roll < 85 {
                    named("firefly_bush")
                } else {
                    None
                }
            }
            B::MushroomFields => {
                if roll < 10 {
                    named(if rng.below(2) == 0 {
                        "red_mushroom"
                    } else {
                        "brown_mushroom"
                    })
                } else {
                    None
                }
            }
            B::WindsweptHills | B::WindsweptGravellyHills | B::SnowyPlains
                if on_grass && roll < 60 =>
            {
                Some(p.short_grass)
            }
            _ if on_grass && roll < 2 => named("pumpkin"),
            _ => None,
        }
    }

    /// Arbres (et pics de glace) dont le pied est dans un chunk. `own` : sommets et biomes
    /// déjà calculés quand il s'agit du chunk en cours de génération.
    #[allow(clippy::type_complexity)]
    pub(super) fn plants(
        &self,
        cx: i32,
        cz: i32,
        own: Option<(&[[i32; 16]; 16], &[[B; 16]; 16])>,
        pads: &[Pad],
    ) -> Vec<Plant> {
        let mut rng = Rng::new(mix(self.seed, cx as i64, cz as i64, 700));
        let center = surface_biome(&self.climate(cx * 16 + 8, cz * 16 + 8));
        // Nombre d'essais par chunk, comme les densités du jeu (à peu près)
        let tries = match center {
            B::Forest | B::FlowerForest => 10,
            B::BirchForest | B::OldGrowthBirchForest => 10,
            B::DarkForest | B::PaleGarden => 14,
            B::Taiga | B::SnowyTaiga | B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga => 10,
            B::Grove => 6,
            B::Jungle | B::BambooJungle => 30,
            B::SparseJungle => 3,
            B::Savanna | B::SavannaPlateau | B::WindsweptSavanna => 2,
            B::WindsweptForest => 6,
            B::WindsweptHills | B::WindsweptGravellyHills => 1,
            B::Swamp => 3,
            B::MangroveSwamp => 6,
            B::CherryGrove => 4,
            B::Meadow => {
                if rng.below(4) == 0 {
                    1
                } else {
                    0
                }
            }
            B::WoodedBadlands => 3,
            B::Plains | B::SunflowerPlains => {
                if rng.below(3) == 0 {
                    1
                } else {
                    0
                }
            }
            B::SnowyPlains => {
                if rng.below(4) == 0 {
                    1
                } else {
                    0
                }
            }
            B::IceSpikes => 2,
            _ => 0,
        };
        let mut out: Vec<Plant> = Vec::new();
        let mut ravines: Option<underground::Ravines> = None;
        // Forêts sombres et jardins pâles : troncs de 2 × 2 sur une grille de cases de 4,
        // décalés d'au plus 1 bloc dans leur case, pour qu'il reste toujours un passage entre
        // deux troncs (comme dans le jeu, où la forêt est dense mais traversable)
        let grid = matches!(center, B::DarkForest | B::PaleGarden);
        let tries = if grid { 16 } else { tries };
        for n in 0..tries {
            let (lx, lz) = if grid {
                (
                    (n % 4) * 4 + rng.below(2) as i32,
                    (n / 4) * 4 + rng.below(2) as i32,
                )
            } else {
                (rng.below(16) as i32, rng.below(16) as i32)
            };
            // Quelques cases vides : des clairières
            if grid && rng.below(5) == 0 {
                continue;
            }
            // Ailleurs, pas deux troncs collés : au moins deux blocs d'écart
            if !grid
                && out
                    .iter()
                    .any(|o| (o.x - (cx * 16 + lx)).abs() <= 2 && (o.z - (cz * 16 + lz)).abs() <= 2)
            {
                let _ = rng.next();
                continue;
            }
            let (x, z) = (cx * 16 + lx, cz * 16 + lz);
            let roll = rng.next();
            let (top, biome) = match own {
                Some((tops, biomes)) => (
                    tops[lx as usize][lz as usize],
                    biomes[lx as usize][lz as usize],
                ),
                None => {
                    // Chunk voisin : le biome d'abord, la hauteur seulement si un arbre peut y pousser
                    let biome = self.surface_biome_at(x, z);
                    if biome.ocean()
                        || matches!(
                            biome,
                            B::River | B::FrozenRiver | B::Beach | B::Desert | B::StonyShore
                        )
                    {
                        continue;
                    }
                    (self.column_top_with(x, z, pads), biome)
                }
            };
            if top < SEA_LEVEL - if biome == B::MangroveSwamp { 3 } else { 0 }
                || top + 32 > MAX_Y
                || biome.ocean()
                || matches!(
                    biome,
                    B::River | B::FrozenRiver | B::Beach | B::Desert | B::StonyShore
                )
            {
                continue;
            }
            // Pas d'arbre au-dessus d'une entrée de grotte : il flotterait dans le vide. Le
            // calcul ne dépend que de la position, pour que le chunk et ses voisins soient d'accord.
            if self.opens_at(x, z, self.column_top_with(x, z, pads)) {
                continue;
            }
            // … ni dans un ravin
            if ravines
                .get_or_insert_with(|| self.ravines(cx, cz))
                .cuts_ground(x, self.column_top_with(x, z, pads), z)
            {
                continue;
            }
            let kind = match biome {
                B::Forest | B::WindsweptForest => {
                    if roll.is_multiple_of(5) {
                        Tree::Birch
                    } else if roll % 10 == 1 {
                        Tree::FancyOak
                    } else {
                        Tree::Oak
                    }
                }
                B::FlowerForest => {
                    if roll.is_multiple_of(3) {
                        Tree::Birch
                    } else {
                        Tree::Oak
                    }
                }
                B::BirchForest => Tree::Birch,
                B::OldGrowthBirchForest => Tree::TallBirch,
                B::DarkForest => {
                    if roll.is_multiple_of(6) {
                        Tree::Oak
                    } else {
                        Tree::DarkOak
                    }
                }
                B::PaleGarden => Tree::PaleOak,
                B::Taiga | B::SnowyTaiga | B::Grove => Tree::Spruce,
                B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga => {
                    if roll.is_multiple_of(3) {
                        Tree::Spruce
                    } else {
                        Tree::MegaSpruce
                    }
                }
                B::Jungle | B::BambooJungle | B::SparseJungle => {
                    if roll.is_multiple_of(10) {
                        Tree::MegaJungle
                    } else if roll.is_multiple_of(3) {
                        Tree::JungleBush
                    } else {
                        Tree::Jungle
                    }
                }
                B::Savanna | B::SavannaPlateau | B::WindsweptSavanna => {
                    if roll.is_multiple_of(5) {
                        Tree::Oak
                    } else {
                        Tree::Acacia
                    }
                }
                B::Swamp => Tree::SwampOak,
                B::MangroveSwamp => Tree::Mangrove,
                B::CherryGrove => Tree::Cherry,
                B::SnowyPlains | B::WindsweptHills | B::WindsweptGravellyHills => {
                    if roll.is_multiple_of(3) {
                        Tree::Oak
                    } else {
                        Tree::Spruce
                    }
                }
                B::IceSpikes => Tree::IceSpike,
                _ => Tree::Oak,
            };
            let bees = matches!(
                biome,
                B::Plains
                    | B::SunflowerPlains
                    | B::FlowerForest
                    | B::Meadow
                    | B::Forest
                    | B::BirchForest
            );
            out.push(Plant {
                x,
                z,
                ground: top,
                kind,
                seed: roll,
                bees,
            });
        }
        out
    }
}
