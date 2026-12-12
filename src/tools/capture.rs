//! Capture des données du jeu auprès du serveur officiel de Mojang.
//!
//! Basalt se connecte comme un joueur à un serveur officiel (Bedrock Dedicated
//! Server) lancé sur la même machine, et enregistre ce que ce serveur envoie à
//! tout joueur qui entre : liste des objets, recettes, inventaire créatif, biomes,
//! entités. Ces paquets sont rangés par version du protocole dans `data/` ; Basalt
//! peut ensuite les renvoyer tels quels aux joueurs de la même version.
//!
//! Ce fichier contient la logique du dialogue, indépendante du réseau (et testée) ;
//! le transport est dans `capture_rak.rs` (RakNet : le serveur officiel refuse NetherNet à
//! un joueur sans compte Xbox).
//!
//! Le serveur officiel doit être réglé avec `online-mode=false` : le faux joueur
//! signe lui-même son identité, sans compte Xbox.

use std::path::{Path, PathBuf};

use crate::bedrock;
use crate::json::base64_encode;

/// Nom du fichier où est rangé le retrait d'un joueur de la liste.
pub const REMOVAL_FILE: &str = "player_list_remove";

/// Paquets à conserver : (identifiant, nom du fichier).
pub const WANTED: [(u32, &str); 16] = [
    (11, "start_game"),
    // Apparition d'un autre joueur : relevée pour connaître son format (jamais renvoyée telle
    // quelle). Elle n'arrive que si un second joueur est présent : voir le « témoin ».
    (12, "add_player"),
    // Liste des joueurs avec leur skin : relevée pour connaître son format. Elle contient le
    // skin du modèle de données : ce fichier reste sur la machine, il n'est jamais publié.
    (63, "player_list"),
    // Objet posé au sol : relevé pour connaître son format (il faut en faire tomber un pendant
    // la capture, voir les consignes affichées). Jamais renvoyé tel quel.
    (15, "add_item_actor"),
    // Créature (vache, commande summon pendant la capture) : relevée pour connaître son format
    // et ses données d'entité. Jamais renvoyée telle quelle.
    (13, "add_actor"),
    // Son d'une créature (cri de la vache invoquée) : relevé pour connaître son format
    (123, "level_sound_event"),
    // Téléportation du joueur (commande tp tapée dans la console du serveur officiel pendant
    // la capture) : relevée pour connaître le format du déplacement imposé par le serveur aux
    // jeux 1.26.60 et plus. Jamais renvoyée telle quelle.
    (19, "move_player"),
    (161, "correct_player_move"),
    // Liste des commandes : relevée pour connaître son format (elle n'est pas renvoyée telle quelle)
    (76, "available_commands"),
    (52, "crafting_data"),
    (119, "actor_identifiers"),
    (122, "biome_definitions"),
    (145, "creative_content"),
    (162, "item_registry"),
    (302, "trim_data"),
    // Formes des blocs (1.26.50 et plus), envoyées avant StartGame : renvoyées telles quelles
    (337, "voxel_shapes"),
];

/// Réponses du jeu 1.26.65 à l'échange des packs de ressources, relevées telles quelles.
const PACKS_DOWNLOADED: [u8; 21] = [
    0x02, 0x13, 0x64, 0x6f, 0x77, 0x6e, 0x6c, 0x6f, 0x61, 0x64, 0x69, 0x6e, 0x67, 0x66, 0x69, 0x6e,
    0x69, 0x73, 0x68, 0x65, 0x64,
];
const PACKS_STACK_DONE: [u8; 27] = [
    0x03, 0x19, 0x72, 0x65, 0x73, 0x6f, 0x75, 0x72, 0x63, 0x65, 0x70, 0x61, 0x63, 0x6b, 0x73, 0x74,
    0x61, 0x63, 0x6b, 0x66, 0x69, 0x6e, 0x69, 0x73, 0x68, 0x65, 0x64,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    /// En attente des réglages réseau
    Settings,
    /// Login envoyé, en attente de la réponse
    Login,
    /// Entrée en jeu : tout ce qui arrive est enregistré
    Recording,
    /// Le serveur a refusé ou fermé
    Failed,
}

pub struct Capture {
    pub protocol: i32,
    pub stage: Stage,
    compression: bool,
    login: Vec<u8>,
    /// Paquets reçus : (identifiant, contenu)
    pub records: Vec<(u32, Vec<u8>)>,
    /// Tout ce que le serveur envoie une fois en jeu (sauf le terrain), dans l'ordre : sert à
    /// relever un échange entier, comme la montée dans un bateau (voir `save`)
    pub sequence: Vec<(u32, Vec<u8>)>,
    /// Tout ce qui touche au terrain, dès l'entrée : (millisecondes depuis le premier,
    /// identifiant du paquet, contenu). Voir `chunk_report`.
    pub terrain: Vec<(u128, u32, Vec<u8>)>,
    terrain_start: Option<std::time::Instant>,
    /// Nombre de paquets reçus par numéro (jamais leur contenu)
    pub seen: std::collections::BTreeMap<u32, u32>,
    /// Raison donnée par le serveur en cas de refus
    pub refusal: Option<String>,
    /// Le serveur a envoyé le signal d'apparition : tout est arrivé
    pub complete: bool,
    /// Jeton de mise en place du chiffrement, à traiter par le transport
    pub handshake: Option<String>,
}

/// Découpe un lot du serveur officiel (qui peut contenir des centaines de paquets).
fn decode_all(
    d: &[u8],
    compression: bool,
    max: usize,
) -> Result<Vec<(u32, Vec<u8>)>, &'static str> {
    let owned;
    let data: &[u8] = if compression {
        match d.first() {
            Some(0xff) => &d[1..],
            Some(0x00) => {
                owned = crate::inflate::inflate(&d[1..], max)?;
                &owned
            }
            Some(_) => return Err("compression non gérée (mettez compression-algorithm=zlib dans le server.properties du serveur officiel)"),
            None => return Err("lot vide"),
        }
    } else {
        d
    };
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let len =
            bedrock::read_varu32(data, &mut pos).ok_or("longueur de paquet invalide")? as usize;
        let end = pos
            .checked_add(len)
            .filter(|e| *e <= data.len())
            .ok_or("paquet tronqué")?;
        let mut p = pos;
        let header =
            bedrock::read_varu32(&data[..end], &mut p).ok_or("en-tête de paquet invalide")?;
        out.push((header & 0x3ff, data[p..end].to_vec()));
        pos = end;
    }
    Ok(out)
}

/// Base64 pour les URL, sans remplissage.
fn b64url(data: &[u8]) -> String {
    base64_encode(data, true, false)
}

