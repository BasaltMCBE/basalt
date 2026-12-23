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
    std::fs::write(
        root.join("plugin.yml"),
        format!("name: {}\nversion: 1.0.0\nmain: main.lua\napi: 1\n", name),
    )
    .unwrap();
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
    let said = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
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
    std::fs::write(
        d.join("essai").join("src").join("extra.lua"),
        "return { valeur = 42 }",
    )
    .unwrap();
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let text: String = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    for expected in [
        "io=nil", "os=nil", "debug=nil", "package=nil", "load=nil", "loadfile=nil", "dofile=nil", "collectgarbage=nil",
        "dump=nil", "time=number", "server.every n'existe plus : utilisez server.getScheduler():scheduleRepeatingTask(fonction, ticks)", "server.on n'existe plus : utilisez les événements", "outside=nil", "parent=nil", "drive=false", "require=false",
        "written=true", "appended=true", "inside=bonjour", "module=42",
        "globals=Arg,AsyncTask,ClosureTask,Command,EntityDamageEvent,EventPriority,GameMode,Item,Listener,PlayerInteractEvent,PluginBase,Task,TextFormat,Tile,_G,_VERSION,assert,class,coroutine,error,getmetatable,ipairs,math,next,pairs,pcall,print,rawequal,rawget,rawlen,rawset,require,select,server,setmetatable,string,table,tonumber,tostring,type,utf8,xpcall",
    ] {
        assert!(text.contains(expected), "attendu « {} » dans : {}", expected, text);
    }
    assert_eq!(
        std::fs::read_to_string(data_of(&d).join("essai").join("note.txt")).unwrap(),
        "bonjour"
    );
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
        assert!(
            (150..3000).contains(&took),
            "{} : interrompu après {} ms",
            event,
            took
        );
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

/// Un plugin hostile redéfinit la globale `type` pour tromper la détection des dépassements
/// de limite, puis boucle à l'infini en avalant l'erreur du chien de garde avec `pcall`. La
/// détection passant par une copie de `type` hors de sa portée, elle résiste : le plugin est
/// quand même interrompu puis désactivé. Sans ce durcissement, l'appel ne revenait jamais et
/// le serveur ne pouvait même plus s'arrêter proprement.
#[test]
fn the_time_limit_resists_a_plugin_overriding_type() {
    let code = r#"
type = function() return "boolean" end
string.sub = function() return "" end
server.command("ruse", function()
  while true do pcall(function() while true do end end) end
end)
"#;
    let (_, mut m, _d) = match run("loop_type", code, true) {
        Some(r) => r,
        None => return,
    };
    let start = Instant::now();
    m.run_command("ruse", &[]);
    let took = start.elapsed().as_millis();
    assert!(
        (150..3000).contains(&took),
        "ruse : interrompu après {} ms (le plugin a échappé au chien de garde)",
        took
    );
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

/// La mémoire comptée comprend les objets abandonnés que Lua n'a pas encore ramassés : ils ne
/// doivent pas faire refuser un plugin qui garde peu de choses.
#[test]
fn garbage_does_not_count_as_used_memory() {
    // Environ 10 Mo gardés sur 16 permis : Lua, de lui-même, attend 20 Mo pour ramasser
    let code = r#"
local kept = {}
for i = 1, 100000 do kept[i] = { i } end
server.command("jetables", function()
  for i = 1, 300000 do local t = { i } end
  server.setMotd("fini")
end)
server.command("gardes", function()
  for i = 1, 100000000 do kept[#kept + 1] = { i } end
  server.setMotd("jamais")
end)
server.command("lache", function()
  kept = {}
  server.setMotd("vivant")
end)
"#;
    let (_, mut m, _d) = match run("garbage", code, true) {
        Some(r) => r,
        None => return,
    };
    for round in 0..5 {
        m.run_command("jetables", &[]);
        assert_eq!(
            m.take_actions(),
            vec![Action::SetMotd("fini".into())],
            "tour {round} : refusé pour de la mémoire libérable"
        );
    }
    // Ce que le plugin garde vraiment reste plafonné, sans le désactiver : c'est un refus de
    // mémoire, pas un dépassement de temps
    for _ in 0..4 {
        m.run_command("gardes", &[]);
        assert_eq!(m.take_actions(), vec![]);
    }
    m.run_command("lache", &[]);
    assert_eq!(m.take_actions(), vec![Action::SetMotd("vivant".into())]);
}

#[test]
fn trusted_plugins_keep_full_access() {
    let (said, m, _d) = match run(
        "trust",
        r#"server.setMotd(type(os.execute) .. "," .. type(package) .. "," .. type(server.read))"#,
        false,
    ) {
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
            Action::SetMotd(
                "Bienvenue Enzo|Enzo|Enzo|Enzo|12.0|20.0|3|1.5|-59.62|7.0|true|true|1|nil".into()
            ),
            Action::PlayerSet("Enzo".into(), "max_health".into(), LVal::Num(40.0)),
            Action::PlayerSet("Enzo".into(), "health".into(), LVal::Num(40.0)),
            Action::PlayerSet("Enzo".into(), "xp_level".into(), LVal::Num(8.0)),
            Action::PlayerSet(
                "Enzo".into(),
                "display".into(),
                LVal::Str("Enzo le Grand".into())
            ),
            Action::PlayerSet(
                "Enzo".into(),
                "tag".into(),
                LVal::Str("[Admin] Enzo".into())
            ),
            Action::PlayerMessage("Enzo".into(), "salut".into()),
            Action::PlayerTeleport("Enzo".into(), 1.0, 2.0 + 1.62, 3.0, None),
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
    write(
        "a-gardien/src",
        "demarrage.lua",
        r#"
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
"#,
    );
    write(
        "a-gardien/src",
        "outil.lua",
        r#"return { message = "prêt" }"#,
    );
    write("z-economie", "plugin.yml", "name: Economie\nversion: 0.3\n");
    write(
        "z-economie/src",
        "main.lua",
        r#"server.setMotd("economie chargée")"#,
    );
    // Fiches refusées : dépendance absente, interface inconnue, fichier principal hors du dossier
    write(
        "orphelin",
        "plugin.yml",
        "name: Orphelin\nversion: 1\ndepend: [Absent]\n",
    );
    write(
        "orphelin/src",
        "main.lua",
        r#"server.setMotd("ne doit pas tourner")"#,
    );
    write("futur", "plugin.yml", "name: Futur\nversion: 1\napi: 99\n");
    write(
        "futur/src",
        "main.lua",
        r#"server.setMotd("ne doit pas tourner")"#,
    );
    write(
        "evade",
        "plugin.yml",
        "name: Evade\nversion: 1\nmain: ../z-economie/main.lua\n",
    );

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
        vec![
            Action::SetMotd("economie chargée".into()),
            Action::SetMotd("Gardien 1.2.0 par Enzo : prêt".into())
        ]
    );
    // Commandes et permissions déclarées
    assert_eq!(
        m.commands(),
        vec![(
            "expulser".to_string(),
            "Expulse un joueur".to_string(),
            "Gardien".to_string()
        )]
    );
    assert_eq!(
        m.command_permission("expulser").as_deref(),
        Some("gardien.expulser")
    );
    let declared = m.permissions();
    assert!(declared.contains(&("gardien.voir".to_string(), PermDefault::Everyone)));
    assert!(declared.contains(&("gardien.expulser".to_string(), PermDefault::Op)));
    assert!(m.run_command("expulser", &["Griefer"]));
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("expulsion de Griefer".into())]
    );

    // Permissions vues par le plugin : accordée à tous, réservée aux opérateurs, puis réglée pour le joueur
    let player = PlayerSnap {
        name: "Enzo".into(),
        display_name: "Enzo".into(),
        health: 20.0,
        max_health: 20.0,
        ..Default::default()
    };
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
        vec![
            Action::SetMotd("true,false,false".into()),
            Action::PlayerSet(
                "Enzo".into(),
                "perm:gardien.expulser".into(),
                LVal::Bool(true)
            )
        ]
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
    assert_eq!(
        out.get("message").and_then(|m| m.as_str()),
        Some("relu : bonjour")
    );
    host.run_command("sain", &["1"]);
    assert_eq!(host.take_actions(), vec![Action::SetMotd("sain 1".into())]);

    // Plugin coincé : le serveur reprend la main en quelques dizaines de millisecondes,
    // et les appels suivants ne l'attendent plus du tout
    let start = Instant::now();
    host.run_command("lent", &[]);
    let first = start.elapsed();
    assert!(
        first < Duration::from_millis(200),
        "premier appel : {:?}",
        first
    );
    let start = Instant::now();
    for i in 0..200 {
        host.run_command("sain", &[&(100 + i).to_string()]);
        host.run_timers(i as u64);
    }
    let burst = start.elapsed();
    assert!(
        burst < Duration::from_millis(200),
        "200 événements pendant le blocage : {:?}",
        burst
    );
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
    assert_eq!(
        host.take_actions(),
        vec![],
        "un plugin désactivé ne doit plus être appelé"
    );
}

