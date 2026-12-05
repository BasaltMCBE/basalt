//! Règles d'apparition du jeu, lues dans ses fichiers `spawn_rules`.
//!
//! Le serveur officiel décrit dans `behavior_packs/vanilla/spawn_rules` (ou, depuis la 1.21,
//! l'archive `behavior_packs/vanilla/__brarchive/spawn_rules.brarchive`) où et à quelle
//! fréquence chaque créature apparaît : poids, taille des groupes, biomes (par étiquette),
//! surface, sous terre ou sous l'eau, hauteur, densité. Ces fichiers appartiennent à Mojang
//! et ne sont pas fournis avec Basalt. Posés dans un dossier `spawn_rules` à côté du serveur
//! (fichiers `.json` ou archive `.brarchive`, ceux d'un pack de comportement aussi), ils
//! remplacent les valeurs que Basalt garde écrites dans son code ; sans eux, rien ne change.
//!
//! Les étiquettes des biomes (« animal », « monster », « taiga »…) viennent de
//! `data/biome_definitions.nbt`, fourni avec Basalt.
//!
//! Ce qui est lu : `weight`, `herd` (tailles), `biome_filter` (`has_biome_tag`,
//! `is_snow_covered`, `all_of`, `any_of`, `none_of`), `spawns_on_surface`,
//! `spawns_underground`, `spawns_underwater`, `height_filter`, `density_limit`,
//! `permute_type`. Le reste (lumière, bloc du sol, difficulté…) suit les règles de Basalt.

use std::collections::HashMap;
use std::path::Path;

use crate::json::Value;
use crate::world::vanilla::B;

/// Où une créature apparaîtrait.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Place {
    Surface,
    Underground,
    Water,
}

/// Filtre de biome d'une condition.
#[derive(Debug, Clone)]
enum Filter {
    /// `has_biome_tag` : l'étiquette, et vrai pour « == »
    Tag(String, bool),
    /// `is_snow_covered`
    Snow(bool),
    All(Vec<Filter>),
    Any(Vec<Filter>),
    NoneOf(Vec<Filter>),
    /// Test inconnu de Basalt : jamais vrai
    Unknown,
}

/// Une condition d'apparition d'une créature (un élément de `conditions`).
#[derive(Debug, Clone)]
pub(super) struct Rule {
    pub weight: u32,
    pub herd: Option<(u32, u32)>,
    filter: Option<Filter>,
    surface: bool,
    underground: bool,
    underwater: bool,
    height: Option<(i32, i32)>,
    density_surface: Option<u32>,
    density_underground: Option<u32>,
    /// (poids, créature ; `None` : elle reste ce qu'elle est)
    pub permute: Vec<(u32, Option<String>)>,
}

impl Rule {
    /// Densité permise à cet endroit (`density_limit`)
    pub fn density(&self, place: Place) -> Option<u32> {
        match place {
            Place::Underground => self.density_underground,
            _ => self.density_surface,
        }
    }
}

pub(super) struct SpawnRules {
    /// Identifiant (« minecraft:cow ») -> ses conditions
    rules: HashMap<String, Vec<Rule>>,
    /// Identifiant du biome (« minecraft:plains ») -> ses étiquettes
    tags: HashMap<String, Vec<String>>,
}

impl SpawnRules {
    /// Lit le dossier `dir` (fichiers `.json` et archives `.brarchive`). `None` si le dossier
    /// n'existe pas, ou s'il ne contient aucune règle lisible.
    pub fn load(dir: &Path, data: &Path) -> Option<SpawnRules> {
        if !dir.is_dir() {
            return None;
        }
        let mut docs: Vec<(String, String)> = Vec::new();
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            // (fichiers raisonnables seulement : 8 Mo au plus)
            if std::fs::metadata(&path)
                .map(|m| !m.is_file() || m.len() > 8 * 1024 * 1024)
                .unwrap_or(true)
            {
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            if name.ends_with(".brarchive") {
                match brarchive(&raw) {
                    Some(list) => {
                        docs.extend(list.into_iter().filter(|(n, _)| n.ends_with(".json")))
                    }
                    None => warn!("Règles d'apparition : archive {} illisible", name),
                }
            } else if name.ends_with(".json") {
                if let Ok(text) = String::from_utf8(raw) {
                    docs.push((name, text));
                }
            }
        }
        let mut rules: HashMap<String, Vec<Rule>> = HashMap::new();
        let mut bad = 0;
        for (name, text) in docs {
            match parse_file(&text) {
                Some((id, list)) => {
                    // (un fichier lu plus tard, d'un pack par exemple, remplace le précédent)
                    rules.insert(id, list);
                }
                None => {
                    bad += 1;
                    if bad == 1 {
                        warn!("Règles d'apparition : {} illisible", name);
                    }
                }
            }
        }
        if rules.is_empty() {
            warn!(
                "Règles d'apparition : aucune règle lisible dans {} ; valeurs de Basalt gardées",
                dir.display()
            );
            return None;
        }
        let tags =
            biome_tags(&crate::data::data_file(data, "biome_definitions.nbt")).unwrap_or_default();
        if tags.is_empty() {
            warn!("Règles d'apparition : étiquettes des biomes introuvables (data/biome_definitions.nbt) ; valeurs de Basalt gardées");
            return None;
        }
        info!(
            "Règles d'apparition : {} créatures lues depuis {}{}",
            rules.len(),
            dir.display(),
            if bad > 0 {
                format!(" ({} fichiers illisibles)", bad)
            } else {
                String::new()
            }
        );
        Some(SpawnRules { rules, tags })
    }

