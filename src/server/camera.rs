//! Caméra des joueurs : `/camera` et son équivalent pour les plugins (`joueur:camera`,
//! `joueur:setCamera`…), préréglages et chemins ajoutés par les plugins (`server.camera`).

use super::*;
use crate::bedrock::{CameraPreset, CameraSpline};

/// Préréglages de plugins au plus (le jeu les reçoit tous à chaque changement).
const MAX_PLUGIN_PRESETS: usize = 64;
/// Chemins de caméra des plugins au plus, et points par chemin.
const MAX_SPLINES: usize = 256;
const MAX_SPLINE_POINTS: usize = 256;

/// Préréglages et chemins de caméra du serveur : ceux du jeu, puis ceux des plugins.
pub(super) struct Cameras {
    pub presets: Vec<CameraPreset>,
    pub splines: HashMap<String, CameraSpline>,
}

impl Default for Cameras {
    fn default() -> Self {
        Cameras {
            presets: bedrock::vanilla_presets(),
            splines: HashMap::new(),
        }
    }
}

impl Cameras {
    fn preset(&self, name: &str) -> Option<u32> {
        self.presets
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
            .map(|i| i as u32)
    }
}

/// Un nom « monplugin:nom » (lettres minuscules, chiffres, `_`, `.`), hors « minecraft: ».
fn plugin_name_ok(name: &str) -> bool {
    match name.split_once(':') {
        Some((ns, rest)) => {
            ns != "minecraft"
                && !ns.is_empty()
                && !rest.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.:".contains(&b))
                && rest.bytes().all(|b| b != b':')
        }
        None => false,
    }
}

/// Lit les champs « clé=valeur » séparés par des tabulations (valeurs : nombres séparés par
/// des espaces).
fn fields(value: &str) -> HashMap<&str, Vec<f32>> {
    value
        .split('\t')
        .filter_map(|f| f.split_once('='))
        .map(|(k, v)| {
            let nums = v
                .split(' ')
                .filter_map(|n| n.parse::<f32>().ok())
                .filter(|n| n.is_finite())
                .collect();
            (k, nums)
        })
        .collect()
}

impl Server {
    /// Annonce les préréglages de caméra à un joueur (à l'arrivée, et quand un plugin en ajoute).
    pub(super) fn send_camera_presets(&mut self, addr: &SocketAddr) {
        let body = bedrock::camera_presets(&self.cameras.presets);
        self.send(addr, bedrock::ID_CAMERA_PRESETS, &body);
    }

    /// Les préréglages proposés par `/camera … set`, pour la liste des commandes.
    pub(super) fn camera_usage(&self) -> String {
        if self.cameras.presets.len() == bedrock::vanilla_presets().len() {
            return crate::command::camera::USAGE.to_string();
        }
        let names: Vec<&str> = self
            .cameras
            .presets
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        crate::command::camera::USAGE
            .replace(crate::command::camera::VANILLA_PRESETS, &names.join("|"))
    }

    /// Une entité désignée par un mot : `#numéro` (créature ou joueur), pseudo ou sélecteur.
    /// Rend son identifiant et le point que la caméra regarde (les yeux d'un joueur).
    fn camera_entity(
        &self,
        sender: Option<SocketAddr>,
        word: &str,
    ) -> Option<(i64, (f32, f32, f32))> {
        if let Some(id) = word.strip_prefix('#').and_then(|n| n.parse::<i64>().ok()) {
            if let Some(m) = self.mobs.get(&id) {
                return Some((id, (m.pos.0, m.pos.1 + 1.0, m.pos.2)));
            }
            return self
                .clients
                .values()
                .find(|c| c.id == id && c.stage == Stage::InGame)
                .map(|c| (c.id, c.pos));
        }
        let addr = self.targets(sender, word).into_iter().next()?;
        self.clients.get(&addr).map(|c| (c.id, c.pos))
    }

    /// Applique une ligne `/camera` (sans les joueurs visés) à un joueur. `sender` sert aux
    /// sélecteurs (`@s`, `@p`) ; les `~` partent de `origin` (pieds) et `look`.
    fn camera_apply(
        &mut self,
        sender: Option<SocketAddr>,
        targets: &[SocketAddr],
        args: &[String],
        origin: (f32, f32, f32),
        look: (f32, f32),
    ) -> Result<(), String> {
        let body = {
            let preset = |n: &str| self.cameras.preset(n);
            let entity = |w: &str| self.camera_entity(sender, w);
            let spline = |n: &str| self.cameras.splines.get(&n.to_ascii_lowercase()).cloned();
            let instruction = crate::command::camera::parse(
                args,
                &crate::command::camera::Context {
                    origin,
                    look,
                    preset: &preset,
                    entity: &entity,
                    spline: &spline,
                },
            )?;
            bedrock::camera_instruction(&instruction)
        };
        for addr in targets {
            self.send(addr, bedrock::ID_CAMERA_INSTRUCTION, &body);
        }
        Ok(())
    }

