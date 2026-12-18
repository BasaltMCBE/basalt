//! Chat et mise à jour de blocs.

use super::*;

// ------------------------------------------------------------------ Chat ----

pub const ID_TEXT: u32 = 9;
pub const ID_UPDATE_BLOCK: u32 = 21;
/// Plusieurs blocs changés dans un même sous-chunk (16 × 16 × 16), en un seul paquet.
pub const ID_UPDATE_SUB_CHUNK_BLOCKS: u32 = 172;
pub const ID_TRANSFER: u32 = 0x55;
pub const ID_SET_SPAWN_POSITION: u32 = 0x2b;

/// SetSpawnPosition (0x2b) : point d'apparition du monde (type 1), celui que vise la boussole.
/// Type, position, dimension, puis le bloc qui l'a fixé (aucun : INT32_MIN partout).
/// Disposition de SetSpawnPositionPacket dans pmmp/BedrockProtocol.
pub fn world_spawn(x: i32, y: i32, z: i32, dimension: i32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(1);
    w.vari32(x);
    w.vari32(y);
    w.vari32(z);
    w.vari32(dimension);
    for _ in 0..3 {
        w.vari32(i32::MIN);
    }
    w.0
}

/// Transfer (0x55) : envoie le joueur sur un autre serveur (adresse, port en u16 petit-boutiste,
/// « recharger le monde »). Disposition de TransferPacket dans pmmp/BedrockProtocol.
pub fn transfer(address: &str, port: u16) -> Vec<u8> {
    let mut w = W::default();
    w.string(address);
    w.0.extend_from_slice(&port.to_le_bytes());
    w.bool(false);
    w.0
}

/// Message du serveur, sans auteur (variante « message seul », type 0).
pub fn text_raw(message: &str) -> Vec<u8> {
    text_message_only(0, message)
}

/// Astuce (« tip », type 5, variante « message seul ») : texte bref que le jeu affiche au-dessus
/// de la barre d'objets, à la place du nom de l'objet tenu. Il passe par le binding `#tip_text`
/// de l'écran du HUD (hud_tip_text), que les packs de ressources peuvent redessiner, et ne
/// remplace ni le titre ni la barre d'action.
pub fn text_tip(message: &str) -> Vec<u8> {
    text_message_only(5, message)
}

/// TextPacket de la catégorie « message seul » (0) : traduction, catégorie, type, message,
/// XUID et plateforme vides, pas de filtre.
fn text_message_only(kind: u8, message: &str) -> Vec<u8> {
    let mut w = W::default();
    w.bool(false);
    w.varu32(0);
    w.u8(kind);
    w.string(message);
    w.string("");
    w.string("");
    w.bool(false);
    w.0
}

/// Bandeau du juke-box (type 4, « message avec paramètres », à traduire par le jeu) :
/// `record.nowPlaying` et le nom du disque (`%item.record_cat.desc`). Disposition de
/// TextPacket::jukeboxPopup dans pmmp/BedrockProtocol.
/// StopSound (0x57) : coupe un bruit nommé chez le client ; avec `all`, coupe tous ses bruits et
/// sa musique (nom vide, « tout arrêter » et « arrêter la musique » à vrai, comme
/// StopSoundPacket de pmmp/BedrockProtocol).
pub fn stop_sound(name: &str, all: bool) -> Vec<u8> {
    let mut w = W::default();
    w.string(if all { "" } else { name });
    w.bool(all);
    w.bool(all);
    w.0
}

pub fn jukebox_popup(key: &str, params: &[&str]) -> Vec<u8> {
    let mut w = W::default();
    w.bool(true);
    w.u8(2); // message avec paramètres
    w.u8(4); // bandeau du juke-box
    w.string(key);
    w.varu32(params.len() as u32);
    for p in params {
        w.string(p);
    }
    w.string("");
    w.string("");
    w.bool(false);
    w.0
}

pub const ID_AVAILABLE_COMMANDS: u32 = 76;

