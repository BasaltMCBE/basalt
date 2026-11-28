-- Fichier principal, désigné par « main » dans plugin.yml.
local config = require("config")

-- Écouteur d'événements : chaque méthode « on<Événement> » reçoit cet événement
local Gardien = {}

function Gardien:onEnable(event)
  local p = event:getPlugin()
  server.log(p.name .. " v" .. p.version .. " : " .. #config.bannis .. " pseudo(s) en liste noire")
end

-- Annuler PlayerLoginEvent refuse l'entrée, avec le message choisi
function Gardien:onPlayerLogin(event)
  local nom = event:getPlayer():getName()
  for _, banni in ipairs(config.bannis) do
    if nom:lower() == banni:lower() then
      event:setKickMessage("Vous êtes banni de ce serveur.")
      event:cancel()
      return
    end
  end
end

function Gardien:onPlayerJoin(event)
  local joueur = event:getPlayer()
  if joueur:hasPermission("gardien.accueil") then
    joueur:sendMessage(config.accueil .. " " .. joueur:getDisplayName())
  end
end

server.registerEvents(Gardien)

-- La description de la commande vient de plugin.yml
server.command("expulser", function(args)
  if #args == 0 then
    server.log("Usage : expulser <joueur> [raison]")
    return
  end
  local cible = server.getPlayer(args[1])
  if not cible then
    server.log(args[1] .. " n'est pas en jeu")
    return
  end
  cible:kick(args[2] or "Expulsé par un administrateur.")
end)