    /// `/camera <joueurs> …`
    pub(super) fn camera_command(&mut self, sender: Option<SocketAddr>, args: &[String]) {
        let Some(who) = args.first() else {
            let usage = format!(
                "§cErreur de syntaxe. Usage : {}",
                crate::command::camera::SHORT_USAGE
            );
            return self.reply(sender, &usage);
        };
        let targets = self.targets(sender, who);
        if targets.is_empty() {
            return self.reply(sender, "§cAucune cible ne correspond au sélecteur");
        }
        let (origin, look) = match sender.and_then(|a| self.clients.get(&a)) {
            Some(c) => ((c.pos.0, c.pos.1 - 1.62, c.pos.2), (c.pitch, c.yaw)),
            None => (
                self.cmd_origin.unwrap_or_else(|| {
                    let s = self.spawn_point();
                    (s.0, s.1 - 1.62, s.2)
                }),
                (0.0, 0.0),
            ),
        };
        match self.camera_apply(sender, &targets, &args[1..], origin, look) {
            Ok(()) => {
                let names: Vec<String> = targets.iter().map(|a| self.name_at(a)).collect();
                let text = format!("Caméra modifiée pour {}", names.join(", "));
                self.reply(sender, &text);
            }
            Err(why) => self.reply(sender, &why),
        }
    }

    /// Actions des plugins sur la caméra : `camera` (une ligne `/camera` pour un joueur),
    /// `camera-preset` et `camera-spline` (préréglage ou chemin ajouté).
    pub(super) fn plugin_camera_action(
        &mut self,
        plugin: &str,
        kind: &str,
        name: &str,
        value: &str,
    ) {
        let done = match kind {
            "camera" => self.plugin_camera(plugin, name, value),
            "camera-preset" => self.plugin_camera_preset(name, value),
            _ => self.plugin_camera_spline(name, value),
        };
        if let Err(why) = done {
            warn!("[{}] caméra : {}", plugin, why.trim_start_matches("§c"));
        }
    }

    fn plugin_camera(&mut self, plugin: &str, player: &str, line: &str) -> Result<(), String> {
        let addr = self
            .addr_of(player)
            .ok_or_else(|| format!("joueur introuvable : {}", player))?;
        let (origin, look) = match self.clients.get(&addr) {
            Some(c) => ((c.pos.0, c.pos.1 - 1.62, c.pos.2), (c.pitch, c.yaw)),
            None => return Err(format!("joueur introuvable : {}", player)),
        };
        // Les créatures d'un plugin pas encore apparues portent un numéro d'attente (négatif)
        let mut args = crate::command::tokens(line);
        for a in args.iter_mut() {
            if let Some(id) = a.strip_prefix('#').and_then(|n| n.parse::<i64>().ok()) {
                if id < 0 {
                    let real = self
                        .tickets
                        .get(&(plugin.to_string(), id))
                        .copied()
                        .ok_or("cette créature n'est pas apparue")?;
                    *a = format!("#{}", real);
                }
            }
        }
        self.camera_apply(Some(addr), &[addr], &args, origin, look)
    }

