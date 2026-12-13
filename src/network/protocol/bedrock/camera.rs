//! Caméra du joueur : préréglages (CameraPresets) et instructions (CameraInstruction), comme la
//! commande `/camera` du jeu. Disposition des protocoles 2225 et 2259 (1.26.60 et 1.26.70),
//! d'après gophertunnel (`protocol/camera.go`) et pmmp/BedrockProtocol (`types/camera/`).

use super::W;

pub const ID_CAMERA_PRESETS: u32 = 198;
pub const ID_CAMERA_INSTRUCTION: u32 = 300;

/// Fonctions d'adoucissement du jeu, dans l'ordre de leurs numéros (liste `Easing` du serveur
/// officiel). `/camera … ease` les envoie par numéro, le champ de vision par leur nom.
pub const EASINGS: [&str; 32] = [
    "linear",
    "spring",
    "in_quad",
    "out_quad",
    "in_out_quad",
    "in_cubic",
    "out_cubic",
    "in_out_cubic",
    "in_quart",
    "out_quart",
    "in_out_quart",
    "in_quint",
    "out_quint",
    "in_out_quint",
    "in_sine",
    "out_sine",
    "in_out_sine",
    "in_expo",
    "out_expo",
    "in_out_expo",
    "in_circ",
    "out_circ",
    "in_out_circ",
    "in_bounce",
    "out_bounce",
    "in_out_bounce",
    "in_back",
    "out_back",
    "in_out_back",
    "in_elastic",
    "out_elastic",
    "in_out_elastic",
];

/// Numéro d'une fonction d'adoucissement (`in_out_sine` → 16).
pub fn easing(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_lowercase();
    EASINGS.iter().position(|e| *e == name).map(|i| i as u8)
}

/// Un préréglage de caméra annoncé au jeu. Les champs absents gardent le comportement du
/// préréglage parent (ou du jeu).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraPreset {
    pub name: String,
    /// Préréglage dont celui-ci hérite (`minecraft:free`…) ; vide : aucun
    pub parent: String,
    pub pos: Option<(f32, f32, f32)>,
    /// Tangage, lacet
    pub rot: Option<(f32, f32)>,
    pub rotation_speed: Option<f32>,
    pub snap_to_target: Option<bool>,
    pub horizontal_limit: Option<(f32, f32)>,
    pub vertical_limit: Option<(f32, f32)>,
    pub continue_targeting: Option<bool>,
    pub tracking_radius: Option<f32>,
    pub view_offset: Option<(f32, f32)>,
    pub entity_offset: Option<(f32, f32, f32)>,
    pub radius: Option<f32>,
    pub min_yaw: Option<f32>,
    pub max_yaw: Option<f32>,
    /// Son entendu depuis la caméra (0) ou depuis le joueur (1)
    pub audio_listener: Option<u8>,
    pub player_effects: Option<bool>,
    /// Commandes de déplacement : 0 relatives au joueur (par défaut), 1 et 2 relatives à la
    /// caméra, 3 et 4 relatives au corps du joueur
    pub control_scheme: Option<u8>,
}

impl CameraPreset {
    pub fn named(name: &str) -> CameraPreset {
        CameraPreset {
            name: name.to_string(),
            ..Default::default()
        }
    }
}

/// Les préréglages du jeu, comme le serveur officiel les annonce (relevés par PowerNukkitX).
pub fn vanilla_presets() -> Vec<CameraPreset> {
    vec![
        CameraPreset::named("minecraft:first_person"),
        CameraPreset {
            view_offset: Some((0.0, 0.0)),
            entity_offset: Some((0.0, 0.0, 0.0)),
            ..CameraPreset::named("minecraft:fixed_boom")
        },
        CameraPreset {
            view_offset: Some((0.0, 0.0)),
            entity_offset: Some((0.0, 0.0, 0.0)),
            radius: Some(10.0),
            ..CameraPreset::named("minecraft:follow_orbit")
        },
        CameraPreset {
            pos: Some((0.0, 0.0, 0.0)),
            rot: Some((0.0, 0.0)),
            ..CameraPreset::named("minecraft:free")
        },
        CameraPreset::named("minecraft:third_person"),
        CameraPreset::named("minecraft:third_person_front"),
    ]
}

