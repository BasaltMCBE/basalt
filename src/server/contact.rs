//! Dégâts de l'environnement : ce qu'un joueur touche ou ce dans quoi il se trouve.
//!
//! - **Cactus** : un demi-cœur à chaque contact (contre ses flancs ou dessus).
//! - **Bloc de magma** : un demi-cœur à qui s'y tient debout, sauf accroupi, avec des bottes
//!   à semelles givrantes ou sous résistance au feu.
//! - **Buisson de baies** : un demi-cœur à qui s'y déplace (pas à qui s'y tient immobile),
//!   dès que le buisson a dépassé sa première pousse.
//! - **Étouffement** : un demi-cœur à qui a la tête dans un bloc plein.
//! - **Gel** : dans la neige poudreuse, un joueur sans pièce d'armure en cuir gèle peu à peu
//!   (7 secondes) ; gelé, il perd un demi-cœur toutes les 2 secondes (règle freezeDamage).
//!   Hors de la neige, il dégèle deux fois plus vite.
//!
//! Comme dans le jeu, ces dégâts reviennent toutes les demi-secondes tant que dure le contact
//! (le serveur fait le tour des joueurs tous les 10 ticks). Seuls les joueurs qui prennent des
//! dégâts (survie, aventure) sont concernés ; le spectateur traverse tout.

use super::*;

/// Demi-largeur de la boîte d'un joueur
const HALF_WIDTH: f32 = 0.3;
/// Hauteur de la boîte d'un joueur : debout, accroupi, à la nage
const HEIGHT: f32 = 1.8;
const SNEAK_HEIGHT: f32 = 1.5;
const SWIM_HEIGHT: f32 = 0.6;
/// Hauteur des yeux au-dessus des pieds, selon la posture
const SNEAK_EYE: f32 = 1.27;
const SWIM_EYE: f32 = 0.4;
/// Le cactus est un peu plus étroit que son bloc (1/16 de chaque côté). Le contact se compte
/// sur la case entière, élargie de `TOUCH` : un joueur arrêté au bord de la case (ou entré
/// de 1/16 dedans) le touche, un joueur à quelques centimètres non.
#[cfg(test)]
const CACTUS_INSET: f32 = 1.0 / 16.0;
const TOUCH: f32 = 0.02;
/// Déplacement minimal entre deux tours pour se piquer à un buisson de baies
const BERRY_MOVE: f32 = 0.05;
/// Tours de suite la tête dans un bloc avant d'étouffer : la position que le serveur connaît a
/// un léger retard sur le jeu, et un joueur qui passe juste sous un plafond n'est pas puni
const WALL_CHECKS: u8 = 2;
/// Ticks passés dans la neige poudreuse avant d'être gelé
const FROZEN: u16 = 140;

/// Ce qui fait mal au contact (voir le module)
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Hazard {
    Cactus,
    Magma,
    Berries,
    Wall,
    /// Une stalactite tombée
    Stalactite,
    /// La pointe d'une stalagmite, à l'arrivée d'une chute
    Stalagmite,
    /// Gelé dans la neige poudreuse (règle freezeDamage)
    Freeze,
}

/// Boîte d'un joueur : (min, max), d'après la position de ses yeux telle que le jeu l'envoie
/// (pieds + 1,62, quelle que soit la posture).
pub(super) fn player_box(
    eye_pos: (f32, f32, f32),
    sneaking: bool,
    swimming: bool,
) -> ((f32, f32, f32), (f32, f32, f32)) {
    let feet = eye_pos.1 - crate::player::EYE_HEIGHT;
    let height = if swimming {
        SWIM_HEIGHT
    } else if sneaking {
        SNEAK_HEIGHT
    } else {
        HEIGHT
    };
    (
        (eye_pos.0 - HALF_WIDTH, feet, eye_pos.2 - HALF_WIDTH),
        (
            eye_pos.0 + HALF_WIDTH,
            feet + height,
            eye_pos.2 + HALF_WIDTH,
        ),
    )
}

/// Hauteur réelle des yeux d'un joueur, selon sa posture.
pub(super) fn real_eye(eye_pos: (f32, f32, f32), sneaking: bool, swimming: bool) -> f32 {
    let feet = eye_pos.1 - crate::player::EYE_HEIGHT;
    feet + if swimming {
        SWIM_EYE
    } else if sneaking {
        SNEAK_EYE
    } else {
        crate::player::EYE_HEIGHT
    }
}

