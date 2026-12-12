//! Versions du jeu prises en charge.
//!
//! Chaque client annonce son numéro de protocole à la connexion ; le serveur
//! adapte ensuite l'encodage des paquets à ce numéro. Les différences sont
//! tirées du journal officiel du protocole (mojang.github.io/bedrock-protocol-docs).

/// Versions stables connues : (protocole, nom affiché).
/// Les versions d'avant la 1.26.60 (2168 = 1.26.40, 2169 = 1.26.45, 2193 = 1.26.50) ne sont
/// plus acceptées : la 1.26.60 a changé l'écriture des objets, des données d'entité et de
/// plusieurs paquets, et seuls les formats 1.26.60 et plus ont été relevés.
///
/// Nouvelle version du jeu : voir `docs/MISE-A-JOUR.md`. Tout ce qui change d'un protocole à
/// l'autre se décide dans `features` (plus bas) ; ailleurs, on ne compare jamais un numéro de
/// protocole écrit en dur.
pub const KNOWN: &[(i32, &str)] = &[(2225, "1.26.60"), (2259, "1.26.70")];

/// Plus ancien et plus récent protocole dont l'encodage est connu.
pub const MIN_PROTOCOL: i32 = 2225;
pub const MAX_PROTOCOL: i32 = 2259;

/// Une version publiée par le dépôt bedrock-data et téléchargée dans `data/<protocole>/` par
/// l'installation ou la mise à jour (`get.sh`, `basalt-setup.ps1`).
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub protocol: i32,
    /// Nom affiché (« 1.26.70 », « 1.26.70 (préversion) »)
    pub name: String,
    pub preview: bool,
}

/// Versions publiées par bedrock-data présentes dans ce dossier de données : un sous-dossier
/// par protocole, avec `bedrock-data.txt` (version du serveur officiel, 1.26.66.1) et, pour une
/// préversion, le fichier `preview`. Triées par protocole.
pub fn discover(data: &std::path::Path) -> Vec<Published> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(data).into_iter().flatten().flatten() {
        let Ok(protocol) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        let Ok(bds) = std::fs::read_to_string(entry.path().join("bedrock-data.txt")) else {
            continue;
        };
        let game: Vec<&str> = bds.trim().split('.').take(3).collect();
        if game.len() < 3 || game.iter().any(|p| p.parse::<u32>().is_err()) {
            continue;
        }
        let preview = entry.path().join("preview").exists();
        let name = format!(
            "{}{}",
            game.join("."),
            if preview { " (préversion)" } else { "" }
        );
        out.push(Published {
            protocol,
            name,
            preview,
        });
    }
    out.sort_by_key(|p| p.protocol);
    out
}

/// Versions publiées trouvées dans `data/` (dossier courant), lues une fois.
pub fn published() -> &'static [Published] {
    static FOUND: std::sync::OnceLock<Vec<Published>> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| discover(std::path::Path::new("data")))
}

/// Plus récent protocole accepté par défaut : le plus récent dont l'encodage est connu, ou un
/// plus récent publié par bedrock-data (son encodage est alors supposé identique : voir
/// `newer_than_known`).
pub fn max_protocol() -> i32 {
    published()
        .iter()
        .map(|p| p.protocol)
        .max()
        .unwrap_or(MAX_PROTOCOL)
        .max(MAX_PROTOCOL)
}

/// Protocoles publiés par bedrock-data plus récents que ceux dont l'encodage est connu.
pub fn newer_than_known() -> Vec<&'static Published> {
    published()
        .iter()
        .filter(|p| p.protocol > MAX_PROTOCOL)
        .collect()
}

/// Nom de la version correspondant à un protocole : celui de la liste ci-dessus ou de
/// bedrock-data pour ce protocole exactement, sinon celui de la version la plus proche en dessous.
pub fn name(protocol: i32) -> &'static str {
    name_in(published(), protocol)
}

