//! Sélecteurs de cibles des commandes : `@a`, `@p`, `@r`, `@s`, `@e`, avec des filtres entre
//! crochets, comme le jeu : `@a[r=10]`, `@r[c=2,m=survival]`, `@p[name=!Alex]`,
//! `@a[x=0,y=64,z=0,rm=5,r=20]`, `@a[l=10,lm=5]` (niveaux d'expérience).

/// Un sélecteur lu.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Selector {
    /// 'a', 'p', 'r', 's' ou 'e'
    pub kind: char,
    /// Nom voulu (ou refusé, avec `!`)
    pub name: Option<(bool, String)>,
    /// Mode de jeu voulu (ou refusé)
    pub mode: Option<(bool, crate::player::gamemode::GameMode)>,
    /// Centre des distances (chaque coordonnée remplace celle de celui qui lance)
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub z: Option<f32>,
    /// Distance au plus (r) et au moins (rm)
    pub r: Option<f32>,
    pub rm: Option<f32>,
    /// Nombre de cibles (c) ; négatif : les plus éloignées d'abord
    pub count: Option<i32>,
    /// Niveaux d'expérience au plus (l) et au moins (lm)
    pub level_max: Option<i32>,
    pub level_min: Option<i32>,
    /// `type=` de `@e` : seuls les joueurs sont visés par les commandes de joueurs
    pub only_players: bool,
}

/// Lit `@x` ou `@x[clé=valeur,…]`. None : ce n'est pas un sélecteur, ou il est mal écrit.
pub fn parse(word: &str) -> Option<Selector> {
    let rest = word.strip_prefix('@')?;
    let mut chars = rest.chars();
    let kind = chars.next()?.to_ascii_lowercase();
    if !"aprse".contains(kind) {
        return None;
    }
    let rest = chars.as_str();
    let mut sel = Selector {
        kind,
        only_players: kind != 'e',
        ..Default::default()
    };
    if rest.is_empty() {
        return Some(sel);
    }
    let inner = rest.strip_prefix('[')?.strip_suffix(']')?;
    for pair in inner.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=')?;
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        let (negated, bare) = match value.strip_prefix('!') {
            Some(v) => (true, v.trim()),
            None => (false, value),
        };
        let num = || bare.parse::<f32>().ok().filter(|v| v.is_finite());
        match key.as_str() {
            "name" => sel.name = Some((negated, bare.trim_matches('"').to_string())),
            "m" => sel.mode = Some((negated, crate::player::gamemode::GameMode::parse(bare)?)),
            "x" => sel.x = Some(num()?),
            "y" => sel.y = Some(num()?),
            "z" => sel.z = Some(num()?),
            "r" => sel.r = Some(num()?.max(0.0)),
            "rm" => sel.rm = Some(num()?.max(0.0)),
            "c" => sel.count = Some(bare.parse().ok()?),
            "l" => sel.level_max = Some(bare.parse().ok()?),
            "lm" => sel.level_min = Some(bare.parse().ok()?),
            "type" => {
                let t = bare.trim_start_matches("minecraft:");
                if t != "player" || negated {
                    // (des créatures : aucun joueur ne convient)
                    sel.name = Some((false, "\u{0}".into()));
                }
                sel.only_players = true;
            }
            _ => return None,
        }
    }
    Some(sel)
}

/// Un candidat : nom, position, mode, niveau, et vrai pour celui qui lance la commande.
pub struct Candidate<'a, T> {
    pub id: T,
    pub name: &'a str,
    pub pos: (f32, f32, f32),
    pub mode: crate::player::gamemode::GameMode,
    pub level: i32,
    pub is_sender: bool,
}

