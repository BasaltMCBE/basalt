//! Joueurs : lecture des mouvements, déplacement, apparition et disparition des autres joueurs.

use super::*;

/// Ce que le serveur lit d'un paquet PlayerAuthInput.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Input {
    pub pitch: f32,
    pub yaw: f32,
    pub pos: (f32, f32, f32),
    pub head_yaw: f32,
}

/// Lit le début de PlayerAuthInput : rotation (2 flottants), position (3),
/// vecteur de déplacement (2), rotation de la tête (1). Refuse les valeurs aberrantes.
pub fn read_input(body: &[u8]) -> Option<Input> {
    let f = |at: usize| -> Option<f32> {
        body.get(at..at + 4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (pitch, yaw, x, y, z) = (f(0)?, f(4)?, f(8)?, f(12)?, f(16)?);
    let head_yaw = f(28).unwrap_or(yaw);
    let sane = x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && x.abs() < 3.0e7
        && z.abs() < 3.0e7
        && y.abs() < 1.0e5;
    if !sane {
        return None;
    }
    let angle = |a: f32| if a.is_finite() { a % 360.0 } else { 0.0 };
    Some(Input {
        pitch: angle(pitch).max(-90.0).min(90.0),
        yaw: angle(yaw),
        pos: (x, y, z),
        head_yaw: angle(head_yaw),
    })
}

/// Vecteur de déplacement voulu par le joueur dans PlayerAuthInput : (de côté, vers l'avant).
/// L'avant est positif (touche « avancer » : 1), reculer le rend négatif.
pub fn move_vector(body: &[u8]) -> Option<(f32, f32)> {
    let f = |at: usize| -> Option<f32> {
        body.get(at..at + 4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .filter(|v| v.is_finite())
    };
    Some((f(20)?, f(24)?))
}

/// Déplace un joueur chez un client. `teleport` : repositionnement imposé par le serveur.
pub fn move_player(
    id: i64,
    pos: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    head_yaw: f32,
    teleport: bool,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(id as u64);
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.f32(pitch);
    w.f32(yaw);
    w.f32(head_yaw);
    w.u8(if teleport { 2 } else { 0 }); // mode : normal ou téléportation
    w.bool(true); // au sol
    w.varu64(0); // monture
    if teleport {
        w.i32(0); // cause : inconnue
        w.i32(0); // type d'entité source
    }
    w.varu64(0); // tick
    w.0
}

/// Téléporte le joueur lui-même, dans le format de sa version. À partir du protocole 2225
/// (1.26.60), relevé auprès du serveur officiel 1.26.65 (commande tp) : après la monture, un
/// octet de présence précède les données de téléportation (cause, type de la source).
pub fn teleport_player(
    protocol: i32,
    id: i64,
    pos: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    head_yaw: f32,
) -> Vec<u8> {
    let _ = protocol; // (une seule disposition depuis la 1.26.60 : voir `versions::features`)
    let mut w = W::default();
    w.varu64(id as u64);
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.f32(pitch);
    w.f32(yaw);
    w.f32(head_yaw);
    w.u8(2); // mode : téléportation
    w.bool(false); // au sol : comme le serveur officiel
    w.varu64(0); // monture
    w.bool(true); // données de téléportation présentes
    w.i32(3); // cause : commande (valeur du serveur officiel)
    w.i32(1); // type de la source (valeur du serveur officiel)
    w.varu64(0); // tick
    w.0
}

/// Fait apparaître un autre joueur chez un client.
/// `held` : objet tenu en main (identifiant, quantité, bloc associé) ; quantité 0 : main vide.
/// `props` : propriétés entières du joueur (numéro, valeur), déclarées par les plugins.
#[allow(clippy::too_many_arguments)]
pub fn add_player(
    uuid: &[u8; 16],
    name: &str,
    id: i64,
    pos: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    head_yaw: f32,
    gamemode: i32,
    flags: i64,
    held: (i16, u8, u32),
    props: &[(u32, i32)],
) -> Vec<u8> {
    let mut w = W::default();
    w.0.extend_from_slice(uuid);
    w.string(name);
    w.varu64(id as u64); // identifiant d'exécution
    w.string(""); // identifiant de chat de la plateforme
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    for _ in 0..3 {
        w.f32(0.0); // vitesse
    }
    w.f32(pitch);
    w.f32(yaw);
    w.f32(head_yaw);
    // Objet tenu : aucun. Même écriture qu'une case vide d'inventaire (relevée avec le jeu
    // 1.26.65 : huit octets nuls), et non un simple zéro comme autrefois.
    super::item_stack(&mut w, held.0, held.1, 0, held.2);
    w.vari32(gamemode);
    // Données de l'entité : drapeaux (nom visible, collisions, gravité) et nom affiché
    // Chaque donnée s'écrit : numéro, variante, type (un octet), valeur — comme dans le
    // paquet de données d'entité que le jeu 1.26.65 accepte déjà à l'entrée. Sans l'octet
    // de type, le jeu répondait « invalid enum value ».
    w.varu32(3);
    w.varu32(0); // n° 0 : indicateurs
    w.varu32(7);
    w.u8(7); // entier 64 bits
    w.vari64(flags);
    w.varu32(4); // n° 4 : nom affiché
    w.varu32(4);
    w.u8(4); // texte
    w.string(name);
    // n° 81 : nom toujours affiché au-dessus de la tête (pas seulement quand on le vise),
    // comme pour une créature nommée
    w.varu32(81);
    w.varu32(0);
    w.u8(0); // octet
    w.u8(1);
    w.varu32(props.len() as u32); // propriétés entières
    for (index, value) in props {
        w.varu32(*index);
        w.vari32(*value);
    }
    w.varu32(0); // propriétés flottantes
    w.0.extend_from_slice(&id.to_le_bytes()); // capacités : joueur concerné
    w.u8(1); // permissions : membre
    w.u8(0); // permissions de commande
             // Une couche de capacités, la couche de base, copiée du paquet officiel : toutes les
             // capacités définies, valeurs d'un joueur ordinaire, vitesses de vol et de marche
    w.u8(1);
    w.0.extend_from_slice(&1u16.to_le_bytes());
    w.u32(0x000f_ffff);
    w.u32(0x0000_003f);
    w.f32(0.05);
    w.f32(1.0);
    w.f32(0.1);
    w.varu32(0); // liens
                 // Un octet nul suit les liens dans le paquet du serveur officiel 1.26.65 (relevé par
                 // l'outil de capture) : sans lui, le jeu répond « invalid string ».
    w.u8(0);
    w.string(""); // identifiant d'appareil
                  // Plateforme : 8, la valeur envoyée par le serveur officiel pour un joueur Windows. Le jeu
                  // vérifie cette valeur ; « inconnue » (-1) n'a jamais été vue acceptée.
    w.i32(8);
    w.0
}

pub const ID_MOVE_ACTOR_ABSOLUTE: u32 = 18;
pub const ID_ANIMATE: u32 = 44;

/// Un joueur dans la liste : (identifiant universel, identifiant d'entité, pseudo, skin, couleur).
pub type ListedPlayer<'a> = (&'a [u8; 16], i64, &'a str, &'a crate::player::Skin, u32);

/// Liste des joueurs avec leur apparence. C'est ce paquet qui donne son skin à un joueur
/// (reconnu par son identifiant universel dans le paquet d'apparition) et son nom dans le menu.
/// Disposition relevée auprès du serveur officiel 1.26.65 ; les pièces de personnage,
/// facultatives (la forme et l'image suffisent pour l'afficher), ne sont pas transmises.
pub fn player_list_add(players: &[ListedPlayer]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(players.len() as u32);
    for (uuid, id, name, skin, colour) in players {
        w.u8(1); // deux octets relevés tels quels en tête de chaque joueur
        w.u8(0);
        w.0.extend_from_slice(*uuid);
        w.vari64(*id);
        w.string(name);
        w.string(""); // identifiant Xbox : non divulgué aux autres joueurs
        w.string(""); // identifiant de chat de la plateforme
        w.u8(0);
        w.i32(8); // plateforme, comme dans le paquet d'apparition
        write_skin(&mut w, skin);
        w.bool(false); // enseignant
        w.bool(false); // hôte
        w.bool(false); // second joueur du même appareil
        w.u32(*colour); // couleur du joueur dans la liste
    }
    w.0
}

/// Apparence d'un joueur, telle que la portent la liste des joueurs et le paquet de skin.
fn write_skin(w: &mut W, skin: &crate::player::Skin) {
    w.string(&skin.id);
    bytes(w, &skin.patch);
    w.u32(skin.width);
    w.u32(skin.height);
    bytes(w, &skin.data);
    // Images animées (visage, skins animés) : le jeu de ceux qui le voient les fait défiler
    w.varu32(skin.animations.len() as u32);
    for a in &skin.animations {
        w.u32(a.width);
        w.u32(a.height);
        bytes(w, &a.image);
        w.varu32(a.kind);
        w.f32(a.frames);
        w.varu32(a.expression);
    }
    w.u32(skin.cape_width);
    w.u32(skin.cape_height);
    bytes(w, &skin.cape);
    bytes(w, &skin.geometry);
    bytes(w, &skin.engine_version);
    bytes(w, &skin.animation_data);
    w.string(&skin.cape_id);
    w.string(&skin.id); // identifiant complet : le même, comme dans le relevé
    w.u8(skin.wide_arms as u8);
    w.u32(skin.colour);
    w.varu32(0); // pièces du personnage
    w.varu32(0); // teintes
    w.bool(skin.premium);
    w.bool(skin.persona);
    w.bool(skin.cape_on_classic);
    // (faux tous deux pour le skin qu'un jeu a annoncé, comme dans le relevé ; vrais pour un
    // skin de plugin : le jeu du joueur le prend alors à la place du sien)
    w.bool(skin.forced); // utilisateur principal
    w.bool(skin.forced); // apparence imposée
    w.string("true"); // texte relevé tel quel
    w.string(&skin.profile_hash);
}

/// Change l'apparence d'un joueur déjà connu du jeu, sans le faire réapparaître : un joueur
/// de sa liste (sous l'identifiant qu'il y porte), ou le joueur lui-même (sous l'identifiant
/// que son jeu se donne, voir `crypto::player_uuid`). Disposition du protocole 2225 :
/// l'identifiant écrit en deux moitiés retournées, le skin, puis deux noms laissés vides.
pub const ID_PLAYER_SKIN: u32 = 93;
pub fn player_skin(uuid: &[u8; 16], listed: bool, skin: &crate::player::Skin) -> Vec<u8> {
    let mut w = W::default();
    if listed {
        // (celui de la liste est déjà dans l'ordre du réseau : il y est écrit tel quel)
        w.0.extend_from_slice(uuid);
    } else {
        w.0.extend(uuid[..8].iter().rev());
        w.0.extend(uuid[8..].iter().rev());
    }
    write_skin(&mut w, skin);
    w.string(""); // nouveau nom du skin
    w.string(""); // ancien nom
    w.0
}

/// Retire des joueurs de la liste, par leur identifiant universel. Disposition relevée auprès
/// du serveur officiel 1.26.65 : nombre de joueurs, puis pour chacun « 00 01 » (l'ajout porte
/// « 01 00 » au même endroit) et l'identifiant.
pub fn player_list_remove(uuids: &[[u8; 16]]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(uuids.len() as u32);
    for uuid in uuids {
        w.u8(0);
        w.u8(1);
        w.0.extend_from_slice(uuid);
    }
    w.0
}

/// Écrit une suite d'octets précédée de sa longueur.
fn bytes(w: &mut W, data: &[u8]) {
    w.varu32(data.len() as u32);
    w.0.extend_from_slice(data);
}

/// Fenêtre « seconde main » de MobEquipment.
pub const WINDOW_OFFHAND: u8 = 119;

/// Idem, avec tout ce que l'objet a en propre (usure, enchantements qui le font briller,
/// bannière d'un bouclier), et la fenêtre : 0 la main, `WINDOW_OFFHAND` la seconde main.
pub fn mob_equipment_full(id: i64, held: super::Slot, slot: u8, window: u8) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(id as u64);
    let label = crate::item::label::get(held.7);
    super::item_stack_labeled(
        &mut w,
        held.0,
        held.1,
        0,
        held.3,
        held.4,
        held.5,
        held.6,
        label.as_ref(),
    );
    w.u8(slot); // case de l'inventaire
    w.u8(slot); // case de la barre
    w.u8(window);
    w.0
}

/// Objet qu'un autre joueur tient en main, montré à un client.
pub fn mob_equipment(id: i64, held: (i16, u8, u32), slot: u8) -> Vec<u8> {
    mob_equipment_in(id, held, slot, 0)
}

/// Même chose dans une fenêtre donnée : 0 la main, `WINDOW_OFFHAND` la seconde main.
pub fn mob_equipment_in(id: i64, held: (i16, u8, u32), slot: u8, window: u8) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(id as u64);
    super::item_stack(&mut w, held.0, held.1, 0, held.2);
    w.u8(slot); // case de l'inventaire
    w.u8(slot); // case de la barre
    w.u8(window);
    w.0
}