/// La boîte touche-t-elle le cactus de ce bloc ?
pub(super) fn touches_cactus(
    b: ((f32, f32, f32), (f32, f32, f32)),
    (x, y, z): (i32, i32, i32),
) -> bool {
    let (lo, hi) = b;
    let (cx0, cx1) = (x as f32 - TOUCH, x as f32 + 1.0 + TOUCH);
    let (cz0, cz1) = (z as f32 - TOUCH, z as f32 + 1.0 + TOUCH);
    let (cy0, cy1) = (y as f32, y as f32 + 1.0 + TOUCH);
    lo.0 < cx1 && hi.0 > cx0 && lo.2 < cz1 && hi.2 > cz0 && lo.1 < cy1 && hi.1 > cy0
}

/// Blocs pleins dans lesquels on n'étouffe pourtant pas (ils laissent passer l'air ou n'occupent
/// pas toute la case), d'après leur nom.
fn airy(short: &str) -> bool {
    const PARTS: [&str; 26] = [
        "glass",
        "leaves",
        "stairs",
        "fence",
        "_wall",
        "door",
        "pane",
        "bars",
        "chest",
        "sign",
        "banner",
        "scaffolding",
        "piston",
        "cake",
        "ladder",
        "rail",
        "honey",
        "chain",
        "cauldron",
        "anvil",
        "campfire",
        "_head",
        "skull",
        "candle",
        "shulker_box",
        "copper_grate",
    ];
    if short.contains("slab") {
        // (une double dalle est un bloc plein)
        return !short.contains("double_slab");
    }
    PARTS.iter().any(|p| short.contains(p))
        || short.ends_with("_bed")
        || matches!(
            short,
            "bed"
                | "cactus"
                | "slime"
                | "lantern"
                | "soul_lantern"
                | "hopper"
                | "bell"
                | "lectern"
                | "grindstone"
                | "stonecutter_block"
                | "stonecutter"
                | "enchanting_table"
                | "brewing_stand"
                | "end_rod"
                | "flower_pot"
                | "azalea"
                | "flowering_azalea"
                | "big_dripleaf"
                | "pointed_dripstone"
                | "powder_snow"
                | "barrier"
                | "beacon"
                | "conduit"
                | "farmland"
                | "dirt_path"
                | "grass_path"
                | "soul_sand"
                | "mud"
                | "snow_layer"
                | "daylight_detector"
                | "daylight_detector_inverted"
                | "end_portal_frame"
                | "composter"
                | "lightning_rod"
                | "decorated_pot"
                | "sculk_shrieker"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "trial_spawner"
                | "vault"
                | "mob_spawner"
                | "crafter"
                | "heavy_core"
        )
}

impl Server {
    /// Un état de bloc où l'on étouffe la tête dedans : plein, solide, sans jour.
    pub(super) fn suffocates(&self, state: u32) -> bool {
        if state == self.world.air || !self.blocks_movement(state) {
            return false;
        }
        let Some(name) = self.data.as_ref().and_then(|d| d.block_name(state)) else {
            return false;
        };
        // (blocs créés par les plugins : seulement s'ils sont solides, ce qu'a vérifié
        // blocks_movement)
        let short = name.trim_start_matches("minecraft:");
        matches!(self.cell_kind(state), Cell::Solid(h) if h >= 1.0) && !airy(short)
    }

    /// Bloc de ce nom (sans `minecraft:`) à cette position, si le chunk est en mémoire.
    fn block_here(&self, (x, y, z): (i32, i32, i32), short: &str) -> Option<u32> {
        if !crate::world::World::in_bounds(y) {
            return None;
        }
        let state = self.world.get_loaded(x, y, z)?;
        self.block_is(state, &[short]).then_some(state)
    }

