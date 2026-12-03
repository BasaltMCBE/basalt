-- EasyEdit pour Basalt : édition du monde en volume, sur le modèle du plugin EasyEdit de
-- PocketMine. Les commandes sont celles du jeu : /wand, /set stone…
--
-- Le plugin est une classe héritée de PluginBase, comme dans PocketMine : Basalt en crée
-- l'objet et appelle onLoad, où il inscrit ses commandes (des objets Command, avec les
-- arguments du jeu) et son écouteur (la baguette).
-- Tout est fait dans le plugin, avec l'API du monde du serveur (server.getWorld()). Le code
-- est rangé dans src/, et les réglages dans resources/config.yml (copié au premier
-- lancement dans plugin_data/EasyEdit/config.yml, où on le modifie) :
--   config.lua      lecture des réglages (baguette, limites, historique)
--   positions.lua   positions rangées dans un entier, pieds du joueur
--   selection.lua   les deux coins de chaque joueur
--   pattern.lua     motifs « stone,dirt » et « 70%stone,30%dirt »
--   editor.lua      file d'opérations appliquées par tranches, historique
--   wand.lua        la baguette (un écouteur : classe héritée de Listener)
--   commands/       une famille de commandes par fichier ; util.lua porte la classe des
--                   commandes et leurs arguments

local commands = require("commands.util")
local Wand = require("wand")

local EasyEdit = class(PluginBase)

function EasyEdit:onLoad()
  require("editor").start()
  -- Chaque famille crée ses commandes (des objets Command) ; elles sont inscrites ici
  for _, family in ipairs({ "selection", "blocks", "shapes", "clipboard", "move", "history", "help" }) do
    require("commands." .. family)
  end
  local map = self:getServer():getCommandMap()
  for _, command in ipairs(commands.all()) do map:register(command) end
  self:getServer():getPluginManager():registerEvents(Wand(self), self)
end

function EasyEdit:onEnable()
  self:getLogger():info("EasyEdit " .. self:getDescription():getVersion() .. " : " .. #commands.all() .. " commandes")
end

return EasyEdit
