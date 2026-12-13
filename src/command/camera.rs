//! `/camera` : lecture des arguments, comme le jeu (Bedrock 1.26.70), en une instruction de
//! caméra à envoyer aux joueurs visés. Les plugins passent par la même lecture
//! (`joueur:camera("set minecraft:free pos ~ ~10 ~")`).

use crate::bedrock::{CameraInstruction, CameraSet, CameraSpline};

/// Préréglages du jeu proposés par `/camera … set`, dans l'ordre du serveur officiel.
macro_rules! camera_presets {
    () => {
        "minecraft:first_person|minecraft:fixed_boom|minecraft:follow_orbit|minecraft:free|minecraft:third_person|minecraft:third_person_front"
    };
}

/// Fonctions d'adoucissement (liste `Easing` du jeu).
macro_rules! camera_easings {
    () => {
        "linear|spring|in_quad|out_quad|in_out_quad|in_cubic|out_cubic|in_out_cubic|in_quart|out_quart|in_out_quart|in_quint|out_quint|in_out_quint|in_sine|out_sine|in_out_sine|in_expo|out_expo|in_out_expo|in_circ|out_circ|in_out_circ|in_bounce|out_bounce|in_out_bounce|in_back|out_back|in_out_back|in_elastic|out_elastic|in_out_elastic"
    };
}

/// Début commun des formes `set`.
macro_rules! cam_set {
    ($($rest:expr),*) => {
        concat!("/camera <players:player> <set:set> <preset:", camera_presets!(), ">" $(, $rest)*)
    };
}
macro_rules! cam_ease {
    () => {
        concat!(
            " <ease:ease> <easeTime:float> <easeType:",
            camera_easings!(),
            ">"
        )
    };
}
macro_rules! cam_pos {
    () => {
        " <pos:\"pos\"> <position:vec3>"
    };
}
macro_rules! cam_rot {
    () => {
        " <rot:rot> <xRot:value> <yRot:value>"
    };
}
macro_rules! cam_facing_entity {
    () => {
        " <facing:facing> <lookAtEntity:player>"
    };
}
macro_rules! cam_facing_pos {
    () => {
        " <facing:facing> <lookAtPosition:vec3>"
    };
}
macro_rules! cam_view {
    () => {
        " <view_offset:view_offset> <xViewOffset:float> <yViewOffset:float>"
    };
}
macro_rules! cam_entity {
    () => {
        " <entity_offset:entity_offset> <xEntityOffset:float> <yEntityOffset:float> <zEntityOffset:float>"
    };
}

/// Les 41 formes de `/camera`, dans l'ordre du serveur officiel 1.26.70.
pub const USAGE: &str = concat!(
    cam_set!(cam_ease!(), cam_pos!(), cam_rot!()), " | ",
    cam_set!(cam_ease!(), cam_pos!(), cam_facing_entity!()), " | ",
    cam_set!(cam_ease!(), cam_pos!(), cam_facing_pos!()), " | ",
    cam_set!(cam_ease!(), cam_pos!()), " | ",
    cam_set!(cam_ease!(), cam_rot!()), " | ",
    cam_set!(cam_ease!(), cam_facing_entity!()), " | ",
    cam_set!(cam_ease!(), cam_facing_pos!()), " | ",
    cam_set!(cam_ease!(), " [default:default]"), " | ",
    cam_set!(cam_pos!(), cam_rot!()), " | ",
    cam_set!(cam_pos!(), cam_facing_entity!()), " | ",
    cam_set!(cam_pos!(), cam_facing_pos!()), " | ",
    "/camera <players:player> <attach_to_entity:attach_to_entity> <entity:player> | ",
    "/camera <players:player> <detach_from_entity:detach_from_entity> | ",
    "/camera <players:player> <play_spline:play_spline> <name:string> | ",
    "/camera <players:player> <targetEntity:target_entity> <entity:player> | ",
    "/camera <players:player> <targetEntity:target_entity> <entity:player> <targetCenterOffset:target_center_offset> <xTargetCenterOffset:float> <yTargetCenterOffset:float> <zTargetCenterOffset:float> | ",
    "/camera <players:player> <removeTarget:remove_target> | ",
    cam_set!(cam_view!()), " | ",
    cam_set!(cam_entity!()), " | ",
    cam_set!(cam_rot!(), cam_view!()), " | ",
    cam_set!(cam_rot!(), cam_entity!()), " | ",
    cam_set!(cam_view!(), cam_entity!()), " | ",
    cam_set!(cam_rot!(), cam_view!(), cam_entity!()), " | ",
    cam_set!(cam_ease!(), cam_view!()), " | ",
    cam_set!(cam_ease!(), cam_entity!()), " | ",
    cam_set!(cam_ease!(), cam_rot!(), cam_view!()), " | ",
    cam_set!(cam_ease!(), cam_rot!(), cam_entity!()), " | ",
    cam_set!(cam_ease!(), cam_view!(), cam_entity!()), " | ",
    cam_set!(cam_ease!(), cam_rot!(), cam_view!(), cam_entity!()), " | ",
    cam_set!(cam_pos!()), " | ",
    cam_set!(cam_rot!()), " | ",
    cam_set!(cam_facing_entity!()), " | ",
    cam_set!(cam_facing_pos!()), " | ",
    cam_set!(" [default:default]"), " | ",
    "/camera <players:player> <clear:clear> | ",
    "/camera <players:player> <fade:fade> <time:time> <fadeInSeconds:float> <holdSeconds:float> <fadeOutSeconds:float> <color:color> <red:int> <green:int> <blue:int> | ",
    "/camera <players:player> <fade:fade> <time:time> <fadeInSeconds:float> <holdSeconds:float> <fadeOutSeconds:float> | ",
    "/camera <players:player> <fade:fade> <color:color> <red:int> <green:int> <blue:int> | ",
    "/camera <players:player> <fade:fade> | ",
    "/camera <players:player> <fov_set:fov_set> <fov_value:float> [fovEaseTime:float] [fovEaseType:", camera_easings!(), "] | ",
    "/camera <players:player> <fov_clear:fov_clear> [fovEaseTime:float] [fovEaseType:", camera_easings!(), "]",
);

