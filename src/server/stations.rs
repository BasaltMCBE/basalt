//! Les ateliers : tailleur de pierre, table de forgeron, table d'enchantement, et la
//! bouteille remplie d'eau pour l'alambic (l'alambic lui-même est un bloc à données, voir
//! `tile/brewing.rs`).
//!
//! Dans ces écrans, le jeu demande une « fabrication » en donnant un numéro de recette. Le
//! serveur ne croit pas le résultat annoncé : il le recalcule d'après ce qui est posé dans
//! les cases de l'atelier, et vérifie ensuite que chaque case a perdu ce qu'il faut.

use super::*;
use crate::block::ContainerType;
use crate::item::enchant;

/// Ce qu'une demande d'atelier validée crée et consomme.
pub(super) struct StationCraft {
    /// L'objet créé (variante, usure et enchantements compris)
    pub result: inventory::ItemStack,
    /// Par case de l'atelier : (case, perte minimale, perte maximale)
    pub consumed: Vec<(usize, u8, u8)>,
    /// Niveaux d'expérience à retirer au joueur
    pub levels: i32,
    /// Enchantement fait : les propositions de la table sont à refaire
    pub enchanted: bool,
    /// Expérience rendue (la meule, pour les enchantements retirés)
    pub xp: i32,
    /// Table de cartographie : (carte d'origine, nouvelle carte, travail) à enregistrer
    pub map_job: Option<(i64, i64, MapJob)>,
}

/// Ce que la table de cartographie fait d'une carte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MapJob {
    /// Agrandie (échelle + 1), avec du papier
    Zoom,
    /// Verrouillée, avec une vitre
    Lock,
}

/// Les cases des ateliers dans la grille du joueur (numéros de l'écran du jeu)
pub(super) const STATION_SLOTS: [usize; 16] =
    [1, 2, 3, 9, 10, 11, 12, 13, 14, 15, 16, 17, 27, 51, 52, 53];

