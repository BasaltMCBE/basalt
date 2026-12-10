//! `basalt check-packets <dossier>` : les paquets relevés auprès du serveur officiel d'une
//! nouvelle version (`versions/<version>/packets/` de bedrock-data, ou `data/<protocole>/packets/`)
//! ont-ils encore la disposition que Basalt écrit ?
//!
//! Pour chaque paquet que Basalt fabrique lui-même d'après un relevé (liste des commandes, son
//! d'une créature, téléportation du joueur), le relevé est relu champ par champ avec la
//! disposition du code ; il doit être lu jusqu'au dernier octet, ni plus ni moins. Un paquet qui
//! ne se relit plus signale un changement de format : il faut alors le décrire dans
//! `network/protocol/versions.rs` (voir `docs/MISE-A-JOUR.md`).
//!
//! Les paquets que Basalt renvoie tels quels (recettes, objets, biomes, entités) ne sont pas
//! vérifiés ici : ils viennent de la même version que le jeu du joueur.

use std::path::Path;

use crate::network::protocol::bedrock::{read_vari32, read_varu32, read_varu64};

/// Résultat d'une vérification : (fichier, `Ok(détail)` ou `Err(raison)`), `None` si le
/// fichier manque.
pub type Outcome = (&'static str, Option<Result<String, String>>);

/// Lecteur d'un paquet relevé : chaque lecture échoue proprement au-delà de la fin.
struct R<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn new(d: &'a [u8]) -> Self {
        R { d, p: 0 }
    }
    fn fail(&self, what: &str) -> String {
        format!(
            "{} illisible à l'octet {} sur {}",
            what,
            self.p,
            self.d.len()
        )
    }
    fn varu32(&mut self, what: &str) -> Result<u32, String> {
        read_varu32(self.d, &mut self.p).ok_or_else(|| self.fail(what))
    }
    fn vari32(&mut self, what: &str) -> Result<i32, String> {
        read_vari32(self.d, &mut self.p).ok_or_else(|| self.fail(what))
    }
    fn varu64(&mut self, what: &str) -> Result<u64, String> {
        read_varu64(self.d, &mut self.p).ok_or_else(|| self.fail(what))
    }
    fn bytes(&mut self, n: usize, what: &str) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).filter(|e| *e <= self.d.len());
        let Some(end) = end else {
            return Err(self.fail(what));
        };
        let b = &self.d[self.p..end];
        self.p = end;
        Ok(b)
    }
    fn u8(&mut self, what: &str) -> Result<u8, String> {
        Ok(self.bytes(1, what)?[0])
    }
    fn u32(&mut self, what: &str) -> Result<u32, String> {
        let b = self.bytes(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self, what: &str) -> Result<String, String> {
        let n = self.varu32(what)? as usize;
        let b = self.bytes(n, what)?;
        std::str::from_utf8(b)
            .map(str::to_string)
            .map_err(|_| self.fail(what))
    }
    /// Un nombre d'éléments, borné par ce qui reste à lire (au moins un octet chacun).
    fn count(&mut self, what: &str) -> Result<usize, String> {
        let n = self.varu32(what)? as usize;
        if n > self.d.len() - self.p {
            return Err(self.fail(what));
        }
        Ok(n)
    }
    fn end(&self) -> Result<(), String> {
        if self.p == self.d.len() {
            Ok(())
        } else {
            Err(format!(
                "{} octets en trop après le dernier champ connu (lu {} sur {})",
                self.d.len() - self.p,
                self.p,
                self.d.len()
            ))
        }
    }
}

/// AvailableCommands, disposition de `bedrock::available_commands` (les parties que Basalt
/// laisse vides comprises : sous-commandes chaînées, suffixes, énumérations dynamiques,
/// contraintes).
pub fn available_commands(d: &[u8]) -> Result<String, String> {
    let mut r = R::new(d);
    let values = r.count("nombre de valeurs")?;
    for _ in 0..values {
        r.string("valeur d'énumération")?;
    }
    for what in ["sous-commande chaînée", "suffixe"] {
        for _ in 0..r.count(what)? {
            r.string(what)?;
        }
    }
    let enums = r.count("nombre d'énumérations")?;
    for _ in 0..enums {
        r.string("nom d'énumération")?;
        for _ in 0..r.count("taille d'énumération")? {
            let i = r.u32("indice de valeur")?;
            if i as usize >= values {
                return Err(r.fail("indice de valeur (hors de la liste)"));
            }
        }
    }
    for _ in 0..r.count("chaînes de sous-commandes")? {
        r.string("nom de chaîne")?;
        for _ in 0..r.count("taille de chaîne")? {
            r.varu32("indice de chaîne")?;
            r.varu32("valeur de chaîne")?;
        }
    }
    let commands = r.count("nombre de commandes")?;
    let mut names = Vec::new();
    for _ in 0..commands {
        names.push(r.string("nom de commande")?);
        r.string("description")?;
        r.bytes(2, "drapeaux")?;
        r.string("permission")?;
        r.u32("alias")?;
        for _ in 0..r.count("sous-commandes de la commande")? {
            r.u32("indice de sous-commande")?;
        }
        for _ in 0..r.count("nombre de formes")? {
            r.u8("chaînage")?;
            for _ in 0..r.count("nombre de paramètres")? {
                r.string("nom de paramètre")?;
                r.u32("type de paramètre")?;
                r.u8("facultatif")?;
                r.u8("options")?;
            }
        }
    }
    for _ in 0..r.count("énumérations dynamiques")? {
        r.string("nom d'énumération dynamique")?;
        for _ in 0..r.count("taille d'énumération dynamique")? {
            r.string("valeur dynamique")?;
        }
    }
    for _ in 0..r.count("contraintes")? {
        r.u32("valeur contrainte")?;
        r.u32("énumération contrainte")?;
        let n = r.count("nombre de contraintes")?;
        r.bytes(n, "contraintes")?;
    }
    r.end()?;
    if !names.iter().any(|n| n == "give") {
        return Err("lu jusqu'au bout, mais sans la commande « give » : à vérifier".into());
    }
    Ok(format!(
        "{} commandes, {} énumérations, {} valeurs",
        commands, enums, values
    ))
}

