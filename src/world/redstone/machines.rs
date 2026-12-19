//! De vraies machines de redstone, construites bloc par bloc comme un joueur les poserait,
//! et leur comportement comparé à celui de Bedrock (pas Java : pas de quasi-connectivité,
//! pas de blocs recrachés par un piston collant).

use super::*;

/// Un petit monde plat et son moteur, avec l'horloge.
struct Bench {
    w: World,
    r: Redstone,
    d: GameData,
    t: u64,
    actions: Vec<Action>,
}

/// Le sol du monde plat est en y = -61 : on travaille en y = -60.
const Y: i32 = -60;

impl Bench {
    fn new() -> Option<Bench> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let d = GameData::load(&dir).ok()?;
        let w = World::new();
        let r = Redstone::new(w.air);
        Some(Bench {
            w,
            r,
            d,
            t: 0,
            actions: Vec::new(),
        })
    }

    fn st(&self, spec: &str) -> u32 {
        let spec = if spec.split('[').next().unwrap_or("").contains(':') {
            spec.to_string()
        } else {
            format!("minecraft:{}", spec)
        };
        self.d
            .state_from_spec(&spec)
            .unwrap_or_else(|| panic!("état inconnu : {}", spec))
    }

    /// Pose un bloc sans faire tourner la redstone (pour bâtir d'un coup).
    fn place(&mut self, p: Pos, spec: &str) {
        let s = self.st(spec);
        self.w.set(p.0, p.1, p.2, s);
        self.r.block_changed(p);
    }

    /// Pose un bloc puis fait passer un tick.
    fn put(&mut self, p: Pos, spec: &str) {
        self.place(p, spec);
        self.run(1);
    }

    fn run(&mut self, ticks: u64) {
        for _ in 0..ticks {
            let (_, actions) = self.r.tick(&mut self.w, &self.d, self.t);
            self.actions.extend(actions);
            self.t += 1;
        }
    }

    fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn name(&self, p: Pos) -> String {
        self.d
            .block_name(self.w.get(p.0, p.1, p.2))
            .unwrap_or("?")
            .trim_start_matches("minecraft:")
            .to_string()
    }

    fn sig(&self, p: Pos) -> u8 {
        signal(&self.d, self.w.get(p.0, p.1, p.2))
    }

    fn lit(&self, p: Pos) -> bool {
        let n = self.name(p);
        n == "lit_redstone_lamp" || n == "redstone_torch" || n.starts_with("powered_")
    }

    fn prop(&self, p: Pos, key: &str) -> Option<Prop> {
        self.d.prop(self.w.get(p.0, p.1, p.2), key)
    }

    /// Nombre de fois que `look` change pendant `ticks` ticks.
    fn flips(&mut self, ticks: u64, look: impl Fn(&Bench) -> bool) -> usize {
        let mut was = look(self);
        let mut n = 0;
        for _ in 0..ticks {
            self.run(1);
            let now = look(self);
            n += (now != was) as usize;
            was = now;
        }
        n
    }
}

/// Levier posé contre la face ouest d'un bloc (il dépasse vers l'ouest).
const LEVER_W_OFF: &str = "lever[lever_direction=west,open_bit=0]";
const LEVER_W_ON: &str = "lever[lever_direction=west,open_bit=1]";

// ---- horloges --------------------------------------------------------------------------

/// Boucle de deux répéteurs (délai 4) et de poudre : une impulsion y tourne sans fin, sans
/// griller ni ralentir ; la lampe sous la poudre clignote au rythme de la boucle.
#[test]
fn a_repeater_loop_clock_runs_forever() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    // (1,0) répéteur vers l'est ; (1,1) répéteur vers l'ouest ; poudre aux coins
    b.place(
        (1, Y, 0),
        "unpowered_repeater[minecraft:cardinal_direction=west,repeater_delay=3]",
    );
    b.place(
        (1, Y, 1),
        "unpowered_repeater[minecraft:cardinal_direction=east,repeater_delay=3]",
    );
    b.place((2, Y - 1, 0), "redstone_lamp");
    for p in [(0, Y, 0), (0, Y, 1), (2, Y, 0), (2, Y, 1)] {
        b.place(p, "redstone_wire");
    }
    b.run(20);
    assert!(!b.lit((2, Y - 1, 0)), "rien ne tourne avant l'impulsion");
    // Impulsion : un bloc de redstone posé un tick puis retiré
    b.put((-1, Y, 0), "redstone_block");
    b.put((-1, Y, 0), "air");
    b.run(20);
    let flips = b.flips(640, |b| b.sig((2, Y, 0)) > 0);
    // Boucle de 16 ticks : la poudre s'allume et s'éteint une fois par tour
    assert!(
        (70..=90).contains(&flips),
        "{} changements en 640 ticks",
        flips
    );
    assert!(
        b.r.pending() < 50,
        "rien ne s'accumule ({} en attente)",
        b.r.pending()
    );
}