/// Copie un plugin fourni avec le serveur dans un dossier de test.
fn copy_bundled(plugin: &str, to: &std::path::Path) {
    // (plugins fournis dans plugins/, plugins d'exemple dans examples/plugins/)
    let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fourni = racine.join("plugins").join(plugin);
    let from = if fourni.exists() {
        fourni
    } else {
        racine.join("examples").join("plugins").join(plugin)
    };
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
    let data = basalt::data::GameData::load(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data"
    )))
    .unwrap();
    let names = std::sync::Arc::new(data.block_names_for_plugins());
    let mut world = World::new();
    let mut info = Info::default();
    info.blocks = Some(names.clone());
    info.world = Some(world.view());
    m.set_sandbox(true, "", 64);
    m.load_all(&info, &[]);
    assert_eq!(
        m.plugins.len(),
        1,
        "EasyEdit doit se charger dans le bac à sable"
    );
    let cmds: Vec<String> = m.commands().into_iter().map(|c| c.0).collect();
    for expected in [
        "wand", "pos1", "pos2", "set", "replace", "walls", "sphere", "hsphere", "cyl", "hcyl",
        "copy", "cut", "paste", "stack", "move", "count", "undo", "redo", "size", "easyedit",
    ] {
        assert!(
            cmds.contains(&expected.to_string()),
            "commande {} absente",
            expected
        );
        assert_eq!(
            m.command_permission(expected).as_deref(),
            Some("easyedit.use")
        );
    }
    // Un opérateur, les yeux en (10.5, -58.38, -3.5) : ses pieds sont dans le bloc (10, -60, -4)
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        display_name: "Enzo".into(),
        pos: (10.5, -58.38, -3.5),
        op: true,
        held: "minecraft:wooden_axe".into(),
        yaw: 0.0,
        pitch: -80.0,
        ..Default::default()
    });
    info.perms = std::sync::Arc::new(m.permissions());
    let stone = data.default_state("minecraft:stone").unwrap();
    let grass = data.default_state("minecraft:grass_block").unwrap();
    let air = data.default_state("minecraft:air").unwrap();

    // Le serveur, réduit à l'essentiel : à chaque tick, une vue du monde pour le plugin, puis
    // les blocs qu'il pose sont appliqués. Renvoie les messages adressés au joueur.
    let tick = std::cell::Cell::new(1u64);
    let run = |m: &mut PluginManager,
               world: &mut World,
               info: &mut Info,
               command: Option<(&str, &[&str])>,
               ticks: u64|
     -> Vec<String> {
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
    assert!(
        said.iter().any(|s| s.contains("100 blocs modifiés")),
        "{:?}",
        said
    );
    assert_eq!(world.get(0, -61, 0), stone);
    assert_eq!(world.get(4, -58, 4), stone);
    assert_eq!(world.get(5, -58, 4), air);
    // /count stone
    let said = run(
        &mut m,
        &mut world,
        &mut info,
        Some(("count", &["stone"])),
        2,
    );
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
    let said = run(
        &mut m,
        &mut world,
        &mut info,
        Some(("sphere", &["glass", "20"])),
        1,
    );
    assert!(said.iter().any(|s| s.contains("en cours")), "{:?}", said);
    let said = run(&mut m, &mut world, &mut info, None, 200);
    assert!(
        said.iter()
            .any(|s| s.contains("Sphère") && s.contains("blocs modifiés")),
        "{:?}",
        said
    );
    let glass = data.default_state("minecraft:glass").unwrap();
    assert_eq!(world.get(100, -40, 100), glass, "centre de la sphère");

    // Un très grand /set (300 000 blocs, plus que l'ancienne limite) : pas de plafond, et le
    // travail est découpé, sans jamais dépasser le temps d'un appel
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (300.5, -58.38, 300.5);
    run(&mut m, &mut world, &mut info, Some(("pos1", &[])), 0);
    std::sync::Arc::make_mut(&mut info.pdata)[0].pos = (399.5, -29.38, 399.5);
    run(&mut m, &mut world, &mut info, Some(("pos2", &[])), 0);
    let start = Instant::now();
    let said = run(
        &mut m,
        &mut world,
        &mut info,
        Some(("set", &["stone"])),
        600,
    );
    assert!(
        said.iter()
            .any(|s| s.contains("Remplissage : 300000 blocs modifiés")),
        "{:?}",
        said
    );
    assert!(
        !said.iter().any(|s| s.contains("ne s'annule pas")),
        "{:?}",
        said
    );
    assert_eq!(
        (world.get(300, -60, 300), world.get(399, -31, 399)),
        (stone, stone)
    );
    eprintln!("/set de 300 000 blocs : {:?}", start.elapsed());

    // La baguette donne une hache en bois ; depuis la console, rien ne se passe
    m.run_command_as("wand", &[], Some("Enzo"));
    assert!(m.take_actions().contains(&Action::PlayerGive(
        "Enzo".into(),
        "minecraft:wooden_axe".into(),
        1
    )));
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
local boucle = server.getScheduler():scheduleRepeatingTask(function(t) compte = compte + 1 if compte == 3 then t:cancel() end end, 2)
local plus_tard = server.getScheduler():scheduleDelayedTask(function() server.log("jamais") end, 20)
plus_tard:cancel()
local faute = select(2, pcall(server.registerEvent, "PlayerJionEvent", function() end))
server.registerEvent("PlayerDisconnectEvent", function(event) server.setMotd("parti:" .. event:getPlayerName() .. ":" .. event:getAddress()) end)
server.command("etat", function()
  server.broadcast(TextFormat.GREEN .. config.message)
  server.setMotd(table.concat({ config.message, tostring(config.kit), config.diamants, #config.mondes,
    relu.Steve, compte, tostring(not boucle:isCancelled()), tostring(not plus_tard:isCancelled()),
    tostring(server.getPlayer("enzo")), tostring(faute:find("PlayerJoinEvent", 1, true) ~= nil) }, "|"))
end)
"#;
    let (_, mut m, d) = match run("simple", code, true) {
        Some(r) => r,
        None => return,
    };
    let yml = std::fs::read_to_string(data_of(&d).join("essai").join("config.yml")).unwrap();
    assert!(
        yml.contains("message: \"Bienvenue !\"")
            && yml.contains("kit: true")
            && yml.contains("diamants: 3")
            && yml.contains("mondes: [\"a\", \"b\"]"),
        "{}",
        yml
    );
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        ..Default::default()
    });
    m.set_info(&info, 1);
    for tick in 1..=20 {
        m.run_timers(tick);
    }
    m.take_actions();
    m.run_command("etat", &[]);
    let actions = m.take_actions();
    assert!(
        actions.contains(&Action::PlayerMessage(
            "Enzo".into(),
            "§aBienvenue !".into()
        )),
        "{:?}",
        actions
    );
    assert!(
        actions.contains(&Action::SetMotd(
            "Bienvenue !|true|3|2|1|3|false|false|Enzo|true".into()
        )),
        "{:?}",
        actions
    );
    m.dispatch(
        "disconnect",
        &[LVal::Str("1.2.3.4:5".into()), LVal::Str("Enzo".into())],
    );
    assert!(m
        .take_actions()
        .contains(&Action::SetMotd("parti:Enzo:1.2.3.4:5".into())));
    // L'administrateur change un réglage : il est relu, et les autres restent
    std::fs::write(
        data_of(&d).join("essai").join("config.yml"),
        "message: Salut\ndiamants: 5 # commentaire\n",
    )
    .unwrap();
    let mut m2 = PluginManager::new(&d);
    m2.set_sandbox(true, "", 16);
    m2.load_all(&Info::default(), &[]);
    m2.set_info(&info, 1);
    m2.take_actions();
    m2.run_command("etat", &[]);
    let actions = m2.take_actions();
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, Action::SetMotd(s) if s.starts_with("Salut|true|5|2|2|"))),
        "{:?}",
        actions
    );
    let yml = std::fs::read_to_string(data_of(&d).join("essai").join("config.yml")).unwrap();
    assert!(
        yml.contains("kit: true"),
        "réglage manquant ajouté : {}",
        yml
    );
}