/// Description d'un modèle de données client, sans rien qui identifie le joueur : pour chaque
/// clé, son type, la taille de sa valeur (et celle du contenu décodé pour les champs en
/// base64), et la valeur seulement pour les réglages anodins (appareil, interface, géométrie).
pub fn describe_model(payload_b64: &str) -> Vec<(String, String)> {
    use crate::json::Value;
    const SHOWN: [&str; 22] = [
        "ArmSize",
        "CurrentInputMode",
        "DefaultInputMode",
        "DeviceOS",
        "GraphicsMode",
        "GuiScale",
        "MemoryTier",
        "PlatformType",
        "UIProfile",
        "SkinImageHeight",
        "SkinImageWidth",
        "CapeImageHeight",
        "CapeImageWidth",
        "MaxViewDistance",
        "LanguageCode",
        "GameVersion",
        "SkinColor",
        "CapeOnClassicSkin",
        "PremiumSkin",
        "PersonaSkin",
        "TrustedSkin",
        "OverrideSkin",
    ];
    // (contenu décodé montré : version du moteur, et nom de la géométrie)
    const DECODED: [&str; 2] = ["SkinGeometryDataEngineVersion", "SkinResourcePatch"];
    let Some(doc) = crate::json::base64_decode(payload_b64.trim())
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|j| crate::json::parse(&j).ok())
    else {
        return vec![("(modèle)".into(), "illisible".into())];
    };
    let Value::Obj(entries) = doc else {
        return vec![("(modèle)".into(), "pas un objet".into())];
    };
    let mut out = Vec::new();
    for (k, v) in entries {
        let text = match &v {
            Value::Null => "null".to_string(),
            Value::Bool(b) => format!("booléen {}", b),
            Value::Num(n) if SHOWN.contains(&k.as_str()) => format!("nombre {}", n),
            Value::Num(n) => format!(
                "nombre ({})",
                if n.fract() == 0.0 {
                    "entier"
                } else {
                    "décimal"
                }
            ),
            Value::Arr(a) => format!(
                "liste de {} élément(s){}",
                a.len(),
                a.first()
                    .map(|f| format!(
                        ", le premier : {}",
                        match f {
                            Value::Obj(o) => format!(
                                "objet [{}]",
                                o.iter()
                                    .map(|(k, _)| k.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                            Value::Str(_) => "texte".into(),
                            _ => "autre".into(),
                        }
                    ))
                    .unwrap_or_default()
            ),
            Value::Obj(o) => format!(
                "objet [{}]",
                o.iter()
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Str(s) if SHOWN.contains(&k.as_str()) => format!("texte « {} »", s),
            Value::Str(s) => {
                let decoded = crate::json::base64_decode(s);
                let mut t = format!("texte de {} caractères", s.chars().count());
                if let Some(d) = decoded.filter(|_| !s.is_empty() && s.len() % 4 == 0) {
                    t.push_str(&format!(", base64 de {} octets", d.len()));
                    if DECODED.contains(&k.as_str()) {
                        let inner = String::from_utf8_lossy(&d);
                        t.push_str(&format!(
                            " : {}",
                            inner
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(160)
                                .collect::<String>()
                        ));
                    }
                }
                t
            }
        };
        out.push((k, text));
    }
    out
}

/// Données client fabriquées, pour capturer sans le modèle d'un vrai jeu (sur une machine de
/// compilation, par exemple) : un joueur Windows au clavier, avec un skin uni de 64 × 64 et la
/// géométrie classique. Mêmes champs que ceux qu'envoie le jeu (d'après PocketMine, `ClientData`).
/// Renvoie le JSON en base64 pour les URL, comme la partie centrale du jeton du jeu.
pub fn synthetic_client_payload(game_version: &str, seed: u64) -> String {
    // Identifiants stables pour une même graine (le témoin en change, voir `vary_client_payload_with`)
    let hex = |n: u64, len: usize| {
        format!(
            "{:016x}{:016x}",
            n.wrapping_mul(0x9e37_79b9_7f4a_7c15),
            n ^ 0x5bd1_e995
        )
        .chars()
        .take(len)
        .collect::<String>()
    };
    let uuid = |n: u64| {
        let h = hex(n, 32);
        format!(
            "{}-{}-4{}-a{}-{}",
            &h[0..8],
            &h[8..12],
            &h[13..16],
            &h[17..20],
            &h[20..32]
        )
    };
    let std64 = |d: &[u8]| base64_encode(d, false, true);
    // Skin uni (gris clair, opaque)
    let skin: Vec<u8> = std::iter::repeat_n([0xb0u8, 0xb0, 0xb0, 0xff], 64 * 64)
        .flatten()
        .collect();
    let patch = std64(br#"{"geometry":{"default":"geometry.humanoid.custom"}}"#);
    // (mêmes clés que le jeu 1.26.65 sous Windows, relevées par `basalt capture --compare`)
    let profile: Vec<u8> = (0..32u64)
        .map(|i| {
            (seed
                .wrapping_mul(31)
                .wrapping_add(i)
                .wrapping_mul(0x9e37_79b9)
                >> 7) as u8
        })
        .collect();
    let json = format!(
        concat!(
            "{{",
            r##""AnimatedImageData":[],"ArmSize":"wide","CapeData":"","CapeId":"","CapeImageHeight":0,"CapeImageWidth":0,"CapeOnClassicSkin":false,"##,
            r##""ClientEditorConnectionIntent":0,"ClientIsEditorCapable":false,"ClientRandomId":{random},"CompatibleWithClientSideChunkGen":true,"##,
            r##""CurrentInputMode":1,"DefaultInputMode":1,"DeviceId":"{device}","DeviceModel":"Basalt Capture","DeviceOS":8,"##,
            r##""FilterProfanity":false,"GameVersion":"{version}","GraphicsMode":1,"GuiScale":0,"LanguageCode":"en_US","MaxViewDistance":32,"MemoryTier":2,"##,
            r##""OverrideSkin":false,"PersonaPieces":[],"PersonaSkin":false,"PieceTintColors":[],"PlatformOfflineId":"","PlatformOnlineId":"","PlatformType":0,"##,
            r##""PremiumSkin":false,"ProfileHash":"{profile}","SelfSignedId":"{selfid}","ServerAddress":"127.0.0.1:19132","##,
            r##""SkinAnimationData":"","SkinColor":"#b0b0b0","SkinData":"{skin}","SkinGeometryData":"{geometry}","SkinGeometryDataEngineVersion":"{engine}","##,
            r##""SkinId":"Basalt_Capture_{seed}.Custom","SkinImageHeight":64,"SkinImageWidth":64,"SkinResourcePatch":"{patch}","##,
            r##""ThirdPartyName":"BasaltCapture","TrustedSkin":true,"UIProfile":0"##,
            "}}"
        ),
        random = (seed.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 1) as i64,
        device = hex(seed, 32),
        version = game_version,
        profile = std64(&profile),
        selfid = uuid(seed ^ 0x1234),
        skin = std64(&skin),
        // (skin classique : pas de géométrie propre, celle du jeu nommée dans le patch)
        geometry = std64(b"null\n"),
        engine = std64(b"1.14.0"),
        seed = seed,
        patch = patch,
    );
    b64url(json.as_bytes())
}

/// Donne au témoin d'autres identifiants d'appareil que ceux du joueur de capture. Les deux
/// partent du même modèle (relevé auprès du vrai jeu) ; or le serveur officiel refuse un second
/// joueur portant les mêmes identifiants (« raison 44 », conflit d'identifiant).
/// `payload_b64` : données client en base64 ; renvoie la variante, ou l'original s'il est illisible.
pub fn vary_client_payload(payload_b64: &str) -> String {
    vary_client_payload_report(payload_b64).0
}

/// Comme `vary_client_payload`, avec en plus les noms des clés modifiées et la liste des noms
/// de clés du modèle (les noms seulement, jamais les valeurs) pour le journal de capture.
pub fn vary_client_payload_report(payload_b64: &str) -> (String, Vec<String>, Vec<String>) {
    vary_client_payload_with(payload_b64, true, 2)
}

/// `bump` : modifier les identifiants présents (pour le témoin). `serial` : numéro inscrit dans
/// l'identifiant d'installation (`SelfSignedId`) quand le modèle le laisse vide — deux joueurs
/// dont cet identifiant est vide sont pris pour la même installation du jeu.
pub fn vary_client_payload_with(
    payload_b64: &str,
    bump_ids: bool,
    serial: u8,
) -> (String, Vec<String>, Vec<String>) {
    let mut json =
        match crate::json::base64_decode(payload_b64).and_then(|b| String::from_utf8(b).ok()) {
            Some(j) => j,
            None => return (payload_b64.to_string(), Vec::new(), Vec::new()),
        };
    // Début de la valeur associée à une clé (espaces tolérés autour des deux-points)
    fn value_start(json: &str, key: &str) -> Option<usize> {
        let marker = format!("\"{}\"", key);
        let mut from = 0;
        while let Some(found) = json[from..].find(&marker) {
            let after = from + found + marker.len();
            let rest = json[after..].trim_start();
            if let Some(value) = rest.strip_prefix(':') {
                return Some(json.len() - value.trim_start().len());
            }
            from = after;
        }
        None
    }
    // Change le dernier caractère (chiffre ou lettre) de la valeur d'une clé. Faux si la clé
    // est absente ou sa valeur vide.
    fn bump(json: &mut String, key: &str) -> bool {
        let start = match value_start(json, key) {
            Some(s) => s,
            None => return false,
        };
        // Fin de la valeur : guillemet fermant pour un texte, sinon virgule ou accolade
        let end = if json[start..].starts_with('"') {
            match json[start + 1..].find('"') {
                Some(e) => start + 1 + e,
                None => return false,
            }
        } else {
            match json[start..].find([',', '}']) {
                Some(e) => start + e,
                None => return false,
            }
        };
        let at = match json[start..end]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_ascii_alphanumeric())
        {
            Some((i, _)) => start + i,
            None => return false,
        };
        let new = if json.as_bytes()[at] == b'7' {
            "3"
        } else {
            "7"
        };
        json.replace_range(at..at + 1, new);
        true
    }
    let mut changed = Vec::new();
    if bump_ids {
        for key in [
            "ClientRandomId",
            "SelfSignedId",
            "DeviceId",
            "PlayFabId",
            "PlatformOnlineId",
            "PlatformUserId",
            "PlatformOfflineId",
            "ThirdPartyName",
        ] {
            if bump(&mut json, key) {
                changed.push(key.to_string());
            }
        }
    }
    // Identifiant d'installation vide : on en inscrit un, propre à ce joueur
    if let Some(start) = value_start(&json, "SelfSignedId") {
        if json[start..].starts_with("\"\"") {
            json.replace_range(
                start..start + 2,
                &format!("\"b45a17c0-de00-4000-8000-0000000000{:02x}\"", serial),
            );
            changed.push("SelfSignedId (était vide)".to_string());
        }
    }
    // Noms des clés de premier niveau : un guillemet ouvrant précédé de « { » ou « , »
    let mut keys = Vec::new();
    let bytes = json.as_bytes();
    let (mut depth, mut i, mut expect_key) = (0i32, 0usize, false);
    while i < bytes.len() && keys.len() < 80 {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                expect_key = depth == 1 && bytes[i] == b'{';
            }
            b'}' | b']' => depth -= 1,
            b',' => expect_key = depth == 1,
            b'"' => {
                // saute le texte entier (les guillemets échappés restent à l'intérieur)
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] != b'"' {
                    j += if bytes[j] == b'\\' { 2 } else { 1 };
                }
                if expect_key && depth == 1 {
                    let name: String = json
                        .get(i + 1..j.min(json.len()))
                        .unwrap_or("")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .take(40)
                        .collect();
                    keys.push(name);
                }
                expect_key = false;
                i = j;
            }
            _ => {}
        }
        i += 1;
    }
    (b64url(json.as_bytes()), changed, keys)
}

