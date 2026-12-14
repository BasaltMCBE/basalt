//! La redstone branchée au serveur : le moteur (`world::redstone`) calcule les signaux, le
//! serveur montre les blocs changés aux joueurs et fait ce que le moteur ne sait pas faire
//! seul : amorcer une TNT, lancer l'objet d'un distributeur ou d'un dropper, jouer la note
//! d'un bloc musical, montrer un piston sorti. Les entonnoirs passent aussi par ici : ils
//! font descendre les objets d'un conteneur à l'autre et ramassent ce qui tombe dessus.

use super::*;
use crate::world::redstone::{self, Action};

type Pos = (i32, i32, i32);

/// Un entonnoir déplace un objet toutes les 8 ticks, comme dans le jeu.
const HOPPER_EVERY: u64 = 8;
/// Entonnoirs traités au plus par passage.
const MAX_HOPPERS: usize = 4096;
/// Les capteurs de lumière se relisent une fois par seconde.
const DAYLIGHT_EVERY: u64 = 20;
/// Pistons sortis suivis au plus (pour les montrer aux joueurs qui arrivent).
const MAX_PISTONS: usize = 8192;

/// Case donnée par `hopper_source` pour le contenu d'un wagonnet.
const CART_SLOT: usize = usize::MAX;

impl Server {
    /// Un bloc a changé : la redstone autour sera revue.
    pub(super) fn redstone_changed(&mut self, pos: Pos) {
        if let Some(r) = self.redstone.as_mut() {
            r.block_changed(pos);
        }
    }

