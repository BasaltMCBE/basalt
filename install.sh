#!/bin/sh
# Installation de Basalt depuis les sources : Debian / Ubuntu (et autres Linux avec cargo
# déjà installé), ou macOS.
#
#   ./install.sh              compile et installe dans ./dist
#   sudo ./install.sh --service   installe dans /opt/basalt et crée un service systemd (Linux)
#   ./install.sh --lang=fr    messages en français (anglais par défaut ; demandé sinon)
set -eu

# Affichage en couleur quand la sortie est un terminal.
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
    C_TAG='\033[36m'; C_OK='\033[32m'; C_WARN='\033[33m'; C_ERR='\033[31m'; C_END='\033[0m'
else
    C_TAG=''; C_OK=''; C_WARN=''; C_ERR=''; C_END=''
fi
say()  { printf '%b[Basalt]%b %s\n' "$C_TAG" "$C_END" "$*"; }
ok()   { printf '%b[Basalt]%b %b%s%b\n' "$C_TAG" "$C_END" "$C_OK" "$*" "$C_END"; }
warn() { printf '%b[Basalt]%b %b%s%b\n' "$C_TAG" "$C_END" "$C_WARN" "$*" "$C_END" >&2; }
fail() { printf '%b[Basalt]%b %b%s %s%b\n' "$C_TAG" "$C_END" "$C_ERR" "$(m "ERREUR :" "ERROR:")" "$*" "$C_END" >&2; }


cd "$(dirname "$0")"
SERVICE=0
BLANG_OPT=""
for arg in "$@"; do
    case "$arg" in
        --service) SERVICE=1 ;;
        --lang=*) BLANG_OPT="${arg#--lang=}" ;;
    esac
done
# Langue des messages : l'option -l (fr ou en), sinon BASALT_LANG, sinon le choix fait à
# l'installation (gardé dans .basalt-lang), sinon la question est posée ; anglais par défaut.
BLANG="${BLANG_OPT:-${BASALT_LANG:-}}"
if [ -z "$BLANG" ] && [ -f .basalt-lang ]; then
    BLANG=$(head -n 1 .basalt-lang 2>/dev/null || true)
fi
if [ -z "$BLANG" ] && [ -t 1 ] && (: < /dev/tty) 2>/dev/null; then
    printf '%b[Basalt]%b Language / Langue :  [1] English   [2] Français   (1) ' "$C_TAG" "$C_END" > /dev/tty
    ANSWER=""
    read -r ANSWER < /dev/tty || true
    case "$ANSWER" in 2 | f* | F*) BLANG=fr ;; *) BLANG=en ;; esac
fi
case "$BLANG" in fr* | FR*) BLANG=fr ;; *) BLANG=en ;; esac
# m "texte français" "English text" : le texte dans la langue choisie
m() { if [ "$BLANG" = fr ]; then printf '%s' "$1"; else printf '%s' "$2"; fi; }

OS=$(uname -s)
if [ "$SERVICE" = 1 ] && [ "$OS" = Darwin ]; then
    fail "$(m "L'option --service est prévue pour Linux (systemd). Sous macOS, lancez ./install.sh puis dist/Basalt.command." "The --service option is for Linux (systemd). On macOS, run ./install.sh then dist/Basalt.command.")"
    exit 1
fi
if [ "$SERVICE" = 1 ] && [ "$(id -u)" != 0 ]; then
    fail "$(m "L'option --service doit être lancée avec sudo." "The --service option must be run with sudo.")"
    exit 1
fi

