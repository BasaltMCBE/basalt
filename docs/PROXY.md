# Proxy : un réseau de serveurs derrière une seule adresse

`basalt proxy` lance le proxy de Basalt. Les joueurs se connectent à une seule adresse, et le
proxy les amène sur les serveurs Basalt du réseau (lobby, mini-jeux…). Ils passent ensuite d'un
serveur à l'autre **sans écran de chargement** : leur jeu reste connecté au proxy, seule la
liaison entre le proxy et les serveurs change.
Le jeu ne se reconnecte pas (ni packs ni chargement du monde). Entre deux serveurs de même
dimension (surface vers surface, par exemple), il n'y a aucun écran : le joueur est déplacé, les
chunks que le jeu garde du serveur précédent sont effacés par des chunks vides, et le vrai
terrain les remplace du centre vers l'extérieur. Vers une autre dimension (surface vers Nether),
le jeu montre son court écran de dimension, refermé dès que le terrain autour du joueur est
arrivé.

```
             Internet                         réseau privé / cette machine
 joueurs ──► proxy (19132 TCP, 19140 UDP) ──► lobby  (liaison 127.0.0.1:19150)
                                         ├──► survie (liaison 127.0.0.1:19151)
                                         └──► bedwars…
```

## Sécurité

- **Compte Xbox vérifié par le proxy**, comme le ferait un serveur : l'offre de connexion
  signée, puis le login, qui doit porter la même clé (un login ne peut pas être rejoué).
- **Liaison signée.** Chaque liaison du proxy vers un serveur prouve qu'elle connaît le secret
  partagé (`proxy-secret.key`) : HMAC-SHA256 sur un défi tiré au hasard par le serveur, donc
  rien à rejouer. Sans le secret, impossible de se présenter sous l'identité d'un autre.
  **Chaque message est ensuite signé**, dans les deux sens (lots des joueurs, ordres comme
  « opérateur du réseau ») : HMAC-SHA256 avec une clé propre à la liaison et au sens, sur le
  numéro du message et son contenu. Un message modifié, glissé, rejoué ou retiré en route
  ferme la liaison, et un faux serveur qui ne connaît pas le secret est repéré par le proxy.
  Les messages ne sont **pas chiffrés** : entre deux machines reliées par Internet, faites
  passer la liaison dans un tunnel (WireGuard, tunnel SSH) pour que le trafic des joueurs
  reste confidentiel, et réglez `proxy.allowed`. Le proxy et ses serveurs doivent avoir la
  même version de liaison (2 après Basalt 0.5.0) : mettez-les à jour ensemble.
- **Serveurs injoignables en direct.** Avec `proxy.only: true` (par défaut), un serveur n'ouvre
  ni sa signalisation ni NetherNet : on ne peut entrer que par le proxy. Sa liaison écoute sur
  `proxy.bind` (127.0.0.1 par défaut) et n'accepte que les adresses de `proxy.allowed`.
- **Vraie adresse des joueurs.** Le serveur voit l'adresse du joueur, pas celle du proxy : bans
  par adresse (`/ban-ip`), limite de connexions par adresse et `joueur:getAddress()` restent
  justes.
- **Anti-flood au proxy** : demandes de connexion par adresse (`protection.joins-per-ip` toutes
  les 10 s), connexions par adresse, places, 20 s pour se connecter, débit par joueur, un même
  compte une seule fois sur le réseau.
- **Reconnexion depuis un autre appareil.** Avec `xbox-auth`, un compte Xbox vérifié qui se
  reconnecte (même XUID) remplace son ancienne session : l'ancien appareil reçoit « Connecté
  depuis un autre appareil. » et le joueur arrive normalement, sans attendre que l'ancienne
  liaison tombe. Sans `xbox-auth`, la seconde connexion est refusée (« Vous êtes déjà connecté
  au réseau. ») : sinon n'importe qui pourrait expulser un joueur en prenant son pseudo.
- **Liste blanche du réseau** (`white-list: true`) : un joueur non inscrit est refusé au proxy,
  avant d'atteindre un serveur. Voir [plus bas](#liste-blanche-du-réseau).
- **Plugins et limites inchangés.** Le proxy ne décode pas le jeu : tout ce que fait le joueur
  arrive au serveur, qui applique ses plugins (un anti-triche, par exemple), ses limites de
  paquets et ses bans comme sans proxy. Les événements partent du serveur où joue le joueur.

## Installation

1. **Le proxy.** Dans un dossier à part : `./basalt proxy`. Au premier démarrage il crée
   `proxy.yml` et `proxy-secret.key`. Ouvrez au public le port TCP (`network.port`, 19132) et
   le port UDP (`network.udp-port`, 19140) du proxy, et renseignez `network.public-ip`.
