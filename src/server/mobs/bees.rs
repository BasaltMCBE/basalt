//! Les abeilles et leurs ruches.
//!
//! Comme dans le jeu :
//! - une abeille adopte une ruche ou un nid à 20 blocs (trois abeilles au plus par ruche) ;
//! - le jour, elle butine une fleur des environs, puis rentre chargée de nectar ; en chemin,
//!   elle fait pousser les cultures qu'elle survole (dix au plus par voyage) ;
//! - la nuit et sous la pluie, elle rentre ; elle ressort au matin, ou au bout de deux minutes
//!   (une demi-minute sans nectar) ;
//! - chaque abeille qui ressort après avoir rapporté du nectar remplit la ruche d'un cran
//!   (`honey_level`, de 0 à 5) ;
//! - ruche pleine : les cisailles donnent trois rayons de miel, un flacon vide une fiole de
//!   miel. Sans feu de camp en dessous (5 blocs au plus), les abeilles sortent fâchées contre
//!   le joueur ; casser une ruche habitée les fâche aussi.

use super::*;
use crate::tile::HIVE_ROOM;

/// Distance à laquelle une abeille cherche une ruche
const HIVE_RANGE: i32 = 20;
/// Ticks passés sur une fleur pour en tirer le nectar
const POLLEN_TICKS: u32 = 400;
/// Ticks dans la ruche : avec du nectar, sans
const STAY_NECTAR: u32 = 2_400;
const STAY_EMPTY: u32 = 600;
/// Cultures qu'une abeille peut faire pousser par voyage
const CROPS_PER_TRIP: u8 = 10;

/// Le côté d'une ruche par où les abeilles entrent et sortent, d'après `direction`
/// (0 sud, 1 ouest, 2 nord, 3 est).
pub(in crate::server) fn hive_front(direction: i32) -> (i32, i32) {
    match direction {
        1 => (-1, 0),
        2 => (0, -1),
        3 => (1, 0),
        _ => (0, 1),
    }
}

/// Culture qu'une abeille peut faire pousser, et son stade le plus avancé.
fn pollinated(short: &str) -> Option<i32> {
    match short {
        "wheat" | "carrots" | "potatoes" | "beetroot" | "melon_stem" | "pumpkin_stem" => Some(7),
        "sweet_berry_bush" => Some(3),
        _ => None,
    }
}

impl Server {
    fn is_hive_block(&self, state: u32) -> bool {
        self.block_is(state, &["beehive", "bee_nest"])
    }

    /// Centre de la case devant la ruche, où l'abeille entre et sort.
    fn hive_door(&self, hive: (i32, i32, i32)) -> (f32, f32, f32) {
        let state = self.world.get(hive.0, hive.1, hive.2);
        let dir = match self.data.as_ref().and_then(|d| d.prop(state, "direction")) {
            Some(Prop::Int(d)) => d,
            _ => 0,
        };
        let (dx, dz) = hive_front(dir);
        (
            hive.0 as f32 + 0.5 + dx as f32,
            hive.1 as f32 + 0.2,
            hive.2 as f32 + 0.5 + dz as f32,
        )
    }

    /// Abeilles déjà dans cette ruche, plus celles qui l'ont adoptée et volent dehors.
    fn hive_load(&self, hive: (i32, i32, i32)) -> usize {
        let inside = self
            .world
            .tiles
            .get(hive)
            .and_then(|t| t.bees().map(|b| b.len()))
            .unwrap_or(0);
        let outside = self
            .mobs
            .values()
            .filter(|m| m.species == Species::Bee && m.dead.is_none() && m.station == Some(hive))
            .count();
        inside + outside
    }

