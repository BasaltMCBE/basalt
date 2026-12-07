#!/bin/sh
# Installe ou met à jour Basalt dans le dossier courant, à partir de la dernière version
# publiée sur GitHub. Rien à compiler.
#
#   mkdir basalt && cd basalt
#   curl -sSfL https://raw.githubusercontent.com/BasaltMCBE/basalt/main/get.sh | sh
#
# Relancer la même commande (ou ./update.sh) met le serveur à jour. Ne sont jamais touchés :
# server.properties, basalt.yml, le monde, les listes (ops, liste blanche), les clés et vos plugins.
#
# Options (après « sh -s -- ») :  -f  réinstalle même si la version est déjà la bonne
#                                 -v v0.2.0  installe cette version précise
#                                 -v dev (ou -d)  installe le dernier envoi sur la branche dev
#                                 -l fr (ou en)  langue des messages (demandée à la première installation)
set -eu

REPO="${BASALT_REPO:-BasaltMCBE/basalt}"
FORCE=0
WANTED=""
BLANG_OPT=""
while [ $# -gt 0 ]; do
    case "$1" in
        -f) FORCE=1 ;;
        -v) shift; WANTED="${1:-}" ;;
        -d) WANTED="dev" ;;
        -l) shift; BLANG_OPT="${1:-}" ;;
        *) echo "Unknown option / Option inconnue : $1" >&2; exit 2 ;;
    esac
    shift
done

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
    C_TAG='\033[36m'; C_OK='\033[32m'; C_WARN='\033[33m'; C_ERR='\033[31m'; C_END='\033[0m'
else
    C_TAG=''; C_OK=''; C_WARN=''; C_ERR=''; C_END=''
fi
say()  { printf '%b[Basalt]%b %s\n' "$C_TAG" "$C_END" "$*"; }
ok()   { printf '%b[Basalt]%b %b%s%b\n' "$C_TAG" "$C_END" "$C_OK" "$*" "$C_END"; }
warn() { printf '%b[Basalt]%b %b%s%b\n' "$C_TAG" "$C_END" "$C_WARN" "$*" "$C_END" >&2; }
die()  { printf '%b[Basalt]%b %b%s %s%b\n' "$C_TAG" "$C_END" "$C_ERR" "$(m "ERREUR :" "ERROR:")" "$*" "$C_END" >&2; exit 1; }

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

case "$REPO" in
    *@*) die "$(m "Le dépôt GitHub n'est pas renseigné. Lancez : BASALT_REPO=proprietaire/depot sh get.sh" "The GitHub repository is not set. Run: BASALT_REPO=owner/repo sh get.sh")" ;;
    */*) ;;
    *) die "$(m "Dépôt invalide : « $REPO » (attendu : proprietaire/depot)" "Invalid repository: \"$REPO\" (expected: owner/repo)")" ;;
esac
command -v curl >/dev/null 2>&1 || die "$(m "curl est introuvable (sudo apt install curl)." "curl was not found (sudo apt install curl).")"
command -v tar >/dev/null 2>&1 || die "$(m "tar est introuvable (sudo apt install tar)." "tar was not found (sudo apt install tar).")"
OS=$(uname -s)
case "$OS" in
    Linux)
        case "$(uname -m)" in
            x86_64 | amd64) ASSET="basalt-linux-x64.tar.gz" ;;
            *) die "$(m "Pas de version prête pour ce processeur ($(uname -m)). Compilez depuis les sources : sh install.sh" "No ready-made build for this processor ($(uname -m)). Build from source: sh install.sh")" ;;
        esac
        ;;
    # macOS : une seule archive pour les Mac à processeur Apple (M1…) et les Mac Intel
    Darwin) ASSET="basalt-macos.tar.gz" ;;
    *) die "$(m "Ce script est prévu pour Linux et macOS. Sous Windows, utilisez windows\\Installer.cmd." "This script is for Linux and macOS. On Windows, use windows\\Installer.cmd.")" ;;
esac
[ -w . ] || die "$(m "Le dossier courant n'est pas accessible en écriture." "The current folder is not writable.")"

# Adresse de base des téléchargements (remplaçable pour les essais)
if [ -n "${BASALT_BASE_URL:-}" ]; then
    BASE="$BASALT_BASE_URL"
    VERSION="${WANTED:-essai}"
else
    if [ -z "$WANTED" ]; then
        # La page « dernière version » redirige vers .../releases/tag/<version>
        WANTED=$(curl -sSfLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest" | sed -n 's|.*/releases/tag/||p')
        [ -n "$WANTED" ] || die "$(m "Aucune version publiée sur https://github.com/$REPO/releases" "No published version at https://github.com/$REPO/releases")"
    fi
    case "$WANTED" in
        *[!A-Za-z0-9._-]*) die "$(m "Nom de version invalide : $WANTED" "Invalid version name: $WANTED")" ;;
    esac
    # « dev » : la préversion que chaque envoi sur la branche dev remplace
    if [ "$WANTED" = "dev" ]; then
        WANTED="dev-latest"
        FORCE=1
    fi
    VERSION="$WANTED"
    BASE="https://github.com/$REPO/releases/download/$VERSION"
