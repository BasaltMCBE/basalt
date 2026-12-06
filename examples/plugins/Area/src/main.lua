-- Area : zones protégées pour Basalt.
--
-- Une zone est une sphère (un centre et un rayon), un cuboïde (deux coins) ou un monde
-- entier. Chaque zone permet ou refuse des flags : cassage, pose, explosion, dégâts, pvp…
-- Là où des zones se chevauchent, la priorité la plus haute décide (puis la plus petite).
-- Tapez /area pour la liste des commandes.
local zones = require("zones")
local protection = require("protection")
local selection = require("selection")
require("commandes")

server.registerEvents(protection)

local Fin = {}
function Fin:onPlayerQuit(event) selection.oublier(event:getPlayer()) end
function Fin:onEnable(event)
  server.log("Area v" .. event:getPlugin().version .. " : " .. #zones.toutes() .. " zone(s)")
end
server.registerEvents(Fin)

-- Pour les autres plugins : server.sendPluginMessage("area:flag", "flag;monde;x;y;z") répond
-- sur le canal « area:reponse » par « flag;monde;x;y;z;oui|non;zone ».
local Messages = {}
function Messages:onPluginMessage(event)
  if event:getChannel() ~= "area:flag" then return end
  local flag, monde, x, y, z = event:getData():match("^([^;]+);([^;]*);(-?[%d.]+);(-?[%d.]+);(-?[%d.]+)$")
  if not flag then return end
  local permis, zone = zones.flag(flag, monde ~= "" and monde or nil, tonumber(x), tonumber(y), tonumber(z))
  server.sendPluginMessage("area:reponse", table.concat({ flag, monde, x, y, z, permis and "oui" or "non", zone and zone.nom or "" }, ";"))
end
server.registerEvents(Messages)
