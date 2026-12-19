//! `Player` : un joueur. Il hérite de `Human` (faim, expérience), donc de `Living` (vie) et
//! d'`Entity` (position, texte au-dessus de la tête), et ajoute ce qui tient au compte :
//! pseudo, nom affiché, permissions, dates de visite, inventaire sauvegardé.
//!
//! Le cycle est le même pour tous : `load` (ou `new` à la première visite) quand le joueur
//! entre, `save` quand il part, à intervalles réguliers et à l'arrêt du serveur.

pub mod gamemode;
pub mod properties;
pub mod skin;
pub use gamemode::GameMode;
pub use skin::{Skin, SkinAnimation};

use std::path::{Path, PathBuf};

pub use crate::entity::clean_text;
use crate::entity::{extends, Human};
use crate::nbt::{self, Tag};

/// Objet rangé dans l'inventaire sauvegardé : (conteneur, emplacement, nom de l'objet, quantité).
/// L'objet est noté par son nom, valable d'une version du jeu à l'autre.
pub type SavedItem = (String, u8, String, u8);

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub human: Human,
    /// Pseudo du compte : identifie le joueur et son fichier
    pub name: String,
    /// Compte Xbox vérifié à qui ces données appartiennent (vide : jamais vérifié). Le
    /// fichier d'un compte vérifié porte ce numéro, pas le pseudo : il suit le joueur qui
    /// change de pseudo, et celui qui reprend un ancien pseudo n'en hérite pas.
    pub xuid: String,
    /// Nom montré dans le chat et les messages du serveur
    pub display_name: String,
    /// Vrai si une position a déjà été enregistrée
    pub has_pos: bool,
    /// Première et dernière visite (secondes Unix)
    pub first_played: u64,
    pub last_played: u64,
    pub items: Vec<SavedItem>,
    /// Variante et usure des objets qui en ont : (conteneur, case, variante, usure)
    pub kinds: Vec<(String, u8, u16, u16, u64)>,
    /// Nom et description des objets qui en portent : (conteneur, case, nom, lignes)
    pub labels: Vec<(String, u8, String, Vec<String>)>,
    /// Permissions fixées pour ce joueur : (nom, accordée)
    pub permissions: Vec<(String, bool)>,
    /// Mode de jeu (0 survie, 1 créatif) ; None : celui du serveur
    pub game_type: Option<i32>,
    /// Dossier du monde où le joueur se trouvait
    pub world: String,
    /// Direction du regard : (orientation, inclinaison), en degrés
    pub rotation: (f32, f32),
    /// Point de réapparition : le lit où le joueur a dormi (ou cliqué)
    pub spawn: Option<(i32, i32, i32)>,
    /// Monde où se trouve ce lit (vide : le monde principal)
    pub spawn_world: String,
    /// Effets en cours au départ : (effet, niveau, ticks restants) à la suite
    pub effects: Vec<i32>,
    /// Points d'absorption (cœurs jaunes) qu'il lui restait en partant
    pub absorption: f32,
    /// Case de la barre d'objets qu'il avait en main (0 à 8)
    pub selected: u8,
    /// Recettes débloquées dans son livre de recettes (règle recipesUnlock), triées
    pub recipes: Vec<String>,
}
extends!(Player, human, Human);

/// Hauteur des yeux d'un joueur au-dessus de ses pieds.
pub const EYE_HEIGHT: f32 = 1.62;

/// Ancien nom de `Player`.
pub type PlayerData = Player;

/// Ancien nom de fichier d'un pseudo : tout caractère inhabituel devenait « _ », si bien que
/// deux pseudos différents (« Jean Dupont » et « Jean_Dupont », ou deux pseudos de même
/// longueur écrits dans un autre alphabet) partageaient le même fichier. Gardé pour
/// reprendre les fichiers déjà écrits.
fn lossy_file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .take(32)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "{}.dat",
        if safe.is_empty() {
            "_".to_string()
        } else {
            safe
        }
    )
}

/// Nom de fichier sûr pour un pseudo, et propre à ce pseudo : un pseudo fait de lettres sans
/// accent, de chiffres, de `_` et de `-` donne son nom en minuscules ; tout autre reçoit en
/// plus une empreinte du pseudo exact (`jean_dupont~1f3a….dat`), pour que deux pseudos
/// différents n'aient jamais le même fichier.
fn file_name(name: &str) -> String {
    let lossy = lossy_file_name(name);
    let plain = !name.is_empty()
        && name.chars().count() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if plain {
        return lossy;
    }
    let digest = crate::security::crypto::sha256(name.to_lowercase().as_bytes());
    let print: String = digest
        .iter()
        .take(8)
        .map(|b| format!("{:02x}", b))
        .collect();
    format!("{}~{}.dat", lossy.trim_end_matches(".dat"), print)
}

/// Un XUID tel que Xbox les donne : des chiffres, vingt au plus.
fn sound_xuid(xuid: &str) -> bool {
    !xuid.is_empty() && xuid.len() <= 20 && xuid.bytes().all(|b| b.is_ascii_digit())
}

