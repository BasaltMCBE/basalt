//! `Tile` : la base des données attachées à un bloc.

use crate::block::TileType;
use crate::inventory::{BaseInventory, Inventory};
use crate::nbt::Tag;

/// Ce dont une tile a besoin du serveur : le catalogue des objets et des numéros de pile.
pub trait TileContext {
    /// Ce dont un bloc à données a besoin du serveur : noms et identifiants des objets.
    fn name_of(&self, id: i16) -> Option<String>;
    fn id_of(&self, name: &str) -> Option<i16>;
    fn next_net_id(&mut self) -> i32;
    /// Alambic : ce que devient ce flacon (objet, variante) avec cet ingrédient, d'après les
    /// recettes du jeu. Rien sans les données du jeu.
    fn brew(&self, _bottle: (i16, u16), _reagent: i16) -> Option<(i16, u16)> {
        None
    }
}

pub trait Tile {
    /// Sorte de données (coffre, four, panneau…).
    fn tile_type(&self) -> TileType;

    /// Identifiant de ces données dans le jeu (« Chest », « Furnace », « Sign »…).
    fn network_id(&self) -> &'static str;

    // ---- hérité par toutes les tiles, redéfini au besoin ------------------------

    /// Inventaire porté par le bloc, s'il en a un.
    fn inventory(&self) -> Option<&dyn Inventory> {
        None
    }

    /// Version modifiable de `inventory`.
    fn inventory_mut(&mut self) -> Option<&mut dyn Inventory> {
        None
    }

    /// Appelé vingt fois par seconde. Renvoie vrai si quelque chose a changé.
    fn tick(&mut self, _ctx: &mut dyn TileContext) -> bool {
        false
    }

    /// Jauges à afficher sur l'écran du bloc : (cuisson, cuisson totale, feu restant, feu total).
    fn gauges(&self) -> Option<(u32, u32, u32, u32)> {
        None
    }

    /// Alambic : (ticks restants de la préparation, préparations que permet encore la poudre).
    fn brewing(&self) -> Option<(u32, u32)> {
        None
    }

    /// Apparence du bloc qui vient de changer : (flacons posés sur l'alambic, un bit par
    /// flacon ; une préparation vient de finir). None : rien à montrer de neuf.
    fn look_change(&mut self) -> Option<(u8, bool)> {
        None
    }

    /// Juke-box, feu de camp, pot de fleurs, lutrin, bloc musical : leurs données.
    fn as_holder_mut(&mut self) -> Option<&mut super::HolderTile> {
        None
    }

    /// Générateur de monstres : la créature qu'il fait naître et ses réglages.
    fn as_spawner(&self) -> Option<&super::SpawnerTile> {
        None
    }
    fn as_spawner_mut(&mut self) -> Option<&mut super::SpawnerTile> {
        None
    }

    /// Bloc de commande : sa commande et ses réglages.
    fn as_command(&self) -> Option<&super::CommandTile> {
        None
    }
    fn as_command_mut(&mut self) -> Option<&mut super::CommandTile> {
        None
    }

    /// Signal qu'un comparateur lit de ce bloc quand ce n'est pas un conteneur (bloc de
    /// commande : ses réussites). None : rien de particulier.
    fn comparator_signal(&self) -> Option<u8> {
        None
    }

    /// Feu de camp : les aliments qui viennent de finir de cuire (retirés du bloc).
    fn take_cooked(&mut self) -> Vec<crate::item::ItemStack> {
        Vec::new()
    }

    /// Four allumé (vrai) ou éteint ; None pour ce qui n'est pas un four.
    fn lit(&self) -> Option<bool> {
        None
    }

    /// Données à montrer aux joueurs (BlockActorData) pour que le bloc s'affiche bien : tête
    /// tournée, bannière colorée. None : le bloc s'affiche seul.
    fn client_tag(&self, _pos: (i32, i32, i32)) -> Option<Tag> {
        None
    }

    /// Ruche : les abeilles rentrées, (ticks avant de ressortir, chargée de nectar).
    fn bees(&self) -> Option<&Vec<(u32, bool)>> {
        None
    }
    fn bees_mut(&mut self) -> Option<&mut Vec<(u32, bool)>> {
        None
    }

