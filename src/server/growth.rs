//! Plantes et blocs qui changent d'eux-mêmes au fil des ticks aléatoires, en plus des
//! cultures de `nature.rs` : bambou, varech, lianes, cacao, chorus, lianes des grottes,
//! lianes du Nether, champignons, améthyste ; coraux qui meurent hors de l'eau ; éponge qui
//! boit l'eau autour d'elle.

use super::*;

/// Hauteur maximale d'une tige de bambou et âge maximal du varech et des lianes
const BAMBOO_MAX: usize = 16;
const PLANT_AGE_MAX: i32 = 25;
/// Rayon et nombre de blocs d'eau qu'une éponge boit, comme dans le jeu
const SPONGE_REACH: i32 = 6;
const SPONGE_MAX: usize = 65;

impl Server {
    /// Tick aléatoire d'un bloc que `nature.rs` ne fait pas pousser. `name` : sans
    /// `minecraft:`.
    pub(super) fn plant_tick(
        &mut self,
        d: &crate::data::GameData,
        name: &str,
        state: u32,
        (x, y, z): (i32, i32, i32),
    ) {
        let air = self.world.air;
        let int = |key: &str| match d.prop(state, key) {
            Some(Prop::Int(v)) => v,
            _ => 0,
        };
        let top = y < 318;
        match name {
            "bamboo"
                if self.cfg.vanilla.crop_growth
                    && top
                    && int("age_bit") == 0
                    && self.world.get(x, y + 1, z) == air
                    && self.mob_rng.below(3) == 0 =>
            {
                let height = 1
                    + (1..BAMBOO_MAX as i32)
                        .take_while(|h| {
                            d.block_name(self.world.get(x, y - h, z)) == Some("minecraft:bamboo")
                        })
                        .count();
                if height >= BAMBOO_MAX {
                    return;
                }
                let thick = if height >= 4 { "thick" } else { "thin" };
                let stalk = |leaves: &str| {
                    d.state_from_spec(&format!(
                        "minecraft:bamboo[bamboo_leaf_size={},bamboo_stalk_thickness={}]",
                        leaves, thick
                    ))
                };
                if let Some(new_top) = stalk("large_leaves") {
                    if self.grow_to((x, y + 1, z), new_top) {
                        if let Some(s) = stalk("small_leaves") {
                            self.grow_to((x, y, z), s);
                        }
                        if height >= 2 {
                            if let Some(s) = stalk("no_leaves") {
                                self.grow_to((x, y - 1, z), s);
                            }
                        }
                    }
                }
            }
            "bamboo_sapling"
                if self.cfg.vanilla.crop_growth
                    && top
                    && self.world.get(x, y + 1, z) == air
                    && self.mob_rng.below(3) == 0 =>
            {
                if let (Some(base), Some(shoot)) = (
                    d.state_from_spec("minecraft:bamboo[bamboo_leaf_size=no_leaves]"),
                    d.state_from_spec("minecraft:bamboo[bamboo_leaf_size=small_leaves]"),
                ) {
                    if self.grow_to((x, y + 1, z), shoot) {
                        self.grow_to((x, y, z), base);
                    }
                }
            }
            // Varech : sous l'eau, un brin de plus au-dessus (14 % des ticks)
            "kelp"
                if self.cfg.vanilla.crop_growth
                    && top
                    && int("kelp_age") < PLANT_AGE_MAX
                    && self.is_water(self.world.get(x, y + 1, z))
                    && self.mob_rng.below(100) < 14 =>
            {
                if let Some(next) =
                    d.with_props(state, &[("kelp_age", Prop::Int(int("kelp_age") + 1))])
                {
                    self.grow_to((x, y + 1, z), next);
                }
            }
            // Lianes du Nether : vers le haut (torses) ou vers le bas (pleureuses), 10 %
            "twisting_vines" | "weeping_vines"
                if self.cfg.vanilla.crop_growth && self.mob_rng.below(10) == 0 =>
            {
                let key = format!("{}_age", name);
                let age = int(&key);
                let dy = if name == "twisting_vines" { 1 } else { -1 };
                if age < PLANT_AGE_MAX
                    && crate::world::World::in_bounds(y + dy)
                    && self.world.get(x, y + dy, z) == air
                {
                    if let Some(next) = d.with_props(state, &[(key.as_str(), Prop::Int(age + 1))]) {
                        self.grow_to((x, y + dy, z), next);
                    }
                }
            }
            // Lianes des grottes : vers le bas, parfois avec des baies lumineuses
            "cave_vines" | "cave_vines_head_with_berries"
                if self.cfg.vanilla.crop_growth && self.mob_rng.below(10) == 0 =>
            {
                let age = int("growing_plant_age");
                if age < PLANT_AGE_MAX
                    && crate::world::World::in_bounds(y - 1)
                    && self.world.get(x, y - 1, z) == air
                {
                    let kind = if self.mob_rng.below(100) < 11 {
                        "cave_vines_head_with_berries"
                    } else {
                        "cave_vines"
                    };
                    if let Some(next) = d.state_from_spec(&format!(
                        "minecraft:{}[growing_plant_age={}]",
                        kind,
                        age + 1
                    )) {
                        self.grow_to((x, y - 1, z), next);
                    }
                }
            }
            // Lianes : elles descendent d'un bloc dans le vide, de temps en temps
            "vine"
                if self.cfg.vanilla.crop_growth
                    && int("vine_direction_bits") != 0
                    && self.mob_rng.below(4) == 0 =>
            {
                if crate::world::World::in_bounds(y - 1) && self.world.get(x, y - 1, z) == air {
                    self.grow_to((x, y - 1, z), state);
                }
            }
            // Cacao : trois stades
            "cocoa"
                if self.cfg.vanilla.crop_growth && int("age") < 2 && self.mob_rng.below(5) == 0 =>
            {
                if let Some(next) = d.with_props(state, &[("age", Prop::Int(int("age") + 1))]) {
                    self.grow_to((x, y, z), next);
                }
            }
            // Fleur de chorus : elle monte en laissant une tige, et vieillit jusqu'à se faner
            "chorus_flower"
                if self.cfg.vanilla.crop_growth
                    && int("age") < 5
                    && top
                    && self.mob_rng.below(4) == 0 =>
            {
                let age = int("age");
                let clear = self.world.get(x, y + 1, z) == air
                    && y < 317
                    && self.world.get(x, y + 2, z) == air;
                let tall = (1..5)
                    .take_while(|h| {
                        d.block_name(self.world.get(x, y - h, z)) == Some("minecraft:chorus_plant")
                    })
                    .count();
                if clear && tall < 4 {
                    let stem = d.state_from_spec("minecraft:chorus_plant[minecraft:connection_up=1,minecraft:connection_down=1]");
                    if let Some(stem) = stem {
                        if self.grow_to((x, y + 1, z), state) {
                            self.grow_to((x, y, z), stem);
                        }
                    }
                } else if let Some(next) = d.with_props(state, &[("age", Prop::Int(age + 1))]) {
                    self.grow_to((x, y, z), next);
                }
            }
            // Champignons : ils gagnent un coin sombre voisin, cinq au plus alentour
            "brown_mushroom" | "red_mushroom" if self.mob_rng.below(25) == 0 => {
                self.mushroom_spread(d, state, (x, y, z))
            }
            // Améthyste bourgeonnante : un bourgeon naît sur une face libre, puis grandit
            "budding_amethyst" if self.mob_rng.below(5) == 0 => self.amethyst_tick(d, (x, y, z)),
            _ if name.contains("coral") && !name.starts_with("dead_") => {
                self.coral_tick(d, name, state, (x, y, z))
            }
            "sponge" => {
                self.sponge_absorb((x, y, z));
            }
            _ => {}
        }
    }

