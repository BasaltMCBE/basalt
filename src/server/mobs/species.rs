//! Les espèces de créatures et leurs qualités, d'après les fiches du jeu : vie, taille,
//! vitesse, nourriture, butin, comportement.

use super::*;

/// Espèces connues.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::server) enum Species {
    Cow,
    Pig,
    Sheep,
    Chicken,
    Rabbit,
    Mooshroom,
    Goat,
    Llama,
    Horse,
    Donkey,
    Mule,
    Wolf,
    Cat,
    Villager,
    IronGolem,
    /// Monstres : ils s'en prennent aux joueurs qu'ils voient
    Zombie,
    Spider,
    Skeleton,
    Stray,
    Creeper,
    Husk,
    Drowned,
    ZombieVillager,
    CaveSpider,
    Silverfish,
    WitherSkeleton,
    Vindicator,
    Pillager,
    Enderman,
    Slime,
    Witch,
    /// Créatures volantes
    Blaze,
    Ghast,
    Phantom,
    /// Le reste du bestiaire du jeu : comportement générique (promenade, vol, nage ou
    /// attaque au contact), sans leurs particularités
    Fox,
    Ocelot,
    Panda,
    PolarBear,
    Turtle,
    Frog,
    Camel,
    Sniffer,
    Armadillo,
    Strider,
    SnowGolem,
    SkeletonHorse,
    ZombieHorse,
    TraderLlama,
    WanderingTrader,
    Bat,
    Bee,
    Parrot,
    Allay,
    Cod,
    Salmon,
    TropicalFish,
    Pufferfish,
    Squid,
    GlowSquid,
    Dolphin,
    Axolotl,
    Tadpole,
    Piglin,
    PiglinBrute,
    ZombifiedPiglin,
    Hoglin,
    Zoglin,
    MagmaCube,
    Endermite,
    Ravager,
    Evoker,
    Bogged,
    Warden,
    /// Arrivées plus tard dans le jeu (voir `mobs/kin.rs` et les modules voisins)
    Guardian,
    ElderGuardian,
    Shulker,
    Breeze,
    Vex,
    Creaking,
    CopperGolem,
    HappyGhast,
    Nautilus,
    ZombieNautilus,
    CamelHusk,
    Parched,
    SulfurCube,
    /// Les deux boss (voir `mobs/boss.rs`)
    Wither,
    EnderDragon,
    /// Cristal de l'End (pas une créature : une entité immobile qui soigne le dragon)
    EndCrystal,
}

/// Basalt sait-il faire vivre cette créature du jeu (`minecraft:cow`) ?
pub(in crate::server) fn species_known(id: &str) -> bool {
    Species::from_id(id).is_some()
}

/// Les créatures du jeu que Basalt sait faire vivre.
pub(in crate::server) fn species_names() -> Vec<&'static str> {
    Species::ALL.iter().map(|s| s.id()).collect()
}

impl Species {
    pub(super) const ALL: [Species; 89] = [
        Species::Cow,
        Species::Pig,
        Species::Sheep,
        Species::Chicken,
        Species::Rabbit,
        Species::Mooshroom,
        Species::Goat,
        Species::Llama,
        Species::Horse,
        Species::Donkey,
        Species::Mule,
        Species::Wolf,
        Species::Cat,
        Species::Villager,
        Species::IronGolem,
        Species::Zombie,
        Species::Spider,
        Species::Skeleton,
        Species::Stray,
        Species::Creeper,
        Species::Husk,
        Species::Drowned,
        Species::ZombieVillager,
        Species::CaveSpider,
        Species::Silverfish,
        Species::WitherSkeleton,
        Species::Vindicator,
        Species::Pillager,
        Species::Enderman,
        Species::Slime,
        Species::Witch,
        Species::Blaze,
        Species::Ghast,
        Species::Phantom,
        Species::Fox,
        Species::Ocelot,
        Species::Panda,
        Species::PolarBear,
        Species::Turtle,
        Species::Frog,
        Species::Camel,
        Species::Sniffer,
        Species::Armadillo,
        Species::Strider,
        Species::SnowGolem,
        Species::SkeletonHorse,
        Species::ZombieHorse,
        Species::TraderLlama,
        Species::WanderingTrader,
        Species::Bat,
        Species::Bee,
        Species::Parrot,
        Species::Allay,
        Species::Cod,
        Species::Salmon,
        Species::TropicalFish,
        Species::Pufferfish,
        Species::Squid,
        Species::GlowSquid,
        Species::Dolphin,
        Species::Axolotl,
        Species::Tadpole,
        Species::Piglin,
        Species::PiglinBrute,
        Species::ZombifiedPiglin,
        Species::Hoglin,
        Species::Zoglin,
        Species::MagmaCube,
        Species::Endermite,
        Species::Ravager,
        Species::Evoker,
        Species::Bogged,
        Species::Warden,
        Species::Guardian,
        Species::ElderGuardian,
        Species::Shulker,
        Species::Breeze,
        Species::Vex,
        Species::Creaking,
        Species::CopperGolem,
        Species::HappyGhast,
        Species::Nautilus,
        Species::ZombieNautilus,
        Species::CamelHusk,
        Species::Parched,
        Species::SulfurCube,
        Species::Wither,
        Species::EnderDragon,
        Species::EndCrystal,
    ];

    /// Monstre : (dégâts d'un coup, distance à laquelle il repère un joueur, son nom dans le
    /// message de mort). None pour une créature paisible.
    pub(super) fn hostile(self) -> Option<(f32, f32, &'static str)> {
        match self {
            Species::Zombie => Some((3.0, 24.0, "un zombie")),
            Species::Spider => Some((2.0, 16.0, "une araignée")),
            Species::Skeleton => Some((2.0, 16.0, "un squelette")),
            Species::Stray => Some((2.0, 16.0, "un vagabond")),
            Species::Creeper => Some((0.0, 16.0, "un creeper")),
            Species::Husk => Some((3.0, 24.0, "un zombie momifié")),
            Species::Drowned => Some((3.0, 24.0, "un noyé")),
            Species::ZombieVillager => Some((3.0, 24.0, "un zombie-villageois")),
            Species::CaveSpider => Some((2.0, 16.0, "une araignée venimeuse")),
            Species::Silverfish => Some((1.0, 16.0, "un poisson d'argent")),
            Species::WitherSkeleton => Some((8.0, 16.0, "un wither squelette")),
            Species::Vindicator => Some((13.0, 16.0, "un vindicateur")),
            Species::Pillager => Some((3.0, 16.0, "un pillard")),
            Species::Enderman => Some((7.0, 64.0, "un enderman")),
            Species::Slime => Some((2.0, 16.0, "un slime")),
            Species::Witch => Some((0.0, 16.0, "une sorcière")),
            Species::Blaze => Some((0.0, 48.0, "un blaze")),
            Species::Ghast => Some((0.0, 64.0, "un ghast")),
            Species::Phantom => Some((6.0, 64.0, "un phantom")),
            Species::Piglin => Some((5.0, 16.0, "un piglin")),
            Species::PiglinBrute => Some((7.0, 16.0, "un piglin barbare")),
            Species::ZombifiedPiglin => Some((5.0, 16.0, "un piglin zombifié")),
            Species::Hoglin => Some((6.0, 16.0, "un hoglin")),
            Species::Zoglin => Some((6.0, 16.0, "un zoglin")),
            Species::MagmaCube => Some((4.0, 16.0, "un cube de magma")),
            Species::Endermite => Some((2.0, 16.0, "une endermite")),
            Species::Ravager => Some((12.0, 24.0, "un ravageur")),
            // (l'évocateur ne frappe pas : il fait jaillir des crocs, voir `cast_fangs`)
            Species::Evoker => Some((0.0, 16.0, "un évocateur")),
            Species::Bogged => Some((2.0, 16.0, "un squelette des marais")),
            Species::Warden => Some((30.0, 24.0, "un warden")),
            // (le rayon du gardien : voir `guardian_think` ; ses dégâts au contact sont ceux de ses piquants)
            Species::Guardian => Some((6.0, 16.0, "un gardien")),
            Species::ElderGuardian => Some((8.0, 16.0, "un grand gardien")),
            Species::Shulker => Some((4.0, 16.0, "un shulker")),
            Species::Breeze => Some((1.0, 16.0, "un breeze")),
            Species::Vex => Some((3.0, 16.0, "un vex")),
            Species::Creaking => Some((3.0, 24.0, "un grinceur")),
            Species::ZombieNautilus => Some((3.0, 16.0, "un nautile zombie")),
            Species::Parched => Some((2.0, 16.0, "un desséché")),
            Species::Wither => Some((5.0, 64.0, "le Wither")),
            Species::EnderDragon => Some((10.0, 150.0, "l'Ender Dragon")),
            Species::Nautilus => Some((3.0, 16.0, "un nautile")),
            // Neutres : ils ne répondent qu'aux coups (voir `neutral`)
            Species::PolarBear => Some((6.0, 16.0, "un ours polaire")),
            Species::Bee => Some((2.0, 16.0, "une abeille")),
            Species::Dolphin => Some((3.0, 16.0, "un dauphin")),
            _ => None,
        }
    }

