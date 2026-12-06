//! Archéologie et coffres-forts des chambres des épreuves.
//!
//! - **Pinceau** : tenu sur un bloc de sable ou de gravier suspect, il l'époussette (le jeu
//!   répète le clic tant que le bouton est tenu). Dix coups de pinceau, et le bloc rend un
//!   objet tiré de la table de sa structure (pyramide ou puits du désert, ruines océaniques
//!   froides ou chaudes, ruines de piste), puis redevient du sable ou du gravier. Laissé en
//!   plan deux secondes, il se recouvre.
//! - **Coffre-fort** (« vault ») : une clé des épreuves (une clé sinistre pour un coffre-fort
//!   sinistre) l'ouvre ; il rend son butin objet par objet, une fois par joueur et par
//!   coffre-fort. Il s'allume quand un joueur qui n'y a pas encore eu droit approche.
//!   Les joueurs servis sont gardés dans `vaults.txt`.

use super::*;
use crate::world::structures::Loot;
use crate::world::World;

type Pos = (i32, i32, i32);

/// Un coup de pinceau compte au plus tous les cinq ticks (le jeu répète le clic plus vite).
const BRUSH_EVERY: u64 = 5;
/// Coups de pinceau pour dégager l'objet.
const BRUSH_STROKES: u8 = 10;
/// Un bloc laissé en plan aussi longtemps se recouvre.
const BRUSH_IDLE: u64 = 40;
/// Distance où un coffre-fort voit les joueurs.
const VAULT_RANGE: f32 = 4.0;
/// Coffres-forts retenus au plus.
const MAX_VAULTS: usize = 100_000;
/// Un objet sort du coffre-fort tous les dix ticks.
const EJECT_EVERY: u64 = 10;

/// Un joueur en train d'épousseter un bloc.
pub(super) struct Brushing {
    pos: Pos,
    strokes: u8,
    last: u64,
}

/// Le butin d'un bloc suspect, selon l'endroit : de l'eau au-dessus (ruines océaniques, ou
/// puits dans le désert), sinon la pyramide (sable) ou les ruines de piste (gravier ; une
/// fois sur dix les objets rares).
pub(super) fn archaeology_table(gravel: bool, wet: bool, desert: bool, roll: u32) -> Loot {
    match (gravel, wet) {
        (true, true) => Loot::ArchaeologyOceanRuinCold,
        (true, false) if roll.is_multiple_of(10) => Loot::ArchaeologyTrailRare,
        (true, false) => Loot::ArchaeologyTrailCommon,
        (false, true) if desert => Loot::ArchaeologyDesertWell,
        (false, true) => Loot::ArchaeologyOceanRuinWarm,
        (false, false) => Loot::ArchaeologyDesertPyramid,
    }
}

