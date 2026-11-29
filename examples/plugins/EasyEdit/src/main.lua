-- EasyEdit pour Basalt : édition du monde en volume, sur le modèle du plugin EasyEdit de
-- PocketMine. Les commandes sont celles du jeu : /wand, /set stone…
--
-- Tout est fait dans le plugin, avec l'API du monde du serveur (server.getWorld()). Le code
-- est rangé dans src/, et les réglages dans resources/config.yml (copié au premier
-- lancement dans plugin_data/EasyEdit/config.yml, où on le modifie) :
--   config.lua      lecture des réglages (baguette, limites, historique)
--   positions.lua   positions rangées dans un entier, pieds du joueur
--   selection.lua   les deux coins de chaque joueur
--   pattern.lua     motifs « stone,dirt » et « 70%stone,30%dirt »
--   editor.lua      file d'opérations appliquées par tranches, historique
--   wand.lua        la baguette (écouteurs d'événements)
--   commands/       une famille de commandes par fichier

require("editor").start()

require("commands.selection")
require("commands.blocks")
require("commands.shapes")
require("commands.clipboard")
require("commands.move")
require("commands.history")
require("commands.help")

server.registerEvents(require("wand"))