    /// Ruche ou nid libre le plus proche (20 blocs).
    fn find_hive(&self, pos: (f32, f32, f32)) -> Option<(i32, i32, i32)> {
        let (bx, by, bz) = (
            pos.0.floor() as i32,
            pos.1.floor() as i32,
            pos.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dy in -8..=8 {
            let y = by + dy;
            if !crate::world::World::in_bounds(y) {
                continue;
            }
            for dx in -HIVE_RANGE..=HIVE_RANGE {
                for dz in -HIVE_RANGE..=HIVE_RANGE {
                    let Some(state) = self.world.get_loaded(bx + dx, y, bz + dz) else {
                        continue;
                    };
                    if state == self.world.air || !self.is_hive_block(state) {
                        continue;
                    }
                    let d = dx * dx + dy * dy + dz * dz;
                    if best.map(|(_, bd)| d < bd).unwrap_or(true)
                        && self.hive_load((bx + dx, y, bz + dz)) < HIVE_ROOM
                    {
                        best = Some(((bx + dx, y, bz + dz), d));
                    }
                }
            }
        }
        best.map(|(p, _)| p)
    }

    /// Une fleur que l'abeille aime, près d'elle (quelques essais au hasard).
    fn find_flower(&mut self, pos: (f32, f32, f32)) -> Option<(i32, i32, i32)> {
        let (bx, by, bz) = (
            pos.0.floor() as i32,
            pos.1.floor() as i32,
            pos.2.floor() as i32,
        );
        for _ in 0..48 {
            let (dx, dy, dz) = (
                self.mob_rng.below(21) as i32 - 10,
                self.mob_rng.below(9) as i32 - 6,
                self.mob_rng.below(21) as i32 - 10,
            );
            let p = (bx + dx, by + dy, bz + dz);
            if !crate::world::World::in_bounds(p.1) {
                continue;
            }
            let Some(state) = self.world.get_loaded(p.0, p.1, p.2) else {
                continue;
            };
            if state != self.world.air && self.block_is(state, &BEE_FLOWERS) {
                return Some(p);
            }
        }
        None
    }

    /// La journée d'une abeille. Vrai si elle a un but (ruche, fleur) : sa route est fixée
    /// dans `target` et `anchor_y`.
    pub(super) fn bee_mind(&mut self, m: &mut Mob) -> bool {
        if m.angry.is_some() || m.attack.is_some() {
            return false;
        }
        let tick = self.tick;
        let slot = m.id.rem_euclid(400) as u64;
        // Sa ruche : toujours là ? Sinon, en chercher une de temps en temps
        if let Some(h) = m.station {
            let here = self
                .world
                .get_loaded(h.0, h.1, h.2)
                .map(|s| self.is_hive_block(s));
            if here == Some(false) {
                m.station = None;
            }
        }
        m.bee_rest = m.bee_rest.saturating_sub(1);
        let time = self.world_time().rem_euclid(24_000);
        let night = (12_500..23_500).contains(&time);
        let rain = self.weather.sky.rains();
        // (sans abri quand il faut rentrer, elle cherche plus souvent)
        let every = if m.nectar || night || rain { 20 } else { 100 };
        if m.station.is_none() && tick % every == slot % every {
            m.station = self.find_hive(m.pos);
        }
        // Rentrer : chargée de nectar, la nuit, sous la pluie
        if m.nectar || night || rain {
            m.flower = None;
            m.pollen = 0;
            let Some(hive) = m.station else { return false };
            let door = self.hive_door(hive);
            m.target = Some((door.0, door.2));
            m.anchor_y = door.1 + 0.3;
            let d2 = (m.pos.0 - door.0).powi(2)
                + (m.pos.1 - door.1).powi(2)
                + (m.pos.2 - door.2).powi(2);
            if d2 < 1.2 * 1.2 {
                self.bees_home.push((m.id, hive, m.nectar));
                return true;
            }
            // En chemin, elle fait pousser les cultures qu'elle survole
            if m.nectar && m.crops > 0 && self.mob_rng.below(30) == 0 {
                let (bx, by, bz) = (
                    m.pos.0.floor() as i32,
                    m.pos.1.floor() as i32,
                    m.pos.2.floor() as i32,
                );
                if let Some(d) = self.data.clone() {
                    for y in (by - 2..=by).rev() {
                        let Some(state) = self.world.get_loaded(bx, y, bz) else {
                            break;
                        };
                        let Some(name) = d.block_name(state) else {
                            continue;
                        };
                        let Some(top) = pollinated(name.trim_start_matches("minecraft:")) else {
                            continue;
                        };
                        if let Some(Prop::Int(g)) = d.prop(state, "growth") {
                            if g < top {
                                if let Some(next) =
                                    d.with_props(state, &[("growth", Prop::Int(g + 1))])
                                {
                                    if self.grow_to((bx, y, bz), next) {
                                        m.crops -= 1;
                                    }
                                }
                            }
                        }
                        break;
                    }
                }
            }
            return true;
        }
        // Butiner : une fleur près d'ici, après un temps de repos à la sortie de la ruche
        if let Some(f) = m.flower {
            // (en quête de nectar, elle bourdonne de temps en temps : « ambient.pollinate »,
            // toutes les 2 à 5 secondes dans les fiches du jeu)
            if self.mob_rng.below(70) == 0 {
                self.bee_sound("ambient.pollinate", m);
            }
            if tick % 20 == slot % 20 {
                let still = self
                    .world
                    .get_loaded(f.0, f.1, f.2)
                    .map(|s| self.block_is(s, &BEE_FLOWERS))
                    .unwrap_or(false);
                if !still {
                    m.flower = None;
                    m.pollen = 0;
                    return false;
                }
            }
            let spot = (f.0 as f32 + 0.5, f.1 as f32 + 0.6, f.2 as f32 + 0.5);
            m.target = Some((spot.0, spot.2));
            m.anchor_y = spot.1;
            let d2 = (m.pos.0 - spot.0).powi(2)
                + (m.pos.1 - spot.1).powi(2)
                + (m.pos.2 - spot.2).powi(2);
            if d2 < 0.9 * 0.9 {
                m.pollen += 1;
                if m.pollen >= POLLEN_TICKS {
                    m.nectar = true;
                    m.crops = CROPS_PER_TRIP;
                    m.flower = None;
                    m.pollen = 0;
                    m.refresh = true;
                }
            }
            return true;
        }
        if m.bee_rest == 0 && tick % 40 == slot % 40 {
            m.flower = self.find_flower(m.pos);
            if m.flower.is_none() {
                m.bee_rest = 200;
            }
        }
        false
    }

    /// Chaque tick : les abeilles arrivées à leur porte entrent dans la ruche ; une fois par
    /// seconde, celles dont le temps est passé ressortent (le jour, sans pluie).
    pub(in crate::server) fn hives_tick(&mut self) {
        for (id, hive, nectar) in std::mem::take(&mut self.bees_home) {
            if !self.mobs.contains_key(&id) {
                continue;
            }
            let state = self.world.get(hive.0, hive.1, hive.2);
            if !self.is_hive_block(state) {
                continue;
            }
            if self.world.tiles.get(hive).is_none() {
                if let Some(t) = crate::tile::create(crate::block::TileType::Beehive) {
                    self.world.tiles.insert(hive, t);
                }
            }
            let Some(bees) = self.world.tiles.get_mut(hive).and_then(|t| t.bees_mut()) else {
                continue;
            };
            if bees.len() >= HIVE_ROOM {
                continue;
            }
            bees.push((if nectar { STAY_NECTAR } else { STAY_EMPTY }, nectar));
            self.world.tiles.dirty = true;
            self.remove_mob(id);
            self.hive_sound(hive, "block.beehive.enter");
        }
        // Une ruche habitée bourdonne doucement de temps en temps
        if self.tick % 40 == 23 {
            let busy: Vec<(i32, i32, i32)> = self
                .world
                .tiles
                .positions()
                .into_iter()
                .filter(|p| {
                    self.world
                        .tiles
                        .get(*p)
                        .and_then(|t| t.bees())
                        .map(|b| !b.is_empty())
                        .unwrap_or(false)
                })
                .collect();
            for hive in busy {
                if self.mob_rng.below(3) == 0 {
                    self.hive_sound(hive, "block.beehive.work");
                }
            }
        }
        if self.tick % 20 != 11 {
            return;
        }
        let time = self.world_time().rem_euclid(24_000);
        if (12_500..23_500).contains(&time) || self.weather.sky.rains() {
            return;
        }
        let ready: Vec<(i32, i32, i32)> = self
            .world
            .tiles
            .positions()
            .into_iter()
            .filter(|p| {
                self.world
                    .tiles
                    .get(*p)
                    .and_then(|t| t.bees())
                    .map(|b| b.iter().any(|(t, _)| *t == 0))
                    .unwrap_or(false)
            })
            .collect();
        for hive in ready {
            self.release_bees(hive, None, false);
        }
    }

    /// Fait sortir les abeilles d'une ruche : celles dont le temps est passé, ou toutes
    /// (`all`). `angry` : fâchées contre ce joueur.
    pub(in crate::server) fn release_bees(
        &mut self,
        hive: (i32, i32, i32),
        angry: Option<SocketAddr>,
        all: bool,
    ) {
        let Some(bees) = self.world.tiles.get_mut(hive).and_then(|t| t.bees_mut()) else {
            return;
        };
        let (out, stay): (Vec<(u32, bool)>, Vec<(u32, bool)>) =
            bees.drain(..).partition(|(t, _)| all || *t == 0);
        *bees = stay;
        if out.is_empty() {
            return;
        }
        self.world.tiles.dirty = true;
        let state = self.world.get(hive.0, hive.1, hive.2);
        let door = self.hive_door(hive);
        let blocked = !self.mob_free(
            door.0.floor() as i32,
            door.1.floor() as i32,
            door.2.floor() as i32,
        );
        // (porte bouchée : elles attendent, sauf si on les chasse)
        if blocked && angry.is_none() && !all {
            if let Some(bees) = self.world.tiles.get_mut(hive).and_then(|t| t.bees_mut()) {
                bees.extend(out.iter().map(|(_, n)| (200, *n)));
            }
            return;
        }
        let at = if blocked {
            (
                hive.0 as f32 + 0.5,
                hive.1 as f32 + 1.1,
                hive.2 as f32 + 0.5,
            )
        } else {
            door
        };
        let mut honey = 0;
        self.hive_sound(hive, "block.beehive.exit");
        for (_, nectar) in out {
            if self.mobs.len() >= MAX_MOBS {
                break;
            }
            honey += nectar as i32;
            let id = self.add_mob(Species::Bee, at);
            if let Some(m) = self.mobs.get_mut(&id) {
                m.station = Some(hive);
                m.bee_rest = 100 + self.mob_rng.below(200);
                if let Some(a) = angry {
                    m.attack = Some(Prey::Player(a));
                }
            }
        }
        // Chaque abeille qui rapportait du nectar remplit la ruche d'un cran
        if honey > 0 {
            if let Some(d) = self.data.clone() {
                if let Some(Prop::Int(level)) = d.prop(state, "honey_level") {
                    let next = (level + honey).min(5);
                    if next != level {
                        if let Some(full) = d.with_props(state, &[("honey_level", Prop::Int(next))])
                        {
                            self.change_block(hive, full);
                        }
                    }
                }
            }
        }
    }

    /// Un bruit de ruche (entrée, sortie, bourdonnement, récolte) pour les joueurs proches
    fn hive_sound(&mut self, hive: (i32, i32, i32), sound: &str) {
        if self.refused_extras.contains(&bedrock::ID_LEVEL_SOUND_EVENT) {
            return;
        }
        let at = (
            hive.0 as f32 + 0.5,
            hive.1 as f32 + 0.5,
            hive.2 as f32 + 0.5,
        );
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound(sound, at, "", false, -1),
        );
    }

