//! Ce que les plugins voient du serveur pendant un appel : joueurs, objets, inventaires,
//! blocs à données, mondes, créatures, objets au sol, groupes de permissions, et la valeur
//! échangée avec Lua (`LVal`). Le serveur remplit ces photos ; l'hôte Lua (`lua`) les lit
//! sans jamais toucher au serveur lui-même.

use crate::plugin::manifest::PermDefault;

/// Valeur échangée avec Lua.
#[derive(Debug, Clone, PartialEq)]
pub enum LVal {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    /// Un joueur : devient un objet `Player` côté Lua
    Player(String),
    List(Vec<LVal>),
    Map(Vec<(&'static str, LVal)>),
    /// Table aux clés quelconques (état d'un événement)
    Obj(Vec<(String, LVal)>),
}

impl LVal {
    /// Valeur Lua d'une valeur JSON.
    pub fn from_json(v: &crate::json::Value) -> LVal {
        use crate::json::Value;
        match v {
            Value::Null => LVal::Nil,
            Value::Bool(b) => LVal::Bool(*b),
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => LVal::Int(*n as i64),
            Value::Num(n) => LVal::Num(*n),
            Value::Str(s) => LVal::Str(s.clone()),
            Value::Arr(items) => LVal::List(items.iter().map(LVal::from_json).collect()),
            Value::Obj(items) => LVal::Obj(
                items
                    .iter()
                    .map(|(k, v)| (k.clone(), LVal::from_json(v)))
                    .collect(),
            ),
        }
    }
}

/// État d'un joueur tel que les plugins le voient pendant un appel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerSnap {
    pub name: String,
    pub display_name: String,
    pub name_tag: String,
    pub health: f32,
    pub max_health: f32,
    /// Points d'absorption (cœurs jaunes)
    pub absorption: f32,
    pub food: f32,
    pub xp_level: i32,
    pub xp_progress: f32,
    pub pos: (f32, f32, f32),
    pub first_played: u64,
    /// Direction du regard, en degrés
    pub yaw: f32,
    pub pitch: f32,
    /// Nom de l'objet tenu en main (vide : main vide)
    pub held: String,
    /// Nom propre et description de cet objet (renommé à l'enclume, nommé par un plugin)
    pub held_label: (String, Vec<String>),
    /// Armure portée : casque, plastron, jambières, bottes (vide : rien)
    pub armor: [String; 4],
    /// Identifiant Xbox du joueur (vide s'il n'est pas vérifié)
    pub xuid: String,
    /// Adresse IP de sa connexion
    pub address: String,
    /// Joueurs qui lui sont cachés (pseudos en minuscules), et caché à tous
    pub hidden: Vec<String>,
    pub vanished: bool,
    /// Immobilisé par un plugin (`joueur:setImmobile`)
    pub immobile: bool,
    /// Commandes bloquées (`joueur:setInputPermission`), bits de `bedrock::INPUT_LOCKS`
    pub input_locks: u32,
    /// Ligne sous le pseudo (`joueur:setScoreTag`) ; vide : aucune
    pub score_tag: String,
    /// Temps d'aller-retour entre le serveur et son jeu, en millisecondes (`joueur:getPing`) ;
    /// None tant qu'aucune mesure n'est revenue
    pub ping: Option<u32>,
    /// En selle ou dans un bateau
    pub riding: bool,
    /// En vol (créatif, spectateur, ou vol permis), et les pieds sur un bloc
    pub flying: bool,
    /// Vol permis par un plugin en survie ou en aventure (`joueur:setAllowFlight`)
    pub allow_flight: bool,
    /// Pose depuis la seconde main permise par un plugin (`joueur:setOffhandPlacing`)
    pub offhand_placing: bool,
    pub on_ground: bool,
    /// Son skin accepte les pièces ajoutées par `joueur:addSkinPart`
    pub parts_ok: bool,
    /// Opérateur du serveur
    pub op: bool,
    /// Mode de jeu : 0 survie, 1 créatif, 2 aventure, 3 spectateur
    pub gamemode: i32,
    /// Permissions fixées pour ce joueur (elles priment sur la règle par défaut)
    pub perms: Vec<(String, bool)>,
    /// Ses groupes de permissions (selon son compte vérifié, pas seulement son pseudo)
    pub groups: Vec<String>,
    /// Le monde où il se trouve
    pub world: String,
    /// Ses inventaires (sac et barre, armure, seconde main, coffre de l'Ender)
    pub inv: Option<std::sync::Arc<InvSnap>>,
    /// Le skin annoncé par son jeu à la connexion (`joueur:getSkin`)
    pub skin: Option<SkinRef>,
}

/// Un skin partagé, comparé par adresse : la photo des joueurs est comparée à chaque tour, et
/// une image de skin pèse jusqu'à 1 Mo.
#[derive(Debug, Clone)]
pub struct SkinRef(pub std::sync::Arc<crate::player::Skin>);
impl PartialEq for SkinRef {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Un objet tel qu'un plugin le voit (dans un inventaire, un coffre…).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemSnap {
    pub name: String,
    pub count: u8,
    /// Variante (couleur d'un lit…) et usure d'un outil
    pub meta: u16,
    pub damage: u16,
    /// Nom propre et description
    pub custom: String,
    pub lore: Vec<String>,
    /// Enchantements : (nom du jeu, niveau)
    pub ench: Vec<(String, u8)>,
}

impl ItemSnap {
    /// Une case vide ?
    pub fn is_empty(&self) -> bool {
        self.count == 0 || self.name.is_empty()
    }

