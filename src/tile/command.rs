//! Bloc de commande (impulsion, chaîne, répétition) : la commande qu'il lance, son nom, son
//! dernier résultat et ses réglages. Les clés sont celles du jeu (relevées dans
//! PowerNukkitX, `BlockEntityCommandBlock`), si bien qu'un bloc venu d'un monde du jeu garde
//! sa commande, et que le jeu remplit l'écran d'édition avec ces données.

use super::tile::Tile;
use crate::block::TileType;
use crate::nbt::Tag;

/// Version des données que le jeu attend.
const VERSION: i32 = 50;
/// Plus longue commande gardée (le jeu en accepte 32 767 caractères).
pub const MAX_COMMAND: usize = 32_767;

/// Mode d'un bloc de commande, comme le jeu le numérote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandMode {
    /// Impulsion (bloc orange) : une fois par signal
    Impulse,
    /// Répétition (bloc violet) : à chaque tick (ou tous les `tick_delay` ticks)
    Repeat,
    /// Chaîne (bloc vert) : quand le bloc qui pointe vers lui vient de s'exécuter
    Chain,
}

impl CommandMode {
    pub fn from_id(id: u32) -> CommandMode {
        match id {
            1 => CommandMode::Repeat,
            2 => CommandMode::Chain,
            _ => CommandMode::Impulse,
        }
    }
    pub fn id(self) -> i32 {
        match self {
            CommandMode::Impulse => 0,
            CommandMode::Repeat => 1,
            CommandMode::Chain => 2,
        }
    }
    /// Nom du bloc dans le jeu.
    pub fn block(self) -> &'static str {
        match self {
            CommandMode::Impulse => "minecraft:command_block",
            CommandMode::Repeat => "minecraft:repeating_command_block",
            CommandMode::Chain => "minecraft:chain_command_block",
        }
    }
    /// Mode d'après le nom du bloc (sans « minecraft: »).
    pub fn of_block(short: &str) -> Option<CommandMode> {
        match short {
            "command_block" => Some(CommandMode::Impulse),
            "repeating_command_block" => Some(CommandMode::Repeat),
            "chain_command_block" => Some(CommandMode::Chain),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandTile {
    pub command: String,
    /// Nom donné dans l'écran du bloc (vide : « ! », comme dans le jeu)
    pub custom_name: String,
    pub last_output: String,
    pub track_output: bool,
    /// Nombre de réussites de la dernière exécution : ce que lit un comparateur, et ce que
    /// regarde un bloc conditionnel placé après
    pub success_count: i32,
    /// « Toujours actif » : sans redstone
    pub auto: bool,
    /// Reçoit un signal de redstone
    pub powered: bool,
    /// Conditionnel : le bloc précédent a réussi
    pub condition_met: bool,
    pub conditional: bool,
    /// Délai en ticks avant l'exécution (répétition : entre deux exécutions)
    pub tick_delay: i32,
    /// Répétition : la première exécution a lieu tout de suite
    pub execute_on_first_tick: bool,
    /// Tick de la dernière exécution (une seule exécution par tick)
    pub last_execution: i64,
    /// Mode, rangé avec le dernier résultat (le jeu le montre dans l'écran)
    pub last_mode: i32,
    /// Impulsion ou chaîne retardée : le tick où elle s'exécutera (non enregistré)
    pub due: Option<i64>,
    /// Répétition : ticks à attendre avant la prochaine exécution (non enregistré)
    pub wait: i32,
}

impl Default for CommandTile {
    fn default() -> Self {
        CommandTile {
            command: String::new(),
            custom_name: String::new(),
            last_output: String::new(),
            track_output: true,
            success_count: 0,
            auto: false,
            powered: false,
            condition_met: false,
            conditional: false,
            tick_delay: 0,
            execute_on_first_tick: true,
            last_execution: 0,
            last_mode: 0,
            due: None,
            wait: 0,
        }
    }
}

impl CommandTile {
    /// Nom qui signe les messages du bloc (`/say`, sortie des commandes).
    pub fn signer(&self) -> &str {
        if self.custom_name.is_empty() {
            "!"
        } else {
            &self.custom_name
        }
    }

    /// Les données telles que le jeu les attend (écran d'édition, mondes du jeu).
    fn fields(&self) -> Vec<(&'static str, Tag)> {
        let b = |v: bool| Tag::Byte(v as i8);
        let mut out = vec![
            ("Command", Tag::string(&self.command)),
            ("LastOutput", Tag::string(&self.last_output)),
            ("LastOutputParams", Tag::List(8, Vec::new())),
            ("TrackOutput", b(self.track_output)),
            ("SuccessCount", Tag::Int(self.success_count)),
            ("auto", b(self.auto)),
            ("powered", b(self.powered)),
            ("conditionMet", b(self.condition_met)),
            ("conditionalMode", b(self.conditional)),
            ("TickDelay", Tag::Int(self.tick_delay)),
            ("ExecuteOnFirstTick", b(self.execute_on_first_tick)),
            ("LastExecution", Tag::Long(self.last_execution)),
            ("LPCommandMode", Tag::Int(self.last_mode)),
            ("LPCondionalMode", b(self.conditional)),
            ("LPRedstoneMode", b(!self.auto)),
            ("Version", Tag::Int(VERSION)),
        ];
        if !self.custom_name.is_empty() {
            out.push(("CustomName", Tag::string(&self.custom_name)));
        }
        out
    }
}

impl Tile for CommandTile {
    fn tile_type(&self) -> TileType {
        TileType::CommandBlock
    }
    fn network_id(&self) -> &'static str {
        "CommandBlock"
    }
    fn as_command(&self) -> Option<&CommandTile> {
        Some(self)
    }
    fn as_command_mut(&mut self) -> Option<&mut CommandTile> {
        Some(self)
    }
    fn comparator_signal(&self) -> Option<u8> {
        Some(self.success_count.clamp(0, 15) as u8)
    }
    fn client_tag(&self, pos: (i32, i32, i32)) -> Option<Tag> {
        let mut fields = vec![
            ("id", Tag::string("CommandBlock")),
            ("x", Tag::Int(pos.0)),
            ("y", Tag::Int(pos.1)),
            ("z", Tag::Int(pos.2)),
            ("isMovable", Tag::Byte(0)),
        ];
        fields.extend(self.fields());
        Some(Tag::compound(fields))
    }
    fn save_extra(&self) -> Vec<(&'static str, Tag)> {
        self.fields()
    }
    fn load_extra(&mut self, key: &str, value: &Tag) {
        let flag = || value.as_i64().unwrap_or(0) != 0;
        let int = || value.as_i64().unwrap_or(0);
        let text =
            |max: usize| -> String { value.as_str().unwrap_or("").chars().take(max).collect() };
        match key {
            "Command" => self.command = text(MAX_COMMAND),
            "CustomName" => self.custom_name = text(64),
            "LastOutput" => self.last_output = text(1024),
            "TrackOutput" => self.track_output = flag(),
            "SuccessCount" => self.success_count = int().clamp(0, i32::MAX as i64) as i32,
            "auto" => self.auto = flag(),
            "powered" => self.powered = flag(),
            "conditionMet" => self.condition_met = flag(),
            "conditionalMode" => self.conditional = flag(),
            "TickDelay" => self.tick_delay = int().clamp(0, 1_000_000) as i32,
            "ExecuteOnFirstTick" => self.execute_on_first_tick = flag(),
            "LastExecution" => self.last_execution = int(),
            "LPCommandMode" => self.last_mode = int().clamp(0, 2) as i32,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_block_keeps_its_settings() {
        let mut t = CommandTile {
            command: "say bonjour".into(),
            custom_name: "Accueil".into(),
            auto: true,
            tick_delay: 20,
            success_count: 3,
            conditional: true,
            ..Default::default()
        };
        assert_eq!(t.signer(), "Accueil");
        assert_eq!(t.comparator_signal(), Some(3));
        let saved = t.save_extra();
        let mut back = CommandTile::default();
        for (k, v) in &saved {
            back.load_extra(k, v);
        }
        assert_eq!(back, t);
        t.custom_name.clear();
        assert_eq!(t.signer(), "!");
        let tag = t.client_tag((1, 2, 3)).unwrap();
        assert_eq!(tag.str_of("id"), Some("CommandBlock"));
        assert_eq!(tag.str_of("Command"), Some("say bonjour"));
        assert_eq!(
            CommandMode::of_block("chain_command_block"),
            Some(CommandMode::Chain)
        );
        assert_eq!(
            CommandMode::from_id(1).block(),
            "minecraft:repeating_command_block"
        );
    }
}