    /// État propre à sauvegarder, en plus de l'inventaire : (clé NBT, valeur).
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        Vec::new()
    }

    /// Relit une clé enregistrée par `save_extra`.
    fn load_extra(&mut self, _key: &str, _value: &Tag) {}

    /// L'autre moitié d'un coffre double : ses coordonnées x et z (même hauteur).
    fn pair(&self) -> Option<(i32, i32)> {
        None
    }

    /// Unit ce coffre à un voisin, ou le sépare (None).
    fn set_pair(&mut self, _pair: Option<(i32, i32)>) {}

    /// Coffre posé en étant accroupi : il reste simple, même contre un autre coffre.
    fn alone(&self) -> bool {
        false
    }
    fn set_alone(&mut self, _alone: bool) {}
}

/// Coffre, tonneau, boîte de Shulker, entonnoir, distributeur, dropper, alambic : un
/// inventaire, sans autre état.
pub struct ContainerTile {
    kind: TileType,
    inventory: BaseInventory,
    /// L'autre moitié d'un coffre double (x, z), et ce qui a été relu du fichier
    pair: Option<(i32, i32)>,
    read: (Option<i32>, Option<i32>),
    alone: bool,
}

impl ContainerTile {
    /// Conteneur vide de la bonne taille pour cette sorte de bloc.
    pub fn new(kind: TileType) -> ContainerTile {
        let (label, size) = match kind {
            TileType::Hopper => ("entonnoir", 5),
            TileType::Dispenser => ("distributeur", 9),
            TileType::Dropper => ("dropper", 9),
            TileType::Crafter => ("crafter", 9),
            TileType::BrewingStand => ("alambic", 5),
            TileType::Barrel => ("tonneau", 27),
            TileType::ShulkerBox => ("boîte de Shulker", 27),
            _ => ("coffre", 27),
        };
        ContainerTile {
            kind,
            inventory: BaseInventory::new(label, size),
            pair: None,
            read: (None, None),
            alone: false,
        }
    }
}

impl Tile for ContainerTile {
    /// Les conteneurs simples ne gardent rien d'autre que leur inventaire.
    fn tile_type(&self) -> TileType {
        self.kind
    }
    fn network_id(&self) -> &'static str {
        match self.kind {
            TileType::Hopper => "Hopper",
            TileType::Dispenser => "Dispenser",
            TileType::Dropper => "Dropper",
            TileType::Crafter => "Crafter",
            TileType::BrewingStand => "BrewingStand",
            TileType::Barrel => "Barrel",
            TileType::ShulkerBox => "ShulkerBox",
            _ => "Chest",
        }
    }
    fn inventory(&self) -> Option<&dyn Inventory> {
        Some(&self.inventory)
    }
    fn inventory_mut(&mut self) -> Option<&mut dyn Inventory> {
        Some(&mut self.inventory)
    }
    fn pair(&self) -> Option<(i32, i32)> {
        self.pair
    }
    fn set_pair(&mut self, pair: Option<(i32, i32)>) {
        self.pair = pair;
    }
    fn alone(&self) -> bool {
        self.alone
    }
    fn set_alone(&mut self, alone: bool) {
        self.alone = alone;
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        match self.pair {
            Some((x, z)) => vec![("pairx", Tag::Int(x)), ("pairz", Tag::Int(z))],
            None if self.alone => vec![("alone", Tag::Byte(1))],
            None => Vec::new(),
        }
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        if key == "alone" {
            self.alone = matches!(value, Tag::Byte(1));
        }
        if let Tag::Int(v) = value {
            match key {
                "pairx" => self.read.0 = Some(*v),
                "pairz" => self.read.1 = Some(*v),
                _ => {}
            }
            if let (Some(x), Some(z)) = self.read {
                self.pair = Some((x, z));
            }
        }
    }
}

/// Panneau : son texte.
#[derive(Default)]
pub struct SignTile {
    text: String,
}

impl SignTile {
    /// Panneau vide.
    pub fn new() -> SignTile {
        SignTile::default()
    }