    /// Relit la fiche d'un objet envoyée par le préambule : « nom\tnom propre\tdescription
    /// (lignes séparées par \x1f)\tenchantements (nom=niveau,…)\tvariante\tusure ».
    pub fn from_sheet(sheet: &str, count: u8) -> ItemSnap {
        let mut parts = sheet.split('\t');
        let name = parts.next().unwrap_or("").trim().to_string();
        let custom = parts.next().unwrap_or("").to_string();
        let lore = parts
            .next()
            .unwrap_or("")
            .split('\u{1f}')
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect();
        let ench = parts
            .next()
            .unwrap_or("")
            .split(',')
            .filter_map(|p| p.split_once('='))
            .map(|(n, l)| (n.trim().to_string(), l.trim().parse::<u8>().unwrap_or(1)))
            .collect();
        let meta = parts
            .next()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let damage = parts
            .next()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let name = if name.is_empty() || name.contains(':') {
            name
        } else {
            format!("minecraft:{}", name)
        };
        ItemSnap {
            count: if name.is_empty() { 0 } else { count },
            name,
            meta,
            damage,
            custom,
            lore,
            ench,
        }
    }

    /// La table Lua de cet objet (nil pour une case vide).
    pub fn to_lval(&self) -> LVal {
        if self.is_empty() {
            return LVal::Nil;
        }
        let mut out = vec![
            ("name".to_string(), LVal::Str(self.name.clone())),
            ("count".to_string(), LVal::Int(self.count as i64)),
        ];
        if self.meta != 0 {
            out.push(("meta".to_string(), LVal::Int(self.meta as i64)));
        }
        if self.damage != 0 {
            out.push(("damage".to_string(), LVal::Int(self.damage as i64)));
        }
        if !self.custom.is_empty() {
            out.push(("customName".to_string(), LVal::Str(self.custom.clone())));
        }
        if !self.lore.is_empty() {
            out.push((
                "lore".to_string(),
                LVal::List(self.lore.iter().map(|l| LVal::Str(l.clone())).collect()),
            ));
        }
        if !self.ench.is_empty() {
            out.push((
                "enchantments".to_string(),
                LVal::Obj(
                    self.ench
                        .iter()
                        .map(|(n, l)| (n.clone(), LVal::Int(*l as i64)))
                        .collect(),
                ),
            ));
        }
        LVal::Obj(out)
    }
}

/// Les inventaires d'un joueur, tels que les plugins les voient.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InvSnap {
    /// Sac et barre d'objets : 36 cases, la barre d'abord (0 à 8)
    pub main: Vec<ItemSnap>,
    /// Casque, plastron, jambières, bottes
    pub armor: Vec<ItemSnap>,
    pub offhand: Vec<ItemSnap>,
    /// Coffre de l'Ender : 27 cases
    pub ender: Vec<ItemSnap>,
    /// Case de la barre tenue en main (0 à 8)
    pub selected: u8,
}

