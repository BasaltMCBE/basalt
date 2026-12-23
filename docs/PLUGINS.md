# Écrire des plugins pour Basalt

Les plugins de Basalt sont des scripts **Lua 5.4**. Ce guide décrit tout ce qu'un
plugin peut faire aujourd'hui, avec des exemples vérifiés sur le serveur.

> **Vous débutez ?** Commencez par [Créer un plugin sans savoir programmer](DEBUTER.md) :
> les bases du Lua, les outils simples (messages, couleurs, tâches planifiées, données
> enregistrées, `config.yml`) et des plugins prêts à l'emploi dans [`exemples`](exemples).

- [Premier plugin](#premier-plugin)
- [Où placer un plugin](#où-placer-un-plugin)
- [Cycle de vie](#cycle-de-vie)
- [La fiche du plugin : `plugin.yml`](#la-fiche-du-plugin--pluginyml), avec les [permissions](#permissions)
- [Événements](#événements)
- [Écouteurs d'événements (comme PocketMine)](#écouteurs-dévénements-comme-pocketmine)
- [L'objet joueur](#lobjet-joueur), puis [le monde : lire et poser des blocs](#le-monde--lire-et-poser-des-blocs)
- [Commandes](#commandes)
- [Tâches planifiées](#tâches-planifiées) et [tâches asynchrones](#tâches-asynchrones-asynctask)
- [Objets, inventaires des joueurs et coffres posés](#objets-inventaires-des-joueurs-et-coffres-posés), avec l'heure, la météo et les règles du jeu
- [Redstone, pistons, feu, eau et explosions](#redstone-pistons-feu-eau-et-explosions)
- [Recettes](#recettes) (établi, four, alambic), [butin des coffres de structure](#butin-des-coffres-de-structure) et [tables de butin](#tables-de-butin-dun-plugin), [ornements d'armure](#ornements-darmure), [échanges des villageois](#échanges-des-villageois) et [enchantements](#enchantements)
- [Formulaires](#formulaires)
- [Personnages non joueurs (PNJ)](#personnages-non-joueurs-pnj)
- [Référence de l'API](#référence-de-lapi)
- [Sécurité : un plugin n'a que ce que le serveur lui donne](#sécurité--un-plugin-na-que-ce-que-le-serveur-lui-donne)
- [Fichiers et configuration](#fichiers-et-configuration)
- [Erreurs et diagnostic](#erreurs-et-diagnostic)
- [Exemple complet](#exemple-complet)
- [Générateurs de terrain](#générateurs-de-terrain)
- [Ce qui n'existe pas encore](#ce-qui-nexiste-pas-encore)

## Premier plugin

Un plugin est un dossier dans `plugins/`, avec au moins deux fichiers :

```
plugins/
  Bonjour/
    plugin.yml
    src/
      main.lua
```

`plugins/Bonjour/plugin.yml` :

```yaml
name: Bonjour
version: 1.0.0
main: main.lua
api: 1
```

`plugins/Bonjour/src/main.lua` :

```lua
local Bonjour = {}

function Bonjour:onPlayerJoin(event)
  server.log("Bienvenue à " .. event:getPlayer():getName() .. " !")
end

server.registerEvents(Bonjour)
```

Démarrez le serveur, ou tapez `reload` dans la console s'il tourne déjà.
La console affiche `Plugin chargé : Bonjour v1.0.0 (protégé)`.

## Où placer un plugin

Comme sur PocketMine, un plugin a toujours la même forme :

```
plugins/
  Gardien/
    plugin.yml            obligatoire : la fiche du plugin
    src/                  le code
      main.lua            fichier principal (nommé par « main » dans plugin.yml)
      outils.lua          modules, chargés avec require("outils")
      generators/         générateurs de terrain (facultatif)
        iles.lua
    resources/            fichiers fournis avec le plugin (facultatif)
      config.yml          réglages par défaut
plugin_data/
  Gardien/                données du plugin : sa config.yml, ses sauvegardes
```

- `plugin.yml` est **obligatoire**, et le code est **toujours dans `src/`**.
- `resources/` contient ce que le plugin livre : réglages par défaut, textes, modèles. Le
  serveur ne le modifie jamais.
- `plugin_data/<nom>/`, à la racine du serveur (à côté de `server.properties`), contient
  ce que le plugin enregistre : sa `config.yml` (copiée de `resources/` au premier
  lancement, et que l'administrateur modifie), ses données. C'est le seul dossier où un
  plugin écrit. Mettre à jour un plugin (remplacer son dossier) ne touche donc jamais à ses
  réglages ni à ses données. Voir [Fichiers et configuration](#fichiers-et-configuration).
- Les formes des versions précédentes (un simple `plugins/bonjour.lua`, un dossier sans
  `plugin.yml`, un `main.lua` à côté de `plugin.yml` au lieu de `src/`) ne sont plus
  chargées : la console dit pourquoi et quoi déplacer. Les données qu'un ancien plugin
  gardait dans son dossier (`config.yml`, `*.data`) sont déplacées d'elles-mêmes dans
  `plugin_data/<nom>/` au premier lancement.
- Les dossiers se règlent dans `basalt.yml`, section `plugins` : `dir` (plugins) et
  `data-dir` (données).
- Les plugins sont chargés par ordre alphabétique (après leurs dépendances).
- **Mises à jour.** Au démarrage et après un `reload`, le serveur
  demande au [catalogue du site de Basalt](https://basalt-mcbe.net/plugins.html) si une version
  plus récente d'un plugin installé y est publiée. Si oui, il le dit dans la console et sur le
  tableau de bord (onglet État), avec le lien vers le plugin. Il n'installe rien lui-même :
  téléchargez la nouvelle version, remplacez le dossier du plugin, puis `reload`. Seuls le nom
  et la version des plugins partent vers le site ; `check-updates: false` (section `plugins`
  de `basalt.yml`) arrête cette vérification.
- Chaque plugin tourne dans **son propre interpréteur Lua** : deux plugins ne
  partagent ni variables ni fonctions.
- Sous Windows, les plugins demandent `lua54.dll` à côté de `basalt.exe` ;
  sous Linux, le paquet `liblua5.4-0` ; sous macOS, `liblua.5.4.dylib` (livré avec
  Basalt) ou `brew install lua`. Sans Lua, le serveur démarre et indique
  « Plugins désactivés ».

## Cycle de vie

1. **Chargement.** `src/main.lua` est exécuté de haut en bas. C'est là que le plugin
   enregistre ses écouteurs d'événements, ses commandes et ses tâches planifiées.
2. **`PluginEnableEvent`** (méthode `onEnable` d'un écouteur). Émis une fois que tous les
   plugins sont chargés.
3. **Fonctionnement.** Le serveur appelle vos écouteurs quand un événement survient, vos
   commandes quand elles sont tapées, vos tâches quand elles arrivent à échéance.
4. **`PluginDisableEvent`** (méthode `onDisable`). Émis à l'arrêt du serveur et avant un
   `reload` : le moment d'enregistrer ce qui doit l'être.

La commande `reload` décharge puis recharge **tous** les plugins : les variables
en mémoire sont perdues. Enregistrez dans un fichier ce qui doit survivre.

Le serveur fonctionne à **20 ticks par seconde**. Les plugins tournent sur leur propre
fil : une fonction qui dure longtemps ne bloque pas le serveur, mais retarde le plugin
(voir [Un plugin ne peut pas bloquer le serveur](#un-plugin-ne-peut-pas-bloquer-le-serveur)).

## La fiche du plugin : `plugin.yml`

Comme sur PocketMine et Altay, chaque plugin a un fichier `plugin.yml` qui le décrit, à la
racine de son dossier. Le serveur lit cette fiche avant d'exécuter la moindre ligne du plugin.

```yaml
name: Gardien                 # obligatoire : lettres, chiffres, _ et -
version: 1.2.0                # obligatoire
main: main.lua                # fichier principal, dans src/ (main.lua par défaut)
api: 1                        # version de l'interface Basalt visée
description: Liste noire et expulsions
author: Enzo                  # ou  authors: [Enzo, Lea]
website: https://exemple.fr
depend: [Economie]            # plugins indispensables, chargés avant celui-ci
softdepend: [Monde]           # chargés avant s'ils sont présents

commands:
  expulser:
    description: Expulse un joueur
    usage: "/expulser <joueur>"
    permission: gardien.expulser

permissions:
  gardien.expulser:
    description: Autorise /expulser
    default: op               # op, notop, true (tout le monde) ou false (personne)
  gardien.voir:
    default: true
```

**Arguments des commandes.** La ligne `usage` décrit ce que le jeu affiche et propose quand
le joueur tape la commande : `<nom>` est obligatoire, `[nom]` facultatif. Un type peut suivre
le nom :

| Type | Ce que le jeu accepte |
|---|---|
| *(aucun)* ou `string` | un mot |
| `int`, `float` | un nombre |
| `player` | un joueur (nom ou sélecteur) |
| `text` | tout le reste de la ligne |
| `block` | un bloc du jeu, proposé pendant la frappe (`stone` ou `minecraft:stone`) |
| `item` | un objet du jeu, proposé de la même façon |
| `biomes` | un biome du terrain vanilla, proposé pendant la frappe |
| `a\|b\|c` | un choix parmi ces mots : `<mode:on\|off>` |
| un seul mot | ce mot imposé : `<action:set>` ; entre guillemets s'il s'écrit comme un type (`<action:"item">`) |

Plusieurs formes d'une même commande se séparent par ` | ` :
`usage: "/set <bloc:block> | /set <motif:text>"`, sans limite pratique (64 formes au plus).
Un paramètre qui est une liste de mots dans une forme (`<action:create|delete>`) reste un mot
imposé dans les autres, même s'il s'écrit comme un type (`<action:item>`). Le jeu affiche une
longue liste sous le nom `<Commande><Paramètre>` (`NexusAction`) : chaque commande a ses
propres listes. Ce qui suit une parenthèse est une simple remarque. Une commande enregistrée sans `usage` dans le `plugin.yml` reçoit un texte libre.
Le plugin reçoit toujours ses arguments sous forme de mots, comme avant.

| Clé | Rôle |
|---|---|
| `name`, `version` | identité du plugin, affichée au chargement et par la commande `plugins` |
| `main` | fichier exécuté au chargement, dans `src/` (`main: main.lua` désigne `src/main.lua`) |
| `api` | si elle ne correspond pas à celle du serveur, le plugin n'est pas chargé |
| `depend` | si un de ces plugins manque ou échoue, celui-ci n'est pas chargé non plus |
| `softdepend` | ne change que l'ordre de chargement |
| `commands` | commandes annoncées ; le plugin les traite avec `server.command("expulser", fonction)` |
| `permissions` | permissions enregistrées, avec la règle appliquée par défaut |

Dans le plugin, la fiche est lisible : `server.plugin.name`, `server.plugin.version`,
`server.plugin.description`, `server.plugin.authors`, `server.plugin.website`.

Un plugin refusé (fiche incomplète, `api` inconnue, dépendance absente, dépendances en
boucle, deux plugins du même nom) est signalé dans la console avec la raison, et les autres
continuent de se charger.

### Permissions

Une permission a une règle par défaut (`default`) et peut être réglée joueur par joueur.

| Appel | Rôle |
|---|---|
| `joueur:hasPermission("gardien.expulser")` | le joueur a-t-il cette permission ? |
| `joueur:setPermission("gardien.expulser", true)` | l'accorde (`false` : la retire, `nil` : revient à la règle par défaut) |
| `joueur:isOp()` / `joueur:setOp(true)` | rang d'opérateur |

Les réglages par joueur sont sauvegardés avec ses données. Les opérateurs sont listés dans
`ops.txt`, à côté de `server.properties` (ils valent pour tous les mondes), et se gèrent aussi depuis la console : `op <joueur>`, `deop <joueur>`, `ops`.

Avec `xbox-auth` (comptes Xbox vérifiés), les opérateurs, la liste blanche (`white-list.txt`),
les bannissements (`banned-players.txt`) et les membres des groupes (`permissions.yml`) suivent
le **compte** du joueur, pas son pseudo : une entrée s'écrit `pseudo|xuid`. Un joueur qui change
de pseudo garde son rang (son entrée prend le nouveau pseudo), et celui qui prend son ancien
pseudo n'a rien. Une entrée écrite avec le pseudo seul (anciens fichiers, `op` d'un joueur
absent) est liée au compte du premier joueur vérifié qui arrive sous ce pseudo ; `op` sur un
joueur en jeu la lie tout de suite. Sans `xbox-auth`, rien n'est vérifié : seul le pseudo compte.
Une permission que personne n'a déclarée est réservée aux opérateurs.

Chaque commande du jeu a sa permission : `minecraft.command.<nom>` (`minecraft.command.kick`,
`minecraft.command.tp`…). Celles des opérateurs sont réservées aux opérateurs, les autres
(`/list`, `/me`, `/tell`…) sont à tout le monde, sauf si un groupe ou un réglage dit autre
chose. Un joker couvre plusieurs permissions : `boutique.*` (toutes celles qui commencent par
`boutique.`), `*` (toutes). Le réglage le plus précis l'emporte : le nom exact, puis le joker
le plus long.

### Groupes de permissions

Les groupes (rôles : modérateur, vip, constructeur…) sont rangés dans `permissions.yml`, à
côté de `server.properties`. Le fichier s'écrit à la main ou avec `/perm` :

```yaml
default: joueur            # groupe de tous les joueurs (facultatif)
groups:
  joueur:
    permissions: {}
  moderateur:
    inherits: [joueur]     # reprend les permissions de « joueur »
    permissions:
      minecraft.command.kick: true
      minecraft.command.ban: true
      minecraft.command.tp: true
      minecraft.command.gamemode: true
      "boutique.*": true
      minecraft.command.stop: false   # retirée, même à un opérateur
    members: [Steve, Alex]
```

Les permissions propres à un joueur passent avant celles de ses groupes, un groupe avant ceux
dont il hérite. Un modérateur n'a pas besoin d'être opérateur : il a exactement les commandes
que son groupe lui donne (le jeu ne lui montre qu'elles).

`/perm` (opérateurs, ou `minecraft.command.perm`) gère les groupes en jeu ou dans la console :

| Commande | Rôle |
|---|---|
| `/perm groups` | liste les groupes |
| `/perm group <groupe> create` / `delete` / `info` | crée, supprime, décrit un groupe |
| `/perm group <groupe> set <permission> true\|false\|default` | accorde, retire, oublie une permission |
| `/perm group <groupe> inherit <autre>` / `uninherit <autre>` | héritage |
| `/perm group <groupe> default` / `nodefault` | groupe de tous les joueurs |
| `/perm user <joueur> info` | groupes et permissions d'un joueur |
| `/perm user <joueur> add <groupe>` / `remove <groupe>` | met un joueur dans un groupe, l'en retire |
| `/perm user <joueur> set <permission> true\|false\|default` | réglage propre au joueur (en jeu) |
| `/perm check <joueur> <permission>` | le joueur a-t-il cette permission ? |
| `/perm reload` | relit `permissions.yml` après une modification à la main |

Les plugins y ont accès (les changements sont enregistrés et visibles au tick suivant) :

| Appel | Rôle |
|---|---|
| `server.permissions.groups()` | tous les groupes : `{ name, permissions = { [permission] = true\|false }, inherits, members, default }` |
| `server.permissions.getGroup(nom)` | un groupe, ou `nil` |
| `server.permissions.createGroup(nom)` / `deleteGroup(nom)` | crée, supprime |
| `server.permissions.setGroupPermission(nom, permission, true\|false\|nil)` | accorde, retire, oublie |
| `server.permissions.addInherit(nom, parent)` / `removeInherit(nom, parent)` | héritage |
| `server.permissions.setDefaultGroup(nom)` | groupe de tous (`nil` : aucun) |
| `server.permissions.addMember(nom, joueur)` / `removeMember(nom, joueur)` | membres (joueur ou pseudo, en jeu ou non) |
| `server.permissions.groupsOf(joueur)` | groupes d'un joueur |
| `joueur:getGroups()`, `joueur:inGroup(nom)`, `joueur:addGroup(nom)`, `joueur:removeGroup(nom)` | les mêmes, pour un joueur |

`joueur:hasPermission(permission)` tient compte des groupes et des jokers.

## Événements

Un plugin réagit à ce qui se passe sur le serveur **uniquement par des événements**, comme
sur PocketMine. Un **écouteur** est une table de méthodes ; chaque méthode reçoit un
**objet événement** qu'elle peut lire, modifier ou annuler, et le serveur applique le
résultat final.

```lua
local Protection = {}

-- « on » + nom de l'événement sans « Event » : reçoit BlockBreakEvent
function Protection:onBlockBreak(event)
  local bloc = event:getBlock()
  if bloc:getY() < -60 and not event:getPlayer():isOp() then
    event:cancel()
    event:getPlayer():sendMessage("§cZone protégée")
  end
end

function Protection:onPlayerJoin(event)
  event:setJoinMessage("§a+ " .. event:getPlayer():getName())
end

-- onEnable et onDisable reçoivent PluginEnableEvent et PluginDisableEvent
function Protection:onEnable(event)
  server.log(event:getPlugin().name .. " est prêt")
end

-- Équivalents des annotations @priority et @handleCancelled de PocketMine
Protection.priorities = { onBlockBreak = EventPriority.HIGH }
Protection.handleCancelled = { onBlockBreak = false }

server.registerEvents(Protection)
```

Une méthode peut aussi porter le nom exact de l'événement (`function Protection:BlockBreakEvent(event)`).
Pour une seule fonction : `server.registerEvent("PlayerChatEvent", fonction, EventPriority.LOW, false)`.
Un nom d'événement inconnu est une erreur, avec le nom le plus proche
(`événement inconnu : PlayerJionEvent (vouliez-vous dire « PlayerJoinEvent » ?)`).

`server.on`, l'ancienne façon de s'abonner, n'existe plus : un plugin qui l'appelle reçoit
une erreur qui renvoie ici.

**Ordre d'appel.** Les écouteurs sont appelés par priorité, `LOWEST`, `LOW`, `NORMAL` (par
défaut), `HIGH`, `HIGHEST`, puis `MONITOR`, tous plugins confondus : un écouteur `HIGH` d'un
plugin passe après un écouteur `LOW` d'un autre, et voit ce qu'il a changé. Un écouteur
`MONITOR` observe le résultat final sans rien modifier. Comme dans PocketMine, un événement
annulé n'est plus transmis aux écouteurs suivants, sauf à ceux qui demandent `handleCancelled`.

**Méthodes communes.** `event:getEventName()`, `event:isCancelled()`, `event:cancel()`,
`event:uncancel()` (lève l'annulation posée par un autre écouteur), `event:isCancellable()`.

### Liste des événements

| Événement | Annulable | Lecture | Modification |
|---|---|---|---|
| `PluginEnableEvent` | non | `getPlugin()` (la fiche : `name`, `version`…) — tous les plugins sont chargés | — |
| `PluginDisableEvent` | non | `getPlugin()` — arrêt du serveur ou `reload` | — |
| `PlayerPreLoginEvent` | non | `getAddress()` (ou `getIp()`) — une connexion réseau s'ouvre | — |
| `PlayerLoginEvent` | oui (le joueur est refusé) | `getPlayer()` — le pseudo est connu, le joueur n'est pas encore en jeu | `setKickMessage(texte)` |
| `PlayerDataLoadEvent` | non | `getPlayer()`, `isNewPlayer()` (vrai à la toute première visite) — ses données viennent d'être chargées | — |
| `PlayerJoinEvent` | non | `getPlayer()`, `getJoinMessage()` | `setJoinMessage(texte)` (`""` : aucun message) |
| `PlayerDataSaveEvent` | non | `getPlayer()` — ses données vont être enregistrées (toutes les minutes et à l'arrêt) | — |
| `PlayerQuitEvent` | non | `getPlayer()`, `getQuitMessage()`, `getQuitReason()` | `setQuitMessage(texte)` |
| `PlayerDisconnectEvent` | non | `getAddress()`, `getPlayerName()` (`nil` si le client n'avait pas atteint le login) — la connexion est fermée | — |
| `PlayerChatEvent` | oui | `getPlayer()`, `getMessage()` | `setMessage(texte)` |
| `PlayerCommandPreprocessEvent` | oui | `getPlayer()`, `getMessage()` (`"/commande arguments"`) | `setMessage(texte)` |
| `ServerCommandEvent` | oui | `getCommand()` (commande tapée dans la console) | `setCommand(texte)` |
| `BlockBreakEvent` | oui | `getPlayer()`, `getBlock()`, `getDrops()` | `setDrops({ { name = "minecraft:dirt", count = 2 } })` |
| `BlockPlaceEvent` | oui | `getPlayer()`, `getBlock()` (bloc qui va être posé ; aussi le bloc changé par une houe, une hache, une pelle ou un rayon de miel, le feu d'un briquet, et l'eau ou la lave d'un seau) | — |
| `SignChangeEvent` | oui | `getPlayer()`, `getBlock()` (le panneau), `getText()` (une ligne par `\n`) — annulé, le panneau garde son ancien texte | `setText(texte)` |
| `PlayerInteractEvent` | oui | `getPlayer()`, `getBlock()`, `getAction()` (`PlayerInteractEvent.LEFT_CLICK_BLOCK`, `RIGHT_CLICK_BLOCK`) | — |
| `EntityDamageEvent` | oui | `getEntity()` (ou `getPlayer()`), `getCause()`, `getBaseDamage()` (ou `getDamage()`), `getDamager()` | `setBaseDamage(n)` |
| `EntityDamageByEntityEvent` | oui | comme `EntityDamageEvent`, seulement pour les coups entre joueurs ; `getKnockback()`, `getKnockbackVertical()` | `setBaseDamage(n)`, `setKnockback(n)`, `setKnockbackVertical(n)` |
| `PlayerDeathEvent` | non | `getPlayer()`, `getDeathMessage()`, `getKeepInventory()` | `setDeathMessage(texte)` (`""` : aucun message), `setKeepInventory(vrai)` |
| `PlayerRespawnEvent` | non | `getPlayer()`, `getRespawnPosition()` (x, y, z aux pieds) | `setRespawnPosition(x, y, z)` |
| `PlayerDropItemEvent` | oui (l'objet revient dans l'inventaire) | `getPlayer()`, `getItem()` | — |
| `EntityItemPickupEvent` | oui (l'objet reste au sol) | `getEntity()` (ou `getPlayer()`), `getItem()` | — |
| `PlayerGameModeChangeEvent` | oui | `getPlayer()`, `getNewGamemode()` (`GameMode.SURVIVAL` 0, `CREATIVE` 1, `ADVENTURE` 2, `SPECTATOR` 3) | — |
| `PlayerItemUseEvent` | oui (l'objet ne fait rien) | `getPlayer()`, `getItem()` | — |
| `PlayerItemHoldEvent` | non | `getPlayer()`, `getItem()`, `getTicks()` (ticks depuis le début de l'appui) : à chaque tick tant qu'un objet créé avec `hold = true` est gardé enfoncé | — |
| `PlayerItemReleaseEvent` | non | `getPlayer()`, `getItem()`, `getTicks()` (durée de l'appui) : le clic est relâché, ou l'objet a quitté la main | — |
| `PlayerArmSwingEvent` | non | `getPlayer()`, `getItem()` (l'objet tenu, `nil` main vide), `getAction()` (la raison du geste donnée par le jeu : `""` ou `"attack"` pour un coup ou un clic dans le vide ; un autre mot quand le geste accompagne une autre action, par exemple `"interact"` en ouvrant un coffre ou une porte, `"build"` en posant un bloc, `"dropitem"` en jetant un objet) : le joueur balance le bras (clic gauche ou appui sur l'écran tactile : frapper, miner, ou cliquer dans le vide). Le jeu répète le geste tant que le clic reste enfoncé (environ toutes les 5 ticks) : de quoi tirer au clic gauche | — |
| `PlayerItemConsumeEvent` | oui (l'aliment n'est pas mangé) | `getPlayer()`, `getItem()` | — |
| `PlayerExhaustEvent` | oui (le point de faim n'est pas perdu) | `getPlayer()`, `getAmount()` (fatigue qui va coûter un point) | — |
| `PlayerExperienceChangeEvent` | oui | `getPlayer()`, `getAmount()` (points gagnés) | `setAmount(n)` |
| `PlayerBedEnterEvent` | oui (le joueur ne se couche pas) | `getPlayer()`, `getBed()` | — |
| `PlayerBedLeaveEvent` | non | `getPlayer()`, `getBed()` | — |
| `PlayerPortalEvent` | oui (le joueur reste où il est) | `getPlayer()`, `getPortal()` (`"nether"`, `"end"` ou `"gateway"`), `getWorld()` (nom du monde), `getBlock()` — le portail de l'End mène à l'End du monde (`<monde>_the_end`, créé au premier passage) et en revient, une passerelle de l'End mène aux îles lointaines ; le portail du Nether mène au Nether du monde (`<monde>_nether`) et en revient, aux positions correspondantes (divisées ou multipliées par huit). Un écouteur qui annule l'événement ou envoie le joueur ailleurs remplace le voyage du jeu | — |
| `InventoryOpenEvent` | oui (le conteneur ne s'ouvre pas) | `getPlayer()`, `getBlock()`, `getInventoryType()` (`"Chest"`, `"Furnace"`, `"EnderChest"`…), `getInventory()`, `getTile()` | — |
| `InventoryCloseEvent` | non | mêmes lectures, à la fermeture | — |
| `BlockRedstoneEvent` | non | `getBlock()`, `getPower()`, `getOldPower()` — le courant allume ou éteint un bloc (lampe, porte, torche, répéteur…), ou change la puissance reçue par un bloc de plugin | — |
| `BlockPistonExtendEvent`, `BlockPistonRetractEvent` | oui (le piston ne bouge pas) | `getBlock()` (le piston), `getFace()` (0 bas, 1 haut, 2 nord, 3 sud, 4 ouest, 5 est), `getSticky()`, `getBlocks()` (les blocs qu'il va déplacer, à leur place avant le mouvement), `getDirection()` (`dx, dy, dz` : le sens où ils vont) — envoyé avant le mouvement | — |
| `CommandBlockExecuteEvent` | oui (la commande n'est pas lancée) | `getBlock()`, `getCommand()` (sans « / »), `getName()` (le nom du bloc, « ! » s'il n'en a pas) | — |
| `BlockUpdateEvent` | non | `getBlock()`, `getCause()` (`"random"` : tick aléatoire d'un bloc de plugin ; `"scheduled"` : après `monde:scheduleBlockUpdate`) | — |
| `EntityExplodeEvent` | oui (aucun bloc ne saute) | `getPosition()`, `getCause()`, `getBlockList()` | `setBlockList(blocs)` |
| `BlockBurnEvent` | oui (le bloc ne brûle pas) | `getBlock()`, `getSource()` (le feu) | — |
| `BlockSpreadEvent` | oui (rien ne se répand) | `getBlock()` (la place gagnée), `getSource()`, `getNewBlock()` (ce qu'elle va devenir : feu, eau, lave) | — |
| `LootGenerateEvent` | oui (le coffre reste vide) | `getLootTable()` (`"village"`, `"desert_pyramid"`, `"shipwreck_treasure"`…), `getPosition()`, `getWorld()`, `getLoot()` | `setLoot(objets)` |
| `CreatureTickEvent` | non | `getEntities()` — chaque seconde, les créatures de plugin qui ont un `onTick` | — |
| `WorldLoadEvent` | non | `getWorld()`, `getCreated()` — un monde vient d'ouvrir (aussi à la fin d'un `server.worlds.reset`) | — |
| `WorldUnloadEvent` | non | `getWorld()` — un monde vient de fermer | — |
| `LeavesDecayEvent` | oui (la feuille reste) | `getBlock()` | — |
| `BlockFallEvent` | oui (le bloc ne tombe pas) | `getBlock()` (sable, gravier… qui va descendre) | — |
| `BlockGrowEvent` | oui (rien ne pousse) | `getBlock()` (le bloc tel qu'il sera : culture grandie, herbe étendue, canne plus haute) | — |
| `CreatureSpawnEvent`, `CreatureDamageEvent`, `CreatureDeathEvent`, `CreatureInteractEvent` | voir [Créer des créatures](#réagir-à-ce-qui-arrive-aux-créatures) | `getEntity()` rend une créature | — |
| `ProjectileHitEvent`, `ExplosionEvent` | voir [Tirer un projectile](#tirer-un-projectile-depuis-un-plugin) | | `setPower(n)` |

`getBlock()` renvoie un bloc : `bloc:getName()` (`"minecraft:stone"`), `bloc:getX()`,
`getY()`, `getZ()`, `getPosition()`, et son monde : `bloc:getWorldName()` (`"world"`, `"lobby"`)
ou `bloc:getWorld()` (l'objet monde). Un plugin de protection sait ainsi dans quel monde un
bloc est cassé, brûle ou saute, même quand aucun joueur n'y est pour rien. `getItem()` et `getDrops()` renvoient des tables
`{ name = "minecraft:stone", count = 3 }`. Les causes de dégâts sont dans
`EntityDamageEvent.CAUSE_FALL`, `CAUSE_VOID`, `CAUSE_ENTITY_ATTACK`, `CAUSE_SUICIDE`
(`/kill`), `CAUSE_CUSTOM` (vie changée par un plugin), `CAUSE_STARVATION` (faim),
`CAUSE_MAGIC` (poison, effets), `CAUSE_FIRE_TICK` (en feu), `CAUSE_FIRE` (bloc de magma),
`CAUSE_DROWNING` (noyade), `CAUSE_CONTACT` (cactus, buisson de baies) et
`CAUSE_SUFFOCATION` (la tête dans un bloc).

Un événement que personne n'écoute ne coûte rien au serveur. Les plugins tournent sur leur
propre fil : si tous les écouteurs d'un événement n'ont pas répondu en 150 ms, le serveur
continue comme si personne n'écoutait (il ne reste jamais bloqué). Deux exceptions, que le
serveur peut finir après coup : un message de chat (`PlayerChatEvent`) attend la réponse pour
suivre sa mise en forme ou son annulation, et l'ouverture d'un coffre ou de tout autre bloc à
écran (`InventoryOpenEvent`) attend aussi : l'écran ne s'ouvre que si aucun plugin ne l'a
annulée. Elle est abandonnée si, entre-temps, le joueur s'est éloigné de plus de 8 blocs, a
changé de monde, est mort, a ouvert autre chose ou si le bloc a changé, ou sans réponse au
bout de 10 s. Le déplacement
(`PlayerMoveEvent`) ne part qu'au changement de bloc, pour rester supportable.

### Dégâts et messages de mort

```lua
local Regles = {}

-- Pas de dégâts de chute, et les coups entre joueurs divisés par deux
function Regles:onEntityDamage(event)
  if event:getCause() == EntityDamageEvent.CAUSE_FALL then
    event:cancel()
  elseif event:getDamager() then
    event:setBaseDamage(event:getBaseDamage() / 2)
  end
end

-- Un message de mort maison
function Regles:onPlayerDeath(event)
  event:setDeathMessage("§c☠ " .. event:getPlayer():getName() .. " §7n'a pas survécu.")
end

server.registerEvents(Regles)
```

Pour couper une mécanique sur tout le serveur (toute la chute, tout le combat entre
joueurs), un réglage suffit : `pvp=off` dans `server.properties`, `fall-damage: false` dans
la section `gameplay` de `basalt.yml` (voir [INSTALLER.md](INSTALLER.md#régler-le-serveur)).

## L'objet joueur

Les événements qui concernent un joueur le donnent avec `event:getPlayer()`, un objet `joueur`. On peut aussi
l'obtenir avec `server.getPlayer(pseudo)` (ou `nil` s'il n'est pas en jeu ; les majuscules
ne comptent pas) et `server.getOnlinePlayers()` (la liste de tous les joueurs en jeu).

| Lecture | Modification | Donnée |
|---|---|---|
| `joueur:getName()` ou `joueur.name` | — | pseudo du compte |
| `joueur:getDisplayName()` | `joueur:setDisplayName(texte)` | nom montré dans le chat et les messages |
| `joueur:getNameTag()` | `joueur:setNameTag(texte)` | texte au-dessus de la tête, vu par les autres joueurs (pseudo par défaut). Couleurs `§` et icônes du pack permises, `\n` pour une 2e ou 3e ligne (128 caractères au plus) ; changé chez eux aussitôt |
| | `joueur:setProperty(nom, n)` | propriété de joueur déclarée par `server.playerProperties.define` (voir [Propriétés de joueur](#propriétés-de-joueur)) : un entier, ramené dans ses bornes, que les packs de ressources lisent ; changé aussitôt chez lui et chez ceux qui le voient |
| `joueur:getScoreTag()` | `joueur:setScoreTag(texte)` | ligne sous le pseudo (score, vie, grade…), vue par les autres joueurs ; vide par défaut, `""` la retire. Couleurs `§` permises (128 caractères au plus) ; changée chez eux aussitôt. Non sauvegardée : à remettre à chaque connexion |
| `joueur:getGamemode()` | `joueur:setGamemode(n)` | mode de jeu : `GameMode.SURVIVAL` (0), `CREATIVE` (1), `ADVENTURE` (2), `SPECTATOR` (3) |
| `joueur:getHealth()` | `joueur:setHealth(n)` | vie (de 0 à la vie maximale ; à 0, le joueur meurt) |
| | `joueur:damage(n)` | blesse le joueur comme un coup : son armure, ses effets et les écouteurs de dégâts comptent |
| `joueur:getMaxHealth()` | `joueur:setMaxHealth(n)` | vie maximale (20 par défaut) |
| `joueur:getAbsorption()` | | cœurs jaunes de l'effet `absorption` (4 points par niveau) : les coups les usent avant la vie ; ils disparaissent à la fin de l'effet |
| `joueur:getFood()` | `joueur:setFood(n)` | faim, de 0 à 20 |
| `joueur:getXpLevel()` | `joueur:setXpLevel(n)` | niveau d'expérience |
| `joueur:getXpProgress()` | `joueur:setXpProgress(n)` | progression vers le niveau suivant, de 0 à 1 |
| `joueur:getPosition()` → `x, y, z` | `joueur:teleport(x, y, z)`, `joueur:teleport(x, y, z, lacet, tangage)` | position **des pieds** (`teleport(joueur:getPosition())` ne déplace pas). Avec le lacet (0 sud, 90 ouest, 180 nord, -90 est) et le tangage (-90 en haut, 90 en bas, 0 par défaut), le joueur regarde aussi dans cette direction (point d'apparition tourné vers quelque chose) |
| `joueur:getFirstPlayed()` | — | première visite (secondes, comme `server.time()`) |
| `joueur:isOnline()` | — | `true` tant que le joueur est en jeu |

Actions : `joueur:sendMessage(texte)`, `joueur:kick(raison)`, `joueur:save()`,
`joueur:give(objet, quantité)`, `joueur:setItemInHand(objet, quantité)` (remplace l'objet tenu
en main ; sans objet, la main se vide). Les deux acceptent des options pour donner à l'objet un
nom et une description, qu'il garde ensuite partout (coffres, sol, sauvegardes) :

```lua
joueur:give("minecraft:diamond_sword", 1, {
  name = "§bLame du nord",
  lore = { "§7Forgée à l'enclume", "§7Ligne 2" },
})
```

Un nom fait 50 caractères au plus, une description 16 lignes au plus.

Effets : `joueur:addEffect(effet, secondes, niveau)`, `joueur:removeEffect(effet)` et
`joueur:clearEffects()`. Le niveau commence à 1 ; sans durée, l'effet dure 30 secondes.

```lua
joueur:addEffect("speed", 60, 2)        -- Vitesse II pendant une minute
joueur:addEffect("night_vision", 600)   -- Vision nocturne dix minutes
joueur:removeEffect("speed")
```

Les trente effets du jeu sont acceptés : `speed, slowness, haste, mining_fatigue, strength,
instant_health, instant_damage, jump_boost, nausea, regeneration, resistance,
fire_resistance, water_breathing, invisibility, blindness, night_vision, hunger, weakness,
poison, wither, health_boost, absorption, saturation, levitation, fatal_poison,
conduit_power, slow_falling, bad_omen, village_hero, darkness`.

- Le jeu affiche chaque effet (icône, particules, décompte) et applique lui-même ceux du
  déplacement et de la vue : vitesse, lenteur, saut, lévitation, chute lente, vision
  nocturne, cécité, nausée, obscurité, hâte.
- Le serveur applique ceux de la vie et des coups : régénération, poison, flétrissement,
  soin et dégâts instantanés, faim, satiété, force (+3 par niveau), faiblesse (−4),
  résistance (−20 % de dégâts par niveau).
- Les autres ne font encore que s'afficher : absorption, bonus de vie, résistance au feu,
  respiration aquatique, invisibilité (les autres joueurs vous voient toujours : pour cacher
  un joueur, `joueur:setVanished(true)` ou `joueur:hidePlayer(autre)`).
- La mort efface tous les effets ; ils ne survivent pas à une déconnexion.

Élan, recul et visibilité :

```lua
joueur:setMotion(0, 1.2, 0)        -- un élan (blocs par tick) : tremplin, boule de feu de BedWars
joueur:launch(1.5, 0.5)            -- vers où il regarde, avec 0,5 de hauteur en plus
joueur:hidePlayer(autre)           -- l'autre disparaît de son écran (Hide and Seek, spectateurs)
joueur:showPlayer(autre)
joueur:canSee(autre)               -- false s'il lui est caché, ou caché à tous
joueur:setVanished(true)           -- caché à tous les autres ; isVanished()
joueur:setImmobile(true)           -- figé sur place (compte à rebours, arrivée) ; isImmobile()
joueur:setInputPermission("camera", false) -- ne tourne plus la tête ; hasInputPermission("camera")
joueur:setSwimPose(true)           -- couché comme à la nage, même hors de l'eau (vu de tous)
```

`joueur:setImmobile(true)` fige le joueur sans rien afficher (pas d'icône d'effet ni de zoom,
contrairement à la lenteur) : son jeu ne le laisse plus avancer, sauter ni s'accroupir, mais il
tourne encore la tête. `setImmobile(false)` le libère. Cela ne survit pas à une déconnexion.

`joueur:setInputPermission(commande, permise)` bloque (`false`) ou rend (`true`) une commande de
son jeu, comme `/inputpermission` de Minecraft : une cinématique, un dialogue filmé, une épreuve
sans saut. Les commandes : `camera` (tourner la tête), `movement` (tous les déplacements),
`lateral_movement`, `move_forward`, `move_backward`, `move_left`, `move_right`, `sneak`, `jump`,
`mount` et `dismount`. Chacune se bloque et se rend séparément.
`joueur:hasInputPermission(commande)` dit si elle est permise. Ces blocages ne survivent ni à une
déconnexion, ni à un transfert vers un autre serveur ; ils restent après une mort ou un changement
de monde : le plugin doit rendre ce qu'il a bloqué.

`joueur:setSwimPose(true)` le couche comme à la nage, même hors de l'eau, pour lui et pour ceux
qui le voient (joueur à terre, passage où il rampe). Sa zone de coups devient celle d'un nageur
(0,6 bloc de haut) : on le vise couché, pas debout. `setSwimPose(false)` le relève. Cela ne survit
pas à une déconnexion.

Un joueur caché ne peut pas être frappé par celui qui ne le voit pas. Ce qu'un joueur cache,
et le fait d'être caché, cessent à sa déconnexion.

Le recul des coups entre joueurs se règle pour tout le serveur (`knockback`,
`knockback-vertical` et `hit-delay`, section `players` de `basalt.yml`) ou coup par coup dans
`EntityDamageByEntityEvent` : `event:setKnockback(0.6)`, `event:setKnockbackVertical(0.35)`
(0 : pas de recul).

Regard et main : `joueur:getItemInHand()` (nom de l'objet tenu, vide si la main est vide),
`joueur:getItemInHandName()` (le nom propre à cet objet, donné à l'enclume ou par un plugin ;
vide s'il n'en a pas), `joueur:getItemInHandLore()` (ses lignes de description, dans une table),
`joueur:getYaw()`, `joueur:getPitch()`, et `joueur:getDirection()` qui renvoie le décalage
`dx, dy, dz` de la direction regardée parmi les six.

### Particules, sons, titres et armure

De quoi faire des cosmétiques : traînées, effets, annonces à l'écran, pièces d'armure.

| | | |
|---|---|---|
| Particule | `joueur:spawnParticle(nom, x, y, z, options)` | visible de ce joueur seulement ; sans position, à ses pieds |
| | `monde:spawnParticle(nom, x, y, z, options)` | pour tous les joueurs du monde à moins de 64 blocs |
| Son | `joueur:playSound(nom, volume, hauteur, x, y, z)` | entendu de ce joueur seulement ; volume et hauteur valent 1, la position est la sienne |
| | `monde:playSound(nom, x, y, z, volume, hauteur)` | pour tous les joueurs du monde à moins de 64 blocs |
| | `joueur:stopSound(nom)` | coupe ce son chez ce joueur (musique d'un lobby avant un transfert, disque…) ; sans nom, tous ses sons et sa musique |
| Titre | `joueur:sendTitle(titre, sous-titre, durées)` | au milieu de l'écran ; durées en secondes : `{ fadeIn = 0.5, stay = 3.5, fadeOut = 1 }` |
| | `joueur:sendActionBar(texte)` | au-dessus de la barre d'objets |
| | `joueur:sendTip(texte)` | astuce brève au-dessus de la barre d'objets ; ne remplace ni le titre ni la barre d'action, et un pack de ressources peut la redessiner (binding `#tip_text` du HUD) |
| | `joueur:clearTitle()` | efface le titre affiché |
| Heure | `joueur:setTime(ticks)` | heure du jour vue par ce joueur seul (0 à 24000 : 1000 matin, 6000 midi, 13000 soir, 18000 minuit) ; ni le cycle du monde, ni `/time`, ni `monde:setTime` ne la remplacent chez lui ; `joueur:setTime(nil)` lui rend l'heure du monde |
| Armure | `joueur:getArmor()` | table `{ helmet, chestplate, leggings, boots }` de noms d'objets (texte vide : rien) |
| | `joueur:setArmor(case, objet, options)` | pose une pièce (mêmes options que `give`) ; sans objet, la case se vide |
| Identité | `joueur:getXuid()` | identifiant Xbox, qui ne change pas avec le pseudo ; vide si le compte n'est pas vérifié |
| Connexion | `joueur:getPing()` | ping du joueur en millisecondes (aller-retour entre le serveur et son jeu, lissé, mesuré toutes les 2 secondes) ; `nil` tant que la première mesure n'est pas revenue. Derrière `basalt proxy`, c'est le ping jusqu'au jeu du joueur, pas celui de la liaison avec le proxy |
| Skin | `joueur:getSkin()` | skin annoncé par son jeu à la connexion : `{ id, width, height, data, persona }`, où `data` est l'image brute (4 octets RGBA par point, ligne par ligne, `width × height × 4` octets) ; `nil` s'il n'en a pas annoncé. Un skin donné par un plugin (`setSkin`) n'y change rien |

Les noms de particules et de sons sont ceux des packs de ressources du jeu
(`minecraft:heart_particle`, `minecraft:villager_happy`, `random.orb`, `random.levelup`,
`note.pling`…) ou des vôtres. Un nom inconnu ne fait rien.

`options` (facultatif) donne des valeurs à la particule et la fait suivre quelqu'un :
`{ color = "#ff3030", size = 0.2, follow = joueur }`. Chaque nom devient `variable.<nom>`
dans le fichier de la particule : un nombre, une couleur (`"#rrggbb"`) ou un vecteur
(`{ x, y, z }`) ; `follow` accroche la particule à un joueur ou à une créature. Pour créer
votre propre particule dans un pack de ressources, voir « Créer sa propre particule » dans
[PACKS.md](PACKS.md).

```lua
-- Une traînée de cœurs derrière chaque joueur, deux fois par seconde (tous les 10 ticks)
server.getScheduler():scheduleRepeatingTask(function()
  for _, joueur in ipairs(server.getOnlinePlayers()) do
    local x, y, z = joueur:getPosition()
    server.getWorld(joueur:getWorld()):spawnParticle("minecraft:heart_particle", x, y + 0.2, z)
  end
end, 10)
```

`setArmor` remplace ce que le joueur portait, sans le lui rendre : gardez la pièce d'origine
(lue avec `getArmor`) si vous voulez la remettre. Pour conserver des données par joueur d'un
pseudo à l'autre, rangez-les sous `getXuid()` plutôt que sous `getName()`.

### Objets enchantés, taille, tableau latéral

`give`, `setItemInHand` et `setArmor` acceptent une option `enchants` : des noms d'enchantements
du jeu et leur niveau. L'objet brille et l'enchantement agit vraiment.

```lua
joueur:give("minecraft:diamond_sword", 1, { name = "§bLame", enchants = { sharpness = 3, unbreaking = 1 } })
```

| | |
|---|---|
| `joueur:setScale(n)` | taille du joueur (1 : normale, de 0,1 à 10) ; sa zone de coups suit sa taille |
| `joueur:setSidebar(titre, lignes)` | tableau sur le côté de l'écran, 15 lignes au plus, toutes différentes |
| `joueur:clearSidebar()` | le retire |
| `joueur:setBossBar(titre, remplissage, couleur)` | barre en haut de l'écran ; remplissage de 0 à 1 ; couleur parmi `pink`, `blue`, `red`, `green`, `yellow`, `purple`, `white` |
| `joueur:clearBossBar()` | la retire |
| `joueur:setSkin(nom, { slim = true })` | donne au joueur le skin `resources/skins/<nom>.png` du plugin ; `slim` : bras fins |
| `joueur:setSkin({ width = 64, height = 64, data = points }, { slim = true })` | lui donne un skin dessiné par le plugin, sans fichier : `data` a la même forme que dans `joueur:getSkin()` (4 octets RGBA par point, ligne par ligne) ; 64 × 32, 64 × 64 ou 128 × 128 points |
| `joueur:setCape(nom)` | lui donne la cape `resources/capes/<nom>.png` (64 × 32) |
| `joueur:resetSkin()` | lui rend le skin et la cape de son jeu (avec `persona-skins: false` dans basalt.yml, le skin classique qui remplace un skin du créateur de personnage) |
| `server.setNpcSkin(pnj, nom)` | donne un skin du plugin à un PNJ ; sans nom, l'apparence par défaut |

| `joueur:addSkinPart(nom)` | ajoute au skin du joueur la pièce `resources/parts/<nom>.png` et `<nom>.geo.json` (chapeau, ailes, queue…), sans remplacer son skin ; huit pièces au plus |
| `joueur:removeSkinPart(nom)`, `joueur:clearSkinParts()` | retire une pièce, ou toutes |
| `joueur:canWearSkinParts()` | faux si son skin n'accepte pas de pièces (skin du créateur de personnage ou de la boutique, image autre que 64 × 64) |

**Pièces de skin.** Une pièce est une petite forme (export Blockbench « Bedrock Entity ») et son
image. Chaque os s'accroche à un os du personnage par son champ `parent` : `head`, `body`,
`leftArm`, `rightArm`, `leftLeg`, `rightLeg`, ou `cape` (l'os de la cape du jeu, sans rotation ; il se
soulève vers l'arrière quand le joueur court ou vole, pratique pour des ailes). Un os nommé comme un os du personnage et sans
cube (le squelette que Blockbench exporte avec la pièce) sert seulement de repère. L'image de
la pièce doit avoir la taille annoncée par sa forme (256 × 256 au plus).

Le jeu ne montre qu'une image et une forme par joueur : Basalt agrandit l'image du skin, range
celles des pièces en dessous et envoie le personnage entier suivi des os des pièces. Il faut
donc un skin ordinaire de 64 × 64 points. Pour un joueur dont le skin n'en accepte pas,
donnez-lui d'abord un skin avec `joueur:setSkin`, puis les pièces.

**Skins, capes et formes.** Rangez les images dans le dossier `resources/` du plugin :

```
plugins/MonPlugin/resources/skins/roi.png        64 × 32, 64 × 64 ou 128 × 128 points
plugins/MonPlugin/resources/skins/ange.png       image d'une forme sur mesure (512 × 512 au plus)
plugins/MonPlugin/resources/skins/ange.geo.json  la forme, au format du jeu (Blockbench l'exporte)
plugins/MonPlugin/resources/capes/rouge.png      64 × 32 points
```

Un fichier `.geo.json` du même nom que l'image donne au joueur un personnage sur mesure
(ailes, chapeau, queue…) : c'est la forme qui est employée, avec l'image comme texture.

À savoir :

- Le joueur voit son propre changement, comme les autres joueurs, sans que rien ne clignote.
  Seule exception : un jeu connecté sans compte Xbox et sans identité annoncée ne voit pas le sien.
- Un PNJ, ou un joueur dont le jeu n'avait donné aucun skin, réapparaît pour changer d'apparence.
- Si le jeu refuse un de ces skins, le serveur les retire tous et le signale dans le journal.

### Sauter, s'accroupir, parler

| Événement | Écouteur | Ce qu'il donne |
|---|---|---|
| `PlayerMountEvent` | `onPlayerMount` | `getPlayer()`, `getEntity()` : le joueur monte sur une créature |
| `PlayerDismountEvent` | `onPlayerDismount` | `getPlayer()`, `getEntity()` (`nil` pour un bateau) : le joueur descend, quelle qu'en soit la raison (bouton du jeu, accroupi, mort, ordre d'un plugin) |
| `PlayerToggleSneakEvent` | `onPlayerToggleSneak` | `getPlayer()`, `isSneaking()` : le joueur s'accroupit ou se relève |
| `PlayerJumpEvent` | `onPlayerJump` | `getPlayer()` : le joueur saute |
| `PlayerChatEvent` | `onPlayerChat` | en plus de `setMessage` : `setFormat("[VIP] {name}: {message}")` change la mise en forme (elle doit contenir `{message}`). Si le fil des plugins est occupé, le message attend leur réponse (10 s au plus) au lieu de partir sans leur mise en forme ni leur annulation |

| `PlayerMoveEvent` | `onPlayerMove` | `getPlayer()`, `getFrom()` et `getTo()` (chacun rend `x, y, z`) : le joueur a changé de bloc. Annulé (`event:cancel()`), le joueur est renvoyé à `getFrom()` : une zone interdite, une arène qu'on ne quitte pas. Part aussi à l'arrivée d'une perle de l'Ender et au saut d'un fruit de chorus (annulé : le joueur ne bouge pas) |

**Un plugin comme une classe (à la façon de PocketMine).** Le fichier principal peut rendre
une classe héritée de `PluginBase` ; Basalt en crée l'objet et appelle `onLoad`, puis
`onEnable` et `onDisable` le moment venu. Les événements vont dans un **écouteur** : une classe
héritée de `Listener`, dont le plugin inscrit un objet.

```lua
-- plugins/Boutique/src/main.lua
local Accueil = require("Accueil")
local Vente = require("Vente")
local Main = class(PluginBase)

function Main:onLoad()
  self.ventes = 0
end

function Main:onEnable()
  self:saveDefaultConfig()
  self.devise = self:getConfig():get("devise", "or")
  self:getLogger():info("Boutique prête")
  self:getServer():getPluginManager():registerEvents(Accueil(self), self)
  self:getServer():getCommandMap():register(Vente(self))
end

return Main
```

```lua
-- plugins/Boutique/src/Accueil.lua
local Accueil = class(Listener)

function Accueil:init(plugin) self.plugin = plugin end

function Accueil:onPlayerJoin(event)
  event:getPlayer():sendMessage("Bienvenue à la boutique")
end

return Accueil
```

```lua
-- plugins/Boutique/src/Vente.lua
local Vente = class(Command)

function Vente:init(plugin)
  Command.init(self, "vendre", "Vend un objet")       -- nom, description
  self.plugin = plugin
  self:setPermission("boutique.vendre", "true")       -- "op" par défaut ; "true" : tout le monde
  self:addOverload(Arg.item("objet"), Arg.int("nombre"):optional())
  self:addOverload(Arg.enum("action", { "ouvrir", "fermer" }), Arg.text("raison"):optional())
end

function Vente:execute(sender, args)
  if args.action then
    sender:sendMessage("Boutique : " .. args.action)
  else
    sender:sendMessage("Vendu : " .. (args.nombre or 1) .. " × " .. args.objet)
  end
end

return Vente
```

**Commandes.** Une commande est un objet d'une classe héritée de `Command`, inscrit par
`getCommandMap():register(...)`. Elle n'a pas à figurer dans `plugin.yml`. Chaque
`addOverload` décrit une forme de la commande avec les arguments du jeu, que le joueur voit
proposés et complétés pendant la frappe :

| Argument | Ce que le jeu accepte | Valeur reçue |
|---|---|---|
| `Arg.string(nom)` | un mot | texte |
| `Arg.int(nom)`, `Arg.float(nom)` | un nombre | nombre |
| `Arg.player(nom)` | un joueur (nom ou sélecteur) | texte |
| `Arg.text(nom)` | tout le reste de la ligne (en dernier) | texte |
| `Arg.block(nom)`, `Arg.item(nom)`, `Arg.biome(nom)` | un bloc, un objet, un biome du jeu | texte |
| `Arg.enum(nom, { "a", "b" })` | un choix parmi ces mots | le mot choisi |

| `Arg.type({ ... })(nom)` | un type à soi (voir ci-dessous) | ce que rend sa fonction |

Pour créer son propre type d'argument, `Arg.type` prend ce que le jeu doit proposer (`base` :
un des types ci-dessus, ou `choices` : une liste de mots) et une fonction `parse(mot, sender)`
qui transforme le mot tapé en la valeur voulue ; si elle rend `nil`, le mot ne convient pas et
la forme n'est pas retenue :

```lua
local Kit = Arg.type({
  choices = { "guerrier", "archer" },
  parse = function(mot, sender) return kits[mot] end,     -- execute reçoit le kit lui-même
})
local JoueurEnLigne = Arg.type({
  base = "player",
  parse = function(nom) return server.getPlayer(nom) end,  -- un joueur connecté, sinon refus
})

self:addOverload(Kit("kit"), JoueurEnLigne("cible"):optional())
```

Les choix d'un type peuvent changer en cours de route : `Kit:setChoices({ "guerrier", "mage" })`
les remplace dans toutes les commandes qui emploient ce type, et le jeu des joueurs connectés
reçoit aussitôt la nouvelle liste (`Kit:getChoices()` rend la liste en cours).

`:optional()` rend un argument facultatif (les facultatifs viennent après les obligatoires).
À l'exécution, Basalt choisit la forme qui correspond à ce qui a été tapé et appelle
`execute(sender, args)` : `args.nom` donne chaque argument par son nom, déjà converti, et
`args.raw` les mots tels que tapés. Si aucune forme ne correspond, l'usage est rappelé et
`execute` n'est pas appelée. `sender` est le joueur, ou la console (`sender:getName()` rend
`CONSOLE`). La permission est vérifiée par le serveur avant l'appel, et la commande n'est
proposée qu'aux joueurs qui l'ont.

Le plugin lui-même n'écoute aucun événement : une méthode `onPlayerJoin` écrite dans `Main`
n'est pas appelée, et Basalt le signale au chargement (de même pour `onCommand`, qui
n'existe pas). `registerEvents` refuse tout ce qui n'est pas un objet d'une classe héritée
de `Listener`.

| Méthode | Rôle |
|---|---|
| `onLoad()`, `onEnable()`, `onDisable()` | chargement, mise en route, arrêt |
| `self:getName()`, `self:getDescription()` | le nom, et la fiche (`getVersion()`, `getAuthors()`…) |
| `self:getLogger()` | journal : `info`, `notice`, `debug`, `warning`, `error`, `critical` |
| `self:getServer()` | `server` ; `getPluginManager():registerEvents(écouteur, self)` inscrit un écouteur, `getCommandMap():register(commande)` une commande (`self:registerEvents(…)` et `self:registerCommand(…)` en plus court) |
| `self:getConfig()` | réglages de `config.yml` : `get(clé, défaut)`, `getNested("prix.pain", défaut)`, `exists(clé)`, `getAll()` ; `reloadConfig()` les relit |
| `self:saveDefaultConfig()`, `self:saveResource(nom)` | copie un fichier de `resources/` vers les données du plugin |
| `self:getDataFolder()` | dossier des données du plugin |
| `self:getScheduler()` | le planificateur, en ticks (voir [Tâches planifiées](#tâches-planifiées)) |
| `Main.getInstance()` | l'objet du plugin, depuis un autre fichier |

Ce style est facultatif : un plugin écrit avec `server.registerEvents({ ... })` et
`server.command(...)` marche comme avant. Différences avec PocketMine : les méthodes d'un
écouteur s'appellent `on` suivi du nom de l'événement (pas de type à déclarer sur le
paramètre), et les fichiers se chargent avec `require("Nom")` plutôt que par espaces de noms.

`config.yml` accepte maintenant des sections : une clé sans valeur suivie de lignes en retrait
est rendue comme une table (`prix:` puis `  pain: 3` donne `config.prix.pain`).

**Classes.** `class()` crée une classe, `class(Parente)` une classe qui en hérite :

```lua
local Module = class()
function Module:init(nom) self.nom = nom end          -- appelée à la création
function Module:onEnable() server.log(self.nom .. " prêt") end

local Accueil = class(Module)                          -- hérite de onEnable
function Accueil:init(nom, message)
  Accueil.super.init(self, nom)                        -- la méthode de la classe parente
  self.message = message
end
function Accueil:onPlayerJoin(event)
  event:getPlayer():sendMessage(self.message)
end

server.registerEvents(Accueil("Accueil", "Bienvenue !"))   -- un objet comme écouteur
```

`server.registerEvents` branche les méthodes `on…` de l'objet, de sa classe et de ses classes
parentes ; chacune reçoit l'objet dans `self`. `objet:is(Classe)` dit si un objet est de cette
classe ou d'une classe qui en hérite. Côté vitesse, rien à craindre : une méthode héritée est
cherchée une seule fois puis rangée dans la classe, et les écouteurs sont relevés une fois à
l'inscription, si bien que chaque événement appelle directement la fonction. Seule règle :
définissez les méthodes d'une classe avant de créer et d'utiliser ses objets.

`PlayerMoveEvent` ne part que lorsque le joueur change de bloc, jamais à chaque mouvement :
c'est quelques fois par seconde pour un joueur qui marche. N'y faites rien de lourd, il est
appelé pour tous les joueurs en mouvement.

### PNJ, familiers et montures

| | |
|---|---|
| `server.lookNpc(nom, direction, inclinaison)` | tourne le regard d'un PNJ, en degrés |
| `NpcInteractEvent` (`onNpcInteract`) | un joueur clique ou frappe un PNJ : `getPlayer()`, `getNpc()` (son nom), `getAction()` (`"interact"` ou `"attack"`) |
| `creature:teleport(x, y, z, direction)` | déplace une créature ; la `direction` (lacet en degrés : 0 sud, 90 ouest, 180 nord, 270 est) est facultative et la tourne |
| `creature:follow(joueur)` | familier : la créature suit ce joueur et réapparaît près de lui s'il la distance ; `creature:follow(nil)` la libère. Enregistré avec la créature |
| `creature:rideOn(joueur, place)` | pose la créature sur ce joueur : sur sa tête par défaut, ou à la `place` donnée depuis ses yeux (`{ x = 0.4, y = -0.2, z = 0 }` pour l'épaule) ; `creature:rideOn(nil)` la repose à terre. Portée, elle ne bouge plus d'elle-même et ne peut pas être frappée |
| `creature:setStatic(true)` | créature immobile : ni IA, ni gravité, ni recul. Elle reste où on la met, même en l'air, et ne bouge plus que par `teleport` (PNJ, coffre, décor) ; `setStatic(false)` lui rend sa vie. Enregistré avec la créature ; `isStatic()`. Un joueur mis en selle par `setRider` sur une créature immobile ne la dirige pas : il y reste assis, le corps et les jambes tournés dans le sens de la créature (seule sa tête tourne, d'un quart de tour de chaque côté) |
| `creature:setRiderLook(degrés)` | sur une créature immobile montée (siège) : jusqu'où le cavalier tourne la tête, en degrés de chaque côté. 90 par défaut (un quart de tour) ; 180 : il regarde tout autour (siège de navette, de manège, d'observatoire). Pas enregistré avec la créature |
| `creature:setHitbox(largeur, hauteur)` | change sa boîte de coups et de collision, en blocs (ex. `0.6, 0.6` pour une créature couchée) ; envoyée tout de suite aux joueurs qui la voient, qui la visent alors à cette taille. `setHitbox()` rend celle de sa fiche (`hitbox`) ou de son espèce. Pas enregistrée avec la créature |
| `creature:setYaw(degrés)` | tourne la créature : 0 = sud, 90 = ouest, 180 = nord, 270 = est, comme le yaw des joueurs. Avec `setStatic(true)`, elle garde cette orientation (décor, coffre, PNJ tourné vers une allée). Enregistré avec la créature |
| `creature:playAnimation(animation, options)` | le jeu de ceux qui la voient joue une animation de son pack de ressources (`"animation.monserveur.gardien.frappe"`) : coup, cri, saut d'un boss. Options : `nextState` (état du contrôleur d'animation où aller ensuite), `stopWhen` (expression molang qui l'arrête ; par défaut, sa fin), `controller` (contrôleur qui la joue), `blendOut` (fondu de sortie en secondes). Rien n'est enregistré : un joueur qui arrive après ne la voit pas. Voir « Lui donner sa propre apparence » |
| `creature:setInvisible(true)` | le jeu ne dessine plus la créature (son cavalier reste visible) ; `setInvisible(false)` la montre de nouveau. Enregistré avec la créature ; `isInvisible()`. Avec `setStatic(true)` et `setRider(joueur)`, elle fait un siège : voir l'exemple plus bas |
| `creature:setVariant(n)` | donne à la créature la variante `n` (entier), que le jeu lit en `query.variant`. Un modèle de pack (`ownModel`) peut s'en servir pour choisir, parmi plusieurs, sa texture, sa forme ou ses accessoires (des PNJ tous différents avec une seule créature). Envoyée tout de suite à ceux qui la voient et enregistrée avec la créature ; `getVariant()` |
| `creature:hurt()` | joue l'effet d'un coup reçu (la créature rougit) chez ceux qui la voient, sans dégâts : pour des coups que le plugin règle lui-même (`setHealth` ne montre rien) |
| `creature:setEquipment(case, objet)` | ce que la créature porte, vu par les joueurs : `"hand"` (main), `"offhand"` (seconde main : bouclier, totem…), `"head"`, `"chest"`, `"legs"`, `"feet"` ; un objet (`server.item(...)`) ou un nom (`"minecraft:iron_helmet"`) ; `nil` vide la case. Une fois posé, il remplace ce que l'espèce tient d'habitude (hache du vindicateur…). Purement visuel : ni dégâts ni protection en plus. Pas enregistré avec la créature. Une créature au modèle personnalisé ne dessine l'armure que si son modèle la prévoit |
| `creature:setViewDistance(blocs)` | les joueurs la voient jusqu'à cette distance (de 0 à 512 blocs ; 0 : la distance ordinaire, 80 blocs) : un boss, un repère, une icône à voir de loin. Seulement dans les chunks que le joueur a reçus (sa distance de vue). Une telle créature reste en mémoire tant qu'un joueur est à sa portée. Enregistré avec la créature ; `getViewDistance()` |
| `creature:setInteractText("Ouvrir")` | bouton d'interaction que le jeu montre quand on la vise au doigt ou à la manette (au clavier : clic droit) ; il déclenche `CreatureInteractEvent`. `""` le retire ; `getInteractText()` |
| `creature:setPersistent(false)` | créature de passage : jamais enregistrée dans le monde. Elle disparaît à l'arrêt du serveur ou quand plus aucun joueur n'est près d'elle ; au plugin de la recréer (familier, cosmétique) |
| `joueur:isRiding()` | vrai s'il est en selle ou dans un bateau |
| `server.entities.spawn(nom, x, y, z)`, `monde:spawnEntity(…)` | rendent la créature : ses ordres (`teleport`, `follow`, `rideOn`, `setRider`, `setPersistent`, `remove`…) sont utilisables tout de suite |
| `monde:getEntities(sorte)` | les créatures du monde, toutes ou d'une sorte (`"minecraft:pig"`, ou le nom d'une créature de plugin) ; photo du début du tick |
| `joueur:isFlying()`, `joueur:isOnGround()` | en vol (créatif, spectateur, ou vol permis) ; les pieds sur un bloc |
| `joueur:setOffhandPlacing(true)`, `getOffhandPlacing()` | pose depuis la seconde main, pour un rush : avec un objet qui ne se pose pas en main (épée, outil, main vide), un clic droit sur un bloc pose le bloc tenu dans la seconde main (ce que fait l'objet de la main passe avant : seau, briquet, coffre…). Éteinte par défaut, comme dans le jeu. Le jeu Bedrock refuse un bloc dans la seconde main par l'inventaire : le plugin l'y met avec `joueur:getOffHandInventory():setItem(0, objet)` (ou `/replaceitem`). Le jeu ne dessine pas ce bloc d'avance : il apparaît après l'aller-retour réseau |
| `joueur:setAllowFlight(true)`, `getAllowFlight()` | vol permis en survie ou en aventure (lobby, avantage VIP) : double saut pour s'envoler, pas de dégâts de chute en vol, et le contrôle du vol le laisse tranquille. `false` le fait redescendre |
| `creature:setRider(joueur)` | met ce joueur en selle ; `creature:setRider(nil)` le fait descendre. Le cavalier dirige la créature, quelle que soit son espèce, sans selle ni dressage |

Les créatures viennent des événements (`CreatureSpawnEvent` par exemple) : gardez celle que
vous venez de faire apparaître pour lui donner des ordres ensuite.

Un siège (banc, chaise) : une créature invisible et immobile sous le joueur, retirée quand il
se lève (`PlayerDismountEvent`, bouton du jeu ou accroupi). Le joueur assis garde le corps
tourné dans le sens de la créature : tournez-la avec `teleport` vers l'avant du siège.

```lua
local Siege = {}
function Siege:onPlayerInteract(event)
  local b = event:getBlock()
  if event:getAction() ~= PlayerInteractEvent.RIGHT_CLICK_BLOCK or not b:getName():find("stairs") then return end
  local j = event:getPlayer()
  if j:isRiding() then return end
  -- le cochon porte son cavalier à 0,63 bloc : la place assise est à mi-hauteur de la marche
  local c = b:getWorld():spawnEntity("minecraft:pig", b:getX() + 0.5, b:getY() - 0.1, b:getZ() + 0.5)
  c:setStatic(true); c:setInvisible(true); c:setPersistent(false)
  c:teleport(b:getX() + 0.5, b:getY() - 0.1, b:getZ() + 0.5, 180) -- assis face au nord
  c:setRider(j)
  event:cancel()
end
function Siege:onPlayerDismount(event)
  local c = event:getEntity()
  if c and c:isInvisible() and c:isStatic() then c:remove() end
end
server.registerEvents(Siege)
```

### Parler aux autres plugins, lancer une commande

`server.sendPluginMessage(canal, texte)` envoie un message à tous les plugins : ceux qui
écoutent `PluginMessageEvent` (`onPluginMessage`) le reçoivent juste après, avec
`getSender()` (le plugin qui l'envoie), `getChannel()` et `getData()`. Le contenu est un
texte, à vous d'en choisir la forme. C'est ce qui permet à une boutique de demander un retrait
à un plugin d'économie :

```lua
-- Boutique
server.sendPluginMessage("economie:retirer", joueur:getName() .. ";50")

-- Économie
function Eco:onPluginMessage(event)
  if event:getChannel() == "economie:retirer" then
    local pseudo, montant = event:getData():match("^(.-);(%d+)$")
    -- …
  end
end
```

### Créer ses propres événements

Comme sur PocketMine, un plugin peut lancer ses propres événements. Les autres plugins (et
lui-même) les écoutent comme ceux du jeu, avec les priorités, l'annulation et
`handleCancelled`. `server.callEvent(nom, champs, annulable)` appelle **tout de suite** tous
les écouteurs, par ordre de priorité, et rend l'événement tel qu'ils l'ont laissé :

```lua
-- Boutique : lance ShopBuyEvent avant de vendre
local ev = server.callEvent("ShopBuyEvent", { player = joueur, price = 50, item = "pain" }, true)
if ev:isCancelled() then
  joueur:sendMessage("§cAchat refusé")
else
  vendre(joueur, ev:getItem(), ev:getPrice())
end

-- Promotions (un autre plugin) : écoute ShopBuyEvent comme un événement du jeu
local Promo = {}
function Promo:onShopBuy(event)
  event:setPrice(event:getPrice() // 2)
  if event:getPlayer():getName() == "Tricheur" then event:cancel() end
end
server.registerEvents(Promo)
```

- Le nom finit par `Event` et commence par une majuscule (64 caractères au plus). On
  l'écoute avec `onShopBuy` (dans `registerEvents`) ou
  `server.registerEvent("ShopBuyEvent", fonction, priorité, handleCancelled)`. Un nom du
  jeu (`PlayerJoinEvent`…) est refusé : seul le serveur lance ceux-là ; un nom à deux lettres
  près d'un événement du jeu aussi (`PlayerJionEvent` est pris pour une faute de frappe).
- Les champs se lisent avec `get<Champ>` (ou `is<Champ>` pour un oui/non) et se changent
  avec `set<Champ>` : `price` donne `getPrice()` et `setPrice(60)`. `event:get("price")`,
  `event:set("price", 60)` et `event:getFields()` marchent aussi. `event:getSender()` dit
  quel plugin l'a lancé.
- Les valeurs : textes, nombres, oui/non, tables, et joueurs (rendus en objets `Player`).
- `annulable` vaut `false` par défaut : `event:cancel()` est alors refusé.
- Un écouteur peut lancer un autre événement de plugin (8 niveaux au plus). Un plugin qui est
  déjà en train de tourner n'est pas rappelé par un autre plugin ; ses propres écouteurs, eux,
  sont appelés par `callEvent` dans le plugin qui le lance, après ceux des autres plugins de
  la même priorité.

`server.dispatchCommand("give Steve diamond 3")` lance une commande comme depuis la console.

### Commandes tapées en jeu

Une commande de plugin se lance depuis la console, ou en jeu par un joueur (`/expulser Léa`).
La fonction reçoit les arguments puis le joueur qui l'a tapée — `nil` depuis la console :

```lua
server.command("soin", function(args, joueur)
  if not joueur then server.log("À utiliser en jeu.") return end
  joueur:setHealth(joueur:getMaxHealth())
  joueur:sendMessage("§aVous voilà soigné.")
end)
```

Si la commande porte une `permission` dans `plugin.yml`, le serveur la vérifie avant d'appeler
le plugin ; un joueur qui ne l'a pas reçoit un refus. Sans permission déclarée, tout le monde
peut la lancer.

### Le monde : lire et poser des blocs

Comme `World` dans PocketMine, `server.getWorld()` donne accès aux blocs :

```lua
local world = server.getWorld()
local bloc = world:getBlock(x, y, z)              -- bloc:getName(), bloc:getState(), bloc:getX()…
world:setBlock(x, y, z, "minecraft:stone")        -- un nom, un état (entier) ou un bloc
local etats = world:getBlocks(x1, y1, z1, x2, y2, z2)
world:setBlocks({ x, y, z, etat, x, y, z, etat })  -- beaucoup de blocs en une fois
```

| Fonction | Rôle |
|---|---|
| `world:getBlock(x, y, z)` | le bloc à cette position : `getName()`, `getState()`, `getX()`, `getY()`, `getZ()` |
| `world:getBlockState(x, y, z)` | son état seulement (plus rapide) |
| `world:getBlocks(x1, y1, z1, x2, y2, z2)` | états de tout un volume (1 000 000 de blocs au plus), dans une table plate rangée par y, puis x, puis z |
| `world:setBlock(x, y, z, bloc)` | pose un bloc |
| `world:setBlocks(t)` | pose beaucoup de blocs : `t` = `{ x, y, z, état, x, y, z, état, … }` (1 000 000 au plus) |
| `server.blockState(nom)` | état par défaut d'un bloc (`"stone"` ou `"minecraft:stone"`), ou un état précis (`"minecraft:sweet_berry_bush[growth=3]"`, `"minecraft:lantern[hanging=true]"` : `true`/`false` valent `1`/`0` ; un bloc créé à états : `"monserveur:fourneau[basalt:facing=2]"`) ; nil s'il n'existe pas |
| `server.blockName(état)` | nom du bloc d'un état |

Un **état** est un entier qui désigne un bloc avec toutes ses propriétés (orientation d'un
escalier, couleur de la laine…) : c'est ce qu'il faut garder pour recopier un bloc à
l'identique. Un nom désigne le bloc dans son état par défaut.

La lecture voit le monde tel qu'il était au début de l'appel. Les blocs posés sont appliqués
par le serveur à la fin de l'appel et visibles dès l'appel suivant. Les joueurs les reçoivent
tout de suite : bloc par bloc jusqu'à 512 blocs changés, puis un paquet par sous-chunk
(16 × 16 × 16) touché jusqu'à 16 384 blocs. Au-delà, les chunks entiers sont renvoyés par la
file d'envoi de chaque joueur et peuvent arriver quelques ticks plus tard : pour un changement
qu'on doit voir à un moment précis (un sol de mini-jeu), restez sous 16 384 blocs par appel.

Un appel qui dure plus d'un quart de seconde est interrompu (voir
[Un plugin ne peut pas bloquer le serveur](#un-plugin-ne-peut-pas-bloquer-le-serveur)). Pour
un très grand nombre de blocs, travaillez par tranches : une tâche à chaque tick
(`server.getScheduler():scheduleRepeatingTask(fonction, 1)`) qui traite des blocs tant que `server.millis()` n'a pas
avancé de quelques millièmes de seconde, puis reprend au tick suivant. C'est ce que fait le
plugin d'exemple EasyEdit (`examples/plugins/EasyEdit`, fichier `src/editor.lua`) : un `/set` de
plusieurs millions de blocs avance sans jamais bloquer le serveur ni être interrompu.

Comme WorldEdit dans le jeu, les blocs posés par un plugin ne déclenchent pas l'écoulement
de l'eau et de la lave : une source posée par un plugin reste immobile jusqu'à ce qu'un
joueur modifie un bloc à côté. Un coffre posé par un plugin est vide ; un coffre de
structure (village, temple, mine) reçoit son butin à sa première ouverture, même si le
plugin l'a lu entre-temps.

## Commandes

`server.command(nom, description, fonction)` ajoute une commande à la console
du serveur. Elle apparaît dans `help` avec sa description.

```lua
server.command("expulser", "expulse un joueur : expulser <pseudo> [raison]", function(args)
  if not args[1] then
    server.warn("usage : expulser <pseudo> [raison]")
    return
  end
  local cible = server.getPlayer(args[1])
  if not cible then
    server.warn(args[1] .. " n'est pas en jeu")
    return
  end
  local raison = table.concat(args, " ", 2)
  if raison == "" then raison = "Expulsé par un administrateur." end
  cible:kick(raison)
end)
```

- `args` est la liste des mots tapés après le nom : `expulser Bob trop bruyant`
  donne `{"Bob", "trop", "bruyant"}`.
- Le nom est mis en minuscules. Une barre oblique en tête (`/expulser`) est acceptée.
- Les commandes intégrées (`help`, `list`, `plugins`, `reload`, `motd`, `version`,
  `stop`) ne peuvent pas être remplacées.
- Si deux plugins déclarent le même nom, celui chargé en premier est utilisé.
- Les commandes des plugins se tapent en jeu (`/nom`) comme dans la console.

## Tâches planifiées

Comme dans PocketMine, un plugin planifie ses tâches avec le **planificateur** :
`self:getScheduler()` dans un plugin écrit en classe, `server.getScheduler()` partout
ailleurs (c'est le même). Les durées se comptent en **ticks** : le serveur en fait 20 par
seconde, donc 20 ticks font une seconde et 1 200 une minute.

| Fonction | Effet |
|---|---|
| `scheduleTask(tâche)` | lance la tâche au tick suivant |
| `scheduleDelayedTask(tâche, délai)` | une fois, dans `délai` ticks |
| `scheduleRepeatingTask(tâche, période)` | tous les `période` ticks, dès le tick suivant |
| `scheduleDelayedRepeatingTask(tâche, délai, période)` | dans `délai` ticks, puis tous les `période` ticks |
| `cancelAllTasks()` | annule toutes les tâches du plugin |
| `isQueued(tâche)` | vrai si la tâche attend de tourner |

Une tâche est un objet d'une classe héritée de `Task`, dont la méthode `onRun` fait le travail :

```lua
local Annonce = class(Task)

function Annonce:init(texte) self.texte = texte end

function Annonce:onRun()
  server.broadcast(self.texte)
end

-- facultatif : appelée quand la tâche est annulée
function Annonce:onCancel()
  server.log("Annonces arrêtées")
end

-- Toutes les 10 minutes
local handler = server.getScheduler():scheduleRepeatingTask(Annonce("Pensez à voter !"), 10 * 60 * 20)
-- plus tard : handler:cancel()
```

Pour une tâche courte, `ClosureTask(fonction)` en fait une tâche, et une simple fonction est
acceptée aussi. La fonction reçoit le `TaskHandler` de sa tâche, pour s'arrêter d'elle-même :

```lua
local s = server.getScheduler()
s:scheduleDelayedTask(ClosureTask(function() server.broadcast("Dans 5 secondes…") end), 100)

s:scheduleRepeatingTask(function(handler)
  -- s'arrête d'elle-même quand le serveur est vide
  if #server.getOnlinePlayers() == 0 then handler:cancel() end
end, 20)
```

Chaque fonction du planificateur rend un **`TaskHandler`** :

| Méthode | Rôle |
|---|---|
| `cancel()` | annule la tâche : elle ne tournera plus, et sa méthode `onCancel` est appelée |
| `isCancelled()` | vrai si elle est annulée, ou si une tâche à un coup a déjà tourné |
| `getTask()`, `getTaskId()`, `getTaskName()` | la tâche, son numéro, le nom de sa classe |
| `getDelay()`, `getPeriod()` | délai et période en ticks (0 : pas de répétition) |
| `isDelayed()`, `isRepeating()` | a-t-elle un délai, se répète-t-elle |
| `getOwnerName()` | le nom du plugin |

Dans la tâche, `self:getHandler()` rend son `TaskHandler` (`self:getHandler():cancel()` pour
s'arrêter) et `self:getTaskId()` son numéro. Une tâche déjà planifiée ne peut pas l'être une
seconde fois tant qu'elle n'est pas annulée ou finie. `reload` arrête toutes les tâches.

`server.afterSeconds` et `server.everySeconds`, les anciennes minuteries en secondes,
n'existent plus : un plugin qui les appelle reçoit une erreur qui renvoie ici.

## Bannissements

```lua
server.bans.add("Steve", "Triche au combat", 7 * 24 * 3600)   -- une semaine (sans durée : définitif)
server.bans.addIp("1.2.3.4", "Attaque")                     -- une adresse, ou le pseudo d'un joueur en jeu
joueur:ban("Killaura", 3600)                                -- le joueur, expulsé aussitôt
server.bans.remove("Steve") ; server.bans.removeIp("1.2.3.4")

server.bans.isBanned("Steve")      -- true / false (aussi isIpBanned(adresse))
server.bans.get("Steve")           -- { target, reason, by, expires } ou nil (aussi getIp)
server.bans.list()                 -- tous : { target, ip, reason, by, expires }
joueur:getAddress()                -- son adresse IP (aussi getIp())
```

`expires` est l'heure de fin en secondes (comme `server.time()`), `nil` pour un bannissement
définitif. Les bannissements sont ceux des commandes `/ban`, `/ban-ip`, `/pardon` et
`/pardon-ip` : une seule liste, enregistrée dans `banned-players.txt` et `banned-ips.txt`.
Ce qu'un plugin bannit porte « plugin <nom> » comme auteur. Pour partager les bannissements
entre plusieurs serveurs d'un réseau, un plugin peut les ranger dans une base MySQL et
refuser les joueurs dans `PlayerLoginEvent`.

## Requêtes HTTP

Un plugin peut joindre un site : livrer les achats d'une boutique (Tebex…), prévenir un salon
Discord par un webhook, envoyer des scores à un classement. La requête part sur un autre fil :
dans un écouteur, une commande ou une tâche planifiée, la fonction se met en pause jusqu'à la
réponse, puis reprend à la ligne suivante. Le serveur, lui, n'attend jamais.

```lua
-- Lire une API
local r = server.http.get("https://plugin.tebex.io/queue", { ["X-Tebex-Secret"] = cle })
if r.ok then
  local file = r:json()          -- la réponse lue en JSON (null devient nil)
  print(#file.players)
else
  server.warn("Tebex : " .. (r.error or ("code " .. r.status)))
end

-- Envoyer du JSON (une table est envoyée en JSON, avec Content-Type: application/json)
server.http.post("https://discord.com/api/webhooks/…", { content = "La partie commence !" })

-- Tout régler
local r = server.http.request({
  url = "https://exemple.fr/api/scores",
  method = "PUT",                         -- GET par défaut
  headers = { Authorization = "Bearer …" },
  body = server.json.encode({ joueur = "Steve", score = 12 }),
  timeout = 10,                           -- secondes, 30 au plus
})

-- Hors d'un écouteur (au chargement du plugin…) : une fonction reçoit la réponse plus tard
server.http.get("https://exemple.fr/motd", function(r)
  if r.ok then server.setMotd(r.body) end
end)
```

La réponse : `r.ok` (code 200 à 299), `r.status` (0 si la requête n'a pas abouti), `r.body`
(le texte reçu), `r.contentType`, `r.error` (la raison d'un échec : adresse introuvable, délai
dépassé…) et `r:json()`. `server.json.decode(texte)` et `server.json.encode(valeur)` lisent et
écrivent du JSON.

Garde-fous :

- `http://` et `https://` seulement ; les redirections ne sont pas suivies ; 30 secondes au
  plus ; réponse de 2 Mo au plus, corps envoyé de 1 Mo au plus ; 16 requêtes en cours au plus
  par plugin.
- Un plugin protégé ne joint pas cette machine ni le réseau local (tableau de bord, base de
  données, box…). Pour lui ouvrir une adresse locale : `http-hosts: [127.0.0.1:8080]` dans la
  section `plugins` de `basalt.yml`. Un plugin de confiance joint tout.
- `http: false` (section `plugins`) coupe toutes les requêtes des plugins.
- Les en-têtes et le corps ne passent jamais en clair dans la liste des programmes de la
  machine : une clé secrète n'est visible que du plugin.
- Les requêtes passent par `curl`, présent sur Linux, macOS et Windows 10 et suivants.

## Tâches asynchrones (AsyncTask)

Pour un long calcul (générer une carte, trier des milliers de scores, compresser des données),
une **AsyncTask** tourne sur un autre fil, comme dans PocketMine : le plugin continue de
répondre aux événements pendant ce temps.

La tâche vit dans **son propre fichier de `src/`**, qui rend sa classe : l'autre fil relit ce
fichier pour la recréer.

```lua
-- src/taches/premiers.lua
local Premiers = class(AsyncTask)

-- Sur le fil du plugin, à la création
function Premiers:init(max, joueur)
  self.max = max                       -- part sur l'autre fil
  self:storeLocal("joueur", joueur)    -- reste ici
end

-- Sur l'autre fil
function Premiers:onRun()
  local n = 0
  for i = 2, self.max do
    local premier = true
    for d = 2, math.floor(math.sqrt(i)) do
      if i % d == 0 then premier = false break end
    end
    if premier then n = n + 1 end
    if i % 100000 == 0 then self:publishProgress(i) end
  end
  self:setResult(n)
end

-- De retour sur le fil du plugin
function Premiers:onProgressUpdate(i)
  self:fetchLocal("joueur"):sendActionBar(i .. " / " .. self.max)
end

function Premiers:onCompletion()
  local joueur = self:fetchLocal("joueur")
  if joueur:isOnline() then
    joueur:sendMessage(self:getResult() .. " nombres premiers jusqu'à " .. self.max)
  end
end

return Premiers
```

```lua
-- src/main.lua
local Premiers = require("taches.premiers")

server.command("premiers", "compte les nombres premiers", function(args, joueur)
  if joueur then server.getAsyncPool():submitTask(Premiers(5000000, joueur)) end
end)
```

| Méthode | Où elle tourne | Rôle |
|---|---|---|
| `onRun()` | autre fil | le travail (à redéfinir) |
| `setResult(valeur)`, `getResult()`, `hasResult()` | les deux | le résultat, rendu au plugin à la fin |
| `publishProgress(valeur)` | autre fil | envoie une nouvelle, reçue par `onProgressUpdate(valeur)` |
| `onProgressUpdate(valeur)` | fil du plugin | à redéfinir |
| `onCompletion()` | fil du plugin | appelée quand `onRun` est fini (à redéfinir) |
| `onError()` | fil du plugin | appelée si `onRun` a échoué ; l'erreur est déjà écrite au journal |
| `storeLocal(clé, valeur)`, `fetchLocal(clé)` | fil du plugin | garde ici ce qui ne peut pas partir sur l'autre fil |
| `isFinished()`, `isCrashed()`, `getTaskId()` | fil du plugin | où en est la tâche |

`server.getAsyncPool()` (ou `self:getServer():getAsyncPool()`) rend le groupe de travail :
`submitTask(tâche)` envoie la tâche et rend son numéro, `getSize()` donne le nombre de fils
(la moitié des cœurs de la machine, de 1 à 4), `getTaskCount()` les tâches du plugin pas
encore finies.

À savoir :

- **L'autre fil ne voit que la tâche.** Pas de `server`, ni joueurs, ni monde, ni fichiers de
  données : seulement les champs de la tâche, le langage Lua et les fichiers de `src/` que le
  fichier de la tâche charge avec `require`. Le fichier de la tâche ne doit donc rien faire
  d'autre, à son chargement, que définir sa classe.
- **Ce qui part sur l'autre fil** : les champs de la tâche (`self.max`) et le résultat ou les
  nouvelles qui en reviennent, s'ils sont faits de textes, de nombres, de vrai/faux et de
  tables de ces valeurs. Un joueur, une fonction ou un objet se garde avec `storeLocal` ;
  `submitTask` refuse la tâche et nomme le champ fautif sinon.
- Les champs modifiés dans `onRun` ne reviennent pas : seul le résultat revient.
- Une tâche dispose de cinq minutes et de la même mémoire que son plugin (`memory-mb`). Une
  erreur dans `onRun` est écrite au journal et appelle `onError`.
- `onCompletion` arrive au tick suivant la fin de `onRun`, au plus tôt. Après un `reload`, les
  tâches encore en cours finissent, mais leur résultat est oublié.
- Une tâche ne se soumet qu'une fois ; 1 024 tâches au plus en cours par plugin.

## Inventaires

Un plugin peut créer son propre écran de coffre, le remplir et l'ouvrir chez un joueur. C'est
la base d'un menu (boutique, sélecteur de serveur, kits) ou d'un coffre partagé sans bloc.

```lua
local menu = server.inventory("Boutique", 27)        -- 27 cases, ou 54 pour un grand coffre
menu:setItem(14, "minecraft:diamond", 1, {           -- case, objet, quantité, options
  name = "§bDiamant",                                  -- nom affiché
  lore = { "§7Prix : 10 pièces", "§8Clic pour acheter" }, -- lignes de description
})
menu:setItem(27, "minecraft:barrier", 1)

menu:onClick(function(joueur, case, objet, quantite)
  if case == 14 then
    joueur:give("minecraft:diamond", 1)
    joueur:sendMessage("Un diamant pour vous.")
  elseif case == 27 then
    joueur:closeInventory()
  end
end)

server.command("boutique", "ouvre la boutique", function(args, joueur)
  if joueur then menu:open(joueur) end
end)
```

Les cases se comptent **à partir de 1** : de 1 à 27, ou de 1 à 54.

| Fonction | Effet |
|---|---|
| `server.inventory(titre, taille, options)` | crée l'inventaire ; `taille` vaut 27 ou 54 |
| `inv:setItem(case, objet, quantité, options)` | met un objet dans une case (quantité 1 par défaut) ; `options` : `{ name = "…", lore = { "…", "…" }, enchants = { sharpness = 2 } }`, le nom et les lignes de description montrés dans l'infobulle, et les enchantements (noms du jeu, niveau de 1 à 31, comme pour `give`). Dans un inventaire libre, l'objet garde son nom, sa description et ses enchantements quand un joueur le prend |
| `inv:removeItem(case)`, `inv:clear()` | vide une case, ou toutes |
| `inv:open(joueur, bloc)` | l'ouvre chez ce joueur ; l'écran qu'il avait ouvert se ferme d'abord. Ouvert juste après un clic du joueur sur un coffre (coffre piégé, de l'Ender, boîte de shulker, tonneau), ce coffre s'anime chez tous les joueurs proches jusqu'à la fermeture, comme s'il était vraiment ouvert. `bloc` (facultatif) désigne lui-même le coffre à animer (un bloc, ou `{ x, y, z }`) ; `false` : aucun |
| `joueur:closeInventory()` | ferme l'écran ouvert chez ce joueur |
| `inv:onClick(function(joueur, case, objet, quantité) … end)` | appelée à chaque clic sur une case (`objet` vaut `nil` sur une case vide) |
| `inv:onClose(function(joueur, contenu) … end)` | appelée à la fermeture ; `contenu[case]` vaut `{ name = …, count = … }` pour chaque case occupée |
| `inv:destroy()` | l'inventaire ne servira plus : il se ferme partout et est oublié |

**Verrouillé par défaut.** Rien ne sort de l'inventaire et rien n'y entre : le joueur clique,
votre fonction décide. Un même inventaire verrouillé peut être ouvert chez plusieurs joueurs
à la fois, et `setItem` le met à jour chez tous ceux qui le regardent.

**Libre** avec `server.inventory("Coffre de guilde", 54, { free = true })` : les joueurs y
prennent et y posent des objets comme dans un vrai coffre. Plusieurs joueurs peuvent l'ouvrir
en même temps : chacun voit aussitôt ce que l'autre y change. Son
contenu vit dans la mémoire du serveur : enregistrez-le vous-même dans `onClose` si vous
voulez le retrouver après un redémarrage (voir « Fichiers et configuration »).

À savoir :

- Le jeu n'ouvre un écran de coffre que sur un coffre. Basalt en montre donc un faux au
  joueur, trois blocs au-dessus de sa tête et pour lui seul, le temps que l'écran est ouvert.
  Le monde n'est pas modifié ; un joueur qui lève les yeux peut l'apercevoir.
- L'écran s'ouvre un quart de seconde après `open` : le jeu doit d'abord recevoir le coffre.
- Ouvrir un autre inventaire depuis `onClick` fonctionne : c'est ainsi qu'on fait des pages.
- 512 inventaires au plus par serveur : appelez `destroy()` sur ceux que vous créez à la volée.

## Objets, inventaires des joueurs et coffres posés

Comme dans PocketMine, un objet est un `Item` et chaque inventaire a les mêmes méthodes, qu'il
soit celui d'un joueur, son coffre de l'Ender ou un coffre posé dans le monde.

```lua
local epee = server.item("minecraft:diamond_sword", 1, {
  customName = "§bLame du roi",              -- nom propre
  lore = { "§7Forgée au nord" },             -- description
  enchantments = { sharpness = 3, unbreaking = 2 },
})
local inv = joueur:getInventory()
inv:setItem(0, epee)                          -- case 0 : la première de la barre
inv:addItem(server.item("minecraft:apple", 16))
if inv:contains("minecraft:diamond", 3) then inv:removeItem(server.item("minecraft:diamond", 3)) end

local coffre = server.getWorld():getTile(10, 64, 20)       -- nil s'il n'y a pas de coffre
if coffre then
  for case, objet in pairs(coffre:getInventory():getContents()) do
    server.log(case .. " : " .. objet:getName() .. " x" .. objet:getCount())
  end
end
```

**Les cases se comptent à partir de 0**, comme dans le jeu et dans PocketMine : la barre
d'objets va de 0 à 8, le sac de 9 à 35 ; l'armure de 0 (casque) à 3 (bottes). (Les menus de
`server.inventory`, plus haut, gardent leurs cases à partir de 1.)

### L'objet (`Item`)

| Fonction | Effet |
|---|---|
| `server.item(nom, quantité, options)` | un objet ; `options` : `customName`, `lore` (liste de lignes), `enchantments` (`{ sharpness = 3 }`), `meta` (variante), `damage` (usure), `unbreakable` (`true` : incassable) |
| `server.air()` | une case vide |
| `item:getName()`, `getCount()`, `setCount(n)`, `pop(n)`, `isNull()` | nom du jeu, quantité ; `isNull()` est vrai pour une case vide |
| `item:getCustomName()`, `setCustomName(texte)`, `hasCustomName()`, `clearCustomName()` | nom propre |
| `item:getLore()`, `setLore({ … })` | description (sans les données que seul Basalt lit : `setLore` garde l'incassable, un livre, une couleur…) |
| `item:isUnbreakable()`, `setUnbreakable(oui)` | incassable : l'objet ne s'use plus (outil, arme, armure, élytres, bouclier, trident) ; `setUnbreakable(false)` le rend de nouveau cassable |
| `item:getEnchantments()`, `getEnchantmentLevel(nom)`, `hasEnchantment(nom)`, `addEnchantment(nom, niveau)`, `removeEnchantment(nom)`, `removeEnchantments()` | enchantements, par leur nom du jeu (`sharpness`, `efficiency`, `mending`…) |
| `item:getMeta()`, `setMeta(n)`, `getDamage()`, `setDamage(n)` | variante (couleur d'une laine…) et usure |
| `item:equals(autre)`, `equalsExact(autre)`, `clone()` | même objet (sans ou avec la quantité), copie |

Partout où un objet est attendu, on peut aussi donner un nom (`"minecraft:apple"`, avec la
quantité à part) ou une table `{ name = …, count = … }`.

### Les inventaires

| Fonction | Effet |
|---|---|
| `joueur:getInventory()` | sac et barre (36 cases) ; en plus : `getHeldItemIndex()`, `getItemInHand()`, `setItemInHand(objet)` |
| `joueur:getArmorInventory()` | armure (4 cases) ; en plus : `getHelmet()`, `setHelmet(objet)`, et de même `Chestplate`, `Leggings`, `Boots` |
| `joueur:getOffHandInventory()` | seconde main (1 case) |
| `joueur:getEnderInventory()` | son coffre de l'Ender (27 cases), le même dans tous les coffres de l'Ender |
| `tile:getInventory()` | le contenu d'un bloc posé (voir plus bas) |
| `inv:getSize()` | nombre de cases |
| `inv:getItem(case)`, `inv:setItem(case, objet)`, `inv:clear(case)`, `inv:clearAll()` | lire, poser, vider |
| `inv:getContents(avecVides)`, `inv:setContents({ [case] = objet })` | tout le contenu (table case → objet) |
| `inv:addItem(objet, …)` | range sur les piles semblables puis dans les cases vides ; rend la liste de ce qui n'a pas trouvé de place |
| `inv:removeItem(objet, …)` | retire ces quantités où qu'elles soient ; rend ce qui manquait |
| `inv:contains(objet, quantité)`, `inv:first(objet)`, `inv:all(objet)`, `inv:firstEmpty()`, `inv:isSlotEmpty(case)`, `inv:canAddItem(objet)` | chercher |

### Les blocs à données : coffres, fours, entonnoirs, panneaux

`monde:getTile(x, y, z)` rend le bloc à données de cette position (`nil` si le bloc n'en porte
pas) : coffre, coffre piégé, tonneau, boîte de Shulker, entonnoir, distributeur, dropper,
crafter, alambic, four, haut fourneau, fumoir, panneau, juke-box, pot de fleurs…

| Fonction | Effet |
|---|---|
| `tile:getType()` | sorte de données du jeu : `"Chest"`, `"Furnace"`, `"Hopper"`, `"Sign"`… |
| `tile:getPosition()`, `getX()`, `getY()`, `getZ()`, `getWorld()`, `getBlock()` | où il est |
| `tile:getInventory()` | son contenu (`nil` s'il n'en a pas) ; four : 0 à cuire, 1 combustible, 2 résultat ; alambic : 0 ingrédient, 1 à 3 flacons, 4 poudre de blaze |
| `tile:getText()`, `tile:setText({ "ligne 1", "ligne 2" })` | panneau : ses quatre lignes |
| `tile:getData(clé)`, `tile:setData(clé, valeur)`, `tile:getAllData()` | ses autres données : `BurnTime` et `CookTime` d'un four, `Text` d'un panneau… |
| `tile:save()`, `autre:load(copie)` | tout ce qu'il porte, pour le recopier ailleurs |
| `monde:getTiles(x1, y1, z1, x2, y2, z2)` | tous les blocs à données d'un volume (pour copier une zone) |
| `bloc:getTile()` | le bloc à données d'un bloc reçu dans un événement |

Un coffre de village ou de temple jamais ouvert reçoit son butin au premier changement fait
par un plugin, comme à la première ouverture par un joueur. Un joueur qui regarde le coffre
voit aussitôt ce que le plugin y change.

Deux événements suivent les conteneurs : `InventoryOpenEvent` (annulable : le conteneur ne
s'ouvre pas) et `InventoryCloseEvent`. Tous deux donnent `getPlayer()`, `getBlock()`,
`getInventoryType()` (`"Chest"`, `"Furnace"`, `"EnderChest"`…) et `getInventory()`.

```lua
function Protection:onInventoryOpen(event)
  if event:getInventoryType() == "Chest" and not event:getPlayer():hasPermission("coffres.ouvrir") then
    event:cancel()
  end
end
```

### Heure, météo et règles du jeu

Chaque monde a son heure, sa météo et ses règles, comme avec `/time`, `/weather` et
`/gamerule` :

```lua
local monde = server.getWorld()
monde:setTime(6000)                 -- midi
monde:stopTime()                     -- l'heure ne bouge plus (startTime() la relance)
monde:setWeather("thunder", 120)     -- "clear", "rain" ou "thunder", pendant 120 secondes
monde:setGameRule("keepInventory", true)
monde:setGameRule("randomTickSpeed", 3)   -- les règles à nombre prennent un nombre
if monde:getGameRule("doDaylightCycle") then … end
```

Les 38 règles de Minecraft Bedrock sont là, sous leur nom du jeu (voir `docs/CONSOLE.md`),
ainsi que les mécaniques de la section `gameplay` de basalt.yml (« hunger »…). Un changement
est envoyé tout de suite au jeu des joueurs.

| Fonction | Effet |
|---|---|
| `monde:getTime()`, `monde:setTime(ticks)` | heure en ticks depuis la création du monde (une journée dure 24 000 ticks) |
| `monde:getTimeOfDay()` | heure du jour : 0 lever du soleil, 6000 midi, 12000 coucher, 18000 minuit |
| `monde:stopTime()`, `monde:startTime()`, `monde:isTimeStopped()` | arrêter ou relancer l'heure |
| `monde:getWeather()`, `monde:setWeather(temps, secondes)`, `isRaining()`, `isThundering()`, `getWeatherDuration()` | météo ; sans durée, une durée naturelle |
| `monde:getGameRules()`, `monde:getGameRule(nom)`, `monde:setGameRule(nom, valeur)` | règles du jeu |
| `server.getGameRule(nom)`, `server.setGameRule(nom, valeur)` | même chose dans le monde principal |
| `server.getDifficulty()`, `server.setDifficulty(d)` | difficulté de tout le serveur : `"peaceful"`, `"easy"`, `"normal"` ou `"hard"` ; `setDifficulty` accepte aussi `0` à `3` (enregistrée dans server.properties, annoncée aux joueurs) |
| `server.getDifficultyLevel()` | la même, en nombre : 0 paisible à 3 difficile |
| `monde:getDifficulty()`, `monde:getDifficultyLevel()`, `monde:setDifficulty(d)` | même chose (comme dans PocketMine ; la difficulté est la même pour tous les mondes) |

Règles connues, sous leur nom du jeu : `keepInventory`, `mobGriefing`, `doFireTick`,
`doMobSpawning`, `doDaylightCycle`, `doWeatherCycle` (propres à chaque monde),
`naturalRegeneration`, `fallDamage`, `fireDamage`, `drowningDamage`, `pvp`, `doTileDrops`,
`doMobLoot`, `doEntityDrops`, `tntExplodes`, `doInsomnia`, `doLimitedCrafting`. Toutes les
mécaniques de la section `gameplay` de `basalt.yml` sont aussi des règles, sous leur nom
(`"hunger"`, `"crop-growth"`, `"redstone"`, `"trading"`…). Les règles autres que l'heure et la
météo valent pour tout le serveur et ne sont pas enregistrées : un plugin les remet à son
démarrage s'il veut les garder.

## Redstone, pistons, feu, eau et explosions

Les événements du monde suivent la redstone, les pistons, le feu, l'eau et la lave, et les
explosions (voir la [liste des événements](#liste-des-événements)) :

```lua
local Monde = {}

-- Une porte qui s'ouvre au courant prévient tout le monde
function Monde:onBlockRedstone(event)
  if event:getBlock():getName():find("door") and event:getPower() > 0 then
    server.broadcast("Une porte s'ouvre en " .. event:getBlock():getX())
  end
end

-- Pas de feu qui se répand ni d'eau qui coule hors des zones permises
function Monde:onBlockSpread(event)
  if event:getNewBlock():find("water") and event:getBlock():getY() > 100 then event:cancel() end
end

-- Les explosions épargnent les coffres
function Monde:onEntityExplode(event)
  local gardes = {}
  for _, bloc in ipairs(event:getBlockList()) do
    if bloc:getName() ~= "minecraft:chest" then gardes[#gardes + 1] = bloc end
  end
  event:setBlockList(gardes)
end

server.registerEvents(Monde)
```

- `BlockRedstoneEvent` part quand un bloc change d'état sous le courant (lampe, porte,
  trappe, torche, répéteur, comparateur, rail…), 256 fois au plus par tick ; le fil de
  redstone lui-même n'en envoie pas.
- `BlockPistonExtendEvent` et `BlockPistonRetractEvent` partent **avant** que le piston
  bouge : annulés, il reste tel quel (un plugin de zones empêche ainsi un piston du dehors de
  pousser ou de tirer des blocs dans une zone protégée). Chaque bloc de `getBlocks()` arrive
  en `x + dx, y + dy, z + dz` (`getDirection()`) ; un piston qui sort occupe aussi la case
  devant lui.
- `BlockSpreadEvent` vaut pour le feu qui gagne un bloc et pour l'eau et la lave qui
  coulent ; `BlockBurnEvent` pour un bloc que le feu détruit.
- `EntityExplodeEvent` donne les blocs qui vont sauter : `setBlockList` en retire ou en
  ajoute (dans le rayon de l'explosion ou non ; les blocs incassables restent).
- `monde:scheduleBlockUpdate(x, y, z, ticks)` programme un `BlockUpdateEvent` (cause
  `"scheduled"`) sur ce bloc dans `ticks` ticks.

### Objets au sol

`monde:dropItem(objet, x, y, z, options)` fait tomber un objet à cette position, comme un objet
jeté : il tombe, se pose, et un joueur le ramasse en passant dessus (`EntityItemPickupEvent`,
annulable). L'objet garde son nom propre, sa description et ses enchantements.

```lua
local w = server.getWorld()
w:dropItem(server.item("minecraft:diamond", 3), 10.5, 70, -4.5)
-- ramassable au bout de 2 s, lancé vers le haut
w:dropItem("minecraft:apple", 0.5, 65, 0.5, { delay = 40, motion = { 0, 0.3, 0 } })
```

| Option | Défaut | |
|---|---|---|
| `delay` | 10 | ticks avant de pouvoir être ramassé (20 min au plus) |
| `motion` | `{ 0, 0, 0 }` | vitesse de départ `{ x, y, z }` en blocs par tick |

`dropItem` rend l'objet au sol, à suivre (une lueur qui l'accompagne, un butin à effacer) :

```lua
local objet = w:dropItem("minecraft:emerald", 0.5, 70, 0.5, { motion = { 0.2, 0.3, 0 } })
server.getScheduler():scheduleRepeatingTask(function()
  local x, y, z = objet:getPosition()        -- nil : ramassé, fusionné, disparu
  if x then w:spawnParticle("minecraft:villager_happy", x, y + 0.5, z) end
end, 5)
```

| Méthode | |
|---|---|
| `objet:getPosition()` | `x, y, z` où il est (photo du début du tick), ou `nil` s'il n'est plus au sol |
| `objet:isValid()` | encore au sol ? |
| `objet:getItemName()`, `objet:getCount()` | l'objet et le nombre du tas |
| `objet:getWorldName()` | son monde |
| `objet:remove()` | le retire (sans que personne le ramasse) |

Juste après `dropItem`, la position est celle de départ ; la vraie arrive au tick suivant. Quand
deux tas pareils fusionnent, le suivi passe au tas qui reste. Après un redémarrage du serveur,
les objets gardés dans le monde ne sont plus suivis.

`monde:getDroppedItems()` liste tous les objets au sol du monde (les mêmes objets, aussi ceux
des joueurs et des créatures), par exemple pour tout effacer entre deux parties :

```lua
for _, objet in ipairs(w:getDroppedItems()) do objet:remove() end
```

### Durée de vie des objets au sol

Comme dans le jeu, un objet au sol disparaît au bout de 5 minutes (6000 ticks), comptées seulement
quand un joueur est assez près. `monde:setItemLifetime(ticks)` change cette durée pour ce monde,
objets déjà au sol compris : `0` (ou `false`) et ils ne disparaissent plus d'eux-mêmes, `nil` pour
revenir aux 5 minutes. Ils partent encore quand on les ramasse, quand un plugin les retire
(`objet:remove()`), ou quand le monde dépasse 2000 objets au sol (les plus anciens d'abord).
Pratique pour un mini-jeu où le butin des morts doit rester tant que dure la partie.

```lua
local w = server.getWorld()
w:setItemLifetime(0)        -- le butin reste au sol
w:setItemLifetime(20 * 60)  -- une minute
w:setItemLifetime(nil)      -- 5 minutes, comme dans le jeu
```

### Couvercles

`monde:setLidOpen(x, y, z, ouvert)` ouvre le couvercle d'un coffre (ou coffre piégé, boîte de
Shulker, tonneau) sans que personne ne regarde dedans, avec son bruit. Il reste ouvert, aussi pour
les joueurs qui arrivent ensuite, jusqu'à `monde:setLidOpen(x, y, z, false)` ou jusqu'à ce que le
bloc change. Pratique pour montrer qu'un coffre a déjà été fouillé.

```lua
server.getWorld():setLidOpen(10, 64, -4)          -- ouvert
server.getWorld():setLidOpen(10, 64, -4, false)   -- refermé
```

## Recettes

Comme le `CraftingManager` de PocketMine, `server.getCraftingManager()` ajoute et retire des
recettes. Le jeu reçoit aussitôt les recettes d'établi, de tailleur et de forgeron ajoutées : elles apparaissent dans
son livre de recettes, et le serveur vérifie chaque fabrication avec elles.

```lua
local crafting = server.getCraftingManager()

-- Avec forme : jusqu'à 3 lignes de 3 lettres, une espace pour une case vide
crafting:registerShapedRecipe(
  { "EEE", " S ", " S " },
  { E = "minecraft:emerald", S = "#minecraft:planks" },   -- « # » : une famille d'objets
  server.item("minecraft:diamond_pickaxe", 1, { customName = "§aPioche d'émeraude" })
)

-- Sans forme : les ingrédients n'importe où dans la grille
crafting:registerShapelessRecipe({ "minecraft:dirt", "minecraft:sand" }, server.item("minecraft:clay", 4))

-- Four : la chair putréfiée cuit en cuir (type "food" : aussi au fumoir)
crafting:registerFurnaceRecipe("minecraft:rotten_flesh", "minecraft:leather", { xp = 0.2 })

-- Alambic : une potion d'eau (variante 0) et du sucre donnent une potion de rapidité (14)
crafting:registerBrewingRecipe(server.item("minecraft:potion", 1, { meta = 0 }), "minecraft:sugar", server.item("minecraft:potion", 1, { meta = 14 }))

-- Tailleur de pierre : un bloc de terre donne quatre bâtons
crafting:registerStonecutterRecipe("minecraft:dirt", server.item("minecraft:stick", 4))

-- Table de forgeron : modèle + objet + matière ; le résultat garde l'usure et les enchantements
crafting:registerSmithingRecipe("minecraft:netherite_upgrade_smithing_template", "minecraft:iron_sword", "minecraft:emerald", "minecraft:diamond_sword")

-- Retirer : toutes les recettes d'établi d'un objet, celles du jeu comprises
crafting:removeRecipe("minecraft:enchanting_table")
crafting:removeFurnaceRecipe("minecraft:iron_ore")
crafting:removeBrewingRecipe("minecraft:potion", "minecraft:nether_wart")
```

| Fonction | Effet |
|---|---|
| `registerShapedRecipe(forme, clés, résultat[, nom])` | recette d'établi avec forme ; rend son nom (`"monplugin:diamond_pickaxe_1"`, ou `"monplugin:" .. nom`) |
| `registerShapelessRecipe(ingrédients, résultat[, nom])` | recette sans forme, de 1 à 9 ingrédients (un `Item` de quantité 3 compte pour 3 cases) |
| `removeRecipe(nom ou objet)` | retire la recette de plugin de ce nom, sinon toutes les recettes d'établi qui donnent cet objet |
| `registerFurnaceRecipe(objet, résultat[, options])` | cuisson au four ; options : `xp` (expérience par objet), `type` (`"ore"` : aussi au haut fourneau, `"food"` : aussi au fumoir et au feu de camp) |
| `removeFurnaceRecipe(objet)` | le four ne cuit plus cet objet |
| `registerBrewingRecipe(flacon, ingrédient, résultat)` | mélange à l'alambic ; un `Item` garde sa variante, un nom vaut pour toutes |
| `removeBrewingRecipe(flacon, ingrédient)` | retire un mélange |
| `registerStonecutterRecipe(bloc, résultat[, nom])` | recette du tailleur de pierre (le résultat avec sa quantité) |
| `removeStonecutterRecipe(nom ou objet)` | retire la recette de tailleur de ce nom, sinon toutes celles qui donnent cet objet |
| `registerSmithingRecipe(modèle, objet, matière, résultat[, nom])` | recette de la table de forgeron |
| `removeSmithingRecipe(nom ou objet)` | retire la recette de forgeron de ce nom, sinon toutes celles qui donnent cet objet |

Un ingrédient est un nom d'objet, un `Item` ou une famille : `"#minecraft:planks"`,
`"#minecraft:logs"`, `"#minecraft:wool"`, `"#minecraft:coals"`, `"#minecraft:stone_tool_materials"`…
Le résultat d'une recette d'établi est un objet ordinaire du jeu, avec sa quantité et sa
variante (le nom et la description donnés par `server.item` ne passent pas dans la
recette). 4 096 recettes de chaque sorte au plus ; `reload` les retire toutes.

## Butin des coffres de structure

Les coffres des villages, temples, épaves, mines, forteresses… sont remplis à leur première
ouverture. `LootGenerateEvent` donne ce butin avant qu'il soit rangé :

```lua
local Butin = {}
function Butin:onLootGenerate(event)
  if event:getLootTable() == "desert_pyramid" then
    local objets = event:getLoot()                       -- des Item ; objet.slot : sa case
    objets[#objets + 1] = server.item("minecraft:diamond", 2)   -- sans slot : une case libre au hasard
    event:setLoot(objets)
  end
end
server.registerEvents(Butin)
```

Tables connues : `village`, `desert_pyramid`, `jungle_temple`, `mineshaft`,
`pillager_outpost`, `ancient_city`, `trial_corridor`, `trial_supply`, `shipwreck_supply`,
`shipwreck_treasure`, `shipwreck_map`, `ocean_ruin`, `igloo`, `ruined_portal`,
`woodland_mansion`, `nether_fortress`, `bastion_other`, `bastion_bridge`,
`bastion_hoglin_stable`, `bastion_treasure`, `stronghold_corridor`, `stronghold_crossing`,
`stronghold_library`, `end_city`, `buried_treasure`, `dungeon` ; et, hors des coffres,
l'objet d'un bloc suspect dégagé au pinceau (`archaeology_desert_pyramid`,
`archaeology_desert_well`, `archaeology_ocean_ruin_cold`, `archaeology_ocean_ruin_warm`,
`archaeology_trail_ruins_common`, `archaeology_trail_ruins_rare`) et le butin d'un
coffre-fort ouvert d'une clé (`trial_vault`, `trial_vault_ominous`). Annulé, le coffre reste
vide (le bloc suspect, le coffre-fort ne rendent rien). Un générateur de plugin donne un butin à ses coffres avec `s:loot` (voir
[Structures](#structures)).

### Tables de butin d'un plugin

`server.lootTables` enregistre des tables de butin propres au plugin. Un nom avec l'espace de
noms du plugin (`"monplugin:tresor"`) crée une table ; le nom d'une table du jeu
(`"desert_pyramid"`, `"dungeon"`, `"trial_vault"`, `"archaeology_desert_well"`…) **remplace**
celle du jeu, partout où elle sert.

```lua
server.lootTables.register("monplugin:tresor", {
  rolls = { 2, 4 },                                          -- tirages : 3, ou de 2 à 4
  entries = {
    { item = "minecraft:diamond", count = { 1, 3 }, weight = 2 },
    { item = server.item("minecraft:golden_apple"), weight = 1 },
    "minecraft:stick",                                       -- 1 objet, poids 1
  },
})
monde:setLootTable(10, 64, -3, "monplugin:tresor")  -- ce coffre tire la table à sa première ouverture
local objets = server.lootTables.roll("monplugin:tresor")   -- tirer soi-même : une liste d'Item
```

Une table peut être inscrite dès le chargement du plugin : les objets du jeu (et ceux des
plugins) n'y sont pas encore connus, la table attend qu'ils le soient pour être vérifiée.

| Fonction | Rôle |
|---|---|
| `register(nom, { rolls, entries })` | crée ou remplace une table (256 lignes, 27 tirages au plus ; 1 024 tables) |
| `unregister(nom)` | retire la table (celle du jeu revient) |
| `exists(nom)` | vrai si ce plugin l'a enregistrée |
| `roll(nom)` | tire une table de ce plugin, au hasard, et rend des `Item` |
| `monde:setLootTable(x, y, z, nom)` | le conteneur à cette place tire la table à sa première ouverture (ou quand un plugin le lit par `getTile`) ; gardé dans `loot_chests.txt` |

Un générateur de plugin peut aussi nommer sa table dans `s:loot(x, y, z, "monplugin:tresor")`.
`LootGenerateEvent` voit passer ces tables sous leur nom. Seuls le nom et la variante des
objets passent dans la table (pas le nom propre ni la description). `reload` vide les tables.

## Cartes dessinées et cadres

Un plugin peut dessiner une carte (un plan, un logo, un tableau des scores…) et la poser dans
un cadre :

```lua
local pixels = {}
for y = 0, 127 do
  for x = 0, 127 do
    pixels[y * 128 + x + 1] = ((x // 16 + y // 16) % 2 == 0) and 0xffffff or 0x3050a0
  end
end
local id = server.maps.draw("monplugin:damier", pixels)   -- même numéro à chaque démarrage

local monde = server.getWorld()
monde:setBlock(10, 65, 4, "minecraft:frame[facing_direction=4]")  -- cadre tourné vers l'ouest
server.getScheduler():scheduleDelayedTask(function()
  monde:setFrameItem(10, 65, 4, server.maps.item(id))
end, 1)
joueur:getInventory():addItem(server.maps.item("monplugin:damier"))  -- ou la donner
```

| Fonction | Effet |
|---|---|
| `server.maps.draw(nom, pixels)` | dessine une carte de 128 × 128 pixels : `pixels`, 16 384 couleurs `0xRRGGBB`, ligne par ligne de haut en bas (`-1` ou `false` : transparent). Rend son numéro, le même pour le même nom à chaque démarrage. Ceux qui la voient déjà reçoivent le nouveau dessin |
| `server.maps.item(nom ou numéro, quantité)` | la carte remplie qui montre ce dessin |
| `server.maps.id(nom)`, `server.maps.remove(nom)` | son numéro ; l'oublier |
| `monde:setFrameItem(x, y, z, objet, rotation)` | met un objet dans le cadre (`minecraft:frame` ou `glow_frame`) posé à cette place, tourné de `rotation` huitièmes de tour (0 à 7) ; `nil` le vide |

- Le dessin n'est pas enregistré : redessinez-le à chaque démarrage (dans le corps du plugin),
  avant que les joueurs ne le voient. Le cadre, lui, garde sa carte.
- Une image plus grande se coupe en cartes de 128 × 128, posées dans des cadres côte à côte.
- 4 096 images au plus.

## Caméra

La caméra d'un joueur se pilote comme avec la commande `/camera` du jeu : préréglages
(`minecraft:free`, `minecraft:first_person`, `minecraft:third_person`,
`minecraft:third_person_front`, `minecraft:follow_orbit`, `minecraft:fixed_boom`), fondus,
champ de vision, caméra accrochée à une entité ou tournée vers elle, chemins.

```lua
-- Vue d'en haut, atteinte en 2 secondes, puis retour à la normale avec /camera … clear
j:setCamera("minecraft:free", { pos = {x, y + 20, z}, rot = {90, 0}, ease = {2, "in_out_sine"} })
j:setCamera("minecraft:free", { pos = {0, 80, 0}, facing = creature })  -- regarde une créature
j:fadeCamera({ fadeIn = 0.5, hold = 1, fadeOut = 0.5, color = {0, 0, 0} })
j:clearCamera()
-- Ou n'importe quelle ligne de /camera, sans les joueurs visés (les ~ partent du joueur)
j:camera("set minecraft:third_person view_offset 1 0.5 entity_offset 0 0.5 0")
```

| | | |
|---|---|---|
| Préréglage | `joueur:setCamera(préréglage, options)` | options : `pos = {x, y, z}`, `rot = {tangage, lacet}` ou `facing = {x, y, z}` / une créature / un joueur, `ease = {durée, "adoucissement"}`, `viewOffset = {x, y}`, `entityOffset = {x, y, z}`, `default = true` |
| | `joueur:clearCamera()` | rend la caméra normale (`/camera … clear`) |
| Ligne `/camera` | `joueur:camera(ligne)` | tout ce que `/camera` accepte après les joueurs visés |
| Fondu | `joueur:fadeCamera({ fadeIn, hold, fadeOut, color })` | durées en secondes (10 au plus), couleur de 0 à 255 ; sans rien : le fondu du jeu |
| Champ de vision | `joueur:setCameraFov(champ, durée, adoucissement)` | de 30 à 110 |
| | `joueur:clearCameraFov(durée, adoucissement)` | champ de vision du joueur |
| Entité | `joueur:attachCamera(entité)`, `joueur:detachCamera()` | caméra accrochée à une créature ou un joueur |
| | `joueur:setCameraTarget(entité, {x, y, z})`, `joueur:removeCameraTarget()` | caméra tournée vers une entité (décalage du centre visé facultatif) |
| Chemin | `joueur:playCameraSpline(nom)` | joue un chemin enregistré par `server.camera.addSpline` (aussi `/camera … play_spline <nom>`) |
| Préréglage de plugin | `server.camera.addPreset(nom, options)` | `"monplugin:vue"`, avec `parent` (un préréglage existant) et `pos`, `rot`, `rotationSpeed`, `snapToTarget`, `horizontalLimit`, `verticalLimit`, `continueTargeting`, `trackingRadius`, `viewOffset`, `entityOffset`, `radius`, `minYaw`, `maxYaw`, `audioListener` (`"camera"` ou `"player"`), `playerEffects`, `controlScheme` (0 à 4) ; envoyé aussitôt à tous et proposé par `/camera` (64 au plus) |
| Chemin de plugin | `server.camera.addSpline(nom, options)` | `time` (secondes), `points = { {x, y, z}, … }` (2 à 256), `linear = true` pour des segments droits, `progress = { {valeur 0 à 1, instant, "adoucissement"}, … }`, `rotations = { {tangage, lacet, roulis, instant, "adoucissement"}, … }` |

Adoucissements : `linear`, `spring`, et `in_`, `out_` ou `in_out_` suivi de `quad`, `cubic`,
`quart`, `quint`, `sine`, `expo`, `circ`, `bounce`, `back` ou `elastic`.
Une créature pas encore apparue (rendue par `server.entities.spawn`) est attendue : la caméra
ne peut la viser qu'après `CreatureSpawnEvent`.

## Propriétés de joueur

Une propriété de joueur est un nombre entier que le serveur donne au jeu pour chaque joueur.
Les packs de ressources la lisent en Molang avec `query.property('nom')`, sur l'entité du
joueur : de quoi dessiner un joueur autrement selon un choix du plugin (une autre armure, un
accessoire, une couleur…), chez lui comme chez les autres.

```lua
-- Au chargement du plugin : une propriété de 0 à 3 pour minecraft:player
server.playerProperties.define("monplugin:armure", 0, 3)

function MonPlugin:onPlayerJoin(event)
  event:getPlayer():setProperty("monplugin:armure", 2)
end
```

- Le nom porte l'espace de noms du plugin (`monplugin:nom`, minuscules) ; `minecraft:` est
  refusé. 32 propriétés au plus, numérotées dans l'ordre de déclaration.
- Le jeu apprend les propriétés à l'arrivée du joueur : déclarez-les au chargement du plugin,
  avant que les joueurs n'arrivent. Une propriété déclarée plus tard n'est connue que des
  joueurs arrivés après.
- `joueur:setProperty(nom, n)` ramène `n` dans les bornes. La valeur part avec l'apparition du
  joueur chez les autres, puis à chaque changement, à lui comme à eux. Elle n'est pas
  sauvegardée : remettez-la à la connexion. Elle vaut le minimum tant qu'elle n'est pas posée.

Côté pack, un exemple : une pièce d'armure dessinée selon la propriété de celui qui la porte.
L'objet porté (attachable) lit la propriété sur son porteur, `context.owning_entity`, dans ses
propres scripts, puis choisit son dessin :

```json
"scripts": {
  "pre_animation": [
    "variable.mon_armure = context.owning_entity->query.has_property('monplugin:armure') ? context.owning_entity->query.property('monplugin:armure') : 0;"
  ]
},
"render_controllers": [
  { "controller.render.armor": "variable.mon_armure == 0" },
  { "controller.render.mon_armure": "variable.mon_armure > 0" }
]
```

Lisez la propriété là où il y a toujours une entité (un attachable, une animation de
l'entité en jeu) : dans les scripts de `entity/player.entity.json`, l'aperçu du personnage, qui
n'a pas d'entité derrière lui, écrit « query.has_property does not have an actor » dans le
journal du jeu.

## Ornements d'armure

`server.trims` ajoute des motifs et des matières à la table de forgeron, après ceux du jeu :

```lua
server.trims.addPattern("etoile", "monplugin:modele_etoile")  -- ce modèle donne le motif « etoile »
server.trims.addMaterial("rubis", "monplugin:rubis", "c")     -- cet objet donne la matière, couleur §c
```

Une pièce d'armure, le modèle et la matière posés à la table de forgeron donnent la pièce
ornée ; le jeu reçoit ces motifs et matières avec ceux du jeu. Le dessin de l'ornement sur
l'armure vient du pack de ressources du plugin. 13 motifs et 20 matières de plugins au plus ;
leur numéro est leur rang d'ajout : ajoutez-les toujours dans le même ordre (au chargement du
plugin), sinon les pièces déjà ornées changent d'ornement. Derrière un proxy, le jeu ne reçoit
les ornements qu'au premier serveur : déclarez les mêmes partout (voir [PROXY.md](PROXY.md#transferts)).

## Échanges des villageois

`server.trades` change ce que vendent et achètent les villageois de chaque métier (et le
marchand ambulant) :

```lua
server.trades.add("librarian", {
  buy = server.item("minecraft:emerald", 5), buy2 = "minecraft:book",   -- buy2 : facultatif
  sell = "minecraft:name_tag", maxUses = 12, level = 2,
})
server.trades.remove("librarian", "minecraft:bookshelf")   -- plus d'offre qui vend ceci
server.trades.clear("fisherman")                            -- plus aucune offre du jeu
server.trades.reset("fisherman")                            -- les offres du jeu reviennent
```

Métiers : `farmer`, `fisherman`, `shepherd`, `fletcher`, `librarian`, `cartographer`,
`cleric`, `armorer`, `weaponsmith`, `toolsmith`, `butcher`, `leatherworker`, `mason`,
`wandering_trader`. `level` (1 à 5) est le niveau du villageois qui débloque l'offre. Les
offres sont faites d'objets ordinaires et de quantités ; `reload` rend celles du jeu.

## Enchantements

```lua
-- Un enchantement de plugin, porté comme les autres
server.enchantments.register("vampire", { name = "Vampirisme", maxLevel = 3 })
local epee = server.item("minecraft:iron_sword", 1, { enchantments = { vampire = 2 } })

-- Son effet : c'est le plugin qui le donne
local Vampire = {}
function Vampire:onEntityDamageByEntity(event)
  local joueur = event:getDamager()
  local niveau = joueur and joueur:getInventory():getItemInHand():getEnchantmentLevel("vampire") or 0
  if niveau > 0 then joueur:setHealth(math.min(joueur:getMaxHealth(), joueur:getHealth() + niveau)) end
end
server.registerEvents(Vampire)

-- Un enchantement du jeu que la table d'enchantement ne donne plus
server.enchantments.disable("mending")
```

- Le jeu ne connaît pas les enchantements de plugin : il les affiche en tête de la
  description de l'objet (« Vampirisme II »), avec l'éclat des objets enchantés.
- 62 enchantements de plugin au plus ; un objet en porte 5 au plus, tous confondus.
- `enable(nom)` rend un enchantement du jeu ; `reload` oublie tout.

## Formulaires

Les fenêtres du jeu : des boutons (`server.form`), une question oui/non (`server.modal`) ou
des champs à remplir (`server.customForm`).

```lua
local menu = server.form("Jeux", "Où veux-tu aller ?")
menu:button("BEDWARS", "textures/items/bed_red")
menu:button("SKYWARS")
menu:onSubmit(function(joueur, bouton) joueur:sendMessage("bouton " .. bouton) end)
menu:send(joueur)
```

Tout le détail, et comment leur donner l'apparence d'un menu de jeux en grille ou d'un market
en liste avec un pack de ressources : [FORMULAIRES.md](FORMULAIRES.md).

## Mondes

Plusieurs mondes peuvent être ouverts en même temps, chacun avec ses joueurs, ses créatures,
son heure et sa météo. Tous sont rangés dans `worlds/<nom>/`, à côté de `server.properties`, au format du jeu ;
le monde principal est `worlds/<level-name>`. Ils sont rouverts à chaque démarrage.

```lua
server.worlds.list()                      -- { "world", "lobby" } : le principal en premier
server.worlds.default()                   -- "world"
server.worlds.isLoaded("lobby")           -- true ou false
server.worlds.load("lobby", "flat")       -- ouvre worlds/lobby, créé s'il n'existe pas
server.worlds.load("mine", "vanilla", "1234")   -- type de terrain et graine, à la création
server.worlds.unload("lobby")             -- enregistre et ferme ; ses joueurs vont au principal

joueur:getWorld()                         -- "lobby"
joueur:setWorld("lobby")                  -- l'y envoie, au point d'apparition de ce monde
```

Les types de terrain sont `"vanilla"` (le terrain du jeu), `"flat"` et `"void"`. Un nom de
monde se compose de lettres, de chiffres, de `-` et de `_`. Ouvrir, fermer un monde ou y
envoyer un joueur se fait quand l'appel du plugin se termine : `server.worlds.list()` et
`joueur:getWorld()` sont à jour au tick suivant.

### Point d'apparition

```lua
local x, y, z = server.getWorld("lobby"):getSpawn()   -- le même pour tous les joueurs
server.getWorld("lobby"):setSpawn(0, 65, 0)            -- comme /setworldspawn, gardé avec le monde
```

Un joueur qui arrive dans un monde (`joueur:setWorld`), un nouveau venu et un joueur qui
réapparaît sans lit y apparaissent. Avec `join-at-spawn: true` (section `players` de
`basalt.yml`), chaque connexion arrive au point d'apparition du monde principal.

### Arènes : copier un monde modèle

Pour un jeu qui se rejoue (BedWars, SkyWars…), on garde un monde modèle, jamais joué, et on
recopie l'arène depuis lui à chaque partie :

```lua
server.worlds.copy("skywars_modele", "skywars_1")   -- copie (skywars_1 doit être fermé)
server.worlds.load("skywars_1")                       -- s'ouvre quand la copie est finie
server.worlds.reset("skywars_1", "skywars_modele")    -- ferme, recopie et rouvre d'un coup
server.worlds.delete("skywars_1")                     -- supprime le dossier d'un monde fermé

local Arenes = {}
function Arenes:onWorldLoad(event)
  if event:getWorld() == "skywars_1" then
    -- l'arène est prête : y envoyer les joueurs
  end
end
server.registerEvents(Arenes)
```

- La copie se fait en arrière-plan, sur le fil du disque : le serveur ne s'arrête pas pendant
  qu'elle se fait. `server.worlds.load` d'un monde en cours de copie attend sa fin.
- `reset` fait passer les joueurs de l'arène dans le monde principal avant de la fermer ; à la
  fin, `WorldLoadEvent` part avec le nom de l'arène. `WorldUnloadEvent` part quand un monde
  ferme.
- Le modèle peut être ouvert (pour le retoucher) : il est alors enregistré avant d'être copié.
  Fermé, c'est plus sûr, car rien ne l'écrit pendant la copie.
- Le monde principal ne peut être ni remplacé ni supprimé. La console a les mêmes ordres :
  `/world copy <modèle> <copie>`, `/world reset <monde> <modèle>`, `/world delete <nom>`.
- Un modèle se prépare comme n'importe quel monde : construit en jeu dans un monde `void`, ou
  venu du jeu (`.mcworld` déposé dans `worlds/`).

Un joueur qui se reconnecte revient dans le monde où il s'était arrêté, s'il est ouvert ;
sinon au point d'apparition du monde principal. Le tchat et `server.broadcast` s'adressent
aux joueurs de tous les mondes.

Le plugin d'exemple `examples/plugins/MultiWorld` s'en sert pour offrir `/mw` (créer, ouvrir,
fermer, téléporter) et `/monde <nom>` aux joueurs.

### Agir dans un monde précis

`server.getWorld()` désigne le monde principal ; `server.getWorld("lobby")` un autre monde
ouvert (`nil` s'il ne l'est pas). L'objet rendu lit et pose des blocs dans ce monde-là, et y
place créatures et PNJ :

```lua
local lobby = server.getWorld("lobby")
lobby:setBlock(0, 64, 0, "minecraft:gold_block")
lobby:getBlock(0, 64, 0):getName()
lobby:spawnEntity("minecraft:cow", 2, 65, 2)
lobby:spawnNpc("Guide", 0.5, 65, 0.5)
lobby:getName()                              -- "lobby"
lobby:getPlayers()                           -- les joueurs qui s'y trouvent

local ici = server.getWorld(joueur:getWorld())   -- le monde d'un joueur
```

`server.entities.spawn`, `server.spawnNpc` et `server.entities.shoot`, sans monde, agissent
dans le monde principal. Un PNJ replacé dans un autre monde quitte celui où il était ; les
ordres suivants (`walkNpc`, `removeNpc`…) le retrouvent où qu'il soit.

Un lit ne vaut que dans son monde : un joueur mort ailleurs réapparaît au point d'apparition
du monde où il est mort, et retrouve son lit quand il meurt dans le monde du lit.

## Personnages non joueurs (PNJ)

Un plugin peut faire apparaître des personnages que les joueurs voient comme des joueurs
(nom au-dessus de la tête, dans la liste des joueurs). Le serveur les fait marcher : ils
montent les marches d'un bloc, tombent dans les trous et s'arrêtent devant un mur ; le
plugin ne leur donne que leur direction.

| Fonction | Effet |
|---|---|
| `server.spawnNpc(nom, x, y, z)` | fait apparaître un PNJ, pieds en `x, y, z` (ou le replace s'il existe) |
| `server.walkNpc(nom, vx, vz)` | le fait marcher en continu : vitesse en blocs par seconde sur x et z (un joueur marche à 4,3) ; `0, 0` l'arrête |
| `server.teleportNpc(nom, x, y, z)` | le déplace d'un coup |
| `server.removeNpc(nom)` | le retire |
| `server.removeNpcs()` | retire tous les PNJ du plugin |

```lua
server.command("garde", function(args, joueur)
  local x, y, z = joueur:getPosition()
  server.spawnNpc("Garde", x, y, z)
  server.walkNpc("Garde", 0, 2)            -- vers le sud, 2 blocs par seconde
end)
```

- Un PNJ appartient au plugin qui l'a créé : les autres ne peuvent ni le déplacer ni le
  retirer. Le nom (32 caractères au plus) l'identifie, sans tenir compte des majuscules.
- 512 PNJ au plus sur le serveur. Ils sont retirés par `reload` et ne sont pas enregistrés :
  recréez-les à l'événement `enable` si besoin.
- Les PNJ n'ont ni vie ni inventaire et ne réagissent pas aux coups.

## Modifier objets et blocs

Un plugin peut changer ce que valent les objets et les blocs du jeu : ce que nourrit un
aliment, combien de temps dure un outil, ce que rend un bloc cassé, s'il tombe. On le fait
une fois, au chargement du plugin ; le serveur applique ensuite la nouvelle règle partout,
sans que le plugin soit appelé à chaque fois.

```lua
-- Un pain qui rassasie entièrement, une épée en bois qui frappe fort mais casse vite
server.items.modify("minecraft:bread", { food = 20, saturation = 12 })
server.items.modify("minecraft:wooden_sword", { attackDamage = 9, durability = 10 })

-- Le gravier ne tombe plus et rend toujours du silex ; la pierre du fond est incassable
server.blocks.modify("minecraft:gravel", { falls = false, drops = { ["minecraft:flint"] = 1 } })
server.blocks.modify("minecraft:deepslate", { breakable = false })
```

### Objets : `server.items.modify(nom, valeurs)`

| Valeur | Type | Effet |
|---|---|---|
| `food` | nombre (0 à 20) | points de faim rendus |
| `saturation` | nombre (0 à 20) | satiété rendue |
| `leftover` | texte | objet qui reste en main après le repas (`"minecraft:bowl"`) ; `""` : rien |
| `durability` | nombre | utilisations avant de casser ; `0` : incassable |
| `attackDamage` | nombre | dégâts d'un coup porté avec l'objet |

### Blocs : `server.blocks.modify(nom, valeurs)`

| Valeur | Type | Effet |
|---|---|---|
| `drops` | table | butin à la place de celui du jeu ; `{}` : rien |
| `falls` | vrai ou faux | tombe quand rien ne le porte, comme le sable |
| `needsFloor` | vrai ou faux | se détache si le bloc du dessous disparaît, comme une fleur |
| `breakable` | vrai ou faux | peut être cassé en survie |

Le butin s'écrit de deux façons, que l'on peut mêler :

```lua
drops = { ["minecraft:diamond"] = 2 }                      -- objet = quantité
drops = { "minecraft:stick", { "minecraft:flint", 3 } }    -- liste ; sans quantité : 1
```

### Revenir à la règle du jeu

```lua
server.items.reset("minecraft:bread")
server.blocks.reset("minecraft:gravel")
```

La commande `reload` de la console remet aussi tout à la règle du jeu avant de recharger
les plugins : chacun refait alors ses modifications.

### À savoir

- On ne modifie que **ce qui existe** dans le jeu. Un nom inconnu est signalé dans la
  console (`objet inconnu « … »`) ; une valeur inconnue ou du mauvais type arrête le
  plugin sur la ligne fautive.
- `food`, `saturation` et `leftover` ne valent que pour ce qui se mange déjà : le jeu du
  joueur ne porte pas une pierre à la bouche.
- Le butin fixé par `drops` suit la règle du jeu pour l'outil : un minerai n'en rend
  toujours pas à la main.
- La barre d'usure est dessinée par le jeu du joueur d'après la durée de vie d'origine.
  Avec `durability`, l'objet casse bien au moment voulu, mais la barre peut ne pas être
  vide (ou l'être avant) à cet instant.
- Dureté, vitesse de minage, taille de pile, lumière et glissance sont calculées par le
  jeu du joueur : elles ne sont pas modifiables, pour que l'écran dise toujours la même
  chose que le serveur.
- Si deux plugins modifient la même valeur, le dernier chargé l'emporte.
- Pour une règle qui dépend des circonstances (du joueur, du lieu), utilisez plutôt un
  événement : `BlockBreakEvent` et son butin, `PlayerItemConsumeEvent`.

## Créer des objets

Un plugin peut ajouter au jeu des objets qui n'existent pas dans Minecraft. À la différence
d'un objet modifié, un objet créé est **déclaré au jeu du joueur** à sa connexion : taille
de pile, durée de vie, valeur nutritive sont appliquées par le jeu lui-même, et l'écran dit
exactement la même chose que le serveur.

```lua
-- Une pierre précieuse, qui s'empile par 16 et brille
server.items.create("monserveur:rubis", {
  name = "Rubis",
  icon = "emerald",
  maxStack = 16,
  glint = true,
})

-- Un plat : 8 de faim, se mange même le ventre plein, laisse un bol
server.items.create("monserveur:ragout_du_chef", {
  name = "Ragoût du chef",
  icon = "rabbit_stew",
  food = 8,
  saturation = 12,
  alwaysEdible = true,
  leftover = "minecraft:bowl",
})

-- Une arme : 12 de dégâts, casse après 300 coups
server.items.create("monserveur:lame_de_rubis", {
  name = "Lame de rubis",
  icon = "diamond_spear",
  attackDamage = 12,
  durability = 300,
})
```

Le nom s'écrit `espace:objet`, en minuscules, chiffres et `_`. L'espace de noms est le
vôtre (le nom de votre serveur ou de votre plugin) ; `minecraft` est réservé au jeu.

| Réglage | Type | Effet | Par défaut |
|---|---|---|---|
| `name` | texte | nom affiché au joueur | le nom de l'objet |
| `icon` | texte | image : nom de texture d'un objet du jeu (`emerald`, `apple`, `diamond_spear`…) ou d'un pack de ressources | `stick` |
| `maxStack` | nombre (1 à 64) | taille de pile | 64 |
| `glint` | vrai ou faux | brille comme un objet enchanté | faux |
| `category` | texte | onglet du menu créatif : `"construction"`, `"nature"`, `"equipment"`, `"items"` | `equipment` pour ce qui s'use ou frappe, `items` sinon |
| `group` | texte | groupe du menu créatif : les objets du même groupe se replient sous une seule case, qui porte ce nom | aucun |
| `creative` | vrai ou faux | présent dans le menu créatif | vrai |
| `food` | nombre (0 à 20) | points de faim rendus : l'objet se mange | ne se mange pas |
| `saturation` | nombre (0 à 20) | satiété rendue | `food` × 0,6 |
| `alwaysEdible` | vrai ou faux | se mange le ventre plein | faux |
| `leftover` | texte | objet qui reste en main après le repas | rien |
| `durability` | nombre | utilisations avant de casser ; l'objet ne s'empile plus et se tient comme un outil | ne s'use pas |
| `attackDamage` | nombre | dégâts d'un coup | 1 |
| `handEquipped` | vrai ou faux | tenu en main comme un outil | faux |
| `cooldown` | texte | catégorie de recharge (minuscules, chiffres, `_`) : l'icône montre le voile qui se retire quand le plugin lance la recharge avec `joueur:startCooldown` | aucune |
| `cooldownTime` | nombre | durée de recharge déclarée au jeu, en secondes (celle de `startCooldown` compte) | 1 |
| `hold` | vrai ou faux | se garde enfoncé (arme automatique, objet qu'on charge) : `PlayerItemHoldEvent` à chaque tick tant que le clic reste tenu, voir « Garder le clic enfoncé » | faux |
| `holdSpeed` | nombre (0 à 1) | vitesse de marche pendant l'appui (0,35 : comme en mangeant) | 1 |
| `offHand` | vrai ou faux | se range dans la seconde main : le jeu n'y accepte, et n'y dessine, que les objets qui le permettent | faux |
| `block` | texte | bloc du jeu que l'objet pose, comme un objet-bloc (`"oak_planks"`) ; avec `offHand` et `joueur:setOffhandPlacing(true)`, il se pose aussi depuis la seconde main | aucun |
| `armor` | texte : `head`, `chest`, `legs` ou `feet` | pièce d'armure : se porte dans cette case (glissée dans l'inventaire ou clic droit), une seule par pile, rangée avec l'équipement | aucune |
| `armorPoints` | nombre (0 à 20) | points d'armure de la pièce : chacun retire 4 % des dégâts d'un coup, comme l'armure du jeu (20 au plus en tout) ; avec `durability`, la pièce s'use à chaque coup reçu | 0 |
| `tool` | texte : `pickaxe`, `axe`, `shovel`, `hoe`, `sword` ou `shears` | outil : il mine les blocs de sa sorte plus vite et en récolte le butin, comme l'outil du jeu, voir « Outils » | aucun |
| `tier` | texte : `wood`, `stone`, `copper`, `iron`, `gold`, `diamond` ou `netherite` | matériau de l'outil (avec `tool`) : sa vitesse de minage et les blocs qu'il récolte | aucun |

### Outils

Avec `tool` (et `tier`), l'objet mine comme l'outil du jeu de cette sorte et de ce matériau :
une pioche de fer (`tool = "pickaxe", tier = "iron"`) casse la pierre à la vitesse de la
pioche en fer et récolte le minerai de diamant. Sans `tool`, un objet de plugin mine à la main,
même s'il ressemble à une pioche. Le jeu du joueur et le serveur comptent le même temps.

```lua
server.items.create("monserveur:pioche_runique", {
  name = "Pioche runique", icon = "monserveur_pioche_runique",
  tool = "pickaxe", tier = "diamond", durability = 1200, attackDamage = 5,
})
```

### Pièces d'armure

Avec `armor`, l'objet se porte : le joueur le pose dans sa case d'armure, ou le met d'un clic
droit en le tenant. Ses `armorPoints` s'ajoutent à la barre d'armure et réduisent les coups
reçus, et une pièce qui a une `durability` s'use comme une armure du jeu (la solidité compte).

```lua
server.items.create("monserveur:casque_runique", {
  name = "Casque runique", icon = "monserveur_casque_runique",
  armor = "head", armorPoints = 3, durability = 400,
})
```

Le serveur décide de la case et des dégâts ; **le dessin de la pièce sur le joueur vient du
pack de ressources**, comme l'icône. Sans dessin, la pièce se porte mais ne se voit pas sur le
corps. Il faut un « attachable » dans le pack, au nom de l'objet :

```json
{
  "format_version": "1.10.0",
  "minecraft:attachable": {
    "description": {
      "identifier": "monserveur:casque_runique",
      "materials": { "default": "armor", "enchanted": "armor_enchanted" },
      "textures": { "default": "textures/models/armor/casque_runique", "enchanted": "textures/misc/enchanted_item_glint" },
      "geometry": { "default": "geometry.player.armor.helmet" },
      "scripts": { "parent_setup": "variable.helmet_layer_visible = 0.0;" },
      "render_controllers": ["controller.render.armor"]
    }
  }
}
```

(`attachables/casque_runique.json` ; géométries du jeu : `geometry.player.armor.helmet`,
`.chestplate`, `.leggings`, `.boots` ; la texture suit le patron des armures du jeu.)

### Temps de recharge

`joueur:startCooldown(catégorie, secondes)` lance chez le joueur l'animation de recharge des
objets de cette catégorie (le voile qui se retire sur l'icône, comme pour une perle de
l'Ender). C'est un affichage : le plugin garde lui-même l'heure de fin et refuse l'usage
avant (en annulant `PlayerItemUseEvent`, par exemple). Marche pour les objets créés avec
`cooldown` et pour les catégories du jeu (`ender_pearl`, `goat_horn`, `wind_charge`…).

```lua
server.items.create("monserveur:dash", { name = "Dash", icon = "feather", cooldown = "monserveur_dash", cooldownTime = 8 })

local prochain = {}
function Ecoute:onPlayerItemUse(event)
  local j = event:getPlayer()
  if event:getItem().name ~= "monserveur:dash" then return end
  if (prochain[j:getName()] or 0) > server.millis() then return event:cancel() end
  prochain[j:getName()] = server.millis() + 8000
  j:launch(1.4, 0.3)
  j:startCooldown("monserveur_dash", 8)
end
```

### Menu créatif et groupes

Un objet créé apparaît dans le menu créatif, à la fin de l'onglet choisi par `category`.
Avec `group`, plusieurs objets partagent une case qui se déplie, comme les laines ou les
planches du jeu ; la case montre le premier objet créé du groupe.

```lua
server.items.create("monserveur:rubis", { name = "Rubis", icon = "emerald", category = "nature", group = "Gemmes" })
server.items.create("monserveur:saphir", { name = "Saphir", icon = "diamond", category = "nature", group = "Gemmes" })
server.items.create("monserveur:cle_admin", { name = "Clé", icon = "trial_key", creative = false })  -- hors du menu
```

Deux objets vont dans le même groupe s'ils ont le même `group` **et** la même `category`.

### Donner l'objet

```lua
joueur:give("monserveur:rubis", 3)
```

ou, dans la console et en jeu : `give Steve monserveur:rubis 3`.

### Reconnaître un objet nommé

Dans les événements qui portent un objet (`PlayerItemUseEvent`, `PlayerItemConsumeEvent`,
`PlayerDropItemEvent`, `EntityItemPickupEvent`), `event:getItem()` donne aussi ce que l'objet
a en propre : `customName` (texte vide s'il n'a pas de nom) et `lore` (table de lignes). On
peut ainsi donner un rôle à un objet ordinaire sans en créer un nouveau :

```lua
local Baguettes = {}

function Baguettes:onPlayerItemUse(event)
  local objet = event:getItem()
  if objet.name == "minecraft:stick" and objet.customName == "§dBaguette" then
    event:getPlayer():sendMessage("§dZou !")
  end
end

server.registerEvents(Baguettes)

-- Ailleurs : joueur:give("minecraft:stick", 1, { name = "§dBaguette", lore = { "§7Clic droit" } })
```

Un joueur peut donner le même nom à un bâton sur une enclume, mais sans code de couleur :
ils y sont retirés. Mettre une couleur dans le nom suffit donc à distinguer l'objet du plugin.

### Réagir quand l'objet est utilisé

`PlayerItemUseEvent` est appelé quand un joueur fait un clic droit (ou un appui long, sur
écran tactile) avec un objet en main sans viser de bloc. C'est là qu'un plugin donne son
effet à un objet :

```lua
local Baguette = {}

function Baguette:onPlayerItemUse(event)
  local joueur = event:getPlayer()
  if event:getItem().name == "monserveur:baguette" then
    local x, y, z = joueur:getPosition()
    joueur:teleport(x, y + 10, z)
    joueur:sendMessage("§dZou !")
  end
end

server.registerEvents(Baguette)
```

Annuler l'événement empêche l'usage normal de l'objet (un aliment n'est pas mangé).
Tant que le joueur garde le clic appuyé, le jeu renvoie le geste toutes les 1,6 seconde :
l'événement est alors appelé de nouveau. Pour un tir continu, voir « Garder le clic
enfoncé » juste après. Pour un clic sur un bloc, c'est `PlayerInteractEvent` ; pour un
coup porté, `EntityDamageByEntityEvent`.

### Garder le clic enfoncé (armes automatiques)

Un objet créé avec `hold = true` se garde enfoncé : le jeu annonce au serveur le début de
l'appui puis le relâchement (il le déclare comme une lance, sans l'animation). Entre les
deux, `PlayerItemHoldEvent` est appelé **à chaque tick** (20 fois par seconde), et
`PlayerItemReleaseEvent` à la fin. `PlayerItemUseEvent` n'est appelé qu'une fois, au début
de l'appui ; l'annuler empêche l'appui de commencer.

```lua
server.items.create("monserveur:mitraillette", { name = "Mitraillette", icon = "iron_spear", hold = true })

local Arme = {}

function Arme:onPlayerItemHold(event)
  -- Une balle tous les 3 ticks (un peu moins de 7 par seconde), dès le premier tick
  if event:getItem().name == "monserveur:mitraillette" and event:getTicks() % 3 == 0 then
    local joueur = event:getPlayer()
    local x, y, z = joueur:getPosition()
    local yaw, pitch = math.rad(joueur:getYaw()), math.rad(joueur:getPitch())
    local dx, dy, dz = -math.sin(yaw) * math.cos(pitch), -math.sin(pitch), math.cos(yaw) * math.cos(pitch)
    server.entities.shoot("minecraft:snowball", x, y + 1.5, z, dx, dy, dz, { speed = 3, damage = 4 })
  end
end

function Arme:onPlayerItemRelease(event)
  event:getPlayer():sendTip("Rafale de " .. event:getTicks() .. " ticks")
end

server.registerEvents(Arme)
```

L'appui s'arrête aussi quand l'objet quitte la main (changement de case, objet retiré), à la
mort ou en spectateur : `PlayerItemReleaseEvent` est alors appelé. Sur écran tactile, c'est
l'appui long. `holdSpeed` règle la vitesse de marche pendant l'appui (1 : normale). Un objet
`hold` ne peut pas se manger (`food`).

### À savoir

- **Créez vos objets au chargement du plugin**, pas plus tard. Le jeu reçoit la liste des
  objets une seule fois, à la connexion : un objet créé pendant que des joueurs sont en
  jeu ne leur apparaît qu'à leur prochaine connexion (la console le signale).
- **L'image est celle d'un objet du jeu**, désignée par son nom de texture — qui n'est pas
  toujours le nom de l'objet. Si le jeu ne connaît pas le nom, l'objet s'affiche **vide**.
  Noms vérifiés auprès du jeu : `apple`, `emerald`, `rabbit_stew`, `breeze_rod`,
  `trial_key`, `ominous_trial_key`, `wind_charge`, `bundle`, et les lances `wood_spear`,
  `stone_spear`, `copper_spear`, `iron_spear`, `gold_spear`, `diamond_spear`,
  `netherite_spear` (notez `wood` et `gold`, pas `wooden` ni `golden`).
- **Épées, pioches, haches, pelles, houes et armures du jeu n'ont pas d'image à leur nom** :
  `diamond_sword` ou `netherite_sword` donnent un objet vide (la console le signale).
  Pour une arme ou un outil, prenez une lance, ou mieux, votre propre image.
- **Le plus sûr : votre propre image**, par un pack de ressources. Trois petits fichiers
  suffisent, voir [PACKS.md](PACKS.md).
- Dans la sauvegarde d'un joueur, l'objet est rangé sous son nom. Si le plugin est retiré,
  l'objet disparaît de l'inventaire au chargement.
- Un objet créé se modifie ensuite comme un autre (`server.items.modify`), et répond aux
  mêmes événements (`PlayerItemConsumeEvent`…).
- 2 000 objets créés au plus.

## Créer des blocs

Un plugin peut ajouter des blocs qui n'existent pas dans Minecraft. Comme un objet créé, le
bloc est **déclaré au jeu du joueur** à sa connexion : sa dureté et sa lumière sont
appliquées par le jeu lui-même, donc réellement réglables.

```lua
server.blocks.create("monserveur:minerai_rubis", {
  name = "Minerai de rubis",
  texture = "minerai_rubis",
  hardness = 3,
  category = "nature",
  drops = { ["monserveur:rubis"] = 1 },
})

server.blocks.create("monserveur:lampe", { name = "Lampe", texture = "lampe", light = 15 })
```

Par défaut, le bloc est un cube plein, avec la même image sur ses six faces. L'objet qui
le pose porte le même nom : `joueur:give("monserveur:minerai_rubis", 16)`.

**Apparence**

| Réglage | Type | Effet | Par défaut |
|---|---|---|---|
| `name` | texte | nom affiché au joueur | le nom du bloc |
| `texture` | texte | image : un nom de `textures/terrain_texture.json` (pack de ressources), ou d'un bloc du jeu (`stone`, `diamond_block`…) | `stone` |
| `textureTop`, `textureBottom` | texte | image du dessus, du dessous, quand elles diffèrent des côtés (une bûche, un gazon) | celle de `texture` |
| `textureFront` | texte | image de la face avant, pour un bloc tourné vers le joueur (`rotation = "facing"`) | celle de `texture` |
| `rotation`, `stages` | | orientation à la pose, stades de croissance : voir « Blocs à états » | aucun |
| `transparent` | vrai ou faux | les parties vides de l'image laissent voir à travers, et la lumière passe (vitre, feuillage, plante) | faux |
| `translucent` | vrai ou faux | l'image se mélange à ce qu'il y a derrière selon son opacité, pixel par pixel (eau, glace, verre teinté) ; rend aussi le bloc `transparent` | faux |
| `geometry` | texte | forme : un modèle du jeu (`minecraft:geometry.cross` pour une plante) ou de votre pack (`geometry.ma_dalle`) | cube plein |
| `culling` | texte | règles de masquage des faces de votre pack (dossier `block_culling`, identifiant `monpack:culling.verre`), pour cacher par exemple les faces collées à un bloc identique ; la forme doit venir de votre pack (`geometry`) | aucune |
| `light` | nombre (0 à 15) | lumière émise | 0 |

**Comportement**

| Réglage | Type | Effet | Par défaut |
|---|---|---|---|
| `hardness` | nombre | dureté, à l'échelle du jeu (terre 0,5 ; pierre 1,5 ; obsidienne 50) | 1,5 |
| `tool` | texte | outil qui convient : `pickaxe`, `axe`, `shovel`, `hoe`, `sword`, `shears` | aucun |
| `tier` | texte | matériau minimal de cet outil pour que le bloc rende son butin : `wood`, `gold`, `stone`, `copper`, `iron`, `diamond`, `netherite` | butin même à la main |
| `xp`, `xpMax` | nombre | expérience rendue quand il est cassé (un nombre tiré entre les deux ; `xp` seul : toujours ce nombre) | aucune |
| `solid` | vrai ou faux | arrête les joueurs ; `false` pour une plante, qu'on traverse | vrai |
| `width`, `height` | nombre (0,0625 à 1) | boîte du bloc, en blocs : centrée, posée au sol. C'est elle qu'on vise et elle qui arrête le joueur (`height = 0.5` pour une dalle) | 1 et 1 : le cube entier |
| `box` | liste de six nombres (0 à 1) | boîte libre, en blocs : deux coins opposés `{ x1, y1, z1, x2, y2, z2 }`, au seizième près. Pour un modèle qui n'est ni centré ni posé au sol : accroché en haut, collé au fond du bloc… Elle tourne avec le bloc (`rotation`) et remplace `width` et `height` | aucune : `width` et `height` |
| `friction` | nombre (0,1 à 1) | glissance (glace : 0,98) | 0,6 |
| `drops`, `falls`, `needsFloor`, `breakable` | | butin et comportement, comme dans `server.blocks.modify` | se rend lui-même |
| `category`, `group`, `creative` | | place dans le menu créatif, comme pour un objet | onglet `construction` |

Quelques blocs types :

```lua
-- Un minerai : pioche en fer au moins, rend un rubis et un peu d'expérience
server.blocks.create("monserveur:minerai_rubis", {
  name = "Minerai de rubis", texture = "minerai_rubis",
  hardness = 3, tool = "pickaxe", tier = "iron", xp = 3, xpMax = 7,
  drops = { ["monserveur:rubis"] = 1 },
})

-- Une bûche : le dessus diffère des côtés, se travaille à la hache
server.blocks.create("monserveur:buche_rouge", {
  name = "Bûche rouge", texture = "buche_rouge_cote", textureTop = "buche_rouge_dessus", textureBottom = "buche_rouge_dessus",
  hardness = 2, tool = "axe",
})

-- Une fleur : en croix, on la traverse, elle se détache si le sol disparaît
server.blocks.create("monserveur:fleur_bleue", {
  name = "Fleur bleue", texture = "fleur_bleue",
  geometry = "minecraft:geometry.cross", transparent = true, solid = false,
  hardness = 0, needsFloor = true, category = "nature",
})

-- Un sable qui tombe
server.blocks.create("monserveur:sable_noir", { name = "Sable noir", texture = "sable_noir", hardness = 0.5, tool = "shovel", falls = true })
```

### Blocs à états : orientation et croissance

Un bloc créé peut avoir plusieurs états. Deux usages sont prévus, l'un ou l'autre par bloc.

**S'orienter à la pose** — `rotation` :

| Valeur | Effet | Exemple |
|---|---|---|
| `"axis"` | le bloc se couche selon la face où on le pose : debout sur le sol, couché contre un mur | bûche, pilier |
| `"facing"` | sa face avant (`textureFront`) regarde le joueur qui le pose | four, coffre |

```lua
server.blocks.create("monserveur:tronc_rouge", {
  name = "Tronc rouge", texture = "tronc_cote", textureTop = "tronc_dessus", textureBottom = "tronc_dessus",
  hardness = 2, tool = "axe", rotation = "axis",
})

server.blocks.create("monserveur:fourneau", {
  name = "Fourneau", texture = "fourneau_cote", textureFront = "fourneau_avant",
  hardness = 3, tool = "pickaxe", rotation = "facing",
})
```

**Pousser** — `stages`, la liste des images du bloc, de la pousse à la maturité (de 2 à
16) :

```lua
server.blocks.create("monserveur:baie_rubis", {
  name = "Baie de rubis", stages = { "baie_1", "baie_2", "baie_3" },
  geometry = "minecraft:geometry.cross", transparent = true, solid = false, hardness = 0,
  needsFloor = true, category = "nature",
  drops = { ["monserveur:rubis"] = 2, ["monserveur:baie_rubis"] = 1 },
})
```

- Le bloc se pose au premier stade et avance d'un stade de temps en temps, tout seul, tant
  que le chunk est proche d'un joueur. Comptez quelques minutes par stade.
- **Mûr** (dernier stade), il rend son butin (`drops`). **Avant**, il ne rend que lui-même,
  de quoi le replanter.
- Chaque stade passe par `BlockGrowEvent`, qu'un plugin peut annuler.
- Il pousse sur n'importe quel bloc : pour exiger un sol particulier, écoutez
  `BlockPlaceEvent`.

### Le faire réagir : clic, courant, ticks

Un bloc créé peut avoir un comportement, donné à sa création ou plus tard par
`server.blocks.setBehaviour(nom, réglages)` :

```lua
server.blocks.create("monserveur:generateur", {
  name = "Générateur", texture = "redstone_block",
  power = 15,                                -- il alimente la redstone autour de lui
})

server.blocks.create("monserveur:alarme", {
  name = "Alarme", texture = "note_block",
  onRedstone = function(bloc, puissance, avant)        -- le courant reçu change
    if puissance > 0 and avant == 0 then server.broadcast("§cAlarme !") end
  end,
  onInteract = function(joueur, bloc, event)            -- clic droit
    joueur:sendMessage("Alarme en " .. bloc:getX() .. " " .. bloc:getY() .. " " .. bloc:getZ())
    return true                                         -- true : le clic du jeu est annulé
  end,
  randomTick = true,
  onRandomTick = function(bloc) end,                    -- de temps en temps, comme une culture
  onScheduledUpdate = function(bloc) end,               -- après monde:scheduleBlockUpdate
})
```

| Réglage | Effet |
|---|---|
| `power` | puissance de redstone qu'il émet (0 à 15), comme un bloc de redstone |
| `onRedstone(bloc, puissance, avant)` | le courant qu'il reçoit change ; il réagit au courant comme une lampe |
| `onInteract(joueur, bloc, event)` | clic droit ; rendre `true` annule le clic du jeu |
| `onBreak(joueur, bloc, event)`, `onPlace(joueur, bloc, event)` | cassé, posé (`event:cancel()` l'empêche) |
| `randomTick`, `onRandomTick(bloc)` | il reçoit les ticks aléatoires, comme une culture |
| `onScheduledUpdate(bloc)` (ou `onUpdate`) | appelé après `monde:scheduleBlockUpdate(x, y, z, ticks)` |

### L'image d'un bloc

Dans le pack de ressources, à côté de `item_texture.json` :

`textures/terrain_texture.json`

```json
{
  "resource_pack_name": "monserveur",
  "texture_name": "atlas.terrain",
  "padding": 8,
  "num_mip_levels": 4,
  "texture_data": {
    "minerai_rubis": { "textures": "textures/blocks/minerai_rubis" }
  }
}
```

et l'image `textures/blocks/minerai_rubis.png` (16 × 16). Voir [PACKS.md](PACKS.md) pour
le reste du pack ; `docs/exemples/pack-exemple.mcpack` en contient deux.

### À savoir

- Comme les objets, **les blocs se créent au chargement du plugin** : le jeu ne reçoit leur
  déclaration qu'à la connexion.
- **Vitesse de casse.** `hardness` suit l'échelle du jeu : à la main, comptez une fois et
  demie ce nombre en secondes (3 → 4,5 s). Avec `tool`, le bloc est étiqueté pour que
  l'outil indiqué aille vite, comme sur un bloc du jeu. À la différence du jeu, un bloc
  qui exige un outil (`tier`) ne se casse pas plus lentement à la main : il ne rend
  simplement rien.
- Une forme autre que le cube (`geometry`) vient du jeu ou de votre pack de ressources
  (dossier `models/blocks/`). `width` et `height` règlent la boîte **chez le joueur** ; le
  serveur, lui, ne connaît que deux cas : plein (`solid`, cube entier) ou traversable. Une
  dalle créée arrête donc les créatures comme un cube entier, et la vérification des
  déplacements du joueur la traite comme un bloc plein.
- `culling` renvoie à un fichier `block_culling/<nom>.json` de votre pack. Exemple pour
  un bloc d'eau ou de verre dont les faces collées à un bloc identique disparaissent
  (une règle par direction, `bone` et `cube` désignent la forme `geometry`) :

  ```json
  {"format_version": "1.21.80", "minecraft:block_culling_rules": {
    "description": {"identifier": "monpack:culling.verre"},
    "rules": [{"direction": "up", "condition": "same_block", "cull_against_full_and_opaque": false,
               "geometry_part": {"bone": "verre", "cube": 0, "face": "up"}}]}}
  ```
- Dans le monde enregistré, le bloc est rangé sous un numéro tiré de son nom. Si le plugin
  est retiré, les blocs déjà posés s'affichent comme des blocs inconnus ; ils reviennent
  quand le plugin revient.
- Pas encore possible : orientation et stades sur un même bloc, image différente pour
  chacun des quatre côtés, sons propres, entités.
- 2 000 blocs créés au plus.

## Créer des créatures

Un plugin peut créer une créature à partir d'une créature du jeu. Elle en garde
**l'apparence et le comportement** (une vache se promène, suit le blé, se reproduit), avec
**ses propres valeurs** : vie, vitesse, taille, butin, expérience, nom affiché.

```lua
server.entities.create("monserveur:vache_doree", {
  looks = "minecraft:cow",
  name = "Vache dorée",
  health = 40,
  scale = 1.5,
  drops = { ["minecraft:gold_ingot"] = { 1, 3 }, ["minecraft:leather"] = 1 },
  xp = 5, xpMax = 9,
})

-- Un loup géant et rapide, sans nom affiché
server.entities.create("monserveur:loup_alpha", { looks = "minecraft:wolf", health = 60, speed = 0.45, scale = 2 })
```

| Réglage | Type | Effet | Par défaut |
|---|---|---|---|
| `looks` | texte | **obligatoire** : la créature du jeu dont elle part | — |
| `ownModel` | vrai ou faux | son apparence vient du pack de ressources (voir « Lui donner sa propre apparence ») | faux |
| `name` | texte | nom affiché au-dessus d'elle | aucun |
| `nameVisible` | vrai ou faux | le nom se voit de loin ; `false` : seulement en la visant | vrai |
| `health` | nombre (1 à 1024) | points de vie | ceux de l'espèce |
| `invulnerable` | vrai ou faux | elle ne perd jamais de vie sous les coups (joueurs, créatures, projectiles, feu, foudre) : ni recul, ni clignotement rouge. `CreatureDamageEvent` est quand même appelé, pour réagir au coup (ouvrir un menu, récolter…). Pour un décor, un PNJ ou une cible : contrairement à `event:cancel()`, le coup ne porte pas même si le plugin répond en retard. Aucune créature ne la prend pour proie (un vindicateur ne s'en prend pas à une créature invulnérable qui a l'apparence d'un golem de fer) ; pareil pour une créature immobile (`setStatic(true)`) | faux |
| `speed` | nombre (0,01 à 1) | vitesse, à l'échelle du jeu (vache 0,25 ; loup 0,3) | celle de l'espèce |
| `scale` | nombre (0,1 à 10) | taille par rapport à l'espèce (2 : deux fois plus grande) ; agrandit aussi sa boîte de collision | 1 |
| `width`, `height` | nombre (0,1 à 16) | boîte de collision propre, en blocs (largeur et hauteur, toujours les deux) : là où on peut la viser et la frapper, et ce qui bute contre les blocs | celle de l'espèce, à l'échelle de `scale` |
| `hostile` | vrai ou faux | elle s'en prend aux joueurs qu'elle voit (voir « Créatures hostiles ») | comme son espèce : un zombie attaque, une vache non |
| `attackDamage` | nombre | dégâts d'un de ses coups, en points de vie (2 = un cœur) | 3, ou ceux de l'espèce |
| `sight` | nombre (1 à 64) | distance, en blocs, à laquelle elle repère un joueur | 16, ou celle de l'espèce |
| `knockbackResistance` | nombre (0 à 1) | résistance au recul quand on la frappe : 0 recule entièrement, 1 ne bouge pas (un monstre qui recule à chaque coup n'arrive jamais à frapper) | celle de l'espèce (1 pour le golem de fer, 0 pour la plupart) |
| `projectile` | texte | elle tire ce projectile au lieu de frapper (voir « Tireurs et explosifs ») : `"minecraft:arrow"`, `"minecraft:snowball"`, `"minecraft:small_fireball"`… | celui de l'espèce (flèche du squelette), sinon aucun |
| `projectileDamage` | nombre | dégâts d'un projectile, en points de vie | 3 |
| `shootInterval` | nombre | secondes entre deux tirs | 2 |
| `shootRange` | nombre (2 à 48) | distance de tir, en blocs | 15 |
| `potion` | texte | ce que contiennent ses potions, avec `projectile = "minecraft:splash_potion"` : `poison`, `slowness`, `weakness`, `harming`, `healing`, `regeneration`… (voir [CONSOLE.md](CONSOLE.md), « Potions ») | de l'eau |
| `explosion` | nombre (0,5 à 8) | elle explose au contact, comme un creeper : la puissance (3 pour un creeper, 4 pour de la TNT) | celle de l'espèce, sinon aucune |
| `drops` | table | butin à sa mort ; `{}` : rien | celui de l'espèce |
| `xp`, `xpMax` | nombre | expérience quand un joueur la tue | de 1 à 3 |

Avec `width` et `height`, la boîte ne dépend plus de `scale` : on peut afficher une créature
énorme avec une petite boîte, ou l'inverse.

```lua
-- Un grand golem difficile à toucher : affiché deux fois plus grand, boîte d'un bloc sur deux
server.entities.create("monserveur:colosse", { looks = "minecraft:iron_golem", scale = 2, width = 1, height = 2 })
```

Créatures de départ possibles (`looks`) : `cow, pig, sheep, chicken, rabbit, mooshroom, goat, llama, horse, donkey, mule, wolf, cat, villager, iron_golem`, et les monstres : `zombie, husk, drowned, zombie_villager, skeleton, stray, creeper, spider, cave_spider, silverfish, wither_skeleton, vindicator, pillager, enderman, slime, witch`, et trois volants : `blaze, ghast, phantom`.

Le butin s'écrit avec une quantité fixe ou une fourchette :

```lua
drops = { ["minecraft:gold_ingot"] = 2 }           -- toujours 2
drops = { ["minecraft:gold_ingot"] = { 1, 3 } }    -- de 1 à 3
```

### Créatures hostiles

Avec `hostile = true`, une créature s'en prend aux joueurs : elle repère le plus proche,
le poursuit et le frappe au contact, une fois par seconde.

```lua
-- Un ogre : une grande vache qui attaque
server.entities.create("monserveur:ogre", {
  looks = "minecraft:cow", name = "Ogre", scale = 1.8,
  health = 60, hostile = true, attackDamage = 6, sight = 20,
  drops = { ["minecraft:emerald"] = { 1, 2 } }, xp = 10,
})

-- Un zombie d'élite : plus de vie, plus rapide, frappe plus fort
server.entities.create("monserveur:zombie_elite", {
  looks = "minecraft:zombie", name = "Zombie d'élite",
  health = 40, speed = 0.3, attackDamage = 5,
})

-- Un zombie apprivoisé, qui ne fait de mal à personne
server.entities.create("monserveur:zombie_doux", { looks = "minecraft:zombie", hostile = false })
```

- Elle n'attaque que les joueurs en **survie ou en aventure**, jamais en créatif ni en
  spectateur.
- Elle suit sa cible un peu au-delà de `sight`, puis abandonne et reprend sa promenade.
- Frappée par un joueur, elle se retourne contre lui au lieu de fuir.
- Le message de mort du joueur porte son nom : « tué par Ogre ».
- `CreatureDamageEvent` et `CreatureDeathEvent` valent pour elle comme pour les autres ;
  les coups qu'elle porte à un joueur passent par `EntityDamageEvent`.

Basalt connaît dix-neuf monstres du jeu, hostiles d'eux-mêmes :

| Monstre | Vie | Attaque |
|---|---|---|
| `zombie`, `husk`, `drowned`, `zombie_villager` | 20 | frappe (3) |
| `skeleton`, `stray` | 20 | **tire des flèches** (3) à 15 blocs |
| `creeper` | 20 | **explose** au contact (puissance 3) |
| `spider` | 16 | frappe (2) |
| `cave_spider` | 12 | frappe (2) et **empoisonne** sept secondes |
| `silverfish` | 8 | frappe (1) |
| `wither_skeleton` | 20 | frappe (8) |
| `vindicator` | 24 | frappe (13) |
| `pillager` | 24 | **tire des flèches** (4) à 12 blocs |
| `enderman` | 40 | **neutre** : ne frappe (7) que le joueur qui l'a frappé, et se téléporte une fois sur deux quand on le touche |
| `witch` | 26 | **lance des potions** à 10 blocs : poison, lenteur, dégâts ou faiblesse |
| `blaze` | 20 | **vole** à hauteur d'homme et **tire des petites boules de feu** (5) par rafales de trois, à 16 blocs ; elles enflamment le joueur |
| `ghast` | 10 | **vole** haut et loin, **crache des boules de feu qui explosent** à 28 blocs ; un joueur qui en frappe une la renvoie |
| `phantom` | 20 | **vole** en cercle au-dessus du joueur, fond sur lui et mord (6) ; brûle au soleil ; vient de lui-même la nuit chercher les joueurs restés trois jours sans dormir |
| `slime` | 1, 4 ou 16 | trois tailles ; frappe (0, 2 ou 4) ; un gros se divise en plus petits à sa mort |

Zombies, squelettes, creepers et araignées apparaissent d'eux-mêmes dans le noir autour des
joueurs en survie (voir [MONDE.md](MONDE.md), « Monstres dans le noir ») ; les autres
s'obtiennent par `summon` ou `server.entities.spawn`. `CreatureSpawnEvent` est appelé pour
chacun : l'annuler l'empêche d'apparaître. Les créatures créées n'apparaissent d'elles-mêmes
qu'avec une règle `spawn` (voir « Apparition naturelle »).

### Tireurs et explosifs

`projectile` fait d'une créature un tireur : à portée et la vue dégagée, elle s'arrête et
tire sur le joueur ; sinon elle s'approche. `explosion` en fait une bombe : au contact,
elle allume sa mèche et explose une seconde et demie plus tard si le joueur ne s'est pas
éloigné de plus de 7 blocs. L'une ou l'autre rend hostile une créature paisible.

```lua
-- Un archer de glace : un squelette qui tire des boules de neige, vite et de loin
server.entities.create("monserveur:archer_glace", {
  looks = "minecraft:stray", name = "Archer de glace", health = 30,
  projectile = "minecraft:snowball", projectileDamage = 2, shootInterval = 0.8, shootRange = 24,
})

-- Un mage : un villageois qui lance des boules de feu (elles explosent en touchant)
server.entities.create("monserveur:mage", {
  looks = "minecraft:villager", name = "Mage", hostile = true,
  projectile = "minecraft:fireball", projectileDamage = 4, shootInterval = 3,
})

-- Un soigneur : il lance des potions de soin (sur les joueurs : hostile de nom seulement)
server.entities.create("monserveur:soigneur", {
  looks = "minecraft:villager", name = "Soigneur", hostile = true,
  projectile = "minecraft:splash_potion", potion = "strong_healing", shootInterval = 4,
})

-- Une vache piégée
server.entities.create("monserveur:vache_piegee", { looks = "minecraft:cow", explosion = 2 })
```

- Un projectile dont le nom contient `fireball` file droit. La grosse (`fireball`, celle du
  ghast) **explose** à l'impact ; la petite (`small_fireball`, celle du blaze) blesse et
  enflamme le joueur cinq secondes, sans exploser. Les autres retombent comme une flèche et blessent ce qu'ils touchent.
- Une créature créée à partir d'un `blaze`, d'un `ghast` ou d'un `phantom` **vole** comme lui.
- `projectile` attend une entité que le jeu sait afficher (`arrow`, `snowball`, `egg`,
  `small_fireball`, `fireball`, `thrown_trident`, `llama_spit`…). Un nom inconnu du jeu
  ne s'affiche pas, mais blesse quand même.
- `mob-griefing: false` (section `gameplay` de `basalt.yml`) : les explosions blessent sans rien casser.

### Tirer un projectile depuis un plugin

```lua
-- nom, point de départ (x, y, z), direction (dx, dy, dz), réglages
server.entities.shoot("minecraft:arrow", x, y + 1.6, z, 0, 0, 1, { speed = 1.6, damage = 3 })
```

| Réglage | Sens | Par défaut |
|---|---|---|
| `speed` | vitesse, en blocs par tick (de 0,05 à 4) | 1,6 (une flèche) |
| `damage` | dégâts, en points de vie | 3 |
| `gravity` | ce qu'il perd vers le bas à chaque tick ; 0 : il file droit | 0,05 |
| `explosion` | puissance de l'explosion à l'impact ; 0 : aucune | 0 |

La direction n'a pas besoin d'être de longueur 1. Le projectile vole dix secondes au plus,
et s'arrête sur le premier bloc plein, joueur (en survie ou aventure) ou créature touché.

Deux événements suivent les projectiles et les explosions :

| Événement | Annulable | Méthodes | Modifiable |
|---|---|---|---|
| `ProjectileHitEvent` | oui (il disparaît sans blesser ni exploser) | `getProjectile()`, `getX()`, `getY()`, `getZ()`, `getTarget()` (`"block"`, `"player"`, `"creature"`), `getPlayer()`, `getEntity()` | — |
| `ExplosionEvent` | oui (rien n'explose) | `getX()`, `getY()`, `getZ()`, `getPower()`, `getWorld()` (nom du monde) — toute explosion : TNT, creeper, boule de feu, lit ou ancre qui saute | `setPower(n)` |

```lua
-- Une baguette : clic avec un bâton, une boule de feu part là où on regarde
local Baguette = {}
function Baguette:onPlayerItemUse(event)
  local joueur = event:getPlayer()
  if event:getItem().name ~= "minecraft:stick" then return end
  local x, y, z = joueur:getPosition()
  -- Le regard, d'après les angles du joueur
  local lacet, tangage = math.rad(joueur:getYaw()), math.rad(joueur:getPitch())
  local dx, dy, dz = -math.sin(lacet) * math.cos(tangage), -math.sin(tangage), math.cos(lacet) * math.cos(tangage)
  server.entities.shoot("minecraft:small_fireball", x + dx, y + 1.5 + dy, z + dz, dx, dy, dz, { speed = 1, gravity = 0, explosion = 1.5 })
end
server.registerEvents(Baguette)
```

### Lui donner sa propre apparence

Avec `ownModel = true`, la créature ne ressemble plus à celle dont elle part : son apparence
vient de votre pack de ressources, qui la définit **sous le même nom**. `looks` ne décide
alors plus que de son comportement.

```lua
server.entities.create("monserveur:gardien", {
  looks = "minecraft:iron_golem",   -- elle se comporte comme un golem de fer
  ownModel = true,                  -- son apparence vient du pack
  name = "Gardien",
  health = 80,
  width = 0.9, height = 2,          -- sa boîte, à la mesure de son modèle
})
```

Dans le pack, trois fichiers :

`entity/gardien.entity.json` — relie le nom de la créature à son modèle et à son image :

```json
{
  "format_version": "1.10.0",
  "minecraft:client_entity": {
    "description": {
      "identifier": "monserveur:gardien",
      "materials": { "default": "entity_alphatest" },
      "textures": { "default": "textures/entity/gardien" },
      "geometry": { "default": "geometry.gardien" },
      "render_controllers": [ "controller.render.default" ]
    }
  }
}
```

`models/entity/gardien.geo.json` — le modèle (identifiant `geometry.gardien`), tel que
l'exporte Blockbench en « Bedrock Entity » ;

`textures/entity/gardien.png` — son image.

À savoir :

- `identifier`, dans le fichier du pack, doit être **exactement** le nom donné à
  `server.entities.create`. Sinon la créature est invisible (seuls son ombre et son nom
  apparaissent).
- Donnez `width` et `height` : sans eux, la boîte est celle de l'espèce de départ, qui ne
  correspond sans doute pas à votre modèle.
- Sans animation dans le pack, la créature glisse sans bouger les membres. Les animations
  se déclarent dans le même fichier `.entity.json`, comme pour n'importe quel pack.
- Un joueur qui a refusé le pack voit la créature invisible : rendez le pack obligatoire
  (`force_resources`, voir [PACKS.md](PACKS.md)) si elle compte pour le jeu.
- Une animation du pack peut aussi être jouée à la demande, depuis le plugin :
  `creature:playAnimation("animation.monserveur.gardien.frappe")`. Déclarez-la dans le
  `.entity.json` (`"animations": { "frappe": "animation.monserveur.gardien.frappe" }`) ; le
  jeu la joue une fois, par-dessus les animations habituelles de la créature, puis la quitte.
  Pratique pour un boss : l'élan avant un coup, un cri au changement de phase.
- `docs/exemples/pack-exemple.mcpack` contient un exemple complet (le « Gardien de rubis »
  du plugin `docs/exemples/RubisPack`).

### La faire apparaître

```lua
server.entities.spawn("monserveur:vache_doree", x, y, z)
```

`server.entities.spawn` fait aussi apparaître une créature du jeu
(`server.entities.spawn("minecraft:pig", x, y, z)`). Dans la console et en jeu :
`summon monserveur:vache_doree`.

Exemple : une vache dorée à côté de chaque joueur qui arrive.

```lua
local Accueil = {}

function Accueil:onPlayerJoin(event)
  local x, y, z = event:getPlayer():getPosition()
  server.entities.spawn("monserveur:vache_doree", x + 2, y, z)
end

server.registerEvents(Accueil)
```

### Apparition naturelle

Avec `spawn`, la créature apparaît d'elle-même autour des joueurs, de 24 à 48 blocs, et
disparaît loin de tout joueur comme les monstres de la nuit :

```lua
server.entities.create("monserveur:spectre", {
  looks = "minecraft:zombie", name = "Spectre", health = 30,
  spawn = {
    weight = 20,              -- chances d'un essai par joueur et par seconde, en millièmes
    group = { 1, 3 },         -- taille du groupe
    light = "dark",           -- "dark" (comme les monstres), "bright", ou "any"
    biomes = { "swamp", "dark_forest" },   -- facultatif : tous les biomes sinon
    maxNearby = 4,            -- au plus 4 des siens près d'un joueur
    dimension = "overworld",  -- "overworld" (par défaut), "nether", "end" ou "any"
  },
})
```

Une créature hostile n'apparaît que si `spawn-monsters` est actif, une paisible si
`spawn-animals` l'est. `CreatureSpawnEvent` est appelé pour chacune.

### Une IA sur mesure

`onTick` est appelé chaque seconde pour chaque créature de cette sorte : le plugin décide de
ce qu'elle fait.

```lua
server.entities.create("monserveur:garde", {
  looks = "minecraft:vindicator", name = "Garde", hostile = true,
  onTick = function(garde)
    local x, y, z = garde:getPosition()
    local intrus
    for _, joueur in ipairs(server.getOnlinePlayers()) do
      local px, _, pz = joueur:getPosition()
      if (px - 100) ^ 2 + (pz - 100) ^ 2 < 15 ^ 2 then intrus = joueur end
    end
    if intrus then
      garde:attack(intrus)       -- il s'en prend à l'intrus
    else
      garde:calm()
      garde:walkTo(100, 100)     -- et revient à son poste
    end
  end,
})
```

| Ordre | Effet |
|---|---|
| `creature:walkTo(x, z, allure)` | marche jusqu'à ce point ; `allure` (facultative, 0,1 à 3) multiplie sa vitesse : 1 = sa pleine vitesse, comme quand elle poursuit, 1,3 = elle court. Sans elle, l'allure de promenade de son espèce. `calm()` l'oublie |
| `creature:pathTo(x, y, z, allure)` | comme `walkTo`, mais par un chemin calculé (40 blocs autour d'elle au plus) : elle monte les marches d'un bloc, en descend jusqu'à trois, contourne les murs et passe les portes en bois. Bloquée trois secondes, elle cherche un autre chemin ; sans chemin, elle va tout droit. Redemander le même point garde le chemin en cours. `allure` : 1 par défaut. Plus loin que 40 blocs, viser une étape sur la route |
| `creature:attack(joueur)` | s'en prend à ce joueur (créature hostile : `hostile = true` ou un monstre) |
| `creature:calm()` | oublie sa cible |
| `follow(joueur)`, `teleport(x, y, z)`, `setHealth(n)`, `setNameTag(texte)`, `kill()`, `remove()` | comme plus bas |

256 créatures au plus réfléchissent chaque seconde. `onTick` passe par `CreatureTickEvent`
(`event:getEntities()`), qu'un écouteur peut aussi recevoir.

### Réagir à ce qui arrive aux créatures

Quatre événements concernent toutes les créatures, celles du jeu comme celles des plugins :

| Événement | Annulable | Méthodes | Modifiable |
|---|---|---|---|
| `CreatureSpawnEvent` | oui (elle n'apparaît pas) | `getEntity()` | — |
| `CreatureDamageEvent` | oui (le coup ne porte pas) | `getEntity()`, `getDamage()`, `getCause()`, `getDamager()` | `setDamage(n)` |
| `CreatureDeathEvent` | non | `getEntity()`, `getKiller()` | — |
| `CreatureInteractEvent` | oui (le jeu ne fait rien d'autre : ni nourrir, ni tondre, ni monter) | `getEntity()`, `getPlayer()`, `getItem()` (objet en main ou `nil`) | — |

- `CreatureInteractEvent` : clic droit sur une créature, ou bouton d'interaction
  (`setInteractText`) sur mobile et manette. Pour un PNJ ou un coffre en créature :

  ```lua
  local pnj = server.entities.spawn("monplugin:marchand", x, y, z)
  pnj:setStatic(true)
  pnj:setInteractText("Parler")

  function Ecouteur:onCreatureInteract(event)
    if event:getEntity():getType() == "monplugin:marchand" then
      event:cancel()
      ouvrirBoutique(event:getPlayer())
    end
  end
  ```
- `getDamager()` et `getKiller()` rendent le joueur en cause, ou `nil` si ce n'en est pas un
  (un loup, une chute).
- `getCause()` vaut `"PLAYER_ATTACK"` ou `"CREATURE_ATTACK"`.
- `CreatureSpawnEvent` est appelé pour les créatures qu'on fait apparaître (`summon`,
  `server.entities.spawn`), pour les monstres de la nuit et pour les créatures de plugin qui
  apparaissent d'elles-mêmes ; pas encore pour les animaux que le monde place tout seul ni
  pour les naissances.

`getEntity()` rend la créature :

| Méthode | Rend |
|---|---|
| `getType()` | sa sorte : `"monserveur:vache_doree"` pour une créature créée, `"minecraft:cow"` sinon |
| `getLooks()` | la créature du jeu dont elle a l'apparence |
| `isCustom()` | vrai si elle vient d'un plugin |
| `isBaby()` | vrai pour un petit |
| `getPosition()` | `x, y, z` |
| `getWorldName()`, `getWorld()` | le nom de son monde, l'objet monde |
| `getHealth()`, `getMaxHealth()` | sa vie, au moment de l'événement |
| `getNameTag()` | le nom affiché au-dessus d'elle |
| `getId()` | son numéro, le temps qu'elle existe |

et permet d'agir sur elle : `setHealth(n)`, `setNameTag(texte)`, `kill()` (elle meurt et
rend son butin), `remove()` (elle disparaît sans rien rendre).

`setNameTag(texte)` accepte les couleurs `§` et `\n` pour écrire sur plusieurs lignes, sous
un seul fond (512 caractères au plus) : une créature invisible et immobile fait ainsi un
panneau de texte flottant (classement, informations…).

`hideFrom(joueur)` la cache à ce seul joueur (objet joueur ou pseudo), `showTo(joueur)` la lui
rend : les autres la voient toujours. Pas gardé si la créature est rangée (chunk quitté) puis
revient.

Exemple : un boss qui annonce sa mort, récompense celui qui l'a tué, et ne craint pas les
coups à main nue.

```lua
server.entities.create("monserveur:colosse", { looks = "minecraft:iron_golem", name = "Colosse", health = 200, scale = 1.5, drops = {} })

local Boss = {}

---@param event Event
function Boss:onCreatureDamage(event)
  local creature, joueur = event:getEntity(), event:getDamager()
  if creature:getType() ~= "monserveur:colosse" then return end
  if joueur and joueur:getItemInHand() == "" then
    event:cancel()
    joueur:sendMessage("§7Vos poings ne lui font rien.")
  else
    creature:setNameTag("Colosse §c" .. math.floor(creature:getHealth() - event:getDamage()) .. " ♥")
  end
end

---@param event Event
function Boss:onCreatureDeath(event)
  local creature, joueur = event:getEntity(), event:getKiller()
  if creature:getType() == "monserveur:colosse" and joueur then
    server.broadcast("§6" .. joueur:getName() .. " a vaincu le Colosse !")
    joueur:give("minecraft:diamond", 5)
  end
end

server.registerEvents(Boss)
```

La créature donnée par un événement est un instantané : ses valeurs sont celles du moment
de l'événement, et `setHealth` ou `setNameTag` sont appliqués juste après les écouteurs.

### À savoir

- Aucun pack de ressources n'est nécessaire : le jeu du joueur reçoit une créature qu'il
  connaît, agrandie et nommée.
- La créature est enregistrée avec le monde sous son nom. Si le plugin est retiré, elle
  redevient une créature ordinaire de son espèce.
- Deux créatures créées à partir de la même espèce se reproduisent entre elles comme
  celle-ci ; le petit est une créature ordinaire de l'espèce.
- Sans `spawn`, elles n'apparaissent pas toutes seules : c'est le plugin qui les fait
  apparaître.
- Une créature créée à partir d'une créature aquatique (`cod`, `salmon`, `squid`, `dolphin`,
  `axolotl`, `guardian`…) nage comme elle ; avec `spawn`, elle apparaît dans l'eau.

## Écrire ses plugins dans VS Code

VS Code peut proposer les fonctions de Basalt, afficher leur aide et souligner les fautes.
En bref : installez l'extension **Lua** (éditeur « sumneko »), puis ouvrez le dossier du
serveur dans VS Code — il contient déjà le fichier `.luarc.json` qui fait le lien.

Le tutoriel pas à pas, avec les autres installations et le dépannage :
[VSCODE.md](VSCODE.md).

## Référence de l'API

Tout passe par la table globale `server`.

### Fonctions

| Fonction | Rôle |
|---|---|
| `server.registerEvents(écouteur)` | enregistrer un écouteur d'événements (voir [Événements](#événements)) |
| `server.registerEvent(nom, fonction, priorité, annulés)` | une seule fonction pour un événement |
| `server.millis()` | horloge en millisecondes, pour mesurer une durée ou découper un long travail |
| `server.command(nom, description, fonction)` | déclarer une commande console |
| `server.log(texte)` | écrire une ligne d'information, préfixée du nom du plugin |
| `server.broadcast(texte)` | envoyer un message à tous les joueurs en jeu |
| `server.inventory(titre, taille, options)` | créer un écran de coffre de 27 ou 54 cases (voir « Inventaires ») |
| `server.form(titre, texte)`, `server.modal(…)`, `server.customForm(titre)` | formulaires du jeu (voir [FORMULAIRES.md](FORMULAIRES.md)) |
| `server.getPlayer(pseudo)` | le joueur en jeu (majuscules indifférentes), ou `nil` |
| `server.getOnlinePlayers()` | la liste des joueurs en jeu (objets joueur) |
| `server.getScheduler()` | le planificateur, en ticks (voir [Tâches planifiées](#tâches-planifiées)) ; le même que `self:getScheduler()` |
| `server.getAsyncPool()` | les tâches sur un autre fil (voir [Tâches asynchrones](#tâches-asynchrones-asynctask)) |
| `server.database.sqlite(nom)`, `server.database.mysql(options)`, `server.database.mongodb(options)` | bases de données (voir [Fichiers et configuration](#fichiers-et-configuration)) |
| `server.saveData(nom, valeur)`, `server.loadData(nom, défaut)` | données enregistrées (voir [Fichiers et configuration](#fichiers-et-configuration)) |
| `server.getConfig(défauts)` | réglages de `plugin_data/<nom>/config.yml` |
| `server.getDataFolder()`, `server.getResource(nom)`, `server.saveResource(nom)`, `server.saveDefaultConfig()` | dossiers et fichiers fournis (voir [Fichiers et configuration](#fichiers-et-configuration)) |
| `server.warn(texte)` | écrire un avertissement |
| `server.getMotd()` | nom du serveur affiché dans la liste des serveurs |
| `server.setMotd(texte)` | changer ce nom (64 caractères au plus) |
| `server.stop()` | arrêter le serveur proprement |
| `server.items.modify(nom, valeurs)`, `server.items.reset(nom)` | changer un objet du jeu (voir « Modifier objets et blocs ») |
| `server.items.create(nom, réglages)` | créer un objet nouveau (voir « Créer des objets ») |
| `server.blocks.create(nom, réglages)` | créer un bloc nouveau (voir « Créer des blocs ») |
| `server.entities.create(nom, réglages)` | créer une créature à partir d'une créature du jeu (voir « Créer des créatures ») |
| `server.entities.spawn(nom, x, y, z)` | faire apparaître une créature, du jeu ou créée |
| `server.blocks.modify(nom, valeurs)`, `server.blocks.reset(nom)` | changer un bloc du jeu |

Précisions :

- `joueur:kick`, `server.setMotd` et `server.stop` prennent effet **quand votre
  fonction se termine**, pas au milieu de son exécution.
- `joueur:getPosition()` renvoie la dernière position acceptée par le serveur, mise à
  jour à chaque tick. Avec `movement-check: true` (par défaut, section `players` de `basalt.yml`), une position
  invalide (plus de 5 blocs d'un coup) est refusée et n'apparaît donc pas ici. Basalt n'a pas
  d'anti-triche intégré : un plugin peut en faire un avec `PlayerMoveEvent`,
  `EntityDamageByEntityEvent`, `BlockBreakEvent` et `PlayerInteractEvent`, tous annulables.

### Constantes

| Constante | Exemple | Contenu |
|---|---|---|
| `server.version` | `"0.1.0"` | version de Basalt |
| `server.game_version` | `"1.26.65"` | version du jeu annoncée par le serveur |
| `server.protocol` | `2225` | protocole annoncé par le serveur |
| `server.max_players` | `20` | nombre maximal de joueurs |
| `TextFormat.GREEN`, `RED`, `GOLD`… | `"§a"` | couleurs et styles du chat, comme dans PocketMine (liste dans [le guide du débutant](DEBUTER.md#5-parler-aux-joueurs-en-couleurs)) |
| `GameMode.SURVIVAL`, `CREATIVE`, `ADVENTURE`, `SPECTATOR` | `0` à `3` | modes de jeu |

## Sécurité : un plugin n'a que ce que le serveur lui donne

Par défaut (`sandbox: true`, section `plugins` de `basalt.yml`), un plugin ne voit que :

- l'objet `server` : événements, commandes, tâches planifiées, joueurs, fichiers du plugin (ses
  données dans `plugin_data/<nom>/`, ses `resources/` en lecture), heure ;
- le langage Lua de base : `string`, `table`, `math`, `utf8`, `coroutine`, et les fonctions
  `pairs`, `ipairs`, `next`, `select`, `type`, `tostring`, `tonumber`, `error`, `assert`,
  `pcall`, `xpcall`, `setmetatable`, `getmetatable`, `rawget`, `rawset`, `rawequal`, `rawlen` ;
- `print` (écrit dans la console du serveur) et `require` pour ses propres fichiers (`src/`).

Tout le reste n'existe pas pour lui : `io`, `os`, `debug`, `package`, `load`, `loadfile`,
`dofile`, `collectgarbage`. Il ne peut donc ni toucher aux fichiers de la machine, ni lancer
un programme, ni charger du code natif ou compilé.

### Un plugin ne peut pas bloquer le serveur

Les plugins tournent sur leur propre fil d'exécution, séparé de la boucle du serveur. Le
serveur leur transmet les événements et n'attend leur réponse qu'un instant (25 millièmes de
seconde, 150 pour les événements dont il lit le résultat, comme `PlayerLoginEvent`). Un plugin en règle répond bien avant, et
tout se passe comme s'il était appelé directement. Si un plugin traîne :

- le serveur continue sans lui : réseau, joueurs et monde ne ralentissent pas ;
- un appel Lua qui dépasse un quart de seconde est interrompu (3 secondes au chargement) ;
- au troisième dépassement, le plugin est désactivé jusqu'au prochain `reload` ;
- les événements arrivés entre-temps attendent dans une file de 1024 places ; au-delà, ils
  sont abandonnés, et la console nomme le plugin responsable ;
- la mémoire d'un plugin est plafonnée (`memory-mb`, section `plugins` de `basalt.yml`, 64 Mo par défaut).
  Seul compte ce qu'il garde : au dépassement, les objets abandonnés sont d'abord ramassés (environ
  30 ms pour 64 Mo, prises sur le temps du plugin), et l'appel n'est interrompu que s'il en reste
  plus de quinze seizièmes de la limite.

Conséquence à connaître : si un plugin met plus de 150 millièmes de seconde à répondre à
`PlayerLoginEvent`, le joueur est accepté sans son avis ; et ce qu'un plugin en retard demande
(`setHealth`, `kick`…) est appliqué quand il a fini, pas avant.

Pour un plugin de confiance qui a besoin de plus, nommez-le dans `basalt.yml` (`trusted: [Nom1, Nom2]`, section `plugins`) :
il retrouve toute la bibliothèque standard de Lua, et la console le signale à chaque chargement.

Une seule opération très longue de la bibliothèque standard (une recherche de motif
pathologique sur un texte énorme) ne peut pas être interrompue en cours de route : elle occupe
le fil des plugins jusqu'à son retour, mais pas le serveur.

## Fichiers et configuration

Un plugin a trois dossiers (voir [Où placer un plugin](#où-placer-un-plugin)) :

| Dossier | Contenu | Le plugin y… |
|---|---|---|
| `plugins/<nom>/src/` | son code | charge ses modules avec `require` |
| `plugins/<nom>/resources/` | ce qu'il livre : réglages par défaut, textes, modèles | lit (`server.getResource`) et copie (`server.saveResource`) |
| `plugin_data/<nom>/` | ce qu'il enregistre : `config.yml`, données, journaux | lit et écrit |

Le dossier des données est créé au chargement. Les noms de fichiers sont relatifs à chaque
dossier ; tout nom qui en sort (`..`, chemin absolu, lecteur `C:`) est refusé.

| Fonction | Rôle |
|---|---|
| `server.getDataFolder()` | chemin du dossier des données, `plugin_data/<nom>/` (comme sur PocketMine) |
| `server.read(nom)` | contenu d'un fichier des données, ou `nil` s'il n'existe pas |
| `server.write(nom, texte)` | remplace ce fichier ; renvoie `true` si c'est fait |
| `server.append(nom, texte)` | ajoute à la fin du fichier |
| `server.getResource(nom)` | contenu de `resources/<nom>`, ou `nil` |
| `server.saveResource(nom, remplacer)` | copie `resources/<nom>` dans les données ; un fichier déjà là est gardé, sauf si `remplacer` vaut `true` |
| `server.saveDefaultConfig()` | copie `resources/config.yml` dans les données s'il n'y est pas encore |
| `server.getConfig(défauts)` | réglages de `plugin_data/<nom>/config.yml` (voir plus bas) |
| `server.time()` | heure en secondes (comme `os.time()`) |
| `server.date(format)` | date en texte, par défaut `2026-11-18 23:30:00` |
| `server.clock()` | temps processeur écoulé, pour mesurer une durée |

Les noms restent dans le dossier des données : pas de `..`, de `:`, de chemin absolu, ni de
nom réservé de Windows (`con`, `nul`, `aux`, `prn`, `com1`…, `lpt1`…, même avec une
extension). Place disque : 64 Mo au plus dans les fichiers qu'un plugin écrit, et 2 000
fichiers différents par lancement ; au-delà, `write` et `append` renvoient `false`.

```lua
local vus = {}
for ligne in (server.read("vus.txt") or ""):gmatch("[^\n]+") do vus[ligne] = true end

server.registerEvent("PlayerJoinEvent", function(event)
  local nom = event:getPlayer():getName()
  if not vus[nom] then
    vus[nom] = true
    server.append("vus.txt", nom .. "\n")   -- plugin_data/<nom>/vus.txt
  end
end)
```

**Données enregistrées.** Plus simple que `read` et `write` : `server.saveData(nom, valeur)`
garde une valeur (nombre, texte, booléen ou table, même imbriquée) dans
`plugin_data/<plugin>/<nom>.data`, et `server.loadData(nom, défaut)` la relit (ou renvoie
`défaut` si rien n'a encore été enregistré). Le nom ne contient que des lettres, des
chiffres, `_` et `-`.

```lua
local scores = server.loadData("scores", {})
scores.Steve = (scores.Steve or 0) + 1
server.saveData("scores", scores)
```

**Base de données SQLite.** Pour des données qu'on interroge (classements, comptes, historiques),
`server.database.sqlite(nom)` ouvre la base `plugin_data/<plugin>/<nom>.db`, créée au besoin :

```lua
local db = server.database.sqlite("economie")
db:execute("CREATE TABLE IF NOT EXISTS argent (pseudo TEXT PRIMARY KEY, solde INTEGER)")
db:execute("INSERT OR REPLACE INTO argent VALUES (?, ?)", "Steve", 120)

for _, ligne in ipairs(db:query("SELECT pseudo, solde FROM argent ORDER BY solde DESC LIMIT ?", 10)) do
  print(ligne.pseudo, ligne.solde)
end
```

| Fonction | Rôle |
|---|---|
| `db:query(sql, ...)` | les lignes trouvées : une liste de tables, une clé par colonne (une valeur `NULL` est absente) |
| `db:queryOne(sql, ...)` | la première ligne, ou `nil` |
| `db:execute(sql, ...)` | pour `INSERT`, `UPDATE`, `DELETE`, `CREATE`… ; rend le nombre de lignes changées et l'identifiant de la dernière ligne insérée |
| `db:transaction(function(db) ... end)` | plusieurs écritures d'un bloc : tout est enregistré, ou rien si la fonction échoue. Bien plus rapide qu'une suite d'écritures séparées |
| `db:close()` | ferme la base (elle l'est de toute façon à l'arrêt du plugin) |

- Les valeurs passent toujours par des `?` (nombre, texte, booléen ou `nil`), jamais collées dans
  le texte de la requête : c'est ce qui protège d'un pseudo ou d'un message piégé.
- Une erreur SQL arrête l'appel ; elle s'attrape avec `pcall`.
- Une instruction par appel, 10 000 lignes au plus par réponse (ajoutez `LIMIT`), 256 Mo par
  base, quatre bases ouvertes à la fois par plugin. Une base ne sort pas de son fichier
  (`ATTACH` et `VACUUM INTO` sont refusés).
- Les bases s'ouvrent en journal WAL avec `synchronous = NORMAL` : une écriture n'attend pas le
  disque (le serveur n'attend un plugin que 150 ms pour un événement qu'il peut annuler). Une
  coupure de courant peut perdre les toutes dernières écritures, jamais abîmer la base ; pour
  tout garder à ce prix, `db:execute("PRAGMA synchronous = FULL")`. À côté du fichier `.db`
  apparaissent `.db-wal` et `.db-shm` : copiez les trois pour une sauvegarde à chaud.
- Basalt charge la bibliothèque SQLite de la machine : elle est déjà là sur macOS, sur
  Windows 10 et 11, et sur la plupart des Linux (sinon `apt install libsqlite3-0`).

**Base MySQL ou MariaDB.** Pour partager des données entre plusieurs serveurs Basalt (un lobby
et des serveurs de jeu) :

```lua
local db = server.database.mysql({
  host = "127.0.0.1", port = 3306,
  user = "basalt", password = "…", database = "jeu",
})
db:execute("CREATE TABLE IF NOT EXISTS argent (pseudo VARCHAR(32) PRIMARY KEY, solde BIGINT)")
db:execute("INSERT INTO argent VALUES (?, ?) ON DUPLICATE KEY UPDATE solde = ?", "Steve", 120, 120)
```

Mêmes fonctions que SQLite : `query`, `queryOne`, `execute`, `transaction`, `close`, avec les
valeurs passées par des `?`. À savoir :

- **Les requêtes ne bloquent rien** (voir « Requêtes sans attente » plus bas).
- Identification `mysql_native_password` (MariaDB, MySQL 5.7) et `caching_sha2_password`
  (MySQL 8). Une connexion coupée est rouverte au prochain appel, sauf au milieu d'une
  transaction.
- **Pas de connexion chiffrée (TLS)** : la base doit être sur la même machine ou sur un réseau
  privé. Une base hébergée ailleurs qui exige TLS n'est pas joignable.
- Un plugin protégé ne joint que la machine elle-même (`127.0.0.1`, `localhost`). Pour un
  autre serveur, l'administrateur le liste dans `basalt.yml` :
  `plugins.database-hosts: [10.0.0.5:3306]`.
- Les dates et les textes reviennent en texte, les entiers et les nombres à virgule en nombres.

**Base MongoDB.** Des documents (tables Lua) rangés par collections :

```lua
local db = server.database.mongodb({
  host = "127.0.0.1", port = 27017, database = "jeu",
  user = "basalt", password = "…",        -- facultatifs ; authSource = "admin" par défaut
})
local joueurs = db:collection("joueurs")
joueurs:insert({ pseudo = "Steve", points = 3 })
joueurs:update({ pseudo = "Steve" }, { ["$inc"] = { points = 1 } }, { upsert = true })
for _, j in ipairs(joueurs:find({ points = { ["$gte"] = 3 } }, { sort = { points = -1 }, limit = 10 })) do
  print(j.pseudo, j.points)
end
```

| Fonction | Rôle |
|---|---|
| `collection:find(filtre, options)` | les documents trouvés ; options `limit` (1 000 par défaut, 10 000 au plus), `skip`, `sort = { champ = 1 ou -1 }`, `fields = { champ = 1 }` |
| `collection:findOne(filtre, options)` | le premier, ou `nil` |
| `collection:insert(document)` | ajoute un document, ou une liste de documents ; rend le nombre ajouté |
| `collection:update(filtre, changement, options)` | modifie le premier trouvé ; `{ multi = true }` pour tous, `{ upsert = true }` pour le créer s'il manque. Rend le nombre trouvé, puis modifié |
| `collection:delete(filtre, options)` | supprime le premier trouvé (`{ multi = true }` : tous) ; rend le nombre supprimé |
| `collection:count(filtre)` | nombre de documents |
| `db:close()` | ferme la connexion |

- Une table dont les clés sont 1, 2, 3… devient une liste, toute autre un document ; une table
  vide est un document. Pour mettre un champ à « null », donnez `server.database.null`.
- Le champ `_id` revient sous la forme d'un identifiant : `tostring(doc._id)` donne ses 24
  chiffres, `server.database.objectId(texte)` le refait pour un filtre.
- Identification SCRAM-SHA-256 (ou SCRAM-SHA-1 sur un vieux serveur), MongoDB 3.6 au moins.
- **Pas de connexion chiffrée (TLS) ni d'adresse `mongodb+srv`** : MongoDB Atlas n'est pas
  joignable. Mêmes règles que MySQL pour les adresses permises et pour l'attente des réponses.

**Requêtes sans attente.** Une requête à MySQL ou à MongoDB ne bloque ni le serveur ni le
plugin, et il n'y a rien à écrire pour ça. Chaque écouteur, commande et tâche tourne dans
sa propre coroutine ; quand il lance une requête, elle part vers le fil de la connexion et la
coroutine se met en pause. Le plugin continue de traiter les autres événements, puis le code
reprend à la ligne suivante quand la réponse est là (au tick suivant au plus tôt) :

```lua
function Ecouteur:onPlayerJoin(event)
  local joueur = event:getPlayer()
  local ligne = db:queryOne("SELECT solde FROM argent WHERE pseudo = ?", joueur:getName())
  -- (le serveur a continué pendant la requête ; on reprend ici avec la réponse)
  joueur:sendMessage("Solde : " .. (ligne and ligne.solde or 0))
end
```

À savoir :

- **Annulez un événement avant la première requête.** Dès que l'écouteur se met en pause, le
  serveur considère l'événement comme traité : un `event:cancel()` écrit après une
  requête n'a plus d'effet. Pour décider d'après la base (un bannissement), gardez la réponse
  en mémoire à la connexion et décidez d'après elle.
- Après une requête, le monde a pu changer : le joueur a pu se déconnecter. Vérifiez-le
  (`joueur:isOnline()`) avant de lui écrire.
- `db:transaction(...)` réserve la base : les requêtes des autres écouteurs attendent sa fin.
- Au chargement du plugin (hors de tout écouteur), une requête attend sa réponse sur place :
  c'est le bon moment pour créer les tables. `server.async(function() ... end)` lance une
  fonction qui n'attend pas.
- SQLite répond tout de suite (un fichier local) : il n'y a pas de pause.

**Réglages (`config.yml`).** Livrez les réglages par défaut, commentés, dans
`resources/config.yml` :

```yaml
# Message envoyé à l'arrivée
message: "Bienvenue !"
# Rayon protégé autour du point d'apparition
rayon: 30
```

`server.getConfig(défauts)` renvoie les réglages de `plugin_data/<nom>/config.yml`. Au
premier lancement, ce fichier est une copie de `resources/config.yml`, commentaires compris ;
c'est cette copie que l'administrateur modifie (puis `reload`). Les valeurs données à
`getConfig` servent de filet : un réglage absent du fichier (ajouté dans une nouvelle
version du plugin, par exemple) y est ajouté avec cette valeur, sans toucher aux autres.
Sans `resources/config.yml`, le fichier est créé à partir de ces seules valeurs. Dans une
section qui existe déjà, une clé manquante prend aussi sa valeur par défaut (sans être écrite
dans le fichier).

Formes reconnues : `clé: valeur` (texte, nombre, `true`/`false`, `null`), textes entre
guillemets `"…"` ou `'…'`, sections en retrait, listes en lignes `- élément` (éléments simples,
sections ou listes), listes `[a, b]` et tables `{clé: valeur}` sur une ligne (imbriquées, et
pouvant continuer sur les lignes suivantes), commentaires après `#`. Une table par défaut est
écrite comme une section ou une liste en lignes, relue à l'identique.

```lua
local config = server.getConfig({
  message = "Bienvenue !",
  rayon = 30,
  coffres = { { nom = "commun", objets = { "pain", "pomme" } } },
})
```

```yaml
message: "Bienvenue !"
rayon: 30
mondes:
  - lobby
  - pvp
prix: {pain: 3, épée: 10}
coffres:
  - nom: commun
    objets: [pain, pomme]
  - nom: rare
    objets:
      - diamant
```

**Plusieurs fichiers de code.** `require` charge un module de `src/` :

```lua
-- plugins/Gardien/src/outils.lua
return { majuscule = function(t) return t:sub(1, 1):upper() .. t:sub(2) end }
```

```lua
-- plugins/Gardien/src/main.lua
local outils = require("outils")
```

Un point dans le nom désigne un sous-dossier : `require("commands.util")` charge
`src/commands/util.lua`. Chaque fichier n'est exécuté qu'une fois ; les suivants reçoivent la
même valeur, ce qui permet de partager un état entre fichiers. Le plugin d'exemple EasyEdit est
rangé ainsi.

## Erreurs et diagnostic

- Une erreur dans un plugin n'arrête pas le serveur. Elle est affichée avec le
  fichier et la ligne : `[ERREUR] [Gardien] plugins/Gardien/src/main.lua:28: boum`
- Une erreur pendant le chargement empêche ce plugin d'être chargé ; les autres
  continuent.
- Un appel mal formé de l'API est signalé sans interrompre le plugin :
  `[ATTENTION] [Gardien] appel invalide : server.command(nom, fonction)`
- La commande `plugins` liste les plugins chargés ; `reload` les recharge après
  une modification.

## Exemple complet

`plugins/Gardien/src/main.lua` : liste noire, journal des nouveaux joueurs et commande
d'expulsion (avec la fiche `plugins/Gardien/plugin.yml` habituelle).

```lua
local config = server.getConfig({ bannis = {} })

local vus = {}
for ligne in (server.read("vus.txt") or ""):gmatch("[^\n]+") do vus[ligne] = true end

local Gardien = {}

function Gardien:onEnable()
  server.log("liste noire : " .. #config.bannis .. " pseudo(s)")
end

-- Annuler PlayerLoginEvent refuse l'entrée, avec le message choisi
function Gardien:onPlayerLogin(event)
  local nom = event:getPlayer():getName():lower()
  for _, banni in ipairs(config.bannis) do
    if nom == banni:lower() then
      event:setKickMessage("Vous êtes banni de ce serveur.")
      event:cancel()
      return
    end
  end
end

function Gardien:onPlayerJoin(event)
  local nom = event:getPlayer():getName()
  if not vus[nom] then
    vus[nom] = true
    server.log("Premier passage de " .. nom)
    server.append("vus.txt", nom .. "\n")
  end
end

server.registerEvents(Gardien)

server.command("expulser", "expulse un joueur : expulser <pseudo> [raison]", function(args)
  if not args[1] then
    server.warn("usage : expulser <pseudo> [raison]")
    return
  end
  local cible = server.getPlayer(args[1])
  if not cible then
    server.warn(args[1] .. " n'est pas en jeu")
    return
  end
  local raison = table.concat(args, " ", 2)
  if raison == "" then raison = "Expulsé par un administrateur." end
  cible:kick(raison)
end)
```

`plugins/Gardien/resources/config.yml`, copié dans `plugin_data/Gardien/config.yml` au
premier lancement :

```yaml
# Pseudos refusés à l'entrée
bannis: ["Griefer123"]
```

## Générateurs de terrain

Un plugin peut fournir ses propres générateurs de monde : relief, biomes, décorations
(arbres, minerais, herbes…) et structures, ou retoucher le terrain du jeu.

### Mettre en place

Un générateur est un fichier `src/generators/<nom>.lua` dans le dossier d'un plugin
complet, c'est-à-dire avec sa fiche `plugin.yml` et son fichier principal, comme tout plugin :

```
plugins/
  MonPlugin/
    plugin.yml          (obligatoire)
    src/
      main.lua          (obligatoire, même presque vide)
      generators/
        iles.lua
```

Un dossier sans `plugin.yml` ni fichier principal n'est pas un plugin : son générateur est
ignoré (le serveur le signale), et les scripts d'installation et de mise à jour ne le
copient pas.

Dans `server.properties`, **pour un nouveau monde** (un autre `level-name`) :

```
level-type=plugin:iles
```

Le type est enregistré avec le monde : il garde ce générateur aux démarrages suivants.
Comme pour le terrain du jeu, seuls les blocs modifiés par les joueurs sont enregistrés ;
le terrain est recalculé à partir de la graine. Corriger le générateur change donc le
terrain des zones que personne n'a touchées. Si le fichier manque ou ne se charge pas, le
serveur le signale et le terrain reste vide en attendant (rien n'est perdu).

Le plugin d'exemple `Archipel` (`examples/plugins/Archipel/src/generators/archipel.lua`) est
un exemple complet et commenté : des îles, des palmiers et des phares. Il n'est pas
installé : copiez son dossier dans `plugins/` pour l'essayer.

### Le fichier

Il renvoie une table de fonctions ; seule `terrain` est obligatoire.

```lua
local STONE, GRASS = block("stone"), block("grass_block")

local gen = {}

-- Hauteur du sol : une fonction pure de (x, z), donc toujours le même monde
local function height(x, z)
  return 64 + math.floor(noise(x / 100, z / 100) * 20)
end
gen.height = height              -- facultatif : sert aux structures (voir plus bas)

function gen.terrain(chunk)      -- obligatoire : remplit le chunk
  for x = 0, 15 do
    for z = 0, 15 do
      local h = height(chunk.x * 16 + x, chunk.z * 16 + z)
      chunk:fill(x, -64, z, x, h - 1, z, STONE)
      chunk:set(x, h, z, GRASS)
    end
  end
  chunk:biome("plains")
end

function gen.decorate(chunk) end -- facultatif : appelée après terrain
gen.structures = { }             -- facultatif : voir plus bas
function gen.spawn() return 0, 80, 0 end -- facultatif : point d'apparition

return gen
```

Ordre pour chaque chunk : `terrain`, puis `decorate`, puis les structures.

### Outils disponibles

| Fonction | Rôle |
|---|---|
| `block(nom)` | identifiant d'un bloc : `block("oak_stairs[weirdo_direction=2]")` accepte les propriétés. À garder dans une variable en haut du fichier (plus rapide). Partout où un bloc est attendu, on peut aussi donner son nom. |
| `noise(x, z)`, `noise(x, y, z)` | bruit de Perlin de -1 à 1, propre à la graine du monde. Divisez les coordonnées pour des formes plus larges. |
| `seed` | la graine du monde (un nombre) |
| `math.random()` | hasard **déterministe** : le même pour un chunk donné (comme `chunk:random()`) |
| `vanillaHeight(x, z)` | hauteur du sol du terrain du jeu à cet endroit |
| `vanillaBiome(x, z)` | biome de surface du terrain du jeu (`"plains"`, `"desert"`…) |

### Le chunk

`chunk.x`, `chunk.z` : coordonnées du chunk (le bloc `x` du monde vaut `chunk.x * 16 + x`).
`chunk.minY` (-64) et `chunk.maxY` (319). Sauf `setAt`, les coordonnées `x` et `z` vont
de 0 à 15.

| Méthode | Rôle |
|---|---|
| `chunk:set(x, y, z, bloc)` | pose un bloc |
| `chunk:get(x, y, z)` | identifiant du bloc (à comparer avec `block(...)`) |
| `chunk:fill(x1, y1, z1, x2, y2, z2, bloc)` | remplit un pavé (bien plus rapide que des `set`) |
| `chunk:height(x, z)` | y du plus haut bloc qui n'est pas de l'air |
| `chunk:biome(nom)`, `chunk:biome(x, z, nom)` | biome du chunk, ou d'une colonne (noms du jeu : `"plains"`, `"cherry_grove"`…) |
| `chunk:random()`, `chunk:random(n)`, `chunk:random(a, b)` | hasard déterministe : de 0 à 1, de 1 à n, de a à b |
| `chunk:setAt(x, y, z, bloc)` | pose un bloc en coordonnées du monde ; ignoré hors du chunk (pour un arbre qui déborde un peu) |
| `chunk:vanilla()` | remplit le chunk avec le terrain du jeu (relief, grottes, arbres, villages…), à retoucher ensuite |

Avec `chunk:vanilla()`, un générateur devient un **décorateur** du terrain du jeu :

```lua
local GOLD = block("gold_ore")
return {
  terrain = function(chunk)
    chunk:vanilla()
    for i = 1, 4 do               -- 4 filons d'or en plus par chunk
      chunk:set(chunk:random(0, 15), chunk:random(-60, 30), chunk:random(0, 15), GOLD)
    end
  end,
}
```

### Structures

Une structure peut s'étendre sur plusieurs chunks. Elles sont placées sur une grille,
comme dans le jeu : une au plus par case de `spacing` chunks de côté, à `separation`
chunks au moins l'une de l'autre.

```lua
gen.structures = {
  {
    spacing = 16, separation = 4, -- une par case de 16 × 16 chunks
    salt = 1,                     -- un nombre propre à cette structure
    reach = 1,                    -- portée en chunks autour de son départ (taille ÷ 16)
    check = function(s)           -- facultatif : faux pour ne pas la construire ici
      return s:height(s.x, s.z) > 63
    end,
    build = function(s)           -- obligatoire
      local y = s:height(s.x, s.z)
      s:fill(s.x - 3, y + 1, s.z - 3, s.x + 3, y + 5, s.z + 3, "stone_bricks")
    end,
  },
}
```

`s.x`, `s.z` : centre du chunk de départ, en coordonnées du monde. Toutes les méthodes de
`s` emploient les coordonnées du monde :

| Méthode | Rôle |
|---|---|
| `s:set(x, y, z, bloc)`, `s:fill(x1, y1, z1, x2, y2, z2, bloc)` | pose des blocs |
| `s:get(x, y, z)` | bloc à cet endroit (seulement dans le chunk en cours, sinon `nil`) |
| `s:height(x, z)` | hauteur du sol n'importe où : appelle `height(x, z)` du générateur, à défaut le relief du jeu |
| `s:random(...)` | hasard propre à la structure : le même à chaque appel |
| `s:loot(x, y, z, butin)` | le coffre posé là se remplit à sa première ouverture, comme un coffre de structure du jeu : `"village"`, `"desert_pyramid"`, `"dungeon"`, `"end_city"`… ou une table du plugin (`"monplugin:tresor"`) (voir [Butin des coffres de structure](#butin-des-coffres-de-structure)) ; aussi `chunk:loot` |

`build` est appelée **pour chaque chunk que la structure touche** ; seuls les blocs du
chunk en cours sont posés. Pour que les morceaux se raccordent, `build` doit faire
exactement la même chose à chaque appel : n'utiliser que `s:random`, `s:height` et le
bruit, jamais `chunk:height` ni `math.random`. Un `reach` trop petit coupe la structure ;
trop grand, il la fait recalculer pour rien.

### Limites

Un générateur tourne sur les fils de génération du terrain, en parallèle : chaque fil a sa
propre copie du fichier. Il n'a donc pas accès à `server`, aux joueurs, aux fichiers ni aux
variables d'un autre plugin ; seulement à son chunk et aux outils ci-dessus (`io`, `os`,
`require` et `load` n'existent pas). Les variables globales du fichier ne sont pas
partagées entre les fils : ne vous en servez pas pour compter ou mémoriser.

Chaque chunk dispose de 2 secondes au plus, et chaque copie de la mémoire réglée par
`memory-mb` (section `plugins` de `basalt.yml`). Une erreur est écrite une fois dans le journal ; le chunk concerné
reste vide. Côté vitesse, l'exemple `Archipel` (terrain, herbes, palmiers et phares)
prend environ 0,6 milliseconde par chunk, contre 3 pour le terrain du jeu : préférez
`fill` à de longues suites de `set`.

## Ce qui n'existe pas encore

L'API suit l'avancement du serveur. Les manques du bilan de décembre sont comblés, tables
de butin et ornements d'armure compris. Ce qui n'a pas encore été essayé dans un vrai jeu :
l'affichage des ornements de plugin (le jeu peut refuser un modèle qui n'est pas du jeu à la
table de forgeron), le livre de recettes, l'affichage des enchantements de plugin.

Les fonctions à venir seront ajoutées à mesure que le serveur les prendra en charge ; ce
document sera mis à jour en même temps.
