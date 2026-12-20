//! Ce qu'une créature sait de ce qui l'entoure : lumière, sol, cases libres, eau, lave,
//! barrières.

use super::*;

impl Server {
    /// Bloc à une position, sans jamais faire générer de terrain dans le tick : un chunk pas
    /// encore prêt compte comme un mur de pierre (la génération d'un chunk, surtout s'il
    /// contient une grande structure, prend jusqu'à plusieurs dixièmes de seconde).
    pub(in crate::server) fn mob_get(&self, x: i32, y: i32, z: i32) -> u32 {
        if self.world.is_ready(x >> 4, z >> 4) {
            self.world.get(x, y, z)
        } else {
            self.world.generator().blocks.stone
        }
    }

    /// Ce qu'un bloc fait à la lumière (voir `world/light.rs`).
    pub(in crate::server) fn light_cell(&self, state: u32) -> crate::world::light::Cell {
        use crate::world::light::Cell;
        let gen = self.world.generator();
        if state == gen.blocks.air {
            return Cell::CLEAR;
        }
        if state == gen.blocks.water {
            return Cell { emit: 0, damp: 2 };
        }
        let Some(d) = self.data.as_ref() else {
            return Cell::OPAQUE;
        };
        let Some(name) = d.block_name(state) else {
            return Cell::OPAQUE;
        };
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let props = d.block_props(name);
        let emit = props.map(|p| p.light).unwrap_or(0);
        // Les feuilles, la toile et la glace retiennent un peu ; le reste laisse passer ou arrête
        let damp = if short.contains("leaves")
            || short == "web"
            || short == "ice"
            || short == "frosted_ice"
        {
            1
        } else if short.contains("water") {
            2
        } else {
            match props {
                Some(p) if p.opacity >= 1.0 => 15,
                Some(_) => 0,
                // Bloc absent de la table du jeu : ce que l'on traverse laisse passer
                None if self.npc_passable(state) => 0,
                None => 15,
            }
        };
        Cell { emit, damp }
    }

    /// Lumière reçue à un endroit : celle des blocs lumineux, et celle du ciel en plein jour.
    pub(in crate::server) fn light_at(&self, x: i32, y: i32, z: i32) -> crate::world::light::Light {
        // Les mêmes blocs reviennent sans cesse : leur fiche n'est lue qu'une fois par question
        let known: std::cell::RefCell<HashMap<u32, crate::world::light::Cell>> =
            std::cell::RefCell::new(HashMap::new());
        let of = |s: u32| {
            *known
                .borrow_mut()
                .entry(s)
                .or_insert_with(|| self.light_cell(s))
        };
        let air = self.world.generator().blocks.air;
        let cell = |x: i32, y: i32, z: i32| of(self.mob_get(x, y, z));
        let top = |x: i32, z: i32| {
            if !self.world.is_ready(x >> 4, z >> 4) {
                return crate::world::MAX_Y;
            }
            self.world.highest(x, z, &|s| s != air && of(s).damp > 0)
        };
        crate::world::light::light_at((x, y, z), &cell, &top)
    }

    /// Un monstre peut-il apparaître ici ? Aucune lumière de bloc (une torche suffit à
    /// l'empêcher), et peu de lumière du ciel : la nuit partout, le jour à l'abri seulement.
    pub(super) fn dark_for_monsters(&self, x: i32, y: i32, z: i32, night: bool) -> bool {
        // (en plein jour et à ciel ouvert : inutile de chercher des torches)
        let air = self.world.generator().blocks.air;
        if !night
            && y > self
                .world
                .highest(x, z, &|s| s != air && self.light_cell(s).damp > 0)
        {
            return false;
        }
        let light = self.light_at(x, y, z);
        light.block == 0 && light.sky_now(night) <= 7
    }

    /// Premier sol sous une hauteur donnée (12 blocs au plus), avec deux blocs libres
    /// au-dessus : un endroit où tenir debout dans une grotte.
    pub(super) fn floor_below(&self, x: i32, from: i32, z: i32) -> Option<i32> {
        let water = self.world.generator().blocks.water;
        let top = from.min(crate::world::MAX_Y - 2);
        let bottom = (from - 12).max(crate::world::MIN_Y + 1);
        // (parti de la roche : il n'y a pas de sol à chercher)
        if !self.mob_free(x, top, z) || !self.world.is_ready(x >> 4, z >> 4) {
            return None;
        }
        let mut y = top;
        while y > bottom {
            if !self.mob_free(x, y - 1, z) {
                let dry = self.mob_get(x, y, z) != water && self.mob_get(x, y - 1, z) != water;
                return (dry && self.mob_free(x, y + 1, z)).then_some(y);
            }
            y -= 1;
        }
        None
    }

    /// Un bloc que l'on traverse (air, herbe haute, fleur, eau…).
    pub(in crate::server) fn mob_free(&self, x: i32, y: i32, z: i32) -> bool {
        let s = self.mob_get(x, y, z);
        let p = &self.world.generator().blocks;
        // (herbes marines et laminaires se traversent comme l'eau qui les contient ; un tapis,
        // un lit ou une dalle basse ne remplit pas son bloc : on y entre, et on se tient dessus)
        s == p.water
            || p.aquatic.contains(&s)
            || self.npc_passable(s)
            || self.low_top(s).is_some()
            || self.no_collision(s)
    }

