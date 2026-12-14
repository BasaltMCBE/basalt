-- ---------------------------------------------------------------------------------------
-- Le monde vanilla ouvert aux plugins (inséré dans le préambule, voir lua.rs) :
--
--   * les objets (Item), comme dans PocketMine : server.item("minecraft:diamond_sword", 1,
--     { customName = "Lame", lore = { "…" }, enchantments = { sharpness = 3 } }) ;
--   * les inventaires d'un joueur : joueur:getInventory(), getArmorInventory(),
--     getOffHandInventory(), getEnderInventory() ;
--   * les blocs à données d'un monde : monde:getTile(x, y, z) (coffre, four, entonnoir,
--     panneau…), son contenu et ses données ;
--   * l'heure, la météo et les règles du jeu de chaque monde.
--
-- Les cases sont numérotées à partir de 0, comme dans le jeu et dans PocketMine : la barre
-- d'objets va de 0 à 8, le sac de 9 à 35, l'armure de 0 (casque) à 3 (bottes).
-- La lecture voit l'état au début de l'appel, plus ce que le plugin vient lui-même de changer ;
-- le serveur applique les changements à la fin de l'appel.
-- (dans une fonction à part : le préambule approche la limite de 200 variables locales)
-- ---------------------------------------------------------------------------------------
;(function()
local raw_inv, raw_invset = server._inv, server._invset
local raw_tile, raw_tiles, raw_tileset, raw_tileinit = server._tile, server._tiles, server._tileset, server._tileinit
local raw_game, raw_gameset = server._game, server._gameset
server._inv, server._invset, server._tile, server._tiles, server._tileset, server._tileinit, server._game, server._gameset = nil, nil, nil, nil, nil, nil, nil, nil

-- ---- Objets ---------------------------------------------------------------------------
Item = {}
Item.__index = Item
Item.__name = "Item"
local function full_name(name)
  name = tostring(name or "")
  if name == "" then return "minecraft:air" end
  if not s_find(name, ":", 1, true) then return "minecraft:" .. s_lower(name) end
  return s_lower(name)
end
local function clean_text(t) return (s_gsub(tostring(t), "[%c]", " ")) end
local function make_item(name, count, options)
  local item = setmetatable({ name = full_name(name), count = math.max(0, math.min(64, math.floor(tonumber(count) or 1))), meta = 0, damage = 0, customName = "", lore = {}, enchantments = {} }, Item)
  if item.name == "minecraft:air" then item.count = 0 end
  if type(options) == "table" then
    item.customName = options.customName ~= nil and clean_text(options.customName) or (options.name ~= nil and options.name ~= name and type(options.name) == "string" and options.count == nil and clean_text(options.name)) or ""
    local lore = options.lore
    if type(lore) == "string" then lore = { lore } end
    for _, line in ipairs(type(lore) == "table" and lore or {}) do item.lore[#item.lore + 1] = clean_text(line) end
    local ench = options.enchantments or options.enchants
    if type(ench) == "table" then
      for k, v in pairs(ench) do item.enchantments[tostring(k)] = math.max(1, math.min(31, math.floor(tonumber(v) or 1))) end
    end
    item.meta = math.max(0, math.min(65535, math.floor(tonumber(options.meta) or 0)))
    item.damage = math.max(0, math.min(65535, math.floor(tonumber(options.damage) or 0)))
    if options.unbreakable then item:setUnbreakable(true) end
  end
  return item
end
-- Un objet : server.item("minecraft:diamond", 3) ; options : customName, lore, enchantments,
-- meta (variante), damage (usure), unbreakable (incassable).
function server.item(name, count, options)
  if name ~= nil and type(name) ~= "string" then error("server.item(nom, quantité, options)", 2) end
  return make_item(name, count, options)
end
-- Une case vide (« air »), comme VanillaItems::AIR() dans PocketMine
function server.air() return make_item("minecraft:air", 0) end
-- Objet relu du serveur (table { name, count, … }), ou une case vide
local function from_raw(raw)
  if raw == nil then return make_item("minecraft:air", 0) end
  return make_item(raw.name, raw.count, raw)
end
-- Ce qu'un plugin donne pour un objet : un Item, un nom (avec la quantité à part) ou une
-- table { name = …, count = … }. nil : une case vide.
local function as_item(v, count, usage)
  if v == nil or v == false then return make_item("minecraft:air", 0) end
  if getmetatable(v) == Item then
    if count ~= nil then
      local copy = v:clone()
      copy.count = math.max(0, math.min(64, math.floor(tonumber(count) or 1)))
      return copy
    end
    return v
  end
  if type(v) == "string" then return make_item(v, count or 1) end
  if type(v) == "table" and v.name then return make_item(v.name, count or v.count or 1, v) end
  error((usage or "objet") .. " : un objet est attendu (server.item(nom, quantité), ou un nom)", 3)
end
-- La fiche envoyée au serveur : « nom\tnom propre\tdescription\tenchantements\tvariante\tusure »
local function sheet_of(item)
  if item:isNull() then return "" end
  local ench = {}
  for k, v in pairs(item.enchantments) do ench[#ench + 1] = k .. "=" .. v end
  table.sort(ench)
  local lore = {}
  for i, line in ipairs(item.lore) do lore[i] = clean_text(line) end
  return item.name .. "\t" .. clean_text(item.customName) .. "\t" .. t_concat(lore, "\31") .. "\t" .. t_concat(ench, ",") .. "\t" .. item.meta .. "\t" .. item.damage
end
function Item:getName() return self.name end
function Item:getTypeId() return self.name end
function Item:getVanillaName() return self.name end
function Item:getCount() return self.count end
function Item:setCount(n) self.count = math.max(0, math.min(64, math.floor(tonumber(n) or 0))) return self end
function Item:pop(n) n = n or 1 self.count = math.max(0, self.count - n) return self end
function Item:isNull() return self.count <= 0 or self.name == "minecraft:air" end
function Item:getMaxStackSize() return 64 end
function Item:getMeta() return self.meta end
function Item:setMeta(v) self.meta = math.max(0, math.floor(tonumber(v) or 0)) return self end
function Item:getDamage() return self.damage end
function Item:setDamage(v) self.damage = math.max(0, math.floor(tonumber(v) or 0)) return self end
function Item:hasCustomName() return self.customName ~= "" end
function Item:getCustomName() return self.customName end
function Item:setCustomName(text) self.customName = clean_text(text or "") return self end
function Item:clearCustomName() self.customName = "" return self end
-- Lignes que seul Basalt lit (incassable, livre, couleur…) : cachées à getLore, gardées par setLore
local HIDDEN = "\u{E000}"
local UNBREAKABLE = HIDDEN .. "unbreakable"
local function hidden(line) return s_find(line, HIDDEN, 1, true) == 1 end
function Item:getLore()
  local copy = {}
  for _, l in ipairs(self.lore) do if not hidden(l) then copy[#copy + 1] = l end end
  return copy
end
function Item:setLore(lines)
  if type(lines) == "string" then lines = { lines } end
  local kept = {}
  for _, l in ipairs(self.lore) do if hidden(l) then kept[#kept + 1] = l end end
  self.lore = {}
  for _, l in ipairs(lines or {}) do
    l = clean_text(l)
    if not hidden(l) then self.lore[#self.lore + 1] = l end
  end
  for _, l in ipairs(kept) do self.lore[#self.lore + 1] = l end
  return self
end
-- Incassable : l'objet ne s'use plus (comme Durable::setUnbreakable de PocketMine)
function Item:isUnbreakable()
  for _, l in ipairs(self.lore) do if l == UNBREAKABLE then return true end end
  return false
end
function Item:setUnbreakable(value)
  local lore = {}
  for _, l in ipairs(self.lore) do if l ~= UNBREAKABLE then lore[#lore + 1] = l end end
  if value ~= false then lore[#lore + 1] = UNBREAKABLE end
  self.lore = lore
  return self
end
function Item:getEnchantments() local copy = {} for k, v in pairs(self.enchantments) do copy[k] = v end return copy end
function Item:hasEnchantments() return next(self.enchantments) ~= nil end
function Item:hasEnchantment(name) return self.enchantments[tostring(name)] ~= nil end
function Item:getEnchantmentLevel(name) return self.enchantments[tostring(name)] or 0 end
function Item:addEnchantment(name, level)
  self.enchantments[tostring(name)] = math.max(1, math.min(31, math.floor(tonumber(level) or 1)))
  return self
end
function Item:removeEnchantment(name) self.enchantments[tostring(name)] = nil return self end
function Item:removeEnchantments() self.enchantments = {} return self end
function Item:clone()
  local copy = make_item(self.name, self.count, self)
  copy.customName = self.customName
  return copy
end
-- Même objet (nom, variante, nom propre, description, enchantements), quantité comprise ou non
function Item:equals(other, checkDamage, checkCompound)
  other = as_item(other, nil, "item:equals")
  if self.name ~= other.name or self.meta ~= other.meta then return false end
  if checkDamage ~= false and self.damage ~= other.damage then return false end
  if checkCompound ~= false then
    if self.customName ~= other.customName or #self.lore ~= #other.lore then return false end
    for i, l in ipairs(self.lore) do if other.lore[i] ~= l then return false end end
    for k, v in pairs(self.enchantments) do if other.enchantments[k] ~= v then return false end end
    for k in pairs(other.enchantments) do if self.enchantments[k] == nil then return false end end
  end
  return true
end
function Item:equalsExact(other) other = as_item(other) return self:equals(other) and self.count == other.count end
Item.__tostring = function(i) return i.name .. " x" .. i.count end
Item.__eq = function(a, b) return a:equalsExact(b) end

-- ---- Inventaires ----------------------------------------------------------------------
-- Une suite de cases lues et écrites par deux fonctions : read() rend (liste, taille) avec la
-- case 0 en [1] ; write(case, objet ou nil) change une case (-1 : vide tout).
local Container = {}
Container.__index = Container
Container.__name = "Inventory"
local function container(read, write, extra)
  local inv = setmetatable({ _read = read, _write = write }, extra or Container)
  return inv
end
local function slot_ok(self, slot, size, usage)
  slot = math.tointeger(tonumber(slot))
  if not slot or slot < 0 or slot >= size then error(usage .. " : case de 0 à " .. (size - 1), 3) end
  return slot
end
function Container:getSize() local _, n = self._read() return n or 0 end
function Container:getItem(slot)
  local list, n = self._read()
  if not list then return make_item("minecraft:air", 0) end
  slot = slot_ok(self, slot, n, "inventaire:getItem(case)")
  return from_raw(list[slot + 1])
end
function Container:setItem(slot, item, count)
  local _, n = self._read()
  if not n then return self end
  slot = slot_ok(self, slot, n, "inventaire:setItem(case, objet)")
  self._write(slot, as_item(item, count, "inventaire:setItem"))
  return self
end
function Container:clear(slot) return self:setItem(slot, nil) end
function Container:clearAll() self._write(-1, nil) return self end
function Container:isSlotEmpty(slot) return self:getItem(slot):isNull() end
-- Contenu : table case → objet (cases vides omises, sauf includeEmpty)
function Container:getContents(includeEmpty)
  local list, n = self._read()
  local out = {}
  for slot = 0, (n or 0) - 1 do
    local raw = list[slot + 1]
    if raw ~= nil or includeEmpty then out[slot] = from_raw(raw) end
  end
  return out
end
function Container:setContents(items)
  if type(items) ~= "table" then error("inventaire:setContents({ [case] = objet, … })", 2) end
  self:clearAll()
  local _, n = self._read()
  for slot, item in pairs(items) do
    slot = math.tointeger(slot)
    if slot and slot >= 0 and slot < (n or 0) and item ~= nil then self._write(slot, as_item(item, nil, "inventaire:setContents")) end
  end
  return self
end
function Container:firstEmpty()
  local list, n = self._read()
  for slot = 0, (n or 0) - 1 do if list[slot + 1] == nil then return slot end end
  return -1
end
function Container:isEmpty() return self:firstEmpty() == 0 and next(self:getContents()) == nil end
function Container:first(item, exact)
  item = as_item(item, nil, "inventaire:first")
  for slot, it in pairs(self:getContents()) do
    if it:equals(item) and (not exact or it.count == item.count) then return slot end
  end
  return -1
end
function Container:all(item)
  item = as_item(item, nil, "inventaire:all")
  local out = {}
  for slot, it in pairs(self:getContents()) do if it:equals(item) then out[slot] = it end end
  return out
end
-- Assez de cet objet (en tout, sur toutes les cases) ?
function Container:contains(item, count)
  item = as_item(item, count, "inventaire:contains")
  local have = 0
  for _, it in pairs(self:getContents()) do if it:equals(item) then have = have + it.count end end
  return have >= item.count
end
function Container:canAddItem(item, count)
  item = as_item(item, count, "inventaire:canAddItem")
  local list, n = self._read()
  local left = item.count
  for slot = 0, (n or 0) - 1 do
    local raw = list[slot + 1]
    if raw == nil then left = left - 64
    else
      local it = from_raw(raw)
      if it:equals(item) then left = left - (64 - it.count) end
    end
    if left <= 0 then return true end
  end
  return left <= 0
end
-- Range des objets : d'abord sur les piles semblables, puis dans les cases vides. Rend ce qui
-- n'a pas trouvé de place.
function Container:addItem(...)
  local list, n = self._read()
  local slots = {}
  for slot = 0, (n or 0) - 1 do slots[slot] = from_raw(list[slot + 1]) end
  local left = {}
  for i = 1, select("#", ...) do
    local item = as_item((select(i, ...)), nil, "inventaire:addItem"):clone()
    for slot = 0, (n or 0) - 1 do
      if item.count <= 0 then break end
      local it = slots[slot]
      if not it:isNull() and it:equals(item) and it.count < 64 then
        local put = math.min(64 - it.count, item.count)
        it.count, item.count = it.count + put, item.count - put
        self._write(slot, it)
      end
    end
    for slot = 0, (n or 0) - 1 do
      if item.count <= 0 then break end
      if slots[slot]:isNull() then
        local put = item:clone():setCount(math.min(64, item.count))
        slots[slot] = put
        item.count = item.count - put.count
        self._write(slot, put)
      end
    end
    if item.count > 0 then left[#left + 1] = item end
  end
  return left
end
-- Retire des objets (où qu'ils soient) ; rend ce qui n'a pas pu être retiré.
function Container:removeItem(...)
  local list, n = self._read()
  local left = {}
  for i = 1, select("#", ...) do
    local item = as_item((select(i, ...)), nil, "inventaire:removeItem"):clone()
    for slot = 0, (n or 0) - 1 do
      if item.count <= 0 then break end
      local it = from_raw(list[slot + 1])
      if not it:isNull() and it:equals(item) then
        local take = math.min(it.count, item.count)
        it.count, item.count = it.count - take, item.count - take
        list[slot + 1] = it.count > 0 and it or nil
        self._write(slot, it.count > 0 and it or nil)
      end
    end
    if item.count > 0 then left[#left + 1] = item end
  end
  return left
end
Container.remove = Container.removeItem
function Container:__tostring() return "Inventory(" .. self:getSize() .. ")" end

-- Inventaires d'un joueur
local function player_part(player, which, class)
  local name = player.name
  return container(
    function() return raw_inv(name, which) end,
    function(slot, item)
      if item == nil or item:isNull() then raw_invset(name, which, slot, "", 0)
      else raw_invset(name, which, slot, sheet_of(item), item.count) end
    end,
    class)
end
local PlayerInventory = setmetatable({}, { __index = Container })
PlayerInventory.__index = PlayerInventory
PlayerInventory.__name = "PlayerInventory"
PlayerInventory.__tostring = Container.__tostring
function PlayerInventory:getHeldItemIndex() local _, _, held = self._read() return held or 0 end
function PlayerInventory:getItemInHand() return self:getItem(self:getHeldItemIndex()) end
function PlayerInventory:setItemInHand(item, count) return self:setItem(self:getHeldItemIndex(), item, count) end
function PlayerInventory:getHotbarSize() return 9 end
function PlayerInventory:getHotbarSlotItem(i) return self:getItem(i) end
local ArmorInventory = setmetatable({}, { __index = Container })
ArmorInventory.__index = ArmorInventory
ArmorInventory.__name = "ArmorInventory"
ArmorInventory.__tostring = Container.__tostring
for i, part in ipairs({ "Helmet", "Chestplate", "Leggings", "Boots" }) do
  ArmorInventory["get" .. part] = function(self) return self:getItem(i - 1) end
  ArmorInventory["set" .. part] = function(self, item, count) return self:setItem(i - 1, item, count) end
end
ArmorInventory.SLOT_HEAD, ArmorInventory.SLOT_CHEST, ArmorInventory.SLOT_LEGS, ArmorInventory.SLOT_FEET = 0, 1, 2, 3
function Player:getInventory() return player_part(self, "main", PlayerInventory) end
function Player:getArmorInventory() return player_part(self, "armor", ArmorInventory) end
function Player:getOffHandInventory() return player_part(self, "offhand") end
function Player:getEnderInventory() return player_part(self, "ender") end
Player.getEnderChestInventory = Player.getEnderInventory

-- ---- Blocs à données : coffres, fours, entonnoirs, panneaux… ----------------------------
-- Blocs qui portent des données mais que le serveur n'a pas encore créées (coffre jamais
-- ouvert) : (sorte, taille)
local TILE_BLOCKS = {
  chest = { "Chest", 27 }, trapped_chest = { "Chest", 27 }, barrel = { "Barrel", 27 },
  hopper = { "Hopper", 5 }, dispenser = { "Dispenser", 9 }, dropper = { "Dropper", 9 }, crafter = { "Crafter", 9 },
  brewing_stand = { "BrewingStand", 5 },
  furnace = { "Furnace", 3 }, lit_furnace = { "Furnace", 3 },
  blast_furnace = { "BlastFurnace", 3 }, lit_blast_furnace = { "BlastFurnace", 3 },
  smoker = { "Smoker", 3 }, lit_smoker = { "Smoker", 3 },
}
local function virtual_kind(name)
  local short = s_gsub(name or "", "^minecraft:", "")
  local known = TILE_BLOCKS[short]
  if known then return known[1], known[2] end
  if s_find(short, "shulker_box", 1, true) then return "ShulkerBox", 27 end
  if s_match(short, "sign$") then return "Sign", 0 end
  return nil
end
Tile = {}
Tile.__index = Tile
Tile.__name = "Tile"
local function tile_read(self)
  use_world(self.world)
  local raw = raw_tile(self.x, self.y, self.z)
  if raw == nil then
    use_world(self.world)
    local state = raw_block(self.x, self.y, self.z)
    local kind, size = virtual_kind(state and server.blockName(state))
    if kind then
      use_world(self.world)
      raw_tileinit(self.x, self.y, self.z, kind, size)
      use_world(self.world)
      raw = raw_tile(self.x, self.y, self.z)
    end
  end
  return raw
end
local function make_tile(world, x, y, z, raw)
  return setmetatable({ world = world, x = x, y = y, z = z, kind = raw.kind }, Tile)
end
function Tile:getType() return self.kind end
function Tile:getPosition() return self.x, self.y, self.z end
function Tile:getX() return self.x end
function Tile:getY() return self.y end
function Tile:getZ() return self.z end
function Tile:getWorld() return server.getWorld(self.world ~= "" and self.world or nil) end
function Tile:getBlock()
  local world = self:getWorld()
  return world and world:getBlock(self.x, self.y, self.z) or nil
end
function Tile:isValid() return tile_read(self) ~= nil end
-- Le contenu du bloc (nil s'il n'en a pas) : mêmes méthodes qu'un inventaire de joueur
function Tile:getInventory()
  local raw = tile_read(self)
  if not raw or (raw.size or 0) == 0 then return nil end
  local tile = self
  return container(
    function()
      local now = tile_read(tile)
      if not now then return {}, 0 end
      return now.items, now.size
    end,
    function(slot, item)
      use_world(tile.world)
      if slot == -1 then raw_tileset(tile.x, tile.y, tile.z, "clear")
      elseif item == nil or item:isNull() then raw_tileset(tile.x, tile.y, tile.z, "slot", slot, "", 0)
      else raw_tileset(tile.x, tile.y, tile.z, "slot", slot, sheet_of(item), item.count) end
    end)
end
Tile.getRealInventory = Tile.getInventory
-- Les autres données du bloc (texte d'un panneau, temps de cuisson d'un four…)
function Tile:getAllData()
  local raw = tile_read(self)
  local copy = {}
  for k, v in pairs(raw and raw.data or {}) do copy[k] = v end
  return copy
end
function Tile:getData(key) local raw = tile_read(self) return raw and raw.data[tostring(key)] end
function Tile:setData(key, value)
  if not tile_read(self) then return self end
  use_world(self.world)
  raw_tileset(self.x, self.y, self.z, "data", tostring(key), tostring(value))
  return self
end
-- Panneau : ses lignes (quatre au plus)
function Tile:getText()
  local text = self:getData("Text") or ""
  local lines = {}
  for line in s_gmatch(text .. "\n", "([^\n]*)\n") do lines[#lines + 1] = line end
  while #lines < 4 do lines[#lines + 1] = "" end
  return lines
end
function Tile:setText(lines, ...)
  if type(lines) ~= "table" then lines = { lines, ... } end
  local clean = {}
  for i = 1, 4 do clean[i] = lines[i] ~= nil and s_gsub(tostring(lines[i]), "[%c]", " ") or "" end
  while #clean > 0 and clean[#clean] == "" do clean[#clean] = nil end
  return self:setData("Text", t_concat(clean, "\n"))
end
-- Tout ce que porte le bloc, pour le recopier ailleurs : tile:save(), puis autre:load(copie)
function Tile:save()
  local raw = tile_read(self)
  if not raw then return nil end
  local items = {}
  for slot = 0, (raw.size or 0) - 1 do
    local it = raw.items[slot + 1]
    if it ~= nil then items[slot] = from_raw(it) end
  end
  return { kind = raw.kind, size = raw.size, items = items, data = self:getAllData() }
end
function Tile:load(copy)
  if type(copy) ~= "table" then error("tile:load(copie de tile:save())", 2) end
  local inv = self:getInventory()
  if inv and copy.items then inv:setContents(copy.items) end
  local raw = tile_read(self)
  for k, v in pairs(copy.data or {}) do
    if raw and raw.data[k] ~= nil then self:setData(k, v) end
  end
  return self
end
Tile.__tostring = function(t) return t.kind .. "(" .. t.x .. ", " .. t.y .. ", " .. t.z .. ")" end
-- Le bloc à données à cette position, ou nil
function World:getTile(x, y, z)
  x, y, z = math.floor(x), math.floor(y), math.floor(z)
  local probe = setmetatable({ world = self.name, x = x, y = y, z = z }, Tile)
  local raw = tile_read(probe)
  if not raw then return nil end
  return make_tile(self.name, x, y, z, raw)
end
-- Tous les blocs à données d'un volume (pour copier une zone, par exemple)
function World:getTiles(x1, y1, z1, x2, y2, z2)
  use_world(self.name)
  local found = raw_tiles(x1, y1, z1, x2, y2, z2) or {}
  local out = {}
  for i, f in ipairs(found) do out[i] = make_tile(self.name, f.x, f.y, f.z, f.tile) end
  return out
end
function Block:getTile() return self:getWorld():getTile(self.x, self.y, self.z) end

-- ---- Heure, météo, règles du jeu --------------------------------------------------------
local function game_of(world)
  use_world(world.name)
  return raw_game() or { time = 0, dayCycle = true, weather = "clear", weatherLeft = 0, rules = {} }
end
local function game_set(world, key, value)
  use_world(world.name)
  raw_gameset(key, tostring(value))
end
-- Point d'apparition du monde, le même pour tous : x, y, z (le bloc où l'on a les pieds)
function World:getSpawn()
  local g = game_of(self)
  return g.spawnX or 0, g.spawnY or 64, g.spawnZ or 0
end
-- Le fixe (enregistré avec le monde, comme /setworldspawn)
function World:setSpawn(x, y, z)
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then
    error("monde:setSpawn(x, y, z) : trois nombres attendus", 2)
  end
  game_set(self, "spawn", string.format("%d %d %d", math.floor(x), math.floor(y), math.floor(z)))
end
-- Heure du monde en ticks depuis sa création (le jour en dure 24 000)
function World:getTime() return game_of(self).time end
-- Heure du jour : 0 lever du soleil, 6000 midi, 12000 coucher, 18000 minuit
function World:getTimeOfDay() return game_of(self).time % 24000 end
function World:setTime(ticks)
  ticks = math.tointeger(math.floor(tonumber(ticks) or -1))
  if not ticks or ticks < 0 then error("monde:setTime(ticks) : un nombre positif", 2) end
  game_set(self, "time", ticks)
end
function World:stopTime() game_set(self, "daycycle", "false") end
function World:startTime() game_set(self, "daycycle", "true") end
function World:isTimeStopped() return not game_of(self).dayCycle end
-- Météo : "clear", "rain" ou "thunder" ; durée en secondes (sans durée : une durée naturelle)
function World:getWeather() return game_of(self).weather end
function World:isRaining() local w = game_of(self).weather return w == "rain" or w == "thunder" end
function World:isThundering() return game_of(self).weather == "thunder" end
function World:getWeatherDuration() return (game_of(self).weatherLeft or 0) / 20 end
function World:setWeather(kind, seconds)
  kind = s_lower(tostring(kind))
  if kind ~= "clear" and kind ~= "rain" and kind ~= "thunder" then error("monde:setWeather(\"clear\", \"rain\" ou \"thunder\", secondes)", 2) end
  local ticks = seconds and math.floor(math.max(1, tonumber(seconds) or 1) * 20) or 0
  game_set(self, "weather", kind .. " " .. ticks)
end
-- Règles du jeu, sous leur nom vanilla (keepInventory, doDaylightCycle, mobGriefing…) ou celui
-- de la section gameplay de basalt.yml (« crop-growth », « hunger »…)
function World:getGameRules()
  local copy = {}
  for k, v in pairs(game_of(self).rules) do copy[k] = v end
  return copy
end
function World:getGameRule(name)
  local rules = game_of(self).rules
  name = tostring(name)
  if rules[name] ~= nil then return rules[name] end
  for k, v in pairs(rules) do if s_lower(k) == s_lower(name) then return v end end
  return nil
end
function World:setGameRule(name, value)
  if self:getGameRule(name) == nil then error("règle inconnue : " .. tostring(name), 2) end
  game_set(self, "rule:" .. tostring(name), value == true and "true" or (value == false and "false" or tostring(value)))
end
-- Difficulté, pour tout le serveur : "peaceful", "easy", "normal" ou "hard" (comme dans
-- server.properties). setDifficulty accepte aussi 0 à 3 ou p, e, n, h.
local DIFFICULTIES = { "peaceful", "easy", "normal", "hard" }
local DIFFICULTY_OF = { p = "peaceful", e = "easy", n = "normal", h = "hard" }
for i, d in ipairs(DIFFICULTIES) do DIFFICULTY_OF[d] = d; DIFFICULTY_OF[tostring(i - 1)] = d end
function World:getDifficulty() return game_of(self).difficulty or "normal" end
function World:getDifficultyLevel()
  local d = self:getDifficulty()
  for i, name in ipairs(DIFFICULTIES) do if name == d then return i - 1 end end
  return 2
end
function World:setDifficulty(d)
  local name = DIFFICULTY_OF[s_lower(tostring(d))]
  if not name then error("setDifficulty(\"peaceful\", \"easy\", \"normal\" ou \"hard\", ou 0 à 3)", 2) end
  game_set(self, "difficulty", name)
end
function server.getDifficulty() return server.getWorld():getDifficulty() end
function server.getDifficultyLevel() return server.getWorld():getDifficultyLevel() end
function server.setDifficulty(d) return server.getWorld():setDifficulty(d) end
function server.getGameRule(name) return server.getWorld():getGameRule(name) end
function server.setGameRule(name, value) return server.getWorld():setGameRule(name, value) end

-- Événement : un joueur ouvre un conteneur (event:getInventory() rend son contenu)
local function event_world(self)
  local w = self._data.world
  return (w and w ~= "" and server.getWorld(w)) or server.getWorld()
end
CLASSES.InventoryOpenEvent.getTile = function(self)
  local b = self._data.block
  return event_world(self):getTile(b.x, b.y, b.z)
end
CLASSES.InventoryOpenEvent.getInventory = function(self)
  if self._data.inventoryType == "EnderChest" then return self:getPlayer():getEnderInventory() end
  local tile = self:getTile()
  return tile and tile:getInventory()
end
CLASSES.InventoryCloseEvent.getTile = CLASSES.InventoryOpenEvent.getTile
CLASSES.InventoryCloseEvent.getInventory = CLASSES.InventoryOpenEvent.getInventory

-- Explosion : la liste des blocs qui vont sauter
CLASSES.EntityExplodeEvent.getPosition = function(self) return self._data.x, self._data.y, self._data.z end
CLASSES.EntityExplodeEvent.getBlockList = function(self)
  local out = {}
  for i, b in ipairs(self._data.blocks or {}) do out[i] = setmetatable({ name = b.name, x = b.x, y = b.y, z = b.z, world = b.world or self._data.world }, Block) end
  return out
end
-- Pistons : les blocs déplacés, et la case où chacun arrive (getFace() : 0 bas, 1 haut,
-- 2 nord, 3 sud, 4 ouest, 5 est ; un piston qui rentre tire vers lui, à l'opposé)
local PISTON_STEP = { [0] = { 0, -1, 0 }, { 0, 1, 0 }, { 0, 0, -1 }, { 0, 0, 1 }, { -1, 0, 0 }, { 1, 0, 0 } }
local function piston_blocks(self)
  local out = {}
  for i, b in ipairs(self._data.blocks or {}) do out[i] = setmetatable({ name = b.name, x = b.x, y = b.y, z = b.z, world = b.world or self._data.world }, Block) end
  return out
end
local function piston_step(self)
  local d = PISTON_STEP[math.tointeger(self._data.face) or 0] or PISTON_STEP[0]
  return d[1], d[2], d[3]
end
CLASSES.BlockPistonExtendEvent.getBlocks = piston_blocks
CLASSES.BlockPistonRetractEvent.getBlocks = piston_blocks
CLASSES.BlockPistonExtendEvent.getDirection = piston_step
CLASSES.BlockPistonRetractEvent.getDirection = function(self)
  local x, y, z = piston_step(self)
  return -x, -y, -z
end
CLASSES.EntityExplodeEvent.setBlockList = function(self, list)
  if self._priority == "MONITOR" then error("un écouteur MONITOR ne doit rien modifier", 2) end
  if type(list) ~= "table" then error("event:setBlockList({ bloc, … })", 2) end
  local blocks = {}
  for i, b in ipairs(list) do
    if type(b) ~= "table" or not (tonumber(b.x) and tonumber(b.y) and tonumber(b.z)) then error("event:setBlockList : des blocs (ou des tables { x, y, z }) sont attendus", 2) end
    blocks[i] = { x = math.floor(b.x), y = math.floor(b.y), z = math.floor(b.z), name = b.name }
  end
  self._data.blocks = blocks
end

-- Butin d'un coffre de structure : la liste des objets (chacun garde sa case, getSlot()) ;
-- setLoot range les objets dans leur case (item.slot) ou dans les cases libres, au hasard
CLASSES.LootGenerateEvent.getPosition = function(self) return self._data.x, self._data.y, self._data.z end
CLASSES.LootGenerateEvent.getLootTable = function(self) return self._data.lootTable end
CLASSES.LootGenerateEvent.getLoot = function(self)
  local out = {}
  if self._loot then
    for i, e in ipairs(self._loot) do out[i] = e.item:clone() out[i].slot = e.slot end
    return out
  end
  for i, e in ipairs(self._data.items or {}) do
    local item = make_item(e.name, e.count)
    item.slot = e.slot
    out[i] = item
  end
  return out
end
CLASSES.LootGenerateEvent.setLoot = function(self, list)
  if self._priority == "MONITOR" then error("un écouteur MONITOR ne doit rien modifier", 2) end
  if type(list) ~= "table" then error("event:setLoot({ objet, … })", 2) end
  local used, loot, kept, free = {}, {}, {}, {}
  for _, v in ipairs(list) do
    local slot = type(v) == "table" and math.tointeger(tonumber(v.slot)) or nil
    if slot and slot >= 0 and slot < 27 then used[slot] = true end
  end
  for i = 0, 26 do if not used[i] then free[#free + 1] = i end end
  for _, v in ipairs(list) do
    local item = as_item(v, nil, "event:setLoot")
    if not item:isNull() then
      local slot = type(v) == "table" and math.tointeger(tonumber(v.slot)) or nil
      if not (slot and slot >= 0 and slot < 27) then
        if #free == 0 then break end
        slot = table.remove(free, math.random(#free))
      end
      loot[#loot + 1] = { slot = slot, sheet = sheet_of(item), count = item.count }
      kept[#kept + 1] = { slot = slot, item = item }
    end
  end
  self._data.loot = loot
  self._loot = kept
end

-- ---- Comportement des blocs créés --------------------------------------------------------
-- server.blocks.create(nom, { …, power = 15, randomTick = true,
--   onInteract = function(joueur, bloc, event) … end,   -- clic droit ; rendre true annule le clic du jeu
--   onBreak = function(joueur, bloc, event) … end, onPlace = function(joueur, bloc, event) … end,
--   onRedstone = function(bloc, puissance, avant) … end, -- le courant reçu change
--   onRandomTick = function(bloc) … end,                 -- de temps en temps, comme une culture
--   onScheduledUpdate = function(bloc) … end })          -- après monde:scheduleBlockUpdate
local CALLBACKS = { onInteract = true, onBreak = true, onPlace = true, onRedstone = true, onRandomTick = true, onScheduledUpdate = true }
local behaviours, hooked = {}, {}
local function hook(event, fn)
  if hooked[event] then return end
  hooked[event] = true
  server.registerEvent(event, fn, "LOW")
end
local function behaviour_of(block) return block and behaviours[block:getName()] end
local function install(b)
  if b.onInteract then
    hook("PlayerInteractEvent", function(event)
      local block = event:getBlock()
      local own = behaviour_of(block)
      if own and own.onInteract and event:getAction() == PlayerInteractEvent.RIGHT_CLICK_BLOCK then
        if own.onInteract(event:getPlayer(), block, event) == true then event:cancel() end
      end
    end)
  end
  if b.onBreak then
    hook("BlockBreakEvent", function(event)
      local own = behaviour_of(event:getBlock())
      if own and own.onBreak then own.onBreak(event:getPlayer(), event:getBlock(), event) end
    end)
  end
  if b.onPlace then
    hook("BlockPlaceEvent", function(event)
      local own = behaviour_of(event:getBlock())
      if own and own.onPlace then own.onPlace(event:getPlayer(), event:getBlock(), event) end
    end)
  end
  if b.onRedstone then
    hook("BlockRedstoneEvent", function(event)
      local own = behaviour_of(event:getBlock())
      if own and own.onRedstone and event:getOldPower() ~= nil then own.onRedstone(event:getBlock(), event:getPower(), event:getOldPower()) end
    end)
  end
  if b.onRandomTick or b.onScheduledUpdate then
    hook("BlockUpdateEvent", function(event)
      local own = behaviour_of(event:getBlock())
      if not own then return end
      if event:getCause() == "random" and own.onRandomTick then own.onRandomTick(event:getBlock())
      elseif event:getCause() == "scheduled" and own.onScheduledUpdate then own.onScheduledUpdate(event:getBlock()) end
    end)
  end
end
local function set_behaviour(name, values, level)
  local b, power, random = {}, 0, false
  for k, v in pairs(values) do
    if CALLBACKS[k] then
      if type(v) ~= "function" then error(k .. " attend une fonction", level + 1) end
      b[k] = v
    elseif k == "onUpdate" then
      if type(v) ~= "function" then error(k .. " attend une fonction", level + 1) end
      b.onScheduledUpdate = v
    end
  end
  if values.power ~= nil then
    power = math.tointeger(tonumber(values.power))
    if not power or power < 0 or power > 15 then error("power : un courant de 0 à 15", level + 1) end
  end
  random = values.randomTick == true or b.onRandomTick ~= nil
  behaviours[name] = b
  modify("block-behaviour", name, "", "power=" .. power .. " redstone=" .. (b.onRedstone and 1 or 0) .. " random=" .. (random and 1 or 0))
  install(b)
end
local base_create = server.blocks.create
function server.blocks.create(name, values)
  local shape, acts = {}, {}
  for k, v in pairs(type(values) == "table" and values or {}) do
    if CALLBACKS[k] or k == "onUpdate" or k == "power" or k == "randomTick" then acts[k] = v else shape[k] = v end
  end
  if type(values) ~= "table" and values ~= nil then shape = values end
  base_create(name, shape)
  if next(acts) then set_behaviour(name, acts, 2) end
end
-- Change le comportement d'un bloc créé par ce plugin (mêmes réglages que dans create)
function server.blocks.setBehaviour(name, values)
  if type(name) ~= "string" or type(values) ~= "table" then error("server.blocks.setBehaviour(nom, { onInteract = …, power = … })", 2) end
  if s_match(name, "^minecraft:") then error("server.blocks.setBehaviour : seulement pour les blocs créés par un plugin", 2) end
  set_behaviour(name, values, 2)
end
-- Fait tomber un objet au sol à cette position, comme un objet jeté : il tombe, se pose et se
-- ramasse en passant dessus (EntityItemPickupEvent). `options` : `delay` (ticks avant de pouvoir
-- le ramasser, 10 par défaut), `motion` ({ x, y, z } : vitesse de départ, en blocs par tick).
function World:dropItem(item, x, y, z, options)
  local usage = "monde:dropItem(objet, x, y, z, options)"
  item = as_item(item, nil, usage)
  if not (tonumber(x) and tonumber(y) and tonumber(z)) then error(usage, 2) end
  if item:isNull() then return end
  options = options or {}
  local m = type(options.motion) == "table" and options.motion or {}
  local delay = math.max(0, math.min(20 * 60, math.floor(tonumber(options.delay) or 10)))
  use_world(self.name)
  Dropped.ticket = Dropped.ticket + 1
  modify("drop-item", x .. " " .. y .. " " .. z .. " " .. (tonumber(m.x or m[1]) or 0) .. " " .. (tonumber(m.y or m[2]) or 0) .. " " .. (tonumber(m.z or m[3]) or 0),
    delay .. " " .. Dropped.ticket, item.count .. "\t" .. sheet_of(item))
  -- l'objet au sol, à suivre : position, encore là ?, retirer
  return Dropped.new(self.name, { ticket = Dropped.ticket, name = item.name, count = item.count,
    x = tonumber(x), y = tonumber(y), z = tonumber(z), born = server.millis() })
end
-- Durée de vie des objets au sol, en ticks (6000 par défaut, 5 minutes, comme dans le jeu ; un
-- objet ne vieillit que près d'un joueur). 0 ou false : ils ne disparaissent plus d'eux-mêmes
-- (ils restent jusqu'à être ramassés, retirés, ou poussés dehors par la limite de 2000 objets).
-- nil : retour aux 5 minutes. Vaut aussi pour les objets déjà au sol.
function World:setItemLifetime(ticks)
  local n
  if ticks == nil then n = 6000
  elseif ticks == false then n = 0
  else
    n = math.tointeger(math.floor(tonumber(ticks) or -1))
    if not n or n < 0 then error("monde:setItemLifetime(ticks) : un nombre de ticks, 0 ou false pour jamais", 2) end
  end
  use_world(self.name)
  modify("item-life", "", "", tostring(n))
end
-- Ouvre (ou referme) le couvercle d'un coffre, d'un coffre piégé, d'une boîte de Shulker ou d'un
-- tonneau, sans que personne ne regarde dedans : ouvert, il le reste jusqu'à setLidOpen(..., false)
-- ou jusqu'à ce que le bloc change.
function World:setLidOpen(x, y, z, open)
  if not (tonumber(x) and tonumber(y) and tonumber(z)) then error("monde:setLidOpen(x, y, z, ouvert)", 2) end
  use_world(self.name)
  modify("lid", math.floor(x) .. " " .. math.floor(y) .. " " .. math.floor(z), "", open == false and "0" or "1")
end
-- Programme une mise à jour de ce bloc dans `ticks` ticks (20 par seconde) : BlockUpdateEvent
-- (cause « scheduled »), et onScheduledUpdate d'un bloc créé
function World:scheduleBlockUpdate(x, y, z, ticks)
  ticks = math.tointeger(math.floor(tonumber(ticks) or 1))
  if not (tonumber(x) and tonumber(y) and tonumber(z)) then error("monde:scheduleBlockUpdate(x, y, z, ticks)", 2) end
  use_world(self.name)
  modify("schedule", math.floor(x) .. " " .. math.floor(y) .. " " .. math.floor(z), "", tostring(math.max(1, ticks or 1)))
end
World.scheduleDelayedBlockUpdate = World.scheduleBlockUpdate

-- ---- Recettes (comme le CraftingManager de PocketMine) ---------------------------------
-- local crafting = server.getCraftingManager()
-- crafting:registerShapedRecipe({ "DDD", " S ", " S " }, { D = "minecraft:emerald", S = "#minecraft:planks" }, server.item("minecraft:diamond_pickaxe"))
-- Un ingrédient : un nom d'objet, un Item, ou « #famille » (« #minecraft:planks », toutes
-- les planches). Le jeu reçoit les recettes ajoutées : elles apparaissent dans son livre.
local CraftingManager = {}
CraftingManager.__index = CraftingManager
CraftingManager.__name = "CraftingManager"
local recipe_count = 0
local function plugin_prefix()
  local p = server.plugin and server.plugin.name or "plugin"
  return (s_gsub(s_lower(tostring(p)), "[^%w_%-%.]", "_"))
end
local function recipe_id(id, output)
  if id ~= nil then
    id = s_gsub(tostring(id), "[%c%s]", "_")
    if not s_find(id, ":", 1, true) then id = plugin_prefix() .. ":" .. id end
    return id
  end
  recipe_count = recipe_count + 1
  return plugin_prefix() .. ":" .. s_gsub(output, "^.*:", "") .. "_" .. recipe_count
end
local function ingredient_name(v, usage)
  if v == nil or v == false or v == "" then return "" end
  if type(v) == "string" then
    local tag = s_match(v, "^#(.+)$") or s_match(v, "^tag:(.+)$")
    if tag then return "tag:" .. full_name(tag) end
    return full_name(v)
  end
  local item = as_item(v, nil, usage)
  if item:isNull() then return "" end
  return item.name
end
local function result_item(result, count, usage)
  local out = as_item(result, count, usage)
  if out:isNull() then error(usage .. " : le résultat est vide", 3) end
  return out
end
-- Recette avec forme : jusqu'à 3 lignes de 3 lettres (espace : case vide), chaque lettre
-- liée à un ingrédient. Rend le nom de la recette (pour removeRecipe).
function CraftingManager:registerShapedRecipe(shape, keys, result, id)
  if type(shape) == "table" and shape.shape then shape, keys, result, id = shape.shape, shape.keys or shape.ingredients, shape.result, shape.id end
  local usage = 'crafting:registerShapedRecipe({ "AAA", " B " }, { A = "minecraft:diamond", B = "#minecraft:planks" }, résultat)'
  if type(shape) ~= "table" or type(keys) ~= "table" or #shape == 0 or #shape > 3 then error(usage, 2) end
  local width = 0
  for _, row in ipairs(shape) do
    if type(row) ~= "string" then error(usage, 2) end
    width = math.max(width, #row)
  end
  if width == 0 or width > 3 then error(usage, 2) end
  local out = result_item(result, nil, usage)
  local cells = {}
  for _, row in ipairs(shape) do
    for x = 1, width do
      local ch = s_sub(row, x, x)
      if ch == "" or ch == " " then
        cells[#cells + 1] = ""
      else
        local v = keys[ch]
        if v == nil then error("registerShapedRecipe : la lettre « " .. ch .. " » n'a pas d'ingrédient", 2) end
        cells[#cells + 1] = ingredient_name(v, usage)
      end
    end
  end
  local rid = recipe_id(id, out.name)
  modify("recipe", rid, "shaped", width .. "\t" .. #shape .. "\t" .. out.name .. "\t" .. out.count .. "\t" .. out.meta .. "\t" .. t_concat(cells, "\t"))
  return rid
end
-- Recette sans forme : de 1 à 9 ingrédients, posés n'importe où dans la grille (un Item de
-- quantité 3 compte pour 3 cases).
function CraftingManager:registerShapelessRecipe(ingredients, result, id)
  if type(ingredients) == "table" and ingredients.ingredients then ingredients, result, id = ingredients.ingredients, ingredients.result, ingredients.id end
  local usage = 'crafting:registerShapelessRecipe({ "minecraft:dirt", "minecraft:sand" }, résultat)'
  if type(ingredients) ~= "table" then error(usage, 2) end
  local out = result_item(result, nil, usage)
  local cells = {}
  for _, v in ipairs(ingredients) do
    local name = ingredient_name(v, usage)
    local times = (getmetatable(v) == Item) and math.max(1, v.count) or 1
    for _ = 1, times do if name ~= "" then cells[#cells + 1] = name end end
  end
  if #cells == 0 or #cells > 9 then error(usage .. " : de 1 à 9 ingrédients", 2) end
  local rid = recipe_id(id, out.name)
  modify("recipe", rid, "shapeless", "0\t0\t" .. out.name .. "\t" .. out.count .. "\t" .. out.meta .. "\t" .. t_concat(cells, "\t"))
  return rid
end
-- Four : `input` cuit donne `result`. options : { xp = 0.35, type = "ore" (aussi au haut
-- fourneau) ou "food" (aussi au fumoir et au feu de camp) }, ou directement l'expérience.
function CraftingManager:registerFurnaceRecipe(input, result, options)
  if type(input) == "table" and getmetatable(input) ~= Item and input.input then input, result, options = input.input, input.result, input end
  local usage = 'crafting:registerFurnaceRecipe("minecraft:rotten_flesh", "minecraft:leather", { xp = 0.1 })'
  local from = ingredient_name(input, usage)
  if from == "" or s_find(from, "^tag:") then error(usage, 2) end
  local out = result_item(result, nil, usage)
  local xp, kind = 0.1, "other"
  if type(options) == "number" then xp = options
  elseif type(options) == "table" then xp = tonumber(options.xp) or xp kind = tostring(options.type or options.kind or kind) end
  modify("recipe", from, "furnace", out.name .. "\t" .. kind .. "\t" .. xp)
end
-- Alambic : le flacon `input` avec `reagent` devient `output`. Un Item garde sa variante
-- (« minecraft:potion » variante 0 : eau) ; un nom vaut pour toutes les variantes (et le
-- résultat garde alors celle du flacon).
function CraftingManager:registerBrewingRecipe(input, reagent, output)
  local usage = 'crafting:registerBrewingRecipe(server.item("minecraft:potion", 1, { meta = 0 }), "minecraft:rotten_flesh", server.item("minecraft:potion", 1, { meta = 4 }))'
  local function meta_of(v) return getmetatable(v) == Item and tostring(v.meta) or "-1" end
  local a, r, o = ingredient_name(input, usage), ingredient_name(reagent, usage), ingredient_name(output, usage)
  if a == "" or r == "" or o == "" or s_find(a .. r .. o, "tag:", 1, true) then error(usage, 2) end
  modify("recipe", a, "brew", meta_of(input) .. "\t" .. r .. "\t" .. o .. "\t" .. meta_of(output))
end
-- Retire une recette d'établi : par le nom que rend register…, ou un objet (toutes ses
-- recettes, celles du jeu comprises).
function CraftingManager:removeRecipe(what)
  if getmetatable(what) == Item then what = what.name end
  if type(what) ~= "string" or what == "" then error('crafting:removeRecipe("minecraft:lectern")', 2) end
  local id = s_gsub(what, "[%c%s]", "_")
  modify("recipe", id, "remove", "")
end
function CraftingManager:removeFurnaceRecipe(input)
  local from = ingredient_name(input, 'crafting:removeFurnaceRecipe("minecraft:sand")')
  if from == "" then error('crafting:removeFurnaceRecipe("minecraft:sand")', 2) end
  modify("recipe", from, "nofurnace", "")
end
function CraftingManager:removeBrewingRecipe(input, reagent)
  local usage = 'crafting:removeBrewingRecipe("minecraft:potion", "minecraft:nether_wart")'
  local a, r = ingredient_name(input, usage), ingredient_name(reagent, usage)
  if a == "" or r == "" then error(usage, 2) end
  modify("recipe", a, "nobrew", r)
end
-- Tailleur de pierre : un bloc donne `result` (avec sa quantité)
function CraftingManager:registerStonecutterRecipe(input, result, id)
  local usage = 'crafting:registerStonecutterRecipe("minecraft:stone", server.item("minecraft:stone_brick_slab", 2))'
  local from = ingredient_name(input, usage)
  if from == "" then error(usage, 2) end
  local out = result_item(result, nil, usage)
  local rid = recipe_id(id, out.name)
  modify("recipe", rid, "stonecutter", from .. "\t" .. out.name .. "\t" .. out.count)
  return rid
end
function CraftingManager:removeStonecutterRecipe(what)
  if getmetatable(what) == Item then what = what.name end
  if type(what) ~= "string" or what == "" then error('crafting:removeStonecutterRecipe("minecraft:stone_brick_slab")', 2) end
  modify("recipe", (s_gsub(what, "[%c%s]", "_")), "nostonecutter", "")
end
-- Table de forgeron : modèle + objet + matière donnent `result` (qui garde l'usure et les
-- enchantements de l'objet)
function CraftingManager:registerSmithingRecipe(template, base, addition, result, id)
  local usage = 'crafting:registerSmithingRecipe("minecraft:netherite_upgrade_smithing_template", "minecraft:diamond_hoe", "minecraft:emerald", "minecraft:netherite_hoe")'
  local t, b, a = ingredient_name(template, usage), ingredient_name(base, usage), ingredient_name(addition, usage)
  if t == "" or b == "" or a == "" then error(usage, 2) end
  local out = result_item(result, nil, usage)
  local rid = recipe_id(id, out.name)
  modify("recipe", rid, "smithing", t .. "\t" .. b .. "\t" .. a .. "\t" .. out.name)
  return rid
end
function CraftingManager:removeSmithingRecipe(what)
  if getmetatable(what) == Item then what = what.name end
  if type(what) ~= "string" or what == "" then error('crafting:removeSmithingRecipe("minecraft:netherite_sword")', 2) end
  modify("recipe", (s_gsub(what, "[%c%s]", "_")), "nosmithing", "")
end
local crafting = setmetatable({}, CraftingManager)
function server.getCraftingManager() return crafting end
server.crafting = crafting

-- ---- Échanges des villageois ------------------------------------------------------------
-- server.trades.add("librarian", { buy = server.item("minecraft:emerald", 5),
--   sell = "minecraft:name_tag", maxUses = 12, level = 1 })
-- Métiers : farmer, fisherman, shepherd, fletcher, librarian, cartographer, cleric, armorer,
-- weaponsmith, toolsmith, butcher, leatherworker, mason, wandering_trader.
local trades = {}
local function trade_args(a, ...)
  if a == trades then return ... end
  return a, ...
end
local function trade_item(v, usage)
  local item = as_item(v, nil, usage)
  if item:isNull() then error(usage, 3) end
  return item
end
function trades.add(...)
  local job, offer = trade_args(...)
  local usage = 'server.trades.add("librarian", { buy = server.item("minecraft:emerald", 5), sell = "minecraft:name_tag" })'
  if type(job) ~= "string" or type(offer) ~= "table" then error(usage, 2) end
  local a = trade_item(offer.buy or offer.buyA or offer[1], usage)
  local b = (offer.buy2 or offer.buyB) and trade_item(offer.buy2 or offer.buyB, usage) or nil
  local sold = trade_item(offer.sell or offer.result, usage)
  modify("trade", job, "add", a.name .. "\t" .. a.count .. "\t" .. (b and b.name or "") .. "\t" .. (b and b.count or 0) .. "\t" .. sold.name .. "\t" .. sold.count .. "\t" .. (tonumber(offer.maxUses) or 12) .. "\t" .. (tonumber(offer.level) or 1))
end
-- Retire les offres (du jeu comprises) qui vendent cet objet
function trades.remove(...)
  local job, sold = trade_args(...)
  if type(job) ~= "string" then error('server.trades.remove("librarian", "minecraft:bookshelf")', 2) end
  modify("trade", job, "remove", trade_item(sold, 'server.trades.remove("librarian", "minecraft:bookshelf")').name)
end
-- Plus aucune offre pour ce métier (le plugin ajoute ensuite les siennes)
function trades.clear(...)
  local job = trade_args(...)
  if type(job) ~= "string" then error('server.trades.clear("librarian")', 2) end
  modify("trade", job, "clear", "")
end
-- Revient aux offres du jeu
function trades.reset(...)
  local job = trade_args(...)
  if type(job) ~= "string" then error('server.trades.reset("librarian")', 2) end
  modify("trade", job, "reset", "")
end
trades.addOffer, trades.removeOffer, trades.clearOffers = trades.add, trades.remove, trades.clear
server.trades = trades

-- ---- Tables de butin --------------------------------------------------------------------
-- server.lootTables.register("monplugin:tresor", { rolls = { 2, 4 }, entries = {
--   { item = "minecraft:diamond", count = { 1, 3 }, weight = 2 },
--   { item = server.item("minecraft:golden_apple"), weight = 1 } } })
-- Un nom du jeu ("desert_pyramid", "dungeon", "trial_vault"…) remplace la table du jeu.
local lootTables = {}
local loot_copies = {}
local function loot_args(a, ...)
  if a == lootTables then return ... end
  return a, ...
end
local function loot_range(v, default, usage)
  if v == nil then return default, default end
  if type(v) == "number" then
    local n = math.max(0, math.floor(v))
    return n, n
  end
  if type(v) == "table" and tonumber(v[1]) then
    local a, b = math.max(0, math.floor(tonumber(v[1]))), math.max(0, math.floor(tonumber(v[2] or v[1])))
    if a > b then a, b = b, a end
    return a, b
  end
  error(usage, 4)
end
function lootTables.register(...)
  local name, def = loot_args(...)
  local usage = 'server.lootTables.register("monplugin:tresor", { rolls = { 2, 4 }, entries = { { item = "minecraft:diamond", count = { 1, 3 }, weight = 2 } } })'
  if type(name) ~= "string" or name == "" or s_find(name, "[%c%s]") or type(def) ~= "table" then error(usage, 2) end
  local entries = def.entries or def.items
  if type(entries) ~= "table" or #entries == 0 then error(usage, 2) end
  local rmin, rmax = loot_range(def.rolls, 1, usage)
  rmin, rmax = math.min(rmin, 27), math.min(rmax, 27)
  local lines = { rmin .. " " .. rmax }
  local copy = { rolls = { rmin, rmax }, entries = {} }
  for i, e in ipairs(entries) do
    if i > 256 then break end
    if type(e) == "string" or getmetatable(e) == Item then e = { item = e } end
    if type(e) ~= "table" then error(usage, 2) end
    local item = as_item(e.item or e.name or e[1], nil, usage)
    if item:isNull() then error(usage, 2) end
    local cmin, cmax = loot_range(e.count, item.count, usage)
    cmin, cmax = math.min(cmin, 64), math.min(cmax, 64)
    local weight = math.max(0, math.floor(tonumber(e.weight) or 1))
    lines[#lines + 1] = item.name .. "\t" .. cmin .. "\t" .. cmax .. "\t" .. weight .. "\t" .. item.meta
    copy.entries[#copy.entries + 1] = { item = item, min = cmin, max = cmax, weight = weight }
  end
  loot_copies[s_lower(name)] = copy
  modify("loot", name, "register", t_concat(lines, "\n"))
  return name
end
function lootTables.unregister(...)
  local name = loot_args(...)
  if type(name) ~= "string" then error('server.lootTables.unregister("monplugin:tresor")', 2) end
  loot_copies[s_lower(name)] = nil
  modify("loot", name, "remove", "")
end
-- Vrai si ce plugin a enregistré cette table
function lootTables.exists(...)
  local name = loot_args(...)
  return type(name) == "string" and loot_copies[s_lower(name)] ~= nil
end
-- Tire une table de ce plugin : une liste d'Item (pour un coffre, une récompense…)
function lootTables.roll(...)
  local name = loot_args(...)
  local t = type(name) == "string" and loot_copies[s_lower(name)]
  if not t then error('server.lootTables.roll("monplugin:tresor") : table enregistrée par ce plugin', 2) end
  local total = 0
  for _, e in ipairs(t.entries) do total = total + e.weight end
  local out = {}
  if total == 0 then return out end
  for _ = 1, math.random(t.rolls[1], math.max(t.rolls[1], t.rolls[2])) do
    local pick = math.random(total)
    for _, e in ipairs(t.entries) do
      if pick <= e.weight then
        local n = math.random(e.min, math.max(e.min, e.max))
        if n > 0 then out[#out + 1] = e.item:clone() out[#out].count = n end
        break
      end
      pick = pick - e.weight
    end
  end
  return out
end
lootTables.add, lootTables.remove = lootTables.register, lootTables.unregister
server.lootTables = lootTables

-- ---- Ornements d'armure (table de forgeron) ---------------------------------------------
-- server.trims.addPattern("etoile", "monplugin:modele_etoile") : ce modèle donne le motif
-- server.trims.addMaterial("rubis", "monplugin:rubis", "c") : cet objet donne la matière,
-- de cette couleur de texte (§c). Le dessin vient du pack de ressources du plugin.
local trims = {}
local function trim_args(a, ...)
  if a == trims then return ... end
  return a, ...
end
local function trim_name(v, usage)
  if type(v) ~= "string" or not s_find(v, "^[%w_%.:]+$") then error(usage, 3) end
  return s_lower(v)
end
function trims.addPattern(...)
  local name, template = trim_args(...)
  local usage = 'server.trims.addPattern("etoile", "monplugin:modele_etoile")'
  name = trim_name(name, usage)
  local item = as_item(template, nil, usage)
  if item:isNull() then error(usage, 2) end
  modify("trim", name, "pattern", item.name)
end
function trims.addMaterial(...)
  local name, item, color = trim_args(...)
  local usage = 'server.trims.addMaterial("rubis", "monplugin:rubis", "c")'
  name = trim_name(name, usage)
  local it = as_item(item, nil, usage)
  if it:isNull() then error(usage, 2) end
  color = tostring(color or "f")
  modify("trim", name, "material", it.name .. "\t" .. color)
end
server.trims = trims

-- ---- Propriétés de joueur (lues par les packs de ressources) ------------------------------
-- server.playerProperties.define("monplugin:armure", 0, 3) : une propriété entière de 0 à 3,
-- annoncée au jeu pour minecraft:player ; joueur:setProperty("monplugin:armure", 2) la change.
local playerProperties = {}
function playerProperties.define(...)
  local name, min, max = ...
  if name == playerProperties then name, min, max = select(2, ...) end
  local usage = 'server.playerProperties.define("monplugin:nom", 0, 3)'
  if type(name) ~= "string" or not s_find(name, "^[%w_%.]+:[%w_%.]+$") then error(usage, 2) end
  min, max = math.tointeger(min), math.tointeger(max)
  if not min or not max or min > max then error(usage, 2) end
  modify("playerprop", s_lower(name), "define", min .. "\t" .. max)
end
server.playerProperties = playerProperties
-- Le coffre (ou tonneau…) en x, y, z tire cette table à sa première ouverture
function World:setLootTable(x, y, z, name)
  local usage = 'monde:setLootTable(x, y, z, "monplugin:tresor")'
  if not (tonumber(x) and tonumber(y) and tonumber(z)) or type(name) ~= "string" or name == "" or s_find(name, "[%c%s]") then error(usage, 2) end
  use_world(self.name)
  modify("loot", name, "chest", math.floor(x) .. " " .. math.floor(y) .. " " .. math.floor(z))
end

-- ---- Cartes dessinées par un plugin --------------------------------------------------------
-- server.maps.draw("monplugin:plan", pixels) : une carte qui montre une image de 128 × 128
-- pixels (une table de 16 384 couleurs 0xRRGGBB, ligne par ligne, de haut en bas ; -1 ou
-- false : transparent). Rend son numéro, le même à chaque démarrage pour le même nom.
-- server.maps.item(numéro ou nom) : la carte remplie qui la montre, à donner ou à mettre
-- dans un cadre (monde:setFrameItem). Le dessin n'est pas enregistré : redessinez-le à
-- chaque démarrage du plugin (onEnable), avant que les joueurs le voient.
server.maps = server.maps or {}
local function map_id(name)
  if type(name) == "number" then return math.floor(name) end
  local h = 2166136261
  for i = 1, #name do h = ((h ~ string.byte(name, i)) * 16777619) & 0xffffffff end
  return 0x40000000000 + h       -- (loin des numéros des cartes faites en jeu : 1, 2, 3…)
end
server.maps.id = map_id
function server.maps.draw(name, pixels)
  local usage = 'server.maps.draw("monplugin:plan", { 16 384 couleurs 0xRRGGBB })'
  if type(name) ~= "string" or name == "" or type(pixels) ~= "table" or #pixels ~= 128 * 128 then error(usage, 2) end
  local parts = {}
  for i = 1, 128 * 128 do
    local c = pixels[i]
    if c == false or c == -1 or c == nil then parts[i] = "------"
    else parts[i] = string.format("%06x", math.floor(tonumber(c) or 0) & 0xffffff) end
  end
  local id = map_id(name)
  modify("map", tostring(id), "draw", t_concat(parts))
  return id
end
function server.maps.remove(name) modify("map", tostring(map_id(name)), "remove", "") end
function server.maps.item(name, count)
  if type(name) ~= "string" and type(name) ~= "number" then error("server.maps.item(nom ou numéro)", 2) end
  local item = make_item("minecraft:filled_map", count or 1)
  item.lore[#item.lore + 1] = "\u{E000}map " .. map_id(name)
  return item
end
-- Met un objet dans le cadre (minecraft:frame ou glow_frame) posé en x, y, z, tourné de
-- « rotation » huitièmes de tour (0 à 7) ; nil : le cadre est vidé.
function World:setFrameItem(x, y, z, item, rotation)
  local usage = "monde:setFrameItem(x, y, z, objet, rotation)"
  if not (tonumber(x) and tonumber(y) and tonumber(z)) then error(usage, 2) end
  local it = as_item(item, nil, usage)
  use_world(self.name)
  local at = math.floor(x) .. " " .. math.floor(y) .. " " .. math.floor(z)
  local key = "slot:0" .. (rotation ~= nil and ("@" .. (math.floor(tonumber(rotation) or 0) % 8)) or "")
  if it:isNull() then modify("tile", at, key, "0\t")
  else modify("tile", at, key, "1\t" .. sheet_of(it)) end
end

-- ---- Enchantements ------------------------------------------------------------------------
-- server.enchantments.register("vampire", { name = "Vampirisme", maxLevel = 3 }) : un
-- enchantement de plugin, que les objets peuvent porter (objet:addEnchantment("vampire", 2)).
-- Le jeu ne le connaît pas : il s'affiche dans la description, et son effet est celui que le
-- plugin lui donne dans ses événements (objet:getEnchantmentLevel("vampire")).
-- disable(nom) / enable(nom) : retire ou rend un enchantement du jeu à la table d'enchantement.
local enchantments = {}
local function ench_args(a, ...)
  if a == enchantments then return ... end
  return a, ...
end
local function ench_name(n, usage)
  if type(n) ~= "string" or n == "" then error(usage, 3) end
  return (s_gsub(s_lower(n), "^minecraft:", ""))
end
function enchantments.register(...)
  local name, options = ench_args(...)
  local usage = 'server.enchantments.register("vampire", { name = "Vampirisme", maxLevel = 3 })'
  name = ench_name(name, usage)
  if s_find(name, "[^%w_:%-%.]") then error(usage .. " : nom en lettres, chiffres et _", 2) end
  options = type(options) == "table" and options or {}
  local display = s_gsub(tostring(options.name or options.displayName or name), "[%c]", " ")
  local max = math.max(1, math.min(31, math.floor(tonumber(options.maxLevel) or 1)))
  modify("enchant", name, "register", display .. "\t" .. max)
  return name
end
function enchantments.disable(...)
  local name = ench_args(...)
  modify("enchant", ench_name(name, 'server.enchantments.disable("mending")'), "disable", "")
end
function enchantments.enable(...)
  local name = ench_args(...)
  modify("enchant", ench_name(name, 'server.enchantments.enable("mending")'), "enable", "")
end
server.enchantments = enchantments

-- ---- Créatures de plugin : apparition naturelle et IA ------------------------------------
-- server.entities.create(nom, { …,
--   spawn = { weight = 10, group = { 1, 3 }, light = "dark", biomes = { "plains" }, maxNearby = 4 },
--   onTick = function(creature) … end })  -- chaque seconde : creature:walkTo(x, z), attack(joueur), calm()
local thinkers = {}
local base_entity_create = server.entities.create
function server.entities.create(name, values)
  if type(values) == "table" and (values.spawn ~= nil or values.onTick ~= nil) then
    local rest = {}
    for k, v in pairs(values) do rest[k] = v end
    local spawn, think = rest.spawn, rest.onTick
    rest.spawn, rest.onTick = nil, nil
    if spawn ~= nil then
      if type(spawn) ~= "table" then error("spawn attend une table : { weight = 10, light = \"dark\", biomes = { \"plains\" } }", 2) end
      local parts = {}
      local function num(key, v)
        if v == nil then return end
        if type(v) ~= "number" or v ~= v or v < 0 then error("spawn." .. key .. " attend un nombre positif", 3) end
        parts[#parts + 1] = key .. "=" .. v
      end
      local known = { weight = true, group = true, light = true, biomes = true, maxNearby = true, dimension = true }
      for k in pairs(spawn) do if not known[k] then error("spawn : réglage inconnu « " .. tostring(k) .. " » (weight, group, light, biomes, maxNearby, dimension)", 2) end end
      num("weight", spawn.weight)
      local group = spawn.group
      if type(group) == "number" then group = { group, group } end
      if group ~= nil then
        if type(group) ~= "table" then error("spawn.group : un nombre ou { de, à }", 2) end
        num("min", group[1]) num("max", group[2] or group[1])
      end
      num("max_nearby", spawn.maxNearby)
      if spawn.light ~= nil then parts[#parts + 1] = "light=" .. s_gsub(tostring(spawn.light), "[;=]", "") end
      if spawn.dimension ~= nil then parts[#parts + 1] = "dimension=" .. s_gsub(tostring(spawn.dimension), "[;=]", "") end
      if spawn.biomes ~= nil then
        local list = type(spawn.biomes) == "table" and spawn.biomes or { spawn.biomes }
        local names = {}
        for _, b in ipairs(list) do names[#names + 1] = (s_gsub(tostring(b), "[;=,%s]", "")) end
        parts[#parts + 1] = "biomes=" .. t_concat(names, ",")
      end
      rest._spawn = t_concat(parts, ";")
    end
    if think ~= nil then
      if type(think) ~= "function" then error("onTick attend une fonction", 2) end
      rest._think = true
      thinkers[name] = think
      hook("CreatureTickEvent", function(event)
        for _, c in ipairs(event:getEntities()) do
          local fn = thinkers[c.type]
          if fn then fn(c, event) end
        end
      end)
    end
    values = rest
  end
  base_entity_create(name, values)
end
CLASSES.CreatureTickEvent.getEntities = function(self)
  local out = {}
  for i, e in ipairs(self._data.entities or {}) do
    local copy = {}
    for k, v in pairs(e) do copy[k] = v end
    out[i] = setmetatable(copy, Creature)
  end
  return out
end
-- Ordres d'IA : marcher jusqu'à un point, s'en prendre à un joueur (créature hostile), se calmer
function Creature:walkTo(x, z, speed)
  if type(x) ~= "number" or type(z) ~= "number" then error("creature:walkTo(x, z, allure)", 2) end
  if speed ~= nil and type(speed) ~= "number" then error("creature:walkTo(x, z, allure)", 2) end
  local v = string.format("%.3f\t%.3f", x, z)
  if speed then v = v .. string.format("\t%.3f", speed) end
  modify("mob-act", string.format("%d", self.id), "walk", v)
end
-- Comme walkTo, mais par un chemin calculé (recherche A*, 40 blocs autour d'elle) : elle monte
-- les marches d'un bloc, en descend jusqu'à trois, contourne les murs et passe les portes en bois ;
-- bloquée trois secondes, elle cherche un autre chemin ; sans chemin, elle va tout droit. Redemander
-- le même point (à 1,5 bloc près) garde le chemin en cours. `allure` : 1 par défaut.
function Creature:pathTo(x, y, z, speed)
  if type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then error("creature:pathTo(x, y, z, allure)", 2) end
  if speed ~= nil and type(speed) ~= "number" then error("creature:pathTo(x, y, z, allure)", 2) end
  modify("mob-act", string.format("%d", self.id), "path", string.format("%.3f\t%.3f\t%.3f\t%.3f", x, y, z, speed or 1))
end
function Creature:attack(player)
  local name = type(player) == "table" and player.name or player
  if type(name) ~= "string" then error("creature:attack(joueur)", 2) end
  modify("mob-act", string.format("%d", self.id), "attack", (s_gsub(name, "[%c]", "")))
end
function Creature:calm() modify("mob-act", string.format("%d", self.id), "calm", "") end

-- ---- Caméra (comme /camera) ------------------------------------------------------------
-- joueur:camera("set minecraft:free ease 2 in_out_sine pos ~ ~10 ~ rot 30 ~") : une ligne de
-- /camera sans les joueurs visés (les ~ partent du joueur) ; et des raccourcis :
-- joueur:setCamera("minecraft:free", { pos = {x, y, z}, rot = {tangage, lacet},
--   facing = {x, y, z} ou une créature/un joueur, ease = {durée, "in_out_sine"},
--   viewOffset = {x, y}, entityOffset = {x, y, z}, default = true })
-- joueur:clearCamera(), joueur:fadeCamera({ fadeIn, hold, fadeOut, color = {r, v, b} }),
-- joueur:setCameraFov(champ, durée, adoucissement), joueur:clearCameraFov(durée, adoucissement),
-- joueur:attachCamera(entité), joueur:detachCamera(), joueur:setCameraTarget(entité, {x, y, z}),
-- joueur:removeCameraTarget(), joueur:playCameraSpline(nom).
-- server.camera.addPreset("monplugin:vue", { parent = "minecraft:free", pos = {…}, … }) et
-- server.camera.addSpline("monplugin:tour", { time = 10, points = { {x, y, z}, … }, … }).
local function cam_num(v, usage)
  local n = tonumber(v)
  if not n or n ~= n or n == math.huge or n == -math.huge then error(usage, 3) end
  return (string.format("%.4f", n):gsub("%.?0+$", ""))
end
local function cam_entity(v, usage)
  if math.type(v) == "integer" then return "#" .. v end
  if type(v) == "string" and v ~= "" and not s_find(v, '[%c"]') then return '"' .. v .. '"' end
  if type(v) == "table" then
    if getmetatable(v) == Creature and math.type(v.id) == "integer" then return "#" .. v.id end
    if type(v.name) == "string" and v.name ~= "" and not s_find(v.name, '[%c"]') then return '"' .. v.name .. '"' end
  end
  error(usage, 3)
end
local function cam_vec(v, n, usage)
  if type(v) ~= "table" then error(usage, 3) end
  local out = {}
  for i = 1, n do out[i] = cam_num(v[i] or v[({ "x", "y", "z" })[i]], usage) end
  return t_concat(out, " ")
end
local function cam_ease(e, usage)
  if e == nil then return "linear" end
  if type(e) ~= "string" or not s_find(e, "^[%a_]+$") then error(usage, 3) end
  return s_lower(e)
end
local function cam(player, line) modify("camera", player.name, "do", line) end
function Player:camera(line)
  if type(line) ~= "string" or line == "" then error('joueur:camera("set minecraft:free pos ~ ~10 ~")', 2) end
  cam(self, (s_gsub(line, "[%c]", " ")))
end
function Player:setCamera(preset, o)
  local usage = 'joueur:setCamera("minecraft:free", { pos = {x, y, z}, rot = {tangage, lacet}, ease = {2, "linear"} })'
  if type(preset) ~= "string" or not s_find(preset, "^[%w_%.:]+$") or (o ~= nil and type(o) ~= "table") then error(usage, 2) end
  o = o or {}
  local line = { "set", preset }
  if o.ease ~= nil then
    if type(o.ease) ~= "table" then error(usage, 2) end
    line[#line + 1] = "ease " .. cam_num(o.ease[1] or o.ease.time, usage) .. " " .. cam_ease(o.ease[2] or o.ease.type, usage)
  end
  if o.pos ~= nil then line[#line + 1] = "pos " .. cam_vec(o.pos, 3, usage) end
  if o.rot ~= nil then line[#line + 1] = "rot " .. cam_num(o.rot[1] or o.rot.pitch, usage) .. " " .. cam_num(o.rot[2] or o.rot.yaw, usage) end
  if o.facing ~= nil then
    local f = o.facing
    if type(f) == "table" and getmetatable(f) == nil and (f[1] ~= nil or f.x ~= nil) then
      line[#line + 1] = "facing " .. cam_vec(f, 3, usage)
    else
      line[#line + 1] = "facing " .. cam_entity(f, usage)
    end
  end
  if o.viewOffset ~= nil then line[#line + 1] = "view_offset " .. cam_vec(o.viewOffset, 2, usage) end
  if o.entityOffset ~= nil then line[#line + 1] = "entity_offset " .. cam_vec(o.entityOffset, 3, usage) end
  if o.default then line[#line + 1] = "default" end
  cam(self, t_concat(line, " "))
end
function Player:clearCamera() cam(self, "clear") end
function Player:fadeCamera(o)
  local usage = "joueur:fadeCamera({ fadeIn = 0.5, hold = 1, fadeOut = 0.5, color = {0, 0, 0} })"
  if o ~= nil and type(o) ~= "table" then error(usage, 2) end
  o = o or {}
  local line = "fade"
  if o.fadeIn ~= nil or o.hold ~= nil or o.fadeOut ~= nil then
    line = line .. " time " .. cam_num(o.fadeIn or 0, usage) .. " " .. cam_num(o.hold or 0, usage) .. " " .. cam_num(o.fadeOut or 0, usage)
  end
  if o.color ~= nil then
    local c = o.color
    if type(c) ~= "table" then error(usage, 2) end
    line = line .. string.format(" color %d %d %d", math.floor(tonumber(c[1] or c.r) or 0), math.floor(tonumber(c[2] or c.g) or 0), math.floor(tonumber(c[3] or c.b) or 0))
  end
  cam(self, line)
end
function Player:setCameraFov(fov, time, ease)
  local usage = 'joueur:setCameraFov(champ, durée, "linear")'
  cam(self, "fov_set " .. cam_num(fov, usage) .. " " .. cam_num(time or 0, usage) .. " " .. cam_ease(ease, usage))
end
function Player:clearCameraFov(time, ease)
  local usage = 'joueur:clearCameraFov(durée, "linear")'
  cam(self, "fov_clear " .. cam_num(time or 0, usage) .. " " .. cam_ease(ease, usage))
end
function Player:attachCamera(entity) cam(self, "attach_to_entity " .. cam_entity(entity, "joueur:attachCamera(créature ou joueur)")) end
function Player:detachCamera() cam(self, "detach_from_entity") end
function Player:setCameraTarget(entity, offset)
  local usage = "joueur:setCameraTarget(créature ou joueur, {x, y, z})"
  local line = "target_entity " .. cam_entity(entity, usage)
  if offset ~= nil then line = line .. " target_center_offset " .. cam_vec(offset, 3, usage) end
  cam(self, line)
end
function Player:removeCameraTarget() cam(self, "remove_target") end
function Player:playCameraSpline(name)
  if type(name) ~= "string" or name == "" or s_find(name, "[%s%c\"]") then error('joueur:playCameraSpline("monplugin:tour")', 2) end
  cam(self, "play_spline " .. name)
end
server.camera = server.camera or {}
local preset_keys = { pos = 3, rot = 2, rotationSpeed = 1, snapToTarget = 1, horizontalLimit = 2, verticalLimit = 2, continueTargeting = 1, trackingRadius = 1, viewOffset = 2, entityOffset = 3, radius = 1, minYaw = 1, maxYaw = 1, audioListener = 1, playerEffects = 1, controlScheme = 1 }
function server.camera.addPreset(name, o)
  local usage = 'server.camera.addPreset("monplugin:vue", { parent = "minecraft:free", pos = {x, y, z}, rot = {tangage, lacet} })'
  if type(name) ~= "string" or not s_find(name, "^[%w_%.]+:[%w_%.]+$") or (o ~= nil and type(o) ~= "table") then error(usage, 2) end
  o = o or {}
  local parts = {}
  if o.parent ~= nil then
    if type(o.parent) ~= "string" or not s_find(o.parent, "^[%w_%.:]+$") then error(usage, 2) end
    parts[#parts + 1] = "parent=" .. o.parent
  end
  for k, n in pairs(preset_keys) do
    local v = o[k]
    if v ~= nil then
      if type(v) == "boolean" then v = v and 1 or 0 end
      if k == "audioListener" and type(v) == "string" then v = (v == "player") and 1 or 0 end
      parts[#parts + 1] = k .. "=" .. (n == 1 and cam_num(v, usage) or cam_vec(v, n, usage))
    end
  end
  modify("camera-preset", s_lower(name), "add", t_concat(parts, "\t"))
end
function server.camera.addSpline(name, o)
  local usage = 'server.camera.addSpline("monplugin:tour", { time = 10, points = { {x, y, z}, {x, y, z} } })'
  if type(name) ~= "string" or name == "" or s_find(name, "[%s%c\"]") or type(o) ~= "table" or type(o.points) ~= "table" then error(usage, 2) end
  local pts = {}
  for i, p in ipairs(o.points) do pts[i] = cam_vec(p, 3, usage) end
  local parts = { "time=" .. cam_num(o.time, usage), "linear=" .. ((o.linear or o.type == "linear") and 1 or 0), "points=" .. t_concat(pts, " ") }
  -- progress = { {valeur, instant, "adoucissement"}, … } ; rotations = { {tangage, lacet, roulis, instant, "adoucissement"}, … }
  local prog, prog_e = {}, {}
  for i, k in ipairs(o.progress or {}) do
    if type(k) ~= "table" then error(usage, 2) end
    prog[i] = cam_num(k[1], usage) .. " " .. cam_num(k[2], usage); prog_e[i] = cam_ease(k[3], usage)
  end
  local rot, rot_e = {}, {}
  for i, k in ipairs(o.rotations or {}) do
    if type(k) ~= "table" then error(usage, 2) end
    rot[i] = cam_num(k[1], usage) .. " " .. cam_num(k[2], usage) .. " " .. cam_num(k[3], usage) .. " " .. cam_num(k[4], usage); rot_e[i] = cam_ease(k[5], usage)
  end
  if #prog > 0 then parts[#parts + 1] = "progress=" .. t_concat(prog, " "); parts[#parts + 1] = "progressEase=" .. t_concat(prog_e, " ") end
  if #rot > 0 then parts[#parts + 1] = "rotations=" .. t_concat(rot, " "); parts[#parts + 1] = "rotationsEase=" .. t_concat(rot_e, " ") end
  modify("camera-spline", name, "add", t_concat(parts, "\t"))
end

keep.Item, keep.Tile = true, true
end)()