fn name_in(published: &'static [Published], protocol: i32) -> &'static str {
    if let Some((_, n)) = KNOWN.iter().find(|(p, _)| *p == protocol) {
        return n;
    }
    if let Some(p) = published.iter().find(|p| p.protocol == protocol) {
        return &p.name;
    }
    let known = KNOWN
        .iter()
        .rev()
        .find(|(p, _)| *p <= protocol)
        .map(|(p, n)| (*p, *n));
    let found = published
        .iter()
        .rev()
        .find(|p| p.protocol <= protocol)
        .map(|p| (p.protocol, p.name.as_str()));
    match (known, found) {
        (Some(k), Some(f)) => {
            if f.0 > k.0 {
                f.1
            } else {
                k.1
            }
        }
        (Some(k), None) => k.1,
        (None, Some(f)) => f.1,
        (None, None) => "inconnue",
    }
}

/// Tous les protocoles connus, du code et de bedrock-data : (protocole, nom).
pub fn all() -> Vec<(i32, &'static str)> {
    let mut out: Vec<(i32, &'static str)> = KNOWN.to_vec();
    for p in published() {
        if !out.iter().any(|(q, _)| *q == p.protocol) {
            out.push((p.protocol, p.name.as_str()));
        }
    }
    out.sort_by_key(|(p, _)| *p);
    out
}

/// Ce qui change d'un protocole à l'autre pour les paquets que le serveur envoie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Features {
    /// 1.26.50 : le client exige JigsawStructureData avant StartGame.
    pub jigsaw_before_start: bool,
    /// 1.26.60 : LevelChunk se termine par « mise à jour de biomes ».
    pub chunk_biome_update_flag: bool,
    /// 1.26.60 : LevelSettings contient la version de migration de l'éditeur.
    pub editor_migration_version: bool,
    /// Préversion 1.26.70 (protocole 2259) : NetworkSettings se termine par le profil SCTP.
    pub sctp_recovery_profile: bool,
    /// 1.26.60 (préversion 2223) : AddActor et AddPlayer se terminent par les données
    /// facultatives « passager d'un bloc » (un octet nul quand elles sont absentes).
    pub passenger_block_data: bool,
    /// 1.26.50 : le client attend VoxelShapes avant StartGame.
    pub voxel_shapes: bool,
    /// 1.26.70 (protocole 2259) : PlaySound se termine par deux champs facultatifs de plus,
    /// « délai avant lecture » et « attache à une entité » (un octet nul chacun quand ils
    /// sont absents). Sans eux, le jeu 1.26.70 ne lit pas le paquet et se déconnecte.
    pub sound_delay_and_attach: bool,
    /// Liste des commandes (AvailableCommands) : disposition relevée auprès du serveur
    /// officiel 1.26.66 et 1.26.70 (identique), écrite par `bedrock::available_commands`.
    /// Sans elle, le jeu n'affiche ni n'envoie aucune commande en « / ».
    pub available_commands: bool,
    /// Liste des joueurs (PlayerList, avec les skins) : disposition relevée pour le protocole
    /// 2225, inchangée en 2259 (gophertunnel, prise en charge de la 1.26.70 : ni PlayerList ni
    /// le skin ne bougent). Le serveur officiel ne l'envoie pas à l'outil de capture : à
    /// vérifier pour chaque nouvelle version. Sans elle, les autres joueurs n'ont plus leur skin,
    /// « @ » ne propose pas leur nom, et les PNJ (des joueurs pour le jeu) n'apparaissent pas.
    pub player_list: bool,
}

/// Ce que gère une version du jeu, d'après son numéro de protocole.
pub fn features(protocol: i32) -> Features {
    Features {
        jigsaw_before_start: protocol >= 2177,
        chunk_biome_update_flag: protocol >= 2208,
        editor_migration_version: protocol >= 2216,
        sctp_recovery_profile: protocol >= 2251,
        voxel_shapes: protocol >= 2193,
        passenger_block_data: protocol >= 2223,
        sound_delay_and_attach: protocol >= 2259,
        available_commands: protocol >= 2225,
        player_list: protocol >= 2225,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_features() {
        assert_eq!(name(2168), "inconnue");
        assert_eq!(name(2230), "1.26.60");
        assert_eq!(name(2225), "1.26.60");
        assert_eq!(name(100), "inconnue");
        assert!(!features(2169).jigsaw_before_start);
        assert!(features(2193).jigsaw_before_start && !features(2193).editor_migration_version);
        let f = features(2225);
        assert!(f.jigsaw_before_start && f.chunk_biome_update_flag && f.editor_migration_version);
        assert!(!f.sctp_recovery_profile && features(2259).sctp_recovery_profile);
        assert!(f.passenger_block_data && !features(2168).passenger_block_data);
        assert!(!f.sound_delay_and_attach && features(2259).sound_delay_and_attach);
        assert!(f.available_commands && features(2259).available_commands);
        assert!(f.player_list && features(2259).player_list);
    }

    #[test]
    fn versions_published_by_bedrock_data_are_found() {
        let dir = std::env::temp_dir().join(format!("basalt-versions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (proto, bds, preview) in [
            ("2225", "1.26.66.1", false),
            ("2290", "1.26.80.2", false),
            ("2301", "1.26.90.20", true),
        ] {
            std::fs::create_dir_all(dir.join(proto)).unwrap();
            std::fs::write(dir.join(proto).join("bedrock-data.txt"), bds).unwrap();
            if preview {
                std::fs::write(dir.join(proto).join("preview"), "").unwrap();
            }
        }
        // (dossiers sans version de bedrock-data : ignorés)
        std::fs::create_dir_all(dir.join("2400").join("packets")).unwrap();
        std::fs::create_dir_all(dir.join("autre")).unwrap();
        let found: &'static [Published] = Box::leak(discover(&dir).into_boxed_slice());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            found.iter().map(|p| p.protocol).collect::<Vec<_>>(),
            vec![2225, 2290, 2301]
        );
        assert_eq!(found[2].name, "1.26.90 (préversion)");
        assert!(found[2].preview && !found[1].preview);
        // Le nom du code l'emporte pour un protocole qu'il connaît
        assert_eq!(name_in(found, 2225), "1.26.60");
        assert_eq!(name_in(found, 2259), "1.26.70");
        assert_eq!(name_in(found, 2290), "1.26.80");
        assert_eq!(name_in(found, 2295), "1.26.80");
        assert_eq!(name_in(found, 2400), "1.26.90 (préversion)");
        assert_eq!(name_in(found, 100), "inconnue");
    }
}
