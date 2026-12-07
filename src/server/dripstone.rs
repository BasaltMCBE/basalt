//! Spéléothèmes et colonnes de bulles.
//!
//! Spéléothèmes (« pointed_dripstone »), comme dans le jeu :
//! - posés sous un bloc ils pendent (stalactites), dessus ils montent (stalagmites) ; une
//!   colonne prend ses épaisseurs d'après sa longueur (pointe, tronc, milieu, base), et deux
//!   pointes qui se touchent se rejoignent ;
//! - une stalactite qui perd son appui tombe, blesse ce qu'elle frappe (plus elle tombe de
//!   haut, plus elle fait mal, 40 au plus) et se brise en objets ; tomber sur une stalagmite
//!   fait deux fois plus mal ;
//! - au hasard, une stalactite sous un bloc de spéléothème couvert d'eau s'allonge, ou fait
//!   pousser une stalagmite sous elle ; elle remplit d'eau (ou de lave) un chaudron dessous.
//!
//! Colonnes de bulles : dans l'eau, au-dessus du sable des âmes (vers le haut) ou d'un bloc de
//! magma (vers le bas), jusqu'à la surface. Le jeu fait lui-même monter et descendre les
//! joueurs ; le serveur pose et retire les blocs de la colonne quand la source ou l'eau
//! changent.

use super::*;

/// Longueur maximale d'une stalactite qui pousse, et portée de ses gouttes.
const MAX_GROWTH: usize = 7;
const DRIP_REACH: i32 = 11;
const MAX_COLUMN: usize = 64;

/// Épaisseur d'un élément d'une colonne : `from_tip` 0 pour la pointe.
fn thickness(len: usize, from_tip: usize, merged: bool) -> &'static str {
    match from_tip {
        0 if merged => "merge",
        0 => "tip",
        1 => "frustum",
        k if k + 1 == len && len >= 3 => "base",
        _ => "middle",
    }
}

/// Dégâts d'une stalactite tombée de `height` blocs (jeu Java : max(1 + hauteur, 6) par bloc,
/// 40 au plus).
fn stalactite_damage(height: i32) -> f32 {
    if height <= 0 {
        return 0.0;
    }
    (height as f32 * (height + 1).max(6) as f32).min(40.0)
}

impl Server {
    /// Le spéléothème en `p` : Some(pendant ?) si c'en est un.
    fn drip_at(&self, d: &crate::data::GameData, p: (i32, i32, i32)) -> Option<bool> {
        if !crate::world::World::in_bounds(p.1) {
            return None;
        }
        let state = self.world.get(p.0, p.1, p.2);
        (d.block_name(state) == Some("minecraft:pointed_dripstone"))
            .then(|| d.prop(state, "hanging") == Some(Prop::Int(1)))
    }

    /// Bloc plein (qui porte un spéléothème) ?
    fn holds_drip(&self, p: (i32, i32, i32)) -> bool {
        crate::world::World::in_bounds(p.1) && !self.mob_free(p.0, p.1, p.2)
    }

    /// La colonne de même sens qui passe par `p`, de sa base (accrochée) à sa pointe.
    fn drip_column(
        &self,
        d: &crate::data::GameData,
        p: (i32, i32, i32),
    ) -> Option<(Vec<(i32, i32, i32)>, bool)> {
        let hanging = self.drip_at(d, p)?;
        let towards_base = if hanging { 1 } else { -1 };
        let mut base = p;
        for _ in 0..MAX_COLUMN {
            let next = (base.0, base.1 + towards_base, base.2);
            if self.drip_at(d, next) != Some(hanging) {
                break;
            }
            base = next;
        }
        let mut column = vec![base];
        let mut at = base;
        for _ in 0..MAX_COLUMN {
            let next = (at.0, at.1 - towards_base, at.2);
            if self.drip_at(d, next) != Some(hanging) {
                break;
            }
            column.push(next);
            at = next;
        }
        Some((column, hanging))
    }

    /// Redonne leurs épaisseurs aux colonnes autour de `p`.
    pub(super) fn shape_dripstone(&mut self, p: (i32, i32, i32)) {
        let Some(d) = self.data.clone() else { return };
        for q in [p, (p.0, p.1 + 1, p.2), (p.0, p.1 - 1, p.2)] {
            let Some((column, hanging)) = self.drip_column(&d, q) else {
                continue;
            };
            let tip = *column.last().unwrap_or(&q);
            let beyond = (tip.0, tip.1 + if hanging { -1 } else { 1 }, tip.2);
            let merged = self.drip_at(&d, beyond) == Some(!hanging);
            let len = column.len();
            for (i, at) in column.iter().enumerate() {
                let state = self.world.get(at.0, at.1, at.2);
                let want = thickness(len, len - 1 - i, merged);
                if d.prop(state, "dripstone_thickness") == Some(Prop::Str(want.to_string())) {
                    continue;
                }
                if let Some(next) = d.with_props(
                    state,
                    &[("dripstone_thickness", Prop::Str(want.to_string()))],
                ) {
                    if self.world.set(at.0, at.1, at.2, next) {
                        self.broadcast(
                            bedrock::ID_UPDATE_BLOCK,
                            &bedrock::update_block(at.0, at.1, at.2, next),
                            None,
                        );
                    }
                }
            }
        }
    }