/// Reprend le geste du bras envoyé par un joueur pour le montrer aux autres : même paquet,
/// où le serveur inscrit lui-même l'identifiant du joueur (celui annoncé par le jeu n'est
/// pas cru). None si ce n'est pas un geste du bras ou si le paquet est anormal.
pub fn relay_arm_swing(body: &[u8], id: i64) -> Option<Vec<u8>> {
    // Relevé du jeu 1.26.65 : [1 = geste du bras][identifiant][suite d'au plus quelques octets]
    if body.first() != Some(&1) || body.len() > 48 {
        return None;
    }
    let mut pos = 1;
    read_varu64(body, &mut pos)?;
    if !swing_tail_ok(&body[pos..]) {
        return None;
    }
    let mut w = W::default();
    w.u8(1);
    w.varu64(id as u64);
    w.0.extend_from_slice(&body[pos..]);
    Some(w.0)
}

/// La fin d'un paquet d'animation a-t-elle la forme que le jeu lui donne ? Elle est renvoyée
/// telle quelle aux autres joueurs : une suite fabriquée par un jeu modifié ferait quitter la
/// partie à tous ceux qui la reçoivent. Forme relevée du jeu 1.26.65 : un nombre de quatre
/// octets, un indicateur, puis si l'indicateur vaut 1 un mot en minuscules (« interact »,
/// « build »), et un dernier octet nul.
pub fn swing_tail_ok(tail: &[u8]) -> bool {
    let Some(value) = tail
        .get(..4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    else {
        return false;
    };
    if !value.is_finite() {
        return false;
    }
    match tail.get(4) {
        Some(0) => tail[5..].iter().all(|b| *b == 0) && tail.len() <= 6,
        Some(1) => {
            let Some(len) = tail.get(5).map(|l| *l as usize) else {
                return false;
            };
            let Some(word) = tail.get(6..6 + len) else {
                return false;
            };
            let rest = &tail[6 + len..];
            (1..=24).contains(&len)
                && word.iter().all(|b| b.is_ascii_lowercase() || *b == b'_')
                && rest.len() <= 1
                && rest.iter().all(|b| *b == 0)
        }
        _ => false,
    }
}

/// Le mot qui précise un geste du bras (« interact » en ouvrant un coffre, « build » en posant
/// un bloc), vide pour un simple coup ou un clic dans le vide. None si le paquet est anormal.
pub fn swing_action(body: &[u8]) -> Option<String> {
    let tail = animate_tail(body)?;
    if tail.get(4) == Some(&1) {
        let len = *tail.get(5)? as usize;
        Some(String::from_utf8_lossy(tail.get(6..6 + len)?).into_owned())
    } else {
        Some(String::new())
    }
}

/// Ce qui suit l'identifiant dans un paquet d'animation reçu du jeu (None si anormal).
pub fn animate_tail(body: &[u8]) -> Option<Vec<u8>> {
    if body.is_empty() || body.len() > 48 {
        return None;
    }
    let mut pos = 1;
    read_varu64(body, &mut pos)?;
    swing_tail_ok(&body[pos..]).then(|| body[pos..].to_vec())
}

/// Étoiles d'un coup critique autour d'une entité. Disposition donnée par la documentation du
/// protocole de Mojang (AnimatePacket) : geste (4 : coup critique), entité, donnée, précision
/// facultative sur le geste (absente), main (0 : principale). La donnée est le nombre
/// d'étoiles. Un premier essai sans l'octet de la main faisait quitter le jeu (30/11).
pub fn animate_critical(id: i64) -> Vec<u8> {
    let mut w = W::default();
    w.u8(4);
    w.varu64(id as u64);
    w.f32(16.0);
    w.u8(0);
    w.u8(0);
    w.0
}

/// Voile d'attente sur un objet (la corne de chèvre, sept secondes). Paquet 176 de la
/// documentation de Mojang (PlayerStartItemCooldownPacket) : famille d'objets, durée en ticks.
pub const ID_PLAYER_START_ITEM_COOLDOWN: u32 = 176;

/// Un son joué chez le joueur, par son nom dans les packs de ressources (« random.orb »,
/// « mob.wolf.bark »…) : nom, position (en huitièmes de bloc), volume, hauteur.
pub const ID_PLAY_SOUND: u32 = 86;
/// StopSound : coupe un bruit (ou tous) chez le client
pub const ID_STOP_SOUND: u32 = 0x57;
/// UpdateClientInputLocks : commandes que le jeu du joueur ignore (`/inputpermission`). Un entier
/// variable, un bit par commande bloquée (disposition de gophertunnel, protocoles 1.26.x).
pub const ID_INPUT_LOCKS: u32 = 196;
/// Bits connus : regard (1), déplacements (2), déplacements latéraux (4), s'accroupir (5),
/// sauter (6), monter (7), descendre (8), avancer (9), reculer (10), gauche (11), droite (12).
pub const INPUT_LOCKS: u32 = 0b1_1111_1111_0110;
pub fn input_locks(locks: u32) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(locks);
    w.0
}
/// `newer` : client 1.26.70 et plus (`Features::sound_delay_and_attach`).
pub fn play_sound(
    name: &str,
    pos: (f32, f32, f32),
    volume: f32,
    pitch: f32,
    newer: bool,
) -> Vec<u8> {
    let mut w = W::default();
    w.string(name);
    for v in [pos.0, pos.1, pos.2] {
        w.vari32((v * 8.0).round() as i32);
    }
    w.f32(volume);
    w.f32(pitch);
    w.vari32(0); // pas de répétition
    w.bool(false); // portée ordinaire
    w.bool(false); // pas de poignée pour l'arrêter
    w.bool(false); // depuis le début du son
    if newer {
        w.bool(false); // 1.26.70 : pas de délai avant la lecture
        w.bool(false); // 1.26.70 : attaché à aucune entité
    }
    w.0
}

