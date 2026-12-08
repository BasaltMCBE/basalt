//! Recettes de fabrication (`data/recipes.json`), pour vérifier ce que le jeu annonce.
//!
//! Le jeu calcule lui-même le résultat d'une fabrication et l'annonce au serveur. Un client
//! modifié pourrait annoncer n'importe quel objet : le serveur retrouve donc une recette qui
//! donne cet objet et qui correspond exactement au contenu de la grille, et en déduit ce que
//! chaque case doit perdre.
//!
//! Ne sont vérifiées que les recettes de l'établi et de la grille d'inventaire (avec forme ou
//! sans forme). La variante d'un objet (`auxValue`) n'est pas comparée : le serveur ne garde
//! pas de variante dans ses piles.

use std::collections::HashMap;

use crate::json::Value;

/// Ingrédient d'une case : un objet précis, ou une famille d'objets (« planks »…).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ingredient {
    Item(String),
    Tag(String),
}

impl Ingredient {
    /// Ingrédient d'une recette : un objet précis, ou une famille (« planches »).
    fn read(v: &Value) -> Option<Ingredient> {
        match v.get("type").and_then(|t| t.as_str())? {
            "name" => Some(Ingredient::Item(v.get("itemId")?.as_str()?.to_string())),
            "item_tag" => Some(Ingredient::Tag(v.get("itemTag")?.as_str()?.to_string())),
            _ => None,
        }
    }

    /// Cet objet convient-il ?
    pub(crate) fn accepts(&self, item: &str) -> bool {
        match self {
            Ingredient::Item(name) => name == item,
            Ingredient::Tag(tag) => has_tag(item, tag),
        }
    }
}

impl Cut {
    fn read(r: &Value) -> Option<Cut> {
        let input = Ingredient::read(r.get("input")?.as_arr()?.first()?)?;
        let output = r.get("output")?.as_arr()?.first()?;
        let count = output.get("count")?.as_f64()?;
        if !(1.0..=64.0).contains(&count) {
            return None;
        }
        Some(Cut {
            id: r
                .get("id")
                .and_then(|i| i.as_str())
                .unwrap_or("")
                .to_string(),
            net_id: r.get("netId").and_then(|n| n.as_f64()).unwrap_or(-1.0) as i64,
            input,
            output: output.get("id")?.as_str()?.to_string(),
            count: count as u8,
        })
    }
}

