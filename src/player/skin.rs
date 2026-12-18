//! Apparence d'un joueur (skin), telle que son jeu l'annonce à la connexion.
//!
//! Le serveur la garde en mémoire pour la montrer aux autres joueurs. Tout est borné : un
//! skin incohérent ou démesuré est simplement ignoré (le joueur garde l'apparence par défaut).

use crate::json::{self, Value};

/// Taille maximale d'une image de skin ou de cape : 512 × 512 points.
const MAX_IMAGE: usize = 512 * 512 * 4;
/// Taille maximale de la description de la forme du personnage.
const MAX_GEOMETRY: usize = 512 * 1024;

/// Au plus tant d'images animées par skin (le jeu en envoie une ou deux).
const MAX_ANIMATIONS: usize = 8;

/// Une image animée d'un skin : `frames` images de la même partie du corps, empilées.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinAnimation {
    pub width: u32,
    pub height: u32,
    /// Points de l'image, quatre octets par point
    pub image: Vec<u8>,
    /// Partie du corps : 1 visage, 2 corps en 32 × 32, 3 corps en 128 × 128
    pub kind: u32,
    pub frames: f32,
    /// 0 : défilement continu, 1 : clignement des yeux
    pub expression: u32,
}

impl SkinAnimation {
    /// Une entrée de « AnimatedImageData » ; None si elle est incohérente.
    fn from_client_data(doc: &Value) -> Option<SkinAnimation> {
        let number = |key: &str, max: f64| -> Option<f64> {
            doc.get(key)
                .and_then(|v| v.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= max)
        };
        let width = number("ImageWidth", 4096.0)? as u32;
        let height = number("ImageHeight", 4096.0)? as u32;
        let size = (width as usize) * (height as usize) * 4;
        if size == 0 || size > MAX_IMAGE {
            return None;
        }
        let text = doc.get("Image")?.as_str()?;
        if text.len() > MAX_IMAGE * 4 / 3 + 8 {
            return None;
        }
        let image = json::base64_decode(text).filter(|b| b.len() == size)?;
        Some(SkinAnimation {
            width,
            height,
            image,
            kind: number("Type", 3.0)? as u32,
            frames: number("Frames", 1024.0)? as f32,
            expression: number("AnimationExpression", 16.0).unwrap_or(0.0) as u32,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    pub id: String,
    /// Petit texte JSON qui désigne la forme à utiliser
    pub patch: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Points de l'image, quatre octets par point
    pub data: Vec<u8>,
    pub cape_width: u32,
    pub cape_height: u32,
    pub cape: Vec<u8>,
    pub cape_id: String,
    /// Forme du personnage (JSON)
    pub geometry: Vec<u8>,
    pub engine_version: Vec<u8>,
    pub animation_data: Vec<u8>,
    /// Images animées posées sur le skin (visage qui cligne des yeux, skins animés du
    /// marché) : le jeu de ceux qui le voient les fait défiler lui-même
    pub animations: Vec<SkinAnimation>,
    /// Bras larges (vrai) ou fins
    pub wide_arms: bool,
    /// Couleur de peau (AARRGGBB)
    pub colour: u32,
    pub premium: bool,
    pub persona: bool,
    pub cape_on_classic: bool,
    pub profile_hash: String,
    /// Skin donné par un plugin : annoncé comme imposé par le serveur, pour que le jeu du
    /// joueur le montre à la place de celui qu'il a choisi
    pub forced: bool,
}

impl Skin {
    /// Lit le skin dans le jeton « données client » du login. None s'il est absent ou invalide.
    pub fn from_client_jwt(jwt: &str) -> Option<Skin> {
        let payload = jwt.split('.').nth(1)?;
        let bytes = json::base64_decode(payload)?;
        let text = std::str::from_utf8(&bytes).ok()?;
        Skin::from_client_data(&json::parse(text).ok()?)
    }

    /// Skin envoyé par le client à la connexion ; None si les données sont invalides.
    pub fn from_client_data(doc: &Value) -> Option<Skin> {
        let text = |key: &str, max: usize| -> String {
            doc.get(key)
                .and_then(|v| v.as_str())
                .filter(|s| s.len() <= max && !s.chars().any(|c| c.is_control()))
                .unwrap_or("")
                .to_string()
        };
        let blob = |key: &str, max: usize| -> Option<Vec<u8>> {
            match doc.get(key).and_then(|v| v.as_str()) {
                Some(s) if s.len() <= max * 4 / 3 + 8 => {
                    json::base64_decode(s).filter(|b| b.len() <= max)
                }
                Some(_) => None,
                None => Some(Vec::new()),
            }
        };
        let number = |key: &str| -> u32 {
            match doc.get(key) {
                Some(Value::Num(n)) if *n >= 0.0 && *n <= 4096.0 => *n as u32,
                _ => 0,
            }
        };
        let flag = |key: &str| matches!(doc.get(key), Some(Value::Bool(true)));

        let (width, height) = (number("SkinImageWidth"), number("SkinImageHeight"));
        let data = blob("SkinData", MAX_IMAGE)?;
        // L'image doit avoir exactement la taille annoncée
        if width == 0 || height == 0 || data.len() != (width as usize) * (height as usize) * 4 {
            return None;
        }
        let (mut cape_width, mut cape_height) =
            (number("CapeImageWidth"), number("CapeImageHeight"));
        let mut cape = blob("CapeData", MAX_IMAGE)?;
        if cape.len() != (cape_width as usize) * (cape_height as usize) * 4 {
            cape.clear();
            cape_width = 0;
            cape_height = 0;
        }
        let id = text("SkinId", 128);
        let patch = blob("SkinResourcePatch", 16 * 1024)?;
        if id.is_empty() || patch.is_empty() {
            return None;
        }
        // « #AARRGGBB »
        let colour = doc
            .get("SkinColor")
            .and_then(|v| v.as_str())
            .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
            .unwrap_or(0);
        Some(Skin {
            id,
            patch,
            width,
            height,
            data,
            cape_width,
            cape_height,
            cape,
            cape_id: text("CapeId", 128),
            geometry: blob("SkinGeometryData", MAX_GEOMETRY)?,
            engine_version: blob("SkinGeometryDataEngineVersion", 32)?,
            animation_data: blob("SkinAnimationData", 64 * 1024)?,
            // (une image animée incohérente est laissée de côté, pas le skin entier)
            animations: doc
                .get("AnimatedImageData")
                .and_then(|v| v.as_arr())
                .unwrap_or(&[])
                .iter()
                .take(MAX_ANIMATIONS)
                .filter_map(SkinAnimation::from_client_data)
                .collect(),
            wide_arms: doc.get("ArmSize").and_then(|v| v.as_str()) != Some("slim"),
            colour,
            premium: flag("PremiumSkin"),
            persona: flag("PersonaSkin"),
            cape_on_classic: flag("CapeOnClassicSkin"),
            profile_hash: text("ProfileHash", 128),
            forced: false,
        })
    }

    /// Apparence de base d'un personnage sans skin (un PNJ, un joueur dont le jeu n'en a pas
    /// donné) : la forme ordinaire et une image unie, telles que le serveur officiel les accepte.
    pub fn standard() -> Skin {
        Skin {
            id: "basalt.standard".into(),
            patch: br#"{"geometry":{"default":"geometry.humanoid.custom"}}"#.to_vec(),
            width: 64,
            height: 64,
            data: std::iter::repeat_n([0xb0u8, 0xb0, 0xb0, 0xff], 64 * 64)
                .flatten()
                .collect(),
            cape_width: 0,
            cape_height: 0,
            cape: Vec::new(),
            cape_id: String::new(),
            geometry: b"null\n".to_vec(),
            engine_version: b"1.14.0".to_vec(),
            animation_data: Vec::new(),
            animations: Vec::new(),
            wide_arms: true,
            colour: 0xffb0b0b0,
            premium: false,
            persona: false,
            cape_on_classic: false,
            profile_hash: String::new(),
            forced: false,
        }
    }

    /// Skin donné par un plugin : l'image `<chemin>.png` et, s'il existe, la forme
    /// `<chemin>.geo.json`. Sans forme, c'est le personnage ordinaire (bras fins si `slim`) et
    /// l'image fait 64 × 32, 64 × 64 ou 128 × 128 points. La cape de `self` est gardée.
    pub fn with_files(&self, path: &str, slim: bool) -> Result<Skin, String> {
        let image = read_image(&format!("{path}.png"))?;
        self.with_image_and_shape(image, Some(path), slim)
    }

    /// Le même skin avec l'image `image` sur le personnage ordinaire (bras fins si `slim`) :
    /// 64 × 32, 64 × 64 ou 128 × 128 points. La cape de `self` est gardée.
    pub fn with_image(
        &self,
        image: crate::utils::image::Image,
        slim: bool,
    ) -> Result<Skin, String> {
        self.with_image_and_shape(image, None, slim)
    }

    fn with_image_and_shape(
        &self,
        image: crate::utils::image::Image,
        files: Option<&str>,
        slim: bool,
    ) -> Result<Skin, String> {
        let path = files.unwrap_or("image");
        let shape = files.map(|p| std::fs::metadata(format!("{p}.geo.json")));
        let geometry = match shape.unwrap_or_else(|| Err(std::io::ErrorKind::NotFound.into())) {
            Ok(m) if m.len() as usize > MAX_GEOMETRY => {
                return Err(format!(
                    "{path}.geo.json : forme trop lourde ({} Ko au plus)",
                    MAX_GEOMETRY / 1024
                ))
            }
            Ok(_) => Some(
                std::fs::read(format!("{path}.geo.json"))
                    .map_err(|e| format!("{path}.geo.json : {e}"))?,
            ),
            Err(_) => None,
        };
        let (patch, geometry, wide_arms) = match geometry {
            Some(g) => {
                let name = geometry_name(&g).ok_or_else(|| {
                    format!("{path}.geo.json : pas de forme « geometry.… » dans ce fichier")
                })?;
                (
                    format!(r#"{{"geometry":{{"default":"{name}"}}}}"#).into_bytes(),
                    g,
                    !slim,
                )
            }
            None => {
                if ![(64, 32), (64, 64), (128, 128)].contains(&(image.w, image.h)) {
                    return Err(format!("{path}.png : {} × {} points ; sans forme (.geo.json), un skin fait 64 × 32, 64 × 64 ou 128 × 128", image.w, image.h));
                }
                let name = if slim {
                    "geometry.humanoid.customSlim"
                } else {
                    "geometry.humanoid.custom"
                };
                (
                    format!(r#"{{"geometry":{{"default":"{name}"}}}}"#).into_bytes(),
                    b"null\n".to_vec(),
                    !slim,
                )
            }
        };
        // Le jeu garde les images par identifiant : il change avec le contenu
        let mut seed = image.rgba.clone();
        seed.extend_from_slice(&geometry);
        seed.push(slim as u8);
        seed.extend_from_slice(&self.cape);
        Ok(Skin {
            id: format!("basalt.{}", mark(&seed)),
            patch,
            width: image.w as u32,
            height: image.h as u32,
            data: image.rgba,
            geometry,
            engine_version: b"1.14.0".to_vec(),
            animation_data: Vec::new(),
            animations: Vec::new(),
            wide_arms,
            premium: false,
            persona: false,
            profile_hash: String::new(),
            forced: true,
            ..self.clone()
        })
    }

    /// Skin classique qui remplace un skin du créateur de personnage (`persona-skins: false`) :
    /// `image` (Steve ou Alex, ou celle de l'administrateur) sur le personnage ordinaire, avec
    /// des bras comme les siens et sa cape. Sans image utilisable : un personnage gris.
    pub fn persona_stand_in(&self, image: Option<crate::utils::image::Image>) -> Skin {
        let slim = !self.wide_arms;
        let base = Skin {
            persona: false,
            // (le jeu ne montre la cape d'un skin classique que s'il est annoncé ainsi)
            cape_on_classic: !self.cape.is_empty(),
            ..self.clone()
        };
        if let Some(skin) = image.and_then(|i| base.with_image(i, slim).ok()) {
            return skin;
        }
        let grey = crate::utils::image::Image {
            w: 64,
            h: 64,
            rgba: Skin::standard().data,
        };
        base.with_image(grey, slim)
            .expect("une image de 64 × 64 points convient toujours")
    }

    /// Le même skin avec la cape `<chemin>.png` (64 × 32 points).
    pub fn with_cape(&self, path: &str) -> Result<Skin, String> {
        let image = read_image(&format!("{path}.png"))?;
        if (image.w, image.h) != (64, 32) {
            return Err(format!(
                "{path}.png : {} × {} points ; une cape fait 64 × 32",
                image.w, image.h
            ));
        }
        let mut seed = image.rgba.clone();
        seed.extend_from_slice(self.id.as_bytes());
        let mark = mark(&seed);
        // (l'identifiant du skin change aussi : le jeu reconnaît l'ensemble skin et cape par lui)
        let own = self.id.split(".cape-").next().unwrap_or("");
        // Un skin du créateur de personnage (« persona ») ne montre pas d'image de cape : il
        // est annoncé comme un skin ordinaire, avec la même image et la même forme. Le jeu ne
        // montre la cape d'un skin ordinaire que s'il est annoncé « cape sur skin classique ».
        Ok(Skin {
            id: format!("{own}.cape-{mark}"),
            cape_width: 64,
            cape_height: 32,
            cape: image.rgba,
            cape_id: format!("basalt.cape.{mark}"),
            persona: false,
            cape_on_classic: true,
            forced: true,
            ..self.clone()
        })
    }

    /// Ce skin accepte-t-il des pièces (`with_parts`) ? Il faut le personnage ordinaire, bras
    /// larges ou fins, et une image de 64 × 64 points (ou 128 × 128, un skin HD). Un skin du
    /// créateur de personnage, un skin de la boutique ou un personnage sur mesure ont leur
    /// propre forme : rien à y greffer.
    pub fn takes_parts(&self) -> bool {
        self.parts_refusal().is_none()
    }

    /// Pourquoi ce skin n'accepte pas de pièces (rien s'il les accepte).
    pub fn parts_refusal(&self) -> Option<String> {
        let shape = std::str::from_utf8(&self.patch)
            .ok()
            .and_then(|t| json::parse(t).ok())
            .and_then(|d| {
                d.get("geometry")
                    .and_then(|g| g.get("default"))
                    .and_then(|n| n.as_str())
                    .map(|n| n.to_string())
            });
        if self.persona {
            return Some("skin du créateur de personnage".into());
        }
        if !matches!((self.width, self.height), (64, 64) | (128, 128)) {
            return Some(format!(
                "image de {} × {} points (64 × 64 ou 128 × 128 attendus)",
                self.width, self.height
            ));
        }
        match shape.as_deref() {
            Some("geometry.humanoid.custom") | Some("geometry.humanoid.customSlim") => None,
            other => Some(format!(
                "forme « {} » (skin de la boutique ou personnage sur mesure)",
                other.unwrap_or("inconnue")
            )),
        }
    }

    /// Le même skin avec des pièces en plus (chapeau, ailes, queue…) : pour chacune, l'image
    /// `<chemin>.png` et la forme `<chemin>.geo.json`, dont les os s'accrochent à ceux du
    /// personnage (`head`, `body`, `leftArm`…) par leur champ `parent`.
    ///
    /// Le jeu ne sait montrer qu'une image et une forme par joueur : l'image du skin est
    /// agrandie, les images des pièces rangées sous elle, et la forme envoyée est le
    /// personnage entier suivi des os des pièces, leurs coordonnées d'image décalées d'autant.
    pub fn with_parts(&self, paths: &[String]) -> Result<Skin, String> {
        if let Some(why) = self.parts_refusal() {
            return Err(format!("ce skin n'accepte pas de pièces : {why}"));
        }
        // Un skin HD (128 × 128) a la même forme : ses points sont deux fois plus fins. Tout
        // est rangé en points « 64 », puis l'image finale est tracée à l'échelle du skin.
        let scale = (self.width / 64) as usize;
        let slim = std::str::from_utf8(&self.patch)
            .map(|t| t.contains("customSlim"))
            .unwrap_or(false);
        let mut bones = humanoid_bones(slim);
        let body: Vec<String> = bones
            .iter()
            .filter_map(|b| {
                b.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.to_string())
            })
            .collect();
        let mut images = Vec::with_capacity(paths.len());
        for path in paths {
            let image = read_image(&format!("{path}.png"))?;
            if image.w > 256 || image.h > 256 {
                return Err(format!(
                    "{path}.png : {} × {} points (256 × 256 au plus pour une pièce)",
                    image.w, image.h
                ));
            }
            images.push(image);
        }
        let sizes: Vec<(usize, usize)> = images.iter().map(|i| (i.w, i.h)).collect();
        let spots = place_parts(&sizes)
            .ok_or("trop de pièces : leurs images ne tiennent plus dans celle du skin")?;
        let mut placed: Vec<(crate::utils::image::Image, usize, usize)> = Vec::new();
        for (rank, (path, image)) in paths.iter().zip(images).enumerate() {
            let (x, y) = spots[rank];
            let file = format!("{path}.geo.json");
            let size = std::fs::metadata(&file)
                .map_err(|_| format!("{file} : fichier introuvable"))?
                .len() as usize;
            if size > MAX_GEOMETRY {
                return Err(format!(
                    "{file} : forme trop lourde ({} Ko au plus)",
                    MAX_GEOMETRY / 1024
                ));
            }
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{file} : {e}"))?;
            let doc = json::parse(&text).map_err(|e| format!("{file} : {e}"))?;
            let shape = doc.get("minecraft:geometry").and_then(|g| g.as_arr()).and_then(|a| a.first()).ok_or_else(|| format!("{file} : forme au format « minecraft:geometry » attendue (export Blockbench « Bedrock Entity »)"))?;
            let stated = |key: &str| {
                shape
                    .get("description")
                    .and_then(|d| d.get(key))
                    .and_then(|v| v.as_f64())
                    .map(|v| v as usize)
            };
            if let (Some(w), Some(h)) = (stated("texture_width"), stated("texture_height")) {
                if (w, h) != (image.w, image.h) {
                    return Err(format!("{file} : la forme annonce une image de {w} × {h} points, {path}.png en fait {} × {}", image.w, image.h));
                }
            }
            let part = shape
                .get("bones")
                .and_then(|b| b.as_arr())
                .ok_or_else(|| format!("{file} : aucun os"))?;
            if part.len() > 64 {
                return Err(format!("{file} : {} os (64 au plus)", part.len()));
            }
            // Un os du nom d'un os du personnage et sans cube n'est qu'un repère d'accroche :
            // il n'est pas repris. Les autres sont renommés, pour ne gêner ni le personnage ni
            // les autres pièces.
            let has_cubes = |b: &Value| {
                b.get("cubes")
                    .and_then(|c| c.as_arr())
                    .map(|c| !c.is_empty())
                    .unwrap_or(false)
            };
            let name_of = |b: &Value| {
                b.get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let kept: Vec<&Value> = part
                .iter()
                .filter(|b| {
                    !name_of(b).is_empty() && !(body.contains(&name_of(b)) && !has_cubes(b))
                })
                .collect();
            let own: Vec<String> = kept.iter().map(|b| name_of(b)).collect();
            for bone in kept {
                let name = name_of(bone);
                let Value::Obj(fields) = bone else { continue };
                let mut out: Vec<(String, Value)> = Vec::new();
                let mut parent = bone
                    .get("parent")
                    .and_then(|p| p.as_str())
                    .map(|p| p.to_string());
                // (des cubes posés directement dans « head » : ils suivent la tête)
                if body.contains(&name) {
                    parent = Some(name.clone());
                } else if let Some(p) = &parent {
                    if own.contains(p) && !body.contains(p) {
                        parent = Some(format!("p{rank}_{p}"));
                    } else if !body.contains(p) {
                        return Err(format!("{file} : l'os « {name} » s'accroche à « {p} », qui n'existe ni dans la pièce ni dans le personnage"));
                    }
                }
                out.push(("name".into(), Value::Str(format!("p{rank}_{name}"))));
                if let Some(p) = parent {
                    out.push(("parent".into(), Value::Str(p)));
                }
                for (key, value) in fields {
                    match key.as_str() {
                        "name" | "parent" => {}
                        "cubes" => out.push((
                            key.clone(),
                            Value::Arr(
                                value
                                    .as_arr()
                                    .unwrap_or(&[])
                                    .iter()
                                    .map(|c| shifted(c, x as f64, y as f64))
                                    .collect(),
                            ),
                        )),
                        _ => out.push((key.clone(), value.clone())),
                    }
                }
                bones.push(Value::Obj(out));
            }
            placed.push((image, x, y));
        }
        let width = placed
            .iter()
            .map(|(i, x, _)| x + i.w)
            .max()
            .unwrap_or(64)
            .max(64);
        let height = placed
            .iter()
            .map(|(i, _, y)| y + i.h)
            .max()
            .unwrap_or(64)
            .max(64);
        // Le jeu n'affiche que des images de skin aux tailles qu'il connaît (64 × 64, 128 × 128,
        // 256 × 256…) : une image de 64 × 128 ou 192 × 128 est ignorée chez le joueur lui-même.
        // L'image est donc carrée, côté puissance de deux.
        let side = width.max(height).next_power_of_two();
        let (width, height) = (side, side);
        let px = side * scale;
        let mut data = vec![0u8; px * px * 4];
        let mut paste = |rgba: &[u8], w: usize, h: usize, at: (usize, usize), zoom: usize| {
            for line in 0..h * zoom {
                for col in 0..w * zoom {
                    let from = ((line / zoom) * w + col / zoom) * 4;
                    let to = ((at.1 * scale + line) * px + at.0 * scale + col) * 4;
                    data[to..to + 4].copy_from_slice(&rgba[from..from + 4]);
                }
            }
        };
        paste(&self.data, 64 * scale, 64 * scale, (0, 0), 1);
        for (image, x, y) in &placed {
            paste(&image.rgba, image.w, image.h, (*x, *y), scale);
        }
        // Nom de forme propre à cet assemblage : le jeu garde en mémoire une forme par nom, et
        // un nouvel assemblage sous le même nom ne s'affichait pas chez le joueur lui-même
        // avant qu'il se reconnecte
        let mut seed = data.clone();
        seed.extend_from_slice(Value::Arr(bones.clone()).to_json().as_bytes());
        let mark = mark(&seed);
        let name = format!("geometry.basalt.parts.{mark}");
        let description = Value::Obj(vec![
            ("identifier".into(), Value::Str(name.clone())),
            ("texture_width".into(), Value::Num(width as f64)),
            ("texture_height".into(), Value::Num(height as f64)),
            ("visible_bounds_width".into(), Value::Num(4.0)),
            ("visible_bounds_height".into(), Value::Num(4.0)),
            (
                "visible_bounds_offset".into(),
                Value::Arr(vec![Value::Num(0.0), Value::Num(1.0), Value::Num(0.0)]),
            ),
        ]);
        let geometry = Value::Obj(vec![
            ("format_version".into(), Value::Str("1.12.0".into())),
            (
                "minecraft:geometry".into(),
                Value::Arr(vec![Value::Obj(vec![
                    ("description".into(), description),
                    ("bones".into(), Value::Arr(bones)),
                ])]),
            ),
        ])
        .to_json()
        .into_bytes();
        if geometry.len() > MAX_GEOMETRY {
            return Err("trop de pièces : la forme obtenue est trop lourde".into());
        }
        Ok(Skin {
            id: format!("basalt.{mark}"),
            patch: format!(r#"{{"geometry":{{"default":"{name}"}}}}"#).into_bytes(),
            width: px as u32,
            height: px as u32,
            data,
            geometry,
            engine_version: b"1.14.0".to_vec(),
            animation_data: Vec::new(),
            animations: Vec::new(),
            premium: false,
            profile_hash: String::new(),
            forced: true,
            ..self.clone()
        })
    }

    /// Place occupée en mémoire, à peu près.
    pub fn size(&self) -> usize {
        self.data.len()
            + self.cape.len()
            + self.geometry.len()
            + self.patch.len()
            + self.animation_data.len()
            + self.animations.iter().map(|a| a.image.len()).sum::<usize>()
    }
}

/// Un cube dont les coordonnées d'image sont décalées : `uv` est soit un coin `[u, v]`, soit
/// une table par face (`{"north": {"uv": [u, v], …}, …}`).
fn shifted(cube: &Value, dx: f64, dy: f64) -> Value {
    let moved = |uv: &Value| match uv.as_arr() {
        Some([u, v]) => Value::Arr(vec![
            Value::Num(u.as_f64().unwrap_or(0.0) + dx),
            Value::Num(v.as_f64().unwrap_or(0.0) + dy),
        ]),
        _ => uv.clone(),
    };
    let Value::Obj(fields) = cube else {
        return cube.clone();
    };
    Value::Obj(
        fields
            .iter()
            .map(|(key, value)| match (key.as_str(), value) {
                ("uv", Value::Arr(_)) => (key.clone(), moved(value)),
                ("uv", Value::Obj(faces)) => (
                    key.clone(),
                    Value::Obj(
                        faces
                            .iter()
                            .map(|(face, f)| match f {
                                Value::Obj(inner) => (
                                    face.clone(),
                                    Value::Obj(
                                        inner
                                            .iter()
                                            .map(|(k, v)| {
                                                if k == "uv" {
                                                    (k.clone(), moved(v))
                                                } else {
                                                    (k.clone(), v.clone())
                                                }
                                            })
                                            .collect(),
                                    ),
                                ),
                                _ => (face.clone(), f.clone()),
                            })
                            .collect(),
                    ),
                ),
                _ => (key.clone(), value.clone()),
            })
            .collect(),
    )
}

/// Les os du personnage ordinaire, bras larges ou fins, pour une image de 64 × 64 points :
/// mêmes noms que ceux du jeu, que ses animations cherchent (`head`, `body`, `leftArm`…), et
/// la seconde couche (`hat`, `jacket`, manches, jambes de pantalon).
fn humanoid_bones(slim: bool) -> Vec<Value> {
    let (arm, top, shoulder, right) = if slim {
        (3, 11.5, 21.5, -7.0)
    } else {
        (4, 12.0, 22.0, -8.0)
    };
    let text = format!(
        r#"[
{{"name":"root","pivot":[0,0,0]}},
{{"name":"waist","parent":"root","pivot":[0,12,0]}},
{{"name":"body","parent":"waist","pivot":[0,24,0],"cubes":[{{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}}]}},
{{"name":"jacket","parent":"body","pivot":[0,24,0],"cubes":[{{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,32],"inflate":0.25}}]}},
{{"name":"head","parent":"body","pivot":[0,24,0],"cubes":[{{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]}}]}},
{{"name":"hat","parent":"head","pivot":[0,24,0],"cubes":[{{"origin":[-4,24,-4],"size":[8,8,8],"uv":[32,0],"inflate":0.5}}]}},
{{"name":"cape","parent":"body","pivot":[0,24,3]}},
{{"name":"leftArm","parent":"body","pivot":[5,{shoulder},0],"cubes":[{{"origin":[4,{top},-2],"size":[{arm},12,4],"uv":[32,48]}}]}},
{{"name":"leftSleeve","parent":"leftArm","pivot":[5,{shoulder},0],"cubes":[{{"origin":[4,{top},-2],"size":[{arm},12,4],"uv":[48,48],"inflate":0.25}}]}},
{{"name":"leftItem","parent":"leftArm","pivot":[6,15,1]}},
{{"name":"rightArm","parent":"body","pivot":[-5,{shoulder},0],"cubes":[{{"origin":[{right},{top},-2],"size":[{arm},12,4],"uv":[40,16]}}]}},
{{"name":"rightSleeve","parent":"rightArm","pivot":[-5,{shoulder},0],"cubes":[{{"origin":[{right},{top},-2],"size":[{arm},12,4],"uv":[40,32],"inflate":0.25}}]}},
{{"name":"rightItem","parent":"rightArm","pivot":[-6,15,1]}},
{{"name":"leftLeg","parent":"root","pivot":[1.9,12,0],"cubes":[{{"origin":[-0.1,0,-2],"size":[4,12,4],"uv":[16,48]}}]}},
{{"name":"leftPants","parent":"leftLeg","pivot":[1.9,12,0],"cubes":[{{"origin":[-0.1,0,-2],"size":[4,12,4],"uv":[0,48],"inflate":0.25}}]}},
{{"name":"rightLeg","parent":"root","pivot":[-1.9,12,0],"cubes":[{{"origin":[-3.9,0,-2],"size":[4,12,4],"uv":[0,16]}}]}},
{{"name":"rightPants","parent":"rightLeg","pivot":[-1.9,12,0],"cubes":[{{"origin":[-3.9,0,-2],"size":[4,12,4],"uv":[0,32],"inflate":0.25}}]}}
]"#
    );
    match json::parse(&text) {
        Ok(Value::Arr(bones)) => bones,
        _ => Vec::new(),
    }
}

/// Lit une image PNG d'un plugin (512 × 512 points au plus).
fn read_image(file: &str) -> Result<crate::utils::image::Image, String> {
    match std::fs::metadata(file) {
        Ok(m) if m.len() > 2 * 1024 * 1024 => {
            return Err(format!("{file} : fichier trop lourd (2 Mo au plus)"))
        }
        Ok(_) => {}
        Err(_) => return Err(format!("{file} : fichier introuvable")),
    }
    let data = std::fs::read(file).map_err(|e| format!("{file} : {e}"))?;
    let image = crate::utils::image::decode(&data)
        .ok_or_else(|| format!("{file} : image illisible (PNG 8 bits attendu)"))?;
    if image.w == 0 || image.h == 0 || image.w > 512 || image.h > 512 {
        return Err(format!(
            "{file} : {} × {} points (512 × 512 au plus)",
            image.w, image.h
        ));
    }
    Ok(image)
}

/// Où ranger les images des pièces, à côté de l'image 64 × 64 du skin (en haut à gauche).
///
/// Le jeu n'accepte qu'une image de skin carrée (64, 128, 256…), et pas toujours 256 × 256 pour
/// un skin ordinaire : on essaie donc d'abord de tout faire tenir dans 128 × 128, en serrant les
/// images (les plus hautes d'abord, chacune au plus haut puis au plus à gauche possible). Si
/// ça ne tient pas, rangement en lignes de 256 de large, comme avant (512 de haut au plus).
fn place_parts(sizes: &[(usize, usize)]) -> Option<Vec<(usize, usize)>> {
    let skin = (0usize, 0usize, 64usize, 64usize);
    let overlaps = |a: &(usize, usize, usize, usize), b: &(usize, usize, usize, usize)| {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    };
    let tight = || -> Option<Vec<(usize, usize)>> {
        let mut order: Vec<usize> = (0..sizes.len()).collect();
        order.sort_by_key(|&i| {
            (
                std::cmp::Reverse(sizes[i].1),
                std::cmp::Reverse(sizes[i].0),
                i,
            )
        });
        let mut taken = vec![skin];
        let mut spots = vec![(0, 0); sizes.len()];
        for i in order {
            let (w, h) = sizes[i];
            if w > 128 || h > 128 {
                return None;
            }
            let spot = (0..=128 - h).find_map(|y| {
                (0..=128 - w)
                    .find(|&x| !taken.iter().any(|t| overlaps(t, &(x, y, w, h))))
                    .map(|x| (x, y))
            })?;
            taken.push((spot.0, spot.1, w, h));
            spots[i] = spot;
        }
        Some(spots)
    };
    if let Some(spots) = tight() {
        return Some(spots);
    }
    let mut spots = Vec::with_capacity(sizes.len());
    let (mut x, mut y, mut row) = (64usize, 0usize, 64usize);
    for &(w, h) in sizes {
        if x + w > 256 {
            x = 0;
            y += row;
            row = 0;
        }
        if y + h > 512 {
            return None;
        }
        spots.push((x, y));
        row = row.max(h);
        x += w;
    }
    Some(spots)
}

/// Courte empreinte d'un contenu, pour les identifiants.
fn mark(data: &[u8]) -> String {
    crate::crypto::sha256(data)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Nom de la première forme d'un fichier de géométrie : « geometry.… ». Les deux écritures du
/// jeu sont lues : la récente (`minecraft:geometry`) et l'ancienne (le nom en clé).
fn geometry_name(data: &[u8]) -> Option<String> {
    let doc = json::parse(std::str::from_utf8(data).ok()?).ok()?;
    let fine = |s: &str| {
        s.starts_with("geometry.")
            && s.len() <= 128
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c))
    };
    if let Some(name) = doc
        .get("minecraft:geometry")
        .and_then(|g| g.as_arr())
        .and_then(|a| a.first())
        .and_then(|g| g.get("description"))
        .and_then(|d| d.get("identifier"))
        .and_then(|i| i.as_str())
    {
        return fine(name).then(|| name.to_string());
    }
    match &doc {
        // (« geometry.nom:geometry.parent » : seul le nom compte)
        Value::Obj(fields) => fields
            .iter()
            .map(|(k, _)| k.split(':').next().unwrap_or(""))
            .find(|k| fine(k))
            .map(|k| k.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::base64_encode;

    #[test]
    fn a_plugin_skin_is_read_from_its_files() {
        let dir = std::env::temp_dir().join(format!("basalt-skin-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let at = |n: &str| dir.join(n).to_string_lossy().to_string();
        let png = |w: usize, h: usize, v: u8| {
            crate::utils::image::to_png(&crate::utils::image::Image {
                w,
                h,
                rgba: vec![v; w * h * 4],
            })
        };
        std::fs::write(at("roi.png"), png(64, 64, 7)).unwrap();
        std::fs::write(at("large.png"), png(32, 32, 7)).unwrap();
        std::fs::write(at("aile.png"), png(32, 32, 9)).unwrap();
        std::fs::write(at("aile.geo.json"), br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.aile","texture_width":32,"texture_height":32},"bones":[]}]}"#).unwrap();
        std::fs::write(at("cape.png"), png(64, 32, 3)).unwrap();
        let base = Skin::standard();
        let roi = base.with_files(&at("roi"), true).unwrap();
        assert_eq!(
            (roi.width, roi.height, roi.data.len(), roi.wide_arms),
            (64, 64, 64 * 64 * 4, false)
        );
        assert!(std::str::from_utf8(&roi.patch)
            .unwrap()
            .contains("geometry.humanoid.customSlim"));
        assert_ne!(roi.id, base.id);
        // Sans forme, seules les tailles ordinaires passent ; avec une forme, l'image est libre
        assert!(base.with_files(&at("large"), false).is_err());
        assert!(base.with_files(&at("absent"), false).is_err());
        let aile = base.with_files(&at("aile"), false).unwrap();
        assert!(std::str::from_utf8(&aile.patch)
            .unwrap()
            .contains("\"geometry.aile\""));
        assert!(aile.geometry.starts_with(b"{\"format_version\""));
        // La cape s'ajoute sans toucher à l'image, et change l'identifiant
        let caped = roi.with_cape(&at("cape")).unwrap();
        assert_eq!(
            (caped.cape_width, caped.cape_height, caped.cape.len()),
            (64, 32, 64 * 32 * 4)
        );
        assert_eq!(caped.data, roi.data);
        // (annoncée « cape sur skin classique » : sinon le jeu ne la montre pas)
        assert!(caped.cape_on_classic);
        let persona = Skin {
            persona: true,
            ..roi.clone()
        }
        .with_cape(&at("cape"))
        .unwrap();
        assert!(
            !persona.persona,
            "une cape sur un skin persona ne s'affiche pas"
        );
        assert_ne!(caped.id, roi.id);
        assert!(roi.with_cape(&at("roi")).is_err());
        assert_eq!(
            geometry_name(br#"{"geometry.vieux:geometry.humanoid":{}}"#).as_deref(),
            Some("geometry.vieux")
        );
        // Pièces : l'image s'agrandit, le skin reste en haut à gauche, les os de la pièce
        // suivent ceux du personnage, renommés, leurs coordonnées d'image décalées
        std::fs::write(at("chapeau.png"), png(32, 16, 0x44)).unwrap();
        std::fs::write(
            at("chapeau.geo.json"),
            br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.chapeau","texture_width":32,"texture_height":16},"bones":[
                {"name":"head","pivot":[0,24,0]},
                {"name":"bord","parent":"head","pivot":[0,32,0],"cubes":[{"origin":[-5,32,-5],"size":[10,1,10],"uv":[0,0]}]},
                {"name":"pointe","parent":"bord","pivot":[0,33,0],"cubes":[{"origin":[-2,33,-2],"size":[4,4,4],"uv":{"north":{"uv":[8,4],"uv_size":[4,4]}}}]}]}]}"#,
        )
        .unwrap();
        let hat = roi.with_parts(&[at("chapeau"), at("chapeau")]).unwrap();
        assert_eq!(
            (hat.width, hat.height),
            (128, 128),
            "image carrée, d'une taille que le jeu affiche"
        );
        assert_eq!(hat.data.len(), 128 * 128 * 4);
        assert_eq!(hat.data[..64 * 4], roi.data[..64 * 4]);
        assert_eq!(
            hat.data[64 * 4],
            0x44,
            "la première pièce est à droite du skin"
        );
        assert_eq!(
            hat.data[(15 * 128 + 96 + 31) * 4 + 3],
            0x44,
            "la seconde pièce est rangée à côté de la première"
        );
        assert_eq!(
            hat.data[(16 * 128 + 64) * 4 + 3],
            0,
            "le reste est transparent"
        );
        // Skin HD (128 × 128) : même rangement, image tracée deux fois plus fine
        let hd = Skin {
            width: 128,
            height: 128,
            data: vec![0x22; 128 * 128 * 4],
            ..roi.clone()
        };
        assert!(hd.takes_parts());
        let hd_hat = hd.with_parts(&[at("chapeau")]).unwrap();
        assert_eq!((hd_hat.width, hd_hat.height), (256, 256));
        assert_eq!(
            hd_hat.data[(127 * 256 + 127) * 4],
            0x22,
            "le skin HD est gardé tel quel"
        );
        assert_eq!(
            hd_hat.data[(31 * 256 + 128 + 63) * 4],
            0x44,
            "la pièce est agrandie"
        );
        // Pièces HD (128 × 128) : trois tiennent dans 256 × 256
        std::fs::write(at("grande.png"), png(128, 128, 0x55)).unwrap();
        std::fs::write(
            at("grande.geo.json"),
            br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.grande","texture_width":128,"texture_height":128},"bones":[{"name":"g","parent":"head","pivot":[0,24,0],"cubes":[{"origin":[0,32,0],"size":[1,1,0],"uv":{"north":{"uv":[0,0],"uv_size":[4,4]}}}]}]}]}"#,
        )
        .unwrap();
        let big = roi
            .with_parts(&[at("grande"), at("grande"), at("grande")])
            .unwrap();
        assert_eq!((big.width, big.height), (256, 256));
        // Quatre petites pièces tiennent dans 128 × 128 (le jeu refuse souvent 256 × 256 pour
        // un skin ordinaire) ; quatre pièces de 64 × 64 n'y tiennent pas
        std::fs::write(at("moyenne.png"), png(64, 64, 0x66)).unwrap();
        std::fs::write(
            at("moyenne.geo.json"),
            br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.moyenne","texture_width":64,"texture_height":64},"bones":[{"name":"m","parent":"body","pivot":[0,24,0],"cubes":[{"origin":[0,20,2],"size":[1,1,0],"uv":{"north":{"uv":[0,0],"uv_size":[4,4]}}}]}]}]}"#,
        )
        .unwrap();
        let four = roi
            .with_parts(&[at("chapeau"), at("chapeau"), at("chapeau"), at("moyenne")])
            .unwrap();
        assert_eq!((four.width, four.height), (128, 128));
        let crowded = roi
            .with_parts(&[at("moyenne"), at("moyenne"), at("moyenne"), at("moyenne")])
            .unwrap();
        assert_eq!((crowded.width, crowded.height), (256, 256));
        assert!(Skin {
            width: 64,
            height: 32,
            ..roi.clone()
        }
        .parts_refusal()
        .unwrap()
        .contains("64 × 32"));
        let shape = json::parse(std::str::from_utf8(&hat.geometry).unwrap()).unwrap();
        let bones = shape.get("minecraft:geometry").unwrap().as_arr().unwrap()[0]
            .get("bones")
            .unwrap()
            .as_arr()
            .unwrap()
            .to_vec();
        let bone = |name: &str| {
            bones
                .iter()
                .find(|b| b.get("name").and_then(|n| n.as_str()) == Some(name))
                .cloned()
                .unwrap_or_else(|| panic!("os {name} absent"))
        };
        assert_eq!(
            bones
                .iter()
                .filter(|b| b.get("name").and_then(|n| n.as_str()) == Some("head"))
                .count(),
            1,
            "le repère « head » de la pièce n'est pas repris"
        );
        assert_eq!(
            bone("leftArm").get("cubes").unwrap().as_arr().unwrap()[0]
                .get("size")
                .unwrap()
                .as_arr()
                .unwrap()[0],
            Value::Num(3.0),
            "bras fins"
        );
        assert_eq!(
            bone("p0_bord").get("parent").unwrap().as_str(),
            Some("head")
        );
        // L'os de la cape n'est pas tourné, comme dans geometry.humanoid.custom du jeu : la
        // cape du joueur (geometry.cape) porte déjà son demi-tour, et l'animation du jeu
        // (animation.player.cape) la soulève vers l'arrière. Tourné une 2e fois, l'os la
        // retournait vers l'intérieur du corps : la cape ne se voyait pas.
        assert!(bone("cape").get("rotation").is_none());
        assert_eq!(
            bone("p0_pointe").get("parent").unwrap().as_str(),
            Some("p0_bord")
        );
        assert_eq!(
            bone("p0_bord").get("cubes").unwrap().as_arr().unwrap()[0]
                .get("uv")
                .unwrap(),
            &Value::Arr(vec![Value::Num(64.0), Value::Num(0.0)])
        );
        assert_eq!(
            bone("p1_bord").get("cubes").unwrap().as_arr().unwrap()[0]
                .get("uv")
                .unwrap(),
            &Value::Arr(vec![Value::Num(96.0), Value::Num(0.0)])
        );
        assert_eq!(
            bone("p1_pointe").get("cubes").unwrap().as_arr().unwrap()[0]
                .get("uv")
                .unwrap()
                .get("north")
                .unwrap()
                .get("uv")
                .unwrap(),
            &Value::Arr(vec![Value::Num(104.0), Value::Num(4.0)])
        );
        assert!(std::str::from_utf8(&hat.patch)
            .unwrap()
            .contains("geometry.basalt.parts"));
        // Refus propres : skin persona, personnage sur mesure, pièce introuvable
        assert!(Skin {
            persona: true,
            ..roi.clone()
        }
        .with_parts(&[at("chapeau")])
        .is_err());
        assert!(aile.with_parts(&[at("chapeau")]).is_err());
        assert!(roi.with_parts(&[at("absente")]).is_err());
        assert!(roi.takes_parts() && !hat.takes_parts());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_persona_skin_gets_a_classic_stand_in() {
        use crate::utils::image::Image;
        let persona = Skin {
            persona: true,
            wide_arms: false,
            patch: br#"{"geometry":{"default":"geometry.persona_abc"}}"#.to_vec(),
            width: 256,
            height: 256,
            data: vec![1; 256 * 256 * 4],
            cape_width: 64,
            cape_height: 32,
            cape: vec![5; 64 * 32 * 4],
            cape_id: "minecon".into(),
            cape_on_classic: true,
            ..Skin::standard()
        };
        let image = Image {
            w: 64,
            h: 64,
            rgba: vec![9; 64 * 64 * 4],
        };
        let stand_in = persona.persona_stand_in(Some(image));
        assert!(!stand_in.persona && stand_in.forced && !stand_in.wide_arms);
        assert_eq!((stand_in.width, stand_in.height), (64, 64));
        assert_eq!(stand_in.data, vec![9; 64 * 64 * 4]);
        assert!(std::str::from_utf8(&stand_in.patch)
            .unwrap()
            .contains("geometry.humanoid.customSlim"));
        // Sa cape est gardée, et le skin accepte des pièces comme un skin classique
        assert_eq!(
            (stand_in.cape.len(), stand_in.cape_id.as_str()),
            (64 * 32 * 4, "minecon")
        );
        assert!(stand_in.cape_on_classic && stand_in.takes_parts());
        // Sans image utilisable : le personnage gris
        let odd = Image {
            w: 10,
            h: 10,
            rgba: vec![0; 400],
        };
        let grey = persona.persona_stand_in(Some(odd));
        assert_eq!(grey.data, Skin::standard().data);
        assert_eq!(persona.persona_stand_in(None).data, Skin::standard().data);
        assert!(!grey.persona && grey.forced);
    }

    fn b64(data: &[u8]) -> String {
        base64_encode(data, false, true)
    }

    fn client_data(width: u32, height: u32, points: usize) -> String {
        format!(
            r##"{{"ArmSize":"slim","CapeData":"","CapeId":"","CapeImageHeight":0,"CapeImageWidth":0,"PersonaSkin":false,"PremiumSkin":true,"ProfileHash":"abc=","SkinColor":"#ff7e5337","SkinData":"{}","SkinGeometryData":"{}","SkinGeometryDataEngineVersion":"{}","SkinId":"Standard_Custom","SkinImageHeight":{},"SkinImageWidth":{},"SkinResourcePatch":"{}"}}"##,
            b64(&vec![9u8; points * 4]),
            b64(b"{\"format_version\":\"1.14.0\"}"),
            b64(b"1.14.0"),
            height,
            width,
            b64(b"{\"geometry\":{\"default\":\"geometry.humanoid.customSlim\"}}")
        )
    }

    #[test]
    fn a_skin_is_read_from_the_login_data() {
        let doc = json::parse(&client_data(64, 64, 64 * 64)).unwrap();
        let skin = Skin::from_client_data(&doc).unwrap();
        assert_eq!((skin.width, skin.height, skin.data.len()), (64, 64, 16384));
        assert_eq!(skin.id, "Standard_Custom");
        assert!(!skin.wide_arms && skin.premium && !skin.persona);
        assert_eq!(skin.colour, 0xff7e5337);
        assert_eq!(skin.engine_version, b"1.14.0");
        assert_eq!(skin.profile_hash, "abc=");
        // Dans un jeton : en-tête, données, signature
        let jwt = format!(
            "e30.{}.sig",
            base64_encode(client_data(64, 32, 64 * 32).as_bytes(), true, false)
        );
        assert_eq!(Skin::from_client_jwt(&jwt).map(|s| s.height), Some(32));
    }

    #[test]
    fn animated_images_of_a_skin_are_kept() {
        // Visage qui cligne (3 images de 32 × 32 empilées), puis deux entrées incohérentes
        let base = client_data(64, 64, 64 * 64);
        let doc = format!(
            r#"{},"AnimatedImageData":[{{"Frames":3.0,"Image":"{}","ImageHeight":96,"ImageWidth":32,"Type":1,"AnimationExpression":1}},{{"Frames":2.0,"Image":"{}","ImageHeight":64,"ImageWidth":32,"Type":2,"AnimationExpression":0}},{{"Frames":1.0,"Image":"","ImageHeight":32,"ImageWidth":32,"Type":9,"AnimationExpression":0}}]}}"#,
            base.trim_end_matches('}'),
            b64(&vec![5u8; 32 * 96 * 4]),
            b64(&[1u8; 12]),
        );
        let skin = Skin::from_client_data(&json::parse(&doc).unwrap()).unwrap();
        assert_eq!(skin.animations.len(), 1, "seule l'entrée cohérente reste");
        let a = &skin.animations[0];
        assert_eq!((a.width, a.height, a.image.len()), (32, 96, 32 * 96 * 4));
        assert_eq!((a.kind, a.frames, a.expression), (1, 3.0, 1));
        assert!(skin.size() >= 64 * 64 * 4 + 32 * 96 * 4);
        // Un skin donné par un plugin ne garde pas les animations de celui du joueur
        let image = crate::utils::image::Image {
            w: 64,
            h: 64,
            rgba: vec![0; 64 * 64 * 4],
        };
        assert!(skin.with_image(image, false).unwrap().animations.is_empty());
    }

    #[test]
    fn inconsistent_or_oversized_skins_are_ignored() {
        // Image plus petite que la taille annoncée
        let doc = json::parse(&client_data(64, 64, 100)).unwrap();
        assert_eq!(Skin::from_client_data(&doc), None);
        // Dimensions nulles, données absentes, jeton illisible
        let doc = json::parse(&client_data(0, 0, 0)).unwrap();
        assert_eq!(Skin::from_client_data(&doc), None);
        assert_eq!(Skin::from_client_data(&json::parse("{}").unwrap()), None);
        assert_eq!(Skin::from_client_jwt("pas un jeton"), None);
        // Image démesurée (1024 × 1024)
        let doc = json::parse(&client_data(1024, 1024, 1024 * 1024)).unwrap();
        assert_eq!(Skin::from_client_data(&doc), None);
    }
}