/// Construit le paquet Login d'un joueur hors ligne. `client_payload` est la partie
/// centrale (base64url) des données client d'un vrai jeu, réutilisée telle quelle : elle
/// décrit un skin et un appareil valides. `sign` signe en ES384 (96 octets).
pub fn build_login(
    protocol: i32,
    name: &str,
    spki_b64: &str,
    client_payload: &str,
    sign: &dyn Fn(&[u8]) -> Vec<u8>,
    now: u64,
) -> Vec<u8> {
    build_login_as(
        protocol,
        name,
        spki_b64,
        client_payload,
        sign,
        now,
        ("", ""),
    )
}

/// Comme `build_login`, avec les identifiants de compte du jeton : (`mid`, `xid`). Deux joueurs
/// présents en même temps sur le serveur officiel doivent en porter de différents, sinon le
/// second est refusé (« raison 44 » : ce compte joue déjà ici).
pub fn build_login_as(
    protocol: i32,
    name: &str,
    spki_b64: &str,
    client_payload: &str,
    sign: &dyn Fn(&[u8]) -> Vec<u8>,
    now: u64,
    account: (&str, &str),
) -> Vec<u8> {
    // Uniquement des chiffres et des lettres : ces valeurs sont placées telles quelles dans le jeton
    let clean = |s: &str| {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(32)
            .collect::<String>()
    };
    let (mid, xid) = (clean(account.0), clean(account.1));
    let header = b64url(format!("{{\"alg\":\"ES384\",\"x5u\":\"{}\"}}", spki_b64).as_bytes());
    let jwt = |payload_b64: &str| -> String {
        let signing = format!("{}.{}", header, payload_b64);
        let signature = sign(signing.as_bytes());
        format!("{}.{}", signing, b64url(&signature))
    };
    // Identité signée par le joueur lui-même. Le témoin (second joueur de la capture) porte
    // un autre identifiant, sinon le serveur officiel le prendrait pour le même joueur.
    let uuid_end = if name == "BasaltCapture" { "10" } else { "11" };
    let identity = format!(
        "{{\"exp\":{},\"extraData\":{{\"XUID\":\"{}\",\"displayName\":\"{}\",\"identity\":\"3c1a4c2e-9d0b-4a6f-8f1e-5b7d2a9c4e{}\"}},\"identityPublicKey\":\"{}\",\"nbf\":{}}}",
        now + 86_400,
        xid,
        name,
        uuid_end,
        spki_b64,
        now.saturating_sub(60)
    );
    let chain = jwt(&b64url(identity.as_bytes()));
    let certificate = format!("{{\"chain\":[\"{}\"]}}", chain);
    // Depuis la 1.26.10, le serveur officiel lit l'identité dans un jeton « multijoueur » ;
    // hors ligne, le joueur le signe lui-même avec la clé annoncée dans `cpk`.
    let token_claims = format!(
        "{{\"aud\":\"api://auth-minecraft-services/multiplayer\",\"cpk\":\"{}\",\"exp\":{},\"iat\":{},\"ipt\":\"PlayFab\",\"iss\":\"self\",\"mid\":\"{}\",\"nbf\":{},\"tid\":\"20CA2\",\"xid\":\"{}\",\"xname\":\"{}\"}}",
        spki_b64,
        now + 86_400,
        now.saturating_sub(60),
        mid,
        now.saturating_sub(60),
        xid,
        name
    );
    let token = jwt(&b64url(token_claims.as_bytes()));
    let auth = format!(
        "{{\"AuthenticationType\":2,\"Certificate\":{},\"Token\":\"{}\"}}",
        crate::signaling::json_string(&certificate),
        token
    );
    let client = jwt(client_payload);

    let mut inner = Vec::with_capacity(auth.len() + client.len() + 8);
    inner.extend_from_slice(&(auth.len() as u32).to_le_bytes());
    inner.extend_from_slice(auth.as_bytes());
    inner.extend_from_slice(&(client.len() as u32).to_le_bytes());
    inner.extend_from_slice(client.as_bytes());
    let mut body = protocol.to_be_bytes().to_vec();
    bedrock::write_varu32(&mut body, inner.len() as u32);
    body.extend_from_slice(&inner);
    body
}