/// Types de paramètres compris par le jeu (valeurs relevées auprès du serveur officiel).
const ARG_INT: u32 = 0x0010_0001;
const ARG_FLOAT: u32 = 0x0010_0003;
const ARG_PLAYER: u32 = 0x0010_0008;
const ARG_STRING: u32 = 0x0010_0038;
/// Une position : trois coordonnées, éventuellement relatives (`~ ~1 ~`)
const ARG_POSITION: u32 = 0x0010_0040;
const ARG_TEXT: u32 = 0x0010_0044;
/// Un nombre à virgule qui peut être relatif (`~`, `~-10`) : l'angle de `/camera … rot`
const ARG_VALUE: u32 = 0x0010_0004;
/// Une position à virgule (`~ ~1.5 ~`) : celle de `/camera … pos` chez le serveur officiel
const ARG_VEC3: u32 = 0x0010_0041;
/// Un paramètre pris dans une liste : ce drapeau, plus le numéro de la liste.
const ARG_ENUM: u32 = 0x0030_0000;

/// Ce qu'un paramètre de commande accepte.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgKind {
    Int,
    Float,
    Player,
    /// Un mot
    String,
    /// Tout le reste de la ligne
    Text,
    /// Un bloc du jeu, proposé par le jeu pendant la frappe
    Block,
    /// Un objet du jeu
    Item,
    /// Une position dans le monde (trois nombres)
    Position,
    /// Trois nombres à virgule, éventuellement relatifs (`vec3`)
    Vec3,
    /// Un nombre à virgule éventuellement relatif (`value` : `~`, `~-10`, `45`)
    Value,
    /// Un choix parmi quelques mots
    Choice(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandArg {
    pub name: String,
    pub kind: ArgKind,
    pub optional: bool,
}

/// Une forme d'une commande : la suite de ses paramètres.
pub type Overload = Vec<CommandArg>;

/// Formes décrites par la ligne `usage` d'un plugin.yml. `<nom>` est obligatoire, `[nom]`
/// facultatif ; un type peut suivre le nom (`<rayon:int>`) parmi `string` (par défaut), `int`,
/// `float`, `player`, `text` (tout le reste de la ligne), `block`, `item`, `pos` (position),
/// `vec3` (position à virgule), `value` (nombre éventuellement relatif), ou une liste de
/// choix (`<mode:on|off>`), ou un mot imposé (`<mode:set>`, entre guillemets s'il s'écrit
/// comme un type : `<mode:"item">`). Plusieurs formes se séparent par « | » :
/// `/set <bloc:block> | /set <motif:text>`.
pub fn command_overloads(usage: &str) -> Vec<Overload> {
    // Découpage sur les « | » qui ne sont pas à l'intérieur d'un paramètre
    let mut forms = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in usage.char_indices() {
        match c {
            '<' | '[' => depth += 1,
            '>' | ']' => depth -= 1,
            '|' if depth <= 0 => {
                forms.push(&usage[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    forms.push(&usage[start..]);
    let mut out: Vec<Overload> = forms
        .into_iter()
        .take(MAX_FORMS)
        .map(command_args)
        .collect();
    out.dedup();
    // `<action:item>` dans une commande où « action » est ailleurs une liste de mots
    // (`<action:create|delete>`) : c'est le mot imposé « item », pas la liste des objets.
    let choices: Vec<String> = out
        .iter()
        .flatten()
        .filter(|a| matches!(a.kind, ArgKind::Choice(_)))
        .map(|a| a.name.clone())
        .collect();
    for arg in out.iter_mut().flatten() {
        let word = match arg.kind {
            ArgKind::Block => "block",
            ArgKind::Item => "item",
            _ => continue,
        };
        if choices.contains(&arg.name) {
            arg.kind = ArgKind::Choice(vec![word.to_string()]);
        }
    }
    out
}

/// Formes gardées par commande. Le jeu n'a pas de petite limite : le serveur officiel en
/// annonce 41 pour /camera (1.26.70) ; ce plafond ne protège que d'une ligne `usage` démesurée.
const MAX_FORMS: usize = 64;

/// Arguments d'une commande d'après sa ligne d'usage (« /tp <joueur> [x:float] »).
fn command_args(usage: &str) -> Overload {
    let mut out: Overload = Vec::new();
    let mut rest = usage;
    while out.len() < 16 {
        let start = match rest.find(['<', '[', '(']) {
            Some(s) => s,
            None => break,
        };
        let open = rest.as_bytes()[start];
        if open == b'(' {
            break; // une remarque entre parenthèses termine la description
        }
        let close = if open == b'<' { '>' } else { ']' };
        let end = match rest[start + 1..].find(close) {
            Some(e) => start + 1 + e,
            None => break,
        };
        let inner = &rest[start + 1..end];
        rest = &rest[end + 1..];
        let (name, kind) = match inner.split_once(':') {
            Some((n, k)) => (n.trim(), k.trim()),
            None => (inner.trim(), "string"),
        };
        let name: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == ' ')
            .take(32)
            .collect();
        if name.is_empty() {
            continue;
        }
        let kind = match kind {
            "int" => ArgKind::Int,
            "float" => ArgKind::Float,
            "player" => ArgKind::Player,
            "text" => ArgKind::Text,
            "block" => ArgKind::Block,
            "item" => ArgKind::Item,
            "pos" | "position" => ArgKind::Position,
            "vec3" => ArgKind::Vec3,
            "value" => ArgKind::Value,
            // Les biomes du terrain vanilla, proposés pendant la frappe (`<biome:biomes>` ;
            // `<mode:biome>` reste le mot imposé « biome »)
            "biomes" => ArgKind::Choice(
                crate::world::vanilla::B::ALL
                    .iter()
                    .map(|b| b.name().to_string())
                    .collect(),
            ),
            k if k.contains('|') => {
                let words: Vec<String> = k
                    .split('|')
                    .map(|w| {
                        w.trim()
                            .chars()
                            .filter(|c| {
                                c.is_alphanumeric()
                                    || *c == '_'
                                    || *c == '-'
                                    || *c == ':'
                                    || *c == '.'
                            })
                            .take(48)
                            .collect::<String>()
                    })
                    .filter(|w| !w.is_empty())
                    // (assez pour toutes les créatures de /summon)
                    .take(256)
                    .collect();
                if words.is_empty() {
                    ArgKind::String
                } else {
                    ArgKind::Choice(words)
                }
            }
            "string" | "" => ArgKind::String,
            // Un mot imposé entre guillemets, même s'il s'écrit comme un type (`<mode:"item">`)
            k if k.len() >= 2 && k.starts_with('"') && k.ends_with('"') => {
                let word: String = k[1..k.len() - 1]
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .take(48)
                    .collect();
                if word.is_empty() {
                    ArgKind::String
                } else {
                    ArgKind::Choice(vec![word])
                }
            }
            // Un mot imposé (`<mode:set>`)
            word => {
                let word: String = word
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .take(48)
                    .collect();
                if word.is_empty() {
                    ArgKind::String
                } else {
                    ArgKind::Choice(vec![word])
                }
            }
        };
        // Après un paramètre facultatif, tous les suivants le sont aussi
        let optional = open == b'[' || out.last().map(|a| a.optional).unwrap_or(false);
        let last = kind == ArgKind::Text;
        out.push(CommandArg {
            name,
            kind,
            optional,
        });
        if last {
            break; // le texte libre prend la fin de la ligne
        }
    }
    out
}

/// Listes de mots annoncées au jeu, sans doublon de valeurs.
#[derive(Default)]
struct Enums {
    values: Vec<String>,
    index: std::collections::HashMap<String, u32>,
    /// (nom, numéros des valeurs)
    lists: Vec<(String, Vec<u32>)>,
}

/// Noms des deux grandes listes du jeu (blocs, objets), que les listes des commandes ne prennent
/// jamais, même écrits autrement (« item », « BLOCK »).
const RESERVED_LISTS: [&str; 2] = ["Block", "Item"];

/// Un nom en CamelCase, comme les listes du serveur officiel (`TimeModeSet`,
/// `ScoreboardAddAction`) : « nexus », « mode » → `NexusMode`.
fn camel(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts {
        for word in part.split(|c: char| !c.is_alphanumeric()) {
            let mut c = word.chars();
            if let Some(f) = c.next() {
                out.extend(f.to_uppercase());
                out.extend(c);
            }
        }
    }
    out
}

impl Enums {
    /// Liste nommée (blocs, objets), partagée entre les commandes ; renvoie son numéro.
    fn list<'a>(&mut self, name: &str, words: impl Iterator<Item = &'a str>) -> u32 {
        if let Some(i) = self.lists.iter().position(|l| l.0 == name) {
            return i as u32;
        }
        let mut ids = Vec::new();
        for w in words {
            let next = self.values.len() as u32;
            let id = *self.index.entry(w.to_string()).or_insert(next);
            if id == next {
                self.values.push(w.to_string());
            }
            ids.push(id);
        }
        self.lists.push((name.to_string(), ids));
        self.lists.len() as u32 - 1
    }

    /// Liste de choix d'un paramètre d'une commande. Son nom est propre à la commande, comme
    /// chez le serveur officiel : `<commande><Paramètre>` (`NexusAction`), et pour un mot
    /// imposé `<commande><Paramètre><Mot>` (`TimeModeSet`). Le jeu l'affiche dans l'aide quand
    /// la liste est longue (« <action: NexusAction> »). Deux commandes n'ont donc jamais de
    /// liste commune, et aucune ne prend le nom des listes de blocs ou d'objets, même à la
    /// casse près. Dans une même commande, la même liste est reprise ; une liste différente de
    /// même nom (rare) reçoit un numéro.
    fn choice(&mut self, command: &str, param: &str, words: &[String]) -> u32 {
        let base = if words.len() == 1 {
            camel(&[command, param, &words[0]])
        } else {
            camel(&[command, param])
        };
        let base = if base.is_empty() {
            "Choice".to_string()
        } else {
            base
        };
        let mut name = base.clone();
        let mut n = 1;
        loop {
            let taken = RESERVED_LISTS.iter().any(|r| r.eq_ignore_ascii_case(&name));
            match self
                .lists
                .iter()
                .position(|l| l.0.eq_ignore_ascii_case(&name))
            {
                None if !taken => break,
                Some(i) if !taken && self.lists[i].0 == name => {
                    let same = self.lists[i].1.len() == words.len()
                        && self.lists[i]
                            .1
                            .iter()
                            .zip(words)
                            .all(|(id, w)| self.values[*id as usize] == *w);
                    if same {
                        return i as u32;
                    }
                }
                _ => {}
            }
            n += 1;
            name = format!("{}{}", base, n);
        }
        self.list(&name, words.iter().map(|w| w.as_str()))
    }
}

/// Liste des commandes annoncée au jeu (format relevé auprès du serveur officiel, protocole
/// 2225) : sans elle, le jeu n'affiche ni n'envoie aucune commande en « / ».
/// Une commande sans forme connue (`None`) reçoit un texte libre facultatif. `blocks` et
/// `items` sont les noms complets (`minecraft:stone`) proposés pour les paramètres de ces types.
pub fn available_commands(
    commands: &[(String, String, Option<Vec<Overload>>)],
    blocks: &[String],
    items: &[String],
) -> Vec<u8> {
    let free = vec![vec![CommandArg {
        name: "args".to_string(),
        kind: ArgKind::Text,
        optional: true,
    }]];
    let mut enums = Enums::default();
    // Comme le serveur officiel : chaque nom existe avec et sans « minecraft: »
    fn both(names: &[String]) -> impl Iterator<Item = &str> {
        names.iter().flat_map(|n| {
            let short = n.strip_prefix("minecraft:");
            std::iter::once(n.as_str()).chain(short)
        })
    }
    let mut body = W::default();
    body.varu32(commands.len() as u32);
    for (name, description, forms) in commands {
        body.string(name);
        body.string(description);
        body.u8(0); // drapeaux (u16)
        body.u8(0);
        body.string("any"); // la permission réelle est vérifiée par le serveur
        body.i32(-1); // pas d'alias
        body.varu32(0); // pas de sous-commandes chaînées
        let forms = match forms {
            Some(f) if !f.is_empty() => f,
            _ => &free,
        };
        body.varu32(forms.len() as u32);
        for form in forms {
            body.bool(false);
            body.varu32(form.len() as u32);
            for arg in form {
                // (type, options) : les blocs et les objets portent l'option 2, comme chez le
                // serveur officiel
                let (kind, options) = match &arg.kind {
                    ArgKind::Int => (ARG_INT, 0),
                    ArgKind::Float => (ARG_FLOAT, 0),
                    ArgKind::Player => (ARG_PLAYER, 0),
                    ArgKind::String => (ARG_STRING, 0),
                    ArgKind::Text => (ARG_TEXT, 0),
                    ArgKind::Position => (ARG_POSITION, 0),
                    ArgKind::Vec3 => (ARG_VEC3, 0),
                    ArgKind::Value => (ARG_VALUE, 0),
                    ArgKind::Block => (ARG_ENUM | enums.list("Block", both(blocks)), 2),
                    ArgKind::Item => (ARG_ENUM | enums.list("Item", both(items)), 2),
                    ArgKind::Choice(words) => (ARG_ENUM | enums.choice(name, &arg.name, words), 0),
                };
                body.string(&arg.name);
                body.u32(kind);
                body.bool(arg.optional);
                body.u8(options);
            }
        }
    }
    let mut w = W::default();
    w.varu32(enums.values.len() as u32);
    for v in &enums.values {
        w.string(v);
    }
    w.varu32(0); // sous-commandes chaînées
    w.varu32(0); // suffixes
    w.varu32(enums.lists.len() as u32);
    for (name, ids) in &enums.lists {
        w.string(name);
        w.varu32(ids.len() as u32);
        for id in ids {
            w.u32(*id);
        }
    }
    w.varu32(0); // chaînes de sous-commandes
    w.0.extend_from_slice(&body.0);
    w.varu32(0); // énumérations dynamiques
    w.varu32(0); // contraintes
    w.0
}

/// Texte précédé de sa longueur, refusé s'il dépasse `max` octets.
pub(crate) fn read_string<'a>(d: &'a [u8], pos: &mut usize, max: usize) -> Option<&'a str> {
    let len = read_varu32(d, pos)? as usize;
    if len > max {
        return None;
    }
    let bytes = d.get(*pos..pos.checked_add(len)?)?;
    *pos += len;
    std::str::from_utf8(bytes).ok()
}

/// Lit un message de chat envoyé par un joueur. Seule la variante « auteur et message »
/// de type chat est acceptée ; le nom d'auteur annoncé est ignoré par le serveur.
pub fn read_chat(body: &[u8]) -> Option<String> {
    let mut pos = 1; // « à traduire »
    let variant = read_varu32(body, &mut pos)?;
    let kind = *body.get(pos)?;
    pos += 1;
    if variant != 1 || kind != 1 {
        return None;
    }
    let _author = read_string(body, &mut pos, 64)?;
    let message = read_string(body, &mut pos, 512)?;
    Some(message.to_string())
}

/// UpdateBlock sur la couche principale.
pub fn update_block(x: i32, y: i32, z: i32, block: u32) -> Vec<u8> {
    update_block_layer(x, y, z, block, 0)
}

/// Changement d'un bloc sur une couche : 0 pour le bloc, 1 pour l'eau qu'il contient.
pub fn update_block_layer(x: i32, y: i32, z: i32, block: u32, layer: u32) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(x);
    w.vari32(y);
    w.vari32(z);
    w.varu32(block);
    w.varu32(3); // prévenir les voisins et les joueurs
    w.varu32(layer);
    w.0
}

/// Changement de plusieurs blocs d'un même sous-chunk en un paquet (couche 0 seulement).
/// `sub` : position du sous-chunk (coordonnées de bloc divisées par 16) ; `blocks` : positions
/// absolues des blocs et leur nouvel état.
pub fn update_sub_chunk_blocks(sub: (i32, i32, i32), blocks: &[((i32, i32, i32), u32)]) -> Vec<u8> {
    let mut w = W::default();
    w.vari32(sub.0);
    w.vari32(sub.1);
    w.vari32(sub.2);
    w.varu32(blocks.len() as u32);
    for ((x, y, z), block) in blocks {
        w.vari32(*x);
        w.vari32(*y);
        w.vari32(*z);
        w.varu32(*block);
        w.varu32(3); // prévenir les voisins et les joueurs, comme update_block
        w.varu64(0); // pas de transition bloc <-> bloc qui tombe
        w.varu32(0);
    }
    w.varu32(0); // couche 1 (eau dans les blocs) : rien
    w.0
}

#[cfg(test)]
mod sub_chunk_blocks_tests {
    use super::*;

    #[test]
    fn a_sub_chunk_update_lists_absolute_positions() {
        let p = update_sub_chunk_blocks((1, -1, 0), &[((17, -3, 2), 300)]);
        // sous-chunk (1, -1, 0), 1 bloc : (17, -3, 2) -> 300, drapeaux 3, 0, 0 ; couche 1 vide
        assert_eq!(p, vec![2, 1, 0, 1, 34, 5, 4, 0xac, 0x02, 3, 0, 0, 0]);
    }
}

#[cfg(test)]
mod command_list_tests {
    use super::*;

    fn arg(name: &str, kind: ArgKind, optional: bool) -> CommandArg {
        CommandArg {
            name: name.to_string(),
            kind,
            optional,
        }
    }

    /// Même disposition que la commande « me » relevée auprès du serveur officiel
    /// (`026d65 17… c000 03616e79 ffffffff 00 01 00 01 076d657373616765 44001000 00 00`).
    #[test]
    fn a_command_is_announced_like_the_official_server_does() {
        let p = available_commands(&[("me".to_string(), "d".to_string(), None)], &[], &[]);
        let expected: Vec<u8> = vec![
            0, 0, 0, 0, 0, 1, 2, b'm', b'e', 1, b'd', 0, 0, 3, b'a', b'n', b'y', 0xff, 0xff, 0xff,
            0xff, 0, 1, 0, 1, 4, b'a', b'r', b'g', b's', 0x44, 0x00, 0x10, 0x00, 1, 0, 0, 0,
        ];
        assert_eq!(p, expected);
    }

    #[test]
    fn usage_lines_become_parameters() {
        assert_eq!(command_overloads("/wand"), vec![Vec::new()]);
        assert_eq!(
            command_overloads("/set <bloc>   (ou plusieurs : <a>,<b>)"),
            vec![vec![arg("bloc", ArgKind::String, false)]]
        );
        assert_eq!(
            command_overloads("/cyl <bloc:block> <rayon:int> [hauteur:int]"),
            vec![vec![
                arg("bloc", ArgKind::Block, false),
                arg("rayon", ArgKind::Int, false),
                arg("hauteur", ArgKind::Int, true)
            ]]
        );
        assert_eq!(
            command_overloads("/dire [qui:player] <message:text> <ignoré>"),
            vec![vec![
                arg("qui", ArgKind::Player, true),
                arg("message", ArgKind::Text, true)
            ]]
        );
        assert_eq!(
            command_overloads("/set <bloc:block> | /set <motif:text>"),
            vec![
                vec![arg("bloc", ArgKind::Block, false)],
                vec![arg("motif", ArgKind::Text, false)]
            ]
        );
        assert_eq!(
            command_overloads("/mode <etat:on|off> [qui]"),
            vec![vec![
                arg(
                    "etat",
                    ArgKind::Choice(vec!["on".into(), "off".into()]),
                    false
                ),
                arg("qui", ArgKind::String, true)
            ]]
        );
    }

    /// Un paramètre « bloc » : la liste « Block » comme chez le serveur officiel
    /// (`tileName 18003000 00 02`), avec chaque nom sous ses deux formes.
    #[test]
    fn block_parameters_come_with_the_list_of_blocks() {
        let forms = command_overloads("/set <bloc:block> [mode:a|b]");
        let p = available_commands(
            &[("set".to_string(), "d".to_string(), Some(forms))],
            &["minecraft:stone".to_string()],
            &[],
        );
        let mut expected: Vec<u8> = vec![4];
        for w in ["minecraft:stone", "stone", "a", "b"] {
            expected.push(w.len() as u8);
            expected.extend_from_slice(w.as_bytes());
        }
        expected.extend_from_slice(&[0, 0, 2]);
        expected.extend_from_slice(b"\x05Block\x02\x00\x00\x00\x00\x01\x00\x00\x00");
        expected.extend_from_slice(b"\x07SetMode\x02\x02\x00\x00\x00\x03\x00\x00\x00");
        expected.extend_from_slice(&[0, 1]);
        expected.extend_from_slice(b"\x03set\x01d\x00\x00\x03any\xff\xff\xff\xff\x00\x01\x00\x02");
        expected.extend_from_slice(b"\x04bloc\x00\x00\x30\x00\x00\x02");
        expected.extend_from_slice(b"\x04mode\x01\x00\x30\x00\x01\x00");
        expected.extend_from_slice(&[0, 0]);
        assert_eq!(p, expected);
    }

    /// Les listes portent le nom de leur commande, comme chez le serveur officiel : deux
    /// commandes n'en partagent jamais, deux listes identiques d'une même commande sont
    /// reprises, et aucune ne prend le nom des blocs ou des objets.
    #[test]
    fn choice_lists_are_named_after_their_command() {
        let mut e = Enums::default();
        let words = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let a = e.choice("nexus", "mode", &words(&["on", "off"]));
        let b = e.choice("nexus", "mode", &words(&["on", "off"]));
        let c = e.choice("nexus", "mode", &words(&["a", "b"]));
        let d = e.choice("time", "mode", &words(&["set"]));
        let f = e.choice("arene", "action", &words(&["on", "off"]));
        let g = e.choice("", "item", &words(&["x", "y"]));
        let h = e.choice("", "", &words(&["item"]));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, f);
        let names: Vec<&str> = e.lists.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "NexusMode",
                "NexusMode2",
                "TimeModeSet",
                "AreneAction",
                "Item2",
                "Item3"
            ]
        );
        assert_eq!((d, g, h), (2, 4, 5));
        assert_eq!(
            camel(&["mon-plugin:outil", "mode de jeu"]),
            "MonPluginOutilModeDeJeu"
        );
    }

    /// Le paquet entier : une liste par commande, même avec les mêmes paramètres, et des noms
    /// sans numéro.
    #[test]
    fn two_commands_never_share_a_list() {
        let cmds: Vec<(String, String, Option<Vec<Overload>>)> = ["arene", "nexus"]
            .iter()
            .map(|c| {
                (
                    c.to_string(),
                    "d".to_string(),
                    Some(command_overloads(&format!(
                        "/{c} <action:join|leave> | /{c} <action:item> <objet:item>"
                    ))),
                )
            })
            .collect();
        let p = available_commands(&cmds, &[], &["minecraft:apple".to_string()]);
        let text = String::from_utf8_lossy(&p);
        for name in [
            "AreneAction",
            "NexusAction",
            "AreneActionItem",
            "NexusActionItem",
        ] {
            assert!(text.contains(name), "{}", name);
        }
        assert!(!text.contains("Action2"));
    }

    /// Un mot qui s'écrit comme un type reste un mot imposé quand le paramètre est ailleurs
    /// une liste de mots, ou entre guillemets ; sinon il garde son sens de type.
    #[test]
    fn a_word_spelled_like_a_type_stays_a_word() {
        let forms = command_overloads(
            "/nexus <action:create|delete> <nom> | /nexus <action:item> <objet:item> | /nexus <action:block> <bloc:block>",
        );
        let item = ArgKind::Choice(vec!["item".into()]);
        let block = ArgKind::Choice(vec!["block".into()]);
        assert_eq!(forms[1][0].kind, item);
        assert_eq!(forms[1][1].kind, ArgKind::Item);
        assert_eq!(forms[2][0].kind, block);
        assert_eq!(forms[2][1].kind, ArgKind::Block);
        assert_eq!(command_overloads("/x <mode:\"item\">")[0][0].kind, item);
        assert_eq!(
            command_overloads("/x <mode:item>")[0][0].kind,
            ArgKind::Item
        );
    }

    /// Plus de 8 formes : toutes annoncées (le serveur officiel en a 41 pour /camera).
    #[test]
    fn many_forms_are_all_kept() {
        let usage: Vec<String> = (0..20).map(|i| format!("/x <mode:m{i}>")).collect();
        assert_eq!(command_overloads(&usage.join(" | ")).len(), 20);
        let usage: Vec<String> = (0..100).map(|i| format!("/x <mode:m{i}>")).collect();
        assert_eq!(command_overloads(&usage.join(" | ")).len(), MAX_FORMS);
    }

    #[test]
    fn locate_biomes() {
        assert_eq!(
            command_overloads("/locate <mode:biome> <biome:biomes>")[0][0].kind,
            ArgKind::Choice(vec!["biome".into()])
        );
        assert_eq!(
            command_overloads("/locate <mode:biome> <biome:biomes>")[0][1].kind,
            ArgKind::Choice(
                crate::world::vanilla::B::ALL
                    .iter()
                    .map(|b| b.name().to_string())
                    .collect()
            )
        );
    }
}

#[cfg(test)]
mod tip_tests {
    use super::*;

    #[test]
    fn tip_differs_from_raw_message_only_by_its_type() {
        let raw = text_raw("+5");
        let tip = text_tip("+5");
        assert_eq!(raw.len(), tip.len());
        // traduction (faux), catégorie « message seul » (0), puis le type : 0 brut, 5 astuce
        assert_eq!(&tip[..3], &[0, 0, 5]);
        assert_eq!(&raw[..3], &[0, 0, 0]);
        assert_eq!(&raw[3..], &tip[3..]);
    }
}
