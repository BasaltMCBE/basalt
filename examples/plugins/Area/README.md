# Area

Zones protégées pour [Basalt](https://github.com/BasaltMCBE/basalt) : une **sphère** (un centre et un rayon), un **cuboïde** (deux coins) ou un **monde entier**, avec des **flags** à permettre ou refuser zone par zone : cassage, pose, explosions, dégâts, PvP, feu, liquides, entrée…

## Installer

1. Téléchargez la dernière version sur [le catalogue de plugins de Basalt](https://basalt-mcbe.net/plugins.html?nom=Area).
2. Décompressez-la dans le dossier `plugins/` de votre serveur (vous obtenez `plugins/Area/`).
3. Tapez `reload` dans la console.

Area demande une version de Basalt dont les blocs connaissent leur monde (`bloc:getWorldName()`) et où `PlayerMoveEvent` et les pistons s'annulent (branche `dev` à partir du 06/12/2026). Sur une version plus ancienne il marche aussi, sans le flag `pistons`, et tout se passe dans le monde principal pour les événements sans joueur (feu, eau, feuilles).

## Choisir une zone

- **Baguette** : `/area baguette` donne une hache en or (réglable : `baguette` dans `config.yml`). Clic gauche sur un bloc = coin 1, clic droit = coin 2 (en survie, le clic gauche ne compte qu'une fois le bloc cassé : prenez `/area pos1`).
- **Commandes** : `/area pos1` et `/area pos2` prennent le bloc où vous êtes, ou `x y z`.
- **Voir** : à chaque coin choisi, des particules vertes dessinent la sélection pendant 10 secondes (le cuboïde entier dès qu'il y a deux coins). `/area selection` la remontre. Une zone créée est montrée de la même façon, et `/area voir <nom>` remontre une zone existante (sphères comprises).
- Dans le jeu, `/area` propose ses actions et leurs arguments pendant la frappe (actions, flags, on/off/defaut, ajouter/retirer…), et `/area aide` les liste avec une phrase chacune.

## Créer une zone

```
/area sphere spawn 30                 sphère de rayon 30 autour de vous
/area sphere arene 20 100 64 -40      ... ou autour d'un point
/area pos1  puis  /area pos2          deux coins (ou clic gauche / droit avec la hache en or)
/area creer maison                    cuboïde entre ces deux coins
/area cuboide village 0 -64 0 200 320 200 [monde]
/area monde lobby lobby               tout le monde « lobby »
```

Une nouvelle zone refuse d'office ce que liste `refuses` dans `plugin_data/Area/config.yml` : cassage, pose, interaction, conteneurs, explosion, pistons, feu et liquides. Une zone « monde » ne refuse rien d'office.

## Les flags

```
/area flag spawn pvp off              refuse le PvP
/area flag spawn degats off           plus aucun dégât dans la zone
/area flag spawn cassage on           permet de casser
/area flag spawn feu defaut           le flag n'est plus réglé ici (voir « Chevauchements »)
/area flag spawn tout off             tous les flags d'un coup
/area flags                           la liste avec ce que fait chacun
```

| Flag | Ce qu'il règle |
|---|---|
| `cassage` | casser des blocs (vider un seau compris) |
| `pose` | poser des blocs, allumer un feu, poser porte-armure, tableau, bateau, œuf d'apparition |
| `interaction` | portes, trappes, portillons, boutons, leviers, lits, enclumes, panneaux… |
| `conteneurs` | ouvrir coffres, fours, tonneaux, entonnoirs, boîtes de shulker (le coffre de l'Ender reste à chacun) |
| `explosion` | TNT, creepers, boules de feu, lits et ancres. Une explosion qui part de la zone n'a pas lieu ; une explosion du dehors épargne les blocs de la zone |
| `pistons` | un piston posé hors de la zone pousse ou tire des blocs de la zone (les pistons de la zone marchent entre eux) |
| `feu` | le feu se propage et brûle les blocs |
| `liquides` | l'eau et la lave s'écoulent |
| `degats` | les joueurs subissent des dégâts, toutes causes |
| `pvp` | les joueurs se frappent (refusé si l'un des deux est dans une zone sans PvP) |
| `chute` | dégâts de chute |
| `faim` | la faim baisse |
| `animaux` | les joueurs frappent les créatures |
| `creatures` | des créatures apparaissent |
| `lacher`, `ramasser` | lâcher, ramasser des objets |
| `feuilles` | les feuilles se décomposent |
| `pousse` | les cultures et l'herbe poussent |
| `entree`, `sortie` | entrer dans la zone, en sortir (le joueur est renvoyé d'où il venait) |

Les noms anglais courants marchent aussi (`break`, `build`, `use`, `chest`, `tnt`, `fire`, `damage`, `fall`, `hunger`, `entry`, `exit`…).

## Membres et passe-droit

- `/area membre maison ajouter Steve` : les membres d'une zone y cassent, posent, ouvrent et entrent comme ils veulent. Les règles de la zone (dégâts, PvP, feu, explosions…) valent quand même pour eux.
- Les joueurs qui ont la permission `area.contourner` (les opérateurs, par défaut) passent partout. `/area contourner` coupe ce passe-droit pour vous, le temps d'essayer vos zones ; la même commande le rend.

## Chevauchements

Là où plusieurs zones se recouvrent, pour chaque flag, c'est la zone de **priorité** la plus haute qui décide (`/area priorite maison 10`), puis la plus petite à priorité égale. Une zone qui ne règle pas un flag (`defaut`) laisse décider la suivante ; hors de toute zone, tout est permis. Une zone « monde » a la priorité -1 : elle donne la règle générale d'un monde, et les zones plus petites y font des exceptions.

## Autres commandes

| Commande | Ce qu'elle fait |
|---|---|
| `/area liste [monde]` | les zones |
| `/area info [nom]` | les réglages d'une zone, ou de celles où vous êtes |
| `/area voir [nom]` | montre le contour de la zone pendant 10 secondes |
| `/area selection` | remontre les coins choisis |
| `/area baguette` | donne la baguette de sélection |
| `/area tp <nom>` | va au centre de la zone |
| `/area message <nom> <accueil\|adieu> [texte]` | texte affiché en entrant ou en sortant |
| `/area renommer <nom> <nouveau>` | |
| `/area supprimer <nom>` | |

`/area` est réservé à la permission `area.gerer` (les opérateurs, par défaut). Les zones sont enregistrées dans `plugin_data/Area/zones.data`.

## Pour les autres plugins

Un plugin peut demander si un flag est permis en un point :

```lua
server.sendPluginMessage("area:flag", "pvp;world;10;64;-3")
-- réponse sur le canal « area:reponse » : "pvp;world;10;64;-3;non;spawn"
```

## Limites

- Un joueur téléporté dans une zone interdite (commande, portail) n'est pas renvoyé : `entree` ne vaut que pour la marche, le vol et la nage.

## Publier une nouvelle version

Changez `version` dans `plugin.yml`, publiez une release GitHub (par exemple `v1.0.1`), puis soumettez-la sur la page « Publier un plugin » du site.

## Licence

MIT, comme Basalt.
