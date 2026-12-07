//! Le monde enregistré comme le fait le jeu (Bedrock) : un fichier `level.dat`, un fichier
//! `levelname.txt` et une base LevelDB dans `db/`, où chaque chunk est rangé sous-chunk par
//! sous-chunk, avec sa palette de blocs.
//!
//! Basalt n'y écrit que les chunks que quelqu'un a modifiés : le reste du terrain se
//! régénère à partir de la graine, comme le jeu régénère les chunks qu'il n'a jamais vus.
//! Un monde venu du jeu se lit de la même façon : ses chunks enregistrés sont servis tels
//! quels, les autres sont générés par Basalt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::generator::{Column, Kind, Section, SECTIONS};
use super::leveldb::Db;
use super::{MAX_Y, MIN_Y};
use crate::nbt::{self, Tag};

/// Version des chunks écrits (celle du jeu depuis la 1.21.40).
const CHUNK_VERSION: u8 = 41;
/// Version du format de `level.dat`.
const STORAGE_VERSION: i32 = 10;

const TAG_DATA_3D: u8 = 0x2b;
/// Hauteurs et biomes d'un chunk d'avant la 1.18 (un biome par colonne)
const TAG_DATA_2D: u8 = 0x2d;
const TAG_VERSION: u8 = 0x2c;
const TAG_SUB_CHUNK: u8 = 0x2f;
const TAG_BLOCK_ENTITIES: u8 = 0x31;
/// Marque des entités écrites par Basalt : elle tient la place du compteur de sessions du jeu
/// dans leur clé (quatre octets) et, en négatif, dans la moitié haute de leur `UniqueID`.
pub const ACTOR_MARK: u32 = 0x0042_4153;
/// Marque des entités d'un vieux monde du jeu (rangées par chunk sous l'étiquette 0x32) que
/// Basalt a remises sous des clés « actorprefix », comme le fait le jeu en les relisant.
const MOVED_MARK: u32 = 0x0042_414d;

/// `UniqueID` d'une entité de Basalt d'après son numéro (comme le jeu : compteur de sessions
/// en négatif dans la moitié haute, numéro dans la moitié basse).
pub fn actor_unique_id(number: u32) -> i64 {
    (-(ACTOR_MARK as i64) << 32) | number as i64
}

/// Clé de la liste des entités d'un chunk : « digp », la position du chunk, puis sa dimension
/// hors du monde normal.
fn digp_key(cx: i32, cz: i32, dimension: i32) -> Vec<u8> {
    let mut k = b"digp".to_vec();
    k.extend_from_slice(&cx.to_le_bytes());
    k.extend_from_slice(&cz.to_le_bytes());
    if dimension != 0 {
        k.extend_from_slice(&dimension.to_le_bytes());
    }
    k
}

/// Entités d'un chunk (mondes d'avant les clés « actorprefix »)
const TAG_ENTITIES: u8 = 0x32;
const TAG_FINALIZED: u8 = 0x36;
const TAG_OLD_VERSION: u8 = 0x76;
/// Tout un chunk d'avant la 1.0 (blocs numérotés, 128 de haut)
const TAG_LEGACY_TERRAIN: u8 = 0x30;

/// Indice du sous-chunk le plus bas (y = -64).
const LOWEST: i32 = MIN_Y >> 4;

pub(crate) fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Identifiant réseau d'un bloc décrit par son nom et ses états : le hachage que calcule le jeu.
fn hash_of(name: &str, states: &Tag) -> u32 {
    let mut sorted = match states {
        Tag::Compound(entries) => entries.clone(),
        _ => Vec::new(),
    };
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    fnv1a(&nbt::write_le(&Tag::Compound(vec![
        ("name".to_string(), Tag::string(name)),
        ("states".to_string(), Tag::Compound(sorted)),
    ])))
}

/// Correspondance entre les identifiants de blocs de Basalt et leur description dans un
/// monde enregistré (`{name, states, version}`).
pub struct BlockTable {
    entries: HashMap<u32, Vec<u8>>,
    defaults: HashMap<String, u32>,
    /// États de chaque bloc : (identifiant, propriétés en texte)
    states: HashMap<String, Vec<(u32, Vec<(String, String)>)>>,
    version: i32,
    pub air: u32,
    pub water: u32,
    /// Blocs des mondes d'avant la 1.2.13 : (numéro << 4 | variante) -> identifiant
    legacy: std::sync::OnceLock<Vec<u32>>,
}

impl BlockTable {
    /// Construit la table à partir de la liste `blocks` de `block_palette.nbt`.
    pub fn from_palette(list: &[Tag]) -> BlockTable {
        let mut t = BlockTable {
            entries: HashMap::with_capacity(list.len()),
            defaults: HashMap::new(),
            states: HashMap::new(),
            version: 0,
            air: 0,
            water: 0,
            legacy: std::sync::OnceLock::new(),
        };
        for entry in list {
            let (Some(name), Some(id)) = (
                entry.get("name").and_then(|t| t.as_str()),
                entry.get("network_id").and_then(|t| t.as_int()),
            ) else {
                continue;
            };
            let states = entry
                .get("states")
                .cloned()
                .unwrap_or(Tag::Compound(Vec::new()));
            let version = entry.get("version").and_then(|t| t.as_int()).unwrap_or(0);
            t.version = t.version.max(version);
            t.states
                .entry(name.to_string())
                .or_default()
                .push((id as u32, props_of(&states)));
            t.entries
                .insert(id as u32, Self::describe(name, states, version));
            t.defaults.entry(name.to_string()).or_insert(id as u32);
        }
        t.air = t
            .defaults
            .get("minecraft:air")
            .copied()
            .unwrap_or_else(|| crate::bedrock::block_hash("minecraft:air"));
        t.water = t
            .defaults
            .get("minecraft:water")
            .copied()
            .unwrap_or_else(|| crate::bedrock::block_hash("minecraft:water"));
        t
    }

    fn describe(name: &str, states: Tag, version: i32) -> Vec<u8> {
        nbt::write_le(&Tag::Compound(vec![
            ("name".to_string(), Tag::string(name)),
            ("states".to_string(), states),
            ("version".to_string(), Tag::Int(version)),
        ]))
    }

    /// Description d'un bloc, telle qu'écrite dans la palette d'un sous-chunk.
    fn entry(&self, id: u32) -> Vec<u8> {
        if let Some(e) = self.entries.get(&id) {
            return e.clone();
        }
        // Bloc créé par un plugin : son nom, et sa propriété d'état s'il en a une
        for (block, _) in crate::block::custom::all() {
            if let Some(variant) = block.states().iter().position(|s| *s == id) {
                let states = match block.variants.property() {
                    Some(p) => vec![(p.to_string(), Tag::Int(variant as i32))],
                    None => Vec::new(),
                };
                return Self::describe(&block.name, Tag::Compound(states), self.version);
            }
        }
        Self::describe(
            "minecraft:info_update",
            Tag::Compound(Vec::new()),
            self.version,
        )
    }

    /// Identifiant du bloc décrit par cette entrée de palette. Un état inconnu (bloc d'une
    /// très vieille version) donne l'état par défaut du bloc ; un bloc inconnu donne `None`.
    fn id_of(&self, entry: &Tag) -> Option<u32> {
        let name = entry.get("name")?.as_str()?;
        let empty = Tag::Compound(Vec::new());
        let id = hash_of(name, entry.get("states").unwrap_or(&empty));
        if self.entries.contains_key(&id) || !name.starts_with("minecraft:") {
            return Some(id);
        }
        let old = props_of(entry.get("states").unwrap_or(&empty));
        // Les très vieux noms étaient écrits sans séparation (`seaLantern`, `tripWire`)
        let mut base = String::new();
        for c in name.trim_start_matches("minecraft:").chars() {
            if c.is_ascii_uppercase() {
                base.push('_');
            }
            base.push(c.to_ascii_lowercase());
        }
        let double = base.starts_with("double_") && base.contains("slab");
        let base = match base.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "stonebrick" => "stone_bricks",
            "stained_hardened_clay" | "hardened_clay" => "terracotta",
            "grass" => "grass_block",
            b if b.contains("slab") => "slab",
            b => b,
        }
        .to_string();
        // Le bloc a été renommé depuis : avant, une propriété portait sa couleur, son bois ou sa
        // variante (`wool` + `color=red`, `planks` + `wood_type=oak`, `stone` + `stone_type=granite`)
        for (key, value) in &old {
            if value.parse::<i64>().is_ok()
                || !(key.contains("type") || key.contains("color") || key.contains("variant"))
            {
                continue;
            }
            let value = match value.as_str() {
                "silver" => "light_gray",
                "wood" if base == "slab" => "petrified_oak",
                "prismarine_rough" => "prismarine",
                "prismarine_dark" => "dark_prismarine",
                "default" | "normal" | "stone" => continue,
                v => v,
            };
            let mut candidates = vec![
                format!("minecraft:{}_{}", value, base),
                format!("minecraft:{}", value),
                format!("minecraft:{}_{}", base, value),
            ];
            if double {
                candidates.insert(0, format!("minecraft:{}_double_slab", value));
            }
            for candidate in candidates {
                if let Some(states) = self.states.get(&candidate) {
                    return Some(closest(states, &old));
                }
            }
        }
        // Le bloc existe encore (sous ce nom ou son nom d'aujourd'hui), avec d'autres états :
        // celui qui garde le plus de propriétés
        [name.to_string(), format!("minecraft:{}", base)]
            .iter()
            .find_map(|n| self.states.get(n))
            .map(|states| closest(states, &old))
    }
}

/// Correspondance des blocs numérotés (mondes d'avant la 1.2.13 : numéro de 0 à 255 et
/// variante de 0 à 15) avec leur description d'aujourd'hui. Tirée de `block_id_map.json` et
/// `r12_to_current_block_map.bin` de PocketMine-MP/BedrockData (domaine public, CC0).
const LEGACY_BLOCKS: &str = include_str!("legacy_blocks.txt");

impl BlockTable {
    /// Identifiant d'un bloc numéroté (`id` de 0 à 255, `meta` de 0 à 15). Une variante
    /// inconnue donne la variante 0 ; un bloc inconnu, de l'air.
    pub fn legacy(&self, id: u8, meta: u8) -> u32 {
        let table = self.legacy.get_or_init(|| {
            let mut out = vec![u32::MAX; 256 * 16];
            for line in LEGACY_BLOCKS.lines() {
                let mut f = line.split('\t');
                let (Some(id), Some(meta), Some(name)) = (
                    f.next().and_then(|v| v.parse::<usize>().ok()),
                    f.next().and_then(|v| v.parse::<usize>().ok()),
                    f.next(),
                ) else {
                    continue;
                };
                if id > 255 || meta > 15 {
                    continue;
                }
                let states: Vec<(String, Tag)> = f
                    .next()
                    .unwrap_or("")
                    .split(',')
                    .filter_map(|kv| {
                        let mut p = kv.splitn(3, ':');
                        let (k, t, v) = (p.next()?, p.next()?, p.next()?);
                        let tag = match t {
                            "b" => Tag::Byte(v.parse().ok()?),
                            "i" => Tag::Int(v.parse().ok()?),
                            _ => Tag::string(v),
                        };
                        Some((k.to_string(), tag))
                    })
                    .collect();
                let entry = Tag::Compound(vec![
                    ("name".to_string(), Tag::string(name)),
                    ("states".to_string(), Tag::Compound(states)),
                ]);
                if let Some(state) = self.id_of(&entry) {
                    if self.entries.contains_key(&state) {
                        out[id << 4 | meta] = state;
                    }
                }
            }
            // Variante inconnue : la première du bloc ; bloc inconnu : de l'air
            for id in 0..256 {
                let first = out[id << 4];
                for meta in 0..16 {
                    if out[id << 4 | meta] == u32::MAX {
                        out[id << 4 | meta] = if first == u32::MAX { self.air } else { first };
                    }
                }
            }
            out
        });
        table[(id as usize) << 4 | (meta as usize & 15)]
    }
}

