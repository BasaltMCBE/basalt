# Prendre en charge une nouvelle version de Minecraft

Ce qu'il faut faire quand Mojang publie une version de Bedrock (stable ou préversion), dans
l'ordre. La plupart du travail est automatique ; il reste à vérifier ce qui a changé dans le
protocole et à le décrire à un seul endroit.

## 1. Ce qui se fait tout seul

1. **bedrock-data** ([BasaltMCBE/bedrock-data](https://github.com/BasaltMCBE/bedrock-data))
   regarde chaque heure si le serveur officiel a une nouvelle version. Si oui, il produit la
   palette des blocs, capture les paquets du serveur officiel, en tire les fichiers de `data/`
   et les range dans `versions/<version>/`.
2. Il ouvre un **ticket sur Basalt** (« Minecraft Bedrock 1.26.80.1 (stable) : nouvelles
   données ») avec le rapport de la palette (blocs nouveaux, états à vérifier), celui des
   données, et le résultat de `basalt check-packets` (voir plus bas).
3. Chez chaque serveur, `./update.sh` télécharge ces données dans `data/<protocole>/`. Avec
   `versions.max-protocol: auto` (par défaut), **le nouveau protocole est accepté sans toucher
   au code** : son encodage est supposé identique au dernier protocole décrit, et le journal
   du serveur le signale au démarrage.

Si rien n'a changé dans les paquets que Basalt écrit, il n'y a donc rien d'autre à faire que
l'étape 4 (rendre la version officielle) quand on veut l'annoncer.

## 2. Savoir ce qui a changé

- **Le ticket de bedrock-data** : la section « Paquets » dit, pour chaque paquet que Basalt
  fabrique d'après un relevé, si sa disposition est inchangée (`ok`) ou CHANGÉE (`!!`).
  À la main, sur le dossier d'une version :

  ```sh
  basalt check-packets chemin/vers/bedrock-data/versions/1.26.80.1/packets
  ```

  (code de sortie 0 : tout se relit ; 3 : un paquet a changé.) Ces vérifications sont dans
  `src/tools/check_packets.rs` : quand on relève un nouveau paquet auprès du serveur officiel,
  on y ajoute sa vérification.
- **Le journal officiel du protocole** :
  [mojang.github.io/bedrock-protocol-docs](https://mojang.github.io/bedrock-protocol-docs/)
  (« changelog » de chaque version) liste les paquets modifiés. Regarder surtout ceux que
  Basalt écrit : `StartGame`, `NetworkSettings`, `LevelChunk`, `AddActor`/`AddPlayer`,
  `PlaySound`, `PlayerList`, `InventoryContent`, `ItemStackResponse`, `SetActorData`.
- **pmmp/BedrockProtocol** et **gophertunnel** suivent les versions avec un peu de retard ;
  leurs différences d'une version à l'autre sont une bonne deuxième source.
- **Essayer en jeu** : se connecter avec la nouvelle version, ouvrir l'inventaire, poser et
  casser un bloc, taper une commande, regarder un autre joueur, jouer un son. Une
  déconnexion au chargement ou au premier son signale un paquet mal lu par le jeu.

## 3. Décrire un changement de format

**Règle : un numéro de protocole ne s'écrit qu'à un seul endroit**,
`src/network/protocol/versions.rs`. Ailleurs, on demande à `versions::features(protocole)`
ce que la version du joueur attend ; on ne compare jamais `c.protocol` à un nombre (seule
exception : `versions::MIN_PROTOCOL`, pour savoir si un joueur a passé le login).

Pour un paquet qui change :

1. ajouter un champ à `Features`, avec un commentaire qui dit la version, le protocole et
   ce qui change (« 1.26.70 (protocole 2259) : PlaySound se termine par deux champs… ») ;
2. lui donner sa valeur dans `features()` (`nouveau_champ: protocol >= 2290`) ;
3. dans l'encodeur (`src/network/protocol/bedrock/`), lire ce champ pour écrire l'ancienne
   ou la nouvelle disposition (exemples : `sound_delay_and_attach` dans `play_sound`,
   `sctp_recovery_profile` dans `network_settings`) ;
4. ajouter une ligne au test `names_and_features` de `versions.rs` ;
5. si le paquet est vérifié par `check-packets`, adapter sa vérification à la nouvelle
   disposition (elle doit relire l'ancienne et la nouvelle).

Un paquet dont la disposition n'est **connue que pour certaines versions** (non relevée
ailleurs) se ferme aux autres par un champ de `Features` aussi : par exemple `player_list`
(la liste des joueurs n'est relevée que pour le protocole 2225). Quand on la relève pour une
autre version, il suffit d'élargir la condition.

## 4. Rendre la version officielle

Une fois les changements décrits (ou s'il n'y en a pas) :

1. `versions.rs` : ajouter la version à `KNOWN` (`(2290, "1.26.80")`) et monter
   `MAX_PROTOCOL` ; pour une préversion devenue stable, enlever « (préversion) » du nom ;
2. si la nouvelle version devient la plus jouée, remplacer les fichiers livrés dans `data/`
   par ceux de bedrock-data (`versions/<version>/data/*` et `block_palette.nbt`), et mettre
   à jour `game-version` / `protocol` par défaut dans `src/utils/config.rs` ;
3. les textes écrits à la main : le tableau et les deux badges en tête du `README.md`, le
   tableau de `docs/RESEAU.md`, le commentaire des protocoles dans `src/utils/config.rs`
   (section `versions:` du `basalt.yml` par défaut) ;
4. `CHANGELOG.md`, section « Non publié » : « Ajouté : Minecraft Bedrock 1.26.80 (protocole
   2290) ».

## 5. Blocs et objets nouveaux

Les blocs et objets nouveaux arrivent avec les données : le jeu les connaît, Basalt les pose
et les casse comme des blocs pleins. Le rapport de la palette (ticket de bedrock-data) dit
lesquels ont des états « à vérifier » (valeurs prises en entier dans la liste de Mojang) et
le rapport des données ceux dont la dureté a été devinée d'après un bloc de la même famille.
Pour leur donner un comportement (escalier, mur, plante, outil…), voir
[ARCHITECTURE.md](ARCHITECTURE.md) : on les range dans le gabarit de leur famille.

## 6. Vérifier avant de publier

- `cargo test --release` (les tests de bout en bout compris : ils tournent sur les étiquettes
  `v*`, et une version ne se publie que s'ils passent) ;
- un essai en jeu sur la nouvelle version **et** sur la précédente : les deux sont acceptées
  en même temps, chacune avec sa disposition ;
- puis la publication habituelle ([DEVELOPPEMENT.md](DEVELOPPEMENT.md#publier-une-version)).

## Limites connues

- Une seule liste d'objets et de blocs pour tous les joueurs : celle de la version stable la
  plus récente téléchargée. Les numéros d'objets ne sont pas encore traduits d'un protocole à
  l'autre ; tant qu'ils ne changent pas entre deux versions acceptées en même temps, rien ne
  se voit.
- Les paquets du serveur officiel que Basalt renvoie tels quels (recettes, inventaire créatif,
  objets, biomes, entités) sont pris dans `data/<protocole>/packets/` : chaque version reçoit
  les siens.
