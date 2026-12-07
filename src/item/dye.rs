//! Teinture des armures de cuir : une pièce et une ou plusieurs teintures à l'établi. La
//! couleur est mélangée comme le fait le jeu : moyenne des couleurs (celle de la pièce
//! comprise), relevée pour garder la vivacité moyenne des couleurs mélangées.

/// Couleur de chaque teinture (0xRRGGBB, couleurs du jeu).
const DYES: [(&str, u32); 16] = [
    ("white_dye", 0xF9FFFE),
    ("orange_dye", 0xF9801D),
    ("magenta_dye", 0xC74EBD),
    ("light_blue_dye", 0x3AB3DA),
    ("yellow_dye", 0xFED83D),
    ("lime_dye", 0x80C71F),
    ("pink_dye", 0xF38BAA),
    ("gray_dye", 0x474F52),
    ("light_gray_dye", 0x9D9D97),
    ("cyan_dye", 0x169C9C),
    ("purple_dye", 0x8932B8),
    ("blue_dye", 0x3C44AA),
    ("brown_dye", 0x835432),
    ("green_dye", 0x5E7C16),
    ("red_dye", 0xB02E26),
    ("black_dye", 0x1D1D21),
];

/// La couleur d'une teinture (nom sans `minecraft:`).
pub fn rgb(name: &str) -> Option<u32> {
    DYES.iter().find(|d| d.0 == name).map(|d| d.1)
}

/// Une pièce d'armure de cuir qui se teint.
pub fn leather(name: &str) -> bool {
    matches!(
        name,
        "leather_helmet"
            | "leather_chestplate"
            | "leather_leggings"
            | "leather_boots"
            | "leather_horse_armor"
    )
}

/// Le mélange : la couleur de la pièce (si elle en a une) et celles des teintures.
pub fn mix(current: Option<u32>, dyes: &[u32]) -> u32 {
    let parts = |c: u32| [(c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff];
    let (mut sum, mut max_sum, mut n) = ([0u32; 3], 0u32, 0u32);
    for c in current.into_iter().chain(dyes.iter().copied()) {
        let p = parts(c);
        for i in 0..3 {
            sum[i] += p[i];
        }
        max_sum += p.into_iter().max().unwrap_or(0);
        n += 1;
    }
    if n == 0 {
        return 0;
    }
    let avg = sum.map(|s| s / n);
    let avg_max = max_sum as f32 / n as f32;
    let max_avg = avg.into_iter().max().unwrap_or(0) as f32;
    let scale = if max_avg > 0.0 {
        avg_max / max_avg
    } else {
        0.0
    };
    let out = avg.map(|a| ((a as f32 * scale) as u32).min(255));
    (out[0] << 16) | (out[1] << 8) | out[2]
}

#[cfg(test)]
mod tests {
    #[test]
    fn dyes_mix_like_the_game() {
        // Une seule teinture : sa couleur
        assert_eq!(super::mix(None, &[0xB02E26]), 0xB02E26);
        // Rouge et jaune : la moyenne, relevée
        let c = super::mix(None, &[0xB02E26, 0xFED83D]);
        assert!(c >> 16 > 0xD0 && (c >> 8) & 0xff > 0x80);
        assert!(super::leather("leather_boots") && !super::leather("iron_boots"));
        assert_eq!(super::rgb("blue_dye"), Some(0x3C44AA));
        // La couleur reste avec l'objet, cachée au jeu
        let id = super::super::label::with_color(0, 0x123456);
        assert_eq!(super::super::label::color(id), Some(0x123456));
        assert!(
            super::super::label::shown_lore(&super::super::label::get(id).unwrap().1).is_empty()
        );
    }
}