impl InvSnap {
    /// L'inventaire nommé : main, armor, offhand, ender.
    pub fn part(&self, which: &str) -> Option<&Vec<ItemSnap>> {
        match which {
            "main" => Some(&self.main),
            "armor" => Some(&self.armor),
            "offhand" => Some(&self.offhand),
            "ender" => Some(&self.ender),
            _ => None,
        }
    }

    pub fn part_mut(&mut self, which: &str) -> Option<&mut Vec<ItemSnap>> {
        match which {
            "main" => Some(&mut self.main),
            "armor" => Some(&mut self.armor),
            "offhand" => Some(&mut self.offhand),
            "ender" => Some(&mut self.ender),
            _ => None,
        }
    }
}

/// Un bloc porteur de données (coffre, four, panneau…), tel qu'un plugin le voit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TileSnap {
    /// Sorte de données, nom du jeu : « Chest », « Furnace », « Sign »…
    pub kind: String,
    /// Contenu, case par case (vide : le bloc n'a pas d'inventaire)
    pub items: Vec<ItemSnap>,
    /// Autres données : texte d'un panneau, cuisson d'un four… (clé, valeur)
    pub data: Vec<(String, LVal)>,
}

impl TileSnap {
    pub fn to_lval(&self) -> LVal {
        LVal::Obj(vec![
            ("kind".to_string(), LVal::Str(self.kind.clone())),
            ("size".to_string(), LVal::Int(self.items.len() as i64)),
            (
                "items".to_string(),
                LVal::List(self.items.iter().map(|i| i.to_lval()).collect()),
            ),
            ("data".to_string(), LVal::Obj(self.data.clone())),
        ])
    }
}

/// Les blocs à données d'un monde, rangés par chunk (x >> 4, z >> 4). Chaque chunk est
/// partagé : le serveur ne recopie que ceux qui ont changé.
pub type TileChunks = std::sync::Arc<
    std::collections::HashMap<
        (i32, i32),
        std::sync::Arc<std::collections::HashMap<(i32, i32, i32), TileSnap>>,
    >,
>;

/// L'état d'un monde que les plugins lisent : heure, météo, règles du jeu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameSnap {
    /// Heure du monde en ticks depuis sa création (le jour fait 24 000 ticks)
    pub time: i64,
    /// L'heure avance (règle doDaylightCycle)
    pub day_cycle: bool,
    /// « clear », « rain » ou « thunder », et ticks avant le prochain changement naturel
    pub weather: String,
    pub weather_left: u64,
    /// Règles du jeu : (nom, valeur)
    pub rules: Vec<(String, LVal)>,
    /// Difficulté du serveur : « peaceful », « easy », « normal » ou « hard »
    pub difficulty: String,
    /// Point d'apparition du monde (bloc sous les pieds + 1)
    pub spawn: (i32, i32, i32),
}

/// Une créature, telle qu'un plugin la voit dans la liste d'un monde.
#[derive(Debug, Clone, Default)]
pub struct MobSnap {
    pub id: i64,
    /// Créature du jeu dont elle a l'apparence
    pub looks: &'static str,
    /// Nom de sa fiche, pour une créature créée par un plugin
    pub custom: Option<String>,
    pub pos: (f32, f32, f32),
    pub health: f32,
    pub max_health: f32,
    pub baby: bool,
    pub name: String,
}