    /// Prend feu au soleil, comme le zombie et le squelette du jeu.
    pub(super) fn burns(self) -> bool {
        matches!(
            self,
            Species::Zombie
                | Species::Skeleton
                | Species::Stray
                | Species::Drowned
                | Species::ZombieVillager
                | Species::Phantom
                | Species::Bogged
                | Species::ZombieNautilus
        )
    }

    /// Tireur : (projectile, dégâts, ticks entre deux tirs, portée en blocs).
    pub(super) fn ranged(self) -> Option<(&'static str, f32, u32, f32)> {
        match self {
            Species::Skeleton | Species::Stray | Species::Bogged => {
                Some(("minecraft:arrow", 3.0, 60, 15.0))
            }
            // (le desséché tire des flèches de faiblesse : voir `Shot::tipped`)
            Species::Parched => Some(("minecraft:arrow", 3.0, 60, 15.0)),
            // (la charge de vent du breeze : un coup léger et une rafale qui repousse)
            Species::Breeze => Some(("minecraft:breeze_wind_charge_projectile", 1.0, 40, 16.0)),
            Species::Pillager => Some(("minecraft:arrow", 4.0, 50, 8.0)),
            Species::Witch => Some(("minecraft:splash_potion", 0.0, 60, 10.0)),
            Species::Blaze => Some(("minecraft:small_fireball", 5.0, 30, 48.0)),
            Species::Ghast => Some(("minecraft:fireball", 6.0, 60, 64.0)),
            _ => None,
        }
    }

    /// Multiplicateur de vitesse en poursuite (« speed_multiplier » de l'attaque dans les
    /// fichiers du jeu) : la plupart des monstres poursuivent à leur vitesse de marche.
    pub(super) fn chase(self) -> f32 {
        match self {
            Species::Creeper | Species::WitherSkeleton => 1.25,
            // (en colère, l'enderman passe de 0,3 à 0,45)
            Species::Enderman => 1.5,
            _ => 1.0,
        }
    }

    /// Créature volante : sa vitesse de vol, en blocs par tick (None : elle marche).
    pub(super) fn flies(self) -> Option<f32> {
        match self {
            Species::Blaze => Some(0.12),
            Species::Ghast => Some(0.08),
            Species::Phantom => Some(0.3),
            Species::Bat => Some(0.1),
            // (« flying_speed » 0.15 des fiches du jeu)
            Species::Bee => Some(0.15),
            Species::Parrot => Some(0.12),
            Species::Allay => Some(0.1),
            // (« flying_speed » des fiches du jeu ; le vex traverse les murs, voir `fly_physics`)
            Species::Vex => Some(0.2),
            Species::HappyGhast => Some(0.09),
            _ => None,
        }
    }

    /// Créature aquatique : sa vitesse de nage, en blocs par tick (None : elle ne vit pas dans l'eau).
    pub(super) fn swims(self) -> Option<f32> {
        match self {
            Species::Cod => Some(0.08),
            Species::Salmon => Some(0.08),
            Species::TropicalFish => Some(0.08),
            Species::Pufferfish => Some(0.06),
            Species::Squid => Some(0.05),
            Species::GlowSquid => Some(0.05),
            Species::Dolphin => Some(0.2),
            Species::Axolotl => Some(0.06),
            Species::Tadpole => Some(0.05),
            // (« underwater_movement » des fiches du jeu)
            Species::Guardian => Some(0.12),
            Species::ElderGuardian => Some(0.1),
            Species::Nautilus => Some(0.12),
            Species::ZombieNautilus => Some(0.1),
            _ => None,
        }
    }

    /// Neutre : il ne s'en prend qu'au joueur qui l'a frappé (l'enderman).
    pub(super) fn neutral(self) -> bool {
        matches!(
            self,
            Species::Enderman
                | Species::ZombifiedPiglin
                | Species::PolarBear
                | Species::Bee
                | Species::Dolphin
                | Species::Nautilus
                | Species::Panda
        )
    }

    /// Points d'armure naturels (ceux du jeu) : chaque point retire 4 % des dégâts reçus.
    pub(super) fn armor(self) -> u32 {
        match self {
            Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager => 2,
            Species::WitherSkeleton => 4,
            Species::Wither => 4,
            _ => 0,
        }
    }

    /// Grimpe aux murs, comme les araignées du jeu.
    pub(super) fn climbs(self) -> bool {
        matches!(self, Species::Spider | Species::CaveSpider)
    }

    /// Explose au contact : la puissance de l'explosion (3 pour le creeper).
    pub(super) fn explodes(self) -> Option<f32> {
        (self == Species::Creeper).then_some(3.0)
    }