/// Sous-chunk d'avant la 1.2.13 (versions 0, 2 à 7) : 4 096 numéros de blocs, puis leurs
/// variantes sur un demi-octet chacune, dans l'ordre x, z, y.
fn read_legacy_sub_chunk(data: &[u8], table: &BlockTable) -> Option<SubChunk> {
    let ids = data.get(1..1 + 4096)?;
    let metas = data.get(1 + 4096..1 + 4096 + 2048)?;
    let blocks = (0..4096)
        .map(|i| table.legacy(ids[i], (metas[i >> 1] >> ((i & 1) * 4)) & 15))
        .collect();
    Some(SubChunk {
        blocks,
        wet: Vec::new(),
    })
}

/// Chunk d'avant la 1.0 (« LegacyTerrain », étiquette 0x30) : 16 × 16 × 128 numéros (ordre
/// x, z, y), leurs variantes, puis la lumière et les hauteurs. Rend les huit sous-chunks.
fn read_legacy_terrain(data: &[u8], table: &BlockTable) -> Option<Vec<SubChunk>> {
    const CELLS: usize = 16 * 16 * 128;
    let ids = data.get(..CELLS)?;
    let metas = data.get(CELLS..CELLS + CELLS / 2)?;
    let mut subs = Vec::with_capacity(8);
    for s in 0..8 {
        let mut blocks = vec![table.air; 4096];
        for (i, cell) in blocks.iter_mut().enumerate() {
            let (xz, y) = (i >> 4, i & 15);
            let j = xz * 128 + s * 16 + y;
            *cell = table.legacy(ids[j], (metas[j >> 1] >> ((j & 1) * 4)) & 15);
        }
        subs.push(SubChunk {
            blocks,
            wet: Vec::new(),
        });
    }
    Some(subs)
}

/// Propriétés d'un bloc, en texte (pour comparer deux descriptions sans se soucier des types).
fn props_of(states: &Tag) -> Vec<(String, String)> {
    match states {
        Tag::Compound(entries) => entries
            .iter()
            .map(|(k, v)| {
                let text = match v {
                    Tag::Str(s) => s.clone(),
                    other => other.as_i64().map(|n| n.to_string()).unwrap_or_default(),
                };
                (k.clone(), text)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Parmi les états d'un bloc, celui qui partage le plus de propriétés avec `wanted` (le
/// premier, l'état par défaut, à égalité).
fn closest(states: &[(u32, Vec<(String, String)>)], wanted: &[(String, String)]) -> u32 {
    let score = |props: &Vec<(String, String)>| props.iter().filter(|p| wanted.contains(p)).count();
    let mut best = (states[0].0, score(&states[0].1));
    for (id, props) in &states[1..] {
        let s = score(props);
        if s > best.1 {
            best = (*id, s);
        }
    }
    best.0
}

// --------------------------------------------------------------------------------------
// Sous-chunks
// --------------------------------------------------------------------------------------

/// Écrit une couche de blocs : indices compactés, puis palette.
fn write_layer(out: &mut Vec<u8>, palette: &[Vec<u8>], indices: &[u16]) {
    let bits = [1u32, 2, 3, 4, 5, 6, 8, 16]
        .into_iter()
        .find(|b| (1usize << b) >= palette.len())
        .unwrap_or(16);
    out.push((bits << 1) as u8);
    let per_word = 32 / bits;
    let mut word = 0u32;
    let mut filled = 0;
    for i in indices {
        word |= (*i as u32) << (filled * bits);
        filled += 1;
        if filled == per_word {
            out.extend_from_slice(&word.to_le_bytes());
            word = 0;
            filled = 0;
        }
    }
    if filled > 0 {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&(palette.len() as i32).to_le_bytes());
    for entry in palette {
        out.extend_from_slice(entry);
    }
}

/// Lit des indices compactés : (bits par valeur, 4096 indices). `pos` avance.
fn read_indices(data: &[u8], pos: &mut usize) -> Option<(u32, Vec<u16>)> {
    let header = *data.get(*pos)?;
    *pos += 1;
    let bits = (header >> 1) as u32;
    if bits == 0 {
        return Some((0, vec![0; 4096]));
    }
    if bits > 16 {
        return None;
    }
    let per_word = (32 / bits) as usize;
    let words = 4096usize.div_ceil(per_word);
    let raw = data.get(*pos..pos.checked_add(words * 4)?)?;
    *pos += words * 4;
    let mask = (1u32 << bits) - 1;
    let mut indices = Vec::with_capacity(4096);
    for w in raw.chunks_exact(4) {
        let word = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        for k in 0..per_word {
            if indices.len() < 4096 {
                indices.push(((word >> (k as u32 * bits)) & mask) as u16);
            }
        }
    }
    Some((bits, indices))
}

/// Lit une couche de blocs : 4096 identifiants (x << 8 | z << 4 | y). Les blocs inconnus
/// sont comptés dans `unknown` et remplacés par de l'air.
fn read_layer(
    data: &[u8],
    pos: &mut usize,
    table: &BlockTable,
    unknown: &mut Vec<String>,
) -> Option<Vec<u32>> {
    let persistent = data.get(*pos)? & 1 == 0;
    let (bits, indices) = read_indices(data, pos)?;
    if !persistent {
        return None; // palette d'identifiants de session : rien à en tirer hors du jeu
    }
    let count = if bits == 0 {
        1
    } else {
        let n = i32::from_le_bytes(data.get(*pos..*pos + 4)?.try_into().ok()?);
        *pos += 4;
        if !(0..=65_536).contains(&n) {
            return None;
        }
        n as usize
    };
    let mut palette = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = nbt::read_le(data, pos)?;
        palette.push(match table.id_of(&entry) {
            Some(id) => id,
            None => {
                unknown.push(entry.str_of("name").unwrap_or("?").to_string());
                table.air
            }
        });
    }
    Some(
        indices
            .into_iter()
            .map(|i| palette.get(i as usize).copied().unwrap_or(table.air))
            .collect(),
    )
}

/// Un sous-chunk lu : ses blocs, et les cases de sa seconde couche qui contiennent de l'eau.
struct SubChunk {
    blocks: Vec<u32>,
    wet: Vec<u16>,
}

fn read_sub_chunk(data: &[u8], table: &BlockTable, unknown: &mut Vec<String>) -> Option<SubChunk> {
    let mut pos = 1;
    let layers = match *data.first()? {
        1 => 1,
        8 => {
            pos += 1;
            *data.get(1)? as usize
        }
        9 => {
            pos += 2;
            *data.get(1)? as usize
        }
        // Formats d'avant la 1.2.13 : des numéros de blocs
        0 | 2..=7 => return read_legacy_sub_chunk(data, table),
        _ => return None,
    };
    if layers == 0 {
        return Some(SubChunk {
            blocks: vec![table.air; 4096],
            wet: Vec::new(),
        });
    }
    let blocks = read_layer(data, &mut pos, table, unknown)?;
    let mut wet = Vec::new();
    if layers >= 2 {
        if let Some(second) = read_layer(data, &mut pos, table, unknown) {
            wet = second
                .iter()
                .enumerate()
                .filter(|(_, b)| **b != table.air)
                .map(|(i, _)| i as u16)
                .collect();
        }
    }
    Some(SubChunk { blocks, wet })
}

/// Écrit un sous-chunk (version 9) : ses blocs, et une seconde couche d'eau s'il en faut une.
fn write_sub_chunk(
    index: i8,
    blocks: &[u32],
    water: Option<&[bool]>,
    table: &BlockTable,
) -> Vec<u8> {
    let mut palette: Vec<u32> = Vec::new();
    let mut slots: HashMap<u32, u16> = HashMap::new();
    let indices: Vec<u16> = blocks
        .iter()
        .map(|b| {
            *slots.entry(*b).or_insert_with(|| {
                palette.push(*b);
                (palette.len() - 1) as u16
            })
        })
        .collect();
    let mut out = vec![9, if water.is_some() { 2 } else { 1 }, index as u8];
    let entries: Vec<Vec<u8>> = palette.iter().map(|b| table.entry(*b)).collect();
    write_layer(&mut out, &entries, &indices);
    if let Some(water) = water {
        let indices: Vec<u16> = water.iter().map(|w| *w as u16).collect();
        write_layer(
            &mut out,
            &[table.entry(table.air), table.entry(table.water)],
            &indices,
        );
    }
    out
}

/// Clé d'une donnée de chunk dans la base : position du chunk, numéro de la dimension (sauf
/// pour le monde normal, 0), sorte de donnée, puis indice du sous-chunk s'il y a lieu.
fn chunk_key(cx: i32, cz: i32, dimension: i32, tag: u8, sub: Option<i8>) -> Vec<u8> {
    let mut k = Vec::with_capacity(14);
    k.extend_from_slice(&cx.to_le_bytes());
    k.extend_from_slice(&cz.to_le_bytes());
    if dimension != 0 {
        k.extend_from_slice(&dimension.to_le_bytes());
    }
    k.push(tag);
    if let Some(s) = sub {
        k.push(s as u8);
    }
    k
}

/// Hauteurs et biomes d'un chunk (« Data3D ») : 256 hauteurs, puis une palette de biomes par
/// sous-chunk.
fn write_data_3d(
    heights: &[i16; 256],
    biomes: &dyn Fn(usize, usize, usize, usize) -> u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(512 + SECTIONS * 16);
    for h in heights {
        out.extend_from_slice(&h.to_le_bytes());
    }
    for s in 0..SECTIONS {
        let mut palette: Vec<u32> = Vec::new();
        let mut indices = vec![0u16; 4096];
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..16 {
                    let b = biomes(s, x, y, z);
                    let i = palette.iter().position(|p| *p == b).unwrap_or_else(|| {
                        palette.push(b);
                        palette.len() - 1
                    });
                    indices[(x << 8) | (z << 4) | y] = i as u16;
                }
            }
        }
        if palette.len() == 1 {
            out.push(1); // zéro bit par case : un seul biome
            out.extend_from_slice(&(palette[0] as i32).to_le_bytes());
            continue;
        }
        let bits = [1u32, 2, 3, 4, 5, 6, 8, 16]
            .into_iter()
            .find(|b| (1usize << b) >= palette.len())
            .unwrap_or(16);
        out.push(((bits << 1) | 1) as u8);
        let per_word = 32 / bits;
        for chunk in indices.chunks(per_word as usize) {
            let mut word = 0u32;
            for (k, i) in chunk.iter().enumerate() {
                word |= (*i as u32) << (k as u32 * bits);
            }
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(&(palette.len() as i32).to_le_bytes());
        for b in &palette {
            out.extend_from_slice(&(*b as i32).to_le_bytes());
        }
    }
    out
}

/// Biomes d'un « Data3D », ramenés à une valeur par case de 4×4×4 (voir `Column::biome_ids`).
fn read_data_3d(data: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 512;
    let mut out = Vec::with_capacity(SECTIONS * 64);
    let mut previous: Option<Vec<u8>> = None;
    for _ in 0..SECTIONS {
        let cells = match data.get(pos) {
            // 0xff : comme le sous-chunk du dessous
            Some(0xff) => {
                pos += 1;
                previous.clone()?
            }
            Some(_) => {
                let (bits, indices) = read_indices(data, &mut pos)?;
                let count = if bits == 0 {
                    1
                } else {
                    let n = i32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?);
                    pos += 4;
                    n.clamp(0, 4096) as usize
                };
                let mut palette = Vec::with_capacity(count);
                for _ in 0..count {
                    let id = i32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?);
                    pos += 4;
                    palette.push(if (0..=255).contains(&id) { id as u8 } else { 1 });
                }
                let mut cells = vec![1u8; 64];
                for x in 0..4 {
                    for z in 0..4 {
                        for y in 0..4 {
                            let i = indices[((x * 4 + 1) << 8) | ((z * 4 + 1) << 4) | (y * 4 + 1)]
                                as usize;
                            cells[x * 16 + z * 4 + y] = palette.get(i).copied().unwrap_or(1);
                        }
                    }
                }
                cells
            }
            // (les mondes d'avant la 1.18 s'arrêtent plus tôt : le reste garde le dernier biome)
            None => previous.clone()?,
        };
        out.extend_from_slice(&cells);
        previous = Some(cells);
    }
    Some(out)
}

