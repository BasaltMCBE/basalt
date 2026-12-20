//! Bruits du terrain : octaves de Perlin et bruit « normal » du jeu.

use super::*;

/// Bruit à plusieurs octaves, à la manière de `PerlinNoise` du jeu : `first` est l'octave
/// la plus basse (fréquence 2^first), `amps` leurs poids.
pub(super) struct Octaves {
    pub(super) layers: Vec<(Perlin, f64, f64)>, // bruit, fréquence, amplitude
}

impl Octaves {
    /// Couches de bruit : fréquence doublée et amplitude réduite à chaque octave.
    pub(super) fn new(seed: u64, salt: u64, first: i32, amps: &[f64]) -> Octaves {
        let n = amps.len() as i32;
        let mut amplitude = 2f64.powi(n - 1) / (2f64.powi(n) - 1.0);
        let mut layers = Vec::new();
        for (i, a) in amps.iter().enumerate() {
            if *a != 0.0 {
                layers.push((
                    Perlin::new(mix(seed, i as i64, first as i64, salt)),
                    2f64.powi(first + i as i32),
                    amplitude * a,
                ));
            }
            amplitude *= 0.5;
        }
        Octaves { layers }
    }

    /// Somme des octaves en ce point.
    pub(super) fn sample(&self, x: f64, y: f64, z: f64) -> f64 {
        self.layers
            .iter()
            .map(|(p, f, a)| p.noise3(x * f, y * f, z * f) * a)
            .sum()
    }
}

/// Bruit « normal » du jeu : deux bruits à octaves superposés, ramenés à un écart type voisin de 1/3.
pub(super) struct Normal {
    pub(super) a: Octaves,
    pub(super) b: Octaves,
    pub(super) factor: f64,
}

impl Normal {
    /// Deux séries d'octaves décalées, mélangées (comme NormalNoise du jeu).
    pub(super) fn new(seed: u64, salt: u64, first: i32, amps: &[f64]) -> Normal {
        let nonzero: Vec<usize> = amps
            .iter()
            .enumerate()
            .filter(|(_, a)| **a != 0.0)
            .map(|(i, _)| i)
            .collect();
        let span = (nonzero.last().unwrap_or(&0) - nonzero.first().unwrap_or(&0)) as f64;
        let deviation = 0.1 * (1.0 + 1.0 / (span + 1.0));
        Normal {
            a: Octaves::new(seed, salt * 2, first, amps),
            b: Octaves::new(seed, salt * 2 + 1, first, amps),
            factor: (1.0 / 6.0) / deviation,
        }
    }

    /// Valeur du bruit en ce point.
    pub(super) fn sample(&self, x: f64, y: f64, z: f64) -> f64 {
        const K: f64 = 1.018_126_888_217_522_7;
        (self.a.sample(x, y, z) + self.b.sample(x * K, y * K, z * K)) * self.factor
    }
}
