//! Créatures (animaux) : apparition d'une entité du jeu.
//!
//! Disposition de AddActor relevée auprès du serveur officiel 1.26.65 (paquet d'un marchand
//! ambulant, outil de capture) : attributs, 69 données d'entité, et quatre octets nuls à la
//! fin (propriétés entières, propriétés décimales, liens, puis un octet de plus).

use super::*;

pub const ID_ADD_ACTOR: u32 = 13;

/// Une donnée d'entité : (numéro, valeur).
pub enum Meta {
    Byte(u8),
    Short(i16),
    Int(i32),
    Float(f32),
    Text(String),
    Long(i64),
    Vec3(f32, f32, f32),
    /// Position d'un bloc
    Pos(i32, i32, i32),
    /// Document NBT vide (un « compound » sans nom ni contenu)
    EmptyNbt,
    /// Document NBT déjà écrit au format réseau
    Nbt(Vec<u8>),
}

/// Données d'entité d'une fusée : « Fireworks » de l'objet (ses explosions)
pub const META_FIREWORK_ITEM: u32 = 16;

/// Données d'entité d'un projectile (crachat de lama) : ses indicateurs (collisions, sans
/// gravité, comme le projectile du jeu), son tireur et sa petite boîte de collision.
pub fn projectile_metadata(owner: i64) -> Vec<(u32, Meta)> {
    vec![
        (0, Meta::Long(1 << 48)), // a des collisions ; pas de gravité ni d'IA
        (5, Meta::Long(owner)),   // tireur
        (38, Meta::Float(1.0)),
        (53, Meta::Float(0.25)),
        (54, Meta::Float(0.25)),
    ]
}

/// Déplace une entité sans glissement (drapeau « téléportation ») : un projectile
/// rapide est ainsi redessiné à chaque tick à sa position exacte.
pub fn move_actor_snap(id: i64, pos: (f32, f32, f32), yaw: f32) -> Vec<u8> {
    let mut p = super::move_actor_absolute(id, pos, 0.0, yaw, yaw, false);
    // L'octet des drapeaux suit l'identifiant (entier à taille variable)
    let flags = p
        .iter()
        .position(|b| b & 0x80 == 0)
        .map(|i| i + 1)
        .unwrap_or(1);
    p[flags] |= 0x02;
    p
}

/// Données d'un joueur : ses indicateurs propres (octet), et le lit où il dort.
pub const META_PLAYER_FLAGS: u32 = 26;
pub const META_BED_POSITION: u32 = 28;
/// Indicateur « dort » d'un joueur
pub const PLAYER_FLAG_SLEEP: u8 = 2;

/// Écrit des données d'entité.
pub fn write_metadata(w: &mut W, entries: &[(u32, Meta)]) {
    w.varu32(entries.len() as u32);
    for (key, value) in entries {
        w.varu32(*key);
        let t: u8 = match value {
            Meta::Byte(_) => 0,
            Meta::Short(_) => 1,
            Meta::Int(_) => 2,
            Meta::Float(_) => 3,
            Meta::Text(_) => 4,
            Meta::Long(_) => 7,
            Meta::Vec3(..) => 8,
            Meta::Pos(..) => 6,
            Meta::EmptyNbt | Meta::Nbt(_) => 5,
        };
        // La variante répète le type (comme dans les paquets relevés)
        w.varu32(t as u32);
        w.u8(t);
        match value {
            Meta::Byte(v) => w.u8(*v),
            Meta::Short(v) => w.i16(*v),
            Meta::Int(v) => w.vari32(*v),
            Meta::Float(v) => w.f32(*v),
            Meta::Text(v) => w.string(v),
            Meta::Long(v) => w.vari64(*v),
            Meta::Vec3(x, y, z) => {
                w.f32(*x);
                w.f32(*y);
                w.f32(*z);
            }
            Meta::Pos(x, y, z) => {
                w.vari32(*x);
                w.vari32(*y);
                w.vari32(*z);
            }
            Meta::EmptyNbt => w.0.extend_from_slice(&[0x0a, 0x00, 0x00]),
            Meta::Nbt(doc) => w.0.extend_from_slice(doc),
        }
    }
}

/// Indicateurs d'une créature, ceux du serveur officiel : peut grimper (19), 22, 34,
/// respire (35), a des collisions (48), subit la gravité (49).
pub const MOB_FLAGS: i64 = (1 << 19) | (1 << 22) | (1 << 34) | (1 << 35) | (1 << 48) | (1 << 49);

/// Données d'entité d'une créature : celles relevées auprès du serveur officiel, avec la
/// boîte de collision, la variante, la couleur et les indicateurs de cette créature.
#[allow(clippy::excessive_precision)]
pub fn mob_metadata(
    width: f32,
    height: f32,
    variant: i32,
    color: u8,
    flags: i64,
) -> Vec<(u32, Meta)> {
    let mut list = vec![
        (0, Meta::Long(844476474458112)),
        (1, Meta::Int(1)),
        (2, Meta::Int(0)),
        (3, Meta::Byte(0)),
        (4, Meta::Text("".into())),
        (5, Meta::Long(-1)),
        (6, Meta::Long(0)),
        (7, Meta::Short(300)),
        (10, Meta::Byte(0)),
        (22, Meta::Byte(0)),
        (37, Meta::Long(-1)),
        (38, Meta::Float(1.0)),
        (39, Meta::Byte(0)),
        (42, Meta::Short(300)),
        (43, Meta::Int(0)),
        (44, Meta::Byte(0)),
        (45, Meta::Int(0)),
        (46, Meta::Int(0)),
        (53, Meta::Float(0.6000000238418579)),
        (54, Meta::Float(1.899999976158142)),
        (55, Meta::Int(-1)),
        (56, Meta::Vec3(0.0, 0.0, 0.0)),
        (57, Meta::Byte(0)),
        (58, Meta::Float(0.0)),
        (59, Meta::Byte(0)),
        (60, Meta::Float(0.0)),
        (68, Meta::Long(0)),
        (70, Meta::Byte(0)),
        (71, Meta::Text("".into())),
        (72, Meta::Text("".into())),
        (73, Meta::Byte(1)),
        (74, Meta::Byte(0)),
        (75, Meta::Int(0)),
        (76, Meta::Int(0)),
        (77, Meta::Int(0)),
        (78, Meta::Int(-1)),
        (81, Meta::Byte(0)),
        (82, Meta::Byte(0)),
        (91, Meta::Int(0)),
        (92, Meta::Long(-9_223_372_036_821_221_376)),
        (101, Meta::Int(0)),
        (102, Meta::Int(0)),
        (103, Meta::Int(0)),
        (104, Meta::Int(0)),
        (106, Meta::Int(3)),
        (107, Meta::Byte(1)),
        (108, Meta::Float(8.0)),
        (109, Meta::Float(16.0)),
        (110, Meta::Text("ambient".into())),
        (111, Meta::Float(1.0)),
        (114, Meta::Int(0)),
        (115, Meta::Int(0)),
        (116, Meta::Int(0)),
        (117, Meta::Int(0)),
        (118, Meta::EmptyNbt),
        (119, Meta::Byte(0)),
        (120, Meta::Float(0.0)),
        (124, Meta::Float(1.0)),
        (125, Meta::Int(20)),
        (126, Meta::Int(615)),
        (131, Meta::Long(0)),
        (132, Meta::Text("".into())),
        (134, Meta::Float(0.0)),
        (135, Meta::Float(0.0)),
        (136, Meta::Int(-1)),
        (137, Meta::Int(-1)),
        (138, Meta::Int(-1)),
        (139, Meta::Long(0)),
        (140, Meta::Float(64.0)),
    ];
    for (key, value) in list.iter_mut() {
        match *key {
            0 => *value = Meta::Long(flags),
            2 => *value = Meta::Int(variant),
            3 => *value = Meta::Byte(color),
            53 => *value = Meta::Float(width),
            54 => *value = Meta::Float(height),
            _ => {}
        }
    }
    list
}