/// Deux observateurs qui se regardent : l'horloge la plus rapide de Bedrock. Elle tourne
/// sans fin et sans emballer le moteur ; la lampe derrière l'un d'eux reste allumée ou
/// clignote, mais le serveur ne gèle pas.
#[test]
fn two_observers_facing_each_other_tick_forever() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    b.put((-1, Y, 0), "redstone_lamp");
    b.put((0, Y, 0), "observer[minecraft:facing_direction=east]");
    // Le second, posé en face, déclenche le premier
    b.put((1, Y, 0), "observer[minecraft:facing_direction=west]");
    b.run(10);
    let pulses = b.flips(400, |b| {
        b.prop((0, Y, 0), "powered_bit") == Some(Prop::Int(1))
    });
    assert!(pulses >= 100, "l'horloge tourne ({} changements)", pulses);
    assert!(b.r.pending() < 20);
    assert_eq!(b.name((-1, Y, 0)), "lit_redstone_lamp");
}

/// Horloge à comparateur (mode soustraction qui se lit lui-même par de la poudre) : elle
/// tourne sans griller, contrairement à une horloge à torche.
#[test]
fn a_comparator_clock_keeps_going() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    // Comparateur en (1) sortie vers l'est, en soustraction ; poudre en (2), (2,1), (1,1) qui
    // revient sur son côté sud ; levier en (0) : son entrée arrière
    b.place(
        (1, Y, 0),
        "unpowered_comparator[minecraft:cardinal_direction=west,output_subtract_bit=1]",
    );
    for p in [(2, Y, 0), (2, Y, 1), (1, Y, 1)] {
        b.place(p, "redstone_wire");
    }
    b.place((0, Y, 0), "redstone_block");
    b.run(4);
    // (la poudre oscille entre 15 et 2 : la sortie ne tombe jamais à zéro)
    let flips = b.flips(400, |b| b.sig((2, Y, 0)) >= 8);
    assert!(flips >= 40, "l'horloge tourne ({} changements)", flips);
}

// ---- portes logiques -------------------------------------------------------------------

/// Porte ET à torches : deux leviers, deux torches sur leurs blocs, la poudre qui les relie
/// éteint la torche de sortie. La sortie ne s'allume qu'avec les deux leviers levés.
#[test]
fn an_and_gate_made_of_torches() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    for z in 0..=2 {
        b.place((0, Y, z), "stone");
    }
    b.place((0, Y + 1, 0), "redstone_torch[torch_facing_direction=top]");
    b.place((0, Y + 1, 2), "redstone_torch[torch_facing_direction=top]");
    b.place((0, Y + 1, 1), "redstone_wire");
    // Sortie : torche contre la face est du bloc du milieu
    b.place((1, Y, 1), "redstone_torch[torch_facing_direction=west]");
    b.place((-1, Y, 0), LEVER_W_OFF);
    b.place((-1, Y, 2), LEVER_W_OFF);
    let mut table = Vec::new();
    for (a, c) in [(false, false), (true, false), (false, true), (true, true)] {
        b.put((-1, Y, 0), if a { LEVER_W_ON } else { LEVER_W_OFF });
        b.put((-1, Y, 2), if c { LEVER_W_ON } else { LEVER_W_OFF });
        b.run(10);
        table.push(b.lit((1, Y, 1)));
    }
    assert_eq!(table, vec![false, false, false, true]);
}

