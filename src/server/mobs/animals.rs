//! La vie des animaux : âge, habitudes, amours et petits, œufs, tatou, chèvres, lamas en
//! caravane, lapins, et les manies des créatures particulières.

use super::*;

impl Server {
    /// Tatou : il s'enroule devant une menace, jette un œil de temps en temps, puis se déroule
    /// une fois rassuré (« entity_sensor », « timer » et événements de la fiche du jeu). Menace :
    /// un mort-vivant, ou un joueur qui court, chevauche ou l'a frappé, à sept blocs (deux en
    /// hauteur). Dans l'eau, en feu ou en laisse, il se déroule.
    pub(super) fn armadillo_tick(&mut self, m: &mut Mob, leashed: bool) {
        let tick = self.tick;
        let unsafe_spot =
            leashed || m.fire_until > tick || self.mob_water(m.pos.0, m.pos.1 + 0.2, m.pos.2);
        let before = m.roll;
        if m.roll != 0 && unsafe_spot {
            m.roll = 0;
        } else if (tick + m.id as u64).is_multiple_of(4) {
            let near = |p: (f32, f32, f32)| {
                (p.0 - m.pos.0).abs() <= 7.0
                    && (p.2 - m.pos.2).abs() <= 7.0
                    && (p.1 - m.pos.1).abs() <= 2.0
            };
            if m.roll_foe
                .map(|a| !self.clients.contains_key(&a))
                .unwrap_or(false)
            {
                m.roll_foe = None;
            }
            let foe = m.roll_foe;
            let threat = self
                .mobs
                .values()
                .any(|o| o.dead.is_none() && o.species.undead() && near(o.pos))
                || self.clients.iter().any(|(a, c)| {
                    c.joined
                        && c.dead.is_none()
                        && near((c.pos.0, c.pos.1 - EYE, c.pos.2))
                        && (c.sprinting || c.riding.is_some() || foe == Some(*a))
                });
            match (m.roll, threat) {
                (0, true) if m.on_ground && !unsafe_spot && m.panic == 0 => {
                    m.roll = 1;
                    m.roll_ticks = 100 + self.mob_rng.below(300);
                }
                (1 | 2, false) => {
                    m.roll = 3;
                    m.roll_ticks = 50;
                }
                (3 | 4, true) => {
                    m.roll = 1;
                    m.roll_ticks = 100 + self.mob_rng.below(300);
                }
                _ => {}
            }
        }
        if m.roll != 0 && m.roll == before {
            m.roll_ticks = m.roll_ticks.saturating_sub(1);
            if m.roll_ticks == 0 {
                // enroulé 5 à 20 s, un coup d'œil de 2,5 s ; rassuré 2,5 s, déroulé en 1,5 s
                (m.roll, m.roll_ticks) = match m.roll {
                    1 => (2, 50),
                    2 => (1, 100 + self.mob_rng.below(300)),
                    3 => (4, 30),
                    _ => (0, 0),
                };
            }
        }
        if m.roll != m.roll_sent {
            m.roll_sent = m.roll;
            if m.roll == 0 {
                m.roll_foe = None;
            } else {
                m.love = 0;
                m.target = None;
            }
            self.send_to_viewers(
                m.id,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_property(m.id, 0, m.roll as i32),
            );
        }
    }

    /// Un poussin sorti d'un œuf lancé.
    pub(in crate::server) fn hatch_chick(&mut self, at: (f32, f32, f32)) {
        if self.mobs.len() >= MAX_MOBS {
            return;
        }
        let id = self.add_mob(Species::Chicken, at);
        if let Some(m) = self.mobs.get_mut(&id) {
            m.age = -GROW_TICKS;
        }
        self.mob_changed(id);
    }

    /// Le temps qui passe : un petit grandit, un parent se repose, l'envie s'éteint. Vrai si
    /// l'apparence change (petit devenu adulte).
    pub(super) fn mob_age(&mut self, m: &mut Mob) -> bool {
        if m.love > 0 {
            m.love -= 1;
        }
        if m.age < 0 {
            m.age += 1;
            return m.age == 0;
        }
        if m.age > 0 {
            m.age -= 1;
        }
        false
    }

