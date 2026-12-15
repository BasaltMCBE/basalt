# Basalt - installateur et outil de mise a jour pour Windows.
#
# Double-cliquez sur Installer.cmd, Mettre-a-jour.cmd ou Desinstaller.cmd,
# ou lancez ce script a la main :
#
#   powershell -ExecutionPolicy Bypass -File basalt-setup.ps1 -Action Install
#   powershell -ExecutionPolicy Bypass -File basalt-setup.ps1 -Action Update
#   powershell -ExecutionPolicy Bypass -File basalt-setup.ps1 -Action Uninstall [-Purge]
#
# Langue des messages : -Lang fr ou -Lang en (sinon demandee une fois ; anglais par defaut).
#
# Deux sources possibles pour le serveur :
#   - le code source de ce dossier (par defaut) : il est compile sur place ;
#   - un depot GitHub qui publie des versions : -Repo proprietaire/depot
#
# Vos fichiers (server.properties, basalt.yml, plugins et leurs donnees) ne sont jamais ecrases.
# (Messages sans accents : Windows PowerShell 5 lit mal l'UTF-8 sans BOM.)

param(
    [ValidateSet('Install', 'Update', 'Uninstall')]
    [string]$Action = 'Install',
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Basalt'),
    [string]$Repo = '',
    [switch]$Purge,
    [switch]$NoFirewall,
    [switch]$NoShortcut,
    [switch]$Yes,
    # Langue des messages : fr ou en (par defaut : demandee, anglais sinon)
    [string]$Lang = ''
)

$ErrorActionPreference = 'Stop'
# Outils et bibliotheques compilees, gardes d'une mise a jour a l'autre
$CacheDir = Join-Path $env:LOCALAPPDATA 'Basalt-build'
# Affichage en UTF-8, pour que les accents (les notres et ceux de winget) soient lisibles
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
} catch {}
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$SourceDir   = Split-Path -Parent $PSScriptRoot
$StateFile   = Join-Path $InstallDir 'install.json'
$ExePath     = Join-Path $InstallDir 'basalt.exe'
$RuleName    = 'Basalt (serveur Minecraft)'
# Archives LuaBinaries contenant lua54.dll (64 bits), essayees dans l'ordre
# Lua 5.4.8 (LuaBinaries) : chaque archive avec son empreinte SHA-256, vérifiée avant
# d'en tirer lua54.dll (cette bibliothèque s'exécute dans le serveur). Empreintes relevées
# le 15/12/2026 et comparées aux sommes MD5 publiées par SourceForge.
$LuaUrls     = @(
    @{ Url = 'https://sourceforge.net/projects/luabinaries/files/5.4.8/Tools%20Executables/lua-5.4.8_Win64_bin.zip/download';
       Sha256 = '20321e893509e575d2454dd7bbf05342c1f3cb1b3788c0ec5a55ae4279dde169' },
    @{ Url = 'https://sourceforge.net/projects/luabinaries/files/5.4.8/Windows%20Libraries/Dynamic/lua-5.4.8_Win64_dllw6_lib.zip/download';
       Sha256 = '45506b8fcb83fa3aec17e343a56d415ea22d02319dc38350a4743cd5be3573a1' }
)
$RustupUrl   = 'https://win.rustup.rs/x86_64'

# Affichage en couleur : l'étiquette en cyan, les réussites en vert, les avertissements en
# jaune, les erreurs en rouge.
# Langue des messages : -Lang fr ou -Lang en ; sinon la variable BASALT_LANG, sinon le choix
# garde d'une fois sur l'autre, sinon une question. Par defaut : l'anglais.
$LangFile = Join-Path $InstallDir '.basalt-lang'
function Resolve-Lang {
    $choice = $Lang
    if (-not $choice) { $choice = $env:BASALT_LANG }
    if (-not $choice -and (Test-Path $LangFile)) {
        try { $choice = ("" + (Get-Content $LangFile -TotalCount 1)).Trim() } catch { $choice = '' }
    }
    if (-not $choice -and -not $Yes) {
        Write-Host "[Basalt] " -ForegroundColor Cyan -NoNewline
        Write-Host "Language / Langue : [1] English  [2] Francais  (1) " -ForegroundColor Magenta -NoNewline
        $answer = Read-Host
        if ($answer -match '^\s*(2|f)') { $choice = 'fr' } else { $choice = 'en' }
    }
    if ($choice -match '^fr') { return 'fr' }
    return 'en'
}
function Save-Lang {
    try { if (Test-Path $InstallDir) { Set-Content -Path $LangFile -Value $script:UiLang -Encoding ASCII } } catch { }
}