/// Flottaison d'un bateau, telle que le serveur officiel l'annonce : c'est elle qui le fait
/// tenir sur l'eau dans le jeu de celui qui rame.
const BOAT_BUOYANCY: &str = "{\"apply_gravity\":true,\"base_buoyancy\":1.0,\"big_wave_probability\":0.02999999932944775,\"big_wave_speed\":10.0,\"can_auto_step_from_liquid\":false,\"drag_down_on_buoyancy_removed\":0.0,\"liquid_blocks\":[\"minecraft:water\",\"minecraft:flowing_water\"],\"movement_type\":\"waves\"}\n";

/// Données d'entité d'un bateau, relevées auprès du serveur officiel (protocole 2225) : il
/// se heurte aux blocs (48), tombe (49), porte des passagers (37) et flotte (119, 121).
/// Seule la variante (le bois) change d'un bateau à l'autre.
#[allow(clippy::excessive_precision)]
pub fn boat_metadata(wood: i32) -> Vec<(u32, Meta)> {
    vec![
        (0, Meta::Long((1 << 37) | (1 << 48) | (1 << 49))),
        (1, Meta::Int(40)),
        (2, Meta::Int(wood)),
        (3, Meta::Byte(0)),
        (4, Meta::Text("".into())),
        (5, Meta::Long(-1)),
        (7, Meta::Short(300)),
        (11, Meta::Int(0)),
        (12, Meta::Int(1)),
        (13, Meta::Float(0.0)),
        (14, Meta::Float(0.0)),
        (22, Meta::Byte(0)),
        (37, Meta::Long(0)),
        (38, Meta::Float(1.0)),
        (39, Meta::Byte(0)),
        (42, Meta::Short(300)),
        (43, Meta::Int(0)),
        (44, Meta::Byte(0)),
        (45, Meta::Int(0)),
        (46, Meta::Int(0)),
        (53, Meta::Float(1.399999976158142)),
        (54, Meta::Float(0.45500001311302185)),
        (55, Meta::Int(-1)),
        (56, Meta::Vec3(0.0, 0.0, 0.0)),
        (57, Meta::Byte(0)),
        (58, Meta::Float(0.0)),
        (59, Meta::Byte(0)),
        (60, Meta::Float(0.0)),
        (70, Meta::Byte(0)),
        (71, Meta::Text("".into())),
        (72, Meta::Text("".into())),
        (73, Meta::Byte(1)),
        (74, Meta::Byte(0)),
        (75, Meta::Int(0)),
        (76, Meta::Int(0)),
        (77, Meta::Int(0)),
        (78, Meta::Int(-1)),
        (81, Meta::Byte(255)),
        (82, Meta::Byte(0)),
        (92, Meta::Long(1 << 57)),
        (101, Meta::Int(0)),
        (102, Meta::Int(0)),
        (103, Meta::Int(0)),
        (104, Meta::Int(0)),
        (106, Meta::Int(3)),
        (107, Meta::Byte(1)),
        (108, Meta::Float(8.0)),
        (109, Meta::Float(16.0)),
        (110, Meta::Text("ambient".into())),
        (111, Meta::Float(1.0)),
        (114, Meta::Int(0)),
        (115, Meta::Int(0)),
        (116, Meta::Int(0)),
        (117, Meta::Int(0)),
        (118, Meta::EmptyNbt),
        (119, Meta::Byte(1)),
        (120, Meta::Float(0.0)),
        (121, Meta::Text(BOAT_BUOYANCY.into())),
        (124, Meta::Float(1.0)),
        (125, Meta::Int(20)),
        (126, Meta::Int(615)),
        (132, Meta::Text("".into())),
        (134, Meta::Float(0.0)),
        (135, Meta::Float(0.0)),
        (136, Meta::Int(-1)),
        (137, Meta::Int(-1)),
        (138, Meta::Int(-1)),
        (139, Meta::Long(0)),
        (140, Meta::Float(64.0)),
    ]
}

/// Indicateurs (numéros du jeu) : bébé, amoureux, tondu.
pub const FLAG_BABY: i64 = 1 << 11;
/// Nom affiché quand on vise l'entité (14), ou toujours, même de loin (15). Le jeu lit ces
/// indicateurs : la donnée 81 seule ne suffit pas à montrer le nom sans viser.
pub const FLAG_CAN_SHOW_NAME: i64 = 1 << 14;
pub const FLAG_ALWAYS_SHOW_NAME: i64 = 1 << 15;
pub const FLAG_IN_LOVE: i64 = 1 << 7;
pub const FLAG_SHEARED: i64 = 1 << 31;
/// Montures : sellée, apprivoisée, dirigée au clavier par son cavalier, saut chargé
pub const FLAG_SADDLED: i64 = 1 << 8;
pub const FLAG_TAMED: i64 = 1 << 28;
/// Loup : assis, en colère
pub const FLAG_SITTING: i64 = 1 << 24;
pub const FLAG_ANGRY: i64 = 1 << 25;
/// Donnée d'entité : le maître d'un animal apprivoisé (identifiant unique, -1 personne)
pub const META_OWNER: u32 = 5;
/// Porte un coffre (âne, mule, lama)
pub const FLAG_CHESTED: i64 = 1 << 36;
/// Tenue en laisse
pub const FLAG_LEASHED: i64 = 1 << 30;
/// Donnée d'entité : qui tient la laisse (identifiant unique, -1 personne)
pub const META_LEAD_HOLDER: u32 = 37;
/// Cabrée (monture qui refuse son cavalier)
pub const FLAG_REARING: i64 = 1 << 39;
pub const FLAG_WASD_CONTROLLED: i64 = 1 << 44;
pub const FLAG_CAN_POWER_JUMP: i64 = 1 << 45;
/// Cavalier (le joueur assis sur une monture)
pub const FLAG_RIDING: i64 = 1 << 2;
/// Immobile (« no AI ») : le jeu ne la fait pas bouger de lui-même
pub const FLAG_NO_AI: i64 = 1 << 16;
/// Invisible (le jeu ne dessine pas la créature ; son cavalier reste visible)
pub const FLAG_INVISIBLE: i64 = 1 << 5;
/// Subit la gravité (le jeu la fait tomber de son côté)
pub const FLAG_GRAVITY: i64 = 1 << 49;
/// Donnée 100 : texte du bouton d'interaction (mobile, manette) ; le jeu envoie alors un
/// clic droit sur l'entité
pub const META_INTERACTIVE_TAG: u32 = 100;
/// Données d'entité du cavalier : position du siège sur la monture
pub const META_SEAT_POSITION: u32 = 56;
/// Ouverture de la coquille du shulker (0 fermé à 100 grand ouvert)
pub const META_PEEK: u32 = 64;

