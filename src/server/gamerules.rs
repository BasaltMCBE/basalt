//! Les règles du jeu (`/gamerule`) : leur valeur dans ce monde, leur changement (envoyé au
//! jeu de chaque joueur par GameRulesChanged), et les mécaniques qui n'ont pas d'autre place :
//! livre de recettes (recipesUnlock, doLimitedCrafting), `/function` (functionCommandLimit),
//! point d'apparition élargi (spawnRadius).
//!
//! Les autres règles agissent là où vit leur mécanique (voir `utils::gamerules::ALL` pour la
//! liste, et `cfg.rules` pour leur valeur).

use super::*;
use crate::utils::gamerules::{self as rules, RuleValue, Store};

/// Imbrication des fonctions (`/function` qui en appelle une autre) au plus.
const FUNCTION_DEPTH: u32 = 16;

impl Server {
    /// Valeur d'une règle du jeu dans ce monde (nom vanilla, majuscules indifférentes).
    pub(super) fn rule_value(&self, name: &str) -> Option<RuleValue> {
        let r = rules::find(name)?;
        Some(match r.store {
            Store::Own(_) => self.cfg.rules.get(r.name)?,
            Store::Mechanic(key) => RuleValue::Bool(self.cfg.vanilla.get(key).unwrap_or(true)),
            Store::Special => RuleValue::Bool(match r.name {
                "keepInventory" => self.cfg.keep_inventory,
                "mobGriefing" => self.cfg.mob_griefing,
                "doFireTick" => self.cfg.fire_spreads,
                "doMobSpawning" => self.cfg.spawn_animals || self.cfg.spawn_monsters,
                "doDaylightCycle" => self.time_frozen.is_none(),
                "doWeatherCycle" => self.do_weather,
                _ => return None,
            }),
        })
    }

    /// Toutes les règles du jeu dans ce monde, telles que le jeu les reçoit.
    pub(super) fn game_rules(&self) -> Vec<(&'static str, RuleValue)> {
        rules::ALL
            .iter()
            .filter_map(|r| self.rule_value(r.name).map(|v| (r.name, v)))
            .collect()
    }

    /// Une règle vrai/faux gardée dans `cfg.rules` (nom vanilla exact).
    pub(super) fn rule_on(&self, name: &str) -> bool {
        self.cfg.rules.flag(name)
    }

    /// Une règle nombre gardée dans `cfg.rules`.
    pub(super) fn rule_number(&self, name: &str) -> i32 {
        self.cfg.rules.number(name)
    }

    /// Change une règle : nom vanilla (« keepInventory », « randomTickSpeed ») ou mécanique de
    /// la section gameplay de basalt.yml (« hunger »). Rend son nom rangé et sa valeur, ou le
    /// message d'erreur.
    pub(super) fn set_game_rule(
        &mut self,
        name: &str,
        text: &str,
    ) -> Result<(String, RuleValue), String> {
        let Some(r) = rules::find(name) else {
            let lower = name.to_ascii_lowercase();
            let Some((key, _)) = crate::utils::vanilla::Vanilla::KEYS
                .iter()
                .find(|(k, _)| *k == lower)
            else {
                return Err("§cRègle inconnue".into());
            };
            let Some(v) = RuleValue::parse_like(RuleValue::Bool(true), text) else {
                return Err("§cLa valeur est true ou false".into());
            };
            self.cfg.vanilla.set(key, v.as_bool());
            return Ok((key.to_string(), v));
        };
        let current = self.rule_value(r.name).unwrap_or(r.default);
        let Some(value) = RuleValue::parse_like(current, text) else {
            return Err(match current {
                RuleValue::Bool(_) => "§cLa valeur est true ou false".into(),
                RuleValue::Int(_) => "§cLa valeur est un nombre entier".into(),
            });
        };
        // (pas de nombre négatif ; un rayon et une vitesse raisonnables)
        let value = match (r.name, value) {
            ("randomTickSpeed", RuleValue::Int(n)) => RuleValue::Int(n.clamp(0, 4096)),
            ("spawnRadius", RuleValue::Int(n)) => RuleValue::Int(n.clamp(0, 1024)),
            (_, RuleValue::Int(n)) => RuleValue::Int(n.max(0)),
            (_, v) => v,
        };
        match r.store {
            Store::Own(_) => {
                self.cfg.rules.set(r.name, value);
            }
            Store::Mechanic(key) => {
                self.cfg.vanilla.set(key, value.as_bool());
            }
            Store::Special => {
                let on = value.as_bool();
                match r.name {
                    "keepInventory" => self.cfg.keep_inventory = on,
                    "mobGriefing" => self.cfg.mob_griefing = on,
                    "doFireTick" => self.cfg.fire_spreads = on,
                    "doMobSpawning" => {
                        self.cfg.spawn_animals = on;
                        self.cfg.spawn_monsters = on;
                    }
                    "doDaylightCycle" => {
                        self.set_daylight_cycle(on);
                        self.world.dirty = true;
                    }
                    "doWeatherCycle" => {
                        self.do_weather = on;
                        self.world.dirty = true;
                    }
                    _ => {}
                }
            }
        }
        self.game_rule_changed(r.name, value);
        Ok((r.name.to_string(), value))
    }

