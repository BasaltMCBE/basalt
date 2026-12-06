-- Les deux coins choisis par chaque joueur (baguette ou /area pos1, /area pos2).
local config = require("config")
local affichage = require("affichage")

local S = {}
local coins = {}   -- pseudo en minuscules -> { monde, [1] = { x, y, z }, [2] = { x, y, z } }

local function court(nom) return (nom or ""):gsub("^minecraft:", "") end

function S.est_baguette(joueur)
  return court(joueur:getItemInHand()) == court(config.baguette) and court(config.baguette) ~= ""
    and joueur:hasPermission("area.gerer")
end

-- `baguette` : choisi à la baguette (un clic maintenu ne compte qu'une fois)
function S.coin(joueur, n, x, y, z, baguette)
  local cle = joueur:getName():lower()
  local sel = coins[cle]
  local monde = joueur:getWorld()
  -- (des coins pris dans un autre monde sont oubliés)
  if not sel or sel.monde:lower() ~= monde:lower() then
    sel = { monde = monde }
    coins[cle] = sel
  end
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  -- Clic maintenu : le jeu répète le clic à chaque tick. Le même coin sur le même bloc
  -- ne compte qu'une fois (sauf après 2 secondes, pour remontrer la sélection)
  local avant, maintenant = sel[n], server.millis()
  if baguette and avant and avant.x == x and avant.y == y and avant.z == z and maintenant - (avant.t or 0) < 2000 then
    avant.t = maintenant
    return
  end
  sel[n] = { x = x, y = y, z = z, t = maintenant }
  local texte = string.format("§aCoin %d : %d %d %d", n, sel[n].x, sel[n].y, sel[n].z)
  local a, b = sel[1], sel[2]
  if a and b then
    local taille = (math.abs(a.x - b.x) + 1) * (math.abs(a.y - b.y) + 1) * (math.abs(a.z - b.z) + 1)
    texte = texte .. string.format(" §7(%d blocs, /area creer <nom>)", taille)
  end
  joueur:sendMessage(texte)
  S.montrer(joueur)
end

-- Montre la sélection : le cuboïde entre les deux coins, ou le seul coin choisi.
-- Faux s'il n'y a rien à montrer.
function S.montrer(joueur)
  local sel = coins[joueur:getName():lower()]
  if not sel or sel.monde:lower() ~= joueur:getWorld():lower() then return false end
  local a, b = sel[1], sel[2]
  if a and b then
    affichage.montrer(joueur, affichage.boite(
      { x = math.min(a.x, b.x), y = math.min(a.y, b.y), z = math.min(a.z, b.z) },
      { x = math.max(a.x, b.x), y = math.max(a.y, b.y), z = math.max(a.z, b.z) }), 10)
  elseif a or b then
    local c = a or b
    affichage.montrer(joueur, affichage.boite(c, c), 10)
  else
    return false
  end
  return true
end

-- Monde, min et max de la sélection, ou nil
function S.boite(joueur)
  local sel = coins[joueur:getName():lower()]
  if not (sel and sel[1] and sel[2]) then return nil end
  local a, b = sel[1], sel[2]
  return sel.monde,
    { x = math.min(a.x, b.x), y = math.min(a.y, b.y), z = math.min(a.z, b.z) },
    { x = math.max(a.x, b.x), y = math.max(a.y, b.y), z = math.max(a.z, b.z) }
end

function S.oublier(joueur) coins[joueur:getName():lower()] = nil end

return S