    /// Texte du panneau.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Quatre lignes au plus, sans caractères de contrôle.
    pub fn set_text(&mut self, text: &str) {
        let lines: Vec<String> = text
            .lines()
            .take(4)
            .map(|l| l.chars().filter(|c| !c.is_control()).take(64).collect())
            .collect();
        self.text = lines.join("\n");
    }
}

impl Tile for SignTile {
    /// Un panneau ne garde que son texte.
    fn tile_type(&self) -> TileType {
        TileType::Sign
    }
    fn network_id(&self) -> &'static str {
        "Sign"
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        vec![("Text", Tag::string(&self.text))]
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        if let ("Text", Some(text)) = (key, value.as_str()) {
            self.set_text(text);
        }
    }
    /// Le texte montré aux joueurs : face avant (la face arrière reste vide).
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        let side = |text: &str| {
            Tag::compound(vec![
                ("Text", Tag::string(text)),
                ("TextOwner", Tag::string("")),
                ("SignTextColor", Tag::Int(-16_777_216)),
                ("IgnoreLighting", Tag::Byte(0)),
                ("HideGlowOutline", Tag::Byte(0)),
                ("PersistFormatting", Tag::Byte(1)),
            ])
        };
        Some(Tag::compound(vec![
            ("id", Tag::string("Sign")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
            ("FrontText", side(&self.text)),
            ("BackText", side("")),
            ("IsWaxed", Tag::Byte(0)),
            ("isMovable", Tag::Byte(1)),
        ]))
    }
}

/// Lit : sa couleur (0 blanc … 14 rouge, 15 noir), celle de l'objet qui l'a posé.
#[derive(Default)]
pub struct BedTile {
    pub color: u8,
}

impl Tile for BedTile {
    fn tile_type(&self) -> TileType {
        TileType::Bed
    }
    fn network_id(&self) -> &'static str {
        "Bed"
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        vec![("color", Tag::Byte(self.color as i8))]
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        if let ("color", Some(c)) = (key, value.as_i64()) {
            self.color = c.clamp(0, 15) as u8;
        }
    }
}

/// Abeilles dans une ruche (ou un nid) : trois au plus.
#[derive(Default)]
pub struct BeehiveTile {
    pub bees: Vec<(u32, bool)>,
}

/// Abeilles qu'une ruche peut abriter
pub const HIVE_ROOM: usize = 3;

impl Tile for BeehiveTile {
    fn tile_type(&self) -> TileType {
        TileType::Beehive
    }
    fn network_id(&self) -> &'static str {
        "Beehive"
    }
    fn bees(&self) -> Option<&Vec<(u32, bool)>> {
        Some(&self.bees)
    }
    fn bees_mut(&mut self) -> Option<&mut Vec<(u32, bool)>> {
        Some(&mut self.bees)
    }
    /// Le temps passe pour les abeilles rentrées (elles ne ressortent qu'au feu vert du serveur)
    fn tick(&mut self, _ctx: &mut dyn TileContext) -> bool {
        for bee in self.bees.iter_mut() {
            bee.0 = bee.0.saturating_sub(1);
        }
        false
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        let list: Vec<Tag> = self
            .bees
            .iter()
            .map(|(t, n)| {
                Tag::compound(vec![
                    ("Ticks", Tag::Int(*t as i32)),
                    ("Nectar", Tag::Byte(*n as i8)),
                ])
            })
            .collect();
        vec![(
            "BasaltBees",
            if list.is_empty() {
                Tag::List(10, Vec::new())
            } else {
                Tag::list_of(list)
            },
        )]
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        if key == "BasaltBees" {
            for bee in value.as_list().unwrap_or(&[]).iter().take(HIVE_ROOM) {
                let ticks = bee
                    .get("Ticks")
                    .and_then(|t| t.as_i64())
                    .unwrap_or(0)
                    .clamp(0, 24_000) as u32;
                let nectar = bee.get("Nectar").and_then(|t| t.as_i64()).unwrap_or(0) != 0;
                self.bees.push((ticks, nectar));
            }
        }
    }
}

