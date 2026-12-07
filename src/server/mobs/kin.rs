//! Les créatures arrivées plus tard dans le jeu, et ce qui les fait naître.
//!
//! Comme dans le jeu (valeurs des fiches `entities/` du pack de comportement) :
//! - **gardien** et **grand gardien** : ils nagent, visent le joueur qu'ils voient à 16 blocs et
//!   le frappent de leur rayon au bout de trois secondes (deux pour le grand) ; leurs piquants
//!   blessent qui les frappe au corps à corps quand ils ne bougent pas. Le grand gardien jette
//!   chaque minute la fatigue de minage III (cinq minutes) aux joueurs à 50 blocs ;
//! - **shulker** : accroché à son bloc, il s'ouvre pour tirer des balles à tête chercheuse qui
//!   font léviter dix secondes ; fermé, sa carapace arrête l'essentiel des coups. Blessé, il se
//!   téléporte parfois ; une teinture change sa couleur ;
//! - **breeze** : il bondit autour de sa proie et lui lance des charges de vent ; les
//!   projectiles ne l'atteignent pas ;
//! - **vex** : il vole à travers les murs, fonce sur sa proie et meurt au bout de 30 à 119
//!   secondes ; l'évocateur en appelle trois à la fois ;
//! - **grinceur** : né la nuit d'un cœur de grinceur des jardins pâles, il ne bouge pas tant
//!   qu'un joueur le regarde ; tant que son cœur bat, les coups ne le tuent pas ; cœur cassé
//!   ou jour levé, il tombe en poussière ;
//! - **golem de cuivre** : bâti d'une citrouille sculptée sur un bloc de cuivre (qui devient un
//!   coffre en cuivre), il porte les objets des coffres en cuivre vers les coffres voisins, et
//!   s'oxyde avec le temps (la hache le décape, le rayon de miel le cire) ;
//! - **happy ghast** : le ghast desséché posé dans l'eau éclot en petit, qui grandit aux boules
//!   de neige ; adulte et harnaché, il se monte et vole où on le mène ;
//! - **nautile** et **nautile zombie** : le nautile s'apprivoise au poisson-globe, se selle et se
//!   monte sous l'eau ; le nautile zombie fond sur les joueurs, un noyé sur le dos ;
//! - **chameau momifié** : la nuit au désert, avec un zombie momifié et un desséché sur le dos ;
//! - **desséché** : squelette du désert dont les flèches affaiblissent ;
//! - **cube de soufre** : petit cube paisible qui grandit aux boules de slime.
//!
//! Les générateurs des chambres des épreuves s'éveillent aussi ici : à l'approche d'un joueur,
//! ils font apparaître leurs créatures (dont le breeze), puis lâchent une récompense.

use super::*;
use crate::server::effects;

/// Ce que ces créatures ont en propre (champ `ext` de `Mob`). Rien n'est enregistré qui ne
/// se retrouve pas de lui-même au chargement (le shulker se raccroche au bloc sous lui, le
/// grinceur à son cœur par `station`).
#[derive(Clone, Default)]
pub(in crate::server) struct Ext {
    /// Préparée (premier passage : vie du vex, couleur du shulker…)
    pub ready: bool,
    /// Créature sur laquelle elle est montée (noyé sur un nautile zombie, zombie momifié et
    /// desséché sur un chameau momifié)
    pub vehicle: Option<i64>,
    /// Ticks qui lui restent à vivre (vex) ; 0 : sans limite
    pub life: u32,
    /// Ticks de charge (rayon du gardien), ou avant le prochain tir (shulker)
    pub charge: u32,
    /// Ouverture du shulker (0 fermé, 30 entrouvert, 100 grand ouvert), et la dernière envoyée
    pub peek: i32,
    pub sent_peek: i32,
    /// Compte à rebours à tout faire : prochain saut du breeze, prochaine malédiction du grand
    /// gardien, prochain coffre du golem de cuivre
    pub timer: u32,
    /// Évocateur : ticks avant d'appeler des vex ; vex : son évocateur
    pub summon: u32,
    pub master: Option<i64>,
    /// État montré au jeu par une propriété d'entité (oxydation du golem, état du grinceur), et
    /// le dernier envoyé
    pub state: u8,
    pub sent_state: u8,
    /// Golem de cuivre : ce qu'il fait au coffre (0 rien, 1 prend, 2 prend sans rien, 3 pose,
    /// 4 pose sans place), ciré
    pub chest: u8,
    pub waxed: bool,
    /// Golem de cuivre : la pile qu'il porte, et le coffre où il va
    pub carry: Option<inventory::ItemStack>,
    pub goal: Option<(i32, i32, i32)>,
    /// Raid auquel il prend part (numéro), et s'il en porte la bannière
    pub raid: Option<u32>,
    pub captain: bool,
    /// Créature qu'il attaque (pillard contre villageois, golem de fer contre monstre)
    pub foe: Option<i64>,
    /// En fuite devant ce qu'elle craint : sens de la fuite, ticks avant de regarder à nouveau
    pub flee: Option<(f32, f32)>,
    /// Indicateurs d'entité des manies (0 à 63, puis 64 à 127), bloc porté (enderman)
    pub flags: u64,
    pub flags2: u64,
    pub carried: u32,
    /// Boss : phase (voir `boss.rs`), point visé, ticks dans la phase
    pub phase: u8,
    pub aim_at: Option<(f32, f32, f32)>,
    pub phase_ticks: u32,
}

/// Ce que le monde garde pour ces créatures : générateurs des épreuves, cœurs de grinceur,
/// raids et combat contre l'Ender Dragon.
#[derive(Default)]
pub(in crate::server) struct KinWorld {
    pub trials: HashMap<(i32, i32, i32), Trial>,
    /// Cœurs de grinceur vus près des joueurs (et le grinceur qu'ils ont fait naître)
    pub hearts: HashMap<(i32, i32, i32), Option<i64>>,
    pub raids: Vec<super::Raid>,
    /// Créatures à changer d'espèce (zombie villageois guéri, zombie noyé…)
    pub converts: Vec<(i64, Species)>,
    /// Créatures qui disparaissent sans mourir (poisson d'argent caché dans la pierre)
    pub vanish: Vec<i64>,
    pub omens: super::raids::Omens,
    pub next_raid: u32,
    pub fight: super::boss::Fight,
}

/// Un générateur des épreuves éveillé.
#[derive(Clone, Debug, Default)]
pub(in crate::server) struct Trial {
    /// Créatures qu'il fait apparaître encore en vie
    pub alive: Vec<i64>,
    /// Créatures déjà apparues dans cette vague, et le total de la vague
    pub spawned: u32,
    pub total: u32,
    /// Prochaine apparition, et fin du repos qui suit la récompense
    pub next: u64,
    pub cooldown_until: u64,
    /// Joueurs qui ont pris part à la vague (une clé chacun)
    pub players: Vec<SocketAddr>,
}

/// Le générateur des épreuves fait-il naître des créatures à moins de 14 blocs d'un joueur
/// (« required_player_range » du jeu).
const TRIAL_RANGE: f32 = 14.0;
/// Repos d'un générateur après sa récompense : trente minutes
const TRIAL_COOLDOWN: u64 = 36_000;

/// Créature d'un générateur des épreuves, d'après sa place (le jeu en choisit une par salle) :
/// les monstres des chambres, dont le breeze.
pub(in crate::server) fn trial_species(pos: (i32, i32, i32)) -> Species {
    const KINDS: [Species; 11] = [
        Species::Breeze,
        Species::Zombie,
        Species::Skeleton,
        Species::Spider,
        Species::CaveSpider,
        Species::Husk,
        Species::Stray,
        Species::Slime,
        Species::Silverfish,
        Species::Bogged,
        Species::Breeze,
    ];
    let h = (pos.0 as i64).wrapping_mul(73_856_093)
        ^ (pos.1 as i64).wrapping_mul(19_349_663)
        ^ (pos.2 as i64).wrapping_mul(83_492_791);
    KINDS[h.rem_euclid(KINDS.len() as i64) as usize]
}

/// Couleur d'un shulker teint : la variante du jeu d'après l'ordre des teintures (blanc 15 … noir 0).
pub(in crate::server) fn shulker_variant(dye: &str) -> Option<i32> {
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
    let color = dye.strip_suffix("_dye")?;
    let color = if color == "silver" {
        "light_gray"
    } else {
        color
    };
    COLORS
        .iter()
        .position(|c| *c == color)
        .map(|i| 15 - i as i32)
}

