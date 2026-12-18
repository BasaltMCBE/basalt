//! Objets : registre, description d'une pile, inventaire, équipement.

use super::*;

// ---------------------------------------------------------------- Objets ----

/// Blocs sans propriétés que le serveur sait donner et poser : (nom, identifiant d'objet).
/// L'identifiant d'un bloc en tant qu'objet est son numéro historique (inférieur à 256).
pub const GIVABLE_BLOCKS: [(&str, i16); 7] = [
    ("stone", 1),
    ("grass_block", 2),
    ("dirt", 3),
    ("cobblestone", 4),
    ("oak_planks", 5),
    ("glass", 20),
    ("brick_block", 45),
];

/// Liste d'objets réduite aux blocs que le serveur sait donner. C'est le serveur qui
/// attribue les identifiants : le jeu s'y conforme.
pub fn item_registry_basic() -> Vec<u8> {
    let mut w = W::default();
    w.varu32(GIVABLE_BLOCKS.len() as u32);
    for (name, id) in GIVABLE_BLOCKS.iter() {
        w.string(&format!("minecraft:{}", name));
        w.i16(*id);
        w.bool(false); // pas un objet à composants
        w.vari32(0); // version : format historique
        w.0.extend_from_slice(&[0x0a, 0x00, 0x00]); // composants : aucun
    }
    w.0
}

/// Description d'une pile de blocs. Format 1.26.60 reconstitué à partir de l'objet vide
/// (8 octets nuls) et des trois refus successifs du jeu : identifiant sur 2 octets,
/// quantité sur 2 octets, variante (0 à 32767), numéro de pile absent, bloc, données.
pub fn block_item(w: &mut W, name: &str, id: i16, count: u16) {
    block_item_net(w, name, id, count, 0)
}

/// Même description, avec le numéro de pile attribué par le serveur (0 : aucun).
pub fn block_item_net(w: &mut W, name: &str, id: i16, count: u16, net_id: i32) {
    w.i16(id);
    w.0.extend_from_slice(&count.to_le_bytes());
    w.varu32(0); // variante de l'objet
    if net_id != 0 {
        w.bool(true);
        w.vari32(net_id);
    } else {
        w.bool(false); // numéro de pile : absent
    }
    w.varu32(block_hash(name)); // bloc correspondant (entier non signé, comme l'envoie le jeu)
    w.varu32(0); // données supplémentaires : aucune
}

/// Objet obtenu en cassant un bloc à la main, comme dans le jeu normal : l'herbe donne de la
/// terre ; la pierre, les pavés et les briques ne donnent rien sans pioche ; le verre se brise.
pub fn drop_for_block(block: u32) -> Option<i16> {
    let name = GIVABLE_BLOCKS
        .iter()
        .find(|(n, _)| block_hash(&format!("minecraft:{}", n)) == block)
        .map(|(n, _)| *n)?;
    match name {
        "grass_block" | "dirt" => Some(3),
        "oak_planks" => Some(5),
        _ => None,
    }
}

/// Identifiant réseau du bloc posé par un objet.
pub fn block_for_item(id: i16) -> Option<u32> {
    GIVABLE_BLOCKS
        .iter()
        .find(|(_, i)| *i == id)
        .map(|(n, _)| block_hash(&format!("minecraft:{}", n)))
}

pub const ID_MOB_EQUIPMENT: u32 = 31;
pub const ID_PLAYER_ACTION: u32 = 36;

/// Saute la description d'un objet (format 1.26.60 relevé dans les paquets du jeu).
pub(crate) fn skip_item(d: &[u8], pos: &mut usize) -> Option<()> {
    *pos = pos.checked_add(4)?; // identifiant et quantité
    read_varu32(d, pos)?; // variante
    match *d.get(*pos)? {
        0 => *pos += 1,
        1 => {
            *pos += 1;
            read_vari32(d, pos)?;
        }
        _ => return None,
    }
    read_vari32(d, pos)?; // bloc
    let len = read_varu32(d, pos)? as usize;
    if len > 65_536 {
        return None;
    }
    *pos = pos.checked_add(len)?;
    if *pos > d.len() {
        return None;
    }
    Some(())
}

/// MobEquipment : renvoie l'emplacement de la barre d'objets que le joueur a en main.
pub fn read_selected_slot(body: &[u8]) -> Option<u8> {
    let mut pos = 0;
    read_varu64(body, &mut pos)?;
    skip_item(body, &mut pos)?;
    let slot = *body.get(pos.checked_add(1)?)?;
    // (fenêtre : 0 = l'inventaire. Le jeu envoie aussi ce paquet pour la seconde main, 119,
    // avec son propre numéro de case : le prendre pour la barre changeait l'objet « en main »
    // côté serveur, et l'usure tombait sur la mauvaise case)
    let window = *body.get(pos.checked_add(2)?)?;
    if window == 0 && slot < 9 {
        Some(slot)
    } else {
        None
    }
}

#[cfg(test)]
mod item_tests {
    use super::*;

    #[test]
    fn packets_captured_from_the_game_are_understood() {
        // MobEquipment envoyé par le jeu 1.26.65 avec 64 pierres en main, emplacement 0
        let equip = [
            0x01, 0x01, 0x00, 0x40, 0x00, 0x00, 0x00, 0xa1, 0x9c, 0xc4, 0x81, 0x08, 0x0a, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0x00,
        ];
        assert_eq!(read_selected_slot(&equip), Some(0));
        assert_eq!(read_selected_slot(&[1, 2]), None);
        // Le même, pour la seconde main (fenêtre 119) : ce n'est pas un choix de case
        let mut off = equip;
        off[off.len() - 1] = 119;
        assert_eq!(read_selected_slot(&off), None);
    }

    #[test]
    fn our_item_matches_the_game_encoding() {
        // Les 12 premiers octets de notre pierre sont ceux que le jeu envoie lui-même
        let mut w = W::default();
        block_item(&mut w, "minecraft:stone", 1, 64);
        assert_eq!(
            &w.0[..11],
            &[0x01, 0x00, 0x40, 0x00, 0x00, 0x00, 0xa1, 0x9c, 0xc4, 0x81, 0x08]
        );
        assert_eq!(block_for_item(3), Some(block_hash("minecraft:dirt")));
        assert_eq!(block_for_item(999), None);
        assert_eq!(drop_for_block(block_hash("minecraft:grass_block")), Some(3));
        assert_eq!(drop_for_block(block_hash("minecraft:stone")), None);
        assert_eq!(drop_for_block(block_hash("minecraft:air")), None);
    }
}

// ------------------------------------------------------------ Inventaires ----

pub const ID_INTERACT: u32 = 33;
pub const ID_CONTAINER_OPEN: u32 = 46;
pub const ID_CONTAINER_CLOSE: u32 = 47;
/// PlayerEnchantOptions : les trois propositions de la table d'enchantement. Pour chacune :
/// (niveaux demandés, enchantements (identifiant, niveau), numéro que le jeu renvoie dans sa
/// demande de fabrication). Disposition des bibliothèques du protocole (BedrockProtocol,
/// gophertunnel), inchangée depuis la 1.16 : coût, cases visées, trois listes d'enchantements
/// (portés, tenus, propres à l'objet), nom affiché en runes, numéro.
pub const ID_PLAYER_ENCHANT_OPTIONS: u32 = 146;
pub fn player_enchant_options(options: &[(u32, Vec<(u8, u8)>, u32)]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(options.len() as u32);
    for (i, (cost, enchants, net_id)) in options.iter().enumerate() {
        w.varu32(*cost);
        w.i32(0); // cases d'équipement visées : aucune en particulier
        w.varu32(enchants.len() as u32);
        for (id, level) in enchants {
            w.u8(*id);
            w.u8(*level);
        }
        w.varu32(0);
        w.varu32(0);
        w.string(["basalt", "magma", "obsidian"][i % 3]);
        w.varu32(*net_id);
    }
    w.0
}

// (PlayerStartItemCooldown, paquet 142, le voile d'attente d'un objet dans la barre, n'est pas
// envoyé. Deux dispositions essayées font quitter la partie au jeu 1.26.65, « paquet 142
// incomplet » : nom + durée en entier variable (celle des bibliothèques du protocole), puis
// nom + durée sur quatre octets. Il manque donc des champs : attendre un relevé du serveur
// officiel, ne plus deviner.)
pub const ID_ITEM_STACK_REQUEST: u32 = 147;
pub const ID_ITEM_STACK_RESPONSE: u32 = 148;

/// Interact « ouvrir l'inventaire » (action 6).
pub fn read_open_inventory(body: &[u8]) -> bool {
    body.first() == Some(&6)
}

/// Ouvre l'écran d'inventaire du joueur (type de conteneur 0xff).
pub fn container_open_inventory(window: u8, unique_id: i64) -> Vec<u8> {
    let mut w = W::default();
    w.u8(window);
    w.u8(0xff);
    w.vari32(0);
    w.vari32(0);
    w.vari32(0);
    w.vari64(unique_id);
    w.0
}

/// ContainerOpen pour le contenu d'une entité (wagonnet à coffre : écran 0, à entonnoir : 8).
pub fn container_open_entity(window: u8, kind: u8, unique_id: i64) -> Vec<u8> {
    let mut w = W::default();
    w.u8(window);
    w.u8(kind);
    w.vari32(0);
    w.vari32(0);
    w.vari32(0);
    w.vari64(unique_id);
    w.0
}

/// Type d'écran de l'inventaire d'une monture (cheval, âne, mule, lama)
pub const SCREEN_HORSE: u8 = 12;

/// UpdateEquip : les cases d'équipement d'une monture (ce que chacune accepte). Sans lui, le
/// jeu n'affiche pas l'écran de la monture (et refuse ensuite d'ouvrir le sien). `slots` :
/// (numéro de case, objet montré, objets acceptés).
pub const ID_UPDATE_EQUIP: u32 = 81;
pub fn update_equip(
    window: u8,
    unique_id: i64,
    size: i32,
    slots: &[(i32, &str, Vec<&str>)],
) -> Vec<u8> {
    // `shown` : nom tel quel (« minecraft: » ajouté s'il manque)
    use crate::nbt::Tag;
    let full = |name: &str| {
        if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{}", name)
        }
    };
    let item = |name: &str| {
        Tag::compound(vec![
            ("Aux", Tag::Short(i16::MAX)),
            ("Name", Tag::string(&full(name))),
        ])
    };
    let list: Vec<Tag> = slots
        .iter()
        .map(|(slot, shown, accepted)| {
            Tag::compound(vec![
                (
                    "acceptedItems",
                    Tag::list_of(
                        accepted
                            .iter()
                            .map(|a| Tag::compound(vec![("slotItem", item(a))]))
                            .collect(),
                    ),
                ),
                ("item", item(shown)),
                ("slotNumber", Tag::Int(*slot)),
            ])
        })
        .collect();
    let mut w = W::default();
    w.u8(window);
    w.u8(SCREEN_HORSE);
    // Taille de l'inventaire de la monture (équipement + coffre). À 0, le jeu crée un
    // inventaire sans case et plante dès qu'on prend un objet, l'écran ouvert.
    w.vari32(size);
    w.vari64(unique_id);
    w.0.extend_from_slice(&crate::nbt::write_network(&Tag::compound(vec![(
        "slots",
        Tag::list_of(list),
    )])));
    w.0
}

/// Une offre d'un villageois : ce qu'il demande (un ou deux lots), ce qu'il donne, et combien
/// de fois avant de s'épuiser. `net_id` : le numéro que le jeu renvoie pour conclure l'échange.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeOffer {
    pub buy_a: (String, u8),
    pub buy_b: Option<(String, u8)>,
    pub sell: (String, u8),
    pub max_uses: i32,
    pub uses: i32,
    pub net_id: i32,
    /// Niveau qui la débloque (0 novice … 4 maître), expérience qu'elle rapporte au villageois
    pub tier: i32,
    pub trader_exp: i32,
}

