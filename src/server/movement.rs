//! Déplacements : joueurs (mouvement, téléportation, chutes), chunks autour d'eux, PNJ.

use super::*;

impl Server {
    /// Déplace un joueur (plugin, ou retour à sa dernière position).
    pub(super) fn teleport(&mut self, addr: &SocketAddr, pos: (f32, f32, f32)) {
        if !(pos.0.is_finite() && pos.1.is_finite() && pos.2.is_finite())
            || pos.0.abs() > 3.0e7
            || pos.2.abs() > 3.0e7
        {
            return;
        }
        let pos = (pos.0, pos.1.clamp(-64.0, 400.0), pos.2);
        let packet = match self.clients.get_mut(addr) {
            Some(c) => {
                c.pos = pos;
                // (le prochain PlayerMoveEvent part d'ici, pas d'avant la téléportation)
                c.event_pos = Some((pos.0, pos.1 - EYE, pos.2));
                c.fall_peak = None;
                // Les autres joueurs le voient à sa nouvelle place, même s'il ne bouge plus
                c.moved_tick = self.tick + 1;
                // Le terrain de sa nouvelle place part tout de suite, sans attendre qu'il bouge
                Self::recenter_chunks(c, pos);
                bedrock::teleport_player(c.protocol, c.id, pos, c.pitch, c.yaw, c.head_yaw)
            }
            None => return,
        };
        self.send(addr, bedrock::ID_MOVE_PLAYER, &packet);
    }

    /// Le joueur a changé de chunk (en marchant, ou téléporté) : les chunks de sa nouvelle zone
    /// partent, ceux qui en sortent sont oubliés.
    pub(super) fn recenter_chunks(c: &mut Client, pos: (f32, f32, f32)) {
        let center = ((pos.0.floor() as i32) >> 4, (pos.2.floor() as i32) >> 4);
        if c.chunks_sent && center != c.center {
            c.center = center;
            // Le jeu oublie les chunks qui sortent de sa zone : le serveur aussi, pour
            // les renvoyer si le joueur revient. (La zone annoncée au jeu dépasse d'un
            // chunk celle-ci : il ne jette jamais un chunk que le serveur croit chargé.)
            let r = c.radius;
            c.loaded.retain(|(x, z)| {
                (x - center.0) * (x - center.0) + (z - center.1) * (z - center.1) <= r * r
            });
            let loaded = &c.loaded;
            c.delivered.retain(|xz| loaded.contains(xz));
            let wanted = Self::chunks_around(center, c.radius);
            c.queue = wanted
                .into_iter()
                .filter(|xz| !c.loaded.contains(xz))
                .collect();
        }
    }

