-- Message de bienvenue, et un petit kit pour les nouveaux joueurs.
-- Copiez le dossier Bienvenue dans plugins/, puis tapez « reload » dans la console.

-- Les réglages : resources/config.yml, copié dans plugin_data/Bienvenue/config.yml au premier
-- lancement (c'est cette copie que l'on modifie)
local config = server.getConfig({
  message = "Bienvenue sur le serveur !",
  kit = true,
})

-- L'écouteur : une table dont chaque méthode « on<Événement> » reçoit cet événement
local Accueil = {}

-- Un joueur arrive dans le monde
function Accueil:onPlayerJoin(event)
  local joueur = event:getPlayer()
  joueur:sendMessage(TextFormat.GREEN .. config.message)
  -- Le message affiché à tous remplace celui du serveur
  event:setJoinMessage(TextFormat.YELLOW .. joueur:getName() .. " vient d'arriver")
end

-- Ses données sont chargées : isNewPlayer() est vrai à sa toute première visite
function Accueil:onPlayerDataLoad(event)
  if event:isNewPlayer() and config.kit then
    local joueur = event:getPlayer()
    joueur:give("minecraft:bread", 8)
    joueur:give("minecraft:stone_sword", 1)
    joueur:sendMessage(TextFormat.AQUA .. "Voici un petit kit pour bien commencer.")
  end
end

-- Un joueur part
function Accueil:onPlayerQuit(event)
  event:setQuitMessage(TextFormat.GRAY .. event:getPlayer():getName() .. " est parti")
end

server.registerEvents(Accueil)
