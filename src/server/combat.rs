//! Combat : attaque, dégâts, armure, bouclier, mort, réapparition.

use super::*;

impl Server {
    /// Un joueur perd de la vie. Sans effet en créatif (sauf chute hors du monde et /kill),
    /// sur un joueur déjà mort, ou sur un joueur frappé il y a moins d'une demi-seconde.
    /// Un coup arrive sur l'armure du joueur : chaque pièce s'use, et les dégâts qui passent
    /// sont rendus (4 % de moins par point d'armure).
    pub(super) fn armour_takes(&mut self, addr: &SocketAddr, amount: f32) -> f32 {
        let Some(d) = self.data.clone() else {
            return amount;
        };
        let wear = crate::item::armor::armor_wear(amount);
        let (points, broke) = match self.clients.get_mut(addr) {
            Some(c) => {
                let (mut points, mut broke, mut worn) = (0u32, false, false);
                for stack in c.inv.armor.slots.iter_mut().filter(|s| !s.is_empty()) {
                    let Some(def) = d.item_by_id(stack.id) else {
                        continue;
                    };
                    let item = VanillaItems::get(&def.name);
                    if item.armor_points() == 0 {
                        continue;
                    }
                    points += item.armor_points() as u32;
                    let max = item.max_durability().min(u16::MAX as u32) as u16;
                    // (solidité : une usure sur (niveau + 1) seulement)
                    let spared = self.mob_rng.below(
                        crate::item::banner::enchants_of(stack)
                            .level(crate::item::enchant::UNBREAKING) as u32
                            + 1,
                    ) != 0;
                    if max > 0 && !spared && !crate::item::label::unbreakable(stack.label) {
                        worn = true;
                        stack.damage = stack.damage.saturating_add(wear);
                        if stack.damage >= max {
                            *stack = inventory::ItemStack::EMPTY;
                            broke = true;
                        }
                    }
                }
                if worn {
                    c.inv_touched = true;
                }
                if points == 0 {
                    return amount;
                }
                (points, broke.then_some(c.pos))
            }
            None => return amount,
        };
        self.send_inventory(addr);
        if let Some(at) = broke {
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(bedrock::SOUND_BREAK, at, "", false, -1),
            );
        }
        amount * crate::item::armor::armor_factor(points)
    }

    /// Le bouclier levé ou baissé d'un joueur, montré à ceux qui le voient (et à lui-même).
    /// Indicateurs 72 (pare) et 73 (lève son bouclier) de la seconde série, donnée 92 — les
    /// numéros publiés (71 et 72) décalés d'un rang, comme le sont « endormi », « nage » et
    /// « rugit », relevés avec le jeu.
    pub(super) fn sync_blocking(&mut self, addr: &SocketAddr) {
        if !self.cfg.vanilla.shields {
            return;
        }
        let tick = self.tick;
        let (id, up) = match self.clients.get_mut(addr) {
            Some(c) if c.stage == Stage::InGame => {
                let up = c.sneaking
                    && tick >= c.shield_off_until
                    && c.riding.is_none()
                    && c.dead.is_none()
                    && {
                        let hand = (c.inv.selected as usize).min(8);
                        let held = c.inv.main.slots[hand];
                        (!held.is_empty() && crate::item::banner::is_shield(held.id))
                            || c.inv
                                .offhand
                                .slots
                                .first()
                                .map(|s| !s.is_empty() && crate::item::banner::is_shield(s.id))
                                .unwrap_or(false)
                    };
                if up == c.shown_blocking {
                    return;
                }
                c.shown_blocking = up;
                (c.id, up)
            }
            _ => return,
        };
        // (indicateur 89, « caché quand invisible » : celui que le serveur officiel donne à tous)
        let second: i64 = (1 << (89 - 64))
            | if up {
                (1 << (72 - 64)) | (1 << (73 - 64))
            } else {
                0
            };
        let packet = bedrock::set_actor_data(id, &[(92u32, bedrock::Meta::Long(second))]);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for viewer in viewers {
            self.send(&viewer, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Un coup qui vient d'un endroit précis : un bouclier levé de ce côté le pare.
    pub(super) fn hurt_from(
        &mut self,
        addr: &SocketAddr,
        amount: f32,
        cause: Cause,
        from: (f32, f32, f32),
    ) {
        self.hurt_from = Some(from);
        self.hurt(addr, amount, cause);
        self.hurt_from = None;
    }

    /// Le voile d'attente sur le bouclier abattu par une hache, cinq secondes.
    pub(super) fn shield_veil(&mut self, addr: &SocketAddr) {
        if !self
            .refused_extras
            .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
        {
            self.send(
                addr,
                bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                &bedrock::item_cooldown("shield", 100),
            );
        }
    }

    /// Le joueur pare-t-il ce coup ? Il faut être accroupi depuis un quart de seconde, un
    /// bouclier en main ou en seconde main, et faire face au coup (demi-cercle devant soi).
    /// Le bouclier s'use des dégâts arrêtés (à partir de 3), et peut casser.
    pub(super) fn shield_parries(
        &mut self,
        addr: &SocketAddr,
        from: (f32, f32, f32),
        amount: f32,
    ) -> bool {
        let tick = self.tick;
        let Some(data) = self.data.clone() else {
            return false;
        };
        let spared_roll = self.mob_rng.unit() as f32;
        let (at, broke) = match self.clients.get_mut(addr) {
            Some(c)
                if c.sneaking
                    && tick.saturating_sub(c.sneak_since) >= 5
                    && tick >= c.shield_off_until
                    && c.riding.is_none() =>
            {
                let hand = (c.inv.selected as usize).min(8);
                let in_hand = crate::item::banner::is_shield(c.inv.main.slots[hand].id)
                    && !c.inv.main.slots[hand].is_empty();
                let in_off = c
                    .inv
                    .offhand
                    .slots
                    .first()
                    .map(|s| !s.is_empty() && crate::item::banner::is_shield(s.id))
                    .unwrap_or(false);
                if !in_hand && !in_off {
                    return false;
                }
                if !facing(c.yaw, (from.0 - c.pos.0, from.2 - c.pos.2)) {
                    return false;
                }
                let mut broke = false;
                if amount >= 3.0 && self.cfg.vanilla.durability {
                    let stack = if in_hand {
                        &mut c.inv.main.slots[hand]
                    } else {
                        &mut c.inv.offhand.slots[0]
                    };
                    let max = data
                        .item_by_id(stack.id)
                        .map(|d| {
                            VanillaItems::get(&d.name)
                                .max_durability()
                                .min(u16::MAX as u32) as u16
                        })
                        .filter(|m| *m > 0)
                        .unwrap_or(336);
                    // (solidité : une usure sur (niveau + 1) seulement)
                    let level = crate::item::banner::enchants_of(stack)
                        .level(crate::item::enchant::UNBREAKING)
                        as f32;
                    if spared_roll < 1.0 / (level + 1.0)
                        && !crate::item::label::unbreakable(stack.label)
                    {
                        stack.damage = stack
                            .damage
                            .saturating_add(amount.floor().min(1000.0) as u16 + 1);
                        if stack.damage >= max {
                            *stack = inventory::ItemStack::EMPTY;
                            broke = true;
                        }
                        c.inv_touched = true;
                    }
                }
                (c.pos, broke)
            }
            _ => return false,
        };
        // (bouclier cassé en seconde main : la case vide doit partir aussi)
        self.send_inventory_with(addr, broke);
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(
                if broke {
                    bedrock::SOUND_BREAK
                } else {
                    "item.shield.block"
                },
                at,
                "",
                false,
                -1,
            ),
        );
        if broke {
            self.show_held(addr);
        }
        true
    }

    pub(super) fn hurt(&mut self, addr: &SocketAddr, amount: f32, cause: Cause) {
        // Mécaniques coupées dans basalt.yml (section gameplay) ou par pvp=off
        let rules = &self.cfg.vanilla;
        let off = match &cause {
            Cause::Fall => !rules.fall_damage,
            Cause::Fire => !rules.fire_damage,
            Cause::Drown => !rules.drowning,
            Cause::Block(contact::Hazard::Freeze) => !self.cfg.rules.flag("freezeDamage"),
            Cause::Block(_) => !rules.block_damage,
            Cause::Player(_) => !rules.pvp,
            _ => false,
        };
        if off {
            return;
        }
        // Les coups des créatures suivent la difficulté (pas la foudre) ; en paisible, ils ne
        // font rien
        let amount = match &cause {
            Cause::Mob(by) if *by != weather::BOLT_NAME => {
                if self.cfg.difficulty == Difficulty::Peaceful {
                    return;
                }
                self.cfg.difficulty.scale_damage(amount)
            }
            _ => amount,
        };
        let tick = self.tick;
        let unstoppable = matches!(cause, Cause::Void | Cause::Command);
        // Coup reçu pendant l'invulnérabilité : ce que le coup précédent avait déjà fait
        let mut shielded: Option<f32> = None;
        match self.clients.get(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                if c.mode.is_spectator() || (!c.mode.takes_damage() && !unstoppable) {
                    return;
                }
                // Une demi-seconde d'invulnérabilité après un coup, comme dans le jeu : entouré
                // de monstres, on n'encaisse pas un coup par monstre et par seconde. Seul un
                // coup plus fort que le précédent passe, pour la différence.
                // (entre joueurs, le délai se règle : `players.hit-delay`, pour le PvP en combo)
                let delay = if matches!(cause, Cause::Player(_)) {
                    self.cfg.hit_delay
                } else {
                    10
                };
                if matches!(cause, Cause::Player(_) | Cause::Mob(_))
                    && c.hurt_at > 0
                    && tick.saturating_sub(c.hurt_at) < delay
                {
                    if matches!(cause, Cause::Player(_)) || amount <= c.hurt_amount {
                        return;
                    }
                    shielded = Some(c.hurt_amount);
                }
            }
            _ => return,
        }
        // Un coup fatigue, et réveille
        if !matches!(cause, Cause::Hunger) {
            self.exhaust(addr, 0.1);
            self.wake(addr);
        }
        // Écouteurs : annulation, dégâts modifiés
        let mut amount = amount;
        let (label, damager) = match &cause {
            Cause::Fall => ("FALL", None),
            Cause::Void => ("VOID", None),
            Cause::Player(by) => ("ENTITY_ATTACK", Some(by.clone())),
            Cause::Command => ("SUICIDE", None),
            Cause::Plugin => ("CUSTOM", None),
            Cause::Mob(_) => ("ENTITY_ATTACK", None),
            Cause::Hunger => ("STARVATION", None),
            Cause::Poison | Cause::Magic => ("MAGIC", None),
            Cause::Fire => ("FIRE_TICK", None),
            Cause::Drown => ("DROWNING", None),
            Cause::Block(contact::Hazard::Cactus | contact::Hazard::Berries) => ("CONTACT", None),
            Cause::Block(contact::Hazard::Magma) => ("FIRE", None),
            Cause::Block(contact::Hazard::Wall) => ("SUFFOCATION", None),
            Cause::Block(contact::Hazard::Stalactite) => ("FALLING_BLOCK", None),
            Cause::Block(contact::Hazard::Stalagmite) => ("FALL", None),
            Cause::Block(contact::Hazard::Freeze) => ("FREEZE", None),
        };
        if self.plugins.listens("EntityDamageEvent") {
            let mut fields = vec![
                ("entity", self.name_json(addr)),
                ("cause", Json::Str(label.into())),
                ("baseDamage", Json::Num(amount as f64)),
            ];
            let pvp = damager.is_some();
            if let Some(by) = damager {
                fields.push(("damager", Json::Str(by)));
                // Recul du coup, réglable par l'écouteur (setKnockback, setKnockbackVertical)
                fields.push(("knockback", Json::Num(self.cfg.knockback as f64)));
                fields.push((
                    "knockbackVertical",
                    Json::Num(self.cfg.knockback_vertical as f64),
                ));
            }
            let out = self.fire("EntityDamageEvent", fields);
            if cancelled(&out) {
                return;
            }
            if pvp {
                let num = |k: &str| {
                    out.as_ref()
                        .and_then(|v| v.get(k))
                        .and_then(|n| n.as_f64())
                        .map(|n| n.clamp(-10.0, 10.0) as f32)
                };
                if let (Some(h), Some(v)) = (num("knockback"), num("knockbackVertical")) {
                    self.pvp_knock = Some((h, v));
                }
            }
            if let Some(n) = out
                .as_ref()
                .and_then(|v| v.get("baseDamage"))
                .and_then(|n| n.as_f64())
            {
                amount = n.clamp(0.0, 1.0e6) as f32;
            }
        }
        // Bouclier levé du côté d'où vient le coup : rien ne passe, le bouclier s'use
        self.hurt_blocked = false;
        if let Some(from) = self.hurt_from.take() {
            if self.cfg.vanilla.shields && self.shield_parries(addr, from, amount) {
                self.hurt_blocked = true;
                return;
            }
        }
        // Résistance : un cinquième de moins par niveau (sauf le vide, les commandes et la faim)
        if !unstoppable && !matches!(cause, Cause::Hunger) {
            let level = self.effect_level(addr, effects::RESISTANCE);
            amount *= (1.0 - 0.2 * level as f32).max(0.0);
        }
        let full = amount;
        if let Some(already) = shielded {
            amount = (amount - already).max(0.0);
        }
        // L'armure absorbe une part des coups (pas la chute, la faim, le vide ni l'étouffement),
        // et s'use ; le cactus, le magma et les baies comptent comme des coups
        let blow = matches!(
            cause,
            Cause::Player(_)
                | Cause::Mob(_)
                | Cause::Block(
                    contact::Hazard::Cactus | contact::Hazard::Magma | contact::Hazard::Berries
                )
        );
        if blow && amount > 0.0 {
            amount = self.armour_takes(addr, amount);
        }
        // Armure enchantée : chaque point de protection retire 4 % (80 % au plus). La
        // protection vaut un point par niveau contre tout ; la protection contre le feu deux
        // contre le feu, la chute amortie trois contre les chutes, les protections contre les
        // projectiles et les explosions deux contre les leurs.
        if (blow || matches!(cause, Cause::Fire | Cause::Fall)) && amount > 0.0 {
            use crate::item::enchant::{
                BLAST_PROTECTION, FEATHER_FALLING, FIRE_PROTECTION, PROJECTILE_PROTECTION,
                PROTECTION,
            };
            let by = self.hurt_by;
            let points: u32 = self
                .clients
                .get(addr)
                .map(|c| {
                    c.inv
                        .armor
                        .slots
                        .iter()
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            s.ench.level(PROTECTION) as u32
                                + if matches!(
                                    cause,
                                    Cause::Fire | Cause::Block(contact::Hazard::Magma)
                                ) {
                                    2 * s.ench.level(FIRE_PROTECTION) as u32
                                } else {
                                    0
                                }
                                + if matches!(cause, Cause::Fall) {
                                    3 * s.ench.level(FEATHER_FALLING) as u32
                                } else {
                                    0
                                }
                                + if by == 1 {
                                    2 * s.ench.level(PROJECTILE_PROTECTION) as u32
                                } else {
                                    0
                                }
                                + if by == 2 {
                                    2 * s.ench.level(BLAST_PROTECTION) as u32
                                } else {
                                    0
                                }
                        })
                        .sum()
                })
                .unwrap_or(0);
            amount *= 1.0 - points.min(20) as f32 * 0.04;
        }
        let (id, dead) = match self.clients.get_mut(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                // (un coup plus fort pendant l'invulnérabilité ne la prolonge pas)
                if shielded.is_none() {
                    c.hurt_at = tick;
                }
                c.hurt_amount = full;
                let d = match c.data.as_mut() {
                    Some(d) => d,
                    None => return,
                };
                if unstoppable {
                    d.health = 0.0;
                    c.absorption = 0.0;
                } else {
                    // Les cœurs jaunes de l'absorption partent avant la vie
                    let soaked = amount.min(c.absorption).max(0.0);
                    c.absorption -= soaked;
                    d.damage(amount - soaked);
                }
                (c.id, d.is_dead())
            }
            _ => return,
        };
        // Le joueur rougit, chez lui et chez ceux qui le voient
        self.actor_event_around(addr, id, bedrock::EVENT_HURT);
        // (le totem ne sauve ni du vide ni d'une commande) : il est essayé AVANT d'envoyer la vie
        // au joueur. Une vie à 0 reçue, même un instant, fait passer le jeu en écran de
        // réapparition, et le demi-cœur rendu ensuite par le totem ne l'en sort plus.
        if dead && !unstoppable && self.totem_saves(addr) {
            return;
        }
        self.sync_attributes(addr);
        if dead {
            self.die(addr, cause);
        }
    }

    /// Événement d'un joueur (dégât, mort…) envoyé à lui-même et à ceux qui le voient.
    pub(super) fn actor_event_around(&mut self, addr: &SocketAddr, id: i64, event: u8) {
        if self.refused_extras.contains(&bedrock::ID_ACTOR_EVENT) {
            return;
        }
        let packet = bedrock::actor_event(id, event, 0);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ACTOR_EVENT, &packet);
        }
    }

    /// Mort d'un joueur : écran de mort chez lui, chute du personnage chez les autres, message
    /// à tous. Son inventaire tombe au sol, comme dans le jeu.
    pub(super) fn die(&mut self, addr: &SocketAddr, cause: Cause) {
        self.dismount(addr);
        self.drop_pearls(addr);
        let tick = self.tick;
        let (id, name) = match self.clients.get_mut(addr) {
            Some(c) if c.dead.is_none() => {
                c.dead = Some(tick);
                c.fall_peak = None;
                c.sleeping = None;
                c.eating = None;
                if let Some(d) = c.data.as_mut() {
                    d.health = 0.0;
                }
                let shown = c
                    .data
                    .as_ref()
                    .map(|d| d.display_name.clone())
                    .or_else(|| c.name.clone())
                    .unwrap_or_default();
                (c.id, shown)
            }
            _ => return,
        };
        // L'écran ouvert se ferme d'abord : ce que tenait la souris et ce qui restait dans la
        // grille de fabrication ou un atelier retourne dans le sac, et tombe avec le reste.
        // Sans cela, ces objets échappaient à la mort (rendus au sac à la fermeture suivante),
        // et un jeu en retard pouvait encore vider un coffre resté ouvert après sa mort.
        self.force_close(addr);
        self.reset_screen(addr);
        // Message de mort : une clé des fichiers de langue (lang/), et le tueur
        let (key, other, mob) = match &cause {
            Cause::Fall => ("death.fall", None, false),
            Cause::Void => ("death.void", None, false),
            Cause::Player(by) => {
                let shown = self
                    .addr_of(by)
                    .and_then(|a| self.clients.get(&a))
                    .and_then(|c| c.data.as_ref())
                    .map(|d| d.display_name.clone())
                    .unwrap_or_else(|| by.clone());
                ("death.player", Some(shown), false)
            }
            Cause::Command | Cause::Plugin => ("death.generic", None, false),
            Cause::Hunger => ("death.hunger", None, false),
            Cause::Poison => ("death.poison", None, false),
            Cause::Magic => ("death.magic", None, false),
            Cause::Fire => ("death.fire", None, false),
            Cause::Drown => ("death.drown", None, false),
            Cause::Mob(by) => ("death.mob", Some(by.to_string()), true),
            Cause::Block(contact::Hazard::Cactus) => ("death.cactus", None, false),
            Cause::Block(contact::Hazard::Magma) => ("death.magma", None, false),
            Cause::Block(contact::Hazard::Berries) => ("death.berries", None, false),
            Cause::Block(contact::Hazard::Wall) => ("death.wall", None, false),
            Cause::Block(contact::Hazard::Stalactite) => ("death.stalactite", None, false),
            Cause::Block(contact::Hazard::Stalagmite) => ("death.stalagmite", None, false),
            Cause::Block(contact::Hazard::Freeze) => ("death.freeze", None, false),
        };
        // Précisions : la lave plutôt que le feu, la flèche plutôt que le coup, l'explosion…
        let key = if self.hurt_kind.is_empty() {
            key
        } else {
            self.hurt_kind
        };
        // Tué par un joueur avec un objet qui porte un nom : le message le dit
        let weapon = match &cause {
            Cause::Player(by) if key == "death.player" => self
                .addr_of(by)
                .and_then(|a| self.clients.get(&a))
                .map(|c| c.inv.held())
                .filter(|h| !h.is_empty() && h.label != 0)
                .and_then(|h| crate::item::label::get(h.label))
                .map(|(n, _)| n)
                .filter(|n| !n.is_empty()),
            _ => None,
        };
        let key = if weapon.is_some() {
            "death.player.item"
        } else {
            key
        };
        // (le tueur d'une créature est nommé en français dans Basalt : son nom dans la langue
        // du lecteur vient des lignes « killer. » de lang/, sinon il reste tel quel)
        let render = |lang: &str| -> String {
            let reader = if lang.is_empty() {
                crate::lang::default_lang()
            } else {
                lang.to_string()
            };
            let other = other.as_deref().map(|o| {
                if mob {
                    crate::lang::exact(&reader, &format!("killer.{}", o))
                        .unwrap_or_else(|| o.to_string())
                } else {
                    o.to_string()
                }
            });
            match &other {
                Some(o) if weapon.is_some() => crate::lang::tr(
                    lang,
                    key,
                    &[name.as_str(), o.as_str(), weapon.as_deref().unwrap_or("")],
                ),
                Some(o) => crate::lang::tr(lang, key, &[name.as_str(), o.as_str()]),
                None => crate::lang::tr(lang, key, &[name.as_str()]),
            }
        };
        let message = render("");
        let default = message.clone();
        // Écouteurs : message de mort, inventaire gardé
        let out = self.fire(
            "PlayerDeathEvent",
            vec![
                ("player", self.name_json(addr)),
                ("deathMessage", Json::Str(message.clone())),
                ("keepInventory", Json::Bool(self.cfg.keep_inventory)),
            ],
        );
        let message = text_of(&out, "deathMessage", 512).unwrap_or(message);
        let keep = out
            .as_ref()
            .and_then(|v| v.get("keepInventory"))
            .and_then(|k| k.as_bool())
            .unwrap_or(self.cfg.keep_inventory);
        self.actor_event_around(addr, id, bedrock::EVENT_DEATH);
        // Son inventaire tombe au sol autour de lui, sauf avec keep-inventory=true. Si le jeu
        // refuse les objets au sol, il est perdu (comme un objet tombé dans la lave).
        if !keep {
            // L'expérience est perdue avec le reste
            if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
                d.xp_level = 0;
                d.xp_progress = 0.0;
            }
            let mut stuff: Vec<inventory::ItemStack> = Vec::new();
            let at = match self.clients.get_mut(addr) {
                Some(c) => {
                    for slots in [
                        &mut c.inv.main.slots,
                        &mut c.inv.armor.slots,
                        &mut c.inv.offhand.slots,
                    ] {
                        for s in slots.iter_mut() {
                            if !s.is_empty() {
                                // (malédiction de disparition : l'objet ne tombe pas, il disparaît)
                                if crate::item::banner::enchants_of(s)
                                    .level(crate::item::enchant::VANISHING)
                                    == 0
                                {
                                    stuff.push(*s);
                                }
                                *s = inventory::ItemStack::EMPTY;
                            }
                        }
                    }
                    c.inv_touched = true;
                    c.pos
                }
                None => return,
            };
            if !stuff.is_empty() {
                for (n, stack) in stuff.into_iter().enumerate() {
                    // Éparpillés autour du corps, avec un petit élan au hasard
                    let spot = (at.0, at.1 - player_eye_height() + 0.5, at.2);
                    let vel = self.scatter(n as u64, 0.2);
                    self.drop_stack(spot, vel, stack, 40);
                }
                self.send_inventory_with(addr, true);
            }
        }
        // (inchangé par un plugin : chacun le lit dans sa langue)
        let translated = message == default;
        if !self.refused_extras.contains(&bedrock::ID_DEATH_INFO) {
            let own = if translated {
                render(
                    &self
                        .clients
                        .get(addr)
                        .map(|c| c.lang.clone())
                        .unwrap_or_default(),
                )
            } else {
                message.clone()
            };
            self.send(addr, bedrock::ID_DEATH_INFO, &bedrock::death_info(&own));
        }
        if !self.refused_extras.contains(&bedrock::ID_RESPAWN) {
            let spawn = self.spawn_point();
            self.send(
                addr,
                bedrock::ID_RESPAWN,
                &bedrock::respawn(spawn, bedrock::RESPAWN_SEARCHING, id),
            );
        }
        // (règle showDeathMessages coupée : la console le note, le tchat n'en dit rien)
        if !message.is_empty() {
            info!("{}", crate::log::clean(&message, 128));
        }
        if !message.is_empty() && self.rule_on("showDeathMessages") {
            if translated {
                let readers = self.readers();
                for (a, lang) in readers {
                    self.send(&a, bedrock::ID_TEXT, &bedrock::text_raw(&render(&lang)));
                }
            } else {
                self.broadcast_all(bedrock::ID_TEXT, &bedrock::text_raw(&message));
            }
        }
        // Règle doImmediateRespawn : pas d'écran de mort, il revient tout de suite
        if self.rule_on("doImmediateRespawn") {
            self.respawn(addr);
        }
    }

    /// Le joueur a cliqué sur « Réapparaître » : il revient au point de réapparition, en pleine
    /// santé. Ceux qui le voyaient le voient disparaître, puis réapparaître là-bas.
    pub(super) fn respawn(&mut self, addr: &SocketAddr) {
        if let Some(c) = self.clients.get_mut(addr) {
            c.drawing = None;
            // (le temps passé mort ne compte pas pour la surveillance des jeux figés)
            c.last_input = Instant::now();
        }
        // La mort efface tous les effets, éteint le feu et repose le joueur
        self.clear_effects(addr, None);
        self.extinguish(addr);
        let now = self.world_time();
        if let Some(c) = self.clients.get_mut(addr) {
            c.rested_at = now;
        }
        if self
            .clients
            .get(addr)
            .map(|c| c.dead.is_none())
            .unwrap_or(true)
        {
            return;
        }
        // (ancre de réapparition chargée dans ce monde, au Nether : on y revient, sans quitter le Nether)
        let anchored = self.anchored_here(addr);
        let mut spawn = self.respawn_point(addr);
        let mut placed_by_plugin = false;
        // Écouteurs : point de réapparition (aux pieds du joueur, comme dans PocketMine)
        if self.plugins.listens("PlayerRespawnEvent") {
            let feet = Json::Obj(vec![
                ("x".into(), Json::Num(spawn.0 as f64)),
                (
                    "y".into(),
                    Json::Num((spawn.1 - player_eye_height()) as f64),
                ),
                ("z".into(), Json::Num(spawn.2 as f64)),
            ]);
            let out = self.fire(
                "PlayerRespawnEvent",
                vec![("player", self.name_json(addr)), ("respawnPosition", feet)],
            );
            let at = out.as_ref().and_then(|v| v.get("respawnPosition"));
            let coord = |k: &str| {
                at.and_then(|p| p.get(k))
                    .and_then(|n| n.as_f64())
                    .filter(|n| n.abs() < 3.0e7)
            };
            if let (Some(x), Some(y), Some(z)) = (coord("x"), coord("y"), coord("z")) {
                spawn = (
                    x as f32,
                    (y as f32).clamp(-64.0, 320.0) + player_eye_height(),
                    z as f32,
                );
                placed_by_plugin = true;
            }
        }
        let id = match self.clients.get_mut(addr) {
            Some(c) if c.dead.is_some() => {
                c.dead = None;
                c.fall_peak = None;
                c.saturation = 5.0;
                c.exhaustion = 0.0;
                c.food_timer = 0;
                c.pos = spawn;
                c.moved_tick = self.tick + 1;
                if let Some(d) = c.data.as_mut() {
                    d.health = d.max_health;
                    d.food = 20.0;
                }
                c.id
            }
            _ => return,
        };
        if !self.refused_extras.contains(&bedrock::ID_RESPAWN) {
            self.send(
                addr,
                bedrock::ID_RESPAWN,
                &bedrock::respawn(spawn, bedrock::RESPAWN_READY, id),
            );
        }
        // Le jeu garde la petite boîte du corps tombé à terre : sans ce rappel de ses
        // indicateurs, de sa boîte (0,6 sur 1,8) et de sa taille, le joueur revenu à la vie
        // passait sous un bloc comme s'il rampait ou nageait
        // (air plein et son maximum : sans eux, le jeu montrait les bulles hors de l'eau)
        if let Some(c) = self.clients.get_mut(addr) {
            c.air = bedrock::PLAYER_AIR as i32;
            c.shown_under = false;
        }
        let body = [
            (0u32, bedrock::Meta::Long(bedrock::OWN_PLAYER_FLAGS)),
            (7, bedrock::Meta::Short(bedrock::PLAYER_AIR)),
            (42, bedrock::Meta::Short(bedrock::PLAYER_AIR)),
            (38, bedrock::Meta::Float(1.0)),
            (53, bedrock::Meta::Float(0.6)),
            (54, bedrock::Meta::Float(1.8)),
        ];
        self.send(
            addr,
            bedrock::ID_SET_ACTOR_DATA,
            &bedrock::set_actor_data(id, &body),
        );
        self.send_attributes(addr, true);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            if let Some(c) = self.clients.get_mut(&v) {
                c.visible.remove(&id);
            }
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
        // Mort dans l'End ou au Nether : on revient à son lit (ou au point d'apparition) dans
        // le monde d'où l'on était parti, comme dans le jeu
        if !placed_by_plugin
            && !anchored
            && matches!(
                self.world.generator().kind,
                crate::world::generator::Kind::End | crate::world::generator::Kind::Nether
            )
        {
            self.leave_end(addr);
        }
    }

    /// Dégâts ajoutés par une masse tenue en main (voir `on_attack`).
    pub(super) fn mace_bonus(&mut self, addr: &SocketAddr, eye: (f32, f32, f32)) -> f32 {
        let Some(c) = self.clients.get(addr) else {
            return 0.0;
        };
        if self.held_name(c) != "mace" {
            return 0.0;
        }
        let fall = c
            .fall_peak
            .map(|p| p - (eye.1 - player_eye_height()))
            .unwrap_or(0.0)
            .max(0.0);
        let mut bonus = 5.0; // (6 au lieu du coup de poing)
        if fall > 1.5 {
            bonus +=
                4.0 * fall.min(3.0) + 2.0 * (fall - 3.0).clamp(0.0, 5.0) + (fall - 8.0).max(0.0);
            if let Some(c) = self.clients.get_mut(addr) {
                c.fall_peak = None;
            }
            let at = (eye.0, eye.1 - player_eye_height(), eye.2);
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(
                    if fall > 5.0 {
                        "mace.heavy_smash_ground"
                    } else {
                        "mace.smash_ground"
                    },
                    at,
                    "",
                    false,
                    -1,
                ),
            );
        }
        bonus
    }

    /// Les étoiles d'un coup critique, autour de l'entité frappée, pour ceux qui la voient.
    pub(super) fn critical_stars(&mut self, id: i64) {
        if self.refused_extras.contains(&bedrock::ID_ANIMATE) {
            return;
        }
        let packet = bedrock::animate_critical(id);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && (c.id == id || c.visible.contains(&id) || c.mobs_seen.contains(&id))
            })
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ANIMATE, &packet);
        }
    }

    /// Un joueur en frappe un autre.
    pub(super) fn on_attack(&mut self, addr: &SocketAddr, target: u64) {
        let now = self.tick;
        if let Some(c) = self.clients.get_mut(addr) {
            c.last_gesture = now;
        }
        if self.cfg.debug {
            let found = self
                .clients
                .values()
                .find(|c| c.id as u64 == target)
                .map(|c| (c.name.clone().unwrap_or_default(), c.mode.label(), c.pos));
            debug!("[combat] {} frappe l'entité {} : {:?}", addr, target, found);
        }
        // Une boule de feu frappée repart dans l'autre sens
        if self.deflect(addr, target as i64) {
            return;
        }
        // Bateau, wagonnet, porte-armure, tableau : il faut être en vie, à portée de bras, pas
        // spectateur, et qu'aucun plugin de protection ne s'y oppose. Sans cela, un jeu modifié
        // les cassait (et ramassait leur contenu) de n'importe où, zone protégée comprise.
        if let Some(at) = self.fixture_pos(target as i64) {
            if !self.may_touch_fixture(addr, at) {
                return;
            }
        }
        // Un bateau frappé se casse
        if self.hit_boat(addr, target as i64) {
            return;
        }
        // Un porte-armure ou un tableau frappé
        if self.hit_fixture(addr, target as i64) || self.hit_cart(addr, target as i64) {
            return;
        }
        let prey = self.mobs.get(&(target as i64)).map(|m| m.species);
        let (from, eye, name, damage, weapon) = match self.clients.get(addr) {
            Some(c) if c.joined && c.dead.is_none() => {
                let held = c.inv.held();
                let tool = match (
                    held.is_empty(),
                    self.data.as_ref().and_then(|d| d.item_by_id(held.id)),
                ) {
                    (false, Some(def)) => VanillaItems::get(&def.name),
                    _ => VanillaItems::hand(),
                };
                // (tranchant : 1,25 de dégâts en plus par niveau)
                // (châtiment contre les morts-vivants, fléau contre les arthropodes : 2,5 par niveau)
                use crate::item::enchant::{BANE_OF_ARTHROPODS, SHARPNESS, SMITE};
                let special = match prey {
                    Some(s) if s.undead() => 2.5 * held.ench.level(SMITE) as f32,
                    Some(s) if s.arthropod() => 2.5 * held.ench.level(BANE_OF_ARTHROPODS) as f32,
                    _ => 0.0,
                };
                let damage = tool.attack_damage().max(1.0)
                    + 1.25 * held.ench.level(SHARPNESS) as f32
                    + special;
                (
                    c.id,
                    c.pos,
                    c.name.clone().unwrap_or_default(),
                    damage,
                    crate::item::banner::enchants_of(&held),
                )
            }
            _ => return,
        };
        // Coup critique : porté en retombant d'un saut (pas en selle, pas dans l'eau ni sur une
        // échelle, pas aveuglé ni en chute lente) — moitié de dégâts en plus
        let critical = self.cfg.vanilla.critical_hits
            && self
                .clients
                .get(addr)
                .map(|c| c.falling && c.riding.is_none() && !c.swimming)
                .unwrap_or(false)
            && self
                .world
                .get_loaded(
                    eye.0.floor() as i32,
                    (eye.1 - player_eye_height()).floor() as i32,
                    eye.2.floor() as i32,
                )
                .map(|s| s == self.world.air || self.is_plant(s))
                .unwrap_or(false)
            && self.effect_level(addr, effects::BLINDNESS) == 0
            && self.effect_level(addr, effects::SLOW_FALLING) == 0;
        let axe = self
            .clients
            .get(addr)
            .map(|c| c.inv.held())
            .filter(|h| !h.is_empty())
            .and_then(|h| {
                self.data
                    .as_ref()
                    .and_then(|d| d.item_by_id(h.id))
                    .map(|i| i.name.ends_with("_axe"))
            })
            .unwrap_or(false);
        // Force : 3 points de plus par niveau ; faiblesse : 4 de moins
        let damage = (damage + 3.0 * self.effect_level(addr, effects::STRENGTH) as f32
            - 4.0 * self.effect_level(addr, effects::WEAKNESS) as f32)
            .max(0.0);
        let damage = if critical { damage * 1.5 } else { damage };
        // Masse : 6 de base, et le coup écrasé en retombant (4 par bloc de chute pour les
        // trois premiers, 2 pour les cinq suivants, 1 au-delà) ; la chute est alors amortie
        let damage = damage + self.mace_bonus(addr, eye);
        if self
            .clients
            .get(addr)
            .map(|c| c.mode.is_spectator())
            .unwrap_or(true)
        {
            return;
        }
        // Une créature, un nœud de laisse ?
        if self.knot_clicked(target as i64) {
            return;
        }
        // (butin : le niveau de l'arme compte si ce coup tue)
        if let Some(m) = self.mobs.get_mut(&(target as i64)) {
            m.looting = weapon.level(crate::item::enchant::LOOTING);
        }
        let knock = 0.5 * weapon.level(crate::item::enchant::KNOCKBACK) as f32;
        // Aura de feu : la créature frappée brûle quatre secondes par niveau. Elle s'enflamme
        // avant que le coup ne compte : tuée d'un seul coup, elle meurt en flammes, et sa
        // viande tombe cuite.
        let fiery = weapon.level(crate::item::enchant::FIRE_ASPECT);
        if fiery > 0 {
            self.set_mob_fire(target as i64, self.tick + 80 * fiery as u64);
        }
        if self.hit_mob(
            target as i64,
            (eye.0, eye.1 - EYE, eye.2),
            damage,
            mobs::Attacker::Player(*addr),
        ) {
            if critical {
                self.critical_stars(target as i64);
            }
            self.boost_knock(target as i64, knock);
            // Le coup use l'arme
            self.wear_held(addr, crate::item::Usage::Strike);
            return;
        }
        let victim = self
            .clients
            .iter()
            .find(|(_, c)| c.id as u64 == target && c.id != from && c.joined)
            .map(|(a, c)| (*a, c.pos, !c.mode.takes_damage(), c.id));
        let (victim, pos, creative, victim_id) = match victim {
            Some(v) => v,
            None => return,
        };
        let (dx, dy, dz) = (pos.0 - eye.0, pos.1 - eye.1, pos.2 - eye.2);
        // (une cible à plus de 8 blocs : donnée invalide, comme un bloc touché de trop loin)
        if creative || dx * dx + dy * dy + dz * dz > 8.0 * 8.0 {
            return;
        }
        self.pvp_knock = None;
        let before = self.clients.get(&victim).map(|c| c.hurt_at).unwrap_or(0);
        self.hurt_from(
            &victim,
            damage,
            Cause::Player(name),
            (eye.0, eye.1 - EYE, eye.2),
        );
        // Une hache abat le bouclier qui l'a parée : cinq secondes sans pouvoir le lever
        if self.hurt_blocked && axe {
            let until = self.tick + 100;
            if let Some(c) = self.clients.get_mut(&victim) {
                c.shield_off_until = until;
            }
            self.shield_veil(&victim);
            self.sync_blocking(&victim);
        }
        let hit = self
            .clients
            .get(&victim)
            .map(|c| c.hurt_at != before)
            .unwrap_or(false);
        if hit && critical {
            self.critical_stars(victim_id);
        }
        // Le coup use l'arme, sur un joueur comme sur une créature
        if hit {
            self.wear_held(addr, crate::item::Usage::Strike);
        }
        // Armure à épines : l'agresseur se blesse
        if hit {
            if let Some(back) = self.thorns_roll(&victim) {
                let wearer = self
                    .clients
                    .get(&victim)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default();
                self.hurt(addr, back, Cause::Player(wearer));
            }
            let fiery = weapon.level(crate::item::enchant::FIRE_ASPECT);
            if fiery > 0 {
                self.ignite(&victim, 80 * fiery as u64);
            }
        }
        // Recul : poussé dans le sens du coup, et un peu vers le haut (`players.knockback`,
        // `players.knockback-vertical`, ou ce qu'un écouteur de EntityDamageByEntityEvent a choisi)
        let flat = (dx * dx + dz * dz).sqrt();
        let (push, lift) = self
            .pvp_knock
            .take()
            .unwrap_or((self.cfg.knockback, self.cfg.knockback_vertical));
        if hit
            && flat > 0.01
            && (push != 0.0 || lift != 0.0)
            && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
        {
            let motion = (dx / flat * (push + knock), lift, dz / flat * (push + knock));
            self.send(
                &victim,
                bedrock::ID_SET_ACTOR_MOTION,
                &bedrock::set_actor_motion(victim_id, motion),
            );
        }
    }
}