    /// Chunks d'un disque de rayon donné, du centre vers l'extérieur.
    pub(super) fn chunks_around(center: (i32, i32), radius: i32) -> Vec<(i32, i32)> {
        let mut coords = Vec::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx * dx + dz * dz <= radius * radius {
                    coords.push((dx * dx + dz * dz, center.0 + dx, center.1 + dz));
                }
            }
        }
        coords.sort();
        coords.into_iter().map(|(_, x, z)| (x, z)).collect()
    }

    /// Le joueur annonce une nouvelle position. Une position invalide (plus de `MAX_STEP`
    /// blocs d'un coup) est refusée et le joueur est replacé ; sinon le terrain manquant est
    /// préparé.
    pub(super) fn on_move(&mut self, addr: &SocketAddr, input: bedrock::Input) {
        // Mort : il attend sur l'écran de mort, ses mouvements sont ignorés
        if self
            .clients
            .get(addr)
            .map(|c| c.dead.is_some())
            .unwrap_or(true)
        {
            return;
        }
        let footing = self.footing(input.pos);
        // Une chute qui traverse de l'eau s'arrête là, même si l'eau est restée entre deux
        // mouvements ou n'était qu'au niveau du corps (voir `fall_meets_water`)
        let wet = self
            .clients
            .get(addr)
            .and_then(|c| c.fall_peak.map(|_| c.pos.1))
            .map(|from| self.fall_meets_water(from, input.pos))
            .unwrap_or(false);
        let mut fall: Option<Cause> = None;
        let mut fall_amount = 0.0;
        let mut landed: Option<(f32, (f32, f32, f32))> = None;
        // En élytres : le jeu plane et pique bien plus vite qu'il ne court ; au sol ou dans
        // l'eau, le vol cesse
        let gliding = self.clients.get(addr).map(|c| c.gliding).unwrap_or(false);
        if gliding && matches!(footing, Footing::Liquid | Footing::Solid) {
            self.stop_gliding(addr);
        }
        let gliding = gliding && !matches!(footing, Footing::Liquid | Footing::Solid);
        // En selle : la vitesse est celle de la monture, et pas de chute
        let riding = self
            .clients
            .get(addr)
            .map(|c| c.riding.is_some())
            .unwrap_or(false);
        let check = self.cfg.movement_check && !riding;
        // Le déplacement sera diffusé au prochain tick
        let tick = self.tick + 1;
        let mut correction = None;
        match self.clients.get_mut(addr) {
            Some(c) => {
                // Tourner la tête sans avancer se voit aussi chez les autres joueurs
                let turn =
                    |a: f32, b: f32| ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs() >= 1.0;
                if turn(input.pitch, c.shown_look.0)
                    || turn(input.yaw, c.shown_look.1)
                    || turn(input.head_yaw, c.shown_look.2)
                {
                    c.shown_look = (input.pitch, input.yaw, input.head_yaw);
                    c.moved_tick = tick;
                }
                c.pitch = input.pitch;
                c.yaw = input.yaw;
                c.head_yaw = input.head_yaw;
                let pos = input.pos;
                let (dx, dy, dz) = (pos.0 - c.pos.0, pos.1 - c.pos.1, pos.2 - c.pos.2);
                let horizontal = (dx * dx + dz * dz).sqrt();
                c.vel = (dx, dy, dz);
                if gliding {
                    c.fall_peak = None;
                }
                if check && c.chunks_sent && (horizontal > MAX_STEP || dy.abs() > MAX_STEP_VERTICAL)
                {
                    c.corrections += 1;
                    if c.corrections == 1 || c.corrections % 200 == 0 {
                        warn!(
                            "{} : déplacement invalide ({:.1} blocs d'un coup, {} fois) — joueur replacé",
                            c.name.as_deref().unwrap_or("?"),
                            horizontal.max(dy.abs()),
                            c.corrections,
                        );
                    }
                    correction = Some(bedrock::teleport_player(
                        c.protocol, c.id, c.pos, c.pitch, c.yaw, c.head_yaw,
                    ));
                }
                if correction.is_none() {
                    if horizontal > 0.0 || dy != 0.0 {
                        c.moved_tick = tick;
                    }
                    // Chute : hauteur la plus haute en l'air, dégâts à l'arrivée au sol
                    let feet = pos.1 - player_eye_height();
                    if feet < -128.0 {
                        fall = Some(Cause::Void);
                    } else if footing == Footing::Unknown {
                        // (terrain pas encore là : la chute en cours reste en suspens)
                    } else if !c.mode.takes_damage()
                        || footing == Footing::Liquid
                        || wet
                        || riding
                        || gliding
                        || (c.allow_flight && c.flying)
                    {
                        c.fall_peak = None;
                    } else if footing == Footing::Air {
                        // Départ d'un saut : il fatigue (davantage en courant)
                        if c.fall_peak.is_none() && dy > 0.0 {
                            c.exhaustion += if c.sprinting { 0.2 } else { 0.05 };
                        }
                        c.fall_peak = Some(c.fall_peak.map(|p| p.max(feet)).unwrap_or(feet));
                    } else if let Some(peak) = c.fall_peak.take() {
                        landed = Some((peak - feet, (pos.0, feet, pos.2)));
                        let damage = fall_damage(peak - feet);
                        if damage > 0.0 {
                            fall = Some(Cause::Fall);
                            fall_amount = damage;
                        }
                    }
                    // Courir et nager fatiguent (marcher, non) ; un joueur couché ne bouge pas
                    if c.mode.takes_damage() && horizontal < MAX_STEP {
                        c.exhaustion += horizontal
                            * if footing == Footing::Liquid {
                                0.01
                            } else if c.sprinting {
                                0.1
                            } else {
                                0.0
                            };
                    }
                    c.pos = pos;
                    // (en chute dès qu'il est sous le sommet de son saut, comme le juge le jeu :
                    // un seuil sur le dernier mouvement ratait des coups critiques)
                    c.grounded = footing != Footing::Air;
                    c.falling = footing == Footing::Air
                        && (dy < 0.0 || c.fall_peak.map(|p| feet < p - 0.001).unwrap_or(false));
                    Self::recenter_chunks(c, pos);
                }
            }
            None => return,
        }
        if let Some(packet) = correction {
            self.send(addr, bedrock::ID_MOVE_PLAYER, &packet);
        }
        if riding {
            self.follow_rider(addr);
        }
        // Sur la pointe d'une stalagmite : deux fois plus mal, et dès la moindre chute
        if let Some((distance, feet)) = landed {
            if self.on_stalagmite(feet) {
                let damage = fall_damage(distance + 2.5) * 2.0;
                if damage > 0.0 {
                    fall = Some(Cause::Block(contact::Hazard::Stalagmite));
                    fall_amount = damage;
                }
            }
        }
        if let Some(cause) = fall {
            // (une chute qui fait mal s'entend : les wardens l'entendent)
            self.vibrate(addr, 35);
            self.hurt(addr, fall_amount, cause);
        }
    }

    /// Ordre d'un plugin à ses PNJ. Un PNJ appartient au plugin qui l'a créé : les autres
    /// ne peuvent ni le déplacer ni le retirer.
    pub(super) fn npc_order(&mut self, owner: String, order: NpcOrder) {
        const MAX_NPCS: usize = 512;
        let mine = |n: &Npc| n.owner == owner;
        match order {
            NpcOrder::Spawn(name, x, y, z) => {
                let key = name.to_lowercase();
                if let Some(n) = self.npcs.get(&key) {
                    if !mine(n) {
                        warn!(
                            "[{}] le PNJ « {} » appartient déjà au plugin {}",
                            owner, name, n.owner
                        );
                        return;
                    }
                }
                if !self.npcs.contains_key(&key) && self.npcs.len() >= MAX_NPCS {
                    warn!("[{}] trop de PNJ ({} au plus)", owner, MAX_NPCS);
                    return;
                }
                // Un PNJ replacé change d'identifiant : les joueurs le voient réapparaître
                let id = self.next_id;
                self.next_id += 1;
                self.npcs.insert(
                    key,
                    Npc {
                        id,
                        owner,
                        name,
                        pos: (x, y, z),
                        velocity: (0.0, 0.0),
                        fall: 0.0,
                        yaw: 0.0,
                        pitch: 0.0,
                        moved_tick: self.tick,
                        skin: None,
                    },
                );
            }
            NpcOrder::Walk(name, vx, vz) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.velocity = (vx / 20.0, vz / 20.0);
                    if vx != 0.0 || vz != 0.0 {
                        n.yaw = (-vx).atan2(vz).to_degrees();
                    }
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Teleport(name, x, y, z) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.pos = (x, y, z);
                    n.fall = 0.0;
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Look(name, yaw, pitch) => {
                if let Some(n) = self.npcs.get_mut(&name.to_lowercase()).filter(|n| mine(n)) {
                    n.yaw = yaw;
                    n.pitch = pitch;
                    n.moved_tick = self.tick;
                }
            }
            NpcOrder::Remove(name) => {
                let key = name.to_lowercase();
                if self.npcs.get(&key).map(mine).unwrap_or(false) {
                    self.npcs.remove(&key);
                }
            }
            NpcOrder::RemoveAll => self.npcs.retain(|_, n| n.owner != owner),
        }
    }

    /// Peut-on traverser ce bloc à pied (air, eau, herbes, fleurs…) ?
    pub(super) fn npc_passable(&self, state: u32) -> bool {
        // (le feu ne porte rien : une créature le traverse, elle ne monte pas dessus)
        self.replaceable(state)
            || self
                .data
                .as_ref()
                .and_then(|d| d.block_name(state))
                .map(|n| washed_away(n) || n == "minecraft:fire" || n == "minecraft:soul_fire")
                .unwrap_or(false)
    }

    /// Fait avancer les PNJ qui marchent : ils montent les marches d'un bloc, tombent dans
    /// les trous et s'arrêtent devant un mur.
    pub(super) fn move_npcs(&mut self) {
        let keys: Vec<String> = self.npcs.keys().cloned().collect();
        for key in keys {
            let n = match self.npcs.get(&key) {
                Some(n) => n.clone(),
                None => continue,
            };
            let (mut x, mut y, mut z) = n.pos;
            let mut fall = n.fall;
            // Jamais de génération de terrain dans le tick : le chunk où il se trouve et celui
            // où il va sont demandés aux fils de génération, et le PNJ attend qu'ils soient prêts
            let ahead = (x + n.velocity.0 * 60.0, z + n.velocity.1 * 60.0);
            let here = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
            let next = (
                ((x + n.velocity.0).floor() as i32) >> 4,
                ((z + n.velocity.1).floor() as i32) >> 4,
            );
            let far = ((ahead.0.floor() as i32) >> 4, (ahead.1.floor() as i32) >> 4);
            for (cx, cz) in [here, next, far] {
                self.world.prepare(cx, cz);
            }
            if !self.world.is_ready(here.0, here.1) || !self.world.is_ready(next.0, next.1) {
                continue;
            }
            let free = |s: &Self, x: f32, y: f32, z: f32| {
                let (bx, by, bz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                s.npc_passable(s.world.get(bx, by, bz))
                    && s.npc_passable(s.world.get(bx, by + 1, bz))
            };
            let mut moved = false;
            if n.velocity != (0.0, 0.0) {
                let (nx, nz) = (x + n.velocity.0, z + n.velocity.1);
                if free(self, nx, y, nz) {
                    x = nx;
                    z = nz;
                    moved = true;
                } else if fall == 0.0 && free(self, nx, y.floor() + 1.0, nz) {
                    // Marche d'un bloc
                    x = nx;
                    z = nz;
                    y = y.floor() + 1.0;
                    moved = true;
                }
            }
            // Chute : le sol est-il sous les pieds ?
            let below = self.world.get(
                x.floor() as i32,
                (y - 0.01).floor() as i32,
                z.floor() as i32,
            );
            if self.npc_passable(below) && y > -64.0 {
                fall = (fall + 0.08).min(3.0);
                let mut ny = y - fall;
                // Atterrit sur le premier bloc solide rencontré
                let mut by = (y - 0.01).floor() as i32;
                while by as f32 >= ny.floor() {
                    if !self.npc_passable(self.world.get(x.floor() as i32, by, z.floor() as i32)) {
                        ny = (by + 1) as f32;
                        fall = 0.0;
                        break;
                    }
                    by -= 1;
                }
                y = ny.max(-64.0);
                moved = true;
            } else {
                fall = 0.0;
                // Coincé dans un bloc (posé sur lui, terrain qui change) : remonte
                if !self.npc_passable(self.world.get(
                    x.floor() as i32,
                    y.floor() as i32,
                    z.floor() as i32,
                )) {
                    y = y.floor() + 1.0;
                    moved = true;
                }
            }
            if let Some(m) = self.npcs.get_mut(&key) {
                m.pos = (x, y, z);
                m.fall = fall;
                if moved {
                    m.moved_tick = self.tick;
                }
            }
        }
    }

    /// Range les chunks encodés par les fils chez leur joueur, quel que soit son monde. Un
    /// chunk demandé avant un changement de monde porte un numéro dépassé : il est jeté.
    pub(super) fn collect_chunks(&mut self) {
        while let Ok((addr, owner, seq, chunk)) = self.chunk_pool.done.try_recv() {
            if let Some(c) = self
                .client_mut_anywhere(&addr)
                .filter(|c| c.id == owner && seq >= c.chunk_sent)
            {
                c.chunk_ready.insert(seq, chunk);
            }
        }
    }

    /// Envoie quelques chunks en attente à chaque joueur, pour étaler la charge.
    pub(super) fn send_queued_chunks(&mut self) {
        // 2. Nouveaux chunks à encoder (quelques-uns par tick et par joueur, sans trop d'avance)
        let exp = self.experiment;
        let mut jobs = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            // (un jeu très en retard : son terrain attend qu'il ait rattrapé)
            if self
                .slow
                .get(addr)
                .map(|n| *n >= SLOW_HEAVY)
                .unwrap_or(false)
            {
                continue;
            }
            let features = crate::versions::features(c.protocol);
            for _ in 0..CHUNKS_PER_TICK {
                if c.chunk_next - c.chunk_sent >= MAX_CHUNKS_IN_FLIGHT {
                    break;
                }
                let (x, z) = match c.queue.pop_front() {
                    Some(xz) => xz,
                    None => break,
                };
                c.loaded.insert((x, z));
                jobs.push(ChunkJob {
                    addr: *addr,
                    owner: c.id,
                    seq: c.chunk_next,
                    x,
                    z,
                    version: self.world.chunk_version(x, z),
                    view: self.world.view(),
                    exp,
                    features,
                    compression: c.compression,
                });
                c.chunk_next += 1;
            }
        }
        for job in jobs {
            let _ = self.chunk_pool.jobs.send(job);
        }
        // 3. Envoi, dans l'ordre, de ceux qui sont prêts. Un chunk modifié pendant son
        // encodage est réencodé ici, pour ne jamais effacer un bloc déjà envoyé à part.
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        let mut stale: Vec<(SocketAddr, i32, i32, crate::versions::Features, bool)> = Vec::new();
        let mut spawn: Vec<(SocketAddr, bool, i64)> = Vec::new();
        let mut zones: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for (addr, c) in self.clients.iter_mut() {
            let mut wave: Vec<(i32, i32)> = Vec::new();
            while let Some(chunk) = c.chunk_ready.remove(&c.chunk_sent) {
                c.chunk_sent += 1;
                if c.loaded.contains(&(chunk.x, chunk.z)) {
                    c.delivered.insert((chunk.x, chunk.z));
                    wave.push((chunk.x, chunk.z));
                }
                if chunk.version != self.world.chunk_version(chunk.x, chunk.z) {
                    stale.push((
                        *addr,
                        chunk.x,
                        chunk.z,
                        crate::versions::features(c.protocol),
                        c.compression,
                    ));
                } else {
                    out.push((*addr, chunk.packet));
                }
            }
            if c.spawn_pending
                && ((c.queue.is_empty() && c.chunk_sent == c.chunk_next)
                    || (c.spawn_quick != 0 && c.chunk_sent >= c.spawn_quick))
            {
                c.spawn_pending = false;
                spawn.push((*addr, c.spawn_quick != 0 && c.spawn_dimension, c.id));
                c.spawn_quick = 0;
            }
            // Comme le serveur officiel (relevé par capture) : la zone servie suit la position
            // exacte du joueur, et l'annonce porte les chunks qui viennent de partir. Annoncée
            // seulement au passage d'un chunk, elle restait centrée sur un bord : le jeu
            // pouvait jeter des chunks lointains que le serveur croyait chargés. (Le serveur
            // officiel la répète à chaque tick ; ici, seulement quand elle change.)
            let at = (
                c.pos.0.floor() as i32,
                c.pos.1.floor() as i32,
                c.pos.2.floor() as i32,
            );
            if c.chunks_sent && (at != c.zone || !wave.is_empty()) {
                c.zone = at;
                zones.push((
                    *addr,
                    bedrock::chunk_publisher_update_with(
                        c.pos.0.floor() as i32,
                        c.pos.1.floor() as i32,
                        c.pos.2.floor() as i32,
                        (c.radius as u32 + 1) * 16,
                        &wave,
                    ),
                ));
            }
        }
        for (addr, x, z, features, compression) in stale {
            let pk = build_chunk(
                self.experiment,
                self.world.generator().kind.dimension(),
                x,
                z,
                self.world.chunk_payload(x, z),
                features,
            );
            out.push((
                addr,
                bedrock::encode_packet(bedrock::ID_LEVEL_CHUNK, &pk, compression),
            ));
        }
        for (addr, packet) in out {
            if timings::is_enabled() {
                let e = self
                    .sent_stats
                    .entry(bedrock::ID_LEVEL_CHUNK)
                    .or_insert((0, 0));
                (e.0, e.1) = (e.0 + 1, e.1 + packet.len() as u64);
            }
            self.net_send(&addr, &packet);
        }
        for (addr, zone) in zones {
            self.send(&addr, bedrock::ID_CHUNK_PUBLISHER_UPDATE, &zone);
        }
        for (addr, changed_dimension, runtime) in spawn {
            self.send(
                &addr,
                bedrock::ID_PLAY_STATUS,
                &bedrock::play_status(bedrock::STATUS_PLAYER_SPAWN),
            );
            // Le point d'apparition du monde : sans lui la boussole n'a rien à viser et tourne
            // sans fin dans la main
            self.send_world_spawn(&addr);
            // D'une dimension à l'autre, le jeu attend aussi « changement terminé » : sans lui
            // le joueur ne peut plus bouger
            if changed_dimension {
                self.send(
                    &addr,
                    bedrock::ID_PLAYER_ACTION,
                    &bedrock::player_action(runtime as u64, bedrock::ACTION_DIMENSION_CHANGE_DONE),
                );
            }
            // Arrivé par transfert : son jeu n'annoncera pas qu'il est prêt (il l'a déjà fait
            // sur le serveur précédent), le serveur le fait à sa place
            if self.arriving.contains(&addr) {
                self.arrived(&addr, runtime);
            }
        }
    }

    /// L'eau arrête une chute : vrai si le corps du joueur (position à hauteur des yeux)
    /// touche de l'eau, ou en a traversé depuis sa position précédente (`from`, yeux) : eau
    /// immobile ou courante, colonne de bulles, plantes aquatiques et blocs gorgés d'eau.
    /// Comme dans le jeu, plonger de n'importe quelle hauteur ne fait pas mal.
    pub(super) fn fall_meets_water(&self, from: f32, eye: (f32, f32, f32)) -> bool {
        let feet = eye.1 - player_eye_height();
        let low = (feet + 0.01).floor() as i32;
        // (du bas des pieds au haut de la tête, et jusqu'où il était avant ce mouvement)
        let high = (from.max(eye.1) - player_eye_height() + 1.79).floor() as i32;
        let high = high.min(low + 12);
        let p = &self.world.generator().blocks;
        for (dx, dz) in BODY_CORNERS {
            let (x, z) = ((eye.0 + dx).floor() as i32, (eye.2 + dz).floor() as i32);
            for y in low..=high {
                let Some(state) = self.world.get_loaded(x, y, z) else {
                    continue;
                };
                if state == self.world.air {
                    continue;
                }
                if state == p.water || p.aquatic.contains(&state) || self.world.is_wet(x, y, z) {
                    return true;
                }
                let water = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(state))
                    .map(|n| {
                        let n = n.strip_prefix("minecraft:").unwrap_or(n);
                        matches!(n, "water" | "flowing_water" | "bubble_column")
                    })
                    .unwrap_or(false);
                if water {
                    return true;
                }
            }
        }
        false
    }

    /// Sous les pieds d'un joueur (position à hauteur des yeux) : sol, liquide ou vide.
    pub(super) fn footing(&self, eye: (f32, f32, f32)) -> Footing {
        let feet = eye.1 - player_eye_height();
        let air = self.world.air;
        let mut found = Footing::Air;
        // Les quatre coins du joueur (un peu moins de 0,3 bloc autour de son centre, voir
        // `BODY_CORNERS`), juste sous ses pieds et à hauteur de ses pieds (liquide)
        for (dx, dz) in BODY_CORNERS {
            let (x, z) = ((eye.0 + dx).floor() as i32, (eye.2 + dz).floor() as i32);
            for (y, below) in [
                ((feet + 0.01).floor() as i32, false),
                ((feet - 0.05).floor() as i32, true),
            ] {
                // (sans jamais générer de chunk ici : à 500 joueurs qui explorent, les
                // générer pendant le traitement des mouvements figeait la boucle du jeu)
                let Some(state) = self.world.get_loaded(x, y, z) else {
                    return Footing::Unknown;
                };
                // (une herbe ou une fleur ne porte personne : sauter dedans, c'est être en l'air)
                if state == air || self.is_plant(state) {
                    continue;
                }
                let liquid = self
                    .data
                    .as_ref()
                    .and_then(|d| d.block_name(state))
                    .map(|n| n.contains("water") || n.contains("lava"))
                    .unwrap_or(false);
                if liquid {
                    return Footing::Liquid;
                }
                if below {
                    found = Footing::Solid;
                }
            }
        }
        found
    }

    /// Bloc dans lequel on ne peut pas se tenir (ni air, ni liquide, ni plante, ni neige fine).
    pub(super) fn blocks_movement(&self, state: u32) -> bool {
        if state == self.world.air {
            return false;
        }
        match self.data.as_ref().and_then(|d| d.block_name(state)) {
            Some(n) if !n.starts_with("minecraft:") => crate::block::custom::find(n)
                .map(|b| b.solid)
                .unwrap_or(true),
            Some(n) => {
                !(n.contains("water")
                    || n.contains("lava")
                    || n == "minecraft:fire"
                    || n == "minecraft:soul_fire"
                    || (n.contains("grass") && !n.contains("grass_block"))
                    || n.contains("snow_layer")
                    || n.contains("dandelion")
                    || n.contains("poppy")
                    || n.contains("sapling"))
            }
            None => true,
        }
    }

    /// Un joueur ou une créature occupe-t-il ce bloc ? (les pieds à moins de 0,6 bloc du haut
    /// ne comptent pas : c'est le joueur qui saute pour poser sous lui)
    /// `placer` : le joueur qui pose. S'il monte (saut, « pilier » : il pose sous ses pieds en
    /// sautant), ses pieds sont comptés deux ticks plus haut : son jeu, en avance sur la
    /// position reçue, l'a déjà vu au-dessus du bloc.
    pub(super) fn body_in(&self, (x, y, z): (i32, i32, i32), placer: Option<&SocketAddr>) -> bool {
        let hits = |feet: (f32, f32, f32), width: f32, height: f32| {
            let half = width / 2.0 - 0.05;
            (feet.0 - (x as f32 + 0.5)).abs() < 0.5 + half
                && (feet.2 - (z as f32 + 0.5)).abs() < 0.5 + half
                && feet.1 < y as f32 + 0.6
                && feet.1 + height > y as f32 + 0.05
        };
        self.clients.iter().any(|(a, c)| {
            c.joined && c.stage == Stage::InGame && c.dead.is_none() && !c.mode.is_spectator() && {
                let rising = if placer == Some(a) && !c.grounded {
                    c.vel.1.max(0.0)
                } else {
                    0.0
                };
                hits(
                    (c.pos.0, c.pos.1 - EYE + rising * 2.0, c.pos.2),
                    0.6,
                    c.body_height(),
                )
            }
        }) || self.mobs_in_block(&hits)
    }
}
