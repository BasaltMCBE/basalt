# Feuille de route

Ce que Basalt fait déjà et ce qu'il reste à faire, de la connexion jusqu'à une survie
complète. Une case cochée est écrite et testée ; le détail de chaque version est dans le
[journal des changements](../CHANGELOG.md).

## 1. Réseau et connexion

- [x] NetherNet (jeux 1.26.60 et plus)
- [x] Connexion Xbox vérifiée
- [x] Compression des paquets
- [x] Refus propre des clients trop anciens
- [x] Nom du serveur dans la liste des serveurs
- [x] Plusieurs versions du jeu en même temps (1.26.60 à la préversion 1.26.70), et les versions publiées par bedrock-data sans nouvelle version de Basalt (`versions.max-protocol: auto`)
- [x] Packs de ressources envoyés aux joueurs, chiffrés ou non (`resource_packs.yml`)
- [ ] Packs de comportement (addons) : non prévus, la logique se fait dans les plugins
- [x] Transfert vers un autre serveur (`/transfer`, `joueur:transfer`)
- [x] Query et RCON

## 2. Administration

- [x] Console, journaux, `status`, `timings`
- [x] Fuseau horaire du journal (`timezone` : celui du système par défaut)
- [x] Langues (`lang/`, anglais par défaut, chaque joueur dans la langue de son jeu) : arrivées, départs, morts, refus de connexion, erreurs de commande
- [x] Langues : réponses des commandes, refus, messages d'expulsion ; scripts d'installation (Linux, macOS)
- [x] Langues : journal de la console (lignes courantes), installation Windows
- [x] Langues : tableau de bord (anglais selon le navigateur, bouton FR / EN)
- [x] Limite de mémoire (`max-memory`)
- [x] Opérateurs, liste blanche, `kick`
- [x] Permissions
- [x] Installation et mise à jour par script (Linux, Windows, macOS)
- [x] API de gestion à distance : lecture (état, joueurs, objets, blocs) et actions (désactiver un objet ou un bloc, recharger les plugins, commande de console), deux jetons
- [x] Chiffrement des packs de ressources (commande, console, API)
- [x] Tableau de bord web : navigation, thèmes sombre et clair, gestion des joueurs, images des objets et blocs
- [x] Analyse de la carte : compte des objets, piles impossibles, conteneurs jumeaux
- [x] API de gestion : accès de l'extérieur par un tunnel chiffré (Tailscale, Cloudflare, SSH), adresses écartées après des mauvais jetons en série, renouvellement des jetons
- [x] Carte en direct dans le tableau de bord, avec changement d'un bloc et téléportation d'un clic
- [x] Carte en relief : terrain en cubes, boîtes et noms des joueurs et des créatures
- [ ] Carte : outils d'édition (sélection, remplir, sphère, copier-coller, structures enregistrées)
- [x] Site de Basalt (présentation, téléchargements, documentation, catalogue de plugins) : basalt-mcbe.net
- [ ] Gardien : gérer le serveur quand le jeu est arrêté
- [ ] API de gestion : droits plus fins, plusieurs serveurs
- [x] Bannissements (joueur, adresse, temporaires ; commandes et plugins)
- [x] Sauvegardes planifiées (`backups.interval`, `backup`)
- [x] Difficulté (`difficulty` dans server.properties, `/difficulty`, plugins)
- [x] Règles du jeu au complet (`/gamerule` : toutes les règles connues, enregistrées)

## 3. Monde

