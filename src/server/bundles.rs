//! Sacs (« bundle »).
//!
//! Le jeu montre le contenu d'un sac comme un conteneur « dynamique » (63) désigné par le
//! numéro du sac, « bundle_id » dans ses données. Côté serveur, ce numéro est rangé dans
//! l'étiquette de l'objet (voir `item::label`) et le contenu dans `bundles` (gardé dans
//! `bundles.txt`). Un sac neuf porte le numéro 0 pour le jeu : le serveur lui en donne un
//! vrai à sa première demande.
//!
//! Comme dans le jeu, un sac porte 64 « parts » : un objet vaut 64 divisé par sa taille de
//! pile (une épée vaut 64, une perle de l'Ender 4). Utilisé dans le vide, il se vide devant
//! le joueur. Un sac peut en porter un autre : il pèse 4 parts plus son contenu. Un sac ne
//! peut pas se contenir lui-même, ni contenir deux fois le même (copie en créatif).

use super::*;

/// Parts qu'un sac peut porter.
const FILL: u32 = 64;
const MAX_BUNDLES: usize = 100_000;

/// Sacs imbriqués suivis au plus (le jeu s'arrête bien avant, faute de place).
const MAX_DEPTH: usize = 16;

/// Ce que pèsent ces objets dans le sac `outer` ; None s'ils n'y vont pas (le sac lui-même,
/// ou un même sac deux fois). `bags` : contenu des sacs, pour ceux qui sont dedans.
pub(super) fn bundle_weight(
    slots: &[inventory::ItemStack],
    bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    outer: u32,
) -> Option<u32> {
    weight_with(slots, bags, outer, &crate::item::is_bundle)
}

fn weight_with(
    slots: &[inventory::ItemStack],
    bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    outer: u32,
    is_bag: &dyn Fn(i16) -> bool,
) -> Option<u32> {
    let mut seen = vec![outer];
    weight_in(slots, bags, &mut seen, is_bag)
}

fn weight_in(
    slots: &[inventory::ItemStack],
    bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    seen: &mut Vec<u32>,
    is_bag: &dyn Fn(i16) -> bool,
) -> Option<u32> {
    let mut total: u32 = 0;
    for s in slots.iter().filter(|s| !s.is_empty()) {
        if is_bag(s.id) {
            let id = crate::item::label::bundle(s.label).unwrap_or(0);
            let inner = if id == 0 {
                0 // (sac jamais ouvert : vide)
            } else {
                if seen.contains(&id) || seen.len() >= MAX_DEPTH {
                    return None;
                }
                seen.push(id);
                match bags.get(&id) {
                    Some(content) => weight_in(content, bags, seen, is_bag)?,
                    None => 0,
                }
            };
            total = total.saturating_add((4 + inner).saturating_mul(s.count as u32));
        } else {
            total = total.saturating_add(
                FILL / crate::item::max_stack_of(s.id).max(1) as u32 * s.count as u32,
            );
        }
    }
    Some(total)
}

/// Le contenu tient-il dans le sac `outer` ?
pub(super) fn bundle_fits(
    slots: &[inventory::ItemStack],
    bags: &HashMap<u32, Vec<inventory::ItemStack>>,
    outer: u32,
) -> bool {
    bundle_weight(slots, bags, outer)
        .map(|w| w <= FILL)
        .unwrap_or(false)
}

impl Server {
    /// Avant une demande du jeu qui touche au contenu d'un sac : le sac doit être chez le
    /// joueur (sac, main secondaire, souris, ou bloc ouvert) ; son contenu est chargé dans la
    /// vue du joueur. Renvoie le numéro que le jeu a donné (pour la réponse), Err si refus.
    pub(super) fn prepare_bundle(
        &mut self,
        addr: &SocketAddr,
        request: &bedrock::StackRequest,
    ) -> Result<Option<u32>, ()> {
        let wanted = request.actions.iter().find_map(|a| {
            let refs: Vec<&bedrock::SlotRef> = match a {
                bedrock::StackAction::Take { from, to, .. }
                | bedrock::StackAction::Place { from, to, .. } => vec![from, to],
                bedrock::StackAction::Swap { a, b } => vec![a, b],
                bedrock::StackAction::Drop { from, .. }
                | bedrock::StackAction::Destroy { from, .. } => vec![from],
                _ => vec![],
            };
            refs.into_iter()
                .find(|r| r.container == bedrock::BUNDLE_CONTAINER)
                .map(|r| r.dynamic.unwrap_or(0))
        });
        let Some(wanted) = wanted else {
            return Ok(None);
        };
        let fresh = self.bundles.keys().max().copied().unwrap_or(0) + 1;
        let Some(c) = self.clients.get_mut(addr) else {
            return Err(());
        };
        let is_it = |s: &inventory::ItemStack| {
            crate::item::is_bundle(s.id)
                && crate::item::label::bundle(s.label).unwrap_or(0) == wanted
        };
        // Le sac visé, où qu'il soit chez le joueur
        let place: Option<(u8, usize)> = c
            .inv
            .main
            .slots
            .iter()
            .position(is_it)
            .map(|i| (0, i))
            .or_else(|| c.inv.cursor.slots.iter().position(is_it).map(|i| (1, i)))
            .or_else(|| c.inv.offhand.slots.iter().position(is_it).map(|i| (2, i)))
            .or_else(|| c.inv.block.slots.iter().position(is_it).map(|i| (3, i)));
        let Some((list, i)) = place else {
            return Err(());
        };
        let real = if wanted == 0 {
            if self.bundles.len() >= MAX_BUNDLES {
                return Err(());
            }
            // (sac neuf : il reçoit son numéro)
            let slot = match list {
                0 => &mut c.inv.main.slots[i],
                1 => &mut c.inv.cursor.slots[i],
                2 => &mut c.inv.offhand.slots[i],
                _ => &mut c.inv.block.slots[i],
            };
            slot.label = crate::item::label::with_bundle(slot.label, fresh);
            c.inv_touched = true;
            fresh
        } else {
            wanted
        };
        let mut content = self.bundles.get(&real).cloned().unwrap_or_default();
        content.resize(64, inventory::ItemStack::EMPTY);
        c.inv.bundle_id = Some(real);
        c.inv.bundle.slots = content;
        Ok(Some(wanted))
    }

