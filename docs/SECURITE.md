# Sécuriser un serveur Basalt

Ce que Basalt protège tout seul, et ce qui reste à faire sur la machine (un VPS Debian 12
par exemple). Voir aussi [RESEAU.md](RESEAU.md) (protections réseau) et
[PROXY.md](PROXY.md) (réseau de serveurs).

## Ce que Basalt fait déjà

- **Pas de RakNet.** Les jeux récents entrent par NetherNet : une connexion TCP
  (signalisation, port 19132) puis une liaison WebRTC chiffrée (UDP 19140). Basalt n'écoute
  pas en RakNet : les attaques par réflexion sur « Unconnected Ping » et les crashs RakNet
  (MTU, fragments jamais réassemblés) ne le concernent pas. Les demandes de connexion sont
  limitées par adresse, chaque paquet est borné et lu sous garde (un paquet malformé ne
  coupe que son joueur).
- **Comptes Xbox vérifiés** (`xbox-auth: true`, par défaut) : pseudo et XUID viennent du
  jeton signé par Microsoft, le login est lié à la clé de la liaison (pas de rejeu). Les
  bans par pseudo suivent le compte ; `ban-ip` en plus pour les adresses.
- **Proxy** : liaison avec les serveurs signée de bout en bout (HMAC sur la présentation
  puis sur chaque message, dans les deux sens), `proxy.only` ferme l'accès direct, et un
  serveur en `xbox-auth: true` refuse les joueurs qu'un proxy n'a pas vérifiés. La liaison
  n'est pas chiffrée : entre deux machines, passez-la par un tunnel (WireGuard, SSH) pour
  garder le trafic confidentiel, voir [PROXY.md](PROXY.md).
- **Bibliothèques chargées** (Windows) : `lua54.dll` et `sqlite3.dll` ne sont cherchées qu'à
  côté de `basalt.exe` et dans le dossier système, jamais dans le dossier courant ni le PATH
  (une fausse DLL posée là ne s'exécute pas dans le serveur). L'installateur Windows vérifie
  l'empreinte SHA-256 de l'archive de Basalt et de celle de Lua avant de les installer.
- **Inventaires vérifiés par le serveur** : chaque déplacement d'objets est rejoué sur une
  copie et refusé en entier s'il est impossible (recettes, échanges, ateliers, sacs,
  inventaires verrouillés des plugins). Les réponses de formulaires sont contrôlées
  (bouton qui existe, choix de la liste, curseur dans ses bornes) avant d'arriver aux
  plugins.
- **Plugins en bac à sable** : pas d'accès aux fichiers hors de leur dossier, requêtes HTTP
  vers la machine ou le réseau local refusées (sauf `plugins.http-hosts`), mémoire et temps
  limités.
- **Anti-triche** : il n'est pas dans le serveur (choix du projet) ; il sera un plugin à
  part. Le serveur refuse seulement les déplacements de plus de 5 blocs d'un coup et les
  coups portés à plus de 8 blocs. Vol, vitesse, portée fine et clics automatiques sont le
  rôle de ce plugin.

## Pare-feu

N'ouvrez que ce qui sert. Exemple `nftables` (`/etc/nftables.conf`), avec une limite de
nouvelles connexions par adresse :

```
table inet filtre {
  set signalisation {
    type ipv4_addr; flags dynamic; timeout 1m;
  }
  chain entree {
    type filter hook input priority 0; policy drop;
    ct state established,related accept
    iif lo accept
    meta l4proto icmp accept
    meta l4proto ipv6-icmp accept
    tcp dport 22 ct state new limit rate 10/minute accept
    # Signalisation NetherNet : 20 nouvelles connexions par minute et par adresse
    tcp dport 19132 ct state new add @signalisation { ip saddr limit rate 20/minute } accept
    # Liaison WebRTC des joueurs
    udp dport 19140 accept
  }
}
```

Puis `sudo systemctl enable --now nftables`. Ajoutez 19132/udp seulement si `query.enabled`.
Ne publiez pas RCON (25575), l'API (`api.port`) ni la liaison du proxy (`proxy.port`) :
gardez-les sur `127.0.0.1`, ou réservez-les à une adresse (`ip saddr 203.0.113.7 tcp dport
25575 accept`). Ils ne sont pas chiffrés : passez par un tunnel SSH
(`ssh -L 25575:127.0.0.1:25575 vps`).

Contre une attaque volumétrique (des gigabits), aucun pare-feu sur la machine ne suffit :
choisissez un hébergeur avec une protection anti-DDoS, ou mettez le proxy Basalt derrière
elle et fermez les serveurs (`proxy.only`).

## Service système

`basalt.service` (fourni) lance Basalt avec l'utilisateur `basalt`, jamais `root`, sans
pouvoir gagner de droits, avec un système de fichiers en lecture seule sauf `/opt/basalt`.
Pour borner la mémoire et le processeur, ajoutez dans `[Service]` (valeurs à adapter) :

```
MemoryMax=6G
CPUQuota=300%
```

## SSH

Dans `/etc/ssh/sshd_config` :

```
PermitRootLogin no
PasswordAuthentication no
KbdInteractiveAuthentication no
```

Connexion par clé seulement (`ssh-copy-id` avant de couper les mots de passe), puis
`sudo systemctl restart ssh`. `sudo apt install fail2ban` bannit les adresses qui
insistent. Changer de port réduit le bruit dans les journaux, pas le risque.

## Mises à jour

- Debian : `sudo apt install unattended-upgrades` (correctifs de sécurité automatiques).
- Basalt : la console prévient quand une version sort ; `./update.sh` en garde réglages,
  mondes et plugins.

## Secrets

Restent sur la machine, lisibles par l'utilisateur `basalt` seulement : `proxy-secret.key`,
`api-token.txt`, `api-admin-token.txt` (créés en 600), `basalt.yml` (mot de passe RCON,
bases de données des plugins). Les sauvegardes (`backups/`) contiennent `basalt.yml` :
si vous les copiez ailleurs, chiffrez-les (`tar c backups | gpg -c > sauvegarde.tar.gpg`).

## Bases de données des plugins

Les clients MySQL/MariaDB et MongoDB de Basalt ne chiffrent pas la connexion (pas de TLS) :
mot de passe et données passent en clair. Gardez la base sur la même machine ou sur un réseau
privé ; pour une base hébergée ailleurs, passez par un tunnel (SSH, WireGuard).

## Données des joueurs

Basalt écrit les adresses IP dans ses journaux et dans `banned-ips.txt`. Si vous gardez les
journaux longtemps, dites-le à vos joueurs (RGPD), ou faites-les tourner
(`journalctl --vacuum-time=30d`).
