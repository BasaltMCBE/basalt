-- Les écouteurs qui appliquent les flags des zones.
local zones = require("zones")
local flags = require("flags")
local config = require("config")
local selection = require("selection")

local P = {}

-- ---- Outils -------------------------------------------------------------------------------

local function court(nom) return (nom or ""):gsub("^minecraft:", "") end

-- Ceux qui ont area.contourner passent partout, sauf s'ils ont coupé ce droit (/area contourner)
local coupe = {}
local function contourne(joueur)
  return joueur:hasPermission("area.contourner") and not coupe[joueur:getName():lower()]
end
function P.basculer(joueur)
  local cle = joueur:getName():lower()
  coupe[cle] = not coupe[cle] or nil
  return not coupe[cle]
end

-- Un message de refus par seconde au plus et par joueur
local dernier = {}
local function prevenir(joueur, zone, flag)
  if not joueur or not config.message then return end
  local cle, maintenant = joueur:getName():lower(), server.millis()
  if dernier[cle] and maintenant - dernier[cle] < 1000 then return end
  dernier[cle] = maintenant
  local texte = config.message:gsub("{zone}", zone.nom):gsub("{flag}", flag)
  joueur:sendMessage(texte)
end

-- Vrai (et la zone) si `flag` est refusé en ce bloc. Pour les flags qui ne visent que les
-- joueurs, les membres de la zone et ceux qui contournent passent.
local function refuse(flag, monde, x, y, z, joueur)
  local permis, zone = zones.flag(flag, monde, x, y, z)
  if permis then return false end
  if joueur and flags.joueur[flag] then
    if contourne(joueur) or zone.membres[joueur:getName():lower()] then return false end
  end
  return true, zone
end

-- Refuse un geste de joueur : annule l'événement et prévient le joueur
local function garder(event, flag, monde, x, y, z, joueur)
  local non, zone = refuse(flag, monde, x, y, z, joueur)
  if non then
    event:cancel()
    prevenir(joueur, zone, flag)
  end
  return non
end

-- Monde d'un bloc (Basalt récent), sinon celui du joueur ou de l'événement
local function monde_de(bloc, repli)
  if bloc and bloc.getWorldName then return bloc:getWorldName() end
  return repli
end

local function monde_evenement(event)
  local ok, m = pcall(function() return event:getWorld() end)
  if ok and type(m) == "string" and m ~= "" then return m end
  if ok and type(m) == "table" and m.getName then return m:getName() end
  return server.worlds.default()
end

local function position(joueur)
  local x, y, z = joueur:getPosition()
  return joueur:getWorld(), x, y, z
end

-- Objets qui posent quelque chose quand on clique un bloc (comptés comme « pose »)
local function pose_objet(objet)
  objet = court(objet)
  return objet == "flint_and_steel" or objet == "fire_charge" or objet == "armor_stand"
    or objet == "painting" or objet == "end_crystal" or objet == "item_frame" or objet == "glow_frame"
    or objet:find("_spawn_egg$") ~= nil or objet == "spawn_egg"
    or objet:find("minecart$") ~= nil or objet:find("boat$") ~= nil or objet:find("raft$") ~= nil
    or objet == "bone_meal" or objet:find("_bucket$") ~= nil
end

-- Blocs qui réagissent au clic (les conteneurs passent par InventoryOpenEvent)
local INTERACTIFS = {
  "door", "trapdoor", "fence_gate", "button", "lever", "bed", "anvil", "noteblock", "note_block",
  "repeater", "comparator", "daylight_detector", "cake", "jukebox", "bell", "cauldron",
  "flower_pot", "composter", "respawn_anchor", "campfire", "candle", "lectern", "beacon",
  "lodestone", "chiseled_bookshelf", "decorated_pot", "crafter", "sign", "loom", "stonecutter",
  "grindstone", "cartography_table", "smithing_table", "enchanting_table", "brewing_stand",
}
local function interactif(bloc)
  local nom = court(bloc)
  for _, motif in ipairs(INTERACTIFS) do
    if nom:find(motif, 1, true) then return true end
  end
  return false
end

-- ---- Blocs -------------------------------------------------------------------------------