/// UpdateTrade : ouvre l'écran d'échange d'un villageois avec ses offres. `tier` : son niveau
/// (0 novice … 4 maître). Disposition des bibliothèques du protocole (non relevée auprès du
/// serveur officiel) : fenêtre, type, taille, niveau, villageois, joueur, titre, deux
/// drapeaux, puis les offres au format NBT réseau.
pub const ID_UPDATE_TRADE: u32 = 80;
pub const SCREEN_TRADE: u8 = 15;
pub fn update_trade(
    window: u8,
    tier: i32,
    villager: i64,
    player: i64,
    title: &str,
    offers: &[TradeOffer],
) -> Vec<u8> {
    use crate::nbt::Tag;
    let item = |(name, count): &(String, u8)| {
        let full = if name.contains(':') {
            name.clone()
        } else {
            format!("minecraft:{}", name)
        };
        Tag::compound(vec![
            ("Count", Tag::Byte(*count as i8)),
            ("Damage", Tag::Short(0)),
            ("Name", Tag::string(&full)),
            ("WasPickedUp", Tag::Byte(0)),
        ])
    };
    let recipes: Vec<Tag> = offers
        .iter()
        .map(|o| {
            let mut fields = vec![("buyA", item(&o.buy_a))];
            if let Some(b) = &o.buy_b {
                fields.push(("buyB", item(b)));
            }
            fields.extend([
                ("sell", item(&o.sell)),
                ("buyCountA", Tag::Int(o.buy_a.1 as i32)),
                (
                    "buyCountB",
                    Tag::Int(o.buy_b.as_ref().map(|b| b.1 as i32).unwrap_or(0)),
                ),
                ("demand", Tag::Int(0)),
                ("maxUses", Tag::Int(o.max_uses)),
                ("netId", Tag::Int(o.net_id)),
                ("priceMultiplierA", Tag::Float(0.0)),
                ("priceMultiplierB", Tag::Float(0.0)),
                ("rewardExp", Tag::Byte(0)),
                ("tier", Tag::Int(o.tier)),
                ("traderExp", Tag::Int(o.trader_exp)),
                ("uses", Tag::Int(o.uses)),
            ]);
            Tag::compound(fields)
        })
        .collect();
    // Expérience demandée pour chaque niveau (celle du jeu)
    let tiers: Vec<Tag> = [0, 10, 70, 150, 250]
        .iter()
        .enumerate()
        .map(|(i, xp)| Tag::compound(vec![(["0", "1", "2", "3", "4"][i], Tag::Int(*xp))]))
        .collect();
    let mut w = W::default();
    w.u8(window);
    w.u8(SCREEN_TRADE);
    w.vari32(0);
    w.vari32(tier);
    w.vari64(villager);
    w.vari64(player);
    w.string(title);
    w.bool(true); // nouvel écran d'échange
                  // Échanges « d'économie » : ceux des villageois à métier (niveaux, expérience, réassort).
                  // À faux, le jeu les traite comme ceux d'un marchand sans niveau : barre d'expérience
                  // pleine et offres en rouge.
    w.bool(true);
    w.0.extend_from_slice(&crate::nbt::write_network(&Tag::compound(vec![
        ("Recipes", Tag::list_of(recipes)),
        ("TierExpRequirements", Tag::list_of(tiers)),
    ])));
    w.0
}

/// MobArmorEquipment : ce que porte une créature (tête, torse, jambes, pieds, corps) ; seul
/// le corps sert ici (armure du cheval, tapis du lama). `body` : (objet, quantité).
pub const ID_MOB_ARMOR_EQUIPMENT: u32 = 32;
pub fn mob_armor(runtime_id: i64, body: Option<(i16, u8)>) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id as u64);
    for _ in 0..4 {
        item_stack(&mut w, 0, 0, 0, 0);
    }
    match body {
        Some((id, count)) => item_stack(&mut w, id, count, 0, 0),
        None => item_stack(&mut w, 0, 0, 0, 0),
    }
    w.0
}

/// MobArmorEquipment d'un joueur : casque, plastron, jambières, bottes (objet, quantité ; 0 : rien).
pub fn player_armor(runtime_id: i64, pieces: [(i16, u8, u16); 4]) -> Vec<u8> {
    let mut w = W::default();
    w.varu64(runtime_id as u64);
    // (la variante porte l'ornement de la pièce : il se voit aussi chez les autres joueurs)
    for (id, count, meta) in pieces {
        item_stack_full(&mut w, id, count, 0, 0, meta, 0, 0);
    }
    item_stack(&mut w, 0, 0, 0, 0); // corps (réservé aux montures)
    w.0
}

pub const ID_CONTAINER_SET_DATA: u32 = 51;

/// Ouvre l'écran d'un bloc (coffre, four, établi…) situé en `pos`.
pub fn container_open_block(window: u8, kind: u8, pos: (i32, i32, i32)) -> Vec<u8> {
    let mut w = W::default();
    w.u8(window);
    w.u8(kind);
    w.vari32(pos.0);
    w.vari32(pos.1);
    w.vari32(pos.2);
    w.vari64(-1);
    w.0
}

/// Jauge d'un écran (flamme et flèche du four) : (fenêtre, propriété, valeur).
pub fn container_set_data(window: u8, property: i32, value: i32) -> Vec<u8> {
    let mut w = W::default();
    w.u8(window);
    w.vari32(property);
    w.vari32(value);
    w.0
}

pub fn container_close(window: u8, kind: u8, server_initiated: bool) -> Vec<u8> {
    vec![window, kind, server_initiated as u8]
}

/// Lit ContainerClose envoyé par le jeu : (fenêtre, type).
pub fn read_container_close(body: &[u8]) -> Option<(u8, u8)> {
    Some((*body.first()?, *body.get(1)?))
}

/// Emplacement cité dans une demande : (nom de conteneur, numéro, numéro de pile annoncé).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotRef {
    pub container: u8,
    pub slot: u8,
    pub net_id: i32,
    /// Identifiant dynamique (le numéro d'un sac, conteneur 63)
    pub dynamic: Option<u32>,
}

/// Action d'une demande de déplacement d'objets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StackAction {
    Take {
        count: u8,
        from: SlotRef,
        to: SlotRef,
    },
    Place {
        count: u8,
        from: SlotRef,
        to: SlotRef,
    },
    Swap {
        a: SlotRef,
        b: SlotRef,
    },
    Drop {
        count: u8,
        from: SlotRef,
    },
    Destroy {
        count: u8,
        from: SlotRef,
    },
    /// Prise d'un objet dans le menu créatif (numéro de l'objet dans ce menu)
    CraftCreative {
        creative_id: u32,
    },
    /// Fabrication d'une recette (numéro de la recette dans la liste envoyée au jeu)
    CraftRecipe {
        recipe: u32,
        times: u8,
    },
    /// Résultat annoncé par le jeu pour la création précédente (voir `StackRequest::created`)
    Results,
    /// Paiement d'une balise : les effets choisis (0 : aucun)
    Beacon {
        primary: i32,
        secondary: i32,
    },
    /// Action que le serveur ne gère pas encore (fabrication, etc.)
    Unsupported(u8),
}

/// Numéro de recette donné au travail de la meule (qui n'en a pas : tout dépend des cases).
pub const GRINDSTONE_RECIPE: u32 = u32::MAX;
/// … au travail de l'enclume, et à celui d'une enclume où un nom a été tapé.
pub const ANVIL_RECIPE: u32 = u32::MAX - 1;
pub const ANVIL_RENAME: u32 = u32::MAX - 2;
/// … au métier à tisser : ce numéro moins celui du dessin choisi (voir `item::banner`).
pub const LOOM_RECIPE: u32 = u32::MAX - 100;

#[derive(Debug, Clone, PartialEq)]
pub struct StackRequest {
    pub id: i32,
    pub actions: Vec<StackAction>,
    /// Nom de l'objet que le jeu annonce avoir créé
    pub created: Option<String>,
    /// Quantité annoncée pour cet objet
    pub created_count: u16,
    /// Variante de l'objet créé (la couleur d'un lit)
    pub created_meta: u16,
    /// Textes tapés par le joueur (le nom donné à l'enclume)
    pub texts: Vec<String>,
    /// Enchantements de l'objet créé, d'après ses données (un livre enchanté du menu
    /// créatif) ; voir `item::Ench`
    pub created_ench: u64,
}

fn read_slot_ref(d: &[u8], pos: &mut usize) -> Option<SlotRef> {
    let container = *d.get(*pos)?;
    *pos += 1;
    let dynamic = match *d.get(*pos)? {
        0 => {
            *pos += 1;
            None
        }
        1 => {
            // identifiant dynamique présent
            let b = d.get(*pos + 1..pos.checked_add(5)?)?;
            *pos += 5;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        _ => return None,
    };
    let slot = *d.get(*pos)?;
    *pos += 1;
    // Numéro de pile : entier de 4 octets (relevé dans les demandes du jeu 1.26.65)
    let b = d.get(*pos..pos.checked_add(4)?)?;
    let net_id = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    *pos += 4;
    Some(SlotRef {
        container,
        slot,
        net_id,
        dynamic,
    })
}

/// Lit ItemStackRequest. Limites strictes : au plus 16 demandes de 64 actions. Dès qu'une
/// action inconnue est rencontrée, la lecture de la demande s'arrête (sa taille est inconnue).
pub fn read_stack_requests(body: &[u8]) -> Option<Vec<StackRequest>> {
    let mut pos = 0;
    let count = read_varu32(body, &mut pos)? as usize;
    // « Tout ramasser » (double-clic) envoie une demande par pile : jusqu'à 27 pour un coffre,
    // 54 pour un double coffre, plus l'inventaire
    if count > 128 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id = read_vari32(body, &mut pos)?;
        let n = read_varu32(body, &mut pos)? as usize;
        if n > 64 {
            return None;
        }
        let mut actions = Vec::with_capacity(n);
        let mut complete = true;
        let mut created = None;
        let mut created_count = 0u16;
        let mut created_meta = 0u16;
        let mut created_ench = 0u64;
        for _ in 0..n {
            // Chaque action commence par son rang dans la liste des variantes, puis son type
            read_varu32(body, &mut pos)?;
            let kind = *body.get(pos)?;
            pos += 1;
            let action = match kind {
                0 | 1 => {
                    let count = *body.get(pos)?;
                    pos += 1;
                    let from = read_slot_ref(body, &mut pos)?;
                    let to = read_slot_ref(body, &mut pos)?;
                    if kind == 0 {
                        StackAction::Take { count, from, to }
                    } else {
                        StackAction::Place { count, from, to }
                    }
                }
                2 => {
                    let a = read_slot_ref(body, &mut pos)?;
                    let b = read_slot_ref(body, &mut pos)?;
                    StackAction::Swap { a, b }
                }
                3 => {
                    let count = *body.get(pos)?;
                    pos += 1;
                    let from = read_slot_ref(body, &mut pos)?;
                    pos += 1; // « au hasard »
                    StackAction::Drop { count, from }
                }
                4 | 5 => {
                    let count = *body.get(pos)?;
                    pos += 1;
                    let from = read_slot_ref(body, &mut pos)?;
                    StackAction::Destroy { count, from }
                }
                10 => {
                    // Balise (BedrockProtocol, BeaconPaymentStackRequestAction) : deux effets
                    let primary = read_vari32(body, &mut pos)?;
                    let secondary = read_vari32(body, &mut pos)?;
                    StackAction::Beacon { primary, secondary }
                }
                12 => {
                    let recipe = read_varu32(body, &mut pos)?;
                    let times = *body.get(pos)?; // nombre de fabrications d'affilée
                    pos += 1;
                    StackAction::CraftRecipe { recipe, times }
                }
                15 => {
                    // Recette avec texte : l'enclume, et aussi la table de cartographie
                    // (qui renomme une carte). Relevé du jeu 1.26.65 : numéro de recette (nul), puis le rang,
                    // sur quatre octets, du nom tapé parmi les textes de la demande.
                    read_varu32(body, &mut pos)?;
                    pos = pos.checked_add(4)?;
                    StackAction::CraftRecipe {
                        recipe: ANVIL_RECIPE,
                        times: 1,
                    }
                }
                17 => {
                    // Métier à tisser. Relevé du jeu 1.26.65 : le code du dessin (« flw »),
                    // puis le nombre de fabrications.
                    let len = read_varu32(body, &mut pos)? as usize;
                    let code = std::str::from_utf8(body.get(pos..pos.checked_add(len)?)?).ok()?;
                    pos += len;
                    let times = *body.get(pos)?;
                    pos += 1;
                    // (dessin inconnu : numéro 0, que le métier refusera)
                    StackAction::CraftRecipe {
                        recipe: LOOM_RECIPE
                            - crate::item::banner::index_of(code).unwrap_or(0) as u32,
                        times,
                    }
                }
                16 => {
                    // Meule. Relevé du jeu 1.26.65 : un entier de quatre octets (le numéro de
                    // la pile posée), le nombre de fabrications, puis le coût (entier variable).
                    pos = pos.checked_add(4)?;
                    let times = *body.get(pos)?;
                    pos += 1;
                    read_vari32(body, &mut pos)?;
                    StackAction::CraftRecipe {
                        recipe: GRINDSTONE_RECIPE,
                        times,
                    }
                }
                14 => {
                    let creative_id = read_varu32(body, &mut pos)?;
                    pos += 1; // nombre de créations
                    StackAction::CraftCreative { creative_id }
                }
                20 => {
                    // Résultats annoncés : un objet désigné par son nom. Relevé du jeu 1.26.65 :
                    // [nombre][2 octets][nom][entier][quantité sur 2 octets][bloc][données][créations]
                    if read_varu32(body, &mut pos)? != 1 {
                        return None;
                    }
                    let mut name = None;
                    for skip in 0..5 {
                        let mut p = pos + skip;
                        let len = match read_varu32(body, &mut p) {
                            Some(l) if (3..=120).contains(&l) => l as usize,
                            _ => continue,
                        };
                        match body.get(p..p + len) {
                            Some(text)
                                if text.contains(&b':')
                                    && text.iter().all(|b| {
                                        b.is_ascii_lowercase()
                                            || b.is_ascii_digit()
                                            || matches!(b, b':' | b'_' | b'.')
                                    }) =>
                            {
                                name = Some(String::from_utf8_lossy(text).to_string());
                                pos = p + len;
                                break;
                            }
                            _ => {}
                        }
                    }
                    created = Some(name?);
                    // (entier signé en zigzag : le rose, 6, s'écrit 12)
                    created_meta = read_vari32(body, &mut pos)?.clamp(0, 32767) as u16;
                    let q = body.get(pos..pos.checked_add(2)?)?;
                    created_count = u16::from_le_bytes([q[0], q[1]]);
                    pos += 2;
                    // Un bloc (coffre, escalier…) : le jeu annonce ici l'état du bloc, pas une
                    // variante de l'objet. Gardé, il empêchait ces blocs de s'empiler avec les
                    // mêmes venus d'ailleurs (un coffre « 2 » contre un coffre « 0 »).
                    if read_varu32(body, &mut pos)? != 0 {
                        created_meta = 0;
                    }
                    let extra = read_varu32(body, &mut pos)? as usize;
                    // Données de l'objet : marqueur -1, version, puis un document NBT où la
                    // liste « ench » porte les enchantements (identifiant, niveau)
                    if let Some(data) = body
                        .get(pos..pos.checked_add(extra)?)
                        .filter(|d| d.len() > 3 && d[0] == 0xff && d[1] == 0xff)
                    {
                        let mut at = 0;
                        if let Some(doc) = crate::nbt::read_le(&data[3..], &mut at) {
                            let mut ench = crate::item::Ench(0);
                            for e in doc
                                .get("ench")
                                .and_then(|t| t.as_list())
                                .unwrap_or(&[])
                                .iter()
                                .take(crate::item::Ench::MAX)
                            {
                                if let (Some(id @ 0..=125), Some(level @ 1..=31)) = (
                                    e.get("id").and_then(|t| t.as_i64()),
                                    e.get("lvl").and_then(|t| t.as_i64()),
                                ) {
                                    // (jamais au-dessus du niveau que le jeu permet)
                                    let top = crate::item::enchant::ENCHANTS
                                        .iter()
                                        .find(|k| k.0 == id as u8)
                                        .map(|k| k.2);
                                    if let Some(top) = top {
                                        ench = ench.with(id as u8, (level as u8).min(top));
                                    }
                                }
                            }
                            created_ench = ench.0;
                        }
                    }
                    pos = pos.checked_add(extra)?.checked_add(1)?;
                    if pos > body.len() {
                        return None;
                    }
                    StackAction::Results
                }
                other => {
                    complete = false;
                    StackAction::Unsupported(other)
                }
            };
            actions.push(action);
            if !complete {
                break;
            }
        }
        out.push(StackRequest {
            id,
            actions,
            created,
            created_count,
            created_meta,
            texts: Vec::new(),
            created_ench,
        });
        if !complete {
            return Some(out); // la suite du paquet n'est plus lisible
        }
        // textes à filtrer, puis leur origine
        let strings = read_varu32(body, &mut pos)? as usize;
        if strings > 16 {
            return None;
        }
        // (un texte dans une demande d'enclume : l'objet y est renommé)
        if strings > 0 {
            if let Some(last) = out.last_mut() {
                for a in last.actions.iter_mut() {
                    if *a
                        == (StackAction::CraftRecipe {
                            recipe: ANVIL_RECIPE,
                            times: 1,
                        })
                    {
                        *a = StackAction::CraftRecipe {
                            recipe: ANVIL_RENAME,
                            times: 1,
                        };
                    }
                }
            }
        }
        for _ in 0..strings {
            let len = read_varu32(body, &mut pos)? as usize;
            let text = body.get(pos..pos.checked_add(len)?)?;
            if let Some(last) = out.last_mut() {
                last.texts
                    .push(String::from_utf8_lossy(&text[..text.len().min(256)]).to_string());
            }
            pos += len;
        }
        pos = pos.checked_add(4)?;
        if pos > body.len() {
            return None;
        }
    }
    Some(out)
}

