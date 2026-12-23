//! Ce que chaque joueur voit des autres : positions, liste des joueurs, armure, objet en
//! main, posture, skins, noms, effets demandés par les plugins.

use super::*;

/// Hauteur de la zone de coups d'un joueur couché comme à la nage (celle d'un nageur du jeu)
const SWIM_HEIGHT: f32 = 0.6;

/// Changement d'apparence demandé par un plugin (`joueur:setSkin`, `setCape`, `addSkinPart`…)
pub(super) enum Look {
    /// Skin d'un fichier du plugin (chemin sans extension), bras fins
    Files(String, bool),
    /// Skin dessiné par le plugin, bras fins
    Image(crate::utils::image::Image, bool),
    Cape(String),
    Part(String),
    Unpart(String),
    NoParts,
    /// Skin et cape de son jeu
    Reset,
}

impl Server {
    /// Les pseudos que tout le monde a le droit de connaître : sans les joueurs qu'un plugin
    /// a rendus invisibles (`joueur:setVanished`), que `/list`, `/tell` et Query révélaient.
    pub(super) fn listed_players(&self) -> Vec<String> {
        let mut names = self.players();
        names.retain(|n| !self.vanished.contains(&n.to_lowercase()));
        names
    }

    /// Ce joueur est-il invisible pour celui qui lance la commande ? Jamais pour la console,
    /// un opérateur, ou lui-même.
    pub(super) fn unseen_by(&self, sender: Option<SocketAddr>, target: &SocketAddr) -> bool {
        let Some(sender) = sender.filter(|s| s != target) else {
            return false;
        };
        let hidden = self
            .clients
            .get(target)
            .and_then(|c| c.name.as_deref())
            .is_some_and(|n| self.vanished.contains(&n.to_lowercase()));
        hidden && !self.op_at(&sender)
    }