fi

CURRENT=""
[ -f .version ] && CURRENT=$(cat .version 2>/dev/null || true)
if [ "$FORCE" = 0 ] && [ -x ./basalt ] && [ "$CURRENT" = "$VERSION" ]; then
    ok "$(m "Basalt $VERSION est déjà installé ici : rien à faire (-f pour réinstaller)." "Basalt $VERSION is already installed here: nothing to do (-f to reinstall).")"
    exit 0
fi

TMP=$(mktemp -d "${TMPDIR:-/tmp}/basalt-get.XXXXXX")
trap 'rm -rf "$TMP"' EXIT INT TERM

if [ "$VERSION" = "dev-latest" ]; then
    say "$(m "Installation du dernier envoi sur la branche dev" "Installing the latest push on the dev branch")"
elif [ -n "$CURRENT" ]; then
    say "$(m "Mise à jour : $CURRENT -> $VERSION" "Updating: $CURRENT -> $VERSION")"
else
    say "$(m "Installation de Basalt $VERSION dans $(pwd)" "Installing Basalt $VERSION in $(pwd)")"
fi
say "$(m "Téléchargement de $ASSET…" "Downloading $ASSET…")"
if ! curl -sSfL --proto '=https,file' -o "$TMP/$ASSET" "$BASE/$ASSET"; then
    warn "$(m "La version $VERSION n'est pas (encore) publiée. Après l'envoi d'une étiquette, GitHub met" "Version $VERSION is not published (yet). After a tag is pushed, GitHub takes")"
    warn "$(m "une dizaine de minutes à la compiler : https://github.com/$REPO/actions" "about ten minutes to build it: https://github.com/$REPO/actions")"
    die "$(m "Téléchargement impossible : $BASE/$ASSET" "Download failed: $BASE/$ASSET")"
fi
curl -sSfL --proto '=https,file' -o "$TMP/$ASSET.sha256" "$BASE/$ASSET.sha256" || die "$(m "Somme de contrôle introuvable : $BASE/$ASSET.sha256" "Checksum not found: $BASE/$ASSET.sha256")"

