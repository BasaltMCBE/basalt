//! Pose de blocs : blocs posés, escaliers et liaisons, dalles doubles, seaux.

use super::*;

impl Server {
    /// Clic droit sur un bloc : ouvrir, utiliser un objet ou poser un bloc.
    pub(super) fn on_place(
        &mut self,
        addr: &SocketAddr,
        target: (i32, i32, i32),
        face: u8,
        click: (f32, f32, f32),
    ) {
        let (x, y, z) = target;
        let (near, item, looks, yaw) = match self.clients.get(addr) {
            // Aventure et spectateur ne posent rien
            Some(c) if c.stage == Stage::InGame && c.dead.is_none() && c.mode.can_build() => {
                let (dx, dy, dz) = (
                    c.pos.0 - x as f32 - 0.5,
                    c.pos.1 - y as f32 - 0.5,
                    c.pos.2 - z as f32 - 0.5,
                );
                // Sens du regard : l'angle annoncé par le jeu, comme en vanilla. C'est ce qui permet
                // de poser un escalier de biais par rapport au bloc visé, pour former un coin.
                let looks = placement::facing(c.yaw);
                (
                    dx * dx + dy * dy + dz * dz <= 8.0 * 8.0,
                    c.inv.held(),
                    looks,
                    c.yaw,
                )
            }
            _ => return,
        };
        // Seau : remplir à une source, ou vider de l'eau ou de la lave
        // (objet désactivé : refusé plus bas, avec le message)
        let item_off = self.held_is_disabled(addr);
        if near && item.count > 0 && !item_off && self.use_bucket(addr, item.id, (x, y, z), face) {
            return;
        }
        // Flacon vide sur de l'eau : une bouteille d'eau
        if near && item.count > 0 && !item_off && self.fill_bottle(addr, item.id, (x, y, z), face) {
            return;
        }
        // Rien de posable en main, mais un bloc dans la seconde main : si un plugin l'a permis
        // à ce joueur (`joueur:setOffhandPlacing`, pour un rush), c'est lui qui se pose. Pas
        // dans le jeu vanilla : éteint par défaut. Le jeu Bedrock envoie le clic avec l'objet
        // de la main, sans rien prévoir.
        let offhand = self
            .clients
            .get(addr)
            .filter(|c| c.offhand_placing)
            .and_then(|c| c.inv.offhand.slots.first().copied())
            .unwrap_or(inventory::ItemStack::EMPTY);
        let from_off = (item.count == 0 || self.block_for(item.id).is_none())
            && offhand.count > 0
            && self.block_for(offhand.id).is_some();
        let item = if from_off { offhand } else { item };
        let block = match self.block_for(item.id) {
            Some(b) if item.count > 0 => b,
            _ => {
                // Rien de posable en main. Si le jeu a quand même dessiné un bloc, il
                // retrouve ce qu'il y a vraiment à cet endroit.
                if item.count > 0 && near && crate::world::World::in_bounds(y) {
                    let current = self.world.get(x, y, z);
                    self.send(
                        addr,
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(x, y, z, current),
                    );
                }
                return;
            }
        };
        // Bloc de commande : seul un opérateur en créatif le pose
        if !self.may_edit_command_blocks(addr)
            && self
                .data
                .as_ref()
                .and_then(|d| d.block_name(block))
                .is_some_and(|n| n.ends_with("command_block"))
        {
            if crate::world::World::in_bounds(y) {
                let current = self.world.get(x, y, z);
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, current),
                );
            }
            return;
        }
        let air = self.world.air;
        // Orientation selon la face cliquée et le regard du joueur ; une porte prend deux blocs
        let default = block;
        let (block, upper) = match (&self.data, self.items_level) {
            (Some(d), 2) => {
                let mut placed = placement::placed_state(
                    d,
                    default,
                    placement::Placement { face, click, looks },
                );
                // Piston, observateur, distributeur : tournés vers le joueur, vers le haut ou le
                // bas seulement s'il se tient tout près (règle de Bedrock)
                let eyes = self.clients.get(addr).map(|c| c.pos).unwrap_or_default();
                let stance = placement::stance(eyes, (x, y, z));
                if let Some(p) = placement::facing_player(d, placed, looks, stance) {
                    placed = p;
                }
                // Bloc créé par un plugin : son orientation, d'après la face cliquée et le regard
                if let Some((custom, _)) = crate::block::custom::variant_of(default) {
                    placed = custom.placed_state(face, looks);
                }
                // Orientation au sol par seizièmes de tour, face au joueur (panneau, bannière)
                let sixteenth = (((yaw + 180.0) * 16.0 / 360.0 + 0.5).floor() as i32) & 15;
                if d.prop(placed, "ground_sign_direction").is_some() {
                    placed = d
                        .with_props(placed, &[("ground_sign_direction", Prop::Int(sixteenth))])
                        .unwrap_or(placed);
                }
                // Panneau : contre un mur, c'est le panneau mural ; pas sous un plafond
                if let Some(wood) = d
                    .block_name(placed)
                    .and_then(|n| n.strip_suffix("standing_sign"))
                    .map(|w| w.to_string())
                {
                    match face {
                        2..=5 => {
                            if let Some(wall) = d.state_from_spec(&format!(
                                "{}wall_sign[facing_direction={}]",
                                wood, face
                            )) {
                                placed = wall;
                            }
                        }
                        0 => {
                            self.send_inventory(addr);
                            return;
                        }
                        _ => {}
                    }
                }
                // Bannière : contre un mur, c'est la bannière murale ; pas sous un plafond
                if d.block_name(placed) == Some("minecraft:standing_banner") {
                    match face {
                        2..=5 => {
                            if let Some(wall) = d.state_from_spec(&format!(
                                "minecraft:wall_banner[facing_direction={}]",
                                face
                            )) {
                                placed = wall;
                            }
                        }
                        0 => {
                            self.send_inventory(addr);
                            return;
                        }
                        _ => {}
                    }
                }
                // Liane : accrochée au bloc cliqué, sur le flanc de sa case qui le touche (bits de
                // `vine_direction_bits` : 1 sud, 2 ouest, 4 nord, 8 est) ; pas sur le dessus ni
                // le dessous d'un bloc
                if d.block_name(placed) == Some("minecraft:vine") {
                    let bits = match face {
                        2 => 1, // face nord cliquée : le bloc est au sud de la liane
                        3 => 4,
                        4 => 8,
                        5 => 2,
                        _ => {
                            self.send_inventory(addr);
                            let current = self.world.get(x, y, z);
                            self.send(
                                addr,
                                bedrock::ID_UPDATE_BLOCK,
                                &bedrock::update_block(x, y, z, current),
                            );
                            return;
                        }
                    };
                    placed = d
                        .with_props(placed, &[("vine_direction_bits", Prop::Int(bits))])
                        .unwrap_or(placed);
                }
                // Tête : pas sous un plafond (le jeu non plus)
                if face == 0
                    && d.block_name(placed)
                        .map(|n| n.ends_with("_head") || n.ends_with("_skull"))
                        .unwrap_or(false)
                {
                    self.send_inventory(addr);
                    return;
                }
                // Feuilles posées à la main : elles ne dépérissent pas
                if d.block_name(placed)
                    .map(|n| n.contains("leaves"))
                    .unwrap_or(false)
                {
                    placed = d
                        .with_props(placed, &[("persistent_bit", Prop::Int(1))])
                        .unwrap_or(placed);
                }
                let mut upper = None;
                if placement::is_door(d, placed) {
                    // Charnière : à droite si une porte se trouve à gauche (double porte), ou si
                    // le côté droit offre plus d'appui que le gauche
                    let left = placement::step(placement::left_of(looks));
                    let door_at = |dx: i32, dz: i32| {
                        d.block_name(self.world.get(x + dx, y, z + dz))
                            .map(|n| n.ends_with("door") && !n.ends_with("trapdoor"))
                            .unwrap_or(false)
                    };
                    let solid = |dx: i32, dz: i32| {
                        (0..2)
                            .filter(|h| self.world.get(x + dx, y + h, z + dz) != air)
                            .count()
                    };
                    let right_hinge = door_at(left.0, left.1)
                        || (!door_at(-left.0, -left.1)
                            && solid(-left.0, -left.1) > solid(left.0, left.1));
                    if right_hinge {
                        placed = d
                            .with_props(placed, &[("door_hinge_bit", Prop::Int(1))])
                            .unwrap_or(placed);
                    }
                    upper = d.with_props(placed, &[("upper_block_bit", Prop::Int(1))]);
                }
                (placed, upper)
            }
            _ => (default, None),
        };
        // Dalle posée sur une dalle du même bois ou de la même pierre : une double dalle
        if near {
            if let Some((pos, double)) = self.double_slab_for(block, (x, y, z), face) {
                self.make_double_slab(addr, pos, double);
                return;
            }
        }
        let same_block = |s: &Self, state: u32| match &s.data {
            Some(d) => {
                d.block_name(state).is_some() && d.block_name(state) == d.block_name(default)
            }
            None => state == default,
        };
        if near && same_block(self, self.world.get(x, y, z)) {
            // Le jeu répète parfois la même pose : elle est déjà enregistrée. Mais en la
            // répétant, il a pu redessiner le bloc avec sa propre orientation : il reçoit de
            // nouveau celle que le serveur a retenue, pour que l'affichage reste fidèle.
            let (current, above) = (self.world.get(x, y, z), self.world.get(x, y + 1, z));
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            if upper.is_some() {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y + 1, z, above),
                );
            }
            return;
        }
        let room_above =
            upper.is_none() || (y < 319 && self.placeable_over(self.world.get(x, y + 1, z)));
        // Lit : la case de la tête (dans le sens du lit) doit être libre aussi, comme dans le jeu
        // (une fleur, un bloc ou un autre lit empêchent de le poser, au lieu d'un demi-lit)
        let bed_head = self.data.as_ref().and_then(|d| {
            (d.block_name(block) == Some("minecraft:bed")).then(|| {
                let (dx, dz) = bed_step(d.prop(block, "direction"));
                (x + dx, y, z + dz)
            })
        });
        let room_above = room_above
            && bed_head.is_none_or(|h| self.placeable_over(self.world.get(h.0, h.1, h.2)));
        let refused = near && room_above && self.plugins.listens("BlockPlaceEvent") && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(block, (x, y, z))),
            ];
            let out = self.fire("BlockPlaceEvent", fields);
            cancelled(&out)
        };
        // Posé dans de l'eau : le bloc la garde s'il le peut (dalle, escalier, clôture…)
        let was = self.world.get(x, y, z);
        let soak = self.is_water_source(was) && self.holds_water(block);
        // Le support que le bloc exige (terre labourée pour une culture, bloc plein pour une torche…)
        let stands = self.can_stand(block, (x, y, z));
        // Un bloc plein ne se pose pas là où se tient quelqu'un (le poseur compris : pour
        // monter, il saute d'abord)
        let refused = refused || (!self.npc_passable(block) && self.body_in((x, y, z), Some(addr)));
        // Bloc ou objet désactivé par l'administration
        let off = !self.disabled.is_empty()
            && ((!from_off && self.held_disabled(addr))
                || self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(block))
                    .map(|n| self.disabled.contains(n.trim_start_matches("minecraft:")))
                    .unwrap_or(false));
        let refused = refused || off;
        if refused
            || !near
            || !room_above
            || !stands
            || !self.placeable_over(was)
            || !self.world.set(x, y, z, block)
        {
            // Pose refusée : le joueur retrouve son inventaire exact et le bloc d'origine
            self.send_inventory(addr);
            let current = self.world.get(x, y, z);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            // (le jeu a pu dessiner la tête du lit de son côté : elle reprend son vrai bloc)
            if let Some(h) = bed_head {
                let there = self.world.get(h.0, h.1, h.2);
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(h.0, h.1, h.2, there),
                );
            }
            return;
        }
        // En créatif, poser un bloc ne le retire pas de la main (comme dans le jeu : le jeu ne
        // le retire pas non plus de son côté, et les deux inventaires resteraient d'accord)
        if let Some(c) = self.clients.get_mut(addr) {
            if c.mode != GameMode::Creative {
                if from_off {
                    c.inv.consume_offhand();
                    c.inv_touched = true;
                } else {
                    c.inv.consume_held();
                }
            }
        }
        // (seconde main : le jeu n'a rien retiré de son côté, il reçoit la nouvelle pile)
        if from_off {
            self.send_inventory_with(addr, true);
        }
        // Dernier bloc de la pile posé : les autres joueurs voient la main vide
        self.show_held(addr);
        // Coffre, four, panneau… : le bloc reçoit ses données
        if let Some(kind) = self.block_at_state(block).and_then(|b| b.tile()) {
            if let Some(new) = tile::create(kind) {
                self.world.tiles.insert((x, y, z), new);
            }
            // Coffre : il s'unit à son voisin
            self.pair_chest(addr, (x, y, z));
            // Panneau : son éditeur s'ouvre chez le poseur
            if kind == crate::block::TileType::Sign {
                self.open_sign_editor(addr, (x, y, z));
            }
            // Lit : il prend la couleur de l'objet posé
            if kind == crate::block::TileType::Bed {
                self.set_bed_color((x, y, z), item.meta.min(15) as u8);
            }
            // Tête : sa sorte, et au sol l'orientation face au joueur ; bannière : sa couleur
            if matches!(
                kind,
                crate::block::TileType::Skull | crate::block::TileType::Banner
            ) {
                let short = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(block))
                    .unwrap_or("")
                    .trim_start_matches("minecraft:")
                    .to_string();
                // (une tête se règle sur le regard même du joueur, sans le demi-tour d'un panneau :
                // avec, elle tournait le dos au joueur, constaté en jeu)
                let facing_player = ((yaw * 16.0 / 360.0 + 0.5).floor() as i32) & 15;
                if let Some(t) = self.world.tiles.get_mut((x, y, z)) {
                    if kind == crate::block::TileType::Skull {
                        t.load_extra(
                            "SkullType",
                            &crate::nbt::Tag::Byte(tile::skull_kind(&short)),
                        );
                        if face == 1 {
                            t.load_extra("Rot", &crate::nbt::Tag::Byte(facing_player as i8));
                        }
                    } else {
                        t.load_extra("Base", &crate::nbt::Tag::Int(item.meta.min(15) as i32));
                        // (… et ses motifs, tissés au métier)
                        if let Some(patterns) = crate::item::banner::to_tag(item.ench.0) {
                            t.load_extra("Patterns", &patterns);
                        }
                    }
                }
                for c in self.clients.values_mut() {
                    c.decor_seen.remove(&(x, y, z));
                }
            }
        }
        if self.cfg.debug {
            let name = self
                .data
                .as_ref()
                .and_then(|d| d.block_name(block))
                .unwrap_or("?")
                .to_string();
            let side = ["bas", "haut", "nord", "sud", "ouest", "est"][looks.min(5) as usize];
            debug!("{} : bloc posé en {} {} {} — {}, face cliquée {}, regard vers {} (angle annoncé {:.0})", addr, x, y, z, name, face, side, yaw);
        }
        // Poudre de redstone : reliée à ses voisines dès la pose
        self.shape_wires_now((x, y, z));
        let block = self.world.get(x, y, z);
        // Le poseur reçoit aussi l'état retenu : son jeu a pu prévoir une autre orientation
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, block),
            None,
        );
        // Lit : sa couleur suit le bloc dans le même tick (sinon il paraît rouge un instant)
        self.send_bed_color((x, y, z));
        // Tête, bannière : leurs données suivent le bloc dans le même tick, et APRÈS lui —
        // envoyées avant, le jeu les oubliait en recevant le bloc et la tête restait de face.
        self.sync_decor();
        self.world.set_wet(x, y, z, soak);
        self.liquid_neighbours((x, y, z));
        if soak {
            let water = self.world.generator().blocks.water;
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, water, 1),
                None,
            );
        }
        self.settle_stairs((x, y, z));
        self.settle_links((x, y, z));
        self.placed_may_fall((x, y, z), block);
        // (une éponge posée boit l'eau autour d'elle)
        if self.data.as_ref().and_then(|d| d.block_name(block)) == Some("minecraft:sponge") {
            self.sponge_absorb((x, y, z));
        }
        // (un rail se raccorde à ses voisins)
        if self
            .data
            .as_ref()
            .and_then(|d| d.block_name(block))
            .map(|n| n.ends_with("rail"))
            .unwrap_or(false)
        {
            self.shape_rails((x, y, z));
        }
        // (un spéléothème pend ou monte, et sa colonne s'épaissit)
        if self.data.as_ref().and_then(|d| d.block_name(block))
            == Some("minecraft:pointed_dripstone")
        {
            self.place_dripstone((x, y, z), face as i32);
        }
        // Bruit de la matière posée
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound_with(bedrock::SOUND_PLACE, centre, block as i32, "", false, -1),
        );
        if let Some(upper) = upper {
            if self.world.set(x, y + 1, z, upper) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y + 1, z, upper),
                    None,
                );
            }
        }
        // Lit : le pied vient d'être posé, la tête le prolonge dans le sens du lit
        let head = self.data.as_ref().and_then(|d| {
            if d.block_name(block) != Some("minecraft:bed") {
                return None;
            }
            let (dx, dz) = bed_step(d.prop(block, "direction"));
            Some((
                (x + dx, y, z + dz),
                d.with_props(block, &[("head_piece_bit", Prop::Int(1))])?,
            ))
        });
        if let Some((at, state)) = head {
            if self.placeable_over(self.world.get(at.0, at.1, at.2))
                && self.world.set(at.0, at.1, at.2, state)
            {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(at.0, at.1, at.2, state),
                    None,
                );
                if let Some(new) = tile::create(crate::block::TileType::Bed) {
                    self.world.tiles.insert(at, new);
                }
                self.set_bed_color(at, item.meta.min(15) as u8);
                self.send_bed_color(at);
            }
        }
        // Citrouille posée sur un T de blocs de fer : un golem ; sur un bloc de cuivre : un
        // golem de cuivre ; crâne de wither squelette sur un T de sable des âmes : le Wither
        if !self.try_build_golem((x, y, z)) && !self.try_build_copper_golem((x, y, z)) {
            self.try_build_wither((x, y, z));
        }
    }

    /// Change un bloc et l'annonce à tout le monde.
    /// Coins d'escaliers : le bloc qui vient de changer et ses quatre voisins prennent la forme
    /// que leur donne leur entourage. Depuis la 1.26, le coin fait partie de l'état du bloc :
    /// c'est au serveur de le calculer, sinon il disparaît au prochain chargement du terrain.
    pub(super) fn settle_stairs(&mut self, pos: (i32, i32, i32)) {
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        if let Some(d) = &self.data {
            for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, y, z) = (pos.0 + dx, pos.1, pos.2 + dz);
                let at = |ax: i32, az: i32| {
                    placement::stair_of(d, self.world.get(x + ax, y, z + az))
                        .map(|(f, top, _)| (f, top))
                };
                if let Some(new) = placement::settled_stair(d, self.world.get(x, y, z), &at) {
                    changes.push(((x, y, z), new));
                }
            }
        }
        for (p, state) in changes {
            self.change_block(p, state);
        }
    }

    /// Après une édition en volume (`/fill`, plugin) : les barrières, murets, vitres, barreaux
    /// et escaliers des cases changées et de leurs voisines prennent la forme que leur donne
    /// leur entourage. Les états sont posés sans être envoyés ; rend ce qui a changé.
    pub(super) fn settle_area(&mut self, cells: &[(i32, i32, i32)]) -> Vec<((i32, i32, i32), u32)> {
        let Some(d) = self.data.clone() else {
            return Vec::new();
        };
        // (chaque état n'est examiné qu'une fois : la plupart des blocs ne se relient pas)
        let mut shaped: HashMap<u32, bool> = HashMap::new();
        let mut seen: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        for &(x, y, z) in cells {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (-1, 0, 0),
                (0, 0, 1),
                (0, 0, -1),
                (0, -1, 0),
            ] {
                let p = (x + dx, y + dy, z + dz);
                if !seen.insert(p) {
                    continue;
                }
                let here = self.world.get(p.0, p.1, p.2);
                let wanted = *shaped.entry(here).or_insert_with(|| {
                    placement::link_of(&d, here).is_some()
                        || placement::stair_of(&d, here).is_some()
                });
                if !wanted {
                    continue;
                }
                let at = |ax: i32, ay: i32, az: i32| self.world.get(p.0 + ax, p.1 + ay, p.2 + az);
                let new = if placement::stair_of(&d, here).is_some() {
                    let near = |ax: i32, az: i32| {
                        placement::stair_of(&d, at(ax, 0, az)).map(|(f, top, _)| (f, top))
                    };
                    placement::settled_stair(&d, here, &near)
                } else {
                    placement::linked_state(&d, here, &at)
                };
                if let Some(new) = new {
                    changes.push((p, new));
                }
            }
        }
        changes.retain(|(p, state)| self.world.set(p.0, p.1, p.2, *state));
        changes
    }

    /// Barrières, murets, vitres et barreaux autour d'un bloc changé : chacun se relie (ou se
    /// détache) de ses voisins. Le bloc lui-même, ses quatre voisins, et celui du dessous (un
    /// muret devient haut ou garde son poteau selon ce qu'il porte).
    pub(super) fn settle_links(&mut self, pos: (i32, i32, i32)) {
        let mut changes: Vec<((i32, i32, i32), u32)> = Vec::new();
        if let Some(d) = &self.data {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (-1, 0, 0),
                (0, 0, 1),
                (0, 0, -1),
                (0, -1, 0),
            ] {
                let (x, y, z) = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                let at = |ax: i32, ay: i32, az: i32| self.world.get(x + ax, y + ay, z + az);
                if let Some(new) = placement::linked_state(d, self.world.get(x, y, z), &at) {
                    changes.push(((x, y, z), new));
                }
            }
        }
        for (p, state) in changes {
            self.change_block(p, state);
        }
    }

    /// Double dalle formée par cette dalle posée (`placed` : état prévu à la place `target`,
    /// contre la face `face`) : sur la dalle cliquée (face du dessus d'une dalle du bas, ou
    /// du dessous d'une dalle du haut), ou dans la moitié libre d'une dalle déjà là.
    pub(super) fn double_slab_for(
        &self,
        placed: u32,
        target: (i32, i32, i32),
        face: u8,
    ) -> Option<((i32, i32, i32), u32)> {
        let d = self.data.as_ref()?;
        let name = d.block_name(placed)?;
        let double = placement::double_slab_of(d, placed)?;
        let half = |s: u32| match d.prop(s, "minecraft:vertical_half") {
            Some(Prop::Str(h)) => Some(h == "top"),
            _ => None,
        };
        let same = |s: u32| d.block_name(s) == Some(name);
        // 1. La dalle cliquée elle-même
        let clicked = bedrock::unplace_target(target, face);
        let c = self.world.get(clicked.0, clicked.1, clicked.2);
        if same(c)
            && ((face == 1 && half(c) == Some(false)) || (face == 0 && half(c) == Some(true)))
        {
            return Some((clicked, double));
        }
        // 2. Une dalle déjà à l'endroit visé, dont la moitié libre est celle que vise le joueur
        let t = self.world.get(target.0, target.1, target.2);
        if same(t) && half(t).is_some() && half(t) != half(placed) {
            return Some((target, double));
        }
        None
    }

    /// Transforme une dalle en double dalle (la dalle tenue est consommée).
    pub(super) fn make_double_slab(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        double: u32,
    ) {
        let (x, y, z) = pos;
        let current = self.world.get(x, y, z);
        let refused = self.plugins.listens("BlockPlaceEvent") && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(double, pos)),
            ];
            let out = self.fire("BlockPlaceEvent", fields);
            cancelled(&out)
        };
        if refused || !self.world.set(x, y, z, double) {
            self.send_inventory(addr);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(x, y, z, current),
            );
            return;
        }
        if let Some(c) = self.clients.get_mut(addr) {
            if c.mode != GameMode::Creative {
                c.inv.consume_held();
            }
        }
        self.show_held(addr);
        self.broadcast(
            bedrock::ID_UPDATE_BLOCK,
            &bedrock::update_block(x, y, z, double),
            None,
        );
        self.liquid_neighbours((x, y, z));
        // Une double dalle est un bloc plein : elle ne garde pas d'eau
        if self.world.is_wet(x, y, z) {
            self.world.set_wet(x, y, z, false);
            let air = self.world.air;
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(x, y, z, air, 1),
                None,
            );
        }
        if self.cfg.debug {
            debug!("{} : double dalle en {} {} {}", addr, x, y, z);
        }
    }

    /// Seau tenu en main, clic sur un bloc (`target` : la case devant la face cliquée).
    /// Renvoie vrai si le seau a servi (ou si l'objet tenu est un seau, même sans effet).
    pub(super) fn use_bucket(
        &mut self,
        addr: &SocketAddr,
        item: i16,
        target: (i32, i32, i32),
        face: u8,
    ) -> bool {
        use crate::world::liquid::Fluid;
        let name = match self.data.as_ref().and_then(|d| d.item_by_id(item)) {
            Some(def) => def.name.trim_start_matches("minecraft:").to_string(),
            None => return false,
        };
        let filled = match name.as_str() {
            "bucket" => None,
            // (un seau de poisson, d'axolotl ou de têtard verse son eau, et la créature avec)
            "water_bucket"
            | "cod_bucket"
            | "salmon_bucket"
            | "tropical_fish_bucket"
            | "pufferfish_bucket"
            | "axolotl_bucket"
            | "tadpole_bucket" => Some(Fluid::Water),
            "lava_bucket" => Some(Fluid::Lava),
            _ => return false,
        };
        let Some(liquids) = self.liquids.as_ref() else {
            return true;
        };
        let clicked = bedrock::unplace_target(target, face);
        let creative = self
            .clients
            .get(addr)
            .map(|c| c.mode == GameMode::Creative)
            .unwrap_or(false);
        let at = |s: &Self, p: (i32, i32, i32)| s.world.get(p.0, p.1, p.2);
        // Ce que l'opération change : (position, nouveau bloc, eau gardée dans le bloc ?)
        let (pos, state, wet, give): ((i32, i32, i32), u32, Option<bool>, &str) = match filled {
            None => {
                // Remplir : la source cliquée, sinon celle devant la face (le jeu vise parfois
                // le bloc sous l'eau), ou l'eau d'un bloc posé dans l'eau
                let source =
                    [clicked, target]
                        .into_iter()
                        .find_map(|p| match liquids.fluid(at(self, p)) {
                            Some((f, 0)) => Some((p, f)),
                            _ => None,
                        });
                match source {
                    Some((p, f)) => (
                        p,
                        self.world.air,
                        None,
                        if f == Fluid::Water {
                            "water_bucket"
                        } else {
                            "lava_bucket"
                        },
                    ),
                    None if self.world.is_wet(clicked.0, clicked.1, clicked.2) => {
                        (clicked, at(self, clicked), Some(false), "water_bucket")
                    }
                    None => {
                        self.send_inventory(addr);
                        return true;
                    }
                }
            }
            Some(fluid) => {
                let source = liquids.source(fluid);
                let c = at(self, clicked);
                if fluid == Fluid::Water
                    && self.holds_water(c)
                    && !self.world.is_wet(clicked.0, clicked.1, clicked.2)
                {
                    // Vidé sur une dalle, un escalier… : le bloc garde l'eau
                    (clicked, c, Some(true), "bucket")
                } else if self.replaceable(c) && liquids.fluid(c) != Some((fluid, 0)) {
                    (clicked, source, None, "bucket")
                } else if self.replaceable(at(self, target)) {
                    (target, source, None, "bucket")
                } else {
                    self.send_inventory(addr);
                    let current = at(self, target);
                    self.send(
                        addr,
                        bedrock::ID_UPDATE_BLOCK,
                        &bedrock::update_block(target.0, target.1, target.2, current),
                    );
                    return true;
                }
            }
        };
        let event_block = if filled.is_some() {
            state
        } else {
            at(self, pos)
        };
        let event = if filled.is_some() {
            "BlockPlaceEvent"
        } else {
            "BlockBreakEvent"
        };
        let refused = self.plugins.listens(event) && {
            let fields = vec![
                ("player", self.name_json(addr)),
                ("block", self.block_json(event_block, pos)),
            ];
            let out = self.fire(event, fields);
            cancelled(&out)
        };
        let before = at(self, pos);
        // Dans le Nether, l'eau versée s'évapore aussitôt (même dans une dalle) : le seau se
        // vide sans rien poser, comme dans le jeu. Un poisson versé arrive quand même.
        if !refused && filled == Some(Fluid::Water) && self.world.generator().kind.dimension() == 1
        {
            let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            self.send_near(
                centre,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("fizz", centre, "", false, -1),
            );
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, before),
            );
            if wet.is_some() {
                self.send(
                    addr,
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block_layer(pos.0, pos.1, pos.2, self.world.air, 1),
                );
            }
            if name != "water_bucket" {
                self.bucket_release(&name, pos);
            }
            if !creative {
                if let Some(id) = self.item_id("bucket") {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.replace_held(id);
                    }
                }
            }
            self.send_inventory(addr);
            self.show_held(addr);
            return true;
        }
        if refused || (state != before && !self.world.set(pos.0, pos.1, pos.2, state)) {
            self.send_inventory(addr);
            self.send(
                addr,
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, before),
            );
            return true;
        }
        if state != before {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(pos.0, pos.1, pos.2, state),
                None,
            );
        }
        if let Some(wet) = wet {
            self.world.set_wet(pos.0, pos.1, pos.2, wet);
            let layer = if wet {
                self.world.generator().blocks.water
            } else {
                self.world.air
            };
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block_layer(pos.0, pos.1, pos.2, layer, 1),
                None,
            );
        }
        self.liquid_neighbours(pos);
        if name != "water_bucket" && filled == Some(Fluid::Water) {
            self.bucket_release(&name, pos);
        }
        // En survie, le seau change ; en créatif, il reste tel quel
        if !creative {
            if let Some(id) = self.item_id(give) {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.replace_held(id);
                }
            }
        }
        self.send_inventory(addr);
        self.show_held(addr);
        if self.cfg.debug {
            debug!(
                "{} : seau ({}) en {} {} {}",
                addr, name, pos.0, pos.1, pos.2
            );
        }
        true
    }

    /// Seau vide utilisé sans viser de bloc : la première source de liquide sur la ligne du
    /// regard (5 blocs au plus) est ramassée.
    pub(super) fn bucket_in_air(&mut self, addr: &SocketAddr) {
        let Some((eye, pitch, yaw, item)) = self
            .clients
            .get(addr)
            .map(|c| (c.pos, c.pitch, c.yaw, c.inv.held()))
        else {
            return;
        };
        let empty_bucket = self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(item.id))
            .map(|d| d.name == "minecraft:bucket")
            .unwrap_or(false);
        let Some(liquids) = self.liquids.as_ref() else {
            return;
        };
        if !empty_bucket || item.count == 0 {
            return;
        }
        let (p, y) = (pitch.to_radians(), yaw.to_radians());
        let dir = (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
        let mut hit = None;
        for i in 1..=50 {
            let d = i as f32 * 0.1;
            let b = (
                (eye.0 + dir.0 * d).floor() as i32,
                (eye.1 + dir.1 * d).floor() as i32,
                (eye.2 + dir.2 * d).floor() as i32,
            );
            let s = self.world.get(b.0, b.1, b.2);
            if let Some((_, depth)) = liquids.fluid(s) {
                if depth == 0 {
                    hit = Some(b);
                    break;
                }
            } else if s != self.world.air {
                break;
            }
        }
        if let Some(b) = hit {
            // Même chemin qu'un clic sur la face du dessus de la source
            self.use_bucket(addr, item.id, (b.0, b.1 + 1, b.2), 1);
        }
    }

    /// Un bloc peut-il être posé à la place de celui-ci (air, eau, lave) ?
    pub(super) fn replaceable(&self, state: u32) -> bool {
        if state == self.world.air {
            return true;
        }
        match self.data.as_ref().and_then(|d| d.block_name(state)) {
            Some(n) => matches!(
                n,
                "minecraft:water"
                    | "minecraft:flowing_water"
                    | "minecraft:lava"
                    | "minecraft:flowing_lava"
                    | "minecraft:bubble_column"
            ),
            None => state == self.world.generator().blocks.water,
        }
    }

    /// Eau immobile (une source) : c'est elle qu'un bloc posé dedans peut garder.
    pub(super) fn is_water_source(&self, state: u32) -> bool {
        match &self.data {
            Some(d) => match d.block_name(state) {
                Some("minecraft:bubble_column") => true,
                Some("minecraft:water" | "minecraft:flowing_water") => {
                    matches!(d.prop(state, "liquid_depth"), Some(Prop::Int(0)) | None)
                }
                _ => false,
            },
            None => state == self.world.generator().blocks.water,
        }
    }

    /// Le bloc peut-il contenir de l'eau, comme dans le jeu ?
    pub(super) fn holds_water(&self, state: u32) -> bool {
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return false;
        };
        let n = name.trim_start_matches("minecraft:");
        if n.contains("double_slab") || n.ends_with("_double_slab") {
            return false;
        }
        const ENDS: [&str; 18] = [
            "_slab",
            "_stairs",
            "_fence",
            "_fence_gate",
            "_wall",
            "_trapdoor",
            "_sign",
            "_hanging_sign",
            "_coral",
            "_coral_fan",
            "glass_pane",
            "_bars",
            "lantern",
            "chain",
            "_candle",
            "_rod",
            "_grate",
            "_bud",
        ];
        ENDS.iter().any(|e| n.ends_with(e))
            || matches!(
                n,
                "ladder"
                    | "chest"
                    | "trapped_chest"
                    | "ender_chest"
                    | "scaffolding"
                    | "sea_pickle"
                    | "conduit"
                    | "candle"
                    | "hopper"
                    | "amethyst_cluster"
                    | "pointed_dripstone"
                    | "mangrove_roots"
                    | "heavy_core"
                    | "barrier"
                    | "copper_chain"
                    | "decorated_pot"
            )
    }
}
