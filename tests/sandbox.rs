//! Bac à sable des plugins : un plugin protégé ne sort pas de son dossier, ne lance rien
//! sur la machine, et ne peut ni figer le serveur ni épuiser sa mémoire.

use std::path::PathBuf;
use std::time::Instant;

use basalt::lua::{Action, Info, LVal, PluginManager};

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("basalt-sandbox-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(data_of(&d));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Dossier des données des plugins de test (à côté du dossier des plugins, `<dossier>-data`).
fn data_of(d: &std::path::Path) -> PathBuf {
    d.with_file_name(format!("{}-data", d.file_name().unwrap().to_string_lossy()))
}

/// Dépose un plugin : `<nom>/plugin.yml` et `<nom>/src/main.lua`.
fn write_plugin(d: &std::path::Path, name: &str, code: &str) {
    let root = d.join(name);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("plugin.yml"), format!("name: {}\nversion: 1.0.0\nmain: main.lua\napi: 1\n", name)).unwrap();
    std::fs::write(root.join("src").join("main.lua"), code).unwrap();
}

/// Charge un plugin et renvoie les textes qu'il a publiés avec `server.set_motd`.
fn run(tag: &str, code: &str, sandbox: bool) -> Option<(Vec<String>, PluginManager, PathBuf)> {
    let d = dir(tag);
    write_plugin(&d, "essai", code);
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return None; // pas de bibliothèque Lua sur cette machine
    }
    m.set_sandbox(sandbox, "", 16);
    m.load_all(&Info::default(), &[]);
    let said = m.take_actions().into_iter().filter_map(|a| if let Action::SetMotd(s) = a { Some(s) } else { None }).collect();
    Some((said, m, d))
}

