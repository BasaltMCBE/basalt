//! Les créatures vues par les joueurs : ajout, retrait, métadonnées, paquets, sons,
//! transformations, état lu par les plugins.

use super::*;

impl Server {
    /// Ajoute une créature adulte.
    pub(in crate::server) fn add_mob(&mut self, species: Species, pos: (f32, f32, f32)) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        let color = if species == Species::Sheep {
            // Laine : surtout blanche, parfois grise, noire ou marron, rarement rose (le jeu)
            match self.mob_rng.below(1000) {
                0..=49 => 7,
                50..=99 => 8,
                100..=149 => 15,
                150..=179 => 12,
                180..=181 => 6,
                _ => 0,
            }
        } else {
            0
        };
        let yaw = self.mob_rng.unit() as f32 * 360.0;
        // (fiche du jeu : 25 noyés sur 400 naissent armés d'un trident)
        let trident = species == Species::Drowned && self.mob_rng.below(400) < 25;
        let egg = 6000 + self.mob_rng.below(6000);
        // Montures : vie, vitesse, saut et force tirés au sort comme dans le jeu
        let r = |rng: &mut Rng, lo: f32, hi: f32| lo + rng.unit() as f32 * (hi - lo);
        let max_health = match species {
            s if s.mount() && !s.born_tame() => (15 + self.mob_rng.below(16)) as f32,
            Species::Wolf => WOLF_WILD_HEALTH,
            s => s.health(),
        };
        let (move_speed, jump, strength) = match species {
            Species::Horse => (
                r(&mut self.mob_rng, 0.1125, 0.3375),
                r(&mut self.mob_rng, 0.4, 1.0),
                0,
            ),
            Species::Donkey | Species::Mule => (0.175, 0.5, 0),
            Species::Llama => (0.25, 0.0, 1 + self.mob_rng.below(5) as u8),
            // (le saut que le jeu prête aux chevaux squelettes et zombies, et au dromadaire)
            Species::SkeletonHorse | Species::ZombieHorse => (0.0, 0.7, 0),
            Species::Camel => (0.0, 0.42, 0),
            _ => (0.0, 0.0, 0),
        };
        let mob = Mob {
            id,
            species,
            pos,
            vel: (0.0, 0.0, 0.0),
            yaw,
            on_ground: true,
            health: max_health,
            // (le têtard naît petit : il deviendra grenouille au bout de vingt minutes)
            age: if species == Species::Tadpole {
                -GROW_TICKS
            } else {
                0
            },
            love: 0,
            sheared: false,
            target: None,
            walk_speed: None,
            panic: 0,
            knock: 0,
            hurt_tick: 0,
            dead: None,
            sent: pos,
            sent_yaw: yaw,
            color,
            variant: 0,
            egg,
            max_health,
            custom: None,
            custom_speed: 0.0,
            custom_scale: 1.0,
            custom_box: None,
            set_box: None,
            ident: None,
            custom_hostile: None,
            custom_ranged: trident.then(|| ("minecraft:thrown_trident".to_string(), 8.0, 40, 10.0)),
            custom_explode: None,
            fuse: 0,
            burst: 0,
            fire_until: 0,
            looting: 0,
            trident,
            air: species.air_supply(),
            soak: 0,
            dry: 0,
            barter: 0,
            tilt: 0.0,
            sent_tilt: 0.0,
            act: WardenAct::None,
            act_ticks: 0,
            suspects: Vec::new(),
            focus: None,
            investigate: None,
            beat_at: 0,
            sniff_at: 0,
            best_far: f32::MAX,
            stuck: 0,
            aim: 0,
            facing: false,
            anchor_y: 0.0,
            dive: 0,
            custom_potion: None,
            natural: false,
            burning: false,
            label: String::new(),
            label_always: false,
            mark: 0,
            tamed: species.born_tame(),
            move_speed,
            jump,
            strength,
            saddled: false,
            temper: 0,
            rider: None,
            tame_in: 0,
            driven: 0,
            ride_offset: None,
            rearing: 0,
            airborne: false,
            fall_peak: None,
            leash: None,
            chested: false,
            boost: 0,
            horns: 2,
            ram_cooldown: 600 + self.mob_rng.below(5400),
            ram: None,
            leap: 0,
            roll: 0,
            roll_ticks: 0,
            roll_foe: None,
            fx: Vec::new(),
            roll_sent: 0,
            garden: None,
            caravan: None,
            angry: None,
            stew: false,
            items: Vec::new(),
            item_kinds: Vec::new(),
            owner: None,
            owner_id: -1,
            sitting: false,
            following: false,
            leader: None,
            fixed: false,
            hidden: false,
            equipment: None,
            view: 0.0,
            rider_look: 0.0,
            hidden_from: std::collections::HashSet::new(),
            interact: String::new(),
            plugin_ridden: false,
            perched: None,
            transient: false,
            attack: None,
            bite_in: 0,
            refresh: false,
            home: matches!(species, Species::Villager | Species::IronGolem).then_some(pos),
            late: 0,
            meet: None,
            errand: None,
            trade_xp: 0,
            trade_uses: Vec::new(),
            trade_restock: -1,
            asleep: None,
            station: None,
            nectar: false,
            flower: None,
            pollen: 0,
            crops: 0,
            bee_rest: 0,
            bee_stuck: 0,
            job_wait: 0,
            path: Vec::new(),
            door: 0,
            path_wait: 0,
            path_dest: None,
            path_ticks: 0,
            ext: Ext::default(),
        };
        self.mobs.insert(id, mob);
        self.mobs_dirty = true;
        id
    }

    /// Données d'entité d'une créature (taille, couleur, bébé, tondu…).
    pub(super) fn mob_meta(m: &Mob, holder: i64) -> Vec<(u32, bedrock::Meta)> {
        let (w, h) = m.hitbox();
        let mut meta = bedrock::mob_metadata(w, h, m.variant, m.color, m.flags());
        let scale = m.shown_scale();
        // Nom d'une créature créée par un plugin (données 4 : le nom ; 81 : toujours visible)
        if !m.label.is_empty() {
            for (k, v) in [
                (4u32, bedrock::Meta::Text(m.label.clone())),
                (81, bedrock::Meta::Byte(m.label_always as u8)),
            ] {
                match meta.iter_mut().find(|(key, _)| *key == k) {
                    Some(cell) => cell.1 = v,
                    None => meta.push((k, v)),
                }
            }
        }
        // Bouton d'interaction (donnée 100) : le jeu l'affiche quand on la vise au doigt ou à
        // la manette, et envoie alors un clic droit
        if !m.interact.is_empty() {
            meta.push((
                bedrock::META_INTERACTIVE_TAG,
                bedrock::Meta::Text(m.interact.clone()),
            ));
        }
        for (k, v) in meta.iter_mut() {
            match *k {
                38 => *v = bedrock::Meta::Float(scale),
                // Motif de la robe du cheval
                43 => *v = bedrock::Meta::Int(m.mark),
                // Qui tient sa laisse
                37 => *v = bedrock::Meta::Long(holder),
                // Son maître (loup apprivoisé)
                bedrock::META_OWNER => *v = bedrock::Meta::Long(m.owner_id),
                92 => *v = bedrock::Meta::Long(m.flags2()),
                // Sa cible : c'est elle qui fait lever l'arc au squelette
                6 => *v = bedrock::Meta::Long(m.aim),
                _ => {}
            }
        }
        for (k, v) in Self::container_meta(m) {
            if let Some(cell) = meta.iter_mut().find(|(key, _)| *key == k) {
                cell.1 = v;
            }
        }
        // Wither : invulnérabilité de sa naissance, cibles de ses têtes ; bloc de l'enderman
        for (k, v) in Self::wither_meta(m).into_iter().chain(Self::habits_meta(m)) {
            match meta.iter_mut().find(|(key, _)| *key == k) {
                Some(cell) => cell.1 = v,
                None => meta.push((k, v)),
            }
        }
        // Villageois : son niveau (l'insigne à sa ceinture), le niveau le plus haut, son expérience
        if m.species == Species::Villager {
            for (k, v) in Self::trade_meta(m) {
                match meta.iter_mut().find(|(key, _)| *key == k) {
                    Some(cell) => cell.1 = v,
                    None => meta.push((k, v)),
                }
            }
        }
        meta
    }

    /// Inventaire d'une monture, tel que le jeu officiel l'annonce dans ses données d'entité :
    /// type d'écran (44, une fois apprivoisée), nombre de cases (45 : 2 pour le cheval, 16
    /// pour l'âne, la mule et le lama), cases de coffre par point de force (46 : 3 pour le
    /// lama), force (75) et force maximale (76). Laissé à zéro, le jeu plantait dès qu'on
    /// prenait un objet dans l'écran.
    pub(super) fn container_meta(m: &Mob) -> [(u32, bedrock::Meta); 5] {
        let mount = m.species.mount();
        let llama = m.species == Species::Llama;
        let kind = if mount && m.tamed {
            bedrock::SCREEN_HORSE
        } else {
            0
        };
        let size = match m.species {
            _ if !mount => 0,
            Species::Horse => 2,
            _ => 16,
        };
        let strength = if llama { m.strength.max(1) as i32 } else { 0 };
        [
            (44, bedrock::Meta::Byte(kind)),
            (45, bedrock::Meta::Int(size)),
            (46, bedrock::Meta::Int(if llama { 3 } else { 0 })),
            (75, bedrock::Meta::Int(strength)),
            (76, bedrock::Meta::Int(if llama { 5 } else { 0 })),
        ]
    }

    /// Paquet d'apparition d'une créature.
    pub(super) fn mob_packet(m: &Mob, rider: Option<i64>, holder: i64) -> Vec<u8> {
        // Propriétés d'entité annoncées à l'entrée (voir `bedrock::actor_properties`) : l'état du
        // tatou, du grinceur, l'oxydation du golem de cuivre et ce qu'il fait au coffre
        let state: Vec<(u32, i32)> = match m.species {
            _ if m.ident.is_some() => {
                bedrock::vanilla_property_defaults(m.ident.as_deref().unwrap_or_default())
            }
            Species::Armadillo => vec![(0, m.roll as i32)],
            Species::Creaking => vec![(0, m.ext.state as i32)],
            Species::CopperGolem => vec![(0, m.ext.state as i32), (1, m.ext.chest as i32)],
            // Les autres : valeurs par défaut des propriétés que le jeu lit (cochon, vache…)
            _ => bedrock::vanilla_property_defaults(m.species.id()),
        };
        let properties = &state[..];
        bedrock::add_actor_with(
            m.id,
            m.ident.as_deref().unwrap_or(m.species.id()),
            m.pos,
            m.vel,
            m.yaw,
            (m.health.max(0.5), m.max_health),
            m.species.mount().then_some((m.move_speed, m.jump)),
            rider,
            &Self::mob_meta(m, holder),
            properties,
        )
    }

    /// Identifiant de celui qui tient la laisse (-1 : personne).
    pub(super) fn holder_id(&self, m: &Mob) -> i64 {
        match m.leash {
            Some(Leash::Player(a)) => self.clients.get(&a).map(|c| c.id).unwrap_or(-1),
            Some(Leash::Knot(k, _)) => k,
            None => -1,
        }
    }

    /// Envoie aux joueurs qui la voient l'état changé d'une créature (bébé devenu adulte,
    /// tondu, amoureux).
    pub(in crate::server) fn mob_changed(&mut self, id: i64) {
        let Some(m) = self.mobs.get(&id) else { return };
        let scale = m.shown_scale();
        let (w, h) = m.hitbox();
        let holder = self.holder_id(m);
        let packet = bedrock::set_actor_data(
            id,
            &[
                (0u32, bedrock::Meta::Long(m.flags())),
                (2, bedrock::Meta::Int(m.variant)),
                (3, bedrock::Meta::Byte(m.color)),
                (bedrock::META_LEAD_HOLDER, bedrock::Meta::Long(holder)),
                (bedrock::META_OWNER, bedrock::Meta::Long(m.owner_id)),
                (38, bedrock::Meta::Float(scale)),
                (53, bedrock::Meta::Float(w)),
                (54, bedrock::Meta::Float(h)),
                (92, bedrock::Meta::Long(m.flags2())),
                (6, bedrock::Meta::Long(m.aim)),
            ]
            .into_iter()
            .chain(Self::container_meta(m))
            .collect::<Vec<_>>()[..],
        );
        self.send_to_viewers(id, bedrock::ID_SET_ACTOR_DATA, &packet);
        self.mobs_dirty = true;
    }

    /// Montre à chaque joueur les créatures proches de lui et retire les autres.
    pub(in crate::server) fn show_mobs(&mut self) {
        let mut out: Vec<(SocketAddr, u32, Vec<u8>)> = Vec::new();
        let ids: HashMap<SocketAddr, i64> = self.clients.iter().map(|(a, c)| (*a, c.id)).collect();
        let refused_attributes = self.refused_extras.contains(&bedrock::ID_UPDATE_ATTRIBUTES);
        // Identifiants des armures et tapis portés
        let item_ids: HashMap<String, i16> = self
            .mobs
            .values()
            .filter_map(|m| m.body_item())
            .filter_map(|n| self.item_id(n).map(|id| (n.to_string(), id)))
            .collect();
        // Équipement posé par les plugins
        let equip_ids: HashMap<String, i16> = self
            .mobs
            .values()
            .filter_map(|m| m.equipment.as_ref())
            .flat_map(|e| e.iter())
            .filter(|n| !n.is_empty())
            .filter_map(|n| self.item_id(n).map(|id| (n.clone(), id)))
            .collect();
        // Ce que les monstres tiennent en main (arc, épée, hache)
        let held_ids: HashMap<&'static str, i16> = Species::ALL
            .into_iter()
            .filter_map(|s| s.held())
            .chain(std::iter::once("minecraft:trident"))
            .filter_map(|n| self.item_id(n).map(|id| (n, id)))
            .collect();
        let holder_of = |m: &Mob| match m.leash {
            Some(Leash::Player(a)) => ids.get(&a).copied().unwrap_or(-1),
            Some(Leash::Knot(k, _)) => k,
            None => -1,
        };
        for (addr, c) in self.clients.iter_mut() {
            if !c.sees_world() {
                continue;
            }
            // Nœuds de laisse aux barrières (avant les animaux qui y sont attachés)
            for (k, pos) in self.knots.iter() {
                let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.25, pos.2 as f32 + 0.5);
                let far = (at.0 - c.pos.0).powi(2) + (at.2 - c.pos.2).powi(2);
                let has_chunk = c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4));
                if far < VIEW * VIEW && has_chunk {
                    if c.mobs_seen.insert(*k) {
                        let meta = bedrock::mob_metadata(0.375, 0.5, 0, 0, 0);
                        out.push((
                            *addr,
                            bedrock::ID_ADD_ACTOR,
                            bedrock::add_actor(
                                *k,
                                "minecraft:leash_knot",
                                at,
                                (0.0, 0.0, 0.0),
                                0.0,
                                (1.0, 1.0),
                                None,
                                None,
                                &meta,
                            ),
                        ));
                    }
                } else if (far > (VIEW + 16.0) * (VIEW + 16.0) || !has_chunk)
                    && c.mobs_seen.remove(k)
                {
                    out.push((*addr, bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(*k)));
                }
            }
            for m in self.mobs.values() {
                let far = (m.pos.0 - c.pos.0).powi(2) + (m.pos.2 - c.pos.2).powi(2);
                // Le jeu oublie une créature arrivée avant son chunk : elle attend qu'il soit parti
                let chunk = ((m.pos.0.floor() as i32) >> 4, (m.pos.2.floor() as i32) >> 4);
                let has_chunk = c.delivered.contains(&chunk);
                let view = m.view_distance();
                let cache = !m.hidden_from.is_empty()
                    && c.name
                        .as_ref()
                        .map(|n| m.hidden_from.contains(&n.to_lowercase()))
                        .unwrap_or(false);
                if far < view * view && m.dead.is_none() && has_chunk && !cache {
                    if c.mobs_seen.insert(m.id) {
                        out.push((
                            *addr,
                            bedrock::ID_ADD_ACTOR,
                            Self::mob_packet(
                                m,
                                m.rider.and_then(|r| ids.get(&r).copied()),
                                holder_of(m),
                            ),
                        ));
                        // Monture : sa vitesse et son saut (le jeu du cavalier s'en sert)
                        if (m.species.mount() || m.plugin_ridden) && !refused_attributes {
                            out.push((
                                *addr,
                                bedrock::ID_UPDATE_ATTRIBUTES,
                                bedrock::mount_attributes(m.id, m.movement(), m.jump),
                            ));
                        }
                        if let Some(eq) = m.equipment.as_ref() {
                            let id = |n: &String| equip_ids.get(n).copied().unwrap_or(0);
                            let n = |i: i16| if i == 0 { 0 } else { 1 };
                            let main = id(&eq[0]);
                            out.push((
                                *addr,
                                bedrock::ID_MOB_EQUIPMENT,
                                bedrock::mob_equipment(m.id, (main, n(main), 0), 0),
                            ));
                            let p = |k: usize| {
                                let i = id(&eq[k]);
                                (i, n(i), 0u16)
                            };
                            out.push((
                                *addr,
                                bedrock::ID_MOB_ARMOR_EQUIPMENT,
                                bedrock::player_armor(m.id, [p(1), p(2), p(3), p(4)]),
                            ));
                            let off = id(&eq[5]);
                            if off != 0 {
                                out.push((
                                    *addr,
                                    bedrock::ID_MOB_EQUIPMENT,
                                    bedrock::mob_equipment_in(
                                        m.id,
                                        (off, 1, 0),
                                        0,
                                        bedrock::WINDOW_OFFHAND,
                                    ),
                                ));
                            }
                        } else if let Some(held) = (if m.trident {
                            Some("minecraft:trident")
                        } else {
                            m.species.held()
                        })
                        .and_then(|n| held_ids.get(n))
                        {
                            out.push((
                                *addr,
                                bedrock::ID_MOB_EQUIPMENT,
                                bedrock::mob_equipment(m.id, (*held, 1, 0), 0),
                            ));
                        }
                        // Armure du cheval, tapis du lama, harnais du happy ghast
                        if let Some(body) = m.body_item().and_then(|n| item_ids.get(n)) {
                            out.push((
                                *addr,
                                bedrock::ID_MOB_ARMOR_EQUIPMENT,
                                bedrock::mob_armor(m.id, Some((*body, 1))),
                            ));
                        }
                        // Ce que porte le golem de cuivre
                        if let Some(stack) = m.ext.carry {
                            out.push((
                                *addr,
                                bedrock::ID_MOB_EQUIPMENT,
                                bedrock::mob_equipment(m.id, (stack.id, 1, 0), 0),
                            ));
                        }
                    }
                } else if (far > (view + 16.0) * (view + 16.0) || !has_chunk || cache)
                    && c.mobs_seen.remove(&m.id)
                {
                    out.push((*addr, bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(m.id)));
                }
            }
        }
        for (addr, id, packet) in out {
            self.send(&addr, id, &packet);
        }
    }

    pub(in crate::server) fn remove_mob(&mut self, id: i64) {
        self.mobs.remove(&id);
        self.mobs_dirty = true;
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| c.mobs_seen.remove(&id).then_some(*a))
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
    }

    /// La foudre tombe sur une créature : certaines changent (le cochon devient piglin zombifié,
    /// le villageois sorcière, le creeper se charge, la meuh-meuh change de couleur). Vrai si
    /// elle a été remplacée.
    pub(in crate::server) fn struck_mob(&mut self, id: i64) -> bool {
        let Some(m) = self.mobs.get(&id).filter(|m| m.dead.is_none()) else {
            return false;
        };
        let (species, pos, yaw) = (m.species, m.pos, m.yaw);
        let into = match species {
            Species::Pig => Species::ZombifiedPiglin,
            Species::Villager => Species::Witch,
            Species::Creeper => {
                if let Some(c) = self.mobs.get_mut(&id) {
                    c.mark = 1;
                    c.refresh = true;
                }
                self.mob_changed(id);
                return false;
            }
            Species::Mooshroom => {
                if let Some(c) = self.mobs.get_mut(&id) {
                    c.variant = 1 - c.variant.clamp(0, 1);
                    c.refresh = true;
                }
                self.mob_changed(id);
                return true;
            }
            _ => return false,
        };
        self.remove_mob(id);
        let new = self.add_mob(into, pos);
        if let Some(n) = self.mobs.get_mut(&new) {
            n.yaw = yaw;
            n.natural = false;
        }
        true
    }

    /// Envoie un paquet aux joueurs qui voient cette créature.
    pub(in crate::server) fn send_to_viewers(&mut self, id: i64, packet_id: u32, packet: &[u8]) {
        if self.refused_extras.contains(&packet_id) {
            return;
        }
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.mobs_seen.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, packet_id, packet);
        }
    }

    /// Un son de la créature, joué chez ceux qui la voient (sauf `except`, dont le jeu le
    /// joue déjà lui-même).
    pub(super) fn mob_sound(&mut self, id: i64, sound: &str, except: Option<SocketAddr>) {
        if self.refused_extras.contains(&bedrock::ID_LEVEL_SOUND_EVENT) {
            return;
        }
        let Some(m) = self.mobs.get(&id) else { return };
        let packet = bedrock::level_sound(sound, m.pos, m.species.id(), m.baby(), id);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| Some(**a) != except && c.mobs_seen.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_LEVEL_SOUND_EVENT, &packet);
        }
    }

    /// Créature telle que les écouteurs des plugins la voient : identifiant, sorte (le nom
    /// donné par le plugin pour une créature créée, celui du jeu sinon), position, vie, nom.
    /// Les créatures de ce monde, telles que les plugins les listent (`monde:getEntities`).
    pub(in crate::server) fn mob_snaps(mobs: &HashMap<i64, Mob>) -> Vec<crate::lua::MobSnap> {
        mobs.values()
            .filter(|m| m.dead.is_none())
            .map(|m| crate::lua::MobSnap {
                id: m.id,
                looks: m.species.id(),
                custom: m
                    .custom
                    .and_then(crate::entity::custom::get)
                    .map(|def| def.name),
                pos: m.pos,
                health: m.health.max(0.0),
                max_health: m.max_health,
                baby: m.baby(),
                name: m.label.clone(),
            })
            .collect()
    }

    pub(in crate::server) fn mob_json(&self, id: i64) -> Json {
        let Some(m) = self.mobs.get(&id) else {
            return Json::Null;
        };
        let custom = m.custom.and_then(crate::entity::custom::get);
        let n = |v: f32| Json::Num(v as f64);
        Json::Obj(vec![
            ("id".into(), Json::Num(id as f64)),
            (
                "type".into(),
                Json::Str(
                    custom
                        .as_ref()
                        .map(|def| def.name.clone())
                        .unwrap_or_else(|| m.species.id().to_string()),
                ),
            ),
            ("looks".into(), Json::Str(m.species.id().into())),
            ("custom".into(), Json::Bool(custom.is_some())),
            ("x".into(), n(m.pos.0)),
            ("y".into(), n(m.pos.1)),
            ("z".into(), n(m.pos.2)),
            ("health".into(), n(m.health.max(0.0))),
            ("maxHealth".into(), n(m.max_health)),
            ("name".into(), Json::Str(m.label.clone())),
            ("static".into(), Json::Bool(m.fixed)),
            ("invisible".into(), Json::Bool(m.hidden)),
            ("variant".into(), Json::Num(m.variant as f64)),
            ("viewDistance".into(), n(m.view)),
            ("interact".into(), Json::Str(m.interact.clone())),
            ("baby".into(), Json::Bool(m.baby())),
            ("world".into(), Json::Str(self.realm.clone())),
        ])
    }

    /// Écouteurs : une créature vient de mourir (son butin tombe juste après).
    pub(super) fn mob_died(&mut self, id: i64, killer: Option<SocketAddr>) {
        if !self.plugins.listens("CreatureDeathEvent") {
            return;
        }
        let mut fields = vec![("entity", self.mob_json(id))];
        if let Some(a) = killer {
            fields.push(("killer", self.name_json(&a)));
        }
        self.fire("CreatureDeathEvent", fields);
    }

    /// Change l'espèce d'une créature (champimeuh tondue → vache) : elle est retirée puis
    /// remontrée aux joueurs sous sa nouvelle forme, à la même place.
    pub(super) fn transform_mob(&mut self, id: i64, into: Species) {
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        m.species = into;
        m.variant = 0;
        m.max_health = m.max_health.min(into.health());
        m.health = m.health.min(m.max_health);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| c.mobs_seen.remove(&id).then_some(*a))
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
        self.mobs_dirty = true;
        // Remontrée au prochain passage de show_mobs
    }
}
