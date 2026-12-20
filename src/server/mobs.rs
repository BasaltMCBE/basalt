//! Créatures : les animaux paisibles (vache, cochon, mouton, poule, lapin).
//!
//! Comme dans le jeu, les animaux apparaissent quand une terre est découverte : à la
//! première visite d'un chunk, un petit troupeau s'y installe parfois, selon le biome. Ils
//! sont enregistrés avec leur région (`entities/`, voir `mob_store`) : seuls ceux qui sont
//! près d'un joueur sont en mémoire, et ils ne bougent qu'à la distance de simulation
//! (`world.tick-distance`). Ils se promènent, sautent les marches, évitent les chutes, nagent, suivent le
//! joueur qui tient leur nourriture, fuient quand on les frappe, meurent et laissent leur
//! butin (le jeu joue lui-même leurs cris et leurs bruits). Nourris, deux adultes font un petit, qui grandit en vingt minutes. Les moutons se
//! tondent et refont leur laine en broutant, les vaches se traient, les poules pondent.

use super::*;

mod animals;
mod bees;
mod boss;
mod conditions;
mod display;
mod flying;
mod golems;
mod habits;
mod hostile;
mod interact;
mod kin;
mod motion;
mod raids;
mod records;
mod riding;
mod spawning;
mod species;
mod terrain;
mod trades;
mod villagers;
mod warden;
mod wolves;
use super::spawn_rules::Place;
use crate::world::generator::Rng;
use crate::world::vanilla::B;
pub(super) use kin::{Ext, KinWorld};
pub(super) use raids::Raid;
pub(super) use species::*;
pub(super) use trades::*;

/// Qui tient la laisse : un joueur, ou un nœud attaché à une barrière (son identifiant et
/// la position de la barrière).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Leash {
    Player(SocketAddr),
    Knot(i64, (i32, i32, i32)),
}

/// Distances de la laisse du jeu (« minecraft:leashable ») : au-delà de la première elle
/// tire doucement, de la deuxième fort, et casse à la troisième.
const LEASH_SOFT: f32 = 4.0;
const LEASH_HARD: f32 = 6.0;
const LEASH_MAX: f32 = 10.0;

/// Vitesse au sol (blocs par tick) d'une créature qui veut aller à `speed` (vitesse du jeu ×
/// multiplicateur) : le jeu s'en sert à la fois comme élan et comme vitesse, d'où le carré
/// (le sol en garde 0,546 à chaque tick). Sous 0,2 (promenade des équidés et des lamas), le
/// carré les rendait bien plus lents que dans le jeu : la vitesse y reste proportionnelle.
fn ground_speed(speed: f32) -> f32 {
    if speed < 0.2 {
        speed * 0.2 / 0.454
    } else {
        (speed * speed / 0.454).min(0.4)
    }
}

/// Ce qu'un loup attaque.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Prey {
    Mob(i64),
    Player(SocketAddr),
}

/// Qui a porté un coup à une créature.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Attacker {
    Player(SocketAddr),
    Mob(i64),
}

/// Secondes d'air d'une créature (« total_supply » des fiches du jeu), et secondes sous l'eau
/// avant qu'un zombie ne devienne un noyé, ou un zombie momifié un zombie.
pub(super) const BREATH: u8 = 15;
const SOAKED: u8 = 15;

/// Nombre maximal de blocs gelés par les semelles givrantes en même temps.
const MAX_FROST: usize = 4096;

/// Viandes que mange un loup apprivoisé : (objet, points de vie rendus)
const WOLF_FOOD: [(&str, f32); 11] = [
    ("beef", 3.0),
    ("cooked_beef", 8.0),
    ("porkchop", 3.0),
    ("cooked_porkchop", 8.0),
    ("chicken", 2.0),
    ("cooked_chicken", 6.0),
    ("mutton", 2.0),
    ("cooked_mutton", 6.0),
    ("rabbit", 3.0),
    ("cooked_rabbit", 5.0),
    ("rotten_flesh", 4.0),
];
/// Viandes qui attirent un loup (les mêmes que `WOLF_FOOD`)
const WOLF_MEATS: [&str; 11] = item_names(WOLF_FOOD);
/// Chaque viande fait grandir un louveteau de 10 %
const WOLF_GROW: [(&str, f32); 11] = growing_by(WOLF_MEATS, 0.1);
/// Fleurs qui attirent les abeilles (« breed_items » de la fiche du jeu)
const BEE_FLOWERS: [&str; 28] = [
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "dandelion",
    "wither_rose",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "flowering_azalea",
    "azalea_leaves_flowered",
    "mangrove_propagule",
    "pitcher_plant",
    "torchflower",
    "cherry_leaves",
    "pink_petals",
    "wildflowers",
    "cactus_flower",
    "chorus_flower",
    "spore_blossom",
];
/// Chaque fleur fait grandir une petite abeille de 10 %
const BEE_GROW: [(&str, f32); 28] = growing_by(BEE_FLOWERS, 0.1);

