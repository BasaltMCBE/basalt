//! Les manies des créatures, d'après les comportements (« minecraft:behavior.* ») de leurs
//! fiches du jeu :
//!
//! - **squelette** : dans la neige poudreuse, il devient vagabond ; **squelettes, zombies
//!   villageois** brûlant au soleil : ils cherchent l'ombre (« flee_sun ») ;
//! - **renard** : il dort le jour (« nap ») et bondit sur sa proie (« stalk_and_pounce ») ;
//! - **panda** : sa personnalité (gènes du jeu) — paresseux (il se couche), joueur (il fait
//!   des roulades), inquiet (il fuit les joueurs, se terre par l'orage), agressif, faible
//!   (moins de vie), brun ; les petits éternuent (une boule de slime) ; tous rendent les coups
//!   sauf l'inquiet ;
//! - **chat** apprivoisé : il s'assoit sur les coffres, les lits et les fours voisins, et
//!   rapporte un cadeau au matin à son maître qui a dormi ;
//! - **enderman** : il prend et repose des blocs (herbe, terre, sable, fleurs…), et fuit la
//!   pluie et l'eau en se téléportant ;
//! - **poisson d'argent** : seul, il se cache dans la pierre (bloc infesté) ;
//! - **sorcière** : elle boit une potion de soin blessée, de résistance au feu en flammes ;
//!   **marchand ambulant** : invisible la nuit (potion), visible au matin (lait) ;
//! - **loup** : il quémande (tête penchée) devant un joueur qui tient un os ou de la viande ;
//! - **axolotl** blessé : il fait le mort et se soigne ;
//! - **zombies** : ils piétinent les œufs de tortue ;
//! - **golem de fer** : il tend un coquelicot aux villageois.
use super::*;

/// Indicateurs d'entité du jeu (numéros des « actor flags »)
const F_SITTING: u32 = 24;
const F_INTERESTED: u32 = 26;
const F_INVISIBLE: u32 = 5;
const F_CONVERTING: u32 = 12;
const F_LAYING_DOWN: u32 = 64;
const F_SNEEZING: u32 = 65;
const F_ROLLING: u32 = 67;
const F_SCARED: u32 = 68;
const F_SLEEPING: u32 = 76;
const F_STALKING: u32 = 91;
const F_PLAYING_DEAD: u32 = 98;

/// Personnalités du panda (variante du jeu)
pub(in crate::server) const PANDA_NORMAL: i32 = 0;
pub(in crate::server) const PANDA_LAZY: i32 = 1;
pub(in crate::server) const PANDA_WORRIED: i32 = 2;
pub(in crate::server) const PANDA_PLAYFUL: i32 = 3;
pub(in crate::server) const PANDA_BROWN: i32 = 4;
pub(in crate::server) const PANDA_WEAK: i32 = 5;
pub(in crate::server) const PANDA_AGGRESSIVE: i32 = 6;

/// La personnalité d'un panda d'après ses deux gènes (0 à 15), comme dans le jeu : le gène
/// principal décide (paresseux, inquiet, joueur, agressif), faible et brun sont récessifs
/// (les deux gènes doivent l'être).
pub(in crate::server) fn panda_personality(main: i32, hidden: i32) -> i32 {
    match (main, hidden) {
        (4..=7, 4..=7) => PANDA_WEAK,
        (8..=9, 8..=9) => PANDA_BROWN,
        (0, _) => PANDA_LAZY,
        (1, _) => PANDA_WORRIED,
        (2, _) => PANDA_PLAYFUL,
        (3, _) => PANDA_AGGRESSIVE,
        _ => PANDA_NORMAL,
    }
}

/// Blocs qu'un enderman peut prendre (« minecraft:block_climber » et la liste du jeu).
fn enderman_takes(name: &str) -> bool {
    matches!(
        name.trim_start_matches("minecraft:"),
        "grass_block"
            | "dirt"
            | "coarse_dirt"
            | "podzol"
            | "mycelium"
            | "sand"
            | "red_sand"
            | "gravel"
            | "clay"
            | "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "brown_mushroom"
            | "red_mushroom"
            | "pumpkin"
            | "carved_pumpkin"
            | "melon_block"
            | "cactus"
            | "tnt"
            | "netherrack"
            | "crimson_nylium"
            | "warped_nylium"
            | "crimson_fungus"
            | "warped_fungus"
            | "crimson_roots"
            | "warped_roots"
            | "moss_block"
            | "mud"
            | "muddy_mangrove_roots"
            | "rooted_dirt"
    )
}

/// Le bloc infesté que devient ce bloc quand un poisson d'argent s'y cache.
fn infested_of(name: &str) -> Option<&'static str> {
    Some(match name.trim_start_matches("minecraft:") {
        "stone" => "minecraft:infested_stone",
        "cobblestone" => "minecraft:infested_cobblestone",
        "stone_bricks" => "minecraft:infested_stone_bricks",
        "mossy_stone_bricks" => "minecraft:infested_mossy_stone_bricks",
        "cracked_stone_bricks" => "minecraft:infested_cracked_stone_bricks",
        "chiseled_stone_bricks" => "minecraft:infested_chiseled_stone_bricks",
        "deepslate" => "minecraft:infested_deepslate",
        _ => return None,
    })
}

