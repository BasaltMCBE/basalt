use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use basalt::config::Config;
use basalt::server::Server;
use basalt::{error, info, warn};

static STOP: AtomicBool = AtomicBool::new(false);

/// Vrai une fois tout enregistré : le processus peut disparaître.
static DONE: AtomicBool = AtomicBool::new(false);

/// Arrêt propre sur Ctrl+C / SIGTERM (Unix).
#[cfg(unix)]
fn install_signals() {
    /// Ctrl+C ou arrêt du système : le serveur s'arrête proprement au tick suivant.
    extern "C" fn on_signal(_: i32) {
        STOP.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }
    unsafe {
        signal(2, on_signal);
        signal(15, on_signal);
    }
}

/// Arrêt propre sous Windows : Ctrl+C et Ctrl+Pause demandent l'arrêt comme la commande
/// `stop` (sans ce gestionnaire, Windows tue le processus sur-le-champ, sans rien
/// enregistrer). Fenêtre fermée, fermeture de session ou extinction : même demande, et
/// Windows patiente tant que cette fonction n'a pas rendu la main — quelques secondes au
/// plus, c'est lui qui décide — le temps d'enregistrer.
#[cfg(windows)]
fn install_signals() {
    use std::sync::atomic::Ordering;
    extern "system" fn on_event(kind: u32) -> i32 {
        STOP.store(true, Ordering::Relaxed);
        // 0 : Ctrl+C, 1 : Ctrl+Pause. Au-delà (fermeture) le processus est tué dès le retour.
        if kind >= 2 {
            while !DONE.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        1
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    unsafe {
        SetConsoleCtrlHandler(Some(on_event), 1);
    }
}

/// Autres systèmes : pas de gestion des signaux.
#[cfg(not(any(unix, windows)))]
fn install_signals() {}

/// `basalt capture --compare` : compare, clé par clé, le modèle relevé auprès du vrai jeu
/// (`logs/client-data.b64`) et le modèle fabriqué, sans écrire les valeurs qui identifient le
/// joueur (identifiants, skin) : types, tailles, réglages anodins. Résultat dans le journal de
/// la capture (logs/capture.log).
fn compare_models() {
    basalt::log::init_capture_file();
    let real = match std::fs::read_to_string("logs/client-data.b64") {
        Ok(r) => r,
        Err(e) => {
            error!(
                "Modèle du vrai jeu introuvable (logs/client-data.b64) : {}",
                e
            );
            basalt::log::flush();
            return;
        }
    };
    let made = basalt::tools::capture::synthetic_client_payload("1.26.65", 7);
    let a = basalt::tools::capture::describe_model(&real);
    let b = basalt::tools::capture::describe_model(&made);
    info!("Comparaison des modèles (vrai jeu / fabriqué), sans valeurs personnelles :");
    let mut keys: Vec<&String> = a
        .iter()
        .map(|(k, _)| k)
        .chain(b.iter().map(|(k, _)| k))
        .collect();
    keys.sort();
    keys.dedup();
    for k in keys {
        let x = a
            .iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or("(absent)");
        let y = b
            .iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or("(absent)");
        if x == y {
            info!("  = {} : {}", k, x);
        } else {
            warn!("  ≠ {} : vrai jeu {} / fabriqué {}", k, x, y);
        }
    }
    basalt::log::flush();
}

/// `basalt check-packets <dossier>` (voir `tools/check_packets.rs`). Code de sortie : 0 si
/// tous les paquets présents se relisent, 3 si l'un a changé de disposition, 2 si aucun n'a
/// été trouvé.
fn check_packets(args: &[String]) -> i32 {
    let Some(dir) = args.first() else {
        eprintln!("Usage : basalt check-packets <dossier des paquets relevés>");
        return 2;
    };
    let mut changed = false;
    let mut found = false;
    for (name, outcome) in basalt::tools::check_packets::check_dir(Path::new(dir)) {
        match outcome {
            None => println!("-  {} : absent", name),
            Some(Ok(detail)) => {
                found = true;
                println!("ok {} : disposition inchangée ({})", name, detail);
            }
            Some(Err(why)) => {
                found = true;
                changed = true;
                println!("!! {} : disposition CHANGÉE : {}", name, why);
            }
        }
    }
    if changed {
        3
    } else if found {
        0
    } else {
        2
    }
}

/// `basalt gen-palette <mojang-blocks.json> [palette précédente] [sortie]` (voir
/// `tools/gen_palette.rs`). Code de sortie : 0 si tout est sûr, 3 si des états de blocs
/// nouveaux sont à vérifier, 1 en cas d'erreur.
fn gen_palette(args: &[String]) -> i32 {
    let Some(list) = args.first() else {
        eprintln!("Usage : basalt gen-palette <mojang-blocks.json> [palette précédente, data/block_palette.nbt] [sortie, block_palette.nbt]");
        return 2;
    };
    let previous = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("data/block_palette.nbt");
    let output = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("block_palette.nbt");
    let run = || -> Result<basalt::tools::gen_palette::Report, String> {
        let json = std::fs::read_to_string(list).map_err(|e| format!("{} : {}", list, e))?;
        let old = basalt::nbt::load_file(Path::new(previous))?
            .ok_or_else(|| format!("{} introuvable", previous))?;
        let (palette, report) = basalt::tools::gen_palette::generate(&json, &old)?;
        basalt::nbt::save_file(Path::new(output), &palette)
            .map_err(|e| format!("{} : {}", output, e))?;
        Ok(report)
    };
    match run() {
        Ok(r) => {
            println!(
                "Palette écrite dans {} : {} blocs, {} états",
                output, r.blocks, r.states
            );
            if !r.added.is_empty() {
                println!(
                    "Blocs nouveaux ({}) : {}",
                    r.added.len(),
                    r.added.join(", ")
                );
            }
            if !r.kept.is_empty() {
                println!(
                    "Gardés de la palette précédente, absents de la liste ({}) : {}",
                    r.kept.len(),
                    r.kept.join(", ")
                );
            }
            if r.unchecked.is_empty() {
                0
            } else {
                println!("À vérifier : états de blocs nouveaux pris avec toutes les valeurs de la liste ({}) :", r.unchecked.len());
                for (b, s) in &r.unchecked {
                    println!("  {} : {}", b, s);
                }
                3
            }
        }
        Err(e) => {
            eprintln!("Palette non produite : {}", e);
            1
        }
    }
}

/// Si le dossier courant n'a pas de dossier `data` mais que celui du programme en a un
/// (liens symboliques suivis), s'y place. Renvoie le nouveau dossier, ou rien si on reste.
fn server_dir() -> Option<std::path::PathBuf> {
    if Path::new("data").is_dir() {
        return None;
    }
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let here = std::env::current_dir()
        .ok()
        .and_then(|d| d.canonicalize().ok());
    if here.as_deref() == Some(dir.as_path()) || !dir.join("data").is_dir() {
        return None;
    }
    std::env::set_current_dir(&dir).ok()?;
    Some(dir)
}

/// Lit server.properties, démarre le serveur et la console, puis tourne jusqu'à l'arrêt.
fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!(
            "basalt {} {}",
            basalt::VERSION,
            option_env!("BASALT_BUILD").unwrap_or("")
        );
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "capture").unwrap_or(false) {
        capture(&args[2..]);
        basalt::log::flush();
        return;
    }
    // « basalt gen-palette mojang-blocks.json » : la palette des blocs produite à partir de la
    // liste publiée par Mojang (bedrock-samples), sans démarrer le serveur
    if args.get(1).map(|a| a == "gen-palette").unwrap_or(false) {
        std::process::exit(gen_palette(&args[2..]));
    }
    // « basalt check-packets versions/1.26.80.1/packets » : les paquets relevés d'une nouvelle
    // version ont-ils encore la disposition que Basalt écrit ? (voir docs/MISE-A-JOUR.md)
    if args.get(1).map(|a| a == "check-packets").unwrap_or(false) {
        std::process::exit(check_packets(&args[2..]));
    }
    // « basalt encrypt-pack monpack.mcpack » : chiffre un pack, sans démarrer le serveur
    if args.get(1).map(|a| a == "encrypt-pack").unwrap_or(false) {
        match args.get(2) {
            Some(file) => match basalt::utils::pack_crypt::encrypt_file(Path::new(file)) {
                Ok((out, count)) => {
                    println!(
                        "Pack chiffré : {} ({} fichiers chiffrés)",
                        out.display(),
                        count
                    );
                    println!("Sa clé est dans {}.key : gardez les deux fichiers ensemble dans resource_packs/, et la clé pour vous.", out.display());
                }
                Err(e) => {
                    eprintln!("Chiffrement impossible : {}", e);
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("Usage : basalt encrypt-pack <pack.mcpack>");
                std::process::exit(2);
            }
        }
        return;
    }
    // « basalt proxy » : le proxy du réseau (proxy.yml), au lieu d'un serveur
    if args.get(1).map(|a| a == "proxy").unwrap_or(false) {
        basalt::console::init();
        basalt::log::init_file();
        basalt::utils::crash::install();
        info!("Basalt {} — proxy du réseau", basalt::VERSION);
        install_signals();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || basalt::console::read_commands(tx));
        let result = basalt::proxy::run(&STOP, &rx);
        if let Err(e) = &result {
            error!("Proxy : {}", e);
        }
        basalt::log::flush();
        basalt::console::restore();
        DONE.store(true, std::sync::atomic::Ordering::Relaxed);
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    // Lancé ailleurs que dans son dossier (double-clic dans le Finder de macOS : le Terminal
    // s'ouvre dans le dossier personnel) : il se place dans le dossier du programme, avant
    // d'écrire quoi que ce soit, pour ne pas semer server.properties, worlds/ et logs/ ailleurs
    let moved_to = server_dir();
    basalt::console::init();
    // La flèche du haut retrouve aussi les commandes des sessions précédentes
    basalt::console::load_history(Path::new("logs/console-history.txt"));
    basalt::log::init_file();
    // Une erreur interne laisse un rapport dans crashdumps/
    basalt::utils::crash::install();
    // La compilation GitHub inscrit ici le commit et la date : on sait toujours quelle
    // version tourne en lisant la première ligne du journal
    match option_env!("BASALT_BUILD") {
        Some(build) if !build.is_empty() => info!(
            "Basalt {} ({}) — serveur Minecraft Bedrock",
            basalt::VERSION,
            build
        ),
        _ => info!("Basalt {} — serveur Minecraft Bedrock", basalt::VERSION),
    }
    if let Some(dir) = &moved_to {
        info!("Dossier du serveur : {}", dir.display());
    }
    let cfg = Config::load(Path::new("server.properties"));
    // Fuseau des heures du journal, langues des messages (fichiers du dossier lang en plus)
    if !basalt::log::set_timezone(&cfg.timezone) {
        warn!(
            "Fuseau horaire « {} » non compris (auto, UTC ou +01:00) : celui du système",
            cfg.timezone
        );
    }
    let extra = basalt::lang::load_dir(Path::new("lang"));
    if !extra.is_empty() {
        info!("Langues lues dans lang/ : {}", extra.join(", "));
    }
    basalt::lang::set_default(&cfg.language);
    // Versions plus récentes publiées par bedrock-data (téléchargées par la mise à jour) : leurs
    // données sont celles du serveur officiel, mais Basalt n'a pas encore été vérifié avec elles
    for p in basalt::versions::newer_than_known() {
        if p.protocol > cfg.max_protocol {
            info!("Bedrock {} (protocole {}) publié par bedrock-data, mais refusé par versions.max-protocol ({}) : « auto » pour l'accepter", p.name, p.protocol, cfg.max_protocol);
        } else {
            warn!(
                "Bedrock {} (protocole {}) : accepté d'après les données de bedrock-data, mais pas encore vérifié avec Basalt (encodage supposé identique au protocole {}). versions.max-protocol: {} dans basalt.yml pour le refuser.",
                p.name,
                p.protocol,
                basalt::versions::MAX_PROTOCOL,
                basalt::versions::MAX_PROTOCOL
            );
        }
    }
    info!(
        "Versions acceptées : Bedrock {} à {} (protocoles {} à {})",
        basalt::versions::name(cfg.min_protocol),
        basalt::versions::name(cfg.max_protocol),
        cfg.min_protocol,
        cfg.max_protocol
    );

    let mut server = match Server::new(cfg.clone()) {
        Ok(s) => s,
        Err(e) => {
            error!("Impossible d'ouvrir {}:{} en UDP : {}", cfg.ip, cfg.port, e);
            basalt::log::flush();
            basalt::console::restore();
            std::process::exit(1);
        }
    };
    install_signals();

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || basalt::console::read_commands(tx));

    // Une erreur interne dans la boucle principale : le rapport est écrit (crashdumps/), puis
    // le serveur tente d'enregistrer les joueurs et les mondes avant de s'arrêter
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.run(&STOP, &rx))).is_err() {
        error!("Le serveur s'arrête sur une erreur interne : le rapport est dans le dossier crashdumps/. Enregistrement de secours…");
        match basalt::utils::crash::guarded(|| server.emergency_save()) {
            Ok(()) => info!("Joueurs et mondes enregistrés"),
            Err(_) => error!("L'enregistrement de secours a échoué lui aussi : le dernier enregistrement automatique (moins d'une minute) fait foi"),
        }
    }
    // Les écritures en arrière-plan (disque, journal) sont terminées avant de quitter
    basalt::background::DISK.flush_all(|_| {});
    basalt::log::flush();
    basalt::console::restore();
    DONE.store(true, std::sync::atomic::Ordering::Relaxed);
    if server.start_failed() {
        std::process::exit(1);
    }
}

