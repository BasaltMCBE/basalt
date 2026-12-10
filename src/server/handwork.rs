//! Outils et objets qui transforment un bloc d'un clic droit, et le cuivre qui vieillit.
//!
//! - **Hache** : elle écorce les bûches, les bois, les tiges et le bloc de bambou ; sur le
//!   cuivre, elle ôte la cire, sinon elle gratte un stade d'oxydation.
//! - **Pelle** : un chemin sur l'herbe, la terre, le mycélium, le podzol ; elle éteint un
//!   feu de camp.
//! - **Rayon de miel** : il cire le cuivre, qui ne vieillit plus.
//! - **Cuivre** : au fil des ticks aléatoires, il passe de neuf à exposé, altéré puis oxydé,
//!   d'autant plus lentement que ses voisins sont plus jeunes que lui (règle du jeu).

use std::net::SocketAddr;

use super::*;

/// Stades d'oxydation du cuivre, du neuf à l'oxydé.
const STAGES: [&str; 4] = ["", "exposed_", "weathered_", "oxidized_"];

/// Un bloc de cuivre qui vieillit : (ciré, stade, cœur du nom). Le cœur est le nom sans la
/// cire ni le stade (`cut_copper_slab`, `copper_door`, `copper` pour le bloc plein). Le nom
/// n'est pas vérifié ici : `copper_name` puis les données du jeu le font.
pub(super) fn copper_parts(short: &str) -> Option<(bool, u8, String)> {
    let (waxed, rest) = match short.strip_prefix("waxed_") {
        Some(r) => (true, r),
        None => (false, short),
    };
    let (stage, core) = STAGES
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(i, p)| rest.strip_prefix(p).map(|c| (i as u8, c)))
        .unwrap_or((0, rest));
    let core = if core == "copper_block" {
        "copper"
    } else {
        core
    };
    // (minerai, bloc de cuivre brut, torche : ce n'est pas du cuivre qui vieillit)
    if !(core.contains("copper") || core == "lightning_rod")
        || core.contains("ore")
        || core.starts_with("raw_")
        || core == "copper_torch"
    {
        return None;
    }
    Some((waxed, stage, core.to_string()))
}

/// Nom (sans `minecraft:`) du bloc de cuivre de ce cœur, à ce stade, ciré ou non.
pub(super) fn copper_name(waxed: bool, stage: u8, core: &str) -> String {
    let core = if core == "copper" && !waxed && stage == 0 {
        "copper_block"
    } else {
        core
    };
    format!(
        "{}{}{}",
        if waxed { "waxed_" } else { "" },
        STAGES[(stage as usize).min(3)],
        core
    )
}

/// Le bloc que donne un coup de hache sur celui-ci (sans `minecraft:`), avec le bruit
/// joué : écorce ôtée, cire ôtée, oxydation grattée. None si la hache n'y fait rien.
pub(super) fn axe_result(d: &crate::data::GameData, short: &str) -> Option<(String, &'static str)> {
    let exists = |n: &str| d.default_state(&format!("minecraft:{}", n)).is_some();
    if !short.starts_with("stripped_")
        && (short.ends_with("_log")
            || short.ends_with("_wood")
            || short.ends_with("_hyphae")
            || matches!(short, "crimson_stem" | "warped_stem" | "bamboo_block"))
    {
        let bare = format!("stripped_{}", short);
        return exists(&bare).then_some((bare, "item.use.on"));
    }
    let (waxed, stage, core) = copper_parts(short)?;
    let (next, sound) = if waxed {
        (copper_name(false, stage, &core), "copper.wax.off")
    } else if stage > 0 {
        (copper_name(false, stage - 1, &core), "scrape")
    } else {
        return None;
    };
    exists(&next).then_some((next, sound))
}

/// Le bloc ciré par un rayon de miel (sans `minecraft:`), s'il y en a un.
pub(super) fn waxed_result(d: &crate::data::GameData, short: &str) -> Option<String> {
    let (waxed, stage, core) = copper_parts(short)?;
    if waxed {
        return None;
    }
    let next = copper_name(true, stage, &core);
    d.default_state(&format!("minecraft:{}", next))
        .is_some()
        .then_some(next)
}

/// Blocs dont la pelle fait un chemin.
fn makes_path(short: &str) -> bool {
    matches!(
        short,
        "grass_block"
            | "dirt"
            | "coarse_dirt"
            | "mycelium"
            | "podzol"
            | "dirt_with_roots"
            | "rooted_dirt"
    )
}