impl Server {
    /// Tirage d'un butin (avec les tables des plugins et `LootGenerateEvent`) en objets.
    /// `salt` change le tirage pour une même position (un joueur après l'autre).
    pub(super) fn roll_loot(
        &mut self,
        loot: Loot,
        pos: Pos,
        salt: i32,
    ) -> Vec<inventory::ItemStack> {
        let seed = self.world.generator().seed;
        let at = (pos.0, pos.1.wrapping_add(salt.wrapping_mul(7919)), pos.2);
        let mut items: Vec<(usize, inventory::ItemStack)> = self
            .loot_lines(loot, seed, at)
            .into_iter()
            .filter_map(|(slot, name, count, meta)| {
                Some((
                    slot,
                    inventory::ItemStack {
                        meta,
                        ..inventory::ItemStack::new(self.item_id(&name)?, count, 0)
                    },
                ))
            })
            .collect();
        if self.plugins.listens("LootGenerateEvent") {
            items = self.loot_event(loot, pos, items);
        }
        items
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| !s.is_empty())
            .collect()
    }

    // --- Pinceau ---------------------------------------------------------------------------

    /// Le joueur passe le pinceau sur le bloc en `pos`.
    pub(super) fn brush_at(&mut self, addr: &SocketAddr, pos: Pos) {
        if !World::in_bounds(pos.1) {
            return;
        }
        let Some(d) = self.data.clone() else { return };
        let state = self.world.get(pos.0, pos.1, pos.2);
        let gravel = match d.block_name(state) {
            Some("minecraft:suspicious_sand") => false,
            Some("minecraft:suspicious_gravel") => true,
            _ => return,
        };
        let now = self.tick;
        let entry = self.brushing.entry(*addr).or_insert(Brushing {
            pos,
            strokes: 0,
            last: 0,
        });
        if entry.pos != pos {
            *entry = Brushing {
                pos,
                strokes: 0,
                last: 0,
            };
        }
        if now < entry.last + BRUSH_EVERY {
            return;
        }
        entry.last = now;
        entry.strokes += 1;
        let strokes = entry.strokes;
        self.sound_at(pos, "brush", state as i32);
        if strokes >= BRUSH_STROKES {
            self.brushing.remove(addr);
            self.brush_done(addr, pos, gravel);
            return;
        }
        let stage = (strokes as i32 * 4 / BRUSH_STROKES as i32).min(3);
        if let Some(next) = d.with_props(state, &[("brushed_progress", Prop::Int(stage))]) {
            if next != state {
                self.change_block(pos, next);
            }
        }
    }

    /// Le bloc est dégagé : son objet tombe vers le joueur, le bloc redevient ordinaire.
    fn brush_done(&mut self, addr: &SocketAddr, pos: Pos, gravel: bool) {
        let water = self.world.generator().blocks.water;
        let wet = (1..=4).any(|dy| self.world.get(pos.0, pos.1 + dy, pos.2) == water);
        let desert = self
            .world
            .generator()
            .vanilla()
            .map(|v| v.surface_biome_at(pos.0, pos.2) == crate::world::vanilla::B::Desert)
            .unwrap_or(false);
        let roll = (pos.0.wrapping_mul(31) ^ pos.1.wrapping_mul(17) ^ pos.2) as u32;
        let table = archaeology_table(gravel, wet, desert, roll);
        let items = self.roll_loot(table, pos, 0);
        // (l'objet sort par la face tournée vers le joueur)
        let toward = self
            .clients
            .get(addr)
            .map(|c| {
                let dx = c.pos.0 - (pos.0 as f32 + 0.5);
                let dz = c.pos.2 - (pos.2 as f32 + 0.5);
                let len = (dx * dx + dz * dz).sqrt().max(0.01);
                (dx / len * 0.6, dz / len * 0.6)
            })
            .unwrap_or((0.0, 0.0));
        let at = (
            pos.0 as f32 + 0.5 + toward.0,
            pos.1 as f32 + 0.6,
            pos.2 as f32 + 0.5 + toward.1,
        );
        for stack in items.into_iter().take(1) {
            self.drop_stack(at, (toward.0 * 0.1, 0.1, toward.1 * 0.1), stack, 10);
        }
        let plain = if gravel {
            "minecraft:gravel"
        } else {
            "minecraft:sand"
        };
        if let Some(next) = self.data.as_ref().and_then(|d| d.default_state(plain)) {
            self.change_block(pos, next);
            self.sound_at(pos, "brush_completed", next as i32);
        }
        self.wear_held(addr, crate::item::Usage::Mine);
    }

    /// Les blocs laissés en plan se recouvrent ; les joueurs partis sont oubliés.
    pub(super) fn brushing_tick(&mut self) {
        if self.brushing.is_empty() {
            return;
        }
        let now = self.tick;
        let idle: Vec<(SocketAddr, Pos)> = self
            .brushing
            .iter()
            .filter(|(a, b)| now > b.last + BRUSH_IDLE || !self.clients.contains_key(*a))
            .map(|(a, b)| (*a, b.pos))
            .collect();
        for (addr, pos) in idle {
            self.brushing.remove(&addr);
            let state = self.world.get(pos.0, pos.1, pos.2);
            if let Some(next) = self
                .data
                .as_ref()
                .and_then(|d| d.with_props(state, &[("brushed_progress", Prop::Int(0))]))
            {
                if next != state {
                    self.change_block(pos, next);
                }
            }
        }
    }

    // --- Coffres-forts ---------------------------------------------------------------------

    /// Qui est ce joueur pour un coffre-fort : son identifiant Xbox, sinon son nom.
    fn vault_id(&self, addr: &SocketAddr) -> Option<String> {
        let c = self.clients.get(addr)?;
        if !c.xuid.is_empty() {
            return Some(c.xuid.clone());
        }
        c.name.clone()
    }

    /// Clic sur un coffre-fort. Vrai si le clic est pris (une clé en main).
    pub(super) fn use_vault(
        &mut self,
        addr: &SocketAddr,
        pos: Pos,
        state: u32,
        held: &str,
        survival: bool,
    ) -> bool {
        if held != "trial_key" && held != "ominous_trial_key" {
            return false;
        }
        let Some(d) = self.data.clone() else {
            return false;
        };
        let ominous = d.prop(state, "ominous") == Some(Prop::Int(1));
        let wanted = if ominous {
            "ominous_trial_key"
        } else {
            "trial_key"
        };
        let busy = d.prop(state, "vault_state") == Some(Prop::Str("ejecting".into()))
            || d.prop(state, "vault_state") == Some(Prop::Str("unlocking".into()));
        if held != wanted || busy {
            self.sound_at(pos, "vault.insert_item_fail", -1);
            return true;
        }
        let Some(who) = self.vault_id(addr) else {
            return true;
        };
        if self
            .vaults
            .get(&pos)
            .map(|v| v.contains(&who))
            .unwrap_or(false)
        {
            self.sound_at(pos, "vault.reject_rewarded_player", -1);
            return true;
        }
        if self.vaults.len() >= MAX_VAULTS && !self.vaults.contains_key(&pos) {
            return true;
        }
        let rewarded = self.vaults.entry(pos).or_default();
        rewarded.push(who);
        let salt = rewarded.len() as i32;
        self.vaults_dirty = true;
        self.use_one_held(addr, survival);
        self.sound_at(pos, "vault.insert_item", -1);
        let table = if ominous {
            Loot::TrialVaultOminous
        } else {
            Loot::TrialVault
        };
        let items = self.roll_loot(table, pos, salt);
        if let Some(next) = d.with_props(state, &[("vault_state", Prop::Str("unlocking".into()))]) {
            self.change_block(pos, next);
        }
        self.vault_ejects
            .push((pos, items, self.tick + EJECT_EVERY * 2));
        true
    }

    /// Chaque tick : les coffres-forts ouverts rendent un objet après l'autre ; chaque
    /// seconde, ceux qui entourent les joueurs s'allument ou s'éteignent.
    pub(super) fn vaults_tick(&mut self) {
        let Some(d) = self.data.clone() else { return };
        let now = self.tick;
        let mut i = 0;
        while i < self.vault_ejects.len() {
            if self.vault_ejects[i].2 > now {
                i += 1;
                continue;
            }
            let pos = self.vault_ejects[i].0;
            let state = self.world.get(pos.0, pos.1, pos.2);
            if d.block_name(state) != Some("minecraft:vault") {
                self.vault_ejects.swap_remove(i);
                continue;
            }
            match self.vault_ejects[i].1.pop() {
                Some(stack) => {
                    self.vault_ejects[i].2 = now + EJECT_EVERY;
                    if let Some(next) =
                        d.with_props(state, &[("vault_state", Prop::Str("ejecting".into()))])
                    {
                        if next != state {
                            self.change_block(pos, next);
                        }
                    }
                    let at = (pos.0 as f32 + 0.5, pos.1 as f32 + 1.1, pos.2 as f32 + 0.5);
                    self.drop_stack(at, (0.0, 0.2, 0.0), stack, 10);
                    self.sound_at(pos, "vault.eject_item", -1);
                    i += 1;
                }
                None => {
                    self.vault_ejects.swap_remove(i);
                    if let Some(next) =
                        d.with_props(state, &[("vault_state", Prop::Str("active".into()))])
                    {
                        self.change_block(pos, next);
                    }
                }
            }
        }
        if !now.is_multiple_of(20) {
            return;
        }
        // Les coffres-forts autour des joueurs (leur état montre s'ils attendent quelqu'un)
        let players: Vec<((f32, f32, f32), Option<String>)> = self
            .clients
            .iter()
            .filter(|(_, c)| c.joined && c.dead.is_none() && !c.mode.is_spectator())
            .map(|(a, c)| (c.pos, self.vault_id(a)))
            .collect();
        let mut seen: HashSet<Pos> = HashSet::new();
        for (at, _) in &players {
            let (px, py, pz) = (
                at.0.floor() as i32,
                at.1.floor() as i32,
                at.2.floor() as i32,
            );
            for x in px - 5..=px + 5 {
                for y in py - 5..=py + 4 {
                    if !World::in_bounds(y) {
                        continue;
                    }
                    for z in pz - 5..=pz + 5 {
                        let s = self.world.get(x, y, z);
                        if d.block_name(s) == Some("minecraft:vault") {
                            seen.insert((x, y, z));
                        }
                    }
                }
            }
        }
        for pos in seen {
            if self.vault_ejects.iter().any(|e| e.0 == pos) {
                continue;
            }
            let state = self.world.get(pos.0, pos.1, pos.2);
            let centre = (pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5);
            let rewarded = self.vaults.get(&pos);
            let waiting = players.iter().any(|(at, who)| {
                let (dx, dy, dz) = (at.0 - centre.0, at.1 - centre.1, at.2 - centre.2);
                (dx * dx + dy * dy + dz * dz).sqrt() <= VAULT_RANGE
                    && who
                        .as_ref()
                        .map(|w| !rewarded.map(|r| r.contains(w)).unwrap_or(false))
                        .unwrap_or(false)
            });
            let want = if waiting { "active" } else { "inactive" };
            if d.prop(state, "vault_state") != Some(Prop::Str(want.into())) {
                if let Some(next) = d.with_props(state, &[("vault_state", Prop::Str(want.into()))])
                {
                    self.change_block(pos, next);
                    let sound = if waiting {
                        "vault.activate"
                    } else {
                        "vault.deactivate"
                    };
                    self.sound_at(pos, sound, -1);
                }
            }
        }
    }

    pub(super) fn save_vaults(&mut self) {
        if !std::mem::take(&mut self.vaults_dirty) {
            return;
        }
        let text: String = self
            .vaults
            .iter()
            .map(|(p, who)| {
                let mut line = format!("{} {} {}", p.0, p.1, p.2);
                for w in who {
                    line.push('\t');
                    line.push_str(&w.replace(['\t', '\n'], " "));
                }
                line.push('\n');
                line
            })
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("vaults.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_vaults(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("vaults.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(MAX_VAULTS) {
            let mut parts = line.split('\t');
            let n: Vec<i32> = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [x, y, z] = n[..] {
                self.vaults
                    .insert((x, y, z), parts.map(|s| s.to_string()).collect());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspicious_blocks_draw_from_their_structure() {
        assert_eq!(
            archaeology_table(false, false, true, 1),
            Loot::ArchaeologyDesertPyramid
        );
        assert_eq!(
            archaeology_table(false, true, true, 1),
            Loot::ArchaeologyDesertWell
        );
        assert_eq!(
            archaeology_table(false, true, false, 1),
            Loot::ArchaeologyOceanRuinWarm
        );
        assert_eq!(
            archaeology_table(true, true, false, 1),
            Loot::ArchaeologyOceanRuinCold
        );
        assert_eq!(
            archaeology_table(true, false, false, 1),
            Loot::ArchaeologyTrailCommon
        );
        assert_eq!(
            archaeology_table(true, false, false, 20),
            Loot::ArchaeologyTrailRare
        );
        // Un seul objet par bloc ; des tirages pour un coffre-fort
        let one = crate::world::structures::loot(Loot::ArchaeologyDesertWell, 7, (1, 2, 3));
        assert_eq!(one.len(), 1);
        let vault = crate::world::structures::loot(Loot::TrialVault, 7, (1, 2, 3));
        assert!((2..=4).contains(&vault.len()));
    }
}