/// Les préréglages du jeu, dans l'ordre de `USAGE` (et de la liste envoyée aux joueurs).
pub const VANILLA_PRESETS: &str = camera_presets!();

/// Mode d'emploi court, pour les erreurs (les 41 formes ne tiennent pas dans le tchat).
pub const SHORT_USAGE: &str = "/camera <joueurs> set <préréglage> [ease <durée> <type>] [pos <x y z>] [rot <x> <y> | facing <entité|x y z>] [view_offset <x y>] [entity_offset <x y z>] [default] | clear | fade [time <entrée> <maintien> <sortie>] [color <r> <v> <b>] | fov_set <champ> [durée] [type] | fov_clear [durée] [type] | attach_to_entity <entité> | detach_from_entity | target_entity <entité> [target_center_offset <x y z>] | remove_target | play_spline <nom>";

/// Ce que la lecture doit savoir du monde.
pub struct Context<'a> {
    /// Position (pieds) et regard (tangage, lacet) de qui lance la commande : base des `~`
    pub origin: (f32, f32, f32),
    pub look: (f32, f32),
    /// Numéro d'un préréglage annoncé, d'après son nom
    pub preset: &'a dyn Fn(&str) -> Option<u32>,
    /// Une entité désignée (pseudo, sélecteur, `#numéro`) : (identifiant, position visée)
    pub entity: &'a dyn Fn(&str) -> Option<(i64, (f32, f32, f32))>,
    /// Un chemin enregistré par un plugin
    pub spline: &'a dyn Fn(&str) -> Option<CameraSpline>,
}

fn num(word: Option<&String>, what: &str) -> Result<f32, String> {
    word.and_then(|w| w.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("§c{} attendu", what))
}

fn rel(word: Option<&String>, here: f32, what: &str) -> Result<f32, String> {
    word.and_then(|w| super::coordinate(w, here))
        .ok_or_else(|| format!("§c{} attendu", what))
}

fn vec3(
    args: &[String],
    at: usize,
    here: (f32, f32, f32),
    what: &str,
) -> Result<(f32, f32, f32), String> {
    Ok((
        rel(args.get(at), here.0, what)?,
        rel(args.get(at + 1), here.1, what)?,
        rel(args.get(at + 2), here.2, what)?,
    ))
}

fn easing(word: &str) -> Result<u8, String> {
    crate::bedrock::easing(word)
        .ok_or_else(|| format!("§cAdoucissement inconnu : {}", crate::log::clean(word, 32)))
}