/// LevelSoundEvent, disposition de `bedrock::level_sound_with`.
pub fn level_sound_event(d: &[u8]) -> Result<String, String> {
    let mut r = R::new(d);
    let sound = r.string("nom du son")?;
    r.bytes(12, "position")?;
    r.vari32("donnée en plus")?;
    let entity = r.string("entité")?;
    r.u8("petit")?;
    r.u8("volume relatif")?;
    r.bytes(8, "identifiant unique")?;
    r.u8("octet de fin")?;
    r.end()?;
    if sound.is_empty() || !entity.contains(':') {
        return Err(format!(
            "lu jusqu'au bout, mais son « {} », entité « {} » : à vérifier",
            sound, entity
        ));
    }
    Ok(format!("son « {} » de {}", sound, entity))
}

/// MovePlayer en mode téléportation, disposition de `bedrock::teleport_player`.
pub fn move_player(d: &[u8]) -> Result<String, String> {
    let mut r = R::new(d);
    r.varu64("entité")?;
    r.bytes(24, "position et orientation")?;
    let mode = r.u8("mode")?;
    r.u8("au sol")?;
    r.varu64("monture")?;
    if mode != 2 {
        return Err(format!(
            "mode {} (téléportation attendue, 2) : relevé à refaire",
            mode
        ));
    }
    if r.u8("présence des données de téléportation")? != 1 {
        return Err(r.fail("présence des données de téléportation (1 attendu)"));
    }
    r.u32("cause")?;
    r.u32("type de la source")?;
    r.varu64("tick")?;
    r.end()?;
    Ok("téléportation".into())
}

/// Les vérifications, par nom de fichier relevé (`tools::capture::WANTED`).
pub const CHECKS: &[(&str, fn(&[u8]) -> Result<String, String>)] = &[
    ("available_commands", available_commands),
    ("level_sound_event", level_sound_event),
    ("move_player", move_player),
];

/// Vérifie les paquets d'un dossier (`<nom>.bin`).
pub fn check_dir(dir: &Path) -> Vec<Outcome> {
    CHECKS
        .iter()
        .map(|(name, check)| {
            let file = dir.join(format!("{}.bin", name));
            (*name, std::fs::read(file).ok().map(|d| check(&d)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::protocol::bedrock;

    /// Ce que Basalt écrit se relit : la vérification et le code décrivent la même disposition.
    #[test]
    fn basalt_own_packets_pass() {
        let forms = vec![vec![bedrock::CommandArg {
            name: "joueur".into(),
            kind: bedrock::ArgKind::Player,
            optional: false,
        }]];
        let cmds = vec![
            ("give".to_string(), "Donne".to_string(), None),
            ("tp".to_string(), "Téléporte".to_string(), Some(forms)),
        ];
        let blocks = vec!["minecraft:stone".to_string()];
        let pk = bedrock::available_commands(&cmds, &blocks, &blocks);
        assert!(
            available_commands(&pk).is_ok(),
            "{:?}",
            available_commands(&pk)
        );
        let pk =
            bedrock::level_sound_with("spawn", (1.0, 2.0, 3.0), -1, "minecraft:zombie", false, 7);
        assert!(level_sound_event(&pk).is_ok());
        let pk = bedrock::teleport_player(
            crate::versions::MAX_PROTOCOL,
            1,
            (0.0, 1.0, 0.0),
            0.0,
            0.0,
            0.0,
        );
        assert!(move_player(&pk).is_ok());
        // Un octet de plus ou de moins se voit
        let mut long = pk.clone();
        long.push(0);
        assert!(move_player(&long).is_err());
        assert!(move_player(&pk[..pk.len() - 1]).is_err());
    }
}
