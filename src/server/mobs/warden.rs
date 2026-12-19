//! Le warden : vibrations, colère, poursuite.

use super::*;

impl Server {
    /// Le warden, comme dans le jeu (fiche « warden » de Mojang) :
    ///
    /// - aveugle, il entend : les pas de ce qui bouge à 16 blocs (pas qui avance accroupi),
    ///   les blocs cassés et posés, les projectiles qui retombent ; chaque bruit fâche contre
    ///   son auteur (35 points, 10 pour un projectile) et l'attire vers l'endroit ;
    /// - il flaire toutes les 5 à 10 secondes ce qui vit à 24 blocs (35 points au plus proche) ;
    /// - frappé, 100 points contre l'agresseur ; la colère retombe d'un point par seconde ;
    /// - à 80, il rugit et poursuit le plus haï, joueur ou créature, sans le lâcher ;
    /// - son cœur bat toutes les 2 secondes, jusqu'à 0,5 seconde quand il est furieux.
    pub(super) fn warden_think(&mut self, m: &mut Mob) -> Option<(f32, f32)> {
        m.bite_in = m.bite_in.saturating_sub(1);
        m.barter = m.barter.saturating_sub(1);
        let attr = m.movement();
        let target = self.warden_target(m);
        let Some((who, p)) = target else {
            m.attack = None;
            m.focus = None;
            // Un bruit à aller voir
            if let Some(spot) = m.investigate {
                if (spot.0 - m.pos.0).powi(2) + (spot.2 - m.pos.2).powi(2) < 2.0 * 2.0 {
                    m.investigate = None;
                    return None;
                }
                m.target = Some((spot.0, spot.2));
                return Some((ground_speed(attr * 0.7), 1.0));
            }
            return None;
        };
        m.attack = Some(who);
        m.investigate = None;
        // Une nouvelle cible : il rugit d'abord
        if m.focus != Some(who) {
            m.focus = Some(who);
            m.best_far = f32::MAX;
            m.stuck = 0;
            m.act = WardenAct::Roaring;
            m.act_ticks = 0;
            m.refresh = true;
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("roar", m.pos, "minecraft:warden", false, m.id),
            );
            return Some((0.0, f32::MAX));
        }
        m.target = Some((p.0, p.2));
        let far2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
        // Le chemin à pied jusqu'à sa cible (il fait trois blocs de haut), refait chaque
        // seconde ; pas de chemin : il ne peut pas l'atteindre
        let mut unreachable = false;
        // (tout droit seulement si son corps entier passe : 0,9 de large, 2,9 de haut — un
        // tronc ou des feuilles à hauteur de tête le forcent à contourner)
        let direct = far2 < 2.0 * 2.0
            || ((p.1 - m.pos.1).abs() < 1.2 && self.body_clear(m.pos, p, 0.9, 2.9));
        if direct {
            m.path.clear();
        } else {
            if self.tick >= m.path_wait {
                m.path = match self.walk_path(m.pos, (p.0, Some(p.1), p.2), 3) {
                    Some(mut path) => {
                        path.reverse();
                        path
                    }
                    None => Vec::new(),
                };
                m.path_wait = self.tick + 20;
            }
            while let Some(&(wx, wz)) = m.path.last() {
                if (wx - m.pos.0).powi(2) + (wz - m.pos.2).powi(2) < 0.35 * 0.35 {
                    m.path.pop();
                } else {
                    break;
                }
            }
            match m.path.last() {
                Some(&next) => m.target = Some(next),
                None => unreachable = true,
            }
        }
        // Au contact : 30 points (« melee_box_attack »)
        if far2 < 2.4 * 2.4 && (p.1 - m.pos.1).abs() < 3.0 && m.bite_in == 0 {
            m.bite_in = 18;
            self.send_to_viewers(
                m.id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
            );
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("attack", m.pos, "minecraft:warden", false, m.id),
            );
            match who {
                Prey::Player(a) => {
                    self.hurt_kind = "death.sonic";
                    self.hurt(&a, 30.0, Cause::Mob("un warden"));
                    self.hurt_kind = "";
                }
                Prey::Mob(t) => {
                    self.hit_mob(t, m.pos, 30.0, Attacker::Mob(m.id));
                }
            }
        }
        // Se rapproche-t-il encore ? (d'un bloc au moins en trois secondes)
        if far2.sqrt() < m.best_far.sqrt() - 1.0 {
            m.best_far = far2;
            m.stuck = 0;
        } else {
            m.stuck += 1;
        }
        // Coincé (mur, fossé, cible perchée hors d'atteinte), à moins de 15 blocs (20 en
        // hauteur) : l'onde sonique, qui traverse les murs ; deux secondes de recharge après.
        // Tant qu'il gagne du terrain, il marche sur sa cible pour la frapper.
        let perched = (p.1 - m.pos.1).abs() > 3.0;
        if m.barter == 0
            && (m.stuck >= 60 || perched || unreachable)
            && far2 > 3.0 * 3.0
            && far2 < 15.0 * 15.0
            && (p.1 - m.pos.1).abs() < 20.0
        {
            m.stuck = 0;
            m.best_far = far2;
            m.act = WardenAct::SonicBoom;
            m.act_ticks = 0;
            m.refresh = true;
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("sonic_charge", m.pos, "", false, -1),
            );
            return Some((0.0, f32::MAX));
        }
        Some((
            ground_speed(attr * 1.2),
            if m.path.is_empty() { 1.6 } else { 0.15 },
        ))
    }

    /// Le suspect le plus haï du warden, s'il l'est assez (80) et qu'il est encore là (à 64
    /// blocs, vivant, attaquable) : qui, et où.
    pub(super) fn warden_target(&self, m: &mut Mob) -> Option<(Prey, (f32, f32, f32))> {
        let mut best: Option<(Prey, (f32, f32, f32), u32)> = None;
        let mut gone = Vec::new();
        for (who, anger) in &m.suspects {
            let at = match who {
                Prey::Player(a) => self
                    .clients
                    .get(a)
                    .filter(|c| c.joined && c.dead.is_none() && c.mode.takes_damage())
                    .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2)),
                Prey::Mob(t) => self.mobs.get(t).filter(|t| t.dead.is_none()).map(|t| t.pos),
            }
            .filter(|p| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2) < 64.0 * 64.0);
            match at {
                None => gone.push(*who),
                // (à 80 et plus : un joueur passe avant une créature, puis le plus haï)
                Some(p)
                    if *anger >= 80
                        && best
                            .map(|b| {
                                (matches!(who, Prey::Player(_)), *anger)
                                    > (matches!(b.0, Prey::Player(_)), b.2)
                            })
                            .unwrap_or(true) =>
                {
                    best = Some((*who, p, *anger))
                }
                _ => {}
            }
        }
        m.suspects.retain(|(w, _)| !gone.contains(w));
        best.map(|(w, p, _)| (w, p))
    }

    /// Chaque tick : les bruits du monde parviennent aux wardens à 16 blocs.
    pub(in crate::server) fn vibrations_tick(&mut self) {
        let wardens: Vec<(i64, (f32, f32, f32))> = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::Warden
                    && m.dead.is_none()
                    && !matches!(m.act, WardenAct::Emerging | WardenAct::Digging)
            })
            .map(|m| (m.id, m.pos))
            .collect();
        let mut heard = std::mem::take(&mut self.vibrations);
        if wardens.is_empty() {
            return;
        }
        // Une fois par seconde : les pas de ce qui bouge (joueur qui ne se tient pas accroupi,
        // créature qui marche)
        if self.tick.is_multiple_of(20) {
            let tick = self.tick;
            for (_, at) in &wardens {
                let near = |p: (f32, f32, f32)| {
                    (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2) + (p.2 - at.2).powi(2) < 16.0 * 16.0
                };
                for (a, c) in &self.clients {
                    let feet = (c.pos.0, c.pos.1 - EYE, c.pos.2);
                    // (marcher sur la laine ou un tapis ne fait pas de bruit)
                    let under = self
                        .block_name_of(self.mob_get(
                            feet.0.floor() as i32,
                            (feet.1 - 0.05).floor() as i32,
                            feet.2.floor() as i32,
                        ))
                        .unwrap_or_default();
                    let muffled = under.contains("wool")
                        || under.contains("carpet")
                        || self
                            .block_name_of(self.mob_get(
                                feet.0.floor() as i32,
                                feet.1.floor() as i32,
                                feet.2.floor() as i32,
                            ))
                            .map(|n| n.contains("carpet"))
                            .unwrap_or(false);
                    if c.joined
                        && c.dead.is_none()
                        && c.mode.takes_damage()
                        && !c.sneaking
                        && !muffled
                        && tick.saturating_sub(c.moved_tick) < 20
                        && near(feet)
                    {
                        heard.push((feet, Some(Prey::Player(*a)), 35));
                    }
                }
                for t in self.mobs.values() {
                    if t.species != Species::Warden
                        && t.dead.is_none()
                        && (t.vel.0.abs() + t.vel.2.abs() > 0.02 || t.vel.1.abs() > 0.1)
                        && near(t.pos)
                    {
                        heard.push((t.pos, Some(Prey::Mob(t.id)), 35));
                    }
                }
            }
        }
        // Le bruit voyage (un bloc par tick) ; la laine l'arrête en chemin
        for (id, at) in &wardens {
            for (pos, who, annoy) in &heard {
                let d2 = (pos.0 - at.0).powi(2) + (pos.1 - at.1).powi(2) + (pos.2 - at.2).powi(2);
                if d2 > 16.0 * 16.0 || self.wool_between(*pos, (at.0, at.1 + 2.0, at.2)) {
                    continue;
                }
                self.heard_later.push((
                    self.tick + d2.sqrt().ceil() as u64,
                    *id,
                    *pos,
                    *who,
                    *annoy,
                ));
            }
        }
        let now = self.tick;
        let (arrived, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.heard_later)
            .into_iter()
            .partition(|h| h.0 <= now);
        self.heard_later = waiting;
        for (_, id, pos, who, annoy) in arrived {
            {
                let (pos, who, annoy) = (&pos, &who, &annoy);
                let Some(w) = self.mobs.get_mut(&id) else {
                    continue;
                };
                if matches!(w.act, WardenAct::Emerging | WardenAct::Digging) {
                    continue;
                }
                let before = w.suspects.iter().map(|s| s.1).max().unwrap_or(0);
                if let Some(who) = who {
                    warden_anger(w, *who, *annoy);
                }
                if w.attack.is_none() {
                    w.investigate = Some(*pos);
                }
                let after = w.suspects.iter().map(|s| s.1).max().unwrap_or(0);
                // (le bruit qu'il fait en entendant : « listening », fâché à partir de 40)
                if after > before || who.is_none() {
                    let sound = if after >= 40 {
                        "listening_angry"
                    } else {
                        "listening"
                    };
                    let wp = w.pos;
                    self.send_near(
                        wp,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound(sound, wp, "minecraft:warden", false, id),
                    );
                }
            }
        }
        heard.clear();
    }

    /// La laine se trouve-t-elle sur la ligne droite entre ces deux points ? (elle étouffe les
    /// bruits, comme dans le jeu)
    pub(super) fn wool_between(&self, a: (f32, f32, f32), b: (f32, f32, f32)) -> bool {
        let d = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2) + (b.2 - a.2).powi(2)).sqrt();
        let steps = (d * 2.0).ceil() as i32;
        let mut last = (i32::MIN, 0, 0);
        for i in 1..steps {
            let t = i as f32 / steps as f32;
            let c = (
                (a.0 + (b.0 - a.0) * t).floor() as i32,
                (a.1 + (b.1 - a.1) * t).floor() as i32,
                (a.2 + (b.2 - a.2) * t).floor() as i32,
            );
            if c == last {
                continue;
            }
            last = c;
            let s = self.mob_get(c.0, c.1, c.2);
            if s != self.world.air
                && self
                    .block_name_of(s)
                    .map(|n| n.ends_with("_wool") || n == "minecraft:wool")
                    .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }

    /// Ce que fait le warden chaque tick, en plus de penser : battements de cœur, colère qui
    /// retombe, flair, obscurité, onde sonique, s'enfouir au bout d'une minute d'ennui.
    pub(super) fn warden_habits(&mut self, id: i64) {
        let Some(m) = self.mobs.get(&id).cloned() else {
            return;
        };
        let tick = self.tick;
        let prey = match m.attack {
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| c.joined && c.dead.is_none() && c.mode.takes_damage())
                .map(|c| (Prey::Player(a), c.id, (c.pos.0, c.pos.1 - EYE, c.pos.2))),
            Some(Prey::Mob(t)) => self
                .mobs
                .get(&t)
                .filter(|t| t.dead.is_none())
                .map(|t| (Prey::Mob(t.id), t.id, t.pos)),
            None => None,
        };
        let anger = m.suspects.iter().map(|s| s.1).max().unwrap_or(0);
        // Le cœur : toutes les 2 secondes, plus vite avec la colère (0,5 seconde à 80)
        if tick >= m.beat_at && m.act != WardenAct::Emerging {
            let every = 2.0 - (anger as f32 / 80.0 * 1.5).clamp(0.0, 1.5);
            if let Some(w) = self.mobs.get_mut(&id) {
                w.beat_at = tick + (every * 20.0) as u64;
            }
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("heartbeat", m.pos, "minecraft:warden", false, id),
            );
        }
        if (tick + id.unsigned_abs()).is_multiple_of(20) {
            // La colère retombe d'un point par seconde
            if let Some(w) = self.mobs.get_mut(&id) {
                for s in w.suspects.iter_mut() {
                    s.1 = s.1.saturating_sub(1);
                }
                w.suspects.retain(|s| s.1 > 0);
            }
        }
        // Ses grognements, selon sa colère : calme, agité (40), furieux (80)
        if m.act == WardenAct::None && self.mob_rng.below(160) == 0 {
            let sound = match anger {
                0..=39 => "ambient",
                40..=79 => "agitated",
                _ => "angry",
            };
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, m.pos, "minecraft:warden", false, id),
            );
        }
        if (tick + id.unsigned_abs()).is_multiple_of(120) {
            let near: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined
                        && c.dead.is_none()
                        && c.mode.takes_damage()
                        && (c.pos.0 - m.pos.0).powi(2)
                            + (c.pos.1 - m.pos.1).powi(2)
                            + (c.pos.2 - m.pos.2).powi(2)
                            < 20.0 * 20.0
                })
                .map(|(a, _)| *a)
                .collect();
            for a in near {
                self.give_effect(&a, 30, 0, 260, false);
            }
        }
        let sniff_cooldown = 100 + self.mob_rng.below(100) as u64;
        let mut end = false;
        if let Some(w) = self.mobs.get_mut(&id) {
            if let Some((_, _, p)) = prey {
                if w.act != WardenAct::None {
                    w.yaw = (-(p.0 - w.pos.0))
                        .atan2(p.2 - w.pos.2)
                        .to_degrees()
                        .rem_euclid(360.0);
                }
            }
            if w.act == WardenAct::None {
                // Sans cible ni soupçon, il s'ennuie ; au bout d'une minute il s'enfouit
                w.dry = if prey.is_some() || !w.suspects.is_empty() || w.investigate.is_some() {
                    0
                } else {
                    w.dry.saturating_add(1)
                };
                if w.dry >= 1200 && w.custom.is_none() {
                    w.act = WardenAct::Digging;
                    w.act_ticks = 0;
                    w.refresh = true;
                } else if prey.is_none() && tick >= w.sniff_at {
                    // Le flair
                    if w.sniff_at == 0 {
                        w.sniff_at = tick + sniff_cooldown;
                    } else {
                        w.act = WardenAct::Sniffing;
                        w.act_ticks = 0;
                        w.refresh = true;
                    }
                }
            } else {
                w.act_ticks += 1;
                end = w.act_ticks >= w.act.ticks();
            }
        }
        let act = self
            .mobs
            .get(&id)
            .map(|w| (w.act, w.act_ticks))
            .unwrap_or((WardenAct::None, 0));
        if act == (WardenAct::SonicBoom, 34) {
            if let Some((who, pid, p)) = prey {
                let (dx, dz) = (p.0 - m.pos.0, p.2 - m.pos.2);
                let flat = (dx * dx + dz * dz).sqrt();
                if flat < 15.0 && (p.1 - m.pos.1).abs() < 20.0 {
                    self.send_near(
                        m.pos,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound("sonic_boom", m.pos, "", false, -1),
                    );
                    // L'onde visible : des anneaux de la poitrine du warden jusqu'à sa cible
                    let from = (m.pos.0, m.pos.1 + 1.6, m.pos.2);
                    let to = (p.0, p.1 + 1.0, p.2);
                    let len = ((to.0 - from.0).powi(2)
                        + (to.1 - from.1).powi(2)
                        + (to.2 - from.2).powi(2))
                    .sqrt();
                    let rings = (len.ceil() as i32).clamp(1, 20);
                    let dim = self.world.generator().kind.dimension() as u8;
                    for i in 1..=rings {
                        let t = i as f32 / rings as f32;
                        let at = (
                            from.0 + (to.0 - from.0) * t,
                            from.1 + (to.1 - from.1) * t,
                            from.2 + (to.2 - from.2) * t,
                        );
                        if !self
                            .refused_extras
                            .contains(&bedrock::ID_SPAWN_PARTICLE_EFFECT)
                        {
                            self.send_near(
                                at,
                                bedrock::ID_SPAWN_PARTICLE_EFFECT,
                                &bedrock::spawn_particle_effect(
                                    dim,
                                    at,
                                    "minecraft:sonic_explosion",
                                ),
                            );
                        }
                    }
                    let d = flat.max(0.01);
                    match who {
                        Prey::Player(a) => {
                            self.hurt(&a, 10.0, Cause::Magic);
                            if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                                self.send(
                                    &a,
                                    bedrock::ID_SET_ACTOR_MOTION,
                                    &bedrock::set_actor_motion(
                                        pid,
                                        (dx / d * 2.5, 0.5, dz / d * 2.5),
                                    ),
                                );
                            }
                        }
                        Prey::Mob(t) => {
                            self.hit_mob(t, m.pos, 10.0, Attacker::Mob(id));
                            if let Some(v) = self.mobs.get_mut(&t) {
                                v.vel = (dx / d * 2.5, 0.5, dz / d * 2.5);
                            }
                        }
                    }
                }
            }
        }
        if end {
            if act.0 == WardenAct::Sniffing {
                // Ce qu'il a flairé : le plus proche à 24 blocs (pas un autre warden)
                let near2 = |p: (f32, f32, f32)| {
                    (p.0 - m.pos.0).powi(2) + (p.1 - m.pos.1).powi(2) + (p.2 - m.pos.2).powi(2)
                };
                let player = self
                    .clients
                    .iter()
                    .filter(|(_, c)| c.joined && c.dead.is_none() && c.mode.takes_damage())
                    .map(|(a, c)| {
                        (
                            Prey::Player(*a),
                            near2((c.pos.0, c.pos.1 - EYE, c.pos.2)),
                            (c.pos.0, c.pos.1 - EYE, c.pos.2),
                        )
                    });
                let mobs = self
                    .mobs
                    .values()
                    .filter(|t| {
                        t.dead.is_none() && t.species != Species::Warden && !t.species.ambient()
                    })
                    .map(|t| (Prey::Mob(t.id), near2(t.pos), t.pos));
                let smelled = player
                    .chain(mobs)
                    .filter(|s| s.1 < 24.0 * 24.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let (Some((who, _, at)), Some(w)) = (smelled, self.mobs.get_mut(&id)) {
                    warden_anger(w, who, 35);
                    w.investigate = Some(at);
                }
                if let Some(w) = self.mobs.get_mut(&id) {
                    w.sniff_at = tick + sniff_cooldown;
                }
            }
            if let Some(w) = self.mobs.get_mut(&id) {
                if w.act == WardenAct::SonicBoom {
                    w.barter = 40;
                }
                w.act = WardenAct::None;
                w.act_ticks = 0;
            }
            self.mob_changed(id);
        } else if self.mobs.get(&id).map(|w| w.refresh).unwrap_or(false) {
            if let Some(w) = self.mobs.get_mut(&id) {
                w.refresh = false;
            }
            self.mob_changed(id);
        }
        if end && act.0 == WardenAct::Digging {
            self.remove_mob(id);
        }
    }
}
