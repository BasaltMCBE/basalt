//! `basalt gen-palette` : la palette des blocs (`data/block_palette.nbt`) produite à partir de
//! la liste des blocs que Mojang publie, sans module dans le serveur officiel.
//!
//! Mojang publie dans `Mojang/bedrock-samples` (`metadata/vanilladata_modules/mojang-blocks.json`),
//! pour chaque version du jeu, la liste des blocs avec le nom de leurs états, et pour chaque
//! état toutes ses valeurs. Les identifiants réseau des blocs sont un hachage (FNV-1a 32 bits)
//! du bloc et de ses états, écrits en NBT petit-boutiste ; `name_hash` est le FNV-1 64 bits
//! du nom, qui sert aussi à ranger la palette. Tout se calcule donc ici.
//!
//! Deux choses ne sont pas dans la liste de Mojang et viennent de la palette précédente :
//! - quelques blocs n'ont qu'une partie des valeurs d'un état (la liste donne l'âge de 0 à 15
//!   pour tous ; la verrue du Nether n'en a que 4) : pour un bloc déjà connu, ses valeurs
//!   connues sont gardées ; un bloc nouveau prend toutes les valeurs (signalé) ;
//! - quelques blocs internes ou d'Education Edition, absents de la liste, sont gardés tels
//!   quels ; le numéro `version` des états aussi.
//!
//! Vérifié sur la 1.26.60 : les 23 960 états produits sont exactement ceux de BedrockData.

use std::collections::{BTreeSet, HashMap};

use crate::json::Value;
use crate::nbt::Tag;

/// Ce que la génération a trouvé, pour le rapport.
#[derive(Debug, Default)]
pub struct Report {
    pub blocks: usize,
    pub states: usize,
    /// Blocs apparus depuis la palette précédente
    pub added: Vec<String>,
    /// Blocs gardés de la palette précédente faute d'être dans la liste
    pub kept: Vec<String>,
    /// (bloc, état) dont les valeurs sont prises entières dans la liste, sans vérification
    pub unchecked: Vec<(String, String)>,
}

/// Un état d'un bloc : nom et valeur, dans le type du jeu.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Val {
    Bool(bool),
    Int(i32),
    Str(String),
}

impl Val {
    fn tag(&self) -> Tag {
        match self {
            Val::Bool(b) => Tag::Byte(*b as i8),
            Val::Int(i) => Tag::Int(*i),
            Val::Str(s) => Tag::string(s),
        }
    }
    fn of(tag: &Tag) -> Option<Val> {
        Some(match tag {
            Tag::Byte(b) => Val::Bool(*b != 0),
            Tag::Int(i) => Val::Int(*i),
            Tag::Str(s) => Val::Str(s.clone()),
            _ => return None,
        })
    }
}

pub fn fnv1_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        h ^= *b as u64;
    }
    h
}

/// Identifiant réseau d'un état : FNV-1a du NBT petit-boutiste `{name, states}`, les états
/// rangés par nom.
fn network_id(name: &str, states: &[(String, Val)]) -> u32 {
    let mut sorted: Vec<(String, Tag)> = states.iter().map(|(k, v)| (k.clone(), v.tag())).collect();
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    crate::world::mojang::fnv1a(&crate::nbt::write_le(&Tag::Compound(vec![
        ("name".to_string(), Tag::string(name)),
        ("states".to_string(), Tag::Compound(sorted)),
    ])))
}

/// Palette précédente : par bloc, ses états (dans l'ordre du fichier) et le numéro `version`.
struct Old {
    states: HashMap<String, Vec<Vec<(String, Val)>>>,
    version: i32,
}

fn read_old(palette: &Tag) -> Result<Old, String> {
    let list = palette
        .get("blocks")
        .and_then(|b| b.as_list())
        .ok_or("palette précédente : liste « blocks » absente")?;
    let mut states: HashMap<String, Vec<Vec<(String, Val)>>> = HashMap::new();
    let mut versions: HashMap<i32, usize> = HashMap::new();
    for b in list {
        let name = b
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or("palette précédente : bloc sans nom")?;
        let st = match b.get("states") {
            Some(Tag::Compound(entries)) => entries
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), Val::of(v)?)))
                .collect(),
            _ => Vec::new(),
        };
        states.entry(name.to_string()).or_default().push(st);
        if let Some(v) = b.get("version").and_then(|v| v.as_int()) {
            *versions.entry(v).or_default() += 1;
        }
    }
    // (le numéro le plus courant : tous les états de la 1.26 portent le même)
    let version = versions
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(v, _)| v)
        .unwrap_or(0);
    Ok(Old { states, version })
}

