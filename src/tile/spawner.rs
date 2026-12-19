//! Générateur de monstres (`MobSpawner`) : la créature qu'il fait naître et ses réglages,
//! avec les noms et les valeurs par défaut du jeu.
//!
//! Le serveur décide où et quand une créature naît (voir `server/mobs/spawning.rs`) ; ici, seulement
//! ce qui est gardé dans le bloc : relu d'un monde du jeu, enregistré, montré aux joueurs
//! (la petite créature qui tourne dans la cage).

use super::tile::Tile;
use crate::block::TileType;
use crate::nbt::Tag;

pub struct SpawnerTile {
    /// Créature (« minecraft:zombie ») ; vide pour un générateur posé sans œuf
    pub mob: String,
    /// Ticks avant la prochaine tentative, tant qu'un joueur est assez près
    pub delay: i16,
    pub min_delay: i16,
    pub max_delay: i16,
    /// Créatures tentées à chaque fois
    pub count: i16,
    /// Au-delà de ce nombre de créatures pareilles alentour, il attend
    pub max_nearby: i16,
    /// Distance à laquelle un joueur le réveille
    pub player_range: i16,
    /// Distance (horizontale) à laquelle naissent les créatures
    pub range: i16,
    /// Taille de la créature montrée dans la cage
    pub display: (f32, f32, f32),
}

impl Default for SpawnerTile {
    fn default() -> SpawnerTile {
        SpawnerTile {
            mob: String::new(),
            delay: 20,
            min_delay: 200,
            max_delay: 800,
            count: 4,
            max_nearby: 6,
            player_range: 16,
            range: 4,
            display: (0.8, 0.8, 1.0),
        }
    }
}

impl SpawnerTile {
    /// Générateur qui fait naître cette créature, avec les réglages du jeu.
    pub fn with_mob(mob: &str) -> SpawnerTile {
        let mut s = SpawnerTile::default();
        s.set_mob(mob);
        s
    }

    /// Change la créature (œuf d'apparition) : la prochaine naissance repart du début.
    pub fn set_mob(&mut self, mob: &str) {
        self.mob = if mob.is_empty() || mob.contains(':') {
            mob.to_string()
        } else {
            format!("minecraft:{}", mob)
        };
        self.delay = 20;
    }

    /// Un tick avec un joueur à portée. Vrai quand l'attente est finie : le serveur tente
    /// alors de faire naître des créatures (et recommence au tick suivant tant qu'aucune n'a
    /// pu naître, comme dans le jeu).
    pub fn tick_delay(&mut self) -> bool {
        if self.delay > 0 {
            self.delay -= 1;
        }
        self.delay <= 0
    }

    /// Nouvelle attente après une naissance (ou trop de créatures alentour), tirée entre
    /// `MinSpawnDelay` et `MaxSpawnDelay` exclu. `roll(n)` rend un nombre de 0 à n - 1.
    pub fn restart(&mut self, roll: impl FnOnce(u32) -> u32) {
        let (min, max) = (self.min_delay.max(0), self.max_delay.max(0));
        self.delay = if max <= min {
            min
        } else {
            min + roll((max - min) as u32).min((max - min - 1) as u32) as i16
        };
    }

    /// Les réglages lus, ramenés à des valeurs sûres (un monde peut porter n'importe quoi).
    pub fn clamped(&self) -> (i16, i16, i16, i16) {
        (
            self.count.clamp(0, 16),
            self.max_nearby.clamp(0, 64),
            self.player_range.clamp(0, 64),
            self.range.clamp(0, 16),
        )
    }
}