/// Événements d'entité propres aux animaux (ActorEvent)
pub const EVENT_EAT_GRASS: u8 = 10;
pub const EVENT_LOVE_PARTICLES: u8 = 21;
/// Dressage d'une monture : raté (fumée, elle se cabre), réussi (cœurs)
pub const EVENT_TAME_FAIL: u8 = 6;
pub const EVENT_TAME_SUCCESS: u8 = 7;

/// UpdateAttributes d'une monture : sa vitesse et la force de son saut. Le jeu du cavalier
/// les prend ici pour la faire avancer (sans eux, il garde la vitesse la plus basse).
pub fn mount_attributes(runtime_id: i64, movement: f32, jump: f32) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id as u64);
    // (nom, minimum, maximum, valeur)
    let list = [
        ("minecraft:movement", 0.0, f32::MAX, movement),
        ("minecraft:horse.jump_strength", 0.0, 2.0, jump),
    ];
    w.varu32(list.len() as u32);
    for (name, min, max, value) in list {
        w.f32(min);
        w.f32(max);
        w.f32(value);
        w.f32(min); // minimum par défaut
        w.f32(max); // maximum par défaut
        w.f32(value); // valeur par défaut
        w.string(name);
        w.varu32(0); // aucun modificateur
    }
    w.varu64(0); // tick
    w.0
}
/// UpdateAttributes d'une créature : sa vie (la queue du loup apprivoisé la montre).
pub fn health_attribute(runtime_id: i64, health: f32, max: f32) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id as u64);
    w.varu32(1);
    w.f32(0.0);
    w.f32(max);
    w.f32(health.clamp(0.0, max));
    w.f32(0.0);
    w.f32(max);
    w.f32(max);
    w.string("minecraft:health");
    w.varu32(0);
    w.varu64(0);
    w.0
}
/// SetActorLink : un cavalier monte (1) ou descend (0) d'une monture.
pub const ID_SET_ACTOR_LINK: u32 = 41;
pub const LINK_REMOVE: u8 = 0;
pub const LINK_RIDER: u8 = 1;

/// Un lien monture → cavalier, tel qu'il s'écrit dans SetActorLink et AddActor : monture,
/// cavalier, type, immédiat, à l'initiative du cavalier, vitesse de rotation de la monture.
fn write_link(w: &mut W, ridden: i64, rider: i64, kind: u8, immediate: bool) {
    w.vari64(ridden);
    w.vari64(rider);
    w.u8(kind);
    w.bool(immediate);
    w.bool(true);
    w.f32(0.0);
}

pub fn set_actor_link(ridden: i64, rider: i64, kind: u8, immediate: bool) -> Vec<u8> {
    let mut w = W::default();
    write_link(&mut w, ridden, rider, kind, immediate);
    w.0
}

/// MoveActorAbsolute envoyé par le jeu pour la monture qu'il dirige : (identifiant,
/// position, tangage, lacet). Refuse les valeurs aberrantes.
pub fn read_move_actor(body: &[u8]) -> Option<(u64, (f32, f32, f32), f32, f32)> {
    let mut pos = 0;
    let id = read_varu64(body, &mut pos)?;
    pos += 1; // drapeaux (au sol, téléportation)
    let f = |at: usize| {
        body.get(at..at + 4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (x, y, z) = (f(pos)?, f(pos + 4)?, f(pos + 8)?);
    let angle = |at: usize| body.get(at).map(|b| *b as f32 * 360.0 / 256.0);
    let (pitch, yaw) = (angle(pos + 12)?, angle(pos + 13)?);
    let sane = x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && x.abs() < 3.0e7
        && z.abs() < 3.0e7
        && y.abs() < 1.0e5;
    sane.then_some((id, (x, y, z), pitch, yaw))
}

/// SetActorData : données d'entité changées (bébé devenu adulte, mouton tondu…).
pub fn set_actor_data(id: i64, entries: &[(u32, Meta)]) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(id as u64);
    write_metadata(&mut w, entries);
    w.varu32(0); // propriétés entières
    w.varu32(0); // propriétés décimales
    w.varu64(0); // tick
    w.0
}

/// SetActorData réduit à une propriété entière (l'état du tatou qui s'enroule). Même liste
/// de propriétés que dans AddActor ; la valeur est un entier variable signé, d'après la
/// documentation du protocole (non relevé auprès du serveur officiel pour une valeur non nulle).
pub fn set_actor_property(id: i64, index: u32, value: i32) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(id as u64);
    write_metadata(&mut w, &[]);
    w.varu32(1);
    w.varu32(index);
    w.vari32(value);
    w.varu32(0); // propriétés décimales
    w.varu64(0); // tick
    w.0
}

/// MobEffect : un effet (poison, lenteur…) commence, change ou cesse chez une entité. Le jeu
/// affiche alors l'icône, les cœurs colorés et le décompte. Disposition (acceptée par le
/// jeu 1.26.65) : entité, opération, effet, niveau, particules, durée en ticks, tick, ambiant.
pub const ID_MOB_EFFECT: u32 = 28;
pub const EFFECT_ADD: u8 = 1;
pub const EFFECT_REMOVE: u8 = 3;
pub fn mob_effect(
    runtime_id: i64,
    operation: u8,
    effect: i32,
    amplifier: i32,
    duration: i32,
    particles: bool,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id as u64);
    w.u8(operation);
    w.vari32(effect);
    w.vari32(amplifier);
    w.bool(particles);
    w.vari32(duration);
    w.varu64(0); // tick
    w.bool(false); // ambiant
    w.0
}