/// Bascule RS à deux torches : une impulsion sur un bloc éteint sa torche, l'autre s'allume
/// et tient la première éteinte ; une impulsion sur l'autre bloc fait l'inverse.
#[test]
fn an_rs_latch_remembers() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    // T1 contre B1 (0), T2 contre B2 (3) ; la poudre de T1 va dans B2 par le sud, celle de T2
    // dans B1 par le nord ; deux blocs de pierre séparent les fils.
    b.place((0, Y, 0), "stone");
    b.place((3, Y, 0), "stone");
    b.place((1, Y, 0), "redstone_torch[torch_facing_direction=west]");
    b.place(
        (2, Y, 0),
        "unlit_redstone_torch[torch_facing_direction=east]",
    );
    for p in [(1, Y, 1), (1, Y, 2), (2, Y, 2), (3, Y, 2), (3, Y, 1)] {
        b.place(p, "redstone_wire");
    }
    for p in [(2, Y, -1), (2, Y, -2), (1, Y, -2), (0, Y, -2), (0, Y, -1)] {
        b.place(p, "redstone_wire");
    }
    b.place((2, Y, 1), "stone");
    b.place((1, Y, -1), "stone");
    b.run(20);
    let state = |b: &Bench| (b.lit((1, Y, 0)), b.lit((2, Y, 0)));
    assert_eq!(state(&b), (true, false), "stable au départ");
    // Bouton sur B1 : T1 s'éteint, T2 s'allume, et ça tient après le bouton
    b.put(
        (-1, Y, 0),
        "stone_button[facing_direction=4,button_pressed_bit=1]",
    );
    b.run(10);
    b.put(
        (-1, Y, 0),
        "stone_button[facing_direction=4,button_pressed_bit=0]",
    );
    b.run(20);
    assert_eq!(state(&b), (false, true));
    // Bouton sur B2 : l'inverse
    b.put(
        (4, Y, 0),
        "stone_button[facing_direction=5,button_pressed_bit=1]",
    );
    b.run(10);
    b.put(
        (4, Y, 0),
        "stone_button[facing_direction=5,button_pressed_bit=0]",
    );
    b.run(20);
    assert_eq!(state(&b), (true, false));
}

// ---- pistons ---------------------------------------------------------------------------

/// Porte 1×2 à pistons collants : un levier sur un bloc, de la poudre sur un autre qui
/// alimente les deux pistons ; ils poussent la porte et la ramènent.
#[test]
fn a_sticky_piston_door_opens_and_closes() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    for y in [Y, Y + 1] {
        b.place((0, y, 0), "sticky_piston[facing_direction=4]");
        b.place((1, y, 0), "stone");
    }
    // Poudre sur le bloc derrière le piston du bas : elle alimente ce bloc (donc le piston
    // du bas) et, de côté, le piston du haut
    b.place((-1, Y, 0), "stone");
    b.place((-1, Y + 1, 0), "redstone_wire");
    b.place((-2, Y, 0), "stone");
    let off = "lever[lever_direction=up_east_west,open_bit=0]";
    let on = "lever[lever_direction=up_east_west,open_bit=1]";
    b.place((-2, Y + 1, 0), off);
    b.run(6);
    assert_eq!(b.name((1, Y, 0)), "stone");
    b.put((-2, Y + 1, 0), on);
    b.run(6);
    for y in [Y, Y + 1] {
        assert_eq!(
            b.name((1, y, 0)),
            "sticky_piston_arm_collision",
            "y = {}",
            y
        );
        assert_eq!(b.name((2, y, 0)), "stone", "y = {}", y);
    }
    b.put((-2, Y + 1, 0), off);
    b.run(6);
    for y in [Y, Y + 1] {
        assert_eq!(b.name((1, y, 0)), "stone", "y = {}", y);
        assert_eq!(b.name((2, y, 0)), "air", "y = {}", y);
    }
}

