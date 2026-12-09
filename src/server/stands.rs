//! Porte-armures et tableaux : deux entités qui ne bougent pas d'elles-mêmes.
//!
//! Un porte-armure se pose avec son objet, tourné vers le joueur (par huitièmes de tour). Un
//! clic droit avec une pièce d'armure la lui met, avec un autre objet le lui met en main, la
//! main vide reprend ce qu'il tient (sa main d'abord, puis son armure de haut en bas) ; accroupi
//! et la main vide, on change sa pose. Deux coups le cassent (un en créatif), et il rend tout.
//!
//! Un tableau s'accroche sur le flanc d'un bloc : le jeu en tire un au hasard parmi les plus
//! grands qui tiennent dans la place libre. Il tombe d'un coup, ou quand son mur disparaît.

use super::*;

/// Données d'entité : la pose d'un porte-armure (BedrockProtocol, ARMOR_STAND_POSE_INDEX).
const META_POSE: u32 = 79;
/// Poses d'un porte-armure (0 : la pose par défaut ; 12 en tout dans le jeu).
const POSES: i32 = 13;
/// AddPainting : identifiant du paquet.
const ID_ADD_PAINTING: u32 = 22;
const MAX_STANDS: usize = 1024;
const MAX_PAINTINGS: usize = 4096;
/// Coups pour casser un porte-armure en survie, et temps (ticks) après lequel ils s'oublient.
const HITS: u8 = 2;
const FORGET: u64 = 20;

/// Les tableaux du jeu (nom, largeur, hauteur), relevés dans PocketMine-MP (PaintingMotive).
pub(super) const MOTIVES: [(&str, u8, u8); 50] = [
    ("Alban", 1, 1),
    ("Aztec", 1, 1),
    ("Aztec2", 1, 1),
    ("Bomb", 1, 1),
    ("Kebab", 1, 1),
    ("meditative", 1, 1),
    ("Plant", 1, 1),
    ("Wasteland", 1, 1),
    ("Graham", 1, 2),
    ("prairie_ride", 1, 2),
    ("Wanderer", 1, 2),
    ("Courbet", 2, 1),
    ("Creebet", 2, 1),
    ("Pool", 2, 1),
    ("Sea", 2, 1),
    ("Sunset", 2, 1),
    ("Bust", 2, 2),
    ("baroque", 2, 2),
    ("Earth", 2, 2),
    ("Fire", 2, 2),
    ("humble", 2, 2),
    ("Match", 2, 2),
    ("SkullAndRoses", 2, 2),
    ("Stage", 2, 2),
    ("Void", 2, 2),
    ("Water", 2, 2),
    ("Wind", 2, 2),
    ("Wither", 2, 2),
    ("bouquet", 3, 3),
    ("cavebird", 3, 3),
    ("cotan", 3, 3),
    ("endboss", 3, 3),
    ("fern", 3, 3),
    ("owlemons", 3, 3),
    ("sunflowers", 3, 3),
    ("tides", 3, 3),
    ("backyard", 3, 4),
    ("pond", 3, 4),
    ("changing", 4, 2),
    ("Fighters", 4, 2),
    ("finding", 4, 2),
    ("lowmist", 4, 2),
    ("passage", 4, 2),
    ("DonkeyKong", 4, 3),
    ("Skeleton", 4, 3),
    ("BurningSkull", 4, 4),
    ("orb", 4, 4),
    ("Pigscene", 4, 4),
    ("Pointer", 4, 4),
    ("unpacked", 4, 4),
];

#[derive(Clone)]
pub(super) struct Stand {
    pub pos: (f32, f32, f32),
    pub yaw: f32,
    /// Casque, plastron, jambières, bottes
    pub armor: [inventory::ItemStack; 4],
    pub hand: inventory::ItemStack,
    pub pose: i32,
    hits: u8,
    hit_tick: u64,
}

#[derive(Clone)]
pub(super) struct Painting {
    /// Le bloc libre, devant le mur, d'où le tableau a été accroché
    pub at: (i32, i32, i32),
    /// Sens du jeu : 0 sud, 1 ouest, 2 nord, 3 est (vers où il regarde)
    pub dir: u8,
    pub motive: u8,
}