/// Réassemble un corps HTTP envoyé « par morceaux » (Transfer-Encoding: chunked) :
/// chaque morceau est précédé de sa taille en hexadécimal.
pub fn unchunk(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < body.len() {
        let line_end = match body[pos..].windows(2).position(|w| w == b"\r\n") {
            Some(i) => pos + i,
            None => break,
        };
        let line = String::from_utf8_lossy(&body[pos..line_end]);
        let size = match usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16) {
            Ok(s) => s,
            Err(_) => break,
        };
        let start = line_end + 2;
        if size == 0 || start + size > body.len() {
            break;
        }
        out.extend_from_slice(&body[start..start + size]);
        pos = start + size + 2;
    }
    out
}

/// Nom des raisons de déconnexion les plus utiles ici (liste du jeu, relevée de mémoire :
/// à prendre comme une indication).
fn disconnect_reason(code: i32) -> &'static str {
    match code {
        8 => "version différente",
        9 => "skin refusé",
        25 => "serveur plein",
        34 => "serveur trop ancien",
        35 => "jeu trop ancien",
        43 => "déjà connecté ailleurs",
        44 => "conflit d'identifiant avec un joueur déjà présent",
        45 => "non autorisé (liste blanche)",
        46 => "non authentifié",
        48 => "paquet inconnu",
        49 => "paquet inattendu",
        52 => "login sans requête",
        53 => "login sans certificat",
        54 => "login sans jeton",
        55..=70 => "login refusé (détail du jeton ou des données client)",
        _ => "raison non répertoriée",
    }
}

/// Numéros dans la table des objets du jeu (data/item_palette.json).
pub const GOAT_HORN: u16 = 642;
pub const ENDER_PEARL: u16 = 425;
/// Faux numéro de paquet d'un repère posé par l'outil dans la suite reçue.
const MARK: u32 = u32::MAX;

impl Capture {
    /// Capture qui démarre au réglage du réseau.
    pub fn new(protocol: i32, login: Vec<u8>) -> Capture {
        Capture {
            protocol,
            stage: Stage::Settings,
            compression: false,
            login,
            records: Vec::new(),
            sequence: Vec::new(),
            terrain: Vec::new(),
            terrain_start: None,
            seen: std::collections::BTreeMap::new(),
            refusal: None,
            complete: false,
            handshake: None,
        }
    }

    /// Lot contenant un paquet, sans l'octet 0xfe de tête (le transport l'ajoute au besoin).
    /// Une fois la compression négociée, un gros paquet (le login) part compressé.
    fn pack(&self, id: u32, body: &[u8]) -> Vec<u8> {
        bedrock::encode_packet(id, body, self.compression)[1..].to_vec()
    }

    /// « J'utilise l'objet tenu » : la demande d'un vrai jeu 1.26.65 soufflant dans une corne de
    /// chèvre tenue dans la première case, relevée telle quelle dans le journal de Basalt (seule
    /// la position du joueur est remplacée par celle où le serveur officiel l'a fait apparaître).
    /// Le serveur officiel y répond par le son de la corne et, s'il en envoie un, par le voile
    /// d'attente (paquet 142) dont on cherche la disposition.
    pub fn use_held_item(&self) -> Vec<u8> {
        self.use_item(GOAT_HORN)
    }

    /// La même demande pour un autre objet tenu dans la première case (`item` : son numéro
    /// dans la table des objets, deux octets, petit bout d'abord — 642 pour la corne donne
    /// bien les « 82 02 » relevés). La position est la dernière où le serveur a placé le joueur.
    pub fn use_item(&self, item: u16) -> Vec<u8> {
        let mut body = vec![
            0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00,
        ];
        // L'objet tel que le serveur le connaît dans la première case (quantité et numéro de
        // pile compris) : le serveur officiel refuse la demande, et renvoie tout l'inventaire,
        // si l'objet annoncé n'est pas exactement le sien (capture du 30/11). À défaut : son
        // numéro, un exemplaire, sans donnée.
        match self
            .first_slot()
            .filter(|d| d.len() >= 2 && d[..2] == item.to_le_bytes())
        {
            Some(known) => body.extend_from_slice(&known),
            None => {
                body.extend_from_slice(&item.to_le_bytes());
                body.extend_from_slice(&[
                    0x01, 0x00, 0x00, 0x00, 0x00, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ]);
            }
        }
        let at = self.position().unwrap_or((0.0, 0.0, 0.0));
        for v in [at.0, at.1, at.2] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        body.extend_from_slice(&[0u8; 15]); // point cliqué, bloc visé, prédiction
        self.pack(30, &body)
    }

    /// L'objet de la première case, octets tels quels, d'après le dernier inventaire complet
    /// reçu (paquet 49, fenêtre 0). Disposition relevée : numéro (2 octets), quantité (2),
    /// donnée, « porte un numéro de pile » puis ce numéro, bloc, longueur du reste et reste.
    pub fn first_slot(&self) -> Option<Vec<u8>> {
        let body = self
            .sequence
            .iter()
            .rev()
            .filter(|(i, _)| *i == 49)
            .map(|(_, b)| b)
            .find(|b| b.first() == Some(&0))?;
        let mut pos = 1;
        (bedrock::read_varu32(body, &mut pos)? >= 1).then_some(())?;
        let start = pos;
        pos += 4;
        bedrock::read_varu32(body, &mut pos)?;
        let numbered = *body.get(pos)?;
        pos += 1;
        if numbered != 0 {
            bedrock::read_vari32(body, &mut pos)?;
        }
        bedrock::read_vari32(body, &mut pos)?;
        let extra = bedrock::read_varu32(body, &mut pos)? as usize;
        body.get(start..pos + extra).map(|d| d.to_vec())
    }

    /// Le serveur a-t-il mis des perles de l'Ender dans l'inventaire du joueur de capture ?
    /// (un paquet d'inventaire, 49 ou 50, reçu en jeu, qui porte le numéro de la perle suivi
    /// d'une quantité plausible) Tant que non, lancer ne sert à rien : le serveur refuse et
    /// renvoie l'inventaire, vide.
    pub fn has_pearls(&self) -> bool {
        let id = ENDER_PEARL.to_le_bytes();
        self.sequence
            .iter()
            .filter(|(i, _)| *i == 49 || *i == 50)
            .any(|(_, b)| {
                b.windows(4).any(|w| {
                    w[0] == id[0] && w[1] == id[1] && (1..=64).contains(&w[2]) && w[3] == 0
                })
            })
    }

    /// Repère posé dans la suite des paquets reçus (« perle lancée ») : le rapport montre ce
    /// que le serveur a envoyé juste après.
    pub fn mark(&mut self, what: &str) {
        self.sequence.push((MARK, what.as_bytes().to_vec()));
    }

    /// Où le serveur a placé le joueur en dernier : son dernier déplacement imposé (paquet 19
    /// à son propre numéro, après une perle par exemple), sinon son point d'apparition.
    fn position(&self) -> Option<(f32, f32, f32)> {
        let start = self
            .records
            .iter()
            .find(|(i, _)| *i == 11)
            .map(|(_, b)| b)?;
        let mut pos = 0;
        bedrock::read_varu64(start, &mut pos)?;
        let me = bedrock::read_varu64(start, &mut pos)?;
        let moved = self
            .sequence
            .iter()
            .rev()
            .filter(|(id, _)| *id == 19)
            .find_map(|(_, b)| {
                let mut p = 0;
                let who = bedrock::read_varu64(b, &mut p)?;
                let f = |q: usize| {
                    b.get(q..q + 4)
                        .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                };
                (who == me).then_some(())?;
                Some((f(p)?, f(p + 4)?, f(p + 8)?))
            });
        moved.or_else(|| self.spawn_position())
    }