/// Un piston pousse un bloc de redstone : le courant suit le bloc (la lampe à l'ancienne
/// place s'éteint, celle de la nouvelle s'allume).
#[test]
fn a_pushed_redstone_block_carries_its_power() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    b.place((0, Y, 0), "piston[facing_direction=4]");
    b.place((1, Y, 0), "redstone_block");
    b.place((1, Y, 1), "redstone_lamp");
    b.place((2, Y, 1), "redstone_lamp");
    b.run(6);
    assert!(b.lit((1, Y, 1)) && !b.lit((2, Y, 1)));
    b.put((0, Y, -1), "redstone_block");
    b.run(10);
    assert_eq!(b.name((2, Y, 0)), "redstone_block");
    assert!(!b.lit((1, Y, 1)), "la lampe derrière s'éteint");
    assert!(b.lit((2, Y, 1)), "la lampe devant s'allume");
}

/// Un piston rentre : ce qui reposait sur sa tête (poudre) n'est pas un bloc poussé, et un
/// piston qui pousse un autre piston rentré le déplace.
#[test]
fn a_piston_pushes_a_retracted_piston_but_not_an_extended_one() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    b.place((0, Y, 0), "piston[facing_direction=4]");
    b.place((1, Y, 0), "piston[facing_direction=4]");
    b.run(2);
    b.put((-1, Y, 0), "redstone_block");
    b.run(4);
    // Le premier sort et pousse le second (rentré), qui se retrouve en x = 2 sans courant
    assert_eq!(b.name((1, Y, 0)), "piston_arm_collision");
    assert_eq!(b.name((2, Y, 0)), "piston");
    // Le second alimenté sort à son tour ; le premier ne peut plus le pousser
    b.put((2, Y, 1), "redstone_block");
    b.run(4);
    assert_eq!(b.name((3, Y, 0)), "piston_arm_collision");
    b.put((-1, Y, 0), "air");
    b.put((-1, Y, 0), "redstone_block");
    b.run(4);
    assert_eq!(b.name((2, Y, 0)), "piston", "un piston sorti ne bouge pas");
}

/// Un piston poussé par un autre se trouve alimenté à sa nouvelle place : il sort.
#[test]
fn a_moved_piston_checks_its_power() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    b.place((0, Y, 0), "piston[facing_direction=4]");
    // Piston vers le haut, poussé vers l'est sur un bloc de redstone
    b.place((1, Y, 0), "piston[facing_direction=1]");
    b.place((2, Y - 1, 0), "redstone_block");
    b.run(4);
    b.put((-1, Y, 0), "redstone_block");
    b.run(6);
    assert_eq!(b.name((2, Y, 0)), "piston");
    assert_eq!(
        b.name((2, Y + 1, 0)),
        "piston_arm_collision",
        "alimenté par dessous, il sort"
    );
}

// ---- observateurs ----------------------------------------------------------------------

/// Ferme automatique : un observateur voit un bloc apparaître (la canne qui pousse) et fait
/// sortir un piston une seule fois, qui rentre ensuite.
#[test]
fn an_observer_fires_a_piston_once_per_change() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    // Piston en (0) qui pousse vers le nord ; observateur à l'est qui regarde l'est et
    // émet vers l'ouest, dans le piston
    b.place((0, Y, 0), "piston[facing_direction=3]");
    b.place((1, Y, 0), "observer[minecraft:facing_direction=east]");
    b.place((0, Y, -1), "pumpkin");
    b.run(10);
    b.take_actions();
    b.put((2, Y, 0), "stone");
    b.run(10);
    let moves: Vec<bool> = b
        .take_actions()
        .iter()
        .filter_map(|a| match a {
            Action::Piston { extended, .. } => Some(*extended),
            _ => None,
        })
        .collect();
    assert_eq!(moves, vec![true, false], "une sortie, puis il rentre");
    assert_eq!(
        b.name((0, Y, -1)),
        "air",
        "la citrouille est cassée par le piston"
    );
    b.run(40);
    assert!(b.take_actions().is_empty());
}

// ---- rails -----------------------------------------------------------------------------