    /// Donne un numéro aux sacs sans numéro que porte le joueur (sac, barre, seconde main). Le
    /// jeu ne laisse rien faire d'un sac sans « bundle_id » : PowerNukkitX en donne un dès qu'un
    /// sac existe. Vrai si un sac a changé (le jeu doit alors le recevoir de nouveau).
    pub(super) fn number_bundles(&mut self, addr: &SocketAddr) -> bool {
        let mut next = self.bundles.keys().max().copied().unwrap_or(0);
        let Some(c) = self.clients.get_mut(addr) else {
            return false;
        };
        let mut changed = false;
        for slot in c
            .inv
            .main
            .slots
            .iter_mut()
            .chain(c.inv.offhand.slots.iter_mut())
        {
            if !crate::item::is_bundle(slot.id) || slot.is_empty() {
                continue;
            }
            if crate::item::label::bundle(slot.label).unwrap_or(0) != 0 {
                continue;
            }
            // (une pile de sacs neufs partage le numéro : tous vides, le jeu ne les ouvre
            // qu'un par un)
            next += 1;
            slot.label = crate::item::label::with_bundle(slot.label, next);
            // (numéro retenu : le prochain sac neuf ne le reprendra pas)
            self.bundles.insert(next, Vec::new());
            changed = true;
        }
        if changed {
            c.inv_touched = true;
            // (gardé dans bundles.txt : après un redémarrage, ce numéro reste pris)
            self.bundles_dirty = true;
        }
        changed
    }

    /// Après la demande : le contenu du sac est gardé (acceptée) ou oublié (refusée), et le
    /// jeu reçoit son contenu tel que le serveur le voit.
    pub(super) fn finish_bundle(&mut self, addr: &SocketAddr, accepted: bool) {
        let Some(c) = self.clients.get_mut(addr) else {
            return;
        };
        let Some(id) = c.inv.bundle_id.take() else {
            return;
        };
        let content: Vec<inventory::ItemStack> = std::mem::take(&mut c.inv.bundle.slots)
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if accepted {
            // (un sac vidé garde son numéro : un autre sac ne doit pas le reprendre)
            self.bundles.insert(id, content);
            self.bundles_dirty = true;
        }
        self.send_bundles(addr);
    }

    /// Envoie au joueur le contenu des sacs qu'il porte.
    pub(super) fn send_bundles(&mut self, addr: &SocketAddr) {
        let Some(c) = self.clients.get(addr) else {
            return;
        };
        if c.protocol < crate::versions::MIN_PROTOCOL {
            return;
        }
        let mut held: Vec<inventory::ItemStack> = c
            .inv
            .main
            .slots
            .iter()
            .chain(c.inv.offhand.slots.iter())
            .chain(c.inv.cursor.slots.iter())
            .filter(|s| crate::item::is_bundle(s.id))
            .copied()
            .collect();
        // (et ceux qu'ils portent, pour que le jeu montre aussi leur contenu)
        let mut i = 0;
        while i < held.len() && held.len() < 256 {
            let id = crate::item::label::bundle(held[i].label).unwrap_or(0);
            if let Some(content) = self.bundles.get(&id) {
                for s in content.iter().filter(|s| crate::item::is_bundle(s.id)) {
                    let inner = crate::item::label::bundle(s.label).unwrap_or(0);
                    if inner != 0
                        && !held
                            .iter()
                            .any(|h| crate::item::label::bundle(h.label) == Some(inner))
                    {
                        held.push(*s);
                    }
                }
            }
            i += 1;
        }
        let features = crate::versions::features(c.protocol);
        for bag in held {
            let id = crate::item::label::bundle(bag.label).unwrap_or(0);
            // (les 64 cases, vides comprises : le jeu ne vide que les cases qu'il reçoit, et
            // un sac qu'on vient de vider montrait encore son ancien contenu)
            let mut content = self.bundles.get(&id).cloned().unwrap_or_default();
            content.resize(FILL as usize, inventory::ItemStack::EMPTY);
            let slot = |s: &inventory::ItemStack| -> bedrock::Slot {
                (
                    s.id,
                    s.count,
                    s.net_id,
                    self.net_block(s.id),
                    s.meta,
                    s.damage,
                    s.ench.0,
                    s.label,
                )
            };
            let list: Vec<bedrock::Slot> = content.iter().map(slot).collect();
            let pk = bedrock::bundle_items(id, &list, &slot(&bag), self.item_net_ids, features);
            self.send(addr, bedrock::ID_INVENTORY_CONTENT, &pk);
        }
    }