    /// Une poudre vient d'être posée en `pos` (ou un bloc à côté d'elle) : elle et ses voisines
    /// prennent leur forme tout de suite, envoyée avec la pose (vu en jeu : pendant un tick, la
    /// poudre apparaissait en croix avant de se relier). Le courant suit au tick.
    pub(super) fn shape_wires_now(&mut self, pos: Pos) {
        if !self.cfg.vanilla.redstone {
            return;
        }
        let (Some(data), Some(engine)) = (self.data.clone(), self.redstone.as_ref()) else {
            return;
        };
        let mut spots = vec![pos];
        for dy in -1..=1 {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                spots.push((pos.0 + dx, pos.1 + dy, pos.2 + dz));
            }
        }
        let mut shaped = Vec::new();
        for p in spots {
            if !crate::world::World::in_bounds(p.1) {
                continue;
            }
            if let Some(next) = engine.wire_shape_now(&self.world, &data, p) {
                shaped.push((p, next));
            }
        }
        for (p, next) in shaped {
            if self.world.set(p.0, p.1, p.2, next) && p != pos {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(p.0, p.1, p.2, next),
                    None,
                );
            }
        }
    }

    /// Chaque tick : plaques de pression, signaux, et ce qu'ils déclenchent.
    pub(super) fn redstone_tick(&mut self) {
        // Les blocs changés depuis le tick précédent : les colonnes de bulles suivent, puis la
        // redstone les relit
        self.world.track_changes = true;
        let changes = self.world.take_changes();
        for p in &changes {
            if self.bubble_relevant(*p) {
                self.bubbles_changed(*p);
                self.bubbles_changed((p.0, p.1 + 1, p.2));
            }
        }
        if !self.cfg.vanilla.redstone {
            return;
        }
        if let Some(engine) = self.redstone.as_mut() {
            for p in changes {
                engine.block_changed(p);
            }
        }
        let Some(data) = self.data.clone() else {
            return;
        };
        let Some(mut engine) = self.redstone.take() else {
            return;
        };
        let mut feet = self.feet_on_blocks();
        // (les wagonnets enfoncent les rails détecteurs)
        feet.extend(self.carts.values().map(|k| {
            (
                (
                    k.pos.0.floor() as i32,
                    k.pos.1.floor() as i32,
                    k.pos.2.floor() as i32,
                ),
                false,
            )
        }));
        engine.step_on(&mut self.world, &data, self.tick, &feet);
        // (les pistons ne bougent qu'à la distance de simulation des joueurs)
        let near: Vec<(i32, i32)> = self
            .clients
            .values()
            .filter(|c| c.joined && c.stage == Stage::InGame)
            .map(|c| ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4))
            .collect();
        engine.simulated = Some((near, self.cfg.tick_distance.max(1)));
        engine.ask_pistons = self.plugins.listens("BlockPistonExtendEvent")
            || self.plugins.listens("BlockPistonRetractEvent");
        let (mut changed, mut actions) = engine.tick(&mut self.world, &data, self.tick);
        // Les pistons qui vont bouger attendent l'accord des plugins (zones protégées…)
        let asks: Vec<Action> = actions
            .iter()
            .filter(|a| matches!(a, Action::PistonAsk { .. }))
            .cloned()
            .collect();
        for ask in asks {
            let Action::PistonAsk {
                pos,
                face,
                sticky,
                extend,
                moved,
            } = ask
            else {
                continue;
            };
            let event = if extend {
                "BlockPistonExtendEvent"
            } else {
                "BlockPistonRetractEvent"
            };
            let refused = self.plugins.listens(event) && {
                let state = self.world.get(pos.0, pos.1, pos.2);
                let blocks = moved
                    .iter()
                    .map(|p| self.block_json(self.world.get(p.0, p.1, p.2), *p))
                    .collect();
                let fields = vec![
                    ("block", self.block_json(state, pos)),
                    ("face", Json::Num(face as f64)),
                    ("sticky", Json::Bool(sticky)),
                    ("blocks", Json::Arr(blocks)),
                    ("world", Json::Str(self.realm.clone())),
                ];
                cancelled(&self.fire(event, fields))
            };
            if !refused {
                let (c, a) = engine.perform_piston(&mut self.world, &data, self.tick, pos);
                changed.extend(c);
                actions.extend(a);
            }
        }
        self.redstone = Some(engine);
        let air = self.world.air;
        // Les plugins apprennent ce que le courant a changé (la poudre exceptée : elle change
        // à chaque signal)
        let mut told: Vec<(Pos, u32)> = Vec::new();
        if self.plugins.listens("BlockRedstoneEvent") {
            told = changed
                .iter()
                .filter(|(_, _, _, s)| {
                    *s != air && data.block_name(*s) != Some("minecraft:redstone_wire")
                })
                .map(|(x, y, z, s)| ((*x, *y, *z), *s))
                .take(256)
                .collect();
        }
        for (x, y, z, state) in changed {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, state),
                None,
            );
            if let Some(l) = self.liquids.as_mut() {
                l.block_changed(&self.world, self.tick, (x, y, z));
            }
            if state == air {
                // (un piston qui rentre : ce qui reposait sur sa tête tombe)
                self.support_check((x, y, z));
            }
        }
        for action in actions {
            match action {
                Action::Prime(p) => {
                    self.prime_tnt(p, 80);
                }
                Action::Toggled(p, state) => self.toggled_sound(p, state),
                Action::Note(p) => self.play_note(p),
                Action::CommandPower(p, on) => self.command_block_power(p, on),
                Action::Dispense { pos, face, dropper } => self.dispense(pos, face, dropper),
                Action::Craft(pos) => self.crafter_craft(pos),
                Action::Piston {
                    pos,
                    face,
                    sticky,
                    extended,
                } => {
                    // (les plugins ont été consultés avant le mouvement : Action::PistonAsk)
                    self.show_piston(pos, face, sticky, extended);
                }
                Action::PistonAsk { .. } => {}
                Action::Crushed(p, state) => self.crushed_by_piston(p, state),
                Action::PluginPower(pos, power, before) => {
                    if self.plugins.listens("BlockRedstoneEvent") {
                        let state = self.world.get(pos.0, pos.1, pos.2);
                        let fields = vec![
                            ("block", self.block_json(state, pos)),
                            ("power", Json::Num(power as f64)),
                            ("oldPower", Json::Num(before as f64)),
                            ("world", Json::Str(self.realm.clone())),
                        ];
                        self.fire("BlockRedstoneEvent", fields);
                    }
                }
            }
        }
        for (pos, state) in told {
            let power = self
                .redstone
                .as_ref()
                .map(|r| r.power_at(&self.world, &data, pos))
                .unwrap_or(0);
            let fields = vec![
                ("block", self.block_json(state, pos)),
                ("power", Json::Num(power as f64)),
                ("world", Json::Str(self.realm.clone())),
            ];
            self.fire("BlockRedstoneEvent", fields);
        }
        if self.tick % HOPPER_EVERY == 5 {
            self.hoppers_tick();
        }
        if self.tick % DAYLIGHT_EVERY == 7 {
            self.daylight_tick();
        }
        self.trapped_chests_tick();
    }

    /// Un piston a détruit un bloc (citrouille, fleur, torche…) : il se casse comme à la main,
    /// avec ses objets, et ce qui s'y appuyait suit.
    fn crushed_by_piston(&mut self, p: Pos, state: u32) {
        let centre = (p.0 as f32 + 0.5, p.1 as f32 + 0.5, p.2 as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_DESTROY, centre, state as i32),
        );
        // (une porte : seule la moitié basse rend l'objet)
        let upper = self
            .data
            .as_ref()
            .map(|d| d.prop(state, "upper_block_bit") == Some(crate::data::Prop::Int(1)))
            .unwrap_or(false);
        if !upper {
            for (item, count) in self.natural_drops(state) {
                self.drop_item(centre, (0.0, 0.1, 0.0), item, count, 10);
            }
        }
        self.support_check(p);
    }

    /// Les capteurs de lumière relisent le ciel : la lumière du ciel qui leur arrive, l'heure
    /// (la course du soleil) et la pluie, avec la formule du jeu.
    pub(super) fn daylight_tick(&mut self) {
        let Some(data) = self.data.clone() else {
            return;
        };
        let detectors: Vec<(Pos, bool)> = self
            .world
            .tiles
            .positions()
            .into_iter()
            .filter_map(|p| {
                let name = data.block_name(self.world.get(p.0, p.1, p.2))?;
                match name {
                    "minecraft:daylight_detector" => Some((p, false)),
                    "minecraft:daylight_detector_inverted" => Some((p, true)),
                    _ => None,
                }
            })
            .take(MAX_HOPPERS)
            .collect();
        if detectors.is_empty() {
            return;
        }
        let time = self.world_time();
        let (rain, thunder) = match self.weather.sky {
            weather::Sky::Clear => (0.0, 0.0),
            weather::Sky::Rain => (1.0, 0.0),
            weather::Sky::Thunder => (1.0, 1.0),
        };
        // (au Nether et dans l'End, pas de ciel)
        let skyless = matches!(
            self.world.generator().kind,
            crate::world::generator::Kind::Nether | crate::world::generator::Kind::End
        );
        let Some(mut engine) = self.redstone.take() else {
            return;
        };
        for (pos, inverted) in detectors {
            let sky = if skyless {
                0
            } else {
                self.light_at(pos.0, pos.1, pos.2).sky
            };
            let level = redstone::daylight_signal(sky, time, rain, thunder, inverted);
            engine.set_daylight(&mut self.world, &data, self.tick, pos, level);
        }
        self.redstone = Some(engine);
    }

    /// Coffres piégés : autant de signal que de joueurs qui regardent dedans.
    fn trapped_chests_tick(&mut self) {
        let Some(data) = self.data.clone() else {
            return;
        };
        let mut seen: HashMap<Pos, u8> = HashMap::new();
        let open: Vec<Pos> = self
            .clients
            .values()
            .filter_map(|c| c.inv.block_pos)
            .collect();
        for pos in open {
            let state = self.world.get(pos.0, pos.1, pos.2);
            if data.block_name(state) != Some("minecraft:trapped_chest") {
                continue;
            }
            for half in self.halves(pos) {
                *seen.entry(half).or_default() += 1;
            }
        }
        let Some(mut engine) = self.redstone.take() else {
            return;
        };
        for pos in engine.viewed_chests() {
            if !seen.contains_key(&pos) {
                engine.set_viewers(&self.world, &data, self.tick, pos, 0);
            }
        }
        for (pos, n) in seen {
            engine.set_viewers(&self.world, &data, self.tick, pos, n);
        }
        self.redstone = Some(engine);
    }

    /// Un projectile s'est planté dans le bloc `cell` en `at`, venu à la vitesse `vel` : si
    /// c'est une cible, elle émet un signal d'autant plus fort que le coup est près du centre
    /// de la face touchée (huit ticks, vingt pour une flèche ou un trident).
    pub(super) fn hit_target(
        &mut self,
        cell: Pos,
        at: (f32, f32, f32),
        vel: (f32, f32, f32),
        long: bool,
    ) {
        let Some(data) = self.data.clone() else {
            return;
        };
        if !self.cfg.vanilla.redstone
            || data.block_name(self.world.get(cell.0, cell.1, cell.2)) != Some("minecraft:target")
        {
            return;
        }
        let level = redstone::target_signal(
            (
                at.0 - cell.0 as f32,
                at.1 - cell.1 as f32,
                at.2 - cell.2 as f32,
            ),
            vel,
        );
        if let Some(mut engine) = self.redstone.take() {
            engine.hit_target(
                &self.world,
                &data,
                self.tick,
                cell,
                level,
                if long { 20 } else { 8 },
            );
            self.redstone = Some(engine);
        }
    }

    /// Blocs où se trouvent les pieds des joueurs, des créatures et des objets au sol (vrai
    /// pour un joueur ou une créature).
    fn feet_on_blocks(&self) -> Vec<(Pos, bool)> {
        let cell = |p: (f32, f32, f32)| {
            (
                p.0.floor() as i32,
                (p.1 + 0.01).floor() as i32,
                p.2.floor() as i32,
            )
        };
        let mut out = Vec::new();
        for c in self.clients.values() {
            if c.joined
                && c.stage == Stage::InGame
                && c.mode != GameMode::Spectator
                && c.dead.is_none()
            {
                out.push((cell((c.pos.0, c.pos.1 - EYE, c.pos.2)), true));
            }
        }
        for m in self.mobs.values() {
            out.push((cell(m.pos), true));
        }
        for g in self.ground.values() {
            out.push((cell(g.body.pos), false));
        }
        out
    }

    /// Un bloc musical joue sa note (la première, à la harpe : le serveur ne retient pas
    /// encore l'accord du bloc).
    fn play_note(&mut self, pos: Pos) {
        // Pas de note si un bloc couvre le dessus
        let above = self.world.get(pos.0, pos.1 + 1, pos.2);
        if above != self.world.air {
            return;
        }
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_BLOCK_EVENT,
            &bedrock::block_event(pos, 0, 0),
        );
        // (la note réglée d'un clic, l'instrument du bloc posé dessous : voir `block_use.rs`)
        let note = self.note_of(pos);
        self.note_sound(pos, note);
    }

    /// Données du piston pour le jeu (« PistonArm ») : sans elles, il ne dessine pas la tige.
    fn piston_tag(pos: Pos, sticky: bool, extended: bool) -> crate::nbt::Tag {
        use crate::nbt::Tag;
        let (progress, state) = if extended { (1.0, 2) } else { (0.0, 0) };
        Tag::compound(vec![
            ("id", Tag::string("PistonArm")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
            ("isMovable", Tag::Byte(1)),
            ("Progress", Tag::Float(progress)),
            ("LastProgress", Tag::Float(progress)),
            ("State", Tag::Byte(state)),
            ("NewState", Tag::Byte(state)),
            ("Sticky", Tag::Byte(sticky as i8)),
            ("AttachedBlocks", Tag::List(3, Vec::new())),
            ("BreakBlocks", Tag::List(3, Vec::new())),
        ])
    }

    /// Un piston vient de sortir ou de rentrer : ses données et son bruit, pour tous.
    fn show_piston(&mut self, pos: Pos, _face: usize, sticky: bool, extended: bool) {
        if extended {
            if self.pistons.len() < MAX_PISTONS {
                self.pistons.insert(pos, sticky);
            }
        } else {
            self.pistons.remove(&pos);
        }
        let tag = Self::piston_tag(pos, sticky, extended);
        self.broadcast(
            bedrock::ID_BLOCK_ACTOR_DATA,
            &bedrock::block_actor_data(pos, &tag),
            None,
        );
        for c in self.clients.values_mut() {
            c.pistons_seen.insert(pos);
        }
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        let sound = if extended { "piston.out" } else { "piston.in" };
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(sound, centre, "", false, -1),
        );
    }

    /// Montre les pistons sortis des chunks qu'un joueur vient de recevoir (comme les têtes
    /// et les bannières, voir `sync_decor`).
    pub(super) fn sync_pistons(&mut self) {
        if self.pistons.is_empty() {
            return;
        }
        // Un piston qui n'est plus là est oublié
        let Some(data) = self.data.clone() else {
            return;
        };
        let gone: Vec<Pos> = self
            .pistons
            .keys()
            .copied()
            .filter(|p| {
                !data
                    .block_name(self.world.get(p.0, p.1, p.2))
                    .map(|n| n.ends_with("piston"))
                    .unwrap_or(false)
            })
            .collect();
        for p in gone {
            self.pistons.remove(&p);
        }
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if !(c.joined && c.stage == Stage::InGame) {
                continue;
            }
            let delivered = &c.delivered;
            c.pistons_seen
                .retain(|p| delivered.contains(&(p.0 >> 4, p.2 >> 4)));
            for (pos, sticky) in &self.pistons {
                if c.delivered.contains(&(pos.0 >> 4, pos.2 >> 4)) && c.pistons_seen.insert(*pos) {
                    out.push((
                        *addr,
                        bedrock::block_actor_data(*pos, &Self::piston_tag(*pos, *sticky, true)),
                    ));
                }
            }
        }
        for (addr, packet) in out {
            self.send(&addr, bedrock::ID_BLOCK_ACTOR_DATA, &packet);
        }
    }

    /// PlayerToggleCrafterSlotRequest (BedrockProtocol) : le joueur désactive ou réactive une
    /// case de la grille d'un crafter.
    pub(super) fn on_crafter_slot(&mut self, addr: &SocketAddr, body: &[u8]) {
        let int = |at: usize| {
            body.get(at..at + 4)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let (Some(x), Some(y), Some(z), Some(&slot), Some(&off)) =
            (int(0), int(4), int(8), body.get(12), body.get(13))
        else {
            return;
        };
        let pos = (x, y, z);
        // (seulement le crafter que ce joueur a ouvert, et une case vide)
        if slot > 8 || self.clients.get(addr).and_then(|c| c.inv.block_pos) != Some(pos) {
            return;
        }
        let bits = self.crafter_off.entry(pos).or_insert(0);
        if off != 0 {
            *bits |= 1 << slot;
        } else {
            *bits &= !(1 << slot);
        }
        if *bits == 0 {
            self.crafter_off.remove(&pos);
        }
        self.crafters_dirty = true;
    }

    /// `crafters.txt` : « x y z cases » (bits des cases désactivées) par crafter.
    pub(super) fn save_crafters(&mut self) {
        if !std::mem::take(&mut self.crafters_dirty) {
            return;
        }
        let text: String = self
            .crafter_off
            .iter()
            .map(|(p, b)| format!("{} {} {} {}\n", p.0, p.1, p.2, b))
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("crafters.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_crafters(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("crafters.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(100_000) {
            let n: Vec<i32> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z, b] = n[..] {
                self.crafter_off.insert((x, y, z), (b & 0x1ff) as u16);
            }
        }
    }

    /// Crafter alimenté : il fabrique ce que dessine sa grille, en prend un objet par case
    /// utilisée, et pousse le résultat devant lui (dans un conteneur, ou au sol).
    fn crafter_craft(&mut self, pos: Pos) {
        let Some(d) = self.data.clone() else { return };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        let Some(slots) = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .map(|i| i.slots().to_vec())
        else {
            return;
        };
        let mut grid: [Option<(String, u8)>; 9] = Default::default();
        for (i, s) in slots.iter().enumerate().take(9) {
            if !s.is_empty() {
                grid[i] = d.item_by_id(s.id).map(|it| (it.name.clone(), s.count));
            }
        }
        let made = d
            .recipes
            .find(&grid)
            .and_then(|(out, count, used)| d.item(&out).map(|it| (it.id, count, used)));
        let Some((id, count, used)) = made else {
            self.send_near(
                centre,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("crafter.fail", centre, "", false, -1),
            );
            return;
        };
        if let Some(inv) = self
            .world
            .tiles
            .get_mut(pos)
            .and_then(|t| t.inventory_mut())
        {
            for slot in used {
                if let Some(mut s) = inv.get_item(slot) {
                    s.count = s.count.saturating_sub(1);
                    inv.set_item(
                        slot,
                        if s.count == 0 {
                            inventory::ItemStack::EMPTY
                        } else {
                            s
                        },
                    );
                }
            }
        }
        // Devant lui : le premier mot de son « orientation » (« north_up »…)
        let state = self.world.get(pos.0, pos.1, pos.2);
        let face = match d.prop(state, "orientation") {
            Some(crate::data::Prop::Str(o)) => match o.split('_').next().unwrap_or("") {
                "down" => 0,
                "up" => 1,
                "north" => 2,
                "south" => 3,
                "west" => 4,
                _ => 5,
            },
            _ => 2,
        };
        let off = [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ][face];
        let front = (pos.0 + off.0, pos.1 + off.1, pos.2 + off.2);
        let mut left = count.min(64) as u8;
        while left > 0
            && self.insert_one(
                front,
                inventory::ItemStack::new(id, 1, 0),
                redstone::opposite_face(face),
            )
        {
            left -= 1;
        }
        if left > 0 {
            let at = (
                front.0 as f32 + 0.5,
                front.1 as f32 + 0.2,
                front.2 as f32 + 0.5,
            );
            let vel = (off.0 as f32 * 0.1, off.1 as f32 * 0.1, off.2 as f32 * 0.1);
            self.drop_stack(at, vel, inventory::ItemStack::new(id, left, 0), 10);
        }
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("crafter.craft", centre, "", false, -1),
        );
        self.redstone_changed(pos);
    }

    /// Distributeur ou dropper alimenté : un objet pris au hasard part devant lui. Le dropper
    /// le glisse dans le conteneur qu'il touche, s'il y en a un. Le distributeur pose en plus
    /// la TNT (amorcée) et vide les seaux d'eau et de lave ; le reste tombe au sol.
    fn dispense(&mut self, pos: Pos, face: usize, dropper: bool) {
        let filled: Vec<usize> = match self.world.tiles.get(pos).and_then(|t| t.inventory()) {
            Some(inv) => inv
                .slots()
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.is_empty())
                .map(|(i, _)| i)
                .collect(),
            None => return,
        };
        let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
        if filled.is_empty() {
            // Vide : un simple clic
            self.send_near(
                centre,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("block.click.fail", centre, "", false, -1),
            );
            return;
        }
        let slot = filled[self.mob_rng.below(filled.len() as u32) as usize];
        let Some(stack) = self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.inventory())
            .and_then(|i| i.get_item(slot))
        else {
            return;
        };
        let off = [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ][face.min(5)];
        let front = (pos.0 + off.0, pos.1 + off.1, pos.2 + off.2);
        let name = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(stack.id))
            .map(|i| i.name.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default();
        let air = self.world.air;
        let mut used = false;
        if dropper {
            if self.insert_one(front, stack, redstone::opposite_face(face)) {
                used = true;
            }
        } else if self.world.get(front.0, front.1, front.2) == air {
            match name.as_str() {
                "tnt" => {
                    if let Some(tnt) = self
                        .data
                        .as_ref()
                        .and_then(|d| d.default_state("minecraft:tnt"))
                    {
                        self.change_block(front, tnt);
                        used = self.prime_tnt(front, 80);
                    }
                }
                "water_bucket" | "lava_bucket" => {
                    let fluid = if name == "water_bucket" {
                        crate::world::liquid::Fluid::Water
                    } else {
                        crate::world::liquid::Fluid::Lava
                    };
                    if let Some(source) = self.liquids.as_ref().map(|l| l.source(fluid)) {
                        self.change_block(front, source);
                        let bucket = self
                            .data
                            .as_ref()
                            .and_then(|d| d.item("minecraft:bucket"))
                            .map(|i| i.id);
                        if let (Some(bucket), Some(t)) = (bucket, self.world.tiles.get_mut(pos)) {
                            if let Some(inv) = t.inventory_mut() {
                                let mut empty = stack;
                                empty.id = bucket;
                                empty.meta = 0;
                                inv.set_item(slot, empty);
                            }
                        }
                        self.send_near(
                            centre,
                            bedrock::ID_LEVEL_SOUND_EVENT,
                            &bedrock::level_sound("block.click", centre, "", false, -1),
                        );
                        return;
                    }
                }
                _ => {}
            }
        }
        if !used {
            // Au sol, lancé devant le bloc
            let mut one = stack;
            one.count = 1;
            let at = (
                front.0 as f32 + 0.5,
                front.1 as f32 + 0.2,
                front.2 as f32 + 0.5,
            );
            let vel = (
                off.0 as f32 * 0.3,
                off.1 as f32 * 0.3 + 0.1,
                off.2 as f32 * 0.3,
            );
            if !self.drop_stack(at, vel, one, 10) {
                return;
            }
        }
        if let Some(inv) = self
            .world
            .tiles
            .get_mut(pos)
            .and_then(|t| t.inventory_mut())
        {
            let mut left = stack;
            left.count -= 1;
            inv.set_item(
                slot,
                if left.count == 0 {
                    inventory::ItemStack::EMPTY
                } else {
                    left
                },
            );
        }
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("block.click", centre, "", false, -1),
        );
        self.redstone_changed(pos);
    }

    /// Glisse un objet de `stack` dans le conteneur en `to`, entré par sa face `side` (vue
    /// du conteneur). Four : par le haut dans la cuisson, par le côté dans le combustible.
    fn insert_one(&mut self, to: Pos, stack: inventory::ItemStack, side: usize) -> bool {
        // (même numérotation que les objets des fours et des coffres, voir `ItemCatalog`)
        self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
            1_000_000_000
        } else {
            self.tile_net_id + 1
        };
        let net = self.tile_net_id;
        let Some(tile) = self.world.tiles.get_mut(to) else {
            return false;
        };
        // (juke-box, feu de camp, pot de fleurs, lutrin : pas des conteneurs)
        if crate::tile::holds_display(tile.tile_type()) {
            return false;
        }
        let furnace = matches!(
            tile.tile_type(),
            crate::block::TileType::Furnace
                | crate::block::TileType::BlastFurnace
                | crate::block::TileType::Smoker
        );
        let crafter = tile.tile_type() == crate::block::TileType::Crafter;
        let off = self.crafter_off.get(&to).copied().unwrap_or(0);
        let Some(inv) = tile.inventory_mut() else {
            return false;
        };
        let slots: Vec<usize> = if furnace {
            vec![if side == redstone::UP { 0 } else { 1 }]
        } else if crafter {
            // Crafter : jamais dans une case désactivée ; d'abord la case la moins remplie
            // (cases vides comprises), comme le jeu remplit sa grille
            let mut open: Vec<usize> = (0..inv.size())
                .filter(|i| off & (1 << i) == 0)
                .filter(|i| {
                    inv.get_item(*i)
                        .map(|s| s.is_empty() || s.same_kind(&stack))
                        .unwrap_or(false)
                })
                .collect();
            open.sort_by_key(|i| (inv.get_item(*i).map(|s| s.count).unwrap_or(0), *i));
            let max = inv.max_stack().min(crate::item::max_stack_of(stack.id));
            let mut one = stack;
            one.count = 1;
            for i in open {
                let Some(s) = inv.get_item(i) else { continue };
                if s.is_empty() {
                    one.net_id = net;
                    return inv.set_item(i, one);
                }
                if s.count < max {
                    return inv.set_item(
                        i,
                        inventory::ItemStack {
                            count: s.count + 1,
                            ..s
                        },
                    );
                }
            }
            return false;
        } else {
            (0..inv.size()).collect()
        };
        let max = inv.max_stack().min(crate::item::max_stack_of(stack.id));
        let mut one = stack;
        one.count = 1;
        // D'abord une pile du même objet, puis une case vide
        for &i in &slots {
            if let Some(s) = inv.get_item(i) {
                if !s.is_empty() && s.same_kind(&stack) && s.count < max {
                    let mut more = s;
                    more.count += 1;
                    if inv.set_item(i, more) {
                        return true;
                    }
                }
            }
        }
        for &i in &slots {
            if inv.get_item(i).map(|s| s.is_empty()).unwrap_or(false) {
                one.net_id = net;
                if inv.set_item(i, one) {
                    return true;
                }
            }
        }
        false
    }

    /// Les entonnoirs : chacun pousse un objet vers le conteneur qu'il vise, en tire un du
    /// conteneur au-dessus, et avale les objets tombés sur lui. Un entonnoir alimenté est
    /// verrouillé.
    fn hoppers_tick(&mut self) {
        let Some(data) = self.data.clone() else {
            return;
        };
        let hoppers: Vec<Pos> = self
            .world
            .tiles
            .positions()
            .into_iter()
            .filter(|p| {
                self.world
                    .tiles
                    .get(*p)
                    .map(|t| t.tile_type() == crate::block::TileType::Hopper)
                    .unwrap_or(false)
            })
            .take(MAX_HOPPERS)
            .collect();
        for pos in hoppers {
            let state = self.world.get(pos.0, pos.1, pos.2);
            if data.block_name(state) != Some("minecraft:hopper")
                || data.prop(state, "toggle_bit") == Some(Prop::Int(1))
            {
                continue;
            }
            let mut moved = false;
            // Pousser
            let face = match data.prop(state, "facing_direction") {
                Some(Prop::Int(f)) if (0..6).contains(&f) && f != 1 => f as usize,
                _ => redstone::DOWN,
            };
            let off = [
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
                (-1, 0, 0),
                (1, 0, 0),
            ][face];
            let target = (pos.0 + off.0, pos.1 + off.1, pos.2 + off.2);
            let first = self
                .world
                .tiles
                .get(pos)
                .and_then(|t| t.inventory())
                .and_then(|inv| inv.contents().into_iter().next());
            if self
                .world
                .tiles
                .get(target)
                .and_then(|t| t.inventory())
                .is_some()
            {
                if let Some((slot, stack)) = first {
                    if self.insert_one(target, stack, redstone::opposite_face(face)) {
                        self.take_one(pos, slot);
                        self.redstone_changed(target);
                        moved = true;
                    }
                }
            } else if let (Some(cart), Some((slot, stack))) = (self.storage_cart_at(target), first)
            {
                // (un wagonnet de stockage arrêté devant lui)
                if self.cart_insert(cart, stack) {
                    self.take_one(pos, slot);
                    self.cart_viewers_refresh(cart);
                    moved = true;
                }
            }
            // Tirer du conteneur au-dessus (d'un four : seulement ce qui est cuit), ou du
            // wagonnet de stockage qui passe dessus
            let above = (pos.0, pos.1 + 1, pos.2);
            if let Some((slot, stack)) = self.hopper_source(above) {
                if self.insert_one(pos, stack, redstone::UP) {
                    self.take_from(above, slot);
                    moved = true;
                }
            } else if self.world.get(above.0, above.1, above.2) == self.world.air
                || self.world.tiles.get(above).is_none()
            {
                // Objets tombés sur l'entonnoir
                let lying: Vec<i64> = self
                    .ground
                    .iter()
                    .filter(|(_, g)| {
                        g.body.pos.0.floor() as i32 == pos.0
                            && g.body.pos.2.floor() as i32 == pos.2
                            && (g.body.pos.1 - (pos.1 + 1) as f32).abs() < 0.8
                    })
                    .map(|(id, _)| *id)
                    .take(1)
                    .collect();
                for id in lying {
                    let Some(g) = self.ground.get(&id) else {
                        continue;
                    };
                    let mut stack = inventory::ItemStack::new(g.item, 1, 0);
                    (stack.meta, stack.damage, stack.ench, stack.label) =
                        (g.meta, g.damage, g.ench, g.label);
                    if self.insert_one(pos, stack, redstone::UP) {
                        moved = true;
                        let left = self.ground.get_mut(&id).map(|g| {
                            g.count -= 1;
                            g.count
                        });
                        if left == Some(0) {
                            self.remove_ground_item(id, None);
                        }
                    }
                }
            }
            if moved {
                self.redstone_changed(pos);
            }
        }
    }

    /// Un objet que l'entonnoir en dessous de `pos` peut tirer : (case, objet) d'un conteneur
    /// (d'un four : seulement ce qui est cuit), ou (`CART_SLOT`, objet) d'un wagonnet de
    /// stockage dont les roues sont dans `pos`.
    pub(super) fn hopper_source(&self, pos: Pos) -> Option<(usize, inventory::ItemStack)> {
        if let Some(t) = self
            .world
            .tiles
            .get(pos)
            .filter(|t| !crate::tile::holds_display(t.tile_type()))
        {
            let furnace = matches!(
                t.tile_type(),
                crate::block::TileType::Furnace
                    | crate::block::TileType::BlastFurnace
                    | crate::block::TileType::Smoker
            );
            return t
                .inventory()?
                .contents()
                .into_iter()
                .find(|(i, _)| !furnace || *i == 2);
        }
        let cart = self.storage_cart_at(pos)?;
        self.carts
            .get(&cart)?
            .items
            .iter()
            .find(|s| !s.is_empty())
            .map(|s| (CART_SLOT, *s))
    }

    /// Retire l'objet trouvé par `hopper_source`.
    pub(super) fn take_from(&mut self, pos: Pos, slot: usize) {
        if slot == CART_SLOT {
            if let Some(cart) = self.storage_cart_at(pos) {
                self.cart_take(cart);
                self.cart_viewers_refresh(cart);
            }
            return;
        }
        self.take_one(pos, slot);
        self.redstone_changed(pos);
    }

    /// Retire un objet d'une case d'un conteneur.
    fn take_one(&mut self, pos: Pos, slot: usize) {
        if let Some(inv) = self
            .world
            .tiles
            .get_mut(pos)
            .and_then(|t| t.inventory_mut())
        {
            if let Some(mut s) = inv.get_item(slot) {
                s.count = s.count.saturating_sub(1);
                inv.set_item(
                    slot,
                    if s.count == 0 {
                        inventory::ItemStack::EMPTY
                    } else {
                        s
                    },
                );
            }
        }
    }
}