/// Tableau des scores sur le côté de l'écran. Un « objectif » (ici toujours `basalt`) est
/// affiché dans la zone `sidebar`, puis rempli de lignes : chacune est un faux joueur dont le
/// nom est le texte, et le score son rang (1 en haut, tri croissant).
pub const ID_REMOVE_OBJECTIVE: u32 = 106;
pub const ID_SET_DISPLAY_OBJECTIVE: u32 = 107;
pub const ID_SET_SCORE: u32 = 108;
pub fn remove_objective(objective: &str) -> Vec<u8> {
    let mut w = W::default();
    w.string(objective);
    w.0
}
pub fn set_display_objective(slot: &str, objective: &str, title: &str) -> Vec<u8> {
    let mut w = W::default();
    w.string(slot);
    w.string(objective);
    w.string(title);
    w.string("dummy");
    w.vari32(0); // tri croissant
    w.0
}
pub fn set_score_lines(objective: &str, lines: &[&str]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(lines.len() as u32);
    for (i, line) in lines.iter().enumerate() {
        w.varu32(3); // faux joueur : un simple texte
        w.string("changefakeplayer");
        w.vari64(i as i64 + 1); // numéro de la ligne
        w.string(objective);
        w.0.extend_from_slice(&(i as i32 + 1).to_le_bytes()); // score : son rang
        w.string(line);
    }
    w.0
}

