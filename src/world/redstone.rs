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

    /// La poudre en `p` se relie-t-elle à ce qui est du côté `f` (horizontal) ?
    fn wire_links(&self, w: &World, data: &GameData, p: Pos, f: usize) -> bool {
        let n = step(p, f);
        let s = w.get(n.0, n.1, n.2);
        let i = self.info(data, s);
        match i.kind {
            Kind::Wire
            | Kind::Torch
            | Kind::Lever
            | Kind::Button
            | Kind::Plate(_)
            | Kind::Detector
            | Kind::Block
            | Kind::Source(_)
            | Kind::Plugin
            | Kind::Daylight
            | Kind::Target
            | Kind::TrappedChest
            | Kind::Hook
            | Kind::Comparator => return true,
            Kind::Repeater => {
                return diode_output(data, s)
                    .map(|o| o == f || o == opposite(f))
                    .unwrap_or(false)
            }
            Kind::Observer => return observer_facing(data, s).map(opposite) == Some(opposite(f)),
            _ => {}
        }
        if !i.conductor && self.kind_at(w, data, step(n, DOWN)) == Kind::Wire {
            return true;
        }
        !self.conductor_at(w, data, step(p, UP)) && self.kind_at(w, data, step(n, UP)) == Kind::Wire
    }

    /// Côtés vers lesquels la poudre envoie son signal. Seule, elle forme une croix et
    /// alimente ses quatre côtés (comme dans Bedrock) ; reliée d'un seul côté, elle file
    /// tout droit.
    fn wire_points(&self, w: &World, data: &GameData, p: Pos) -> Vec<usize> {
        let links: Vec<usize> = SIDES
            .iter()
            .copied()
            .filter(|f| self.wire_links(w, data, p, *f))
            .collect();
        match links.len() {
            0 => SIDES.to_vec(),
            1 => vec![links[0], opposite(links[0])],
            _ => links,
        }
    }

    /// La poudre en `p` dessinée comme le jeu l'attend : depuis la 1.26, Bedrock ne la relie plus
    /// de lui-même à ses voisines, il lit `redstone_north`… (`none`, `side` ou `up` quand elle
    /// grimpe le flanc d'un bloc). Seule, elle forme une croix ; reliée d'un seul côté, elle
    /// file tout droit (comme `wire_points`). None : rien à changer, ou des données sans ces états.
    fn wire_shape(&self, w: &World, data: &GameData, p: Pos, s: u32) -> Option<u32> {
        let points = self.wire_points(w, data, p);
        let roof = self.conductor_at(w, data, step(p, UP));
        let mut props: Vec<(&str, Prop)> = Vec::with_capacity(4);
        for f in SIDES {
            let key = match f {
                NORTH => "redstone_north",
                SOUTH => "redstone_south",
                WEST => "redstone_west",
                _ => "redstone_east",
            };
            let n = step(p, f);
            let value = if !points.contains(&f) {
                "none"
            } else if !roof
                && self.conductor_at(w, data, n)
                && self.kind_at(w, data, step(n, UP)) == Kind::Wire
            {
                "up"
            } else {
                "side"
            };
            props.push((key, Prop::Str(value.to_string())));
        }
        let next = data.with_props(s, &props)?;
        (next != s).then_some(next)
    }

    /// La forme que doit prendre tout de suite la poudre en `p` (None si ce n'est pas de la
    /// poudre ou si elle l'a déjà) : le serveur l'envoie dès la pose, sans attendre le tick.
    pub fn wire_shape_now(&self, w: &World, data: &GameData, p: Pos) -> Option<u32> {
        let s = w.get(p.0, p.1, p.2);
        if self.info(data, s).kind != Kind::Wire {
            return None;
        }
        self.wire_shape(w, data, p, s)
    }

    /// Poudres reliées directement à celle-ci (même hauteur, marche montante ou descendante).
    fn wire_neighbours(&self, w: &World, data: &GameData, p: Pos) -> Vec<Pos> {
        let mut out = Vec::new();
        let roof = self.conductor_at(w, data, step(p, UP));
        for f in SIDES {
            let n = step(p, f);
            let i = self.info(data, w.get(n.0, n.1, n.2));
            if i.kind == Kind::Wire {
                out.push(n);
                continue;
            }
            if !i.conductor && self.kind_at(w, data, step(n, DOWN)) == Kind::Wire {
                out.push(step(n, DOWN));
            }
            if !roof && self.kind_at(w, data, step(n, UP)) == Kind::Wire {
                out.push(step(n, UP));
            }
        }
        out
    }

    /// Recalcule d'un coup tout le réseau de poudre qui passe par `start`.
    fn solve_wires(&mut self, w: &mut World, data: &GameData, now: u64, start: Pos) {
        let mut nodes = vec![start];
        let mut index: HashMap<Pos, usize> = HashMap::from([(start, 0)]);
        let mut edges: Vec<Vec<usize>> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let mut list = Vec::new();
            for n in self.wire_neighbours(w, data, nodes[i]) {
                let j = match index.get(&n) {
                    Some(j) => *j,
                    None if nodes.len() < MAX_NETWORK => {
                        index.insert(n, nodes.len());
                        nodes.push(n);
                        nodes.len() - 1
                    }
                    None => continue,
                };
                list.push(j);
            }
            edges.push(list);
            i += 1;
        }
        // Signal venu d'ailleurs que de la poudre, puis propagation (−1 par bloc)
        let mut power: Vec<u8> = nodes
            .iter()
            .map(|p| {
                (0..6)
                    .map(|f| self.input(w, data, *p, f, true))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut heap: BinaryHeap<(u8, usize)> = power
            .iter()
            .enumerate()
            .filter(|(_, l)| **l > 1)
            .map(|(i, l)| (*l, i))
            .collect();
        while let Some((level, i)) = heap.pop() {
            if level != power[i] {
                continue;
            }
            for &j in &edges[i] {
                if power[j] < level - 1 {
                    power[j] = level - 1;
                    if power[j] > 1 {
                        heap.push((power[j], j));
                    }
                }
            }
        }
        for p in &nodes {
            self.solved.insert(*p);
        }
        for (i, p) in nodes.iter().enumerate() {
            let s = w.get(p.0, p.1, p.2);
            if signal(data, s) != power[i] {
                if let Some(next) =
                    data.with_props(s, &[("redstone_signal", Prop::Int(power[i] as i32))])
                {
                    self.set(w, data, now, *p, next);
                }
            }
        }
    }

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

    /// Porte, trappe, portillon : s'ouvre quand le signal arrive, se ferme quand il part.
    /// Entre deux, la main garde la main.
    fn opening(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos, s: u32) {
        let mut on = self.receives(w, data, p, None);
        // Porte : les deux moitiés comptent ensemble
        let other = match data.prop(s, "upper_block_bit") {
            Some(Prop::Int(1)) => Some(step(p, DOWN)),
            Some(Prop::Int(0)) => Some(step(p, UP)),
            _ => None,
        };
        let other = other.filter(|o| data.block_name(w.get(o.0, o.1, o.2)) == data.block_name(s));
        if let Some(o) = other {
            on |= self.receives(w, data, o, None);
        }
        // (une seule position retient l'état de la porte : la moitié basse)
        let key = match (other, data.prop(s, "upper_block_bit")) {
            (Some(o), Some(Prop::Int(1))) => o,
            _ => p,
        };
        if !self.edge(key, on) {
            return;
        }
        if data.prop(s, "open_bit") == Some(Prop::Int(on as i32)) {
            return;
        }
        let Some(next) = data.with_props(s, &[("open_bit", Prop::Int(on as i32))]) else {
            return;
        };
        self.set(w, data, now, p, next);
        if let Some(o) = other {
            let os = w.get(o.0, o.1, o.2);
            if let Some(n) = data.with_props(os, &[("open_bit", Prop::Int(on as i32))]) {
                self.set(w, data, now, o, n);
            }
        }
        self.actions.push(Action::Toggled(p, next));
    }

    // ---- pistons ----------------------------------------------------------------------

    fn piston(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos, s: u32, sticky: bool) {
        let Some(face) = piston_facing(data, s) else {
            return;
        };
        let front = step(p, face);
        let fs = w.get(front.0, front.1, front.2);
        let extended =
            self.info(data, fs).kind == Kind::Head && piston_facing(data, fs) == Some(face);
        let want = self.receives(w, data, p, Some(face));
        if self.ask_pistons && want != extended {
            // (un piston bloqué ne demande rien : il ne bougera pas de toute façon)
            let moved = if want {
                match self.structure(w, data, p, face, true) {
                    Some(plan) => plan.moved,
                    None => return,
                }
            } else if sticky {
                // (comme au vrai retrait, la tête compte comme déjà retirée)
                self.hollow.set(Some(front));
                let plan = self.structure(w, data, p, face, false);
                self.hollow.set(None);
                plan.map(|p| p.moved).unwrap_or_default()
            } else {
                Vec::new()
            };
            self.actions.push(Action::PistonAsk {
                pos: p,
                face,
                sticky,
                extend: want,
                moved,
            });
            return;
        }
        if want && !extended {
            self.extend(w, data, now, p, face, sticky);
        } else if !want && extended {
            self.retract(w, data, now, p, face, sticky);
        }
    }

    /// Fait bouger un piston qui avait demandé (`Action::PistonAsk`) et que les plugins ont
    /// laissé faire. Il revoit son courant : s'il a changé entre-temps, il ne bouge pas.
    /// Renvoie, comme `tick`, les blocs changés et les actions.
    pub fn perform_piston(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
    ) -> (Vec<(i32, i32, i32, u32)>, Vec<Action>) {
        let s = w.get(p.0, p.1, p.2);
        if let Kind::Piston(sticky) = self.info(data, s).kind {
            let ask = std::mem::replace(&mut self.ask_pistons, false);
            self.piston(w, data, now, p, s, sticky);
            self.ask_pistons = ask;
        }
        (
            std::mem::take(&mut self.changed),
            std::mem::take(&mut self.actions),
        )
    }

    /// Comment le bloc en `p` réagit à un piston (voir `PushRule`).
    fn push_rule(&self, w: &World, data: &GameData, p: Pos) -> PushRule {
        // (un chunk pas encore généré ou chargé arrête la machine : rien n'est généré pour
        // elle, comme le jeu qui ne fait pas tourner ce qui est loin des joueurs)
        if !World::in_bounds(p.1) || !self.simulated_at(w, p) {
            return PushRule::Blocked;
        }
        if self.hollow.get() == Some(p) {
            return PushRule::Air;
        }
        let s = w.get(p.0, p.1, p.2);
        if s == self.air {
            return PushRule::Air;
        }
        // (un bloc qui porte des données : coffre, four, entonnoir… ne bouge pas encore)
        if w.tiles.get(p).is_some() {
            return PushRule::Blocked;
        }
        match self.info(data, s).kind {
            // Un piston sorti ne bouge pas ; rentré, il se pousse comme un bloc
            Kind::Piston(_) => {
                let Some(f) = piston_facing(data, s) else {
                    return PushRule::Blocked;
                };
                let ahead = step(p, f);
                return if self.kind_at(w, data, ahead) == Kind::Head {
                    PushRule::Blocked
                } else {
                    PushRule::Moves
                };
            }
            Kind::Head => return PushRule::Blocked,
            _ => {}
        }
        push_rule(data, s)
    }

    /// La case est-elle dans la distance de simulation d'un joueur (et son chunk prêt) ?
    fn simulated_at(&self, w: &World, p: Pos) -> bool {
        let c = (p.0 >> 4, p.2 >> 4);
        if !w.is_ready(c.0, c.1) {
            return false;
        }
        match &self.simulated {
            None => true,
            Some((players, reach)) => players
                .iter()
                .any(|q| (q.0 - c.0).abs() <= *reach && (q.1 - c.1).abs() <= *reach),
        }
    }

    /// Le bloc en `p` peut-il bouger d'un cran vers `dir` ? (`crush` : un bloc fragile compte
    /// comme bougeable, il sera détruit). Comme `canPush` du jeu.
    fn can_push(
        &self,
        w: &World,
        data: &GameData,
        p: Pos,
        dir: usize,
        crush: bool,
        extending: bool,
    ) -> bool {
        let to = step(p, dir);
        if !World::in_bounds(p.1) || !World::in_bounds(to.1) {
            return false;
        }
        match self.push_rule(w, data, p) {
            PushRule::Blocked => false,
            PushRule::PushOnly => extending,
            PushRule::Breaks => crush,
            _ => true,
        }
    }

    /// Les blocs que déplace un piston en `p` qui pousse vers `face` (`extending`) ou qui
    /// rentre (collant : il tire le bloc devant sa tête, que la tête soit déjà retirée). Blocs
    /// de slime et de miel compris : ils entraînent ce qui les touche (le miel ne colle pas au
    /// slime), 12 blocs au plus. None : le piston est bloqué.
    fn structure(
        &self,
        w: &World,
        data: &GameData,
        p: Pos,
        face: usize,
        extending: bool,
    ) -> Option<PistonPlan> {
        let dir = if extending { face } else { opposite(face) };
        let start = if extending {
            step(p, face)
        } else {
            step(step(p, face), face)
        };
        let mut calc = Calc {
            piston: p,
            dir,
            extending,
            moved: Vec::new(),
            crushed: Vec::new(),
        };
        match self.push_rule(w, data, start) {
            PushRule::Air => return Some(calc.into_plan()),
            PushRule::Breaks => {
                if extending {
                    calc.crushed.push(start);
                }
                return Some(calc.into_plan());
            }
            _ => {}
        }
        if !self.can_push(w, data, start, dir, true, extending) {
            return if extending {
                None
            } else {
                Some(calc.into_plan())
            };
        }
        if !self.add_line(w, data, &mut calc, start, start, true)
            || !self.add_branches(w, data, &mut calc)
        {
            return if extending {
                None
            } else {
                Some(PistonPlan::default())
            };
        }
        Some(calc.into_plan())
    }

    /// Le bloc `b` colle-t-il au bloc collant `a` ?
    fn sticks(&self, w: &World, data: &GameData, a: Pos, b: Pos) -> bool {
        let PushRule::Sticky(ka) = self.push_rule(w, data, a) else {
            return false;
        };
        match self.push_rule(w, data, b) {
            PushRule::Sticky(kb) => ka == kb,
            PushRule::Moves => true,
            _ => false,
        }
    }

    fn add_line(
        &self,
        w: &World,
        data: &GameData,
        c: &mut Calc,
        origin: Pos,
        from: Pos,
        main: bool,
    ) -> bool {
        if self.push_rule(w, data, origin) == PushRule::Air {
            return true;
        }
        if !main && !self.sticks(w, data, from, origin) {
            return true;
        }
        if !self.can_push(w, data, origin, c.dir, false, c.extending)
            || origin == c.piston
            || c.moved.contains(&origin)
        {
            return true;
        }
        if c.moved.len() >= PUSH_LIMIT {
            return false;
        }
        c.moved.push(origin);
        // Les blocs collés derrière (du côté du piston) viennent avec
        let back = opposite(c.dir);
        let mut stuck = Vec::new();
        let mut cur = origin;
        loop {
            let next = step(cur, back);
            if !self.sticks(w, data, cur, next) {
                break;
            }
            if self.push_rule(w, data, next) == PushRule::Air
                || !self.can_push(w, data, next, c.dir, false, c.extending)
                || next == c.piston
            {
                break;
            }
            if stuck.len() + 1 + c.moved.len() > PUSH_LIMIT {
                return false;
            }
            stuck.push(next);
            cur = next;
        }
        let mut count = stuck.len();
        stuck.reverse();
        c.moved.extend(stuck);
        // Puis ce qui est devant, poussé à la file
        let mut ahead = origin;
        loop {
            ahead = step(ahead, c.dir);
            if let Some(index) = c.moved.iter().position(|q| *q == ahead) {
                // (la file rejoint des blocs déjà comptés : remise en ordre, comme le jeu)
                let len = c.moved.len();
                let mut list: Vec<Pos> = c.moved[..index].to_vec();
                list.extend_from_slice(&c.moved[len - count..]);
                list.extend_from_slice(&c.moved[index..len - count]);
                c.moved = list;
                return self.add_branches(w, data, c);
            }
            match self.push_rule(w, data, ahead) {
                PushRule::Air => return true,
                _ if !self.can_push(w, data, ahead, c.dir, true, c.extending)
                    || ahead == c.piston =>
                {
                    return false
                }
                PushRule::Breaks => {
                    c.crushed.push(ahead);
                    return true;
                }
                _ => {}
            }
            if c.moved.len() >= PUSH_LIMIT {
                return false;
            }
            c.moved.push(ahead);
            count += 1;
        }
    }

    /// Les blocs collants de la structure entraînent leurs voisins de côté.
    fn add_branches(&self, w: &World, data: &GameData, c: &mut Calc) -> bool {
        let mut i = 0;
        while i < c.moved.len() {
            let q = c.moved[i];
            if matches!(self.push_rule(w, data, q), PushRule::Sticky(_)) {
                for f in 0..6 {
                    if f / 2 == c.dir / 2 {
                        continue;
                    }
                    if !self.add_line(w, data, c, step(q, f), q, false) {
                        return false;
                    }
                }
            }
            i += 1;
        }
        true
    }

    /// Déplace d'un cran vers `dir` les blocs du plan : les fragiles sont détruits (le serveur
    /// les fait tomber en objets), les autres glissent ensemble. Ce qui regarde les cases
    /// vidées ou remplies (observateurs compris, même déplacés) le voit.
    fn move_blocks(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        plan: &PistonPlan,
        dir: usize,
    ) {
        let air = self.air;
        for q in &plan.crushed {
            let s = w.get(q.0, q.1, q.2);
            if s != air {
                self.actions.push(Action::Crushed(*q, s));
                self.set(w, data, now, *q, air);
            }
        }
        let states: Vec<u32> = plan.moved.iter().map(|q| w.get(q.0, q.1, q.2)).collect();
        for q in &plan.moved {
            self.set(w, data, now, *q, air);
        }
        for (q, s) in plan.moved.iter().zip(states) {
            self.set(w, data, now, step(*q, dir), s);
        }
        // Un observateur déplacé se déclenche (comme dans le jeu : mise à jour « déplacé »,
        // voir `BlockObserver` de PowerNukkitX) ; ce qui regarde une case vidée ou remplie aussi
        let mut touched: HashSet<Pos> = HashSet::new();
        for q in &plan.moved {
            let to = step(*q, dir);
            let s = w.get(to.0, to.1, to.2);
            if self.info(data, s).kind == Kind::Observer
                && data.prop(s, "powered_bit") == Some(Prop::Int(0))
            {
                self.plan(now + 2, to);
            }
        }
        for q in &plan.moved {
            touched.insert(*q);
            touched.insert(step(*q, dir));
        }
        for q in touched {
            for f in 0..6 {
                let n = step(q, f);
                let s = w.get(n.0, n.1, n.2);
                if self.info(data, s).kind == Kind::Observer
                    && observer_facing(data, s) == Some(opposite(f))
                    && data.prop(s, "powered_bit") == Some(Prop::Int(0))
                {
                    self.plan(now + 2, n);
                }
            }
        }
    }

    fn extend(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
        face: usize,
        sticky: bool,
    ) {
        let Some(plan) = self.structure(w, data, p, face, true) else {
            return;
        };
        let head = if sticky {
            "minecraft:sticky_piston_arm_collision"
        } else {
            "minecraft:piston_arm_collision"
        };
        let Some(head) = data.default_state(head).and_then(|h| {
            data.with_props(h, &[("facing_direction", Prop::Int(piston_value(face)))])
        }) else {
            return;
        };
        self.move_blocks(w, data, now, &plan, face);
        self.set(w, data, now, step(p, face), head);
        self.actions.push(Action::Piston {
            pos: p,
            face,
            sticky,
            extended: true,
        });
    }

    fn retract(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
        face: usize,
        sticky: bool,
    ) {
        let front = step(p, face);
        let air = self.air;
        self.set(w, data, now, front, air);
        if sticky {
            if let Some(plan) = self.structure(w, data, p, face, false) {
                self.move_blocks(w, data, now, &plan, opposite(face));
            }
        }
        self.actions.push(Action::Piston {
            pos: p,
            face,
            sticky,
            extended: false,
        });
    }
}