/// Réponse à une demande : `changed` liste les emplacements modifiés sous la forme
/// (nom de conteneur, numéro, quantité, numéro de pile, usure, nom propre). None : demande refusée.
pub fn item_stack_response(
    request: i32,
    changed: Option<&[(u8, u8, u8, i32, u16, u32)]>,
) -> Vec<u8> {
    item_stack_response_in(request, changed, None)
}

/// Idem, quand la demande touchait un sac : le conteneur 63 porte son numéro.
pub fn item_stack_response_in(
    request: i32,
    changed: Option<&[(u8, u8, u8, i32, u16, u32)]>,
    bundle: Option<u32>,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(1); // une réponse
    let slots = match changed {
        Some(s) => s,
        None => {
            w.u8(1); // erreur
            w.vari32(request);
            w.bool(false);
            return w.0;
        }
    };
    w.u8(0); // succès
    w.vari32(request);
    w.bool(true);
    // un groupe par conteneur
    let mut names: Vec<u8> = slots.iter().map(|s| s.0).collect();
    names.sort_unstable();
    names.dedup();
    w.varu32(names.len() as u32);
    for name in names {
        w.u8(name);
        match bundle.filter(|_| name == BUNDLE_CONTAINER) {
            Some(id) => {
                w.bool(true);
                w.u32(id);
            }
            None => w.bool(false), // identifiant dynamique : absent
        }
        let group: Vec<&(u8, u8, u8, i32, u16, u32)> =
            slots.iter().filter(|s| s.0 == name).collect();
        w.varu32(group.len() as u32);
        for (_, slot, count, net_id, damage, label) in group {
            w.u8(*slot); // emplacement demandé
            w.u8(*slot);
            w.u8(*count);
            if *count > 0 {
                w.bool(true);
                w.vari32(*net_id);
            } else {
                w.bool(false);
            }
            // Nom propre à l'objet (renommé à l'enclume) : comme l'usure, le jeu affiche ce
            // que dit la réponse
            let custom = if *count > 0 {
                crate::item::label::get(*label)
                    .map(|l| l.0)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            w.string(&custom);
            w.bool(false); // version filtrée : absente
                           // Usure de l'objet : le jeu l'affiche telle quelle après la réponse (zéro lui
                           // ferait croire l'objet neuf, et l'enclume ne proposerait plus de le réparer)
            w.vari32(if *count > 0 { *damage as i32 } else { 0 });
        }
    }
    w.0
}

#[cfg(test)]
mod inventory_tests {
    use super::*;

    fn slot(w: &mut W, container: u8, slot: u8, net_id: i32) {
        w.u8(container);
        w.bool(false);
        w.u8(slot);
        w.0.extend_from_slice(&net_id.to_le_bytes());
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn requests_captured_from_the_game_are_understood() {
        // Prendre 4 objets de la barre (emplacement 0, pile n° 6) vers le curseur
        let take = read_stack_requests(&hex("0155010000041c0000060000003b00000000000000ffffffff"))
            .unwrap();
        assert_eq!(take[0].id, -43);
        assert_eq!(
            take[0].actions,
            vec![StackAction::Take {
                count: 4,
                from: SlotRef {
                    container: 28,
                    slot: 0,
                    net_id: 6,
                    dynamic: None
                },
                to: SlotRef {
                    container: 59,
                    slot: 0,
                    net_id: 0,
                    dynamic: None
                }
            }]
        );
        // Les déposer dans l'emplacement 3 de la barre
        let place = read_stack_requests(&hex("0159010101043b0000d5ffffff1c00030000000000ffffffff"))
            .unwrap();
        assert_eq!(place[0].id, -45);
        assert_eq!(
            place[0].actions,
            vec![StackAction::Place {
                count: 4,
                from: SlotRef {
                    container: 59,
                    slot: 0,
                    net_id: -43,
                    dynamic: None
                },
                to: SlotRef {
                    container: 28,
                    slot: 3,
                    net_id: 0,
                    dynamic: None
                }
            }]
        );
    }

    #[test]
    fn stack_requests_are_read_with_limits() {
        let mut w = W::default();
        w.varu32(1);
        w.vari32(-5);
        w.varu32(2);
        w.varu32(0);
        w.u8(0); // prendre 32 de la barre vers le curseur
        w.u8(32);
        slot(&mut w, 28, 0, 7);
        slot(&mut w, 59, 0, 0);
        w.varu32(3);
        w.u8(3); // jeter 1
        w.u8(1);
        slot(&mut w, 59, 0, 8);
        w.bool(false);
        w.varu32(0);
        w.0.extend_from_slice(&0i32.to_le_bytes());
        let reqs = read_stack_requests(&w.0).unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].id, -5);
        assert_eq!(
            reqs[0].actions[0],
            StackAction::Take {
                count: 32,
                from: SlotRef {
                    container: 28,
                    slot: 0,
                    net_id: 7,
                    dynamic: None
                },
                to: SlotRef {
                    container: 59,
                    slot: 0,
                    net_id: 0,
                    dynamic: None
                }
            }
        );
        assert!(matches!(
            reqs[0].actions[1],
            StackAction::Drop { count: 1, .. }
        ));
        // action inconnue : signalée, sans lire plus loin
        let unknown = [1u8, 2, 1, 8, 19, 9, 9, 9];
        let reqs = read_stack_requests(&unknown).unwrap();
        assert_eq!(reqs[0].actions, vec![StackAction::Unsupported(19)]);
        // Le métier à tisser (début d'une demande relevée) : le dessin « flw », une fois
        let hex = "01910d010f1103666c7701";
        let loom: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .chain([0, 0xff, 0xff, 0xff, 0xff])
            .collect();
        let reqs = read_stack_requests(&loom).unwrap();
        let flow = crate::item::banner::index_of("flw").unwrap() as u32;
        assert_eq!(
            reqs[0].actions,
            vec![StackAction::CraftRecipe {
                recipe: LOOM_RECIPE - flow,
                times: 1
            }]
        );
        // La meule, telle que le jeu 1.26.65 la demande (relevé ; les douze derniers octets,
        // coupés dans le journal, suivent la forme des autres prises)
        let hex = "019105040e10b9feffff01001214010101176d696e6563726166743a6469616d6f6e645f73776f7264000100002dffff010a000003060044616d61676500000000030a00526570616972436f73740000000000000000000000000001050501320010030000000000013c0032b7feffff3b0000000000000000ffffffff";
        let grind: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let reqs = read_stack_requests(&grind).unwrap();
        assert_eq!(
            reqs[0].actions[0],
            StackAction::CraftRecipe {
                recipe: GRINDSTONE_RECIPE,
                times: 1
            }
        );
        assert_eq!(reqs[0].actions[1], StackAction::Results);
        assert_eq!(reqs[0].created.as_deref(), Some("minecraft:diamond_sword"));
        assert_eq!(
            reqs[0].actions[2],
            StackAction::Destroy {
                count: 1,
                from: SlotRef {
                    container: 50,
                    slot: 16,
                    net_id: 3,
                    dynamic: None
                }
            }
        );
        assert!(matches!(
            reqs[0].actions[3],
            StackAction::Take {
                count: 1,
                from: SlotRef {
                    container: 60,
                    slot: 50,
                    ..
                },
                ..
            }
        ));
        // Un coffre pris au menu créatif (relevé entier) : l'état du bloc n'est pas une variante
        let hex = "01ed0b030c0ec40b0112140101010f6d696e6563726166743a63686573740401008e8695e40b0a00000000000000000000010000403c003209fdffff3b00000000000000ffffffff";
        let chest: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let reqs = read_stack_requests(&chest).unwrap();
        assert_eq!(
            (
                reqs[0].created.as_deref(),
                reqs[0].created_meta,
                reqs[0].created_count
            ),
            (Some("minecraft:chest"), 0, 1)
        );
        // Un livre enchanté pris au menu créatif (relevé entier) : tranchant II
        let hex = "01cd07030c0e9c0d011214010101186d696e6563726166743a656e6368616e7465645f626f6f6b000100002bffff010a0000090400656e63680a01000000020200696409000203006c766c020000000000000000000000010000013c003219feffff3b00000000000000ffffffff";
        let book: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let reqs = read_stack_requests(&book).unwrap();
        assert_eq!(reqs[0].created.as_deref(), Some("minecraft:enchanted_book"));
        assert_eq!(crate::item::Ench(reqs[0].created_ench).list(), vec![(9, 2)]);
        // L'enclume où l'on tape « Salut » (relevé entier du jeu 1.26.65)
        let hex = "01b105030d0f0000000000050501000001030000000101013c0032a7feffff0c000200000000010553616c757403000000";
        let anvil: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let reqs = read_stack_requests(&anvil).unwrap();
        assert_eq!(
            reqs[0].actions[0],
            StackAction::CraftRecipe {
                recipe: ANVIL_RENAME,
                times: 1
            }
        );
        assert_eq!(reqs[0].texts, vec!["Salut".to_string()]);
        assert_eq!(
            reqs[0].actions[1],
            StackAction::Destroy {
                count: 1,
                from: SlotRef {
                    container: 0,
                    slot: 1,
                    net_id: 3,
                    dynamic: None
                }
            }
        );
        assert!(matches!(
            reqs[0].actions[2],
            StackAction::Place {
                count: 1,
                to: SlotRef {
                    container: 12,
                    slot: 2,
                    ..
                },
                ..
            }
        ));
        // trop de demandes, paquet tronqué
        assert_eq!(read_stack_requests(&[200, 1]), None);
        assert_eq!(read_stack_requests(&[1, 2, 1, 0, 0, 5]), None);
        assert_eq!(read_stack_requests(&[]), None);
    }

    #[test]
    fn responses_group_slots_by_container() {
        let ok = item_stack_response(
            3,
            Some(&[
                (28, 0, 32, 9, 0, 0),
                (59, 0, 32, 10, 0, 0),
                (28, 4, 0, 0, 0, 0),
            ]),
        );
        // 1 réponse, succès, demande 3 (zigzag 6), conteneurs présents, 2 groupes
        assert_eq!(&ok[..5], &[1, 0, 6, 1, 2]);
        let refused = item_stack_response(3, None);
        assert_eq!(refused, vec![1, 1, 6, 0]);
    }
}