impl Tile for SpawnerTile {
    fn tile_type(&self) -> TileType {
        TileType::MobSpawner
    }
    fn network_id(&self) -> &'static str {
        "MobSpawner"
    }
    fn as_spawner(&self) -> Option<&SpawnerTile> {
        Some(self)
    }
    fn as_spawner_mut(&mut self) -> Option<&mut SpawnerTile> {
        Some(self)
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        vec![
            ("EntityIdentifier", Tag::string(&self.mob)),
            ("Delay", Tag::Short(self.delay)),
            ("MinSpawnDelay", Tag::Short(self.min_delay)),
            ("MaxSpawnDelay", Tag::Short(self.max_delay)),
            ("SpawnCount", Tag::Short(self.count)),
            ("MaxNearbyEntities", Tag::Short(self.max_nearby)),
            ("RequiredPlayerRange", Tag::Short(self.player_range)),
            ("SpawnRange", Tag::Short(self.range)),
            ("DisplayEntityWidth", Tag::Float(self.display.0)),
            ("DisplayEntityHeight", Tag::Float(self.display.1)),
            ("DisplayEntityScale", Tag::Float(self.display.2)),
            ("isMovable", Tag::Byte(1)),
        ]
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        let short = || {
            value
                .as_i64()
                .unwrap_or(0)
                .clamp(i16::MIN as i64, i16::MAX as i64) as i16
        };
        let float = || match value {
            Tag::Float(f) if f.is_finite() => Some(f.clamp(0.0, 16.0)),
            _ => None,
        };
        match key {
            "EntityIdentifier" => {
                if let Some(s) = value.as_str() {
                    self.mob = s.chars().take(64).collect();
                }
            }
            "Delay" => self.delay = short(),
            "MinSpawnDelay" => self.min_delay = short(),
            "MaxSpawnDelay" => self.max_delay = short(),
            "SpawnCount" => self.count = short(),
            "MaxNearbyEntities" => self.max_nearby = short(),
            "RequiredPlayerRange" => self.player_range = short(),
            "SpawnRange" => self.range = short(),
            "DisplayEntityWidth" => self.display.0 = float().unwrap_or(self.display.0),
            "DisplayEntityHeight" => self.display.1 = float().unwrap_or(self.display.1),
            "DisplayEntityScale" => self.display.2 = float().unwrap_or(self.display.2),
            _ => {}
        }
    }
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        let mut fields = vec![
            ("id", Tag::string("MobSpawner")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
        ];
        fields.extend(self.save_extra());
        Some(Tag::compound(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spawner_waits_then_restarts_between_its_delays() {
        let mut s = SpawnerTile::with_mob("zombie");
        assert_eq!(s.mob, "minecraft:zombie");
        // 20 ticks d'attente au départ
        for _ in 0..19 {
            assert!(!s.tick_delay());
        }
        assert!(s.tick_delay());
        // Rien n'a pu naître : il réessaie au tick suivant
        assert!(s.tick_delay());
        s.restart(|n| n - 1);
        assert_eq!(s.delay, 799);
        s.restart(|_| 0);
        assert_eq!(s.delay, 200);
        // Réglages absurdes d'un monde : pas de panique
        s.min_delay = 500;
        s.max_delay = 10;
        s.restart(|n| n);
        assert_eq!(s.delay, 500);
    }

    #[test]
    fn a_spawner_keeps_its_settings_like_the_game() {
        let mut s = SpawnerTile::default();
        for (k, v) in [
            ("EntityIdentifier", Tag::string("minecraft:skeleton")),
            ("Delay", Tag::Short(7)),
            ("MinSpawnDelay", Tag::Short(100)),
            ("MaxSpawnDelay", Tag::Short(300)),
            ("SpawnCount", Tag::Short(2)),
            ("MaxNearbyEntities", Tag::Short(9)),
            ("RequiredPlayerRange", Tag::Short(24)),
            ("SpawnRange", Tag::Short(3)),
            ("DisplayEntityScale", Tag::Float(f32::NAN)),
        ] {
            s.load_extra(k, &v);
        }
        assert_eq!(s.mob, "minecraft:skeleton");
        assert_eq!((s.delay, s.min_delay, s.max_delay), (7, 100, 300));
        assert_eq!(s.clamped(), (2, 9, 24, 3));
        assert_eq!(s.display.2, 1.0, "une valeur illisible garde l'ancienne");
        // Ce qui est enregistré se relit à l'identique
        let mut back = SpawnerTile::default();
        for (k, v) in s.save_extra() {
            back.load_extra(k, &v);
        }
        assert_eq!(back.mob, s.mob);
        assert_eq!((back.delay, back.count, back.range), (7, 2, 3));
        // Le jeu reçoit la créature à montrer
        let tag = s.client_tag((1, 2, 3)).unwrap();
        assert_eq!(tag.str_of("EntityIdentifier"), Some("minecraft:skeleton"));
        assert_eq!(tag.str_of("id"), Some("MobSpawner"));
    }
}