pub const ID_LEVEL_SOUND_EVENT: u32 = 123;
/// LevelEvent : un effet du monde à une position (ici le bruit d'une porte).
pub const ID_LEVEL_EVENT: u32 = 25;
/// Bruit d'une porte, d'une trappe ou d'un portillon qu'on ouvre ou ferme
pub const LEVEL_EVENT_SOUND_DOOR: i32 = 1003;
pub fn level_event(event: i32, pos: (f32, f32, f32), data: i32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(event);
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.vari32(data);
    w.0
}
/// BlockActorData : les données d'un bloc changent (ici une cloche qui se met à sonner).
pub const ID_BLOCK_ACTOR_DATA: u32 = 56;

/// ItemFrameDropItem : le joueur frappe un cadre pour en retirer l'objet.
pub const ID_ITEM_FRAME_DROP_ITEM: u32 = 71;
/// Position du cadre frappé.
pub fn read_item_frame_drop(body: &[u8]) -> Option<(i32, i32, i32)> {
    let mut at = 0;
    let x = super::codec::read_vari32(body, &mut at)?;
    let y = super::codec::read_varu32(body, &mut at)? as i32;
    let z = super::codec::read_vari32(body, &mut at)?;
    Some((x, y, z))
}

/// BlockEvent : un bloc s'anime chez le joueur. Pour un coffre : sorte 1, donnée 1 (le
/// couvercle s'ouvre) ou 0 (il se referme).
pub const ID_BLOCK_EVENT: u32 = 26;
pub fn block_event(pos: (i32, i32, i32), kind: i32, data: i32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(pos.0);
    w.vari32(pos.1);
    w.vari32(pos.2);
    w.vari32(kind);
    w.vari32(data);
    w.0
}
pub fn block_actor_data(pos: (i32, i32, i32), tag: &crate::nbt::Tag) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(pos.0);
    w.vari32(pos.1);
    w.vari32(pos.2);
    w.0.extend_from_slice(&crate::nbt::write_network(tag));
    w.0
}
/// Villageois : il marchande (écran d'échange ouvert), il accepte (échange conclu)
pub const SOUND_HAGGLE: &str = "haggle";
pub const SOUND_HAGGLE_YES: &str = "haggle.yes";
/// Coup de cloche
pub const SOUND_BELL: &str = "block.bell.hit";
/// Rot de fin de repas
pub const SOUND_BURP: &str = "burp";
/// Le joueur mâche (bruit et miettes) ; la donnée désigne l'aliment
pub const EVENT_EATING: u8 = 57;
/// Le golem de fer lève les bras pour frapper
pub const EVENT_ARM_SWING: u8 = 4;
/// Sons d'une créature (LevelSoundEvent) : depuis la 1.26, le son est désigné par son nom
pub const SOUND_AMBIENT: &str = "ambient";
pub const SOUND_EAT: &str = "eat";
/// Sons que le serveur officiel envoie lui-même (le jeu ne les joue pas seul) : selle posée,
/// tonte, traite, monture qui refuse son cavalier, saut et atterrissage d'une monture
pub const SOUND_SADDLE: &str = "saddle";
pub const SOUND_SHEAR: &str = "shear";
pub const SOUND_MILK: &str = "milk";
pub const SOUND_MAD: &str = "mad";
pub const SOUND_JUMP: &str = "jump";
pub const SOUND_LAND: &str = "land";
/// Œuf pondu, laisse attachée ou rompue
pub const SOUND_PLOP: &str = "plop";
/// Armure, tapis ou coffre posé sur une monture
pub const SOUND_ARMOR: &str = "armor";
/// Crachat du lama
pub const SOUND_SPIT: &str = "spit";
pub const SOUND_LEASH_PLACE: &str = "leashknot.place";
pub const SOUND_LEASH_BREAK: &str = "leashknot.break";

/// LevelSoundEvent : un son joué à une position, avec la créature qui l'émet (son cri).
/// Disposition relevée auprès du serveur officiel 1.26.65 : nom du son, position, données
/// en plus, entité, petit, volume relatif, identifiant unique, puis un octet nul.
pub fn level_sound(
    sound: &str,
    pos: (f32, f32, f32),
    entity: &str,
    baby: bool,
    unique_id: i64,
) -> Vec<u8> {
    level_sound_with(sound, pos, -1, entity, baby, unique_id)
}

/// Bloc posé : la donnée en plus désigne le bloc, pour le bruit de sa matière
pub const SOUND_PLACE: &str = "place";
/// Outil qui casse
pub const SOUND_BREAK: &str = "break";
/// Niveau d'expérience gagné
pub const SOUND_LEVELUP: &str = "levelup";
/// LevelEvent : miettes et bruit d'un bloc cassé (donnée : l'état du bloc)
pub const LEVEL_EVENT_DESTROY: i32 = 2001;
/// Éclats du bloc qu'on frappe (donnée : l'état du bloc, la face dans l'octet du haut)
pub const LEVEL_EVENT_PUNCH: i32 = 2014;
/// Début et fin des fissures d'un bloc qu'on mine (donnée du début : 65535 / durée en ticks)
pub const LEVEL_EVENT_START_BREAK: i32 = 3600;
pub const LEVEL_EVENT_STOP_BREAK: i32 = 3601;
/// Éclaboussures colorées d'une potion qui se brise (la couleur est donnée avec)
pub const LEVEL_EVENT_PARTICLE_SPLASH: i32 = 2002;
/// Particule « ancienne » : 0x4000 | numéro de particule (ParticleIds de pmmp/BedrockProtocol,
/// LevelEventParticleLegacyEvent de gophertunnel). Boule de neige qui se brise (« poof »).
pub const LEVEL_EVENT_PARTICLE_SNOWBALL_POOF: i32 = 0x4000 | 15;
/// Débris d'un objet qui se brise (œuf) ; donnée = identifiant de l'objet << 16 | méta.
pub const LEVEL_EVENT_PARTICLE_ITEM_BREAK: i32 = 0x4000 | 14;
/// Nuage violet d'une téléportation (perle de l'Ender, enderman, fruit de chorus).
pub const LEVEL_EVENT_PARTICLE_TELEPORT: i32 = 2013;
/// Nuage d'une explosion (particule « huge_explode_seed » ; numéro non vérifié en jeu)
pub const LEVEL_EVENT_PARTICLE_EXPLOSION: i32 = 0x4000 | 17;
/// Sifflement d'une mèche de TNT qui s'allume
pub const LEVEL_EVENT_SOUND_FUSE: i32 = 1005;
/// La fumée d'une créature qui sort d'un générateur de monstres (ParticlesMobBlockSpawn)
pub const LEVEL_EVENT_PARTICLE_MOB_SPAWN: i32 = 2004;
/// Les étincelles vertes de la poudre d'os
pub const LEVEL_EVENT_PARTICLE_BONE_MEAL: i32 = 2005;
/// Bruit de la boule de feu du ghast
pub const LEVEL_EVENT_SOUND_GHAST_FIREBALL: i32 = 1008;
/// Tintement d'une orbe d'expérience ramassée
pub const LEVEL_EVENT_SOUND_ORB: i32 = 1051;
/// Le bruit d'une enclume qui vient de servir.
pub const LEVEL_EVENT_SOUND_ANVIL_USED: i32 = 1021;
/// Le spectre du grand gardien devant les yeux du joueur maudit (son cri compris)
pub const LEVEL_EVENT_GUARDIAN_CURSE: i32 = 2006;
/// Le bruit d'une enclume qui casse.
pub const LEVEL_EVENT_SOUND_ANVIL_BROKEN: i32 = 1020;
/// Valeur d'une orbe d'expérience (donnée d'entité, entier)
pub const META_EXPERIENCE: u32 = 15;

