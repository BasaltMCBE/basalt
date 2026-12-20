# Le monde

Comment Basalt génère et enregistre le monde : terrain, eau et lave, structures, réglages.

Un nouveau monde est généré comme dans le jeu depuis la 1.18 (`src/world/vanilla.rs`) :

- **climat** : continentalité, érosion, étrangeté (pics et vallées), température et
  humidité, comme les cinq bruits du jeu ; le relief en découle (océans profonds, côtes,
  plaines, plateaux, montagnes jusqu'à 250 blocs, rivières dans les vallées, marais) ;
- **biomes** choisis avec les tableaux du jeu : une cinquantaine, des océans gelés aux
  océans chauds, plaines, forêts (fleuries, de bouleaux, sombres), taïgas (géantes,
  enneigées), jungles, savanes, déserts, badlands (avec leurs bandes de terre cuite),
  marais et mangroves, prairies, cerisaies, bosquets, pentes et pics enneigés, pics
  rocheux, champs de champignons, pics de glace, plus les grottes luxuriantes, grottes de
  stalactites et abîmes en profondeur. Les biomes sont envoyés au jeu en 3D (couleurs de
  l'herbe et de l'eau, ciel) ;
- **grottes** : grandes cavités, galeries, boyaux étroits, entrées depuis la surface, lave
  tout en bas ; ravins ; nappes d'eau à leur propre niveau (aquifères, de lave en
  profondeur) séparées des grottes sèches par des parois ; décor selon le biome souterrain
  (mousse, azalées et lianes à baies lumineuses des grottes luxuriantes, stalactites et
  stalagmites des grottes de concrétions, sculk du deep dark, lichen lumineux ailleurs) ;
  géodes d'améthyste (`src/world/vanilla/underground.rs`) ;
- **surface** de chaque biome (sable, grès, terre cuite, neige, glace compacte, neige
  poudreuse, calcite, podzol, mycélium, boue, gravier, pierre sur les pentes raides) ;
- **arbres** de chaque biome, aux formes du jeu (chêne, grand chêne, bouleau, sapin, sapin
  géant, chêne noir, chêne pâle, acacia, jungle et jungle géante, cerisier, palétuvier),
  avec lianes et nids d'abeilles ;
- **sol** : fleurs, herbes, fougères, buissons et buissons à lucioles, baies, cactus et
  leurs fleurs, herbes sèches, cannes à sucre, nénuphars, pics de glace, feuilles mortes
  en forêt, pétales roses sous les cerisiers, fleurs sauvages dans les prairies ;
- **fonds marins** : herbes marines (hautes ou basses), laminaires, récifs de corail et
  cornichons de mer des océans chauds, icebergs des océans gelés, magma au fond des
  océans profonds. Les plantes sous l'eau contiennent bien de l'eau ;
- **minerais** répartis comme dans le jeu depuis la 1.18 (charbon jusqu'en haut des
  montagnes, fer en deux pics, diamants surtout tout en bas, or en plus dans les badlands,
  émeraude dans les montagnes), filons de cuivre dans le granite et de fer dans le tuf,
  poches de granite, diorite, andésite, tuf, gravier.

Comme le terrain se régénère de la graine, un changement du générateur (nouvelle version de
Basalt) touche aussi les mondes déjà commencés, là où les joueurs n'ont rien changé.

**Eau et lave** coulent comme dans le jeu (`src/world/liquid.rs`) : un liquide n'est
recalculé que lorsqu'un bloc change à côté de lui (bloc cassé, posé, seau vidé). L'eau
s'étale sur 7 blocs, la lave sur 3 ; le liquide se dirige vers le trou le plus proche,
tombe, et disparaît quand plus rien ne l'alimente. Deux sources d'eau en créent une
troisième entre elles ; l'eau qui touche la lave donne obsidienne, pierre ou pierre
taillée. Les seaux remplissent et vident ; un bloc posé dans l'eau (dalle, escalier,
clôture…) la garde, et la laisse en place quand on le casse. Les modifications faites par
les plugins (EasyEdit…) ne déclenchent pas l'écoulement, comme WorldEdit dans le jeu.

