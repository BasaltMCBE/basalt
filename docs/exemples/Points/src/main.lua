-- Un point par bloc cassé ; /points montre son score et le meilleur joueur.
-- Copiez le dossier Points dans plugins/, puis tapez « reload » dans la console.

local points = server.loadData("points", {})

local Compteur = {}

-- MONITOR : on regarde le résultat final, après les autres plugins (un bloc protégé dont le
-- cassage a été annulé ne compte pas)
Compteur.priorities = { onBlockBreak = EventPriority.MONITOR }
function Compteur:onBlockBreak(event)
  local nom = event:getPlayer():getName()
  points[nom] = (points[nom] or 0) + 1
end

-- À l'arrêt du serveur (et avant un reload) : les scores sont enregistrés
function Compteur:onDisable()
  server.saveData("points", points)
end

server.registerEvents(Compteur)

-- Enregistre aussi les scores toutes les minutes (et pas à chaque bloc : c'est plus léger)
server.getScheduler():scheduleRepeatingTask(function()
  server.saveData("points", points)
end, 1200)

server.command("points", function(args, joueur)
  local meilleur, record = nil, 0
  for nom, score in pairs(points) do
    if score > record then meilleur, record = nom, score end
  end
  local texte = "Personne n'a encore de point."
  if meilleur then texte = "Meilleur joueur : " .. meilleur .. " avec " .. record .. " points." end
  if joueur then
    joueur:sendMessage(TextFormat.AQUA .. "Vous avez " .. (points[joueur:getName()] or 0) .. " points. " .. texte)
  else
    server.log(texte)
  end
end)
