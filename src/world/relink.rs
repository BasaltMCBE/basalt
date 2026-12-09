//! Liaisons des barrières, murets, vitres et barreaux des chunks générés ou lus.
//!
//! Le jeu range ces liaisons dans l'état du bloc. Le générateur pose ces blocs dans leur état
//! par défaut (villages, puits de mine, forteresses…), et un monde enregistré par une version
//! qui ne le faisait pas encore (ou converti par un outil) arrive de même : poteaux isolés,
//! vitres en croix. Comme le jeu quand il génère, ceux qui n'ont aucune liaison sont reliés
//! d'après leurs voisins à la fabrication du chunk. Un bloc déjà relié n'est pas touché : ce
//! que le jeu a enregistré fait foi. Dans un chunk de Basalt, toutes les liaisons sont revues
//! et les escaliers droits prennent leurs coins (depuis la 1.26, le coin fait partie de
//! l'état du bloc).

use std::sync::Arc;

use super::generator::Column;
use super::{MAX_Y, MIN_Y};
use crate::block::placement::{link_of, linked_state, settled_stair, stair_of, Link};
use crate::data::{GameData, Prop};

/// Le bloc n'a aucune liaison enregistrée.
fn unlinked(data: &GameData, state: u32, link: Link) -> bool {
    ["east", "north", "south", "west"].iter().all(|side| match link {
        Link::Wall => matches!(data.prop(state, &format!("wall_connection_type_{}", side)), Some(Prop::Str(s)) if s == "none"),
        _ => matches!(data.prop(state, &format!("minecraft:connection_{}", side)), Some(Prop::Int(0))),
    })
}

/// Escalier droit (sans coin), à revoir d'après ses voisins.
fn straight_stair(data: &GameData, state: u32) -> bool {
    matches!(stair_of(data, state), Some((_, _, corner)) if corner == "none")
}