impl Server {
    /// La demande de fabrication d'un joueur devant un atelier : ce qu'elle crée, ou None si
    /// le joueur n'est pas devant un atelier ou si les cases ne permettent rien.
    pub(super) fn check_station(
        &self,
        addr: &SocketAddr,
        request: &bedrock::StackRequest,
    ) -> Option<StationCraft> {
        let data = self.data.as_ref()?;
        let c = self.clients.get(addr)?;
        let (kind, _) = c.station?;
        // Balise : le paiement (un lingot ou une gemme) pour des effets que sa pyramide permet
        if kind == ContainerType::Beacon {
            let (primary, secondary) = request.actions.iter().find_map(|a| match a {
                bedrock::StackAction::Beacon { primary, secondary } => Some((*primary, *secondary)),
                _ => None,
            })?;
            let (_, pos) = c.station?;
            let pay = c
                .inv
                .craft
                .slots
                .get(27)
                .copied()
                .unwrap_or(inventory::ItemStack::EMPTY);
            let short = data
                .item_by_id(pay.id)
                .map(|i| i.name.trim_start_matches("minecraft:").to_string())?;
            if pay.is_empty() || !super::beacon::PAYMENTS.contains(&short.as_str()) {
                return None;
            }
            let levels = self.beacon_levels(pos);
            if !super::beacon::allowed(primary, secondary, levels) {
                return None;
            }
            return Some(StationCraft {
                result: inventory::ItemStack::EMPTY,
                consumed: vec![(27, 1, 1)],
                levels: 0,
                enchanted: false,
                xp: 0,
                map_job: None,
            });
        }
        let (recipe, times) = request.actions.iter().find_map(|a| match a {
            bedrock::StackAction::CraftRecipe { recipe, times } => Some((*recipe, (*times).max(1))),
            _ => None,
        })?;
        let slot = |i: usize| {
            c.inv
                .craft
                .slots
                .get(i)
                .copied()
                .unwrap_or(inventory::ItemStack::EMPTY)
        };
        let name = |s: &inventory::ItemStack| data.item_by_id(s.id).map(|i| i.name.clone());
        match kind {
            ContainerType::Stonecutter => {
                let input = slot(3);
                if input.is_empty() || input.count < times {
                    return None;
                }
                // Le jeu désigne la recette par le numéro que le serveur officiel lui donne
                let named = self
                    .cut_ids
                    .get(&c.protocol)
                    .and_then(|ids| ids.get(&recipe))
                    .map(|n| n.as_str());
                let input_name = name(&input)?;
                // Recettes de plugin d'abord (leur numéro, ou l'objet annoncé), puis celles
                // du jeu que les plugins n'ont pas retirées
                use crate::data::plugin_recipes as pr;
                let (out, count) = pr::cut_by_net_id(recipe, &input_name)
                    .or_else(|| {
                        data.recipes
                            .stonecut_named(named, recipe, &input_name, request.created.as_deref())
                            .filter(|(out, _)| !pr::cut_removed(out))
                    })
                    .or_else(|| {
                        request
                            .created
                            .as_deref()
                            .and_then(|a| pr::cut_by_output(&input_name, a))
                    })?;
                let id = data.item(&out)?.id;
                let total = count as u32 * times as u32;
                if total > crate::item::max_stack_of(id) as u32 {
                    return None;
                }
                Some(StationCraft {
                    result: inventory::ItemStack::new(id, total as u8, 0),
                    consumed: vec![(3, times, times)],
                    levels: 0,
                    enchanted: false,
                    xp: 0,
                    map_job: None,
                })
            }
            ContainerType::SmithingTable => {
                let (base, addition, template) = (slot(51), slot(52), slot(53));
                if base.is_empty() || addition.is_empty() || template.is_empty() {
                    return None;
                }
                // Ornement d'armure : le motif du modèle et la matière posée, sur une pièce
                // d'armure (qui garde tout le reste ; le même ornement deux fois est refusé)
                let short = |s: &inventory::ItemStack| {
                    name(s).map(|n| n.trim_start_matches("minecraft:").to_string())
                };
                if let Some(pattern) = crate::item::trim::pattern_of(&short(&template)?) {
                    let material = crate::item::trim::material_of(&short(&addition)?)?;
                    let meta = crate::item::trim::encode(pattern, material);
                    if !crate::item::trim::trimmable(&short(&base)?)
                        || base.count != 1
                        || base.meta == meta
                    {
                        return None;
                    }
                    let result = inventory::ItemStack {
                        meta,
                        net_id: 0,
                        ..base
                    };
                    return Some(StationCraft {
                        result,
                        consumed: vec![(51, 1, 1), (52, 1, 1), (53, 1, 1)],
                        levels: 0,
                        enchanted: false,
                        xp: 0,
                        map_job: None,
                    });
                }
                let out =
                    data.recipes
                        .smith(&name(&template)?, &name(&base)?, &name(&addition)?)?;
                let id = data.item(&out)?.id;
                // L'objet amélioré garde son usure et ses enchantements
                // (… et son ornement, rangé dans la variante d'une pièce d'armure)
                let meta = if crate::item::trim::decode(base.meta).is_some() {
                    base.meta
                } else {
                    0
                };
                let result = inventory::ItemStack {
                    id,
                    count: 1,
                    net_id: 0,
                    meta,
                    damage: base.damage,
                    ench: base.ench,
                    label: base.label,
                };
                Some(StationCraft {
                    result,
                    consumed: vec![(51, 1, 1), (52, 1, 1), (53, 1, 1)],
                    levels: 0,
                    enchanted: false,
                    xp: 0,
                    map_job: None,
                })
            }
            ContainerType::EnchantingTable => {
                let input = slot(14);
                let index = c.enchant_options.iter().position(|o| o.2 == recipe)?;
                let (cost, enchants, _) = &c.enchant_options[index];
                if input.is_empty()
                    || input.count != 1
                    || !input.ench.is_empty()
                    || !input.same_kind(&c.enchant_for)
                {
                    return None;
                }
                // La proposition du haut coûte 1 niveau et 1 lapis, celle du bas 3 et 3
                let tier = index as u8 + 1;
                let creative = c.mode == GameMode::Creative;
                let level = c.data.as_ref().map(|d| d.xp_level).unwrap_or(0);
                let lapis = slot(15);
                let has_lapis = !lapis.is_empty()
                    && lapis.count >= tier
                    && name(&lapis).as_deref() == Some("minecraft:lapis_lazuli");
                if !creative && (level < *cost as i32 || !has_lapis) {
                    return None;
                }
                let mut ench = input.ench;
                for (id, level) in enchants {
                    ench = ench.with(*id, *level);
                }
                // Un livre devient un livre enchanté
                let id = if name(&input).as_deref() == Some("minecraft:book") {
                    data.item("enchanted_book")?.id
                } else {
                    input.id
                };
                let result = inventory::ItemStack {
                    id,
                    ench,
                    net_id: 0,
                    ..input
                };
                let consumed = vec![(14, 1, 1), (15, if creative { 0 } else { tier }, tier)];
                Some(StationCraft {
                    result,
                    consumed,
                    levels: if creative { 0 } else { tier as i32 },
                    enchanted: true,
                    xp: 0,
                    map_job: None,
                })
            }
            ContainerType::Loom => {
                // Métier à tisser : une bannière, une teinture, et pour certains dessins
                // l'objet « motif de bannière » (qui n'est pas consommé). Six motifs au plus.
                let index = bedrock::LOOM_RECIPE
                    .checked_sub(recipe)
                    .filter(|i| (1..=crate::item::banner::PATTERNS.len() as u32).contains(i))?
                    as u8;
                let code = crate::item::banner::PATTERNS[index as usize - 1];
                let (banner, dye, pattern) = (slot(9), slot(10), slot(11));
                let short = |s: &inventory::ItemStack| {
                    name(s).map(|n| n.trim_start_matches("minecraft:").to_string())
                };
                if banner.is_empty() || dye.is_empty() || !crate::item::banner::is_banner(banner.id)
                {
                    return None;
                }
                let color = crate::item::banner::dye_color(&short(&dye)?)?;
                match crate::item::banner::needs_item(code) {
                    Some(wanted)
                        if pattern.is_empty() || short(&pattern).as_deref() != Some(wanted) =>
                    {
                        return None
                    }
                    _ => {}
                }
                let mut layers = crate::item::banner::unpack(banner.ench.0);
                if layers.len() >= crate::item::banner::MAX_LAYERS {
                    return None;
                }
                layers.push((index, color));
                let result = inventory::ItemStack {
                    count: 1,
                    net_id: 0,
                    ench: crate::item::Ench(crate::item::banner::pack(&layers)),
                    ..banner
                };
                Some(StationCraft {
                    result,
                    consumed: vec![(9, 1, 1), (10, 1, 1)],
                    levels: 0,
                    enchanted: false,
                    xp: 0,
                    map_job: None,
                })
            }
            ContainerType::Anvil => {
                // Enclume : renommer, réparer avec la matière de l'objet, unir deux objets
                // pareils, ou poser les enchantements d'un livre.
                let rename = recipe == bedrock::ANVIL_RENAME;
                if recipe != bedrock::ANVIL_RECIPE && !rename {
                    return None;
                }
                let (input, material) = (slot(1), slot(2));
                if input.is_empty()
                    || (material.is_empty() && !rename)
                    || (!material.is_empty() && input.count != 1)
                {
                    return None;
                }
                // (une bannière ne s'unit à rien : son nombre porte ses motifs)
                if !material.is_empty()
                    && (crate::item::banner::is_banner(input.id)
                        || crate::item::banner::is_banner(material.id))
                {
                    return None;
                }
                let short = |s: &inventory::ItemStack| {
                    name(s).map(|n| n.trim_start_matches("minecraft:").to_string())
                };
                let tool = short(&input)?;
                let max = crate::item::max_durability_of(input.id) as u32;
                let mut result = inventory::ItemStack { net_id: 0, ..input };
                // (enchantements réels : ceux d'un bouclier décoré sont dans sa variante)
                let (before, added) = (
                    crate::item::banner::enchants_of(&input),
                    crate::item::banner::enchants_of(&material),
                );
                let mut ench = before;
                let mut cost = 0u32;
                let mut used = 0u8;
                if !material.is_empty() {
                    let with = short(&material)?;
                    used = 1;
                    if max > 0 && enchant::repairs(&tool, &with) {
                        // Chaque unité rend un quart de la solidité
                        if input.damage == 0 {
                            return None;
                        }
                        let per = (max / 4).max(1);
                        let units = (input.damage as u32)
                            .div_ceil(per)
                            .min(material.count as u32)
                            .max(1);
                        result.damage = (input.damage as u32).saturating_sub(units * per) as u16;
                        cost += units;
                        used = units as u8;
                    } else {
                        let book = with == "enchanted_book";
                        if (!book && material.id != input.id)
                            || material.count != 1
                            || (book && added.is_empty())
                        {
                            return None;
                        }
                        if !book && max > 0 && input.damage > 0 {
                            // Deux objets pareils : les solidités s'additionnent, avec 12 % en prime
                            let left = (max - (input.damage as u32).min(max))
                                + (max - (material.damage as u32).min(max))
                                + max * 12 / 100;
                            result.damage = max.saturating_sub(left) as u16;
                            cost += 2;
                        }
                        let mut changed = false;
                        for (id, level) in added.list() {
                            let has = ench.level(id);
                            if !enchant::fits(id, &tool)
                                || ench
                                    .list()
                                    .iter()
                                    .any(|(other, _)| enchant::conflict(id, *other))
                            {
                                cost += 1;
                                continue;
                            }
                            let top = enchant::ENCHANTS
                                .iter()
                                .find(|e| e.0 == id)
                                .map(|e| e.2)
                                .unwrap_or(1);
                            let next = if has == level {
                                (level + 1).min(top)
                            } else {
                                has.max(level)
                            };
                            if has == 0 && ench.list().len() >= crate::item::Ench::MAX {
                                continue;
                            }
                            changed |= next != has;
                            ench = ench.with(id, next);
                            let weight = enchant::anvil_weight(id);
                            cost += next as u32 * if book { (weight / 2).max(1) } else { weight };
                        }
                        if !changed && result.damage == input.damage {
                            return None;
                        }
                    }
                }
                if ench != before {
                    result = crate::item::banner::with_enchants(result, ench);
                    // (un bouclier décoré n'a pas pu tout garder : refusé plutôt que perdu)
                    if crate::item::banner::enchants_of(&result) != ench {
                        return None;
                    }
                }
                // Chaque passage alourdit le suivant : 2^n - 1 niveaux de plus pour un objet déjà
                // passé n fois (les deux objets comptent). Renommer seul ne compte pas un passage.
                let worked = !material.is_empty();
                cost += crate::item::work::penalty(crate::item::work::uses(&input))
                    + crate::item::work::penalty(crate::item::work::uses(&material));
                if worked {
                    let uses =
                        crate::item::work::uses(&input).max(crate::item::work::uses(&material)) + 1;
                    result = crate::item::work::with_uses(result, uses);
                }
                if rename {
                    // Le nom tapé (sans code de couleur) ; la description de l'objet reste.
                    // Un nom vide rend à l'objet son nom d'origine.
                    let typed: String = request
                        .texts
                        .first()
                        .map(|t| t.replace('§', ""))
                        .unwrap_or_default();
                    let lore = crate::item::label::get(input.label)
                        .map(|l| l.1)
                        .unwrap_or_default();
                    result.label = crate::item::label::intern(&typed, &lore);
                    if result.label == input.label && material.is_empty() {
                        return None;
                    }
                    cost += 1;
                }
                let creative = c.mode == GameMode::Creative;
                let level = c.data.as_ref().map(|d| d.xp_level).unwrap_or(0);
                // (renommer seul ne devient jamais « trop cher » : plafonné à 39 niveaux)
                let cost = if worked {
                    cost.max(1) as i32
                } else {
                    cost.clamp(1, 39) as i32
                };
                if !creative && (cost >= 40 || level < cost) {
                    return None;
                }
                let mut consumed = vec![(1, input.count, input.count)];
                if used > 0 {
                    consumed.push((2, used, used));
                }
                Some(StationCraft {
                    result,
                    consumed,
                    levels: if creative { 0 } else { cost },
                    enchanted: false,
                    xp: 0,
                    map_job: None,
                })
            }
            ContainerType::Grindstone => {
                // Un objet enchanté : il perd ses enchantements (pas ses malédictions). Deux
                // objets pareils : leurs usures s'additionnent, avec 5 % en prime.
                if recipe != bedrock::GRINDSTONE_RECIPE {
                    return None;
                }
                let (a, b) = (slot(16), slot(17));
                let (first, second) = if a.is_empty() { (b, a) } else { (a, b) };
                if first.is_empty()
                    || first.count != 1
                    || crate::item::banner::is_banner(first.id)
                    || crate::item::banner::is_banner(second.id)
                {
                    return None;
                }
                const CURSES: [u8; 2] = [27, 28];
                let mut ench = crate::item::Ench(0);
                let mut worth = 0u32;
                for item in [&first, &second] {
                    for (id, level) in crate::item::banner::enchants_of(item).list() {
                        if CURSES.contains(&id) {
                            ench = ench.with(id, level);
                        } else {
                            worth += enchant::table_power(id, level).0;
                        }
                    }
                }
                // (la meule efface aussi le compte des passages à l'enclume)
                let mut result = crate::item::work::with_uses(
                    crate::item::banner::with_enchants(
                        inventory::ItemStack { net_id: 0, ..first },
                        ench,
                    ),
                    0,
                );
                let mut consumed = vec![(if a.is_empty() { 17 } else { 16 }, 1, 1)];
                if !second.is_empty() {
                    let max = crate::item::max_durability_of(first.id) as u32;
                    if second.id != first.id || second.count != 1 || max == 0 {
                        return None;
                    }
                    let left = (max - (first.damage as u32).min(max))
                        + (max - (second.damage as u32).min(max))
                        + max * 5 / 100;
                    result.damage = max.saturating_sub(left) as u16;
                    consumed.push((17, 1, 1));
                } else if worth == 0 {
                    return None; // rien à retirer
                }
                // Un livre enchanté vidé redevient un livre
                if ench.is_empty() && name(&first).as_deref() == Some("minecraft:enchanted_book") {
                    result.id = data.item("book")?.id;
                }
                // (comme le jeu : entre la moitié et la totalité de ce que valaient les enchantements)
                let half = worth.div_ceil(2) as i32;
                Some(StationCraft {
                    result,
                    consumed,
                    levels: 0,
                    enchanted: false,
                    xp: half + (c.id as i32 ^ c.enchant_seed as i32).rem_euclid(half.max(1)),
                    map_job: None,
                })
            }
            ContainerType::CartographyTable => {
                // Table de cartographie : une carte, et du papier (agrandir), une carte vierge
                // (copier), une vitre (verrouiller), ou rien (renommer).
                // (le jeu passe par la recette avec texte, comme l'enclume, ou par une recette
                // de carte : tout dépend des cases)
                let rename = recipe == bedrock::ANVIL_RENAME;
                let (map, extra) = (slot(12), slot(13));
                let short = |s: &inventory::ItemStack| {
                    name(s).map(|n| n.trim_start_matches("minecraft:").to_string())
                };
                if map.is_empty() || short(&map)? != "filled_map" {
                    return None;
                }
                let old = crate::item::label::map(map.label)?;
                let info = self.maps.get(&old).copied()?;
                let fresh = self.maps.keys().max().copied().unwrap_or(0) + 1;
                let one = inventory::ItemStack {
                    count: 1,
                    net_id: 0,
                    ..map
                };
                if extra.is_empty() {
                    if !rename {
                        return None;
                    }
                    let typed: String = request
                        .texts
                        .first()
                        .map(|t| t.replace('§', ""))
                        .unwrap_or_default();
                    let lore = crate::item::label::get(map.label)
                        .map(|l| l.1)
                        .unwrap_or_default();
                    let label = crate::item::label::intern(&typed, &lore);
                    if label == map.label {
                        return None;
                    }
                    let result = inventory::ItemStack { label, ..one };
                    return Some(StationCraft {
                        result,
                        consumed: vec![(12, 1, 1)],
                        levels: 0,
                        enchanted: false,
                        xp: 0,
                        map_job: None,
                    });
                }
                let (result, job) = match short(&extra)?.as_str() {
                    "paper" if info.scale < 4 && !self.map_locked.contains_key(&old) => (
                        inventory::ItemStack {
                            label: crate::item::label::with_map(map.label, fresh),
                            ..one
                        },
                        Some((old, fresh, MapJob::Zoom)),
                    ),
                    "glass_pane" if !self.map_locked.contains_key(&old) => (
                        inventory::ItemStack {
                            label: crate::item::label::with_map(map.label, fresh),
                            ..one
                        },
                        Some((old, fresh, MapJob::Lock)),
                    ),
                    "empty_map" | "map" => (inventory::ItemStack { count: 2, ..one }, None),
                    _ => return None,
                };
                Some(StationCraft {
                    result,
                    consumed: vec![(12, 1, 1), (13, 1, 1)],
                    levels: 0,
                    enchanted: false,
                    xp: 0,
                    map_job: job,
                })
            }
            _ => None,
        }
    }