/// Un objet au sol, tel qu'un plugin le voit dans la liste d'un monde.
#[derive(Debug, Clone, Default)]
pub struct GroundSnap {
    pub id: i64,
    /// Nom de l'objet (« minecraft:diamond »)
    pub name: String,
    pub count: u8,
    pub pos: (f32, f32, f32),
    /// Plugin qui l'a lâché et son numéro de suivi (objet rendu par `monde:dropItem`)
    pub owner: Option<(std::sync::Arc<str>, i64)>,
}

/// Informations du serveur visibles depuis les plugins. Les listes sont partagées (Arc) :
/// cet état est recopié à chaque événement, pour chaque plugin, et le recopier pour de bon
/// coûtait plus d'une milliseconde par événement avec quelques centaines de joueurs.
#[derive(Clone, Default)]
pub struct Info {
    pub motd: String,
    pub players: std::sync::Arc<Vec<String>>,
    /// Position de chaque joueur, dans le même ordre que `players`.
    pub positions: std::sync::Arc<Vec<(f32, f32, f32)>>,
    /// Données des joueurs en jeu
    pub pdata: std::sync::Arc<Vec<PlayerSnap>>,
    /// Permissions déclarées par les plugins, avec leur règle par défaut
    pub perms: std::sync::Arc<Vec<(String, PermDefault)>>,
    /// Vue du monde, le temps d'un appel (lecture des blocs)
    pub world: Option<crate::world::WorldView>,
    /// Mondes ouverts, le principal en premier
    pub worlds: std::sync::Arc<Vec<String>>,
    /// Vue des autres mondes ouverts, le temps d'un appel
    pub others: Vec<(String, crate::world::WorldView)>,
    /// Noms des blocs et de leurs états
    pub blocks: Option<std::sync::Arc<crate::data::BlockNames>>,
    /// Créatures de chaque monde ouvert (photo du début du tick)
    pub mobs: std::sync::Arc<Vec<(String, Vec<MobSnap>)>>,
    /// Objets au sol de chaque monde ouvert (photo du début du tick)
    pub ground: std::sync::Arc<Vec<(String, Vec<GroundSnap>)>>,
    /// Blocs à données de chaque monde ouvert
    pub tiles: std::sync::Arc<Vec<(String, TileChunks)>>,
    /// Heure, météo et règles de chaque monde ouvert
    pub games: std::sync::Arc<Vec<(String, GameSnap)>>,
    /// Changements faits par le plugin pendant cet appel, pas encore appliqués par le
    /// serveur : ses propres lectures les voient déjà (monde, position → données ; None :
    /// plus de données)
    pub tile_edits: std::collections::HashMap<(String, (i32, i32, i32)), Option<TileSnap>>,
    /// Bannissements en cours : (cible, adresse IP ?, raison, par, fin en secondes ou -1)
    pub bans: std::sync::Arc<Vec<(String, bool, String, String, i64)>>,
    /// Groupes de permissions
    pub groups: std::sync::Arc<Vec<GroupSnap>>,
}

/// Un groupe de permissions (`permissions.yml`) tel que les plugins le voient.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupSnap {
    pub name: String,
    pub permissions: Vec<(String, bool)>,
    pub inherits: Vec<String>,
    /// Pseudos des membres, en minuscules
    pub members: Vec<String>,
    /// Groupe de tous les joueurs
    pub default: bool,
}

/// Un joueur a-t-il cette permission ? Réglage propre au joueur d'abord, puis règle par
/// défaut de la permission ; une permission inconnue est réservée aux opérateurs.
pub fn has_permission(p: &PlayerSnap, declared: &[(String, PermDefault)], node: &str) -> bool {
    crate::permission::check(p.op, &p.perms, declared, node)
}