impl Server {
    /// Clic droit sur un bloc avec une hache, une pelle ou un rayon de miel. Vrai si le clic a
    /// été pris ici (même s'il ne change rien parce qu'il se répète trop vite).
    pub(super) fn tool_on_block(&mut self, addr: &SocketAddr, (x, y, z): (i32, i32, i32)) -> bool {
        let Some(d) = self.data.clone() else {
            return false;
        };
        let Some(c) = self
            .clients
            .get(addr)
            .filter(|c| c.joined && c.dead.is_none() && c.mode.can_build())
        else {
            return false;
        };
        let held = self.held_name(c);
        let survival = c.mode.takes_damage();
        let state = self.world.get(x, y, z);
        let Some(short) = d
            .block_name(state)
            .map(|n| n.trim_start_matches("minecraft:").to_string())
        else {
            return false;
        };
        let air = self.world.air;
        let (next, sound, wears, consumes) = if held.ends_with("_axe") {
            let Some((name, sound)) = axe_result(&d, &short) else {
                return false;
            };
            (name, sound, true, false)
        } else if held.ends_with("_shovel") {
            if makes_path(&short) {
                if y >= 319 || self.world.get(x, y + 1, z) != air {
                    return false;
                }
                ("grass_path".to_string(), "item.use.on", true, false)
            } else if (short == "campfire" || short == "soul_campfire")
                && d.prop(state, "extinguished") == Some(Prop::Int(0))
            {
                let Some(out) = d.with_props(state, &[("extinguished", Prop::Int(1))]) else {
                    return false;
                };
                let done = self.finish_handwork(
                    addr,
                    (x, y, z),
                    out,
                    "extinguish.fire",
                    true,
                    false,
                    survival,
                );
                self.campfire_lit((x, y, z), false);
                return done;
            } else {
                return false;
            }
        } else if held == "honeycomb" {
            let Some(name) = waxed_result(&d, &short) else {
                return false;
            };
            (name, "copper.wax.on", false, true)
        } else {
            return false;
        };
        let Some(out) = d.renamed(state, &format!("minecraft:{}", next)) else {
            return false;
        };
        self.finish_handwork(addr, (x, y, z), out, sound, wears, consumes, survival)
    }