/// La pièce d'armure que forme cet objet (0 tête … 3 pieds). Une citrouille sculptée et les
/// têtes se portent aussi sur la tête.
pub(super) fn armor_piece(name: &str) -> Option<usize> {
    if name.ends_with("_helmet")
        || name == "turtle_helmet"
        || name == "carved_pumpkin"
        || name.ends_with("_head")
        || name.ends_with("_skull")
    {
        Some(0)
    } else if name.ends_with("_chestplate") || name == "elytra" {
        Some(1)
    } else if name.ends_with("_leggings") {
        Some(2)
    } else if name.ends_with("_boots") {
        Some(3)
    } else {
        None
    }
}

/// Le sens du jeu d'un tableau accroché sur cette face d'un bloc (2 nord, 3 sud, 4 ouest,
/// 5 est), et le pas (x, z) vers où il regarde.
fn painting_dir(face: u8) -> Option<(u8, (i32, i32))> {
    match face {
        3 => Some((0, (0, 1))),
        4 => Some((1, (-1, 0))),
        2 => Some((2, (0, -1))),
        5 => Some((3, (1, 0))),
        _ => None,
    }
}

/// Le pas (x, z) d'un tableau qui regarde dans ce sens.
fn dir_step(dir: u8) -> (i32, i32) {
    match dir {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        _ => (1, 0),
    }
}

/// Les cases d'un tableau de ce format accroché depuis `at`, regardant vers `dir` : il s'étend
/// de ⌈l/2⌉−1 cases d'un côté et ⌈h/2⌉−1 vers le bas (comme le calcule le jeu).
fn painting_cells(at: (i32, i32, i32), dir: u8, w: u8, h: u8) -> Vec<(i32, i32, i32)> {
    let (fx, fz) = dir_step(dir);
    // (le côté, à angle droit du regard)
    let (sx, sz) = (-fz, fx);
    let (hs, vs) = ((w as i32 + 1) / 2 - 1, (h as i32 + 1) / 2 - 1);
    let mut cells = Vec::new();
    for i in -hs..(w as i32 - hs) {
        for j in -vs..(h as i32 - vs) {
            cells.push((at.0 + sx * i, at.1 + j, at.2 + sz * i));
        }
    }
    cells
}

/// Le centre d'un tableau, tel que le jeu l'attend dans AddPainting : au milieu de ses cases,
/// plaqué contre le mur.
fn painting_center(p: &Painting) -> (f32, f32, f32) {
    let (_, w, h) = MOTIVES[p.motive as usize % MOTIVES.len()];
    let cells = painting_cells(p.at, p.dir, w, h);
    let n = cells.len() as f32;
    let (mut x, mut y, mut z) = (0.0f32, 0.0f32, 0.0f32);
    for c in &cells {
        x += c.0 as f32 + 0.5;
        y += c.1 as f32 + 0.5;
        z += c.2 as f32 + 0.5;
    }
    let (fx, fz) = dir_step(p.dir);
    let back = 0.5 - 1.0 / 32.0;
    (x / n - fx as f32 * back, y / n, z / n - fz as f32 * back)
}

fn add_painting(id: i64, p: &Painting) -> Vec<u8> {
    let mut w = bedrock::W::default();
    w.vari64(id);
    w.varu64(id as u64);
    let (x, y, z) = painting_center(p);
    w.f32(x);
    w.f32(y);
    w.f32(z);
    w.vari32(p.dir as i32);
    w.string(MOTIVES[p.motive as usize % MOTIVES.len()].0);
    w.0
}

fn stand_metadata(pose: i32) -> Vec<(u32, bedrock::Meta)> {
    let mut meta = bedrock::mob_metadata(0.5, 1.975, 0, 0, (1 << 48) | (1 << 49));
    meta.push((META_POSE, bedrock::Meta::Int(pose)));
    meta
}

impl Server {
    fn stack_slot(&self, s: &inventory::ItemStack) -> bedrock::Slot {
        let block = if s.is_empty() {
            0
        } else {
            self.net_block(s.id)
        };
        (
            s.id,
            s.count.min(1),
            0,
            block,
            s.meta,
            s.damage,
            s.ench.0,
            s.label,
        )
    }

    /// Ce que tient et porte un porte-armure, pour un joueur qui le voit.
    fn stand_gear(&self, id: i64, s: &Stand) -> Vec<(u32, Vec<u8>)> {
        let pieces = s.armor.map(|a| (a.id, a.count.min(1), a.meta));
        vec![
            (
                bedrock::ID_MOB_ARMOR_EQUIPMENT,
                bedrock::player_armor(id, pieces),
            ),
            (
                bedrock::ID_MOB_EQUIPMENT,
                bedrock::mob_equipment_full(id, self.stack_slot(&s.hand), 0, 0),
            ),
        ]
    }