Au-dessus du sable des âmes ou d'un bloc de magma, l'eau devient une **colonne de bulles**
(`src/server/dripstone.rs`), qui pousse vers la surface ou tire vers le fond les objets
et les créatures ; pour l'écoulement, c'est de l'eau immobile.

**Structures** (`src/world/structures.rs` et `src/world/structures/`), placées comme dans le jeu (une par case d'une
grille).

**Plans officiels.** Les **villages**, **avant-postes de pillards**, **cités antiques** et
**ruines de piste** sont assemblés avec les vrais plans du jeu, pièce par pièce, comme dans
le jeu (`src/world/templates.rs`) : mêmes maisons, mêmes rues, même centre de cité. La
cité antique est creusée dans une caverne aux parois irrégulières, couverte de plaques de
sculk avec capteurs, catalyseurs et hurleurs ; autour des maisons de village, le terrain
est raccordé en talus plutôt que coupé net.

Les mêmes plans donnent aussi :

- des **épaves** au fond des océans ou échouées sur les plages, avec leurs trois coffres
  (provisions, trésor, carte) ;
- des **ruines océaniques** de pierre (mers froides) ou de grès (mers chaudes), usées,
  souvent une grande entourée de petites, avec coffre et sable ou gravier suspect ;
- des **igloos** dans les plaines et taïgas enneigées, une fois sur deux avec la trappe,
  la longue échelle et le laboratoire caché avec son coffre ;
- des **portails en ruine** partout sur la terre ferme, sur une plaque de netherrack et de
  magma, avec obsidienne pleureuse et coffre ;
- des **fossiles** enfouis sous les déserts et les marais ;
- des **manoirs des bois** dans les forêts sombres : plan d'étages tiré au hasard comme
  dans le jeu (couloirs à tapis rouge, pièces de 1 × 1, 1 × 2 et 2 × 2, pièces secrètes,
  escalier vers le troisième étage), murs, fenêtres, toits, coffres et socle de pierre.

Sans les plans officiels, ces six-là sont quand même générés, dans une version faite à
la main plus simple (`src/world/structures/handmade.rs`).