/// Barre de boss en haut de l'écran, accrochée au joueur lui-même (`id` : le sien), ce qui
/// la garde affichée où qu'il aille. `show` : titre, remplissage de 0 à 1, couleur (0 rose,
/// 1 bleu, 2 rouge, 3 vert, 4 jaune, 5 violet, 6 blanc). `hide` la retire.
pub const ID_BOSS_EVENT: u32 = 74;
pub fn boss_show(id: i64, title: &str, progress: f32, color: u32) -> Vec<u8> {
    boss_event(id, 0, title, progress, color as u8)
}
pub fn boss_hide(id: i64) -> Vec<u8> {
    boss_event(id, 2, "", 0.0, 0)
}
/// (tous les champs sont écrits quel que soit le type : 0 affiche, 2 retire)
fn boss_event(id: i64, kind: u8, title: &str, progress: f32, color: u8) -> Vec<u8> {
    let mut w = W::default();
    w.vari64(id);
    w.u8(kind);
    w.string(title);
    w.string(title); // titre filtré
    w.f32(progress);
    w.u8(color);
    w.u8(0); // barre pleine, sans crans
    w.0
}

/// Titre à l'écran. `kind` : 0 efface, 2 titre, 3 sous-titre, 4 barre d'action, 5 durées
/// (apparition, maintien, disparition, en ticks). Les trois derniers champs (identifiant Xbox,
/// identifiant de plateforme, texte filtré) restent vides.
pub const ID_SET_TITLE: u32 = 88;
pub fn set_title(kind: i32, text: &str, fade_in: i32, stay: i32, fade_out: i32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(kind);
    w.string(text);
    w.vari32(fade_in);
    w.vari32(stay);
    w.vari32(fade_out);
    w.string("");
    w.string("");
    w.string("");
    w.0
}
pub fn item_cooldown(category: &str, ticks: i32) -> Vec<u8> {
    let mut w = W::default();
    w.string(category);
    w.vari32(ticks);
    w.0
}