    /// Montre à chaque joueur les porte-armures et tableaux proches, retire ceux dont il s'est
    /// éloigné.
    pub(super) fn show_fixtures(&mut self) {
        if self.stands.is_empty() && self.paintings.is_empty() {
            return;
        }
        const VIEW: f32 = 64.0;
        let mut out: Vec<(SocketAddr, u32, Vec<u8>)> = Vec::new();
        let addrs: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame)
            .map(|(a, _)| *a)
            .collect();
        for addr in addrs {
            let Some(at) = self.clients.get(&addr).map(|c| c.pos) else {
                continue;
            };
            let spots = self.stands.iter().map(|(id, s)| (*id, s.pos, true)).chain(
                self.paintings
                    .iter()
                    .map(|(id, p)| (*id, (p.at.0 as f32, p.at.1 as f32, p.at.2 as f32), false)),
            );
            let spots: Vec<(i64, (f32, f32, f32), bool)> = spots.collect();
            for (id, pos, stand) in spots {
                let far = (pos.0 - at.0).powi(2) + (pos.2 - at.2).powi(2);
                let Some(c) = self.clients.get_mut(&addr) else {
                    break;
                };
                if far < VIEW * VIEW {
                    if c.mobs_seen.insert(id) {
                        if stand {
                            if let Some(s) = self.stands.get(&id) {
                                out.push((
                                    addr,
                                    bedrock::ID_ADD_ACTOR,
                                    bedrock::add_actor(
                                        id,
                                        "minecraft:armor_stand",
                                        s.pos,
                                        (0.0, 0.0, 0.0),
                                        s.yaw,
                                        (6.0, 6.0),
                                        None,
                                        None,
                                        &stand_metadata(s.pose),
                                    ),
                                ));
                                for (packet, body) in self.stand_gear(id, s) {
                                    out.push((addr, packet, body));
                                }
                            }
                        } else if let Some(p) = self.paintings.get(&id) {
                            out.push((addr, ID_ADD_PAINTING, add_painting(id, p)));
                        }
                    }
                } else if far > (VIEW + 16.0) * (VIEW + 16.0) && c.mobs_seen.remove(&id) {
                    out.push((addr, bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(id)));
                }
            }
        }
        for (addr, packet, body) in out {
            self.send(&addr, packet, &body);
        }
    }

    /// Clic sur un bloc avec un porte-armure en main : il est posé devant la face cliquée.
    pub(super) fn place_stand(
        &mut self,
        addr: &SocketAddr,
        (x, y, z): (i32, i32, i32),
        face: u8,
    ) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "armor_stand" {
            return false;
        }
        let (survival, yaw) = (c.mode.takes_damage(), c.yaw);
        let Some((x, y, z)) = bedrock::place_target((x, y, z), face) else {
            return true;
        };
        // (deux blocs libres, sur un sol qui le porte)
        if !crate::world::World::in_bounds(y + 1)
            || !self.mob_free(x, y, z)
            || !self.mob_free(x, y + 1, z)
            || self.stands.len() >= MAX_STANDS
        {
            return true;
        }
        let mut floor = y;
        while floor > y - 4
            && crate::world::World::in_bounds(floor - 1)
            && self.mob_free(x, floor - 1, z)
        {
            floor -= 1;
        }
        // Tourné vers le joueur, par huitièmes de tour
        let facing = (((yaw + 180.0) / 45.0).round() * 45.0).rem_euclid(360.0);
        let id = self.next_id;
        self.next_id += 1;
        let pos = (x as f32 + 0.5, floor as f32, z as f32 + 0.5);
        self.stands.insert(
            id,
            Stand {
                pos,
                yaw: facing,
                armor: [inventory::ItemStack::EMPTY; 4],
                hand: inventory::ItemStack::EMPTY,
                pose: 0,
                hits: 0,
                hit_tick: 0,
            },
        );
        self.fixtures_dirty = true;
        self.use_one_held(addr, survival);
        self.sound_at((x, y, z), "place", -1);
        self.show_fixtures();
        true
    }

    /// Clic droit sur un porte-armure. Vrai si c'en était un.
    pub(super) fn use_stand(&mut self, addr: &SocketAddr, id: i64) -> bool {
        if !self.stands.contains_key(&id) {
            return false;
        }
        let Some((held, stack, survival)) = self.holding(addr) else {
            return true;
        };
        let sneaking = self.clients.get(addr).map(|c| c.sneaking).unwrap_or(false);
        // (le jeu répète le clic tant que le bouton est tenu)
        let tick = self.tick;
        match self.clients.get_mut(addr) {
            Some(c) if tick.saturating_sub(c.last_toggle) < 5 => return true,
            Some(c) => c.last_toggle = tick,
            None => return true,
        }
        let Some(s) = self.stands.get_mut(&id) else {
            return true;
        };
        if stack.is_empty() {
            if sneaking {
                s.pose = (s.pose + 1) % POSES;
                let pose = s.pose;
                self.fixtures_dirty = true;
                self.send_to_viewers(
                    id,
                    bedrock::ID_SET_ACTOR_DATA,
                    &bedrock::set_actor_data(id, &[(META_POSE, bedrock::Meta::Int(pose))]),
                );
                return true;
            }
            // La main vide reprend : ce qu'il tient, sinon son armure de haut en bas
            let taken = if !s.hand.is_empty() {
                std::mem::take(&mut s.hand)
            } else if let Some(i) = (0..4).find(|i| !s.armor[*i].is_empty()) {
                std::mem::take(&mut s.armor[i])
            } else {
                return true;
            };
            self.fixtures_dirty = true;
            self.give_or_drop(addr, taken);
            self.refresh_stand(id);
            return true;
        }
        let mut one = stack;
        one.count = 1;
        let old = match armor_piece(&held) {
            Some(i) => std::mem::replace(&mut s.armor[i], one),
            None => std::mem::replace(&mut s.hand, one),
        };
        self.fixtures_dirty = true;
        self.use_one_held(addr, survival);
        if survival && !old.is_empty() {
            self.give_or_drop(addr, old);
        }
        let at = self.stands.get(&id).map(|s| {
            (
                s.pos.0.floor() as i32,
                s.pos.1 as i32,
                s.pos.2.floor() as i32,
            )
        });
        if let Some(at) = at {
            self.sound_at(at, "armor.equip_generic", -1);
        }
        self.refresh_stand(id);
        true
    }

    /// Renvoie à ceux qui le voient ce que porte un porte-armure.
    fn refresh_stand(&mut self, id: i64) {
        let Some(s) = self.stands.get(&id) else {
            return;
        };
        for (packet, body) in self.stand_gear(id, s) {
            self.send_to_viewers(id, packet, &body);
        }
    }

    /// Un joueur frappe un porte-armure ou un tableau. Vrai si c'en était un.
    pub(super) fn hit_fixture(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let Some(creative) = self.clients.get(addr).map(|c| c.mode == GameMode::Creative) else {
            return false;
        };
        if self.paintings.contains_key(&id) {
            self.remove_painting(id, !creative);
            return true;
        }
        let tick = self.tick;
        let Some(s) = self.stands.get_mut(&id) else {
            return false;
        };
        if tick.saturating_sub(s.hit_tick) > FORGET {
            s.hits = 0;
        }
        // (le jeu envoie un coup par clic ; deux coups dans le même tick n'en font qu'un)
        if s.hit_tick == tick && s.hits > 0 {
            return true;
        }
        s.hits += 1;
        s.hit_tick = tick;
        if !creative && s.hits < HITS {
            let at = (
                s.pos.0.floor() as i32,
                s.pos.1 as i32,
                s.pos.2.floor() as i32,
            );
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
            );
            self.sound_at(at, "hit", -1);
            return true;
        }
        self.remove_stand(id, !creative);
        true
    }

    /// Retire un porte-armure ; `drop` : il rend son objet (ce qu'il porte tombe toujours).
    fn remove_stand(&mut self, id: i64, drop: bool) {
        let Some(s) = self.stands.remove(&id) else {
            return;
        };
        self.fixtures_dirty = true;
        self.forget_actor(id);
        let at = (s.pos.0, s.pos.1 + 0.5, s.pos.2);
        for stack in s
            .armor
            .into_iter()
            .chain([s.hand])
            .filter(|x| !x.is_empty())
        {
            self.drop_stack(at, (0.0, 0.2, 0.0), stack, 10);
        }
        // (règle doEntityDrops : l'objet lui-même)
        if drop && self.rule_on("doEntityDrops") {
            if let Some(item) = self.item_id("armor_stand") {
                self.drop_stack(
                    at,
                    (0.0, 0.2, 0.0),
                    inventory::ItemStack::new(item, 1, 0),
                    10,
                );
            }
        }
        self.sound_at(
            (
                s.pos.0.floor() as i32,
                s.pos.1 as i32,
                s.pos.2.floor() as i32,
            ),
            "break",
            -1,
        );
    }

    /// Fait disparaître une entité chez tous ceux qui la voient.
    fn forget_actor(&mut self, id: i64) {
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| c.mobs_seen.remove(&id).then_some(*a))
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
    }

    /// Un tableau tient-il là : toutes ses cases libres, un mur plein derrière chacune, et pas
    /// d'autre tableau sur ces cases.
    fn painting_fits(&self, at: (i32, i32, i32), dir: u8, motive: u8, skip: Option<i64>) -> bool {
        let (_, w, h) = MOTIVES[motive as usize % MOTIVES.len()];
        let (fx, fz) = dir_step(dir);
        let air = self.world.air;
        let cells = painting_cells(at, dir, w, h);
        let taken: Vec<(i32, i32, i32)> = self
            .paintings
            .iter()
            .filter(|(id, p)| Some(**id) != skip && p.dir == dir)
            .flat_map(|(_, p)| {
                let (_, w, h) = MOTIVES[p.motive as usize % MOTIVES.len()];
                painting_cells(p.at, p.dir, w, h)
            })
            .collect();
        cells.iter().all(|&(x, y, z)| {
            crate::world::World::in_bounds(y)
                && self.world.is_ready(x >> 4, z >> 4)
                && self.world.get(x, y, z) == air
                && !self.mob_free(x - fx, y, z - fz)
                && !taken.contains(&(x, y, z))
        })
    }

    /// Clic sur le flanc d'un bloc avec un tableau en main : il y est accroché.
    pub(super) fn hang_painting(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        face: u8,
    ) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        if self.held_name(c) != "painting" {
            return false;
        }
        let survival = c.mode.takes_damage();
        let Some((dir, (fx, fz))) = painting_dir(face) else {
            return true;
        };
        let at = (pos.0 + fx, pos.1, pos.2 + fz);
        if self.paintings.len() >= MAX_PAINTINGS {
            return true;
        }
        // Au hasard, parmi les plus grands qui tiennent
        let fits: Vec<u8> = (0..MOTIVES.len() as u8)
            .filter(|m| self.painting_fits(at, dir, *m, None))
            .collect();
        let Some(area) = fits
            .iter()
            .map(|m| MOTIVES[*m as usize].1 as u32 * MOTIVES[*m as usize].2 as u32)
            .max()
        else {
            return true;
        };
        let best: Vec<u8> = fits
            .into_iter()
            .filter(|m| MOTIVES[*m as usize].1 as u32 * MOTIVES[*m as usize].2 as u32 == area)
            .collect();
        let motive = best[self.mob_rng.below(best.len() as u32) as usize];
        let id = self.next_id;
        self.next_id += 1;
        self.paintings.insert(id, Painting { at, dir, motive });
        self.fixtures_dirty = true;
        self.use_one_held(addr, survival);
        self.sound_at(at, "place", -1);
        self.show_fixtures();
        true
    }

    fn remove_painting(&mut self, id: i64, drop: bool) {
        let Some(p) = self.paintings.remove(&id) else {
            return;
        };
        self.fixtures_dirty = true;
        self.forget_actor(id);
        // (règle doEntityDrops : l'objet lui-même)
        if drop && self.rule_on("doEntityDrops") {
            if let Some(item) = self.item_id("painting") {
                let c = painting_center(&p);
                self.drop_stack(
                    c,
                    (0.0, 0.1, 0.0),
                    inventory::ItemStack::new(item, 1, 0),
                    10,
                );
            }
        }
        self.sound_at(p.at, "break", -1);
    }

    /// Toutes les secondes : un tableau dont le mur a disparu (ou que quelque chose a envahi)
    /// tombe ; un porte-armure sans sol descend.
    pub(super) fn fixtures_tick(&mut self) {
        if self.tick % 10 == 4 {
            self.show_fixtures();
        }
        if self.tick % 20 != 9 {
            return;
        }
        let loose: Vec<i64> = self
            .paintings
            .iter()
            .filter(|(id, p)| {
                self.world.is_ready(p.at.0 >> 4, p.at.2 >> 4)
                    && !self.painting_fits(p.at, p.dir, p.motive, Some(**id))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in loose {
            self.remove_painting(id, true);
        }
        let mut lost = Vec::new();
        let mut moved = Vec::new();
        for (id, s) in self.stands.iter() {
            let (x, z) = (s.pos.0.floor() as i32, s.pos.2.floor() as i32);
            if !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            let mut y = s.pos.1.floor() as i32;
            if y < crate::world::MIN_Y - 8 {
                lost.push(*id);
                continue;
            }
            let start = y;
            while crate::world::World::in_bounds(y - 1)
                && self.mob_free(x, y - 1, z)
                && start - y < 8
            {
                y -= 1;
            }
            if !crate::world::World::in_bounds(y - 1) && y <= crate::world::MIN_Y {
                lost.push(*id);
            } else if y != start {
                moved.push((*id, y as f32));
            }
        }
        for (id, y) in moved {
            if let Some(s) = self.stands.get_mut(&id) {
                s.pos.1 = y;
                let packet = bedrock::move_actor_absolute(id, s.pos, 0.0, s.yaw, s.yaw, true);
                self.fixtures_dirty = true;
                self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
            }
        }
        for id in lost {
            self.remove_stand(id, false);
        }
    }

    /// Une pile en texte (« nom quantité variante usure enchantements [nom et description] »),
    /// pour les fichiers du monde. Le nom donné et la description (pages d'un livre, numéro
    /// d'une carte, couleur) suivent en hexadécimal.
    pub(super) fn stack_text(&self, s: &inventory::ItemStack) -> String {
        match self
            .data
            .as_ref()
            .and_then(|d| d.item_by_id(s.id))
            .filter(|_| !s.is_empty())
        {
            Some(def) => {
                let mut text = format!(
                    "{} {} {} {} {}",
                    def.name, s.count, s.meta, s.damage, s.ench.0
                );
                if let Some((name, lore)) = crate::item::label::get(s.label) {
                    let raw = format!("{}\u{1}{}", name, lore.join("\u{2}"));
                    text.push(' ');
                    text.extend(raw.bytes().map(|b| format!("{:02x}", b)));
                }
                text
            }
            None => "-".into(),
        }
    }

    pub(super) fn stack_parse(&self, text: &str) -> inventory::ItemStack {
        let w: Vec<&str> = text.split_whitespace().collect();
        let (name, count, meta, damage, ench, label) = match w[..] {
            [name, count, meta, damage, ench] => (name, count, meta, damage, ench, None),
            [name, count, meta, damage, ench, label] => {
                (name, count, meta, damage, ench, Some(label))
            }
            _ => return inventory::ItemStack::EMPTY,
        };
        let Some(id) = self.item_id(name.trim_start_matches("minecraft:")) else {
            return inventory::ItemStack::EMPTY;
        };
        let mut s = inventory::ItemStack::new(id, count.parse().unwrap_or(1), 0);
        s.meta = meta.parse().unwrap_or(0);
        s.damage = damage.parse().unwrap_or(0);
        s.ench = crate::item::Ench(ench.parse().unwrap_or(0));
        if let Some(raw) = label.and_then(unhex) {
            let (name, lore) = raw.split_once('\u{1}').unwrap_or((raw.as_str(), ""));
            let lore: Vec<String> = if lore.is_empty() {
                Vec::new()
            } else {
                lore.split('\u{2}').map(String::from).collect()
            };
            s.label = crate::item::label::intern(name, &lore);
        }
        s
    }

    /// `fixtures.txt` : une ligne par porte-armure (« stand x y z cap pose ; objets… ») et par
    /// tableau (« painting x y z sens nom »).
    pub(super) fn save_fixtures(&mut self) {
        if !std::mem::take(&mut self.fixtures_dirty) {
            return;
        }
        let mut text = String::new();
        for s in self.stands.values() {
            text.push_str(&format!(
                "stand {} {} {} {} {}",
                s.pos.0, s.pos.1, s.pos.2, s.yaw, s.pose
            ));
            for item in s.armor.iter().chain([&s.hand]) {
                text.push_str(" ; ");
                text.push_str(&self.stack_text(item));
            }
            text.push('\n');
        }
        for p in self.paintings.values() {
            text.push_str(&format!(
                "painting {} {} {} {} {}\n",
                p.at.0,
                p.at.1,
                p.at.2,
                p.dir,
                MOTIVES[p.motive as usize % MOTIVES.len()].0
            ));
        }
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("fixtures.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_fixtures(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("fixtures.txt"),
        ) else {
            return;
        };
        for line in text.lines() {
            let id = self.next_id;
            if let Some(p) = parse_painting(line) {
                self.next_id += 1;
                self.paintings.insert(id, p);
                continue;
            }
            let mut parts = line.split(" ; ");
            let Some(head) = parts.next().and_then(|h| h.strip_prefix("stand ")) else {
                continue;
            };
            let n: Vec<f32> = head
                .split_whitespace()
                .filter_map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()))
                .collect();
            let [x, y, z, yaw, pose] = n[..] else {
                continue;
            };
            let items: Vec<inventory::ItemStack> = parts.map(|p| self.stack_parse(p)).collect();
            let get = |i: usize| items.get(i).copied().unwrap_or(inventory::ItemStack::EMPTY);
            self.next_id += 1;
            self.stands.insert(
                id,
                Stand {
                    pos: (x, y, z),
                    yaw,
                    armor: [get(0), get(1), get(2), get(3)],
                    hand: get(4),
                    pose: (pose as i32).rem_euclid(POSES),
                    hits: 0,
                    hit_tick: 0,
                },
            );
        }
    }
}