- [x] Terrain à la manière du jeu : biomes, relief, grottes, minerais
- [x] Structures : villages, temples, mines, épaves, manoirs, cités antiques…
- [x] Enregistrement des blocs modifiés et des créatures
- [x] Cycle jour et nuit
- [x] Générateurs de terrain écrits en Lua
- [x] Météo : pluie, orage et foudre, cycle naturel, `/weather`
- [x] Terrain du Nether et de l'End (générateurs `nether` et `end`)
- [x] Portails du Nether et de l'End qui s'allument et s'éteignent ; le plugin décide où ils mènent (`PlayerPortalEvent`)
- [x] End jouable de lui-même : forts et œil de l'Ender, portail aller-retour, plateforme d'obsidienne, passerelles vers les îles lointaines, cités et navires de l'End
- [x] Nether jouable de lui-même : passage par le portail sans plugin, retour, position correspondante, portail ouvert à l'arrivée
- [x] Mondes multiples (ouverts à la fois, `/world`, API des plugins)
- [x] Mondes au format du jeu (LevelDB) : enregistrement, ouverture d'un monde du jeu ou d'un `.mcworld` (blocs, coffres, fours, panneaux et créatures ; bannières, têtes et autres blocs à données gardés tels quels sans être gérés), Nether et End lus et écrits dans la même base, créatures réécrites dans la base, mondes d'avant la 1.18
- [x] Mondes du jeu d'avant 2018 (blocs par numéros), jusqu'à ceux d'avant la 1.0
- Joueurs du monde d'origine (inventaire, position) : non repris, les joueurs repartent de zéro sur le serveur
- [x] Structures générées : villages, pyramides du désert, temples de la jungle, mines, avant-postes de pillards, ruines de piste, chambres des épreuves, cités antiques, épaves, ruines sous-marines, igloos, portails en ruine, manoirs
- [x] Forts (stronghold), cités et navires de l'End
- [x] Forteresses du Nether, vestiges de bastion et portails en ruine du Nether (/locate), fossiles du Nether
- [x] Monuments océaniques, cabanes de sorcière, trésors enfouis, puits du désert, donjons
- [x] Épaves, ruines océaniques, igloos, portails en ruine, fossiles et manoirs même sans les plans officiels
- [x] Sous-sol des versions récentes : aquifères, filons de fer et de cuivre, minerais 1.18+, géodes, ravins, décor des grottes luxuriantes, de concrétions et du deep dark
- [x] Lacs de surface (eau, gelée dans le froid ; lave bordée de pierre, plus rare)
- [ ] Forêt tachetée (Bedrock 26.50) : peupliers rouges, orange et jaunes, arbustes rouges, campements abandonnés

## 4. Blocs et physique

