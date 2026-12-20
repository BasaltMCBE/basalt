//! Patrouilles et raids d'illageois, comme dans le jeu :
//!
//! - à partir du cinquième jour, une **patrouille** (un capitaine pillard et quelques
//!   pillards) apparaît de temps en temps à 24 à 48 blocs d'un joueur, loin des villages ;
//!   son capitaine lâche une **fiole sinistre** ;
//! - boire la fiole donne le **Mauvais présage** (niveau 1 à 5) ; entrer dans un village avec
//!   ce présage le change en **Présage de raid** pour trente secondes, au bout desquelles le
//!   raid commence là où se tenait le joueur ;
//! - le raid : trois, cinq ou sept vagues (difficulté facile, normale, difficile), plus une
//!   vague bonus au-delà du niveau 1 ; aucun raid en paisible,
//!   de pillards, vindicateurs, ravageurs, sorcières et évocateurs, annoncées au cor ; une
//!   barre « Raid » suit la vie de la vague ; les villageois se réfugient chez eux et les
//!   pillards s'en prennent aux villageois, aux golems et aux marchands ;
//! - gagné (toutes les vagues tombées) : **Héros du village** pour les joueurs qui y ont
//!   pris part ; perdu quand le village n'a plus de villageois ; abandonné au bout d'une
//!   heure et demie, ou quand plus aucun joueur n'est là.
use super::*;
use crate::server::effects::{BAD_OMEN, RAID_OMEN, VILLAGE_HERO};

/// Rayon du village autour du centre du raid
const RAID_RADIUS: f32 = 64.0;
/// Les joueurs à cette distance voient la barre et prennent part au raid
const RAID_VIEW: f32 = 96.0;
/// Pause avant chaque vague (quinze secondes)
const WAVE_PAUSE: u32 = 300;
/// Durée du présage de raid (trente secondes) et du mauvais présage (cent minutes)
const RAID_OMEN_TICKS: u64 = 600;
const BAD_OMEN_TICKS: u64 = 120_000;
/// Héros du village : quarante minutes
const HERO_TICKS: u64 = 48_000;
/// Un raid sans fin s'arrête au bout d'une heure et demie
const RAID_LIMIT: u64 = 108_000;

/// Les créatures qu'un monstre attaque de lui-même quand aucun joueur n'est là (les cibles
/// des fiches du jeu) : les zombies s'en prennent aux villageois, aux marchands et aux golems,
/// les squelettes aux golems, les illageois aux villageois, aux marchands et aux golems.
/// Une créature qu'on ne peut pas blesser n'est la proie de personne : créature de plugin
/// immobile (`setStatic`) ou créée avec `invulnerable = true` (décor, ressource à frapper, PNJ),
/// même si elle a l'apparence d'un golem de fer ou d'un villageois.
fn can_be_foe(f: &Mob) -> bool {
    !f.fixed
        && !f
            .custom
            .and_then(crate::entity::custom::get)
            .map(|d| d.invulnerable)
            .unwrap_or(false)
}

pub(in crate::server) fn mob_foes(s: Species, raiding: bool) -> &'static [Species] {
    const VILLAGE: &[Species] = &[
        Species::Villager,
        Species::WanderingTrader,
        Species::IronGolem,
    ];
    match s {
        _ if raiding => VILLAGE,
        Species::Zombie | Species::Husk | Species::Drowned | Species::ZombieVillager => VILLAGE,
        Species::Vindicator | Species::Pillager | Species::Evoker | Species::Ravager => VILLAGE,
        Species::Skeleton
        | Species::Stray
        | Species::Bogged
        | Species::WitherSkeleton
        | Species::Parched => &[Species::IronGolem],
        _ => &[],
    }
}