/// `basalt capture [adresse] [port]` : enregistre les données du jeu auprès d'un serveur officiel.
///
/// `--synthetic <version du jeu>` : sans le modèle d'un vrai jeu (`logs/client-data.b64`), avec
/// des données client fabriquées (machine de compilation, tâche automatique).
fn capture(args: &[String]) {
    let mut positional: Vec<&str> = Vec::new();
    let mut synthetic: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--compare" {
            compare_models();
            return;
        }
        if a == "--synthetic" {
            synthetic = Some(it.next().cloned().unwrap_or_else(|| "1.26.65".to_string()));
        } else {
            positional.push(a);
        }
    }
    let host = positional.first().copied().unwrap_or("127.0.0.1");
    let port: u16 = positional
        .get(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(19132);
    basalt::log::init_capture_file();
    // Modèle des données client : celui d'un vrai jeu, ou un fabriqué
    let model = match &synthetic {
        Some(version) => {
            let path = Path::new("logs/client-data-synthetic.b64");
            let _ = std::fs::create_dir_all("logs");
            if let Err(e) = std::fs::write(
                path,
                basalt::tools::capture::synthetic_client_payload(version, 7),
            ) {
                error!("Capture impossible : {} ({})", path.display(), e);
                return;
            }
            info!("Données client fabriquées (version du jeu {})", version);
            path
        }
        None => Path::new("logs/client-data.b64"),
    };
    info!("Capture des données du jeu auprès du serveur officiel {}:{} (outil version 22, RakNet ou NetherNet, avec témoin, perle de l'Ender, coup critique, tatou, terrain et dimensions)", host, port);
    // Le témoin repart avant le joueur de la capture (20 s contre 35 s en jeu) : celui-ci reçoit
    // alors aussi le paquet qui retire un joueur de la liste.
    // Un second faux joueur, le « témoin », entre d'abord et reste en jeu : le serveur officiel
    // enverra alors au joueur de la capture le paquet qui fait apparaître un autre joueur.
    let witness_host = host.to_string();
    let witness_model = model.to_path_buf();
    let witness = std::thread::spawn(move || {
        basalt::tools::capture_rak::run_as(
            &witness_host,
            port,
            None,
            &witness_model,
            "BasaltTemoin",
            std::time::Duration::from_secs(20),
            ("", ""),
        )
    });
    std::thread::sleep(std::time::Duration::from_secs(8));
    info!("==================================================================================");
    info!("PENDANT LA CAPTURE (elle dure trois minutes), dans cet ordre :");
    info!("  1. dans la console du serveur officiel :");
    info!("         give @a ender_pearl 16");
    info!("     (le joueur de capture y porte le nom du compte qui a servi de modèle : le serveur");
    info!("     officiel l'affiche, « Player Spawned: … ». « @a » évite d'avoir à le connaître.)");
    info!("     Dès qu'il a reçu les perles, il en lance trois, une toutes les six secondes ; la");
    info!("     console l'annonce (« Perle 1 sur 3 lancée »).");
    info!("  2. après la troisième, entrez sur le serveur officiel avec un AUTRE compte que celui");
    info!("     du modèle, puis : /tp @s <nom affiché par « Player Spawned »>");
    info!("     et frappez-le plusieurs fois EN RETOMBANT D'UN SAUT (les étoiles du coup critique");
    info!("     sont le geste que l'on cherche). Restez en jeu jusqu'à la fin.");
    info!(
        "À la fin, envoyez logs/capture-perle-critique.txt (quelques lignes, rien de personnel)."
    );
    info!("Les autres commandes restent utiles pour une capture complète, sans obligation :");
    info!("    setblock 0 -60 0 dirt / setblock 0 -60 0 air destroy   (objet au sol)");
    info!("    summon cow 3 -59 3                                     (créature et son cri)");
    info!("    tp @a 400 -59 400                                      (changement de zone)");
    info!("    execute as @a in nether run tp @s 0 80 0               (dimensions)");
    info!("    summon boat 6 -59 6 / ride @a start_riding @e[type=boat,c=1]");
    info!("Tout ce qui est reçu en jeu est aussi écrit dans logs/capture-sequence.txt, et le");
    info!("terrain dans logs/capture-chunks.txt.");
    info!("==================================================================================");
    // Le serveur officiel refuse un second joueur qu'il prend pour le même que le premier
    // (« raison 44 »). Cause la plus probable : l'identifiant d'installation, vide dans le
    // modèle, donc identique pour les deux. D'autres identités sont essayées ensuite.
    let attempts: [(&str, &str, &str); 3] = [
        ("identifiant d'installation propre", "installation", ""),
        ("modèle intact", "", ""),
        (
            "identifiants de compte distincts",
            "B45A17C0DE000002",
            "2535400000000002",
        ),
    ];
    let mut result = Err("aucun essai".to_string());
    for (label, mid, xid) in attempts.iter() {
        info!("Joueur de capture : essai avec {}", label);
        result = basalt::tools::capture_rak::run_as(
            host,
            port,
            Some(Path::new("data")),
            model,
            "BasaltCapture",
            std::time::Duration::from_secs(180),
            (mid, xid),
        );
        match &result {
            // Tout refus au moment du login : on passe à l'identité suivante
            Err(e) if e.contains("Login") => warn!("Refusé ({}) : essai suivant", e),
            _ => break,
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    match result {
        Ok(summary) => {
            info!("{}", summary);
            if !summary.contains(basalt::tools::capture::REMOVAL_FILE) {
                warn!("Le retrait d'un joueur de la liste n'a pas été reçu : le témoin est sans doute parti trop tôt ou trop tard.");
            }
            if !summary.contains("add_player") {
                warn!("Le paquet d'apparition d'un autre joueur n'a pas été reçu : le témoin n'était sans doute pas en jeu.");
            }
        }
        Err(e) => error!("Capture impossible : {}", e),
    }
    match witness.join() {
        Ok(Ok(summary)) => info!("{}", summary),
        Ok(Err(e)) => warn!("Témoin : {}", e),
        Err(_) => warn!("Témoin : arrêt inattendu"),
    }
}