/// Biomes d'un « Data2D » (mondes d'avant la 1.18) : 256 hauteurs, puis un biome par colonne.
/// Ramenés à une valeur par case de 4×4×4, la même sur toute la hauteur.
fn read_data_2d(data: &[u8]) -> Option<Vec<u8>> {
    let columns = data.get(512..768)?;
    let mut cells = [1u8; 64];
    for x in 0..4 {
        for z in 0..4 {
            let biome = columns[(z * 4 + 1) * 16 + x * 4 + 1];
            for y in 0..4 {
                cells[x * 16 + z * 4 + y] = biome;
            }
        }
    }
    Some(cells.repeat(SECTIONS))
}

/// Une clé de chunk décomposée : (cx, cz, dimension, sorte de donnée, indice de sous-chunk).
fn parse_chunk_key(key: &[u8]) -> Option<(i32, i32, i32, u8, Option<i8>)> {
    let int = |at: usize| i32::from_le_bytes([key[at], key[at + 1], key[at + 2], key[at + 3]]);
    match key.len() {
        9 => Some((int(0), int(4), 0, key[8], None)),
        10 => Some((int(0), int(4), 0, key[8], Some(key[9] as i8))),
        13 => Some((int(0), int(4), int(8), key[12], None)),
        14 => Some((int(0), int(4), int(8), key[12], Some(key[13] as i8))),
        _ => None,
    }
}

// --------------------------------------------------------------------------------------
// Le monde sur le disque
// --------------------------------------------------------------------------------------

/// Ce qu'un chunk enregistré apporte au terrain.
pub struct Stored {
    pub sections: Vec<Option<Section>>,
    pub wet: Vec<(u8, i16, u8)>,
    pub biome_ids: Option<Vec<u8>>,
    /// Chunk d'avant la 1.18 (monde normal de 0 à 255) : sous y = 0, le jeu fait pousser le
    /// terrain d'aujourd'hui (grottes, ardoise des profondeurs) au lieu de laisser du vide.
    pub old_height: bool,
    /// Identifiant de la bedrock (pour retirer l'ancien fond d'un chunk d'avant la 1.18)
    pub bedrock: Option<u32>,
}

/// Écritures à faire dans la base : (clé, valeur) ou (clé, rien) pour une suppression.
pub type Batch = Vec<(Vec<u8>, Option<Vec<u8>>)>;

/// Une base ouverte, partagée par toutes les dimensions d'un même monde du jeu (le Nether et
/// l'End vivent dans la même base que le monde normal, sous d'autres clés).
struct Shared {
    db: Mutex<Db>,
    /// Prochain numéro d'entité de Basalt, commun à toutes les dimensions (0 : pas encore lu)
    next_actor: Mutex<u32>,
}

/// Bases ouvertes, par chemin : deux ouvertures du même monde partagent la même.
static OPEN: std::sync::OnceLock<Mutex<HashMap<PathBuf, std::sync::Weak<Shared>>>> =
    std::sync::OnceLock::new();

/// La base du monde rangé dans `dir` est-elle encore ouverte (quelque chose la tient) ?
/// Une copie qui remplace ce monde attend qu'elle soit fermée.
pub fn is_open(dir: &Path) -> bool {
    let path = dir.join("db");
    let canonical = std::fs::canonicalize(&path).unwrap_or(path);
    OPEN.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&canonical)
        .is_some_and(|w| w.strong_count() > 0)
}

fn open_shared(dir: &Path) -> Result<Arc<Shared>, String> {
    let path = dir.join("db");
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let mut open = OPEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    open.retain(|_, w| w.strong_count() > 0);
    if let Some(shared) = open.get(&canonical).and_then(|w| w.upgrade()) {
        return Ok(shared);
    }
    let db = Db::open(&path)?;
    // (la base vient peut-être d'être créée : son chemin réel existe maintenant)
    let canonical = std::fs::canonicalize(&path).unwrap_or(canonical);
    let shared = Arc::new(Shared {
        db: Mutex::new(db),
        next_actor: Mutex::new(0),
    });
    open.insert(canonical, Arc::downgrade(&shared));
    Ok(shared)
}

/// La base d'un monde, partagée entre la boucle du serveur, les fils de génération (qui
/// lisent les chunks enregistrés) et le fil d'écriture. Chaque `Store` voit une dimension.
pub struct Store {
    shared: Arc<Shared>,
    pub table: Arc<BlockTable>,
    /// Monde créé par Basalt : les chunks enregistrés gardent ce que le générateur sait
    /// d'eux (coffres des structures, lits des villages). Faux pour un monde venu du jeu.
    pub native: bool,
    /// Dimension lue et écrite : 0 le monde normal, 1 le Nether, 2 l'End
    pub dimension: i32,
    unknown: Mutex<std::collections::BTreeSet<String>>,
    overflow: std::sync::atomic::AtomicUsize,
    replaced: Mutex<std::collections::HashSet<[u8; 8]>>,
    foreign_actors: std::sync::atomic::AtomicBool,
}

impl Store {
    pub fn open(dir: &Path, table: Arc<BlockTable>, native: bool) -> Result<Arc<Store>, String> {
        Self::open_dimension(dir, 0, table, native)
    }