Ces plans appartiennent à Mojang : ils ne sont pas publiés avec Basalt. L'installation
(`get.sh`, `./update.sh`, ou `Installer.cmd` / `Mettre-a-jour.cmd` sous Windows) les
récupère toute seule, une fois : elle télécharge le serveur officiel depuis minecraft.net
(ce qui revient à accepter le [CLUF de Minecraft](https://www.minecraft.net/eula)), en
garde le dossier `behavior_packs/vanilla/structures` (rangé dans `structures` à côté de
Basalt) et ses règles d'apparition (rangées dans `spawn_rules`, voir plus bas), et jette le
reste. `BASALT_NO_STRUCTURES=1` pour se passer des plans. On peut aussi les
copier soi-même : dossier `structures`, ou archive `structures.zip`, à côté de
`server.properties`. Le journal du démarrage indique combien de plans ont été chargés.
Les lits gardent leur couleur ; les bannières des plans ne sont pas posées, et les
villageois, chats et golems sont installés par le serveur lui-même.

Sans ces fichiers, chaque structure est reconstruite à la main, au plus près du jeu :

- **villages** au style du jeu actuel (depuis la 1.14), dans les plaines, le désert, la
  savane, la taïga et les plaines enneigées, aux matériaux du biome : place centrale avec
  sa cloche (massifs de fleurs, puits de grès, estrade de terre cuite, feu de camp ou dalle
  de glace selon le biome), rues qui suivent le relief, maisons avec lits, maisons de
  métier avec leur bloc (haut fourneau, fumoir, table de cartographie, alambic, tonneau,
  table d'archerie, chaudron, pupitre, tailleur de pierre, métier à tisser, table de
  forgeron, meule), bibliothèques, champs avec composteur, enclos, lampadaires, décor de
  rue ;
- **pyramides du désert**, avec leur chambre secrète à quatre coffres piégée de TNT, et la
  pièce enfouie de sable suspect ajoutée en 1.20 ;
- **temples de la jungle**, sur deux étages, avec coffres, leviers et lianes ;
- **mines abandonnées** sous terre : galeries étayées, rails, toiles d'araignée, coffres ;
- **avant-postes de pillards** (plaines, désert, savane, taïga, neige, prairies) : tour de
  bouleau et de chêne noir, terrasse et coffre au sommet ; autour, cage, mannequins, tente
  ou bois empilé. Un emplacement sur cinq, jamais près d'un village, comme le jeu ;
- **cités antiques** au fond du deep dark (y = -51) : grande caverne, cadre de deepslate
  renforcé, allée à colonnes et lanternes d'âmes, maisons avec bougies et coffres, sculk
  avec capteurs et hurleurs ;
- **ruines de piste** (taïgas, forêt de bouleaux ancienne, jungle) : salles enfouies de
  briques de boue et de terre cuite, routes colorées, gravier suspect ; seul le haut d'une
  tour dépasse du sol ;
- **chambres des épreuves** entre y = -40 et -20 : hall de tuf et de cuivre, couloirs
  éclairés d'ampoules, salles de générateurs d'épreuves, de coffres-forts (vaults), réserve
  à tonneaux et salle à balcon.

Le monde a aussi ses autres structures : **monuments océaniques** (avec leurs gardiens),
**cabanes de sorcière**, **trésors enfouis**, **puits du désert** et **donjons**. Les
générateurs d'épreuves lancent leurs vagues de créatures et donnent leur récompense. Les
coffres-forts (vaults) et le gravier et le sable suspects sont posés tels quels : ils ne
donnent pas encore d'objet ; les hurleurs n'appellent pas de Warden.

Les coffres se remplissent au premier clic (ou lâchent leur butin si on les casse sans les
ouvrir), toujours avec le même contenu pour une graine donnée.

`/locate structure <village|temple|desert_pyramid|jungle_temple|mineshaft|pillager_outpost|
ancient_city|trail_ruins|trial_chambers|shipwreck|ocean_ruin|igloo|ruined_portal|mansion|
monument|swamp_hut|buried_treasure|stronghold>` et `/locate biome <nom>` donnent les
coordonnées de la plus proche (réservées aux opérateurs). Au Nether : `fortress`,
`bastion_remnant`, `ruined_portal` ; dans l'End : `end_city`. La recherche suit les mêmes
règles que la génération, sur un fil à part.

**Nether et End** sont jouables sans plugin. Le portail du Nether mène au Nether du monde
(`<monde>_nether`, même graine), à un huitième de la distance, avec forteresses, vestiges
de bastion, portails en ruine et fossiles (`src/world/nether.rs`). L'œil de l'Ender mène
aux forts ; leur portail ouvre l'End du monde (`<monde>_the_end`) : île centrale, dragon,
passerelles vers les îles lointaines, cités et navires de l'End (`src/world/end.rs`).

Les valeurs ne sont pas celles du jeu : le monde a la même allure, mais une graine ne
redonne pas le même monde que dans Minecraft. Ce qui n'est pas encore généré est listé dans
la [feuille de route](ROADMAP.md).

Dans `server.properties` :

- `level-type=vanilla` (comme le jeu ; `normal` est accepté et veut dire la même chose),
  `level-type=flat` (plat), `level-type=void` (vide, avec une plateforme), ou `level-type=plugin:<nom>`
  pour un générateur écrit en Lua par un plugin (relief, décorations, structures : voir
  [docs/PLUGINS.md](PLUGINS.md#générateurs-de-terrain) et l'exemple `examples/plugins/Archipel`) ;
- `level-seed=` : un nombre ou un texte ; vide, la graine est tirée au hasard.

Ces deux réglages ne servent qu'à la création d'un monde : le type de terrain et la graine
sont ensuite enregistrés dans `level.dat`, et un monde existant garde les siens. Pour un
nouveau monde, changez `level-name` (ou supprimez le dossier du monde).

## Où et comment le monde est enregistré

Tous les mondes sont rangés au même endroit, comme sur le serveur du jeu : `worlds/<nom>/`,
à côté de `server.properties`. Le monde principal est `worlds/<level-name>` (`world` par
défaut) ; les autres s'ouvrent avec `/world load <nom>` et sont rouverts à chaque démarrage.
Le dossier `world/` des versions précédentes est déplacé dans `worlds/` au premier démarrage.

Un monde est enregistré **au format du jeu** :

| Fichier | Contenu |
|---|---|
| `level.dat`, `levelname.txt` | nom, graine, type de terrain, point d'apparition, heure, météo et sa durée restante, règles du monde (`dodaylightcycle`, `doweathercycle`) |
| `db/` | base LevelDB : les chunks, sous-chunk par sous-chunk, avec leur palette de blocs, leurs hauteurs et leurs biomes ; les coffres, fours, panneaux et lits (contenu, usure et enchantements des objets, texte, couleur) |

Basalt n'écrit dans `db/` que les chunks où quelqu'un a construit ou cassé quelque chose ;
le reste du terrain se régénère à partir de la graine, comme le jeu régénère les chunks
qu'il n'a jamais vus. Les fichiers des versions précédentes sont convertis au premier
enregistrement : `level.nbt` et `tiles.nbt` sont gardés de côté (`.ancien`), `time.txt` et
`weather.txt` disparaissent.

L'heure et la météo sont propres à chaque monde. `/gamerule dodaylightcycle false` arrête
l'heure du monde où l'on se trouve, `/gamerule doweathercycle false` y fige la météo ; les
deux règles sont enregistrées avec le monde, et celles d'un monde venu du jeu sont respectées.

Les créatures, les objets au sol et les bateaux sont aussi écrits dans `db/` au format du jeu
(clés `actorprefix` et `digp`), en copie de ce que Basalt garde dans `entities/`. Les joueurs, eux, appartiennent au
serveur et non à un monde (`players/`), pour pouvoir passer d'un monde à l'autre.

### Ouvrir un monde du jeu

Déposez le dossier du monde (celui qui contient `level.dat` et `db/`) dans `worlds/`, ou
simplement son fichier `.mcworld` : il est déballé au démarrage (ou à `/world load`). Le nom
du dossier ne doit contenir que des lettres, des chiffres, `-` et `_`. Puis `/world load
<nom>`, ou `level-name=<nom>` (dans `server.properties`) pour en faire le monde principal.

Ses chunks enregistrés sont servis tels quels ; au-delà, le terrain est généré par Basalt
(avec la graine du monde, mais ce n'est pas le terrain exact du jeu : la jonction se voit).
À savoir pour l'instant :

- sont repris : les **blocs**, le contenu des
  coffres, tonneaux, fours et autres conteneurs, le texte des panneaux, la couleur des lits,
  l'heure, la météo et les règles du monde, ainsi que les **créatures** (celles que Basalt
  connaît), à la première ouverture ; les autres blocs à données (bannières, têtes,
  générateurs…) et les autres entités (cadres, supports d'armure…) sont gardés tels quels
  dans la base, sans que Basalt s'en serve ;
- ce qui change est **enregistré dans la base du monde**, au format du jeu : les chunks
  modifiés, les blocs à données, et les créatures reprises (remplacées par ce qu'elles sont
  devenues : déplacées, tuées, nées depuis). Le monde rendu au jeu garde donc ce qui s'est
  passé sur le serveur ;
- le **Nether** et l'**End** du monde d'origine deviennent deux mondes de Basalt,
  `<nom>_nether` et `<nom>_the_end`, créés à la première ouverture (ouverts au démarrage
  suivant, ou par `/world load`). Ils n'ont pas de base à eux : leur `level.dat` renvoie au
  monde d'origine (`BasaltLinkedWorld`, `BasaltDimension`), et leurs chunks et créatures
  sont lus et écrits dans sa base, sous les clés de leur dimension. Les deux dossiers
  doivent rester côte à côte dans `worlds/` ;
- les mondes d'avant la 1.18 (de 0 à 255 en hauteur) gardent leurs biomes, et sous y = 0,
  comme dans le jeu, le sous-sol d'aujourd'hui (grottes, ardoise des profondeurs) remplace
  le vide ; l'ancien fond de bedrock laisse place au terrain généré. Un chunk réécrit par
  Basalt passe au format d'aujourd'hui ;
- les sous-chunks de plus de 256 blocs différents sont lus sans perte ;
- les mondes enregistrés avant la 1.2.13 du jeu (2018, blocs par numéros), et même ceux
  d'avant la 1.0 (chunks « LegacyTerrain » de 128 de haut), sont lus : chaque numéro et sa
  variante deviennent le bloc d'aujourd'hui (table de PocketMine-MP/BedrockData). Leurs
  biomes ne sont pas repris (ceux du terrain généré les remplacent) ;
- les blocs renommés depuis (laine, béton, planches par couleur ou par bois…) sont
  reconnus ; ceux que cette version ne connaît pas deviennent de l'air, et la console les
  nomme ;
- les joueurs du monde d'origine (inventaire, position) ne sont pas repris : sur Basalt, les
  joueurs appartiennent au serveur.

Un monde du jeu ouvert par une version précédente de Basalt garde l'ancien comportement :
ses créatures ne sont pas réécrites dans la base (elles y seraient en double), et son Nether
et son End restent les copies faites alors.

Dans l'autre sens, un monde de Basalt se copie dans le dossier des mondes du jeu : on y
retrouve les chunks construits, et le jeu génère le reste à sa façon. **Ce sens-là n'a pas
encore été essayé dans le jeu.**

Le premier terrain propre à Basalt a été retiré : un monde créé avec lui est repris avec le
terrain du jeu. Ses constructions sont gardées, mais le relief autour d'elles n'est plus le
même ; la console le signale au démarrage.

Le terrain lui-même n'est jamais enregistré : il se régénère à l'identique à partir de la
graine. Seuls les blocs modifiés par les joueurs le sont (avec l'eau gardée dans les blocs
posés dans l'eau). Conséquence : une nouvelle version de Basalt qui améliore le terrain
l'applique aussi aux zones déjà explorées, sans toucher aux constructions. Les chunks sont
générés à l'avance, sur plusieurs cœurs, autour des joueurs (environ 1,2 ms par chunk,
1,6 ms près d'un village).

## Monstres dans le noir

Des zombies, des squelettes, des creepers et des araignées apparaissent **là où il fait noir**, autour des joueurs en
survie ou en aventure, à bonne distance (de 24 à 48 blocs), jusqu'à huit par joueur. Ils
poursuivent et frappent les joueurs qu'ils voient.

- **La nuit**, toute la surface est assez sombre.
- **Le jour**, seuls les endroits à l'abri du ciel le sont : grottes, mines, grands
  bâtiments sans fenêtre. Depuis la surface, les grottes du dessous se peuplent en une
  minute ou deux ; plus vite quand on est soi-même sous terre.
- **Une torche les empêche d'apparaître** partout où sa lumière arrive, soit à moins de
  14 blocs de chemin (la lumière contourne les murs, elle ne les traverse pas). Tout bloc
  lumineux compte : lanterne, pierre lumineuse, lave, bloc lumineux d'un plugin.
- Ils disparaissent d'eux-mêmes quand plus aucun joueur n'est près (toujours au-delà de
  128 blocs, peu à peu au-delà de 48).
- Au lever du jour, les zombies et les squelettes à ciel ouvert prennent feu ; les creepers
  et les araignées restent.
- Les squelettes tirent des flèches ; le creeper explose au contact et creuse le sol
  (`mob-griefing=false` : il blesse sans rien casser).
- Les araignées escaladent les murs pour atteindre le joueur qu'elles poursuivent.
- Les **phantoms** viennent la nuit chercher les joueurs en survie restés trois jours du
  jeu sans dormir ni mourir, quand ils sont à ciel ouvert. Une nuit dormie les écarte.
- Les créatures ne se traversent plus : elles se poussent, et un joueur les pousse aussi.
- Aucun n'apparaît autour d'un joueur en créatif ou en spectateur.
- `spawn-monsters: false` (section `gameplay` de `basalt.yml`) retire les monstres sans changer
  la difficulté : ceux qu'on fait apparaître soi-même (`summon zombie`) restent possibles. La
  difficulté paisible, elle, les fait aussi disparaître (voir plus bas).

### Difficulté

`difficulty` dans `server.properties` (`normal` par défaut), ou `/difficulty <peaceful|easy|normal|hard>`
en jeu ou à la console (opérateurs), pour tout le serveur, tous les mondes compris. Le jeu des
joueurs l'affiche dans ses réglages, et la commande l'enregistre dans `server.properties`.

| | Paisible | Facile | Normale | Difficile |
|---|---|---|---|---|
| Monstres | aucun : ceux qui sont là disparaissent (sauf le Wither et l'Ender Dragon), ni patrouilles ni raids | oui | oui | oui |
| Coups des créatures (d : dégâts normaux) | aucun | min(d / 2 + 1, d) | d | d × 1,5 |
| Faim | ne baisse pas ; la vie et la faim remontent seules | le ventre vide laisse 5 cœurs | laisse un demi-cœur | tue |
| Vagues d'un raid (sans la vague bonus) | — | 3 | 5 | 7 |
| Villageois tué par un zombie, relevé en zombie-villageois | — | jamais | une fois sur deux | toujours |
| Poison de l'araignée venimeuse, de l'abeille | — | aucun | 7 s, 10 s | 15 s, 18 s |

La foudre et les dégâts qui ne viennent pas d'une créature (chute, feu, noyade…) ne dépendent
pas de la difficulté.

**D'où viennent les taux d'apparition.** Les poids (quelle espèce, à quelle fréquence), les
tailles de groupe, les densités et les distances des animaux, des monstres de la surface et de
la vie aquatique suivent les règles d'apparition du jeu (les fichiers `spawn_rules` de son
pack de comportement, version 1.26.6x). Par exemple, la nuit : zombie 100 (dont 5 % de zombies
villageois), squelette 80, creeper 100, araignée 100, enderman 10, sorcière 5 ; zombies en
groupes de 2 à 4. Les espèces que ces fichiers ne décrivent pas (chèvre, grenouille, tatou,
abeille, squelette des marais, créatures du Nether) gardent des valeurs choisies d'après le
jeu. Le moteur du jeu ajoute ses propres limites de population, que Basalt approche par sa
limite de créatures par joueur.

**Lire les règles du jeu elles-mêmes.** Ces valeurs sont écrites dans le code de Basalt, mais
Basalt lit les fichiers du jeu s'ils sont dans un dossier `spawn_rules` à côté du serveur.
Ils appartiennent à Mojang et ne sont pas publiés avec Basalt : l'installation et la mise à
jour les récupèrent toutes seules, une fois, dans le même téléchargement du serveur
officiel que les plans des structures (l'archive
`behavior_packs/vanilla/__brarchive/spawn_rules.brarchive`). `BASALT_NO_SPAWN_RULES=1`
pour s'en passer. On peut aussi y poser soi-même des fichiers `.json`, ceux d'un pack de
comportement par exemple. Au démarrage, le
journal l'annonce (`Règles d'apparition : 43 créatures lues depuis spawn_rules`). Les fichiers
sont lus par ordre alphabétique : un fichier qui décrit une créature déjà lue la remplace.

Ce qui est lu, pour les animaux, les monstres de la surface et des grottes, et la vie de
l'eau : le poids (`weight`), la taille des groupes (`herd`), le filtre de biome
(`biome_filter` : `has_biome_tag`, `is_snow_covered`, `all_of`, `any_of`, `none_of`), le
lieu (`spawns_on_surface`, `spawns_underground`, `spawns_underwater`), la hauteur
(`height_filter`), la densité de la vie de l'eau (`density_limit`) et les remplacements
(`permute_type`, le zombie villageois). Les étiquettes des biomes viennent de
`data/biome_definitions.nbt`, fourni avec Basalt ; sous terre, c'est le biome de la surface
qui compte. La lumière, le bloc du sol, la difficulté, les patrouilles et le Nether suivent
toujours les règles de Basalt, comme les créatures que ces fichiers ne décrivent pas.

### Comment la lumière est calculée

Le jeu calcule lui-même la lumière qu'il affiche ; Basalt ne la calcule que pour ses
règles, à l'endroit et au moment où il en a besoin (rien n'est enregistré dans le monde).
Les règles sont celles du jeu : une source éclaire à son niveau (14 pour une torche, 15
pour une lanterne) et perd 1 par bloc, 2 dans l'eau ; le ciel éclaire à 15 ce qui n'a rien
au-dessus de soi, puis sa lumière se répand de la même façon ; la nuit lui retire 11
niveaux. Un monstre demande aucune lumière de bloc et 7 au plus venant du ciel.

Limites actuelles : les dalles et les escaliers arrêtent la lumière comme des blocs
pleins, l'orage n'assombrit pas le ciel, et les monstres ne s'en prennent pas aux
villageois.