#[cfg(test)]
mod swing_tests {
    #[test]
    fn a_critical_hit_has_the_shape_of_a_real_swing() {
        // Bras levé relevé d'un vrai jeu : 01 0e 00000000 01 06 « attack » 00 — après la
        // précision vient un dernier octet, la main. Le coup critique le porte aussi.
        assert_eq!(
            super::animate_critical(14),
            vec![4, 14, 0, 0, 0x80, 0x41, 0, 0]
        );
        assert_eq!(super::animate_wake(14, &[]), vec![3, 14, 0, 0, 0, 0, 0, 0]);
        // Voile de la corne : « goat_horn », 140 ticks (zigzag : 280, sur deux octets)
        let veil = super::item_cooldown("goat_horn", 140);
        assert_eq!(veil[0], 9);
        assert_eq!(&veil[1..10], b"goat_horn");
        assert_eq!(&veil[10..], &[0x98, 0x02]);
    }

    #[test]
    fn only_the_shape_of_the_game_is_relayed() {
        let hex = |h: &str| -> Vec<u8> {
            (0..h.len() / 2)
                .map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap())
                .collect()
        };
        // Relevés du jeu 1.26.65 : « interact » et « build »
        assert!(super::relay_arm_swing(&hex("0105000000000108696e74657261637400"), 9).is_some());
        assert!(super::relay_arm_swing(&hex("01030000000001056275696c6400"), 9).is_some());
        // Suite fabriquée : mot trop long, octets en trop, indicateur inconnu, nombre non fini
        assert!(super::relay_arm_swing(&hex("01050000000001ff6275696c6400"), 9).is_none());
        assert!(super::relay_arm_swing(&hex("01050000000001056275696c6400ffffffff"), 9).is_none());
        assert!(super::relay_arm_swing(&hex("0105000000000705"), 9).is_none());
        assert!(super::relay_arm_swing(&hex("01050000c07f01056275696c6400"), 9).is_none());
        assert!(super::animate_tail(&hex("01050000000001ff6275696c6400")).is_none());
    }
}