2. **Chaque serveur.** Copiez `proxy-secret.key` du proxy dans son dossier, puis dans son
   `basalt.yml` :
   ```yaml
   proxy:
     enabled: true
     bind: "127.0.0.1"     # adresse du réseau privé si le proxy est sur une autre machine
     port: 19150           # un port différent pour chaque serveur d'une même machine
     secret-file: "proxy-secret.key"
     only: true
     allowed: [127.0.0.1]  # adresse du proxy
   ```
   Ne rendez pas ces ports publics : seul le proxy doit les joindre.
3. **Les serveurs dans `proxy.yml`** : leur nom, l'adresse de leur liaison, et le serveur
   d'arrivée (`default`) et de repli (`fallback`).
   ```yaml
   servers:
     lobby:
       address: "127.0.0.1:19150"
     survie:
       address: "127.0.0.1:19151"
   default: lobby
   fallback: lobby
   ```

Le monde, les packs de ressources et les créatures ou objets des plugins doivent être connus
du jeu dès son arrivée : mettez **les mêmes packs** et la **même version de Basalt** sur tous
les serveurs (le jeu ne recharge pas ses packs en changeant de serveur). Les packs étant chiffrés
par défaut, donnez aussi à tous les serveurs le même secret (`encrypt_secret`, voir
[Packs de ressources](PACKS.md#plusieurs-serveurs-un-secret-partagé)) pour qu'un pack ait la
même clé partout.

## Transferts

Un plugin transfère comme avant : `joueur:transfer("survie", 19132)` ou `/transfer`. Derrière le
proxy, l'adresse est le **nom du serveur** dans `proxy.yml` (ou son adresse de liaison, ou un
alias de `aliases`) ; le port est ignoré.

1. Le serveur de départ enregistre le joueur, retire de son écran ce qu'il lui montrait
   (entités, liste des joueurs, tableau latéral, barre de boss, effets, titre, météo), puis
   demande au proxy de l'emmener.
2. Le serveur d'arrivée ne renvoie ni packs ni StartGame : il fait comme un changement de
   monde (position, état du joueur, terrain). Le joueur garde le même numéro d'entité sur tout
   le réseau. Si la dimension change (surface → Nether), le jeu montre son court écran de
   dimension ; sinon aucun écran, et les chunks du serveur précédent sont effacés (chunks
   vides) avant l'arrivée du vrai terrain. Ce que le jeu ne reçoit qu'une fois, à l'entrée sur le réseau,
   n'est pas renvoyé : les ornements d'armure (`server.trims`) restent ceux du premier
   serveur. Déclarez donc les mêmes sur tous les serveurs.

Pour les plugins, c'est un départ (`PlayerQuitEvent`) puis une arrivée (`PlayerJoinEvent`)
ordinaires.

**Si ça se passe mal.** Un serveur qui refuse l'arrivée (complet, joueur banni…) ou ne répond
pas dans les 15 s : le joueur revient sur le serveur qu'il quittait, avec la raison dans le
tchat. Un serveur qui s'arrête (ou plante) : ses joueurs sont ramenés sur `fallback` au lieu
d'être déconnectés. Une exclusion (`kick`, ban) déconnecte du réseau, avec son message.

À la première connexion, le jeu télécharge les packs de ressources pendant son arrivée : les
15 s y comptent alors le silence du serveur (rien envoyé au jeu, rien en attente vers lui),
pas la durée totale, plafonnée à 10 min. Une connexion lente peut donc prendre le temps de
tout télécharger.

## Console du proxy

| Commande | Effet |
|---|---|
| `list` | joueurs du réseau, par serveur |
| `servers` | serveurs et nombre de joueurs |
| `send <joueur> <serveur>` | change le serveur d'un joueur |
| `kick <joueur> [motif]` | déconnecte du réseau |
| `alert <message>` | message à tout le réseau |
| `addserver <nom> <adresse:port> [alias…]` | ajoute un serveur (ou change son adresse) sans redémarrer |
| `removeserver <nom>` | retire un serveur : plus personne n'y entre |
| `whitelist on` \| `off` | active ou coupe la liste blanche du réseau (enregistré dans `proxy.yml`) |
| `whitelist add <joueur>` \| `remove <joueur>` | inscrit ou retire un joueur (retiré : déconnecté du réseau) |
| `whitelist list` \| `reload` | affiche ou relit `white-list.txt` |
| `op <joueur>` \| `deop <joueur>` | rend un joueur opérateur sur tout le réseau, ou le lui retire |
| `ops` \| `ops reload` | affiche ou relit `ops.txt` du proxy |
| `reload` | relit `proxy.yml` |
| `stop` | arrête le proxy |

## Liste blanche du réseau

Pour fermer **tout le réseau** aux joueurs non inscrits, activez la liste blanche du proxy :

```yaml
# proxy.yml
white-list: true
```

Les joueurs autorisés sont dans `white-list.txt`, dans le dossier du proxy : un pseudo par
ligne, majuscules ignorées, `#` pour un commentaire (le même format que le `white-list.txt` d'un
serveur Basalt, que vous pouvez copier). Le proxy vérifie le compte Xbox puis la liste, et refuse
le joueur **avant toute liaison vers un serveur** : aucun serveur du réseau ne le voit passer.

- Par la console du proxy : `whitelist on`, `whitelist add Pseudo`, `whitelist remove Pseudo`,
  `whitelist list`, `whitelist reload`.
- En modifiant les fichiers : `white-list.txt` est relu tout seul quand il change (toutes les
  2 s), et `white-list` de `proxy.yml` aussi.
- Un joueur retiré de la liste, ou absent quand on l'active, est déconnecté du réseau.
- Gardez `xbox-auth: true` : sans lui, n'importe qui peut prendre le pseudo d'un inscrit.

La liste blanche de chaque serveur (`white-list` dans son `server.properties`) reste utilisable
en plus, pour réserver un seul serveur du réseau à certains joueurs : le joueur refusé revient
alors sur le serveur qu'il quittait.

## Opérateurs du réseau

Pour rendre un joueur **opérateur sur tous les serveurs** du réseau d'un coup, utilisez la
console du proxy :

```
op Pseudo
deop Pseudo
ops
```

La liste est enregistrée dans `ops.txt`, dans le dossier du proxy (un pseudo par ligne,
majuscules ignorées, `#` pour un commentaire : le même format que l'`ops.txt` d'un serveur).
Elle est relue toute seule quand le fichier change (toutes les 2 s) ; `ops reload` la relit
aussitôt. Un autre nom de fichier se règle par `ops-file` dans `proxy.yml`.

Avec `xbox-auth: true`, une entrée est liée au compte Xbox du joueur (`pseudo|xuid`, noté
tout seul à sa première arrivée, ou tout de suite par `op` s'il est connecté) : il reste
opérateur s'il change de pseudo, et un autre compte qui prend son ancien pseudo ne l'est pas.
La liste blanche du réseau suit la même règle.

- Le proxy dit au serveur que le joueur est opérateur dans la **présentation signée** de sa
  liaison, puis par des ordres signés eux aussi : un serveur ne croit que son proxy, qui
  connaît le secret.
- Un `op`/`deop` s'applique **tout de suite** au serveur où joue le joueur : le jeu reçoit ses
  nouvelles capacités et la liste des commandes, et le joueur est prévenu dans le tchat. Il
  suit le joueur quand il change de serveur.
- Le `ops.txt` de chaque serveur **reste en place** et n'est pas modifié : un joueur est
  opérateur sur un serveur s'il est dans l'`ops.txt` de ce serveur **ou** opérateur du réseau.
  Un `/deop` sur un serveur ne retire donc pas le rang du réseau : passez par la console du
  proxy. Un `/op` en jeu reste propre au serveur où il est tapé.
- Pour les plugins, c'est un opérateur ordinaire (`joueur:isOp()`, permissions réservées aux
  opérateurs).
- Comme sur un serveur, un opérateur du réseau passe la liste blanche du réseau.
- Gardez `xbox-auth: true` : sans lui, n'importe qui peut prendre le pseudo d'un opérateur.

## Serveurs à chaud

La liste des serveurs se change **sans redémarrer le proxy** ni déconnecter personne :

- **En modifiant `proxy.yml`** : le proxy le relit tout seul (toutes les 2 s, quand sa date
  change) et applique `servers`, `default`, `fallback`, `motd`, `max-players`, `protection` et `white-list`.
  Un fichier mal écrit est signalé et ne change rien. `network`, `secret-file`, `proxy-id` et
  `xbox-auth` ne changent qu'au redémarrage.
- **Par la console** : `addserver bedwars-2 127.0.0.1:19162`, `removeserver bedwars-2`. Ces
  changements ne sont pas écrits dans `proxy.yml` : la prochaine relecture du fichier les
  remplace. Un outil qui lance des serveurs à la demande écrit donc plutôt dans `proxy.yml`.

Un serveur **retiré** ne reçoit plus de joueurs (transferts refusés, retour au serveur quitté) ;
ceux qui y jouent encore y restent jusqu'à leur départ, ou reviennent sur `fallback` quand il
s'arrête. Le serveur d'arrivée et celui de repli ne peuvent pas être retirés : changez d'abord
`default`/`fallback`.

## Gros envois (packs de ressources)

Le proxy ne lit plus la liaison d'un joueur dont la file d'envoi NetherNet atteint 2 Mo, et
jamais plus que ce qu'il reste sous ce seuil : TCP freine alors le serveur, qui attend lui-même
que sa liaison se vide (moins d'1 Mo en attente) avant d'envoyer les morceaux de pack suivants.
Au-delà de 6 Mo en attente, le joueur est encore coupé (« le joueur ne lit plus les données
envoyées ») : c'est un garde-fou contre un jeu qui ne lit plus du tout.

## Plusieurs proxys

Pour répartir la charge, plusieurs proxys peuvent servir les mêmes serveurs (même secret) :
donnez à chacun un `proxy-id` différent (0 à 255), pour que les numéros d'entité des joueurs ne
se croisent pas.