/// Cadeaux d'un chat au réveil de son maître (table « gameplay/cat_gift » du jeu, avec ses
/// poids) : (objet, poids).
const CAT_GIFTS: [(&str, u32); 7] = [
    ("rabbit_hide", 10),
    ("rabbit_foot", 10),
    ("chicken", 10),
    ("feather", 10),
    ("rotten_flesh", 10),
    ("string", 10),
    ("phantom_membrane", 2),
];

impl Mob {
    fn set_flag(&mut self, flag: u32, on: bool) {
        let (word, bit) = if flag < 64 {
            (&mut self.ext.flags, flag)
        } else {
            (&mut self.ext.flags2, flag - 64)
        };
        let before = *word;
        if on {
            *word |= 1 << bit;
        } else {
            *word &= !(1 << bit);
        }
        if *word != before {
            self.refresh = true;
        }
    }
    fn has_flag(&self, flag: u32) -> bool {
        if flag < 64 {
            self.ext.flags & (1 << flag) != 0
        } else {
            self.ext.flags2 & (1 << (flag - 64)) != 0
        }
    }
}

impl Server {
    fn daytime(&self) -> bool {
        self.world_time().rem_euclid(24_000) < 12_000
    }

    /// Avance vers ce point à cette vitesse, puis applique la marche ordinaire (pesanteur,
    /// blocs, marches).
    fn habit_walk(&mut self, m: &mut Mob, to: (f32, f32), speed: f32) {
        let (dx, dz) = (to.0 - m.pos.0, to.1 - m.pos.2);
        let d = (dx * dx + dz * dz).sqrt();
        if d < 0.3 {
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
        } else {
            m.vel.0 = dx / d * speed;
            m.vel.2 = dz / d * speed;
            m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
        }
        self.mob_physics(m);
    }

    /// Immobile ce tick (couché, assis, endormi…), mais toujours soumise à la pesanteur.
    fn habit_still(&mut self, m: &mut Mob) {
        m.vel.0 = 0.0;
        m.vel.2 = 0.0;
        m.target = None;
        self.mob_physics(m);
    }

    /// Premier passage : personnalité du panda, bloc porté par l'enderman.
    pub(super) fn habits_prepare(&mut self, m: &mut Mob) {
        match m.species {
            Species::Panda => {
                // (gènes gardés dans la marque : principal × 16 + caché ; 0 : pas encore tirés)
                if m.mark == 0 {
                    let (main, hidden) =
                        (self.mob_rng.below(16) as i32, self.mob_rng.below(16) as i32);
                    m.mark = 1 + main * 16 + hidden;
                }
                let genes = m.mark - 1;
                m.variant = panda_personality(genes / 16, genes % 16);
                if m.variant == PANDA_WEAK && m.max_health > 10.0 {
                    m.max_health = 10.0;
                    m.health = m.health.min(10.0);
                }
                // Tous rendent les coups (six points l'agressif, deux les autres), sauf l'inquiet
                m.custom_hostile = Some(match m.variant {
                    PANDA_WORRIED => None,
                    PANDA_AGGRESSIVE => Some((6.0, 16.0, "un panda")),
                    _ => Some((2.0, 16.0, "un panda")),
                });
                m.refresh = true;
            }
            Species::Enderman => m.ext.carried = m.mark.max(0) as u32,
            _ => {}
        }
    }

    /// Les manies du tick. Vrai si la créature a bougé d'elle-même (la marche ordinaire est
    /// alors sautée).
    pub(super) fn habits_tick(&mut self, m: &mut Mob) -> bool {
        let own = match m.species {
            Species::Skeleton => self.skeleton_freezes(m),
            Species::Fox => self.fox_habits(m),
            Species::Panda => self.panda_habits(m),
            Species::Cat => self.cat_habits(m),
            Species::Enderman => self.enderman_habits(m),
            Species::Silverfish => self.silverfish_habits(m),
            Species::Witch => self.witch_drinks(m),
            Species::WanderingTrader => self.trader_drinks(m),
            Species::Wolf => self.wolf_begs(m),
            Species::Axolotl => self.axolotl_plays_dead(m),
            Species::IronGolem => self.golem_flower(m),
            _ => false,
        };
        // (les manies communes : l'ombre pour qui brûle, les œufs de tortue piétinés)
        own || self.seek_shade(m) || self.stomp_eggs(m)
    }

    // --- Squelettes et morts-vivants -------------------------------------------------------