/// Produit la palette. `blocks_json` : le contenu de `mojang-blocks.json` ; `previous` : la
/// palette précédente (`data/block_palette.nbt`, déjà décompressée et lue).
pub fn generate(blocks_json: &str, previous: &Tag) -> Result<(Tag, Report), String> {
    let doc = crate::json::parse(blocks_json)
        .map_err(|e| format!("mojang-blocks.json illisible : {}", e))?;
    let old = read_old(previous)?;
    // Valeurs de chaque état, dans l'ordre de la liste
    let mut values: HashMap<String, Vec<Val>> = HashMap::new();
    for p in doc
        .get("block_properties")
        .and_then(|p| p.as_arr())
        .ok_or("mojang-blocks.json : « block_properties » absent")?
    {
        let name = p
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or("état sans nom")?;
        let kind = p.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let mut list = Vec::new();
        for v in p.get("values").and_then(|v| v.as_arr()).unwrap_or(&[]) {
            let v = v.get("value").ok_or("valeur d'état sans « value »")?;
            list.push(match (kind, v) {
                ("bool", Value::Bool(b)) => Val::Bool(*b),
                ("int", Value::Num(n)) => Val::Int(*n as i32),
                ("string", Value::Str(s)) => Val::Str(s.clone()),
                _ => return Err(format!("état {} : valeur de type inattendu", name)),
            });
        }
        values.insert(name.to_string(), list);
    }
    let mut report = Report::default();
    let mut out: Vec<(String, Vec<(String, Val)>)> = Vec::new();
    let mut listed: BTreeSet<String> = BTreeSet::new();
    for item in doc
        .get("data_items")
        .and_then(|d| d.as_arr())
        .ok_or("mojang-blocks.json : « data_items » absent")?
    {
        let name = item
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or("bloc sans nom")?
            .to_string();
        let props: Vec<String> = item
            .get("properties")
            .and_then(|p| p.as_arr())
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                p.get("name")
                    .and_then(|n| n.as_str())
                    .map(|s| s.to_string())
            })
            .collect();
        let known = old.states.get(&name);
        if known.is_none() {
            report.added.push(name.clone());
        }
        // Valeurs possibles de chaque état : celles de la liste, réduites à celles que le
        // bloc avait déjà s'il est connu et avait cet état
        let mut lists: Vec<Vec<Val>> = Vec::new();
        for p in &props {
            let all = values.get(p).ok_or_else(|| {
                format!("bloc {} : état {} absent de « block_properties »", name, p)
            })?;
            let had: Option<BTreeSet<&Val>> = known
                .map(|states| {
                    states
                        .iter()
                        .flat_map(|s| s.iter().filter(|(k, _)| k == p).map(|(_, v)| v))
                        .collect()
                })
                .filter(|s: &BTreeSet<&Val>| !s.is_empty());
            let list: Vec<Val> = match &had {
                Some(had) => all.iter().filter(|v| had.contains(v)).cloned().collect(),
                None => {
                    if all.len() > 2 {
                        report.unchecked.push((name.clone(), p.clone()));
                    }
                    all.clone()
                }
            };
            if list.is_empty() {
                return Err(format!("bloc {} : aucune valeur pour l'état {}", name, p));
            }
            lists.push(list);
        }
        // Toutes les combinaisons ; la première (première valeur de chaque état) est l'état
        // par défaut du jeu
        let mut combos: Vec<Vec<(String, Val)>> = vec![Vec::new()];
        for (p, list) in props.iter().zip(&lists) {
            let mut next = Vec::with_capacity(combos.len() * list.len());
            for v in list {
                for c in &combos {
                    let mut c = c.clone();
                    c.push((p.clone(), v.clone()));
                    next.push(c);
                }
            }
            combos = next;
            if combos.len() > 100_000 {
                return Err(format!("bloc {} : trop d'états", name));
            }
        }
        for c in combos {
            out.push((name.clone(), c));
        }
        listed.insert(name);
    }
    // Blocs de la palette précédente absents de la liste : gardés tels quels
    let mut gone: Vec<&String> = old.states.keys().filter(|n| !listed.contains(*n)).collect();
    gone.sort();
    for name in gone {
        report.kept.push(name.clone());
        for st in &old.states[name] {
            out.push((name.clone(), st.clone()));
        }
    }
    // Rangement du jeu : par FNV-1 64 bits du nom, chaque bloc gardant l'ordre de ses états
    out.sort_by_key(|(name, _)| fnv1_64(name.as_bytes()));
    let mut blocks = Vec::with_capacity(out.len());
    for (name, states) in &out {
        let entries: Vec<(String, Tag)> =
            states.iter().map(|(k, v)| (k.clone(), v.tag())).collect();
        blocks.push(Tag::Compound(vec![
            (
                "network_id".to_string(),
                Tag::Int(network_id(name, states) as i32),
            ),
            (
                "name_hash".to_string(),
                Tag::Long(fnv1_64(name.as_bytes()) as i64),
            ),
            ("name".to_string(), Tag::string(name)),
            ("version".to_string(), Tag::Int(old.version)),
            ("states".to_string(), Tag::Compound(entries)),
        ]));
    }
    report.blocks = listed.len() + report.kept.len();
    report.states = blocks.len();
    Ok((
        Tag::Compound(vec![("blocks".to_string(), Tag::List(10, blocks))]),
        report,
    ))
}