    /// Après le changement d'une règle : le jeu de chaque joueur la reçoit (celles de
    /// l'heure et de la météo, ceux de ce monde seulement), et ce qui en dépend suit.
    fn game_rule_changed(&mut self, name: &'static str, value: RuleValue) {
        let packet = rules::encode(&[(name, value)], false);
        if matches!(name, "doDaylightCycle" | "doWeatherCycle") {
            self.broadcast(bedrock::ID_GAME_RULES_CHANGED, &packet, None);
        } else {
            self.broadcast_all(bedrock::ID_GAME_RULES_CHANGED, &packet);
        }
        match name {
            // (le jeu n'envoie plus de coups vers les autres joueurs quand pvp est coupé)
            "pvp" => self.broadcast_all(
                bedrock::ID_UPDATE_ADVENTURE_SETTINGS,
                &bedrock::update_adventure_settings(value.as_bool()),
            ),
            // Livre de recettes : chacun reçoit de nouveau la liste de ses recettes
            "recipesUnlock" => {
                for c in self.clients.values_mut().chain(
                    self.realms
                        .values_mut()
                        .flat_map(|r| r.clients.values_mut()),
                ) {
                    c.recipes_sent = false;
                    c.recipe_key = 0;
                }
            }
            _ => {}
        }
    }

    /// Clés de configuration où une règle est enregistrée (basalt.yml, server.properties).
    /// Aucune pour l'heure et la météo, gardées avec le monde (level.dat).
    pub(super) fn rule_keys(name: &str) -> Vec<String> {
        match rules::find(name).map(|r| (r.name, r.store)) {
            Some((_, Store::Own(key) | Store::Mechanic(key))) => vec![format!("gameplay.{}", key)],
            Some(("keepInventory", _)) => vec!["gameplay.keep-inventory".into()],
            Some(("mobGriefing", _)) => vec!["gameplay.mob-griefing".into()],
            Some(("doFireTick", _)) => vec!["gameplay.fire-spreads".into()],
            Some(("doMobSpawning", _)) => vec![
                "gameplay.spawn-animals".into(),
                "gameplay.spawn-monsters".into(),
            ],
            Some(_) => Vec::new(),
            None => vec![format!("gameplay.{}", name.to_ascii_lowercase())],
        }
    }

    /// La commande `/gamerule` : la liste, une règle, ou son changement (gardé au redémarrage).
    pub(super) fn gamerule_command(&mut self, sender: Option<SocketAddr>, args: &[String]) {
        let arg = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
        if arg(0).is_empty() {
            let list: Vec<String> = self
                .game_rules()
                .into_iter()
                .map(|(k, v)| format!("{} = {}", k, v))
                .collect();
            return self.reply(sender, &format!("Règles : {}", list.join(", ")));
        }
        if args.len() < 2 {
            let current = rules::find(arg(0))
                .and_then(|r| self.rule_value(r.name).map(|v| (r.name.to_string(), v)))
                .or_else(|| {
                    let lower = arg(0).to_ascii_lowercase();
                    self.cfg
                        .vanilla
                        .get(&lower)
                        .map(|b| (lower, RuleValue::Bool(b)))
                });
            return match current {
                Some((name, v)) => self.reply(sender, &format!("{} = {}", name, v)),
                None => self.reply(
                    sender,
                    "§cRègle inconnue (/gamerule sans argument : la liste des règles)",
                ),
            };
        }
        match self.set_game_rule(arg(0), arg(1)) {
            Err(e) => self.reply(sender, &e),
            Ok((name, value)) => {
                let text = value.to_string();
                for key in Self::rule_keys(&name) {
                    if let Err(e) = self.cfg.store(&key, &text) {
                        warn!("Règle non enregistrée dans basalt.yml : {}", e);
                    }
                }
                self.reply(sender, &format!("Règle {} mise à jour : {}", name, value));
            }
        }
    }

    // --- Livre de recettes -----------------------------------------------------------------

