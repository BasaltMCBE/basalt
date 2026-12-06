//! Difficulté du jeu : paisible, facile, normale ou difficile, comme dans Minecraft.
//!
//! Elle se règle dans server.properties (`difficulty`, comme PocketMine-MP et le serveur du
//! jeu), se change en jeu avec `/difficulty` et se lit ou se change depuis un plugin. Ce
//! qu'elle change :
//!
//! - **paisible** : aucun monstre n'apparaît et ceux qui sont là disparaissent (sauf
//!   l'Ender Dragon) ; la faim ne se creuse pas, la vie et la barre de faim remontent seules ;
//!   pas de patrouilles ni de raids ;
//! - **dégâts des créatures** : facile `min(d / 2 + 1, d)`, normale `d`, difficile `d × 1,5`
//!   (la foudre n'en dépend pas) ;
//! - **faim** : le ventre vide laisse 10 points de vie en facile, 1 en normale, et tue en
//!   difficile ;
//! - **raids** : 3, 5 ou 7 vagues ; **villageois tué par un zombie** : jamais en facile, une
//!   fois sur deux en normale, toujours en difficile ;
//! - **poison** de l'araignée venimeuse : rien en facile, 7 s en normale, 15 s en difficile.

/// Les quatre difficultés, avec le numéro du jeu (0 à 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Difficulty {
    Peaceful = 0,
    Easy = 1,
    #[default]
    Normal = 2,
    Hard = 3,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Peaceful,
        Difficulty::Easy,
        Difficulty::Normal,
        Difficulty::Hard,
    ];

    /// Lit une difficulté comme le jeu et PocketMine l'acceptent : son nom (`peaceful`,
    /// `easy`, `normal`, `hard`), son initiale (`p`, `e`, `n`, `h`), son numéro (0 à 3), ou
    /// son nom français (`paisible`, `facile`, `normale`, `difficile`).
    pub fn parse(text: &str) -> Option<Difficulty> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "0" | "p" | "peaceful" | "paisible" => Difficulty::Peaceful,
            "1" | "e" | "easy" | "facile" => Difficulty::Easy,
            "2" | "n" | "normal" | "normale" => Difficulty::Normal,
            "3" | "h" | "hard" | "difficile" => Difficulty::Hard,
            _ => return None,
        })
    }

    /// Numéro envoyé au jeu (StartGame, SetDifficulty) et enregistré dans level.dat.
    pub fn id(self) -> i32 {
        self as i32
    }

    pub fn from_id(id: i32) -> Option<Difficulty> {
        Self::ALL.get(usize::try_from(id).ok()?).copied()
    }

    /// Nom anglais, celui de server.properties et des commandes.
    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Peaceful => "peaceful",
            Difficulty::Easy => "easy",
            Difficulty::Normal => "normal",
            Difficulty::Hard => "hard",
        }
    }

    /// Nom affiché aux joueurs.
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Peaceful => "paisible",
            Difficulty::Easy => "facile",
            Difficulty::Normal => "normale",
            Difficulty::Hard => "difficile",
        }
    }

    /// Dégâts d'une créature (coup, flèche, explosion) contre un joueur.
    pub fn scale_damage(self, amount: f32) -> f32 {
        match self {
            Difficulty::Peaceful => 0.0,
            Difficulty::Easy => (amount / 2.0 + 1.0).min(amount),
            Difficulty::Normal => amount,
            Difficulty::Hard => amount * 1.5,
        }
    }

    /// Vie en dessous de laquelle la faim ne fait plus de mal (0 : elle tue).
    pub fn starvation_floor(self) -> f32 {
        match self {
            Difficulty::Peaceful => f32::INFINITY,
            Difficulty::Easy => 10.0,
            Difficulty::Normal => 1.0,
            Difficulty::Hard => 0.0,
        }
    }

    /// Vagues ordinaires d'un raid (sans la vague bonus).
    pub fn raid_waves(self) -> u32 {
        match self {
            Difficulty::Peaceful => 0,
            Difficulty::Easy => 3,
            Difficulty::Normal => 5,
            Difficulty::Hard => 7,
        }
    }

    /// Chances sur 100 qu'un villageois tué par un zombie se relève en zombie-villageois.
    pub fn zombie_conversion(self) -> u32 {
        match self {
            Difficulty::Peaceful | Difficulty::Easy => 0,
            Difficulty::Normal => 50,
            Difficulty::Hard => 100,
        }
    }

    /// Durée du poison de l'araignée venimeuse, en secondes (0 : pas de poison).
    pub fn cave_spider_poison(self) -> u32 {
        match self {
            Difficulty::Peaceful | Difficulty::Easy => 0,
            Difficulty::Normal => 7,
            Difficulty::Hard => 15,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers() {
        for d in Difficulty::ALL {
            assert_eq!(Difficulty::parse(d.name()), Some(d));
            assert_eq!(Difficulty::parse(&d.id().to_string()), Some(d));
            assert_eq!(Difficulty::from_id(d.id()), Some(d));
            assert_eq!(Difficulty::parse(d.label()), Some(d));
        }
        assert_eq!(Difficulty::parse("H"), Some(Difficulty::Hard));
        assert_eq!(Difficulty::parse("4"), None);
        assert_eq!(Difficulty::default(), Difficulty::Normal);
    }

    #[test]
    fn damage_like_the_game() {
        assert_eq!(Difficulty::Easy.scale_damage(3.0), 2.5);
        assert_eq!(Difficulty::Easy.scale_damage(1.0), 1.0);
        assert_eq!(Difficulty::Normal.scale_damage(3.0), 3.0);
        assert_eq!(Difficulty::Hard.scale_damage(4.0), 6.0);
        assert_eq!(Difficulty::Peaceful.scale_damage(4.0), 0.0);
    }
}