impl Player {
    /// Initialisation d'un joueur qui vient pour la première fois.
    pub fn new(name: &str, now: u64) -> PlayerData {
        Player {
            human: Human::new(name),
            name: name.to_string(),
            xuid: String::new(),
            display_name: name.to_string(),
            has_pos: false,
            first_played: now,
            last_played: now,
            items: Vec::new(),
            permissions: Vec::new(),
            game_type: None,
            world: String::new(),
            rotation: (0.0, 0.0),
            spawn: None,
            spawn_world: String::new(),
            kinds: Vec::new(),
            labels: Vec::new(),
            effects: Vec::new(),
            absorption: 0.0,
            selected: 0,
            recipes: Vec::new(),
        }
    }

    /// Fichier de sauvegarde d'un joueur d'après son pseudo (compte non vérifié).
    pub fn path(dir: &Path, name: &str) -> PathBuf {
        dir.join("players").join(file_name(name))
    }

    /// Fichier de sauvegarde d'un compte Xbox vérifié. (Le point du nom ne peut pas venir
    /// d'un pseudo : aucun fichier nommé d'après un pseudo ne prend cette place.)
    pub fn xuid_path(dir: &Path, xuid: &str) -> PathBuf {
        dir.join("players").join(format!("xuid.{}.dat", xuid))
    }

    /// Le fichier de ce joueur : celui de son compte vérifié, sinon celui de son pseudo.
    pub fn file(&self, dir: &Path) -> PathBuf {
        if sound_xuid(&self.xuid) {
            Self::xuid_path(dir, &self.xuid)
        } else {
            Self::path(dir, &self.name)
        }
    }

    /// Charge le joueur qui se présente sous ce pseudo, avec ce compte Xbox vérifié (`xuid`
    /// vide : compte non vérifié). Les fichiers d'avant sont repris une fois, puis déplacés :
    /// - compte vérifié : son fichier `xuid.<n>.dat` ; à défaut le fichier de son pseudo, s'il
    ///   n'appartient pas déjà à un autre compte (le pseudo a pu changer de mains) ;
    /// - compte non vérifié : le fichier de son pseudo, s'il n'appartient pas à un compte
    ///   vérifié ; à défaut l'ancien fichier au nom approché, s'il n'est pas noté au nom d'un
    ///   autre pseudo.
    pub fn load_for(dir: &Path, name: &str, xuid: &str) -> Result<Option<Player>, String> {
        let verified = sound_xuid(xuid);
        if verified {
            if let Some(mut p) = Self::load_at(&Self::xuid_path(dir, xuid), name)? {
                p.xuid = xuid.to_string();
                return Ok(Some(p));
            }
        }
        let exact = Self::path(dir, name);
        let lossy = dir.join("players").join(lossy_file_name(name));
        let mut places = vec![exact.clone()];
        if lossy != exact {
            places.push(lossy);
        }
        for place in &places {
            let Some((mut p, owner)) = Self::load_owned(place, name)? else {
                continue;
            };
            let theirs = if verified {
                p.xuid.is_empty() || p.xuid == xuid
            } else {
                p.xuid.is_empty()
            };
            // (pas le fichier d'un autre pseudo : l'ancien nom approché en confondait)
            let same_name = owner
                .as_deref()
                .is_none_or(|o| o.is_empty() || o.to_lowercase() == name.to_lowercase());
            if !theirs || !same_name {
                continue;
            }
            p.xuid = if verified {
                xuid.to_string()
            } else {
                String::new()
            };
            // Rangé à sa nouvelle place : l'ancien fichier ne sert plus à personne d'autre
            let target = p.file(dir);
            if target != *place {
                for ext in ["dat", "nbt", "txt"] {
                    let from = place.with_extension(ext);
                    if from.is_file() {
                        let _ = std::fs::rename(&from, target.with_extension(ext));
                    }
                }
            }
            return Ok(Some(p));
        }
        Ok(None)
    }

    /// Lit un fichier de joueur et le pseudo qui y est noté (fichiers récents).
    pub fn load_owned(path: &Path, name: &str) -> Result<Option<(Player, Option<String>)>, String> {
        let owner = nbt::load_file(path)?.and_then(|doc| {
            doc.get("Basalt")
                .and_then(|b| b.str_of("Name"))
                .map(|s| s.to_string())
        });
        Ok(Self::load_at(path, name)?.map(|p| (p, owner)))
    }

    /// Remet chaque valeur dans ses bornes (fichier modifié à la main, plugin maladroit…).
    pub fn sanitize(&mut self) {
        self.human.sanitize();
        self.display_name = clean_text(&self.display_name, 64);
        if self.display_name.is_empty() {
            self.display_name = self.name.clone();
        }
        if !self.has_valid_position() {
            self.has_pos = false;
        }
    }

    /// Chargement depuis `players/<pseudo>.dat`, au format de PocketMine (NBT compressé, mêmes
    /// noms de champs). À défaut, les anciens fichiers de Basalt (`.nbt`, puis `.txt`) sont
    /// relus une dernière fois. `Ok(None)` : le joueur n'a pas encore de fichier.
    pub fn load(dir: &Path, name: &str) -> Result<Option<Player>, String> {
        Self::load_at(&Self::path(dir, name), name)
    }