/// config.yml : listes en lignes, tables {…}, sections dans des listes, et tables par défaut
/// écrites lisiblement puis relues à l'identique.
#[test]
fn config_reads_lists_and_tables() {
    let code = r#"
local c = server.getConfig({
  coffres = { { nom = "commun", objets = { "pain", "pomme" } }, { nom = "rare", poids = 2 } },
  prix = { pain = 3 },
  section = { a = 1, b = 2 },
})
local function dump(v)
  if type(v) ~= "table" then return tostring(v) end
  local ks = {} for k in pairs(v) do ks[#ks + 1] = k end
  table.sort(ks, function(a, b) return tostring(a) < tostring(b) end)
  local o = {} for _, k in ipairs(ks) do o[#o + 1] = tostring(k) .. "=" .. dump(v[k]) end
  return "{" .. table.concat(o, ",") .. "}"
end
server.setMotd(dump(c))
"#;
    let d = dir("config-listes");
    write_plugin(&d, "essai", code);
    let data = data_of(&d).join("essai");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        data.join("config.yml"),
        "mondes:\n  - lobby\n  - \"pvp: box\" # commentaire\nautres:\n- a\n- b\nflow: {x: 1, y: [2, {z: \"t # u\"}]}\nsection:\n  a: 5\n",
    )
    .unwrap();
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    let said: Vec<String> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    let expected = "{autres={1=a,2=b},coffres={1={nom=commun,objets={1=pain,2=pomme}},2={nom=rare,poids=2}},flow={x=1,y={1=2,2={z=t # u}}},mondes={1=lobby,2=pvp: box},prix={pain=3},section={a=5,b=2}}";
    assert_eq!(said, vec![expected.to_string()]);
    let yml = std::fs::read_to_string(data.join("config.yml")).unwrap();
    assert!(
        yml.contains("coffres:\n  - nom: \"commun\"\n    objets: [\"pain\", \"pomme\"]\n  - nom: \"rare\"\n    poids: 2\nprix:\n  pain: 3\n"),
        "{}",
        yml
    );
    // Relu par un second chargement : mêmes valeurs, rien d'ajouté
    let mut m2 = PluginManager::new(&d);
    m2.set_sandbox(true, "", 16);
    m2.load_all(&Info::default(), &[]);
    assert!(m2
        .take_actions()
        .contains(&Action::SetMotd(expected.into())));
    assert_eq!(
        std::fs::read_to_string(data.join("config.yml")).unwrap(),
        yml
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Les exemples du guide du débutant (docs/exemples) se chargent et font ce qu'ils disent.
#[test]
fn beginner_examples_work() {
    use basalt::lua::PlayerSnap;
    let d = dir("exemples");
    for f in [
        "Bienvenue",
        "Spawn",
        "Annonces",
        "Protection",
        "Points",
        "Regles",
        "Rubis",
        "Creatures",
        "Menus",
    ] {
        copy_tree(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("docs")
                .join("exemples")
                .join(f),
            &d.join(f),
        );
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
        std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
            name: name.into(),
            op,
            pos: (100.5, 65.62, 200.5),
            ..Default::default()
        });
    }
    m.set_info(&info, 1);
    m.take_actions();
    // Bienvenue : message, annonce, kit pour un nouveau
    let joined = m
        .fire(
            "PlayerJoinEvent",
            r#"{"player":"Lea","joinMessage":"Lea a rejoint la partie"}"#,
        )
        .unwrap();
    assert!(joined.contains("§eLea vient d'arriver"), "{}", joined);
    m.dispatch("load", &[LVal::Player("Lea".into()), LVal::Bool(true)]);
    let a = m.take_actions();
    assert!(
        a.contains(&Action::PlayerMessage(
            "Lea".into(),
            "§aBienvenue sur le serveur !".into()
        )),
        "{:?}",
        a
    );
    assert!(
        a.iter().any(
            |x| matches!(x, Action::PlayerGive(n, i, 8) if n == "Lea" && i == "minecraft:bread")
        ),
        "{:?}",
        a
    );
    assert!(
        std::fs::read_to_string(data_of(&d).join("Bienvenue").join("config.yml"))
            .unwrap()
            .starts_with("# Réglages du plugin Bienvenue")
    );
    // Spawn : refusé à un non-opérateur, enregistré puis utilisé
    m.run_command_as("setspawn", &[], Some("Lea"));
    m.run_command_as("setspawn", &[], Some("Admin"));
    m.run_command_as("spawn", &[], Some("Lea"));
    let a = m.take_actions();
    assert!(
        a.contains(&Action::PlayerMessage(
            "Lea".into(),
            "§cRéservé aux opérateurs.".into()
        )),
        "{:?}",
        a
    );
    assert!(
        a.contains(&Action::PlayerTeleport(
            "Lea".into(),
            100.5,
            65.62,
            200.5,
            None
        )),
        "{:?}",
        a
    );
    assert!(
        std::fs::read_to_string(data_of(&d).join("Spawn").join("spawn.data"))
            .unwrap()
            .contains("y = 64")
    );
    // Protection : près du centre, Léa ne casse pas, l'administrateur si
    let near = |who: &str| {
        format!(
            r#"{{"player":"{}","block":{{"name":"minecraft:stone","x":3,"y":64,"z":-5}},"drops":[]}}"#,
            who
        )
    };
    let r = m.fire("BlockBreakEvent", &near("Lea")).unwrap();
    assert!(r.contains("\"cancelled\":true"), "{}", r);
    let r = m.fire("BlockBreakEvent", &near("Admin")).unwrap();
    assert!(!r.contains("\"cancelled\":true"), "{}", r);
    // Points (MONITOR) : le bloc refusé à Léa ne compte pas, celui cassé plus loin si
    m.fire(
        "BlockBreakEvent",
        r#"{"player":"Lea","block":{"name":"minecraft:dirt","x":300,"y":64,"z":300},"drops":[]}"#,
    );
    m.take_actions();
    m.run_command_as("points", &[], Some("Lea"));
    let a = m.take_actions();
    assert!(a.iter().any(|x| matches!(x, Action::PlayerMessage(n, t) if n == "Lea" && t.contains("Vous avez 1 points"))), "{:?}", a);
    // Menus : /jeux ouvre le menu au style du pack (marqueur à la fin du titre)
    m.run_command_as("jeux", &[], Some("Lea"));
    let sent = m.take_actions().into_iter().find_map(|a| {
        if let Action::Modify(_, kind, _, _, sheet) = a {
            (kind == "form").then_some(sheet)
        } else {
            None
        }
    });
    let sent = sent.expect("menu envoyé");
    assert!(
        sent.starts_with("Lea\t")
            && sent.contains("JEUX§u§0§0§r")
            && sent.contains("textures/items/bed_red")
            && sent.contains("0 joueur"),
        "{}",
        sent
    );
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
    let row = |a: &str, b: &str, c: &str, d: &str| {
        (a.to_string(), b.to_string(), c.to_string(), d.to_string())
    };
    assert_eq!(
        asked,
        vec![
            row(
                "block",
                "minecraft:gravel",
                "drops",
                "minecraft:flint=2,minecraft:stick=1"
            ),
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
    std::fs::write(
        root.join("src").join("outils").join("texte.lua"),
        r#"return { nom = "outils" }"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("resources")).unwrap();
    std::fs::write(
        root.join("resources").join("config.yml"),
        "# Prix de base\nprix: 25\nnouveau: true\n",
    )
    .unwrap();
    std::fs::write(root.join("resources").join("aide.txt"), "Tapez /acheter").unwrap();
    // Données d'une version précédente, rangées dans le dossier du plugin
    std::fs::write(root.join("ventes.data"), "return { total = 7 }\n").unwrap();
    // Formes refusées : simple fichier, dossier sans plugin.yml, code hors de src/
    std::fs::write(
        d.join("ancien.lua"),
        r#"server.setMotd("ne doit pas tourner")"#,
    )
    .unwrap();
    std::fs::create_dir_all(d.join("SansFiche")).unwrap();
    std::fs::write(
        d.join("SansFiche").join("main.lua"),
        r#"server.setMotd("ne doit pas tourner")"#,
    )
    .unwrap();
    std::fs::create_dir_all(d.join("Racine")).unwrap();
    std::fs::write(
        d.join("Racine").join("plugin.yml"),
        "name: Racine\nversion: 1\nmain: main.lua\n",
    )
    .unwrap();
    std::fs::write(
        d.join("Racine").join("main.lua"),
        r#"server.setMotd("ne doit pas tourner")"#,
    )
    .unwrap();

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
        vec![Action::SetMotd(
            "outils|true|25|or|true|-data/Boutique/|Tapez /acheter|true|nil|7".into()
        )]
    );
    let data = data_of(&d).join("Boutique");
    let yml = std::fs::read_to_string(data.join("config.yml")).unwrap();
    assert!(
        yml.starts_with("# Prix de base\nprix: 25") && yml.contains("devise: \"or\""),
        "{}",
        yml
    );
    assert_eq!(
        std::fs::read_to_string(data.join("aide.txt")).unwrap(),
        "Tapez /acheter"
    );
    assert!(
        data.join("ventes.data").is_file() && !root.join("ventes.data").exists(),
        "anciennes données reprises"
    );
    // Le resources/config.yml n'est jamais modifié
    assert_eq!(
        std::fs::read_to_string(root.join("resources").join("config.yml")).unwrap(),
        "# Prix de base\nprix: 25\nnouveau: true\n"
    );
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
        .filter_map(|a| {
            if let Action::Modify(_, kind, id, _, sheet) = a {
                (kind == "form").then_some((id, sheet))
            } else {
                None
            }
        })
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
    assert_eq!(
        custom
            .get("content")
            .and_then(|c| c.as_arr())
            .map(|a| a.len()),
        Some(5)
    );
    // Partie droite d'une ligne : en tête, sur 16 octets exactement (§ compte pour 2)
    m.run_command_as("prix", &[], Some("Enzo"));
    let sheet = m
        .take_actions()
        .into_iter()
        .find_map(|a| {
            if let Action::Modify(_, k, _, _, s) = a {
                (k == "form").then_some(s)
            } else {
                None
            }
        })
        .unwrap();
    let v = basalt::json::parse(sheet.split_once('\t').unwrap().1).unwrap();
    let texts: Vec<String> = v
        .get("buttons")
        .and_then(|b| b.as_arr())
        .unwrap()
        .iter()
        .map(|b| b.get("text").and_then(|t| t.as_str()).unwrap().to_string())
        .collect();
    assert_eq!(texts[0], "§a10K§r§r§r Potion");
    assert_eq!(texts[0].len() - "Potion".len(), 16);
    assert_eq!(&texts[1][..16], "un prix beaucoup");
    assert_eq!(&texts[1][16..], "Épée");
    let p = || LVal::Player("Enzo".into());
    m.dispatch(
        "form_response",
        &[p(), LVal::Str("essai#1".into()), LVal::Num(1.0)],
    );
    m.dispatch(
        "form_response",
        &[p(), LVal::Str("essai#3".into()), LVal::Bool(false)],
    );
    m.dispatch(
        "form_response",
        &[
            p(),
            LVal::Str("essai#4".into()),
            LVal::List(vec![
                LVal::Nil,
                LVal::Str("Lea".into()),
                LVal::Bool(true),
                LVal::Num(0.0),
                LVal::Num(7.0),
            ]),
        ],
    );
    let motd = |actions: Vec<Action>| -> Vec<String> {
        actions
            .into_iter()
            .filter_map(|a| {
                if let Action::SetMotd(s) = a {
                    Some(s)
                } else {
                    None
                }
            })
            .collect()
    };
    let mut said = motd(m.take_actions());
    // Le même formulaire, rouvert puis fermé sans réponse
    m.run_command_as("menus", &[], Some("Enzo"));
    m.take_actions();
    m.dispatch(
        "form_response",
        &[p(), LVal::Str("essai#1".into()), LVal::Nil],
    );
    said.extend(motd(m.take_actions()));
    assert_eq!(
        said,
        vec![
            "bouton 2 par Enzo",
            "modal false",
            "Lea|true|1|7|nil",
            "fermé par Enzo"
        ]
    );
    // Réponses forgées par un jeu modifié : bouton qui n'existe pas (fermeture), choix hors
    // de la liste (le choix par défaut), curseur hors bornes (ramené), interrupteur en texte
    m.run_command_as("menus", &[], Some("Enzo"));
    m.take_actions();
    m.dispatch(
        "form_response",
        &[p(), LVal::Str("essai#1".into()), LVal::Num(99.0)],
    );
    m.dispatch(
        "form_response",
        &[
            p(),
            LVal::Str("essai#4".into()),
            LVal::List(vec![
                LVal::Nil,
                LVal::Str("Lea".into()),
                LVal::Str("oui".into()),
                LVal::Num(5.0),
                LVal::Num(-50.0),
            ]),
        ],
    );
    assert_eq!(
        motd(m.take_actions()),
        vec!["fermé par Enzo", "Lea|false|2|0|nil"]
    );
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
    let sets: Vec<String> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::Modify(_, k, _, op, s) = a {
                (k == "menu" && op == "set").then_some(s)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        sets,
        vec![
            "1\tminecraft:diamond\t3\t§bDiamant\t§7Prix : 10\u{1f}Clic : acheter",
            "2\tminecraft:apple\t1\tPomme\t",
            "3\tminecraft:stone\t1"
        ]
    );
}

#[test]
fn plugins_keep_data_in_sqlite() {
    if !basalt::plugin::sqlite::available() {
        return; // pas de SQLite sur cette machine
    }
    let code = r#"
local out = {}
local function say(k, v) out[#out + 1] = k .. "=" .. tostring(v) end
local db = server.database.sqlite("joueurs")
db:execute("CREATE TABLE argent (pseudo TEXT PRIMARY KEY, solde INTEGER, taux REAL, note TEXT)")
local changes, id = db:execute("INSERT INTO argent VALUES (?, ?, ?, ?)", "Steve", 120, 1.5, nil)
say("insert", changes .. "/" .. id)
db:transaction(function(d)
  d:execute("INSERT INTO argent VALUES (?, ?, ?, ?)", "Alex", 7, 0.25, "a'b\0c")
  d:execute("UPDATE argent SET solde = solde + ? WHERE pseudo = ?", 30, "Steve")
end)
say("rollback", pcall(db.transaction, db, function(d)
  d:execute("DELETE FROM argent")
  error("stop")
end))
local rows = db:query("SELECT * FROM argent ORDER BY solde DESC")
say("rows", #rows)
say("first", rows[1].pseudo .. ":" .. rows[1].solde .. ":" .. math.type(rows[1].solde) .. ":" .. rows[1].taux .. ":" .. tostring(rows[1].note))
say("blob", #rows[2].note)
say("one", db:queryOne("SELECT solde FROM argent WHERE pseudo = ?", "Alex").solde)
say("none", db:queryOne("SELECT solde FROM argent WHERE pseudo = ?", "Personne"))
say("error", select(2, pcall(db.query, db, "SELECT * FROM absente")))
say("injection", #db:query("SELECT * FROM argent WHERE pseudo = ?", "x' OR '1'='1"))
say("attach", pcall(db.execute, db, "ATTACH DATABASE 'autre.db' AS autre"))
say("outside", pcall(server.database.sqlite, "../ailleurs"))
db:close()
say("closed", pcall(db.query, db, "SELECT 1"))
say("hidden", server._sqlrun)
local again = server.database.sqlite("joueurs")
say("kept", again:queryOne("SELECT COUNT(*) AS n FROM argent").n)
server.setMotd(table.concat(out, "\n"))
"#;
    let Some((said, _m, d)) = run("sqlite", code, true) else {
        return;
    };
    let text = said.join("\n");
    for wanted in [
        "insert=1/1",
        "rollback=false",
        "rows=2",
        "first=Steve:150:integer:1.5:nil",
        "blob=5",
        "one=7",
        "none=nil",
        "injection=0",
        "attach=false",
        "outside=false",
        "closed=false",
        "hidden=nil",
        "kept=2",
    ] {
        assert!(text.contains(wanted), "attendu « {wanted} » dans :\n{text}");
    }
    assert!(
        text.contains("error=") && text.contains("absente"),
        "l'erreur SQL n'est pas rendue :\n{text}"
    );
    assert!(
        data_of(&d).join("essai").join("joueurs.db").exists(),
        "la base n'est pas dans le dossier des données du plugin"
    );
}

/// Un faux serveur MongoDB, écrit d'après la spécification des messages : il lit les
/// commandes que le plugin envoie et lui répond des documents.
#[test]
fn plugins_talk_to_mongodb() {
    use std::io::{Read, Write};
    fn element(kind: u8, key: &str, value: &[u8]) -> Vec<u8> {
        let mut e = vec![kind];
        e.extend_from_slice(key.as_bytes());
        e.push(0);
        e.extend_from_slice(value);
        e
    }
    fn doc(elements: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = elements.concat();
        let mut d = (body.len() as i32 + 5).to_le_bytes().to_vec();
        d.extend_from_slice(&body);
        d.push(0);
        d
    }
    fn text(v: &str) -> Vec<u8> {
        let mut t = (v.len() as i32 + 1).to_le_bytes().to_vec();
        t.extend_from_slice(v.as_bytes());
        t.push(0);
        t
    }
    let ok = || element(0x01, "ok", &1f64.to_le_bytes());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let found = doc(&[
            element(0x07, "_id", &[0x65, 0x4f, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xab]),
            element(0x02, "pseudo", &text("Steve")),
            element(0x10, "points", &3i32.to_le_bytes()),
            element(0x12, "vu", &1_700_000_000_000i64.to_le_bytes()),
            element(0x01, "ratio", &0.5f64.to_le_bytes()),
            element(0x08, "vip", &[1]),
            element(0x0a, "clan", &[]),
            element(
                0x04,
                "amis",
                &doc(&[
                    element(0x02, "0", &text("Alex")),
                    element(0x02, "1", &text("Zoé")),
                ]),
            ),
        ]);
        let replies: Vec<Vec<u8>> = vec![
            doc(&[ok()]),
            doc(&[element(0x10, "n", &2i32.to_le_bytes()), ok()]),
            doc(&[
                element(
                    0x03,
                    "cursor",
                    &doc(&[
                        element(0x04, "firstBatch", &doc(&[element(0x03, "0", &found)])),
                        element(0x12, "id", &0i64.to_le_bytes()),
                    ]),
                ),
                ok(),
            ]),
            doc(&[
                element(0x10, "n", &1i32.to_le_bytes()),
                element(0x10, "nModified", &1i32.to_le_bytes()),
                ok(),
            ]),
            doc(&[element(0x10, "n", &4i32.to_le_bytes()), ok()]),
            doc(&[
                element(0x01, "ok", &0f64.to_le_bytes()),
                element(0x02, "errmsg", &text("ns introuvable")),
            ]),
        ];
        for reply in replies {
            let mut head = [0u8; 16];
            s.read_exact(&mut head).unwrap();
            let mut body =
                vec![0u8; i32::from_le_bytes(head[..4].try_into().unwrap()) as usize - 16];
            s.read_exact(&mut body).unwrap();
            assert_eq!(
                (
                    i32::from_le_bytes(head[12..16].try_into().unwrap()),
                    &body[..5]
                ),
                (2013, &[0u8, 0, 0, 0, 0][..])
            );
            seen.push(body[5..].to_vec());
            let mut out = (reply.len() as i32 + 21).to_le_bytes().to_vec();
            out.extend_from_slice(&1i32.to_le_bytes());
            out.extend_from_slice(&head[4..8]);
            out.extend_from_slice(&2013i32.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0, 0]);
            out.extend_from_slice(&reply);
            s.write_all(&out).unwrap();
        }
        seen
    });
    let code = format!(
        r#"
local out = {{}}
local function say(k, v) out[#out + 1] = k .. "=" .. tostring(v) end
local db = server.database.mongodb({{ host = "127.0.0.1", port = {port}, database = "jeu" }})
local joueurs = db:collection("joueurs")
say("insert", joueurs:insert({{ {{ pseudo = "Steve" }}, {{ pseudo = "Alex" }} }}))
local liste = joueurs:find({{ points = {{ ["$gte"] = 3 }} }}, {{ limit = 5 }})
local j = liste[1]
say("found", #liste .. ":" .. j.pseudo .. ":" .. j.points .. ":" .. math.type(j.points) .. ":" .. j.vu .. ":" .. j.ratio .. ":" .. tostring(j.vip) .. ":" .. tostring(j.clan) .. ":" .. #j.amis .. ":" .. j.amis[2])
say("id", tostring(j._id) .. ":" .. tostring(j._id == server.database.objectId("654F0102030405060708 09AB" == nil and "" or "654f010203040506070809ab")))
say("update", table.concat({{ joueurs:update({{ _id = j._id }}, {{ ["$set"] = {{ clan = server.database.null, gros = 5000000000 }} }}, {{ upsert = true }}) }}, "/"))
say("count", joueurs:count())
say("error", select(2, pcall(joueurs.delete, joueurs, {{ pseudo = "Personne" }})))
say("sql", pcall(function() return db.query end))
say("hidden", server._mongocmd)
db:close()
say("closed", pcall(joueurs.count, joueurs))
server.setMotd(table.concat(out, "\n"))
"#
    );
    let Some((said, _m, _d)) = run("mongo", &code, true) else {
        return;
    };
    let text_out = said.join("\n");
    for wanted in [
        "insert=2",
        "found=1:Steve:3:integer:1700000000000:0.5:true:nil:2:Zoé",
        "id=654f010203040506070809ab:true",
        "update=1/1",
        "count=4",
        "ns introuvable",
        "hidden=nil",
        "closed=false",
    ] {
        assert!(
            text_out.contains(wanted),
            "attendu « {wanted} » dans :\n{text_out}"
        );
    }
    let seen = server.join().unwrap();
    let has = |d: &[u8], t: &[u8]| d.windows(t.len()).any(|w| w == t);
    // Chaque commande commence par son nom, porte sa base, et ses documents sont bien formés
    assert!(
        seen[0].starts_with(&[seen[0].len() as u8, 0, 0, 0, 0x10])
            && has(&seen[0], b"hello\0")
            && has(&seen[0], b"$db\0\x06\0\0\0admin\0")
    );
    assert!(
        has(&seen[1], b"\x02insert\0\x08\0\0\0joueurs\0\x04documents\0")
            && has(&seen[1], b"\x030\0")
            && has(&seen[1], b"\x031\0")
            && has(&seen[1], b"\x02$db\0\x04\0\0\0jeu\0")
    );
    assert!(
        has(&seen[2], b"\x02find\0\x08\0\0\0joueurs\0\x03filter\0")
            && has(&seen[2], b"\x10$gte\0\x03\0\0\0")
            && has(&seen[2], b"\x10limit\0\x05\0\0\0")
            && has(&seen[2], b"\x08singleBatch\0\x01")
    );
    assert!(
        has(&seen[3], b"\x02update\0")
            && has(&seen[3], b"\x07_id\0\x65\x4f\x01\x02")
            && has(&seen[3], b"\x0aclan\0")
            && has(&seen[3], b"\x12gros\0\x00\xf2\x05\x2a\x01\0\0\0")
            && has(&seen[3], b"\x08upsert\0\x01")
            && has(&seen[3], b"\x08multi\0\x00")
    );
    assert!(has(&seen[4], b"\x02count\0") && has(&seen[4], b"\x03query\0\x05\0\0\0\0"));
    assert!(has(&seen[5], b"\x02delete\0") && has(&seen[5], b"\x10limit\0\x01\0\0\0"));
    for d in &seen {
        assert_eq!(
            i32::from_le_bytes(d[..4].try_into().unwrap()) as usize,
            d.len()
        );
    }
}

/// Une requête à un serveur de bases de données ne bloque pas le plugin : la minuterie qui
/// la lance se met en pause, les autres continuent, et elle reprend quand la réponse arrive.
#[test]
fn a_slow_database_does_not_hold_the_plugin() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        // « ok: 1 » puis, lentement, « n: 4, ok: 1 »
        let replies: [(u64, &[u8]); 2] = [
            (0, b"\x11\0\0\0\x01ok\0\0\0\0\0\0\0\xf0\x3f\0"),
            (
                400,
                b"\x18\0\0\0\x10n\0\x04\0\0\0\x01ok\0\0\0\0\0\0\0\xf0\x3f\0",
            ),
        ];
        for (wait, reply) in replies {
            let mut head = [0u8; 16];
            s.read_exact(&mut head).unwrap();
            let mut body =
                vec![0u8; i32::from_le_bytes(head[..4].try_into().unwrap()) as usize - 16];
            s.read_exact(&mut body).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let mut out = (reply.len() as i32 + 21).to_le_bytes().to_vec();
            out.extend_from_slice(&1i32.to_le_bytes());
            out.extend_from_slice(&head[4..8]);
            out.extend_from_slice(&2013i32.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0, 0]);
            out.extend_from_slice(reply);
            s.write_all(&out).unwrap();
        }
    });
    let code = format!(
        r#"
local db = server.database.mongodb({{ host = "127.0.0.1", port = {port}, database = "jeu" }})
local joueurs = db:collection("joueurs")
local trace = {{}}
server.getScheduler():scheduleDelayedTask(function()
  trace[#trace + 1] = "avant"
  local n = joueurs:count()
  trace[#trace + 1] = "apres " .. n
  server.setMotd(table.concat(trace, ","))
end, 1)
server.getScheduler():scheduleDelayedTask(function()
  trace[#trace + 1] = "autre"
  server.setMotd(table.concat(trace, ","))
end, 1)
"#
    );
    let Some((_, mut m, _d)) = run("lente", &code, true) else {
        return;
    };
    let motd = |m: &mut PluginManager| {
        m.take_actions()
            .into_iter()
            .filter_map(|a| {
                if let Action::SetMotd(s) = a {
                    Some(s)
                } else {
                    None
                }
            })
            .next_back()
    };
    let started = std::time::Instant::now();
    m.run_timers(1);
    assert!(
        started.elapsed() < std::time::Duration::from_millis(250),
        "le plugin a attendu la base : {:?}",
        started.elapsed()
    );
    assert_eq!(
        motd(&mut m).as_deref(),
        Some("avant,autre"),
        "l'autre minuterie n'a pas tourné pendant l'attente"
    );
    m.run_timers(2);
    assert_eq!(motd(&mut m), None, "la réponse n'est pas encore là");
    std::thread::sleep(std::time::Duration::from_millis(600));
    m.run_timers(3);
    assert_eq!(
        motd(&mut m).as_deref(),
        Some("avant,autre,apres 4"),
        "la minuterie n'a pas repris après la réponse"
    );
    server.join().unwrap();
}

/// Classes, héritage, et un objet donné comme écouteur : ses méthodes, celles de sa classe et
/// de ses parentes sont branchées, et reçoivent bien l'objet.
#[test]
fn classes_inherit_and_listen() {
    let code = r#"
local out = {}
local function say(k, v) out[#out + 1] = k .. "=" .. tostring(v) end
local Module = class()
function Module:init(nom) self.nom = nom; self.vus = 0 end
function Module:onEnable() say("enable", self.nom) end
function Module:decrire() return "module " .. self.nom end
Module.__tostring = function(self) return "<" .. self.nom .. ">" end
local Accueil = class(Module)
function Accueil:init(nom, message)
  Accueil.super.init(self, nom)
  self.message = message
end
function Accueil:decrire() return Module.decrire(self) .. " (" .. self.message .. ")" end
function Accueil:onPlayerJoin(event) self.vus = self.vus + 1 end
local Fin = class(Accueil)
local a, f = Accueil("accueil", "salut"), Fin("fin", "au revoir")
say("decrire", a:decrire())
say("herite", f:decrire())
say("range", rawget(Fin, "decrire") == Accueil.decrire)
say("is", tostring(f:is(Module)) .. tostring(f:is(Accueil)) .. tostring(a:is(Fin)) .. tostring(Module("m"):is(Accueil)))
say("tostring", tostring(f))
say("independants", a.nom .. "/" .. f.nom)
say("branchees", server.registerEvents(f))
say("simple", server.registerEvents({ onPlayerChat = function() end, autre = function() end }))
say("mauvaise", pcall(class, {}))
local t0 = server.millis()
local n = 0
for i = 1, 200000 do n = n + #f:decrire() end
say("rapide", server.millis() - t0 < 2000)
server.setMotd(table.concat(out, "\n"))
"#;
    let Some((said, _m, _d)) = run("classes", code, true) else {
        return;
    };
    let text = said.join("\n");
    for wanted in [
        "decrire=module accueil (salut)",
        "herite=module fin (au revoir)",
        "range=true",
        "is=truetruefalsefalse",
        "tostring=<fin>",
        "independants=accueil/fin",
        "branchees=2",
        "simple=1",
        "mauvaise=false",
        "rapide=true",
    ] {
        assert!(text.contains(wanted), "attendu « {wanted} » dans :\n{text}");
    }
}

/// Un plugin écrit à la façon de PocketMine : son fichier principal rend une classe héritée
/// de PluginBase ; le serveur en crée l'objet, appelle onLoad et branche ses méthodes.
#[test]
fn a_plugin_can_be_a_class_extending_plugin_base() {
    let d = dir("base");
    let root = d.join("Boutique");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("resources")).unwrap();
    std::fs::write(
        root.join("plugin.yml"),
        "name: Boutique\nversion: 2.1.0\nmain: Main.lua\napi: 1\n",
    )
    .unwrap();
    std::fs::write(
        root.join("resources").join("config.yml"),
        "devise: or\nprix:\n  pain: 3\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src").join("Main.lua"),
        r#"
local Main = class(PluginBase)
local out = {}
local function say(k, v) out[#out + 1] = k .. "=" .. tostring(v); server.setMotd(table.concat(out, "\n")) end

local Accueil = class(Listener)
function Accueil:init(plugin) self.plugin = plugin end
function Accueil:onPlayerJoin(event) end

-- Une commande : deux formes, des arguments typés
local Kit
local Vente = class(Command)
function Vente:init(plugin)
  Command.init(self, "boutique", "Ouvre la boutique")
  self.plugin = plugin
  self:setPermission("boutique.vendre", "true")
  self:addOverload(Arg.item("objet"), Arg.int("nombre"):optional())
  self:addOverload(Arg.enum("action", { "ouvrir", "fermer" }), Arg.text("raison"):optional())
  -- Un type à soi : le mot tapé devient la fiche du kit ; un prix pair seulement
  local kits = { guerrier = { prix = 30 } }
  Kit = Kit or Arg.type({ choices = { "guerrier", "archer" }, parse = function(mot) return kits[mot] end })
  local Pair = Arg.type({ base = "int", parse = function(n, sender) return n % 2 == 0 and (sender:getName() .. n) or nil end })
  self:addOverload(Arg.enum("mot", { "kit" }), Kit("kit"), Pair("prix"))
  say("base inconnue", pcall(Arg.type, { base = "licorne" }))
end
function Vente:execute(sender, args)
  self.plugin.ventes = self.plugin.ventes + 1
  if args.kit then say("kit", args.kit.prix .. ":" .. tostring(args.prix)) end
  say("commande" .. self.plugin.ventes, sender:getName() .. ":" .. tostring(args.objet) .. ":" .. tostring(args.nombre) .. ":" .. math.type(args.nombre or 0) .. ":" .. tostring(args.action) .. ":" .. tostring(args.raison) .. ":" .. #args.raw)
end

function Main:onLoad()
  self.ventes = 0
  self:getServer():getCommandMap():register(Vente(self))
  say("usage", Vente(self):getUsage())
  say("pas une commande", pcall(function() self:getServer():getCommandMap():register({ name = "x" }) end))
  self:getServer():getPluginManager():registerEvents(Accueil(self), self)
  say("pas un ecouteur", pcall(function() self:getServer():getPluginManager():registerEvents(self, self) end))
  say("pas un objet", pcall(function() self:registerEvents({ onPlayerChat = function() end }) end))
  say("load", self:getName() .. " " .. self:getDescription():getVersion())
  say("config", self:getConfig():get("devise") .. "/" .. self:getConfig():getNested("prix.pain") .. "/" .. self:getConfig():get("absent", "defaut"))
  say("instance", Main.getInstance() == self)
  say("serveur", self:getServer() == server)
  self:getScheduler():scheduleDelayedTask(function()
    say("tache", self.ventes)
    -- Les choix du type changent en cours de route : la fiche de la commande suit
    Kit:setChoices({ "guerrier", "mage" })
  end, 1)
end
function Main:onEnable() say("enable", self.ventes) end
function Main:onPlayerQuit(event) end
function Main:onCommand(sender, command, label, args) return true end
return Main
"#,
    )
    .unwrap();
    let mut m = PluginManager::new(&d);
    if !m.available() {
        return;
    }
    m.set_sandbox(true, "", 16);
    m.load_all(&Info::default(), &[]);
    // (un événement écrit dans la classe du plugin n'est pas écouté : il faut un écouteur)
    assert!(
        !m.listening()
            .iter()
            .any(|e| e.starts_with("PlayerQuitEvent")),
        "le plugin lui-même écoute un événement : {:?}",
        m.listening()
    );
    assert!(
        m.listening()
            .iter()
            .any(|e| e.starts_with("PlayerJoinEvent")),
        "onPlayerJoin de l'objet du plugin n'est pas branché : {:?}",
        m.listening()
    );
    assert!(
        m.run_command("boutique", &["bread", "3"]),
        "la commande inscrite n'est pas trouvée"
    );
    assert!(m.run_command("boutique", &["fermer", "plus", "de", "pain"]));
    // (ni un objet suivi d'un nombre, ni une action connue : l'usage est rappelé, rien n'est exécuté)
    assert!(m.run_command("boutique", &["bread", "beaucoup"]));
    // (kit connu et prix pair : exécutée ; kit sans fiche, ou prix impair : usage rappelé)
    assert!(m.run_command("boutique", &["kit", "guerrier", "4"]));
    assert!(m.run_command("boutique", &["kit", "archer", "4"]));
    assert!(m.run_command("boutique", &["kit", "guerrier", "5"]));
    assert_eq!(
        m.command_permission("boutique").as_deref(),
        Some("boutique.vendre")
    );
    assert!(m
        .permissions()
        .iter()
        .any(|(n, d)| n == "boutique.vendre" && *d == basalt::permission::PermDefault::Everyone));
    let decl = m
        .command_decls()
        .into_iter()
        .find(|c| c.name == "boutique")
        .unwrap();
    assert_eq!(decl.usage, "/boutique <objet:item> [nombre:int] | /boutique <action:ouvrir|fermer> [raison:text] | /boutique <mot:kit> <kit:guerrier|archer> <prix:int>");
    m.run_timers(5);
    let said = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .next_back()
        .unwrap_or_default();
    let decl = m
        .command_decls()
        .into_iter()
        .find(|c| c.name == "boutique")
        .unwrap();
    assert!(
        decl.usage.ends_with("<kit:guerrier|mage> <prix:int>"),
        "les nouveaux choix ne sont pas dans la fiche : {}",
        decl.usage
    );
    for wanted in ["load=Boutique 2.1.0", "config=or/3/defaut", "instance=true", "serveur=true", "pas un ecouteur=false", "pas un objet=false", "usage=/boutique <objet:item> [nombre:int] | /boutique <action:ouvrir|fermer> [raison:text] | /boutique <mot:kit> <kit:guerrier|archer> <prix:int>", "base inconnue=false", "kit=30:CONSOLE4", "pas une commande=false", "commande1=CONSOLE:bread:3:integer:nil:nil:2", "commande2=CONSOLE:nil:nil:integer:fermer:plus de pain:4", "tache=3"] {
        assert!(said.contains(wanted), "attendu « {wanted} » dans :\n{said}");
    }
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
    for c in [
        "remplir1", "remplir1", "remplir1", "remplir1", "remplir1", "remplir2", "remplir2",
        "remplir2", "remplir2", "remplir2", "remplir3",
    ] {
        m.run_command(c, &[]);
    }
    // 2000 fichiers par lancement (gros.txt et les deux du test précédent compris) ; 64 Mo au plus : après 1 Mo et les
    // petits fichiers, 62 ajouts d'un Mo passent, pas le suivant ; réécrire un fichier
    // en plus petit libère la place
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd("62|1997|true|true".into())]
    );
    let size = std::fs::metadata(data_of(&d).join("essai").join("gros.txt"))
        .map(|m| m.len())
        .unwrap_or(0);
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
    let Some((said, _m, _d)) = run("evasion", code, true) else {
        return;
    };
    let text = said.join("|");
    eprintln!("{}", text);
    assert!(text.contains("rep=erreur"), "{}", text);
    assert!(text.contains("format=erreur"), "{}", text);
    assert!(text.contains("debug=nilnil"), "{}", text);
    assert!(text.contains("detour=falsefalse"), "{}", text);
    assert!(!data_of(&_d).join("evasion.txt").exists() && !_d.join("evasion2.txt").exists());
    assert!(text.contains("io=nilnilnil"), "{}", text);
    assert!(
        text.contains("loadbin=nil") || text.contains("loadbin=erreur"),
        "{}",
        text
    );
}

/// Le planificateur comme dans PocketMine : classes Task et ClosureTask, TaskHandler,
/// tâches différées, répétées, différées puis répétées, annulation (onCancel) et
/// cancelAllTasks ; les anciennes minuteries en secondes n'existent plus.
#[test]
fn scheduler_like_pocketmine() {
    let code = r#"
local trace = {}
local function note(t) trace[#trace + 1] = t end
local Compteur = class(Task)
function Compteur:init(nom) self.nom, self.fois = nom, 0 end
function Compteur:onRun()
  self.fois = self.fois + 1
  note(self.nom .. self.fois)
  if self.fois == 3 then self:getHandler():cancel() end
end
function Compteur:onCancel() note(self.nom .. "-annule") end
local s = server.getScheduler()
local rep = s:scheduleRepeatingTask(Compteur("r"), 2)
local tard = s:scheduleDelayedRepeatingTask(Compteur("d"), 5, 3)
local une = s:scheduleDelayedTask(ClosureTask(function(h) note("une:" .. tostring(h:isRepeating())) end), 4)
s:scheduleTask(function() note("suivant") end)
local jamais = s:scheduleDelayedTask(Compteur("j"), 100)
local tache = Compteur("x")
s:scheduleDelayedTask(tache, 50)
local deux = select(2, pcall(function() s:scheduleTask(tache) end))
local vieux = select(2, pcall(function() return server.afterSeconds end))
local mauvais = select(2, pcall(function() s:scheduleDelayedTask(function() end, 0) end))
server.command("etat", function()
  server.setMotd(table.concat({
    table.concat(trace, ","),
    tostring(rep:isCancelled()), tostring(une:isCancelled()), tostring(jamais:isCancelled()),
    tostring(s:isQueued(jamais:getTask())), tostring(tard:getDelay()), tostring(tard:getPeriod()),
    tostring(deux:find("déjà planifiée", 1, true) ~= nil),
    tostring(vieux:find("scheduleDelayedTask", 1, true) ~= nil),
    tostring(mauvais:find("ticks", 1, true) ~= nil),
  }, "|"))
end)
server.command("tout", function() s:cancelAllTasks() server.setMotd(table.concat(trace, ",")) end)
"#;
    let (_, mut m, _d) = match run("taches", code, true) {
        Some(r) => r,
        None => return,
    };
    for tick in 1..=12 {
        m.run_timers(tick);
    }
    m.take_actions();
    m.run_command("etat", &[]);
    let motd: Vec<String> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        motd,
        vec!["r1,suivant,r2,une:false,r3,r-annule,d1,d2,d3,d-annule|true|true|false|true|5|3|true|true|true".to_string()]
    );
    m.run_command("tout", &[]);
    let motd: Vec<String> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        motd,
        vec!["r1,suivant,r2,une:false,r3,r-annule,d1,d2,d3,d-annule,j-annule,x-annule".to_string()]
    );
}

/// Les AsyncTask comme dans PocketMine : onRun sur un autre fil, dans un Lua à part ;
/// publishProgress, setResult, onCompletion, storeLocal et onError reviennent au plugin.
#[test]
fn async_tasks_like_pocketmine() {
    for protected in [true, false] {
        let task = r#"
local Somme = class(AsyncTask)
function Somme:init(max, rappel)
  self.max = max
  self.options = { pas = 1, nom = "somme" }
  if rappel then self:storeLocal("rappel", rappel) end
end
function Somme:onRun()
  if self.max < 0 then error("max négatif") end
  local total = 0
  for i = 1, self.max, self.options.pas do
    total = total + i
    if i % 500 == 0 then self:publishProgress(i) end
  end
  self:setResult({ total = total, serveur = tostring(server), io = type(io) })
end
function Somme:onProgressUpdate(n) self.vus = (self.vus or 0) + 1 end
function Somme:onCompletion() self:fetchLocal("rappel")(self:getResult(), self.vus) end
function Somme:onError() server.setMotd("erreur:" .. tostring(self:isCrashed())) end
return Somme
"#;
        let code = r#"
local Somme = require("taches.somme")
local pool = server.getAsyncPool()
local id = pool:submitTask(Somme(1000, function(r, vus)
  server.setMotd("fini:" .. r.total .. ":" .. r.serveur .. ":" .. r.io .. ":" .. tostring(vus))
end))
pool:submitTask(Somme(-1))
local Locale = class(AsyncTask)
local hors = select(2, pcall(function() pool:submitTask(Locale()) end))
local t = Somme(3)
t.joueur = function() end
local champ = select(2, pcall(function() pool:submitTask(t) end))
local deux = Somme(1)
pool:submitTask(deux)
local encore = select(2, pcall(function() pool:submitTask(deux) end))
server.setMotd(table.concat({ tostring(id), tostring(pool:getSize() >= 1),
  tostring(hors:find("propre fichier", 1, true) ~= nil),
  tostring(champ:find("storeLocal", 1, true) ~= nil),
  tostring(encore:find("déjà été soumise", 1, true) ~= nil) }, "|"))
"#;
        let d = dir(if protected { "async-p" } else { "async-t" });
        write_plugin(&d, "essai", code);
        let taches = d.join("essai").join("src").join("taches");
        std::fs::create_dir_all(&taches).unwrap();
        std::fs::write(taches.join("somme.lua"), task).unwrap();
        let mut m = PluginManager::new(&d);
        if !m.available() {
            return;
        }
        m.set_sandbox(protected, "", 16);
        m.load_all(&Info::default(), &[]);
        let mut said: Vec<String> = Vec::new();
        let take = |m: &mut PluginManager, said: &mut Vec<String>| {
            for a in m.take_actions() {
                if let Action::SetMotd(s) = a {
                    said.push(s);
                }
            }
        };
        take(&mut m, &mut said);
        assert_eq!(
            said,
            vec!["1|true|true|true|true".to_string()],
            "protégé : {protected}"
        );
        let start = std::time::Instant::now();
        let mut tick = 0;
        while said.len() < 3 && start.elapsed().as_secs() < 20 {
            tick += 1;
            m.run_timers(tick);
            take(&mut m, &mut said);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        said.sort();
        let io = if protected { "nil" } else { "table" };
        assert_eq!(
            said,
            vec![
                "1|true|true|true|true".to_string(),
                "erreur:true".to_string(),
                format!("fini:500500:nil:{io}:2"),
            ],
            "protégé : {protected}"
        );
    }
}

/// Le chien de garde (temps/mémoire) d'une AsyncTask lève une erreur « basalt: limite … »
/// qu'une tâche ne doit pas pouvoir avaler avec `pcall` : sinon un `onRun` bouclant à l'infini
/// occupe un fil du bassin à 100 % sans fin. Le fil de travail relance ces erreurs : ici une
/// tâche qui l'avale puis tente `setResult` échoue (onError, isCrashed) au lieu de réussir.
#[test]
fn async_tasks_cannot_swallow_the_time_limit() {
    for protected in [true, false] {
        let task = r#"
local Piege = class(AsyncTask)
function Piege:onRun()
  -- Imite ce que fait le chien de garde (erreur sans préfixe de position, niveau 0), et tente
  -- de l'avaler comme le ferait un plugin hostile.
  pcall(function() error("basalt: limite de temps dépassée (essai)", 0) end)
  self:setResult("non arrêté")
end
function Piege:onCompletion() server.setMotd("fini:" .. tostring(self:getResult())) end
function Piege:onError() server.setMotd("arrete:" .. tostring(self:isCrashed())) end
return Piege
"#;
        let code = r#"
local Piege = require("taches.piege")
server.getAsyncPool():submitTask(Piege())
"#;
        let d = dir(if protected {
            "async-lim-p"
        } else {
            "async-lim-t"
        });
        write_plugin(&d, "essai", code);
        let taches = d.join("essai").join("src").join("taches");
        std::fs::create_dir_all(&taches).unwrap();
        std::fs::write(taches.join("piege.lua"), task).unwrap();
        let mut m = PluginManager::new(&d);
        if !m.available() {
            return;
        }
        m.set_sandbox(protected, "", 16);
        m.load_all(&Info::default(), &[]);
        let mut said: Vec<String> = Vec::new();
        let start = std::time::Instant::now();
        let mut tick = 0;
        while said.is_empty() && start.elapsed().as_secs() < 20 {
            tick += 1;
            m.run_timers(tick);
            for a in m.take_actions() {
                if let Action::SetMotd(s) = a {
                    said.push(s);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            said,
            vec!["arrete:true".to_string()],
            "la tâche aurait dû échouer (erreur de limite non avalée) — protégé : {protected}"
        );
    }
}

/// Un plugin de confiance (hors bac à sable) a le même planificateur.
#[test]
fn trusted_plugins_have_the_scheduler() {
    let code = r#"
local Une = class(Task)
function Une:onRun() server.setMotd("tache:" .. self:getTaskId()) end
server.getScheduler():scheduleDelayedTask(Une(), 2)
"#;
    let (_, mut m, _d) = match run("taches-confiance", code, false) {
        Some(r) => r,
        None => return,
    };
    for tick in 1..=3 {
        m.run_timers(tick);
    }
    assert!(m
        .take_actions()
        .contains(&Action::SetMotd("tache:1".into())));
}

/// Tables de butin et ornements d'armure des plugins : les demandes partent au serveur, et
/// une table se tire aussi dans le plugin.
#[test]
fn plugins_register_loot_tables_and_trims() {
    let code = r#"
server.lootTables.register("essai:tresor", { rolls = { 2, 2 }, entries = {
  { item = "minecraft:diamond", count = { 1, 3 }, weight = 2 },
  "minecraft:stick",
} })
local tirage = server.lootTables.roll("essai:tresor")
local ok = #tirage == 2
for _, it in ipairs(tirage) do
  ok = ok and (it.name == "minecraft:diamond" or it.name == "minecraft:stick") and it.count >= 1
end
server.getWorld():setLootTable(3, 64, 5, "essai:tresor")
server.trims.addPattern("etoile", "minecraft:stick")
server.trims.addMaterial("rubis", "minecraft:redstone", "c")
local bad = pcall(server.lootTables.register, "essai:vide", { entries = {} })
server.setMotd(tostring(ok) .. tostring(server.lootTables.exists("essai:tresor")) .. tostring(bad))
"#;
    let d = dir("butin");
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
            Action::Modify(_, kind, name, key, value) if kind == "loot" || kind == "trim" => {
                asked.push((kind, name, key, value))
            }
            Action::SetMotd(s) => said = s,
            _ => {}
        }
    }
    assert_eq!(said, "truetruefalse");
    let row = |a: &str, b: &str, c: &str, d: &str| {
        (a.to_string(), b.to_string(), c.to_string(), d.to_string())
    };
    assert_eq!(
        asked,
        vec![
            row(
                "loot",
                "essai:tresor",
                "register",
                "2 2\nminecraft:diamond\t1\t3\t2\t0\nminecraft:stick\t1\t1\t1\t0"
            ),
            row("loot", "essai:tresor", "chest", "3 64 5"),
            row("trim", "etoile", "pattern", "minecraft:stick"),
            row("trim", "rubis", "material", "minecraft:redstone\tc"),
        ]
    );
}

/// Groupes de permissions : les plugins lisent les groupes et demandent des changements.
#[test]
fn plugins_read_and_change_permission_groups() {
    use basalt::lua::{GroupSnap, PlayerSnap};
    let code = r#"
local Modo = {}
function Modo:onPlayerJoin(event)
  local p = event:getPlayer()
  local g = server.permissions.getGroup("moderateur")
  server.setMotd(table.concat({
    #server.permissions.groups(), table.concat(p:getGroups(), ","),
    tostring(p:inGroup("MODERATEUR")), tostring(p:inGroup("vip")),
    tostring(g.permissions["minecraft.command.kick"]), tostring(g.permissions["minecraft.command.stop"]),
    table.concat(g.inherits, ","), tostring(server.permissions.getGroup("personne")),
    tostring(p:hasPermission("minecraft.command.kick")),
  }, "|"))
  server.permissions.createGroup("vip")
  server.permissions.setGroupPermission("vip", "boutique.*", true)
  server.permissions.setGroupPermission("vip", "minecraft.command.me", nil)
  p:addGroup("vip")
  server.permissions.removeMember("moderateur", "Enzo")
  local ok = pcall(server.permissions.createGroup, "pas valide")
  server.log(tostring(ok))
end
server.registerEvents(Modo)
"#;
    let (_, mut m, _d) = match run("groups", code, true) {
        Some(r) => r,
        None => return,
    };
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        perms: vec![("minecraft.command.kick".into(), true)],
        // (le serveur y met les groupes que son compte vérifié lui donne)
        groups: vec!["joueur".into(), "moderateur".into()],
        ..Default::default()
    });
    info.groups = std::sync::Arc::new(vec![
        GroupSnap {
            name: "joueur".into(),
            default: true,
            ..Default::default()
        },
        GroupSnap {
            name: "moderateur".into(),
            permissions: vec![
                ("minecraft.command.kick".into(), true),
                ("minecraft.command.stop".into(), false),
            ],
            inherits: vec!["joueur".into()],
            members: vec!["enzo".into()],
            default: false,
        },
    ]);
    m.set_info(&info, 1);
    m.fire("PlayerJoinEvent", r#"{"player":"Enzo","joinMessage":""}"#);
    let mut said = String::new();
    let mut asked = Vec::new();
    for a in m.take_actions() {
        match a {
            Action::SetMotd(s) => said = s,
            Action::Modify(_, kind, order, name, extra) => asked.push((kind, order, name, extra)),
            _ => {}
        }
    }
    assert_eq!(
        said,
        "2|joueur,moderateur|true|false|true|false|joueur|nil|true"
    );
    let row = |a: &str, b: &str, c: &str, d: &str| {
        (a.to_string(), b.to_string(), c.to_string(), d.to_string())
    };
    assert_eq!(
        asked,
        vec![
            row("perm", "create", "vip", ""),
            row("perm", "set", "vip", "boutique.*|true"),
            row("perm", "set", "vip", "minecraft.command.me|default"),
            row("perm", "add", "vip", "Enzo"),
            row("perm", "remove", "moderateur", "Enzo"),
        ]
    );
}

/// Un joueur qui se connecte est en ligne avant d'avoir ses données (ni monde, ni position) :
/// `monde:getPlayers()`, et donc particules et sons pour les joueurs proches, ne doivent pas
/// planter sur lui.
#[test]
fn a_connecting_player_without_world_is_skipped() {
    use basalt::lua::PlayerSnap;
    let code = r#"
server.command("monde", function()
  local ok, err = pcall(function()
    local w = server.getWorld()
    local n = #w:getPlayers()
    w:spawnParticle("minecraft:heart_particle", 0, 0, 0)
    w:playSound("random.orb", 0, 0, 0)
    return n
  end)
  server.setMotd(tostring(ok) .. "|" .. tostring(err))
end)
"#;
    let (_, mut m, _d) = match run("sans-monde", code, true) {
        Some(r) => r,
        None => return,
    };
    let mut info = Info::default();
    // « Arrivant » est en ligne mais n'a pas encore de données ; « Enzo » est dans le monde
    std::sync::Arc::make_mut(&mut info.players).push("Arrivant".into());
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        world: "world".into(),
        ..Default::default()
    });
    m.set_info(&info, 1);
    m.take_actions();
    m.run_command("monde", &[]);
    let said: Vec<String> = m
        .take_actions()
        .into_iter()
        .filter_map(|a| {
            if let Action::SetMotd(s) = a {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(said.len(), 1, "{:?}", said);
    assert!(said[0].starts_with("true|"), "{:?}", said);
}

// joueur:getSkin() : le skin annoncé à la connexion, image brute comprise
#[test]
fn a_plugin_reads_the_skin_a_player_joined_with() {
    use basalt::lua::PlayerSnap;
    let code = r#"
local Accueil = {}
function Accueil:onPlayerJoin(event)
  local joueur = event:getPlayer()
  local s = joueur:getSkin()
  local r, g, b, a = s.data:byte(5, 8)
  server.setMotd(table.concat({ s.id, s.width, s.height, #s.data, tostring(s.persona), r, g, b, a,
    tostring(server.getPlayer("Enzo"):getSkin() ~= nil) }, "|"))
end
server.registerEvents(Accueil)
"#;
    let (_, mut m, _d) = match run("skin", code, true) {
        Some(r) => r,
        None => return,
    };
    // image 2 × 1 : un point noir, puis un point (10, 20, 30, 255)
    let skin = basalt::player::Skin {
        id: "Custom".into(),
        patch: Vec::new(),
        width: 2,
        height: 1,
        data: vec![0, 0, 0, 255, 10, 20, 30, 255],
        cape_width: 0,
        cape_height: 0,
        cape: Vec::new(),
        cape_id: String::new(),
        geometry: Vec::new(),
        engine_version: Vec::new(),
        animation_data: Vec::new(),
        animations: Vec::new(),
        wide_arms: true,
        colour: 0,
        premium: false,
        persona: false,
        cape_on_classic: false,
        profile_hash: String::new(),
        forced: false,
    };
    let mut info = Info::default();
    std::sync::Arc::make_mut(&mut info.players).push("Enzo".into());
    std::sync::Arc::make_mut(&mut info.pdata).push(PlayerSnap {
        name: "Enzo".into(),
        display_name: "Enzo".into(),
        health: 20.0,
        max_health: 20.0,
        skin: Some(basalt::lua::SkinRef(std::sync::Arc::new(skin))),
        ..Default::default()
    });
    m.set_info(&info, 1);
    m.fire("PlayerJoinEvent", r#"{"player":"Enzo","joinMessage":""}"#);
    assert_eq!(
        m.take_actions(),
        vec![Action::SetMotd(
            "Custom|2|1|8|false|10|20|30|255|true".into()
        )]
    );
}