    /// Le bloc transformé : il change pour tous, le bruit part, l'outil s'use ou l'objet est
    /// consommé (hors créatif). Le jeu répète le clic tant que le bouton est tenu : un seul
    /// changement par appui.
    #[allow(clippy::too_many_arguments)]
    fn finish_handwork(
        &mut self,
        addr: &SocketAddr,
        (x, y, z): (i32, i32, i32),
        out: u32,
        sound: &str,
        wears: bool,
        consumes: bool,
        survival: bool,
    ) -> bool {
        let now = self.tick;
        match self.clients.get_mut(addr) {
            Some(c) => {
                let gap = now.saturating_sub(c.last_toggle);
                c.last_toggle = now;
                if gap < 5 {
                    return true;
                }
            }
            None => return false,
        }
        // (les plugins ont déjà pu refuser le clic : événement « block_click » ; le bloc
        // changé passe aussi par eux, comme une pose)
        if !self.player_alters_block(addr, (x, y, z), out) {
            return true;
        }
        self.change_block((x, y, z), out);
        let centre = (x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        let data = if sound == "item.use.on" {
            out as i32
        } else {
            -1
        };
        self.send_near(
            centre,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound_with(sound, centre, data, "", false, -1),
        );
        if survival {
            if wears {
                self.wear_held(addr, crate::item::Usage::Mine);
            } else if consumes {
                if let Some(c) = self.clients.get_mut(addr) {
                    c.inv.consume_held();
                    c.inv_touched = true;
                }
                self.send_inventory(addr);
                self.show_held(addr);
            }
        }
        true
    }

    /// Tick aléatoire sur un bloc de cuivre non ciré : il gagne parfois un stade
    /// d'oxydation. Comme dans le jeu : une chance sur ~17,6, puis la part des voisins (à
    /// moins de 4 blocs de marche) plus vieux que lui ; un voisin plus jeune l'en empêche.
    pub(super) fn copper_ageing(
        &mut self,
        d: &crate::data::GameData,
        state: u32,
        (x, y, z): (i32, i32, i32),
        short: &str,
    ) {
        let Some((false, stage, core)) = copper_parts(short) else {
            return;
        };
        if stage >= 3 || self.mob_rng.below(1125) >= 64 {
            return;
        }
        let (mut older, mut same) = (0u32, 0u32);
        for dx in -4i32..=4 {
            for dy in -4i32..=4 {
                for dz in -4i32..=4 {
                    let far = dx.abs() + dy.abs() + dz.abs();
                    if far == 0
                        || far > 4
                        || !crate::world::World::in_bounds(y + dy)
                        || !self.world.is_ready((x + dx) >> 4, (z + dz) >> 4)
                    {
                        continue;
                    }
                    let other = self.world.get(x + dx, y + dy, z + dz);
                    let Some(n) = d.block_name(other) else {
                        continue;
                    };
                    let Some((false, s, _)) = copper_parts(n.trim_start_matches("minecraft:"))
                    else {
                        continue;
                    };
                    match s.cmp(&stage) {
                        std::cmp::Ordering::Less => return,
                        std::cmp::Ordering::Greater => older += 1,
                        std::cmp::Ordering::Equal => same += 1,
                    }
                }
            }
        }
        let ratio = (older + 1) as f32 / (older + same + 1) as f32;
        let chance = ratio * ratio * if stage == 0 { 0.75 } else { 1.0 };
        if (self.mob_rng.below(10_000) as f32) >= chance * 10_000.0 {
            return;
        }
        let next = copper_name(false, stage + 1, &core);
        if let Some(out) = d.renamed(state, &format!("minecraft:{}", next)) {
            self.grow_to((x, y, z), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Option<crate::data::GameData> {
        crate::data::GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"))
            .ok()
    }

    #[test]
    fn copper_names_go_back_and_forth() {
        assert_eq!(
            copper_parts("copper_block"),
            Some((false, 0, "copper".into()))
        );
        assert_eq!(
            copper_parts("waxed_weathered_cut_copper_slab"),
            Some((true, 2, "cut_copper_slab".into()))
        );
        assert_eq!(copper_parts("copper_ore"), None);
        assert_eq!(copper_parts("raw_copper_block"), None);
        assert_eq!(copper_name(false, 0, "copper"), "copper_block");
        assert_eq!(copper_name(true, 0, "copper"), "waxed_copper");
        assert_eq!(copper_name(false, 3, "copper"), "oxidized_copper");
        assert_eq!(
            copper_name(true, 1, "lightning_rod"),
            "waxed_exposed_lightning_rod"
        );
    }

    #[test]
    fn every_copper_block_has_its_whole_family() {
        let Some(d) = data() else { return };
        for name in d.block_name_list() {
            let short = name.trim_start_matches("minecraft:");
            let Some((waxed, stage, core)) = copper_parts(short) else {
                continue;
            };
            assert_eq!(copper_name(waxed, stage, &core), short);
            for s in 0..4 {
                for w in [false, true] {
                    let n = copper_name(w, s, &core);
                    assert!(
                        d.default_state(&format!("minecraft:{}", n)).is_some(),
                        "{} : {} manque",
                        short,
                        n
                    );
                }
            }
        }
    }

    #[test]
    fn the_axe_strips_scrapes_and_unwaxes() {
        let Some(d) = data() else { return };
        assert_eq!(
            axe_result(&d, "oak_log"),
            Some(("stripped_oak_log".into(), "item.use.on"))
        );
        assert_eq!(
            axe_result(&d, "crimson_hyphae"),
            Some(("stripped_crimson_hyphae".into(), "item.use.on"))
        );
        assert_eq!(
            axe_result(&d, "bamboo_block"),
            Some(("stripped_bamboo_block".into(), "item.use.on"))
        );
        assert_eq!(axe_result(&d, "stripped_oak_log"), None);
        assert_eq!(axe_result(&d, "mushroom_stem"), None);
        assert_eq!(
            axe_result(&d, "weathered_cut_copper"),
            Some(("exposed_cut_copper".into(), "scrape"))
        );
        assert_eq!(
            axe_result(&d, "waxed_oxidized_copper"),
            Some(("oxidized_copper".into(), "copper.wax.off"))
        );
        assert_eq!(axe_result(&d, "copper_block"), None);
        assert_eq!(
            waxed_result(&d, "copper_block"),
            Some("waxed_copper".into())
        );
        assert_eq!(waxed_result(&d, "waxed_copper"), None);
        // La bûche écorcée garde son axe
        let log = d
            .state_from_spec("minecraft:oak_log[pillar_axis=x]")
            .unwrap();
        let bare = d.renamed(log, "minecraft:stripped_oak_log").unwrap();
        assert_eq!(d.prop(bare, "pillar_axis"), Some(Prop::Str("x".into())));
    }
}