# Les messages sont ecrits en francais dans ce script ; en anglais, chacun est retrouve dans
# cette table (les parties variables notees {0}, {1}...) et remplace. Un message absent de
# la table, ou une erreur ici, laisse simplement le texte francais.
$Translations = @(
    @('Le serveur est en cours d''exécution.', 'The server is running.'),
    @('L''arrêter maintenant ?', 'Stop it now?'),
    @('Arrêtez le serveur (commande stop) puis relancez.', 'Stop the server (stop command), then run this again.'),
    @('Rust (le compilateur) n''est pas installé.', 'Rust (the compiler) is not installed.'),
    @('Le telecharger et l''installer depuis rustup.rs (environ 300 Mo) ?', 'Download and install it from rustup.rs (about 300 MB)?'),
    @('Rust est nécessaire pour compiler le serveur.', 'Rust is required to build the server.'),
    @('Téléchargement de rustup...', 'Downloading rustup...'),
    @('L''installation de Rust a échoué.', 'Rust installation failed.'),
    @('Installation des outils MinGW (environ 250 Mo, une seule fois)...', 'Installing the MinGW tools (about 250 MB, once only)...'),
    @('dlltool.exe est introuvable : NetherNet ne pourra pas être compilé.', 'dlltool.exe was not found: NetherNet cannot be built.'),
    @('Installez-le avec : winget install BrechtSanders.WinLibs.POSIX.UCRT', 'Install it with: winget install BrechtSanders.WinLibs.POSIX.UCRT'),
    @('Code source introuvable dans {0}. Utilisez -Repo propriétaire/dépôt.', 'Source code not found in {0}. Use -Repo owner/repository.'),
    @('cargo reste introuvable après l''installation de Rust. Rouvrez une fenêtre et relancez.', 'cargo is still not found after installing Rust. Open a new window and run this again.'),
    @('Compilation du serveur (quelques minutes la première fois, bien plus rapide ensuite)...', 'Building the server (a few minutes the first time, much faster afterwards)...'),
    @('La compilation avec NetherNet (liaison WebRTC) a échoué.', 'Building with NetherNet (WebRTC link) failed.'),
    @('Les erreurs sont enregistrées dans : {0}', 'The errors are saved in: {0}'),
    @('Nouvel essai sans NetherNet pour garder un serveur utilisable...', 'Trying again without NetherNet to keep a usable server...'),
    @('Serveur compilé SANS NetherNet : les jeux 1.26.60 et plus ne pourront pas entrer.', 'Server built WITHOUT NetherNet: games 1.26.60 and later will not be able to join.'),
    @('Envoyez le fichier {0} pour faire corriger le problème.', 'Send the file {0} to get the problem fixed.'),
    @('Si l''erreur mentionne "link.exe", installez la variante gnu de Rust :', 'If the error mentions "link.exe", install the gnu flavour of Rust:'),
    @('La compilation a échoué.', 'The build failed.'),
    @('Impossible de lire les versions de {0} : {1}', 'Cannot read the releases of {0}: {1}'),
    @('La version {0} ne contient pas d''archive Windows (*windows*.zip).', 'Release {0} has no Windows archive (*windows*.zip).'),
    @('basalt.exe est absent de l''archive téléchargée.', 'basalt.exe is missing from the downloaded archive.'),
    @('Téléchargement de Lua 5.4 (nécessaire aux plugins)...', 'Downloading Lua 5.4 (required for plugins)...'),
    @('Téléchargement de {0}...', 'Downloading {0}...'),
    @('Lua installé : les plugins sont actifs.', 'Lua installed: plugins are enabled.'),
    @('Lua n''a pas pu être téléchargé ({0}).', 'Lua could not be downloaded ({0}).'),
    @('Le serveur fonctionne, mais sans plugins. Pour les activer, placez lua54.dll (64 bits) dans :', 'The server works, but without plugins. To enable them, put lua54.dll (64-bit) in:'),
    @('Plans des structures et règles d''apparition officiels : téléchargement du serveur de Mojang (une seule fois).', 'Official structure plans and spawn rules: downloading Mojang''s server (once only).'),
    @('En le téléchargeant, vous acceptez le CLUF de Minecraft : https://www.minecraft.net/eula', 'By downloading it, you accept the Minecraft EULA: https://www.minecraft.net/eula'),
    @('Plans des structures installés ({0} fichiers).', 'Structure plans installed ({0} files).'),
    @('Règles d''apparition installées ({0} fichier(s)).', 'Spawn rules installed ({0} file(s)).'),
    @('Règles d''apparition introuvables dans le serveur officiel : valeurs de Basalt.', 'Spawn rules not found in the official server: using Basalt''s values.'),
    @('Fichiers officiels non installés ({0}) : structures et règles d''apparition de Basalt.', 'Official files not installed ({0}): using Basalt''s structures and spawn rules.'),
    @('Ouverture du pare-feu pour le serveur (Windows va demander votre accord)...', 'Opening the firewall for the server (Windows will ask for your approval)...'),
    @('Pare-feu non modifié. Au premier lancement, autorisez basalt.exe quand Windows le demande.', 'Firewall unchanged. On first start, allow basalt.exe when Windows asks.'),
    @('La règle de pare-feu ''{0}'' n''a pas été supprimée.', 'The firewall rule ''{0}'' was not removed.'),
    @('Données du jeu à jour introuvables (bedrock-data) : celles livrées avec Basalt sont gardées.', 'Up-to-date game data not found (bedrock-data): keeping the data shipped with Basalt.'),
    @('Données du jeu : dernière version sur bedrock-data, Minecraft {0}.', 'Game data: latest version on bedrock-data, Minecraft {0}.'),
    @('Données du protocole {0} déjà à jour (Minecraft {1}).', 'Data for protocol {0} already up to date (Minecraft {1}).'),
    @('Données du jeu pour le protocole {0} (Minecraft {1}) : {2} fichiers.', 'Game data for protocol {0} (Minecraft {1}): {2} files.'),
    @('Données du protocole {0} incomplètes sur bedrock-data : celles livrées avec Basalt sont gardées.', 'Data for protocol {0} is incomplete on bedrock-data: keeping the data shipped with Basalt.'),
    @('Installation dans {0}', 'Installing into {0}'),
    @('Basalt {0} est installé.', 'Basalt {0} is installed.'),
    @('Démarrage : raccourci "Basalt" sur le Bureau.', 'To start: the "Basalt" shortcut on the Desktop.'),
    @('Dans Minecraft : Jouer > Serveurs > Ajouter un serveur, adresse 127.0.0.1, port 19132.', 'In Minecraft: Play > Servers > Add Server, address 127.0.0.1, port 19132.'),
    @('Basalt n''est pas encore installé : installation.', 'Basalt is not installed yet: installing.'),
    @('Déjà à jour ({0}).', 'Already up to date ({0}).'),
    @('Mise à jour : {0} -> {1}', 'Updating: {0} -> {1}'),
    @('Mise à jour depuis le code source de {0}', 'Updating from the source code in {0}'),
    @('Basalt est à jour ({0}). La version précédente est gardée dans basalt.exe.bak.', 'Basalt is up to date ({0}). The previous version is kept as basalt.exe.bak.'),
    @('Le serveur installé est en {0}, pas en {1} : il est remplacé.', 'The installed server is {0}, not {1}: replacing it.'),
    @('Code source récupéré avec git (dernière version du dossier).', 'Source code fetched with git (latest version of the folder).'),
    @('git n''a pas pu mettre à jour le code source de {0} : il est compilé tel quel.', 'git could not update the source code in {0}: building it as is.'),
    @('Le code source de {0} est en {1}, plus ancien que la dernière version publiée ({2}).', 'The source code in {0} is {1}, older than the latest release ({2}).'),
    @('Installer plutôt la version publiée {0} (recommandé) ?', 'Install the published release {0} instead (recommended)?'),
    @('Serveur installé : {0}', 'Installed server: {0}'),
    @('Lancez-le avec le raccourci "Basalt" ou {0} : un autre basalt.exe ailleurs ne change pas.', 'Start it with the "Basalt" shortcut or {0}: another basalt.exe elsewhere is not changed.'),
    @('server.properties, basalt.yml et vos plugins n''ont pas été modifiés.', 'server.properties, basalt.yml and your plugins were not changed.'),
    @('Basalt n''est pas installé.', 'Basalt is not installed.'),
    @('Supprimer aussi les réglages, le monde et les plugins de {0} ?', 'Also delete the settings, the world and the plugins in {0}?'),
    @('Basalt et ses données ont été supprimés.', 'Basalt and its data have been deleted.'),
    @('Basalt est désinstallé. Vos réglages et plugins restent dans {0}', 'Basalt is uninstalled. Your settings and plugins remain in {0}'),
    @('(ajoutez -Purge pour tout supprimer).', '(add -Purge to delete everything).')
)
function Tr($text) {
    if ($script:UiLang -ne 'en') { return $text }
    try {
        foreach ($pair in $Translations) {
            $pattern = '^' + ([regex]::Escape($pair[0]) -replace '\\\{(\d)\}', '(?<g$1>.*?)') + '$'
            $found = [regex]::Match([string]$text, $pattern)
            if ($found.Success) {
                $out = $pair[1]
                for ($i = 0; $i -lt 6; $i++) {
                    $group = $found.Groups["g$i"]
                    if ($group.Success) { $out = $out.Replace("{$i}", $group.Value) }
                }
                return $out
            }
        }
    } catch { }
    return $text
}

