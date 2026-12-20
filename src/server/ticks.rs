//! Le tick du jeu (`run_vanilla`) : tout ce qui avance d'un tick à l'autre (créatures, plantes,
//! feu, liquides, survie, météo…), dans l'ordre où le serveur les fait avancer.

use super::*;

impl Server {
    /// Exécute une commande du jeu pour un joueur (`sender`) ou pour la console (`None`).
    /// Les droits ont déjà été vérifiés.
    pub(super) fn run_vanilla(
        &mut self,
        sender: Option<SocketAddr>,
        command: &str,
        args: &[String],
    ) {
        let _t = timings::scope_with(|| format!("Commande /{}", command));
        const NO_TARGET: &str = "§cAucune cible ne correspond au sélecteur";
        if command == "world" {
            let words: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
            let answer = self.world_command(sender, &words);
            return self.reply(sender, &answer);
        }
        if command == "perm" {
            let answer = self.perm_command(args);
            return self.reply(sender, &answer);
        }

        let who = match sender {
            Some(a) => self.name_at(&a),
            None => self
                .cmd_signer
                .clone()
                .unwrap_or_else(|| "Serveur".to_string()),
        };
        let here = sender
            .and_then(|a| self.clients.get(&a))
            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2))
            .or(self.cmd_origin)
            .unwrap_or((0.0, 0.0, 0.0));
        // Un joueur nommé qui se trouve dans un autre monde : `/tp <joueur>` y emmène celui qui
        // tape la commande ; les autres commandes (give, kill, gamemode…) s'exécutent chez lui
        if let Some((world, pos)) = args
            .iter()
            .find_map(|a| self.locate_player(a))
            .filter(|(w, _)| *w != self.realm)
        {
            match sender {
                Some(me) if matches!(command, "tp" | "teleport") && args.len() == 1 => {
                    self.move_player(&me, &world, Some(pos));
                    return self.reply(
                        sender,
                        &format!("Téléporté auprès de {} (monde « {} »)", args[0], world),
                    );
                }
                _ => {
                    self.enter(&world);
                }
            }
        }
        let usage = |s: &mut Self| {
            let text = VanillaCommands::get(command).map(|c| c.usage).unwrap_or("");
            s.reply(sender, &format!("§cErreur de syntaxe. Usage : {}", text));
        };
        let arg = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
        match command {
            "help" => {
                let who = sender.map(|a| self.name_at(&a));
                let mut names: Vec<String> = VanillaCommands::all()
                    .iter()
                    .filter(|c| who.as_deref().map(|n| self.may_run(n, c)).unwrap_or(true))
                    .map(|c| c.usage.split(" | ").next().unwrap_or(c.usage).to_string())
                    .collect();
                names.extend(
                    self.plugins
                        .commands()
                        .into_iter()
                        .map(|c| format!("/{}", c.0)),
                );
                self.reply(
                    sender,
                    &format!("§2--- Aide : {} commandes ---", names.len()),
                );
                for line in names.chunks(4) {
                    self.reply(sender, &line.join("§7  ·  §f"));
                }
            }
            "list" => {
                // (un joueur ordinaire ne voit pas les joueurs rendus invisibles)
                let staff = sender.is_none_or(|a| self.op_at(&a));
                let p = if staff {
                    self.players()
                } else {
                    self.listed_players()
                };
                self.reply(
                    sender,
                    &format!(
                        "Il y a {}/{} joueurs en ligne :",
                        p.len(),
                        self.cfg.max_players
                    ),
                );
                self.reply(sender, &p.join(", "));
            }
            "me" => {
                let text = self.plain_for(sender, &crate::log::clean(&args.join(" "), 256));
                self.broadcast_all(
                    bedrock::ID_TEXT,
                    &bedrock::text_raw(&format!("* {} {}", who, text)),
                );
            }
            "say" => {
                let text = crate::log::clean(&args.join(" "), 256);
                info!("[{}] {}", who, text);
                self.broadcast_all(
                    bedrock::ID_TEXT,
                    &bedrock::text_raw(&format!("[{}] {}", who, text)),
                );
            }
            "tell" | "msg" | "w" => {
                // (un joueur invisible ne répond pas présent : ni par son pseudo, ni par @a)
                let mut targets = self.targets(sender, arg(0));
                targets.retain(|t| !self.unseen_by(sender, t));
                let text = self.plain_for(
                    sender,
                    &crate::log::clean(&args.get(1..).unwrap_or(&[]).join(" "), 256),
                );
                if args.len() < 2 {
                    usage(self);
                } else if targets.is_empty() {
                    self.reply(sender, NO_TARGET);
                } else {
                    for t in targets {
                        let to = self.name_at(&t);
                        self.say(&t, &format!("§7§o{} vous chuchote : {}", who, text));
                        self.reply(sender, &format!("§7§oVous chuchotez à {} : {}", to, text));
                    }
                }
            }
            "gamemode" => {
                let mode = match arg(0).to_lowercase().as_str() {
                    // « default » : le mode du serveur (server.properties)
                    "default" | "d" | "5" => {
                        GameMode::parse(&self.cfg.gamemode).unwrap_or(GameMode::Survival)
                    }
                    other => match GameMode::parse(other) {
                        Some(m) => m,
                        None => return usage(self),
                    },
                };
                let targets = if args.len() > 1 {
                    self.targets(sender, arg(1))
                } else {
                    sender.into_iter().collect()
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let label = mode.label();
                for t in targets {
                    if !self.set_gamemode(&t, mode) {
                        continue;
                    }
                    let mode = label;
                    if Some(t) == sender {
                        self.reply(
                            sender,
                            &format!("Votre mode de jeu a été mis à jour : {}", mode),
                        );
                    } else {
                        let name = self.name_at(&t);
                        self.say(
                            &t,
                            &format!("Votre mode de jeu a été mis à jour : {}", mode),
                        );
                        self.reply(
                            sender,
                            &format!("Mode de jeu de {} défini sur {}", name, mode),
                        );
                    }
                }
            }
            "give" => {
                let targets = self.targets(sender, arg(0));
                let count: u16 = match args.get(2) {
                    Some(c) => match c.parse::<u16>() {
                        Ok(n) if (1..=32767).contains(&n) => n.min(2304),
                        _ => return usage(self),
                    },
                    None => 1,
                };
                let item = arg(1).to_lowercase();
                let id = match self.item_id(&item) {
                    Some(id) if args.len() >= 2 => id,
                    _ if args.len() < 2 => return usage(self),
                    _ => {
                        return self.reply(
                            sender,
                            &format!("§cObjet inconnu : {}", crate::log::clean(&item, 64)),
                        )
                    }
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                // Variante : un numéro, ou pour une potion son nom (« poison », « strong_healing »)
                let potion = item.trim_start_matches("minecraft:").ends_with("potion");
                let meta: u16 = match args.get(3) {
                    Some(w) => match w
                        .parse::<u16>()
                        .ok()
                        .or_else(|| potion.then(|| crate::item::potion::potion_id(w)).flatten())
                    {
                        Some(m) => m,
                        None => {
                            return self.reply(
                                sender,
                                &format!("§cVariante inconnue : {}", crate::log::clean(w, 64)),
                            )
                        }
                    },
                    None => 0,
                };
                for t in targets {
                    if let Some(c) = self.clients.get_mut(&t) {
                        c.inv_touched = true;
                        c.inv.add_kind(
                            inventory::ItemStack {
                                id,
                                count: 0,
                                net_id: 0,
                                meta,
                                damage: 0,
                                ench: Default::default(),
                                label: 0,
                            },
                            count as u32,
                        );
                    }
                    self.send_inventory(&t);
                    let name = self.name_at(&t);
                    let what = if potion && meta > 0 {
                        format!(
                            "{} ({})",
                            item.trim_start_matches("minecraft:"),
                            crate::item::potion::potion_name(meta)
                        )
                    } else {
                        item.trim_start_matches("minecraft:").to_string()
                    };
                    self.reply(sender, &format!("{} a reçu {} * {}", name, what, count));
                }
            }
            "replaceitem" => {
                // /replaceitem entity <cible> <case> <numéro> [destroy|keep] <objet> [quantité] [variante]
                // Seule façon, comme dans le jeu, de mettre n'importe quel objet dans la seconde
                // main (le jeu n'y accepte que boucliers, totems, flèches… par l'inventaire).
                if arg(0) != "entity" {
                    if arg(0) == "block" {
                        return self.reply(
                            sender,
                            "§c/replaceitem block n'est pas encore pris en charge : seulement entity",
                        );
                    }
                    return usage(self);
                }
                let slot_type = arg(2).to_lowercase();
                let slot_id: usize = match arg(3).parse() {
                    Ok(n) => n,
                    Err(_) => return usage(self),
                };
                // (le mode de remplacement est facultatif : keep ne touche pas une case occupée)
                let (keep, rest) = match arg(4) {
                    "keep" => (true, 5),
                    "destroy" => (false, 5),
                    _ => (false, 4),
                };
                let item = arg(rest).to_lowercase();
                if item.is_empty() {
                    return usage(self);
                }
                let id = match self.item_id(&item) {
                    Some(id) => id,
                    None => {
                        return self.reply(
                            sender,
                            &format!("§cObjet inconnu : {}", crate::log::clean(&item, 64)),
                        )
                    }
                };
                let count: u8 = match args.get(rest + 1) {
                    Some(c) => match c.parse::<u16>() {
                        Ok(n) if (1..=64).contains(&n) => {
                            (n as u8).min(crate::item::max_stack_of(id))
                        }
                        _ => return usage(self),
                    },
                    None => 1,
                };
                let meta: u16 = match args.get(rest + 2) {
                    Some(m) => match m.parse() {
                        Ok(m) => m,
                        Err(_) => return usage(self),
                    },
                    None => 0,
                };
                // (case visée : liste, numéro de la case dans cette liste)
                let place = match slot_type.as_str() {
                    "slot.weapon.mainhand" if slot_id == 0 => Some(("main", None)),
                    "slot.weapon.offhand" if slot_id == 0 => Some(("offhand", Some(0))),
                    "slot.hotbar" if slot_id < 9 => Some(("main", Some(slot_id))),
                    "slot.inventory" if slot_id < 27 => Some(("main", Some(9 + slot_id))),
                    "slot.armor.head" if slot_id == 0 => Some(("armor", Some(0))),
                    "slot.armor.chest" if slot_id == 0 => Some(("armor", Some(1))),
                    "slot.armor.legs" if slot_id == 0 => Some(("armor", Some(2))),
                    "slot.armor.feet" if slot_id == 0 => Some(("armor", Some(3))),
                    "slot.enderchest" if slot_id < inventory::ENDER_SLOTS => {
                        Some(("ender", Some(slot_id)))
                    }
                    _ => None,
                };
                let Some((list, at)) = place else {
                    return self.reply(
                        sender,
                        &format!(
                            "§cCase inconnue : {} {}",
                            crate::log::clean(&slot_type, 32),
                            slot_id
                        ),
                    );
                };
                let targets = self.targets(sender, arg(1));
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let done = match self.clients.get_mut(&t) {
                        Some(c) => {
                            let net_id = c.inv.fresh_net_id();
                            let stack = inventory::ItemStack {
                                id,
                                count,
                                net_id,
                                meta,
                                damage: 0,
                                ench: Default::default(),
                                label: 0,
                            };
                            let at = at.unwrap_or(c.inv.selected.min(8) as usize);
                            let slots = match list {
                                "main" => &mut c.inv.main.slots,
                                "offhand" => &mut c.inv.offhand.slots,
                                "armor" => &mut c.inv.armor.slots,
                                _ => &mut c.inv.ender,
                            };
                            match slots.get_mut(at) {
                                Some(s) if keep && !s.is_empty() => false,
                                Some(s) => {
                                    *s = stack;
                                    c.inv_touched = true;
                                    true
                                }
                                None => false,
                            }
                        }
                        None => false,
                    };
                    let name = self.name_at(&t);
                    if !done {
                        self.reply(
                            sender,
                            &format!("§cCase de {} déjà occupée : rien n'a été remplacé", name),
                        );
                        continue;
                    }
                    self.send_inventory_with(&t, true);
                    self.show_held(&t);
                    self.reply(
                        sender,
                        &format!(
                            "Case {} {} de {} remplacée par {} * {}",
                            slot_type,
                            slot_id,
                            name,
                            item.trim_start_matches("minecraft:"),
                            count
                        ),
                    );
                }
            }
            "enchant" => {
                // Enchante l'objet tenu en main (niveau 0 : retire l'enchantement)
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(
                        sender,
                        if args.is_empty() {
                            "§cUsage : /enchant <joueur> <enchantement> [niveau]"
                        } else {
                            NO_TARGET
                        },
                    );
                }
                let Some((id, max)) = args
                    .get(1)
                    .and_then(|w| crate::item::enchant::enchant_of(w))
                else {
                    return self.reply(
                        sender,
                        &format!(
                            "§cEnchantement inconnu : {}",
                            crate::log::clean(args.get(1).map(|w| w.as_str()).unwrap_or(""), 64)
                        ),
                    );
                };
                let level = match args.get(2).map(|w| w.parse::<u8>()) {
                    None => 1,
                    Some(Ok(l)) if l <= max => l,
                    _ => {
                        return self.reply(
                            sender,
                            &format!(
                                "§cLe niveau va de 0 à {} pour {}",
                                max,
                                crate::item::enchant::enchant_name(id)
                            ),
                        )
                    }
                };
                let mut done = 0;
                let mut refused: Option<String> = None;
                for addr in targets {
                    let items = self.data.clone();
                    let changed = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            let slot = (c.inv.selected as usize).min(8);
                            let stack = &mut c.inv.main.slots[slot];
                            // (enchantements réels : ceux d'un bouclier décoré sont dans sa variante)
                            let whole = *stack;
                            let before = crate::item::banner::enchants_of(stack);
                            // Les règles du jeu : l'enchantement doit aller sur cet objet, et ne pas
                            // en exclure un qu'il porte déjà (les objets de plugins acceptent tout)
                            let full = items
                                .as_ref()
                                .and_then(|d| d.item_by_id(stack.id))
                                .map(|def| def.name.clone())
                                .unwrap_or_default();
                            let short = full.trim_start_matches("minecraft:");
                            let vanilla =
                                full.starts_with("minecraft:") && self.cfg.vanilla.enchant_rules;
                            let clash = before
                                .list()
                                .into_iter()
                                .map(|(other, _)| other)
                                .find(|&other| crate::item::enchant::conflict(id, other));
                            if stack.is_empty() {
                                refused = Some("§cIl ne tient rien en main".into());
                            } else if crate::item::banner::is_banner(stack.id) {
                                refused = Some("§cUne bannière ne s'enchante pas".into());
                            } else if level > 0 && vanilla && !crate::item::enchant::fits(id, short)
                            {
                                refused = Some(format!(
                                    "§c{} ne va pas sur {}",
                                    crate::item::enchant::enchant_name(id),
                                    short
                                ));
                            } else if let Some(other) = clash.filter(|_| level > 0) {
                                refused = Some(format!(
                                    "§c{} ne va pas avec {}, déjà sur l'objet",
                                    crate::item::enchant::enchant_name(id),
                                    crate::item::enchant::enchant_name(other)
                                ));
                            } else if level > 0 && before.level(id) == 0 && before.list().len() >= 5
                            {
                                refused = Some("§cCet objet porte déjà cinq enchantements".into());
                            } else {
                                *stack = crate::item::banner::with_enchants(
                                    *stack,
                                    before.with(id, level),
                                );
                                // (un bouclier décoré ne garde que solidité, raccommodage et disparition)
                                if crate::item::banner::enchants_of(stack).level(id) != level {
                                    refused = Some(format!(
                                        "§c{} ne va pas sur {}",
                                        crate::item::enchant::enchant_name(id),
                                        short
                                    ));
                                }
                            }
                            c.inv_touched |= *stack != whole;
                            *stack != whole
                        }
                        None => false,
                    };
                    if changed {
                        done += 1;
                        self.send_inventory(&addr);
                        self.show_held(&addr);
                    }
                }
                let name = crate::item::enchant::enchant_name(id);
                self.reply(sender, &if done == 0 { refused.unwrap_or_else(|| "§cRien n'a changé : l'objet porte déjà cet enchantement à ce niveau".to_string()) } else { format!("{} {} sur l'objet tenu par {} joueur(s)", name, level, done) });
            }
            "unbreakable" => {
                // L'objet tenu en main ne s'use plus (false : il s'use de nouveau)
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(
                        sender,
                        if args.is_empty() {
                            "§cUsage : /unbreakable <joueur> [true|false]"
                        } else {
                            NO_TARGET
                        },
                    );
                }
                let on = match args.get(1).map(|w| w.to_lowercase()) {
                    None => true,
                    Some(w) if w == "true" || w == "1" || w == "on" => true,
                    Some(w) if w == "false" || w == "0" || w == "off" => false,
                    Some(_) => {
                        return self.reply(sender, "§cUsage : /unbreakable <joueur> [true|false]")
                    }
                };
                let mut done = 0;
                for addr in targets {
                    let changed = match self.clients.get_mut(&addr) {
                        Some(c) => {
                            let slot = (c.inv.selected as usize).min(8);
                            let stack = &mut c.inv.main.slots[slot];
                            if stack.is_empty() {
                                false
                            } else {
                                let label = crate::item::label::with_unbreakable(stack.label, on);
                                let changed = label != stack.label;
                                stack.label = label;
                                c.inv_touched |= changed;
                                changed
                            }
                        }
                        None => false,
                    };
                    if changed {
                        done += 1;
                        self.send_inventory(&addr);
                        self.show_held(&addr);
                    }
                }
                let what = if on {
                    "incassable"
                } else {
                    "de nouveau cassable"
                };
                self.reply(
                    sender,
                    &if done == 0 {
                        "§cRien n'a changé (main vide, ou objet déjà dans cet état)".to_string()
                    } else {
                        format!("Objet tenu rendu {} pour {} joueur(s)", what, done)
                    },
                );
            }
            "effect" => {
                let targets = if args.is_empty() {
                    Vec::new()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, if args.is_empty() { "§cUsage : /effect <joueur> <effet|clear> [secondes] [niveau] [true : sans particules]" } else { NO_TARGET });
                }
                let word = args.get(1).map(|w| w.to_lowercase()).unwrap_or_default();
                if word == "clear" || word.is_empty() {
                    // « /effect joueur clear » (tous) ou « /effect joueur clear effet »
                    let only = match args.get(2) {
                        Some(w) => match effects::effect_id(w) {
                            Some(id) => Some(id),
                            None => {
                                return self.reply(
                                    sender,
                                    &format!("§cEffet inconnu : {}", crate::log::clean(w, 64)),
                                )
                            }
                        },
                        None => None,
                    };
                    for t in targets {
                        let n = self.clear_effects(&t, only);
                        let name = self.name_at(&t);
                        self.reply(sender, &format!("{} effet(s) retiré(s) à {}", n, name));
                    }
                    return;
                }
                let Some(effect) = effects::effect_id(&word) else {
                    return self.reply(sender, &format!("§cEffet inconnu : {} (speed, slowness, haste, strength, regeneration, poison, night_vision…)", crate::log::clean(&word, 64)));
                };
                let number = |i: usize, default: i64, max: i64| match args.get(i) {
                    Some(w) => w.parse::<i64>().ok().filter(|n| (0..=max).contains(n)),
                    None => Some(default),
                };
                let (Some(seconds), Some(level)) = (number(2, 30, 1_000_000), number(3, 0, 255))
                else {
                    return self.reply(
                        sender,
                        "§cLes secondes vont de 0 à 1000000 et le niveau de 0 à 255",
                    );
                };
                let hidden = args
                    .get(4)
                    .map(|w| w.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                for t in targets {
                    let name = self.name_at(&t);
                    if seconds == 0 {
                        // (zéro seconde : l'effet est retiré, comme dans le jeu)
                        self.clear_effects(&t, Some(effect));
                        self.reply(
                            sender,
                            &format!("Effet {} retiré à {}", effects::effect_name(effect), name),
                        );
                    } else {
                        self.give_effect(&t, effect, level as i32, seconds as u64 * 20, !hidden);
                        self.reply(
                            sender,
                            &format!(
                                "Effet {} (niveau {}) donné à {} pour {} s",
                                effects::effect_name(effect),
                                level + 1,
                                name,
                                seconds
                            ),
                        );
                    }
                }
            }
            "clear" => {
                let targets = if args.is_empty() {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let only = match args.get(1) {
                    Some(item) => match self.item_id(&item.to_lowercase()) {
                        Some(id) => Some(id),
                        None => {
                            return self.reply(
                                sender,
                                &format!("§cObjet inconnu : {}", crate::log::clean(item, 64)),
                            )
                        }
                    },
                    None => None,
                };
                for t in targets {
                    let mut removed = 0u32;
                    if let Some(c) = self.clients.get_mut(&t) {
                        c.inv_touched = true;
                        for slot in c
                            .inv
                            .main
                            .slots
                            .iter_mut()
                            .chain(c.inv.armor.slots.iter_mut())
                            .chain(c.inv.offhand.slots.iter_mut())
                        {
                            if slot.count > 0 && only.map(|id| id == slot.id).unwrap_or(true) {
                                removed += slot.count as u32;
                                *slot = crate::item::ItemStack::default();
                            }
                        }
                    }
                    self.send_inventory(&t);
                    let name = self.name_at(&t);
                    self.reply(
                        sender,
                        &format!(
                            "Inventaire de {} vidé : {} objet(s) retiré(s)",
                            name, removed
                        ),
                    );
                }
            }
            "setblock" | "fill" => {
                let fill = command == "fill";
                let from = match crate::command::position(args, 0, here) {
                    Some(p) => p,
                    None => return usage(self),
                };
                let to = if fill {
                    match crate::command::position(args, 3, here) {
                        Some(p) => p,
                        None => return usage(self),
                    }
                } else {
                    from
                };
                let at = if fill { 6 } else { 3 };
                let mut block = match parse_pattern(self.data.as_deref(), arg(at)) {
                    Ok(b) if b.len() == 1 => b[0],
                    Ok(_) => return usage(self),
                    Err(e) => return self.reply(sender, &format!("§c{}", e)),
                };
                // États du bloc, comme dans le jeu : ["minecraft:facing_direction"="west",…]
                if arg(at + 1).starts_with('[') {
                    let mut text = String::new();
                    for part in args.iter().skip(at + 1) {
                        text.push_str(part);
                        if part.ends_with(']') {
                            break;
                        }
                        text.push(' ');
                    }
                    match self
                        .data
                        .as_deref()
                        .ok_or_else(|| "les données du jeu ne sont pas chargées".to_string())
                        .and_then(|d| with_block_states(d, block, &text))
                    {
                        Ok(b) => block = b,
                        Err(e) => return self.reply(sender, &format!("§c{}", e)),
                    }
                }
                let cell = |p: (f32, f32, f32)| {
                    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
                };
                let (a, b) = (cell(from), cell(to));
                let (lo, hi) = (
                    (a.0.min(b.0), a.1.min(b.1), a.2.min(b.2)),
                    (a.0.max(b.0), a.1.max(b.1), a.2.max(b.2)),
                );
                if lo.1 < -64 || hi.1 > 319 {
                    return self.reply(
                        sender,
                        "§cImpossible de placer des blocs en dehors du monde",
                    );
                }
                let volume =
                    (hi.0 - lo.0 + 1) as i64 * (hi.1 - lo.1 + 1) as i64 * (hi.2 - lo.2 + 1) as i64;
                if volume > 32768 {
                    return self.reply(
                        sender,
                        &format!("§cTrop de blocs dans la zone indiquée ({} > 32768)", volume),
                    );
                }
                let mut changed: Vec<((i32, i32, i32), u32)> = Vec::new();
                let mut chunks: Vec<(i32, i32)> = Vec::new();
                for x in lo.0..=hi.0 {
                    for y in lo.1..=hi.1 {
                        for z in lo.2..=hi.2 {
                            if self.world.get(x, y, z) != block && self.world.set(x, y, z, block) {
                                changed.push(((x, y, z), block));
                                if !chunks.contains(&(x >> 4, z >> 4)) {
                                    chunks.push((x >> 4, z >> 4));
                                }
                            }
                        }
                    }
                }
                let count = changed.len();
                // Comme dans le jeu, barrières, murets, vitres et escaliers posés (et leurs
                // voisins) se relient
                let cells: Vec<(i32, i32, i32)> = changed.iter().map(|(p, _)| *p).collect();
                for (p, state) in self.settle_area(&cells) {
                    if !chunks.contains(&(p.0 >> 4, p.2 >> 4)) {
                        chunks.push((p.0 >> 4, p.2 >> 4));
                    }
                    changed.push((p, state));
                }
                let outcome = Outcome {
                    changed: count,
                    blocks: if changed.len() <= EDIT_BY_SUB_CHUNK {
                        changed
                    } else {
                        Vec::new()
                    },
                    chunks,
                };
                if count > 0 {
                    self.refresh_after_edit(&outcome);
                }
                match (fill, count) {
                    (_, 0) if !fill => self.reply(sender, "§cLe bloc n'a pas pu être placé"),
                    (false, _) => self.reply(sender, "Bloc placé"),
                    (true, n) => self.reply(sender, &format!("{} blocs remplis", n)),
                }
            }
            "gamerule" => self.gamerule_command(sender, args),
            "camera" => self.camera_command(sender, args),
            "function" => self.function_command(sender, args),
            "difficulty" => {
                // Sans argument : la difficulté actuelle
                if arg(0).is_empty() {
                    let d = self.cfg.difficulty;
                    return self.reply(
                        sender,
                        &format!("Difficulté : {} ({})", d.label(), d.name()),
                    );
                }
                let Some(d) = Difficulty::parse(arg(0)) else {
                    return self.reply(
                        sender,
                        "§cDifficulté inconnue : peaceful, easy, normal ou hard (ou 0 à 3)",
                    );
                };
                self.set_difficulty(d);
                self.reply(
                    sender,
                    &format!("Difficulté réglée sur {} ({})", d.label(), d.name()),
                );
            }
            "weather" => {
                if arg(0) == "query" {
                    let left = self.weather.until.saturating_sub(self.tick) / 20;
                    return self.reply(
                        sender,
                        &format!(
                            "Météo : {} (encore {} s{})",
                            self.weather.sky.name(),
                            left,
                            if self.cfg.weather_cycle {
                                ""
                            } else {
                                ", cycle naturel arrêté"
                            }
                        ),
                    );
                }
                let Some(sky) = weather::Sky::parse(arg(0)) else {
                    return usage(self);
                };
                // (durée en secondes, comme dans le jeu ; sans durée, une durée naturelle)
                let span = match args.get(1).map(|w| w.parse::<u64>()) {
                    None => None,
                    Some(Ok(seconds)) if (1..=1_000_000).contains(&seconds) => Some(seconds * 20),
                    _ => {
                        return self
                            .reply(sender, "§cLa durée se donne en secondes, de 1 à 1 000 000")
                    }
                };
                self.set_weather(sky, span);
                self.reply(sender, &format!("Météo : {}", sky.name()));
            }
            "time" => {
                let now = self.world_time();
                let wanted = match (arg(0), args.get(1)) {
                    ("query", _) => {
                        return self.reply(
                            sender,
                            &format!("L'heure du jour est {}", now.rem_euclid(24000)),
                        )
                    }
                    ("set", Some(w)) => crate::command::time_of(w),
                    ("add", Some(w)) => w
                        .parse::<i64>()
                        .ok()
                        .filter(|n| (0..=i32::MAX as i64).contains(n))
                        .map(|n| now + n),
                    _ => None,
                };
                match wanted {
                    Some(time) => {
                        self.set_world_time(time);
                        self.broadcast(bedrock::ID_SET_TIME, &bedrock::set_time(time as i32), None);
                        self.reply(sender, &format!("Heure définie sur {}", time));
                    }
                    None => usage(self),
                }
            }
            "tp" | "teleport" => {
                // Formes : <position> | <joueur> | <victime> <position> | <victime> <joueur>
                // (vers un joueur : le message le nomme, plutôt que sa position)
                let mut toward: Option<String> = None;
                let (victims, destination) =
                    if let Some(p) = crate::command::position(args, 0, here) {
                        (sender.into_iter().collect::<Vec<_>>(), Some(p))
                    } else if args.len() == 1 {
                        let target = self.targets(sender, arg(0)).first().copied();
                        toward = target.map(|a| self.name_at(&a));
                        let to = target
                            .and_then(|a| self.clients.get(&a))
                            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2));
                        (sender.into_iter().collect(), to)
                    } else if args.len() >= 4 {
                        (
                            self.targets(sender, arg(0)),
                            crate::command::position(args, 1, here),
                        )
                    } else if args.len() == 2 {
                        // Un joueur (ou plusieurs : @a) auprès d'un autre
                        let target = self.targets(sender, arg(1)).first().copied();
                        toward = target.map(|a| self.name_at(&a));
                        let to = target
                            .and_then(|a| self.clients.get(&a))
                            .map(|c| (c.pos.0, c.pos.1 - 1.62, c.pos.2));
                        (self.targets(sender, arg(0)), to)
                    } else {
                        return usage(self);
                    };
                let destination = match destination {
                    Some(d) => d,
                    None => return self.reply(sender, NO_TARGET),
                };
                if victims.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for v in victims {
                    let name = self.name_at(&v);
                    self.teleport(&v, (destination.0, destination.1 + 1.62, destination.2));
                    let text = match &toward {
                        Some(to) => format!("{} téléporté vers {}", name, to),
                        None => format!(
                            "{} téléporté en {:.2}, {:.2}, {:.2}",
                            name, destination.0, destination.1, destination.2
                        ),
                    };
                    self.reply(sender, &text);
                }
            }
            "summon" => {
                // /summon <animal> [x y z] [minecraft:entity_born] : un animal (un petit avec l'événement)
                if args.is_empty() {
                    return usage(self);
                }
                let pos = if args.len() >= 4 {
                    crate::command::position(args, 1, here)
                } else {
                    Some(here)
                };
                let Some(pos) = pos else { return usage(self) };
                let baby = args
                    .iter()
                    .skip(1)
                    .any(|a| a == "minecraft:entity_born" || a == "entity_born");
                let tamed = args
                    .iter()
                    .skip(1)
                    .any(|a| a == "minecraft:on_tame" || a == "on_tame");
                // (la foudre n'est pas une créature : elle tombe, et c'est tout)
                if arg(0).trim_start_matches("minecraft:") == "lightning_bolt" {
                    self.strike((
                        pos.0.floor() as i32,
                        pos.1.floor() as i32,
                        pos.2.floor() as i32,
                    ));
                    return self.reply(sender, "Objet invoqué : lightning_bolt");
                }
                match self.summon_mob(arg(0), pos, baby, tamed) {
                    Ok(()) => self.reply(
                        sender,
                        &format!(
                            "Objet invoqué : {}",
                            arg(0).trim_start_matches("minecraft:")
                        ),
                    ),
                    Err(e) => self.reply(sender, &format!("§c{}", e)),
                }
            }
            "locate" => {
                use crate::world::structures::{self as st, Target};
                use std::sync::atomic::Ordering;
                let (mode, name) = (arg(0).to_ascii_lowercase(), arg(1).to_string());
                if name.is_empty() || (mode != "structure" && mode != "biome") {
                    return usage(self);
                }
                // L'End : ses cités
                if let Some(end) = self.world.generator().end() {
                    if mode != "structure" || name.trim_start_matches("minecraft:") != "end_city" {
                        return self.reply(sender, "§cDans l'End, seule la recherche des cités est possible : /locate structure end_city");
                    }
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match end.locate_city(x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            format!("La cité de l'End la plus proche se trouve en {}, {}, {} (à {} blocs)", px, py, pz, d)
                        }
                        None => "§cAucune cité de l'End dans un rayon de 12 000 blocs".to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                // Le Nether : ses forteresses et ses bastions
                let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                let nether_kind = match short.as_str() {
                    "fortress" | "nether_fortress" => Some(true),
                    "bastion_remnant" | "bastion" => Some(false),
                    _ => None,
                };
                if let Some(nether) = self.world.generator().nether().filter(|_| {
                    mode == "structure"
                        && matches!(short.as_str(), "ruined_portal" | "ruined_portal_nether")
                }) {
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match nether.locate_portal(x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            format!("Le portail en ruine le plus proche se trouve en {}, {}, {} (à {} blocs)", px, py, pz, d)
                        }
                        None => "§cAucun portail en ruine à proximité".to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                if let Some(nether) = self.world.generator().nether() {
                    let Some(fortress) = nether_kind.filter(|_| mode == "structure") else {
                        return self.reply(sender, "§cAu Nether, seuls les forteresses, les bastions et les portails en ruine se cherchent : /locate structure fortress | bastion_remnant | ruined_portal");
                    };
                    let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                    let answer = match nether.locate(fortress, x, z) {
                        Some((px, py, pz)) => {
                            let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2))
                                .sqrt()
                                .round();
                            let what = if fortress {
                                "La forteresse la plus proche se trouve"
                            } else {
                                "Le vestige de bastion le plus proche se trouve"
                            };
                            format!("{} en {}, {}, {} (à {} blocs)", what, px, py, pz, d)
                        }
                        None => "§cAucune structure de ce type dans un rayon de 10 000 blocs"
                            .to_string(),
                    };
                    return self.reply(sender, &answer);
                }
                if nether_kind.is_some() && mode == "structure" {
                    return self.reply(
                        sender,
                        "§cLes forteresses et les bastions se cherchent depuis le Nether",
                    );
                }
                if self.world.generator().vanilla().is_none() {
                    return self.reply(
                        sender,
                        "§cCe monde n'a ni structures ni biomes du jeu (terrain plat ou de plugin)",
                    );
                }
                enum Wanted {
                    Structure(Target),
                    Biome(crate::world::vanilla::B),
                }
                let wanted = if mode == "structure" {
                    match Target::parse(&name) {
                        Some(t) => Wanted::Structure(t),
                        None if name.trim_start_matches("minecraft:") == "end_city" => {
                            return self
                                .reply(sender, "§cLes cités de l'End se cherchent depuis l'End");
                        }
                        None if st::NOT_GENERATED
                            .contains(&name.trim_start_matches("minecraft:")) =>
                        {
                            return self.reply(
                                sender,
                                &format!(
                                    "§cBasalt ne génère pas encore cette structure : {}",
                                    name
                                ),
                            );
                        }
                        None => {
                            return self.reply(sender, &format!("§cStructure inconnue : {}", name))
                        }
                    }
                } else {
                    let short = name.trim_start_matches("minecraft:").to_ascii_lowercase();
                    match crate::world::vanilla::B::ALL
                        .iter()
                        .find(|b| b.name() == short)
                    {
                        Some(b) => Wanted::Biome(*b),
                        None => return self.reply(sender, &format!("§cBiome inconnu : {}", name)),
                    }
                };
                // La recherche peut parcourir des milliers de positions : sur un fil à part,
                // le résultat arrive quelques instants plus tard
                if self.locate_busy.load(Ordering::Relaxed) >= 4 {
                    return self.reply(
                        sender,
                        "§cTrop de recherches en cours, réessayez dans un instant",
                    );
                }
                self.locate_busy.fetch_add(1, Ordering::Relaxed);
                let (view, tx, busy) = (
                    self.world.view(),
                    self.locate_tx.clone(),
                    self.locate_busy.clone(),
                );
                let (x, z) = (here.0.floor() as i32, here.2.floor() as i32);
                let spawned = std::thread::Builder::new().name("locate".into()).spawn(move || {
                    crate::utils::lower_thread_priority();
                    let message = match (view.vanilla(), wanted) {
                        (Some(v), Wanted::Structure(t)) => match st::locate(v, t, x, z) {
                            Some((px, py, pz)) => {
                                let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2)).sqrt().round();
                                format!("{} {} en {}, {}, {} (à {} blocs)", t.label(), t.verb(), px, py, pz, d)
                            }
                            None => "§cAucune structure de ce type dans un rayon de 10 000 blocs".to_string(),
                        },
                        (Some(v), Wanted::Biome(b)) => match st::locate_biome(v, b, x, z) {
                            Some((px, py, pz)) => {
                                let d = (((px - x) as f64).powi(2) + ((pz - z) as f64).powi(2)).sqrt().round();
                                format!("Le biome {} le plus proche se trouve en {}, {}, {} (à {} blocs)", b.name(), px, py, pz, d)
                            }
                            None => format!("§cAucun biome {} dans un rayon de 6 400 blocs", b.name()),
                        },
                        (None, _) => "§cRecherche impossible sur ce monde".to_string(),
                    };
                    let _ = tx.send((sender, message));
                    busy.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_err() {
                    self.locate_busy.fetch_sub(1, Ordering::Relaxed);
                    self.reply(sender, "§cRecherche impossible pour le moment");
                }
            }
            "kill" => {
                let targets = if args.is_empty() {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(0))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    self.hurt(&t, 0.0, Cause::Command);
                    if Some(t) != sender {
                        self.reply(sender, &format!("{} a été tué", name));
                    }
                }
            }
            "itemname" | "lore" => {
                // Nom ou description de l'objet tenu : « /itemname §bLame » ; « /lore ligne 1|ligne 2 »
                // (codes de couleur permis ; sans texte, le nom ou la description est retiré)
                let Some(addr) = sender else {
                    return self.reply(sender, "§cCette commande se tape en jeu, l'objet en main.");
                };
                let text = args.join(" ");
                let done = match self.clients.get_mut(&addr) {
                    Some(c) if !c.inv.held().is_empty() => {
                        let held = c.inv.held();
                        let (old_name, old_lore) =
                            crate::item::label::get(held.label).unwrap_or_default();
                        let label = if command == "itemname" {
                            crate::item::label::intern(&text, &old_lore)
                        } else {
                            let lines: Vec<String> = text
                                .split('|')
                                .map(|l| l.trim().to_string())
                                .filter(|l| !l.is_empty())
                                .collect();
                            crate::item::label::intern(&old_name, &lines)
                        };
                        let slot = (c.inv.selected as usize).min(8);
                        c.inv.main.slots[slot] = inventory::ItemStack { label, ..held };
                        c.inv_touched = true;
                        true
                    }
                    _ => false,
                };
                if !done {
                    return self.reply(sender, "§cPrenez d'abord un objet en main.");
                }
                self.send_inventory(&addr);
                self.reply(
                    sender,
                    if command == "itemname" {
                        "Nom de l'objet changé."
                    } else {
                        "Description de l'objet changée."
                    },
                );
            }
            "xp" => {
                // « /xp 30 » : des points ; « /xp 5L » : des niveaux (« -3L » en retire)
                let word = arg(0).to_ascii_lowercase();
                let levels = word.ends_with('l');
                let amount: Option<i32> = word
                    .trim_end_matches('l')
                    .parse()
                    .ok()
                    .filter(|n: &i32| n.abs() <= 1_000_000);
                let Some(amount) = amount.filter(|n| levels || *n >= 0) else {
                    return self.reply(sender, "§cUsage : /xp <points> [joueur] ou /xp <niveaux>L [joueur] (-3L retire trois niveaux)");
                };
                let targets = if args.len() < 2 {
                    sender.into_iter().collect()
                } else {
                    self.targets(sender, arg(1))
                };
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    self.command_xp(&t, amount, levels);
                    // (le tintement de l'expérience reçue)
                    if amount > 0 {
                        let at = self
                            .clients
                            .get(&t)
                            .map(|c| c.pos)
                            .unwrap_or((0.0, 0.0, 0.0));
                        self.send(
                            &t,
                            bedrock::ID_LEVEL_EVENT,
                            &bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_ORB, at, 0),
                        );
                        if levels {
                            self.send(
                                &t,
                                bedrock::ID_LEVEL_SOUND_EVENT,
                                &bedrock::level_sound_with(
                                    bedrock::SOUND_LEVELUP,
                                    at,
                                    0x1000_0000,
                                    "",
                                    false,
                                    -1,
                                ),
                            );
                        }
                    }
                    if levels {
                        self.reply(
                            sender,
                            &format!("{} niveau(x) d'expérience donné(s) à {}", amount, name),
                        );
                    } else {
                        self.reply(
                            sender,
                            &format!("{} point(s) d'expérience donné(s) à {}", amount, name),
                        );
                    }
                }
            }
            "kick" => {
                let targets = self.targets(sender, arg(0));
                if args.is_empty() {
                    return usage(self);
                }
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                let reason = crate::log::clean(&args[1..].join(" "), 128);
                for t in targets {
                    let name = self.name_at(&t);
                    let message = if reason.is_empty() {
                        "Vous avez été expulsé du jeu".to_string()
                    } else {
                        format!("Vous avez été expulsé du jeu : {}", reason)
                    };
                    self.kick(&t, &message);
                    info!("{} expulsé par {}", name, who);
                    self.reply(sender, &format!("{} a été expulsé du jeu", name));
                }
            }
            "transfer" => {
                // /transfer <joueur> <adresse> [port]
                if args.len() < 2 {
                    return usage(self);
                }
                let port = args
                    .get(2)
                    .and_then(|p| p.parse::<i64>().ok())
                    .unwrap_or(19132);
                let targets = self.targets(sender, arg(0));
                if targets.is_empty() {
                    return self.reply(sender, NO_TARGET);
                }
                for t in targets {
                    let name = self.name_at(&t);
                    match self.transfer_player(&t, arg(1), port) {
                        Ok(()) => {
                            self.reply(sender, &format!("{} envoyé vers {}:{}", name, arg(1), port))
                        }
                        Err(e) => self.reply(sender, &format!("§c{}", e)),
                    }
                }
            }
            "setworldspawn" => {
                // Sans coordonnées : là où se tient celui qui tape la commande (dans son monde)
                let at = if args.len() >= 3 {
                    let n = |i: usize| args[i].trim_start_matches('~').parse::<f32>().ok();
                    match (n(0), n(1), n(2)) {
                        (Some(x), Some(y), Some(z)) => {
                            Some((x.floor() as i32, y.floor() as i32, z.floor() as i32))
                        }
                        _ => return usage(self),
                    }
                } else {
                    sender.and_then(|a| self.clients.get(&a)).map(|c| {
                        (
                            c.pos.0.floor() as i32,
                            (c.pos.1 - player_eye_height() + 0.01).floor() as i32,
                            c.pos.2.floor() as i32,
                        )
                    })
                };
                let Some(at) = at else {
                    return self.reply(
                        sender,
                        "§cDepuis la console, donnez les coordonnées : setworldspawn <x> <y> <z>",
                    );
                };
                let answer = match self.set_world_spawn(at) {
                    Ok(()) => format!(
                        "Point d'apparition du monde « {} » : {} {} {}",
                        self.realm, at.0, at.1, at.2
                    ),
                    Err(e) => format!("§c{}", e),
                };
                self.reply(sender, &answer);
            }
            "ban" | "ban-ip" | "pardon" | "unban" | "pardon-ip" | "unban-ip" | "banlist" => {
                if command != "banlist" && args.is_empty() {
                    return usage(self);
                }
                let answer = self.ban_command(&who, command, args);
                self.reply(sender, &answer);
            }
            "op" | "deop" => {
                if args.is_empty() {
                    return usage(self);
                }
                let grant = command == "op";
                let name = crate::log::clean(arg(0), 32);
                let xuid = self.verified_xuid(&name);
                let was = self.ops.allows(&name, xuid.as_deref());
                self.set_op(&name, grant);
                let text = match (grant, was) {
                    (true, false) => format!("Opérateur : {}", name),
                    (true, true) => format!("§c{} est déjà opérateur", name),
                    (false, true) => format!("{} n'est plus opérateur", name),
                    (false, false) => format!("§c{} n'est pas opérateur", name),
                };
                if sender.is_some() {
                    self.reply(sender, &text);
                }
                if let (Some(t), true) = (self.addr_of(&name), grant != was) {
                    let told = if grant {
                        "Vous êtes maintenant opérateur"
                    } else {
                        "Vous n'êtes plus opérateur"
                    };
                    self.send(&t, bedrock::ID_TEXT, &bedrock::text_raw(told));
                }
            }
            "allowlist" | "whitelist" => {
                let words: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                self.whitelist_command(&words);
                if sender.is_some() {
                    self.reply(
                        sender,
                        "Liste blanche mise à jour (détail dans la console du serveur)",
                    );
                }
            }
            "status" => {
                let (tps, worst) = (self.perf.last.0, self.perf.last.1.as_millis());
                // Tant qu'aucune mesure n'a été faite (première seconde), le serveur est à l'heure
                let tps = if tps <= 0.0 { 20.0 } else { tps.min(20.0) };
                let color = if tps >= 19.0 {
                    "§a"
                } else if tps >= 15.0 {
                    "§e"
                } else {
                    "§c"
                };
                let up = self.started.elapsed().as_secs();
                let uptime = match (up / 86_400, up / 3600 % 24, up / 60 % 60, up % 60) {
                    (0, 0, m, s) => format!("{} min {} s", m, s),
                    (0, h, m, _) => format!("{} h {} min", h, m),
                    (d, h, m, _) => format!("{} j {} h {} min", d, h, m),
                };
                let rates = self.perf.rates;
                let sessions = (
                    self.local.len(),
                    self.nether.as_ref().map(|n| n.len()).unwrap_or(0),
                );
                let lines = vec![
                    "§2---- §fÉtat du serveur §2----".to_string(),
                    format!("§6En marche depuis : §f{}", uptime),
                    format!(
                        "§6Charge : {}{:.1} ticks/s §7(objectif 20, pire retard {} ms)",
                        color, tps, worst
                    ),
                    format!(
                        "§6Joueurs : §f{}/{} §7({} sessions de test, {} NetherNet)",
                        self.players().len(),
                        self.cfg.max_players,
                        sessions.0,
                        sessions.1
                    ),
                    format!(
                        "§6Réseau : §f{} Ko/s reçus, {} Ko/s envoyés §7({} et {} datagrammes/s)",
                        rates.2 / 1024,
                        rates.3 / 1024,
                        rates.0,
                        rates.1
                    ),
                    match (memory_mb(), self.cfg.max_memory_mb) {
                        (Some(mb), 0) => format!("§6Mémoire : §f{} Mo §7(sans limite)", mb),
                        (Some(mb), limit) => format!(
                            "§6Mémoire : {}{} Mo §7(limite {} Mo, max-memory)",
                            if mb > limit { "§c" } else { "§f" },
                            mb,
                            limit
                        ),
                        (None, _) => "§6Mémoire : §7non mesurée sur ce système".to_string(),
                    },
                    match thread_count() {
                        Some(n) => format!(
                            "§6Fils d'exécution : §f{} §7({} cœurs sur cette machine)",
                            n,
                            std::thread::available_parallelism()
                                .map(|c| c.get())
                                .unwrap_or(1)
                        ),
                        None => format!(
                            "§6Fils d'exécution : §7non mesurés sur ce système ({} cœurs)",
                            std::thread::available_parallelism()
                                .map(|c| c.get())
                                .unwrap_or(1)
                        ),
                    },
                    format!(
                        "§6Monde : §f{} blocs modifiés, {} blocs à données (coffres, fours…)",
                        self.world.edit_count(),
                        self.world.tiles.len()
                    ),
                    format!(
                        "§6Plugins : §f{} §7— vérification des logins : {} fil(s), {} en attente",
                        self.plugins.catalog().plugins.len(),
                        self.logins.threads,
                        self.logins.pending
                    ),
                ];
                for line in lines {
                    self.reply(sender, &line);
                }
            }
            "version" if !arg(0).is_empty() => {
                let wanted = args.join(" ");
                let lines = match self.plugins.catalog().find(&wanted) {
                    None => vec![format!(
                        "§cAucun plugin nommé « {} » sur ce serveur §7(/plugins pour la liste)",
                        crate::log::clean(&wanted, 64)
                    )],
                    Some(m) => {
                        let mut lines = vec![format!("§a{} §fversion §a{}", m.name, m.version)];
                        if !m.description.is_empty() {
                            lines.push(format!("§f{}", m.description));
                        }
                        match m.authors.len() {
                            0 => {}
                            1 => lines.push(format!("§fAuteur : §a{}", m.authors[0])),
                            _ => lines.push(format!("§fAuteurs : §a{}", m.authors.join(", "))),
                        }
                        if !m.website.is_empty() {
                            lines.push(format!("§fSite : §a{}", m.website));
                        }
                        lines
                    }
                };
                for line in lines {
                    self.reply(sender, &line);
                }
            }
            "version" => {
                let build = match crate::BUILD {
                    Some(b) if !b.is_empty() => format!(" §7({})", b),
                    _ => String::new(),
                };
                let lines = vec![
                    format!("§fCe serveur utilise §aBasalt {}{}", crate::VERSION, build),
                    format!(
                        "§fVersions du jeu acceptées : §aBedrock {} à {} §7(protocoles {} à {})",
                        crate::versions::name(self.cfg.min_protocol),
                        crate::versions::name(self.cfg.max_protocol),
                        self.cfg.min_protocol,
                        self.cfg.max_protocol
                    ),
                    format!(
                        "§fSystème : §a{} {}",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                ];
                for line in lines {
                    self.reply(sender, &line);
                }
            }
            "timings" => match arg(0) {
                "on" => {
                    if !timings::is_enabled() {
                        self.sent_stats.clear();
                        self.sent_since = Instant::now();
                    }
                    if timings::enable() {
                        self.reply(sender, "§aMesures allumées. Laissez tourner le serveur, puis lancez §f/timings report§a.");
                    } else {
                        // Déjà en marche : rien à faire, ce n'est pas une erreur
                        self.reply(sender, "§aLes mesures tournent déjà. §f/timings report§a pour le rapport, §f/timings reset§a pour repartir de zéro.");
                    }
                }
                "off" => {
                    if timings::disable() {
                        self.reply(sender, "§aMesures éteintes. Les chiffres relevés restent disponibles : §f/timings report§a.");
                    } else {
                        self.reply(sender, "§eLes mesures sont déjà éteintes.");
                    }
                }
                "reset" => {
                    timings::reset();
                    self.sent_stats.clear();
                    self.sent_since = Instant::now();
                    if timings::is_enabled() {
                        self.reply(sender, "§aCompteurs remis à zéro. Les mesures continuent : inutile de refaire §f/timings on§a.");
                    } else {
                        self.reply(sender, "§aCompteurs remis à zéro. Les mesures sont éteintes : §f/timings on§a pour les relancer.");
                    }
                }
                "report" | "paste" => {
                    let header = vec![
                        format!(
                            "Basalt {}{}",
                            crate::VERSION,
                            crate::BUILD
                                .map(|b| format!(" ({})", b))
                                .unwrap_or_default()
                        ),
                        format!(
                            "Système : {} {} — mémoire : {}",
                            std::env::consts::OS,
                            std::env::consts::ARCH,
                            memory_mb()
                                .map(|m| format!("{} Mo", m))
                                .unwrap_or_else(|| "non mesurée".into())
                        ),
                        format!(
                            "Joueurs : {}/{} — plugins : {} — blocs modifiés : {}",
                            self.players().len(),
                            self.cfg.max_players,
                            self.plugins.catalog().plugins.len(),
                            self.world.edit_count()
                        ),
                        format!(
                            "Mesures {}",
                            if timings::is_enabled() {
                                "en cours"
                            } else {
                                "arrêtées"
                            }
                        ),
                        {
                            let mut causes: Vec<(&&'static str, &u64)> =
                                self.leaves.iter().collect();
                            causes.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                            let list: Vec<String> = causes
                                .iter()
                                .map(|(why, n)| format!("{} × {}", n, why))
                                .collect();
                            format!(
                                "Départs depuis le démarrage : {}",
                                if list.is_empty() {
                                    "aucun".to_string()
                                } else {
                                    list.join(" ; ")
                                }
                            )
                        },
                        {
                            // Les jeux qui ne suivent plus : le serveur leur envoie moins
                            let (late, heavy) = (
                                self.slow.len(),
                                self.slow.values().filter(|n| **n >= SLOW_HEAVY).count(),
                            );
                            let (total, worst) = (
                                self.slow.values().sum::<usize>(),
                                self.slow.values().copied().max().unwrap_or(0),
                            );
                            if late == 0 {
                                "Joueurs en retard (données en attente d'envoi) : aucun".to_string()
                            } else {
                                // (les dix pires, par leur nom)
                                let mut who: Vec<(&SocketAddr, &usize)> =
                                    self.slow.iter().collect();
                                who.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                                let names: Vec<String> = who
                                    .iter()
                                    .take(10)
                                    .map(|(addr, n)| {
                                        format!("{} {} Ko", self.name_at(addr), **n / 1024)
                                    })
                                    .collect();
                                format!(
                                    "Joueurs en retard (données en attente d'envoi) : {} dont {} très en retard — {} Ko en attente, {} Ko pour le pire\n  Les pires : {}",
                                    late,
                                    heavy,
                                    total / 1024,
                                    worst / 1024,
                                    names.join(", ")
                                )
                            }
                        },
                    ];
                    let (text, top) = match (timings::report(&header), timings::snapshot()) {
                        (Some(t), Some(s)) if !s.2.is_empty() => (t, s),
                        _ => return self.reply(sender, "§cAucune mesure : lancez d'abord §f/timings on§c et laissez tourner le serveur."),
                    };
                    let text = format!("{}{}", text, self.sent_report());
                    // Le rapport complet va dans un fichier ; l'essentiel est affiché tout de suite
                    let dir = self.cfg.root.join("timings");
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let path = dir.join(format!("timings-{}.txt", stamp));
                    // Écrit sur le fil des écritures : le rapport peut être long
                    let target = path.clone();
                    crate::background::DISK.run(move || {
                        if let Err(e) = std::fs::create_dir_all(&dir)
                            .and_then(|_| std::fs::write(&target, text.as_bytes()))
                        {
                            warn!(
                                "Rapport de mesures non enregistré dans {} : {}",
                                target.display(),
                                e
                            );
                        }
                    });
                    self.reply(
                        sender,
                        &format!(
                            "§2---- §fMesures sur {:.0} s §7({} ticks, {:.1} ticks/s) §2----",
                            top.0,
                            top.1,
                            top.1 as f64 / top.0
                        ),
                    );
                    for line in top.2.iter().take(8) {
                        let per_tick = if top.1 == 0 {
                            0.0
                        } else {
                            line.total_ms / top.1 as f64
                        };
                        let color = if per_tick >= 25.0 {
                            "§c"
                        } else if per_tick >= 5.0 {
                            "§e"
                        } else {
                            "§a"
                        };
                        self.reply(
                            sender,
                            &format!(
                                "{}{:>5.1} %§f  {} §7({:.2} ms par tick, pire {:.1} ms)",
                                color, line.share, line.name, per_tick, line.worst_ms
                            ),
                        );
                    }
                    if let Some(p) = top
                        .2
                        .iter()
                        .find(|l| l.name.starts_with("Pause de 1 ms"))
                        .filter(|l| l.worst_ms >= 50.0)
                    {
                        self.reply(sender, &format!("§cÀ-coups venant de la machine : une pause de 1 ms a duré jusqu'à {:.0} ms. Détails dans le rapport.", p.worst_ms));
                    }
                    self.reply(sender, &format!("§6Rapport complet : §f{}", path.display()));
                }
                _ => usage(self),
            },
            "stop" => {
                self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw("Arrêt du serveur…"));
                info!("Arrêt du serveur demandé par {}", who);
                self.running = false;
            }
            _ => {}
        }
    }
}