    /// Ouvre une dimension de la base du monde rangé dans `dir`. Ouvrir deux dimensions du
    /// même monde partage la base (une seule copie en mémoire, écritures dans l'ordre).
    pub fn open_dimension(
        dir: &Path,
        dimension: i32,
        table: Arc<BlockTable>,
        native: bool,
    ) -> Result<Arc<Store>, String> {
        let shared = open_shared(dir)?;
        Ok(Arc::new(Store {
            shared,
            table,
            native,
            dimension,
            unknown: Default::default(),
            overflow: Default::default(),
            replaced: Default::default(),
            foreign_actors: Default::default(),
        }))
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.shared.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn key(&self, cx: i32, cz: i32, tag: u8, sub: Option<i8>) -> Vec<u8> {
        chunk_key(cx, cz, self.dimension, tag, sub)
    }

    /// Blocs d'un type inconnu rencontrés à la lecture (remplacés par de l'air), et
    /// sous-chunks illisibles.
    pub fn losses(&self) -> (Vec<String>, usize) {
        let names = self
            .unknown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect();
        (
            names,
            self.overflow.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    /// Le chunk enregistré à cet endroit, s'il y en a un.
    pub fn load(&self, cx: i32, cz: i32) -> Option<Stored> {
        let mut db = self.db();
        if db.get(&self.key(cx, cz, TAG_VERSION, None)).is_none()
            && db.get(&self.key(cx, cz, TAG_OLD_VERSION, None)).is_none()
        {
            return None;
        }
        let mut unknown = Vec::new();
        let (mut sections, mut wet) = (Vec::with_capacity(SECTIONS), Vec::new());
        let mut below_zero = false;
        for s in 0..SECTIONS {
            let index = (LOWEST + s as i32) as i8;
            let raw = db.get(&self.key(cx, cz, TAG_SUB_CHUNK, Some(index)));
            below_zero |= raw.is_some() && index < 0;
            let sub = raw.as_deref().and_then(|data| {
                let sub = read_sub_chunk(data, &self.table, &mut unknown);
                if sub.is_none() {
                    self.overflow
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                sub
            });
            sections.push(sub.map(|sub| {
                let base_y = MIN_Y + s as i32 * 16;
                wet.extend(sub.wet.iter().map(|i| {
                    (
                        (i >> 8) as u8,
                        (base_y + (i & 15) as i32) as i16,
                        ((i >> 4) & 15) as u8,
                    )
                }));
                Section::from_cells(&sub.blocks)
            }));
        }
        // Chunk d'avant la 1.0 : tout est dans « LegacyTerrain »
        if sections.iter().all(|s| s.is_none()) {
            if let Some(subs) = db
                .get(&self.key(cx, cz, TAG_LEGACY_TERRAIN, None))
                .and_then(|d| read_legacy_terrain(&d, &self.table))
            {
                let first = (0 - LOWEST) as usize;
                for (i, sub) in subs.into_iter().enumerate() {
                    if let Some(slot) = sections.get_mut(first + i) {
                        *slot = Some(Section::from_cells(&sub.blocks));
                    }
                }
            }
        }
        let data_3d = db.get(&self.key(cx, cz, TAG_DATA_3D, None));
        let biome_ids = match &data_3d {
            Some(d) => read_data_3d(d),
            None => db
                .get(&self.key(cx, cz, TAG_DATA_2D, None))
                .and_then(|d| read_data_2d(&d)),
        };
        // (seul le monde normal a grandi vers le bas ; le Nether et l'End n'ont pas changé)
        let old_height = self.dimension == 0 && data_3d.is_none() && !below_zero;
        let stored = Stored {
            sections,
            wet,
            biome_ids,
            old_height,
            bedrock: self.table.defaults.get("minecraft:bedrock").copied(),
        };
        if !unknown.is_empty() {
            let mut names = self.unknown.lock().unwrap_or_else(|e| e.into_inner());
            for name in unknown {
                if names.len() < 64 {
                    names.insert(name);
                }
            }
        }
        Some(stored)
    }

    /// Prépare l'écriture d'un chunk : `block(x, y, z)` donne ses blocs (y absolu), `wet`
    /// dit si la case contient aussi de l'eau, `biome(sous-chunk, x, y, z)` son biome.
    pub fn encode(
        &self,
        cx: i32,
        cz: i32,
        block: &dyn Fn(usize, i32, usize) -> u32,
        wet: &dyn Fn(usize, i32, usize) -> bool,
        biome: &dyn Fn(usize, usize, usize, usize) -> u32,
        out: &mut Batch,
    ) {
        let air = self.table.air;
        let mut heights = [0i16; 256];
        for s in 0..SECTIONS {
            let base_y = MIN_Y + s as i32 * 16;
            let mut blocks = vec![air; 4096];
            let mut water = vec![false; 4096];
            let (mut empty, mut any_water) = (true, false);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..16 {
                        let b = block(x, base_y + y as i32, z);
                        if b != air {
                            empty = false;
                            blocks[(x << 8) | (z << 4) | y] = b;
                            heights[z * 16 + x] = (base_y + y as i32 - MIN_Y + 1) as i16;
                            if b != self.table.water && wet(x, base_y + y as i32, z) {
                                water[(x << 8) | (z << 4) | y] = true;
                                any_water = true;
                            }
                        }
                    }
                }
            }
            let index = (LOWEST + s as i32) as i8;
            let key = self.key(cx, cz, TAG_SUB_CHUNK, Some(index));
            // (un sous-chunk d'air n'est pas enregistré, comme dans le jeu)
            out.push((
                key,
                (!empty).then(|| {
                    write_sub_chunk(index, &blocks, any_water.then_some(&water[..]), &self.table)
                }),
            ));
        }
        out.push((
            self.key(cx, cz, TAG_DATA_3D, None),
            Some(write_data_3d(&heights, biome)),
        ));
        // (le chunk passe au format d'aujourd'hui : les données des vieux formats s'en vont)
        out.push((self.key(cx, cz, TAG_DATA_2D, None), None));
        out.push((self.key(cx, cz, TAG_OLD_VERSION, None), None));
        out.push((
            self.key(cx, cz, TAG_VERSION, None),
            Some(vec![CHUNK_VERSION]),
        ));
        out.push((
            self.key(cx, cz, TAG_FINALIZED, None),
            Some(2i32.to_le_bytes().to_vec()),
        ));
    }

    /// Tous les blocs à données enregistrés (coffres, fours, panneaux…) de cette dimension,
    /// chunk par chunk. Parcourt toute la base : à faire une fois, à l'ouverture du monde.
    pub fn block_entities(&self) -> Vec<((i32, i32), Vec<Tag>)> {
        let mut db = self.db();
        let mut out = Vec::new();
        for key in db.keys() {
            let Some((cx, cz, dimension, TAG_BLOCK_ENTITIES, None)) = parse_chunk_key(&key) else {
                continue;
            };
            if dimension != self.dimension {
                continue;
            }
            let Some(data) = db.get(&key) else { continue };
            out.push(((cx, cz), read_all(&data)));
        }
        out
    }

    /// Les créatures et autres entités enregistrées par le jeu dans cette dimension : celles
    /// que nomment les listes « digp » de ses chunks (mondes récents), ou la liste d'un chunk
    /// sous l'étiquette 0x32 (mondes plus anciens). Parcourt toute la base : à faire une fois,
    /// à l'import d'un monde.
    pub fn actors(&self) -> Vec<Tag> {
        self.actors_with_keys()
            .into_iter()
            .map(|(_, tag)| tag)
            .collect()
    }

    /// Comme `actors`, avec l'identifiant (huit octets) de chaque entité rangée sous sa propre
    /// clé « actorprefix » (`None` pour celles des anciennes listes par chunk).
    pub fn actors_with_keys(&self) -> Vec<(Option<[u8; 8]>, Tag)> {
        let mut db = self.db();
        let keys = db.keys();
        let mut mine: Vec<[u8; 8]> = Vec::new();
        let mut listed: std::collections::HashSet<[u8; 8]> = std::collections::HashSet::new();
        let mut out = Vec::new();
        for key in &keys {
            if let Some(rest) = key.strip_prefix(b"digp") {
                if rest.len() != 8 && rest.len() != 12 {
                    continue;
                }
                let dimension = if rest.len() == 12 {
                    i32::from_le_bytes([rest[8], rest[9], rest[10], rest[11]])
                } else {
                    0
                };
                let ids: Vec<[u8; 8]> = db
                    .get(key)
                    .unwrap_or_default()
                    .chunks_exact(8)
                    .map(|c| c.try_into().unwrap_or([0; 8]))
                    .collect();
                listed.extend(ids.iter().copied());
                if dimension == self.dimension {
                    mine.extend(ids);
                }
                continue;
            }
            if let Some((_, _, dimension, TAG_ENTITIES, None)) = parse_chunk_key(key) {
                if dimension == self.dimension {
                    let Some(data) = db.get(key) else { continue };
                    out.extend(read_all(&data).into_iter().map(|t| (None, t)));
                }
            }
        }
        let prefixed = |id: &[u8]| {
            let mut k = b"actorprefix".to_vec();
            k.extend_from_slice(id);
            k
        };
        for id in mine {
            if let Some(data) = db.get(&prefixed(&id)) {
                out.extend(read_all(&data).into_iter().take(1).map(|t| (Some(id), t)));
            }
        }
        // Entités qu'aucune liste ne nomme : rangées d'après leur dernière dimension connue
        for key in keys
            .iter()
            .filter(|k| k.len() == 19 && k.starts_with(b"actorprefix"))
        {
            let id: [u8; 8] = key[11..19].try_into().unwrap_or([0; 8]);
            if listed.contains(&id) {
                continue;
            }
            let Some(data) = db.get(key) else { continue };
            for tag in read_all(&data).into_iter().take(1) {
                let dimension = tag
                    .get("LastDimensionId")
                    .and_then(|t| t.as_int())
                    .unwrap_or(0);
                if dimension == self.dimension {
                    out.push((Some(id), tag));
                }
            }
        }
        out
    }

    /// Range sous des clés « actorprefix » les entités d'un vieux monde du jeu, encore en
    /// liste par chunk (étiquette 0x32), comme le jeu le fait en relisant ces chunks. Ensuite,
    /// chaque entité a son identifiant et peut être remplacée seule. Rend leur nombre.
    pub fn modernize_actors(&self) -> std::io::Result<usize> {
        let lists: Vec<(Vec<u8>, i32, i32)> = {
            let mut db = self.db();
            db.keys()
                .into_iter()
                .filter_map(|k| match parse_chunk_key(&k) {
                    Some((cx, cz, dimension, TAG_ENTITIES, None))
                        if dimension == self.dimension =>
                    {
                        Some((k, cx, cz))
                    }
                    _ => None,
                })
                .collect()
        };
        let mut moved = 0;
        for (key, cx, cz) in lists {
            let Some(data) = self.raw(&key) else { continue };
            let entities = read_all(&data);
            let list = digp_key(cx, cz, self.dimension);
            let mut ids = self.raw(&list).unwrap_or_default();
            let mut batch = Batch::new();
            let first = self.reserve_actors(entities.len() as u32);
            for (k, entity) in entities.into_iter().enumerate() {
                let number = first.wrapping_add(k as u32);
                let mut id = MOVED_MARK.to_be_bytes().to_vec();
                id.extend_from_slice(&number.to_be_bytes());
                let entity = match entity {
                    Tag::Compound(mut entries) => {
                        let unique = (-(MOVED_MARK as i64) << 32) | number as i64;
                        entries.retain(|(k, _)| k != "UniqueID");
                        entries.push(("UniqueID".to_string(), Tag::Long(unique)));
                        Tag::Compound(entries)
                    }
                    other => other,
                };
                let mut actor_key = b"actorprefix".to_vec();
                actor_key.extend_from_slice(&id);
                batch.push((actor_key, Some(nbt::write_le(&entity))));
                ids.extend_from_slice(&id);
                moved += 1;
            }
            batch.push((list, (!ids.is_empty()).then_some(ids)));
            batch.push((key, None));
            self.write(batch)?;
        }
        Ok(moved)
    }

    /// Réserve `count` numéros pour des entités de Basalt et rend le premier. Les numéros
    /// sont communs à toutes les dimensions d'une même base : deux mondes ouverts sur la
    /// même base (le monde normal et son Nether) ne se marchent pas dessus.
    pub fn reserve_actors(&self, count: u32) -> u32 {
        let mut next = self
            .shared
            .next_actor
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *next == 0 {
            *next = self.next_actor();
        }
        let first = *next;
        *next = next.wrapping_add(count).max(1);
        first
    }

    /// Plus grand numéro d'entité déjà écrit par Basalt dans cette base, plus un. Les entités
    /// de Basalt portent toutes la même marque (`ACTOR_MARK`) à la place du compteur de
    /// sessions du jeu : elles ne se confondent pas avec celles que le jeu aurait écrites.
    pub fn next_actor(&self) -> u32 {
        let mut prefix = b"actorprefix".to_vec();
        prefix.extend_from_slice(&ACTOR_MARK.to_be_bytes());
        let mut db = self.db();
        db.keys()
            .iter()
            .filter(|k| k.len() == prefix.len() + 4 && k.starts_with(&prefix))
            .map(|k| u32::from_be_bytes([k[15], k[16], k[17], k[18]]))
            .max()
            .map(|n| n.wrapping_add(1))
            .unwrap_or(1)
    }

    /// Entités du jeu reprises par Basalt à l'import : Basalt les gère désormais, et les
    /// remplace dans la base quand il réécrit les entités de leur chunk.
    pub fn set_replaced(&self, ids: std::collections::HashSet<[u8; 8]>) {
        *self.replaced.lock().unwrap_or_else(|e| e.into_inner()) = ids;
        self.foreign_actors
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Basalt tient-il à jour les entités de cette base ? Toujours pour un monde à lui ; pour
    /// un monde du jeu, une fois ses créatures reprises (voir `set_replaced`).
    pub fn exports_actors(&self) -> bool {
        self.native
            || self
                .foreign_actors
                .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Cette entité de la liste d'un chunk est-elle à Basalt (écrite par lui, ou reprise) ?
    fn managed(&self, id: &[u8], replaced: &std::collections::HashSet<[u8; 8]>) -> bool {
        id[..4] == ACTOR_MARK.to_be_bytes()
            || <[u8; 8]>::try_from(id)
                .map(|id| replaced.contains(&id))
                .unwrap_or(false)
    }

    /// Ce chunk a-t-il des entités de Basalt dans la base ?
    pub fn has_actors(&self, cx: i32, cz: i32) -> bool {
        let replaced = self.replaced.lock().unwrap_or_else(|e| e.into_inner());
        self.db()
            .get(&digp_key(cx, cz, self.dimension))
            .map(|v| v.chunks_exact(8).any(|id| self.managed(id, &replaced)))
            .unwrap_or(false)
    }

    /// Écrit les entités d'un chunk comme le fait le jeu : une clé « actorprefix » par entité,
    /// et la liste de leurs clés sous « digp » + position du chunk. Les entités que Basalt y
    /// avait écrites, ou reprises du jeu, sont remplacées ; les autres (celles que Basalt ne
    /// gère pas : cadres, supports d'armure…) restent.
    pub fn write_actors(&self, cx: i32, cz: i32, actors: &[(u32, Vec<u8>)]) -> std::io::Result<()> {
        let mark = ACTOR_MARK.to_be_bytes();
        let replaced = self.replaced.lock().unwrap_or_else(|e| e.into_inner());
        let list = digp_key(cx, cz, self.dimension);
        let old = self.db().get(&list).unwrap_or_default();
        let mut batch = Batch::new();
        let mut ids: Vec<u8> = Vec::new();
        for id in old.chunks_exact(8) {
            if self.managed(id, &replaced) {
                let mut key = b"actorprefix".to_vec();
                key.extend_from_slice(id);
                batch.push((key, None));
            } else {
                ids.extend_from_slice(id);
            }
        }
        for (number, nbt) in actors {
            let mut id = mark.to_vec();
            id.extend_from_slice(&number.to_be_bytes());
            let mut key = b"actorprefix".to_vec();
            key.extend_from_slice(&id);
            ids.extend_from_slice(&id);
            batch.push((key, Some(nbt.clone())));
        }
        batch.push((list, (!ids.is_empty()).then_some(ids)));
        self.write(batch)
    }

    /// Prépare l'écriture des blocs à données d'un chunk (`None` : il n'en a plus).
    pub fn encode_block_entities(&self, cx: i32, cz: i32, data: Option<Vec<u8>>, out: &mut Batch) {
        out.push((self.key(cx, cz, TAG_BLOCK_ENTITIES, None), data));
    }

    /// Écrit un lot dans la base (sur le disque avant de rendre la main).
    pub fn write(&self, batch: Batch) -> std::io::Result<()> {
        let mut db = self.db();
        for (key, value) in batch {
            match value {
                Some(v) => db.put(&key, v),
                None => db.delete(&key),
            }
        }
        db.flush()
    }

    /// Les chunks enregistrés de cette dimension. Parcourt toute la base.
    pub fn chunks(&self) -> Vec<(i32, i32)> {
        let mut db = self.db();
        db.keys()
            .iter()
            .filter_map(|k| parse_chunk_key(k))
            .filter(|(_, _, dimension, tag, sub)| {
                *dimension == self.dimension
                    && sub.is_none()
                    && (*tag == TAG_VERSION || *tag == TAG_OLD_VERSION)
            })
            .map(|(cx, cz, ..)| (cx, cz))
            .collect()
    }

    /// Lit une donnée brute de la base (outils, tests).
    pub fn raw(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.db().get(key)
    }
}

/// Tous les NBT mis bout à bout dans une valeur.
fn read_all(data: &[u8]) -> Vec<Tag> {
    let (mut pos, mut out) = (0, Vec::new());
    while pos < data.len() {
        match nbt::read_le(data, &mut pos) {
            Some(tag) => out.push(tag),
            None => break,
        }
    }
    out
}

impl Stored {
    /// Bloc de ce chunk enregistré (position locale, `y` absolu) ; `air` là où rien n'est rangé.
    pub fn get(&self, x: usize, y: i32, z: usize, air: u32) -> u32 {
        if y < MIN_Y {
            return air;
        }
        let dy = (y - MIN_Y) as usize;
        match self.sections.get(dy >> 4) {
            Some(Some(s)) => s.get(x, dy & 15, z),
            _ => air,
        }
    }

    /// Pose ce chunk enregistré sur une colonne (générée, ou vide pour un monde venu du jeu).
    ///
    /// Chunk d'avant la 1.18 (`old_height`) posé sur une colonne générée : comme dans le jeu,
    /// le sous-sol d'aujourd'hui (sous y = 0) est gardé, et l'ancien fond de bedrock (y de 0
    /// à 4) laisse place au terrain généré, pour que les deux se rejoignent.
    pub fn apply(self, column: &mut Column, air: u32) {
        let floor = (0 - MIN_Y) as usize >> 4;
        for (s, section) in self.sections.into_iter().enumerate() {
            let Some(slot) = column.sections.get_mut(s) else {
                continue;
            };
            match section {
                Some(mut section) if self.old_height && s == floor => {
                    if let Some(bedrock) = self.bedrock.filter(|b| section.palette().contains(b)) {
                        let mut cells: Vec<u32> = (0..4096)
                            .map(|i| section.get(i >> 8, i & 15, (i >> 4) & 15))
                            .collect();
                        for (i, cell) in cells.iter_mut().enumerate() {
                            if *cell == bedrock && (i & 15) <= 4 {
                                *cell = slot.get(i >> 8, i & 15, (i >> 4) & 15);
                            }
                        }
                        section = Section::from_cells(&cells);
                    }
                    *slot = section;
                }
                Some(section) => *slot = section,
                None if self.old_height && s < floor => {}
                None => *slot = Section::Uniform(air),
            }
        }
        column.wet = self.wet;
        if self.biome_ids.is_some() {
            column.biome_ids = self.biome_ids;
        }
    }
}

// --------------------------------------------------------------------------------------
// level.dat
// --------------------------------------------------------------------------------------

/// Ce que le serveur sait du monde au moment de l'enregistrer.
#[derive(Clone, Debug, Default)]
pub struct LevelInfo {
    pub name: String,
    /// Terrain tel que Basalt le nomme (`vanilla`, `flat`, `void`, `plugin:<nom>`)
    pub generator: String,
    pub seed: u64,
    pub spawn: (i32, i32, i32),
    pub time: i64,
    pub raining: bool,
    pub thundering: bool,
    /// Ticks avant le prochain changement de temps
    pub weather_time: i32,
    /// Règles du jeu de ce monde : l'heure avance, la météo change d'elle-même
    pub daylight_cycle: bool,
    pub weather_cycle: bool,
    pub protocol: i32,
    pub game_version: String,
    /// Nether ou End d'un monde du jeu : (dossier du monde d'origine, à côté de celui-ci,
    /// et numéro de la dimension). Noté dans `level.dat` à la création, gardé ensuite.
    pub linked: Option<(String, i32)>,
}

fn level_path(dir: &Path) -> PathBuf {
    dir.join("level.dat")
}

/// Lit `level.dat` (8 octets d'en-tête, puis du NBT petit-boutiste). `Ok(None)` s'il n'y en a pas.
pub fn read_level(dir: &Path) -> Result<Option<Tag>, String> {
    let bytes = match std::fs::read(level_path(dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut pos = 8;
    nbt::read_le(&bytes, &mut pos)
        .map(Some)
        .ok_or_else(|| "level.dat illisible".to_string())
}

/// Terrain et graine d'après `level.dat` : ceux qu'a notés Basalt, sinon ceux du jeu.
pub fn level_generator(level: &Tag) -> (Kind, u64, Option<String>) {
    let seed = level
        .get("RandomSeed")
        .and_then(|t| t.as_i64())
        .unwrap_or(0) as u64;
    if let Some(name) = level.str_of("BasaltGenerator") {
        return (
            Kind::parse(name),
            seed,
            name.strip_prefix("plugin:").map(|s| s.to_string()),
        );
    }
    let kind = match level.get("Generator").and_then(|t| t.as_i64()) {
        Some(1) => Kind::Vanilla,
        // Monde plat du jeu : ses couches ne sont pas forcément celles de Basalt, mais un
        // monde plat sans aucune couche est un monde vide
        Some(2)
            if !level
                .str_of("FlatWorldLayers")
                .map(|l| l.contains("minecraft:air") && !l.contains("grass"))
                .unwrap_or(false) =>
        {
            Kind::Flat
        }
        _ => Kind::Void,
    };
    (kind, seed, None)
}

/// Écrit `level.dat` et `levelname.txt`. Ce que le jeu y avait mis et que Basalt ne connaît
/// pas est gardé tel quel.
pub fn write_level(dir: &Path, info: &LevelInfo) -> std::io::Result<()> {
    let mut entries: Vec<(String, Tag)> = match read_level(dir) {
        Ok(Some(Tag::Compound(e))) => e,
        _ => Vec::new(),
    };
    let fresh = entries.is_empty();
    let mut set =
        |key: &str, value: Tag, always: bool| match entries.iter_mut().find(|(k, _)| k == key) {
            Some(slot) if always => slot.1 = value,
            Some(_) => {}
            None => entries.push((key.to_string(), value)),
        };
    let version: Vec<Tag> = info
        .game_version
        .split('.')
        .filter_map(|p| p.parse::<i32>().ok())
        .chain(std::iter::repeat(0))
        .take(5)
        .map(Tag::Int)
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let kind = Kind::parse(&info.generator);
    set("StorageVersion", Tag::Int(STORAGE_VERSION), false);
    set("NetworkVersion", Tag::Int(info.protocol), true);
    set("lastOpenedWithVersion", Tag::List(3, version.clone()), true);
    set(
        "MinimumCompatibleClientVersion",
        Tag::List(3, version),
        false,
    );
    set("LevelName", Tag::string(&info.name), true);
    set("LastPlayed", Tag::Long(now), true);
    set("Time", Tag::Long(info.time), true);
    set("currentTick", Tag::Long(info.time), true);
    set("SpawnX", Tag::Int(info.spawn.0), true);
    set("SpawnY", Tag::Int(info.spawn.1), true);
    set("SpawnZ", Tag::Int(info.spawn.2), true);
    set(
        "rainLevel",
        Tag::Float(if info.raining { 1.0 } else { 0.0 }),
        true,
    );
    set(
        "lightningLevel",
        Tag::Float(if info.thundering { 1.0 } else { 0.0 }),
        true,
    );
    set("rainTime", Tag::Int(info.weather_time), true);
    set("lightningTime", Tag::Int(info.weather_time), true);
    set(
        "dodaylightcycle",
        Tag::Byte(info.daylight_cycle as i8),
        true,
    );
    set("doweathercycle", Tag::Byte(info.weather_cycle as i8), true);
    set("RandomSeed", Tag::Long(info.seed as i64), false);
    set(
        "Generator",
        Tag::Int(if kind == Kind::Vanilla { 1 } else { 2 }),
        false,
    );
    if fresh || entries.iter().any(|(k, _)| k == "BasaltGenerator") {
        // (seuls les mondes créés par Basalt portent cette marque)
        let mut set = |key: &str, value: Tag| match entries.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => entries.push((key.to_string(), value)),
        };
        set("BasaltGenerator", Tag::string(&info.generator));
        if let Some((world, dimension)) = &info.linked {
            set("BasaltLinkedWorld", Tag::string(world));
            set("BasaltDimension", Tag::Int(*dimension));
        }
        if fresh {
            let layers = match kind {
                Kind::Void => r#"{"block_name":"minecraft:air","count":1}"#.to_string(),
                _ => r#"{"block_name":"minecraft:stone","count":1},{"block_name":"minecraft:dirt","count":2},{"block_name":"minecraft:grass_block","count":1}"#.to_string(),
            };
            set(
                "FlatWorldLayers",
                Tag::string(&format!(
                    r#"{{"biome_id":1,"block_layers":[{}],"encoding_version":6,"structure_options":null,"world_version":"version.post_1_18"}}"#,
                    layers
                )),
            );
            set("GameType", Tag::Int(0));
            set("Difficulty", Tag::Int(2));
            set("commandsEnabled", Tag::Byte(1));
            set("hasBeenLoadedInCreative", Tag::Byte(1));
            set("spawnMobs", Tag::Byte(1));
            set("Dimension", Tag::Int(0));
            set("ForceGameType", Tag::Byte(0));
        }
    }
    let body = nbt::write_le(&Tag::Compound(entries));
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&STORAGE_VERSION.to_le_bytes());
    out.extend_from_slice(&(body.len() as i32).to_le_bytes());
    out.extend_from_slice(&body);
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("level.dat.tmp");
    std::fs::write(&tmp, &out)?;
    // (le jeu garde lui aussi la version précédente à côté)
    if level_path(dir).exists() {
        let _ = std::fs::copy(level_path(dir), dir.join("level.dat_old"));
    }
    std::fs::rename(&tmp, level_path(dir))?;
    std::fs::write(dir.join("levelname.txt"), info.name.as_bytes())
}

/// Hauteur maximale utilisée ici (évite un avertissement quand rien d'autre ne s'en sert).
pub const TOP: i32 = MAX_Y;

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Option<Arc<BlockTable>> {
        let data = crate::data::GameData::load(Path::new("data")).ok()?;
        Some(data.table.clone())
    }

    /// Mondes d'avant la 1.2.13 : blocs numérotés, en sous-chunks (version 0 à 7) ou en
    /// « LegacyTerrain » (avant la 1.0).
    #[test]
    fn numbered_blocks_of_old_worlds_are_read() {
        let Ok(data) = crate::data::GameData::load(Path::new("data")) else {
            return;
        };
        let t = data.table.clone();
        let name = |id: u32| data.block_name(id).unwrap_or("?").to_string();
        assert_eq!(name(t.legacy(1, 0)), "minecraft:stone");
        assert_eq!(name(t.legacy(1, 1)), "minecraft:granite");
        assert_eq!(name(t.legacy(35, 14)), "minecraft:red_wool");
        assert_eq!(name(t.legacy(5, 2)), "minecraft:birch_planks");
        assert_eq!(name(t.legacy(17, 0)), "minecraft:oak_log");
        assert_eq!(name(t.legacy(2, 0)), "minecraft:grass_block");
        assert_eq!(name(t.legacy(9, 0)), "minecraft:water");
        // Variante inconnue : la première ; numéro inconnu : de l'air
        assert_eq!(name(t.legacy(3, 15)), name(t.legacy(3, 0)));
        assert_eq!(t.legacy(242, 0), t.air);
        // Un sous-chunk de version 0 : pierre en bas, laine rouge au-dessus
        let mut sub = vec![0u8; 1 + 4096 + 2048];
        for i in 0..4096 {
            let y = i & 15;
            sub[1 + i] = if y == 0 {
                1
            } else if y == 1 {
                35
            } else {
                0
            };
            if y == 1 {
                sub[1 + 4096 + (i >> 1)] |= 14 << ((i & 1) * 4);
            }
        }
        let mut unknown = Vec::new();
        let read = read_sub_chunk(&sub, &t, &mut unknown).expect("sous-chunk lu");
        assert_eq!(name(read.blocks[0]), "minecraft:stone");
        assert_eq!(name(read.blocks[1]), "minecraft:red_wool");
        assert_eq!(read.blocks[2], t.air);
        // LegacyTerrain : 128 de haut, un bloc d'or en y = 70
        let mut old = vec![0u8; 16 * 16 * 128 * 2 + 16 * 16 * 128 + 256 + 1024];
        old[(3 * 16 + 5) * 128 + 70] = 41;
        let subs = read_legacy_terrain(&old, &t).expect("chunk lu");
        assert_eq!(subs.len(), 8);
        assert_eq!(
            name(subs[4].blocks[(3 * 16 + 5) * 16 + 6]),
            "minecraft:gold_block"
        );
    }

    #[test]
    fn block_ids_are_the_hash_of_their_description() {
        let Some(t) = table() else { return };
        assert!(t.entries.len() > 10_000);
        // Chaque bloc du jeu se relit : la description écrite redonne le même identifiant
        for (id, entry) in &t.entries {
            let mut pos = 0;
            let tag = nbt::read_le(entry, &mut pos).unwrap();
            assert_eq!(t.id_of(&tag), Some(*id), "{:?}", tag);
        }
        // Un état inconnu donne l'état par défaut, un bloc inconnu rien
        let odd = Tag::compound(vec![
            ("name", Tag::string("minecraft:stone")),
            ("states", Tag::compound(vec![("vieux", Tag::Int(3))])),
        ]);
        assert_eq!(t.id_of(&odd), t.defaults.get("minecraft:stone").copied());
        // Blocs renommés depuis : la couleur ou le bois était une propriété
        let old = |name: &str, key: &str, value: &str| {
            t.id_of(&Tag::compound(vec![
                ("name", Tag::string(name)),
                ("states", Tag::compound(vec![(key, Tag::string(value))])),
            ]))
        };
        assert_eq!(
            old("minecraft:wool", "color", "red"),
            t.defaults.get("minecraft:red_wool").copied()
        );
        assert_eq!(
            old("minecraft:planks", "wood_type", "spruce"),
            t.defaults.get("minecraft:spruce_planks").copied()
        );
        assert_eq!(
            old("minecraft:stained_glass", "color", "silver"),
            t.defaults
                .get("minecraft:light_gray_stained_glass")
                .copied()
        );
        assert_eq!(
            old("minecraft:stone", "stone_type", "granite"),
            t.defaults.get("minecraft:granite").copied()
        );
        assert_eq!(
            t.id_of(&Tag::compound(vec![(
                "name",
                Tag::string("minecraft:nexistepas")
            )])),
            None
        );
    }

    #[test]
    fn sub_chunks_are_written_and_read_back() {
        let Some(t) = table() else { return };
        let ids: Vec<u32> = t.entries.keys().copied().take(300).collect();
        for kinds in [1usize, 2, 5, 17, 40, 300] {
            let blocks: Vec<u32> = (0..4096).map(|i| ids[(i * 7 + i / 16) % kinds]).collect();
            let water: Vec<bool> = (0..4096).map(|i| i % 5 == 0).collect();
            let data = write_sub_chunk(-3, &blocks, Some(&water), &t);
            assert_eq!(&data[..3], &[9, 2, (-3i8) as u8]);
            let mut unknown = Vec::new();
            let sub = read_sub_chunk(&data, &t, &mut unknown).unwrap();
            assert_eq!(sub.blocks, blocks, "{} blocs différents", kinds);
            assert_eq!(
                sub.wet,
                (0..4096u16).filter(|i| i % 5 == 0).collect::<Vec<_>>()
            );
            assert!(unknown.is_empty());
        }
    }

    #[test]
    fn a_chunk_goes_to_the_database_and_comes_back() {
        let Some(t) = table() else { return };
        let dir = std::env::temp_dir().join(format!("basalt-mojang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let stone = t.defaults["minecraft:stone"];
        let stairs = t.defaults["minecraft:oak_stairs"];
        let block = |x: usize, y: i32, z: usize| match y {
            -64..=-10 => stone,
            70 if x == 3 && z == 9 => stairs,
            _ => t.air,
        };
        let wet = |x: usize, y: i32, z: usize| y == 70 && x == 3 && z == 9;
        let biome =
            |s: usize, x: usize, _y: usize, _z: usize| if s > 10 && x >= 8 { 4u32 } else { 1 };
        {
            let store = Store::open(&dir, t.clone(), true).unwrap();
            assert!(store.load(-2, 5).is_none());
            let mut batch = Batch::new();
            store.encode(-2, 5, &block, &wet, &biome, &mut batch);
            store.write(batch).unwrap();
        }
        let store = Store::open(&dir, t.clone(), true).unwrap();
        assert!(store.load(5, -2).is_none(), "seul le chunk écrit est là");
        let stored = store.load(-2, 5).unwrap();
        assert_eq!(stored.wet, vec![(3, 70, 9)]);
        let mut column = Column::from_blocks(
            &vec![t.air; 256 * (MAX_Y - MIN_Y + 1) as usize],
            t.air,
            super::super::generator::Biome::Plains,
        );
        let ids = stored.biome_ids.clone().unwrap();
        stored.apply(&mut column, t.air);
        for (x, y, z) in [
            (0, -64, 0),
            (15, -10, 15),
            (3, 70, 9),
            (3, 71, 9),
            (0, -9, 0),
            (7, 319, 7),
        ] {
            assert_eq!(
                column.get(x, y, z),
                block(x, y, z),
                "bloc en {} {} {}",
                x,
                y,
                z
            );
        }
        // Biomes : une valeur par case de 4×4×4, sous-chunk par sous-chunk
        assert_eq!((ids[0], ids[11 * 64], ids[11 * 64 + 2 * 16]), (1, 1, 4));
        assert_eq!(store.losses(), (Vec::new(), 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn level_dat_keeps_what_the_game_wrote() {
        let dir = std::env::temp_dir().join(format!("basalt-leveldat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let info = LevelInfo {
            name: "lobby".into(),
            generator: "void".into(),
            seed: 42,
            spawn: (1, 64, -3),
            time: 6000,
            raining: true,
            thundering: false,
            weather_time: 900,
            daylight_cycle: true,
            weather_cycle: false,
            protocol: 2225,
            linked: None,
            game_version: "1.26.60".into(),
        };
        write_level(&dir, &info).unwrap();
        let level = read_level(&dir).unwrap().unwrap();
        assert_eq!(level_generator(&level), (Kind::Void, 42, None));
        assert_eq!(
            (
                level.get("SpawnY").and_then(|t| t.as_int()),
                level.str_of("LevelName")
            ),
            (Some(64), Some("lobby"))
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("levelname.txt")).unwrap(),
            "lobby"
        );
        assert_eq!(
            (
                level.get("rainTime"),
                level.get("dodaylightcycle"),
                level.get("doweathercycle")
            ),
            (
                Some(&Tag::Int(900)),
                Some(&Tag::Byte(1)),
                Some(&Tag::Byte(0))
            )
        );
        // Un monde du jeu : sa graine et son type restent, ce que Basalt ignore aussi
        let game = Tag::compound(vec![
            ("RandomSeed", Tag::Long(-77)),
            ("Generator", Tag::Int(1)),
            ("educationFeaturesEnabled", Tag::Byte(1)),
        ]);
        let body = nbt::write_le(&game);
        let mut raw = 10i32.to_le_bytes().to_vec();
        raw.extend_from_slice(&(body.len() as i32).to_le_bytes());
        raw.extend_from_slice(&body);
        std::fs::write(dir.join("level.dat"), raw).unwrap();
        write_level(&dir, &LevelInfo { time: 99, ..info }).unwrap();
        let level = read_level(&dir).unwrap().unwrap();
        assert_eq!(
            level_generator(&level),
            (Kind::Vanilla, -77i64 as u64, None)
        );
        assert_eq!(level.get("educationFeaturesEnabled"), Some(&Tag::Byte(1)));
        assert_eq!(level.get("Time").and_then(|t| t.as_i64()), Some(99));
        assert!(
            level.get("BasaltGenerator").is_none(),
            "un monde du jeu n'est pas marqué comme créé par Basalt"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Le Nether et l'End d'un monde du jeu sont rangés dans la même base, sous des clés qui
    /// portent leur numéro de dimension. Chaque dimension s'ouvre à part, sur la même base
    /// (partagée) : chacune ne voit que ses chunks, et ce qu'elle écrit reste à sa place.
    #[test]
    fn dimensions_share_the_game_database() {
        let Some(t) = table() else { return };
        let root = std::env::temp_dir().join(format!("basalt-mojang-dim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("monde");
        let (rack, stone, end) = (
            t.defaults["minecraft:netherrack"],
            t.defaults["minecraft:stone"],
            t.defaults["minecraft:end_stone"],
        );
        let air = t.air;
        let fill = |id: u32, top: i32| {
            move |_x: usize, y: i32, _z: usize| if (0..=top).contains(&y) { id } else { air }
        };
        let over = Store::open(&src, t.clone(), false).unwrap();
        let nether = Store::open_dimension(&src, 1, t.clone(), false).unwrap();
        let the_end = Store::open_dimension(&src, 2, t.clone(), false).unwrap();
        assert!(
            Arc::ptr_eq(&over.shared, &nether.shared),
            "une seule base ouverte pour les trois"
        );
        for (store, id, top) in [(&over, stone, 60), (&nether, rack, 40), (&the_end, end, 20)] {
            let mut batch = Batch::new();
            store.encode(
                3,
                -1,
                &fill(id, top),
                &|_, _, _| false,
                &|_, _, _, _| 8,
                &mut batch,
            );
            store.write(batch).unwrap();
        }
        // Les clés du jeu : 9 ou 10 octets pour le monde normal, 13 ou 14 avec la dimension
        let keys = over.db().keys();
        for dimension in 0..3 {
            assert!(keys
                .iter()
                .filter_map(|k| parse_chunk_key(k))
                .any(|(_, _, d, tag, _)| d == dimension && tag == TAG_VERSION));
        }
        assert!(keys
            .iter()
            .any(|k| k.len() == 14 && k[8..12] == 1i32.to_le_bytes() && k[12] == TAG_SUB_CHUNK));
        drop((over, nether, the_end));
        // Rouverte plus tard : chaque dimension retrouve ses blocs, et seulement les siens
        let column_of = |store: &Store| {
            let mut column = Column::from_blocks(
                &vec![t.air; 256 * (MAX_Y - MIN_Y + 1) as usize],
                t.air,
                super::super::generator::Biome::Plains,
            );
            store
                .load(3, -1)
                .expect("chunk enregistré")
                .apply(&mut column, t.air);
            column
        };
        for (dimension, id, top) in [(0, stone, 60), (1, rack, 40), (2, end, 20)] {
            let store = Store::open_dimension(&src, dimension, t.clone(), false).unwrap();
            let column = column_of(&store);
            assert_eq!(
                (column.get(5, top, 5), column.get(5, top + 1, 5)),
                (id, t.air),
                "dimension {}",
                dimension
            );
            assert_eq!(store.chunks(), vec![(3, -1)]);
            assert!(store.load(0, 0).is_none());
        }
        assert!(Store::open_dimension(&src, 7, t.clone(), false)
            .unwrap()
            .chunks()
            .is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Un chunk d'avant la 1.18 (pas de « Data3D », rien sous y = 0) : ses biomes viennent du
    /// « Data2D », et il se pose sur le terrain généré, dont il garde le sous-sol ; son ancien
    /// fond de bedrock laisse place au terrain.
    #[test]
    fn a_chunk_from_before_caves_and_cliffs_keeps_the_new_underground() {
        let Some(t) = table() else { return };
        let dir = std::env::temp_dir().join(format!("basalt-mojang-ancien-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (bedrock, dirt, deepslate) = (
            t.defaults["minecraft:bedrock"],
            t.defaults["minecraft:dirt"],
            t.defaults["minecraft:deepslate"],
        );
        let store = Store::open(&dir, t.clone(), false).unwrap();
        // Le sous-chunk 0 (y de 0 à 15) : bedrock de 0 à 2, terre au-dessus jusqu'à 10
        let mut blocks = vec![t.air; 4096];
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..=10 {
                    blocks[(x << 8) | (z << 4) | y] = if y <= 2 { bedrock } else { dirt };
                }
            }
        }
        let mut data_2d = vec![0u8; 512];
        data_2d.extend((0..256).map(|i| if i % 16 < 8 { 2 } else { 21 })); // désert à l'ouest, jungle à l'est
        store
            .write(vec![
                (chunk_key(0, 0, 0, TAG_VERSION, None), Some(vec![22])),
                (
                    chunk_key(0, 0, 0, TAG_SUB_CHUNK, Some(0)),
                    Some(write_sub_chunk(0, &blocks, None, &t)),
                ),
                (chunk_key(0, 0, 0, TAG_DATA_2D, None), Some(data_2d)),
            ])
            .unwrap();
        let stored = store.load(0, 0).unwrap();
        assert!(stored.old_height);
        let biomes = stored.biome_ids.clone().unwrap();
        assert_eq!(biomes.len(), SECTIONS * 64);
        // (case x = 0 : désert ; case x = 3 : jungle ; la même à toutes les hauteurs)
        assert_eq!(
            (biomes[0], biomes[3 * 16], biomes[20 * 64 + 3 * 16 + 2]),
            (2, 21, 21)
        );
        // Posé sur une colonne « générée » : ardoise partout
        let mut column = Column::from_blocks(
            &vec![deepslate; 256 * (MAX_Y - MIN_Y + 1) as usize],
            t.air,
            super::super::generator::Biome::Plains,
        );
        stored.apply(&mut column, t.air);
        assert_eq!(column.get(4, -30, 4), deepslate, "le sous-sol généré reste");
        assert_eq!(
            (column.get(4, 0, 4), column.get(4, 2, 4)),
            (deepslate, deepslate),
            "l'ancien fond de bedrock s'en va"
        );
        assert_eq!(
            (
                column.get(4, 3, 4),
                column.get(4, 10, 4),
                column.get(4, 11, 4),
                column.get(4, 100, 4)
            ),
            (dirt, dirt, t.air, t.air)
        );
        // Un chunk d'aujourd'hui, lui, n'a rien sous ce qui est enregistré
        let mut batch = Batch::new();
        store.encode(
            1,
            0,
            &|_, y, _| if y == 5 { dirt } else { t.air },
            &|_, _, _| false,
            &|_, _, _, _| 1,
            &mut batch,
        );
        store.write(batch).unwrap();
        assert!(!store.load(1, 0).unwrap().old_height);
        // Réécrit par Basalt, le vieux chunk passe au format d'aujourd'hui
        let mut batch = Batch::new();
        store.encode(
            0,
            0,
            &|x, y, z| column.get(x, y, z),
            &|_, _, _| false,
            &|s, x, _, z| biomes[s * 64 + (x / 4) * 16 + (z / 4) * 4] as u32,
            &mut batch,
        );
        store.write(batch).unwrap();
        assert!(store.raw(&chunk_key(0, 0, 0, TAG_DATA_2D, None)).is_none());
        let again = store.load(0, 0).unwrap();
        assert!(!again.old_height);
        assert_eq!(again.biome_ids.unwrap()[3 * 16], 21);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un sous-chunk de plus de 256 blocs différents se lit sans rien perdre.
    #[test]
    fn a_crowded_sub_chunk_is_read_without_loss() {
        let Some(t) = table() else { return };
        let mut ids: Vec<u32> = t.entries.keys().copied().collect();
        ids.sort_unstable();
        ids.truncate(600);
        let blocks: Vec<u32> = (0..4096).map(|i| ids[i % ids.len()]).collect();
        let raw = write_sub_chunk(2, &blocks, None, &t);
        let sub = read_sub_chunk(&raw, &t, &mut Vec::new()).unwrap();
        let section = Section::from_cells(&sub.blocks);
        assert!(matches!(section, Section::Wide { .. }));
        assert_eq!(section.palette().len(), 600);
        for i in [0usize, 255, 256, 599, 4095] {
            assert_eq!(section.get(i >> 8, i & 15, (i >> 4) & 15), blocks[i]);
        }
        // Et une colonne dont une section se remplit au-delà de 256 blocs passe aux indices larges
        let mut column = Column::from_blocks(
            &vec![t.air; 256 * (MAX_Y - MIN_Y + 1) as usize],
            t.air,
            super::super::generator::Biome::Plains,
        );
        assert!(matches!(column.sections[4], Section::Uniform(_)));
        for (k, id) in ids.iter().enumerate().take(300) {
            assert!(
                column.set(k >> 4 & 15, (k >> 8) as i32, k & 15, *id),
                "bloc {}",
                k
            );
        }
        for (k, id) in ids.iter().enumerate().take(300) {
            assert_eq!(column.get(k >> 4 & 15, (k >> 8) as i32, k & 15), *id);
        }
        assert!(matches!(column.sections[4], Section::Wide { .. }));
    }

    /// Lecture d'un vrai monde du jeu (`BASALT_MOJANG_WORLD=<dossier>`) : affiche ce qui s'y trouve.
    #[test]
    #[ignore]
    fn reads_a_world_saved_by_the_game() {
        let Ok(dir) = std::env::var("BASALT_MOJANG_WORLD") else {
            return;
        };
        let data = crate::data::GameData::load(Path::new("data")).unwrap();
        let dir = PathBuf::from(dir);
        let level = read_level(&dir).unwrap().unwrap();
        println!(
            "level.dat : {:?}, nom {:?}, apparition {:?} {:?} {:?}",
            level_generator(&level),
            level.str_of("LevelName"),
            level.get("SpawnX"),
            level.get("SpawnY"),
            level.get("SpawnZ")
        );
        let store = Store::open(&dir, data.table.clone(), false).unwrap();
        let keys = store.db().keys();
        let mut tags: std::collections::BTreeMap<u8, usize> = Default::default();
        let mut chunks = Vec::new();
        for k in &keys {
            if k.len() == 9 || k.len() == 10 {
                *tags.entry(k[8]).or_default() += 1;
                if k.len() == 9 && (k[8] == TAG_VERSION || k[8] == TAG_OLD_VERSION) {
                    chunks.push((
                        i32::from_le_bytes(k[0..4].try_into().unwrap()),
                        i32::from_le_bytes(k[4..8].try_into().unwrap()),
                    ));
                }
            }
        }
        println!(
            "{} clés, par sorte : {:?}, {} chunks",
            keys.len(),
            tags,
            chunks.len()
        );
        let actors = store.actors();
        let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
        for a in &actors {
            *kinds
                .entry(a.str_of("identifier").unwrap_or("?").to_string())
                .or_default() += 1;
        }
        println!("{} entités : {:?}", actors.len(), kinds);
        for a in actors.iter().take(2) {
            if let Tag::Compound(entries) = a {
                let keys: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{}={}",
                            k,
                            match v {
                                Tag::Byte(b) => format!("b{}", b),
                                Tag::Int(i) => format!("i{}", i),
                                Tag::Long(l) => format!("l{}", l),
                                Tag::Float(f) => format!("f{}", f),
                                Tag::Short(h) => format!("s{}", h),
                                Tag::List(t, l) => format!("list{}x{}", t, l.len()),
                                Tag::Compound(c) => format!("{{{}}}", c.len()),
                                _ => "?".into(),
                            }
                        )
                    })
                    .collect();
                println!("ACTEUR {}", keys.join(" "));
                println!(
                    "ATTR {:?}",
                    a.get("Attributes")
                        .map(|t| format!("{:?}", t).chars().take(700).collect::<String>())
                );
                println!("DEFS {:?}", a.get("definitions"));
            }
        }
        for k in keys.iter().filter(|k| k.starts_with(b"digp")).take(3) {
            println!(
                "DIGP clé {:?} valeur {:?}",
                k,
                store.db().get(k).map(|v| v.len())
            );
        }
        for k in keys
            .iter()
            .filter(|k| k.starts_with(b"actorprefix"))
            .take(2)
        {
            println!("ACTORKEY {:?}", k);
        }
        if let Some(a) = actors.first() {
            println!("première : Pos {:?} Rotation {:?} IsBaby {:?} Variant {:?} Color {:?} IsTamed {:?} Health? {:?}", a.get("Pos"), a.get("Rotation"), a.get("IsBaby"), a.get("Variant"), a.get("Color"), a.get("IsTamed"), a.get("Attributes").map(|_| "oui"));
        }
        let other: std::collections::BTreeSet<String> = keys
            .iter()
            .filter(|k| k.len() != 9 && k.len() != 10 && k.len() != 13 && k.len() != 14)
            .map(|k| String::from_utf8_lossy(&k[..k.len().min(11)]).to_string())
            .collect();
        println!("autres clés : {:?}", other);
        let mut counts: HashMap<u32, usize> = HashMap::new();
        let (mut wet, mut biomes) = (0, 0);
        for (cx, cz) in &chunks {
            let stored = store
                .load(*cx, *cz)
                .expect("chunk annoncé par sa clé de version");
            let mut column = Column::from_blocks(
                &vec![data.table.air; 256 * (MAX_Y - MIN_Y + 1) as usize],
                data.table.air,
                super::super::generator::Biome::Plains,
            );
            wet += stored.wet.len();
            biomes += stored.biome_ids.is_some() as usize;
            stored.apply(&mut column, data.table.air);
            for x in 0..16 {
                for z in 0..16 {
                    for y in MIN_Y..=MAX_Y {
                        *counts.entry(column.get(x, y, z)).or_default() += 1;
                    }
                }
            }
        }
        let mut top: Vec<(usize, String)> = counts
            .iter()
            .map(|(id, n)| (*n, data.block_name(*id).unwrap_or("?").to_string()))
            .collect();
        top.sort_by(|a, b| b.cmp(a));
        println!("blocs : {:?}", &top[..top.len().min(14)]);
        println!("cases avec de l'eau en plus : {}, chunks avec biomes : {}, pertes (inconnus, sous-chunks illisibles) : {:?}", wet, biomes, store.losses());
        assert!(!chunks.is_empty());
    }
}

#[cfg(test)]
mod actor_tests {
    use super::*;

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }

    /// Une vraie base écrite par le jeu (monde plat d'avant la 1.18, voir tests/mondes) : ses
    /// chunks, ses biomes « Data2D » et ses moutons se lisent ; les moutons, rangés à l'ancienne
    /// (liste par chunk), passent sous leurs propres clés, puis Basalt peut remplacer ceux qu'il
    /// a repris sans toucher aux autres.
    #[test]
    fn reads_a_base_written_by_the_game() {
        let Ok(data) = crate::data::GameData::load(Path::new("data")) else {
            return;
        };
        let t = data.table.clone();
        let dir = std::env::temp_dir().join(format!("basalt-mojang-plat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(Path::new("tests/mondes/plat-1.16/db"), &dir.join("db"));
        let store = Store::open(&dir, t.clone(), false).unwrap();
        let mut chunks = store.chunks();
        chunks.sort_unstable();
        assert_eq!(chunks.len(), 57);
        let name = |id: u32| data.block_name(id).unwrap_or("?").to_string();
        for (cx, cz) in &chunks {
            let stored = store.load(*cx, *cz).unwrap();
            assert!(stored.old_height, "chunk d'avant la 1.18");
            assert!(stored.biome_ids.is_some(), "biomes du Data2D");
            let mut column = Column::from_blocks(
                &vec![t.air; 256 * (MAX_Y - MIN_Y + 1) as usize],
                t.air,
                super::super::generator::Biome::Plains,
            );
            stored.apply(&mut column, t.air);
            // (monde plat : terre et herbe sur le fond ; le fond de bedrock laisse place à ce qui
            // était dessous dans la colonne, ici de l'air)
            assert_eq!(
                (
                    name(column.get(7, 1, 7)),
                    name(column.get(7, 2, 7)),
                    name(column.get(7, 3, 7)),
                    name(column.get(7, 4, 7))
                ),
                (
                    "minecraft:dirt".into(),
                    "minecraft:dirt".into(),
                    "minecraft:grass_block".into(),
                    "minecraft:air".into()
                )
            );
        }
        assert!(store.losses().0.is_empty() && store.losses().1 == 0);
        // Les moutons : d'abord en liste par chunk, sans identifiant à eux
        let before = store.actors_with_keys();
        assert_eq!(before.len(), 4);
        assert!(before
            .iter()
            .all(|(id, a)| id.is_none() && a.str_of("identifier") == Some("minecraft:sheep")));
        assert_eq!(store.modernize_actors().unwrap(), 4);
        let after = store.actors_with_keys();
        assert_eq!(after.len(), 4);
        assert!(after.iter().all(|(id, _)| id
            .map(|i| i[..4] == MOVED_MARK.to_be_bytes())
            .unwrap_or(false)));
        assert!(
            store.db().keys().iter().all(|k| parse_chunk_key(k)
                .map(|(.., tag, _)| tag != TAG_ENTITIES)
                .unwrap_or(true)),
            "plus de liste à l'ancienne"
        );
        // (aucun n'est encore à Basalt)
        let (first, second) = (after[0].0.unwrap(), after[1].0.unwrap());
        let pos = |a: &Tag| match a.get("Pos") {
            Some(Tag::List(_, p)) => (p[0].as_f32().unwrap_or(0.0), p[2].as_f32().unwrap_or(0.0)),
            _ => (0.0, 0.0),
        };
        let chunk_of = |a: &Tag| {
            (
                (pos(a).0 / 16.0).floor() as i32,
                (pos(a).1 / 16.0).floor() as i32,
            )
        };
        let (cx, cz) = chunk_of(&after[0].1);
        assert!(!store.has_actors(cx, cz));
        // Basalt reprend le premier : en réécrivant les entités de son chunk, il le remplace
        store.set_replaced([first].into_iter().collect());
        assert!(store.has_actors(cx, cz));
        let cow = nbt::write_le(&Tag::compound(vec![
            ("identifier", Tag::string("minecraft:sheep")),
            ("UniqueID", Tag::Long(actor_unique_id(9))),
        ]));
        store.write_actors(cx, cz, &[(9, cow)]).unwrap();
        let ids: Vec<[u8; 8]> = store
            .actors_with_keys()
            .into_iter()
            .filter_map(|(id, _)| id)
            .collect();
        assert_eq!(ids.len(), 4);
        assert!(!ids.contains(&first) && ids.contains(&second));
        assert!(ids.iter().any(|i| i[..4] == ACTOR_MARK.to_be_bytes()));
        assert!(store
            .raw(&{
                let mut k = b"actorprefix".to_vec();
                k.extend_from_slice(&first);
                k
            })
            .is_none());
        // Et rien ne se mélange avec une autre dimension
        assert!(Store::open_dimension(&dir, 1, t.clone(), false)
            .unwrap()
            .actors()
            .is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Les entités vont dans la dimension que nomme la liste de leur chunk.
    #[test]
    fn actors_belong_to_their_dimension() {
        let Ok(data) = crate::data::GameData::load(Path::new("data")) else {
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("basalt-mojang-dim-acteurs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let over = Store::open(&dir, data.table.clone(), false).unwrap();
        let nether = Store::open_dimension(&dir, 1, data.table.clone(), false).unwrap();
        let mob = |kind: &str, n: u32| {
            nbt::write_le(&Tag::compound(vec![
                ("identifier", Tag::string(kind)),
                ("UniqueID", Tag::Long(actor_unique_id(n))),
            ]))
        };
        let a = over.reserve_actors(1);
        let b = nether.reserve_actors(1);
        assert_ne!(a, b, "numéros communs aux deux dimensions");
        over.write_actors(0, 0, &[(a, mob("minecraft:cow", a))])
            .unwrap();
        nether
            .write_actors(0, 0, &[(b, mob("minecraft:ghast", b))])
            .unwrap();
        let kinds = |s: &Store| {
            s.actors()
                .iter()
                .map(|t| t.str_of("identifier").unwrap_or("?").to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&over), ["minecraft:cow"]);
        assert_eq!(kinds(&nether), ["minecraft:ghast"]);
        assert!(over.has_actors(0, 0) && nether.has_actors(0, 0));
        nether.write_actors(0, 0, &[]).unwrap();
        assert_eq!(kinds(&over), ["minecraft:cow"]);
        assert!(kinds(&nether).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Les entités d'un chunk s'écrivent sous les clés du jeu et se relisent ; une nouvelle
    /// écriture remplace celles de Basalt et laisse celles d'une autre origine.
    #[test]
    fn actors_are_stored_the_way_the_game_stores_them() {
        let Ok(data) = crate::data::GameData::load(Path::new("data")) else {
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("basalt-mojang-acteurs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir, data.table.clone(), true).unwrap();
        assert_eq!(store.next_actor(), 1);
        let cow = |n: u32| {
            nbt::write_le(&Tag::compound(vec![
                ("identifier", Tag::string("minecraft:cow")),
                ("UniqueID", Tag::Long(actor_unique_id(n))),
            ]))
        };
        // Une entité écrite par le jeu lui-même dans ce chunk (compteur de sessions 3, numéro 96)
        let foreign = [0u8, 0, 0, 3, 0, 0, 0, 96];
        let mut key = b"actorprefix".to_vec();
        key.extend_from_slice(&foreign);
        store
            .write(vec![
                (
                    key.clone(),
                    Some(nbt::write_le(&Tag::compound(vec![(
                        "identifier",
                        Tag::string("minecraft:sheep"),
                    )]))),
                ),
                (digp_key(2, -7, 0), Some(foreign.to_vec())),
            ])
            .unwrap();
        assert!(
            !store.has_actors(2, -7),
            "celle du jeu n'est pas comptée comme une entité de Basalt"
        );
        store
            .write_actors(2, -7, &[(1, cow(1)), (2, cow(2))])
            .unwrap();
        assert!(store.has_actors(2, -7) && !store.has_actors(2, -6));
        assert_eq!(store.next_actor(), 3);
        // La liste du chunk : l'entité du jeu, puis les deux de Basalt, chacune sur huit octets
        let list = store.db().get(&digp_key(2, -7, 0)).unwrap();
        assert_eq!(list.len(), 24);
        assert_eq!(&list[..8], &foreign);
        assert_eq!(&list[8..16], &[0x00, 0x42, 0x41, 0x53, 0, 0, 0, 1]);
        // (même rapport entre la clé et l'identifiant que dans les mondes du jeu : moitié haute
        // en négatif, moitié basse telle quelle)
        assert_eq!(actor_unique_id(1), -(0x0042_4153i64 << 32) + 1);
        let kinds = |s: &Store| {
            let mut k: Vec<String> = s
                .actors()
                .iter()
                .map(|a| a.str_of("identifier").unwrap_or("?").to_string())
                .collect();
            k.sort();
            k
        };
        assert_eq!(
            kinds(&store),
            ["minecraft:cow", "minecraft:cow", "minecraft:sheep"]
        );
        // Réécriture : une seule vache désormais ; puis plus aucune
        store.write_actors(2, -7, &[(3, cow(3))]).unwrap();
        assert_eq!(kinds(&store), ["minecraft:cow", "minecraft:sheep"]);
        store.write_actors(2, -7, &[]).unwrap();
        assert_eq!(kinds(&store), ["minecraft:sheep"]);
        assert_eq!(
            store.db().get(&digp_key(2, -7, 0)).unwrap(),
            foreign.to_vec()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
