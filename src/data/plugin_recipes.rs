//! Recettes ajoutées ou retirées par les plugins : établi (avec ou sans forme), four et
//! alambic.
//!
//! Le registre est commun à tout le processus, comme les comportements des blocs de plugin
//! (`block::custom`) : le fil des plugins l'écrit par le serveur, qui le relit pour vérifier
//! une fabrication, une cuisson ou un mélange. Le jeu doit aussi connaître les recettes
//! d'établi pour les proposer : le paquet de recettes relevé sur le serveur officiel est
//! réécrit (`rewrite_crafting`) à chaque changement, puis renvoyé aux joueurs.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use super::recipes::{Ingredient, Recipe, Recipes, Shape};

/// Au plus autant de recettes de chaque sorte par serveur.
pub const MAX_RECIPES: usize = 4096;
/// Numéros réseau des recettes de plugin (ceux du jeu restent bien en dessous).
const FIRST_NET_ID: u32 = 1_000_000;

/// Une recette d'établi de plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Craft {
    /// Nom de la recette (« monplugin:pioche »)
    pub id: String,
    /// 0 : sans forme
    pub width: usize,
    pub height: usize,
    /// Cases ligne par ligne (avec forme) ou ingrédients (sans forme) : nom complet d'objet,
    /// ou « tag:minecraft:planks » pour une famille
    pub cells: Vec<Option<String>>,
    pub output: String,
    pub count: u8,
    pub meta: u16,
}

/// Cuisson de plugin : objet obtenu (nom court), sorte (0 : autre, 1 : minerai, 2 : aliment)
/// et expérience par objet.
#[derive(Debug, Clone, Copy)]
pub struct Smelt {
    pub output: &'static str,
    pub kind: u8,
    pub xp: f32,
}

#[derive(Default)]
pub struct Registry {
    pub crafts: Vec<Craft>,
    /// Les mêmes, sous la forme que comprend la vérification des fabrications
    pub compiled: Recipes,
    /// Objets dont les recettes d'établi du jeu sont retirées
    pub removed: HashSet<String>,
    /// Cuissons ajoutées, par objet cuit (nom court)
    pub smelts: HashMap<String, Smelt>,
    /// Objets que le four ne cuit plus (nom court)
    pub no_smelt: HashSet<String>,
    /// Alambic : (flacon, variante ou u16::MAX pour toutes, ingrédient) → (flacon, variante ;
    /// u16::MAX : celle du flacon)
    pub brews: HashMap<(String, u16, String), (String, u16)>,
    /// Mélanges retirés : (flacon, ingrédient)
    pub no_brew: HashSet<(String, String)>,
    /// Tailleur de pierre : recettes ajoutées, objets dont les recettes du jeu sont retirées
    pub cuts: Vec<Cut>,
    pub no_cut: HashSet<String>,
    /// Table de forgeron : recettes ajoutées, objets dont les recettes du jeu sont retirées
    pub smiths: Vec<Smith>,
    pub no_smith: HashSet<String>,
}

/// Recette de tailleur de pierre de plugin : un objet en donne un autre.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub id: String,
    pub input: String,
    pub output: String,
    pub count: u8,
}

/// Recette de table de forgeron de plugin : modèle, objet et matière donnent un objet (qui
/// garde l'usure et les enchantements de l'objet de départ).
#[derive(Debug, Clone, PartialEq)]
pub struct Smith {
    pub id: String,
    pub template: String,
    pub base: String,
    pub addition: String,
    pub output: String,
}

/// Numéros réseau des recettes de tailleur et de forgeron de plugin (leur rang ensuite).
pub const CUT_NET_ID: u32 = 2_000_000;
pub const SMITH_NET_ID: u32 = 3_000_000;

static REG: RwLock<Option<Registry>> = RwLock::new(None);
static ANY: AtomicBool = AtomicBool::new(false);
static STAMP: AtomicU64 = AtomicU64::new(0);