/// Applique à `block` les états d'une commande (`["minecraft:facing_direction"="west",
/// "open_bit"=true]`, `["facing_direction":4]` des anciennes versions). Les clés s'écrivent
/// avec ou sans « minecraft: ».
pub(super) fn with_block_states(
    data: &crate::data::GameData,
    block: u32,
    text: &str,
) -> Result<u32, String> {
    use crate::data::Prop;
    let inner = text.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = block;
    for pair in inner.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        // (« = » depuis la 1.20 ; « : » avant, la clé entre guillemets pouvant en contenir un)
        let split = match pair.split_once('=') {
            Some(kv) => Some(kv),
            None if pair.starts_with('"') => pair[1..].find('"').and_then(|end| {
                let (k, rest) = pair.split_at(end + 2);
                rest.trim_start().strip_prefix(':').map(|v| (k, v))
            }),
            None => pair.rsplit_once(':'),
        };
        let Some((k, v)) = split else {
            return Err(format!("état mal écrit : {}", pair));
        };
        let key = k.trim().trim_matches('"');
        let raw = v.trim();
        let value = if raw.starts_with('"') {
            Prop::Str(raw.trim_matches('"').to_string())
        } else {
            match raw {
                "true" => Prop::Int(1),
                "false" => Prop::Int(0),
                _ => raw
                    .parse::<i32>()
                    .map(Prop::Int)
                    .unwrap_or_else(|_| Prop::Str(raw.to_string())),
            }
        };
        let bare = key.trim_start_matches("minecraft:");
        let prefixed = format!("minecraft:{}", bare);
        let next = [bare, prefixed.as_str()]
            .iter()
            .find_map(|k| data.with_props(out, &[(k, value.clone())]));
        match next {
            Some(n) => out = n,
            None => return Err(format!("état inconnu pour ce bloc : {}", pair)),
        }
    }
    Ok(out)
}