function P:onBlockBreak(event)
  local joueur, bloc = event:getPlayer(), event:getBlock()
  -- La baguette de sélection : clic gauche = premier coin
  if selection.est_baguette(joueur) then
    event:cancel()
    selection.coin(joueur, 1, bloc:getX(), bloc:getY(), bloc:getZ(), true)
    return
  end
  garder(event, "cassage", monde_de(bloc, joueur:getWorld()), bloc:getX(), bloc:getY(), bloc:getZ(), joueur)
end

function P:onBlockPlace(event)
  local joueur, bloc = event:getPlayer(), event:getBlock()
  garder(event, "pose", monde_de(bloc, joueur:getWorld()), bloc:getX(), bloc:getY(), bloc:getZ(), joueur)
end

function P:onSignChange(event)
  local joueur, bloc = event:getPlayer(), event:getBlock()
  garder(event, "interaction", monde_de(bloc, joueur:getWorld()), bloc:getX(), bloc:getY(), bloc:getZ(), joueur)
end

function P:onPlayerInteract(event)
  local joueur, bloc = event:getPlayer(), event:getBlock()
  local x, y, z = bloc:getX(), bloc:getY(), bloc:getZ()
  -- Clic droit avec la baguette : second coin
  if selection.est_baguette(joueur) then
    event:cancel()
    selection.coin(joueur, 2, x, y, z, true)
    return
  end
  local monde = monde_de(bloc, joueur:getWorld())
  if pose_objet(joueur:getItemInHand()) then
    if garder(event, "pose", monde, x, y, z, joueur) then return end
  end
  if interactif(bloc:getName()) then
    garder(event, "interaction", monde, x, y, z, joueur)
  end
end

function P:onInventoryOpen(event)
  if event:getInventoryType() == "EnderChest" then return end   -- le coffre de l'Ender est à chacun
  local joueur, bloc = event:getPlayer(), event:getBlock()
  garder(event, "conteneurs", monde_de(bloc, monde_evenement(event)), bloc:getX(), bloc:getY(), bloc:getZ(), joueur)
end

-- ---- Explosions, feu, eau, nature ---------------------------------------------------------

-- Une explosion qui part d'une zone protégée n'a pas lieu du tout (ni dégâts ni blocs)
function P:onExplosion(event)
  if refuse("explosion", monde_evenement(event), event:getX(), event:getY(), event:getZ()) then
    event:cancel()
  end
end