fn full(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    if name.contains(':') {
        name
    } else {
        format!("minecraft:{}", name)
    }
}

fn short(name: &str) -> String {
    full(name).trim_start_matches("minecraft:").to_string()
}

/// Lit le registre (rien tant qu'aucun plugin n'a touché aux recettes).
pub fn with<T>(f: impl FnOnce(&Registry) -> Option<T>) -> Option<T> {
    if !ANY.load(Ordering::Relaxed) {
        return None;
    }
    let guard = REG.read().ok()?;
    guard.as_ref().and_then(f)
}

fn change(f: impl FnOnce(&mut Registry)) {
    if let Ok(mut guard) = REG.write() {
        f(guard.get_or_insert_with(Registry::default));
        ANY.store(true, Ordering::Relaxed);
        STAMP.fetch_add(1, Ordering::Relaxed);
    }
}

/// Change à chaque modification : le serveur renvoie alors les recettes aux joueurs.
pub fn stamp() -> u64 {
    STAMP.load(Ordering::Relaxed)
}

/// Oublie tout (plugins rechargés).
pub fn clear() {
    if ANY.load(Ordering::Relaxed) {
        change(|r| *r = Registry::default());
    }
}

/// Les recettes d'établi du jeu qui donnent cet objet sont-elles retirées ?
pub fn removed(output: &str) -> bool {
    with(|r| r.removed.contains(output).then_some(())).is_some()
}

fn ingredient(text: &str) -> Ingredient {
    match text.strip_prefix("tag:") {
        Some(tag) => Ingredient::Tag(full(tag)),
        None => Ingredient::Item(full(text)),
    }
}

fn compile(crafts: &[Craft]) -> Recipes {
    let mut out = Recipes::default();
    for c in crafts {
        let shape = if c.width == 0 {
            Shape::Shapeless(c.cells.iter().flatten().map(|t| ingredient(t)).collect())
        } else {
            Shape::Shaped {
                width: c.width,
                height: c.height,
                cells: c
                    .cells
                    .iter()
                    .map(|t| t.as_deref().map(ingredient))
                    .collect(),
            }
        };
        out.by_output
            .entry(c.output.clone())
            .or_default()
            .push(Recipe {
                shape,
                count: c.count as u16,
                id: String::new(),
            });
    }
    out
}

/// Ajoute (ou remplace, même nom) une recette d'établi.
pub fn add_craft(mut c: Craft) -> Result<(), String> {
    c.output = full(&c.output);
    c.cells = c
        .cells
        .into_iter()
        .map(|t| {
            t.filter(|t| !t.is_empty() && t != "minecraft:air")
                .map(|t| match t.strip_prefix("tag:") {
                    Some(tag) => format!("tag:{}", full(tag)),
                    None => full(&t),
                })
        })
        .collect();
    c.count = c.count.clamp(1, 64);
    if c.width == 0 {
        c.cells.retain(|t| t.is_some());
        if c.cells.is_empty() || c.cells.len() > 9 {
            return Err("une recette sans forme demande de 1 à 9 ingrédients".into());
        }
    } else if c.width > 3 || c.height == 0 || c.height > 3 || c.cells.len() != c.width * c.height {
        return Err("une recette avec forme tient en 3 lignes de 3 cases".into());
    } else if c.cells.iter().all(|t| t.is_none()) {
        return Err("recette vide".into());
    }
    let mut result = Ok(());
    change(|r| {
        r.crafts.retain(|o| o.id != c.id);
        if r.crafts.len() >= MAX_RECIPES {
            result = Err(format!("au plus {} recettes de plugin", MAX_RECIPES));
            return;
        }
        r.crafts.push(c);
        r.compiled = compile(&r.crafts);
    });
    result
}