// ------------------------------------------------ Utilisation d'un objet ----

pub const ID_INVENTORY_TRANSACTION: u32 = 30;

fn use_item_at(body: &[u8], mut pos: usize, slots_flag: bool) -> Option<BlockUse> {
    let legacy = read_vari32(body, &mut pos)?;
    let has_slots = if slots_flag {
        let b = *body.get(pos)?;
        pos += 1;
        if b > 1 {
            return None;
        }
        b == 1
    } else {
        legacy != 0
    };
    if has_slots {
        let n = read_varu32(body, &mut pos)? as usize;
        if n > 64 {
            return None;
        }
        for _ in 0..n {
            pos += 1;
            let m = read_varu32(body, &mut pos)? as usize;
            pos = pos.checked_add(m)?;
        }
    }
    if read_varu32(body, &mut pos)? != 2 {
        return None; // autre chose qu'une utilisation d'objet
    }
    let actions = read_varu32(body, &mut pos)? as usize;
    if actions > 16 {
        return None;
    }
    for _ in 0..actions {
        match read_varu32(body, &mut pos)? {
            0 | 99999 => pos += 1,
            2 => {
                read_varu32(body, &mut pos)?;
            }
            1 | 3 => {}
            _ => return None,
        }
        read_varu32(body, &mut pos)?;
        skip_item(body, &mut pos)?;
        skip_item(body, &mut pos)?;
    }
    let action = read_vari32(body, &mut pos)?;
    let trigger = *body.get(pos)?;
    pos += 1;
    let x = read_vari32(body, &mut pos)?;
    let y = read_vari32(body, &mut pos)?;
    let z = read_vari32(body, &mut pos)?;
    let face = *body.get(pos)?;
    if !(0..=3).contains(&action) || trigger > 2 || face > 5 || !(-64..=319).contains(&y) {
        return None;
    }
    // La transaction se termine par : point cliqué (3 nombres), bloc visé (entier variable),
    // puis deux octets. On lit donc le point cliqué en partant de la fin.
    let click = (|| {
        let last = body.len().checked_sub(3)?;
        if last < pos || body[last] & 0x80 != 0 {
            return None;
        }
        let mut start = last;
        while start > pos && last - start < 4 && body[start - 1] & 0x80 != 0 {
            start -= 1;
        }
        let at = start.checked_sub(12).filter(|a| *a > pos)?;
        let f = |p: usize| {
            body.get(p..p + 4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        clean_click((f(at)?, f(at + 4)?, f(at + 8)?))
    })()
    .unwrap_or((0.5, 0.5, 0.5));
    Some(BlockUse {
        action,
        pos: (x, y, z),
        face,
        click,
    })
}

/// Point cliqué plausible (entre 0 et 1), sinon rien.
fn clean_click(c: (f32, f32, f32)) -> Option<(f32, f32, f32)> {
    let ok = |v: f32| v.is_finite() && (-0.01..=1.01).contains(&v);
    if ok(c.0) && ok(c.1) && ok(c.2) {
        Some((
            c.0.clamp(0.0, 1.0),
            c.1.clamp(0.0, 1.0),
            c.2.clamp(0.0, 1.0),
        ))
    } else {
        None
    }
}

/// Lit InventoryTransaction « utilisation d'un objet » : bloc visé, face et type de geste.
/// La documentation ne dit pas si un octet de présence précède la liste d'emplacements :
/// les deux lectures sont essayées, et le résultat est contrôlé (geste, face, hauteur).
pub fn read_use_item(body: &[u8]) -> Option<BlockUse> {
    use_item_at(body, 0, false).or_else(|| use_item_at(body, 0, true))
}

/// Lecture de secours : quand le début de la transaction contient des objets dont la
/// disposition n'est pas connue, on cherche la fin du paquet, dont le format est fixe
/// (geste, bloc, face, emplacement, main, objet tenu, deux positions, bloc visé, deux
/// octets). Une position de départ n'est retenue que si la lecture tombe exactement
/// sur la fin du paquet et si la position du joueur annoncée est proche de `player`.
pub fn read_use_item_scan(body: &[u8], player: (f32, f32, f32)) -> Option<BlockUse> {
    scan_use_item(body, player, 0, true)
}

/// Même recherche dans un paquet de mouvement (PlayerAuthInput), où le geste est suivi
/// d'autres données : la lecture n'a pas à tomber sur la fin du paquet. La position du
/// joueur écrite dans le geste reste exigée, ce qui écarte les fausses correspondances.
pub fn read_use_item_in_input(body: &[u8], player: (f32, f32, f32)) -> Option<BlockUse> {
    scan_use_item(body, player, 32, false)
}

fn scan_use_item(
    body: &[u8],
    player: (f32, f32, f32),
    from: usize,
    must_end: bool,
) -> Option<BlockUse> {
    let f32_at = |at: usize| -> Option<f32> {
        body.get(at..at + 4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    for start in from..body.len().saturating_sub(30) {
        let mut pos = start;
        let attempt = (|| -> Option<BlockUse> {
            let action = read_vari32(body, &mut pos)?;
            let trigger = *body.get(pos)?;
            pos += 1;
            let x = read_vari32(body, &mut pos)?;
            let y = read_vari32(body, &mut pos)?;
            let z = read_vari32(body, &mut pos)?;
            let face = *body.get(pos)?;
            pos += 1;
            if !(0..=3).contains(&action) || trigger > 2 || face > 5 || !(-64..=319).contains(&y) {
                return None;
            }
            let slot = read_vari32(body, &mut pos)?;
            let hand = *body.get(pos)?;
            pos += 1;
            if !(0..9).contains(&slot) || hand > 1 {
                return None;
            }
            skip_item(body, &mut pos)?;
            let (px, py, pz) = (f32_at(pos)?, f32_at(pos + 4)?, f32_at(pos + 8)?);
            let click = clean_click((f32_at(pos + 12)?, f32_at(pos + 16)?, f32_at(pos + 20)?))
                .unwrap_or((0.5, 0.5, 0.5));
            pos += 24; // position du joueur, puis point cliqué
            read_varu32(body, &mut pos)?; // bloc visé
            let (prediction, cooldown) = (*body.get(pos)?, *body.get(pos + 1)?);
            pos += 2;
            if (must_end && pos != body.len()) || pos > body.len() || prediction > 1 || cooldown > 1
            {
                return None;
            }
            let near = (px - player.0).abs() < 3.0
                && (py - player.1).abs() < 3.0
                && (pz - player.2).abs() < 3.0;
            let reach = (x as f32 - px).abs() < 9.0
                && (y as f32 - py).abs() < 9.0
                && (z as f32 - pz).abs() < 9.0;
            if !near || !reach {
                return None;
            }
            Some(BlockUse {
                action,
                pos: (x, y, z),
                face,
                click,
            })
        })();
        if attempt.is_some() {
            return attempt;
        }
    }
    None
}

/// Position où se pose un bloc quand on clique sur la face `face` du bloc `pos`.
pub fn place_target(pos: (i32, i32, i32), face: u8) -> Option<(i32, i32, i32)> {
    let (x, y, z) = pos;
    Some(match face {
        0 => (x, y - 1, z),
        1 => (x, y + 1, z),
        2 => (x, y, z - 1),
        3 => (x, y, z + 1),
        4 => (x - 1, y, z),
        5 => (x + 1, y, z),
        _ => return None,
    })
}

/// Bloc cliqué, connaissant l'endroit où le nouveau bloc se pose et la face cliquée.
pub fn unplace_target(target: (i32, i32, i32), face: u8) -> (i32, i32, i32) {
    let (x, y, z) = target;
    match face {
        0 => (x, y + 1, z),
        1 => (x, y - 1, z),
        2 => (x, y, z + 1),
        3 => (x, y, z - 1),
        4 => (x + 1, y, z),
        5 => (x - 1, y, z),
        _ => target,
    }
}

#[cfg(test)]
mod use_item_tests {
    use super::*;

    #[test]
    fn use_item_is_read_with_and_without_slot_flag() {
        for flag in [false, true] {
            let mut w = W::default();
            w.vari32(0);
            if flag {
                w.bool(false);
            }
            w.varu32(2);
            w.varu32(1); // une action d'inventaire, avec deux objets
            w.varu32(0);
            w.u8(0);
            w.varu32(0);
            block_item_net(&mut w, "minecraft:stone", 1, 3, 0);
            block_item_net(&mut w, "minecraft:stone", 1, 2, 0);
            w.vari32(0); // poser
            w.u8(1);
            w.vari32(5);
            w.vari32(-61);
            w.vari32(-4);
            w.u8(1);
            w.vari32(0);
            assert_eq!(
                read_use_item(&w.0),
                Some(BlockUse {
                    action: 0,
                    pos: (5, -61, -4),
                    face: 1,
                    click: (0.5, 0.5, 0.5)
                }),
                "octet : {}",
                flag
            );
        }
        // Paquet réel du jeu 1.26.65 (main vide, clic sur le bloc (-3, -60, 12), face nord)
        let real: Vec<u8> = (0..102)
            .step_by(2)
            .map(|i| u8::from_str_radix(&"0000020000020577180200000000000000000000e9443ec01c8569c2fe891b41b036643ec0a0003f00000000b4d1c4f10d0000"[i..i + 2], 16).unwrap())
            .collect();
        // le point cliqué est sur la face nord (z = 0), à mi-hauteur
        let expected = Some(BlockUse {
            action: 0,
            pos: (-3, -60, 12),
            face: 2,
            click: (
                f32::from_le_bytes([0xb0, 0x36, 0x64, 0x3e]),
                f32::from_le_bytes([0xc0, 0xa0, 0x00, 0x3f]),
                0.0,
            ),
        });
        assert_eq!(read_use_item(&real), expected);
        assert_eq!(read_use_item_scan(&real, (-2.97, -58.38, 9.72)), expected);
        // un joueur ailleurs dans le monde : la lecture de secours refuse
        assert_eq!(read_use_item_scan(&real, (100.0, -58.0, 100.0)), None);
        // même fin de paquet précédée d'un début inconnu : retrouvée quand même
        let mut odd = vec![0x09, 0xff, 0x33, 0x7a, 0x01, 0x02];
        odd.extend_from_slice(&real[4..]);
        assert_eq!(read_use_item(&odd), None);
        assert_eq!(read_use_item_scan(&odd, (-2.97, -58.38, 9.72)), expected);
        assert_eq!(place_target((5, -61, -4), 1), Some((5, -60, -4)));
        assert_eq!(place_target((0, 0, 0), 9), None);
        assert_eq!(read_use_item(&[0, 0]), None);
        assert_eq!(read_use_item(&[]), None);
    }
}

// ------------------------------------------ Objets issus des données du jeu ----

/// Liste complète des objets, d'après les données du jeu :
/// (nom, identifiant, version, composants au format réseau).
pub fn item_registry_full(items: &[(&str, i16, i32, Option<&[u8]>)]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(items.len() as u32);
    for (name, id, version, components) in items {
        w.string(name);
        w.i16(*id);
        w.bool(components.is_some());
        w.vari32(*version);
        match components {
            Some(nbt) => w.0.extend_from_slice(nbt),
            None => w.0.extend_from_slice(&[0x0a, 0x00, 0x00]),
        }
    }
    w.0
}

/// Ajoute des objets à une liste déjà encodée (celle relevée auprès du serveur officiel) :
/// le nombre en tête est corrigé, les nouveaux objets suivent. None si la liste est illisible.
pub fn item_registry_append(
    body: &[u8],
    items: &[(&str, i16, i32, Option<&[u8]>)],
) -> Option<Vec<u8>> {
    let mut pos = 0;
    let count = read_varu32(body, &mut pos)?;
    let mut w = W::default();
    w.varu32(count + items.len() as u32);
    w.0.extend_from_slice(&body[pos..]);
    // (les entrées s'écrivent comme dans `item_registry_full`, sans son nombre en tête)
    let extra = item_registry_full(items);
    let mut skip = 0;
    read_varu32(&extra, &mut skip)?;
    w.0.extend_from_slice(&extra[skip..]);
    Some(w.0)
}

/// Ajoute des créatures à la liste des entités relevée auprès du serveur officiel, pour que
/// le jeu accepte celles dont un pack de ressources définit l'apparence. `extra` : (nom,
/// numéro). None si la liste est illisible.
///
/// Disposition, lue dans le relevé : un document NBT `{ idlist: [ { bid, hasspawnegg, id,
/// rid, summonable } ] }`, le nombre d'entrées juste après le nom de la liste.
pub fn actor_identifiers_append(body: &[u8], extra: &[(String, i32)]) -> Option<Vec<u8>> {
    const HEAD: &[u8] = &[
        0x0a, 0x00, 0x09, 0x06, b'i', b'd', b'l', b'i', b's', b't', 0x0a,
    ];
    if !body.starts_with(HEAD) || body.last() != Some(&0) {
        return None;
    }
    let mut pos = HEAD.len();
    let count = read_vari32(body, &mut pos)?;
    let mut w = W::default();
    w.0.extend_from_slice(HEAD);
    w.vari32(count + extra.len() as i32);
    // (tout sauf l'octet final, qui ferme le document)
    w.0.extend_from_slice(&body[pos..body.len() - 1]);
    for (name, rid) in extra {
        w.0.extend_from_slice(&[0x08, 0x03, b'b', b'i', b'd', 0x00]);
        w.0.extend_from_slice(&[0x01, 0x0b]);
        w.0.extend_from_slice(b"hasspawnegg");
        w.0.push(0);
        w.0.extend_from_slice(&[0x08, 0x02, b'i', b'd']);
        w.string(name);
        w.0.extend_from_slice(&[0x03, 0x03, b'r', b'i', b'd']);
        w.vari32(*rid);
        w.0.extend_from_slice(&[0x01, 0x0a]);
        w.0.extend_from_slice(b"summonable");
        w.0.push(1);
        w.0.push(0);
    }
    w.0.push(0);
    Some(w.0)
}

/// Objet tel que le menu créatif le décrit : identifiant, quantité, variante, bloc, données.
fn creative_item(w: &mut W, id: i16, block: u32) {
    w.vari32(id as i32);
    if id == 0 {
        w.0.extend_from_slice(&[0, 0, 0, 0, 0]);
        return;
    }
    w.0.extend_from_slice(&1u16.to_le_bytes());
    w.varu32(0); // variante
    w.varu32(block); // bloc posé (0 : aucun)
    w.varu32(10); // données : aucune (marqueur, « peut poser sur », « peut casser »)
    w.0.extend_from_slice(&[0u8; 10]);
}

/// Saute un objet du menu créatif.
fn skip_creative_item(d: &[u8], pos: &mut usize) -> Option<()> {
    read_vari32(d, pos)?;
    *pos = pos.checked_add(2)?;
    read_varu32(d, pos)?;
    read_varu32(d, pos)?;
    let extra = read_varu32(d, pos)? as usize;
    *pos = pos.checked_add(extra)?;
    (*pos <= d.len()).then_some(())
}

/// Ajoute des groupes et des objets au menu créatif relevé auprès du serveur officiel.
/// `groups` : (onglet de 1 à 4, nom affiché ou vide, objet qui sert d'image ou 0, son bloc) ;
/// `items` : (objet, bloc qu'il pose ou 0, rang de son groupe dans `groups`). None si le menu
/// est illisible.
///
/// Disposition du paquet, lue dans le relevé : nombre de groupes, puis pour chacun onglet,
/// nom et objet-image ; nombre d'objets, puis pour chacun son numéro dans le menu (de 1 en
/// 1), l'objet et le rang de son groupe.
pub fn creative_content_append(
    body: &[u8],
    groups: &[(u8, String, i16, u32)],
    items: &[(i16, u32, usize)],
) -> Option<Vec<u8>> {
    let mut pos = 0;
    let group_count = read_varu32(body, &mut pos)?;
    let groups_start = pos;
    for _ in 0..group_count {
        read_varu32(body, &mut pos)?;
        let len = read_varu32(body, &mut pos)? as usize;
        pos = pos.checked_add(len)?;
        skip_creative_item(body, &mut pos)?;
    }
    let groups_end = pos;
    let item_count = read_varu32(body, &mut pos)?;
    let mut w = W::default();
    w.varu32(group_count + groups.len() as u32);
    w.0.extend_from_slice(&body[groups_start..groups_end]);
    for (category, name, icon, block) in groups {
        w.varu32(*category as u32);
        w.string(name);
        creative_item(&mut w, *icon, *block);
    }
    w.varu32(item_count + items.len() as u32);
    w.0.extend_from_slice(&body[pos..]);
    for (rank, (id, block, group)) in items.iter().enumerate() {
        w.varu32(item_count + 1 + rank as u32);
        creative_item(&mut w, *id, *block);
        w.varu32(group_count + *group as u32);
    }
    Some(w.0)
}

/// Retire du menu créatif relevé les objets que `hidden(objet, variante)` désigne, et les
/// groupes qui s'en trouvent vides. None si le menu est illisible ou si rien n'est retiré.
pub fn creative_content_without(body: &[u8], hidden: &dyn Fn(i32, u32) -> bool) -> Option<Vec<u8>> {
    let mut pos = 0;
    let group_count = read_varu32(body, &mut pos)? as usize;
    let mut groups: Vec<&[u8]> = Vec::with_capacity(group_count.min(4096));
    for _ in 0..group_count {
        let start = pos;
        read_varu32(body, &mut pos)?;
        let len = read_varu32(body, &mut pos)? as usize;
        pos = pos.checked_add(len)?;
        skip_creative_item(body, &mut pos)?;
        groups.push(body.get(start..pos)?);
    }
    let item_count = read_varu32(body, &mut pos)? as usize;
    // (octets de l'objet, groupe) de ceux qui restent
    let mut kept: Vec<(&[u8], usize)> = Vec::with_capacity(item_count.min(8192));
    for _ in 0..item_count {
        read_varu32(body, &mut pos)?;
        let start = pos;
        let mut peek = pos;
        let id = read_vari32(body, &mut peek)?;
        let aux = if id == 0 {
            0
        } else {
            peek = peek.checked_add(2)?;
            read_varu32(body, &mut peek)?
        };
        skip_creative_item(body, &mut pos)?;
        let item = body.get(start..pos)?;
        let group = read_varu32(body, &mut pos)? as usize;
        if !hidden(id, aux) {
            kept.push((item, group));
        }
    }
    if kept.len() == item_count {
        return None;
    }
    let tail = body.get(pos..)?;
    // Les groupes encore servis gardent leur ordre, sous de nouveaux rangs
    let mut used = vec![false; groups.len()];
    for (_, g) in &kept {
        *used.get_mut(*g)? = true;
    }
    let mut rank = vec![0u32; groups.len()];
    let mut next = 0;
    for (g, u) in used.iter().enumerate() {
        if *u {
            rank[g] = next;
            next += 1;
        }
    }
    let mut w = W::default();
    w.varu32(next);
    for (g, bytes) in groups.iter().enumerate() {
        if used[g] {
            w.0.extend_from_slice(bytes);
        }
    }
    w.varu32(kept.len() as u32);
    for (n, (item, g)) in kept.iter().enumerate() {
        w.varu32(n as u32 + 1);
        w.0.extend_from_slice(item);
        w.varu32(rank[*g]);
    }
    w.0.extend_from_slice(tail);
    Some(w.0)
}

/// Description d'une pile quelconque. `block` : identifiant réseau du bloc que l'objet
/// pose (0 si ce n'est pas un bloc).
pub fn item_stack(w: &mut W, id: i16, count: u8, net_id: i32, block: u32) {
    item_stack_full(w, id, count, net_id, block, 0, 0, 0);
}

/// Case d'un conteneur : (objet, quantité, numéro de pile, bloc posé, variante, usure,
/// enchantements, nom et description propres à l'objet — voir `item::label`).
pub type Slot = (i16, u8, i32, u32, u16, u16, u64, u32);

// Noms et descriptions donnés par les plugins aux objets de leurs inventaires
// (`inventaire:setItem(case, objet, quantité, { name, lore })`), par numéro de pile : le
// serveur numérote chaque pile, et ces objets ne quittent jamais leur inventaire.
thread_local! {
    static LABELS: std::cell::RefCell<std::collections::HashMap<i32, (String, Vec<String>)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}
/// Au plus autant d'objets nommés à la fois (les plus anciens sont oubliés au-delà)
const MAX_LABELS: usize = 16384;

/// Donne un nom (et des lignes de description) à la pile `net_id`.
pub fn set_item_label(net_id: i32, name: &str, lore: &[String]) {
    if net_id == 0 {
        return;
    }
    LABELS.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() >= MAX_LABELS && !l.contains_key(&net_id) {
            l.clear();
        }
        l.insert(net_id, (name.to_string(), lore.to_vec()));
    });
}

/// Oublie le nom de la pile `net_id`.
pub fn clear_item_label(net_id: i32) {
    LABELS.with(|l| {
        l.borrow_mut().remove(&net_id);
    });
}

fn item_label(net_id: i32) -> Option<(String, Vec<String>)> {
    if net_id == 0 {
        return None;
    }
    LABELS.with(|l| l.borrow().get(&net_id).cloned())
}

/// Idem avec la variante de l'objet (la couleur d'un lit) et son usure (un outil entamé).
pub fn item_stack_full(
    w: &mut W,
    id: i16,
    count: u8,
    net_id: i32,
    block: u32,
    meta: u16,
    damage: u16,
    ench: u64,
) {
    item_stack_labeled(w, id, count, net_id, block, meta, damage, ench, None)
}

/// Idem, avec le nom et la description donnés par un plugin.
#[allow(clippy::too_many_arguments)]
pub fn item_stack_labeled(
    w: &mut W,
    id: i16,
    count: u8,
    net_id: i32,
    block: u32,
    meta: u16,
    damage: u16,
    ench: u64,
    label: Option<&(String, Vec<String>)>,
) {
    if count == 0 {
        w.0.extend_from_slice(&[0u8; 8]);
        return;
    }
    // (un sac sans numéro reçoit le numéro 0 : le serveur lui en donne un au premier usage)
    let unnumbered;
    let label = if crate::item::is_bundle(id)
        && label
            .map(|l| crate::item::label::read_bundle(&l.1).is_none())
            .unwrap_or(true)
    {
        unnumbered = label
            .map(|l| (l.0.clone(), crate::item::label::bundle_lore(&l.1, 0)))
            .unwrap_or_else(|| (String::new(), crate::item::label::bundle_lore(&[], 0)));
        Some(&unnumbered)
    } else if crate::item::is_firework_star(id)
        && label
            .map(|l| crate::item::label::read_star(&l.1).is_none())
            .unwrap_or(true)
    {
        // (une étoile sans données, prise au menu créatif : la couleur de sa variante)
        let mut lore = label.map(|l| l.1.clone()).unwrap_or_default();
        lore.push(format!(
            "\u{E000}star {}",
            crate::item::firework::explosion_text(&crate::item::firework::plain_star(meta))
        ));
        unnumbered = (label.map(|l| l.0.clone()).unwrap_or_default(), lore);
        Some(&unnumbered)
    } else if crate::item::is_firework_rocket(id)
        && label
            .map(|l| crate::item::label::read_rocket(&l.1).is_none())
            .unwrap_or(true)
    {
        // (une fusée sans données : vol 1, sans étoile, comme celle de la recette simple)
        let mut lore = label.map(|l| l.1.clone()).unwrap_or_default();
        lore.push(format!(
            "\u{E000}rocket {}",
            crate::item::firework::rocket_text(&crate::item::firework::Rocket::default())
        ));
        unnumbered = (label.map(|l| l.0.clone()).unwrap_or_default(), lore);
        Some(&unnumbered)
    } else {
        label
    };
    w.i16(id);
    w.0.extend_from_slice(&(count as u16).to_le_bytes());
    // (passages à l'enclume : comptés dans la variante côté serveur, « RepairCost » pour le jeu)
    let (meta, repair_cost) = crate::item::work::wire(id, meta);
    // (armure ornée : l'ornement est rangé dans la variante côté serveur, voir `item::trim` ;
    // pour le jeu, la variante vaut 0 et l'ornement est dans les données de l'objet)
    let trimmed = crate::item::trim::decode(meta).is_some()
        || (crate::item::banner::is_shield(id) && crate::item::banner::shield_base(meta).is_some());
    w.varu32(if trimmed { 0 } else { meta as u32 }); // variante de l'objet
    if net_id != 0 {
        w.bool(true);
        w.vari32(net_id);
    } else {
        w.bool(false);
    }
    w.varu32(block);
    // (bannière : son nombre porte ses motifs, pas des enchantements — voir `item::banner`)
    // (bouclier décoré : sa couleur de fond est dans sa variante, ses motifs dans son nombre)
    let shield = if crate::item::banner::is_shield(id) {
        crate::item::banner::shield_base(meta)
    } else {
        None
    };
    let mut extra = if crate::item::banner::is_banner(id) {
        item_extra_with(
            damage,
            0,
            label,
            meta,
            &crate::item::banner::unpack(ench),
            None,
        )
    } else if shield.is_some() {
        item_extra_with(
            damage,
            crate::item::banner::shield_enchants(meta).0,
            label,
            0,
            &crate::item::banner::unpack(ench),
            shield,
        )
    } else {
        item_extra_full(damage, ench, label, meta)
    };
    if repair_cost > 0 {
        add_repair_cost(&mut extra, repair_cost);
    }
    w.varu32(extra.len() as u32);
    w.0.extend_from_slice(&extra);
}

/// Ajoute « RepairCost » (entier) aux données d'un objet : ce que ses passages à l'enclume
/// coûtent en plus. Le jeu s'en sert pour afficher le bon prix. (Champ relevé dans une demande
/// du jeu 1.26.65 à la meule.)
fn add_repair_cost(extra: &mut Vec<u8>, cost: u32) {
    if extra.is_empty() {
        // (aucune donnée jusque-là : marqueur, version, document vide, puis les deux listes)
        *extra = vec![
            0xff, 0xff, 0x01, 0x0a, 0x00, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
    }
    // Le document finit par son octet de fin, suivi des huit octets des deux listes
    let end = extra.len() - 9;
    let mut field = vec![0x03];
    field.extend_from_slice(&10u16.to_le_bytes());
    field.extend_from_slice(b"RepairCost");
    field.extend_from_slice(&(cost as i32).to_le_bytes());
    extra.splice(end..end, field);
}

/// Données annexes d'un objet. Disposition du jeu : un marqueur (0 : rien ; -1 : des données
/// NBT suivent, précédées de leur version), puis le nombre de blocs « peut être posé sur » et
/// « peut casser ». L'usure d'un outil y est notée dans l'étiquette « Damage ». Sans usure,
/// rien du tout (comme le jeu l'accepte dans les inventaires).
///
/// Les enchantements (`ench` : voir `item::Ench`) y sont la liste « ench » : pour chacun, son
/// identifiant et son niveau. C'est elle qui fait briller l'objet et remplit son infobulle.
pub fn item_extra(damage: u16, ench: u64) -> Vec<u8> {
    item_extra_labeled(damage, ench, None)
}

/// Idem, avec un nom et des lignes de description : le document « display » du jeu, avec
/// « Name » (texte) et « Lore » (liste de textes). Le jeu les montre dans l'infobulle.
pub fn item_extra_labeled(
    damage: u16,
    ench: u64,
    label: Option<&(String, Vec<String>)>,
) -> Vec<u8> {
    item_extra_full(damage, ench, label, 0)
}

/// Idem, avec l'ornement d'armure que porte la variante `meta` (voir `item::trim`) : le
/// document « Trim » du jeu, avec « Material » et « Pattern » (relevé dans une demande du jeu
/// 1.26.65 à la table de forgeron).
pub fn item_extra_full(
    damage: u16,
    ench: u64,
    label: Option<&(String, Vec<String>)>,
    meta: u16,
) -> Vec<u8> {
    item_extra_with(damage, ench, label, meta, &[], None)
}

/// Idem, avec les motifs d'une bannière : (dessin, couleur), écrits dans la liste « Patterns »
/// du jeu (« Color », « Pattern ») — telle que le jeu 1.26.65 l'écrit dans sa demande au
/// métier à tisser (relevé).
///
/// `base` : la couleur de fond de la bannière posée sur un bouclier (« Base », relevé dans
/// une demande du jeu 1.26.65 à l'établi : « Base », « Damage », « Patterns »).
pub fn item_extra_with(
    damage: u16,
    ench: u64,
    label: Option<&(String, Vec<String>)>,
    meta: u16,
    patterns: &[(u8, u8)],
    base: Option<u8>,
) -> Vec<u8> {
    let enchants = crate::item::Ench(ench).list();
    // Enchantements de plugin : inconnus du jeu, ils s'affichent dans la description
    let custom_lines: Vec<String> = enchants
        .iter()
        .filter(|e| e.0 >= crate::item::enchant::FIRST_CUSTOM)
        .filter_map(|(id, level)| {
            crate::item::enchant::custom_display(*id).map(|(name, max)| {
                if max <= 1 {
                    format!("§r§7{}", name)
                } else {
                    format!("§r§7{} {}", name, crate::item::enchant::roman(*level))
                }
            })
        })
        .collect();
    let enchants: Vec<(u8, u8)> = enchants
        .into_iter()
        .filter(|e| e.0 < crate::item::enchant::FIRST_CUSTOM)
        .collect();
    let bare = (String::new(), Vec::new());
    let label = match label {
        None if !custom_lines.is_empty() => Some(&bare),
        other => other,
    };
    let charged = crate::item::Ench(ench).charged();
    let trim = crate::item::trim::decode(meta);
    if damage == 0
        && enchants.is_empty()
        && !charged
        && label.is_none()
        && trim.is_none()
        && patterns.is_empty()
        && base.is_none()
    {
        return Vec::new();
    }
    let mut out = vec![0xff, 0xff, 0x01];
    out.extend_from_slice(&[0x0a, 0x00, 0x00]); // document sans nom
    if let Some((pattern, material)) = trim {
        let text = |out: &mut Vec<u8>, s: &str| {
            out.extend_from_slice(&(s.len() as u16).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        };
        out.push(0x0a);
        text(&mut out, "Trim");
        out.push(0x08);
        text(&mut out, "Material");
        text(&mut out, material);
        out.push(0x08);
        text(&mut out, "Pattern");
        text(&mut out, pattern);
        out.push(0x00);
    }
    if let Some((name, lore)) = label {
        let text = |out: &mut Vec<u8>, s: &str| {
            let b = &s.as_bytes()[..s.len().min(32767)];
            out.extend_from_slice(&(b.len() as u16).to_le_bytes());
            out.extend_from_slice(b);
        };
        // Un livre : ses pages (« pages », chacune avec « text » et « photoname »), et s'il
        // est signé son titre, son auteur, sa génération
        let book = crate::item::label::read_book(lore);
        if let Some(b) = &book {
            out.push(0x09);
            text(&mut out, "pages");
            out.push(0x0a);
            out.extend_from_slice(&(b.pages.len() as i32).to_le_bytes());
            for page in &b.pages {
                out.push(0x08);
                text(&mut out, "text");
                text(&mut out, page);
                out.push(0x08);
                text(&mut out, "photoname");
                text(&mut out, "");
                out.push(0x00);
            }
            if b.signed {
                for (key, value) in [("title", &b.title), ("author", &b.author)] {
                    out.push(0x08);
                    text(&mut out, key);
                    text(&mut out, value);
                }
                out.push(0x03);
                text(&mut out, "generation");
                out.extend_from_slice(&(b.generation as i32).to_le_bytes());
                out.push(0x08);
                text(&mut out, "xuid");
                text(&mut out, "");
            }
        }
        // Une armure de cuir teinte : « customColor » (ARGB), et pas la ligne qui la porte
        if let Some(rgb) = crate::item::label::read_color(lore) {
            out.push(0x03);
            text(&mut out, "customColor");
            out.extend_from_slice(&((0xff00_0000u32 | rgb) as i32).to_le_bytes());
        }
        // Une boussole de magnétite : son numéro de suivi (« trackingHandle »)
        if let Some(handle) = crate::item::label::read_lodestone(lore) {
            out.push(0x03);
            text(&mut out, "trackingHandle");
            out.extend_from_slice(&handle.to_le_bytes());
        }
        // Un objet incassable : « Unbreakable »
        if crate::item::label::read_unbreakable(lore) {
            out.push(0x01);
            text(&mut out, "Unbreakable");
            out.push(1);
        }
        // Une fusée : « Fireworks » (ses explosions et sa durée de vol) ; une étoile :
        // « FireworksItem » (son explosion) et sa couleur
        let entry = |out: &mut Vec<u8>, name: &str, tag: crate::nbt::Tag| {
            let doc = crate::nbt::write_le(&crate::nbt::Tag::Compound(vec![(name.into(), tag)]));
            // (le document sans son en-tête ni sa fin : la seule entrée)
            out.extend_from_slice(&doc[3..doc.len() - 1]);
        };
        if let Some(r) = crate::item::label::read_rocket(lore) {
            entry(&mut out, "Fireworks", crate::item::firework::rocket_tag(&r));
        }
        if let Some(e) = crate::item::label::read_star(lore) {
            entry(
                &mut out,
                "FireworksItem",
                crate::item::firework::explosion_tag(&e),
            );
            out.push(0x03);
            text(&mut out, "customColor");
            out.extend_from_slice(
                &((0xff00_0000u32 | crate::item::firework::star_rgb(&e)) as i32).to_le_bytes(),
            );
        }
        // Un sac : son numéro (« bundle_id »), qui désigne son contenu
        if let Some(bundle) = crate::item::label::read_bundle(lore) {
            out.push(0x03);
            text(&mut out, "bundle_id");
            out.extend_from_slice(&(bundle as i32).to_le_bytes());
        }
        // Une carte remplie : son numéro (« map_uuid »)
        if let Some(map) = crate::item::label::read_map(lore) {
            out.push(0x04);
            text(&mut out, "map_uuid");
            out.extend_from_slice(&map.to_le_bytes());
        }
        let mut visible = crate::item::label::shown_lore(lore);
        visible.splice(0..0, custom_lines.iter().cloned());
        let lore: &[String] = if book.is_some() { &[] } else { &visible };
        out.push(0x0a); // document « display »
        text(&mut out, "display");
        if !name.is_empty() {
            out.push(0x08);
            text(&mut out, "Name");
            text(&mut out, name);
        }
        if !lore.is_empty() {
            out.push(0x09);
            text(&mut out, "Lore");
            out.push(0x08); // de textes
            out.extend_from_slice(&(lore.len() as i32).to_le_bytes());
            for line in lore {
                text(&mut out, line);
            }
        }
        out.push(0x00);
    }
    if charged {
        // L'arbalète chargée porte sa flèche : le jeu la dessine tendue
        let named = |out: &mut Vec<u8>, kind: u8, name: &[u8]| {
            out.push(kind);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name);
        };
        named(&mut out, 0x0a, b"chargedItem");
        named(&mut out, 0x01, b"Count");
        out.push(1);
        named(&mut out, 0x02, b"Damage");
        out.extend_from_slice(&0i16.to_le_bytes());
        named(&mut out, 0x08, b"Name");
        out.extend_from_slice(&15u16.to_le_bytes());
        out.extend_from_slice(b"minecraft:arrow");
        named(&mut out, 0x01, b"WasPickedUp");
        out.push(0);
        out.push(0x00);
    }
    if let Some(base) = base {
        out.push(0x03);
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(b"Base");
        out.extend_from_slice(&(base as i32).to_le_bytes());
    }
    if !patterns.is_empty() {
        let named = |out: &mut Vec<u8>, kind: u8, name: &[u8]| {
            out.push(kind);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name);
        };
        named(&mut out, 0x09, b"Patterns");
        out.push(0x0a);
        out.extend_from_slice(&(patterns.len() as i32).to_le_bytes());
        for (pattern, color) in patterns {
            let code = crate::item::banner::PATTERNS
                .get((*pattern as usize).wrapping_sub(1))
                .copied()
                .unwrap_or("bo");
            named(&mut out, 0x03, b"Color");
            out.extend_from_slice(&(*color as i32).to_le_bytes());
            named(&mut out, 0x08, b"Pattern");
            out.extend_from_slice(&(code.len() as u16).to_le_bytes());
            out.extend_from_slice(code.as_bytes());
            out.push(0x00);
        }
    }
    if damage != 0 {
        out.push(0x03); // entier
        out.extend_from_slice(&6u16.to_le_bytes());
        out.extend_from_slice(b"Damage");
        out.extend_from_slice(&(damage as i32).to_le_bytes());
    }
    // (enchantements de plugin seuls : une liste « ench » vide donne l'éclat sans rien
    // afficher, comme le font les serveurs PocketMine)
    if enchants.is_empty() && !custom_lines.is_empty() {
        out.push(0x09);
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(b"ench");
        out.push(0x0a);
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    if !enchants.is_empty() {
        out.push(0x09); // liste
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(b"ench");
        out.push(0x0a); // de documents
        out.extend_from_slice(&(enchants.len() as i32).to_le_bytes());
        for (id, level) in enchants {
            for (name, value) in [(&b"id"[..], id as i16), (&b"lvl"[..], level as i16)] {
                out.push(0x02); // entier court
                out.extend_from_slice(&(name.len() as u16).to_le_bytes());
                out.extend_from_slice(name);
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.push(0x00);
        }
    }
    out.push(0x00); // fin du document
    out.extend_from_slice(&[0u8; 8]); // aucun bloc « posé sur » ni « peut casser »
    out
}

/// Contenu d'un conteneur : (identifiant d'objet, quantité, numéro de pile, bloc posé).
pub fn container_items(
    window: u32,
    slots: &[Slot],
    net_ids: bool,
    f: crate::versions::Features,
) -> Vec<u8> {
    container_items_named(window, 0, slots, net_ids, f)
}

/// Nom de conteneur « équipement de monture » (selle, armure ou tapis).
pub const CONTAINER_HORSE_EQUIP: u8 = 27;
/// Nom de conteneur « contenu d'un bloc ou d'une entité » (coffre, coffre d'une monture).
pub const CONTAINER_LEVEL_ENTITY: u8 = 7;

/// Idem, en nommant le conteneur visé : l'écran d'une monture montre sa selle et son armure
/// d'après le conteneur « équipement de monture », à part du coffre.
/// Conteneur « dynamique » : le contenu d'un sac.
pub const BUNDLE_CONTAINER: u8 = 63;

/// InventoryContent pour le contenu d'un sac (fenêtre du registre, 125), avec le sac
/// lui-même en dernier.
pub fn bundle_items(
    bundle: u32,
    slots: &[Slot],
    holder: &Slot,
    net_ids: bool,
    f: crate::versions::Features,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(125);
    w.varu32(slots.len() as u32);
    for (id, count, net_id, block, meta, damage, ench, own) in slots {
        let label = crate::item::label::get(*own);
        item_stack_labeled(
            &mut w,
            *id,
            *count,
            if net_ids { *net_id } else { 0 },
            *block,
            *meta,
            *damage,
            *ench,
            label.as_ref(),
        );
    }
    w.u8(BUNDLE_CONTAINER);
    if f.editor_migration_version {
        w.bool(true);
    }
    w.u32(bundle);
    let (id, count, net_id, block, meta, damage, ench, own) = *holder;
    let label = crate::item::label::get(own);
    item_stack_labeled(
        &mut w,
        id,
        count,
        if net_ids { net_id } else { 0 },
        block,
        meta,
        damage,
        ench,
        label.as_ref(),
    );
    w.0
}

pub fn container_items_named(
    window: u32,
    name: u8,
    slots: &[Slot],
    net_ids: bool,
    f: crate::versions::Features,
) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(window);
    w.varu32(slots.len() as u32);
    for (id, count, net_id, block, meta, damage, ench, own) in slots {
        // (le nom donné par un plugin à cette case d'un menu, sinon celui de l'objet lui-même)
        let label = item_label(*net_id).or_else(|| crate::item::label::get(*own));
        item_stack_labeled(
            &mut w,
            *id,
            *count,
            if net_ids { *net_id } else { 0 },
            *block,
            *meta,
            *damage,
            *ench,
            label.as_ref(),
        );
    }
    w.u8(name);
    if f.editor_migration_version {
        w.bool(false);
    } else {
        w.u32(0);
    }
    w.0.extend_from_slice(&[0u8; 8]);
    w.0
}

#[cfg(test)]
mod data_item_tests {
    /// Les données d'une bannière à un motif : octet pour octet celles que le jeu 1.26.65
    /// annonce au métier à tisser (relevé : « flw » en blanc).
    #[test]
    fn banner_patterns_are_written_as_the_game_writes_them() {
        let flow = crate::item::banner::index_of("flw").unwrap();
        let hex: String = super::item_extra_with(0, 0, None, 0, &[(flow, 15)], None)
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        assert_eq!(hex, "ffff010a00000908005061747465726e730a01000000030500436f6c6f720f0000000807005061747465726e0300666c7700000000000000000000");
        // Un bouclier décoré porte en plus la couleur de fond, « Base » (relevé à l'établi)
        let shield: String = super::item_extra_with(0, 0, None, 0, &[(flow, 15)], Some(4))
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        assert!(
            shield.starts_with("ffff010a00000304004261736504000000090800506174746572"),
            "{}",
            shield
        );
    }

    /// « RepairCost » s'ajoute à la fin du document, avant les deux listes : seul (objet sans
    /// autre donnée) ou après « Damage », comme dans la demande relevée du jeu à la meule.
    #[test]
    fn the_repair_cost_joins_the_item_data() {
        let hex = |v: &[u8]| v.iter().map(|b| format!("{:02x}", b)).collect::<String>();
        let mut alone = Vec::new();
        super::add_repair_cost(&mut alone, 3);
        assert_eq!(
            hex(&alone),
            "ffff010a0000030a00526570616972436f737403000000000000000000000000"
        );
        let mut worn = super::item_extra(7, 0);
        super::add_repair_cost(&mut worn, 1);
        assert_eq!(hex(&worn), "ffff010a000003060044616d61676507000000030a00526570616972436f737401000000000000000000000000");
    }

    #[test]
    fn item_labels_are_written_as_the_game_reads_them() {
        let label = (
            "§bÉpée".to_string(),
            vec!["§7Prix : 10".to_string(), "Clic : acheter".to_string()],
        );
        let extra = super::item_extra_labeled(0, 0, Some(&label));
        assert_eq!(&extra[..3], &[0xff, 0xff, 0x01]);
        let mut pos = 3;
        let doc = crate::nbt::read_le(&extra, &mut pos).expect("document lisible");
        let display = doc.get("display").expect("display");
        assert_eq!(display.get("Name").and_then(|t| t.as_str()), Some("§bÉpée"));
        let lore: Vec<&str> = display
            .get("Lore")
            .and_then(|t| t.as_list())
            .unwrap()
            .iter()
            .filter_map(|t| t.as_str())
            .collect();
        assert_eq!(lore, vec!["§7Prix : 10", "Clic : acheter"]);
        assert_eq!(&extra[pos..], &[0u8; 8]);
        // la pile numérotée garde son nom dans le contenu d'un conteneur
        super::set_item_label(77, "Nom", &[]);
        let f = crate::versions::features(2225);
        let with = super::container_items(1, &[(5, 1, 77, 0, 0, 0, 0, 0)], false, f);
        let without = super::container_items(1, &[(5, 1, 78, 0, 0, 0, 0, 0)], false, f);
        // … et un objet renommé porte son propre nom, sans rien devoir à sa case
        let own = crate::item::label::intern("Nom", &[]);
        assert_eq!(
            super::container_items(1, &[(5, 1, 78, 0, 0, 0, 0, own)], false, f).len(),
            with.len()
        );
        assert!(with.len() > without.len());
        super::clear_item_label(77);
        assert_eq!(
            super::container_items(1, &[(5, 1, 77, 0, 0, 0, 0, 0)], false, f),
            without
        );
    }

    use super::*;

    #[test]
    fn generic_stack_matches_the_block_specific_one() {
        let (mut a, mut b) = (W::default(), W::default());
        block_item_net(&mut a, "minecraft:stone", 1, 64, 7);
        item_stack(&mut b, 1, 64, 7, block_hash("minecraft:stone"));
        assert_eq!(a.0, b.0);
        let mut empty = W::default();
        item_stack(&mut empty, 1, 0, 3, 5);
        assert_eq!(empty.0, vec![0u8; 8]);
        // registre : nom, identifiant, indicateur, version, composants
        let reg = item_registry_full(&[("minecraft:stick", 323, 2, None)]);
        // Ajouter à une liste déjà encodée revient à tout encoder d'un coup
        let more = [("essai:rubis", 20000i16, 1, Some(&[0x0a, 0x00, 0x00][..]))];
        let both = item_registry_full(&[("minecraft:stick", 323, 2, None), more[0]]);
        assert_eq!(item_registry_append(&reg, &more), Some(both));
        assert_eq!(item_registry_append(&[], &more), None);
        assert_eq!(reg[0], 1);
        assert_eq!(&reg[reg.len() - 7..], &[0x43, 0x01, 0, 4, 0x0a, 0, 0]);
    }
}

#[cfg(test)]
mod creative_tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn plugin_creatures_join_the_list_of_entities() {
        // Une liste d'une entrée, à la manière du relevé ; relue ensuite comme du NBT
        let one = actor_identifiers_append(
            &[
                0x0a, 0x00, 0x09, 0x06, b'i', b'd', b'l', b'i', b's', b't', 0x0a, 0x00, 0x00,
            ],
            &[("minecraft:cow".to_string(), 11)],
        )
        .unwrap();
        let two = actor_identifiers_append(&one, &[("essai:gardien".to_string(), 10000)]).unwrap();
        // Deux entrées annoncées (zigzag : 4), les deux noms présents, le document refermé
        assert_eq!(two[11], 4);
        let has = |needle: &[u8]| two.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"minecraft:cow") && has(b"essai:gardien") && has(b"summonable"));
        assert!(
            two.ends_with(&[b'e', 0x01, 0x00, 0x00]),
            "la dernière entrée puis le document se ferment"
        );
        // Le numéro 10000, en entier à taille variable zigzag
        assert!(has(&[b'r', b'i', b'd', 0xa0, 0x9c, 0x01]));
        // Ajouter au relevé du serveur officiel garde tout ce qu'il contenait
        if let Ok(real) = std::fs::read("data/2225/packets/actor_identifiers.bin") {
            let more =
                actor_identifiers_append(&real, &[("essai:gardien".to_string(), 10000)]).unwrap();
            assert_eq!(more.len(), real.len() + 60);
            assert!(more.windows(13).any(|w| w == b"minecraft:cow"));
        }
        assert_eq!(actor_identifiers_append(&[1, 2, 3], &[]), None);
    }

    #[test]
    fn plugin_items_join_the_creative_menu() {
        // Un menu d'un groupe et d'un objet, à la manière du relevé
        let mut w = W::default();
        w.varu32(1);
        w.varu32(1);
        w.string("itemGroup.name.planks");
        creative_item(&mut w, 5, 0);
        w.varu32(1);
        w.varu32(1);
        creative_item(&mut w, 5, 0);
        w.varu32(0);
        let menu = w.0;
        let groups = vec![
            (3u8, "Gemmes".to_string(), 20000i16, 0u32),
            (4, String::new(), 0, 0),
        ];
        let more = creative_content_append(
            &menu,
            &groups,
            &[(20000, 0, 0), (20001, 0, 0), (-9745, 777, 1)],
        )
        .unwrap();
        // Relu : 3 groupes, 4 objets numérotés de 1 à 4, les nôtres rangés dans les nouveaux groupes
        let mut pos = 0;
        assert_eq!(read_varu32(&more, &mut pos), Some(3));
        let mut names = Vec::new();
        for _ in 0..3 {
            let category = read_varu32(&more, &mut pos).unwrap();
            let len = read_varu32(&more, &mut pos).unwrap() as usize;
            names.push((
                category,
                String::from_utf8(more[pos..pos + len].to_vec()).unwrap(),
            ));
            pos += len;
            skip_creative_item(&more, &mut pos).unwrap();
        }
        assert_eq!(
            names,
            vec![
                (1, "itemGroup.name.planks".to_string()),
                (3, "Gemmes".to_string()),
                (4, String::new())
            ]
        );
        assert_eq!(read_varu32(&more, &mut pos), Some(4));
        let mut rows = Vec::new();
        for _ in 0..4 {
            let number = read_varu32(&more, &mut pos).unwrap();
            let id = read_vari32(&more, &mut { pos }).unwrap();
            skip_creative_item(&more, &mut pos).unwrap();
            rows.push((number, id, read_varu32(&more, &mut pos).unwrap()));
        }
        assert_eq!(
            rows,
            vec![(1, 5, 0), (2, 20000, 1), (3, 20001, 1), (4, -9745, 2)]
        );
        assert_eq!(pos, more.len());
        assert_eq!(creative_content_append(&[0x05], &groups, &[]), None);
    }

    /// Le menu créatif relevé perd les objets désignés, reste lisible, et rien d'autre ne bouge.
    #[test]
    fn the_creative_menu_can_lose_items() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data/2225/packets/creative_content.bin");
        let Ok(body) = std::fs::read(path) else {
            return;
        };
        // (-1160 : l'escalier de laine cyan, dans la liste des objets du jeu)
        let less = creative_content_without(&body, &|id, _| id == -1160)
            .expect("l'escalier de laine cyan est dans le menu");
        assert!(less.len() < body.len());
        // Relu : plus rien à retirer, et un objet de moins exactement
        assert!(creative_content_without(&less, &|id, _| id == -1160).is_none());
        let count = |menu: &[u8]| {
            let seen = std::cell::Cell::new(0);
            assert!(creative_content_without(menu, &|_, _| {
                seen.set(seen.get() + 1);
                false
            })
            .is_none());
            seen.get()
        };
        assert_eq!(count(&less) + 1, count(&body));
        // Sans rien désigner, le menu n'est pas touché
        assert!(creative_content_without(&body, &|_, _| false).is_none());
    }

    #[test]
    fn creative_requests_captured_from_the_game_are_understood() {
        // Clic avec Maj sur le sable : 64 exemplaires déposés dans l'inventaire
        let sand = unhex("0125030c0ef2040112140101010e6d696e6563726166743a73616e64000100e3f28d420a00000000000000000000010101403c0032edffffff0c00000000000000ffffffff");
        let r = read_stack_requests(&sand).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].id, -19);
        assert_eq!(r[0].created.as_deref(), Some("minecraft:sand"));
        assert_eq!(
            r[0].actions[0],
            StackAction::CraftCreative { creative_id: 626 }
        );
        assert_eq!(r[0].actions[1], StackAction::Results);
        assert_eq!(
            r[0].actions[2],
            StackAction::Place {
                count: 64,
                from: SlotRef {
                    container: 60,
                    slot: 50,
                    net_id: -19,
                    dynamic: None
                },
                to: SlotRef {
                    container: 12,
                    slot: 0,
                    net_id: 0,
                    dynamic: None
                }
            }
        );
        // Clic simple sur la bedrock : prise au curseur
        let bedrock = unhex("011d030c0ed307011214010101116d696e6563726166743a626564726f636b000100fbf9b1ad0f0a00000000000000000000010000403c0032f1ffffff3b00000000000000ffffffff");
        let r = read_stack_requests(&bedrock).unwrap();
        assert_eq!(r[0].created.as_deref(), Some("minecraft:bedrock"));
        assert!(matches!(
            r[0].actions[2],
            StackAction::Take {
                count: 64,
                to: SlotRef { container: 59, .. },
                ..
            }
        ));
        // Objet dont l'entier après le nom vaut 2
        let cluster = unhex("0109030c0ec7060112140101011a6d696e6563726166743a616d6574687973745f636c757374657202010082f98cb60c0a00000000000000000000010101403c0032fbffffff0c00000000000000ffffffff");
        assert_eq!(
            read_stack_requests(&cluster).unwrap()[0].created.as_deref(),
            Some("minecraft:amethyst_cluster")
        );
    }
}

