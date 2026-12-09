//! Blocs de commande, comme dans le jeu : impulsion (une fois par signal), répétition (à
//! chaque tick, ou tous les `n` ticks), chaîne (après le bloc qui pointe vers lui),
//! conditionnels (seulement si le bloc derrière a réussi), « toujours actif » ou commandés
//! par la redstone. Seul un opérateur en créatif les pose, les casse et ouvre leur écran.
//!
//! Le jeu envoie `CommandBlockUpdate` (0x4e) quand on valide l'écran ; le format est celui de
//! pmmp/BedrockProtocol (`CommandBlockUpdatePacket`), les données du bloc celles du jeu.

use super::*;
use crate::tile::{CommandMode, MAX_COMMAND};

/// Identifiant du paquet `CommandBlockUpdate`.
pub(super) const ID_COMMAND_BLOCK_UPDATE: u32 = 0x4e;
/// Écran « bloc de commande » de `ContainerOpen` (WindowTypes::COMMAND_BLOCK).
const SCREEN: u8 = 16;
/// Numéro de fenêtre donné à l'écran (le même que celui des coffres : un écran à la fois).
const WINDOW: u8 = 2;
/// Plus longue chaîne suivie en un tick, quelle que soit la règle `maxCommandChainLength`
/// (65 536 par défaut dans le jeu).
const MAX_CHAIN: usize = 65_536;
/// Commandes qu'un bloc de commande ne lance pas : celles du propriétaire du serveur (dans
/// le jeu, un bloc de commande a le niveau 1 et ne peut ni arrêter le serveur, ni nommer
/// d'opérateur, ni bannir).
const REFUSED: [&str; 16] = [
    "stop",
    "op",
    "deop",
    "perm",
    "ban",
    "ban-ip",
    "pardon",
    "pardon-ip",
    "banlist",
    "allowlist",
    "whitelist",
    "transfer",
    "timings",
    "world",
    "kick",
    "status",
];

/// Commande interdite aux blocs de commande (et aux fonctions qu'ils lancent) ?
pub(super) fn refused_in_blocks(command: &str) -> bool {
    REFUSED.contains(&command)
}

/// Ce que contient un `CommandBlockUpdate` envoyé pour un bloc.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Update {
    pub pos: (i32, i32, i32),
    pub mode: CommandMode,
    /// « Redstone requise » (faux : toujours actif)
    pub redstone: bool,
    pub conditional: bool,
    pub command: String,
    pub name: String,
    pub track_output: bool,
    pub tick_delay: u32,
    pub execute_on_first_tick: bool,
}

/// Lit un `CommandBlockUpdate`. None pour un wagonnet à commande ou un paquet mal formé.
pub(super) fn read_update(body: &[u8]) -> Option<Update> {
    let mut p = 0usize;
    let is_block = *body.first()? != 0;
    p += 1;
    if !is_block {
        return None;
    }
    let x = bedrock::read_vari32(body, &mut p)?;
    let y = bedrock::read_varu32(body, &mut p)? as i32;
    let z = bedrock::read_vari32(body, &mut p)?;
    let mode = CommandMode::from_id(bedrock::read_varu32(body, &mut p)?);
    let redstone = *body.get(p)? != 0;
    let conditional = *body.get(p + 1)? != 0;
    p += 2;
    let command = bedrock::read_string(body, &mut p, MAX_COMMAND * 4)?.to_string();
    let _last_output = bedrock::read_string(body, &mut p, 1 << 16)?;
    let name = bedrock::read_string(body, &mut p, 1024)?.to_string();
    let _filtered = bedrock::read_string(body, &mut p, 1024)?;
    let track_output = *body.get(p)? != 0;
    p += 1;
    let delay = body.get(p..p + 4)?;
    let tick_delay = u32::from_le_bytes([delay[0], delay[1], delay[2], delay[3]]);
    p += 4;
    let execute_on_first_tick = *body.get(p)? != 0;
    Some(Update {
        pos: (x, y, z),
        mode,
        redstone,
        conditional,
        command,
        name,
        track_output,
        tick_delay,
        execute_on_first_tick,
    })
}