// ---- lecture des états -------------------------------------------------------------------

fn classify(data: &GameData, state: u32, air: u32) -> Info {
    if state == air {
        return Info {
            kind: Kind::None,
            conductor: false,
        };
    }
    let Some(name) = data.block_name(state) else {
        return Info {
            kind: Kind::None,
            conductor: false,
        };
    };
    let n = name.trim_start_matches("minecraft:");
    // Un bloc auquel un plugin a donné du courant, ou qui écoute le courant
    if let Some(b) = crate::block::custom::behaviour(name) {
        if b.power > 0 {
            return Info {
                kind: Kind::Source(b.power.min(15)),
                conductor: false,
            };
        }
        if b.redstone {
            return Info {
                kind: Kind::Plugin,
                conductor: false,
            };
        }
    }
    let kind = match n {
        "redstone_wire" => Kind::Wire,
        "redstone_torch" | "unlit_redstone_torch" => Kind::Torch,
        "powered_repeater" | "unpowered_repeater" => Kind::Repeater,
        "powered_comparator" | "unpowered_comparator" => Kind::Comparator,
        "lever" => Kind::Lever,
        "redstone_block" => Kind::Block,
        "redstone_lamp" | "lit_redstone_lamp" => Kind::Lamp,
        "tnt" => Kind::Tnt,
        "piston" => Kind::Piston(false),
        "sticky_piston" => Kind::Piston(true),
        "piston_arm_collision" | "sticky_piston_arm_collision" => Kind::Head,
        "dropper" => Kind::Dropper,
        "crafter" => Kind::Crafter,
        "dispenser" => Kind::Dispenser,
        "hopper" => Kind::Hopper,
        "noteblock" | "note_block" => Kind::Note,
        "command_block" | "chain_command_block" | "repeating_command_block" => Kind::Command,
        "observer" => Kind::Observer,
        "golden_rail" | "powered_rail" | "activator_rail" => Kind::Rail,
        "detector_rail" => Kind::Detector,
        "daylight_detector" | "daylight_detector_inverted" => Kind::Daylight,
        "target" => Kind::Target,
        "trapped_chest" => Kind::TrappedChest,
        "tripwire_hook" => Kind::Hook,
        "trip_wire" | "tripwire" => Kind::Tripwire,
        "light_weighted_pressure_plate" => Kind::Plate(Plate::Light),
        "heavy_weighted_pressure_plate" => Kind::Plate(Plate::Heavy),
        "stone_pressure_plate" | "polished_blackstone_pressure_plate" => Kind::Plate(Plate::Mobs),
        _ if n.ends_with("pressure_plate") => Kind::Plate(Plate::Everything),
        _ if n.ends_with("_button") => Kind::Button,
        _ if (n.ends_with("door") || n.ends_with("fence_gate"))
            && data.prop(state, "open_bit").is_some() =>
        {
            Kind::Opening
        }
        _ => Kind::None,
    };
    let conductor = match kind {
        Kind::None
        | Kind::Lamp
        | Kind::Tnt
        | Kind::Note
        | Kind::Command
        | Kind::Dropper
        | Kind::Dispenser
        | Kind::Crafter => conducts(data, state, n),
        _ => false,
    };
    Info { kind, conductor }
}