/// LevelSoundEvent avec sa donnée en plus (un état de bloc pour « place », par exemple).
pub fn level_sound_with(
    sound: &str,
    pos: (f32, f32, f32),
    data: i32,
    entity: &str,
    baby: bool,
    unique_id: i64,
) -> Vec<u8> {
    let mut w = W::default();
    w.string(sound);
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.vari32(data);
    w.string(entity);
    w.bool(baby);
    w.bool(false); // volume relatif
    w.0.extend_from_slice(&unique_id.to_le_bytes());
    w.u8(0);
    w.0
}

/// SpawnParticleEffect : la particule `name` (« minecraft:sonic_explosion ») à cet endroit,
/// dans cette dimension, attachée à aucune entité, sans variables Molang. Disposition d'après
/// les serveurs existants (gophertunnel), pas relevée auprès du serveur officiel.
pub fn spawn_particle_effect(dimension: u8, pos: (f32, f32, f32), name: &str) -> Vec<u8> {
    spawn_particle_effect_with(dimension, -1, pos, name, None)
}

/// SpawnParticleEffect complet : l'entité qu'elle suit (-1 : aucune) et ses variables Molang
/// (JSON : `[{"name":"variable.size","value":{"type":"float","value":0.5}}]`, couleurs et
/// vecteurs en « member_array » de .r .g .b .a ou .x .y .z, comme Geyser les écrit).
/// Disposition de SpawnParticleEffectPacket dans pmmp/BedrockProtocol.
pub fn spawn_particle_effect_with(
    dimension: u8,
    actor: i64,
    pos: (f32, f32, f32),
    name: &str,
    molang: Option<&str>,
) -> Vec<u8> {
    let mut w = W::default();
    w.u8(dimension);
    w.vari64(actor);
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.string(name);
    w.bool(molang.is_some());
    if let Some(json) = molang {
        w.string(json);
    }
    w.0
}

pub const ID_SYNC_ACTOR_PROPERTY: u32 = 165;

/// SyncActorProperty : annonce au jeu, à l'entrée, la propriété « état » du tatou (déroulé,
/// enroulé…). Disposition relevée auprès du serveur officiel 1.26.65 (étiquettes NBT du réseau).
pub fn actor_property_armadillo() -> Vec<u8> {
    actor_property_enums(
        "minecraft:armadillo",
        &[(
            "minecraft:armadillo_state",
            &[
                "unrolled",
                "rolled_up",
                "rolled_up_peeking",
                "rolled_up_relaxing",
                "rolled_up_unrolling",
            ],
        )],
    )
}

/// Les autres entités dont l'état passe par des propriétés énumérées, dans l'ordre de leurs
/// numéros (ceux que donnent `add_actor_with` et `set_actor_property`) : le grinceur (son état),
/// le golem de cuivre (son oxydation, ce qu'il fait au coffre). Valeurs des fiches du jeu.
pub fn actor_properties_more() -> Vec<Vec<u8>> {
    vec![
        actor_property_enums(
            "minecraft:creaking",
            &[(
                "minecraft:creaking_state",
                &[
                    "neutral",
                    "hostile_observed",
                    "hostile_unobserved",
                    "twitching",
                    "crumbling",
                ],
            )],
        ),
        actor_property_enums(
            "minecraft:copper_golem",
            &[
                (
                    "minecraft:oxidation_level",
                    &["unoxidized", "exposed", "weathered", "oxidized"],
                ),
                (
                    "minecraft:chest_interaction",
                    &["none", "take", "take_fail", "put", "put_fail"],
                ),
            ],
        ),
    ]
}

/// Type d'une propriété d'entité annoncée au jeu par SyncActorProperty.
#[derive(Clone, Copy, Debug)]
pub enum PropKind {
    /// Une énumération : ses valeurs, dans l'ordre (la valeur envoyée est le rang).
    Enum(&'static [&'static str]),
    /// Un booléen (0 ou 1).
    Bool,
    /// Un entier borné (minimum, maximum).
    Int(i32, i32),
}

/// Propriétés d'entités du jeu que le client lit dans ses fiches (textures, sons…), hors
/// tatou, grinceur et golem de cuivre (voir plus haut) : (entité, [(propriété, type, valeur
/// par défaut)]). Valeurs des fiches du jeu (`client_sync`). Sans cette annonce, le jeu
/// écrit « query.property called on an actor without a property component » et se trompe
/// de texture ou de son (cochon, vache, poule…).
pub const VANILLA_PROPERTIES: &[(&str, &[(&str, PropKind, i32)])] = {
    const CLIMATE: PropKind = PropKind::Enum(&["temperate", "warm", "cold"]);
    &[
        (
            "minecraft:pig",
            &[
                ("minecraft:climate_variant", CLIMATE, 0),
                (
                    "minecraft:sound_variant",
                    PropKind::Enum(&["default", "big", "mini"]),
                    0,
                ),
            ],
        ),
        (
            "minecraft:cow",
            &[
                ("minecraft:climate_variant", CLIMATE, 0),
                (
                    "minecraft:sound_variant",
                    PropKind::Enum(&["default", "moody"]),
                    0,
                ),
            ],
        ),
        (
            "minecraft:chicken",
            &[
                ("minecraft:climate_variant", CLIMATE, 0),
                (
                    "minecraft:sound_variant",
                    PropKind::Enum(&["default", "picky"]),
                    0,
                ),
            ],
        ),
        (
            "minecraft:cat",
            &[(
                "minecraft:sound_variant",
                PropKind::Enum(&["default", "royal"]),
                0,
            )],
        ),
        (
            "minecraft:wolf",
            &[(
                "minecraft:sound_variant",
                PropKind::Enum(&["default", "big", "cute", "grumpy", "mad", "puglin", "sad"]),
                0,
            )],
        ),
        (
            "minecraft:bee",
            &[("minecraft:has_nectar", PropKind::Bool, 0)],
        ),
        (
            "minecraft:happy_ghast",
            &[("minecraft:can_move", PropKind::Bool, 1)],
        ),
        (
            "minecraft:zombie_nautilus",
            &[(
                "minecraft:variant",
                PropKind::Enum(&["default", "coral"]),
                0,
            )],
        ),
        (
            "minecraft:sulfur_cube",
            &[(
                "minecraft:sulfur_cube_archetype",
                PropKind::Enum(&[
                    "none",
                    "bouncy",
                    "regular",
                    "slow_bouncy",
                    "slow_flat",
                    "fast_flat",
                    "light",
                    "fast_sliding",
                    "slow_sliding",
                    "sticky",
                    "high_resistance",
                    "explosive",
                    "hot",
                    "cold",
                ]),
                0,
            )],
        ),
    ]
};