/// Une torche sous un rail de propulsion alimente aussi les rails voisins, jusqu'à 8 de plus
/// (comme dans le jeu), pas au-delà.
#[test]
fn powered_rails_pass_power_eight_rails_along() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    for x in 0..=12 {
        b.place((x, Y, 0), "golden_rail[rail_direction=1,rail_data_bit=0]");
    }
    b.run(2);
    b.put((-1, Y, 0), "redstone_torch[torch_facing_direction=top]");
    b.run(4);
    let on: Vec<bool> = (0..=12)
        .map(|x| b.prop((x, Y, 0), "rail_data_bit") == Some(Prop::Int(1)))
        .collect();
    assert_eq!(
        on,
        vec![true, true, true, true, true, true, true, true, true, false, false, false, false],
        "le rail touché et les 8 suivants"
    );
    // La torche retirée : tout s'éteint
    b.put((-1, Y, 0), "air");
    b.run(4);
    assert!((0..=12).all(|x| b.prop((x, Y, 0), "rail_data_bit") == Some(Prop::Int(0))));
}

// ---- solidité ----------------------------------------------------------------------------

/// Une grande grille de poudre (64 × 64) allumée et éteinte d'un levier : rien ne gèle, tout
/// s'allume puis tout s'éteint.
#[test]
fn a_huge_dust_grid_does_not_freeze() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    for x in 0..64 {
        for z in 0..64 {
            b.place((x, Y, z), "redstone_wire");
        }
    }
    b.run(2);
    let start = std::time::Instant::now();
    b.put((-1, Y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.sig((0, Y, 0)), 15);
    assert_eq!(b.sig((14, Y, 0)), 1);
    b.put((-1, Y, 0), "air");
    b.run(2);
    assert!((0..64).all(|x| b.sig((x, Y, 0)) == 0));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

/// Cent horloges d'observateurs en même temps : chaque tick reste court.
#[test]
fn a_hundred_observer_clocks_stay_cheap() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    for i in 0..100 {
        let z = i * 3;
        b.place((0, Y, z), "observer[minecraft:facing_direction=east]");
        b.place((1, Y, z), "observer[minecraft:facing_direction=west]");
        b.place((-1, Y, z), "redstone_wire");
    }
    b.run(10);
    let start = std::time::Instant::now();
    b.run(200);
    let per_tick = start.elapsed() / 200;
    assert!(
        per_tick < std::time::Duration::from_millis(10),
        "{:?} par tick",
        per_tick
    );
    assert!(b.r.pending() < 1000);
}

/// Machine à cheval sur deux chunks : le piston en x = 15 pousse dans le chunk voisin.
#[test]
fn machines_work_across_chunk_borders() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    b.place((14, Y, 0), "piston[facing_direction=4]");
    b.place((15, Y, 0), "stone");
    b.place((13, Y, 0), "redstone_wire");
    for x in 16..=20 {
        b.place((x, Y, 1), "redstone_wire");
    }
    b.run(2);
    b.put((12, Y, 0), "redstone_block");
    b.run(4);
    assert_eq!(b.name((16, Y, 0)), "stone");
    b.put((15, Y, 1), "redstone_block");
    assert_eq!(b.sig((16, Y, 1)), 15);
    assert_eq!(b.sig((20, Y, 1)), 11);
}

/// Une tour de pistons qui se poussent en chaîne jusqu'en haut du monde : elle s'arrête à la
/// limite sans erreur.
#[test]
fn pistons_stop_at_the_top_of_the_world() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let top = super::super::MAX_Y;
    b.place((0, top - 2, 0), "piston[facing_direction=1]");
    b.place((0, top - 1, 0), "stone");
    b.place((0, top, 0), "stone");
    b.run(2);
    b.put((1, top - 2, 0), "redstone_block");
    b.run(4);
    assert_eq!(
        b.name((0, top - 1, 0)),
        "stone",
        "rien à pousser au-dessus du monde"
    );
    b.put((0, top, 0), "air");
    b.run(4);
    // (la tour revoit son courant au prochain changement)
    b.put((1, top - 2, 0), "air");
    b.put((1, top - 2, 0), "redstone_block");
    b.run(4);
    assert_eq!(b.name((0, top - 1, 0)), "piston_arm_collision");
    assert_eq!(b.name((0, top, 0)), "stone");
}

// ---- slime, miel et machines volantes ----------------------------------------------------