/// Le joueur regarde-t-il ce point ? (de ses yeux, dans un cône d'une soixantaine de degrés)
pub(in crate::server) fn looks_at(
    eye: (f32, f32, f32),
    yaw: f32,
    pitch: f32,
    at: (f32, f32, f32),
) -> bool {
    let (dx, dy, dz) = (at.0 - eye.0, at.1 - eye.1, at.2 - eye.2);
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    if d < 0.01 {
        return true;
    }
    // (orientation du jeu : 0 vers le sud (+z), 90 vers l'ouest (-x) ; tangage positif vers le bas)
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    let look = (-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
    (look.0 * dx + look.1 * dy + look.2 * dz) / d > 0.85
}

impl Server {
    pub(super) fn kin_fair(c: &Client) -> bool {
        c.joined && c.stage == Stage::InGame && c.dead.is_none() && c.mode.takes_damage()
    }

    /// Ce que fait une de ces créatures à son tick, avant le reste de sa vie. Vrai si elle a
    /// bougé d'elle-même (la marche et le vol ordinaires sont alors sautés).
    pub(super) fn kin_tick(&mut self, m: &mut Mob, players: &[((f32, f32, f32), String)]) -> bool {
        if !m.ext.ready {
            m.ext.ready = true;
            self.kin_prepare(m);
        }
        if m.ext.vehicle.is_some() {
            if self.ride_tick(m) {
                return true;
            }
        }
        match m.species {
            Species::Shulker => {
                self.shulker_tick(m);
                true
            }
            Species::Creaking => self.creaking_tick(m),
            Species::Vex => {
                // Au bout de sa vie, il se désagrège : un point de dégâts par seconde
                if m.ext.life > 0 {
                    m.ext.life -= 1;
                } else if self.tick % 20 == (m.id.rem_euclid(20)) as u64 {
                    self.thorned.push((m.id, 1.0));
                }
                false
            }
            Species::Breeze => {
                self.breeze_hop(m);
                false
            }
            Species::ElderGuardian => {
                self.elder_curse(m);
                false
            }
            Species::CopperGolem => self.copper_tick(m),
            Species::ZombieNautilus | Species::Nautilus => {
                // (apprivoisé, il ne s'en prend plus à personne)
                if m.tamed && m.custom.is_none() && m.custom_hostile != Some(None) {
                    m.custom_hostile = Some(None);
                    m.attack = None;
                }
                false
            }
            Species::CamelHusk => self.steer_for_riders(m),
            // Zombie villageois : sa faiblesse passe, sa guérison avance
            Species::ZombieVillager => {
                m.ext.timer = m.ext.timer.saturating_sub(1);
                if m.ext.charge > 0 {
                    m.ext.charge -= 1;
                    if m.ext.charge == 0 {
                        self.kin.converts.push((m.id, Species::Villager));
                    }
                }
                self.habits_tick(m)
            }
            // Zombie (ou zombie momifié) la tête sous l'eau : au bout de trente secondes il
            // commence à se noyer, et quinze secondes plus tard il devient noyé (zombie)
            Species::Zombie | Species::Husk => {
                let (_, h) = m.size();
                if self.mob_water(m.pos.0, m.pos.1 + h * 0.9, m.pos.2) {
                    m.ext.timer += 1;
                    if m.ext.timer == 900 {
                        self.kin.converts.push((
                            m.id,
                            if m.species == Species::Husk {
                                Species::Zombie
                            } else {
                                Species::Drowned
                            },
                        ));
                    }
                } else if m.ext.timer < 600 {
                    m.ext.timer = 0;
                }
                self.habits_tick(m)
            }
            Species::Wither | Species::EnderDragon => {
                self.boss_tick(m, players);
                true
            }
            // (le cristal de l'End ne bouge pas : le jeu le fait tourner)
            Species::EndCrystal => {
                m.vel = (0.0, 0.0, 0.0);
                true
            }
            _ => self.habits_tick(m),
        }
    }

    /// Premier passage d'une créature : ce qui ne tient pas dans `add_mob`.
    fn kin_prepare(&mut self, m: &mut Mob) {
        match m.species {
            // (« minecraft:timer » de la fiche du vex : 30 à 119 secondes)
            Species::Vex if m.ext.life == 0 => m.ext.life = 20 * (30 + self.mob_rng.below(90)),
            // (un Wither rechargé du disque a fini de naître)
            Species::Wither if m.ext.timer == 0 => m.ext.phase = 1,
            Species::Shulker => {
                if m.variant == 0 {
                    m.variant = 16;
                    m.refresh = true;
                }
                // Il se tient au milieu de son bloc, accroché à celui d'en dessous
                let cell = (
                    m.pos.0.floor() as i32,
                    (m.pos.1 + 0.01).floor() as i32,
                    m.pos.2.floor() as i32,
                );
                m.pos = (cell.0 as f32 + 0.5, cell.1 as f32, cell.2 as f32 + 0.5);
                m.station = Some((cell.0, cell.1 - 1, cell.2));
                m.ext.charge = 20 + self.mob_rng.below(40);
            }
            Species::ElderGuardian => m.ext.timer = 1200,
            // (oxydation et cire gardées dans la variante et la marque, qui sont enregistrées)
            Species::CopperGolem => {
                m.ext.timer = 60;
                m.ext.state = m.variant.clamp(0, 3) as u8;
                m.ext.waxed = m.mark != 0;
            }
            _ => self.habits_prepare(m),
        }
    }

    /// Cavalier d'une autre créature : il reste sur son dos (et frappe ou tire de là). Faux
    /// s'il vient d'en descendre (sa monture est morte ou partie).
    fn ride_tick(&mut self, m: &mut Mob) -> bool {
        let Some(v) = m.ext.vehicle else { return false };
        let mount = self
            .mobs
            .get(&v)
            .filter(|o| o.dead.is_none())
            .map(|o| (o.pos, o.yaw, o.species));
        let Some((at, yaw, kind)) = mount else {
            m.ext.vehicle = None;
            m.sent = (f32::MAX, 0.0, 0.0);
            self.send_to_viewers(
                m.id,
                bedrock::ID_SET_ACTOR_LINK,
                &bedrock::set_actor_link(v, m.id, bedrock::LINK_REMOVE, true),
            );
            return false;
        };
        // Deux places sur le chameau momifié : le premier devant, le second derrière
        let back = kind == Species::CamelHusk
            && self
                .mobs
                .values()
                .any(|o| o.ext.vehicle == Some(v) && o.id < m.id && o.dead.is_none());
        let seat = match kind {
            Species::CamelHusk => (0.0, 1.905, if back { -0.5 } else { 0.5 }),
            _ => (0.0, 0.925, -0.2),
        };
        let (s, c) = (yaw.to_radians().sin(), yaw.to_radians().cos());
        m.pos = (at.0 - s * seat.2, at.1 + seat.1, at.2 + c * seat.2);
        m.vel = (0.0, 0.0, 0.0);
        m.on_ground = true;
        // Il vise et frappe de là où il est (sa monture le porte vers sa proie)
        if let Some((damage, sight, name)) = m.hostile() {
            let _ = self.hostile_think(m, damage, sight, name);
        }
        m.target = None;
        m.path.clear();
        if self.tick.wrapping_add(m.id as u64).is_multiple_of(20) {
            let link = bedrock::set_actor_link(v, m.id, bedrock::LINK_RIDER, true);
            let data = bedrock::set_actor_data(
                m.id,
                &[(
                    bedrock::META_SEAT_POSITION,
                    bedrock::Meta::Vec3(seat.0, seat.1, seat.2),
                )],
            );
            self.send_to_viewers(m.id, bedrock::ID_SET_ACTOR_LINK, &link);
            self.send_to_viewers(m.id, bedrock::ID_SET_ACTOR_DATA, &data);
        }
        true
    }

    /// Fait monter une créature sur une autre (sans joueur).
    pub(super) fn mount_on(&mut self, rider: i64, vehicle: i64) {
        if let Some(r) = self.mobs.get_mut(&rider) {
            r.ext.vehicle = Some(vehicle);
            r.ext.ready = true;
        }
        self.send_to_viewers(
            rider,
            bedrock::ID_SET_ACTOR_LINK,
            &bedrock::set_actor_link(vehicle, rider, bedrock::LINK_RIDER, true),
        );
    }

    /// Monture de créatures hostiles (chameau momifié) : elle porte ses cavaliers vers celui
    /// qu'ils attaquent. Vrai si elle s'est déplacée.
    fn steer_for_riders(&mut self, m: &mut Mob) -> bool {
        if m.rider.is_some() {
            return false;
        }
        let prey = self
            .mobs
            .values()
            .filter(|o| o.ext.vehicle == Some(m.id) && o.dead.is_none())
            .find_map(|o| match o.attack {
                Some(Prey::Player(a)) => Some(a),
                _ => None,
            });
        let Some(p) = prey
            .and_then(|a| self.clients.get(&a))
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
        else {
            return false;
        };
        let (dx, dz) = (p.0 - m.pos.0, p.2 - m.pos.2);
        let d = (dx * dx + dz * dz).sqrt();
        m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
        // (les cavaliers tirent de loin : la monture s'arrête à quelques blocs)
        let speed = if d > 6.0 {
            ground_speed(m.movement() * 2.0)
        } else {
            0.0
        };
        m.vel.0 = dx / d.max(0.1) * speed;
        m.vel.2 = dz / d.max(0.1) * speed;
        self.mob_physics(m);
        true
    }

    // --- Gardiens ---------------------------------------------------------------------

    /// Gardien et grand gardien : leur rayon. Vrai s'ils ont une cible (sinon ils nagent
    /// comme un poisson).
    pub(super) fn guardian_think(
        &mut self,
        m: &mut Mob,
        speed: f32,
        players: &[((f32, f32, f32), String)],
    ) {
        let Some((damage, sight, name)) = m.hostile() else {
            self.drift(m, speed, players);
            return;
        };
        let (_, h) = m.size();
        let eye = (m.pos.0, m.pos.1 + h * 0.5, m.pos.2);
        let chest = |c: &Client| (c.pos.0, c.pos.1 - EYE + 1.0, c.pos.2);
        let in_reach = |s: &Self, c: &Client| {
            let p = chest(c);
            let d2 = (p.0 - eye.0).powi(2) + (p.1 - eye.1).powi(2) + (p.2 - eye.2).powi(2);
            Self::kin_fair(c) && d2 < sight * sight && s.clear_shot(eye, p)
        };
        // Sa cible, tant qu'il la voit ; sinon le joueur le plus proche qu'il voit
        let mut prey = match m.attack {
            Some(Prey::Player(a)) => self
                .clients
                .get(&a)
                .filter(|c| in_reach(self, c))
                .map(|c| (a, c.id, chest(c))),
            _ => None,
        };
        if prey.is_none() {
            prey = self
                .clients
                .iter()
                .filter(|(_, c)| in_reach(self, c))
                .min_by(|a, b| {
                    let d = |c: &Client| (c.pos.0 - eye.0).powi(2) + (c.pos.2 - eye.2).powi(2);
                    d(a.1).total_cmp(&d(b.1))
                })
                .map(|(a, c)| (*a, c.id, chest(c)));
        }
        let Some((a, pid, p)) = prey else {
            if m.aim != 0 || m.attack.is_some() {
                m.aim = 0;
                m.attack = None;
                m.ext.charge = 0;
                m.refresh = true;
            }
            self.drift(m, speed, players);
            return;
        };
        if m.aim != pid {
            // (le jeu trace le rayon vers la cible annoncée dans les données d'entité)
            m.aim = pid;
            m.attack = Some(Prey::Player(a));
            m.ext.charge = 0;
            m.refresh = true;
        }
        m.yaw = (-(p.0 - m.pos.0))
            .atan2(p.2 - m.pos.2)
            .to_degrees()
            .rem_euclid(360.0);
        // Il charge sans bouger (ou presque), puis frappe
        m.vel = (m.vel.0 * 0.5, m.vel.1 * 0.5, m.vel.2 * 0.5);
        m.ext.charge += 1;
        let full = if m.species == Species::ElderGuardian {
            60
        } else {
            80
        };
        if m.ext.charge >= full {
            m.ext.charge = 0;
            self.hurt(&a, damage, Cause::Mob(name));
        }
    }

    /// Le grand gardien : chaque minute, la fatigue de minage III pour cinq minutes aux joueurs
    /// à 50 blocs qui ne l'ont pas déjà (et son spectre devant leurs yeux).
    fn elder_curse(&mut self, m: &mut Mob) {
        m.ext.timer = m.ext.timer.saturating_sub(1);
        if m.ext.timer > 0 {
            return;
        }
        m.ext.timer = 1200;
        let tick = self.tick;
        let cursed: Vec<(SocketAddr, (f32, f32, f32))> = self
            .clients
            .iter()
            .filter(|(_, c)| Self::kin_fair(c))
            .filter(|(_, c)| {
                (c.pos.0 - m.pos.0).powi(2)
                    + (c.pos.1 - EYE - m.pos.1).powi(2)
                    + (c.pos.2 - m.pos.2).powi(2)
                    < 50.0 * 50.0
            })
            .filter(|(_, c)| {
                !c.effects
                    .iter()
                    .any(|e| e.0 == effects::MINING_FATIGUE && e.1 >= 2 && e.2 > tick + 1200)
            })
            .map(|(a, c)| (*a, c.pos))
            .collect();
        for (a, at) in cursed {
            self.give_effect(&a, effects::MINING_FATIGUE, 2, 6000, true);
            self.send(
                &a,
                bedrock::ID_LEVEL_EVENT,
                &bedrock::level_event(bedrock::LEVEL_EVENT_GUARDIAN_CURSE, at, 0),
            );
        }
    }

    // --- Shulker ----------------------------------------------------------------------

    /// Le shulker : accroché à son bloc, il s'ouvre et tire sur le joueur qu'il voit.
    fn shulker_tick(&mut self, m: &mut Mob) {
        m.vel = (0.0, 0.0, 0.0);
        m.target = None;
        // Son bloc a disparu : il se téléporte ailleurs
        if let Some((x, y, z)) = m.station {
            if self.world.is_ready(x >> 4, z >> 4) && self.mob_free(x, y, z) {
                self.shulker_blink(m);
            }
        }
        let eye = (m.pos.0, m.pos.1 + 0.5, m.pos.2);
        let prey = self
            .clients
            .iter()
            .filter(|(_, c)| Self::kin_fair(c))
            .map(|(a, c)| (*a, (c.pos.0, c.pos.1 - EYE + 1.0, c.pos.2)))
            .filter(|(_, p)| {
                (p.0 - eye.0).powi(2) + (p.1 - eye.1).powi(2) + (p.2 - eye.2).powi(2) < 16.0 * 16.0
            })
            .filter(|(_, p)| self.clear_shot(eye, *p))
            .min_by(|a, b| {
                let d = |p: &(f32, f32, f32)| (p.0 - eye.0).powi(2) + (p.2 - eye.2).powi(2);
                d(&a.1).total_cmp(&d(&b.1))
            });
        m.attack = prey.map(|(a, _)| Prey::Player(a));
        if let Some((a, p)) = prey {
            m.yaw = (-(p.0 - m.pos.0))
                .atan2(p.2 - m.pos.2)
                .to_degrees()
                .rem_euclid(360.0);
            m.ext.peek = 30;
            m.ext.charge = m.ext.charge.saturating_sub(1);
            if m.ext.charge == 0 {
                // (« ranged_attack » du jeu : une balle toutes les 1 à 5,5 secondes)
                m.ext.charge = 20 + self.mob_rng.below(90);
                self.shulker_bullet(m, a, eye);
            }
        } else {
            // Seul, il s'entrouvre de temps en temps
            if m.ext.peek == 0 && self.mob_rng.below(200) == 0 {
                m.ext.peek = 30;
                m.ext.timer = 40 + self.mob_rng.below(60);
            } else if m.ext.peek > 0 {
                m.ext.timer = m.ext.timer.saturating_sub(1);
                if m.ext.timer == 0 {
                    m.ext.peek = 0;
                }
            }
        }
        if m.ext.peek != m.ext.sent_peek {
            m.ext.sent_peek = m.ext.peek;
            let data = bedrock::set_actor_data(
                m.id,
                &[(bedrock::META_PEEK, bedrock::Meta::Int(m.ext.peek))],
            );
            self.send_to_viewers(m.id, bedrock::ID_SET_ACTOR_DATA, &data);
        }
    }

    /// Balle de shulker : elle part de sa coquille et suit sa cible.
    fn shulker_bullet(&mut self, m: &Mob, at: SocketAddr, from: (f32, f32, f32)) {
        let start = (from.0, from.1 + 0.6, from.2);
        if let Some(id) = self.shoot(
            "minecraft:shulker_bullet",
            start,
            (0.0, 0.15, 0.0),
            4.0,
            0.0,
            0.0,
            Some(m.id),
            "un shulker",
        ) {
            if let Some(s) = self.shots.get_mut(&id) {
                s.homing = Some(at);
            }
        }
        self.send_near(
            from,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("shoot", from, m.sound_id(), false, -1),
        );
    }

    /// Le shulker se téléporte sur un bloc libre à huit blocs au plus.
    pub(super) fn shulker_blink(&mut self, m: &mut Mob) -> bool {
        let (bx, by, bz) = (
            m.pos.0.floor() as i32,
            m.pos.1.floor() as i32,
            m.pos.2.floor() as i32,
        );
        for _ in 0..16 {
            let (x, y, z) = (
                bx + self.mob_rng.below(17) as i32 - 8,
                by + self.mob_rng.below(17) as i32 - 8,
                bz + self.mob_rng.below(17) as i32 - 8,
            );
            if !crate::world::World::in_bounds(y) || !self.world.is_ready(x >> 4, z >> 4) {
                continue;
            }
            let taken = self.mobs.values().any(|o| {
                o.id != m.id
                    && o.dead.is_none()
                    && o.pos.0.floor() as i32 == x
                    && o.pos.1.floor() as i32 == y
                    && o.pos.2.floor() as i32 == z
            });
            if !taken
                && self.mob_free(x, y, z)
                && !self.mob_free(x, y - 1, z)
                && !self.is_water(self.world.get(x, y, z))
            {
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("teleport", m.pos, m.sound_id(), false, -1),
                );
                m.pos = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
                m.station = Some((x, y - 1, z));
                m.sent = (f32::MAX, 0.0, 0.0);
                m.ext.peek = 0;
                return true;
            }
        }
        false
    }

    // --- Breeze -----------------------------------------------------------------------

    /// Le breeze bondit autour de sa proie (« jump_around_target » du jeu).
    fn breeze_hop(&mut self, m: &mut Mob) {
        m.ext.timer = m.ext.timer.saturating_sub(1);
        let Some(Prey::Player(a)) = m.attack else {
            return;
        };
        if !m.on_ground || m.ext.timer > 0 || m.knock > 0 {
            return;
        }
        let Some(p) = self
            .clients
            .get(&a)
            .map(|c| (c.pos.0, c.pos.1 - EYE, c.pos.2))
        else {
            return;
        };
        // Un point de l'autre côté ou sur le flanc de sa proie, à quelques blocs d'elle
        let angle = self.mob_rng.unit() as f32 * std::f32::consts::TAU;
        let spot = (p.0 + angle.cos() * 4.0, p.2 + angle.sin() * 4.0);
        let (dx, dz) = (spot.0 - m.pos.0, spot.1 - m.pos.2);
        let d = (dx * dx + dz * dz).sqrt().max(0.1);
        let push = (d / 14.0).min(0.6);
        m.vel = (
            dx / d * push,
            0.65 + self.mob_rng.unit() as f32 * 0.25,
            dz / d * push,
        );
        m.on_ground = false;
        m.ext.timer = 40 + self.mob_rng.below(60);
        self.send_near(
            m.pos,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("jump", m.pos, m.sound_id(), false, -1),
        );
    }

    // --- Vex et évocateur ---------------------------------------------------------------

    /// L'évocateur appelle trois vex autour de lui (huit au plus alentour). Vrai s'il l'a fait.
    pub(super) fn summon_vexes(&mut self, m: &Mob) -> bool {
        let near = self
            .mobs
            .values()
            .filter(|o| {
                o.species == Species::Vex
                    && o.dead.is_none()
                    && (o.pos.0 - m.pos.0).powi(2) + (o.pos.2 - m.pos.2).powi(2) < 16.0 * 16.0
            })
            .count();
        if near >= 8 || self.mobs.len() >= MAX_MOBS {
            return false;
        }
        self.send_near(
            m.pos,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("prepare.summon", m.pos, m.sound_id(), false, -1),
        );
        for _ in 0..3 {
            let spot = (
                m.pos.0 + self.mob_rng.unit() as f32 * 2.0 - 1.0,
                m.pos.1 + 1.0,
                m.pos.2 + self.mob_rng.unit() as f32 * 2.0 - 1.0,
            );
            let id = self.add_mob(Species::Vex, spot);
            if let Some(v) = self.mobs.get_mut(&id) {
                v.ext.master = Some(m.id);
                v.attack = m.attack;
                v.natural = m.natural;
                v.ext.raid = m.ext.raid;
            }
        }
        true
    }

    // --- Œufs d'apparition -----------------------------------------------------------------

    /// Clic sur un bloc avec un œuf d'apparition : la créature naît dessus (sur le bloc visé,
    /// ou dans l'eau visée). Vrai si l'objet tenu en était un.
    pub(in crate::server) fn use_spawn_egg(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
    ) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let held = self.held_name(c);
        let Some(species) = Species::from_egg(&held) else {
            return false;
        };
        let survival = c.mode.takes_damage();
        let creative = c.mode == crate::player::GameMode::Creative;
        // Sur un générateur de monstres, en créatif : il fera naître cette créature
        let state = self.world.get(pos.0, pos.1, pos.2);
        if creative
            && self
                .block_name_of(state)
                .map(|n| n.ends_with("mob_spawner"))
                .unwrap_or(false)
        {
            self.set_spawner_mob(pos, species.id());
            return true;
        }
        if self.mobs.len() >= MAX_MOBS {
            return true;
        }
        // (au-dessus du bloc visé, sauf si c'est de l'eau : dedans)
        let state = self.world.get(pos.0, pos.1, pos.2);
        let y = if self.is_water(state) {
            pos.1
        } else {
            pos.1 + 1
        };
        let at = (pos.0 as f32 + 0.5, y as f32, pos.2 as f32 + 0.5);
        let id = self.add_mob(species, at);
        if let Some(m) = self.mobs.get_mut(&id) {
            m.natural = false;
        }
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("spawn", at, species.id(), false, -1),
        );
        if survival {
            if let Some(c) = self.clients.get_mut(addr) {
                c.inv.consume_held();
                c.inv_touched = true;
            }
            self.send_inventory(addr);
        }
        true
    }

    /// Change la créature d'un générateur de monstres (œuf d'apparition, plugin) : elle
    /// tourne aussitôt dans la cage chez les joueurs. Faux s'il n'y a pas de générateur ici.
    pub(in crate::server) fn set_spawner_mob(&mut self, pos: (i32, i32, i32), mob: &str) -> bool {
        let is_spawner = self
            .block_name_of(self.world.get(pos.0, pos.1, pos.2))
            .map(|n| n.ends_with("mob_spawner"))
            .unwrap_or(false);
        if !is_spawner {
            return false;
        }
        match self
            .world
            .tiles
            .get_mut(pos)
            .and_then(|t| t.as_spawner_mut())
        {
            Some(t) => t.set_mob(mob),
            None => {
                self.world
                    .tiles
                    .insert(pos, Box::new(crate::tile::SpawnerTile::with_mob(mob)));
            }
        }
        for c in self.clients.values_mut() {
            c.decor_seen.remove(&pos);
        }
        true
    }

    // --- Grinceur ---------------------------------------------------------------------

    /// Le grinceur : figé quand un joueur le regarde, en poussière quand son cœur ne bat plus.
    /// Vrai s'il ne bouge pas ce tick.
    fn creaking_tick(&mut self, m: &mut Mob) -> bool {
        let day = !(13_000..23_000).contains(&self.world_time().rem_euclid(24_000));
        if let Some(heart) = m.station {
            let beating = self.world.is_ready(heart.0 >> 4, heart.2 >> 4)
                && self
                    .block_name_of(self.world.get(heart.0, heart.1, heart.2))
                    .map(|n| n.ends_with("creaking_heart"))
                    .unwrap_or(false);
            if !beating || day {
                // (cœur cassé : il meurt sans rien laisser ; au jour, il retourne à son cœur)
                self.thorned.push((m.id, 1.0e6));
                m.ext.state = 4;
                self.send_creaking_state(m);
                return true;
            }
        }
        let eye_of = |c: &Client| (c.pos.0, c.pos.1, c.pos.2);
        let (_, h) = m.size();
        let body = [
            (m.pos.0, m.pos.1 + h * 0.85, m.pos.2),
            (m.pos.0, m.pos.1 + h * 0.4, m.pos.2),
        ];
        let watched = self
            .clients
            .values()
            .filter(|c| Self::kin_fair(c))
            .any(|c| {
                let eye = eye_of(c);
                let d2 = (eye.0 - m.pos.0).powi(2) + (eye.2 - m.pos.2).powi(2);
                d2 < 32.0 * 32.0
                    && body
                        .iter()
                        .any(|b| looks_at(eye, c.yaw, c.pitch, *b) && self.clear_shot(eye, *b))
            });
        let hostile = m.attack.is_some();
        m.ext.state = match (hostile, watched) {
            (false, _) => 0,
            (true, true) => 1,
            (true, false) => 2,
        };
        self.send_creaking_state(m);
        if watched {
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            m.target = None;
            return true;
        }
        // Trop loin de son cœur : il y retourne
        if let Some(heart) = m.station {
            let (dx, dz) = (
                heart.0 as f32 + 0.5 - m.pos.0,
                heart.2 as f32 + 0.5 - m.pos.2,
            );
            if dx * dx + dz * dz > 32.0 * 32.0 {
                m.attack = None;
                m.target = Some((heart.0 as f32 + 0.5, heart.2 as f32 + 0.5));
            }
        }
        false
    }

    fn send_creaking_state(&mut self, m: &mut Mob) {
        if m.ext.state != m.ext.sent_state {
            m.ext.sent_state = m.ext.state;
            self.send_to_viewers(
                m.id,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_property(m.id, 0, m.ext.state as i32),
            );
        }
    }

    /// Les cœurs de grinceur près des joueurs : la nuit, un cœur entre deux bûches de chêne pâle
    /// fait naître son grinceur (un seul à la fois), à 16 blocs au plus, quand un joueur
    /// approche. Le jour, il s'endort.
    fn hearts_tick(&mut self, chunks: &[(i32, i32)]) {
        let Some(d) = self.data.clone() else { return };
        let is_heart = |s: u32| {
            d.block_name(s)
                .map(|n| n == "minecraft:creaking_heart")
                .unwrap_or(false)
        };
        let mut seen = Vec::new();
        for &(cx, cz) in chunks {
            seen.extend(self.world.find_blocks(cx, cz, &is_heart));
        }
        let night = (13_000..23_000).contains(&self.world_time().rem_euclid(24_000));
        self.kin.hearts.retain(|p, _| seen.contains(p));
        for heart in seen {
            let state = self.world.get(heart.0, heart.1, heart.2);
            // (il faut deux bûches de chêne pâle dans l'axe : au-dessus et au-dessous)
            let log = |s: &Self, p: (i32, i32, i32)| {
                s.block_name_of(s.world.get(p.0, p.1, p.2))
                    .map(|n| n.ends_with("pale_oak_log") || n.ends_with("pale_oak_wood"))
                    .unwrap_or(false)
            };
            let alive = log(self, (heart.0, heart.1 - 1, heart.2))
                && log(self, (heart.0, heart.1 + 1, heart.2));
            let wanted = if !alive {
                "uprooted"
            } else if night {
                "awake"
            } else {
                "dormant"
            };
            if let Some(Prop::Str(now)) = d.prop(state, "creaking_heart_state") {
                if now != wanted {
                    if let Some(next) =
                        d.with_props(state, &[("creaking_heart_state", Prop::Str(wanted.into()))])
                    {
                        self.change_block(heart, next);
                    }
                }
            }
            let child = self.kin.hearts.entry(heart).or_insert(None);
            let living =
                child.filter(|id| self.mobs.get(id).map(|m| m.dead.is_none()).unwrap_or(false));
            *child = living;
            if !night
                || !alive
                || living.is_some()
                || !self.monsters_spawn()
                || self.mobs.len() >= MAX_MOBS
            {
                continue;
            }
            let near = self
                .clients
                .values()
                .filter(|c| Self::kin_fair(c))
                .any(|c| {
                    (c.pos.0 - heart.0 as f32).powi(2) + (c.pos.2 - heart.2 as f32).powi(2)
                        < 32.0 * 32.0
                });
            if !near {
                continue;
            }
            for _ in 0..8 {
                let (x, z) = (
                    heart.0 + self.mob_rng.below(33) as i32 - 16,
                    heart.2 + self.mob_rng.below(33) as i32 - 16,
                );
                let Some(y) = self.floor_below(x, heart.1 + 8, z) else {
                    continue;
                };
                if !self.mob_free(x, y + 2, z) {
                    continue;
                }
                let id = self.add_mob(
                    Species::Creaking,
                    (x as f32 + 0.5, y as f32, z as f32 + 0.5),
                );
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.station = Some(heart);
                }
                self.kin.hearts.insert(heart, Some(id));
                break;
            }
        }
    }

    // --- Golem de cuivre ----------------------------------------------------------------

    /// Citrouille sculptée posée sur un bloc de cuivre : le bloc devient un coffre en cuivre, et
    /// un golem de cuivre (de la même oxydation) se tient devant. Vrai s'il est né.
    pub(in crate::server) fn try_build_copper_golem(&mut self, (x, y, z): (i32, i32, i32)) -> bool {
        let name = |s: &Self, p: (i32, i32, i32)| {
            s.block_name_of(s.world.get(p.0, p.1, p.2))
                .unwrap_or_default()
        };
        let head = name(self, (x, y, z));
        if head != "minecraft:carved_pumpkin" && head != "minecraft:lit_pumpkin" {
            return false;
        }
        let body = name(self, (x, y - 1, z));
        let short = body.trim_start_matches("minecraft:");
        let waxed = short.starts_with("waxed_");
        let short = short.trim_start_matches("waxed_");
        let stage = match short {
            "copper_block" => 0,
            "exposed_copper" => 1,
            "weathered_copper" => 2,
            "oxidized_copper" => 3,
            _ => return false,
        };
        if self.mobs.len() >= MAX_MOBS {
            return false;
        }
        let chest = [
            "copper_chest",
            "exposed_copper_chest",
            "weathered_copper_chest",
            "oxidized_copper_chest",
        ][stage as usize];
        let chest = if waxed {
            format!("minecraft:waxed_{}", chest)
        } else {
            format!("minecraft:{}", chest)
        };
        let air = self.world.air;
        self.change_block((x, y, z), air);
        match self.data.as_ref().and_then(|d| d.default_state(&chest)) {
            Some(state) => {
                self.change_block((x, y - 1, z), state);
                if let Some(t) = crate::tile::create(crate::block::TileType::Chest) {
                    self.world.tiles.insert((x, y - 1, z), t);
                }
            }
            None => self.change_block((x, y - 1, z), air),
        }
        let id = self.add_mob(
            Species::CopperGolem,
            (x as f32 + 0.5, y as f32, z as f32 + 0.5),
        );
        if let Some(m) = self.mobs.get_mut(&id) {
            m.variant = stage;
            m.mark = waxed as i32;
            m.tamed = true;
        }
        true
    }

    /// Le golem de cuivre : il s'oxyde, et porte les objets des coffres en cuivre vers les
    /// coffres voisins (« transport_items » du jeu : une pile de 16 au plus). Vrai s'il est
    /// occupé à un coffre (immobile).
    fn copper_tick(&mut self, m: &mut Mob) -> bool {
        // L'oxydation : un cran toutes les sept heures environ, sauf ciré
        if !m.ext.waxed && m.ext.state < 3 && self.mob_rng.below(504_000) == 0 {
            m.ext.state += 1;
        }
        m.variant = m.ext.state as i32;
        m.mark = m.ext.waxed as i32;
        self.send_golem_state(m);
        m.ext.timer = m.ext.timer.saturating_sub(1);
        if m.ext.chest != 0 {
            if m.ext.timer == 0 {
                m.ext.chest = 0;
                self.send_golem_state(m);
            }
            m.vel.0 = 0.0;
            m.vel.2 = 0.0;
            return true;
        }
        if m.ext.timer > 0 || m.panic > 0 || m.leash.is_some() {
            return false;
        }
        // Où aller : un coffre en cuivre non vide, ou un coffre où poser ce qu'il porte
        if m.ext.goal.is_none() {
            m.ext.goal = self.golem_goal(m);
            if m.ext.goal.is_none() {
                m.ext.timer = 100;
                return false;
            }
        }
        let Some(goal) = m.ext.goal else { return false };
        let centre = (goal.0 as f32 + 0.5, goal.2 as f32 + 0.5);
        let (dx, dz) = (centre.0 - m.pos.0, centre.1 - m.pos.2);
        if dx * dx + dz * dz > 1.8 * 1.8 || (goal.1 as f32 - m.pos.1).abs() > 2.0 {
            // (en chemin ; il renonce s'il n'y arrive pas en vingt secondes)
            m.target = Some(centre);
            m.ext.charge += 1;
            if m.ext.charge > 400 {
                m.ext.charge = 0;
                m.ext.goal = None;
                m.target = None;
                m.ext.timer = 100;
            }
            return false;
        }
        m.ext.charge = 0;
        m.target = None;
        m.yaw = (-dx).atan2(dz).to_degrees().rem_euclid(360.0);
        m.ext.goal = None;
        m.ext.timer = 60;
        let opened = self.clients.values().any(|c| c.inv.block_pos == Some(goal));
        let Some(inv) = self
            .world
            .tiles
            .get_mut(goal)
            .filter(|_| !opened)
            .and_then(|t| t.inventory_mut())
        else {
            m.ext.chest = if m.ext.carry.is_some() { 4 } else { 2 };
            self.send_golem_state(m);
            return true;
        };
        match m.ext.carry.take() {
            None => {
                // Il prend la première pile, seize au plus
                let found = (0..inv.size())
                    .filter_map(|i| inv.get_item(i).filter(|s| !s.is_empty()).map(|s| (i, s)))
                    .next();
                m.ext.chest = match found {
                    Some((i, mut stack)) => {
                        let take = stack.count.min(16);
                        let mut carried = stack;
                        carried.count = take;
                        stack.count -= take;
                        inv.set_item(i, stack);
                        m.ext.carry = Some(carried);
                        1
                    }
                    None => 2,
                };
            }
            Some(mut stack) => {
                // Il complète les piles du même objet, puis la première case vide
                let max = inv.max_stack();
                for i in 0..inv.size() {
                    let Some(mut here) = inv.get_item(i) else {
                        continue;
                    };
                    if !here.is_empty()
                        && here.id == stack.id
                        && here.meta == stack.meta
                        && here.damage == stack.damage
                        && here.count < max
                    {
                        let room = (max - here.count).min(stack.count);
                        here.count += room;
                        stack.count -= room;
                        inv.set_item(i, here);
                    }
                    if stack.count == 0 {
                        break;
                    }
                }
                if stack.count > 0 {
                    if let Some(i) = (0..inv.size())
                        .find(|i| inv.get_item(*i).map(|s| s.is_empty()).unwrap_or(false))
                    {
                        inv.set_item(i, stack);
                        stack.count = 0;
                    }
                }
                m.ext.chest = if stack.count == 0 { 3 } else { 4 };
                if stack.count > 0 {
                    m.ext.carry = Some(stack);
                }
            }
        }
        self.send_golem_state(m);
        if let Some(it) = m.ext.carry.map(|s| s.id) {
            self.send_to_viewers(
                m.id,
                bedrock::ID_MOB_EQUIPMENT,
                &bedrock::mob_equipment(m.id, (it, 1, 0), 0),
            );
        } else {
            self.send_to_viewers(
                m.id,
                bedrock::ID_MOB_EQUIPMENT,
                &bedrock::mob_equipment(m.id, (0, 0, 0), 0),
            );
        }
        true
    }

    /// Le coffre que le golem vise : sans rien en main, le coffre en cuivre le plus proche qui
    /// a quelque chose ; chargé, le coffre ordinaire le plus proche qui a de la place.
    fn golem_goal(&self, m: &Mob) -> Option<(i32, i32, i32)> {
        let carry = m.ext.carry;
        let (bx, by, bz) = (
            m.pos.0.floor() as i32,
            m.pos.1.floor() as i32,
            m.pos.2.floor() as i32,
        );
        let mut best: Option<((i32, i32, i32), i32)> = None;
        // (un coffre ouvert par un joueur est laissé tranquille)
        let open: Vec<(i32, i32, i32)> = self
            .clients
            .values()
            .filter_map(|c| c.inv.block_pos)
            .collect();
        for pos in self.world.tiles.positions() {
            if (pos.1 - by).abs() > 8
                || (pos.0 - bx).abs() > 16
                || (pos.2 - bz).abs() > 16
                || open.contains(&pos)
            {
                continue;
            }
            let Some(tile) = self.world.tiles.get(pos) else {
                continue;
            };
            let Some(name) = self.block_name_of(self.world.get(pos.0, pos.1, pos.2)) else {
                continue;
            };
            let copper = name.ends_with("copper_chest");
            let plain = matches!(name.as_str(), "minecraft:chest" | "minecraft:trapped_chest");
            let Some(inv) = tile.inventory() else {
                continue;
            };
            let fits = match carry {
                None => copper && inv.slots().iter().any(|s| !s.is_empty()),
                Some(stack) => {
                    plain
                        && inv.slots().iter().any(|s| {
                            s.is_empty()
                                || (s.id == stack.id
                                    && s.meta == stack.meta
                                    && s.count < inv.max_stack())
                        })
                }
            };
            if !fits {
                continue;
            }
            let d = (pos.0 - bx).pow(2) + (pos.2 - bz).pow(2);
            if best.map(|b| d < b.1).unwrap_or(true) {
                best = Some((pos, d));
            }
        }
        best.map(|b| b.0)
    }

    fn send_golem_state(&mut self, m: &mut Mob) {
        let state = m.ext.state | (m.ext.chest << 4);
        if state != m.ext.sent_state {
            m.ext.sent_state = state;
            self.send_to_viewers(
                m.id,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_property(m.id, 0, m.ext.state as i32),
            );
            self.send_to_viewers(
                m.id,
                bedrock::ID_SET_ACTOR_DATA,
                &bedrock::set_actor_property(m.id, 1, m.ext.chest as i32),
            );
        }
    }

    // --- Ce qu'on leur fait ---------------------------------------------------------------

    /// Un clic sur une de ces créatures. Some(vrai) : le clic est traité.
    pub(super) fn kin_interact(
        &mut self,
        addr: &SocketAddr,
        m: &Mob,
        held: &str,
        creative: bool,
        sneaking: bool,
    ) -> Option<bool> {
        let id = m.id;
        let use_held = |s: &mut Self| {
            if !creative {
                if let Some(c) = s.clients.get_mut(addr) {
                    c.inv.consume_held();
                }
                s.send_inventory(addr);
                s.show_held(addr);
            }
        };
        match m.species {
            // Zombie villageois affaibli (potion de faiblesse) : une pomme d'or le guérit, en
            // trois à cinq minutes
            Species::ZombieVillager
                if held == "golden_apple" && m.ext.timer > 0 && m.ext.charge == 0 =>
            {
                if let Some(z) = self.mobs.get_mut(&id) {
                    z.ext.charge = 3600 + self.mob_rng.below(2400);
                }
                use_held(self);
                self.send_near(
                    m.pos,
                    bedrock::ID_LEVEL_SOUND_EVENT,
                    &bedrock::level_sound("remedy", m.pos, m.species.id(), m.baby(), -1),
                );
                Some(true)
            }
            Species::Shulker => {
                let variant = shulker_variant(held)?;
                if let Some(s) = self.mobs.get_mut(&id) {
                    s.variant = variant;
                }
                use_held(self);
                self.mob_changed(id);
                Some(true)
            }
            Species::CopperGolem => {
                let (mut stage, mut waxed) = (m.ext.state, m.ext.waxed);
                match held {
                    "honeycomb" if !waxed => waxed = true,
                    h if h.ends_with("_axe") && waxed => waxed = false,
                    h if h.ends_with("_axe") && stage > 0 => stage -= 1,
                    _ => return None,
                }
                if let Some(g) = self.mobs.get_mut(&id) {
                    g.ext.state = stage;
                    g.ext.waxed = waxed;
                }
                if held == "honeycomb" {
                    use_held(self);
                }
                self.mob_changed(id);
                Some(true)
            }
            Species::HappyGhast => {
                if m.baby() {
                    return None;
                }
                // (le harnais va dans la case du corps : il est enregistré, montré et lâché à sa
                // mort comme l'armure d'un cheval)
                if held.ends_with("_harness") && m.body_item().is_none() {
                    if let Some(g) = self.mobs.get_mut(&id) {
                        g.items = vec![None, Some((held.to_string(), 1))];
                        g.saddled = true;
                        g.tamed = true;
                    }
                    use_held(self);
                    self.show_harness(id);
                    self.mob_changed(id);
                    return Some(true);
                }
                if held == "shears" && m.rider.is_none() {
                    let harness = self.mobs.get_mut(&id).and_then(|g| {
                        g.saddled = false;
                        g.items
                            .get_mut(1)
                            .and_then(|slot| slot.take())
                            .map(|(name, _)| name)
                    })?;
                    if let Some(item) = self.item_id(&harness) {
                        self.drop_item(
                            (m.pos.0, m.pos.1 + 1.0, m.pos.2),
                            (0.0, 0.2, 0.0),
                            item,
                            1,
                            10,
                        );
                    }
                    self.show_harness(id);
                    self.mob_changed(id);
                    return Some(true);
                }
                if m.body_item().is_some() && m.rider.is_none() && !sneaking {
                    self.mount_mob(addr, id);
                    return Some(true);
                }
                None
            }
            Species::Nautilus | Species::ZombieNautilus => {
                if m.baby() {
                    return None;
                }
                if !m.tamed && matches!(held, "pufferfish" | "pufferfish_bucket") {
                    use_held(self);
                    if held == "pufferfish_bucket" && !creative {
                        if let Some(item) = self.item_id("water_bucket") {
                            if let Some(c) = self.clients.get_mut(addr) {
                                c.inv.add(item, 1);
                            }
                            self.send_inventory(addr);
                        }
                    }
                    // (« tameable » du jeu : une chance sur trois)
                    let tamed = self.mob_rng.below(3) == 0;
                    if tamed {
                        let owner = self.clients.get(addr).and_then(|c| c.name.clone());
                        if let Some(n) = self.mobs.get_mut(&id) {
                            n.tamed = true;
                            n.owner = owner;
                            n.attack = None;
                            n.custom_hostile = Some(None);
                        }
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
                    self.mob_changed(id);
                    return Some(true);
                }
                if m.tamed && held == "saddle" && !m.saddled {
                    if let Some(n) = self.mobs.get_mut(&id) {
                        n.saddled = true;
                    }
                    use_held(self);
                    self.mob_changed(id);
                    return Some(true);
                }
                if m.tamed
                    && m.saddled
                    && m.rider.is_none()
                    && !sneaking
                    && !m.species.tempt().contains(&held)
                {
                    self.mount_mob(addr, id);
                    return Some(true);
                }
                None
            }
            _ => None,
        }
    }

    /// Le harnais du happy ghast, montré aux joueurs (case du corps).
    pub(super) fn show_harness(&mut self, id: i64) {
        let body = self
            .mobs
            .get(&id)
            .and_then(|m| m.body_item().map(|h| h.to_string()))
            .and_then(|h| self.item_id(&h))
            .map(|i| (i, 1));
        self.send_to_viewers(
            id,
            bedrock::ID_MOB_ARMOR_EQUIPMENT,
            &bedrock::mob_armor(id, body),
        );
    }

    /// Les coups reçus par ces créatures : Some(dégâts) à appliquer (changés), ou None si le
    /// coup ne les atteint pas.
    pub(super) fn kin_damage(&mut self, id: i64, damage: f32, by: Attacker) -> Option<f32> {
        let m = self.mobs.get(&id)?;
        let (species, peek, heart, pos) = (m.species, m.ext.peek, m.station, m.pos);
        match species {
            // Fermé, le shulker n'offre que sa carapace (20 points d'armure)
            Species::Shulker if peek == 0 => Some(damage * crate::item::armor::armor_factor(20)),
            // Le grinceur né d'un cœur ne meurt pas : il tremble, et son cœur s'agite
            Species::Creaking if heart.is_some() => {
                self.send_to_viewers(
                    id,
                    bedrock::ID_ACTOR_EVENT,
                    &bedrock::actor_event(id, bedrock::EVENT_HURT, 0),
                );
                if let Some(m) = self.mobs.get_mut(&id) {
                    if let Attacker::Player(a) = by {
                        m.attack = Some(Prey::Player(a));
                    }
                    m.ext.state = 3;
                }
                if let Some(h) = heart {
                    let at = (h.0 as f32 + 0.5, h.1 as f32 + 0.5, h.2 as f32 + 0.5);
                    self.send_near(
                        at,
                        bedrock::ID_LEVEL_SOUND_EVENT,
                        &bedrock::level_sound("creaking_heart_hurt", at, "", false, -1),
                    );
                    let _ = pos;
                }
                None
            }
            Species::Wither | Species::EnderDragon => self.boss_damage(id, damage, by),
            Species::EndCrystal => self.crystal_hit(id),
            _ => Some(damage),
        }
    }

    /// Après le coup : piquants du gardien, fuite du shulker.
    pub(super) fn kin_hurt(&mut self, id: i64, from: (f32, f32, f32), by: Attacker, dead: bool) {
        let Some(m) = self.mobs.get(&id) else { return };
        let (species, pos, still, health, max) = (
            m.species,
            m.pos,
            (m.vel.0.abs() + m.vel.2.abs()) < 0.02,
            m.health,
            m.max_health,
        );
        match species {
            // Les piquants : 2 points à qui frappe au corps à corps un gardien immobile
            Species::Guardian | Species::ElderGuardian if still && !dead => {
                if let Attacker::Player(a) = by {
                    let close = self
                        .clients
                        .get(&a)
                        .map(|c| (c.pos.0 - pos.0).powi(2) + (c.pos.2 - pos.2).powi(2) < 4.0 * 4.0)
                        .unwrap_or(false);
                    if close {
                        self.hurt(
                            &a,
                            2.0,
                            Cause::Mob(if species == Species::Guardian {
                                "un gardien"
                            } else {
                                "un grand gardien"
                            }),
                        );
                    }
                }
            }
            // Blessé de moitié, le shulker se téléporte une fois sur quatre
            Species::Shulker if !dead && health < max / 2.0 && self.mob_rng.below(4) == 0 => {
                if let Some(mut s) = self.mobs.get(&id).cloned() {
                    if self.shulker_blink(&mut s) {
                        self.mobs.insert(id, s);
                        self.mobs_dirty = true;
                    }
                }
            }
            _ => {}
        }
        let _ = from;
        // Villageois tué par un zombie : il se relève en zombie villageois, avec son métier,
        // jamais en facile, une fois sur deux en normale, toujours en difficile
        if let (true, Species::Villager, Attacker::Mob(o)) = (dead, species, by) {
            let zombie = self
                .mobs
                .get(&o)
                .map(|z| {
                    matches!(
                        z.species,
                        Species::Zombie
                            | Species::Husk
                            | Species::Drowned
                            | Species::ZombieVillager
                    )
                })
                .unwrap_or(false);
            if zombie && self.mob_rng.below(100) < self.cfg.difficulty.zombie_conversion() {
                let (job, baby) = self
                    .mobs
                    .get(&id)
                    .map(|v| (v.variant, v.baby()))
                    .unwrap_or((0, false));
                let z = self.add_mob(Species::ZombieVillager, pos);
                if let Some(zm) = self.mobs.get_mut(&z) {
                    zm.variant = job;
                    if baby {
                        zm.age = -GROW_TICKS;
                    }
                }
            }
        }
        // Capitaine de patrouille ou de raid : sa fiole sinistre
        if dead {
            if let Some(m) = self.mobs.get(&id).cloned() {
                self.captain_dies(&m);
            }
        }
        // Monstre frappé par une créature (golem de fer, loup) : il lui rend ses coups
        if let Attacker::Mob(o) = by {
            if o != id && !dead && species.hostile().is_some() && !species.neutral() {
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.ext.foe = Some(o);
                }
            }
        }
        if species == Species::Wither || species == Species::EnderDragon {
            self.boss_bar(id);
        }
    }

    // --- Ce qui les fait naître -------------------------------------------------------------

    /// Une fois par seconde : générateurs des épreuves et cœurs de grinceur près des joueurs.
    pub(in crate::server) fn kin_world_tick(&mut self) {
        if self.tick % 20 == 11 {
            let mut chunks: Vec<(i32, i32)> = Vec::new();
            for c in self
                .clients
                .values()
                .filter(|c| c.joined && c.stage == Stage::InGame && c.dead.is_none())
            {
                let (cx, cz) = ((c.pos.0.floor() as i32) >> 4, (c.pos.2.floor() as i32) >> 4);
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        if !chunks.contains(&(cx + dx, cz + dz)) {
                            chunks.push((cx + dx, cz + dz));
                        }
                    }
                }
            }
            if !self.other_dimension() {
                self.hearts_tick(&chunks);
            }
            self.trials_tick(&chunks);
        }
        self.raids_tick();
        self.peaceful_sweep();
        for id in std::mem::take(&mut self.kin.vanish) {
            self.remove_mob(id);
        }
        // Changements d'espèce : le zombie villageois guéri redevient villageois (avec son
        // métier), le zombie noyé devient noyé, le zombie momifié zombie
        for (id, into) in std::mem::take(&mut self.kin.converts) {
            let Some((pos, variant, age, yaw, natural)) = self
                .mobs
                .get(&id)
                .filter(|z| z.dead.is_none())
                .map(|z| (z.pos, z.variant, z.age, z.yaw, z.natural))
            else {
                continue;
            };
            self.remove_mob(id);
            let v = self.add_mob(into, pos);
            if let Some(vm) = self.mobs.get_mut(&v) {
                if into == Species::Villager {
                    vm.variant = variant;
                    vm.natural = false;
                } else {
                    vm.natural = natural;
                }
                vm.age = age.min(0);
                vm.yaw = yaw;
            }
            let sound = match into {
                Species::Villager => "unfect",
                Species::Drowned => "convert_to_drowned",
                _ => "convert_to_zombie",
            };
            self.send_near(
                pos,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound(sound, pos, into.id(), false, -1),
            );
        }
        if self.tick % 20 == 5 {
            self.fight_tick();
        }
    }

    /// Les générateurs des épreuves : éveillés par un joueur à 14 blocs, ils font apparaître une
    /// vague (six créatures, deux de plus par joueur en plus ; deux à la fois, une de plus par
    /// joueur), puis, la vague tombée, lâchent une clé des épreuves par joueur et quelques
    /// provisions, et se reposent trente minutes.
    fn trials_tick(&mut self, chunks: &[(i32, i32)]) {
        let Some(d) = self.data.clone() else { return };
        let is_spawner = |s: u32| {
            d.block_name(s)
                .map(|n| n == "minecraft:trial_spawner")
                .unwrap_or(false)
        };
        let mut found = Vec::new();
        for &(cx, cz) in chunks {
            found.extend(self.world.find_blocks(cx, cz, &is_spawner));
        }
        // (un générateur loin de tout joueur garde son état, mais n'est plus regardé)
        self.kin
            .trials
            .retain(|p, t| found.contains(p) || !t.alive.is_empty() || t.cooldown_until > 0);
        let tick = self.tick;
        for pos in found {
            let centre = (pos.0 as f32 + 0.5, pos.1 as f32, pos.2 as f32 + 0.5);
            let close: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| Self::kin_fair(c))
                .filter(|(_, c)| {
                    (c.pos.0 - centre.0).powi(2)
                        + (c.pos.1 - EYE - centre.1).powi(2)
                        + (c.pos.2 - centre.2).powi(2)
                        < TRIAL_RANGE * TRIAL_RANGE
                })
                .map(|(a, _)| *a)
                .collect();
            let mut t = self.kin.trials.get(&pos).cloned().unwrap_or_default();
            t.alive
                .retain(|id| self.mobs.get(id).map(|m| m.dead.is_none()).unwrap_or(false));
            // État du bloc : 0 en attente, 1 joueurs repérés, 2 vague en cours, 4 récompense, 5 repos
            let state = if t.cooldown_until > tick {
                5
            } else if t.total > 0 {
                2
            } else if !close.is_empty() {
                1
            } else {
                0
            };
            if t.cooldown_until > 0 && t.cooldown_until <= tick {
                t = Trial::default();
            }
            if t.cooldown_until == 0 && !close.is_empty() && t.total == 0 {
                t.total = 6 + 2 * (close.len() as u32 - 1);
                t.next = tick;
            }
            for a in &close {
                if t.total > 0 && !t.players.contains(a) {
                    t.players.push(*a);
                }
            }
            if t.total > 0 && t.cooldown_until == 0 {
                let together = 2 + t.players.len().saturating_sub(1);
                if t.spawned < t.total
                    && t.alive.len() < together
                    && tick >= t.next
                    && !close.is_empty()
                    && self.mobs.len() < MAX_MOBS
                {
                    if let Some(id) = self.trial_spawn(pos) {
                        t.alive.push(id);
                        t.spawned += 1;
                    }
                    t.next = tick + 40;
                }
                if t.spawned >= t.total && t.alive.is_empty() {
                    self.trial_reward(centre, t.players.len().max(1));
                    t.cooldown_until = tick + TRIAL_COOLDOWN;
                    t.total = 0;
                    t.players.clear();
                }
            }
            let state = if t.cooldown_until > tick { 5 } else { state };
            self.set_trial_state(pos, state);
            self.kin.trials.insert(pos, t);
        }
    }

    fn set_trial_state(&mut self, pos: (i32, i32, i32), state: i32) {
        let Some(d) = self.data.clone() else { return };
        let now = self.world.get(pos.0, pos.1, pos.2);
        if d.prop(now, "trial_spawner_state") == Some(Prop::Int(state)) {
            return;
        }
        if let Some(next) = d.with_props(now, &[("trial_spawner_state", Prop::Int(state))]) {
            self.change_block(pos, next);
        }
    }

    /// Une créature du générateur, sur un sol libre à quatre blocs au plus.
    fn trial_spawn(&mut self, pos: (i32, i32, i32)) -> Option<i64> {
        let species = trial_species(pos);
        for _ in 0..10 {
            let (x, z) = (
                pos.0 + self.mob_rng.below(9) as i32 - 4,
                pos.2 + self.mob_rng.below(9) as i32 - 4,
            );
            let Some(y) = self.floor_below(x, pos.1 + 3, z) else {
                continue;
            };
            if (x, y, z) == pos || (x, y - 1, z) == pos {
                continue;
            }
            let at = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
            let id = self.add_mob(species, at);
            if species == Species::Slime {
                if let Some(m) = self.mobs.get_mut(&id) {
                    m.variant = 2;
                    m.max_health = 4.0;
                    m.health = 4.0;
                }
            }
            let dim = self.world.generator().kind.dimension() as u8;
            if !self
                .refused_extras
                .contains(&bedrock::ID_SPAWN_PARTICLE_EFFECT)
            {
                self.send_near(
                    at,
                    bedrock::ID_SPAWN_PARTICLE_EFFECT,
                    &bedrock::spawn_particle_effect(dim, at, "minecraft:trial_spawner_detection"),
                );
            }
            return Some(id);
        }
        None
    }

    /// La récompense d'une vague : une clé des épreuves par joueur, et des provisions.
    fn trial_reward(&mut self, at: (f32, f32, f32), players: usize) {
        const LOOT: [(&str, u8, u8); 6] = [
            ("emerald", 2, 4),
            ("arrow", 4, 8),
            ("bread", 1, 3),
            ("cooked_chicken", 1, 3),
            ("honey_bottle", 1, 2),
            ("baked_potato", 1, 3),
        ];
        let top = (at.0, at.1 + 1.2, at.2);
        for _ in 0..players {
            if let Some(key) = self.item_id("trial_key") {
                self.drop_item(top, (0.0, 0.25, 0.0), key, 1, 10);
            }
            let (name, lo, hi) = LOOT[self.mob_rng.below(LOOT.len() as u32) as usize];
            if let Some(item) = self.item_id(name) {
                let n = lo + self.mob_rng.below((hi - lo + 1) as u32) as u8;
                let vel = (
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                    0.25,
                    (self.mob_rng.unit() as f32 - 0.5) * 0.2,
                );
                self.drop_item(top, vel, item, n, 10);
            }
        }
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("trial_spawner.eject_item", at, "", false, -1),
        );
    }

    /// Ghast desséché dans l'eau (tick aléatoire) : il se réhydrate d'un cran ; au quatrième,
    /// un petit happy ghast en sort.
    pub(in crate::server) fn dried_ghast_tick(
        &mut self,
        d: &crate::data::GameData,
        state: u32,
        (x, y, z): (i32, i32, i32),
    ) {
        if !self.world.is_wet(x, y, z) {
            return;
        }
        let level = match d.prop(state, "rehydration_level") {
            Some(Prop::Int(n)) => n,
            _ => 0,
        };
        if level < 3 {
            if let Some(next) = d.with_props(state, &[("rehydration_level", Prop::Int(level + 1))])
            {
                self.change_block((x, y, z), next);
            }
            return;
        }
        let water = self.world.generator().blocks.water;
        self.change_block((x, y, z), water);
        if self.mobs.len() < MAX_MOBS {
            let id = self.add_mob(
                Species::HappyGhast,
                (x as f32 + 0.5, y as f32, z as f32 + 0.5),
            );
            if let Some(m) = self.mobs.get_mut(&id) {
                // (« ageable » de sa fiche : vingt minutes pour grandir)
                m.age = -GROW_TICKS;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shulker_colors_follow_the_game_variants() {
        assert_eq!(shulker_variant("white_dye"), Some(15));
        assert_eq!(shulker_variant("black_dye"), Some(0));
        assert_eq!(shulker_variant("red_dye"), Some(1));
        assert_eq!(shulker_variant("light_gray_dye"), Some(7));
        assert_eq!(shulker_variant("bone"), None);
    }

    #[test]
    fn a_player_sees_what_is_in_front_of_him() {
        // (lacet 0 : il regarde vers le sud, +z)
        let eye = (0.0, 65.0, 0.0);
        assert!(looks_at(eye, 0.0, 0.0, (0.0, 65.0, 10.0)));
        assert!(!looks_at(eye, 0.0, 0.0, (0.0, 65.0, -10.0)));
        assert!(!looks_at(eye, 90.0, 0.0, (0.0, 65.0, 10.0)));
        // (lacet 90 : vers l'ouest, -x ; tangage 90 : vers le bas)
        assert!(looks_at(eye, 90.0, 0.0, (-10.0, 65.0, 0.0)));
        assert!(looks_at(eye, 0.0, 90.0, (0.0, 55.0, 0.0)));
    }

    #[test]
    fn trial_spawners_keep_their_creature_and_breezes_appear() {
        assert_eq!(trial_species((10, 20, 30)), trial_species((10, 20, 30)));
        let breezes = (0..200)
            .filter(|i| trial_species((*i * 7, -20, i * 13)) == Species::Breeze)
            .count();
        assert!(breezes > 0);
    }
}
