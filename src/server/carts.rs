//! Wagonnets et rails.
//!
//! Un wagonnet se pose sur un rail avec son objet. Le serveur le fait rouler, comme le jeu
//! Java dont Bedrock reprend les règles : sur un rail il suit la voie (ligne droite, virage,
//! pente où il prend de la vitesse en descendant), le rail de propulsion alimenté le pousse
//! et éteint le freine, le rail déclencheur alimenté fait descendre son passager. Hors des
//! rails il glisse et tombe. Un joueur qui marche contre lui le pousse ; un clic droit y fait
//! monter. Trois coups le cassent (un en créatif).
//!
//! Les rails posés prennent leur forme d'après leurs voisins : ils se raccordent aux rails
//! d'à côté, montent vers un rail plus haut d'un bloc, et les rails libres voisins se
//! tournent vers eux (virages pour le rail simple seulement).

use super::*;

const MAX_CARTS: usize = 512;
/// L'entité est annoncée un peu au-dessus de ses roues (comme le fait Nukkit).
const ORIGIN: f32 = 0.35;
/// Le siège (fiche du jeu, « seats » [0, −0,2, 0]) ; même écart que pour le bateau.
const SEAT: (f32, f32, f32) = (0.0, 1.02, 0.0);
/// Vitesse maximale sur un rail (blocs par tick).
const MAX_SPEED: f32 = 0.4;
/// Poussée d'un rail de propulsion alimenté, et accélération dans une pente (jeu Java).
const BOOST: f32 = 0.06;
const SLOPE: f32 = 0.0078125;
const HITS: u8 = 3;
const FORGET: u64 = 40;

#[derive(Clone)]
pub(super) struct Cart {
    /// Position des roues (le bas du wagonnet)
    pub pos: (f32, f32, f32),
    pub vel: (f32, f32, f32),
    pub rider: Option<SocketAddr>,
    /// Sorte de wagonnet, et ce qu'il porte (coffre : 27 cases, entonnoir : 5)
    pub kind: CartKind,
    pub items: Vec<inventory::ItemStack>,
    /// Le tick où un wagonnet à TNT amorcé explose
    fuse: Option<u64>,
    yaw: f32,
    sent: (f32, f32, f32),
    hits: u8,
    hit_tick: u64,
}

/// Les sortes de wagonnets : on ne monte que dans le simple.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CartKind {
    Plain,
    Tnt,
    Chest,
    Hopper,
}

impl CartKind {
    const ALL: [CartKind; 4] = [
        CartKind::Plain,
        CartKind::Tnt,
        CartKind::Chest,
        CartKind::Hopper,
    ];

    /// Nom de l'objet (et de l'entité, avec « minecraft: »)
    pub(super) fn item(self) -> &'static str {
        match self {
            CartKind::Plain => "minecart",
            CartKind::Tnt => "tnt_minecart",
            CartKind::Chest => "chest_minecart",
            CartKind::Hopper => "hopper_minecart",
        }
    }

    fn of(item: &str) -> Option<CartKind> {
        Self::ALL.into_iter().find(|k| k.item() == item)
    }

    /// Mot de `carts.txt` (rien pour le simple)
    fn word(self) -> &'static str {
        match self {
            CartKind::Plain => "",
            CartKind::Tnt => "tnt",
            CartKind::Chest => "chest",
            CartKind::Hopper => "hopper",
        }
    }

    pub(super) fn slots(self) -> usize {
        match self {
            CartKind::Chest => 27,
            CartKind::Hopper => 5,
            _ => 0,
        }
    }

    fn new_cart(self, pos: (f32, f32, f32), vel: (f32, f32, f32)) -> Cart {
        Cart {
            pos,
            vel,
            rider: None,
            kind: self,
            items: vec![inventory::ItemStack::EMPTY; self.slots()],
            fuse: None,
            yaw: 0.0,
            sent: pos,
            hits: 0,
            hit_tick: 0,
        }
    }
}

/// Les deux sorties d'un rail selon son `rail_direction` : (dx, dy, dz) ; dy = 1 quand la
/// voie monte de ce côté.
pub(super) fn rail_exits(dir: i32) -> [(i32, i32, i32); 2] {
    match dir {
        1 => [(-1, 0, 0), (1, 0, 0)],
        2 => [(-1, 0, 0), (1, 1, 0)],
        3 => [(-1, 1, 0), (1, 0, 0)],
        4 => [(0, 1, -1), (0, 0, 1)],
        5 => [(0, 0, -1), (0, 1, 1)],
        6 => [(0, 0, 1), (1, 0, 0)],
        7 => [(0, 0, 1), (-1, 0, 0)],
        8 => [(0, 0, -1), (-1, 0, 0)],
        9 => [(0, 0, -1), (1, 0, 0)],
        _ => [(0, 0, -1), (0, 0, 1)],
    }
}

