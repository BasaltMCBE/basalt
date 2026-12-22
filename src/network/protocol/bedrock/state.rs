//! État initial du joueur : attributs, capacités, données, heure, réglages.

use super::*;

// ------------------------------------------------- État initial du joueur ----
// Paquets qu'un serveur officiel envoie avant l'apparition : sans eux, l'interface
// de jeu (barres de vie, inventaire) ne peut pas s'afficher. Formats d'après la
// documentation officielle ; le jeu signale ceux qu'il ne sait pas lire, et le
// serveur les retire alors de la liste (voir `Server::refused_extras`).

pub const ID_SET_TIME: u32 = 10;
pub const ID_UPDATE_ATTRIBUTES: u32 = 29;
pub const ID_SET_ACTOR_DATA: u32 = 39;
pub const ID_PLAYER_HOTBAR: u32 = 48;
pub const ID_INVENTORY_CONTENT: u32 = 49;
pub const ID_INVENTORY_SLOT: u32 = 50;

/// InventorySlot : la souris du joueur ne tient plus rien. Tel que le serveur officiel
/// 1.26.65 l'envoie (relevé) : fenêtre 124 (l'écran), case 0, conteneur, puis un objet vide.
pub fn cursor_cleared() -> Vec<u8> {
    vec![0x7c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}
pub const ID_CREATIVE_CONTENT: u32 = 145;
pub const ID_UPDATE_ABILITIES: u32 = 187;

/// SetDifficulty : la difficulté (0 paisible à 3 difficile), en varint non signé.
pub fn set_difficulty(difficulty: i32) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(difficulty.clamp(0, 3) as u32);
    w.0
}

/// SetTime : heure du jour.
pub fn set_time(time: i32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(time);
    w.0
}

/// Inventaire créatif vide.
pub fn creative_content_empty() -> Vec<u8> {
    vec![0, 0]
}

/// Attributs d'un joueur neuf.
pub fn update_attributes(runtime_id: u64) -> Vec<u8> {
    update_attributes_with(runtime_id, 20.0, 20.0, 20.0, 0, 0.0, 0.0)
}

/// Attributs du joueur à l'apparition : vie, faim, expérience, et aussi vitesses, attaque…
pub fn update_attributes_with(
    runtime_id: u64,
    health: f32,
    max_health: f32,
    food: f32,
    level: i32,
    progress: f32,
    absorption: f32,
) -> Vec<u8> {
    attributes(
        runtime_id, health, max_health, food, level, progress, absorption, true,
    )
}

/// Mise à jour en cours de partie : seulement la vie, l'absorption, la faim et l'expérience. Renvoyer la
/// vitesse de marche annulerait le sprint du joueur (le client remet sa vitesse à 0,1).
pub fn update_vitals(
    runtime_id: u64,
    health: f32,
    max_health: f32,
    food: f32,
    level: i32,
    progress: f32,
    absorption: f32,
) -> Vec<u8> {
    attributes(
        runtime_id, health, max_health, food, level, progress, absorption, false,
    )
}

const VITALS: [&str; 5] = [
    "minecraft:health",
    "minecraft:absorption",
    "minecraft:player.hunger",
    "minecraft:player.level",
    "minecraft:player.experience",
];

/// Attributs du joueur (vie, faim, expérience…) ; `full` envoie aussi ceux qui ne changent pas.
fn attributes(
    runtime_id: u64,
    health: f32,
    max_health: f32,
    food: f32,
    level: i32,
    progress: f32,
    absorption: f32,
    full: bool,
) -> Vec<u8> {
    const BIG: f32 = 3.402_823_5e38;
    // (nom, minimum, maximum, valeur, valeur par défaut)
    let list: [(&str, f32, f32, f32, f32); 10] = [
        (
            "minecraft:health",
            0.0,
            max_health,
            health.min(max_health),
            max_health,
        ),
        ("minecraft:player.hunger", 0.0, 20.0, food, 20.0),
        ("minecraft:player.saturation", 0.0, 20.0, 5.0, 5.0),
        ("minecraft:player.exhaustion", 0.0, 20.0, 0.0, 0.0),
        ("minecraft:player.level", 0.0, 24791.0, level as f32, 0.0),
        ("minecraft:player.experience", 0.0, 1.0, progress, 0.0),
        ("minecraft:movement", 0.0, BIG, 0.1, 0.1),
        ("minecraft:underwater_movement", 0.0, BIG, 0.02, 0.02),
        ("minecraft:attack_damage", 0.0, BIG, 1.0, 1.0),
        // Cœurs jaunes : le jeu les affiche d'après cette valeur (16 au plus d'ordinaire, la
        // pomme dorée enchantée ; plus avec un effet plus fort donné par commande)
        (
            "minecraft:absorption",
            0.0,
            absorption.max(16.0),
            absorption.max(0.0),
            0.0,
        ),
    ];
    let list: Vec<_> = list
        .iter()
        .filter(|a| full || VITALS.contains(&a.0))
        .collect();
    let mut w = W::default();
    w.varu64(runtime_id);
    w.varu32(list.len() as u32);
    for (name, min, max, value, default) in list.iter().copied() {
        w.f32(*min);
        w.f32(*max);
        w.f32(*value);
        w.f32(*min); // minimum par défaut
        w.f32(*max); // maximum par défaut
        w.f32(*default);
        w.string(name);
        w.varu32(0); // aucun modificateur
    }
    w.varu64(0); // tick
    w.0
}