/// Retire une recette d'établi : celle de plugin de ce nom, sinon toutes celles (du jeu et
/// des plugins) qui donnent cet objet. Vrai si quelque chose a changé.
pub fn remove_craft(what: &str) -> bool {
    let mut done = false;
    change(|r| {
        let before = r.crafts.len();
        r.crafts.retain(|c| c.id != what);
        if r.crafts.len() == before {
            let item = full(what);
            r.crafts.retain(|c| c.output != item);
            done = r.removed.insert(item) || r.crafts.len() != before;
        } else {
            done = true;
        }
        r.compiled = compile(&r.crafts);
    });
    done
}

fn tagged(t: &str) -> String {
    match t.strip_prefix("tag:").or_else(|| t.strip_prefix('#')) {
        Some(tag) => format!("tag:{}", full(tag)),
        None => full(t),
    }
}

/// Ajoute (ou remplace, même nom) une recette de tailleur de pierre.
pub fn add_cut(id: &str, input: &str, output: &str, count: u8) -> Result<(), String> {
    let cut = Cut {
        id: id.to_string(),
        input: tagged(input),
        output: full(output),
        count: count.clamp(1, 64),
    };
    let mut result = Ok(());
    change(|r| {
        r.cuts.retain(|c| c.id != cut.id);
        if r.cuts.len() >= MAX_RECIPES {
            result = Err(format!("au plus {} recettes de plugin", MAX_RECIPES));
        } else {
            r.cuts.push(cut);
        }
    });
    result
}

/// Retire une recette de tailleur : celle de plugin de ce nom, sinon toutes celles qui
/// donnent cet objet (du jeu comprises).
pub fn remove_cut(what: &str) {
    change(|r| {
        let before = r.cuts.len();
        r.cuts.retain(|c| c.id != what);
        if r.cuts.len() == before {
            let item = full(what);
            r.cuts.retain(|c| c.output != item);
            r.no_cut.insert(item);
        }
    });
}

/// Tailleur : la recette de plugin que le jeu désigne par ce numéro, si elle accepte ce bloc.
pub fn cut_by_net_id(net_id: u32, input: &str) -> Option<(String, u8)> {
    let rank = net_id.checked_sub(CUT_NET_ID)? as usize;
    if rank >= MAX_RECIPES {
        return None;
    }
    with(|r| {
        let c = r.cuts.get(rank)?;
        ingredient(&c.input)
            .accepts(input)
            .then(|| (c.output.clone(), c.count))
    })
}

/// Tailleur : une recette de plugin pour ce bloc qui donne l'objet annoncé.
pub fn cut_by_output(input: &str, announced: &str) -> Option<(String, u8)> {
    let wanted = full(announced);
    with(|r| {
        r.cuts
            .iter()
            .find(|c| c.output == wanted && ingredient(&c.input).accepts(input))
            .map(|c| (c.output.clone(), c.count))
    })
}

/// Les recettes de tailleur du jeu qui donnent cet objet sont-elles retirées ?
pub fn cut_removed(output: &str) -> bool {
    with(|r| r.no_cut.contains(&full(output)).then_some(())).is_some()
}

/// Ajoute (ou remplace, même nom) une recette de table de forgeron.
pub fn add_smith(
    id: &str,
    template: &str,
    base: &str,
    addition: &str,
    output: &str,
) -> Result<(), String> {
    let smith = Smith {
        id: id.to_string(),
        template: tagged(template),
        base: tagged(base),
        addition: tagged(addition),
        output: full(output),
    };
    let mut result = Ok(());
    change(|r| {
        r.smiths.retain(|c| c.id != smith.id);
        if r.smiths.len() >= MAX_RECIPES {
            result = Err(format!("au plus {} recettes de plugin", MAX_RECIPES));
        } else {
            r.smiths.push(smith);
        }
    });
    result
}

/// Retire une recette de forgeron : celle de plugin de ce nom, sinon toutes celles qui
/// donnent cet objet (du jeu comprises).
pub fn remove_smith(what: &str) {
    change(|r| {
        let before = r.smiths.len();
        r.smiths.retain(|c| c.id != what);
        if r.smiths.len() == before {
            let item = full(what);
            r.smiths.retain(|c| c.output != item);
            r.no_smith.insert(item);
        }
    });
}