    /// Bloc sans collision pour une créature (plaque de pression, panneau, bannière…, et bloc
    /// de plugin créé avec `solid = false` : une fleur ou une herbe se traverse, comme celles du
    /// jeu, au lieu de servir de marche).
    pub(in crate::server) fn no_collision(&self, state: u32) -> bool {
        self.data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .map(|n| match n.strip_prefix("minecraft:") {
                Some(short) => crate::block::shape::no_collision(short),
                None => crate::block::custom::passable(n),
            })
            .unwrap_or(false)
    }

    /// Hauteur du dessus d'un bloc bas (tapis, neige, lit, dalle du bas, trappe fermée…), en
    /// fraction de bloc : voir `block::shape::low_top`.
    pub(in crate::server) fn low_top(&self, state: u32) -> Option<f32> {
        let d = self.data.as_ref()?;
        let name = d.block_name(state)?;
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        crate::block::shape::low_top(short, &|k| d.prop(state, k))
    }

    /// Bloc sur lequel une créature ne grimpe pas d'un saut : barrières et murets (trop hauts
    /// dans le jeu), portillons, trappes, portes, vitres et barreaux (trop minces pour s'y
    /// tenir). Sans cela, elle se retrouvait perchée dessus, comme en l'air.
    pub(super) fn no_step(&self, x: i32, y: i32, z: i32) -> bool {
        let s = self.mob_get(x, y, z);
        self.data
            .as_ref()
            .and_then(|d| d.block_name(s))
            .map(|n| {
                n.contains("fence")
                    || n.ends_with("_wall")
                    || n.contains("trapdoor")
                    || n.contains("door")
                    || n.contains("_pane")
                    || n.contains("iron_bars")
            })
            .unwrap_or(false)
    }

    /// Comme `mob_free`, mais une porte en bois laisse aussi passer (`doors` : un villageois).
    pub(super) fn mob_pass(&self, doors: bool, x: i32, y: i32, z: i32) -> bool {
        self.mob_free(x, y, z) || (doors && self.wood_door(x, y, z))
    }

    pub(super) fn mob_water(&self, x: f32, y: f32, z: f32) -> bool {
        let s = self.mob_get(x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let p = &self.world.generator().blocks;
        s == p.water
            || p.aquatic.contains(&s)
            || (s != self.world.air && self.bubble_drag(s).is_some())
    }

    /// Une créature haute de `tall` blocs peut-elle se tenir dans cette case (les pieds en
    /// `y`) ? Il faut un sol ferme dessous (ni eau, ni barrière ou trappe) et `tall` cases
    /// libres ; une porte en bois compte comme libre.
    pub(super) fn stands(&self, x: i32, y: i32, z: i32, tall: i32) -> bool {
        (0..tall).all(|h| self.mob_pass(true, x, y + h, z))
            && !self.mob_pass(true, x, y - 1, z)
            && !self.no_step(x, y - 1, z)
    }

    /// L'arpenteur marche sur la lave comme sur un sol (« walk_on_lava » des fiches du jeu).
    pub(super) fn lava_walk(&self, m: &mut Mob) {
        if m.species != Species::Strider {
            return;
        }
        let lava = |s: &Self, y: i32| {
            s.block_name_of(s.mob_get(m.pos.0.floor() as i32, y, m.pos.2.floor() as i32))
                .map(|n| n.contains("lava"))
                .unwrap_or(false)
        };
        let mut y = (m.pos.1 - 0.01).floor() as i32;
        if !lava(self, y) {
            return;
        }
        for _ in 0..3 {
            if lava(self, y + 1) {
                y += 1;
            }
        }
        m.pos.1 = (y + 1) as f32;
        m.vel.1 = m.vel.1.max(0.0);
        m.on_ground = true;
    }

    /// Hauteur du sol sous un point (32 blocs au plus bas ; sinon le point lui-même).
    pub(super) fn ground_under(&self, p: (f32, f32, f32)) -> f32 {
        let (x, z) = (p.0.floor() as i32, p.2.floor() as i32);
        let top = p.1.floor() as i32;
        (0..32)
            .map(|d| top - d)
            .find(|y| !self.mob_free(x, *y - 1, z))
            .map(|y| y as f32)
            .unwrap_or(p.1)
    }

    /// Nom du bloc de cet état.
    pub(super) fn block_name_of(&self, state: u32) -> Option<String> {
        self.data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .map(|n| n.to_string())
    }

    /// Une barrière (pas un portillon) : on peut y attacher une laisse.
    pub(in crate::server) fn is_fence(&self, state: u32) -> bool {
        self.data
            .as_ref()
            .and_then(|d| d.block_name(state))
            .map(|n| n.ends_with("fence") && !n.contains("gate"))
            .unwrap_or(false)
    }
}