impl Smith {
    fn read(r: &Value) -> Option<Smith> {
        Some(Smith {
            template: Ingredient::read(r.get("template")?)?,
            base: Ingredient::read(r.get("base")?)?,
            addition: Ingredient::read(r.get("addition")?)?,
            result: r.get("result")?.get("id")?.as_str()?.to_string(),
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Shape {
    /// Cases ligne par ligne (`None` : case vide)
    Shaped {
        width: usize,
        height: usize,
        cells: Vec<Option<Ingredient>>,
    },
    Shapeless(Vec<Ingredient>),
}

#[derive(Debug, Clone)]
pub(crate) struct Recipe {
    pub(crate) shape: Shape,
    pub(crate) count: u16,
    /// Nom de la recette dans les données du jeu (vide pour celles des plugins)
    pub(crate) id: String,
}

/// Ce qui débloque une recette dans le livre de recettes (règle recipesUnlock), d'après les
/// données du jeu (`unlockingRequirements`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Unlock {
    /// Débloquée d'emblée (établi, four)
    Always,
    /// Quand le joueur est dans l'eau (bateaux)
    InWater,
    /// Quand le joueur a beaucoup d'objets (coffre)
    ManyItems,
    /// Quand le joueur obtient l'un de ces objets
    Items(Vec<Ingredient>),
}

impl Unlock {
    fn read(v: &Value) -> Option<Unlock> {
        match v.get("context").and_then(|c| c.as_f64())? as i64 {
            1 => Some(Unlock::Always),
            2 => Some(Unlock::InWater),
            3 => Some(Unlock::ManyItems),
            _ => {
                let items: Vec<Ingredient> = v
                    .get("items")?
                    .as_arr()?
                    .iter()
                    .filter_map(Ingredient::read)
                    .collect();
                (!items.is_empty()).then_some(Unlock::Items(items))
            }
        }
    }
}

/// Ce qu'une fabrication validée retire de la grille.
#[derive(Debug, Clone, PartialEq)]
pub struct Craft {
    /// Nombre de fabrications d'affilée (fabrication en série)
    pub times: u16,
    /// Pour chaque case utilisée (numéro de la grille du jeu, 28 à 40), objets à retirer
    pub consumed: Vec<(usize, u8)>,
    /// L'objet créé, quand le serveur le compose lui-même (un bouclier qui reçoit une
    /// bannière) ; None : l'objet ordinaire de la recette
    pub result: Option<crate::item::ItemStack>,
}

/// Recette du tailleur de pierre : un bloc en donne d'autres.
#[derive(Debug, Clone)]
struct Cut {
    /// Nom de la recette dans les données du jeu (« minecraft:stonecutter_stone_slab »)
    id: String,
    net_id: i64,
    input: Ingredient,
    output: String,
    count: u8,
}

/// Recette de la table de forgeron : modèle, objet et matière donnent un autre objet.
#[derive(Debug, Clone)]
struct Smith {
    template: Ingredient,
    base: Ingredient,
    addition: Ingredient,
    result: String,
}

#[derive(Default, Clone)]
pub struct Recipes {
    pub(crate) by_output: HashMap<String, Vec<Recipe>>,
    cuts: Vec<Cut>,
    smiths: Vec<Smith>,
    /// Alambic : (potion, variante, ingrédient) → (potion, variante)
    potion_mixes: HashMap<(String, u16, String), (String, u16)>,
    /// Alambic : (flacon, ingrédient) → flacon, la variante gardée (potion jetable, persistante)
    container_mixes: Vec<(String, String, String)>,
    /// Recettes à débloquer : (nom, ce qui la débloque)
    pub(crate) unlocks: Vec<(String, Unlock)>,
}

impl Recipes {
    /// Lit les recettes de data/ et les range par objet fabriqué.
    pub fn parse(doc: &Value) -> Recipes {
        let mut by_output: HashMap<String, Vec<Recipe>> = HashMap::new();
        let (mut cuts, mut smiths) = (Vec::new(), Vec::new());
        let mut unlocks = Vec::new();
        for r in doc.get("recipes").and_then(|v| v.as_arr()).unwrap_or(&[]) {
            let id = r
                .get("id")
                .and_then(|i| i.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(u) = r.get("unlockingRequirements").and_then(Unlock::read) {
                if !id.is_empty() {
                    unlocks.push((id.clone(), u));
                }
            }
            let block = r.get("block").and_then(|b| b.as_str()).unwrap_or("");
            if block == "stonecutter" {
                if let Some(cut) = Cut::read(r) {
                    cuts.push(cut);
                }
                continue;
            }
            if block == "smithing_table" {
                // (type 6 : transformation ; les ornements d'armure, type 7, demandent des
                // données d'objet que le serveur ne garde pas)
                if let Some(smith) = Smith::read(r) {
                    smiths.push(smith);
                }
                continue;
            }
            if block != "crafting_table" && block != "deprecated" {
                continue; // four, feu de camp… : pas dans la grille
            }
            let output = match r
                .get("output")
                .and_then(|o| o.as_arr())
                .and_then(|o| o.first())
            {
                Some(o) => o,
                None => continue,
            };
            let (name, count) = match (
                output.get("id").and_then(|v| v.as_str()),
                output.get("count").and_then(|v| v.as_f64()),
            ) {
                (Some(n), Some(c)) if (1.0..=64.0).contains(&c) => (n.to_string(), c as u16),
                _ => continue,
            };
            let shape = match (r.get("shape").and_then(|s| s.as_arr()), r.get("input")) {
                (Some(rows), Some(Value::Obj(keys))) => {
                    let rows: Vec<Vec<char>> = rows
                        .iter()
                        .filter_map(|row| row.as_str())
                        .map(|s| s.chars().collect())
                        .collect();
                    let height = rows.len();
                    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                    if height == 0 || height > 3 || width == 0 || width > 3 {
                        continue;
                    }
                    let mut cells = Vec::with_capacity(width * height);
                    let mut ok = true;
                    for row in &rows {
                        for x in 0..width {
                            match row.get(x) {
                                None | Some(' ') => cells.push(None),
                                Some(c) => match keys
                                    .iter()
                                    .find(|(k, _)| k.starts_with(*c))
                                    .and_then(|(_, v)| Ingredient::read(v))
                                {
                                    Some(i) => cells.push(Some(i)),
                                    None => ok = false,
                                },
                            }
                        }
                    }
                    if !ok {
                        continue;
                    }
                    Shape::Shaped {
                        width,
                        height,
                        cells,
                    }
                }
                (None, Some(Value::Arr(list))) => {
                    let items: Vec<Ingredient> = list.iter().filter_map(Ingredient::read).collect();
                    if items.len() != list.len() || items.is_empty() || items.len() > 9 {
                        continue;
                    }
                    Shape::Shapeless(items)
                }
                _ => continue,
            };
            by_output
                .entry(name)
                .or_default()
                .push(Recipe { shape, count, id });
        }
        let text =
            |v: &Value, key: &str| v.get(key).and_then(|x| x.as_str()).map(|x| x.to_string());
        let number = |v: &Value, key: &str| {
            v.get(key)
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0)
                .clamp(0.0, 32767.0) as u16
        };
        let mut potion_mixes = HashMap::new();
        for m in doc
            .get("potionMixes")
            .and_then(|v| v.as_arr())
            .unwrap_or(&[])
        {
            if let (Some(input), Some(reagent), Some(output)) = (
                text(m, "inputId"),
                text(m, "reagentId"),
                text(m, "outputId"),
            ) {
                potion_mixes.insert(
                    (input, number(m, "inputMeta"), reagent),
                    (output, number(m, "outputMeta")),
                );
            }
        }
        let mut container_mixes = Vec::new();
        for m in doc
            .get("containerMixes")
            .and_then(|v| v.as_arr())
            .unwrap_or(&[])
        {
            if let (Some(input), Some(reagent), Some(output)) = (
                text(m, "inputId"),
                text(m, "reagentId"),
                text(m, "outputId"),
            ) {
                container_mixes.push((input, reagent, output));
            }
        }
        Recipes {
            by_output,
            cuts,
            smiths,
            potion_mixes,
            container_mixes,
            unlocks,
        }
    }

    /// Tailleur de pierre : ce que donne `input` (nom complet) pour la recette que le jeu
    /// désigne — par son numéro, ou à défaut par l'objet qu'il annonce. Renvoie (objet, quantité).
    pub fn stonecut(
        &self,
        net_id: u32,
        input: &str,
        announced: Option<&str>,
    ) -> Option<(String, u8)> {
        self.stonecut_named(None, net_id, input, announced)
    }

    /// Idem, quand le numéro du jeu a pu être rattaché à une recette par son nom (voir
    /// `cut_net_ids`) : c'est alors elle, et elle seule, si le bloc posé lui convient.
    pub fn stonecut_named(
        &self,
        recipe: Option<&str>,
        net_id: u32,
        input: &str,
        announced: Option<&str>,
    ) -> Option<(String, u8)> {
        if let Some(name) = recipe {
            return self
                .cuts
                .iter()
                .find(|c| c.id == name && c.input.accepts(input))
                .map(|c| (c.output.clone(), c.count));
        }
        let fits = |c: &&Cut| c.input.accepts(input);
        let by_id = self
            .cuts
            .iter()
            .filter(fits)
            .find(|c| c.net_id == net_id as i64);
        let by_name = || {
            let wanted = announced?;
            let wanted = if wanted.contains(':') {
                wanted.to_string()
            } else {
                format!("minecraft:{}", wanted)
            };
            self.cuts.iter().filter(fits).find(|c| c.output == wanted)
        };
        // (le numéro d'abord ; mais si le jeu annonce autre chose que cette recette, c'est
        // l'objet annoncé qui compte : les numéros peuvent différer d'une version à l'autre)
        let cut = match (by_id, announced) {
            (Some(c), Some(a))
                if c.output.trim_start_matches("minecraft:")
                    != a.trim_start_matches("minecraft:") =>
            {
                by_name()?
            }
            (Some(c), _) => c,
            (None, _) => by_name()?,
        };
        Some((cut.output.clone(), cut.count))
    }

    /// Les numéros que le serveur officiel donne aux recettes du tailleur de pierre, lus dans
    /// son paquet de recettes (celui que Basalt renvoie tel quel aux joueurs) : numéro → nom
    /// de la recette. Le jeu ne cite que ce numéro quand on prend un résultat au tailleur.
    ///
    /// Dans le paquet (relevé du protocole 2225), une recette sans forme se termine par son
    /// atelier (« stonecutter »), sa priorité, ce qui la débloque (un octet, un contexte, une
    /// liste d'ingrédients : type, sorte, valeur, variante, quantité), puis son numéro. Son nom
    /// est au début de l'entrée : le dernier nom de recette connu avant l'atelier.
    pub fn cut_net_ids(&self, packet: &[u8]) -> HashMap<u32, String> {
        let names: std::collections::HashSet<&[u8]> = self
            .cuts
            .iter()
            .map(|c| c.id.as_bytes())
            .filter(|n| !n.is_empty())
            .collect();
        let marker = b"\x0bstonecutter";
        let mut out = HashMap::new();
        let mut from = 0;
        while let Some(found) = packet[from..]
            .windows(marker.len())
            .position(|w| w == marker)
        {
            let at = from + found;
            from = at + marker.len();
            // Le nom : en remontant, la première chaîne (longueur puis texte) qui est une recette
            let name = (at.saturating_sub(600)..at).rev().find_map(|p| {
                let len = *packet.get(p)? as usize;
                let text = packet.get(p + 1..p + 1 + len)?;
                (len > 0 && p + 1 + len <= at && names.contains(text))
                    .then(|| String::from_utf8_lossy(text).to_string())
            });
            let Some(name) = name else { continue };
            if let Some(id) = Self::trailing_net_id(packet, from) {
                out.insert(id, name);
            }
        }
        out
    }

    /// Le numéro qui termine une recette, lu à partir de la fin du nom de son atelier.
    fn trailing_net_id(packet: &[u8], mut pos: usize) -> Option<u32> {
        fn varint(d: &[u8], pos: &mut usize) -> Option<u32> {
            let (mut value, mut shift) = (0u32, 0);
            loop {
                let byte = *d.get(*pos)?;
                *pos += 1;
                value |= ((byte & 0x7f) as u32) << shift;
                if byte < 0x80 {
                    return Some(value);
                }
                shift += 7;
                if shift > 28 {
                    return None;
                }
            }
        }
        fn skip_text(d: &[u8], pos: &mut usize) -> Option<()> {
            let len = varint(d, pos)? as usize;
            *pos = pos.checked_add(len).filter(|end| *end <= d.len())?;
            Some(())
        }
        varint(packet, &mut pos)?; // priorité
        pos += 3; // ce qui débloque la recette : trois octets (relevés : 01 00 01), puis ses ingrédients
        let items = varint(packet, &mut pos)?;
        if items > 8 {
            return None;
        }
        for _ in 0..items {
            pos += 1; // type d'ingrédient
            skip_text(packet, &mut pos)?; // « name » ou « item_tag »
            skip_text(packet, &mut pos)?; // l'objet ou la famille
            varint(packet, &mut pos)?; // variante
            varint(packet, &mut pos)?; // quantité
        }
        varint(packet, &mut pos)
    }

    /// Table de forgeron : l'objet obtenu avec ce modèle, cet objet et cette matière.
    pub fn smith(&self, template: &str, base: &str, addition: &str) -> Option<String> {
        if let Some(out) = super::plugin_recipes::smith(template, base, addition) {
            return Some(out);
        }
        self.smiths
            .iter()
            .find(|s| {
                s.template.accepts(template) && s.base.accepts(base) && s.addition.accepts(addition)
            })
            .map(|s| s.result.clone())
            .filter(|out| !super::plugin_recipes::smith_removed(out))
    }

    /// Alambic : ce que devient ce flacon (nom complet, variante) avec cet ingrédient.
    pub fn brew(&self, input: &str, meta: u16, reagent: &str) -> Option<(String, u16)> {
        match super::plugin_recipes::brew(input, meta, reagent) {
            Some(answer) => answer,
            None => self.brew_own(input, meta, reagent),
        }
    }

    fn brew_own(&self, input: &str, meta: u16, reagent: &str) -> Option<(String, u16)> {
        if let Some(out) = self
            .potion_mixes
            .get(&(input.to_string(), meta, reagent.to_string()))
        {
            return Some(out.clone());
        }
        self.container_mixes
            .iter()
            .find(|(i, r, _)| i == input && r == reagent)
            .map(|(_, _, o)| (o.clone(), meta))
    }

    /// Les recettes que débloque ce que le joueur a (règle recipesUnlock) : les objets de son
    /// inventaire (noms complets), s'il est dans l'eau, s'il a beaucoup d'objets. `known` :
    /// celles qu'il a déjà (triées), laissées de côté.
    pub fn unlocked_by(
        &self,
        items: &[&str],
        in_water: bool,
        many: bool,
        known: &[String],
    ) -> Vec<String> {
        let mut out: Vec<String> = self
            .unlocks
            .iter()
            .filter(|(id, _)| known.binary_search_by(|k| k.as_str().cmp(id)).is_err())
            .filter(|(_, u)| match u {
                Unlock::Always => true,
                Unlock::InWater => in_water,
                Unlock::ManyItems => many,
                Unlock::Items(list) => list.iter().any(|i| items.iter().any(|n| i.accepts(n))),
            })
            .map(|(id, _)| id.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Nombre de recettes du tailleur de pierre, de la table de forgeron et de l'alambic.
    pub fn station_counts(&self) -> (usize, usize, usize) {
        (
            self.cuts.len(),
            self.smiths.len(),
            self.potion_mixes.len() + self.container_mixes.len(),
        )
    }

    /// Nombre de recettes.
    pub fn len(&self) -> usize {
        self.by_output.values().map(|v| v.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.by_output.is_empty()
    }

    /// Vérifie une fabrication. `grid` : les 13 cases de la grille du jeu (28 à 40) avec le nom
    /// et la quantité de leur objet. `output` et `count` : ce que le jeu annonce avoir créé.
    /// La recette que dessine une grille de 3×3 (cases 0 à 8, ligne par ligne), quelle qu'elle
    /// soit : (objet créé, quantité, cases utilisées). Pour le crafter.
    pub fn find(&self, grid: &[Option<(String, u8)>; 9]) -> Option<(String, u16, Vec<usize>)> {
        self.find_own(grid, true)
            .or_else(|| super::plugin_recipes::with(|r| r.compiled.find_own(grid, false)))
    }

    /// `find`, sur ces recettes seulement ; `vanilla` : écarter les objets retirés par un plugin.
    pub(crate) fn find_own(
        &self,
        grid: &[Option<(String, u8)>; 9],
        vanilla: bool,
    ) -> Option<(String, u16, Vec<usize>)> {
        let cells: Vec<(usize, Option<&(String, u8)>)> =
            (0..9).map(|i| (i, grid[i].as_ref())).collect();
        if cells.iter().all(|(_, c)| c.is_none()) {
            return None;
        }
        // (ordre fixe : le même résultat d'une fois sur l'autre)
        let mut outputs: Vec<&String> = self.by_output.keys().collect();
        outputs.sort();
        for output in outputs {
            if vanilla && super::plugin_recipes::removed(output) {
                continue;
            }
            for recipe in &self.by_output[output] {
                let used = match &recipe.shape {
                    Shape::Shaped {
                        width,
                        height,
                        cells: pattern,
                    } => match_shaped(3, &cells, *width, *height, pattern),
                    Shape::Shapeless(items) => match_shapeless(&cells, items),
                };
                if let Some(used) = used {
                    return Some((output.clone(), recipe.count, used));
                }
            }
        }
        None
    }

    pub fn check(
        &self,
        grid: &[Option<(String, u8)>; 13],
        output: &str,
        count: u16,
    ) -> Option<Craft> {
        self.check_allowed(grid, output, count, &|_| true)
    }

    /// `check`, parmi les recettes du jeu que `allowed` accepte (par leur nom) seulement :
    /// règle doLimitedCrafting. Celles des plugins sont toujours permises.
    pub fn check_allowed(
        &self,
        grid: &[Option<(String, u8)>; 13],
        output: &str,
        count: u16,
        allowed: &dyn Fn(&str) -> bool,
    ) -> Option<Craft> {
        let full = if output.contains(':') {
            output.to_string()
        } else {
            format!("minecraft:{}", output)
        };
        let vanilla = if super::plugin_recipes::removed(&full) {
            None
        } else {
            self.check_own(grid, output, count, allowed)
        };
        vanilla.or_else(|| {
            super::plugin_recipes::with(|r| r.compiled.check_own(grid, output, count, &|_| true))
        })
    }

    /// `check`, sur ces recettes seulement.
    pub(crate) fn check_own(
        &self,
        grid: &[Option<(String, u8)>; 13],
        output: &str,
        count: u16,
        allowed: &dyn Fn(&str) -> bool,
    ) -> Option<Craft> {
        let output = if output.contains(':') {
            output.to_string()
        } else {
            format!("minecraft:{}", output)
        };
        let recipes = self.by_output.get(&output)?;
        // Grille d'établi (cases 32 à 40) si elle porte quelque chose, sinon grille 2×2 (28 à 31)
        let big = grid[4..].iter().any(|c| c.is_some());
        let (size, cells): (usize, Vec<(usize, Option<&(String, u8)>)>) = if big {
            (3, (0..9).map(|i| (32 + i, grid[4 + i].as_ref())).collect())
        } else {
            (2, (0..4).map(|i| (28 + i, grid[i].as_ref())).collect())
        };
        if cells.iter().all(|(_, c)| c.is_none()) {
            return None;
        }
        for recipe in recipes {
            if !recipe.id.is_empty() && !allowed(&recipe.id) {
                continue;
            }
            if count == 0 || !count.is_multiple_of(recipe.count) {
                continue;
            }
            let times = count / recipe.count;
            let used = match &recipe.shape {
                Shape::Shaped {
                    width,
                    height,
                    cells: pattern,
                } => match_shaped(size, &cells, *width, *height, pattern),
                Shape::Shapeless(items) => match_shapeless(&cells, items),
            };
            let used = match used {
                Some(u) => u,
                None => continue,
            };
            // Chaque case utilisée doit pouvoir fournir un objet par fabrication
            if times > 64
                || used.iter().any(|slot| {
                    cells
                        .iter()
                        .find(|(s, _)| s == slot)
                        .and_then(|(_, c)| *c)
                        .map(|(_, n)| (*n as u16) < times)
                        .unwrap_or(true)
                })
            {
                continue;
            }
            return Some(Craft {
                times,
                consumed: used.into_iter().map(|s| (s, times as u8)).collect(),
                result: None,
            });
        }
        None
    }
}

/// Recette avec forme : n'importe quelle position dans la grille, éventuellement retournée
/// de gauche à droite ; toutes les autres cases doivent être vides. Renvoie les cases utilisées.
fn match_shaped(
    size: usize,
    cells: &[(usize, Option<&(String, u8)>)],
    width: usize,
    height: usize,
    pattern: &[Option<Ingredient>],
) -> Option<Vec<usize>> {
    if width > size || height > size {
        return None;
    }
    for oy in 0..=(size - height) {
        for ox in 0..=(size - width) {
            for mirror in [false, true] {
                let mut used = Vec::new();
                let mut ok = true;
                for gy in 0..size {
                    for gx in 0..size {
                        let (slot, item) = cells[gy * size + gx];
                        let inside = gx >= ox && gx < ox + width && gy >= oy && gy < oy + height;
                        let want = if inside {
                            let px = if mirror {
                                width - 1 - (gx - ox)
                            } else {
                                gx - ox
                            };
                            pattern[(gy - oy) * width + px].as_ref()
                        } else {
                            None
                        };
                        match (want, item) {
                            (None, None) => {}
                            (Some(ing), Some((name, _))) if ing.accepts(name) => used.push(slot),
                            _ => ok = false,
                        }
                    }
                }
                if ok {
                    return Some(used);
                }
            }
        }
    }
    None
}

/// Recette sans forme : chaque objet de la grille correspond à un ingrédient différent, et
/// tous les ingrédients sont présents.
fn match_shapeless(
    cells: &[(usize, Option<&(String, u8)>)],
    items: &[Ingredient],
) -> Option<Vec<usize>> {
    let filled: Vec<(usize, &str)> = cells
        .iter()
        .filter_map(|(s, c)| c.map(|(n, _)| (*s, n.as_str())))
        .collect();
    if filled.len() != items.len() {
        return None;
    }
    // Affectation par essais successifs (au plus 9 objets)
    fn assign(
        filled: &[(usize, &str)],
        items: &[Ingredient],
        taken: &mut [bool],
        i: usize,
    ) -> bool {
        if i == filled.len() {
            return true;
        }
        for (k, ing) in items.iter().enumerate() {
            if !taken[k] && ing.accepts(filled[i].1) {
                taken[k] = true;
                if assign(filled, items, taken, i + 1) {
                    return true;
                }
                taken[k] = false;
            }
        }
        false
    }
    let mut taken = vec![false; items.len()];
    if assign(&filled, items, &mut taken, 0) {
        Some(filled.iter().map(|(s, _)| *s).collect())
    } else {
        None
    }
}

const WOODS: [&str; 12] = [
    "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak",
    "bamboo", "crimson", "warped",
];

/// Familles d'objets employées par les recettes. Les données du jeu ne donnent pas leur
/// contenu : il est reconstitué d'après les noms des objets.
pub fn has_tag(item: &str, tag: &str) -> bool {
    let short = item.trim_start_matches("minecraft:");
    let wood = |suffix: &str| WOODS.iter().any(|w| short == format!("{}{}", w, suffix));
    let tag = tag.trim_start_matches("minecraft:");
    match tag {
        "planks" => short.ends_with("_planks"),
        "wooden_slabs" => wood("_slab"),
        "logs" | "logs_that_burn" => {
            let burns = !(short.contains("crimson") || short.contains("warped"));
            let log = short.ends_with("_log")
                || short.ends_with("_wood")
                || short.ends_with("_stem")
                || short.ends_with("_hyphae")
                || short == "bamboo_block"
                || short == "stripped_bamboo_block";
            log && (tag == "logs" || burns)
        }
        "wool" => short.ends_with("_wool"),
        "coals" => short == "coal" || short == "charcoal",
        "egg" => short == "egg" || short == "blue_egg" || short == "brown_egg",
        "metal_nuggets" => {
            short == "iron_nugget" || short == "gold_nugget" || short == "copper_nugget"
        }
        "mushrooms_for_stew" => short == "red_mushroom" || short == "brown_mushroom",
        "soul_fire_base_blocks" => short == "soul_sand" || short == "soul_soil",
        "stone_crafting_materials" | "stone_tool_materials" => {
            short == "cobblestone" || short == "blackstone" || short == "cobbled_deepslate"
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(cells: &[(usize, &str, u8)]) -> [Option<(String, u8)>; 13] {
        let mut g: [Option<(String, u8)>; 13] = Default::default();
        for (slot, name, n) in cells {
            g[slot - 28] = Some((format!("minecraft:{}", name), *n));
        }
        g
    }

    #[test]
    fn recipes_are_unlocked_by_what_the_player_has_and_limit_crafting() {
        let text = r#"{"recipes":[
          {"id":"minecraft:stick","type":0,"block":"crafting_table","shape":["A","A"],"input":{"A":{"type":"item_tag","count":1,"itemTag":"minecraft:planks"}},"output":[{"id":"minecraft:stick","count":4}],"unlockingRequirements":{"context":0,"items":[{"type":"item_tag","count":1,"itemTag":"minecraft:planks"}]}},
          {"id":"minecraft:crafting_table","type":0,"block":"crafting_table","shape":["AA","AA"],"input":{"A":{"type":"item_tag","count":1,"itemTag":"minecraft:planks"}},"output":[{"id":"minecraft:crafting_table","count":1}],"unlockingRequirements":{"context":1,"items":[]}},
          {"id":"minecraft:oak_boat","type":0,"block":"crafting_table","shape":["A A","AAA"],"input":{"A":{"type":"name","count":1,"itemId":"minecraft:oak_planks"}},"output":[{"id":"minecraft:oak_boat","count":1}],"unlockingRequirements":{"context":2,"items":[]}},
          {"id":"minecraft:chest","type":0,"block":"crafting_table","shape":["AAA","A A","AAA"],"input":{"A":{"type":"item_tag","count":1,"itemTag":"minecraft:planks"}},"output":[{"id":"minecraft:chest","count":1}],"unlockingRequirements":{"context":3,"items":[]}},
          {"id":"minecraft:smelt","type":1,"block":"furnace","input":[{"type":"name","count":1,"itemId":"minecraft:cobblestone"}],"output":[{"id":"minecraft:stone","count":1}]}
        ]}"#;
        let r = Recipes::parse(&crate::json::parse(text).unwrap());
        assert_eq!(r.unlocks.len(), 4, "le four n'a rien à débloquer");
        // Rien en poche : seul l'établi
        assert_eq!(
            r.unlocked_by(&[], false, false, &[]),
            vec!["minecraft:crafting_table"]
        );
        // Des planches, dans l'eau, beaucoup d'objets : tout ; déjà connues : laissées de côté
        assert_eq!(
            r.unlocked_by(
                &["minecraft:birch_planks"],
                true,
                true,
                &["minecraft:crafting_table".to_string()]
            ),
            vec!["minecraft:chest", "minecraft:oak_boat", "minecraft:stick"]
        );
        // doLimitedCrafting : une recette verrouillée ne se fabrique pas
        let g = grid(&[(28, "oak_planks", 1), (30, "oak_planks", 1)]);
        assert!(r.check(&g, "minecraft:stick", 4).is_some());
        assert!(r
            .check_allowed(&g, "minecraft:stick", 4, &|id| id != "minecraft:stick")
            .is_none());
        assert!(r
            .check_allowed(&g, "minecraft:stick", 4, &|_| true)
            .is_some());
    }

    fn recipes() -> Recipes {
        let text = r#"{"recipes":[
          {"type":0,"block":"crafting_table","shape":["A","A"],"input":{"A":{"type":"item_tag","count":1,"itemTag":"minecraft:planks"}},"output":[{"id":"minecraft:stick","count":4}]},
          {"type":0,"block":"crafting_table","shape":["AA ","AB "," B "],"input":{"A":{"type":"name","count":1,"itemId":"minecraft:iron_ingot"},"B":{"type":"name","count":1,"itemId":"minecraft:stick"}},"output":[{"id":"minecraft:iron_axe","count":1}]},
          {"type":1,"block":"crafting_table","input":[{"type":"name","count":1,"itemId":"minecraft:oak_log"}],"output":[{"id":"minecraft:oak_planks","count":4}]},
          {"type":1,"block":"furnace","input":[{"type":"name","count":1,"itemId":"minecraft:cobblestone"}],"output":[{"id":"minecraft:stone","count":1}]}
        ]}"#;
        Recipes::parse(&crate::json::parse(text).unwrap())
    }

    #[test]
    fn a_matching_grid_gives_what_each_slot_loses() {
        let r = recipes();
        // Bâtons dans la grille 2×2, à droite : 2 planches donnent 4 bâtons
        let g = grid(&[(29, "spruce_planks", 3), (31, "oak_planks", 5)]);
        assert_eq!(
            r.check(&g, "minecraft:stick", 4),
            Some(Craft {
                times: 1,
                consumed: vec![(29, 1), (31, 1)],
                result: None
            })
        );
        // En série : 3 fois (12 bâtons), limité par la plus petite pile
        assert_eq!(r.check(&g, "minecraft:stick", 12).unwrap().times, 3);
        assert!(
            r.check(&g, "minecraft:stick", 16).is_none(),
            "4 fois : il manque une planche"
        );
        // Hache : forme retournée acceptée, sur l'établi
        let axe = grid(&[
            (33, "iron_ingot", 1),
            (34, "iron_ingot", 1),
            (36, "stick", 1),
            (37, "iron_ingot", 1),
            (39, "stick", 1),
        ]);
        assert!(r.check(&axe, "iron_axe", 1).is_some(), "hache retournée");
        // Planches sans forme, n'importe où
        assert!(r
            .check(&grid(&[(38, "oak_log", 1)]), "oak_planks", 4)
            .is_some());
    }

    #[test]
    fn anything_else_is_refused() {
        let r = recipes();
        let g = grid(&[(29, "oak_planks", 1), (31, "oak_planks", 1)]);
        assert!(
            r.check(&g, "diamond_block", 1).is_none(),
            "objet sans rapport avec la grille"
        );
        assert!(
            r.check(&g, "stick", 5).is_none(),
            "quantité qui n'est pas un multiple de la recette"
        );
        assert!(
            r.check(&grid(&[(29, "oak_planks", 1), (31, "dirt", 1)]), "stick", 4)
                .is_none(),
            "mauvais ingrédient"
        );
        assert!(
            r.check(
                &grid(&[
                    (29, "oak_planks", 1),
                    (31, "oak_planks", 1),
                    (28, "dirt", 1)
                ]),
                "stick",
                4
            )
            .is_none(),
            "objet en trop"
        );
        assert!(r.check(&grid(&[]), "stick", 4).is_none(), "grille vide");
        assert!(
            r.check(&grid(&[(28, "cobblestone", 1)]), "stone", 1)
                .is_none(),
            "recette du four"
        );
        // Hache dans la grille 2×2 : trop petite
        assert!(r
            .check(
                &grid(&[
                    (28, "iron_ingot", 1),
                    (29, "iron_ingot", 1),
                    (30, "iron_ingot", 1),
                    (31, "stick", 1)
                ]),
                "iron_axe",
                1
            )
            .is_none());
    }

    #[test]
    fn real_recipes_load() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("recipes.json");
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(_) => return,
        };
        let r = Recipes::parse(&crate::json::parse(&text).unwrap());
        assert!(r.len() > 2500, "{} recettes", r.len());
        // Établi : 4 planches en carré, n'importe quel bois
        let g = grid(&[
            (28, "oak_planks", 1),
            (29, "birch_planks", 1),
            (30, "oak_planks", 1),
            (31, "spruce_planks", 1),
        ]);
        assert!(r.check(&g, "crafting_table", 1).is_some());
        // Torches : charbon de bois sur un bâton
        assert!(r
            .check(&grid(&[(28, "charcoal", 1), (30, "stick", 1)]), "torch", 4)
            .is_some());
        // Coffre : 8 planches autour d'une case vide
        let chest: Vec<(usize, &str, u8)> = [32, 33, 34, 35, 37, 38, 39, 40]
            .iter()
            .map(|s| (*s, "oak_planks", 1))
            .collect();
        assert!(r.check(&grid(&chest), "chest", 1).is_some());
        assert!(r.check(&grid(&chest), "diamond", 1).is_none());
        // Ateliers : tailleur de pierre, table de forgeron, alambic
        let (cuts, smiths, mixes) = r.station_counts();
        assert!(
            cuts > 300 && smiths >= 10 && mixes > 200,
            "{} {} {}",
            cuts,
            smiths,
            mixes
        );
        assert_eq!(
            r.stonecut(
                u32::MAX,
                "minecraft:cobbled_deepslate",
                Some("minecraft:chiseled_deepslate")
            ),
            Some(("minecraft:chiseled_deepslate".to_string(), 1))
        );
        assert_eq!(
            r.stonecut(2035, "minecraft:cobbled_deepslate", None)
                .map(|c| c.0),
            Some("minecraft:chiseled_deepslate".to_string())
        );
        assert!(
            r.stonecut(2035, "minecraft:dirt", Some("minecraft:chiseled_deepslate"))
                .is_none(),
            "mauvais bloc dans le tailleur"
        );
        assert!(r
            .stonecut(
                u32::MAX,
                "minecraft:cobbled_deepslate",
                Some("minecraft:diamond_block")
            )
            .is_none());
        // Les numéros du serveur officiel, lus dans son paquet de recettes : un par recette
        // du tailleur. Le 3323 relevé en jeu (pierre posée, deux objets pris) est une dalle.
        let packet = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("2225")
            .join("packets")
            .join("crafting_data.bin");
        if let Ok(packet) = std::fs::read(packet) {
            let ids = r.cut_net_ids(&packet);
            assert_eq!(ids.len(), cuts, "un numéro par recette du tailleur");
            let names: std::collections::HashSet<&String> = ids.values().collect();
            assert_eq!(names.len(), cuts, "aucune recette comptée deux fois");
            let slab = r.stonecut_named(
                ids.get(&3323).map(|n| n.as_str()),
                3323,
                "minecraft:stone",
                None,
            );
            assert_eq!(
                slab.as_ref().map(|s| s.1),
                Some(2),
                "{:?} : {:?}",
                ids.get(&3323),
                slab
            );
            assert!(r
                .stonecut_named(
                    ids.get(&3323).map(|n| n.as_str()),
                    3323,
                    "minecraft:dirt",
                    None
                )
                .is_none());
        }
        assert_eq!(
            r.smith(
                "minecraft:netherite_upgrade_smithing_template",
                "minecraft:diamond_axe",
                "minecraft:netherite_ingot"
            ),
            Some("minecraft:netherite_axe".to_string())
        );
        assert!(r
            .smith(
                "minecraft:netherite_upgrade_smithing_template",
                "minecraft:iron_axe",
                "minecraft:netherite_ingot"
            )
            .is_none());
        // Eau + verrue du Nether : potion étrange (4) ; + poudre à canon : potion jetable
        assert_eq!(
            r.brew("minecraft:potion", 0, "minecraft:nether_wart"),
            Some(("minecraft:potion".to_string(), 4))
        );
        assert_eq!(
            r.brew("minecraft:potion", 9, "minecraft:gunpowder"),
            Some(("minecraft:splash_potion".to_string(), 9))
        );
        assert!(r.brew("minecraft:potion", 0, "minecraft:dirt").is_none());
    }
}