/// Un bloc de slime poussé entraîne les blocs qui le touchent ; le miel aussi, mais le miel et
/// le slime ne collent pas l'un à l'autre.
#[test]
fn slime_drags_its_neighbours_but_not_honey() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y + 5;
    b.place((0, y, 0), "piston[facing_direction=4]");
    b.place((1, y, 0), "slime");
    b.place((1, y + 1, 0), "stone");
    b.place((1, y, 1), "oak_planks");
    b.place((1, y - 1, 0), "honey_block");
    b.run(2);
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((2, y, 0)), "slime");
    assert_eq!(b.name((2, y + 1, 0)), "stone", "collé au-dessus");
    assert_eq!(b.name((2, y, 1)), "oak_planks", "collé de côté");
    assert_eq!(b.name((1, y - 1, 0)), "honey_block", "le miel reste");
    assert_eq!(b.name((1, y + 1, 0)), "air");
}

/// Un piston collant tire un bloc de slime et tout ce qui y est collé.
#[test]
fn a_sticky_piston_pulls_a_slime_structure() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y + 5;
    b.place((0, y, 0), "sticky_piston[facing_direction=4]");
    b.place((1, y, 0), "slime");
    b.place((1, y + 1, 0), "stone");
    b.place((2, y, 0), "stone");
    b.run(2);
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((2, y, 0)), "slime");
    assert_eq!(b.name((3, y, 0)), "stone");
    b.put((-1, y, 0), "air");
    b.run(2);
    assert_eq!(b.name((1, y, 0)), "slime");
    assert_eq!(b.name((1, y + 1, 0)), "stone");
    assert_eq!(b.name((2, y, 0)), "stone", "collé devant, il revient aussi");
    assert_eq!(b.name((3, y, 0)), "air");
}

/// Treize blocs collés : trop lourd, le piston ne bouge pas. Et un bloc immobile collé au
/// slime (obsidienne) n'empêche rien : il ne colle pas.
#[test]
fn slime_structures_respect_the_push_limit() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y + 5;
    b.place((0, y, 0), "piston[facing_direction=4]");
    for z in 0..13 {
        b.place((1, y, z), "slime");
    }
    b.place((1, y + 1, 0), "obsidian");
    b.run(2);
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((1, y, 0)), "slime", "13 blocs : bloqué");
    b.put((1, y, 12), "air");
    b.put((-1, y, 0), "air");
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((1, y, 0)), "piston_arm_collision");
    assert!((0..12).all(|z| b.name((2, y, z)) == "slime"));
    assert_eq!(b.name((1, y + 1, 0)), "obsidian");
}

/// Ce qui se casse sous un piston (citrouille, fleur, torche) est détruit et rendu en objet ;
/// la céramique émaillée se pousse mais ne se tire pas ; les feuilles se cassent.
#[test]
fn pistons_crush_what_bedrock_crushes() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y;
    b.place((0, y, 0), "sticky_piston[facing_direction=4]");
    b.place((1, y, 0), "pumpkin");
    b.run(2);
    b.take_actions();
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((1, y, 0)), "sticky_piston_arm_collision");
    assert!(b
        .take_actions()
        .iter()
        .any(|a| matches!(a, Action::Crushed(p, _) if *p == (1, y, 0))));
    b.put((-1, y, 0), "air");
    b.run(2);
    // Céramique émaillée : poussée, jamais tirée
    b.put((1, y, 0), "white_glazed_terracotta");
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((2, y, 0)), "white_glazed_terracotta");
    b.put((-1, y, 0), "air");
    b.run(2);
    assert_eq!(b.name((2, y, 0)), "white_glazed_terracotta", "pas tirée");
    assert_eq!(b.name((1, y, 0)), "air");
    // Une trappe et une dalle se poussent
    b.put((1, y, 0), "trapdoor");
    b.put((2, y, 0), "air");
    b.put((-1, y, 0), "redstone_block");
    b.run(2);
    assert_eq!(b.name((2, y, 0)), "trapdoor");
}

