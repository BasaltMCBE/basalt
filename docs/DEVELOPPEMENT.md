# Développement

Organisation du code, tests et publication des versions. Les gabarits d'objets et de blocs
(où se trouve chaque règle, comment en ajouter une) ont leur page :
[ARCHITECTURE.md](ARCHITECTURE.md).

## Organisation du code

| Dossier ou fichier | Contenu |
|---|---|
| `src/main.rs` | démarrage : configuration, signaux, console |
| `src/server.rs` | `Server` : sa structure, sa création (`new`) et sa boucle principale (`run`) ; tout le reste est rangé par thème dans `src/server/` |
| `src/server/` (cœur) | connexion et départ des joueurs (`login.rs`), opérateurs et liste blanche (`ops.rs`), lecture des paquets du jeu (`packets.rs`), tick du jeu (`ticks.rs`), déplacements et chunks (`movement.rs`), ce que chacun voit des autres (`visibility.rs`), lien avec les plugins (`plugin_bridge.rs`), tchat et commandes (`chat.rs`), combat (`combat.rs`), objets au sol (`ground_items.rs`), inventaires et fabrication (`inventories.rs`), pose de blocs (`placing.rs`), blocs (`blocks.rs`), réseau et packs (`network.rs`), mondes (`worlds.rs`), état du joueur (`players.rs`) |
| `src/server/` | les mécaniques du jeu, un fichier par thème : créatures (`mobs.rs` : la créature `Mob` ; `mobs/` : un fichier par thème, espèces, apparition, déplacements, villageois, échanges, monstres, montures, enregistrement, abeilles, boss, raids, créatures récentes, manies), projectiles et explosions (`shots.rs`), feu et TNT, météo, survie (faim, expérience, sommeil), effets, portails, plusieurs mondes (`realms.rs`), redstone et entonnoirs, ateliers (`stations.rs`), blocs à clic droit (`block_use.rs`), outils sur les blocs (`handwork.rs`), plantes (`growth.rs`), spéléothèmes et colonnes de bulles (`dripstone.rs`), wagonnets, bateaux, porte-armures et tableaux, livres, cartes, sacs, balise, magnétite, pêche, élytres ; API de gestion (`api.rs`) et tableau de bord (`panel/`) ; formulaires et inventaires des plugins |
| `src/player/` | `Player` : un joueur, sa sauvegarde et son chargement (hérite de `Human`) |
| `src/entity/` | `Entity` → `Living` → `Human` : la hiérarchie des entités ; physique des objets au sol (`item_physics.rs`) |
| `src/inventory/` | `Inventory` (base commune), `BaseInventory`, puis `PlayerInventory`, `ArmorInventory`, `ChestInventory`, `FurnaceInventory`, `CraftingGrid` ; `PlayerWindows` (tous les inventaires d'un joueur) ; `transaction.rs` (demandes du jeu) |
| `src/block/` | `Block` (base de tous les blocs), types de blocs (`types.rs`), comportements dans le monde (`behavior.rs` : chute, appui, cultures, feuilles), registre `VanillaBlocks` couvrant tous les blocs du jeu |
| `src/tile/` | `Tile` (base des données attachées aux blocs), `ContainerTile`, `FurnaceTile`, `SignTile`, `TileMap` et sa sauvegarde |
| `src/item/` | `Item` (base de tous les objets), `Tool`, `Armor`, `Food` (`consumable.rs`), usure (`durable.rs`), `VanillaItems` ; `ItemStack` (une pile) |
| `src/world/` | `World` : le monde, ses blocs modifiés et leur sauvegarde ; `vanilla.rs` : terrain à la manière du jeu (et `vanilla/` : `biomes.rs`, `noise.rs`, `surface.rs`, `trees.rs`, `underground.rs` : aquifères, filons, minerais, géodes, ravins, décor des grottes) ; `nether.rs` et `end.rs` : les deux autres dimensions et leurs structures ; `structures.rs` : villages, temples, mines, avant-postes, cités antiques, ruines de piste, chambres des épreuves, monuments, butin, `/locate` (`structures/` : un fichier par sorte, `loot.rs` le butin, `locate.rs` la recherche, `official.rs` l'assemblage des plans officiels, `handmade.rs` les structures faites main quand ils manquent ; `templates.rs` : les plans officiels) ; `mojang.rs` et `leveldb.rs` : mondes au format du jeu ; `liquid.rs` : écoulement de l'eau et de la lave ; `redstone.rs` : signaux de redstone, pistons, plaques de pression (`redstone/` : `pistons.rs`, `wires.rs`, `states.rs`, et les tests) (branché au serveur par `server/redstone.rs`, qui gère aussi distributeurs, droppers et entonnoirs) ; `generator.rs` : terrain plat, premier terrain, choix du générateur |
| `src/permission/` | `Permission`, règles par défaut, liste des opérateurs |
| `src/utils/` | journal (`log.rs`), `server.properties` et `basalt.yml` (`config.rs`), JSON et base64 (`json.rs`), YAML (`yaml.rs`), compression et décompression (`deflate.rs`, `inflate.rs`) |
| `src/security/` | authentification Xbox (`auth.rs`), SHA-2 et signatures (`crypto.rs`), clé du serveur (`identity.rs`) |
| `src/network/` | NetherNet : signalisation HTTP (`signaling.rs`), liaison WebRTC (`nethernet.rs`, sur son propre fil : `nethernet_thread.rs`), côté joueur pour les outils (`nethernet_client.rs`) ; transport de test (`transport.rs`) ; fragments (`framing.rs`) |
| `src/network/protocol/versions.rs` | versions acceptées et différences entre protocoles |
| `src/network/protocol/bedrock/` | paquets Bedrock, un fichier par thème : `codec`, `login`, `spawn`, `chunk`, `player`, `state`, `chat`, `blocks`, `items` |
| `src/data/` | chargement des données du jeu : objets, blocs et états, recettes (`recipes.rs`), NBT, gzip |
| `src/command/` | les commandes du jeu (`/tp`, `/give`, `/locate`…) et leurs arguments |
| `src/tools/` | outils en ligne de commande : capture des données du serveur officiel (`capture`), palette des blocs (`gen-palette`), vérification des paquets d'une nouvelle version (`check-packets`) |
| `data/` | fichiers de données du jeu (tirés du serveur officiel par le dépôt bedrock-data) ; `data/<protocole>/packets/` : paquets relevés auprès du serveur officiel par l'outil de capture |
| `src/plugin/` | fiche `plugin.yml` (`manifest.rs`), moteur Lua et API (`lua.rs`), ce que les plugins voient du serveur et la valeur `LVal` (`snapshots.rs`), préambule et bac à sable (`sandbox.lua`), fil d'exécution dédié (`host.rs`), générateurs de terrain en Lua (`generator.rs`) |
| `examples/stress.rs` | outil de charge : simule des centaines ou milliers de joueurs |
| `tests/e2e.rs` | faux client : connexion, login, entrée en jeu, combat, objets, fabrication, coffres, plugins, terrain, `/locate`, générateur d'un plugin, PNJ |
| `examples/plugins/` | plugins d'exemple (non livrés : Basalt n'installe aucun plugin) : EasyEdit (édition du monde en volume, plugin en plusieurs fichiers), MultiWorld, Area (zones protégées : sphères, cuboïdes, mondes, flags), Gardien, Archipel (générateur de terrain : îles, palmiers, phares, `level-type=plugin:archipel`) |

Tests : `cargo test`

Avant d'envoyer une modification :

```sh
cargo fmt                                              # mise en forme
cargo clippy --release --all-targets -- -D warnings    # relecture automatique
```

La CI refuse une demande de fusion mal mise en forme ou qui ajoute un avertissement de clippy
(tâche `lint`, avec une version de Rust figée dans `.github/workflows/build.yml`). Les
avertissements tolérés dans tout le projet sont listés dans `Cargo.toml` (`[lints.clippy]`) ;
pour une exception locale, `#[allow(clippy::…)]` avec un commentaire qui dit pourquoi.

**Règles pour garder le code facile à faire évoluer :**

- un numéro de protocole ne s'écrit que dans `src/network/protocol/versions.rs` (voir
  [MISE-A-JOUR.md](MISE-A-JOUR.md)) ;