    fn mushroom_spread(
        &mut self,
        d: &crate::data::GameData,
        state: u32,
        (x, y, z): (i32, i32, i32),
    ) {
        let mut near = 0;
        for dx in -4..=4 {
            for dy in -1..=1 {
                for dz in -4..=4 {
                    if self.world.get(x + dx, y + dy, z + dz) == state {
                        near += 1;
                    }
                }
            }
        }
        if near >= 5 {
            return;
        }
        let spot = (
            x + self.mob_rng.below(3) as i32 - 1,
            y + self.mob_rng.below(2) as i32 - self.mob_rng.below(2) as i32,
            z + self.mob_rng.below(3) as i32 - 1,
        );
        if !crate::world::World::in_bounds(spot.1)
            || !self.world.is_ready(spot.0 >> 4, spot.2 >> 4)
            || self.world.get(spot.0, spot.1, spot.2) != self.world.air
        {
            return;
        }
        if self.light_at(spot.0, spot.1, spot.2).block >= 13 || !self.can_stand(state, spot) {
            return;
        }
        let _ = d;
        self.grow_to(spot, state);
    }

    fn amethyst_tick(&mut self, d: &crate::data::GameData, (x, y, z): (i32, i32, i32)) {
        const FACES: [((i32, i32, i32), &str); 6] = [
            ((0, 1, 0), "up"),
            ((0, -1, 0), "down"),
            ((0, 0, -1), "north"),
            ((0, 0, 1), "south"),
            ((-1, 0, 0), "west"),
            ((1, 0, 0), "east"),
        ];
        const STAGES: [&str; 4] = [
            "small_amethyst_bud",
            "medium_amethyst_bud",
            "large_amethyst_bud",
            "amethyst_cluster",
        ];
        let (off, face) = FACES[self.mob_rng.below(6) as usize];
        let spot = (x + off.0, y + off.1, z + off.2);
        if !crate::world::World::in_bounds(spot.1) {
            return;
        }
        let here = self.world.get(spot.0, spot.1, spot.2);
        let next = if here == self.world.air || self.is_water(here) {
            Some(STAGES[0])
        } else {
            let name = d
                .block_name(here)
                .unwrap_or("")
                .trim_start_matches("minecraft:");
            let facing = d.prop(here, "minecraft:block_face") == Some(Prop::Str(face.to_string()));
            STAGES
                .iter()
                .position(|s| *s == name)
                .filter(|i| *i < 3 && facing)
                .map(|i| STAGES[i + 1])
        };
        if let Some(stage) = next.and_then(|n| {
            d.state_from_spec(&format!("minecraft:{}[minecraft:block_face={}]", n, face))
        }) {
            self.grow_to(spot, stage);
        }
    }