/// Animation « se lève du lit » pour ce joueur. `tail` : la fin d'un paquet d'animation
/// reçu du jeu, reprise telle quelle pour respecter la disposition de sa version ; vide,
/// une donnée nulle et pas de précision.
pub fn animate_wake(id: i64, tail: &[u8]) -> Vec<u8> {
    let mut w = W::default();
    w.u8(3);
    w.varu64(id as u64);
    if tail.is_empty() {
        // (donnée nulle, pas de précision sur le geste, main principale : la documentation
        // du protocole de Mojang donne ces trois champs après le numéro de l'entité)
        w.f32(0.0);
        w.u8(0);
        w.u8(0);
    } else {
        w.0.extend_from_slice(tail);
    }
    w.0
}

/// Déplace une entité (ici un autre joueur) chez un client : position absolue et angles
/// arrondis sur un octet. `pos` est la position des yeux pour un joueur.
pub fn move_actor_absolute(
    id: i64,
    pos: (f32, f32, f32),
    pitch: f32,
    yaw: f32,
    head_yaw: f32,
    on_ground: bool,
) -> Vec<u8> {
    // Un tour complet tient sur 256 valeurs
    let angle = |a: f32| ((a.rem_euclid(360.0) / 360.0 * 256.0) as u32 & 0xff) as u8;
    let mut w = W::default();
    w.varu64(id as u64);
    w.u8(on_ground as u8); // drapeaux : au sol
    w.f32(pos.0);
    w.f32(pos.1);
    w.f32(pos.2);
    w.u8(angle(pitch));
    w.u8(angle(yaw));
    w.u8(angle(head_yaw));
    w.0
}

/// RemoveActor : fait disparaître une entité chez le joueur.
pub fn remove_actor(id: i64) -> Vec<u8> {
    let mut w = W::default();
    w.vari64(id);
    w.0
}

#[cfg(test)]
mod add_player_tests {
    use super::*;

    #[test]
    fn teleport_matches_the_official_server() {
        // MovePlayer relevé auprès du serveur officiel 1.26.65 : « tp » vers 5 -59 5, joueur n°38
        let recorded: [u8; 38] = [
            0x26, 0x00, 0x00, 0xb0, 0x40, 0x1c, 0x85, 0x65, 0xc2, 0x00, 0x00, 0xb0, 0x40, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02, 0x00, 0x00, 0x01, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x00, 0x00, 0x00,
        ];
        let y = f32::from_le_bytes([0x1c, 0x85, 0x65, 0xc2]);
        assert_eq!(
            teleport_player(2225, 38, (5.5, y, 5.5), 0.0, 0.0, 0.0),
            recorded.to_vec()
        );
    }

    /// La liste des joueurs suit la disposition relevée : en-tête de joueur, skin, puis fin.
    /// Le retrait reprend la disposition relevée (identifiant remplacé par une valeur neutre).
    #[test]
    fn the_player_list_removal_follows_the_recorded_layout() {
        let uuid = [0x42u8; 16];
        let mut expected = vec![0x01, 0x00, 0x01];
        expected.extend_from_slice(&uuid);
        assert_eq!(player_list_remove(&[uuid]), expected);
        assert_eq!(player_list_remove(&[uuid, uuid]).len(), 1 + 2 * 18);
    }

