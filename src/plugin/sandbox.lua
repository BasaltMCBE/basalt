-- Préambule des plugins Basalt, exécuté dans chaque plugin avant son propre code.
--
-- 1. Il complète l'objet `server` : fichiers du plugin (données dans plugin_data/<nom>/,
--    fichiers fournis dans resources/), heure, alias.
-- 2. Pour un plugin protégé, il ne laisse ensuite que ce que le serveur donne : `server`,
--    le langage Lua de base (string, table, math, utf8, coroutine) et `require` pour les
--    propres fichiers du plugin. Tout le reste disparaît (io, os, debug, package, load…).
local src = __basalt_src
local res = __basalt_res
local data = __basalt_data
local protected = __basalt_protected
__basalt_src, __basalt_res, __basalt_data, __basalt_protected = nil, nil, nil, nil

local io_open = io.open
local os_time, os_date, os_clock = os.time, os.date, os.clock
local real_loadfile = loadfile
local real_load = load

-- Les fonctions de chaînes, prises avant que le plugin ne puisse les remplacer : la table
-- `string` est la sienne (c'est aussi celle des méthodes `nom:find(...)`), et un plugin qui
-- y mettrait un faux `find` ne doit pas tromper les contrôles ci-dessous.
local s_find, s_match, s_gsub, s_gmatch, s_sub, s_lower = string.find, string.match, string.gsub, string.gmatch, string.sub, string.lower
local s_pack, s_unpack, m_type = string.pack, string.unpack, math.type
-- `type` est dans la liste blanche des globales gardées (voir `keep`), donc modifiable par le
-- plugin. Les contrôles qui doivent résister à un plugin hostile (en premier lieu la détection
-- des dépassements de limite du serveur) passent par cette copie, hors de sa portée.
local r_type = type

-- Nom de fichier donné par le plugin -> chemin sous `base`, ou nil s'il en sort
local function inside(base, name)
  if type(name) ~= "string" or name == "" or #name > 200 then return nil end
  name = s_gsub(name, "\\", "/")
  if s_sub(name, 1, 1) == "/" or s_find(name, "..", 1, true) or s_find(name, ":", 1, true) then return nil end
  if not s_match(name, "^[%w%._%-/ ]+$") then return nil end
  -- (noms réservés de Windows : « con », « nul », « com1 »… désignent des périphériques,
  -- avec ou sans extension, dans n'importe quel dossier)
  for part in s_gmatch(name, "[^/]+") do
    local stem = s_gsub(s_match(s_lower(part), "^([^%.]*)"), "%s+$", "")
    if stem == "con" or stem == "prn" or stem == "aux" or stem == "nul" or s_match(stem, "^com%d$") or s_match(stem, "^lpt%d$") then return nil end
  end
  return base .. name
end

local function read_file(path)
  if not path then return nil end
  local f = io_open(path, "rb")
  if not f then return nil end
  local text = f:read("a")
  f:close()
  return text
end

-- Place disque : au plus QUOTA octets dans les fichiers que le plugin écrit (taille de
-- chacun relevée à la première écriture), et au plus MAX_FILES fichiers différents par
-- lancement. Un plugin qui écrit en boucle ne remplit pas le disque du serveur.
local QUOTA, MAX_FILES = 64 * 1024 * 1024, 2000
local sizes, used, files = {}, 0, 0
local function write_file(path, text, mode)
  if not path then return false end
  text = tostring(text)
  local before = sizes[path]
  if before == nil then
    if files >= MAX_FILES then return false end
    local f = io_open(path, "rb")
    before = f and f:seek("end") or 0
    if f then f:close() end
  end
  local after = mode == "ab" and before + #text or #text
  if used - (sizes[path] or 0) + after > QUOTA then return false end
  local f = io_open(path, mode)
  if not f then return false end
  f:write(text)
  f:close()
  if sizes[path] == nil then files = files + 1 end
  used = used - (sizes[path] or 0) + after
  sizes[path] = after
  return true
end

-- Dossier des données du plugin (plugin_data/<nom>/) : le seul où il écrit.
function server.getDataFolder() return data end

-- Fichiers de données (dans plugin_data/<nom>/ uniquement) : `read` lit, `write` remplace
-- le contenu, `append` ajoute à la fin. Faux (ou nil) si le nom sort du dossier.
function server.read(name) return read_file(inside(data, name)) end
function server.write(name, text) return write_file(inside(data, name), text, "wb") end
function server.append(name, text) return write_file(inside(data, name), text, "ab") end

-- Fichiers fournis avec le plugin, dans son dossier resources/ (lecture seule).
function server.getResource(name) return read_file(inside(res, name)) end

-- Copie resources/<nom> dans le dossier des données ; un fichier déjà là est gardé, sauf si
-- `replace` est vrai. Vrai si le fichier est (désormais) dans le dossier des données.
function server.saveResource(name, replace)
  local target = inside(data, name)
  if not target then return false end
  if not replace and read_file(target) then return true end
  local text = server.getResource(name)
  if not text then return false end
  return write_file(target, text, "wb")
end

-- Copie resources/config.yml dans le dossier des données s'il n'y est pas encore.
function server.saveDefaultConfig() return server.saveResource("config.yml", false) end

-- Heure
function server.time() return os_time() end
-- Temps processeur, pour chronométrer un bout de code.
function server.clock() return os_clock() end
-- Date en texte ; format de os.date, « 2026-11-21 12:00:00 » par défaut.
function server.date(format, time)
  if format ~= nil and type(format) ~= "string" then return nil end
  return os_date(format or "%Y-%m-%d %H:%M:%S", time)
end

-- Fonctions brutes du serveur, gardées ici et retirées de `server` : les plugins passent par
-- les objets joueur et le planificateur (getScheduler) définis plus bas.
local raw_players, raw_kick, raw_after, raw_every = server._players, server._kick, server._after, server._every
server._players, server._kick, server._after, server._every = nil, nil, nil, nil
local raw_async, raw_async_take, raw_async_size = server._async, server._asynctake, server._asyncsize
server._async, server._asynctake, server._asyncsize = nil, nil, nil

-- Anciennes fonctions retirées : un plugin qui les appelle reçoit une erreur qui dit quoi
-- utiliser à la place, au lieu de « attempt to call a nil value ».
local REMOVED = {
  every = "server.getScheduler():scheduleRepeatingTask(fonction, ticks)",
  after = "server.getScheduler():scheduleDelayedTask(fonction, ticks)",
  everySeconds = "server.getScheduler():scheduleRepeatingTask(fonction, ticks) (20 ticks par seconde)",
  afterSeconds = "server.getScheduler():scheduleDelayedTask(fonction, ticks) (20 ticks par seconde)",
  players = "server.getOnlinePlayers()",
  kick = "server.getPlayer(pseudo):kick(raison)",
  position = "server.getPlayer(pseudo):getPosition()",
  motd = "server.getMotd()",
  set_motd = "server.setMotd(texte)",
  connect = "un écouteur de PlayerPreLoginEvent (server.registerEvents)",
  on = "les événements : server.registerEvents(écouteur), avec des méthodes comme onPlayerJoin(event) (voir docs/PLUGINS.md, « Événements »)",
  getPluginManager = "server.registerEvents(écouteur)",
}
setmetatable(server, { __index = function(_, key)
  local instead = REMOVED[key]
  if instead then
    error("server." .. key .. " n'existe plus : utilisez " .. instead, 2)
  end
end })

-- Modifier les objets et les blocs du jeu (voir docs/PLUGINS.md, « Modifier objets et blocs »).
-- Chaque valeur est vérifiée ici, pour que l'erreur désigne la ligne du plugin.
local modify = server._modify
server._modify = nil

-- Plusieurs mondes (voir docs/PLUGINS.md, « Mondes »). Ouvrir et fermer un monde se fait
-- quand l'appel du plugin se termine : la liste est à jour au tick suivant.
local raw_worlds = server._worlds
server._worlds = nil
local function world_name(name, usage)
  if type(name) ~= "string" or not name:match("^[%w_%-]+$") or #name > 32 then
    error(usage .. " : un nom de monde se compose de lettres, de chiffres, de « - » et de « _ » (32 au plus)", 3)
  end
  return name
end
server.worlds = {}
-- Noms des mondes ouverts, le monde principal en premier
function server.worlds.list() return raw_worlds() end
function server.worlds.default() return raw_worlds()[1] end
function server.worlds.isLoaded(name)
  name = tostring(name):lower()
  for _, w in ipairs(raw_worlds()) do
    if w:lower() == name then return true end
  end
  return false
end
-- Ouvre le monde `worlds/<nom>`, créé s'il n'existe pas : type « vanilla », « flat », « void », « nether » ou « end »
function server.worlds.load(name, kind, seed)
  world_name(name, "server.worlds.load(nom, type, graine)")
  if kind ~= nil and kind ~= "vanilla" and kind ~= "flat" and kind ~= "void" and kind ~= "nether" and kind ~= "end" then
    error("server.worlds.load(nom, type, graine) : le type est \"vanilla\", \"flat\", \"void\", \"nether\" ou \"end\"", 2)
  end
  local extra = kind or ""
  if kind and seed ~= nil then extra = extra .. " " .. tostring(seed):gsub("%s", "") end
  modify("world", "load", name, extra)
end
-- Enregistre et ferme un monde ; ses joueurs passent dans le monde principal
function server.worlds.unload(name)
  modify("world", "unload", world_name(name, "server.worlds.unload(nom)"), "")
end
-- Copie un monde modèle (fermé de préférence) vers un autre, qui doit être fermé : ce qui s'y
-- trouvait est remplacé. La copie se fait en arrière-plan ; server.worlds.load(cible) l'attend.
function server.worlds.copy(source, target)
  world_name(source, "server.worlds.copy(modèle, copie)")
  world_name(target, "server.worlds.copy(modèle, copie)")
  modify("world", "copy", source, target)
end
-- Remet un monde à neuf depuis un modèle : fermé s'il est ouvert (ses joueurs passent dans le
-- monde principal), remplacé par une copie du modèle, puis rouvert (WorldLoadEvent à la fin)
function server.worlds.reset(name, template)
  world_name(name, "server.worlds.reset(monde, modèle)")
  world_name(template, "server.worlds.reset(monde, modèle)")
  modify("world", "reset", name, template)
end
-- Supprime le dossier d'un monde fermé
function server.worlds.delete(name)
  modify("world", "delete", world_name(name, "server.worlds.delete(nom)"), "")
end
-- Bannissements (voir docs/PLUGINS.md, « Bannissements »). Une durée en secondes, ou rien
-- pour un bannissement définitif ; la cible d'addIp est une adresse ou le pseudo d'un joueur en jeu.
local raw_bans = server._bans
server._bans = nil
local function ban_text(v, what)
  if type(v) ~= "string" or v == "" or #v > 64 or v:find("[|%c]") then
    error("server.bans : " .. what .. " invalide", 3)
  end
  return v
end
local function ban_extra(reason, seconds)
  if reason ~= nil and type(reason) ~= "string" then error("server.bans : la raison est un texte", 3) end
  if seconds ~= nil and (type(seconds) ~= "number" or seconds < 1) then
    error("server.bans : la durée est un nombre de secondes (rien : définitif)", 3)
  end
  local r = tostring(reason or ""):gsub("[|%c]", " ")
  return tostring(seconds and math.floor(seconds) or 0) .. "|" .. r:sub(1, 200)
end
local function ban_entry(target, ip)
  target = tostring(target):lower()
  local now = server.time()
  for _, b in ipairs(raw_bans()) do
    if b.ip == ip and b.target == target and (b.expires < 0 or b.expires > now) then
      return { target = b.target, reason = b.reason, by = b.by, expires = b.expires >= 0 and b.expires or nil }
    end
  end
  return nil
end
server.bans = {}
function server.bans.add(name, reason, seconds) modify("ban", "add", ban_text(name, "pseudo"), ban_extra(reason, seconds)) end
function server.bans.addIp(target, reason, seconds) modify("ban", "add-ip", ban_text(target, "adresse"), ban_extra(reason, seconds)) end
function server.bans.remove(name) modify("ban", "remove", ban_text(name, "pseudo"), "") end
function server.bans.removeIp(ip) modify("ban", "remove-ip", ban_text(ip, "adresse"), "") end
-- Le bannissement en cours ({ target, reason, by, expires }), ou nil
function server.bans.get(name) return ban_entry(name, false) end
function server.bans.getIp(ip) return ban_entry(ip, true) end
function server.bans.isBanned(name) return ban_entry(name, false) ~= nil end
function server.bans.isIpBanned(ip) return ban_entry(ip, true) ~= nil end
-- Tous les bannissements en cours : { target, ip, reason, by, expires }
function server.bans.list()
  local out, now = {}, server.time()
  for _, b in ipairs(raw_bans()) do
    if b.expires < 0 or b.expires > now then
      out[#out + 1] = { target = b.target, ip = b.ip, reason = b.reason, by = b.by, expires = b.expires >= 0 and b.expires or nil }
    end
  end
  return out
end
-- Groupes de permissions (voir docs/PLUGINS.md, « Groupes de permissions ») : rangés dans
-- permissions.yml ; un changement est visible au tick suivant.
do
local raw_groups = server._groups
server._groups = nil
local function group_name(v)
  if type(v) ~= "string" or not v:lower():match("^[a-z0-9_%-]+$") or #v > 32 then
    error("server.permissions : nom de groupe invalide (minuscules, chiffres, _ et -)", 3)
  end
  return v:lower()
end
local function perm_node(v)
  if type(v) ~= "string" or v == "" or #v > 64 or not v:lower():match("^[a-z0-9_%.%-%*]+$") then
    error("server.permissions : permission invalide", 3)
  end
  return v:lower()
end
local function group_table(g)
  local perms = {}
  for _, p in ipairs(g.permissions) do perms[p.node] = p.value end
  return { name = g.name, permissions = perms, inherits = g.inherits, members = g.members, default = g.default }
end
server.permissions = {}
-- Tous les groupes : { name, permissions = { [permission] = true|false }, inherits, members, default }
function server.permissions.groups()
  local out = {}
  for _, g in ipairs(raw_groups()) do out[#out + 1] = group_table(g) end
  return out
end
function server.permissions.getGroup(name)
  name = group_name(name)
  for _, g in ipairs(raw_groups()) do
    if g.name == name then return group_table(g) end
  end
  return nil
end
function server.permissions.createGroup(name) modify("perm", "create", group_name(name), "") end
function server.permissions.deleteGroup(name) modify("perm", "delete", group_name(name), "") end
-- true : accordée ; false : retirée ; nil : le groupe n'en dit plus rien
function server.permissions.setGroupPermission(name, node, value)
  local v = value == nil and "default" or (value == true and "true" or "false")
  modify("perm", "set", group_name(name), perm_node(node) .. "|" .. v)
end
function server.permissions.addInherit(name, parent) modify("perm", "inherit", group_name(name), group_name(parent)) end
function server.permissions.removeInherit(name, parent) modify("perm", "uninherit", group_name(name), group_name(parent)) end
-- Groupe de tous les joueurs (nil : aucun)
function server.permissions.setDefaultGroup(name)
  if name == nil then modify("perm", "nodefault", "", "") else modify("perm", "default", group_name(name), "") end
end
local function player_name(p)
  local n = type(p) == "table" and p.name or p
  if type(n) ~= "string" or n == "" or #n > 32 or n:find("[|%c]") then
    error("server.permissions : pseudo invalide", 3)
  end
  return n
end
function server.permissions.addMember(name, player) modify("perm", "add", group_name(name), player_name(player)) end
function server.permissions.removeMember(name, player) modify("perm", "remove", group_name(name), player_name(player)) end
-- Groupes d'un joueur (en jeu ou non), le groupe de tous en premier
function server.permissions.groupsOf(player)
  local key, out = player_name(player):lower(), {}
  for _, g in ipairs(raw_groups()) do
    if g.default then table.insert(out, 1, g.name) end
  end
  for _, g in ipairs(raw_groups()) do
    if not g.default then
      for _, m in ipairs(g.members) do
        if m == key then out[#out + 1] = g.name break end
      end
    end
  end
  return out
end
end
local ITEM_KEYS = { food = "number", saturation = "number", leftover = "string", durability = "number", attackDamage = "number" }
local BLOCK_KEYS = { drops = "table", falls = "boolean", needsFloor = "boolean", breakable = "boolean" }
local function modifier(kind, keys, usage)
  local api = {}
  function api.modify(name, values)
    if type(name) ~= "string" or type(values) ~= "table" then error(usage, 2) end
    for key, value in pairs(values) do
      local expected = keys[key]
      if not expected then
        local known = {}
        for k in pairs(keys) do known[#known + 1] = k end
        table.sort(known)
        error("valeur inconnue « " .. tostring(key) .. " » ; valeurs possibles : " .. table.concat(known, ", "), 2)
      end
      if type(value) ~= expected then
        error(key .. " attend " .. expected .. ", reçu " .. type(value), 2)
      end
      if key == "drops" then
        -- { "minecraft:diamond", { "minecraft:stick", 2 } } ou { ["minecraft:diamond"] = 2 }
        local parts = {}
        for k, v in pairs(value) do
          local item, count
          if type(k) == "string" then item, count = k, v
          elseif type(v) == "table" then item, count = v[1] or v.item, v[2] or v.count or 1
          else item, count = v, 1 end
          if type(item) ~= "string" or type(count) ~= "number" or count < 1 or item:find("[=,]") then
            error("drops attend des objets et des quantités, par exemple { [\"minecraft:diamond\"] = 2 }", 2)
          end
          parts[#parts + 1] = item .. "=" .. math.floor(count)
        end
        table.sort(parts)
        value = table.concat(parts, ",")
      end
      modify(kind, name, key, tostring(value))
    end
  end
  function api.reset(name)
    if type(name) ~= "string" then error(usage, 2) end
    modify(kind, name, "reset", "")
  end
  return api
end
server.items = modifier("item", ITEM_KEYS, "server.items.modify(nom, { food = 8, ... })")
server.blocks = modifier("block", BLOCK_KEYS, "server.blocks.modify(nom, { falls = true, ... })")
-- Créer un contenu : vérifie le nom et les réglages, puis transmet la fiche au serveur
local function creator(kind, keys, usage)
  return function(name, values)
    if type(name) ~= "string" or (values ~= nil and type(values) ~= "table") then error(usage, 2) end
    if not name:match("^[a-z0-9_]+:[a-z0-9_]+$") then
      error("nom invalide « " .. name .. " » : minuscules, chiffres et _ autour de « : », par exemple monserveur:rubis", 2)
    end
    if name:match("^minecraft:") then
      error("l'espace de noms « minecraft » est réservé au jeu : pour changer un contenu du jeu, utilisez modify", 2)
    end
    local lines, after = {}, {}
    for key, value in pairs(values or {}) do
      local expected = keys[key]
      if not expected then
        local known = {}
        for k in pairs(keys) do known[#known + 1] = k end
        table.sort(known)
        error("réglage inconnu « " .. tostring(key) .. " » ; réglages possibles : " .. table.concat(known, ", "), 2)
      end
      if type(value) ~= expected then
        error(key .. " attend " .. expected .. ", reçu " .. type(value), 2)
      end
      if expected == "table" then
        after[key] = value
      elseif key == "_stages" then
        lines[#lines + 1] = "stages\t" .. value
      elseif key == "_drops" then
        lines[#lines + 1] = "drops\t" .. value
      elseif key == "_box" then
        lines[#lines + 1] = "box\t" .. value
      else
        lines[#lines + 1] = key .. "\t" .. tostring(value):gsub("[\t\r\n]", " ")
      end
    end
    table.sort(lines)
    modify(kind, name, "", table.concat(lines, "\n"))
    return after
  end
end
-- Créer un bloc (voir docs/PLUGINS.md, « Créer des blocs »)
local NEW_BLOCK_KEYS = {
  name = "string", texture = "string", textureTop = "string", textureBottom = "string", textureFront = "string", rotation = "string", stages = "table",
  hardness = "number", light = "number", friction = "number",
  transparent = "boolean", translucent = "boolean", solid = "boolean", geometry = "string", culling = "string", tool = "string", tier = "string", xp = "number", xpMax = "number",
  width = "number", height = "number", box = "table",
  category = "string", group = "string", creative = "boolean", drops = "table", falls = "boolean", needsFloor = "boolean", breakable = "boolean",
  _stages = "string", _box = "string",
}
local create_block = creator("new-block", NEW_BLOCK_KEYS, "server.blocks.create(\"monserveur:minerai\", { name = \"Minerai\", texture = \"minerai\" })")
function server.blocks.create(name, values)
  -- Butin, chute, appui : les mêmes réglages que pour un bloc du jeu, appliqués ensuite
  local behaviour, rest = {}, {}
  for key, value in pairs(values or {}) do
    if BLOCK_KEYS[key] then behaviour[key] = value else rest[key] = value end
  end
  if type(values) ~= "table" and values ~= nil then rest = values end
  -- Stades de croissance : la liste de leurs images, de la pousse à la maturité
  local stages = rest.stages
  if type(stages) == "table" then
    for i, image in ipairs(stages) do
      if type(image) ~= "string" then error("stages attend une liste d'images, par exemple { \"pousse\", \"epi\" }", 2) end
    end
    rest.stages = nil
    rest._stages = table.concat(stages, ",")
  end
  -- Boîte libre : { x1, y1, z1, x2, y2, z2 }, deux coins opposés, en blocs (0 à 1)
  local box = rest.box
  if type(box) == "table" then
    local parts = {}
    for i = 1, 6 do
      if type(box[i]) ~= "number" or box[i] ~= box[i] then
        error("box attend six nombres de 0 à 1, deux coins opposés : { x1, y1, z1, x2, y2, z2 }", 2)
      end
      parts[i] = string.format("%.4f", box[i])
    end
    rest.box = nil
    rest._box = table.concat(parts, " ")
  end
  create_block(name, rest)
  if next(behaviour) then server.blocks.modify(name, behaviour) end
end
-- Créer une créature (voir docs/PLUGINS.md, « Créer des créatures »)
local NEW_ENTITY_KEYS = {
  looks = "string", ownModel = "boolean", name = "string", nameVisible = "boolean", invulnerable = "boolean", health = "number", speed = "number", scale = "number",
  width = "number", height = "number", hostile = "boolean", attackDamage = "number", sight = "number", knockbackResistance = "number",
  potion = "string", projectile = "string", projectileDamage = "number", shootInterval = "number", shootRange = "number", explosion = "number",
  xp = "number", xpMax = "number", drops = "table", _drops = "string", _spawn = "string", _think = "boolean",
}
local create_entity = creator("new-entity", NEW_ENTITY_KEYS, "server.entities.create(\"monserveur:vache_doree\", { looks = \"minecraft:cow\", health = 30 })")
server.entities = {}
function server.entities.create(name, values)
  local rest = {}
  for key, value in pairs(type(values) == "table" and values or {}) do rest[key] = value end
  if type(values) ~= "table" and values ~= nil then rest = values end
  -- Butin : { ["objet"] = 2 }, { ["objet"] = { 1, 3 } } (de 1 à 3) ou { "objet" }
  if type(rest) == "table" and type(rest.drops) == "table" then
    local parts = {}
    for k, v in pairs(rest.drops) do
      local item, lo, hi
      if type(k) == "string" then item = k else item, v = v, 1 end
      if type(v) == "table" then lo, hi = v[1], v[2] or v[1] else lo, hi = v, v end
      if type(item) ~= "string" or type(lo) ~= "number" or type(hi) ~= "number" or lo < 0 or hi < lo or item:find("[=,%-]") then
        error("drops attend des objets et des quantités, par exemple { [\"minecraft:gold_ingot\"] = { 1, 3 } }", 2)
      end
      parts[#parts + 1] = item .. "=" .. math.floor(lo) .. "-" .. math.floor(hi)
    end
    table.sort(parts)
    rest.drops = nil
    rest._drops = table.concat(parts, ",")
  end
  create_entity(name, rest)
end
-- Faire apparaître une créature, du jeu ou créée par un plugin
-- Rend la créature : ses ordres (teleport, follow, rideOn, setRider, setPersistent, remove…)
-- sont utilisables tout de suite. Ses valeurs sont celles demandées ; pour sa vie ou sa
-- position réelles, passez par monde:getEntities() ou par un événement.
local spawn_ticket = 0
local spawned
function server.entities.spawn(name, x, y, z)
  if type(name) ~= "string" or type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then
    error("server.entities.spawn(nom, x, y, z)", 2)
  end
  spawn_ticket = spawn_ticket - 1
  modify("spawn-entity", name, string.format("%d", spawn_ticket), x .. "\t" .. y .. "\t" .. z)
  return spawned(spawn_ticket, name, x, y, z)
end
-- Tirer un projectile : une entité du jeu (« minecraft:arrow ») lancée d'un point dans une direction
function server.entities.shoot(name, x, y, z, dx, dy, dz, options)
  local usage = "server.entities.shoot(nom, x, y, z, dx, dy, dz, { speed = 1.6, damage = 3, gravity = 0.05, explosion = 0 })"
  for _, v in ipairs({ x, y, z, dx, dy, dz }) do
    if type(v) ~= "number" then error(usage, 2) end
  end
  if type(name) ~= "string" or (options ~= nil and type(options) ~= "table") then error(usage, 2) end
  options = options or {}
  local function num(key, default)
    local v = options[key]
    if v == nil then return default end
    if type(v) ~= "number" or v ~= v or v < 0 then error(key .. " attend un nombre positif", 3) end
    return v
  end
  for key in pairs(options) do
    if key ~= "speed" and key ~= "damage" and key ~= "gravity" and key ~= "explosion" then error("réglage inconnu « " .. tostring(key) .. " » ; " .. usage, 2) end
  end
  modify("shoot", name, "", table.concat({ x, y, z, dx, dy, dz, num("speed", 1.6), num("damage", 3), num("gravity", 0.05), num("explosion", 0) }, "\t"))
end
-- Créer un objet (voir docs/PLUGINS.md, « Créer des objets »)
local NEW_ITEM_KEYS = {
  name = "string", icon = "string", category = "string", group = "string", creative = "boolean", maxStack = "number", food = "number", saturation = "number", alwaysEdible = "boolean",
  leftover = "string", durability = "number", attackDamage = "number", handEquipped = "boolean", glint = "boolean",
  cooldown = "string", cooldownTime = "number", hold = "boolean", holdSpeed = "number", armor = "string", armorPoints = "number",
  tool = "string", tier = "string",
  offHand = "boolean", block = "string",
}
function server.items.create(name, values)
  local usage = "server.items.create(\"monserveur:rubis\", { name = \"Rubis\", icon = \"emerald\" })"
  if type(name) ~= "string" or (values ~= nil and type(values) ~= "table") then error(usage, 2) end
  if not name:match("^[a-z0-9_]+:[a-z0-9_]+$") then
    error("nom invalide « " .. name .. " » : minuscules, chiffres et _ autour de « : », par exemple monserveur:rubis", 2)
  end
  if name:match("^minecraft:") then
    error("l'espace de noms « minecraft » est réservé au jeu : pour changer un objet du jeu, utilisez server.items.modify", 2)
  end
  local lines = {}
  for key, value in pairs(values or {}) do
    local expected = NEW_ITEM_KEYS[key]
    if not expected then
      local known = {}
      for k in pairs(NEW_ITEM_KEYS) do known[#known + 1] = k end
      table.sort(known)
      error("réglage inconnu « " .. tostring(key) .. " » ; réglages possibles : " .. table.concat(known, ", "), 2)
    end
    if type(value) ~= expected then
      error(key .. " attend " .. expected .. ", reçu " .. type(value), 2)
    end
    lines[#lines + 1] = key .. "\t" .. tostring(value):gsub("[\t\r\n]", " ")
  end
  table.sort(lines)
  modify("new-item", name, "", table.concat(lines, "\n"))
end

-- Objet joueur. Il ne contient que le pseudo : chaque lecture interroge le serveur, donc
-- un objet gardé dans une variable reste juste, et `isOnline` dit si le joueur est là.
local pget, pset, pdo, kick = server._pget, server._pset, server._pdo, raw_kick
local Player = {}
Player.__index = Player
Player.__name = "Player"
Player.__tostring = function(p) return p.name end
Player.__concat = function(a, b) return tostring(a) .. tostring(b) end
Player.__eq = function(a, b) return a.name == b.name end

-- Lectures et écritures simples : chaque appel demande la valeur au serveur, ou lui
-- transmet la nouvelle (appliquée à la fin de l'appel du plugin).
function Player:getName() return self.name end
function Player:isOnline() return pget(self.name, "online") == true end
function Player:getDisplayName() return pget(self.name, "display") or self.name end
function Player:setDisplayName(text) pset(self.name, "display", tostring(text)) end
function Player:getNameTag() return pget(self.name, "tag") or self.name end
function Player:setNameTag(text) pset(self.name, "tag", tostring(text)) end
-- Propriété déclarée par server.playerProperties.define : le jeu la donne aux packs de
-- ressources (query.property), pour dessiner ce joueur autrement. Entier, ramené dans ses bornes.
function Player:setProperty(name, value)
  if type(name) ~= "string" or type(value) ~= "number" then
    error('joueur:setProperty("monplugin:nom", 2)', 2)
  end
  pset(self.name, "prop:" .. name:lower(), value)
end
-- Ligne sous le pseudo, vue par les autres (score, grade…) ; "" la retire
function Player:getScoreTag() return pget(self.name, "score_tag") or "" end
function Player:setScoreTag(text) pdo(self.name, "scoretag", tostring(text)) end
function Player:getHealth() return pget(self.name, "health") end
-- Effets : speed, slowness, haste, strength, regeneration, poison, night_vision…
function Player:addEffect(effect, seconds, level)
  if type(effect) ~= "string" or (seconds ~= nil and type(seconds) ~= "number") or (level ~= nil and type(level) ~= "number") then
    error("joueur:addEffect(effet, secondes, niveau) : par exemple joueur:addEffect(\"speed\", 30, 1)", 2)
  end
  pset(self.name, "effect", effect .. "\t" .. math.max(0, math.floor((level or 1) - 1)) .. "\t" .. math.max(0, seconds or 30))
end
function Player:removeEffect(effect)
  if type(effect) ~= "string" then error("joueur:removeEffect(effet)", 2) end
  pset(self.name, "effect", effect .. "\t0\t0")
end
function Player:clearEffects() pset(self.name, "effect", "clear\t0\t0") end
function Player:setHealth(value) pset(self.name, "health", value) end
-- Blesse le joueur comme le ferait un coup : l'armure, les effets et les écouteurs comptent.
function Player:damage(amount)
  if type(amount) ~= "number" or amount <= 0 then error("joueur:damage(dégâts) : un nombre positif attendu", 2) end
  pset(self.name, "damage", amount)
end
function Player:getMaxHealth() return pget(self.name, "max_health") end
-- Cœurs jaunes de l'effet absorption (4 points par niveau), usés par les coups avant la vie
function Player:getAbsorption() return pget(self.name, "absorption") end
function Player:setMaxHealth(value) pset(self.name, "max_health", value) end
function Player:getFood() return pget(self.name, "food") end
function Player:setFood(value) pset(self.name, "food", value) end
function Player:getXpLevel() return pget(self.name, "xp_level") end
function Player:setXpLevel(value) pset(self.name, "xp_level", value) end
function Player:getXpProgress() return pget(self.name, "xp_progress") end
function Player:setXpProgress(value) pset(self.name, "xp_progress", value) end
-- Position des pieds ; `teleport` attend elle aussi les pieds.
function Player:getPosition() return pget(self.name, "pos") end
-- joueur:teleport(x, y, z) ; avec lacet et tangage, il regarde aussi dans cette direction
function Player:teleport(x, y, z, yaw, pitch) pdo(self.name, "teleport", x, y, z, yaw, pitch) end
-- Donne un élan au joueur (blocs par tick, comme le jeu ; vers le haut : y > 0) : tremplins,
-- boules de feu de BedWars, recul sur mesure
function Player:setMotion(x, y, z)
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then
    error("joueur:setMotion(x, y, z) : trois nombres attendus", 2)
  end
  pdo(self.name, "motion", "", x, y, z)
end
-- Le pousse dans la direction de son regard (force en blocs par tick, hauteur en plus)
function Player:launch(force, height)
  local yaw, pitch = math.rad(self:getYaw()), math.rad(self:getPitch())
  local f = tonumber(force) or 1
  self:setMotion(-math.sin(yaw) * math.cos(pitch) * f, -math.sin(pitch) * f + (tonumber(height) or 0), math.cos(yaw) * math.cos(pitch) * f)
end
-- Date de première connexion, en secondes comme server.time().
function Player:getFirstPlayed() return pget(self.name, "first_played") end
-- Actions sur le joueur, exécutées par le serveur quand l'appel du plugin se termine.
function Player:sendMessage(text) pdo(self.name, "message", tostring(text)) end
function Player:kick(reason) kick(self.name, reason) end
-- Bannit le joueur (durée en secondes, rien : définitif) ; il est expulsé aussitôt
function Player:ban(reason, seconds) server.bans.add(self.name, reason, seconds) end
function Player:save() pdo(self.name, "save") end
-- Nom et description d'un objet donné : « objet<TAB>nom<TAB>lignes » (lignes séparées par 0x1F)
local function labelled(item, options, usage)
  if options == nil then return item end
  if type(options) ~= "table" then
    error(usage .. " : les options sont une table, par exemple { name = \"Épée\", lore = { \"Ligne 1\" } }", 3)
  end
  local clean = function(t) return (tostring(t):gsub("[%c]", " ")) end
  local lore = {}
  for _, line in ipairs(type(options.lore) == "table" and options.lore or (options.lore ~= nil and { options.lore } or {})) do
    lore[#lore + 1] = clean(line)
  end
  -- Enchantements : { sharpness = 3, unbreaking = 1 } (noms du jeu, niveau de 1 à 31)
  local enchants = {}
  if options.enchants ~= nil then
    if type(options.enchants) ~= "table" then error(usage .. " : enchants est une table, par exemple { sharpness = 3 }", 3) end
    for name, level in pairs(options.enchants) do
      if type(name) == "string" and name:match("^[%l_]+$") then
        enchants[#enchants + 1] = name .. "=" .. math.max(1, math.min(31, math.floor(tonumber(level) or 1)))
      end
    end
    table.sort(enchants)
  end
  return item .. "\t" .. (options.name ~= nil and clean(options.name) or "") .. "\t" .. table.concat(lore, "\31") .. "\t" .. table.concat(enchants, ",")
end
-- Donne des objets : joueur:give("minecraft:diamond", 3) ; avec un nom et une description :
-- joueur:give("minecraft:diamond_sword", 1, { name = "§bLame", lore = { "Ligne 1", "Ligne 2" } })
function Player:give(item, count, options) pdo(self.name, "give", labelled(tostring(item), options, "joueur:give(objet, quantité, options)"), count or 1) end
-- Lance la recharge d'une catégorie d'objets chez ce joueur : le voile qui se retire sur
-- l'icône, comme pour une perle de l'Ender (objets créés avec { cooldown = "categorie" }, ou
-- catégories du jeu : "ender_pearl", "goat_horn", "wind_charge"…). Affichage seulement :
-- c'est au plugin de refuser l'usage pendant la recharge.
function Player:startCooldown(category, seconds)
  if type(category) ~= "string" or not category:match("^[%l%d_]+$") then
    error("joueur:startCooldown(catégorie, secondes) : la catégorie est un nom en minuscules, par exemple \"monserveur_dash\"", 2)
  end
  pdo(self.name, "cooldown", category, math.max(0, math.floor((tonumber(seconds) or 0) * 20 + 0.5)))
end
-- Remplace l'objet tenu : joueur:setItemInHand("minecraft:tnt", 16) ; sans objet, main vide ;
-- mêmes options que give
function Player:setItemInHand(item, count, options) pdo(self.name, "hand", labelled(item and tostring(item) or "", options, "joueur:setItemInHand(objet, quantité, options)"), count or 1) end
-- Options d'une particule : ses variables Molang (variable.<nom> dans le fichier de la
-- particule) et ce qu'elle suit. Rend (JSON des variables, joueur suivi, créature suivie).
--   { color = "#ff4040", size = 0.3, speed = { 0, 1, 0 }, follow = joueur }
-- Un nombre : float ; « #rrggbb » ou « #rrggbbaa », ou { r = 1, g = 0, b = 0, a = 1 } :
-- couleur (.r .g .b .a de 0 à 1) ; { x, y, z } ou { x = …, y = …, z = … } : vecteur.
local function particle_options(options, usage)
  if options == nil then return "", "", 0 end
  if type(options) ~= "table" then error(usage .. " : options en table", 3) end
  local f = function(v) return string.format("%.6g", tonumber(v) or 0) end
  local member = function(pairs_)
    local parts = {}
    for _, kv in ipairs(pairs_) do
      parts[#parts + 1] = '{"name":".' .. kv[1] .. '","value":{"type":"float","value":' .. f(kv[2]) .. '}}'
    end
    return '{"type":"member_array","value":[' .. table.concat(parts, ",") .. ']}'
  end
  local vars, follow_player, follow_creature, count = {}, "", 0, 0
  for key, v in pairs(options) do
    if key == "follow" then
      if type(v) == "table" and getmetatable(v) == Player then follow_player = v.name
      elseif type(v) == "table" and tonumber(v.id) then follow_creature = tonumber(v.id)
      elseif v ~= nil then error(usage .. " : follow attend un joueur ou une créature", 3) end
    else
      if type(key) ~= "string" or not key:match("^[%a_][%w_]*$") or #key > 32 then error(usage .. " : nom de variable invalide : " .. tostring(key), 3) end
      count = count + 1
      if count > 16 then error(usage .. " : 16 variables au plus", 3) end
      local value
      if type(v) == "number" then
        value = '{"type":"float","value":' .. f(v) .. '}'
      elseif type(v) == "string" and v:match("^#%x%x%x%x%x%x$") or type(v) == "string" and v:match("^#%x%x%x%x%x%x%x%x$") then
        local c = function(i) return tonumber(v:sub(i, i + 1), 16) / 255 end
        value = member({ { "r", c(2) }, { "g", c(4) }, { "b", c(6) }, { "a", #v == 9 and c(8) or 1 } })
      elseif type(v) == "table" and v.r ~= nil then
        value = member({ { "r", v.r }, { "g", v.g }, { "b", v.b }, { "a", v.a == nil and 1 or v.a } })
      elseif type(v) == "table" and (v.x ~= nil or v[1] ~= nil) then
        value = member({ { "x", v.x or v[1] }, { "y", v.y or v[2] }, { "z", v.z or v[3] } })
      else
        error(usage .. " : valeur de « " .. key .. " » : nombre, couleur « #rrggbb » ou vecteur { x, y, z }", 3)
      end
      vars[#vars + 1] = '{"name":"variable.' .. key .. '","value":' .. value .. '}'
    end
  end
  return (#vars > 0 and "[" .. table.concat(vars, ",") .. "]" or ""), follow_player, follow_creature
end
-- Particule visible de ce joueur seulement : joueur:spawnParticle("minecraft:heart_particle") à
-- ses pieds, ou à l'endroit donné. Les noms sont ceux des packs de ressources. `options` :
-- variables Molang et `follow` (voir particle_options).
function Player:spawnParticle(name, x, y, z, options)
  local usage = "joueur:spawnParticle(nom, x, y, z, options)"
  if type(name) ~= "string" or name == "" or name:find("[\t%c]") then error(usage, 2) end
  if type(x) == "table" and y == nil then options, x = x, nil end
  if x == nil then
    local px, py, pz = self:getPosition()
    x, y, z = px, py, pz
  end
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then error(usage, 2) end
  local vars, follow_player, follow_creature = particle_options(options, usage)
  if vars == "" and follow_player == "" and follow_creature == 0 then
    return pdo(self.name, "particle", name, x, y, z)
  end
  pdo(self.name, "particle", name .. "\t" .. vars .. "\t" .. follow_player, x, y, z, follow_creature)
end
-- Son entendu de ce joueur seulement : joueur:playSound("random.orb"), avec au besoin le volume
-- (1), la hauteur (1) et l'endroit (là où il est). Les noms sont ceux des packs de ressources.
function Player:playSound(name, volume, pitch, x, y, z)
  if type(name) ~= "string" or name == "" then error("joueur:playSound(nom, volume, hauteur, x, y, z)", 2) end
  volume, pitch = tonumber(volume) or 1, tonumber(pitch) or 1
  if type(x) == "number" and type(y) == "number" and type(z) == "number" then
    pdo(self.name, "sound", name, volume, pitch, x, y, z)
  else
    pdo(self.name, "sound", name, volume, pitch)
  end
end
-- Coupe un son chez ce joueur : joueur:stopSound("record.cat") ; sans nom, tous ses sons et sa musique
function Player:stopSound(name)
  if name ~= nil and type(name) ~= "string" then error("joueur:stopSound(nom)", 2) end
  pdo(self.name, "stopsound", name or "")
end
-- Titre au milieu de l'écran : joueur:sendTitle("Bienvenue", "sur le serveur"), et au besoin les
-- durées en secondes : { fadeIn = 0.5, stay = 3.5, fadeOut = 1 }
function Player:sendTitle(title, subtitle, times)
  if type(title) ~= "string" then error("joueur:sendTitle(titre, sous-titre, durées)", 2) end
  times = type(times) == "table" and times or {}
  local ticks = function(v, default) return math.floor((tonumber(v) or default) * 20 + 0.5) end
  local text = (title:gsub("[\t\r\n]", " ")) .. "\t" .. (tostring(subtitle or ""):gsub("[\t\r\n]", " "))
  pdo(self.name, "title", text, ticks(times.fadeIn, 0.5), ticks(times.stay, 3.5), ticks(times.fadeOut, 1))
end
-- Texte au-dessus de la barre d'objets : joueur:sendActionBar("+5 pièces")
function Player:sendActionBar(text) pdo(self.name, "actionbar", (tostring(text):gsub("[\t\r\n]", " "))) end
-- Astuce au-dessus de la barre d'objets (TextPacket « tip ») : joueur:sendTip("+5 pièces").
-- Elle ne remplace ni le titre ni la barre d'action ; un pack de ressources peut la redessiner
-- (binding #tip_text du HUD).
-- Heure du jour vue par ce joueur seul (0 à 24000 : 1000 matin, 6000 midi, 13000 soir, 18000 minuit) ;
-- joueur:setTime(nil) lui rend l'heure du monde. Les autres joueurs n'en voient rien.
function Player:setTime(ticks)
  local t = tonumber(ticks)
  pdo(self.name, "time", t and tostring(math.floor(math.max(0, t))) or "")
end
function Player:sendTip(text) pdo(self.name, "tip", (tostring(text):gsub("[\t\r\n]", " "))) end
-- Efface le titre affiché
function Player:clearTitle() pdo(self.name, "cleartitle", "") end
-- Armure portée : joueur:getArmor() rend { helmet = "minecraft:iron_helmet", chestplate = "", … }
-- (texte vide : rien dans la case)
local armor_slots = { helmet = 0, chestplate = 1, leggings = 2, boots = 3 }
function Player:getArmor()
  local raw = pget(self.name, "armor") or "\n\n\n"
  local parts = {}
  for piece in (raw .. "\n"):gmatch("(.-)\n") do parts[#parts + 1] = piece end
  return { helmet = parts[1] or "", chestplate = parts[2] or "", leggings = parts[3] or "", boots = parts[4] or "" }
end
-- Pose une pièce d'armure : joueur:setArmor("helmet", "minecraft:golden_helmet", { name = "§6Couronne" }) ;
-- sans objet, la case se vide. Cases : helmet, chestplate, leggings, boots. Ce qui s'y trouvait
-- est remplacé.
function Player:setArmor(slot, item, options)
  local index = armor_slots[tostring(slot)]
  if not index then error("joueur:setArmor(\"helmet\" | \"chestplate\" | \"leggings\" | \"boots\", objet, options)", 2) end
  pdo(self.name, "armor", labelled(item and tostring(item) or "", options, "joueur:setArmor(case, objet, options)"), index)
end
-- Taille du joueur à l'écran : joueur:setScale(0.5) le rend deux fois plus petit, 1 le remet
-- à sa taille (de 0,1 à 10). Sa zone de coups suit sa taille ; sa portée ne change pas.
function Player:setScale(scale)
  if type(scale) ~= "number" or scale <= 0 then error("joueur:setScale(nombre positif)", 2) end
  pdo(self.name, "scale", "", scale)
end
-- Tableau sur le côté de l'écran : joueur:setSidebar("§6Mon serveur", { "Pièces : 12", "Rang : VIP" })
-- (15 lignes au plus, toutes différentes) ; joueur:clearSidebar() le retire.
function Player:setSidebar(title, lines)
  if type(title) ~= "string" or type(lines) ~= "table" then error("joueur:setSidebar(titre, lignes)", 2) end
  local clean = function(t) return (tostring(t):gsub("[%c]", " ")) end
  local parts = { clean(title) }
  for i = 1, math.min(#lines, 15) do parts[#parts + 1] = clean(lines[i]) end
  pdo(self.name, "sidebar", table.concat(parts, "\t"))
end
function Player:clearSidebar() pdo(self.name, "clearsidebar", "") end
-- Barre en haut de l'écran : joueur:setBossBar("§dÉvénement", 0.75, "purple") — remplissage de
-- 0 à 1, couleur parmi pink, blue, red, green, yellow, purple, white. joueur:clearBossBar() la retire.
local boss_colors = { pink = 0, blue = 1, red = 2, green = 3, yellow = 4, purple = 5, white = 6 }
function Player:setBossBar(title, progress, color)
  if type(title) ~= "string" then error("joueur:setBossBar(titre, remplissage, couleur)", 2) end
  local c = boss_colors[tostring(color or "purple")]
  if not c then error("joueur:setBossBar : couleur parmi pink, blue, red, green, yellow, purple, white", 2) end
  pdo(self.name, "bossbar", (title:gsub("[%c]", " ")), tonumber(progress) or 1, c)
end
function Player:clearBossBar() pdo(self.name, "clearbossbar", "") end
-- Apparence. Les fichiers sont dans resources/ du plugin :
--   joueur:setSkin("roi")              resources/skins/roi.png (64 × 32, 64 × 64 ou 128 × 128)
--   joueur:setSkin("roi", { slim = true })   bras fins
--   une forme resources/skins/roi.geo.json à côté de l'image donne un personnage sur mesure
--   joueur:setCape("rouge")            resources/capes/rouge.png (64 × 32)
--   joueur:resetSkin()                 rend au joueur le skin et la cape de son jeu
local function look_file(folder, name, usage)
  if type(name) ~= "string" or not name:match("^[%w_%-]+$") or #name > 64 then
    error(usage .. " : nom fait de lettres, chiffres, _ et - (le fichier, sans .png)", 3)
  end
  return res .. "/" .. folder .. "/" .. name
end
-- Skin dessiné par le plugin, sans fichier : joueur:setSkin({ width = 64, height = 64, data = points }),
-- où data a la forme de celle de joueur:getSkin() (4 octets RGBA par point, ligne par ligne).
function Player:setSkin(name, options)
  if options ~= nil and type(options) ~= "table" then error("joueur:setSkin(nom, { slim = true })", 2) end
  if type(name) == "table" then
    local w, h, data = name.width, name.height, name.data
    if not ((w == 64 and (h == 32 or h == 64)) or (w == 128 and h == 128)) then
      error("joueur:setSkin(image) : width et height de 64 × 32, 64 × 64 ou 128 × 128", 2)
    end
    if type(data) ~= "string" or #data ~= w * h * 4 then
      error("joueur:setSkin(image) : data de width × height × 4 octets attendu", 2)
    end
    return pdo(self.name, "skinimage", data, w, h, (options and options.slim) and 1 or 0)
  end
  pdo(self.name, "skin", look_file("skins", name, "joueur:setSkin(nom)"), (options and options.slim) and 1 or 0)
end
function Player:setCape(name) pdo(self.name, "cape", look_file("capes", name, "joueur:setCape(nom)")) end
function Player:resetSkin() pdo(self.name, "resetskin", "") end
-- Pièces ajoutées au skin du joueur, sans le remplacer : chapeau, ailes, queue…
--   joueur:addSkinPart("ailes")      resources/parts/ailes.png et ailes.geo.json
--   joueur:removeSkinPart("ailes")   joueur:clearSkinParts()
-- Dans la forme de la pièce, chaque os s'accroche à un os du personnage par son champ
-- « parent » : head, body, leftArm, rightArm, leftLeg, rightLeg. Huit pièces au plus.
-- Le skin doit être un skin ordinaire de 64 × 64 : joueur:canWearSkinParts() le dit (faux
-- pour un skin du créateur de personnage ou de la boutique ; donnez-lui d'abord un skin
-- avec joueur:setSkin).
function Player:addSkinPart(name) pdo(self.name, "part", look_file("parts", name, "joueur:addSkinPart(nom)")) end
function Player:removeSkinPart(name) pdo(self.name, "unpart", look_file("parts", name, "joueur:removeSkinPart(nom)")) end
function Player:clearSkinParts() pdo(self.name, "noparts", "") end
function Player:canWearSkinParts() return pget(self.name, "parts_ok") == true end
-- Identifiant Xbox du joueur : il ne change pas quand le joueur change de pseudo. Texte vide
-- si le compte n'est pas vérifié (serveur sans authentification, joueur simulé).
function Player:getXuid() return pget(self.name, "xuid") or "" end
-- Ping du joueur en millisecondes : aller-retour entre le serveur et son jeu (par le proxy
-- s'il y en a un), lissé, mesuré toutes les 2 secondes. nil tant que la première mesure
-- n'est pas revenue.
function Player:getPing()
  local ms = pget(self.name, "ping")
  return ms
end
-- Skin annoncé par le jeu du joueur à sa connexion (pas celui qu'un plugin lui a donné) :
-- { id, width, height, data = points de l'image, 4 octets RGBA par point, ligne par ligne,
-- persona = skin de personnage créé dans le jeu }. nil s'il n'en a pas annoncé.
function Player:getSkin() return pget(self.name, "skin") end
-- Cacher un joueur à celui-ci (Hide and Seek, spectateurs), le lui remontrer
local function pname(p, usage)
  if type(p) == "table" and p.name then return p.name end
  if type(p) == "string" and p ~= "" then return p end
  error(usage .. " : un joueur ou un pseudo attendu", 3)
end
function Player:hidePlayer(other) pdo(self.name, "hide", pname(other, "joueur:hidePlayer(autre)")) end
function Player:showPlayer(other) pdo(self.name, "show", pname(other, "joueur:showPlayer(autre)")) end
-- Ce joueur voit-il l'autre (ni caché à lui, ni caché à tous) ?
function Player:canSee(other)
  local name = s_lower(pname(other, "joueur:canSee(autre)"))
  if server.getPlayer(name) and server.getPlayer(name):isVanished() then return false end
  for hidden in s_gmatch(pget(self.name, "hidden") or "", "[^\n]+") do
    if hidden == name then return false end
  end
  return true
end
-- Envoie le joueur sur un autre serveur du réseau (ses données sont enregistrées avant)
function Player:transfer(address, port)
  if type(address) ~= "string" or address == "" then error("joueur:transfer(adresse, port) : adresse attendue", 2) end
  pdo(self.name, "transfer", address, tonumber(port) or 19132)
end
-- Caché à tous les autres joueurs (il voit toujours les autres)
function Player:setVanished(on) pdo(self.name, "vanish", on and "true" or "false") end
function Player:isVanished() return pget(self.name, "vanished") == true end
-- Immobilisé : son jeu ne le laisse plus avancer ni sauter (il tourne encore la tête), sans
-- icône ni effet visible. joueur:setImmobile(false) le libère.
function Player:setImmobile(on) pdo(self.name, "immobile", on and "true" or "false") end
function Player:isImmobile() return pget(self.name, "immobile") == true end
-- Commandes du jeu bloquées ou rendues une à une, comme /inputpermission du jeu : nom de la
-- commande et son bit dans le paquet UpdateClientInputLocks.
do -- (bloc : le préambule approche des 200 variables locales permises par Lua)
local INPUTS = {
  camera = 2, movement = 4, lateral_movement = 16, sneak = 32, jump = 64, mount = 128,
  dismount = 256, move_forward = 512, move_backward = 1024, move_left = 2048, move_right = 4096,
}
local function input_bit(category, usage)
  local bit = type(category) == "string" and INPUTS[category]
  if not bit then
    error("joueur:" .. usage .. " : commande attendue (camera, movement, lateral_movement, sneak, "
      .. "jump, mount, dismount, move_forward, move_backward, move_left ou move_right)", 3)
  end
  return bit
end
-- joueur:setInputPermission("camera", false) : il ne tourne plus la tête, jusqu'à true.
function Player:setInputPermission(category, allowed)
  local bit = input_bit(category, "setInputPermission(commande, true ou false)")
  if type(allowed) ~= "boolean" then
    error("joueur:setInputPermission(commande, true ou false)", 2)
  end
  pdo(self.name, "inputlock", allowed and "false" or "true", bit)
end
function Player:hasInputPermission(category)
  local bit = input_bit(category, "hasInputPermission(commande)")
  return math.floor((pget(self.name, "input_locks") or 0) / bit) % 2 == 0
end
end
-- Couché comme à la nage, même hors de l'eau (joueur à terre, rampe) : joueur:setSwimPose(true),
-- vu par lui et par les autres. setSwimPose(false) le relève. Ne survit pas à une déconnexion.
function Player:setSwimPose(on)
  if type(on) ~= "boolean" then error("joueur:setSwimPose(true ou false)", 2) end
  pdo(self.name, "swimpose", on and "true" or "false")
end
-- Adresse IP de sa connexion
function Player:getAddress() return pget(self.name, "address") or "" end
Player.getIp = Player.getAddress
-- En selle sur une créature, ou dans un bateau
function Player:isRiding() return pget(self.name, "riding") == true end
-- En vol (créatif ou spectateur), et les pieds sur un bloc
function Player:isFlying() return pget(self.name, "flying") == true end
-- Vol permis en survie ou en aventure (lobby, VIP) : joueur:setAllowFlight(true). Le joueur
-- s'envole d'un double saut, sans dégâts de chute en vol. setAllowFlight(false) le fait
-- redescendre.
function Player:setAllowFlight(allow)
  if type(allow) ~= "boolean" then error("joueur:setAllowFlight(true ou false)", 2) end
  pset(self.name, "allow_flight", allow)
end
function Player:getAllowFlight() return pget(self.name, "allow_flight") == true end
-- Pose depuis la seconde main (rush) : avec un objet qui ne se pose pas en main (épée, main
-- vide…), un clic droit sur un bloc pose le bloc de la seconde main. Éteinte par défaut.
function Player:setOffhandPlacing(allow)
  if type(allow) ~= "boolean" then error("joueur:setOffhandPlacing(true ou false)", 2) end
  pset(self.name, "offhand_placing", allow)
end
function Player:getOffhandPlacing() return pget(self.name, "offhand_placing") == true end
function Player:isOnGround() return pget(self.name, "on_ground") == true end
-- Regard et objet tenu
function Player:getYaw() return pget(self.name, "yaw") or 0 end
-- Angle vertical du regard : négatif vers le haut, positif vers le bas.
function Player:getPitch() return pget(self.name, "pitch") or 0 end
-- Nom de l'objet tenu en main (texte vide si la main est vide).
function Player:getItemInHand() return pget(self.name, "held") or "" end
-- Nom propre à l'objet tenu (renommé à l'enclume, ou donné par un plugin) ; texte vide s'il
-- n'en a pas. Sert à reconnaître un objet spécial : joueur:getItemInHandName() == "§bBaguette"
function Player:getItemInHandName() return pget(self.name, "held_name") or "" end
-- Lignes de description de l'objet tenu (table, vide s'il n'en a pas).
function Player:getItemInHandLore()
  local lines = {}
  for line in (pget(self.name, "held_lore") or ""):gmatch("[^\n]+") do lines[#lines + 1] = line end
  return lines
end
-- Mode de jeu : 0 survie, 1 créatif, 2 aventure, 3 spectateur (numéros de PocketMine)
function Player:getGamemode() return pget(self.name, "gamemode") or 0 end
-- Le changement passe par PlayerGameModeChangeEvent, qu'un plugin peut annuler.
function Player:setGamemode(mode) pset(self.name, "gamemode", mode) end
-- Le monde où se trouve le joueur, et le passage dans un autre monde ouvert (à son point d'apparition)
function Player:getWorld() return pget(self.name, "world") end
function Player:setWorld(world) pset(self.name, "world", tostring(world)) end
-- Direction du regard, en décalage de blocs : (dx, dy, dz) parmi les six directions
function Player:getDirection()
  local pitch, yaw = self:getPitch(), self:getYaw() % 360
  if pitch <= -60 then return 0, 1, 0 end
  if pitch >= 60 then return 0, -1, 0 end
  if yaw >= 315 or yaw < 45 then return 0, 0, 1 end
  if yaw < 135 then return -1, 0, 0 end
  if yaw < 225 then return 0, 0, -1 end
  return 1, 0, 0
end
-- Édition du monde en volume (voir le plugin EasyEdit) : le serveur exécute l'opération et
-- répond lui-même au joueur
-- Permissions : réglage propre au joueur, sinon règle par défaut déclarée dans plugin.yml
function Player:isOp() return pget(self.name, "op") == true end
-- Permissions : réglage propre au joueur, sinon la règle par défaut de plugin.yml.
function Player:setOp(value) pset(self.name, "op", value == true) end
function Player:hasPermission(node) return pget(self.name, "perm", tostring(node)) == true end
-- `nil` efface le réglage propre au joueur (la règle par défaut s'applique de nouveau).
function Player:setPermission(node, value)
  if value ~= nil then value = (value == true) end
  pset(self.name, "perm:" .. tostring(node):lower(), value)
end

-- Groupes de permissions du joueur. En jeu, ceux que le serveur lui reconnaît : un membre lié
-- à son compte Xbox le reste sous un nouveau pseudo, et celui qui prend son ancien pseudo n'en
-- est pas.
do
  local by_name = server.permissions.groupsOf
  function server.permissions.groupsOf(player)
    local n = type(player) == "table" and player.name or player
    local g = type(n) == "string" and pget(n, "groups")
    if type(g) ~= "string" then return by_name(player) end
    local out = {}
    for name in g:gmatch("[^\n]+") do out[#out + 1] = name end
    return out
  end
end
function Player:getGroups() return server.permissions.groupsOf(self.name) end
function Player:inGroup(name)
  name = tostring(name):lower()
  for _, g in ipairs(server.permissions.groupsOf(self.name)) do
    if g == name then return true end
  end
  return false
end
function Player:addGroup(name) server.permissions.addMember(name, self.name) end
function Player:removeGroup(name) server.permissions.removeMember(name, self.name) end

-- Objet joueur : il ne garde que le pseudo, tout le reste est lu au moment voulu.
local function wrap(name)
  return setmetatable({ name = name }, Player)
end
server._wrap(wrap)
server._wrap, server._pget, server._pset, server._pdo = nil, nil, nil, nil

-- Joueur en jeu portant ce pseudo, ou nil
function server.getPlayer(name)
  name = tostring(name)
  if pget(name, "online") then return wrap(name) end
  return nil
end
-- Tous les joueurs acceptés au login, y compris ceux qui n'ont pas fini d'apparaître.
function server.getOnlinePlayers()
  local list = {}
  for i, name in ipairs(raw_players()) do list[i] = wrap(name) end
  return list
end

-- ---------------------------------------------------------------------------------------
-- Outils simples, pour écrire un plugin sans connaître la programmation : messages à tous,
-- couleurs, minuteries en secondes (qu'on peut arrêter), données enregistrées, config.yml.
-- ---------------------------------------------------------------------------------------

-- Joueur en jeu, sans tenir compte des majuscules (« steve » trouve « Steve »)
function server.getPlayer(name)
  name = tostring(name)
  if pget(name, "online") then return wrap(name) end
  local lower = name:lower()
  for _, n in ipairs(raw_players()) do
    if n:lower() == lower then return wrap(n) end
  end
  return nil
end

-- Message à tous les joueurs en jeu
function server.broadcast(text)
  text = tostring(text)
  for _, p in ipairs(server.getOnlinePlayers()) do p:sendMessage(text) end
end

-- Couleurs et styles du chat, comme TextFormat dans PocketMine : TextFormat.GREEN .. "Salut"
TextFormat = {
  BLACK = "§0", DARK_BLUE = "§1", DARK_GREEN = "§2", DARK_AQUA = "§3", DARK_RED = "§4", DARK_PURPLE = "§5",
  GOLD = "§6", GRAY = "§7", DARK_GRAY = "§8", BLUE = "§9", GREEN = "§a", AQUA = "§b", RED = "§c",
  LIGHT_PURPLE = "§d", YELLOW = "§e", WHITE = "§f", MINECOIN_GOLD = "§g",
  -- Couleurs des matériaux, propres à Bedrock
  MATERIAL_QUARTZ = "§h", MATERIAL_IRON = "§i", MATERIAL_NETHERITE = "§j", MATERIAL_REDSTONE = "§m",
  MATERIAL_COPPER = "§n", MATERIAL_GOLD = "§p", MATERIAL_EMERALD = "§q", MATERIAL_DIAMOND = "§s",
  MATERIAL_LAPIS = "§t", MATERIAL_AMETHYST = "§u", MATERIAL_RESIN = "§v",
  OBFUSCATED = "§k", BOLD = "§l", ITALIC = "§o", RESET = "§r",
}

-- Données enregistrées : n'importe quelle table (nombres, textes, vrai/faux, tables),
-- gardée dans plugins/<plugin>/<nom>.data et retrouvée après un redémarrage.
--   local points = server.loadData("points", {})
--   points["Steve"] = (points["Steve"] or 0) + 1
--   server.saveData("points", points)
local function serialize(v, indent, depth)
  depth = depth + 1
  if depth > 32 then error("server.saveData : données trop imbriquées", 4) end
  local t = type(v)
  if t == "string" then return string.format("%q", v) end
  if t == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return "0" end
    if math.type(v) == "integer" then return tostring(v) end
    return string.format("%.17g", v)
  end
  if t == "boolean" then return tostring(v) end
  if t == "table" then
    local keys = {}
    for k in pairs(v) do
      if type(k) == "string" or type(k) == "number" then keys[#keys + 1] = k end
    end
    table.sort(keys, function(a, b)
      if type(a) == type(b) then return a < b end
      return type(a) == "number"
    end)
    local inner = indent .. "  "
    local parts = {}
    for _, k in ipairs(keys) do
      local x = v[k]
      local tx = type(x)
      if tx == "string" or tx == "number" or tx == "boolean" or tx == "table" then
        local key = type(k) == "string" and k:match("^[%a_][%w_]*$") and k or ("[" .. serialize(k, inner, depth) .. "]")
        parts[#parts + 1] = inner .. key .. " = " .. serialize(x, inner, depth)
      end
    end
    if #parts == 0 then return "{}" end
    return "{\n" .. table.concat(parts, ",\n") .. "\n" .. indent .. "}"
  end
  return "nil"
end

-- Nom de fichier des données : <nom>.data, nom limité aux lettres, chiffres, _ et -.
local function data_file(name, what)
  name = tostring(name or "")
  if not name:match("^[%w_%-]+$") then
    error(what .. " : nom invalide « " .. name .. " » (lettres, chiffres, _ et - seulement)", 3)
  end
  return name .. ".data"
end

-- Base de données SQLite : un fichier plugin_data/<plugin>/<nom>.db
--   local db = server.database.sqlite("joueurs")
--   db:execute("CREATE TABLE IF NOT EXISTS argent (pseudo TEXT PRIMARY KEY, solde INTEGER)")
--   db:execute("INSERT OR REPLACE INTO argent VALUES (?, ?)", "Steve", 120)
--   for _, ligne in ipairs(db:query("SELECT pseudo, solde FROM argent ORDER BY solde DESC LIMIT ?", 10)) do
--     print(ligne.pseudo, ligne.solde)
--   end
-- Les valeurs passent toujours par des « ? », jamais collées dans le texte de la requête.
-- Une erreur SQL arrête l'appel (elle s'attrape avec pcall).
local sql_open, sql_run, sql_close, mysql_open = server._sqlopen, server._sqlrun, server._sqlclose, server._mysqlopen
local db_submit, db_take = server._dbsubmit, server._dbtake
server._sqlopen, server._sqlrun, server._sqlclose, server._mysqlopen, server._dbsubmit, server._dbtake = nil, nil, nil, nil, nil, nil
-- Requêtes sans attente. Chaque écouteur, commande ou minuterie du plugin tourne dans sa
-- propre coroutine (voir la fin de ce préambule). Une requête à MySQL ou à MongoDB y part
-- vers le fil de la connexion, et la coroutine se met en pause : le plugin continue de
-- traiter les autres événements, puis la coroutine reprend, à la ligne suivante, quand la
-- réponse est là. Le code s'écrit donc comme s'il attendait, sans rien bloquer.
-- Hors de ces coroutines (au chargement du plugin, ou dans une coroutine du plugin lui-même),
-- la requête attend sa réponse sur place.
local co_running, co_yield, co_yieldable = coroutine.running, coroutine.yield, coroutine.isyieldable
local own_coroutines = setmetatable({}, { __mode = "k" })
local db_waiters = {}
local function pausable()
  local co = co_running()
  return own_coroutines[co] and co_yieldable() and co or nil
end
-- Reprend une coroutine en pause ; son erreur éventuelle est journalisée (définie à la fin)
local wake
local function db_exchange(db, a, b)
  local co = pausable()
  if co then
    local ticket = db_submit(db.handle, a, b)
    local kind = s_sub(ticket, 1, 1)
    if kind == "T" then
      db_waiters[ticket] = co
      return co_yield()
    elseif kind == "E" then
      return ticket
    end
  end
  return sql_run(db.handle, a, b)
end
-- Requêtes HTTP (voir docs/PLUGINS.md, « Requêtes HTTP »). Comme une requête MySQL, elle
-- part sur un autre fil et la coroutine de l'écouteur se met en pause jusqu'à la réponse :
--   local r = server.http.get("https://exemple.fr/api")
--   if r.ok then local data = r:json() end
-- Avec une fonction en dernier argument, l'appel rend la main tout de suite et la fonction
-- reçoit la réponse plus tard (utile hors d'un écouteur, au chargement par exemple).
local http_submit, json_decode, s_upper = server._http, server._jsondecode, string.upper
server._http, server._jsondecode = nil, nil
local real_co_create = coroutine.create
local Response = {}
Response.__index = Response
Response.__name = "HttpResponse"
function Response:json()
  local v, why = json_decode(self.body or "")
  if v == nil and why then error("réponse JSON illisible : " .. tostring(why), 2) end
  return v
end
local function http_answer(r)
  if s_sub(r, 1, 1) ~= "R" then
    return setmetatable({ ok = false, status = 0, body = "", contentType = "", error = s_sub(r, 2) }, Response)
  end
  local status, kind, at = s_unpack("<I2s4", r, 2)
  local body = s_unpack("<s4", r, at)
  return setmetatable({ ok = status >= 200 and status < 300, status = status, body = body, contentType = kind }, Response)
end
local function http_wait(method, url, headers, body, timeout)
  local co = pausable()
  if not co then
    error("server.http : appelez-le dans un écouteur, une commande ou une tâche planifiée, ou donnez une fonction qui recevra la réponse", 4)
  end
  local ticket = http_submit(method, url, headers, body, timeout)
  if s_sub(ticket, 1, 1) ~= "T" then
    return http_answer(ticket)
  end
  db_waiters[ticket] = co
  return http_answer(co_yield())
end
local function http_call(level, options, callback)
  if type(options) ~= "table" or type(options.url) ~= "string" then
    error("server.http.request({ url = ..., method = \"GET\", headers = { ... }, body = ..., timeout = 10 }, [fonction])", level)
  end
  local method = s_upper(tostring(options.method or "GET"))
  local lines = {}
  if options.headers ~= nil then
    if type(options.headers) ~= "table" then error("server.http : headers est une table { [\"Nom\"] = \"valeur\" }", level) end
    for k, v in pairs(options.headers) do lines[#lines + 1] = tostring(k) .. ": " .. tostring(v) end
  end
  local body = options.body
  if type(body) == "table" then
    body = server.json.encode(body)
    if options.headers == nil or (options.headers["Content-Type"] == nil and options.headers["content-type"] == nil) then
      lines[#lines + 1] = "Content-Type: application/json"
    end
  elseif body ~= nil and type(body) ~= "string" then
    error("server.http : body est un texte ou une table (envoyée en JSON)", level)
  end
  local headers = table.concat(lines, "\n")
  local timeout = tonumber(options.timeout) or 10
  if callback == nil then
    return http_wait(method, options.url, headers, body or "", timeout)
  end
  if type(callback) ~= "function" then error("server.http : le dernier argument doit être une fonction", level) end
  local co = real_co_create(function()
    callback(http_wait(method, options.url, headers, body or "", timeout))
  end)
  own_coroutines[co] = true
  wake(co)
end
server.http = {}
-- server.http.request({ url, method, headers, body, timeout }, [fonction]) : la réponse
-- { ok, status, body, contentType, error } ; r:json() la lit en JSON
function server.http.request(options, callback) return http_call(3, options, callback) end
function server.http.get(url, headers, callback)
  if type(headers) == "function" then headers, callback = nil, headers end
  return http_call(3, { url = url, headers = headers }, callback)
end
function server.http.post(url, body, headers, callback)
  if type(headers) == "function" then headers, callback = nil, headers end
  return http_call(3, { url = url, method = "POST", body = body, headers = headers }, callback)
end
server.json = {}
-- server.json.decode(texte) : la valeur Lua (null devient nil) ; erreur si illisible
function server.json.decode(text)
  local v, why = json_decode(tostring(text))
  if v == nil and why then error("server.json.decode : " .. tostring(why), 2) end
  return v
end

-- Une transaction réserve la base : les requêtes des autres coroutines attendent sa fin, pour
-- ne pas se glisser entre son début et sa validation.
local function db_reserve(db, level)
  local me = co_running()
  while db.owner and db.owner ~= me do
    local co = pausable()
    if not co then error("cette base est occupée par une transaction en cours", level + 1) end
    db.queue = db.queue or {}
    db.queue[#db.queue + 1] = co
    co_yield()
  end
end
local function db_release(db)
  db.owner = nil
  local queue = db.queue
  db.queue = nil
  if queue then
    for _, co in ipairs(queue) do wake(co) end
  end
end
local Database = {}
Database.__index = Database
Database.__name = "Database"
server.database = {}
function server.database.sqlite(name)
  if name == nil then name = "donnees" end
  if type(name) ~= "string" or not s_match(name, "^[%w_%-]+$") or #name > 64 then
    error("server.database.sqlite(nom) : nom fait de lettres, chiffres, _ et -", 2)
  end
  local r = sql_open(data .. name .. ".db")
  if s_sub(r, 1, 1) ~= "H" then error("server.database.sqlite : " .. s_sub(r, 2), 2) end
  return setmetatable({ handle = s_sub(r, 2), kind = "sqlite", name = name }, Database)
end
-- Base MySQL ou MariaDB, pour des données partagées entre plusieurs serveurs :
--   local db = server.database.mysql({ host = "127.0.0.1", user = "basalt", password = "…", database = "jeu" })
-- Mêmes fonctions que SQLite (query, queryOne, execute, transaction, close). L'appel attend la
-- réponse du serveur de bases de données : gardez les requêtes courtes.
function server.database.mysql(options)
  if type(options) ~= "table" or type(options.user) ~= "string" then
    error("server.database.mysql({ host = ..., port = 3306, user = ..., password = ..., database = ... })", 2)
  end
  local port = math.tointeger(options.port or 3306)
  if not port or port < 1 or port > 65535 then error("server.database.mysql : port invalide", 2) end
  local r = mysql_open(tostring(options.host or "127.0.0.1"), tostring(port), options.user, tostring(options.password or ""), tostring(options.database or ""))
  if s_sub(r, 1, 1) ~= "H" then error("server.database.mysql : " .. s_sub(r, 2), 2) end
  return setmetatable({ handle = s_sub(r, 2), kind = "mysql", name = tostring(options.database or "") }, Database)
end
local function sql_values(...)
  local parts = {}
  for i = 1, select("#", ...) do
    local v = select(i, ...)
    local t = type(v)
    if v == nil then parts[i] = "n"
    elseif t == "boolean" then parts[i] = s_pack("<c1i8", "i", v and 1 or 0)
    elseif t == "number" and m_type(v) == "integer" then parts[i] = s_pack("<c1i8", "i", v)
    elseif t == "number" then parts[i] = s_pack("<c1d", "d", v)
    elseif t == "string" then parts[i] = s_pack("<c1s4", "s", v)
    else error("valeur n° " .. i .. " : nombre, texte, booléen ou nil attendu (reçu : " .. t .. ")", 4) end
  end
  return table.concat(parts)
end
local function sql_call(self, sql, ...)
  if getmetatable(self) ~= Database then error("appelez db:query(...) ou db:execute(...), avec deux-points", 3) end
  if not self.handle then error("cette base est fermée", 3) end
  if type(sql) ~= "string" then error("l'instruction SQL doit être un texte", 3) end
  local values = sql_values(...)
  db_reserve(self, 3)
  local r = db_exchange(self, sql, values)
  if s_sub(r, 1, 1) ~= "R" then error((self.kind == "mysql" and "MySQL : " or "SQLite : ") .. s_sub(r, 2), 3) end
  local changes, rowid, columns, at = s_unpack("<i8i8I4", r, 2)
  local names = {}
  for c = 1, columns do names[c], at = s_unpack("<s4", r, at) end
  local count
  count, at = s_unpack("<I4", r, at)
  local rows = {}
  for n = 1, count do
    local row = {}
    for c = 1, columns do
      local kind = s_sub(r, at, at)
      at = at + 1
      if kind == "i" then row[names[c]], at = s_unpack("<i8", r, at)
      elseif kind == "d" then row[names[c]], at = s_unpack("<d", r, at)
      elseif kind == "s" then row[names[c]], at = s_unpack("<s4", r, at) end
    end
    rows[n] = row
  end
  return rows, changes, rowid
end
-- Les lignes trouvées : une liste de tables, une clé par colonne (une valeur NULL est absente)
function Database:query(sql, ...) return (sql_call(self, sql, ...)) end
-- La première ligne trouvée, ou nil
function Database:queryOne(sql, ...) return sql_call(self, sql, ...)[1] end
-- Pour INSERT, UPDATE, DELETE, CREATE… : rend le nombre de lignes changées et l'identifiant
-- de la dernière ligne insérée
function Database:execute(sql, ...)
  local _, changes, rowid = sql_call(self, sql, ...)
  return changes, rowid
end
-- Plusieurs écritures d'un bloc : tout est enregistré, ou rien si la fonction échoue.
-- Beaucoup plus rapide qu'une suite d'écritures séparées.
function Database:transaction(work)
  if type(work) ~= "function" then error("db:transaction(function(db) ... end)", 2) end
  db_reserve(self, 2)
  if self.owner then error("db:transaction : une transaction est déjà en cours ici", 2) end
  self.owner = co_running()
  local started, why = pcall(sql_call, self, self.kind == "mysql" and "START TRANSACTION" or "BEGIN")
  if not started then
    db_release(self)
    error(why, 0)
  end
  local ok, err = pcall(work, self)
  local saved, save_err = pcall(sql_call, self, ok and "COMMIT" or "ROLLBACK")
  db_release(self)
  if not ok then error(err, 0) end
  if not saved then error(save_err, 0) end
end
function Database:close()
  if self.handle then sql_close(self.handle) end
  self.handle = nil
end

-- Base MongoDB : des documents (tables Lua) rangés par collections.
--   local db = server.database.mongodb({ host = "127.0.0.1", database = "jeu", user = "basalt", password = "…" })
--   local joueurs = db:collection("joueurs")
--   joueurs:insert({ pseudo = "Steve", points = 3 })
--   joueurs:update({ pseudo = "Steve" }, { ["$inc"] = { points = 1 } }, { upsert = true })
--   for _, j in ipairs(joueurs:find({ points = { ["$gte"] = 3 } }, { sort = { points = -1 }, limit = 10 })) do … end
-- Une table Lua dont les clés sont 1, 2, 3… devient une liste, toute autre un document ; une
-- table vide est un document. Pour un champ à « null », donnez server.database.null.
local mongo_open = server._mongoopen
server._mongoopen = nil
local s_rep, s_format, s_byte, s_char = string.rep, string.format, string.byte, string.char
local t_concat = table.concat
local ObjectId = {}
ObjectId.__index = ObjectId
ObjectId.__name = "ObjectId"
ObjectId.__tostring = function(self) return self.hex end
ObjectId.__eq = function(a, b) return a.hex == b.hex end
server.database.null = setmetatable({}, { __tostring = function() return "null" end })
-- Identifiant d'un document (son champ _id), à partir de ses 24 chiffres hexadécimaux
function server.database.objectId(hex)
  if type(hex) ~= "string" or not s_match(hex, "^%x+$") or #hex ~= 24 then error("server.database.objectId(texte) : 24 chiffres hexadécimaux", 2) end
  return setmetatable({ hex = s_lower(hex) }, ObjectId)
end
local bson_doc
local function bson_element(key, v, depth)
  key = tostring(key)
  if s_find(key, "\0", 1, true) then error("nom de champ invalide", 0) end
  local t = type(v)
  if t == "string" then return "\2" .. key .. "\0" .. s_pack("<i4", #v + 1) .. v .. "\0" end
  if t == "boolean" then return "\8" .. key .. "\0" .. (v and "\1" or "\0") end
  if t == "number" then
    if m_type(v) == "integer" then
      if v >= -2147483648 and v <= 2147483647 then return "\16" .. key .. "\0" .. s_pack("<i4", v) end
      return "\18" .. key .. "\0" .. s_pack("<i8", v)
    end
    return "\1" .. key .. "\0" .. s_pack("<d", v)
  end
  if t == "table" then
    if v == server.database.null then return "\10" .. key .. "\0" end
    if getmetatable(v) == ObjectId then
      return "\7" .. key .. "\0" .. (s_gsub(v.hex, "%x%x", function(pair) return s_char(tonumber(pair, 16)) end))
    end
    if depth > 32 then error("document trop imbriqué", 0) end
    local n = #v
    if n > 0 and next(v, n) == nil then
      local parts = {}
      for i = 1, n do parts[i] = bson_element(i - 1, v[i], depth + 1) end
      local body = t_concat(parts)
      return "\4" .. key .. "\0" .. s_pack("<i4", #body + 5) .. body .. "\0"
    end
    return "\3" .. key .. "\0" .. bson_doc(v, depth + 1)
  end
  error("champ « " .. key .. " » : valeur de type " .. t .. " impossible à enregistrer", 0)
end
bson_doc = function(doc, depth)
  local parts = {}
  for k, v in pairs(doc) do parts[#parts + 1] = bson_element(k, v, depth) end
  local body = t_concat(parts)
  return s_pack("<i4", #body + 5) .. body .. "\0"
end
-- Une commande : ses champs dans l'ordre donné (le serveur lit le premier comme son nom)
local function bson_command(...)
  local parts = {}
  for i = 1, select("#", ...), 2 do
    local k, v = select(i, ...)
    if v ~= nil then parts[#parts + 1] = bson_element(k, v, 0) end
  end
  local body = t_concat(parts)
  return s_pack("<i4", #body + 5) .. body .. "\0"
end
local function bson_read(text, at, as_list)
  local out = {}
  local stop = at + s_unpack("<i4", text, at) - 1
  at = at + 4
  while at < stop do
    local kind = s_byte(text, at)
    local key, after = s_unpack("z", text, at + 1)
    at = after
    local v
    if kind == 1 then v, at = s_unpack("<d", text, at)
    elseif kind == 2 or kind == 13 or kind == 14 then
      local len = s_unpack("<i4", text, at)
      v = s_sub(text, at + 4, at + 2 + len)
      at = at + 4 + len
    elseif kind == 3 or kind == 4 then
      v = bson_read(text, at, kind == 4)
      at = at + s_unpack("<i4", text, at)
    elseif kind == 5 then
      local len = s_unpack("<i4", text, at)
      v = s_sub(text, at + 5, at + 4 + len)
      at = at + 5 + len
    elseif kind == 7 then
      v = setmetatable({ hex = (s_gsub(s_sub(text, at, at + 11), ".", function(c) return s_format("%02x", s_byte(c)) end)) }, ObjectId)
      at = at + 12
    elseif kind == 8 then v = s_byte(text, at) ~= 0; at = at + 1
    elseif kind == 9 or kind == 17 or kind == 18 then v, at = s_unpack("<i8", text, at)
    elseif kind == 16 then v, at = s_unpack("<i4", text, at)
    elseif kind == 19 then at = at + 16
    elseif kind == 10 or kind == 6 or kind == 255 or kind == 127 then v = nil
    else error("réponse MongoDB illisible (type " .. kind .. ")", 0) end
    if as_list then out[#out + 1] = v else out[key] = v end
  end
  return out
end
local MongoDb, Collection = {}, {}
MongoDb.__index, MongoDb.__name = MongoDb, "MongoDb"
Collection.__index, Collection.__name = Collection, "Collection"
function server.database.mongodb(options)
  if type(options) ~= "table" or type(options.database) ~= "string" or options.database == "" then
    error("server.database.mongodb({ host = ..., port = 27017, database = ..., user = ..., password = ... })", 2)
  end
  local port = math.tointeger(options.port or 27017)
  if not port or port < 1 or port > 65535 then error("server.database.mongodb : port invalide", 2) end
  local r = mongo_open(tostring(options.host or "127.0.0.1"), tostring(port), tostring(options.user or ""), tostring(options.password or ""), tostring(options.authSource or "admin"))
  if s_sub(r, 1, 1) ~= "H" then error("server.database.mongodb : " .. s_sub(r, 2), 2) end
  return setmetatable({ handle = s_sub(r, 2), kind = "mongodb", name = options.database }, MongoDb)
end
local function mongo_call(db, level, ...)
  if not db.handle then error("cette base est fermée", level) end
  local ok, command = pcall(bson_command, ...)
  if not ok then error("MongoDB : " .. tostring(command), level) end
  local r = db_exchange(db, command, "")
  if s_sub(r, 1, 1) ~= "R" then error("MongoDB : " .. s_sub(r, 2), level) end
  local reply = bson_read(r, 2, false)
  if reply.ok ~= 1 then error("MongoDB : " .. tostring(reply.errmsg or "commande refusée"), level) end
  if reply.writeErrors and reply.writeErrors[1] then error("MongoDB : " .. tostring(reply.writeErrors[1].errmsg), level) end
  return reply
end
function MongoDb:collection(name)
  if getmetatable(self) ~= MongoDb then error("appelez db:collection(nom), avec deux-points", 2) end
  if type(name) ~= "string" or name == "" or #name > 120 or s_find(name, "[%z%$]") then error("db:collection(nom)", 2) end
  return setmetatable({ db = self, name = name }, Collection)
end
function MongoDb:close()
  if self.handle then sql_close(self.handle) end
  self.handle = nil
end
local function a_filter(filter, usage)
  if filter == nil then return {} end
  if type(filter) ~= "table" then error(usage, 3) end
  return filter
end
-- Les documents trouvés. Options : limit (1 000 par défaut), skip, sort = { champ = 1 ou -1 },
-- fields = { champ = 1 } pour ne rendre que certains champs.
function Collection:find(filter, options)
  filter = a_filter(filter, "collection:find(filtre, options)")
  options = options or {}
  local limit = math.tointeger(options.limit or 1000)
  if not limit or limit < 1 or limit > 10000 then error("collection:find : limit entre 1 et 10 000", 2) end
  local reply = mongo_call(self.db, 3, "find", self.name, "filter", filter, "sort", options.sort, "projection", options.fields,
    "skip", options.skip and math.tointeger(options.skip), "limit", limit, "batchSize", limit, "singleBatch", true, "$db", self.db.name)
  return reply.cursor and reply.cursor.firstBatch or {}
end
function Collection:findOne(filter, options)
  filter = a_filter(filter, "collection:findOne(filtre, options)")
  options = options or {}
  local reply = mongo_call(self.db, 3, "find", self.name, "filter", filter, "sort", options.sort, "projection", options.fields,
    "limit", 1, "singleBatch", true, "$db", self.db.name)
  return reply.cursor and reply.cursor.firstBatch and reply.cursor.firstBatch[1] or nil
end
-- Ajoute un document, ou une liste de documents ; rend le nombre de documents ajoutés
function Collection:insert(documents)
  if type(documents) ~= "table" then error("collection:insert(document)", 2) end
  if #documents == 0 then documents = { documents } end
  return mongo_call(self.db, 3, "insert", self.name, "documents", documents, "$db", self.db.name).n or 0
end
-- Modifie le premier document trouvé (tous avec { multi = true } ; créé s'il manque avec
-- { upsert = true }). Rend le nombre de documents trouvés, puis modifiés.
function Collection:update(filter, change, options)
  if type(filter) ~= "table" or type(change) ~= "table" then error("collection:update(filtre, changement, options)", 2) end
  options = options or {}
  local reply = mongo_call(self.db, 3, "update", self.name,
    "updates", { { q = filter, u = change, upsert = options.upsert == true, multi = options.multi == true } }, "$db", self.db.name)
  return reply.n or 0, reply.nModified or 0
end
-- Supprime le premier document trouvé (tous avec { multi = true }) ; rend le nombre supprimé
function Collection:delete(filter, options)
  if type(filter) ~= "table" then error("collection:delete(filtre, options)", 2) end
  local reply = mongo_call(self.db, 3, "delete", self.name,
    "deletes", { { q = filter, limit = (options and options.multi == true) and 0 or 1 } }, "$db", self.db.name)
  return reply.n or 0
end
function Collection:count(filter)
  return mongo_call(self.db, 3, "count", self.name, "query", a_filter(filter, "collection:count(filtre)"), "$db", self.db.name).n or 0
end

-- Écrit la valeur en Lua (« return { ... } »), lisible et modifiable à la main.
function server.saveData(name, value)
  local file = data_file(name, "server.saveData")
  return server.write(file, "return " .. serialize(value, "", 0) .. "\n")
end

-- Relit la valeur enregistrée, ou `default` si rien n'existe ou si le fichier est abîmé.
function server.loadData(name, default)
  local file = data_file(name, "server.loadData")
  local text = server.read(file)
  if not text then return default end
  -- Lu sans aucun accès au serveur : un fichier de données ne contient que des données
  local chunk = real_load(text, "=" .. file, "t", {})
  if not chunk then
    server.warn(file .. " est illisible : valeurs par défaut utilisées")
    return default
  end
  local ok, value = pcall(chunk)
  if not ok or value == nil then return default end
  return value
end

-- config.yml du plugin : réglages que l'administrateur modifie sans toucher au code.
--   local config = server.getConfig({ message = "Bienvenue !", kit = true, diamants = 3 })
-- Il vit dans plugin_data/<nom>/config.yml. Au premier lancement, le resources/config.yml
-- du plugin y est copié (avec ses commentaires) ; les valeurs par défaut données ici
-- complètent ce qui manque. Formes reconnues : « clé: valeur » (texte, nombre, true/false,
-- null), sections en retrait, listes « - élément » (éléments simples ou sections), listes
-- [a, b] et tables {clé: valeur} sur une ligne, imbriquées, textes entre guillemets.

-- (dans un bloc : le préambule est près de la limite de 200 variables locales de Lua)
do
-- Coupe le commentaire d'une ligne (« # » en début ou après un blanc, hors guillemets).
local function yaml_uncomment(line)
  local quote, i, n = nil, 1, #line
  while i <= n do
    local c = s_sub(line, i, i)
    if quote then
      if c == "\\" and quote == '"' then i = i + 1
      elseif c == quote then
        if quote == "'" and s_sub(line, i + 1, i + 1) == "'" then i = i + 1 else quote = nil end
      end
    elseif c == '"' or c == "'" then quote = c
    elseif c == "#" and (i == 1 or s_find(s_sub(line, i - 1, i - 1), "%s")) then
      return s_sub(line, 1, i - 1)
    end
    i = i + 1
  end
  return line
end

local yaml_escapes = { n = "\n", t = "\t", r = "\r", ['"'] = '"', ["\\"] = "\\", ["/"] = "/", ["0"] = "\0" }
local function yaml_unquote(raw)
  local q = s_sub(raw, 1, 1)
  if #raw >= 2 and q == '"' and s_sub(raw, -1) == '"' then
    return (s_gsub(s_sub(raw, 2, -2), "\\(.)", function(c) return yaml_escapes[c] or c end))
  elseif #raw >= 2 and q == "'" and s_sub(raw, -1) == "'" then
    return (s_gsub(s_sub(raw, 2, -2), "''", "'"))
  end
end

-- Une valeur simple : booléen, nombre, null, texte (entre guillemets ou non).
local function yaml_scalar(raw)
  raw = s_match(raw, "^%s*(.-)%s*$")
  local quoted = yaml_unquote(raw)
  if quoted then return quoted end
  local low = s_lower(raw)
  if low == "true" or low == "yes" or low == "on" then return true end
  if low == "false" or low == "no" or low == "off" then return false end
  if raw == "" or raw == "~" or low == "null" then return nil end
  if s_match(raw, "^[%-+]?%d+%.?%d*$") or s_match(raw, "^[%-+]?%d*%.%d+$") or s_match(raw, "^[%-+]?%d+%.?%d*[eE][%-+]?%d+$") then
    return tonumber(raw)
  end
  return raw
end

-- Liste [a, b] et table {clé: valeur} écrites sur une ligne, imbriquées.
local function yaml_flow(text, at)
  local function skip(i) return (s_find(text, "[^%s]", i)) or #text + 1 end
  local value
  local function item(i, stop)
    i = skip(i)
    local c = s_sub(text, i, i)
    if c == "[" or c == "{" then return value(i) end
    if c == '"' or c == "'" then
      local j = i + 1
      while j <= #text do
        local d = s_sub(text, j, j)
        if d == "\\" and c == '"' then j = j + 1
        elseif d == c then
          if c == "'" and s_sub(text, j + 1, j + 1) == "'" then j = j + 1 else break end
        end
        j = j + 1
      end
      return yaml_unquote(s_sub(text, i, j)), j + 1
    end
    local j = s_find(text, stop, i) or #text + 1
    return yaml_scalar(s_sub(text, i, j - 1)), j
  end
  value = function(i)
    i = skip(i)
    local open = s_sub(text, i, i)
    local out = {}
    i = skip(i + 1)
    if open == "[" then
      while i <= #text and s_sub(text, i, i) ~= "]" do
        local v
        v, i = item(i, "[,%]]")
        if v ~= nil then out[#out + 1] = v end
        i = skip(i)
        if s_sub(text, i, i) == "," then i = skip(i + 1) end
      end
    else
      while i <= #text and s_sub(text, i, i) ~= "}" do
        local key
        key, i = item(i, "[:,}]")
        i = skip(i)
        local v
        if s_sub(text, i, i) == ":" then v, i = item(i + 1, "[,}]") end
        if key ~= nil then out[tostring(key)] = v end
        i = skip(i)
        if s_sub(text, i, i) == "," then i = skip(i + 1) end
      end
    end
    return out, i + 1
  end
  return (value(at or 1))
end

local function yaml_inline(raw)
  raw = s_match(raw, "^%s*(.-)%s*$")
  local c = s_sub(raw, 1, 1)
  if c == "[" or c == "{" then return yaml_flow(raw) end
  return yaml_scalar(raw)
end

-- « clé: reste » : la clé (entre guillemets ou non) et le reste, ou nil si ce n'en est pas une.
local function yaml_key(content)
  local q = s_sub(content, 1, 1)
  if q == '"' or q == "'" then
    local close = s_find(content, q .. "%s*:%f[%s%z]", 2)
    if close then
      local key = yaml_unquote(s_sub(content, 1, close))
      local rest = s_match(content, "^%s*:(.*)$", close + 1)
      return key, rest
    end
    return nil
  end
  if q == "[" or q == "{" or q == "-" and s_find(content, "^%-%s") then return nil end
  local key, rest = s_match(content, "^(.-)%s*:%s+(.*)$")
  if not key then key = s_match(content, "^(.-)%s*:$") rest = "" end
  if key and key ~= "" then return key, rest end
end

-- Valeur -> texte YAML, pour écrire config.yml : une valeur simple ou une liste de valeurs
-- simples tiennent sur la ligne de la clé ; une section ou une liste de sections s'écrit en
-- lignes en retrait, que yaml_parse relit à l'identique.
local function yaml_is_list(t)
  local n = #t
  for k in pairs(t) do
    if m_type(k) ~= "integer" or k < 1 or k > n then return false end
  end
  return true
end
-- Lit le texte YAML (le sous-ensemble courant des config.yml) : rend une table.
local function yaml_parse(text)
  local lines = {}
  for line in s_gmatch(text, "[^\r\n]+") do
    local stripped = yaml_uncomment(line)
    if s_find(stripped, "%S") and not s_find(stripped, "^%-%-%-") and not s_find(stripped, "^%.%.%.") then
      local indent, content = s_match(stripped, "^(%s*)(.-)%s*$")
      lines[#lines + 1] = { #indent, content }
    end
  end
  -- Une liste ou une table sur une ligne peut continuer sur les lignes suivantes
  local function balance(s)
    local depth, quote = 0, nil
    for i = 1, #s do
      local c = s_sub(s, i, i)
      if quote then if c == quote then quote = nil end
      elseif c == '"' or c == "'" then quote = c
      elseif c == "[" or c == "{" then depth = depth + 1
      elseif c == "]" or c == "}" then depth = depth - 1 end
    end
    return depth
  end
  local function inline(raw, i)
    local c = s_sub(raw, 1, 1)
    if (c == "[" or c == "{") and balance(raw) > 0 then
      while lines[i + 1] and balance(raw) > 0 do
        i = i + 1
        raw = raw .. " " .. lines[i][2]
      end
    end
    return yaml_inline(raw), i
  end

  local block
  -- Ce qui suit « clé: » ou « - » sans valeur : un bloc plus en retrait (ou une liste « - »
  -- au même retrait que la clé, comme l'écrivent beaucoup d'outils).
  local function child(i, indent, allow_same)
    local nxt = lines[i + 1]
    if nxt and (nxt[1] > indent or allow_same and nxt[1] == indent and s_find(nxt[2], "^%-%f[%s%z]")) then
      return block(i + 1, nxt[1])
    end
    return nil, i + 1
  end
  block = function(i, indent)
    local first = lines[i][2]
    if s_find(first, "^%-%f[%s%z]") then
      local out = {}
      while lines[i] and lines[i][1] == indent and s_find(lines[i][2], "^%-%f[%s%z]") do
        local content = lines[i][2]
        local rest = s_match(content, "^%-%s*(.*)$")
        local v
        if rest == "" then
          v, i = child(i, indent, false)
        elseif yaml_key(rest) then
          -- « - clé: valeur » : une section dont la première clé est sur la ligne du tiret
          local at = indent + (#content - #rest)
          lines[i] = { at, rest }
          v, i = block(i, at)
        elseif s_find(rest, "^%-%f[%s%z]") then
          local at = indent + (#content - #rest)
          lines[i] = { at, rest }
          v, i = block(i, at)
        else
          v, i = inline(rest, i)
          i = i + 1
        end
        if v ~= nil then out[#out + 1] = v end
      end
      return out, i
    end
    local out = {}
    while lines[i] and lines[i][1] == indent and not s_find(lines[i][2], "^%-%f[%s%z]") do
      local key, rest = yaml_key(lines[i][2])
      if not key then
        i = i + 1 -- ligne illisible : ignorée
      elseif rest == "" then
        out[key], i = child(i, indent, true)
      else
        out[key], i = inline(rest, i)
        i = i + 1
      end
      -- Lignes plus en retrait sous une valeur simple : ignorées
      while lines[i] and lines[i][1] > indent do i = i + 1 end
    end
    return out, i
  end

  -- Le haut du fichier ; un bloc décalé (retrait de travers) est lu et fusionné aussi
  local out, i = {}, 1
  while lines[i] do
    local part
    part, i = block(i, lines[i][1])
    if type(part) == "table" and not (#part > 0 and yaml_is_list(part)) then
      for k, v in pairs(part) do out[k] = v end
    end
  end
  return out
end

local function yaml_simple(v)
  local t = type(v)
  if t == "boolean" or t == "number" then return tostring(v) end
  return '"' .. s_gsub(s_gsub(s_gsub(tostring(v), "\\", "\\\\"), '"', '\\"'), "\n", "\\n") .. '"'
end
local function yaml_keyname(k)
  k = tostring(k)
  if s_find(k, "^[%w_][%w_%-%.]*$") then return k end
  return yaml_simple(k)
end
local function yaml_sorted(t)
  local keys = {}
  for k in pairs(t) do keys[#keys + 1] = k end
  table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
  return keys
end
local function yaml_flat(t)
  for _, v in pairs(t) do if type(v) == "table" then return false end end
  return true
end
local yaml_lines
-- Lignes de `v` en retrait `pad`, sous une clé (rend nil si `v` tient sur la ligne de la clé)
yaml_lines = function(v, pad, out)
  if yaml_is_list(v) then
    for _, x in ipairs(v) do
      if type(x) ~= "table" then
        out[#out + 1] = pad .. "- " .. yaml_simple(x)
      elseif next(x) == nil then
        out[#out + 1] = pad .. "- []"
      elseif yaml_is_list(x) and yaml_flat(x) then
        local parts = {}
        for i, y in ipairs(x) do parts[i] = yaml_simple(y) end
        out[#out + 1] = pad .. "- [" .. table.concat(parts, ", ") .. "]"
      else
        local inner = {}
        yaml_lines(x, pad .. "  ", inner)
        -- la première ligne de la section va sur la ligne du tiret
        inner[1] = pad .. "- " .. s_sub(inner[1], #pad + 3)
        for _, l in ipairs(inner) do out[#out + 1] = l end
      end
    end
  else
    for _, k in ipairs(yaml_sorted(v)) do
      local x = v[k]
      local head = pad .. yaml_keyname(k) .. ":"
      if type(x) ~= "table" then
        out[#out + 1] = head .. " " .. yaml_simple(x)
      elseif next(x) == nil then
        out[#out + 1] = head .. " []"
      elseif yaml_is_list(x) and yaml_flat(x) then
        local parts = {}
        for i, y in ipairs(x) do parts[i] = yaml_simple(y) end
        out[#out + 1] = head .. " [" .. table.concat(parts, ", ") .. "]"
      else
        out[#out + 1] = head
        yaml_lines(x, pad .. "  ", out)
      end
    end
  end
  return out
end

-- Complète `values` avec ce qui manque dans `defaults`, sections comprises
local function yaml_fill(values, defaults)
  for k, v in pairs(defaults) do
    if values[k] == nil then
      values[k] = v
    elseif type(values[k]) == "table" and type(v) == "table" and not yaml_is_list(v) then
      yaml_fill(values[k], v)
    end
  end
end

-- Lit config.yml et complète le fichier avec les réglages qui y manquent.
function server.getConfig(defaults)
  defaults = defaults or {}
  if type(defaults) ~= "table" then error("server.getConfig(valeurs par défaut) : une table est attendue", 2) end
  server.saveDefaultConfig()
  local text = server.read("config.yml")
  local values = {}
  if text then
    local ok, parsed = pcall(yaml_parse, text)
    if ok then values = parsed else server.warn("config.yml est mal écrit (" .. tostring(parsed) .. ") : valeurs par défaut utilisées") end
  end
  -- Réglages manquants : ajoutés au fichier avec leur valeur par défaut
  local missing = {}
  for key, value in pairs(defaults) do
    if values[key] == nil then missing[key] = value end
  end
  yaml_fill(values, defaults)
  if next(missing) then
    local add = {}
    if not text then add[1] = "# Réglages du plugin : modifiez les valeurs, puis tapez « reload » dans la console." end
    yaml_lines(missing, "", add)
    local body = table.concat(add, "\n") .. "\n"
    if text and text ~= "" and s_sub(text, -1) ~= "\n" then body = "\n" .. body end
    server.append("config.yml", body)
  end
  return values
end
end

-- Distance de Levenshtein, pour proposer l'événement au nom le plus proche.
local function distance(a, b)
  local d = {}
  for i = 0, #a do d[i] = { [0] = i } end
  for j = 0, #b do d[0][j] = j end
  for i = 1, #a do
    for j = 1, #b do
      local cost = a:sub(i, i) == b:sub(j, j) and 0 or 1
      d[i][j] = math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + cost)
    end
  end
  return d[#a][#b]
end
-- server.on est réservé au serveur : les plugins passent par les événements
-- (server.registerEvents, server.registerEvent), plus bas.
local raw_on = server.on
server.on = nil

-- ---------------------------------------------------------------------------------------
-- Inventaires : un écran de coffre que le plugin remplit et ouvre chez un joueur.
--
--   local menu = server.inventory("Boutique", 27)          -- 27 ou 54 cases
--   menu:setItem(14, "minecraft:diamond", 1)               -- cases à partir de 1
--   menu:onClick(function(joueur, case, objet, quantite)
--     if objet == "minecraft:diamond" then joueur:give("minecraft:diamond", 1) end
--   end)
--   menu:open(joueur)
--
-- Verrouillé par défaut : rien n'en sort, chaque clic est rapporté. Avec { free = true },
-- c'est un vrai coffre sans bloc : `onClose` reçoit ce qu'il contient à la fermeture.
-- ---------------------------------------------------------------------------------------
local Inventory = {}
Inventory.__index = Inventory
Inventory.__name = "Inventory"
local inventories, listening = {}, false

function server.inventory(title, size, options)
  size = size or 27
  if size ~= 27 and size ~= 54 then
    error("server.inventory(titre, taille) : la taille est 27 ou 54, reçu " .. tostring(size), 2)
  end
  if options ~= nil and type(options) ~= "table" then
    error("server.inventory(titre, taille, options) : les options sont une table, par exemple { free = true }", 2)
  end
  local self = {}
  -- (l'adresse de la table : un identifiant que nul autre inventaire ne porte)
  local id = tostring(self):gsub("[^%w]", "")
  self.id, self.size, self.title = id, size, tostring(title or "")
  self.free = options ~= nil and options.free == true
  setmetatable(self, Inventory)
  inventories[id] = self
  modify("menu", id, "create", size .. "\t" .. (self.free and "free" or "locked") .. "\t" .. self.title:gsub("[\t\r\n]", " "))
  if not listening then
    listening = true
    raw_on("menu_click", function(player, which, slot, item, count)
      local inv = inventories[which]
      if inv and inv.click then return inv.click(player, slot, item ~= "" and item or nil, count) end
    end)
    raw_on("menu_close", function(player, which, items)
      local inv = inventories[which]
      if inv and inv.close then
        local contents = {}
        for _, entry in ipairs(items or {}) do contents[entry.slot] = { name = entry.name, count = entry.count } end
        return inv.close(player, contents)
      end
    end)
  end
  return self
end

local function slot_of(self, slot, usage)
  if type(slot) ~= "number" or slot < 1 or slot > self.size or slot % 1 ~= 0 then
    error(usage .. " : la case va de 1 à " .. self.size .. ", reçu " .. tostring(slot), 3)
  end
  return slot
end

-- `options` (facultatif) : { name = "§bNom affiché", lore = { "ligne 1", "ligne 2" },
-- enchants = { sharpness = 2 } }, montrés dans l'infobulle de l'objet. Le nom peut porter le marqueur d'un style de
-- l'éditeur de menus (voir docs/FORMULAIRES.md, inventaires).
function Inventory:setItem(slot, item, count, options)
  slot_of(self, slot, "inventaire:setItem(case, objet, quantité)")
  if item ~= nil and type(item) ~= "string" then
    error("inventaire:setItem(case, objet, quantité) : l'objet est un nom, par exemple \"minecraft:diamond\"", 2)
  end
  if options ~= nil and type(options) ~= "table" then
    error("inventaire:setItem(case, objet, quantité, options) : les options sont une table, par exemple { name = \"Épée\", lore = { \"Prix : 10\" } }", 2)
  end
  local clean = function(t) return (tostring(t):gsub("[%c]", " ")) end
  local sheet = slot .. "\t" .. (item or "") .. "\t" .. tostring(item and (count or 1) or 0)
  if options and (options.name ~= nil or options.lore ~= nil or options.enchants ~= nil) then
    local lore = {}
    for _, line in ipairs(type(options.lore) == "table" and options.lore or (options.lore ~= nil and { options.lore } or {})) do
      lore[#lore + 1] = clean(line)
    end
    sheet = sheet .. "\t" .. (options.name ~= nil and clean(options.name) or "") .. "\t" .. table.concat(lore, "\31")
    -- Enchantements : { sharpness = 3, unbreaking = 1 } (noms du jeu, niveau de 1 à 31)
    if options.enchants ~= nil then
      if type(options.enchants) ~= "table" then
        error("inventaire:setItem(case, objet, quantité, options) : enchants est une table, par exemple { sharpness = 3 }", 2)
      end
      local enchants = {}
      for name, level in pairs(options.enchants) do
        if type(name) == "string" and name:match("^[%l_]+$") then
          enchants[#enchants + 1] = name .. "=" .. math.max(1, math.min(31, math.floor(tonumber(level) or 1)))
        end
      end
      table.sort(enchants)
      sheet = sheet .. "\t" .. table.concat(enchants, ",")
    end
  end
  modify("menu", self.id, "set", sheet)
  return self
end
function Inventory:removeItem(slot) return self:setItem(slot, nil) end
function Inventory:clear() modify("menu", self.id, "clear", "") return self end
function Inventory:onClick(fn) self.click = fn return self end
function Inventory:onClose(fn) self.close = fn return self end
function Inventory:getTitle() return self.title end
function Inventory:getSize() return self.size end
-- `bloc` (facultatif) : le coffre dont le couvercle s'ouvre pendant que l'écran est ouvert
-- (un bloc, ou { x, y, z }) ; `false` : aucun. Sans lui, le coffre que le joueur vient de
-- cliquer s'anime.
function Inventory:open(player, block)
  local name = type(player) == "table" and player.name or player
  if type(name) ~= "string" then error("inventaire:open(joueur) : joueur attendu", 2) end
  local at = ""
  if block == false then
    at = "\tnone"
  elseif block ~= nil then
    local x = type(block) == "table" and (block.x or block[1])
    local y = type(block) == "table" and (block.y or block[2])
    local z = type(block) == "table" and (block.z or block[3])
    if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then
      error("inventaire:open(joueur, bloc) : le bloc est un bloc ou { x, y, z }", 2)
    end
    at = "\t" .. math.floor(x) .. "\t" .. math.floor(y) .. "\t" .. math.floor(z)
  end
  pset(name, "menu", self.id .. at)
end
-- L'inventaire ne servira plus : il se ferme chez ceux qui le regardent et est oublié.
function Inventory:destroy()
  inventories[self.id] = nil
  modify("menu", self.id, "destroy", "")
end
function Player:closeInventory() pset(self.name, "menu", "") end


-- ---------------------------------------------------------------------------------------
-- Événements à la manière de PocketMine : écouteurs, priorités, annulation.
--
--   local Ecouteur = {}
--   function Ecouteur:onBlockBreak(event)           -- BlockBreakEvent
--     if event:getBlock():getName() == "minecraft:diamond_ore" then event:cancel() end
--   end
--   Ecouteur.priorities = { onBlockBreak = EventPriority.HIGH }   -- @priority
--   Ecouteur.handleCancelled = { onBlockBreak = true }            -- @handleCancelled
--   server.getPluginManager():registerEvents(Ecouteur)
--
-- Le serveur fait passer l'événement d'écouteur en écouteur (priorité LOWEST à MONITOR) ;
-- chacun peut le modifier ou l'annuler, et le serveur applique le résultat final.
-- ---------------------------------------------------------------------------------------

GameMode = { SURVIVAL = 0, CREATIVE = 1, ADVENTURE = 2, SPECTATOR = 3 }
EventPriority = { LOWEST = "LOWEST", LOW = "LOW", NORMAL = "NORMAL", HIGH = "HIGH", HIGHEST = "HIGHEST", MONITOR = "MONITOR" }
local PRIORITY_ORDER = { "LOWEST", "LOW", "NORMAL", "HIGH", "HIGHEST", "MONITOR" }

-- Champs de chaque événement : nom, type ("player", "block", "position", "drops", "item",
-- "string", "number", "boolean"), modifiable ou non. `cancellable` : peut être annulé.
local EVENTS = {
  PlayerLoginEvent = { cancellable = true, fields = { { "player", "player" }, { "kickMessage", "string", true } } },
  PlayerJoinEvent = { fields = { { "player", "player" }, { "joinMessage", "string", true } } },
  PlayerQuitEvent = { fields = { { "player", "player" }, { "quitMessage", "string", true }, { "quitReason", "string" } } },
  PlayerChatEvent = { cancellable = true, fields = { { "player", "player" }, { "message", "string", true }, { "format", "string", true } } },
  PlayerMountEvent = { fields = { { "player", "player" }, { "entity", "creature" } } },
  PlayerDismountEvent = { fields = { { "player", "player" }, { "entity", "creature" } } },
  PlayerToggleSneakEvent = { fields = { { "player", "player" }, { "sneaking", "boolean" } } },
  PlayerJumpEvent = { fields = { { "player", "player" } } },
  PlayerMoveEvent = { cancellable = true, fields = { { "player", "player" }, { "from", "position" }, { "to", "position" } } },
  NpcInteractEvent = { fields = { { "player", "player" }, { "npc", "string" }, { "action", "string" } } },
  PluginMessageEvent = { fields = { { "sender", "string" }, { "channel", "string" }, { "data", "string" } } },
  PlayerCommandPreprocessEvent = { cancellable = true, fields = { { "player", "player" }, { "message", "string", true } } },
  ServerCommandEvent = { cancellable = true, fields = { { "command", "string", true } } },
  BlockBreakEvent = { cancellable = true, fields = { { "player", "player" }, { "block", "block" }, { "drops", "drops", true } } },
  BlockPlaceEvent = { cancellable = true, fields = { { "player", "player" }, { "block", "block" } } },
  SignChangeEvent = { cancellable = true, fields = { { "player", "player" }, { "block", "block" }, { "text", "string", true } } },
  PlayerInteractEvent = { cancellable = true, fields = { { "player", "player" }, { "block", "block" }, { "action", "number" } } },
  EntityDamageEvent = { cancellable = true, fields = { { "entity", "player" }, { "cause", "string" }, { "baseDamage", "number", true }, { "damager", "player" }, { "knockback", "number", true }, { "knockbackVertical", "number", true } } },
  PlayerDeathEvent = { fields = { { "player", "player" }, { "deathMessage", "string", true }, { "keepInventory", "boolean", true } } },
  PlayerRespawnEvent = { fields = { { "player", "player" }, { "respawnPosition", "position", true } } },
  PlayerDropItemEvent = { cancellable = true, fields = { { "player", "player" }, { "item", "item" } } },
  EntityItemPickupEvent = { cancellable = true, fields = { { "entity", "player" }, { "item", "item" } } },
  PlayerGameModeChangeEvent = { cancellable = true, fields = { { "player", "player" }, { "newGamemode", "number" } } },
  PlayerItemUseEvent = { cancellable = true, fields = { { "player", "player" }, { "item", "item" } } },
  PlayerItemConsumeEvent = { cancellable = true, fields = { { "player", "player" }, { "item", "item" } } },
  PlayerItemHoldEvent = { fields = { { "player", "player" }, { "item", "item" }, { "ticks", "number" } } },
  PlayerItemReleaseEvent = { fields = { { "player", "player" }, { "item", "item" }, { "ticks", "number" } } },
  PlayerArmSwingEvent = { fields = { { "player", "player" }, { "item", "item" }, { "action", "string" } } },
  PlayerExhaustEvent = { cancellable = true, fields = { { "player", "player" }, { "amount", "number" } } },
  PlayerExperienceChangeEvent = { cancellable = true, fields = { { "player", "player" }, { "amount", "number", true } } },
  PlayerBedEnterEvent = { cancellable = true, fields = { { "player", "player" }, { "bed", "block" } } },
  PlayerPortalEvent = { cancellable = true, fields = { { "player", "player" }, { "portal", "string" }, { "world", "string" }, { "block", "block" } } },
  PlayerBedLeaveEvent = { fields = { { "player", "player" }, { "bed", "block" } } },
  LeavesDecayEvent = { cancellable = true, fields = { { "block", "block" } } },
  BlockFallEvent = { cancellable = true, fields = { { "block", "block" } } },
  BlockGrowEvent = { cancellable = true, fields = { { "block", "block" } } },
  CreatureSpawnEvent = { cancellable = true, fields = { { "entity", "creature" } } },
  CreatureDamageEvent = { cancellable = true, fields = { { "entity", "creature" }, { "damage", "number", true }, { "cause", "string" }, { "damager", "player" } } },
  CreatureDeathEvent = { fields = { { "entity", "creature" }, { "killer", "player" } } },
  CreatureInteractEvent = { cancellable = true, fields = { { "entity", "creature" }, { "player", "player" }, { "item", "item" } } },
  ProjectileHitEvent = { cancellable = true, fields = { { "projectile", "string" }, { "x", "number" }, { "y", "number" }, { "z", "number" }, { "target", "string" }, { "player", "player" }, { "entity", "creature" } } },
  ExplosionEvent = { cancellable = true, fields = { { "x", "number" }, { "y", "number" }, { "z", "number" }, { "power", "number", true }, { "world", "string" } } },
  -- Émis par le serveur sous une forme plus simple, mis en forme ici (voir BRIDGED)
  PluginEnableEvent = { fields = {} },
  PluginDisableEvent = { fields = {} },
  PlayerPreLoginEvent = { fields = { { "address", "string" } } },
  PlayerDataLoadEvent = { fields = { { "player", "player" }, { "newPlayer", "boolean" } } },
  PlayerDataSaveEvent = { fields = { { "player", "player" } } },
  PlayerDisconnectEvent = { fields = { { "address", "string" }, { "playerName", "string" } } },
}
-- Événements « enfants » : un écouteur de EntityDamageByEntityEvent ne reçoit que les dégâts
-- causés par un autre joueur (et un écouteur de EntityDamageEvent reçoit tout).
local CHILDREN = { EntityDamageByEntityEvent = { parent = "EntityDamageEvent", when = function(d) return d.damager ~= nil end } }
EntityDamageEvent = { CAUSE_FALL = "FALL", CAUSE_VOID = "VOID", CAUSE_ENTITY_ATTACK = "ENTITY_ATTACK", CAUSE_SUICIDE = "SUICIDE", CAUSE_CUSTOM = "CUSTOM", CAUSE_STARVATION = "STARVATION", CAUSE_MAGIC = "MAGIC", CAUSE_FIRE = "FIRE", CAUSE_FIRE_TICK = "FIRE_TICK", CAUSE_DROWNING = "DROWNING", CAUSE_CONTACT = "CONTACT", CAUSE_SUFFOCATION = "SUFFOCATION" }
PlayerInteractEvent = { LEFT_CLICK_BLOCK = 0, RIGHT_CLICK_BLOCK = 1 }
--@vanilla-events

-- Petit encodeur JSON pour rendre l'état modifié au serveur
local function encode(v, depth)
  depth = (depth or 0) + 1
  if depth > 16 then return "null" end
  local t = type(v)
  if t == "nil" then return "null" end
  if t == "boolean" then return v and "true" or "false" end
  if t == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return "null" end
    return string.format("%.17g", v)
  end
  if t == "string" then
    return '"' .. v:gsub('[%c"\\]', function(c)
      if c == '"' then return '\\"' elseif c == "\\" then return "\\\\" end
      return string.format("\\u%04x", c:byte())
    end) .. '"'
  end
  if t == "table" then
    local parts = {}
    if v[1] ~= nil or next(v) == nil then
      for i = 1, #v do parts[i] = encode(v[i], depth) end
      return "[" .. table.concat(parts, ",") .. "]"
    end
    for k, x in pairs(v) do
      if type(k) == "string" and type(x) ~= "function" then parts[#parts + 1] = encode(k, depth) .. ":" .. encode(x, depth) end
    end
    return "{" .. table.concat(parts, ",") .. "}"
  end
  return "null"
end

-- « message » -> « Message » (noms des méthodes get/set des événements).
local function capital(s) return s:sub(1, 1):upper() .. s:sub(2) end

-- Bloc vu par un écouteur
local Block = {}
Block.__index = Block
Block.__name = "Block"
-- Accès en lecture au bloc d'un événement.
function Block:getName() return self.name end
function Block:getPosition() return self.x, self.y, self.z end
function Block:getX() return self.x end
function Block:getY() return self.y end
function Block:getZ() return self.z end
-- Monde du bloc : son nom, et l'objet monde (comme Position::getWorld dans PocketMine)
function Block:getWorldName() return (self.world and self.world ~= "") and self.world or server.worlds.default() end
function Block:getWorld() return server.getWorld(self:getWorldName()) or server.getWorld() end

-- ---------------------------------------------------------------------------------------
-- Le monde, comme World dans PocketMine : lire et poser des blocs.
--
--   local world = server.getWorld()
--   local bloc = world:getBlock(x, y, z)        -- bloc:getName(), bloc:getState()
--   world:setBlock(x, y, z, "minecraft:stone")  -- nom, état (entier) ou bloc
--
-- Un bloc est désigné par son nom (son état par défaut) ou par son « état » : un entier qui
-- distingue aussi l'orientation, la couleur… (server.blockState(nom), server.blockName(état)).
-- La lecture voit le monde au début de l'appel ; les blocs posés sont appliqués par le serveur
-- à la fin de l'appel, et visibles à l'appel suivant.
-- ---------------------------------------------------------------------------------------
local raw_block, raw_blocks, raw_setblocks, use_world = server._block, server._blocks, server._setblocks, server._useworld
-- État exact du bloc (orientation, couleur…), à garder pour le recopier à l'identique.
function Block:getState() return self.state end

-- Accepte un nom, un état ou un bloc, et renvoie l'état ; nil si le bloc n'existe pas.
local function state_of(block)
  local t = type(block)
  if t == "number" then return math.tointeger(block) end
  if t == "string" then return server.blockState(block) end
  if t == "table" and block.state then return block.state end
  if t == "table" and block.name then return server.blockState(block.name) end
  return nil
end

-- Si l'appel échoue (mauvais arguments), le monde visé est oublié avant de relancer l'erreur
local function use_world_guard(f, ...)
  local ok, err = pcall(f, ...)
  use_world("")
  if not ok then error(err, 3) end
  return err
end
local list_entities
local World = {}
World.__index = World
World.__name = "World"
-- État seul, sans créer d'objet : le plus rapide pour lire beaucoup de blocs.
function World:getBlockState(x, y, z) use_world(self.name) return raw_block(x, y, z) end
-- Le bloc avec son nom et sa position, ou nil hors du monde.
function World:getBlock(x, y, z)
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  use_world(self.name)
  local state = raw_block(x, y, z)
  if not state then return nil end
  return setmetatable({ name = server.blockName(state), state = state, x = x, y = y, z = z, world = self:getName() }, Block)
end
-- États de tout un volume, dans une table plate rangée par y, puis x, puis z
function World:getBlocks(x1, y1, z1, x2, y2, z2) use_world(self.name) return raw_blocks(x1, y1, z1, x2, y2, z2) end
-- Pose un bloc (appliqué à la fin de l'appel du plugin).
function World:setBlock(x, y, z, block)
  local state = state_of(block)
  if not state then error("bloc inconnu : " .. tostring(block), 2) end
  use_world(self.name)
  raw_setblocks({ math.floor(x), math.floor(y), math.floor(z), state })
end
-- Pose en une fois : table plate { x, y, z, état, x, y, z, état, … } (1 000 000 blocs au plus)
function World:setBlocks(list) use_world(self.name) raw_setblocks(list) end
-- Nom du monde, et joueurs qui s'y trouvent
function World:getName() return self.name ~= "" and self.name or server.worlds.default() end
function World:getPlayers()
  local list, name = {}, tostring(self:getName() or ""):lower()
  for _, p in ipairs(server.getOnlinePlayers()) do
    -- (un joueur qui se connecte n'a pas encore de monde : il n'est dans aucun)
    local world = p:getWorld()
    if type(world) == "string" and world:lower() == name then list[#list + 1] = p end
  end
  return list
end
-- Particule ou son pour tous les joueurs de ce monde à moins de 64 blocs :
-- monde:spawnParticle("minecraft:heart_particle", x, y, z) ; monde:playSound("random.orb", x, y, z, volume, hauteur)
local function nearby(world, x, y, z, usage)
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then error(usage, 3) end
  local list = {}
  for _, p in ipairs(world:getPlayers()) do
    local px, py, pz = p:getPosition()
    if px and (px - x) ^ 2 + (py - y) ^ 2 + (pz - z) ^ 2 <= 64 * 64 then list[#list + 1] = p end
  end
  return list
end
function World:spawnParticle(name, x, y, z, options)
  for _, p in ipairs(nearby(self, x, y, z, "monde:spawnParticle(nom, x, y, z, options)")) do p:spawnParticle(name, x, y, z, options) end
end
function World:playSound(name, x, y, z, volume, pitch)
  for _, p in ipairs(nearby(self, x, y, z, "monde:playSound(nom, x, y, z, volume, hauteur)")) do p:playSound(name, volume, pitch, x, y, z) end
end
-- Créature ou PNJ placé dans ce monde (voir server.entities.spawn et server.spawnNpc)
function World:spawnEntity(name, x, y, z) use_world(self.name) return use_world_guard(server.entities.spawn, name, x, y, z) end
function World:getEntities(kind) return list_entities(self.name, kind) end
function World:spawnNpc(name, x, y, z) use_world(self.name) use_world_guard(server.spawnNpc, name, x, y, z) end
World.__tostring = function(w) return w:getName() end
local the_world = setmetatable({ name = "" }, World)
-- Sans nom : le monde principal. Avec un nom : ce monde-là, ou nil s'il n'est pas ouvert.
function server.getWorld(name)
  if name == nil then return the_world end
  name = tostring(name)
  for i, w in ipairs(server.worlds.list()) do
    if w:lower() == name:lower() then
      if i == 1 then return the_world end
      return setmetatable({ name = w }, World)
    end
  end
  return nil
end
server._block, server._blocks, server._setblocks, server._useworld = nil, nil, nil, nil

-- Un message pour les autres plugins : tous ceux qui écoutent PluginMessageEvent le reçoivent au
-- tick suivant (event:getSender(), event:getChannel(), event:getData()). Le contenu est un texte :
-- à vous de choisir sa forme (« pseudo;montant » par exemple).
function server.sendPluginMessage(channel, data)
  if type(channel) ~= "string" or channel == "" or #channel > 64 then error("server.sendPluginMessage(canal, texte) : canal de 1 à 64 caractères", 2) end
  data = tostring(data == nil and "" or data)
  if #data > 16384 then error("server.sendPluginMessage(canal, texte) : 16 384 caractères au plus", 2) end
  modify("plugin-message", channel, "", data)
end
-- Apparence d'un PNJ : server.setNpcSkin("Garde", "roi") prend resources/skins/roi.png (et
-- roi.geo.json s'il existe) ; server.setNpcSkin("Garde") lui rend l'apparence par défaut.
function server.setNpcSkin(npc, name, options)
  if type(npc) ~= "string" or npc == "" then error("server.setNpcSkin(pnj, skin)", 2) end
  if name == nil then return modify("npc-skin", npc, "", "") end
  modify("npc-skin", npc, (type(options) == "table" and options.slim) and "1" or "0", look_file("skins", name, "server.setNpcSkin(pnj, skin)"))
end
-- Lance une commande comme depuis la console : server.dispatchCommand("give Steve diamond 3")
function server.dispatchCommand(line)
  if type(line) ~= "string" or line == "" then error("server.dispatchCommand(commande)", 2) end
  modify("command", (line:gsub("[%c]", " ")), "", "")
end

-- Créature (animal, villageois, créature créée par un plugin) telle qu'un événement la donne.
-- C'est un instantané : ses valeurs sont celles du moment de l'événement.
local Creature = {}
Creature.__index = Creature
Creature.__name = "Creature"
spawned = function(ticket, name, x, y, z)
  return setmetatable({ id = ticket, type = name, looks = name, x = x, y = y, z = z, name = "" }, Creature)
end
-- Créatures d'un monde : toutes, ou celles d'une sorte (« minecraft:pig », ou le nom d'une
-- créature de plugin). C'est la photo du début du tick.
local raw_mobs = server._mobs
server._mobs = nil
-- Objets au sol (monde:dropItem, monde:getDroppedItems) : photo du début du tick
local Dropped = { raw = server._ground, ticket = 0 }
server._ground = nil
Dropped.__index = Dropped
-- Lignes « id, numéro de suivi, objet, nombre, x, y, z » d'un monde
function Dropped.list(world)
  local list = {}
  for line in Dropped.raw(world or ""):gmatch("[^\n]+") do
    local id, ticket, name, count, x, y, z = line:match("^([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)$")
    if id then
      list[#list + 1] = { id = math.tointeger(tonumber(id)), ticket = math.tointeger(tonumber(ticket)) or 0, name = name,
        count = math.tointeger(tonumber(count)) or 0, x = tonumber(x), y = tonumber(y), z = tonumber(z) }
    end
  end
  return list
end
function Dropped.new(world, t)
  return setmetatable({ world = world, ticket = t.ticket, id = t.id, name = t.name, count = t.count,
    x = t.x, y = t.y, z = t.z, born = t.born }, Dropped)
end
-- Ce que la photo dit de cet objet (nil : plus au sol). Lâché pendant ce tick, il n'est dans la
-- photo qu'au suivant : jusque-là, sa position de départ.
function Dropped:_snap()
  for _, t in ipairs(Dropped.list(self.world)) do
    if (self.ticket and self.ticket > 0 and t.ticket == self.ticket) or (self.id and t.id == self.id) then
      self.id, self.seen = t.id, true
      return t
    end
  end
  if not self.seen and self.born and server.millis() - self.born < 250 then
    return { x = self.x, y = self.y, z = self.z, name = self.name, count = self.count }
  end
  return nil
end
function Dropped:getPosition()
  local t = self:_snap()
  if t then return t.x, t.y, t.z end
  return nil
end
function Dropped:isValid() return self:_snap() ~= nil end
function Dropped:getItemName() local t = self:_snap() return t and t.name or self.name end
function Dropped:getCount() local t = self:_snap() return t and t.count or 0 end
function Dropped:getWorldName() return (self.world and self.world ~= "") and self.world or server.worlds.default() end
function Dropped:remove()
  use_world(self.world or "")
  local which = (self.ticket and self.ticket > 0) and tostring(self.ticket) or (self.id and ("#" .. self.id))
  if which then modify("ground-remove", which, "", "") end
end
-- Tous les objets au sol de ce monde (photo du début du tick)
function World:getDroppedItems()
  local out = {}
  for _, t in ipairs(Dropped.list(self.name)) do out[#out + 1] = Dropped.new(self.name, t) end
  return out
end
list_entities = function(world, kind)
  if kind ~= nil and type(kind) ~= "string" then error("monde:getEntities(sorte)", 3) end
  local list = {}
  for line in raw_mobs(world):gmatch("[^\n]+") do
    local id, sort, looks, custom, x, y, z, health, max, baby, name = line:match("^([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t([^\t]*)\t(.*)$")
    if id and (kind == nil or sort == kind or sort == "minecraft:" .. kind) then
      list[#list + 1] = setmetatable({
        id = math.tointeger(tonumber(id)) or tonumber(id), type = sort, looks = looks, custom = custom == "1",
        x = tonumber(x), y = tonumber(y), z = tonumber(z), health = tonumber(health), maxHealth = tonumber(max),
        baby = baby == "1", name = (name:gsub("\31", "\n")), world = world ~= "" and world or nil,
      }, Creature)
    end
  end
  return list
end
function Creature:getId() return self.id end
function Creature:getType() return self.type end
function Creature:getLooks() return self.looks end
function Creature:isCustom() return self.custom == true end
function Creature:isBaby() return self.baby == true end
function Creature:getPosition() return self.x, self.y, self.z end
-- Monde où se trouve la créature : son nom, et l'objet monde
function Creature:getWorldName() return (self.world and self.world ~= "") and self.world or server.worlds.default() end
function Creature:getWorld() return server.getWorld(self:getWorldName()) or server.getWorld() end
function Creature:getHealth() return self.health end
function Creature:getMaxHealth() return self.maxHealth end
function Creature:getNameTag() return self.name end
function Creature:remove() modify("mob-act", string.format("%d", self.id), "remove", "") end
function Creature:kill() modify("mob-act", string.format("%d", self.id), "kill", "") end
function Creature:setHealth(value)
  if type(value) ~= "number" or value <= 0 then error("creature:setHealth(nombre positif)", 2) end
  modify("mob-act", string.format("%d", self.id), "health", tostring(value))
end
-- Déplace la créature : creature:teleport(x, y, z)
-- creature:teleport(x, y, z, direction) : la direction (lacet en degrés, 0 = sud, 90 = ouest,
-- 180 = nord, 270 = est) est facultative.
function Creature:teleport(x, y, z, yaw)
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" or (yaw ~= nil and type(yaw) ~= "number") then
    error("creature:teleport(x, y, z [, direction])", 2)
  end
  local value = string.format("%.3f\t%.3f\t%.3f", x, y, z)
  if yaw ~= nil then value = value .. string.format("\t%.2f", yaw) end
  modify("mob-act", string.format("%d", self.id), "teleport", value)
end
-- Orientation : creature:setYaw(degrés) la tourne (0 = sud, 90 = ouest, 180 = nord, 270 = est,
-- comme le yaw des joueurs). Utile pour une créature immobile (setStatic) : décor, coffre, PNJ.
function Creature:setYaw(yaw)
  if type(yaw) ~= "number" then error("creature:setYaw(degrés)", 2) end
  modify("mob-act", string.format("%d", self.id), "yaw", string.format("%.3f", yaw))
end
-- Animation : creature:playAnimation("animation.monserveur.gardien.frappe") fait jouer par le jeu de
-- ceux qui la voient une animation de son pack de ressources (créature à apparence propre,
-- ownModel, ou créature du jeu). Options :
--   nextState  état du contrôleur d'animation où aller ensuite (par défaut : rien)
--   stopWhen   expression molang qui arrête l'animation (par défaut : à sa fin)
--   controller contrôleur qui la joue (par défaut : celui que le jeu réserve à ces animations)
--   blendOut   fondu de sortie, en secondes (0 par défaut)
-- Rien n'est enregistré : un joueur qui arrive ensuite ne voit pas l'animation en cours.
function Creature:playAnimation(animation, options)
  if type(animation) ~= "string" or animation == "" or (options ~= nil and type(options) ~= "table") then
    error("creature:playAnimation(animation, { nextState, stopWhen, controller, blendOut })", 2)
  end
  options = options or {}
  local function txt(v) return (tostring(v or ""):gsub("[%c]", " ")) end
  modify("mob-act", string.format("%d", self.id), "animate", table.concat({
    txt(animation), txt(options.nextState), txt(options.stopWhen), txt(options.controller),
    string.format("%.3f", tonumber(options.blendOut) or 0),
  }, "\t"))
end
-- Familier : la créature suit ce joueur (creature:follow(joueur)) et réapparaît près de lui si
-- elle est distancée ; sans joueur, elle reprend sa vie. Enregistré avec la créature.
function Creature:follow(player)
  local name = ""
  if player ~= nil then
    name = type(player) == "table" and player.name or tostring(player)
  end
  modify("mob-act", string.format("%d", self.id), "follow", (tostring(name):gsub("[%c]", "")))
end
-- Monture : creature:setRider(joueur) met ce joueur en selle, creature:setRider(nil) le fait
-- descendre. Le cavalier dirige la créature, quelle que soit son espèce, sans selle ni dressage.
function Creature:setRider(player)
  local name = ""
  if player ~= nil then
    name = type(player) == "table" and player.name or tostring(player)
  end
  modify("mob-act", string.format("%d", self.id), "ride", (tostring(name):gsub("[%c]", "")))
end
-- Créature de passage : creature:setPersistent(false) l'empêche d'être enregistrée dans le monde
-- (familier, décor d'un événement). Elle disparaît à l'arrêt du serveur, ou quand plus aucun
-- joueur n'est près d'elle : au plugin de la recréer. creature:setPersistent(true) l'annule.
function Creature:setPersistent(keep)
  modify("mob-act", string.format("%d", self.id), "persist", keep == false and "0" or "1")
end
-- Créature portée : creature:rideOn(joueur) la pose sur ce joueur (sur sa tête par défaut),
-- creature:rideOn(nil) la repose à terre. La place se règle, comptée depuis les yeux du joueur :
--   creature:rideOn(joueur, { x = 0.4, y = -0.2, z = 0 })   sur l'épaule
-- Tant qu'elle est portée, elle ne bouge plus d'elle-même et ne peut pas être frappée.
function Creature:rideOn(player, seat)
  if player == nil then return modify("mob-act", string.format("%d", self.id), "perch", "") end
  if seat ~= nil and type(seat) ~= "table" then error("creature:rideOn(joueur, { x = 0, y = 0.3, z = 0 })", 2) end
  local name = type(player) == "table" and player.name or tostring(player)
  local value = (tostring(name):gsub("[%c]", ""))
  if seat then
    value = string.format("%s\t%.3f\t%.3f\t%.3f", value, tonumber(seat.x) or 0, tonumber(seat.y) or 0, tonumber(seat.z) or 0)
  end
  modify("mob-act", string.format("%d", self.id), "perch", value)
end
-- Créature immobile : creature:setStatic(true) lui retire IA, gravité et recul (PNJ, coffre,
-- décor) ; elle ne bouge plus que par teleport. creature:setStatic(false) lui rend sa vie.
function Creature:setStatic(fixed)
  modify("mob-act", string.format("%d", self.id), "static", fixed == false and "0" or "1")
end
function Creature:isStatic() return self.static == true end
-- Créature immobile montée : jusqu'où le cavalier tourne la tête, en degrés de chaque côté
-- (90 par défaut, 180 : regard libre tout autour)
function Creature:setRiderLook(degres)
  degres = tonumber(degres) or 90
  modify("mob-act", string.format("%d", self.id), "rider-look", tostring(math.max(1, math.min(180, degres))))
end
-- Boîte de coups et de collision d'une créature, en blocs : creature:setHitbox(0.6, 0.6) (créature
-- couchée, accroupie…) ; creature:setHitbox() rend celle de sa fiche ou de son espèce. Pas
-- enregistrée avec la créature.
function Creature:setHitbox(largeur, hauteur)
  local w, h = tonumber(largeur), tonumber(hauteur)
  local v = (w and h) and string.format("%g,%g", w, h) or ""
  modify("mob-act", string.format("%d", self.id), "box", v)
end
-- Équipement visible d'une créature : creature:setEquipment("hand", "minecraft:iron_sword") ;
-- cases "hand", "offhand" (seconde main), "head", "chest", "legs", "feet" ; un objet (server.item) ou un nom ; nil = rien.
-- Une fois posé, il remplace ce que l'espèce tient d'habitude. Il se voit seulement (ni dégâts
-- ni protection en plus) : les chiffres restent ceux de la créature.
function Creature:setEquipment(slot, item)
  if not ({ hand = true, offhand = true, head = true, chest = true, legs = true, feet = true })[slot] then error('creature:setEquipment("hand"|"offhand"|"head"|"chest"|"legs"|"feet", objet)', 2) end
  local name = ""
  if type(item) == "table" and item.name then
    name = (item.count or 1) > 0 and item.name ~= "minecraft:air" and item.name or ""
  elseif type(item) == "string" then
    name = item
  elseif item ~= nil then
    error("creature:setEquipment(case, objet) : un objet, un nom ou nil", 2)
  end
  modify("mob-act", string.format("%d", self.id), "equip", slot .. "\t" .. (tostring(name):gsub("[%c]", "")))
end
-- Créature invisible : creature:setInvisible(true). Avec setStatic(true) et setRider(joueur),
-- elle fait un siège (le joueur s'assoit, rien ne se voit sous lui).
function Creature:setInvisible(hidden)
  modify("mob-act", string.format("%d", self.id), "invisible", hidden == false and "0" or "1")
end
function Creature:isInvisible() return self.invisible == true end
-- Variante : creature:setVariant(n) (entier). Le jeu la lit en query.variant : un modèle de pack
-- (ownModel) peut y prendre sa texture, sa forme, ses accessoires. Enregistrée avec la créature.
function Creature:setVariant(n)
  local v = tonumber(n)
  if not v or v ~= v or v ~= math.floor(v) or v < -2147483648 or v > 2147483647 then
    error("creature:setVariant(n) : un nombre entier", 2)
  end
  self.variant = v
  modify("mob-act", string.format("%d", self.id), "variant", string.format("%d", v))
end
function Creature:getVariant() return tonumber(self.variant) or 0 end
-- Effet d'un coup reçu (la créature rougit, comme frappée) chez ceux qui la voient, sans dégâts :
-- pour des coups qu'un plugin règle lui-même (setHealth ne montre rien).
function Creature:hurt()
  modify("mob-act", string.format("%d", self.id), "hurt", "")
end
-- Distance de vue : creature:setViewDistance(200) la montre aux joueurs jusqu'à 200 blocs (de 0
-- à 512 ; 0 : la distance ordinaire, 80 blocs). Pour un boss, un repère, une icône à voir de loin.
function Creature:setViewDistance(blocks)
  local d = tonumber(blocks)
  if not d or d ~= d then error("creature:setViewDistance(blocs)", 2) end
  modify("mob-act", string.format("%d", self.id), "view", string.format("%g", math.max(0, math.min(512, d))))
end
function Creature:getViewDistance() return self.viewDistance or 0 end
-- Cachée à un seul joueur : creature:hideFrom(joueur) (objet joueur ou pseudo) ; showTo la lui
-- rend. Les autres la voient toujours. Pour une icône, un repère, un PNJ propres à chacun.
function Creature:hideFrom(player)
  modify("mob-act", string.format("%d", self.id), "hide", pname(player, "creature:hideFrom(joueur)"))
end
function Creature:showTo(player)
  modify("mob-act", string.format("%d", self.id), "show", pname(player, "creature:showTo(joueur)"))
end
-- Bouton d'interaction : creature:setInteractText("Ouvrir") montre ce bouton au joueur qui la
-- vise au doigt ou à la manette (au clavier, c'est le clic droit). Il déclenche
-- CreatureInteractEvent. creature:setInteractText("") le retire.
function Creature:setInteractText(text)
  if type(text) ~= "string" then error("creature:setInteractText(texte)", 2) end
  modify("mob-act", string.format("%d", self.id), "interact", (text:gsub("[%c]", " ")))
end
function Creature:getInteractText() return self.interact or "" end
function Creature:setNameTag(text)
  if type(text) ~= "string" then error("creature:setNameTag(texte)", 2) end
  -- les retours à la ligne sont gardés : le jeu affiche un nom sur plusieurs lignes, comme pour un joueur
  modify("mob-act", string.format("%d", self.id), "name", (text:gsub("[\t\r]", " ")))
end

local Event = {}
Event.__index = Event
Event.__name = "Event"
-- Méthodes communes à tous les événements.
function Event:getEventName() return self._name end
function Event:isCancellable() return self._spec.cancellable == true end
function Event:isCancelled() return self._data.cancelled == true end
-- Erreur si l'événement ne s'annule pas (PlayerJoinEvent par exemple).
function Event:cancel()
  if not self._spec.cancellable then error(self._name .. " ne peut pas être annulé", 2) end
  self._data.cancelled = true
end
-- Lève l'annulation posée par un autre écouteur.
function Event:uncancel() self._data.cancelled = false end
-- (retirée : il n'y a plus que cancel et uncancel)
function Event:setCancelled()
  error("event:setCancelled n'existe plus : utilisez event:cancel() pour annuler, event:uncancel() pour lever l'annulation", 2)
end

-- Méthodes get/set de chaque événement, d'après la liste des champs
local CLASSES = {}
for name, spec in pairs(EVENTS) do
  local class = setmetatable({}, { __index = Event })
  class.__index = class
  class.__name = name
  for _, f in ipairs(spec.fields) do
    local field, kind, writable = f[1], f[2], f[3]
    class["get" .. capital(field)] = function(self)
      local v = self._data[field]
      if v == nil then return nil end
      if kind == "player" then return wrap(v) end
      if kind == "creature" then
        local copy = {}
        for k, value in pairs(v) do copy[k] = value end
        return setmetatable(copy, Creature)
      end
      if kind == "block" then return setmetatable({ name = v.name, x = v.x, y = v.y, z = v.z, world = v.world or self._data.world }, Block) end
      if kind == "position" then return v.x, v.y, v.z end
      if kind == "drops" or kind == "item" then
        -- copie : la modifier ne change rien tant qu'elle n'est pas rendue par set…
        local copy = {}
        if kind == "item" then
          -- (avec son nom propre et sa description, comme le dit la doc « Reconnaître un objet nommé »)
          local lore = {}
          for i, l in ipairs(type(v.lore) == "table" and v.lore or {}) do lore[i] = l end
          return { name = v.name, count = v.count, customName = v.customName or "", lore = lore }
        end
        for i, d in ipairs(v) do copy[i] = { name = d.name, count = d.count } end
        return copy
      end
      return v
    end
    -- (un oui/non se lit aussi avec « is » : event:isSneaking())
    if kind == "boolean" then class["is" .. capital(field)] = class["get" .. capital(field)] end
    if writable then
      class["set" .. capital(field)] = function(self, a, b, c)
        if self._priority == "MONITOR" then error("un écouteur MONITOR ne doit rien modifier", 2) end
        if kind == "string" then self._data[field] = tostring(a)
        elseif kind == "number" then
          a = tonumber(a)
          if not a or a ~= a then error("nombre attendu", 2) end
          self._data[field] = a
        elseif kind == "boolean" then self._data[field] = (a == true)
        elseif kind == "position" then
          a, b, c = tonumber(a), tonumber(b), tonumber(c)
          if not (a and b and c) then error("position attendue : x, y, z", 2) end
          self._data[field] = { x = a, y = b, z = c }
        elseif kind == "drops" then
          local list = {}
          for i, d in ipairs(a or {}) do
            if i > 64 then break end
            list[i] = { name = tostring(d.name or d[1]), count = math.max(1, math.min(64, math.floor(tonumber(d.count or d[2]) or 1))) }
          end
          self._data[field] = list
        end
      end
    end
  end
  -- Noms à la PocketMine pour les plus courants
  if spec.fields[1] and spec.fields[1][1] == "entity" and spec.fields[1][2] == "player" then class.getPlayer = class.getEntity end
  if name == "EntityDamageEvent" then
    class.getDamage = class.getBaseDamage
    class.setDamage = class.setBaseDamage
    class.getFinalDamage = class.getBaseDamage
  end
  CLASSES[name] = class
end
CLASSES.PluginEnableEvent.getPlugin = function() return server.plugin end
CLASSES.PluginDisableEvent.getPlugin = function() return server.plugin end
CLASSES.PlayerPreLoginEvent.getIp = CLASSES.PlayerPreLoginEvent.getAddress
CLASSES.PlayerDisconnectEvent.getIp = CLASSES.PlayerDisconnectEvent.getAddress
CLASSES.PlayerDataLoadEvent.isNewPlayer = CLASSES.PlayerDataLoadEvent.getNewPlayer

-- Événements que le serveur émet sous leur forme simple (nom court et arguments) : chacun est
-- mis en forme ici, et ses écouteurs appelés dans l'ordre des priorités.
local BRIDGED = {
  PluginEnableEvent = { "enable", function() return {} end },
  PluginDisableEvent = { "disable", function() return {} end },
  PlayerPreLoginEvent = { "connect", function(ip) return { address = ip } end },
  PlayerDataLoadEvent = { "load", function(player, fresh) return { player = tostring(player), newPlayer = fresh == true } end },
  PlayerDataSaveEvent = { "save", function(player) return { player = tostring(player) } end },
  PlayerDisconnectEvent = { "disconnect", function(ip, name) return { address = ip, playerName = name and tostring(name) or nil } end },
}
local bridged = {}
local function listen_bridged(name, fn, priority)
  local b = BRIDGED[name]
  if not bridged[name] then
    local lists = {}
    bridged[name] = lists
    raw_on(b[1], function(...)
      local data = b[2](...)
      for _, prio in ipairs(PRIORITY_ORDER) do
        for _, f in ipairs(lists[prio] or {}) do
          f(setmetatable({ _name = name, _spec = EVENTS[name], _data = data, _priority = prio }, CLASSES[name]))
        end
      end
    end)
  end
  local lists = bridged[name]
  lists[priority] = lists[priority] or {}
  table.insert(lists[priority], fn)
end

-- ---------------------------------------------------------------------------------------
-- Événements de plugin, comme ceux de PocketMine : un plugin les lance, les autres (et
-- lui-même) les écoutent comme ceux du jeu, avec priorités et annulation.
--   local ev = server.callEvent("ShopBuyEvent", { player = joueur, price = 50 }, true)
--   if not ev:isCancelled() then payer(ev:getPrice()) end
--   function Eco:onShopBuy(event) event:setPrice(event:getPrice() * 2) end
-- ---------------------------------------------------------------------------------------
local custom = (function()
local call_event = server._callevent
server._callevent = nil
local CustomEvent = setmetatable({}, { __index = Event })
CustomEvent.__name = "CustomEvent"
-- Une valeur rangée dans l'événement : un joueur passe par son pseudo
local function custom_store(v, where)
  local t = type(v)
  if t == "function" or t == "userdata" or t == "thread" then error(where .. " : valeur de type " .. t .. " impossible dans un événement", 3) end
  if t == "table" and getmetatable(v) == Player then return { __player = v.name } end
  return v
end
local function custom_value(v)
  if type(v) == "table" and v.__player then return wrap(v.__player) end
  return v
end
local function custom_check(self, where)
  if self._priority == "MONITOR" then error("un écouteur MONITOR ne doit rien modifier", 3) end
  if type(where) ~= "string" or where == "" then error("nom de champ attendu", 3) end
end
-- event:get("price"), event:set("price", 60), event:getSender() (le plugin qui l'a lancé)
function CustomEvent:get(field) return custom_value(self._data.fields[field]) end
function CustomEvent:set(field, v)
  custom_check(self, field)
  self._data.fields[field] = custom_store(v, "event:set")
end
function CustomEvent:getSender() return self._data.sender end
function CustomEvent:getFields()
  local out = {}
  for k, v in pairs(self._data.fields) do out[k] = custom_value(v) end
  return out
end
-- event:getPrice(), event:isPaid(), event:setPrice(60) : d'après les champs passés à callEvent
CustomEvent.__index = function(self, key)
  local m = CustomEvent[key]
  if m ~= nil or type(key) ~= "string" then return m end
  local verb, rest = key:match("^(%l+)(%u.*)$")
  if not verb then return nil end
  local field = rest:sub(1, 1):lower() .. rest:sub(2)
  if verb == "get" or verb == "is" then
    return function(ev) return custom_value(ev._data.fields[field]) end
  elseif verb == "set" then
    return function(ev, v)
      custom_check(ev, field)
      ev._data.fields[field] = custom_store(v, "event:" .. key)
    end
  end
  return nil
end
-- Les écouteurs de ce plugin pour ses propres événements : le serveur ne rappelle pas un
-- plugin qui tourne déjà, il les appelle donc lui-même
local own_custom = {}
local function listen_custom(name, fn, priority, handleCancelled)
  local handler = function(data)
    if type(data) ~= "table" then return nil end
    if data.cancelled and not handleCancelled then return nil end
    if type(data.fields) ~= "table" then data.fields = {} end
    fn(setmetatable({ _name = name, _spec = { cancellable = data.cancellable == true }, _data = data, _priority = priority }, CustomEvent))
    if priority == "MONITOR" then return nil end
    return encode(data)
  end
  raw_on(name .. "#" .. priority, handler)
  own_custom[name] = own_custom[name] or {}
  own_custom[name][priority] = own_custom[name][priority] or {}
  table.insert(own_custom[name][priority], handler)
end
local function custom_name(name)
  return type(name) == "string" and #name <= 64 and name:match("^%u[%w_]*Event$") ~= nil
end
return { listen = listen_custom, name = custom_name, store = custom_store, own = own_custom, class = CustomEvent, call = call_event }
end)()

-- Nom d'événement le plus proche d'un nom mal écrit, pour le message d'erreur.
local function closest_event(name)
  local best, score = nil, 99
  for k in pairs(EVENTS) do
    local d = distance(name:lower(), k:lower())
    if d < score then best, score = k, d end
  end
  if best and score <= 4 then return " (vouliez-vous dire « " .. best .. " » ?)" end
  return ""
end

-- Un nom en « …Event » qui n'est pas un événement du jeu, ni presque (deux lettres d'écart au
-- plus : sans doute une faute de frappe) : un événement de plugin.
local function plugin_event_name(name)
  if not custom.name(name) or EVENTS[name] or CHILDREN[name] then return false end
  for k in pairs(EVENTS) do
    if distance(name:lower(), k:lower()) <= 2 then return false end
  end
  return true
end

-- Enregistre une fonction pour un événement. `priority` : EventPriority (NORMAL par défaut) ;
-- `handleCancelled` : reçoit aussi les événements déjà annulés (non par défaut).
function server.registerEvent(name, fn, priority, handleCancelled)
  name = tostring(name)
  local target, when = name, nil
  if CHILDREN[name] then target, when = CHILDREN[name].parent, CHILDREN[name].when end
  local spec = EVENTS[target]
  if not spec and not plugin_event_name(name) then error("événement inconnu : " .. name .. closest_event(name), 2) end
  if type(fn) ~= "function" then error("fonction attendue pour " .. name, 2) end
  priority = priority or "NORMAL"
  if not EventPriority[priority] then error("priorité inconnue : " .. tostring(priority), 2) end
  -- (un nom inconnu du jeu : un événement de plugin, lancé par server.callEvent)
  if not spec then return custom.listen(name, fn, priority, handleCancelled) end
  if BRIDGED[name] then return listen_bridged(name, fn, priority) end
  raw_on(target .. "#" .. priority, function(data)
    if type(data) ~= "table" then return nil end
    if data.cancelled and not handleCancelled then return nil end
    if when and not when(data) then return nil end
    local event = setmetatable({ _name = name, _spec = spec, _data = data, _priority = priority }, CLASSES[target])
    fn(event)
    if priority == "MONITOR" then return nil end
    return encode(data)
  end)
end

-- Enregistre toutes les méthodes d'un écouteur : `onPlayerJoin` (ou `PlayerJoinEvent`) reçoit
-- PlayerJoinEvent, etc. `listener.priorities` et `listener.handleCancelled` règlent chaque
-- méthode, comme les annotations @priority et @handleCancelled de PocketMine.
-- Classes : local Compte = class() ; local CompteVip = class(Compte) pour hériter.
--   function Compte:init(pseudo) self.pseudo = pseudo end     -- appelée à la création
--   local c = Compte("Steve")
-- Compte.super est la classe parente (CompteVip.super.init(self, …) pour appeler la sienne),
-- objet:is(Classe) dit si l'objet est de cette classe ou d'une classe qui en hérite.
--
-- Une méthode héritée est cherchée une fois, puis rangée dans la classe qui l'emploie : tout
-- appel suivant la trouve du premier coup, quelle que soit la profondeur de l'héritage.
-- (Redéfinir une méthode d'une classe parente après son premier emploi par une classe fille
-- ne change donc rien pour celle-ci : définissez les méthodes avant de vous en servir.)
local class_meta = {
  __index = function(cls, key)
    local parent = rawget(cls, "super")
    if parent then
      local v = parent[key]
      if v ~= nil then rawset(cls, key, v) end
      return v
    end
  end,
  __call = function(cls, ...)
    local object = setmetatable({}, cls)
    local init = cls.init
    if init then init(object, ...) end
    return object
  end,
}
local function is_a(object, wanted)
  local cls = getmetatable(object)
  while cls do
    if cls == wanted then return true end
    cls = rawget(cls, "super")
  end
  return false
end
function class(parent)
  if parent ~= nil and (type(parent) ~= "table" or getmetatable(parent) ~= class_meta) then
    error("class(parente) : la classe parente doit avoir été créée par class()", 2)
  end
  local cls = { super = parent, is = is_a }
  cls.__index = cls
  -- (les objets héritent aussi de l'affichage et des opérateurs de la classe parente)
  if parent then
    for _, key in ipairs({ "__tostring", "__eq", "__lt", "__le", "__len", "__add", "__sub", "__mul", "__div", "__concat", "__call" }) do
      cls[key] = rawget(parent, key)
    end
  end
  return setmetatable(cls, class_meta)
end
-- Les méthodes d'un écouteur : les siennes, puis celles de sa classe et de ses parentes (la
-- plus proche l'emporte). Les fonctions sont relevées une fois, ici : à chaque événement,
-- l'appel est direct, sans recherche.
local function methods_of(listener)
  local found, seen, t = {}, {}, listener
  for _ = 1, 16 do
    if type(t) ~= "table" or seen[t] then break end
    seen[t] = true
    for key, fn in pairs(t) do
      if type(key) == "string" and type(fn) == "function" and found[key] == nil then found[key] = fn end
    end
    local mt = getmetatable(t)
    if mt == class_meta then
      t = rawget(t, "super")
    elseif type(mt) == "table" and type(rawget(mt, "__index")) == "table" then
      t = rawget(mt, "__index")
    else
      break
    end
  end
  return found
end
function server.registerEvents(listener)
  if type(listener) ~= "table" then error("écouteur attendu (une table de méthodes, ou un objet)", 2) end
  local count = 0
  for key, fn in pairs(methods_of(listener)) do
    if key ~= "init" and key ~= "is" and key ~= "onLoad" and key ~= "onCommand" then
      local name = key
      if key == "onEnable" then name = "PluginEnableEvent"
      elseif key == "onDisable" then name = "PluginDisableEvent"
      elseif key:match("^on%u") then name = key:sub(3) .. "Event" end
      if EVENTS[name] or CHILDREN[name] or (key:match("^on%u") and plugin_event_name(name)) then
        -- (un nom qui ressemble à un événement du jeu est sans doute mal écrit : prévenir,
        -- mais l'écouter quand même comme événement de plugin)
        if not (EVENTS[name] or CHILDREN[name]) and closest_event(name) ~= "" then
          server.warn("écouteur : « " .. key .. " » écoute l'événement de plugin " .. name .. closest_event(name))
        end
        local prio = listener.priorities and listener.priorities[key]
        local cancelled = listener.handleCancelled and listener.handleCancelled[key]
        server.registerEvent(name, function(event) return fn(listener, event) end, prio, cancelled)
        count = count + 1
      elseif key:match("^on%u") then
        server.warn("écouteur : « " .. key .. " » ne correspond à aucun événement (" .. name .. " inconnu)" .. closest_event(name) .. " : cette méthode ne sera jamais appelée")
      end
    end
  end
  return count
end

-- Lance un événement de plugin : ses écouteurs, dans tous les plugins, sont appelés tout de
-- suite, par ordre de priorité. Rend l'événement tel qu'ils l'ont laissé (annulé ou non,
-- champs modifiés). `cancellable` : vrai pour qu'on puisse l'annuler.
function server.callEvent(name, fields, cancellable)
  if not custom.name(name) then error("server.callEvent(nom, champs, annulable) : nom en « …Event » (ShopBuyEvent par exemple), 64 caractères au plus", 2) end
  if EVENTS[name] or CHILDREN[name] then error("server.callEvent : " .. name .. " est un événement du jeu, seul le serveur le lance", 2) end
  if not plugin_event_name(name) then error("server.callEvent : " .. name .. " ressemble trop à un événement du jeu" .. closest_event(name) .. ", choisissez un autre nom", 2) end
  if fields ~= nil and type(fields) ~= "table" then error("server.callEvent(nom, champs, annulable) : champs en table", 2) end
  local stored = {}
  for k, v in pairs(fields or {}) do
    if type(k) ~= "string" then error("server.callEvent : noms de champs en texte", 2) end
    stored[k] = custom.store(v, "server.callEvent")
  end
  local data = { fields = stored, cancellable = cancellable == true, cancelled = false, sender = server.plugin and server.plugin.name or "" }
  for _, prio in ipairs(PRIORITY_ORDER) do
    local back = json_decode(custom.call(name, prio, encode(data)))
    if type(back) == "table" then
      data = back
      if type(data.fields) ~= "table" then data.fields = {} end
      data.cancellable = cancellable == true
    end
    for _, h in ipairs(custom.own[name] and custom.own[name][prio] or {}) do h(data) end
  end
  return setmetatable({ _name = name, _spec = { cancellable = cancellable == true }, _data = data }, custom.class)
end

-- ---------------------------------------------------------------------------------------
-- Formulaires : les fenêtres du jeu.
--
--   local menu = server.form("Jeux", "Où veux-tu aller ?")    -- boutons
--   menu:button("BEDWARS\n12 joueurs", "textures/ui/jeux/bedwars")
--   menu:onSubmit(function(joueur, bouton) ... end)           -- bouton : 1, 2, 3…
--   menu:send(joueur)
--
--   server.modal(titre, texte, "Oui", "Non")                  -- deux choix : réponse vraie ou fausse
--   server.customForm(titre)                                  -- champs : :input, :toggle, :slider,
--                                                             -- :dropdown, :label ; réponse = table
-- Un pack de ressources peut changer leur apparence (voir docs/FORMULAIRES.md).
-- ---------------------------------------------------------------------------------------
local Form = {}
Form.__index = Form
Form.__name = "Form"
local forms, forms_listening, forms_count = {}, false, 0

-- Texte JSON d'une valeur Lua simple (texte, nombre, booléen, liste ou table)
local function json(v)
  local t = type(v)
  if t == "string" then
    return '"' .. v:gsub('[%c"\\]', function(c)
      if c == '"' then return '\\"' elseif c == "\\" then return "\\\\" elseif c == "\n" then return "\\n" end
      return string.format("\\u%04x", c:byte())
    end) .. '"'
  elseif t == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return "0" end
    if math.type(v) == "integer" then return tostring(v) end
    return string.format("%.14g", v)
  elseif t == "boolean" then
    return tostring(v)
  elseif t == "table" then
    if #v > 0 or next(v) == nil and getmetatable(v) == "array" then
      local parts = {}
      for i, x in ipairs(v) do parts[i] = json(x) end
      return "[" .. table.concat(parts, ",") .. "]"
    end
    local parts = {}
    for k, x in pairs(v) do
      if type(k) == "string" and not k:match("^_") then parts[#parts + 1] = json(k) .. ":" .. json(x) end
    end
    table.sort(parts)
    return "{" .. table.concat(parts, ",") .. "}"
  end
  return "null"
end
-- server.json.encode(valeur) : texte JSON d'une valeur Lua (une liste vide s'écrit {})
function server.json.encode(v) return json(v) end

local function new_form(kind, title)
  forms_count = forms_count + 1
  local self = setmetatable({ _kind = kind, _title = tostring(title or ""), _content = "", _buttons = {}, _elements = {}, _waiting = 0 }, Form)
  self._id = server.plugin.name .. "#" .. forms_count
  if not forms_listening then
    forms_listening = true
    raw_on("form_response", function(player, id, value)
      local form = forms[id]
      if not form then return end
      form._waiting = form._waiting - 1
      if form._waiting <= 0 then forms[id] = nil end
      local joueur = wrap(tostring(player))
      if value == nil then
        if form._close then form._close(joueur) end
        return
      end
      if not form._submit then return end
      -- La réponse vient du jeu du joueur, qui peut être modifié : elle est vérifiée ici
      -- (bouton qui existe, choix de la liste, curseur dans ses bornes), pour qu'un plugin
      -- (boutique…) ne reçoive jamais un bouton 999 ou un prix négatif
      if form._kind == "form" then
        local b = math.type(value) and math.floor(value) + 1
        if b and b >= 1 and b <= #form._buttons then
          form._submit(joueur, math.tointeger(b) or b)
        elseif form._close then
          form._close(joueur)
        end
      elseif form._kind == "modal" then
        form._submit(joueur, value == true)
      else
        -- Une valeur par champ, dans l'ordre (nil pour un texte) ; aussi par nom de champ
        local out = {}
        if type(value) ~= "table" then
          if form._close then form._close(joueur) end
          return
        end
        for i, e in ipairs(form._elements) do
          local v = value[i]
          if e.type == "label" then
            v = nil
          elseif e.type == "dropdown" then
            v = math.type(v) and math.floor(v) + 1 or nil
            if v and (v < 1 or v > #e.options) then v = nil end
            v = v and (math.tointeger(v) or v) or (#e.options > 0 and e.default + 1 or nil)
          elseif e.type == "toggle" then
            v = v == true
          elseif e.type == "slider" then
            v = (math.type(v) and v == v) and v or e.default
            if v < e.min then v = e.min elseif v > e.max then v = e.max end
          elseif e.type == "input" then
            if type(v) ~= "string" then v = "" end
          end
          if type(v) == "number" and v == math.floor(v) then v = math.tointeger(v) or v end
          out[i] = v
          if e._name then out[e._name] = v end
        end
        form._submit(joueur, out)
      end
    end)
  end
  return self
end

-- Formulaire à boutons.
function server.form(title, content)
  local f = new_form("form", title)
  f._content = tostring(content or "")
  return f
end

-- Formulaire à deux choix : la réponse est vraie pour le premier, fausse pour le second.
function server.modal(title, content, yes, no)
  local f = new_form("modal", title)
  f._content = tostring(content or "")
  f._yes, f._no = tostring(yes or "Oui"), tostring(no or "Non")
  return f
end

-- Formulaire à champs.
function server.customForm(title)
  return new_form("custom_form", title)
end

local function need(self, kind, what)
  if self._kind ~= kind then error(what .. " : réservé à " .. (kind == "form" and "server.form" or "server.customForm"), 3) end
end

function Form:setTitle(text) self._title = tostring(text) return self end
function Form:setContent(text) self._content = tostring(text) return self end
-- Largeur (en octets) de la partie droite d'une ligne, convenue avec les packs de l'éditeur de
-- menus : elle est mise en tête du texte, complétée jusqu'à 16 octets, et le pack l'affiche à part.
local RIGHT = 16
local function right_part(text)
  text = tostring(text)
  if #text > RIGHT then
    local cut = RIGHT
    -- ne pas couper un caractère accentué (octets de suite : 0x80 à 0xBF)
    while cut > 0 and text:byte(cut + 1) and text:byte(cut + 1) >= 0x80 and text:byte(cut + 1) < 0xC0 do cut = cut - 1 end
    text = text:sub(1, cut)
  end
  -- pas de « § » orphelin en fin (son code de couleur aurait été coupé)
  if text:sub(-2) == "\194\167" then text = text:sub(1, -3) end
  -- Complément invisible : des « §r » (3 octets, sans largeur), puis 0 à 2 espaces. Avec des
  -- espaces seuls, le texte était décalé dans son cadre (vu en jeu : prix collés à droite).
  local n = RIGHT - #text
  return text .. string.rep("\194\167r", n // 3) .. string.rep(" ", n % 3)
end

-- Un bouton, avec une image facultative : chemin du jeu ou d'un pack (« textures/ui/… »)
-- ou adresse web (« https://… »). `droite` : texte du cadre de droite d'une ligne, pour un
-- style « liste » de l'éditeur de menus (16 octets au plus). Renvoie son numéro.
function Form:button(text, image, right)
  need(self, "form", "formulaire:button")
  local b = { text = (right ~= nil and right_part(right) or "") .. tostring(text) }
  if image then
    image = tostring(image)
    b.image = { type = image:match("^https?://") and "url" or "path", data = image }
  end
  table.insert(self._buttons, b)
  return #self._buttons
end
local function element(self, e, name)
  need(self, "custom_form", "formulaire:" .. e.type)
  e._name = name
  table.insert(self._elements, e)
  return #self._elements
end
function Form:label(text) return element(self, { type = "label", text = tostring(text) }) end
function Form:input(text, placeholder, default, name)
  return element(self, { type = "input", text = tostring(text), placeholder = tostring(placeholder or ""), default = tostring(default or "") }, name)
end
function Form:toggle(text, default, name)
  return element(self, { type = "toggle", text = tostring(text), default = default == true }, name)
end
function Form:slider(text, min, max, step, default, name)
  min, max = tonumber(min) or 0, tonumber(max) or 100
  return element(self, { type = "slider", text = tostring(text), min = min, max = max, step = tonumber(step) or 1, default = tonumber(default) or min }, name)
end
function Form:dropdown(text, options, default, name)
  local list = {}
  for i, o in ipairs(options or {}) do list[i] = tostring(o) end
  return element(self, { type = "dropdown", text = tostring(text), options = list, default = math.max(0, (tonumber(default) or 1) - 1) }, name)
end
function Form:onSubmit(fn) self._submit = fn return self end
function Form:onClose(fn) self._close = fn return self end

-- Description du formulaire dans le format du jeu.
function Form:toJson()
  if self._kind == "form" then
    local buttons = self._buttons
    if #buttons == 0 then return '{"type":"form","title":' .. json(self._title) .. ',"content":' .. json(self._content) .. ',"buttons":[]}' end
    return '{"type":"form","title":' .. json(self._title) .. ',"content":' .. json(self._content) .. ',"buttons":' .. json(buttons) .. '}'
  elseif self._kind == "modal" then
    return '{"type":"modal","title":' .. json(self._title) .. ',"content":' .. json(self._content) .. ',"button1":' .. json(self._yes) .. ',"button2":' .. json(self._no) .. '}'
  end
  local parts = {}
  for i, e in ipairs(self._elements) do
    local copy = {}
    for k, v in pairs(e) do if k ~= "_name" then copy[k] = v end end
    parts[i] = json(copy)
  end
  return '{"type":"custom_form","title":' .. json(self._title) .. ',"content":[' .. table.concat(parts, ",") .. ']}'
end

-- Ouvre le formulaire chez un joueur (objet joueur ou pseudo).
function Form:send(player)
  local name = type(player) == "table" and player.name or tostring(player)
  forms[self._id] = self
  self._waiting = self._waiting + 1
  modify("form", self._id, "send", name .. "\t" .. self:toJson())
end


-- (Planificateur et AsyncTask : leurs variables restent dans ce bloc, sauf ces deux-là.)
local scheduler, module_tables   -- module_tables : fichiers chargés par require
do
-- ---------------------------------------------------------------------------------------
-- Tâches planifiées, comme le TaskScheduler de PocketMine. Les durées se comptent en ticks,
-- vingt par seconde.
--
--   local Annonce = class(Task)
--   function Annonce:onRun() server.broadcast("Pensez à voter !") end
--   local handler = self:getScheduler():scheduleRepeatingTask(Annonce(), 20 * 600)
--   handler:cancel()
--
--   self:getScheduler():scheduleDelayedTask(ClosureTask(function() ... end), 40)
--
-- Une simple fonction est acceptée à la place de la tâche (comme une ClosureTask). Elle
-- reçoit son TaskHandler, pour pouvoir s'arrêter d'elle-même.
Task = class()
-- À redéfinir : le travail de la tâche.
function Task:onRun() end
-- Appelée quand la tâche est annulée (handler:cancel() ou cancelAllTasks()).
function Task:onCancel() end
function Task:getHandler() return rawget(self, "_handler") end
function Task:getTaskId()
  local h = rawget(self, "_handler")
  return h and h:getTaskId() or -1
end
function Task:getName() return "Task" end

ClosureTask = class(Task)
function ClosureTask:init(fn)
  if type(fn) ~= "function" then error("ClosureTask(fonction) : la fonction manque", 3) end
  self._fn = fn
end
function ClosureTask:onRun() return self._fn(self:getHandler()) end
function ClosureTask:getName() return "ClosureTask" end

local TaskHandler = {}
TaskHandler.__index = TaskHandler
local scheduled = {}     -- handler -> true, les tâches en attente
local next_task_id = 0
function TaskHandler:getTask() return self.task end
function TaskHandler:getTaskId() return self.id end
function TaskHandler:getDelay() return self.delay end
function TaskHandler:getPeriod() return self.period end
function TaskHandler:isDelayed() return self.delay > 0 end
function TaskHandler:isRepeating() return self.period > 0 end
function TaskHandler:isCancelled() return self.cancelled end
function TaskHandler:getOwnerName() return server.plugin.name end
function TaskHandler:getTaskName() return self.task:getName() end
-- Annule la tâche : elle ne tournera plus, et sa méthode onCancel est appelée.
function TaskHandler:cancel()
  if self.cancelled then return end
  self.cancelled = true
  scheduled[self] = nil
  self.task:onCancel()
end
-- Fin normale d'une tâche à un coup : plus en attente, sans onCancel.
local function finish(handler)
  handler.cancelled = true
  scheduled[handler] = nil
end

-- Nombre de ticks entier, au moins `min`. Erreur si ce n'est pas un nombre.
local function ticks_of(ticks, min, what)
  ticks = tonumber(ticks)
  if not ticks or ticks ~= ticks or ticks == math.huge or ticks < min then
    error(what .. " : un nombre de ticks d'au moins " .. min .. " est attendu (20 ticks par seconde)", 3)
  end
  return math.floor(ticks + 0.5)
end
local function task_of(task, what)
  if type(task) == "function" then return ClosureTask(task) end
  if type(task) ~= "table" or type(task.is) ~= "function" or not task:is(Task) then
    error(what .. " : une tâche est attendue (un objet d'une classe héritée de Task, ClosureTask(fonction) ou une fonction)", 3)
  end
  local h = rawget(task, "_handler")
  if h and not h.cancelled then
    error(what .. " : cette tâche est déjà planifiée (tâche n°" .. h.id .. ")", 3)
  end
  return task
end
-- Lance `task` après `delay` ticks (au moins un : le tick suivant), puis tous les `period`
-- ticks si `period` > 0. Chaque passage planifie le suivant : une tâche annulée s'arrête là.
local function add_task(task, delay, period)
  next_task_id = next_task_id + 1
  local handler = setmetatable({ task = task, id = next_task_id, delay = delay, period = period, cancelled = false }, TaskHandler)
  rawset(task, "_handler", handler)
  scheduled[handler] = true
  local function run()
    if handler.cancelled then return end
    if period > 0 then
      raw_after(period, run)
    else
      finish(handler)
    end
    task:onRun()
  end
  raw_after(math.max(1, delay), run)
  return handler
end

scheduler = {}
-- Au tick suivant.
function scheduler:scheduleTask(task)
  return add_task(task_of(task, "scheduleTask"), 0, 0)
end
-- Une fois, dans `delay` ticks.
function scheduler:scheduleDelayedTask(task, delay)
  task = task_of(task, "scheduleDelayedTask")
  return add_task(task, ticks_of(delay, 1, "scheduleDelayedTask"), 0)
end
-- Tous les `period` ticks, en commençant au tick suivant.
function scheduler:scheduleRepeatingTask(task, period)
  task = task_of(task, "scheduleRepeatingTask")
  return add_task(task, 0, ticks_of(period, 1, "scheduleRepeatingTask"))
end
-- Dans `delay` ticks, puis tous les `period` ticks.
function scheduler:scheduleDelayedRepeatingTask(task, delay, period)
  task = task_of(task, "scheduleDelayedRepeatingTask")
  return add_task(task, ticks_of(delay, 1, "scheduleDelayedRepeatingTask"), ticks_of(period, 1, "scheduleDelayedRepeatingTask"))
end
-- Annule toutes les tâches du plugin.
function scheduler:cancelAllTasks()
  local all = {}
  for h in pairs(scheduled) do all[#all + 1] = h end
  table.sort(all, function(a, b) return a.id < b.id end)
  for _, h in ipairs(all) do h:cancel() end
end
-- Vrai si la tâche attend de tourner.
function scheduler:isQueued(task)
  local h = type(task) == "table" and rawget(task, "_handler")
  return h and scheduled[h] == true or false
end
-- Le planificateur, aussi pour les plugins écrits sans PluginBase.
function server.getScheduler() return scheduler end

-- ---------------------------------------------------------------------------------------
-- Tâches asynchrones, comme les AsyncTask de PocketMine : onRun tourne sur un autre fil,
-- dans un Lua à part qui ne voit que le fichier de la tâche et ses champs (ni `server`, ni
-- joueurs, ni monde) ; onCompletion et onProgressUpdate reviennent sur le fil du plugin.
--
--   -- src/taches/premiers.lua
--   local Premiers = class(AsyncTask)
--   function Premiers:init(max, joueur) self.max = max ; self:storeLocal("joueur", joueur) end
--   function Premiers:onRun() ... self:publishProgress(50) ... self:setResult(n) end
--   function Premiers:onCompletion() self:fetchLocal("joueur"):sendMessage(self:getResult() .. " nombres premiers") end
--   return Premiers
--
--   -- src/main.lua
--   local Premiers = require("taches.premiers")
--   server.getAsyncPool():submitTask(Premiers(1000000, joueur))
--
-- Les champs de la tâche (self.max) partent sur l'autre fil : textes, nombres, vrai/faux et
-- tables de ces valeurs. Un joueur, une fonction ou un objet reste ici, avec storeLocal.
AsyncTask = class()
local async_info = setmetatable({}, { __mode = "k" })   -- tâche -> son état sur ce fil
local async_running = {}                                -- numéro -> tâche
local async_pending, async_polling = 0, false
local real_pcall = pcall
local function info_of(task)
  local i = async_info[task]
  if not i then i = { locals = {} } ; async_info[task] = i end
  return i
end
-- À redéfinir : sur le fil de travail.
function AsyncTask:onRun() end
-- À redéfinir : sur le fil du plugin, quand onRun est fini.
function AsyncTask:onCompletion() end
-- À redéfinir : sur le fil du plugin, pour chaque publishProgress.
function AsyncTask:onProgressUpdate(progress) end
-- À redéfinir : sur le fil du plugin, si onRun a échoué (l'erreur est déjà au journal).
function AsyncTask:onError() end
function AsyncTask:getResult() return info_of(self).result end
function AsyncTask:hasResult() return info_of(self).has == true end
function AsyncTask:setResult(value) local i = info_of(self) ; i.result, i.has = value, true end
function AsyncTask:isFinished() return info_of(self).finished == true end
function AsyncTask:isCrashed() return info_of(self).crashed == true end
function AsyncTask:getTaskId() return info_of(self).id or -1 end
function AsyncTask:publishProgress()
  error("publishProgress : seulement dans onRun, sur le fil de travail", 2)
end
-- Garde une valeur sur le fil du plugin (un joueur, une fonction…), à reprendre dans
-- onCompletion ou onProgressUpdate.
function AsyncTask:storeLocal(key, value) info_of(self).locals[key] = value end
function AsyncTask:fetchLocal(key)
  local v = info_of(self).locals[key]
  if v == nil then error("fetchLocal : rien n'est gardé sous « " .. tostring(key) .. " »", 2) end
  return v
end

-- Vérifie qu'une valeur peut partir sur un autre fil.
local function plain(v, path, depth)
  local t = type(v)
  if t == "string" or t == "number" or t == "boolean" then return end
  if t == "table" and getmetatable(v) == nil and depth < 32 then
    for k, x in pairs(v) do
      local tk = type(k)
      if tk ~= "string" and tk ~= "number" then
        error("submitTask : le champ « " .. path .. " » a une clé de type " .. tk, 4)
      end
      plain(x, path .. "." .. tostring(k), depth + 1)
    end
    return
  end
  error("submitTask : le champ « " .. path .. " » (" .. t .. ") ne peut pas partir sur un autre fil :"
    .. " gardez-le avec self:storeLocal(clé, valeur) et reprenez-le avec self:fetchLocal(clé)", 4)
end
local function decode(text)
  local f = real_load("return " .. text, "=asynctask", "t", {})
  if not f then return nil end
  local ok, v = real_pcall(f)
  if ok then return v end
end
-- Appelle une méthode de la tâche ; son erreur va au journal sans arrêter les autres. Une
-- limite du serveur (temps, mémoire) n'est pas étouffée.
local function call(task, method, ...)
  local ok, e = real_pcall(task[method], task, ...)
  if not ok then
    if r_type(e) == "string" and s_sub(e, 1, 15) == "basalt: limite " then error(e, 0) end
    server.warn("AsyncTask " .. method .. " : " .. tostring(e))
  end
end
local function poll()
  if async_pending <= 0 then async_polling = false return end
  raw_after(1, poll)
  while true do
    local id, kind, text = raw_async_take()
    if not id then break end
    local task = async_running[id]
    if task then
      local i = info_of(task)
      if kind == "p" then
        call(task, "onProgressUpdate", decode(text))
      else
        async_running[id] = nil
        async_pending = async_pending - 1
        i.finished = true
        if kind == "d" then
          if text ~= "" then i.result, i.has = decode(text), true end
          call(task, "onCompletion")
        else
          i.crashed = true
          server.warn("AsyncTask n°" .. id .. " a échoué : " .. tostring(text))
          call(task, "onError")
        end
      end
    end
  end
end

local async_pool = {}
-- Envoie la tâche sur un fil de travail ; rend son numéro.
function async_pool:submitTask(task)
  if type(task) ~= "table" or type(task.is) ~= "function" or not task:is(AsyncTask) then
    error("submitTask(tâche) : un objet d'une classe héritée de AsyncTask est attendu", 2)
  end
  local i = info_of(task)
  if i.id then error("submitTask : cette tâche a déjà été soumise (n°" .. i.id .. ")", 2) end
  local cls, module = getmetatable(task), nil
  for name, value in pairs(module_tables or {}) do
    if value == cls then module = name break end
  end
  if not module then
    error("submitTask : la classe de la tâche doit être rendue par son propre fichier de src/"
      .. " (return MaTache), chargé avec require : c'est ce fichier que lit l'autre fil", 2)
  end
  local fields = {}
  for k, v in pairs(task) do
    if type(k) ~= "string" and type(k) ~= "number" then
      error("submitTask : une clé de type " .. type(k) .. " ne peut pas partir sur un autre fil", 2)
    end
    plain(v, tostring(k), 0)
    fields[k] = v
  end
  local id, why = raw_async(module, serialize(fields, "", 0))
  if not id then error("submitTask : " .. tostring(why), 2) end
  i.id = id
  async_running[id] = task
  async_pending = async_pending + 1
  if not async_polling then
    async_polling = true
    raw_after(1, poll)
  end
  return id
end
-- Nombre de fils de travail.
function async_pool:getSize() return raw_async_size() end
-- Tâches soumises par le plugin et pas encore finies.
function async_pool:getTaskCount() return async_pending end
function server.getAsyncPool() return async_pool end
end

if not protected then
  -- Plugin de confiance : le require normal de Lua, qui cherche d'abord dans src/
  package.path = src .. "?.lua;" .. src .. "?/init.lua;" .. package.path
  module_tables = package.loaded
  return
end

-- À partir d'ici : plugin protégé.

-- Chargement des propres fichiers du plugin, dans src/ : require("config") lit
-- src/config.lua, require("outils.texte") lit src/outils/texte.lua. Texte Lua uniquement.
local loaded = {}
module_tables = loaded
local standard = { string = string, table = table, math = math, utf8 = utf8, coroutine = coroutine }
-- require limité aux fichiers du plugin (et aux bibliothèques standard autorisées).
local function own_require(name)
  name = tostring(name)
  if standard[name] then return standard[name] end
  if loaded[name] ~= nil then return loaded[name] end
  if not s_match(name, "^[%w_%-%.]+$") or s_find(name, "..", 1, true) then
    error("basalt: require refusé : " .. name, 2)
  end
  local path = src .. s_gsub(name, "%.", "/") .. ".lua"
  local f, err = real_loadfile(path, "t", _G)
  if not f then error("basalt: require : « " .. name .. " » introuvable dans src/ (" .. tostring(err) .. ")", 2) end
  local result = f(name)
  if result == nil then result = true end
  loaded[name] = result
  return result
end

-- Les dépassements de limites ne peuvent pas être interceptés par le plugin
local real_pcall, real_xpcall, real_error, real_resume = pcall, xpcall, error, coroutine.resume
local pack, unpack = table.pack, table.unpack
-- Erreur levée par une limite du serveur (temps, mémoire) ? Passe par `r_type`/`s_sub`
-- (copies hors de portée du plugin) : sinon un plugin redéfinissant la globale `type` faisait
-- toujours répondre « non » ici, et `safe_pcall` ne relançait plus l'erreur de limite — le
-- plugin pouvait alors boucler à l'infini (`while true do pcall(...) end`) sans jamais être
-- interrompu ni désactivé, et le serveur ne pouvait plus s'arrêter proprement.
local function limit(e)
  return r_type(e) == "string" and s_sub(e, 1, 15) == "basalt: limite "
end
-- pcall qui laisse passer les erreurs de limite : un plugin ne peut pas les étouffer.
local function safe_pcall(f, ...)
  local r = pack(real_pcall(f, ...))
  if not r[1] and limit(r[2]) then real_error(r[2], 0) end
  return unpack(r, 1, r.n)
end
-- Même chose pour xpcall : le gestionnaire d'erreur ne voit pas les erreurs de limite.
local function safe_xpcall(f, handler, ...)
  local r = pack(real_xpcall(f, function(e)
    if limit(e) then return e end
    return handler(e)
  end, ...))
  if not r[1] and limit(r[2]) then real_error(r[2], 0) end
  return unpack(r, 1, r.n)
end
coroutine.resume = function(co, ...)
  local r = pack(real_resume(co, ...))
  if not r[1] and limit(r[2]) then real_error(r[2], 0) end
  return unpack(r, 1, r.n)
end
-- Coroutines du serveur (voir « Requêtes sans attente »). `launch` est ce que le serveur
-- appelle pour chaque écouteur, commande et minuterie : la fonction tourne dans une coroutine,
-- et ce qu'elle rend est rendu si elle finit sans pause.
local co_create, co_status = coroutine.create, coroutine.status
local function launch(fn, ...)
  local co = co_create(fn)
  own_coroutines[co] = true
  local r = pack(real_resume(co, ...))
  if not r[1] then real_error(r[2], 0) end
  if co_status(co) == "dead" then return unpack(r, 2, r.n) end
end
wake = function(co, ...)
  local ok, err = real_resume(co, ...)
  if not ok then
    if limit(err) then real_error(err, 0) end
    server.warn("suite d'une requête de base de données : " .. tostring(err))
  end
end
-- Appelée à chaque tick tant que des réponses sont attendues
local function resume_answered()
  while true do
    local r = db_take()
    if r == "" then return end
    local ticket = "T" .. s_format("%d", (s_unpack("<i8", r)))
    local co = db_waiters[ticket]
    db_waiters[ticket] = nil
    if co then wake(co, s_sub(r, 9)) end
  end
end
-- Plugin écrit comme une classe, à la façon de PocketMine : le fichier principal rend une
-- classe héritée de PluginBase.
--   local Main = class(PluginBase)
--   function Main:onEnable()
--     self:getServer():getPluginManager():registerEvents(Accueil(self), self)
--   end
--   return Main
-- Le serveur en crée l'objet, appelle onLoad, puis onEnable et onDisable le moment venu.
--
-- Les commandes sont des objets d'une classe héritée de Command (plus bas), inscrits par
-- self:getServer():getCommandMap():register(MaCommande(self)).
--
-- Les événements, eux, vont dans un écouteur : une classe héritée de Listener, dont un objet
-- est inscrit par registerEvents. Le plugin lui-même n'en écoute aucun.
--   local Accueil = class(Listener)
--   function Accueil:onPlayerJoin(event) … end
PluginBase = class()
Listener = class()
local function a_listener(object, level)
  if type(object) ~= "table" or getmetatable(object) == class_meta or not is_a(object, Listener) then
    error("registerEvents : un écouteur est attendu, c'est-à-dire un objet d'une classe héritée de Listener (local Accueil = class(Listener), puis Accueil())", level + 1)
  end
  return object
end
local main_object
local console = setmetatable({}, { __index = {
  getName = function() return "CONSOLE" end,
  sendMessage = function(_, text) server.log(tostring(text)) end,
  isPlayer = function() return false end,
  hasPermission = function() return true end,
} })
local logger = {}
for _, level in ipairs({ "info", "notice", "debug" }) do
  logger[level] = function(_, text) server.log(tostring(text)) end
end
for _, level in ipairs({ "warning", "error", "critical", "alert", "emergency" }) do
  logger[level] = function(_, text) server.warn(tostring(text)) end
end
local description = {
  getName = function() return server.plugin.name end,
  getVersion = function() return server.plugin.version end,
  getDescription = function() return server.plugin.description end,
  getAuthors = function() return server.plugin.authors end,
  getWebsite = function() return server.plugin.website end,
  getDepend = function() return server.plugin.depend end,
}
-- ---------------------------------------------------------------------------------------
-- Commandes : une classe par commande, avec les arguments du jeu.
--
--   local Soin = class(Command)
--   function Soin:init(plugin)
--     Command.init(self, "soin", "Soigne un joueur")
--     self:setPermission("monplugin.soin")              -- aux opérateurs par défaut
--     self:addOverload(Arg.player("joueur"), Arg.int("points"):optional())
--     self:addOverload(Arg.enum("mode", { "tous", "moi" }))
--   end
--   function Soin:execute(sender, args)
--     -- args.joueur, args.points (un nombre), ou args.mode selon la forme tapée
--   end
--
-- Chaque addOverload décrit une forme de la commande : le jeu la propose et la complète
-- pendant la frappe. À l'exécution, la forme qui correspond à ce qui a été tapé est choisie
-- et ses arguments sont rendus par leur nom, déjà convertis (un int est un nombre). Si
-- aucune ne correspond, l'usage est rappelé et execute n'est pas appelée.
Arg, Command = {}, class()
local ArgSpec = {}
ArgSpec.__index = ArgSpec
function ArgSpec:optional()
  self.needed = false
  return self
end
local function arg_kind(kind)
  return function(name)
    if type(name) ~= "string" or not s_match(name, "^[%w_]+$") then error("Arg." .. kind .. "(nom) : nom fait de lettres, chiffres et _", 2) end
    return setmetatable({ name = name, kind = kind, needed = true }, ArgSpec)
  end
end
-- Un mot ; un nombre entier ; un nombre ; un joueur ; tout le reste de la ligne ; un bloc, un
-- objet ou un biome du jeu (proposés pendant la frappe)
Arg.string, Arg.int, Arg.float, Arg.player = arg_kind("string"), arg_kind("int"), arg_kind("float"), arg_kind("player")
Arg.text, Arg.block, Arg.item, Arg.biome = arg_kind("text"), arg_kind("block"), arg_kind("item"), arg_kind("biomes")
-- Un choix parmi des mots : Arg.enum("mode", { "on", "off" })
function Arg.enum(name, choices)
  local spec = arg_kind("enum")(name)
  if type(choices) ~= "table" or #choices == 0 then error("Arg.enum(nom, { choix… })", 2) end
  spec.choices = {}
  for i, choice in ipairs(choices) do
    if type(choice) ~= "string" or not s_match(choice, "^[%w_%-]+$") then error("Arg.enum : choix fait de lettres, chiffres, _ et -", 2) end
    spec.choices[i] = choice
  end
  return spec
end
-- Un type d'argument à soi : ce que le jeu propose (un type de base, ou des choix), et une
-- fonction qui transforme le mot tapé en la valeur voulue (nil : le mot ne convient pas).
--   local Kit = Arg.type({
--     choices = { "guerrier", "archer" },                 -- ou base = "int", "player"…
--     parse = function(mot, sender) return kits[mot] end,  -- execute reçoit le kit lui-même
--   })
--   self:addOverload(Kit("kit"), Arg.player("joueur"):optional())
-- Un type à choix peut changer en cours de route : Kit:setChoices({ "guerrier", "mage" })
-- remplace ses mots dans toutes les commandes qui l'emploient, et le jeu des joueurs
-- connectés reçoit la nouvelle liste.
local refresh_commands
local ArgType = {}
ArgType.__index = ArgType
ArgType.__call = function(self, name)
  local spec = self.make(name)
  spec.parse, spec.owner = self.parse, self
  if self.choices then spec.choices = self.choices end
  return spec
end
function ArgType:getChoices() return self.choices end
function ArgType:setChoices(choices)
  if not self.choices then error("setChoices : ce type n'a pas de choix (il a été créé avec base = …)", 2) end
  local checked = Arg.enum("essai", choices).choices
  for i = #self.choices, 1, -1 do self.choices[i] = nil end
  for i, choice in ipairs(checked) do self.choices[i] = choice end
  refresh_commands(self)
end
function Arg.type(definition)
  if type(definition) ~= "table" then error("Arg.type({ base = ..., choices = ..., parse = fonction })", 2) end
  local parse = definition.parse
  if parse ~= nil and type(parse) ~= "function" then error("Arg.type : parse doit être une fonction (mot, sender)", 2) end
  local base = definition.base or "string"
  local made = setmetatable({ parse = parse }, ArgType)
  if definition.choices then
    made.choices = Arg.enum("essai", definition.choices).choices
    made.make = function(name) return Arg.enum(name, made.choices) end
  else
    made.make = Arg[base == "biomes" and "biome" or base]
    if type(made.make) ~= "function" or base == "type" or base == "enum" then
      error("Arg.type : base inconnue « " .. tostring(base) .. " » (string, int, float, player, text, block, item, biome)", 2)
    end
  end
  return made
end
function Command:init(name, description)
  if type(name) ~= "string" or not s_match(name, "^[%w_%-]+$") then error("Command.init(self, nom, description) : nom fait de lettres, chiffres, _ et -", 2) end
  self.name = s_lower(name)
  self.description = tostring(description or "")
  self.overloads = {}
end
function Command:getName() return self.name end
function Command:getDescription() return self.description end
function Command:getPermission() return self.permission end
function Command:setDescription(text) self.description = tostring(text or "") end
-- À qui la permission est donnée quand rien d'autre n'est réglé : "op" (par défaut),
-- "true" (tout le monde), "false" (personne), "notop"
function Command:setPermission(node, default)
  if type(node) ~= "string" or node == "" then error("commande:setPermission(permission, défaut)", 2) end
  self.permission, self.permission_default = node, tostring(default == nil and "op" or default)
end
function Command:addOverload(...)
  if not self.overloads then error("appelez Command.init(self, nom, description) avant addOverload", 2) end
  local list, optional, n = { ... }, false, select("#", ...)
  for i = 1, n do
    local a = list[i]
    if getmetatable(a) == ArgType then error("commande:addOverload : donnez un nom à l'argument — Kit(\"kit\"), pas Kit", 2) end
    if getmetatable(a) ~= ArgSpec then error("commande:addOverload : des arguments attendus (Arg.int(\"nombre\"), Arg.player(\"joueur\")…)", 2) end
    if a.kind == "text" and i < n then error("commande:addOverload : Arg.text prend tout le reste de la ligne, il doit venir en dernier", 2) end
    if optional and a.needed then error("commande:addOverload : un argument obligatoire ne peut pas suivre un argument facultatif", 2) end
    optional = optional or not a.needed
  end
  self.overloads[#self.overloads + 1] = list
end
-- La forme écrite comme le jeu l'attend : « /soin <joueur:player> [points:int] »
local function overload_text(name, overload)
  local parts = { "/" .. name }
  for _, a in ipairs(overload) do
    local kind = a.kind == "enum" and t_concat(a.choices, "|") or a.kind
    local inner = a.kind == "string" and a.name or (a.name .. ":" .. kind)
    parts[#parts + 1] = a.needed and ("<" .. inner .. ">") or ("[" .. inner .. "]")
  end
  return t_concat(parts, " ")
end
function Command:getUsage()
  local forms = {}
  for i, overload in ipairs(self.overloads or {}) do forms[i] = overload_text(self.name, overload) end
  if #forms == 0 then return "/" .. tostring(self.name) end
  return t_concat(forms, " | ")
end
-- Les mots tapés rangés selon une forme, ou nil s'ils n'y correspondent pas
local function match_overload(overload, words, sender)
  local args, at = { raw = words }, 1
  for _, a in ipairs(overload) do
    local word = words[at]
    if word == nil then
      if a.needed then return nil end
    else
      local value
      if a.kind == "int" then value = math.tointeger(tonumber(word))
      elseif a.kind == "float" then value = tonumber(word)
      elseif a.kind == "text" then
        value = t_concat(words, " ", at)
        at = #words
      elseif a.kind == "enum" then
        for _, choice in ipairs(a.choices) do
          if s_lower(choice) == s_lower(word) then value = choice end
        end
      else value = word end
      if value ~= nil and a.parse then value = a.parse(value, sender) end
      if value == nil then return nil end
      args[a.name] = value
      args[#args + 1] = value
      at = at + 1
    end
  end
  if words[at] ~= nil then return nil end
  return args
end
local function run_command(command, words, player)
  local sender = player or console
  local overloads = command.overloads or {}
  if #overloads == 0 then return command:execute(sender, { raw = words, table.unpack(words) }) end
  for _, overload in ipairs(overloads) do
    local args = match_overload(overload, words, sender)
    if args then return command:execute(sender, args) end
  end
  sender:sendMessage("§cUsage : " .. s_gsub(command:getUsage(), " | ", "\n§cou : "))
end
local command_decl = server._cmddecl
server._cmddecl = nil
local registered_commands = {}
local command_map = {
  register = function(_, command)
    if type(command) ~= "table" or getmetatable(command) == class_meta or not is_a(command, Command) then
      error("getCommandMap():register : une commande est attendue, c'est-à-dire un objet d'une classe héritée de Command (local Soin = class(Command), puis Soin())", 2)
    end
    if type(command.name) ~= "string" then error("getCommandMap():register : la commande n'a pas de nom (appelez Command.init(self, nom, description) dans son init)", 2) end
    if type(command.execute) ~= "function" then error("getCommandMap():register : la commande « " .. command.name .. " » n'a pas de méthode execute(sender, args)", 2) end
    command_decl(command.name, command.description, command:getUsage(), command.permission or "", command.permission_default or "op")
    registered_commands[command.name] = command
    server.command(command.name, command.description, function(words, player)
      return run_command(command, words, player)
    end)
    return command
  end,
  getCommand = function(_, name) return registered_commands[s_lower(tostring(name))] end,
}
function server.getCommandMap() return command_map end
-- Refait la fiche des commandes qui emploient ce type d'argument
refresh_commands = function(owner)
  for _, command in pairs(registered_commands) do
    local uses = false
    for _, overload in ipairs(command.overloads or {}) do
      for _, a in ipairs(overload) do uses = uses or a.owner == owner end
    end
    if uses then
      command_decl(command.name, command.description, command:getUsage(), command.permission or "", command.permission_default or "op")
    end
  end
end

local plugin_manager = {
  registerEvents = function(_, listener) return server.registerEvents(a_listener(listener, 2)) end,
  getPlugin = function(_, name) return (main_object and name == server.plugin.name) and main_object or nil end,
}
function server.getPluginManager() return plugin_manager end
local Config = {}
Config.__index = Config
function Config:get(key, default)
  local v = self[key]
  if v == nil then return default end
  return v
end
-- « a.b.c » : une valeur dans des sections imbriquées
function Config:getNested(path, default)
  local v = self
  for part in s_gmatch(tostring(path), "[^%.]+") do
    if type(v) ~= "table" then v = nil break end
    v = v[part]
  end
  -- (ou une clé écrite d'un seul tenant dans le fichier : « prix.pain: 3 »)
  if v == nil then v = rawget(self, path) end
  if v == nil then return default end
  return v
end
function Config:exists(key) return self[key] ~= nil end
function Config:getAll() return self end
function PluginBase:getName() return server.plugin.name end
function PluginBase:getDescription() return description end
function PluginBase:getLogger() return logger end
function PluginBase:getServer() return server end
function PluginBase:getScheduler() return scheduler end
function PluginBase:getDataFolder() return server.getDataFolder() end
function PluginBase:isEnabled() return true end
function PluginBase:registerEvents(listener) return server.registerEvents(a_listener(listener, 2)) end
function PluginBase:registerCommand(command) return command_map:register(command) end
function PluginBase:saveDefaultConfig() return server.saveDefaultConfig() end
function PluginBase:saveResource(name, replace) return server.saveResource(name, replace) end
-- Les réglages de config.yml (lus une fois ; reloadConfig les relit)
function PluginBase:getConfig()
  local config = rawget(self, "_config")
  if not config then
    config = setmetatable(server.getConfig(), Config)
    rawset(self, "_config", config)
  end
  return config
end
function PluginBase:reloadConfig() rawset(self, "_config", nil) end
-- L'objet du plugin, depuis n'importe quel fichier : Main.getInstance()
function PluginBase.getInstance() return main_object end
local function adopt(returned)
  if type(returned) ~= "table" or getmetatable(returned) ~= class_meta or returned == PluginBase then return end
  local base = returned
  while base and base ~= PluginBase do base = rawget(base, "super") end
  if not base then return end
  main_object = returned()
  -- Un événement écrit dans le plugin ne serait jamais appelé : mieux vaut le dire
  for key in pairs(methods_of(main_object)) do
    if key == "onCommand" then
      server.warn("« onCommand » n'existe plus : une commande est un objet d'une classe héritée de Command, inscrit par self:getServer():getCommandMap():register(MaCommande(self)). Cette méthode ne sera pas appelée.")
    elseif s_match(key, "^on%u") and key ~= "onLoad" and key ~= "onEnable" and key ~= "onDisable" then
      server.warn("« " .. key .. " » est écrit dans la classe du plugin : les événements vont dans un écouteur (une classe héritée de Listener, inscrite par registerEvents). Cette méthode ne sera pas appelée.")
    end
  end
  if main_object.onLoad then main_object:onLoad() end
  server.registerEvents({
    onEnable = main_object.onEnable and function() return main_object:onEnable() end or nil,
    onDisable = main_object.onDisable and function() return main_object:onDisable() end or nil,
  })
end
server._hooks(launch, resume_answered, adopt)
server._hooks = nil
-- Lance une fonction dans une coroutine du serveur, tout de suite : utile au chargement du
-- plugin, pour que ses requêtes à MySQL ou MongoDB n'attendent pas sur place.
function server.async(fn, ...)
  if type(fn) ~= "function" then error("server.async(fonction)", 2) end
  return launch(fn, ...)
end
string.dump = nil

-- Liste blanche : tout ce qui n'est pas ici est retiré
local keep = {
  server = true, string = true, table = true, math = true, utf8 = true, coroutine = true, class = true, PluginBase = true, Listener = true, Task = true, ClosureTask = true, AsyncTask = true, Command = true, Arg = true,
  pairs = true, ipairs = true, next = true, select = true, type = true,
  tostring = true, tonumber = true, error = true, assert = true,
  setmetatable = true, getmetatable = true,
  rawget = true, rawset = true, rawequal = true, rawlen = true,
  _G = true, _VERSION = true,
  EventPriority = true, EntityDamageEvent = true, PlayerInteractEvent = true, GameMode = true, TextFormat = true,
}
--@vanilla-api
local names = {}
for k in pairs(_G) do names[#names + 1] = k end
for _, k in ipairs(names) do
  if not keep[k] then _G[k] = nil end
end
pcall = safe_pcall
xpcall = safe_xpcall
require = own_require
print = function(...)
  local parts = {}
  for i = 1, select("#", ...) do parts[i] = tostring((select(i, ...))) end
  server.log(table.concat(parts, "\t"))
end
