# Installer Basalt

Ce guide explique, pas à pas, comment installer un serveur Basalt sur **Windows**, sur
**Linux** ou sur **macOS**, le démarrer, s'y connecter depuis Minecraft et le mettre à jour.

Il faut le jeu **Minecraft Bedrock** (Windows, mobile, console) en version **1.26.60 ou
plus**. Le serveur, lui, fonctionne sur n'importe quel PC ou serveur récent : 1 Go de
mémoire libre et une connexion Internet suffisent pour commencer.

- [Windows](#windows)
- [Linux](#linux)
- [macOS](#macos)
- [Se connecter au serveur](#se-connecter-au-serveur)
- [Ouvrir le serveur aux joueurs d'Internet](#ouvrir-le-serveur-aux-joueurs-dinternet)
- [Régler le serveur](#régler-le-serveur)
- [Devenir opérateur](#devenir-opérateur)
- [En cas de problème](#en-cas-de-problème)

Quand une version plus récente de Basalt est publiée, la console le signale au démarrage, avec le lien vers ses nouveautés et la commande de mise à jour de votre
système (voir « Mettre à jour » plus bas). `check-updates: false`, section `server` de
`basalt.yml`, arrête cet avertissement.

---

## Windows

### 1. Récupérer Basalt

Sur la page GitHub du projet, cliquez sur **Code**, puis **Download ZIP**. Faites un clic
droit sur le fichier téléchargé, **Extraire tout…**, et choisissez un dossier (par exemple
le Bureau). Vous obtenez un dossier `basalt` qui contient un sous-dossier `windows`.

### 2. Installer

Deux façons, au choix.

**Sans rien compiler (conseillé)** : la dernière version publiée est téléchargée toute
prête. Ouvrez le dossier `basalt\windows`, cliquez dans la barre d'adresse de l'explorateur,
tapez `cmd` puis Entrée. Dans la fenêtre noire qui s'ouvre, tapez :

```
Installer.cmd -Repo BasaltMCBE/basalt
```

**En compilant le code** (plus long, utile pour essayer des changements pas encore
publiés) : double-cliquez simplement sur **`Installer.cmd`**. Rust est installé s'il manque
(avec votre accord), puis Basalt est compilé, ce qui prend plusieurs minutes la première
fois.

Dans les deux cas, l'installateur :

1. installe Basalt dans `%LOCALAPPDATA%\Basalt` (tapez ce nom dans la barre d'adresse de
   l'explorateur pour y aller) ;
2. télécharge `lua54.dll`, nécessaire aux plugins ;
3. télécharge une fois le serveur officiel de Mojang pour en garder les plans des
   structures (villages, manoirs, épaves…), puis jette le reste ; vous acceptez alors le
   [contrat de licence de Minecraft](https://www.minecraft.net/eula) ;
4. ouvre le pare-feu de Windows pour Basalt (Windows vous demande votre accord) ;
5. crée un raccourci **Basalt** sur le Bureau et dans le menu Démarrer.

### 3. Démarrer

Double-cliquez sur le raccourci **Basalt**. Une fenêtre s'ouvre : c'est la console du
serveur. Le serveur est prêt quand elle affiche qu'il écoute sur le port 19132. Pour
l'arrêter proprement, tapez `stop` dans cette fenêtre (le monde est alors enregistré).

Les réglages (`server.properties`, `basalt.yml`), le monde, les plugins et leurs données (`plugin_data`) sont dans
`%LOCALAPPDATA%\Basalt`.

### 4. Mettre à jour

- Installé **sans compiler** : double-cliquez sur `windows\Mettre-a-jour.cmd`. La dernière
  version publiée est téléchargée.
- Installé **en compilant** : remplacez le dossier `basalt` par la nouvelle version du code,
  puis double-cliquez sur `windows\Mettre-a-jour.cmd`.

Arrêtez le serveur avant. Vos réglages, votre monde et vos plugins sont conservés ; la
version précédente reste disponible sous le nom `basalt.exe.bak`.

### Désinstaller

Double-cliquez sur `windows\Desinstaller.cmd`. Vos réglages, votre monde et vos plugins
sont gardés ; pour tout supprimer, lancez-le depuis `cmd` avec `Desinstaller.cmd -Purge`.

---

## Linux

Testé sur Debian 12 et Ubuntu 22.04 ou plus récent (processeur x86_64).

### 1. Installer en une commande

Rien à compiler : la dernière version publiée est téléchargée dans le dossier courant.

```sh
sudo apt install curl unzip
mkdir basalt && cd basalt
curl -sSfL https://raw.githubusercontent.com/BasaltMCBE/basalt/main/get.sh | sh
```

Le script vérifie l'archive (empreinte SHA-256), installe Basalt et Lua (pour les plugins),
puis télécharge une fois le serveur officiel de Mojang pour en garder les plans des
structures ; vous acceptez alors le
[contrat de licence de Minecraft](https://www.minecraft.net/eula). `unzip` sert à extraire
ces plans.

### 2. Démarrer

```sh
./start.sh
```

La console du serveur s'affiche. Tapez `stop` pour l'arrêter proprement (le monde est
alors enregistré). Les réglages (`server.properties`, `basalt.yml`), le monde, les plugins et leurs données (`plugin_data`) sont dans
le dossier `basalt`.

Pour qu'il continue de tourner une fois votre session fermée, utilisez `screen` ou `tmux`,
ou mieux, un service (ci-dessous).

### 3. En faire un service (démarrage automatique)

Pour un serveur permanent, qui redémarre tout seul avec la machine, installez Basalt dans
`/opt/basalt` avec un utilisateur dédié :

```sh
sudo useradd --system --home /opt/basalt --shell /usr/sbin/nologin basalt
sudo mkdir -p /opt/basalt && sudo chown basalt:basalt /opt/basalt
cd /opt/basalt
sudo -u basalt sh -c 'curl -sSfL https://raw.githubusercontent.com/BasaltMCBE/basalt/main/get.sh | sh'
sudo cp /opt/basalt/basalt.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now basalt
```

Commandes utiles :

```sh
sudo systemctl status basalt      # état
journalctl -u basalt -f           # journal en direct
sudo systemctl restart basalt     # redémarrer (après une mise à jour)
sudo systemctl stop basalt        # arrêter
```

### 4. Mettre à jour

```sh
cd basalt                 # ou cd /opt/basalt
./update.sh               # dernière version publiée
./update.sh -v dev        # ou : dernière version de développement
```

Puis redémarrez le serveur (`stop` dans la console et `./start.sh`, ou
`sudo systemctl restart basalt`). Le script affiche les nouveautés de la version
installée. Vos réglages, votre monde, vos listes et vos plugins ne sont jamais touchés.

Avec le service, lancez la mise à jour en tant qu'utilisateur `basalt` :
`sudo -u basalt ./update.sh`.

### Compiler soi-même (facultatif)

Pour essayer un code qui n'est pas encore publié : `./install.sh` depuis le dossier du
code (installe Rust et les outils nécessaires avec apt, puis compile dans `./dist`).

---

## macOS

macOS 11 (Big Sur) ou plus récent, Mac à processeur Apple (M1, M2…) ou Intel : la même
version sert aux deux. Minecraft Bedrock n'existe pas sur Mac ; le Mac sert de serveur, et
les joueurs se connectent depuis leur PC, leur téléphone ou leur console.

> La version macOS est compilée et testée automatiquement par GitHub, mais n'a pas encore
> été essayée sur un vrai Mac avec des joueurs. Signalez ce qui ne marche pas.

### 1. Installer en une commande

Ouvrez le **Terminal** (Applications > Utilitaires), puis :

```sh
mkdir ~/Basalt && cd ~/Basalt
curl -sSfL https://raw.githubusercontent.com/BasaltMCBE/basalt/main/get.sh | sh
```

Comme sous Linux : l'archive est vérifiée, Basalt et Lua (pour les plugins) sont installés,
puis les plans des structures sont pris une fois dans le serveur officiel de Mojang.
`curl`, `tar` et `unzip` sont fournis avec macOS : rien d'autre à installer.

### 2. Démarrer

Double-cliquez sur **`Basalt.command`** dans le dossier `Basalt` (Finder > Aller >
Départ) : le Terminal s'ouvre sur la console du serveur. Ou, dans le Terminal :

```sh
cd ~/Basalt && ./start.sh
```

Tapez `stop` pour l'arrêter proprement.

- **« Voulez-vous que l'application basalt accepte les connexions entrantes ? »** :
  répondez **Autoriser**, sinon les joueurs des autres appareils ne peuvent pas entrer. La
  question peut revenir après une mise à jour.
- **« basalt ne peut pas être ouvert car le développeur ne peut pas être vérifié »** : cela
  n'arrive que si l'archive a été téléchargée par un navigateur au lieu de la commande
  ci-dessus. Dans le Terminal : `xattr -dr com.apple.quarantine ~/Basalt`, puis relancez.
- Un Mac qui se met en veille coupe le serveur : Réglages Système > Écran (ou Batterie) >
  « Empêcher la suspension automatique », ou lancez `caffeinate -i ./start.sh`.

### 3. Démarrage automatique (facultatif)

Pour que le serveur démarre avec votre session, créez le fichier
`~/Library/LaunchAgents/fr.basalt.serveur.plist` (remplacez `VOUS` par votre nom
d'utilisateur, voir `whoami`) :

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>fr.basalt.serveur</string>
  <key>WorkingDirectory</key><string>/Users/VOUS/Basalt</string>
  <key>ProgramArguments</key><array><string>/Users/VOUS/Basalt/basalt</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>StandardOutPath</key><string>/Users/VOUS/Basalt/logs/launchd.log</string>
  <key>StandardErrorPath</key><string>/Users/VOUS/Basalt/logs/launchd.log</string>
</dict>
</plist>
```

Puis :

```sh
launchctl load ~/Library/LaunchAgents/fr.basalt.serveur.plist     # démarre
launchctl unload ~/Library/LaunchAgents/fr.basalt.serveur.plist   # arrête (monde enregistré)
```

Sans console dans ce mode : les commandes passent par le jeu (en opérateur) ou par l'API.

### 4. Mettre à jour

```sh
cd ~/Basalt && ./update.sh
```

Puis redémarrez le serveur. Vos réglages, votre monde, vos listes et vos plugins ne sont
jamais touchés.

### Compiler soi-même (facultatif)

Installez les outils d'Apple (`xcode-select --install`), Rust (<https://rustup.rs>) et, pour
les plugins, Lua avec [Homebrew](https://brew.sh) (`brew install lua`), puis `./install.sh`
depuis le dossier du code : il compile dans `./dist`.

---

## Docker

Le dépôt contient un `Dockerfile`. L'image compile Basalt, puis le lance avec Lua, SQLite et
curl ; tout ce que le serveur écrit (mondes, réglages, plugins, sauvegardes, journaux) est
dans `/srv/basalt`, à garder dans un volume.

Chaque version publiée a aussi son image toute prête, `ghcr.io/basaltmcbe/basalt`
(`:latest` ou `:<version>`), à mettre à la place de `basalt` ci-dessous sans rien compiler.

```sh
docker build -t basalt .
docker run -it --name basalt \
    -p 19132:19132/tcp -p 19140:19140/udp \
    -v basalt-data:/srv/basalt basalt
```

- Les joueurs passent par NetherNet : le jeu reçoit l'adresse de la liaison WebRTC. Dans un
  conteneur, mettez l'adresse publique de la machine dans `network.public-ip` (fichier
  `basalt.yml` du volume), ou lancez le conteneur avec `--network host`.
- `-it` donne la console (`docker attach basalt`, puis Ctrl-P Ctrl-Q pour la quitter sans
  arrêter le serveur). Sans console, utilisez RCON (`rcon.password`) ou l'API de gestion.
- À chaque nouvelle image, les données du jeu (`data/`) sont remplacées ; le reste du volume
  (mondes, réglages, plugins) est gardé.
- Ports facultatifs : `19132/udp` pour Query, `25575/tcp` pour RCON.

## Se connecter au serveur

Dans Minecraft : **Jouer**, onglet **Serveurs**, **Ajouter un serveur** :

| Où est le serveur | Adresse à saisir | Port |
|---|---|---|
| Sur le même PC | `127.0.0.1` | 19132 |
| Sur un autre PC de la maison | l'adresse locale de ce PC (par exemple `192.168.1.20`) | 19132 |
| Ailleurs, par Internet | l'adresse publique du serveur ou son nom de domaine | 19132 |

Il faut être connecté à un compte Microsoft (Xbox) dans le jeu : Basalt vérifie l'identité
des joueurs. Pour trouver l'adresse locale d'un PC : `ipconfig` sous Windows,
`ip addr` sous Linux, `ipconfig getifaddr en0` sous macOS (Wi-Fi ; `en1` selon le Mac).

## Ouvrir le serveur aux joueurs d'Internet

Le serveur doit être joignable sur ces ports :

| Port | Protocole | À quoi il sert |
|---|---|---|
| 19132 | TCP | prise de contact des jeux (et liste des serveurs) |
| 19140 | UDP | liaison des jeux |

- **À la maison, derrière une box** : dans l'interface de votre box, redirigez ces deux
  ports vers le PC du serveur, puis indiquez votre adresse publique dans `basalt.yml`,
  section `network` : `public-ip: "…"` (elle est affichée par des sites comme
  « quel est mon IP »).
- **Sur un serveur loué (VPS)** : ouvrez ces ports dans son pare-feu, par exemple
  `sudo ufw allow 19132/tcp` et `sudo ufw allow 19140/udp`.
- **Sous Windows**, l'installateur a déjà ouvert le pare-feu de Windows pour Basalt.
- **Sous macOS**, acceptez la question du pare-feu au premier démarrage (voir [macOS](#macos)).

## Régler le serveur

Deux fichiers, à côté du programme, créés au premier démarrage avec les valeurs par défaut.
Arrêtez le serveur avant de les modifier, puis redémarrez-le.

| Fichier | Contenu |
|---|---|
| `server.properties` | les réglages principaux, sous les mêmes noms que PocketMine-MP |
| `basalt.yml` | tout le reste, rangé par section : réseau, versions, joueurs, plugins, API, mécaniques du jeu |

Chaque réglage est expliqué dans le fichier lui-même. Les fichiers des versions précédentes
de Basalt (tous les réglages dans `server.properties`, puis `vanilla.properties`) sont
convertis tout seuls au démarrage : les valeurs sont gardées, et les anciens fichiers copiés
à côté en `.old`.

### `server.properties`

| Réglage | Rôle | Par défaut |
|---|---|---|
| `motd` | nom affiché dans la liste des serveurs | `Serveur Basalt` |
| `server-ip` | adresse d'écoute (`0.0.0.0` : toutes) | `0.0.0.0` |
| `server-port` | port de connexion (TCP) | `19132` |
| `max-players` | nombre de joueurs en même temps | `20` |
| `gamemode` | mode des nouveaux joueurs : `survival`, `creative`, `adventure`, `spectator` | `survival` |
| `white-list` | `on` : seuls les joueurs de `white-list.txt` (et les opérateurs) entrent ; console : `whitelist on` | `off` |
| `xbox-auth` | `on` : seuls les joueurs connectés à leur compte Xbox entrent, pseudo vérifié | `on` |
| `difficulty` | difficulté : `peaceful`, `easy`, `normal`, `hard` (ou `0` à `3`) ; en jeu ou à la console : `/difficulty hard`, enregistré ici (voir [MONDE.md](MONDE.md#difficulté)) | `normal` |
| `pvp` | `off` : les joueurs ne peuvent pas se blesser entre eux | `on` |
| `level-name` | monde principal : son dossier est `worlds/<level-name>`, avec les autres mondes (voir [MONDE.md](MONDE.md#où-et-comment-le-monde-est-enregistré)) | `world` |
| `level-type` | terrain d'un **nouveau** monde : `vanilla`, `flat`, `void` (vide, avec une plateforme au point d'apparition) ou `plugin:<nom>` | `vanilla` |
| `level-seed` | graine d'un **nouveau** monde : un nombre ou un texte (vide : au hasard) | vide |
| `view-distance` | distance de vue, en chunks, de 2 à 16 (plus grand = plus de calcul) | `6` |

Les valeurs `on`/`off` peuvent aussi s'écrire `true`/`false`.

### `basalt.yml`

Un fichier YAML : chaque section est un nom suivi de `:`, et ses réglages sont en dessous,
décalés de deux espaces. Les plus utiles :

| Section | Réglage | Rôle | Par défaut |
|---|---|---|---|
| `server` | `sub-motd` | seconde ligne dans la liste des serveurs | `Basalt` |
| `network` | `udp-port` | port UDP de la liaison des jeux | `19140` |
| | `public-ip` | adresse publique, derrière une box | vide |
| | `threads` | fils pour les liaisons des joueurs (`auto`, ou de 1 à 16) | `auto` |
| | `compression` | `false` : moins de calcul, plus de bande passante | `true` |
| | `max-connections-per-ip` | connexions simultanées depuis une même adresse | `5` |
| `versions` | `min-protocol`, `max-protocol` | versions du jeu acceptées (voir [RESEAU.md](RESEAU.md#versions-du-jeu-acceptées)) | `2225`, `auto` |
| `world` | `display-name` | nom du monde affiché en jeu | `Monde` |
| | `tick-distance` | distance de simulation, en chunks (4 à 12) : au-delà, les créatures restent figées | `4` |
| `players` | `movement-check` | refuse les déplacements impossibles | `true` |
| `players` | `fly-check` | ramène au sol un joueur en survie qui tient en l'air sans raison ; tient compte de la lévitation, de la chute lente, des élytres, du saut amélioré, des rebonds (slime, lit), des poussées du serveur et du vol permis par un plugin. Les plugins le savent par `PlayerCheatEvent` (`fly`) | `false` |
| `players` | `wall-check` | replace un joueur qui entre dans un bloc plein ; les plugins le savent par `PlayerCheatEvent` (`wall`) | `false` |
| `proxy` | `enabled` | ce serveur est placé derrière un proxy Basalt (`basalt proxy`) : les joueurs arrivent par une liaison signée, avec leur vraie adresse, et changent de serveur sans écran de chargement. Voir [PROXY.md](PROXY.md) | `false` |
| `proxy` | `bind`, `port` | adresse et port TCP de la liaison avec le proxy (jamais une adresse publique) ; un port différent par serveur d'une même machine | `127.0.0.1`, `19150` |
| `proxy` | `secret-file` | secret partagé avec le proxy (le même fichier partout, à garder secret) | `proxy-secret.key` |
| `proxy` | `only` | les joueurs n'entrent que par le proxy : le serveur n'est pas joignable en direct | `true` |
| `proxy` | `allowed` | adresses du proxy autorisées (vide : toutes ; le secret reste exigé) | `[127.0.0.1]` |
| `players` | `join-at-spawn` | chaque connexion arrive au point d'apparition du monde principal (un lobby), au lieu de l'endroit où le joueur s'était arrêté ; le point se règle avec `/setworldspawn` | `false` |
| `players` | `max-speed` | vitesse au sol acceptée en survie, en blocs par seconde (rapidité, glace, nage et élans donnés par le serveur comptés en plus) | `10` |
| `players` | `knockback`, `knockback-vertical`, `hit-delay` | recul d'un coup entre joueurs (poussée et hauteur) et ticks d'invulnérabilité après un coup (moins pour un PvP en combo) | `0.4`, `0.4`, `10` |
| `players` | `combat-reach` | portée d'un coup entre joueurs, des yeux à la cible, en blocs (le jeu : 3) ; `0` : pas de contrôle | `3.6` |
| `players` | `max-cps` | coups par seconde au plus (autoclic) ; au-delà, les coups ne comptent pas ; `0` : pas de limite | `20` |
| `players` | `combat-angle` | écart au plus entre le regard et la cible, en degrés (killaura) ; `0` : pas de contrôle | `90` |
| | `view-distance`, `max-visible` | jusqu'où et combien d'autres joueurs chacun voit (voir [PERFORMANCES.md](PERFORMANCES.md)) | `4`, `0` |
| | `local-bots` | joueurs simulés admis depuis cette machine (tests de charge) | `false` |
| | `bot-key` | clé qui admet des joueurs simulés venus d'une autre machine (vide : personne) | vide |
| `plugins` | `dir`, `data-dir` | dossier des plugins et de leurs données | `plugins`, `plugin_data` |
| | `sandbox`, `trusted`, `memory-mb` | protection des plugins (voir [PLUGINS.md](PLUGINS.md#sécurité--un-plugin-na-que-ce-que-le-serveur-lui-donne)) | `true`, `[]`, `64` |
| | `http`, `http-hosts` | requêtes HTTP des plugins (`server.http`) ; adresses de cette machine ou du réseau local permises aux plugins protégés (`[127.0.0.1:8080]`) | `true`, `[]` |
| `api` | `port`, `bind` | API de gestion à distance ; port `0` : éteinte (voir [API.md](API.md)) | `0`, `127.0.0.1` |
| `rcon` | `password`, `port`, `bind` | commandes de console à distance (protocole Source RCON, non chiffré) ; mot de passe vide : fermé, 12 caractères au moins | vide, `25575`, `0.0.0.0` |
| `query` | `enabled`, `port` | réponses aux sites de classement (Query, UDP) : nom, joueurs, version ; port `0` : celui du serveur | `false`, `0` |
| `backups` | `interval`, `keep`, `dir` | sauvegardes planifiées des mondes, des données des plugins et des réglages, toutes les N minutes (`0` : jamais ; `backup` à la console en lance une) | `0`, `5`, `backups` |
| `debug` | `packets` | journalise chaque paquet (diagnostic) | `false` |
| `gameplay` | voir ci-dessous | les mécaniques du jeu | tout activé |

Par exemple :

```yaml
network:
  public-ip: "203.0.113.7"
api:
  port: 8765
gameplay:
  hunger: false
```

### Couper des mécaniques du jeu (section `gameplay`)

La section `gameplay` de `basalt.yml` liste les mécaniques du jeu une par une. Tout y vaut
`true` (sauf `keep-inventory`) ; passez une ligne à `false` pour la couper sur tout le
serveur. Un serveur de mini-jeux coupera par exemple la faim, la météo et la pousse des
cultures.

| Clé | Ce qu'elle change |
|---|---|
| `spawn-animals`, `spawn-monsters` | `false` : pas d'animaux ; pas de monstres (monde paisible) |
| `mob-griefing` | `false` : les explosions blessent sans casser de blocs |
| `fire-spreads`, `weather-cycle` | `false` : le feu ne gagne plus de terrain ; la pluie et l'orage ne viennent plus d'eux-mêmes (`/weather` les commande toujours) |
| `keep-inventory` | `true` : on garde son inventaire à la mort |
| `hunger`, `natural-regeneration` | la faim ; la vie qui remonte seule |
| `fall-damage`, `fire-damage`, `drowning` | les dégâts de chute, du feu et de la lave, la noyade |
| `critical-hits`, `shields` | les coups critiques (en retombant d'un saut), le bouclier qui pare quand on s'accroupit |
| `melting` | la glace et la couche de neige qui fondent près d'une lumière vive |
| `block-damage` | les piqûres du cactus et des buissons de baies, la brûlure du bloc de magma, l'étouffement dans un bloc |
| `daylight-burn`, `lightning`, `snow-and-ice` | les morts-vivants qui brûlent au soleil, la foudre, la neige et la glace sous la pluie |
| `crop-growth`, `tree-growth`, `grass-spread`, `leaf-decay`, `bone-meal` | la pousse des cultures et des arbres, l'herbe qui s'étend, les feuilles qui tombent, la poudre d'os |
| `liquid-flow`, `tnt`, `redstone` | l'eau et la lave qui coulent, la TNT, la redstone (et les entonnoirs) |
| `fishing`, `boats`, `double-chests`, `trading`, `sleeping` | la pêche, les bateaux, les grands coffres, les échanges, le sommeil |
| `mob-drops`, `block-drops`, `experience`, `durability` | le butin des créatures et des blocs, l'expérience, l'usure des objets |
| `enchant-rules` | les refus de `/enchant` (objet inadapté, enchantements qui s'excluent) |
| `village-animals` | les animaux dans les enclos des villages |
| `patrols`, `raids` | les patrouilles de pillards, les raids sur les villages |
| `command-blocks`, `command-block-output` | les blocs de commande exécutent leur commande ; les opérateurs voient leurs réponses dans le chat |

Les coups entre joueurs se règlent avec `pvp` dans `server.properties`. Pour une règle au cas
par cas (pas de chute dans une zone, un message de mort maison), un plugin fait mieux : voir
[Dégâts et messages de mort](PLUGINS.md#dégâts-et-messages-de-mort).

## Devenir opérateur

Les opérateurs peuvent utiliser toutes les commandes en jeu (`/gamemode`, `/tp`,
`/locate`…) et écrire en couleur dans le chat. Dans la console du serveur, tapez :

```
op VotrePseudo
```

## En cas de problème

- **Le serveur n'apparaît pas ou la connexion échoue** : vérifiez les ports ci-dessus, et
  que le jeu est en version 1.26.60 ou plus. Le journal de la console dit souvent pourquoi
  un joueur est refusé.
- **« Structures : plans officiels… illisibles » ou structures simplifiées** : les plans de
  Mojang n'ont pas pu être téléchargés (pas d'Internet, `unzip` absent sous Linux).
  Relancez la mise à jour ; en attendant, Basalt utilise ses structures faites à la main.
- **Les plugins ne se chargent pas** : Lua 5.4 est absent. Sous Linux :
  `sudo apt install liblua5.4-0` ; sous macOS : relancez `./update.sh` (Lua est livré avec
  Basalt) ou `brew install lua` ; sous Windows, relancez l'installateur.
- **Le serveur saccade** : en jeu, `/timings on`, jouez quelques minutes, puis
  `/timings report` ; le rapport (dossier `timings`) montre ce qui prend du temps.

Pour aller plus loin : écrire un plugin, voir [DEBUTER.md](DEBUTER.md) puis
[PLUGINS.md](PLUGINS.md).