    /// Un corail sans eau autour de lui meurt.
    fn coral_tick(
        &mut self,
        d: &crate::data::GameData,
        name: &str,
        state: u32,
        (x, y, z): (i32, i32, i32),
    ) {
        let wet = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ]
        .iter()
        .any(|(dx, dy, dz)| {
            let s = self.world.get(x + dx, y + dy, z + dz);
            self.is_water(s)
                || d.block_name(s)
                    .map(|n| {
                        matches!(
                            n.trim_start_matches("minecraft:"),
                            "kelp" | "seagrass" | "bubble_column"
                        )
                    })
                    .unwrap_or(false)
        });
        if wet {
            return;
        }
        if let Some(dead) = d.renamed(state, &format!("minecraft:dead_{}", name)) {
            self.grow_to((x, y, z), dead);
        }
    }

    /// Une éponge sèche boit l'eau autour d'elle (65 blocs, à 6 blocs de marche au plus) et
    /// devient mouillée. Vrai si elle a bu.
    pub(super) fn sponge_absorb(&mut self, (x, y, z): (i32, i32, i32)) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let air = self.world.air;
        let mut seen = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::from([((x, y, z), 0)]);
        let mut drunk = Vec::new();
        seen.insert((x, y, z));
        while let Some((p, dist)) = queue.pop_front() {
            if drunk.len() >= SPONGE_MAX || dist >= SPONGE_REACH {
                continue;
            }
            for (dx, dy, dz) in [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let n = (p.0 + dx, p.1 + dy, p.2 + dz);
                if !crate::world::World::in_bounds(n.1) || !seen.insert(n) {
                    continue;
                }
                let s = self.world.get(n.0, n.1, n.2);
                let short = d
                    .block_name(s)
                    .unwrap_or("")
                    .trim_start_matches("minecraft:");
                if self.is_water(s)
                    || matches!(
                        short,
                        "kelp" | "seagrass" | "tall_seagrass" | "bubble_column"
                    )
                {
                    drunk.push(n);
                    if drunk.len() < SPONGE_MAX {
                        queue.push_back((n, dist + 1));
                    }
                }
            }
        }
        if drunk.is_empty() {
            return false;
        }
        for p in drunk {
            self.change_block(p, air);
        }
        if let Some(wet) = d.default_state("minecraft:wet_sponge") {
            self.change_block((x, y, z), wet);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dead_corals_exist_for_every_living_one() {
        let Ok(d) = crate::data::GameData::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
        ) else {
            return;
        };
        for name in d.block_name_list() {
            let short = name.trim_start_matches("minecraft:");
            if short.contains("coral") && !short.starts_with("dead_") && !short.contains("double") {
                assert!(
                    d.default_state(&format!("minecraft:dead_{}", short))
                        .is_some(),
                    "dead_{} manque",
                    short
                );
            }
        }
        for spec in [
            "minecraft:bamboo[bamboo_leaf_size=large_leaves,bamboo_stalk_thickness=thick]",
            "minecraft:cave_vines_head_with_berries[growing_plant_age=3]",
            "minecraft:medium_amethyst_bud[minecraft:block_face=up]",
            "minecraft:chorus_plant[minecraft:connection_up=1,minecraft:connection_down=1]",
        ] {
            assert!(d.state_from_spec(spec).is_some(), "{}", spec);
        }
    }
}