fn opt<T>(w: &mut W, v: Option<T>, put: impl FnOnce(&mut W, T)) {
    w.bool(v.is_some());
    if let Some(v) = v {
        put(w, v);
    }
}

fn vec2(w: &mut W, v: (f32, f32)) {
    w.f32(v.0);
    w.f32(v.1);
}

fn vec3(w: &mut W, v: (f32, f32, f32)) {
    w.f32(v.0);
    w.f32(v.1);
    w.f32(v.2);
}

/// CameraPresets : la liste complète ; l'ordre donne leur numéro dans les instructions.
pub fn camera_presets(presets: &[CameraPreset]) -> Vec<u8> {
    let mut w = W::default();
    w.varu32(presets.len() as u32);
    for p in presets {
        w.string(&p.name);
        w.string(&p.parent);
        opt(&mut w, p.pos.map(|v| v.0), W::f32);
        opt(&mut w, p.pos.map(|v| v.1), W::f32);
        opt(&mut w, p.pos.map(|v| v.2), W::f32);
        opt(&mut w, p.rot.map(|v| v.0), W::f32);
        opt(&mut w, p.rot.map(|v| v.1), W::f32);
        opt(&mut w, p.rotation_speed, W::f32);
        opt(&mut w, p.snap_to_target, W::bool);
        opt(&mut w, p.horizontal_limit, vec2);
        opt(&mut w, p.vertical_limit, vec2);
        opt(&mut w, p.continue_targeting, W::bool);
        opt(&mut w, p.tracking_radius, W::f32);
        opt(&mut w, p.view_offset, vec2);
        opt(&mut w, p.entity_offset, vec3);
        opt(&mut w, p.radius, W::f32);
        opt(&mut w, p.min_yaw, W::f32);
        opt(&mut w, p.max_yaw, W::f32);
        opt(&mut w, p.audio_listener, W::u8);
        opt(&mut w, p.player_effects, W::bool);
        w.bool(false); // pas d'aide à la visée
        opt(&mut w, p.control_scheme, W::u8);
        w.bool(false); // rotation de départ héritée
        w.bool(false); // pas de rotation de départ
    }
    w.0
}

/// `/camera … set <préréglage> …` : la caméra prend un préréglage, avec ses retouches.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraSet {
    /// Numéro du préréglage dans la liste annoncée (`camera_presets`)
    pub preset: u32,
    /// (fonction d'adoucissement, durée en secondes)
    pub ease: Option<(u8, f32)>,
    pub pos: Option<(f32, f32, f32)>,
    /// Tangage, lacet
    pub rot: Option<(f32, f32)>,
    /// Point regardé
    pub facing: Option<(f32, f32, f32)>,
    pub view_offset: Option<(f32, f32)>,
    pub entity_offset: Option<(f32, f32, f32)>,
    pub default: bool,
}

/// Un chemin que suit la caméra (`/camera … play_spline`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraSpline {
    pub name: String,
    /// Durée totale, en secondes
    pub time: f32,
    /// Courbe passant par les points (0, catmull-rom) ou segments droits (1)
    pub linear: bool,
    pub points: Vec<(f32, f32, f32)>,
    /// Avancement le long du chemin : (valeur de 0 à 1, instant, adoucissement)
    pub progress: Vec<(f32, f32, String)>,
    /// Regard : (tangage, lacet, roulis), instant, adoucissement
    pub rotations: Vec<((f32, f32, f32), f32, String)>,
}

/// Une instruction de caméra : chaque champ présent est appliqué par le jeu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraInstruction {
    pub set: Option<CameraSet>,
    pub clear: bool,
    /// Fondu : (entrée, maintien, sortie en secondes), couleur (0 à 1)
    pub fade: Option<(Option<(f32, f32, f32)>, Option<(f32, f32, f32)>)>,
    /// Caméra tournée vers une entité : (décalage du centre visé, entité)
    pub target: Option<(Option<(f32, f32, f32)>, i64)>,
    pub remove_target: bool,
    /// Champ de vision : (valeur, durée, adoucissement, retour à la normale)
    pub fov: Option<(f32, f32, String, bool)>,
    pub spline: Option<CameraSpline>,
    pub attach: Option<i64>,
    pub detach: bool,
}

