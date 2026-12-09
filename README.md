<p align="center"><img src="docs/images/banniere-github.png" alt="Basalt, serveur Minecraft Bedrock écrit en Rust, extensible en Lua" width="100%"></p>

<p align="center">
  <a href="https://github.com/BasaltMCBE/basalt/releases"><img src="https://img.shields.io/github/downloads/BasaltMCBE/basalt/total?label=t%C3%A9l%C3%A9chargements&color=4c1" alt="Nombre de téléchargements"></a>
  <a href="https://github.com/BasaltMCBE/basalt/releases/latest"><img src="https://img.shields.io/github/v/release/BasaltMCBE/basalt?label=version" alt="Dernière version"></a>
  <a href="https://discord.gg/dc7evQZ77u"><img src="https://img.shields.io/badge/Discord-rejoindre-5865F2?logo=discord&logoColor=white" alt="Rejoindre le Discord"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-blue" alt="Licence MIT"></a>
  <br>
  <a href="docs/RESEAU.md#versions-du-jeu-acceptées"><img src="https://img.shields.io/badge/Minecraft%20Bedrock-1.26.60%20%E2%86%92%201.26.70-62B47A" alt="Minecraft Bedrock 1.26.60 à 1.26.70"></a>
  <a href="docs/RESEAU.md#versions-du-jeu-acceptées"><img src="https://img.shields.io/badge/protocole-2225%20%E2%86%92%202259-orange" alt="Protocoles 2225 à 2259"></a>
</p>

# Basalt

Un serveur **Minecraft Bedrock** écrit en Rust, dans l'esprit de PocketMine-MP : un seul
exécutable, une console, un `server.properties` aux mêmes réglages que PocketMine, et des
plugins en Lua qui réagissent aux événements du jeu.

Basalt est un projet jeune (version 0.x), déjà jouable avec le vrai jeu : il est essayé
avec Bedrock 1.26.60 et plus sous Windows, avec des comptes Xbox vérifiés. L'objectif de la
version 1.0 : toute la survie du jeu, de la première nuit au dragon, et tout le reste
modifiable par des plugins.

| | Version de Bedrock | Protocole |
|---|---|---|
| **Dernière version prise en charge** | 1.26.70 (préversion) | 2259 |
| Dernière version stable | 1.26.60 à 1.26.66 | 2225 |

