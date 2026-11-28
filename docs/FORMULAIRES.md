# Formulaires et menus

Les **formulaires** sont les fenêtres du jeu qu'un plugin ouvre chez un joueur : une liste de
boutons, une question à deux réponses, ou des champs à remplir. Un **pack de ressources** peut
changer leur apparence (le « JSON UI » du jeu) : c'est ainsi que les grands serveurs affichent
leurs menus de jeux en grille de cartes. Basalt fournit l'API des formulaires et un pack d'exemple
qui redessine les menus à boutons.

- [Ouvrir un formulaire depuis un plugin](#ouvrir-un-formulaire-depuis-un-plugin)
- [Changer leur apparence : un pack de ressources](#changer-leur-apparence--un-pack-de-ressources)
- [Comment ça marche](#comment-ça-marche)
- [Limites](#limites)

## Ouvrir un formulaire depuis un plugin

### Des boutons

```lua
local menu = server.form("Jeux", "Où veux-tu aller ?")
menu:button("§lBEDWARS\n§r§712 joueurs", "textures/items/bed_red")
menu:button("§lSKYWARS\n§r§78 joueurs", "textures/items/diamond_sword")
menu:onSubmit(function(joueur, bouton)
  joueur:sendMessage("Tu as choisi le bouton " .. bouton)   -- 1, 2, 3…
end)
menu:onClose(function(joueur) end)                            -- fermé sans choisir

menu:send(joueur)          -- un objet joueur ou un pseudo
```

L'image d'un bouton est facultative : un chemin du jeu (`textures/items/diamond`), une image
d'un pack (`textures/basalt_menus/piece`, sans `.png`) ou une adresse web (`https://…`).
Un texte peut tenir sur plusieurs lignes (`\n`) et porter des codes de couleur (`§l` gras,
`§7` gris, `§r` retour au normal).

### Oui ou non

```lua
local sur = server.modal("Quitter la partie", "Tu perdras ta progression.", "Quitter", "Rester")
sur:onSubmit(function(joueur, oui)
  if oui then joueur:setWorld("lobby") end
end)
sur:send(joueur)
```

### Des champs

```lua
local fiche = server.customForm("Inscription")
fiche:label("Remplis ta fiche pour le tournoi.")
fiche:input("Nom d'équipe", "Les Creepers", "", "equipe")         -- texte, exemple, défaut, nom
fiche:dropdown("Couleur", { "Rouge", "Bleu", "Vert" }, 1, "couleur") -- défaut : 1er choix
fiche:toggle("Mode difficile", false, "difficile")
fiche:slider("Joueurs", 2, 8, 1, 4, "taille")                      -- min, max, pas, défaut
fiche:onSubmit(function(joueur, v)
  joueur:sendMessage(v.equipe .. " (" .. ({ "rouge", "bleue", "verte" })[v.couleur] .. "), " .. v.taille .. " joueurs")
end)
fiche:send(joueur)
```

La réponse est une table : une valeur par champ, dans l'ordre (`v[2]`, `v[3]`…, `nil` pour
un `label`), et aussi par nom quand le champ en a un (`v.equipe`). Un `dropdown` donne le
numéro du choix (1, 2, 3…), un `toggle` vrai ou faux, un `slider` un nombre.

### À savoir

- Un même formulaire peut être envoyé à plusieurs joueurs, et plusieurs fois ; chaque réponse
  appelle `onSubmit` avec le joueur qui a répondu.
- Pour un menu dont le contenu change (nombre de joueurs, solde), refaites-le à chaque
  ouverture : c'est léger.
- Le jeu n'affiche qu'un formulaire à la fois ; un joueur qui part en laisse un sans réponse,
  ce qui ne gêne pas.
- `formulaire:setTitle(texte)` et `formulaire:setContent(texte)` changent le titre et le texte.

## Changer leur apparence : un pack de ressources

L'apparence d'un formulaire à boutons se change avec un **pack de ressources** qui redessine
la fenêtre en JSON UI (le fichier `ui/server_form.json` du jeu). Le pack peut porter plusieurs
**styles** (une grille de cartes pour un menu de jeux, une liste pour un market…) ; le plugin
choisit le sien par un **marqueur** invisible à la fin du titre :

```lua
local menu = server.form("JEUX§u§0§0§r", "Choisis un jeu.")      -- style 1
local market = server.form("MARKET§u§0§1§r", "Les offres.")     -- style 2
market:button("§lÉPÉE EN DIAMANT\n§8Vendu par Steve", "textures/items/diamond_sword", "§a1 200")
```

Le même marqueur sur une **fenêtre à champs** (`server.customForm("RÉGLAGES§u§0§0§r")`)
lui donne la fenêtre, le titre et le bandeau du style, et redessine ses champs (intitulés,
zone de texte, liste, interrupteur, curseur, bouton d'envoi) aux couleurs du style. Ce sont
toujours les champs du jeu, seule leur apparence change : les réponses arrivent comme
d'habitude. Exemple : `/reglages`.

Dans un style en liste, le 3e argument de `button` est le texte du cadre de droite (un prix,
16 octets au plus) : donnez-le à **chaque** bouton, même `""`, car le pack prend les 16
premiers octets du texte pour ce cadre.

**Inventaires** (`server.inventory`, de vraies cases d'objets) : le jeu ne laisse pas lire le
titre d'un coffre au pack. Le marqueur se met donc dans le **nom de l'objet de la case 1** :

```lua
local boutique = server.inventory("§lBOUTIQUE", 27)
boutique:setItem(1, "minecraft:gray_stained_glass_pane", 1, { name = "§r §u§0§1§r" })
```

Le coffre prend alors le fond du style sous ses cases, et son titre la couleur du titre du
style. Exemples : `/coffre` (27 cases) et `/grandcoffre` (54 cases).

Installer un pack : déposez le .zip dans `resource_packs/`, ajoutez son nom sous
`resource_stack` dans `resource_packs/resource_packs.yml` (voir [PACKS.md](PACKS.md)), et
redémarrez. Changez sa version à chaque modification, sinon le jeu garde l'ancienne.

Exemple complet : le plugin `docs/exemples/Menus` (commandes `/jeux` en grille, `/market` en
liste) avec son pack `docs/exemples/menus-basalt.zip`.

## Comment ça marche

Le plugin envoie un formulaire ordinaire (paquet `ModalFormRequest`, sa description en JSON) ;
le jeu répond par le bouton choisi (`ModalFormResponse`). Rien de spécial côté serveur.

Le pack, lui, remplace une partie du fichier `ui/server_form.json` du jeu :

- il ajoute sa propre fabrique de formulaires à boutons, à côté de celle du jeu ;
- le contenu de l'écran des formulaires reçoit la taille de l'écran (dans le jeu, il n'en a
  pas : ses fenêtres ont des tailles fixes), pour que les tailles en % des styles comptent ;
- toutes les images ont `keep_ratio: false`, sans quoi le jeu garde les proportions de la
  texture (un fond rectangulaire sortirait carré) ;
- chaque style est un panneau visible seulement quand le titre contient son marqueur
  (`(not ((#title_text - '§u§0§0§r') = #title_text))`) ;
- le formulaire du jeu, lui, se cache quand le titre contient un des marqueurs.

Les marqueurs sont des codes de mise en forme placés après le texte : ils ne se voient pas.
Un formulaire sans marqueur garde l'apparence du jeu, ce qui laisse les autres plugins
tranquilles.

## Limites

- **La place disponible varie** selon l'appareil et la taille d'interface du joueur :
  vérifiez en jeu, sur un téléphone aussi. Le pack d'exemple a été vérifié en jeu sur PC
  (Bedrock 1.26.65).
- Le jeu ne signale presque jamais une erreur de JSON UI : un pack qui ne lui plaît pas laisse
  simplement l'apparence normale. Si c'est le cas, dites-le avec une capture et la version du
  jeu.
- La fenêtre a la hauteur choisie (en % de l'écran) et les cartes défilent dedans : réglez
  la hauteur d'après le nombre de cartes du menu. Une hauteur calculée d'après le contenu a été
  essayée, sans succès en jeu.
- Les fenêtres oui/non (`server.modal`) gardent l'apparence du jeu, marqueur ou pas (vu en
  jeu : le jeu les dessine avec un autre écran). Pour un oui/non stylé, utilisez un
  `server.form` à deux boutons.

