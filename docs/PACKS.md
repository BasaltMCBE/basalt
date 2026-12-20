# Packs de ressources

Un pack de ressources apporte aux joueurs des images, des sons et des textes que le jeu
n'a pas : l'image d'un objet créé par un plugin, par exemple. Basalt envoie aux joueurs,
à leur connexion, les packs rangés dans le dossier `resource_packs/`.

## Mettre un pack en place

Comme sur PocketMine, tout se règle dans `resource_packs/resource_packs.yml`. Le dossier
et le fichier sont créés au premier démarrage du serveur.

1. Déposez le pack dans `resource_packs/`, en fichier `.mcpack` ou `.zip`.
2. Ajoutez son nom à la liste `resource_stack` de `resource_packs.yml`.
3. Redémarrez le serveur. La console annonce chaque pack chargé :

```
Pack de ressources : Mon pack 1.0.0 (48 Ko)
```

Le joueur voit à sa connexion l'écran habituel du jeu, qui lui propose de télécharger le
pack. Le jeu garde le pack en mémoire : il n'est téléchargé qu'une fois par version.

## `resource_packs.yml`

```yaml
# true : un joueur qui refuse les packs ne peut pas entrer.
# false : il peut jouer sans (les images propres au serveur lui manqueront).
force_resources: false

# Les packs à envoyer, dans l'ordre.
resource_stack:
  - monpack.mcpack
  - sons.zip

# true (par défaut) : Basalt chiffre lui-même les packs avant d'ouvrir le serveur.
encrypt_packs: true

# Plusieurs serveurs : le même secret pour avoir les mêmes clés partout (facultatif).
# encrypt_secret: ../../secret-packs.key
```

