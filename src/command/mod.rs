//! Commandes du jeu, comme dans Minecraft : mêmes noms, mêmes arguments, mêmes droits.
//!
//! Ce module décrit les commandes (`VanillaCommands`) et fournit de quoi lire leurs arguments ;
//! leur exécution, qui touche au monde et aux joueurs, est faite par le serveur.

pub mod camera;
pub mod selector;

/// Description d'une commande du jeu.
pub struct CommandDef {
    pub name: &'static str,
    /// Clé de traduction du jeu : chaque joueur lit la description dans sa langue
    pub description: &'static str,
    /// Formes de la commande, dans la syntaxe des plugin.yml
    pub usage: &'static str,
    /// Réservée aux opérateurs
    pub op: bool,
}

/// Raccourci pour écrire la table des commandes.
const fn def(
    name: &'static str,
    description: &'static str,
    usage: &'static str,
    op: bool,
) -> CommandDef {
    CommandDef {
        name,
        description,
        usage,
        op,
    }
}

/// Les commandes du jeu connues du serveur.
pub struct VanillaCommands;

impl VanillaCommands {
    /// Commandes intégrées, telles qu'annoncées au jeu (description traduite par le client).
    pub fn all() -> &'static [CommandDef] {
        static ALL: [CommandDef; 48] = [
            def("help", "commands.help.description", "/help", false),
            def("list", "commands.list.description", "/list", false),
            def("me", "commands.me.description", "/me <message:text>", false),
            def("tell", "commands.tell.description", "/tell <target:player> <message:text>", false),
            def("msg", "commands.tell.description", "/msg <target:player> <message:text>", false),
            def("w", "commands.tell.description", "/w <target:player> <message:text>", false),
            def("say", "commands.say.description", "/say <message:text>", true),
            def("gamemode", "commands.gamemode.description", "/gamemode <gameMode:survival|creative|adventure|spectator|default|s|c|a|sp|d|0|1|2|6> [player:player]", true),
            def("give", "commands.give.description", "/give <player:player> <itemName:item> [amount:int] [data:text]", true),
            def("replaceitem", "commands.replaceitem.description", "/replaceitem <entity:entity> <target:player> <slotType:slot.weapon.mainhand|slot.weapon.offhand|slot.hotbar|slot.inventory|slot.armor.head|slot.armor.chest|slot.armor.legs|slot.armor.feet|slot.enderchest> <slotId:int> <itemName:item> [amount:int] [data:int] | /replaceitem <entity:entity> <target:player> <slotType:slot.weapon.mainhand|slot.weapon.offhand|slot.hotbar|slot.inventory|slot.armor.head|slot.armor.chest|slot.armor.legs|slot.armor.feet|slot.enderchest> <slotId:int> <oldItemHandling:destroy|keep> <itemName:item> [amount:int] [data:int]", true),
            def("clear", "commands.clear.description", "/clear [player:player] [itemName:item]", true),
            def("enchant", "commands.enchant.description", "/enchant <player:player> <enchantment:protection|fire_protection|feather_falling|blast_protection|projectile_protection|thorns|respiration|depth_strider|aqua_affinity|sharpness|smite|bane_of_arthropods|knockback|fire_aspect|looting|efficiency|silk_touch|unbreaking|fortune|power|punch|flame|infinity|luck_of_the_sea|lure|frost_walker|mending|binding|vanishing|impaling|riptide|loyalty|channeling|multishot|piercing|quick_charge|soul_speed|swift_sneak> [level:int]", true),
            def("unbreakable", "Rend l'objet tenu incassable (ou de nouveau cassable)", "/unbreakable <player:player> [value:true|false]", true),
            def("effect", "commands.effect.description", "/effect <player:player> <effect:speed|slowness|haste|mining_fatigue|strength|instant_health|instant_damage|jump_boost|nausea|regeneration|resistance|fire_resistance|water_breathing|invisibility|blindness|night_vision|hunger|weakness|poison|wither|health_boost|absorption|saturation|levitation|fatal_poison|conduit_power|slow_falling|bad_omen|village_hero|darkness> [seconds:int] [amplifier:int] [hideParticles:true|false] | /effect <player:player> <mode:clear> [effect:speed|slowness|haste|mining_fatigue|strength|instant_health|instant_damage|jump_boost|nausea|regeneration|resistance|fire_resistance|water_breathing|invisibility|blindness|night_vision|hunger|weakness|poison|wither|health_boost|absorption|saturation|levitation|fatal_poison|conduit_power|slow_falling|bad_omen|village_hero|darkness]", true),
            def("setblock", "commands.setblock.description", "/setblock <position:pos> <tileName:block>", true),
            def("fill", "commands.fill.description", "/fill <from:pos> <to:pos> <tileName:block>", true),
            def("world", "Mondes : liste, ouverture, fermeture, téléportation, copie, remise à neuf", "/world <action:list> | /world <action:load|unload|delete> <name:text> | /world <action:tp> <name:text> [player:player] | /world <action:copy|reset> <name:text> <template:text>", true),
            def("gamerule", "commands.gamerule.description", "/gamerule | /gamerule <rule:commandblockoutput|commandblocksenabled|dodaylightcycle|doentitydrops|dofiretick|doimmediaterespawn|doinsomnia|dolimitedcrafting|domobloot|domobspawning|dotiledrops|doweathercycle|drowningdamage|falldamage|firedamage|freezedamage|keepinventory|locatorbar|mobgriefing|naturalregeneration|projectilescanbreakblocks|pvp|recipesunlock|respawnblocksexplode|sendcommandfeedback|showbordereffect|showcoordinates|showdaysplayed|showdeathmessages|showrecipemessages|showtags|tntexplodes|tntexplosiondropdecay> [value:true|false] | /gamerule <rule:functioncommandlimit|maxcommandchainlength|playerssleepingpercentage|randomtickspeed|spawnradius> [value:int]", true),
            def("function", "commands.function.description", "/function <name:text>", true),
            def("difficulty", "commands.difficulty.description", "/difficulty <difficulty:peaceful|easy|normal|hard|p|e|n|h|0|1|2|3> | /difficulty", true),
            def("weather", "commands.weather.description", "/weather <type:clear|rain|thunder> [duration:int] | /weather <type:query>", true),
            def("time", "commands.time.description", "/time <mode:set> <time:day|night|noon|midnight|sunrise|sunset> | /time <mode:set> <amount:int> | /time <mode:add> <amount:int> | /time <mode:query>", true),
            def("tp", "commands.tp.description", "/tp <destination:pos> | /tp <destination:player> | /tp <victim:player> <destination:pos> | /tp <victim:player> <destination:player>", true),
            def("teleport", "commands.tp.description", "/teleport <destination:pos> | /teleport <destination:player> | /teleport <victim:player> <destination:pos> | /teleport <victim:player> <destination:player>", true),
            def("kill", "commands.kill.description", "/kill [target:player]", true),
            def(
                "locate",
                "commands.locate.description",
                "/locate <mode:structure> <structure:village|desert_pyramid|jungle_temple|mineshaft|pillager_outpost|ancient_city|trail_ruins|trial_chambers|shipwreck|ocean_ruin|igloo|ruined_portal|mansion> | /locate <mode:biome> <biome:biomes>",
                true,
            ),
            def(
                "summon",
                "commands.summon.description",
                "/summon <entityType:cow|pig|sheep|chicken|rabbit|mooshroom|goat|llama|horse|donkey|mule|wolf|cat|villager_v2|iron_golem|zombie|spider|skeleton|stray|creeper|husk|drowned|zombie_villager_v2|cave_spider|silverfish|wither_skeleton|vindicator|pillager|enderman|slime|witch|blaze|ghast|phantom|fox|ocelot|panda|polar_bear|turtle|frog|camel|sniffer|armadillo|strider|snow_golem|skeleton_horse|zombie_horse|trader_llama|wandering_trader|bat|bee|parrot|allay|cod|salmon|tropicalfish|pufferfish|squid|glow_squid|dolphin|axolotl|tadpole|piglin|piglin_brute|zombie_pigman|hoglin|zoglin|magma_cube|endermite|ravager|evocation_illager|bogged|warden|guardian|elder_guardian|shulker|breeze|vex|creaking|copper_golem|happy_ghast|nautilus|zombie_nautilus|camel_husk|parched|sulfur_cube|wither|ender_dragon|ender_crystal> [spawnPos:pos] [spawnEvent:minecraft:entity_born|entity_born|minecraft:on_tame|on_tame]",
                true,
            ),
            def("kick", "commands.kick.description", "/kick <name:player> [reason:text]", true),
            def("xp", "commands.xp.description", "/xp <amount:text> [player:player]", true),
            def("ban", "Bannit un joueur (pour une durée : 30m, 2h, 7d)", "/ban <name:player> [duration:text] [reason:text]", true),
            def("ban-ip", "Bannit une adresse IP, ou celle d'un joueur en jeu", "/ban-ip <target:text> [duration:text] [reason:text]", true),
            def("pardon", "Lève le bannissement d'un joueur", "/pardon <name:text>", true),
            def("pardon-ip", "Lève le bannissement d'une adresse IP", "/pardon-ip <address:text>", true),
            def("banlist", "Liste les bannissements", "/banlist [type:players|ips]", true),
            def("transfer", "Envoie un joueur sur un autre serveur", "/transfer <player:player> <address:text> [port:int]", true),
            def("camera", "commands.camera.description", camera::USAGE, true),
            def("setworldspawn", "commands.setworldspawn.description", "/setworldspawn [spawnPoint:pos]", true),
            def("perm", "Groupes et permissions des joueurs (modérateurs, vip…)", "/perm <action:groups|reload> | /perm <mode:group> <group:text> <action:create|delete|info|default|nodefault> | /perm <mode:group> <group:text> <action:set> <permission:text> <value:true|false|default> | /perm <mode:group> <group:text> <action:inherit|uninherit> <parent:text> | /perm <mode:user> <player:player> <action:info> | /perm <mode:user> <player:player> <action:add|remove> <group:text> | /perm <mode:user> <player:player> <action:set> <permission:text> <value:true|false|default> | /perm <mode:check> <player:player> <permission:text>", true),
            def("op", "commands.op.description", "/op <player:player>", true),
            def("deop", "commands.deop.description", "/deop <player:player>", true),
            def("allowlist", "commands.allowlist.description", "/allowlist <action:on|off|list|reload> | /allowlist <change:add|remove> <name>", true),
            def("whitelist", "commands.allowlist.description", "/whitelist <action:on|off|list|reload> | /whitelist <change:add|remove> <name>", true),
            def("stop", "commands.stop.description", "/stop", true),
            // Commandes propres au serveur, comme sur PocketMine
            def("status", "Affiche la charge et l'état du serveur", "/status", true),
            def("version", "Affiche la version du serveur ou d'un plugin", "/version [plugin:text]", true),
            def("itemname", "Renomme l'objet tenu en main", "/itemname [name:text]", true),
            def("lore", "Écrit la description de l'objet tenu en main", "/lore [lines:text]", true),
            def("timings", "Mesure où passe le temps du serveur", "/timings <option:on|off|reset|report>", true),
        ];
        &ALL
    }

    /// Commande intégrée de ce nom.
    pub fn get(name: &str) -> Option<&'static CommandDef> {
        Self::all().iter().find(|c| c.name == name)
    }
}