/// Tête de créature. Sa sorte est celle de son bloc (`skeleton_skull`, `zombie_head`…) ; le
/// jeu attend aussi `SkullType`, et pour une tête posée au sol son orientation (`Rotation`,
/// en degrés, par seizièmes de tour). Noms et types des champs : ceux de PocketMine (MobHead).
#[derive(Default)]
pub struct SkullTile {
    pub kind: i8,
    /// Orientation au sol, de 0 à 15
    pub rot: u8,
}

/// `SkullType` d'après le nom du bloc (numérotation du jeu, celle de PocketMine).
pub fn skull_kind(short: &str) -> i8 {
    match short {
        "wither_skeleton_skull" => 1,
        "zombie_head" => 2,
        "player_head" => 3,
        "creeper_head" => 4,
        "dragon_head" => 5,
        "piglin_head" => 6,
        _ => 0,
    }
}

impl Tile for SkullTile {
    fn tile_type(&self) -> TileType {
        TileType::Skull
    }
    fn network_id(&self) -> &'static str {
        "Skull"
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        vec![
            ("SkullType", Tag::Byte(self.kind)),
            ("Rotation", Tag::Float(self.rot as f32 * 22.5)),
        ]
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        match key {
            "SkullType" => self.kind = value.as_i64().unwrap_or(0).clamp(0, 6) as i8,
            "Rotation" => {
                let deg = match value {
                    Tag::Float(f) => *f as f64,
                    other => other.as_i64().unwrap_or(0) as f64,
                };
                if deg.is_finite() {
                    self.rot = ((deg * 16.0 / 360.0 + 0.5).floor() as i64 & 15) as u8;
                }
            }
            "Rot" => self.rot = (value.as_i64().unwrap_or(0) & 15) as u8,
            _ => {}
        }
    }
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        Some(Tag::compound(vec![
            ("id", Tag::string("Skull")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
            ("SkullType", Tag::Byte(self.kind)),
            ("Rotation", Tag::Float(self.rot as f32 * 22.5)),
            ("MouthMoving", Tag::Byte(0)),
            ("MouthTickCount", Tag::Int(0)),
            ("isMovable", Tag::Byte(1)),
        ]))
    }
}

/// Bannière. `Base` : sa couleur, numérotée à l'envers comme la variante de l'objet bannière
/// (0 noire… 15 blanche), si bien que `Base` vaut la variante de l'objet posé. Les motifs
/// (`Patterns`) d'une bannière venue d'un monde du jeu sont gardés et renvoyés tels quels ;
/// Basalt ne garde pas de données dans les objets, une bannière cassée rend sa couleur seule.
#[derive(Default)]
pub struct BannerTile {
    pub base: i32,
    /// 0 normale, 1 bannière de pillard
    pub kind: i32,
    pub patterns: Option<Tag>,
}

impl Tile for BannerTile {
    fn tile_type(&self) -> TileType {
        TileType::Banner
    }
    fn network_id(&self) -> &'static str {
        "Banner"
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        let mut out = vec![("Base", Tag::Int(self.base)), ("Type", Tag::Int(self.kind))];
        if let Some(p) = &self.patterns {
            out.push(("Patterns", p.clone()));
        }
        out
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        match key {
            "Base" => self.base = value.as_i64().unwrap_or(0).clamp(0, 15) as i32,
            "Type" => self.kind = value.as_i64().unwrap_or(0).clamp(0, 1) as i32,
            "Patterns" if value.as_list().map(|l| l.len() <= 16).unwrap_or(false) => {
                self.patterns = Some(value.clone())
            }
            _ => {}
        }
    }
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        let mut fields = vec![
            ("id", Tag::string("Banner")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
            ("Base", Tag::Int(self.base)),
            ("Type", Tag::Int(self.kind)),
            ("isMovable", Tag::Byte(1)),
        ];
        if let Some(p) = &self.patterns {
            fields.push(("Patterns", p.clone()));
        }
        Some(Tag::compound(fields))
    }
}

/// Bloc qui a des données propres que le serveur ne gère pas encore en détail (lit,
/// bannière, tête, balise…) : sa présence est notée, rien de plus.
pub struct GenericTile {
    kind: TileType,
}

