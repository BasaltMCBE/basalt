//! Créatures en mémoire et sur disque : chargement près des joueurs, enregistrement par
//! région (voir `mob_store`), import des mondes du jeu.

use super::*;

impl Server {
    /// Rayon (en chunks) autour d'un joueur où les créatures sont en mémoire : de quoi les
    /// voir et les faire vivre ; au-delà de `+ 2`, elles retournent dans leur région.
    pub(super) fn mob_load_radius(&self) -> i32 {
        ((VIEW / 16.0).ceil() as i32).max(self.cfg.tick_distance) + 1
    }

    /// Sort de leur région les créatures des chunks qui s'approchent d'un joueur, et y range
    /// celles dont plus personne n'est proche (comme le jeu, qui les garde avec leur chunk).
    pub(in crate::server) fn stream_mobs(&mut self) {
        self.mob_store.receive();
        self.check_leashes();
        // (dès le signal « apparu » : ce qui entoure un joueur qui arrive est prêt pour lui)
        let centers: Vec<(i32, i32)> = self
            .clients
            .values()
            .filter(|c| c.sees_world())
            .map(|c| mob_store::chunk_of(c.pos.0, c.pos.2))
            .collect();
        let load = self.mob_load_radius();
        let keep = load + 2;
        // 1. Chunks qui s'approchent : leurs créatures reviennent
        for &(pcx, pcz) in &centers {
            for cx in pcx - load..=pcx + load {
                for cz in pcz - load..=pcz + load {
                    if self.mob_chunks.contains(&(cx, cz)) {
                        continue;
                    }
                    let Some(region) = self.mob_store.region(mob_store::region_of((cx, cz))) else {
                        continue;
                    };
                    let records = region.chunks.remove(&(cx, cz)).unwrap_or_default();
                    self.mob_chunks.insert((cx, cz));
                    for r in records {
                        self.spawn_record(r);
                    }
                }
            }
        }
        // 2. Chunks loin de tout joueur : oubliés
        let near = |c: &(i32, i32), r: i32| {
            centers
                .iter()
                .any(|p| (c.0 - p.0).abs() <= r && (c.1 - p.1).abs() <= r)
        };
        self.mob_chunks.retain(|c| near(c, keep));
        // 3. Créatures hors des chunks gardés : rangées dans leur région
        let away: Vec<(i64, (i32, i32))> = self
            .mobs
            .values()
            // (Une monture en selle suit son cavalier : jamais rangée sous lui)
            .filter(|m| {
                m.dead.is_none() && m.rider.is_none() && !matches!(m.leash, Some(Leash::Player(_)))
            })
            .map(|m| (m.id, mob_store::chunk_of(m.pos.0, m.pos.2)))
            .filter(|(_, c)| !self.mob_chunks.contains(c))
            .collect();
        // (une créature vue de plus loin reste en mémoire tant qu'un joueur est à sa portée)
        let players: Vec<(f32, f32)> = self
            .clients
            .values()
            .filter(|c| c.sees_world())
            .map(|c| (c.pos.0, c.pos.2))
            .collect();
        let away: Vec<(i64, (i32, i32))> = away
            .into_iter()
            .filter(|(id, _)| {
                let Some(m) = self.mobs.get(id) else {
                    return true;
                };
                let view = m.view_distance();
                view <= VIEW
                    || !players
                        .iter()
                        .any(|p| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.2).powi(2) <= view * view)
            })
            .collect();
        for (id, chunk) in away {
            // (de passage : elle n'est pas rangée, elle disparaît)
            if self.mobs.get(&id).map(|m| m.transient).unwrap_or(false) {
                self.remove_mob(id);
                continue;
            }
            let Some(record) = self.mobs.get(&id).map(|m| m.record()) else {
                continue;
            };
            // Région pas encore lue : la créature attend en mémoire
            let Some(region) = self.mob_store.region(mob_store::region_of(chunk)) else {
                continue;
            };
            region.chunks.entry(chunk).or_default().push(record);
            region.dirty = true;
            self.remove_mob(id);
        }
    }

    /// Fait revenir une créature enregistrée.
    pub(super) fn spawn_record(&mut self, r: MobRecord) {
        let knot = r.knot.map(|pos| (self.knot_at(pos), pos));
        let id = self.add_mob(r.species, r.pos);
        if let (Some((k, pos)), Some(m)) = (knot, self.mobs.get_mut(&id)) {
            m.leash = Some(Leash::Knot(k, pos));
        }
        if let Some(m) = self.mobs.get_mut(&id) {
            m.yaw = r.yaw;
            m.sent_yaw = r.yaw;
            m.health = r.health;
            m.age = r.age;
            m.color = r.color;
            m.variant = r.variant;
            m.sheared = r.sheared;
            m.max_health = r.max_health;
            // Créature d'un plugin : elle retrouve sa fiche (sans le plugin, c'est une créature
            // ordinaire de son espèce, à la vie de celle-ci)
            m.natural = r.natural;
            match crate::entity::custom::find(&r.custom) {
                Some((rank, def)) => m.take_custom(rank, &def, false),
                None => {
                    m.max_health = m.max_health.min(m.species.health().max(30.0));
                    m.health = m.health.min(m.max_health);
                }
            }
            m.mark = r.mark;
            m.tamed = r.tamed;
            m.saddled = r.saddled;
            m.temper = r.temper;
            m.chested = r.chested;
            m.horns = r.horns;
            m.owner = r.owner;
            m.leader = r.leader;
            m.fixed = r.fixed;
            m.hidden = r.hidden;
            m.view = r.view;
            m.interact = r.interact;
            m.sitting = r.sitting;
            if r.home.is_some() {
                m.home = r.home;
            }
            m.station = r.station;
            m.nectar = r.nectar;
            m.trade_xp = r.trade_xp;
            m.trade_uses = r.trade_uses;
            m.trade_restock = r.trade_restock;
            // (une monture : selle, armure et coffre ; une autre créature garde aussi ce qui lui
            // a été confié, l'objet d'un allay ou le harnais d'un happy ghast : la liste taillée
            // pour une monture, vide pour elles, perdait ces objets à chaque rechargement)
            let kept = r
                .items
                .iter()
                .map(|(slot, _, _)| *slot as usize + 1)
                .max()
                .unwrap_or(0)
                .min(MAX_MOB_SLOTS);
            m.items = vec![None; m.inventory_size().max(kept)];
            for (slot, name, count) in r.items {
                if let Some(cell) = m.items.get_mut(slot as usize) {
                    *cell = Some((name, count));
                }
            }
            m.item_kinds = vec![None; m.items.len()];
            for (slot, item, meta, damage, ench, name, lore) in r.kinds {
                if let Some(cell) = m.item_kinds.get_mut(slot as usize) {
                    *cell = Some((
                        item,
                        meta,
                        damage,
                        ench,
                        crate::item::label::intern(&name, &lore),
                    ));
                }
            }
            // Selle d'avant l'inventaire : elle y prend sa place
            if m.saddled
                && m.species.steerable()
                && m.items.first().map(|i| i.is_none()).unwrap_or(false)
            {
                m.items[0] = Some(("saddle".into(), 1));
            }
            // Monture enregistrée avant que ses qualités existent : celles tirées à l'apparition restent
            if r.move_speed > 0.0 {
                m.move_speed = r.move_speed;
                m.jump = r.jump;
                m.strength = r.strength;
            }
        }
    }

    /// Enregistre les régions changées : les créatures rangées et celles en mémoire. À l'arrêt
    /// (`last`), tout est écrit, quitte à lire d'abord les régions manquantes.
    pub(in crate::server) fn save_mobs(&mut self, last: bool) {
        let mut live: HashMap<(i32, i32), Vec<MobRecord>> = HashMap::new();
        for m in self
            .mobs
            .values()
            .filter(|m| m.dead.is_none() && !m.transient)
        {
            live.entry(mob_store::region_of(mob_store::chunk_of(m.pos.0, m.pos.2)))
                .or_default()
                .push(m.record());
        }
        if last {
            // Les écritures en attente d'abord : les fichiers relus sont à jour
            crate::background::DISK.flush(Duration::from_secs(60));
            for r in live.keys() {
                self.mob_store.load_now(*r);
            }
        }
        let mut waiting = false;
        let touched: Vec<(i32, i32)> = self
            .mob_store
            .regions
            .iter()
            .filter(|(r, region)| {
                region.dirty || (self.mobs_dirty || last) && live.contains_key(*r)
            })
            .map(|(r, _)| *r)
            .collect();
        for r in live.keys() {
            if !self.mob_store.regions.contains_key(r) && (self.mobs_dirty || last) {
                waiting = true; // région encore en lecture : ce sera pour le prochain enregistrement
            }
        }
        for r in touched {
            let Some(region) = self.mob_store.regions.get_mut(&r) else {
                continue;
            };
            let text = region.encode(live.get(&r).map(|v| v.as_slice()).unwrap_or(&[]));
            region.dirty = false;
            self.mob_store.write(r, text);
        }
        // La copie au format du jeu, dans la base du monde
        self.export_actors(&live);
        self.mobs_dirty = waiting;
        if last {
            info!(
                "Animaux enregistrés : {} autour des joueurs",
                live.values().map(|v| v.len()).sum::<usize>()
            );
            return;
        }
        // Régions qui ne servent plus (déjà écrites) : libérées
        let used: HashSet<(i32, i32)> = self
            .mob_chunks
            .iter()
            .map(|c| mob_store::region_of(*c))
            .chain(live.keys().copied())
            .collect();
        self.mob_store
            .regions
            .retain(|r, region| region.dirty || used.contains(r));
    }

    /// Monde venu du jeu, ouvert pour la première fois : ses créatures sont reprises (espèce,
    /// position, bébé, apprivoisée, variante des chevaux et des lamas, couleur des moutons).
    /// Celles que Basalt ne connaît pas restent dans la base telles quelles. Les créatures
    /// reprises sont notées (`entities/reprises.bin`) : quand Basalt réécrit les entités d'un
    /// chunk dans la base du jeu, il les remplace par ce qu'elles sont devenues.
    pub(in crate::server) fn import_actors(&mut self) {
        let Some(store) = self.world.db_store().cloned().filter(|s| !s.native) else {
            return;
        };
        let dir = std::path::PathBuf::from(&self.cfg.world_dir).join("entities");
        let mark = dir.join("importe.txt");
        let ids_file = dir.join("reprises.bin");
        if mark.exists() {
            // (import fait par une version de Basalt qui ne réécrivait pas les créatures dans la
            // base du jeu : sans la liste, elles y resteraient en double, la base n'est pas touchée)
            if let Ok(bytes) = std::fs::read(&ids_file) {
                store.set_replaced(
                    bytes
                        .chunks_exact(8)
                        .map(|c| c.try_into().unwrap_or([0; 8]))
                        .collect(),
                );
            }
            return;
        }
        match store.modernize_actors() {
            Ok(0) => {}
            Ok(n) => info!("Entités d'un ancien format du jeu rangées comme aujourd'hui dans la base : {}", n),
            Err(e) => warn!("Entités d'un ancien format du jeu non rangées ({}) : celles-là ne seront pas reprises", e),
        }
        let (mut taken, mut unknown) = (0usize, std::collections::BTreeMap::<String, usize>::new());
        let mut ids: Vec<u8> = Vec::new();
        for (key, actor) in store.actors_with_keys() {
            // (une entité sans identifiant à elle ne pourrait pas être remplacée : elle reste au jeu)
            let Some(key) = key else { continue };
            let Some(kind) = actor.str_of("identifier") else {
                continue;
            };
            let pos = match actor.get("Pos") {
                Some(crate::nbt::Tag::List(_, p)) => match (p.first(), p.get(1), p.get(2)) {
                    (
                        Some(crate::nbt::Tag::Float(x)),
                        Some(crate::nbt::Tag::Float(y)),
                        Some(crate::nbt::Tag::Float(z)),
                    ) => (*x, *y, *z),
                    _ => continue,
                },
                _ => continue,
            };
            // (objets au sol, flèches, cadres… restent au jeu)
            let Some(species) = Species::from_id(kind) else {
                *unknown
                    .entry(kind.trim_start_matches("minecraft:").to_string())
                    .or_default() += 1;
                continue;
            };
            if taken >= 4000 || !pos.0.is_finite() || !pos.2.is_finite() {
                continue;
            }
            let flag =
                |key: &str| matches!(actor.get(key), Some(crate::nbt::Tag::Byte(b)) if *b != 0);
            let id = self.next_id;
            if self
                .summon_mob(kind, pos, flag("IsBaby"), flag("IsTamed"))
                .is_err()
            {
                continue;
            }
            if let Some(m) = self.mobs.get_mut(&id) {
                if let (true, Some(crate::nbt::Tag::Int(v))) = (
                    matches!(species, Species::Horse | Species::Llama),
                    actor.get("Variant"),
                ) {
                    m.variant = *v;
                }
                if let (Species::Sheep, Some(crate::nbt::Tag::Byte(c))) =
                    (species, actor.get("Color"))
                {
                    m.color = (*c as u8).min(15);
                }
                if let Some(crate::nbt::Tag::List(_, r)) = actor.get("Rotation") {
                    if let Some(crate::nbt::Tag::Float(yaw)) = r.first() {
                        m.yaw = yaw.rem_euclid(360.0);
                    }
                }
                taken += 1;
                ids.extend_from_slice(&key);
            }
        }
        self.mobs_dirty = true;
        let _ = std::fs::create_dir_all(&dir);
        match std::fs::write(&ids_file, &ids) {
            Ok(()) => store.set_replaced(ids.chunks_exact(8).map(|c| c.try_into().unwrap_or([0; 8])).collect()),
            Err(e) => warn!("Liste des créatures reprises non écrite ({}) : elles ne seront pas réécrites dans la base du jeu", e),
        }
        let _ = std::fs::write(
            &mark,
            "Les créatures du monde d'origine ont été reprises une fois.\n",
        );
        if taken + unknown.len() > 0 {
            let missed: Vec<String> = unknown
                .iter()
                .map(|(k, n)| format!("{} × {}", n, k))
                .collect();
            info!("Créatures du monde d'origine reprises : {} (laissées telles quelles dans la base : {})", taken, if missed.is_empty() { "aucune".to_string() } else { missed.join(", ") });
        }
    }

    /// Prépare l'enregistrement des créatures du monde ouvert ; convertit l'ancien fichier
    /// unique (`mobs.json`) en régions.
    pub(in crate::server) fn load_mobs(&mut self) {
        let dir = std::path::PathBuf::from(&self.cfg.world_dir);
        self.mob_store = mob_store::MobStore::new(dir.join("entities"));
        self.mob_chunks.clear();
        let old = dir.join("mobs.json");
        let Ok(text) = std::fs::read_to_string(&old) else {
            return;
        };
        let Some(all) = mob_store::Region::parse(&text) else {
            warn!("{} illisible : animaux non repris", old.display());
            return;
        };
        let mut regions: HashMap<(i32, i32), mob_store::Region> = HashMap::new();
        for (chunk, mobs) in all.chunks {
            regions
                .entry(mob_store::region_of(chunk))
                .or_default()
                .chunks
                .insert(chunk, mobs);
        }
        for chunk in all.populated {
            regions
                .entry(mob_store::region_of(chunk))
                .or_default()
                .populated
                .insert(chunk);
        }
        let count: usize = regions.values().map(|r| r.stored()).sum();
        for (r, region) in &regions {
            if let Err(e) = self.mob_store.write_now(*r, &region.encode(&[])) {
                warn!(
                    "Conversion des animaux impossible ({}) : l'ancien fichier est gardé",
                    e
                );
                return;
            }
        }
        let _ = std::fs::rename(&old, dir.join("mobs.json.ancien"));
        info!("Animaux convertis au rangement par région : {}", count);
    }
}