-- Une explosion du dehors épargne les blocs des zones protégées
function P:onEntityExplode(event)
  local monde = monde_evenement(event)
  local gardes, retire = {}, false
  for _, bloc in ipairs(event:getBlockList()) do
    if refuse("explosion", monde_de(bloc, monde), bloc:getX(), bloc:getY(), bloc:getZ()) then
      retire = true
    else
      gardes[#gardes + 1] = bloc
    end
  end
  if retire then event:setBlockList(gardes) end
end

-- Un piston hors d'une zone ne pousse ni ne tire rien dedans (ni bloc, ni sa tête)
local function piston(event, sortie)
  if not event.getBlocks then return end   -- (Basalt d'avant les pistons annulables)
  local p = event:getBlock()
  local px, py, pz = p:getX(), p:getY(), p:getZ()
  local monde = monde_de(p, monde_evenement(event))
  local dx, dy, dz = event:getDirection()
  local cases = { sortie and { px + dx, py + dy, pz + dz } or { px - dx, py - dy, pz - dz } }
  for _, b in ipairs(event:getBlocks()) do
    cases[#cases + 1] = { b:getX(), b:getY(), b:getZ() }
    cases[#cases + 1] = { b:getX() + dx, b:getY() + dy, b:getZ() + dz }
  end
  for _, c in ipairs(cases) do
    local non, zone = refuse("pistons", monde, c[1], c[2], c[3])
    if non and not zones.contient(zone, px, py, pz) then return event:cancel() end
  end
end
function P:onBlockPistonExtend(event) piston(event, true) end
function P:onBlockPistonRetract(event) piston(event, false) end

function P:onBlockBurn(event)
  local bloc = event:getBlock()
  if refuse("feu", monde_de(bloc, monde_evenement(event)), bloc:getX(), bloc:getY(), bloc:getZ()) then event:cancel() end
end

function P:onBlockSpread(event)
  local bloc, nouveau = event:getBlock(), event:getNewBlock() or ""
  local flag = (nouveau:find("water") or nouveau:find("lava")) and "liquides" or (nouveau:find("fire") and "feu")
  if flag and refuse(flag, monde_de(bloc, monde_evenement(event)), bloc:getX(), bloc:getY(), bloc:getZ()) then
    event:cancel()
  end
end

function P:onLeavesDecay(event)
  local bloc = event:getBlock()
  if refuse("feuilles", monde_de(bloc, server.worlds.default()), bloc:getX(), bloc:getY(), bloc:getZ()) then event:cancel() end
end

function P:onBlockGrow(event)
  local bloc = event:getBlock()
  if refuse("pousse", monde_de(bloc, server.worlds.default()), bloc:getX(), bloc:getY(), bloc:getZ()) then event:cancel() end
end

-- ---- Joueurs : dégâts, faim, objets -------------------------------------------------------

function P:onEntityDamage(event)
  local victime = event:getPlayer()
  if not victime then return end
  local monde, x, y, z = position(victime)
  if refuse("degats", monde, x, y, z) then return event:cancel() end
  if event:getCause() == EntityDamageEvent.CAUSE_FALL and refuse("chute", monde, x, y, z) then
    return event:cancel()
  end
  local attaquant = event:getDamager()
  if attaquant then
    local non, zone = refuse("pvp", monde, x, y, z)
    if not non then
      local m2, x2, y2, z2 = position(attaquant)
      non, zone = refuse("pvp", m2, x2, y2, z2)
    end
    if non then
      event:cancel()
      prevenir(attaquant, zone, "pvp")
    end
  end
end

function P:onPlayerExhaust(event)
  if refuse("faim", position(event:getPlayer())) then event:cancel() end
end

function P:onPlayerDropItem(event)
  local joueur = event:getPlayer()
  local monde, x, y, z = position(joueur)
  garder(event, "lacher", monde, x, y, z, joueur)
end

function P:onEntityItemPickup(event)
  local joueur = event:getPlayer()
  if not joueur then return end
  local monde, x, y, z = position(joueur)
  if refuse("ramasser", monde, x, y, z, joueur) then event:cancel() end
end

-- ---- Créatures ----------------------------------------------------------------------------

local function monde_creature(c)
  if c.getWorldName then return c:getWorldName() end
  return server.worlds.default()
end

function P:onCreatureDamage(event)
  local joueur = event:getDamager()
  if not joueur then return end
  local c = event:getEntity()
  local x, y, z = c:getPosition()
  garder(event, "animaux", monde_creature(c), x, y, z, joueur)
end

function P:onCreatureSpawn(event)
  local c = event:getEntity()
  local x, y, z = c:getPosition()
  if refuse("creatures", monde_creature(c), x, y, z) then event:cancel() end
end

-- ---- Entrée et sortie ---------------------------------------------------------------------

local function contient(zone, x, y, z)
  return zones.contient(zone, math.floor(x), math.floor(y), math.floor(z))
end

function P:onPlayerMove(event)
  local joueur = event:getPlayer()
  local monde = joueur:getWorld()
  local fx, fy, fz = event:getFrom()
  local tx, ty, tz = event:getTo()
  -- Entrée refusée dans une zone où il n'était pas ; sortie refusée d'une zone qu'il quitte
  local non, zone = refuse("entree", monde, tx, ty, tz, joueur)
  local flag = "entree"
  if non and contient(zone, fx, fy, fz) then non = false end
  if not non then
    non, zone = refuse("sortie", monde, fx, fy, fz, joueur)
    flag = "sortie"
    if non and contient(zone, tx, ty, tz) then non = false end
  end
  if non then
    -- (Basalt récent : l'annulation le renvoie ; sinon on le renvoie soi-même)
    if not pcall(event.cancel, event) then joueur:teleport(math.floor(fx) + 0.5, fy, math.floor(fz) + 0.5) end
    prevenir(joueur, zone, flag)
    return
  end
  -- Messages d'accueil et d'adieu
  for _, z in ipairs(zones.a(monde, tx, ty, tz)) do
    if z.accueil and not contient(z, fx, fy, fz) then joueur:sendActionBar(z.accueil) end
  end
  for _, z in ipairs(zones.a(monde, fx, fy, fz)) do
    if z.adieu and not contient(z, tx, ty, tz) then joueur:sendActionBar(z.adieu) end
  end
end

-- Priorité basse : les autres plugins voient le refus, et peuvent le lever (handleCancelled)
P.priorities = {}
for nom, f in pairs(P) do
  if type(f) == "function" and nom:sub(1, 2) == "on" then P.priorities[nom] = EventPriority.LOW end
end

return P