    /// Une demande d'atelier vient d'être acceptée : les niveaux partent, et la table
    /// d'enchantement prépare d'autres propositions.
    pub(super) fn station_done(&mut self, addr: &SocketAddr, craft: &StationCraft) {
        let fresh = self.mob_rng.below(u32::MAX - 1) + 1;
        let mut levels = false;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv_touched = true;
            if craft.enchanted {
                c.enchant_seed = fresh;
                c.enchant_for = inventory::ItemStack::EMPTY;
                c.enchant_options.clear();
            }
            if craft.levels > 0 {
                if let Some(d) = c.data.as_mut() {
                    d.xp_level = (d.xp_level - craft.levels).max(0);
                    levels = true;
                }
            }
        }
        if levels {
            self.sync_attributes(addr);
        }
        // Une carte agrandie ou verrouillée : une nouvelle carte, enregistrée
        if let Some((old, fresh, job)) = craft.map_job {
            if let Some(info) = self.maps.get(&old).copied() {
                let info = match job {
                    MapJob::Zoom => super::maps::MapInfo {
                        centre: super::maps::map_centre(
                            info.centre.0,
                            info.centre.1,
                            info.scale + 1,
                        ),
                        scale: info.scale + 1,
                    },
                    MapJob::Lock => info,
                };
                self.maps.insert(fresh, info);
                if job == MapJob::Lock {
                    let pixels = self.draw_map(info.centre, info.scale);
                    self.map_locked.insert(fresh, pixels);
                }
                self.maps_dirty = true;
                self.send_map(addr, fresh);
            }
        }
        // Le bruit de l'atelier, pour tous ceux qui sont près (noms des sons du jeu ; l'enclume
        // est un événement du monde, « anvil used »)
        if let Some((kind, pos)) = self.clients.get(addr).and_then(|c| c.station) {
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            let sound = match kind {
                ContainerType::Grindstone => Some("block.grindstone.use"),
                ContainerType::Loom => Some("block.loom.use"),
                ContainerType::CartographyTable => Some("block.cartography_table.use"),
                ContainerType::Stonecutter => Some("block.stonecutter.use"),
                ContainerType::SmithingTable => Some("smithing_table.use"),
                ContainerType::EnchantingTable => Some("block.enchanting_table.use"),
                _ => None,
            };
            if let Some(sound) = sound {
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound(sound, at, "", false, -1),
                );
            }
            if kind == ContainerType::Anvil {
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_EVENT,
                    &bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_ANVIL_USED, at, 0),
                );
            }
        }
        // L'enclume s'abîme : une fois sur huit environ (12 %), elle passe à l'état suivant —
        // ébréchée, puis très abîmée, puis elle casse. Pas en créatif.
        if let Some((ContainerType::Anvil, pos)) = self.clients.get(addr).and_then(|c| c.station) {
            let survival = self
                .clients
                .get(addr)
                .map(|c| c.mode != GameMode::Creative)
                .unwrap_or(false);
            if survival && self.mob_rng.below(100) < 12 {
                self.wear_anvil(pos);
            }
        }
        if craft.xp > 0 {
            if let Some((_, pos)) = self.clients.get(addr).and_then(|c| c.station) {
                self.drop_xp(
                    (pos.0 as f32 + 0.5, pos.1 as f32 + 1.0, pos.2 as f32 + 0.5),
                    craft.xp,
                );
            }
        }
    }

    /// L'enclume en `pos` s'abîme d'un cran, en gardant son sens ; au dernier cran elle casse,
    /// et l'écran de ceux qui s'en servaient se ferme.
    fn wear_anvil(&mut self, pos: (i32, i32, i32)) {
        let state = self.world.get(pos.0, pos.1, pos.2);
        let Some(d) = self.data.clone() else { return };
        let next = match d.block_name(state) {
            Some("minecraft:anvil") => Some("minecraft:chipped_anvil"),
            Some("minecraft:chipped_anvil") => Some("minecraft:damaged_anvil"),
            Some("minecraft:damaged_anvil") => None,
            _ => return,
        };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        match next {
            Some(name) => {
                let Some(fresh) = d.default_state(name) else {
                    return;
                };
                let turned = match d.prop(state, "minecraft:cardinal_direction") {
                    Some(dir) => d
                        .with_props(fresh, &[("minecraft:cardinal_direction", dir)])
                        .unwrap_or(fresh),
                    None => fresh,
                };
                self.change_block(pos, turned);
            }
            None => {
                self.change_block(pos, self.world.air);
                self.send_near(
                    centre,
                    bedrock::ID_LEVEL_EVENT,
                    &bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_ANVIL_BROKEN, centre, 0),
                );
                let users: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| c.station.map(|s| s.1) == Some(pos))
                    .map(|(a, _)| *a)
                    .collect();
                for user in users {
                    self.force_close(&user);
                }
            }
        }
    }

    /// Table d'enchantement : envoie les propositions pour l'objet posé, s'il a changé.
    /// Elles ne dépendent que du joueur, de l'objet et des bibliothèques : retirer l'objet
    /// et le reposer redonne les mêmes, tant qu'aucun enchantement n'a été fait.
    pub(super) fn refresh_enchant_options(&mut self, addr: &SocketAddr) {
        let (pos, item, known, seed, next) = match self.clients.get(addr) {
            Some(c) => match c.station {
                Some((ContainerType::EnchantingTable, pos)) => (
                    pos,
                    c.inv
                        .craft
                        .slots
                        .get(14)
                        .copied()
                        .unwrap_or(inventory::ItemStack::EMPTY),
                    c.enchant_for,
                    c.enchant_seed,
                    c.enchant_next,
                ),
                _ => return,
            },
            None => return,
        };
        if item.is_empty() == known.is_empty() && item.same_kind(&known) {
            return;
        }
        let short = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(item.id))
            .map(|i| i.name.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default();
        let seed = if seed == 0 {
            self.mob_rng.below(u32::MAX - 1) + 1
        } else {
            seed
        };
        let mut options: Vec<(u32, Vec<(u8, u8)>, u32)> = Vec::new();
        if !item.is_empty()
            && item.count == 1
            && item.ench.is_empty()
            && enchant::enchantability(&short) > 0
        {
            let shelves = self.bookshelves(pos);
            let mut state = seed
                ^ (item.id as u32).wrapping_mul(0x9E37_79B9)
                ^ shelves.wrapping_mul(0x85EB_CA6B);
            if state == 0 {
                state = 1;
            }
            let mut roll = move |n: u32| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                if n == 0 {
                    0
                } else {
                    state % n
                }
            };
            for level in enchant::table_levels(shelves, &mut roll) {
                let enchants = enchant::table_roll(&short, level, &mut roll);
                if !enchants.is_empty() {
                    // (numéros loin de ceux des recettes du jeu)
                    options.push((
                        level,
                        enchants,
                        100_000 + (next + options.len() as u32) % 1_000_000,
                    ));
                }
            }
        }
        self.send(
            addr,
            bedrock::ID_PLAYER_ENCHANT_OPTIONS,
            &bedrock::player_enchant_options(&options),
        );
        if self.cfg.debug {
            info!(
                "{} : table d'enchantement, {} proposition(s) pour {} : {:?}",
                addr,
                options.len(),
                short,
                options
            );
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.enchant_next = c.enchant_next.wrapping_add(options.len() as u32);
            c.enchant_options = options;
            c.enchant_for = item;
            c.enchant_seed = seed;
        }
    }

    /// Bibliothèques qui comptent pour une table d'enchantement : à deux blocs, au niveau de
    /// la table ou un bloc plus haut, avec de l'air entre elles et la table. 15 au plus.
    fn bookshelves(&self, pos: (i32, i32, i32)) -> u32 {
        let mut found = 0;
        for dy in 0..=1 {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    if dx.abs().max(dz.abs()) != 2 {
                        continue;
                    }
                    let shelf = self.world.get(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                    let between = self.world.get(pos.0 + dx / 2, pos.1 + dy, pos.2 + dz / 2);
                    if between == self.world.air && self.block_is(shelf, &["bookshelf"]) {
                        found += 1;
                    }
                }
            }
        }
        found.min(15)
    }

    /// Flacon vide sur de l'eau : il se remplit (une bouteille d'eau, pour l'alambic). Vrai si
    /// le clic a servi à cela.
    pub(super) fn fill_bottle(
        &mut self,
        addr: &SocketAddr,
        item: i16,
        target: (i32, i32, i32),
        face: u8,
    ) -> bool {
        use crate::world::liquid::Fluid;
        let is_bottle = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(item))
            .map(|i| i.name == "minecraft:glass_bottle")
            .unwrap_or(false);
        if !is_bottle {
            return false;
        }
        let Some(liquids) = self.liquids.as_ref() else {
            return false;
        };
        let clicked = bedrock::unplace_target(target, face);
        let water = [clicked, target].into_iter().any(|p| {
            matches!(
                liquids.fluid(self.world.get(p.0, p.1, p.2)),
                Some((Fluid::Water, _))
            )
        }) || self.world.is_wet(clicked.0, clicked.1, clicked.2);
        let Some(potion) = self.item_id("potion") else {
            return false;
        };
        if !water {
            return false;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            // (la bouteille d'eau est la potion de variante 0 ; en créatif, le flacon reste)
            if c.mode != GameMode::Creative {
                c.inv.consume_held();
            }
            c.inv.add(potion, 1);
            c.inv_touched = true;
        }
        self.send_inventory(addr);
        self.show_held(addr);
        true
    }
}