/// Créatures de chaque vague (index : numéro de la vague, la 7ᵉ sert aux vagues bonus), d'après
/// les tables du jeu.
const WAVES: [(Species, [u8; 8]); 5] = [
    (Species::Pillager, [0, 4, 3, 3, 4, 4, 4, 2]),
    (Species::Vindicator, [0, 0, 2, 0, 1, 4, 2, 5]),
    (Species::Ravager, [0, 0, 0, 1, 0, 1, 0, 2]),
    (Species::Witch, [0, 0, 0, 0, 3, 0, 0, 1]),
    (Species::Evoker, [0, 0, 0, 0, 0, 1, 1, 2]),
];

/// Créatures d'une vague : (espèce, nombre).
pub(in crate::server) fn wave_mobs(wave: u32) -> Vec<(Species, u8)> {
    let i = wave.clamp(1, 7) as usize;
    WAVES
        .iter()
        .map(|(s, n)| (*s, n[i]))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// Vagues d'un raid de ce niveau (présage 1 à 5) : celles de la difficulté (`regular`), et
/// une de plus au-delà du premier niveau.
pub(in crate::server) fn wave_count(regular: u32, level: i32) -> u32 {
    regular + u32::from(level > 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RaidState {
    /// Avant la vague suivante (la barre se remplit)
    Pause(u32),
    /// Vague en cours
    Fight,
    /// Fini : gagné ou non, et ticks pendant lesquels la barre l'annonce encore
    Over(bool, u32),
}

/// Un raid en cours.
#[derive(Clone, Debug)]
pub(in crate::server) struct Raid {
    pub id: u32,
    pub centre: (f32, f32, f32),
    pub level: i32,
    /// Vagues ordinaires, d'après la difficulté au début du raid (3, 5 ou 7)
    regular: u32,
    /// Vagues déjà lancées
    wave: u32,
    state: RaidState,
    raiders: Vec<i64>,
    /// Vie totale de la vague à son arrivée
    wave_health: f32,
    started: u64,
    /// Joueurs qui y ont pris part (héros s'il est gagné), et ceux qui voient la barre
    heroes: Vec<SocketAddr>,
    viewers: Vec<SocketAddr>,
}

impl Raid {
    pub(in crate::server) fn waves(&self) -> u32 {
        wave_count(self.regular, self.level)
    }
}

/// Ce que le monde garde des patrouilles et des présages.
#[derive(Clone, Debug, Default)]
pub(in crate::server) struct Omens {
    /// Présages de raid en cours : joueur, niveau, fin, où le raid commencera
    pub pending: Vec<(SocketAddr, i32, u64, (f32, f32, f32))>,
    /// Prochaine tentative de patrouille
    pub next_patrol: u64,
}

impl Server {
    /// Chaque tick : présages, patrouilles et raids.
    pub(super) fn raids_tick(&mut self) {
        if self.other_dimension() {
            return;
        }
        if self.tick % 20 == 3 {
            self.omens_tick();
            self.patrol_tick();
        }
        if self.kin.raids.is_empty() {
            return;
        }
        let raids = std::mem::take(&mut self.kin.raids);
        let mut kept = Vec::new();
        for mut raid in raids {
            if self.raid_step(&mut raid) {
                kept.push(raid);
            }
        }
        kept.append(&mut self.kin.raids);
        self.kin.raids = kept;
    }

    /// Un village tout près de ce point : le centre des maisons de ses villageois (au moins
    /// un villageois qui a un lit à 48 blocs).
    pub(in crate::server) fn village_near(&self, pos: (f32, f32, f32)) -> Option<(f32, f32, f32)> {
        let homes: Vec<(f32, f32, f32)> = self
            .mobs
            .values()
            .filter(|m| m.species == Species::Villager && m.dead.is_none())
            .filter_map(|m| m.home)
            .filter(|h| {
                (h.0 - pos.0).powi(2) + (h.2 - pos.2).powi(2) < 48.0 * 48.0
                    && (h.1 - pos.1).abs() < 24.0
            })
            .collect();
        if homes.is_empty() {
            return None;
        }
        let n = homes.len() as f32;
        Some((
            homes.iter().map(|h| h.0).sum::<f32>() / n,
            homes.iter().map(|h| h.1).sum::<f32>() / n,
            homes.iter().map(|h| h.2).sum::<f32>() / n,
        ))
    }

    /// Un raid en cours sur ce point (les villageois s'y cachent, les pillards y vont).
    pub(in crate::server) fn raid_at(&self, pos: (f32, f32, f32)) -> Option<u32> {
        self.kin
            .raids
            .iter()
            .find(|r| {
                !matches!(r.state, RaidState::Over(..))
                    && (r.centre.0 - pos.0).powi(2) + (r.centre.2 - pos.2).powi(2)
                        < RAID_RADIUS * RAID_RADIUS
            })
            .map(|r| r.id)
    }

    /// Le joueur a bu une fiole sinistre de cette variante (0 à 4) : mauvais présage.
    pub(in crate::server) fn drink_ominous(&mut self, addr: &SocketAddr, variant: u16) {
        self.give_effect(addr, BAD_OMEN, variant.min(4) as i32, BAD_OMEN_TICKS, true);
    }

    /// Mauvais présage en entrant dans un village : il devient présage de raid ; le présage de
    /// raid fini, le raid commence (ou le raid voisin monte d'un niveau).
    fn omens_tick(&mut self) {
        // (paisible : pas de raid, le présage reste sans suite)
        if self.cfg.difficulty == Difficulty::Peaceful {
            self.kin.omens.pending.clear();
            return;
        }
        let tick = self.tick;
        let players: Vec<(SocketAddr, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| Self::kin_fair(c))
            .map(|(a, c)| (*a, (c.pos.0, c.pos.1 - EYE, c.pos.2)))
            .collect();
        for (a, pos) in players {
            let omen = self.effect_level(&a, BAD_OMEN);
            if omen == 0
                || !self.cfg.vanilla.raids
                || self.kin.omens.pending.iter().any(|p| p.0 == a)
            {
                continue;
            }
            if self.village_near(pos).is_none() {
                continue;
            }
            self.clear_effects(&a, Some(BAD_OMEN));
            self.give_effect(&a, RAID_OMEN, omen - 1, RAID_OMEN_TICKS, true);
            self.kin
                .omens
                .pending
                .push((a, omen, tick + RAID_OMEN_TICKS, pos));
        }
        let due: Vec<(SocketAddr, i32, u64, (f32, f32, f32))> = self
            .kin
            .omens
            .pending
            .iter()
            .filter(|p| p.2 <= tick)
            .cloned()
            .collect();
        self.kin.omens.pending.retain(|p| p.2 > tick);
        for (a, level, _, pos) in due {
            // (le joueur parti ou mort entre-temps : rien)
            let Some(c) = self.clients.get(&a).filter(|c| Self::kin_fair(c)) else {
                continue;
            };
            let here = (c.pos.0, c.pos.1 - EYE, c.pos.2);
            let at = if self.village_near(here).is_some() {
                here
            } else {
                pos
            };
            let Some(centre) = self.village_near(at) else {
                continue;
            };
            self.start_raid(centre, level, Some(a));
        }
    }

    /// Commence un raid sur ce village (ou fait monter d'un niveau celui qui y est déjà).
    pub(in crate::server) fn start_raid(
        &mut self,
        centre: (f32, f32, f32),
        level: i32,
        by: Option<SocketAddr>,
    ) -> u32 {
        if let Some(r) = self.kin.raids.iter_mut().find(|r| {
            !matches!(r.state, RaidState::Over(..))
                && (r.centre.0 - centre.0).powi(2) + (r.centre.2 - centre.2).powi(2)
                    < RAID_VIEW * RAID_VIEW
        }) {
            r.level = (r.level + level).min(5);
            if let Some(a) = by.filter(|a| !r.heroes.contains(a)) {
                r.heroes.push(a);
            }
            return r.id;
        }
        self.kin.next_raid += 1;
        let id = self.kin.next_raid;
        self.kin.raids.push(Raid {
            id,
            centre,
            level: level.clamp(1, 5),
            regular: self.cfg.difficulty.raid_waves().max(1),
            wave: 0,
            state: RaidState::Pause(WAVE_PAUSE),
            raiders: Vec::new(),
            wave_health: 0.0,
            started: self.tick,
            heroes: by.into_iter().collect(),
            viewers: Vec::new(),
        });
        id
    }

    /// Un tick d'un raid. Faux quand il est fini (la barre retirée).
    fn raid_step(&mut self, raid: &mut Raid) -> bool {
        let tick = self.tick;
        // Les pillards encore en vie et pas trop loin (un pillard égaré quitte le raid)
        raid.raiders.retain(|id| {
            self.mobs
                .get(id)
                .map(|m| {
                    m.dead.is_none()
                        && (m.pos.0 - raid.centre.0).powi(2) + (m.pos.2 - raid.centre.2).powi(2)
                            < 112.0 * 112.0
                })
                .unwrap_or(false)
        });
        let near: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.stage == Stage::InGame)
            .filter(|(_, c)| {
                (c.pos.0 - raid.centre.0).powi(2) + (c.pos.2 - raid.centre.2).powi(2)
                    < RAID_VIEW * RAID_VIEW
            })
            .map(|(a, _)| *a)
            .collect();
        for a in &near {
            if !raid.heroes.contains(a) && self.clients.get(a).map(Self::kin_fair).unwrap_or(false)
            {
                raid.heroes.push(*a);
            }
        }
        let villagers = self
            .mobs
            .values()
            .filter(|m| {
                m.species == Species::Villager
                    && m.dead.is_none()
                    && (m.pos.0 - raid.centre.0).powi(2) + (m.pos.2 - raid.centre.2).powi(2)
                        < RAID_RADIUS * RAID_RADIUS
            })
            .count();
        // Passé en paisible : le raid s'arrête (ses pillards ont disparu)
        if self.cfg.difficulty == Difficulty::Peaceful && !matches!(raid.state, RaidState::Over(..))
        {
            raid.state = RaidState::Over(false, 20);
        }
        match raid.state {
            RaidState::Pause(left) => {
                if near.is_empty() || villagers == 0 {
                    raid.state = RaidState::Over(false, 60);
                } else if left == 0 {
                    raid.wave += 1;
                    self.spawn_wave(raid);
                    raid.state = RaidState::Fight;
                } else {
                    raid.state = RaidState::Pause(left - 1);
                }
            }
            RaidState::Fight => {
                if villagers == 0
                    || tick.saturating_sub(raid.started) > RAID_LIMIT
                    || (near.is_empty() && raid.raiders.is_empty())
                {
                    raid.state = RaidState::Over(false, 100);
                } else if raid.raiders.is_empty() {
                    raid.state = if raid.wave >= raid.waves() {
                        self.raid_won(raid);
                        RaidState::Over(true, 100)
                    } else {
                        RaidState::Pause(WAVE_PAUSE)
                    };
                }
            }
            RaidState::Over(won, left) => {
                if left == 0 {
                    for a in std::mem::take(&mut raid.viewers) {
                        self.raid_bar(&a, None);
                    }
                    // (les pillards restants ne sont plus d'aucun raid)
                    for id in &raid.raiders {
                        if let Some(m) = self.mobs.get_mut(id) {
                            m.ext.raid = None;
                        }
                    }
                    return false;
                }
                raid.state = RaidState::Over(won, left - 1);
            }
        }
        // La barre : une fois par seconde, et à chaque changement d'état
        if tick.is_multiple_of(20)
            || matches!(raid.state, RaidState::Pause(WAVE_PAUSE) | RaidState::Fight)
                && raid.viewers.len() != near.len()
        {
            let (title, progress) = match raid.state {
                RaidState::Pause(left) => {
                    ("Raid".to_string(), 1.0 - left as f32 / WAVE_PAUSE as f32)
                }
                RaidState::Fight => {
                    let alive: f32 = raid
                        .raiders
                        .iter()
                        .filter_map(|id| self.mobs.get(id))
                        .map(|m| m.health.max(0.0))
                        .sum();
                    let left = raid.raiders.len();
                    let title = if left <= 2 {
                        format!("Raid - Pillards restants : {}", left)
                    } else {
                        "Raid".to_string()
                    };
                    (title, (alive / raid.wave_health.max(1.0)).clamp(0.0, 1.0))
                }
                RaidState::Over(won, _) => (
                    if won {
                        "Raid - Victoire"
                    } else {
                        "Raid - Défaite"
                    }
                    .to_string(),
                    if won { 0.0 } else { 1.0 },
                ),
            };
            for a in raid.viewers.clone() {
                if !near.contains(&a) {
                    self.raid_bar(&a, None);
                }
            }
            for a in &near {
                self.raid_bar(a, Some((&title, progress)));
            }
            raid.viewers = near;
        }
        true
    }

    /// La barre du raid chez un joueur (None : retirée). Accrochée au joueur lui-même, comme
    /// celle de la commande `/bossbar`.
    fn raid_bar(&mut self, a: &SocketAddr, show: Option<(&str, f32)>) {
        if self.refused_extras.contains(&bedrock::ID_BOSS_EVENT) {
            return;
        }
        let Some(id) = self.clients.get(a).map(|c| c.id) else {
            return;
        };
        let packet = match show {
            Some((title, progress)) => bedrock::boss_show(id, title, progress, 2),
            None => bedrock::boss_hide(id),
        };
        self.send(a, bedrock::ID_BOSS_EVENT, &packet);
    }

    /// Fait arriver la vague suivante, au cor, à une trentaine de blocs du village.
    fn spawn_wave(&mut self, raid: &mut Raid) {
        let bonus = raid.wave > raid.regular;
        let mobs = wave_mobs(if bonus { 7 } else { raid.wave });
        let spot = self.raid_spot(raid.centre);
        for a in raid.viewers.clone() {
            self.send(
                &a,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("raid.horn", spot, "", false, -1),
            );
        }
        raid.wave_health = 0.0;
        let mut first = true;
        for (species, count) in mobs {
            for _ in 0..count {
                let at = (
                    spot.0 + self.mob_rng.unit() as f32 * 4.0 - 2.0,
                    spot.1,
                    spot.2 + self.mob_rng.unit() as f32 * 4.0 - 2.0,
                );
                let id = self.add_mob(species, at);
                // Un ravageur des dernières vagues porte un cavalier
                let rider = match (species, raid.wave) {
                    (Species::Ravager, 5) => Some(Species::Pillager),
                    (Species::Ravager, w) if w >= 6 => Some(if bonus {
                        Species::Evoker
                    } else {
                        Species::Vindicator
                    }),
                    _ => None,
                };
                let mut ids = vec![id];
                if let Some(r) = rider {
                    let rid = self.add_mob(r, (at.0, at.1 + 2.0, at.2));
                    self.mount_on(rid, id);
                    ids.push(rid);
                }
                for id in ids {
                    if let Some(m) = self.mobs.get_mut(&id) {
                        m.ext.raid = Some(raid.id);
                        m.ext.captain = first && m.species == Species::Pillager;
                        first &= !m.ext.captain;
                        m.natural = false;
                        raid.wave_health += m.max_health;
                    }
                    raid.raiders.push(id);
                }
            }
        }
    }

    /// Où arrive une vague : un sol libre à 24 à 36 blocs du centre, sinon plus près.
    fn raid_spot(&mut self, centre: (f32, f32, f32)) -> (f32, f32, f32) {
        for tries in 0..24 {
            let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
            let r = if tries < 16 {
                24.0 + self.mob_rng.unit() as f32 * 12.0
            } else {
                8.0 + self.mob_rng.unit() as f32 * 8.0
            };
            let (x, z) = (
                (centre.0 + a.cos() * r).floor() as i32,
                (centre.2 + a.sin() * r).floor() as i32,
            );
            if let Some(y) = self.surface_y(x, z, centre.1 as i32) {
                return (x as f32 + 0.5, y as f32, z as f32 + 0.5);
            }
        }
        centre
    }

    /// Raid gagné : Héros du village pour ceux qui y ont pris part.
    fn raid_won(&mut self, raid: &Raid) {
        for a in raid.heroes.clone() {
            if self.clients.get(&a).map(Self::kin_fair).unwrap_or(false) {
                self.give_effect(&a, VILLAGE_HERO, raid.level - 1, HERO_TICKS, true);
            }
        }
    }

    /// Monstre sans joueur à attaquer : la créature qui l'a frappé ; pillard d'un raid : il s'en prend aux villageois, golems et
    /// marchands voisins, ou marche vers le village. None : rien à faire (il se promène).
    pub(super) fn raider_think(&mut self, m: &mut Mob) -> Option<(f32, f32)> {
        // (hors raid : seulement la créature qui l'a frappé, un golem de fer par exemple)
        let centre = m
            .ext
            .raid
            .and_then(|raid| self.kin.raids.iter().find(|r| r.id == raid))
            .map(|r| r.centre);
        let foes = mob_foes(m.species, centre.is_some());
        if centre.is_none() && m.ext.foe.is_none() && foes.is_empty() {
            return None;
        }
        let flat2 = |p: (f32, f32, f32)| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
        let foe = m
            .ext
            .foe
            .and_then(|f| self.mobs.get(&f))
            .filter(|f| f.dead.is_none() && can_be_foe(f) && flat2(f.pos) < 24.0 * 24.0)
            .map(|f| (f.id, f.pos, f.size()));
        let foe = foe.or_else(|| {
            if foes.is_empty() || self.mob_rng.below(10) != 0 {
                return None;
            }
            self.mobs
                .values()
                .filter(|f| foes.contains(&f.species) && f.dead.is_none() && f.id != m.id)
                .filter(|f| can_be_foe(f))
                .filter(|f| flat2(f.pos) < 16.0 * 16.0 && (f.pos.1 - m.pos.1).abs() < 6.0)
                .min_by(|a, b| flat2(a.pos).total_cmp(&flat2(b.pos)))
                .map(|f| (f.id, f.pos, f.size()))
        });
        m.ext.foe = foe.map(|f| f.0);
        let attr = m.movement();
        m.bite_in = m.bite_in.saturating_sub(1);
        let Some((fid, p, _)) = foe else {
            // Pas de proie : vers le village, au pas de charge
            let centre = centre?;
            if flat2(centre) > 8.0 * 8.0 {
                m.target = Some((centre.0, centre.2));
                return Some((ground_speed(attr), 4.0));
            }
            return None;
        };
        m.target = Some((p.0, p.2));
        let d2 = flat2(p);
        let (width, height) = m.size();
        let name = m.hostile().map(|h| h.2).unwrap_or("un illageois");
        // Les tireurs (pillard, sorcière) tirent de loin ; l'évocateur fait jaillir ses crocs
        if m.species == Species::Evoker {
            m.barter = m.barter.saturating_sub(1);
            if m.barter == 0 && d2 < 14.0 * 14.0 {
                m.barter = 100;
                self.cast_fangs(m, p);
            }
            return Some((ground_speed(attr * 0.6), 8.0));
        }
        if let Some((kind, damage, interval, range)) = m.ranged() {
            let eye = (m.pos.0, m.pos.1 + height * 0.85, m.pos.2);
            let aim = (p.0, p.1 + 0.9, p.2);
            if d2 < range * range && self.clear_shot(eye, aim) {
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                if m.bite_in == 0 {
                    m.bite_in = interval as _;
                    self.mob_throws(m, &kind, aim, damage, name);
                }
                return Some((ground_speed(attr), range * 0.6));
            }
            return Some((ground_speed(attr * m.species.chase()), 1.0));
        }
        let damage = m.hostile().map(|h| h.0).unwrap_or(0.0);
        let reach = 1.2 + width / 2.0;
        if d2 < reach * reach
            && (p.1 - m.pos.1).abs() < height.max(1.8)
            && m.bite_in == 0
            && damage > 0.0
        {
            m.bite_in = 20;
            self.send_to_viewers(
                m.id,
                bedrock::ID_ACTOR_EVENT,
                &bedrock::actor_event(m.id, bedrock::EVENT_ARM_SWING, 0),
            );
            self.hit_mob(fid, m.pos, damage, Attacker::Mob(m.id));
        }
        Some((ground_speed(attr * m.species.chase()), reach * 0.6))
    }

    /// Patrouilles : toutes les dix à onze minutes, une chance sur cinq qu'une patrouille
    /// apparaisse près d'un joueur, à partir du cinquième jour, en plein air et loin des
    /// villages. Un capitaine (il lâche une fiole sinistre) et un à quatre pillards.
    fn patrol_tick(&mut self) {
        let tick = self.tick;
        if self.kin.omens.next_patrol == 0 {
            self.kin.omens.next_patrol = tick + 12_000 + self.mob_rng.below(1200) as u64;
            return;
        }
        if tick < self.kin.omens.next_patrol {
            return;
        }
        self.kin.omens.next_patrol = tick + 12_000 + self.mob_rng.below(1200) as u64;
        if self.world_time() / 24_000 < 5
            || self.mob_rng.below(5) != 0
            || self.mobs.len() + 5 >= MAX_MOBS
            || !self.cfg.vanilla.patrols
        {
            return;
        }
        let players: Vec<(f32, f32, f32)> = self
            .clients
            .values()
            .filter(|c| Self::kin_fair(c))
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
            .collect();
        if players.is_empty() {
            return;
        }
        let p = players[self.mob_rng.below(players.len() as u32) as usize];
        if self.village_near(p).is_some() {
            return;
        }
        let a = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
        let r = 24.0 + self.mob_rng.unit() as f32 * 24.0;
        let (x, z) = (
            (p.0 + a.cos() * r).floor() as i32,
            (p.2 + a.sin() * r).floor() as i32,
        );
        let Some(y) = self.surface_y(x, z, p.1 as i32) else {
            return;
        };
        // (en plein air seulement : rien au-dessus)
        if (y + 1..y + 24).any(|yy| !self.mob_free(x, yy, z)) {
            return;
        }
        let count = 2 + self.mob_rng.below(4) as usize;
        for i in 0..count {
            let at = (
                x as f32 + 0.5 + self.mob_rng.unit() as f32 * 3.0 - 1.5,
                y as f32,
                z as f32 + 0.5 + self.mob_rng.unit() as f32 * 3.0 - 1.5,
            );
            let id = self.add_mob(Species::Pillager, at);
            if let Some(m) = self.mobs.get_mut(&id) {
                m.natural = true;
                m.ext.captain = i == 0;
            }
        }
    }

    /// Un capitaine meurt : sa fiole sinistre (niveau 1 à 5 au hasard).
    pub(super) fn captain_dies(&mut self, m: &Mob) {
        if !m.ext.captain {
            return;
        }
        if let Some(item) = self.item_id("minecraft:ominous_bottle") {
            let level = self.mob_rng.below(5) as i32;
            self.drop_stack(
                (m.pos.0, m.pos.1 + 0.5, m.pos.2),
                (0.0, 0.2, 0.0),
                inventory::ItemStack::new(item, 1, level),
                10,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raid_waves_follow_the_game() {
        assert_eq!(wave_count(Difficulty::Normal.raid_waves(), 1), 5);
        assert_eq!(wave_count(Difficulty::Normal.raid_waves(), 3), 6);
        assert_eq!(wave_count(Difficulty::Easy.raid_waves(), 1), 3);
        assert_eq!(wave_count(Difficulty::Hard.raid_waves(), 2), 8);
        assert_eq!(wave_mobs(1), vec![(Species::Pillager, 4)]);
        assert!(wave_mobs(3).contains(&(Species::Ravager, 1)));
        assert!(wave_mobs(4).contains(&(Species::Witch, 3)));
        assert!(wave_mobs(5).contains(&(Species::Evoker, 1)));
        assert!(wave_mobs(7).contains(&(Species::Evoker, 2)) && wave_mobs(9) == wave_mobs(7));
    }
}
