//! Projectiles (flèches, boules de neige, boules de feu…) et explosions.
//!
//! Un projectile est une petite entité que le serveur fait voler lui-même : à chaque tick il
//! avance, retombe un peu, et s'arrête sur le premier bloc plein, joueur ou créature qu'il
//! touche. Les monstres en tirent (squelette, pilleur), et les plugins aussi
//! (`server.entities.shoot`).

use super::mobs::Attacker;
use super::*;

/// Un projectile en vol.
pub(super) struct Shot {
    /// Son apparence : une entité du jeu (`minecraft:arrow`)
    pub kind: String,
    pub pos: (f32, f32, f32),
    pub vel: (f32, f32, f32),
    /// Vitesse perdue vers le bas à chaque tick (0,05 pour une flèche, 0 pour une boule de feu)
    pub gravity: f32,
    /// Points de vie retirés à ce qu'il touche
    pub damage: f32,
    /// Explosion à l'impact (0 : aucune)
    pub power: f32,
    /// Créature qui l'a tiré : il ne la touche pas
    pub owner: Option<i64>,
    /// Joueur qui l'a tiré : il ne le touche pas, et ses victimes lui sont comptées
    pub archer: Option<SocketAddr>,
    /// Potion lancée : (variante, part de durée gardée). Elle éclabousse en tombant.
    pub potion: Option<(u16, f32)>,
    /// Flèche enflammée (arc « flamme ») : la cible brûle cinq secondes
    pub flame: bool,
    /// Recul ajouté (arc « frappe »)
    pub punch: f32,
    /// Trident lancé par un joueur : l'objet, qu'il retrouvera planté là où il tombe
    pub trident: Option<inventory::ItemStack>,
    /// Son tireur dans le message de mort (« tué par un squelette »)
    pub cause: &'static str,
    /// Balle de shulker : le joueur qu'elle poursuit
    pub homing: Option<SocketAddr>,
    /// Flèche à effet (desséché) : (effet, niveau, ticks) donné à qui elle touche
    pub tipped: Option<(i32, i32, u64)>,
    /// Œil de l'Ender lancé : le point vers lequel il vole (vers le fort le plus proche)
    pub eye: Option<(f32, f32, f32)>,
    /// Perle de l'Ender prise dans le sac du lanceur (survie, aventure) : l'objet, rendu si
    /// la téléportation est refusée à l'arrivée (pas de place, déplacement annulé)
    refund: Option<inventory::ItemStack>,
    /// Dernière position où il volait sans rien toucher (le pas d'avant l'impact) : c'est là,
    /// et jamais dans le bloc touché, qu'une perle de l'Ender pose son lanceur
    free: (f32, f32, f32),
    age: u32,
}

/// Chute d'une perle de l'Ender par tick : `gravity` de la fiche ender_pearl du jeu (0,025,
/// pas 0,03 comme la boule de neige).
const PEARL_GRAVITY: f32 = 0.025;

/// Part de sa vitesse qu'un projectile garde à chaque tick dans l'air (`inertia` des fiches
/// du jeu) : 0,99 par défaut, 1 pour la perle de l'Ender, que rien ne freine. Avec 0,99, la
/// perle du serveur tombait bien avant celle que le jeu dessine (52 blocs au lieu de 93 à 45°).
pub(super) fn inertia(kind: &str) -> f32 {
    if kind.ends_with(":ender_pearl") {
        1.0
    } else {
        0.99
    }
}

/// Durée de vol d'un œil de l'Ender lancé (quatre secondes), et sa vitesse.
const EYE_FLIGHT: u32 = 80;
const EYE_SPEED: f32 = 0.3;

/// Où vise un œil de l'Ender lancé de `from` vers un fort en `goal` : au plus douze blocs
/// plus loin, huit blocs plus haut ; droit sur le fort quand il est tout proche.
pub(super) fn eye_goal(from: (f32, f32, f32), goal: (f32, f32, f32)) -> (f32, f32, f32) {
    let (dx, dz) = (goal.0 - from.0, goal.2 - from.2);
    let d = (dx * dx + dz * dz).sqrt();
    if d <= 12.0 {
        return (goal.0, from.1 + if d < 1.5 { -1.0 } else { 3.0 }, goal.2);
    }
    (from.0 + dx / d * 12.0, from.1 + 8.0, from.2 + dz / d * 12.0)
}

/// Nombre de projectiles en vol à la fois
const MAX_SHOTS: usize = 512;
/// Durée de vol au plus (dix secondes)
const SHOT_LIFE: u32 = 200;

/// Indicateur d'entité « persistante » (LINGER) d'une potion lancée
const FLAG_LINGER: i64 = 1 << 47;
/// Donnée d'entité : variante de la potion portée (POTION_AUX_VALUE, entier court)
const META_POTION_AUX: u32 = 36;
/// Événement d'entité « objet fini de charger » (ActorEvent 74, arbalète), envoyé au joueur.
const CHARGED_ITEM: u8 = 74;

/// Données d'entité d'un projectile ; une potion y ajoute sa variante (qui colore la fiole
/// en vol) et, persistante, l'indicateur LINGER.
pub(super) fn shot_metadata(potion: Option<(u16, bool)>) -> Vec<(u32, bedrock::Meta)> {
    let flags = match potion {
        Some((_, true)) => FLAG_LINGER,
        _ => 0,
    };
    let mut meta = bedrock::mob_metadata(0.25, 0.25, 0, 0, flags);
    if let Some((variant, _)) = potion {
        meta.push((META_POTION_AUX, bedrock::Meta::Short(variant as i16)));
    }
    meta
}

/// Dégâts d'une explosion à cette distance, selon la formule du jeu (sans abri).
pub(super) fn blast_damage(power: f32, distance: f32) -> f32 {
    let reach = power * 2.0;
    if distance >= reach {
        return 0.0;
    }
    let f = 1.0 - distance / reach;
    (f * f + f) / 2.0 * 7.0 * reach + 1.0
}