    /// Règle doLimitedCrafting pour ce joueur : seulement ses recettes débloquées (en survie
    /// et en aventure, quand le livre de recettes en tient le compte).
    pub(super) fn limited_crafting(&self, c: &Client) -> bool {
        self.rule_on("doLimitedCrafting")
            && self.rule_on("recipesUnlock")
            && !matches!(c.mode, GameMode::Creative | GameMode::Spectator)
    }

    /// Une fois par seconde : les recettes que débloque ce que chaque joueur a (objets de son
    /// inventaire, eau, beaucoup d'objets) entrent dans son livre de recettes. À l'entrée, la
    /// liste complète ; ensuite les nouvelles, que le jeu annonce (showRecipeMessages).
    pub(super) fn recipes_tick(&mut self) {
        if !self.rule_on("recipesUnlock") {
            return;
        }
        let Some(d) = self.data.clone() else { return };
        if d.recipes.unlocks.is_empty() {
            return;
        }
        let addrs: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame && c.data.is_some())
            .map(|(a, _)| *a)
            .collect();
        for addr in addrs {
            let Some(c) = self.clients.get(&addr) else {
                continue;
            };
            let mut ids: Vec<i16> = c
                .inv
                .main
                .slots
                .iter()
                .chain(c.inv.armor.slots.iter())
                .chain(c.inv.offhand.slots.iter())
                .filter(|s| !s.is_empty())
                .map(|s| s.id)
                .collect();
            let many = c.inv.main.slots.iter().map(|s| s.count as u32).sum::<u32>() >= 10;
            ids.sort_unstable();
            ids.dedup();
            let feet = (
                c.pos.0.floor() as i32,
                (c.pos.1 - player_eye_height() + 0.1).floor() as i32,
                c.pos.2.floor() as i32,
            );
            let sent = c.recipes_sent;
            let wet = crate::world::World::in_bounds(feet.1)
                && self
                    .world
                    .get_loaded(feet.0, feet.1, feet.2)
                    .map(|s| self.is_water(s))
                    .unwrap_or(false);
            // (rien n'a changé depuis le dernier tour : rien à chercher)
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (&ids, wet, many).hash(&mut h);
                h.finish() | 1
            };
            if sent && c.recipe_key == key {
                continue;
            }
            let names: Vec<String> = ids
                .iter()
                .filter_map(|id| d.item_by_id(*id).map(|i| i.name.clone()))
                .collect();
            let items: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
            let known = c
                .data
                .as_ref()
                .map(|p| p.recipes.clone())
                .unwrap_or_default();
            let fresh = d.recipes.unlocked_by(&items, wet, many, &known);
            let Some(c) = self.clients.get_mut(&addr) else {
                continue;
            };
            c.recipe_key = key;
            c.recipes_sent = true;
            let Some(p) = c.data.as_mut() else { continue };
            if !fresh.is_empty() {
                p.recipes.extend(fresh.iter().cloned());
                p.recipes.sort();
                p.recipes.dedup();
            }
            let all = p.recipes.clone();
            if !sent {
                self.send(
                    &addr,
                    bedrock::ID_UNLOCKED_RECIPES,
                    &bedrock::unlocked_recipes(bedrock::RECIPES_INITIALLY_UNLOCKED, &all),
                );
            } else if !fresh.is_empty() {
                self.send(
                    &addr,
                    bedrock::ID_UNLOCKED_RECIPES,
                    &bedrock::unlocked_recipes(bedrock::RECIPES_NEWLY_UNLOCKED, &fresh),
                );
            }
        }
    }

    // --- Point d'apparition (spawnRadius) ---------------------------------------------------

    /// Où arrive un joueur sans lit (première visite, réapparition) : un endroit au hasard à
    /// `spawnRadius` blocs au plus du point d'apparition, sur la terre ferme, comme dans le
    /// jeu (à la surface seulement ; jamais en aventure). À défaut, le point d'apparition.
    pub(super) fn spread_spawn(&mut self, mode: GameMode) -> (f32, f32, f32) {
        let radius = self.rule_number("spawnRadius").clamp(0, 1024);
        let surface = matches!(
            self.world.generator().kind,
            crate::world::generator::Kind::Vanilla
                | crate::world::generator::Kind::Flat
                | crate::world::generator::Kind::Plugin
        );
        if radius == 0 || !surface || mode == GameMode::Adventure {
            return self.spawn_point();
        }
        let (sx, _, sz) = self.spawn;
        for _ in 0..16 {
            let x = sx + self.mob_rng.below(2 * radius as u32 + 1) as i32 - radius;
            let z = sz + self.mob_rng.below(2 * radius as u32 + 1) as i32 - radius;
            if !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            let y = self.world.highest(x, z, &|state| {
                self.blocks_movement(state) && !self.is_leaves(state)
            });
            if !crate::world::World::in_bounds(y + 2) {
                continue;
            }
            let (feet, head) = (self.world.get(x, y + 1, z), self.world.get(x, y + 2, z));
            let ground = self.world.get(x, y, z);
            let wet = |s: u32| {
                self.data
                    .as_ref()
                    .and_then(|d| d.block_name(s))
                    .map(|n| n.contains("water") || n.contains("lava"))
                    .unwrap_or(false)
            };
            if self.blocks_movement(feet)
                || self.blocks_movement(head)
                || wet(feet)
                || wet(ground)
                || ground == self.world.air
            {
                continue;
            }
            return (
                x as f32 + 0.5,
                (y + 1) as f32 + player_eye_height(),
                z as f32 + 0.5,
            );
        }
        self.spawn_point()
    }

    // --- /function --------------------------------------------------------------------------

    /// `/function <nom>` : lance les commandes de `functions/<nom>.mcfunction` (dossier du
    /// serveur), une par ligne, au nom de celui qui l'a tapée. Une fonction peut en appeler
    /// une autre ; en tout, au plus `functionCommandLimit` commandes.
    pub(super) fn function_command(&mut self, sender: Option<SocketAddr>, args: &[String]) {
        let Some(name) = args.first() else {
            return self.reply(sender, "§cUsage : /function <nom>");
        };
        let top = self.fn_budget.is_none();
        if top {
            self.fn_budget = Some((self.rule_number("functionCommandLimit").max(0) as u64, 0));
        }
        let ran = self.run_function(sender, name);
        if top {
            self.fn_budget = None;
        }
        match ran {
            Ok(n) if top => self.reply(
                sender,
                &format!("{} commande(s) de la fonction {} exécutée(s)", n, name),
            ),
            Ok(_) => {}
            Err(e) => self.reply(sender, &e),
        }
    }

    fn run_function(&mut self, sender: Option<SocketAddr>, name: &str) -> Result<u64, String> {
        // (un nom sûr : lettres, chiffres, _ - / et rien qui remonte d'un dossier)
        let clean = name.trim().trim_matches('"');
        if clean.is_empty()
            || clean.len() > 128
            || clean.split('/').any(|p| p.is_empty() || p == "..")
            || !clean
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '/' | '.'))
        {
            return Err("§cNom de fonction invalide".into());
        }
        let path = self
            .cfg
            .root
            .join("functions")
            .join(format!("{}.mcfunction", clean));
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Err(format!("§cFonction inconnue : {}", clean));
        };
        let depth = self.fn_budget.map(|b| b.1).unwrap_or(0);
        if depth >= FUNCTION_DEPTH {
            return Err("§cTrop de fonctions imbriquées".into());
        }
        let mut ran = 0;
        for line in text.lines() {
            let line = line.trim().trim_start_matches('/');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match self.fn_budget.as_mut() {
                Some((left, _)) if *left > 0 => *left -= 1,
                _ => break,
            }
            ran += 1;
            let words = crate::command::tokens(line);
            let Some(command) = words.first().map(|w| w.to_lowercase()) else {
                continue;
            };
            if let Some(b) = self.fn_budget.as_mut() {
                b.1 += 1;
            }
            // Lancée par un bloc de commande : mêmes interdits que le bloc lui-même (sinon
            // /function rendrait à un bloc les droits de la console : op, stop, ban…)
            let from_block = sender.is_none() && self.cmd_signer.is_some();
            match sender {
                Some(addr) => self.run_player_command(&addr, line),
                None if from_block && command_blocks::refused_in_blocks(&command) => {
                    self.reply(
                        None,
                        &format!(
                            "§c/{} ne peut pas être lancée par un bloc de commande",
                            crate::log::clean(&command, 32)
                        ),
                    );
                }
                None if from_block && VanillaCommands::get(&command).is_none() => {
                    // (commandes des plugins seulement : pas celles réservées à la console)
                    if self.plugins.commands().iter().any(|c| c.0 == command) {
                        let args: Vec<&str> =
                            words[1..].iter().map(|s| s.as_str()).take(32).collect();
                        let info = self.info();
                        self.plugins.set_info(&info, self.tick);
                        self.plugins.run_command_as(&command, &args, None);
                        self.apply_actions();
                    } else {
                        self.reply(
                            None,
                            &format!("§cCommande inconnue : {}", crate::log::clean(&command, 32)),
                        );
                    }
                }
                None if VanillaCommands::get(&command).is_some() => {
                    self.run_vanilla(None, &command, &words[1..])
                }
                None => self.command(line),
            }
            if let Some(b) = self.fn_budget.as_mut() {
                b.1 -= 1;
            }
        }
        Ok(ran)
    }
}