impl Tile for GenericTile {
    /// Coffre (ou coffre de l'Ender, qui a un autre nom dans le jeu).
    fn tile_type(&self) -> TileType {
        self.kind
    }
    fn network_id(&self) -> &'static str {
        if self.kind == TileType::EnderChest {
            "EnderChest"
        } else {
            "Unknown"
        }
    }
}

/// Crée les données d'un bloc qui vient d'être posé. `None` pour les blocs dont le serveur
/// n'a rien à retenir.
pub fn create(kind: TileType) -> Option<Box<dyn Tile>> {
    Some(match kind {
        TileType::Chest
        | TileType::Barrel
        | TileType::ShulkerBox
        | TileType::Hopper
        | TileType::Dispenser
        | TileType::Dropper
        | TileType::Crafter => Box::new(ContainerTile::new(kind)),
        TileType::BrewingStand => Box::new(super::brewing::BrewingTile::new()),
        TileType::Furnace | TileType::BlastFurnace | TileType::Smoker => {
            Box::new(super::furnace::FurnaceTile::new(kind))
        }
        TileType::Sign => Box::new(SignTile::new()),
        TileType::Bed => Box::new(BedTile::default()),
        TileType::Beehive => Box::new(BeehiveTile::default()),
        TileType::Skull => Box::new(SkullTile::default()),
        TileType::Banner => Box::new(BannerTile::default()),
        TileType::EnderChest => Box::new(GenericTile { kind }),
        TileType::MobSpawner => Box::new(super::spawner::SpawnerTile::default()),
        TileType::Jukebox
        | TileType::Campfire
        | TileType::FlowerPot
        | TileType::Lectern
        | TileType::Noteblock
        | TileType::ItemFrame => Box::new(super::holder::HolderTile::new(kind)),
        TileType::CommandBlock => Box::new(super::command::CommandTile::default()),
        TileType::Other => return None,
    })
}

/// Nom d'un type dans le fichier de sauvegarde, et l'inverse.
pub(super) fn type_name(kind: TileType) -> &'static str {
    match kind {
        TileType::Chest => "Chest",
        TileType::Barrel => "Barrel",
        TileType::ShulkerBox => "ShulkerBox",
        TileType::EnderChest => "EnderChest",
        TileType::Furnace => "Furnace",
        TileType::BlastFurnace => "BlastFurnace",
        TileType::Smoker => "Smoker",
        TileType::Hopper => "Hopper",
        TileType::Dispenser => "Dispenser",
        TileType::Dropper => "Dropper",
        TileType::Crafter => "Crafter",
        TileType::BrewingStand => "BrewingStand",
        TileType::Sign => "Sign",
        TileType::Bed => "Bed",
        TileType::Beehive => "Beehive",
        TileType::Skull => "Skull",
        TileType::Banner => "Banner",
        TileType::Jukebox => "Jukebox",
        TileType::Campfire => "Campfire",
        TileType::FlowerPot => "FlowerPot",
        TileType::Lectern => "Lectern",
        TileType::Noteblock => "Music",
        TileType::ItemFrame => "ItemFrame",
        TileType::MobSpawner => "MobSpawner",
        TileType::CommandBlock => "CommandBlock",
        TileType::Other => "Other",
    }
}

/// Sorte de données d'après leur nom dans le jeu (« Chest », « Furnace »…).
pub(super) fn type_from(name: &str) -> Option<TileType> {
    const ALL: [TileType; 25] = [
        TileType::CommandBlock,
        TileType::MobSpawner,
        TileType::Crafter,
        TileType::ItemFrame,
        TileType::Noteblock,
        TileType::Jukebox,
        TileType::Campfire,
        TileType::FlowerPot,
        TileType::Lectern,
        TileType::Bed,
        TileType::Beehive,
        TileType::Skull,
        TileType::Banner,
        TileType::Chest,
        TileType::Barrel,
        TileType::ShulkerBox,
        TileType::EnderChest,
        TileType::Furnace,
        TileType::BlastFurnace,
        TileType::Smoker,
        TileType::Hopper,
        TileType::Dispenser,
        TileType::Dropper,
        TileType::BrewingStand,
        TileType::Sign,
    ];
    ALL.iter().copied().find(|k| type_name(*k) == name)
}