    /// Un spéléothème vient d'être posé (face cliquée `face`) : il pend sous un bloc, ou
    /// monte sur un bloc ; sans appui il retombe en objet.
    pub(super) fn place_dripstone(&mut self, p: (i32, i32, i32), face: i32) {
        let Some(d) = self.data.clone() else { return };
        let state = self.world.get(p.0, p.1, p.2);
        let above = (p.0, p.1 + 1, p.2);
        let below = (p.0, p.1 - 1, p.2);
        let up_ok = self.holds_drip(above) || self.drip_at(&d, above) == Some(true);
        let down_ok = self.holds_drip(below) || self.drip_at(&d, below) == Some(false);
        // (face du dessous cliquée : on veut le pendre ; sinon il monte s'il le peut)
        let hanging = if face == 0 {
            up_ok || !down_ok
        } else {
            !down_ok && up_ok
        };
        if !(if hanging { up_ok } else { down_ok }) {
            return;
        }
        if let Some(next) = d.with_props(state, &[("hanging", Prop::Int(hanging as i32))]) {
            if next != state && self.world.set(p.0, p.1, p.2, next) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(p.0, p.1, p.2, next),
                    None,
                );
            }
        }
        self.shape_dripstone(p);
    }

    /// La stalactite qui commence en `top` a perdu son appui : elle tombe tout entière.
    pub(super) fn stalactite_falls(&mut self, top: (i32, i32, i32)) {
        let Some(d) = self.data.clone() else { return };
        let air = self.world.air;
        let mut column = Vec::new();
        let mut at = top;
        while column.len() < MAX_COLUMN && self.drip_at(&d, at) == Some(true) {
            column.push(at);
            at = (at.0, at.1 - 1, at.2);
        }
        if column.is_empty() {
            return;
        }
        for p in &column {
            if self.world.set(p.0, p.1, p.2, air) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(p.0, p.1, p.2, air),
                    None,
                );
            }
        }
        // Où elle arrive : le premier bloc plein sous sa pointe
        let tip = *column.last().unwrap_or(&top);
        let mut land = tip.1;
        while land - 1 > crate::world::MIN_Y
            && tip.1 - land < 384
            && self.replaceable(self.world.get(tip.0, land - 1, tip.2))
        {
            land -= 1;
        }
        let height = tip.1 - land;
        let damage = stalactite_damage(height);
        let (x0, z0) = (tip.0 as f32, tip.2 as f32);
        let inside = |p: (f32, f32, f32), feet: f32| {
            p.0 >= x0 - 0.3
                && p.0 <= x0 + 1.3
                && p.2 >= z0 - 0.3
                && p.2 <= z0 + 1.3
                && feet >= land as f32 - 0.5
                && feet <= tip.1 as f32
        };
        if damage > 0.0 {
            let struck: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| {
                    c.joined
                        && c.dead.is_none()
                        && inside(c.pos, c.pos.1 - crate::player::EYE_HEIGHT)
                })
                .map(|(a, _)| *a)
                .collect();
            for a in struck {
                self.hurt(&a, damage, Cause::Block(contact::Hazard::Stalactite));
            }
            let mobs: Vec<i64> = self
                .mobs
                .iter()
                .filter(|(_, m)| m.dead.is_none() && inside(m.pos, m.pos.1))
                .map(|(id, _)| *id)
                .collect();
            for id in mobs {
                self.fall_hurt_mob(id, damage);
            }
        }
        // Elle se brise en objets là où elle arrive
        let at = (tip.0 as f32 + 0.5, land as f32 + 0.2, tip.2 as f32 + 0.5);
        if let Some(item) = self.item_id("pointed_dripstone") {
            self.drop_stack(
                at,
                (0.0, 0.1, 0.0),
                inventory::ItemStack::new(item, column.len().min(64) as u8, 0),
                10,
            );
        }
        self.send_near(
            at,
            bedrock::ID_LEVEL_SOUND_EVENT,
            &bedrock::level_sound("pointed_dripstone.land", at, "", false, -1),
        );
        for p in &column {
            self.liquid_neighbours(*p);
        }
        // (les stalactites accrochées plus bas, s'il y en avait, ont aussi perdu leur appui)
        self.support_check(tip);
    }

    /// Le joueur qui retombe en `feet` arrive-t-il sur la pointe d'une stalagmite ?
    pub(super) fn on_stalagmite(&self, feet: (f32, f32, f32)) -> bool {
        let Some(d) = self.data.as_ref() else {
            return false;
        };
        let p = (
            feet.0.floor() as i32,
            (feet.1 - 0.1).floor() as i32,
            feet.2.floor() as i32,
        );
        let state = self.world.get(p.0, p.1, p.2);
        d.block_name(state) == Some("minecraft:pointed_dripstone")
            && d.prop(state, "hanging") == Some(Prop::Int(0))
            && d.prop(state, "dripstone_thickness") == Some(Prop::Str("tip".into()))
    }

    /// Tirage au hasard sur un spéléothème : la pointe d'une stalactite goutte dans un
    /// chaudron, et la racine d'une stalactite sous un bloc de spéléothème mouillé la fait
    /// pousser.
    pub(super) fn dripstone_tick(&mut self, d: &crate::data::GameData, p: (i32, i32, i32)) {
        let Some((column, true)) = self.drip_column(d, p) else {
            return;
        };
        let (root, tip) = (column[0], *column.last().unwrap_or(&p));
        let holder = (root.0, root.1 + 1, root.2);
        let fluid = self.world.get(holder.0, holder.1 + 1, holder.2);
        let fluid = d.block_name(fluid).map(|n| {
            n.trim_start_matches("minecraft:")
                .trim_start_matches("flowing_")
                .to_string()
        });
        // Gouttes : un chaudron sous la pointe se remplit
        if p == tip {
            let chance = match fluid.as_deref() {
                Some("water") => 0.17578125,
                Some("lava") => 0.05859375,
                _ => 0.0,
            };
            if chance > 0.0 && (self.mob_rng.below(1_000_000) as f64) < chance * 1_000_000.0 {
                self.drip_into_cauldron(d, tip, fluid.as_deref() == Some("lava"));
            }
        }
        // Pousse (jeu Java : 0,011 par tirage, sur la racine)
        if p != root || self.mob_rng.below(1000) >= 11 {
            return;
        }
        if d.block_name(self.world.get(holder.0, holder.1, holder.2))
            != Some("minecraft:dripstone_block")
            || fluid.as_deref() != Some("water")
        {
            return;
        }
        let below_tip = (tip.0, tip.1 - 1, tip.2);
        if column.len() < MAX_GROWTH
            && crate::world::World::in_bounds(below_tip.1)
            && self.world.get(below_tip.0, below_tip.1, below_tip.2) == self.world.air
        {
            self.grow_drip(below_tip, true);
            return;
        }
        // Trop longue : une stalagmite pousse sous elle (au plus 10 blocs plus bas)
        let mut y = below_tip.1;
        while y > below_tip.1 - 10
            && crate::world::World::in_bounds(y - 1)
            && self.world.get(tip.0, y, tip.2) == self.world.air
        {
            if self.holds_drip((tip.0, y - 1, tip.2))
                || self.drip_at(d, (tip.0, y - 1, tip.2)) == Some(false)
            {
                self.grow_drip((tip.0, y, tip.2), false);
                return;
            }
            y -= 1;
        }
    }

    fn grow_drip(&mut self, at: (i32, i32, i32), hanging: bool) {
        let Some(d) = self.data.clone() else { return };
        let Some(base) = d.default_state("minecraft:pointed_dripstone") else {
            return;
        };
        let Some(state) = d.with_props(
            base,
            &[
                ("hanging", Prop::Int(hanging as i32)),
                ("dripstone_thickness", Prop::Str("tip".into())),
            ],
        ) else {
            return;
        };
        if self.world.set(at.0, at.1, at.2, state) {
            self.broadcast(
                bedrock::ID_UPDATE_BLOCK,
                &bedrock::update_block(at.0, at.1, at.2, state),
                None,
            );
            self.shape_dripstone(at);
        }
    }

    /// Une goutte d'eau ou de lave tombe de la pointe `tip` : le premier chaudron dessous (11
    /// blocs au plus) se remplit.
    fn drip_into_cauldron(&mut self, d: &crate::data::GameData, tip: (i32, i32, i32), lava: bool) {
        for dy in 1..=DRIP_REACH {
            let p = (tip.0, tip.1 - dy, tip.2);
            if !crate::world::World::in_bounds(p.1) {
                return;
            }
            let state = self.world.get(p.0, p.1, p.2);
            if state == self.world.air {
                continue;
            }
            if d.block_name(state) != Some("minecraft:cauldron") {
                return;
            }
            let level = match d.prop(state, "fill_level") {
                Some(Prop::Int(v)) => v,
                _ => 0,
            };
            let liquid = match d.prop(state, "cauldron_liquid") {
                Some(Prop::Str(s)) => s,
                _ => "water".to_string(),
            };
            let want = if lava { "lava" } else { "water" };
            if level > 0 && liquid != want {
                return;
            }
            // (l'eau monte d'un cran du jeu Java, soit deux ; la lave remplit d'un coup)
            let next = if lava { 6 } else { (level + 2).min(6) };
            if next == level {
                return;
            }
            if let Some(full) = d.with_props(
                state,
                &[
                    ("fill_level", Prop::Int(next)),
                    ("cauldron_liquid", Prop::Str(want.to_string())),
                ],
            ) {
                self.change_block(p, full);
            }
            return;
        }
    }

    // --- Colonnes de bulles -------------------------------------------------------------------

    /// Colonne de bulles dans cet état de bloc : Some(true) si elle tire vers le fond (magma),
    /// Some(false) si elle pousse vers la surface (sable des âmes).
    pub(super) fn bubble_drag(&self, state: u32) -> Option<bool> {
        let d = self.data.as_ref()?;
        if d.block_name(state)? != "minecraft:bubble_column" {
            return None;
        }
        Some(matches!(d.prop(state, "drag_down"), Some(Prop::Int(v)) if v != 0))
    }

    /// Ce changement en `p` peut-il toucher une colonne de bulles ?
    pub(super) fn bubble_relevant(&self, p: (i32, i32, i32)) -> bool {
        let Some(d) = self.data.as_ref() else {
            return false;
        };
        [p, (p.0, p.1 + 1, p.2), (p.0, p.1 - 1, p.2)]
            .iter()
            .any(|q| {
                crate::world::World::in_bounds(q.1)
                    && matches!(
                        d.block_name(self.world.get(q.0, q.1, q.2)),
                        Some("minecraft:bubble_column" | "minecraft:soul_sand" | "minecraft:magma")
                    )
            })
            || (self.is_water_source(self.world.get(p.0, p.1, p.2))
                && crate::world::World::in_bounds(p.1 - 1)
                && matches!(
                    d.block_name(self.world.get(p.0, p.1 - 1, p.2)),
                    Some("minecraft:soul_sand" | "minecraft:magma")
                ))
    }

    /// Un bloc a changé en `p` : les colonnes de bulles qui passent par là sont refaites.
    pub(super) fn bubbles_changed(&mut self, p: (i32, i32, i32)) {
        let Some(d) = self.data.clone() else { return };
        let column = |s: &Self, q: (i32, i32, i32)| -> bool {
            let st = s.world.get(q.0, q.1, q.2);
            d.block_name(st) == Some("minecraft:bubble_column") || s.is_water_source(st)
        };
        // Le pied de la colonne : on descend dans l'eau jusqu'à ce qui la porte
        let mut y = p.1;
        let mut steps = 0;
        while steps < 384
            && crate::world::World::in_bounds(y - 1)
            && column(self, (p.0, y - 1, p.2))
        {
            y -= 1;
            steps += 1;
        }
        if !crate::world::World::in_bounds(y - 1) {
            return;
        }
        let source = d
            .block_name(self.world.get(p.0, y - 1, p.2))
            .map(|n| n.to_string());
        let drag = match source.as_deref() {
            Some("minecraft:soul_sand") => Some(0),
            Some("minecraft:magma") => Some(1),
            _ => None,
        };
        let water = self.world.generator().blocks.water;
        let bubble = d
            .default_state("minecraft:bubble_column")
            .and_then(|b| drag.and_then(|v| d.with_props(b, &[("drag_down", Prop::Int(v))])));
        // On remonte : de l'eau devient colonne, ou une colonne sans source redevient eau
        let mut steps = 0;
        while steps < 384 && crate::world::World::in_bounds(y) && column(self, (p.0, y, p.2)) {
            let here = self.world.get(p.0, y, p.2);
            let want = bubble.unwrap_or(water);
            if here != want && self.world.set(p.0, y, p.2, want) {
                self.broadcast(
                    bedrock::ID_UPDATE_BLOCK,
                    &bedrock::update_block(p.0, y, p.2, want),
                    None,
                );
            }
            y += 1;
            steps += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dripstone_columns_thicken_towards_their_base() {
        let shape = |len| {
            (0..len)
                .map(|k| thickness(len, k, false))
                .collect::<Vec<_>>()
        };
        assert_eq!(shape(1), ["tip"]);
        assert_eq!(shape(2), ["tip", "frustum"]);
        assert_eq!(shape(4), ["tip", "frustum", "middle", "base"]);
        assert_eq!(thickness(3, 0, true), "merge");
        assert_eq!(stalactite_damage(0), 0.0);
        assert_eq!(stalactite_damage(2), 12.0);
        assert_eq!(stalactite_damage(10), 40.0);
    }
}
