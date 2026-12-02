//! Apparence d'un joueur (skin), telle que son jeu l'annonce à la connexion.
//!
//! Le serveur la garde en mémoire pour la montrer aux autres joueurs. Tout est borné : un
//! skin incohérent ou démesuré est simplement ignoré (le joueur garde l'apparence par défaut).

use crate::json::{self, Value};

/// Taille maximale d'une image de skin ou de cape : 512 × 512 points.
const MAX_IMAGE: usize = 512 * 512 * 4;
/// Taille maximale de la description de la forme du personnage.
const MAX_GEOMETRY: usize = 512 * 1024;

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
    /// Bras larges (vrai) ou fins
    pub wide_arms: bool,
    /// Couleur de peau (AARRGGBB)
    pub colour: u32,
    pub premium: bool,
    pub persona: bool,
    pub cape_on_classic: bool,
    pub profile_hash: String,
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
        let text = |key: &str, max: usize| -> String { doc.get(key).and_then(|v| v.as_str()).filter(|s| s.len() <= max && !s.chars().any(|c| c.is_control())).unwrap_or("").to_string() };
        let blob = |key: &str, max: usize| -> Option<Vec<u8>> {
            match doc.get(key).and_then(|v| v.as_str()) {
                Some(s) if s.len() <= max * 4 / 3 + 8 => json::base64_decode(s).filter(|b| b.len() <= max),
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
        let (mut cape_width, mut cape_height) = (number("CapeImageWidth"), number("CapeImageHeight"));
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
        let colour = doc.get("SkinColor").and_then(|v| v.as_str()).and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()).unwrap_or(0);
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
            wide_arms: doc.get("ArmSize").and_then(|v| v.as_str()) != Some("slim"),
            colour,
            premium: flag("PremiumSkin"),
            persona: flag("PersonaSkin"),
            cape_on_classic: flag("CapeOnClassicSkin"),
            profile_hash: text("ProfileHash", 128),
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
            data: std::iter::repeat([0xb0u8, 0xb0, 0xb0, 0xff]).take(64 * 64).flatten().collect(),
            cape_width: 0,
            cape_height: 0,
            cape: Vec::new(),
            cape_id: String::new(),
            geometry: b"null\n".to_vec(),
            engine_version: b"1.14.0".to_vec(),
            animation_data: Vec::new(),
            wide_arms: true,
            colour: 0xffb0b0b0,
            premium: false,
            persona: false,
            cape_on_classic: false,
            profile_hash: String::new(),
        }
    }

    /// Skin donné par un plugin : l'image `<chemin>.png` et, s'il existe, la forme
    /// `<chemin>.geo.json`. Sans forme, c'est le personnage ordinaire (bras fins si `slim`) et
    /// l'image fait 64 × 32, 64 × 64 ou 128 × 128 points. La cape de `self` est gardée.
    pub fn with_files(&self, path: &str, slim: bool) -> Result<Skin, String> {
        let image = read_image(&format!("{path}.png"))?;
        let geometry = match std::fs::metadata(format!("{path}.geo.json")) {
            Ok(m) if m.len() as usize > MAX_GEOMETRY => return Err(format!("{path}.geo.json : forme trop lourde ({} Ko au plus)", MAX_GEOMETRY / 1024)),
            Ok(_) => Some(std::fs::read(format!("{path}.geo.json")).map_err(|e| format!("{path}.geo.json : {e}"))?),
            Err(_) => None,
        };
        let (patch, geometry, wide_arms) = match geometry {
            Some(g) => {
                let name = geometry_name(&g).ok_or_else(|| format!("{path}.geo.json : pas de forme « geometry.… » dans ce fichier"))?;
                (format!(r#"{{"geometry":{{"default":"{name}"}}}}"#).into_bytes(), g, !slim)
            }
            None => {
                if ![(64, 32), (64, 64), (128, 128)].contains(&(image.w, image.h)) {
                    return Err(format!("{path}.png : {} × {} points ; sans forme (.geo.json), un skin fait 64 × 32, 64 × 64 ou 128 × 128", image.w, image.h));
                }
                let name = if slim { "geometry.humanoid.customSlim" } else { "geometry.humanoid.custom" };
                (format!(r#"{{"geometry":{{"default":"{name}"}}}}"#).into_bytes(), b"null\n".to_vec(), !slim)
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
            wide_arms,
            premium: false,
            persona: false,
            profile_hash: String::new(),
            ..self.clone()
        })
    }

    /// Le même skin avec la cape `<chemin>.png` (64 × 32 points).
    pub fn with_cape(&self, path: &str) -> Result<Skin, String> {
        let image = read_image(&format!("{path}.png"))?;
        if (image.w, image.h) != (64, 32) {
            return Err(format!("{path}.png : {} × {} points ; une cape fait 64 × 32", image.w, image.h));
        }
        let mut seed = image.rgba.clone();
        seed.extend_from_slice(self.id.as_bytes());
        let mark = mark(&seed);
        // (l'identifiant du skin change aussi : le jeu reconnaît l'ensemble skin et cape par lui)
        let own = self.id.split(".cape-").next().unwrap_or("");
        Ok(Skin { id: format!("{own}.cape-{mark}"), cape_width: 64, cape_height: 32, cape: image.rgba, cape_id: format!("basalt.cape.{mark}"), ..self.clone() })
    }

    /// Place occupée en mémoire, à peu près.
    pub fn size(&self) -> usize {
        self.data.len() + self.cape.len() + self.geometry.len() + self.patch.len() + self.animation_data.len()
    }
}

/// Lit une image PNG d'un plugin (512 × 512 points au plus).
fn read_image(file: &str) -> Result<crate::utils::image::Image, String> {
    match std::fs::metadata(file) {
        Ok(m) if m.len() > 2 * 1024 * 1024 => return Err(format!("{file} : fichier trop lourd (2 Mo au plus)")),
        Ok(_) => {}
        Err(_) => return Err(format!("{file} : fichier introuvable")),
    }
    let data = std::fs::read(file).map_err(|e| format!("{file} : {e}"))?;
    let image = crate::utils::image::decode(&data).ok_or_else(|| format!("{file} : image illisible (PNG 8 bits attendu)"))?;
    if image.w == 0 || image.h == 0 || image.w > 512 || image.h > 512 {
        return Err(format!("{file} : {} × {} points (512 × 512 au plus)", image.w, image.h));
    }
    Ok(image)
}

/// Courte empreinte d'un contenu, pour les identifiants.
fn mark(data: &[u8]) -> String {
    crate::crypto::sha256(data)[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Nom de la première forme d'un fichier de géométrie : « geometry.… ». Les deux écritures du
/// jeu sont lues : la récente (`minecraft:geometry`) et l'ancienne (le nom en clé).
fn geometry_name(data: &[u8]) -> Option<String> {
    let doc = json::parse(std::str::from_utf8(data).ok()?).ok()?;
    let fine = |s: &str| s.starts_with("geometry.") && s.len() <= 128 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c));
    if let Some(name) = doc.get("minecraft:geometry").and_then(|g| g.as_arr()).and_then(|a| a.first()).and_then(|g| g.get("description")).and_then(|d| d.get("identifier")).and_then(|i| i.as_str()) {
        return fine(name).then(|| name.to_string());
    }
    match &doc {
        // (« geometry.nom:geometry.parent » : seul le nom compte)
        Value::Obj(fields) => fields.iter().map(|(k, _)| k.split(':').next().unwrap_or("")).find(|k| fine(k)).map(|k| k.to_string()),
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
        let png = |w: usize, h: usize, v: u8| crate::utils::image::to_png(&crate::utils::image::Image { w, h, rgba: vec![v; w * h * 4] });
        std::fs::write(at("roi.png"), png(64, 64, 7)).unwrap();
        std::fs::write(at("large.png"), png(32, 32, 7)).unwrap();
        std::fs::write(at("aile.png"), png(32, 32, 9)).unwrap();
        std::fs::write(at("aile.geo.json"), br#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.aile","texture_width":32,"texture_height":32},"bones":[]}]}"#).unwrap();
        std::fs::write(at("cape.png"), png(64, 32, 3)).unwrap();
        let base = Skin::standard();
        let roi = base.with_files(&at("roi"), true).unwrap();
        assert_eq!((roi.width, roi.height, roi.data.len(), roi.wide_arms), (64, 64, 64 * 64 * 4, false));
        assert!(std::str::from_utf8(&roi.patch).unwrap().contains("geometry.humanoid.customSlim"));
        assert_ne!(roi.id, base.id);
        // Sans forme, seules les tailles ordinaires passent ; avec une forme, l'image est libre
        assert!(base.with_files(&at("large"), false).is_err());
        assert!(base.with_files(&at("absent"), false).is_err());
        let aile = base.with_files(&at("aile"), false).unwrap();
        assert!(std::str::from_utf8(&aile.patch).unwrap().contains("\"geometry.aile\""));
        assert!(aile.geometry.starts_with(b"{\"format_version\""));
        // La cape s'ajoute sans toucher à l'image, et change l'identifiant
        let caped = roi.with_cape(&at("cape")).unwrap();
        assert_eq!((caped.cape_width, caped.cape_height, caped.cape.len()), (64, 32, 64 * 32 * 4));
        assert_eq!(caped.data, roi.data);
        assert_ne!(caped.id, roi.id);
        assert!(roi.with_cape(&at("roi")).is_err());
        assert_eq!(geometry_name(br#"{"geometry.vieux:geometry.humanoid":{}}"#).as_deref(), Some("geometry.vieux"));
        let _ = std::fs::remove_dir_all(&dir);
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
        let jwt = format!("e30.{}.sig", base64_encode(client_data(64, 32, 64 * 32).as_bytes(), true, false));
        assert_eq!(Skin::from_client_jwt(&jwt).map(|s| s.height), Some(32));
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