#[cfg(test)]
mod grouped_request_tests {
    use super::*;

    /// « Tout ramasser » dans un coffre : 27 demandes dans un seul paquet (relevé du jeu 1.26.65).
    #[test]
    fn many_requests_in_one_packet_are_read() {
        let one: [u8; 25] = [
            0xe5, 0x02, 1, 0, 0, 2, 7, 0, 0x19, 0x3a, 0xca, 0x9a, 0x3b, 0x3b, 0, 0, 0x3b, 0xca,
            0x9a, 0x3b, 0, 0xff, 0xff, 0xff, 0xff,
        ];
        let mut body = vec![27u8];
        for _ in 0..27 {
            body.extend_from_slice(&one);
        }
        let requests = read_stack_requests(&body).expect("lisible");
        assert_eq!(requests.len(), 27);
        assert_eq!(requests[26].actions.len(), 1);
        // Mais pas un nombre absurde
        assert!(read_stack_requests(&[200, 1]).is_none());
    }
}

/// Objet jeté avec la touche « lâcher » (Q) : le jeu n'envoie pas de demande d'inventaire
/// mais une InventoryTransaction « normale » avec deux actions : l'objet qui apparaît dans le
/// monde (source 2, drapeau 0) et la case de l'inventaire qui se vide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldDrop {
    pub id: i16,
    pub count: u16,
    /// Case du sac (fenêtre 0) d'où vient l'objet, si le jeu l'a indiquée.
    pub slot: Option<usize>,
}