    /// Charge le fichier de joueur rangé à cet endroit (voir `load`).
    pub fn load_at(path: &Path, name: &str) -> Result<Option<Player>, String> {
        if let Some(doc) = nbt::load_file(path)? {
            return Ok(Some(Self::from_nbt(&doc, name, false)));
        }
        if let Some(doc) = nbt::load_file(&path.with_extension("nbt"))? {
            return Ok(Some(Self::from_nbt(&doc, name, true)));
        }
        Self::load_legacy(&path.with_extension("txt"), name)
    }

    /// Lit un joueur. `old` : ancien format de Basalt (hauteur des yeux, dates en secondes).
    /// Les deux jeux de noms sont compris ; ceux de PocketMine passent en premier.
    fn from_nbt(doc: &Tag, name: &str, old: bool) -> Player {
        let mut p = Player::new(name, 0);
        let own = doc.get("Basalt");
        let text = |key: &str| {
            own.and_then(|o| o.str_of(key))
                .or_else(|| doc.str_of(key))
                .map(|s| s.to_string())
        };
        let num = |keys: &[&str]| {
            keys.iter()
                .find_map(|k| doc.get(k).and_then(|t| t.as_f32()))
        };
        let int = |keys: &[&str]| {
            keys.iter()
                .find_map(|k| doc.get(k).and_then(|t| t.as_i64()))
        };
        if let Some(v) = text("DisplayName") {
            p.display_name = v;
        }
        if let Some(v) = own.and_then(|o| o.str_of("Xuid")).filter(|x| sound_xuid(x)) {
            p.xuid = v.to_string();
        }
        if let Some(v) = doc.str_of("NameTag") {
            p.name_tag = v.to_string();
        }
        p.max_health = own
            .and_then(|o| o.get("MaxHealth"))
            .or_else(|| doc.get("MaxHealth"))
            .and_then(|t| t.as_f32())
            .unwrap_or(p.max_health);
        p.health = num(&["Health"]).unwrap_or(p.health);
        p.food = num(&["foodLevel", "Food"]).unwrap_or(p.food);
        p.xp_level = int(&["XpLevel"]).unwrap_or(0).clamp(0, i32::MAX as i64) as i32;
        p.xp_progress = num(&["XpP", "XpProgress"]).unwrap_or(0.0);
        p.selected = int(&["SelectedInventorySlot"]).unwrap_or(0).clamp(0, 8) as u8;
        p.absorption = num(&["AbsorptionAmount"])
            .filter(|a| a.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1024.0);
        if let Some(Tag::IntArray(list)) = doc.get("BasaltEffects") {
            p.effects = list.iter().copied().take(96).collect();
        }
        if let Some(list) = doc.get("BasaltRecipes").and_then(|t| t.as_list()) {
            p.recipes = list
                .iter()
                .filter_map(|t| t.as_str())
                .filter(|r| r.len() <= 128)
                .take(20_000)
                .map(|r| r.to_string())
                .collect();
            p.recipes.sort();
            p.recipes.dedup();
        }
        // PocketMine note les dates en millisecondes
        let date = |ms: &str, secs: &str| {
            int(&[ms])
                .map(|v| v / 1000)
                .or_else(|| int(&[secs]))
                .unwrap_or(0)
                .max(0) as u64
        };
        p.first_played = date("firstPlayed", "FirstPlayed");
        p.last_played = date("lastPlayed", "LastPlayed");
        p.game_type = int(&["playerGameType"])
            .filter(|g| (0..=1).contains(g))
            .map(|g| g as i32);
        p.world = doc
            .str_of("Level")
            .map(|s| clean_text(s, 64))
            .unwrap_or_default();
        if let (Some(x), Some(y), Some(z)) = (int(&["SpawnX"]), int(&["SpawnY"]), int(&["SpawnZ"]))
        {
            if x.abs() < 30_000_000 && z.abs() < 30_000_000 && (-64..=320).contains(&y) {
                p.spawn = Some((x as i32, y as i32, z as i32));
                p.spawn_world = doc
                    .str_of("SpawnLevel")
                    .map(|s| clean_text(s, 64))
                    .unwrap_or_default();
            }
        }
        if let Some(r) = doc.get("Rotation").and_then(|t| t.as_list()) {
            let v: Vec<f32> = r
                .iter()
                .filter_map(|t| t.as_f32())
                .filter(|f| f.is_finite())
                .collect();
            if v.len() == 2 {
                p.rotation = (v[0].rem_euclid(360.0), v[1].clamp(-90.0, 90.0));
            }
        }
        if let Some(pos) = doc.get("Pos").and_then(|t| t.as_list()) {
            let v: Vec<f64> = pos
                .iter()
                .filter_map(|t| match t {
                    Tag::Double(d) => Some(*d),
                    other => other.as_f32().map(|f| f as f64),
                })
                .collect();
            if v.len() == 3 {
                // Le fichier note la position des pieds ; le serveur travaille à hauteur des yeux
                let y = if old { v[1] } else { v[1] + EYE_HEIGHT as f64 };
                p.pos = (v[0] as f32, y as f32, v[2] as f32);
                p.has_pos = true;
            }
        }
        let item_of = |item: &Tag| -> Option<(String, u8)> {
            let count = item.get("Count").and_then(|t| t.as_i64()).unwrap_or(0);
            match (item.str_of("Name"), count) {
                (Some(n), 1..=64) => Some((n.to_string(), count as u8)),
                _ => None,
            }
        };
        // Nom et description d'un objet renommé
        let label_of = |item: &Tag| -> Option<(String, Vec<String>)> {
            let lore: Vec<String> = item
                .get("BasaltLore")
                .and_then(|t| t.as_list())
                .unwrap_or(&[])
                .iter()
                .filter_map(|l| l.as_str().map(|s| s.to_string()))
                .collect();
            let name = item.str_of("BasaltName").unwrap_or("").to_string();
            (!name.is_empty() || !lore.is_empty()).then_some((name, lore))
        };
        // Un objet relu, avec ce qu'il a en propre : variante (« Damage », comme PocketMine),
        // usure (« Wear »), enchantements (« BasaltEnch » : voir `item::Ench`), nom et
        // description. Même lecture pour le sac, l'armure, la seconde main et le coffre de l'Ender.
        let keep =
            |p: &mut PlayerData, item: &Tag, container: String, at: u8, name: String, count: u8| {
                let meta = item
                    .get("Damage")
                    .and_then(|t| t.as_i64())
                    .unwrap_or(0)
                    .clamp(0, 32767) as u16;
                let wear = item
                    .get("Wear")
                    .and_then(|t| t.as_i64())
                    .unwrap_or(0)
                    .clamp(0, 65535) as u16;
                let ench = item.get("BasaltEnch").and_then(|t| t.as_i64()).unwrap_or(0) as u64;
                if meta != 0 || wear != 0 || ench != 0 {
                    p.kinds.push((container.clone(), at, meta, wear, ench));
                }
                if let Some(label) = label_of(item) {
                    p.labels.push((container.clone(), at, label.0, label.1));
                }
                p.items.push((container, at, name, count));
            };
        for item in doc
            .get("Inventory")
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
            .iter()
            .take(64)
        {
            let slot = item.get("Slot").and_then(|t| t.as_i64()).unwrap_or(-1);
            let (name, count) = match item_of(item) {
                Some(v) => v,
                None => continue,
            };
            let placed: Option<(String, u8)> = match (item.str_of("Container"), slot) {
                // ancien format de Basalt : le conteneur est écrit en toutes lettres
                (Some(container), 0..=255) => Some((container.to_string(), slot as u8)),
                // PocketMine : sac de 9 à 44 (la barre d'abord), armure de 100 à 103
                (None, 9..=44) => Some(("main".to_string(), (slot - 9) as u8)),
                (None, 100..=103) => Some(("armor".to_string(), (slot - 100) as u8)),
                _ => None,
            };
            if let Some((container, at)) = placed {
                keep(&mut p, item, container, at, name, count);
            }
        }
        // (seconde main : avec son usure, ses enchantements et son nom, comme elle est écrite)
        if let Some(item) = doc.get("OffHandItem") {
            if let Some((name, count)) = item_of(item) {
                keep(&mut p, item, "offhand".to_string(), 0, name, count);
            }
        }
        // Coffre de l'Ender (cases 0 à 26, comme PocketMine)
        for item in doc
            .get("EnderChestInventory")
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
            .iter()
            .take(27)
        {
            let slot = item.get("Slot").and_then(|t| t.as_i64()).unwrap_or(-1);
            let (Some((name, count)), 0..=26) = (item_of(item), slot) else {
                continue;
            };
            keep(&mut p, item, "ender".to_string(), slot as u8, name, count);
        }
        let perms = own
            .and_then(|o| o.get("Permissions"))
            .or_else(|| doc.get("Permissions"));
        for perm in perms
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
            .iter()
            .take(256)
        {
            if let Some(node) = perm
                .str_of("Name")
                .map(|n| n.trim().to_lowercase())
                .filter(|n| !n.is_empty() && n.len() <= 64)
            {
                let granted = perm.get("Granted").and_then(|t| t.as_i64()).unwrap_or(0) != 0;
                p.permissions.retain(|(n, _)| *n != node);
                p.permissions.push((node, granted));
            }
        }
        p.sanitize();
        p
    }