/// La forme d'un rail qui relie ces deux côtés (dx, dy, dz), si elle existe. `curves` : le
/// rail simple, seul à tourner.
pub(super) fn rail_shape(a: (i32, i32, i32), b: (i32, i32, i32), curves: bool) -> Option<i32> {
    (0..10).filter(|d| curves || *d < 6).find(|d| {
        let e = rail_exits(*d);
        (e[0] == a && e[1] == b) || (e[0] == b && e[1] == a)
    })
}

/// La forme d'un rail qui ne mène que d'un côté : droit dans ce sens, montant si ce côté est
/// plus haut.
fn rail_toward(side: (i32, i32, i32)) -> i32 {
    let back = (-side.0, 0, -side.2);
    rail_shape(side, back, false).unwrap_or(if side.0 != 0 { 1 } else { 0 })
}

impl Server {
    /// Le rail de ce bloc : (forme, nom court).
    fn rail_at(&self, (x, y, z): (i32, i32, i32)) -> Option<(i32, String)> {
        if !crate::world::World::in_bounds(y) || !self.world.is_ready(x >> 4, z >> 4) {
            return None;
        }
        let d = self.data.as_ref()?;
        let s = self.world.get(x, y, z);
        let name = d.block_name(s)?.trim_start_matches("minecraft:");
        if !name.ends_with("rail") {
            return None;
        }
        let dir = match d.prop(s, "rail_direction") {
            Some(crate::data::Prop::Int(n)) => n,
            _ => 0,
        };
        Some((dir, name.to_string()))
    }

    fn rail_powered(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let Some(d) = self.data.as_ref() else {
            return false;
        };
        matches!(
            d.prop(self.world.get(x, y, z), "rail_data_bit"),
            Some(crate::data::Prop::Int(1))
        )
    }

    /// Le côté de `from` vers lequel mène ce rail voisin, s'il y mène (au même niveau, ou d'un
    /// bloc plus bas en descendant sa pente).
    fn rail_leads_to(&self, rail: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
        let Some((dir, _)) = self.rail_at(rail) else {
            return false;
        };
        rail_exits(dir).iter().any(|e| {
            let (x, z) = (rail.0 + e.0, rail.2 + e.2);
            (x, z) == (to.0, to.2) && (rail.1 + e.1 == to.1 || rail.1 + e.1 - 1 == to.1)
        })
    }

    /// Les sorties d'un rail qui mènent vraiment à un autre rail.
    fn rail_links(&self, pos: (i32, i32, i32)) -> Vec<(i32, i32, i32)> {
        let Some((dir, _)) = self.rail_at(pos) else {
            return Vec::new();
        };
        rail_exits(dir)
            .into_iter()
            .filter(|e| {
                let n = (pos.0 + e.0, pos.1 + e.1, pos.2 + e.2);
                (self.rail_at(n).is_some() && self.rail_leads_to(n, pos))
                    || (e.1 == 0
                        && self.rail_at((n.0, n.1 - 1, n.2)).is_some()
                        && self.rail_leads_to((n.0, n.1 - 1, n.2), pos))
            })
            .collect()
    }