# Dépendances : compilateur Rust + bibliothèque Lua 5.4 (pour les plugins)
if [ "$OS" = Darwin ]; then
    # Compilateur C et éditeur de liens d'Apple (outils en ligne de commande de Xcode)
    if ! xcode-select -p >/dev/null 2>&1; then
        fail "$(m "Les outils de développement d'Apple manquent. Installez-les, puis relancez :" "Apple's developer tools are missing. Install them, then run this again:")"
        warn "    xcode-select --install"
        exit 1
    fi
    if [ ! -x "$HOME/.cargo/bin/cargo" ] && ! command -v cargo >/dev/null 2>&1; then
        fail "$(m "cargo est introuvable. Installez Rust, puis relancez ce script :" "cargo was not found. Install Rust, then run this script again:")"
        warn "    curl https://sh.rustup.rs -sSf | sh -s -- -y"
        warn "    . \"\$HOME/.cargo/env\""
        exit 1
    fi
    HAS_LUA=0
    for lib in /opt/homebrew/lib/liblua*5.4* /usr/local/lib/liblua*5.4* /opt/local/lib/liblua*5.4*; do
        [ -e "$lib" ] && HAS_LUA=1
    done
    if [ "$HAS_LUA" = 0 ]; then
        if command -v brew >/dev/null 2>&1; then
            say "$(m "Installation de Lua 5.4 (plugins) : brew install lua" "Installing Lua 5.4 (plugins): brew install lua")"
            brew install lua || warn "$(m "Lua n'a pas pu être installé : les plugins seront désactivés." "Lua could not be installed: plugins will be disabled.")"
        else
            warn "$(m "Lua 5.4 est absent : les plugins seront désactivés. Avec Homebrew (https://brew.sh) :" "Lua 5.4 is missing: plugins will be disabled. With Homebrew (https://brew.sh):")"
            warn "    brew install lua"
        fi
    fi
elif command -v apt-get >/dev/null 2>&1; then
    PKGS=""
    command -v cargo >/dev/null 2>&1 || PKGS="$PKGS cargo"
    command -v cc >/dev/null 2>&1 || PKGS="$PKGS gcc libc6-dev"
    ls /usr/lib/*/liblua5.4.so.0 >/dev/null 2>&1 || PKGS="$PKGS liblua5.4-0"
    command -v curl >/dev/null 2>&1 || PKGS="$PKGS curl ca-certificates"
    if [ -n "$PKGS" ]; then
        say "$(m "Installation des paquets :$PKGS" "Installing packages:$PKGS")"
        if [ "$(id -u)" = 0 ]; then
            apt-get update && apt-get install -y $PKGS
        else
            sudo apt-get update && sudo apt-get install -y $PKGS
        fi
    fi
elif ! command -v cargo >/dev/null 2>&1; then
    fail "$(m "cargo est introuvable. Installez Rust (https://rustup.rs) et Lua 5.4, puis relancez." "cargo was not found. Install Rust (https://rustup.rs) and Lua 5.4, then run this again.")"
    exit 1
fi

# rustup installe cargo dans ~/.cargo/bin : il passe avant celui du système, souvent trop ancien
if [ -x "$HOME/.cargo/bin/cargo" ]; then
    PATH="$HOME/.cargo/bin:$PATH"
    export PATH
fi
# Le transport NetherNet demande un Rust récent ; celui de Debian 12 (1.63) ne suffit pas
CARGO_MINOR=$(cargo --version 2>/dev/null | sed -n 's/^cargo 1\.\([0-9][0-9]*\).*/\1/p')
if [ -z "$CARGO_MINOR" ] || [ "$CARGO_MINOR" -lt 85 ]; then
    fail "$(m "Rust trop ancien ($(cargo --version 2>/dev/null || echo 'version inconnue')) : il faut la version 1.85 ou plus." "Rust is too old ($(cargo --version 2>/dev/null || echo 'unknown version')): version 1.85 or later is required.")"
    warn "$(m "Installez la version actuelle, puis relancez ce script :" "Install the current version, then run this script again:")"
    warn "    curl https://sh.rustup.rs -sSf | sh -s -- -y"
    warn "    . \"\$HOME/.cargo/env\""
    warn "$(m "(si rustup est déjà installé : rustup update stable)" "(if rustup is already installed: rustup update stable)")"
    exit 1
fi
say "$(m "Compilation avec $(cargo --version)…" "Building with $(cargo --version)…")"
# Cargo.lock fixe les versions des bibliothèques qui compilent : on s'y tient (--locked)
if ! cargo build --release --locked; then
    warn "$(m "La compilation avec les versions verrouillées a échoué : nouvel essai en les laissant évoluer." "Building with locked versions failed: trying again while letting them update.")"
    if ! cargo build --release; then
        fail "$(m "La compilation a échoué. Copiez les lignes d'erreur ci-dessus pour obtenir de l'aide." "The build failed. Copy the error lines above to get help.")"
        exit 1
    fi
fi

if [ "$SERVICE" = 1 ]; then
    DEST=/opt/basalt
    id basalt >/dev/null 2>&1 || useradd --system --home-dir "$DEST" --shell /usr/sbin/nologin basalt
else
    DEST=./dist
fi

mkdir -p "$DEST/plugins"
cp target/release/basalt "$DEST/basalt"
cp start.sh "$DEST/start.sh"
if [ "$OS" = Darwin ]; then
    cp macos/Basalt.command "$DEST/Basalt.command"
    chmod 755 "$DEST/Basalt.command"
fi
# Données du jeu (objets, blocs) : toujours remplacées, elles suivent la version du serveur
if [ -d data ]; then
    mkdir -p "$DEST/data"
    cp -r data/. "$DEST/data/"
fi
# Plugins livrés dans l'archive (aucun par défaut) : leur code suit la version du serveur ;
# leurs données sont dans plugin_data/, jamais touché
for d in plugins/*/; do
    [ -f "$d/plugin.yml" ] || continue
    t="$DEST/plugins/$(basename "$d")"
    rm -rf "$t/src" "$t/resources" "$t/main.lua" "$t/generators"
    mkdir -p "$t"
    cp -r "$d". "$t/"
done

if [ "$SERVICE" = 1 ]; then
    chown -R basalt:basalt "$DEST"
    cp basalt.service /etc/systemd/system/basalt.service
    systemctl daemon-reload
    systemctl enable --now basalt
    ok "$(m "Service installé. Journal : journalctl -u basalt -f" "Service installed. Log: journalctl -u basalt -f")"
    warn "$(m "Pensez à ouvrir les ports 19132/tcp et 19140/udp dans votre pare-feu." "Remember to open ports 19132/tcp and 19140/udp in your firewall.")"
else
    ok "$(m "Terminé. Lancez le serveur avec : cd dist && ./basalt" "Done. Start the server with: cd dist && ./basalt")"
    if [ "$OS" = Darwin ]; then say "$(m "(ou double-cliquez sur dist/Basalt.command dans le Finder)" "(or double-click dist/Basalt.command in the Finder)")"; fi
fi