    /// Un bruit de l'abeille elle-même (sortie de la liste des créatures pendant son tick)
    fn bee_sound(&mut self, sound: &str, m: &Mob) {
        if self.refused_extras.contains(&bedrock::ID_LEVEL_SOUND_EVENT) {
            return;
        }
        let packet = bedrock::level_sound(sound, m.pos, "minecraft:bee", m.baby(), m.id);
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

    /// Clic sur une ruche pleine avec des cisailles (trois rayons de miel) ou un flacon vide
    /// (une fiole de miel). Vrai si le clic a été traité.
    pub(in crate::server) fn harvest_hive(
        &mut self,
        addr: &SocketAddr,
        hive: (i32, i32, i32),
    ) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let state = self.world.get(hive.0, hive.1, hive.2);
        if !self.is_hive_block(state) || d.prop(state, "honey_level") != Some(Prop::Int(5)) {
            return false;
        }
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let held = self.held_name(c);
        let survival = c.mode.takes_damage();
        let door = self.hive_door(hive);
        match held.as_str() {
            "shears" => {
                self.hive_sound(hive, "block.beehive.shear");
                if let Some(comb) = self.item_id("minecraft:honeycomb") {
                    self.drop_item(
                        (door.0, hive.1 as f32 + 0.6, door.2),
                        (0.0, 0.1, 0.0),
                        comb,
                        3,
                        10,
                    );
                }
                if survival {
                    self.wear_held(addr, crate::item::Usage::Mine);
                }
            }
            "glass_bottle" => {
                let Some(honey) = self.item_id("minecraft:honey_bottle") else {
                    return false;
                };
                if let Some(c) = self.clients.get_mut(addr) {
                    if survival {
                        let slot = c.inv.selected as usize;
                        let mut s = c.inv.main.slots[slot];
                        s.count -= 1;
                        if s.count == 0 {
                            s = inventory::ItemStack::EMPTY;
                        }
                        c.inv.main.slots[slot] = s;
                    }
                }
                // (sac plein : le flacon de miel tombe à ses pieds)
                self.give_or_drop(addr, inventory::ItemStack::new(honey, 1, 0));
            }
            _ => return false,
        }
        if let Some(empty) = d.with_props(state, &[("honey_level", Prop::Int(0))]) {
            self.change_block(hive, empty);
        }
        // Sans feu de camp allumé en dessous, les abeilles se fâchent
        let smoked = (1..=5).any(|dy| {
            let s = self.world.get(hive.0, hive.1 - dy, hive.2);
            self.block_is(s, &["campfire", "soul_campfire"])
                && d.prop(s, "extinguished") != Some(Prop::Int(1))
        });
        if !smoked {
            self.anger_bees(hive, *addr);
        }
        true
    }