/// La vitesse de marche seule (0,1 pour un joueur sans effet, à l'arrêt du sprint).
pub fn update_movement(runtime_id: u64, value: f32) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id);
    w.varu32(1);
    w.f32(0.0);
    w.f32(3.402_823_5e38);
    w.f32(value);
    w.f32(0.0);
    w.f32(3.402_823_5e38);
    w.f32(0.1);
    w.string("minecraft:movement");
    w.varu32(0);
    w.varu64(0);
    w.0
}

/// Capacités selon le mode de jeu (voler, construire, attaquer…).
///
/// `op` : un opérateur reçoit les permissions d'opérateur et le niveau de commandes
/// correspondant ; le jeu affiche alors le « / » et propose les commandes (issue #4).
pub fn update_abilities(unique_id: i64, mode: crate::player::GameMode, op: bool) -> Vec<u8> {
    update_abilities_fly(unique_id, mode, op, false, false)
}

/// Capacités, avec le vol permis par un plugin en survie ou en aventure (`fly`), et l'état
/// « en vol » (`flying`) à garder.
pub fn update_abilities_fly(
    unique_id: i64,
    mode: crate::player::GameMode,
    op: bool,
    fly: bool,
    flying: bool,
) -> Vec<u8> {
    use crate::player::GameMode;
    let mut w = W::default();
    w.0.extend_from_slice(&unique_id.to_le_bytes());
    w.u8(if op { 2 } else { 1 }); // permissions : opérateur (2) ou membre (1)
    w.u8(if op { 1 } else { 0 }); // commandes : niveau opérateur (1) ou normal (0)
    w.varu32(1); // une couche
    w.0.extend_from_slice(&1u16.to_le_bytes()); // couche de base
    w.u32((1 << 20) - 1); // toutes les capacités sont définies
                          // Capacités : 0 construire, 1 miner, 2 portes et leviers, 3 coffres, 4 attaquer les joueurs,
                          // 5 attaquer les créatures, 8 invulnérable, 9 en vol, 10 vol autorisé, 11 construction
                          // instantanée, 13 et 19 vitesses de vol, 14 vitesse de marche, 17 traverser les blocs
    let speeds: u32 = (1 << 13) | (1 << 14) | (1 << 19);
    let values: u32 = match mode {
        GameMode::Survival => 0x3f | speeds,
        GameMode::Creative => 0x3f | speeds | (1 << 8) | (1 << 10) | (1 << 11),
        GameMode::Adventure => (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | speeds,
        GameMode::Spectator => speeds | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 17),
    };
    let values = if fly && matches!(mode, GameMode::Survival | GameMode::Adventure) {
        values | (1 << 10) | if flying { 1 << 9 } else { 0 }
    } else {
        values
    };
    w.u32(values);
    w.f32(0.05); // vitesse de vol
    w.f32(1.0); // vitesse de vol verticale
    w.f32(0.1); // vitesse de marche
    w.0
}

/// Indicateurs d'un autre joueur tel que le serveur officiel 1.26.65 les envoie (relevé) :
/// respire, a des collisions, subit la gravité — plus le nom toujours visible.
pub const REMOTE_PLAYER_FLAGS: i64 = 0x0006_0000_0010_0000 | (1 << 14) | (1 << 15);
/// Accroupi.
pub const FLAG_SNEAKING: i64 = 1 << 1;
/// En train de courir.
pub const FLAG_SPRINTING: i64 = 1 << 3;
/// Immobile (16, aussi « sans IA » des créatures) : le jeu du joueur ne le laisse plus avancer,
/// sauter ni s'accroupir ; il tourne encore la tête. Rien n'est affiché (Player::setImmobile de
/// PocketMine).
pub const FLAG_IMMOBILE: i64 = 1 << 16;
/// En train de nager (sprint dans l'eau). (Le 56, juste avant, est l'attaque tournoyante du
/// trident : envoyé à sa place, il faisait tourner le nageur comme une toupie.)
pub const FLAG_SWIMMING: i64 = 1 << 57;

/// Indicateurs du joueur chez lui : peut grimper (19), respire (35), a des collisions (48),
/// subit la gravité (49).
pub const OWN_PLAYER_FLAGS: i64 = (1i64 << 19) | (1 << 35) | (1 << 48) | (1 << 49);

