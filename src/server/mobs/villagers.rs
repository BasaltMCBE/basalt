//! Les villageois : travail, récoltes, chemins, lits, portes, naissances.

use super::*;

impl Server {
    /// Une porte en bois (pas en fer) à cet endroit ?
    pub(super) fn wood_door(&self, x: i32, y: i32, z: i32) -> bool {
        let s = self.mob_get(x, y, z);
        self.data
            .as_ref()
            .map(|d| {
                crate::block::placement::is_door(d, s)
                    && !d.block_name(s).map(|n| n.contains("iron")).unwrap_or(true)
            })
            .unwrap_or(false)
    }

    /// Ouvre ou ferme une porte (ses deux moitiés). Vrai si elle a changé.
    pub(super) fn set_door(&mut self, pos: (i32, i32, i32), open: bool) -> bool {
        use crate::data::Prop;
        let mut changed = false;
        for y in [pos.1 - 1, pos.1, pos.1 + 1] {
            let s = self.world.get(pos.0, y, pos.2);
            let next = self.data.as_ref().and_then(|d| {
                if !crate::block::placement::is_door(d, s)
                    || d.prop(s, "open_bit") == Some(Prop::Int(open as i32))
                {
                    return None;
                }
                d.with_props(s, &[("open_bit", Prop::Int(open as i32))])
            });
            if let Some(n) = next {
                self.change_block((pos.0, y, pos.2), n);
                changed = true;
            }
        }
        // Le bruit de la porte, pour les joueurs proches
        if changed && !self.refused_extras.contains(&bedrock::ID_LEVEL_EVENT) {
            let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            let packet = bedrock::level_event(bedrock::LEVEL_EVENT_SOUND_DOOR, at, 0);
            let near: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined && (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 16.0 * 16.0
                })
                .map(|(a, _)| *a)
                .collect();
            for a in near {
                self.send(&a, bedrock::ID_LEVEL_EVENT, &packet);
            }
        }
        changed
    }

    /// Villageois : la porte en bois la plus proche (8 blocs, un étage près) et le point où
    /// aller une fois passée, de l'autre côté.
    pub(super) fn door_errand(&self, m: &Mob) -> Option<((f32, f32), (f32, f32))> {
        self.door_near(m.pos, m.pos)
    }

    /// La porte en bois la plus proche de `center`, et le point de l'autre côté pour qui
    /// vient de `from`.
    pub(super) fn door_near(
        &self,
        center: (f32, f32, f32),
        from: (f32, f32, f32),
    ) -> Option<((f32, f32), (f32, f32))> {
        let (px, py, pz) = (
            center.0.floor() as i32,
            center.1.floor() as i32,
            center.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dx in -8..=8 {
            for dz in -8..=8 {
                for dy in -1..=1 {
                    let (x, y, z) = (px + dx, py + dy, pz + dz);
                    // (la moitié basse : le sol est dessous)
                    if self.wood_door(x, y, z) && !self.wood_door(x, y - 1, z) {
                        let d = dx * dx + dz * dz;
                        if best.map(|(_, b)| d < b).unwrap_or(true) {
                            best = Some(((x, y, z), d));
                        }
                    }
                }
            }
        }
        let ((x, y, z), _) = best?;
        let door = (x as f32 + 0.5, z as f32 + 0.5);
        // La porte se traverse dans l'axe où ses deux côtés sont libres ; on vise le côté
        // opposé à celui où se tient le villageois
        let along_x = self.mob_free(x - 1, y, z) && self.mob_free(x + 1, y, z);
        let along_z = self.mob_free(x, y, z - 1) && self.mob_free(x, y, z + 1);
        let beyond = if along_x {
            (door.0 + if from.0 < door.0 { 3.0 } else { -3.0 }, door.1)
        } else if along_z {
            (door.0, door.1 + if from.2 < door.1 { 3.0 } else { -3.0 })
        } else {
            return None;
        };
        Some((door, beyond))
    }

    /// Portes des villageois : celui qui arrive devant une porte fermée l'ouvre ; elle se
    /// referme une seconde après son passage.
    pub(super) fn villager_doors(&mut self) {
        let tick = self.tick;
        let walkers: Vec<((f32, f32, f32), (f32, f32))> = self
            .mobs
            .values()
            .filter(|m| m.species == Species::Villager && m.dead.is_none())
            .map(|m| (m.pos, (m.vel.0, m.vel.2)))
            .collect();
        for (pos, vel) in &walkers {
            let speed = (vel.0 * vel.0 + vel.1 * vel.1).sqrt();
            let ahead = if speed > 0.01 {
                (pos.0 + vel.0 / speed * 0.8, pos.2 + vel.1 / speed * 0.8)
            } else {
                (pos.0, pos.2)
            };
            for (x, z) in [(pos.0, pos.2), ahead] {
                // (debout sur un chemin de terre ou une dalle, ses pieds sont dans la case
                // du dessous : la porte est alors une case plus haut)
                let base = (x.floor() as i32, pos.1.floor() as i32, z.floor() as i32);
                let cell = if self.wood_door(base.0, base.1, base.2) {
                    base
                } else {
                    (base.0, base.1 + 1, base.2)
                };
                if self.wood_door(cell.0, cell.1, cell.2) {
                    self.set_door(cell, true);
                    match self.open_doors.iter_mut().find(|(p, _)| *p == cell) {
                        Some(d) => d.1 = tick + 20,
                        None => self.open_doors.push((cell, tick + 20)),
                    }
                }
            }
        }
        let due: Vec<(i32, i32, i32)> = self
            .open_doors
            .iter()
            .filter(|(_, t)| *t <= tick)
            .map(|(p, _)| *p)
            .collect();
        self.open_doors.retain(|(_, t)| *t > tick);
        for p in due {
            self.set_door(p, false);
        }
    }

    /// Retire une créature (chez tous les joueurs qui la voient).
    /// Un villageois dort-il dans ce bloc de lit ?
    pub(in crate::server) fn mob_sleeps_in(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.mobs.values().filter_map(|m| m.asleep).any(|p| {
            (p.0 - centre.0).abs() < 1.2
                && (p.1 - centre.1).abs() < 1.2
                && (p.2 - centre.2).abs() < 1.2
        })
    }

    /// Emploi du temps d'un villageois, comme dans le jeu : la journée il vaque dans le
    /// village, l'après-midi (9000 à 11000) les adultes se retrouvent au centre, la nuit
    /// (12000 à 24000) chacun rentre chez lui et n'en bouge plus. Rend (vitesse, distance
    /// d'arrêt) quand l'heure lui dicte où aller.
    pub(super) fn villager_think(&mut self, m: &mut Mob) -> Option<(f32, f32)> {
        // Ses « hmm » : de temps en temps le jour (toutes les seize secondes en moyenne)
        if self.mob_rng.below(320) == 0
            && self.world_time().rem_euclid(24_000) < 12_500
            && !self.refused_extras.contains(&bedrock::ID_LEVEL_SOUND_EVENT)
        {
            let packet = bedrock::level_sound(
                bedrock::SOUND_AMBIENT,
                m.pos,
                m.species.id(),
                m.baby(),
                m.id,
            );
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.mobs_seen.contains(&m.id))
                .map(|(a, _)| *a)
                .collect();
            for v in viewers {
                self.send(&v, bedrock::ID_LEVEL_SOUND_EVENT, &packet);
            }
        }
        // En plein échange : il ne bouge pas
        if self.clients.values().any(|c| c.inv.trade_mob == Some(m.id)) {
            m.target = None;
            return Some((0.0, f32::MAX));
        }
        let home = m.home?;
        let time = self.world_time().rem_euclid(24_000);
        let attr = m.movement();
        let flat2 = |p: (f32, f32)| (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.2).powi(2);
        // Un raid sur le village : il court s'enfermer chez lui, comme la nuit (sans dormir)
        let raided = self.raid_at(m.pos).is_some();
        if time >= 12_000 || raided {
            m.meet = None;
            // La nuit : chez lui, près de son lit
            if flat2((home.0, home.2)) < 1.5 * 1.5 && (home.1 - m.pos.1).abs() < 2.0 {
                m.target = None;
                m.errand = None;
                m.late = 0;
                // Un lit libre tout près : il s'y couche
                if time >= 12_500 && !raided && self.mob_rng.below(20) == 0 {
                    if let Some((bed, yaw)) = self.free_bed(home, m.id) {
                        m.asleep = Some(bed);
                        m.pos = bed;
                        m.yaw = yaw;
                        m.vel = (0.0, 0.0, 0.0);
                        m.sent = (f32::MAX, 0.0, 0.0);
                        m.refresh = true;
                    }
                }
                return Some((0.0, f32::MAX));
            }
            m.late += 1;
            if m.late > 1200 {
                // Une minute sans y arriver (il marche droit, sans chercher son chemin) : le
                // voilà rentré
                m.pos = home;
                m.vel = (0.0, 0.0, 0.0);
                m.sent = (f32::MAX, 0.0, 0.0);
                m.target = None;
                m.errand = None;
                m.late = 0;
                return Some((0.0, f32::MAX));
            }
            // Jusqu'à son lit, par un vrai chemin (portes, marches, détours)
            self.villager_go(m, (home.0, Some(home.1), home.2));
            return Some((ground_speed(attr * 0.6), PATH_STOP));
        }
        m.late = 0;
        if (9_000..11_000).contains(&time) && !m.baby() && m.variant != 14 {
            // L'après-midi : rendez-vous au centre du village (le milieu des maisons voisines)
            let center = match m.meet {
                Some(c) => c,
                None => {
                    let homes: Vec<(f32, f32)> = self
                        .mobs
                        .values()
                        .filter_map(|v| v.home)
                        .filter(|h| (h.0 - home.0).powi(2) + (h.2 - home.2).powi(2) < 64.0 * 64.0)
                        .map(|h| (h.0, h.2))
                        .chain([(home.0, home.2)])
                        .collect();
                    let n = homes.len() as f32;
                    let c = (
                        homes.iter().map(|h| h.0).sum::<f32>() / n,
                        homes.iter().map(|h| h.1).sum::<f32>() / n,
                    );
                    m.meet = Some(c);
                    c
                }
            };
            if flat2(center) > 5.0 * 5.0 {
                self.villager_go(m, (center.0, None, center.1));
                return Some((ground_speed(attr * 0.6), PATH_STOP));
            }
            return None;
        }
        m.meet = None;
        if (11_000..12_000).contains(&time) || time < 2_000 {
            // (plus de rendez-vous ni de travail : un reste de chemin ne le mène nulle part)
            m.path.clear();
        }
        // Le fermier, aux heures de travail : il va récolter une culture mûre des environs et
        // la replante aussitôt
        if m.variant == 1
            && !m.baby()
            && (2_000..9_000).contains(&time)
            && self.cfg.vanilla.crop_growth
            && m.path.is_empty()
            && self.mob_rng.below(100) == 0
        {
            if let Some(crop) = self.ripe_crop_near(m.pos) {
                let at = (crop.0 as f32 + 0.5, crop.2 as f32 + 0.5);
                if flat2(at) <= 2.5 * 2.5 {
                    self.replant(crop);
                    self.mob_sound(m.id, bedrock::SOUND_AMBIENT, None);
                } else {
                    self.villager_go(m, (at.0, Some(crop.1 as f32), at.1));
                    return if m.path.is_empty() {
                        None
                    } else {
                        Some((ground_speed(attr * 0.6), PATH_STOP))
                    };
                }
            }
        }
        // Le matin et en début d'après-midi : de temps en temps, un tour à son poste de travail
        if let Some(st) = m
            .station
            .filter(|_| (2_000..9_000).contains(&time) && !m.baby())
        {
            let at = (st.0 as f32 + 0.5, st.2 as f32 + 0.5);
            if flat2(at) > 2.0 * 2.0 {
                // (en route tant qu'il lui reste du chemin ; sinon il se décide de temps en temps)
                if !m.path.is_empty() || (m.target.is_none() && self.mob_rng.below(120) == 0) {
                    self.villager_go(m, (at.0, Some(st.1 as f32), at.1));
                }
                if !m.path.is_empty() {
                    return Some((ground_speed(attr * 0.6), PATH_STOP));
                }
            }
        }
        // Un chemin de promenade en cours (sortir de chez lui par la porte, y rentrer)
        if !m.path.is_empty() {
            if m.target.is_none() {
                m.errand = None;
                m.path_ticks = 0;
                m.target = m.path.pop();
            } else {
                m.path_ticks += 1;
                if m.path_ticks > 60 {
                    m.path.clear();
                    m.target = None;
                    m.path_ticks = 0;
                }
            }
            return Some((ground_speed(attr * 0.6), PATH_STOP));
        }
        None
    }

    /// La culture mûre (blé, carottes, pommes de terre, betteraves) la plus proche, à huit
    /// blocs au plus et deux de dénivelé.
    pub(super) fn ripe_crop_near(&self, pos: (f32, f32, f32)) -> Option<(i32, i32, i32)> {
        let d = self.data.as_ref()?;
        let (cx, cy, cz) = (
            pos.0.floor() as i32,
            pos.1.floor() as i32,
            pos.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dx in -8i32..=8 {
            for dz in -8i32..=8 {
                let far = dx * dx + dz * dz;
                if best.map(|b| far >= b.1).unwrap_or(false) {
                    continue;
                }
                for dy in -2i32..=2 {
                    let Some(state) = self.world.get_loaded(cx + dx, cy + dy, cz + dz) else {
                        continue;
                    };
                    if state == self.world.air {
                        continue;
                    }
                    let ripe = d
                        .block_name(state)
                        .map(|n| {
                            matches!(
                                n.trim_start_matches("minecraft:"),
                                "wheat" | "carrots" | "potatoes" | "beetroot"
                            )
                        })
                        .unwrap_or(false)
                        && matches!(d.prop(state, "growth"), Some(crate::data::Prop::Int(7)));
                    if ripe {
                        best = Some(((cx + dx, cy + dy, cz + dz), far));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    /// Récolte d'un fermier : la culture repart du premier stade.
    pub(super) fn replant(&mut self, (x, y, z): (i32, i32, i32)) {
        let Some(d) = self.data.clone() else { return };
        let state = self.world.get(x, y, z);
        if let Some(young) = d.with_props(state, &[("growth", crate::data::Prop::Int(0))]) {
            if self.world.set(x, y, z, young) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(x, y, z, young),
                    None,
                );
            }
        }
    }

    /// Mène un villageois vers une destination par un chemin calculé : il vise le point
    /// suivant du chemin, recalcule s'il reste bloqué trois secondes sur le même, et à défaut
    /// de chemin marche droit devant lui comme avant.
    pub(super) fn villager_go(&mut self, m: &mut Mob, dest: (f32, Option<f32>, f32)) {
        let tick = self.tick;
        if m.target.is_some() {
            m.path_ticks += 1;
            if m.path_ticks > 60 {
                // Bloqué : on oublie ce chemin, un autre sera cherché d'ici une seconde
                m.target = None;
                m.path.clear();
                m.path_ticks = 0;
                m.path_wait = tick + 20;
            }
            return;
        }
        m.errand = None;
        m.path_ticks = 0;
        if let Some(next) = m.path.pop() {
            m.target = Some(next);
            return;
        }
        if tick < m.path_wait {
            return;
        }
        match self.villager_path(m.pos, dest) {
            Some(mut path) => {
                path.reverse();
                m.target = path.pop();
                m.path = path;
                m.path_wait = tick + 20;
            }
            None => {
                // Pas de chemin trouvé : tout droit, et une nouvelle recherche dans cinq secondes
                m.target = Some((dest.0, dest.2));
                m.path_wait = tick + 100;
            }
        }
    }

    /// Chemin à pied (recherche A*) de `from` jusqu'à un bloc de `dest` : pas de côté d'un
    /// bloc, marches d'un bloc à monter, jusqu'à trois à descendre, portes en bois franchies.
    /// Points de passage au centre des cases, du premier au dernier. Destination hors d'atteinte
    /// dans les limites (40 blocs, 1 500 cases explorées) : le chemin vers la case la plus proche
    /// d'elle. None : aucune case plus proche que le départ.
    pub(super) fn villager_path(
        &self,
        from: (f32, f32, f32),
        dest: (f32, Option<f32>, f32),
    ) -> Option<Vec<(f32, f32)>> {
        self.walk_path(from, dest, 2)
    }

    /// Lit libre à moins de trois blocs de `home` : où s'y coucher (au milieu de l'oreiller,
    /// sur le matelas) et dans quel sens. Un lit où dort déjà un autre villageois est pris.
    pub(super) fn free_bed(
        &self,
        home: (f32, f32, f32),
        me: i64,
    ) -> Option<((f32, f32, f32), f32)> {
        let d = self.data.as_ref()?;
        let (hx, hy, hz) = (
            home.0.floor() as i32,
            home.1.floor() as i32,
            home.2.floor() as i32,
        );
        let taken: Vec<(f32, f32, f32)> = self
            .mobs
            .values()
            .filter(|v| v.id != me)
            .filter_map(|v| v.asleep)
            .collect();
        let mut best: Option<(((f32, f32, f32), f32), i32)> = None;
        for dx in -3..=3 {
            for dz in -3..=3 {
                for dy in -1..=1 {
                    let (x, y, z) = (hx + dx, hy + dy, hz + dz);
                    let s = self.world.get(x, y, z);
                    if d.block_name(s) != Some("minecraft:bed")
                        || d.prop(s, "head_piece_bit") != Some(Prop::Int(1))
                    {
                        continue;
                    }
                    // Sens du lit dans la numérotation du jeu (sud, ouest, nord, est) : du pied
                    // vers l'oreiller. Le jeu couche le dormeur sur le dos en le faisant pivoter
                    // par le milieu du corps, la tête à l'opposé de son regard : il regarde
                    // donc vers le pied du lit, posé un peu avant le milieu du lit (réglage
                    // fait sur captures : la tête sur l'oreiller, les pieds au bout).
                    let n = match d.prop(s, "direction") {
                        Some(Prop::Int(n)) => n.rem_euclid(4),
                        _ => 0,
                    };
                    let (hx2, hz2) = [(0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)][n as usize];
                    let at = (
                        x as f32 + 0.5 - hx2 * 0.7,
                        y as f32 + 0.5625,
                        z as f32 + 0.5 - hz2 * 0.7,
                    );
                    if taken.iter().any(|t| {
                        (t.0 - at.0).abs() < 0.6
                            && (t.2 - at.2).abs() < 0.6
                            && (t.1 - at.1).abs() < 1.0
                    }) {
                        continue;
                    }
                    let yaw = ((n * 90 + 180) % 360) as f32;
                    let dist = dx * dx + dz * dz + dy * dy;
                    if best.map(|b| dist < b.1).unwrap_or(true) {
                        best = Some(((at, yaw), dist));
                    }
                }
            }
        }
        best.map(|b| b.0)
    }

    /// Métiers et postes de travail. Un villageois sans métier prend le poste libre le plus
    /// proche de chez lui (16 blocs) et le métier qui va avec ; celui dont le poste a disparu
    /// perd son métier, sauf s'il a déjà échangé. Peu de recherches à la fois : elles coûtent.
    pub(super) fn villager_jobs(&mut self) {
        let Some(d) = self.data.as_ref() else { return };
        let tick = self.tick;
        let mut claimed: HashSet<(i32, i32, i32)> =
            self.mobs.values().filter_map(|m| m.station).collect();
        let ids: Vec<i64> = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::Villager
                    && !m.baby()
                    && m.variant != 14
                    && m.dead.is_none()
                    && m.home.is_some()
            })
            .map(|m| m.id)
            .collect();
        let mut scans = 0;
        let mut changes: Vec<(i64, Option<(i32, i32, i32)>, i32, u64)> = Vec::new();
        for id in ids {
            let Some(m) = self.mobs.get(&id) else {
                continue;
            };
            let Some(home) = m.home else { continue };
            if let Some(st) = m.station {
                if !self.world.is_ready(st.0 >> 4, st.2 >> 4) {
                    continue;
                }
                let still = d
                    .block_name(self.world.get(st.0, st.1, st.2))
                    .and_then(station_job)
                    == Some(m.variant);
                if !still {
                    // Poste cassé : plus de métier, à moins d'avoir déjà une clientèle
                    changes.push((
                        id,
                        None,
                        if m.trade_xp == 0 { 0 } else { m.variant },
                        tick + 100,
                    ));
                }
                continue;
            }
            if m.job_wait > tick || scans >= 2 {
                continue;
            }
            scans += 1;
            let (hx, hy, hz) = (
                home.0.floor() as i32,
                home.1.floor() as i32,
                home.2.floor() as i32,
            );
            let mut best: Option<((i32, i32, i32), i32, i32)> = None;
            for dx in -16..=16 {
                for dz in -16..=16 {
                    let (x, z) = (hx + dx, hz + dz);
                    if !self.world.is_ready(x >> 4, z >> 4) {
                        continue;
                    }
                    for dy in -4..=4 {
                        let y = hy + dy;
                        let Some(job) = d.block_name(self.world.get(x, y, z)).and_then(station_job)
                        else {
                            continue;
                        };
                        // (un villageois qui a déjà un métier ne prend qu'un poste de ce métier)
                        if (m.variant != 0 && job != m.variant) || claimed.contains(&(x, y, z)) {
                            continue;
                        }
                        let dist = dx * dx + dz * dz + dy * dy * 4;
                        if best.map(|b| dist < b.2).unwrap_or(true) {
                            best = Some(((x, y, z), job, dist));
                        }
                    }
                }
            }
            match best {
                Some((at, job, _)) => {
                    claimed.insert(at);
                    changes.push((id, Some(at), job, tick));
                }
                None => changes.push((id, None, m.variant, tick + 600)),
            }
        }
        for (id, station, job, wait) in changes {
            let mut changed = false;
            if let Some(m) = self.mobs.get_mut(&id) {
                changed = m.variant != job;
                m.station = station;
                m.variant = job;
                m.job_wait = wait;
            }
            if changed {
                self.mob_changed(id);
            }
            self.mobs_dirty = true;
        }
    }

    /// Naissances : deux villageois adultes côte à côte, de jour, font un petit s'il reste
    /// un lit libre dans le village. Une naissance au plus par passage (une fois par minute).
    pub(super) fn villager_births(&mut self) {
        if self.world_time().rem_euclid(24_000) >= 12_000 || self.mobs.len() >= MAX_MOBS {
            return;
        }
        let adults: Vec<(i64, (f32, f32, f32), (f32, f32, f32), i32)> = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::Villager
                    && m.age == 0
                    && m.dead.is_none()
                    && m.asleep.is_none()
            })
            .filter_map(|m| m.home.map(|h| (m.id, m.pos, h, m.mark)))
            .collect();
        for (i, a) in adults.iter().enumerate() {
            let Some(b) = adults[i + 1..].iter().find(|b| {
                (a.1 .0 - b.1 .0).powi(2) + (a.1 .2 - b.1 .2).powi(2) < 4.0 * 4.0
                    && (a.1 .1 - b.1 .1).abs() < 2.0
            }) else {
                continue;
            };
            // Lits du village (deux blocs par lit) contre habitants des environs
            let (cx, cz) = ((a.2 .0.floor() as i32) >> 4, (a.2 .2.floor() as i32) >> 4);
            let mut beds = 0;
            for x in cx - 3..=cx + 3 {
                for z in cz - 3..=cz + 3 {
                    beds += self.world.structure_beds(x, z).len();
                }
            }
            let people = self
                .mobs
                .values()
                .filter(|m| m.species == Species::Villager && m.dead.is_none())
                .filter_map(|m| m.home)
                .filter(|h| (h.0 - a.2 .0).powi(2) + (h.2 - a.2 .2).powi(2) < 56.0 * 56.0)
                .count();
            if people >= beds / 2 {
                continue;
            }
            let at = (
                (a.1 .0 + b.1 .0) / 2.0,
                a.1 .1.max(b.1 .1),
                (a.1 .2 + b.1 .2) / 2.0,
            );
            let baby = self.add_mob(Species::Villager, at);
            if let Some(m) = self.mobs.get_mut(&baby) {
                m.variant = 0;
                m.mark = a.3;
                m.age = -GROW_TICKS;
                m.home = Some(a.2);
            }
            for parent in [a.0, b.0] {
                if let Some(m) = self.mobs.get_mut(&parent) {
                    m.age = BREED_COOLDOWN;
                }
                self.send_to_viewers(
                    parent,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(parent, bedrock::EVENT_LOVE_PARTICLES, 0),
                );
            }
            self.mobs_dirty = true;
            return;
        }
    }
}