    /// Un sac utilisé dans le vide : tout ce qu'il porte tombe devant le joueur. Vrai si
    /// c'était un sac.
    pub(super) fn use_bundle(&mut self, addr: &SocketAddr) -> bool {
        let Some(c) = self.clients.get(addr) else {
            return false;
        };
        let held = c.inv.held();
        if !crate::item::is_bundle(held.id) {
            return false;
        }
        let Some(id) = crate::item::label::bundle(held.label) else {
            return true;
        };
        let Some(content) = self.bundles.get_mut(&id).map(std::mem::take) else {
            return true;
        };
        self.bundles_dirty = true;
        if let Some((at, vel)) = self.throw_from(addr) {
            for s in content {
                self.drop_stack(at, vel, s, 40);
            }
        }
        if let Some(at) = self.clients.get(addr).map(|c| c.pos) {
            self.send_near(
                at,
                bedrock::ID_LEVEL_SOUND_EVENT,
                &bedrock::level_sound("bundle.drop_contents", at, "", false, -1),
            );
        }
        self.send_bundles(addr);
        true
    }

    /// `bundles.txt` : « numéro ; objet ; objet… » par sac.
    pub(super) fn save_bundles(&mut self) {
        if !std::mem::take(&mut self.bundles_dirty) {
            return;
        }
        let mut text = String::new();
        for (id, content) in &self.bundles {
            text.push_str(&id.to_string());
            for s in content {
                text.push_str(" ; ");
                text.push_str(&self.stack_text(s));
            }
            text.push('\n');
        }
        let path = std::path::PathBuf::from(&self.cfg.world_dir).join("bundles.txt");
        if let Err(e) = std::fs::write(&path, text) {
            warn!("{} : {}", path.display(), e);
        }
    }

    pub(super) fn load_bundles(&mut self) {
        let Ok(text) = std::fs::read_to_string(
            std::path::PathBuf::from(&self.cfg.world_dir).join("bundles.txt"),
        ) else {
            return;
        };
        for line in text.lines().take(MAX_BUNDLES) {
            let mut parts = line.split(" ; ");
            let Some(id) = parts
                .next()
                .and_then(|w| w.trim().parse::<u32>().ok())
                .filter(|i| *i > 0)
            else {
                continue;
            };
            let content: Vec<inventory::ItemStack> = parts
                .take(64)
                .map(|p| self.stack_parse(p))
                .filter(|s| !s.is_empty())
                .collect();
            // (les sacs qu'il porte comptent ici pour 4 parts : leur contenu n'est peut-être pas
            // encore lu)
            if bundle_fits(&content, &HashMap::new(), id) {
                self.bundles.insert(id, content);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_hold_sixty_four_parts() {
        // (sans données du jeu, tout s'empile par 64 : un objet vaut une part)
        let stack = |count| inventory::ItemStack::new(5, count, 0);
        let none = HashMap::new();
        assert_eq!(bundle_weight(&[stack(10), stack(20)], &none, 1), Some(30));
        assert!(bundle_fits(&[stack(64)], &none, 1));
        assert!(!bundle_fits(&[stack(64), stack(1)], &none, 1));
    }

    #[test]
    fn a_bundle_holds_another_but_not_itself() {
        let bag = 900;
        let is_bag = |id: i16| id == bag;
        let fits = |slots: &[inventory::ItemStack],
                    bags: &HashMap<u32, Vec<inventory::ItemStack>>| {
            weight_with(slots, bags, 1, &is_bag).is_some_and(|w| w <= FILL)
        };
        let bag_n = |n: u32| {
            let mut s = inventory::ItemStack::new(bag, 1, 0);
            s.label = crate::item::label::with_bundle(s.label, n);
            s
        };
        let stack = |count| inventory::ItemStack::new(5, count, 0);
        let mut bags = HashMap::new();
        bags.insert(2, vec![stack(10)]);
        // Le sac 2 (10 parts) dans le sac 1 : 4 + 10
        assert_eq!(weight_with(&[bag_n(2)], &bags, 1, &is_bag), Some(14));
        assert!(fits(&[bag_n(2), stack(50)], &bags));
        assert!(!fits(&[bag_n(2), stack(51)], &bags));
        // Ni lui-même, ni un sac qui le contient, ni deux fois le même
        assert!(!fits(&[bag_n(1)], &bags));
        bags.insert(3, vec![bag_n(1)]);
        assert!(!fits(&[bag_n(3)], &bags));
        assert!(!fits(&[bag_n(2), bag_n(2)], &bags));
    }
}