/// Découpe une ligne de commande en mots ; les guillemets regroupent plusieurs mots
/// (`/tell "Jean Dupont" bonjour`).
pub fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let (mut quoted, mut started) = (false, false);
    // (dans les crochets d'un sélecteur, `@a[r=10, m=s]`, les espaces ne coupent pas)
    let mut brackets = 0u32;
    for c in line.chars() {
        match c {
            '[' if !quoted && current.starts_with('@') => {
                brackets += 1;
                current.push(c);
                started = true;
            }
            ']' if !quoted && brackets > 0 => {
                brackets -= 1;
                current.push(c);
            }
            c if c.is_whitespace() && brackets > 0 => {}
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
        if out.len() >= 64 {
            break;
        }
    }
    if started {
        out.push(current);
    }
    out
}

/// Une coordonnée telle que le jeu l'écrit : `12`, `-3.5`, `~` (ici) ou `~4` (ici + 4).
pub fn coordinate(word: &str, here: f32) -> Option<f32> {
    let value = match word.strip_prefix('~') {
        Some("") => here,
        Some(rest) => here + rest.parse::<f32>().ok()?,
        None => word.parse::<f32>().ok()?,
    };
    if value.is_finite() && value.abs() <= 3.0e7 {
        Some(value)
    } else {
        None
    }
}