pub fn read_world_drop(body: &[u8]) -> Option<WorldDrop> {
    // L'objet vide n'a pas été relevé dans une capture : les deux écritures possibles sont
    // essayées, et seule une lecture qui tombe exactement sur la fin du paquet est gardée.
    // Relevé avec le jeu 1.26.63 : deux octets inconnus suivent le numéro de case de chaque
    // action ; les versions précédentes n'en avaient pas. Les deux dispositions sont essayées.
    for pad in [2usize, 0, 1] {
        for air_short in [false, true] {
            for slots_flag in [true, false] {
                if let Some(d) = world_drop_at(body, slots_flag, air_short, pad) {
                    return Some(d);
                }
            }
        }
    }
    None
}

fn read_net_item(d: &[u8], pos: &mut usize, air_short: bool) -> Option<(i16, u16)> {
    let id = i16::from_le_bytes([*d.get(*pos)?, *d.get(*pos + 1)?]);
    if id == 0 && air_short {
        *pos += 2;
        return Some((0, 0));
    }
    let count = u16::from_le_bytes([*d.get(*pos + 2)?, *d.get(*pos + 3)?]);
    skip_item(d, pos)?;
    Some((id, if id == 0 { 0 } else { count }))
}

fn world_drop_at(body: &[u8], slots_flag: bool, air_short: bool, pad: usize) -> Option<WorldDrop> {
    let mut pos = 0;
    let legacy = read_vari32(body, &mut pos)?;
    let has_slots = if slots_flag {
        let b = *body.get(pos)?;
        pos += 1;
        if b > 1 {
            return None;
        }
        b == 1
    } else {
        legacy != 0
    };
    if has_slots {
        let n = read_varu32(body, &mut pos)? as usize;
        if n > 64 {
            return None;
        }
        for _ in 0..n {
            pos += 1;
            let m = read_varu32(body, &mut pos)? as usize;
            pos = pos.checked_add(m)?;
        }
    }
    if read_varu32(body, &mut pos)? != 0 {
        return None; // pas une transaction « normale »
    }
    let actions = read_varu32(body, &mut pos)? as usize;
    if actions == 0 || actions > 16 {
        return None;
    }
    let mut thrown: Option<(i16, u16)> = None;
    let mut slot = None;
    for _ in 0..actions {
        let source = read_varu32(body, &mut pos)?;
        let mut window = None;
        let mut flags = None;
        match source {
            0 | 99999 => window = Some(read_vari32(body, &mut pos)?),
            2 => flags = Some(read_varu32(body, &mut pos)?),
            1 | 3 => {}
            _ => return None,
        }
        let s = read_varu32(body, &mut pos)?;
        pos = pos.checked_add(pad)?;
        let _old = read_net_item(body, &mut pos, air_short)?;
        let new = read_net_item(body, &mut pos, air_short)?;
        if source == 2 && flags == Some(0) && new.0 != 0 && new.1 > 0 {
            thrown = Some(new);
        }
        // Fenêtre du sac : 0 dans les anciennes versions, 1 relevé avec le jeu 1.26.63
        if source == 0 && matches!(window, Some(0) | Some(-1) | Some(1)) && (s as usize) < 36 {
            slot = Some(s as usize);
        }
    }
    if pos != body.len() {
        return None;
    }
    let (id, count) = thrown?;
    Some(WorldDrop { id, count, slot })
}