    /// Un rail vient d'être posé : il se raccorde à ses voisins, et ceux qui sont libres se
    /// tournent vers lui.
    pub(super) fn shape_rails(&mut self, pos: (i32, i32, i32)) {
        let Some((_, name)) = self.rail_at(pos) else {
            return;
        };
        let curves = name == "rail";
        // Les voisins libres (moins de deux raccords, ou déjà tournés vers lui) : à côté, un
        // bloc plus haut (la voie monte vers lui), un bloc plus bas
        let mut sides: Vec<((i32, i32, i32), (i32, i32, i32))> = Vec::new();
        for (dx, dz) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            for dy in [0, 1, -1] {
                let n = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if self.rail_at(n).is_none() {
                    continue;
                }
                if self.rail_leads_to(n, pos) || self.rail_links(n).len() < 2 {
                    sides.push(((dx, dy.max(0), dz), n));
                }
                break;
            }
        }
        // Sa forme : deux côtés qui font une voie (droite d'abord), sinon vers le seul voisin
        let mut shape = None;
        'pairs: for i in 0..sides.len() {
            for j in i + 1..sides.len() {
                if let Some(s) = rail_shape(sides[i].0, sides[j].0, curves) {
                    let straight = s < 6;
                    if straight || shape.is_none() {
                        shape = Some((s, vec![sides[i].1, sides[j].1]));
                    }
                    if straight {
                        break 'pairs;
                    }
                }
            }
        }
        if shape.is_none() {
            if let Some((side, n)) = sides.first().copied() {
                shape = Some((rail_toward(side), vec![n]));
            }
        }
        let Some((dir, joined)) = shape else { return };
        self.set_rail_dir(pos, dir);
        // Les voisins raccordés se tournent vers lui, en gardant leur autre raccord
        for n in joined {
            if self.rail_leads_to(n, pos) {
                continue;
            }
            let Some((_, nname)) = self.rail_at(n) else {
                continue;
            };
            let toward = (pos.0 - n.0, (pos.1 - n.1).max(0), pos.2 - n.2);
            let keep = self.rail_links(n).into_iter().next();
            let new = match keep {
                Some(k) => rail_shape(k, toward, nname == "rail"),
                None => Some(rail_toward(toward)),
            };
            if let Some(d) = new {
                self.set_rail_dir(n, d);
            }
        }
    }

    fn set_rail_dir(&mut self, pos: (i32, i32, i32), dir: i32) {
        let Some(d) = self.data.clone() else { return };
        let state = self.world.get(pos.0, pos.1, pos.2);
        if let Some(next) = d
            .with_props(state, &[("rail_direction", crate::data::Prop::Int(dir))])
            .filter(|n| *n != state)
        {
            self.change_block(pos, next);
        }
    }

    fn cart_packet(id: i64, c: &Cart, rider: Option<i64>) -> Vec<u8> {
        let meta = bedrock::mob_metadata(0.98, 0.7, 0, 0, (1 << 48) | (1 << 49));
        bedrock::add_actor(
            id,
            &format!("minecraft:{}", c.kind.item()),
            (c.pos.0, c.pos.1 + ORIGIN, c.pos.2),
            c.vel,
            c.yaw,
            (6.0, 6.0),
            None,
            rider,
            &meta,
        )
    }

    /// Clic sur un rail avec un wagonnet en main : il y est posé.
    pub(super) fn place_cart(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let held = self.held_name(c);
        let Some(kind) = CartKind::of(&held) else {
            return false;
        };
        let survival = c.mode.takes_damage();
        if self.rail_at(pos).is_none() || self.carts.len() >= MAX_CARTS {
            return true;
        }
        let id = self.next_id;
        self.next_id += 1;
        let at = (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5);
        self.carts.insert(id, kind.new_cart(at, (0.0, 0.0, 0.0)));
        self.carts_dirty = true;
        self.use_one_held(addr, survival);
        self.show_carts();
        true
    }

    pub(super) fn show_carts(&mut self) {
        if self.carts.is_empty() {
            return;
        }
        const VIEW: f32 = 64.0;
        let ids: HashMap<SocketAddr, i64> = self.clients.iter().map(|(a, c)| (*a, c.id)).collect();
        let mut out: Vec<(SocketAddr, u32, Vec<u8>)> = Vec::new();
        for (addr, c) in self
            .clients
            .iter_mut()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame)
        {
            for (id, k) in self.carts.iter() {
                let far = (k.pos.0 - c.pos.0).powi(2) + (k.pos.2 - c.pos.2).powi(2);
                if far < VIEW * VIEW {
                    if c.mobs_seen.insert(*id) {
                        out.push((
                            *addr,
                            bedrock::ID_ADD_ACTOR,
                            Self::cart_packet(*id, k, k.rider.and_then(|r| ids.get(&r).copied())),
                        ));
                    }
                } else if far > (VIEW + 16.0) * (VIEW + 16.0) && c.mobs_seen.remove(id) {
                    out.push((*addr, bedrock::ID_REMOVE_ACTOR, bedrock::remove_actor(*id)));
                }
            }
        }
        for (addr, packet, body) in out {
            self.send(&addr, packet, &body);
        }
    }

    /// Clic droit sur un wagonnet : le joueur y monte s'il est libre. Vrai si c'en était un.
    pub(super) fn mount_cart(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let Some(k) = self.carts.get(&id) else {
            return false;
        };
        let Some((player, near, free, sneaking)) = self.clients.get(addr).map(|c| {
            (
                c.id,
                (c.pos.0 - k.pos.0).powi(2) + (c.pos.2 - k.pos.2).powi(2) < 6.0 * 6.0,
                c.riding.is_none() && c.dead.is_none(),
                c.sneaking,
            )
        }) else {
            return true;
        };
        if k.rider.is_some() || k.kind != CartKind::Plain || !near || !free || sneaking {
            return true;
        }
        if let Some(k) = self.carts.get_mut(&id) {
            k.rider = Some(*addr);
        }
        if let Some(c) = self.clients.get_mut(addr) {
            c.riding = Some(id);
            c.fall_peak = None;
        }
        let link = bedrock::set_actor_link(id, player, bedrock::LINK_RIDER, false);
        self.send_to_viewers(id, bedrock::ID_SET_ACTOR_LINK, &link);
        self.rider_data(addr, Some(SEAT));
        true
    }

    /// Clic droit sur un wagonnet à coffre ou à entonnoir : son contenu s'ouvre. Vrai si
    /// c'en était un.
    pub(super) fn open_cart(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let Some(k) = self.carts.get(&id).filter(|k| k.kind.slots() > 0) else {
            return false;
        };
        let (kind, mut items, at) = (k.kind, k.items.clone(), k.pos);
        let Some(c) = self.clients.get(addr) else {
            return true;
        };
        let near = (c.pos.0 - at.0).powi(2) + (c.pos.2 - at.2).powi(2) < 6.0 * 6.0;
        if !near || c.inv.open_window != 0 || c.dead.is_some() {
            return true;
        }
        for s in items.iter_mut().filter(|s| !s.is_empty()) {
            self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
                1_000_000_000
            } else {
                self.tile_net_id + 1
            };
            s.net_id = self.tile_net_id;
        }
        if let Some(k) = self.carts.get_mut(&id) {
            k.items = items.clone();
        }
        const WINDOW: u8 = 2;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = WINDOW;
            c.inv.block_cart = Some(id);
            c.inv.block_is_furnace = false;
            c.inv.block_is_brewing = false;
            c.inv.block_is_crafter = false;
            c.inv.block.slots = items.clone();
        }
        // (écran de coffre ou d'entonnoir, rattaché à l'entité)
        let screen = if kind == CartKind::Hopper { 8 } else { 0 };
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_entity(WINDOW, screen, id),
        );
        self.send_block_content(addr, &items);
        true
    }

    /// Le wagonnet de stockage dont les roues sont dans le bloc `pos`.
    pub(super) fn storage_cart_at(&self, pos: (i32, i32, i32)) -> Option<i64> {
        self.carts
            .iter()
            .filter(|(_, k)| k.kind.slots() > 0)
            .find(|(_, k)| {
                (
                    k.pos.0.floor() as i32,
                    k.pos.1.floor() as i32,
                    k.pos.2.floor() as i32,
                ) == pos
            })
            .map(|(id, _)| *id)
    }

    /// Glisse un objet de `stack` dans un wagonnet de stockage.
    pub(super) fn cart_insert(&mut self, id: i64, stack: inventory::ItemStack) -> bool {
        self.tile_net_id = if self.tile_net_id >= i32::MAX - 1 {
            1_000_000_000
        } else {
            self.tile_net_id + 1
        };
        let net = self.tile_net_id;
        let Some(k) = self.carts.get_mut(&id) else {
            return false;
        };
        let max = crate::item::max_stack_of(stack.id);
        let slot = k
            .items
            .iter()
            .position(|s| !s.is_empty() && s.same_kind(&stack) && s.count < max)
            .or_else(|| k.items.iter().position(|s| s.is_empty()));
        let Some(i) = slot else { return false };
        if k.items[i].is_empty() {
            k.items[i] = inventory::ItemStack {
                count: 1,
                net_id: net,
                ..stack
            };
        } else {
            k.items[i].count += 1;
        }
        self.carts_dirty = true;
        true
    }

    /// Retire d'un wagonnet de stockage un objet de sa première pile.
    pub(super) fn cart_take(&mut self, id: i64) -> Option<inventory::ItemStack> {
        let k = self.carts.get_mut(&id)?;
        let i = k.items.iter().position(|s| !s.is_empty())?;
        let one = inventory::ItemStack {
            count: 1,
            ..k.items[i]
        };
        k.items[i].count -= 1;
        if k.items[i].count == 0 {
            k.items[i] = inventory::ItemStack::EMPTY;
        }
        self.carts_dirty = true;
        Some(one)
    }

    /// Ceux qui regardent le contenu d'un wagonnet le voient changer.
    pub(super) fn cart_viewers_refresh(&mut self, id: i64) {
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.inv.block_cart == Some(id))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            if self.load_block_view(&v) {
                let slots = self
                    .clients
                    .get(&v)
                    .map(|c| c.inv.block.slots.clone())
                    .unwrap_or_default();
                self.send_block_content(&v, &slots);
            }
        }
    }

    /// Le wagonnet à entonnoir (tous les 4 ticks) : il tire un objet du conteneur au-dessus,
    /// ou avale un objet tombé près de lui. Un rail déclencheur alimenté l'arrête.
    fn hopper_cart(&mut self, id: i64, locked: bool) {
        if locked || !self.tick.is_multiple_of(4) {
            return;
        }
        let Some(k) = self.carts.get(&id).filter(|k| k.kind == CartKind::Hopper) else {
            return;
        };
        let at = k.pos;
        let above = (
            at.0.floor() as i32,
            at.1.floor() as i32 + 1,
            at.2.floor() as i32,
        );
        let mut moved = false;
        if let Some((slot, stack)) = self.hopper_source(above) {
            if self.cart_insert(id, stack) {
                self.take_from(above, slot);
                moved = true;
            }
        } else {
            let lying = self
                .ground
                .iter()
                .find(|(_, g)| {
                    (g.body.pos.0 - at.0).abs() < 1.0
                        && (g.body.pos.2 - at.2).abs() < 1.0
                        && (g.body.pos.1 - at.1).abs() < 1.0
                })
                .map(|(id, g)| (*id, g.item, g.meta, g.damage, g.ench, g.label));
            if let Some((gid, item, meta, damage, ench, label)) = lying {
                let mut stack = inventory::ItemStack::new(item, 1, 0);
                (stack.meta, stack.damage, stack.ench, stack.label) = (meta, damage, ench, label);
                if self.cart_insert(id, stack) {
                    moved = true;
                    let left = self.ground.get_mut(&gid).map(|g| {
                        g.count -= 1;
                        g.count
                    });
                    if left == Some(0) {
                        self.remove_ground_item(gid, None);
                    }
                }
            }
        }
        if moved {
            self.cart_viewers_refresh(id);
        }
    }

    pub(super) fn cart_seat(&self, id: i64) -> Option<((f32, f32, f32), (f32, f32, f32))> {
        self.carts
            .get(&id)
            .map(|k| (SEAT, (k.pos.0, k.pos.1 + ORIGIN, k.pos.2)))
    }

    /// Son passager descend. Vrai si c'était un wagonnet.
    pub(super) fn release_cart(&mut self, id: i64, player: i64) -> bool {
        let Some(k) = self.carts.get_mut(&id) else {
            return false;
        };
        k.rider = None;
        let link = bedrock::set_actor_link(id, player, bedrock::LINK_REMOVE, false);
        self.send_to_viewers(id, bedrock::ID_SET_ACTOR_LINK, &link);
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.visible.contains(&player))
            .map(|(a, _)| *a)
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_SET_ACTOR_LINK, &link);
        }
        true
    }

    /// Un joueur frappe un wagonnet. Vrai si c'en était un.
    pub(super) fn hit_cart(&mut self, addr: &SocketAddr, id: i64) -> bool {
        let tick = self.tick;
        let Some(creative) = self.clients.get(addr).map(|c| c.mode == GameMode::Creative) else {
            return false;
        };
        let Some(k) = self.carts.get_mut(&id) else {
            return false;
        };
        if tick.saturating_sub(k.hit_tick) > FORGET {
            k.hits = 0;
        }
        if k.hit_tick == tick && k.hits > 0 {
            return true;
        }
        k.hits += 1;
        k.hit_tick = tick;
        if !creative && k.hits < HITS {
            self.send_to_viewers(
                id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
            );
            return true;
        }
        self.remove_cart(id, !creative);
        true
    }

    fn remove_cart(&mut self, id: i64, drop: bool) {
        if let Some(r) = self.carts.get(&id).and_then(|k| k.rider) {
            self.dismount(&r);
        }
        let Some(k) = self.carts.remove(&id) else {
            return;
        };
        self.carts_dirty = true;
        let viewers: Vec<SocketAddr> = self
            .clients
            .iter_mut()
            .filter_map(|(a, c)| c.mobs_seen.remove(&id).then_some(*a))
            .collect();
        for v in viewers {
            self.send(&v, bedrock::ID_REMOVE_ACTOR, &bedrock::remove_actor(id));
        }
        // (ceux qui regardaient son contenu : écran fermé)
        let watching: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.inv.block_cart == Some(id))
            .map(|(a, _)| *a)
            .collect();
        for w in watching {
            self.force_close(&w);
        }
        let at = (k.pos.0, k.pos.1 + 0.3, k.pos.2);
        // Ce qu'il porte tombe, même cassé en créatif (comme un coffre)
        for s in k.items.iter().filter(|s| !s.is_empty()) {
            self.drop_stack(at, (0.0, 0.2, 0.0), *s, 10);
        }
        // (règle doEntityDrops : l'objet lui-même)
        if drop && self.rule_on("doEntityDrops") {
            if let Some(item) = self.item_id(k.kind.item()) {
                self.drop_stack(
                    at,
                    (0.0, 0.2, 0.0),
                    inventory::ItemStack::new(item, 1, 0),
                    10,
                );
            }
        }
    }

    /// Chaque tick : les wagonnets roulent.
    pub(super) fn carts_tick(&mut self) {
        if self.carts.is_empty() {
            return;
        }
        if self.tick % 10 == 6 {
            self.show_carts();
        }
        let ids: Vec<i64> = self.carts.keys().copied().collect();
        let mut lost = Vec::new();
        let mut eject = Vec::new();
        let mut prime = Vec::new();
        let mut blast = Vec::new();
        let mut hoppers = Vec::new();
        for id in ids {
            if let Some(k) = self
                .carts
                .get(&id)
                .filter(|k| k.fuse.map(|f| self.tick >= f).unwrap_or(false))
            {
                blast.push((id, k.pos));
                continue;
            }
            // (un passager parti sans descendre)
            let gone = self
                .carts
                .get(&id)
                .and_then(|k| k.rider)
                .filter(|r| {
                    self.clients
                        .get(r)
                        .map(|c| c.riding != Some(id))
                        .unwrap_or(true)
                })
                .is_some();
            if gone {
                if let Some(k) = self.carts.get_mut(&id) {
                    k.rider = None;
                }
            }
            let Some(k) = self.carts.get(&id).cloned() else {
                continue;
            };
            let (x, z) = (k.pos.0.floor() as i32, k.pos.2.floor() as i32);
            if !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            if k.pos.1 < crate::world::MIN_Y as f32 - 8.0 {
                lost.push(id);
                continue;
            }
            let (mut pos, mut vel) = (k.pos, k.vel);
            // Les joueurs à pied qui le touchent le poussent
            for (a, c) in self.clients.iter() {
                if Some(*a) == k.rider || c.riding.is_some() || c.dead.is_some() || !c.joined {
                    continue;
                }
                let (dx, dy, dz) = (
                    pos.0 - c.pos.0,
                    pos.1 - (c.pos.1 - crate::player::EYE_HEIGHT),
                    pos.2 - c.pos.2,
                );
                let d2 = dx * dx + dz * dz;
                if d2 < 1.0 && d2 > 1e-4 && dy.abs() < 1.0 {
                    let d = d2.sqrt();
                    vel.0 += dx / d * 0.05;
                    vel.2 += dz / d * 0.05;
                }
            }
            let y = pos.1.floor() as i32;
            let cell = if self.rail_at((x, y, z)).is_some() {
                Some((x, y, z))
            } else if pos.1 - y as f32 <= 0.01 && self.rail_at((x, y - 1, z)).is_some() {
                Some((x, y - 1, z))
            } else {
                None
            };
            match cell.and_then(|c| self.rail_at(c).map(|r| (c, r))) {
                Some((at, (dir, name))) => {
                    let [e0, e1] = rail_exits(dir);
                    let centre = (at.0 as f32 + 0.5, at.2 as f32 + 0.5);
                    let a = (centre.0 + e0.0 as f32 * 0.5, centre.1 + e0.2 as f32 * 0.5);
                    let b = (centre.0 + e1.0 as f32 * 0.5, centre.1 + e1.2 as f32 * 0.5);
                    let (tx, tz) = (b.0 - a.0, b.1 - a.1);
                    let len = (tx * tx + tz * tz).sqrt();
                    let (ux, uz) = (tx / len, tz / len);
                    // La vitesse suit la voie
                    let mut speed = vel.0 * ux + vel.2 * uz;
                    let along = (vel.0 * vel.0 + vel.2 * vel.2).sqrt().min(2.0);
                    speed = if speed < 0.0 { -along } else { along };
                    // Pente : il descend de lui-même
                    if e0.1 != e1.1 {
                        speed += if e1.1 > e0.1 { -SLOPE } else { SLOPE };
                    }
                    // Rails de propulsion et déclencheur
                    let powered = self.rail_powered(at);
                    if k.kind == CartKind::Hopper {
                        hoppers.push((id, name == "activator_rail" && powered));
                    }
                    match name.as_str() {
                        "golden_rail" if powered => {
                            if speed.abs() > 0.01 {
                                speed += BOOST * speed.signum();
                            } else {
                                // à l'arrêt contre un mur : il part de l'autre côté
                                let blocked = |e: (i32, i32, i32)| {
                                    !self.mob_free(at.0 + e.0, at.1, at.2 + e.2)
                                };
                                if blocked(e0) {
                                    speed = 0.02;
                                } else if blocked(e1) {
                                    speed = -0.02;
                                }
                            }
                        }
                        "golden_rail" => {
                            speed = if speed.abs() < 0.03 { 0.0 } else { speed * 0.5 };
                        }
                        "activator_rail" if powered => {
                            if let Some(r) = k.rider {
                                eject.push(r);
                            }
                            // (le wagonnet à TNT s'amorce : 4 secondes)
                            if k.kind == CartKind::Tnt && k.fuse.is_none() {
                                prime.push(id);
                            }
                        }
                        _ => {}
                    }
                    speed *= if k.rider.is_some() { 0.997 } else { 0.96 };
                    speed = speed.clamp(-MAX_SPEED, MAX_SPEED);
                    if speed.abs() < 0.001 {
                        speed = 0.0;
                    }
                    // Sur la ligne de la voie
                    let t =
                        (((pos.0 - a.0) * tx + (pos.2 - a.1) * tz) / (len * len)).clamp(0.0, 1.0);
                    let (px, pz) = (a.0 + tx * t + ux * speed, a.1 + tz * t + uz * speed);
                    // (contre un bloc plein, il s'arrête)
                    let (nx, nz) = (px.floor() as i32, pz.floor() as i32);
                    let next_free = (nx, nz) == (at.0, at.2)
                        || self.rail_at((nx, at.1, nz)).is_some()
                        || self.rail_at((nx, at.1 + 1, nz)).is_some()
                        || self.rail_at((nx, at.1 - 1, nz)).is_some()
                        || self.mob_free(nx, at.1, nz);
                    if next_free {
                        pos.0 = px;
                        pos.2 = pz;
                    } else {
                        speed = 0.0;
                        pos.0 = a.0 + tx * t;
                        pos.2 = a.1 + tz * t;
                    }
                    // Hauteur : celle de la voie à cet endroit
                    let t2 =
                        (((pos.0 - a.0) * tx + (pos.2 - a.1) * tz) / (len * len)).clamp(0.0, 1.0);
                    pos.1 = at.1 as f32 + e0.1 as f32 + (e1.1 - e0.1) as f32 * t2;
                    vel = (ux * speed, 0.0, uz * speed);
                }
                None => {
                    // Hors des rails : il tombe, et glisse en freinant au sol
                    let below = (pos.1 - 0.05).floor() as i32;
                    let grounded =
                        !crate::world::World::in_bounds(below) || !self.mob_free(x, below, z);
                    if grounded && vel.1 <= 0.0 {
                        vel.1 = 0.0;
                        vel.0 *= 0.5;
                        vel.2 *= 0.5;
                    } else {
                        vel.1 = (vel.1 - 0.04).max(-2.0);
                        vel.0 *= 0.95;
                        vel.2 *= 0.95;
                    }
                    let (nx, nz) = (
                        (pos.0 + vel.0).floor() as i32,
                        (pos.2 + vel.2).floor() as i32,
                    );
                    if self.mob_free(nx, pos.1.floor() as i32, nz) {
                        pos.0 += vel.0;
                        pos.2 += vel.2;
                    } else {
                        vel.0 = 0.0;
                        vel.2 = 0.0;
                    }
                    let ny = pos.1 + vel.1;
                    if vel.1 < 0.0
                        && !self.mob_free(
                            pos.0.floor() as i32,
                            ny.floor() as i32,
                            pos.2.floor() as i32,
                        )
                    {
                        pos.1 = ny.floor() + 1.0;
                        vel.1 = 0.0;
                    } else {
                        pos.1 = ny;
                    }
                    if vel.0.abs() < 0.001 && vel.2.abs() < 0.001 {
                        vel.0 = 0.0;
                        vel.2 = 0.0;
                    }
                }
            }
            let Some(k) = self.carts.get_mut(&id) else {
                continue;
            };
            k.pos = pos;
            k.vel = vel;
            if vel.0.abs() + vel.2.abs() > 0.001 {
                k.yaw = vel.2.atan2(vel.0).to_degrees().rem_euclid(360.0);
            }
            let moved = (k.pos.0 - k.sent.0).abs()
                + (k.pos.1 - k.sent.1).abs()
                + (k.pos.2 - k.sent.2).abs()
                > 0.005;
            if !moved {
                continue;
            }
            k.sent = k.pos;
            self.carts_dirty = true;
            let packet = bedrock::move_actor_absolute(
                id,
                (pos.0, pos.1 + ORIGIN, pos.2),
                0.0,
                k.yaw,
                k.yaw,
                vel.1 == 0.0,
            );
            self.send_to_viewers(id, bedrock::ID_MOVE_ACTOR_ABSOLUTE, &packet);
        }
        for (id, locked) in hoppers {
            self.hopper_cart(id, locked);
        }
        for r in eject {
            self.dismount(&r);
        }
        let tick = self.tick;
        for id in prime {
            if let Some(k) = self.carts.get_mut(&id) {
                k.fuse = Some(tick + 80);
                let at = k.pos;
                // (il clignote, comme une TNT amorcée)
                self.send_to_viewers(
                    id,
                    bedrock::ID_SET_ACTOR_DATA,
                    &bedrock::set_actor_data(
                        id,
                        &[(0, bedrock::Meta::Long((1 << 10) | (1 << 48) | (1 << 49)))],
                    ),
                );
                self.send_near(
                    at,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("fuse", at, "", false, -1),
                );
            }
        }
        for (id, at) in blast {
            self.remove_cart(id, false);
            self.explode((at.0, at.1 + 0.5, at.2), 4.0, None, "death.explosion");
        }
        for id in lost {
            self.remove_cart(id, false);
        }
    }

    /// Les wagonnets du monde, dans `carts.txt` : « x y z vx vz [sorte] » par ligne, puis
    /// « ; » et chaque case d'un wagonnet de stockage.
    pub(super) fn save_carts(&mut self) {
        if !std::mem::take(&mut self.carts_dirty) {
            return;
        }
        let mut text = String::new();
        for k in self.carts.values() {
            text.push_str(
                format!(
                    "{} {} {} {} {} {}",
                    k.pos.0,
                    k.pos.1,
                    k.pos.2,
                    k.vel.0,
                    k.vel.2,
                    k.kind.word()
                )
                .trim_end(),
            );
            for s in &k.items {
                text.push_str(" ; ");
                text.push_str(&self.stack_text(s));
            }
            text.push('\n');
        }
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("carts.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_carts(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("carts.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(MAX_CARTS) {
            let mut parts = line.split(" ; ");
            let Some(mut k) = parts.next().and_then(parse_cart) else {
                continue;
            };
            for (i, p) in parts.take(k.items.len()).enumerate() {
                k.items[i] = self.stack_parse(p);
            }
            let id = self.next_id;
            self.next_id += 1;
            self.carts.insert(id, k);
        }
    }
}