/// Trois coordonnées à partir de `args[at]`, relatives à `here` si elles commencent par `~`.
pub fn position(args: &[String], at: usize, here: (f32, f32, f32)) -> Option<(f32, f32, f32)> {
    Some((
        coordinate(args.get(at)?, here.0)?,
        coordinate(args.get(at + 1)?, here.1)?,
        coordinate(args.get(at + 2)?, here.2)?,
    ))
}

/// Heure du monde demandée par `/time set` : un mot du jeu ou un nombre de ticks.
pub fn time_of(word: &str) -> Option<i64> {
    Some(match word {
        "day" => 1000,
        "noon" => 6000,
        "sunset" => 12000,
        "night" => 13000,
        "midnight" => 18000,
        "sunrise" => 23000,
        other => other
            .parse::<i64>()
            .ok()
            .filter(|t| (0..=i32::MAX as i64).contains(t))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_cut_like_the_game_does() {
        assert_eq!(
            tokens("tell \"Jean Dupont\"  bonjour à tous"),
            vec!["tell", "Jean Dupont", "bonjour", "à", "tous"]
        );
        assert_eq!(tokens("  "), Vec::<String>::new());
        assert_eq!(tokens("give Alex \"\" 3"), vec!["give", "Alex", "", "3"]);
    }

    #[test]
    fn coordinates_can_be_relative() {
        let args: Vec<String> = ["~", "~2", "-7.5"].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            position(&args, 0, (1.0, 64.0, 3.0)),
            Some((1.0, 66.0, -7.5))
        );
        assert_eq!(position(&args, 1, (0.0, 0.0, 0.0)), None);
        assert_eq!(coordinate("abc", 0.0), None);
        assert_eq!(coordinate("1e30", 0.0), None);
    }

    #[test]
    fn times_and_definitions() {
        assert_eq!(time_of("night"), Some(13000));
        assert_eq!(time_of("250"), Some(250));
        assert_eq!(time_of("-4"), None);
        assert!(VanillaCommands::get("gamemode")
            .map(|c| c.op)
            .unwrap_or(false));
        assert!(!VanillaCommands::get("tell").map(|c| c.op).unwrap_or(true));
        // Chaque usage se lit sans perte : au moins une forme, toutes gardées
        for c in VanillaCommands::all() {
            let forms = crate::bedrock::command_overloads(c.usage);
            let written = c.usage.matches(" | /").count() + 1;
            assert!(!forms.is_empty() && forms.len() <= written, "{}", c.name);
        }
    }
}
