//! Objets dont on se sert en gardant le clic : longue-vue, corne de chèvre, pinceau. Le
//! serveur montre le geste au joueur et à ceux qui le voient (indicateur « se sert d'un
//! objet »), et fait entendre la corne. S'y ajoute la limite de mémoire du serveur.

use super::*;

/// Indicateur « se sert d'un objet » des données d'entité
const FLAG_USING: i64 = 1 << 4;
/// Ticks entre deux appels de corne (7 secondes, comme dans le jeu)
const HORN_COOLDOWN: u64 = 140;
/// Marge sur ce délai : le voile du jeu se compte chez le joueur, et peut finir un peu avant
/// le compte du serveur (retard du réseau, tick en retard). Sans elle, le premier clic après
/// le voile est perdu.
const HORN_SLACK: u64 = 20;

impl Server {
    /// L'indicateur « se sert d'un objet » de ce joueur, pour ceux qui le voient.
    pub(super) fn using_flag(c: &Client) -> i64 {
        let gliding = if c.gliding {
            super::flight::FLAG_GLIDING
        } else {
            0
        };
        // (une posture de nage voulue par un plugin passe avec les indicateurs de geste : elle
        // part ainsi vers ceux qui le voient à chaque mise à jour, comme le vol plané)
        let swim = if c.swim_pose {
            bedrock::FLAG_SWIMMING
        } else {
            0
        };
        gliding
            | swim
            | if c.using_until > 0 || c.eating.is_some() || c.drawing.is_some() {
                FLAG_USING
            } else {
                0
            }
    }