#[cfg(test)]
mod key_drop_tests {
    use super::*;

    fn item(id: i16, count: u16) -> Vec<u8> {
        let mut v = id.to_le_bytes().to_vec();
        v.extend_from_slice(&count.to_le_bytes());
        v.extend_from_slice(&[0, 0, 0, 0]); // variante, pas d'identifiant de pile, bloc, données
        v
    }

    fn packet(air: &[u8]) -> Vec<u8> {
        let mut p = vec![0, 0, 2]; // pas de demande ancienne, transaction normale, deux actions
        p.extend_from_slice(&[2, 0, 0]); // monde, lâcher, case 0
        p.extend_from_slice(air);
        p.extend(item(5, 1));
        p.extend_from_slice(&[0, 0, 3]); // fenêtre 0 (sac), case 3
        p.extend(item(5, 1));
        p.extend_from_slice(air);
        p
    }

    #[test]
    fn key_drop_sent_by_the_real_game_is_read() {
        // Q avec 60 blocs en main (case 0), relevé dans le journal du serveur avec le jeu 1.26.63
        let h = "a71201011d010000020001000000b8fb3c0000008ded8cdc050a00000000000000000000b8fb3b0000008ded8cdc050a0000000000000000000002000100000000000000000000b8fb010000008ded8cdc050a00000000000000000000";
        let body: Vec<u8> = (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect();
        let id = i16::from_le_bytes([0xb8, 0xfb]);
        assert_eq!(
            read_world_drop(&body),
            Some(WorldDrop {
                id,
                count: 1,
                slot: Some(0)
            })
        );
        // Ce n'est ni un coup porté ni un bloc posé
        assert!(crate::bedrock::read_attack(&body).is_none());
    }

    #[test]
    fn key_drop_is_read_whatever_the_empty_item_looks_like() {
        let want = WorldDrop {
            id: 5,
            count: 1,
            slot: Some(3),
        };
        assert_eq!(read_world_drop(&packet(&item(0, 0))), Some(want));
        assert_eq!(read_world_drop(&packet(&[0, 0])), Some(want));
        // Un coup porté (type 3) n'est pas un lâcher
        let mut attack = packet(&[0, 0]);
        attack[1] = 3;
        assert_eq!(read_world_drop(&attack), None);
    }
}

#[cfg(test)]
mod bucket_transactions {
    use super::*;
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Seau utilisé (paquets relevés en jeu, 1.26.65) : la transaction commence par des
    /// objets. La lecture de secours, calée sur la position du joueur, trouve le bon bloc.
    #[test]
    fn bucket_clicks_are_read_from_the_player_position() {
        let player = (-10559.79f32, 65.62f32, -1774.15f32);
        let cases = [
            ("c35f01011d0202000202000100000200000000000000006d0101000000000a0000000000000000000000010000006b0110000000000a000000000000000000006b010f000000000a000000000000000000000001fda4017cd31b0100006b0110000000000a00000000000000000000b7f524c6723d8142be72ddc400008a3e0000803f0050673faa96eec1040100", (-10559, 62, -1770), 1),
            ("cb5f01011d0102020100010000026d0101000000000a000000000000000000006b0101000000000a00000000000000000000000181a5018001e31b0304006d0101000000000a000000000000000000002aff24c6723d8342a4c4ddc400c0163f0004233f0000803fe3f28d420100", (-10561, 64, -1778), 3),
        ];
        for (h, pos, face) in cases {
            let u = read_use_item_scan(&hex(h), player).expect("transaction non lue");
            assert_eq!((u.action, u.pos, u.face), (0, pos, face));
        }
    }
}

#[cfg(test)]
mod plugin_enchant_tests {
    use super::*;