/// Les SyncActorProperty de `VANILLA_PROPERTIES`.
pub fn vanilla_actor_properties() -> Vec<Vec<u8>> {
    VANILLA_PROPERTIES
        .iter()
        .map(|(entity, props)| {
            let list: Vec<(&str, PropKind)> = props.iter().map(|(n, k, _)| (*n, *k)).collect();
            actor_property_list(entity, &list)
        })
        .collect()
}

/// Valeurs par défaut des propriétés de cette entité du jeu, à joindre à son AddActor
/// (numéro, valeur), dans l'ordre de `VANILLA_PROPERTIES`. Vide pour une autre entité.
pub fn vanilla_property_defaults(entity: &str) -> Vec<(u32, i32)> {
    VANILLA_PROPERTIES
        .iter()
        .find(|(e, _)| *e == entity)
        .map(|(_, props)| {
            props
                .iter()
                .enumerate()
                .map(|(i, (_, _, v))| (i as u32, *v))
                .collect()
        })
        .unwrap_or_default()
}

/// SyncActorProperty pour une entité dont les propriétés sont des énumérations (même
/// disposition que celle du tatou, relevée auprès du serveur officiel).
pub fn actor_property_enums(entity: &str, properties: &[(&str, &[&str])]) -> Vec<u8> {
    let mut w = W::default();
    let named = |w: &mut W, tag: u8, name: &str| {
        w.u8(tag);
        w.string(name);
    };
    named(&mut w, 10, "");
    named(&mut w, 9, "properties");
    w.u8(10);
    w.vari32(properties.len() as i32);
    for (name, states) in properties {
        named(&mut w, 9, "enum");
        w.u8(8);
        w.vari32(states.len() as i32);
        for state in states.iter() {
            w.string(state);
        }
        named(&mut w, 8, "name");
        w.string(name);
        named(&mut w, 3, "type");
        w.vari32(3); // une énumération
        w.u8(0);
    }
    named(&mut w, 8, "type");
    w.string(entity);
    w.u8(0);
    w.0
}

/// SyncActorProperty pour des propriétés de tous types (énumération, booléen, entier).
/// Même disposition que `actor_property_enums` et `actor_property_ints` ; un booléen porte
/// « name » et « type » 2.
pub fn actor_property_list(entity: &str, properties: &[(&str, PropKind)]) -> Vec<u8> {
    let mut w = W::default();
    let named = |w: &mut W, tag: u8, name: &str| {
        w.u8(tag);
        w.string(name);
    };
    named(&mut w, 10, "");
    named(&mut w, 9, "properties");
    w.u8(10);
    w.vari32(properties.len() as i32);
    for (name, kind) in properties {
        let ty = match kind {
            PropKind::Enum(states) => {
                named(&mut w, 9, "enum");
                w.u8(8);
                w.vari32(states.len() as i32);
                for state in states.iter() {
                    w.string(state);
                }
                3
            }
            PropKind::Bool => 2,
            PropKind::Int(min, max) => {
                named(&mut w, 3, "max");
                w.vari32(*max);
                named(&mut w, 3, "min");
                w.vari32(*min);
                0
            }
        };
        named(&mut w, 8, "name");
        w.string(name);
        named(&mut w, 3, "type");
        w.vari32(ty);
        w.u8(0);
    }
    named(&mut w, 8, "type");
    w.string(entity);
    w.u8(0);
    w.0
}

/// SyncActorProperty pour des propriétés entières bornées (celles que les plugins déclarent
/// pour les joueurs). Même enveloppe que `actor_property_enums` ; chaque propriété porte
/// « name », « type » 0 (entier), « min » et « max » (comme les écrit GeyserMC).
pub fn actor_property_ints(entity: &str, properties: &[(&str, i32, i32)]) -> Vec<u8> {
    let mut w = W::default();
    let named = |w: &mut W, tag: u8, name: &str| {
        w.u8(tag);
        w.string(name);
    };
    named(&mut w, 10, "");
    named(&mut w, 9, "properties");
    w.u8(10);
    w.vari32(properties.len() as i32);
    for (name, min, max) in properties {
        named(&mut w, 3, "max");
        w.vari32(*max);
        named(&mut w, 3, "min");
        w.vari32(*min);
        named(&mut w, 8, "name");
        w.string(name);
        named(&mut w, 3, "type");
        w.vari32(0); // un entier
        w.u8(0);
    }
    named(&mut w, 8, "type");
    w.string(entity);
    w.u8(0);
    w.0
}

#[cfg(test)]
mod property_tests {
    #[test]
    fn integer_properties_are_announced_with_their_bounds() {
        let p = super::actor_property_ints("minecraft:player", &[("a:b", 0, 3)]);
        // compound racine sans nom, liste « properties » de 1 compound
        assert_eq!(&p[..2], &[10, 0]);
        assert_eq!(
            &p[2..15],
            &[9, 10, b'p', b'r', b'o', b'p', b'e', b'r', b't', b'i', b'e', b's', 10]
        );
        assert_eq!(p[15], 2); // une propriété (zigzag)
                              // max 3, min 0, nom, type 0
        assert_eq!(&p[16..22], &[3, 3, b'm', b'a', b'x', 6]);
        assert_eq!(&p[22..29], &[3, 3, b'm', b'i', b'n', 0, 8]);
        assert!(p.ends_with(b"\x08\x04type\x10minecraft:player\x00"));
    }