    /// Cette créature a-t-elle des règles ?
    pub fn has(&self, id: &str) -> bool {
        self.rules.contains_key(id)
    }

    /// Créatures qu'une règle de `id` peut faire apparaître à sa place (`permute_type`)
    pub fn permuted(&self, id: &str) -> Vec<String> {
        self.rules
            .get(id)
            .map(|list| {
                list.iter()
                    .flat_map(|r| r.permute.iter().filter_map(|(_, t)| t.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// La première condition de `id` qui vaut ici (biome, lieu, hauteur).
    pub fn matching(&self, id: &str, biome: B, place: Place, y: i32) -> Option<&Rule> {
        let tags = self
            .tags
            .get(&format!("minecraft:{}", bedrock_biome(biome)));
        self.rules.get(id)?.iter().find(|r| {
            let at = match place {
                Place::Surface => r.surface,
                Place::Underground => r.underground,
                Place::Water => r.underwater,
            };
            at && r
                .height
                .map(|(lo, hi)| (lo..=hi).contains(&y))
                .unwrap_or(true)
                && r.filter
                    .as_ref()
                    .map(|f| passes(f, tags, biome))
                    .unwrap_or(true)
        })
    }
}

/// Le filtre vaut-il pour ce biome ?
fn passes(f: &Filter, tags: Option<&Vec<String>>, biome: B) -> bool {
    match f {
        Filter::Tag(t, eq) => tags.map(|l| l.iter().any(|x| x == t)).unwrap_or(false) == *eq,
        Filter::Snow(eq) => biome.snowy() == *eq,
        Filter::All(l) => l.iter().all(|f| passes(f, tags, biome)),
        Filter::Any(l) => l.iter().any(|f| passes(f, tags, biome)),
        Filter::NoneOf(l) => !l.iter().any(|f| passes(f, tags, biome)),
        Filter::Unknown => false,
    }
}

/// Un filtre de biome : un objet (`test`, ou `all_of` / `any_of` / `none_of`), ou une liste
/// (toutes ses entrées doivent valoir).
fn parse_filter(v: &Value, depth: u32) -> Filter {
    if depth > 16 {
        return Filter::Unknown;
    }
    let list = |v: &Value| match v {
        Value::Arr(items) => items.iter().map(|i| parse_filter(i, depth + 1)).collect(),
        other => vec![parse_filter(other, depth + 1)],
    };
    match v {
        Value::Arr(_) => Filter::All(list(v)),
        Value::Obj(_) => {
            if let Some(l) = v.get("all_of") {
                return Filter::All(list(l));
            }
            if let Some(l) = v.get("any_of") {
                return Filter::Any(list(l));
            }
            if let Some(l) = v.get("none_of") {
                return Filter::NoneOf(list(l));
            }
            let eq = !matches!(
                v.get("operator").and_then(|o| o.as_str()),
                Some("!=" | "<>" | "not")
            );
            match v.get("test").and_then(|t| t.as_str()) {
                Some("has_biome_tag") => match v.get("value").and_then(|t| t.as_str()) {
                    Some(tag) => Filter::Tag(tag.to_string(), eq),
                    None => Filter::Unknown,
                },
                Some("is_snow_covered") => {
                    let want = v.get("value").and_then(|b| b.as_bool()).unwrap_or(true);
                    Filter::Snow(want == eq)
                }
                _ => Filter::Unknown,
            }
        }
        _ => Filter::Unknown,
    }
}

/// Un fichier de règles : l'identifiant de la créature et ses conditions.
fn parse_file(text: &str) -> Option<(String, Vec<Rule>)> {
    let doc = crate::json::parse(text).ok()?;
    let root = doc.get("minecraft:spawn_rules")?;
    let id = root
        .get("description")?
        .get("identifier")?
        .as_str()?
        .to_string();
    let mut list = Vec::new();
    for c in root
        .get("conditions")
        .and_then(|c| c.as_arr())
        .unwrap_or(&[])
    {
        let num = |v: Option<&Value>| v.and_then(|n| n.as_f64());
        let weight = num(c.get("minecraft:weight").and_then(|w| w.get("default")))
            .unwrap_or(0.0)
            .max(0.0) as u32;
        // (`herd` : un objet, ou une liste de variantes de mêmes tailles)
        let herd_of = |h: &Value| {
            Some((
                num(h.get("min_size"))?.max(1.0) as u32,
                num(h.get("max_size"))?.max(1.0) as u32,
            ))
        };
        let herd = match c.get("minecraft:herd") {
            Some(Value::Arr(items)) => items.first().and_then(herd_of),
            Some(h) => herd_of(h),
            None => None,
        }
        .map(|(lo, hi)| (lo.min(16), hi.max(lo).min(16)));
        let height = c
            .get("minecraft:height_filter")
            .and_then(|h| Some((num(h.get("min"))? as i32, num(h.get("max"))? as i32)));
        let density = c.get("minecraft:density_limit");
        let permute = match c.get("minecraft:permute_type") {
            Some(Value::Arr(items)) => items
                .iter()
                .map(|p| {
                    // (« minecraft:pillager<événement> » : l'événement n'est pas suivi)
                    let kind = p
                        .get("entity_type")
                        .and_then(|t| t.as_str())
                        .map(|t| t.split('<').next().unwrap_or(t).to_string());
                    (num(p.get("weight")).unwrap_or(0.0).max(0.0) as u32, kind)
                })
                .collect(),
            _ => Vec::new(),
        };
        list.push(Rule {
            weight,
            herd,
            filter: c.get("minecraft:biome_filter").map(|f| parse_filter(f, 0)),
            surface: c.get("minecraft:spawns_on_surface").is_some(),
            underground: c.get("minecraft:spawns_underground").is_some(),
            underwater: c.get("minecraft:spawns_underwater").is_some(),
            height,
            density_surface: density
                .and_then(|d| num(d.get("surface")))
                .map(|n| n.max(0.0) as u32),
            density_underground: density
                .and_then(|d| num(d.get("underground")))
                .map(|n| n.max(0.0) as u32),
            permute,
        });
    }
    Some((id, list))
}

/// Les fichiers d'une archive `.brarchive` du jeu : en-tête de 16 octets (le nombre
/// d'entrées à l'octet 8), puis une entrée de 256 octets par fichier (longueur du nom sur un
/// octet, le nom, et en fin d'entrée position et taille sur 4 octets chacune), puis les
/// données.
fn brarchive(d: &[u8]) -> Option<Vec<(String, String)>> {
    let u32_at = |p: usize| {
        d.get(p..p + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let n = u32_at(8)?;
    if n > 100_000 {
        return None;
    }
    let base = 16 + n * 256;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let e = 16 + i * 256;
        let len = *d.get(e)? as usize;
        let name = std::str::from_utf8(d.get(e + 1..e + 1 + len.min(247))?)
            .ok()?
            .to_string();
        let (off, size) = (u32_at(e + 248)?, u32_at(e + 252)?);
        let body = d.get(base + off..base.checked_add(off)?.checked_add(size)?)?;
        if let Ok(text) = std::str::from_utf8(body) {
            out.push((name, text.to_string()));
        }
    }
    Some(out)
}

/// Étiquettes de chaque biome, d'après `biome_definitions.nbt` (liste de noms
/// `biomeStringList`, et pour chaque biome l'indice de son nom et ceux de ses étiquettes).
fn biome_tags(path: &Path) -> Option<HashMap<String, Vec<String>>> {
    let raw = std::fs::read(path).ok()?;
    let data = crate::data::gunzip(&raw, 16 * 1024 * 1024).ok()?;
    let root = crate::nbt::read_be(&data)?;
    let strings: Vec<&str> = root
        .get("biomeStringList")?
        .as_list()?
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    let index = |t: &crate::nbt::Tag| -> Option<usize> {
        match t {
            crate::nbt::Tag::Short(v) => Some(*v as u16 as usize),
            crate::nbt::Tag::Int(v) => Some(*v as usize),
            crate::nbt::Tag::Byte(v) => Some(*v as u8 as usize),
            _ => None,
        }
    };
    let mut out = HashMap::new();
    for b in root.get("biomeData")?.as_list()? {
        let Some(name) = b.get("index").and_then(index).and_then(|i| strings.get(i)) else {
            continue;
        };
        let tags = b
            .get("data")
            .and_then(|d| d.get("tags"))
            .and_then(|t| t.get("tags"))
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
            .iter()
            .filter_map(index)
            .filter_map(|i| strings.get(i))
            .map(|s| s.to_string())
            .collect();
        out.insert(name.to_string(), tags);
    }
    Some(out)
}

/// Nom d'un biome dans les fichiers du jeu (noms d'avant la 1.18 pour les plus anciens).
fn bedrock_biome(b: B) -> &'static str {
    match b {
        B::WindsweptHills => "extreme_hills",
        B::Swamp => "swampland",
        B::SnowyPlains => "ice_plains",
        B::MushroomFields => "mushroom_island",
        B::SparseJungle => "jungle_edge",
        B::StonyShore => "stone_beach",
        B::SnowyBeach => "cold_beach",
        B::DarkForest => "roofed_forest",
        B::SnowyTaiga => "cold_taiga",
        B::OldGrowthPineTaiga => "mega_taiga",
        B::WindsweptForest => "extreme_hills_plus_trees",
        B::Badlands => "mesa",
        B::WoodedBadlands => "mesa_plateau_stone",
        B::WindsweptGravellyHills => "extreme_hills_mutated",
        B::IceSpikes => "ice_plains_spikes",
        B::OldGrowthBirchForest => "birch_forest_mutated",
        B::OldGrowthSpruceTaiga => "redwood_taiga_mutated",
        B::WindsweptSavanna => "savanna_mutated",
        B::ErodedBadlands => "mesa_bryce",
        other => other.name(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_read_and_filtered_by_biome_tags() {
        let text = r#"{"format_version":"1.8.0","minecraft:spawn_rules":{"description":{"identifier":"minecraft:wolf","population_control":"animal"},"conditions":[{"minecraft:spawns_on_surface":{},"minecraft:weight":{"default":8},"minecraft:herd":{"min_size":4,"max_size":4},"minecraft:permute_type":[{"weight":95},{"weight":5,"entity_type":"minecraft:fox<minecraft:born>"}],"minecraft:biome_filter":{"all_of":[{"test":"has_biome_tag","operator":"==","value":"taiga"},{"test":"has_biome_tag","operator":"!=","value":"mega"}]}}]}}"#;
        let (id, list) = parse_file(text).unwrap();
        assert_eq!(
            (id.as_str(), list.len(), list[0].weight, list[0].herd),
            ("minecraft:wolf", 1, 8, Some((4, 4)))
        );
        assert_eq!(
            list[0].permute,
            vec![(95, None), (5, Some("minecraft:fox".to_string()))]
        );
        let mut tags = HashMap::new();
        tags.insert(
            "minecraft:taiga".to_string(),
            vec!["animal".to_string(), "taiga".to_string()],
        );
        tags.insert(
            "minecraft:mega_taiga".to_string(),
            vec!["taiga".to_string(), "mega".to_string()],
        );
        let mut rules = HashMap::new();
        rules.insert(id, list);
        let r = SpawnRules { rules, tags };
        assert!(r
            .matching("minecraft:wolf", B::Taiga, Place::Surface, 70)
            .is_some());
        assert!(r
            .matching("minecraft:wolf", B::OldGrowthPineTaiga, Place::Surface, 70)
            .is_none());
        assert!(r
            .matching("minecraft:wolf", B::Taiga, Place::Underground, 70)
            .is_none());
        assert!(r
            .matching("minecraft:wolf", B::Plains, Place::Surface, 70)
            .is_none());
        assert_eq!(
            r.permuted("minecraft:wolf"),
            vec!["minecraft:fox".to_string()]
        );
    }

    #[test]
    fn biome_tags_come_from_the_shipped_data() {
        let tags = biome_tags(Path::new("data/biome_definitions.nbt"))
            .expect("data/biome_definitions.nbt");
        assert!(tags["minecraft:plains"].iter().any(|t| t == "animal"));
        // Chaque biome de Basalt a son nom dans les données du jeu
        for b in [
            B::Ocean,
            B::Plains,
            B::WindsweptHills,
            B::Swamp,
            B::SnowyPlains,
            B::MushroomFields,
            B::DarkForest,
            B::SnowyTaiga,
            B::Badlands,
            B::WoodedBadlands,
            B::ErodedBadlands,
            B::IceSpikes,
            B::OldGrowthSpruceTaiga,
            B::CherryGrove,
            B::PaleGarden,
            B::DeepDark,
            B::Meadow,
        ] {
            assert!(
                tags.contains_key(&format!("minecraft:{}", bedrock_biome(b))),
                "{:?}",
                b
            );
        }
    }

    #[test]
    fn brarchive_entries_are_read() {
        let mut d = vec![0u8; 16 + 256];
        d[8] = 1;
        let name = b"cow.json";
        d[16] = name.len() as u8;
        d[17..17 + name.len()].copy_from_slice(name);
        let body = b"{}";
        d[16 + 252..16 + 256].copy_from_slice(&(body.len() as u32).to_le_bytes());
        d.extend_from_slice(body);
        assert_eq!(
            brarchive(&d),
            Some(vec![("cow.json".to_string(), "{}".to_string())])
        );
    }
}