#[test]
fn only_what_the_server_gives_is_reachable() {
    let secret = dir("secret").join("secret.txt");
    std::fs::write(&secret, "confidentiel").unwrap();
    let code = format!(
        r#"
local out = {{}}
local function say(k, v) out[#out + 1] = k .. "=" .. tostring(v) end
for _, name in ipairs({{"io", "os", "debug", "package", "load", "loadfile", "dofile", "collectgarbage", "loadstring"}}) do
  say(name, _G[name])
end
say("dump", string.dump)
say("time", type(server.time()))
say("anciennes", select(2, pcall(function() return server.every end)))
say("on", select(2, pcall(function() return server.on end)))
say("outside", server.read([[{secret}]]))
say("parent", server.read("../../essai/src/main.lua"))
say("drive", server.write("C:/x.txt", "x"))
say("require", (pcall(require, "../autre")))
say("written", server.write("note.txt", "bon"))
say("appended", server.append("note.txt", "jour"))
say("inside", server.read("note.txt"))
say("module", require("extra").valeur)
local globals = {{}}
for k in pairs(_G) do globals[#globals + 1] = k end
table.sort(globals)
say("globals", table.concat(globals, ","))
server.setMotd(table.concat(out, ";"))
"#,
        secret = secret.display()
    );
    let d = dir("sys");
    write_plugin(&d, "essai", &code);
    std::fs::write(d.join("essai").join("src").join("extra.lua"), "return { valeur = 42 }").unwrap();
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let text: String = m.take_actions().into_iter().filter_map(|a| if let Action::SetMotd(s) = a { Some(s) } else { None }).collect();
    for expected in [
        "io=nil", "os=nil", "debug=nil", "package=nil", "load=nil", "loadfile=nil", "dofile=nil", "collectgarbage=nil",
        "dump=nil", "time=number", "server.every n'existe plus : utilisez server.everySeconds(secondes, fonction)", "server.on n'existe plus : utilisez les événements", "outside=nil", "parent=nil", "drive=false", "require=false",
        "written=true", "appended=true", "inside=bonjour", "module=42",
        "globals=EntityDamageEvent,EventPriority,GameMode,PlayerInteractEvent,TextFormat,_G,_VERSION,assert,coroutine,error,getmetatable,ipairs,math,next,pairs,pcall,print,rawequal,rawget,rawlen,rawset,require,select,server,setmetatable,string,table,tonumber,tostring,type,utf8,xpcall",
    ] {
        assert!(text.contains(expected), "attendu « {} » dans : {}", expected, text);
    }
    assert_eq!(std::fs::read_to_string(data_of(&d).join("essai").join("note.txt")).unwrap(), "bonjour");
}

#[test]
fn endless_loops_are_interrupted_even_when_caught() {
    let code = r#"
server.command("boucle", function() while true do end end)
server.command("ruse", function()
  while true do pcall(function() while true do end end) end
end)
server.command("coroutine", function()
  while true do coroutine.resume(coroutine.create(function() while true do end end)) end
end)
server.command("sain", function() server.setMotd("vivant") end)
"#;
    let (_, mut m, _d) = match run("loop", code, true) {
        Some(r) => r,
        None => return,
    };
    let interrupted = |m: &mut PluginManager, event: &str| {
        let start = Instant::now();
        m.run_command(event, &[]);
        let took = start.elapsed().as_millis();
        assert!(took >= 150 && took < 3000, "{} : interrompu après {} ms", event, took);
    };
    interrupted(&mut m, "boucle");
    interrupted(&mut m, "ruse");
    // Le plugin reste utilisable après deux dépassements
    m.run_command("sain", &[]);
    assert_eq!(m.take_actions(), vec![Action::SetMotd("vivant".into())]);
    // Au troisième, il est désactivé : plus aucun de ses gestionnaires n'est appelé
    interrupted(&mut m, "coroutine");
    m.run_command("sain", &[]);
    assert_eq!(m.take_actions(), vec![]);
}

#[test]
fn memory_is_capped() {
    let code = r#"
server.command("gros", function() local s = string.rep("x", 200 * 1024 * 1024) end)
server.command("petits", function()
  local t = {}
  for i = 1, 100000000 do t[i] = "morceau numero " .. i end
end)
server.command("sain", function() server.setMotd("vivant") end)
"#;
    let (_, mut m, _d) = match run("mem", code, true) {
        Some(r) => r,
        None => return,
    };
    let start = Instant::now();
    m.run_command("gros", &[]);
    m.run_command("petits", &[]);
    assert!(start.elapsed().as_millis() < 3000);
    m.run_command("sain", &[]);
    assert_eq!(m.take_actions(), vec![Action::SetMotd("vivant".into())]);
}

#[test]
fn trusted_plugins_keep_full_access() {
    let (said, m, _d) = match run("trust", r#"server.setMotd(type(os.execute) .. "," .. type(package) .. "," .. type(server.read))"#, false) {
        Some(r) => r,
        None => return,
    };
    assert_eq!(said, vec!["function,table,function".to_string()]);
    assert!(!m.plugins[0].sandboxed());
}

#[test]
fn player_objects_reach_plugins_and_change_the_player() {
    use basalt::lua::PlayerSnap;
    let code = r#"
local Accueil = {}
function Accueil:onPlayerJoin(event)
  local player = event:getPlayer()
  local x, y, z = player:getPosition()
  server.setMotd(table.concat({
    "Bienvenue " .. player, player.name, player:getName(), player:getDisplayName(),
    player:getHealth(), player:getMaxHealth(), player:getXpLevel(), x, y, z,
    tostring(player:isOnline()), tostring(player == server.getPlayer("Enzo")),
    #server.getOnlinePlayers(), tostring(server.getPlayer("Personne")),
  }, "|"))
  player:setMaxHealth(40)
  player:setHealth(player:getMaxHealth())
  player:setXpLevel(player:getXpLevel() + 5)
  player:setDisplayName("Enzo le Grand")
  player:setNameTag("[Admin] Enzo")
  player:sendMessage("salut")
  player:teleport(1, 2, 3)
  player:save()
  player:kick("au revoir")
  server.log("vie lue après modification : " .. player:getHealth())
end
server.registerEvents(Accueil)
"#;
    let (_, mut m, _d) = match run("player", code, true) {
        Some(r) => r,
        None => return,
    };
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        display_name: "Enzo".into(),
        name_tag: "Enzo".into(),
        health: 12.0,
        max_health: 20.0,
        food: 20.0,
        xp_level: 3,
        xp_progress: 0.5,
        pos: (1.5, -58.0, 7.0),
        first_played: 1000,
        ..Default::default()
    });
    m.set_info(&info, 1);
    m.fire("PlayerJoinEvent", r#"{"player":"Enzo","joinMessage":""}"#);
    let actions = m.take_actions();
    assert_eq!(
        actions,
        vec![
            Action::SetMotd("Bienvenue Enzo|Enzo|Enzo|Enzo|12.0|20.0|3|1.5|-59.62|7.0|true|true|1|nil".into()),
            Action::PlayerSet("Enzo".into(), "max_health".into(), LVal::Num(40.0)),
            Action::PlayerSet("Enzo".into(), "health".into(), LVal::Num(40.0)),
            Action::PlayerSet("Enzo".into(), "xp_level".into(), LVal::Num(8.0)),
            Action::PlayerSet("Enzo".into(), "display".into(), LVal::Str("Enzo le Grand".into())),
            Action::PlayerSet("Enzo".into(), "tag".into(), LVal::Str("[Admin] Enzo".into())),
            Action::PlayerMessage("Enzo".into(), "salut".into()),
            Action::PlayerTeleport("Enzo".into(), 1.0, 2.0 + 1.62, 3.0),
            Action::PlayerSave("Enzo".into()),
            Action::Kick("Enzo".into(), "au revoir".into()),
        ]
    );
}

#[test]
fn plugins_with_a_manifest_load_in_dependency_order() {
    use basalt::lua::{has_permission, PlayerSnap};
    use basalt::plugin::manifest::PermDefault;
    let d = dir("manifest");
    let write = |folder: &str, file: &str, text: &str| {
        std::fs::create_dir_all(d.join(folder)).unwrap();
        std::fs::write(d.join(folder).join(file), text).unwrap();
    };
    // « Gardien » dépend de « Economie », rangé après lui dans l'ordre alphabétique des dossiers
    write(
        "a-gardien",
        "plugin.yml",
        "name: Gardien\nversion: 1.2.0\nmain: demarrage.lua\napi: 1\ndescription: Liste noire\nauthor: Enzo\ndepend: [Economie]\ncommands:\n  expulser:\n    description: Expulse un joueur\n    permission: gardien.expulser\n  oubliee:\n    description: Jamais traitée\npermissions:\n  gardien.voir:\n    default: true\n",
    );
    write("a-gardien/src", "demarrage.lua", r#"
local outil = require("outil")
server.command("expulser", function(args) server.setMotd("expulsion de " .. args[1]) end)
local Gardien = {}
function Gardien:onEnable(event)
  local p = event:getPlugin()
  server.setMotd(p.name .. " " .. p.version .. " par " .. p.authors[1] .. " : " .. outil.message)
end
function Gardien:onPlayerJoin(event)
  local joueur = event:getPlayer()
  server.setMotd(tostring(joueur:hasPermission("gardien.voir")) .. "," .. tostring(joueur:hasPermission("gardien.expulser")) .. "," .. tostring(joueur:isOp()))
  joueur:setPermission("gardien.expulser", true)
  server.log("après réglage : " .. tostring(joueur:hasPermission("gardien.expulser")))
end
server.registerEvents(Gardien)
"#);
    write("a-gardien/src", "outil.lua", r#"return { message = "prêt" }"#);
    write("z-economie", "plugin.yml", "name: Economie\nversion: 0.3\n");
    write("z-economie/src", "main.lua", r#"server.setMotd("economie chargée")"#);
    // Fiches refusées : dépendance absente, interface inconnue, fichier principal hors du dossier
    write("orphelin", "plugin.yml", "name: Orphelin\nversion: 1\ndepend: [Absent]\n");
    write("orphelin/src", "main.lua", r#"server.setMotd("ne doit pas tourner")"#);
    write("futur", "plugin.yml", "name: Futur\nversion: 1\napi: 99\n");
    write("futur/src", "main.lua", r#"server.setMotd("ne doit pas tourner")"#);
    write("evade", "plugin.yml", "name: Evade\nversion: 1\nmain: ../z-economie/main.lua\n");

    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let names: Vec<&str> = m.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Economie", "Gardien"]);
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("economie chargée".into()), Action::SetMotd("Gardien 1.2.0 par Enzo : prêt".into())]
    );
    // Commandes et permissions déclarées
    assert_eq!(m.commands(), vec![("expulser".to_string(), "Expulse un joueur".to_string(), "Gardien".to_string())]);
    assert_eq!(m.command_permission("expulser").as_deref(), Some("gardien.expulser"));
    let declared = m.permissions();
    assert!(declared.contains(&("gardien.voir".to_string(), PermDefault::Everyone)));
    assert!(declared.contains(&("gardien.expulser".to_string(), PermDefault::Op)));
    assert!(m.run_command("expulser", &["Griefer"]));
    assert_eq!(m.take_actions(), vec![Action::SetMotd("expulsion de Griefer".into())]);

    // Permissions vues par le plugin : accordée à tous, réservée aux opérateurs, puis réglée pour le joueur
    let player = PlayerSnap { name: "Enzo".into(), display_name: "Enzo".into(), health: 20.0, max_health: 20.0, ..Default::default() };
    assert!(has_permission(&player, &declared, "gardien.voir"));
    assert!(!has_permission(&player, &declared, "gardien.expulser"));
    assert!(!has_permission(&player, &declared, "inconnue"));
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(player);
    info.perms = std::sync::Arc::new(declared);
    m.set_info(&info, 1);
    m.fire("PlayerJoinEvent", r#"{"player":"Enzo","joinMessage":""}"#);
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("true,false,false".into()), Action::PlayerSet("Enzo".into(), "perm:gardien.expulser".into(), LVal::Bool(true))]
    );
}

#[test]
fn a_stuck_plugin_never_holds_the_server() {
    use basalt::plugin::host::PluginHost;
    use std::time::Duration;
    let d = dir("host");
    // « lent » reste coincé plusieurs secondes dans une seule opération de la bibliothèque
    // standard, que rien ne peut interrompre ; « boucle » tourne sans fin en Lua.
    write_plugin(
        &d,
        "essai",
        r#"
server.command("lent", function() string.find(string.rep("a", 300), ".-.-.-b") server.setMotd("lent fini") end)
server.command("boucle", function() while true do end end)
server.command("sain", function(args) server.setMotd("sain " .. args[1]) end)
server.registerEvent("PlayerChatEvent", function(event) event:setMessage("relu : " .. event:getMessage()) end)
"#,
    );
    let mut host = PluginHost::new(&d, &data_of(&d), true, "", 16);
    if !host.available() {
        return;
    }
    host.load_all(&Info::default(), &[]);
    assert_eq!(host.catalog().plugins.len(), 1);

    // Plugin en règle : tout se passe comme un appel direct, réponse comprise
    let state = basalt::json::parse(r#"{"player":"Enzo","message":"bonjour"}"#).unwrap();
    let out = host.fire("PlayerChatEvent", &state).expect("réponse");
    assert_eq!(out.get("message").and_then(|m| m.as_str()), Some("relu : bonjour"));
    host.run_command("sain", &["1"]);
    assert_eq!(host.take_actions(), vec![Action::SetMotd("sain 1".into())]);

    // Plugin coincé : le serveur reprend la main en quelques dizaines de millisecondes,
    // et les appels suivants ne l'attendent plus du tout
    let start = Instant::now();
    host.run_command("lent", &[]);
    let first = start.elapsed();
    assert!(first < Duration::from_millis(200), "premier appel : {:?}", first);
    let start = Instant::now();
    for i in 0..200 {
        host.run_command("sain", &[&(100 + i).to_string()]);
        host.run_timers(i as u64);
    }
    let burst = start.elapsed();
    assert!(burst < Duration::from_millis(200), "200 événements pendant le blocage : {:?}", burst);
    assert_eq!(host.take_actions(), vec![]);

    // Quand le plugin se débloque, ce qu'il avait en file est exécuté et ses effets arrivent
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while seen.len() < 201 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        seen.extend(host.take_actions());
    }
    assert_eq!(seen.first(), Some(&Action::SetMotd("lent fini".into())));
    assert_eq!(seen.len(), 201);

    // Boucle sans fin : le serveur n'attend pas, le plugin est interrompu, puis désactivé à la troisième
    for _ in 0..3 {
        let start = Instant::now();
        host.run_command("boucle", &[]);
        assert!(start.elapsed() < Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(400));
    }
    host.run_command("sain", &["2"]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(host.take_actions(), vec![], "un plugin désactivé ne doit plus être appelé");
}

/// Copie un plugin fourni avec le serveur dans un dossier de test.
fn copy_bundled(plugin: &str, to: &std::path::Path) {
    // (plugins fournis dans plugins/, plugins d'exemple dans examples/plugins/)
    let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fourni = racine.join("plugins").join(plugin);
    let from = if fourni.exists() { fourni } else { racine.join("examples").join("plugins").join(plugin) };
    let target = to.join(plugin);
    copy_tree(&from, &target);
}

/// Copie un dossier et ses sous-dossiers (les plugins peuvent être répartis en plusieurs fichiers).
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn easyedit_edits_the_world_by_itself() {
    use basalt::lua::PlayerSnap;
    use basalt::world::World;
    let d = dir("easyedit");
    copy_bundled("EasyEdit", &d);
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    let data = basalt::data::GameData::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/data"))).unwrap();
    let names = std::sync::Arc::new(data.block_names_for_plugins());
    let mut world = World::new();
    let mut info = Info::default();
    info.blocks = Some(names.clone());
    info.world = Some(world.view());
    m.set_sandbox(true, "", 64);
    m.load_all(&info, &[]);
    assert_eq!(m.plugins.len(), 1, "EasyEdit doit se charger dans le bac à sable");
    let cmds: Vec<String> = m.commands().into_iter().map(|c| c.0).collect();
    for expected in ["wand", "pos1", "pos2", "set", "replace", "walls", "sphere", "hsphere", "cyl", "hcyl", "copy", "cut", "paste", "stack", "move", "count", "undo", "redo", "size", "easyedit"] {
        assert!(cmds.contains(&expected.to_string()), "commande {} absente", expected);
        assert_eq!(m.command_permission(expected).as_deref(), Some("easyedit.use"));
    }
    // Un opérateur, les yeux en (10.5, -58.38, -3.5) : ses pieds sont dans le bloc (10, -60, -4)
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap { name: "Enzo".into(), display_name: "Enzo".into(), pos: (10.5, -58.38, -3.5), op: true, held: "minecraft:wooden_axe".into(), yaw: 0.0, pitch: -80.0, ..Default::default() });
    info.perms = std::sync::Arc::new(m.permissions());
    let stone = data.default_state("minecraft:stone").unwrap();
    let grass = data.default_state("minecraft:grass_block").unwrap();
    let air = data.default_state("minecraft:air").unwrap();

    // Le serveur, réduit à l'essentiel : à chaque tick, une vue du monde pour le plugin, puis
    // les blocs qu'il pose sont appliqués. Renvoie les messages adressés au joueur.
    let tick = std::cell::Cell::new(1u64);
    let run = |m: &mut PluginManager, world: &mut World, info: &mut Info, command: Option<(&str, &[&str])>, ticks: u64| -> Vec<String> {
        let mut said = Vec::new();
        let apply = |actions: Vec<Action>, world: &mut World, said: &mut Vec<String>| {
            for a in actions {
                match a {
                    Action::SetBlocks(list) => {
                        for (x, y, z, s) in list {
                            world.set(x, y, z, s);
                        }
                    }
                    Action::PlayerMessage(_, text) => said.push(text),
                    _ => {}
                }
            }
        };
        if let Some((name, args)) = command {
            info.world = Some(world.view());
            m.set_info(info, tick.get());
            m.run_command_as(name, args, Some("Enzo"));
            m.clear_world();
            let actions = m.take_actions();
            apply(actions, world, &mut said);
        }
        for _ in 0..ticks {
            tick.set(tick.get() + 1);
            info.world = Some(world.view());
            m.set_info(info, tick.get());
            m.run_timers(tick.get());
            m.clear_world();
            let actions = m.take_actions();
            apply(actions, world, &mut said);
        }
        said
    };

    // Sans sélection : un message, rien ne change
    let said = run(&mut m, &mut world, &mut info, Some(("set", &["stone"])), 2);
    assert!(said.iter().any(|s| s.contains("deux coins")), "{:?}", said);
    assert_eq!(world.edit_count(), 0);

    // La baguette : casser = premier coin, cliquer = second ; les deux gestes sont annulés
    info.world = Some(world.view());
    m.set_info(&info, tick.get());
    let broke = m.fire("BlockBreakEvent", r#"{"player":"Enzo","block":{"name":"minecraft:grass_block","x":0,"y":-61,"z":0},"drops":[]}"#).unwrap();
    assert!(broke.contains("\"cancelled\":true"), "{}", broke);
    let clicked = m.fire("PlayerInteractEvent", r#"{"player":"Enzo","block":{"name":"minecraft:stone","x":4,"y":-58,"z":4},"action":1}"#).unwrap();
    assert!(clicked.contains("\"cancelled\":true"), "{}", clicked);
    m.take_actions();

    // /set stone : 5 × 4 × 5 = 100 blocs, posés par le plugin lui-même
    let said = run(&mut m, &mut world, &mut info, Some(("set", &["stone"])), 3);
    assert!(said.iter().any(|s| s.contains("100 blocs modifiés")), "{:?}", said);
    assert_eq!(world.get(0, -61, 0), stone);
    assert_eq!(world.get(4, -58, 4), stone);
    assert_eq!(world.get(5, -58, 4), air);
    // /count stone
    let said = run(&mut m, &mut world, &mut info, Some(("count", &["stone"])), 2);
    assert_eq!(said, vec!["§a100 blocs.".to_string()]);
    // /undo : le terrain d'origine revient ; /redo le refait
    run(&mut m, &mut world, &mut info, Some(("undo", &[])), 3);
    assert_eq!(world.get(0, -61, 0), grass);
    assert_eq!(world.get(4, -58, 4), air);
    assert_eq!(world.edit_count(), 0);
    run(&mut m, &mut world, &mut info, Some(("redo", &[])), 3);
    assert_eq!(world.get(4, -58, 4), stone);

    // /copy puis /paste : la copie est relative aux pieds du joueur (10, -60, -4)
    run(&mut m, &mut world, &mut info, Some(("copy", &[])), 0);
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (30.5, -58.38, -3.5);
    run(&mut m, &mut world, &mut info, Some(("paste", &["a"])), 3);
    assert_eq!(world.get(20, -61, 0), stone, "collé 20 blocs plus loin");
    assert_eq!(world.get(24, -58, 4), stone);

    // Une grosse opération (sphère de rayon 20, plus de 20 000 blocs) se fait en plusieurs ticks
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (100.5, -38.38, 100.5);
    let said = run(&mut m, &mut world, &mut info, Some(("sphere", &["glass", "20"])), 1);
    assert!(said.iter().any(|s| s.contains("en cours")), "{:?}", said);
    let said = run(&mut m, &mut world, &mut info, None, 200);
    assert!(said.iter().any(|s| s.contains("Sphère") && s.contains("blocs modifiés")), "{:?}", said);
    let glass = data.default_state("minecraft:glass").unwrap();
    assert_eq!(world.get(100, -40, 100), glass, "centre de la sphère");

    // Un très grand /set (300 000 blocs, plus que l'ancienne limite) : pas de plafond, et le
    // travail est découpé, sans jamais dépasser le temps d'un appel
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (300.5, -58.38, 300.5);
    run(&mut m, &mut world, &mut info, Some(("pos1", &[])), 0);
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (399.5, -29.38, 399.5);
    run(&mut m, &mut world, &mut info, Some(("pos2", &[])), 0);
    let start = Instant::now();
    let said = run(&mut m, &mut world, &mut info, Some(("set", &["stone"])), 600);
    assert!(said.iter().any(|s| s.contains("Remplissage : 300000 blocs modifiés")), "{:?}", said);
    assert!(!said.iter().any(|s| s.contains("ne s'annule pas")), "{:?}", said);
    assert_eq!((world.get(300, -60, 300), world.get(399, -31, 399)), (stone, stone));
    eprintln!("/set de 300 000 blocs : {:?}", start.elapsed());

    // La baguette donne une hache en bois ; depuis la console, rien ne se passe
    m.run_command_as("wand", &[], Some("Enzo"));
    assert!(m.take_actions().contains(&Action::PlayerGive("Enzo".into(), "minecraft:wooden_axe".into(), 1)));
    let _ = std::fs::remove_dir_all(&d);
}

/// Les outils simples : config.yml, données enregistrées, minuteries en secondes qu'on
/// arrête, message à tous, couleurs, joueur trouvé sans tenir compte des majuscules, et un
/// événement mal écrit signalé avec le bon nom.
#[test]
fn simple_tools_for_beginners() {
    use basalt::lua::PlayerSnap;
    let code = r#"
local config = server.getConfig({ message = "Bienvenue !", kit = true, diamants = 3, mondes = { "a", "b" } })
local points = server.loadData("points", {})
points.Steve = (points.Steve or 0) + 1
server.saveData("points", points)
local relu = server.loadData("points", {})
local compte = 0
local boucle = server.everySeconds(0.1, function(t) compte = compte + 1 if compte == 3 then t:stop() end end)
local plus_tard = server.afterSeconds(1, function() server.log("jamais") end)
plus_tard:stop()
local faute = select(2, pcall(server.registerEvent, "PlayerJionEvent", function() end))
server.registerEvent("PlayerDisconnectEvent", function(event) server.setMotd("parti:" .. event:getPlayerName() .. ":" .. event:getAddress()) end)
server.command("etat", function()
  server.broadcast(TextFormat.GREEN .. config.message)
  server.setMotd(table.concat({ config.message, tostring(config.kit), config.diamants, #config.mondes,
    relu.Steve, compte, tostring(boucle:isRunning()), tostring(plus_tard:isRunning()),
    tostring(server.getPlayer("enzo")), tostring(faute:find("PlayerJoinEvent", 1, true) ~= nil) }, "|"))
end)
"#;
    let (_, mut m, d) = match run("simple", code, true) {
        Some(r) => r,
        None => return,
    };
    let yml = std::fs::read_to_string(data_of(&d).join("essai").join("config.yml")).unwrap();
    assert!(yml.contains("message: \"Bienvenue !\"") && yml.contains("kit: true") && yml.contains("diamants: 3") && yml.contains("mondes: [\"a\", \"b\"]"), "{}", yml);
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap { name: "Enzo".into(), ..Default::default() });
    m.set_info(&info, 1);
    for tick in 1..=20 {
        m.run_timers(tick);
    }
    m.take_actions();
    m.run_command("etat", &[]);
    let actions = m.take_actions();
    assert!(actions.contains(&Action::PlayerMessage("Enzo".into(), "§aBienvenue !".into())), "{:?}", actions);
    assert!(actions.contains(&Action::SetMotd("Bienvenue !|true|3|2|1|3|false|false|Enzo|true".into())), "{:?}", actions);
    m.dispatch("disconnect", &[LVal::Str("1.2.3.4:5".into()), LVal::Str("Enzo".into())]);
    assert!(m.take_actions().contains(&Action::SetMotd("parti:Enzo:1.2.3.4:5".into())));
    // L'administrateur change un réglage : il est relu, et les autres restent
    std::fs::write(data_of(&d).join("essai").join("config.yml"), "message: Salut\ndiamants: 5 # commentaire\n").unwrap();
    let mut m2 = PluginManager::new(&d);
    m2.set_sandbox(true, "", 16);
    m2.load_all(&Info::default(), &[]);
    m2.set_info(&info, 1);
    m2.take_actions();
    m2.run_command("etat", &[]);
    let actions = m2.take_actions();
    assert!(actions.iter().any(|a| matches!(a, Action::SetMotd(s) if s.starts_with("Salut|true|5|2|2|"))), "{:?}", actions);
    let yml = std::fs::read_to_string(data_of(&d).join("essai").join("config.yml")).unwrap();
    assert!(yml.contains("kit: true"), "réglage manquant ajouté : {}", yml);
}

/// Les exemples du guide du débutant (docs/exemples) se chargent et font ce qu'ils disent.
#[test]
fn beginner_examples_work() {
    use basalt::lua::PlayerSnap;
    let d = dir("exemples");
    for f in ["Bienvenue", "Spawn", "Annonces", "Protection", "Points", "Regles", "Rubis", "Creatures", "Menus"] {
        copy_tree(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs").join("exemples").join(f), &d.join(f));
    }
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    assert_eq!(m.plugins.len(), 9, "tous les exemples se chargent");
    let mut info = Info::default();
    for (name, op) in [("Admin", true), ("Lea", false)] {
        std::sync::Arc::make_mut(&mut info.players).push(name.into());
        std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap { name: name.into(), op, pos: (100.5, 65.62, 200.5), ..Default::default() });
    }
    m.set_info(&info, 1);
    m.take_actions();
    // Bienvenue : message, annonce, kit pour un nouveau
    let joined = m.fire("PlayerJoinEvent", r#"{"player":"Lea","joinMessage":"Lea a rejoint la partie"}"#).unwrap();
    assert!(joined.contains("§eLea vient d'arriver"), "{}", joined);
    m.dispatch("load", &[LVal::Player("Lea".into()), LVal::Bool(true)]);
    let a = m.take_actions();
    assert!(a.contains(&Action::PlayerMessage("Lea".into(), "§aBienvenue sur le serveur !".into())), "{:?}", a);
    assert!(a.iter().any(|x| matches!(x, Action::PlayerGive(n, i, 8) if n == "Lea" && i == "minecraft:bread")), "{:?}", a);
    assert!(std::fs::read_to_string(data_of(&d).join("Bienvenue").join("config.yml")).unwrap().starts_with("# Réglages du plugin Bienvenue"));
    // Spawn : refusé à un non-opérateur, enregistré puis utilisé
    m.run_command_as("setspawn", &[], Some("Lea"));
    m.run_command_as("setspawn", &[], Some("Admin"));
    m.run_command_as("spawn", &[], Some("Lea"));
    let a = m.take_actions();
    assert!(a.contains(&Action::PlayerMessage("Lea".into(), "§cRéservé aux opérateurs.".into())), "{:?}", a);
    assert!(a.contains(&Action::PlayerTeleport("Lea".into(), 100.5, 65.62, 200.5)), "{:?}", a);
    assert!(std::fs::read_to_string(data_of(&d).join("Spawn").join("spawn.data")).unwrap().contains("y = 64"));
    // Protection : près du centre, Léa ne casse pas, l'administrateur si
    let near = |who: &str| format!(r#"{{"player":"{}","block":{{"name":"minecraft:stone","x":3,"y":64,"z":-5}},"drops":[]}}"#, who);
    let r = m.fire("BlockBreakEvent", &near("Lea")).unwrap();
    assert!(r.contains("\"cancelled\":true"), "{}", r);
    let r = m.fire("BlockBreakEvent", &near("Admin")).unwrap();
    assert!(!r.contains("\"cancelled\":true"), "{}", r);
    // Points (MONITOR) : le bloc refusé à Léa ne compte pas, celui cassé plus loin si
    m.fire("BlockBreakEvent", r#"{"player":"Lea","block":{"name":"minecraft:dirt","x":300,"y":64,"z":300},"drops":[]}"#);
    m.take_actions();
    m.run_command_as("points", &[], Some("Lea"));
    let a = m.take_actions();
    assert!(a.iter().any(|x| matches!(x, Action::PlayerMessage(n, t) if n == "Lea" && t.contains("Vous avez 1 points"))), "{:?}", a);
    // Menus : /jeux ouvre le menu au style du pack (marqueur à la fin du titre)
    m.run_command_as("jeux", &[], Some("Lea"));
    let sent = m.take_actions().into_iter().find_map(|a| if let Action::Modify(_, kind, _, _, sheet) = a { (kind == "form").then_some(sheet) } else { None });
    let sent = sent.expect("menu envoyé");
    assert!(sent.starts_with("Lea\t") && sent.contains("JEUX§u§0§0§r") && sent.contains("textures/items/bed_red") && sent.contains("0 joueur"), "{}", sent);
    // Annonces : toutes les 10 minutes
    for tick in 1..=12_000 {
        m.run_timers(tick);
    }
    let a = m.take_actions();
    assert!(a.iter().any(|x| matches!(x, Action::PlayerMessage(n, t) if n == "Lea" && t.contains("Pensez à lire les règles"))), "{:?}", a);
}

#[test]
fn plugins_ask_to_modify_items_and_blocks() {
    let code = r#"
server.items.modify("minecraft:bread", { food = 20, leftover = "minecraft:bowl" })
server.blocks.modify("minecraft:gravel", { falls = false, drops = { ["minecraft:flint"] = 2, "minecraft:stick" } })
server.blocks.reset("minecraft:sand")
-- Les fautes sont signalées au plugin, sans rien demander au serveur
local ok1, why1 = pcall(server.items.modify, "minecraft:bread", { hardness = 3 })
local ok2, why2 = pcall(server.blocks.modify, "minecraft:gravel", { falls = "oui" })
server.setMotd(tostring(ok1) .. tostring(ok2) .. (why1:find("valeurs possibles") and "A" or "?") .. (why2:find("attend boolean") and "B" or "?"))
"#;
    let d = dir("modify");
    write_plugin(&d, "essai", code);
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let mut asked: Vec<(String, String, String, String)> = Vec::new();
    let mut said = String::new();
    for a in m.take_actions() {
        match a {
            Action::Modify(_, kind, name, key, value) => asked.push((kind, name, key, value)),
            Action::SetMotd(s) => said = s,
            _ => {}
        }
    }
    asked.sort();
    let row = |a: &str, b: &str, c: &str, d: &str| (a.to_string(), b.to_string(), c.to_string(), d.to_string());
    assert_eq!(
        asked,
        vec![
            row("block", "minecraft:gravel", "drops", "minecraft:flint=2,minecraft:stick=1"),
            row("block", "minecraft:gravel", "falls", "false"),
            row("block", "minecraft:sand", "reset", ""),
            row("item", "minecraft:bread", "food", "20"),
            row("item", "minecraft:bread", "leftover", "minecraft:bowl"),
        ]
    );
    assert_eq!(said, "falsefalseAB");
}

/// La forme d'un plugin : plugin.yml, code dans src/, fichiers fournis dans resources/,
/// données dans plugin_data/<nom>/. Les formes d'avant sont refusées, et les données qu'un
/// ancien plugin gardait dans son dossier sont reprises.
#[test]
fn plugins_have_src_resources_and_a_data_folder() {
    let d = dir("forme");
    write_plugin(
        &d,
        "Boutique",
        r#"
local outils = require("outils.texte")
local copie = server.saveDefaultConfig()
local config = server.getConfig({ prix = 10, devise = "or" })
local vieux = server.loadData("ventes", { total = 0 })
server.setMotd(table.concat({
  outils.nom, tostring(copie), config.prix, config.devise, tostring(config.nouveau),
  server.getDataFolder():sub(-15), tostring(server.getResource("aide.txt")),
  tostring(server.saveResource("aide.txt")), tostring(server.getResource("../plugin.yml")),
  vieux.total,
}, "|"))
"#,
    );
    let root = d.join("Boutique");
    std::fs::create_dir_all(root.join("src").join("outils")).unwrap();
    std::fs::write(root.join("src").join("outils").join("texte.lua"), r#"return { nom = "outils" }"#).unwrap();
    std::fs::create_dir_all(root.join("resources")).unwrap();
    std::fs::write(root.join("resources").join("config.yml"), "# Prix de base\nprix: 25\nnouveau: true\n").unwrap();
    std::fs::write(root.join("resources").join("aide.txt"), "Tapez /acheter").unwrap();
    // Données d'une version précédente, rangées dans le dossier du plugin
    std::fs::write(root.join("ventes.data"), "return { total = 7 }\n").unwrap();
    // Formes refusées : simple fichier, dossier sans plugin.yml, code hors de src/
    std::fs::write(d.join("ancien.lua"), r#"server.setMotd("ne doit pas tourner")"#).unwrap();
    std::fs::create_dir_all(d.join("SansFiche")).unwrap();
    std::fs::write(d.join("SansFiche").join("main.lua"), r#"server.setMotd("ne doit pas tourner")"#).unwrap();
    std::fs::create_dir_all(d.join("Racine")).unwrap();
    std::fs::write(d.join("Racine").join("plugin.yml"), "name: Racine\nversion: 1\nmain: main.lua\n").unwrap();
    std::fs::write(d.join("Racine").join("main.lua"), r#"server.setMotd("ne doit pas tourner")"#).unwrap();

    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let names: Vec<&str> = m.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Boutique"]);
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("outils|true|25|or|true|-data/Boutique/|Tapez /acheter|true|nil|7".into())]
    );
    let data = data_of(&d).join("Boutique");
    let yml = std::fs::read_to_string(data.join("config.yml")).unwrap();
    assert!(yml.starts_with("# Prix de base\nprix: 25") && yml.contains("devise: \"or\""), "{}", yml);
    assert_eq!(std::fs::read_to_string(data.join("aide.txt")).unwrap(), "Tapez /acheter");
    assert!(data.join("ventes.data").is_file() && !root.join("ventes.data").exists(), "anciennes données reprises");
    // Le resources/config.yml n'est jamais modifié
    assert_eq!(std::fs::read_to_string(root.join("resources").join("config.yml")).unwrap(), "# Prix de base\nprix: 25\nnouveau: true\n");
}

/// Formulaires : la description envoyée au jeu, puis la réponse rendue au plugin (bouton
/// compté à partir de 1, choix oui/non, valeurs des champs par ordre et par nom, fermeture).
#[test]
fn forms_are_described_and_answered() {
    let code = r#"
local jeux = server.form("§g§rJEUX", "Où aller ?")
jeux:button("BEDWARS\n12 joueurs", "textures/ui/jeux/bedwars")
jeux:button("SKYWARS", "https://exemple.fr/sky.png")
local prix = server.form("Market")
prix:button("Potion", nil, "§a10K")
prix:button("Épée", nil, "un prix beaucoup trop long, coupé")
jeux:onSubmit(function(joueur, bouton) server.setMotd("bouton " .. bouton .. " par " .. joueur:getName()) end)
jeux:onClose(function(joueur) server.setMotd("fermé par " .. joueur:getName()) end)
local sur = server.modal("Sûr ?", "Vraiment ?", "Oui", "Non")
sur:onSubmit(function(joueur, oui) server.setMotd("modal " .. tostring(oui)) end)
local fiche = server.customForm("Fiche")
fiche:label("Bonjour")
fiche:input("Pseudo", "ton nom", "", "pseudo")
fiche:toggle("PvP", true)
fiche:dropdown("Équipe", { "Rouge", "Bleu" }, 2, "equipe")
fiche:slider("Volume", 0, 10, 1, 5)
fiche:onSubmit(function(joueur, v) server.setMotd(table.concat({ v.pseudo, tostring(v[3]), v.equipe, v[5], tostring(v[1]) }, "|")) end)
server.command("menus", function(args, joueur)
  jeux:send(joueur) sur:send(joueur) fiche:send(joueur)
end)
server.command("prix", function(args, joueur) prix:send(joueur) end)
"#;
    let (_, mut m, _d) = match run("forms", code, true) {
        Some(r) => r,
        None => return,
    };
    m.run_command_as("menus", &[], Some("Enzo"));
    let sent: Vec<(String, String)> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| if let Action::Modify(_, kind, id, _, sheet) = a { (kind == "form").then_some((id, sheet)) } else { None })
        .collect();
    assert_eq!(sent.len(), 3, "{:?}", sent);
    let (id1, s1) = &sent[0];
    assert_eq!(id1, "essai#1");
    assert_eq!(
        s1,
        r#"Enzo	{"type":"form","title":"§g§rJEUX","content":"Où aller ?","buttons":[{"image":{"data":"textures/ui/jeux/bedwars","type":"path"},"text":"BEDWARS\n12 joueurs"},{"image":{"data":"https://exemple.fr/sky.png","type":"url"},"text":"SKYWARS"}]}"#
    );
    assert!(sent[1].1.contains(r#""type":"modal""#) && sent[1].1.contains(r#""button1":"Oui""#));
    let custom = basalt::json::parse(sent[2].1.split_once('\t').unwrap().1).unwrap();
    assert_eq!(custom.get("content").and_then(|c| c.as_arr()).map(|a| a.len()), Some(5));
    // Partie droite d'une ligne : en tête, sur 16 octets exactement (§ compte pour 2)
    m.run_command_as("prix", &[], Some("Enzo"));
    let sheet = m.take_actions().into_iter().find_map(|a| if let Action::Modify(_, k, _, _, s) = a { (k == "form").then_some(s) } else { None }).unwrap();
    let v = basalt::json::parse(sheet.split_once('\t').unwrap().1).unwrap();
    let texts: Vec<String> = v.get("buttons").and_then(|b| b.as_arr()).unwrap().iter().map(|b| b.get("text").and_then(|t| t.as_str()).unwrap().to_string()).collect();
    assert_eq!(texts[0], "§a10K§r§r§r Potion");
    assert_eq!(texts[0].len() - "Potion".len(), 16);
    assert_eq!(&texts[1][..16], "un prix beaucoup");
    assert_eq!(&texts[1][16..], "Épée");
    let p = || LVal::Player("Enzo".into());
    m.dispatch("form_response", &[p(), LVal::Str("essai#1".into()), LVal::Num(1.0)]);
    m.dispatch("form_response", &[p(), LVal::Str("essai#3".into()), LVal::Bool(false)]);
    m.dispatch(
        "form_response",
        &[p(), LVal::Str("essai#4".into()), LVal::List(vec![LVal::Nil, LVal::Str("Lea".into()), LVal::Bool(true), LVal::Num(0.0), LVal::Num(7.0)])],
    );
    let motd = |actions: Vec<Action>| -> Vec<String> { actions.into_iter().filter_map(|a| if let Action::SetMotd(s) = a { Some(s) } else { None }).collect() };
    let mut said = motd(m.take_actions());
    // Le même formulaire, rouvert puis fermé sans réponse
    m.run_command_as("menus", &[], Some("Enzo"));
    m.take_actions();
    m.dispatch("form_response", &[p(), LVal::Str("essai#1".into()), LVal::Nil]);
    said.extend(motd(m.take_actions()));
    assert_eq!(said, vec!["bouton 2 par Enzo", "modal false", "Lea|true|1|7|nil", "fermé par Enzo"]);
}

#[test]
fn inventory_items_carry_a_name_and_a_description() {
    let code = r#"
local menu = server.inventory("Boutique", 27)
server.command("remplir", function()
menu:setItem(1, "minecraft:diamond", 3, { name = "§bDiamant", lore = { "§7Prix : 10", "Clic : acheter" } })
menu:setItem(2, "minecraft:apple", 1, { name = "Pomme" })
menu:setItem(3, "minecraft:stone")
end)
"#;
    let (_, mut m, _d) = match run("inventaires", code, true) {
        Some(r) => r,
        None => return,
    };
    m.run_command_as("remplir", &[], Some("Enzo"));
    let sets: Vec<String> = m.take_actions().into_iter().filter_map(|a| if let Action::Modify(_, k, _, op, s) = a { (k == "menu" && op == "set").then_some(s) } else { None }).collect();
    assert_eq!(sets, vec!["1\tminecraft:diamond\t3\t§bDiamant\t§7Prix : 10\u{1f}Clic : acheter", "2\tminecraft:apple\t1\tPomme\t", "3\tminecraft:stone\t1"]);
}

#[test]
fn data_files_cannot_fill_the_disk_nor_reach_devices() {
    let code = r#"
-- (en plusieurs commandes : chacune a sa propre limite de temps, et une machine chargée
-- ne fait pas échouer le test)
local bloc = string.rep("x", 1024 * 1024)
local petits, ok, suivant = 0, 0, 1
server.command("remplir1", function()
  if suivant == 1 then server.append("gros.txt", bloc) end
  for i = suivant, suivant + 499 do if server.write("f" .. i .. ".txt", "a") then petits = petits + 1 end end
  suivant = suivant + 500
end)
server.command("remplir2", function()
  for i = 1, 20 do if server.append("gros.txt", bloc) then ok = ok + 1 end end
end)
server.command("remplir3", function()
  local remplace = server.write("gros.txt", "petit")
  local apres = server.append("f1.txt", bloc)
  server.setMotd(ok .. "|" .. petits .. "|" .. tostring(remplace) .. "|" .. tostring(apres))
end)
server.command("peripheriques", function()
  local r = {}
  for _, nom in ipairs({ "con", "NUL.txt", "dossier/aux.json", "com1", "LPT9.log", "console.txt", "nulle.txt" }) do
    r[#r + 1] = nom .. "=" .. tostring(server.write(nom, "x") == true)
  end
  server.setMotd(table.concat(r, ","))
end)
"#;
    let (_, mut m, d) = match run("quota", code, true) {
        Some(r) => r,
        None => return,
    };
    m.run_command("peripheriques", &[]);
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("con=false,NUL.txt=false,dossier/aux.json=false,com1=false,LPT9.log=false,console.txt=true,nulle.txt=true".into())]
    );
    // (2 500 petits fichiers en cinq fois, 100 ajouts d'un Mo en cinq fois)
    for c in ["remplir1", "remplir1", "remplir1", "remplir1", "remplir1", "remplir2", "remplir2", "remplir2", "remplir2", "remplir2", "remplir3"] {
        m.run_command(c, &[]);
    }
    // 2000 fichiers par lancement (gros.txt et les deux du test précédent compris) ; 64 Mo au plus : après 1 Mo et les
    // petits fichiers, 62 ajouts d'un Mo passent, pas le suivant ; réécrire un fichier
    // en plus petit libère la place
    assert_eq!(m.take_actions(), vec![Action::SetMotd("62|1997|true|true".into())]);
    let size = std::fs::metadata(data_of(&d).join("essai").join("gros.txt")).map(|m| m.len()).unwrap_or(0);
    assert_eq!(size, 5);
}

#[test]
fn tricks_to_escape_or_choke_the_sandbox_fail() {
    let code = r#"
local r = {}
local function try(name, f)
  local ok, err = pcall(f)
  r[#r + 1] = name .. "=" .. (ok and tostring(err) or "erreur")
end
-- la table des chaînes : le plugin ne doit pas y trouver de quoi sortir
try("mt", function() local m = getmetatable("") return type(m) == "table" and (m.__index == string) and rawget(m, "__index") ~= nil and "partagee" or tostring(m) end)
-- la mémoire : une chaîne géante est refusée sans tuer le serveur
try("rep", function() return #string.rep("x", 1024 * 1024 * 1024, ",") end)
try("format", function() return #string.format("%99999999d", 1) end)
-- les fonctions retirées restent introuvables même par des chemins détournés
try("debug", function() return tostring(rawget(_G, "debug")) .. tostring(rawget(_G, "package")) .. tostring(rawget(_G, "require")) end)
try("io", function() return tostring(rawget(_G, "io")) .. tostring(os and os.execute) .. tostring(os and os.remove) end)
try("loadbin", function() return tostring((load(string.dump(function() end)))) end)
try("collect", function() return tostring(collectgarbage) end)
-- remplacer les fonctions de chaînes ne trompe pas les contrôles de chemins du serveur
try("detour", function()
  local find, match, gsub, gmatch, sub, lower = string.find, string.match, string.gsub, string.gmatch, string.sub, string.lower
  string.find = function() return nil end
  string.match = function(s) return s end
  string.gsub = function(s) return s, 0 end
  string.sub = function() return "" end
  local ok = server.write("../evasion.txt", "x")
  local ok2 = server.write("a/../../evasion2.txt", "x")
  string.find, string.match, string.gsub, string.gmatch, string.sub, string.lower = find, match, gsub, gmatch, sub, lower
  return tostring(ok) .. tostring(ok2)
end)
server.setMotd(table.concat(r, ";"))
"#;
    let Some((said, _m, _d)) = run("evasion", code, true) else { return };
    let text = said.join("|");
    eprintln!("{}", text);
    assert!(text.contains("rep=erreur"), "{}", text);
    assert!(text.contains("format=erreur"), "{}", text);
    assert!(text.contains("debug=nilnil"), "{}", text);
    assert!(text.contains("detour=falsefalse"), "{}", text);
    assert!(!data_of(&_d).join("evasion.txt").exists() && !_d.join("evasion2.txt").exists());
    assert!(text.contains("io=nilnilnil"), "{}", text);
    assert!(text.contains("loadbin=nil") || text.contains("loadbin=erreur"), "{}", text);
}