/// Les noms d'une liste (objet, valeur).
const fn item_names<const N: usize>(list: [(&'static str, f32); N]) -> [&'static str; N] {
    let mut out = [""; N];
    let mut i = 0;
    while i < N {
        out[i] = list[i].0;
        i += 1;
    }
    out
}

/// Ces objets, chacun faisant grandir un petit de `share` (part de sa croissance).
const fn growing_by<const N: usize>(
    items: [&'static str; N],
    share: f32,
) -> [(&'static str, f32); N] {
    let mut out = [("", 0.0f32); N];
    let mut i = 0;
    while i < N {
        out[i] = (items[i], share);
        i += 1;
    }
    out
}

/// Ce qui attire le nautile (« behavior.tempt » de sa fiche : poissons et seaux de poisson)
const NAUTILUS_FOOD: [&str; 8] = [
    "pufferfish",
    "cod",
    "salmon",
    "tropical_fish",
    "cooked_cod",
    "cooked_salmon",
    "pufferfish_bucket",
    "cod_bucket",
];
/// Vie d'un loup sauvage, puis apprivoisé (celles du jeu)
const WOLF_WILD_HEALTH: f32 = 8.0;
const WOLF_TAMED_HEALTH: f32 = 40.0;

/// Distance à laquelle un point d'un chemin est tenu pour atteint. Courte : en coupant les
/// virages, un villageois (0,6 de large) accrochait le montant des portes.
const PATH_STOP: f32 = 0.2;

/// Un petit met 20 minutes à grandir ; un adulte attend 5 minutes avant un nouveau petit
const GROW_TICKS: i64 = 24_000;
const BREED_COOLDOWN: i64 = 6_000;
/// Durée de l'envie de se reproduire après un repas
const LOVE_TICKS: u32 = 600;

/// Ce que fait un warden, chacun avec son animation (indicateurs d'entité 84, 104, 106 et
/// 107 : « rugit », « sort de terre », « creuse », « onde sonique »).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WardenAct {
    None,
    /// 7 secondes (« behavior.emerge »)
    Emerging,
    /// 4,2 secondes (« behavior.roar »), en trouvant sa cible
    Roaring,
    /// 3 secondes (« behavior.sonic_boom ») ; l'onde part à 1,7 seconde
    SonicBoom,
    /// 5,5 secondes (« behavior.dig ») après une minute sans cible, puis il disparaît
    Digging,
    /// 4,16 secondes (« behavior.sniff ») : il flaire ce qui vit à 24 blocs
    Sniffing,
}

impl WardenAct {
    /// Durée en ticks.
    fn ticks(self) -> u32 {
        match self {
            WardenAct::None => 0,
            WardenAct::Emerging => 140,
            WardenAct::Roaring => 84,
            WardenAct::SonicBoom => 60,
            WardenAct::Digging => 110,
            WardenAct::Sniffing => 83,
        }
    }
}

/// Une créature dans le monde.
#[derive(Clone)]
pub(super) struct Mob {
    pub id: i64,
    pub species: Species,
    /// Position des pieds
    pub pos: (f32, f32, f32),
    pub vel: (f32, f32, f32),
    pub yaw: f32,
    pub on_ground: bool,
    pub health: f32,
    /// Âge : négatif pour un petit (ticks avant d'être adulte), positif pour un adulte qui
    /// vient d'avoir un petit (ticks avant le suivant), 0 sinon
    age: i64,
    /// Ticks d'envie de se reproduire
    love: u32,
    /// Mouton tondu
    sheared: bool,
    /// Destination de la promenade en cours
    target: Option<(f32, f32)>,
    /// Allure demandée par un plugin avec `walkTo(x, z, allure)` (multiplie sa vitesse ; sans
    /// elle, l'allure de promenade de son espèce)
    walk_speed: Option<f32>,
    /// Ticks de fuite restants (après un coup)
    panic: u32,
    /// Ticks de recul restants (après un coup)
    knock: u32,
    /// Tick du dernier coup reçu (un coup par demi-seconde)
    hurt_tick: u64,
    /// Tick de la mort (retirée une seconde plus tard)
    pub dead: Option<u64>,
    /// Dernière position et orientation envoyées
    sent: (f32, f32, f32),
    sent_yaw: f32,
    /// Couleur de la laine (mouton)
    color: u8,
    /// Variante (pelage du lapin)
    variant: i32,
    /// Ticks avant le prochain œuf (poule)
    egg: u32,
    /// Vie maximale (tirée au sort pour les montures)
    pub max_health: f32,
    /// Créature créée par un plugin : le rang de sa fiche (`entity/custom.rs`). Elle garde le
    /// comportement de son espèce ; la fiche change ce qui suit.
    custom: Option<u16>,
    /// Vitesse et taille données par la fiche (0 et 1 : celles de l'espèce)
    custom_speed: f32,
    custom_scale: f32,
    /// Boîte de collision donnée par la fiche : (largeur, hauteur) en blocs
    custom_box: Option<(f32, f32)>,
    /// Boîte changée en cours de route par un plugin (`creature:setHitbox`), prioritaire sur
    /// celle de la fiche ; pas enregistrée avec la créature
    set_box: Option<(f32, f32)>,
    /// Nom sous lequel elle est annoncée au jeu quand son apparence vient du pack de ressources
    ident: Option<String>,
    /// Monstre apparu de lui-même la nuit : il disparaît quand plus aucun joueur n'est près
    natural: bool,
    /// En feu (un zombie au soleil)
    pub(super) burning: bool,
    /// Rendue hostile (ou paisible) par sa fiche : Some(None) paisible, Some(Some(…)) hostile
    /// avec ses dégâts, sa vue et son nom dans le message de mort ; None : comme son espèce
    custom_hostile: Option<Option<(f32, f32, &'static str)>>,
    /// Tir voulu par sa fiche : (projectile, dégâts, ticks entre deux tirs, portée)
    custom_ranged: Option<(String, f32, u32, f32)>,
    /// Explosion voulue par sa fiche (puissance)
    custom_explode: Option<f32>,
    /// Potion voulue par sa fiche pour ses projectiles (variante)
    custom_potion: Option<u16>,
    /// Blaze : boules de feu déjà tirées dans la rafale en cours
    burst: u8,
    /// En feu jusqu'à ce tick (0 : non) — feu, lave, boule de feu
    /// Niveau de butin de l'arme du dernier joueur à l'avoir frappée
    pub looting: u8,
    /// Noyé armé d'un trident : il le lance au lieu de frapper
    pub trident: bool,
    /// Secondes d'air qui lui restent sous l'eau, et secondes passées la tête sous l'eau
    pub air: u8,
    pub soak: u8,
    /// Secondes passées hors de l'eau (axolotl, dauphin : ils se dessèchent)
    pub dry: u16,
    /// Piglin : ticks restants à admirer le lingot d'or reçu, avant de rendre son troc
    pub barter: u32,
    /// Inclinaison du corps (poulpes), en degrés, et la dernière envoyée
    pub tilt: f32,
    pub sent_tilt: f32,
    /// Warden : ce qu'il est en train de faire (sortir de terre, rugir, charger l'onde sonique,
    /// s'enfouir), et depuis combien de ticks il le fait
    pub act: WardenAct,
    pub act_ticks: u32,
    /// Warden : sa colère envers chaque suspect (joueur ou créature), de 0 à 150 ; à 80 il
    /// attaque (« anger_level » de la fiche du jeu)
    pub suspects: Vec<(Prey, u32)>,
    /// Warden : ce qu'il a rugi de poursuivre, l'endroit d'un bruit à aller voir, et le tick du
    /// prochain battement de cœur et du prochain flair
    pub focus: Option<Prey>,
    pub investigate: Option<(f32, f32, f32)>,
    pub beat_at: u64,
    pub sniff_at: u64,
    /// Warden : la plus courte distance (au carré) à sa cible, et depuis combien de ticks il
    /// ne s'en rapproche plus (coincé : c'est là qu'il tire son onde sonique)
    pub best_far: f32,
    pub stuck: u32,
    pub fire_until: u64,
    /// Sa cible, telle que le jeu la connaît (0 : aucune) : un archer qui en a une lève son arc
    aim: i64,
    /// Tourné vers sa cible, à portée et la vue dégagée
    facing: bool,
    /// Phantom : hauteur du point autour duquel il tourne, et ticks passés dans son piqué
    anchor_y: f32,
    dive: u16,
    /// Creeper : ticks écoulés depuis qu'il a allumé sa mèche (0 : éteinte)
    fuse: u8,
    /// Nom affiché au-dessus d'elle, et s'il reste visible de loin
    label: String,
    label_always: bool,
    /// Motif de la robe (cheval)
    mark: i32,
    /// Apprivoisé (montures)
    tamed: bool,
    /// Qualités d'une monture, tirées à sa naissance : vitesse, saut, force (lama)
    move_speed: f32,
    jump: f32,
    strength: u8,
    /// Sellée (monture)
    saddled: bool,
    /// Patience gagnée au dressage (chaque essai raté la fait monter)
    temper: u32,
    /// Joueur en selle
    pub rider: Option<SocketAddr>,
    /// Ticks avant l'essai de dressage (cavalier sur une monture sauvage)
    tame_in: u32,
    /// Tick du dernier déplacement imposé par le cavalier
    driven: u64,
    /// Écart entre la hauteur que donne le jeu du cavalier et celle de la monture (mesuré
    /// au sol, il laisse voir ses sauts)
    ride_offset: Option<f32>,
    /// Ticks restants cabrée
    rearing: u32,
    /// En l'air (saut d'une monture dirigée)
    airborne: bool,
    /// Plus haute position depuis que la monture dirigée a quitté le sol (dégâts de chute)
    fall_peak: Option<f32>,
    /// Tenue en laisse
    pub leash: Option<Leash>,
    /// Porte un coffre (âne, mule, lama)
    chested: bool,
    /// Ticks d'accélération restants (cochon piqué par la carotte sur un bâton)
    boost: u32,
    /// Chèvre : cornes restantes (une tombe quand elle fonce dans un bloc dur), attente avant
    /// la prochaine charge, charge en cours (direction, ticks restants), saut en cours
    horns: u8,
    ram_cooldown: u32,
    ram: Option<(f32, f32, u32)>,
    leap: u32,
    /// Tatou : son état (0 déroulé, 1 enroulé, 2 enroulé et jetant un œil, 3 enroulé et
    /// rassuré, 4 en train de se dérouler), ticks restants dans cet état, et le joueur qui l'a
    /// frappé en dernier (il le craint, même immobile)
    pub roll: u8,
    roll_ticks: u32,
    roll_foe: Option<SocketAddr>,
    /// Effets de potion en cours : (effet, niveau, tick de fin). Poison, flétrissement et
    /// régénération seulement
    pub fx: Vec<(i32, u8, u64)>,
    /// (dernier état annoncé aux joueurs)
    roll_sent: u8,
    /// Lapin : plant de carottes visé
    garden: Option<(i32, i32, i32)>,
    /// Lama : celui qu'il suit en caravane ; joueur qui l'a frappé (il lui crache dessus)
    caravan: Option<i64>,
    angry: Option<(SocketAddr, u32)>,
    /// Champimeuh brune qui a mangé une fleur : son prochain bol sera une soupe suspecte
    stew: bool,
    /// Inventaire d'une monture : 0 selle, 1 armure (cheval) ou tapis (lama), puis le coffre ;
    /// chaque case : (nom de l'objet, quantité)
    items: Vec<Option<(String, u8)>>,
    /// Ce que ces objets ont en propre, par case : (objet, variante, usure, enchantements,
    /// nom et description). Ne vaut que si la case porte encore cet objet.
    item_kinds: Vec<Option<ItemKind>>,
    /// Loup apprivoisé : nom de son maître, son identifiant s'il est connecté (-1 sinon),
    /// assis, en train de le rejoindre
    owner: Option<String>,
    owner_id: i64,
    sitting: bool,
    following: bool,
    /// Joueur qu'un plugin lui fait suivre (familier)
    leader: Option<String>,
    /// Créature immobile d'un plugin (`creature:setStatic(true)`) : ni IA, ni gravité, ni
    /// recul ; elle reste où le plugin la met (PNJ, coffre, décor). Montée, elle ne suit pas
    /// son cavalier : il y est assis (siège)
    fixed: bool,
    /// Invisible pour les joueurs (`creature:setInvisible(true)`) : son cavalier, lui, se voit
    hidden: bool,
    /// Équipement posé par un plugin (`creature:setEquipment`) : main, casque, plastron,
    /// jambières, bottes (nom d'objet, vide : rien). Sans lui, ce que l'espèce tient d'habitude.
    equipment: Option<Box<[String; 6]>>,
    /// Distance (en blocs) jusqu'à laquelle les joueurs la voient, réglée par un plugin
    /// (`creature:setViewDistance`) ; 0 : la distance ordinaire (`VIEW`). Plus loin que les
    /// chunks gardés autour des joueurs, elle reste en mémoire tant que quelqu'un la voit.
    view: f32,
    /// Créature immobile montée : jusqu'où son cavalier tourne la tête, en degrés de chaque
    /// côté (`creature:setRiderLook`) ; 0 : un quart de tour (90). 180 : sans limite. Pas
    /// enregistré
    rider_look: f32,
    /// Joueurs (pseudo en minuscules) à qui elle est cachée (`creature:hideFrom(joueur)`) ;
    /// pas enregistré : une créature rangée puis revenue est de nouveau vue de tous
    hidden_from: std::collections::HashSet<String>,
    /// Texte du bouton d'interaction montré par le jeu quand on la vise (mobile, manette) ;
    /// vide : pas de bouton
    interact: String,
    /// Mise en selle par un plugin : son cavalier la dirige, quelle que soit son espèce
    plugin_ridden: bool,
    /// Posée sur un joueur par un plugin : son pseudo, et la place qu'elle y occupe, comptée
    /// depuis les yeux du joueur (x, y, z)
    perched: Option<(String, (f32, f32, f32))>,
    /// Créature de passage (`creature:setPersistent(false)`) : jamais enregistrée dans le
    /// monde ; elle disparaît à l'arrêt du serveur ou quand plus aucun joueur n'est près d'elle
    transient: bool,
    /// Loup : sa cible, ticks avant la prochaine morsure
    attack: Option<Prey>,
    bite_in: u32,
    /// État à renvoyer aux joueurs (changé pendant qu'il réfléchissait)
    refresh: bool,
    /// Villageois : là où il vit (il ne s'en éloigne pas)
    home: Option<(f32, f32, f32)>,
    /// Villageois : ticks passés la nuit loin de chez lui ; point de rassemblement du village
    late: u32,
    meet: Option<(f32, f32)>,
    /// Villageois : où aller une fois la porte visée franchie
    errand: Option<(f32, f32)>,
    /// Villageois : expérience gagnée en échangeant (elle fait son niveau)
    trade_xp: i32,
    /// Usure de ses offres : nombre d'échanges conclus, offre par offre
    trade_uses: Vec<i32>,
    /// Dernier réassort connu (voir `restocks_before`) ; -1 : pas encore regardé
    trade_restock: i64,
    /// Villageois endormi : là où il est couché (sur son lit)
    asleep: Option<(f32, f32, f32)>,
    /// Villageois : son poste de travail (le bloc qui fait son métier)
    station: Option<(i32, i32, i32)>,
    /// Abeille : chargée de nectar (elle rentre à sa ruche, `station`)
    nectar: bool,
    /// Abeille : la fleur qu'elle butine, et depuis combien de ticks
    flower: Option<(i32, i32, i32)>,
    pollen: u32,
    /// Abeille : cultures qu'elle peut encore faire pousser en rentrant
    crops: u8,
    /// Abeille : ticks de repos avant de chercher une fleur
    bee_rest: u32,
    /// Ticks passés coincée contre un bloc (l'abeille finit par renoncer à son but)
    bee_stuck: u32,
    /// Pas de nouvelle recherche de poste avant ce tick
    job_wait: u64,
    /// Villageois : chemin calculé vers sa destination (points restants, le prochain à la fin)
    path: Vec<(f32, f32)>,
    /// Zombie devant une porte en bois : depuis combien de ticks il la frappe
    door: u16,
    /// Pas de nouveau calcul de chemin avant ce tick
    path_wait: u64,
    /// Destination d'un plugin à rejoindre par un chemin calculé (`creature:pathTo`)
    path_dest: Option<(f32, f32, f32)>,
    /// Ticks passés à viser le même point du chemin (au-delà de trois secondes : bloqué)
    path_ticks: u32,
    /// État des créatures arrivées plus tard (gardien, shulker, vex, boss…) : voir `kin.rs`
    pub ext: Ext,
}

impl Mob {
    /// Distance (en blocs) jusqu'à laquelle les joueurs la voient
    fn view_distance(&self) -> f32 {
        if self.view > 0.0 {
            self.view
        } else {
            VIEW
        }
    }

    fn baby(&self) -> bool {
        self.age < 0
    }
    /// Seconde série d'indicateurs (donnée 92) : ceux du serveur officiel, plus « endormi »
    /// (indicateur 76) pour un villageois couché.
    fn flags2(&self) -> i64 {
        const BASE: i64 = -9_223_372_036_821_221_376;
        let mut f = BASE;
        if self.asleep.is_some() {
            f |= 1 << 12;
        }
        // (indicateur 88 : face à sa cible, prêt à tirer)
        if self.facing {
            f |= 1 << 24;
        }
        // Warden : l'animation de ce qu'il fait (« query.is_roaring », « is_emerging »,
        // « is_digging », « is_sonic_boom » des animations du jeu)
        f |= match self.act {
            WardenAct::None => 0,
            WardenAct::Roaring => 1 << (84 - 64),
            WardenAct::Emerging => 1 << (104 - 64),
            WardenAct::Digging => 1 << (106 - 64),
            WardenAct::SonicBoom => 1 << (107 - 64),
            WardenAct::Sniffing => 1 << (105 - 64),
        };
        // (les manies : couché, endormi, fait le mort… voir `habits.rs`)
        f | self.ext.flags2 as i64
    }
    fn flags(&self) -> i64 {
        let mut f = bedrock::MOB_FLAGS;
        if self.burning {
            f |= 1; // en feu
        }
        // Vindicateur en chasse : il décroise les bras et brandit sa hache ; abeille fâchée :
        // ses yeux rougissent (texture « angry » du jeu, `query.is_angry`)
        if matches!(self.species, Species::Vindicator | Species::Bee) && self.attack.is_some() {
            f |= bedrock::FLAG_ANGRY;
        }
        // Abeille chargée de nectar : pollen sur le corps et gouttes (`query.is_powered` dans les
        // fichiers du jeu : drapeau « powered », bit 9)
        if self.species == Species::Bee && self.nectar {
            f |= 1 << 9;
        }
        // Creeper chargé par la foudre : son aura bleue (même drapeau « powered »)
        if self.species == Species::Creeper && self.mark == 1 {
            f |= 1 << 9;
        }
        if self.fuse > 0 {
            f |= 1 << 10; // mèche allumée : le creeper gonfle et clignote
        }
        if self.baby() {
            f |= bedrock::FLAG_BABY;
        }
        // Créature nommée : son nom se montre quand on la vise ; toujours, même de loin, si son
        // nom vient d'un plugin (setNameTag, réglage nameVisible) et pas d'une étiquette
        if !self.label.is_empty() {
            f |= bedrock::FLAG_CAN_SHOW_NAME;
            if self.label_always {
                f |= bedrock::FLAG_ALWAYS_SHOW_NAME;
            }
        }
        if self.love > 0 {
            f |= bedrock::FLAG_IN_LOVE;
        }
        if self.sheared {
            f |= bedrock::FLAG_SHEARED;
        }
        // (golem « apprivoisé » : bâti par un joueur, rien à montrer)
        if self.tamed && self.species != Species::IronGolem {
            f |= bedrock::FLAG_TAMED;
        }
        if self.rearing > 0 {
            f |= bedrock::FLAG_REARING;
        }
        if self.leash.is_some() {
            f |= bedrock::FLAG_LEASHED;
        }
        if self.chested {
            f |= bedrock::FLAG_CHESTED;
        }
        if self.sitting {
            f |= bedrock::FLAG_SITTING;
        }
        // Loup en colère : il s'en prend à un joueur, ou sauvage il se bat
        if self.species == Species::Wolf && matches!(self.attack, Some(Prey::Player(_))) {
            f |= bedrock::FLAG_ANGRY;
        }
        if self.perched.is_some() {
            f |= bedrock::FLAG_RIDING;
        }
        // Immobile : le jeu ne la fait ni tomber ni bouger de lui-même
        if self.fixed {
            f = (f | bedrock::FLAG_NO_AI) & !bedrock::FLAG_GRAVITY;
        }
        if self.hidden {
            f |= bedrock::FLAG_INVISIBLE;
        }
        // Montée par la volonté d'un plugin : dirigée par son cavalier, sellée ou non (immobile,
        // c'est un siège : le cavalier ne la dirige pas)
        if self.plugin_ridden && !self.fixed {
            f |= bedrock::FLAG_WASD_CONTROLLED;
        }
        if self.saddled {
            f |= bedrock::FLAG_SADDLED;
            // Apprivoisée et sellée : son cavalier la dirige (saut chargé du cheval)
            if self.tamed && self.species.steerable() {
                f |= bedrock::FLAG_WASD_CONTROLLED | bedrock::FLAG_CAN_POWER_JUMP;
            }
        }
        f | self.ext.flags as i64
    }
    /// Taille de l'inventaire d'une monture : selle et armure, plus le coffre (15 cases pour
    /// l'âne et la mule, 3 par point de force pour le lama ; au plus `MAX_MOB_SLOTS`)
    fn inventory_size(&self) -> usize {
        if !self.species.mount() {
            return 0;
        }
        let chest = match (self.chested, self.species) {
            (true, Species::Llama) => 3 * self.strength.max(1) as usize,
            (true, _) => 15,
            _ => 0,
        };
        2 + chest
    }
    /// L'inventaire à la bonne taille (coffre ajouté, ancienne monture)
    fn fit_items(&mut self) {
        let size = self.inventory_size();
        if self.items.len() != size {
            self.items.resize(size, None);
        }
    }
    /// Ce que l'objet de cette case a en propre, si la case porte encore cet objet.
    fn kind_at(&self, slot: usize) -> Option<ItemKind> {
        let kind = self.item_kinds.get(slot)?.as_ref()?;
        let (name, _) = self.items.get(slot)?.as_ref()?;
        (kind.0 == *name).then(|| kind.clone())
    }
    /// La pile `item` × `count` telle que la case `slot` la garde : avec la variante, l'usure,
    /// les enchantements et le nom de l'objet qui y a été mis.
    fn stack_at(&self, slot: usize, item: i16, count: u8) -> inventory::ItemStack {
        let plain = inventory::ItemStack::new(item, count, 0);
        match self.kind_at(slot) {
            Some((_, meta, damage, ench, label)) => inventory::ItemStack {
                meta,
                damage,
                ench: crate::item::Ench(ench),
                label,
                ..plain
            },
            None => plain,
        }
    }
    /// Ce qu'une pile a en propre, à ranger dans `item_kinds` avec son nom.
    fn kind_of(name: &str, stack: &inventory::ItemStack) -> ItemKind {
        (
            name.to_string(),
            stack.meta,
            stack.damage,
            stack.ench.0,
            stack.label,
        )
    }
    /// Armure ou tapis porté (case 1)
    fn body_item(&self) -> Option<&str> {
        self.items
            .get(1)
            .and_then(|i| i.as_ref())
            .map(|(n, _)| n.as_str())
    }
    /// Vitesse du jeu de cette créature (le cheval a la sienne)
    fn movement(&self) -> f32 {
        if self.custom_speed > 0.0 {
            self.custom_speed
        } else if self.species == Species::Horse && self.move_speed > 0.0 {
            self.move_speed
        } else if self.baby()
            && matches!(
                self.species,
                Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager
            )
        {
            // (un bébé zombie court bien plus vite qu'un adulte)
            0.35
        } else {
            self.species.movement()
        }
    }
    /// Dirigée par son cavalier (le jeu de celui-ci la déplace)
    fn driven_by_rider(&self) -> bool {
        self.rider.is_some()
            && !self.fixed
            && (self.plugin_ridden || (self.tamed && self.saddled && self.species.steerable()))
    }
    /// Slime : sa taille (1, 2 ou 4).
    fn slime_size(&self) -> f32 {
        if self.species.cube() {
            self.variant.clamp(1, 4) as f32
        } else {
            1.0
        }
    }
    /// Taille d'affichage : celle de l'espèce et de la fiche du plugin (le jeu grossit
    /// lui-même un slime d'après sa taille, donnée comme variante).
    fn shown_scale(&self) -> f32 {
        self.species.scale(self.baby()) * self.custom_scale
    }
    /// Insensible au feu et à la lave, comme dans le jeu.
    pub(super) fn fireproof(&self) -> bool {
        matches!(
            self.species,
            Species::Blaze
                | Species::Ghast
                | Species::WitherSkeleton
                | Species::Strider
                | Species::MagmaCube
                | Species::ZombifiedPiglin
                | Species::Warden
                | Species::Shulker
                | Species::Vex
                | Species::Creaking
                | Species::Wither
                | Species::EnderDragon
                | Species::EndCrystal
        )
    }

    /// L'identifiant de l'espèce (`minecraft:blaze`) : le jeu choisit ses bruits d'après lui.
    pub(super) fn sound_id(&self) -> &'static str {
        self.species.id()
    }

    /// Le nom à montrer pour cette créature : celui de sa fiche de plugin, sinon son espèce.
    pub(super) fn label(&self) -> String {
        match self.custom.and_then(crate::entity::custom::get) {
            Some(def) => def.name,
            None => self
                .species
                .id()
                .trim_start_matches("minecraft:")
                .to_string(),
        }
    }

    pub(super) fn size(&self) -> (f32, f32) {
        let (w, h) = self.species.size();
        let (w, h) = (w * self.slime_size(), h * self.slime_size());
        // (boîte de la fiche si le plugin en a donné une ; sinon celle de l'espèce, à sa taille)
        let (w, h) = self
            .set_box
            .or(self.custom_box)
            .unwrap_or((w * self.custom_scale, h * self.custom_scale));
        if self.baby() {
            (w / 2.0, h / 2.0)
        } else {
            (w, h)
        }
    }
    /// Boîte annoncée au jeu (données 53 et 54) : celle des fichiers du jeu, avant la taille
    /// d'affichage, que le jeu applique lui-même. Réduite ici aussi, celle d'un petit (ou d'un
    /// lapin) était réduite deux fois : trop petite pour le viser.
    /// Reçoit les valeurs de la fiche d'une créature créée par un plugin. `fresh` : elle vient
    /// d'apparaître, sa vie est celle de la fiche (rechargée, elle garde la sienne).
    fn take_custom(&mut self, rank: u16, def: &crate::entity::custom::CustomEntity, fresh: bool) {
        self.custom = Some(rank);
        self.custom_speed = def.speed.unwrap_or(0.0);
        self.custom_scale = def.scale;
        self.custom_box = def.hitbox;
        self.ident = def.own_model.then(|| def.name.clone());
        // Hostile ou paisible d'après la fiche ; ses dégâts et sa vue, ou ceux de l'espèce
        let natural = self.species.hostile();
        self.custom_hostile = match def.hostile {
            Some(true) => Some(Some((
                def.attack_damage.or(natural.map(|n| n.0)).unwrap_or(3.0),
                def.sight.or(natural.map(|n| n.1)).unwrap_or(16.0),
                def.cause,
            ))),
            Some(false) => Some(None),
            // (une vache qui tire ou qui explose s'en prend forcément aux joueurs)
            None if natural.is_none() && (def.ranged.is_some() || def.explosion.is_some()) => {
                Some(Some((
                    def.attack_damage.unwrap_or(0.0),
                    def.sight.unwrap_or(16.0),
                    def.cause,
                )))
            }
            None if def.attack_damage.is_some() || def.sight.is_some() => natural.map(|n| {
                Some((
                    def.attack_damage.unwrap_or(n.0),
                    def.sight.unwrap_or(n.1),
                    def.cause,
                ))
            }),
            None => None,
        };
        self.custom_ranged = def.ranged.clone();
        self.custom_explode = def.explosion;
        self.custom_potion = def.potion;
        self.label = def.display.clone();
        self.label_always = def.name_visible;
        if let Some(health) = def.health {
            self.max_health = health;
            if fresh {
                self.health = health;
            }
            self.health = self.health.min(health);
        }
    }
    /// Monstre : (dégâts, vue, nom dans le message de mort), d'après sa fiche ou son espèce.
    fn hostile(&self) -> Option<(f32, f32, &'static str)> {
        match self.custom_hostile {
            Some(own) => own,
            None => self.species.hostile(),
        }
    }
    /// Tireur : (projectile, dégâts, ticks entre deux tirs, portée), d'après sa fiche ou son espèce.
    fn ranged(&self) -> Option<(String, f32, u32, f32)> {
        self.custom_ranged.clone().or_else(|| {
            self.species
                .ranged()
                .map(|r| (r.0.to_string(), r.1, r.2, r.3))
        })
    }
    /// Potion que contient son prochain projectile : celle de sa fiche, ou pour la sorcière
    /// l'une des siennes, tirée au sort (`roll` de 0 à 99) : poison, lenteur, dégâts, faiblesse.
    fn potion(&self, roll: u32) -> Option<u16> {
        self.custom_potion.or_else(|| {
            (self.species == Species::Witch).then_some(match roll {
                0..=39 => 25,
                40..=64 => 17,
                65..=84 => 23,
                _ => 34,
            })
        })
    }
    /// Explose au contact : la puissance, d'après sa fiche ou son espèce.
    fn explodes(&self) -> Option<f32> {
        // (le creeper chargé explose deux fois plus fort)
        let charged = if self.species == Species::Creeper && self.mark == 1 {
            2.0
        } else {
            1.0
        };
        self.custom_explode
            .or(self.species.explodes().map(|p| p * charged))
    }
    fn hitbox(&self) -> (f32, f32) {
        let adult = self.species.scale(false);
        match self.set_box.or(self.custom_box) {
            // Boîte voulue par un plugin : annoncée divisée par la taille d'affichage, pour
            // que le jeu, qui la multiplie, retombe sur les dimensions demandées
            Some((w, h)) => (
                w / (adult * self.custom_scale),
                h / (adult * self.custom_scale),
            ),
            None => {
                let (w, h) = self.species.size();
                (w * self.slime_size() / adult, h * self.slime_size() / adult)
            }
        }
    }
}

/// Au plus tant de créatures en mémoire à la fois (au-delà, les terres neuves n'en reçoivent
/// plus ; celles qui sont enregistrées reviennent toujours)
const MAX_MOBS: usize = 4000;
/// Monstres apparus d'eux-mêmes autour d'un joueur, au plus.
const MONSTERS_PER_PLAYER: usize = 8;
/// Rayon d'affichage
const VIEW: f32 = 80.0;
/// Distance de vue la plus grande qu'un plugin peut donner à une créature (`setViewDistance`)
const MAX_VIEW: f32 = 512.0;
/// Chunks examinés autour de chaque joueur pour y installer des animaux
const POPULATE_RADIUS: i32 = 4;
/// Ce qu'on enregistre d'une créature.
/// Variante, usure, enchantements et étiquette d'un objet rangé dans une monture.
type ItemKind = (String, u16, u16, u64, u32);

/// Cases d'objets d'une créature, au plus : celles du plus grand lama (selle, tapis, 15 cases)
const MAX_MOB_SLOTS: usize = 2 + 15;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MobRecord {
    pub species: Species,
    pub pos: (f32, f32, f32),
    pub yaw: f32,
    pub health: f32,
    pub age: i64,
    pub color: u8,
    pub variant: i32,
    pub sheared: bool,
    pub max_health: f32,
    /// Nom de la créature créée par un plugin (vide : une créature du jeu)
    pub custom: String,
    /// Monstre apparu de lui-même (voir `Mob::natural`)
    pub natural: bool,
    pub mark: i32,
    pub tamed: bool,
    pub move_speed: f32,
    pub jump: f32,
    pub strength: u8,
    pub saddled: bool,
    pub temper: u32,
    /// Attachée à la barrière de ce bloc
    pub knot: Option<(i32, i32, i32)>,
    pub chested: bool,
    /// Cornes de la chèvre
    pub horns: u8,
    /// Inventaire d'une monture : (case, objet, quantité)
    pub items: Vec<(u8, String, u8)>,
    /// … et ce que ces objets ont en propre : (case, objet, variante, usure, enchantements,
    /// nom, lignes de description)
    pub kinds: Vec<(u8, String, u16, u16, u64, String, Vec<String>)>,
    /// Loup apprivoisé : son maître, assis
    pub owner: Option<String>,
    /// Joueur qu'un plugin lui fait suivre (familier)
    pub leader: Option<String>,
    /// Immobile (voir `Mob::fixed`) et texte de son bouton d'interaction
    pub fixed: bool,
    pub hidden: bool,
    /// Distance de vue réglée par un plugin (0 : ordinaire)
    pub view: f32,
    pub interact: String,
    pub sitting: bool,
    /// Villageois : là où il vit
    pub home: Option<(f32, f32, f32)>,
    /// Villageois : expérience d'échange et usure de ses offres
    pub trade_xp: i32,
    pub trade_uses: Vec<i32>,
    /// Villageois : dernier réassort connu (-1 : jamais regardé)
    pub trade_restock: i64,
    /// Villageois : son poste de travail ; abeille : sa ruche
    pub station: Option<(i32, i32, i32)>,
    /// Abeille chargée de nectar
    pub nectar: bool,
}

impl MobRecord {
    pub fn to_json(&self) -> Json {
        let n = |v: f32| Json::Num((v as f64 * 100.0).round() / 100.0);
        Json::Obj(vec![
            ("kind".into(), Json::Str(self.species.id().into())),
            ("x".into(), n(self.pos.0)),
            ("y".into(), n(self.pos.1)),
            ("z".into(), n(self.pos.2)),
            ("yaw".into(), n(self.yaw)),
            ("health".into(), n(self.health)),
            ("age".into(), Json::Num(self.age as f64)),
            ("color".into(), Json::Num(self.color as f64)),
            ("variant".into(), Json::Num(self.variant as f64)),
            ("sheared".into(), Json::Bool(self.sheared)),
            ("max_health".into(), n(self.max_health)),
            ("custom".into(), Json::Str(self.custom.clone())),
            ("natural".into(), Json::Bool(self.natural)),
            ("mark".into(), Json::Num(self.mark as f64)),
            ("tamed".into(), Json::Bool(self.tamed)),
            (
                "speed".into(),
                Json::Num((self.move_speed as f64 * 10000.0).round() / 10000.0),
            ),
            (
                "jump".into(),
                Json::Num((self.jump as f64 * 10000.0).round() / 10000.0),
            ),
            ("strength".into(), Json::Num(self.strength as f64)),
            ("saddled".into(), Json::Bool(self.saddled)),
            ("temper".into(), Json::Num(self.temper as f64)),
            (
                "knot".into(),
                match self.knot {
                    Some((x, y, z)) => Json::Arr(vec![
                        Json::Num(x as f64),
                        Json::Num(y as f64),
                        Json::Num(z as f64),
                    ]),
                    None => Json::Null,
                },
            ),
            ("chested".into(), Json::Bool(self.chested)),
            ("horns".into(), Json::Num(self.horns as f64)),
            (
                "owner".into(),
                match &self.owner {
                    Some(o) => Json::Str(o.clone()),
                    None => Json::Null,
                },
            ),
            (
                "leader".into(),
                match &self.leader {
                    Some(l) => Json::Str(l.clone()),
                    None => Json::Null,
                },
            ),
            ("sitting".into(), Json::Bool(self.sitting)),
            ("static".into(), Json::Bool(self.fixed)),
            ("invisible".into(), Json::Bool(self.hidden)),
            ("view".into(), n(self.view)),
            ("interact".into(), Json::Str(self.interact.clone())),
            (
                "home".into(),
                match self.home {
                    Some((x, y, z)) => Json::Arr(vec![n(x), n(y), n(z)]),
                    None => Json::Null,
                },
            ),
            (
                "station".into(),
                match self.station {
                    Some((x, y, z)) => Json::Arr(vec![
                        Json::Num(x as f64),
                        Json::Num(y as f64),
                        Json::Num(z as f64),
                    ]),
                    None => Json::Null,
                },
            ),
            ("nectar".into(), Json::Bool(self.nectar)),
            ("trade_xp".into(), Json::Num(self.trade_xp as f64)),
            (
                "trade_uses".into(),
                Json::Arr(
                    self.trade_uses
                        .iter()
                        .map(|u| Json::Num(*u as f64))
                        .collect(),
                ),
            ),
            ("trade_restock".into(), Json::Num(self.trade_restock as f64)),
            (
                "items".into(),
                Json::Arr(
                    self.items
                        .iter()
                        .map(|(slot, name, count)| {
                            Json::Arr(vec![
                                Json::Num(*slot as f64),
                                Json::Str(name.clone()),
                                Json::Num(*count as f64),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "kinds".into(),
                Json::Arr(
                    self.kinds
                        .iter()
                        .map(|(slot, item, meta, damage, ench, name, lore)| {
                            // (enchantements en deux moitiés : un nombre JSON ne garde pas 60 bits)
                            Json::Arr(vec![
                                Json::Num(*slot as f64),
                                Json::Str(item.clone()),
                                Json::Num(*meta as f64),
                                Json::Num(*damage as f64),
                                Json::Num((*ench & 0x3fff_ffff) as f64),
                                Json::Num((*ench >> 30) as f64),
                                Json::Str(name.clone()),
                                Json::Arr(lore.iter().map(|l| Json::Str(l.clone())).collect()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    pub fn from_json(v: &Json) -> Option<MobRecord> {
        let species = v
            .get("kind")
            .and_then(|k| k.as_str())
            .and_then(Species::from_id)?;
        let num = |k: &str| {
            v.get(k)
                .and_then(|n| n.as_f64())
                .filter(|n| n.abs() < 3.0e7)
        };
        // (une créature créée par un plugin peut avoir plus de vie que son espèce)
        let custom = v
            .get("custom")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        let ceiling = if custom.is_empty() {
            species.health()
        } else {
            1024.0
        };
        let max_health =
            (num("max_health").unwrap_or(species.health() as f64) as f32).clamp(1.0, ceiling);
        Some(MobRecord {
            species,
            pos: (num("x")? as f32, num("y")? as f32, num("z")? as f32),
            yaw: num("yaw").unwrap_or(0.0) as f32,
            health: (num("health").unwrap_or(max_health as f64) as f32).clamp(0.5, max_health),
            max_health,
            custom,
            natural: v.get("natural").and_then(|s| s.as_bool()).unwrap_or(false),
            mark: num("mark").unwrap_or(0.0) as i32,
            tamed: v.get("tamed").and_then(|s| s.as_bool()).unwrap_or(false),
            move_speed: num("speed").unwrap_or(0.0) as f32,
            jump: num("jump").unwrap_or(0.0) as f32,
            strength: num("strength").unwrap_or(0.0).clamp(0.0, 5.0) as u8,
            saddled: v.get("saddled").and_then(|s| s.as_bool()).unwrap_or(false),
            temper: num("temper").unwrap_or(0.0).clamp(0.0, 100.0) as u32,
            knot: v
                .get("knot")
                .and_then(|k| k.as_arr())
                .and_then(|k| match k {
                    [x, y, z] => Some((x.as_f64()? as i32, y.as_f64()? as i32, z.as_f64()? as i32)),
                    _ => None,
                }),
            chested: v.get("chested").and_then(|s| s.as_bool()).unwrap_or(false),
            horns: num("horns").unwrap_or(2.0).clamp(0.0, 2.0) as u8,
            owner: v
                .get("owner")
                .and_then(|o| o.as_str())
                .filter(|o| !o.is_empty() && o.len() <= 64)
                .map(|o| o.to_string()),
            leader: v
                .get("leader")
                .and_then(|o| o.as_str())
                .filter(|o| !o.is_empty() && o.len() <= 32)
                .map(|o| o.to_string()),
            fixed: v.get("static").and_then(|s| s.as_bool()).unwrap_or(false),
            hidden: v
                .get("invisible")
                .and_then(|s| s.as_bool())
                .unwrap_or(false),
            view: v
                .get("view")
                .and_then(|s| s.as_f64())
                .map(|d| (d as f32).clamp(0.0, MAX_VIEW))
                .unwrap_or(0.0),
            interact: v
                .get("interact")
                .and_then(|o| o.as_str())
                .map(|o| o.chars().filter(|c| !c.is_control()).take(64).collect())
                .unwrap_or_default(),
            sitting: v.get("sitting").and_then(|s| s.as_bool()).unwrap_or(false),
            home: v
                .get("home")
                .and_then(|k| k.as_arr())
                .and_then(|k| match k {
                    [x, y, z] => Some((x.as_f64()? as f32, y.as_f64()? as f32, z.as_f64()? as f32)),
                    _ => None,
                }),
            station: v
                .get("station")
                .and_then(|k| k.as_arr())
                .and_then(|k| match k {
                    [x, y, z] => Some((x.as_f64()? as i32, y.as_f64()? as i32, z.as_f64()? as i32)),
                    _ => None,
                }),
            nectar: v.get("nectar").and_then(|s| s.as_bool()).unwrap_or(false),
            trade_xp: num("trade_xp").unwrap_or(0.0).clamp(0.0, 100_000.0) as i32,
            trade_restock: num("trade_restock")
                .map(|n| n.clamp(-1.0, 1.0e15) as i64)
                .unwrap_or(-1),
            trade_uses: v
                .get("trade_uses")
                .and_then(|k| k.as_arr())
                .map(|k| {
                    k.iter()
                        .take(16)
                        .map(|u| u.as_f64().unwrap_or(0.0).clamp(0.0, 64.0) as i32)
                        .collect()
                })
                .unwrap_or_default(),
            items: v
                .get("items")
                .and_then(|i| i.as_arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|e| match e.as_arr()? {
                    [slot, name, count] => Some((
                        slot.as_f64()?.clamp(0.0, 64.0) as u8,
                        name.as_str()?.to_string(),
                        count.as_f64()?.clamp(1.0, 64.0) as u8,
                    )),
                    _ => None,
                })
                .collect(),
            kinds: v
                .get("kinds")
                .and_then(|i| i.as_arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|e| match e.as_arr()? {
                    [slot, item, meta, damage, lo, hi, name, lore] => Some((
                        slot.as_f64()?.clamp(0.0, 64.0) as u8,
                        item.as_str()?.to_string(),
                        meta.as_f64()?.clamp(0.0, 32767.0) as u16,
                        damage.as_f64()?.clamp(0.0, 65535.0) as u16,
                        lo.as_f64()?.max(0.0) as u64 | ((hi.as_f64()?.max(0.0) as u64) << 30),
                        name.as_str()?.to_string(),
                        lore.as_arr()?
                            .iter()
                            .filter_map(|l| l.as_str().map(|s| s.to_string()))
                            .collect(),
                    )),
                    _ => None,
                })
                .collect(),
            age: num("age").unwrap_or(0.0) as i64,
            color: num("color").unwrap_or(0.0) as u8 & 15,
            variant: num("variant").unwrap_or(0.0) as i32,
            sheared: v.get("sheared").and_then(|s| s.as_bool()).unwrap_or(false),
        })
    }
}

impl Mob {
    fn record(&self) -> MobRecord {
        MobRecord {
            species: self.species,
            pos: self.pos,
            yaw: self.yaw,
            health: self.health,
            age: self.age,
            color: self.color,
            variant: self.variant,
            sheared: self.sheared,
            max_health: self.max_health,
            custom: self
                .custom
                .and_then(crate::entity::custom::get)
                .map(|def| def.name)
                .unwrap_or_default(),
            natural: self.natural,
            mark: self.mark,
            tamed: self.tamed,
            move_speed: self.move_speed,
            jump: self.jump,
            strength: self.strength,
            saddled: self.saddled,
            temper: self.temper,
            knot: match self.leash {
                Some(Leash::Knot(_, pos)) => Some(pos),
                _ => None,
            },
            chested: self.chested,
            horns: self.horns,
            owner: self.owner.clone(),
            leader: self.leader.clone(),
            fixed: self.fixed,
            hidden: self.hidden,
            view: self.view,
            interact: self.interact.clone(),
            sitting: self.sitting,
            home: self.home,
            trade_xp: self.trade_xp,
            trade_uses: self.trade_uses.clone(),
            trade_restock: self.trade_restock,
            station: self.station,
            nectar: self.nectar,
            items: self
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, it)| it.as_ref().map(|(n, c)| (i as u8, n.clone(), *c)))
                .collect(),
            kinds: (0..self.items.len())
                .filter_map(|i| {
                    let (item, meta, damage, ench, label) = self.kind_at(i)?;
                    let (name, lore) = crate::item::label::get(label).unwrap_or_default();
                    Some((i as u8, item, meta, damage, ench, name, lore))
                })
                .collect(),
        }
    }
}

/// Crachat de lama en vol : identifiant, position, élan, ticks restants, joueur visé et
/// joueurs qui le voient.
pub(super) struct Spit {
    id: i64,
    pos: (f32, f32, f32),
    vel: (f32, f32, f32),
    ttl: u32,
    target: SocketAddr,
    viewers: Vec<SocketAddr>,
}

/// Petites fleurs (pour la soupe suspecte de la champimeuh brune)
const FLOWERS: [&str; 16] = [
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "wither_rose",
    "torchflower",
    "open_eyeblossom",
    "closed_eyeblossom",
];

/// Couleur de laine d'une teinture (None si ce n'en est pas une).
fn dye_color(item: &str) -> Option<u8> {
    const COLORS: [&str; 16] = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    match item {
        "ink_sac" => Some(15),
        "cocoa_beans" => Some(12),
        "lapis_lazuli" => Some(11),
        "bone_meal" => Some(0),
        _ => item
            .strip_suffix("_dye")
            .and_then(|c| COLORS.iter().position(|x| *x == c))
            .map(|i| i as u8),
    }
}

/// Espèce du petit de deux parents (None s'ils ne peuvent pas en avoir) : même espèce, ou
/// cheval et âne qui font une mule ; la mule n'a pas de petit.
fn mate(a: Species, b: Species) -> Option<Species> {
    match (a, b) {
        (Species::Mule, _) | (_, Species::Mule) => None,
        (Species::Horse, Species::Donkey) | (Species::Donkey, Species::Horse) => {
            Some(Species::Mule)
        }
        (a, b) if a == b => Some(a),
        _ => None,
    }
}

/// Durée pendant laquelle un piglin admire le lingot reçu (« admire_item » : 8 secondes dans
/// la fiche du jeu, troc rendu au bout de 6)
const BARTER_TICKS: u32 = 120;

/// Troc d'un piglin : (poids, objet, quantité min, max). Table du jeu de mémoire (le fichier de
/// butin n'est pas dans les échantillons Mojang) ; les objets enchantés et les potions de la
/// table manquent, les autres gardent leur poids (la flèche spectrale de Java n'existe pas
/// dans Bedrock : des flèches).
const BARTER: [(u32, &str, u8, u8); 15] = [
    (8, "iron_boots", 1, 1),
    (10, "potion", 1, 1),
    (10, "iron_nugget", 10, 36),
    (10, "ender_pearl", 2, 4),
    (20, "string", 3, 9),
    (20, "quartz", 5, 12),
    (40, "obsidian", 1, 1),
    (40, "crying_obsidian", 1, 3),
    (40, "fire_charge", 1, 1),
    (40, "leather", 2, 4),
    (40, "soul_sand", 2, 8),
    (40, "nether_brick", 2, 8),
    (40, "arrow", 6, 12),
    (40, "gravel", 8, 16),
    (40, "blackstone", 8, 16),
];

/// La colère d'un warden contre un suspect monte (150 au plus).
fn warden_anger(w: &mut Mob, who: Prey, by: u32) {
    match w.suspects.iter_mut().find(|s| s.0 == who) {
        Some(s) => s.1 = (s.1 + by).min(150),
        None => w.suspects.push((who, by.min(150))),
    }
}

/// Couleur d'un axolotl : rose, cyan, or ou brun, et le bleu une fois sur 1200 (comme dans le jeu).
fn axolotl_color(rng: &mut Rng) -> i32 {
    if rng.below(1200) == 0 {
        4
    } else {
        [0, 1, 2, 3][rng.below(4) as usize]
    }
}

/// Tirage pondéré : une espèce selon les poids (« minecraft:weight » des règles d'apparition).
fn pick_weighted(rng: &mut Rng, table: &[(Species, u32)]) -> Option<Species> {
    let total: u32 = table.iter().map(|e| e.1).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for (species, weight) in table {
        if roll < *weight {
            return Some(*species);
        }
        roll -= weight;
    }
    None
}

/// Générateur de hasard des créatures, d'après l'heure de démarrage.
pub(super) fn mob_rng() -> Rng {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    Rng::new(seed)
}

/// Dégâts de chute d'une monture (cheval, âne, mule) : comme un joueur (un demi-cœur par bloc
/// au-delà de 3), moins 5 comme dans les fichiers du jeu.
pub(crate) fn mount_fall_damage(distance: f32) -> f32 {
    ((distance - 3.0).ceil() - 5.0).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trader_follows_spawn_animals() {
        let mut cfg = crate::utils::config::Config::default();
        assert!(trader_comes(&cfg), "vient par défaut");
        cfg.spawn_animals = false;
        assert!(
            !trader_comes(&cfg),
            "spawn-animals coupé : ni marchand ni lamas"
        );
        cfg.spawn_animals = true;
        cfg.vanilla.trading = false;
        assert!(!trader_comes(&cfg), "échanges coupés : pas de marchand");
    }

    #[test]
    fn plugins_add_remove_and_clear_trades() {
        use super::plugin_trades as pt;
        // (métier fictif : les autres tests gardent les offres du jeu)
        let job = 999;
        let vanilla = vanilla_job_offers(5, 42);
        let mut list = vanilla.clone();
        pt::apply(job, &mut list);
        assert_eq!(list, vanilla, "rien de changé sans plugin");
        pt::add(job, ("emerald", 5), None, ("minecraft:name_tag", 1), 8, 2).unwrap();
        pt::remove(job, vanilla[0].sell.0);
        let mut list = vanilla.clone();
        pt::apply(job, &mut list);
        assert!(list.iter().all(|o| o.sell.0 != vanilla[0].sell.0));
        let added = list
            .iter()
            .find(|o| o.sell.0 == "name_tag")
            .expect("offre ajoutée");
        assert_eq!(
            (added.buy_a, added.max_uses, added.tier),
            (("emerald", 5), 8, 1)
        );
        assert!(
            list.windows(2).all(|w| w[0].tier <= w[1].tier),
            "rangées par niveau"
        );
        pt::clear(job, false);
        let mut list = vanilla.clone();
        pt::apply(job, &mut list);
        assert!(list.is_empty());
        pt::clear(job, true);
        let mut list = vanilla.clone();
        pt::apply(job, &mut list);
        assert_eq!(list, vanilla);
    }

    #[test]
    fn weighted_picks_follow_the_game_weights() {
        // Monstres de la surface : zombie 95 + 5, squelette 80, creeper 100, araignée 100,
        // enderman 10, sorcière 5 (règles d'apparition du jeu)
        let table = [
            (Species::Zombie, 95),
            (Species::ZombieVillager, 5),
            (Species::Skeleton, 80),
            (Species::Creeper, 100),
            (Species::Spider, 100),
            (Species::Enderman, 10),
            (Species::Witch, 5),
        ];
        let mut rng = Rng::new(7);
        let mut count: HashMap<&'static str, u32> = HashMap::new();
        for _ in 0..39_500 {
            *count
                .entry(pick_weighted(&mut rng, &table).unwrap().id())
                .or_default() += 1;
        }
        let near = |id: &str, expected: u32| {
            let got = count.get(id).copied().unwrap_or(0);
            assert!(
                got.abs_diff(expected) < expected / 10 + 40,
                "{} : {} au lieu d'environ {}",
                id,
                got,
                expected
            );
        };
        near("minecraft:zombie", 9500);
        near("minecraft:skeleton", 8000);
        near("minecraft:creeper", 10000);
        near("minecraft:enderman", 1000);
        near("minecraft:witch", 500);
        assert_eq!(pick_weighted(&mut rng, &[]), None);
        assert_eq!(pick_weighted(&mut rng, &[(Species::Cow, 0)]), None);
        assert_eq!(
            pick_weighted(&mut rng, &[(Species::Cow, 0), (Species::Pig, 3)]),
            Some(Species::Pig)
        );
    }

    #[test]
    fn smite_and_bane_know_their_prey() {
        assert!(
            Species::Zombie.undead()
                && Species::Skeleton.undead()
                && Species::Phantom.undead()
                && Species::Drowned.undead()
        );
        assert!(
            Species::Spider.arthropod()
                && Species::CaveSpider.arthropod()
                && Species::Silverfish.arthropod()
        );
        // Aucune espèce n'est les deux ; les animaux, le creeper et l'enderman ne sont ni l'un ni l'autre
        assert!(Species::ALL.iter().all(|s| !(s.undead() && s.arthropod())));
        assert!([
            Species::Cow,
            Species::Creeper,
            Species::Enderman,
            Species::Witch
        ]
        .iter()
        .all(|s| !s.undead() && !s.arthropod()));
    }

    #[test]
    fn mates_and_foods_follow_the_game() {
        assert_eq!(mate(Species::Horse, Species::Donkey), Some(Species::Mule));
        assert_eq!(mate(Species::Donkey, Species::Horse), Some(Species::Mule));
        assert_eq!(
            mate(Species::Mule, Species::Mule),
            None,
            "la mule n'a pas de petit"
        );
        assert_eq!(mate(Species::Cow, Species::Mooshroom), None);
        assert_eq!(mate(Species::Goat, Species::Goat), Some(Species::Goat));
        assert!(Species::Horse.mount() && Species::Llama.mount() && !Species::Goat.mount());
        assert!(
            Species::Horse.breed_items().contains(&"golden_carrot")
                && Species::Horse.tempt().contains(&"golden_apple")
        );
        assert!(
            Species::Llama.tempt().is_empty(),
            "le lama ne suit pas la nourriture"
        );
        // Vitesses du jeu : une vache se promène (0,25 × 0,8) à moins de 2 blocs par seconde,
        // fuit (× 1,25) à peu près au pas d'un joueur
        let walk = ground_speed(0.25 * 0.8) * 20.0;
        let flee = ground_speed(0.25 * 1.25) * 20.0;
        assert!(
            (1.5..2.0).contains(&walk) && (4.0..4.6).contains(&flee),
            "{} {}",
            walk,
            flee
        );
        assert!(ground_speed(10.0) <= 0.4);
        assert_eq!(Species::Llama.breed_items(), &["hay_block"]);
        assert!(Species::Mule.breed_items().is_empty());
        assert!(Species::Horse
            .heal_items()
            .iter()
            .any(|(i, h)| *i == "hay_block" && *h == 20.0));
        for s in Species::ALL {
            assert_eq!(Species::from_id(s.id()), Some(s));
            // (le villageois ne se nourrit pas à la main)
            // (ni le reste du bestiaire, au comportement générique : il ne se reproduit pas encore)
            assert!(
                matches!(s, Species::Villager | Species::IronGolem)
                    || s.hostile().is_some()
                    || s.breed_items().is_empty()
                    || !s.grow_items().is_empty(),
                "{:?} : un petit doit pouvoir grandir plus vite",
                s
            );
        }
    }

    /// Chaque espèce a de quoi vivre (vie, taille) et son butin existe dans le jeu ; celles qui
    /// nagent ou volent ne marchent pas, et inversement.
    #[test]
    fn every_species_is_complete() {
        let data = crate::data::GameData::load(std::path::Path::new("data")).unwrap();
        assert_eq!(Species::ALL.len(), 89);
        for s in Species::ALL {
            assert!(
                s.health() > 0.0 && s.size().0 > 0.0 && s.size().1 > 0.0,
                "{:?}",
                s
            );
            assert!(s.id().starts_with("minecraft:"), "{:?}", s);
            assert!(!(s.flies().is_some() && s.swims().is_some()), "{:?}", s);
            for (item, min, max) in s.drops() {
                assert!(
                    data.item(item).is_some(),
                    "{:?} : objet inconnu {}",
                    s,
                    item
                );
                assert!(min <= max, "{:?}", s);
            }
        }
        assert!(
            Species::Cod.swims().is_some()
                && Species::Bat.flies().is_some()
                && Species::Fox.swims().is_none()
        );
        assert!(
            Species::Piglin.hostile().is_some()
                && Species::ZombifiedPiglin.neutral()
                && Species::Fox.hostile().is_none()
        );
        assert_eq!(
            Species::from_id("minecraft:zombie_pigman"),
            Some(Species::ZombifiedPiglin)
        );
    }

    #[test]
    fn dyes_and_inventories() {
        assert_eq!(dye_color("red_dye"), Some(14));
        assert_eq!(dye_color("light_blue_dye"), Some(3));
        assert_eq!(
            (dye_color("ink_sac"), dye_color("bone_meal")),
            (Some(15), Some(0))
        );
        assert_eq!(dye_color("wheat"), None);
        assert!(FLOWERS.contains(&"cornflower"));
    }

    #[test]
    fn mount_fall_damage_follows_the_game() {
        assert_eq!(mount_fall_damage(7.0), 0.0);
        assert_eq!(mount_fall_damage(8.5), 1.0);
        assert_eq!(mount_fall_damage(20.0), 12.0);
    }

    /// Ce que mangent, aiment ou donnent les créatures existe dans le jeu (sinon le joueur ne
    /// pourrait jamais le leur tendre), et le troc des piglins aussi.
    #[test]
    fn every_creature_item_exists() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let mut missing = Vec::new();
        for s in Species::ALL {
            let names = s
                .tempt()
                .iter()
                .chain(s.breed_items())
                .chain(s.taming_items())
                .copied()
                .chain(s.grow_items().iter().map(|g| g.0))
                .chain(s.heal_items().iter().map(|h| h.0))
                .chain(s.bucket())
                .chain(s.stick());
            for name in names {
                if data.item(name).is_none() && !missing.contains(&name) {
                    missing.push(name);
                }
            }
        }
        for (_, name, lo, hi) in BARTER {
            assert!(lo <= hi && lo > 0);
            if data.item(name).is_none() {
                missing.push(name);
            }
        }
        for name in [
            "armadillo_scute",
            "torchflower_seeds",
            "pitcher_pod",
            "brush",
            "cookie",
        ] {
            if data.item(name).is_none() {
                missing.push(name);
            }
        }
        assert!(missing.is_empty(), "objets inconnus : {:?}", missing);
    }

    /// Toutes les créatures sont proposées par l'aide à la saisie de /summon.
    #[test]
    fn summon_offers_every_species() {
        let summon = crate::command::VanillaCommands::all()
            .iter()
            .find(|c| c.name == "summon")
            .unwrap();
        let list = summon
            .usage
            .split("entityType:")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        let names: Vec<&str> = list.split('|').collect();
        // (et toutes passent dans ce qui est envoyé au jeu, pas seulement dans le texte)
        let forms = crate::bedrock::command_overloads(summon.usage);
        let sent = match &forms[0][0].kind {
            crate::bedrock::ArgKind::Choice(words) => words.clone(),
            other => panic!("{:?}", other),
        };
        for s in Species::ALL {
            let id = s.id().trim_start_matches("minecraft:");
            assert!(names.contains(&id), "/summon ne propose pas {}", id);
            assert!(sent.iter().any(|w| w == id), "/summon n'envoie pas {}", id);
        }
    }

    /// L'œuf de tortue a bien les états que la ponte et l'éclosion lui donnent.
    #[test]
    fn turtle_eggs_have_their_states() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let egg = data
            .default_state("minecraft:turtle_egg")
            .expect("œuf de tortue");
        let four = data
            .with_props(
                egg,
                &[(
                    "turtle_egg_count",
                    crate::data::Prop::Str("four_egg".into()),
                )],
            )
            .expect("quatre œufs");
        let cracked = data
            .with_props(
                four,
                &[(
                    "cracked_state",
                    crate::data::Prop::Str("max_cracked".into()),
                )],
            )
            .expect("fêlé");
        assert_ne!(egg, four);
        assert_eq!(
            data.prop(cracked, "turtle_egg_count"),
            Some(crate::data::Prop::Str("four_egg".into()))
        );
        assert!(data.default_state("minecraft:snow_layer").is_some());
    }

    /// Les créatures ajoutées suivent leurs fiches du jeu : butin, expérience, nage, vol.
    #[test]
    fn newer_creatures_follow_the_game() {
        assert_eq!(Species::Wither.drops(), &[("minecraft:nether_star", 1, 1)]);
        assert_eq!(Species::Wither.xp(), Some((50, 50)));
        assert_eq!(Species::Guardian.xp(), Some((10, 10)));
        assert!(Species::ElderGuardian
            .rare_drops()
            .iter()
            .any(|d| d.0.contains("tide")));
        assert!(Species::Guardian.swims().is_some() && !Species::Guardian.ambient());
        assert!(Species::Nautilus.ambient() && Species::Nautilus.steerable());
        assert!(Species::Vex.flies().is_some() && Species::HappyGhast.flies().is_some());
        assert!(
            Species::Parched.undead()
                && Species::ZombieNautilus.undead()
                && Species::Wither.undead()
        );
        assert!(Species::Breeze.hostile().is_some() && Species::Shulker.hostile().is_some());
        assert!(
            Species::HappyGhast.breed_items().is_empty()
                && !Species::HappyGhast.grow_items().is_empty()
        );
        for s in Species::ALL {
            assert!(
                Species::ALL.iter().filter(|o| o.id() == s.id()).count() == 1,
                "{:?}",
                s
            );
        }
    }

    /// Réglages vanilla des créatures existantes : œufs, fuites, cibles, prix du héros.
    #[test]
    fn creatures_keep_vanilla_habits() {
        assert_eq!(
            Species::from_egg("minecraft:cow_spawn_egg"),
            Some(Species::Cow)
        );
        assert_eq!(Species::from_egg("evoker_spawn_egg"), Some(Species::Evoker));
        assert_eq!(
            Species::from_egg("villager_spawn_egg"),
            Some(Species::Villager)
        );
        assert_eq!(
            Species::from_egg("tropical_fish_spawn_egg"),
            Some(Species::TropicalFish)
        );
        assert_eq!(Species::from_egg("diamond"), None);
        assert!(Species::Creeper.avoids().0.contains(&Species::Cat));
        assert!(Species::Skeleton.avoids().0.contains(&Species::Wolf));
        assert!(Species::Villager.avoids().0.contains(&Species::Zombie));
        assert!(raids::mob_foes(Species::Zombie, false).contains(&Species::Villager));
        assert!(raids::mob_foes(Species::Skeleton, false).contains(&Species::IronGolem));
        assert!(raids::mob_foes(Species::Creeper, false).is_empty());
        // (héros du village : 30 % de moins au premier niveau, un objet au moins)
        assert_eq!(hero_price(10, 1), 7);
        assert_eq!(hero_price(1, 5), 1);
        assert_eq!(hero_price(32, 5), 15);
    }

    /// Comportements du jeu : qui est neutre, qui respire sous l'eau, qui se divise, qui se
    /// laisse monter d'emblée.
    #[test]
    fn creatures_behave_like_the_game() {
        assert!(
            Species::Cod.gills()
                && Species::Squid.gills()
                && !Species::Dolphin.gills()
                && !Species::Axolotl.gills()
        );
        assert_eq!(Species::Dolphin.air_supply(), 240);
        // (tailles des petits d'après les fiches du jeu : le dessin du jeu les compense)
        assert_eq!(Species::Turtle.scale(true), 0.16);
        // (« knockback_resistance » des fiches du jeu)
        assert_eq!(Species::Warden.knockback_resistance(), 1.0);
        assert_eq!(Species::IronGolem.knockback_resistance(), 1.0);
        assert_eq!(Species::Ravager.knockback_resistance(), 0.75);
        assert_eq!(Species::Zombie.knockback_resistance(), 0.0);
        assert_eq!(Species::Panda.scale(true), 0.4);
        assert_eq!(Species::Cow.scale(true), 0.5);
        assert!(Species::MagmaCube.cube() && Species::Slime.cube() && !Species::Frog.cube());
        assert!(
            Species::PolarBear.neutral()
                && Species::Bee.neutral()
                && Species::Dolphin.neutral()
                && !Species::Hoglin.neutral()
        );
        assert!(
            Species::Camel.born_tame()
                && Species::Camel.mount()
                && Species::Camel.steerable()
                && !Species::Horse.born_tame()
        );
        assert_eq!(Species::Strider.stick(), Some("warped_fungus_on_a_stick"));
        assert_eq!(Species::Pig.stick(), Some("carrot_on_a_stick"));
        assert!(
            Species::Fox.hunts().0.contains(&Species::Chicken)
                && Species::Frog.hunts().0.contains(&Species::MagmaCube)
        );
        assert!(Species::Parrot.pet() && Species::Parrot.taming_items().contains(&"wheat_seeds"));
        assert!(
            Species::ZombieHorse.undead() && Species::Bogged.burns() && Species::Bee.arthropod()
        );
        assert_eq!(Species::Hoglin.breed_items(), &["crimson_fungus"]);
        assert_eq!(Species::Strider.breed_items(), &["warped_fungus"]);
        assert!(
            Species::Tadpole.breed_items().is_empty()
                && Species::Tadpole
                    .grow_items()
                    .iter()
                    .any(|g| g.0 == "slime_ball")
        );
        assert!(
            Species::Bee.tempt().contains(&"poppy")
                && Species::Fox.tempt().contains(&"sweet_berries")
        );
        // (chaque espèce qui se reproduit a de quoi faire grandir ses petits)
        for s in Species::ALL {
            if !s.breed_items().is_empty() && !matches!(s, Species::Wolf) {
                assert!(!s.grow_items().is_empty(), "{:?}", s);
            }
        }
        assert!(Species::ALL
            .iter()
            .filter(|s| s.ambient())
            .all(|s| s.hostile().is_none() || s.neutral()));
        let mut rng = Rng::new(7);
        let colors: Vec<i32> = (0..5000).map(|_| axolotl_color(&mut rng)).collect();
        assert!(
            colors.iter().all(|c| (0..=4).contains(c))
                && colors.iter().filter(|c| **c == 4).count() < 20
        );
    }

    /// Tous les objets des offres existent dans les données du jeu (sinon l'offre est
    /// laissée de côté sans rien dire).
    #[test]
    fn every_traded_item_exists() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let mut missing = Vec::new();
        for job in 1..=13 {
            for seed in 0..200u64 {
                for o in job_offers(job, seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)) {
                    for name in [Some(o.buy_a.0), o.buy_b.map(|b| b.0), Some(o.sell.0)]
                        .into_iter()
                        .flatten()
                    {
                        if data.item(name).is_none() && !missing.contains(&name) {
                            missing.push(name);
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "objets inconnus : {:?}", missing);
    }

    #[test]
    fn mount_qualities_are_saved() {
        let r = MobRecord {
            species: Species::Horse,
            pos: (1.0, 64.0, 2.0),
            yaw: 0.0,
            health: 22.0,
            age: 0,
            color: 0,
            variant: 3,
            sheared: false,
            custom: String::new(),
            natural: false,
            max_health: 27.0,
            mark: 4,
            tamed: true,
            move_speed: 0.3125,
            jump: 0.75,
            strength: 0,
            saddled: true,
            temper: 15,
            knot: Some((4, 65, -7)),
            chested: true,
            horns: 1,
            items: vec![(0, "saddle".into(), 1), (5, "diamond".into(), 3)],
            // (une épée usée, enchantée et nommée rangée dans le coffre : rien ne se perd)
            kinds: vec![(
                6,
                "diamond_sword".into(),
                0,
                120,
                crate::item::Ench(0).with(9, 5).with(17, 3).0,
                "§bLame".into(),
                vec!["ligne 1".into()],
            )],
            owner: None,
            leader: Some("Alex".into()),
            fixed: true,
            hidden: true,
            view: 200.0,
            interact: "Ouvrir".into(),
            sitting: false,
            home: Some((10.5, 70.0, -3.5)),
            trade_xp: 75,
            trade_uses: vec![3, 0, 12],
            trade_restock: 7,
            station: Some((12, 70, -5)),
            nectar: true,
        };
        assert_eq!(MobRecord::from_json(&r.to_json()), Some(r.clone()));
        // Loup apprivoisé : son maître, assis, collier, vie d'un loup apprivoisé
        let wolf = MobRecord {
            species: Species::Wolf,
            health: 33.0,
            max_health: 40.0,
            color: 14,
            variant: 0,
            mark: 0,
            saddled: false,
            chested: false,
            knot: None,
            items: Vec::new(),
            owner: Some("Steve".into()),
            sitting: true,
            ..r
        };
        assert_eq!(MobRecord::from_json(&wolf.to_json()), Some(wolf));
        assert_eq!(Species::from_id("minecraft:wolf"), Some(Species::Wolf));
        // Échanges : chaque métier a ses offres à tous les niveaux, toujours les mêmes pour un
        // même villageois ; un novice en a deux, dont une qui achète contre une émeraude
        for job in 1..=13 {
            let offers = job_offers(job, 42);
            assert_eq!(offers, job_offers(job, 42));
            let novice: Vec<&Offer> = offers.iter().filter(|o| o.tier == 0).collect();
            assert_eq!(novice.len(), 2, "métier {}", job);
            assert!(
                novice[0].sell == ("emerald", 1)
                    && novice[1].buy_a.0 == "emerald"
                    && villager_title(job).is_some()
            );
            for tier in 0..5 {
                assert!(
                    offers.iter().any(|o| o.tier == tier),
                    "métier {} : rien au niveau {}",
                    job,
                    tier
                );
            }
            // Les offres sont rangées par niveau : en monter n'en déplace aucune
            assert!(offers.windows(2).all(|w| w[0].tier <= w[1].tier));
        }
        assert!(
            job_offers(0, 1).is_empty()
                && job_offers(14, 1).is_empty()
                && villager_title(14).is_none()
        );
        // Marchand ambulant : six offres différentes, toutes au premier niveau, les mêmes
        // pour un même marchand
        let wares = job_offers(TRADER_JOB, 7);
        assert_eq!(wares.len(), 6);
        assert_eq!(wares, job_offers(TRADER_JOB, 7));
        assert!(
            wares.iter().all(|o| o.tier == 0 && o.buy_a.0 == "emerald")
                && villager_title(TRADER_JOB).is_some()
        );
        assert!((0..6).all(|i| (i + 1..6).all(|j| wares[i] != wares[j])));
        assert_ne!(wares, job_offers(TRADER_JOB, 8));
        // Postes de travail : chaque métier a le sien, et un seul
        for job in 1..=13 {
            let blocks = [
                "composter",
                "barrel",
                "loom",
                "fletching_table",
                "lectern",
                "cartography_table",
                "brewing_stand",
                "blast_furnace",
                "grindstone",
                "smithing_table",
                "smoker",
                "cauldron",
                "stonecutter_block",
            ];
            assert_eq!(
                station_job(&format!("minecraft:{}", blocks[job as usize - 1])),
                Some(job)
            );
        }
        assert_eq!(station_job("minecraft:chest"), None);
        // Niveaux : 10, 70, 150 et 250 points d'expérience ; un achat de novice en rapporte 2
        assert_eq!(
            [
                trade_tier(0),
                trade_tier(9),
                trade_tier(10),
                trade_tier(69),
                trade_tier(150),
                trade_tier(9999)
            ],
            [0, 0, 1, 1, 3, 4]
        );
        assert_eq!(job_offers(1, 42)[0].xp(), 2);
        // Réassort : deux par jour, à 2000 et 8000
        assert_eq!(
            [
                restocks_before(0),
                restocks_before(2_000),
                restocks_before(7_999),
                restocks_before(8_000),
                restocks_before(24_000 + 2_500)
            ],
            [0, 1, 1, 2, 3]
        );
        // Le golem de fer : 100 points de vie, du fer et des coquelicots, ni élevage ni petit
        assert_eq!(
            Species::from_id("minecraft:iron_golem"),
            Some(Species::IronGolem)
        );
        assert_eq!(Species::IronGolem.health(), 100.0);
        assert!(
            Species::IronGolem.breed_items().is_empty()
                && Species::IronGolem
                    .drops()
                    .iter()
                    .any(|d| d.0 == "minecraft:iron_ingot")
        );
        assert_eq!(Species::from_id("minecraft:cat"), Some(Species::Cat));
        assert_eq!(
            Species::from_id("minecraft:villager"),
            Some(Species::Villager)
        );
        assert_eq!(
            Species::from_id("minecraft:villager_v2"),
            Some(Species::Villager)
        );
        assert!(
            Species::Cat.pet()
                && Species::Cat.taming_items().contains(&"salmon")
                && Species::Cat.breed_items().contains(&"cod")
        );
        assert!(
            Species::Wolf.breed_items().contains(&"cooked_beef")
                && Species::Wolf.tameable()
                && !Species::Wolf.mount()
        );
        // Ancien enregistrement (sans les nouveaux champs) : valeurs du jeu par défaut
        let old = crate::json::parse(r#"{"kind":"minecraft:cow","x":0,"y":0,"z":0}"#).unwrap();
        let cow = MobRecord::from_json(&old).unwrap();
        assert_eq!(
            (cow.max_health, cow.health, cow.tamed, cow.mark),
            (10.0, 10.0, false, 0)
        );
    }
}