    /// Ce qu'on cherche dans la capture « perle et coup critique » : le voile d'attente (142),
    /// tous les gestes (44) autres que le bras levé, et ce que le serveur envoie dans les
    /// instants qui suivent chaque perle lancée (le voile passe peut-être par un autre paquet).
    pub fn pearl_report(&self) -> String {
        let hex = |b: &[u8]| {
            b.iter()
                .take(160)
                .map(|x| format!("{:02x}", x))
                .collect::<String>()
        };
        let mut text = String::from("# Perle de l'Ender et coup critique : voile d'attente (142), gestes (44), suites d'une perle lancée\n");
        let (mut after, mut swings, mut lines) = (0usize, 0usize, 0usize);
        for (n, (id, body)) in self.sequence.iter().enumerate() {
            if *id == MARK {
                text.push_str(&format!(
                    "{} --- {} ---\n",
                    n,
                    String::from_utf8_lossy(body)
                ));
                after = 40;
                continue;
            }
            let swing = *id == 44 && body.first() == Some(&1);
            swings += swing as usize;
            // (terrain et déplacements des autres : sans intérêt ici, et très nombreux)
            let noisy = matches!(*id, 58 | 121 | 18 | 40 | 111 | 13 | 14 | 39);
            let keep =
                *id == 142 || (*id == 44 && (!swing || swings <= 3)) || (after > 0 && !noisy);
            if after > 0 && !noisy {
                after -= 1;
            }
            if keep && lines < 600 {
                lines += 1;
                text.push_str(&format!(
                    "{} id={} len={} {}\n",
                    n,
                    id,
                    body.len(),
                    hex(body)
                ));
            }
        }
        for (what, id) in [("voile d'attente (142)", 142u32), ("geste (44)", 44)] {
            if !self.sequence.iter().any(|(i, _)| *i == id) {
                text.push_str(&format!("# aucun paquet reçu : {}\n", what));
            }
        }
        if !self.has_pearls() {
            text.push_str("# aucune perle reçue dans l'inventaire : le « give » n'est pas arrivé, rien n'a été lancé\n");
        }
        if !self
            .sequence
            .iter()
            .any(|(i, b)| *i == 44 && b.first() != Some(&1))
        {
            text.push_str(
                "# aucun geste autre que le bras levé : le coup critique n'a pas été vu\n",
            );
        }
        text
    }