/// Met à jour les indicateurs d'une entité chez un client (accroupi, en course…).
pub fn set_actor_flags(runtime_id: u64, flags: i64) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id);
    w.varu32(1); // une donnée
    w.varu32(0); // n° 0 : indicateurs
    w.varu32(7);
    w.u8(7); // entier 64 bits
    w.vari64(flags);
    w.varu32(0); // propriétés entières
    w.varu32(0); // propriétés décimales
    w.varu64(0); // tick
    w.0
}

/// Air d'un joueur (en ticks) : plein, et maximum.
pub const PLAYER_AIR: i16 = 300;

/// Données d'entité du joueur, envoyées à son arrivée : ses indicateurs, et son air (donnée 7)
/// avec son maximum (donnée 42). Sans ces deux valeurs, le jeu partait d'un air vide ou d'un
/// maximum inconnu et montrait les bulles de respiration hors de l'eau, jusqu'à la première
/// plongée.
pub fn set_actor_data_player(runtime_id: u64) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id);
    // Peut grimper (19), respire (35), a des collisions (48), subit la gravité (49). Sans le
    // drapeau de gravité, le joueur glisse et ne peut pas sauter.
    super::write_metadata(
        &mut w,
        &[
            (0, super::Meta::Long(OWN_PLAYER_FLAGS)),
            (7, super::Meta::Short(PLAYER_AIR)),
            (42, super::Meta::Short(PLAYER_AIR)),
        ],
    );
    w.varu32(0); // propriétés entières
    w.varu32(0); // propriétés décimales
    w.varu64(0); // tick
    w.0
}

/// Contenu d'un inventaire entièrement vide.
pub fn inventory_content_empty(
    container: u32,
    slots: u32,
    f: crate::versions::Features,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(container);
    w.varu32(slots);
    for _ in 0..slots {
        // Emplacement vide. En 1.26.60 un objet vide occupe 8 octets nuls (variante, ancien
        // format, nom, variante de l'objet, quantité sur 2 octets, bloc, données) : relevé
        // dans les paquets d'interaction envoyés par le jeu.
        w.0.extend_from_slice(&[0u8; 8]);
    }
    w.u8(0); // nom complet du conteneur
    if f.editor_migration_version {
        w.bool(false); // identifiant dynamique : absent (optionnel depuis 1.26.60)
    } else {
        w.u32(0);
    }
    w.0.extend_from_slice(&[0u8; 8]); // objet de stockage : aucun
    w.0
}

/// Case sélectionnée dans la barre d'objets.
pub fn player_hotbar(slot: u32) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(slot);
    w.u8(0); // inventaire du joueur
    w.bool(true);
    w.0
}

pub const ID_SET_COMMANDS_ENABLED: u32 = 59;
pub const ID_SET_DIFFICULTY: u32 = 60;
pub const ID_SET_PLAYER_GAME_TYPE: u32 = 62;
pub const ID_PLAYER_LIST: u32 = 63;
pub const ID_GAME_RULES_CHANGED: u32 = 72;
pub const ID_AVAILABLE_ACTOR_IDENTIFIERS: u32 = 119;
pub const ID_UPDATE_ADVENTURE_SETTINGS: u32 = 188;

/// Paquets d'état du joueur dont le format reste à confirmer avec le vrai jeu.
pub const EXTRA_IDS: [u32; 29] = [
    ID_INPUT_LOCKS, // commandes bloquées par un plugin
    93,             // changement de skin par un plugin
    // Paquets des plugins écrits d'après la disposition publique du protocole 2225, sans
    // relevé auprès du serveur officiel : son, titre, tableau latéral (trois paquets), barre de boss
    86,
    88,
    106,
    107,
    108,
    74,
    ID_INVENTORY_SLOT, // souris vidée
    165,               // SyncActorProperty (état du tatou)
    80,                // UpdateTrade (écran d'échange)
    56,                // BlockActorData (cloche qui sonne)
    25,                // LevelEvent (bruit des portes)
    52,
    302,
    ID_UPDATE_ATTRIBUTES,
    ID_UPDATE_ABILITIES,
    ID_SET_ACTOR_DATA,
    ID_SET_TIME,
    ID_CREATIVE_CONTENT,
    ID_INVENTORY_CONTENT,
    ID_PLAYER_HOTBAR,
    ID_SET_COMMANDS_ENABLED,
    ID_SET_DIFFICULTY,
    ID_SET_PLAYER_GAME_TYPE,
    ID_PLAYER_LIST,
    ID_GAME_RULES_CHANGED,
    ID_AVAILABLE_ACTOR_IDENTIFIERS,
    ID_UPDATE_ADVENTURE_SETTINGS,
];