/// Table de forgeron selon les plugins : Some(objet) pour une recette de plugin.
pub fn smith(template: &str, base: &str, addition: &str) -> Option<String> {
    with(|r| {
        r.smiths
            .iter()
            .find(|s| {
                ingredient(&s.template).accepts(template)
                    && ingredient(&s.base).accepts(base)
                    && ingredient(&s.addition).accepts(addition)
            })
            .map(|s| s.output.clone())
    })
}

/// Les recettes de forgeron du jeu qui donnent cet objet sont-elles retirées ?
pub fn smith_removed(output: &str) -> bool {
    with(|r| r.no_smith.contains(&full(output)).then_some(())).is_some()
}

/// Noms donnés une fois pour toutes aux objets cuits par les plugins (`smelt_result` rend un
/// nom statique) : au plus `MAX_RECIPES` noms différents.
fn intern(name: String) -> Option<&'static str> {
    static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let mut guard = NAMES.lock().ok()?;
    let names = guard.get_or_insert_with(HashMap::new);
    if let Some(n) = names.get(&name) {
        return Some(n);
    }
    if names.len() >= MAX_RECIPES {
        return None;
    }
    let leaked: &'static str = Box::leak(name.clone().into_boxed_str());
    names.insert(name, leaked);
    Some(leaked)
}

/// Four : `input` donne `output` (sorte : « ore », « food » ou autre ; expérience par objet).
pub fn add_smelt(input: &str, output: &str, kind: &str, xp: f32) -> Result<(), String> {
    let Some(out) = intern(short(output)) else {
        return Err(format!("au plus {} cuissons de plugin", MAX_RECIPES));
    };
    let kind = match kind {
        "ore" | "minerai" => 1,
        "food" | "aliment" => 2,
        _ => 0,
    };
    let mut result = Ok(());
    change(|r| {
        if r.smelts.len() >= MAX_RECIPES {
            result = Err(format!("au plus {} cuissons de plugin", MAX_RECIPES));
            return;
        }
        let input = short(input);
        r.no_smelt.remove(&input);
        r.smelts.insert(
            input,
            Smelt {
                output: out,
                kind,
                xp: if xp.is_finite() {
                    xp.clamp(0.0, 100.0)
                } else {
                    0.0
                },
            },
        );
    });
    result
}

/// Le four ne cuit plus `input`.
pub fn remove_smelt(input: &str) {
    change(|r| {
        let input = short(input);
        r.smelts.remove(&input);
        r.no_smelt.insert(input);
    });
}

/// Ce que donne la cuisson de cet objet (nom court) selon les plugins : Some(None) si elle
/// est retirée, None pour s'en tenir au jeu.
pub fn smelt(short: &str) -> Option<Option<(&'static str, bool, bool)>> {
    with(|r| {
        if let Some(s) = r.smelts.get(short) {
            return Some(Some((s.output, s.kind == 1, s.kind == 2)));
        }
        r.no_smelt.contains(short).then_some(None)
    })
}

/// Expérience d'une cuisson de plugin, d'après l'objet obtenu (nom court).
pub fn smelt_xp(result_short: &str) -> Option<f32> {
    with(|r| {
        r.smelts
            .values()
            .find(|s| s.output == result_short)
            .map(|s| s.xp)
    })
}

/// Alambic : `input` (avec cette variante, ou toutes si None) et `reagent` donnent `output`
/// (avec cette variante, ou celle du flacon si None).
pub fn add_brew(
    input: &str,
    meta: Option<u16>,
    reagent: &str,
    output: &str,
    out_meta: Option<u16>,
) -> Result<(), String> {
    let mut result = Ok(());
    change(|r| {
        if r.brews.len() >= MAX_RECIPES {
            result = Err(format!("au plus {} mélanges de plugin", MAX_RECIPES));
            return;
        }
        r.no_brew.remove(&(full(input), full(reagent)));
        r.brews.insert(
            (full(input), meta.unwrap_or(u16::MAX), full(reagent)),
            (full(output), out_meta.unwrap_or(u16::MAX)),
        );
    });
    result
}