    #[test]
    fn the_player_list_follows_the_recorded_layout() {
        let skin = crate::player::Skin {
            id: "S".into(),
            patch: b"{}".to_vec(),
            width: 1,
            height: 1,
            data: vec![1, 2, 3, 4],
            cape_width: 0,
            cape_height: 0,
            cape: Vec::new(),
            cape_id: String::new(),
            geometry: b"g".to_vec(),
            engine_version: b"1.14.0".to_vec(),
            animation_data: Vec::new(),
            animations: Vec::new(),
            wide_arms: true,
            colour: 0xff7e5337,
            premium: false,
            persona: true,
            cape_on_classic: false,
            profile_hash: "h".into(),
            forced: false,
        };
        let uuid = [7u8; 16];
        let p = player_list_add(&[(&uuid, -68_719_476_735, "Ab", &skin, 0xffededed)]);
        let mut e: Vec<u8> = vec![1, 1, 0];
        e.extend_from_slice(&uuid);
        e.extend_from_slice(&[0xfd, 0xff, 0xff, 0xff, 0xff, 0x03]); // identifiant, comme dans le relevé
        e.extend_from_slice(b"\x02Ab\x00\x00\x00\x08\x00\x00\x00");
        e.extend_from_slice(b"\x01S\x02{}\x01\x00\x00\x00\x01\x00\x00\x00\x04\x01\x02\x03\x04");
        e.extend_from_slice(b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00"); // animations, cape
        e.extend_from_slice(b"\x01g\x061.14.0\x00\x00\x01S");
        e.extend_from_slice(b"\x01\x37\x53\x7e\xff"); // bras larges, couleur de peau (octets du relevé)
        e.extend_from_slice(b"\x00\x00\x00\x01\x00\x00\x00\x04true\x01h");
        e.extend_from_slice(b"\x00\x00\x00\xed\xed\xed\xff");
        assert_eq!(p, e);
    }

    #[test]
    fn animated_images_are_written_with_the_skin() {
        let mut skin = crate::player::Skin::standard();
        skin.animations.push(crate::player::SkinAnimation {
            width: 1,
            height: 2,
            image: vec![7; 8],
            kind: 1,
            frames: 2.0,
            expression: 1,
        });
        let mut w = W::default();
        write_skin(&mut w, &skin);
        let mut e: Vec<u8> = vec![1];
        e.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0, 8, 7, 7, 7, 7, 7, 7, 7, 7, 1]);
        e.extend_from_slice(&2.0f32.to_le_bytes());
        e.push(1);
        assert!(
            w.0.windows(e.len()).any(|x| x == e.as_slice()),
            "nombre d'animations puis largeur, hauteur, image, partie, images, expression"
        );
    }

    #[test]
    fn an_arm_swing_is_relayed_under_the_real_identity() {
        // Paquet du jeu 1.26.65 : geste « attack » annoncé pour le joueur 1
        let from_game = [
            0x01, 0x01, 0, 0, 0, 0, 0x01, 0x06, b'a', b't', b't', b'a', b'c', b'k', 0x00,
        ];
        let relayed = relay_arm_swing(&from_game, 300).unwrap();
        assert_eq!(
            &relayed[..3],
            &[0x01, 0xac, 0x02],
            "geste, puis l'identifiant 300 écrit par le serveur"
        );
        assert_eq!(&relayed[3..], &from_game[2..]);
        assert!(
            relay_arm_swing(&[0x04, 0x01, 0, 0], 300).is_none(),
            "autre chose qu'un geste du bras"
        );
        assert!(
            relay_arm_swing(&[1u8; 200], 300).is_none(),
            "paquet trop long"
        );
        assert!(relay_arm_swing(&[], 300).is_none());
    }

    #[test]
    fn another_player_moves_with_a_compact_packet() {
        let p = move_actor_absolute(7, (1.0, 64.0, -2.0), -45.0, 90.0, 180.0, true);
        let mut expected = vec![7u8, 1];
        for v in [1.0f32, 64.0, -2.0] {
            expected.extend_from_slice(&v.to_le_bytes());
        }
        // -45° = 315° -> 224 ; 90° -> 64 ; 180° -> 128
        expected.extend_from_slice(&[224, 64, 128]);
        assert_eq!(p, expected);
    }

    /// Paquet du serveur officiel 1.26.65, relevé par l'outil de capture (618 octets) : son
    /// début, jusqu'au nombre de données d'entité, et sa fin, après ces données. Le pseudo et
    /// l'identifiant d'appareil y sont remplacés par des valeurs neutres de même longueur.
    const OFFICIAL_HEAD: &[u8] = b"\x00\x40\x00\xde\xc0\x17\x5a\xb4\x02\x00\x00\x00\x00\x00\x00\x80\x0b\x54\x65\x6d\x6f\x69\x6e\x54\x65\x73\x74\x31\x01\x00\x00\x00\x00\x3f\x00\x00\x8e\x42\x00\x00\x00\x3f\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x0a\x50";
    const OFFICIAL_TAIL: &[u8] = b"\x00\x00\x01\x00\x00\x00\xf0\xff\xff\xff\x01\x00\x02\x05\x00\x3f\x01\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\xff\xff\x0f\x00\x3f\x00\x00\x00\xcd\xcc\x4c\x3d\x00\x00\x80\x3f\xcd\xcc\xcc\x3d\x00\x00\x20\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x30\x08\x00\x00\x00";

    #[test]
    fn add_player_is_laid_out_like_the_official_one() {
        let mut uuid = [0u8; 16];
        uuid.copy_from_slice(&OFFICIAL_HEAD[..16]);
        let ours = add_player(
            &uuid,
            "TemoinTest1",
            1,
            (0.5, 71.0, 0.5),
            0.0,
            0.0,
            0.0,
            5,
            super::super::REMOTE_PLAYER_FLAGS,
            (0, 0, 0),
            &[],
        );
        // Tout le début est identique, à l'octet près ; seul le nombre de données diffère
        // (le serveur officiel en envoie 80, trois suffisent)
        assert_eq!(&ours[..75], &OFFICIAL_HEAD[..75]);
        assert_eq!((ours[75], OFFICIAL_HEAD[75]), (3, 80));
        // Première donnée : numéro 0, variante 7, type 7 — comme dans le paquet officiel
        assert_eq!(&ours[76..79], &[0, 7, 7]);

        // Fin officielle : propriétés (0, 0), capacités, liens, octet nul, appareil, plateforme
        let t = OFFICIAL_TAIL;
        assert_eq!(&t[..2], &[0, 0]);
        assert_eq!(
            (t[10], t[11], t[12]),
            (1, 0, 2),
            "permissions, puis deux couches de 22 octets"
        );
        let after_layers = 13 + 2 * 22;
        assert_eq!(
            &t[after_layers..after_layers + 3],
            &[0, 0, 32],
            "liens, octet nul, longueur de l'identifiant d'appareil"
        );
        assert_eq!(&t[t.len() - 4..], &[8, 0, 0, 0]);
        // La nôtre suit le même ordre : une seule couche (la couche de base, identique à
        // l'officielle) et pas d'identifiant d'appareil
        let n = ours.len();
        let base_layer = &t[13 + 22..13 + 44];
        assert_eq!(&ours[n - 42..n - 40], &[0, 0], "propriétés");
        assert_eq!(&ours[n - 40..n - 32], &1i64.to_le_bytes());
        assert_eq!(
            &ours[n - 32..n - 29],
            &[1, 0, 1],
            "permissions, puis une couche"
        );
        assert_eq!(&ours[n - 29..n - 7], base_layer);
        assert_eq!(&ours[n - 7..], &[0, 0, 0, 8, 0, 0, 0]);
    }
}