function Tag { Write-Host "[Basalt] " -ForegroundColor Cyan -NoNewline }
function Say($text) {
    Tag
    # (la couleur se decide sur le texte francais, puis le message est traduit)
    $good = $text -match 'terminée?|installée?s?\b|à jour|réussie?|prêt|créée?s?\b|ajoutée?s?\b|supprimée?s?\b|désinstallée?'
    $bad = $text -match "pas |n'|impossible|échou|introuvable|absent|manqu"
    $shown = Tr $text
    if ($good -and -not $bad) {
        Write-Host $shown -ForegroundColor Green
    } else {
        Write-Host $shown
    }
}
function Step($text) { Write-Host ""; Tag; Write-Host (Tr $text) -ForegroundColor White }
function Warn($text) { Tag; Write-Host (Tr $text) -ForegroundColor Yellow }
function Fail($text) {
    Tag
    $label = if ($script:UiLang -eq 'en') { 'ERROR: ' } else { 'ERREUR : ' }
    Write-Host ($label + (Tr $text)) -ForegroundColor Red
    exit 1
}

function Confirm-Step($question) {
    if ($Yes) { return $true }
    Tag
    $keys = if ($script:UiLang -eq 'en') { '(y/n)' } else { '(o/n)' }
    Write-Host ((Tr $question) + " $keys ") -ForegroundColor Magenta -NoNewline
    $answer = Read-Host
    return ($answer -match '^[oOyY]')
}

$script:UiLang = Resolve-Lang

function Get-State {
    if (Test-Path $StateFile) {
        try { return Get-Content $StateFile -Raw | ConvertFrom-Json } catch { }
    }
    return $null
}

function Save-State($version, $source) {
    $state = [ordered]@{
        version   = $version
        source    = $source
        repo      = $Repo
        updated   = (Get-Date).ToString('s')
    }
    $state | ConvertTo-Json | Set-Content -Path $StateFile -Encoding ASCII
}

function Stop-Server {
    $procs = Get-Process -Name 'basalt' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ($_.Path -ieq $ExePath) }
    if (-not $procs) { return }
    Warn 'Le serveur est en cours d''exécution.'
    if (-not (Confirm-Step 'L''arrêter maintenant ?')) { Fail 'Arrêtez le serveur (commande stop) puis relancez.' }
    $procs | Stop-Process -Force
    Start-Sleep -Seconds 1
}

# --- Source 1 : compilation du code de ce dossier ---------------------------

function Find-Cargo {
    $cmd = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $local = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path $local) { return $local }
    return $null
}

function Install-Rust {
    Say 'Rust (le compilateur) n''est pas installé.'
    if (-not (Confirm-Step 'Le telecharger et l''installer depuis rustup.rs (environ 300 Mo) ?')) {
        Fail 'Rust est nécessaire pour compiler le serveur.'
    }
    $init = Join-Path $env:TEMP 'rustup-init.exe'
    Say 'Téléchargement de rustup...'
    Invoke-WebRequest -Uri $RustupUrl -OutFile $init -UseBasicParsing
    # La variante "gnu" fournit son propre editeur de liens : pas besoin de Visual Studio.
    & $init -y --profile minimal --default-host x86_64-pc-windows-gnu | Out-Host
    if ($LASTEXITCODE -ne 0) { Fail 'L''installation de Rust a échoué.' }
    Remove-Item $init -ErrorAction SilentlyContinue
}

function Get-SourceVersion {
    $toml = Join-Path $SourceDir 'Cargo.toml'
    $line = Select-String -Path $toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1
    if ($line) { return $line.Matches[0].Groups[1].Value }
    return 'inconnue'
}

