# Journal des versions

Les changements de chaque version de Basalt. La section « Non publié » reçoit au fil de l'eau
ce qui est fait sur la branche `dev` ; `./release.sh <version>` la transforme en version
datée au moment de publier (voir [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md#publier-une-version)).

Catégories : **Ajouté** (nouveautés), **Modifié** (changements de comportement),
**Corrigé** (bugs), **Retiré** (fonctions supprimées).

## [Non publié]

- **Ajouté** : `/version <plugin>` (en jeu et dans la console) affiche la version d'un plugin chargé, avec sa description, ses auteurs et son site. Le nom ne tient pas compte des majuscules et peut être abrégé s'il ne désigne qu'un plugin.

- **Modifié** (plugins) : `world:setBlocks` (et `/fill`) au-delà de 512 blocs changés n'envoie plus les chunks entiers par la file d'envoi des joueurs, qui pouvaient arriver plusieurs ticks plus tard (on voyait encore l'ancien sol) : jusqu'à 16 384 blocs, un paquet par sous-chunk touché (UpdateSubChunkBlocks) part tout de suite. Au-delà, les chunks entiers comme avant.

## [0.6.0] — 2026-12-18

- **Ajouté** (plugins) : `joueur:setOffhandPlacing(true)` permet à un joueur de poser des blocs depuis la seconde main, pour un rush : avec une épée (ou n'importe quel objet qui ne se pose pas, ou la main vide) en main et des blocs dans la seconde main, un clic droit sur un bloc pose un bloc de la seconde main. Éteint par défaut (pas dans le jeu vanilla). Ce que fait l'objet de la main passe avant (seau, briquet, coffre ouvert…). Le jeu Bedrock ne laisse pas mettre un bloc dans la seconde main par l'inventaire : le plugin l'y met avec `joueur:getOffHandInventory():setItem(0, …)`.
- **Ajouté** : commande `/replaceitem entity <joueur> <case> <numéro> [destroy|keep] <objet> [quantité] [variante]`, comme dans le jeu (`slot.weapon.mainhand`, `slot.weapon.offhand`, `slot.hotbar`, `slot.inventory`, `slot.armor.*`, `slot.enderchest`).
- **Corrigé** (plugins) : quand le fil des plugins répondait en plus de 150 ms à `InventoryOpenEvent`, le coffre (ou tout bloc à écran) s'ouvrait sans attendre leur avis : un coffre protégé s'ouvrait si le serveur était chargé. La demande attend maintenant leur réponse, comme un message de chat, et l'écran ne s'ouvre que si aucun plugin ne l'a annulée. Elle est abandonnée si le joueur s'éloigne, change de monde, meurt, ouvre autre chose, si le bloc change, ou sans réponse au bout de 10 s.
- **Modifié** (sécurité, proxy) : la liaison entre le proxy et ses serveurs est signée de bout en bout. Avant, seule la présentation l'était : quelqu'un placé sur le réseau entre le proxy et un serveur pouvait y glisser des paquets au nom d'un joueur, ou le rang « opérateur du réseau ». Chaque message porte maintenant une signature (HMAC-SHA256, clé propre à la liaison et au sens, numéro du message) ; un message modifié, glissé, rejoué ou retiré ferme la liaison. Version de liaison 2 : **mettez à jour le proxy et tous ses serveurs en même temps** (sinon « version de liaison différente »). La liaison n'est pas chiffrée : entre deux machines, un tunnel reste conseillé.
- **Corrigé** (sécurité) : une erreur interne dans le tick d'un monde (blocs, créatures, redstone…) arrêtait tout le serveur. Elle est maintenant rattrapée comme celles des paquets : rapport dans `crashdumps/`, tick sauté, le serveur continue. Cinq en une minute : arrêt propre avec sauvegarde, plutôt qu'une boucle sur un monde abîmé.
- **Corrigé** (sécurité, Windows) : `lua54.dll` et `sqlite3.dll` ne sont plus cherchées dans le dossier courant ni dans le PATH, seulement à côté de `basalt.exe` et dans le dossier système : une fausse DLL posée ailleurs ne s'exécute plus dans le serveur. Un dossier d'installation au nom accentué ne fait plus perdre la `lua54.dll` livrée.
- **Corrigé** (sécurité, Windows) : l'installateur vérifie l'empreinte SHA-256 de l'archive de Basalt (fichier `.sha256` de la version) et de l'archive de Lua avant de les installer. Lua téléchargé passe de 5.4.2 (failles connues) à 5.4.8 ; celui livré avec `basalt.exe` de 5.4.7 à 5.4.9, compilé depuis une archive à l'empreinte vérifiée.
- **Corrigé** (sécurité) : dépendances mises à jour (avis RustSec RUSTSEC-2026-0387 sur `crypto-bigint` 0.5, RUSTSEC-2026-0620 sur `curve25519-dalek` 5.0) : `p384` 0.14, `curve25519-dalek` 5.1. `cargo audit` ne signale plus rien.
- **Modifié** (CI) : les compilations et les tests n'ont plus que la lecture du dépôt ; seule la publication peut écrire.
- **Corrigé** : avec un objet en seconde main (bouclier, totem, flèches…), le serveur prenait le paquet du jeu pour la seconde main pour un changement de case de la barre : il croyait le joueur sur la case 0 ou 1, et l'usure (épée, pioche…) tombait sur la mauvaise case, ou sur rien. Les armes s'usent aussi maintenant en frappant un joueur (avant, seulement les créatures), et un bouclier qui casse en seconde main disparaît bien de l'écran.
- **Corrigé** : on ne peut plus courir en arrière (ni seulement de côté) : comme dans le jeu, la course demande d'avancer. Le serveur renvoie au jeu sa vitesse de marche et ses indicateurs sans « court ».
- **Ajouté** (plugins) : `creature:pathTo(x, y, z, allure)`, une marche par un chemin calculé (marches, détours, portes en bois), comme les villageois : `walkTo` va tout droit et bute contre les murs. Voir [docs/PLUGINS.md](docs/PLUGINS.md).
- **Ajouté** : les blocs de slime et de miel entraînent ce qui les touche quand un piston les pousse ou les tire, comme dans Bedrock (le miel et le slime ne collent pas l'un à l'autre, 12 blocs au plus, la céramique émaillée se pousse mais ne se tire pas ni ne colle) : portes à pistons, ascenseurs et machines volantes marchent. Un piston peut aussi pousser un piston rentré, et un observateur déplacé par un piston se déclenche, comme dans le jeu.
- **Modifié** : ce qu'un piston détruit au lieu de le pousser suit Bedrock : citrouilles, pastèques, feuilles, boîtes de Shulker, torches, poudre, portes… sont cassés et tombent en objets (avant, ils disparaissaient sans rien rendre) ; trappes, rails, enclumes, capteurs de lumière, chaînes se poussent (avant, ils étaient détruits). Le juke-box, la meule, la balise, la magnétite, le coffre de l'Ender, les générateurs, les capteurs sculk et les blocs de commande ne bougent plus.
- **Corrigé** : un rail de propulsion (ou d'activation) alimenté n'allumait pas les rails qui le prolongent : seul le rail touché par la torche ou le levier marchait. Comme dans le jeu, le courant passe maintenant jusqu'à 8 rails plus loin sur la ligne, pentes comprises.
- **Corrigé** : une machine volante qui s'éloignait des joueurs avançait sans fin en faisant générer le monde devant elle. Les pistons ne bougent plus au-delà de la distance de simulation des joueurs (`tick-distance`), comme dans le jeu.
- **Corrigé** : un comparateur ne lisait pas un coffre (ou un autre conteneur) placé derrière un bloc plein, comme dans le jeu (trieurs d'objets).
- **Ajouté** : `/setblock` et `/fill` acceptent les états de bloc du jeu : `/setblock ~ ~ ~ observer ["minecraft:facing_direction"="west"]`, `["open_bit"=true]`, ou l'ancienne écriture avec « : ».

## [0.5.0] — 2026-12-14

- **Ajouté** (plugins) : `monde:setItemLifetime(ticks)` change la durée de vie des objets au sol (5 minutes par défaut, comme dans le jeu) ; `0` ou `false` : ils ne disparaissent plus d'eux-mêmes. Voir [docs/PLUGINS.md](docs/PLUGINS.md#durée-de-vie-des-objets-au-sol).
- **Corrigé** (plugins) : le nom d'une créature (`name`, `setNameTag`) ne se voyait qu'en la visant, même avec `nameVisible` vrai. Basalt n'envoyait que la donnée 81 ; le jeu lit aussi les indicateurs 14 (nom affichable) et 15 (nom toujours affiché), comme pour les joueurs. Une créature nommée a maintenant l'indicateur 14, et l'indicateur 15 si son nom doit se voir de loin. `setNameTag` garde aussi le choix `nameVisible = false` de la fiche (avant, il rendait le nom toujours visible).
- **Corrigé** (plugins) : un message de chat pouvait partir deux fois, une fois brut (« <pseudo> message ») puis une fois mis en forme par un plugin. Le serveur n'attend que 150 ms la réponse des plugins à `PlayerChatEvent`, et pas du tout quand leur fil est déjà occupé (minuteries lourdes) : le message partait alors sans eux, puis le plugin, qui le traitait quand même, envoyait le sien. Le message attend maintenant la réponse en retard (10 s au plus) et suit sa mise en forme ou son annulation.
- **Corrigé** : l'arbalète ne marchait qu'une fois sur deux. Le jeu peut achever le chargement en relâchant simplement le bouton, sans clic de fin : le serveur annulait alors le chargement et la croyait vide, et le clic de tir relançait un chargement. Relâchée après la charge complète, elle est maintenant chargée.
- **Corrigé** (sécurité) : un joueur pouvait faire tomber le serveur avec un livre et plume. Chaque modification d'un livre (une page changée) gardait en mémoire une copie du livre entier, jamais libérée : en envoyant des milliers de modifications par seconde, un joueur faisait grimper la mémoire de 2,6 Go en dix secondes et le serveur tombait à 7 ticks/s, jusqu'à manquer de mémoire. Chaque texte (nom, ligne, page) n'est plus gardé qu'une fois, la mémoire des noms et livres est plafonnée (256 Mo ; au-delà, un livre garde son contenu d'avant), et un joueur ne peut plus envoyer que 40 modifications de livre par tranche de 5 secondes.
- **Corrigé** (sécurité) : un joueur (en créatif surtout, où renommer ne coûte rien) pouvait remplir la table des noms d'objets en renommant sans arrêt à l'enclume ou à la table de cartographie : les nouveaux noms, livres et cartes ne marchaient plus pour personne. 20 renommages au plus par joueur et par tranche de 5 secondes.
- **Corrigé** : un spectateur, un joueur mort ou un joueur arrêté par un plugin de protection (`PlayerInteractEvent`, comme Area) pouvait tourner les pages d'un pupitre, et donc changer le signal d'un comparateur relié. Son jeu retrouve maintenant la page du serveur.
- **Ajouté** : la commande `/camera` du jeu, avec toutes ses formes de Bedrock 1.26.70 (les 41 du serveur officiel, proposées pendant la frappe) : `set <préréglage>` avec `ease`, `pos`, `rot`, `facing` (entité ou position), `view_offset`, `entity_offset` et `default` ; `clear` ; `fade` (`time`, `color`) ; `fov_set` et `fov_clear` ; `attach_to_entity` et `detach_from_entity` ; `target_entity` (`target_center_offset`) et `remove_target` ; `play_spline`. Sélecteurs de cibles et coordonnées relatives (`~`), réservée aux opérateurs. Les six préréglages du jeu (`minecraft:free`, `first_person`, `third_person`, `third_person_front`, `follow_orbit`, `fixed_boom`) sont envoyés à chaque joueur à son arrivée.
- **Ajouté** (plugins) : la caméra des joueurs, comme `/camera` : `joueur:setCamera(préréglage, options)`, `clearCamera`, `fadeCamera`, `setCameraFov`, `clearCameraFov`, `attachCamera`, `detachCamera`, `setCameraTarget`, `removeCameraTarget`, `playCameraSpline`, ou `joueur:camera(ligne)` pour n'importe quelle ligne de `/camera`. `server.camera.addPreset` ajoute des préréglages (envoyés à tous, proposés par `/camera`) et `server.camera.addSpline` des chemins de caméra. Voir [docs/PLUGINS.md](docs/PLUGINS.md#caméra).
- **Corrigé** : le joueur n'arrivait pas là où sa perle de l'Ender tombait. Le serveur la freinait comme une boule de neige (0,99 par tick, chute de 0,03) alors que la fiche du jeu ne la freine pas (inertie 1, chute de 0,025) : à 45°, elle tombait vers 52 blocs au lieu de 93. La perle suit maintenant la fiche du jeu, sa vitesse est envoyée avec sa position à chaque tick, et une perle qui sort du terrain chargé est rendue à son lanceur au lieu de se perdre.
- **Corrigé** : l'arbalète se charge comme dans le jeu. Le jeu renvoie un clic quand il a fini de la charger : c'est ce clic qui la charge maintenant (avec l'événement « fini de charger » envoyé au joueur), et le clic suivant tire sans attendre un relâchement. Avant, le serveur la chargeait seul après 25 ticks, en décalage avec le jeu (animation de chargement qui repartait, arbalète redessinée, tir ignoré). Son du milieu du chargement ajouté.
- **Corrigé** (proxy) : un transfert entre deux serveurs de même dimension ne montre plus d'écran de chargement (« Création du monde / Génération du terrain »), et les bâtiments du serveur précédent ne restent plus à l'écran à l'arrivée. Le détour par une dimension vide, ajouté pour les effacer, ne les effaçait plus avec le jeu 1.26.70 et ajoutait deux écrans de dimension. Le serveur d'arrivée annonce maintenant sa zone autour du point d'arrivée et envoie un chunk vide pour chaque chunk de cette zone (sauf les neuf du centre), puis le vrai terrain. Vers une autre dimension, le court écran de dimension du jeu reste.
- **Corrigé** : les règles du jeu changées avec les interrupteurs des paramètres du monde (Paramètres > Jeu : régénération naturelle, apparition des créatures, coordonnées…) ne changeaient rien sur le serveur : le jeu envoie alors un paquet SettingsCommand que Basalt ignorait. La commande qu'il porte est maintenant lancée comme un `/gamerule` tapé (opérateurs seulement, sans réponse dans le chat), enregistrée dans basalt.yml et renvoyée à tous les joueurs.
- **Corrigé** : une boule de neige qui touche quelque chose disparaissait sans particules. Elle se brise maintenant en neige, l'œuf en débris de coquille (au lieu d'une particule nommée que le jeu n'affichait pas forcément), et la perle de l'Ender laisse le nuage violet de téléportation là où le joueur était.
- **Corrigé** : des lamas de marchand apparaissaient seuls, sans marchand, même avec l'apparition des animaux coupée. Quand un joueur s'éloignait pendant une visite, les lamas étaient rangés sur le disque avec leur chunk, et revenaient plus tard sans leur marchand (de même pour ceux trop loin de lui après un redémarrage). Le marchand et ses lamas ne sont plus rangés sur le disque, et un lama de marchand hors d'une visite disparaît, sauf s'il est apprivoisé, attaché, nommé ou créé par un plugin (un `/summon trader_llama` seul repart donc aussi).
- **Modifié** : une perle de l'Ender dont la téléportation est refusée à l'arrivée (pas assez de place pour le corps, ou déplacement annulé par un plugin via `PlayerMoveEvent`, comme les zones interdites d'Area) est maintenant rendue au lanceur, dans son sac ou à ses pieds s'il est plein, au lieu d'être perdue. Rien ne change en créatif (la perle n'est pas consommée) ni pour une perle tombée dans le vide.
- **Corrigé** : une flèche tirée en l'air volait couchée à plat (vue d'en dessous, la pointe semblait en bas). Le jeu garde l'inclinaison qu'un projectile a à son apparition, et Basalt n'en envoyait aucune dans AddActor : les flèches, tridents, boules de neige… apparaissent maintenant inclinés dans le sens du tir (tangage positif vers le haut, comme PocketMine et Dragonfly).
- **Corrigé** : l'arc ne s'usait pas (la flèche partait et était bien dépensée, mais la barre d'usure ne bougeait jamais), pas plus que l'arbalète, la canne à pêche ou le briquet : ces objets n'avaient aucune durabilité côté serveur, seuls les outils et les armures en avaient une. Ils s'usent maintenant d'un cran par usage, avec la durabilité de Bedrock (arc 385, arbalète 464, canne à pêche 384, briquet 65), finissent par casser, et respectent Solidité, `unbreakable` et le mode créatif. Le trident, le bouclier, les élytres, la carotte et le champignon sur un bâton ont aussi leur durabilité, ce qui les rend réparables à l'enclume et affiche leur usure dans `/v1/items`.
- **Corrigé** : le jeu 1.26.70 écrivait « invalid voxel shape handle … Defaulting to minecraft:empty » pour chaque bloc créé par un plugin, et pour les blocs du jeu qui ont une forme (marches et dalles de calcite, briques de neige…), qui perdaient leur collision. Basalt lui envoyait une liste de formes (VoxelShapes) vide : il envoie maintenant celle du serveur officiel 1.26.70 (287 formes), ou celle relevée par `basalt capture` pour la version du joueur (nouveau relevé `voxel_shapes`).
- **Corrigé** (plugins) : un formulaire (`server.form`, `server.customForm`) envoyé à un joueur qui n'est pas dans le monde principal pouvait se perdre sans rien dire : le serveur ne cherchait le joueur que dans le monde où il était entré pour l'action précédente (souvent le monde principal, dès qu'un plugin y pose des blocs ou y fait apparaître quelque chose). Le formulaire part maintenant dans le monde du joueur.
- **Corrigé** : `joueur:getPing()` restait à `nil` en vrai jeu (Bedrock 1.26.70) : le jeu répond à la sonde de ping en multipliant son horodatage par 1 000 000, et la réponse n'était pas reconnue. Le numéro de la sonde est maintenant reconnu à une puissance de dix près.
- **Ajouté** (plugins) : `box` dans `server.blocks.create`, une boîte libre de bloc (deux coins opposés, en blocs de 0 à 1) pour les modèles qui ne sont ni centrés ni posés au sol : une guirlande accrochée en haut, un tableau contre un mur… C'est elle qu'on vise et qui arrête le joueur ; elle tourne avec le bloc. Sans `box`, `width` et `height` font comme avant.
- **Corrigé** (plugins) : les blocs créés avec `light` (`server.blocks.create`) n'éclairaient pas en jeu : leur lumière (`minecraft:light_emission`) et leur opacité à la lumière (`minecraft:light_dampening`) étaient écrites en octets dans la déclaration envoyée au jeu, qui les attend en entiers (Int). Elles partent maintenant en entiers.
- **Corrigé** (joueurs) : les skins animés (visage qui cligne des yeux, skins animés du marché) restaient figés chez les autres joueurs : le serveur ne transmettait pas leurs images animées (`AnimatedImageData` du login). Elles partent maintenant avec le skin (liste des joueurs, changement de skin), bornées à 8 images de 512 × 512 points ; un skin imposé par un plugin (`setSkin`, pièces) n'en a pas.
- **Corrigé** (Windows) : `Mettre-a-jour.cmd` pouvait dire « Basalt est à jour » en réinstallant un ancien serveur. Lancé depuis un dossier de code source jamais mis à jour, il recompilait ce vieux code (0.1.1 chez un utilisateur). Il récupère maintenant le code avec `git pull` quand le dossier est un clone, et propose la dernière version publiée quand le code reste plus ancien qu'elle. Avec une version publiée, il compare la version que donne vraiment `basalt.exe --version` (et non plus seulement `install.json`), et affiche à la fin le chemin du serveur installé et la façon de le lancer.
- **Corrigé** : faux avertissement « Serveur en surcharge : 4.0 ticks/s » juste après le démarrage, avec 0 session. La première mesure de charge comptait le temps de chargement (données, mondes, plugins) ; elle part maintenant du premier tick.
- **Ajouté** (plugins) : `joueur:setTime(ticks)`, une heure du jour pour ce joueur seul (0 à 24000 : 1000 matin, 6000 midi, 13000 soir, 18000 minuit). Les autres joueurs et le monde n'en voient rien ; le battement de l'heure du monde (une fois par seconde), `/time` et les plugins qui changent l'heure du monde ne la remplacent pas chez lui. `joueur:setTime(nil)` lui rend l'heure du monde. Sert par exemple à laisser chaque joueur choisir le jour ou la nuit dans un lobby.

## [0.4.3] — 2026-12-12

- **Ajouté** (plugins) : `joueur:getPing()`, le ping du joueur en millisecondes. Le serveur envoie toutes les 2 secondes au jeu une sonde (`NetworkStackLatency`) qui demande une réponse et mesure l'aller-retour, lissé sur les dernières mesures. Derrière `basalt proxy`, la sonde traverse le proxy : c'est le ping jusqu'au jeu du joueur, pas celui de la liaison entre le proxy et le serveur. `nil` tant que la première réponse n'est pas revenue.
- **Corrigé** (joueurs) : depuis la 0.4.1, un joueur ne voyait plus son propre geste à la première personne (bras qui porte l'aliment à la bouche, boisson, arc qui se bande) : le serveur lui renvoyait ses indicateurs au début du geste, ce qui coupait l'animation de son jeu. Le geste n'est plus envoyé qu'à ceux qui le voient.
- **Corrigé** (joueurs) : le geste d'un joueur qui mange, boit ou bande son arc disparaissait chez les autres dès qu'il prenait feu ou montait sur une monture, et un joueur qui apparaissait chez un autre en plein repas (il arrive près de lui, ou un plugin le lui montre de nouveau avec `showPlayer`) n'y était pas vu en train de manger. Le drapeau « se sert d'un objet » part maintenant avec tous les indicateurs envoyés aux autres.
- **Corrigé** : une potion jetable ou persistante lancée (par un joueur ou une sorcière) n'avait pas la couleur de sa potion en vol : la fiole porte maintenant sa variante (donnée 36) et, persistante, l'indicateur LINGER.
- **Corrigé** : les cœurs d'absorption ne marchaient pas (pomme dorée, pomme dorée enchantée, totem, `/effect`, plugins) : l'effet s'affichait mais ne donnait aucun point. Il donne maintenant 4 points (deux cœurs jaunes) par niveau, que le jeu affiche (attribut `minecraft:absorption`), que les coups usent avant la vie, et qui disparaissent à la fin de l'effet ou au lait. Ils sont gardés à la déconnexion (`AbsorptionAmount`). **Ajouté** (plugins) : `joueur:getAbsorption()`.
- **Corrigé** (plugins) : les créatures des plugins (`server.entities.create`) étaient invisibles pour un jeu dont la version n'a pas de relevé du serveur officiel (1.26.70 quand seul 2225 a été relevé) : la liste des entités envoyée au jeu ne les contenait pas. La liste tirée des données du jeu est maintenant complétée comme le relevé.
- **Corrigé** (joueurs, 1.26.70) : avec Minecraft 1.26.70, on ne voyait plus le skin des autres joueurs, et les PNJ à skin n'apparaissaient plus du tout. La liste des joueurs (qui porte les skins) n'était envoyée qu'aux jeux 1.26.60 ; son format n'a pas changé en 1.26.70, elle y est maintenant envoyée aussi.
- **Corrigé** (créatures) : le marchand ambulant ne repartait jamais quand plusieurs mondes étaient ouverts (lobby, arènes, Nether) : sa visite était tenue pour tout le serveur, et un autre monde l'effaçait à chaque passage. Avec `spawn-animals` coupé, celui qui était là restait donc, et un marchand pouvait arriver dans chaque monde à la fois. Chaque monde tient maintenant sa visite, et le marchand ne vient plus jamais dans le Nether ni l'End.

## [0.4.1] — 2026-12-12

- **Corrigé** (joueurs) : les autres joueurs voient de nouveau un joueur manger, boire, bander son arc ou son arbalète et brandir son trident : le drapeau « se sert d'un objet » leur est envoyé dès le début du geste, et retiré à sa fin.
- **Corrigé** (pêche) : le bouchon de la canne à pêche entrait dans les blocs bas (dalles du bas, tapis, neige, lits, trappes fermées…) et se posait sur le bloc d'en dessous : sur un plancher ou un toit en dalles, on le voyait sous les blocs. Il se pose maintenant sur leur dessus, à leur vraie hauteur.

## [0.4.0] — 2026-12-12

- **Corrigé** (proxy) : un joueur relié par le proxy dont le jeu ne suit plus (téléphone en wifi, par exemple) n'était jamais compté « en retard » : le serveur lui envoyait le terrain à pleine vitesse, et le reste (objets ramassés, créatures, PNJ) arrivait des secondes plus tard, derrière des mégaoctets de chunks. Il est maintenant traité comme un joueur en retard en direct (terrain en pause, positions espacées) et apparaît dans `/timings report`.
- **Corrigé** (sécurité) : duplication d'objets à la fabrication. La vérification regardait seulement ce que chaque case de la grille avait perdu : un jeu modifié pouvait « prendre » les ingrédients vers son sac au lieu de les consommer, et garder ingrédients et résultat (établi, grille de l'inventaire, tailleur de pierre et autres ateliers, prix d'un villageois). Ce qu'une case perd pendant une fabrication doit maintenant être consommé : un ingrédient déplacé, jeté ou échangé fait refuser la demande.
- **Corrigé** (sécurité) : à la mort, l'écran ouvert se ferme d'abord : les objets à la souris et dans la grille de fabrication (ou un atelier) tombent avec le reste, au lieu de revenir au sac après la réapparition. Les demandes d'inventaire d'un joueur mort sont refusées (un jeu en retard pouvait encore vider un coffre resté ouvert). Plus d'échange avec un villageois mort pendant que l'écran restait ouvert. Le bloc ouvert reçoit ce qui a changé avant `PlayerDropItemEvent`, pour qu'un écouteur qui déplace le joueur ne laisse pas un coffre intact alors que le sac a reçu ses objets.
- **Ajouté** (plugins) : objets qu'on garde enfoncés, pour les armes automatiques. Un objet créé avec `hold = true` est déclaré au jeu comme une lance : le jeu annonce le début et la fin de l'appui, et `PlayerItemHoldEvent` est appelé à chaque tick entre les deux (`getTicks()` : durée de l'appui), puis `PlayerItemReleaseEvent`. Avant, un clic maintenu n'était renvoyé que toutes les 1,6 seconde (`PlayerItemUseEvent`), ce qui empêchait le tir continu. `holdSpeed` règle la vitesse de marche pendant l'appui.
- **Corrigé** (commandes) : les listes de choix des commandes portent maintenant le nom de leur commande, comme chez le serveur officiel (`NexusAction`, `PermActionSet`) : elles étaient partagées entre toutes les commandes du serveur et numérotées (`Action2`, `Action11`…), et une liste ne prend plus jamais le nom de la liste des blocs ou des objets, même écrit autrement (« item »). Dans une ligne `usage`, `<action:item>` est le mot imposé « item » quand `action` est ailleurs une liste de mots (`<action:create|delete>`) ; un mot qui s'écrit comme un type s'impose aussi entre guillemets (`<mode:"item">`). Une commande peut avoir plus de 8 formes : toutes apparaissent dans l'aide à la saisie (64 au plus ; le jeu en a 41 pour /camera).
- **Modifié** (maintenance) : `src/server.rs` (20 000 lignes) est découpé en 16 fichiers par thème dans `src/server/` (connexion, paquets, tick du jeu, déplacements, visibilité, plugins, tchat, combat, objets au sol, inventaires, pose de blocs, blocs, réseau, mondes, joueurs, opérateurs). Le code est déplacé tel quel : aucun changement de comportement.
- **Corrigé** (versions du jeu) : les joueurs en 1.26.70 n'avaient pas la liste des commandes (rien ne s'affichait en tapant « / ») : elle n'était envoyée qu'au protocole 2225 (1.26.60 à 1.26.66). Sa disposition, relevée auprès du serveur officiel 1.26.70, est identique : elle est envoyée aux deux. La 1.26.70 n'est plus appelée « préversion ».
- **Ajouté** (maintenance) : `basalt check-packets <dossier>` relit les paquets relevés d'une nouvelle version du jeu (bedrock-data) avec la disposition que Basalt écrit, et signale ceux qui ont changé. Guide pas à pas pour prendre en charge une nouvelle version : [docs/MISE-A-JOUR.md](docs/MISE-A-JOUR.md). Tout ce qui dépend de la version du jeu se décide dans `versions.rs` (plus de numéro de protocole écrit en dur ailleurs).
- **Modifié** (maintenance) : la CI vérifie la mise en forme (`cargo fmt`) et la relecture automatique (`cargo clippy`, sans avertissement) de chaque demande de fusion. Trois tests de bout en bout (bannissements, liste blanche, authentification Xbox) cassés par erreur sont réparés.
- **Ajouté** (plugins) : `joueur:getSkin()` rend le skin annoncé par le jeu du joueur à sa connexion : `{ id, width, height, data, persona }`, `data` étant l'image brute (RGBA, ligne par ligne). De quoi en tirer la tête pour un avatar, un classement, un site…
- **Corrigé** : les créatures ne prennent plus un tapis pour un bloc plein : elles marchent dessus à sa vraie hauteur (1/16 de bloc) au lieu de flotter un bloc au-dessus. Même chose pour les couches de neige, les trappes fermées, les répéteurs et comparateurs, les détecteurs de lumière, les pots de fleurs, les bougies, les cornichons de mer, les feux de camp, les gâteaux, les têtes posées au sol et les tailleurs de pierre ; les plaques de pression, panneaux, bannières, boutons et crochets se traversent (une créature enfonce donc une plaque de pression). Une flèche se plante dans un bloc bas à sa hauteur, pas dans l'air au-dessus.
- **Corrigé** (objets) : revue des objets qui servent, contre les glitchs. Un joueur mort (écran de réapparition) ou spectateur ne se sert plus d'aucun objet, n'ouvre plus de bloc et ne touche plus aux créatures (laisse, selle, seau…) : un jeu modifié pouvait manger, enfiler une armure ou pêcher depuis l'écran de mort. Un objet désactivé (`disabled.txt`) ne sert plus non plus sur un bloc (briquet, seau, œuf d'apparition, houe, poudre d'os, porte-armure…) ni sur une créature : seuls le clic dans le vide et la pose de blocs le respectaient. En aventure, briquet, boule de feu, poudre d'os, œil de l'Ender, porte-armure et tableau ne servent plus (feux et TNT allumés dans un salon ou une arène).
- **Corrigé** (objets) : un aliment glissé dans la main pendant un repas (depuis l'inventaire) était mangé à la place du premier, à la vitesse du premier ; le repas est maintenant annulé. Le bol, le flacon ou le seau qui reste après un repas prend la place de l'aliment dans la main quand c'était le dernier.
- **Corrigé** (objets) : une laisse ne s'attache plus qu'aux créatures qui s'y prêtent dans le jeu (animaux, golems…) : un jeu modifié pouvait mener un warden, un wither ou le dragon. Un trident ne disparaît plus quand un plugin annule son impact (`ProjectileHitEvent`) ni quand son lanceur est parti : il tombe là. Une fusée utilisée en plein vol alors qu'une autre pousse encore n'est pas lancée et reste dans la main chez le joueur aussi (elle y disparaissait jusqu'à la mise à jour suivante).
- **Modifié** (plugins) : la houe, la hache (bûche écorcée, cuivre gratté), la pelle (chemin), le rayon de miel (cire) et le feu du briquet ou de la boule de feu déclenchent `BlockPlaceEvent` avec le bloc d'après, annulable. Le plugin Area les refuse donc dans une zone où l'on ne pose rien ; avant, ils changeaient les blocs d'une zone protégée, et le feu prenait dans la zone quand le bloc cliqué était juste à côté.
- **Ajouté** (vanilla) : le seau de lait se boit (il retire tous les effets et rend le seau), la fiole de miel guérit du poison, l'eau versée dans le Nether s'évapore (le seau se vide sans rien poser), la houe s'use en labourant, la malédiction du lien garde une pièce d'armure portée (hors créatif) et la malédiction de disparition fait disparaître l'objet à la mort.
- **Corrigé** (joueurs, perles de l'Ender) : plusieurs glitchs. Une perle lancée contre un plafond pouvait poser son lanceur au-dessus (plafond d'un ou deux blocs), et une perle lancée collé à un mur le faisait monter dessus (jusqu'à trois blocs de haut) : le lanceur est maintenant posé au dernier point que la perle a traversé librement, là où son corps tient, sans jamais monter ni traverser un bloc (fente d'un bloc : la perle se perd). Les projectiles ne se glissent plus entre deux blocs qui ne se touchent que par une arête (mur en biais ou en damier). L'arrivée d'une perle et le saut d'un fruit de chorus passent par `PlayerMoveEvent` : une zone interdite (plugin Area) ne s'entre ou ne se quitte plus à la perle. Une perle encore en vol se perd quand son lanceur meurt ou quitte le monde (elle le ramenait après sa réapparition ou à son retour), tombe dans le vide, et une perle fait descendre de monture.
- **Corrigé** (créatures) : le marchand ambulant et ses deux lamas venaient encore avec `spawn-animals` coupé (ou la règle doMobSpawning à false). Bedrock n'a pas de règle doTraderSpawning : le marchand suit donc maintenant l'apparition des animaux, et celui déjà présent repart avec ses lamas dès qu'on coupe l'apparition (sauf pendant un échange). Il repart aussi si les échanges (`trading`) sont coupés, au lieu de rester pour toujours.
- **Corrigé** : derrière le proxy, un coup qui transfère (un PNJ qui envoie sur un autre serveur) faisait frapper le joueur en boucle pendant le transfert : l'écran de changement de dimension s'ouvrait avant que le jeu ait vu le bouton relâché. Le transfert part maintenant une fois le geste fini (0,4 s sans coup, 3 s au plus).
- **Ajouté** (plugins) : `creature:hideFrom(joueur)` cache une créature à un seul joueur, `creature:showTo(joueur)` la lui rend ; les autres la voient toujours (icône, repère ou PNJ propre à chacun).
- **Modifié** (plugins) : `creature:setNameTag(texte)` garde les retours à la ligne (`\n`) et accepte jusqu'à 512 caractères (avant : 64, retours à la ligne changés en espaces). Une créature invisible peut ainsi porter un panneau de texte de plusieurs lignes sous un seul fond ; `getNameTag()` et `monde:getEntities()` rendent le nom avec ses retours à la ligne.
- **Corrigé** : un objet jeté (touche Q ou glissé hors de l'inventaire) dont un plugin annule le lâcher (`PlayerDropItemEvent`) revient dans sa case d'origine, ajouté à ce qui y reste, au lieu de la première case libre. Glissé depuis la souris, il retourne dans la case d'où la souris l'avait pris. L'inventaire du joueur est renvoyé après la réponse du serveur, pour que le jeu affiche la bonne case.
- **Corrigé** (joueurs) : en survie, la flèche d'un arc ne partait jamais : en relâchant la corde, le jeu joint la flèche qu'il compte déjà dépensée, et le serveur ne reconnaissait plus ce relâchement (le créatif, qui ne dépense rien, marchait). L'arc restait alors bandé côté serveur, et la flèche partait au relâchement suivant, en finissant de manger une pomme d'or par exemple. Le relâchement est maintenant reconnu avec ses objets joints, et un arc rangé avant d'être relâché perd sa tension.
- **Corrigé** : tomber de haut en frôlant un mur faisait mal en plein vol : collé à un bloc, le joueur était compté comme posé sur le bloc sous ses pieds à côté de lui. Seul le vrai sol (ou l'eau) arrête maintenant la chute ; frôler un mur ne compte plus.
- **Corrigé** (plugins) : `joueur:damage(n)` ne faisait rien : la valeur était ignorée avant d'arriver au serveur. Le coup est maintenant appliqué comme un autre (armure, effets, `EntityDamageEvent` de cause `CUSTOM`), et une valeur qui n'est pas un nombre positif donne une erreur.
- **Corrigé** : les feux de camp allumés ne faisaient aucun bruit : le jeu ne joue pas leur crépitement de lui-même, c'est au serveur de l'envoyer. Un feu de camp allumé crépite maintenant à peu près toutes les trois secondes près des joueurs (village, bloc posé par un joueur ou un plugin), de même que les fours, hauts fourneaux et fumoirs allumés.
- **Corrigé** : le bouchon d'une canne à pêche qui touchait un bloc traversait le sol et tombait jusqu'au vide, puis (première correction) se faisait téléporter : le serveur l'arrêtait un peu au-dessus du bloc ou en l'air contre un mur, et renvoyait sa place chaque seconde en le téléportant. Le bouchon suit maintenant la physique du jeu (gravité 0,03, freinage 8 %, boîte qui bute contre les blocs axe par axe) : posé pile sur le dessus du bloc, il glisse le long d'un mur jusqu'au sol et retombe si le bloc qui le tient est cassé. Le jeu reçoit sa place et sa vitesse à chaque pas, une vitesse nulle quand il s'arrête, et plus aucune téléportation.

## [0.3.2] — 2026-12-10

- **Ajouté** (plugins) : blocs créés `translucent` (l'image se mélange à ce qu'il y a derrière, comme l'eau, la glace ou le verre teinté) et `culling` (règles de masquage des faces d'un pack, dossier `block_culling`). Voir docs/PLUGINS.md.
- **Corrigé** (sécurité, proxy) : avant son login, un joueur pouvait figer tout le réseau : chaque lot reçu était décompressé (jusqu'à 3 Mo) dans la boucle unique du proxy, la limite de débit ne comptait que la taille compressée, et les paquets autres que le login étaient ignorés sans sanction. Avant le login, le proxy n'accepte plus que trois lots et 3 Mo décompressés au total, et coupe au premier paquet inattendu ; plus rien n'est lu d'un joueur coupé.
- **Corrigé** (sécurité, inventaire) : duplication d'objets par plusieurs actions « fabriquer » dans une même demande d'inventaire : chacune recréait le résultat, qui pouvait être pris entre les deux, alors que la grille (ou la case du villageois, ou l'atelier) n'était vérifiée qu'une fois à la fin. Le jeu n'en envoie jamais qu'une (« tout fabriquer » passe par le nombre de fabrications) : une demande qui en contient plusieurs est refusée.
- **Corrigé** (sécurité, joueurs) : deux pseudos différents pouvaient partager le même fichier `players/<pseudo>.dat` — tout caractère hors lettres sans accent, chiffres, `_` et `-` y devenait `_` (« Jean Dupont » et « Jean_Dupont », ou deux pseudos de même longueur en cyrillique, en japonais…). Le second arrivait avec l'inventaire, le coffre de l'Ender et les permissions propres du premier, ce qui permettait aussi de dupliquer des objets. Chaque pseudo a maintenant son fichier (une empreinte du pseudo exact complète le nom quand il le faut) ; les anciens fichiers sont repris une fois par leur propriétaire.
- **Corrigé** (sécurité, joueurs) : avec `xbox-auth`, les données d'un joueur suivaient le pseudo et non le compte : celui qui reprenait un pseudo abandonné héritait de l'inventaire et des permissions propres (`/perm user … set`) de l'ancien propriétaire, et un joueur qui changeait de pseudo perdait tout. Les données d'un compte vérifié sont rangées à son XUID (`players/xuid.<numéro>.dat`) : elles suivent le joueur qui change de pseudo, et personne d'autre n'en hérite. Les fichiers existants sont déplacés à la première connexion.
- **Corrigé** (sécurité, connexion) : sans compte Xbox vérifié (`xbox-auth: false`, joueurs simulés), un pseudo piégé était accepté : espace au début ou à la fin (« Enzo » suivi d'une espace était opérateur si Enzo l'était, tout en pouvant se connecter en même temps que lui), caractère invisible, espace exotique, `§`, guillemet, `@` en tête, ou lettre que la mise en minuscules ramène à une lettre ordinaire (« K » kelvin). Ces pseudos sont refusés, par le serveur comme par le proxy. Deux pseudos qui ne diffèrent que par la casse d'une lettre accentuée (« ÉRIC », « éric ») ne peuvent plus être en jeu ensemble.
- **Corrigé** (sécurité, bannissements) : `/ban-ip` d'une adresse IPv6 ne tenait que jusqu'au changement d'adresse de l'appareil (automatique chaque jour, immédiat pour qui le veut) : c'est maintenant le réseau /64 de la box qui est banni. Une adresse IPv4 arrivée par une écoute IPv6 (`::ffff:1.2.3.4`) est reconnue comme l'adresse IPv4 bannie.
- **Corrigé** (sécurité, plugins) : un joueur rendu invisible (`joueur:setVanished`) était révélé à tout le monde par `/list`, par `/tell` (y compris `/tell @a`), et à tout Internet par Query. Seuls la console et les opérateurs le voient encore dans `/list` et peuvent lui chuchoter.
- **Corrigé** (sécurité, tchat) : les codes de couleur (`§`), réservés aux opérateurs dans le tchat et sur les panneaux, passaient par `/me` et `/tell` : un joueur ordinaire pouvait imiter un message du serveur.
- **Corrigé** (sécurité, protection) : un jeu modifié pouvait casser un bateau, un wagonnet (et faire tomber le contenu d'un wagonnet à coffre), un porte-armure ou un tableau de n'importe quelle distance, mort ou en spectateur, et vider un cadre ou ouvrir un wagonnet à coffre dans une zone protégée : aucun plugin n'était consulté. Il faut maintenant être en vie, à huit blocs au plus, pas spectateur, et `PlayerInteractEvent` est déclenché (annulable) pour le bloc où se trouve l'objet.
- **Corrigé** (sécurité) : les opérateurs étaient liés au pseudo. Un opérateur qui changeait de pseudo Xbox laissait l'ancien dans `ops.txt`, et le premier à reprendre ce pseudo devenait opérateur. Avec `xbox-auth`, `ops.txt`, `white-list.txt`, `banned-players.txt` et les membres de `permissions.yml` (serveur), ainsi que `ops.txt` et `white-list.txt` du proxy, suivent maintenant le compte Xbox (`pseudo|xuid`) : l'entrée suit le joueur sous son nouveau pseudo, un autre compte sous l'ancien n'a rien, et un banni ne contourne plus son bannissement en changeant de pseudo. Les anciennes entrées (pseudo seul) sont liées au compte du premier joueur vérifié qui arrive sous ce pseudo : vérifiez vos listes après la mise à jour si un opérateur a déjà changé de pseudo. Sans `xbox-auth`, seul le pseudo compte, comme avant. Le XUID d'un joueur non vérifié n'est plus gardé (`joueur:getXuid()` vide, coffres-forts par pseudo).

## [0.3.1] — 2026-12-09

- **Corrigé** (joueurs) : le jeu 1.26.70 (protocole 2259) se déconnectait au premier son joué (`monde:playSound`, juke-box, sons des plugins) : PlaySound porte maintenant les deux champs ajoutés par cette version.
- **Ajouté** (plugins) : `joueur:sendTip(texte)`, astuce brève au-dessus de la barre d'objets, sans remplacer le titre ni la barre d'action.
- **Corrigé** (sécurité, plugins) : le chien de garde qui arrête un script Lua trop long (erreur « basalt: limite … ») pouvait être désarmé par un plugin hostile qui redéfinissait la globale `type`, puis bouclait sans fin en avalant l'erreur avec `pcall` — le fil n'était plus jamais interrompu ni le plugin désactivé, et le serveur ne pouvait même plus s'arrêter proprement. La détection passe maintenant par des copies de `type`/`string.sub` hors de portée du script. Le même contournement (boucle qui avale l'erreur du chien de garde) est désormais bloqué aussi dans les tâches asynchrones (`AsyncTask`, fil du bassin) et dans les générateurs de monde (`level-type=plugin:…`), qui n'enveloppaient pas `pcall`.
- **Corrigé** (sécurité, RCON) : une connexion RCON qui envoyait ses octets au compte-gouttes (un toutes les quelques secondes) sans jamais s'identifier tenait une place indéfiniment ; le délai de lecture de la prise (10 s) étant réarmé à chaque octet, quatre telles connexions suffisaient à fermer la console à distance aux vrais administrateurs (« slowloris »). L'identification doit désormais tenir dans une échéance absolue de 10 s depuis l'ouverture, octet par octet.
- **Corrigé** (proxy) : « Overwriting pattern template. Duplicate entries » pour chaque modèle d'ornement d'armure après un transfert : le serveur d'arrivée ne renvoie plus les ornements, que le jeu a déjà.
- **Corrigé** (créatures) : le jeu écrivait « query.property called on an actor without a property component » pour le cochon (et se trompait de texture ou de son) : Basalt annonce maintenant les propriétés que le jeu lit pour le cochon, la vache, la poule, le chat, le loup, l'abeille, le happy ghast, le nautile zombie et le cube de soufre, avec leurs valeurs par défaut.
- **Corrigé** (sécurité, plugins) : un plugin pouvait faire lire n'importe quel fichier du serveur (secret du proxy, jetons, mot de passe RCON) par une requête HTTP dont le corps commençait par `@`. Le corps n'est plus jamais lu comme un fichier.
- **Corrigé** (sécurité, plugins) : copie d'objets dans les inventaires verrouillés des plugins (boutiques, kits) par un jeu modifié qui visait leurs cases sous un autre numéro de conteneur. Les réponses forgées aux formulaires (bouton ou choix inexistant, curseur hors bornes) sont corrigées avant d'arriver au plugin.
- **Corrigé** (sécurité) : un serveur en `xbox-auth: true` refuse les joueurs non vérifiés amenés par un proxy en `xbox-auth: false` ; `/function` lancée par un bloc de commande respecte les interdits du bloc ; les demandes de carte sont limitées (16 par seconde et par joueur) ; RCON laisse 10 s pour le mot de passe ; le secret des jetons Query est tiré au hasard.
- **Corrigé** : l'objet tenu à la souris et la grille de fabrication sont rendus au joueur qui se déconnecte avec un écran ouvert.
- **Ajouté** (documentation) : docs/SECURITE.md, guide de durcissement du serveur (pare-feu, SSH, service systemd, secrets) ; `basalt.service` plus strict.
- **Corrigé** (tests) : les tests de bout en bout, lancés seulement à la publication d'une version, restaient bloqués depuis la règle `spawnRadius` : leurs joueurs n'apparaissaient plus au point visé. La 0.3.0 n'a pas pu être publiée pour cette raison.
- **Corrigé** (plugins) : les propriétés de joueur (`server.playerProperties`) ne se voyaient pas dans le jeu : il ignore un SyncActorProperty pour `minecraft:player`. Elles partent maintenant dans StartGame (propriétés du joueur), comme le fait GeyserMC.
- **Ajouté** (plugins) : `creature:setViewDistance(blocs)` montre une créature aux joueurs jusqu'à 512 blocs au lieu de 80 (boss, repère, icône visible de loin) ; elle reste en mémoire tant qu'un joueur est à sa portée. Enregistré avec la créature.

## [0.3.0] — 2026-12-09

- **Ajouté** (plugins) : propriétés de joueur. `server.playerProperties.define("monplugin:nom", min, max)` déclare une propriété entière de `minecraft:player`, annoncée au jeu à l'arrivée (SyncActorProperty) ; `joueur:setProperty(nom, n)` la change, chez lui et chez ceux qui le voient (AddPlayer, SetActorData). Les packs de ressources la lisent avec `query.property` : un joueur peut être dessiné autrement (armure, accessoire…) selon le choix d'un plugin. Voir [docs/PLUGINS.md](docs/PLUGINS.md#propriétés-de-joueur).
- **Ajouté** (plugins) : `creature:playAnimation(animation, options)` fait jouer par le jeu de ceux qui voient la créature une animation de son pack de ressources (paquet AnimateEntity) : coup, cri ou saut d'un boss à apparence propre. Options `nextState`, `stopWhen` (molang), `controller`, `blendOut`.
- **Corrigé** (règles du jeu) : le jeu 1.26 refusait StartGame (« Invalid element index », déconnexion pendant le chargement) : les règles à nombre y étaient écrites en varint alors qu'il les lit sur 4 octets, comme dans GameRulesChanged. Les noms partent aussi en minuscules, comme ceux du jeu.
- **Ajouté** (règles du jeu) : les 38 règles de Minecraft Bedrock existent dans `/gamerule` (règles à nombre comprises : `randomTickSpeed`, `spawnRadius`, `playersSleepingPercentage`, `functionCommandLimit`, `maxCommandChainLength`) et sont envoyées au jeu (StartGame, GameRulesChanged à chaque changement). Nouvelles règles avec leur effet : `doEntityDrops`, `doImmediateRespawn`, `doInsomnia` (phantoms), `doLimitedCrafting`, `freezeDamage` (gel dans la neige poudreuse), `recipesUnlock` et `showRecipeMessages` (livre de recettes débloqué au fil des objets), `respawnBlocksExplode` (lit au Nether et dans l'End), `sendCommandFeedback`, `showDeathMessages`, `spawnRadius`, `projectilesCanBreakBlocks`, `tntExplosionDropDecay`, `showCoordinates`, `showDaysPlayed`, `showTags`, `showBorderEffect`, `locatorBar`. Nouvelle commande `/function` (fichiers `functions/*.mcfunction`).
- **Corrigé** (règles du jeu) : `doInsomnia`, `doLimitedCrafting` et `doEntityDrops` changeaient d'autres réglages (patrouilles, enchantements, butin des créatures) ; `doTileDrops` vaut aussi pour les explosions et les blocs qui cèdent tout seuls ; `doMobLoot` coupe aussi l'expérience ; `pvp` est annoncée au jeu ; la TNT creuse même avec `mobGriefing` coupée, comme dans le jeu.
- **Ajouté** (plugins) : `creature:setInvisible(true)` (et `isInvisible()`) : le jeu ne dessine plus la créature, son cavalier reste visible.
- **Modifié** (plugins) : un joueur mis en selle par `setRider` sur une créature immobile (`setStatic(true)`) ne la dirige plus : il y reste assis. Avec `setInvisible(true)`, cela fait un siège (banc, chaise ; exemple dans docs/PLUGINS.md).
- **Ajouté** (plugins) : `creature:teleport(x, y, z, direction)` tourne aussi la créature.
- **Modifié** (plugins) : un joueur assis sur une créature immobile (`setStatic(true)`, siège) garde le corps et les jambes dans le sens de la créature ; seule sa tête tourne, d'un quart de tour de chaque côté (comme dans un bateau). Avant, ses jambes suivaient son regard.
- **Ajouté** (plugins) : `joueur:teleport(x, y, z, lacet, tangage)` tourne aussi le regard du joueur (point d'apparition face à quelque chose).
- **Corrigé** (plugins) : un coffre dont l'écran est remplacé par un menu de plugin (`server.inventory`) ne s'animait pas. Un menu ouvert juste après un clic sur un coffre (piégé, de l'Ender, boîte de shulker, tonneau) ouvre maintenant ce coffre chez tous les joueurs proches, avec son bruit, et le referme avec l'écran. `inv:open(joueur, bloc)` peut désigner le coffre à animer (`false` : aucun).
- **Corrigé** (plugins) : la cape posée par `joueur:setCape` ne se voyait pas sur un skin classique. Elle est maintenant annoncée « cape sur skin classique », comme le fait le jeu.
- **Corrigé** (plugins) : `server.blockState("minecraft:lantern[hanging=true]")` rendait nil : les propriétés oui/non du jeu sont des octets, et seul `hanging=1` était reconnu. `true` et `false` valent maintenant `1` et `0`. Il donne aussi les états d'un bloc créé par un plugin : `monserveur:fourneau[basalt:facing=2]` (0 nord, 1 est, 2 sud, 3 ouest), `[basalt:axis=…]`, `[basalt:stage=…]`.
- **Corrigé** : les créatures (celles des plugins comprises) et les PNJ autour d'un joueur qui arrive n'apparaissaient qu'une fois son jeu « prêt », après son écran de chargement, soit plusieurs secondes après le terrain. Ils partent maintenant dès le signal d'apparition.
- **Corrigé** (cartes) : le paquet d'une carte (ClientboundMapItemData) suit le format du protocole 2225 (parties facultatives précédées d'un booléen, couleurs sur 4 octets). L'ancien format faisait quitter le jeu dès qu'une carte s'affichait (« invalid enum value … packetId: 67 »).
- **Ajouté** (plugins) : cartes dessinées par un plugin. `server.maps.draw(nom, pixels)` dessine une carte de 128 × 128 pixels (couleurs `0xRRGGBB`, transparent permis) et rend son numéro, stable d'un démarrage à l'autre ; `server.maps.item(nom)` donne la carte remplie qui la montre. `monde:setFrameItem(x, y, z, objet, rotation)` met un objet dans un cadre (une carte, pour un plan au mur). Un cadre garni par un plugin montre aussitôt son objet, carte comprise.
- **Modifié** (packs) : les packs de ressources sont maintenant **chiffrés par défaut** (`encrypt_packs: true` dans le `resource_packs.yml` créé au premier démarrage, et quand la ligne manque). `encrypt_packs: false` les envoie en clair. Un fichier créé par une version précédente contient `encrypt_packs: false` : passez-le à `true` pour chiffrer.
- **Ajouté** (packs) : `encrypt_secret` dans `resource_packs.yml`, un fichier de secret partagé par plusieurs serveurs (derrière un proxy, par exemple). La clé de chaque pack en est tirée (HMAC-SHA256 du secret et de l'identifiant du pack) : la même sur tous les serveurs, stable même si `chiffres/` est effacé. Le fichier est créé s'il manque. Voir [docs/PACKS.md](docs/PACKS.md#plusieurs-serveurs-un-secret-partagé).
- **Corrigé** (proxy) : après un transfert entre deux serveurs de même dimension (surface vers surface, par exemple), le jeu gardait les chunks du serveur précédent, mélangés au terrain du nouveau. Le jeu ne les oublie qu'en changeant de dimension, et il refuse un changement vers celle où il est déjà : le serveur d'arrivée le fait maintenant passer par une autre dimension, vide, puis revenir (comme WaterdogPE). Le transfert montre donc toujours un court écran de dimension, refermé dès que le terrain autour du joueur est arrivé.
- **Ajouté** (proxy) : opérateurs du réseau. `op <joueur>` et `deop <joueur>` dans la console du proxy (liste dans `ops.txt` du dossier du proxy, relu tout seul quand il change ; `ops` pour la voir, `ops reload`) : le joueur est opérateur sur tous les serveurs derrière le proxy, en plus des opérateurs de l'`ops.txt` de chaque serveur, qui n'est pas modifié. Le proxy le dit au serveur dans la présentation signée de la liaison, puis tout de suite quand ça change (capacités et commandes du jeu mises à jour, joueur prévenu). Un opérateur du réseau passe aussi la liste blanche du réseau.
- **Corrigé** (joueurs) : tomber dans l'eau pouvait faire prendre des dégâts de chute. La chute n'était arrêtée que par de l'eau pile au niveau des pieds : des laminaires, des herbes marines, une colonne de bulles ou un bloc gorgé d'eau comptaient comme un sol. Comme dans le jeu, toute eau touchée par le corps du joueur (ou traversée depuis son mouvement précédent) arrête maintenant la chute.
- **Corrigé** (proxy) : un joueur qui se reconnectait (autre appareil, ou jeu relancé avant que l'ancienne liaison ne tombe) était refusé (« Vous êtes déjà connecté au réseau. », ou « Un joueur porte déjà ce pseudo » sur le lobby). Avec `xbox-auth`, un compte Xbox vérifié au même XUID remplace maintenant son ancienne session : l'ancien appareil reçoit « Connecté depuis un autre appareil. » et le serveur retire l'ancien joueur (enregistré) si les deux arrivent par le proxy. Sans `xbox-auth`, le refus reste.
- **Ajouté** (plugins) : `joueur:setScoreTag(texte)` et `joueur:getScoreTag()` : la ligne sous le pseudo d'un joueur (score, vie, grade…), vue par les autres joueurs et changée chez eux aussitôt ; `""` la retire. Elle n'est pas sauvegardée : un plugin la remet à la connexion.
- **Corrigé** (packs, proxy) : un gros pack de ressources coupait le joueur pendant le téléchargement (« le joueur ne lit plus les données envoyées »), surtout derrière le proxy ou sur un jeu lent. Le jeu demande tous les morceaux d'un coup ; le serveur les envoyait tous aussitôt et la file d'envoi dépassait 6 Mo. Les morceaux partent maintenant au rythme du joueur (4 par tick au plus, seulement sous 1 Mo en attente vers lui), et le proxy cesse de lire la liaison d'un joueur dont la file dépasse 2 Mo, ce qui freine le serveur par TCP. La limite de 6 Mo reste comme garde-fou.
- **Corrigé** (packs) : le dossier `resource_packs/` est cherché dans le dossier du serveur (comme `ops.txt` ou `white-list.txt`) et non dans le dossier d'où il est lancé.
- **Ajouté** (plugins) : `joueur:stopSound(nom)` coupe un son chez un joueur (la musique d'un lobby avant un transfert, par exemple) ; sans nom, tous ses sons et sa musique.
- **Ajouté** (plugins) : `joueur:setImmobile(true | false)` et `joueur:isImmobile()` figent un joueur sur place sans effet visible (ni icône ni zoom, contrairement à la lenteur) ; il peut encore tourner la tête.
- **Ajouté** (joueurs) : option `persona-skins` (section `players` de basalt.yml, `true` par défaut). Avec `false`, un joueur qui porte un skin du créateur de personnage (Persona) apparaît avec un skin classique, pour lui comme pour les autres, et garde sa cape : l'image de `persona-replacement`, sinon Steve ou Alex du pack du jeu, sinon un personnage gris.
- **Corrigé** (proxy) : après un transfert, le joueur gardait l'armure et la seconde main du serveur précédent (une PvPBox, par exemple). Le serveur d'arrivée renvoie maintenant l'inventaire entier, armure et seconde main comprises même vides, et l'armure vue à la 3e personne ; le serveur de départ vide l'inventaire, l'armure et la seconde main avant de laisser partir le joueur.
- **Ajouté** (proxy) : liste blanche du réseau au proxy. `white-list: true` dans proxy.yml : seuls les joueurs de `white-list.txt` (dossier du proxy, même format que celui des serveurs) entrent, refusés au proxy avant d'atteindre un serveur. Console du proxy : `whitelist on | off | add <joueur> | remove <joueur> | list | reload` ; le fichier est relu tout seul quand il change ; un joueur retiré (ou absent quand la liste s'active) est déconnecté du réseau.
- **Corrigé** (plugins) : `joueur:setNameTag(texte)` n'avait aucun effet visible : les autres joueurs voyaient toujours le pseudo. Le texte est maintenant montré à l'apparition du joueur et changé aussitôt chez ceux qui le voient déjà. Il peut tenir sur plusieurs lignes (`\n`, 3 lignes et 128 caractères au plus).
- **Corrigé** (joueurs) : les bulles d'air restaient affichées hors de l'eau sur les clients récents (1.26.6x). Basalt envoie maintenant l'air et l'air maximum du joueur (300 ticks) à l'apparition et à la réapparition, au lieu de laisser le jeu deviner.
- **Modifié** (documentation) : exemples neutres (noms de serveurs et de plugins génériques) dans la doc du proxy et des créatures ; section `proxy` de basalt.yml décrite dans docs/INSTALLER.md ; feuille de route à jour (proxy, fly-check, wall-check).
- **Corrigé** (génération) : les barrières, murets, vitres et barreaux de fer posés par le générateur (villages, puits de mine, avant-postes, forts, manoirs, igloos, portails en ruine, forteresses…) se relient à leurs voisins, terrain compris et d'un chunk à l'autre ; les escaliers des structures prennent leurs coins. Les mondes déjà commencés en profitent à la lecture de leurs chunks.
- **Corrigé** : `/fill`, `/setblock` et les blocs posés par un plugin (`world:setBlock(s)`, EasyEdit) relient aussi barrières, murets, vitres et escaliers posés et voisins, sans limite de nombre.
- **Corrigé** (plugins) : « attempt to index a nil value » à chaque connexion quand un plugin jouait une particule ou un son de monde (`monde:spawnParticle`, `monde:playSound`, `monde:getPlayers`) : un joueur qui se connecte n'a pas encore de monde, il est maintenant ignoré. `tile:getBlock()` rend `nil` au lieu de planter si son monde est fermé.
- **Ajouté** (packs) : `encrypt_packs: true` dans `resource_packs.yml` fait chiffrer les packs par Basalt avant d'ouvrir le serveur. Les originaux restent en clair ; la copie chiffrée et sa clé vont dans `resource_packs/chiffres/`. À chaque démarrage la copie est relue et comparée au pack : reprise si rien n'a changé, rechiffrée (même clé) si le pack a changé, refaite si elle est abîmée.
- **Retiré** (anti-triche) : Basalt n'a plus d'anti-triche intégré ; ce sera le rôle d'un plugin à part. Partis : contrôles du combat (`players.combat-reach`, `max-cps`, `combat-angle`, cibles multiples), de la vitesse (`players.max-speed`), du vol (`players.fly-check`), des murs (`players.wall-check`), de la vitesse de minage (`players.break-check`), et l'événement `PlayerCheatEvent`. Ces clés, si elles restent dans `basalt.yml`, sont ignorées (le journal le signale au démarrage). Restent les protections de base, qui ne sont pas de l'anti-triche : une position à plus de 5 blocs d'un coup est refusée (`players.movement-check`), un coup porté à plus de 8 blocs ou un bloc touché à plus de 8 blocs est ignoré, et les limites de paquets ne changent pas. Un plugin anti-triche s'appuie sur `PlayerMoveEvent`, `EntityDamageByEntityEvent`, `BlockBreakEvent` et `PlayerInteractEvent`, tous annulables.
- **Ajouté** (plugins) : `joueur:setAllowFlight(true)` permet de voler en survie ou en aventure (lobby, avantage VIP) : double saut pour s'envoler, pas de dégâts de chute en vol, vitesse de vol acceptée ; `getAllowFlight()`.
- **Ajouté** (plugins) : créatures immobiles. `creature:setStatic(true)` retire IA, gravité et recul (le jeu reçoit aussi « sans IA » et « sans gravité ») : la créature reste où on la met, même en l'air, et ne bouge plus que par `teleport`. Enregistré avec elle ; `isStatic()`.
- **Ajouté** (plugins) : clic droit sur une créature. `CreatureInteractEvent` (annulable : le jeu ne nourrit, ne tond ni ne monte alors pas), avec `getEntity()`, `getPlayer()`, `getItem()` ; `creature:setInteractText("Ouvrir")` montre le bouton d'interaction du jeu sur mobile et manette. Un PNJ ou un coffre en créature s'ouvre enfin au clic droit.
- **Corrigé** (plugins) : `server.lootTables.register` appelé au chargement du plugin perdait ses objets (« objet inconnu ») parce que les objets du jeu n'étaient pas encore chargés. La table attend maintenant qu'ils le soient (objets des plugins compris) ; plus besoin de la retarder.
- **Corrigé** (plugins) : `server.getConfig` lit les listes en lignes (`- élément`, sections comprises), les tables `{clé: valeur}` et les listes `[…]` imbriquées, les textes entre guillemets contenant `#` ou `:` ; une table par défaut est écrite en section ou en liste en lignes au lieu d'une ligne illisible, et une clé manquante dans une section existante prend sa valeur par défaut.
- **Ajouté** (proxy) : serveurs à chaud. `proxy.yml` est relu tout seul quand il change (serveurs, `default`, `fallback`, `motd`, places, protection), et la console du proxy a `addserver`, `removeserver` et `reload`. Un serveur retiré ne reçoit plus personne et garde ses joueurs jusqu'à leur départ ; un retour impossible vers un serveur retiré passe par `fallback`. Voir « Serveurs à chaud » dans docs/PROXY.md.
- **Ajouté** : proxy de réseau (`basalt proxy`, docs/PROXY.md). Une seule adresse pour plusieurs serveurs Basalt, et des transferts entre eux sans écran de chargement (`joueur:transfer("survie", 19132)`). Le proxy vérifie le compte Xbox ; les serveurs (section `proxy` de basalt.yml) n'acceptent que ses liaisons signées (secret partagé, défi HMAC-SHA256), reçoivent la vraie adresse des joueurs et ne sont plus joignables en direct (`proxy.only`). Un serveur arrêté ou planté renvoie ses joueurs sur le serveur de repli au lieu de les déconnecter.

## [0.2.0] — 2026-12-08

- **Ajouté** : blocs de commande. Impulsion, chaîne, répétition (avec délai), conditionnels, « toujours actif » ou commandés par la redstone ; l'écran du jeu les règle (opérateurs en créatif seulement), un comparateur lit leurs réussites. Règles `commandBlocksEnabled` et `commandBlockOutput`, événement `CommandBlockExecuteEvent` pour les plugins. Voir « Blocs de commande » dans docs/CONSOLE.md.
- **Ajouté** : droits fins pour les modérateurs. Chaque commande du jeu a sa permission (`minecraft.command.kick`…) ; des groupes (`permissions.yml` : permissions accordées ou retirées, héritage, membres, groupe de tous) en donnent à des joueurs qui ne sont pas opérateurs ; `/perm` les gère en jeu et dans la console ; jokers `a.b.*` et `*`. Les plugins ont `server.permissions` et `joueur:getGroups()`, `inGroup`, `addGroup`, `removeGroup`. Voir « Groupes de permissions » dans docs/PLUGINS.md.
- **Modifié** : `/tp` vers un joueur répond « Steve téléporté vers Alex » au lieu de donner la position d'Alex.
- **Corrigé** : un joueur téléporté (commande, plugin) restait sans terrain à sa nouvelle place tant qu'il ne bougeait pas : ses chunks partent maintenant dès la téléportation.
- **Corrigé** : les pièces de skin des plugins (ailes, chapeaux…) restaient invisibles : l'image assemblée est maintenant carrée, de côté puissance de deux (128 × 128, 256 × 256), seule taille que le jeu affiche.
- **Ajouté** : plugin d'exemple Area (`examples/plugins/Area`) : zones protégées en sphère (centre + rayon), en cuboïde (deux coins, baguette ou `/area pos1` `/area pos2`) ou sur tout un monde, avec 20 flags à permettre ou refuser (cassage, pose, interaction, conteneurs, explosion, pistons, feu, liquides, dégâts, PvP, chute, faim, entrée, sortie…), membres, priorités, sélection montrée en particules. Tout passe par `/area`.
- **Ajouté** (plugins) : particules avec options. `spawnParticle(nom, x, y, z, { color = "#ff3030", size = 0.2, follow = joueur })` passe des variables Molang à la particule (nombres, couleurs, vecteurs) et peut l'accrocher à un joueur ou une créature ; guide « Créer sa propre particule » dans docs/PACKS.md.
- **Ajouté** : les blocs et les créatures des événements connaissent leur monde (`bloc:getWorldName()`, `bloc:getWorld()`, `creature:getWorldName()`, `creature:getWorld()`, `getWorld()` dans `ExplosionEvent`), comme `Position::getWorld()` sur PocketMine : un plugin de protection sait où un bloc est cassé, brûle ou saute.
- **Modifié** : `BlockPistonExtendEvent` et `BlockPistonRetractEvent` partent avant que le piston bouge, et s'annulent (le piston reste tel quel) ; `getBlocks()` et `getDirection()` donnent les blocs déplacés et leur sens.
- **Ajouté** : `PlayerMoveEvent` s'annule : le joueur est renvoyé d'où il venait (zones interdites, arènes). Après une téléportation, le déplacement suivant part du point d'arrivée.
- **Ajouté** (plugins) : événements personnalisés, comme sur PocketMine. `server.callEvent("ShopBuyEvent", { player = joueur, price = 50 }, true)` appelle tout de suite les écouteurs de tous les plugins (`onShopBuy`, priorités, annulation, `handleCancelled`) et rend l'événement modifié ; champs lus et changés par `getPrice()` / `setPrice(…)`. Voir « Créer ses propres événements » dans docs/PLUGINS.md.
- **Corrigé** : la boussole tournait sans fin dans la main : le jeu reçoit maintenant le point d'apparition du monde (à l'arrivée et quand il change, `/setworldspawn`), qu'elle vise. Au Nether et dans l'End elle tourne, comme en vanilla.
- **Modifié** : les lignes de mise au point (`debug=true` : relevés de paquets, traces, NetherNet, demandes d'inventaire…) ont leur propre niveau `DEBUG` et s'affichent en gris dans la console, pour ne plus se confondre avec les messages normaux.
- **Corrigé** : autocomplétion des plugins dans VS Code. Le fichier `.luarc.json` (qui pointe l'extension Lua vers `docs/vscode/basalt-api.lua`) est maintenant dans les archives et posé par `get.sh` s'il manque ; la description de l'API gagne une soixantaine de fonctions qui y manquaient (inventaires de menu `server.inventory`, `server.worlds`, difficulté, `Container:first`, `item:equals`…).
- **Ajouté** : objets incassables. `/unbreakable <joueur> [true|false]` (opérateurs) sur l'objet tenu ; pour les plugins, `item:setUnbreakable(true)`, `item:isUnbreakable()` et l'option `unbreakable` de `server.item`. Un objet incassable ne s'use plus (outils, armes, armures, élytres, bouclier, trident, cisailles…) ; le jeu reçoit « Unbreakable ». La marque reste quand l'objet est teint, renommé ou décrit.
- **Modifié** (plugins) : `item:getLore()` ne rend plus les lignes que seul Basalt lit (livre, couleur, incassable…), et `setLore` les garde.
- **Ajouté** : sélecteurs complets pour les joueurs : `@r` tire au hasard, `@p` prend vraiment le plus proche, et les filtres `[name=…, m=…, r=…, rm=…, x/y/z=…, c=…, l=…, lm=…, type=player]` marchent (espaces permis entre les crochets).
- **Ajouté** : image Docker (`Dockerfile`, voir « Docker » dans docs/INSTALLER.md) : mondes, réglages et sauvegardes dans le volume `/srv/basalt`.
- **Ajouté** : sauvegardes. `backup` à la console, ou toutes les N minutes avec `backups.interval` : les mondes, les données des plugins et les réglages sont copiés dans `backups/<date>/` sans arrêter le serveur ; les `backups.keep` plus récentes sont gardées.
- **Ajouté** : RCON (`rcon.password`, 12 caractères au moins, port TCP `25575`) pour lancer des commandes de console à distance (panneaux d'hébergement, outils d'administration) avec leur réponse ; Query (`query.enabled: true`, UDP, port du serveur par défaut) pour les sites de classement : nom, joueurs connectés, version.
- **Ajouté** : `/transfer <joueur> <adresse> [port]` et `joueur:transfer(adresse, port)` envoient un joueur sur un autre serveur.
- **Ajouté** : `/gamerule` connaît toutes les règles du serveur (`keepInventory`, `pvp`, `fallDamage`, `doMobSpawning`, `mobGriefing`, `naturalRegeneration`…), sans argument il les liste ; une règle changée est gardée au redémarrage.
- **Ajouté** : mouvement imposé et recul : `joueur:setMotion(x, y, z)`, `joueur:launch(force, hauteur)` (tremplins, boules de feu) ; recul et délai entre deux coups entre joueurs réglables (`players.knockback`, `knockback-vertical`, `hit-delay`) et coup par coup (`event:setKnockback()` dans `EntityDamageByEntityEvent`).
- **Ajouté** : cacher un joueur à un autre (`joueur:hidePlayer`, `showPlayer`, `canSee`) ou à tous (`joueur:setVanished`) : Hide and Seek, spectateurs.
- **Ajouté** : arènes. `server.worlds.copy(modèle, copie)`, `server.worlds.reset(monde, modèle)` (ferme, recopie et rouvre d'un coup) et `server.worlds.delete(nom)` recopient un monde modèle en arrière-plan, sans arrêter le serveur ; `server.worlds.load` d'un monde en cours de copie attend sa fin. Événements `WorldLoadEvent` et `WorldUnloadEvent`. À la console : `/world copy`, `/world reset`, `/world delete`.
- **Corrigé** : un monde fermé (`/world unload`, `server.worlds.unload`) restait en mémoire, base ouverte, jusqu'à l'arrêt du serveur : ses fils de génération le tenaient. Ils s'arrêtent maintenant avec lui.
- **Ajouté** : requêtes HTTP des plugins (`server.http.get`, `post`, `request`), sans bloquer : la fonction se met en pause jusqu'à la réponse, ou une fonction la reçoit plus tard. JSON : `server.json.decode` / `encode`, `réponse:json()`. Un plugin protégé ne joint ni cette machine ni le réseau local (sauf `plugins.http-hosts`) ; `plugins.http: false` coupe tout.
- **Ajouté** : bannissements par pseudo et par adresse IP, définitifs ou pour une durée (`30m`, `2h`, `7d`) : `/ban`, `/ban-ip`, `/pardon`, `/pardon-ip`, `/banlist`, fichiers `banned-players.txt` et `banned-ips.txt`. Le joueur banni est expulsé dans tous les mondes et voit la durée et la raison. Plugins : `server.bans`, `joueur:ban()`, `joueur:getAddress()`.
- **Ajouté** : anti-triche au combat entre joueurs : portée mesurée jusqu'à la boîte de la cible (`players.combat-reach`, 3,6 blocs ; c'était 6 jusqu'au centre), coups par seconde (`players.max-cps`, 20), regard tourné vers la cible et trois cibles en un quart de seconde (killaura, `players.combat-angle`, 90°). Un coup suspect ne compte pas ; `PlayerCheatEvent` prévient les plugins.
- **Modifié** : vitesse au sol acceptée en survie ramenée de 14 à 10 blocs par seconde (`players.max-speed`), doublée sur la glace et dans l'eau ; un élan donné par le serveur (recul) est compté en plus.
- **Ajouté** : `/setworldspawn [x y z]` fixe le point d'apparition d'un monde, le même pour tous, gardé avec le monde ; `players.join-at-spawn: true` fait arriver chaque connexion au point d'apparition du monde principal (lobby). Plugins : `monde:getSpawn()`, `monde:setSpawn(x, y, z)`.
- **Modifié** : Basalt n'installe plus aucun plugin par défaut. Archipel devient un plugin d'exemple (`examples/plugins/Archipel`), comme EasyEdit, MultiWorld et Gardien : il n'est plus dans les archives ni copié par `install.sh` et `get.sh`. Un serveur déjà installé garde son dossier `plugins/Archipel` (il ne sera plus mis à jour) : supprimez-le si vous n'en voulez pas.
- **Corrigé** (vu en jeu) : feux d'artifice. La fusée lancée du sol monte la tête vers le haut, dans le sens de son vol (elle partait couchée). Elle éclate avec les étincelles de ses étoiles, avec leurs bruits (grosse boule, scintillement), et blesse ce qui est à moins de 5 blocs (5 + 2 par étoile). Une fusée sans étoile s'éteint sans éclat, comme dans le jeu.
- **Ajouté** : étoiles et fusées de feu d'artifice composées à l'établi : couleurs, forme (charge de feu, pépite d'or, tête, plume), diamant (traînée), poudre lumineuse (scintillement), couleurs de fondu (étoile + teintures), durée de vol (1 à 3 poudres à canon) et 0 à 7 étoiles par fusée. Le jeu reçoit « Fireworks » et « FireworksItem ».
- **Corrigé** (vu en jeu) : un sac dont on retire les objets ne les montre plus : le serveur envoie ses 64 cases, vides comprises, et plus seulement celles qui sont pleines.
- **Corrigé** (vu en jeu) : juke-box : reprendre le disque pendant la lecture ou casser le juke-box coupe vraiment le morceau ; le serveur envoie maintenant `StopSound` avec le nom du morceau en plus de `record.null`.
- **Corrigé** (vu en jeu) : la poudre de redstone ne se pose plus sur de la poudre (ni un rail sur un rail, un tapis sur un tapis, une plaque, un répéteur ou un comparateur l'un sur l'autre). Elle est reliée à ses voisines dès la pose, sans apparaître un instant en croix.
- **Corrigé** : un objet qui n'est pas un bloc mais en pose un (redstone, graines, répéteur, panneau…) n'est plus envoyé au jeu avec ce bloc ; le jeu montrait le bloc au lieu de l'objet (vu en choisissant de la poudre de redstone au clic molette).
- **Corrigé** : juke-box : retirer le disque ou casser le juke-box arrête la musique (`record.null`, le nom « stop.record » n'existait pas), et le bandeau « En cours de lecture : … » s'affiche autour de lui.
- **Corrigé** (vu en jeu sur Android) : la poudre de redstone se relie de nouveau à ses voisines. Depuis la 1.26, le jeu ne la dessine plus seul : il lit ses états `redstone_north`, `redstone_south`, `redstone_east` et `redstone_west` (`none`, `side`, ou `up` quand elle grimpe le flanc d'un bloc), que le serveur remplit maintenant. Seule, elle forme une croix ; reliée d'un côté, elle file tout droit.
- **Corrigé** : un piston, un piston collant, un observateur, un distributeur ou un dropper se tourne vers le joueur qui le pose, d'après son regard ; vers le haut ou le bas seulement s'il se tient tout près (règle de Bedrock). Bedrock note à l'horizontale le côté opposé à la tête du piston : le serveur le lisait à l'envers, d'où des pistons posés dans le mauvais sens et qui ne bougeaient pas, alimentés par l'arrière. Les pistons des structures sont tournés de la même façon.
- **Ajouté** : « choisir le bloc » (clic molette, appui long sur mobile) prend en main l'objet du bloc visé : depuis la barre, depuis le sac (il passe dans la barre), ou créé en créatif (redstone pour la poudre, graines pour le blé, dalle pour une double dalle…).
- **Corrigé** : les sacs neufs reçoivent leur numéro (`bundle_id`) dès qu'ils arrivent dans l'inventaire ; sans lui, le jeu ne laissait rien y mettre ni en sortir. Un sac vidé garde son numéro.
- Plugins : tables de butin propres (`server.lootTables.register/unregister/exists/roll`), qui créent une table (`monplugin:tresor`) ou remplacent une table du jeu de même nom ; `monde:setLootTable(x, y, z, nom)` fait tirer une table au conteneur à sa première ouverture (gardé dans `loot_chests.txt`), et `s:loot` des générateurs accepte ces tables. Ornements d'armure de plugin : `server.trims.addPattern(nom, modèle)` et `server.trims.addMaterial(nom, objet, couleur)` ajoutent motifs et matières à la table de forgeron, envoyés au jeu avec ceux du jeu.
- Mondes du jeu d'avant la 1.2.13 (2018) : leurs blocs numérotés sont lus, en sous-chunks des versions 0 à 7 comme en « LegacyTerrain » (mondes d'avant la 1.0, 128 de haut). Chaque numéro et sa variante deviennent le bloc d'aujourd'hui (laine rouge, planches de bouleau, granite…), d'après la table de PocketMine-MP/BedrockData (CC0) intégrée au serveur. Un chunk réécrit par Basalt passe au format d'aujourd'hui.
- Lacs de surface dans le monde normal : environ un chunk sur 48 porte une mare d'eau (gelée en surface dans les biomes enneigés, jamais dans les déserts), un sur 200 un lac de lave bordé de pierre. Forme du jeu (quatre à sept ellipsoïdes), sur terrain à peu près plat, hors des océans, rivières, plages et structures ; ni arbre ni herbe dedans. Comme le terrain se régénère de la graine, les mondes déjà commencés reçoivent aussi ces lacs là où personne n'a construit.
- Archéologie : le pinceau tenu sur du sable ou du gravier suspect l'époussette (quatre étapes visibles) ; au dixième coup, le bloc rend un objet de la table du jeu selon l'endroit (pyramide du désert, puits du désert, ruines océaniques froides ou chaudes, ruines de piste communes ou, une fois sur dix, rares : tessons, modèles d'ornement, disque « Relic »…), redevient du sable ou du gravier, et le pinceau s'use. Laissé en plan deux secondes, le bloc se recouvre. Le puits du désert fait main a son bloc de sable suspect.
- Coffres-forts des chambres des épreuves : une clé des épreuves (une clé sinistre pour un coffre-fort sinistre) les ouvre, une fois par joueur et par coffre-fort ; le butin (table du jeu, plus riche pour le sinistre : cœur lourd, pomme dorée enchantée…) sort objet par objet. Ils s'allument quand un joueur qui n'y a pas eu droit approche à 4 blocs. Les joueurs servis sont gardés dans `vaults.txt`. Tables `archaeology_*` et `trial_vault*` visibles des plugins par `LootGenerateEvent`.
- Carte agrandie à l'établi : une carte entourée de huit papiers donne la même carte à l'échelle suivante (jusqu'à 1:16), comme à la table de cartographie.
- Redstone : capteur de lumière (son signal suit la lumière du ciel qui lui parvient, l'heure et la pluie, avec la formule du jeu, relu chaque seconde ; un clic l'inverse), cible (un projectile donne de 1 à 15 selon qu'il frappe près du centre de la face, pendant 8 ticks ou 20 pour une flèche ou un trident), coffre piégé (un niveau par joueur qui regarde dedans, fort vers le bloc dessous), crochets et fil de déclenchement (deux crochets face à face, jusqu'à 40 fils entre eux, s'accrochent ; quoi que ce soit sur le fil les alimente, jusqu'à dix ticks après ; un fil coupé les décroche). Le crochet se tourne vers la face cliquée.
- Difficulté : `difficulty` dans `server.properties` (`peaceful`, `easy`, `normal`, `hard` ou 0 à 3 ; `normal` par défaut), `/difficulty` en jeu et à la console, `server.getDifficulty()` / `server.setDifficulty()` pour les plugins. Le jeu la reçoit (il recevait toujours « facile »). Paisible : pas de monstres (ceux qui sont là disparaissent), ni patrouilles ni raids, la faim ne baisse pas et la vie remonte seule. Les coups des créatures suivent la difficulté (facile `min(d/2+1, d)`, difficile `× 1,5`), le ventre vide laisse 5 cœurs en facile et tue en difficile, un raid a 3, 5 ou 7 vagues, un villageois tué par un zombie se relève jamais, une fois sur deux ou toujours, le poison de l'araignée venimeuse et de l'abeille dure plus ou moins.
- Générateurs de monstres comme dans le jeu, tous et plus seulement ceux des structures : la créature et les réglages sont gardés dans le bloc (`EntityIdentifier`, `Delay`, `MinSpawnDelay`, `MaxSpawnDelay`, `SpawnCount`, `MaxNearbyEntities`, `RequiredPlayerRange`, `SpawnRange`), lus dans les mondes du jeu et enregistrés avec le monde. En créatif, un œuf d'apparition sur un générateur change sa créature, qui tourne aussitôt dans la cage ; un générateur posé à la main reste vide jusque-là et ne donne rien une fois cassé. L'attente se compte en ticks, joueur (hors spectateur) à portée ; les créatures naissent à `SpawnRange` blocs en losange, un étage près, avec la place pour leur taille et la lumière du jeu (noir pour les monstres, 11 au plus pour le blaze et le poisson d'argent, 7 au moins pour le poulet, le mouton, la vache et le lapin, de l'herbe sous le cochon), jusqu'à `MaxNearbyEntities` créatures pareilles dans 16 × 10 × 16 blocs. En paisible, aucun monstre ne sort. Les plugins voient ces naissances par `CreatureSpawnEvent` (annulable).
- Plugins : planificateur comme dans PocketMine. `self:getScheduler()` (ou `server.getScheduler()`) offre `scheduleTask`, `scheduleDelayedTask`, `scheduleRepeatingTask`, `scheduleDelayedRepeatingTask`, `cancelAllTasks` et `isQueued`, en ticks ; les tâches sont des classes héritées de `Task` (`onRun`, `onCancel`), des `ClosureTask(fonction)` ou de simples fonctions, et chaque planification rend un `TaskHandler` (`cancel`, `isCancelled`, `getTaskId`…). **Retiré** : `server.afterSeconds` et `server.everySeconds` (un plugin qui les appelle reçoit une erreur qui indique le remplaçant).
- Plugins : tâches asynchrones (`AsyncTask`) comme dans PocketMine. `server.getAsyncPool():submitTask(tâche)` fait tourner `onRun` sur un fil de travail, dans un Lua à part qui ne voit que la tâche ; `setResult`, `publishProgress`, `onProgressUpdate`, `onCompletion`, `onError`, `storeLocal` et `fetchLocal` comme dans PocketMine.
- Colonnes de bulles : elles poussent vers la surface (sable des âmes) ou tirent vers le fond (magma) les objets au sol et les créatures, plus fort au sommet de la colonne, d'où un objet est projeté hors de l'eau. Pour l'écoulement, une colonne est de l'eau immobile : elle s'écoule sur les côtés et se ramasse au seau ; un bloc s'y pose comme dans l'eau, et les bateaux y flottent.
- Sacs : un sac se range dans un autre ; il y pèse 4 parts plus son contenu. Un sac ne peut pas se contenir lui-même (ni contenir deux fois le même). Le jeu reçoit aussi le contenu des sacs rangés dans un sac.
- Copie d'un livre écrit à l'établi : le livre et des livres et plumes donnent autant de copies, l'original reste dans la grille ; la copie d'une copie ne se copie plus. La génération du livre (original, copie, copie de copie) est gardée avec l'objet et montrée par le jeu, et lue dans les mondes du jeu.
- Copie d'une carte à l'établi : une carte remplie et des cartes vierges donnent autant de cartes qui montrent la même chose.
- Retiré : `windows/Capturer-les-donnees.cmd`, qui demandait un serveur officiel en RakNet (les versions 1.27 n'en ont plus) ; les données du jeu sont tirées automatiquement par bedrock-data.
- Sous-sol du monde normal comme dans les versions récentes du jeu : nappes d'eau à leur propre niveau dans les grottes (et de lave en profondeur), séparées des grottes sèches par des parois ; filons de cuivre dans le granite (y 0 à 50) et de fer dans le tuf (y -60 à -8), avec des blocs de minerai brut ; minerais répartis comme dans le jeu depuis la 1.18 (charbon jusqu'en haut des montagnes, fer en deux pics vers y 16 et 232, diamants surtout tout en bas et souvent cachés de l'air, or en plus dans les badlands, gros cuivre dans les grottes de concrétions) ; géodes d'améthyste (basalte lisse, calcite, améthyste bourgeonnante, bourgeons et amas) ; ravins. Les grottes sont garnies selon leur biome : mousse, azalées, lianes à baies lumineuses, sporanges, dendrelles et mares d'argile des grottes luxuriantes ; stalactites, stalagmites et blocs de concrétion ; sculk, capteurs, hurleurs et catalyseurs du deep dark ; lichen lumineux ailleurs. Les grottes luxuriantes et de concrétions, jusque-là presque introuvables, occupent chacune un dixième environ du sous-sol. Comme le terrain de Basalt se régénère de la graine, un monde déjà commencé reçoit ce nouveau sous-sol partout (les blocs changés par les joueurs restent) ; les chunks enregistrés d'un monde du jeu restent tels quels.
- Spéléothèmes : posés sous un bloc ils pendent, dessus ils montent, et chaque colonne prend ses épaisseurs (pointe, tronc, milieu, base ; deux pointes se rejoignent). Une stalactite qui perd son appui tombe, blesse ce qu'elle frappe (selon la hauteur, 40 au plus) et se brise en objets ; tomber sur une stalagmite fait deux fois plus mal. Sous un bloc de spéléothème couvert d'eau, une stalactite s'allonge ou fait pousser une stalagmite, et elle remplit d'eau ou de lave le chaudron dessous.
- Colonnes de bulles : dans l'eau, au-dessus du sable des âmes (elles montent) ou d'un bloc de magma (elles descendent), posées et retirées quand la source ou l'eau changent.
- Magnétite : une boussole utilisée dessus devient une boussole de magnétite qui la vise (elle tourne si la magnétite disparaît) ; gardé dans `lodestones.txt`.
- Lutrin : le livre se reprend (bouton « Prendre le livre » ou un coup sur le lutrin), sans casser le lutrin.
- Sacs (et sacs de couleur) : on y range des objets depuis l'inventaire, 64 parts au plus (un objet vaut 64 divisé par sa taille de pile) ; utilisés dans le vide, ils se vident devant le joueur. Leur contenu suit le sac partout et est gardé dans `bundles.txt`.
- Table de cartographie : une carte et du papier l'agrandissent (échelle suivante, jusqu'à 1:16, centrée sur la grille du jeu), une carte vierge la copie, une vitre la verrouille (son dessin ne change plus) ; sans rien, le nom tapé la renomme. Les cartes gardent leur échelle et leur verrou dans `maps.txt`, et sont dessinées à leur échelle.
- Wagonnets à TNT (un rail déclencheur alimenté les amorce : explosion 4 secondes plus tard), à coffre (27 cases) et à entonnoir (5 cases : il tire du conteneur au-dessus et ramasse les objets, sauf sur un rail déclencheur alimenté). Un clic droit ouvre leur contenu ; les entonnoirs les vident et les remplissent ; ce qu'ils portent tombe quand on les casse. Gardés dans `carts.txt`, avec leur contenu.
- Porte-armures et wagonnets : les objets nommés, les livres écrits et les cartes gardent leur nom et leurs données dans `fixtures.txt` et `carts.txt`.
- Rail détecteur : alimenté tant qu'un wagonnet est dessus (et une seconde après). Crafter : ses cases désactivées sont gardées (`crafters.txt`), les entonnoirs et droppers n'y mettent rien, et remplissent d'abord la case la moins pleine.
- Redstone : la poudre s'éteint maintenant quand sa source disparaît sans être cassée directement (levier, torche ou bloc de redstone qui tombe faute d'appui, explosion, eau…). Le monde note chaque bloc changé, par n'importe quel chemin, et la redstone les relit tous.
- Cartes : une carte vierge utilisée devient une carte des 128 × 128 blocs alentour (grille du jeu), dessinée d'après le monde avec les couleurs de la carte du tableau de bord et redessinée toutes les 5 secondes quand on la tient. Gardées dans `maps.txt`.
- Armures de cuir teintes : une pièce et des teintures à l'établi, couleurs mélangées comme dans le jeu ; la couleur reste avec l'objet dans toutes les sauvegardes.
- Crafter : son écran s'ouvre (grille de 3×3) ; à chaque impulsion de redstone, il fabrique ce que dessine sa grille, en prend un objet par case, et pousse le résultat devant lui, dans un conteneur ou au sol.
- Balise : son écran s'ouvre ; payée d'un lingot ou d'une gemme, elle donne les effets que sa pyramide permet (vitesse et célérité au niveau 1, résistance et saut au 2, force au 3, régénération ou effet renforcé au 4), aux joueurs à 10 + 10 × niveaux blocs, si son faisceau voit le ciel. Gardée dans `beacons.txt`.
- Livre et plume : les pages écrites sont gardées (jusqu'à 50 pages de 256 caractères), avec l'objet, dans l'inventaire, les coffres et les créatures ; signé, il devient un livre écrit au nom du joueur. Posé sur un lutrin, le livre montre ses pages. Les livres des mondes du jeu gardent leurs pages.
- Fusées tirées du sol : un clic sur un bloc lance la fusée, qui monte en accélérant puis éclate.
- Wagonnets : posés sur un rail, ils roulent (virages, pentes où ils prennent de la vitesse, 0,4 bloc par tick au plus) ; le rail de propulsion alimenté les pousse et éteint les freine, le rail déclencheur alimenté fait descendre le passager. Un clic droit y fait monter, un joueur à pied les pousse, trois coups les cassent. Gardés dans `carts.txt`. Les rails posés se raccordent à leurs voisins (droits, montants, virages pour le rail simple).
- Porte-armures : posés tournés vers le joueur, ils portent l'armure et tiennent l'objet qu'on leur donne d'un clic droit ; la main vide les reprend, accroupi elle change leur pose. Tableaux : accrochés sur le flanc d'un bloc, au hasard parmi les plus grands qui tiennent ; ils tombent d'un coup ou quand leur mur disparaît. Les deux sont gardés dans `fixtures.txt`.
- Plantes qui poussent d'elles-mêmes : bambou (jusqu'à 16 de haut, feuilles et tige épaissie), pousse de bambou, varech, lianes, cacao, fleur de chorus, lianes des grottes (avec baies lumineuses), lianes torses et pleureuses du Nether ; les champignons gagnent les coins sombres ; l'améthyste bourgeonnante fait naître et grandir ses bourgeons jusqu'à l'amas. Se coupe par `gameplay.crop-growth` (sauf champignons et améthyste).
- Les coraux (blocs, plantes, éventails) meurent sans eau autour d'eux. Une éponge posée boit l'eau alentour (65 blocs, 6 de rayon) et devient mouillée.
- Flèches à potion : huit flèches et une potion persistante à l'établi ; tirées à l'arc, elles donnent l'effet de la potion pour un huitième de sa durée.
- Cadres et cadres lumineux : un objet s'y pose d'un clic droit, tourne d'un huitième de tour à chaque clic, et tombe d'un coup ; il est rendu quand on casse le cadre.
- Masse : 6 de dégâts, et le coup écrasé en retombant (4 par bloc de chute pour les trois premiers, 2 pour les cinq suivants, 1 au-delà), qui amortit la chute.
- Outils sur les blocs : la hache écorce les bûches, bois, tiges, hyphes et blocs de bambou ; sur le cuivre, elle ôte la cire ou gratte un stade d'oxydation. La pelle trace un chemin (herbe, terre, mycélium, podzol) et éteint un feu de camp. Le rayon de miel cire le cuivre. Le cuivre (blocs, dalles, escaliers, portes, trappes, grilles, ampoules, coffres, lanternes, paratonnerres…) s'oxyde de lui-même, plus lentement près d'un cuivre plus jeune, comme dans le jeu.
- Élytres : le vol plané est accepté (contrôle des déplacements et du vol, pas de dégâts de chute en vol), montré aux autres joueurs, et use les élytres d'un point par seconde ; usées, elles cessent de porter. Une fusée utilisée en vol pousse le joueur dans le sens du regard pendant sa combustion.
- Totem d'immortalité : tenu en main ou en seconde main, il sauve d'une mort (sauf le vide et `/kill`), avec un demi-cœur, régénération II, absorption II et résistance au feu.
- Étiquette : une étiquette renommée à l'enclume donne son nom à une créature, qui ne disparaît plus.
- Blocs qui servent d'un clic droit : chaudron (seaux d'eau, de lave et de neige poudreuse, seau vide, flacon et bouteille d'eau), composteur (chances du jeu, poudre d'os quand il est plein), juke-box (le disque joue, ressort d'un clic, tombe quand on le casse), pot de fleurs (fleurs, pousses, champignons, fougères, cactus, bambou, azalées…), gâteau (une part si l'on a faim, bougie plantée dans un gâteau entier), feu de camp (quatre aliments cuisent en 30 secondes et en sautent cuits), bloc musical (un clic monte la note ; l'instrument dépend du bloc dessous, la redstone joue la note réglée), ancre de réapparition (pierre lumineuse ; point de réapparition au Nether, explosion ailleurs, une charge par retour), lutrin (on y pose un livre). Le briquet et la boule de feu allument bougies, gâteaux à bougie et feux de camp éteints.
- Nether : portails en ruine, comme dans le jeu (même grille qu'à la surface, posés entre y = 32 et 100 sur le premier sol, ou sur la lave) : cadre d'obsidienne et d'obsidienne pleureuse à moitié écroulé, debout, couché ou géant, sur un socle troué de pierre noire, de briques, de magma et de lave, avec un bloc d'or et un coffre (butin des portails en ruine). `/locate structure ruined_portal` depuis le Nether.
- Structures de la surface : monuments océaniques dans les océans profonds (ailes, corps de trois étages, penthouse, huit blocs d'or au cœur, éponges mouillées ; trois grands gardiens, et des gardiens qui naissent dans leur eau), cabanes de sorcière dans les marais (une sorcière et un chat noir ; des sorcières y naissent la nuit), trésors enfouis sous les plages (toujours le cœur de la mer), puits du désert, donjons sous terre (générateur de zombies, squelettes ou araignées, un ou deux coffres). Les pillards naissent autour des avant-postes. `/locate structure monument`, `swamp_hut`, `buried_treasure`.
- Sans les plans officiels du jeu (`structures/`), les épaves, ruines océaniques, igloos (avec leur laboratoire caché une fois sur deux), portails en ruine, fossiles et manoirs des bois (vindicateurs et évocateurs) existent quand même, faits à la main, et `/locate` les trouve.
- Mondes du jeu : le Nether et l'End d'un monde du jeu ne sont plus copiés dans des mondes à part ; `<nom>_nether` et `<nom>_the_end` lisent et écrivent leur dimension directement dans la base du monde d'origine, qui garde donc tout ce qui change. Leurs créatures sont reprises (avant, seules celles du monde normal l'étaient, et celles du Nether pouvaient apparaître dans le monde normal).
- Mondes du jeu : les créatures reprises sont réécrites dans la base du monde quand Basalt enregistre, à la place des originales ; les entités que Basalt ne gère pas (cadres, supports d'armure…) restent telles quelles. Les entités d'un ancien format (liste par chunk) sont d'abord rangées comme aujourd'hui.
- Mondes du jeu d'avant la 1.18 : leurs biomes sont lus (« Data2D »), et sous y = 0 le sous-sol généré remplace le vide, comme le fait le jeu ; l'ancien fond de bedrock laisse place au terrain.
- Mondes : un sous-chunk de plus de 256 blocs différents est lu et modifié sans perte (avant, les blocs au-delà du 256e étaient confondus).
- Redstone (première version) : poudre (le signal perd 1 par bloc, monte et descend les marches), torches (inverseur, horloge qui grille), répéteurs (délai de 1 à 4, verrouillage, impulsions allongées), comparateurs (comparer, soustraire, lecture des coffres et autres conteneurs), leviers, boutons, plaques de pression (bois, pierre, or et fer selon ce qui est posé dessus), blocs de redstone, observateurs. Elle actionne les lampes, les portes, trappes et portillons (fer compris), la TNT, les pistons et pistons collants (12 blocs au plus, l'obsidienne et les blocs à données les arrêtent), les rails de propulsion et d'activation, les blocs musicaux, les distributeurs (objets, TNT, seaux d'eau et de lave) et les droppers. Un clic change le délai d'un répéteur et le mode d'un comparateur. Les pistons, observateurs, distributeurs et droppers se posent tournés vers le joueur, y compris vers le haut ou le bas. Se coupe par `gameplay.redstone`.
- Entonnoirs : ils font passer les objets d'un conteneur à l'autre (un toutes les 8 ticks, fours compris), ramassent ce qui tombe dessus, et s'arrêtent quand ils sont alimentés.
- Le Nether jouable sans plugin, comme dans le jeu. Le portail du Nether mène au Nether du monde (`<monde>_nether`, créé au premier passage avec la même graine, ou repris d'un monde du jeu) à un huitième de la distance au centre, et en revient huit fois plus loin. On ressort par le portail le plus proche (128 blocs à la surface, 16 au Nether ; ceux qu'on allume sont retenus dans `portails.txt`), sinon par un portail neuf posé sur un sol dégagé, ou sur une plateforme d'obsidienne creusée dans la roche. La mort au Nether ramène au lit ou au point d'apparition du monde d'origine.
- Nether : les forteresses sont refaites et réparties comme dans le jeu, sur la même grille que les bastions (une case de 27 chunks, deux forteresses pour trois bastions). Une forteresse est un réseau de ponts entre des carrefours, avec piliers jusqu'à la roche, bouts de pont brisés, un château de couloirs fermés à fenêtres de barrières, une salle aux verrues du Nether, des coffres, et un ou deux trônes avec leur générateur de blazes. Blazes et wither squelettes apparaissent dans toutes ses pièces.
- Nether : vestiges de bastion, les quatre sortes du jeu (logements, écuries des hoglins, salle du trésor, pont), en pierre noire polie, fendue et dorée, avec de l'or, leurs coffres et leurs butins (logements, pont, écuries, trésor : lingot de netherite, débris antiques…), deux générateurs de cubes de magma et un fossé de lave dans la salle du trésor. Piglins, brutes et hoglins y sont posés quand on découvre le chunk. Fossiles d'os dans la vallée des âmes.
- `/locate structure fortress` et `/locate structure bastion_remnant` depuis le Nether.
- L'End jouable sans plugin, comme dans le jeu. Forts (strongholds) en anneaux autour du centre du monde, avec couloir à autel, carrefour, bibliothèque, prison et salle du portail (douze cadres, bassin de lave, générateur de poissons d'argent) ; `/locate structure stronghold`. L'œil de l'Ender lancé dans le vide vole vers le fort le plus proche, puis retombe ou se brise. Le portail de l'End mène à l'End du monde (`<monde>_the_end`, créé au premier passage avec la même graine) sur une plateforme d'obsidienne ; le portail de retour et la mort dans l'End ramènent au lit ou au point d'apparition. Chaque dragon vaincu ouvre une passerelle (gateway, vingt au plus) vers les îles lointaines, à franchir en la touchant ou d'une perle. Les îles lointaines sont plus vastes, avec de vrais arbres de chorus, des cités de l'End (tours, ponts, coffres, shulkers) et, une fois sur deux, un navire avec son élytre dans un cadre, une tête de dragon et deux coffres ; `/locate structure end_city` depuis l'End. Deux piliers de l'île centrale ont une cage de barreaux de fer. Le fruit de chorus téléporte. `PlayerPortalEvent` devient annulable et connaît `"gateway"`.
- Outil de capture (version 22) : les serveurs officiels 1.27 et suivants, qui n'écoutent plus en RakNet, sont capturés par NetherNet (signalisation locale `/v1/join`, offre signée par la clé du login, sans chiffrement du jeu par-dessus). RakNet reste essayé d'abord pour les versions précédentes.
- Données du jeu : tous les fichiers de `data/` (objets, composants, recettes, entités, biomes, correspondance blocs/objets, propriétés des blocs) sont maintenant tirés du serveur officiel par le dépôt bedrock-data, à chaque version, préversions comprises. L'installation et la mise à jour les téléchargent dans `data/<protocole>/` avec la palette des blocs ; ceux de la version stable la plus récente remplacent ceux livrés avec Basalt.
- Versions du jeu : un protocole publié par bedrock-data est accepté sans nouvelle version de Basalt (`versions.max-protocol: auto`, nouvelle valeur par défaut ; un `basalt.yml` existant garde son numéro), avec son nom ; son encodage est supposé identique au dernier protocole connu, et le journal le signale au démarrage.
- Commandes : `Type:setChoices(liste)` change en cours de route les choix d'un type d'argument. Les joueurs connectés reçoivent maintenant la nouvelle liste des commandes dès qu'un plugin en inscrit une ou en change les arguments (avant, seulement à la connexion).
- Commandes en classe : `Arg.type({ base ou choices, parse })` crée un type d'argument à soi, dont la fonction transforme le mot tapé en la valeur reçue par `execute`.
- Plugins en classe : les commandes sont des objets d'une classe héritée de `Command`, avec les arguments du jeu (`addOverload(Arg.block("bloc"), Arg.int("rayon"):optional())`), inscrits par `getCommandMap():register(...)` ; `execute(sender, args)` reçoit les arguments par leur nom, déjà convertis. `onCommand` est retiré de `PluginBase`. EasyEdit est passé à ce système : ses commandes ne sont plus dans son `plugin.yml`.
- Plugins : `event:setCancelled(...)` est retiré ; il reste `event:cancel()` et `event:uncancel()`. L'appeler lève une erreur qui indique par quoi le remplacer.
- Plugins en classe : les événements vont obligatoirement dans un écouteur, une classe héritée de `Listener` inscrite par `registerEvents`. La classe du plugin (`PluginBase`) n'en écoute plus aucun, et le signale au chargement si elle en contient.
- Plugin d'exemple EasyEdit 1.1.0 : réécrit comme une classe héritée de `PluginBase`, avec la baguette en classe d'écouteur et toutes les commandes reçues par `onCommand`. Mêmes commandes, même comportement.
- Plugins à la façon de PocketMine : le fichier principal peut rendre une classe héritée de `PluginBase` (`onLoad`, `onEnable`, `onDisable`, `onCommand`, événements, `getLogger`, `getConfig`, `getScheduler`, `getServer():getPluginManager():registerEvents`, `Main.getInstance()`). `config.yml` accepte des sections en retrait.
- Plugins : `class()` pour écrire des classes avec héritage (`class(Parente)`, `init`, `Classe.super`, `objet:is(Classe)`), et `server.registerEvents` accepte un objet : les méthodes de sa classe et de ses parentes sont branchées.
- Plugins : les requêtes à MySQL et à MongoDB ne bloquent plus le plugin. Chaque écouteur, commande et minuterie tourne dans une coroutine ; une requête la met en pause, le plugin continue, et elle reprend quand la réponse arrive. Chaque connexion a son propre fil. `server.async(fonction)` pour le code lancé au chargement.
- Plugins : bases MySQL/MariaDB (`server.database.mysql`, mêmes fonctions que SQLite) et MongoDB (`server.database.mongodb`, par collections : `find`, `findOne`, `insert`, `update`, `delete`, `count`). Clients écrits pour Basalt, sans bibliothèque à installer ; connexion en clair seulement (pas de TLS). Nouveau réglage `plugins.database-hosts` : les serveurs de bases de données qu'un plugin protégé peut joindre en plus de la machine elle-même.
- Plugins : bases de données SQLite. `server.database.sqlite(nom)` ouvre `plugin_data/<plugin>/<nom>.db` ; `db:query`, `db:queryOne`, `db:execute`, `db:transaction`, `db:close`, avec les valeurs passées par des `?`. La bibliothèque SQLite de la machine est chargée à l'exécution, comme Lua.
- Pièces de skin : l'os `cape` du personnage est retourné d'un demi-tour, comme dans le jeu ; une pièce accrochée à `cape` (des ailes) se soulève vers l'arrière.
- Skins de plugin : le joueur figure dans sa propre liste des joueurs, son changement de skin lui arrive sous cet identifiant, et le skin est annoncé comme imposé par le serveur (comme le fait PocketMine). Une créature de passage posée sur un joueur disparaît quand son porteur meurt ou part.
- Plugins : pièces de skin (`joueur:addSkinPart`, `removeSkinPart`, `clearSkinParts`, `canWearSkinParts`) pour ajouter chapeaux et ailes au skin du joueur. `server.entities.spawn` rend la créature, `monde:getEntities(sorte)` liste celles d'un monde, `joueur:isFlying()` et `isOnGround()`. Une créature mise en selle par un plugin dès son apparition donne bien sa vitesse au cavalier.
- Plugins : `PlayerMountEvent` et `PlayerDismountEvent` (toute descente, y compris par le bouton du jeu), et `joueur:isRiding()`.
- Plugins : `creature:setPersistent(false)` pour une créature qui ne doit pas être enregistrée dans le monde (familier, cosmétique). Le nom affiché d'un joueur (`setDisplayName`) passe de 32 à 64 caractères.
- Plugins : une cape donnée par `joueur:setCape` à un joueur dont le skin vient du créateur de personnage est maintenant annoncée avec un skin ordinaire, le jeu ne montrant pas de cape sur un skin « persona ».
- Plugins : `creature:rideOn(joueur, place)` pose une créature sur un joueur (tête, épaule…), `creature:rideOn(nil)` la repose à terre.
- Plugins : skins, capes et formes sur mesure. `joueur:setSkin`, `setCape` et `resetSkin`, `server.setNpcSkin` ; les fichiers sont dans `resources/skins/` et `resources/capes/` du plugin (PNG, avec un `.geo.json` facultatif pour la forme). Le joueur et ceux qui le voient reçoivent le changement sans réapparition. Son, barre de boss et tableau latéral sont réécrits d'après la disposition du protocole 2225 (ils étaient mal formés).
- Plugins : `joueur:setBossBar` et `clearBossBar`, `PlayerMoveEvent` (au changement de bloc). Un familier (`creature:follow`) est enregistré avec la créature, un joueur mis en selle par `creature:setRider` dirige n'importe quelle créature, et la zone de coups d'un joueur suit sa taille (`setScale`). Si le jeu refuse un des paquets de son, de titre, de tableau latéral ou de barre de boss, le serveur cesse de l'envoyer.
- Plugins, suite : option `enchants` des objets donnés, `joueur:setScale`, `joueur:setSidebar` et `clearSidebar`, événements `PlayerToggleSneakEvent`, `PlayerJumpEvent`, `NpcInteractEvent` et `PluginMessageEvent`, `event:setFormat` du chat, `server.lookNpc`, `creature:teleport`, `creature:follow`, `creature:setRider`, `server.sendPluginMessage` et `server.dispatchCommand`.
- Plugins, de quoi faire des cosmétiques : `joueur:spawnParticle` et `monde:spawnParticle`, `joueur:playSound` et `monde:playSound`, `joueur:sendTitle`, `joueur:sendActionBar`, `joueur:clearTitle`, `joueur:getArmor`, `joueur:setArmor`, et `joueur:getXuid` (identifiant stable d'un joueur).
- `players.position-budget` (900 par défaut, 0 : sans limite) et `players.close-range` (24 blocs) règlent la finesse du suivi des autres joueurs : un serveur de combat en masse peut monter le budget pour que tout le monde reste fluide, au prix du débit.
- Positions des autres joueurs : réglées par un budget (900 par seconde et par joueur). Les voisins à moins de 24 blocs sont suivis 20 fois par seconde (10 au-delà de 16 voisins), ceux à moins de 64 blocs de 3 à 10 fois, les lointains au moins une fois toutes les 2 secondes. Un joueur n'est jugé en retard qu'à partir de 256 Ko en attente (96 avant) : l'arrivée du terrain suffisait à ralentir ses positions.
- Au-delà de 200 joueurs, les nouveaux objets au sol ne sont montrés qu'à 32 blocs.
- Foule : les positions des autres joueurs sont envoyées selon la distance (voisins à pleine cadence, joueurs à moyenne distance et lointains moins souvent, d'autant moins qu'ils sont nombreux). À mille joueurs au même endroit, elles pesaient plus de la moitié de ce que le serveur envoyait. Au-delà de 200 joueurs, créatures et projectiles sont aussi rafraîchis moins souvent.
- Réseau sous forte charge : un fil NetherNet en retard traite huit fois plus d'ordres par tour (il plafonnait à 27 000 par seconde avec 330 sessions, et les paquets attendaient), et le réglage automatique prend plus de fils quand la machine a assez de cœurs (4 au lieu de 3 sur 6 cœurs).
- Rapport de mesures : une section « Ce que le serveur envoie » donne, par type de paquet, le volume envoyé et les Ko/s par joueur.
- Objets au sol avec beaucoup de joueurs : le ramassage et le vieillissement ne comparent plus chaque objet à chaque joueur, et l'affichage est réparti sur dix ticks au lieu de tomber d'un coup.
- Joueurs dont le jeu ou la connexion ne suit plus : le serveur leur envoie moins au lieu d'empiler des données périmées (positions des autres 4, 2 puis 1 fois par seconde, terrain et nouveaux objets en pause), et coupe la liaison au-delà de 6 Mo en attente au lieu de 16. La mémoire ne gonfle plus avec des centaines de connexions lentes. `/timings report` indique combien de joueurs sont en retard.
- Objets au sol : leurs déplacements partent un tick sur deux.
- Rapport de mesures : « faim et sommeil » est détaillé (projectiles, orbes, feuilles, lits et décor).
- Pluie et neige : la neige qui se pose, la glace et les chaudrons qui se remplissent sont calculés par zone occupée et non par joueur (étape lente avec des centaines de joueurs).
- L'eau éteint les flammes : un feu qui a de l'eau au-dessus ou à côté s'éteint dans la demi-seconde.
- Monde venu du jeu : les murets, barrières, vitres et barreaux enregistrés sans liaison (monde d'une ancienne version, ou converti) sont reliés à leurs voisins à la lecture du chunk, y compris d'un chunk à l'autre. Ceux que le jeu a déjà reliés ne sont pas touchés.
- Orage : la foudre est tirée par zone occupée et non plus par joueur. Une foule au même endroit ne multiplie plus les éclairs.
- Les joueurs simulés entrés avec `bot-key` ne comptent plus dans la limite de connexions par adresse : un vrai joueur de la même adresse peut entrer (le jeu affichait « monde plein »).
- Un coffre (ou tout autre écran) que le jeu refuse d'ouvrir ne bloque plus le joueur : le serveur l'oublie dès que le jeu signale le refus, et au plus tard au clic suivant sur un bloc, une créature ou à l'ouverture de l'inventaire. Il fallait se reconnecter.

## [0.1.2] — 2026-11-30

- Si un port du serveur est déjà pris au démarrage (signalisation, NetherNet, API de gestion), le serveur le dit et s'arrête, au lieu de rester ouvert à moitié.
- Le contenu expérimental du jeu (escaliers et dalles de laine et de béton, contenu « Drop 4 of 2026 ») n'apparaît plus dans le menu créatif : le jeu l'affichait sans image ni nom. `server.experiments` (vide par défaut) annonce une ou plusieurs expériences aux joueurs, par exemple `y_2026_drop_4`, et laisse alors ce contenu dans le menu.
- Bouclier : la hache d'un vindicateur ou d'un piglin barbare l'abat cinq secondes, comme celle d'un joueur, avec le voile d'attente sur l'objet.
- Sauter dans l'herbe haute ou les fleurs compte comme être en l'air : les coups critiques y passent, et la chute n'est plus arrêtée un bloc trop tôt.
- Coups critiques : comptés dès que le joueur est sous le sommet de son saut, comme dans le jeu (certains étaient manqués).
- Corne de chèvre : le premier clic après la fin du voile d'attente joue bien l'air (il pouvait être perdu).
- Perle de l'Ender : elle se lance, amène son lanceur là où elle tombe (cinq points de dégâts de chute, bruit de téléportation au départ et à l'arrivée), avec une seconde d'attente voilée sur l'objet ; une fois sur vingt, une endermite en sort.
- Boules de neige et œufs se lancent : aucun dégât (trois au blaze pour la neige), la cible réagit au coup ; l'œuf se brise et donne un poussin une fois sur huit.
- Les lancers à la main (fioles, perle, neige, œuf, charge de vent) font le bruit du jeu, et la charge de vent montre son attente sur l'objet.
- Journal de la console en anglais quand `server.language` n'est pas le français : environ 250 lignes sont traduites (démarrage, joueurs, mondes, plugins, packs, API, erreurs), et les niveaux s'écrivent `WARNING` et `ERROR`. Une ligne sans traduction reste en français.
- Contrôle du vol, à l'essai (`players.fly-check`, coupé par défaut) : un joueur en survie qui tient en l'air sans raison est ramené au dernier endroit où il avait pied. Lévitation, chute lente, élytres, montures et poussées du serveur sont laissés tranquilles.
- Coups critiques : un coup porté en retombant d'un saut fait moitié de dégâts en plus, avec les étoiles sur la cible (`critical-hits` dans la section `gameplay`).
- Le bouclier pare : accroupi depuis un quart de seconde, bouclier en main ou en seconde main, les coups venus de face ne passent plus (créatures, joueurs, flèches, boules de feu, explosions). Le bouclier s'use des dégâts arrêtés, et une hache l'abat pour cinq secondes (`shields` dans la section `gameplay`). Les autres joueurs voient le bouclier levé, et un coup paré ne repousse pas.
- Contrôle des murs, à l'essai (`players.wall-check`, coupé par défaut) : un joueur dont les pieds entrent dans un bloc plein est replacé où il était. Celui qui s'y trouve déjà (sable tombé, piston) peut en sortir.
- Tableau de bord en anglais : il suit la langue du navigateur, et un bouton FR / EN en haut de la page permet de choisir (le choix est gardé dans le navigateur).
- Messages de mort plus précis : la lave, les flammes, le flétrissement, la foudre, la flèche, la boule de feu, le trident, l'explosion et le cri du warden ont chacun le leur, et une arme qui porte un nom est citée.
- La glace et la couche de neige fondent près d'une lumière vive (torche, lave, feu de camp), jamais au soleil (`melting` dans la section `gameplay`).
- Les potions jetées agissent sur les créatures : soin et dégâts (inversés pour les morts-vivants), poison, flétrissement, régénération. Une potion persistante laisse un nuage de trente secondes.
- Marchand ambulant : il arrive de temps en temps près d'un joueur avec deux lamas, propose six offres, et repart au bout de quarante minutes.
- Les fermiers récoltent les cultures mûres des environs et les replantent.
- Corne de chèvre : le voile d'attente s'affiche sur l'objet pendant les sept secondes du délai.
- Tests de charge depuis une autre machine : `players.bot-key` règle une clé ; les joueurs simulés qui la présentent entrent sans compte Xbox, avec un pseudo en « Bot ». Vide par défaut : personne.
- Sécurité : les demandes de connexion sont limitées par adresse (quatre fois `max-connections-per-ip` par 30 secondes), pour qu'une seule machine ne remplisse pas la file des liaisons en préparation.
- Sécurité : un jeton d'API vide n'est jamais accepté, même si un fichier de jeton venait à être vide.

## [0.1.1] — 2026-11-29

- **Meule.** Un objet enchanté y perd ses enchantements (pas ses malédictions) et rend de l'expérience ; deux objets pareils s'y réparent l'un l'autre ; un livre enchanté redevient un livre.
- Sons des ateliers : enclume, meule, tailleur de pierre, table de forgeron, table d'enchantement.
- **Corrigé : un outil usé paraissait neuf après avoir été déplacé** dans un atelier (enclume, meule…). La réponse du serveur annonçait une usure nulle ; le jeu ne proposait alors plus de le réparer.
- **Corrigé : le coffre d'une monture rendait les objets neufs.** Un outil usé, enchanté ou renommé rangé sur un âne, une mule ou un lama en ressort tel qu'il y est entré, et tombe tel quel si la monture meurt (les anciennes sauvegardes restent lisibles).
- **Corrigé : objets « collés » à la souris.** Après une demande refusée ou la fermeture d'un écran, le jeu pouvait garder à la souris un objet que le serveur avait déjà rangé : plus rien ne se déplaçait. La souris est maintenant vidée des deux côtés.
- **Corrigé : les blocs pris au menu créatif ne s'empilaient pas** avec les mêmes blocs venus d'ailleurs (un coffre du menu contre un coffre de `/give`).
- **Corrigé : impossible de poser un objet dans la seconde main depuis l'inventaire.** Le serveur acceptait le dépôt mais répondait avec un mauvais numéro de case, et le jeu l'annulait.
- **Bouclier à bannière.** À l'établi, un bouclier et une bannière donnent un bouclier qui porte la couleur et les motifs de la bannière, et les garde partout. Un bouclier enchanté garde ses enchantements, et un bouclier décoré peut encore être enchanté ou réparé à l'enclume.
- `/enchant` sait enchanter un bouclier décoré (solidité, raccommodage, disparition) et refuse une bannière.
- **Copie de bannière.** À l'établi, une bannière à motifs et une bannière vierge de la même couleur donnent deux bannières à motifs.
- **Corrigé : une tête ou une bannière posée apparaissait d'abord mal tournée** (de face, ou sans couleur), puis se corrigeait une demi-seconde après. Ses données partent maintenant dans le même tick, juste après le bloc.
- **Corrigé : l'enclume se posait dans le mauvais sens** (pointée vers le joueur au lieu d'être en travers de son regard).
- **Ce que tient un joueur, vu par les autres.** L'objet en main brille s'il est enchanté, et la seconde main est maintenant montrée : un bouclier y apparaît, avec sa bannière.
- **Corrigé : un objet au sol portant cinq enchantements en perdait au redémarrage** du serveur (la moitié haute du nombre était écartée à la relecture).
- **Sécurité : un bloc dur ne se casse plus d'un coup hors créatif.** Le serveur vérifie que le joueur l'a miné le temps qu'il faut (large marge) ; un jeu modifié qui casse tout autour de lui est refusé. Réglage `players.break-check` (activé par défaut).
- **Sécurité : les paquets relayés aux autres joueurs sont vérifiés.** Le geste du bras n'est renvoyé que s'il a la forme que le jeu lui donne, et le bruit de frappe est refait par le serveur : un paquet fabriqué ne peut plus faire quitter la partie aux joueurs voisins.
- **Sécurité : un panneau ne se réécrit que si le serveur en a ouvert l'éditeur** chez ce joueur ; son texte est nettoyé (quatre lignes, 256 caractères, pas de code de couleur hors opérateurs).
- Les noms d'objets sont retrouvés par table : renommer sans fin ne ralentit plus le serveur.
- Le nom d'un joueur est affiché en permanence au-dessus de sa tête, pas seulement quand on le vise.
- Installateur Windows traduit : anglais par défaut, français au choix (`-Lang fr`, la variable `BASALT_LANG`, ou la question posée une fois ; le choix est gardé).
- **Coffres partagés.** Plusieurs joueurs peuvent ouvrir le même coffre, tonneau, four, entonnoir… en même temps : chacun voit aussitôt ce que l'autre y change (avant, le second joueur était refusé). De même pour le coffre d'une monture et les inventaires libres des plugins.
- **Corrigé : les livres enchantés du menu créatif étaient vides.** Le serveur créait le livre sans ses enchantements ; l'enclume n'avait alors rien à poser.
- **Enclume.** Renommer un objet, le réparer avec sa matière (un quart de solidité par unité), unir deux objets pareils, poser les enchantements d'un livre, contre des niveaux.
- Enclume, comme dans le jeu : chaque passage alourdit le suivant (1, 3, 7, 15… niveaux de plus, jusqu'à « trop cher »), et l'enclume s'abîme à l'usage — ébréchée, très abîmée, puis elle casse.
- Les araignées fuient un tatou déroulé à six blocs.
- **Nom et description propres à un objet.** Un objet garde le nom donné à l'enclume, et une description (« lore »), partout : inventaire, coffres, objets au sol, sauvegardes (les anciennes restent lisibles). Commandes d'opérateur sur l'objet tenu : `/itemname <nom>` et `/lore <ligne 1|ligne 2>` (codes de couleur permis ; sans texte, le nom ou la description est retiré).
- Plugins : `joueur:give` et `joueur:setItemInHand` acceptent des options `{ name = …, lore = { … } }` pour donner un objet nommé, avec sa description.
- Plugins : le nom et la description d'un objet se lisent — `joueur:getItemInHandName()`, `joueur:getItemInHandLore()`, et dans les événements `event:getItem().customName` et `.lore`. Un plugin peut ainsi reconnaître un objet nommé.
- **Métier à tisser.** Une bannière, une teinture, un dessin : la bannière reçoit le motif (six au plus), le garde dans les inventaires et les sauvegardes, le montre une fois posée et le rend quand on la casse. Les dessins spéciaux demandent leur objet « motif de bannière », qui n'est pas consommé.
- **Tatou complet.** Il n'est plus dessiné enroulé en permanence (Basalt annonce son état au jeu, comme le serveur officiel), et il s'enroule devant une menace : un mort-vivant, ou un joueur qui court, chevauche ou l'a frappé, à sept blocs. Enroulé, il ne bouge plus, ne se nourrit plus, encaisse moitié moins, jette un œil de temps en temps, puis se déroule quatre secondes après le départ de la menace. L'eau, le feu et la laisse le déroulent.
- Outil de capture (version 17) : le joueur de capture souffle dans une corne de chèvre, et ce que le serveur officiel renvoie (voile d'attente, son, données du tatou) est écrit dans `logs/capture-corne-tatou.txt`.
- **Ornements d'armure.** À la table de forgeron, un modèle d'ornement, une pièce d'armure et une matière (quartz, fer, netherite, redstone, cuivre, or, émeraude, diamant, lapis, améthyste, résine) donnent la pièce ornée : les 18 motifs du jeu. L'ornement se voit sur le joueur, chez lui et chez les autres, reste sur la pièce dans les coffres, au sol et après un redémarrage, et survit au passage en netherite. Le même ornement deux fois est refusé.

- **Corrigé : tailleur de pierre.** Le résultat ne se prenait pas : le jeu ne désigne la recette que par le numéro que lui donne le serveur officiel, et Basalt ne le connaissait pas. Ces numéros sont maintenant lus dans le paquet de recettes relevé auprès du serveur officiel (celui que Basalt renvoie aux joueurs), pour chaque protocole.

- **`status` : fils d'exécution et limite de mémoire.** La commande affiche le nombre de fils d'exécution du serveur (et les cœurs de la machine), et la mémoire à côté de sa limite (`max-memory`), en rouge quand elle la dépasse. Sous Windows, la mémoire est maintenant mesurée : `status` l'affiche et la limite de mémoire s'y applique aussi.

- **Alambic, suite.** La poudre de blaze remplit la jauge dès qu'elle est posée (comme dans le jeu), les flacons posés se voient sur le bloc, et la préparation finie s'entend.
- **Charge de vent et `/xp`.** La charge de vent a son souffle (particule) à l'impact ; `/xp` fait tinter l'expérience reçue. Le voile d'attente dans la barre d'objets (corne de chèvre, charge de vent) n'est pas envoyé : son paquet n'a pas été relevé auprès du serveur officiel.

- **`/tp <joueur> <joueur>`.** Téléporter un joueur (ou `@a`) auprès d'un autre ; seules la position et « moi vers un joueur » étaient acceptées.
- **`/time set` : complétion.** Les formes de la commande sont annoncées au jeu une par une, comme le fait le jeu (`set` suivi d'un moment, `set` suivi d'un nombre, `add`, `query`), pour que `day`, `night`, `noon`… soient proposés après `/time set`.

- **Arrêt du serveur.** Les joueurs encore connectés sont déconnectés pour de bon (« Serveur arrêté », dans leur langue) : le message partait trop tard, après la fermeture de la liaison, et le jeu restait figé jusqu'à son propre délai. Basalt le fait après la désactivation des plugins, qui peuvent donc renvoyer les joueurs ailleurs avant.
- **Fiole d'expérience.** Elle se lance, se brise et lâche de 3 à 11 points d'expérience. Elles s'enchaînent au rythme des clics, sans attente.
- **Charge de vent.** Elle se lance droit devant et éclate en rafale : les joueurs à moins de 2,5 blocs sont repoussés (lancée à ses pieds, elle fait sauter), sans rien casser ; un demi-cœur à ce qu'elle touche de plein fouet. Les créatures ne sont pas encore repoussées par la rafale.
- **Commande `/xp`.** `/xp 30` donne des points d'expérience, `/xp 5L` des niveaux (`/xp -3L` en retire), à soi ou à un joueur (`/xp 5L Alex`). Réservée aux opérateurs.

- **Entrées de grottes.** Le terrain du jeu n'avait aucune ouverture : il fallait creuser pour trouver une grotte. Des entrées percent maintenant la surface (le bruit « cave_entrance » du jeu) et descendent rejoindre les cavités, et des galeries débouchent à l'air libre ; environ 1 % de la surface, avec une bouche plus étroite que la grotte. Aucun arbre ne pousse au-dessus d'une entrée. Sur la terre ferme seulement, au-dessus du niveau de la mer et jamais sous une structure ; l'herbe se pose au fond d'une ouverture peu profonde (une mince couche), et plus bas les parois restent en roche nue, sans terre qui les tapisse ; un grain plus fin rend leurs pentes moins régulières. Ne change que les chunks pas encore générés.
- **Limite de mémoire.** Nouveau réglage `max-memory` (section `server` de basalt.yml), en Mo : 1024 par défaut, 0 pour ne rien limiter. Au-delà, le serveur garde moins de terrain en mémoire (relu ou régénéré au besoin) et le dit dans la console ; revenu nettement dessous, il en reprend. C'est un objectif, pas un mur : avec beaucoup de joueurs, il faut relever la limite ou baisser `view-distance`.
- **Réponses des commandes traduites.** Les réponses des commandes, les refus et les messages d'expulsion sont rendus dans la langue de chaque joueur (anglais et français intégrés ; la console suit la langue du serveur). Les fichiers de langue les décrivent par des lignes `say.<phrase française>=<traduction>`, où chaque `{}` tient lieu d'une valeur.
- **Installation traduite.** `get.sh`, `update.sh` et `install.sh` parlent anglais par défaut et demandent la langue à la première installation (`-l fr`, `--lang=fr` ou `BASALT_LANG=fr` pour ne pas être interrogé) ; le choix est gardé dans `.basalt-lang`. L'installation Windows n'est pas encore traduite.
- **Opérateur.** Le joueur que l'on passe opérateur (ou à qui on retire ce rang) en est prévenu dans le jeu.
- **Longue-vue, corne de chèvre, pinceau.** Le geste se voit, chez le joueur et chez les autres (indicateur « se sert d'un objet ») ; la corne sonne (huit airs selon la corne, sept secondes entre deux appels) et la longue-vue fait son bruit.
- **Corrigé : second bloc fantôme.** Poser un bloc en cliquant sur de l'herbe le mettait devant l'herbe, alors que le jeu le dessine à sa place : le joueur voyait deux blocs, dont un que personne d'autre ne voyait et qui ne réagissait pas. Comme dans le jeu, le bloc remplace l'herbe (herbe, fougère, buisson mort, herbes marines, racines du Nether), et un lit se pose sur de l'herbe.
- **Départ d'un joueur.** Quand le jeu annonce qu'il s'en va, la liaison est fermée tout de suite au lieu d'attendre qu'elle s'éteigne.

- **Ateliers.** Quatre écrans de plus s'ouvrent et travaillent :
  - **Table d'enchantement** : trois propositions selon l'objet, sa matière et les bibliothèques autour (15 au plus, à deux blocs, rien entre elles et la table) ; chacune coûte 1, 2 ou 3 niveaux et autant de lapis-lazuli. Les enchantements viennent des règles du jeu (puissance, chances de chacun, exclusions, pas de trésor comme raccommodage) ; un livre devient un livre enchanté. Les propositions ne changent qu'après un enchantement, comme dans le jeu.
  - **Alambic** : poudre de blaze (une pour vingt préparations), ingrédient, jusqu'à trois flacons ; vingt secondes par préparation, d'après les recettes du jeu (potions, potions jetables et persistantes). Un flacon vide se remplit sur de l'eau.
  - **Tailleur de pierre** : les 354 recettes du jeu.
  - **Table de forgeron** : passage du diamant à la netherite (l'objet garde son usure et ses enchantements).

  Le serveur recalcule chaque résultat lui-même et vérifie que les cases ont perdu ce qu'il faut. Restent à faire : enclume, meule, métier à tisser.
- **Corrigé : objets rendus à la fermeture d'un écran.** Un outil laissé dans la grille de fabrication ou au bout du curseur revenait neuf et sans enchantements dans le sac ; il revient tel quel.

## [0.1.0] — 2026-11-29

- **Corrigé : lit posé à moitié.** Un lit ne se pose plus quand la case de sa tête est occupée (fleur, bloc, autre lit…) : seul le pied apparaissait. Comme dans le jeu, la pose est refusée et le joueur garde son lit.
- **Corrigé : lit rouge un instant** ([#3](https://github.com/BasaltMCBE/basalt/issues/3)). La couleur d'un lit posé part dans le même tick que le bloc, juste après lui (pied et tête) : un lit bleu ou blanc ne paraît plus rouge le temps d'un tick.
- **Corrigé : devenir opérateur en jeu** ([#4](https://github.com/BasaltMCBE/basalt/issues/4)). Un joueur connecté que l'on passe opérateur (`op`, console ou jeu) reçoit tout de suite ses nouvelles permissions : le « / » du chat et les commandes apparaissent sans se reconnecter, et `deop` les retire de même. Les opérateurs ont désormais les permissions et le niveau de commandes d'opérateur dès leur entrée (ils étaient toujours annoncés comme membres). `op zoumi` vise aussi le joueur « Zoumi » connecté (majuscules ignorées).
- **Corrigé : tailles de pile** ([#5](https://github.com/BasaltMCBE/basalt/issues/5)). Le serveur suit désormais la taille de pile que donnent les données du jeu (`max_stack_size` dans `item_components.nbt`) ; ses propres règles ne servent plus qu'aux objets que ce fichier ne décrit pas. En créatif, la charge de vent (64, et non 16), les sacs et les lances (1, et non 64) se prennent normalement. Un test compare les règles du serveur aux données du jeu, pour qu'un objet ajouté par une version du jeu ne puisse plus avoir une taille fausse sans qu'on le voie.

## [0.0.9] — 2026-11-29

- **Nouvelle version de Basalt.** Au démarrage, le serveur demande à GitHub la dernière version publiée ; si elle est plus récente, la console l'annonce avec le lien vers ses nouveautés, la commande de mise à jour (`./update.sh` ou `Mettre-a-jour.cmd`) et le guide. Les compilations de la branche dev ne sont pas comparées. `server.check-updates: false` dans `basalt.yml` l'arrête.
- **Mises à jour des plugins.** Le serveur demande au catalogue du site de Basalt (au démarrage et après `reload`, sur un fil à part) si une version plus récente d'un plugin installé est publiée, et le signale dans la console et dans l'onglet État du tableau de bord, avec le lien vers le plugin. Rien n'est installé automatiquement. `plugins.check-updates: false` dans `basalt.yml` l'arrête ; l'API renvoie la liste dans `/v1/status` (`plugin_updates`).
- **Plugins livrés.** Un nouveau serveur ne reçoit plus EasyEdit : il rejoint MultiWorld et Gardien parmi les plugins d'exemple (`examples/plugins/`), à copier dans `plugins/` pour s'en servir. Seul Archipel est encore fourni. Sur un serveur existant, EasyEdit reste en place (il n'est simplement plus mis à jour).
- **Panneaux.** Ils se posent (l'objet ne posait aucun bloc) : au sol tournés vers le joueur, ou contre un mur ; l'éditeur s'ouvre à la pose et d'un clic droit (pas accroupi), le texte écrit est gardé, enregistré et montré à tous les joueurs ; cassé, un panneau rend son objet.
- **Corrigé.** Casser une algue fait tomber celles du dessus (elles laissent leur eau) ; une liane posée s'accroche au flanc du bloc cliqué (elle ne se pose plus sur le dessus ni le dessous) ; une tête posée au sol regarde le joueur (elle lui tournait le dos).
- **Abeilles et ruches.** Une abeille adopte une ruche ou un nid à 20 blocs (trois abeilles au plus), butine les fleurs des environs, rentre chargée de nectar (la nuit et sous la pluie aussi) et fait pousser en chemin les cultures qu'elle survole (dix par voyage). En ressortant, chaque abeille qui rapportait du nectar remplit la ruche d'un cran. Ruche pleine : trois rayons de miel aux cisailles, une fiole de miel avec un flacon vide ; sans feu de camp allumé en dessous, les abeilles sortent fâchées. Casser une ruche habitée les fâche aussi (avec le toucher de soie, elles sortent calmes : Basalt ne garde pas les abeilles dans l'objet). Les abeilles rentrées sont enregistrées avec la ruche.
- **Nettoyage.** Retirés : l'outil de capture par NetherNet (que le serveur officiel refuse : la capture passe par RakNet) et l'option de compilation `capture` ; la commande d'essai `testitem` ; six événements internes que plus aucun plugin ne pouvait recevoir depuis la fin de `server.on` (chat, dégâts, mort, réapparition, connexion, arrivée) ; deux fichiers de données jamais lus (`creative_items.json`, `protocol_info.json` : l'inventaire créatif vient du serveur officiel) ; un doublon du hachage FNV-1a. La mise à jour Windows ne retente plus une compilation « sans l'outil de capture ».
- **Données du jeu à jour à chaque mise à jour.** L'installation et la mise à jour (Windows, Linux, macOS) téléchargent depuis le dépôt `BasaltMCBE/bedrock-data` les paquets relevés auprès du serveur officiel pour chaque protocole (`data/<protocole>/packets/`). Ce dépôt les produit tout seul, chaque heure, dès qu'une nouvelle version du serveur officiel sort. `BASALT_NO_DATA_UPDATE=1` pour s'en passer.
- **`basalt capture --synthetic <version>`.** Capture sans le modèle d'un vrai jeu (`logs/client-data.b64`) : données client fabriquées (skin uni, appareil Windows). Sert à la mise à jour automatique des données (dépôt bedrock-data).
- **`basalt gen-palette` : la palette des blocs sans BedrockData.** Produite à partir de la liste des blocs que Mojang publie pour chaque version (bedrock-samples, `mojang-blocks.json`) et de la palette précédente : identifiants calculés comme le jeu, blocs nouveaux signalés. Sur la 1.26.60, identique à celle de BedrockData (23 960 états). Première étape de la mise à jour automatique des données.
- **macOS : double-clic sur `basalt` dans le Finder.** Le Terminal s'ouvrait dans le dossier personnel : données du jeu introuvables, et `server.properties`, `worlds/`, `logs/` créés au mauvais endroit. Lancé d'un dossier sans `data`, le serveur se place maintenant dans le sien (s'il en a un) avant d'écrire quoi que ce soit, et le dit dans le journal. Signalé par NaySurGithub (PR #2).
- **Langues, anglais par défaut.** Nouveau réglage `language` (section `server` de basalt.yml, `en` par défaut). Chaque joueur reçoit les messages dans la langue de son jeu (celle de ses paramètres, envoyée à la connexion) quand Basalt l'a, sinon dans celle du serveur. Anglais et français intégrés ; un dossier `lang` à côté du serveur ajoute des langues ou remplace des lignes (`clé=valeur`). Traduits pour l'instant : arrivées et départs, messages de mort, refus de connexion, commande inconnue ou interdite ; un message changé par un plugin est envoyé tel quel à tous. Les réponses des commandes, les menus et le journal restent en français pour l'instant.
- **Fuseau horaire du journal.** Nouveau réglage `timezone` (section `server`) : `auto` par défaut (celui du système, heure d'été comprise), `UTC`, ou un décalage comme `+01:00`. Les heures étaient jusqu'ici en UTC.
- **Règles d'apparition lues dans les fichiers du jeu.** Un dossier `spawn_rules` à côté du serveur (fichiers `.json`, ou l'archive `spawn_rules.brarchive` du serveur officiel, ou ceux d'un pack) remplace les valeurs écrites dans Basalt : poids, groupes, biomes par étiquette, surface, grottes ou eau, hauteur, densité, remplacements. L'installation et la mise à jour (Windows, Linux, macOS) le remplissent toutes seules, une fois, depuis le serveur officiel téléchargé pour les structures (`BASALT_NO_SPAWN_RULES=1` pour s'en passer). Sans ce dossier, rien ne change. Voir MONDE.md.
- **Nage : sortir de l'eau sur une marche d'un bloc.** Chaque bouffée d'air renvoyait au jeu l'état de nage du joueur, parfois déjà périmé : en sortant de l'eau, il était remis à la nage, couché, et ne montait pas la marche. Ses indicateurs ne partent plus que quand sa tête plonge ou ressort (les bulles d'air restent justes).
- **Plugins : `SignChangeEvent`.** Émis quand un joueur valide le texte d'un panneau : l'annuler laisse l'ancien texte, `setText` le remplace. Pour empêcher d'ouvrir l'éditeur, annuler `PlayerInteractEvent` sur le panneau.
- **Sons et vol des abeilles.** La ruche fait entendre l'entrée et la sortie des abeilles, son bourdonnement quand elle est habitée et la récolte aux cisailles ; l'abeille bourdonne en butinant. Elle vole plus vite (vitesse du jeu), infléchit sa course au lieu de virer d'un coup, flotte en se balançant et freine au lieu de se figer ; arrêtée par un mur, elle passe par-dessus, et coincée trop longtemps elle renonce à sa fleur ; le jeu reçoit sa vitesse pour lisser son vol. Abeille fâchée : yeux rouges ; chargée de nectar : pollen sur le corps.
- **Bannières et têtes.** La bannière se pose (elle ne se posait pas du tout) : au sol, tournée vers le joueur, ou contre un mur ; elle garde sa couleur, aussi quand on la casse. Les têtes gardent leur sorte et, au sol, leur orientation. Les joueurs reçoivent ces données avec le terrain (le jeu dessinait une bannière sans couleur et une tête de face). Les panneaux posés au sol sont tournés vers le joueur. Les motifs des bannières venues d'un monde du jeu sont gardés ; le métier à tisser n'est pas encore là.
- **Fours** (four, haut fourneau, fumoir) : allumés, ils le montrent dehors (bloc allumé, feu, fumée et lumière), et s'éteignent quand le combustible est consumé ; cassé allumé, un four rend un four. Les objets cuits qu'on sort de la case du résultat rapportent de l'expérience, aux valeurs des recettes du jeu (1 par lingot d'or ou diamant, 0,7 par lingot de fer ou de cuivre, 0,35 par aliment, 0,1 pour la pierre ou le verre…).
- **Coffre de l'Ender.** Il s'ouvre : chaque joueur y retrouve ses 27 cases, les mêmes quel que soit le coffre de l'Ender, et plusieurs joueurs peuvent ouvrir le même coffre en même temps, chacun voyant le sien. Le contenu est enregistré avec le joueur (`EnderChestInventory`, comme PocketMine : un fichier de joueur de PocketMine garde son coffre de l'Ender), reste à la mort et ne tombe pas quand on casse le coffre. L'écran se ferme si le joueur s'éloigne ou si le coffre disparaît.
- **Corrigé : joueur mort déconnecté.** Sur l'écran de mort (ou resté dans le tchat), le jeu n'envoie plus de mouvements ; au bout d'une minute, le serveur le prenait pour un jeu figé et le coupait (« déconnecté par sécurité : jeu figé »). Un joueur mort n'est plus surveillé, et le temps passé mort ne compte pas après la réapparition.
- **Dégâts de l'environnement** : le cactus pique (contre ses flancs ou dessus), le bloc de magma brûle qui s'y tient debout (sauf accroupi, avec des semelles givrantes ou sous résistance au feu), le buisson de baies pique qui s'y déplace, et on étouffe la tête dans un bloc plein (pas dans le verre, les feuilles, les dalles, les escaliers…). Un demi-cœur toutes les demi-secondes, comme dans le jeu ; l'armure et ses protections comptent (sauf contre l'étouffement). Messages de mort propres à chacun ; causes `CAUSE_CONTACT`, `CAUSE_FIRE` et `CAUSE_SUFFOCATION` pour les plugins, et les causes déjà envoyées (faim, magie, feu, noyade) ont désormais leur constante. Se coupe avec `block-damage: false` (section `gameplay`).
- **Buissons de baies sauvages** : ils naissent poussés, avec leurs baies, comme dans le jeu. Ils étaient générés à leur tout premier stade : ni baies à cueillir, ni piqûres.
- Plugins : `server.blockState` (et donc `setBlock`) accepte un état précis, `"minecraft:sweet_berry_bush[growth=3]"`.
- Tests : le test du quota disque des plugins ne dépend plus de la vitesse de la machine (il échouait parfois, machine chargée).

## [0.0.8] — 2026-11-28

- Le dépôt passe dans l'organisation GitHub **BasaltMCBE** : `https://github.com/BasaltMCBE/basalt`. `get.sh`, `update.sh`, le README et le guide d'installation pointent vers la nouvelle adresse ; les installations existantes continuent de se mettre à jour (GitHub redirige l'ancienne).
- **macOS.** Basalt se publie aussi pour macOS 11 ou plus récent : une archive `basalt-macos.tar.gz` avec un seul exécutable pour les Mac à processeur Apple et Intel (signature ad hoc), Lua 5.4 compilé à côté (`liblua.5.4.dylib`) et `Basalt.command` à double-cliquer dans le Finder. `get.sh` et `update.sh` reconnaissent macOS, enlèvent la marque « venu d'Internet » et conseillent `brew install lua` s'il le faut ; `install.sh` compile aussi sous macOS. Lua installé par Homebrew ou MacPorts est trouvé ; saisie touche par touche dans la console du Terminal (disposition des réglages du terminal propre à macOS) ; tampons UDP redemandés plus petits quand macOS refuse 16 Mo. Le message « Lua 5.4 introuvable » dit quoi installer selon le système. Les tests rapides tournent aussi sous macOS sur GitHub (le test des mesures de durée ne dépend plus de la vitesse de la machine). Guide : docs/INSTALLER.md, section macOS. Pas encore essayé sur un vrai Mac avec des joueurs.
- **Tests de sécurité.** Nouveaux tests : un joueur connecté envoie près de 2 000 paquets de jeu absurdes (chaque type de paquet, contenus au hasard) sans faire tomber ni bloquer le serveur ; une demande d'inventaire forgée ne sort rien d'un menu verrouillé ; les détours connus pour sortir de l'environnement des plugins échouent. Corrigé en chemin :
  - un plugin qui remplaçait `string.find` (ou `match`, `gsub`) trompait le contrôle des noms de fichiers et pouvait écrire hors de son dossier de données (`../`) : les contrôles utilisent désormais des copies prises avant le plugin ;
  - un plugin pouvait remplir le disque : 64 Mo au plus dans ses fichiers et 2 000 fichiers par lancement ;
  - les noms réservés de Windows (`con`, `nul`, `com1`…) sont refusés comme noms de fichiers de plugin ;
  - API HTTP : une requête doit arriver en entier en 10 secondes ; un client qui envoyait un octet toutes les quelques secondes gardait une des 16 places.
- **Apparition des créatures calée sur les règles du jeu** (fichiers `spawn_rules` de son pack de comportement) : poids des espèces, tailles de groupe, densités et distances des animaux, des monstres de la surface et des poissons. Avant, ces règles étaient écrites de mémoire. Voir docs/MONDE.md.
- **Noms et descriptions des objets des inventaires** : `inv:setItem(case, objet, quantité, { name = …, lore = { … } })`, montrés dans l'infobulle (document « display » de l'objet). Le pack de menus peut donner son style à un inventaire : le marqueur se met dans le nom de l'objet de la case 1. Vérifié en jeu (`/coffre` en 27 cases, `/grandcoffre` en 54) : fond, titre, cases du coffre et de l'inventaire du joueur, « Inventaire », noms et descriptions dans l'infobulle.
- **Formulaires et menus.** Les plugins ouvrent les fenêtres du jeu : `server.form` (boutons, avec image ; en 3e argument, le texte d'un cadre de droite pour les menus en liste), `server.modal` (oui/non) et `server.customForm` (texte, interrupteur, curseur, liste, étiquette), réponse dans `onSubmit`, fermeture dans `onClose` (paquets ModalFormRequest et ModalFormResponse, d'après BedrockProtocol ; la seconde réponse vide que le jeu envoie parfois est ignorée). Un pack de ressources peut redessiner les menus à boutons (JSON UI de `server_form.json`), avec plusieurs styles choisis par un marqueur invisible à la fin du titre. Exemple : plugin `docs/exemples/Menus` (`/jeux` en grille, `/market` en liste) et pack `menus-basalt.zip`. Guide : `docs/FORMULAIRES.md`. Vérifié en jeu (PC, 1.26.65) : il a fallu donner la taille de l'écran au contenu de l'écran des formulaires et `keep_ratio: false` aux images ; les formulaires sans marqueur gardent l'apparence du jeu. Le marqueur s'applique aussi aux fenêtres à champs (fenêtre, titre et bandeau du style ; champs du jeu), exemple `/reglages`, vérifié en jeu, puis leurs champs redessinés aux couleurs du style (intitulés, zone de texte, liste, interrupteur, curseur, bouton d'envoi), d'après les définitions du jeu, sans toucher à leur fonctionnement (vérifié en jeu : saisie, curseur et envoi) ; les fenêtres oui/non gardent l'apparence du jeu. Le texte du cadre de droite est complété par des `§r` invisibles plutôt que des espaces, qui le décalaient dans son cadre. Le 3e argument de `menu:button` vérifié en jeu (`/market`, Basalt compilé depuis les sources).
- **Plugins : nouvelle forme, obligatoire.** Un plugin est un dossier `plugins/<Nom>/` avec sa fiche `plugin.yml`, son code dans `src/` (`main: main.lua` désigne `src/main.lua`, `require("outils")` lit `src/outils.lua`, générateurs dans `src/generators/`) et ses fichiers fournis dans `resources/` (réglages par défaut commentés…). Ses données vont dans `plugin_data/<Nom>/`, à la racine du serveur : `config.yml` (copiée de `resources/config.yml` au premier lancement), `saveData`, `read`/`write`. Nouveaux : `server.getDataFolder()`, `server.getResource(nom)`, `server.saveResource(nom, remplacer)`, `server.saveDefaultConfig()`, comme sur PocketMine. Les anciennes formes (simple fichier `.lua`, dossier sans `plugin.yml`, `main.lua` à la racine) ne sont plus chargées : la console dit quoi déplacer. Les données d'un ancien plugin (`config.yml`, `*.data` dans son dossier) passent d'elles-mêmes dans `plugin_data/`. EasyEdit, Archipel et les exemples Gardien et MultiWorld suivent la nouvelle forme (réglages d'EasyEdit et de Gardien dans `config.yml`).
- **Configuration : `server.properties` à la PocketMine, et `basalt.yml`.** `server.properties` ne garde que les réglages de PocketMine-MP que Basalt reprend, sous leur nom (`motd`, `server-ip`, `server-port`, `max-players`, `gamemode`, `white-list`, `xbox-auth`, `pvp`, `level-name`, `level-type`, `level-seed`, `view-distance`) ; tout le reste va dans `basalt.yml`, rangé par section et commenté (`server`, `network`, `versions`, `world`, `players`, `plugins`, `api`, `debug`), avec la section `gameplay` qui remplace `vanilla.properties`. Les anciens fichiers (tout dans server.properties, réglages à points, vanilla.properties) sont convertis au démarrage, valeurs gardées et originaux copiés en `.old`.
- **Plugins : uniquement des événements.** `server.on` est retiré : un plugin réagit au jeu par des écouteurs (`server.registerEvents`, méthodes `onPlayerJoin(event)`…) ou `server.registerEvent`. Nouveaux événements pour ce que seul `server.on` donnait : `PluginEnableEvent` et `PluginDisableEvent` (méthodes `onEnable`, `onDisable`), `PlayerPreLoginEvent`, `PlayerDataLoadEvent` (`isNewPlayer()`), `PlayerDataSaveEvent`, `PlayerDisconnectEvent`. Une méthode `on…` qui ne correspond à aucun événement est signalée, avec le nom le plus proche. Nouveau : `server.millis()`, horloge en millisecondes. Les exemples de `docs/exemples` sont devenus des plugins complets (dossier, `plugin.yml`, `resources/config.yml`).
- **EasyEdit : plus de plafond, plus d'interruption.** `/set`, `/replace`, `/walls`, `/cut` et les formes parcourent le volume par tranches de quelques millièmes de seconde par tick, sans liste préparée à l'avance : une opération de plusieurs millions de blocs ne bloque plus le serveur et n'est plus coupée par la limite de temps des plugins (« limite de temps dépassée »). `max-blocks` vaut 0 (pas de limite) ; `max-clipboard` (2 000 000) ne borne que ce qui est gardé en mémoire (`/copy`, `/stack`, `/move`) ; `/count` compte aussi par tranches ; une opération plus grande que l'historique se fait quand même, sans `/undo` (le joueur est prévenu). Sphères jusqu'à un rayon de 192, cylindres de 512.
- Publication : `./release.sh 0.0.7` fait tout (vérifications, journal, numéro, commit, étiquette, envoi) après confirmation ; le programme publié prend toujours le numéro de l'étiquette (vérifié par `basalt --version` à la compilation), la branche dev s'annonce `<numéro>-dev.<commit>` et son étiquette `dev-latest` suit le dernier envoi ; l'archive Windows contient la documentation et a son empreinte sha256.
- Connexion : une demande d'entrée arrivant de la même adresse et du même port qu'un joueur déjà en jeu (le système réutilise les ports) ne coupe plus ce joueur ; elle reçoit une autre désignation. À 800 bots, 86 joueurs étaient coupés ainsi (« retry »).
- Croissance : les ticks aléatoires sautent les chunks pas encore générés au lieu de les produire sur place.
- Mesures : un chunk produit sur place est compté avec l'étape qui l'a demandé (« Chunk sur place ← … »).
- Objets au sol : les déplacements des objets sont mis en forme une fois et envoyés à chaque joueur d'après ce qu'il voit, au lieu de chercher les spectateurs de chaque objet parmi tous les joueurs (16 ms par tick à 800 joueurs).
- Objets au sol : ce qu'est chaque bloc pour un objet est calculé une fois (plus par son nom à chaque pas), et chaque joueur ne regarde que les objets de son voisinage — la physique et l'affichage des objets prenaient 15 à 30 ms par tick à 500 joueurs.
- Terrain : le cache de chunks grandit avec ce que les joueurs voient (de 8 192 à 65 536 chunks) ; les objets au sol dont le chunk n'est pas en mémoire attendent au lieu de le faire générer sur place. À 500 joueurs dispersés, des chunks étaient régénérés sans cesse (70 ms chacun, jusqu'à 1,5 s).
- Objets au sol : un objet lâché n'est montré qu'à ceux qui sont près, sans refaire le tour de tous les objets pour chaque joueur — casser un bloc coûtait 15 ms à 500 joueurs, et une mort (inventaire répandu) jusqu'à plus d'une seconde.
- Blocs : un bloc qui change n'est annoncé qu'aux joueurs qui ont son chunk chargé (comme dans le jeu), plus à tout le serveur ; les messages diffusés sont mis en forme une seule fois pour tous. Casser un bloc coûtait 13 ms à 500 joueurs.
- Réseau : les paquets d'un joueur sont regroupés en un seul lot par tour de boucle, comme le serveur officiel, au lieu d'un lot par paquet ; le lot est emballé et compressé sur le fil NetherNet du joueur, plus sur celui du jeu. Avec une foule (et Chaos), les fils NetherNet recevaient plus de 100 000 envois par seconde chacun et saturaient vers 250 joueurs : toutes les liaisons tombaient (« liaison perdue ») et plus personne ne pouvait entrer.
- Journal : bilan de chaque fil NetherNet toutes les 5 s au-delà de 50 sessions (sessions, envois en attente, ordres par seconde, tours saturés).
- NetherNet : tampons UDP agrandis (16 Mo côté serveur) — Windows n'en garde que quelques dizaines de Ko, et une rafale (explosions, chunks) faisait jeter des datagrammes, dont les vérifications de liaison : des joueurs coupés pour « liaison perdue ».
- Connexion : un lot de paquets illisible isolé est ignoré au lieu de déconnecter le joueur (déconnexion au-delà de 3 par seconde), et la raison exacte est écrite dans le journal ; un lot peut contenir 1024 paquets (128 avant) ; 30 s pour se connecter au lieu de 10 sur une machine chargée.
- Feu : les flammes sont traitées par dixièmes, à chaque tick, au lieu de toutes d'un coup tous les dix ticks — une forêt en feu ne fige plus le serveur (jusqu'à 390 ms relevés à 327 joueurs).
- Bateau : annoncé comme le fait le serveur officiel (relevé par capture) — il se heurte aux blocs, tombe et flotte ; le regard du passager est verrouillé comme en jeu.
- Aura de feu : une créature tuée d'un seul coup meurt en flammes, sa viande tombe cuite.
- Terrain : la zone servie est annoncée à chaque tick, sur la position exacte du joueur, avec les chunks qui viennent de partir — comme le serveur officiel (relevé par capture).
- Monde importé : ses créatures sont reprises à la première ouverture (espèce, position, bébé, apprivoisée, variante, couleur).
- Noyé : il coule et vit au fond, et remonte à la nage vers le joueur qu'il poursuit.
- Bateau : posé sur une herbe ou une fleur, il prend sa place au lieu de se poser dessus.
- Nether et End : deux générations de terrain, `nether` et `end`, pour un monde à part (`/world load <nom> nether|end`, ou `level-type`). Le jeu y affiche la bonne dimension (ciel, brouillard, hauteur), d'après les formats relevés auprès du serveur officiel.
- Nether : cinq biomes (terres désolées, forêts carmin et biscornue avec leurs grands champignons, vallée des âmes, deltas de basalte), mer de lave, minerais, forteresses de briques ; ghasts, blazes, wither squelettes, squelettes et endermen y apparaissent.
- End : île centrale, piliers d'obsidienne, fontaine de roche mère, îles lointaines avec leurs plantes de chorus ; des endermen y apparaissent.
- Portails : un cadre d'obsidienne allumé au briquet devient un portail du Nether (il s'éteint si le cadre est cassé) ; douze yeux de l'Ender ouvrent un portail de l'End. Le serveur ne téléporte pas : il émet `PlayerPortalEvent` pour les plugins (voir MultiWorld, `portails` dans config.lua).
- Forteresse du Nether complète : salle centrale, quatre ponts bordés de barrières, jardin de verrues du Nether, deux salles au coffre (butin des forteresses), terrasse des blazes, piliers jusqu'à la lave.
- Monde importé : son Nether et son End deviennent deux mondes à part (`<nom>_nether`, `<nom>_the_end`) à la première ouverture ; la base d'origine n'est pas modifiée.
- Créatures, objets au sol et bateaux : une copie au format du jeu est tenue dans la base du monde (clés `actorprefix` et `digp`), pour les mondes créés par Basalt. Basalt relit toujours ses propres fichiers.
- Bestiaire : trente-neuf créatures de plus (renard, ocelot, panda, ours polaire, tortue, grenouille, chameau, renifleur, tatou, arpenteur, golem de neige, chevaux squelette et zombie, lama et marchand ambulants ; chauve-souris, abeille, perroquet, allay ; morue, saumon, poisson tropical, poisson-globe, poulpe, poulpe luisant, dauphin, axolotl, têtard ; piglin, piglin barbare, piglin zombifié, hoglin, zoglin, cube de magma, endermite, ravageur, évocateur, squelette des marais, warden), avec la vie, la taille, la vitesse et le butin du jeu et un comportement générique : elles marchent, volent, nagent sans quitter l'eau, ou attaquent au contact. Piglins, piglins zombifiés, hoglins, cubes de magma et arpenteurs apparaissent au Nether.
- Bestiaire, comme en vanilla (d'après les fiches Mojang) : nourriture qui attire, reproduction et croissance des petits pour les nouveaux animaux (baies pour le renard, bambou pour le panda, cactus pour le dromadaire, fleurs pour l'abeille, champignon biscornu pour l'arpenteur, champignon carmin pour le hoglin…) ; vitesses de promenade, de fuite et d'attrait du jeu.
- Neutres : ours polaire, abeille et dauphin ne répondent qu'aux coups ; piglins, piglins zombifiés, hoglins, ours, abeilles et dauphins ameutent leurs semblables. Le piglin laisse en paix qui porte une pièce d'armure en or, et troque un lingot d'or (il l'admire six secondes, puis jette son lot).
- L'abeille pique (poison) puis meurt ; le renard et l'ocelot chassent les poules et les lapins, la grenouille gobe les petits slimes et cubes de magma ; le cube de magma saute et se divise comme le slime.
- Poissons, calamars et têtard s'étouffent hors de l'eau et y frétillent ; axolotl et dauphin se dessèchent sur la terre (cinq et deux minutes), le dauphin se noie au bout de quatre minutes sous l'eau. Un seau d'eau attrape un poisson, un axolotl ou un têtard, et le seau vidé le relâche.
- Montures : dromadaire, chevaux squelette et zombie se sellent et se dirigent d'emblée ; l'arpenteur se selle et se dirige au champignon biscornu sur un bâton, et marche sur la lave. Perroquet apprivoisé aux graines (le cookie l'empoisonne), il suit son maître et s'assoit.
- Grenouilles : elles pondent des têtards, qui deviennent grenouilles au bout de vingt minutes (froide, tempérée ou chaude selon le biome). Tatou : écailles au fil du temps et à la brosse ; renifleur : il déterre des graines.
- Apparition : renards (taïgas), ours polaires, tortues (plages), grenouilles (marais), pandas, ocelots et perroquets (jungles), tatous (savanes, badlands) ; dans l'eau, morues, calamars, saumons, poissons tropicaux, poissons-globes et dauphins selon l'océan ; calamars luisants et axolotls dans les grottes ; chauves-souris dans le noir. La nuit, zombies momifiés au désert, vagabonds dans le froid, squelettes des marais et slimes dans les marécages ; endermen et sorcières.
- Course : relâcher la touche de sprint ne fait plus cesser de courir (la course est suivie à ses débuts et à ses fins, comme la nage).
- Créatures : renards, loups et autres n'apparaissent plus sur les arbres (feuillage et troncs ne comptent pas comme un sol) ; tortues et grenouilles nagent sous l'eau et marchent au fond au lieu de flotter ; les poulpes et poissons restent sous la surface et tournent peu à peu ; les poissons apparaissent vraiment dans l'eau (la recherche visait surtout la terre, et l'eau profonde passait pour une grotte) ; des abeilles près des fleurs (forêt fleurie, prairie, cerisiers, plaines).
- /summon propose toutes les créatures dans l'aide à la saisie (warden, piglin, axolotl…) : une liste de choix d'une commande n'est plus coupée à 64 mots (256 maintenant), et un test veille à ce qu'aucune créature n'y manque.
- Tortues : elles pondent de un à quatre œufs sur le sable voisin, qui se fêlent la nuit puis éclosent en bébés tortues.
- Évocateur : il garde ses distances et fait jaillir des lignes de crocs (6 points).
- Warden, comme dans le jeu : invoqué, il sort de terre (7 s) ; il rugit en trouvant sa cible (4,2 s) et ne la lâche plus (64 blocs) ; hors de portée de ses bras, il charge son onde sonique (3 s, tir à 1,7 s : 10 points à travers l'armure et les murs, grand recul, 2 s de recharge) ; obscurité autour de lui toutes les six secondes ; une minute sans cible, il s'enfouit et disparaît. Animations de sortie, rugissement, onde, flair et enfouissement.
- Warden : il ne tire plus son onde sonique dès qu'on est hors de portée de ses bras, mais quand il ne peut pas atteindre sa cible (pas de chemin, trois secondes sans se rapprocher, ou cible perchée) ; sinon il marche sur elle, en contournant les murs par un chemin à sa taille (trois blocs de haut). Il ne recule plus sous les coups (comme le golem de fer ; le ravageur, le hoglin et le zoglin un peu moins). Il entend aussi les portes, trappes et leviers, les coffres ouverts, les objets jetés, les repas et les chutes ; le bruit met un tick par bloc à lui parvenir, la laine l'arrête, et marcher sur la laine ou un tapis est silencieux. À colère égale, un joueur passe avant une créature. Ses grognements suivent sa colère (calme, agité, furieux).
- Tailles : le bébé tortue n'a plus une tête énorme (0,16 comme dans le jeu, au lieu de 0,5) ; bébés panda, dromadaire, renifleur, tatou et dauphin à leur taille ; poisson-globe, poisson tropical et wither squelette adultes un peu plus grands, comme dans le jeu.
- Warden aveugle, comme dans le jeu : il entend les pas (pas ceux de qui avance accroupi), les blocs cassés et posés, les projectiles qui retombent, à 16 blocs, et flaire ce qui vit à 24 blocs ; sa colère monte contre chaque suspect, joueur ou créature (35 par bruit, 100 pour un coup, 1 de moins par seconde) et à 80 il rugit et poursuit le plus haï ; un bruit sans auteur, il va voir. Son cœur bat, de plus en plus vite avec la colère.
- Les chasseurs à pattes (renard, ocelot, loup) ne s'acharnent plus sur une proie dans l'eau.
- Golem de neige : il lance des boules de neige aux monstres (le blaze en souffre), laisse une traînée de neige et fond dans les biomes chauds et hors de la surface.
- Allay : on lui confie un objet, il rapporte à son joueur les objets pareils trouvés au sol (32 blocs) ; main vide, on le reprend.
- Axolotl : il chasse poissons, calamars et noyés sous l'eau. Poisson-globe : il empoisonne qui le frôle. Hoglin : il fuit le champignon biscornu, les portails et les ancres de réapparition. Warden : aveugle, il ne repère pas qui avance accroupi (sauf tout près).
- Poulpes : leur corps s'incline dans le sens de leur nage, tentacules derrière.
- Charge (501 joueurs simulés, Ryzen 9 9900X : 10,5 ticks/s, chaque paquet de mouvement coûtait 170 µs en moyenne et jusqu'à 135 ms) : le contrôle des pieds d'un joueur ne génère plus jamais de chunk sur la boucle du jeu (chunk pas encore là : la chute reste en suspens), et le cache de chunks passe de 2 048 à 8 192 (ils sortaient puis revenaient sans cesse avec des joueurs dispersés). Le rapport /timings détaille le traitement d'un mouvement et compte les chunks produits sur place.
- Plugins : `joueur:setItemInHand(objet, quantité)` remplace l'objet tenu en main (sans objet : main vide).
- NetherNet : `nethernet-threads=auto` par défaut (un fil pour 150 places, sans dépasser la moitié des cœurs). Mesuré à 248 joueurs simulés sur un seul fil : boucle du jeu à 20 ticks/s (3,7 ms par tick) mais fil NetherNet saturé (envoi, chiffrement, lecture), d'où le lag.
- Enregistrement du monde sans à-coups : l'encodage des chunks (des centaines quand on court dans du terrain neuf) et la copie des entités au format du jeu (jusqu'à 1 024 lectures de la base par nouvelle région) se font sur le fil des écritures, et non plus pendant le tick. Ils figeaient le serveur une à plusieurs secondes toutes les minutes (1,2 s mesurée, jusqu'à 7 s), d'où les retours en arrière en courant. Le rapport /timings détaille désormais l'enregistrement.
- Contrôle des déplacements : la distance permise se recharge à chaque mouvement du jeu (un par tick) et non plus à l'horloge. Après un à-coup du serveur, les mouvements en attente arrivaient d'un bloc et le joueur qui courait simplement était replacé (« rollback »).
- Warden : l'onde sonique se voit (anneaux « sonic_explosion » de sa poitrine à sa cible) ; il ne fonce plus tout droit dans un arbre : il ne va en ligne droite que si tout son corps passe (0,9 de large, 2,9 de haut), sinon il prend un chemin qui contourne.
- Course : quand la faim tombe à 6 ou moins, la course s'arrête aussi pour le serveur (elle restait imposée au joueur, qui courait sans plus toucher à la touche).
- Changement de dimension : le joueur n'est plus figé en arrivant (le serveur envoie « changement de dimension terminé », comme l'attend le jeu depuis la 1.19.50).
- Changement de dimension : l'écran de chargement du jeu se referme dès que les chunks autour du joueur sont partis.
- Outil de capture : tout ce qui est reçu en jeu est écrit dans `logs/capture-sequence.txt`.

### Ajouté

- **Mondes enregistrés au format du jeu** : `level.dat`, `levelname.txt` et une base LevelDB
  dans `db/` (lecteur et écrivain écrits de zéro, vérifiés contre le LevelDB de référence).
  Les chunks modifiés y sont écrits entiers ; un ancien `level.nbt` est converti puis gardé
  sous `level.nbt.ancien`.
- L'heure, la météo (avec sa durée restante) et les règles du monde sont dans `level.dat` ;
  les coffres, fours, panneaux et lits sont dans la base du monde, au format du jeu (objets
  avec usure et enchantements). `time.txt`, `weather.txt` et `tiles.nbt` ne servent plus.
- `/gamerule dodaylightcycle|doweathercycle`, par monde.
- **Rapport de plantage** : une erreur interne écrit `crashdumps/crash-<date>.txt` (erreur,
  endroit du code, pile d'appels, version, joueurs, mondes, plugins, dernières lignes du
  journal). Si elle touche la boucle principale, le serveur enregistre les joueurs et les
  mondes avant de s'arrêter. `debug-crash` (console) en produit un pour essai.
- Messages des commandes : une présentation unique (chevron vert : fait, rouge : refusé,
  jaune : mode d'emploi, gris : information) ; arrivées et départs en `[+]` / `[-]`.
- **Ouverture des mondes du jeu** : un dossier de monde ou un `.mcworld` déposé dans `worlds/`
  s'ouvre avec `/world load <nom>` : blocs, contenu des coffres et des fours, panneaux, heure,
  météo et règles du monde normal (créatures d'origine pas encore reprises).
- Tous les mondes sont rangés dans `worlds/<nom>/` ; le monde principal est
  `worlds/<level-name>` (nouveau réglage). Le dossier `world/` y est déplacé au démarrage.

- **Plusieurs mondes ouverts à la fois.** Chaque monde a ses joueurs, ses créatures, ses objets
  au sol, son heure et sa météo. Commande `/world list|load|unload|tp`, mondes rangés dans
  `worlds/<nom>/` et rouverts au démarrage ; un joueur revient dans le monde où il s'était
  arrêté. Pour les plugins : `server.worlds.list/load/unload/isLoaded/default`,
  `joueur:getWorld()`, `joueur:setWorld(nom)`. Plugin d'exemple `examples/plugins/MultiWorld`
  (`/mw`, `/monde`). Le tchat traverse les mondes.
- Plugins : `server.getWorld(nom)` lit et pose des blocs, place créatures et PNJ dans le monde
  nommé (`world:spawnEntity`, `world:spawnNpc`, `world:getPlayers`, `world:getName`).
- Terrain `void` (monde vide), avec une plateforme de pierre au point d'apparition.
- Les commandes du jeu atteignent un joueur d'un autre monde (`/give`, `/kill`, `/gamemode`…) ;
  `/tp <joueur>` emmène dans son monde. Un lit ne vaut que dans son monde.

- `vanilla.properties` : un fichier à part où chaque mécanique du jeu se coupe d'une ligne (faim, régénération, dégâts de chute, feu, noyade, combat entre joueurs, foudre, pousse des cultures et des arbres, écoulement des liquides, TNT, pêche, bateaux, butin, expérience, usure, échanges, sommeil…). Les réglages de jeu de `server.properties` y figurent aussi. Voir docs/INSTALLER.md.
- Plugins : `server.on("damage", …)` annule ou modifie un coup, et `server.on("death", …)` remplace ou supprime le message de mort.
- Villages : les enclos sont peuplés de deux à quatre vaches, moutons, cochons ou chevaux.
- Sons des blocs qui s'ouvrent : portes, portillons, trappes et boutons, avec la variante de leur matière (bois, fer, cuivre…) ; coffres, coffres de l'Ender, boîtes de Shulker et tonneaux, dont le couvercle s'ouvre et se referme chez tous ceux qui les voient.
- Coffres doubles : un coffre posé contre un autre de même sorte et de même orientation s'unit à lui (pas en étant accroupi) ; les deux s'ouvrent comme un seul inventaire de 54 cases, et redeviennent simples quand l'un est cassé. Deux coffres voisins arrivés autrement (`/setblock`, anciens mondes) s'unissent à leur première ouverture.
- Plugins : `server.inventory(titre, taille)` crée un écran de coffre de 27 ou 54 cases, que le plugin remplit (`setItem`), ouvre chez un joueur (`open`) et dont il reçoit les clics (`onClick`) et la fermeture (`onClose`). Verrouillé par défaut, pour faire des menus ; `{ free = true }` en fait un vrai coffre sans bloc. Voir docs/PLUGINS.md.
- Enchantements, suite. Sur les outils : fortune (les minerais rendent davantage) et toucher de soie (le bloc lui-même : minerais, pierre, herbe, verre, glace, feuilles…). Sur les armes : butin (les créatures lâchent plus), recul, châtiment contre les morts-vivants et fléau des arthropodes ; l'aura de feu enflamme aussi les joueurs. Sur l'arc : flamme et frappe. Sur l'armure : épines, protection contre les projectiles et contre les explosions. Raccommodage : l'expérience ramassée répare l'objet usé tenu en main ou porté. Semelles givrantes : l'eau gèle sous les pas, puis fond.
- Le gravier donne parfois du silex, et les feuilles cassées à la main une pousse, des bâtons ou une pomme ; la fortune améliore ces chances, ainsi que la récolte des cultures, du melon, de la pierre lumineuse et de la lanterne marine.

- Météo : la pluie et l'orage viennent et repartent d'eux-mêmes (`weather-cycle=false` pour l'empêcher), et se commandent avec `/weather <clear|rain|thunder> [secondes]` ou `/weather query`. La pluie éteint les feux et les joueurs à ciel ouvert, et les morts-vivants n'y brûlent plus au soleil. Pendant l'orage, la foudre tombe près des joueurs : elle blesse, enflamme et allume un feu ; `/summon lightning_bolt` la fait tomber où l'on veut. Dans les biomes enneigés la neige se dépose et l'eau gèle ; ailleurs la pluie arrose la terre labourée et remplit les chaudrons ; il ne pleut pas dans les déserts, les savanes et les badlands. La météo est gardée avec le monde.
- Arbalète : elle se charge en 1,25 seconde de clic maintenu, reste chargée, puis tire au clic suivant une flèche plus rapide et plus forte que celle de l'arc. Charge rapide et tir multiple agissent.
- Trident : brandi une demi-seconde puis lancé (8 de dégâts), il se ramasse là où il tombe. Ses enchantements agissent : loyauté (il revient), impulsion (dans l'eau ou sous la pluie, c'est le joueur qui est propulsé), canalisation (la foudre tombe sur la cible en plein orage), empalement (plus de dégâts dans l'eau ou sous la pluie). Un noyé sur seize naît armé d'un trident, le lance, et le lâche parfois en mourant (valeurs des fiches du jeu).
- Pêche : la canne lance un bouchon qui flotte ; après 5 à 30 secondes ça mord (éclaboussure, le bouchon plonge), et relever la ligne à ce moment rapporte une prise et un peu d'expérience. Poissons, rebuts et trésors suivent les tables de butin du jeu ; l'appât raccourcit l'attente et la chance de la mer favorise les trésors.
- Bateaux : l'objet se pose sur l'eau ou sur le sol, le bateau flotte, se monte d'un clic droit, se dirige, et se casse à coups de poing en rendant son objet. Deux places : le premier monté rame, le second est passager et prend les rames si le rameur descend. Un bateau vide suit le courant. Les dix bois, radeau de bambou compris. Les bateaux sont enregistrés avec le monde.
- Poudre d'os : une culture gagne de deux à cinq stades, une pousse a 45 % de chances de devenir un arbre, l'herbe se couvre d'herbes hautes et de fleurs.
- Les créatures se noient : quinze secondes d'air, puis deux points de vie par seconde. Les morts-vivants respirent sous l'eau ; le zombie resté quinze secondes sous l'eau devient un noyé, le zombie momifié un zombie (valeurs des fiches du jeu).

### Corrigé

- Créatures : leur corps a désormais une largeur dans les collisions (la moitié du corps
  passait dans le bloc d'à côté) et elles se posent sur le bord d'une marche.
- Dans l'eau, les animaux flottent le corps immergé et la tête dehors (ils semblaient marcher
  sur l'eau) ; zombies et squelettes coulent pour de bon et marchent au fond, même en
  poursuivant un joueur (ils remontaient le long des parois), et finissent par s'y noyer.
- Une pousse (poudre d'os ou temps) donne le même arbre que la génération du monde : chêne
  et grand chêne, bouleau, sapin, acacia, cerisier, arbre de la jungle ; quatre pousses en
  carré donnent le grand sapin, le grand arbre de la jungle, le chêne noir, le chêne pâle.
- Armure enfilée d'un clic droit, en visant un bloc comme dans le vide : le serveur l'enfile
  vraiment (elle n'était que visible ; dans le vide, le paquet du jeu n'était pas reconnu). Bruit de la pièce enfilée, selon sa matière, quel que soit le geste.
- La liste des joueurs est celle du serveur entier, tous mondes confondus.
- Monstres : ils contournent les obstacles pour atteindre leur proie (recherche de chemin,
  refaite chaque seconde) au lieu de buter en ligne droite ; ils ne frappent plus à travers
  un mur ; zombies et vindicateurs défoncent les portes en bois (douze secondes).
- Une explosion casse aussi les coffres, fours et lits ; leur contenu tombe au sol.
- Un animal mort en flammes (aura de feu) lâche sa viande cuite.
- Bateau : il ne traverse plus les blocs pleins.
- Nager continue quand on lâche la touche de sprint ; manger sous l'eau n'est plus interrompu.
- Grands sapins : leur cime a de nouveau des feuilles (le tronc dépassait, nu). Lianes des
  marais et de la jungle : elles ont une face, donc elles se voient.
- La liste des joueurs (« @ » dans le tchat, choix d'un joueur dans une commande) suit les
  arrivées et les départs, où que soient les joueurs.
- Créatures : elles traversent herbes marines et laminaires, et se tiennent à la bonne hauteur
  sur un lit ou une dalle basse (un chat couché sur un lit flottait au-dessus).
- Sprinter ou nager dans l'eau n'est plus annulé cinq fois par seconde par la mise à jour de
  l'air.

- Les clôtures en chêne noir des structures étaient remplacées par de la pierre.

- Accroupi avec un objet en main, cliquer sur un coffre, une porte ou un autre bloc utilisable pose l'objet au lieu d'utiliser le bloc, comme dans le jeu (on peut donc poser un coffre contre un autre).
- Armure enfilée d'un clic droit : l'échange n'est plus fait deux fois quand le jeu envoie aussi sa propre demande, ce qui le défaisait côté serveur.
- Effet de rapidité : le sprint ne s'interrompt plus (la vitesse envoyée au jeu tient compte du sprint, et repart à chaque changement d'allure).
- Les zombies et les squelettes coulent et marchent au fond de l'eau au lieu d'y flotter ; le noyé nage toujours.
- En bateau, le joueur est assis dans la coque et non plus dessous.

### Modifié

- `/enchant` applique les règles du jeu : un enchantement ne va que sur les objets qui l'acceptent, et pas avec un enchantement qu'il exclut. Les objets de plugins acceptent tout.

## [0.0.6] — 2026-11-25

### Ajouté

- Créatures volantes : le blaze (il tire des petites boules de feu), le ghast (ses boules de feu explosent) et le phantom (il tourne au-dessus du joueur, fond sur lui et mord ; il brûle au soleil). Par `/summon` ou `server.entities.spawn`. Une créature de plugin bâtie sur l'un d'eux vole aussi.
- API de gestion à distance : `api-port` dans `server.properties` ouvre une petite API HTTP (JSON). Un jeton de lecture donne l'état du serveur, les joueurs, les objets et les blocs ; un jeton d'administration permet en plus de désactiver ou réactiver un objet ou un bloc à chaud, de recharger les plugins et de lancer une commande de console. Éteinte par défaut, et limitée à la machine elle-même tant que `api-bind` ne dit pas autre chose. Voir `docs/API.md`.
- Tableau de bord web : l'API sert une page (à l'adresse de l'API, dans un navigateur) avec une barre de navigation, un thème sombre et un thème clair. Elle montre l'état du serveur, les joueurs, les objets et les blocs, les packs, et donne les actions d'administration. Elle fonctionne sur téléphone.
- Analyse de la carte (`POST /v1/scan`, et l'onglet Analyse du tableau de bord) : le compte de tous les objets rangés dans les conteneurs et chez les joueurs, présents ou absents, et ce qui ressemble à une duplication — piles impossibles, conteneurs au contenu identique, objets désactivés encore en circulation, détenteurs d'objets rares.
- Images des objets et des blocs dans le tableau de bord (`GET /v1/texture`). Celles de vos objets et blocs viennent de vos packs de ressources, chiffrés ou non ; celles du jeu, d'un pack que vous déposez vous-même dans `vanilla_resource_pack/` (Basalt n'en livre aucune).
- Gestion des joueurs à distance (`POST /v1/players/action` et la fiche d'un joueur dans le tableau de bord) : téléporter à des coordonnées ou auprès d'un autre joueur, changer le mode de jeu, donner un objet ou un effet, écrire, soigner, vider l'inventaire, tuer, expulser.
- Serveurs chargés : la liste des joueurs de l'API vient par pages avec recherche côté serveur ; les listes d'objets et de blocs sont composées une fois puis resservies ; les projectiles ne testent plus que les joueurs et créatures voisins ; le calcul de lumière des apparitions de monstres est plafonné par seconde et réparti entre les joueurs.
- Chiffrement des packs de ressources : `basalt encrypt-pack <pack>` (sans démarrer le serveur), `encryptpack <pack>` en console, ou `POST /v1/packs/encrypt` par l'API. Écrit le pack chiffré et sa clé à côté de l'original.
- Accès à l'API depuis l'extérieur : huit jetons refusés en dix minutes écartent une adresse dix minutes (`429`), l'adresse du visiteur est lue derrière un tunnel ou un serveur HTTPS local, `apitoken reset` renouvelle les jetons sans redémarrer, et le tableau de bord prévient quand la page n'est pas chiffrée. `docs/API.md` détaille Tailscale, le tunnel Cloudflare, SSH et le serveur HTTPS.
- Carte en direct dans le tableau de bord (`GET /v1/map`) : le monde vu du dessus autour des joueurs, leurs positions rafraîchies toutes les deux secondes, et un clic sur un bloc pour le remplacer, le retirer ou y téléporter un joueur (`GET` et `POST /v1/world/block`, `POST /v1/world/fill`). Seul le terrain déjà en mémoire est montré : la carte ne fait rien générer.
- Carte en relief dans le tableau de bord (`GET /v1/world/chunks`, `GET /v1/entities`) : le terrain chargé dessiné en cubes, les joueurs et les créatures dans une boîte à leur taille avec leur nom, et un clic pour viser un bloc précis. Un chunk n'est renvoyé que s'il a changé.
- Couleurs de la carte tirées des textures : la moyenne de la texture du dessus de chaque bloc, lue dans vos packs puis dans `vanilla_resource_pack/` (PNG et TGA). Sans le pack du jeu, la carte garde ses couleurs approchées.
- Vraies textures dans la carte en relief (`GET /v1/world/atlas`, `GET /v1/world/skin`) : avec le pack du jeu, chaque face de bloc porte sa texture et les joueurs sont dessinés en Steve, tournés comme en jeu.
- Feu : le briquet et la boule de feu allument un feu, qui brûle les blocs inflammables (selon les données du jeu), gagne ses voisins et s'éteint faute de combustible ; la lave enflamme ce qui brûle près d'elle, la petite boule de feu du blaze aussi. `fire-spreads=false` l'empêche de se propager.
- Brûlures : se tenir dans le feu ou la lave blesse et enflamme les joueurs comme les créatures ; l'eau éteint ; le blaze, le ghast et le wither squelette y sont insensibles.
- TNT : allumée au briquet, par le feu ou par une explosion, elle clignote, tombe et explose au bout de sa mèche (quatre secondes, moins dans une réaction en chaîne).
- Les effets en cours sont gardés quand un joueur se déconnecte, et reprennent à son retour pour le temps qu'il leur restait. Sa vitesse de marche est recalculée à ce moment-là (vitesse, lenteur).
- Mines abandonnées : au-dessus d'une grotte, la galerie passe sur un plancher de planches ; les rails et les étais ne flottent plus dans le vide.
- Noyade : la tête sous l'eau, un joueur perd son air en quinze secondes (les bulles s'affichent), puis un cœur par seconde ; la respiration aquatique l'en dispense.
- Nature : l'herbe gagne la terre voisine et meurt sous un bloc opaque ou sous l'eau ; une pousse d'arbre devient un arbre quand elle a la place (chêne, bouleau, épicéa et les autres essences sur le modèle du chêne).
- Créatures : un zombie sur vingt apparaît bébé (plus rapide, il ne grandit pas) ; le blaze blesse aussi au contact.
- Enchantements : un objet peut en porter jusqu'à cinq ; il brille, les affiche dans son infobulle, et les garde dans l'inventaire, au sol, dans les coffres et d'une session à l'autre. `/enchant <joueur> <enchantement> [niveau]` enchante l'objet tenu en main. Agissent déjà : protection, protection contre le feu, chute amortie, tranchant, aura de feu, solidité, efficacité, puissance, infinité, apnée.
- Les coffres gardent la variante et l'usure des objets (une potion rangée restait une bouteille d'eau après un redémarrage).
- Clic droit avec une pièce d'armure en main : elle est enfilée (celle qu'elle remplace revient en main). Le serveur la croyait restée dans la barre d'objets, et elle restait affichée dans sa case d'armure après avoir été retirée.
- La case de la barre d'objets tenue en main est gardée d'une session à l'autre. La vie et la faim sont redonnées au jeu deux secondes après l'arrivée : il affichait des barres pleines.
- Objets et blocs désactivés (`disabled.txt`) : on ne peut plus les poser ni s'en servir, sans toucher au monde.
- Potions : `potion` se boit, `splash_potion` et `lingering_potion` se lancent et éclaboussent les joueurs à moins de quatre blocs. Les 43 variantes du jeu sont reconnues. `/give <joueur> <objet> [quantité] [variante]` accepte un numéro, ou le nom d'une potion (`give Alex splash_potion 1 poison`).
- Sorcière : elle lance des potions de poison, de lenteur, de dégâts ou de faiblesse. Plugins : `potion` pour les créatures qui lancent des `splash_potion`.
- Aliments à effets : pomme dorée, chair putréfiée, poulet cru, œil d'araignée, pomme de terre empoisonnée, poisson-globe.
- Phantoms : la nuit, ils viennent d'eux-mêmes chercher les joueurs en survie restés trois jours sans dormir (ni mourir), à ciel ouvert. Dormir une nuit les écarte.
- Feu : la petite boule de feu du blaze enflamme le joueur cinq secondes (un demi-cœur par seconde). L'eau l'éteint, et l'effet de résistance au feu en protège.
- Boule de feu du ghast : un joueur qui la frappe la renvoie là où il regarde.
- Le blaze tire par rafales de trois.

### Modifié

- Grosses charges de TNT : quatre explosions au plus par tick, et le butin d'une explosion tombe en quelques piles au lieu de centaines d'objets. Le rapport de mesures détaille le feu, la TNT, les effets et l'API.
- La bedrock, les barrières et les blocs techniques ne cèdent à rien (explosion, feu, minage hors créatif), quoi qu'en disent les données ou un plugin ; seul un joueur en créatif les casse.
- Le vide sous le monde : les objets au sol et la TNT amorcée y tombent et disparaissent, au lieu de rester posés sur un fond invisible. Un objet brûlé par la lave ou le feu grésille.
- La rapidité et la lenteur agissent dès qu'on marche : le serveur donne au jeu la vitesse correspondante quand un effet commence ou finit, et le contrôle des déplacements en tient compte.
- Explosions calculées comme dans le jeu : des rayons partent du centre et s'usent dans chaque bloc selon sa résistance, si bien qu'un mur abrite ce qui est derrière lui. Une TNT laisse tomber tous les blocs qu'elle souffle, saute légèrement à l'allumage et siffle.
- Le phantom attaque comme dans le jeu : il tourne autour d'un point fixé 20 à 40 blocs au-dessus de l'endroit où était sa proie, sur un cercle de 5 à 15 blocs, ne pique que toutes les dix à vingt secondes et renonce s'il la manque.
- Le squelette, le vagabond et le pillard lèvent leur arme quand ils ont une cible : le serveur annonce cette cible au jeu.
- Créatures alignées sur les fiches du jeu : le ghast repère et tire jusqu'à 64 blocs, le blaze jusqu'à 48, le phantom et l'enderman repèrent à 64 ; la boule de feu du ghast file à 1,6 bloc par tick et celle du blaze à 1,3 ; le squelette tire toutes les 3 secondes, le pillard à 8 blocs ; l'enderman en colère court moitié plus vite ; la poule a sa vraie boîte (0,6 × 0,8).
- Le tir d'un blaze et celui d'un ghast font leur propre bruit, plus celui de l'arc. La sorcière vise comme dans le jeu (potion moins en cloche), et le lancer de potion du joueur a la même force quel que soit l'angle.
- La petite boule de feu (`small_fireball`) n'explose plus à l'impact, comme dans le jeu ; seule la grosse (`fireball`) explose.

## [0.0.5] — 2026-11-24

### Ajouté

- **Monstres** : quinze monstres du jeu. Zombie, momie, noyé, zombie-villageois, araignée, araignée venimeuse (elle empoisonne), poisson d'argent, wither squelette et vindicateur frappent ; squelette, vagabond et pillard tirent des flèches ; le creeper explose ; l'enderman, neutre, ne répond qu'aux coups et se téléporte ; le slime a trois tailles et se divise en mourant. Tous par `/summon` ou `server.entities.spawn`.
- **Apparition dans le noir** : zombies, squelettes, creepers et araignées apparaissent autour des joueurs en survie là où il fait noir, la nuit en surface et le jour dans les grottes. Une torche (ou tout bloc lumineux) les écarte. Ils disparaissent au loin, et zombies et squelettes brûlent au soleil. `spawn-monsters=false` pour un monde paisible.
- **Lumière** calculée selon les règles du jeu : elle contourne les murs, faiblit de 1 par bloc, et le ciel éclaire ce qui est à découvert.
- **Projectiles et explosions.** `mob-griefing=false` : les explosions blessent sans rien casser.
- **Arc** : un joueur le bande (clic tenu) et tire en relâchant ; pleine puissance en une seconde (6 points de dégâts). Une flèche est consommée et l'arc s'use, sauf en créatif.
- **Armure** : elle absorbe 4 % des dégâts par point (60 % pour une armure de fer complète, 80 % en diamant) contre les coups, les flèches et les explosions, et chaque pièce s'use. Elle se voit sur le joueur chez les autres. Les zombies ont leur armure naturelle.
- **Effets des joueurs** : commande `/effect <joueur> <effet> [secondes] [niveau]` et `/effect <joueur> clear`. Les trente effets du jeu s'affichent ; régénération, poison, flétrissement, soin et dégâts instantanés, faim, satiété, force, faiblesse et résistance agissent côté serveur.
- Les créatures se poussent au lieu de se traverser, et un joueur les pousse. Les araignées escaladent les murs quand elles poursuivent un joueur.
- Une demi-seconde d'invulnérabilité suit chaque coup reçu, comme dans le jeu : entouré de monstres, un joueur n'encaisse pas un coup par monstre et par seconde.
- Plugins, créatures : `hostile`, `attackDamage` et `sight` ; `projectile`, `projectileDamage`, `shootInterval` et `shootRange` pour en faire des tireurs ; `explosion` pour en faire des bombes.
- Plugins : `server.entities.shoot(...)` pour tirer un projectile, les événements `ProjectileHitEvent` et `ExplosionEvent`, et `joueur:addEffect`, `removeEffect`, `clearEffects`.
- Plugins, blocs créés : boîte réglable avec `width` et `height` (une dalle : `height = 0.5`).

### Modifié

- Nettoyage du code signalé par l'analyseur (constructions inutiles, bornes écrites à la main).
- Feuille de route mise à jour.

### Corrigé

- Pose de blocs : un bloc plein ne se pose plus là où se tient un joueur ou une créature (pour monter, il faut sauter d'abord).
- Bloc qui tombe (sable, gravier) : l'eau et la lave voisines comblent maintenant le trou qu'il laisse.
- Golem de fer des villages : il pouvait naître sur le puits ou sur un toit et y rester coincé. Il naît maintenant sur un endroit dégagé de la place, et un golem déjà coincé y est reposé.
- Eau : casser un bloc à côté d'une herbe marine ou d'une algue laisse maintenant l'eau s'y écouler (ces plantes n'étaient pas comptées comme de l'eau).
- Grande herbe marine : en casser une moitié emporte l'autre, qui laisse de l'eau.
- Réapparition : après une mort (ou un réveil), le joueur retrouve sa boîte de joueur debout ; il ne passe plus sous un bloc comme s'il rampait.
- `/summon` en jeu : toutes les créatures créées par les plugins y sont proposées et acceptées, pas seulement celles qui ont leur propre apparence.
- Terrain : pétales de cerisier, fleurs sauvages et feuilles mortes ne restent plus perchés sur une autre plante ; ils ne tiennent que sur le sol.

## [0.0.4] — 2026-11-24


### Ajouté

- Créatures créées par les plugins : apparence propre avec `ownModel = true` — le pack de ressources définit la créature sous son nom (modèle, image), et elle est déclarée au jeu à la connexion.
- Plugins : événements sur les créatures, celles du jeu comme celles des plugins — `CreatureSpawnEvent` (annulable), `CreatureDamageEvent` (annulable, dégâts modifiables) et `CreatureDeathEvent`. `getEntity()` rend la créature (`getType`, `getHealth`, `getPosition`…) et permet d'agir sur elle (`setHealth`, `setNameTag`, `kill`, `remove`).
- Plugins : créer des créatures à partir de celles du jeu. `server.entities.create("monserveur:vache_doree", { looks = "minecraft:cow", name, health, speed, scale, width, height, drops, xp })` garde l'apparence et le comportement de l'espèce avec ses propres valeurs ; `server.entities.spawn(nom, x, y, z)` fait apparaître une créature, du jeu ou créée. Voir « Créer des créatures » dans `docs/PLUGINS.md`.
- Tutoriel `docs/VSCODE.md` pour écrire ses plugins dans Visual Studio Code, et fichier `.luarc.json` à la racine : il suffit d'installer l'extension Lua et d'ouvrir le dossier du serveur.
- Plugins : créer des blocs nouveaux. `server.blocks.create("monserveur:minerai", { name, texture, hardness, light, friction, category, group, drops, falls… })` ; le bloc est déclaré au jeu des joueurs, avec l'objet qui le pose et sa place dans le menu créatif. Images par face (`textureTop`, `textureBottom`), `transparent`, forme (`geometry`), `solid`, outil exigé (`tool`, `tier`), expérience (`xp`, `xpMax`). Blocs à états : orientation à la pose (`rotation = "axis"` ou `"facing"`, `textureFront`) et stades de croissance (`stages`). Voir « Créer des blocs » dans `docs/PLUGINS.md`.

### Retiré

- L'ancien terrain propre à Basalt. `level-type` vaut désormais `vanilla` (comme le jeu), `flat` ou `plugin:<nom>` ; `normal` reste accepté et désigne le terrain du jeu. Un monde créé avec l'ancien terrain est repris avec celui du jeu, et la console le signale.

## [0.0.3] — 2026-11-23

### Ajouté

- Packs de ressources, réglés comme sur PocketMine dans `resource_packs/resource_packs.yml` : `resource_stack` liste les `.mcpack` et `.zip` à envoyer aux joueurs, `force_resources` les rend obligatoires ; pack chiffré avec sa clé dans un fichier `.key`. Voir `docs/PACKS.md`.
- Objets créés par les plugins : présents dans le menu créatif, dans l'onglet (`category`) et le groupe (`group`) choisis ; `creative = false` pour les en écarter.
- Plugins : événement `PlayerItemUseEvent` (clic avec un objet en main, annulable), pour donner un effet à un objet.
- Plugins : créer des objets nouveaux. `server.items.create("monserveur:rubis", { name, icon, maxStack, glint, food, saturation, alwaysEdible, leftover, durability, attackDamage, handEquipped })` ; l'objet est déclaré au jeu des joueurs à leur connexion, avec l'image d'un objet du jeu. Voir « Créer des objets » dans `docs/PLUGINS.md`.
- Plugins : modifier les objets et les blocs du jeu. `server.items.modify(nom, { food, saturation, leftover, durability, attackDamage })` et `server.blocks.modify(nom, { drops, falls, needsFloor, breakable })` ; `reset` pour revenir à la règle du jeu. Voir « Modifier objets et blocs » dans `docs/PLUGINS.md`.
- Plugins dans VS Code : `docs/vscode/basalt-api.lua` décrit l'API pour l'extension Lua (complétion, aide, fautes signalées) ; mode d'emploi dans `docs/PLUGINS.md`.
- Buissons à baies : un clic cueille les baies mûres (une ou deux, deux ou trois au dernier stade) et le buisson repart.
- Objets : chaque pile porte désormais sa variante et son usure, dans l'inventaire, au sol, dans la sauvegarde du joueur et sur le réseau.
- Lits de couleur : un lit pris au menu créatif garde sa couleur une fois posé, et la rend quand on le casse.
- Durabilité : pioches, haches, pelles, houes, épées et cisailles s'usent (un cran pour leur usage, deux pour l'autre) et cassent une fois usées ; la barre d'usure s'affiche. Outils, lits et autres objets uniques ne s'empilent plus.
- Minage : la vitesse des fissures suit l'outil tenu (le bon outil va plus vite, sans l'outil exigé c'est bien plus lent).
- Plugins : sept événements pour la survie et le monde — `PlayerItemConsumeEvent`, `PlayerExhaustEvent`, `PlayerExperienceChangeEvent`, `PlayerBedEnterEvent`, `PlayerBedLeaveEvent`, `LeavesDecayEvent`, `BlockFallEvent` — tous annulables sauf le lever du lit (voir `docs/PLUGINS.md`).
- Croissance (ticks aléatoires autour des joueurs, à la cadence du jeu) : blé, carottes, pommes de terre et betteraves poussent en huit stades, plus vite sur une terre arrosée ; les tiges de melon et de citrouille donnent leur fruit ; canne à sucre et cactus montent jusqu'à trois blocs ; l'herbe gagne la terre voisine ; la terre labourée s'arrose près de l'eau (4 blocs), sèche sinon et redevient de la terre si rien n'y pousse ; buissons à baies et verrues du Nether mûrissent. Événement `BlockGrowEvent` pour les plugins.
- Récoltes : une culture mûre rend sa récolte et de quoi replanter (blé et graines, 2 à 5 carottes ou pommes de terre, betterave et graines) ; pas mûre, seulement la graine.
- Pose : un bloc qui a besoin d'un support ne se pose que là où le jeu l'accepte — culture sur de la terre labourée, fleur ou pousse sur de la terre ou de l'herbe, cactus sur du sable, canne à sucre au bord de l'eau, torche, rail ou échelle contre un bloc plein. On ne peut plus empiler une plante sur une autre.
- Houe : un clic laboure l'herbe, la terre et les chemins (la terre stérile redevient de la terre).
- Minage : le bruit du bloc qu'on frappe, pour le joueur et ceux qui sont autour.
- Faim : courir, sauter, nager, casser des blocs et encaisser des coups fatiguent ; la
  fatigue entame la satiété puis la barre de faim. Barre à 18 ou plus, la vie remonte (plus
  vite le ventre plein) ; vide, le joueur dépérit jusqu'à un demi-cœur. Les aliments se
  mangent (clic maintenu) et rendent faim et satiété comme dans le jeu ; bol et fiole vides
  restent en main. Pas de faim en créatif.
- Expérience : créatures tuées, minerais cassés (charbon, diamant, émeraude, lapis, quartz,
  redstone), échanges avec les villageois et naissances d'animaux en donnent ; les niveaux
  suivent le barème du jeu. La mort la fait perdre (sauf `keep-inventory`). Elle est
  créditée directement : pas encore d'orbes à ramasser.
- Orbes d'expérience : créatures tuées, minerais cassés et naissances lâchent une orbe, qui file vers le joueur proche et tinte quand il la ramasse ; fanfare à chaque niveau gagné.
- Blocs : miettes et bruit quand un bloc est cassé, bruit de la matière quand il est posé, fissures et éclats pendant le minage (durée d'après la dureté du bloc, sans tenir compte de l'outil).
- Pétales roses, fleurs sauvages et feuilles mortes : en reposer sur une touffe l'étoffe (jusqu'à quatre) au lieu de poser un second bloc au-dessus.
- Lits : on ne peut plus se coucher dans le lit où dort un villageois.
- Blocs qui tiennent sur un support : fleurs, herbes, pousses, champignons, cultures, canne à sucre, cactus, bambou, torches, lanternes, échelles, boutons, leviers, rails, tapis, plaques de pression, panneaux, portes, neige… se décrochent et tombent en objet quand le bloc qui les porte disparaît, de proche en proche. Une plante ou une porte en deux moitiés part en entier pour un seul objet.
- Gravité : sable, sable rouge, gravier, béton en poudre et enclumes tombent quand rien ne les porte (bloc cassé dessous, ou posés dans le vide), toute la colonne suit.
- Feuilles : privées de tronc (à plus de 6 blocs, de feuille en feuille), elles dépérissent en quelques secondes et laissent parfois une pousse, un bâton ou une pomme. Les feuilles posées par un joueur restent.
- Lits : un lit posé a ses deux moitiés (le pied devant le joueur, l'oreiller au-delà), et casser l'une emporte l'autre pour un seul lit rendu. Manger fait du bruit (mastication, puis rot).
- Lits : un clic fixe le point de réapparition (enregistré avec le joueur) ; la nuit, le
  joueur s'y couche, et la nuit passe quand tous les joueurs dorment depuis 5 secondes. Si
  le lit a disparu, on réapparaît au point du monde.
- Rapport de mesures : une ligne « Départs depuis le démarrage » compte les joueurs partis, par cause (partis d'eux-mêmes, liaison perdue, jeu figé, données non lues…).
- `nethernet-threads` (1 par défaut, 16 au plus) : répartit les liaisons NetherNet des joueurs sur plusieurs fils, sans changer de port. Un seul fil plafonnait vers un millier de joueurs.
- Côté joueur de NetherNet (`src/network/nethernet_client.rs`) : une liaison vers un serveur
  Basalt pour les joueurs simulés. Avec `local-bots=true`, les joueurs simulés de cette
  machine entrent aussi par NetherNet (sans compte, pseudo en « Bot… », sans limite de
  connexions par adresse).
- Villageois, la vie du village : la nuit ils se couchent dans un lit libre de leur maison
  et se lèvent au matin (un coup les réveille) ; leur métier vient du poste de travail
  libre le plus proche de chez eux (composteur, pupitre, tonneau…), un poste cassé le leur
  retire tant qu'ils n'ont rien échangé, un poste posé en donne un à un villageois sans
  métier ; ils passent à leur poste dans la journée ; deux adultes côte à côte font un
  petit s'il reste un lit libre dans le village, et le petit prend un métier en grandissant.
  Pour rentrer chez eux, aller au rendez-vous ou à leur poste, ils suivent un vrai chemin
  (détours, marches, portes) au lieu de marcher droit devant eux, et en cherchent un autre
  s'ils restent bloqués.
- Échanges avec les villageois : un clic sur un villageois qui a un métier ouvre l'écran
  d'échange. Deux offres par niveau, celles de son métier : il achète des matières
  premières contre une émeraude et vend ses produits. Le serveur vérifie le prix payé.
  Chaque échange lui rapporte de l'expérience ; il monte de niveau (novice, apprenti,
  compagnon, expert, maître), ce qui déverrouille ses offres suivantes dans l'écran et
  change l'insigne à sa ceinture. Une offre s'épuise après 12 ou 16 échanges et se
  recharge deux fois par jour, aux heures de travail. Niveau et usure sont enregistrés.
  Le villageois ne bouge pas pendant l'échange et se fait entendre (« hmm » le jour, à
  l'ouverture de l'échange, quand il est conclu). Les objets que le jeu vend enchantés
  le sont ici sans enchantement ; pas de cartes au trésor ni d'expérience pour le joueur.
- Golems de fer : un par village, au pied de la cloche. Il reste dans le village, s'en
  prend au joueur qui frappe un villageois ou un golem (jamais en créatif), l'envoie en l'air
  d'un coup de bras, ne recule pas sous les coups et laisse du fer et des coquelicots.
  `/summon iron_golem` fonctionne aussi.
- Golem de fer à bâtir : une citrouille sculptée (ou une citrouille-lanterne) posée au sommet
  d'un T de quatre blocs de fer ; celui-là ne s'en prend jamais aux joueurs. Un lingot de fer
  répare un golem blessé (25 points de vie), et ses fissures suivent sa vie.
- Cloches : un clic les fait sonner et se balancer, pour tous les joueurs des environs.
- Loups : meutes de quatre dans les taïgas, les bosquets enneigés et (plus rarement) les
  forêts ; sauvages, ils chassent moutons et lapins et se retournent en meute contre le
  joueur qui en frappe un. Un os les apprivoise une fois sur trois : collier rouge (à
  teindre), 40 points de vie, assis ou debout d'un clic, ils suivent leur maître (et
  réapparaissent près de lui s'ils sont distancés), attaquent ce qu'il frappe et le loup
  qui le mord ; la viande les soigne, puis les rend amoureux (louveteau apprivoisé, au
  même maître). `/summon wolf`.
- Chats : errants dans les villages (près des lits), onze pelages ; sauvages, ils fuient le
  joueur qui ne leur tend pas de poisson et chassent les lapins. Morue ou saumon crus les
  apprivoisent une fois sur trois : collier (à teindre), assis ou debout d'un clic, ils
  suivent leur maître ; le poisson les soigne et les rend amoureux (chaton apprivoisé).
  `/summon cat`.
- Villageois : les villages sont habités, près des lits, au costume du
  biome et avec un métier (ou « nigaud ») ; ils se promènent sans quitter leur village,
  regardent les joueurs, fuient sous les coups. Ils ouvrent les portes en bois devant eux, qui se referment après
  leur passage (avec leur bruit), et vont régulièrement passer la porte la plus proche
  pour sortir de chez eux ou y rentrer. `/summon villager`.
- Jour et nuit : l'heure avance chez les joueurs (une journée dure 20 minutes, comme dans
  le jeu) ; `/time set` continue de la régler.
- Emploi du temps des villageois : la journée ils vaquent dans le village, l'après-midi
  (9000 à 11000) les adultes se retrouvent au centre, la nuit (à partir de 12000) chacun
  rentre chez lui par sa porte et n'en bouge plus jusqu'au matin.

### Modifié

- Code rangé en gabarits, à la manière de PocketMine, sans changement en jeu : `item/consumable.rs` (ce qui se mange : faim, satiété, durée, reste), `item/durable.rs` (ce qui s'use), `block/behavior.rs` (ce qui tombe, tient sur un sol, pousse, dépérit). Le serveur interroge les gabarits au lieu de connaître objets et blocs par leur nom. Nouvelle page `docs/ARCHITECTURE.md`.
- `max-visible-players` vaut 0 par défaut, et 0 retire le plafond : chacun voit tous les joueurs à portée de vue (avant, le défaut était 48 et 0 n'affichait personne). Un `server.properties` existant garde sa valeur.
- Arrêt du serveur dans l'ordre de PocketMine : les joueurs sont enregistrés, puis les plugins désactivés et attendus (sans limite de temps ; 2 s avant, et sans attente s'ils étaient occupés), puis le monde écrit et l'écriture sur le disque attendue jusqu'au bout (60 s au plus avant). Ce qu'un plugin demande en se désactivant est encore appliqué et enregistré.
- Windows : Ctrl+C arrête le serveur proprement, comme la commande `stop` (avant, Windows tuait le processus sans rien enregistrer). Fermer la fenêtre déclenche aussi l'enregistrement, dans les quelques secondes que Windows accorde.
- Plugins : l'état du serveur transmis à chaque événement (liste des joueurs) n'est plus recopié pour chaque plugin, ce qui coûtait plus d'une milliseconde par événement avec plusieurs centaines de joueurs.
- Foules : la position de chaque joueur est mise en forme une seule fois par tick au lieu d'une fois par spectateur, et les rafraîchissements sont étalés sur plusieurs ticks (fin des à-coups à plusieurs centaines de joueurs regroupés).
- Tests de bout en bout : ils passent par un transport de test (`src/network/transport.rs`,
  TCP, cette machine seulement, ouvert par programme uniquement) au lieu de RakNet.
- Outil de charge (`examples/stress.rs`) : les joueurs simulés se connectent par NetherNet.
- Documentation : le README est refait (pourquoi choisir Basalt, fonctions, installation,
  crédits, téléchargements et Discord). Ses longues sections partent dans `docs/` : le monde,
  le réseau et la sécurité, les performances, la console, le développement, et une feuille
  de route à cases cochées.

### Retiré

- RakNet : l'ancien transport du jeu (avant la 1.26.60) est retiré du serveur, avec son
  chiffrement, son écoute IPv6 (`server-portv6`), sa réponse aux pings et l'auto-test du
  démarrage. Les joueurs n'entrent plus que par NetherNet ; le port 19132 en UDP ne sert
  plus (restent 19132 en TCP et 19140 en UDP). Seul l'outil de capture parle encore RakNet,
  au serveur officiel, qui n'accepte pas autrement un joueur sans compte.
- Ménage du code : environ 310 lignes jamais appelées supprimées (anciens essais d'écriture
  des chunks, chunk plat de test, fonctions de protocole remplacées depuis), ainsi que les
  variables et imports devenus inutiles. Aucun changement de comportement.

### Corrigé

- Après une coupure pour « jeu figé » (ou un départ juste après l'apparition), le serveur se rabattait sur une liste d'objets vide jusqu'au redémarrage : plus de menu créatif ni d'échanges avec les villageois, pour tout le monde. Ce repli automatique est retiré, et un joueur n'est tenu pour figé qu'après 60 secondes sans mouvement (15 avant).
- `/timings on` ne ralentit plus le serveur sous forte charge : chaque fil compte dans son coin et verse ses mesures dix fois par seconde, au lieu de prendre un verrou commun à chaque mesure (les fils du réseau se le disputaient, et les temps mesurés en étaient gonflés).
- Villages : devant les portes, les deux marches qui encadrent celle du milieu forment de nouveau des coins. La marche du milieu est un point d'attache du plan, que le calcul des coins ne voyait pas comme un escalier.
- Les objets dont le bloc porte un autre nom se posent : canne à sucre, graines, carotte, pomme de terre, redstone, ficelle, baies, fèves de cacao, répéteur, comparateur. Avant, le jeu dessinait un bloc que le serveur n'avait pas posé.
- La canne à sucre cassée à la main rend bien son objet (son nom d'objet n'était pas reconnu).
- Villageois : le réassort des échanges n'était pas retenu quand le villageois était déchargé (redémarrage, joueur parti puis revenu) ; il restait alors épuisé à la première visite suivante. Le dernier réassort est enregistré avec le villageois.
- L'heure du monde (jours écoulés compris) est enregistrée et reprise au démarrage : chaque redémarrage ramenait le monde au premier matin.
- L'avertissement « le jeu s'est figé » n'est plus écrit à chaque tick pour le même joueur en attendant sa coupure.
- Charge : l'arrivée d'un joueur n'attend plus la fin de toutes les écritures en cours sur le
  disque, seulement celle de sa propre sauvegarde. Pendant la sauvegarde périodique de 500
  joueurs, chaque arrivée figeait le serveur une demi-seconde.
- Charge : un événement de plugin que personne n'écoute (`save`, `connect`, `login`, `load`,
  `join`…) ne réveille plus le fil des plugins. Avec 1 250 joueurs simulés, la sauvegarde
  périodique figeait le serveur 0,8 s en moyenne (2 s au pire) à cause de l'événement `save`
  envoyé pour chaque joueur, et chaque arrivée coûtait 5 ms d'attente.
- Créatures dans l'eau : contre une berge de la hauteur de l'eau, elles se hissent dessus au
  lieu d'y buter sans fin (villageois, golems et animaux restaient coincés dans les mares).
- Portillons : ils s'ouvrent toujours en s'éloignant du joueur, quel que soit le côté d'où
  on clique.
- Lapins et chats sauvages ne fuient plus un joueur en créatif ou spectateur.
- Villageois et chats des villages : ils apparaissent dans la maison, au pied du lit, et
  plus sur le toit.
- Structures (plans officiels) : les barrières se relient au portillon voisin quand il
  vient d'un point d'attache du plan, et ne tendent plus un bras vers les fleurs, les
  citrouilles ou les pastèques.
- Villages : la terre mise à nu là où une maison entaille le terrain se couvre d'herbe
  (plus de plaques de terre autour des maisons) ; de même la terre que les plans posent à
  l'air libre, que l'herbe gagne vite dans le jeu.
- Villages : plus d'herbes, de fleurs ni de feuilles mortes poussées sur les chemins.
- Créatures : elles ne sautent plus sur les trappes, barrières, murets, portillons, vitres
  et barreaux (un villageois se retrouvait perché sur une trappe ; les animaux pouvaient
  franchir une barrière d'un saut).
- Villages : le relief épouse la base des maisons comme dans le jeu (la densité du terrain
  est modifiée autour de chaque pièce, sur 12 blocs : comblé dessous, dégagé dessus), au
  lieu d'être taillé en talus après coup ; les rues sont posées sur ce relief adapté. Le
  niveau du sol de chaque pièce est déduit de sa jointure, comme dans le jeu (un lampadaire
  ou une petite maison sont posés sur le sol, une grande maison y enfonce sa couche du bas).
- Villages au bord d'une plage ou d'un désert : les talus autour des maisons sont en sable
  comme le sol d'alentour, plus en blocs d'herbe.

## [0.0.2] — 2026-11-22

### Ajouté

- Logos, bannière GitHub et images Discord en PNG (`docs/images/`), bannière en tête du README.
- Comportements particuliers du jeu :
  - inventaire des montures apprivoisées (accroupi + clic droit, ou touche d'inventaire en
    selle) : selle, armure du cheval, tapis du lama, coffre de l'âne, de la mule et du lama
    (15 cases, 3 par point de force pour le lama), qui tombent à leur mort ; armure, tapis
    et coffre se posent aussi d'un clic droit ;
  - cochon sellé à monter et diriger avec une carotte sur un bâton (qui l'accélère) ;
  - moutons à teindre ;
  - champimeuh brune qui mange une fleur : son prochain bol est une soupe suspecte ;
  - chèvre qui fonce sur les joueurs (2 points de dégâts et un recul ; la hurleuse bien
    plus souvent), perd une corne contre le bois, la pierre, les minerais ou la glace
    compacte, et bondit de bloc en bloc ;
  - lamas en caravane derrière celui qu'on tient en laisse (10 au plus), qui crachent une
    fois sur qui les frappe (le crachat vole jusqu'à lui) ;
  - lapins qui grignotent les carottes plantées ;
  - monture sauvage qui gambade avec son cavalier pendant le dressage.
- Laisses : une laisse en main sur un animal l'attache au joueur, un clic droit sur une
  barrière l'y noue (nœud visible), clic sur l'animal ou le nœud pour détacher ; elle tire
  au-delà de 4 blocs, fort au-delà de 6 et casse à 10, comme dans le jeu. Les animaux
  noués à une barrière le restent après un redémarrage.
- Comportements du jeu pour chaque animal : vitesses du jeu (promenade, fuite, nourriture,
  petit qui suit ses parents), les petits suivent un adulte, les lapins fuient les joueurs
  qui ne leur tendent pas de carotte, les animaux évitent l'eau en se promenant et
  regardent parfois les joueurs proches. Le lama ne suit plus la nourriture ; chevaux, ânes
  et mules apprivoisés suivent les pommes et carottes dorées. Son de l'œuf pondu.
- Montures plus rapides : leur vitesse et la force de leur saut sont envoyées au jeu du
  cavalier (il gardait sinon la plus basse), et chevaux, ânes et lamas se promènent à un
  pas plus proche du jeu.
- Nouveaux animaux, avec les règles d'apparition du jeu : champimeuh (champs de
  champignons ; bol → soupe, seau → lait, cisailles → 5 champignons et elle redevient
  vache), chèvre (sommets ; 2 % de « hurleuses » ; lait), lama (collines venteuses,
  plateaux de savane ; 4 pelages), cheval (plaines, savanes ; 7 robes et 5 motifs), âne
  et mule (un cheval et un âne font une mule, qui n'a pas de petit). Vie, vitesse et saut
  des montures tirés au sort ; elles se soignent et leurs petits grandissent avec leur
  nourriture.
- Montures : clic droit main vide pour monter (s'accroupir pour descendre). Une monture
  sauvage se laisse apprivoiser ou jette son cavalier, de plus en plus patiente à chaque
  essai et quand on la nourrit (règles du jeu) ; apprivoisés, chevaux, ânes, lamas se
  reproduisent (carottes et pommes dorées, bottes de foin pour les lamas). Une selle
  posée sur un cheval, un âne ou une mule apprivoisés permet de les diriger ; elle tombe
  à leur mort.
  Les autres joueurs voient le cavalier assis sur sa monture (sa position leur est donnée
  d'après celle de la monture, pas d'après son jeu qui le place dessous).
  Les sauts d'une monture se voient chez les autres joueurs (en l'air, comme dans le jeu) ;
  une monture qui refuse d'être apprivoisée se cabre. Sons envoyés par le serveur comme le
  serveur officiel : selle posée, tonte, traite, repas, monture en colère, saut et
  atterrissage (pour les autres joueurs).
- Commande `/summon <animal> [position] [minecraft:entity_born | minecraft:on_tame]`.
- Guide d'installation pas à pas pour Windows et Linux : `docs/INSTALLER.md`.
- `/timings report` indique l'état de la machine pendant les mesures (processeur, temps
  volé par l'hébergeur, attente disque, mémoire, swap) et dit si les à-coups viennent d'elle.

### Modifié

- Compilation sur GitHub plus rapide : tests, version Linux et version Windows en même temps
  (la publication attend les trois), au lieu de l'un après l'autre.
- **Versions d'avant la 1.26.60 refusées** (1.26.40 à 1.26.51) : le jeu indique qu'il doit
  être mis à jour. Elles écrivent les objets et plusieurs paquets autrement, et n'étaient en
  pratique pas jouables (inventaire, déplacements). Un `min-protocol` plus bas est relevé à 2225.
- Publication sur GitHub : la version Windows attend que les tests passent (les deux
  versions publiées restent identiques) ; sur une branche, les tests de bout en bout (une
  minute, sensibles à la lenteur de la machine) ne sont plus lancés, seulement pour une
  version officielle (étiquette `v…`).
- Animaux rangés comme dans le jeu : enregistrés avec leur région (`world/entities/`),
  ils ne restent en mémoire que près des joueurs et retournent dans leur région quand
  plus personne n'est proche ; plus de limite au nombre d'animaux du monde. L'ancien
  fichier `mobs.json` est converti tout seul au premier démarrage (gardé en
  `mobs.json.ancien`).
- Distance de simulation réglable (`tick-distance`, 4 par défaut comme le serveur
  officiel) : au-delà, les animaux restent figés.
- Les fils de fond (génération du terrain, préparation des chunks, écritures disque)
  tournent en priorité basse sous Linux : la boucle du jeu passe avant eux quand la
  machine est chargée.

### Corrigé

- Monture dirigée : dégâts de chute à l'atterrissage, comme dans le jeu (au-delà de 3 blocs,
  moins 5 pour le cheval, l'âne et la mule ; rien dans l'eau).
- Inventaire d'une monture : la selle de l'âne et de la mule apparaît dans sa case, et les
  objets gardent leur numéro de pile d'une demande à l'autre (retirer la selle ou l'armure
  était refusé).
- Inventaire d'une monture : la selle et l'armure (ou le tapis) posées apparaissent dans
  leurs cases (envoyées dans le conteneur « équipement de monture », et plus en double dans
  la fenêtre). Le jeu plantait dès qu'on prenait un objet, l'écran ouvert : le contenu
  était envoyé sous un nom de conteneur qui n'est pas celui de l'écran.
- Montures : leurs données d'entité annoncent maintenant leur inventaire (écran de monture,
  nombre de cases). À zéro, le jeu plantait dès qu'on prenait un objet dans l'écran.
- Montures : à la première ouverture de leur inventaire, les cases de selle et d'armure
  n'avaient pas d'icône et refusaient les objets. Leur description est maintenant envoyée
  avant l'ouverture de l'écran, puis répétée après.
- Écran de monture : le jeu ferme en passant une fenêtre « -1 » ; Basalt prenait ça pour la
  fermeture de l'écran et refusait ensuite tout geste dans le coffre de l'âne. Cette
  fermeture est maintenant ignorée. La selle de l'âne est envoyée avec les deux cases
  d'équipement, comme pour le cheval.
- Inventaire des montures refait comme le jeu officiel : l'écran s'ouvre par le seul paquet
  des cases d'équipement (plus d'ouverture de conteneur en double, qui donnait des cases
  sans icône puis un écran figé) ; l'âne et la mule ont la selle seule et un coffre dont
  les cases sont comptées à partir de 1 ; le lama a son tapis et 3 cases de coffre par
  point de force ; les données d'entité annoncent 2 cases pour le cheval, 16 pour l'âne,
  la mule et le lama, et la force du lama.
- Âne, mule ou lama portant un coffre : la selle (ou le tapis) est envoyée en tête de la
  liste du coffre ; envoyée à part, elle était effacée à l'écran.
- Monture quittée en plein saut : le serveur la fait retomber et renvoie son état à tous,
  à la descente puis à l'atterrissage (elle gardait la pose du saut).
- Lama : il ne crache plus sur un joueur en créatif ou spectateur.
- Lama : son tapis se pose et se retire par l'inventaire (le jeu désigne sa case par le
  numéro 0, Basalt attendait le numéro 1).
- Crachat du lama : il part de la bouche et vole jusqu'à sa cible au lieu de rester immobile
  au-dessus du lama (données de projectile, position redessinée à chaque tick).
- Un jeu qui refusait les animaux les supprimait pour tout le serveur (et de la sauvegarde) :
  le refus est maintenant seulement signalé.
- Les animaux qui se promenaient renonçaient en plein saut devant une marche d'un bloc
  (ils sautaient sur place) ; le lapin, qui avance par bonds, ne la franchissait jamais.
- Boîte de collision des petits et des lapins trop petite (réduite deux fois : par
  Basalt puis par le jeu, qui applique lui-même la taille d'affichage).
- Un poulain (ânon, mule, petit lama) naît apprivoisé, comme dans le jeu ; un poulain
  tient sa vie, sa vitesse et son saut de la moyenne de ses parents et d'un tirage.
- Une monture apprivoisée mais blessée mangeait la carotte ou la pomme dorée sans devenir
  amoureuse : elle est maintenant soignée et prête à avoir un petit en même temps.
- Un joueur parti en selle revenait au point d'apparition du monde : il était enregistré
  à la position que donne son jeu, sous sa monture (dans le sol). Il est maintenant
  enregistré (et descend) debout à la place de sa monture ; et un joueur un peu enfoncé
  à son retour remonte jusqu'à 8 blocs au même endroit plutôt que d'être renvoyé au point
  d'apparition.
- Animaux et objets au sol invisibles après un redémarrage : ils étaient montrés au jeu
  avant le terrain où ils se trouvent, et le jeu les oubliait. Ils attendent maintenant
  que leur chunk soit arrivé. Le nombre d'animaux enregistrés s'affiche à l'arrêt.
- Les lapins avaient la taille d'un mouton : ils ont maintenant celle du jeu (bébés compris).
- À-coups du serveur : un animal au bord d'une zone pas encore générée faisait générer
  le terrain dans la boucle du jeu (jusqu'à plusieurs dixièmes de seconde avec une
  grande structure) ; les plans de structures récents ne sont plus tous oubliés d'un
  coup ; l'arrivée dans une région neuve installe les animaux peu à peu.
- Les animaux ne font plus leurs cris et leurs bruits en double : le jeu les joue déjà lui-même.

## [0.0.1] — 2026-11-21

Première version publiée.

### Ajouté

- Serveur Minecraft Bedrock écrit en Rust, pour le jeu 1.26.60 et plus (NetherNet), avec
  RakNet pour les jeux plus anciens ; comptes Xbox vérifiés.
- Monde à la manière du jeu : relief, biomes, grottes, arbres, décorations, fonds marins ;
  casser et poser des blocs (escaliers, barrières, murets et vitres reliés à leurs
  voisins), eau et lave qui coulent, seaux ; sauvegarde du monde.
- Structures avec les vrais plans du jeu, récupérés automatiquement à l'installation
  depuis le serveur officiel de Mojang : villages des cinq biomes, avant-postes de
  pillards, cités antiques (caverne et sculk), ruines de piste, épaves, ruines
  océaniques, igloos, portails en ruine, fossiles et manoirs des bois ; pyramides,
  temples de la jungle, mines et chambres des épreuves faits à la main. Coffres remplis
  à la première ouverture, `/locate structure` et `/locate biome`.
- Animaux : vaches, cochons, moutons, poules et lapins, installés à la découverte des
  terres selon le biome et enregistrés avec le monde ; promenade, fuite, combat, butin,
  élevage (nourriture, petits qui grandissent), tonte, traite, œufs, sons.
- Joueurs : skins, liste des joueurs, inventaire complet, coffres et fours, menu
  créatif, fabrication, combat, dégâts de chute, mort et réapparition, objets au sol,
  modes de jeu, chat en couleur pour les opérateurs, anti-triche des déplacements.
- Plugins Lua à la manière de PocketMine, avec des outils simples pour débuter
  (guide `docs/DEBUTER.md`) ; EasyEdit fourni.
- Installation et mise à jour en une commande sous Linux (`get.sh`, `update.sh`) et par
  double-clic sous Windows.