# Vérification : l'archive doit correspondre à l'empreinte publiée avec elle
EXPECTED=$(awk '{print $1; exit}' "$TMP/$ASSET.sha256")
if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL=$(sha256sum "$TMP/$ASSET" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
    ACTUAL=$(shasum -a 256 "$TMP/$ASSET" | awk '{print $1}')
else
    die "$(m "sha256sum est introuvable (sudo apt install coreutils)." "sha256sum was not found (sudo apt install coreutils).")"
fi
[ -n "$EXPECTED" ] && [ "$EXPECTED" = "$ACTUAL" ] || die "$(m "Archive corrompue : empreinte inattendue. Rien n'a été modifié." "Corrupted archive: unexpected checksum. Nothing was changed.")"

# Extraction à part ; aucun fichier de l'archive ne doit sortir de son dossier
if tar tzf "$TMP/$ASSET" | grep -E '(^/|(^|/)\.\.(/|$))' >/dev/null; then
    die "$(m "Archive refusée : elle contient des chemins dangereux." "Archive refused: it contains unsafe paths.")"
fi
mkdir "$TMP/x"
tar xzf "$TMP/$ASSET" -C "$TMP/x" --no-same-owner
SRC="$TMP/x/basalt"
[ -f "$SRC/basalt" ] || die "$(m "Archive inattendue : exécutable absent." "Unexpected archive: the executable is missing.")"

# Le serveur : remplacé d'un coup (un serveur en marche continue avec l'ancien jusqu'au redémarrage)
cp "$SRC/basalt" ./basalt.new
chmod 755 ./basalt.new
mv -f ./basalt.new ./basalt
# Données du jeu : elles suivent la version du serveur
if [ -d "$SRC/data" ]; then
    rm -rf ./data.new
    cp -r "$SRC/data" ./data.new
    rm -rf ./data
    mv ./data.new ./data
fi
# Plugins livrés dans l'archive (aucun par défaut) : leur code suit la version ; leurs
# données sont dans plugin_data/, jamais touché. Vos propres plugins ne sont pas modifiés.
mkdir -p plugins
if [ -d "$SRC/plugins" ]; then
    for d in "$SRC"/plugins/*/; do
        [ -f "$d/plugin.yml" ] || continue
        t="plugins/$(basename "$d")"
        # Code de la version précédente (main.lua et generators/ à la racine, ou src/)
        rm -rf "$t/src" "$t/resources" "$t/main.lua" "$t/generators"
        mkdir -p "$t"
        cp -r "$d". "$t/"
    done
fi
for f in start.sh update.sh Basalt.command README.md CHANGELOG.md LICENSE LICENCE-Lua.txt liblua5.4.so.0 liblua.5.4.dylib basalt.service; do
    [ -f "$SRC/$f" ] && cp "$SRC/$f" "./$f"
done
[ -f start.sh ] && chmod 755 start.sh
[ -f update.sh ] && chmod 755 update.sh
[ -f Basalt.command ] && chmod 755 Basalt.command
# macOS : un fichier téléchargé par un navigateur porte la marque « venu d'Internet », qui
# fait refuser un programme non signé par Apple ; curl ne la pose pas, mais on l'enlève au cas
# où l'archive serait passée par un navigateur
if [ "$OS" = Darwin ] && command -v xattr >/dev/null 2>&1; then
    for f in basalt liblua.5.4.dylib Basalt.command start.sh update.sh; do
        [ -e "$f" ] && xattr -d com.apple.quarantine "$f" 2>/dev/null || true
    done
fi
[ -d "$SRC/docs" ] && { rm -rf ./docs; cp -r "$SRC/docs" ./docs; }
# Autocomplétion des plugins dans VS Code (docs/VSCODE.md) : gardé s'il a été modifié
[ -f "$SRC/.luarc.json" ] && [ ! -f ./.luarc.json ] && cp "$SRC/.luarc.json" ./.luarc.json
printf '%s\n' "$VERSION" > .version

# Lua 5.4 (pour les plugins) est livré avec le serveur ; à défaut, celui du système sert
HAS_LUA=0
for lib in ./liblua5.4.so.0 ./liblua.5.4.dylib /usr/lib/*/liblua5.4.so* /usr/lib/liblua5.4.so* /usr/lib64/liblua*5.4* /usr/local/lib/liblua*5.4* /opt/homebrew/lib/liblua*5.4* /opt/local/lib/liblua*5.4*; do
    [ -e "$lib" ] && HAS_LUA=1
done
if [ "$HAS_LUA" = 0 ]; then
    warn "$(m "Lua 5.4 est absent : les plugins ne se chargeront pas. Installez-le avec :" "Lua 5.4 is missing: plugins will not load. Install it with:")"
    if [ "$OS" = Darwin ]; then
        warn "    brew install lua"
    else
        warn "    sudo apt install liblua5.4-0"
    fi
fi

# Plans officiels des structures (villages, avant-postes, cités antiques, ruines de piste) :
# pris une seule fois dans le serveur officiel de Mojang, téléchargé depuis minecraft.net.
# Ils ne sont pas publiés avec Basalt (ils appartiennent à Mojang). BASALT_NO_STRUCTURES=1
# pour s'en passer : les structures sont alors faites à la main.
# Du même téléchargement : les règles d'apparition des créatures (dossier spawn_rules ;
# BASALT_NO_SPAWN_RULES=1 pour garder les valeurs écrites dans Basalt).
WANT_PLANS=0
WANT_RULES=0
if [ ! -e structures ] && [ ! -e structures.zip ] && [ -z "${BASALT_NO_STRUCTURES:-}" ]; then WANT_PLANS=1; fi
if [ ! -e spawn_rules ] && [ -z "${BASALT_NO_SPAWN_RULES:-}" ]; then WANT_RULES=1; fi
if [ "$WANT_PLANS" = 1 ] || [ "$WANT_RULES" = 1 ]; then
    say "$(m "Plans des structures et règles d'apparition officiels : téléchargement du serveur de Mojang (une seule fois)." "Official structure templates and spawn rules: downloading Mojang's server (once).")"
    say "$(m "En le téléchargeant, vous acceptez le CLUF de Minecraft : https://www.minecraft.net/eula" "By downloading it, you accept the Minecraft EULA: https://www.minecraft.net/eula")"
    LINKS=$(curl -sSfL --proto '=https' -A "Mozilla/5.0" "https://net-secondary.web.minecraft-services.net/api/v1.0/download/links" 2>/dev/null || true)
    BDS_URL=$(printf '%s' "$LINKS" | tr '{}' '\n\n' | grep '"serverBedrockLinux"' | sed -n 's/.*"downloadUrl" *: *"\([^"]*\)".*/\1/p' | head -n 1)
    case "$BDS_URL" in
        https://www.minecraft.net/* | https://minecraft.net/*) ;;
        *) BDS_URL="" ;;
    esac
    if [ -z "$BDS_URL" ]; then
        warn "$(m "Adresse du serveur officiel introuvable : structures et règles d'apparition de Basalt (réessayez avec ./update.sh)." "Official server address not found: using Basalt's structures and spawn rules (try again with ./update.sh).")"
    elif ! curl -sSfL --proto '=https' -A "Mozilla/5.0" -o "$TMP/bds.zip" "$BDS_URL"; then
        warn "$(m "Téléchargement du serveur officiel impossible : structures et règles d'apparition de Basalt (réessayez avec ./update.sh)." "Could not download the official server: using Basalt's structures and spawn rules (try again with ./update.sh).")"
    else
        mkdir -p "$TMP/bds"
        EXTRACTED=0
        if command -v unzip >/dev/null 2>&1; then
            unzip -qo "$TMP/bds.zip" 'behavior_packs/vanilla/structures/*' 'behavior_packs/vanilla/__brarchive/spawn_rules.brarchive' 'behavior_packs/vanilla/spawn_rules/*' -d "$TMP/bds" >/dev/null 2>&1 || true
            # (code 11 : un des motifs absent de l'archive, les autres sont extraits)
            [ -d "$TMP/bds/behavior_packs" ] && EXTRACTED=1
        elif command -v python3 >/dev/null 2>&1; then
            python3 - "$TMP/bds.zip" "$TMP/bds" <<'EOF' && EXTRACTED=1
