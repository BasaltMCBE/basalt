//! Lecture des états des blocs : sorte de composant, conduction, règles de poussée,
//! signaux, orientations et niveaux (lumière du jour, cible, conteneurs).

use super::*;

// ---- lecture des états -------------------------------------------------------------------

pub(super) fn classify(data: &GameData, state: u32, air: u32) -> Info {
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
pub(super) fn conducts(data: &GameData, state: u32, n: &str) -> bool {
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
pub(super) fn push_rule(data: &GameData, state: u32) -> PushRule {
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
pub(super) fn breaks_when_moved(n: &str) -> bool {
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

pub(super) fn name_is(data: &GameData, s: u32, name: &str) -> bool {
    data.block_name(s) == Some(name)
}

pub(super) fn signal(data: &GameData, s: u32) -> u8 {
    match data.prop(s, "redstone_signal") {
        Some(Prop::Int(v)) => v.clamp(0, 15) as u8,
        _ => 0,
    }
}

pub(super) fn lit_torch(data: &GameData, s: u32) -> bool {
    name_is(data, s, "minecraft:redstone_torch")
}

pub(super) fn powered_name(data: &GameData, s: u32) -> bool {
    data.block_name(s)
        .map(|n| n.starts_with("minecraft:powered_"))
        .unwrap_or(false)
}

/// Même bloc sous un autre nom (répéteur allumé, torche éteinte…), propriétés gardées.
pub(super) fn swap_block(data: &GameData, s: u32, name: &str) -> Option<u32> {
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
pub(super) fn rail_exits(data: &GameData, s: u32) -> Option<[(i32, i32, i32); 2]> {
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
pub(super) fn rail_links(data: &GameData, w: &World, p: Pos, kind: &str) -> Vec<Pos> {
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
pub(super) fn torch_support(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "torch_facing_direction") {
        Some(Prop::Str(w)) if w == "top" || w == "unknown" => Some(DOWN),
        Some(Prop::Str(w)) => face_of_word(&w),
        _ => Some(DOWN),
    }
}

/// Côté vers lequel regarde un crochet (`direction` : 0 sud, 1 ouest, 2 nord, 3 est) : celui
/// où part son fil. Son support est à l'opposé.
pub(super) fn hook_facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "direction") {
        Some(Prop::Int(0)) => Some(SOUTH),
        Some(Prop::Int(1)) => Some(WEST),
        Some(Prop::Int(2)) => Some(NORTH),
        Some(Prop::Int(3)) => Some(EAST),
        _ => None,
    }
}

/// Côté où se trouve le bloc qui porte le levier.
pub(super) fn lever_support(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "lever_direction") {
        Some(Prop::Str(w)) if w.starts_with("up_") => Some(DOWN),
        Some(Prop::Str(w)) if w.starts_with("down_") => Some(UP),
        Some(Prop::Str(w)) => face_of_word(&w).map(opposite),
        _ => None,
    }
}

/// `facing_direction` (bouton, piston, distributeur, entonnoir).
pub(super) fn facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "facing_direction") {
        Some(Prop::Int(v)) if (0..6).contains(&v) => Some(v as usize),
        _ => None,
    }
}

/// Côté où pousse un piston (ou vers lequel regarde sa tête). Bedrock note à l'horizontale le
/// côté opposé dans `facing_direction` (le sens du regard de qui l'a posé), pas en hauteur :
/// relevé dans PowerNukkitX (`BlockPistonBase::getBlockFace`) et Nukkit.
pub(super) fn piston_facing(data: &GameData, s: u32) -> Option<usize> {
    facing(data, s).map(|f| if f > UP { opposite(f) } else { f })
}

/// `facing_direction` d'un piston ou de sa tête qui pousse vers `face`.
pub(super) fn piston_value(face: usize) -> i32 {
    (if face > UP { opposite(face) } else { face }) as i32
}

/// Face que regarde un observateur (celle qui détecte) ; il émet par l'autre.
pub(super) fn observer_facing(data: &GameData, s: u32) -> Option<usize> {
    match data.prop(s, "minecraft:facing_direction") {
        Some(Prop::Str(w)) => face_of_word(&w),
        Some(Prop::Int(v)) if (0..6).contains(&v) => Some(v as usize),
        _ => facing(data, s),
    }
}

/// Côté par lequel sort le signal d'un répéteur ou d'un comparateur. Le jeu note dans
/// `minecraft:cardinal_direction` le côté de l'entrée, tourné vers le joueur qui l'a posé
/// (comme `facing` dans Java) : la sortie est à l'opposé.
pub(super) fn diode_output(data: &GameData, s: u32) -> Option<usize> {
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