    /// Les abeilles d'une ruche se fâchent contre ce joueur : celles qui sont dedans sortent,
    /// celles qui volent autour l'attaquent.
    pub(in crate::server) fn anger_bees(&mut self, hive: (i32, i32, i32), addr: SocketAddr) {
        // (un joueur qui ne prend pas de coups : elles sortent, mais calmes)
        if !self
            .clients
            .get(&addr)
            .map(|c| c.mode.takes_damage())
            .unwrap_or(false)
        {
            self.release_bees(hive, None, true);
            return;
        }
        self.release_bees(hive, Some(addr), true);
        let centre = (
            hive.0 as f32 + 0.5,
            hive.1 as f32 + 0.5,
            hive.2 as f32 + 0.5,
        );
        for m in self.mobs.values_mut() {
            let near = (m.pos.0 - centre.0).powi(2) + (m.pos.2 - centre.2).powi(2) < 16.0 * 16.0;
            if m.species == Species::Bee && m.dead.is_none() && (m.station == Some(hive) || near) {
                m.attack = Some(Prey::Player(addr));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bees_leave_by_the_front_and_grow_crops() {
        assert_eq!(
            [0, 1, 2, 3].map(hive_front),
            [(0, 1), (-1, 0), (0, -1), (1, 0)]
        );
        assert_eq!(
            (
                pollinated("wheat"),
                pollinated("sweet_berry_bush"),
                pollinated("stone")
            ),
            (Some(7), Some(3), None)
        );
    }
}