    /// Ancien format texte (`players/<pseudo>.txt`) : relu une dernière fois, puis remplacé
    /// par le fichier `.nbt` à la prochaine sauvegarde.
    fn load_legacy(path: &Path, name: &str) -> Result<Option<Player>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let mut p = Player::new(name, 0);
        for line in text.lines() {
            let (key, value) = match line.split_once('=') {
                Some(kv) => kv,
                None => continue,
            };
            let num = || value.trim().parse::<f32>().ok();
            match key.trim() {
                "display" => p.display_name = value.to_string(),
                "tag" => p.name_tag = value.to_string(),
                "health" => p.health = num().unwrap_or(p.health),
                "max_health" => p.max_health = num().unwrap_or(p.max_health),
                "food" => p.food = num().unwrap_or(p.food),
                "xp_level" => p.xp_level = value.trim().parse().unwrap_or(0),
                "xp_progress" => p.xp_progress = num().unwrap_or(0.0),
                "first_played" => p.first_played = value.trim().parse().unwrap_or(0),
                "last_played" => p.last_played = value.trim().parse().unwrap_or(0),
                "pos" => {
                    let v: Vec<f32> = value
                        .split(',')
                        .filter_map(|x| x.trim().parse().ok())
                        .collect();
                    if v.len() == 3 {
                        p.pos = (v[0], v[1], v[2]);
                        p.has_pos = true;
                    }
                }
                "perm" => {
                    if let Some((node, granted)) = value.split_once(',') {
                        p.permissions
                            .push((node.trim().to_lowercase(), granted.trim() == "true"));
                    }
                }
                "item" => {
                    let v: Vec<&str> = value.split(',').collect();
                    if let (4, Some(slot), Some(count)) = (
                        v.len(),
                        v.get(1).and_then(|s| s.parse().ok()),
                        v.get(3).and_then(|s| s.parse().ok()),
                    ) {
                        if p.items.len() < 64 {
                            p.items
                                .push((v[0].to_string(), slot, v[2].to_string(), count));
                        }
                    }
                }
                _ => {}
            }
        }
        p.sanitize();
        Ok(Some(p))
    }

    /// Le joueur au format des fichiers de PocketMine : mêmes noms, mêmes types. Ce que
    /// PocketMine ne connaît pas (nom affiché, vie maximale, permissions) est rangé dans une
    /// section « Basalt », qu'il ignore.
    fn to_nbt(&self) -> Tag {
        let doubles = |v: [f64; 3]| Tag::List(6, v.iter().map(|x| Tag::Double(*x)).collect());
        let item_kind =
            |slot: Option<i8>,
             name: &str,
             count: u8,
             kind: (u16, u16, u64),
             label: Option<&(String, u8, String, Vec<String>)>| {
                let mut e = vec![
                    ("Count", Tag::Byte(count as i8)),
                    ("Damage", Tag::Short(kind.0 as i16)),
                    ("Name", Tag::string(name)),
                ];
                // Nom et description d'un objet renommé (« BasaltName », « BasaltLore »)
                if let Some((_, _, custom, lore)) = label {
                    e.push(("BasaltName", Tag::string(custom)));
                    if !lore.is_empty() {
                        e.push((
                            "BasaltLore",
                            Tag::list_of(lore.iter().map(|l| Tag::string(l)).collect()),
                        ));
                    }
                }
                if kind.1 != 0 {
                    e.push(("Wear", Tag::Int(kind.1 as i32)));
                }
                if kind.2 != 0 {
                    e.push(("BasaltEnch", Tag::Long(kind.2 as i64)));
                }
                if let Some(s) = slot {
                    e.push(("Slot", Tag::Byte(s)));
                }
                Tag::compound(e)
            };
        let feet = [
            self.pos.0 as f64,
            self.pos.1 as f64 - EYE_HEIGHT as f64,
            self.pos.2 as f64,
        ];
        let mut entries = vec![
            ("NameTag", Tag::string(&self.name_tag)),
            ("Motion", doubles([0.0, 0.0, 0.0])),
            (
                "Rotation",
                Tag::List(
                    5,
                    vec![Tag::Float(self.rotation.0), Tag::Float(self.rotation.1)],
                ),
            ),
            ("FallDistance", Tag::Float(0.0)),
            ("Fire", Tag::Short(0)),
            ("OnGround", Tag::Byte(1)),
            ("Health", Tag::Float(self.health)),
            ("Air", Tag::Short(300)),
            ("foodLevel", Tag::Int(self.food.round() as i32)),
            ("foodExhaustionLevel", Tag::Float(0.0)),
            ("foodSaturationLevel", Tag::Float(5.0)),
            ("foodTickTimer", Tag::Int(0)),
            ("XpLevel", Tag::Int(self.xp_level)),
            ("XpP", Tag::Float(self.xp_progress)),
            ("XpTotal", Tag::Int(0)),
            ("XpSeed", Tag::Int(0)),
            ("BasaltEffects", Tag::IntArray(self.effects.clone())),
            ("AbsorptionAmount", Tag::Float(self.absorption)),
            (
                "BasaltRecipes",
                Tag::List(8, self.recipes.iter().map(|r| Tag::string(r)).collect()),
            ),
            ("SelectedInventorySlot", Tag::Int(self.selected as i32)),
            ("firstPlayed", Tag::Long(self.first_played as i64 * 1000)),
            ("lastPlayed", Tag::Long(self.last_played as i64 * 1000)),
            ("Level", Tag::string(&self.world)),
        ];
        if self.has_pos {
            entries.push(("Pos", doubles(feet)));
        }
        if let Some(g) = self.game_type {
            entries.push(("playerGameType", Tag::Int(g)));
        }
        if let Some((x, y, z)) = self.spawn {
            entries.push(("SpawnX", Tag::Int(x)));
            entries.push(("SpawnY", Tag::Int(y)));
            entries.push(("SpawnZ", Tag::Int(z)));
            if !self.spawn_world.is_empty() {
                entries.push(("SpawnLevel", Tag::string(&self.spawn_world)));
            }
        }
        let mut inventory = Vec::new();
        let mut ender = Vec::new();
        for (container, slot, name, count) in &self.items {
            // Variante et usure, pour les objets qui en ont
            let kind = self
                .kinds
                .iter()
                .find(|k| k.0 == *container && k.1 == *slot)
                .map(|k| (k.2, k.3, k.4))
                .unwrap_or((0, 0, 0));
            let label = self
                .labels
                .iter()
                .find(|l| l.0 == *container && l.1 == *slot);
            let item =
                |at: Option<i8>, name: &str, count: u8| item_kind(at, name, count, kind, label);
            match container.as_str() {
                "main" if *slot < 36 => inventory.push(item(Some(*slot as i8 + 9), name, *count)),
                "armor" if *slot < 4 => inventory.push(item(Some(100 + *slot as i8), name, *count)),
                "offhand" => entries.push(("OffHandItem", item(None, name, *count))),
                "ender" if *slot < 27 => ender.push(item(Some(*slot as i8), name, *count)),
                _ => {}
            }
        }
        // Une liste vide doit quand même annoncer le type de ses éléments (sections)
        entries.push((
            "Inventory",
            if inventory.is_empty() {
                Tag::List(10, Vec::new())
            } else {
                Tag::list_of(inventory)
            },
        ));
        entries.push((
            "EnderChestInventory",
            if ender.is_empty() {
                Tag::List(10, Vec::new())
            } else {
                Tag::list_of(ender)
            },
        ));
        let perms: Vec<Tag> = self
            .permissions
            .iter()
            .map(|(node, granted)| {
                Tag::compound(vec![
                    ("Name", Tag::string(node)),
                    ("Granted", Tag::Byte(*granted as i8)),
                ])
            })
            .collect();
        entries.push((
            "Basalt",
            Tag::compound(vec![
                ("DisplayName", Tag::string(&self.display_name)),
                // (à qui est ce fichier : le pseudo exact et, s'il est vérifié, le compte Xbox)
                ("Name", Tag::string(&self.name)),
                ("Xuid", Tag::string(&self.xuid)),
                ("MaxHealth", Tag::Float(self.max_health)),
                (
                    "Permissions",
                    if perms.is_empty() {
                        Tag::List(10, Vec::new())
                    } else {
                        Tag::list_of(perms)
                    },
                ),
            ]),
        ));
        Tag::compound(entries)
    }

    /// Sauvegarde dans `players/<pseudo>.dat` (`players/xuid.<n>.dat` pour un compte Xbox
    /// vérifié) ; les anciens fichiers du joueur sont retirés.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let path = self.file(dir);
        nbt::save_file(&path, &self.to_nbt())?;
        let _ = std::fs::remove_file(path.with_extension("nbt"));
        let _ = std::fs::remove_file(path.with_extension("txt"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_names_never_share_a_file() {
        // Avant : « Jean Dupont » et « Jean_Dupont », ou deux pseudos en cyrillique de même
        // longueur, tombaient sur le même fichier (inventaire partagé, donc dupliqué)
        let file = |n: &str| file_name(n);
        assert_eq!(file("Enzo"), "enzo.dat");
        assert_eq!(file("Mini-Jeu_2"), "mini-jeu_2.dat");
        assert_ne!(file("Jean Dupont"), file("Jean_Dupont"));
        assert_ne!(file("Привет"), file("Здрава"));
        assert_ne!(file("Привет"), file("______"));
        assert_eq!(file("Jean Dupont"), file("JEAN DUPONT"));
        for name in ["Jean Dupont", "Привет", "a/b", "..", "con.txt", ""] {
            let f = file(name);
            assert!(
                f.ends_with(".dat")
                    && f.len() <= 60
                    && f.trim_end_matches(".dat")
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-~".contains(c)),
                "{}",
                f
            );
        }
    }

    #[test]
    fn a_file_follows_the_verified_account_not_the_name() {
        let dir = std::env::temp_dir().join(format!("basalt-player-xuid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Un fichier d'avant, au nom du pseudo : repris par le compte vérifié qui le porte
        let mut old = PlayerData::new("Enzo", 1);
        old.xp_level = 30;
        old.permissions.push(("zone.admin".into(), true));
        old.save(&dir).unwrap();
        let enzo = PlayerData::load_for(&dir, "Enzo", "1001").unwrap().unwrap();
        assert_eq!((enzo.xp_level, enzo.xuid.as_str()), (30, "1001"));
        enzo.save(&dir).unwrap();
        assert!(PlayerData::xuid_path(&dir, "1001").is_file());
        assert!(
            !PlayerData::path(&dir, "Enzo").exists(),
            "ancien fichier déplacé"
        );
        // Il change de pseudo : ses données le suivent
        let renamed = PlayerData::load_for(&dir, "Enzo2", "1001")
            .unwrap()
            .unwrap();
        assert_eq!((renamed.xp_level, renamed.name.as_str()), (30, "Enzo2"));
        // Un autre compte reprend l'ancien pseudo : il n'hérite de rien
        assert_eq!(PlayerData::load_for(&dir, "Enzo", "2002").unwrap(), None);
        // … ni un joueur non vérifié qui se présente sous ce pseudo
        assert_eq!(PlayerData::load_for(&dir, "Enzo", "").unwrap(), None);
        // Un XUID qui n'en est pas un ne désigne aucun fichier (pas de chemin fabriqué)
        let mut odd = PlayerData::new("Zed", 1);
        odd.xuid = "../../ops".into();
        assert_eq!(odd.file(&dir), PlayerData::path(&dir, "Zed"));

        // Ancien fichier au nom approché : repris une fois par le premier pseudo qui y
        // correspond, puis rangé sous son nom exact ; l'autre pseudo repart de zéro
        let lossy = dir.join("players").join(lossy_file_name("Jean Dupont"));
        let mut jean = PlayerData::new("Jean Dupont", 1);
        jean.xp_level = 7;
        nbt::save_file(&lossy, &jean.to_nbt()).unwrap();
        // (noté au nom de « Jean Dupont » : « Jean_Dupont »… a le même ancien nom de fichier,
        // qui est aussi son nom exact — il ne doit pas le prendre s'il est à un autre)
        for other in ["Jean.Dupont", "Jean_Dupont"] {
            assert_eq!(
                PlayerData::load_for(&dir, other, "").unwrap(),
                None,
                "fichier noté au nom d'un autre pseudo"
            );
        }
        let back = PlayerData::load_for(&dir, "Jean Dupont", "")
            .unwrap()
            .unwrap();
        assert_eq!(back.xp_level, 7);
        assert!(!lossy.exists() && PlayerData::path(&dir, "Jean Dupont").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_offhand_item_comes_back_as_it_was() {
        // AUD-04 (audit du 19/12) : la seconde main était écrite avec son usure, ses
        // enchantements et son nom, mais relue sans : un bouclier usé revenait neuf à la
        // reconnexion, un totem renommé perdait son nom
        let dir = std::env::temp_dir().join(format!("basalt-offhand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = PlayerData::new("Enzo", 1000);
        p.items
            .push(("offhand".into(), 0, "minecraft:shield".into(), 1));
        p.kinds.push(("offhand".into(), 0, 0, 200, 1 << 20));
        p.labels
            .push(("offhand".into(), 0, "Rempart".into(), vec!["ligne".into()]));
        p.save(&dir).unwrap();
        let back = PlayerData::load(&dir, "Enzo").unwrap().unwrap();
        assert_eq!(
            (back.items, back.kinds, back.labels),
            (p.items, p.kinds, p.labels)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_player_comes_back_as_he_left() {
        let dir = std::env::temp_dir().join(format!("basalt-player-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(PlayerData::load(&dir, "Enzo").unwrap(), None);
        let mut p = PlayerData::new("Enzo", 1000);
        p.health = 7.5;
        p.max_health = 40.0;
        p.xp_level = 12;
        p.xp_progress = 0.25;
        p.display_name = "§6Enzo le Grand".into();
        p.name_tag = "[Admin] Enzo".into();
        p.pos = (12.5, -58.0, -3.25);
        p.rotation = (271.5, -32.25);
        p.has_pos = true;
        p.last_played = 2000;
        p.items
            .push(("main".into(), 3, "minecraft:oak_planks".into(), 64));
        p.permissions.push(("gardien.expulser".into(), true));
        p.permissions.push(("monde.casser".into(), false));
        p.game_type = Some(1);
        p.world = "world".into();
        p.items
            .push(("armor".into(), 1, "minecraft:iron_chestplate".into(), 1));
        p.items
            .push(("offhand".into(), 0, "minecraft:shield".into(), 1));
        // Coffre de l'Ender, avec une épée usée
        p.items
            .push(("ender".into(), 5, "minecraft:diamond_sword".into(), 1));
        p.kinds.push(("ender".into(), 5, 0, 120, 0));
        // … renommée, avec une description ; et des planches qui n'ont qu'un nom
        p.labels
            .push(("main".into(), 3, "Bois du nord".into(), vec![]));
        p.labels.push((
            "ender".into(),
            5,
            "§bLame".into(),
            vec!["Forgée à l'enclume".into(), "ligne 2".into()],
        ));
        // Son livre de recettes
        p.recipes = vec!["minecraft:barrel".into(), "minecraft:oak_planks".into()];
        p.save(&dir).unwrap();
        assert_eq!(PlayerData::load(&dir, "Enzo").unwrap(), Some(p.clone()));
        // Le pseudo ne permet pas de sortir du dossier
        let odd = PlayerData::path(&dir, "../../x");
        assert_eq!(odd.parent(), Some(dir.join("players").as_path()));
        assert!(odd
            .file_name()
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.starts_with("______x~") && f.ends_with(".dat")));
        // Le fichier suit la disposition de PocketMine : mêmes noms, mêmes types
        let doc = nbt::load_file(&PlayerData::path(&dir, "Enzo"))
            .unwrap()
            .unwrap();
        assert_eq!(
            doc.get("Pos").and_then(|t| t.as_list()).map(|l| l.len()),
            Some(3)
        );
        assert!(
            matches!(
                doc.get("Pos")
                    .and_then(|t| t.as_list())
                    .and_then(|l| l.first()),
                Some(Tag::Double(_))
            ),
            "positions en nombres doubles"
        );
        let feet_y = match doc.get("Pos").and_then(|t| t.as_list()).map(|l| &l[1]) {
            Some(Tag::Double(y)) => *y,
            _ => f64::NAN,
        };
        assert!(
            (feet_y - (-59.62)).abs() < 1e-5,
            "hauteur des pieds, pas des yeux : {}",
            feet_y
        );
        assert_eq!(doc.get("foodLevel").and_then(|t| t.as_i64()), Some(20));
        assert_eq!(doc.get("XpLevel").and_then(|t| t.as_i64()), Some(12));
        assert_eq!(
            doc.get("lastPlayed").and_then(|t| t.as_i64()),
            Some(2_000_000),
            "dates en millisecondes"
        );
        assert_eq!(doc.get("playerGameType").and_then(|t| t.as_i64()), Some(1));
        assert_eq!(doc.str_of("Level"), Some("world"));
        let first = doc
            .get("Inventory")
            .and_then(|t| t.as_list())
            .and_then(|l| l.first())
            .cloned()
            .unwrap();
        assert_eq!(
            (
                first.get("Slot").and_then(|t| t.as_i64()),
                first.str_of("Name")
            ),
            (Some(12), Some("minecraft:oak_planks")),
            "case 3 du sac = Slot 12"
        );
        assert_eq!(
            doc.get("Basalt").and_then(|b| b.str_of("DisplayName")),
            Some("§6Enzo le Grand")
        );
        // Un ancien fichier de Basalt (.nbt, hauteur des yeux) est relu tel quel
        let old_style = Tag::compound(vec![
            ("DisplayName", Tag::string("Vieux")),
            ("Food", Tag::Float(11.0)),
            ("FirstPlayed", Tag::Long(77)),
            (
                "Pos",
                Tag::List(5, vec![Tag::Float(1.0), Tag::Float(64.0), Tag::Float(2.0)]),
            ),
            (
                "Inventory",
                Tag::list_of(vec![Tag::compound(vec![
                    ("Container", Tag::string("main")),
                    ("Slot", Tag::Byte(2)),
                    ("Name", Tag::string("minecraft:stick")),
                    ("Count", Tag::Byte(7)),
                ])]),
            ),
        ]);
        nbt::save_file(
            &PlayerData::path(&dir, "Vieux").with_extension("nbt"),
            &old_style,
        )
        .unwrap();
        let vieux = PlayerData::load(&dir, "Vieux").unwrap().unwrap();
        assert_eq!(
            (
                vieux.display_name.as_str(),
                vieux.food,
                vieux.first_played,
                vieux.pos
            ),
            ("Vieux", 11.0, 77, (1.0, 64.0, 2.0))
        );
        assert_eq!(
            vieux.items,
            vec![("main".to_string(), 2, "minecraft:stick".to_string(), 7)]
        );
        vieux.save(&dir).unwrap();
        assert!(
            !PlayerData::path(&dir, "Vieux")
                .with_extension("nbt")
                .exists()
                && PlayerData::path(&dir, "Vieux").exists()
        );
        assert_eq!(PlayerData::load(&dir, "Vieux").unwrap(), Some(vieux));
        // Un fichier abîmé est remis dans les bornes
        let broken = Tag::compound(vec![
            ("Health", Tag::Float(f32::NAN)),
            ("MaxHealth", Tag::Float(-5.0)),
            ("XpLevel", Tag::Int(999_999)),
            ("DisplayName", Tag::string("")),
        ]);
        nbt::save_file(&PlayerData::path(&dir, "Enzo"), &broken).unwrap();
        let fixed = PlayerData::load(&dir, "Enzo").unwrap().unwrap();
        assert_eq!(
            (fixed.health, fixed.max_health, fixed.xp_level),
            (1.0, 1.0, 24_791)
        );
        assert_eq!(fixed.display_name, "Enzo");
        // Ancien fichier texte : relu, puis remplacé par le .nbt à la sauvegarde suivante
        let old = PlayerData::path(&dir, "Lea").with_extension("txt");
        std::fs::write(&old, "display=Lea la Sage\nhealth=9\nxp_level=4\npos=1,2,3\nitem=main,0,minecraft:stick,5\nperm=a.b,true\n").unwrap();
        let lea = PlayerData::load(&dir, "Lea").unwrap().unwrap();
        assert_eq!(
            (
                lea.display_name.as_str(),
                lea.health,
                lea.xp_level,
                lea.pos,
                lea.items.len(),
                lea.permissions.len()
            ),
            ("Lea la Sage", 9.0, 4, (1.0, 2.0, 3.0), 1, 1)
        );
        lea.save(&dir).unwrap();
        assert!(!old.exists() && PlayerData::path(&dir, "Lea").exists());
        assert_eq!(PlayerData::load(&dir, "Lea").unwrap(), Some(lea));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