/// Bloc plein qui transmet le signal : pas le verre, la glace, les blocs lumineux, ni les
/// feuilles, ni ce qui ne remplit pas sa case.
fn conducts(data: &GameData, state: u32, n: &str) -> bool {
    if !crate::block::placement::is_full_block(data, state) {
        return false;
    }
    const NOT: [&str; 10] = [
        "glass",
        "ice",
        "glowstone",
        "sea_lantern",
        "beacon",
        "leaves",
        "barrier",
        "slime",
        "honey_block",
        "shroomlight",
    ];
    !NOT.iter().any(|x| n.contains(x))
        && !matches!(
            n,
            "observer"
                | "piston"
                | "sticky_piston"
                | "redstone_block"
                | "hopper"
                | "moving_block"
                | "light_block"
        )
}

/// Réaction d'un bloc (sans données attachées) à un piston, comme dans Bedrock (relevé dans
/// PowerNukkitX : `canBePushed`, `canBePulled`, `breaksWhenMoved`, `canStickBlocks`).
fn push_rule(data: &GameData, state: u32) -> PushRule {
    let n = data
        .block_name(state)
        .unwrap_or("")
        .trim_start_matches("minecraft:");
    if n.is_empty() {
        return PushRule::Blocked;
    }
    if n == "slime" || n == "slime_block" {
        return PushRule::Sticky(0);
    }
    if n == "honey_block" {
        return PushRule::Sticky(1);
    }
    if n.ends_with("glazed_terracotta") {
        return PushRule::PushOnly;
    }
    if data.hardness(state).map(|h| h < 0.0).unwrap_or(false)
        || matches!(
            n,
            "obsidian"
                | "crying_obsidian"
                | "glowingobsidian"
                | "bedrock"
                | "barrier"
                | "end_portal_frame"
                | "end_portal"
                | "portal"
                | "end_gateway"
                | "reinforced_deepslate"
                | "respawn_anchor"
                | "enchanting_table"
                | "moving_block"
                | "light_block"
                | "jukebox"
                | "grindstone"
                | "beacon"
                | "lodestone"
                | "ender_chest"
                | "mob_spawner"
                | "trial_spawner"
                | "vault"
                | "pointed_dripstone"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "sculk_shrieker"
                | "sculk_catalyst"
                | "creaking_heart"
                | "command_block"
                | "chain_command_block"
                | "repeating_command_block"
                | "structure_block"
                | "structure_void"
                | "jigsaw"
                | "allow"
                | "deny"
                | "border_block"
        )
        || n.starts_with("light_block")
    {
        return PushRule::Blocked;
    }
    if breaks_when_moved(n) {
        return PushRule::Breaks;
    }
    if crate::block::placement::is_full_block(data, state) {
        return PushRule::Moves;
    }
    // Bloc qui ne remplit pas sa case : poussé s'il tient seul (dalle, escalier, barrière,
    // trappe, rail, chaîne, enclume…), détruit sinon (plantes et le reste)
    const PUSHED: [&str; 26] = [
        "slab",
        "stairs",
        "fence",
        "_wall",
        "pane",
        "bars",
        "glass",
        "chain",
        "trapdoor",
        "rail",
        "anvil",
        "daylight_detector",
        "end_rod",
        "lightning_rod",
        "scaffolding",
        "farmland",
        "grass_path",
        "dirt_path",
        "hopper",
        "cauldron",
        "brewing_stand",
        "lectern",
        "bell",
        "conduit",
        "stonecutter",
        "observer",
    ];
    if PUSHED.iter().any(|x| n.contains(x))
        || matches!(
            n,
            "piston" | "sticky_piston" | "redstone_block" | "chest" | "trapped_chest" | "barrel"
        )
    {
        PushRule::Moves
    } else {
        PushRule::Breaks
    }
}