- un nouveau thème de jeu va dans son propre fichier de `src/server/` (`impl Server` dans
  ce fichier, `use super::*;` en tête), pas à la suite de `server.rs` ;
- les tests de bout en bout s'ajoutent à la fin de `tests/e2e.rs` : en cas de conflit entre
  deux demandes de fusion, garder les deux.

## Publier une version

Les changements sont notés au fil de l'eau dans [CHANGELOG.md](../CHANGELOG.md), section
« Non publié » (catégories Ajouté, Modifié, Corrigé, Retiré). Pour publier, une seule
commande, une fois tout enregistré (commit) :

```sh
./release.sh 0.0.7        # sous Windows : depuis « Git Bash »
./release.sh -n 0.0.7     # pour voir ce qui serait fait, sans rien toucher
```

Le script vérifie d'abord que tout est prêt (rien en attente d'enregistrement, branche à jour
avec GitHub, numéro pas encore utilisé, journal rempli), montre les notes, demande
confirmation, puis date la section « Non publié » sous ce numéro, inscrit le numéro dans
`Cargo.toml`, crée le commit « Version 0.0.7 » et l'étiquette `v0.0.7`, et envoie les deux.
Un numéro avec un tiret (`0.1.0-beta.1`) donne une préversion.

**Le numéro vient de l'étiquette.** À la compilation, GitHub inscrit dans le programme le
numéro de l'étiquette (`v0.0.7` → `0.0.7`) et vérifie que `basalt --version` l'annonce bien :
le programme publié porte toujours le numéro de sa page de version, même si `Cargo.toml` a
été oublié (une étiquette posée à la main reste donc possible ; les notes sont alors prises
dans « Non publié », avec un avertissement). La branche `dev` et les autres branches donnent
le numéro de `Cargo.toml` suivi de `-dev.<commit>` (par exemple `0.0.6-dev.ab12cd3`), et
l'étiquette `dev-latest` suit le dernier envoi. Une compilation locale prend le numéro de
`Cargo.toml`.

