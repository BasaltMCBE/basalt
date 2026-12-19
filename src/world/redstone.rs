//! La redstone, comme dans le jeu : poudre, torches, répéteurs, comparateurs, leviers,
//! boutons, plaques de pression, blocs de redstone, observateurs ; et ce qu'elle actionne :
//! lampes, portes, trappes, portillons, TNT, pistons (collants ou non), rails de propulsion
//! et d'activation, blocs musicaux, distributeurs, droppers, entonnoirs (verrouillés).
//!
//! Le principe suit celui du jeu, sans en recopier les détails :
//!
//! - Un bloc **émet** un signal de 0 à 15 vers chacun de ses voisins. Un signal **fort**
//!   (torche vers le bloc au-dessus d'elle, levier et bouton vers leur support, répéteur et
//!   comparateur vers l'avant, plaque vers le dessous) alimente un bloc plein, qui le
//!   transmet à tout ce qui l'entoure, poudre comprise. La poudre alimente aussi le bloc
//!   plein vers lequel elle pointe, mais ce bloc-là ne rallume pas une autre poudre.
//! - La poudre est résolue **par réseau** : tous les fils reliés sont recalculés d'un coup
//!   (le signal perd 1 par bloc), ce qui évite les cascades de mises à jour du jeu.
//! - Les délais sont ceux du jeu, en ticks (un « tick de redstone » vaut 2 ticks) : torche 2,
//!   répéteur 2 à 8, comparateur 2, extinction d'une lampe 4, observateur 2, distributeur 4.
//!
//! Rien ne tourne tout seul : le serveur prévient le moteur à chaque bloc changé
//! (`block_changed`), et le moteur recalcule ce qui est autour. Les blocs changés par la
//! redstone sont renvoyés par `tick`, avec les **actions** que seul le serveur sait faire
//! (amorcer une TNT, distribuer un objet, jouer une note, montrer un piston).
//!
//! Pistons : comme dans Bedrock, les blocs de slime et de miel entraînent leurs voisins (12
//! blocs au plus), un observateur déplacé se déclenche, les blocs fragiles sont détruits (le
//! serveur les fait tomber en objets), et rien ne bouge loin des joueurs (distance de
//! simulation). Pas encore fait : le déplacement des blocs à données (coffres…, ils bloquent
//! le piston), l'animation du piston (il sort d'un coup). Pas de quasi-connectivité (Java).
//!
//! Le capteur de lumière, la cible et le coffre piégé tirent leur signal du serveur (l'heure
//! et le ciel, le projectile, les joueurs qui regardent dedans) ; le crochet et son fil se
//! règlent ici, d'après ce qui marche sur le fil (`step_on`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, VecDeque};

use crate::data::{GameData, Prop};

use super::World;

mod states;
pub use states::*;
mod pistons;
mod wires;

pub type Pos = (i32, i32, i32);

/// Faces, dans la numérotation du jeu : bas, haut, nord, sud, ouest, est.
pub const DOWN: usize = 0;
pub const UP: usize = 1;
pub const NORTH: usize = 2;
pub const SOUTH: usize = 3;
pub const WEST: usize = 4;
pub const EAST: usize = 5;
const FACES: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];
const SIDES: [usize; 4] = [NORTH, SOUTH, WEST, EAST];

/// Mises à jour traitées au plus par tick (au-delà, le reste attend le tick suivant).
const BUDGET: usize = 20_000;
/// Mises à jour programmées au plus.
const MAX_PENDING: usize = 100_000;
/// Fils d'un même réseau de poudre recalculés au plus d'un coup.
const MAX_NETWORK: usize = 4096;
/// Blocs qu'un piston pousse au plus.
const PUSH_LIMIT: usize = 12;
/// Une torche qui change d'état plus de 8 fois en 60 ticks grille, comme dans le jeu…
const BURNOUT_TOGGLES: usize = 8;
const BURNOUT_WINDOW: u64 = 60;
/// … et reste éteinte ce temps-là.
const BURNOUT_REST: u64 = 160;
/// Rails de propulsion qu'un rail alimenté allume plus loin sur sa ligne (comme le jeu).
const RAIL_REACH: usize = 8;
/// Rails d'une même ligne revus au plus d'un coup.
const MAX_RAIL_LINE: usize = 256;
/// Fil de déclenchement le plus long entre deux crochets.
const MAX_STRING: usize = 40;

fn step(p: Pos, f: usize) -> Pos {
    let d = FACES[f];
    (p.0 + d.0, p.1 + d.1, p.2 + d.2)
}

fn opposite(f: usize) -> usize {
    f ^ 1
}

/// Face opposée (bas et haut, nord et sud, ouest et est).
pub fn opposite_face(f: usize) -> usize {
    opposite(f)
}

fn face_of_word(w: &str) -> Option<usize> {
    Some(match w {
        "down" => DOWN,
        "up" | "top" => UP,
        "north" => NORTH,
        "south" => SOUTH,
        "west" => WEST,
        "east" => EAST,
        _ => return None,
    })
}

/// Sorte de plaque de pression.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plate {
    /// Bois : tout ce qui se pose dessus (joueurs, créatures, objets)
    Everything,
    /// Pierre : joueurs et créatures seulement
    Mobs,
    /// Or : un niveau par entité, jusqu'à 15
    Light,
    /// Fer : un niveau par dizaine d'entités
    Heavy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Rien qui touche à la redstone
    None,
    Wire,
    Torch,
    Repeater,
    Comparator,
    Lever,
    Button,
    Plate(Plate),
    Block,
    Lamp,
    /// Porte, trappe, portillon
    Opening,
    Tnt,
    Piston(bool),
    Head,
    Dropper,
    Dispenser,
    /// Crafter : fabrique d'une impulsion
    Crafter,
    Hopper,
    Note,
    Observer,
    /// Rail de propulsion ou d'activation
    Rail,
    /// Rail détecteur : alimenté tant qu'un wagonnet est dessus
    Detector,
    /// Bloc de plugin qui émet du courant tout autour (réglage `power`), comme un bloc de redstone
    Source(u8),
    /// Capteur de lumière (normal ou inversé) : son signal est dans son état, réglé par le
    /// serveur selon l'heure et le ciel (`set_daylight`)
    Daylight,
    /// Cible : un signal bref quand un projectile la touche (`hit_target`)
    Target,
    /// Coffre piégé : un niveau par joueur qui l'a ouvert (`set_viewers`)
    TrappedChest,
    /// Crochet : alimenté quand quelqu'un marche sur le fil tendu jusqu'à l'autre crochet
    Hook,
    /// Fil de déclenchement
    Tripwire,
    /// Bloc de plugin qui veut savoir quand le courant qu'il reçoit change (`onRedstone`)
    Plugin,
    /// Bloc de commande : le serveur apprend quand il reçoit du courant ou n'en reçoit plus
    Command,
}