    #[test]
    fn plugin_enchantments_show_in_the_description_not_in_the_game_list() {
        let id = crate::item::enchant::register_custom("essai_vampire", "Vampirisme", 3).unwrap();
        assert!(id >= crate::item::enchant::FIRST_CUSTOM);
        let sharpness = crate::item::enchant::ENCHANTS
            .iter()
            .find(|e| e.1 == "sharpness")
            .unwrap()
            .0;
        let ench = crate::item::Ench(0).with(id, 2).with(sharpness, 1);
        let extra = item_extra_full(0, ench.0, None, 0);
        let has = |needle: &[u8]| extra.windows(needle.len()).any(|w| w == needle);
        assert!(has("Vampirisme II".as_bytes()), "ligne de description");
        assert!(has(b"ench"), "l'enchantement du jeu reste");
        // (une seule entrée dans la liste « ench » : celle du jeu)
        let at = extra.windows(4).position(|w| w == b"ench").unwrap();
        assert_eq!(&extra[at + 5..at + 9], &1i32.to_le_bytes());
        // Seul, il garde l'éclat : une liste « ench » vide
        let alone = item_extra_full(0, crate::item::Ench(0).with(id, 1).0, None, 0);
        let at = alone.windows(4).position(|w| w == b"ench").expect("éclat");
        assert_eq!(&alone[at + 5..at + 9], &0i32.to_le_bytes());
    }
}

#[cfg(test)]
mod firework_tests {
    use super::*;
    use crate::item::firework::{plain_star, Rocket};

    #[test]
    fn rockets_and_stars_carry_their_explosions_to_the_game() {
        let rocket = Rocket {
            flight: 2,
            explosions: vec![plain_star(1)],
        };
        let label = crate::item::label::with_rocket(0, &rocket);
        let shown = crate::item::label::get(label).unwrap();
        let extra = item_extra_full(0, 0, Some(&shown), 0);
        assert_eq!(&extra[..3], &[0xff, 0xff, 0x01]);
        let mut pos = 3;
        let doc = crate::nbt::read_le(&extra, &mut pos).unwrap();
        let fw = doc.get("Fireworks").unwrap();
        assert_eq!(fw.get("Flight"), Some(&crate::nbt::Tag::Byte(2)));
        match fw.get("Explosions") {
            Some(crate::nbt::Tag::List(10, list)) => {
                assert_eq!(list.len(), 1);
                assert_eq!(
                    list[0].get("FireworkColor"),
                    Some(&crate::nbt::Tag::ByteArray(vec![1]))
                );
            }
            other => panic!("{:?}", other),
        }
        // (et rien de visible dans la description)
        assert!(crate::item::label::shown_lore(&shown.1).is_empty());

        let star = crate::item::label::with_star(0, &plain_star(15));
        let shown = crate::item::label::get(star).unwrap();
        let extra = item_extra_full(0, 0, Some(&shown), 15);
        let mut pos = 3;
        let doc = crate::nbt::read_le(&extra, &mut pos).unwrap();
        assert!(doc.get("FireworksItem").is_some());
        assert_eq!(
            doc.get("customColor"),
            Some(&crate::nbt::Tag::Int(0xfff0f0f0u32 as i32))
        );
    }
}