| Réglage | Effet |
|---|---|
| `force_resources` | `true` : les packs sont obligatoires pour entrer. `false` (par défaut) : le joueur peut les refuser et jouer sans. |
| `resource_stack` | les fichiers à envoyer. L'ordre compte : si deux packs fournissent la même image, celui qui est le plus haut dans la liste l'emporte. |
| `encrypt_packs` | `true` (par défaut, et quand la ligne manque) : Basalt chiffre lui-même les packs de la liste à chaque démarrage, et vérifie la copie chiffrée (voir [Chiffrement automatique](#chiffrement-automatique)). `false` : les packs partent tels quels. |
| `encrypt_secret` | facultatif : un fichier de secret partagé par plusieurs serveurs, pour que chaque pack ait la même clé sur tous (voir [Plusieurs serveurs](#plusieurs-serveurs-un-secret-partagé)). |

À savoir :

- Un fichier déposé dans le dossier mais **absent de la liste n'est pas envoyé** ; la
  console le rappelle au démarrage.
- Un fichier listé mais introuvable ou illisible est signalé et laissé de côté ; les
  autres packs sont envoyés quand même.
- Un pack doit être un **fichier** : un dossier non compressé est refusé.
  `manifest.json` peut se trouver à la racine de l'archive ou dans un dossier à
  l'intérieur.
- Si `resource_packs.yml` est illisible (faute d'indentation, par exemple), aucun pack
  n'est envoyé et la console le dit.

## Pack chiffré

Un pack chiffré se pose de la même façon, avec sa **clé** (32 caractères) dans un fichier
texte du même nom, suivi de `.key` :

```
resource_packs/
  monpack.mcpack
  monpack.mcpack.key
```

(`monpack.key` est aussi accepté.) Le pack s'ajoute à `resource_stack` comme un autre ; la
clé ne s'écrit pas dans `resource_packs.yml`. La console confirme :

```
Pack de ressources : Mon pack 1.0.0 (48 Ko, chiffré)
```

Le serveur ne déchiffre rien : il envoie le pack tel quel et donne la clé au jeu du
joueur, qui s'en sert pour le lire. Sans le fichier `.key`, ou avec une mauvaise clé, le
jeu ne peut pas lire le pack et ses images n'apparaissent pas.

### Chiffrement automatique

C'est le réglage par défaut : Basalt chiffre les packs à chaque démarrage, sans rien à
faire. Un `resource_packs.yml` sans la ligne `encrypt_packs` est chiffré aussi. Pour
envoyer les packs en clair, écrivez :

```yaml
encrypt_packs: false
```

> Mise à jour depuis une version où le chiffrement était désactivé par défaut : un
> `resource_packs.yml` créé alors contient `encrypt_packs: false` en toutes lettres.
> Remplacez-le par `true` pour chiffrer.

Vous déposez et listez les packs **en clair**, comme d'habitude ; c'est vous qui les
modifiez. Avant d'ouvrir le serveur, Basalt range une copie chiffrée de chacun, avec sa clé,
dans `resource_packs/chiffres/`, et c'est elle qui part chez les joueurs :

```
resource_packs/
  resource_packs.yml
  monpack.mcpack               l'original, en clair : jamais modifié
  chiffres/
    monpack.mcpack             la copie chiffrée envoyée aux joueurs
    monpack.mcpack.key         sa clé
    monpack.mcpack.source      l'empreinte du pack dont la copie vient
```

À chaque démarrage, Basalt vérifie tout :

- **Le pack n'a pas changé** depuis le dernier chiffrement : la copie est relue avec sa clé
  et comparée, fichier par fichier, au pack en clair. Si elle est identique, elle est
  reprise telle quelle (rien n'est rechiffré). Si elle est abîmée, effacée ou ne se relit
  pas avec sa clé, elle est refaite.
- **Le pack a changé** : il est rechiffré, **avec la même clé**, et la console le dit :

  ```
  Pack de ressources monpack.mcpack modifié depuis le dernier chiffrement : rechiffré
  Pack de ressources monpack.mcpack chiffré (12 fichiers chiffrés) : resource_packs/chiffres/monpack.mcpack
  ```

- Chaque nouvelle copie est relue et comparée au pack avant d'être envoyée : un pack qui ne
  se chiffre pas correctement est laissé de côté plutôt qu'envoyé en clair.

À savoir :

- **Montez la version** du pack (`version` dans son `manifest.json`) quand vous le
  modifiez : le jeu garde les packs qu'il a téléchargés et ne reprend pas une version qu'il
  a déjà. La console prévient si un pack a changé sans changer de version.
- Si le pack a déjà été distribué en clair, montez aussi sa version en activant l'option,
  pour que les joueurs reçoivent la version chiffrée.
- Un pack qui a déjà sa clé à côté de lui (`monpack.mcpack.key`) est envoyé tel quel : il
  est déjà chiffré. Un pack chiffré **sans** sa clé est refusé.
- Le dossier `chiffres/` se recrée tout seul : l'effacer fait seulement rechiffrer les
  packs (avec une nouvelle clé, sauf avec `encrypt_secret`) au démarrage suivant. Gardez
  la clé pour vous : ne mettez ni `chiffres/` ni les fichiers `.key` dans un dépôt de code.
- Le chiffrement prend un peu de temps au démarrage pour un gros pack, seulement quand il
  a changé ; la vérification relit la copie à chaque démarrage.

### Plusieurs serveurs : un secret partagé

Sans réglage de plus, chaque serveur tire **sa propre clé** au hasard pour chaque pack.
Derrière un [proxy](PROXY.md), ou quand les joueurs passent d'un serveur à l'autre, un
même pack (même identifiant, même version) doit avoir **la même clé partout** : le jeu
garde le pack qu'il a téléchargé sur le premier serveur et ne sait pas le lire avec une
autre clé.

Donnez à tous ces serveurs le même fichier de secret :

```yaml
encrypt_packs: true
encrypt_secret: ../../secret-packs.key
```

- Le chemin part du dossier `resource_packs/` (ici, le dossier qui contient les dossiers
  des serveurs), ou s'écrit en entier (`/srv/secret-packs.key`).
- S'il n'existe pas, le premier serveur qui démarre le crée (32 caractères tirés au
  hasard, lisible par son seul propriétaire) et la console le dit. Pour des serveurs sur
  des machines différentes, copiez ce fichier sur chacune.
- La clé de chaque pack est tirée du secret et de l'identifiant du pack (HMAC-SHA256) :
  la même sur tous les serveurs qui ont ce secret, différente pour chaque pack, et
  toujours la même d'un démarrage à l'autre, même si `chiffres/` est effacé.
- Une copie chiffrée faite avant avec une autre clé est refaite avec la nouvelle ; la
  console conseille alors de monter la version du pack.
- Un secret illisible ou trop court (moins de 16 caractères) : aucun pack n'est envoyé,
  plutôt que des clés qui ne correspondent pas d'un serveur à l'autre.
- Gardez ce fichier secret, hors de tout dépôt de code : il donne la clé de tous vos
  packs.

### Chiffrer un pack à la main

Basalt sait aussi chiffrer un pack sans l'option. Trois façons, pour le même résultat :

| Où | Commande |
|---|---|
| Sans démarrer le serveur | `basalt encrypt-pack resource_packs/monpack.mcpack` (`basalt.exe` sous Windows) |
| Dans la console du serveur | `encryptpack monpack.mcpack` |
| Par l'[API de gestion](API.md) | `POST /v1/packs/encrypt` avec `{"file": "monpack.mcpack"}` |

Deux fichiers sont écrits à côté de l'original, qui n'est pas touché :

```
resource_packs/
  monpack.mcpack                 l'original, en clair
  monpack-chiffre.mcpack         le pack chiffré
  monpack-chiffre.mcpack.key     sa clé
```

Ensuite :

1. Dans `resource_packs.yml`, remplacez `monpack.mcpack` par `monpack-chiffre.mcpack`.
2. **Sortez l'original du dossier** (gardez-le ailleurs : c'est lui que vous modifierez).
   Deux packs du même identifiant ne peuvent pas être envoyés ensemble.
3. Redémarrez le serveur.

À savoir :

- **Montez la version** du pack dans son `manifest.json` avant de le chiffrer s'il a déjà
  été distribué en clair. Le jeu garde les packs qu'il a téléchargés : sans nouvelle
  version, les joueurs qui ont déjà la version en clair continueront de s'en servir.
- Le manifeste et l'icône restent lisibles (le jeu les lit avant d'avoir la clé) ; tout le
  reste est chiffré, chaque fichier avec sa propre clé.
- **Gardez la clé pour vous**, et gardez l'original : un pack chiffré ne se modifie pas.
- Le chiffrement gêne la copie, il ne l'empêche pas : le jeu de chaque joueur reçoit la
  clé pour afficher le pack, et quelqu'un de décidé peut la retrouver.
- Un pack déjà chiffré est refusé (« ce pack est déjà chiffré »).

## Donner une image à un objet créé par un plugin

Trois fichiers suffisent.

`manifest.json` — remplacez les deux identifiants par les vôtres (générateur d'UUID) :

```json
{
  "format_version": 2,
  "header": {
    "name": "Mon serveur",
    "description": "Images du serveur",
    "uuid": "0fba4063-dba1-4281-9b89-ff9390653530",
    "version": [1, 0, 0],
    "min_engine_version": [1, 20, 0]
  },
  "modules": [
    { "type": "resources", "uuid": "7f4bb4f1-52a5-4b8e-9f0b-0a8d5a3c6e11", "version": [1, 0, 0] }
  ]
}
```

`textures/item_texture.json` — donne un nom à chaque image :

```json
{
  "resource_pack_name": "monserveur",
  "texture_name": "atlas.items",
  "texture_data": {
    "rubis": { "textures": "textures/items/rubis" }
  }
}
```

`textures/items/rubis.png` — l'image, en 16 × 16 pixels.

Compressez ces fichiers en `.zip` (ou `.mcpack`), déposez l'archive dans
`resource_packs/`, ajoutez-la à `resource_stack`, puis utilisez le nom dans le plugin :

```lua
server.items.create("monserveur:rubis", { name = "Rubis", icon = "rubis" })
```

Quand vous modifiez le pack, **augmentez sa version** dans `manifest.json` : c'est ce qui
dit au jeu de le télécharger de nouveau.

## Créer sa propre particule

Une particule se décrit dans le pack, dans `particles/` (un fichier par particule, le nom du
fichier est libre). Exemple, `particles/etincelle.json` : une gerbe de petits carrés dont la
couleur et la taille viennent du plugin (`variable.color`, `variable.size`) ; l'image est
celle des particules du jeu, inutile d'en fournir une.

```json
{
  "format_version": "1.10.0",
  "particle_effect": {
    "description": {
      "identifier": "monserveur:etincelle",
      "basic_render_parameters": { "material": "particles_alpha", "texture": "textures/particle/particles" }
    },
    "components": {
      "minecraft:emitter_rate_instant": { "num_particles": 12 },
      "minecraft:emitter_lifetime_once": { "active_time": 1 },
      "minecraft:emitter_shape_sphere": { "radius": 0.3, "direction": "outwards" },
      "minecraft:particle_initial_speed": 2,
      "minecraft:particle_lifetime_expression": { "max_lifetime": 0.8 },
      "minecraft:particle_motion_dynamic": { "linear_acceleration": [0, -4, 0] },
      "minecraft:particle_appearance_billboard": {
        "size": ["variable.size ?? 0.1", "variable.size ?? 0.1"],
        "facing_camera_mode": "rotate_xyz",
        "uv": { "texture_width": 128, "texture_height": 128, "uv": [0, 0], "uv_size": [8, 8] }
      },
      "minecraft:particle_appearance_tinting": {
        "color": ["variable.color.r ?? 1", "variable.color.g ?? 1", "variable.color.b ?? 1", "variable.color.a ?? 1"]
      }
    }
  }
}
```

Ajoutez ce fichier au pack (avec le `manifest.json` ci-dessus), puis, dans le plugin :

```lua
-- Une gerbe rouge, assez grosse, à l'endroit donné, pour les joueurs à moins de 64 blocs
monde:spawnParticle("monserveur:etincelle", x, y, z, { color = "#ff3030", size = 0.2 })
-- Pour un seul joueur, et qui le suit
joueur:spawnParticle("monserveur:etincelle", x, y, z, { color = "#30a0ff", follow = joueur })
```

- `identifier` est le nom passé à `spawnParticle`.
- Chaque option devient `variable.<nom>` dans le fichier : un nombre (`size = 0.2`), une
  couleur (`"#rrggbb"`, `"#rrggbbaa"` ou `{ r = 1, g = 0.2, b = 0.2, a = 1 }`, lue par
  `variable.color.r` … `.a`, de 0 à 1) ou un vecteur (`{ 0, 1, 0 }` ou `{ x = 0, y = 1, z = 0 }`,
  lu par `.x`, `.y`, `.z`). 16 variables au plus.
- `??` donne une valeur par défaut quand le plugin ne passe pas la variable.
- `follow` (un joueur ou une créature) accroche la particule à lui.
- Les particules du jeu qui lisent des variables marchent aussi (par exemple
  `minecraft:colored_flame_particle` ou les poussières de couleur).

## Pack d'exemple

`docs/exemples/pack-exemple.mcpack` contient deux images d'objets (`exemple_rubis`,
`exemple_lame`), celles des blocs (minerai, bloc de rubis, tronc, fourneau, trois stades d'une culture),
et une créature complète (modèle, image et définition du « Gardien de rubis »)
et le plugin `docs/exemples/RubisPack` les objets qui s'en servent. Pour essayer : copiez le
pack dans `resource_packs/`, ajoutez `- pack-exemple.mcpack` à `resource_stack`, copiez le
dossier `RubisPack` dans `plugins/`, et redémarrez.

## Limites

- 256 Mo par pack.
- Les morceaux (128 Ko) partent au rythme du joueur : au plus 4 par tick, et seulement quand
  moins d'1 Mo attend encore de partir vers lui. Un jeu lent (téléphone, connexion faible) qui
  demande tout le pack d'un coup le reçoit donc peu à peu, au lieu d'être déconnecté.
- Le téléchargement n'a pas de durée imposée : un jeu n'est déconnecté que s'il n'a reçu
  aucun morceau depuis 90 s, ou au bout de 10 min de connexion. Derrière le proxy, c'est
  pareil : sa limite de 15 s pour la première arrivée compte le silence du serveur, pas le
  temps passé à télécharger.
- Les packs sont lus au démarrage : un pack ajouté ou changé demande de redémarrer.
- Les packs de comportement (scripts, entités) ne sont pas gérés : la logique se fait dans
  les plugins.
- Les packs de la liste sont proposés à tous les joueurs.