    /// Squelette dans la neige poudreuse : au bout de sept secondes il tremble, et quinze
    /// secondes plus tard il devient vagabond.
    fn skeleton_freezes(&mut self, m: &mut Mob) -> bool {
        let feet = self.mob_get(
            m.pos.0.floor() as i32,
            (m.pos.1 + 0.1).floor() as i32,
            m.pos.2.floor() as i32,
        );
        let frozen = self
            .block_name_of(feet)
            .map(|n| n == "minecraft:powder_snow")
            .unwrap_or(false);
        if frozen {
            m.ext.timer += 1;
            if m.ext.timer == 140 {
                m.set_flag(F_CONVERTING, true);
            }
            if m.ext.timer == 440 {
                self.kin.converts.push((m.id, Species::Stray));
            }
        } else if m.ext.timer < 140 {
            m.ext.timer = 0;
        }
        false
    }

    /// Mort-vivant qui brûle au soleil, sans proie : il va à l'ombre la plus proche (10 blocs).
    fn seek_shade(&mut self, m: &mut Mob) -> bool {
        if !matches!(
            m.species,
            Species::Skeleton
                | Species::Stray
                | Species::Bogged
                | Species::ZombieVillager
                | Species::Drowned
                | Species::Parched
        ) || !m.burning
            || m.attack.is_some()
        {
            m.ext.aim_at = m.ext.aim_at.filter(|_| m.species.undead() && m.burning);
            return false;
        }
        if m.ext.aim_at.is_none() || (self.tick + m.id as u64).is_multiple_of(40) {
            let (x, y, z) = (
                m.pos.0.floor() as i32,
                m.pos.1.floor() as i32,
                m.pos.2.floor() as i32,
            );
            let mut best = None;
            for _ in 0..10 {
                let (bx, bz) = (
                    x + self.mob_rng.below(21) as i32 - 10,
                    z + self.mob_rng.below(21) as i32 - 10,
                );
                if let Some(by) = self.surface_y(bx, bz, y).filter(|by| (*by - y).abs() <= 3) {
                    if !self.under_sky((bx, by + 1, bz)) {
                        best = Some((bx as f32 + 0.5, by as f32, bz as f32 + 0.5));
                        break;
                    }
                }
            }
            m.ext.aim_at = best;
        }
        let Some(shade) = m.ext.aim_at else {
            return false;
        };
        let speed = ground_speed(m.movement() * 1.0);
        self.habit_walk(m, (shade.0, shade.2), speed);
        true
    }