    /// Position d'apparition lue dans le paquet de début de partie.
    fn spawn_position(&self) -> Option<(f32, f32, f32)> {
        let start = self
            .records
            .iter()
            .find(|(i, _)| *i == 11)
            .map(|(_, b)| b)?;
        let mut pos = 0;
        bedrock::read_varu64(start, &mut pos)?;
        bedrock::read_varu64(start, &mut pos)?;
        bedrock::read_vari32(start, &mut pos)?; // mode de jeu
        let f = |p: usize| {
            start
                .get(p..p + 4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        Some((f(pos)?, f(pos + 4)?, f(pos + 8)?))
    }

    /// Ce qu'on cherche dans cette capture, en clair et en peu de lignes : le voile d'attente
    /// (142), le son de la corne, et tout ce qui suit l'apparition d'un tatou (ses données
    /// d'entité, ses propriétés).
    pub fn focus_report(&self) -> String {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{:02x}", x)).collect::<String>();
        let has = |b: &[u8], word: &[u8]| b.windows(word.len()).any(|w| w == word);
        let mut text = String::from(
            "# Voile d'attente (142), son de la corne (123), tatou (13 puis 39, 165 et autres)\n",
        );
        let mut armadillo = false;
        let mut lines = 0;
        for (n, (id, body)) in self.sequence.iter().enumerate() {
            let born = *id == 13 && has(body, b"armadillo");
            armadillo |= born;
            let keep = *id == 142
                || (*id == 123 && has(body, b"horn"))
                || born
                || (armadillo && !matches!(*id, 13 | 18 | 40 | 111 | 123));
            if keep && lines < 400 {
                lines += 1;
                text.push_str(&format!(
                    "{} id={} len={} {}\n",
                    n,
                    id,
                    body.len(),
                    hex(body)
                ));
            }
        }
        // Propriétés d'entité annoncées à l'entrée en jeu (165) : sans elles, le jeu ne sait pas
        // lire l'état « déroulé » du tatou
        for (id, body) in self.records.iter().filter(|(id, _)| *id == 165) {
            text.push_str(&format!(
                "entree id={} len={} {}\n",
                id,
                body.len(),
                hex(body)
            ));
        }
        if !self.sequence.iter().any(|(id, _)| *id == 142) {
            text.push_str("# aucun paquet 142 reçu\n");
        }
        if !armadillo {
            text.push_str("# aucun tatou reçu\n");
        }
        text
    }

    /// Réponse à envoyer (chiffrée) une fois le chiffrement en place.
    pub fn handshake_reply(&self) -> Vec<u8> {
        self.pack(4, &[])
    }

    /// Premier message à envoyer une fois la liaison ouverte.
    pub fn hello(&self) -> Vec<u8> {
        self.pack(
            bedrock::ID_REQUEST_NETWORK_SETTINGS,
            &self.protocol.to_be_bytes(),
        )
    }

    /// Traite un message du serveur ; renvoie les messages à lui envoyer.
    pub fn on_message(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let packets = match decode_all(message, self.compression, 256 * 1024 * 1024) {
            Ok(p) => p,
            Err(why) => {
                self.refusal = Some(format!("message illisible : {}", why));
                self.stage = Stage::Failed;
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for (id, body) in packets {
            match (self.stage, id) {
                (Stage::Settings, bedrock::ID_NETWORK_SETTINGS) => {
                    let algorithm = body
                        .get(2..4)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .unwrap_or(0);
                    if algorithm != 0 && algorithm != 0xffff {
                        self.refusal = Some("le serveur officiel utilise une compression non gérée : mettez compression-algorithm=zlib dans son server.properties".into());
                        self.stage = Stage::Failed;
                        return out;
                    }
                    self.compression = true;
                    self.stage = Stage::Login;
                    out.push(self.pack(bedrock::ID_LOGIN, &self.login));
                }
                (_, bedrock::ID_DISCONNECT) => {
                    // raison (entier), « sans message » (booléen), puis le texte
                    let mut pos = 0;
                    let reason = bedrock::read_vari32(&body, &mut pos).unwrap_or(-1);
                    let text: String = body[pos.min(body.len())..]
                        .iter()
                        .filter(|b| (0x20..0x7f).contains(*b))
                        .map(|b| *b as char)
                        .collect();
                    self.refusal = Some(format!(
                        "déconnecté par le serveur officiel à l'étape {:?} : raison {} ({}) {}",
                        self.stage,
                        reason,
                        disconnect_reason(reason),
                        text
                    ));
                    self.stage = Stage::Failed;
                    return out;
                }
                (Stage::Login, 3) => {
                    // ServerToClientHandshake : une chaîne contenant le jeton
                    let mut pos = 0;
                    let len = bedrock::read_varu32(&body, &mut pos).unwrap_or(0) as usize;
                    let jwt = body
                        .get(pos..pos + len)
                        .map(|b| String::from_utf8_lossy(b).to_string());
                    self.handshake = jwt;
                    return out;
                }
                (Stage::Login, bedrock::ID_PLAY_STATUS) => {
                    let status = body
                        .get(..4)
                        .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                        .unwrap_or(-1);
                    if status != bedrock::STATUS_LOGIN_SUCCESS {
                        self.refusal = Some(format!(
                            "login refusé par le serveur officiel (code {})",
                            status
                        ));
                        self.stage = Stage::Failed;
                        return out;
                    }
                    self.stage = Stage::Recording;
                }
                (Stage::Recording, bedrock::ID_RESOURCE_PACKS_INFO) => {
                    out.push(self.pack(bedrock::ID_RESOURCE_PACK_RESPONSE, &PACKS_DOWNLOADED));
                }
                (Stage::Recording, bedrock::ID_RESOURCE_PACK_STACK) => {
                    out.push(self.pack(bedrock::ID_RESOURCE_PACK_RESPONSE, &PACKS_STACK_DONE));
                }
                (Stage::Recording, _) => {
                    if id == bedrock::ID_PLAY_STATUS && !self.complete {
                        self.complete = true;
                        // Comme le vrai jeu : « je suis apparu ». Le serveur officiel montre
                        // alors ce joueur aux autres.
                        let runtime_id =
                            self.records
                                .iter()
                                .find(|(i, _)| *i == 11)
                                .and_then(|(_, start)| {
                                    let mut pos = 0;
                                    bedrock::read_varu64(start, &mut pos)?; // identifiant unique (même longueur d'écriture)
                                    bedrock::read_varu64(start, &mut pos)
                                });
                        if let Some(runtime_id) = runtime_id {
                            let mut body = Vec::new();
                            let mut v = runtime_id;
                            loop {
                                let byte = (v & 0x7f) as u8;
                                v >>= 7;
                                if v == 0 {
                                    body.push(byte);
                                    break;
                                }
                                body.push(byte | 0x80);
                            }
                            out.push(self.pack(113, &body));
                        }
                    }
                    if id == 11 {
                        // Le serveur attend la distance d'affichage pour envoyer la suite
                        out.push(self.pack(69, &[16, 16]));
                    }
                    // Inventaire de tout ce qui arrive (numéros seulement), pour reconnaître le
                    // paquet produit par une commande tapée pendant la capture
                    *self.seen.entry(id).or_insert(0) += 1;
                    // Terrain : chunks (58), zone servie (121), distance accordée (70), sous-chunks
                    // (174), déplacement imposé (19, 161) et changement de dimension (61)
                    // (et ce qui entoure un changement de dimension : état du jeu 2, point
                    // d'apparition 43, réapparition 45)
                    if matches!(id, 58 | 121 | 70 | 174 | 19 | 161 | 61 | 2 | 43 | 45)
                        && self.terrain.len() < 20_000
                    {
                        let start = *self
                            .terrain_start
                            .get_or_insert_with(std::time::Instant::now);
                        self.terrain
                            .push((start.elapsed().as_millis(), id, body.clone()));
                    }
                    // (ni le terrain, ni l'heure, ni les gros paquets de données)
                    if self.complete
                        && !matches!(id, 58 | 10 | 121)
                        && body.len() <= 4000
                        && self.sequence.len() < 20_000
                    {
                        self.sequence.push((id, body.clone()));
                    }
                    // Les paquets recherchés sont toujours gardés ; les autres jusqu'à une limite
                    if self.records.len() < 4096
                        || id == 165
                        || WANTED.iter().any(|(w, _)| *w == id)
                    {
                        self.records.push((id, body));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Le paquet à garder pour un identifiant : le plus gros reçu (la liste des joueurs
    /// arrive en plusieurs fois, la plus complète est la plus instructive).
    fn pick(&self, id: u32) -> Option<&Vec<u8>> {
        self.records
            .iter()
            .filter(|(i, _)| *i == id)
            .map(|(_, b)| b)
            .max_by_key(|b| b.len())
    }

    /// Le retrait d'un joueur de la liste : le plus petit paquet « liste des joueurs » reçu,
    /// s'il est bien plus court qu'un ajout (qui porte un skin entier). Il n'arrive que si un
    /// autre joueur quitte pendant la capture : voir le « témoin ».
    fn list_removal(&self) -> Option<&Vec<u8>> {
        self.records
            .iter()
            .filter(|(i, b)| *i == 63 && b.len() < 512)
            .map(|(_, b)| b)
            .min_by_key(|b| b.len())
    }

    /// Paquets utiles trouvés : (nom, taille).
    pub fn found(&self) -> Vec<(&'static str, usize)> {
        let mut out: Vec<(&'static str, usize)> = WANTED
            .iter()
            .filter_map(|(id, name)| self.pick(*id).map(|b| (*name, b.len())))
            .collect();
        if let Some(b) = self.list_removal() {
            out.push((REMOVAL_FILE, b.len()));
        }
        out
    }

    /// Le terrain tel que le serveur officiel l'envoie, en clair : une ligne par paquet, avec
    /// l'instant, et pour un chunk sa position, son nombre de sous-chunks et sa taille. Les
    /// deux premiers chunks de chaque dimension sont écrits en entier (pour leur format), les
    /// autres en abrégé.
    pub fn chunk_report(&self) -> String {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{:02x}", x)).collect::<String>();
        let mut text = String::from(
            "# Terrain envoyé par le serveur officiel : instant (ms), paquet, détail\n",
        );
        let mut full: std::collections::HashMap<Option<i32>, u32> = Default::default();
        for (ms, id, body) in self.terrain.iter() {
            match *id {
                58 => {
                    let mut pos = 0;
                    let x = bedrock::read_vari32(body, &mut pos);
                    let z = bedrock::read_vari32(body, &mut pos);
                    let dim = bedrock::read_vari32(body, &mut pos);
                    let count = bedrock::read_varu32(body, &mut pos);
                    let head = hex(&body[..body.len().min(pos + 12)]);
                    let seen = full.entry(dim).or_insert(0);
                    let content = if *seen < 2 {
                        *seen += 1;
                        hex(body)
                    } else {
                        format!("{}…{}", head, hex(&body[body.len().saturating_sub(6)..]))
                    };
                    text.push_str(&format!(
                        "{} chunk x={:?} z={:?} dim={:?} sous-chunks={:?} taille={} {}\n",
                        ms,
                        x,
                        z,
                        dim,
                        count,
                        body.len(),
                        content
                    ));
                }
                121 => {
                    let mut pos = 0;
                    let x = bedrock::read_vari32(body, &mut pos);
                    let y = bedrock::read_vari32(body, &mut pos);
                    let z = bedrock::read_vari32(body, &mut pos);
                    let radius = bedrock::read_varu32(body, &mut pos);
                    text.push_str(&format!(
                        "{} zone centre=({:?}, {:?}, {:?}) rayon={:?} taille={} {}\n",
                        ms,
                        x,
                        y,
                        z,
                        radius,
                        body.len(),
                        hex(&body[..body.len().min(64)])
                    ));
                }
                _ => text.push_str(&format!(
                    "{} id={} taille={} {}\n",
                    ms,
                    id,
                    body.len(),
                    hex(&body[..body.len().min(96)])
                )),
            }
        }
        text
    }

    /// Range les paquets utiles dans `<dossier>/<protocole>/packets/`.
    pub fn save(&self, data_dir: &Path) -> std::io::Result<PathBuf> {
        let dir = data_dir.join(self.protocol.to_string()).join("packets");
        std::fs::create_dir_all(&dir)?;
        for (id, name) in WANTED.iter() {
            if let Some(body) = self.pick(*id) {
                std::fs::write(dir.join(format!("{}.bin", name)), body)?;
            }
        }
        if let Some(body) = self.list_removal() {
            std::fs::write(dir.join(format!("{}.bin", REMOVAL_FILE)), body)?;
        }
        // La suite des paquets reçus en jeu, en clair : un par ligne (numéro d'ordre, identifiant
        // du paquet, taille, contenu en hexadécimal). Reste dans logs/, jamais publié.
        let mut text =
            String::from("# Paquets reçus du serveur officiel une fois en jeu, dans l'ordre\n");
        for (n, (id, body)) in self.sequence.iter().enumerate() {
            let hex: String = body.iter().map(|b| format!("{:02x}", b)).collect();
            text.push_str(&format!("{} id={} len={} {}\n", n, id, body.len(), hex));
        }
        let _ = std::fs::create_dir_all("logs");
        std::fs::write("logs/capture-sequence.txt", text)?;
        std::fs::write("logs/capture-chunks.txt", self.chunk_report())?;
        std::fs::write("logs/capture-corne-tatou.txt", self.focus_report())?;
        std::fs::write("logs/capture-perle-critique.txt", self.pearl_report())?;
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_synthetic_client_data_is_valid_json_with_a_skin() {
        let b64 = synthetic_client_payload("1.26.65", 1);
        let json = String::from_utf8(crate::json::base64_decode(&b64).unwrap()).unwrap();
        let doc = crate::json::parse(&json).unwrap();
        assert_eq!(
            doc.get("GameVersion").and_then(|v| v.as_str()),
            Some("1.26.65")
        );
        let skin =
            crate::json::base64_decode(doc.get("SkinData").unwrap().as_str().unwrap()).unwrap();
        assert_eq!(skin.len(), 64 * 64 * 4);
        // Le témoin en tire d'autres identifiants, comme d'un vrai modèle
        let (_, changed, _) = vary_client_payload_with(&b64, true, 2);
        assert!(changed.iter().any(|k| k == "DeviceId"), "{:?}", changed);
        assert_ne!(
            synthetic_client_payload("1.26.65", 1),
            synthetic_client_payload("1.26.65", 2)
        );
    }

    #[test]
    fn the_witness_gets_other_device_identifiers() {
        let original = r#"{"ClientRandomId":-4521,"DeviceId":"abcdef07","GameVersion":"1.26.65","SelfSignedId":"3f2a-00c1","SkinData":"AAAA"}"#;
        let varied = vary_client_payload(&b64url(original.as_bytes()));
        let text = String::from_utf8(crate::json::base64_decode(&varied).unwrap()).unwrap();
        assert_eq!(
            text,
            r#"{"ClientRandomId":-4527,"DeviceId":"abcdef03","GameVersion":"1.26.65","SelfSignedId":"3f2a-00c7","SkinData":"AAAA"}"#
        );
        // Un modèle sans ces clés, ou illisible, est rendu tel quel
        let plain = b64url(br#"{"GameVersion":"1.26.65"}"#);
        assert_eq!(vary_client_payload(&plain), plain);
        assert_eq!(vary_client_payload("pas du base64 !"), "pas du base64 !");
        // Espaces autour des deux-points, valeur vide, et compte rendu sans aucune valeur
        let spaced = r#"{ "SelfSignedId" : "ab-12", "DeviceId":"", "SkinData":"x,\"y", "Nested":{"DeviceId":"zz"} }"#;
        let (varied, changed, keys) = vary_client_payload_report(&b64url(spaced.as_bytes()));
        let text = String::from_utf8(crate::json::base64_decode(&varied).unwrap()).unwrap();
        assert!(text.contains(r#""SelfSignedId" : "ab-17""#), "{}", text);
        assert_eq!(changed, vec!["SelfSignedId"]);
        // Identifiant d'installation vide : rempli, avec un numéro propre à chaque joueur
        let empty = b64url(br#"{"DeviceId":"d1","SelfSignedId":""}"#);
        let (one, changed, _) = vary_client_payload_with(&empty, false, 1);
        let text = String::from_utf8(crate::json::base64_decode(&one).unwrap()).unwrap();
        assert_eq!(
            text,
            r#"{"DeviceId":"d1","SelfSignedId":"b45a17c0-de00-4000-8000-000000000001"}"#
        );
        assert_eq!(changed, vec!["SelfSignedId (était vide)"]);
        assert_ne!(vary_client_payload_with(&empty, true, 2).0, one);
        assert_eq!(keys, vec!["SelfSignedId", "DeviceId", "SkinData", "Nested"]);
    }

    fn fake_sign(_: &[u8]) -> Vec<u8> {
        vec![7u8; 96]
    }

    #[test]
    fn login_is_readable_by_our_own_parser() {
        let payload = b64url(br#"{"GameVersion":"1.26.65","ThirdPartyName":"x"}"#);
        let body = build_login(
            2225,
            "BasaltCapture",
            "QUJD",
            &payload,
            &fake_sign,
            1_800_000_000,
        );
        let login = bedrock::parse_login(&body).unwrap();
        assert_eq!(login.protocol, 2225);
        assert_eq!(login.name, "BasaltCapture");
        assert_eq!(login.game_version, "1.26.65");
        assert_eq!(login.client_jwt.split('.').count(), 3);
    }

    fn server_batch(id: u32, body: &[u8], compression: bool) -> Vec<u8> {
        bedrock::encode_packet(id, body, compression)[1..].to_vec()
    }

    #[test]
    fn dialogue_reaches_recording_and_keeps_wanted_packets() {
        let mut c = Capture::new(2225, vec![1, 2, 3]);
        let hello = bedrock::decode_batch(&c.hello(), false, 1000).unwrap();
        assert_eq!(
            hello,
            vec![(
                bedrock::ID_REQUEST_NETWORK_SETTINGS,
                2225i32.to_be_bytes().to_vec()
            )]
        );
        // réglages réseau : seuil 1, compression zlib
        let out = c.on_message(&server_batch(
            bedrock::ID_NETWORK_SETTINGS,
            &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            false,
        ));
        assert_eq!(c.stage, Stage::Login);
        assert_eq!(
            bedrock::decode_batch(&out[0], true, 1000).unwrap()[0],
            (bedrock::ID_LOGIN, vec![1, 2, 3])
        );
        assert!(c
            .on_message(&server_batch(bedrock::ID_PLAY_STATUS, &[0, 0, 0, 0], true))
            .is_empty());
        assert_eq!(c.stage, Stage::Recording);
        let out = c.on_message(&server_batch(
            bedrock::ID_RESOURCE_PACKS_INFO,
            &[0; 22],
            true,
        ));
        assert_eq!(
            bedrock::decode_batch(&out[0], true, 1000).unwrap()[0].0,
            bedrock::ID_RESOURCE_PACK_RESPONSE
        );
        c.on_message(&server_batch(162, &[9, 9], true));
        c.on_message(&server_batch(52, &[1], true));
        c.on_message(&server_batch(58, &[0; 40], true));
        assert!(!c.complete);
        c.on_message(&server_batch(bedrock::ID_PLAY_STATUS, &[0, 0, 0, 3], true));
        assert!(c.complete);
        assert_eq!(c.found(), vec![("crafting_data", 1), ("item_registry", 2)]);
        let dir = std::env::temp_dir().join(format!("basalt-capture-test-{}", std::process::id()));
        let saved = c.save(&dir).unwrap();
        assert_eq!(
            std::fs::read(saved.join("item_registry.bin")).unwrap(),
            vec![9, 9]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_focus_report_keeps_the_cooldown_and_the_armadillo() {
        let mut c = Capture::new(2225, Vec::new());
        let mut start = vec![2, 2, 0];
        for v in [5.0f32, 70.0, -3.0] {
            start.extend_from_slice(&v.to_le_bytes());
        }
        c.records.push((11, start));
        c.sequence.push((142, vec![1, 2, 3]));
        c.records.push((165, vec![0xaa, 0xbb]));
        c.sequence.push((39, vec![9]));
        c.sequence.push((13, b"..minecraft:armadillo..".to_vec()));
        c.sequence.push((39, vec![7, 7]));
        c.sequence.push((18, vec![1]));
        let text = c.focus_report();
        assert!(text.contains("id=142 len=3 010203"), "{}", text);
        assert!(text.contains("entree id=165 len=2 aabb"), "{}", text);
        assert!(
            text.contains("id=39 len=2 0707") && !text.contains("id=39 len=1"),
            "{}",
            text
        );
        assert!(
            !text.contains("id=18") && !text.contains("aucun"),
            "{}",
            text
        );
        // La demande d'utilisation porte la position d'apparition, puis quinze octets nuls
        let sent = c.use_held_item();
        let packets = decode_all(&sent, false, 1 << 20).unwrap();
        assert_eq!(packets[0].0, 30);
        let body = &packets[0].1;
        assert_eq!(body.len(), 57);
        // (identique, hors position, à la demande relevée d'un vrai jeu)
        let real = "000002000200000000ff0000820201000000000a00000000000000000000";
        assert_eq!(
            body[..30]
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<String>(),
            real
        );
        assert_eq!(&body[30..34], &5.0f32.to_le_bytes());
        // La perle : même demande, son numéro à la place de celui de la corne
        let pearl = decode_all(&c.use_item(ENDER_PEARL), false, 1 << 20).unwrap();
        assert_eq!(pearl[0].1.len(), 57);
        assert_eq!(&pearl[0].1[12..14], &[0xa9, 0x01]);
        assert_eq!(pearl[0].1[14..30], body[14..30]);
        // Une fois l'inventaire reçu, la demande reprend la première case telle quelle
        // (inventaire relevé auprès du serveur officiel : 16 perles, pile numéro 3)
        let mut inventory = vec![
            0x00, 0x24, 0xa9, 0x01, 0x10, 0x00, 0x00, 0x01, 0x06, 0x00, 0x0a, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ];
        inventory.extend_from_slice(&[0u8; 35 * 8 + 10]);
        c.sequence.push((49, inventory.clone()));
        assert_eq!(c.first_slot().unwrap(), inventory[2..21].to_vec());
        let exact = decode_all(&c.use_item(ENDER_PEARL), false, 1 << 20).unwrap();
        assert_eq!(exact[0].1[12..31], inventory[2..21]);
        assert_eq!(exact[0].1.len(), 12 + 19 + 12 + 15);
        // (une case qui porte autre chose n'est pas reprise)
        assert_eq!(
            decode_all(&c.use_item(GOAT_HORN), false, 1 << 20).unwrap()[0]
                .1
                .len(),
            57
        );
    }

    #[test]
    fn the_pearl_report_keeps_what_follows_a_throw() {
        let mut c = Capture::new(2225, Vec::new());
        c.sequence.push((44, vec![1, 5, 0, 0, 0, 0, 0]));
        c.sequence.push((58, vec![9; 4]));
        c.mark("perle lancée");
        c.sequence.push((58, vec![9; 4]));
        c.sequence.push((142, vec![1, 2, 3]));
        c.sequence.push((123, vec![7, 7]));
        c.sequence.push((44, vec![4, 5, 0, 0, 0, 0, 0]));
        let text = c.pearl_report();
        assert!(
            text.contains("--- perle lancée ---")
                && text.contains("id=142 len=3 010203")
                && text.contains("id=123 len=2 0707"),
            "{}",
            text
        );
        assert!(
            text.contains("id=44 len=7 04050000000000")
                && !text.contains("id=58")
                && !text.contains("aucun paquet")
                && !text.contains("aucun geste"),
            "{}",
            text
        );
        assert!(text.contains("aucune perle reçue"), "{}", text);
        assert!(Capture::new(2225, Vec::new())
            .pearl_report()
            .contains("le coup critique n'a pas été vu"));
        // Les perles ne comptent qu'une fois données : un inventaire vide n'en contient pas
        assert!(!c.has_pearls());
        c.sequence.push((49, vec![0; 300]));
        assert!(!c.has_pearls());
        c.sequence.push((
            50,
            vec![0x00, 0x00, 0x00, 0xa9, 0x01, 0x10, 0x00, 0x00, 0x01],
        ));
        assert!(c.has_pearls());
    }

    #[test]
    fn chunked_bodies_are_reassembled() {
        assert_eq!(
            unchunk(b"3\r\nv=0\r\n5\r\n\r\no=-\r\n0\r\n\r\n"),
            b"v=0\r\no=-".to_vec()
        );
        assert_eq!(
            unchunk(b"a;ext=1\r\n0123456789\r\n0\r\n\r\n"),
            b"0123456789".to_vec()
        );
        // tronqué ou invalide : ce qui a pu être lu, sans planter
        assert_eq!(unchunk(b"ff\r\nabc"), Vec::<u8>::new());
        assert_eq!(unchunk(b"zz\r\nabc\r\n"), Vec::<u8>::new());
    }

    #[test]
    fn refusals_are_reported() {
        let mut c = Capture::new(2225, vec![]);
        c.on_message(&server_batch(
            bedrock::ID_NETWORK_SETTINGS,
            &[1, 0, 1, 0],
            false,
        ));
        assert_eq!(c.stage, Stage::Failed);
        assert!(c.refusal.as_ref().unwrap().contains("zlib"));
        let mut c = Capture::new(2225, vec![]);
        c.on_message(&server_batch(
            bedrock::ID_DISCONNECT,
            b"\x00\x00\x0bNot allowed",
            false,
        ));
        assert!(c.refusal.unwrap().contains("Not allowed"));
        let mut c = Capture::new(2225, vec![]);
        c.on_message(&[0xff, 0xff, 0xff]);
        assert_eq!(c.stage, Stage::Failed);
    }
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn the_terrain_report_names_each_chunk() {
        let mut c = Capture::new(0, Vec::new());
        // chunk (x=-1, z=2), dimension 0, 4 sous-chunks, puis du contenu
        c.terrain.push((
            0,
            58,
            vec![0x01, 0x04, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0xaa, 0xbb],
        ));
        // zone servie : centre (16, -59, 32), rayon 256 blocs
        c.terrain
            .push((35, 121, vec![0x20, 0x75, 0x40, 0x80, 0x02, 0, 0, 0, 0]));
        let text = c.chunk_report();
        assert!(text.contains("0 chunk x=Some(-1) z=Some(2) dim=Some(0) sous-chunks=Some(4) taille=10 01040004000000 02aabb".replace(" 02aabb", "02aabb").as_str()), "{}", text);
        assert!(
            text.contains("35 zone centre=(Some(16), Some(-59), Some(32)) rayon=Some(256)"),
            "{}",
            text
        );
    }
}

#[cfg(test)]
mod dimension_report_tests {
    use super::*;

    #[test]
    fn two_chunks_of_each_dimension_are_kept_whole() {
        let mut c = Capture::new(0, Vec::new());
        let chunk = |dim: u8| {
            vec![
                0x00, 0x00, dim, 0x00, 0x01, 0x08, 0x00, 0x00, 0x02, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
                0xff, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
            ]
        };
        for _ in 0..3 {
            c.terrain.push((0, 58, chunk(0)));
        }
        c.terrain.push((5, 61, vec![0x02, 0, 0, 0, 0]));
        for _ in 0..3 {
            c.terrain.push((9, 58, chunk(2)));
        }
        let text = c.chunk_report();
        let whole = |t: &str| {
            t.lines()
                .filter(|l| l.contains("chunk") && !l.contains('…'))
                .count()
        };
        assert_eq!(whole(&text), 4, "{}", text);
        assert!(text.contains("5 id=61 taille=5 0200000000"), "{}", text);
        assert!(text.contains("dim=Some(1)"), "{}", text);
    }
}
