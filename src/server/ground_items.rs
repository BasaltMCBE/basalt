//! Objets au sol : apparition, physique, fusion, ramassage, enregistrement.

use super::*;

impl Server {
    /// Ce qu'un objet au sol trouve à un endroit du monde.
    pub(super) fn cell(&self, x: i32, y: i32, z: i32) -> Cell {
        if !crate::world::World::in_bounds(y) {
            // Sous le monde, c'est le vide : un objet y tombe, puis disparaît un peu plus bas
            return if y < crate::world::MIN_Y - 8 {
                Cell::Deadly
            } else {
                Cell::Empty
            };
        }
        // (chunk pas en mémoire : l'objet reste où il est, comme dans le jeu, plutôt que de
        // faire générer le chunk sur place)
        let Some(state) = self.world.get_loaded(x, y, z) else {
            return Cell::Solid(1.0);
        };
        if state == self.world.air {
            return Cell::Empty;
        }
        // (ce qu'est un bloc pour un objet ne change pas : calculé une fois par état — la
        // recherche par le nom coûtait l'essentiel de la physique des objets au sol)
        if let Some(k) = self.cell_kinds.borrow().get(&state) {
            return *k;
        }
        let k = self.cell_kind(state);
        let mut kinds = self.cell_kinds.borrow_mut();
        if kinds.len() < 100_000 {
            kinds.insert(state, k);
        }
        k
    }

    /// Ce qu'est un état de bloc pour un objet au sol.
    pub(super) fn cell_kind(&self, state: u32) -> Cell {
        let d = match &self.data {
            Some(d) => d,
            None => return Cell::Solid(1.0),
        };
        let name = d.block_name(state).unwrap_or("");
        let short = name.trim_start_matches("minecraft:");
        if short.contains("water") {
            return Cell::Water;
        }
        if short == "bubble_column" {
            return Cell::Bubbles(
                matches!(d.prop(state, "drag_down"), Some(crate::data::Prop::Int(v)) if v != 0),
            );
        }
        if short.contains("lava") || short == "fire" || short == "soul_fire" || short == "cactus" {
            return Cell::Deadly;
        }
        // Ce qu'un objet traverse : plantes, torches, rails, panneaux…
        const THROUGH: [&str; 20] = [
            "flower",
            "sapling",
            "torch",
            "button",
            "lever",
            "rail",
            "sign",
            "vine",
            "short_grass",
            "tall_grass",
            "fern",
            "dead_bush",
            "redstone_wire",
            "tripwire",
            "seagrass",
            "kelp",
            "pressure_plate",
            "web",
            "banner",
            "tulip",
        ];
        if THROUGH.iter().any(|w| short.contains(w))
            || matches!(
                short,
                "dandelion"
                    | "poppy"
                    | "allium"
                    | "azure_bluet"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "wheat"
                    | "carrots"
                    | "potatoes"
                    | "beetroot"
                    | "brown_mushroom"
                    | "red_mushroom"
            )
        {
            return Cell::Empty;
        }
        if short.ends_with("_slab") && !short.contains("double") {
            let top = matches!(d.prop(state, "minecraft:vertical_half"), Some(crate::data::Prop::Str(s)) if s == "top");
            return Cell::Solid(if top { 1.0 } else { 0.5 });
        }
        if short.ends_with("carpet") {
            return Cell::Solid(0.0625);
        }
        if short == "snow_layer" {
            let h = match d.prop(state, "height") {
                Some(crate::data::Prop::Int(h)) => h as f32,
                _ => 0.0,
            };
            return Cell::Solid((h + 1.0) / 8.0);
        }
        Cell::Solid(1.0)
    }

    /// Fait tomber un objet. Faux si le jeu refuse les objets au sol (l'appelant le garde
    /// alors ailleurs). `delay` : ticks avant de pouvoir être ramassé.
    pub(super) fn drop_item(
        &mut self,
        at: (f32, f32, f32),
        vel: (f32, f32, f32),
        item: i16,
        count: u8,
        delay: u64,
    ) -> bool {
        self.drop_stack(at, vel, inventory::ItemStack::new(item, count, 0), delay)
    }