/// Le voisin de `p` du côté `face` (0 bas, 1 haut, 2 nord, 3 sud, 4 ouest, 5 est).
fn step(p: (i32, i32, i32), face: i32) -> (i32, i32, i32) {
    match face {
        0 => (p.0, p.1 - 1, p.2),
        1 => (p.0, p.1 + 1, p.2),
        2 => (p.0, p.1, p.2 - 1),
        3 => (p.0, p.1, p.2 + 1),
        4 => (p.0 - 1, p.1, p.2),
        _ => (p.0 + 1, p.1, p.2),
    }
}

fn opposite(face: i32) -> i32 {
    face ^ 1
}

impl Server {
    /// Un joueur peut-il poser, casser ou régler un bloc de commande ? Un opérateur en créatif,
    /// et seulement si les blocs de commande sont permis.
    pub(super) fn may_edit_command_blocks(&self, addr: &SocketAddr) -> bool {
        self.clients
            .get(addr)
            .and_then(|c| c.name.as_deref().map(|n| (n, c.mode)))
            .map(|(n, mode)| mode == GameMode::Creative && self.is_op(n))
            .unwrap_or(false)
    }

    fn command_blocks_on(&self) -> bool {
        self.cfg.vanilla.command_blocks
    }

    /// Le bloc de commande en `pos` : son mode, sa face avant, conditionnel ou non.
    fn command_block_at(&self, pos: (i32, i32, i32)) -> Option<(CommandMode, i32, bool)> {
        let d = self.data.as_ref()?;
        if !crate::world::World::in_bounds(pos.1) || !self.world.is_ready(pos.0 >> 4, pos.2 >> 4) {
            return None;
        }
        let state = self.world.get(pos.0, pos.1, pos.2);
        let mode = CommandMode::of_block(d.block_name(state)?.trim_start_matches("minecraft:"))?;
        let face = match d.prop(state, "facing_direction") {
            Some(Prop::Int(f)) => f.clamp(0, 5),
            _ => 0,
        };
        let conditional = d.prop(state, "conditional_bit") == Some(Prop::Int(1));
        Some((mode, face, conditional))
    }

    /// Les données du bloc de commande en `pos`, créées au besoin.
    fn command_tile(&mut self, pos: (i32, i32, i32)) -> Option<&mut crate::tile::CommandTile> {
        if self.command_block_at(pos).is_none() {
            return None;
        }
        if self
            .world
            .tiles
            .get(pos)
            .and_then(|t| t.as_command())
            .is_none()
        {
            self.world
                .tiles
                .insert(pos, Box::new(crate::tile::CommandTile::default()));
        }
        self.world.tiles.get_mut(pos)?.as_command_mut()
    }

    /// Clic sur un bloc de commande : son écran s'ouvre pour un opérateur en créatif. Vrai si
    /// le clic est pris (les autres joueurs ne peuvent rien en faire).
    pub(super) fn open_command_block(&mut self, addr: &SocketAddr, pos: (i32, i32, i32)) -> bool {
        if !self.may_edit_command_blocks(addr) {
            let text = self.t(addr, "command.no_permission", &[]);
            self.send(addr, bedrock::ID_TEXT, &bedrock::text_raw(&text));
            return true;
        }
        self.forget_stale_screen(addr);
        if self
            .clients
            .get(addr)
            .map(|c| c.inv.open_window != 0)
            .unwrap_or(true)
        {
            return true;
        }
        let Some(tag) = self.command_tile(pos).map(|t| t.clone()).and_then(|t| {
            use crate::tile::Tile;
            t.client_tag(pos)
        }) else {
            return false;
        };
        // Les données d'abord, pour que l'écran montre la commande et le dernier résultat
        self.send(
            addr,
            bedrock::ID_BLOCK_ACTOR_DATA,
            &bedrock::block_actor_data(pos, &tag),
        );
        let tick = self.tick;
        if let Some(c) = self.clients.get_mut(addr) {
            c.inv.open_window = WINDOW;
            c.screen_tick = tick;
        }
        self.send(
            addr,
            bedrock::ID_CONTAINER_OPEN,
            &bedrock::container_open_block(WINDOW, SCREEN, pos),
        );
        true
    }

