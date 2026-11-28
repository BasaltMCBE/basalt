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
Installer.cmd -Repo ZoumiSurGithub/basalt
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

Les réglages (`server.properties`), le monde et les plugins sont dans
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
curl -sSfL https://raw.githubusercontent.com/ZoumiSurGithub/basalt/main/get.sh | sh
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
alors enregistré). Les réglages (`server.properties`), le monde et les plugins sont dans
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
sudo -u basalt sh -c 'curl -sSfL https://raw.githubusercontent.com/ZoumiSurGithub/basalt/main/get.sh | sh'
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

Pour les Mac à puce Apple (M1 et suivants) comme pour les Mac Intel, macOS 10.13 ou plus
récent : un seul programme sert aux deux.

### 1. Installer en une commande

Ouvrez le **Terminal** (dans *Applications > Utilitaires*), puis tapez :

```sh
mkdir basalt && cd basalt
curl -sSfL https://raw.githubusercontent.com/ZoumiSurGithub/basalt/main/get.sh | sh
```

Rien à compiler ni à installer autour : le script vérifie l'archive (empreinte SHA-256),
installe Basalt avec Lua (pour les plugins), puis télécharge une fois le serveur officiel
de Mojang pour en garder les plans des structures ; vous acceptez alors le
[contrat de licence de Minecraft](https://www.minecraft.net/eula). Le dossier `basalt` est
créé là où se trouve le Terminal (votre dossier personnel, à l'ouverture).

### 2. Démarrer

```sh
./start.sh
```

La console du serveur s'affiche. Tapez `stop` pour l'arrêter proprement (le monde est
alors enregistré). Les réglages (`server.properties`), le monde et les plugins sont dans
le dossier `basalt`.

- Si le pare-feu de macOS est activé, il demande au premier démarrage s'il faut accepter
  les connexions entrantes pour `basalt` : répondez **Autoriser**, sinon les autres
  appareils ne pourront pas se connecter.
- Un Mac qui se met en veille coupe le serveur. Pour l'en empêcher tant que le serveur
  tourne : `caffeinate -i ./start.sh`.

### 3. Mettre à jour

```sh
cd basalt
./update.sh               # dernière version publiée
./update.sh -v dev        # ou : dernière version de développement
```

Puis redémarrez le serveur. Vos réglages, votre monde, vos listes et vos plugins ne sont
jamais touchés.

### Télécharger l'archive à la main (facultatif)

L'archive `basalt-macos.tar.gz` est aussi sur la page des versions. Téléchargée avec un
navigateur, elle est marquée « venue d'Internet » et macOS refuse d'ouvrir le programme,
qui n'est pas signé par un développeur identifié. Une fois l'archive extraite, levez cette
marque depuis le dossier `basalt` :

```sh
xattr -dr com.apple.quarantine .
```

La commande d'installation ci-dessus n'a pas ce problème.

### Compiler soi-même (facultatif)

`./install.sh` depuis le dossier du code compile Basalt dans `./dist`. Il faut les outils
de développement d'Apple (`xcode-select --install`) et Rust
(`curl https://sh.rustup.rs -sSf | sh`) ; Lua 5.4 est installé avec
[Homebrew](https://brew.sh) s'il est présent (`brew install lua@5.4` : le paquet `lua` de
Homebrew est en version 5.5, que Basalt ne prend pas).

---

## Se connecter au serveur

Dans Minecraft : **Jouer**, onglet **Serveurs**, **Ajouter un serveur** :

| Où est le serveur | Adresse à saisir | Port |
|---|---|---|
| Sur le même PC | `127.0.0.1` | 19132 |
| Sur un autre PC de la maison | l'adresse locale de ce PC (par exemple `192.168.1.20`) | 19132 |
| Ailleurs, par Internet | l'adresse publique du serveur ou son nom de domaine | 19132 |

Il faut être connecté à un compte Microsoft (Xbox) dans le jeu : Basalt vérifie l'identité
des joueurs. Pour trouver l'adresse locale d'un PC : `ipconfig` sous Windows,
`ip addr` sous Linux, `ipconfig getifaddr en0` sous macOS.

## Ouvrir le serveur aux joueurs d'Internet

Le serveur doit être joignable sur ces ports :

| Port | Protocole | À quoi il sert |
|---|---|---|
| 19132 | TCP | prise de contact des jeux (et liste des serveurs) |
| 19140 | UDP | liaison des jeux |

- **À la maison, derrière une box** : dans l'interface de votre box, redirigez ces deux
  ports vers le PC du serveur, puis indiquez votre adresse publique dans
  `server.properties` : `public-ip=…` (elle est affichée par des sites comme
  « quel est mon IP »).
- **Sur un serveur loué (VPS)** : ouvrez ces ports dans son pare-feu, par exemple
  `sudo ufw allow 19132/tcp` et `sudo ufw allow 19140/udp`.
- **Sous Windows**, l'installateur a déjà ouvert le pare-feu de Windows pour Basalt.
- **Sous macOS**, autorisez `basalt` quand le pare-feu le demande (voir [macOS](#macos)).

## Régler le serveur

Les réglages sont dans `server.properties`, à côté du programme (créé au premier
démarrage). Arrêtez le serveur avant de le modifier. Les plus utiles :

| Réglage | Rôle |
|---|---|
| `server-name` | nom affiché dans la liste des serveurs |
| `max-players` | nombre de joueurs en même temps |
| `gamemode` | mode des nouveaux joueurs : `Survival`, `Creative`, `Adventure`, `Spectator` |
| `level-type`, `level-seed` | terrain et graine d'un **nouveau** monde |
| `view-distance` | distance de vue, en chunks (plus grand = plus de calcul) |
| `white-list` | `true` : seuls les joueurs de `white-list.txt` peuvent entrer |
| `keep-inventory` | `true` : on garde son inventaire à la mort |
| `spawn-animals` | `false` : pas d'animaux |
| `spawn-monsters` | `false` : pas de monstres qui apparaissent la nuit (monde paisible) |
| `api-port` | port de l'API de gestion à distance ; `0` : éteinte (voir [API.md](API.md)) |
| `api-bind` | adresse écoutée par l'API ; `127.0.0.1` : cette machine seulement |
| `mob-griefing` | `false` : les explosions (creeper…) blessent sans casser de blocs |
| `fire-spreads` | `false` : le feu ne brûle plus les blocs et ne gagne plus de terrain (il blesse toujours) |
| `tick-distance` | Distance de simulation en chunks (4 à 12) : au-delà, les animaux restent figés |
| `public-ip` | adresse publique, derrière une box |

Chaque réglage est expliqué dans le fichier lui-même.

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
  `sudo apt install liblua5.4-0` ; sous macOS : `./update.sh -f` (Lua est livré avec
  Basalt) ou `brew install lua@5.4` ; sous Windows, relancez l'installateur.
- **macOS : « basalt ne peut pas être ouvert »** : l'archive a été téléchargée avec un
  navigateur ; `xattr -dr com.apple.quarantine .` dans le dossier `basalt` (voir
  [macOS](#macos)).
- **Le serveur saccade** : en jeu, `/timings on`, jouez quelques minutes, puis
  `/timings report` ; le rapport (dossier `timings`) montre ce qui prend du temps.

Pour aller plus loin : écrire un plugin, voir [DEBUTER.md](DEBUTER.md) puis
[PLUGINS.md](PLUGINS.md).