- [x] Pose et casse, orientation des blocs
- [x] Portes, trappes, portillons, leviers, boutons
- [x] Coffres, fours, établi, lits colorés, panneaux
- [x] Cloches
- [x] Eau et lave : écoulement, sources, obsidienne, seaux
- [x] Cultures qui poussent et se récoltent, houe, baies
- [x] Gravité du sable et du gravier
- [x] Blocs qui tiennent sur un support (fleurs, torches, rails…), feuilles qui dépérissent
- [x] Herbes marines et algues : elles gardent leur eau, qui s'écoule comme une autre
- [x] Explosions (creeper, boule de feu du ghast)
- [x] Feu qui se propage, lave qui brûle, TNT
- [x] Redstone : poudre, torches, répéteurs, comparateurs, leviers, boutons, plaques de pression, observateurs, lampes, portes, TNT, rails alimentés
- [x] Pistons et pistons collants (sans animation, sans blocs de slime ni de miel, ils ne poussent pas les blocs à données)
- [x] Rail détecteur, accord des blocs musicaux
- [x] Redstone : capteur de lumière (inversé d'un clic), cible, coffre piégé, crochet et fil de déclenchement
- [x] Temps de minage selon l'outil, fissures, bruits et miettes
- [x] Herbe qui s'étend, pousses qui deviennent des arbres
- [x] Bambou, varech, lianes, cacao, chorus, lianes des grottes et du Nether, champignons, améthyste qui poussent ; coraux qui meurent hors de l'eau ; éponge
- [x] Stalactites qui poussent, gouttent, tombent ; stalagmites ; colonnes de bulles (qui poussent objets et créatures)
- [x] Glace et couche de neige qui fondent près d'une lumière vive
- [x] Coffre de l'Ender : 27 cases par joueur, les mêmes dans tous les coffres de l'Ender, enregistrées avec le joueur
- [x] Entonnoirs (transfert, ramassage, verrou), droppers, distributeurs (objets, TNT, seaux)
- [ ] Distributeurs : flèches, boules de feu, poudre d'os, armures, bateaux et autres usages particuliers
- [x] Bannières (au sol et au mur, couleur gardée) et têtes (sorte, orientation au sol)
- [x] Motifs des bannières (métier à tisser), copie de bannière
- [x] Hache (écorcer, gratter et décirer le cuivre), pelle (chemin, feu de camp éteint), rayon de miel (cire), cuivre qui s'oxyde
- [x] Chaudron, composteur, juke-box, pot de fleurs, gâteau et bougies, feu de camp (cuisson, allumage), accord du bloc musical, ancre de réapparition
- [x] Livres écrits (livre et plume) ; lutrin : le livre s'y pose et se reprend
- [x] Écrans de la balise (et ses effets), de la table de cartographie (cartes) et du crafter
- [x] Magnétite (boussole de magnétite)
- [x] Générateurs d'épreuves (vagues de créatures, récompenses)
- [x] Coffres-forts (vault) ouverts d'une clé des épreuves, sable et gravier suspects au pinceau

## 5. Joueur

- [x] Déplacements vérifiés par le serveur
- [x] Survie, créatif, aventure, spectateur
- [x] Vie, dégâts de chute, mort et réapparition
- [x] Skins et affichage des autres joueurs
- [x] Chat, `/msg`, `/me`, couleurs
- [x] Faim et nourriture
- [x] Expérience et niveaux, orbes
- [x] Dormir pour passer la nuit, point de réapparition au lit
- [x] Effets de potion
- [x] Dégâts de l'environnement : cactus, bloc de magma, buissons de baies, étouffement dans un bloc (`block-damage`)
## 6. Objets et inventaires

- [x] Inventaire, objets au sol, `/give`, `/clear`
- [x] Fabrication et cuisson, vérifiées par le serveur
- [x] Coffres des structures avec leur butin
- [x] Seaux, cisailles, laisses, selles
- [x] Durabilité des outils, variantes d'objets (couleurs)
- [x] Armures qui protègent (4 % par point d'armure) et s'usent
- [x] Armure visible sur les autres joueurs ; armure naturelle des zombies
- [x] Enchantements sur les objets, `/enchant`, premiers effets (protection, tranchant, solidité, puissance…)
- [x] Effets des enchantements d'outil, d'arme, d'arc et d'armure (fortune, toucher de soie, butin, recul, châtiment, flamme, frappe, épines, raccommodage…)
- [x] Règles des enchantements (objets acceptés, exclusions), semelles givrantes, fortune sur le gravier, les feuilles et les cultures
- [x] Table d'enchantement (bibliothèques, lapis, niveaux), livres enchantés à la table
- [x] Enclume (réparer, renommer, combiner, livre enchanté, usure), meule
- [x] Objets nommés et décrits (`/itemname`, `/lore`)
- [x] Élytres (vol plané, usure) et fusées qui poussent en vol ; totem d'immortalité ; étiquette sur les créatures
- [x] Masse (coup écrasé), flèches à potion, cadres
- [x] Wagonnets (rails qui se raccordent, propulsion, déclencheur), porte-armures, tableaux
- [x] Livre et plume, fusées tirées du sol, balise, crafter, teinture du cuir, cartes (échelle 1:1)
- [x] Table de cartographie (agrandir, copier, verrouiller, renommer), wagonnets à coffre, à entonnoir, à TNT, rail détecteur
- [x] Sac (64 parts, vidé d'un clic dans le vide, sac dans un sac)
- [x] Copie d'un livre écrit et d'une carte à l'établi, carte agrandie à l'établi (huit papiers)
- [x] Arc
- [x] Arbalète (charge rapide, tir multiple)
- [x] Bouclier : fabrication, bannière, enchantements, seconde main
- [x] Bouclier qui pare les coups venus de face (accroupi) : créatures, joueurs, flèches, explosions ; abattu cinq secondes par une hache
- [x] Bouclier levé visible chez les autres joueurs
- [x] Section `gameplay` de `basalt.yml` : chaque mécanique du jeu se coupe d'une ligne
- [x] `server.properties` aux réglages de PocketMine-MP, `basalt.yml` structuré pour le reste
- [x] Plugins à la PocketMine : `plugin.yml`, `src/`, `resources/`, `plugin_data/`, événements seulement
- [x] Animaux dans les enclos des villages
- [x] Autres créatures : abeille, allay, renard, ocelot, perroquet, panda, ours polaire, tortue, grenouille et têtard, chameau, tatou, renifleur, chauve-souris, calmars, poissons, dauphin, axolotl, golem de neige, marchand ambulant, évocateur, ravageur, squelette des marais, warden, piglins, hoglin, zoglin, arpenteur, cube de magma, endermite, chevaux squelette et zombie
- [x] Gardien et gardien ancien, vex, breeze, shulker, creaking
- [x] Abeilles : ruches et nids adoptés, butinage, retour la nuit et sous la pluie, miel (cisailles, flacon), colère sans feu de camp, pollinisation des cultures
- [x] Expérience à chaque naissance (une orbe de 1 à 7 points, si un joueur est à 10 blocs)
- [x] Trident et ses enchantements, noyés armés
- [x] Pêche (poissons, rebuts, trésors ; appât et chance de la mer)
- [x] Ateliers : tailleur de pierre, table de forgeron (netherite)
- [x] Ornements d'armure (table de forgeron)
- [x] Métier à tisser

## 7. Créatures

- [x] Animaux de ferme : élevage, croissance, tonte, traite
- [x] Montures : chevaux, ânes, mules, lamas, cochons
- [x] Loups et chats à apprivoiser
- [x] Villageois : métiers et postes de travail, portes, emploi du temps, lits, naissances
- [x] Échanges avec les villageois : offres par métier, niveaux, réassort
- [x] Golems de fer : gardiens des villages, à bâtir et à réparer
- [x] `/summon`
- [ ] Échanges avancés : objets enchantés, cartes au trésor, prix qui varient
- [x] Fermiers qui récoltent et replantent, marchand ambulant (visite, six offres, départ)
- [x] Premiers monstres : zombie et araignée, qui poursuivent et frappent (`/summon`)
- [x] Monstres la nuit : apparition en surface autour des joueurs, disparition au loin, zombies qui brûlent au soleil
- [x] Autres monstres : squelette, vagabond, creeper, momie, noyé, zombie-villageois, araignée venimeuse, poisson d'argent, wither squelette, vindicateur, pillard
- [x] Projectiles (flèches, boules de neige, boules de feu) et explosions, ouverts aux plugins
- [x] Les créatures se poussent
- [x] Enderman (neutre, téléportation) et slime (trois tailles, division)
- [x] Arc pour les joueurs
- [x] Poison de l'araignée venimeuse
- [x] Créatures volantes : blaze, ghast, phantom
- [x] Phantoms pour les joueurs qui ne dorment pas ; joueur en feu ; boule de feu renvoyée
- [x] Potions (à boire, à lancer) et sorcière ; aliments à effets
- [x] Alambic : préparer les potions (recettes du jeu), bouteille d'eau
- [x] Potions sur les créatures (soin, dégâts, poison, flétrissement, régénération), nuage des potions persistantes
- [ ] Nuage des potions persistantes : l'entité du jeu (il est montré par des éclaboussures) ; vitesse, lenteur, force et faiblesse sur les créatures
- [x] Feu sur les blocs et les créatures
- [x] Effets des joueurs : `/effect`, plugins, affichage chez le joueur
- [ ] Ralentissement de la flèche du vagabond
- [x] Taux d'apparition, tailles de groupe et densités tirés des règles du jeu (`spawn_rules`)
- [x] Fichiers `spawn_rules` du jeu ou d'un pack lus au démarrage (dossier `spawn_rules`)
- [x] Apparition selon la lumière (grottes, torches qui protègent)
- [x] Créatures aquatiques (poissons, calmars, dauphin, axolotl), apparition calée sur les règles du jeu
- [x] Warden (onde sonique)
- [x] Boss : Ender Dragon, Wither
- [x] Patrouilles et raids de pillards
- [x] Bateaux à deux places
- [x] Coffres doubles, sons et couvercles des blocs qui s'ouvrent
- [x] Inventaires créés par les plugins (`server.inventory`)
- [x] Formulaires (`server.form`, `server.modal`, `server.customForm`) et menus redessinés en JSON UI
- [ ] Bateaux à coffre, créatures en bateau

## 8. Combat

- [x] Joueur contre joueur, recul
- [x] Loups qui défendent leur maître, golems qui défendent le village
- [x] Coups critiques (en retombant d'un saut : moitié de dégâts en plus)
- [x] Projectiles (flèches, boules de feu, potions, perle de l'Ender, boules de neige, œufs)
- [x] Messages de mort selon la cause (chute, créature, joueur, feu, magie…)
- [x] Messages de mort précis : lave, flammes, flétrissement, foudre, flèche, boule de feu, trident, explosion, cri du warden, arme nommée
- [ ] Messages de mort : variantes « en fuyant », « en combattant »

## 9. Commandes

- [x] `/tp` `/gamemode` `/give` `/kill` `/time` `/summon`
- [x] `/setblock` `/fill` `/locate` `/list` `/say`
- [x] `/effect`
- [x] `/enchant` `/weather` `/gamerule` (cycle du jour et de la météo) `/clear` `/kick` `/op`
- [x] `/xp`
- [ ] `/scoreboard` `/title` `/bossbar`
- [x] Sélecteurs simples : `@s`, `@p`, `@a`
- [x] Sélecteurs complets pour les joueurs (`@r`, `@e[type=player]`, arguments `name`, `m`, `r`, `rm`, `x`, `y`, `z`, `c`, `l`, `lm`)
- [x] Blocs de commande (impulsion, chaîne, répétition, conditionnels, redstone, écran d'édition, comparateur)
- [x] Droits fins : une permission par commande, groupes de `permissions.yml` (modérateurs…), `/perm`, `server.permissions` pour les plugins

## 10. Plugins (Lua)

- [x] Commandes et événements
- [x] Bac à sable et fil d'exécution dédié
- [x] Personnages non joueurs qui marchent seuls
- [x] Générateurs de terrain
- [x] Tâches planifiées et asynchrones (comme PocketMine), données enregistrées, `config.yml`
- [x] Aucun plugin installé par défaut ; plugins d'exemple (non livrés) : EasyEdit, MultiWorld, Area, Gardien, Archipel
- [x] Inventaires et coffres personnalisés (`server.inventory`), objets nommés et décrits
- [x] Formulaires (menus à boutons, oui/non, champs) et pack de menus redessinés
- [ ] Scoreboards, titres, barres de boss
- [x] Requêtes HTTP (boutique, webhooks Discord) et JSON
- [x] Arènes : copier un monde modèle, le remettre à neuf, le supprimer
- [x] Modifier les objets et les blocs du jeu (butin, dégâts, durabilité, chute…)
- [x] Tables de butin propres aux plugins (`server.lootTables`, `monde:setLootTable`), ornements d'armure de plugin (`server.trims`)
- [x] Objets créés : aliments, armes, menu créatif et groupes
- [x] Blocs créés : images par face, formes, boîte, outil exigé, orientation, croissance
- [x] Créatures créées : valeurs, boîte, apparence du pack, hostiles, événements
- [x] Description de l'API pour Visual Studio Code
- [ ] Créatures créées qui apparaissent d'elles-mêmes, attaques à distance

## 11. Performances

- [x] Créatures simulées seulement près des joueurs
- [x] Terrain généré et compressé sur plusieurs cœurs
- [x] Outil de charge (joueurs simulés)
- [x] Mesures intégrées (`timings`)
- [ ] Mesure à 1000 joueurs sur une vraie machine, avec un vrai gameplay
- [ ] Distance de vue adaptée à la charge

## 12. Sécurité

- [x] Liaison chiffrée et identité vérifiée
- [x] Limites de débit et de taille par joueur
- [x] Paquets malformés, bombes de décompression, inondations
- [x] Contrôle des déplacements, fabrication et échanges vérifiés
- [x] Tests de sécurité : paquets absurdes, menus verrouillés, évasion du bac à sable des plugins, quota disque des plugins
- [x] Anti-triche : vitesse de minage (`break-check`), vol en survie (`fly-check`, désactivé par défaut ; saut amélioré, rebonds, élytres et vol permis par un plugin pris en compte)
- [x] Anti-triche : portée des coups (3,6 blocs jusqu'à la cible, `combat-reach`), clics par seconde (`max-cps`), regard et cibles multiples (killaura, `combat-angle`), vitesse resserrée (`max-speed`), événement `PlayerCheatEvent` pour les plugins
- [x] Anti-triche : traversée des murs (`wall-check`, désactivé par défaut) ; vitesse, vol et murs signalés aux plugins par `PlayerCheatEvent`
- [x] Proxy de réseau (`basalt proxy`) : liaison signée, transferts sans écran de chargement, serveurs ajoutés ou retirés à chaud

## 13. Qualité et versions

- [x] Tests automatiques et faux client de bout en bout
- [x] Journal des changements et versions publiées sur GitHub (Linux, Windows, macOS)
- [x] Image Docker
- [x] Site de documentation
- [ ] Version 1.0 : une survie complète, jouable de bout en bout
