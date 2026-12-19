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
    put(
        &mut w,
        &mut r,
        &d,
        &mut t,
        (0, Y, 0),
        "minecraft:unpowered_comparator[minecraft:cardinal_direction=west,output_subtract_bit=0]",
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
    put(
        &mut w,
        &mut r,
        &d,
        &mut t,
        (0, Y, 0),
        "minecraft:unpowered_comparator[minecraft:cardinal_direction=west,output_subtract_bit=1]",
    );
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