    /// Les zombies vont piétiner les œufs de tortue voisins (« stomp_turtle_egg ») : un œuf
    /// de moins à chaque fois.
    fn stomp_eggs(&mut self, m: &mut Mob) -> bool {
        if !matches!(
            m.species,
            Species::Zombie
                | Species::Husk
                | Species::Drowned
                | Species::ZombieVillager
                | Species::ZombifiedPiglin
        ) || m.attack.is_some()
            || m.baby()
        {
            return false;
        }
        let Some(d) = self.data.clone() else {
            return false;
        };
        // (une recherche toutes les dix secondes, dans les chunks autour)
        if (self.tick + m.id as u64).is_multiple_of(200) {
            let egg = |s: u32| {
                d.block_name(s)
                    .map(|n| n == "minecraft:turtle_egg")
                    .unwrap_or(false)
            };
            let (cx, cz) = ((m.pos.0.floor() as i32) >> 4, (m.pos.2.floor() as i32) >> 4);
            let found = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz)))
                .flat_map(|(x, z)| self.world.find_blocks(x, z, &egg))
                .filter(|p| {
                    (p.0 as f32 - m.pos.0).powi(2) + (p.2 as f32 - m.pos.2).powi(2) < 10.0 * 10.0
                        && (p.1 as f32 - m.pos.1).abs() < 3.0
                })
                .min_by_key(|p| {
                    ((p.0 as f32 - m.pos.0).powi(2) + (p.2 as f32 - m.pos.2).powi(2)) as i32
                });
            m.ext.goal = found;
        }
        let Some(egg) = m.ext.goal else { return false };
        let state = self.world.get(egg.0, egg.1, egg.2);
        if d.block_name(state) != Some("minecraft:turtle_egg") {
            m.ext.goal = None;
            return false;
        }
        let at = (egg.0 as f32 + 0.5, egg.2 as f32 + 0.5);
        if (at.0 - m.pos.0).powi(2) + (at.1 - m.pos.2).powi(2) < 0.8 {
            // Sur l'œuf : il saute dessus, et un œuf se brise de temps en temps
            if self.mob_rng.below(20) == 0 {
                let count = ["one_egg", "two_egg", "three_egg", "four_egg"];
                let now = match d.prop(state, "turtle_egg_count") {
                    Some(crate::data::Prop::Str(s)) => {
                        count.iter().position(|c| *c == s).unwrap_or(0)
                    }
                    _ => 0,
                };
                let pos = (egg.0 as f32 + 0.5, egg.1 as f32, egg.2 as f32 + 0.5);
                self.send_near(
                    pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("turtle_egg_break", pos, "", false, -1),
                );
                if now == 0 {
                    let air = self.world.air;
                    self.change_block(egg, air);
                    m.ext.goal = None;
                } else if let Some(less) = d.with_props(
                    state,
                    &[(
                        "turtle_egg_count",
                        crate::data::Prop::Str(count[now - 1].into()),
                    )],
                ) {
                    self.change_block(egg, less);
                }
            }
            if m.on_ground && self.mob_rng.below(10) == 0 {
                m.vel.1 = 0.3;
            }
        }
        let speed = ground_speed(m.movement());
        self.habit_walk(m, at, speed);
        true
    }

    // --- Renard ---------------------------------------------------------------------------

    /// Le renard dort le jour, sans personne à six blocs (sauf accroupi) ; il bondit sur sa
    /// proie.
    fn fox_habits(&mut self, m: &mut Mob) -> bool {
        let near_player = self.clients.values().any(|c| {
            c.joined
                && c.dead.is_none()
                && !c.sneaking
                && (c.pos.0 - m.pos.0).powi(2) + (c.pos.2 - m.pos.2).powi(2) < 6.0 * 6.0
        });
        let sleepy = self.daytime()
            && m.attack.is_none()
            && m.panic == 0
            && !near_player
            && !m.tamed
            && m.leash.is_none();
        if m.has_flag(F_SLEEPING) {
            if !sleepy {
                m.set_flag(F_SLEEPING, false);
            } else {
                self.habit_still(m);
                return true;
            }
        } else if sleepy && m.on_ground && self.mob_rng.below(600) == 0 {
            m.set_flag(F_SLEEPING, true);
            self.habit_still(m);
            return true;
        }
        // À l'affût, puis le bond (quatre blocs au plus)
        let prey = match m.attack {
            Some(Prey::Mob(t)) => self
                .mobs
                .get(&t)
                .filter(|t| t.dead.is_none())
                .map(|t| t.pos),
            _ => None,
        };
        m.set_flag(F_STALKING, prey.is_some());
        if let Some(p) = prey {
            let d2 = (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2);
            if m.on_ground && (4.0..16.0).contains(&d2) && self.mob_rng.below(20) == 0 {
                let d = d2.sqrt();
                m.vel = ((p.0 - m.pos.0) / d * 0.5, 0.6, (p.2 - m.pos.2) / d * 0.5);
                m.yaw = (-(p.0 - m.pos.0))
                    .atan2(p.2 - m.pos.2)
                    .to_degrees()
                    .rem_euclid(360.0);
                self.mob_physics(m);
                return true;
            }
        }
        false
    }

    // --- Panda ----------------------------------------------------------------------------

    fn panda_habits(&mut self, m: &mut Mob) -> bool {
        let thunder = self.weather.sky == super::super::weather::Sky::Thunder;
        // Le petit éternue de temps en temps : une boule de slime, et les pandas voisins sursautent
        if m.baby() && self.mob_rng.below(500) == 0 {
            m.set_flag(F_SNEEZING, true);
            m.ext.phase_ticks = 20;
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("sneeze", m.pos, "minecraft:panda", true, -1),
            );
            if let Some(slime) = self.item_id("slime_ball") {
                self.drop_item(
                    (m.pos.0, m.pos.1 + 0.5, m.pos.2),
                    (0.0, 0.1, 0.0),
                    slime,
                    1,
                    10,
                );
            }
        }
        if m.ext.phase_ticks > 0 {
            m.ext.phase_ticks -= 1;
            if m.ext.phase_ticks == 0 {
                m.set_flag(F_SNEEZING, false);
                m.set_flag(F_ROLLING, false);
            }
        }
        if m.attack.is_some() || m.panic > 0 {
            m.set_flag(F_LAYING_DOWN, false);
            m.set_flag(F_SCARED, false);
            return false;
        }
        match m.variant {
            // Paresseux : il se couche (vingt secondes en moyenne)
            PANDA_LAZY => {
                if m.has_flag(F_LAYING_DOWN) {
                    if self.mob_rng.below(400) == 0 {
                        m.set_flag(F_LAYING_DOWN, false);
                    }
                    self.habit_still(m);
                    return true;
                }
                if m.on_ground && self.mob_rng.below(400) == 0 {
                    m.set_flag(F_LAYING_DOWN, true);
                }
            }
            // Joueur : une roulade de temps en temps (il file droit devant)
            PANDA_PLAYFUL => {
                if m.has_flag(F_ROLLING) {
                    let yaw = m.yaw.to_radians();
                    m.vel.0 = -yaw.sin() * 0.15;
                    m.vel.2 = yaw.cos() * 0.15;
                    self.mob_physics(m);
                    return true;
                }
                if m.on_ground && self.mob_rng.below(800) == 0 {
                    m.set_flag(F_ROLLING, true);
                    m.ext.phase_ticks = 30;
                }
            }
            // Inquiet : il se terre par l'orage, et fuit les joueurs (16 blocs)
            PANDA_WORRIED => {
                m.set_flag(F_SCARED, thunder);
                if thunder {
                    self.habit_still(m);
                    return true;
                }
                let scary = self
                    .clients
                    .values()
                    .filter(|c| {
                        c.joined && c.dead.is_none() && !c.sneaking && c.mode.takes_damage()
                    })
                    .map(|c| c.pos)
                    .find(|p| (p.0 - m.pos.0).powi(2) + (p.2 - m.pos.2).powi(2) < 8.0 * 8.0);
                if let Some(p) = scary {
                    let (dx, dz) = (m.pos.0 - p.0, m.pos.2 - p.2);
                    let d = (dx * dx + dz * dz).sqrt().max(0.1);
                    let speed = ground_speed(m.movement() * 1.2);
                    self.habit_walk(m, (m.pos.0 + dx / d * 4.0, m.pos.2 + dz / d * 4.0), speed);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    // --- Chat -----------------------------------------------------------------------------

    /// Chat apprivoisé : il s'installe sur un coffre, un lit ou un four voisin ; et au réveil
    /// de son maître (qui a dormi près de lui), il lui laisse un cadeau, sept fois sur dix.
    fn cat_habits(&mut self, m: &mut Mob) -> bool {
        if !m.tamed {
            return false;
        }
        let owner = m.owner.clone();
        // Le cadeau du matin : le maître vient de se lever (il dormait au tick précédent)
        if let Some(owner) = owner.as_deref() {
            let sleeping = self
                .clients
                .values()
                .find(|c| c.name.as_deref() == Some(owner))
                .map(|c| (c.sleeping.is_some(), c.pos));
            if let Some((now, at)) = sleeping {
                let was = m.ext.waxed;
                m.ext.waxed = now;
                let close = (at.0 - m.pos.0).powi(2) + (at.2 - m.pos.2).powi(2) < 10.0 * 10.0;
                if was && !now && close && self.mob_rng.below(10) < 7 {
                    let total: u32 = CAT_GIFTS.iter().map(|g| g.1).sum();
                    let mut roll = self.mob_rng.below(total);
                    let gift = CAT_GIFTS.iter().find(|g| {
                        if roll < g.1 {
                            true
                        } else {
                            roll -= g.1;
                            false
                        }
                    });
                    if let Some(item) = gift.and_then(|g| self.item_id(g.0)) {
                        self.drop_item(
                            (m.pos.0, m.pos.1 + 0.3, m.pos.2),
                            (0.0, 0.1, 0.0),
                            item,
                            1,
                            10,
                        );
                    }
                }
            }
        }
        if m.sitting || m.following || m.attack.is_some() || m.leash.is_some() {
            m.ext.goal = None;
            m.set_flag(F_SITTING, false);
            return false;
        }
        // Installé : il y reste un moment
        if let Some(spot) = m.ext.goal {
            let at = (spot.0 as f32 + 0.5, spot.2 as f32 + 0.5);
            let there = (at.0 - m.pos.0).powi(2) + (at.1 - m.pos.2).powi(2) < 0.5
                && (m.pos.1 - (spot.1 + 1) as f32).abs() < 0.8;
            if there {
                m.set_flag(F_SITTING, true);
                if self.mob_rng.below(1200) == 0 {
                    m.ext.goal = None;
                    m.set_flag(F_SITTING, false);
                }
                self.habit_still(m);
                return true;
            }
            if self.mob_rng.below(400) == 0 {
                m.ext.goal = None;
                return false;
            }
            let speed = ground_speed(m.movement());
            self.habit_walk(m, at, speed);
            // (un saut pour monter sur le bloc)
            if m.on_ground && (at.0 - m.pos.0).powi(2) + (at.1 - m.pos.2).powi(2) < 2.0 {
                m.vel.1 = 0.42;
            }
            return true;
        }
        if self.mob_rng.below(600) == 0 {
            let (x, y, z) = (
                m.pos.0.floor() as i32,
                m.pos.1.floor() as i32,
                m.pos.2.floor() as i32,
            );
            let air = self.world.air;
            'find: for dx in -6..=6 {
                for dz in -6..=6 {
                    for dy in -1..=1 {
                        let p = (x + dx, y + dy, z + dz);
                        let name = self
                            .block_name_of(self.world.get(p.0, p.1, p.2))
                            .unwrap_or_default();
                        let seat = name.ends_with("chest")
                            || name == "minecraft:bed"
                            || name.ends_with("furnace")
                            || name.ends_with("smoker");
                        if seat && self.world.get(p.0, p.1 + 1, p.2) == air {
                            m.ext.goal = Some(p);
                            break 'find;
                        }
                    }
                }
            }
        }
        false
    }

    // --- Enderman -------------------------------------------------------------------------

    /// L'enderman prend un bloc de temps en temps et le repose plus loin ; la pluie et l'eau
    /// le font se téléporter.
    fn enderman_habits(&mut self, m: &mut Mob) -> bool {
        let (x, y, z) = (
            m.pos.0.floor() as i32,
            m.pos.1.floor() as i32,
            m.pos.2.floor() as i32,
        );
        let wet = self.mob_water(m.pos.0, m.pos.1 + 0.5, m.pos.2) || self.rained_on((x, y + 2, z));
        if wet && self.mob_rng.below(20) == 0 {
            for _ in 0..16 {
                let (bx, bz) = (
                    x + self.mob_rng.below(33) as i32 - 16,
                    z + self.mob_rng.below(33) as i32 - 16,
                );
                if let Some(by) = self.surface_y(bx, bz, y) {
                    if !self.mob_water(bx as f32 + 0.5, by as f32 + 0.5, bz as f32 + 0.5)
                        && self.mob_free(bx, by + 2, bz)
                        && !self.rained_on((bx, by + 3, bz))
                    {
                        self.send_near(
                            m.pos,
                            bedrock::ID_LEVEL_SOUND_EVENT,
                            &bedrock::level_sound(
                                "teleport",
                                m.pos,
                                "minecraft:enderman",
                                false,
                                -1,
                            ),
                        );
                        m.pos = (bx as f32 + 0.5, by as f32, bz as f32 + 0.5);
                        m.sent = (f32::MAX, 0.0, 0.0);
                        m.vel = (0.0, 0.0, 0.0);
                        break;
                    }
                }
            }
            if self.tick.is_multiple_of(20) && self.mob_water(m.pos.0, m.pos.1 + 0.5, m.pos.2) {
                self.thorned.push((m.id, 1.0));
            }
        }
        if !self.cfg.mob_griefing || m.attack.is_some() {
            return false;
        }
        if m.ext.carried == 0 && self.mob_rng.below(20) == 0 {
            // Un bloc à portée de main (deux blocs autour, d'un bloc plus bas à deux plus haut)
            let p = (
                x + self.mob_rng.below(5) as i32 - 2,
                y + self.mob_rng.below(4) as i32 - 1,
                z + self.mob_rng.below(5) as i32 - 2,
            );
            let state = self.world.get(p.0, p.1, p.2);
            if self
                .block_name_of(state)
                .map(|n| enderman_takes(&n))
                .unwrap_or(false)
            {
                let air = self.world.air;
                self.change_block(p, air);
                m.ext.carried = state;
                m.mark = state as i32;
                m.refresh = true;
            }
        } else if m.ext.carried != 0 && self.mob_rng.below(2000) == 0 {
            // Reposé sur un sol plein, à l'air libre
            let p = (
                x + self.mob_rng.below(3) as i32 - 1,
                y + self.mob_rng.below(3) as i32 - 1,
                z + self.mob_rng.below(3) as i32 - 1,
            );
            let air = self.world.air;
            if self.world.get(p.0, p.1, p.2) == air
                && !self.mob_free(p.0, p.1 - 1, p.2)
                && !self.mobs_in_block(&|f, w, h| {
                    (f.0 - (p.0 as f32 + 0.5)).abs() < w / 2.0 + 0.5
                        && (f.2 - (p.2 as f32 + 0.5)).abs() < w / 2.0 + 0.5
                        && f.1 < (p.1 + 1) as f32
                        && f.1 + h > p.1 as f32
                })
            {
                let state = m.ext.carried;
                self.change_block(p, state);
                m.ext.carried = 0;
                m.mark = 0;
                m.refresh = true;
            }
        }
        false
    }

    // --- Poisson d'argent -----------------------------------------------------------------

    /// Seul, sans proie, il se glisse dans la pierre voisine (un bloc infesté).
    fn silverfish_habits(&mut self, m: &mut Mob) -> bool {
        if m.attack.is_some() || !self.cfg.mob_griefing || self.mob_rng.below(200) != 0 {
            return false;
        }
        let (x, y, z) = (
            m.pos.0.floor() as i32,
            m.pos.1.floor() as i32,
            m.pos.2.floor() as i32,
        );
        let d = self.mob_rng.below(6) as usize;
        let (dx, dy, dz) = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
            (0, -1, 0),
            (0, 1, 0),
        ][d];
        let p = (x + dx, y + dy, z + dz);
        let name = self
            .block_name_of(self.world.get(p.0, p.1, p.2))
            .unwrap_or_default();
        let Some(into) =
            infested_of(&name).and_then(|n| self.data.as_ref().and_then(|d| d.default_state(n)))
        else {
            return false;
        };
        self.change_block(p, into);
        self.kin.vanish.push(m.id);
        self.send_near(
            m.pos,
            bedrock::ID_LEVEL_EVENT,
            &bedrock::level_event(bedrock::LEVEL_EVENT_DESTROY, m.pos, into as i32),
        );
        true
    }

    /// Un bloc infesté est cassé : le poisson d'argent qui s'y cachait en sort.
    pub(in crate::server) fn infested_broken(&mut self, pos: (i32, i32, i32), name: &str) {
        if !name
            .trim_start_matches("minecraft:")
            .starts_with("infested_")
            || self.mobs.len() >= MAX_MOBS
        {
            return;
        }
        self.add_mob(
            Species::Silverfish,
            (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5),
        );
    }

    // --- Sorcière et marchand -------------------------------------------------------------

    /// La sorcière boit : soin quand elle est blessée (quatre points), résistance au feu
    /// quand elle brûle. Le temps de boire (1,6 seconde), elle ne bouge pas.
    fn witch_drinks(&mut self, m: &mut Mob) -> bool {
        if m.ext.charge > 0 {
            m.ext.charge -= 1;
            if m.ext.charge == 0 {
                match m.ext.state {
                    1 => m.health = (m.health + 4.0).min(m.max_health),
                    2 => {
                        m.fire_until = 0;
                        m.ext.timer = 3600;
                    }
                    _ => {}
                }
                m.ext.state = 0;
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("drink", m.pos, "minecraft:witch", false, -1),
                );
                self.send_to_viewers(
                    m.id,
                    bedrock::ID_UPDATE_ATTRIBUTES,
                    &bedrock::health_attribute(m.id, m.health, m.max_health),
                );
            }
            self.habit_still(m);
            return true;
        }
        // (résistance au feu bue : trois minutes sans brûler)
        if m.ext.timer > 0 {
            m.ext.timer -= 1;
            m.fire_until = 0;
        }
        let want = if m.burning && m.ext.timer == 0 {
            2
        } else if m.health < m.max_health * 0.75 && self.mob_rng.below(20) == 0 {
            1
        } else {
            0
        };
        if want != 0 {
            m.ext.state = want;
            m.ext.charge = 32;
        }
        false
    }

    /// Le marchand ambulant boit une potion d'invisibilité à la nuit tombée, et du lait au
    /// matin pour redevenir visible.
    fn trader_drinks(&mut self, m: &mut Mob) -> bool {
        let night = !self.daytime();
        if night != m.has_flag(F_INVISIBLE) && (self.tick + m.id as u64).is_multiple_of(100) {
            m.set_flag(F_INVISIBLE, night);
            self.send_near(
                m.pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("drink", m.pos, "minecraft:wandering_trader", false, -1),
            );
        }
        false
    }

    // --- Loup, axolotl, golem ---------------------------------------------------------------

    /// Le loup apprivoisé quémande : tête penchée vers un joueur à huit blocs qui tient un os
    /// ou de la viande.
    fn wolf_begs(&mut self, m: &mut Mob) -> bool {
        if !(self.tick + m.id as u64).is_multiple_of(10) {
            return false;
        }
        const TREATS: [&str; 9] = [
            "bone",
            "beef",
            "cooked_beef",
            "porkchop",
            "cooked_porkchop",
            "chicken",
            "cooked_chicken",
            "mutton",
            "cooked_mutton",
        ];
        let beggar = m.attack.is_none() && !m.baby();
        let target = beggar
            .then(|| {
                self.clients
                    .values()
                    .filter(|c| {
                        c.joined
                            && c.dead.is_none()
                            && (c.pos.0 - m.pos.0).powi(2) + (c.pos.2 - m.pos.2).powi(2) < 8.0 * 8.0
                    })
                    .find(|c| TREATS.contains(&self.held_name(c).as_str()))
                    .map(|c| c.pos)
            })
            .flatten();
        m.set_flag(F_INTERESTED, target.is_some());
        if let Some(p) = target {
            m.yaw = (-(p.0 - m.pos.0))
                .atan2(p.2 - m.pos.2)
                .to_degrees()
                .rem_euclid(360.0);
        }
        false
    }

    /// Axolotl blessé dans l'eau (moins de la moitié de sa vie) : il fait le mort dix secondes
    /// et se soigne (régénération), une fois par minute au plus.
    fn axolotl_plays_dead(&mut self, m: &mut Mob) -> bool {
        m.ext.timer = m.ext.timer.saturating_sub(1);
        if m.ext.charge > 0 {
            m.ext.charge -= 1;
            if m.ext.charge.is_multiple_of(50) {
                m.health = (m.health + 1.0).min(m.max_health);
            }
            m.set_flag(F_PLAYING_DEAD, m.ext.charge > 0);
            m.attack = None;
            m.vel = (0.0, m.vel.1.min(0.0), 0.0);
            return true;
        }
        let hurt = self.tick.saturating_sub(m.hurt_tick) < 2;
        if hurt
            && m.health < m.max_health / 2.0
            && m.ext.timer == 0
            && self.mob_water(m.pos.0, m.pos.1 + 0.2, m.pos.2)
            && self.mob_rng.below(3) == 0
        {
            m.ext.charge = 200;
            m.ext.timer = 1200;
            m.set_flag(F_PLAYING_DEAD, true);
        }
        false
    }

    /// Le golem de fer tend un coquelicot à un villageois voisin, de temps en temps.
    fn golem_flower(&mut self, m: &mut Mob) -> bool {
        if m.ext.charge > 0 {
            m.ext.charge -= 1;
            if m.ext.charge == 0 {
                self.send_to_viewers(
                    m.id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(m.id, bedrock::EVENT_GOLEM_WITHDRAW_FLOWER, 0),
                );
            }
            return false;
        }
        if m.attack.is_none() && self.daytime() && self.mob_rng.below(8000) == 0 {
            let villager = self.mobs.values().any(|v| {
                v.species == Species::Villager
                    && v.dead.is_none()
                    && (v.pos.0 - m.pos.0).powi(2) + (v.pos.2 - m.pos.2).powi(2) < 6.0 * 6.0
            });
            if villager {
                m.ext.charge = 400;
                self.send_to_viewers(
                    m.id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(m.id, bedrock::EVENT_GOLEM_OFFER_FLOWER, 0),
                );
            }
        }
        false
    }

    // --- Frai de grenouille ----------------------------------------------------------------

    /// La grenouille pond du frai sur l'eau la plus proche (8 blocs) : une source d'eau sous
    /// un bloc d'air. Vrai si elle a pondu.
    pub(super) fn lay_frogspawn(&mut self, at: (f32, f32, f32)) -> bool {
        let Some(spawn) = self
            .data
            .as_ref()
            .and_then(|d| d.default_state("minecraft:frog_spawn"))
        else {
            return false;
        };
        let water = self.world.generator().blocks.water;
        let air = self.world.air;
        let (x, y, z) = (
            at.0.floor() as i32,
            at.1.floor() as i32,
            at.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        for dx in -8..=8 {
            for dz in -8..=8 {
                for dy in -3..=2 {
                    let p = (x + dx, y + dy, z + dz);
                    if self.world.get(p.0, p.1, p.2) == water
                        && self.world.get(p.0, p.1 + 1, p.2) == air
                    {
                        let d = dx * dx + dy * dy + dz * dz;
                        if best.map(|b| d < b.1).unwrap_or(true) {
                            best = Some(((p.0, p.1 + 1, p.2), d));
                        }
                    }
                }
            }
        }
        let Some((spot, _)) = best else { return false };
        self.change_block(spot, spawn);
        let pos = (spot.0 as f32 + 0.5, spot.1 as f32, spot.2 as f32 + 0.5);
        self.send_near(
            pos,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("lay_spawn", pos, "minecraft:frog", false, -1),
        );
        true
    }

    /// Le frai éclot (une fois sur cinq à son tour, soit quelques minutes) : deux à six
    /// têtards dans l'eau en dessous.
    pub(in crate::server) fn frogspawn_tick(&mut self, pos: (i32, i32, i32)) {
        if self.mob_rng.below(5) != 0 {
            return;
        }
        let air = self.world.air;
        self.change_block(pos, air);
        let at = (pos.0 as f32 + 0.5, pos.1 as f32 - 0.8, pos.2 as f32 + 0.5);
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("hatch", at, "minecraft:frog_spawn", false, -1),
        );
        for _ in 0..2 + self.mob_rng.below(5) {
            if self.mobs.len() >= MAX_MOBS {
                break;
            }
            let (ox, oz) = (
                (self.mob_rng.unit() as f32 - 0.5) * 0.6,
                (self.mob_rng.unit() as f32 - 0.5) * 0.6,
            );
            let id = self.add_mob(Species::Tadpole, (at.0 + ox, at.1, at.2 + oz));
            if let Some(t) = self.mobs.get_mut(&id) {
                t.age = -GROW_TICKS;
            }
        }
    }

    /// Données d'entité des manies : le bloc que porte l'enderman (donnée 23).
    pub(super) fn habits_meta(m: &Mob) -> Vec<(u32, bedrock::Meta)> {
        match m.species {
            Species::Enderman if m.ext.carried != 0 => {
                vec![(23, bedrock::Meta::Int(m.ext.carried as i32))]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panda_genes_follow_the_game() {
        assert_eq!(panda_personality(0, 12), PANDA_LAZY);
        assert_eq!(panda_personality(1, 0), PANDA_WORRIED);
        assert_eq!(panda_personality(2, 9), PANDA_PLAYFUL);
        assert_eq!(panda_personality(3, 3), PANDA_AGGRESSIVE);
        // (faible et brun : récessifs, il faut les deux gènes)
        assert_eq!(panda_personality(5, 6), PANDA_WEAK);
        assert_eq!(panda_personality(5, 12), PANDA_NORMAL);
        assert_eq!(panda_personality(8, 9), PANDA_BROWN);
        assert_eq!(panda_personality(9, 1), PANDA_NORMAL);
        assert_eq!(panda_personality(14, 14), PANDA_NORMAL);
    }

    #[test]
    fn endermen_and_silverfish_know_their_blocks() {
        assert!(
            enderman_takes("minecraft:grass_block")
                && enderman_takes("poppy")
                && !enderman_takes("minecraft:stone")
        );
        assert_eq!(
            infested_of("minecraft:stone_bricks"),
            Some("minecraft:infested_stone_bricks")
        );
        assert_eq!(infested_of("minecraft:dirt"), None);
        assert_eq!(CAT_GIFTS.iter().map(|g| g.1).sum::<u32>(), 62);
    }
}
