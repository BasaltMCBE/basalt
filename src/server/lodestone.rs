//! Magnétite et boussole de magnétite.
//!
//! Une boussole utilisée sur une magnétite devient une boussole de magnétite qui la vise.
//! Son numéro de suivi (« trackingHandle » pour le jeu) est rangé dans son étiquette ; le
//! jeu demande où il mène (PositionTrackingDBClientRequest) et le serveur répond la position
//! de la magnétite (PositionTrackingDBServerBroadcast), ou « introuvable » si elle a disparu.
//! Gardées dans `lodestones.txt`.

use super::*;

const ID_TRACKING_BROADCAST: u32 = 153;
const MAX_LODESTONES: usize = 100_000;

impl Server {
    /// Clic sur une magnétite, une boussole en main. Vrai si c'en était une.
    pub(super) fn use_lodestone(
        &mut self,
        addr: &SocketAddr,
        pos: (i32, i32, i32),
        held: &str,
        stack: inventory::ItemStack,
        survival: bool,
    ) -> bool {
        if held != "compass" && held != "lodestone_compass" {
            return false;
        }
        let Some(item) = self.item_id("lodestone_compass") else {
            return true;
        };
        if self.lodestones.len() >= MAX_LODESTONES {
            return true;
        }
        let handle = self.lodestones.keys().max().copied().unwrap_or(0) + 1;
        self.lodestones.insert(handle, pos);
        self.lodestones_dirty = true;
        let mut compass = inventory::ItemStack::new(item, 1, 0);
        compass.label = crate::item::label::with_lodestone(
            if held == "lodestone_compass" {
                stack.label
            } else {
                0
            },
            handle,
        );
        if held == "lodestone_compass" {
            // (une boussole de magnétite change de cible)
            if let Some(c) = self.clients.get_mut(addr) {
                let i = (c.inv.selected as usize).min(8);
                c.inv.main.slots[i].label = compass.label;
                c.inv_touched = true;
            }
            self.send_inventory(addr);
        } else if survival && stack.count > 1 {
            self.use_one_held(addr, true);
            self.give_or_drop(addr, compass);
        } else {
            if let Some(c) = self.clients.get_mut(addr) {
                let i = (c.inv.selected as usize).min(8);
                c.inv.main.slots[i] = inventory::ItemStack {
                    net_id: c.inv.main.slots[i].net_id,
                    ..compass
                };
                c.inv_touched = true;
            }
            self.send_inventory(addr);
        }
        self.show_held(addr);
        self.send_tracking(addr, handle);
        self.sound_at(pos, "lodestone_compass.link_compass_to_lodestone", -1);
        true
    }

    /// Le jeu demande où mène un numéro de suivi (action, numéro).
    pub(super) fn on_tracking_request(&mut self, addr: &SocketAddr, body: &[u8]) {
        let mut p = 1;
        let Some(handle) = bedrock::read_vari32(body, &mut p) else {
            return;
        };
        self.send_tracking(addr, handle);
    }

    fn send_tracking(&mut self, addr: &SocketAddr, handle: i32) {
        use crate::nbt::Tag;
        let mut w = bedrock::W::default();
        let target = self.lodestones.get(&handle).copied();
        // (magnétite cassée : la boussole tourne)
        let alive = target
            .map(|p| {
                self.data
                    .as_ref()
                    .and_then(|d| d.block_name(self.world.get(p.0, p.1, p.2)))
                    == Some("minecraft:lodestone")
            })
            .unwrap_or(false);
        let Some(pos) = target.filter(|_| alive) else {
            w.u8(2); // introuvable
            w.vari32(handle);
            w.0.extend_from_slice(&crate::nbt::write_network(&Tag::compound(vec![])));
            self.send(addr, ID_TRACKING_BROADCAST, &w.0);
            return;
        };
        let dim = self.world.generator().kind.dimension();
        let tag = Tag::compound(vec![
            ("dim", Tag::Int(dim)),
            ("id", Tag::string(&format!("0x{:08x}", handle))),
            (
                "pos",
                Tag::list_of(vec![Tag::Int(pos.0), Tag::Int(pos.1), Tag::Int(pos.2)]),
            ),
            ("status", Tag::Int(0)),
            ("version", Tag::Byte(1)),
        ]);
        w.u8(0); // mise à jour
        w.vari32(handle);
        w.0.extend_from_slice(&crate::nbt::write_network(&tag));
        self.send(addr, ID_TRACKING_BROADCAST, &w.0);
    }

    /// `lodestones.txt` : « numéro x y z » par boussole.
    pub(super) fn save_lodestones(&mut self) {
        if !std::mem::take(&mut self.lodestones_dirty) {
            return;
        }
        let text: String = self
            .lodestones
            .iter()
            .map(|(h, p)| format!("{} {} {} {}\n", h, p.0, p.1, p.2))
            .collect();
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("lodestones.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_lodestones(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("lodestones.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(MAX_LODESTONES) {
            let n: Vec<i32> = line
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            if let [h, x, y, z] = n[..] {
                self.lodestones.insert(h, (x, y, z));
            }
        }
    }
}