/// L'alambic ne mélange plus `input` et `reagent`.
pub fn remove_brew(input: &str, reagent: &str) {
    change(|r| {
        let (input, reagent) = (full(input), full(reagent));
        r.brews
            .retain(|(i, _, g), _| !(*i == input && *g == reagent));
        r.no_brew.insert((input, reagent));
    });
}

/// Ce que donne ce mélange selon les plugins : Some(None) s'il est retiré, None pour s'en
/// tenir au jeu.
pub fn brew(input: &str, meta: u16, reagent: &str) -> Option<Option<(String, u16)>> {
    with(|r| {
        let found = r
            .brews
            .get(&(input.to_string(), meta, reagent.to_string()))
            .or_else(|| {
                r.brews
                    .get(&(input.to_string(), u16::MAX, reagent.to_string()))
            });
        if let Some((out, m)) = found {
            return Some(Some((out.clone(), if *m == u16::MAX { meta } else { *m })));
        }
        r.no_brew
            .contains(&(input.to_string(), reagent.to_string()))
            .then_some(None)
    })
}

// ---- Le paquet de recettes ----------------------------------------------------------------
//
// Relevé du protocole 2225 : un nombre de recettes avec forme, puis ces recettes ; un nombre
// de recettes sans forme (dont celles du four, du tailleur… rangées par atelier), puis ces
// recettes ; puis le reste (recettes spéciales, alambic…), gardé tel quel. Une recette :
//   nom ; [avec forme : largeur, hauteur] ; ingrédients ; objets obtenus ; identifiant
//   (16 octets) ; atelier ; priorité ; [avec forme : symétrie, un octet] ; ce qui la débloque
//   (01, contexte ; 0 : 01 puis une liste d'ingrédients, sinon 00) ; numéro réseau.

struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.d.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn varu(&mut self) -> Option<u32> {
        let (mut v, mut shift) = (0u32, 0);
        loop {
            let b = self.byte()?;
            v |= ((b & 0x7f) as u32) << shift;
            if b < 0x80 {
                return Some(v);
            }
            shift += 7;
            if shift > 28 {
                return None;
            }
        }
    }
    fn vari(&mut self) -> Option<i32> {
        let v = self.varu()?;
        Some(((v >> 1) as i32) ^ -((v & 1) as i32))
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos = self.pos.checked_add(n).filter(|e| *e <= self.d.len())?;
        Some(())
    }
    fn text(&mut self) -> Option<&[u8]> {
        let n = self.varu()? as usize;
        let start = self.pos;
        self.skip(n)?;
        Some(&self.d[start..self.pos])
    }
    fn ingredient(&mut self) -> Option<()> {
        match self.byte()? {
            0 => {}
            1 => {
                self.text()?;
                self.text()?;
            }
            _ => return None,
        }
        self.vari()?;
        self.vari()?;
        Some(())
    }
    /// Un objet obtenu ; rend son numéro d'objet.
    fn item(&mut self) -> Option<i32> {
        let id = self.vari()?;
        if id != 0 {
            self.skip(2)?;
            self.varu()?;
            self.vari()?;
            let n = self.varu()? as usize;
            self.skip(n)?;
        }
        Some(id)
    }
    /// Une recette ; rend (début, fin, premier objet obtenu, atelier).
    fn recipe(&mut self, shaped: bool) -> Option<(usize, usize, i32, String)> {
        let start = self.pos;
        self.text()?;
        if shaped {
            self.vari()?;
            self.vari()?;
        }
        for _ in 0..self.varu()?.min(64) {
            self.ingredient()?;
        }
        let mut first = 0;
        let outputs = self.varu()?;
        for k in 0..outputs.min(64) {
            let id = self.item()?;
            if k == 0 {
                first = id;
            }
        }
        self.skip(16)?;
        let tag = String::from_utf8_lossy(self.text()?).to_string();
        self.vari()?;
        if shaped {
            self.byte()?;
        }
        if self.byte()? != 1 {
            return None;
        }
        let context = self.varu()?;
        let more = self.byte()?;
        if context == 0 && more == 1 {
            for _ in 0..self.varu()?.min(64) {
                self.ingredient()?;
            }
        }
        self.varu()?;
        Some((start, self.pos, first, tag))
    }
}