    /// Montre à chaque joueur les joueurs proches de lui, et seulement ceux-là :
    /// c'est ce qui permet de tenir avec beaucoup de monde.
    pub(super) fn broadcast_players(&mut self) {
        if !self.cfg.show_players {
            return;
        }
        struct Seen {
            id: i64,
            chunk: (i32, i32),
            pos: (f32, f32, f32),
            pitch: f32,
            yaw: f32,
            head_yaw: f32,
            moved_tick: u64,
            name: String,
            /// Texte au-dessus de la tête (`joueur:setNameTag`) ; le pseudo par défaut
            tag: String,
            /// Ligne sous le pseudo (`joueur:setScoreTag`) ; vide : aucune
            score: String,
            /// Propriétés posées par les plugins (`joueur:setProperty`)
            props: Vec<(u32, i32)>,
            sneaking: bool,
            /// Geste en cours (manger, boire, bander l'arc…) et vol plané : voir `using_flag`
            using: i64,
            scale: f32,
            sprinting: bool,
            held: (i16, u8, u32),
            /// (avec ce qu'ils ont en propre : main, seconde main)
            held_full: bedrock::Slot,
            offhand: bedrock::Slot,
            /// Armure portée : casque, plastron, jambières, bottes
            armor: [(i16, u8, u16); 4],
            skin: Option<Arc<crate::player::Skin>>,
            mode: i32,
            npc: bool,
            /// En selle : la monture, la position du siège et celle de la monture
            riding: Option<(i64, (f32, f32, f32), (f32, f32, f32))>,
        }
        let mut players: Vec<Seen> = Vec::new();
        // Joueurs connectés, même morts : seuls ceux qui ont quitté le serveur sortent de la liste
        // (la liste des joueurs est celle du serveur entier, tous mondes confondus)
        let everyone: Vec<(i64, String, Option<Arc<crate::player::Skin>>)> = self
            .everyone()
            .into_iter()
            .filter(|(_, _, c)| c.joined && c.stage == Stage::InGame)
            .filter_map(|(_, _, c)| Some((c.id, c.name.clone()?, c.skin.clone())))
            .collect();
        let online: HashSet<i64> = everyone.iter().map(|e| e.0).collect();
        let now_tick = self.tick;
        for c in self.clients.values() {
            // Un mort reste visible le temps de sa chute (1 seconde), puis disparaît
            let shown = c
                .dead
                .map(|t| now_tick.saturating_sub(t) <= 20)
                .unwrap_or(true)
                && !c.mode.is_spectator();
            if c.joined && c.stage == Stage::InGame && shown {
                players.push(Seen {
                    id: c.id,
                    chunk: ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4),
                    pos: c.pos,
                    pitch: c.pitch,
                    yaw: c.yaw,
                    head_yaw: c.head_yaw,
                    moved_tick: c.moved_tick,
                    name: c.name.clone().unwrap_or_default(),
                    tag: c
                        .data
                        .as_ref()
                        .map(|d| d.name_tag.clone())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| c.name.clone().unwrap_or_default()),
                    score: c.score_tag.clone(),
                    props: c.player_props.clone(),
                    sneaking: c.sneaking,
                    using: Self::using_flag(c),
                    scale: c.scale,
                    sprinting: c.sprinting,
                    skin: c.skin.clone(),
                    mode: c.mode.bedrock_id(),
                    npc: false,
                    riding: c
                        .riding
                        .and_then(|m| self.mob_seat(m).map(|(seat, at)| (m, seat, at))),
                    armor: Self::worn(c),
                    held: {
                        let h = c.inv.held();
                        (
                            h.id,
                            h.count.min(1),
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                        )
                    },
                    held_full: {
                        let h = c.inv.held();
                        (
                            h.id,
                            h.count.min(1),
                            0,
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                            h.meta,
                            h.damage,
                            h.ench.0,
                            h.label,
                        )
                    },
                    offhand: {
                        let h = c
                            .inv
                            .offhand
                            .slots
                            .first()
                            .copied()
                            .unwrap_or(inventory::ItemStack::EMPTY);
                        (
                            h.id,
                            h.count.min(1),
                            0,
                            if h.is_empty() {
                                0
                            } else {
                                self.net_block(h.id)
                            },
                            h.meta,
                            h.damage,
                            h.ench.0,
                            h.label,
                        )
                    },
                });
            }
        }
        let mut online = online;
        // Un PNJ ne reste dans la liste des joueurs que le temps d'apparaître : le jeu y prend
        // son apparence, et son nom ne s'ajoute pas au menu des joueurs connectés
        let npc_ids: HashSet<i64> = self.npcs.values().map(|n| n.id).collect();
        for n in self.npcs.values() {
            online.insert(n.id);
            players.push(Seen {
                id: n.id,
                chunk: ((n.pos.0.floor() as i32) >> 4, (n.pos.2.floor() as i32) >> 4),
                pos: (n.pos.0, n.pos.1 + EYE, n.pos.2),
                pitch: n.pitch,
                yaw: n.yaw,
                head_yaw: n.yaw,
                moved_tick: n.moved_tick,
                riding: None,
                armor: [(0, 0, 0); 4],
                name: n.name.clone(),
                tag: n.name.clone(),
                score: String::new(),
                props: Vec::new(),
                sneaking: false,
                using: 0,
                scale: 1.0,
                sprinting: false,
                // Sans skin donné par le plugin, pas d'entrée dans la liste des joueurs : le
                // jeu le montre avec l'apparence par défaut
                skin: n.skin.clone(),
                mode: 0,
                npc: true,
                held: (0, 0, 0),
                held_full: (0, 0, 0, 0, 0, 0, 0, 0),
                offhand: (0, 0, 0, 0, 0, 0, 0, 0),
            });
        }
        if players.is_empty() {
            return;
        }
        let tick = self.tick;
        let by_id: HashMap<i64, usize> =
            players.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, p) in players.iter().enumerate() {
            grid.entry(p.chunk).or_default().push(i);
        }
        // Déplacement de chaque joueur, mis en forme une seule fois (à la première demande)
        // puis recopié dans le lot de tous ceux qui le voient
        let mut moves: Vec<Option<Vec<u8>>> = vec![None; players.len()];
        let range = self.cfg.player_view;
        let cap = self.cfg.max_visible;
        let (full_budget, close) = (self.cfg.position_budget, self.cfg.close_range as f32);
        let hidden = self.add_player_refused;
        let still = self.move_actor_refused;
        let no_equipment = self.equip_refused;
        let no_list = self.player_list_refused;
        let mut out: Vec<(SocketAddr, Vec<u8>, bool)> = Vec::new();
        // Joueurs cachés : à tous (vanish) ou à certains (hidePlayer) ; un PNJ ne l'est jamais
        let (hidden_from, vanished) = (&self.hidden_from, &self.vanished);
        let masked = |viewer: &str, o: &Seen| -> bool {
            if o.npc || (vanished.is_empty() && hidden_from.is_empty()) {
                return false;
            }
            let key = o.name.to_lowercase();
            vanished.contains(&key)
                || hidden_from
                    .get(&viewer.to_lowercase())
                    .is_some_and(|set| set.contains(&key))
        };
        for (addr, c) in self.clients.iter_mut() {
            if !c.sees_world() {
                continue;
            }
            let mut packets: Vec<(u32, Vec<u8>)> = Vec::new();
            let mut tail: Vec<u8> = Vec::new();
            let me = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
            // Chaque joueur a son propre tour (d'après son numéro) : dans une foule, les
            // listes ne sont pas toutes refaites au même tick
            let phase = tick.wrapping_add(c.id as u64);
            if phase.is_multiple_of(VISIBILITY_EVERY) {
                // Retire ceux qui sont partis ou trop loin (avec une marge pour éviter le clignotement)
                let gone: Vec<i64> = c
                    .visible
                    .iter()
                    .copied()
                    .filter(|id| match by_id.get(id) {
                        Some(&i) => {
                            let o = players[i].chunk;
                            (o.0 - me.0).abs() > range + 1
                                || (o.1 - me.1).abs() > range + 1
                                || masked(c.name.as_deref().unwrap_or(""), &players[i])
                        }
                        None => true,
                    })
                    .collect();
                for id in gone {
                    c.visible.remove(&id);
                    packets.push((bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(id)));
                }
                // Ceux qui ont quitté le serveur sortent aussi de la liste des joueurs
                let departed: Vec<i64> = c
                    .listed
                    .keys()
                    .copied()
                    .filter(|id| !online.contains(id) || npc_ids.contains(id))
                    .collect();
                if !departed.is_empty() {
                    let uuids: Vec<[u8; 16]> = departed
                        .iter()
                        .filter_map(|id| c.listed.remove(id))
                        .collect();
                    packets.push((bedrock::ID_PLAYER_LIST, bedrock::player_list_remove(&uuids)));
                }
                // Tous les joueurs du serveur figurent dans la liste (celle qu'ouvre « @ » dans le
                // tchat et que proposent les commandes), pas seulement ceux qu'on voit de près ;
                // par petits groupes, un skin pesant lourd
                if !no_list && crate::versions::features(c.protocol).player_list {
                    let mut added = 0;
                    // Lui-même d'abord, sous l'identifiant que son jeu se donne : c'est par
                    // cette entrée que son jeu accepte ensuite un changement de son propre skin
                    if let (Some(skin), false) = (&c.skin, c.listed.contains_key(&c.id)) {
                        let id16 = match c.uuid {
                            Some(u) => {
                                // (écrit en deux moitiés retournées, comme partout dans le protocole)
                                let mut wire = [0u8; 16];
                                for i in 0..8 {
                                    wire[i] = u[7 - i];
                                    wire[8 + i] = u[15 - i];
                                }
                                wire
                            }
                            None => {
                                let hash = crate::crypto::sha256(
                                    c.name.as_deref().unwrap_or("").to_lowercase().as_bytes(),
                                );
                                let mut id16 = [0u8; 16];
                                id16.copy_from_slice(&hash[..16]);
                                id16
                            }
                        };
                        c.listed.insert(c.id, id16);
                        packets.push((
                            bedrock::ID_PLAYER_LIST,
                            bedrock::player_list_add(&[(
                                &id16,
                                c.id,
                                c.name.as_deref().unwrap_or(""),
                                skin,
                                list_colour(c.id),
                            )]),
                        ));
                        added += 1;
                    }
                    for (oid, oname, oskin) in everyone.iter().filter(|e| e.0 != c.id) {
                        if added >= 3 {
                            break;
                        }
                        if let (Some(skin), false) = (oskin, c.listed.contains_key(oid)) {
                            let uuid = crate::crypto::sha256(oname.to_lowercase().as_bytes());
                            let mut id16 = [0u8; 16];
                            id16.copy_from_slice(&uuid[..16]);
                            c.listed.insert(*oid, id16);
                            packets.push((
                                bedrock::ID_PLAYER_LIST,
                                bedrock::player_list_add(&[(
                                    &id16,
                                    *oid,
                                    oname,
                                    skin,
                                    list_colour(*oid),
                                )]),
                            ));
                            added += 1;
                        }
                    }
                }
                // Ajoute les joueurs proches, dans la limite du plafond
                let mut appeared = 0;
                'scan: for dx in -range..=range {
                    for dz in -range..=range {
                        if let Some(cell) = grid.get(&(me.0 + dx, me.1 + dz)) {
                            for &i in cell {
                                // Un skin pèse jusqu'à plusieurs centaines de Ko : dans une foule, les
                                // nouveaux joueurs apparaissent par petits groupes, pas tous d'un coup
                                if c.visible.len() >= cap || appeared >= 3 {
                                    break 'scan;
                                }
                                let o = &players[i];
                                if o.id != c.id
                                    && !hidden
                                    && !masked(c.name.as_deref().unwrap_or(""), o)
                                    && c.visible.insert(o.id)
                                {
                                    appeared += 1;
                                    let key = if o.npc {
                                        format!("npc:{}", o.name.to_lowercase())
                                    } else {
                                        o.name.to_lowercase()
                                    };
                                    let uuid = crate::crypto::sha256(key.as_bytes());
                                    let mut id16 = [0u8; 16];
                                    id16.copy_from_slice(&uuid[..16]);
                                    // Son apparence d'abord : le jeu l'associe au joueur qui
                                    // apparaît ensuite sous le même identifiant
                                    if let (Some(skin), false) = (
                                        &o.skin,
                                        no_list
                                            || !crate::versions::features(c.protocol).player_list,
                                    ) {
                                        if c.listed.insert(o.id, id16).is_none() {
                                            packets.push((
                                                bedrock::ID_PLAYER_LIST,
                                                bedrock::player_list_add(&[(
                                                    &id16,
                                                    o.id,
                                                    &o.name,
                                                    skin,
                                                    list_colour(o.id),
                                                )]),
                                            ));
                                        }
                                    }
                                    packets.push((
                                        bedrock::ID_ADD_PLAYER,
                                        bedrock::add_player(
                                            &id16,
                                            &o.name,
                                            o.id,
                                            o.riding
                                                .map(|(_, seat, at)| {
                                                    (at.0, at.1 + seat.1 - 1.62, at.2)
                                                })
                                                .unwrap_or((o.pos.0, o.pos.1 - 1.62, o.pos.2)),
                                            o.pitch,
                                            o.yaw,
                                            o.head_yaw,
                                            o.mode,
                                            Self::remote_flags(o.sneaking, o.sprinting) | o.using,
                                            (0, 0, 0),
                                            &o.props,
                                        ),
                                    ));
                                    // (le texte au-dessus de sa tête, si un plugin l'a changé)
                                    if o.tag != o.name {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[(4u32, bedrock::Meta::Text(o.tag.clone()))],
                                            ),
                                        ));
                                    }
                                    // (la ligne sous son pseudo, si un plugin en a mis une)
                                    if !o.score.is_empty() {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[(84u32, bedrock::Meta::Text(o.score.clone()))],
                                            ),
                                        ));
                                    }
                                    // (sa taille, si un plugin l'a changée)
                                    // (couché par un plugin : la zone d'un nageur)
                                    let lying = o.using & bedrock::FLAG_SWIMMING != 0;
                                    if o.scale != 1.0 || lying {
                                        let height = if lying { SWIM_HEIGHT } else { 1.8 };
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[
                                                    (38u32, bedrock::Meta::Float(o.scale)),
                                                    (53, bedrock::Meta::Float(0.6 * o.scale)),
                                                    (54, bedrock::Meta::Float(height * o.scale)),
                                                ],
                                            ),
                                        ));
                                    }
                                    // L'objet qu'il tient suit dans un paquet à part : s'il était
                                    // refusé par le jeu, l'apparition du joueur ne le serait pas
                                    if o.held.1 > 0 && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_EQUIPMENT,
                                            bedrock::mob_equipment_full(o.id, o.held_full, 0, 0),
                                        ));
                                    }
                                    // … et ce qu'il tient dans sa seconde main (un bouclier)
                                    if o.offhand.1 > 0 && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_EQUIPMENT,
                                            bedrock::mob_equipment_full(
                                                o.id,
                                                o.offhand,
                                                0,
                                                bedrock::WINDOW_OFFHAND,
                                            ),
                                        ));
                                    }
                                    // Son armure, de la même façon
                                    if o.armor.iter().any(|p| p.1 > 0) && !no_equipment {
                                        packets.push((
                                            bedrock::ID_MOB_ARMOR_EQUIPMENT,
                                            bedrock::player_armor(o.id, o.armor),
                                        ));
                                    }
                                    // Déjà en selle : assis sur sa monture
                                    if let Some((mount, seat, _)) = o.riding {
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_LINK,
                                            bedrock::set_actor_link(
                                                mount,
                                                o.id,
                                                bedrock::LINK_RIDER,
                                                true,
                                            ),
                                        ));
                                        let flags = Self::remote_flags(o.sneaking, o.sprinting)
                                            | o.using
                                            | bedrock::FLAG_RIDING;
                                        packets.push((
                                            bedrock::ID_SET_ACTOR_DATA,
                                            bedrock::set_actor_data(
                                                o.id,
                                                &[
                                                    (0, bedrock::Meta::Long(flags)),
                                                    (
                                                        bedrock::META_SEAT_POSITION,
                                                        bedrock::Meta::Vec3(seat.0, seat.1, seat.2),
                                                    ),
                                                ],
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Les positions des autres joueurs, selon un budget : au plus `players.position-budget`
            // positions par seconde pour ce joueur, données d'abord à ceux qui sont près de lui.
            // Un jeu qui ne suit plus (données en attente d'envoi) a un budget réduit : toujours
            // la dernière position, jamais une pile de positions périmées.
            let (budget, floor): (u64, u64) = match self.slow.get(addr).copied().unwrap_or(0) {
                0 => (full_budget, 1),
                n if n < SLOW_HEAVY => (full_budget / 2, 2),
                n if n < SLOW_STUCK => (full_budget / 4, 5),
                _ => (full_budget / 8, 10),
            };
            // Les voisins (`players.close-range`) : 20 fois par seconde tant qu'ils tiennent
            // dans les six dixièmes du budget, sinon 10 puis environ 7 fois (d'après le compte
            // du dernier passage)
            let every: u64 = (c.ring_counts.0 as u64 * 20)
                .div_ceil((budget * 6 / 10).max(1))
                .clamp(1, 3)
                .max(floor);
            // (chacun son tick, sinon toutes les positions de tout le monde partiraient au même
            // tick et rien aux suivants)
            if tick > c.synced_tick && (phase.is_multiple_of(every) || tick > c.synced_tick + every)
            {
                // Trois cercles autour du joueur : les voisins à la cadence ci-dessus ; ceux du
                // milieu (moins de 64 blocs) et les lointains se partagent ce qui reste du
                // budget, sept dixièmes pour le milieu. Dans une foule de mille joueurs, donner
                // la position de chacun à chacun sept fois par seconde demandait plus de 25 Ko
                // par seconde et par joueur ; le jeu fait glisser un personnage d'une position
                // à la suivante.
                let me = c.pos;
                let rings: Vec<(usize, u8)> = c
                    .visible
                    .iter()
                    .filter_map(|id| by_id.get(id).copied())
                    .map(|i| {
                        let (dx, dz) = (players[i].pos.0 - me.0, players[i].pos.2 - me.2);
                        let d = dx * dx + dz * dz;
                        (
                            i,
                            if d < close * close {
                                0
                            } else if d < close * close * 7.1 {
                                1
                            } else {
                                2
                            },
                        )
                    })
                    .collect();
                let count = |ring: u8| rings.iter().filter(|r| r.1 == ring).count() as u64;
                let (near_n, mid_n, far_n) = (count(0), count(1), count(2));
                c.ring_counts = (near_n as u32, mid_n as u32, far_n as u32);
                let (mid_every, far_every) = ring_cadence(budget, every, near_n, mid_n, far_n);
                let mid_due = tick >= c.synced_mid + mid_every;
                let far_due = tick >= c.synced_far + far_every;
                for (i, ring) in rings {
                    let since = match ring {
                        0 => c.synced_tick,
                        1 if mid_due => c.synced_mid,
                        2 if far_due => c.synced_far,
                        _ => continue,
                    };
                    {
                        let o = &players[i];
                        if o.moved_tick > since && !still {
                            let framed = moves[i].get_or_insert_with(|| {
                                // En selle, la position que donne son jeu le placerait sous sa
                                // monture : il est montré sur le siège de celle-ci
                                let pos = match o.riding {
                                    Some((_, seat, at)) => (at.0, at.1 + seat.1, at.2),
                                    None => o.pos,
                                };
                                // Le paquet de déplacement des joueurs (MovePlayer) en mode
                                // normal n'a pas été relevé depuis la 1.26.60 ; celui des
                                // entités, plus simple, déplace aussi les joueurs
                                bedrock::frame_packet(
                                    bedrock::ID_MOVE_ACTOR_ABSOLUTE,
                                    &bedrock::move_actor_absolute(
                                        o.id, pos, o.pitch, o.yaw, o.head_yaw, true,
                                    ),
                                )
                            });
                            tail.extend_from_slice(framed);
                        }
                    }
                }
                c.synced_tick = tick;
                if mid_due {
                    c.synced_mid = tick;
                }
                if far_due {
                    c.synced_far = tick;
                }
            }
            if !packets.is_empty() || !tail.is_empty() {
                // (mis en forme ici, emballé et compressé avec les autres paquets du joueur
                // sur son fil NetherNet : voir `outbox`)
                let mut framed = Vec::with_capacity(
                    packets.iter().map(|p| p.1.len() + 8).sum::<usize>() + tail.len(),
                );
                for (id, body) in &packets {
                    framed.extend_from_slice(&bedrock::frame_packet(*id, body));
                }
                framed.extend_from_slice(&tail);
                out.push((*addr, framed, c.compression));
            }
        }
        for (addr, framed, compression) in out {
            self.queue_framed(&addr, &framed, compression);
        }
    }

    /// Ajoute des objets à l'inventaire d'un joueur et lui renvoie son inventaire.
    /// Faux si tout n'a pas pu être rangé.
    /// Annonce la nouvelle apparence d'un joueur : à lui-même et à ceux qui l'ont dans leur
    /// liste, par le paquet de skin (rien ne clignote) ; aux autres, en le faisant réapparaître.
    pub(super) fn skin_changed(&mut self, addr: &SocketAddr) {
        let Some((id, skin, uuid)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.skin.clone(), c.uuid))
        else {
            return;
        };
        let Some(skin) = skin.filter(|_| !self.refused_extras.contains(&bedrock::ID_PLAYER_SKIN))
        else {
            // (sans skin à annoncer : il sort de la liste et reprend l'apparence par défaut)
            return self.show_again(id);
        };
        // Tous ceux qui l'ont dans leur liste, lui compris, sous l'identifiant qu'il y porte
        let listed: Vec<(SocketAddr, [u8; 16])> = self
            .clients
            .iter()
            .filter_map(|(a, c)| c.listed.get(&id).map(|u| (*a, *u)))
            .collect();
        let knows_self = listed.iter().any(|(a, _)| a == addr);
        for (viewer, uuid) in listed {
            self.send(
                &viewer,
                bedrock::ID_PLAYER_SKIN,
                &bedrock::player_skin(&uuid, true, &skin),
            );
        }
        // Pas encore dans sa propre liste (il n'avait pas de skin, ou vient d'arriver) : le
        // paquet part quand même sous l'identifiant de son jeu, et la liste suivra
        if let (false, Some(uuid)) = (knows_self, uuid) {
            self.send(
                addr,
                bedrock::ID_PLAYER_SKIN,
                &bedrock::player_skin(&uuid, false, &skin),
            );
        }
        // Ceux qui le voient sans l'avoir dans leur liste (il n'avait pas de skin jusque-là)
        let unlisted: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id) && !c.listed.contains_key(&id))
            .map(|(a, _)| *a)
            .collect();
        for viewer in unlisted {
            if let Some(c) = self.clients.get_mut(&viewer) {
                c.visible.remove(&id);
            }
            self.send(
                &viewer,
                bedrock::ID_REMOVE_ACTOR,
                &bedrock::remove_actor(id),
            );
        }
    }

    /// Nouveau texte au-dessus de la tête d'un joueur (`joueur:setNameTag`) : envoyé à ceux qui
    /// le voient déjà ; les autres le reçoivent à son apparition.
    pub(super) fn name_tag_changed(&mut self, addr: &SocketAddr, text: &str) {
        let Some((id, name)) = self
            .clients
            .get(addr)
            .map(|c| (c.id, c.name.clone().unwrap_or_default()))
        else {
            return;
        };
        let shown = if text.is_empty() {
            name
        } else {
            text.to_string()
        };
        let packet = bedrock::set_actor_data(id, &[(4u32, bedrock::Meta::Text(shown))]);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a != addr && c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// `joueur:setProperty` : la valeur est gardée (pour ceux qui le verront apparaître) et
    /// envoyée au joueur lui-même et à ceux qui le voient déjà.
    pub(super) fn player_property_changed(&mut self, addr: &SocketAddr, index: u32, value: i32) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        match c.player_props.iter_mut().find(|p| p.0 == index) {
            Some(p) if p.1 == value => return,
            Some(p) => p.1 = value,
            None => c.player_props.push((index, value)),
        }
        let id = c.id;
        let packet = bedrock::set_actor_property(id, index, value);
        let to: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(a, c)| *a == addr || c.visible.contains(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in to {
            self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
        }
    }

    /// Fait réapparaître un joueur ou un PNJ chez ceux qui le voient, après un changement
    /// d'apparence : le jeu ne prend le skin qu'à l'apparition, dans la liste des joueurs.
    /// Retiré ici, il revient au prochain tour de visibilité avec sa nouvelle entrée.
    pub(super) fn show_again(&mut self, id: i64) {
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&id) || c.listed.contains_key(&id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            let Some(c) = self.clients.get_mut(&v) else {
                continue;
            };
            let (seen, listed) = (c.visible.remove(&id), c.listed.remove(&id));
            if seen {
                self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
            }
            if let Some(uuid) = listed {
                self.send(
                    &v,
                    bedrock::ID_PLAYER_LIST,
                    &bedrock::player_list_remove(&[uuid]),
                );
            }
        }
    }

    /// Un effet demandé par un plugin pour un joueur : particule, son, titre, pièce d'armure.
    pub(super) fn player_fx(&mut self, addr: &SocketAddr, kind: &str, text: &str, n: &[f64]) {
        let Some(me) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.stage == Stage::InGame)
            .map(|c| c.pos)
        else {
            return;
        };
        let at = |from: usize| match (n.get(from), n.get(from + 1), n.get(from + 2)) {
            (Some(x), Some(y), Some(z)) => (*x as f32, *y as f32, *z as f32),
            _ => me,
        };
        match kind {
            "transfer" => {
                let port = n.first().map(|p| *p as i64).unwrap_or(19132);
                if let Err(e) = self.transfer_player(addr, text, port) {
                    warn!("joueur:transfer : {}", e);
                }
            }
            // Cacher un joueur à celui-ci, le lui remontrer ; le cacher à tous
            "hide" | "show" => {
                let viewer = self
                    .clients
                    .get(addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default()
                    .to_lowercase();
                let target = text.trim().to_lowercase();
                if target.is_empty() || target == viewer {
                    return;
                }
                if kind == "hide" {
                    let set = self.hidden_from.entry(viewer).or_default();
                    if set.len() < 10_000 {
                        set.insert(target);
                    }
                } else if let Some(set) = self.hidden_from.get_mut(&viewer) {
                    set.remove(&target);
                    if set.is_empty() {
                        self.hidden_from.remove(&viewer);
                    }
                }
            }
            "vanish" => {
                let me = self
                    .clients
                    .get(addr)
                    .and_then(|c| c.name.clone())
                    .unwrap_or_default()
                    .to_lowercase();
                if text == "true" {
                    self.vanished.insert(me);
                } else {
                    self.vanished.remove(&me);
                }
            }
            // Élan donné au joueur (tremplin, boule de feu, recul sur mesure) : son jeu l'applique
            "motion" => {
                let (Some(x), Some(y), Some(z)) = (n.first(), n.get(1), n.get(2)) else {
                    return;
                };
                let v = |a: &f64| (*a as f32).clamp(-10.0, 10.0);
                let id = self.clients.get(addr).map(|c| c.id).unwrap_or(0);
                if !self.refused_extras.contains(&bedrock::ID_SET_ACTOR_MOTION) {
                    self.send(
                        addr,
                        bedrock::ID_SET_ACTOR_MOTION,
                        &bedrock::set_actor_motion(id, (v(x), v(y), v(z))),
                    );
                }
                // (la chute se compte de nouveau depuis le sommet de l'élan)
                if let Some(c) = self.clients.get_mut(addr) {
                    c.fall_peak = None;
                }
            }
            "particle"
                if !text.is_empty()
                    && !self
                        .refused_extras
                        .contains(&bedrock::ID_SPAWN_PARTICLE_EFFECT) =>
            {
                let dim = self.world.generator().kind.dimension() as u8;
                // « nom », ou « nom \t variables Molang (JSON) \t joueur suivi » et la créature
                // suivie en quatrième nombre
                let mut parts = text.splitn(3, '\t');
                let name = parts.next().unwrap_or_default();
                let molang = parts
                    .next()
                    .filter(|j| !j.is_empty() && crate::json::parse(j).is_ok());
                let follow_player = parts.next().filter(|p| !p.is_empty());
                let actor = match (follow_player, n.get(3).copied().unwrap_or(0.0) as i64) {
                    (Some(p), _) => self
                        .clients
                        .values()
                        .find(|c| c.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(p)))
                        .map(|c| c.id)
                        .unwrap_or(-1),
                    (None, id) if id > 0 => id,
                    _ => -1,
                };
                self.send(
                    addr,
                    bedrock::ID_SPAWN_PARTICLE_EFFECT,
                    &bedrock::spawn_particle_effect_with(dim, actor, at(0), name, molang),
                );
            }
            "sound"
                if !text.is_empty() && !self.refused_extras.contains(&bedrock::ID_PLAY_SOUND) =>
            {
                let volume = n
                    .first()
                    .map(|v| (*v as f32).clamp(0.0, 16.0))
                    .unwrap_or(1.0);
                let pitch = n
                    .get(1)
                    .map(|v| (*v as f32).clamp(0.01, 4.0))
                    .unwrap_or(1.0);
                let newer = self
                    .clients
                    .get(addr)
                    .is_some_and(|c| crate::versions::features(c.protocol).sound_delay_and_attach);
                self.send(
                    addr,
                    bedrock::ID_PLAY_SOUND,
                    &bedrock::play_sound(text, at(2), volume, pitch, newer),
                );
            }
            // Couper un bruit nommé chez ce joueur ; sans nom, tous ses bruits et sa musique
            "stopsound" if !self.refused_extras.contains(&bedrock::ID_STOP_SOUND) => {
                let name = text.trim();
                self.send(
                    addr,
                    bedrock::ID_STOP_SOUND,
                    &bedrock::stop_sound(name, name.is_empty()),
                );
            }
            // Immobiliser le joueur (son jeu ne le laisse plus bouger), ou le libérer
            "immobile" => {
                let on = text == "true";
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                if c.immobile != on {
                    c.immobile = on;
                    self.show_using(addr);
                }
            }
            // Bloquer une commande de son jeu (tourner la tête, sauter…), ou la lui rendre : le
            // paquet porte toujours l'ensemble des commandes bloquées
            "inputlock" if !self.refused_extras.contains(&bedrock::ID_INPUT_LOCKS) => {
                let bit = n.first().map_or(0, |v| *v as u32) & bedrock::INPUT_LOCKS;
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                let locks = if text == "true" {
                    c.input_locks | bit
                } else {
                    c.input_locks & !bit
                };
                if c.input_locks != locks {
                    c.input_locks = locks;
                    self.send(addr, bedrock::ID_INPUT_LOCKS, &bedrock::input_locks(locks));
                }
            }
            // Couché comme à la nage, même hors de l'eau (pour lui et pour ceux qui le voient)
            "swimpose" => {
                let on = text == "true";
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                if c.swim_pose != on {
                    c.swim_pose = on;
                    self.show_using(addr);
                    // couché, la zone qu'on vise est celle d'un nageur (0,6 de haut, comme dans
                    // le jeu) : sans elle, les coups visent encore un joueur debout
                    self.send_swim_box(addr);
                }
            }
            // Ligne sous le pseudo (donnée 84, SCORE_TAG), vue par les autres : envoyée à ceux
            // qui le voient déjà ; les autres la reçoivent à son apparition
            "scoretag" => {
                let text = crate::entity::clean_tag(text, crate::entity::NAME_TAG_MAX);
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                if c.score_tag == text {
                    return;
                }
                c.score_tag = text.clone();
                let id = c.id;
                let packet = bedrock::set_actor_data(id, &[(84u32, bedrock::Meta::Text(text))]);
                let viewers: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(a, c)| *a != addr && c.visible.contains(&id))
                    .map(|(a, _)| *a)
                    .collect();
                for v in viewers {
                    self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
                }
            }
            "tip" => self.send(addr, bedrock::ID_TEXT, &bedrock::text_tip(text)),
            // Heure du jour de ce joueur seul (texte vide : celle du monde, de nouveau)
            "time" => {
                let own = text
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .map(|t| t.clamp(0, i32::MAX as i64) as i32);
                let Some(c) = self.clients.get_mut(addr) else {
                    return;
                };
                c.time_override = own;
                let now = self.world_time().rem_euclid(i32::MAX as i64) as i32;
                self.send(addr, bedrock::ID_SET_TIME, &bedrock::set_time(now));
            }
            "title" | "actionbar" | "cleartitle"
                if !self.refused_extras.contains(&bedrock::ID_SET_TITLE) =>
            {
                let ticks = |i: usize, default: i32| {
                    n.get(i)
                        .map(|v| (*v as i32).clamp(0, 72_000))
                        .unwrap_or(default)
                };
                match kind {
                    "cleartitle" => self.send(
                        addr,
                        bedrock::ID_SET_TITLE,
                        &bedrock::set_title(0, "", 0, 0, 0),
                    ),
                    "actionbar" => self.send(
                        addr,
                        bedrock::ID_SET_TITLE,
                        &bedrock::set_title(4, text, 0, 0, 0),
                    ),
                    _ => {
                        let (title, subtitle) = text.split_once('\t').unwrap_or((text, ""));
                        self.send(
                            addr,
                            bedrock::ID_SET_TITLE,
                            &bedrock::set_title(5, "", ticks(0, 10), ticks(1, 70), ticks(2, 20)),
                        );
                        // (le sous-titre d'abord : il s'affiche avec le titre qui le suit)
                        if !subtitle.is_empty() {
                            self.send(
                                addr,
                                bedrock::ID_SET_TITLE,
                                &bedrock::set_title(3, subtitle, 0, 0, 0),
                            );
                        }
                        self.send(
                            addr,
                            bedrock::ID_SET_TITLE,
                            &bedrock::set_title(2, title, 0, 0, 0),
                        );
                    }
                }
            }
            "scale" => {
                let scale = n
                    .first()
                    .map(|v| (*v as f32).clamp(0.1, 10.0))
                    .unwrap_or(1.0);
                let Some((id, height)) = self.clients.get_mut(addr).map(|c| {
                    c.scale = scale;
                    (c.id, if c.swim_pose { SWIM_HEIGHT } else { 1.8 })
                }) else {
                    return;
                };
                // Lui-même, et ceux qui le voient ; les autres l'apprendront en le voyant
                // (la taille, et la zone de coups qui va avec : 0,6 sur 1,8 à taille normale)
                let packet = bedrock::set_actor_data(
                    id,
                    &[
                        (38u32, bedrock::Meta::Float(scale)),
                        (53, bedrock::Meta::Float(0.6 * scale)),
                        (54, bedrock::Meta::Float(height * scale)),
                    ],
                );
                let viewers: Vec<SocketAddr> = self
                    .clients
                    .iter()
                    .filter(|(a, c)| *a == addr || c.visible.contains(&id))
                    .map(|(a, _)| *a)
                    .collect();
                for v in viewers {
                    self.send(&v, bedrock::ID_SET_ACTOR_DATA, &packet);
                }
            }
            "sidebar" | "clearsidebar"
                if !self
                    .refused_extras
                    .contains(&bedrock::ID_SET_DISPLAY_OBJECTIVE) =>
            {
                // (toujours retiré d'abord : le jeu garde les anciennes lignes sinon)
                self.send(
                    addr,
                    bedrock::ID_REMOVE_OBJECTIVE,
                    &bedrock::remove_objective("basalt"),
                );
                if kind == "sidebar" {
                    let mut lines = text.split('\t');
                    let title = lines.next().unwrap_or("");
                    let lines: Vec<&str> = lines.take(15).collect();
                    self.send(
                        addr,
                        bedrock::ID_SET_DISPLAY_OBJECTIVE,
                        &bedrock::set_display_objective("sidebar", "basalt", title),
                    );
                    if !lines.is_empty() {
                        self.send(
                            addr,
                            bedrock::ID_SET_SCORE,
                            &bedrock::set_score_lines("basalt", &lines),
                        );
                    }
                }
            }
            "bossbar" | "clearbossbar"
                if !self.refused_extras.contains(&bedrock::ID_BOSS_EVENT) =>
            {
                let Some(id) = self.clients.get(addr).map(|c| c.id) else {
                    return;
                };
                // (retirée d'abord : le jeu ne remplace pas une barre déjà affichée)
                self.send(addr, bedrock::ID_BOSS_EVENT, &bedrock::boss_hide(id));
                if kind == "bossbar" {
                    let progress = n
                        .first()
                        .map(|v| (*v as f32).clamp(0.0, 1.0))
                        .unwrap_or(1.0);
                    let color = n.get(1).map(|v| (*v as u32).min(6)).unwrap_or(5);
                    self.send(
                        addr,
                        bedrock::ID_BOSS_EVENT,
                        &bedrock::boss_show(id, text, progress, color),
                    );
                }
            }
            "skin" => {
                let slim = n.first() == Some(&1.0);
                self.player_look(addr, Look::Files(text.to_string(), slim))
            }
            "cape" => self.player_look(addr, Look::Cape(text.to_string())),
            "part" => self.player_look(addr, Look::Part(text.to_string())),
            "unpart" => self.player_look(addr, Look::Unpart(text.to_string())),
            "noparts" => self.player_look(addr, Look::NoParts),
            "resetskin" => self.player_look(addr, Look::Reset),
            "armor" => {
                let slot = n.first().map(|v| *v as usize).unwrap_or(0).min(3);
                // (un objet inconnu laisse la pièce telle quelle ; vide : la case se vide)
                let ench = Self::plugin_ench(text);
                let (item, label) = Self::plugin_item(text);
                let id = if item.is_empty() {
                    Some(0)
                } else {
                    self.item_id(item)
                };
                if let (Some(id), Some(c)) = (id, self.clients.get_mut(addr)) {
                    c.inv.set_armor(slot, id, if id == 0 { 0 } else { label });
                    if id != 0 {
                        c.inv.armor.slots[slot].ench = ench;
                    }
                    c.inv_touched = true;
                    self.send_inventory(addr);
                }
            }
            _ => {}
        }
    }

    /// Change l'apparence d'un joueur pour un plugin, et la montre.
    pub(super) fn player_look(&mut self, addr: &SocketAddr, look: Look) {
        let reset = matches!(look, Look::Reset);
        if self.plugin_skins_refused && !reset {
            return;
        }
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let name = c.name.clone().unwrap_or_default();
        // Ce que les plugins ont demandé pour ce joueur : un skin, une cape, des pièces.
        // L'apparence montrée est refaite à partir de là ; si elle ne peut pas l'être
        // (fichier absent, skin qui n'accepte pas de pièces), la demande est oubliée.
        let before = (
            c.plugin_skin.clone(),
            c.plugin_cape.clone(),
            c.skin_parts.clone(),
        );
        match look {
            Look::Files(..) | Look::Image(..) => {
                let base = c
                    .own_skin
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(crate::player::Skin::standard);
                let made = match look {
                    Look::Files(path, slim) => base.with_files(&path, slim),
                    Look::Image(image, slim) => base.with_image(image, slim),
                    _ => return,
                };
                match made {
                    Ok(skin) => c.plugin_skin = Some(Arc::new(skin)),
                    Err(why) => return warn!("Skin de plugin pour {} : {}", name, why),
                }
            }
            Look::Cape(cape) => c.plugin_cape = Some(cape),
            Look::Part(p) if c.skin_parts.contains(&p) => return,
            Look::Part(_) if c.skin_parts.len() >= 8 => {
                return warn!("Pièce de skin pour {} : 8 pièces au plus", name)
            }
            Look::Part(part) => c.skin_parts.push(part),
            Look::Unpart(part) => c.skin_parts.retain(|p| *p != part),
            Look::NoParts => c.skin_parts.clear(),
            Look::Reset => {
                c.plugin_skin = None;
                c.plugin_cape = None;
                c.skin_parts.clear();
            }
        }
        let made: Result<Option<Arc<crate::player::Skin>>, String> =
            if c.plugin_skin.is_none() && c.plugin_cape.is_none() && c.skin_parts.is_empty() {
                Ok(c.own_skin.clone())
            } else {
                let base = c
                    .plugin_skin
                    .as_deref()
                    .or(c.own_skin.as_deref())
                    .cloned()
                    .unwrap_or_else(crate::player::Skin::standard);
                let with_parts = if c.skin_parts.is_empty() {
                    Ok(base)
                } else {
                    base.with_parts(&c.skin_parts)
                };
                with_parts
                    .and_then(|s| match &c.plugin_cape {
                        Some(cape) => s.with_cape(cape),
                        None => Ok(s),
                    })
                    .map(|s| Some(Arc::new(s)))
            };
        let next = match made {
            Ok(next) => next,
            Err(why) => {
                (c.plugin_skin, c.plugin_cape, c.skin_parts) = before;
                return warn!("Skin de plugin pour {} : {}", name, why);
            }
        };
        if c.skin == next {
            return;
        }
        c.skin = next;
        self.plugin_skins_shown |= !reset;
        if !self.looks_changed.contains(addr) {
            self.looks_changed.push(*addr);
        }
    }

    /// Montre les apparences que les plugins viennent de changer. Une fois par joueur, quand
    /// toutes leurs demandes sont passées : un skin, une pièce retirée et une autre posée font
    /// un seul paquet (le jeu refait tout le personnage à chaque paquet de skin).
    pub(super) fn show_changed_looks(&mut self) {
        for addr in std::mem::take(&mut self.looks_changed) {
            self.skin_changed(&addr);
        }
    }

    /// Montre aux joueurs qui le voient l'objet qu'un joueur tient en main, s'il a changé.
    /// Armure portée par un joueur : (objet, quantité) pour le casque, le plastron, les
    /// jambières et les bottes.
    pub(super) fn worn(c: &Client) -> [(i16, u8, u16); 4] {
        let mut out = [(0i16, 0u8, 0u16); 4];
        for (i, s) in c.inv.armor.slots.iter().take(4).enumerate() {
            if !s.is_empty() {
                out[i] = (s.id, 1, s.meta);
            }
        }
        out
    }

    /// Montre aux autres joueurs l'armure de ceux qui viennent d'en changer.
    pub(super) fn show_armor(&mut self) {
        if self.equip_refused {
            return;
        }
        let mut changed = Vec::new();
        let mut equipped: Vec<((f32, f32, f32), i16)> = Vec::new();
        for c in self
            .clients
            .values_mut()
            .filter(|c| c.joined && c.stage == Stage::InGame)
        {
            let now = Self::worn(c);
            if now != c.shown_armor {
                // Une pièce vient d'être enfilée (clic droit, inventaire, plugin) : son bruit,
                // sauf à l'arrivée du joueur, qui porte déjà son armure
                if self.tick > c.resync_at {
                    if let Some(piece) =
                        (0..4).find(|i| now[*i].1 > 0 && now[*i].0 != c.shown_armor[*i].0)
                    {
                        equipped.push((c.pos, now[piece].0));
                    }
                }
                c.shown_armor = now;
                changed.push((c.id, now));
            }
        }
        for (pos, item) in equipped {
            let name = self
                .data
                .as_ref()
                .and_then(|d| d.item_by_id(item))
                .map(|i| i.name.trim_start_matches("minecraft:").to_string())
                .unwrap_or_default();
            let sound = match name.split('_').next().unwrap_or("") {
                "leather" => "armor.equip_leather",
                "chainmail" => "armor.equip_chain",
                "iron" => "armor.equip_iron",
                "golden" => "armor.equip_gold",
                "diamond" => "armor.equip_diamond",
                "netherite" => "armor.equip_netherite",
                "copper" => "armor.equip_copper",
                "elytra" => "armor.equip_elytra",
                _ => "armor.equip_generic",
            };
            self.send_near(
                pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, pos, "", false, -1),
            );
        }
        for (id, armor) in changed {
            let packet = bedrock::player_armor(id, armor);
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.id != id && c.visible.contains(&id))
                .map(|(a, _)| *a)
                .collect();
            for viewer in viewers {
                self.send(&viewer, bedrock::ID_MOB_ARMOR_EQUIPMENT, &packet);
            }
        }
    }

    pub(super) fn show_held(&mut self, addr: &SocketAddr) {
        if self.equip_refused {
            return;
        }
        // La main, puis la seconde main : chacune n'est renvoyée que si elle a changé. L'objet
        // part avec ce qu'il a en propre (il brille s'il est enchanté, un bouclier montre sa
        // bannière).
        for off in [false, true] {
            let (id, stack, slot) = match self.clients.get(addr) {
                Some(c) if c.stage == Stage::InGame => {
                    let h = if off {
                        c.inv
                            .offhand
                            .slots
                            .first()
                            .copied()
                            .unwrap_or(inventory::ItemStack::EMPTY)
                    } else {
                        c.inv.held()
                    };
                    (c.id, h, if off { 0 } else { c.inv.selected })
                }
                _ => return,
            };
            let key = (stack.id, stack.count.min(1), stack.meta, stack.ench.0);
            match self.clients.get_mut(addr) {
                Some(c)
                    if off
                        && (c.shown_off == Some(key)
                            || (c.shown_off.is_none() && stack.is_empty())) =>
                {
                    continue
                }
                Some(c) if off => c.shown_off = Some(key),
                // Même objet qu'au dernier envoi : rien à redire
                Some(c) if c.shown_held == Some(key) => continue,
                Some(c) => c.shown_held = Some(key),
                None => return,
            }
            let block = if stack.is_empty() {
                0
            } else {
                self.net_block(stack.id)
            };
            let shown: bedrock::Slot = (
                stack.id,
                stack.count.min(1),
                0,
                block,
                stack.meta,
                stack.damage,
                stack.ench.0,
                stack.label,
            );
            let packet = bedrock::mob_equipment_full(
                id,
                shown,
                slot,
                if off { bedrock::WINDOW_OFFHAND } else { 0 },
            );
            let viewers: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(a, c)| *a != addr && c.visible.contains(&id))
                .map(|(a, _)| *a)
                .collect();
            for viewer in viewers {
                self.send(&viewer, bedrock::ID_MOB_EQUIPMENT, &packet);
            }
        }
    }

    /// Indicateurs d'un joueur vu par les autres, selon sa posture.
    /// Allure d'un joueur, à joindre aux indicateurs que le serveur lui renvoie : sans elle,
    /// chaque mise à jour (l'air sous l'eau, cinq fois par seconde) annulait son sprint et sa nage.
    pub(super) fn posture_flags(c: &Client) -> i64 {
        // (4 : il se sert d'un objet — il mange, boit ou bande son arc ; sans lui, manger sous
        // l'eau était interrompu à chaque mise à jour de l'air)
        // (… ou regarde dans sa longue-vue, souffle dans une corne, passe le pinceau)
        let using = Self::using_flag(c) & (1 << 4) != 0;
        (Self::using_flag(c) & (flight::FLAG_GLIDING | bedrock::FLAG_SWIMMING))
            | (if c.sneaking {
                bedrock::FLAG_SNEAKING
            } else {
                0
            })
            | (if c.sprinting {
                bedrock::FLAG_SPRINTING
            } else {
                0
            })
            | (if c.swimming {
                bedrock::FLAG_SWIMMING
            } else {
                0
            })
            | (if using { 1 << 4 } else { 0 })
            | (if c.immobile {
                bedrock::FLAG_IMMOBILE
            } else {
                0
            })
    }

    /// Indicateurs qu'un joueur reçoit pour lui-même : les siens, sa posture, et « respire »
    /// retiré tant qu'il a la tête sous l'eau (sinon ses bulles d'air disparaissent)
    pub(super) fn own_flags(c: &Client) -> i64 {
        (bedrock::OWN_PLAYER_FLAGS | Self::posture_flags(c))
            & !(if c.shown_under { 1i64 << 35 } else { 0 })
    }

    pub(super) fn remote_flags(sneaking: bool, sprinting: bool) -> i64 {
        bedrock::REMOTE_PLAYER_FLAGS
            | if sneaking { bedrock::FLAG_SNEAKING } else { 0 }
            | if sprinting {
                bedrock::FLAG_SPRINTING
            } else {
                0
            }
    }
}