Les joueurs de ces versions peuvent être connectés en même temps ; les versions antérieures
à la 1.26.60 sont refusées. Une version plus récente du jeu (préversions 1.27 comprises) est
acceptée sans attendre une nouvelle version de Basalt dès que le dépôt
[bedrock-data](https://github.com/BasaltMCBE/bedrock-data) en a tiré les données, ce qu'il
fait tout seul. Détails dans [docs/RESEAU.md](docs/RESEAU.md#versions-du-jeu-acceptées).

**Une question, une idée, un bug ? Rejoignez le [Discord](https://discord.gg/dc7evQZ77u).**

## Pourquoi Basalt

- **Rien à installer autour.** Un exécutable et c'est tout : ni Java, ni PHP, ni base de
  données. L'installation tient en une commande, la mise à jour aussi.
- **Tient la foule.** 800 joueurs simulés qui jouent vraiment (combats, blocs cassés,
  explosions, feu), sans aucune déconnexion, à plus de 18 ticks par seconde ; 600 à 20 ticks
  par seconde (Ryzen 9 9900X qui faisait aussi tourner les bots, détails dans
  [docs/PERFORMANCES.md](docs/PERFORMANCES.md)).
- **À jour avec le jeu.** Basalt parle NetherNet, le transport que Bedrock exige depuis la
  1.26.60, et rien d'autre : pas de vieux transport à maintenir.
- **Un monde qui ressemble au jeu.** Une cinquantaine de biomes, le sous-sol des versions
  récentes (grottes luxuriantes, aquifères, géodes, deep dark), des villages habités, des
  temples, des épaves, des manoirs, des monuments, avec le butin de leurs coffres ; le
  Nether et l'End jouables sans plugin, jusqu'au dragon.
- **Vos mondes du jeu.** Un monde Bedrock (dossier ou `.mcworld`) s'ouvre tel quel, et ce
  qui y change est écrit dans sa propre base.
- **Familier pour qui vient de PocketMine.** Mêmes réglages dans `server.properties`, même
  forme de plugin (`plugin.yml`, `src/`, `resources/`, dossier de données), mêmes événements
  et priorités.
- **Des plugins simples à écrire.** En Lua, avec un guide pour ceux qui n'ont jamais
  programmé, l'aide de VS Code et des plugins d'exemple prêts à copier.
- **Sûr par défaut.** Comptes Xbox vérifiés, liaison chiffrée, déplacements, fabrication et
  échanges contrôlés par le serveur, limites contre les paquets malveillants, plugins
  enfermés dans un bac à sable.
- **Des sauvegardes minuscules.** Le terrain se régénère à partir de la graine : seuls les
  blocs modifiés par les joueurs sont enregistrés.
- **Libre.** Licence MIT, code et documentation en français.

## Ce que fait Basalt

| | |
|---|---|
| **Connexion** | NetherNet, comptes Xbox vérifiés, liste des serveurs, plusieurs versions du jeu en même temps |
| **Monde** | terrain à la manière du jeu depuis la 1.18 (relief, biomes, grottes, aquifères, filons, géodes, arbres, fonds marins), Nether et End jouables sans plugin, plusieurs mondes, mondes du jeu (LevelDB, `.mcworld`), cycle jour et nuit, météo, eau et lave qui coulent, sauvegarde |
| **Structures** | villages, pyramides, temples de la jungle, mines abandonnées, avant-postes, cités antiques, ruines de piste, chambres des épreuves, épaves, ruines océaniques, igloos, portails en ruine, manoirs, monuments océaniques, cabanes de sorcière, donjons, forts ; forteresses et bastions du Nether ; cités et navires de l'End |
| **Blocs** | casser et poser (escaliers, orientations, dalles), portes, trappes, coffres, fours, ateliers, lits, cloches, TNT, feu ; redstone (poudre, torches, répéteurs, comparateurs, pistons, observateurs, entonnoirs, distributeurs, crafter) ; plantes qui poussent, cuivre qui s'oxyde, spéléothèmes, colonnes de bulles, balise, magnétite |
| **Joueurs** | visibles entre eux avec leur skin et leur armure, survie, créatif, aventure et spectateur, combat avec recul, arc, arbalète, trident, bouclier, masse, élytres, armure qui protège, effets, faim, expérience, sommeil, mort et réapparition |
| **Inventaire** | armure, seconde main, menu créatif, fabrication et cuisson vérifiées par le serveur, enchantements, enclume, alambic, sacs, livres écrits, cartes, objets au sol |
| **Créatures** | près de 90 : animaux à élever, montures et compagnons, monstres qui apparaissent dans le noir, villageois avec métiers et échanges, patrouilles et raids, créatures du Nether et de l'End, Wither et Ender Dragon ; wagonnets, bateaux, porte-armures |
| **Commandes** | `/tp`, `/gamemode`, `/give`, `/summon`, `/setblock`, `/fill`, `/locate`, `/time`, `/weather`, `/effect`, modération, chat en couleur |
| **Plugins Lua** | événements à la PocketMine, commandes, permissions, inventaires, formulaires (menus en grille ou en liste redessinés par un pack), accès aux mondes, personnages non joueurs, objets, blocs et créatures sur mesure, projectiles, générateurs de terrain ; aucun plugin installé par défaut, Archipel, EasyEdit, MultiWorld et Area (zones protégées) en exemples |
| **Administration** | console, opérateurs, liste blanche, `status` et `timings`, API de gestion à distance |

Ce qui reste à faire avant la 1.0 est suivi dans la [feuille de route](docs/ROADMAP.md).

## Installation

Le guide pas à pas, de l'installation à l'ouverture du serveur aux joueurs d'Internet, est
dans **[docs/INSTALLER.md](docs/INSTALLER.md)**.

**Linux, en une commande** (rien à compiler) :

```sh
mkdir basalt && cd basalt
curl -sSfL https://raw.githubusercontent.com/BasaltMCBE/basalt/main/get.sh | sh
./start.sh
```

Pour mettre à jour : `./update.sh`, puis redémarrez. Les réglages, les mondes, vos plugins
et leurs données ne sont jamais touchés.

**Windows** : dans le dossier `windows`, double-cliquez sur `Installer.cmd`.

**macOS** (processeur Apple ou Intel) : la même commande que sous Linux, dans le Terminal ;
on démarre ensuite par un double-clic sur `Basalt.command`. Voir
[Installer Basalt](docs/INSTALLER.md#macos).

**Depuis les sources** : `cargo build --release`, avec Lua 5.4 installé pour les plugins.

Pour se connecter depuis le même ordinateur : dans Minecraft, *Jouer > Serveurs > Ajouter
un serveur*, adresse `127.0.0.1`, port `19132`.

## Régler le serveur

Deux fichiers, créés au premier démarrage à côté du programme :

- **`server.properties`** : les réglages principaux, sous les mêmes noms que PocketMine-MP.

  ```properties
  motd=Serveur Basalt
  server-port=19132
  max-players=20
  gamemode=survival
  white-list=off
  pvp=on
  level-name=world
  level-type=vanilla
  ```

- **`basalt.yml`** : tout le reste, rangé par section et commenté — réseau, versions
  acceptées, joueurs, plugins, API, et les mécaniques du jeu une par une (faim, météo,
  pousse des cultures…).

  ```yaml
  network:
    udp-port: 19140
    threads: auto
  plugins:
    sandbox: true
    memory-mb: 64
  gameplay:
    keep-inventory: false
    hunger: true
  ```

Les fichiers des versions précédentes de Basalt sont convertis tout seuls au démarrage.
Le détail de chaque réglage : [docs/INSTALLER.md](docs/INSTALLER.md#régler-le-serveur).

## Écrire un plugin

Comme sur PocketMine, un plugin est un dossier :

```
plugins/
  Bonjour/
    plugin.yml          la fiche : nom, version, commandes, permissions
    src/
      main.lua          le code
    resources/
      config.yml        les réglages par défaut (facultatif)
plugin_data/
  Bonjour/              ce que le plugin enregistre : sa config.yml, ses données
```

Il réagit au jeu par des **événements** :

```lua
local Bonjour = {}

function Bonjour:onPlayerJoin(event)
  event:getPlayer():sendMessage("Bienvenue sur le serveur !")
end

function Bonjour:onBlockBreak(event)
  if event:getBlock():getName() == "minecraft:diamond_ore" and not event:getPlayer():isOp() then
    event:cancel()      -- le bloc n'est pas cassé
  end
end

server.registerEvents(Bonjour)

server.command("bonjour", "dit bonjour", function(args, joueur)
  server.broadcast("Bonjour " .. (args[1] or "tout le monde") .. " !")
end)
```

- **Jamais programmé ?** [Créer un plugin sans savoir programmer](docs/DEBUTER.md) part de
  zéro, avec des plugins prêts à copier dans [`docs/exemples`](docs/exemples).
- **Référence complète** : [docs/PLUGINS.md](docs/PLUGINS.md).
- **Dans VS Code** : propositions et aide pendant la frappe, voir [docs/VSCODE.md](docs/VSCODE.md).
- **Des menus comme les grands serveurs** : formulaires redessinés en grille ou en liste par un pack de ressources, voir [docs/FORMULAIRES.md](docs/FORMULAIRES.md).

## Documentation

| Page | Contenu |
|---|---|
| [Installer Basalt](docs/INSTALLER.md) | Windows, Linux, macOS, connexion, ouverture à Internet, `server.properties` et `basalt.yml` |
| [Console, commandes et couleurs](docs/CONSOLE.md) | toutes les commandes, codes de couleur du chat |
| [API de gestion à distance](docs/API.md) | tableau de bord web ; état du serveur, joueurs, objets et blocs en JSON, actions d'administration |
| [Le monde](docs/MONDE.md) | terrain, eau et lave, structures, Nether et End, graine et type de monde, plusieurs mondes, mondes du jeu |
| [Réseau et sécurité](docs/RESEAU.md) | versions acceptées, ports, protections, authentification Xbox, dépannage |
| [Sécuriser le serveur](docs/SECURITE.md) | ce que Basalt protège, pare-feu, service, SSH, secrets |
| [Proxy](docs/PROXY.md) | plusieurs serveurs derrière une adresse, transferts sans écran de chargement |
| [Performances](docs/PERFORMANCES.md) | mesures de charge, réglages pour un grand serveur |
| [Créer un plugin sans savoir programmer](docs/DEBUTER.md) | les bases du Lua, les événements, des exemples |
| [Plugins : la référence](docs/PLUGINS.md) | forme d'un plugin, événements, commandes, minuteries, fichiers, objets et créatures, générateurs de terrain |
| [Formulaires et menus](docs/FORMULAIRES.md) | fenêtres à boutons et à champs, pack pour leur donner l'apparence d'un menu de jeux ou d'un market |
| [Plugins dans VS Code](docs/VSCODE.md) | tutoriel : propositions, aide et fautes soulignées pendant qu'on écrit un plugin |
| [Packs de ressources](docs/PACKS.md) | envoyer images et sons aux joueurs, packs chiffrés, image d'un objet créé |
| [Architecture](docs/ARCHITECTURE.md) | les gabarits (`Item`, `Durable`, `Food`, `Block`…) : où se trouve chaque règle, comment en ajouter une |
| [Développement](docs/DEVELOPPEMENT.md) | organisation du code, tests, publication d'une version |
| [Feuille de route](docs/ROADMAP.md) | ce qui est fait, ce qui reste à faire |
| [Journal des changements](CHANGELOG.md) | le détail de chaque version |

## Crédits

Le cœur de Basalt n'utilise que la bibliothèque standard de Rust. Il s'appuie sur :

| Projet | Rôle dans Basalt | Licence |
|---|---|---|
| [str0m](https://github.com/algesten/str0m) | liaison WebRTC du transport NetherNet | MIT ou Apache-2.0 |
| [p384](https://github.com/RustCrypto/elliptic-curves) (RustCrypto) | signatures de la clé du serveur | MIT ou Apache-2.0 |
| [Lua 5.4](https://www.lua.org/) (PUC-Rio) | langage des plugins, chargé au démarrage | MIT |
| [BedrockData](https://github.com/pmmp/BedrockData) (PMMP) | format des fichiers de `data/` (les données elles-mêmes sont tirées du serveur officiel par [bedrock-data](https://github.com/BasaltMCBE/bedrock-data)) | CC0 |

Ces bibliothèques ont leurs propres dépendances, toutes en Rust pur : la liste exacte est
dans [`Cargo.lock`](Cargo.lock).

Merci aussi à [PocketMine-MP](https://github.com/pmmp/PocketMine-MP), dont Basalt reprend
l'esprit et la forme des événements de plugins.

Les plans officiels des structures (villages, épaves, manoirs…) appartiennent à Mojang et
ne sont pas distribués avec Basalt : l'installation les récupère depuis le serveur officiel
de Minecraft, ce qui revient à accepter son [CLUF](https://www.minecraft.net/eula).

Basalt n'est ni affilié à Mojang ou Microsoft, ni approuvé par eux. Minecraft est une
marque de Mojang Synergies AB.

## Licence

[MIT](LICENSE)