# Les bibliotheques de NetherNet ont besoin de dlltool.exe (outils MinGW), absent de Rust seul.
function Find-Dlltool {
    $cmd = Get-Command dlltool.exe -ErrorAction SilentlyContinue
    if ($cmd) { return (Split-Path $cmd.Source) }
    $roots = @(
        (Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'),
        'C:\msys64\ucrt64\bin', 'C:\msys64\mingw64\bin', 'C:\mingw64\bin', 'C:\w64devkit\bin'
    )
    foreach ($r in $roots) {
        if (-not (Test-Path $r)) { continue }
        $hit = Get-ChildItem -Path $r -Filter dlltool.exe -Recurse -ErrorAction SilentlyContinue |
            Where-Object { Test-Path (Join-Path $_.DirectoryName 'as.exe') } | Select-Object -First 1
        if ($hit) { return $hit.DirectoryName }
    }
    return $null
}

# Variante legere : llvm-ar (composant llvm-tools de Rust, ~30 Mo) se comporte comme
# dlltool quand il porte ce nom. Evite de telecharger tout MinGW (~250 Mo).
function Get-LlvmDlltool {
    $rustup = Get-Command rustup -ErrorAction SilentlyContinue
    if (-not $rustup) {
        $local = Join-Path $env:USERPROFILE '.cargo\bin\rustup.exe'
        if (Test-Path $local) { $rustup = $local } else { return $null }
    } else { $rustup = $rustup.Source }
    $old = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $rustup component add llvm-tools 2>&1 | Out-Null
    $ErrorActionPreference = $old
    $root = Join-Path $env:USERPROFILE '.rustup\toolchains'
    if ($env:RUSTUP_HOME) { $root = Join-Path $env:RUSTUP_HOME 'toolchains' }
    $ar = Get-ChildItem -Path $root -Filter llvm-ar.exe -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $ar) { return $null }
    $dir = Join-Path $CacheDir 'tools'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    Copy-Item $ar.FullName (Join-Path $dir 'dlltool.exe') -Force
    return $dir
}

function Install-WinLibs {
    $winget = Get-Command winget -ErrorAction SilentlyContinue
    if (-not $winget) { return $null }
    Say 'Installation des outils MinGW (environ 250 Mo, une seule fois)...'
    & winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e --source winget --accept-source-agreements --accept-package-agreements | Out-Host
    return (Find-Dlltool)
}

function Use-Dlltool($dir) {
    $kept = ($env:Path -split ';') | Where-Object { $_ -and ($_ -ne (Join-Path $CacheDir 'tools')) }
    $env:Path = (@($dir) + $kept) -join ';'
}

# Renvoie 'mingw', 'llvm' ou $null
function Ensure-Dlltool {
    $dir = Find-Dlltool
    if ($dir) { Use-Dlltool $dir; return 'mingw' }
    $dir = Get-LlvmDlltool
    if ($dir) { Use-Dlltool $dir; return 'llvm' }
    $dir = Install-WinLibs
    if ($dir) { Use-Dlltool $dir; return 'mingw' }
    Warn 'dlltool.exe est introuvable : NetherNet ne pourra pas être compilé.'
    Warn 'Installez-le avec : winget install BrechtSanders.WinLibs.POSIX.UCRT'
    return $null
}