/// Les états d'une palette, comme un ensemble comparable (nom, états rangés, identifiant).
pub fn state_set(palette: &Tag) -> BTreeSet<(String, Vec<(String, String)>, i32)> {
    let mut out = BTreeSet::new();
    for b in palette
        .get("blocks")
        .and_then(|b| b.as_list())
        .unwrap_or(&[])
    {
        let name = b
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let mut st: Vec<(String, String)> = match b.get("states") {
            Some(Tag::Compound(e)) => e
                .iter()
                .map(|(k, v)| (k.clone(), format!("{:?}", v)))
                .collect(),
            _ => Vec::new(),
        };
        st.sort();
        out.insert((
            name,
            st,
            b.get("network_id").and_then(|n| n.as_int()).unwrap_or(0),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette_file() -> Tag {
        let raw = std::fs::read("data/block_palette.nbt").expect("data/block_palette.nbt");
        crate::nbt::read_be(&crate::data::gunzip(&raw, 64 * 1024 * 1024).unwrap()).unwrap()
    }

    #[test]
    fn hashes_match_the_shipped_palette() {
        let pal = palette_file();
        for b in pal
            .get("blocks")
            .unwrap()
            .as_list()
            .unwrap()
            .iter()
            .take(3000)
        {
            let name = b.get("name").unwrap().as_str().unwrap();
            let states: Vec<(String, Val)> = match b.get("states") {
                Some(Tag::Compound(e)) => e
                    .iter()
                    .map(|(k, v)| (k.clone(), Val::of(v).unwrap()))
                    .collect(),
                _ => Vec::new(),
            };
            assert_eq!(
                network_id(name, &states) as i32,
                b.get("network_id").unwrap().as_int().unwrap(),
                "{}",
                name
            );
            assert_eq!(
                fnv1_64(name.as_bytes()) as i64,
                b.get("name_hash").unwrap().as_i64().unwrap(),
                "{}",
                name
            );
        }
    }

    #[test]
    fn a_small_list_gives_the_known_states() {
        let pal = palette_file();
        // Deux blocs connus (états réduits à ceux qu'ils avaient) et un nouveau
        let json = r#"{"block_properties":[
            {"name":"direction","type":"int","values":[{"value":0},{"value":1},{"value":2},{"value":3}]},
            {"name":"honey_level","type":"int","values":[{"value":0},{"value":1},{"value":2},{"value":3},{"value":4},{"value":5}]},
            {"name":"age","type":"int","values":[{"value":0},{"value":1},{"value":2},{"value":3},{"value":4},{"value":5},{"value":6},{"value":7},{"value":8},{"value":9},{"value":10},{"value":11},{"value":12},{"value":13},{"value":14},{"value":15}]}],
          "data_items":[
            {"name":"minecraft:bee_nest","properties":[{"name":"direction"},{"name":"honey_level"}]},
            {"name":"minecraft:nether_wart","properties":[{"name":"age"}]},
            {"name":"minecraft:basalt_test_block","properties":[{"name":"direction"}]}]}"#;
        let (out, report) = generate(json, &pal).unwrap();
        let count = |n: &str| {
            out.get("blocks")
                .unwrap()
                .as_list()
                .unwrap()
                .iter()
                .filter(|b| b.get("name").unwrap().as_str() == Some(n))
                .count()
        };
        assert_eq!(
            (
                count("minecraft:bee_nest"),
                count("minecraft:nether_wart"),
                count("minecraft:basalt_test_block")
            ),
            (24, 4, 4)
        );
        assert_eq!(
            report.added,
            vec!["minecraft:basalt_test_block".to_string()]
        );
        // Les blocs absents de cette petite liste sont gardés
        assert!(report.kept.iter().any(|n| n == "minecraft:stone"));
        // Le premier état d'un bloc est son état par défaut (premières valeurs)
        let first = out
            .get("blocks")
            .unwrap()
            .as_list()
            .unwrap()
            .iter()
            .find(|b| b.get("name").unwrap().as_str() == Some("minecraft:bee_nest"))
            .unwrap();
        assert_eq!(
            first
                .get("states")
                .unwrap()
                .get("honey_level")
                .and_then(|h| h.as_int()),
            Some(0)
        );
    }

    /// Avec la liste complète de Mojang posée dans `target/mojang-blocks.json` (prise dans
    /// bedrock-samples), la palette produite est exactement celle de BedrockData.
    #[test]
    fn the_full_list_reproduces_bedrock_data() {
        let Ok(json) = std::fs::read_to_string("target/mojang-blocks.json") else {
            return;
        };
        let pal = palette_file();
        let (out, _) = generate(&json, &pal).unwrap();
        assert_eq!(state_set(&out), state_set(&pal));
    }
}