    /// Habitudes : la poule pond, le mouton broute (et refait sa laine).
    pub(super) fn mob_habits(&mut self, id: i64) {
        if self
            .mobs
            .get(&id)
            .map(|m| {
                matches!(
                    m.species,
                    Species::SnowGolem
                        | Species::Pufferfish
                        | Species::Axolotl
                        | Species::Allay
                        | Species::Hoglin
                        | Species::Warden
                ) && m.dead.is_none()
            })
            .unwrap_or(false)
        {
            self.special_habits(id);
        }
        let Some(m) = self.mobs.get_mut(&id) else {
            return;
        };
        // Têtard grandi : une grenouille, froide dans la neige, chaude sous les tropiques
        if m.species == Species::Tadpole && m.age == 0 {
            let (x, z) = (m.pos.0.floor() as i32, m.pos.2.floor() as i32);
            let variant = match self
                .world
                .generator()
                .vanilla()
                .map(|v| v.surface_biome_at(x, z))
            {
                Some(
                    B::SnowyPlains
                    | B::IceSpikes
                    | B::SnowyTaiga
                    | B::SnowySlopes
                    | B::Grove
                    | B::FrozenPeaks
                    | B::JaggedPeaks
                    | B::FrozenRiver
                    | B::FrozenOcean
                    | B::DeepFrozenOcean
                    | B::SnowyBeach,
                ) => 1,
                Some(
                    B::Desert
                    | B::Jungle
                    | B::SparseJungle
                    | B::BambooJungle
                    | B::MangroveSwamp
                    | B::Savanna
                    | B::SavannaPlateau
                    | B::WindsweptSavanna
                    | B::Badlands
                    | B::WoodedBadlands
                    | B::ErodedBadlands
                    | B::WarmOcean,
                ) => 2,
                _ => 0,
            };
            self.transform_mob(id, Species::Frog);
            if let Some(f) = self.mobs.get_mut(&id) {
                f.variant = variant;
                f.max_health = Species::Frog.health();
                f.health = f.max_health;
            }
            return;
        }
        match m.species {
            // Lapin : cherche de temps en temps des carottes plantées (16 blocs autour), et
            // grignote le plant arrivé dessus (il perd un stade, ou disparaît)
            Species::Rabbit if !m.baby() => {
                let (pos, garden, idle) = (m.pos, m.garden, m.target.is_none() && m.panic == 0);
                match garden {
                    Some(g) => {
                        let carrots = self.world.is_ready(g.0 >> 4, g.2 >> 4)
                            && self.block_name_of(self.world.get(g.0, g.1, g.2)).as_deref()
                                == Some("minecraft:carrots");
                        if !carrots {
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.garden = None;
                            }
                        } else if (pos.0 - g.0 as f32 - 0.5).powi(2)
                            + (pos.2 - g.2 as f32 - 0.5).powi(2)
                            < 0.8
                            && (pos.1 - g.1 as f32).abs() < 1.5
                        {
                            self.nibble_carrots(g);
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.garden = None;
                                m.target = None;
                            }
                        }
                    }
                    None if idle && self.mob_rng.below(400) == 0 => {
                        if let Some(g) = self.find_carrots(pos) {
                            if let Some(m) = self.mobs.get_mut(&id) {
                                m.garden = Some(g);
                            }
                        }
                    }
                    None => {}
                }
            }
            Species::Chicken if !m.baby() => {
                m.egg = m.egg.saturating_sub(1);
                if m.egg == 0 {
                    m.egg = 6000 + self.mob_rng.below(6000);
                    let pos = m.pos;
                    if let Some(egg) = self.item_id("egg") {
                        self.drop_item((pos.0, pos.1 + 0.3, pos.2), (0.0, 0.1, 0.0), egg, 1, 10);
                    }
                    self.mob_sound(id, bedrock::SOUND_PLOP, None);
                }
            }
            // Tatou : une écaille tombe toutes les cinq à dix minutes (« spawn_entity » du jeu)
            Species::Armadillo if !m.baby() => {
                m.egg = m.egg.saturating_sub(1);
                if m.egg == 0 {
                    m.egg = 6000 + self.mob_rng.below(6000);
                    let pos = m.pos;
                    if let Some(scute) = self.item_id("armadillo_scute") {
                        self.drop_item((pos.0, pos.1 + 0.3, pos.2), (0.0, 0.1, 0.0), scute, 1, 10);
                    }
                }
            }
            // Renifleur : de temps en temps il creuse la terre, la mousse ou la boue sous lui et
            // en sort une graine de torchefleur ou une cosse de sarracénie (table du jeu)
            Species::Sniffer if !m.baby() && m.on_ground => {
                m.egg = m.egg.saturating_sub(1);
                if m.egg == 0 {
                    m.egg = 4800 + self.mob_rng.below(4800);
                    let pos = m.pos;
                    let below = self.mob_get(
                        pos.0.floor() as i32,
                        pos.1.floor() as i32 - 1,
                        pos.2.floor() as i32,
                    );
                    let diggable = self
                        .block_name_of(below)
                        .map(|n| {
                            matches!(
                                n.trim_start_matches("minecraft:"),
                                "dirt"
                                    | "coarse_dirt"
                                    | "grass_block"
                                    | "grass"
                                    | "podzol"
                                    | "dirt_with_roots"
                                    | "moss_block"
                                    | "pale_moss_block"
                                    | "mud"
                                    | "muddy_mangrove_roots"
                            )
                        })
                        .unwrap_or(false);
                    let seed = if self.mob_rng.below(2) == 0 {
                        "torchflower_seeds"
                    } else {
                        "pitcher_pod"
                    };
                    if diggable {
                        if let Some(item) = self.item_id(seed) {
                            self.drop_item(
                                (pos.0, pos.1 + 0.3, pos.2),
                                (0.0, 0.15, 0.0),
                                item,
                                1,
                                10,
                            );
                        }
                    }
                }
            }
            Species::Sheep
                if m.on_ground && self.mob_rng.below(if m.baby() { 50 } else { 1000 }) == 0 =>
            {
                let (x, y, z) = (
                    m.pos.0.floor() as i32,
                    m.pos.1.floor() as i32,
                    m.pos.2.floor() as i32,
                );
                let g = &self.world.generator().blocks;
                let (short_grass, air, grass, dirt) = (g.short_grass, g.air, g.grass, g.dirt);
                let feet = self.mob_get(x, y, z);
                let below = self.mob_get(x, y - 1, z);
                let eaten = if feet == short_grass {
                    self.world.set(x, y, z, air);
                    self.broadcast(
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(x, y, z, air),
                        None,
                    );
                    true
                } else if below == grass {
                    self.world.set(x, y - 1, z, dirt);
                    self.broadcast(
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(x, y - 1, z, dirt),
                        None,
                    );
                    true
                } else {
                    false
                };
                if eaten {
                    let mut changed = false;
                    if let Some(m) = self.mobs.get_mut(&id) {
                        m.target = None;
                        if m.sheared {
                            m.sheared = false;
                            changed = true;
                        }
                        if m.age < 0 {
                            m.age = (m.age + 1200).min(-1);
                        }
                    }
                    self.send_to_viewers(
                        id,
                        bedrock::ID_ACTOR_EVENT,
                        &bedrock::actor_event(id, bedrock::EVENT_EAT_GRASS, 0),
                    );
                    if changed {
                        self.mob_changed(id);
                    }
                }
            }
            _ => {}
        }
    }

    /// Un plant de carottes à moins de 16 blocs (même hauteur à un bloc près).
    pub(super) fn find_carrots(&self, pos: (f32, f32, f32)) -> Option<(i32, i32, i32)> {
        let (x0, y0, z0) = (
            pos.0.floor() as i32,
            pos.1.floor() as i32,
            pos.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dx in -16..=16 {
            for dz in -16..=16 {
                let (x, z) = (x0 + dx, z0 + dz);
                if !self.world.is_ready(x >> 4, z >> 4) {
                    continue;
                }
                for dy in -1..=1 {
                    let y = y0 + dy;
                    if self.block_name_of(self.world.get(x, y, z)).as_deref()
                        == Some("minecraft:carrots")
                    {
                        let d = dx * dx + dz * dz;
                        if best.map(|b| d < b.1).unwrap_or(true) {
                            best = Some(((x, y, z), d));
                        }
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    /// Le lapin grignote un plant de carottes : il perd un stade de croissance, ou disparaît.
    pub(super) fn nibble_carrots(&mut self, g: (i32, i32, i32)) {
        let state = self.world.get(g.0, g.1, g.2);
        let next = match self.data.as_ref().and_then(|d| d.prop(state, "growth")) {
            Some(crate::data::Prop::Int(n)) if n > 0 => self
                .data
                .as_ref()
                .and_then(|d| d.with_props(state, &[("growth", crate::data::Prop::Int(n - 1))])),
            _ => Some(self.world.air),
        };
        if let Some(next) = next {
            self.world.set(g.0, g.1, g.2, next);
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(g.0, g.1, g.2, next),
                None,
            );
        }
    }

    /// Chèvre qui a foncé dans un bloc : sur du bois, de la pierre, un minerai ou de la glace
    /// compacte, une de ses cornes tombe (deux au plus).
    pub(super) fn goat_impact(&mut self, m: &mut Mob, dx: f32, dz: f32) {
        let (x, y, z) = (
            (m.pos.0 + dx * 0.9).floor() as i32,
            m.pos.1.floor() as i32,
            (m.pos.2 + dz * 0.9).floor() as i32,
        );
        let hard = [y, y + 1].iter().any(|&yy| {
            self.block_name_of(self.world.get(x, yy, z))
                .map(|n| {
                    n.ends_with("_log")
                        || n.ends_with("_ore")
                        || n == "minecraft:stone"
                        || n == "minecraft:packed_ice"
                        || n.ends_with("_stem")
                })
                .unwrap_or(false)
        });
        if hard && m.horns > 0 && !m.baby() {
            m.horns -= 1;
            if let Some(horn) = self.item_id("goat_horn") {
                self.drop_item(
                    (m.pos.0, m.pos.1 + 0.8, m.pos.2),
                    (-dx * 0.2, 0.25, -dz * 0.2),
                    horn,
                    1,
                    10,
                );
            }
            self.mobs_dirty = true;
        }
    }

    /// Lama : celui qu'il peut suivre en caravane (à moins de 8 blocs, tenu en laisse ou déjà
    /// dans une file, sans boucle, 10 lamas au plus, un seul suiveur chacun).
    pub(super) fn caravan_leader(&self, m: &Mob) -> Option<(i64, f32, f32)> {
        let depth = |mut id: i64| -> Option<usize> {
            for n in 0..10 {
                let o = self.mobs.get(&id)?;
                if o.id == m.id {
                    return None; // boucle
                }
                if matches!(o.leash, Some(Leash::Player(_))) {
                    return Some(n);
                }
                id = o.caravan?;
            }
            None
        };
        self.mobs
            .values()
            .filter(|o| o.id != m.id && o.species == Species::Llama && o.dead.is_none())
            .filter(|o| (o.pos.0 - m.pos.0).powi(2) + (o.pos.2 - m.pos.2).powi(2) < 64.0)
            .filter(|o| {
                !self
                    .mobs
                    .values()
                    .any(|f| f.id != m.id && f.caravan == Some(o.id))
            })
            .filter(|o| depth(o.id).map(|d| d < 9).unwrap_or(false))
            .min_by(|a, b| {
                let d = |o: &Mob| (o.pos.0 - m.pos.0).powi(2) + (o.pos.2 - m.pos.2).powi(2);
                // Celui qu'il suivait déjà d'abord
                (Some(a.id) != m.caravan)
                    .cmp(&(Some(b.id) != m.caravan))
                    .then(d(a).total_cmp(&d(b)))
            })
            .map(|o| (o.id, o.pos.0, o.pos.2))
    }

    /// Petit : position d'un adulte de son espèce entre 3 et 8 blocs (il le rejoint).
    pub(super) fn parent_of(&self, m: &Mob) -> Option<(f32, f32)> {
        if !m.baby() {
            return None;
        }
        let near = self
            .mobs
            .values()
            .filter(|o| o.species == m.species && !o.baby() && o.dead.is_none())
            .map(|o| {
                (
                    o.pos.0,
                    o.pos.2,
                    (o.pos.0 - m.pos.0).powi(2) + (o.pos.2 - m.pos.2).powi(2),
                )
            })
            .filter(|o| o.2 < 64.0)
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        (near.2 > 9.0).then_some((near.0, near.1))
    }

    /// Position d'un autre animal de la même espèce, adulte et amoureux, à moins de 8 blocs.
    pub(super) fn partner_of(&self, m: &Mob) -> Option<(f32, f32)> {
        if m.love == 0 || m.baby() {
            return None;
        }
        self.mobs
            .values()
            .filter(|o| {
                o.id != m.id
                    && mate(m.species, o.species).is_some()
                    && o.love > 0
                    && !o.baby()
                    && o.dead.is_none()
            })
            .map(|o| {
                (
                    o.pos.0,
                    o.pos.2,
                    (o.pos.0 - m.pos.0).powi(2) + (o.pos.2 - m.pos.2).powi(2),
                )
            })
            .filter(|o| o.2 < 64.0)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|o| (o.0, o.1))
    }

    /// Deux amoureux qui se touchent ont un petit.
    pub(super) fn breed(&mut self) {
        let lovers: Vec<(i64, Species, (f32, f32, f32))> = self
            .mobs
            .values()
            .filter(|m| m.love > 0 && !m.baby() && m.dead.is_none())
            .map(|m| (m.id, m.species, m.pos))
            .collect();
        let mut done: HashSet<i64> = HashSet::new();
        for (i, a) in lovers.iter().enumerate() {
            for b in &lovers[i + 1..] {
                let Some(kind) = mate(a.1, b.1) else { continue };
                // (les grenouilles pondent : ce sont des têtards qui naissent, dans l'eau voisine)
                let kind = if kind == Species::Frog {
                    Species::Tadpole
                } else {
                    kind
                };
                if done.contains(&a.0) || done.contains(&b.0) {
                    continue;
                }
                let d = (a.2 .0 - b.2 .0).powi(2)
                    + (a.2 .1 - b.2 .1).powi(2)
                    + (a.2 .2 - b.2 .2).powi(2);
                if d > 1.6 * 1.6 {
                    continue;
                }
                done.insert(a.0);
                done.insert(b.0);
                for id in [a.0, b.0] {
                    if let Some(m) = self.mobs.get_mut(&id) {
                        m.love = 0;
                        m.age = BREED_COOLDOWN;
                    }
                    self.mob_changed(id);
                }
                let at = (
                    (a.2 .0 + b.2 .0) / 2.0,
                    a.2 .1.max(b.2 .1),
                    (a.2 .2 + b.2 .2) / 2.0,
                );
                // L'éleveur (le joueur le plus proche, à 10 blocs au plus) y gagne de l'expérience
                let near = |c: &Client| {
                    (c.pos.0 - at.0).powi(2) + (c.pos.1 - at.1).powi(2) + (c.pos.2 - at.2).powi(2)
                };
                let breeder = self
                    .clients
                    .iter()
                    .filter(|(_, c)| c.joined && c.dead.is_none() && near(c) < 100.0)
                    .min_by(|x, y| near(x.1).total_cmp(&near(y.1)))
                    .map(|(a, _)| *a);
                if breeder.is_some() {
                    let xp = self.xp_between(1, 7);
                    self.drop_xp((at.0, at.1 + 0.5, at.2), xp);
                }
                // Le petit tient de l'un de ses parents (couleur de laine, pelage, robe) ; le motif
                // de la robe d'un poulain vient de l'un ou l'autre
                let (color, mut variant) = self
                    .mobs
                    .get(&if self.mob_rng.below(2) == 0 { a.0 } else { b.0 })
                    .map(|m| (m.color, m.variant))
                    .unwrap_or((0, 0));
                let mark = self
                    .mobs
                    .get(&if self.mob_rng.below(2) == 0 { a.0 } else { b.0 })
                    .map(|m| m.mark)
                    .unwrap_or(0);
                match kind {
                    // Champimeuh : très rarement (1 sur 1024) l'autre couleur que ses parents
                    Species::Mooshroom if self.mob_rng.below(1024) == 0 => {
                        variant = 1 - variant.clamp(0, 1)
                    }
                    Species::Goat => variant = (self.mob_rng.below(100) < 2) as i32,
                    Species::Mule => variant = 0,
                    _ => {}
                }
                // Qualités des parents (montures) : le petit tient de leur moyenne et d'un tirage
                let stats = |s: &Self, id: i64| {
                    s.mobs
                        .get(&id)
                        .map(|m| (m.max_health, m.move_speed, m.jump))
                        .unwrap_or((0.0, 0.0, 0.0))
                };
                let (pa, pb) = (stats(self, a.0), stats(self, b.0));
                let wolf_owner = self.mobs.get(&a.0).and_then(|m| m.owner.clone());
                // Tortues : la mère pond de un à quatre œufs sur le sable voisin (8 blocs), qui
                // écloront plus tard ; pas de sable, pas de ponte
                if kind == Species::Turtle {
                    self.lay_turtle_eggs(at);
                    self.send_to_viewers(
                        a.0,
                        bedrock::ID_ACTOR_EVENT,
                        &bedrock::actor_event(a.0, bedrock::EVENT_LOVE_PARTICLES, 0),
                    );
                    continue;
                }
                // Grenouilles : la mère pond du frai à la surface de l'eau voisine, qui éclora
                // plus tard (sans eau, les têtards naissent tout de suite)
                if kind == Species::Tadpole && self.lay_frogspawn(at) {
                    self.send_to_viewers(
                        a.0,
                        bedrock::ID_ACTOR_EVENT,
                        &bedrock::actor_event(a.0, bedrock::EVENT_LOVE_PARTICLES, 0),
                    );
                    continue;
                }
                let baby = self.add_mob(kind, at);
                if let Some(m) = self.mobs.get_mut(&baby) {
                    m.age = -GROW_TICKS;
                    m.color = color;
                    m.variant = variant;
                    m.mark = if kind == Species::Horse { mark } else { 0 };
                    if kind.pet() {
                        // Petit de compagnons apprivoisés : apprivoisé, au même maître
                        m.tamed = true;
                        m.owner = wolf_owner.clone();
                        if kind == Species::Wolf {
                            m.max_health = WOLF_TAMED_HEALTH;
                            m.health = m.max_health;
                        }
                    }
                    if kind.mount() {
                        // Né de parents apprivoisés : apprivoisé lui aussi, comme dans le jeu
                        m.tamed = true;
                        if kind == Species::Horse {
                            // (vie, vitesse, saut) : la moyenne des deux parents et d'un tirage
                            m.max_health = ((pa.0 + pb.0 + m.max_health) / 3.0)
                                .round()
                                .clamp(15.0, 30.0);
                            m.health = m.max_health;
                            m.move_speed =
                                ((pa.1 + pb.1 + m.move_speed) / 3.0).clamp(0.1125, 0.3375);
                            m.jump = ((pa.2 + pb.2 + m.jump) / 3.0).clamp(0.4, 1.0);
                        }
                    }
                }
                if kind == Species::Tadpole {
                    // Le frai : deux à six têtards en tout, dans l'eau la plus proche (4 blocs)
                    let (bx, by, bz) = (
                        at.0.floor() as i32,
                        at.1.floor() as i32,
                        at.2.floor() as i32,
                    );
                    let pond = (-4..=4)
                        .flat_map(|dx| {
                            (-2..=1).flat_map(move |dy| (-4..=4).map(move |dz| (dx, dy, dz)))
                        })
                        .filter(|(dx, dy, dz)| {
                            self.mob_water(
                                (bx + dx) as f32 + 0.5,
                                (by + dy) as f32 + 0.5,
                                (bz + dz) as f32 + 0.5,
                            )
                        })
                        .min_by_key(|(dx, dy, dz)| dx * dx + dy * dy + dz * dz);
                    let spot = pond
                        .map(|(dx, dy, dz)| {
                            (
                                (bx + dx) as f32 + 0.5,
                                (by + dy) as f32 + 0.2,
                                (bz + dz) as f32 + 0.5,
                            )
                        })
                        .unwrap_or(at);
                    if let Some(m) = self.mobs.get_mut(&baby) {
                        m.pos = spot;
                        m.sent = (f32::MAX, 0.0, 0.0);
                    }
                    for _ in 0..1 + self.mob_rng.below(5) {
                        if self.mobs.len() < MAX_MOBS {
                            let (ox, oz) = (
                                (self.mob_rng.unit() as f32 - 0.5) * 0.6,
                                (self.mob_rng.unit() as f32 - 0.5) * 0.6,
                            );
                            self.add_mob(Species::Tadpole, (spot.0 + ox, spot.1, spot.2 + oz));
                        }
                    }
                }
                self.send_to_viewers(
                    a.0,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(a.0, bedrock::EVENT_LOVE_PARTICLES, 0),
                );
            }
        }
    }

    /// Habitudes propres à quelques espèces, chaque tick (le plus lourd une fois par seconde,
    /// décalé d'une créature à l'autre) :
    ///
    /// - golem de neige : il lance des boules de neige aux monstres (10 blocs), laisse une
    ///   traînée de neige là où il fait froid, et fond dans les biomes chauds ;
    /// - poisson-globe : il empoisonne qui le frôle ;
    /// - axolotl : il chasse poissons, calamars et noyés dans l'eau ;
    /// - allay : il rapporte à son joueur les objets pareils à celui qu'on lui a confié ;
    /// - hoglin : il fuit le champignon biscornu.
    pub(super) fn special_habits(&mut self, id: i64) {
        let Some(m) = self.mobs.get(&id).cloned() else {
            return;
        };
        let second = (self.tick + id.unsigned_abs()).is_multiple_of(20);
        let near2 = |p: (f32, f32, f32)| {
            (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2)
        };
        match m.species {
            Species::SnowGolem => {
                let (x, y, z) = (
                    m.pos.0.floor() as i32,
                    m.pos.1.floor() as i32,
                    m.pos.2.floor() as i32,
                );
                let biome = self
                    .world
                    .generator()
                    .vanilla()
                    .map(|v| v.surface_biome_at(x, z));
                let hot = matches!(
                    biome,
                    Some(
                        B::Desert
                            | B::Savanna
                            | B::SavannaPlateau
                            | B::WindsweptSavanna
                            | B::Badlands
                            | B::WoodedBadlands
                            | B::ErodedBadlands
                            | B::Jungle
                            | B::SparseJungle
                            | B::BambooJungle
                            | B::MangroveSwamp
                    )
                ) || self.other_dimension();
                if second && hot {
                    self.hit_mob(id, m.pos, 1.0, Attacker::Mob(id));
                    return;
                }
                // La traînée de neige (une couche, sur un sol plein, là où il fait froid)
                if !hot
                    && m.on_ground
                    && self.mob_get(x, y, z) == self.world.air
                    && !self.mob_free(x, y - 1, z)
                {
                    let below = self
                        .block_name_of(self.mob_get(x, y - 1, z))
                        .unwrap_or_default();
                    if !below.contains("snow")
                        && !below.contains("water")
                        && !below.contains("leaves")
                    {
                        if let Some(snow) = self
                            .data
                            .as_ref()
                            .and_then(|d| d.default_state("minecraft:snow_layer"))
                        {
                            self.change_block((x, y, z), snow);
                        }
                    }
                }
                if second {
                    let foe = self
                        .mobs
                        .values()
                        .filter(|t| {
                            t.dead.is_none()
                                && t.species.hostile().is_some()
                                && !t.species.neutral()
                                && t.species != Species::Creeper
                                && near2(t.pos) < 10.0 * 10.0
                        })
                        .min_by(|a, b| near2(a.pos).total_cmp(&near2(b.pos)))
                        .map(|t| (t.pos, t.size().1, t.species));
                    if let Some((p, h, kind)) = foe {
                        // (seul le blaze en souffre : 3 points)
                        let damage = if kind == Species::Blaze { 3.0 } else { 0.0 };
                        self.mob_shoots(
                            &m,
                            "minecraft:snowball",
                            (p.0, p.1 + h * 0.6, p.2),
                            damage,
                            "un golem de neige",
                        );
                        if let Some(g) = self.mobs.get_mut(&id) {
                            g.yaw = (-(p.0 - m.pos.0))
                                .atan2(p.2 - m.pos.2)
                                .to_degrees()
                                .rem_euclid(360.0);
                        }
                    }
                }
            }
            Species::Pufferfish if second => {
                let victims: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(_, c)| {
                        c.joined
                            && c.dead.is_none()
                            && c.mode.takes_damage()
                            && near2((c.pos.0, c.pos.1 - 1.0, c.pos.2)) < 2.5 * 2.5
                    })
                    .map(|(a, _)| *a)
                    .collect();
                for a in victims {
                    self.hurt(&a, 1.0, Cause::Mob("un poisson-globe"));
                    self.give_effect(&a, super::effects::POISON, 0, 120, true);
                }
            }
            Species::Axolotl => {
                let water = self.world.generator().blocks.water;
                if self.mob_get(
                    m.pos.0.floor() as i32,
                    m.pos.1.floor() as i32,
                    m.pos.2.floor() as i32,
                ) != water
                {
                    return;
                }
                let prey = self
                    .mobs
                    .values()
                    .filter(|t| {
                        t.dead.is_none()
                            && matches!(
                                t.species,
                                Species::Cod
                                    | Species::Salmon
                                    | Species::TropicalFish
                                    | Species::Pufferfish
                                    | Species::Squid
                                    | Species::GlowSquid
                                    | Species::Drowned
                                    | Species::Tadpole
                            )
                            && near2(t.pos) < 8.0 * 8.0
                    })
                    .min_by(|a, b| near2(a.pos).total_cmp(&near2(b.pos)))
                    .map(|t| (t.id, t.pos));
                if let Some((pid, p)) = prey {
                    if let Some(a) = self.mobs.get_mut(&id) {
                        a.target = Some((p.0, p.2));
                        a.anchor_y = p.1;
                    }
                    if near2(p) < 1.5 * 1.5 && m.bite_in == 0 {
                        if let Some(a) = self.mobs.get_mut(&id) {
                            a.bite_in = 20;
                        }
                        self.hit_mob(pid, p, 2.0, Attacker::Mob(id));
                    }
                }
                if let Some(a) = self.mobs.get_mut(&id) {
                    a.bite_in = a.bite_in.saturating_sub(1);
                }
            }
            Species::Allay => {
                let Some(owner) = m.owner.clone() else { return };
                let Some((wanted, carried)) = m.items.first().cloned().flatten() else {
                    return;
                };
                let master = self
                    .clients
                    .iter()
                    .find(|(_, c)| {
                        c.joined && c.dead.is_none() && c.name.as_deref() == Some(owner.as_str())
                    })
                    .map(|(a, c)| (*a, (c.pos.0, c.pos.1 - EYE, c.pos.2)));
                let item = self.item_id(&wanted);
                // Il porte déjà ce qu'il a trouvé : il le rapporte et le lâche près du joueur
                if carried > 1 {
                    if let Some((_, p)) = master {
                        if near2(p) < 3.0 * 3.0 {
                            if let Some(it) = item {
                                let d = near2(p).sqrt().max(0.1);
                                let stack = m.stack_at(0, it, carried - 1);
                                self.drop_stack(
                                    m.pos,
                                    ((p.0 - m.pos.0) / d * 0.2, 0.2, (p.2 - m.pos.2) / d * 0.2),
                                    stack,
                                    40,
                                );
                            }
                            if let Some(a) = self.mobs.get_mut(&id) {
                                a.items[0] = Some((wanted.clone(), 1));
                            }
                        } else if let Some(a) = self.mobs.get_mut(&id) {
                            a.target = Some((p.0, p.2));
                            a.anchor_y = p.1 + 1.5;
                        }
                    }
                    return;
                }
                // Sinon il cherche, à 32 blocs, un objet pareil au sol : de la même variante, avec
                // la même usure, les mêmes enchantements et le même nom (il rapporte tout sous la
                // forme de l'objet confié : il effaçait sinon ce que les autres avaient en propre)
                let Some(it) = item else { return };
                let like = m.stack_at(0, it, 1);
                let found = self
                    .ground
                    .iter()
                    .filter(|(_, g)| {
                        g.item == it
                            && (g.meta, g.damage, g.ench, g.label)
                                == (like.meta, like.damage, like.ench, like.label)
                            && g.pickup_at <= self.tick
                            && near2(g.body.pos) < 32.0 * 32.0
                    })
                    .min_by(|a, b| near2(a.1.body.pos).total_cmp(&near2(b.1.body.pos)))
                    .map(|(gid, g)| (*gid, g.body.pos, g.count));
                match found {
                    Some((gid, p, count)) if near2(p) < 1.5 * 1.5 => {
                        self.remove_ground_item(gid, Some(id));
                        if let Some(a) = self.mobs.get_mut(&id) {
                            a.items[0] = Some((
                                wanted.clone(),
                                (carried as u32 + count as u32).min(65) as u8,
                            ));
                        }
                    }
                    Some((_, p, _)) => {
                        if let Some(a) = self.mobs.get_mut(&id) {
                            a.target = Some((p.0, p.2));
                            a.anchor_y = p.1 + 0.5;
                        }
                    }
                    // (rien à chercher : il reste près de son joueur)
                    None => {
                        if let (Some((_, p)), Some(a)) = (master, self.mobs.get_mut(&id)) {
                            if near2(p) > 6.0 * 6.0 {
                                a.target = Some((p.0, p.2));
                                a.anchor_y = p.1 + 1.5;
                            }
                        }
                    }
                }
            }
            Species::Warden => self.warden_habits(id),
            Species::Hoglin if second => {
                // Le champignon biscornu (et les portails, les ancres de réapparition) à 7
                // blocs : il fuit
                let (x, y, z) = (
                    m.pos.0.floor() as i32,
                    m.pos.1.floor() as i32,
                    m.pos.2.floor() as i32,
                );
                let scary = (-7..=7).any(|dx| {
                    (-2..=2).any(|dy| {
                        (-7..=7).any(|dz| {
                            let s = self.mob_get(x + dx, y + dy, z + dz);
                            s != self.world.air
                                && self
                                    .block_name_of(s)
                                    .map(|n| {
                                        n == "minecraft:warped_fungus"
                                            || n == "minecraft:portal"
                                            || n == "minecraft:respawn_anchor"
                                    })
                                    .unwrap_or(false)
                        })
                    })
                });
                if scary {
                    if let Some(h) = self.mobs.get_mut(&id) {
                        h.attack = None;
                        h.panic = 60;
                    }
                }
            }
            _ => {}
        }
    }

    /// Ponte d'une tortue : le sable le plus proche (8 blocs, de l'air au-dessus) reçoit de un à
    /// quatre œufs.
    pub(super) fn lay_turtle_eggs(&mut self, at: (f32, f32, f32)) {
        let Some(sand) = self
            .data
            .as_ref()
            .and_then(|d| d.default_state("minecraft:sand"))
        else {
            return;
        };
        let air = self.world.air;
        let (bx, by, bz) = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        let spot = (-8..=8)
            .flat_map(|dx| {
                (-3..=3).flat_map(move |dy| (-8..=8).map(move |dz| (bx + dx, by + dy, bz + dz)))
            })
            .filter(|&(x, y, z)| {
                self.world.is_ready(x >> 4, z >> 4)
                    && self.mob_get(x, y, z) == sand
                    && self.mob_get(x, y + 1, z) == air
                    && self.mob_get(x, y + 2, z) == air
            })
            .min_by_key(|&(x, y, z)| (x - bx).pow(2) + (y - by).pow(2) + (z - bz).pow(2));
        let Some((x, y, z)) = spot else { return };
        let count = ["one_egg", "two_egg", "three_egg", "four_egg"][self.mob_rng.below(4) as usize];
        let state = self.data.as_ref().and_then(|d| {
            d.default_state("minecraft:turtle_egg").and_then(|e| {
                d.with_props(
                    e,
                    &[(
                        "turtle_egg_count",
                        crate::data::Prop::Str(count.to_string()),
                    )],
                )
            })
        });
        if let Some(egg) = state {
            self.change_block((x, y + 1, z), egg);
        }
    }

    /// Un bébé tortue sort de son œuf.
    pub(in crate::server) fn hatch_turtle(&mut self, at: (f32, f32, f32)) {
        if self.mobs.len() >= MAX_MOBS {
            return;
        }
        let id = self.add_mob(Species::Turtle, at);
        if let Some(m) = self.mobs.get_mut(&id) {
            m.age = -GROW_TICKS;
        }
    }
}
