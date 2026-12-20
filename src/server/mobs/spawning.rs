//! Apparition des créatures : peuplement des chunks découverts, créatures d'ambiance,
//! générateurs (spawners), créatures des structures, troupeaux, créatures de plugin, /summon,
//! seaux vidés et mode paisible.

use super::*;

impl Server {
    /// Installe des animaux dans les chunks qu'un joueur découvre (une fois par chunk, comme
    /// à la génération dans le jeu : un chunk sur dix environ reçoit un troupeau).
    /// Créature qui apparaît ici au Nether ou dans l'End, selon le biome (None : rien cette
    /// fois). Seules les espèces que Basalt connaît : ghast, blaze, wither squelette, squelette,
    /// enderman. Les shulkers manquent encore.
    pub(super) fn other_species(&mut self, x: i32, y: i32, z: i32) -> Option<Species> {
        use crate::world::generator::{
            Kind, NETHER_CRIMSON, NETHER_DELTAS, NETHER_SOUL_VALLEY, NETHER_WARPED, NETHER_WASTES,
        };
        let roll = self.mob_rng.below(100);
        let gen = self.world.generator();
        if gen.kind == Kind::End {
            return Some(Species::Enderman);
        }
        if gen.in_fortress(x, y, z) {
            return Some(match roll {
                0..=39 => Species::Blaze,
                40..=89 => Species::WitherSkeleton,
                _ => Species::Skeleton,
            });
        }
        match (gen.nether_biome(x, z), roll) {
            (NETHER_WASTES, 0..=14) | (NETHER_SOUL_VALLEY, 60..=84) | (NETHER_DELTAS, 0..=19) => {
                Some(Species::Ghast)
            }
            (NETHER_WASTES, 15..=19) | (NETHER_SOUL_VALLEY, 85..=94) | (NETHER_WARPED, 0..=69) => {
                Some(Species::Enderman)
            }
            (NETHER_SOUL_VALLEY, 0..=59) => Some(Species::Skeleton),
            (NETHER_WASTES, 20..=69) | (NETHER_CRIMSON, 0..=19) => Some(Species::ZombifiedPiglin),
            (NETHER_WASTES, 70..=79) | (NETHER_CRIMSON, 20..=59) => Some(Species::Piglin),
            (NETHER_CRIMSON, 60..=84) => Some(Species::Hoglin),
            (NETHER_WASTES, 80..=89) | (NETHER_DELTAS, 20..=89) => Some(Species::MagmaCube),
            (NETHER_WARPED, 70..=79) => Some(Species::Strider),
            _ => None,
        }
    }