    /// Un préréglage de plugin : « monplugin:nom », hérité d'un autre préréglage.
    fn plugin_camera_preset(&mut self, name: &str, value: &str) -> Result<(), String> {
        if !plugin_name_ok(name) {
            return Err(format!(
                "nom de préréglage refusé : « {} » (« monplugin:nom »)",
                name
            ));
        }
        let mut parent = String::new();
        let mut f = fields(value);
        for part in value.split('\t') {
            if let Some(p) = part.strip_prefix("parent=") {
                parent = p.trim().to_ascii_lowercase();
            }
        }
        if !parent.is_empty() && self.cameras.preset(&parent).is_none() {
            return Err(format!("préréglage parent inconnu : {}", parent));
        }
        let mut take = |k: &str, n: usize| f.remove(k).filter(|v| v.len() == n);
        let preset = CameraPreset {
            name: name.to_string(),
            parent,
            pos: take("pos", 3).map(|v| (v[0], v[1], v[2])),
            rot: take("rot", 2).map(|v| (v[0].clamp(-90.0, 90.0), v[1])),
            rotation_speed: take("rotationSpeed", 1).map(|v| v[0].max(0.0)),
            snap_to_target: take("snapToTarget", 1).map(|v| v[0] != 0.0),
            horizontal_limit: take("horizontalLimit", 2).map(|v| (v[0], v[1])),
            vertical_limit: take("verticalLimit", 2).map(|v| (v[0], v[1])),
            continue_targeting: take("continueTargeting", 1).map(|v| v[0] != 0.0),
            tracking_radius: take("trackingRadius", 1).map(|v| v[0].max(0.0)),
            view_offset: take("viewOffset", 2).map(|v| (v[0], v[1])),
            entity_offset: take("entityOffset", 3).map(|v| (v[0], v[1], v[2])),
            radius: take("radius", 1).map(|v| v[0].max(0.0)),
            min_yaw: take("minYaw", 1).map(|v| v[0]),
            max_yaw: take("maxYaw", 1).map(|v| v[0]),
            audio_listener: take("audioListener", 1).map(|v| (v[0] != 0.0) as u8),
            player_effects: take("playerEffects", 1).map(|v| v[0] != 0.0),
            control_scheme: take("controlScheme", 1).map(|v| v[0].clamp(0.0, 4.0) as u8),
        };
        match self.cameras.preset(name) {
            Some(i) => self.cameras.presets[i as usize] = preset,
            None => {
                let vanilla = bedrock::vanilla_presets().len();
                if self.cameras.presets.len() >= vanilla + MAX_PLUGIN_PRESETS {
                    return Err(format!(
                        "plus de {} préréglages de plugins",
                        MAX_PLUGIN_PRESETS
                    ));
                }
                self.cameras.presets.push(preset);
            }
        }
        // Les joueurs déjà là reçoivent la nouvelle liste, et `/camera` la propose
        let here: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| c.stage == Stage::InGame)
            .map(|(a, _)| *a)
            .collect();
        for addr in here {
            self.send_camera_presets(&addr);
            self.send_commands(&addr);
        }
        Ok(())
    }

    /// Un chemin de caméra de plugin : `time=5`, `linear=1`, `points=x y z x y z…`,
    /// `progress=valeur instant …` (adoucissements dans `progressEase=…`), `rotations=tangage
    /// lacet roulis instant …` (`rotationsEase=…`).
    fn plugin_camera_spline(&mut self, name: &str, value: &str) -> Result<(), String> {
        let key = name.to_ascii_lowercase();
        if key.is_empty()
            || key.len() > 64
            || key.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(format!("nom de chemin refusé : « {} »", name));
        }
        let words = |k: &str| -> Vec<String> {
            value
                .split('\t')
                .find_map(|p| p.strip_prefix(k).and_then(|r| r.strip_prefix('=')))
                .map(|r| r.split(' ').map(|w| w.to_string()).collect())
                .unwrap_or_default()
        };
        let ease = |list: &[String], i: usize| -> Result<String, String> {
            match list.get(i).filter(|w| !w.is_empty()) {
                Some(w) => bedrock::easing(w)
                    .map(|n| bedrock::EASINGS[n as usize].to_string())
                    .ok_or_else(|| format!("adoucissement inconnu : {}", w)),
                None => Ok("linear".into()),
            }
        };
        let f = fields(value);
        let time = f
            .get("time")
            .and_then(|v| v.first().copied())
            .unwrap_or(0.0);
        if time <= 0.0 {
            return Err("durée du chemin (time) attendue, en secondes".into());
        }
        let pts = f.get("points").cloned().unwrap_or_default();
        if pts.len() < 6 || pts.len() % 3 != 0 || pts.len() / 3 > MAX_SPLINE_POINTS {
            return Err(format!("de 2 à {} points attendus", MAX_SPLINE_POINTS));
        }
        let progress_eases = words("progressEase");
        let progress: Vec<(f32, f32, String)> = f
            .get("progress")
            .cloned()
            .unwrap_or_default()
            .chunks_exact(2)
            .take(MAX_SPLINE_POINTS)
            .enumerate()
            .map(|(i, v)| {
                Ok((
                    v[0].clamp(0.0, 1.0),
                    v[1].clamp(0.0, time),
                    ease(&progress_eases, i)?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let rotation_eases = words("rotationsEase");
        let rotations: Vec<((f32, f32, f32), f32, String)> = f
            .get("rotations")
            .cloned()
            .unwrap_or_default()
            .chunks_exact(4)
            .take(MAX_SPLINE_POINTS)
            .enumerate()
            .map(|(i, v)| {
                Ok((
                    (v[0], v[1], v[2]),
                    v[3].clamp(0.0, time),
                    ease(&rotation_eases, i)?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let spline = CameraSpline {
            name: key.clone(),
            time: time.min(3600.0),
            linear: f
                .get("linear")
                .and_then(|v| v.first())
                .is_some_and(|v| *v != 0.0),
            points: pts.chunks_exact(3).map(|v| (v[0], v[1], v[2])).collect(),
            progress,
            rotations,
        };
        if !self.cameras.splines.contains_key(&key) && self.cameras.splines.len() >= MAX_SPLINES {
            return Err(format!("plus de {} chemins", MAX_SPLINES));
        }
        self.cameras.splines.insert(key, spline);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_preset_names() {
        assert!(plugin_name_ok("monplugin:vue_haute"));
        assert!(!plugin_name_ok("minecraft:free"));
        assert!(!plugin_name_ok("sansdeuxpoints"));
        assert!(!plugin_name_ok("a:b:c"));
        assert!(!plugin_name_ok("Mon:Nom"));
        let f = fields("pos=1 2 3\tradius=4\tparent=minecraft:free");
        assert_eq!(f["pos"], vec![1.0, 2.0, 3.0]);
        assert_eq!(f["radius"], vec![4.0]);
        assert!(f["parent"].is_empty());
    }
}