#[cfg(test)]
mod sound_tests {
    /// PlaySound d'après la documentation de Mojang (PlaySoundPacketPayload) : nom, position
    /// (trois entiers compressés, en huitièmes de bloc), volume, hauteur, répétitions
    /// (compressé), portée ignorée, puis quatre champs facultatifs (poignée, position de
    /// lecture, délai, attache) : un octet nul chacun quand ils sont absents. Avant la 1.26.70,
    /// seuls les deux premiers. Un octet de trop ou de moins et le jeu se déconnecte (« read()
    /// overflow … packetId: 86 »).
    #[test]
    fn play_sound_has_the_documented_layout() {
        let name = "random.orb";
        let at = (1.0, 2.0, -1.0);
        let old = super::play_sound(name, at, 1.0, 1.0, false);
        let new = super::play_sound(name, at, 1.0, 1.0, true);
        let mut head = vec![name.len() as u8];
        head.extend_from_slice(name.as_bytes());
        head.extend_from_slice(&[16, 32, 15]); // 8, 16, -8 en entiers signés compressés
        head.extend_from_slice(&1.0f32.to_le_bytes());
        head.extend_from_slice(&1.0f32.to_le_bytes());
        head.extend_from_slice(&[0, 0]); // répétitions, portée
        assert_eq!(old, [head.clone(), vec![0, 0]].concat());
        assert_eq!(new, [head, vec![0, 0, 0, 0]].concat());
    }
}