    /// Tous les 10 ticks : ce que chaque joueur touche, et ce qu'il lui en coûte.
    pub(super) fn contact_tick(&mut self) {
        let mut hits: Vec<(SocketAddr, Hazard)> = Vec::new();
        let addrs: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| {
                c.joined
                    && c.stage == Stage::InGame
                    && c.dead.is_none()
                    && c.mode.takes_damage()
                    && c.riding.is_none()
                    && c.sleeping.is_none()
            })
            .map(|(a, _)| *a)
            .collect();
        for addr in addrs {
            let Some(c) = self.clients.get(&addr) else {
                continue;
            };
            let (pos, sneaking, swimming, last) = (c.pos, c.sneaking, c.swimming, c.contact_at);
            let b = player_box(pos, sneaking, swimming);
            let moved = last
                .map(|l| {
                    ((pos.0 - l.0).powi(2) + (pos.1 - l.1).powi(2) + (pos.2 - l.2).powi(2)).sqrt()
                        > BERRY_MOVE
                })
                .unwrap_or(false);
            // Les blocs que la boîte (élargie du contact) recouvre
            let (x0, x1) = (
                (b.0 .0 - TOUCH).floor() as i32,
                (b.1 .0 + TOUCH).floor() as i32,
            );
            let (y0, y1) = (
                (b.0 .1 - TOUCH).floor() as i32,
                (b.1 .1 - 0.001).floor() as i32,
            );
            let (z0, z1) = (
                (b.0 .2 - TOUCH).floor() as i32,
                (b.1 .2 + TOUCH).floor() as i32,
            );
            let mut hazard = None;
            'look: for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        if self.block_here((x, y, z), "cactus").is_some()
                            && touches_cactus(b, (x, y, z))
                        {
                            hazard = Some(Hazard::Cactus);
                            break 'look;
                        }
                        if moved && hazard.is_none() {
                            // (le buisson n'a pas de boîte : il pique qui est dedans)
                            let inside = b.0 .0 < x as f32 + 1.0
                                && b.1 .0 > x as f32
                                && b.0 .1 < y as f32 + 1.0
                                && b.1 .1 > y as f32
                                && b.0 .2 < z as f32 + 1.0
                                && b.1 .2 > z as f32;
                            if inside {
                                if let Some(state) = self.block_here((x, y, z), "sweet_berry_bush")
                                {
                                    let grown = self
                                        .data
                                        .as_ref()
                                        .and_then(|d| d.prop(state, "growth"))
                                        .map(|p| matches!(p, crate::data::Prop::Int(g) if g >= 1))
                                        .unwrap_or(true);
                                    if grown {
                                        hazard = Some(Hazard::Berries);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Debout sur du magma (la case sous les pieds, ou celle des pieds pour un bloc
            // un rien enfoncé)
            if hazard.is_none() && !sneaking {
                let feet = b.0 .1;
                let under = (
                    pos.0.floor() as i32,
                    (feet - 0.05).floor() as i32,
                    pos.2.floor() as i32,
                );
                let standing = feet - (under.1 as f32 + 1.0) < 0.1;
                if standing && self.block_here(under, "magma").is_some() {
                    let cold_feet = self
                        .clients
                        .get(&addr)
                        .map(|c| {
                            c.inv.armor.slots[3]
                                .ench
                                .level(crate::item::enchant::FROST_WALKER)
                                > 0
                        })
                        .unwrap_or(false);
                    if !cold_feet && self.effect_level(&addr, effects::FIRE_RESISTANCE) == 0 {
                        hazard = Some(Hazard::Magma);
                    }
                }
            }
            // La tête dans un bloc plein, quelques tours de suite
            let eye = real_eye(pos, sneaking, swimming);
            let head = (
                pos.0.floor() as i32,
                eye.floor() as i32,
                pos.2.floor() as i32,
            );
            let walled = crate::world::World::in_bounds(head.1)
                && self
                    .world
                    .get_loaded(head.0, head.1, head.2)
                    .map(|s| self.suffocates(s))
                    .unwrap_or(false);
            // Dans la neige poudreuse : il gèle (sauf en cuir ou en feu), sinon il dégèle
            let mut snowed = false;
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        let inside = b.0 .0 < x as f32 + 1.0
                            && b.1 .0 > x as f32
                            && b.0 .2 < z as f32 + 1.0
                            && b.1 .2 > z as f32;
                        snowed |= inside && self.block_here((x, y, z), "powder_snow").is_some();
                    }
                }
            }
            let leather = self
                .clients
                .get(&addr)
                .map(|c| {
                    c.inv.armor.slots.iter().any(|s| {
                        !s.is_empty()
                            && self
                                .data
                                .as_ref()
                                .and_then(|d| d.item_by_id(s.id))
                                .map(|i| i.name.starts_with("minecraft:leather_"))
                                .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            let burning = self
                .clients
                .get(&addr)
                .map(|c| c.burn_until > self.tick)
                .unwrap_or(false);
            let tick = self.tick;
            if let Some(c) = self.clients.get_mut(&addr) {
                c.frozen = if snowed && !leather && !burning {
                    (c.frozen + 10).min(FROZEN)
                } else {
                    c.frozen.saturating_sub(20)
                };
                if hazard.is_none() && c.frozen >= FROZEN && tick % 40 < 10 {
                    hazard = Some(Hazard::Freeze);
                }
            }
            if let Some(c) = self.clients.get_mut(&addr) {
                c.contact_at = Some(pos);
                c.in_wall = if walled {
                    c.in_wall.saturating_add(1)
                } else {
                    0
                };
                if hazard.is_none() && c.in_wall >= WALL_CHECKS {
                    hazard = Some(Hazard::Wall);
                }
            }
            if let Some(h) = hazard {
                hits.push((addr, h));
            }
        }
        for (addr, hazard) in hits {
            self.hurt(&addr, 1.0, Cause::Block(hazard));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cactus_is_touched_from_its_sides_and_its_top_only() {
        // Pieds au sol (y = 64), cactus en (1, 64, 0) : le joueur collé à son flanc ouest
        let against = (
            1.0 + CACTUS_INSET - HALF_WIDTH,
            64.0 + crate::player::EYE_HEIGHT,
            0.5,
        );
        assert!(touches_cactus(
            player_box(against, false, false),
            (1, 64, 0)
        ));
        // Arrêté au bord de la case : touché aussi
        let edge = (1.0 - HALF_WIDTH, against.1, against.2);
        assert!(touches_cactus(player_box(edge, false, false), (1, 64, 0)));
        // À dix centimètres de la case : rien
        let apart = (edge.0 - 0.1, against.1, against.2);
        assert!(!touches_cactus(player_box(apart, false, false), (1, 64, 0)));
        // Debout dessus
        let on_top = (1.5, 65.0 + crate::player::EYE_HEIGHT, 0.5);
        assert!(touches_cactus(player_box(on_top, false, false), (1, 64, 0)));
        // Un bloc au-dessus du cactus : rien
        let above = (1.5, 65.5 + crate::player::EYE_HEIGHT, 0.5);
        assert!(!touches_cactus(player_box(above, false, false), (1, 64, 0)));
        // En coin, en diagonale à distance : rien
        let corner = (0.5, 64.0 + crate::player::EYE_HEIGHT, -0.5);
        assert!(!touches_cactus(
            player_box(corner, false, false),
            (1, 64, 0)
        ));
    }

    #[test]
    fn the_eyes_follow_the_posture() {
        let pos = (0.0, 64.0 + crate::player::EYE_HEIGHT, 0.0);
        assert!((real_eye(pos, false, false) - (64.0 + crate::player::EYE_HEIGHT)).abs() < 1e-4);
        // Accroupi sous une dalle à 1,5 bloc, ou à la nage dans un passage d'un bloc : la
        // tête reste dans la case libre
        assert_eq!(real_eye(pos, true, false).floor(), 65.0);
        assert_eq!(real_eye(pos, false, true).floor(), 64.0);
    }

    #[test]
    fn only_full_blocks_choke() {
        for name in [
            "glass",
            "oak_leaves",
            "oak_stairs",
            "oak_fence",
            "chest",
            "stone_slab",
            "cobblestone_wall",
            "iron_bars",
            "oak_door",
            "barrier",
            "soul_sand",
            "powder_snow",
        ] {
            assert!(airy(name), "{}", name);
        }
        for name in [
            "stone",
            "dirt",
            "sand",
            "gravel",
            "oak_planks",
            "white_wool",
            "obsidian",
            "netherrack",
            "oak_double_slab",
            "bedrock",
            "sea_lantern",
            "jack_o_lantern",
            "redstone_block",
        ] {
            assert!(!airy(name), "{}", name);
        }
    }
}