/// Blocs que Bedrock détruit quand un piston les pousse, même pleins (citrouille, pastèque,
/// feuilles, boîte de Shulker…), ou qui s'accrochent à un autre bloc (torches, portes…).
fn breaks_when_moved(n: &str) -> bool {
    const PARTS: [&str; 35] = [
        "torch",
        "carpet",
        "button",
        "lever",
        "pressure_plate",
        "redstone_wire",
        "repeater",
        "comparator",
        "sign",
        "banner",
        "candle",
        "skull",
        "ladder",
        "vine",
        "leaves",
        "cactus",
        "cocoa",
        "chorus",
        "shulker_box",
        "campfire",
        "snow_layer",
        "dragon_egg",
        "lichen",
        "sculk_vein",
        "frog_spawn",
        "frogspawn",
        "amethyst_cluster",
        "amethyst_bud",
        "budding_amethyst",
        "pot",
        "tripwire",
        "trip_wire",
        "web",
        "dripleaf",
        "propagule",
    ];
    (n.contains("door") && !n.contains("trapdoor"))
        || (n.contains("lantern") && n != "sea_lantern")
        || n == "bed"
        || n.ends_with("_bed")
        || n.ends_with("_head")
        || n == "cake"
        || n.ends_with("frame")
        || n.contains("pumpkin")
        || n.starts_with("melon")
        || n == "bamboo"
        || n == "bamboo_sapling"
        || n == "fire"
        || n == "soul_fire"
        || n == "heavy_core"
        || n == "hanging_roots"
        || n == "nether_wart"
        || n == "reeds"
        || n == "sugar_cane"
        || n == "kelp"
        || n == "waterlily"
        || n == "sweet_berry_bush"
        || n.ends_with("_egg")
        || PARTS.iter().any(|x| n.contains(x))
}

fn name_is(data: &GameData, s: u32, name: &str) -> bool {
    data.block_name(s) == Some(name)
}

fn signal(data: &GameData, s: u32) -> u8 {
    match data.prop(s, "redstone_signal") {
        Some(Prop::Int(v)) => v.clamp(0, 15) as u8,
        _ => 0,
    }
}

fn lit_torch(data: &GameData, s: u32) -> bool {
    name_is(data, s, "minecraft:redstone_torch")
}

fn powered_name(data: &GameData, s: u32) -> bool {
    data.block_name(s)
        .map(|n| n.starts_with("minecraft:powered_"))
        .unwrap_or(false)
}

/// Même bloc sous un autre nom (répéteur allumé, torche éteinte…), propriétés gardées.
fn swap_block(data: &GameData, s: u32, name: &str) -> Option<u32> {
    let base = data.default_state(name)?;
    let keys = data.prop_keys(s);
    let props: Vec<(String, Prop)> = keys
        .iter()
        .filter_map(|k| data.prop(s, k).map(|v| (k.clone(), v)))
        .collect();
    let refs: Vec<(&str, Prop)> = props.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    Some(data.with_props(base, &refs).unwrap_or(base))
}

/// Les deux sorties d'un rail droit (`rail_direction` 0 à 5) : (dx, dy, dz), dy = 1 quand la
/// voie monte de ce côté.
fn rail_exits(data: &GameData, s: u32) -> Option<[(i32, i32, i32); 2]> {
    Some(match data.prop(s, "rail_direction") {
        Some(Prop::Int(0)) => [(0, 0, -1), (0, 0, 1)],
        Some(Prop::Int(1)) => [(-1, 0, 0), (1, 0, 0)],
        Some(Prop::Int(2)) => [(-1, 0, 0), (1, 1, 0)],
        Some(Prop::Int(3)) => [(-1, 1, 0), (1, 0, 0)],
        Some(Prop::Int(4)) => [(0, 1, -1), (0, 0, 1)],
        Some(Prop::Int(5)) => [(0, 0, -1), (0, 1, 1)],
        _ => return None,
    })
}

/// Rails de même sorte (`kind`) reliés à celui en `p` : chacun mène à l'autre.
fn rail_links(data: &GameData, w: &World, p: Pos, kind: &str) -> Vec<Pos> {
    let leads = |from: Pos, to: Pos| -> bool {
        let fs = w.get(from.0, from.1, from.2);
        rail_exits(data, fs)
            .map(|exits| {
                exits.iter().any(|e| {
                    from.0 + e.0 == to.0
                        && from.2 + e.2 == to.2
                        && (from.1 + e.1 == to.1 || (e.1 == 0 && from.1 - 1 == to.1))
                })
            })
            .unwrap_or(false)
    };
    let s = w.get(p.0, p.1, p.2);
    let Some(exits) = rail_exits(data, s) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in exits {
        let mut spots = vec![(p.0 + e.0, p.1 + e.1, p.2 + e.2)];
        if e.1 == 0 {
            spots.push((p.0 + e.0, p.1 - 1, p.2 + e.2));
        }
        for q in spots {
            if World::in_bounds(q.1)
                && data.block_name(w.get(q.0, q.1, q.2)) == Some(kind)
                && leads(q, p)
            {
                out.push(q);
                break;
            }
        }
    }
    out
}

/// Côté où se trouve le bloc qui porte la torche.
fn torch_support(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "torch_facing_direction") {
        Some(Prop::Str(w)) if w == "top" || w == "unknown" => Some(DOWN),
        Some(Prop::Str(w)) => face_of_word(&w),
        _ => Some(DOWN),
    }
}

/// Côté vers lequel regarde un crochet (`direction` : 0 sud, 1 ouest, 2 nord, 3 est) : celui
/// où part son fil. Son support est à l'opposé.
fn hook_facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "direction") {
        Some(Prop::Int(0)) => Some(SOUTH),
        Some(Prop::Int(1)) => Some(WEST),
        Some(Prop::Int(2)) => Some(NORTH),
        Some(Prop::Int(3)) => Some(EAST),
        _ => None,
    }
}

