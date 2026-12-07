//! Demandes du jeu sur les inventaires : quel emplacement est visé, et quelles actions
//! (déplacer, échanger, jeter) sont permises. Les règles sont vérifiées ici, côté serveur.

/// Inventaire visé par une demande du jeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Player,
    Cursor,
    Armor,
    Offhand,
    /// Inventaire du bloc ouvert par le joueur (coffre, four…)
    Block,
    /// Résultat d'une création (menu créatif, fabrication) en attente d'être pris
    Created,
    /// Grille de fabrication
    Craft,
    /// Contenu du sac que vise la demande en cours
    Bundle,
}

/// Emplacement désigné par le jeu : (nom de conteneur du protocole, numéro).
/// Renvoie l'inventaire du serveur et l'indice dans celui-ci.
pub fn resolve(container_name: u8, slot: u8) -> Option<(Target, usize)> {
    let slot = slot as usize;
    match container_name {
        // barre d'objets, sac, ou les deux réunis : même inventaire côté serveur
        28 if slot < 9 => Some((Target::Player, slot)),
        29 if (9..36).contains(&slot) => Some((Target::Player, slot)),
        12 if slot < 36 => Some((Target::Player, slot)),
        59 if slot == 0 => Some((Target::Cursor, 0)),
        6 if slot < 4 => Some((Target::Armor, slot)),
        34 => Some((Target::Offhand, 0)),
        7 | 30 | 58 => Some((Target::Block, slot)),
        // Crafter : sa grille
        62 if slot < 9 => Some((Target::Block, slot)),
        // Selle et armure (ou tapis) d'une monture : mêmes numéros que son inventaire
        27 if slot < 2 => Some((Target::Block, slot)),
        // four : ingrédient, combustible, résultat
        25 => Some((Target::Block, 0)),
        24 => Some((Target::Block, 1)),
        26 => Some((Target::Block, 2)),
        60 => Some((Target::Created, 0)),
        13 if (28..=40).contains(&slot) => Some((Target::Craft, slot)),
        // Échange avec un villageois : les deux lots demandés (cases 4 et 5 de l'écran)
        47 if slot == 4 => Some((Target::Craft, 4)),
        48 if slot == 5 => Some((Target::Craft, 5)),
        // Ateliers (numéros de case de l'écran du jeu) : tailleur de pierre ; table
        // d'enchantement (objet, lapis) ; table de forgeron (objet, matière, modèle)
        53 if slot == 3 => Some((Target::Craft, 3)),
        22 if slot == 14 => Some((Target::Craft, 14)),
        23 if slot == 15 => Some((Target::Craft, 15)),
        3 if slot == 51 => Some((Target::Craft, 51)),
        4 if slot == 52 => Some((Target::Craft, 52)),
        61 if slot == 53 => Some((Target::Craft, 53)),
        // Enclume (objet, matière), meule (deux objets), métier à tisser (bannière, teinture, motif)
        0 if slot == 1 => Some((Target::Craft, 1)),
        1 if slot == 2 => Some((Target::Craft, 2)),
        50 if slot == 16 => Some((Target::Craft, 16)),
        51 if slot == 17 => Some((Target::Craft, 17)),
        41 if slot == 9 => Some((Target::Craft, 9)),
        42 if slot == 10 => Some((Target::Craft, 10)),
        43 if slot == 11 => Some((Target::Craft, 11)),
        // Table de cartographie : la carte, puis papier, carte vierge ou vitre
        55 if slot == 12 => Some((Target::Craft, 12)),
        56 if slot == 13 => Some((Target::Craft, 13)),
        // Sac : son contenu (64 cases au plus)
        63 if slot < 64 => Some((Target::Bundle, slot)),
        // Balise : la case du paiement
        8 if slot == 27 => Some((Target::Craft, 27)),
        // Alambic : ingrédient (case 0), flacons (1 à 3), poudre de blaze (4)
        9 if slot == 0 => Some((Target::Block, 0)),
        10 if (1..=3).contains(&slot) => Some((Target::Block, slot)),
        11 if slot == 4 => Some((Target::Block, 4)),
        _ => None,
    }
}

/// Nom de conteneur à annoncer au jeu pour un emplacement du serveur.
pub fn protocol_name(target: Target, slot: usize) -> u8 {
    match target {
        Target::Player if slot < 9 => 28,
        Target::Player => 29,
        Target::Cursor => 59,
        Target::Armor => 6,
        Target::Offhand => 34,
        Target::Block => 7,
        Target::Created => 60,
        Target::Bundle => 63,
        Target::Craft if slot == 4 => 47,
        Target::Craft if slot == 5 => 48,
        Target::Craft if slot == 3 => 53,
        Target::Craft if slot == 14 => 22,
        Target::Craft if slot == 15 => 23,
        Target::Craft if slot == 51 => 3,
        Target::Craft if slot == 52 => 4,
        Target::Craft if slot == 53 => 61,
        Target::Craft if slot == 1 => 0,
        Target::Craft if slot == 2 => 1,
        Target::Craft if slot == 16 => 50,
        Target::Craft if slot == 17 => 51,
        Target::Craft if slot == 9 => 41,
        Target::Craft if slot == 10 => 42,
        Target::Craft if slot == 11 => 43,
        Target::Craft if slot == 27 => 8,
        Target::Craft if slot == 12 => 55,
        Target::Craft if slot == 13 => 56,
        Target::Craft => 13,
    }
}

/// Une action demandée par le jeu sur les inventaires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Déplace `count` objets d'un emplacement vers un autre (prendre ou déposer)
    Move {
        count: u8,
        from: (Target, usize),
        to: (Target, usize),
    },
    Swap {
        a: (Target, usize),
        b: (Target, usize),
    },
    /// Jette ou détruit `count` objets
    Remove { count: u8, from: (Target, usize) },
}