fn varu(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn vari(out: &mut Vec<u8>, v: i32) {
    varu(out, ((v << 1) ^ (v >> 31)) as u32);
}

fn text(out: &mut Vec<u8>, s: &str) {
    varu(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn write_ingredient(out: &mut Vec<u8>, cell: Option<&str>) {
    match cell {
        None => out.extend_from_slice(&[0, 0xfe, 0xff, 0x03, 0]),
        Some(t) => {
            out.push(1);
            match t.strip_prefix("tag:") {
                Some(tag) => {
                    text(out, "item_tag");
                    text(out, tag);
                }
                None => {
                    text(out, "name");
                    text(out, t);
                }
            }
            vari(out, 32767);
            vari(out, 1);
        }
    }
}

/// Une recette de plugin au format du paquet ; `item` : (numéro d'objet, bloc posé).
fn write_craft(
    out: &mut Vec<u8>,
    c: &Craft,
    net_id: u32,
    item: &dyn Fn(&str) -> Option<(i16, u32)>,
) -> Option<()> {
    write_recipe(out, c, net_id, "crafting_table", item)
}

fn write_recipe(
    out: &mut Vec<u8>,
    c: &Craft,
    net_id: u32,
    station: &str,
    item: &dyn Fn(&str) -> Option<(i16, u32)>,
) -> Option<()> {
    let (id, block) = item(&c.output)?;
    for cell in c.cells.iter().flatten() {
        if !cell.starts_with("tag:") {
            item(cell)?;
        }
    }
    text(out, &c.id);
    if c.width > 0 {
        vari(out, c.width as i32);
        vari(out, c.height as i32);
    }
    varu(out, c.cells.len() as u32);
    for cell in &c.cells {
        write_ingredient(out, cell.as_deref());
    }
    varu(out, 1);
    vari(out, id as i32);
    out.extend_from_slice(&(c.count as u16).to_le_bytes());
    varu(out, c.meta as u32);
    vari(out, block as i32); // (bloc posé : entier signé)
    varu(out, 10);
    out.extend_from_slice(&[0; 10]);
    // Identifiant : tiré du nom, le même d'un envoi à l'autre
    for salt in [0u8, 1] {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (salt, &c.id).hash(&mut h);
        out.extend_from_slice(&h.finish().to_le_bytes());
    }
    text(out, station);
    vari(out, 0); // priorité
    if c.width > 0 {
        out.push(1); // symétrie
    }
    out.extend_from_slice(&[1, 2, 0]); // toujours débloquée
    varu(out, net_id);
    Some(())
}

fn write_item(out: &mut Vec<u8>, id: i16, count: u8, block: u32) {
    vari(out, id as i32);
    out.extend_from_slice(&(count as u16).to_le_bytes());
    varu(out, 0);
    vari(out, block as i32);
    varu(out, 10);
    out.extend_from_slice(&[0; 10]);
}

/// Une recette de forgeron de plugin au format du paquet.
fn write_smith(
    out: &mut Vec<u8>,
    s: &Smith,
    net_id: u32,
    item: &dyn Fn(&str) -> Option<(i16, u32)>,
) -> Option<()> {
    let (id, block) = item(&s.output)?;
    for part in [&s.template, &s.base, &s.addition] {
        if !part.starts_with("tag:") {
            item(part)?;
        }
    }
    text(out, &s.id);
    for part in [&s.template, &s.base, &s.addition] {
        write_ingredient(out, Some(part));
    }
    write_item(out, id, 1, block);
    text(out, "smithing_table");
    varu(out, net_id);
    Some(())
}

/// Le paquet de recettes du serveur officiel, avec les changements des plugins : recettes
/// d'établi retirées enlevées, recettes ajoutées à la suite. None si le paquet n'a pas la
/// forme attendue (il part alors tel quel).
pub fn rewrite_crafting(body: &[u8], item: &dyn Fn(&str) -> Option<(i16, u32)>) -> Option<Vec<u8>> {
    let guard = REG.read().ok()?;
    let reg = guard.as_ref()?;
    let removed: HashSet<i32> = reg
        .removed
        .iter()
        .filter_map(|n| item(n).map(|(id, _)| id as i32))
        .collect();
    let ids = |names: &HashSet<String>| -> HashSet<i32> {
        names
            .iter()
            .filter_map(|n| item(n).map(|(id, _)| id as i32))
            .collect()
    };
    let (no_cut, no_smith) = (ids(&reg.no_cut), ids(&reg.no_smith));
    let mut r = Reader { d: body, pos: 0 };
    let mut out = Vec::with_capacity(body.len() + reg.crafts.len() * 128);
    let mut net = FIRST_NET_ID;
    for shaped in [true, false] {
        let count = r.varu()?;
        let mut kept: Vec<(usize, usize)> = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let (start, end, first, tag) = r.recipe(shaped)?;
            let crafting = tag == "crafting_table" || tag == "deprecated";
            let gone = (crafting && removed.contains(&first))
                || (tag == "stonecutter" && no_cut.contains(&first));
            if !gone {
                kept.push((start, end));
            }
        }
        let mut added = Vec::new();
        let mut n = 0u32;
        for c in reg.crafts.iter().filter(|c| (c.width > 0) == shaped) {
            let mark = added.len();
            if write_craft(&mut added, c, net, item).is_some() {
                n += 1;
            } else {
                added.truncate(mark);
            }
            net += 1;
        }
        // (recettes de tailleur : des recettes sans forme de l'atelier « stonecutter »)
        if !shaped {
            for (rank, c) in reg.cuts.iter().enumerate() {
                let recipe = Craft {
                    id: c.id.clone(),
                    width: 0,
                    height: 0,
                    cells: vec![Some(c.input.clone())],
                    output: c.output.clone(),
                    count: c.count,
                    meta: 0,
                };
                let mark = added.len();
                if write_recipe(
                    &mut added,
                    &recipe,
                    CUT_NET_ID + rank as u32,
                    "stonecutter",
                    item,
                )
                .is_some()
                {
                    n += 1;
                } else {
                    added.truncate(mark);
                }
            }
        }
        varu(&mut out, kept.len() as u32 + n);
        for (s, e) in kept {
            out.extend_from_slice(&body[s..e]);
        }
        out.extend_from_slice(&added);
    }
    // Table de forgeron : après les recettes multiples, celles « à données » (même forme
    // que les recettes sans forme) et deux groupes vides, les transformations. Si le paquet
    // n'a pas cette forme, la suite part telle quel.
    let smithing = (|| -> Option<Vec<u8>> {
        let mut s = Reader {
            d: body,
            pos: r.pos,
        };
        let multi = s.varu()?;
        for _ in 0..multi {
            s.skip(16)?;
            s.varu()?;
        }
        for _ in 0..s.varu()? {
            s.recipe(false)?;
        }
        if s.varu()? != 0 || s.varu()? != 0 {
            return None;
        }
        let head = s.pos;
        let count = s.varu()?;
        let mut kept = Vec::new();
        for _ in 0..count {
            let start = s.pos;
            s.text()?;
            for _ in 0..3 {
                s.ingredient()?;
            }
            let first = s.item()?;
            s.text()?;
            s.varu()?;
            if !no_smith.contains(&first) {
                kept.push((start, s.pos));
            }
        }
        let mut added = Vec::new();
        let mut n = 0u32;
        for (rank, sm) in reg.smiths.iter().enumerate() {
            let mark = added.len();
            if write_smith(&mut added, sm, SMITH_NET_ID + rank as u32, item).is_some() {
                n += 1;
            } else {
                added.truncate(mark);
            }
        }
        let mut part = body[r.pos..head].to_vec();
        varu(&mut part, kept.len() as u32 + n);
        for (a, b) in kept {
            part.extend_from_slice(&body[a..b]);
        }
        part.extend_from_slice(&added);
        part.extend_from_slice(&body[s.pos..]);
        Some(part)
    })();
    match smithing {
        Some(rest) => out.extend_from_slice(&rest),
        None => out.extend_from_slice(&body[r.pos..]),
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captured_packet_is_walked_and_grows_with_plugin_recipes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data/2225/packets/crafting_data.bin");
        let Ok(body) = std::fs::read(path) else {
            return;
        };
        // Lecture seule : sans recette de plugin, le paquet ressort à l'identique
        let mut r = Reader { d: &body, pos: 0 };
        for shaped in [true, false] {
            let n = r.varu().unwrap();
            for _ in 0..n {
                r.recipe(shaped).expect("recette lisible");
            }
        }
        let tail = r.pos;
        let item = |name: &str| match name {
            "minecraft:diamond" => Some((300i16, 0u32)),
            "minecraft:dirt" => Some((3, 1234)),
            _ => Some((1, 0)),
        };
        let reg = Registry {
            crafts: vec![Craft {
                id: "test:terre".into(),
                width: 1,
                height: 1,
                cells: vec![Some("minecraft:diamond".into())],
                output: "minecraft:dirt".into(),
                count: 4,
                meta: 0,
            }],
            cuts: vec![Cut {
                id: "test:taille".into(),
                input: "minecraft:diamond".into(),
                output: "minecraft:dirt".into(),
                count: 2,
            }],
            smiths: vec![Smith {
                id: "test:forge".into(),
                template: "minecraft:diamond".into(),
                base: "minecraft:diamond".into(),
                addition: "minecraft:diamond".into(),
                output: "minecraft:dirt".into(),
            }],
            ..Default::default()
        };
        *REG.write().unwrap() = Some(reg);
        let out = rewrite_crafting(&body, &item).unwrap();
        *REG.write().unwrap() = None;
        let smith_count = |d: &[u8]| {
            let mut r = Reader { d, pos: 0 };
            for shaped in [true, false] {
                for _ in 0..r.varu().unwrap() {
                    r.recipe(shaped).unwrap();
                }
            }
            for _ in 0..r.varu().unwrap() {
                r.skip(16).unwrap();
                r.varu().unwrap();
            }
            for _ in 0..r.varu().unwrap() {
                r.recipe(false).unwrap();
            }
            assert_eq!((r.varu(), r.varu()), (Some(0), Some(0)));
            r.varu().unwrap()
        };
        assert_eq!(
            smith_count(&out),
            smith_count(&body) + 1,
            "recette de forgeron ajoutée"
        );
        let stonecutter = b"\x0bstonecutter";
        let cuts = |d: &[u8]| {
            d.windows(stonecutter.len())
                .filter(|w| w == stonecutter)
                .count()
        };
        assert_eq!(cuts(&out), cuts(&body) + 1, "recette de tailleur ajoutée");
        let mut r = Reader { d: &out, pos: 0 };
        let shaped = r.varu().unwrap();
        let mut last = None;
        for _ in 0..shaped {
            last = r.recipe(true);
        }
        assert_eq!(
            last.map(|l| l.2),
            Some(3),
            "la recette ajoutée est lue à la fin"
        );
        let shapeless = r.varu().unwrap();
        for _ in 0..shapeless {
            r.recipe(false).unwrap();
        }
        assert!(
            out.ends_with(&body[body.len() - 64..]),
            "la fin du paquet est gardée"
        );
        let _ = tail;
    }
}