    /// Idem pour une pile entière, avec sa variante et son usure.
    pub(super) fn drop_stack(
        &mut self,
        at: (f32, f32, f32),
        vel: (f32, f32, f32),
        stack: inventory::ItemStack,
        delay: u64,
    ) -> bool {
        let (item, count) = (stack.id, stack.count);
        if self.drops_refused {
            return false;
        }
        if count == 0 {
            return true;
        }
        // Trop d'objets au sol : le plus ancien disparaît
        if self.ground.len() >= MAX_GROUND_ITEMS {
            if let Some(oldest) = self
                .ground
                .iter()
                .min_by_key(|(_, g)| g.born)
                .map(|(id, _)| *id)
            {
                self.remove_ground_item(oldest, None);
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let block = self.net_block(item);
        if self.cfg.debug {
            debug!(
                "[objets] objet {} lâché : objet n°{} ×{} en {:.1} {:.1} {:.1}",
                id, item, count, at.0, at.1, at.2
            );
        }
        let body = item_physics::Body {
            pos: at,
            vel,
            on_ground: false,
        };
        self.ground.insert(
            id,
            GroundItem {
                item,
                meta: stack.meta,
                damage: stack.damage,
                ench: stack.ench,
                label: stack.label,
                block,
                count,
                body,
                resting: false,
                sent: at,
                born: self.tick,
                age: 0,
                pickup_at: self.tick + delay,
                owner: None,
            },
        );
        // (seul ce nouvel objet est montré : refaire le tour de tous les objets au sol pour
        // chaque joueur coûtait plus de 10 ms par bloc cassé à 500 joueurs)
        self.show_ground_item(id);
        true
    }

    /// Les objets au sol d'un monde, tels que les plugins les voient
    /// (`monde:getDroppedItems`, objet rendu par `monde:dropItem`).
    pub(super) fn ground_snaps(
        &self,
        ground: &HashMap<i64, GroundItem>,
    ) -> Vec<crate::lua::GroundSnap> {
        let d = self.data.as_ref();
        ground
            .iter()
            .map(|(id, g)| crate::lua::GroundSnap {
                id: *id,
                name: d
                    .and_then(|d| d.item_by_id(g.item))
                    .map(|i| i.name.clone())
                    .unwrap_or_default(),
                count: g.count,
                pos: g.body.pos,
                owner: g.owner.clone(),
            })
            .collect()
    }

    /// Montre un objet au sol à ceux qui sont assez près (et ont son chunk).
    pub(super) fn show_ground_item(&mut self, id: i64) {
        let g = match self.ground.get(&id) {
            Some(g) => g,
            None => return,
        };
        let chunk = (
            (g.body.pos.0.floor() as i32) >> 4,
            (g.body.pos.2.floor() as i32) >> 4,
        );
        let mut packet: Option<Vec<u8>> = None;
        let mut out: Vec<SocketAddr> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            if !c.joined || c.stage != Stage::InGame {
                continue;
            }
            let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
            if dx * dx + dz * dz < 64.0 * 64.0
                && c.delivered.contains(&chunk)
                && c.items_seen.insert(id)
            {
                out.push(*addr);
            }
        }
        if out.is_empty() {
            return;
        }
        let p = packet.get_or_insert_with(|| {
            bedrock::add_item_actor_kind(
                id, g.item, g.count, g.block, g.meta, g.damage, g.ench.0, g.body.pos, g.body.vel,
            )
        });
        let p = p.clone();
        for addr in out {
            self.send(&addr, bedrock::ID_ADD_ITEM_ACTOR, &p);
        }
    }

    /// Petit élan au hasard (butin d'un bloc, inventaire lâché à la mort), comme dans le jeu.
    pub(super) fn scatter(&self, salt: u64, strength: f32) -> (f32, f32, f32) {
        let r = |k: u64| -> f32 {
            let mut h = (self.next_id as u64
                ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ k.wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
            .wrapping_add(self.tick);
            h ^= h >> 31;
            h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
            h ^= h >> 29;
            (h % 10_000) as f32 / 10_000.0
        };
        ((r(1) - 0.5) * strength, 0.2, (r(2) - 0.5) * strength)
    }

    /// Retire un objet du sol ; `taker` : le joueur qui l'a ramassé (l'objet vole vers lui).
    pub(super) fn remove_ground_item(&mut self, id: i64, taker: Option<i64>) {
        if self.ground.remove(&id).is_none() {
            return;
        }
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| {
                if c.items_seen.remove(&id) {
                    Some(*a)
                } else {
                    None
                }
            })
            .collect();
        for v in viewers {
            if let Some(by) = taker {
                self.send(
                    &v,
                    bedrock::ID_TAKE_ITEM_ACTOR,
                    &bedrock::take_item_actor(id, by),
                );
            }
            self.send(
                &v,
                bedrock::ID_REMOVE_ACTOR,
                &bedrock::remove_actor(bedrock::item_unique_id(id)),
            );
        }
    }

    /// Montre à chaque joueur les objets au sol proches de lui (64 blocs), retire les lointains.
    pub(super) fn show_ground_items(&mut self) {
        let mut out: Vec<(SocketAddr, u32, Vec<u8>)> = Vec::new();
        // Les objets rangés par chunk : chaque joueur ne regarde que ceux de son voisinage et
        // ceux qu'il voit déjà (au lieu de tous les objets pour chaque joueur)
        let mut grid: HashMap<(i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            grid.entry((
                (g.body.pos.0.floor() as i32) >> 4,
                (g.body.pos.2.floor() as i32) >> 4,
            ))
            .or_default()
            .push(*id);
        }
        // (au-delà de 200 joueurs, les nouveaux objets ne sont montrés qu'à 32 blocs au lieu
        // de 64 : dans une foule qui casse tout, ils pesaient un quart de ce qui est envoyé)
        let reach: f32 = if self.clients.len() > 200 { 32.0 } else { 64.0 };
        // Deux fois par seconde pour chacun, mais un dixième des joueurs par tick : avec un
        // millier de joueurs, tous au même tick le faisaient dépasser
        let turn = self.tick;
        for (addr, c) in self.clients.iter_mut() {
            if !c.joined
                || c.stage != Stage::InGame
                || !(c.id as u64).wrapping_add(turn).is_multiple_of(10)
            {
                continue;
            }
            let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
            // Ceux qu'il voit : retirés s'ils sont partis loin (ou disparus de son terrain)
            let seen: Vec<i64> = c.items_seen.iter().copied().collect();
            for id in seen {
                let Some(g) = self.ground.get(&id) else {
                    continue;
                };
                let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                let has_chunk = c.delivered.contains(&(
                    (g.body.pos.0.floor() as i32) >> 4,
                    (g.body.pos.2.floor() as i32) >> 4,
                ));
                if (dx * dx + dz * dz > 80.0 * 80.0 || !has_chunk) && c.items_seen.remove(&id) {
                    out.push((
                        *addr,
                        bedrock::ID_REMOVE_ACTOR,
                        bedrock::remove_actor(bedrock::item_unique_id(id)),
                    ));
                }
            }
            // (un jeu très en retard ne reçoit pas de nouveaux objets tant qu'il n'a pas rattrapé)
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            // Ceux d'à côté (64 blocs : 4 chunks autour, et la case en cours)
            for cx in me.0 - 4..=me.0 + 4 {
                for cz in me.1 - 4..=me.1 + 4 {
                    let Some(ids) = grid.get(&(cx, cz)) else {
                        continue;
                    };
                    // Comme les créatures : montré seulement une fois son chunk arrivé chez le jeu
                    if !c.delivered.contains(&(cx, cz)) {
                        continue;
                    }
                    for id in ids {
                        let Some(g) = self.ground.get(id) else {
                            continue;
                        };
                        let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                        if dx * dx + dz * dz < reach * reach && c.items_seen.insert(*id) {
                            out.push((
                                *addr,
                                bedrock::ID_ADD_ITEM_ACTOR,
                                bedrock::add_item_actor_kind(
                                    *id, g.item, g.count, g.block, g.meta, g.damage, g.ench.0,
                                    g.body.pos, g.body.vel,
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for (addr, id, packet) in out {
            self.send(&addr, id, &packet);
        }
    }

    /// Physique des objets au sol (chaque tick) : ceux qui bougent sont recalculés et leur
    /// position envoyée ; ceux au repos sont vérifiés deux fois par seconde (bloc cassé en
    /// dessous, bloc posé dessus).
    pub(super) fn move_ground_items(&mut self) {
        let recheck = self.tick.is_multiple_of(10);
        let even = self.tick.is_multiple_of(2);
        let ids: Vec<i64> = self
            .ground
            .iter()
            .filter(|(_, g)| !g.resting || recheck)
            .map(|(id, _)| *id)
            .collect();
        let mut destroyed = Vec::new();
        let mut moves: Vec<(i64, (f32, f32, f32), bool)> = Vec::new();
        for id in ids {
            let mut body = match self.ground.get(&id) {
                Some(g) => g.body,
                None => continue,
            };
            let outcome = item_physics::step(&mut body, &|x, y, z| self.cell(x, y, z));
            if let Some(g) = self.ground.get_mut(&id) {
                g.body = body;
                g.resting = outcome == Step::Resting;
                let (dx, dy, dz) = (
                    body.pos.0 - g.sent.0,
                    body.pos.1 - g.sent.1,
                    body.pos.2 - g.sent.2,
                );
                // (position envoyée un tick sur deux, et toujours à l'arrêt : le jeu fait
                // lui-même glisser l'objet entre deux positions)
                if dx * dx + dy * dy + dz * dz > 0.0001 && (even || g.resting) {
                    g.sent = body.pos;
                    moves.push((id, body.pos, body.on_ground));
                }
            }
            if outcome == Step::Destroyed {
                destroyed.push((id, body.pos));
            }
        }
        for (id, at) in destroyed {
            self.remove_ground_item(id, None);
            // Brûlé par la lave ou le feu : il grésille (tombé dans le vide : rien)
            if at.1 >= crate::world::MIN_Y as f32 {
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("fizz", at, "", false, -1),
                );
            }
        }
        if moves.is_empty() {
            return;
        }
        // Chaque déplacement mis en forme une fois ; chaque joueur reçoit ceux des objets qu'il
        // voit (parcourir les joueurs pour chaque objet coûtait cher à 800 joueurs)
        let framed: HashMap<i64, Vec<u8>> = moves
            .iter()
            .map(|(id, pos, on_ground)| {
                (
                    *id,
                    bedrock::frame_packet(
                        bedrock::ID_MOVE_ACTOR_ABSOLUTE,
                        &bedrock::move_actor_absolute(*id, *pos, 0.0, 0.0, 0.0, *on_ground),
                    ),
                )
            })
            .collect();
        let mut out: Vec<(SocketAddr, Vec<u8>, bool)> = Vec::new();
        for (addr, c) in self.clients.iter() {
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            let mut mine: Vec<u8> = Vec::new();
            if c.items_seen.len() < framed.len() {
                for id in &c.items_seen {
                    if let Some(f) = framed.get(id) {
                        mine.extend_from_slice(f);
                    }
                }
            } else {
                for (id, f) in &framed {
                    if c.items_seen.contains(id) {
                        mine.extend_from_slice(f);
                    }
                }
            }
            if !mine.is_empty() {
                out.push((*addr, mine, c.compression));
            }
        }
        for (addr, mine, compression) in out {
            self.queue_framed(&addr, &mine, compression);
        }
    }

    /// Objets au sol : vieillissement et disparition, fusion des tas identiques, ramassage.
    pub(super) fn update_ground_items(&mut self) {
        if self.ground.is_empty() {
            return;
        }
        let tick = self.tick;
        // Vieillissement (toutes les secondes) : seulement près d'un joueur
        if tick.is_multiple_of(20) {
            // (par cases de 128 blocs : celle d'un joueur et ses voisines — comparer chaque
            // objet à chaque joueur coûtait deux millions de calculs avec un millier de joueurs)
            let mut near: HashSet<(i32, i32)> = HashSet::new();
            for c in self.clients.values().filter(|c| c.joined) {
                let (cx, cz) = ((c.pos.0.floor() as i32) >> 7, (c.pos.2.floor() as i32) >> 7);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        near.insert((cx + dx, cz + dz));
                    }
                }
            }
            let mut expired = Vec::new();
            let lifetime = self.item_lifetime;
            for (id, g) in self.ground.iter_mut() {
                if near.contains(&(
                    (g.body.pos.0.floor() as i32) >> 7,
                    (g.body.pos.2.floor() as i32) >> 7,
                )) {
                    g.age += 20;
                }
                if lifetime > 0 && g.age > lifetime {
                    expired.push(*id);
                }
            }
            for id in expired {
                self.remove_ground_item(id, None);
            }
        }
        // Fusion (quatre fois par seconde) : deux tas du même objet posés au sol, à moins d'un
        // bloc l'un de l'autre, ne font plus qu'un, dans la limite de 64
        if tick.is_multiple_of(5) {
            self.merge_ground_items();
        }
        // Ramassage : objet dans la zone du joueur élargie d'un bloc (et d'un demi en hauteur)
        // (les objets rangés par cases de 2 blocs : chaque joueur ne regarde que les siennes)
        let mut cells: HashMap<(i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            if tick >= g.pickup_at {
                cells
                    .entry((
                        (g.body.pos.0.floor() as i32) >> 1,
                        (g.body.pos.2.floor() as i32) >> 1,
                    ))
                    .or_default()
                    .push(*id);
            }
        }
        let mut taken: Vec<(SocketAddr, i64, i64)> = Vec::new();
        let mut claimed: HashSet<i64> = HashSet::new();
        for (addr, c) in self.clients.iter() {
            // Un spectateur ne ramasse rien
            if !c.joined || c.stage != Stage::InGame || c.dead.is_some() || c.mode.is_spectator() {
                continue;
            }
            let feet = c.pos.1 - player_eye_height();
            let (x0, x1) = (
                ((c.pos.0 - 1.3).floor() as i32) >> 1,
                ((c.pos.0 + 1.3).floor() as i32) >> 1,
            );
            let (z0, z1) = (
                ((c.pos.2 - 1.3).floor() as i32) >> 1,
                ((c.pos.2 + 1.3).floor() as i32) >> 1,
            );
            for cx in x0..=x1 {
                for cz in z0..=z1 {
                    let Some(ids) = cells.get(&(cx, cz)) else {
                        continue;
                    };
                    for id in ids {
                        let Some(g) = self.ground.get(id) else {
                            continue;
                        };
                        let (dx, dz) = (g.body.pos.0 - c.pos.0, g.body.pos.2 - c.pos.2);
                        let y = g.body.pos.1;
                        if dx.abs() <= 1.3
                            && dz.abs() <= 1.3
                            && y >= feet - 0.75
                            && y <= feet + 2.3
                            && claimed.insert(*id)
                        {
                            taken.push((*addr, *id, c.id));
                        }
                    }
                }
            }
        }
        for (addr, id, by) in taken {
            let (count, kind) = match self.ground.get(&id) {
                Some(g) => (
                    g.count,
                    inventory::ItemStack {
                        id: g.item,
                        count: 0,
                        net_id: 0,
                        meta: g.meta,
                        damage: g.damage,
                        ench: g.ench,
                        label: g.label,
                    },
                ),
                None => continue,
            };
            if self.plugins.listens("EntityItemPickupEvent") {
                let out = self.fire(
                    "EntityItemPickupEvent",
                    vec![
                        ("entity", self.name_json(&addr)),
                        ("item", self.stack_json(&kind, count)),
                    ],
                );
                if cancelled(&out) {
                    continue;
                }
            }
            let left = match self.clients.get_mut(&addr) {
                Some(c) => {
                    c.inv_touched = true;
                    c.inv.add_kind(kind, count as u32)
                }
                None => continue,
            };
            if left as u8 == count {
                continue; // inventaire plein : l'objet reste au sol
            }
            self.send_inventory(&addr);
            self.show_held(&addr);
            if left == 0 {
                self.remove_ground_item(id, Some(by));
            } else {
                self.recount_ground_item(id, left as u8);
            }
        }
    }

    /// Change la quantité d'un tas au sol : le jeu ne sait pas la mettre à jour, l'objet est
    /// donc retiré puis réaffiché chez ceux qui le voient.
    pub(super) fn recount_ground_item(&mut self, id: i64, count: u8) {
        match self.ground.get_mut(&id) {
            Some(g) => g.count = count,
            None => return,
        }
        // Comme le jeu officiel : l'objet reste en place, seule la taille de sa pile change
        // (un objet retiré puis recréé aussitôt clignoterait)
        let packet = bedrock::actor_event(id, bedrock::EVENT_ITEM_STACK_SIZE, count as i32);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.items_seen.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_ACTOR_EVENT, &packet);
        }
    }

    /// Fusionne les tas identiques et proches, posés au sol. Le plus ancien absorbe les autres.
    pub(super) fn merge_ground_items(&mut self) {
        /// Écart maximal sur x et sur z entre deux tas qui fusionnent
        const MERGE_RADIUS: f32 = 1.0;
        // Rangés par bloc : seuls les tas d'un même bloc ou de blocs voisins sont comparés
        let mut cells: HashMap<(i32, i32, i32), Vec<i64>> = HashMap::new();
        for (id, g) in &self.ground {
            if g.body.on_ground && g.count < 64 {
                let p = g.body.pos;
                cells
                    .entry((p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32))
                    .or_default()
                    .push(*id);
            }
        }
        let mut gone: HashSet<i64> = HashSet::new();
        let mut grown: Vec<(i64, u8)> = Vec::new();
        let mut ids: Vec<i64> = cells.values().flatten().copied().collect();
        ids.sort_unstable();
        for a in ids {
            if gone.contains(&a) {
                continue;
            }
            let (pa, item, kind, mut count) = match self.ground.get(&a) {
                Some(g) => (
                    g.body.pos,
                    g.item,
                    (g.meta, g.damage, g.ench, g.label),
                    g.count,
                ),
                None => continue,
            };
            // (au plus une pile pleine de cet objet : une épée ne s'empile pas)
            let most = crate::item::max_stack_of(item).min(64) as u16;
            let base = (
                pa.0.floor() as i32,
                pa.1.floor() as i32,
                pa.2.floor() as i32,
            );
            let mut absorbed = false;
            for (dx, dy, dz) in (-1..=1)
                .flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (dx, dy, dz))))
            {
                {
                    for b in cells
                        .get(&(base.0 + dx, base.1 + dy, base.2 + dz))
                        .into_iter()
                        .flatten()
                    {
                        if *b <= a || gone.contains(b) {
                            continue;
                        }
                        let g = match self.ground.get(b) {
                            Some(g) => g,
                            None => continue,
                        };
                        let (ex, ey, ez) = (
                            g.body.pos.0 - pa.0,
                            g.body.pos.1 - pa.1,
                            g.body.pos.2 - pa.2,
                        );
                        // Seuls des objets pareils en tout fusionnent : même variante, même
                        // usure, mêmes enchantements, même nom. Le tas restant garde ce qu'a le
                        // sien ; comparer le seul numéro changeait une épée cassée posée près
                        // d'une épée enchantée en une seconde épée enchantée et neuve.
                        if g.item == item
                            && (g.meta, g.damage, g.ench, g.label) == kind
                            && ex.abs() <= MERGE_RADIUS
                            && ez.abs() <= MERGE_RADIUS
                            && ey.abs() <= 0.5
                            && count as u16 + g.count as u16 <= most
                        {
                            count += g.count;
                            gone.insert(*b);
                            absorbed = true;
                        }
                    }
                }
            }
            if absorbed {
                grown.push((a, count));
            }
        }
        // (un tas suivi par un plugin qui en rejoint un autre : le suivi passe au tas restant)
        for (a, _) in &grown {
            if self.ground.get(a).is_some_and(|g| g.owner.is_none()) {
                let owner = gone
                    .iter()
                    .filter_map(|b| self.ground.get(b))
                    .find_map(|g| g.owner.clone());
                if let (Some(owner), Some(g)) = (owner, self.ground.get_mut(a)) {
                    g.owner = Some(owner);
                }
            }
        }
        for id in gone {
            self.remove_ground_item(id, None);
        }
        for (id, count) in grown {
            self.recount_ground_item(id, count);
        }
    }

    /// Enregistre les objets au sol dans le dossier du monde (`items.json`), pour les retrouver
    /// après un redémarrage.
    pub(super) fn ground_items_json(&self) -> Option<String> {
        let d = self.data.as_ref()?;
        let list: Vec<Json> = self
            .ground
            .values()
            .filter_map(|g| {
                let name = d.item_by_id(g.item)?.name.clone();
                let n = |v: f32| Json::Num((v as f64 * 1000.0).round() / 1000.0);
                let (label, lore) = crate::item::label::get(g.label).unwrap_or_default();
                Some(Json::Obj(vec![
                    ("item".into(), Json::Str(name)),
                    ("name".into(), Json::Str(label)),
                    (
                        "lore".into(),
                        Json::Arr(lore.into_iter().map(Json::Str).collect()),
                    ),
                    ("count".into(), Json::Num(g.count as f64)),
                    ("meta".into(), Json::Num(g.meta as f64)),
                    ("damage".into(), Json::Num(g.damage as f64)),
                    ("ench_lo".into(), Json::Num((g.ench.0 & 0x3fff_ffff) as f64)),
                    ("ench_hi".into(), Json::Num((g.ench.0 >> 30) as f64)),
                    ("x".into(), n(g.body.pos.0)),
                    ("y".into(), n(g.body.pos.1)),
                    ("z".into(), n(g.body.pos.2)),
                    ("age".into(), Json::Num(g.age as f64)),
                ]))
            })
            .collect();
        Some(Json::Arr(list).to_json())
    }

    /// Recharge les objets au sol enregistrés.
    pub(super) fn load_ground_items(&mut self) {
        let path = std::path::Path::new(&self.cfg.world_dir).join("items.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => return,
        };
        let list = match crate::json::parse(&text) {
            Ok(Json::Arr(list)) => list,
            _ => {
                warn!("{} illisible : objets au sol non rechargés", path.display());
                return;
            }
        };
        let mut loaded = 0;
        for v in list.iter().take(MAX_GROUND_ITEMS) {
            let item = match v
                .get("item")
                .and_then(|i| i.as_str())
                .and_then(|n| self.item_id(n))
            {
                Some(i) => i,
                None => continue,
            };
            let num = |k: &str| {
                v.get(k)
                    .and_then(|n| n.as_f64())
                    .filter(|n| n.abs() < 3.0e7)
                    .map(|n| n as f32)
            };
            let (x, y, z) = match (num("x"), num("y"), num("z")) {
                (Some(x), Some(y), Some(z)) => (x, y, z),
                _ => continue,
            };
            let count = num("count").unwrap_or(1.0).clamp(1.0, 64.0) as u8;
            let id = self.next_id;
            self.next_id += 1;
            let block = self.net_block(item);
            let body = item_physics::Body {
                pos: (x, y, z),
                vel: (0.0, 0.0, 0.0),
                on_ground: true,
            };
            let age = num("age").unwrap_or(0.0).max(0.0) as u64;
            let meta = num("meta").unwrap_or(0.0).clamp(0.0, 32767.0) as u16;
            let damage = num("damage").unwrap_or(0.0).clamp(0.0, 65535.0) as u16;
            // (en deux moitiés : un nombre JSON ne garde pas 60 bits)
            // (lues sans la borne des positions : la moitié haute dépasse trente millions dès
            // le cinquième enchantement, ou pour les motifs d'une bannière)
            let half = |k: &str| {
                v.get(k)
                    .and_then(|n| n.as_f64())
                    .filter(|n| (0.0..1.8e10).contains(n))
                    .unwrap_or(0.0) as u64
            };
            let ench = crate::item::Ench(half("ench_lo") | (half("ench_hi") << 30));
            // (nom et description, pour un objet renommé)
            let lore: Vec<String> = v
                .get("lore")
                .and_then(|l| l.as_arr())
                .unwrap_or(&[])
                .iter()
                .filter_map(|l| l.as_str().map(|s| s.to_string()))
                .collect();
            let label = crate::item::label::intern(
                v.get("name").and_then(|n| n.as_str()).unwrap_or(""),
                &lore,
            );
            self.ground.insert(
                id,
                GroundItem {
                    item,
                    meta,
                    damage,
                    ench,
                    label,
                    block,
                    count,
                    body,
                    resting: false,
                    sent: (x, y, z),
                    born: self.tick,
                    age,
                    pickup_at: 0,
                    owner: None,
                },
            );
            loaded += 1;
        }
        if loaded > 0 {
            info!("Objets au sol rechargés : {}", loaded);
        }
    }
}