impl Kind {
    /// Le bloc réagit-il à une mise à jour de ses voisins ?
    fn listens(self) -> bool {
        !matches!(
            self,
            Kind::None
                | Kind::Lever
                | Kind::Button
                | Kind::Plate(_)
                | Kind::Block
                | Kind::Detector
                | Kind::Source(_)
                | Kind::Daylight
                | Kind::Target
                | Kind::TrappedChest
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Info {
    kind: Kind,
    /// Bloc plein qui transmet le signal (pierre, terre, laine…), pas le verre ni les feuilles
    conductor: bool,
}

/// Ce que la redstone demande au serveur.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Une TNT alimentée s'amorce
    Prime(Pos),
    /// Un distributeur (`dropper` faux) ou un dropper lance un objet vers `face`
    Dispense {
        pos: Pos,
        face: usize,
        dropper: bool,
    },
    /// Un crafter alimenté fabrique ce que dessine sa grille
    Craft(Pos),
    /// Un bloc musical joue sa note
    Note(Pos),
    /// Une porte, une trappe ou un portillon s'est ouvert ou fermé : son bruit
    Toggled(Pos, u32),
    /// Un piston est sorti (`extended`) ou rentré : ses données à montrer aux joueurs
    Piston {
        pos: Pos,
        face: usize,
        sticky: bool,
        extended: bool,
    },
    /// Le courant reçu par un bloc de plugin a changé : (position, puissance, avant)
    PluginPower(Pos, u8, u8),
    /// Un bloc de commande reçoit du courant (vrai) ou n'en reçoit plus
    CommandPower(Pos, bool),
    /// Un piston a détruit ce bloc (fleur, citrouille…) : il tombe en objets
    Crushed(Pos, u32),
    /// Un piston va sortir (`extend`) ou rentrer, en déplaçant ces blocs (`moved`, avant le
    /// mouvement) : il attend l'accord des plugins (voir `ask_pistons`)
    PistonAsk {
        pos: Pos,
        face: usize,
        sticky: bool,
        extend: bool,
        moved: Vec<Pos>,
    },
}

/// Ce que fait un piston d'un bloc.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PushRule {
    Air,
    /// Il ne bouge pas (obsidienne, piston sorti, coffre de l'Ender…) : le piston est bloqué
    Blocked,
    /// Détruit à la place (fleur, torche, poudre, citrouille…) ; un piston collant ne le tire pas
    Breaks,
    /// Poussé et tiré
    Moves,
    /// Poussé mais jamais tiré ni collé (céramique émaillée)
    PushOnly,
    /// Bloc collant : 0 slime, 1 miel (ils ne collent pas l'un à l'autre)
    Sticky(u8),
}

/// Ce que déplace un piston : blocs qui glissent d'un cran, et blocs détruits.
#[derive(Default, Debug)]
struct PistonPlan {
    moved: Vec<Pos>,
    crushed: Vec<Pos>,
}

struct Calc {
    piston: Pos,
    dir: usize,
    extending: bool,
    moved: Vec<Pos>,
    crushed: Vec<Pos>,
}

impl Calc {
    fn into_plan(self) -> PistonPlan {
        PistonPlan {
            moved: self.moved,
            crushed: self.crushed,
        }
    }
}

/// Le moteur de redstone d'un monde.
pub struct Redstone {
    cache: RefCell<HashMap<u32, Info>>,
    /// Version des comportements des blocs de plugin quand le cache a été rempli
    cache_stamp: std::cell::Cell<u64>,
    /// Dernière puissance reçue par chaque bloc de plugin qui écoute le courant
    plugin_levels: HashMap<Pos, u8>,
    air: u32,
    /// Positions à revoir dans ce tick
    queue: VecDeque<Pos>,
    queued: HashSet<Pos>,
    /// Mises à jour programmées : échéance -> positions
    planned: BTreeMap<u64, Vec<Pos>>,
    planned_set: HashSet<Pos>,
    /// Blocs changés hors de la redstone depuis le dernier tick
    external: Vec<Pos>,
    /// Fils déjà résolus depuis le dernier changement d'autre chose que de la poudre
    solved: HashSet<Pos>,
    /// Sortie des comparateurs (le jeu la garde dans les données du bloc)
    outputs: HashMap<Pos, u8>,
    /// Dernier état d'alimentation connu des blocs qui réagissent à un front (portes, TNT…)
    powered: HashMap<Pos, bool>,
    /// Changements d'état récents des torches, pour les griller
    torch_flips: HashMap<Pos, VecDeque<u64>>,
    burnt: HashMap<Pos, u64>,
    /// Plaques enfoncées : dernière fois qu'elles portaient quelque chose
    pressed: HashMap<Pos, u64>,
    /// Vrai quand un plugin écoute les pistons : au lieu de bouger, un piston demande
    /// (`Action::PistonAsk`), et le serveur le fait bouger avec `perform_piston` si aucun
    /// écouteur ne l'annule
    pub ask_pistons: bool,
    /// Chunks des joueurs et distance de simulation (en chunks) : hors de cette distance, les
    /// pistons ne bougent pas (comme le jeu, qui n'y fait rien tourner). Une machine volante
    /// s'arrête donc loin des joueurs au lieu de faire générer le monde sans fin. None : tout
    /// est simulé (essais).
    pub simulated: Option<(Vec<(i32, i32)>, i32)>,
    /// Case comptée comme vide par `push_rule` (la tête d'un piston qui va rentrer)
    hollow: std::cell::Cell<Option<Pos>>,
    /// Comparateurs connus, relus de temps en temps (contenu des coffres derrière eux)
    comparators: HashSet<Pos>,
    /// Cibles touchées : (signal, fin)
    targets: HashMap<Pos, (u8, u64)>,
    /// Coffres piégés ouverts : nombre de joueurs qui regardent dedans
    viewers: HashMap<Pos, u8>,
    /// Fils de déclenchement foulés : dernière fois que quelque chose y était
    strings: HashMap<Pos, u64>,
    /// Crochets connus, revus de temps en temps (un fil cassé loin d'eux)
    hooks: HashSet<Pos>,
    changed: Vec<(i32, i32, i32, u32)>,
    actions: Vec<Action>,
}

impl Redstone {
    pub fn new(air: u32) -> Redstone {
        Redstone {
            cache: RefCell::new(HashMap::new()),
            cache_stamp: std::cell::Cell::new(crate::block::custom::behaviours_stamp()),
            plugin_levels: HashMap::new(),
            air,
            queue: VecDeque::new(),
            queued: HashSet::new(),
            planned: BTreeMap::new(),
            planned_set: HashSet::new(),
            external: Vec::new(),
            solved: HashSet::new(),
            outputs: HashMap::new(),
            powered: HashMap::new(),
            torch_flips: HashMap::new(),
            burnt: HashMap::new(),
            pressed: HashMap::new(),
            ask_pistons: false,
            hollow: std::cell::Cell::new(None),
            simulated: None,
            comparators: HashSet::new(),
            targets: HashMap::new(),
            viewers: HashMap::new(),
            strings: HashMap::new(),
            hooks: HashSet::new(),
            changed: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Mises à jour en attente (programmées ou non).
    pub fn pending(&self) -> usize {
        self.queue.len() + self.planned_set.len() + self.external.len()
    }

    // ---- ce que le serveur appelle ----------------------------------------------------

    /// Un bloc a changé hors de la redstone (posé, cassé, levier tiré…) : ce qui l'entoure
    /// sera revu au prochain tick.
    pub fn block_changed(&mut self, pos: Pos) {
        if self.external.len() < MAX_PENDING {
            self.external.push(pos);
        }
    }

    /// Fait avancer la redstone d'un tick. Renvoie les blocs changés (à montrer aux joueurs)
    /// et les actions à mener.
    pub fn tick(
        &mut self,
        world: &mut World,
        data: &GameData,
        now: u64,
    ) -> (Vec<(i32, i32, i32, u32)>, Vec<Action>) {
        // Tout bloc changé par le serveur, par n'importe quel chemin (bloc qui perd son appui,
        // explosion, eau qui coule…), est relu ici
        world.track_changes = true;
        for pos in world.take_changes() {
            self.block_changed(pos);
        }
        for pos in std::mem::take(&mut self.external) {
            self.solved.clear();
            self.notify(world, data, now, pos);
        }
        // Les comparateurs relisent les conteneurs derrière eux
        if now.is_multiple_of(4) && !self.comparators.is_empty() {
            let list: Vec<Pos> = self.comparators.iter().copied().collect();
            for p in list {
                if self.info(data, world.get(p.0, p.1, p.2)).kind == Kind::Comparator {
                    self.enqueue(p);
                } else {
                    self.comparators.remove(&p);
                    self.outputs.remove(&p);
                }
            }
        }
        // Les crochets revoient leur fil (un fil cassé loin d'eux ne les prévient pas)
        if now % 10 == 3 && !self.hooks.is_empty() {
            let list: Vec<Pos> = self.hooks.iter().copied().collect();
            for p in list {
                if self.info(data, world.get(p.0, p.1, p.2)).kind == Kind::Hook {
                    self.enqueue(p);
                } else {
                    self.hooks.remove(&p);
                }
            }
        }
        let mut done = 0;
        // Ce qui était programmé pour maintenant
        while let Some((&due, _)) = self.planned.iter().next() {
            if due > now {
                break;
            }
            let batch = self.planned.remove(&due).unwrap_or_default();
            for p in batch {
                self.planned_set.remove(&p);
                self.scheduled(world, data, now, p);
                done += 1;
            }
            self.drain(world, data, now, &mut done);
        }
        self.drain(world, data, now, &mut done);
        (
            std::mem::take(&mut self.changed),
            std::mem::take(&mut self.actions),
        )
    }

    /// Entités posées sur des blocs : (position du bloc où sont leurs pieds, joueur ou
    /// créature plutôt qu'objet). Enfonce et relâche les plaques de pression.
    pub fn step_on(&mut self, world: &mut World, data: &GameData, now: u64, feet: &[(Pos, bool)]) {
        let mut on: HashMap<Pos, (u32, u32)> = HashMap::new();
        for &(p, living) in feet {
            let s = world.get(p.0, p.1, p.2);
            if let Kind::Plate(_) | Kind::Detector | Kind::Tripwire = self.info(data, s).kind {
                let e = on.entry(p).or_default();
                e.0 += 1;
                e.1 += living as u32;
            }
        }
        for (p, (all, living)) in &on {
            let s = world.get(p.0, p.1, p.2);
            // Fil de déclenchement : n'importe quoi dessus
            if self.info(data, s).kind == Kind::Tripwire {
                self.strings.insert(*p, now);
                if data.prop(s, "powered_bit") != Some(Prop::Int(1)) {
                    if let Some(next) = data.with_props(s, &[("powered_bit", Prop::Int(1))]) {
                        self.set(world, data, now, *p, next);
                        self.wake_hooks(world, data, *p);
                    }
                }
                continue;
            }
            // Rail détecteur : un wagonnet dessus
            if self.info(data, s).kind == Kind::Detector {
                self.pressed.insert(*p, now);
                if data.prop(s, "rail_data_bit") != Some(Prop::Int(1)) {
                    if let Some(next) = data.with_props(s, &[("rail_data_bit", Prop::Int(1))]) {
                        self.set(world, data, now, *p, next);
                    }
                }
                continue;
            }
            let Kind::Plate(plate) = self.info(data, s).kind else {
                continue;
            };
            let level = match plate {
                Plate::Everything => 15 * (*all > 0) as u8,
                Plate::Mobs => 15 * (*living > 0) as u8,
                Plate::Light => (*all).min(15) as u8,
                Plate::Heavy => (*all).div_ceil(10).min(15) as u8,
            };
            if level == 0 {
                continue;
            }
            self.pressed.insert(*p, now);
            if signal(data, s) != level {
                if let Some(next) =
                    data.with_props(s, &[("redstone_signal", Prop::Int(level as i32))])
                {
                    self.set(world, data, now, *p, next);
                }
            }
        }
        // Relâchées : une seconde sans rien dessus (une demi-seconde pour les plaques à poids)
        let gone: Vec<Pos> = self
            .pressed
            .iter()
            .filter(|(p, _)| !on.contains_key(*p))
            .map(|(p, t)| (*p, *t))
            .filter(|(p, t)| {
                let s = world.get(p.0, p.1, p.2);
                let wait = match self.info(data, s).kind {
                    Kind::Plate(Plate::Light | Plate::Heavy) => 10,
                    _ => 20,
                };
                now >= t + wait
            })
            .map(|(p, _)| p)
            .collect();
        // Fils de déclenchement : relâchés dix ticks après
        let loose: Vec<Pos> = self
            .strings
            .iter()
            .filter(|(p, t)| !on.contains_key(*p) && now >= *t + 10)
            .map(|(p, _)| *p)
            .collect();
        for p in loose {
            self.strings.remove(&p);
            let s = world.get(p.0, p.1, p.2);
            if self.info(data, s).kind == Kind::Tripwire {
                if let Some(next) = data.with_props(s, &[("powered_bit", Prop::Int(0))]) {
                    self.set(world, data, now, p, next);
                }
                self.wake_hooks(world, data, p);
            }
        }
        for p in gone {
            self.pressed.remove(&p);
            let s = world.get(p.0, p.1, p.2);
            if let Kind::Plate(_) = self.info(data, s).kind {
                if let Some(next) = data.with_props(s, &[("redstone_signal", Prop::Int(0))]) {
                    self.set(world, data, now, p, next);
                }
            }
            if self.info(data, s).kind == Kind::Detector {
                if let Some(next) = data.with_props(s, &[("rail_data_bit", Prop::Int(0))]) {
                    self.set(world, data, now, p, next);
                }
            }
        }
    }

    /// Plaques enfoncées en ce moment (pour savoir s'il faut relever les entités).
    pub fn plates_pressed(&self) -> bool {
        !self.pressed.is_empty() || !self.strings.is_empty()
    }

    /// Capteur de lumière : le serveur lui donne le signal que voit son ciel. Vrai s'il a
    /// changé.
    pub fn set_daylight(
        &mut self,
        world: &mut World,
        data: &GameData,
        now: u64,
        pos: Pos,
        level: u8,
    ) -> bool {
        let s = world.get(pos.0, pos.1, pos.2);
        if self.info(data, s).kind != Kind::Daylight || signal(data, s) == level.min(15) {
            return false;
        }
        match data.with_props(s, &[("redstone_signal", Prop::Int(level.min(15) as i32))]) {
            Some(next) => {
                self.set(world, data, now, pos, next);
                true
            }
            None => false,
        }
    }

    /// Un projectile touche une cible : signal `level` (1 à 15) pendant `ticks`.
    pub fn hit_target(
        &mut self,
        world: &World,
        data: &GameData,
        now: u64,
        pos: Pos,
        level: u8,
        ticks: u64,
    ) {
        if self.kind_at(world, data, pos) != Kind::Target || self.targets.len() >= MAX_PENDING {
            return;
        }
        let until = now + ticks.max(1);
        let before = self.targets.insert(pos, (level.clamp(1, 15), until));
        if before.map(|b| b.0) != Some(level.clamp(1, 15)) {
            self.solved.clear();
            self.notify(world, data, now, pos);
        }
        // (la file programmée ne garde qu'une échéance par bloc : la cible se relit à chaque
        // échéance passée tant qu'elle n'est pas éteinte)
        self.planned_set.remove(&pos);
        self.plan(until, pos);
    }

    /// Coffre piégé : `count` joueurs regardent dedans (0 : refermé).
    pub fn set_viewers(&mut self, world: &World, data: &GameData, now: u64, pos: Pos, count: u8) {
        let before = self.viewers.get(&pos).copied().unwrap_or(0);
        let count = count.min(15);
        if before == count {
            return;
        }
        if count == 0 {
            self.viewers.remove(&pos);
        } else if self.viewers.len() < MAX_PENDING {
            self.viewers.insert(pos, count);
        }
        self.solved.clear();
        self.notify(world, data, now, pos);
    }

    /// Coffres piégés qui émettent en ce moment.
    pub fn viewed_chests(&self) -> Vec<Pos> {
        self.viewers.keys().copied().collect()
    }

    /// Signal d'une cible touchée (0 sinon).
    fn target_level(&self, p: Pos) -> u8 {
        self.targets.get(&p).map(|t| t.0).unwrap_or(0)
    }

    /// Un fil a changé : les crochets au bout de sa ligne (dans les quatre directions)
    /// revoient leur état.
    fn wake_hooks(&mut self, w: &World, data: &GameData, p: Pos) {
        for f in SIDES {
            let mut q = p;
            for _ in 0..=MAX_STRING {
                q = step(q, f);
                match self.kind_at(w, data, q) {
                    Kind::Tripwire => continue,
                    Kind::Hook => self.enqueue(q),
                    _ => {}
                }
                break;
            }
        }
    }

    /// Un crochet revoit son fil : tendu jusqu'à un crochet en face (fil accroché), et
    /// foulé (crochets alimentés).
    fn hook_update(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos, s: u32) {
        self.hooks.insert(p);
        let Some(f) = hook_facing(data, s) else {
            return;
        };
        let mut wires = Vec::new();
        let mut partner = None;
        let mut q = p;
        for _ in 0..=MAX_STRING {
            q = step(q, f);
            let qs = w.get(q.0, q.1, q.2);
            match self.info(data, qs).kind {
                Kind::Tripwire => wires.push(q),
                Kind::Hook if hook_facing(data, qs) == Some(opposite(f)) => {
                    partner = Some(q);
                    break;
                }
                _ => break,
            }
        }
        let attached = partner.is_some() && !wires.is_empty();
        let powered = attached
            && wires.iter().any(|q| {
                let qs = w.get(q.0, q.1, q.2);
                data.prop(qs, "powered_bit") == Some(Prop::Int(1))
                    && data.prop(qs, "disarmed_bit") != Some(Prop::Int(1))
            });
        let mut ends = vec![p];
        ends.extend(partner);
        for e in ends {
            let es = w.get(e.0, e.1, e.2);
            if let Some(next) = data.with_props(
                es,
                &[
                    ("attached_bit", Prop::Int(attached as i32)),
                    ("powered_bit", Prop::Int(powered as i32)),
                ],
            ) {
                if next != es {
                    self.set(w, data, now, e, next);
                    if e != p {
                        self.hooks.insert(e);
                    }
                }
            }
        }
        if attached {
            for q in wires {
                let qs = w.get(q.0, q.1, q.2);
                if data.prop(qs, "attached_bit") != Some(Prop::Int(1)) {
                    if let Some(next) = data.with_props(qs, &[("attached_bit", Prop::Int(1))]) {
                        self.set(w, data, now, q, next);
                    }
                }
            }
        }
    }

    /// Signal d'un bloc alimenté (pour les entonnoirs verrouillés, les plugins, les tests) :
    /// la plus forte puissance reçue de ses voisins.
    pub fn power_at(&self, world: &World, data: &GameData, pos: Pos) -> u8 {
        (0..6)
            .map(|f| self.input(world, data, pos, f, false))
            .max()
            .unwrap_or(0)
    }

    // ---- reconnaissance des blocs ------------------------------------------------------

    fn info(&self, data: &GameData, state: u32) -> Info {
        // (un plugin a donné ou retiré du courant à un bloc : tout est relu)
        let stamp = crate::block::custom::behaviours_stamp();
        if stamp != self.cache_stamp.get() {
            self.cache.borrow_mut().clear();
            self.cache_stamp.set(stamp);
        }
        if let Some(i) = self.cache.borrow().get(&state) {
            return *i;
        }
        let i = classify(data, state, self.air);
        self.cache.borrow_mut().insert(state, i);
        i
    }

    fn kind_at(&self, w: &World, data: &GameData, p: Pos) -> Kind {
        self.info(data, w.get(p.0, p.1, p.2)).kind
    }

    fn conductor_at(&self, w: &World, data: &GameData, p: Pos) -> bool {
        self.info(data, w.get(p.0, p.1, p.2)).conductor
    }

    // ---- puissance --------------------------------------------------------------------

    /// Ce que le bloc en `p` envoie vers son voisin du côté `f` : (signal, fort, poudre).
    fn emit(&self, w: &World, data: &GameData, p: Pos, f: usize) -> (u8, bool, bool) {
        let s = w.get(p.0, p.1, p.2);
        match self.info(data, s).kind {
            Kind::Block => (15, false, false),
            Kind::Source(level) => (level, false, false),
            Kind::Torch => {
                if !lit_torch(data, s) || Some(f) == torch_support(data, s) {
                    (0, false, false)
                } else {
                    (15, f == UP, false)
                }
            }
            Kind::Lever => {
                if data.prop(s, "open_bit") != Some(Prop::Int(1)) {
                    return (0, false, false);
                }
                (15, Some(f) == lever_support(data, s), false)
            }
            Kind::Button => {
                if data.prop(s, "button_pressed_bit") != Some(Prop::Int(1)) {
                    return (0, false, false);
                }
                (15, Some(f) == facing(data, s).map(opposite), false)
            }
            Kind::Plate(_) => {
                let level = signal(data, s);
                (level, f == DOWN && level > 0, false)
            }
            Kind::Detector => {
                let on = data.prop(s, "rail_data_bit") == Some(Prop::Int(1));
                (15 * on as u8, f == DOWN && on, false)
            }
            Kind::Daylight => (signal(data, s), false, false),
            Kind::Target => (self.target_level(p), false, false),
            Kind::TrappedChest => {
                let n = self.viewers.get(&p).copied().unwrap_or(0);
                (n, f == DOWN && n > 0, false)
            }
            Kind::Hook => {
                if data.prop(s, "powered_bit") != Some(Prop::Int(1)) {
                    return (0, false, false);
                }
                (15, Some(f) == hook_facing(data, s).map(opposite), false)
            }
            Kind::Repeater => {
                if powered_name(data, s) && Some(f) == diode_output(data, s) {
                    (15, true, false)
                } else {
                    (0, false, false)
                }
            }
            Kind::Comparator => {
                if Some(f) != diode_output(data, s) {
                    return (0, false, false);
                }
                let out = self.comparator_output(data, p, s);
                (out, out > 0, false)
            }
            Kind::Observer => {
                let on = data.prop(s, "powered_bit") == Some(Prop::Int(1));
                if on && Some(f) == observer_facing(data, s).map(opposite) {
                    (15, true, false)
                } else {
                    (0, false, false)
                }
            }
            Kind::Wire => {
                let level = signal(data, s);
                if level == 0 || f == UP {
                    return (0, false, true);
                }
                if f == DOWN || self.wire_points(w, data, p).contains(&f) {
                    (level, false, true)
                } else {
                    (0, false, true)
                }
            }
            _ => (0, false, false),
        }
    }

    /// Sortie d'un comparateur : celle retenue, ou, pour un comparateur jamais vu (monde
    /// relu), 15 s'il paraît allumé.
    fn comparator_output(&self, data: &GameData, p: Pos, s: u32) -> u8 {
        match self.outputs.get(&p) {
            Some(o) => *o,
            None => 15 * powered_name(data, s) as u8,
        }
    }

    /// Puissance d'un bloc plein : signaux forts reçus, et poudre qui pointe vers lui sauf
    /// pour une autre poudre (`for_dust`).
    fn conducted(&self, w: &World, data: &GameData, n: Pos, for_dust: bool) -> u8 {
        let mut best = 0;
        for g in 0..6 {
            let m = step(n, g);
            let (level, strong, wire) = self.emit(w, data, m, opposite(g));
            if strong || (wire && !for_dust) {
                best = best.max(level);
            }
        }
        best
    }

    /// Puissance que reçoit le bloc en `p` par son côté `f`.
    fn input(&self, w: &World, data: &GameData, p: Pos, f: usize, for_dust: bool) -> u8 {
        let n = step(p, f);
        let i = self.info(data, w.get(n.0, n.1, n.2));
        if i.conductor {
            return self.conducted(w, data, n, for_dust);
        }
        let (level, _, wire) = self.emit(w, data, n, opposite(f));
        if wire && for_dust {
            0
        } else {
            level
        }
    }

    /// Alimenté par n'importe quel côté sauf `except`.
    fn receives(&self, w: &World, data: &GameData, p: Pos, except: Option<usize>) -> bool {
        (0..6)
            .filter(|f| Some(*f) != except)
            .any(|f| self.input(w, data, p, f, false) > 0)
    }

    // ---- poudre -----------------------------------------------------------------------

    // ---- mises à jour -----------------------------------------------------------------

    fn enqueue(&mut self, p: Pos) {
        if self.queue.len() < MAX_PENDING && self.queued.insert(p) {
            self.queue.push_back(p);
        }
    }

    fn plan(&mut self, due: u64, p: Pos) {
        if self.planned_set.len() < MAX_PENDING && self.planned_set.insert(p) {
            self.planned.entry(due).or_default().push(p);
        }
    }

    /// Change un bloc et prévient ce qui l'entoure.
    fn set(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos, state: u32) {
        let before = w.get(p.0, p.1, p.2);
        // (ses propres changements, la redstone les traite tout de suite : pas de relève)
        let tracking = std::mem::replace(&mut w.track_changes, false);
        let done = before != state && w.set(p.0, p.1, p.2, state);
        w.track_changes = tracking;
        if !done {
            return;
        }
        self.changed.push((p.0, p.1, p.2, state));
        if self.info(data, state).kind != Kind::Wire || self.info(data, before).kind != Kind::Wire {
            self.solved.clear();
        }
        self.notify(w, data, now, p);
    }

    /// Un bloc a changé en `p` : tout ce qui est à deux pas au plus (voisins, et voisins des
    /// blocs pleins voisins) est revu ; les observateurs tournés vers lui se déclenchent.
    fn notify(&mut self, w: &World, data: &GameData, now: u64, p: Pos) {
        for dx in -2i32..=2 {
            for dy in -2i32..=2 {
                for dz in -2i32..=2 {
                    if dx.abs() + dy.abs() + dz.abs() > 2 {
                        continue;
                    }
                    let q = (p.0 + dx, p.1 + dy, p.2 + dz);
                    if !World::in_bounds(q.1) {
                        continue;
                    }
                    if self.kind_at(w, data, q).listens() {
                        self.enqueue(q);
                    }
                }
            }
        }
        for f in 0..6 {
            let n = step(p, f);
            let s = w.get(n.0, n.1, n.2);
            if self.info(data, s).kind == Kind::Observer
                && observer_facing(data, s) == Some(opposite(f))
                && data.prop(s, "powered_bit") == Some(Prop::Int(0))
            {
                self.plan(now + 2, n);
            }
        }
    }

    fn drain(&mut self, w: &mut World, data: &GameData, now: u64, done: &mut usize) {
        while let Some(p) = self.queue.pop_front() {
            self.queued.remove(&p);
            *done += 1;
            if *done > BUDGET {
                // Le reste attend le tick suivant
                self.plan(now + 1, p);
                continue;
            }
            self.update(w, data, now, p);
        }
    }

    /// Un voisin a changé : le bloc en `p` réagit.
    fn update(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos) {
        let s = w.get(p.0, p.1, p.2);
        match self.info(data, s).kind {
            Kind::Wire => {
                // (sa forme d'abord : elle suit ses voisins, quel que soit le courant)
                if let Some(shaped) = self.wire_shape(w, data, p, s) {
                    self.set(w, data, now, p, shaped);
                }
                if !self.solved.contains(&p) {
                    self.solve_wires(w, data, now, p);
                }
            }
            Kind::Torch => {
                let want = self.torch_wants_lit(w, data, now, p, s);
                if want != lit_torch(data, s) {
                    self.plan(now + 2, p);
                }
            }
            Kind::Repeater => {
                if self.repeater_locked(w, data, p, s) {
                    return;
                }
                let want = self.diode_input(w, data, p, s) > 0;
                if want != powered_name(data, s) {
                    let delay = match data.prop(s, "repeater_delay") {
                        Some(Prop::Int(d)) => d.clamp(0, 3) as u64,
                        _ => 0,
                    };
                    self.plan(now + 2 * (delay + 1), p);
                }
            }
            Kind::Comparator => {
                self.comparators.insert(p);
                let out = self.comparator_wanted(w, data, p, s);
                if out != self.comparator_output(data, p, s) || (out > 0) != powered_name(data, s) {
                    self.plan(now + 2, p);
                }
            }
            Kind::Lamp => {
                let want = self.receives(w, data, p, None);
                let lit = name_is(data, s, "minecraft:lit_redstone_lamp");
                if want && !lit {
                    if let Some(next) = data.default_state("minecraft:lit_redstone_lamp") {
                        self.set(w, data, now, p, next);
                    }
                } else if !want && lit {
                    self.plan(now + 4, p);
                }
            }
            Kind::Opening => self.opening(w, data, now, p, s),
            Kind::Tnt => {
                if self.receives(w, data, p, None) {
                    self.actions.push(Action::Prime(p));
                }
            }
            Kind::Note => {
                let on = self.receives(w, data, p, None);
                if self.edge(p, on) && on {
                    self.actions.push(Action::Note(p));
                }
            }
            Kind::Command => {
                let on = self.receives(w, data, p, None);
                if self.edge(p, on) {
                    self.actions.push(Action::CommandPower(p, on));
                }
            }
            Kind::Rail => self.rail_line(w, data, now, p),
            Kind::Hopper => {
                let on = self.receives(w, data, p, None);
                if let Some(Prop::Int(bit)) = data.prop(s, "toggle_bit") {
                    if (bit == 1) != on {
                        if let Some(next) =
                            data.with_props(s, &[("toggle_bit", Prop::Int(on as i32))])
                        {
                            self.set(w, data, now, p, next);
                        }
                    }
                }
            }
            Kind::Dropper | Kind::Dispenser | Kind::Crafter => {
                let on = self.receives(w, data, p, None);
                let triggered = data.prop(s, "triggered_bit") == Some(Prop::Int(1));
                if on && !triggered {
                    if let Some(next) = data.with_props(s, &[("triggered_bit", Prop::Int(1))]) {
                        self.set(w, data, now, p, next);
                    }
                    self.plan(now + 4, p);
                } else if !on && triggered {
                    if let Some(next) = data.with_props(s, &[("triggered_bit", Prop::Int(0))]) {
                        self.set(w, data, now, p, next);
                    }
                }
            }
            Kind::Piston(sticky) => self.piston(w, data, now, p, s, sticky),
            Kind::Hook => self.hook_update(w, data, now, p, s),
            Kind::Tripwire => self.wake_hooks(w, data, p),
            Kind::Plugin => {
                let level = self.power_at(w, data, p);
                let before = self.plugin_levels.get(&p).copied().unwrap_or(0);
                if level != before {
                    if level == 0 {
                        self.plugin_levels.remove(&p);
                    } else if self.plugin_levels.len() < MAX_PENDING {
                        self.plugin_levels.insert(p, level);
                    }
                    self.actions.push(Action::PluginPower(p, level, before));
                }
            }
            Kind::Head => {
                // Une tête sans son piston (cassé) disparaît
                let Some(f) = piston_facing(data, s) else {
                    return;
                };
                let base = step(p, opposite(f));
                let bs = w.get(base.0, base.1, base.2);
                if !matches!(self.info(data, bs).kind, Kind::Piston(_))
                    || piston_facing(data, bs) != Some(f)
                {
                    let air = self.air;
                    self.set(w, data, now, p, air);
                }
            }
            _ => {}
        }
    }

    /// L'échéance d'une mise à jour programmée est arrivée.
    fn scheduled(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos) {
        let s = w.get(p.0, p.1, p.2);
        match self.info(data, s).kind {
            Kind::Torch => {
                let want = self.torch_wants_lit(w, data, now, p, s);
                if want == lit_torch(data, s) {
                    return;
                }
                let name = if want {
                    "minecraft:redstone_torch"
                } else {
                    "minecraft:unlit_redstone_torch"
                };
                let Some(next) = swap_block(data, s, name) else {
                    return;
                };
                // Grillée à force de clignoter
                let flips = self.torch_flips.entry(p).or_default();
                flips.push_back(now);
                while flips
                    .front()
                    .map(|t| now - t > BURNOUT_WINDOW)
                    .unwrap_or(false)
                {
                    flips.pop_front();
                }
                if flips.len() > BURNOUT_TOGGLES && !want {
                    self.burnt.insert(p, now + BURNOUT_REST);
                    self.torch_flips.remove(&p);
                    self.plan(now + BURNOUT_REST, p);
                }
                self.set(w, data, now, p, next);
            }
            Kind::Repeater => {
                if self.repeater_locked(w, data, p, s) {
                    return;
                }
                let input = self.diode_input(w, data, p, s) > 0;
                let on = powered_name(data, s);
                if !on {
                    if let Some(next) = swap_block(data, s, "minecraft:powered_repeater") {
                        self.set(w, data, now, p, next);
                    }
                    if !input {
                        // Une impulsion trop courte est allongée au délai du répéteur
                        self.update(w, data, now, p);
                    }
                } else if !input {
                    if let Some(next) = swap_block(data, s, "minecraft:unpowered_repeater") {
                        self.set(w, data, now, p, next);
                    }
                }
            }
            Kind::Comparator => {
                let out = self.comparator_wanted(w, data, p, s);
                let old = self.comparator_output(data, p, s);
                self.outputs.insert(p, out);
                let name = if out > 0 {
                    "minecraft:powered_comparator"
                } else {
                    "minecraft:unpowered_comparator"
                };
                let mut next = swap_block(data, s, name).unwrap_or(s);
                next = data
                    .with_props(next, &[("output_lit_bit", Prop::Int((out > 0) as i32))])
                    .unwrap_or(next);
                if next != s {
                    self.set(w, data, now, p, next);
                } else if old != out {
                    // Même apparence, autre signal : les voisins le relisent
                    self.solved.clear();
                    self.notify(w, data, now, p);
                }
            }
            Kind::Lamp => {
                if !self.receives(w, data, p, None) {
                    if let Some(next) = data.default_state("minecraft:redstone_lamp") {
                        self.set(w, data, now, p, next);
                    }
                }
            }
            Kind::Observer => {
                let on = data.prop(s, "powered_bit") == Some(Prop::Int(1));
                if let Some(next) = data.with_props(s, &[("powered_bit", Prop::Int(!on as i32))]) {
                    self.set(w, data, now, p, next);
                    if !on {
                        self.plan(now + 2, p);
                    }
                }
                // (le bloc derrière l'observateur est à deux pas de ce qu'il alimente)
            }
            Kind::Crafter => self.actions.push(Action::Craft(p)),
            Kind::Dropper | Kind::Dispenser => {
                if let Some(face) = facing(data, s) {
                    let dropper = self.info(data, s).kind == Kind::Dropper;
                    self.actions.push(Action::Dispense {
                        pos: p,
                        face,
                        dropper,
                    });
                }
            }
            Kind::Wire => self.solve_wires(w, data, now, p),
            Kind::Target => {
                if let Some(&(_, until)) = self.targets.get(&p) {
                    if until <= now {
                        self.targets.remove(&p);
                        self.solved.clear();
                        self.notify(w, data, now, p);
                    } else {
                        self.plan(until, p);
                    }
                }
            }
            _ => self.update(w, data, now, p),
        }
    }

    /// Front d'alimentation : vrai si l'état connu change.
    fn edge(&mut self, p: Pos, on: bool) -> bool {
        let before = self.powered.insert(p, on).unwrap_or(false);
        if !on {
            self.powered.remove(&p);
        }
        before != on
    }

    // ---- composants -------------------------------------------------------------------

    fn torch_wants_lit(&mut self, w: &World, data: &GameData, now: u64, p: Pos, s: u32) -> bool {
        if let Some(until) = self.burnt.get(&p) {
            if now < *until {
                return false;
            }
            self.burnt.remove(&p);
        }
        match torch_support(data, s) {
            Some(f) => self.input(w, data, p, f, false) == 0,
            None => true,
        }
    }

    /// Signal à l'entrée (arrière) d'un répéteur ou d'un comparateur.
    fn diode_input(&self, w: &World, data: &GameData, p: Pos, s: u32) -> u8 {
        match diode_output(data, s) {
            Some(out) => self.input(w, data, p, opposite(out), false),
            None => 0,
        }
    }

    /// Un répéteur est verrouillé par un répéteur ou un comparateur allumé qui le vise de côté.
    fn repeater_locked(&self, w: &World, data: &GameData, p: Pos, s: u32) -> bool {
        let Some(out) = diode_output(data, s) else {
            return false;
        };
        SIDES
            .iter()
            .filter(|f| **f != out && **f != opposite(out))
            .any(|f| {
                let n = step(p, *f);
                let ns = w.get(n.0, n.1, n.2);
                matches!(self.info(data, ns).kind, Kind::Repeater | Kind::Comparator)
                    && powered_name(data, ns)
                    && diode_output(data, ns) == Some(opposite(*f))
            })
    }

    /// Sortie voulue d'un comparateur : comparaison (l'arrière s'il est au moins égal aux
    /// côtés) ou soustraction.
    fn comparator_wanted(&self, w: &World, data: &GameData, p: Pos, s: u32) -> u8 {
        let Some(out) = diode_output(data, s) else {
            return 0;
        };
        let back = step(p, opposite(out));
        let rear = match container_signal(w, back) {
            Some(level) => level,
            None => {
                let level = self.input(w, data, p, opposite(out), false);
                // Comme le jeu : à travers un bloc plein, il lit le conteneur qui est derrière
                // (le tri d'objets classique, coffre derrière un bloc)
                let further = step(back, opposite(out));
                match container_signal(w, further) {
                    Some(c) if level < 15 && self.conductor_at(w, data, back) => c,
                    _ => level,
                }
            }
        };
        // Côtés : seulement la poudre, les répéteurs, les comparateurs et le bloc de redstone
        let side = SIDES
            .iter()
            .filter(|f| **f != out && **f != opposite(out))
            .map(|f| {
                let n = step(p, *f);
                match self.kind_at(w, data, n) {
                    Kind::Wire | Kind::Repeater | Kind::Comparator | Kind::Block => {
                        self.emit(w, data, n, opposite(*f)).0
                    }
                    _ => 0,
                }
            })
            .max()
            .unwrap_or(0);
        if data.prop(s, "output_subtract_bit") == Some(Prop::Int(1)) {
            rear.saturating_sub(side)
        } else if rear >= side {
            rear
        } else {
            0
        }
    }

    /// Rails de propulsion ou d'activation : comme dans le jeu, un rail alimenté passe le
    /// courant à ceux de même sorte qui le prolongent (en ligne droite ou en pente), jusqu'à
    /// 8 rails plus loin. Toute la ligne qui passe par `p` est revue d'un coup.
    fn rail_line(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos) {
        let s = w.get(p.0, p.1, p.2);
        let Some(kind) = data.block_name(s) else {
            return;
        };
        let mut nodes = vec![p];
        let mut index: HashMap<Pos, usize> = HashMap::from([(p, 0)]);
        let mut edges: Vec<Vec<usize>> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let mut list = Vec::new();
            for q in rail_links(data, w, nodes[i], kind) {
                let j = match index.get(&q) {
                    Some(j) => *j,
                    None if nodes.len() < MAX_RAIL_LINE => {
                        index.insert(q, nodes.len());
                        nodes.push(q);
                        nodes.len() - 1
                    }
                    None => continue,
                };
                list.push(j);
            }
            edges.push(list);
            i += 1;
        }
        // Distance au rail alimenté directement le plus proche
        let mut dist: Vec<usize> = vec![usize::MAX; nodes.len()];
        let mut todo = VecDeque::new();
        for (i, q) in nodes.iter().enumerate() {
            if self.receives(w, data, *q, None) {
                dist[i] = 0;
                todo.push_back(i);
            }
        }
        while let Some(i) = todo.pop_front() {
            for &j in &edges[i] {
                if dist[j] == usize::MAX {
                    dist[j] = dist[i] + 1;
                    todo.push_back(j);
                }
            }
        }
        for (i, q) in nodes.iter().enumerate() {
            let on = dist[i] <= RAIL_REACH;
            let qs = w.get(q.0, q.1, q.2);
            if let Some(Prop::Int(bit)) = data.prop(qs, "rail_data_bit") {
                if (bit == 1) != on {
                    if let Some(next) =
                        data.with_props(qs, &[("rail_data_bit", Prop::Int(on as i32))])
                    {
                        self.set(w, data, now, *q, next);
                    }
                }
            }
        }
    }

    // ---- pistons ----------------------------------------------------------------------
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod machines;