/// Côté où se trouve le bloc qui porte le levier.
fn lever_support(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "lever_direction") {
        Some(Prop::Str(w)) if w.starts_with("up_") => Some(DOWN),
        Some(Prop::Str(w)) if w.starts_with("down_") => Some(UP),
        Some(Prop::Str(w)) => face_of_word(&w).map(opposite),
        _ => None,
    }
}

/// `facing_direction` (bouton, piston, distributeur, entonnoir).
fn facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "facing_direction") {
        Some(Prop::Int(v)) if (0..6).contains(&v) => Some(v as usize),
        _ => None,
    }
}

/// Côté où pousse un piston (ou vers lequel regarde sa tête). Bedrock note à l'horizontale le
/// côté opposé dans `facing_direction` (le sens du regard de qui l'a posé), pas en hauteur :
/// relevé dans PowerNukkitX (`BlockPistonBase::getBlockFace`) et Nukkit.
fn piston_facing(data: &GameData, s: u32) -> Option<usize> {
    facing(data, s).map(|f| if f > UP { opposite(f) } else { f })
}

/// `facing_direction` d'un piston ou de sa tête qui pousse vers `face`.
fn piston_value(face: usize) -> i32 {
    (if face > UP { opposite(face) } else { face }) as i32
}

/// Face que regarde un observateur (celle qui détecte) ; il émet par l'autre.
fn observer_facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "minecraft:facing_direction") {
        Some(Prop::Str(w)) => face_of_word(&w),
        Some(Prop::Int(v)) if (0..6).contains(&v) => Some(v as usize),
        _ => facing(data, s),
    }
}

/// Côté par lequel sort le signal d'un répéteur ou d'un comparateur. Le jeu note dans
/// `minecraft:cardinal_direction` le côté de l'entrée, tourné vers le joueur qui l'a posé
/// (comme `facing` dans Java) : la sortie est à l'opposé.
fn diode_output(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "minecraft:cardinal_direction") {
        Some(Prop::Str(w)) => face_of_word(&w).map(opposite),
        _ => None,
    }
}

/// Signal d'un capteur de lumière, comme dans le jeu : la lumière du ciel qui lui parvient
/// (`sky`, 0 à 15), moins l'assombrissement de l'heure et de la pluie, pondérée par la
/// hauteur du soleil ; inversé, 15 moins ce qui reste.
pub fn daylight_signal(sky: u8, time: i64, rain: f32, thunder: f32, inverted: bool) -> u8 {
    use std::f32::consts::PI;
    // Angle du soleil (0 à midi… comme `getTimeOfDay` du jeu)
    let d = ((time.rem_euclid(24_000)) as f32 / 24_000.0 - 0.25).rem_euclid(1.0);
    let e = 0.5 - (d * PI).cos() / 2.0;
    let angle = (d * 2.0 + e) / 3.0;
    // Assombrissement du ciel, de 0 (plein jour) à 11 (nuit)
    let mut light = 1.0 - ((angle * PI * 2.0).cos() * 2.0 + 0.5).clamp(0.0, 1.0);
    light = 1.0 - light;
    light *= 1.0 - rain * 5.0 / 16.0;
    light *= 1.0 - thunder * 5.0 / 16.0;
    let darken = ((1.0 - light) * 11.0) as i32;
    let mut level = sky as i32 - darken;
    if inverted {
        level = 15 - level;
    } else if level > 0 {
        let mut sun = angle * PI * 2.0;
        let toward = if sun < PI { 0.0 } else { PI * 2.0 };
        sun += (toward - sun) * 0.2;
        level = (level as f32 * sun.cos()).round() as i32;
    }
    level.clamp(0, 15) as u8
}

/// Signal d'une cible touchée en `hit` (position dans le bloc, de 0 à 1 sur chaque axe) par
/// un projectile venu à la vitesse `vel` : 15 au centre de la face, 1 sur le bord.
pub fn target_signal(hit: (f32, f32, f32), vel: (f32, f32, f32)) -> u8 {
    let h = [
        hit.0.clamp(0.0, 1.0),
        hit.1.clamp(0.0, 1.0),
        hit.2.clamp(0.0, 1.0),
    ];
    let v = [vel.0, vel.1, vel.2];
    // Face d'entrée : l'axe où le projectile est entré le plus récemment
    let mut axis = 0;
    let mut best = f32::MAX;
    for i in 0..3 {
        if v[i].abs() < 1e-4 {
            continue;
        }
        let depth = if v[i] > 0.0 { h[i] } else { 1.0 - h[i] };
        let t = depth / v[i].abs();
        if t < best {
            best = t;
            axis = i;
        }
    }
    let off = (0..3)
        .filter(|i| *i != axis)
        .map(|i| (h[i] - 0.5).abs())
        .fold(0.0f32, f32::max);
    (15.0 * ((0.5 - off) / 0.5).clamp(0.0, 1.0)).ceil().max(1.0) as u8
}