    /// Clic dans le vide avec une longue-vue ou une corne de chèvre en main : le geste
    /// commence (jusqu'à ce que le bouton soit relâché). Vrai si l'objet tenu en est un.
    pub(super) fn use_held_long(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none())
        else {
            return false;
        };
        let (name, at, meta, already) = (
            self.held_name(c),
            c.pos,
            c.inv.held().meta,
            c.using_until > 0,
        );
        match name.as_str() {
            "spyglass" => {
                if !already {
                    self.send_near(
                        at,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound("use_spyglass", at, "", false, -1),
                    );
                }
            }
            "goat_horn" => {
                // (le jeu répète le clic tant que le bouton est tenu : un seul appel)
                let ready = self
                    .clients
                    .get(addr)
                    .map(|c| {
                        c.horn_at == 0
                            || tick.saturating_sub(c.horn_at) + HORN_SLACK >= HORN_COOLDOWN
                    })
                    .unwrap_or(false);
                if !ready {
                    return true;
                }
                if already {
                    // (bouton toujours tenu : le geste continue, sans rejouer l'air)
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.using_until = tick + 8;
                    }
                    return true;
                }
                // Huit cornes, huit airs : la variante de l'objet choisit
                let call = format!("horn_call{}", meta.min(7));
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound(&call, at, "", false, -1),
                );
                self.vibrations
                    .push((at, Some(mobs::Prey::Player(*addr)), 60));
                if let Some(c) = self.clients.get_mut(addr) {
                    c.horn_at = tick;
                }
                // Le voile d'attente sur la corne, le temps du délai
                if !self
                    .refused_extras
                    .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
                {
                    self.send(
                        addr,
                        bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                        &bedrock::item_cooldown("goat_horn", HORN_COOLDOWN as i32),
                    );
                }
            }
            _ => return false,
        }
        // La longue-vue dure jusqu'au relâchement ; la corne s'arrête d'elle-même, le jeu
        // n'annonçant pas toujours la fin de son geste
        let until = if name == "goat_horn" {
            tick + 8
        } else {
            u64::MAX
        };
        if let Some(c) = self.clients.get_mut(addr) {
            c.using_until = until;
        }
        if !already {
            self.show_using(addr);
        }
        true
    }

    /// Clic sur un bloc avec un pinceau : le geste dure tant que le jeu répète le clic.
    pub(super) fn brush_block(&mut self, addr: &SocketAddr) {
        let tick = self.tick;
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        if self.held_name(c) != "brush" {
            return;
        }
        let already = c.using_until > 0;
        if let Some(c) = self.clients.get_mut(addr) {
            c.using_until = tick + 8;
        }
        if !already {
            self.show_using(addr);
        }
    }

    /// Le bouton est relâché : le geste s'arrête. Vrai si un geste était en cours.
    pub(super) fn stop_using(&mut self, addr: &SocketAddr) -> bool {
        let Some(c) = self.clients.get_mut(addr).filter(|c| c.using_until > 0) else {
            return false;
        };
        c.using_until = 0;
        let at = c.pos;
        let scope = self
            .clients
            .get(addr)
            .map(|c| self.held_name(c) == "spyglass")
            .unwrap_or(false);
        if scope {
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("stop_using_spyglass", at, "", false, -1),
            );
        }
        self.show_using(addr);
        true
    }

    /// Chaque tick : un geste s'arrête de lui-même quand le jeu ne répète plus le clic
    /// (pinceau) ou quand le joueur a changé d'objet en main.
    pub(super) fn using_tick(&mut self) {
        let tick = self.tick;
        let over: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.using_until > 0
                    && (c.using_until <= tick
                        || !matches!(
                            self.held_name(c).as_str(),
                            "spyglass" | "goat_horn" | "brush"
                        ))
            })
            .map(|(a, _)| *a)
            .collect();
        for addr in over {
            self.stop_using(&addr);
        }
        // Repas, arc, arbalète, trident : le jeu du joueur anime son propre geste, mais les
        // autres ne le voient que par le drapeau 4 de ses indicateurs. Sans cet envoi, personne
        // ne voyait un joueur manger, boire ou bander son arc. Il ne part qu'à eux : renvoyés
        // au joueur en plein geste, ses propres indicateurs coupaient chez lui l'animation à
        // la première personne (bras qui porte l'aliment à la bouche, arc qui se bande).
        let changed: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && (Self::using_flag(c) & FLAG_USING != 0) != c.using_shown)
            .map(|(a, _)| *a)
            .collect();
        for addr in changed {
            self.send_using(&addr, false);
        }
    }

    /// Envoie les indicateurs du joueur à lui-même et à ceux qui le voient.
    pub(super) fn show_using(&mut self, addr: &SocketAddr) {
        self.send_using(addr, true);
    }

    /// Zone de coups d'un joueur couché ou relevé par un plugin (setSwimPose) : 0,6 de haut
    /// couché, comme un nageur, 1,8 debout ; envoyée à lui et à ceux qui le voient.
    pub(super) fn send_swim_box(&mut self, addr: &SocketAddr) {
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        let id = c.id;
        let height = if c.swim_pose { 0.6 } else { 1.8 };
        let packet = bedrock::set_actor_data(
            id,
            &[
                (53u32, bedrock::Meta::Float(0.6 * c.scale)),
                (54, bedrock::Meta::Float(height * c.scale)),
            ],
        );
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, o)| *a == addr || o.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Envoie les indicateurs du joueur à ceux qui le voient, et à lui-même si `own_too`.
    fn send_using(&mut self, addr: &SocketAddr, own_too: bool) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        c.using_shown = Self::using_flag(c) & FLAG_USING != 0;
        let c = &*c;
        let id = c.id;
        let extra = ((c.burn_until > 0) as i64)
            | if c.riding.is_some() {
                bedrock::FLAG_RIDING
            } else {
                0
            };
        let own = Self::own_flags(c) | extra;
        let others = Self::remote_flags(c.sneaking, c.sprinting) | extra | Self::using_flag(c);
        if own_too {
            self.send(
                addr,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_data(id, &[(0, bedrock::Meta::Long(own))]),
            );
        }
        let packet = bedrock::set_actor_data(id, &[(0, bedrock::Meta::Long(others))]);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Le bloc peut-il être remplacé par un bloc qu'on pose, comme dans le jeu ? L'air, les
    /// liquides, et les herbes : le bloc posé prend leur place au lieu de se mettre devant.
    pub(super) fn placeable_over(&self, state: u32) -> bool {
        const SOFT: [&str; 13] = [
            "tall_dry_grass",
            "short_grass",
            "tall_grass",
            "fern",
            "large_fern",
            "deadbush",
            "seagrass",
            "crimson_roots",
            "warped_roots",
            "nether_sprouts",
            "fire",
            "soul_fire",
            "short_dry_grass",
        ];
        self.replaceable(state)
            || self
                .data
                .as_ref()
                .and_then(|d| d.block_name(state))
                .map(|n| SOFT.contains(&n.trim_start_matches("minecraft:")))
                .unwrap_or(false)
    }

    /// Une plante de deux blocs (`before`, l'état qu'avait `pos`) vient d'être remplacée par
    /// un bloc posé : son autre moitié disparaît avec elle.
    pub(super) fn clear_other_half_of(&mut self, pos: (i32, i32, i32), before: u32) {
        let Some(name) = self
            .data
            .as_ref()
            .and_then(|d| d.block_name(before))
            .map(|n| n.to_string())
        else {
            return;
        };
        if !matches!(
            name.as_str(),
            "minecraft:tall_grass" | "minecraft:large_fern" | "minecraft:tall_dry_grass"
        ) {
            return;
        }
        let air = self.world.air;
        for dy in [1, -1] {
            let other = self.world.get(pos.0, pos.1 + dy, pos.2);
            let same = self
                .data
                .as_ref()
                .and_then(|d| d.block_name(other))
                .map(|n| n == name)
                .unwrap_or(false);
            if same && self.world.set(pos.0, pos.1 + dy, pos.2, air) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(pos.0, pos.1 + dy, pos.2, air),
                    None,
                );
                break;
            }
        }
    }

    /// Un alambic change d'apparence : ses flacons posés (un bit par bras), et le bruit d'une
    /// préparation qui s'achève.
    pub(super) fn show_brewing_stand(&mut self, pos: (i32, i32, i32), bottles: u8, brewed: bool) {
        let state = self.world.get(pos.0, pos.1, pos.2);
        let shown = self.data.as_ref().and_then(|d| {
            if d.block_name(state) != Some("minecraft:brewing_stand") {
                return None;
            }
            let bit = |n: u8| Prop::Int(((bottles >> n) & 1) as i32);
            d.with_props(
                state,
                &[
                    ("brewing_stand_slot_a_bit", bit(0)),
                    ("brewing_stand_slot_b_bit", bit(1)),
                    ("brewing_stand_slot_c_bit", bit(2)),
                ],
            )
        });
        if let Some(new) = shown.filter(|new| *new != state) {
            if self.world.set(pos.0, pos.1, pos.2, new) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(pos.0, pos.1, pos.2, new),
                    None,
                );
            }
        }
        if brewed {
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("potion.brewed", at, "", false, -1),
            );
        }
    }

    /// Commande /xp : des points (jamais négatifs) ou des niveaux (négatifs : retirés), quel que
    /// soit le mode de jeu du joueur.
    pub(super) fn command_xp(&mut self, addr: &SocketAddr, amount: i32, levels: bool) {
        if let Some(d) = self.clients.get_mut(addr).and_then(|c| c.data.as_mut()) {
            if levels {
                d.xp_level = (d.xp_level + amount).clamp(0, crate::entity::MAX_XP_LEVEL);
            } else {
                let (level, progress) = survival::add_xp(d.xp_level, d.xp_progress, amount);
                d.xp_level = level;
                d.xp_progress = progress;
            }
        }
        self.sync_attributes(addr);
    }

    /// Limite de mémoire (`max-memory` dans basalt.yml) : toutes les cinq secondes, si le
    /// serveur la dépasse, il garde moins de terrain en mémoire ; revenu nettement dessous, il
    /// en reprend peu à peu. Ce qui sort du cache est régénéré ou relu au besoin.
    pub(super) fn watch_memory(&mut self) {
        let limit = self.cfg.max_memory_mb;
        if limit == 0 || self.tick % 100 != 50 {
            return;
        }
        let Some(used) = memory_mb() else { return };
        if used > limit {
            // (pas moins que ce que les joueurs ont sous les yeux)
            let seen: usize = self
                .clients
                .values()
                .filter(|c| c.joined)
                .map(|c| ((2 * c.radius + 3) * (2 * c.radius + 3)) as usize)
                .sum();
            let cached = self.world.cached_chunks();
            self.memory_cap = (cached * 3 / 4).max(seen).max(1024);
            let kept = self.world.cap_chunks(self.memory_cap);
            if self.tick.saturating_sub(self.memory_warned) >= 1200 || self.memory_warned == 0 {
                self.memory_warned = self.tick.max(1);
                if kept < cached {
                    warn!(
                        "Mémoire : {} Mo, au-dessus de la limite de {} Mo (max-memory dans basalt.yml) — terrain gardé en mémoire réduit de {} à {} chunks. Si cela dure : baissez view-distance ou relevez la limite",
                        used, limit, cached, kept
                    );
                } else {
                    warn!("Mémoire : {} Mo, au-dessus de la limite de {} Mo (max-memory dans basalt.yml), et plus de terrain à rendre : baissez view-distance ou relevez la limite", used, limit);
                }
            }
        } else if self.memory_cap != usize::MAX && used * 10 < limit * 8 {
            // De la marge retrouvée : le cache regrandit d'un quart, puis sans plafond
            self.memory_cap = if self.memory_cap >= 65_536 {
                usize::MAX
            } else {
                self.memory_cap + self.memory_cap / 4
            };
            self.world.cap_chunks(self.memory_cap);
        }
    }
}