# Renvoie un dossier contenant basalt.exe et plugins\
function Build-FromSource {
    if (-not (Test-Path (Join-Path $SourceDir 'Cargo.toml'))) {
        Fail "Code source introuvable dans $SourceDir. Utilisez -Repo propriétaire/dépôt."
    }
    $cargo = Find-Cargo
    if (-not $cargo) {
        Install-Rust
        $cargo = Find-Cargo
        if (-not $cargo) { Fail 'cargo reste introuvable après l''installation de Rust. Rouvrez une fenêtre et relancez.' }
    }
    $tool = Ensure-Dlltool
    Say 'Compilation du serveur (quelques minutes la première fois, bien plus rapide ensuite)...'
    $manifest = Join-Path $SourceDir 'Cargo.toml'
    $buildLog = Join-Path $SourceDir 'build-errors.txt'
    # Dossier de compilation fixe : les bibliotheques deja compilees sont reutilisees
    # d'une mise a jour a l'autre, meme si l'archive est dezippee ailleurs.
    $env:CARGO_TARGET_DIR = Join-Path $CacheDir 'target'
    # cargo ecrit sa progression sur la sortie d'erreur : ne pas la traiter comme un echec
    $oldPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $cargo build --release --manifest-path $manifest 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $buildLog | Out-Host
    $code = $LASTEXITCODE
    if ($code -ne 0 -and $tool -eq 'llvm') {
        # La variante legere n'a pas suffi : on passe aux outils MinGW complets
        $dir = Install-WinLibs
        if ($dir) {
            Use-Dlltool $dir
            & $cargo build --release --manifest-path $manifest 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $buildLog | Out-Host
            $code = $LASTEXITCODE
        }
    }
    if ($code -ne 0) {
        Warn 'La compilation avec NetherNet (liaison WebRTC) a échoué.'
        Warn "Les erreurs sont enregistrées dans : $buildLog"
        Warn 'Nouvel essai sans NetherNet pour garder un serveur utilisable...'
        & $cargo build --release --no-default-features --manifest-path $manifest 2>&1 | ForEach-Object { "$_" } | Out-Host
        $code = $LASTEXITCODE
        if ($code -eq 0) {
            Warn 'Serveur compilé SANS NetherNet : les jeux 1.26.60 et plus ne pourront pas entrer.'
            Warn "Envoyez le fichier $buildLog pour faire corriger le problème."
        }
    } else {
        Remove-Item $buildLog -ErrorAction SilentlyContinue
    }
    $ErrorActionPreference = $oldPref
    if ($code -ne 0) {
        Warn 'Si l''erreur mentionne "link.exe", installez la variante gnu de Rust :'
        Warn '    rustup default stable-x86_64-pc-windows-gnu'
        Fail 'La compilation a échoué.'
    }
    $stage = Join-Path $env:TEMP ('basalt-stage-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path (Join-Path $stage 'plugins') | Out-Null
    Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\basalt.exe') $stage
    # Plugins fournis sous forme de dossier (Archipel...)
    Get-ChildItem -Path (Join-Path $SourceDir 'plugins') -Directory -ErrorAction SilentlyContinue | Where-Object { Test-Path (Join-Path $_.FullName 'plugin.yml') } | ForEach-Object {
        Copy-Item $_.FullName (Join-Path $stage 'plugins') -Recurse -Force
    }
    # Donnees du jeu (objets, blocs) : livrees avec le code source
    $data = Join-Path $SourceDir 'data'
    if (Test-Path $data) { Copy-Item $data (Join-Path $stage 'data') -Recurse -Force }
    $dll = Join-Path $PSScriptRoot 'lua54.dll'
    if (Test-Path $dll) { Copy-Item $dll $stage }
    return @{ Folder = $stage; Version = (Get-SourceVersion); Source = 'source' }
}

# --- Source 2 : derniere version publiee sur GitHub -------------------------

function Get-LatestRelease {
    $api = "https://api.github.com/repos/$Repo/releases/latest"
    try {
        return Invoke-RestMethod -Uri $api -Headers @{ 'User-Agent' = 'basalt-setup' }
    } catch {
        Fail "Impossible de lire les versions de $Repo : $($_.Exception.Message)"
    }
}

function Get-FromGitHub($release) {
    $asset = $release.assets | Where-Object { $_.name -like '*windows*.zip' } | Select-Object -First 1
    if (-not $asset) { Fail "La version $($release.tag_name) ne contient pas d'archive Windows (*windows*.zip)." }
    $zip = Join-Path $env:TEMP $asset.name
    $stage = Join-Path $env:TEMP ('basalt-stage-' + [Guid]::NewGuid().ToString('N'))
    Say "Téléchargement de $($asset.name)..."
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing
    # Empreinte publiée avec l'archive (basalt-windows-x64.zip.sha256) : une archive abîmée
    # ou remplacée en route n'est jamais installée
    $sum = $release.assets | Where-Object { $_.name -eq ($asset.name + '.sha256') } | Select-Object -First 1
    if (-not $sum) {
        Remove-Item $zip -ErrorAction SilentlyContinue
        Fail "La version $($release.tag_name) ne publie pas l'empreinte $($asset.name).sha256 : installation refusée."
    }
    $sumFile = Join-Path $env:TEMP ($asset.name + '.sha256')
    Invoke-WebRequest -Uri $sum.browser_download_url -OutFile $sumFile -UseBasicParsing
    $expected = ((Get-Content $sumFile -Raw).Trim() -split '\s+')[0].ToLower()
    Remove-Item $sumFile -ErrorAction SilentlyContinue
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if (-not $expected -or $expected -ne $actual) {
        Remove-Item $zip -ErrorAction SilentlyContinue
        Fail 'Archive corrompue : empreinte inattendue. Rien n''a été modifié.'
    }
    Expand-Archive -Path $zip -DestinationPath $stage -Force
    Remove-Item $zip -ErrorAction SilentlyContinue
    $exe = Get-ChildItem -Path $stage -Recurse -Filter 'basalt.exe' | Select-Object -First 1
    if (-not $exe) { Fail 'basalt.exe est absent de l''archive téléchargée.' }
    return @{ Folder = $exe.DirectoryName; Version = $release.tag_name; Source = 'github' }
}

# --- Installation des fichiers ----------------------------------------------

function Install-Files($package) {
    New-Item -ItemType Directory -Force -Path (Join-Path $InstallDir 'plugins') | Out-Null
    if (Test-Path $ExePath) {
        Copy-Item $ExePath "$ExePath.bak" -Force   # copie de secours de la version precedente
    }
    Copy-Item (Join-Path $package.Folder 'basalt.exe') $ExePath -Force

    $dll = Join-Path $package.Folder 'lua54.dll'
    if (Test-Path $dll) { Copy-Item $dll (Join-Path $InstallDir 'lua54.dll') -Force }

    # Plugins fournis : ajoutes seulement s'ils n'existent pas deja
    $plugins = Join-Path $package.Folder 'plugins'
    if (Test-Path $plugins) {
        # Plugins fournis (Archipel...) : leur code suit la version du serveur ; leurs donnees
        # sont dans plugin_data\, jamais touche
        Get-ChildItem -Path $plugins -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'plugin.yml') } | ForEach-Object {
            $target = Join-Path $InstallDir ("plugins\" + $_.Name)
            # Code de la version precedente (main.lua et generators\ a la racine, ou src\)
            foreach ($old in 'src', 'resources', 'main.lua', 'generators') {
                $p = Join-Path $target $old
                if (Test-Path $p) { Remove-Item $p -Recurse -Force }
            }
            New-Item -ItemType Directory -Force -Path $target | Out-Null
            Copy-Item (Join-Path $_.FullName '*') $target -Recurse -Force
        }
    }

    # Donnees du jeu : toujours remplacees, elles suivent la version du serveur
    $data = Join-Path $package.Folder 'data'
    if (Test-Path $data) {
        $target = Join-Path $InstallDir 'data'
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        Copy-Item (Join-Path $data '*') $target -Recurse -Force
    }

    $start = "@echo off`r`ntitle Basalt`r`ncd /d `"%~dp0`"`r`nbasalt.exe`r`necho.`r`npause`r`n"
    Set-Content -Path (Join-Path $InstallDir 'Demarrer Basalt.cmd') -Value $start -Encoding ASCII -NoNewline
    Save-State $package.Version $package.Source
}

function Install-Lua {
    $dll = Join-Path $InstallDir 'lua54.dll'
    if (Test-Path $dll) { return }
    Say 'Téléchargement de Lua 5.4 (nécessaire aux plugins)...'
    $lastError = ''
    foreach ($lua in $LuaUrls) {
        $zip = Join-Path $env:TEMP 'basalt-lua.zip'
        $dir = Join-Path $env:TEMP ('basalt-lua-' + [Guid]::NewGuid().ToString('N'))
        try {
            Invoke-WebRequest -Uri $lua.Url -OutFile $zip -UseBasicParsing -UserAgent 'Wget/1.21'
            $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
            if ($hash -ne $lua.Sha256) { throw "empreinte inattendue pour l'archive de Lua ($hash)" }
            Expand-Archive -Path $zip -DestinationPath $dir -Force
            $found = Get-ChildItem -Path $dir -Recurse -Filter 'lua54.dll' | Select-Object -First 1
            if (-not $found) { throw 'lua54.dll absent de l''archive' }
            Copy-Item $found.FullName $dll
            Say 'Lua installé : les plugins sont actifs.'
            return
        } catch {
            $lastError = $_.Exception.Message
        } finally {
            Remove-Item $zip -Force -ErrorAction SilentlyContinue
            Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    Warn "Lua n'a pas pu être téléchargé ($lastError)."
    Warn "Le serveur fonctionne, mais sans plugins. Pour les activer, placez lua54.dll (64 bits) dans :"
    Warn "    $InstallDir"
}

function Install-Structures {
    # Plans officiels des structures (villages, avant-postes, cites antiques, ruines de
    # piste) : pris une seule fois dans le serveur officiel de Mojang, telecharge depuis
    # minecraft.net. Ils ne sont pas publies avec Basalt (ils appartiennent a Mojang).
    # Du meme telechargement : les regles d'apparition des creatures (dossier spawn_rules).
    $target = Join-Path $InstallDir 'structures'
    $rulesDir = Join-Path $InstallDir 'spawn_rules'
    $wantPlans = -not ((Test-Path $target) -or (Test-Path (Join-Path $InstallDir 'structures.zip')) -or $env:BASALT_NO_STRUCTURES)
    $wantRules = -not ((Test-Path $rulesDir) -or $env:BASALT_NO_SPAWN_RULES)
    if (-not $wantPlans -and -not $wantRules) { return }
    Say 'Plans des structures et règles d''apparition officiels : téléchargement du serveur de Mojang (une seule fois).'
    Say 'En le téléchargeant, vous acceptez le CLUF de Minecraft : https://www.minecraft.net/eula'
    $zip = Join-Path $env:TEMP 'basalt-bds.zip'
    try {
        $links = Invoke-RestMethod -Uri 'https://net-secondary.web.minecraft-services.net/api/v1.0/download/links' -UseBasicParsing
        $url = ($links.result.links | Where-Object { $_.downloadType -eq 'serverBedrockWindows' } | Select-Object -First 1).downloadUrl
        if (-not $url -or $url -notmatch '^https://(www\.)?minecraft\.net/') { throw 'adresse du serveur officiel introuvable' }
        Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing -UserAgent 'Mozilla/5.0'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
        $prefix = 'behavior_packs/vanilla/structures/'
        $count = 0
        $rules = 0
        try {
            foreach ($entry in $archive.Entries) {
                $name = $entry.FullName -replace '\\', '/'
                if ($name.EndsWith('/') -or $name.Contains('..')) { continue }
                $dest = $null
                if ($wantPlans -and $name.StartsWith($prefix)) {
                    $dest = Join-Path $target ($name.Substring($prefix.Length) -replace '/', '\')
                    $count++
                } elseif ($wantRules -and ($name -eq 'behavior_packs/vanilla/__brarchive/spawn_rules.brarchive' -or ($name.StartsWith('behavior_packs/vanilla/spawn_rules/') -and $name.EndsWith('.json')))) {
                    $dest = Join-Path $rulesDir ($name.Substring($name.LastIndexOf('/') + 1))
                    $rules++
                }
                if (-not $dest) { continue }
                New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
                [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $true)
            }
        } finally { $archive.Dispose() }
        if ($wantPlans) { Say "Plans des structures installés ($count fichiers)." }
        if ($wantRules) {
            if ($rules -gt 0) { Say "Règles d'apparition installées ($rules fichier(s))." } else { Warn 'Règles d''apparition introuvables dans le serveur officiel : valeurs de Basalt.' }
        }
    } catch {
        Warn "Fichiers officiels non installés ($($_.Exception.Message)) : structures et règles d'apparition de Basalt."
        if ($wantPlans) { Remove-Item $target -Recurse -Force -ErrorAction SilentlyContinue }
        if ($wantRules) { Remove-Item $rulesDir -Recurse -Force -ErrorAction SilentlyContinue }
    } finally {
        Remove-Item $zip -Force -ErrorAction SilentlyContinue
    }
}

function Add-Shortcuts {
    if ($NoShortcut) { return }
    $shell = New-Object -ComObject WScript.Shell
    $targets = @(
        (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Basalt.lnk'),
        (Join-Path ([Environment]::GetFolderPath('Programs')) 'Basalt.lnk')
    )
    foreach ($path in $targets) {
        $link = $shell.CreateShortcut($path)
        $link.TargetPath = Join-Path $InstallDir 'Demarrer Basalt.cmd'
        $link.WorkingDirectory = $InstallDir
        $link.Description = 'Serveur Minecraft Bedrock Basalt'
        $link.Save()
    }
}

function Remove-Shortcuts {
    foreach ($folder in @('Desktop', 'Programs')) {
        $path = Join-Path ([Environment]::GetFolderPath($folder)) 'Basalt.lnk'
        if (Test-Path $path) { Remove-Item $path -Force }
    }
}

# Lance une commande avec les droits administrateur (une fenetre Windows demande l'accord).
function Invoke-Elevated($command) {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    try {
        if ($admin) {
            powershell -NoProfile -EncodedCommand $encoded | Out-Null
        } else {
            Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden `
                -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
        }
        return $true
    } catch {
        return $false
    }
}