/// Une machine volante (deux pistons, deux observateurs, du slime) : elle avance toute seule,
/// bloc après bloc, et s'arrête contre de l'obsidienne.
#[test]
fn a_flying_machine_flies_until_it_hits_obsidian() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y + 10;
    build_flying_machine(&mut b, y);
    b.place((30, y, 0), "obsidian");
    b.place((30, y - 1, 0), "obsidian");
    b.run(400);
    let found: Vec<i32> = (-5..40)
        .filter(|x| b.name((*x, y - 1, 0)) == "slime")
        .collect();
    assert!(
        found.first().map(|x| *x >= 20).unwrap_or(false),
        "elle a avancé jusqu'à l'obsidienne : slime en {:?}",
        found
    );
    // Arrêtée : plus rien ne bouge
    let row = |b: &Bench| -> Vec<String> {
        (0..40)
            .flat_map(|x| [b.name((x, y, 0)), b.name((x, y - 1, 0))])
            .collect()
    };
    let before = row(&b);
    b.run(100);
    let after = row(&b);
    assert_eq!(before, after);
    assert!(b.r.pending() < 20);
}

/// Une machine volante posée, vers l'est. Arrière : piston A qui pousse l'avant, son slime
/// au-dessus (et un second slime qui porte l'observateur de A). Avant : slime devant A,
/// piston collant B au-dessus qui regarde l'arrière, et l'observateur de B derrière lui.
/// Chaque moitié qui bouge fait se déclencher l'observateur de l'autre moitié.
fn build_flying_machine(b: &mut Bench, y: i32) {
    // arrière
    b.place((1, y, 0), "slime");
    b.place((0, y, 0), "slime");
    b.place((1, y - 1, 0), "piston[facing_direction=4]");
    b.place((0, y - 1, 0), "observer[minecraft:facing_direction=west]");
    // avant
    b.place((2, y - 1, 0), "slime");
    b.place((3, y - 1, 0), "slime");
    b.place((2, y, 0), "sticky_piston[facing_direction=5]");
    b.place((3, y, 0), "observer[minecraft:facing_direction=east]");
    b.run(6);
    // Le départ : un bloc posé puis retiré devant l'observateur de l'arrière
    b.put((-1, y - 1, 0), "stone");
    b.put((-1, y - 1, 0), "air");
}

/// Comme dans le jeu, un comparateur lit un coffre à travers un bloc plein (tri d'objets).
#[test]
fn a_comparator_reads_a_chest_through_a_block() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    use crate::tile::Tile;
    b.place((0, Y, 0), "chest");
    let mut chest = crate::tile::ContainerTile::new(crate::block::TileType::Chest);
    for slot in 0..27 {
        chest
            .inventory_mut()
            .unwrap()
            .set_item(slot, crate::item::ItemStack::new(1, 64, 0));
    }
    b.w.tiles.insert((0, Y, 0), Box::new(chest));
    b.place((1, Y, 0), "stone");
    b.place(
        (2, Y, 0),
        "unpowered_comparator[minecraft:cardinal_direction=west]",
    );
    b.place((3, Y, 0), "redstone_wire");
    b.run(8);
    assert_eq!(b.sig((3, Y, 0)), 15, "coffre plein derrière la pierre");
}

/// Une machine volante qui sort de la distance de simulation des joueurs s'y arrête : le
/// serveur ne la suit pas sans fin en générant le monde devant elle.
#[test]
fn a_flying_machine_stops_far_from_players() {
    let Some(mut b) = Bench::new() else {
        return;
    };
    let y = Y + 10;
    // Un joueur dans le chunk 0, distance de simulation 2 chunks : x < 48
    b.r.simulated = Some((vec![(0, 0)], 2));
    build_flying_machine(&mut b, y);
    b.run(1500);
    let front = (-5..80).filter(|x| b.name((*x, y - 1, 0)) == "slime").max();
    assert_eq!(
        front,
        Some(47),
        "arrêtée au bord de la distance de simulation"
    );
    // Le joueur s'approche : elle repart (au prochain déclenchement : on la relance)
    b.r.simulated = Some((vec![(3, 0)], 2));
    let back = (-5..80)
        .filter(|x| b.name((*x, y - 1, 0)) == "observer")
        .max()
        .unwrap();
    b.put((back - 1, y - 1, 0), "stone");
    b.put((back - 1, y - 1, 0), "air");
    b.run(200);
    let front = (-5..120)
        .filter(|x| b.name((*x, y - 1, 0)) == "slime")
        .max();
    assert!(front.unwrap_or(0) > 60, "repartie : {:?}", front);
}