    /// L'écran d'un bloc de commande a été validé.
    pub(super) fn on_command_block_update(&mut self, addr: &SocketAddr, body: &[u8]) {
        let Some(u) = read_update(body) else {
            return;
        };
        if !self.may_edit_command_blocks(addr) {
            return;
        }
        let near = self
            .clients
            .get(addr)
            .map(|c| {
                (c.pos.0 - u.pos.0 as f32).abs() < 16.0
                    && (c.pos.1 - u.pos.1 as f32).abs() < 16.0
                    && (c.pos.2 - u.pos.2 as f32).abs() < 16.0
            })
            .unwrap_or(false);
        let Some((mode_before, _, _)) = self.command_block_at(u.pos).filter(|_| near) else {
            return;
        };
        let Some(d) = self.data.clone() else {
            return;
        };
        // Le mode et la condition se voient sur le bloc lui-même
        let state = self.world.get(u.pos.0, u.pos.1, u.pos.2);
        let mut next = if u.mode != mode_before {
            d.renamed(state, u.mode.block()).unwrap_or(state)
        } else {
            state
        };
        next = d
            .with_props(
                next,
                &[("conditional_bit", Prop::Int(u.conditional as i32))],
            )
            .unwrap_or(next);
        if next != state {
            self.change_block(u.pos, next);
        }
        let command: String = u
            .command
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_COMMAND)
            .collect();
        let name = crate::log::clean(&u.name, 64);
        let who = self.name_at(addr);
        let now = self.tick as i64;
        let powered = self
            .redstone
            .as_ref()
            .zip(self.data.as_ref())
            .map(|(r, d)| r.power_at(&self.world, d, u.pos) > 0)
            .unwrap_or(false);
        let Some(t) = self.command_tile(u.pos) else {
            return;
        };
        let changed_command = t.command != command;
        t.command = command.clone();
        t.custom_name = name;
        t.track_output = u.track_output;
        if !u.track_output {
            t.last_output.clear();
        }
        if changed_command {
            t.success_count = 0;
        }
        t.conditional = u.conditional;
        t.tick_delay = u.tick_delay.min(1_000_000) as i32;
        t.execute_on_first_tick = u.execute_on_first_tick;
        t.last_mode = u.mode.id();
        let was_auto = t.auto;
        t.auto = !u.redstone;
        t.powered = powered;
        // Impulsion passée à « toujours actif » : elle s'exécute une fois
        if u.mode == CommandMode::Impulse && t.auto && !was_auto {
            t.due = Some(now + t.tick_delay as i64);
        }
        if u.mode == CommandMode::Repeat {
            t.wait = if t.execute_on_first_tick {
                0
            } else {
                t.tick_delay
            };
        }
        self.world.tiles.dirty = true;
        self.refresh_decor(u.pos);
        self.redstone_changed(u.pos);
        info!(
            "{} règle le bloc de commande en {} {} {} : /{}",
            who,
            u.pos.0,
            u.pos.1,
            u.pos.2,
            crate::log::clean(&command, 200)
        );
    }

    /// Un bloc de commande reçoit du courant, ou n'en reçoit plus.
    pub(super) fn command_block_power(&mut self, pos: (i32, i32, i32), on: bool) {
        let Some((mode, _, _)) = self.command_block_at(pos) else {
            return;
        };
        let now = self.tick as i64;
        let Some(t) = self.command_tile(pos) else {
            return;
        };
        let rising = on && !t.powered;
        t.powered = on;
        if rising && !t.auto {
            match mode {
                CommandMode::Impulse => t.due = Some(now + t.tick_delay as i64),
                CommandMode::Repeat => {
                    t.wait = if t.execute_on_first_tick {
                        0
                    } else {
                        t.tick_delay
                    }
                }
                CommandMode::Chain => {}
            }
        }
    }

    /// Chaque tick : impulsions en attente, blocs en répétition, chaînes retardées.
    pub(super) fn command_blocks_tick(&mut self) {
        if self.world.tiles.commands().is_empty() || !self.command_blocks_on() {
            return;
        }
        let now = self.tick as i64;
        let mut list: Vec<(i32, i32, i32)> = self.world.tiles.commands().iter().copied().collect();
        list.sort();
        for pos in list {
            let Some((mode, _, _)) = self.command_block_at(pos) else {
                continue;
            };
            let Some(t) = self
                .world
                .tiles
                .get_mut(pos)
                .and_then(|t| t.as_command_mut())
            else {
                continue;
            };
            let run = match mode {
                CommandMode::Impulse | CommandMode::Chain => match t.due {
                    Some(at) if at <= now => {
                        t.due = None;
                        true
                    }
                    _ => false,
                },
                CommandMode::Repeat => {
                    if !(t.auto || t.powered) {
                        false
                    } else if t.wait > 0 {
                        t.wait -= 1;
                        false
                    } else {
                        t.wait = t.tick_delay;
                        true
                    }
                }
            };
            if run {
                self.run_command_chain(pos);
            }
        }
    }

    /// Exécute ce bloc, puis les blocs en chaîne qu'il désigne (ceux sans délai, tout de
    /// suite ; les autres sont programmés).
    fn run_command_chain(&mut self, start: (i32, i32, i32)) {
        let realm = self.realm.clone();
        let now = self.tick as i64;
        let mut pos = start;
        // (règle maxCommandChainLength : blocs exécutés d'affilée au plus)
        let longest = (self.rule_number("maxCommandChainLength").max(0) as usize).min(MAX_CHAIN);
        for depth in 0..longest {
            if self.realm != realm {
                self.enter(&realm);
            }
            let Some((mode, face, conditional)) = self.command_block_at(pos) else {
                return;
            };
            // Un bloc de la chaîne qui n'est pas un bloc « chaîne » l'arrête
            if depth > 0 && mode != CommandMode::Chain {
                return;
            }
            // Conditionnel : le bloc derrière lui (vers lequel il ne pointe pas) a-t-il réussi ?
            let met = !conditional || {
                let back = step(pos, opposite(face));
                self.command_block_at(back).is_some()
                    && self
                        .world
                        .tiles
                        .get(back)
                        .and_then(|t| t.as_command())
                        .map(|t| t.success_count > 0)
                        .unwrap_or(false)
            };
            let Some(t) = self.command_tile(pos) else {
                return;
            };
            // Une fois par tick au plus (une chaîne qui boucle s'arrête là)
            if t.last_execution == now && depth > 0 {
                return;
            }
            t.last_execution = now;
            t.condition_met = met;
            t.last_mode = mode.id();
            let active = t.auto || t.powered;
            let line = t.command.clone();
            let signer = t.signer().to_string();
            let track = t.track_output;
            if met && active && !line.trim().is_empty() {
                let (count, output) = self.run_block_command(pos, &signer, &line);
                if let Some(t) = self.command_tile(pos) {
                    t.success_count = count;
                    if track {
                        t.last_output = output.chars().take(1024).collect();
                    }
                }
            } else if let Some(t) = self.command_tile(pos) {
                t.success_count = 0;
            }
            self.world.tiles.dirty = true;
            self.refresh_decor(pos);
            // (les comparateurs relisent les réussites)
            self.redstone_changed(pos);
            if !active {
                // Bloc inactif (ni courant ni « toujours actif ») : la chaîne s'arrête. Un
                // conditionnel dont la condition manque laisse passer la chaîne, sans s'exécuter.
                return;
            }
            let next = step(pos, face);
            match self.command_block_at(next) {
                Some((CommandMode::Chain, _, _)) => {}
                _ => return,
            }
            let delay = self
                .world
                .tiles
                .get(next)
                .and_then(|t| t.as_command())
                .map(|t| t.tick_delay)
                .unwrap_or(0);
            if delay > 0 {
                if let Some(t) = self.command_tile(next) {
                    t.due = Some(now + delay as i64);
                }
                return;
            }
            pos = next;
        }
    }

    /// Lance une commande au nom d'un bloc de commande : (réussites, sortie).
    fn run_block_command(
        &mut self,
        pos: (i32, i32, i32),
        signer: &str,
        line: &str,
    ) -> (i32, String) {
        let line = line.trim().trim_start_matches('/');
        let words = crate::command::tokens(line);
        let Some(command) = words.first().map(|w| w.to_lowercase()) else {
            return (0, String::new());
        };
        // Les plugins peuvent l'empêcher (ou la changer)
        if self.plugins.listens("CommandBlockExecuteEvent") {
            let state = self.world.get(pos.0, pos.1, pos.2);
            let fields = vec![
                ("block", self.block_json(state, pos)),
                ("command", Json::Str(line.to_string())),
                ("name", Json::Str(signer.to_string())),
                ("world", Json::Str(self.realm.clone())),
            ];
            if cancelled(&self.fire("CommandBlockExecuteEvent", fields)) {
                return (0, String::new());
            }
        }
        let realm = self.realm.clone();
        self.cmd_origin = Some((pos.0 as f32 + 0.5, pos.1 as f32 + 0.5, pos.2 as f32 + 0.5));
        self.cmd_signer = Some(signer.to_string());
        self.cmd_output = Some(Vec::new());
        if REFUSED.contains(&command.as_str()) {
            self.reply(
                None,
                &format!(
                    "§c/{} ne peut pas être lancée par un bloc de commande",
                    command
                ),
            );
        } else if VanillaCommands::get(&command).is_some() {
            self.run_vanilla(None, &command, &words[1..]);
        } else if self.plugins.commands().iter().any(|c| c.0 == command) {
            let args: Vec<&str> = words[1..].iter().map(|s| s.as_str()).take(32).collect();
            let info = self.info();
            self.plugins.set_info(&info, self.tick);
            self.plugins.run_command_as(&command, &args, None);
            self.apply_actions();
        } else {
            self.reply(
                None,
                &format!("§cCommande inconnue : {}", crate::log::clean(&command, 32)),
            );
        }
        let output = self.cmd_output.take().unwrap_or_default();
        self.cmd_origin = None;
        self.cmd_signer = None;
        if self.realm != realm {
            self.enter(&realm);
        }
        let failed = output.iter().any(|l| l.starts_with("§c"));
        let text = output.join("\n");
        // Règle commandBlockOutput : les opérateurs voient ce que disent les blocs
        if self.cfg.vanilla.command_block_output && !text.is_empty() {
            let plain = crate::log::strip_game_colors(&text);
            let line = format!("§7§o[{}: {}]", signer, plain);
            let ops: Vec<SocketAddr> = self
                .clients
                .iter()
                .filter(|(_, c)| c.joined && c.name.as_deref().is_some_and(|n| self.is_op(n)))
                .map(|(a, _)| *a)
                .collect();
            for a in ops {
                self.send(&a, bedrock::ID_TEXT, &bedrock::text_raw(&line));
            }
        }
        ((!failed) as i32, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_block_update_is_read() {
        let mut w = Vec::new();
        w.push(1u8); // bloc
        bedrock::write_varu32(&mut w, (-5i32 as u32) << 1 ^ (-5i32 >> 31) as u32);
        bedrock::write_varu32(&mut w, 70);
        bedrock::write_varu32(&mut w, 12 << 1);
        bedrock::write_varu32(&mut w, 2); // chaîne
        w.push(0); // toujours actif
        w.push(1); // conditionnel
        for s in ["say salut", "", "Porte", ""] {
            bedrock::write_varu32(&mut w, s.len() as u32);
            w.extend_from_slice(s.as_bytes());
        }
        w.push(1);
        w.extend_from_slice(&20u32.to_le_bytes());
        w.push(0);
        let u = read_update(&w).unwrap();
        assert_eq!(u.pos, (-5, 70, 12));
        assert_eq!(u.mode, CommandMode::Chain);
        assert!(!u.redstone && u.conditional && u.track_output && !u.execute_on_first_tick);
        assert_eq!(
            (u.command.as_str(), u.name.as_str(), u.tick_delay),
            ("say salut", "Porte", 20)
        );
        // Wagonnet à commande : ignoré
        assert!(read_update(&[0, 5]).is_none());
        assert_eq!(
            (step((0, 0, 0), 5), opposite(5), opposite(2)),
            ((1, 0, 0), 4, 3)
        );
    }
}