function Add-Firewall {
    if ($NoFirewall) { return }
    if ((Get-State) -and (Get-NetFirewallRule -DisplayName $RuleName -ErrorAction SilentlyContinue)) { return }
    Say 'Ouverture du pare-feu pour le serveur (Windows va demander votre accord)...'
    $exe = $ExePath.Replace("'", "''")
    $command = @"
Remove-NetFirewallRule -DisplayName '$RuleName' -ErrorAction SilentlyContinue
New-NetFirewallRule -DisplayName '$RuleName' -Direction Inbound -Action Allow -Protocol UDP -Program '$exe' | Out-Null
New-NetFirewallRule -DisplayName '$RuleName' -Direction Inbound -Action Allow -Protocol TCP -Program '$exe' | Out-Null
CheckNetIsolation.exe LoopbackExempt -a -n=Microsoft.MinecraftUWP_8wekyb3d8bbwe | Out-Null
"@
    if (-not (Invoke-Elevated $command)) {
        Warn 'Pare-feu non modifié. Au premier lancement, autorisez basalt.exe quand Windows le demande.'
    }
}

function Remove-Firewall {
    if (-not (Get-NetFirewallRule -DisplayName $RuleName -ErrorAction SilentlyContinue)) { return }
    if (-not (Invoke-Elevated "Remove-NetFirewallRule -DisplayName '$RuleName'")) {
        Warn "La règle de pare-feu '$RuleName' n'a pas été supprimée."
    }
}