    #[test]
    fn the_armadillo_state_travels_as_an_integer_property() {
        // entité 5, aucune donnée, une propriété (n° 0, valeur 1 en zigzag), aucune décimale, tick
        assert_eq!(
            super::set_actor_property(5, 0, 1),
            vec![5, 0, 1, 0, 2, 0, 0]
        );
        let spawn = super::add_actor_with(
            5,
            "minecraft:armadillo",
            (0.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
            0.0,
            (12.0, 12.0),
            None,
            None,
            &[],
            &[(0, 0)],
        );
        assert!(
            spawn.ends_with(&[0, 1, 0, 0, 0, 0, 0]),
            "{:?}",
            &spawn[spawn.len() - 8..]
        );
    }

    #[test]
    fn the_general_builder_matches_the_enum_one() {
        assert_eq!(
            super::actor_property_list(
                "minecraft:armadillo",
                &[(
                    "minecraft:armadillo_state",
                    super::PropKind::Enum(&[
                        "unrolled",
                        "rolled_up",
                        "rolled_up_peeking",
                        "rolled_up_relaxing",
                        "rolled_up_unrolling",
                    ])
                )]
            ),
            super::actor_property_armadillo()
        );
        assert_eq!(
            super::actor_property_list("minecraft:player", &[("a:b", super::PropKind::Int(0, 3))]),
            super::actor_property_ints("minecraft:player", &[("a:b", 0, 3)])
        );
        let b = super::actor_property_list(
            "minecraft:bee",
            &[("minecraft:has_nectar", super::PropKind::Bool)],
        );
        // un booléen : son nom, puis « type » 2 (zigzag 4), sans « enum » ni bornes
        assert!(b.windows(8).any(|w| w == b"\x03\x04type\x04\x00"));
        assert!(!b.windows(4).any(|w| w == b"enum"));
    }

    #[test]
    fn the_pig_gets_its_climate_and_sound_properties() {
        let all = super::vanilla_actor_properties();
        let pig = all
            .iter()
            .find(|p| p.ends_with(b"\x0dminecraft:pig\x00"))
            .expect("cochon annoncé");
        let has = |s: &[u8]| pig.windows(s.len()).any(|w| w == s);
        assert!(has(b"minecraft:climate_variant"));
        assert!(has(b"minecraft:sound_variant"));
        assert_eq!(
            super::vanilla_property_defaults("minecraft:pig"),
            vec![(0, 0), (1, 0)]
        );
        assert_eq!(
            super::vanilla_property_defaults("minecraft:happy_ghast"),
            vec![(0, 1)]
        );
        assert!(super::vanilla_property_defaults("minecraft:zombie").is_empty());
    }

    #[test]
    fn a_projectile_appears_already_tilted() {
        // (identifiants 5 sur un octet, nom de 15 lettres précédé de sa longueur, puis
        // position et vitesse : le tangage suit, puis le lacet)
        let p = super::add_projectile(
            5,
            "minecraft:arrow",
            (0.0, 70.0, 0.0),
            (0.0, 1.0, 1.0),
            45.0,
            30.0,
            &[],
        );
        let at = 1 + 1 + 1 + 15 + 6 * 4;
        let f = |i: usize| f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
        assert_eq!((f(at), f(at + 4)), (45.0, 30.0));
    }

    #[test]
    fn the_armadillo_property_matches_the_official_server() {
        let hex: String = super::actor_property_armadillo()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        // (le paquet entier, tel que relevé)
        assert_eq!(hex, "0a00090a70726f706572746965730a020904656e756d080a08756e726f6c6c656409726f6c6c65645f757011726f6c6c65645f75705f7065656b696e6712726f6c6c65645f75705f72656c6178696e6713726f6c6c65645f75705f756e726f6c6c696e6708046e616d65196d696e6563726166743a61726d6164696c6c6f5f73746174650304747970650600080474797065136d696e6563726166743a61726d6164696c6c6f00");
    }
}

/// AddActor : une créature apparaît chez le joueur.
#[allow(clippy::too_many_arguments)]
pub fn add_actor(
    id: i64,
    kind: &str,
    pos: (f32, f32, f32),
    motion: (f32, f32, f32),
    yaw: f32,
    health: (f32, f32),
    mount: Option<(f32, f32)>,
    rider: Option<i64>,
    metadata: &[(u32, Meta)],
) -> Vec<u8> {
    add_actor_with(
        id,
        kind,
        pos,
        motion,
        yaw,
        health,
        mount,
        rider,
        metadata,
        &[],
    )
}

/// AddActor, avec des propriétés entières (numéro, valeur) : l'état du tatou.
#[allow(clippy::too_many_arguments)]
pub fn add_actor_with(
    id: i64,
    kind: &str,
    pos: (f32, f32, f32),
    motion: (f32, f32, f32),
    yaw: f32,
    health: (f32, f32),
    mount: Option<(f32, f32)>,
    rider: Option<i64>,
    metadata: &[(u32, Meta)],
    properties: &[(u32, i32)],
) -> Vec<u8> {
    add_actor_full(
        id, kind, pos, motion, 0.0, yaw, health, mount, rider, metadata, properties,
    )
}

/// AddActor d'un projectile : il apparaît déjà incliné (tangage, positif vers le haut). Le jeu
/// garde l'inclinaison de l'apparition : sans elle, une flèche tirée en l'air vole à plat.
pub fn add_projectile(
    id: i64,
    kind: &str,
    pos: (f32, f32, f32),
    motion: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    metadata: &[(u32, Meta)],
) -> Vec<u8> {
    add_actor_full(
        id,
        kind,
        pos,
        motion,
        pitch,
        yaw,
        (1.0, 1.0),
        None,
        None,
        metadata,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
fn add_actor_full(
    id: i64,
    kind: &str,
    pos: (f32, f32, f32),
    motion: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    health: (f32, f32),
    mount: Option<(f32, f32)>,
    rider: Option<i64>,
    metadata: &[(u32, Meta)],
    properties: &[(u32, i32)],
) -> Vec<u8> {
    let mut w = W::default();
    w.vari64(id); // identifiant unique
    w.varu64(id as u64); // identifiant d'exécution
    w.string(kind);
    for v in [pos.0, pos.1, pos.2, motion.0, motion.1, motion.2] {
        w.f32(v);
    }
    w.f32(pitch); // tangage
    w.f32(yaw);
    w.f32(yaw); // tête
    w.f32(yaw); // corps
                // Attributs : (nom, minimum, valeur, maximum), comme le serveur officiel
                // Monture : sa vitesse et la force de son saut (le jeu du cavalier s'en sert pour la diriger)
    let mut attributes: Vec<(&str, f32, f32, f32)> = vec![
        ("minecraft:health", 0.0, health.0, health.1),
        (
            "minecraft:movement",
            0.0,
            mount.map(|m| m.0).unwrap_or(0.25),
            f32::MAX,
        ),
    ];
    if let Some((_, jump)) = mount {
        attributes.push(("minecraft:horse.jump_strength", 0.0, jump, 2.0));
    }
    w.varu32(attributes.len() as u32);
    for (name, min, value, max) in attributes {
        w.string(name);
        w.f32(min);
        w.f32(value);
        w.f32(max);
    }
    write_metadata(&mut w, metadata);
    // Propriétés entières : (numéro, valeur). Le serveur officiel joint au tatou son état
    // (0 : déroulé) ; sans lui le jeu le dessine enroulé. Voir `actor_property_armadillo`.
    w.varu32(properties.len() as u32);
    for (index, value) in properties {
        w.varu32(*index);
        w.vari32(*value);
    }
    w.varu32(0); // propriétés décimales
                 // Liens : le cavalier déjà en selle
    match rider {
        Some(r) => {
            w.varu32(1);
            write_link(&mut w, id, r, LINK_RIDER, true);
        }
        None => w.varu32(0),
    }
    // Un octet nul de plus, comme dans le paquet officiel (sans lui : « invalid numeric value »)
    w.u8(0);
    w.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_packets() {
        // La position renvoyée par le jeu du cavalier se relit (angles sur 256 valeurs)
        let pk = move_actor_absolute(300, (1.5, 64.0, -2.25), 0.0, 90.0, 90.0, true);
        let (id, pos, _, yaw) = read_move_actor(&pk).unwrap();
        assert_eq!((id, pos), (300, (1.5, 64.0, -2.25)));
        assert!((yaw - 90.0).abs() < 1.5);
        assert_eq!(read_move_actor(&[1, 0, 0]), None);
        // Déplacement d'un projectile : drapeau « téléportation » juste après l'identifiant
        let snap = move_actor_snap(300, (1.0, 2.0, 3.0), 0.0);
        assert_eq!(snap[2], 0x02);
        assert_eq!(
            &snap[3..],
            &move_actor_absolute(300, (1.0, 2.0, 3.0), 0.0, 0.0, 0.0, false)[3..]
        );
        // Lien : monture, cavalier, type, immédiat, à l'initiative du cavalier, rotation
        assert_eq!(
            set_actor_link(3, 1, LINK_RIDER, false),
            vec![6, 2, 1, 0, 1, 0, 0, 0, 0]
        );
        // AddActor d'une monture : vitesse et saut parmi les attributs, cavalier parmi les liens
        let p = add_actor(
            3,
            "minecraft:horse",
            (0.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
            0.0,
            (20.0, 25.0),
            Some((0.3, 0.7)),
            Some(1),
            &[],
        );
        let jump = b"minecraft:horse.jump_strength";
        assert!(p.windows(jump.len()).any(|w| w == jump));
        assert!(
            p.ends_with(&[1, 6, 2, 1, 1, 1, 0, 0, 0, 0, 0]),
            "{:?}",
            &p[p.len() - 12..]
        );
    }

    #[test]
    fn metadata_is_written_like_the_recorded_one() {
        // Même écriture que les données relevées des objets au sol : n° 38, taille 1,0
        let mut w = W::default();
        write_metadata(&mut w, &[(38, Meta::Float(1.0)), (0, Meta::Long(3 << 48))]);
        assert_eq!(&w.0[..8], &[2, 0x26, 3, 3, 0, 0, 0x80, 0x3f]);
        assert_eq!(&w.0[8..11], &[0, 7, 7]);
        let p = add_actor(
            5,
            "minecraft:cow",
            (1.0, 2.0, 3.0),
            (0.0, 0.0, 0.0),
            90.0,
            (10.0, 10.0),
            None,
            None,
            &mob_metadata(0.9, 1.4, 0, 0, MOB_FLAGS),
        );
        assert_eq!(&p[..3], &[10, 5, 13]);
        assert_eq!(
            &p[p.len() - 4..],
            &[0, 0, 0, 0],
            "quatre octets nuls à la fin"
        );
        // 69 données d'entité, comme le paquet officiel
        assert_eq!(mob_metadata(0.9, 1.4, 0, 0, MOB_FLAGS).len(), 69);
        // Son relevé auprès du serveur officiel (« disappeared » d'un joueur), à l'identique
        let recorded = "0b64697361707065617265640000003fcdcc8f420000003f01106d696e6563726166743a706c61796572000001000000f0ffffff00";
        let ours: String = level_sound(
            "disappeared",
            (0.5, 71.9, 0.5),
            "minecraft:player",
            false,
            -68_719_476_735,
        )
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
        assert_eq!(ours, recorded);
    }
}

#[cfg(test)]
mod boat_tests {
    use super::*;

    /// Les données d'un bateau sont, à l'octet près, celles que le serveur officiel a envoyées
    /// (début et fin du relevé : indicateurs, vie, puis les dernières clés).
    #[test]
    fn a_boat_is_announced_like_the_official_server_does() {
        let mut w = W::default();
        write_metadata(&mut w, &boat_metadata(0));
        let hex: String = w.0.iter().map(|b| format!("{:02x}", b)).collect();
        assert!(hex.starts_with("45000707808080808088800301020250020202000300000004040400050707010701012c010b0202000c0202020d0303000000000e030300000000160000002507070026"), "{}", hex);
        assert!(
            hex.contains("510000ff520000005c0707808080808080808004"),
            "{}",
            hex
        );
        assert!(
            hex.contains(
                "7700000178030300000000790404880 27b226170706c795f67726176697479"
                    .replace(' ', "")
                    .as_str()
            ),
            "{}",
            hex
        );
        assert!(hex.ends_with("8b010707008c01030300008042"), "{}", hex);
        // (paquet relevé : 700 octets, dont 63 avant ces données et 4 après)
        assert_eq!(w.0.len(), 700 - 63 - 4);
    }
}

/// AnimateEntity : le jeu joue sur ces entités une animation de son pack de ressources
/// (`animation.<…>`), puis passe à l'état `next_state` ; `stop` est une expression molang qui
/// l'arrête (vide : à la fin de l'animation). Disposition d'après la documentation du
/// protocole et les serveurs existants (PocketMine-MP, gophertunnel), pas relevée auprès du
/// serveur officiel.
pub const ID_ANIMATE_ENTITY: u32 = 158;

pub fn animate_entity(
    runtime_ids: &[i64],
    animation: &str,
    next_state: &str,
    stop: &str,
    controller: &str,
    blend_out: f32,
) -> Vec<u8> {
    let mut w = W::default();
    w.string(animation);
    w.string(next_state);
    w.string(stop);
    // version de l'expression d'arrêt (MolangVersion ; 0 : la plus ancienne, comprise partout)
    w.i32(0);
    w.string(controller);
    w.f32(blend_out);
    w.varu32(runtime_ids.len() as u32);
    for id in runtime_ids {
        w.varu64(*id as u64);
    }
    w.0
}
