-- Les zones : formes, enregistrement et recherche.
--
-- Une zone est une table :
--   nom, monde, forme ("cuboide", "sphere" ou "monde"),
--   min = { x, y, z }, max = { x, y, z }        (cuboïde, bornes comprises)
--   centre = { x, y, z }, rayon                 (sphère)
--   priorite (0 par défaut), flags = { cassage = false, … }, membres = { pseudo = true },
--   accueil, adieu (messages à l'entrée et à la sortie, facultatifs)
--
-- Un flag absent d'une zone n'y est pas réglé : c'est la zone suivante qui décide (une zone
-- de priorité plus basse, ou plus grande à priorité égale), et hors de toute zone tout est permis.
local M = {}

local zones = server.loadData("zones", {})   -- nom en minuscules -> zone
local par_monde = {}                          -- monde en minuscules -> liste de zones

local function volume(z)
  if z.forme == "cuboide" then
    return (z.max.x - z.min.x + 1) * (z.max.y - z.min.y + 1) * (z.max.z - z.min.z + 1)
  elseif z.forme == "sphere" then
    return 4 / 3 * math.pi * z.rayon ^ 3
  end
  return math.huge
end

-- Ordre de décision : priorité la plus haute, puis la zone la plus petite
local function avant(a, b)
  if (a.priorite or 0) ~= (b.priorite or 0) then return (a.priorite or 0) > (b.priorite or 0) end
  if a._volume ~= b._volume then return a._volume < b._volume end
  return a.nom < b.nom
end

local function indexer()
  par_monde = {}
  for _, z in pairs(zones) do
    z._volume = volume(z)
    local cle = z.monde:lower()
    par_monde[cle] = par_monde[cle] or {}
    table.insert(par_monde[cle], z)
  end
  for _, liste in pairs(par_monde) do table.sort(liste, avant) end
end

-- Copie sans les champs calculés (ceux qui commencent par _)
local function propre(z)
  local copie = {}
  for k, v in pairs(z) do
    if type(k) ~= "string" or k:sub(1, 1) ~= "_" then copie[k] = v end
  end
  return copie
end

function M.enregistrer()
  local donnees = {}
  for cle, z in pairs(zones) do donnees[cle] = propre(z) end
  server.saveData("zones", donnees)
  indexer()
end

-- Le bloc (x, y, z) est-il dans la zone ?
function M.contient(z, x, y, z_)
  if z.forme == "cuboide" then
    return x >= z.min.x and x <= z.max.x and y >= z.min.y and y <= z.max.y and z_ >= z.min.z and z_ <= z.max.z
  elseif z.forme == "sphere" then
    local dx, dy, dz = x - z.centre.x, y - z.centre.y, z_ - z.centre.z
    return dx * dx + dy * dy + dz * dz <= z.rayon * z.rayon
  end
  return true   -- monde entier
end

-- Zones qui contiennent ce bloc, de celle qui décide à la dernière
function M.a(monde, x, y, z)
  local trouvees = {}
  local liste = par_monde[(monde or server.worlds.default()):lower()]
  if not liste then return trouvees end
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  for _, zone in ipairs(liste) do
    if M.contient(zone, x, y, z) then trouvees[#trouvees + 1] = zone end
  end
  return trouvees
end

-- Valeur d'un flag en ce bloc : true (permis) ou false, et la zone qui décide (nil : aucune)
function M.flag(nom, monde, x, y, z)
  for _, zone in ipairs(M.a(monde, x, y, z)) do
    local v = zone.flags[nom]
    if v ~= nil then return v, zone end
  end
  return true, nil
end

function M.get(nom) return nom and zones[nom:lower()] end

function M.toutes(monde)
  local liste = {}
  for _, z in pairs(zones) do
    if not monde or z.monde:lower() == monde:lower() then liste[#liste + 1] = z end
  end
  table.sort(liste, function(a, b) return a.nom:lower() < b.nom:lower() end)
  return liste
end

-- Nouvelle zone : `forme` et ses champs sont déjà remplis ; les flags refusés par défaut
-- (config.yml) y sont posés.
function M.creer(zone, refuses)
  zone.flags = zone.flags or {}
  for _, f in ipairs(refuses or {}) do zone.flags[f] = false end
  zone.membres = zone.membres or {}
  zone.priorite = zone.priorite or 0
  zones[zone.nom:lower()] = zone
  M.enregistrer()
  return zone
end

function M.supprimer(nom)
  zones[nom:lower()] = nil
  M.enregistrer()
end

function M.renommer(zone, nouveau)
  zones[zone.nom:lower()] = nil
  zone.nom = nouveau
  zones[nouveau:lower()] = zone
  M.enregistrer()
end

-- Un nom de zone : lettres, chiffres, - et _, 32 au plus
function M.nom_valide(nom)
  return type(nom) == "string" and #nom <= 32 and nom:match("^[%w_%-]+$") ~= nil
end

-- Description courte d'une forme
function M.forme(z)
  if z.forme == "cuboide" then
    return string.format("cuboïde de %d %d %d à %d %d %d", z.min.x, z.min.y, z.min.z, z.max.x, z.max.y, z.max.z)
  elseif z.forme == "sphere" then
    return string.format("sphère de rayon %s autour de %d %d %d", z.rayon, z.centre.x, z.centre.y, z.centre.z)
  end
  return "monde entier"
end

indexer()
return M