Si la compilation d'une version échoue : corrigez, enregistrez, et publiez le numéro suivant.

Tests sur GitHub : à chaque envoi sur une branche, les tests rapides (sans connexion) ;
pour une étiquette `v…`, tous les tests, y compris ceux de bout en bout avec de vrais
joueurs simulés. Les tests et les trois compilations (Linux, Windows, macOS) tournent en
même temps ; rien n'est publié si un test Linux échoue. Les tests rapides tournent aussi sous
macOS, à part : ils signalent ce qui ne marcherait que sous Linux, sans bloquer la publication.

GitHub compile Basalt pour Linux, Windows et macOS (un seul exécutable pour les Mac à
processeur Apple et Intel, avec Lua) et publie les archives ; `get.sh` et
`update.sh` installent toujours la dernière. Chaque envoi sur la branche `dev` publie la
préversion `dev-latest` (`./update.sh -v dev`).

## Ajouter une version du jeu

La marche à suivre complète (ce qui est automatique, comment savoir ce qui a changé, où le
décrire) est dans [MISE-A-JOUR.md](MISE-A-JOUR.md).

Les versions acceptées sont décrites dans `src/network/protocol/versions.rs`. Quand une
version est ajoutée, mettez aussi à jour le tableau et les deux badges « Minecraft Bedrock »
et « protocole » en tête du `README.md`, ainsi que le tableau de `docs/RESEAU.md` : ils sont
écrits à la main.

### Produire la palette des blocs d'une nouvelle version

`basalt gen-palette <mojang-blocks.json>` produit `block_palette.nbt` à partir de la liste des
blocs que Mojang publie pour chaque version dans
[Mojang/bedrock-samples](https://github.com/Mojang/bedrock-samples)
(`metadata/vanilladata_modules/mojang-blocks.json`) et de la palette précédente
(`data/block_palette.nbt`, ou un autre fichier en deuxième argument). Les identifiants
réseau sont le hachage FNV-1a que calcule le jeu ; un bloc déjà connu garde ses valeurs
d'états, un bloc nouveau prend toutes celles de la liste et l'outil le signale (code de
sortie 3). Sur la 1.26.60, la palette produite est exactement celle de BedrockData : pour le
vérifier, posez `mojang-blocks.json` dans `target/` et lancez `cargo test gen_palette`.

### Données à jour : le dépôt bedrock-data

[BasaltMCBE/bedrock-data](https://github.com/BasaltMCBE/bedrock-data) se met à jour tout seul :
chaque heure, une tâche GitHub regarde si le serveur officiel a une nouvelle version, stable
ou préversion ; si oui, elle compile Basalt (branche `main`), produit la palette
(`gen-palette`), lance le serveur officiel et capture ses paquets (`capture --synthetic`),
tire de ces paquets les fichiers de `data/` (`scripts/derive.py` : objets, composants,
recettes, entités, biomes, correspondance blocs/objets ; les propriétés d'un bloc nouveau sont
devinées d'après un bloc de la même famille et signalées), puis range le tout dans
`versions/<version>/`. `index.json` donne, pour chaque protocole, la version la plus récente,
son nom et s'il s'agit d'une préversion.

L'installation et la mise à jour de Basalt y prennent, pour chaque protocole, les paquets
(`data/<protocole>/packets/`) et les fichiers de données avec la palette des blocs
(`data/<protocole>/`), version notée dans `data/<protocole>/bedrock-data.txt`, fichier
`preview` pour une préversion. Au démarrage :

- les fichiers de données de la version stable la plus récente ainsi rangée remplacent ceux
  livrés avec Basalt (`data/item_palette.json`…), fichier par fichier ;
- un protocole publié plus récent que ceux décrits dans `src/network/protocol/versions.rs` est
  accepté (avec `versions.max-protocol: auto`, la valeur par défaut) et prend son nom dans
  bedrock-data. Son encodage est supposé identique au dernier protocole décrit : le journal le
  signale, et s'il a changé, il faut toujours le décrire dans `versions.rs`.

Les fichiers de `data/` livrés avec Basalt sont ceux que produit bedrock-data (on peut les
remplacer par ceux d'une version : `versions/<version>/data/` et `block_palette.nbt`).