/// Choisit les cibles du sélecteur. `origin` : où se tient celui qui lance (la console :
/// le point d'apparition). `random` donne un nombre au hasard (pour `@r`).
pub fn pick<T: Copy>(
    sel: &Selector,
    candidates: Vec<Candidate<'_, T>>,
    origin: (f32, f32, f32),
    mut random: impl FnMut(usize) -> usize,
) -> Vec<T> {
    let center = (
        sel.x.unwrap_or(origin.0),
        sel.y.unwrap_or(origin.1),
        sel.z.unwrap_or(origin.2),
    );
    let dist = |p: (f32, f32, f32)| {
        ((p.0 - center.0).powi(2) + (p.1 - center.1).powi(2) + (p.2 - center.2).powi(2)).sqrt()
    };
    let mut kept: Vec<(f32, T)> = candidates
        .into_iter()
        // (`@s` : celui qui lance, s'il passe les filtres)
        .filter(|c| sel.kind != 's' || c.is_sender)
        .filter(|c| match &sel.name {
            Some((neg, n)) => c.name.eq_ignore_ascii_case(n) != *neg,
            None => true,
        })
        .filter(|c| match sel.mode {
            Some((neg, m)) => (c.mode == m) != neg,
            None => true,
        })
        .filter(|c| sel.level_max.is_none_or(|l| c.level <= l))
        .filter(|c| sel.level_min.is_none_or(|l| c.level >= l))
        .map(|c| (dist(c.pos), c.id))
        .filter(|(d, _)| sel.r.is_none_or(|r| *d <= r) && sel.rm.is_none_or(|r| *d >= r))
        .collect();
    let count = sel.count;
    match sel.kind {
        'p' => {
            kept.sort_by(|a, b| a.0.total_cmp(&b.0));
            if count.is_some_and(|c| c < 0) {
                kept.reverse();
            }
            kept.truncate(count.map(|c| c.unsigned_abs() as usize).unwrap_or(1).max(1));
        }
        'r' => {
            // Mélange (Fisher-Yates), puis les c premiers (1 par défaut)
            for i in (1..kept.len()).rev() {
                kept.swap(i, random(i + 1));
            }
            kept.truncate(count.map(|c| c.unsigned_abs() as usize).unwrap_or(1).max(1));
        }
        _ => {
            if let Some(c) = count {
                kept.sort_by(|a, b| a.0.total_cmp(&b.0));
                if c < 0 {
                    kept.reverse();
                }
                kept.truncate(c.unsigned_abs() as usize);
            }
        }
    }
    kept.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::gamemode::GameMode;

    fn people() -> Vec<Candidate<'static, u8>> {
        let one = |id, name, x, mode, level, is_sender| Candidate {
            id,
            name,
            pos: (x, 0.0, 0.0),
            mode,
            level,
            is_sender,
        };
        vec![
            one(1, "Zoe", 0.0, GameMode::Creative, 3, true),
            one(2, "Alex", 5.0, GameMode::Survival, 10, false),
            one(3, "Sam", 50.0, GameMode::Survival, 30, false),
        ]
    }

    #[test]
    fn selectors_filter_and_pick_players() {
        let get = |w: &str| pick(&parse(w).unwrap(), people(), (0.0, 0.0, 0.0), |n| n - 1);
        assert_eq!(get("@a"), vec![1, 2, 3]);
        assert_eq!(get("@s"), vec![1]);
        assert!(get("@s[m=survival]").is_empty());
        assert_eq!(get("@s[m=creative,r=1]"), vec![1]);
        assert_eq!(get("@p"), vec![1]);
        assert_eq!(get("@p[name=!Zoe]"), vec![2]);
        assert_eq!(get("@a[r=10]"), vec![1, 2]);
        assert_eq!(get("@a[rm=1,r=100]"), vec![2, 3]);
        assert_eq!(get("@a[m=survival]"), vec![2, 3]);
        assert_eq!(get("@a[m=!s]"), vec![1]);
        assert_eq!(get("@a[x=50,r=1]"), vec![3]);
        assert_eq!(get("@a[c=-1]"), vec![3]);
        assert_eq!(get("@a[lm=5,l=20]"), vec![2]);
        assert_eq!(get("@e[type=player,r=6]"), vec![1, 2]);
        assert!(get("@e[type=zombie]").is_empty());
        assert_eq!(get("@r[c=3]").len(), 3);
        assert_eq!(get("@r").len(), 1);
        assert!(parse("@a[bidule=1]").is_none() && parse("@q").is_none() && parse("Zoe").is_none());
        assert_eq!(
            crate::command::tokens("tp @a[r=5, m=c] Zoe"),
            vec!["tp", "@a[r=5,m=c]", "Zoe"]
        );
    }
}