impl Server {
    /// Lance un projectile. Renvoie son identifiant, ou None si le ciel en est déjà plein.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn shoot(
        &mut self,
        kind: &str,
        from: (f32, f32, f32),
        vel: (f32, f32, f32),
        damage: f32,
        gravity: f32,
        power: f32,
        owner: Option<i64>,
        cause: &'static str,
    ) -> Option<i64> {
        self.shoot_as(kind, from, vel, damage, gravity, power, owner, cause, None)
    }

    /// Comme `shoot`, avec la potion portée par le projectile : (variante, persistante).
    /// Le jeu colore la fiole en vol d'après la variante (donnée 36, POTION_AUX_VALUE) et la
    /// dessine persistante d'après l'indicateur 47 (LINGER), comme pmmp le fait.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn shoot_as(
        &mut self,
        kind: &str,
        from: (f32, f32, f32),
        vel: (f32, f32, f32),
        damage: f32,
        gravity: f32,
        power: f32,
        owner: Option<i64>,
        cause: &'static str,
        potion: Option<(u16, bool)>,
    ) -> Option<i64> {
        if self.shots.len() >= MAX_SHOTS
            || ![from.0, from.1, from.2, vel.0, vel.1, vel.2]
                .iter()
                .all(|v| v.is_finite())
        {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        let kind = if kind.contains(':') {
            kind.to_string()
        } else {
            format!("minecraft:{}", kind)
        };
        let (yaw, pitch) = heading(vel);
        let meta = shot_metadata(potion);
        self.send_near(
            from,
            bedrock::ID_ADD_ACTOR,
            &bedrock::add_projectile(id, &kind, from, vel, pitch, yaw, &meta),
        );
        self.shots.insert(
            id,
            Shot {
                kind,
                pos: from,
                vel,
                gravity,
                damage,
                power,
                owner,
                archer: None,
                potion: None,
                flame: false,
                punch: 0.0,
                trident: None,
                cause,
                homing: None,
                tipped: None,
                eye: None,
                refund: None,
                free: from,
                age: 0,
            },
        );
        Some(id)
    }

    /// Une créature tire sur un point : la flèche part de ses yeux, un peu relevée pour
    /// compenser sa chute, avec un rien d'imprécision.
    pub(super) fn mob_shoots(
        &mut self,
        m: &mobs::Mob,
        kind: &str,
        at: (f32, f32, f32),
        damage: f32,
        cause: &'static str,
    ) -> Option<i64> {
        self.mob_shoots_as(m, kind, at, damage, cause, None)
    }

    /// Comme `mob_shoots`, avec la potion lancée (variante, persistante), pour sa couleur.
    pub(super) fn mob_shoots_as(
        &mut self,
        m: &mobs::Mob,
        kind: &str,
        at: (f32, f32, f32),
        damage: f32,
        cause: &'static str,
        potion: Option<(u16, bool)>,
    ) -> Option<i64> {
        let (_, h) = m.size();
        let from = (m.pos.0, m.pos.1 + h * 0.85, m.pos.2);
        let (dx, dy, dz) = (at.0 - from.0, at.1 - from.1, at.2 - from.2);
        let flat = (dx * dx + dz * dz).sqrt().max(0.01);
        // Une boule de feu (et la charge de vent du breeze, ou le crâne du Wither) file droit ;
        // le reste retombe
        let straight = kind.contains("fireball")
            || kind.contains("wind_charge")
            || kind.contains("wither_skull");
        // (une potion se lance moins fort qu'une flèche, en cloche)
        let lobbed = kind.contains("potion");
        // (les forces des fiches du jeu : petite boule de feu 1,3, grosse 1,6, potion 0,75, flèche 1,6)
        let speed = if kind.contains("wind_charge") {
            0.7
        } else if straight {
            if kind.contains("small") {
                1.3
            } else {
                1.6
            }
        } else if lobbed {
            0.75
        } else {
            1.6
        };
        // (visée relevée d'un cinquième de la distance, comme dans le jeu, potion ou flèche)
        let lift = if straight { 0.0 } else { flat * 0.2 };
        let d = (dx * dx + (dy + lift) * (dy + lift) + dz * dz)
            .sqrt()
            .max(0.01);
        let wobble = |s: &mut Self| (s.mob_rng.unit() as f32 - 0.5) * 0.06;
        let vel = (
            dx / d * speed + wobble(self),
            (dy + lift) / d * speed + wobble(self),
            dz / d * speed + wobble(self),
        );
        let start = (from.0 + vel.0 * 0.5, from.1, from.2 + vel.2 * 0.5);
        // (la grosse boule de feu du ghast explose ; la petite du blaze brûle sans exploser)
        let power = if kind.contains("fireball") && !kind.contains("small") {
            1.0
        } else {
            0.0
        };
        let id = self.shoot_as(
            kind,
            start,
            vel,
            damage,
            if straight { 0.0 } else { 0.05 },
            power,
            Some(m.id),
            cause,
            potion,
        );
        // Le bruit du tir : celui de l'espèce pour une boule de feu (le souffle du blaze, le
        // cri du ghast), celui de l'arc ou du lancer sinon
        let sound = if straight {
            bedrock::level_sound("shoot", from, m.sound_id(), false, -1)
        } else {
            bedrock::level_sound(if lobbed { "throw" } else { "bow" }, from, "", false, -1)
        };
        self.send_near(from, bedrock::ID_LEVEL_SOUND_EVENT, &sound);
        // (le ghast tire de loin : le jeu annonce sa boule de feu par un bruit à part, qui porte)
        if m.sound_id() == "minecraft:ghast" {
            self.send_near(
                from,
                bedrock::ID_LEVEL_EVENT,
                &bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_GHAST_FIREBALL, from, 0),
            );
        }
        id
    }

    /// Clic avec un arc en main : le joueur commence à le bander (s'il a une flèche, ou en
    /// créatif). Vrai si l'objet tenu est un arc.
    pub(super) fn draw_bow(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        // (le trident se brandit comme l'arc se bande, sans munition)
        if self.held_name(c) == "trident" {
            if let Some(c) = self.clients.get_mut(addr) {
                if c.drawing.is_none() {
                    c.drawing = Some(tick);
                }
            }
            return true;
        }
        if self.held_name(c) == "crossbow" {
            return self.use_crossbow(addr);
        }
        if self.held_name(c) != "bow" {
            return false;
        }
        let arrow = self.item_id("arrow");
        let loaded = !c.mode.takes_damage()
            || c.inv
                .main
                .slots
                .iter()
                .chain(c.inv.offhand.slots.iter())
                .any(|s| !s.is_empty() && Some(s.id) == arrow);
        if let Some(c) = self.clients.get_mut(addr) {
            // (le jeu répète le clic tant que le bouton est tenu : seul le premier compte)
            if loaded && c.drawing.is_none() {
                c.drawing = Some(tick);
            }
        }
        true
    }

    /// Bouton relâché : la flèche part, d'autant plus vite que l'arc a été bandé longtemps
    /// (une seconde pour la pleine puissance). Vrai si un arc était bandé.
    pub(super) fn release_bow(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let arrow = self.item_id("arrow");
        if self
            .clients
            .get(addr)
            .map(|c| c.drawing.is_some() && self.held_name(c) == "trident")
            .unwrap_or(false)
        {
            return self.throw_trident(addr);
        }
        // Arbalète : relâcher avant la fin annule le chargement. Relâcher après la charge : le
        // jeu n'envoie pas toujours de clic de fin de chargement, il relâche seulement ; il
        // la tient alors pour chargée. Sans cela, le serveur la croyait vide, le clic de tir
        // relançait un chargement, et l'arbalète ne marchait qu'une fois sur deux.
        if let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| self.held_name(c) == "crossbow")
        {
            let held = c.inv.held();
            let need =
                Self::crossbow_charge_ticks(held.ench.level(crate::item::enchant::QUICK_CHARGE));
            let ready = c
                .drawing
                .is_some_and(|since| tick.saturating_sub(since) + 5 >= need)
                && !held.ench.charged()
                && c.dead.is_none()
                && !c.mode.is_spectator();
            if ready {
                self.load_crossbow(addr);
            } else if let Some(c) = self.clients.get_mut(addr) {
                c.drawing = None;
            }
            return true;
        }
        let bow_held = self
            .clients
            .get(addr)
            .is_some_and(|c| self.held_name(c) == "bow");
        let Some(c) = self.clients.get_mut(addr) else {
            return false;
        };
        let Some(since) = c.drawing.take() else {
            return false;
        };
        // (arc rangé entre-temps : la tension est perdue, sans quoi la flèche partait au
        // relâchement suivant, en mangeant une pomme par exemple)
        if !bow_held {
            return false;
        }
        let (eye, yaw, pitch, survival) = (
            c.pos,
            c.yaw.to_radians(),
            c.pitch.to_radians(),
            c.mode.takes_damage(),
        );
        if c.dead.is_some() || c.mode.is_spectator() {
            return true;
        }
        // Arc enchanté : puissance (un quart de dégâts en plus par niveau, plus un quart) et
        // infinité (la flèche n'est pas dépensée, mais il en faut une)
        let bow = c.inv.held().ench;
        let (power, endless) = (
            bow.level(crate::item::enchant::POWER) as f32,
            bow.level(crate::item::enchant::INFINITY) > 0,
        );
        // Force du tir, comme dans le jeu : (t² + 2t) / 3, t en secondes, 1 au plus
        let t = tick.saturating_sub(since) as f32 / 20.0;
        let force = ((t * t + 2.0 * t) / 3.0).min(1.0);
        if force < 0.1 {
            return true; // à peine tendu : rien ne part
        }
        // Une flèche de moins (la seconde main d'abord), sauf en créatif
        // (flèche à potion : sa variante est celle de la potion, plus un)
        let tip = c
            .inv
            .offhand
            .slots
            .iter()
            .chain(c.inv.main.slots.iter())
            .find(|s| !s.is_empty() && Some(s.id) == arrow)
            .map(|s| s.meta)
            .unwrap_or(0);
        if survival {
            let slot = c
                .inv
                .offhand
                .slots
                .iter_mut()
                .chain(c.inv.main.slots.iter_mut())
                .find(|s| !s.is_empty() && Some(s.id) == arrow);
            match slot {
                Some(_) if endless && tip == 0 => {}
                Some(s) => {
                    s.count -= 1;
                    if s.count == 0 {
                        *s = inventory::ItemStack::EMPTY;
                    }
                    c.inv_touched = true;
                }
                None => return true,
            }
        }
        let dir = (
            -yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        );
        let speed = force * 3.0;
        let from = (eye.0 + dir.0 * 0.5, eye.1 - 0.1, eye.2 + dir.2 * 0.5);
        // Dégâts : deux fois la vitesse, soit 6 à pleine puissance (9 pour un tir critique du jeu)
        if let Some(id) = self.shoot(
            "minecraft:arrow",
            from,
            (dir.0 * speed, dir.1 * speed, dir.2 * speed),
            (speed
                * 2.0
                * if power > 0.0 {
                    1.25 + 0.25 * power
                } else {
                    1.0
                })
            .ceil(),
            0.05,
            0.0,
            None,
            "une flèche",
        ) {
            if let Some(s) = self.shots.get_mut(&id) {
                s.flame = bow.level(crate::item::enchant::FLAME) > 0;
                s.punch = 0.6 * bow.level(crate::item::enchant::PUNCH) as f32;
                s.archer = Some(*addr);
                // (l'effet de la potion, pour un huitième de sa durée, comme dans le jeu)
                if tip > 0 {
                    s.tipped = crate::item::potion::potion_effects(tip - 1)
                        .first()
                        .map(|d| (d.0, d.1, (d.2 as u64 / 8).max(1)));
                }
            }
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("bow", eye, "", false, -1),
        );
        if survival {
            self.wear_held(addr, crate::item::Usage::Strike);
            self.send_inventory(addr);
        }
        true
    }

    /// Clic avec une arbalète, comme le jeu les envoie : un premier clic commence le
    /// chargement ; le jeu en renvoie un second quand il a fini de la charger de son côté
    /// (bouton toujours tenu), et c'est lui qui la charge ; chargée, un nouveau clic tire.
    /// Avant, le serveur la chargeait seul après 25 ticks et attendait un relâchement que le
    /// jeu n'envoie plus : arbalète qui se rechargeait sous les yeux du joueur, tir manqué.
    /// (même déroulé que dragonfly et Nukkit)
    fn use_crossbow(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let arrow = self.item_id("arrow");
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return true;
        };
        let (held, eye) = (c.inv.held(), c.pos);
        if held.ench.charged() {
            // (pas dans les ticks qui suivent le chargement : le même appui ne tire pas)
            if tick.saturating_sub(c.threw_at) >= 5 {
                self.fire_crossbow(addr);
            }
            return true;
        }
        let quick = held.ench.level(crate::item::enchant::QUICK_CHARGE);
        if let Some(since) = c.drawing {
            // Second clic : le jeu a fini de la charger. Accepté avec un peu d'avance (le
            // temps du trajet), sinon le chargement est annulé et l'arbalète rendue vide.
            let need = Self::crossbow_charge_ticks(quick);
            if tick.saturating_sub(since) + 5 >= need {
                self.load_crossbow(addr);
            } else {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.drawing = None;
                }
                self.send_inventory(addr);
            }
            return true;
        }
        let has_arrow = !c.mode.takes_damage()
            || c.inv
                .main
                .slots
                .iter()
                .chain(c.inv.offhand.slots.iter())
                .any(|s| !s.is_empty() && Some(s.id) == arrow);
        if has_arrow && tick.saturating_sub(c.threw_at) >= 5 {
            if let Some(c) = self.clients.get_mut(addr) {
                c.drawing = Some(tick);
            }
            let sound = if quick > 0 {
                "crossbow.quick_charge.start"
            } else {
                "crossbow.loading.start"
            };
            self.send_near(
                eye,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, eye, "", false, -1),
            );
        }
        true
    }

    /// Durée du chargement : 25 ticks, 5 de moins par niveau de charge rapide.
    fn crossbow_charge_ticks(quick: u8) -> u64 {
        25u64.saturating_sub(5 * quick as u64).max(5)
    }

    /// Chaque tick : le son du milieu du chargement, à mi-course, chez ceux qui sont près.
    pub(super) fn crossbows_tick(&mut self) {
        let tick = self.tick;
        let middle: Vec<((f32, f32, f32), bool)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.dead.is_none() && self.held_name(c) == "crossbow")
            .filter_map(|c| {
                let since = c.drawing?;
                let held = c.inv.held();
                let need = Self::crossbow_charge_ticks(
                    held.ench.level(crate::item::enchant::QUICK_CHARGE),
                );
                let quick = held.ench.level(crate::item::enchant::QUICK_CHARGE) > 0;
                (!held.ench.charged() && tick.saturating_sub(since) == need / 2)
                    .then_some((c.pos, quick))
            })
            .collect();
        for (at, quick) in middle {
            let sound = if quick {
                "crossbow.quick_charge.middle"
            } else {
                "crossbow.loading.middle"
            };
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, at, "", false, -1),
            );
        }
    }

    /// Le chargement s'achève : une flèche est dépensée (sauf en créatif), l'arbalète porte
    /// sa flèche, et le jeu du joueur apprend que c'est fini (événement 74, comme dragonfly).
    fn load_crossbow(&mut self, addr: &SocketAddr) {
        let tick = self.tick;
        let arrow = self.item_id("arrow");
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        c.drawing = None;
        if c.mode.takes_damage() {
            let Some(s) = c
                .inv
                .offhand
                .slots
                .iter_mut()
                .chain(c.inv.main.slots.iter_mut())
                .find(|s| !s.is_empty() && Some(s.id) == arrow)
            else {
                self.send_inventory(addr);
                return;
            };
            s.count -= 1;
            if s.count == 0 {
                *s = inventory::ItemStack::EMPTY;
            }
        }
        let slot = (c.inv.selected as usize).min(8);
        c.inv.main.slots[slot].ench = c.inv.main.slots[slot].ench.with_charged(true);
        c.threw_at = tick;
        c.inv_touched = true;
        let (eye, id, quick) = (
            c.pos,
            c.id,
            c.inv.main.slots[slot]
                .ench
                .level(crate::item::enchant::QUICK_CHARGE)
                > 0,
        );
        let sound = if quick {
            "crossbow.quick_charge.end"
        } else {
            "crossbow.loading.end"
        };
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(sound, eye, "", false, -1),
        );
        if !self.refused_extras.contains(&bedrock::ID_ACTOR_EVENT) {
            self.send(
                addr,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, CHARGED_ITEM, 0),
            );
        }
        self.send_inventory(addr);
        self.show_held(addr);
    }

    /// L'arbalète chargée tire : une flèche plus rapide et plus forte que celle de l'arc (9 de
    /// dégâts) ; avec « tir multiple », deux de plus, à dix degrés de chaque côté.
    fn fire_crossbow(&mut self, addr: &SocketAddr) {
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let slot = (c.inv.selected as usize).min(8);
        let ench = c.inv.main.slots[slot].ench;
        c.inv.main.slots[slot].ench = ench.with_charged(false);
        c.threw_at = tick;
        c.inv_touched = true;
        let (eye, yaw, pitch, survival) =
            (c.pos, c.yaw, c.pitch.to_radians(), c.mode.takes_damage());
        let spread: &[f32] = if ench.level(crate::item::enchant::MULTISHOT) > 0 {
            &[0.0, -10.0, 10.0]
        } else {
            &[0.0]
        };
        for side in spread {
            let yaw = (yaw + side).to_radians();
            let dir = (
                -yaw.sin() * pitch.cos(),
                -pitch.sin(),
                yaw.cos() * pitch.cos(),
            );
            let from = (eye.0 + dir.0 * 0.5, eye.1 - 0.1, eye.2 + dir.2 * 0.5);
            if let Some(id) = self.shoot(
                "minecraft:arrow",
                from,
                (dir.0 * 3.15, dir.1 * 3.15, dir.2 * 3.15),
                9.0,
                0.05,
                0.0,
                None,
                "une flèche",
            ) {
                if let Some(s) = self.shots.get_mut(&id) {
                    s.archer = Some(*addr);
                }
            }
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("crossbow.shoot", eye, "", false, -1),
        );
        if survival {
            // (le tir multiple use trois fois plus)
            for _ in 0..spread.len() {
                self.wear_held(addr, crate::item::Usage::Mine);
            }
        }
        self.send_inventory(addr);
        self.show_held(addr);
    }

    /// Bouton relâché, trident en main, après une demi-seconde au moins : il part là où le
    /// joueur regarde (8 de dégâts, comme dans le jeu). Avec « impulsion », c'est le joueur
    /// qui est propulsé, s'il est dans l'eau ou sous la pluie.
    fn throw_trident(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self.clients.get_mut(addr) else {
            return false;
        };
        let Some(since) = c.drawing.take() else {
            return false;
        };
        if c.dead.is_some() || c.mode.is_spectator() || tick.saturating_sub(since) < 10 {
            return true;
        }
        let (eye, yaw, pitch, survival, held, player) = (
            c.pos,
            c.yaw.to_radians(),
            c.pitch.to_radians(),
            c.mode.takes_damage(),
            c.inv.held(),
            c.id,
        );
        let dir = (
            -yaw.sin() * pitch.cos(),
            -pitch.sin(),
            yaw.cos() * pitch.cos(),
        );
        use crate::item::enchant::{RIPTIDE, UNBREAKING};
        let riptide = held.ench.level(RIPTIDE);
        if riptide > 0 {
            let feet = (
                eye.0.floor() as i32,
                (eye.1 - EYE).floor() as i32,
                eye.2.floor() as i32,
            );
            let wet = (crate::world::World::in_bounds(feet.1)
                && self.is_water(self.world.get(feet.0, feet.1, feet.2)))
                || self.rained_on((feet.0, eye.1.floor() as i32, feet.2));
            if wet {
                // (vitesse du jeu : 1,5 bloc par tick au niveau I, 0,75 de plus par niveau)
                let speed = 0.75 * (1.0 + riptide as f32);
                if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                    self.send(
                        addr,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(
                            player,
                            (dir.0 * speed, dir.1 * speed, dir.2 * speed),
                        ),
                    );
                }
                self.send_near(
                    eye,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("item.trident.riptide_1", eye, "", false, -1),
                );
                if let Some(c) = self.clients.get_mut(addr) {
                    c.fall_peak = None;
                }
                if survival {
                    self.wear_held(addr, crate::item::Usage::Mine);
                    self.send_inventory(addr);
                }
            }
            return true;
        }
        let from = (eye.0 + dir.0 * 0.5, eye.1 - 0.1, eye.2 + dir.2 * 0.5);
        let Some(id) = self.shoot(
            "minecraft:thrown_trident",
            from,
            (dir.0 * 2.5, dir.1 * 2.5, dir.2 * 2.5),
            8.0,
            0.1,
            0.0,
            None,
            "un trident",
        ) else {
            return true;
        };
        // L'objet part avec le trident (un point d'usure, sauf chance de la solidité) ; en
        // créatif il reste en main et rien ne sera à ramasser
        let mut thrown = held;
        thrown.count = 1;
        let spared = self
            .mob_rng
            .below(1 + crate::item::banner::enchants_of(&held).level(UNBREAKING) as u32)
            != 0;
        if !spared && !crate::item::label::unbreakable(held.label) {
            thrown.damage = thrown.damage.saturating_add(1);
        }
        if let Some(s) = self.shots.get_mut(&id) {
            s.archer = Some(*addr);
            s.trident = survival.then_some(thrown);
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("item.trident.throw", eye, "", false, -1),
        );
        if survival {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
                c.inv_touched = true;
            }
            self.send_inventory(addr);
            self.show_held(addr);
        }
        true
    }

    /// Un trident lancé a touché quelque chose : il attend là d'être ramassé, ou revient à
    /// son lanceur s'il est enchanté de loyauté. En plein orage, la canalisation fait tomber
    /// la foudre sur la créature touchée.
    fn trident_lands(
        &mut self,
        at: (f32, f32, f32),
        stack: Option<inventory::ItemStack>,
        archer: Option<SocketAddr>,
        hit_living: bool,
    ) {
        use crate::item::enchant::{CHANNELING, LOYALTY};
        let sound = if hit_living {
            "item.trident.hit"
        } else {
            "item.trident.hit_ground"
        };
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(sound, at, "", false, -1),
        );
        let Some(stack) = stack else { return };
        let cell = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        if hit_living
            && stack.ench.level(CHANNELING) > 0
            && self.weather.sky == weather::Sky::Thunder
            && self.under_sky(cell)
        {
            self.strike(cell);
        }
        let home = archer
            .and_then(|a| self.clients.get(&a))
            .filter(|c| c.joined && c.dead.is_none())
            .map(|c| c.pos);
        match home {
            Some(pos) if stack.ench.level(LOYALTY) > 0 => {
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("item.trident.return", pos, "", false, -1),
                );
                self.drop_stack((pos.0, pos.1 - 0.5, pos.2), (0.0, 0.0, 0.0), stack, 0);
            }
            _ => {
                self.drop_stack((at.0, at.1 + 0.2, at.2), (0.0, 0.1, 0.0), stack, 10);
            }
        }
    }

    /// Clic avec une potion jetable en main : elle part là où le joueur regarde. Vrai si
    /// l'objet tenu était une potion à lancer.
    pub(super) fn throw_potion(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        let held = c.inv.held();
        let name = self.held_name(c);
        let Some(share) = crate::item::potion::thrown_share(&name) else {
            return false;
        };
        // (le jeu répète le clic tant que le bouton est tenu : une potion par quart de seconde au plus)
        if tick.saturating_sub(c.threw_at) < 5 {
            return true;
        }
        let (eye, yaw, pitch, survival, variant) = (
            c.pos,
            c.yaw.to_radians(),
            c.pitch.to_radians(),
            c.mode.takes_damage(),
            held.meta,
        );
        // Lancée un peu au-dessus du regard, comme dans le jeu
        let dir = (
            -yaw.sin() * pitch.cos(),
            -(pitch - 0.35).sin(),
            yaw.cos() * pitch.cos(),
        );
        // (la force du lancer ne dépend pas de l'angle : 0,5 bloc par tick, comme dans le jeu)
        let length = (dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2)
            .sqrt()
            .max(0.01);
        let dir = (dir.0 / length, dir.1 / length, dir.2 / length);
        let from = (eye.0 + dir.0 * 0.5, eye.1 - 0.1, eye.2 + dir.2 * 0.5);
        // (une persistante garde un quart de sa durée : elle est dessinée comme telle en vol)
        let Some(id) = self.shoot_as(
            "minecraft:splash_potion",
            from,
            (dir.0 * 0.5, dir.1 * 0.5, dir.2 * 0.5),
            0.0,
            0.05,
            0.0,
            None,
            "une potion",
            Some((variant, share <= 0.25)),
        ) else {
            return true;
        };
        if let Some(s) = self.shots.get_mut(&id) {
            s.archer = Some(*addr);
            s.potion = Some((variant, share));
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("throw", eye, "minecraft:player", false, -1),
        );
        if let Some(c) = self.clients.get_mut(addr) {
            c.threw_at = tick;
            if survival {
                c.inv.consume_held();
                c.inv_touched = true;
            }
        }
        if survival {
            self.send_inventory(addr);
            self.show_held(addr);
        }
        true
    }

    /// Clic avec une fiole d'expérience ou une charge de vent en main : elle part. Vrai si
    /// l'objet tenu en est une.
    pub(super) fn throw_item(&mut self, addr: &SocketAddr) -> bool {
        if self.throw_ender_eye(addr) {
            return true;
        }
        let tick = self.tick;
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        // (entité du jeu, vitesse en blocs par tick, chute par tick, dégâts au contact, ticks entre deux lancers)
        let (kind, speed, gravity, damage, wait) = match self.held_name(c).as_str() {
            // (pas d'attente pour la fiole : elle s'enchaîne au rythme des clics, comme dans le jeu)
            "experience_bottle" => ("minecraft:xp_bottle", 0.7, 0.07, 0.0, 1),
            "wind_charge" => ("minecraft:wind_charge_projectile", 1.5, 0.0, 1.0, 10),
            // (boule de neige, œuf, perle : même lancer que dans le jeu, 1,5 bloc par tick)
            "snowball" => ("minecraft:snowball", 1.5, 0.03, 0.0, 4),
            "egg" => ("minecraft:egg", 1.5, 0.03, 0.0, 4),
            // (une seconde entre deux perles : le voile d'attente du jeu ; chute de 0,025 par
            // tick et aucun freinage dans l'air, comme la fiche ender_pearl du jeu : voir
            // `inertia`)
            "ender_pearl" => ("minecraft:ender_pearl", 1.5, PEARL_GRAVITY, 0.0, 20),
            _ => return false,
        };
        // (le jeu répète le clic tant que le bouton est tenu)
        // (un quart de marge sur les longs délais : le voile du jeu se compte chez le joueur
        // et peut finir un peu avant le compte du serveur)
        if tick.saturating_sub(c.threw_at) < wait - wait / 4 {
            return true;
        }
        let (eye, yaw, pitch, survival) = (
            c.pos,
            c.yaw.to_radians(),
            c.pitch.to_radians(),
            c.mode.takes_damage(),
        );
        // La fiole part un peu au-dessus du regard, le reste droit devant
        let lift = if kind.contains("xp_bottle") {
            0.35
        } else {
            0.0
        };
        let dir = (
            -yaw.sin() * pitch.cos(),
            -(pitch - lift).sin(),
            yaw.cos() * pitch.cos(),
        );
        let length = (dir.0 * dir.0 + dir.1 * dir.1 + dir.2 * dir.2)
            .sqrt()
            .max(0.01);
        let dir = (dir.0 / length, dir.1 / length, dir.2 / length);
        let from = (eye.0 + dir.0 * 0.5, eye.1 - 0.1, eye.2 + dir.2 * 0.5);
        // Collé à un mur, le point de départ (un demi-bloc devant les yeux) tombait dans le
        // mur : la perle repartait de là et posait son lanceur sur le mur ou derrière. Elle
        // part alors des yeux mêmes.
        let start = (eye.0, eye.1 - 0.1, eye.2);
        let from = if self.shot_blocked(
            from.0.floor() as i32,
            from.1.floor() as i32,
            from.2.floor() as i32,
        ) || slips_between(start, from, &|x, y, z| self.shot_blocked(x, y, z))
        {
            start
        } else {
            from
        };
        let Some(id) = self.shoot(
            kind,
            from,
            (dir.0 * speed, dir.1 * speed, dir.2 * speed),
            damage,
            gravity,
            0.0,
            None,
            "une charge de vent",
        ) else {
            return true;
        };
        // (la perle prise du sac : rendue si sa téléportation est refusée)
        let refund = (survival && kind.ends_with(":ender_pearl"))
            .then(|| self.clients.get(addr).map(|c| c.inv.held()))
            .flatten()
            .filter(|h| !h.is_empty())
            .map(|mut h| {
                h.count = 1;
                h
            });
        if let Some(s) = self.shots.get_mut(&id) {
            s.archer = Some(*addr);
            s.refund = refund;
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("throw", eye, "minecraft:player", false, -1),
        );
        // Le voile d'attente du jeu sur l'objet, le temps du délai (perle, charge de vent)
        let family = if kind.contains("ender_pearl") {
            "ender_pearl"
        } else if kind.contains("wind_charge") {
            "wind_charge"
        } else {
            ""
        };
        if !family.is_empty()
            && !self
                .refused_extras
                .contains(&bedrock::ID_PLAYER_START_ITEM_COOLDOWN)
        {
            self.send(
                addr,
                bedrock::ID_PLAYER_START_ITEM_COOLDOWN,
                &bedrock::item_cooldown(family, wait as i32),
            );
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.threw_at = tick;
            if survival {
                c.inv.consume_held();
                c.inv_touched = true;
            }
        }
        if survival {
            self.send_inventory(addr);
            self.show_held(addr);
        }
        true
    }

    /// Clic dans le vide avec un œil de l'Ender : dans le monde normal, il s'envole vers le
    /// fort le plus proche, puis retombe (quatre fois sur cinq) ou se brise. Vrai si l'objet
    /// tenu en était un.
    fn throw_ender_eye(&mut self, addr: &SocketAddr) -> bool {
        let tick = self.tick;
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        if self.held_name(c) != "ender_eye" {
            return false;
        }
        if tick.saturating_sub(c.threw_at) < 5 {
            return true;
        }
        let (eye, survival) = (c.pos, c.mode.takes_damage());
        let Some(v) = self.world.generator().vanilla() else {
            return true;
        };
        let Some((x, y, z)) = crate::world::structures::locate(
            v,
            crate::world::structures::Target::Stronghold,
            eye.0.floor() as i32,
            eye.2.floor() as i32,
        ) else {
            return true;
        };
        let from = (eye.0, eye.1 - 0.2, eye.2);
        let Some(id) = self.shoot(
            "minecraft:eye_of_ender_signal",
            from,
            (0.0, 0.0, 0.0),
            0.0,
            0.0,
            0.0,
            None,
            "un œil de l'Ender",
        ) else {
            return true;
        };
        if let Some(s) = self.shots.get_mut(&id) {
            s.eye = Some(eye_goal(from, (x as f32 + 0.5, y as f32, z as f32 + 0.5)));
            s.archer = Some(*addr);
        }
        self.send_near(
            eye,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("throw", eye, "minecraft:player", false, -1),
        );
        if let Some(c) = self.clients.get_mut(addr) {
            c.threw_at = tick;
            if survival {
                c.inv.consume_held();
                c.inv_touched = true;
            }
        }
        if survival {
            self.send_inventory(addr);
            self.show_held(addr);
        }
        true
    }

    /// Un tick de vol d'un œil de l'Ender : il file vers son but, puis tombe ou se brise.
    fn eye_flies(&mut self, id: i64) {
        let Some(s) = self.shots.get_mut(&id) else {
            return;
        };
        let (Some(goal), pos, age) = (s.eye, s.pos, s.age) else {
            return;
        };
        if age >= EYE_FLIGHT {
            self.end_shot(id);
            if self.mob_rng.below(5) == 0 {
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("glass", pos, "", false, -1),
                );
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_EVENT,
                    &bedrock::level_event(bedrock::LEVEL_EVENT_PARTICLE_SPLASH, pos, 0x20_80_60),
                );
            } else if let Some(item) = self.item_id("ender_eye") {
                self.drop_item(pos, (0.0, 0.0, 0.0), item, 1, 0);
            }
            return;
        }
        let (dx, dy, dz) = (goal.0 - pos.0, goal.1 - pos.1, goal.2 - pos.2);
        let flat = (dx * dx + dz * dz).sqrt();
        let step = if flat > EYE_SPEED {
            EYE_SPEED / flat
        } else {
            1.0
        };
        let next = (
            pos.0 + dx * step,
            pos.1 + dy.clamp(-0.12, 0.12),
            pos.2 + dz * step,
        );
        s.pos = next;
        s.vel = (dx * step, dy.clamp(-0.12, 0.12), dz * step);
        let packet = bedrock::move_actor_absolute(id, next, 0.0, 0.0, 0.0, false);
        self.send_near(next, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
    }

    /// La rafale d'une charge de vent : les joueurs à moins de 2,5 blocs sont repoussés (vers
    /// le haut surtout pour qui la lance à ses pieds : le saut à la charge de vent).
    fn wind_burst(&mut self, at: (f32, f32, f32), archer: Option<SocketAddr>) {
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("wind_charge.burst", at, "", false, -1),
        );
        // (le souffle : la particule du jeu)
        if !self
            .refused_extras
            .contains(&bedrock::ID_SPAWN_PARTICLE_EFFECT)
        {
            let dim = self.world.generator().kind.dimension() as u8;
            self.send_near(
                at,
                bedrock::ID_SPAWN_PARTICLE_EFFECT,
                &bedrock::spawn_particle_effect(dim, at, "minecraft:wind_explosion_emitter"),
            );
        }
        self.vibrations
            .push((at, archer.map(mobs::Prey::Player), 30));
        if self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
            return;
        }
        let pushed: Vec<(SocketAddr, i64, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.dead.is_none() && !c.mode.is_spectator())
            .filter_map(|(a, c)| {
                // (du centre du corps du joueur ; `pos` est à la hauteur de ses yeux)
                let (dx, dy, dz) = (c.pos.0 - at.0, c.pos.1 - 0.8 - at.1, c.pos.2 - at.2);
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                (d < 2.5).then(|| {
                    let d = d.max(0.2);
                    let force = 1.2 * (1.0 - d / 2.5).max(0.35);
                    (
                        *a,
                        c.id,
                        (
                            dx / d * force,
                            (dy / d * force).max(0.0) + 0.55 * force,
                            dz / d * force,
                        ),
                    )
                })
            })
            .collect();
        for (addr, id, motion) in pushed {
            self.send(
                &addr,
                bedrock::ID_SET_ACTOR_MOTION,
                &bedrock::set_actor_motion(id, motion),
            );
            // (la chute qui suit un saut à la charge de vent ne compte que depuis son sommet)
            if let Some(c) = self.clients.get_mut(&addr) {
                c.fall_peak = None;
            }
        }
    }

    /// Une potion lancée se brise : ses effets touchent les joueurs à moins de quatre blocs,
    /// d'autant plus longtemps qu'ils sont près (en entier pour celui qu'elle a frappé).
    fn splash(
        &mut self,
        at: (f32, f32, f32),
        variant: u16,
        share: f32,
        direct: Option<SocketAddr>,
        owner: Option<i64>,
    ) {
        self.send_near(
            at,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(
                bedrock::LEVEL_EVENT_PARTICLE_SPLASH,
                at,
                crate::item::potion::potion_color(variant),
            ),
        );
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("glass", at, "", false, -1),
        );
        let doses = crate::item::potion::potion_effects(variant);
        if doses.is_empty() {
            return;
        }
        let near: Vec<(SocketAddr, f32)> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator()
            })
            .filter_map(|(a, c)| {
                let d = ((c.pos.0 - at.0).powi(2)
                    + (c.pos.1 - EYE + 0.9 - at.1).powi(2)
                    + (c.pos.2 - at.2).powi(2))
                .sqrt();
                let strength = if Some(*a) == direct {
                    1.0
                } else {
                    1.0 - d / 4.0
                };
                (strength > 0.0).then_some((*a, strength))
            })
            .collect();
        for (addr, strength) in near {
            for (effect, level, ticks) in doses {
                if *ticks <= 1 {
                    // Soin et dégâts instantanés : comme dans le jeu, leur force baisse avec la
                    // distance (jusqu'à 4 blocs), au lieu de ne rien faire au-delà de 2 blocs
                    let lvl = (*level).clamp(0, 5);
                    if *effect == super::effects::INSTANT_HEALTH {
                        let soin = (strength * (4i32 << lvl) as f32).round();
                        if soin >= 1.0 {
                            self.heal(&addr, soin);
                        }
                    } else if *effect == super::effects::INSTANT_DAMAGE {
                        let coup = (strength * (6i32 << lvl) as f32).round();
                        if coup >= 1.0 {
                            self.hurt(&addr, coup, Cause::Magic);
                        }
                    } else if strength >= 0.5 {
                        // Les autres instantanés agissent à partir d'une demi-portée
                        self.give_effect(&addr, *effect, *level, 1, true);
                    }
                } else {
                    let ticks = (*ticks as f32 * share * strength) as u64;
                    if ticks >= 20 {
                        self.give_effect(&addr, *effect, *level, ticks, true);
                    }
                }
            }
        }
        // Les créatures : soin, dégâts, poison, flétrissement, régénération
        self.potion_on_mobs(at, 4.0, variant, share, owner);
        // Faiblesse sur un zombie villageois : une pomme d'or peut alors le guérir
        if let Some((_, _, ticks)) = doses.iter().find(|d| d.0 == super::effects::WEAKNESS) {
            let ticks = (*ticks as f32 * share) as u32;
            for m in self.mobs.values_mut() {
                if m.species == mobs::Species::ZombieVillager
                    && m.dead.is_none()
                    && (m.pos.0 - at.0).powi(2)
                        + (m.pos.1 - at.1).powi(2)
                        + (m.pos.2 - at.2).powi(2)
                        < 16.0
                {
                    m.ext.timer = m.ext.timer.max(ticks);
                }
            }
        }
        // Potion persistante : elle laisse un nuage pendant trente secondes
        if share <= 0.25 && self.clouds.len() < 64 {
            self.clouds.push((at, variant, self.tick + 600, owner));
        }
    }

    /// Un joueur frappe une boule de feu : elle repart là où il regarde, et c'est désormais
    /// la sienne (elle peut tuer le ghast qui l'a crachée). Vrai si c'en était une.
    pub(super) fn deflect(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && !c.mode.is_spectator())
        else {
            return false;
        };
        let (yaw, pitch) = (c.yaw.to_radians(), c.pitch.to_radians());
        let Some(s) = self
            .shots
            .get_mut(&id)
            .filter(|s| s.kind.contains("fireball"))
        else {
            return false;
        };
        let speed = (s.vel.0 * s.vel.0 + s.vel.1 * s.vel.1 + s.vel.2 * s.vel.2)
            .sqrt()
            .max(0.9);
        s.vel = (
            -yaw.sin() * pitch.cos() * speed,
            -pitch.sin() * speed,
            yaw.cos() * pitch.cos() * speed,
        );
        s.owner = None;
        s.archer = Some(*addr);
        s.age = 0;
        true
    }

    /// Fait voler les projectiles d'un tick.
    /// Ce qu'une potion fait aux créatures autour de `at` (rayon en blocs) : soin et dégâts
    /// instantanés (inversés pour les morts-vivants), poison, flétrissement, régénération.
    /// `share` : part de la durée (1 pour une potion bue, 0,75 jetée, 0,25 en nuage).
    fn potion_on_mobs(
        &mut self,
        at: (f32, f32, f32),
        radius: f32,
        variant: u16,
        share: f32,
        owner: Option<i64>,
    ) {
        use super::effects::{INSTANT_DAMAGE, INSTANT_HEALTH, POISON, REGENERATION, WITHER};
        let tick = self.tick;
        let doses = crate::item::potion::potion_effects(variant);
        let near: Vec<(i64, f32, bool)> = self
            .mobs
            .values()
            .filter(|m| m.dead.is_none() && Some(m.id) != owner)
            .filter_map(|m| {
                let d = ((m.pos.0 - at.0).powi(2)
                    + (m.pos.1 - at.1).powi(2)
                    + (m.pos.2 - at.2).powi(2))
                .sqrt();
                (d < radius).then_some((m.id, 1.0 - d / radius, m.species.undead()))
            })
            .collect();
        for (id, strength, undead) in near {
            for (effect, level, ticks) in doses {
                let level = (*level).min(5);
                match *effect {
                    // (soin : il blesse les morts-vivants ; dégâts : ils les soignent)
                    e if (e == INSTANT_HEALTH) != undead
                        && (e == INSTANT_HEALTH || e == INSTANT_DAMAGE) =>
                    {
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.health = (m.health + (4i32 << level) as f32 * strength.max(0.5))
                                .min(m.max_health);
                        }
                    }
                    e if e == INSTANT_HEALTH || e == INSTANT_DAMAGE => {
                        if strength >= 0.5 {
                            self.hit_mob(
                                id,
                                at,
                                (6i32 << level) as f32,
                                mobs::Attacker::Mob(owner.unwrap_or(id)),
                            );
                        }
                    }
                    e if e == POISON || e == WITHER || e == REGENERATION => {
                        // (les morts-vivants ne craignent pas le poison)
                        let lasts = (*ticks as f32 * share * strength) as u64;
                        if lasts >= 20 && !(undead && e != WITHER) {
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.fx.retain(|f| f.0 != e);
                                m.fx.push((e, level as u8, tick + lasts));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Une fois par seconde : les effets en cours sur les créatures, et les nuages laissés
    /// par les potions persistantes.
    pub(super) fn potions_tick(&mut self) {
        use super::effects::{POISON, REGENERATION, WITHER};
        let tick = self.tick;
        if !tick.is_multiple_of(20) {
            return;
        }
        let sick: Vec<(i64, (f32, f32, f32), Vec<(i32, u8, u64)>)> = self
            .mobs
            .values()
            .filter(|m| !m.fx.is_empty() && m.dead.is_none())
            .map(|m| (m.id, m.pos, m.fx.clone()))
            .collect();
        for (id, pos, fx) in sick {
            for (effect, level, _) in fx.iter().filter(|f| f.2 > tick) {
                match *effect {
                    // (le poison laisse un demi-cœur, le flétrissement tue)
                    e if e == POISON || e == WITHER => {
                        let alive = self.mobs.get(&id).map(|m| m.health).unwrap_or(0.0);
                        if e == WITHER || alive > 1.0 {
                            self.hit_mob(
                                id,
                                pos,
                                if e == POISON {
                                    (alive - 1.0).min(1.0 + *level as f32)
                                } else {
                                    1.0
                                },
                                mobs::Attacker::Mob(id),
                            );
                        }
                    }
                    e if e == REGENERATION => {
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.health = (m.health + 1.0 + *level as f32).min(m.max_health);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(m) = self.mobs.get_mut(&id) {
                m.fx.retain(|f| f.2 > tick);
            }
        }
        // Nuages : trente secondes, trois blocs de rayon ; un quart de la durée de la potion
        // à qui s'y trouve, redonné chaque seconde tant qu'il y reste
        if self.clouds.is_empty() {
            return;
        }
        self.clouds.retain(|c| c.2 > tick);
        for (at, variant, _, owner) in self.clouds.clone() {
            self.send_near(
                at,
                bedrock::ID_LEVEL_EVENT,
                &bedrock::level_event(
                    bedrock::LEVEL_EVENT_PARTICLE_SPLASH,
                    at,
                    crate::item::potion::potion_color(variant),
                ),
            );
            let inside: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined
                        && c.stage == Stage::InGame
                        && c.dead.is_none()
                        && !c.mode.is_spectator()
                })
                .filter(|(_, c)| {
                    (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 9.0
                        && (c.pos.1 - EYE - at.1).abs() < 1.5
                })
                .map(|(a, _)| *a)
                .collect();
            for addr in inside {
                for (effect, level, ticks) in crate::item::potion::potion_effects(variant) {
                    let lasts = if *ticks <= 1 { 1 } else { (*ticks / 4).max(20) };
                    self.give_effect(&addr, *effect, *level, lasts as u64, true);
                }
            }
            self.potion_on_mobs(at, 3.0, variant, 0.25, owner);
        }
    }

    pub(super) fn shots_tick(&mut self) {
        if self.shots.is_empty() {
            return;
        }
        let ids: Vec<i64> = self.shots.keys().copied().collect();
        // Qui se trouve où (cases de deux blocs) : un projectile ne regarde que ses voisins,
        // pas les mille joueurs et les milliers de créatures du serveur
        let crowd = self.crowd();
        let players: HashMap<i64, SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.dead.is_none() && c.mode.takes_damage())
            .map(|(a, c)| (c.id, *a))
            .collect();
        for id in ids {
            let Some(s) = self.shots.get_mut(&id) else {
                continue;
            };
            s.age += 1;
            if s.eye.is_some() {
                self.eye_flies(id);
                continue;
            }
            let (from, vel, owner, archer, age) = (s.pos, s.vel, s.owner, s.archer, s.age);
            if age > SHOT_LIFE
                || !self
                    .world
                    .is_ready((from.0.floor() as i32) >> 4, (from.2.floor() as i32) >> 4)
            {
                // (un trident qui se perd revient à son lanceur plutôt que de disparaître)
                let lost = self
                    .shots
                    .get(&id)
                    .and_then(|s| s.trident.map(|t| (t, s.archer)));
                // (une perle qui sort du terrain chargé ne pose personne : elle est rendue)
                let pearl = self
                    .shots
                    .get(&id)
                    .filter(|s| s.kind.ends_with(":ender_pearl"))
                    .and_then(|s| s.archer.zip(s.refund));
                self.end_shot(id);
                if let Some((addr, stack)) = pearl {
                    self.refund_pearl(&addr, Some(stack));
                }
                // (lanceur parti : il reste là où il s'est perdu, au lieu de disparaître)
                if let Some((stack, home)) = lost.map(|(t, a)| {
                    (
                        t,
                        a.and_then(|a| self.clients.get(&a))
                            .filter(|c| c.joined && c.dead.is_none())
                            .map(|c| (c.pos.0, c.pos.1 - 0.5, c.pos.2)),
                    )
                }) {
                    let pos = home.unwrap_or(from);
                    self.drop_stack(pos, (0.0, 0.0, 0.0), stack, 0);
                }
                continue;
            }
            // Balle de shulker : elle s'oriente vers sa cible à chaque tick, sans aller plus vite
            let vel = match self
                .shots
                .get(&id)
                .and_then(|s| s.homing)
                .and_then(|a| self.clients.get(&a))
                .filter(|c| c.joined && c.dead.is_none())
                .map(|c| (c.pos.0, c.pos.1 - EYE + 0.9, c.pos.2))
            {
                Some(goal) => {
                    let (dx, dy, dz) = (goal.0 - from.0, goal.1 - from.1, goal.2 - from.2);
                    let d = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
                    const PACE: f32 = 0.3;
                    let want = (dx / d * PACE, dy / d * PACE, dz / d * PACE);
                    let steered = (
                        vel.0 + (want.0 - vel.0) * 0.2,
                        vel.1 + (want.1 - vel.1) * 0.2,
                        vel.2 + (want.2 - vel.2) * 0.2,
                    );
                    if let Some(s) = self.shots.get_mut(&id) {
                        s.vel = steered;
                    }
                    steered
                }
                None => vel,
            };
            // Par petits pas, pour ne pas traverser un mur ou une créature d'un bond
            let speed = (vel.0 * vel.0 + vel.1 * vel.1 + vel.2 * vel.2).sqrt();
            let steps = (speed / 0.4).ceil().max(1.0) as i32;
            let mut hit = None;
            let mut pos = from;
            let mut free = from;
            for _ in 0..steps {
                free = pos;
                pos = (
                    pos.0 + vel.0 / steps as f32,
                    pos.1 + vel.1 / steps as f32,
                    pos.2 + vel.2 / steps as f32,
                );
                if let Some(target) = self.shot_touches(pos, owner, archer, &crowd, &players) {
                    hit = Some(target);
                    break;
                }
                // (en biais entre deux blocs qui se touchent par une arête ou un coin : le
                // projectile a une épaisseur, il ne passe pas par cette fente sans largeur)
                if slips_between(free, pos, &|x, y, z| self.shot_blocked(x, y, z)) {
                    hit = Some(Touched::Block);
                    break;
                }
            }
            if let Some(target) = hit {
                if let Some(s) = self.shots.get_mut(&id) {
                    s.free = free;
                }
                self.shot_lands(id, pos, target);
                continue;
            }
            let Some(s) = self.shots.get_mut(&id) else {
                continue;
            };
            s.pos = pos;
            if s.homing.is_none() {
                let keep = inertia(&s.kind);
                s.vel = (s.vel.0 * keep, s.vel.1 * keep - s.gravity, s.vel.2 * keep);
            }
            let (yaw, pitch) = heading(s.vel);
            let packet = bedrock::move_actor_absolute(id, pos, pitch, yaw, yaw, false);
            // (le trident et la perle : leur vitesse avec leur position, pour que le jeu
            // prolonge entre deux positions la même course que le serveur)
            let motion = (s.kind.contains("thrown_trident") || s.kind.ends_with(":ender_pearl"))
                .then(|| bedrock::set_actor_motion(id, s.vel));
            // (au-delà de 200 joueurs, une position sur deux)
            if self.clients.len() > 200 && !(self.tick.wrapping_add(id as u64)).is_multiple_of(2) {
                continue;
            }
            self.send_near(pos, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
            // (le trident : sa vitesse avec sa position, le jeu ne le déplace pas sur la position seule)
            if let Some(motion) =
                motion.filter(|_| !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION))
            {
                self.send_near(pos, bedrock::ID_SET_ACTOR_MOTION, &motion);
            }
        }
    }

    /// Ce que le projectile touche à cet endroit : un joueur, une créature, ou un bloc plein.
    #[allow(clippy::type_complexity)]
    fn shot_touches(
        &self,
        p: (f32, f32, f32),
        owner: Option<i64>,
        archer: Option<SocketAddr>,
        crowd: &HashMap<(i32, i32), Vec<(i64, (f32, f32, f32), f32, f32)>>,
        players: &HashMap<i64, SocketAddr>,
    ) -> Option<Touched> {
        let reach = 0.3;
        let (cx, cz) = ((p.0 / 2.0).floor() as i32, (p.2 / 2.0).floor() as i32);
        // (les cases voisines aussi : la plus grosse créature, le ghast, déborde de deux blocs)
        for dx in -2..=2 {
            for dz in -2..=2 {
                let Some(bodies) = crowd.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for (id, feet, w, h) in bodies {
                    if (feet.0 - p.0).abs() >= w / 2.0 + reach
                        || (feet.2 - p.2).abs() >= w / 2.0 + reach
                        || p.1 <= feet.1 - reach
                        || p.1 >= feet.1 + h + reach
                    {
                        continue;
                    }
                    match players.get(id) {
                        Some(addr) if Some(*addr) != archer => return Some(Touched::Player(*addr)),
                        Some(_) => {}
                        // (ni joueur vulnérable ni créature : un joueur en créatif, que le projectile traverse)
                        None if self.mobs.contains_key(id) && Some(*id) != owner => {
                            return Some(Touched::Mob(*id))
                        }
                        None => {}
                    }
                }
            }
        }
        let (x, y, z) = (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
        if !self.shot_blocked(x, y, z) {
            return None;
        }
        // (un bloc bas — tapis, dalle, trappe fermée — ne s'arrête qu'à sa hauteur : la flèche
        // se plante dedans, pas dans l'air au-dessus)
        match self.low_top(self.world.get(x, y, z)) {
            Some(top) if crate::world::World::in_bounds(y) => {
                (p.1 - y as f32 <= top).then_some(Touched::Block)
            }
            _ => Some(Touched::Block),
        }
    }

    /// Ce bloc arrête-t-il un projectile (et le corps d'un joueur qu'une perle y poserait) ?
    /// Sous le monde : oui ; au-dessus : non.
    fn shot_blocked(&self, x: i32, y: i32, z: i32) -> bool {
        if !crate::world::World::in_bounds(y) {
            return y < crate::world::MIN_Y;
        }
        let state = self.world.get(x, y, z);
        state != self.world.generator().blocks.water
            && !self.npc_passable(state)
            && !self.no_collision(state)
    }

    /// Le projectile a touché : dégâts, explosion, puis il disparaît.
    fn shot_lands(&mut self, id: i64, at: (f32, f32, f32), target: Touched) {
        let Some(s) = self.shots.get(&id) else { return };
        let (kind, damage, power, owner, cause, vel, archer, potion, flame, punch, trident) = (
            s.kind.clone(),
            s.damage,
            s.power,
            s.owner,
            s.cause,
            s.vel,
            s.archer,
            s.potion,
            s.flame,
            s.punch,
            s.trident,
        );
        let (homing, tipped, free, refund) = (s.homing.is_some(), s.tipped, s.free, s.refund);
        // Le breeze ne se laisse pas toucher par les projectiles (sauf les charges de vent)
        if let Touched::Mob(m) = target {
            if !kind.contains("wind_charge")
                && self
                    .mobs
                    .get(&m)
                    .map(|x| x.species == mobs::Species::Breeze)
                    .unwrap_or(false)
            {
                if let Some(s) = self.shots.get_mut(&id) {
                    s.vel = (-vel.0 * 0.5, vel.1.abs() * 0.5, -vel.2 * 0.5);
                    s.pos = (at.0 - vel.0, at.1, at.2 - vel.2);
                }
                return;
            }
        }
        // Empalement : 2,5 de plus par niveau contre ce qui est dans l'eau ou sous la pluie
        let damage = match (&trident, &target) {
            (Some(t), Touched::Player(_) | Touched::Mob(_))
                if t.ench.level(crate::item::enchant::IMPALING) > 0 =>
            {
                let cell = (
                    at.0.floor() as i32,
                    at.1.floor() as i32,
                    at.2.floor() as i32,
                );
                let wet = (crate::world::World::in_bounds(cell.1)
                    && self.is_water(self.world.get(cell.0, cell.1, cell.2)))
                    || self.rained_on(cell);
                damage
                    + if wet {
                        2.5 * t.ench.level(crate::item::enchant::IMPALING) as f32
                    } else {
                        0.0
                    }
            }
            _ => damage,
        };
        if self.plugins.listens("ProjectileHitEvent") {
            let mut fields = vec![
                ("projectile", Json::Str(kind.clone())),
                ("x", Json::Num(at.0 as f64)),
                ("y", Json::Num(at.1 as f64)),
                ("z", Json::Num(at.2 as f64)),
                (
                    "target",
                    Json::Str(
                        match target {
                            Touched::Player(_) => "player",
                            Touched::Mob(_) => "creature",
                            Touched::Block => "block",
                        }
                        .into(),
                    ),
                ),
            ];
            match target {
                Touched::Player(a) => fields.push(("player", self.name_json(&a))),
                Touched::Mob(m) => fields.push(("entity", self.mob_json(m))),
                Touched::Block => {}
            }
            let out = self.fire("ProjectileHitEvent", fields);
            if cancelled(&out) {
                self.end_shot(id);
                // (un trident n'est pas perdu pour autant : il tombe là, à ramasser)
                if let Some(stack) = trident {
                    self.drop_stack((at.0, at.1 + 0.2, at.2), (0.0, 0.1, 0.0), stack, 10);
                }
                return;
            }
        }
        self.end_shot(id);
        // (un projectile qui retombe fait du bruit : les wardens l'entendent, et en veulent au tireur)
        self.vibrations
            .push((at, archer.map(mobs::Prey::Player), 10));
        if let Some((variant, share)) = potion {
            let direct = match target {
                Touched::Player(a) => Some(a),
                _ => None,
            };
            return self.splash(at, variant, share, direct, owner);
        }
        // Souffle du dragon : un nuage qui blesse au sol
        if kind.contains("dragon_fireball") {
            self.dragon_breath(at);
            return;
        }
        if power > 0.0 {
            // (le crâne du Wither flétrit qui le reçoit en plein)
            if let (Touched::Player(a), Some((effect, level, ticks))) = (target, tipped) {
                self.give_effect(&a, effect, level, ticks, true);
            }
            self.explode(at, power, owner, cause);
            return;
        }
        // Fiole d'expérience : elle se brise et lâche de 3 à 11 points
        if kind.contains("xp_bottle") {
            self.send_near(
                at,
                bedrock::ID_LEVEL_EVENT,
                &bedrock::level_event(bedrock::LEVEL_EVENT_PARTICLE_SPLASH, at, 0x38_5d_c6),
            );
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("glass", at, "", false, -1),
            );
            let points = self.xp_between(3, 11);
            self.drop_xp((at.0, at.1 + 0.2, at.2), points);
            return;
        }
        // Perle de l'Ender : celui qui l'a lancée arrive là où elle tombe
        if kind.ends_with(":ender_pearl") {
            return self.pearl_lands(at, free, archer, refund);
        }
        // Boule de neige et œuf : aucun dégât (sauf au blaze, qui craint la neige), mais le
        // coup se sent — la créature réagit, le joueur est un peu repoussé
        if kind.ends_with(":snowball") || kind.ends_with(":egg") {
            let from = (at.0 - vel.0, at.1, at.2 - vel.2);
            match target {
                Touched::Player(a) => {
                    let (pid, fair) = self
                        .clients
                        .get(&a)
                        .map(|c| (c.id, c.mode.takes_damage()))
                        .unwrap_or((-1, false));
                    let flat = (vel.0 * vel.0 + vel.2 * vel.2).sqrt().max(0.01);
                    if fair
                        && self.cfg.vanilla.pvp
                        && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
                    {
                        self.send(
                            &a,
                            bedrock::ID_SET_ACTOR_MOTION,
                            &bedrock::set_actor_motion(
                                pid,
                                (vel.0 / flat * 0.3, 0.25, vel.2 / flat * 0.3),
                            ),
                        );
                    }
                }
                Touched::Mob(m) => {
                    let snow_on_blaze = kind.ends_with(":snowball")
                        && self
                            .mobs
                            .get(&m)
                            .map(|x| x.species == mobs::Species::Blaze)
                            .unwrap_or(false);
                    self.hit_mob(
                        m,
                        from,
                        if snow_on_blaze { 3.0 } else { 0.0 },
                        archer
                            .map(Attacker::Player)
                            .unwrap_or(Attacker::Mob(owner.unwrap_or(m))),
                    );
                }
                Touched::Block => {}
            }
            // Elle se brise en éclats (six particules, comme le jeu) : neige ou débris d'œuf
            let burst = if kind.ends_with(":snowball") {
                Some((bedrock::LEVEL_EVENT_PARTICLE_SNOWBALL_POOF, 0))
            } else {
                self.item_id("egg")
                    .map(|id| (bedrock::LEVEL_EVENT_PARTICLE_ITEM_BREAK, (id as i32) << 16))
            };
            if let Some((event, data)) = burst {
                let body = bedrock::level_event(event, at, data);
                for _ in 0..6 {
                    self.send_near(at, bedrock::ID_LEVEL_EVENT, &body);
                }
            }
            if kind.ends_with(":egg") {
                // L'œuf se brise ; une fois sur huit il en sort un poussin (rarement quatre)
                if self.mob_rng.below(8) == 0 {
                    let chicks = if self.mob_rng.below(32) == 0 { 4 } else { 1 };
                    for _ in 0..chicks {
                        self.hatch_chick((at.0 - vel.0 * 0.2, at.1 + 0.1, at.2 - vel.2 * 0.2));
                    }
                }
            }
            return;
        }
        // Charge de vent : une rafale qui repousse ce qui est autour, sans rien casser
        if kind.contains("wind_charge") {
            self.wind_burst(at, archer);
        }
        // Cible touchée : un signal de redstone
        if matches!(target, Touched::Block) {
            let cell = (
                at.0.floor() as i32,
                at.1.floor() as i32,
                at.2.floor() as i32,
            );
            let long = kind.contains("arrow") || kind.contains("trident");
            self.hit_target(cell, at, vel, long);
            // Règle projectilesCanBreakBlocks : flèches et tridents cassent les pots décorés et
            // les fleurs de chorus ; le trident, aussi les pointes de spéléothème
            if long && self.rule_on("projectilesCanBreakBlocks") {
                self.shot_breaks(cell, kind.contains("trident"));
            }
        }
        if kind.contains("thrown_trident") {
            self.trident_lands(at, trident, archer, !matches!(target, Touched::Block));
        }
        // (le bruit de la flèche qui se plante : pour les flèches seulement)
        if kind.contains("arrow") {
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("bow.hit", at, "", false, -1),
            );
        }
        match target {
            Touched::Player(a) if damage > 0.0 => {
                let pid = self.clients.get(&a).map(|c| c.id).unwrap_or(-1);
                // (tirée par un joueur : c'est lui que nomme le message de mort)
                let by = archer
                    .and_then(|s| self.clients.get(&s))
                    .and_then(|c| c.name.clone());
                self.hurt_by = 1;
                self.hurt_kind = if kind.contains("fireball") {
                    "death.fireball"
                } else if kind.contains("trident") {
                    "death.trident"
                } else if kind.contains("arrow") {
                    "death.arrow"
                } else {
                    "death.thrown"
                };
                // (il vient de là d'où il volait : un bouclier levé de ce côté l'arrête)
                self.hurt_from(
                    &a,
                    damage,
                    by.map(Cause::Player).unwrap_or(Cause::Mob(cause)),
                    (at.0 - vel.0 * 4.0, at.1, at.2 - vel.2 * 4.0),
                );
                self.hurt_by = 0;
                self.hurt_kind = "";
                let parried = self.hurt_blocked;
                // Balle de shulker : dix secondes de lévitation ; flèche du desséché : faiblesse ;
                // crâne du Wither : flétrissement
                if homing && !parried {
                    self.give_effect(&a, super::effects::LEVITATION, 0, 200, true);
                }
                if let Some((effect, level, ticks)) = tipped.filter(|_| !parried) {
                    self.give_effect(&a, effect, level, ticks, true);
                }
                // La petite boule de feu du blaze enflamme sa cible cinq secondes, la flèche enflammée aussi
                if (kind.contains("small_fireball") || flame) && !parried {
                    self.ignite(&a, 100);
                }
                // La flèche pousse un peu dans son sens
                let flat = (vel.0 * vel.0 + vel.2 * vel.2).sqrt().max(0.01);
                if !parried && !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                    self.send(
                        &a,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(
                            pid,
                            (
                                vel.0 / flat * (0.3 + punch),
                                0.3,
                                vel.2 / flat * (0.3 + punch),
                            ),
                        ),
                    );
                }
            }
            Touched::Mob(m) if damage > 0.0 => {
                let from = (at.0 - vel.0, at.1, at.2 - vel.2);
                // (l'armure du Wither arrête les flèches)
                self.kin.fight.arrow = kind.contains("arrow");
                self.hit_mob(
                    m,
                    from,
                    damage,
                    archer
                        .map(Attacker::Player)
                        .unwrap_or(Attacker::Mob(owner.unwrap_or(m))),
                );
                self.kin.fight.arrow = false;
                self.boost_knock(m, punch);
                if kind.contains("small_fireball") || flame {
                    self.set_mob_fire(m, self.tick + 100);
                }
            }
            // Contre un bloc, la petite boule de feu y met le feu
            Touched::Block if kind.contains("small_fireball") && self.cfg.mob_griefing => {
                let cell = (
                    (at.0 - vel.0 * 0.3).floor() as i32,
                    (at.1 - vel.1 * 0.3).floor() as i32,
                    (at.2 - vel.2 * 0.3).floor() as i32,
                );
                self.light_fire(cell);
            }
            _ => {}
        }
    }

    /// Un projectile casse le bloc touché, s'il est de ceux qui cèdent (voir
    /// `projectilesCanBreakBlocks`) : il laisse son butin et ce qu'il contenait.
    fn shot_breaks(&mut self, cell: (i32, i32, i32), trident: bool) {
        if !crate::world::World::in_bounds(cell.1) {
            return;
        }
        let state = self.world.get(cell.0, cell.1, cell.2);
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return;
        };
        let fragile = match name.trim_start_matches("minecraft:") {
            "decorated_pot" | "chorus_flower" => true,
            "pointed_dripstone" => trident,
            _ => false,
        };
        if !fragile {
            return;
        }
        let centre = (
            cell.0 as f32 + 0.5,
            cell.1 as f32 + 0.5,
            cell.2 as f32 + 0.5,
        );
        self.send_near(
            centre,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_DESTROY, centre, state as i32),
        );
        for (item, count) in self.natural_drops(state) {
            self.drop_item(centre, (0.0, 0.1, 0.0), item, count, 10);
        }
        if let Some(tile) = self.world.tiles.remove(cell) {
            for (n, (_, item)) in tile
                .inventory()
                .map(|inv| inv.contents())
                .unwrap_or_default()
                .into_iter()
                .enumerate()
            {
                let vel = self.scatter(n as u64, 0.1);
                self.drop_stack(
                    centre,
                    vel,
                    crate::inventory::ItemStack { net_id: 0, ..item },
                    10,
                );
            }
        }
        let air = self.world.air;
        self.change_block(cell, air);
    }

    /// La perle de l'Ender retombe : son lanceur, s'il est toujours en jeu et en vie, arrive
    /// là, avec le bruit de la téléportation au départ et à l'arrivée et cinq points de dégâts
    /// de chute. Une fois sur vingt, une endermite sort de la perle.
    ///
    /// Le lanceur est posé au dernier point que la perle a traversé librement (`free`), là où
    /// son corps tient entier, en reculant dans cette case ou en descendant, jamais en montant
    /// ni dans le bloc touché : une perle ne fait passer ni un mur, ni un plafond. Pas de place
    /// (fente d'un bloc) ou déplacement refusé par un plugin (zone interdite, par
    /// `PlayerMoveEvent`) : pas de téléportation, et la perle (`refund`, prise du sac en survie)
    /// est rendue au lanceur, dans son sac ou à ses pieds s'il est plein. Tombée dans le vide,
    /// elle se perd, comme dans le jeu.
    fn pearl_lands(
        &mut self,
        at: (f32, f32, f32),
        free: (f32, f32, f32),
        archer: Option<SocketAddr>,
        refund: Option<inventory::ItemStack>,
    ) {
        let Some(addr) = archer else { return };
        let Some(old) = self
            .clients
            .get(&addr)
            .filter(|c| c.joined && c.dead.is_none() && c.stage == Stage::InGame)
            .map(|c| c.pos)
        else {
            return;
        };
        // Une perle lancée dans une passerelle de l'End emmène son lanceur de l'autre côté
        let cell = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        if crate::world::World::in_bounds(cell.1)
            && self
                .data
                .as_ref()
                .and_then(|d| d.block_name(self.world.get(cell.0, cell.1, cell.2)))
                == Some("minecraft:end_gateway")
        {
            self.through_gateway(&addr, cell);
            return;
        }
        // (tombée sous le monde : elle s'y perd, comme dans le jeu)
        if at.1 < crate::world::MIN_Y as f32 {
            return;
        }
        let Some(feet) = pearl_feet(free, &|x, y, z| self.shot_blocked(x, y, z)) else {
            return self.refund_pearl(&addr, refund);
        };
        let from = (old.0, old.1 - EYE, old.2);
        if !self.plugins_allow_move(&addr, from, feet) {
            return self.refund_pearl(&addr, refund);
        }
        // (monté sur une créature ou dans un bateau : la perle l'en fait descendre)
        self.dismount(&addr);
        self.send_near(
            old,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_PARTICLE_TELEPORT, old, 0),
        );
        self.send_near(
            old,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("teleport", old, "", false, -1),
        );
        self.teleport(&addr, (feet.0, feet.1 + EYE, feet.2));
        self.send_near(
            feet,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("teleport", feet, "", false, -1),
        );
        self.hurt(&addr, 5.0, Cause::Fall);
        if self.mob_rng.below(20) == 0 {
            self.add_mob(mobs::Species::Endermite, feet);
        }
    }

    /// Rend au lanceur la perle dont la téléportation a été refusée : dans son sac, ou à ses
    /// pieds s'il est plein. Rien en créatif (la perle n'avait pas été prise).
    fn refund_pearl(&mut self, addr: &SocketAddr, refund: Option<inventory::ItemStack>) {
        let Some(stack) = refund else { return };
        self.give_or_drop(addr, stack);
        self.show_held(addr);
    }

    /// Un déplacement que le serveur impose au joueur (perle, fruit de chorus) passe par les
    /// plugins comme un pas : `PlayerMoveEvent` de `from` à `to` (pieds). Faux s'il est
    /// annulé ; le joueur n'a alors pas bougé. Sans cela, une perle entrait dans une zone
    /// interdite (plugin Area) ou en sortait sans que les plugins le voient.
    pub(super) fn plugins_allow_move(
        &mut self,
        addr: &SocketAddr,
        from: (f32, f32, f32),
        to: (f32, f32, f32),
    ) -> bool {
        if !self.plugins.listens("PlayerMoveEvent") {
            return true;
        }
        let at = |p: (f32, f32, f32)| {
            Json::Obj(vec![
                ("x".into(), Json::Num(p.0 as f64)),
                ("y".into(), Json::Num(p.1 as f64)),
                ("z".into(), Json::Num(p.2 as f64)),
            ])
        };
        let out = self.fire(
            "PlayerMoveEvent",
            vec![
                ("player", self.name_json(addr)),
                ("from", at(from)),
                ("to", at(to)),
            ],
        );
        !cancelled(&out)
    }

    /// Les perles de l'Ender encore en vol lancées par ce joueur se perdent : il meurt, ou
    /// quitte ce monde (autre monde, autre serveur, départ). Sans cela, la perle le ramenait
    /// là où elle tombait après sa réapparition, ou à son retour dans le monde.
    pub(super) fn drop_pearls(&mut self, addr: &SocketAddr) {
        let mine: Vec<i64> = self
            .shots
            .iter()
            .filter(|(_, s)| s.archer == Some(*addr) && s.kind.ends_with(":ender_pearl"))
            .map(|(id, _)| *id)
            .collect();
        for id in mine {
            self.end_shot(id);
        }
    }

    /// Retire un projectile, ici et chez les joueurs.
    fn end_shot(&mut self, id: i64) {
        if let Some(s) = self.shots.remove(&id) {
            // (plus large que la portée d'envoi : il a pu voler depuis son apparition)
            let to: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined
                        && (c.pos.0 - s.pos.0).powi(2) + (c.pos.2 - s.pos.2).powi(2) < 128.0 * 128.0
                })
                .map(|(a, _)| *a)
                .collect();
            for a in to {
                self.send(&a, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
            }
        }
    }

    /// Explosion : elle creuse (sauf `mob-griefing=false`), blesse et repousse ce qui est
    /// autour. `power` : 3 pour un creeper, 4 pour de la TNT.
    pub(super) fn explode(
        &mut self,
        at: (f32, f32, f32),
        power: f32,
        owner: Option<i64>,
        cause: &'static str,
    ) {
        self.explode_with(at, power, owner, cause, false);
    }

    /// `tnt` : l'explosion d'une TNT. Elle creuse même avec mobGriefing coupée, et chaque bloc
    /// soufflé laisse son butin, au lieu d'une partie (sauf règle tntExplosionDropDecay).
    pub(super) fn explode_with(
        &mut self,
        at: (f32, f32, f32),
        power: f32,
        owner: Option<i64>,
        cause: &'static str,
        tnt: bool,
    ) {
        let every_drop = tnt && !self.rule_on("tntExplosionDropDecay");
        let mut power = power.clamp(0.1, 16.0);
        if self.plugins.listens("ExplosionEvent") {
            let out = self.fire(
                "ExplosionEvent",
                vec![
                    ("x", Json::Num(at.0 as f64)),
                    ("y", Json::Num(at.1 as f64)),
                    ("z", Json::Num(at.2 as f64)),
                    ("power", Json::Num(power as f64)),
                    ("world", Json::Str(self.realm.clone())),
                ],
            );
            if cancelled(&out) {
                return;
            }
            if let Some(n) = out
                .as_ref()
                .and_then(|v| v.get("power"))
                .and_then(|n| n.as_f64())
            {
                power = (n as f32).clamp(0.1, 16.0);
            }
        }
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("explode", at, "", false, -1),
        );
        self.send_near(
            at,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_PARTICLE_EXPLOSION, at, 0),
        );
        // Les blocs (mobGriefing ne concerne que les créatures : la TNT creuse toujours)
        if self.cfg.mob_griefing || tnt {
            let Some(d) = self.data.clone() else { return };
            let air = self.world.air;
            // Comme dans le jeu : 1352 rayons partent du centre vers la surface d'un cube. Chacun
            // a une force tirée au sort, qui s'use à chaque pas et dans chaque bloc traversé
            // selon sa résistance ; tant qu'il lui en reste, le bloc cède. Un mur solide abrite
            // donc ce qui est derrière lui.
            let mut broken: HashMap<(i32, i32, i32), u32> = HashMap::new();
            let mut known: HashMap<u32, (f32, bool)> = HashMap::new();
            for i in 0..16 {
                for j in 0..16 {
                    for k in 0..16 {
                        if !(i == 0 || i == 15 || j == 0 || j == 15 || k == 0 || k == 15) {
                            continue;
                        }
                        let (dx, dy, dz) = (
                            i as f32 / 15.0 * 2.0 - 1.0,
                            j as f32 / 15.0 * 2.0 - 1.0,
                            k as f32 / 15.0 * 2.0 - 1.0,
                        );
                        let len = (dx * dx + dy * dy + dz * dz).sqrt();
                        let (dx, dy, dz) = (dx / len * 0.3, dy / len * 0.3, dz / len * 0.3);
                        let mut force = power * (0.7 + self.mob_rng.unit() as f32 * 0.6);
                        let (mut x, mut y, mut z) = at;
                        // (un rayon fait trois pas par bloc : le bloc n'est relu que quand il change)
                        let mut last: Option<((i32, i32, i32), u32)> = None;
                        while force > 0.0 {
                            let cell = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                            let state = match last {
                                Some((c, s)) if c == cell => s,
                                _ => {
                                    if !crate::world::World::in_bounds(cell.1)
                                        || !self.world.is_ready(cell.0 >> 4, cell.2 >> 4)
                                    {
                                        break;
                                    }
                                    let s = self.world.get(cell.0, cell.1, cell.2);
                                    last = Some((cell, s));
                                    s
                                }
                            };
                            if state != air {
                                // (résistance du bloc, et s'il peut céder : ni liquide, ni incassable, ni conteneur)
                                let (resistance, gives) =
                                    *known.entry(state).or_insert_with(|| {
                                        let name = d.block_name(state).unwrap_or("");
                                        // (la bedrock, les barrières et leurs pareils ne cèdent jamais, quoi
                                        // qu'en disent les données ou un plugin, et arrêtent le rayon)
                                        if indestructible(name) {
                                            return (3_600_000.0, false);
                                        }
                                        let solid = !(name.contains("water")
                                            || name.contains("lava")
                                            || d.hardness(state).map(|h| h < 0.0).unwrap_or(true));
                                        (
                                            d.block_props(name)
                                                .map(|p| p.blast_resistance)
                                                .unwrap_or(6.0),
                                            solid,
                                        )
                                    });
                                force -= (resistance + 0.3) * 0.3;
                                if force > 0.0 && gives {
                                    broken.insert(cell, state);
                                }
                            }
                            (x, y, z) = (x + dx, y + dy, z + dz);
                            force -= 0.225;
                        }
                    }
                }
            }
            // Les plugins voient les blocs qui vont sauter : ils peuvent en retirer, en
            // ajouter, ou tout garder (EntityExplodeEvent annulé)
            if !broken.is_empty() && self.plugins.listens("EntityExplodeEvent") {
                let mut list: Vec<(&(i32, i32, i32), &u32)> = broken.iter().collect();
                list.sort();
                let blocks = list
                    .into_iter()
                    .map(|(p, s)| self.block_json(*s, *p))
                    .collect();
                let out = self.fire(
                    "EntityExplodeEvent",
                    vec![
                        ("x", Json::Num(at.0 as f64)),
                        ("y", Json::Num(at.1 as f64)),
                        ("z", Json::Num(at.2 as f64)),
                        ("cause", Json::Str(cause.to_string())),
                        ("blocks", Json::Arr(blocks)),
                        ("world", Json::Str(self.realm.clone())),
                    ],
                );
                if cancelled(&out) {
                    broken.clear();
                } else if let Some(list) = out
                    .as_ref()
                    .and_then(|v| v.get("blocks"))
                    .and_then(|b| b.as_arr())
                {
                    let mut kept = HashMap::new();
                    for b in list.iter().take(65_536) {
                        let coord =
                            |k: &str| b.get(k).and_then(|v| v.as_f64()).map(|v| v.floor() as i32);
                        let (Some(x), Some(y), Some(z)) = (coord("x"), coord("y"), coord("z"))
                        else {
                            continue;
                        };
                        if !crate::world::World::in_bounds(y)
                            || !self.world.is_ready(x >> 4, z >> 4)
                        {
                            continue;
                        }
                        let state = self.world.get(x, y, z);
                        if state != air && !indestructible(d.block_name(state).unwrap_or("")) {
                            kept.insert((x, y, z), state);
                        }
                    }
                    broken = kept;
                }
            }
            // Le butin est regroupé par sorte d'objet : quelques piles au lieu de centaines
            // d'objets à faire tomber un par un
            let mut loot: HashMap<i16, (u32, (i32, i32, i32))> = HashMap::new();
            for (p, state) in broken {
                // Comme dans le jeu, une partie seulement des blocs soufflés laisse son butin
                // (une TNT laisse tout tomber, sauf règle tntExplosionDropDecay)
                if every_drop || self.mob_rng.unit() as f32 * power < 1.0 {
                    for (item, count) in self.natural_drops(state) {
                        let pile = loot.entry(item).or_insert((0, p));
                        pile.0 += count as u32;
                    }
                }
                // (une TNT soufflée s'amorce à son tour, mèche courte)
                if d.block_name(state) == Some("minecraft:tnt") {
                    let fuse = 10 + self.mob_rng.below(31);
                    self.prime_tnt(p, fuse);
                    continue;
                }
                // Coffre, four, lit… : ce qu'il contenait tombe, l'autre moitié part avec lui
                if keeps_things(d.block_name(state).unwrap_or("")) {
                    self.unpair_chest(p);
                    if let Some(tile) = self.world.tiles.remove(p) {
                        for (n, (_, item)) in tile
                            .inventory()
                            .map(|inv| inv.contents())
                            .unwrap_or_default()
                            .into_iter()
                            .enumerate()
                        {
                            let vel = self.scatter(n as u64, 0.2);
                            self.drop_stack(
                                (p.0 as f32 + 0.5, p.1 as f32 + 0.3, p.2 as f32 + 0.5),
                                vel,
                                crate::inventory::ItemStack { net_id: 0, ..item },
                                10,
                            );
                        }
                    }
                    self.bed_colors.remove(&p);
                    if let Some(other) = self.bed_other_half(state, p) {
                        self.world.tiles.remove(other);
                        self.bed_colors.remove(&other);
                        self.change_block(other, air);
                    }
                }
                self.change_block(p, air);
            }
            for (item, (mut count, p)) in loot {
                while count > 0 {
                    let pile = count.min(64);
                    self.drop_item(
                        (p.0 as f32 + 0.5, p.1 as f32 + 0.3, p.2 as f32 + 0.5),
                        (0.0, 0.2, 0.0),
                        item,
                        pile as u8,
                        10,
                    );
                    count -= pile;
                }
            }
        }
        // Les joueurs et les créatures
        let reach = power * 2.0;
        let players: Vec<(SocketAddr, i64, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            .map(|(a, c)| (*a, c.id, (c.pos.0, c.pos.1 - EYE + 0.9, c.pos.2)))
            .collect();
        for (addr, pid, p) in players {
            let (dx, dy, dz) = (p.0 - at.0, p.1 - at.1, p.2 - at.2);
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            let damage = blast_damage(power, dist);
            if damage <= 0.0 {
                continue;
            }
            self.hurt_by = 2;
            self.hurt_kind = "death.explosion";
            self.hurt_from(&addr, damage, Cause::Mob(cause), at);
            self.hurt_by = 0;
            self.hurt_kind = "";
            if self.hurt_blocked {
                continue;
            }
            if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION)
                && self
                    .clients
                    .get(&addr)
                    .map(|c| c.mode.takes_damage())
                    .unwrap_or(false)
            {
                let push = (1.0 - dist / reach).max(0.0);
                let d = dist.max(0.1);
                self.send(
                    &addr,
                    bedrock::ID_SET_ACTOR_MOTION,
                    &bedrock::set_actor_motion(
                        pid,
                        (dx / d * push, 0.3 + push * 0.5, dz / d * push),
                    ),
                );
            }
        }
        let mobs: Vec<(i64, (f32, f32, f32))> = self
            .mobs
            .values()
            .filter(|m| m.dead.is_none() && Some(m.id) != owner)
            .map(|m| (m.id, m.pos))
            .collect();
        for (id, p) in mobs {
            let dist =
                ((p.0 - at.0).powi(2) + (p.1 + 0.5 - at.1).powi(2) + (p.2 - at.2).powi(2)).sqrt();
            let damage = blast_damage(power, dist);
            if damage > 0.0 {
                // (frappée d'assez près pour que le coup porte, quelle que soit la portée)
                let from = (
                    p.0 + (at.0 - p.0).clamp(-3.0, 3.0),
                    at.1,
                    p.2 + (at.2 - p.2).clamp(-3.0, 3.0),
                );
                self.hit_mob(id, from, damage, Attacker::Mob(owner.unwrap_or(id)));
            }
        }
    }
}