/// Signal qu'un comparateur lit d'un conteneur : 0 s'il est vide, puis de 1 à 15 selon son
/// remplissage. None : pas un conteneur.
pub fn container_signal(w: &World, p: Pos) -> Option<u8> {
    let tile = w.tiles.get(p)?;
    if let Some(level) = tile.comparator_signal() {
        return Some(level);
    }
    let inv = tile.inventory()?;
    let slots = inv.slots();
    if slots.is_empty() {
        return Some(0);
    }
    let mut fill = 0.0f32;
    let mut any = false;
    for it in slots {
        if it.id != 0 && it.count > 0 {
            any = true;
            fill += it.count as f32 / crate::item::max_stack_of(it.id).max(1) as f32;
        }
    }
    if !any {
        return Some(0);
    }
    Some((1.0 + fill / slots.len() as f32 * 14.0).floor().min(15.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Option<(World, Redstone, GameData)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = GameData::load(&dir).ok()?;
        let w = World::new();
        let r = Redstone::new(w.air);
        Some((w, r, data))
    }

    fn st(d: &GameData, spec: &str) -> u32 {
        d.state_from_spec(spec)
            .unwrap_or_else(|| panic!("état inconnu : {}", spec))
    }

    /// Pose un bloc comme le ferait le serveur, puis fait tourner la redstone.
    fn put(w: &mut World, r: &mut Redstone, d: &GameData, t: &mut u64, p: Pos, spec: &str) {
        let s = st(d, spec);
        w.set(p.0, p.1, p.2, s);
        r.block_changed(p);
        run(w, r, d, t, 1);
    }

    fn run(w: &mut World, r: &mut Redstone, d: &GameData, t: &mut u64, ticks: u64) -> Vec<Action> {
        let mut all = Vec::new();
        for _ in 0..ticks {
            let (_, actions) = r.tick(w, d, *t);
            all.extend(actions);
            *t += 1;
        }
        all
    }

    fn name(w: &World, d: &GameData, p: Pos) -> String {
        d.block_name(w.get(p.0, p.1, p.2))
            .unwrap_or("?")
            .trim_start_matches("minecraft:")
            .to_string()
    }

    fn sig(w: &World, d: &GameData, p: Pos) -> u8 {
        signal(d, w.get(p.0, p.1, p.2))
    }

    /// Le sol du monde plat est en y = -61 : on travaille en y = -60.
    const Y: i32 = -60;

    #[test]
    fn a_lever_powers_a_line_of_dust_that_fades() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        for x in 1..=17 {
            put(
                &mut w,
                &mut r,
                &d,
                &mut t,
                (x, Y, 0),
                "minecraft:redstone_wire",
            );
        }
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=0]",
        );
        assert_eq!(sig(&w, &d, (1, Y, 0)), 0);
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=1]",
        );
        assert_eq!(sig(&w, &d, (1, Y, 0)), 15);
        assert_eq!(sig(&w, &d, (2, Y, 0)), 14);
        assert_eq!(sig(&w, &d, (15, Y, 0)), 1);
        assert_eq!(sig(&w, &d, (16, Y, 0)), 0);
        // Levier baissé : tout s'éteint
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=0]",
        );
        for x in 1..=17 {
            assert_eq!(sig(&w, &d, (x, Y, 0)), 0, "x = {}", x);
        }
    }

    /// Une source retirée sans prévenir la redstone (un levier qui perd son appui, une
    /// explosion…) : la poudre s'éteint quand même. Bug vu en jeu : elle restait allumée.
    #[test]
    fn dust_goes_dark_when_its_source_vanishes_by_any_path() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        for x in 1..=3 {
            put(
                &mut w,
                &mut r,
                &d,
                &mut t,
                (x, Y, 0),
                "minecraft:redstone_wire",
            );
        }
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y + 1, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=1]",
        );
        assert_eq!(
            sig(&w, &d, (1, Y, 0)),
            15,
            "le bloc sous le levier alimente la poudre"
        );
        // Le bloc cassé, le levier tombe : deux changements faits directement dans le monde
        let air = w.air;
        w.set(0, Y + 1, 0, air);
        w.set(0, Y, 0, air);
        run(&mut w, &mut r, &d, &mut t, 1);
        for x in 1..=3 {
            assert_eq!(sig(&w, &d, (x, Y, 0)), 0, "x = {}", x);
        }
    }

    #[test]
    fn dust_climbs_steps_and_lights_a_lamp() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Une marche : bloc en (2, Y, 0), poudre dessus
        put(&mut w, &mut r, &d, &mut t, (2, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y + 1, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (3, Y + 1, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (4, Y + 1, 0),
            "minecraft:redstone_lamp",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(sig(&w, &d, (1, Y, 0)), 15);
        assert_eq!(sig(&w, &d, (2, Y + 1, 0)), 14);
        assert_eq!(sig(&w, &d, (3, Y + 1, 0)), 13);
        assert_eq!(name(&w, &d, (4, Y + 1, 0)), "lit_redstone_lamp");
        // Bloc de redstone retiré : la lampe s'éteint 4 ticks plus tard
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:air");
        assert_eq!(name(&w, &d, (4, Y + 1, 0)), "lit_redstone_lamp");
        run(&mut w, &mut r, &d, &mut t, 5);
        assert_eq!(name(&w, &d, (4, Y + 1, 0)), "redstone_lamp");
    }

    #[test]
    fn a_powered_block_turns_its_torch_off_after_two_ticks() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:stone");
        // Torche contre la face est du bloc : son support est à l'ouest
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_torch[torch_facing_direction=west]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:redstone_wire",
        );
        assert_eq!(sig(&w, &d, (2, Y, 0)), 15);
        // Levier posé sur le bloc : il l'alimente fortement
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y + 1, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=1]",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "redstone_torch");
        run(&mut w, &mut r, &d, &mut t, 2);
        assert_eq!(name(&w, &d, (1, Y, 0)), "unlit_redstone_torch");
        assert_eq!(sig(&w, &d, (2, Y, 0)), 0);
    }

    #[test]
    fn dust_on_a_block_powers_it_weakly() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Poudre qui pointe vers un bloc : le bloc allume une lampe, mais pas une autre poudre
        put(&mut w, &mut r, &d, &mut t, (2, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (3, Y, 0),
            "minecraft:redstone_lamp",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 1),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(sig(&w, &d, (1, Y, 0)), 15);
        assert_eq!(name(&w, &d, (3, Y, 0)), "lit_redstone_lamp");
        assert_eq!(sig(&w, &d, (2, Y, 1)), 0);
    }

    #[test]
    fn a_repeater_waits_its_delay_and_restores_full_power() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Répéteur qui sort vers l'est : son entrée (cardinal_direction) est à l'ouest
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:unpowered_repeater[minecraft:cardinal_direction=west,repeater_delay=3]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:redstone_block",
        );
        // Délai 4 (8 ticks)
        run(&mut w, &mut r, &d, &mut t, 6);
        assert_eq!(name(&w, &d, (1, Y, 0)), "unpowered_repeater");
        run(&mut w, &mut r, &d, &mut t, 3);
        assert_eq!(name(&w, &d, (1, Y, 0)), "powered_repeater");
        assert_eq!(sig(&w, &d, (2, Y, 0)), 15);
        // Un répéteur ne renvoie rien vers l'arrière
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:air");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:redstone_wire",
        );
        assert_eq!(sig(&w, &d, (0, Y, 0)), 0);
        run(&mut w, &mut r, &d, &mut t, 10);
        assert_eq!(name(&w, &d, (1, Y, 0)), "unpowered_repeater");
        assert_eq!(sig(&w, &d, (2, Y, 0)), 0);
    }

    #[test]
    fn a_comparator_compares_and_subtracts() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Entrée arrière : poudre à 15 - 1 = 14 ; côté : poudre à 15 - 3 = 12
        for x in -2..=-1 {
            put(
                &mut w,
                &mut r,
                &d,
                &mut t,
                (x, Y, 0),
                "minecraft:redstone_wire",
            );
        }
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:unpowered_comparator[minecraft:cardinal_direction=west,output_subtract_bit=0]");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-3, Y, 0),
            "minecraft:redstone_block",
        );
        run(&mut w, &mut r, &d, &mut t, 3);
        assert_eq!(name(&w, &d, (0, Y, 0)), "powered_comparator");
        assert_eq!(
            sig(&w, &d, (1, Y, 0)),
            14,
            "le comparateur rend le signal de son entrée"
        );
        for z in 1..=4 {
            put(
                &mut w,
                &mut r,
                &d,
                &mut t,
                (0, Y, z),
                "minecraft:redstone_wire",
            );
        }
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 5),
            "minecraft:redstone_block",
        );
        run(&mut w, &mut r, &d, &mut t, 3);
        assert_eq!(sig(&w, &d, (0, Y, 1)), 12);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 14, "14 >= 12 : comparaison passée");
        // Soustraction : 14 - 12 = 2
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:unpowered_comparator[minecraft:cardinal_direction=west,output_subtract_bit=1]");
        run(&mut w, &mut r, &d, &mut t, 3);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 2);
    }

    #[test]
    fn a_torch_clock_blinks_then_burns_out() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Torche contre un bloc ; la poudre qu'elle allume revient sur ce bloc et l'éteint
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 1),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 1),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y + 1, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_torch[torch_facing_direction=west]",
        );
        let mut flips = 0;
        let mut was = name(&w, &d, (1, Y, 0));
        for _ in 0..60 {
            run(&mut w, &mut r, &d, &mut t, 1);
            let now = name(&w, &d, (1, Y, 0));
            flips += (now != was) as u32;
            was = now;
        }
        assert!(flips >= 8, "l'horloge clignote ({} changements)", flips);
        // Grillée : éteinte un bon moment
        for _ in 0..80 {
            run(&mut w, &mut r, &d, &mut t, 1);
            assert_eq!(name(&w, &d, (1, Y, 0)), "unlit_redstone_torch");
        }
    }

    #[test]
    fn a_button_opens_an_iron_door_and_it_closes_after() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:iron_door[upper_block_bit=0,open_bit=0]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y + 1, 0),
            "minecraft:iron_door[upper_block_bit=1,open_bit=0]",
        );
        put(&mut w, &mut r, &d, &mut t, (1, Y, 0), "minecraft:stone");
        // Bouton contre la face est du bloc (face cliquée : est)
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:stone_button[facing_direction=5,button_pressed_bit=1]",
        );
        let open = |w: &World, y: i32| d.prop(w.get(0, y, 0), "open_bit") == Some(Prop::Int(1));
        assert!(
            open(&w, Y) && open(&w, Y + 1),
            "le bouton alimente le bloc, qui ouvre la porte"
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:stone_button[facing_direction=5,button_pressed_bit=0]",
        );
        assert!(!open(&w, Y) && !open(&w, Y + 1));
    }

    #[test]
    fn a_powered_tnt_primes() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:tnt");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        w.set(2, Y, 0, st(&d, "minecraft:redstone_block"));
        r.block_changed((2, Y, 0));
        let actions = run(&mut w, &mut r, &d, &mut t, 1);
        assert!(actions.contains(&Action::Prime((0, Y, 0))), "{:?}", actions);
    }

    fn shape(w: &World, d: &GameData, p: Pos) -> [String; 4] {
        let s = w.get(p.0, p.1, p.2);
        [
            "redstone_north",
            "redstone_south",
            "redstone_west",
            "redstone_east",
        ]
        .map(|k| match d.prop(s, k) {
            Some(Prop::Str(v)) => v,
            other => format!("{:?}", other),
        })
    }

    /// Bug vu en jeu (Bedrock 1.26) : deux poudres côte à côte restaient deux croix. Le jeu
    /// dessine la poudre d'après ses états `redstone_north`… que le serveur doit remplir.
    #[test]
    fn dust_draws_lines_from_its_connection_states() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:redstone_wire",
        );
        // Seule : une croix
        assert_eq!(shape(&w, &d, (0, Y, 0)), ["side", "side", "side", "side"]);
        // Une voisine à l'est : les deux filent d'ouest en est
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        assert_eq!(shape(&w, &d, (0, Y, 0)), ["none", "none", "side", "side"]);
        assert_eq!(shape(&w, &d, (1, Y, 0)), ["none", "none", "side", "side"]);
        // Une troisième au nord de la première : un coin
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, -1),
            "minecraft:redstone_wire",
        );
        assert_eq!(shape(&w, &d, (0, Y, 0)), ["side", "none", "none", "side"]);
        // Une marche : la poudre grimpe le flanc du bloc à l'ouest
        put(&mut w, &mut r, &d, &mut t, (-1, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y + 1, 0),
            "minecraft:redstone_wire",
        );
        assert_eq!(shape(&w, &d, (0, Y, 0)), ["side", "none", "up", "side"]);
        // Le courant ne change pas la forme
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(sig(&w, &d, (1, Y, 0)), 15);
        assert_eq!(shape(&w, &d, (1, Y, 0)), ["none", "none", "side", "side"]);
        // La voisine retirée : la poudre redevient une ligne puis une croix
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:air");
        assert_eq!(shape(&w, &d, (0, Y, -1)), ["side", "side", "side", "side"]);
    }

    /// Bug vu en jeu : un piston alimenté par derrière ne bougeait pas. Bedrock note à
    /// l'horizontale le côté opposé à la tête ; le serveur prenait le côté alimenté pour l'avant.
    #[test]
    fn a_piston_powered_from_behind_pushes_where_its_head_looks() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Posé par un joueur qui regarde vers l'ouest : la tête regarde l'est (vers lui)
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:piston[facing_direction=4]",
        );
        put(&mut w, &mut r, &d, &mut t, (1, Y, 0), "minecraft:stone");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=1]",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "piston_arm_collision");
        assert_eq!(name(&w, &d, (2, Y, 0)), "stone");
        // (la tête porte la même valeur que le piston)
        assert_eq!(
            d.prop(w.get(1, Y, 0), "facing_direction"),
            Some(Prop::Int(4))
        );
    }

    #[test]
    fn pistons_push_and_sticky_pistons_pull() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Piston qui pousse vers l'est (Bedrock note l'ouest : le regard de qui l'a posé), deux blocs devant lui
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:sticky_piston[facing_direction=4]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:oak_planks",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:cobblestone",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "sticky_piston_arm_collision");
        assert_eq!(name(&w, &d, (2, Y, 0)), "oak_planks");
        assert_eq!(name(&w, &d, (3, Y, 0)), "cobblestone");
        put(&mut w, &mut r, &d, &mut t, (-1, Y, 0), "minecraft:air");
        assert_eq!(
            name(&w, &d, (1, Y, 0)),
            "oak_planks",
            "le piston collant ramène le bloc"
        );
        assert_eq!(name(&w, &d, (2, Y, 0)), "air");
        assert_eq!(name(&w, &d, (3, Y, 0)), "cobblestone");
        // De l'obsidienne bloque le piston
        put(&mut w, &mut r, &d, &mut t, (2, Y, 0), "minecraft:obsidian");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "oak_planks");
    }

    /// Quand un plugin écoute les pistons, le piston demande avant de bouger (avec les blocs
    /// qu'il déplace) et ne bouge qu'avec `perform_piston` : un plugin de zones peut refuser.
    #[test]
    fn a_piston_asks_before_moving_when_plugins_listen() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        r.ask_pistons = true;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:sticky_piston[facing_direction=4]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:oak_planks",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:cobblestone",
        );
        let s = st(&d, "minecraft:redstone_block");
        w.set(-1, Y, 0, s);
        r.block_changed((-1, Y, 0));
        let actions = run(&mut w, &mut r, &d, &mut t, 1);
        let asked: Vec<&Action> = actions
            .iter()
            .filter(|a| matches!(a, Action::PistonAsk { .. }))
            .collect();
        assert_eq!(
            asked,
            [&Action::PistonAsk {
                pos: (0, Y, 0),
                face: 5,
                sticky: true,
                extend: true,
                moved: vec![(1, Y, 0), (2, Y, 0)],
            }]
        );
        // Refusé (rien n'est fait) : le piston reste rentré
        assert_eq!(name(&w, &d, (1, Y, 0)), "oak_planks");
        // Accordé : il sort
        let (changed, actions) = r.perform_piston(&mut w, &d, t, (0, Y, 0));
        assert!(!changed.is_empty());
        assert!(actions
            .iter()
            .any(|a| matches!(a, Action::Piston { extended: true, .. })));
        assert_eq!(name(&w, &d, (1, Y, 0)), "sticky_piston_arm_collision");
        assert_eq!(name(&w, &d, (3, Y, 0)), "cobblestone");
        // En rentrant, le piston collant annonce le bloc qu'il ramène
        w.set(-1, Y, 0, w.air);
        r.block_changed((-1, Y, 0));
        let actions = run(&mut w, &mut r, &d, &mut t, 1);
        assert!(actions.contains(&Action::PistonAsk {
            pos: (0, Y, 0),
            face: 5,
            sticky: true,
            extend: false,
            moved: vec![(2, Y, 0)],
        }));
        assert_eq!(name(&w, &d, (1, Y, 0)), "sticky_piston_arm_collision");
    }

    #[test]
    fn a_broken_piston_loses_its_head() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:piston[facing_direction=1]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:lever[lever_direction=up_east_west,open_bit=1]",
        );
        assert_eq!(name(&w, &d, (0, Y + 1, 0)), "piston_arm_collision");
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:air");
        assert_eq!(name(&w, &d, (0, Y + 1, 0)), "air");
    }

    #[test]
    fn a_piston_pushes_twelve_blocks_but_not_thirteen() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:piston[facing_direction=4]",
        );
        for x in 1..=13 {
            put(&mut w, &mut r, &d, &mut t, (x, Y, 0), "minecraft:stone");
        }
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "stone", "13 blocs : trop lourd");
        put(&mut w, &mut r, &d, &mut t, (13, Y, 0), "minecraft:air");
        put(&mut w, &mut r, &d, &mut t, (-1, Y, 0), "minecraft:air");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:redstone_block",
        );
        assert_eq!(name(&w, &d, (1, Y, 0)), "piston_arm_collision");
        assert_eq!(name(&w, &d, (13, Y, 0)), "stone");
    }

    #[test]
    fn an_observer_sends_a_pulse() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Observateur qui regarde l'est ; il émet vers l'ouest, dans une lampe
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:observer[minecraft:facing_direction=east]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y, 0),
            "minecraft:redstone_lamp",
        );
        run(&mut w, &mut r, &d, &mut t, 10);
        assert_eq!(name(&w, &d, (-1, Y, 0)), "redstone_lamp");
        put(&mut w, &mut r, &d, &mut t, (1, Y, 0), "minecraft:stone");
        run(&mut w, &mut r, &d, &mut t, 2);
        assert_eq!(name(&w, &d, (-1, Y, 0)), "lit_redstone_lamp");
        run(&mut w, &mut r, &d, &mut t, 10);
        assert_eq!(name(&w, &d, (-1, Y, 0)), "redstone_lamp");
    }

    #[test]
    fn pressure_plates_press_and_release() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:stone_pressure_plate",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_lamp",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (3, Y, 0),
            "minecraft:light_weighted_pressure_plate",
        );
        // Un objet sur la plaque de pierre : rien ; un joueur : elle s'enfonce
        r.step_on(&mut w, &d, t, &[((0, Y, 0), false)]);
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (0, Y, 0)), 0);
        r.step_on(
            &mut w,
            &d,
            t,
            &[
                ((0, Y, 0), true),
                ((3, Y, 0), false),
                ((3, Y, 0), false),
                ((3, Y, 0), true),
            ],
        );
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (0, Y, 0)), 15);
        assert_eq!(sig(&w, &d, (3, Y, 0)), 3);
        assert_eq!(name(&w, &d, (1, Y, 0)), "lit_redstone_lamp");
        for _ in 0..25 {
            r.step_on(&mut w, &d, t, &[]);
            run(&mut w, &mut r, &d, &mut t, 1);
        }
        assert_eq!(sig(&w, &d, (0, Y, 0)), 0);
        assert_eq!(sig(&w, &d, (3, Y, 0)), 0);
        assert_eq!(name(&w, &d, (1, Y, 0)), "redstone_lamp");
    }

    #[test]
    fn a_detector_rail_powers_while_a_cart_is_on_it() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:detector_rail",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_lamp",
        );
        r.step_on(&mut w, &d, t, &[((0, Y, 0), false)]);
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(name(&w, &d, (1, Y, 0)), "lit_redstone_lamp");
        for _ in 0..25 {
            r.step_on(&mut w, &d, t, &[]);
            run(&mut w, &mut r, &d, &mut t, 1);
        }
        assert_eq!(name(&w, &d, (1, Y, 0)), "redstone_lamp");
    }

    #[test]
    fn a_dropper_fires_once_per_pulse() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:dropper[facing_direction=1]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_block",
        );
        let actions = run(&mut w, &mut r, &d, &mut t, 6);
        assert_eq!(
            actions,
            vec![Action::Dispense {
                pos: (0, Y, 0),
                face: UP,
                dropper: true
            }]
        );
        assert!(
            run(&mut w, &mut r, &d, &mut t, 20).is_empty(),
            "rien tant que le signal reste"
        );
    }

    #[test]
    fn a_crafter_crafts_once_per_pulse() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:crafter");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_block",
        );
        let actions = run(&mut w, &mut r, &d, &mut t, 6);
        assert_eq!(actions, vec![Action::Craft((0, Y, 0))]);
        assert!(run(&mut w, &mut r, &d, &mut t, 20).is_empty());
        // La grille d'un crafter : quatre planches font un établi
        let mut grid: [Option<(String, u8)>; 9] = Default::default();
        for i in [0, 1, 3, 4] {
            grid[i] = Some(("minecraft:oak_planks".to_string(), 1));
        }
        let (out, count, used) = d.recipes.find(&grid).expect("une recette");
        assert_eq!(
            (out.as_str(), count, used.len()),
            ("minecraft:crafting_table", 1, 4)
        );
    }

    #[test]
    fn a_comparator_reads_a_chest() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:chest");
        let mut chest = crate::tile::ContainerTile::new(crate::block::TileType::Chest);
        use crate::tile::Tile;
        // 64 pierres dans un coffre de 27 cases : 1 + 1/27 × 14 → 1
        chest
            .inventory_mut()
            .unwrap()
            .set_item(0, crate::item::ItemStack::new(1, 64, 0));
        w.tiles.insert((0, Y, 0), Box::new(chest));
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:unpowered_comparator[minecraft:cardinal_direction=west]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:redstone_wire",
        );
        run(&mut w, &mut r, &d, &mut t, 4);
        assert_eq!(sig(&w, &d, (2, Y, 0)), 1);
    }

    #[test]
    fn a_daylight_detector_follows_what_the_server_says() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:daylight_detector",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (2, Y, 0),
            "minecraft:redstone_lamp",
        );
        assert!(r.set_daylight(&mut w, &d, t, (0, Y, 0), 12));
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 12);
        assert_eq!(name(&w, &d, (2, Y, 0)), "lit_redstone_lamp");
        assert!(!r.set_daylight(&mut w, &d, t, (0, Y, 0), 12));
        r.set_daylight(&mut w, &d, t, (0, Y, 0), 0);
        run(&mut w, &mut r, &d, &mut t, 6);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 0);
        assert_eq!(name(&w, &d, (2, Y, 0)), "redstone_lamp");
    }

    #[test]
    fn a_target_gives_a_short_pulse() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(&mut w, &mut r, &d, &mut t, (0, Y, 0), "minecraft:target");
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        r.hit_target(&w, &d, t, (0, Y, 0), 9, 8);
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 9);
        run(&mut w, &mut r, &d, &mut t, 10);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 0);
    }

    #[test]
    fn a_trapped_chest_counts_its_viewers() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:trapped_chest",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (1, Y, 0),
            "minecraft:redstone_wire",
        );
        r.set_viewers(&w, &d, t, (0, Y, 0), 2);
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 2);
        r.set_viewers(&w, &d, t, (0, Y, 0), 0);
        run(&mut w, &mut r, &d, &mut t, 1);
        assert_eq!(sig(&w, &d, (1, Y, 0)), 0);
    }

    #[test]
    fn a_tripwire_powers_both_hooks_while_trodden() {
        let Some((mut w, mut r, d)) = setup() else {
            return;
        };
        let mut t = 0;
        // Crochet à l'ouest tourné vers l'est (3), crochet à l'est tourné vers l'ouest (1)
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y, 0),
            "minecraft:tripwire_hook[direction=3]",
        );
        for x in 1..=4 {
            put(&mut w, &mut r, &d, &mut t, (x, Y, 0), "minecraft:trip_wire");
        }
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (5, Y, 0),
            "minecraft:tripwire_hook[direction=1]",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (-1, Y + 1, 0),
            "minecraft:redstone_lamp",
        );
        put(
            &mut w,
            &mut r,
            &d,
            &mut t,
            (0, Y + 1, 0),
            "minecraft:redstone_lamp",
        );
        run(&mut w, &mut r, &d, &mut t, 2);
        let hook = |w: &World, x: i32, k: &str| d.prop(w.get(x, Y, 0), k);
        assert_eq!(hook(&w, 0, "attached_bit"), Some(Prop::Int(1)));
        assert_eq!(hook(&w, 5, "attached_bit"), Some(Prop::Int(1)));
        assert_eq!(hook(&w, 2, "attached_bit"), Some(Prop::Int(1)));
        assert_eq!(hook(&w, 0, "powered_bit"), Some(Prop::Int(0)));
        // Quelqu'un marche sur le fil
        r.step_on(&mut w, &d, t, &[((3, Y, 0), true)]);
        run(&mut w, &mut r, &d, &mut t, 2);
        assert_eq!(hook(&w, 0, "powered_bit"), Some(Prop::Int(1)));
        assert_eq!(hook(&w, 5, "powered_bit"), Some(Prop::Int(1)));
        assert_eq!(name(&w, &d, (0, Y + 1, 0)), "lit_redstone_lamp");
        // Il s'en va : relâché dix ticks après
        for _ in 0..14 {
            r.step_on(&mut w, &d, t, &[]);
            run(&mut w, &mut r, &d, &mut t, 1);
        }
        assert_eq!(hook(&w, 0, "powered_bit"), Some(Prop::Int(0)));
        // Fil coupé : les crochets se décrochent
        w.set(2, Y, 0, w.air);
        r.block_changed((2, Y, 0));
        run(&mut w, &mut r, &d, &mut t, 12);
        assert_eq!(hook(&w, 0, "attached_bit"), Some(Prop::Int(0)));
        assert_eq!(hook(&w, 5, "attached_bit"), Some(Prop::Int(0)));
    }

    #[test]
    fn daylight_and_target_signals_follow_the_game() {
        // Midi, plein ciel : 15 ; minuit : 0 ; inversé la nuit : 11 (comme dans le jeu)
        assert_eq!(daylight_signal(15, 6000, 0.0, 0.0, false), 15);
        assert_eq!(daylight_signal(15, 18000, 0.0, 0.0, false), 0);
        assert_eq!(daylight_signal(15, 18000, 0.0, 0.0, true), 11);
        assert_eq!(daylight_signal(15, 6000, 0.0, 0.0, true), 0);
        // Sous la pluie, un peu moins ; à l'ombre, moins encore
        assert!(daylight_signal(15, 6000, 1.0, 1.0, false) < 15);
        assert!(daylight_signal(8, 6000, 0.0, 0.0, false) <= 8);
        // Le soir, moins qu'à midi
        assert!(daylight_signal(15, 11500, 0.0, 0.0, false) < 15);
        // Cible : au centre 15, au bord 1
        assert_eq!(target_signal((0.0, 0.5, 0.5), (1.0, 0.0, 0.0)), 15);
        assert_eq!(target_signal((0.0, 0.99, 0.5), (1.0, 0.0, 0.0)), 1);
        assert_eq!(target_signal((0.5, 1.0, 0.75), (0.0, -1.0, 0.0)), 8);
    }
}

#[cfg(test)]
#[path = "redstone_machines.rs"]
mod machines;
