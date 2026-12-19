//! Mines abandonnées.

use super::*;

// --- Mines abandonnées ------------------------------------------------------------------

/// Mine abandonnée : une salle, puis des galeries de 3×3 étayées de bois tous les 5 blocs,
/// avec rails, toiles d'araignée et coffres, qui bifurquent aux croisements.
pub(super) fn mineshaft(b: &mut Builder, rng: &mut Rng, x: i32, z: i32) {
    let top = b.top(x, z);
    let highest = (top - 20).min(30);
    if highest < -40 {
        return;
    }
    let y = -40 + rng.below((highest + 40) as u32 + 1) as i32;
    // Salle de départ
    let (rw, rd) = (4 + rng.below(4) as i32, 4 + rng.below(4) as i32);
    for dx in -rw..=rw {
        for dz in -rd..=rd {
            b.set((x + dx, y - 1, z + dz), "dirt");
            for dy in 0..=3 {
                b.air((x + dx, y + dy, z + dz));
            }
        }
    }
    let mut todo: Vec<(i32, i32, i32, D, u8)> = Vec::new();
    for d in [D::N, D::E, D::S, D::W] {
        let (dx, dz) = d.step();
        let reach = if dx != 0 { rw } else { rd };
        todo.push((x + dx * (reach + 1), y, z + dz * (reach + 1), d, 0));
    }
    let mut corridors = 0;
    while let Some((sx, sy, sz, dir, depth)) = todo.pop() {
        if corridors > 30 {
            break;
        }
        corridors += 1;
        let (dx, dz) = dir.step();
        let (px, pz) = dir.turn(1).step();
        let segments = 2 + rng.below(4) as i32;
        let len = segments * 5;
        let rail = format!("rail[rail_direction={}]", if dx == 0 { 0 } else { 1 });
        let mut end = len;
        for i in 0..len {
            let (cx, cz) = (sx + dx * i, sz + dz * i);
            if (cx - x).abs() > 76 || (cz - z).abs() > 76 || sy > b.top(cx, cz) - 6 {
                end = i;
                break;
            }
            for w in -1..=1 {
                for h in 0..=2 {
                    b.air((cx + px * w, sy + h, cz + pz * w));
                }
                // Au-dessus d'une grotte, la galerie passe sur un plancher : ni rail ni étai
                // ne reste en l'air
                let (fx, fz) = (cx + px * w, cz + pz * w);
                let top = b.top(fx, fz);
                if b.v.hollow(fx, sy - 1, fz, top) {
                    b.set((fx, sy - 1, fz), "oak_planks");
                }
            }
            if i % 5 == 2 {
                // Étai : deux poteaux et une poutre
                b.set((cx - px, sy, cz - pz), "oak_fence");
                b.set((cx - px, sy + 1, cz - pz), "oak_fence");
                b.set((cx + px, sy, cz + pz), "oak_fence");
                b.set((cx + px, sy + 1, cz + pz), "oak_fence");
                for w in -1..=1 {
                    b.set((cx + px * w, sy + 2, cz + pz * w), "oak_planks");
                }
            } else {
                if rng.below(10) < 7 {
                    b.set((cx, sy, cz), &rail);
                }
                if rng.below(25) == 0 {
                    let w = if rng.below(2) == 0 { 1 } else { -1 };
                    b.set((cx + px * w, sy + 2, cz + pz * w), "web");
                }
                if rng.below(90) == 0 {
                    let w = if rng.below(2) == 0 { 1 } else { -1 };
                    let front = if w == 1 { dir.turn(3) } else { dir.turn(1) };
                    b.chest((cx + px * w, sy, cz + pz * w), front, Loot::Mineshaft);
                }
            }
        }
        if end < len || depth >= 6 {
            continue;
        }
        // Croisement au bout de la galerie
        let (ex, ez) = (sx + dx * len, sz + dz * len);
        for w in -1..=1 {
            for v in -1..=1 {
                for h in 0..=2 {
                    b.air((ex + px * w + dx * v, sy + h, ez + pz * w + dz * v));
                }
            }
        }
        for (turn, chance) in [(0u8, 2u32), (1, 3), (3, 3)] {
            if rng.below(chance) == 0 {
                let d = dir.turn(turn);
                let (ox, oz) = d.step();
                todo.push((ex + ox * 2, sy, ez + oz * 2, d, depth + 1));
            }
        }
    }
}
