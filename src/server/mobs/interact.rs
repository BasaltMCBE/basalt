//! Ce que les joueurs et les plugins font aux créatures : clic droit, coups, butin, noms,
//! perroquets sur l'épaule, ordres des plugins.

use super::*;

impl Server {
    /// Ce qu'un plugin demande pour une créature : la retirer, la tuer, changer sa vie ou
    /// le nom affiché au-dessus d'elle.
    pub(in crate::server) fn mob_order(
        &mut self,
        id: i64,
        verb: &str,
        value: &str,
    ) -> Result<(), String> {
        if !self.mobs.contains_key(&id) {
            return Err("cette créature n'existe plus".into());
        }
        match verb {
            // IA sur mesure : marcher vers un point, s'en prendre à un joueur, se calmer
            "walk" => {
                let v: Vec<f32> = value
                    .split('\t')
                    .filter_map(|n| n.parse::<f32>().ok())
                    .filter(|n| n.is_finite())
                    .collect();
                if let (&[x, z, ref rest @ ..], Some(m)) = (&v[..], self.mobs.get_mut(&id)) {
                    m.leader = None;
                    m.attack = None;
                    m.path_dest = None;
                    m.path.clear();
                    m.target = Some((x, z));
                    m.walk_speed = rest.first().map(|s| s.clamp(0.1, 3.0));
                }
            }
            // creature:pathTo : un chemin calculé (marches, détours, portes) jusqu'au point
            "path" => {
                let v: Vec<f32> = value
                    .split('\t')
                    .filter_map(|n| n.parse::<f32>().ok())
                    .filter(|n| n.is_finite())
                    .collect();
                if let (&[x, y, z, ref rest @ ..], Some(m)) = (&v[..], self.mobs.get_mut(&id)) {
                    m.leader = None;
                    m.attack = None;
                    m.walk_speed = Some(rest.first().map(|s| s.clamp(0.1, 3.0)).unwrap_or(1.0));
                    // (le même but, redemandé chaque seconde : le chemin en cours est gardé)
                    let same = m
                        .path_dest
                        .map(|d| {
                            (d.0 - x).powi(2) + (d.1 - y).powi(2) + (d.2 - z).powi(2) < 1.5 * 1.5
                        })
                        .unwrap_or(false);
                    if !same {
                        m.path_dest = Some((x, y, z));
                        m.path.clear();
                        m.target = None;
                        m.path_ticks = 0;
                        m.path_wait = 0;
                    }
                }
            }
            "attack" => {
                let foe = self
                    .clients
                    .iter()
                    .find(|(_, c)| {
                        c.joined
                            && c.name
                                .as_deref()
                                .map(|n| n.eq_ignore_ascii_case(value))
                                .unwrap_or(false)
                    })
                    .map(|(a, _)| *a)
                    .ok_or_else(|| format!("joueur introuvable : {}", value))?;
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.attack = Some(Prey::Player(foe));
                    m.panic = 0;
                }
            }
            "calm" => {
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.walk_speed = None;
                    m.path_dest = None;
                    m.path.clear();
                    m.attack = None;
                    m.angry = None;
                    m.target = None;
                }
            }
            "remove" => self.remove_mob(id),
            "kill" => {
                let at = self.mobs.get(&id).map(|m| m.pos).unwrap_or_default();
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.hurt_tick = 0;
                }
                self.hit_mob(id, at, 1.0e6, Attacker::Mob(id));
            }
            "health" => {
                let health = value
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .ok_or("setHealth attend un nombre positif")?;
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.health = health.min(m.max_health);
                    let (now, max) = (m.health, m.max_health);
                    self.send_to_viewers(
                        id,
                        bedrock::ID_UPDATE_ATTRIBUTES,
                        &bedrock::health_attribute(id, now, max),
                    );
                }
            }
            // Animation du pack de ressources jouée par le jeu de ceux qui la voient :
            // « animation \t état suivant \t arrêt \t contrôleur \t fondu »
            "animate" => {
                let mut parts = value.split('\t');
                let animation = parts.next().unwrap_or("").trim();
                if animation.is_empty() {
                    return Err("playAnimation attend le nom d'une animation".into());
                }
                let next_state = parts.next().unwrap_or("");
                let stop = parts.next().unwrap_or("");
                let controller = parts.next().unwrap_or("");
                let blend = parts
                    .next()
                    .and_then(|v| v.trim().parse::<f32>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .unwrap_or(0.0);
                if self.mobs.contains_key(&id) {
                    let packet = bedrock::animate_entity(
                        &[id],
                        animation,
                        next_state,
                        stop,
                        controller,
                        blend,
                    );
                    self.send_to_viewers(id, bedrock::ID_ANIMATE_ENTITY, &packet);
                }
            }
            // Orientation (degrés, 0 = sud, 90 = ouest, comme les joueurs) : décor, PNJ, coffre
            "yaw" => {
                let Some(yaw) = value.trim().parse::<f32>().ok().filter(|v| v.is_finite()) else {
                    return Err("setYaw attend un angle en degrés".into());
                };
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.yaw = yaw.rem_euclid(360.0);
                    m.sent = (f32::MAX, 0.0, 0.0);
                }
                self.mobs_dirty = true;
            }
            "teleport" => {
                let v: Vec<f32> = value
                    .split('\t')
                    .filter_map(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .collect();
                let (x, y, z, yaw) = match v[..] {
                    [x, y, z] => (x, y, z, None),
                    [x, y, z, yaw] => (x, y, z, Some(yaw.rem_euclid(360.0))),
                    _ => return Err("teleport attend x, y, z (et la direction)".into()),
                };
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.pos = (x, y, z);
                    if let Some(yaw) = yaw {
                        m.yaw = yaw;
                        m.sent_yaw = f32::MAX;
                    }
                    m.vel = (0.0, 0.0, 0.0);
                    m.target = None;
                    m.path.clear();
                    // (renvoyée à ceux qui la voient au prochain tick)
                    m.sent = (f32::MAX, 0.0, 0.0);
                }
                self.mobs_dirty = true;
            }
            // Un joueur en selle (ou personne : le cavalier descend)
            "ride" => {
                let rider = self.mobs.get(&id).and_then(|m| m.rider);
                match self.addr_of(value) {
                    Some(addr) if rider.is_none() => {
                        if self
                            .clients
                            .get(&addr)
                            .map(|c| c.riding.is_some())
                            .unwrap_or(false)
                        {
                            self.dismount(&addr);
                        }
                        // (dirigée par son cavalier, et pas de dressage : elle ne le jette pas)
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.plugin_ridden = true;
                        }
                        self.mount_mob(&addr, id);
                        if let Some(m) = self.mobs.get_mut(&id) {
                            m.plugin_ridden = m.rider.is_some();
                            m.tame_in = 0;
                        }
                        self.mob_changed(id);
                    }
                    Some(_) => return Err("cette créature a déjà un cavalier".into()),
                    None if value.is_empty() => {
                        if let Some(addr) = rider {
                            self.dismount(&addr);
                        }
                    }
                    None => {
                        return Err(format!(
                            "joueur « {} » introuvable",
                            crate::log::clean(value, 32)
                        ))
                    }
                }
            }
            // Posée sur un joueur (ou reposée à terre) : « pseudo », puis au besoin la place
            "perch" => {
                let mut parts = value.split('\t');
                let name = parts.next().unwrap_or("");
                let v: Vec<f32> = parts
                    .filter_map(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(-8.0, 8.0))
                    .collect();
                if name.is_empty() {
                    self.unperch(id);
                    return Ok(());
                }
                let Some(host) = self
                    .addr_of(name)
                    .and_then(|a| self.clients.get(&a))
                    .map(|c| c.id)
                else {
                    return Err(format!(
                        "joueur « {} » introuvable",
                        crate::log::clean(name, 32)
                    ));
                };
                // (par défaut : juste au-dessus de la tête)
                let seat = match v[..] {
                    [x, y, z] => (x, y, z),
                    _ => (0.0, 0.3, 0.0),
                };
                if let Some(addr) = self.mobs.get(&id).and_then(|m| m.rider) {
                    self.dismount(&addr);
                }
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.perched = Some((name.to_string(), seat));
                    m.leader = None;
                    m.attack = None;
                    m.target = None;
                }
                self.send_perch(id, host, seat);
            }
            "persist" => {
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.transient = value == "0";
                }
            }
            // Immobile (« 1 ») ou rendue à sa vie (« 0 »)
            "static" => {
                let fixed = value == "1";
                if let Some(m) = self.mobs.get_mut(&id) {
                    if m.fixed == fixed {
                        return Ok(());
                    }
                    m.fixed = fixed;
                    m.vel = (0.0, 0.0, 0.0);
                    m.knock = 0;
                    m.target = None;
                    m.attack = None;
                    m.path.clear();
                    m.on_ground = !fixed && m.on_ground;
                }
                self.mob_changed(id);
                self.mobs_dirty = true;
            }
            // Boîte de coups et de collision (« largeur,hauteur » en blocs ; vide : celle de la
            // fiche ou de l'espèce), envoyée tout de suite à ceux qui la voient
            "box" => {
                let mut it = value.split(',').map(|v| v.trim().parse::<f32>());
                let b = match (it.next(), it.next()) {
                    (Some(Ok(w)), Some(Ok(h))) if w.is_finite() && h.is_finite() => {
                        Some((w.clamp(0.05, 16.0), h.clamp(0.05, 16.0)))
                    }
                    _ => None,
                };
                if let Some(m) = self.mobs.get_mut(&id) {
                    if m.set_box == b {
                        return Ok(());
                    }
                    m.set_box = b;
                }
                self.mob_changed(id);
                return Ok(());
            }
            // Regard du cavalier d'une créature immobile, en degrés de chaque côté
            "rider-look" => {
                let d = value.parse::<f32>().unwrap_or(0.0);
                let d = if d.is_finite() {
                    d.clamp(0.0, 180.0)
                } else {
                    0.0
                };
                let rider = self.mobs.get_mut(&id).and_then(|m| {
                    m.rider_look = d;
                    m.rider
                });
                // déjà en selle : le verrou change tout de suite
                if let Some(addr) = rider {
                    let seat = self.mob_seat(id).map(|(s, _)| s);
                    self.rider_data(&addr, seat);
                }
                return Ok(());
            }
            // Distance de vue en blocs (« 0 » : l'ordinaire)
            // Cachée à un joueur (pseudo), ou de nouveau montrée
            "hide" | "show" => {
                let qui = value.trim().to_lowercase();
                if qui.is_empty() {
                    return Err("joueur manquant".to_string());
                }
                if let Some(m) = self.mobs.get_mut(&id) {
                    if verb == "hide" {
                        m.hidden_from.insert(qui);
                    } else {
                        m.hidden_from.remove(&qui);
                    }
                }
                self.mobs_dirty = true;
                return Ok(());
            }
            "view" => {
                let d = value.parse::<f32>().unwrap_or(0.0);
                let d = if d.is_finite() {
                    d.clamp(0.0, MAX_VIEW)
                } else {
                    0.0
                };
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.view = d;
                }
                self.mobs_dirty = true;
                return Ok(());
            }
            // Équipement : « case\tobjet » (case : main, casque, plastron, jambières, bottes ;
            // objet vide : rien)
            "equip" => {
                let (slot, item) = value.split_once('\t').unwrap_or((value, ""));
                let k = match slot {
                    "hand" => 0,
                    "head" => 1,
                    "chest" => 2,
                    "legs" => 3,
                    "feet" => 4,
                    "offhand" => 5,
                    _ => {
                        return Err(format!(
                            "case d'équipement inconnue : {}",
                            crate::log::clean(slot, 16)
                        ))
                    }
                };
                let item = item.trim().to_string();
                let item_id = if item.is_empty() {
                    0
                } else {
                    match self.item_id(&item) {
                        Some(i) => i,
                        None => {
                            return Err(format!("objet inconnu : {}", crate::log::clean(&item, 64)))
                        }
                    }
                };
                let Some(m) = self.mobs.get_mut(&id) else {
                    return Ok(());
                };
                let eq = m.equipment.get_or_insert_with(Default::default);
                eq[k] = item;
                let eq: Vec<String> = eq.to_vec();
                let ids: Vec<i16> = eq
                    .iter()
                    .map(|n| {
                        if n.is_empty() {
                            0
                        } else {
                            self.item_id(n).unwrap_or(0)
                        }
                    })
                    .collect();
                let _ = item_id;
                let n = |i: i16| if i == 0 { 0 } else { 1 };
                if k == 0 {
                    self.send_to_viewers(
                        id,
                        bedrock::ID_MOB_EQUIPMENT,
                        &bedrock::mob_equipment(id, (ids[0], n(ids[0]), 0), 0),
                    );
                } else if k == 5 {
                    self.send_to_viewers(
                        id,
                        bedrock::ID_MOB_EQUIPMENT,
                        &bedrock::mob_equipment_in(
                            id,
                            (ids[5], n(ids[5]), 0),
                            0,
                            bedrock::WINDOW_OFFHAND,
                        ),
                    );
                } else {
                    let p = |k: usize| (ids[k], n(ids[k]), 0u16);
                    self.send_to_viewers(
                        id,
                        bedrock::ID_MOB_ARMOR_EQUIPMENT,
                        &bedrock::player_armor(id, [p(1), p(2), p(3), p(4)]),
                    );
                }
                self.mobs_dirty = true;
            }
            // Invisible (« 1 ») ou visible (« 0 »)
            "invisible" => {
                let hidden = value == "1";
                if let Some(m) = self.mobs.get_mut(&id) {
                    if m.hidden == hidden {
                        return Ok(());
                    }
                    m.hidden = hidden;
                }
                self.mob_changed(id);
                self.mobs_dirty = true;
            }
            // Effet d'un coup reçu (elle rougit), sans dégâts : ActorEvent « hurt » à ceux qui la voient
            "hurt" => {
                if !self.mobs.contains_key(&id) {
                    return Err("cette créature n'existe plus".to_string());
                }
                if !self.refused_extras.contains(&bedrock::ID_ACTOR_EVENT) {
                    self.send_to_viewers(
                        id,
                        bedrock::ID_ACTOR_EVENT,
                        &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
                    );
                }
            }
            // Variante (donnée d'entité 2, lue par le pack en `query.variant`) : un modèle de
            // créature propre peut s'en servir pour choisir sa texture, sa forme ou ses accessoires
            "variant" => {
                let variant: i32 = value
                    .trim()
                    .parse()
                    .map_err(|_| "variant attend un nombre entier".to_string())?;
                if let Some(m) = self.mobs.get_mut(&id) {
                    if m.variant == variant {
                        return Ok(());
                    }
                    m.variant = variant;
                }
                self.send_to_viewers(
                    id,
                    bedrock::ID_SET_ACTOR_DATA,
                    &bedrock::set_actor_data(id, &[(2, bedrock::Meta::Int(variant))]),
                );
                self.mobs_dirty = true;
            }
            // Texte du bouton d'interaction (vide : plus de bouton)
            "interact" => {
                let text: String = value.chars().filter(|c| !c.is_control()).take(64).collect();
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.interact = text.clone();
                }
                self.send_to_viewers(
                    id,
                    bedrock::ID_SET_ACTOR_DATA,
                    &bedrock::set_actor_data(
                        id,
                        &[(bedrock::META_INTERACTIVE_TAG, bedrock::Meta::Text(text))],
                    ),
                );
                self.mobs_dirty = true;
            }
            "follow" => {
                let leader: String = value.chars().filter(|c| !c.is_control()).take(32).collect();
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.leader = (!leader.is_empty()).then_some(leader);
                    m.target = None;
                }
            }
            "name" => {
                // Retours à la ligne gardés (le jeu affiche le nom sur plusieurs lignes, sous
                // un seul fond) ; 512 caractères au plus, assez pour un panneau d'une dizaine de lignes
                let label: String = value
                    .chars()
                    .filter(|c| *c == '\n' || !c.is_control())
                    .take(512)
                    .collect();
                let Some(m) = self.mobs.get_mut(&id) else {
                    return Ok(());
                };
                m.label = label.clone();
                // Toujours visible, sauf pour une créature de plugin créée avec nameVisible = false
                // (nom montré seulement quand on la vise)
                if m.custom.is_none() {
                    m.label_always = true;
                }
                let flags = m.flags();
                let always = m.label_always;
                // Ceux qui la voient déjà reçoivent le nouveau nom (données 4 et 81, et les
                // indicateurs 14 et 15 qui le montrent même de loin) ; les autres l'auront avec
                // la créature
                let packet = bedrock::set_actor_data(
                    id,
                    &[
                        (0u32, bedrock::Meta::Long(flags)),
                        (4u32, bedrock::Meta::Text(label)),
                        (81, bedrock::Meta::Byte(always as u8)),
                    ],
                );
                self.send_to_viewers(id, bedrock::ID_SET_ACTOR_DATA, &packet);
                self.mobs_dirty = true;
            }
            _ => return Err(format!("ordre inconnu « {} »", verb)),
        }
        Ok(())
    }

    /// Étiquette en main sur une créature : elle prend le nom donné à l'étiquette (à
    /// l'enclume), montré quand on la regarde ; l'étiquette est consommée hors créatif. Faux
    /// si l'étiquette n'a pas de nom (rien ne se passe, comme dans le jeu).
    pub(super) fn name_mob(&mut self, addr: &SocketAddr, id: i64, creative: bool) -> bool {
        let Some(label) = self
            .clients
            .get(addr)
            .map(|c| c.inv.held())
            .filter(|h| h.label != 0)
            .and_then(|h| crate::item::label::get(h.label))
            .map(|(n, _)| n)
            .filter(|n| !n.trim().is_empty())
        else {
            return false;
        };
        let label: String = label.chars().filter(|c| !c.is_control()).take(64).collect();
        match self.mobs.get_mut(&id) {
            Some(m) if !matches!(m.species, Species::EnderDragon) => {
                if m.label == label {
                    return true;
                }
                m.label = label.clone();
                m.label_always = false;
            }
            _ => return false,
        }
        let flags = self.mobs.get(&id).map(|m| m.flags()).unwrap_or(0);
        let packet = bedrock::set_actor_data(
            id,
            &[
                (0u32, bedrock::Meta::Long(flags)),
                (4u32, bedrock::Meta::Text(label)),
                (81, bedrock::Meta::Byte(0)),
            ],
        );
        self.send_to_viewers(id, bedrock::ID_SET_ACTOR_DATA, &packet);
        self.mobs_dirty = true;
        if !creative {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
                c.inv_touched = true;
            }
            self.send_inventory(addr);
            self.show_held(addr);
        }
        true
    }

    /// Dit à ceux qui voient la créature et son porteur (et au porteur lui-même) qu'elle est
    /// posée sur lui, et à quelle place.
    pub(super) fn send_perch(&mut self, id: i64, host: i64, seat: (f32, f32, f32)) {
        let Some(flags) = self.mobs.get(&id).map(|m| m.flags()) else {
            return;
        };
        let link = bedrock::set_actor_link(host, id, 2, true); // passagère
        let data = bedrock::set_actor_data(
            id,
            &[
                (0u32, bedrock::Meta::Long(flags)),
                (
                    bedrock::META_SEAT_POSITION,
                    bedrock::Meta::Vec3(seat.0, seat.1, seat.2),
                ),
            ],
        );
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.mobs_seen.contains(&id) && (c.id == host || c.visible.contains(&host))
            })
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_LINK, &link);
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &data);
        }
    }

    /// La créature quitte le joueur qui la portait et retombe là où elle est.
    pub(super) fn unperch(&mut self, id: i64) {
        let Some((owner, _)) = self.mobs.get_mut(&id).and_then(|m| m.perched.take()) else {
            return;
        };
        if let Some(host) = self
            .addr_of(&owner)
            .and_then(|a| self.clients.get(&a))
            .map(|c| c.id)
        {
            self.send_to_viewers(
                id,
                bedrock::ID_SET_ACTOR_LINK,
                &bedrock::set_actor_link(host, id, bedrock::LINK_REMOVE, true),
            );
        }
        if let Some(m) = self.mobs.get_mut(&id) {
            m.sent = (f32::MAX, 0.0, 0.0);
        }
        self.mob_changed(id);
    }

    pub(in crate::server) fn hit_mob(
        &mut self,
        id: i64,
        from: (f32, f32, f32),
        damage: f32,
        by: Attacker,
    ) -> bool {
        // Pas une créature (un joueur, par exemple) : le coup n'est pas pour elle. Sans cette
        // vérification, `kin_damage` répondait « coup absorbé » et un joueur frappé ne
        // perdait jamais de vie. Posée sur un joueur : hors d'atteinte (devant son visage).
        match self.mobs.get(&id) {
            Some(m) if m.perched.is_none() => {}
            _ => return false,
        }
        let tick = self.tick;
        // Écouteurs : le coup peut être annulé, ou ses dégâts changés
        let mut damage = damage;
        if self.plugins.listens("CreatureDamageEvent") {
            let lands = self
                .mobs
                .get(&id)
                .map(|m| {
                    m.dead.is_none()
                        && tick.saturating_sub(m.hurt_tick) >= 10
                        && (m.pos.0 - from.0).powi(2) + (m.pos.2 - from.2).powi(2) <= 36.0
                })
                .unwrap_or(false);
            if lands {
                let mut fields = vec![
                    ("entity", self.mob_json(id)),
                    ("damage", Json::Num(damage as f64)),
                    (
                        "cause",
                        Json::Str(
                            if matches!(by, Attacker::Player(_)) {
                                "PLAYER_ATTACK"
                            } else {
                                "CREATURE_ATTACK"
                            }
                            .into(),
                        ),
                    ),
                ];
                if let Attacker::Player(a) = by {
                    fields.push(("damager", self.name_json(&a)));
                }
                let out = self.fire("CreatureDamageEvent", fields);
                if super::cancelled(&out) {
                    return true;
                }
                if let Some(n) = out
                    .as_ref()
                    .and_then(|v| v.get("damage"))
                    .and_then(|n| n.as_f64())
                {
                    damage = n.clamp(0.0, 1.0e6) as f32;
                }
            }
        }
        // Créature de plugin créée avec `invulnerable = true` (décor, ressource à frapper) :
        // le coup ne porte jamais, même si les plugins n'ont pas répondu à temps
        if self
            .mobs
            .get(&id)
            .and_then(|m| m.custom)
            .and_then(crate::entity::custom::get)
            .map(|d| d.invulnerable)
            .unwrap_or(false)
        {
            return true;
        }
        // Shulker fermé, grinceur lié à son cœur, boss : voir `kin_damage`
        let damage = match self.kin_damage(id, damage, by) {
            Some(d) => d,
            None => return true,
        };
        // Enderman : une fois sur deux, le coup le fait se téléporter à quelques blocs
        let mut blink = None;
        if self
            .mobs
            .get(&id)
            .map(|m| m.species == Species::Enderman)
            .unwrap_or(false)
            && self.mob_rng.below(2) == 0
        {
            let at = self.mobs.get(&id).map(|m| m.pos).unwrap_or(from);
            for _ in 0..12 {
                let (x, z) = (
                    at.0.floor() as i32 + self.mob_rng.below(17) as i32 - 8,
                    at.2.floor() as i32 + self.mob_rng.below(17) as i32 - 8,
                );
                let far = (x as f32 - at.0).abs() + (z as f32 - at.2).abs() >= 4.0;
                if let Some(y) = self
                    .surface_y(x, z, at.1.floor() as i32)
                    .filter(|y| far && self.mob_free(x, y + 2, z))
                {
                    blink = Some((x as f32 + 0.5, y as f32, z as f32 + 0.5));
                    break;
                }
            }
        }
        let Some(m) = self.mobs.get_mut(&id) else {
            return false;
        };
        if m.dead.is_some() || tick.saturating_sub(m.hurt_tick) < 10 {
            return true;
        }
        let (dx, dz) = (m.pos.0 - from.0, m.pos.2 - from.2);
        if dx * dx + dz * dz > 6.0 * 6.0 {
            return true;
        }
        m.hurt_tick = tick;
        // (le butin ne compte que si c'est le coup d'un joueur qui la tue)
        if !matches!(by, Attacker::Player(_)) {
            m.looting = 0;
        }
        // (son armure naturelle absorbe une part du coup, comme celle d'un joueur)
        // Tatou enroulé : sa carapace divise le coup par deux et en retire encore un point
        let damage = if m.roll != 0 {
            (damage * 0.5 - 1.0).max(0.0)
        } else {
            damage
        };
        m.health -= damage * crate::item::armor::armor_factor(m.species.armor());
        // Le recul, moins la résistance de l'espèce (« knockback_resistance » des fiches du
        // jeu : le golem de fer et le warden ne bougent pas), ou celle d'une créature de plugin
        // (`knockbackResistance`)
        let resist = m
            .custom
            .and_then(crate::entity::custom::get)
            .and_then(|d| d.knockback_resistance)
            .unwrap_or_else(|| m.species.knockback_resistance());
        if resist < 1.0 && !m.fixed {
            let flat = (dx * dx + dz * dz).sqrt().max(0.01);
            let k = 1.0 - resist;
            m.vel = (dx / flat * 0.4 * k, 0.36 * k, dz / flat * 0.4 * k);
            m.knock = 8;
            m.on_ground = false;
        }
        if let Some(p) = blink.filter(|_| m.health > 0.0) {
            m.pos = p;
            m.vel = (0.0, 0.0, 0.0);
            m.knock = 0;
            m.sent = (f32::MAX, 0.0, 0.0);
        }
        // (un monstre ne fuit pas : il se retourne contre le joueur qui l'a frappé)
        let monster = m.hostile().is_some();
        m.panic = if m.fixed || monster || matches!(m.species, Species::Wolf | Species::IronGolem) {
            0
        } else {
            100
        };
        if m.species == Species::Armadillo && m.ident.is_none() {
            // (frappé par un joueur ou une créature, il ne fuit pas : il s'enroule — et se
            // méfie désormais de ce joueur)
            m.panic = 0;
            if let Attacker::Player(a) = by {
                m.roll_foe = Some(a);
            }
            let rolled = m.roll;
            if m.health > 0.0 && (rolled == 0 || rolled >= 3) {
                m.roll = 1;
                m.roll_ticks = 200;
                m.love = 0;
                // (annoncé au jeu par `armadillo_tick`, au tick suivant)
            }
        }
        if m.species == Species::Warden {
            // (frappé, le warden se fâche aussitôt contre qui l'a frappé)
            let who = match by {
                Attacker::Player(a) => Some(Prey::Player(a)),
                Attacker::Mob(o) if o != id => Some(Prey::Mob(o)),
                _ => None,
            };
            if let Some(who) = who {
                warden_anger(m, who, 100);
            }
        } else if let (true, Attacker::Player(a)) = (monster, by) {
            m.attack = Some(Prey::Player(a));
            m.refresh |= m.species == Species::Vindicator;
        }
        // Un loup assis qu'on frappe se relève, un villageois endormi se réveille
        m.sitting = false;
        if m.asleep.take().is_some() {
            m.refresh = true;
        }
        m.target = None;
        m.love = 0;
        let dead = m.health <= 0.0;
        let (species, wolf_owner, health, max_health) =
            (m.species, m.owner.clone(), m.health, m.max_health);
        let rider = m.rider;
        if dead {
            m.dead = Some(tick);
        }
        // Lama frappé : il crache sur le joueur le plus proche du coup, une dizaine de secondes
        if m.species == Species::Llama && !dead {
            let attacker = self
                .clients
                .iter()
                .filter(|(_, c)| c.joined)
                .min_by(|a, b| {
                    let d = |c: &Client| (c.pos.0 - from.0).powi(2) + (c.pos.2 - from.2).powi(2);
                    d(a.1).total_cmp(&d(b.1))
                });
            // (un seul crachat par coup reçu, juste après)
            // (jamais sur un joueur en créatif ou spectateur, comme dans le jeu)
            let attacker = attacker
                .filter(|(_, c)| matches!(c.mode, GameMode::Survival | GameMode::Adventure));
            if let (Some((a, _)), Some(m)) =
                (attacker.map(|(a, c)| (*a, c.id)), self.mobs.get_mut(&id))
            {
                m.angry = Some((a, 10));
                m.panic = 0;
            }
        }
        // Loups : celui qu'on frappe se retourne contre l'agresseur (pas contre son maître),
        // les loups sauvages voisins avec lui ; et les loups d'un joueur attaquent ce qu'il frappe
        let attacker_name = match by {
            Attacker::Player(a) => self.clients.get(&a).and_then(|c| c.name.clone()),
            _ => None,
        };
        if species == Species::Wolf && !dead {
            let own = attacker_name.is_some() && attacker_name == wolf_owner;
            let prey = match by {
                Attacker::Player(a)
                    if !own
                        && self
                            .clients
                            .get(&a)
                            .map(|c| c.mode.takes_damage())
                            .unwrap_or(false) =>
                {
                    Some(Prey::Player(a))
                }
                Attacker::Mob(other) if other != id => Some(Prey::Mob(other)),
                _ => None,
            };
            if let Some(prey) = prey {
                let wild = wolf_owner.is_none();
                let at = self.mobs.get(&id).map(|m| m.pos).unwrap_or(from);
                let mut angry = Vec::new();
                for w in self.mobs.values_mut() {
                    let pack = wild
                        && w.species == Species::Wolf
                        && !w.tamed
                        && !w.baby()
                        && w.dead.is_none()
                        && (w.pos.0 - at.0).powi(2) + (w.pos.2 - at.2).powi(2) < 10.0 * 10.0;
                    if (w.id == id && !w.sitting) || (pack && w.id != id) {
                        if Prey::Mob(w.id) != prey && w.attack != Some(prey) {
                            w.attack = Some(prey);
                            angry.push(w.id);
                        }
                    }
                }
                for w in angry {
                    self.mob_changed(w);
                }
            }
            self.send_to_viewers(
                id,
                bedrock::ID_UPDATE_ATTRIBUTES,
                &bedrock::health_attribute(id, health, max_health),
            );
            self.mob_changed(id);
        }
        if let Some(name) = attacker_name {
            self.rally_wolves(&name, Prey::Mob(id), from);
        }
        // Golem blessé : ses fissures apparaissent chez les joueurs
        if species == Species::IronGolem && !dead {
            self.send_to_viewers(
                id,
                bedrock::ID_UPDATE_ATTRIBUTES,
                &bedrock::health_attribute(id, health, max_health),
            );
        }
        // Villageois ou golem frappé par un joueur : les golems du village s'en mêlent
        if let (Attacker::Player(a), Species::Villager | Species::IronGolem) = (by, species) {
            self.rally_golems(a, from);
        }
        // Piglins, piglins zombifiés, hoglins, ours, abeilles, dauphins : ses semblables
        // voisins prennent sa défense (« broadcast_anger » des fiches du jeu)
        if let (Attacker::Player(a), Some(range)) = (by, species.anger_range()) {
            let at = self.mobs.get(&id).map(|m| m.pos).unwrap_or(from);
            let fair = self
                .clients
                .get(&a)
                .map(|c| c.mode.takes_damage())
                .unwrap_or(false);
            if fair {
                for o in self.mobs.values_mut() {
                    let kin = o.species == species
                        || (species == Species::Piglin && o.species == Species::PiglinBrute);
                    if kin
                        && o.id != id
                        && o.dead.is_none()
                        && o.attack.is_none()
                        && (o.pos.0 - at.0).powi(2) + (o.pos.2 - at.2).powi(2) < range * range
                        && (o.species != Species::Bee || o.barter == 0)
                    {
                        o.attack = Some(Prey::Player(a));
                        o.panic = 0;
                    }
                }
            }
        }
        self.kin_hurt(id, from, by, dead);
        self.mobs_dirty = true;
        self.send_to_viewers(
            id,
            bedrock::ID_ACTOR_EVENT,
            &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
        );
        if dead {
            if let Some(r) = rider {
                self.dismount(&r);
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_DEATH, 0),
            );
            self.mob_died(
                id,
                match by {
                    Attacker::Player(a) => Some(a),
                    _ => None,
                },
            );
            // Slime : un gros se divise en deux à quatre plus petits ; seuls les petits laissent du butin
            let split = self
                .mobs
                .get(&id)
                .filter(|m| m.species.cube() && m.variant > 1 && m.custom.is_none())
                .map(|m| (m.pos, m.variant / 2, m.species));
            if let Some((at, size, kind)) = split {
                for _ in 0..2 + self.mob_rng.below(3) {
                    if self.mobs.len() >= MAX_MOBS {
                        break;
                    }
                    let spot = (
                        at.0 + (self.mob_rng.unit() as f32 - 0.5),
                        at.1 + 0.2,
                        at.2 + (self.mob_rng.unit() as f32 - 0.5),
                    );
                    let child = self.add_mob(kind, spot);
                    if let Some(c) = self.mobs.get_mut(&child) {
                        c.variant = size;
                        c.max_health = (size * size) as f32;
                        c.health = c.max_health;
                        // (ils reprennent le combat de leur parent, sans attendre de repérer le joueur)
                        if let Attacker::Player(a) = by {
                            c.attack = Some(Prey::Player(a));
                        }
                    }
                }
                // (le cube de magma laisse sa crème quand il est gros, pas une fois tout petit)
                if kind == Species::MagmaCube {
                    self.mob_loot(id);
                }
            } else if self
                .mobs
                .get(&id)
                .map(|m| m.species != Species::MagmaCube || m.custom.is_some())
                .unwrap_or(true)
            {
                self.mob_loot(id);
            }
            // Tuée par un joueur : un peu d'expérience (rien pour un petit ; règle doMobLoot)
            if let (Attacker::Player(a), true) = (by, self.cfg.vanilla.mob_drops) {
                if !self.mobs.get(&id).map(|m| m.baby()).unwrap_or(true) {
                    // (celle de sa fiche pour une créature créée par un plugin)
                    let (lo, hi) = self
                        .mobs
                        .get(&id)
                        .and_then(|m| {
                            m.custom
                                .and_then(crate::entity::custom::get)
                                .and_then(|def| def.xp)
                                .or(m.species.xp())
                        })
                        .unwrap_or((1, 3));
                    let xp = self.xp_between(lo, hi);
                    let _ = a;
                    if let Some(at) = self.mobs.get(&id).map(|m| m.pos) {
                        self.drop_xp((at.0, at.1 + 0.5, at.2), xp);
                    }
                }
            }
        }
        // Aucun son envoyé : le jeu joue lui-même les cris, les bruits de coup et de mort
        true
    }

    /// Clic droit (ou bouton d'interaction) d'un joueur sur une créature : les plugins sont
    /// prévenus (`CreatureInteractEvent`). Vrai s'ils l'ont annulé : le jeu ne fait alors rien
    /// d'autre (ni nourrir, ni tondre, ni monter).
    pub(in crate::server) fn creature_interact(&mut self, addr: &SocketAddr, id: i64) -> bool {
        if !self.plugins.listens("CreatureInteractEvent") {
            return false;
        }
        let Some(m) = self.mobs.get(&id) else {
            return false;
        };
        if m.dead.is_some() {
            return false;
        }
        let at = m.pos;
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        // (portée du jeu en créatif, plus une marge : pas de clic à travers la carte)
        let d2 = (c.pos.0 - at.0).powi(2) + (c.pos.1 - at.1).powi(2) + (c.pos.2 - at.2).powi(2);
        if d2 > 12.0 * 12.0 {
            return false;
        }
        let held = c.inv.held();
        let item = if held.is_empty() {
            Json::Null
        } else {
            let name = self
                .data
                .as_ref()
                .and_then(|d| d.item_by_id(held.id))
                .map(|d| d.name.clone())
                .unwrap_or_default();
            Json::Obj(vec![
                ("name".into(), Json::Str(name)),
                ("count".into(), Json::Num(held.count as f64)),
            ])
        };
        let mut fields = vec![
            ("entity", self.mob_json(id)),
            ("player", self.name_json(addr)),
        ];
        if !matches!(item, Json::Null) {
            fields.push(("item", item));
        }
        let out = self.fire("CreatureInteractEvent", fields);
        super::cancelled(&out)
    }

    /// Clic droit d'un joueur sur une créature : nourrir, tondre, traire. Vrai si la cible est
    /// une créature.
    pub(in crate::server) fn interact_mob(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let Some(m) = self.mobs.get(&id).cloned() else {
            return false;
        };
        if m.dead.is_some() {
            return true;
        }
        let (held, creative, near, riding, sneaking) = match self.clients.get(addr) {
            Some(c) => {
                let h = c.inv.held();
                let name = if h.is_empty() {
                    String::new()
                } else {
                    self.data
                        .as_ref()
                        .and_then(|d| d.item_by_id(h.id))
                        .map(|d| d.name.trim_start_matches("minecraft:").to_string())
                        .unwrap_or_default()
                };
                let near = (c.pos.0 - m.pos.0).powi(2) + (c.pos.2 - m.pos.2).powi(2) < 8.0 * 8.0;
                (
                    name,
                    c.mode == GameMode::Creative,
                    near,
                    c.riding.is_some(),
                    c.sneaking,
                )
            }
            None => return true,
        };
        // Accroupi devant une monture apprivoisée : son inventaire (selle, armure, coffre)
        if sneaking
            && !riding
            && m.species.mount()
            && m.tamed
            && !m.baby()
            && self.open_mob_inventory(addr, id)
        {
            return true;
        }
        if !near {
            return true;
        }
        // Étiquette renommée (enclume) : la créature prend ce nom, et ne disparaît plus
        if held == "name_tag" && self.name_mob(addr, id, creative) {
            return true;
        }
        // Gardiens, shulker, golem de cuivre, happy ghast, nautiles : voir `kin.rs`
        if let Some(done) = self.kin_interact(addr, &m, &held, creative, sneaking) {
            return done;
        }
        // Villageois qui a un métier : l'écran d'échange
        if matches!(m.species, Species::Villager | Species::WanderingTrader) && !riding {
            self.open_trade(addr, id);
            return true;
        }
        // En laisse : main vide ou une laisse en main, on la détache (elle tombe)
        if m.leash.is_some() && (held.is_empty() || held == "lead") {
            self.unleash(id, true);
            return true;
        }
        // Une laisse en main : il est attaché au joueur
        if held == "lead" && m.leash.is_none() && m.rider.is_none() && m.species.leashable() {
            if let Some(mob) = self.mobs.get_mut(&id) {
                mob.leash = Some(Leash::Player(*addr));
                mob.target = None;
            }
            self.mob_changed(id);
            self.mob_sound(id, bedrock::SOUND_LEASH_PLACE, None);
            if !creative {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.consume_held();
                }
                self.send_inventory(addr);
                self.show_held(addr);
            }
            return true;
        }
        let mut changed = false;
        let mut used = false;
        const COLORS: [&str; 16] = [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "gray",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ];
        // Un objet changé contre un autre dans la main (seau → seau de lait, bol → soupe)
        let swap = |server: &mut Server, into: &str| {
            if !creative {
                if let Some(item) = server.item_id(into) {
                    if let Some(c) = server.clients.get_mut(addr) {
                        c.inv.replace_held(item);
                    }
                }
                server.send_inventory(addr);
                server.show_held(addr);
            }
        };
        // Perroquet : le cookie l'empoisonne, comme dans le jeu
        if m.species == Species::Parrot && held == "cookie" {
            if !creative {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.consume_held();
                }
                self.send_inventory(addr);
                self.show_held(addr);
            }
            self.thorned.push((id, 1.0e6));
            return true;
        }
        // Seau d'eau tendu à un poisson, un axolotl ou un têtard : il entre dans le seau
        if held == "water_bucket" && m.rider.is_none() {
            if let Some(bucket) = m.species.bucket() {
                self.remove_mob(id);
                if creative {
                    // (en créatif, le seau rempli s'ajoute à l'inventaire)
                    if let Some(item) = self.item_id(bucket) {
                        if let Some(c) = self.clients.get_mut(addr) {
                            c.inv.add(item, 1);
                        }
                        self.send_inventory(addr);
                    }
                } else {
                    swap(self, bucket);
                }
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("bucket.fill.fish", m.pos, "", false, -1),
                );
                return true;
            }
        }
        // Brosse sur un tatou : une écaille (la brosse s'use de 16, comme dans le jeu)
        if m.species == Species::Armadillo && held == "brush" && !m.baby() {
            if let Some(scute) = self.item_id("armadillo_scute") {
                self.drop_item(
                    (m.pos.0, m.pos.1 + 0.5, m.pos.2),
                    (0.0, 0.2, 0.0),
                    scute,
                    1,
                    10,
                );
            }
            if !creative {
                let max = self
                    .data
                    .as_ref()
                    .and_then(|d| {
                        d.item_by_id(self.clients.get(addr).map(|c| c.inv.held().id).unwrap_or(0))
                    })
                    .map(|def| {
                        crate::item::VanillaItems::get(&def.name)
                            .max_durability()
                            .min(u16::MAX as u32) as u16
                    })
                    .unwrap_or(0);
                if let Some(c) = self.clients.get_mut(addr) {
                    let slot = (c.inv.selected as usize).min(8);
                    let stack = &mut c.inv.main.slots[slot];
                    if !crate::item::label::unbreakable(stack.label) {
                        stack.damage = stack.damage.saturating_add(16);
                    }
                    if max > 0 && stack.damage >= max {
                        *stack = crate::inventory::ItemStack::EMPTY;
                    }
                    c.inv_touched = true;
                }
                self.send_inventory(addr);
                self.show_held(addr);
            }
            return true;
        }
        // Allay : on lui confie l'objet tenu ; il rapportera les pareils (main vide : il le rend)
        if m.species == Species::Allay {
            let player = self.clients.get(addr).and_then(|c| c.name.clone());
            if held.is_empty() {
                if let Some((name, n)) = m.items.first().cloned().flatten() {
                    // (rendu tel qu'il a été confié : usure, enchantements, nom)
                    if let Some(it) = self.item_id(&name) {
                        let stack = m.stack_at(0, it, n.max(1));
                        self.drop_stack(m.pos, (0.0, 0.2, 0.0), stack, 10);
                    }
                    if let Some(a) = self.mobs.get_mut(&id) {
                        a.items.clear();
                        a.item_kinds.clear();
                        a.owner = None;
                    }
                    return true;
                }
                return false;
            }
            if m.items.iter().all(|i| i.is_none()) {
                // Ce que l'objet a en propre est gardé avec lui : réduit à son nom, un outil
                // usé confié puis repris ressortait neuf, un objet enchanté sans enchantement
                let given = self
                    .clients
                    .get(addr)
                    .map(|c| Mob::kind_of(&held, &c.inv.held()));
                if let Some(a) = self.mobs.get_mut(&id) {
                    a.items = vec![Some((held.clone(), 1))];
                    a.item_kinds = vec![given];
                    a.owner = player;
                }
                if let Some(it) = self.item_id(&held) {
                    self.send_to_viewers(
                        id,
                        bedrock::ID_MOB_EQUIPMENT,
                        &bedrock::mob_equipment(id, (it, 1, 0), 0),
                    );
                }
                if !creative {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.consume_held();
                    }
                    self.send_inventory(addr);
                    self.show_held(addr);
                }
                return true;
            }
        }
        // Piglin adulte : il prend le lingot d'or, l'admire six secondes, puis rend son troc
        if m.species == Species::Piglin
            && held == "gold_ingot"
            && !m.baby()
            && m.barter == 0
            && m.attack.is_none()
        {
            if let Some(p) = self.mobs.get_mut(&id) {
                p.barter = BARTER_TICKS;
                p.target = None;
            }
            if let Some(gold) = self.item_id("gold_ingot") {
                self.send_to_viewers(
                    id,
                    bedrock::ID_MOB_EQUIPMENT,
                    &bedrock::mob_equipment(id, (gold, 1, 0), 0),
                );
            }
            if !creative {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.consume_held();
                }
                self.send_inventory(addr);
                self.show_held(addr);
            }
            return true;
        }
        let grow = m
            .species
            .grow_items()
            .iter()
            .find(|(name, _)| *name == held)
            .map(|(_, g)| *g);
        let heal = m
            .species
            .heal_items()
            .iter()
            .find(|(name, _)| *name == held)
            .map(|(_, h)| *h);
        let breeds = m.roll == 0
            && m.species.breed_items().contains(&held.as_str())
            && (!m.species.tameable() || m.tamed)
            && (m.species != Species::Wolf || m.health >= m.max_health);
        if m.species.pet() {
            let name = self.clients.get(addr).and_then(|c| c.name.clone());
            let mine = m.tamed && name.is_some() && m.owner == name;
            if !m.tamed
                && m.species.taming_items().contains(&held.as_str())
                && !matches!(m.attack, Some(Prey::Player(_)))
            {
                // Un os : une chance sur trois de l'apprivoiser ; il s'assoit, collier rouge
                let tamed = self.mob_rng.below(3) == 0;
                let player = self.clients.get(addr).map(|c| c.id).unwrap_or(-1);
                if tamed {
                    if let Some(w) = self.mobs.get_mut(&id) {
                        w.tamed = true;
                        w.owner = name;
                        w.owner_id = player;
                        w.sitting = true;
                        w.attack = None;
                        w.target = None;
                        w.color = 14;
                        if w.species == Species::Wolf {
                            w.max_health = WOLF_TAMED_HEALTH;
                            w.health = WOLF_TAMED_HEALTH;
                        }
                    }
                    if m.species == Species::Wolf {
                        self.send_to_viewers(
                            id,
                            bedrock::ID_UPDATE_ATTRIBUTES,
                            &bedrock::health_attribute(id, WOLF_TAMED_HEALTH, WOLF_TAMED_HEALTH),
                        );
                    }
                    self.mob_changed(id);
                }
                self.send_to_viewers(
                    id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(
                        id,
                        if tamed {
                            bedrock::EVENT_TAME_SUCCESS
                        } else {
                            bedrock::EVENT_TAME_FAIL
                        },
                        0,
                    ),
                );
                if !creative {
                    if let Some(c) = self.clients.get_mut(addr) {
                        c.inv.consume_held();
                    }
                    self.send_inventory(addr);
                    self.show_held(addr);
                }
                return true;
            }
            if mine {
                if let Some(color) = dye_color(&held) {
                    // Teinture : la couleur du collier
                    if color != m.color {
                        if let Some(w) = self.mobs.get_mut(&id) {
                            w.color = color;
                        }
                        self.mob_changed(id);
                        if !creative {
                            if let Some(c) = self.clients.get_mut(addr) {
                                c.inv.consume_held();
                            }
                            self.send_inventory(addr);
                            self.show_held(addr);
                        }
                    }
                    return true;
                }
                let meal = heal.is_some()
                    && (m.health < m.max_health
                        || m.baby()
                        || (breeds && m.age == 0 && m.love == 0));
                if !meal {
                    // Main vide ou autre objet : assis, debout
                    if let Some(w) = self.mobs.get_mut(&id) {
                        w.sitting = !w.sitting;
                        w.attack = None;
                        w.target = None;
                        w.following = false;
                        w.vel.0 = 0.0;
                        w.vel.2 = 0.0;
                    }
                    self.mob_changed(id);
                    return true;
                }
            } else if !m.tamed || !mine {
                // Loup sauvage ou celui d'un autre : rien d'autre à faire qu'un os
                if held != "lead" {
                    return true;
                }
            }
        }
        let temper = if m.tamed {
            None
        } else {
            m.species
                .temper_items()
                .iter()
                .find(|(name, _)| *name == held)
                .map(|(_, t)| *t)
        };
        if held == "shears" && m.species == Species::Sheep && !m.baby() && !m.sheared {
            // Tonte : 1 à 3 laines de sa couleur
            if let Some(wool) = self.item_id(&format!("{}_wool", COLORS[m.color as usize & 15])) {
                let count = 1 + self.mob_rng.below(3) as u8;
                for _ in 0..count {
                    let vel = (
                        (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                        0.25,
                        (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                    );
                    self.drop_item((m.pos.0, m.pos.1 + 1.0, m.pos.2), vel, wool, 1, 10);
                }
            }
            if let Some(s) = self.mobs.get_mut(&id) {
                s.sheared = true;
            }
            self.mob_sound(id, bedrock::SOUND_SHEAR, None);
            changed = true;
        } else if held == "shears" && m.species == Species::Mooshroom && !m.baby() {
            // Champimeuh tondue : 5 champignons de sa couleur, et elle redevient une vache
            let mushroom = if m.variant == 1 {
                "brown_mushroom"
            } else {
                "red_mushroom"
            };
            if let Some(item) = self.item_id(mushroom) {
                let vel = (
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                    0.25,
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                );
                self.drop_item((m.pos.0, m.pos.1 + 1.0, m.pos.2), vel, item, 5, 10);
            }
            self.mob_sound(id, bedrock::SOUND_SHEAR, None);
            self.transform_mob(id, Species::Cow);
        } else if held == "bucket"
            && matches!(m.species, Species::Cow | Species::Mooshroom | Species::Goat)
            && !m.baby()
        {
            // Traite : le seau vide devient un seau de lait
            self.mob_sound(id, bedrock::SOUND_MILK, None);
            swap(self, "milk_bucket");
        } else if held == "bowl" && m.species == Species::Mooshroom && !m.baby() {
            // Champimeuh : un bol devient une soupe de champignons (suspecte si la brune a mangé
            // une fleur)
            self.mob_sound(id, bedrock::SOUND_MILK, None);
            if m.stew {
                if let Some(s) = self.mobs.get_mut(&id) {
                    s.stew = false;
                }
                swap(self, "suspicious_stew");
            } else {
                swap(self, "mushroom_stew");
            }
        } else if m.species == Species::Mooshroom
            && m.variant == 1
            && !m.stew
            && !m.baby()
            && FLOWERS.contains(&held.as_str())
        {
            // Champimeuh brune : elle mange la fleur
            if let Some(s) = self.mobs.get_mut(&id) {
                s.stew = true;
            }
            used = true;
        } else if held == "saddle"
            && !m.saddled
            && !m.baby()
            && ((m.tamed && m.species.steerable()) || m.species.stick().is_some())
        {
            // Selle posée : son cavalier pourra la diriger (le cochon, avec une carotte sur un bâton)
            if let Some(s) = self.mobs.get_mut(&id) {
                s.saddled = true;
                s.fit_items();
                if let Some(cell) = s.items.first_mut() {
                    *cell = Some(("saddle".into(), 1));
                }
            }
            self.mob_sound(id, bedrock::SOUND_SADDLE, None);
            changed = true;
            used = true;
        } else if held == "chest"
            && m.tamed
            && !m.chested
            && !m.baby()
            && matches!(m.species, Species::Donkey | Species::Mule | Species::Llama)
        {
            // Un coffre sur le dos : de quoi transporter des objets
            if let Some(s) = self.mobs.get_mut(&id) {
                s.chested = true;
                s.fit_items();
            }
            self.mob_sound(id, bedrock::SOUND_ARMOR, None);
            changed = true;
            used = true;
        } else if m.tamed
            && !m.baby()
            && m.body_item().is_none()
            && ((m.species == Species::Horse && held.ends_with("_horse_armor"))
                || (m.species == Species::Llama && held.ends_with("_carpet")))
        {
            // Armure du cheval, tapis du lama
            if let Some(s) = self.mobs.get_mut(&id) {
                s.fit_items();
                if let Some(cell) = s.items.get_mut(1) {
                    *cell = Some((held.clone(), 1));
                }
            }
            if let Some(item) = self.item_id(&held) {
                self.send_to_viewers(
                    id,
                    bedrock::ID_MOB_ARMOR_EQUIPMENT,
                    &bedrock::mob_armor(id, Some((item, 1))),
                );
            }
            self.mob_sound(id, bedrock::SOUND_ARMOR, None);
            self.mobs_dirty = true;
            used = true;
        } else if let (Species::Sheep, Some(color)) = (m.species, dye_color(&held)) {
            // Teinture : la laine prend sa couleur
            if color != m.color {
                if let Some(s) = self.mobs.get_mut(&id) {
                    s.color = color;
                }
                changed = true;
                used = true;
            }
        } else if breeds && !m.baby() && m.age == 0 && m.love == 0 {
            // Prête à avoir un petit (une monture blessée est soignée en même temps)
            if let Some(s) = self.mobs.get_mut(&id) {
                s.love = LOVE_TICKS;
                s.health = (s.health + heal.unwrap_or(0.0)).min(s.max_health);
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_LOVE_PARTICLES, 0),
            );
            changed = true;
            used = true;
        } else if heal.is_some() && (m.health < m.max_health || temper.is_some()) {
            // Monture blessée : le repas la soigne ; sauvage, il l'amadoue (dressage plus facile)
            if let Some(s) = self.mobs.get_mut(&id) {
                s.health = (s.health + heal.unwrap_or(0.0)).min(s.max_health);
                s.temper = (s.temper + temper.unwrap_or(0)).min(s.species.max_temper());
            }
            // Golem réparé : ses fissures se referment chez les joueurs
            if m.species == Species::IronGolem {
                if let Some((h, max)) = self.mobs.get(&id).map(|s| (s.health, s.max_health)) {
                    self.send_to_viewers(
                        id,
                        bedrock::ID_UPDATE_ATTRIBUTES,
                        &bedrock::health_attribute(id, h, max),
                    );
                }
            }
            used = true;
        } else if let (Some(g), true) = (grow, m.baby()) {
            // Un petit nourri grandit plus vite (la part de croissance de ce repas)
            if let Some(s) = self.mobs.get_mut(&id) {
                s.age = (s.age + (GROW_TICKS as f32 * g) as i64).min(-1);
            }
            used = true;
        } else if breeds && !m.baby() && m.age == 0 && m.love == 0 {
            if let Some(s) = self.mobs.get_mut(&id) {
                s.love = LOVE_TICKS;
            }
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_LOVE_PARTICLES, 0),
            );
            changed = true;
            used = true;
        } else if (m.species.mount() || (m.species.stick().is_some() && m.saddled))
            && !m.baby()
            && m.rider.is_none()
            && !riding
            && !m.species.breed_items().contains(&held.as_str())
        {
            // Main vide (ou un objet sans usage ici) : en selle
            self.mount_mob(addr, id);
        }
        // Un repas donné : elle mange
        let food = grow.is_some()
            || heal.is_some()
            || breeds
            || temper.is_some()
            || FLOWERS.contains(&held.as_str());
        if used && food {
            self.mob_sound(id, bedrock::SOUND_EAT, None);
            // La queue du loup remonte avec sa vie
            if let Some(w) = self.mobs.get(&id).filter(|w| w.species == Species::Wolf) {
                let packet = bedrock::health_attribute(id, w.health, w.max_health);
                self.send_to_viewers(id, bedrock::ID_UPDATE_ATTRIBUTES, &packet);
            }
        }
        if used && !creative {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
            }
            self.send_inventory(addr);
            self.show_held(addr);
        }
        if changed {
            self.mob_changed(id);
        }
        true
    }

    /// Ce joueur porte-t-il au moins une pièce d'armure en or ? (les piglins le laissent en paix)
    pub(in crate::server) fn wears_gold(&self, c: &Client) -> bool {
        let Some(d) = self.data.as_ref() else {
            return false;
        };
        c.inv.armor.slots.iter().any(|s| {
            s.count > 0
                && d.item_by_id(s.id)
                    .map(|def| def.name.starts_with("minecraft:golden_"))
                    .unwrap_or(false)
        })
    }

    /// Nom (sans « minecraft: ») de l'objet tenu en main par ce joueur.
    pub(in crate::server) fn held_name(&self, c: &Client) -> String {
        let h = c.inv.held();
        if h.is_empty() {
            return String::new();
        }
        self.data
            .as_ref()
            .and_then(|d| d.item_by_id(h.id))
            .map(|d| d.name.trim_start_matches("minecraft:").to_string())
            .unwrap_or_default()
    }

    /// Butin d'une créature morte, lâché sur place (rien pour un petit).
    pub(super) fn mob_loot(&mut self, id: i64) {
        if !self.cfg.vanilla.mob_drops {
            return;
        }
        let Some(m) = self.mobs.get(&id).cloned() else {
            return;
        };
        // Ce qu'elle portait : selle, armure ou tapis, coffre et son contenu
        // (chaque objet tombe comme il était : usé, enchanté, nommé)
        let mut worn: Vec<(String, u8, Option<usize>)> = m
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| it.as_ref().map(|(n, c)| (n.clone(), *c, Some(i))))
            .collect();
        if m.saddled && !m.species.mount() && m.species != Species::HappyGhast {
            worn.push(("saddle".into(), 1, None));
        }
        if m.chested {
            worn.push(("chest".into(), 1, None));
        }
        for (name, count, slot) in worn {
            if let Some(item) = self.item_id(&name) {
                let vel = (
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                    0.2,
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                );
                let stack = match slot {
                    Some(i) => m.stack_at(i, item, count),
                    None => inventory::ItemStack::new(item, count, 0),
                };
                self.drop_stack((m.pos.0, m.pos.1 + 0.5, m.pos.2), vel, stack, 10);
            }
        }
        if m.baby() {
            return;
        }
        // Créature créée par un plugin : le butin de sa fiche, s'il en a fixé un
        if let Some(drops) = m
            .custom
            .and_then(crate::entity::custom::get)
            .and_then(|def| def.drops)
        {
            for (name, lo, hi) in drops {
                let count = lo + self.mob_rng.below((hi - lo) as u32 + 1) as u8;
                let Some(item) = self.item_id(&name).filter(|_| count > 0) else {
                    continue;
                };
                let vel = (
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                    0.2,
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                );
                self.drop_item((m.pos.0, m.pos.1 + 0.5, m.pos.2), vel, item, count, 10);
            }
            return;
        }
        // Le noyé armé lâche parfois son trident (8,5 %, un point de plus par niveau de butin)
        if m.trident && self.mob_rng.below(1000) < 85 + 10 * m.looting as u32 {
            if let Some(item) = self.item_id("trident") {
                self.drop_item(
                    (m.pos.0, m.pos.1 + 0.5, m.pos.2),
                    (0.0, 0.2, 0.0),
                    item,
                    1,
                    10,
                );
            }
        }
        for &(name, chance, bonus) in m.species.rare_drops() {
            if self.mob_rng.below(1000) < chance + bonus * m.looting as u32 {
                if let Some(item) = self.item_id(name) {
                    self.drop_item(
                        (m.pos.0, m.pos.1 + 0.5, m.pos.2),
                        (0.0, 0.2, 0.0),
                        item,
                        1,
                        10,
                    );
                }
            }
        }
        for &(name, lo, hi) in m.species.drops() {
            // (butin : de 0 à niveau unités de plus par objet)
            let count = (lo + self.mob_rng.below((hi - lo) as u32 + 1) as u8)
                .saturating_add(self.mob_rng.below(m.looting as u32 + 1) as u8);
            if count == 0 {
                continue;
            }
            // La laine prend la couleur du mouton ; un mouton tondu n'en a plus
            let name = if name == "minecraft:white_wool" {
                if m.sheared {
                    continue;
                }
                const COLORS: [&str; 16] = [
                    "white",
                    "orange",
                    "magenta",
                    "light_blue",
                    "yellow",
                    "lime",
                    "pink",
                    "gray",
                    "light_gray",
                    "cyan",
                    "purple",
                    "blue",
                    "brown",
                    "green",
                    "red",
                    "black",
                ];
                format!("minecraft:{}_wool", COLORS[m.color as usize & 15])
            } else {
                name.to_string()
            };
            // Morte en flammes (aura de feu, lave, soleil) : sa viande tombe cuite
            let name = match (
                m.burning || m.fire_until > self.tick,
                name.trim_start_matches("minecraft:"),
            ) {
                (
                    true,
                    raw
                    @ ("beef" | "porkchop" | "chicken" | "mutton" | "rabbit" | "cod" | "salmon"),
                ) => format!("minecraft:cooked_{}", raw),
                _ => name,
            };
            let Some(item) = self.item_id(&name) else {
                continue;
            };
            let vel = (
                (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                0.2,
                (self.mob_rng.unit() as f32 - 0.5) * 0.2,
            );
            self.drop_item((m.pos.0, m.pos.1 + 0.5, m.pos.2), vel, item, count, 10);
        }
    }

    /// Renforce le recul du coup que cette créature vient de recevoir (recul, frappe).
    pub(in crate::server) fn boost_knock(&mut self, id: i64, extra: f32) {
        let tick = self.tick;
        if let Some(m) = self
            .mobs
            .get_mut(&id)
            .filter(|m| extra > 0.0 && m.hurt_tick == tick && m.knock > 0)
        {
            let flat = (m.vel.0 * m.vel.0 + m.vel.2 * m.vel.2).sqrt();
            if flat > 0.01 {
                let k = (flat + extra) / flat;
                m.vel = (m.vel.0 * k, m.vel.1, m.vel.2 * k);
            }
        }
    }
}