/// Texte écrit en hexadécimal (voir `stack_text`).
fn unhex(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2) || hex.len() > 64 * 1024 {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

fn parse_painting(line: &str) -> Option<Painting> {
    let w: Vec<&str> = line.strip_prefix("painting ")?.split_whitespace().collect();
    let [x, y, z, dir, name] = w[..] else {
        return None;
    };
    let motive = MOTIVES.iter().position(|m| m.0 == name)? as u8;
    Some(Painting {
        at: (x.parse().ok()?, y.parse().ok()?, z.parse().ok()?),
        dir: dir.parse::<u8>().ok().filter(|d| *d < 4)?,
        motive,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_written_in_hex() {
        assert_eq!(unhex("41e9"), None); // (pas de l'UTF-8)
        assert_eq!(unhex("c3a9").as_deref(), Some("é"));
        assert_eq!(unhex("4"), None);
    }

    #[test]
    fn paintings_cover_their_cells() {
        // 2×1 regardant au sud : une case de plus à côté, rien en hauteur
        let cells = painting_cells((0, 64, 0), 0, 2, 1);
        assert_eq!(cells.len(), 2);
        assert!(cells.contains(&(0, 64, 0)));
        assert!(cells.iter().all(|c| c.1 == 64 && c.2 == 0));
        // 4×4 : un vers le bas, deux vers le haut
        let cells = painting_cells((5, 70, 5), 3, 4, 4);
        assert_eq!(cells.len(), 16);
        assert_eq!(
            (
                cells.iter().map(|c| c.1).min(),
                cells.iter().map(|c| c.1).max()
            ),
            (Some(69), Some(72))
        );
        assert!(cells.iter().all(|c| c.0 == 5));
        // Le centre d'un 1×1 est plaqué contre le mur, derrière lui (au nord, pour un tableau qui
        // regarde au sud)
        let c = painting_center(&Painting {
            at: (0, 64, 0),
            dir: 0,
            motive: 0,
        });
        assert!((c.0 - 0.5).abs() < 1e-4 && (c.1 - 64.5).abs() < 1e-4 && c.2 < 0.05);
        // Le fichier relit ce qu'il a écrit
        let p = parse_painting("painting 3 64 -2 1 Wither").unwrap();
        assert_eq!(
            (p.at, p.dir, MOTIVES[p.motive as usize].0),
            ((3, 64, -2), 1, "Wither")
        );
        assert!(
            parse_painting("painting 3 64 -2 7 Wither").is_none()
                && parse_painting("painting 1 2 3 0 Nope").is_none()
        );
        assert_eq!(
            (
                armor_piece("iron_helmet"),
                armor_piece("elytra"),
                armor_piece("golden_boots"),
                armor_piece("stick")
            ),
            (Some(0), Some(1), Some(3), None)
        );
        assert!(MOTIVES
            .iter()
            .all(|m| (1..=4).contains(&m.1) && (1..=4).contains(&m.2)));
    }
}