/// Ce qu'un projectile vient de toucher.
#[derive(Clone, Copy)]
enum Touched {
    Player(SocketAddr),
    Mob(i64),
    Block,
}

/// Blocs qui gardent des objets : une explosion les laisse en place plutôt que de tout perdre.
/// Blocs que rien ne détruit, sinon un joueur en créatif : bedrock, barrière, blocs techniques.
pub(super) fn indestructible(name: &str) -> bool {
    let n = name.trim_start_matches("minecraft:");
    matches!(
        n,
        "bedrock"
            | "barrier"
            | "invisible_bedrock"
            | "end_portal"
            | "end_portal_frame"
            | "end_gateway"
            | "portal"
            | "structure_block"
            | "structure_void"
            | "jigsaw"
            | "border_block"
            | "allow"
            | "deny"
    ) || n.contains("command_block")
        || n.starts_with("light_block")
}

fn keeps_things(name: &str) -> bool {
    [
        "chest",
        "barrel",
        "furnace",
        "smoker",
        "shulker",
        "hopper",
        "dispenser",
        "dropper",
        "brewing",
        "bed",
        "sign",
        "spawner",
    ]
    .iter()
    .any(|k| name.contains(k))
}

/// Orientation d'un projectile d'après sa vitesse : (lacet, tangage), en degrés.
pub(super) fn heading(vel: (f32, f32, f32)) -> (f32, f32) {
    let flat = (vel.0 * vel.0 + vel.2 * vel.2).sqrt();
    // (convention du jeu pour un projectile : à l'inverse de celle d'une créature, comme
    // PocketMine et Dragonfly ; sans quoi la flèche vole la pointe en arrière)
    (
        vel.0.atan2(vel.2).to_degrees(),
        vel.1.atan2(flat).to_degrees(),
    )
}

