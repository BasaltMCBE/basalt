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

/// Si le dossier courant n'a pas de `data` mais que celui du programme en a un, s'y place et
/// renvoie ce dossier. Un double-clic sur `basalt` dans le Finder lance le serveur depuis le
/// dossier personnel : sans cela, il y créait son monde et ses réglages, sans les données du
/// jeu. Un serveur lancé depuis son dossier (start.sh, Basalt.command, service) n'est pas
/// touché.
fn move_to_server_folder() -> Option<std::path::PathBuf> {
    if Path::new("data").is_dir() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    // Le vrai fichier, si le programme est appelé par un lien symbolique
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let dir = exe.parent()?.to_path_buf();
    if !dir.join("data").is_dir() {
        return None;
    }
    std::env::set_current_dir(&dir).ok()?;
    Some(dir)
}

/// Lit server.properties, démarre le serveur et la console, puis tourne jusqu'à l'arrêt.
fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("basalt {} {}", basalt::VERSION, option_env!("BASALT_BUILD").unwrap_or(""));
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "capture").unwrap_or(false) {
        capture(&args[2..]);
        basalt::log::flush();
        return;
    }
    // « basalt encrypt-pack monpack.mcpack » : chiffre un pack, sans démarrer le serveur
    if args.get(1).map(|a| a == "encrypt-pack").unwrap_or(false) {
        match args.get(2) {
            Some(file) => match basalt::utils::pack_crypt::encrypt_file(Path::new(file)) {
                Ok((out, count)) => {
                    println!("Pack chiffré : {} ({} fichiers chiffrés)", out.display(), count);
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
    // Lancé depuis un autre dossier (double-clic dans le Finder de macOS : le Terminal part du
    // dossier personnel) : le serveur se place dans son propre dossier, avant de rien y écrire
    let moved = move_to_server_folder();
    basalt::console::init();
    // La flèche du haut retrouve aussi les commandes des sessions précédentes
    basalt::console::load_history(Path::new("logs/console-history.txt"));
    basalt::log::init_file();
    // Une erreur interne laisse un rapport dans crashdumps/
    basalt::utils::crash::install();
    // La compilation GitHub inscrit ici le commit et la date : on sait toujours quelle
    // version tourne en lisant la première ligne du journal
    match option_env!("BASALT_BUILD") {
        Some(build) if !build.is_empty() => info!("Basalt {} ({}) — serveur Minecraft Bedrock", basalt::VERSION, build),
        _ => info!("Basalt {} — serveur Minecraft Bedrock", basalt::VERSION),
    }
    if let Some(dir) = moved {
        info!("Dossier du serveur : {} (celui du programme : le dossier de lancement n'a pas de « data »)", dir.display());
    }
    let cfg = Config::load(Path::new("server.properties"));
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
}

/// `basalt capture [adresse] [port]` : enregistre les données du jeu auprès d'un serveur officiel.
fn capture(args: &[String]) {
    let host = args.first().map(|s| s.as_str()).unwrap_or("127.0.0.1");
    let port: u16 = args.get(1).and_then(|p| p.parse().ok()).unwrap_or(19132);
    basalt::log::init_capture_file();
    info!("Capture des données du jeu auprès du serveur officiel {}:{} (outil version 16, RakNet, avec témoin, objet au sol, téléportation, terrain et dimensions)", host, port);
    // Le témoin repart avant le joueur de la capture (20 s contre 35 s en jeu) : celui-ci reçoit
    // alors aussi le paquet qui retire un joueur de la liste.
    // Un second faux joueur, le « témoin », entre d'abord et reste en jeu : le serveur officiel
    // enverra alors au joueur de la capture le paquet qui fait apparaître un autre joueur.
    let witness_host = host.to_string();
    let witness = std::thread::spawn(move || {
        basalt::tools::capture_rak::run_as(&witness_host, port, None, Path::new("logs/client-data.b64"), "BasaltTemoin", std::time::Duration::from_secs(20), ("", ""))
    });
    std::thread::sleep(std::time::Duration::from_secs(8));
    info!("==================================================================================");
    info!("PENDANT LA CAPTURE (dans la minute qui suit), tapez dans la console du serveur officiel :");
    info!("    setblock 0 -60 0 dirt");
    info!("    setblock 0 -60 0 air destroy");
    info!("    tp @a 5 -59 5");
    info!("    summon cow 3 -59 3");
    info!("    tp @a 400 -59 400");
    info!("    execute as @a in nether run tp @s 0 80 0");
    info!("    execute as @a in the_end run tp @s 0 80 0");
    info!("    summon boat 6 -59 6");
    info!("    ride @a start_riding @e[type=boat,c=1]");
    info!("La deuxième fait tomber un objet au sol, la troisième téléporte le joueur de capture,");
    info!("la quatrième fait apparaître une vache (restez près d'elle jusqu'à ce qu'elle meugle),");
    info!("les deux dernières un bateau, puis y font monter le joueur de capture : leurs formats");
    info!("seront relevés. Tout ce qui est reçu en jeu est aussi écrit dans logs/capture-sequence.txt,");
    info!("et le terrain (chunks, zone servie, avec l'instant de chacun) dans logs/capture-chunks.txt :");
    info!("le second tp, au loin, montre comment le serveur officiel change de zone ; les deux");
    info!("« execute », comment il fait passer un joueur dans le Nether puis dans l'End (attendez");
    info!("une dizaine de secondes entre les deux).");
    info!("==================================================================================");
    // Le serveur officiel refuse un second joueur qu'il prend pour le même que le premier
    // (« raison 44 »). Cause la plus probable : l'identifiant d'installation, vide dans le
    // modèle, donc identique pour les deux. D'autres identités sont essayées ensuite.
    let attempts: [(&str, &str, &str); 3] = [
        ("identifiant d'installation propre", "installation", ""),
        ("modèle intact", "", ""),
        ("identifiants de compte distincts", "B45A17C0DE000002", "2535400000000002"),
    ];
    let mut result = Err("aucun essai".to_string());
    for (label, mid, xid) in attempts.iter() {
        info!("Joueur de capture : essai avec {}", label);
        result = basalt::tools::capture_rak::run_as(host, port, Some(Path::new("data")), Path::new("logs/client-data.b64"), "BasaltCapture", std::time::Duration::from_secs(60), (mid, xid));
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