/// CameraInstruction (disposition 1.26.60 et 1.26.70).
pub fn camera_instruction(i: &CameraInstruction) -> Vec<u8> {
    let mut w = W::default();
    opt(&mut w, i.set.as_ref(), |w, s| {
        w.u32(s.preset);
        opt(w, s.ease, |w, (kind, time)| {
            w.u8(kind);
            w.f32(time);
        });
        opt(w, s.pos, vec3);
        opt(w, s.rot, vec2);
        opt(w, s.facing, vec3);
        opt(w, s.view_offset, vec2);
        opt(w, s.entity_offset, vec3);
        opt(w, s.default.then_some(true), W::bool);
        w.bool(false); // ignorer les valeurs de départ
    });
    opt(&mut w, i.clear.then_some(true), W::bool);
    opt(&mut w, i.fade, |w, (time, color)| {
        opt(w, time, vec3);
        opt(w, color, vec3);
    });
    opt(&mut w, i.target, |w, (offset, entity)| {
        opt(w, offset, vec3);
        w.u64(entity as u64);
    });
    opt(&mut w, i.remove_target.then_some(true), W::bool);
    opt(&mut w, i.fov.as_ref(), |w, (fov, time, ease, clear)| {
        w.f32(*fov);
        w.f32(*time);
        w.string(ease);
        w.bool(*clear);
    });
    opt(&mut w, i.spline.as_ref(), |w, s| {
        w.f32(s.time);
        w.u8(s.linear as u8);
        w.varu32(s.points.len() as u32);
        for p in &s.points {
            vec3(w, *p);
        }
        w.varu32(s.progress.len() as u32);
        for (value, at, ease) in &s.progress {
            w.f32(*value);
            w.f32(*at);
            w.string(ease);
        }
        w.varu32(s.rotations.len() as u32);
        for (value, at, ease) in &s.rotations {
            vec3(w, *value);
            w.f32(*at);
            w.string(ease);
        }
        w.string(&s.name);
        w.bool(false); // le chemin est dans le paquet, pas dans un pack
    });
    opt(&mut w, i.attach, |w, id| w.u64(id as u64));
    opt(&mut w, i.detach.then_some(true), W::bool);
    w.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_is_one_present_field() {
        let p = camera_instruction(&CameraInstruction {
            clear: true,
            ..Default::default()
        });
        // set absent, clear = vrai, puis sept champs absents
        assert_eq!(p, vec![0, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn set_layout() {
        let p = camera_instruction(&CameraInstruction {
            set: Some(CameraSet {
                preset: 3,
                ease: Some((16, 2.0)),
                rot: Some((10.0, 90.0)),
                default: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let mut want = vec![1];
        want.extend_from_slice(&3u32.to_le_bytes());
        want.push(1);
        want.push(16);
        want.extend_from_slice(&2.0f32.to_le_bytes());
        want.push(0); // pos
        want.push(1);
        want.extend_from_slice(&10.0f32.to_le_bytes());
        want.extend_from_slice(&90.0f32.to_le_bytes());
        want.extend_from_slice(&[0, 0, 0]); // regard, décalages
        want.extend_from_slice(&[1, 1]); // défaut
        want.push(0); // valeurs de départ
        want.extend_from_slice(&[0; 8]);
        assert_eq!(p, want);
    }

    #[test]
    fn presets_layout() {
        let p = camera_presets(&[CameraPreset::named("minecraft:first_person")]);
        let mut want = vec![1, 22];
        want.extend_from_slice(b"minecraft:first_person");
        want.push(0); // parent vide
        want.extend_from_slice(&[0; 22]); // 20 facultatifs absents, rotation héritée, départ
        assert_eq!(p, want);
        assert_eq!(easing("IN_OUT_SINE"), Some(16));
        assert_eq!(easing("in_out_elastic"), Some(31));
        assert_eq!(easing("nope"), None);
        assert_eq!(vanilla_presets().len(), 6);
    }
}