/// Lit les arguments qui suivent les joueurs visés (`set minecraft:free ease 2 linear …`).
pub fn parse(args: &[String], cx: &Context) -> Result<CameraInstruction, String> {
    let mut out = CameraInstruction::default();
    let word = |i: usize| {
        args.get(i)
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default()
    };
    let mut i = 1;
    match word(0).as_str() {
        "set" => {
            let name = args.get(1).ok_or("§cPréréglage attendu")?;
            let full = if name.contains(':') {
                name.to_ascii_lowercase()
            } else {
                format!("minecraft:{}", name.to_ascii_lowercase())
            };
            let preset = (cx.preset)(&full)
                .ok_or_else(|| format!("§cPréréglage inconnu : {}", crate::log::clean(name, 64)))?;
            let mut set = CameraSet {
                preset,
                ..Default::default()
            };
            i = 2;
            while i < args.len() {
                match word(i).as_str() {
                    "ease" if set.ease.is_none() => {
                        let time = num(args.get(i + 1), "Durée")?.clamp(0.0, 3600.0);
                        let kind = easing(args.get(i + 2).map(|s| s.as_str()).unwrap_or(""))?;
                        set.ease = Some((kind, time));
                        i += 3;
                    }
                    "pos" if set.pos.is_none() => {
                        set.pos = Some(vec3(args, i + 1, cx.origin, "Position")?);
                        i += 4;
                    }
                    "rot" if set.rot.is_none() && set.facing.is_none() => {
                        let pitch = rel(args.get(i + 1), cx.look.0, "Angle")?;
                        let yaw = rel(args.get(i + 2), cx.look.1, "Angle")?;
                        set.rot = Some((pitch.clamp(-90.0, 90.0), yaw));
                        i += 3;
                    }
                    "facing" if set.facing.is_none() && set.rot.is_none() => {
                        let target = args.get(i + 1).ok_or("§cEntité ou position attendue")?;
                        if let Ok(p) = vec3(args, i + 1, cx.origin, "Position") {
                            set.facing = Some(p);
                            i += 4;
                        } else {
                            let (_, p) = (cx.entity)(target)
                                .ok_or("§cAucune cible ne correspond au sélecteur")?;
                            set.facing = Some(p);
                            i += 2;
                        }
                    }
                    "view_offset" if set.view_offset.is_none() => {
                        set.view_offset = Some((
                            num(args.get(i + 1), "Décalage")?,
                            num(args.get(i + 2), "Décalage")?,
                        ));
                        i += 3;
                    }
                    "entity_offset" if set.entity_offset.is_none() => {
                        set.entity_offset = Some((
                            num(args.get(i + 1), "Décalage")?,
                            num(args.get(i + 2), "Décalage")?,
                            num(args.get(i + 3), "Décalage")?,
                        ));
                        i += 4;
                    }
                    "default" if !set.default => {
                        set.default = true;
                        i += 1;
                    }
                    _ => break,
                }
            }
            out.set = Some(set);
        }
        "clear" => out.clear = true,
        "fade" => {
            let (mut time, mut color) = (None, None);
            while i < args.len() {
                match word(i).as_str() {
                    "time" if time.is_none() => {
                        let t = |k: usize| -> Result<f32, String> {
                            Ok(num(args.get(i + k), "Durée")?.clamp(0.0, 10.0))
                        };
                        time = Some((t(1)?, t(2)?, t(3)?));
                        i += 4;
                    }
                    "color" if color.is_none() => {
                        let c = |k: usize| -> Result<f32, String> {
                            let v = args
                                .get(i + k)
                                .and_then(|w| w.parse::<i32>().ok())
                                .ok_or("§cCouleur attendue (0 à 255)")?;
                            Ok(v.clamp(0, 255) as f32 / 255.0)
                        };
                        color = Some((c(1)?, c(2)?, c(3)?));
                        i += 4;
                    }
                    _ => break,
                }
            }
            out.fade = Some((time, color));
        }
        "fov_set" | "fov_clear" => {
            let clear = word(0) == "fov_clear";
            let fov = if clear {
                0.0
            } else {
                i = 2;
                num(args.get(1), "Champ de vision")?.clamp(30.0, 110.0)
            };
            let time = match args.get(i) {
                Some(_) => num(args.get(i), "Durée")?.clamp(0.0, 3600.0),
                None => 0.0,
            };
            let ease = match args.get(i + 1) {
                Some(w) => crate::bedrock::EASINGS[easing(w)? as usize],
                None => "linear",
            };
            i += 2;
            out.fov = Some((fov, time, ease.to_string(), clear));
        }
        "attach_to_entity" => {
            let target = args.get(1).ok_or("§cEntité attendue")?;
            let (id, _) = (cx.entity)(target).ok_or("§cAucune cible ne correspond au sélecteur")?;
            out.attach = Some(id);
            i = 2;
        }
        "detach_from_entity" => out.detach = true,
        "target_entity" => {
            let target = args.get(1).ok_or("§cEntité attendue")?;
            let (id, _) = (cx.entity)(target).ok_or("§cAucune cible ne correspond au sélecteur")?;
            let offset = if word(2) == "target_center_offset" {
                Some((
                    num(args.get(3), "Décalage")?,
                    num(args.get(4), "Décalage")?,
                    num(args.get(5), "Décalage")?,
                ))
            } else {
                None
            };
            i = if offset.is_some() { 6 } else { 2 };
            out.target = Some((offset, id));
        }
        "remove_target" => out.remove_target = true,
        "play_spline" => {
            let name = args.get(1).ok_or("§cNom du chemin attendu")?;
            out.spline =
                Some((cx.spline)(name).ok_or_else(|| {
                    format!("§cChemin inconnu : {}", crate::log::clean(name, 64))
                })?);
            i = 2;
        }
        _ => return Err(format!("§cErreur de syntaxe. Usage : {}", SHORT_USAGE)),
    }
    if let Some(extra) = args.get(i) {
        return Err(format!(
            "§cErreur de syntaxe : « {} » inattendu",
            crate::log::clean(extra, 32)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        crate::command::tokens(line)
    }

    fn run(line: &str) -> Result<CameraInstruction, String> {
        let presets: Vec<&str> = VANILLA_PRESETS.split('|').collect();
        let preset = |n: &str| presets.iter().position(|p| *p == n).map(|i| i as u32);
        let entity = |w: &str| (w == "Alex").then_some((7, (1.0, 2.0, 3.0)));
        let spline = |n: &str| {
            (n == "tour").then(|| CameraSpline {
                name: n.into(),
                time: 5.0,
                ..Default::default()
            })
        };
        parse(
            &words(line),
            &Context {
                origin: (10.0, 64.0, -5.0),
                look: (0.0, 90.0),
                preset: &preset,
                entity: &entity,
                spline: &spline,
            },
        )
    }

    #[test]
    fn set_forms() {
        let i = run("set minecraft:free ease 2 in_out_sine pos ~ ~10 ~ rot 30 ~-90").unwrap();
        let s = i.set.unwrap();
        assert_eq!(s.preset, 3);
        assert_eq!(s.ease, Some((16, 2.0)));
        assert_eq!(s.pos, Some((10.0, 74.0, -5.0)));
        assert_eq!(s.rot, Some((30.0, 0.0)));
        let s = run("set free facing Alex").unwrap().set.unwrap();
        assert_eq!(s.facing, Some((1.0, 2.0, 3.0)));
        let s = run("set minecraft:free facing 0 70 0")
            .unwrap()
            .set
            .unwrap();
        assert_eq!(s.facing, Some((0.0, 70.0, 0.0)));
        let s = run("set minecraft:third_person view_offset 1 2 entity_offset 0 1 0 default")
            .unwrap()
            .set
            .unwrap();
        assert_eq!(s.preset, 4);
        assert_eq!(s.view_offset, Some((1.0, 2.0)));
        assert_eq!(s.entity_offset, Some((0.0, 1.0, 0.0)));
        assert!(s.default);
        assert!(run("set minecraft:nope").is_err());
        assert!(run("set minecraft:free facing Bob").is_err());
        assert!(run("set minecraft:free ease 2 wobble").is_err());
        assert!(run("set minecraft:free pos 1 2").is_err());
        assert!(run("set minecraft:free rot 1 2 facing 0 0 0").is_err());
        assert!(run("set minecraft:free bonjour").is_err());
    }

    #[test]
    fn other_forms() {
        assert!(run("clear").unwrap().clear);
        let f = run("fade time 1 2 3 color 255 0 51").unwrap().fade.unwrap();
        assert_eq!(f.0, Some((1.0, 2.0, 3.0)));
        assert_eq!(f.1, Some((1.0, 0.0, 0.2)));
        assert_eq!(run("fade").unwrap().fade, Some((None, None)));
        assert_eq!(
            run("fov_set 200 1.5 out_quad").unwrap().fov,
            Some((110.0, 1.5, "out_quad".into(), false))
        );
        assert_eq!(
            run("fov_clear").unwrap().fov,
            Some((0.0, 0.0, "linear".into(), true))
        );
        assert_eq!(run("attach_to_entity Alex").unwrap().attach, Some(7));
        assert!(run("detach_from_entity").unwrap().detach);
        assert_eq!(
            run("target_entity Alex target_center_offset 0 1 0")
                .unwrap()
                .target,
            Some((Some((0.0, 1.0, 0.0)), 7))
        );
        assert!(run("remove_target").unwrap().remove_target);
        assert_eq!(run("play_spline tour").unwrap().spline.unwrap().time, 5.0);
        assert!(run("play_spline nulle").is_err());
        assert!(run("voler").is_err());
        assert!(run("clear encore").is_err());
    }

    #[test]
    fn usage_has_the_official_forms() {
        let forms = crate::bedrock::command_overloads(USAGE);
        assert_eq!(forms.len(), 41);
        assert!(forms.iter().all(|f| f.len() <= 16));
        // `<pos:"pos">` reste le mot imposé « pos », pas une position
        assert!(matches!(
            forms[0][6].kind,
            crate::bedrock::ArgKind::Choice(ref w) if w == &["pos".to_string()]
        ));
    }
}