# --- Actions -----------------------------------------------------------------

function Get-Package {
    if ($Repo) {
        return Get-FromGitHub (Get-LatestRelease)
    }
    return Build-FromSource
}
function Install-Data {
    # Donnees du jeu a jour (depot BasaltMCBE/bedrock-data, produit automatiquement a chaque
    # version du serveur officiel, stable ou preversion) : pour chaque protocole, les paquets
    # releves aupres du serveur officiel (data\<protocole>\packets) et les fichiers de donnees
    # tires de ces paquets (data\<protocole> : objets, recettes, palette des blocs...), qui
    # remplacent ceux livres avec Basalt. BASALT_NO_DATA_UPDATE pour s'en passer.
    if ($env:BASALT_NO_DATA_UPDATE) { return }
    $dataDir = Join-Path $InstallDir 'data'
    if (-not (Test-Path $dataDir)) { return }
    $base = 'https://raw.githubusercontent.com/BasaltMCBE/bedrock-data/main'
    try {
        $index = Invoke-RestMethod -Uri "$base/index.json" -UseBasicParsing
    } catch {
        Warn 'Données du jeu à jour introuvables (bedrock-data) : celles livrées avec Basalt sont gardées.'
        return
    }
    Say "Données du jeu : dernière version sur bedrock-data, Minecraft $($index.latest)."
    $previews = @()
    if ($index.previews) { $previews = @($index.previews | ForEach-Object { [string]$_ }) }
    foreach ($p in $index.protocols.PSObject.Properties) {
        $proto = $p.Name; $bds = [string]$p.Value
        if ($proto -notmatch '^[0-9]+$' -or $bds -notmatch '^[0-9.]+$') { continue }
        $stamp = Join-Path $dataDir "$proto\bedrock-data.txt"
        $filesStamp = Join-Path $dataDir "$proto\bedrock-data-files.txt"
        if ((Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -eq $bds) -and (Test-Path $filesStamp) -and ((Get-Content $filesStamp -Raw).Trim() -eq $bds)) {
            Say "Données du protocole $proto déjà à jour (Minecraft $bds)."
            continue
        }
        $files = @('actor_identifiers.bin', 'biome_definitions.bin', 'crafting_data.bin', 'creative_content.bin', 'item_registry.bin', 'trim_data.bin')
        $dataFiles = @()
        try {
            $manifest = Invoke-RestMethod -Uri "$base/versions/$bds/manifest.json" -UseBasicParsing
            if ($manifest.files) { $files = @($manifest.files) }
            if ($manifest.data_files) { $dataFiles = @($manifest.data_files) + @('block_palette.nbt') }
        } catch { }
        $tmp = Join-Path $env:TEMP "basalt-packets-$proto"
        $tmpData = Join-Path $env:TEMP "basalt-files-$proto"
        Remove-Item $tmp, $tmpData -Recurse -Force -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force -Path $tmp, $tmpData | Out-Null
        $got = 0
        foreach ($f in $files) {
            if ($f -notmatch '^[A-Za-z0-9_][A-Za-z0-9_.-]*$') { continue }
            try {
                Invoke-WebRequest -Uri "$base/versions/$bds/packets/$f" -OutFile (Join-Path $tmp $f) -UseBasicParsing
                $got++
            } catch { }
        }
        if ($got -gt 0 -and (Test-Path (Join-Path $tmp 'item_registry.bin'))) {
            $dest = Join-Path $dataDir "$proto\packets"
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            Copy-Item (Join-Path $tmp '*') $dest -Force
            Set-Content -Path $stamp -Value $bds -NoNewline
            # Preversion : ses donnees ne remplacent pas celles des versions stables
            $marker = Join-Path $dataDir "$proto\preview"
            if ($previews -contains $proto) { Set-Content -Path $marker -Value '' -NoNewline } else { Remove-Item $marker -Force -ErrorAction SilentlyContinue }
            # Fichiers de donnees : tous ou aucun (palette des blocs et objets vont ensemble)
            $dGot = 0; $dWant = 0
            foreach ($f in $dataFiles) {
                if ($f -notmatch '^[A-Za-z0-9_][A-Za-z0-9_.-]*$') { continue }
                $dWant++
                $url = if ($f -eq 'block_palette.nbt') { "$base/versions/$bds/$f" } else { "$base/versions/$bds/data/$f" }
                try {
                    Invoke-WebRequest -Uri $url -OutFile (Join-Path $tmpData $f) -UseBasicParsing
                    $dGot++
                } catch { }
            }
            if ($dWant -gt 0 -and $dGot -eq $dWant) {
                Copy-Item (Join-Path $tmpData '*') (Join-Path $dataDir $proto) -Force
                $got += $dGot
            }
            if ($dWant -eq 0 -or $dGot -eq $dWant) { Set-Content -Path $filesStamp -Value $bds -NoNewline }
            Say "Données du jeu pour le protocole $proto (Minecraft $bds) : $got fichiers."
        } else {
            Warn "Données du protocole $proto incomplètes sur bedrock-data : celles livrées avec Basalt sont gardées."
        }
        Remove-Item $tmp, $tmpData -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Do-Install {
    Say "Installation dans $InstallDir"
    Stop-Server
    $package = Get-Package
    Install-Files $package
    Install-Lua
    Install-Structures
    Install-Data
    Add-Firewall
    Add-Shortcuts
    Save-Lang
    Say "Basalt $($package.Version) est installé."
    Say 'Démarrage : raccourci "Basalt" sur le Bureau.'
    Say 'Dans Minecraft : Jouer > Serveurs > Ajouter un serveur, adresse 127.0.0.1, port 19132.'
}

# Version reellement installee : celle que donne basalt.exe --version (« basalt 0.4.3 ... »),
# install.json pouvant ne plus correspondre (basalt.exe remplace a la main, ancien fichier...)
function Get-InstalledVersion {
    if (-not (Test-Path $ExePath)) { return $null }
    try {
        $out = & $ExePath --version 2>$null | Select-Object -First 1
        if ("$out" -match '^basalt\s+(\S+)') { return $Matches[1] }
    } catch { }
    return $null
}

# Numero comparable d'une version (« v0.4.3 », « 0.4.3-dev.abc1234 » -> 0.4.3) ; $null sinon
function ConvertTo-Version($text) {
    if ("$text" -match '(\d+)\.(\d+)\.(\d+)') { return [version]"$($Matches[1]).$($Matches[2]).$($Matches[3])" }
    return $null
}

# Code source a jour avant de le compiler : un dossier clone avec git est mis a jour
# (git pull --ff-only). Sinon, ou si git echoue, le code est compile tel quel.
function Update-SourceDir {
    if (-not (Test-Path (Join-Path $SourceDir '.git'))) { return }
    $git = Get-Command git -ErrorAction SilentlyContinue
    if (-not $git) { return }
    $oldPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $git.Source -C $SourceDir pull --ff-only 2>&1 | ForEach-Object { "$_" } | Out-Host
    $code = $LASTEXITCODE
    $ErrorActionPreference = $oldPref
    if ($code -eq 0) { Say 'Code source récupéré avec git (dernière version du dossier).' }
    else { Warn "git n'a pas pu mettre à jour le code source de $SourceDir : il est compilé tel quel." }
}

function Do-Update {
    $state = Get-State
    if (-not $state) {
        Warn 'Basalt n''est pas encore installé : installation.'
        Do-Install
        return
    }
    if (-not $Repo -and $state.repo) { $script:Repo = $state.repo }

    if (-not $Repo) {
        # Code source plus ancien que la derniere version publiee (dossier jamais mis a jour) :
        # le recompiler redonnerait l'ancien serveur, en disant qu'il est « a jour »
        Update-SourceDir
        $latest = $null
        try {
            $latest = Invoke-RestMethod -Uri 'https://api.github.com/repos/BasaltMCBE/basalt/releases/latest' -Headers @{ 'User-Agent' = 'basalt-setup' }
        } catch { }
        $src = ConvertTo-Version (Get-SourceVersion)
        $pub = if ($latest) { ConvertTo-Version $latest.tag_name } else { $null }
        if ($src -and $pub -and $src -lt $pub) {
            Warn "Le code source de $SourceDir est en $(Get-SourceVersion), plus ancien que la dernière version publiée ($($latest.tag_name))."
            if (Confirm-Step "Installer plutôt la version publiée $($latest.tag_name) (recommandé) ?") {
                $script:Repo = 'BasaltMCBE/basalt'
            }
        }
    }

    if ($Repo) {
        $release = Get-LatestRelease
        # (comparee au serveur vraiment installe, pas seulement a install.json)
        $installed = Get-InstalledVersion
        $wanted = ConvertTo-Version $release.tag_name
        $have = ConvertTo-Version $installed
        if ($release.tag_name -eq $state.version -and $have -and $have -eq $wanted) {
            Say "Déjà à jour ($($state.version))."
            Say "Serveur installé : $ExePath"
            return
        }
        if ($installed -and $have -ne $wanted -and $release.tag_name -eq $state.version) {
            Warn "Le serveur installé est en $installed, pas en $($release.tag_name) : il est remplacé."
        }
        Say "Mise à jour : $(if ($installed) { $installed } else { $state.version }) -> $($release.tag_name)"
        Stop-Server
        $package = Get-FromGitHub $release
    } else {
        Say "Mise à jour depuis le code source de $SourceDir"
        $package = Build-FromSource
        Stop-Server
    }
    Install-Files $package
    Install-Lua
    Install-Structures
    Install-Data
    Add-Firewall
    Save-Lang
    $now = Get-InstalledVersion
    Say "Basalt est à jour ($(if ($now) { $now } else { $package.Version })). La version précédente est gardée dans basalt.exe.bak."
    Say "Serveur installé : $ExePath"
    Say "Lancez-le avec le raccourci `"Basalt`" ou $(Join-Path $InstallDir 'Demarrer Basalt.cmd') : un autre basalt.exe ailleurs ne change pas."
    Say 'server.properties, basalt.yml et vos plugins n''ont pas été modifiés.'
}

function Do-Uninstall {
    if (-not (Test-Path $InstallDir)) { Say 'Basalt n''est pas installé.'; return }
    Stop-Server
    Remove-Shortcuts
    Remove-Firewall
    if ($Purge) {
        if (-not (Confirm-Step "Supprimer aussi les réglages, le monde et les plugins de $InstallDir ?")) { return }
        Remove-Item $InstallDir -Recurse -Force
        Say 'Basalt et ses données ont été supprimés.'
    } else {
        foreach ($name in @('basalt.exe', 'basalt.exe.bak', 'lua54.dll', 'Demarrer Basalt.cmd', 'install.json')) {
            $path = Join-Path $InstallDir $name
            if (Test-Path $path) { Remove-Item $path -Force }
        }
        Say "Basalt est désinstallé. Vos réglages et plugins restent dans $InstallDir"
        Say '(ajoutez -Purge pour tout supprimer).'
    }
}

switch ($Action) {
    'Install'   { Do-Install }
    'Update'    { Do-Update }
    'Uninstall' { Do-Uninstall }
}