    /// Ce qu'il tient en main (montré aux joueurs).
    pub(super) fn held(self) -> Option<&'static str> {
        match self {
            Species::Skeleton | Species::Stray => Some("minecraft:bow"),
            Species::WitherSkeleton => Some("minecraft:stone_sword"),
            Species::Vindicator => Some("minecraft:iron_axe"),
            Species::Pillager => Some("minecraft:crossbow"),
            Species::Piglin | Species::ZombifiedPiglin => Some("minecraft:golden_sword"),
            Species::PiglinBrute => Some("minecraft:golden_axe"),
            Species::Bogged | Species::Parched => Some("minecraft:bow"),
            Species::Vex => Some("minecraft:iron_sword"),
            _ => None,
        }
    }

    pub(in crate::server) fn id(self) -> &'static str {
        match self {
            Species::Cow => "minecraft:cow",
            Species::Pig => "minecraft:pig",
            Species::Sheep => "minecraft:sheep",
            Species::Chicken => "minecraft:chicken",
            Species::Rabbit => "minecraft:rabbit",
            Species::Mooshroom => "minecraft:mooshroom",
            Species::Goat => "minecraft:goat",
            Species::Llama => "minecraft:llama",
            Species::Horse => "minecraft:horse",
            Species::Donkey => "minecraft:donkey",
            Species::Mule => "minecraft:mule",
            Species::Wolf => "minecraft:wolf",
            Species::Zombie => "minecraft:zombie",
            Species::Spider => "minecraft:spider",
            Species::Skeleton => "minecraft:skeleton",
            Species::Stray => "minecraft:stray",
            Species::Creeper => "minecraft:creeper",
            Species::Husk => "minecraft:husk",
            Species::Drowned => "minecraft:drowned",
            Species::ZombieVillager => "minecraft:zombie_villager_v2",
            Species::CaveSpider => "minecraft:cave_spider",
            Species::Silverfish => "minecraft:silverfish",
            Species::WitherSkeleton => "minecraft:wither_skeleton",
            Species::Vindicator => "minecraft:vindicator",
            Species::Pillager => "minecraft:pillager",
            Species::Enderman => "minecraft:enderman",
            Species::Slime => "minecraft:slime",
            Species::Witch => "minecraft:witch",
            Species::Blaze => "minecraft:blaze",
            Species::Ghast => "minecraft:ghast",
            Species::Phantom => "minecraft:phantom",
            Species::Cat => "minecraft:cat",
            Species::Villager => "minecraft:villager_v2",
            Species::IronGolem => "minecraft:iron_golem",
            Species::Fox => "minecraft:fox",
            Species::Ocelot => "minecraft:ocelot",
            Species::Panda => "minecraft:panda",
            Species::PolarBear => "minecraft:polar_bear",
            Species::Turtle => "minecraft:turtle",
            Species::Frog => "minecraft:frog",
            Species::Camel => "minecraft:camel",
            Species::Sniffer => "minecraft:sniffer",
            Species::Armadillo => "minecraft:armadillo",
            Species::Strider => "minecraft:strider",
            Species::SnowGolem => "minecraft:snow_golem",
            Species::SkeletonHorse => "minecraft:skeleton_horse",
            Species::ZombieHorse => "minecraft:zombie_horse",
            Species::TraderLlama => "minecraft:trader_llama",
            Species::WanderingTrader => "minecraft:wandering_trader",
            Species::Bat => "minecraft:bat",
            Species::Bee => "minecraft:bee",
            Species::Parrot => "minecraft:parrot",
            Species::Allay => "minecraft:allay",
            Species::Cod => "minecraft:cod",
            Species::Salmon => "minecraft:salmon",
            Species::TropicalFish => "minecraft:tropicalfish",
            Species::Pufferfish => "minecraft:pufferfish",
            Species::Squid => "minecraft:squid",
            Species::GlowSquid => "minecraft:glow_squid",
            Species::Dolphin => "minecraft:dolphin",
            Species::Axolotl => "minecraft:axolotl",
            Species::Tadpole => "minecraft:tadpole",
            Species::Piglin => "minecraft:piglin",
            Species::PiglinBrute => "minecraft:piglin_brute",
            Species::ZombifiedPiglin => "minecraft:zombie_pigman",
            Species::Hoglin => "minecraft:hoglin",
            Species::Zoglin => "minecraft:zoglin",
            Species::Guardian => "minecraft:guardian",
            Species::ElderGuardian => "minecraft:elder_guardian",
            Species::Shulker => "minecraft:shulker",
            Species::Breeze => "minecraft:breeze",
            Species::Vex => "minecraft:vex",
            Species::Creaking => "minecraft:creaking",
            Species::CopperGolem => "minecraft:copper_golem",
            Species::HappyGhast => "minecraft:happy_ghast",
            Species::Nautilus => "minecraft:nautilus",
            Species::ZombieNautilus => "minecraft:zombie_nautilus",
            Species::CamelHusk => "minecraft:camel_husk",
            Species::Parched => "minecraft:parched",
            Species::SulfurCube => "minecraft:sulfur_cube",
            Species::Wither => "minecraft:wither",
            Species::EnderDragon => "minecraft:ender_dragon",
            Species::EndCrystal => "minecraft:ender_crystal",
            Species::MagmaCube => "minecraft:magma_cube",
            Species::Endermite => "minecraft:endermite",
            Species::Ravager => "minecraft:ravager",
            Species::Evoker => "minecraft:evocation_illager",
            Species::Bogged => "minecraft:bogged",
            Species::Warden => "minecraft:warden",
        }
    }
    /// L'espèce que fait naître cet œuf d'apparition (« cow_spawn_egg »).
    pub(in crate::server) fn from_egg(item: &str) -> Option<Species> {
        let base = item
            .trim_start_matches("minecraft:")
            .strip_suffix("_spawn_egg")?;
        let id = match base {
            "evoker" => "evocation_illager",
            "tropical_fish" => "tropicalfish",
            "end_crystal" => "ender_crystal",
            other => other,
        };
        Species::from_id(&format!("minecraft:{}", id))
    }
    pub(super) fn from_id(s: &str) -> Option<Species> {
        if s == "minecraft:villager" {
            return Some(Species::Villager);
        }
        if s == "minecraft:zombie_villager" {
            return Some(Species::ZombieVillager);
        }
        Species::ALL.into_iter().find(|k| k.id() == s)
    }
    /// Équidés et lamas : vie tirée au sort, apprivoisés avant de se reproduire
    pub(super) fn mount(self) -> bool {
        matches!(
            self,
            Species::Llama | Species::Horse | Species::Donkey | Species::Mule
        ) || self.born_tame()
    }
    /// Se laisse mener en laisse (« minecraft:leashable » des fiches du jeu) : les animaux et
    /// les golems, pas les monstres, les villageois ni les boss. Sans cette liste, une laisse
    /// tendue (par un client modifié) emmenait un warden, un wither ou le dragon.
    pub(super) fn leashable(self) -> bool {
        use Species::*;
        matches!(
            self,
            Cow | Pig
                | Sheep
                | Chicken
                | Rabbit
                | Mooshroom
                | Goat
                | Llama
                | Horse
                | Donkey
                | Mule
                | Wolf
                | Cat
                | IronGolem
                | Fox
                | Ocelot
                | Panda
                | PolarBear
                | Frog
                | Camel
                | Sniffer
                | Armadillo
                | Strider
                | SnowGolem
                | SkeletonHorse
                | ZombieHorse
                | TraderLlama
                | Bee
                | Parrot
                | Allay
                | Squid
                | GlowSquid
                | Dolphin
                | Axolotl
                | Hoglin
                | Zoglin
                | CopperGolem
                | HappyGhast
                | Nautilus
                | ZombieNautilus
                | CamelHusk
        )
    }
    /// Monture apprivoisée d'emblée (« is_tamed » des fiches du jeu) : il suffit de la seller
    pub(super) fn born_tame(self) -> bool {
        matches!(
            self,
            Species::Camel | Species::SkeletonHorse | Species::ZombieHorse | Species::CamelHusk
        )
    }
    /// S'apprivoise avant de se reproduire (montures, loup)
    pub(super) fn tameable(self) -> bool {
        self.mount() || self.pet()
    }
    /// Compagnon : apprivoisé, il a un maître qu'il suit, et s'assoit sur demande
    pub(super) fn pet(self) -> bool {
        matches!(self, Species::Wolf | Species::Cat | Species::Parrot)
    }
    /// Ce qui l'apprivoise (une chance sur trois par objet donné)
    pub(super) fn taming_items(self) -> &'static [&'static str] {
        match self {
            Species::Wolf => &["bone"],
            Species::Cat => &["cod", "salmon"],
            Species::Parrot => &[
                "wheat_seeds",
                "pumpkin_seeds",
                "melon_seeds",
                "beetroot_seeds",
                "pitcher_pod",
                "torchflower_seeds",
            ],
            _ => &[],
        }
    }
    /// Se dirige au clavier une fois apprivoisée et sellée (pas le lama)
    pub(super) fn steerable(self) -> bool {
        matches!(
            self,
            Species::Horse
                | Species::Donkey
                | Species::Mule
                | Species::Camel
                | Species::SkeletonHorse
                | Species::ZombieHorse
                | Species::CamelHusk
                | Species::Nautilus
                | Species::ZombieNautilus
                | Species::HappyGhast
        )
    }
    /// Patience maximale au dressage (« max_temper » du jeu)
    pub(super) fn max_temper(self) -> u32 {
        if self == Species::Llama {
            30
        } else {
            100
        }
    }
    /// Ce qui l'amadoue pendant le dressage : (objet, patience gagnée)
    pub(super) fn temper_items(self) -> &'static [(&'static str, u32)] {
        match self {
            Species::Horse | Species::Donkey | Species::Mule => &[
                ("wheat", 3),
                ("sugar", 3),
                ("apple", 3),
                ("golden_carrot", 5),
                ("golden_apple", 10),
                ("enchanted_golden_apple", 10),
            ],
            Species::Llama => &[("wheat", 3), ("hay_block", 6)],
            _ => &[],
        }
    }
    /// Position du cavalier (ses yeux) par rapport à la monture : le siège du jeu (1,1 bloc pour
    /// le cheval) plus la hauteur des yeux du joueur assis
    pub(super) fn seat(self) -> (f32, f32, f32) {
        match self {
            Species::Donkey | Species::Mule => (0.0, 2.175, -0.2),
            Species::Llama => (0.0, 2.37, -0.3),
            // Siège du cochon : 0,63 dans le jeu
            Species::Pig => (0.0, 1.83, 0.0),
            // (sièges du jeu : 1,7 pour l'arpenteur, 1,905 et un peu en avant pour le dromadaire)
            Species::Strider => (0.0, 2.9, -0.2),
            Species::Camel | Species::CamelHusk => (0.0, 3.1, 0.5),
            // (sièges du jeu : 0,925 pour le nautile, 3,8 et en avant pour le happy ghast)
            Species::Nautilus | Species::ZombieNautilus => (0.0, 2.125, 0.0),
            Species::HappyGhast => (0.0, 5.0, 1.7),
            _ => (0.0, 2.3, -0.2),
        }
    }
    /// Vie maximale (celle du jeu ; les montures tirent la leur entre 15 et 30)
    pub(super) fn health(self) -> f32 {
        match self {
            Species::Fox => 10.0,
            Species::Ocelot => 10.0,
            Species::Panda => 20.0,
            Species::PolarBear => 30.0,
            Species::Turtle => 30.0,
            Species::Frog => 10.0,
            Species::Camel => 32.0,
            Species::Sniffer => 14.0,
            Species::Armadillo => 12.0,
            Species::Strider => 20.0,
            Species::SnowGolem => 4.0,
            Species::SkeletonHorse => 15.0,
            Species::ZombieHorse => 25.0,
            Species::TraderLlama => 30.0,
            Species::WanderingTrader => 20.0,
            Species::Bat => 6.0,
            Species::Bee => 10.0,
            Species::Parrot => 6.0,
            Species::Allay => 20.0,
            Species::Cod => 3.0,
            Species::Salmon => 3.0,
            Species::TropicalFish => 3.0,
            Species::Pufferfish => 3.0,
            Species::Squid => 10.0,
            Species::GlowSquid => 10.0,
            Species::Dolphin => 10.0,
            Species::Axolotl => 14.0,
            Species::Tadpole => 6.0,
            Species::Piglin => 16.0,
            Species::PiglinBrute => 50.0,
            Species::ZombifiedPiglin => 20.0,
            Species::Hoglin => 40.0,
            Species::Zoglin => 40.0,
            Species::MagmaCube => 4.0,
            Species::Endermite => 8.0,
            Species::Ravager => 100.0,
            Species::Evoker => 24.0,
            Species::Bogged => 16.0,
            Species::Warden => 500.0,
            Species::Guardian => 30.0,
            Species::ElderGuardian => 80.0,
            Species::Shulker => 30.0,
            Species::Breeze => 30.0,
            Species::Vex => 14.0,
            // (le grinceur né d'un cœur ne craint pas les coups : voir `creaking_hit`)
            Species::Creaking => 1.0,
            Species::CopperGolem => 12.0,
            Species::HappyGhast => 20.0,
            Species::Nautilus | Species::ZombieNautilus => 15.0,
            Species::CamelHusk => 32.0,
            Species::Parched => 16.0,
            // (adulte ; le petit en a 4)
            Species::SulfurCube => 8.0,
            Species::Wither => 600.0,
            Species::EnderDragon => 200.0,
            Species::EndCrystal => 1.0,
            Species::Cow | Species::Pig | Species::Mooshroom | Species::Goat | Species::Cat => 10.0,
            Species::Sheep => 8.0,
            Species::Chicken => 4.0,
            Species::Rabbit => 3.0,
            Species::Llama | Species::Horse | Species::Donkey | Species::Mule => 30.0,
            // (apprivoisé ; sauvage : 8)
            Species::Wolf => WOLF_TAMED_HEALTH,
            Species::Villager
            | Species::Zombie
            | Species::Skeleton
            | Species::Stray
            | Species::Creeper
            | Species::Husk
            | Species::Drowned
            | Species::ZombieVillager
            | Species::WitherSkeleton => 20.0,
            Species::IronGolem => 100.0,
            Species::Spider => 16.0,
            Species::CaveSpider => 12.0,
            Species::Silverfish => 8.0,
            Species::Vindicator | Species::Pillager => 24.0,
            Species::Witch => 26.0,
            Species::Enderman => 40.0,
            Species::Blaze | Species::Phantom => 20.0,
            Species::Ghast => 10.0,
            // (taille 1 ; une plus grosse a sa taille au carré)
            Species::Slime => 1.0,
        }
    }
    /// Largeur et hauteur de la boîte de collision d'un adulte (celles du jeu)
    pub(super) fn size(self) -> (f32, f32) {
        match self {
            Species::Fox => (0.6, 0.7),
            Species::Ocelot => (0.6, 0.7),
            Species::Panda => (1.3, 1.25),
            Species::PolarBear => (1.4, 1.4),
            Species::Turtle => (1.2, 0.4),
            Species::Frog => (0.5, 0.55),
            Species::Camel => (1.7, 2.375),
            Species::Sniffer => (1.9, 1.75),
            Species::Armadillo => (0.7, 0.65),
            Species::Strider => (0.9, 1.7),
            Species::SnowGolem => (0.4, 1.8),
            Species::SkeletonHorse => (1.4, 1.6),
            Species::ZombieHorse => (1.4, 1.6),
            Species::TraderLlama => (0.9, 1.87),
            Species::WanderingTrader => (0.6, 1.9),
            Species::Bat => (0.5, 0.9),
            Species::Bee => (0.55, 0.5),
            Species::Parrot => (0.5, 1.0),
            Species::Allay => (0.35, 0.6),
            Species::Cod => (0.6, 0.3),
            Species::Salmon => (0.5, 0.5),
            Species::TropicalFish => (0.4, 0.4),
            Species::Pufferfish => (0.8, 0.8),
            Species::Squid => (0.8, 0.8),
            Species::GlowSquid => (0.8, 0.8),
            Species::Dolphin => (0.9, 0.6),
            Species::Axolotl => (0.75, 0.42),
            Species::Tadpole => (0.8, 0.6),
            Species::Piglin => (0.6, 1.9),
            Species::PiglinBrute => (0.6, 1.9),
            Species::ZombifiedPiglin => (0.6, 1.9),
            Species::Hoglin => (1.4, 1.4),
            Species::Zoglin => (1.4, 1.4),
            Species::MagmaCube => (1.04, 1.04),
            Species::Endermite => (0.4, 0.3),
            Species::Ravager => (1.95, 2.2),
            Species::Evoker => (0.6, 1.9),
            Species::Bogged => (0.6, 1.9),
            Species::Warden => (0.9, 2.9),
            Species::Guardian => (0.85, 0.85),
            Species::ElderGuardian => (1.99, 1.99),
            Species::Shulker => (1.0, 1.0),
            Species::Breeze => (0.6, 1.77),
            Species::Vex => (0.4, 0.8),
            Species::Creaking => (0.9, 2.7),
            Species::CopperGolem => (0.6, 0.98),
            Species::HappyGhast => (4.0, 4.0),
            Species::Nautilus | Species::ZombieNautilus => (0.875, 0.95),
            Species::CamelHusk => (1.7, 2.375),
            Species::Parched => (0.6, 1.9),
            Species::SulfurCube => (0.98, 0.98),
            Species::Wither => (1.0, 3.0),
            Species::EnderDragon => (13.0, 4.0),
            Species::EndCrystal => (2.0, 2.0),
            Species::Cow | Species::Mooshroom | Species::Goat => (0.9, 1.3),
            Species::Pig => (0.9, 0.9),
            Species::Sheep => (0.9, 1.3),
            Species::Chicken => (0.6, 0.8),
            Species::Rabbit => (0.4, 0.5),
            Species::Llama => (0.9, 1.87),
            Species::Horse | Species::Donkey | Species::Mule => (1.4, 1.6),
            Species::Wolf => (0.6, 0.8),
            Species::Cat => (0.6, 0.7),
            Species::Villager
            | Species::Zombie
            | Species::Skeleton
            | Species::Stray
            | Species::Husk
            | Species::Drowned
            | Species::ZombieVillager
            | Species::Vindicator
            | Species::Pillager
            | Species::Witch => (0.6, 1.9),
            Species::IronGolem => (1.4, 2.9),
            Species::Spider => (1.4, 0.9),
            Species::Creeper => (0.6, 1.8),
            Species::CaveSpider => (0.7, 0.5),
            Species::Silverfish => (0.4, 0.3),
            Species::WitherSkeleton => (0.72, 2.01),
            Species::Enderman => (0.6, 2.9),
            Species::Blaze => (0.5, 1.8),
            Species::Ghast => (4.0, 4.0),
            Species::Phantom => (0.9, 0.5),
            // (taille 1 ; multipliée par sa taille)
            Species::Slime => (0.52, 0.52),
        }
    }
    /// Taille d'affichage (« minecraft:scale » des fichiers du jeu) : le lapin est un petit
    /// modèle réduit (0,6 adulte, 0,4 bébé), les autres bébés font moitié.
    pub(super) fn scale(self, baby: bool) -> f32 {
        match (self, baby) {
            (Species::Rabbit, false) => 0.6,
            (Species::Rabbit, true) => 0.4,
            (Species::Cat, false) => 0.8,
            (Species::Cat, true) => 0.4,
            // (le têtard est « petit » toute sa vie de têtard : il garde sa taille)
            (Species::Tadpole, _) => 1.0,
            // Petits à part (« minecraft:scale » des fiches du jeu, que le jeu compense dans
            // son dessin : un bébé tortue à 0,5 y paraîtrait trois fois trop gros)
            (Species::Turtle, true) => 0.16,
            (Species::Panda, true) => 0.4,
            (Species::Camel | Species::Sniffer, true) => 0.45,
            (Species::Armadillo, true) => 0.6,
            (Species::Dolphin, true) => 0.65,
            // Adultes plus grands que leur modèle : poisson-globe, poisson tropical, wither squelette
            (Species::Pufferfish, false) => 1.2,
            (Species::TropicalFish, false) => 1.3,
            (Species::WitherSkeleton, false) => 1.2,
            // (le petit du happy ghast, le « ghastling », est un modèle réduit à 0,2375)
            (Species::HappyGhast, true) => 0.2375,
            (Species::CamelHusk, true) => 0.45,
            (_, true) => 0.5,
            (_, false) => 1.0,
        }
    }
    /// Vitesse du jeu (« minecraft:movement ») ; celle du cheval est tirée à sa naissance
    pub(super) fn movement(self) -> f32 {
        match self {
            Species::Fox => 0.3,
            Species::Ocelot => 0.3,
            Species::Panda => 0.15,
            Species::PolarBear => 0.25,
            Species::Turtle => 0.1,
            Species::Frog => 0.1,
            Species::Camel => 0.09,
            Species::Sniffer => 0.09,
            Species::Armadillo => 0.14,
            Species::Strider => 0.16,
            Species::SnowGolem => 0.2,
            Species::SkeletonHorse => 0.2,
            Species::ZombieHorse => 0.275,
            Species::TraderLlama => 0.25,
            Species::WanderingTrader => 0.5,
            Species::Piglin => 0.35,
            Species::PiglinBrute => 0.35,
            Species::ZombifiedPiglin => 0.23,
            Species::Hoglin => 0.3,
            Species::Zoglin => 0.25,
            Species::MagmaCube => 0.3,
            Species::Endermite => 0.25,
            Species::Ravager => 0.3,
            Species::Evoker => 0.3,
            Species::Bogged => 0.25,
            Species::Warden => 0.3,
            Species::Guardian => 0.12,
            Species::ElderGuardian => 0.3,
            Species::Shulker => 0.0,
            Species::Breeze => 0.3,
            Species::Creaking => 0.4,
            Species::CopperGolem => 0.2,
            Species::Nautilus | Species::ZombieNautilus => 0.15,
            Species::CamelHusk => 0.09,
            Species::SulfurCube => 0.35,
            Species::Rabbit
            | Species::Wolf
            | Species::Cat
            | Species::Spider
            | Species::CaveSpider
            | Species::Enderman => 0.3,
            Species::Vindicator | Species::Pillager => 0.35,
            Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager => 0.23,
            Species::Creeper => 0.2,
            Species::Goat => 0.4,
            Species::Villager => 0.5,
            Species::Donkey | Species::Mule => 0.175,
            _ => 0.25,
        }
    }
    /// Multiplicateurs de vitesse du jeu : promenade, fuite, attirée par la nourriture,
    /// petit qui suit un parent (« speed_multiplier » des comportements du jeu)
    pub(super) fn multipliers(self) -> (f32, f32, f32, f32) {
        match self {
            // (« random_stroll », « panic », « tempt » et « follow_parent » des fiches du jeu)
            Species::Fox | Species::Ocelot => (0.8, 1.25, 0.5, 1.1),
            Species::Panda => (0.8, 1.25, 1.25, 1.1),
            Species::PolarBear => (1.0, 1.25, 1.0, 1.25),
            Species::Turtle => (1.0, 1.2, 1.1, 1.1),
            Species::Frog | Species::Tadpole => (1.0, 2.0, 1.25, 1.0),
            Species::Camel => (2.0, 4.0, 2.5, 1.1),
            Species::Sniffer | Species::Armadillo => (1.0, 2.0, 1.25, 1.1),
            Species::Strider => (0.8, 1.1, 1.2, 1.1),
            Species::SkeletonHorse | Species::ZombieHorse => (0.7, 1.2, 1.2, 1.0),
            Species::Hoglin => (0.4, 1.0, 1.0, 1.0),
            Species::Piglin => (0.6, 1.1, 1.0, 1.0),
            Species::TraderLlama
            | Species::WanderingTrader
            | Species::Bat
            | Species::Bee
            | Species::Parrot
            | Species::Allay
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Squid
            | Species::GlowSquid
            | Species::Dolphin
            | Species::Axolotl
            | Species::SnowGolem
            | Species::PiglinBrute
            | Species::ZombifiedPiglin
            | Species::Zoglin
            | Species::MagmaCube
            | Species::Endermite
            | Species::Ravager
            | Species::Evoker
            | Species::Bogged
            | Species::Warden => (0.8, 1.25, 1.0, 1.0),
            Species::CamelHusk => (2.0, 4.0, 2.5, 1.1),
            Species::Guardian
            | Species::ElderGuardian
            | Species::Shulker
            | Species::Breeze
            | Species::Vex
            | Species::Creaking
            | Species::CopperGolem
            | Species::HappyGhast
            | Species::Nautilus
            | Species::ZombieNautilus
            | Species::Parched
            | Species::SulfurCube
            | Species::Wither
            | Species::EnderDragon
            | Species::EndCrystal => (0.8, 1.25, 1.25, 1.0),
            Species::Cow | Species::Mooshroom | Species::Sheep => (0.8, 1.25, 1.25, 1.1),
            Species::Pig => (1.0, 1.25, 1.2, 1.1),
            Species::Chicken => (1.0, 1.5, 1.0, 1.1),
            Species::Rabbit => (0.6, 2.2, 1.0, 1.1),
            Species::Goat => (0.6, 1.0, 0.75, 1.0),
            Species::Llama | Species::Horse | Species::Donkey | Species::Mule => {
                (0.7, 1.2, 1.2, 1.0)
            }
            Species::Wolf => (0.8, 1.0, 1.0, 1.0),
            Species::Cat => (0.8, 1.33, 0.5, 1.0),
            Species::Villager => (0.6, 1.0, 0.6, 0.6),
            Species::IronGolem
            | Species::Zombie
            | Species::Spider
            | Species::Skeleton
            | Species::Stray
            | Species::Creeper
            | Species::Husk
            | Species::Drowned
            | Species::ZombieVillager
            | Species::CaveSpider
            | Species::Silverfish
            | Species::WitherSkeleton
            | Species::Vindicator
            | Species::Pillager
            | Species::Enderman
            | Species::Slime
            | Species::Blaze
            | Species::Ghast
            | Species::Phantom
            | Species::Witch => (0.6, 1.0, 1.0, 1.0),
        }
    }
    /// Ce qui l'attire : il suit le joueur qui le tient
    pub(super) fn tempt(self) -> &'static [&'static str] {
        match self {
            // (« minecraft:behavior.tempt » des fiches du jeu)
            Species::Fox => &["sweet_berries", "glow_berries"],
            Species::Ocelot => &["cod", "salmon"],
            Species::Panda => &["bamboo"],
            Species::Turtle => &["seagrass"],
            Species::Frog | Species::Tadpole => &["slime_ball"],
            Species::Camel => &["cactus"],
            Species::Sniffer => &["torchflower_seeds"],
            Species::Armadillo => &["spider_eye"],
            Species::Strider => &["warped_fungus", "warped_fungus_on_a_stick"],
            Species::ZombieHorse => &["red_mushroom"],
            Species::Axolotl => &["tropical_fish_bucket"],
            Species::Bee => &BEE_FLOWERS,
            Species::HappyGhast => &["snowball"],
            Species::Nautilus | Species::ZombieNautilus => &NAUTILUS_FOOD,
            Species::CamelHusk => &["rabbit_foot"],
            Species::SulfurCube => &["slime_ball"],
            Species::Guardian
            | Species::ElderGuardian
            | Species::Shulker
            | Species::Breeze
            | Species::Vex
            | Species::Creaking
            | Species::CopperGolem
            | Species::Parched
            | Species::Wither
            | Species::EnderDragon
            | Species::EndCrystal => &[],
            Species::PolarBear
            | Species::SnowGolem
            | Species::SkeletonHorse
            | Species::TraderLlama
            | Species::WanderingTrader
            | Species::Bat
            | Species::Parrot
            | Species::Allay
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Squid
            | Species::GlowSquid
            | Species::Dolphin
            | Species::Piglin
            | Species::PiglinBrute
            | Species::ZombifiedPiglin
            | Species::Hoglin
            | Species::Zoglin
            | Species::MagmaCube
            | Species::Endermite
            | Species::Ravager
            | Species::Evoker
            | Species::Bogged
            | Species::Warden => &[],
            Species::Cow | Species::Sheep | Species::Mooshroom | Species::Goat => &["wheat"],
            Species::Pig => &["carrot", "potato", "beetroot"],
            Species::Chicken => &[
                "wheat_seeds",
                "pumpkin_seeds",
                "melon_seeds",
                "beetroot_seeds",
                "torchflower_seeds",
                "pitcher_pod",
            ],
            Species::Rabbit => &["carrot", "golden_carrot", "dandelion"],
            // Le lama ne suit personne ; les équidés seulement une fois apprivoisés
            Species::Llama => &[],
            Species::Horse | Species::Donkey | Species::Mule => {
                &["golden_apple", "enchanted_golden_apple", "golden_carrot"]
            }
            Species::Wolf => &[],
            Species::Cat => &["cod", "salmon"],
            Species::Villager
            | Species::IronGolem
            | Species::Zombie
            | Species::Spider
            | Species::Skeleton
            | Species::Stray
            | Species::Creeper
            | Species::Husk
            | Species::Drowned
            | Species::ZombieVillager
            | Species::CaveSpider
            | Species::Silverfish
            | Species::WitherSkeleton
            | Species::Vindicator
            | Species::Pillager
            | Species::Enderman
            | Species::Slime
            | Species::Blaze
            | Species::Ghast
            | Species::Phantom
            | Species::Witch => &[],
        }
    }
    /// Ce qui le rend amoureux (les montures doivent d'abord être apprivoisées ; la mule
    /// ne se reproduit pas)
    pub(super) fn breed_items(self) -> &'static [&'static str] {
        match self {
            Species::Llama => &["hay_block"],
            Species::Horse | Species::Donkey => {
                &["golden_carrot", "golden_apple", "enchanted_golden_apple"]
            }
            Species::Mule => &[],
            Species::Wolf => &WOLF_MEATS,
            // (le têtard grandit, le cheval zombie ne se reproduit pas)
            Species::Strider => &["warped_fungus"],
            Species::Hoglin => &["crimson_fungus"],
            Species::Tadpole | Species::ZombieHorse => &[],
            // (le happy ghast et le cube de soufre grandissent, ils ne se reproduisent pas)
            Species::HappyGhast
            | Species::SulfurCube
            | Species::ZombieNautilus
            | Species::CamelHusk => &[],
            Species::Nautilus => &["pufferfish", "cod", "salmon", "tropical_fish"],
            other => other.tempt(),
        }
    }
    /// Ce qui fait grandir un petit : (objet, part de la croissance totale)
    pub(super) fn grow_items(self) -> &'static [(&'static str, f32)] {
        const EQUINE: [(&str, f32); 7] = [
            ("wheat", 0.016667),
            ("sugar", 0.025),
            ("hay_block", 0.15),
            ("apple", 0.05),
            ("golden_carrot", 0.05),
            ("golden_apple", 0.2),
            ("enchanted_golden_apple", 0.2),
        ];
        match self {
            Species::Fox => &[("sweet_berries", 0.1), ("glow_berries", 0.1)],
            Species::Ocelot => &[("cod", 0.1), ("salmon", 0.1)],
            Species::Panda => &[("bamboo", 0.1)],
            Species::Turtle => &[("seagrass", 0.1)],
            Species::Frog | Species::Tadpole => &[("slime_ball", 0.1)],
            Species::Camel => &[("cactus", 0.1)],
            Species::Sniffer => &[("torchflower_seeds", 0.1)],
            Species::Armadillo => &[("spider_eye", 0.1)],
            Species::Strider => &[("warped_fungus", 0.1)],
            Species::Hoglin => &[("crimson_fungus", 0.1)],
            Species::Axolotl => &[("tropical_fish_bucket", 0.1)],
            Species::Bee => &BEE_GROW,
            Species::HappyGhast => &[("snowball", 0.1)],
            Species::Nautilus => &[
                ("pufferfish", 0.1),
                ("cod", 0.1),
                ("salmon", 0.1),
                ("tropical_fish", 0.1),
            ],
            Species::SulfurCube => &[("slime_ball", 0.1)],
            Species::Guardian
            | Species::ElderGuardian
            | Species::Shulker
            | Species::Breeze
            | Species::Vex
            | Species::Creaking
            | Species::CopperGolem
            | Species::ZombieNautilus
            | Species::CamelHusk
            | Species::Parched
            | Species::Wither
            | Species::EnderDragon
            | Species::EndCrystal => &[],
            Species::PolarBear
            | Species::SnowGolem
            | Species::SkeletonHorse
            | Species::ZombieHorse
            | Species::TraderLlama
            | Species::WanderingTrader
            | Species::Bat
            | Species::Parrot
            | Species::Allay
            | Species::Cod
            | Species::Salmon
            | Species::TropicalFish
            | Species::Pufferfish
            | Species::Squid
            | Species::GlowSquid
            | Species::Dolphin
            | Species::Piglin
            | Species::PiglinBrute
            | Species::ZombifiedPiglin
            | Species::Zoglin
            | Species::MagmaCube
            | Species::Endermite
            | Species::Ravager
            | Species::Evoker
            | Species::Bogged
            | Species::Warden => &[],
            Species::Horse | Species::Donkey | Species::Mule => &EQUINE,
            Species::Llama => &[("wheat", 0.1), ("hay_block", 0.9)],
            Species::Cow | Species::Sheep | Species::Mooshroom | Species::Goat => &[("wheat", 0.1)],
            Species::Pig => &[("carrot", 0.1), ("potato", 0.1), ("beetroot", 0.1)],
            Species::Chicken => &[
                ("wheat_seeds", 0.1),
                ("pumpkin_seeds", 0.1),
                ("melon_seeds", 0.1),
                ("beetroot_seeds", 0.1),
                ("torchflower_seeds", 0.1),
                ("pitcher_pod", 0.1),
            ],
            Species::Rabbit => &[("carrot", 0.1), ("golden_carrot", 0.1), ("dandelion", 0.1)],
            Species::Wolf => &WOLF_GROW,
            Species::Cat => &[("cod", 0.1), ("salmon", 0.1)],
            Species::Villager
            | Species::IronGolem
            | Species::Zombie
            | Species::Spider
            | Species::Skeleton
            | Species::Stray
            | Species::Creeper
            | Species::Husk
            | Species::Drowned
            | Species::ZombieVillager
            | Species::CaveSpider
            | Species::Silverfish
            | Species::WitherSkeleton
            | Species::Vindicator
            | Species::Pillager
            | Species::Enderman
            | Species::Slime
            | Species::Blaze
            | Species::Ghast
            | Species::Phantom
            | Species::Witch => &[],
        }
    }
    /// Ce qui le soigne : (objet, points de vie rendus)
    pub(super) fn heal_items(self) -> &'static [(&'static str, f32)] {
        const EQUINE: [(&str, f32); 7] = [
            ("wheat", 2.0),
            ("sugar", 1.0),
            ("hay_block", 20.0),
            ("apple", 3.0),
            ("golden_carrot", 4.0),
            ("golden_apple", 10.0),
            ("enchanted_golden_apple", 10.0),
        ];
        match self {
            // (« minecraft:healable » des fiches du jeu)
            Species::Camel => &[("cactus", 2.0)],
            Species::Sniffer => &[("torchflower_seeds", 2.0)],
            Species::ZombieHorse => &[("red_mushroom", 3.0)],
            Species::Horse | Species::Donkey | Species::Mule => &EQUINE,
            Species::Llama => &[("wheat", 2.0), ("hay_block", 10.0)],
            Species::Wolf => &WOLF_FOOD,
            Species::Cat => &[("cod", 2.0), ("salmon", 2.0)],
            // (un lingot répare le golem d'un quart de sa vie)
            Species::IronGolem => &[("iron_ingot", 25.0)],
            _ => &[],
        }
    }
    /// Ne se noie pas : les morts-vivants respirent sous l'eau, le blaze et le golem de fer
    /// ne respirent pas (d'après les fiches du jeu, composant « breathable »).
    pub(in crate::server) fn breathes_water(self) -> bool {
        self.undead()
            || matches!(
                self,
                Species::Blaze
                    | Species::IronGolem
                    | Species::Turtle
                    | Species::Frog
                    | Species::Axolotl
                    | Species::Guardian
                    | Species::ElderGuardian
                    | Species::Nautilus
                    | Species::HappyGhast
                    | Species::Breeze
                    | Species::Vex
                    | Species::Creaking
                    | Species::CopperGolem
                    | Species::Shulker
                    | Species::EnderDragon
                    | Species::EndCrystal
            )
    }
    /// Coule dans l'eau au lieu d'y flotter : les morts-vivants qui marchent, noyé compris (il
    /// vit au fond ; le phantom vole).
    pub(super) fn sinks(self) -> bool {
        // (la tortue et la grenouille nagent sous l'eau et marchent au fond, comme dans le jeu)
        (self.undead() && !matches!(self, Species::Phantom | Species::Wither))
            || matches!(self, Species::Turtle | Species::Frog)
    }
    /// Défonce les portes en bois qui le séparent de sa proie (zombies et leurs cousins).
    pub(super) fn breaks_doors(self) -> bool {
        matches!(
            self,
            Species::Zombie
                | Species::Husk
                | Species::Drowned
                | Species::ZombieVillager
                | Species::Vindicator
        )
    }
    /// Mort-vivant : le châtiment le blesse davantage.
    pub(in crate::server) fn undead(self) -> bool {
        matches!(
            self,
            Species::Zombie
                | Species::Husk
                | Species::Drowned
                | Species::ZombieVillager
                | Species::Skeleton
                | Species::Stray
                | Species::WitherSkeleton
                | Species::Phantom
                | Species::Bogged
                | Species::SkeletonHorse
                | Species::ZombieHorse
                | Species::ZombifiedPiglin
                | Species::Zoglin
                | Species::Parched
                | Species::CamelHusk
                | Species::ZombieNautilus
                | Species::Wither
        )
    }
    /// Arthropode : le fléau des arthropodes le blesse davantage.
    pub(in crate::server) fn arthropod(self) -> bool {
        matches!(
            self,
            Species::Spider
                | Species::CaveSpider
                | Species::Silverfish
                | Species::Bee
                | Species::Endermite
        )
    }
    /// Résistance au recul (« minecraft:knockback_resistance » des fiches du jeu).
    pub(in crate::server) fn knockback_resistance(self) -> f32 {
        match self {
            Species::IronGolem
            | Species::Warden
            | Species::Shulker
            | Species::Wither
            | Species::EnderDragon
            | Species::EndCrystal => 1.0,
            Species::Nautilus | Species::ZombieNautilus => 0.3,
            Species::Ravager => 0.75,
            Species::Hoglin | Species::Zoglin => 0.6,
            _ => 0.0,
        }
    }
    /// Ne vit que dans l'eau : hors de l'eau il s'étouffe (« breathes_air: false » des fiches
    /// du jeu : poissons, calamars, têtard).
    pub(in crate::server) fn gills(self) -> bool {
        matches!(
            self,
            Species::Cod
                | Species::Salmon
                | Species::TropicalFish
                | Species::Pufferfish
                | Species::Squid
                | Species::GlowSquid
                | Species::Tadpole
                | Species::Nautilus
        )
    }
    /// Secondes d'air (« total_supply ») : le dauphin tient quatre minutes sous l'eau.
    pub(in crate::server) fn air_supply(self) -> u8 {
        match self {
            Species::Dolphin => 240,
            Species::Tadpole => 8,
            _ => BREATH,
        }
    }
    /// Seau dans lequel on l'attrape avec un seau d'eau
    pub(in crate::server) fn bucket(self) -> Option<&'static str> {
        Some(match self {
            Species::Cod => "cod_bucket",
            Species::Salmon => "salmon_bucket",
            Species::TropicalFish => "tropical_fish_bucket",
            Species::Pufferfish => "pufferfish_bucket",
            Species::Axolotl => "axolotl_bucket",
            Species::Tadpole => "tadpole_bucket",
            _ => return None,
        })
    }
    /// Dirigé par son cavalier avec cet objet au bout d'un bâton (le cochon, l'arpenteur)
    pub(super) fn stick(self) -> Option<&'static str> {
        match self {
            Species::Pig => Some("carrot_on_a_stick"),
            Species::Strider => Some("warped_fungus_on_a_stick"),
            _ => None,
        }
    }
    /// Créature « ambiante » (aquatique, chauve-souris) : elle apparaît et disparaît autour des
    /// joueurs comme les monstres, sans compter parmi eux.
    pub(in crate::server) fn ambient(self) -> bool {
        (self.swims().is_some()
            && !matches!(
                self,
                Species::Guardian | Species::ElderGuardian | Species::ZombieNautilus
            ))
            || self == Species::Bat
    }
    /// Ce qu'elle fuit, et à quelle distance (« avoid_mob_type » des fiches du jeu).
    pub(in crate::server) fn avoids(self) -> (&'static [Species], f32) {
        match self {
            Species::Spider | Species::CaveSpider => (&[Species::Armadillo], 6.0),
            Species::Creeper => (&[Species::Cat, Species::Ocelot], 6.0),
            Species::Skeleton | Species::Stray | Species::Bogged | Species::Parched => {
                (&[Species::Wolf], 6.0)
            }
            Species::Villager | Species::WanderingTrader => (
                &[
                    Species::Zombie,
                    Species::Husk,
                    Species::Drowned,
                    Species::ZombieVillager,
                    Species::Vindicator,
                    Species::Pillager,
                    Species::Evoker,
                    Species::Vex,
                    Species::Ravager,
                    Species::Zoglin,
                ],
                8.0,
            ),
            Species::Rabbit => (&[Species::Wolf, Species::Fox], 10.0),
            _ => (&[], 0.0),
        }
    }
    /// Cube qui saute et se divise à sa mort : le slime et le cube de magma.
    pub(in crate::server) fn cube(self) -> bool {
        matches!(self, Species::Slime | Species::MagmaCube)
    }
    /// Frappé, il ameute ses semblables dans ce rayon (« broadcast_anger » des fiches du jeu).
    pub(super) fn anger_range(self) -> Option<f32> {
        match self {
            Species::ZombifiedPiglin | Species::PolarBear | Species::Silverfish => Some(20.0),
            Species::Piglin | Species::Hoglin | Species::Dolphin | Species::Bee => Some(16.0),
            _ => None,
        }
    }
    /// Ce qu'il chasse de lui-même : (proies, dégâts d'une morsure). Le renard et l'ocelot
    /// chassent poules et lapins, la grenouille gobe les petits slimes et cubes de magma.
    pub(super) fn hunts(self) -> (&'static [Species], f32) {
        match self {
            Species::Wolf => (&[Species::Rabbit, Species::Sheep, Species::Fox], 3.0),
            Species::Cat => (&[Species::Rabbit], 3.0),
            Species::Fox => (
                &[
                    Species::Chicken,
                    Species::Rabbit,
                    Species::Cod,
                    Species::Salmon,
                    Species::TropicalFish,
                ],
                2.0,
            ),
            Species::Ocelot => (&[Species::Chicken], 3.0),
            Species::Frog => (&[Species::Slime, Species::MagmaCube], 100.0),
            Species::PolarBear => (&[], 6.0),
            _ => (&[], 0.0),
        }
    }
    /// Butin : (objet, quantité minimale, maximale)
    pub(super) fn drops(self) -> &'static [(&'static str, u8, u8)] {
        match self {
            Species::Fox => &[],
            Species::Ocelot => &[],
            Species::Panda => &[("minecraft:bamboo", 0, 2)],
            Species::PolarBear => &[("minecraft:cod", 0, 2)],
            Species::Turtle => &[("minecraft:seagrass", 0, 2)],
            Species::Frog => &[],
            Species::Camel => &[],
            Species::Sniffer => &[],
            Species::Armadillo => &[],
            Species::Strider => &[("minecraft:string", 2, 5)],
            Species::SnowGolem => &[("minecraft:snowball", 0, 15)],
            Species::SkeletonHorse => &[("minecraft:bone", 0, 2)],
            Species::ZombieHorse => &[("minecraft:rotten_flesh", 0, 2)],
            Species::TraderLlama => &[("minecraft:leather", 0, 2)],
            Species::WanderingTrader => &[],
            Species::Bat => &[],
            Species::Bee => &[],
            Species::Parrot => &[("minecraft:feather", 1, 2)],
            Species::Allay => &[],
            Species::Cod => &[("minecraft:cod", 1, 1)],
            Species::Salmon => &[("minecraft:salmon", 1, 1)],
            Species::TropicalFish => &[("minecraft:tropical_fish", 1, 1)],
            Species::Pufferfish => &[("minecraft:pufferfish", 1, 1)],
            Species::Squid => &[("minecraft:ink_sac", 1, 3)],
            Species::GlowSquid => &[("minecraft:glow_ink_sac", 1, 3)],
            Species::Dolphin => &[("minecraft:cod", 0, 1)],
            Species::Axolotl => &[],
            Species::Tadpole => &[],
            Species::Piglin => &[],
            Species::PiglinBrute => &[],
            Species::ZombifiedPiglin => &[
                ("minecraft:rotten_flesh", 0, 1),
                ("minecraft:gold_nugget", 0, 1),
            ],
            Species::Hoglin => &[("minecraft:porkchop", 2, 4), ("minecraft:leather", 0, 1)],
            Species::Zoglin => &[("minecraft:rotten_flesh", 1, 3)],
            Species::MagmaCube => &[("minecraft:magma_cream", 0, 1)],
            Species::Endermite => &[],
            Species::Ravager => &[("minecraft:saddle", 1, 1)],
            Species::Evoker => &[
                ("minecraft:totem_of_undying", 1, 1),
                ("minecraft:emerald", 0, 1),
            ],
            Species::Bogged => &[("minecraft:bone", 0, 2), ("minecraft:arrow", 0, 2)],
            Species::Warden => &[("minecraft:sculk_catalyst", 1, 1)],
            Species::Cow | Species::Mooshroom => {
                &[("minecraft:beef", 1, 3), ("minecraft:leather", 0, 2)]
            }
            Species::Pig => &[("minecraft:porkchop", 1, 3)],
            Species::Sheep => &[("minecraft:mutton", 1, 2), ("minecraft:white_wool", 1, 1)],
            Species::Chicken => &[("minecraft:chicken", 1, 1), ("minecraft:feather", 0, 2)],
            Species::Rabbit => &[("minecraft:rabbit", 0, 1), ("minecraft:rabbit_hide", 0, 1)],
            Species::Llama | Species::Horse | Species::Donkey | Species::Mule => {
                &[("minecraft:leather", 0, 2)]
            }
            Species::Zombie => &[("minecraft:rotten_flesh", 0, 2)],
            Species::Spider | Species::CaveSpider => &[("minecraft:string", 0, 2)],
            Species::Skeleton | Species::Stray => {
                &[("minecraft:bone", 0, 2), ("minecraft:arrow", 0, 2)]
            }
            Species::Creeper => &[("minecraft:gunpowder", 0, 2)],
            Species::Husk | Species::Drowned | Species::ZombieVillager => {
                &[("minecraft:rotten_flesh", 0, 2)]
            }
            Species::WitherSkeleton => &[("minecraft:coal", 0, 1), ("minecraft:bone", 0, 2)],
            Species::Vindicator => &[("minecraft:emerald", 0, 1)],
            Species::Pillager => &[("minecraft:arrow", 0, 2)],
            Species::Silverfish => &[],
            Species::Enderman => &[("minecraft:ender_pearl", 0, 1)],
            Species::Slime => &[("minecraft:slime_ball", 0, 2)],
            Species::Witch => &[
                ("minecraft:redstone", 0, 2),
                ("minecraft:glowstone_dust", 0, 2),
                ("minecraft:sugar", 0, 2),
            ],
            Species::Blaze => &[("minecraft:blaze_rod", 0, 1)],
            Species::Ghast => &[
                ("minecraft:gunpowder", 0, 2),
                ("minecraft:ghast_tear", 0, 1),
            ],
            Species::Phantom => &[("minecraft:phantom_membrane", 0, 1)],
            Species::Goat | Species::Wolf => &[],
            Species::Cat => &[("minecraft:string", 0, 2)],
            Species::Villager => &[],
            Species::IronGolem => &[("minecraft:iron_ingot", 3, 5), ("minecraft:poppy", 0, 2)],
            // (tables de butin des fiches du jeu)
            Species::Guardian => &[
                ("minecraft:prismarine_shard", 0, 2),
                ("minecraft:prismarine_crystals", 0, 1),
                ("minecraft:cod", 0, 1),
            ],
            Species::ElderGuardian => &[
                ("minecraft:prismarine_shard", 0, 2),
                ("minecraft:prismarine_crystals", 0, 1),
                ("minecraft:cod", 0, 1),
                ("minecraft:wet_sponge", 1, 1),
            ],
            Species::Shulker => &[("minecraft:shulker_shell", 0, 1)],
            Species::Breeze => &[("minecraft:breeze_rod", 1, 2)],
            Species::Vex
            | Species::Creaking
            | Species::HappyGhast
            | Species::Nautilus
            | Species::SulfurCube
            | Species::EnderDragon
            | Species::EndCrystal => &[],
            Species::CopperGolem => &[("minecraft:copper_ingot", 1, 3)],
            Species::ZombieNautilus => &[("minecraft:rotten_flesh", 0, 3)],
            Species::CamelHusk => &[("minecraft:rotten_flesh", 2, 3)],
            Species::Parched => &[("minecraft:bone", 0, 2), ("minecraft:arrow", 0, 2)],
            Species::Wither => &[("minecraft:nether_star", 1, 1)],
        }
    }
    /// Butin rare : (objet, chance sur mille, chance en plus par niveau de butin)
    pub(super) fn rare_drops(self) -> &'static [(&'static str, u32, u32)] {
        match self {
            Species::ElderGuardian => &[("minecraft:tide_armor_trim_smithing_template", 200, 0)],
            Species::Nautilus => &[("minecraft:nautilus_shell", 50, 10)],
            _ => &[],
        }
    }
    /// Expérience laissée quand un joueur la tue : (au moins, au plus) — « experience_reward »
    /// des fiches du jeu. None : celle de toujours (1 à 3).
    pub(super) fn xp(self) -> Option<(u32, u32)> {
        match self {
            Species::Guardian | Species::ElderGuardian | Species::Breeze => Some((10, 10)),
            Species::Shulker | Species::Vex | Species::Parched => Some((5, 5)),
            Species::Wither => Some((50, 50)),
            // (12 000 la première fois, 500 ensuite : lâchée pendant son agonie, voir `boss.rs`)
            Species::EnderDragon | Species::EndCrystal => Some((0, 0)),
            Species::Creaking => Some((0, 0)),
            _ => None,
        }
    }
}