import sys, zipfile, os
z = zipfile.ZipFile(sys.argv[1])
for n in z.namelist():
    keep = n.startswith("behavior_packs/vanilla/structures/") or n == "behavior_packs/vanilla/__brarchive/spawn_rules.brarchive" or (n.startswith("behavior_packs/vanilla/spawn_rules/") and n.endswith(".json"))
    if keep and ".." not in n and not n.endswith("/"):
        z.extract(n, sys.argv[2])
EOF
        fi
        V="$TMP/bds/behavior_packs/vanilla"
        if [ "$EXTRACTED" != 1 ]; then
            warn "$(m "Impossible d'extraire les fichiers officiels (installez unzip : sudo apt install unzip)." "Could not extract the official files (install unzip: sudo apt install unzip).")"
        fi
        if [ "$EXTRACTED" = 1 ] && [ "$WANT_PLANS" = 1 ]; then
            if [ -d "$V/structures" ]; then
                rm -rf ./structures.new
                mv "$V/structures" ./structures.new
                mv ./structures.new ./structures
                ok "$(m "Plans des structures installés ($(find structures -name '*.nbt' | wc -l) fichiers)." "Structure templates installed ($(find structures -name '*.nbt' | wc -l) files).")"
            else
                warn "$(m "Plans des structures introuvables dans le serveur officiel : structures faites à la main." "Structure templates not found in the official server: using hand-made structures.")"
            fi
        fi
        if [ "$EXTRACTED" = 1 ] && [ "$WANT_RULES" = 1 ]; then
            mkdir -p ./spawn_rules
            [ -f "$V/__brarchive/spawn_rules.brarchive" ] && cp "$V/__brarchive/spawn_rules.brarchive" ./spawn_rules/
            [ -d "$V/spawn_rules" ] && cp "$V"/spawn_rules/*.json ./spawn_rules/ 2>/dev/null
            if [ -n "$(ls -A ./spawn_rules 2>/dev/null)" ]; then
                ok "$(m "Règles d'apparition installées ($(ls ./spawn_rules | wc -l) fichier(s))." "Spawn rules installed ($(ls ./spawn_rules | wc -l) file(s)).")"
            else
                rmdir ./spawn_rules
                warn "$(m "Règles d'apparition introuvables dans le serveur officiel : valeurs de Basalt." "Spawn rules not found in the official server: using Basalt's values.")"
            fi
        fi
        rm -rf "$TMP/bds"
        rm -f "$TMP/bds.zip"
    fi
fi

# Données du jeu à jour (dépôt BasaltMCBE/bedrock-data, produit automatiquement à chaque
# version du serveur officiel, stable ou préversion) : pour chaque protocole, les paquets relevés
# auprès du serveur officiel (data/<protocole>/packets/) et les fichiers de données tirés de ces
# paquets (data/<protocole>/ : objets, recettes, palette des blocs…, qui remplacent ceux livrés
# avec Basalt). BASALT_NO_DATA_UPDATE=1 pour s'en passer.
# (BASALT_DATA_URL : autre adresse, pour les essais)
DATA_URL="${BASALT_DATA_URL:-https://raw.githubusercontent.com/BasaltMCBE/bedrock-data/main}"
if [ -d data ] && [ -z "${BASALT_NO_DATA_UPDATE:-}" ]; then
    INDEX=$(curl -sSfL --proto '=https,file' "$DATA_URL/index.json" 2>/dev/null | tr -d ' \n' || true)
    PAIRS=$(printf '%s' "$INDEX" | sed -n 's/.*"protocols":{\([^}]*\)}.*/\1/p' | tr ',' '\n' | tr -d '"')
    PREVIEWS=$(printf '%s' "$INDEX" | sed -n 's/.*"previews":\[\([^]]*\)\].*/\1/p' | tr ',' ' ' | tr -d '"')
    if [ -z "$PAIRS" ]; then
        warn "$(m "Données du jeu à jour introuvables (bedrock-data) : celles livrées avec Basalt sont gardées." "Up-to-date game data not found (bedrock-data): keeping the data shipped with Basalt.")"
    fi
    LATEST=$(printf '%s' "$INDEX" | sed -n 's/.*"latest":"\([0-9.]*\)".*/\1/p')
    [ -z "$LATEST" ] || say "$(m "Données du jeu : dernière version sur bedrock-data, Minecraft $LATEST." "Game data: latest version on bedrock-data, Minecraft $LATEST.")"
    for PAIR in $PAIRS; do
        PROTO=${PAIR%%:*}; BDSV=${PAIR#*:}
        case "$PROTO$BDSV" in *[!0-9.]*) continue ;; esac
        STAMP="data/$PROTO/bedrock-data.txt"
        # (la seconde marque : les fichiers de données de cette version ont été pris, ou elle n'en a pas)
        if [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$BDSV" ] && [ "$(cat "data/$PROTO/bedrock-data-files.txt" 2>/dev/null)" = "$BDSV" ]; then
            say "$(m "Données du protocole $PROTO déjà à jour (Minecraft $BDSV)." "Data for protocol $PROTO already up to date (Minecraft $BDSV).")"
            continue
        fi
        MANIFEST=$(curl -sSfL --proto '=https,file' "$DATA_URL/versions/$BDSV/manifest.json" 2>/dev/null | tr -d ' \n' || true)
        FILES=$(printf '%s' "$MANIFEST" | sed -n 's/.*"files":\[\([^]]*\)\].*/\1/p' | tr ',' '\n' | tr -d '"')
        [ -n "$FILES" ] || FILES="actor_identifiers.bin biome_definitions.bin crafting_data.bin creative_content.bin item_registry.bin trim_data.bin"
        DFILES=$(printf '%s' "$MANIFEST" | sed -n 's/.*"data_files":\[\([^]]*\)\].*/\1/p' | tr ',' '\n' | tr -d '"')
        mkdir -p "$TMP/packets-$PROTO" "$TMP/files-$PROTO"
        GOT=0
        for F in $FILES; do
            case "$F" in *[!A-Za-z0-9_.-]* | .*) continue ;; esac
            curl -sSfL --proto '=https,file' -o "$TMP/packets-$PROTO/$F" "$DATA_URL/versions/$BDSV/packets/$F" && GOT=$((GOT + 1))
        done
        if [ "$GOT" -gt 0 ] && [ -f "$TMP/packets-$PROTO/item_registry.bin" ]; then
            mkdir -p "data/$PROTO/packets"
            cp "$TMP/packets-$PROTO"/* "data/$PROTO/packets/"
            printf '%s' "$BDSV" > "$STAMP"
            # Préversion : ses données ne remplacent pas celles des versions stables
            case " $PREVIEWS " in
                *" $PROTO "*) : > "data/$PROTO/preview" ;;
                *) rm -f "data/$PROTO/preview" ;;
            esac
            # Fichiers de données : tous ou aucun (palette des blocs et objets vont ensemble)
            DGOT=0; DWANT=0
            if [ -n "$DFILES" ]; then
                for F in $DFILES block_palette.nbt; do
                    case "$F" in *[!A-Za-z0-9_.-]* | .*) continue ;; esac
                    DWANT=$((DWANT + 1))
                    if [ "$F" = block_palette.nbt ]; then U="$DATA_URL/versions/$BDSV/$F"; else U="$DATA_URL/versions/$BDSV/data/$F"; fi
                    curl -sSfL --proto '=https,file' -o "$TMP/files-$PROTO/$F" "$U" && DGOT=$((DGOT + 1))
                done
            fi
            if [ "$DWANT" -gt 0 ] && [ "$DGOT" = "$DWANT" ]; then
                cp "$TMP/files-$PROTO"/* "data/$PROTO/"
                GOT=$((GOT + DGOT))
            fi
            [ "$DWANT" -gt 0 ] && [ "$DGOT" != "$DWANT" ] || printf '%s' "$BDSV" > "data/$PROTO/bedrock-data-files.txt"
            ok "$(m "Données du jeu pour le protocole $PROTO (Minecraft $BDSV) : $GOT fichiers." "Game data for protocol $PROTO (Minecraft $BDSV): $GOT files.")"
        else
            warn "$(m "Données du protocole $PROTO incomplètes sur bedrock-data : celles livrées avec Basalt sont gardées." "Data for protocol $PROTO is incomplete on bedrock-data: keeping the data shipped with Basalt.")"
        fi
        rm -rf "$TMP/packets-$PROTO" "$TMP/files-$PROTO"
    done
fi

# Nouveautés de la version installée (sa section du journal des versions)
if [ -f CHANGELOG.md ]; then
    case "$VERSION" in
        dev-latest) SECTION="Non publié" ;;
        *) SECTION="${VERSION#v}" ;;
    esac
    NOTES=$(awk -v s="$SECTION" 'index($0, "## [" s "]") == 1 { on = 1; next } /^## \[/ { on = 0 } on' CHANGELOG.md | grep -v '^[[:space:]]*$' | head -n 25 || true)
    if [ -n "$NOTES" ]; then
        say "$(m "Nouveautés :" "What's new:")"
        printf '%s\n' "$NOTES"
        say "$(m "(tout le journal : CHANGELOG.md)" "(full changelog, in French: CHANGELOG.md)")"
    fi
fi

# Le choix de langue est gardé pour les mises à jour
printf '%s\n' "$BLANG" > .basalt-lang 2>/dev/null || true
ok "$(m "Basalt $VERSION est prêt." "Basalt $VERSION is ready.")"
say "$(m "Démarrer le serveur :   ./start.sh" "Start the server:   ./start.sh")"
if [ "$OS" = Darwin ]; then say "$(m "(ou double-cliquez sur Basalt.command dans le Finder)" "(or double-click Basalt.command in the Finder)")"; fi
say "$(m "Mettre à jour plus tard : ./update.sh" "Update later:       ./update.sh")"
say "$(m "Ports à ouvrir : 19132/tcp et 19140/udp" "Ports to open: 19132/tcp and 19140/udp")"