/// Relie les blocs sans liaison de `column`. Avec `ours` (chunk généré ou enregistré par
/// Basalt), revoit toutes les liaisons et donne aussi leurs coins aux escaliers droits. `neighbor(dx, dz)` donne le chunk voisin (appelé une fois par côté au
/// plus, et seulement si un bloc du bord en a besoin). Rend le nombre de blocs changés.
pub fn relink(
    data: &GameData,
    column: &mut Column,
    air: u32,
    ours: bool,
    neighbor: &dyn Fn(i32, i32) -> Option<Arc<Column>>,
) -> usize {
    // Blocs à revoir : ceux qui se relient et n'ont aucune liaison
    let mut todo: Vec<(usize, i32, usize)> = Vec::new();
    for (s, section) in column.sections.iter().enumerate() {
        let states: Vec<u32> = section.palette().to_vec();
        let wanted: Vec<u32> = states
            .into_iter()
            .filter(|st| {
                match link_of(data, *st) {
                    // (dans un chunk de Basalt, les liaisons posées à la main par le générateur
                    // sont revues aussi)
                    Some(l) => ours || unlinked(data, *st, l),
                    None => ours && straight_stair(data, *st),
                }
            })
            .collect();
        if wanted.is_empty() {
            continue;
        }
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..16 {
                    if wanted.contains(&section.get(x, y, z)) {
                        todo.push((x, MIN_Y + (s * 16 + y) as i32, z));
                    }
                }
            }
        }
    }
    if todo.is_empty() {
        return 0;
    }
    // Voisins lus à la demande : est, ouest, sud, nord
    let around: [std::cell::OnceCell<Option<Arc<Column>>>; 4] = Default::default();
    let mut changes: Vec<((usize, i32, usize), u32)> = Vec::new();
    {
        let snapshot: &Column = column;
        for &(x, y, z) in &todo {
            let at = |dx: i32, dy: i32, dz: i32| -> u32 {
                let (nx, ny, nz) = (x as i32 + dx, y + dy, z as i32 + dz);
                if !(MIN_Y..=MAX_Y).contains(&ny) {
                    return air;
                }
                if (0..16).contains(&nx) && (0..16).contains(&nz) {
                    return snapshot.get(nx as usize, ny, nz as usize);
                }
                let (side, cdx, cdz) = if nx > 15 {
                    (0, 1, 0)
                } else if nx < 0 {
                    (1, -1, 0)
                } else if nz > 15 {
                    (2, 0, 1)
                } else {
                    (3, 0, -1)
                };
                // (voisin absent de la base : rien de ce côté)
                match around[side].get_or_init(|| neighbor(cdx, cdz)) {
                    Some(next) => next.get((nx & 15) as usize, ny, (nz & 15) as usize),
                    None => air,
                }
            };
            let here = snapshot.get(x, y, z);
            let new = if stair_of(data, here).is_some() {
                let near =
                    |dx: i32, dz: i32| stair_of(data, at(dx, 0, dz)).map(|(f, top, _)| (f, top));
                settled_stair(data, here, &near)
            } else {
                linked_state(data, here, &at)
            };
            if let Some(new) = new {
                changes.push(((x, y, z), new));
            }
        }
    }
    let mut done = 0;
    for ((x, y, z), state) in changes {
        if column.set(x, y, z, state) {
            done += 1;
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::generator::Biome;

    fn data() -> GameData {
        GameData::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data"
        )))
        .unwrap()
    }

    fn empty(air: u32) -> Column {
        Column::from_blocks(
            &vec![air; 256 * (MAX_Y - MIN_Y + 1) as usize],
            air,
            Biome::Plains,
        )
    }

    fn is(d: &GameData, state: u32, key: &str, value: &str) -> bool {
        match d.prop(state, key) {
            Some(Prop::Str(s)) => s == value,
            Some(Prop::Int(i)) => i.to_string() == value,
            None => false,
        }
    }

    /// Deux murets et deux barrières côte à côte, enregistrés sans liaison, se relient ; un
    /// muret déjà relié par le jeu n'est pas touché, même si ses voisins disent autre chose.
    #[test]
    fn unlinked_walls_and_fences_are_joined_and_saved_links_are_kept() {
        let d = data();
        let air = d.default_state("minecraft:air").unwrap();
        let wall = d.default_state("minecraft:cobblestone_wall").unwrap();
        let fence = d.default_state("minecraft:oak_fence").unwrap();
        let mut c = empty(air);
        assert!(c.set(4, 70, 4, wall) && c.set(5, 70, 4, wall));
        assert!(c.set(4, 70, 8, fence) && c.set(5, 70, 8, fence));
        // Relié par le jeu vers le nord, où il n'y a rien : gardé tel quel
        let kept = d
            .with_props(
                wall,
                &[("wall_connection_type_north", Prop::Str("short".into()))],
            )
            .unwrap();
        assert!(c.set(10, 70, 10, kept));
        assert_eq!(relink(&d, &mut c, air, false, &|_, _| None), 4);
        assert!(is(
            &d,
            c.get(4, 70, 4),
            "wall_connection_type_east",
            "short"
        ));
        assert!(is(
            &d,
            c.get(5, 70, 4),
            "wall_connection_type_west",
            "short"
        ));
        assert!(is(&d, c.get(4, 70, 8), "minecraft:connection_east", "1"));
        assert!(is(&d, c.get(5, 70, 8), "minecraft:connection_west", "1"));
        assert_eq!(c.get(10, 70, 10), kept);
        // Une seconde lecture ne change plus rien
        assert_eq!(relink(&d, &mut c, air, false, &|_, _| None), 0);
    }

    /// Au bord du chunk, le muret se relie à celui du chunk voisin, lu dans la base.
    #[test]
    fn a_wall_joins_the_one_in_the_next_chunk() {
        let d = data();
        let air = d.default_state("minecraft:air").unwrap();
        let wall = d.default_state("minecraft:cobblestone_wall").unwrap();
        let mut c = empty(air);
        assert!(c.set(15, 70, 3, wall));
        let next = |dx: i32, dz: i32| {
            (dx == 1 && dz == 0).then(|| {
                let mut n = empty(air);
                n.set(0, 70, 3, wall);
                Arc::new(n)
            })
        };
        assert_eq!(relink(&d, &mut c, air, false, &next), 1);
        assert!(is(
            &d,
            c.get(15, 70, 3),
            "wall_connection_type_east",
            "short"
        ));
    }
}