    /// Une fois par seconde : la vie de l'eau et des grottes autour de chaque joueur, d'après
    /// les règles d'apparition du jeu (fichiers « spawn_rules » du pack de comportement du jeu,
    /// 1.26.6x : poids, tailles de groupe, densités, distances). Vingt au plus par joueur, de
    /// 12 à 32 blocs ; ils disparaissent au loin comme les monstres.
    ///
    /// - océans : morues et calamars, dauphins (rares) ; chauds : poissons tropicaux et
    ///   poissons-globes ; froids et rivières : saumons ;
    /// - eau des grottes : calamars luisants, et axolotls sous les grottes luxuriantes ;
    /// - grottes sombres : chauves-souris.
    pub(super) fn ambient_spawn(&mut self) {
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
            })
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        let water = self.world.generator().blocks.water;
        let clay = self.world.generator().blocks.clay;
        for (px, py, pz) in players {
            if self.mobs.len() >= MAX_MOBS || self.mob_rng.below(2) != 0 {
                continue;
            }
            let around = self
                .mobs
                .values()
                .filter(|m| {
                    m.natural
                        && m.species.ambient()
                        && m.dead.is_none()
                        && (m.pos.0 - px).powi(2) + (m.pos.2 - pz).powi(2) < 64.0 * 64.0
                })
                .count();
            if around >= 20 {
                continue;
            }
            let angle = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
            // (« distance_filter » des poissons : de 12 à 32 blocs du joueur)
            let far = 12.0 + self.mob_rng.unit() as f32 * 20.0;
            let (x, z) = (
                (px + angle.cos() * far).floor() as i32,
                (pz + angle.sin() * far).floor() as i32,
            );
            if !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            // Une fois sur deux, la surface de l'eau de cette colonne et une profondeur au
            // hasard (un point pris au hasard tombe surtout dans la terre ou l'air) ; sinon un
            // point quelconque, pour les grottes
            let mut y = py.floor() as i32 - 24 + self.mob_rng.below(40) as i32;
            if self.mob_rng.below(2) == 0 {
                let top = (py.floor() as i32 + 24).min(crate::world::MAX_Y - 1);
                if let Some(surface) = (0..64).map(|d| top - d).find(|ty| {
                    crate::world::World::in_bounds(*ty) && self.mob_get(x, *ty, z) == water
                }) {
                    let depth = (1..32)
                        .take_while(|d| self.mob_get(x, surface - d, z) == water)
                        .count() as i32;
                    y = surface - self.mob_rng.below(depth as u32 + 1) as i32;
                }
            }
            if !crate::world::World::in_bounds(y) || !crate::world::World::in_bounds(y + 1) {
                continue;
            }
            let here = self.mob_get(x, y, z);
            let (species, count) = if here == water
                && self.mob_get(x, y + 1, z) != self.world.generator().blocks.stone
            {
                // L'eau d'une grotte : au-dessus de la colonne d'eau, pas de ciel (la lumière
                // du ciel faiblit sous l'eau : on la mesure à la surface, pas au fond)
                let top = (y + 1..y + 64)
                    .find(|ty| self.mob_get(x, *ty, z) != water)
                    .unwrap_or(y + 1);
                let cave = !self.mob_free(x, top, z) || self.light_at(x, top, z).sky == 0;
                let roll = self.mob_rng.below(100);
                if cave {
                    let vanilla = self
                        .world
                        .generator()
                        .vanilla()
                        .map(|v| v.lush_caves_at(x, z))
                        .unwrap_or(false);
                    let floor_clay = (1..8)
                        .map(|d| self.mob_get(x, y - d, z))
                        .find(|s| *s != water)
                        == Some(clay);
                    if vanilla && floor_clay && y < 40 {
                        (Species::Axolotl, 1 + self.mob_rng.below(3))
                    } else if y < 30 {
                        (Species::GlowSquid, 1 + self.mob_rng.below(3))
                    } else {
                        continue;
                    }
                } else {
                    // Règles d'apparition du jeu (spawn_rules, 1.26.6x), poids et groupes :
                    // océan non chaud : morue 75 (4-7), saumon 26 (3-5) ; océan chaud ou tiède :
                    // poisson tropical 100 (3-5), poisson-globe 25 (3-5) ; rivière : saumon 16
                    // (3-5) ; océan et rivière : calamar 10 (2-4) ; océan non gelé : dauphin 7
                    // (3-5). (Les côtes classées plage, avec du fond, comptent comme l'océan.)
                    let _ = roll;
                    let biome = self
                        .world
                        .generator()
                        .vanilla()
                        .map(|v| v.surface_biome_at(x, z));
                    let deep = self.mob_get(x, y - 2, z) == water;
                    let warm = matches!(
                        biome,
                        Some(B::WarmOcean | B::LukewarmOcean | B::DeepLukewarmOcean)
                    );
                    let river = matches!(biome, Some(B::River | B::FrozenRiver));
                    let ocean = matches!(
                        biome,
                        Some(
                            B::Ocean
                                | B::DeepOcean
                                | B::ColdOcean
                                | B::DeepColdOcean
                                | B::FrozenOcean
                                | B::DeepFrozenOcean
                        )
                    ) || warm
                        || (deep
                            && matches!(
                                biome,
                                None | Some(B::Beach | B::SnowyBeach | B::StonyShore)
                            ));
                    let frozen = matches!(
                        biome,
                        Some(B::FrozenOcean | B::DeepFrozenOcean | B::FrozenRiver)
                    );
                    use Species as S;
                    let mut table: Vec<(Species, u32)> = Vec::new();
                    if ocean && !warm {
                        table.extend_from_slice(&[(S::Cod, 75), (S::Salmon, 26)]);
                    }
                    if warm {
                        table.extend_from_slice(&[(S::TropicalFish, 100), (S::Pufferfish, 25)]);
                    }
                    if river {
                        table.push((S::Salmon, 16));
                    }
                    if ocean || river {
                        table.push((S::Squid, 10));
                    }
                    if ocean && !frozen {
                        table.push((S::Dolphin, 7));
                    }
                    // Nautiles : entre 38 et 58 de hauteur, plus rares dans les mers froides ; la
                    // nuit, le nautile zombie, un noyé sur le dos
                    if ocean && (38..=58).contains(&y) {
                        table.push((
                            S::Nautilus,
                            if frozen || matches!(biome, Some(B::ColdOcean | B::DeepColdOcean)) {
                                10
                            } else {
                                25
                            },
                        ));
                        let night =
                            (13_000..23_000).contains(&self.world_time().rem_euclid(24_000));
                        if night && self.monsters_spawn() && self.light_at(x, y, z).block == 0 {
                            table.push((S::ZombieNautilus, 5));
                        }
                    }
                    // (règles du jeu lues dans `spawn_rules`, s'il y en a)
                    const WATER: [Species; 7] = [
                        S::Cod,
                        S::Salmon,
                        S::TropicalFish,
                        S::Pufferfish,
                        S::Squid,
                        S::Dolphin,
                        S::Nautilus,
                    ];
                    self.ruled_table(&mut table, &WATER, biome, Place::Water, y);
                    let Some(species) = pick_weighted(&mut self.mob_rng, &table) else {
                        continue;
                    };
                    // Densité (« density_limit ») : au plus tant de cette espèce autour du joueur
                    let limit = self
                        .ruled_density(species, biome, Place::Water, y)
                        .map(|n| n as usize)
                        .unwrap_or(match species {
                            S::Cod | S::TropicalFish => 20,
                            S::Salmon if river => 4,
                            S::Salmon => 10,
                            S::Pufferfish => 3,
                            S::Squid => 4,
                            S::Dolphin => 5,
                            S::Nautilus => 5,
                            S::ZombieNautilus => 2,
                            _ => 10,
                        });
                    let same = self
                        .mobs
                        .values()
                        .filter(|m| {
                            m.natural
                                && m.species == species
                                && m.dead.is_none()
                                && (m.pos.0 - px).powi(2) + (m.pos.2 - pz).powi(2) < 64.0 * 64.0
                        })
                        .count();
                    if same >= limit {
                        continue;
                    }
                    let (lo, hi) =
                        self.ruled_herd(species, biome, Place::Water, y)
                            .unwrap_or(match species {
                                S::Cod => (4, 7),
                                S::Squid => (2, 4),
                                S::Nautilus | S::ZombieNautilus => (1, 1),
                                _ => (3, 5),
                            });
                    (species, lo + self.mob_rng.below(hi - lo + 1))
                }
            } else if self.mob_free(x, y, z)
                && here != water
                && self.mob_free(x, y + 1, z)
                && y < 63
                && self.mob_rng.below(3) == 0
                && self.dark_for_monsters(x, y, z, false)
                && self.light_at(x, y, z).sky == 0
            {
                // (chauve-souris : par deux, « minecraft:herd » 2-2)
                (Species::Bat, 2)
            } else {
                continue;
            };
            for _ in 0..count {
                let spot = (
                    x as f32 + 0.5 + (self.mob_rng.unit() as f32 - 0.5) * 2.0,
                    y as f32 + 0.2,
                    z as f32 + 0.5 + (self.mob_rng.unit() as f32 - 0.5) * 2.0,
                );
                let fits = if species == Species::Bat {
                    self.mob_free(
                        spot.0.floor() as i32,
                        spot.1.floor() as i32,
                        spot.2.floor() as i32,
                    )
                } else {
                    self.mob_water(spot.0, spot.1, spot.2)
                };
                if !fits || self.mobs.len() >= MAX_MOBS {
                    continue;
                }
                let id = self.add_mob(species, spot);
                let variant = if species == Species::Axolotl {
                    axolotl_color(&mut self.mob_rng)
                } else {
                    0
                };
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.natural = true;
                    m.variant = variant;
                }
                // (le nautile zombie arrive avec son noyé)
                if species == Species::ZombieNautilus {
                    let rider = self.add_mob(Species::Drowned, spot);
                    if let Some(r) = self.mobs.get_mut(&rider) {
                        r.natural = true;
                    }
                    self.mount_on(rider, id);
                }
                if self.plugins.listens("CreatureSpawnEvent") {
                    let out = self.fire("CreatureSpawnEvent", vec![("entity", self.mob_json(id))]);
                    if super::cancelled(&out) {
                        self.remove_mob(id);
                    }
                }
            }
        }
    }

    /// Ce monde est-il le Nether ou l'End ?
    pub(in crate::server) fn other_dimension(&self) -> bool {
        matches!(
            self.world.generator().kind,
            crate::world::generator::Kind::Nether | crate::world::generator::Kind::End
        )
    }

    pub(in crate::server) fn populate_chunks(&mut self) {
        self.structure_spawns_tick();
        if self.other_dimension() {
            return self.populate_structures();
        }
        if !self.cfg.spawn_animals || self.other_dimension() {
            return;
        }
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.stage == Stage::InGame)
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        // Quelques chunks par passage au plus : un joueur qui arrive dans une région neuve (ou
        // qui se connecte) ne provoque pas d'à-coup
        let mut budget = 12;
        for p in players {
            let (pcx, pcz) = ((p.0.floor() as i32) >> 4, (p.2.floor() as i32) >> 4);
            for cx in pcx - POPULATE_RADIUS..=pcx + POPULATE_RADIUS {
                for cz in pcz - POPULATE_RADIUS..=pcz + POPULATE_RADIUS {
                    // Les animaux déjà enregistrés de ce chunk doivent être là avant de décider
                    if !self.mob_chunks.contains(&(cx, cz)) || !self.world.is_ready(cx, cz) {
                        continue;
                    }
                    let Some(region) = self
                        .mob_store
                        .regions
                        .get_mut(&mob_store::region_of((cx, cz)))
                    else {
                        continue;
                    };
                    if region.populated.contains(&(cx, cz)) {
                        continue;
                    }
                    if budget == 0 {
                        return;
                    }
                    budget -= 1;
                    region.populated.insert((cx, cz));
                    region.dirty = true;
                    if self.mobs.len() < MAX_MOBS && self.mob_rng.below(10) == 0 {
                        self.spawn_herd(cx, cz, p.1 as i32);
                    }
                    // Les habitants des structures : grands gardiens, sorcière et son chat,
                    // illageois des manoirs, prisonniers des igloos
                    if self.monsters_spawn() {
                        for (pos, id) in self.world.generator().structure_mobs(cx, cz) {
                            if self.mobs.len() >= MAX_MOBS {
                                break;
                            }
                            self.add_structure_mob(id, pos);
                        }
                    }
                    // Village : ses habitants, près de leurs lits (un pour deux blocs de lit,
                    // quatre par chunk au plus), au costume du biome
                    let beds = self.world.structure_beds(cx, cz);
                    let villagers = if beds.is_empty() {
                        0
                    } else {
                        beds.len().div_ceil(2).min(4)
                    };
                    for i in 0..villagers {
                        if self.mobs.len() >= MAX_MOBS {
                            break;
                        }
                        let bed = beds[(i * 2).min(beds.len() - 1)];
                        // Dans la maison, au pied du lit (pas sur le toit)
                        let Some((bx, y, bz)) = self.floor_near(bed, 2) else {
                            continue;
                        };
                        let costume = match self
                            .world
                            .generator()
                            .vanilla()
                            .map(|v| v.surface_biome_at(bx, bz))
                        {
                            Some(B::Desert) => 1,
                            Some(B::Jungle | B::SparseJungle | B::BambooJungle) => 2,
                            Some(B::Savanna | B::SavannaPlateau | B::WindsweptSavanna) => 3,
                            Some(
                                B::SnowyPlains
                                | B::IceSpikes
                                | B::SnowyTaiga
                                | B::SnowySlopes
                                | B::Grove,
                            ) => 4,
                            Some(B::Taiga | B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga) => 6,
                            _ => 0,
                        };
                        // Sans métier au départ, sauf le simplet : le poste de travail le plus
                        // proche de chez lui lui en donne un dans les secondes qui suivent
                        let job = if self.mob_rng.below(10) == 0 { 14 } else { 0 };
                        let baby = self.mob_rng.below(10) == 0;
                        let id = self.add_mob(
                            Species::Villager,
                            (bx as f32 + 0.5, y as f32, bz as f32 + 0.5),
                        );
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.variant = if baby { 0 } else { job };
                            m.mark = costume;
                            if baby {
                                m.age = -GROW_TICKS;
                            }
                        }
                    }
                    // Un golem de fer au pied de la cloche : le gardien du village
                    for bell in self.world.structure_bells(cx, cz) {
                        if self.mobs.len() >= MAX_MOBS {
                            break;
                        }
                        let spot = self.golem_spot(bell);
                        if let Some((x, y, z)) = spot {
                            let id = self.add_mob(
                                Species::IronGolem,
                                (x as f32 + 0.5, y as f32, z as f32 + 0.5),
                            );
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.age = 0;
                                m.home =
                                    Some((bell.0 as f32 + 0.5, bell.1 as f32, bell.2 as f32 + 0.5));
                            }
                        }
                    }
                    // Les enclos du village : deux à quatre bêtes d'une même espèce dans chacun
                    let village = !beds.is_empty()
                        || (-1..=1).any(|dx| {
                            (-1..=1).any(|dz| {
                                !self.world.structure_beds(cx + dx, cz + dz).is_empty()
                                    || !self.world.structure_bells(cx + dx, cz + dz).is_empty()
                            })
                        });
                    if village && self.cfg.vanilla.village_animals {
                        if let Some((x, y, z)) = self.find_pen(cx, cz) {
                            let species = [
                                Species::Cow,
                                Species::Cow,
                                Species::Cow,
                                Species::Sheep,
                                Species::Sheep,
                                Species::Sheep,
                                Species::Pig,
                                Species::Pig,
                                Species::Horse,
                                Species::Horse,
                            ][self.mob_rng.below(10) as usize];
                            for _ in 0..2 + self.mob_rng.below(3) {
                                if self.mobs.len() >= MAX_MOBS {
                                    break;
                                }
                                self.add_mob(species, (x as f32 + 0.5, y as f32, z as f32 + 0.5));
                            }
                        }
                    }
                    // Un chat errant près d'un lit, de temps en temps
                    if !beds.is_empty() && self.mobs.len() < MAX_MOBS && self.mob_rng.below(3) == 0
                    {
                        let bed = beds[self.mob_rng.below(beds.len() as u32) as usize];
                        if let Some((bx, y, bz)) = self.floor_near(bed, 3) {
                            let variant = self.cat_variant();
                            let id = self.add_mob(
                                Species::Cat,
                                (bx as f32 + 0.5, y as f32, bz as f32 + 0.5),
                            );
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.variant = variant;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Dans l'End et au Nether : les habitants des structures (shulkers des cités, piglins,
    /// brutes et hoglins des bastions), posés une fois pour toutes quand un joueur découvre
    /// leur chunk (ils ne disparaissent pas d'eux-mêmes).
    pub(super) fn populate_structures(&mut self) {
        if !self.monsters_spawn() {
            return;
        }
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.stage == Stage::InGame)
            .map(|c| c.pos)
            .collect();
        let mut budget = 12;
        for p in players {
            let (pcx, pcz) = ((p.0.floor() as i32) >> 4, (p.2.floor() as i32) >> 4);
            for cx in pcx - POPULATE_RADIUS..=pcx + POPULATE_RADIUS {
                for cz in pcz - POPULATE_RADIUS..=pcz + POPULATE_RADIUS {
                    if !self.mob_chunks.contains(&(cx, cz)) || !self.world.is_ready(cx, cz) {
                        continue;
                    }
                    let Some(region) = self
                        .mob_store
                        .regions
                        .get_mut(&mob_store::region_of((cx, cz)))
                    else {
                        continue;
                    };
                    if region.populated.contains(&(cx, cz)) {
                        continue;
                    }
                    if budget == 0 {
                        return;
                    }
                    budget -= 1;
                    region.populated.insert((cx, cz));
                    region.dirty = true;
                    for ((x, y, z), id) in self.world.generator().structure_mobs(cx, cz) {
                        if self.mobs.len() >= MAX_MOBS {
                            break;
                        }
                        self.add_structure_mob(id, (x, y, z));
                    }
                }
            }
        }
    }

    /// Pose l'habitant d'une structure (`minecraft:cat#black` : un chat noir).
    pub(super) fn add_structure_mob(&mut self, id: &str, (x, y, z): (i32, i32, i32)) {
        let (name, mark) = id.split_once('#').unwrap_or((id, ""));
        let Some(species) = Species::from_id(name) else {
            return;
        };
        let mob = self.add_mob(species, (x as f32 + 0.5, y as f32, z as f32 + 0.5));
        if mark == "black" {
            if let Some(m) = self.mobs.get_mut(&mob) {
                m.variant = 9;
            }
        }
    }

    /// Les créatures propres aux structures de la surface : gardiens dans l'eau des
    /// monuments, sorcières dans les cabanes (la nuit), pillards autour des avant-postes.
    /// Une tentative par joueur et par seconde ; six gardiens, deux sorcières et quatre
    /// pillards au plus autour de chaque joueur.
    pub(in crate::server) fn structure_spawns_tick(&mut self) {
        if !self.monsters_spawn()
            || self.other_dimension()
            || self.world.generator().vanilla().is_none()
        {
            return;
        }
        let night = (13_000..23_000).contains(&self.world_time().rem_euclid(24_000));
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && c.mode.takes_damage()
            })
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        for p in players {
            if self.mobs.len() >= MAX_MOBS {
                return;
            }
            let pick = self.mob_rng.next() as u32;
            let Some(((x, y, z), id)) = self.world.generator().structure_spawn(
                p.0.floor() as i32,
                p.2.floor() as i32,
                pick,
            ) else {
                continue;
            };
            let Some(species) = Species::from_id(id) else {
                continue;
            };
            let d2 = (x as f32 - p.0).powi(2) + (y as f32 - p.1).powi(2) + (z as f32 - p.2).powi(2);
            if !(16.0 * 16.0..=64.0 * 64.0).contains(&d2) {
                continue;
            }
            let ok = match species {
                Species::Guardian => self.is_water(self.mob_get(x, y, z)),
                Species::Witch => night && self.mob_free(x, y, z) && self.mob_free(x, y + 1, z),
                _ => {
                    self.mob_free(x, y, z)
                        && self.mob_free(x, y + 1, z)
                        && !self.mob_free(x, y - 1, z)
                }
            };
            let cap = match species {
                Species::Guardian => 6,
                Species::Witch => 2,
                _ => 4,
            };
            let near = self
                .mobs
                .values()
                .filter(|m| {
                    m.species == species
                        && m.dead.is_none()
                        && (m.pos.0 - x as f32).abs() < 48.0
                        && (m.pos.2 - z as f32).abs() < 48.0
                })
                .count();
            if !ok || near >= cap {
                continue;
            }
            let mob = self.add_mob(species, (x as f32 + 0.5, y as f32, z as f32 + 0.5));
            if let Some(m) = self.mobs.get_mut(&mob) {
                m.natural = true;
            }
        }
    }

    /// Les générateurs de monstres, comme dans le jeu : réveillés par un joueur (hors
    /// spectateur) à moins de `RequiredPlayerRange` blocs, ils comptent leur attente
    /// (`Delay`), puis tentent `SpawnCount` naissances à `SpawnRange` blocs au plus (en
    /// losange, comme le jeu Bedrock), sur leur étage ou un étage près. Ils réessaient à chaque
    /// tick tant qu'aucune créature n'a pu naître, et attendent de nouveau (entre
    /// `MinSpawnDelay` et `MaxSpawnDelay`) dès qu'une est née ou que `MaxNearbyEntities`
    /// créatures pareilles sont déjà là. Ceux des structures reçoivent leurs données au premier
    /// passage d'un joueur, et vivent ensuite comme ceux posés à la main.
    pub(in crate::server) fn spawners_tick(&mut self) {
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
            })
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        if players.is_empty() {
            return;
        }
        // Les générateurs des structures autour des joueurs prennent leurs propres données
        // (une fois par seconde suffit)
        let mut chunks: HashSet<(i32, i32)> = HashSet::new();
        for p in &players {
            let (pcx, pcz) = ((p.0.floor() as i32) >> 4, (p.2.floor() as i32) >> 4);
            for cx in pcx - 1..=pcx + 1 {
                for cz in pcz - 1..=pcz + 1 {
                    chunks.insert((cx, cz));
                }
            }
        }
        for (cx, cz) in chunks.into_iter().filter(|_| self.tick % 20 == 7) {
            for (pos, mob) in self.world.structure_spawners(cx, cz) {
                self.world
                    .tiles
                    .insert(pos, Box::new(crate::tile::SpawnerTile::with_mob(mob)));
            }
        }
        let mut positions: Vec<(i32, i32, i32)> =
            self.world.tiles.spawners().iter().copied().collect();
        positions.sort_unstable();
        for pos in positions {
            if !self.world.is_ready(pos.0 >> 4, pos.2 >> 4) {
                continue;
            }
            let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            let near = players.iter().any(|p| {
                (centre.0 - p.0).abs() < 64.0
                    && (centre.1 - p.1).abs() < 64.0
                    && (centre.2 - p.2).abs() < 64.0
            });
            if !near {
                continue;
            }
            // (bloc remplacé autrement qu'en le cassant : ses données s'en vont)
            let still = self
                .block_name_of(self.world.get(pos.0, pos.1, pos.2))
                .map(|n| n.ends_with("mob_spawner"))
                .unwrap_or(true);
            if !still {
                self.world.tiles.remove(pos);
                continue;
            }
            let Some(tile) = self.world.tiles.get(pos).and_then(|t| t.as_spawner()) else {
                continue;
            };
            let (count, max_nearby, player_range, range) = tile.clamped();
            let reach2 = (player_range as f32).powi(2);
            let awake = players.iter().any(|p| {
                (centre.0 - p.0).powi(2) + (centre.1 - p.1).powi(2) + (centre.2 - p.2).powi(2)
                    < reach2
            });
            if !awake {
                continue;
            }
            let species = Species::from_id(&tile.mob);
            // (l'attente ne se compte que joueur à portée ; `get_mut` marque le monde changé)
            let ready = match self
                .world
                .tiles
                .get_mut(pos)
                .and_then(|t| t.as_spawner_mut())
            {
                Some(t) => t.tick_delay(),
                None => continue,
            };
            let Some(species) = species.filter(|_| ready) else {
                continue;
            };
            // (paisible : il s'éveille, mais aucun monstre ne naît)
            if species.hostile().is_some() && !self.monsters_spawn() {
                continue;
            }
            let mut restart = false;
            for _ in 0..count {
                if self.spawner_crowd(species, pos) >= max_nearby as usize {
                    restart = true;
                    break;
                }
                if self.mobs.len() >= MAX_MOBS {
                    break;
                }
                let r = range as i32;
                let dx = self.mob_rng.below(2 * r as u32 + 1) as i32 - r;
                let dz = self.mob_rng.below(2 * r as u32 + 1) as i32 - r;
                let dy = self.mob_rng.below(3) as i32 - 1;
                if dx.abs() + dz.abs() > r {
                    continue;
                }
                let at = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if !self.spawner_spot(species, at) {
                    continue;
                }
                let feet = (at.0 as f32 + 0.5, at.1 as f32, at.2 as f32 + 0.5);
                let id = self.add_mob(species, feet);
                if self.plugins.listens("CreatureSpawnEvent") {
                    let out = self.fire("CreatureSpawnEvent", vec![("entity", self.mob_json(id))]);
                    if super::cancelled(&out) {
                        self.remove_mob(id);
                        continue;
                    }
                }
                self.send_near(
                    feet,
                    bedrock::ID_LEVEL_EVENT,
                    &bedrock::level_event(bedrock::LEVEL_EVENT_PARTICLE_MOB_SPAWN, feet, 0),
                );
                restart = true;
            }
            if restart {
                let roll = &mut self.mob_rng;
                if let Some(t) = self
                    .world
                    .tiles
                    .get_mut(pos)
                    .and_then(|t| t.as_spawner_mut())
                {
                    t.restart(|n| roll.below(n.max(1)));
                }
            }
        }
    }

    /// Créatures de cette espèce autour d'un générateur : dans la boîte de 16 × 10 × 16
    /// blocs centrée sur le coin bas nord-ouest du bloc (celle du jeu Bedrock).
    pub(super) fn spawner_crowd(&self, species: Species, pos: (i32, i32, i32)) -> usize {
        let (x, y, z) = (pos.0 as f32, pos.1 as f32, pos.2 as f32);
        self.mobs
            .values()
            .filter(|m| {
                m.species == species
                    && m.dead.is_none()
                    && (x - 8.0..x + 8.0).contains(&m.pos.0)
                    && (y - 5.0..y + 5.0).contains(&m.pos.1)
                    && (z - 8.0..z + 8.0).contains(&m.pos.2)
            })
            .count()
    }

    /// Une créature de générateur peut-elle naître ici ? De la place pour sa hauteur (le sol
    /// n'est pas exigé), et la lumière du jeu : le noir complet pour les monstres (une
    /// torche suffit à les empêcher), 11 au plus pour le blaze et le poisson d'argent, 7 au
    /// moins pour le poulet, le mouton, la vache et le lapin, de l'herbe sous le cochon.
    pub(super) fn spawner_spot(&self, species: Species, (x, y, z): (i32, i32, i32)) -> bool {
        if !crate::world::World::in_bounds(y) || !self.world.is_ready(x >> 4, z >> 4) {
            return false;
        }
        let tall = species.size().1.ceil().max(1.0) as i32;
        if !(0..tall).all(|h| self.mob_free(x, y + h, z)) {
            return false;
        }
        let night = (13_000..23_000).contains(&self.world_time().rem_euclid(24_000));
        match species {
            Species::Blaze | Species::Silverfish => self.light_at(x, y, z).level(night) <= 11,
            Species::Chicken | Species::Sheep | Species::Cow | Species::Rabbit => {
                self.light_at(x, y, z).level(night) >= 7
            }
            Species::Pig => {
                self.block_name_of(self.mob_get(x, y - 1, z))
                    .map(|n| n.ends_with("grass_block"))
                    .unwrap_or(false)
                    && self.light_at(x, y, z).level(night) >= 7
            }
            s if s.hostile().is_some() => self.dark_for_monsters(x, y, z, night),
            _ => true,
        }
    }

    /// Un enclos dans ce chunk : un sol de terre ou d'herbe à ciel ouvert, fermé par une
    /// barrière dans les quatre directions à sept blocs au plus. Rend une place en son milieu.
    pub(super) fn find_pen(&self, cx: i32, cz: i32) -> Option<(i32, i32, i32)> {
        let d = self.data.as_ref()?;
        let air = self.world.air;
        let name = |x: i32, y: i32, z: i32| {
            if crate::world::World::in_bounds(y) && self.world.is_ready(x >> 4, z >> 4) {
                d.block_name(self.world.get(x, y, z))
                    .unwrap_or("")
                    .trim_start_matches("minecraft:")
            } else {
                ""
            }
        };
        let fence = |n: &str| n.contains("fence") || n.ends_with("_wall");
        let mut found: Vec<(i32, i32, i32)> = Vec::new();
        for lx in 0..16 {
            for lz in 0..16 {
                let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                let y = self.world.highest(x, z, &|state: u32| state != air);
                if !matches!(
                    name(x, y, z),
                    "grass_block" | "dirt" | "coarse_dirt" | "grass_path" | "sand" | "podzol"
                ) || !crate::world::World::in_bounds(y + 2)
                {
                    continue;
                }
                // Dans chaque direction : de l'air, puis une barrière
                let closed = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .into_iter()
                    .all(|(dx, dz)| {
                        (1..=7).find_map(|i| {
                            let n = name(x + dx * i, y + 1, z + dz * i);
                            if fence(n) {
                                Some(true)
                            } else if n != "air" {
                                Some(false)
                            } else {
                                None
                            }
                        }) == Some(true)
                    });
                if closed {
                    found.push((x, y + 1, z));
                }
            }
        }
        // (le milieu de l'enclos : la place médiane parmi celles trouvées)
        found.sort_unstable();
        found.get(found.len() / 2).copied()
    }

    /// Une place où se tenir près de ce bloc, à sa hauteur (un étage près) : deux blocs libres
    /// sur un sol solide, au plus près d'abord.
    pub(super) fn floor_near(&self, at: (i32, i32, i32), radius: i32) -> Option<(i32, i32, i32)> {
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                for dy in [0, -1, 1] {
                    let (x, y, z) = (at.0 + dx, at.1 + dy, at.2 + dz);
                    if self.mob_free(x, y, z)
                        && self.mob_free(x, y + 1, z)
                        && !self.mob_free(x, y - 1, z)
                        && !self.mob_water(x as f32 + 0.5, y as f32 - 0.5, z as f32 + 0.5)
                    {
                        let d = dx * dx + dz * dz + dy.abs() * 4;
                        if best.map(|(_, b)| d < b).unwrap_or(true) {
                            best = Some(((x, y, z), d));
                        }
                    }
                }
            }
        }
        best.map(|(p, _)| p)
    }

    /// Métier d'un villageois (numéros du jeu : 1 fermier, 2 pêcheur, 3 berger, 4 fléchier,
    /// 5 bibliothécaire, 6 cartographe, 7 clerc, 8 armurier, 9 forgeron d'armes, 10 forgeron
    /// d'outils, 11 boucher, 12 tanneur, 13 maçon ; 14 « nigaud », un sur dix)
    pub(super) fn villager_job(&mut self) -> i32 {
        if self.mob_rng.below(10) == 0 {
            14
        } else {
            1 + self.mob_rng.below(13) as i32
        }
    }

    /// Pelage d'un chat errant : l'un des onze du jeu (le noir est rare hors des marais)
    pub(super) fn cat_variant(&mut self) -> i32 {
        match self.mob_rng.below(31) {
            30 => 9,
            n => [0, 1, 2, 3, 4, 5, 6, 7, 8, 10][(n % 10) as usize],
        }
    }

    /// Règles d'apparition lues dans `spawn_rules` (s'il y en a), appliquées à une table de
    /// Basalt : les créatures de `candidates` qui ont des règles y prennent le poids de leur
    /// condition qui vaut ici (ou n'y figurent plus), de même que celles qu'une règle fait
    /// apparaître à sa place (zombie villageois) ; les autres gardent la valeur de Basalt.
    pub(super) fn ruled_table(
        &self,
        table: &mut Vec<(Species, u32)>,
        candidates: &[Species],
        biome: Option<B>,
        place: Place,
        y: i32,
    ) {
        let (Some(r), Some(b)) = (self.spawn_rules.as_deref(), biome) else {
            return;
        };
        let mut ruled: Vec<Species> = candidates
            .iter()
            .copied()
            .filter(|s| r.has(s.id()))
            .collect();
        for s in ruled.clone() {
            for t in r.permuted(s.id()) {
                if let Some(t) = Species::from_id(&t) {
                    if !ruled.contains(&t) {
                        ruled.push(t);
                    }
                }
            }
        }
        table.retain(|(s, _)| !ruled.contains(s));
        for s in candidates {
            if let Some(rule) = r.matching(s.id(), b, place, y) {
                if rule.weight > 0 {
                    table.push((*s, rule.weight));
                }
            }
        }
    }

    /// Taille de groupe (« herd ») des règles lues, pour cette créature ici
    pub(super) fn ruled_herd(
        &self,
        s: Species,
        biome: Option<B>,
        place: Place,
        y: i32,
    ) -> Option<(u32, u32)> {
        let (r, b) = (self.spawn_rules.as_deref()?, biome?);
        r.matching(s.id(), b, place, y)?.herd
    }

    /// Densité permise (« density_limit ») des règles lues, pour cette créature ici
    pub(super) fn ruled_density(
        &self,
        s: Species,
        biome: Option<B>,
        place: Place,
        y: i32,
    ) -> Option<u32> {
        let (r, b) = (self.spawn_rules.as_deref()?, biome?);
        r.matching(s.id(), b, place, y)?.density(place)
    }

    /// « permute_type » des règles lues : la créature tirée en devient parfois une autre
    /// (un zombie sur vingt naît zombie villageois)
    pub(super) fn ruled_permute(
        &mut self,
        s: Species,
        biome: Option<B>,
        place: Place,
        y: i32,
    ) -> Species {
        let (Some(r), Some(b)) = (self.spawn_rules.clone(), biome) else {
            return s;
        };
        let Some(rule) = r.matching(s.id(), b, place, y) else {
            return s;
        };
        let total: u32 = rule.permute.iter().map(|p| p.0).sum();
        if total == 0 {
            return s;
        }
        let mut roll = self.mob_rng.below(total);
        for (w, kind) in &rule.permute {
            if roll < *w {
                return kind.as_deref().and_then(Species::from_id).unwrap_or(s);
            }
            roll -= w;
        }
        s
    }

    /// Un troupeau dans ce chunk, de l'espèce qui convient au biome (règles d'apparition du
    /// jeu : chevaux et ânes dans les plaines, lamas sur les collines venteuses et les plateaux
    /// de savane, chèvres sur les sommets, champimeuhs dans les champs de champignons).
    pub(super) fn spawn_herd(&mut self, cx: i32, cz: i32, near_y: i32) {
        let (x, z) = (
            cx * 16 + self.mob_rng.below(16) as i32,
            cz * 16 + self.mob_rng.below(16) as i32,
        );
        let biome = self
            .world
            .generator()
            .vanilla()
            .map(|v| v.surface_biome_at(x, z));
        // Poids des règles d'apparition du jeu (spawn_rules du pack de comportement, 1.26.6x) :
        // les animaux de ferme partout où le biome porte l'étiquette « animal » (mouton 12,
        // cochon 10, poule 10, vache 8), puis ceux de chaque biome. Les espèces sans fichier de
        // règles (chèvre, grenouille, tatou, abeille) gardent des poids choisis à la main.
        use Species as S;
        let farm: &[(Species, u32)] =
            &[(S::Sheep, 12), (S::Pig, 10), (S::Chicken, 10), (S::Cow, 8)];
        let mut table: Vec<(Species, u32)> = Vec::new();
        let animal = |b: B| {
            !matches!(
                b,
                B::MushroomFields
                    | B::JaggedPeaks
                    | B::FrozenPeaks
                    | B::StonyPeaks
                    | B::SnowySlopes
                    | B::Desert
                    | B::Badlands
                    | B::WoodedBadlands
                    | B::ErodedBadlands
                    | B::Beach
                    | B::SnowyBeach
                    | B::StonyShore
                    | B::Swamp
                    | B::MangroveSwamp
                    | B::DeepDark
                    | B::Ocean
                    | B::DeepOcean
                    | B::ColdOcean
                    | B::DeepColdOcean
                    | B::LukewarmOcean
                    | B::DeepLukewarmOcean
                    | B::WarmOcean
                    | B::FrozenOcean
                    | B::DeepFrozenOcean
                    | B::River
                    | B::FrozenRiver
            )
        };
        match biome {
            None => table.extend_from_slice(farm),
            Some(b) => {
                if animal(b) {
                    table.extend_from_slice(farm);
                }
                let taiga = matches!(
                    b,
                    B::Taiga | B::SnowyTaiga | B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga
                );
                let mega = matches!(b, B::OldGrowthPineTaiga | B::OldGrowthSpruceTaiga);
                let snowy = matches!(
                    b,
                    B::SnowyPlains
                        | B::IceSpikes
                        | B::SnowyTaiga
                        | B::SnowySlopes
                        | B::Grove
                        | B::FrozenPeaks
                        | B::SnowyBeach
                );
                let jungle = matches!(b, B::Jungle | B::SparseJungle | B::BambooJungle);
                // (plaines : cheval 4, âne 1 ; savane : cheval 1, lama 8 ; collines venteuses : lama 5)
                if matches!(b, B::Plains | B::SunflowerPlains) {
                    table.extend_from_slice(&[(S::Horse, 4), (S::Donkey, 1)]);
                }
                if matches!(b, B::Savanna | B::SavannaPlateau | B::WindsweptSavanna) {
                    table.extend_from_slice(&[(S::Horse, 1), (S::Llama, 8)]);
                }
                if matches!(
                    b,
                    B::WindsweptHills | B::WindsweptGravellyHills | B::WindsweptForest
                ) {
                    table.push((S::Llama, 5));
                }
                // (taïgas : loup 8 et lapin 4 hors des vieilles taïgas, renard 8 dans toutes)
                if taiga && !mega {
                    table.extend_from_slice(&[(S::Wolf, 8), (S::Rabbit, 4)]);
                }
                if taiga || b == B::Grove {
                    table.push((S::Fox, 8));
                }
                // (lapin dans la neige, et 20 dans la forêt de fleurs ; ours polaire 1 sur la neige)
                if snowy && !taiga {
                    table.push((S::Rabbit, 4));
                }
                if b == B::FlowerForest {
                    table.push((S::Rabbit, 20));
                }
                if snowy {
                    table.push((S::PolarBear, 1));
                }
                // (jungle : ocelot 30, perroquet 40, panda 10 ; 40 dans la jungle de bambous)
                if jungle {
                    table.extend_from_slice(&[
                        (S::Ocelot, 30),
                        (S::Parrot, 40),
                        (S::Panda, if b == B::BambooJungle { 40 } else { 10 }),
                    ]);
                }
                if b == B::MushroomFields {
                    table.push((S::Mooshroom, 8));
                }
                if b == B::Beach {
                    table.push((S::Turtle, 8));
                }
                // Sans fichier de règles dans le jeu : poids choisis à la main
                if matches!(b, B::JaggedPeaks | B::FrozenPeaks | B::SnowySlopes) {
                    table.push((S::Goat, 10));
                }
                if matches!(b, B::Swamp | B::MangroveSwamp) {
                    table.push((S::Frog, 10));
                }
                if matches!(
                    b,
                    B::Savanna
                        | B::SavannaPlateau
                        | B::Badlands
                        | B::WoodedBadlands
                        | B::ErodedBadlands
                ) {
                    table.push((S::Armadillo, 10));
                }
                if matches!(
                    b,
                    B::FlowerForest | B::Meadow | B::CherryGrove | B::SunflowerPlains
                ) {
                    table.push((S::Bee, 6));
                }
                if b == B::Meadow {
                    table.push((S::Donkey, 3));
                }
                if b == B::Desert {
                    table.push((S::Rabbit, 4));
                }
            }
        }
        // (règles du jeu lues dans `spawn_rules`, s'il y en a)
        let ground = self.surface_y(x, z, near_y).unwrap_or(near_y);
        {
            use Species as S;
            const ANIMALS: [Species; 16] = [
                S::Sheep,
                S::Pig,
                S::Chicken,
                S::Cow,
                S::Horse,
                S::Donkey,
                S::Llama,
                S::Wolf,
                S::Rabbit,
                S::Fox,
                S::PolarBear,
                S::Ocelot,
                S::Parrot,
                S::Panda,
                S::Mooshroom,
                S::Turtle,
            ];
            self.ruled_table(&mut table, &ANIMALS, biome, Place::Surface, ground);
        }
        let Some(species) = pick_weighted(&mut self.mob_rng, &table) else {
            return;
        };
        // Taille du troupeau, part de petits et pelage commun (règles du jeu)
        // (tailles de groupe : « minecraft:herd » des règles d'apparition du jeu ; chèvre,
        // grenouille, tatou et abeille n'en ont pas)
        let (mut lo, mut hi, babies) = match species {
            Species::Rabbit if biome == Some(B::FlowerForest) => (2, 4, 0),
            Species::Rabbit => (2, 3, 0),
            Species::Sheep | Species::Cow => (2, 3, 0),
            Species::Pig => (1, 3, 0),
            Species::Chicken => (2, 4, 0),
            Species::Mooshroom => (4, 8, 5),
            Species::Goat => (1, 3, 5),
            Species::Llama
                if matches!(
                    biome,
                    Some(B::Savanna | B::SavannaPlateau | B::WindsweptSavanna)
                ) =>
            {
                (4, 4, 10)
            }
            Species::Llama => (4, 6, 10),
            Species::Horse => (2, 6, 20),
            Species::Donkey => (2, 6, 20),
            Species::Wolf => (4, 4, 10),
            Species::Fox => (2, 4, 10),
            Species::PolarBear => (1, 2, 30),
            Species::Turtle => (2, 6, 10),
            Species::Frog => (2, 5, 0),
            Species::Panda => (1, 2, 20),
            Species::Ocelot => (1, 2, 0),
            Species::Parrot => (1, 2, 0),
            Species::Armadillo => (1, 2, 10),
            Species::Bee => (2, 3, 0),
            _ => (2, 4, 0),
        };
        if let Some((a, b)) = self.ruled_herd(species, biome, Place::Surface, ground) {
            (lo, hi) = (a, b);
        }
        let herd_variant = match species {
            Species::Rabbit => match biome {
                Some(B::Desert) => 4,
                Some(B::SnowyPlains | B::IceSpikes | B::SnowySlopes | B::Grove | B::SnowyTaiga) => {
                    if self.mob_rng.below(5) == 0 {
                        3
                    } else {
                        1
                    }
                }
                _ => [0, 0, 2, 5][self.mob_rng.below(4) as usize],
            },
            // Robe du cheval (7 couleurs), lama (crème, blanc, marron, gris)
            Species::Horse => self.mob_rng.below(7) as i32,
            Species::Llama => self.mob_rng.below(4) as i32,
            // Renard roux, ou arctique dans la neige ; grenouille tempérée, ou chaude dans la
            // mangrove ; cinq couleurs de perroquet
            Species::Fox => matches!(biome, Some(B::SnowyTaiga | B::Grove)) as i32,
            Species::Frog => {
                if biome == Some(B::MangroveSwamp) {
                    2
                } else {
                    0
                }
            }
            Species::Parrot => self.mob_rng.below(5) as i32,
            _ => 0,
        };
        let count = lo + self.mob_rng.below(hi - lo + 1);
        let g = &self.world.generator().blocks;
        let (grass, sand, snow, snow_layer) = (g.grass, g.sand, g.snow, g.snow_layer);
        for _ in 0..count {
            let (dx, dz) = (
                self.mob_rng.below(5) as i32 - 2,
                self.mob_rng.below(5) as i32 - 2,
            );
            let (bx, bz) = (x + dx, z + dz);
            let Some(y) = self.surface_y(bx, bz, near_y) else {
                continue;
            };
            let below = self.mob_get(bx, y - 1, bz);
            let ok = match species {
                Species::Rabbit => {
                    below == grass || below == sand || below == snow || below == snow_layer
                }
                // Sommets, collines et champs de champignons : tout sol solide
                Species::Goat
                | Species::Llama
                | Species::Mooshroom
                | Species::Wolf
                | Species::Fox
                | Species::PolarBear
                | Species::Frog
                | Species::Armadillo
                | Species::Parrot
                | Species::Panda
                | Species::Ocelot
                | Species::Bee => true,
                Species::Turtle => below == sand,
                _ => below == grass,
            };
            if !ok {
                continue;
            }
            let baby = babies > 0 && self.mob_rng.below(100) < babies;
            let mark = if species == Species::Horse {
                self.mob_rng.below(5) as i32
            } else {
                0
            };
            // Chèvre « hurleuse » : 2 sur 100
            let variant = if species == Species::Goat {
                (self.mob_rng.below(100) < 2) as i32
            } else {
                herd_variant
            };
            let id = self.add_mob(species, (bx as f32 + 0.5, y as f32, bz as f32 + 0.5));
            if let Some(m) = self.mobs.get_mut(&id) {
                m.variant = variant;
                m.mark = mark;
                if baby {
                    m.age = -GROW_TICKS;
                }
            }
        }
    }

    /// Hauteur où se tenir au sommet de cette colonne (deux blocs libres sur un sol solide),
    /// cherchée dans les 64 blocs autour de `near` (la hauteur du joueur).
    pub(super) fn surface_y(&self, x: i32, z: i32, near: i32) -> Option<i32> {
        let water = self.world.generator().blocks.water;
        let mut y = (near + 64).min(crate::world::MAX_Y - 2);
        let bottom = (near - 64).max(crate::world::MIN_Y + 1);
        while y > bottom {
            // (le feuillage et les troncs ne sont pas un sol : on regarde dessous)
            if !self.mob_free(x, y - 1, z) && self.canopy(self.mob_get(x, y - 1, z)) {
                y -= 1;
                continue;
            }
            if !self.mob_free(x, y - 1, z) {
                if self.mob_get(x, y - 1, z) == water
                    || !self.mob_free(x, y, z)
                    || !self.mob_free(x, y + 1, z)
                {
                    return None;
                }
                return Some(y);
            }
            if self.mob_get(x, y - 1, z) == water {
                return None; // eau en surface
            }
            y -= 1;
        }
        None
    }

    /// Feuillage, tronc ou liane : là où une créature ne doit pas apparaître.
    pub(super) fn canopy(&self, state: u32) -> bool {
        self.block_name_of(state)
            .map(|n| {
                n.contains("leaves")
                    || n.ends_with("_log")
                    || n.ends_with("_wood")
                    || n.ends_with("_stem")
                    || n.contains("vine")
                    || n.contains("mangrove_roots")
            })
            .unwrap_or(false)
    }

    /// Des monstres apparaissent : réglage `spawn-monsters` (ou règle doMobSpawning), et pas
    /// en paisible.
    pub(in crate::server) fn monsters_spawn(&self) -> bool {
        self.cfg.spawn_monsters && self.cfg.difficulty != Difficulty::Peaceful
    }

    /// Paisible : les monstres disparaissent, comme dans le jeu (une fois par seconde, pour
    /// ceux d'une commande, d'un plugin ou d'un chunk relu). Restent les créatures neutres
    /// (ours polaire, abeille, dauphin, nautile) et les boss, dont la barre est à part.
    pub(in crate::server) fn peaceful_sweep(&mut self) {
        if self.cfg.difficulty != Difficulty::Peaceful || !self.tick.is_multiple_of(20) {
            return;
        }
        let gone: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| {
                m.hostile().is_some()
                    && !matches!(
                        m.species,
                        Species::PolarBear
                            | Species::Bee
                            | Species::Dolphin
                            | Species::Nautilus
                            | Species::Wither
                            | Species::EnderDragon
                    )
            })
            .map(|m| m.id)
            .collect();
        for id in gone {
            self.remove_mob(id);
        }
    }

    /// Les créatures de plugin qui ont une règle `spawn` apparaissent d'elles-mêmes autour
    /// des joueurs (de 24 à 48 blocs), une fois par seconde au plus par joueur et par sorte.
    pub(super) fn plugin_creature_spawns(&mut self, night: bool) {
        // (nom, règle, hostile, nageuse : elle apparaît dans l'eau)
        let rules: Vec<(String, crate::entity::custom::SpawnRule, bool, bool)> =
            crate::entity::custom::names()
                .into_iter()
                .filter_map(|n| {
                    let (_, def) = crate::entity::custom::find(&n)?;
                    let hostile = def.hostile.unwrap_or(false);
                    let swims = Species::from_id(&def.looks)
                        .and_then(|s| s.swims())
                        .is_some();
                    def.spawn.map(|r| (n, r, hostile, swims))
                })
                .collect();
        if rules.is_empty() {
            return;
        }
        let dimension = match self.world.generator().kind {
            crate::world::generator::Kind::Nether => "nether",
            crate::world::generator::Kind::End => "end",
            _ => "overworld",
        };
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
            })
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        let water = self.world.generator().blocks.water;
        for (name, rule, hostile, swims) in rules {
            if (hostile && !self.monsters_spawn()) || (!hostile && !self.cfg.spawn_animals) {
                continue;
            }
            if !rule.dimension.is_empty() && rule.dimension != dimension {
                continue;
            }
            for &(px, py, pz) in &players {
                if self.mobs.len() >= MAX_MOBS || self.mob_rng.below(1000) >= rule.weight {
                    continue;
                }
                let around = self
                    .mobs
                    .values()
                    .filter(|m| {
                        m.dead.is_none()
                            && m.custom
                                .and_then(crate::entity::custom::get)
                                .map(|d| d.name == name)
                                .unwrap_or(false)
                            && (m.pos.0 - px).powi(2) + (m.pos.2 - pz).powi(2) < 64.0 * 64.0
                    })
                    .count() as u32;
                if around >= rule.max_nearby {
                    continue;
                }
                let angle = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
                let far = 24.0 + self.mob_rng.unit() as f32 * 24.0;
                let (x, z) = (
                    (px + angle.cos() * far).floor() as i32,
                    (pz + angle.sin() * far).floor() as i32,
                );
                // (une nageuse : dans l'eau, entre 8 blocs au-dessus et 16 sous le joueur)
                let spot = if swims {
                    let top = (py.floor() as i32 + 8).min(crate::world::MAX_Y - 1);
                    if self.world.is_ready(x >> 4, z >> 4) {
                        (0..24)
                            .map(|d| top - d)
                            .filter(|y| crate::world::World::in_bounds(*y))
                            .find(|y| self.mob_get(x, *y, z) == water)
                    } else {
                        None
                    }
                } else {
                    self.floor_below(x, py.floor() as i32 + 8, z)
                };
                let Some(y) = spot else {
                    continue;
                };
                let lit = match rule.light {
                    1 => self.dark_for_monsters(x, y, z, night),
                    2 => {
                        let l = self.light_at(x, y, z);
                        l.block >= 9 || l.sky_now(night) >= 9
                    }
                    _ => true,
                };
                if !lit {
                    continue;
                }
                if !rule.biomes.is_empty() {
                    let biome = self
                        .world
                        .generator()
                        .vanilla()
                        .map(|v| v.surface_biome_at(x, z).name());
                    if !biome
                        .map(|b| rule.biomes.iter().any(|r| r == b))
                        .unwrap_or(false)
                    {
                        continue;
                    }
                }
                let span = rule.group.1 - rule.group.0 + 1;
                let count = (rule.group.0 + self.mob_rng.below(span)).min(rule.max_nearby - around);
                for k in 0..count {
                    let (gx, gz) = if k == 0 {
                        (x, z)
                    } else {
                        (
                            x + self.mob_rng.below(5) as i32 - 2,
                            z + self.mob_rng.below(5) as i32 - 2,
                        )
                    };
                    let found = if swims {
                        (self.world.is_ready(gx >> 4, gz >> 4) && self.mob_get(gx, y, gz) == water)
                            .then_some(y)
                    } else {
                        self.floor_below(gx, y + 2, gz)
                    };
                    let Some(gy) = found else {
                        continue;
                    };
                    let before = self.last_summoned;
                    let pos = (gx as f32 + 0.5, gy as f32, gz as f32 + 0.5);
                    if self.summon_mob(&name, pos, false, false).is_err() {
                        break;
                    }
                    // (apparue d'elle-même : elle disparaît loin de tout joueur)
                    if let Some(id) = self.last_summoned.filter(|id| Some(*id) != before) {
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.natural = true;
                        }
                    }
                }
            }
        }
    }

    /// Un seau de poisson, d'axolotl ou de têtard vidé : la créature retrouve l'eau.
    pub(in crate::server) fn bucket_release(&mut self, bucket: &str, at: (i32, i32, i32)) {
        let Some(species) = Species::ALL
            .into_iter()
            .find(|s| s.bucket() == Some(bucket))
        else {
            return;
        };
        if self.mobs.len() >= MAX_MOBS {
            return;
        }
        let id = self.add_mob(
            species,
            (at.0 as f32 + 0.5, at.1 as f32 + 0.1, at.2 as f32 + 0.5),
        );
        let variant = if species == Species::Axolotl {
            axolotl_color(&mut self.mob_rng)
        } else {
            0
        };
        if let Some(m) = self.mobs.get_mut(&id) {
            m.variant = variant;
        }
    }

    /// `/summon` : fait apparaître un animal (pelage, robe, qualités tirés au sort comme à
    /// l'apparition naturelle). `baby` : un petit (événement « minecraft:entity_born »).
    pub(in crate::server) fn summon_mob(
        &mut self,
        name: &str,
        pos: (f32, f32, f32),
        baby: bool,
        tamed: bool,
    ) -> Result<(), String> {
        // Créature créée par un plugin : celle du jeu dont elle part, avec sa fiche
        let custom = crate::entity::custom::find(&name.to_ascii_lowercase());
        let base = custom
            .as_ref()
            .map(|(_, def)| def.looks.clone())
            .unwrap_or_else(|| name.to_string());
        let short = base.trim_start_matches("minecraft:").to_ascii_lowercase();
        let Some(species) = Species::from_id(&format!("minecraft:{}", short)) else {
            return Err(format!(
                "Basalt ne sait pas encore faire apparaître : {}",
                base
            ));
        };
        if !pos.1.is_finite()
            || pos.1 < crate::world::MIN_Y as f32
            || pos.1 > crate::world::MAX_Y as f32
        {
            return Err("Position hors du monde".into());
        }
        let variant = match species {
            Species::Horse => self.mob_rng.below(7) as i32,
            Species::Llama => self.mob_rng.below(4) as i32,
            Species::Goat => (self.mob_rng.below(100) < 2) as i32,
            Species::Cat => self.cat_variant(),
            Species::Villager => self.villager_job(),
            // Slime : petit, moyen ou gros
            Species::Slime | Species::MagmaCube => [1, 2, 4][self.mob_rng.below(3) as usize],
            Species::Fox => self.mob_rng.below(2) as i32,
            Species::Frog => self.mob_rng.below(3) as i32,
            Species::Parrot => self.mob_rng.below(5) as i32,
            Species::Axolotl => axolotl_color(&mut self.mob_rng),
            _ => 0,
        };
        // (un warden invoqué sort de terre, comme celui qu'appelle un hurleur sculk)
        let emerging = species == Species::Warden;
        let mark = if species == Species::Horse {
            self.mob_rng.below(5) as i32
        } else {
            0
        };
        let id = self.add_mob(species, pos);
        self.last_summoned = Some(id);
        if let Some(m) = self.mobs.get_mut(&id) {
            if emerging {
                m.act = WardenAct::Emerging;
            }
            m.variant = variant;
            m.mark = mark;
            if species.cube() {
                m.max_health = (variant * variant) as f32;
                m.health = m.max_health;
            }
            if baby {
                m.age = -GROW_TICKS;
            }
            // Événement « minecraft:on_tame » du jeu : une monture déjà apprivoisée
            m.tamed = tamed && species.mount();
            if let Some((rank, def)) = &custom {
                m.take_custom(*rank, def, true);
            }
        }
        // Écouteurs : une créature apparaît (annulé, elle n'apparaît pas)
        if self.plugins.listens("CreatureSpawnEvent") {
            let out = self.fire("CreatureSpawnEvent", vec![("entity", self.mob_json(id))]);
            if super::cancelled(&out) {
                self.remove_mob(id);
                return Ok(());
            }
        }
        // Son chunk compte désormais parmi ceux qui sont en mémoire (sinon il serait rangé aussitôt)
        let chunk = mob_store::chunk_of(pos.0, pos.2);
        if !self.mob_chunks.contains(&chunk) {
            if let Some(region) = self.mob_store.region(mob_store::region_of(chunk)) {
                for r in region.chunks.remove(&chunk).unwrap_or_default() {
                    self.spawn_record(r);
                }
                self.mob_chunks.insert(chunk);
            }
        }
        Ok(())
    }
}