/// Demi-largeur et hauteur du corps d'un joueur, pour le poser au bout d'une perle.
const BODY_HALF: f32 = 0.3;
const BODY_HEIGHT: f32 = 1.8;

fn cell_of(p: (f32, f32, f32)) -> (i32, i32, i32) {
    (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32)
}

/// Un pas de `a` à `b` (moins d'un bloc) change de case sur deux ou trois axes à la fois : il
/// passe par l'arête ou le coin commun. Vrai si l'une des cases qui entourent ce passage
/// arrête les projectiles : sans épaisseur, le projectile se glisserait entre deux blocs posés
/// en biais (un mur en escalier, en damier), et une perle y faisait passer son lanceur.
pub(super) fn slips_between(
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    blocked: &dyn Fn(i32, i32, i32) -> bool,
) -> bool {
    let (ca, cb) = (cell_of(a), cell_of(b));
    let changed = (ca.0 != cb.0) as u8 + (ca.1 != cb.1) as u8 + (ca.2 != cb.2) as u8;
    if changed < 2 {
        return false;
    }
    (1..7u8).any(|mask| {
        let c = (
            if mask & 1 != 0 { cb.0 } else { ca.0 },
            if mask & 2 != 0 { cb.1 } else { ca.1 },
            if mask & 4 != 0 { cb.2 } else { ca.2 },
        );
        c != ca && c != cb && blocked(c.0, c.1, c.2)
    })
}