fn parse_cart(line: &str) -> Option<Cart> {
    // (sixième mot : la sorte, « tnt », « chest » ou « hopper » ; aucun pour le simple)
    let words: Vec<&str> = line.split_whitespace().collect();
    let kind = match words.get(5).copied() {
        None => CartKind::Plain,
        Some(w) => CartKind::ALL.into_iter().find(|k| k.word() == w)?,
    };
    let n: Vec<f32> = words
        .iter()
        .take(5)
        .map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect::<Option<_>>()?;
    let [x, y, z, vx, vz] = n[..] else {
        return None;
    };
    let mut k = kind.new_cart(
        (x, y, z),
        (
            vx.clamp(-MAX_SPEED, MAX_SPEED),
            0.0,
            vz.clamp(-MAX_SPEED, MAX_SPEED),
        ),
    );
    k.sent = (f32::MAX, 0.0, 0.0);
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_shapes_join_their_sides() {
        // Chaque forme relie ses deux sorties, et ses sorties redonnent la forme
        for d in 0..10 {
            let [a, b] = rail_exits(d);
            assert_eq!(rail_shape(a, b, true), Some(d));
            assert_eq!(rail_shape(b, a, true), Some(d));
        }
        // Pas de virage pour les rails spéciaux
        assert_eq!(rail_shape((0, 0, 1), (1, 0, 0), false), None);
        assert_eq!(rail_shape((0, 0, 1), (1, 0, 0), true), Some(6));
        // Vers un seul voisin : droit, et montant s'il est plus haut
        assert_eq!(rail_toward((1, 0, 0)), 1);
        assert_eq!(rail_toward((0, 0, -1)), 0);
        assert_eq!(rail_toward((1, 1, 0)), 2);
        assert_eq!(rail_toward((0, 1, 1)), 5);
        assert!(parse_cart("1.5 64 2.5 0.1 0").is_some() && parse_cart("1 2 3").is_none());
        assert_eq!(
            parse_cart("1.5 64 2.5 0.1 0 tnt").unwrap().kind,
            CartKind::Tnt
        );
        assert_eq!(
            parse_cart("1.5 64 2.5 0.1 0").unwrap().kind,
            CartKind::Plain
        );
        assert_eq!(
            parse_cart("1.5 64 2.5 0.1 0 chest").unwrap().items.len(),
            27
        );
        assert_eq!(
            parse_cart("1.5 64 2.5 0.1 0 hopper").unwrap().items.len(),
            5
        );
        assert!(parse_cart("1.5 64 2.5 0.1 0 boat").is_none());
    }
}