/// Réglages d'aventure : créatures attaquables, joueurs attaquables (règle pvp), monde
/// modifiable, noms affichés, saut automatique.
pub fn update_adventure_settings(pvp: bool) -> Vec<u8> {
    vec![0, !pvp as u8, 0, 1, 1]
}

/// UnlockedRecipes : recettes débloquées au départ (1), nouvellement (2, avec la notification
/// du jeu), retirées (3).
pub const ID_UNLOCKED_RECIPES: u32 = 199;
pub const RECIPES_INITIALLY_UNLOCKED: u32 = 1;
pub const RECIPES_NEWLY_UNLOCKED: u32 = 2;

pub fn unlocked_recipes(kind: u32, recipes: &[String]) -> Vec<u8> {
    let mut w = W::default();
    w.u32(kind);
    w.varu32(recipes.len() as u32);
    for r in recipes {
        w.string(r);
    }
    w.0
}

/// Liste de biomes réduite au seul biome utilisé par le terrain plat : les plaines (n° 1).
/// Format d'après la documentation officielle (BiomeDefinitionData).
pub fn biome_definition_list_plains() -> Vec<u8> {
    let mut w = W::default();
    w.varu32(1); // un biome
    w.0.extend_from_slice(&0u16.to_le_bytes()); // son nom : chaîne n° 0
    w.0.extend_from_slice(&1u16.to_le_bytes()); // identifiant : 1
    w.f32(0.8); // température
    w.f32(0.4); // humidité
    w.f32(0.0); // neige sur le feuillage
    w.f32(0.1); // profondeur
    w.f32(0.2); // relief
    w.i32(0xff44_aff5u32 as i32); // couleur de l'eau sur les cartes
    w.bool(true); // pluie
    w.bool(false); // étiquettes : absentes
    w.bool(false); // données de génération : absentes
    w.varu32(1); // une chaîne
    w.string("plains");
    w.0
}

#[cfg(test)]
mod attribute_tests {
    /// Le sprint ne doit pas être annulé : une mise à jour de la vie ne contient pas la vitesse.
    #[test]
    fn vitals_update_leaves_movement_alone() {
        let p = super::update_vitals(1, 15.0, 20.0, 18.0, 0, 0.0, 4.0);
        let text = String::from_utf8_lossy(&p);
        assert!(text.contains("minecraft:health") && text.contains("minecraft:player.hunger"));
        assert!(
            text.contains("minecraft:absorption"),
            "les cœurs jaunes suivent les coups"
        );
        assert!(!text.contains("minecraft:movement"));
        assert_eq!(p[1], 5);
        let full = super::update_attributes_with(1, 15.0, 20.0, 18.0, 0, 0.0, 0.0);
        assert!(String::from_utf8_lossy(&full).contains("minecraft:movement"));
    }
}

#[cfg(test)]
mod absorption_tests {
    /// Les cœurs jaunes : (minimum, maximum, valeur) de l'attribut minecraft:absorption.
    fn absorption(p: &[u8]) -> (f32, f32, f32) {
        let name = b"minecraft:absorption";
        let at = p.windows(name.len()).position(|w| w == name).unwrap();
        // six flottants puis la longueur du nom (un octet) avant le nom
        let start = at - 1 - 24;
        let f =
            |i: usize| f32::from_le_bytes(p[start + 4 * i..start + 4 * i + 4].try_into().unwrap());
        (f(0), f(1), f(2))
    }

    #[test]
    fn absorption_hearts_are_sent_with_room_for_them() {
        let apple = super::update_vitals(1, 20.0, 20.0, 20.0, 0, 0.0, 4.0);
        assert_eq!(absorption(&apple), (0.0, 16.0, 4.0));
        let strong = super::update_vitals(1, 20.0, 20.0, 20.0, 0, 0.0, 40.0);
        assert_eq!(
            absorption(&strong),
            (0.0, 40.0, 40.0),
            "le maximum suit la valeur"
        );
        let none = super::update_vitals(1, 20.0, 20.0, 20.0, 0, 0.0, 0.0);
        assert_eq!(absorption(&none).2, 0.0);
    }
}

#[cfg(test)]
mod ability_tests {
    use crate::player::GameMode;

    /// Un opérateur reçoit les permissions d'opérateur et le niveau de commandes qui fait
    /// apparaître le « / » du chat ; un membre, ni l'un ni l'autre (issue #4).
    #[test]
    fn operators_get_operator_permissions() {
        let op = super::update_abilities(7, GameMode::Survival, true);
        let member = super::update_abilities(7, GameMode::Survival, false);
        // (après l'identifiant sur 8 octets : permissions, puis niveau de commandes)
        assert_eq!((op[8], op[9]), (2, 1));
        assert_eq!((member[8], member[9]), (1, 0));
        assert_eq!(op[10..], member[10..]);
    }
}