/// Où poser les pieds du lanceur d'une perle arrivée librement en `free` : là si son corps
/// y tient, sinon reculé dans la même case (loin du mur), puis plus bas (sous le plafond),
/// sans jamais traverser un bloc ni monter. `None` : pas de place pour un corps entier.
pub(super) fn pearl_feet(
    free: (f32, f32, f32),
    blocked: &dyn Fn(i32, i32, i32) -> bool,
) -> Option<(f32, f32, f32)> {
    let (cx, cy, cz) = cell_of(free);
    if blocked(cx, cy, cz) {
        return None;
    }
    let fits = |f: (f32, f32, f32)| {
        const E: f32 = 0.001;
        let xs = (f.0 - BODY_HALF + E).floor() as i32..=(f.0 + BODY_HALF - E).floor() as i32;
        let ys = (f.1 + E).floor() as i32..=(f.1 + BODY_HEIGHT - E).floor() as i32;
        let zs = (f.2 - BODY_HALF + E).floor() as i32..=(f.2 + BODY_HALF - E).floor() as i32;
        xs.into_iter()
            .all(|x| ys.clone().all(|y| zs.clone().all(|z| !blocked(x, y, z))))
    };
    let inside = |v: f32, c: i32| v.clamp(c as f32 + BODY_HALF, c as f32 + 1.0 - BODY_HALF);
    let spots = [
        (free.0, free.2),
        (inside(free.0, cx), inside(free.2, cz)),
        (cx as f32 + 0.5, cz as f32 + 0.5),
    ];
    for (x, z) in spots {
        // (de dix en dix centièmes vers le bas, tant que la colonne de la case est libre)
        for step in 0..=18 {
            let y = free.1 - step as f32 * 0.1;
            if blocked(cx, y.floor() as i32, cz) {
                break;
            }
            if fits((x, y, z)) {
                return Some((x, y, z));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thrown_potion_carries_its_colour() {
        use bedrock::Meta;
        let flags = |m: &[(u32, Meta)]| match m.iter().find(|(k, _)| *k == 0) {
            Some((_, Meta::Long(v))) => *v,
            _ => panic!("pas d'indicateurs"),
        };
        let aux = |m: &[(u32, Meta)]| {
            m.iter().find_map(|(k, v)| match (k, v) {
                (36, Meta::Short(v)) => Some(*v),
                _ => None,
            })
        };
        // Flèche, boule de feu : ni potion ni persistance
        let plain = shot_metadata(None);
        assert_eq!(aux(&plain), None);
        assert_eq!(flags(&plain) & (1 << 47), 0);
        // Potion jetable de soin (21) : variante en donnée 36, pas persistante
        let splash = shot_metadata(Some((21, false)));
        assert_eq!(aux(&splash), Some(21));
        assert_eq!(flags(&splash) & (1 << 47), 0);
        // Persistante de poison (25) : variante et indicateur LINGER (47)
        let lingering = shot_metadata(Some((25, true)));
        assert_eq!(aux(&lingering), Some(25));
        assert_ne!(flags(&lingering) & (1 << 47), 0);
    }

    #[test]
    fn explosions_follow_the_game() {
        // Creeper (puissance 3) : mortel au contact, plus rien à 6 blocs
        assert!((blast_damage(3.0, 0.0) - 43.0).abs() < 0.01);
        assert!(blast_damage(3.0, 3.0) > 15.0 && blast_damage(3.0, 3.0) < 20.0);
        assert_eq!(blast_damage(3.0, 6.0), 0.0);
    }

    #[test]
    fn an_ender_eye_leads_towards_the_stronghold() {
        // Loin : douze blocs dans sa direction, huit plus haut
        let g = eye_goal((0.0, 70.0, 0.0), (1000.0, 20.0, 0.0));
        assert!((g.0 - 12.0).abs() < 0.01 && (g.1 - 78.0).abs() < 0.01 && g.2.abs() < 0.01);
        let g = eye_goal((5.0, 70.0, 5.0), (5.0, 20.0, -995.0));
        assert!((g.0 - 5.0).abs() < 0.01 && (g.2 + 7.0).abs() < 0.01);
        // Tout près : droit sur lui ; juste au-dessus : il plonge
        let g = eye_goal((0.0, 70.0, 0.0), (6.0, 20.0, 8.0));
        assert!((g.0 - 6.0).abs() < 0.01 && (g.2 - 8.0).abs() < 0.01);
        assert!(eye_goal((0.0, 70.0, 0.0), (0.5, 20.0, 0.5)).1 < 70.0);
    }

    #[test]
    fn projectiles_point_where_they_fly() {
        let (yaw, pitch) = heading((0.0, 0.0, 1.0));
        assert!(yaw.abs() < 0.01 && pitch.abs() < 0.01);
        let (yaw, _) = heading((1.0, 0.0, 0.0));
        assert!((yaw - 90.0).abs() < 0.01);
        // Une flèche qui retombe pique du nez : tangage négatif ; tirée en l'air, positif
        let (_, pitch) = heading((0.0, -1.0, 1.0));
        assert!((pitch + 45.0).abs() < 0.01);
        let (_, pitch) = heading((0.0, 1.0, 1.0));
        assert!((pitch - 45.0).abs() < 0.01);
    }

    /// Un petit monde de blocs pleins pour les tests de la perle.
    fn solid(cells: &[(i32, i32, i32)]) -> impl Fn(i32, i32, i32) -> bool + '_ {
        move |x, y, z| cells.contains(&(x, y, z))
    }

    #[test]
    fn a_pearl_flies_as_far_as_the_game_draws_it() {
        // Lancée à 45° depuis les yeux (1,5 bloc au-dessus du sol plat), à 1,5 bloc par tick :
        // la fiche du jeu (chute 0,025, aucun freinage) la pose vers 93 blocs ; avec le
        // freinage des autres projectiles (0,99) et une chute de 0,03, elle tombait à 52
        let range = |kind: &str, gravity: f32| {
            let a = 45f32.to_radians();
            let (mut x, mut y, mut vx, mut vy) = (0.0f32, 1.5f32, 1.5 * a.cos(), 1.5 * a.sin());
            let keep = inertia(kind);
            while y > 0.0 {
                x += vx;
                y += vy;
                vx *= keep;
                vy = vy * keep - gravity;
            }
            x
        };
        let pearl = range("minecraft:ender_pearl", PEARL_GRAVITY);
        assert!((90.0..96.0).contains(&pearl), "perle à {pearl} blocs");
        assert!(range("minecraft:snowball", 0.03) < 55.0);
    }

    #[test]
    fn a_pearl_never_lifts_its_thrower_through_a_ceiling() {
        // Pièce de deux blocs de haut (sol en 0, plafond en 3 et 4) : la perle lancée vers le
        // haut arrive sous le plafond. Avant, le lanceur se retrouvait posé dessus.
        let mut cells = vec![];
        for x in -2..=2 {
            for z in -2..=2 {
                cells.extend([(x, 0, z), (x, 3, z), (x, 4, z)]);
            }
        }
        let w = solid(&cells);
        let feet = pearl_feet((0.5, 2.9, 0.5), &w).unwrap();
        assert!(
            feet.1 >= 1.0 && feet.1 + BODY_HEIGHT <= 3.0 + 0.01,
            "{:?}",
            feet
        );
        // Fente d'un bloc de haut : pas de place, pas de téléportation (ni au-dessus)
        let mut low = vec![];
        for x in -2..=2 {
            for z in -2..=2 {
                low.extend([(x, 0, z), (x, 2, z), (x, 3, z)]);
            }
        }
        assert_eq!(pearl_feet((0.5, 1.9, 0.5), &solid(&low)), None);
    }

    #[test]
    fn a_pearl_against_a_wall_stays_in_front_of_it() {
        // Mur de trois blocs de haut en x = 1 : la perle arrive tout contre (x = 0,95)
        let mut cells = vec![];
        for y in 1..=3 {
            for z in -2..=2 {
                cells.push((1, y, z));
            }
        }
        for x in -3..=3 {
            for z in -3..=3 {
                cells.push((x, 0, z));
            }
        }
        let w = solid(&cells);
        let feet = pearl_feet((0.95, 1.2, 0.5), &w).unwrap();
        assert!(feet.0 + BODY_HALF <= 1.0 + 0.001, "{:?}", feet);
        assert!(feet.1 < 2.0, "monté sur le mur : {:?}", feet);
        // Le point libre lui-même dans le mur : rien
        assert_eq!(pearl_feet((1.2, 1.5, 0.5), &w), None);
    }

    #[test]
    fn projectiles_do_not_slip_between_diagonal_blocks() {
        // Deux blocs qui ne se touchent que par une arête : (0, 0) et (1, 1) libres, (1, 0)
        // et (0, 1) pleins. Un pas en biais de (0,9 ; 0,9) à (1,1 ; 1,1) passait entre eux.
        let cells = [(1, 5, 0), (0, 5, 1)];
        let w = solid(&cells);
        assert!(slips_between((0.9, 5.5, 0.9), (1.1, 5.5, 1.1), &w));
        // Rien autour : il passe ; un seul axe : pas d'arête
        assert!(!slips_between(
            (0.9, 5.5, 0.9),
            (1.1, 5.5, 1.1),
            &solid(&[])
        ));
        assert!(!slips_between((0.5, 5.5, 0.9), (0.5, 5.5, 1.1), &w));
    }
}
