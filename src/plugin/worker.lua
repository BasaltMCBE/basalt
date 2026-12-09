-- Fil de travail d'une AsyncTask (voir worker.rs). Ce Lua neuf ne connaît ni `server`, ni
-- les joueurs, ni le monde : seulement le fichier de la tâche, ses champs, et le langage.
local src, module, data, protected, plugin = __src, __module, __data, __protected, __plugin
local emit = __emit
__src, __module, __data, __protected, __plugin, __emit = nil, nil, nil, nil, nil, nil
local real_load, real_loadfile = load, loadfile
local s_find, s_match, s_gsub = string.find, string.match, string.gsub

-- Le chien de garde (temps/mémoire, voir worker.rs) lève une erreur « basalt: limite … » pour
-- arrêter une tâche qui part en vrille. Comme pour les plugins (sandbox.lua), `pcall`/`xpcall`/
-- `coroutine.resume` sont remplacés pour la relancer : sinon un `onRun` qui fait
-- `while true do pcall(...) end` l'avalait et occupait un fil du bassin à 100 % sans fin.
-- `is_limit` passe par des copies de `type`/`string.sub` hors de portée de la tâche.
do
  local r_type, s_sub = type, string.sub
  local real_pcall, real_xpcall, real_error, real_resume = pcall, xpcall, error, coroutine.resume
  local pack, unpack = table.pack, table.unpack
  local function is_limit(e)
    return r_type(e) == "string" and s_sub(e, 1, 15) == "basalt: limite "
  end
  pcall = function(f, ...)
    local t = pack(real_pcall(f, ...))
    if not t[1] and is_limit(t[2]) then real_error(t[2], 0) end
    return unpack(t, 1, t.n)
  end
  xpcall = function(f, h, ...)
    local t = pack(real_xpcall(f, function(e)
      if is_limit(e) then return e end
      return h(e)
    end, ...))
    if not t[1] and is_limit(t[2]) then real_error(t[2], 0) end
    return unpack(t, 1, t.n)
  end
  coroutine.resume = function(co, ...)
    local t = pack(real_resume(co, ...))
    if not t[1] and is_limit(t[2]) then real_error(t[2], 0) end
    return unpack(t, 1, t.n)
  end
end

-- Valeurs simples écrites en Lua, comme server.saveData : textes, nombres, vrai/faux, tables.
local function serialize(v, depth)
  depth = depth + 1
  if depth > 32 then error("données trop imbriquées", 0) end
  local t = type(v)
  if t == "string" then return string.format("%q", v) end
  if t == "number" then
    if v ~= v or v == math.huge or v == -math.huge then return "0" end
    if math.type(v) == "integer" then return tostring(v) end
    return string.format("%.17g", v)
  end
  if t == "boolean" then return tostring(v) end
  if t == "nil" then return "nil" end
  if t == "table" then
    if getmetatable(v) ~= nil then error("un objet (table avec métatable) ne peut pas revenir au plugin", 0) end
    local parts = {}
    for k, x in pairs(v) do
      local tk = type(k)
      if tk ~= "string" and tk ~= "number" then error("clé de type " .. tk .. " : seuls textes et nombres", 0) end
      parts[#parts + 1] = "[" .. serialize(k, depth) .. "]=" .. serialize(x, depth)
    end
    return "{" .. table.concat(parts, ",") .. "}"
  end
  error("une valeur de type " .. t .. " ne peut pas revenir au plugin", 0)
end

-- Classes, comme dans le plugin : local MaTache = class(AsyncTask)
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
  if parent then
    for _, key in ipairs({ "__tostring", "__eq", "__lt", "__le", "__len", "__add", "__sub", "__mul", "__div", "__concat", "__call" }) do
      cls[key] = rawget(parent, key)
    end
  end
  return setmetatable(cls, class_meta)
end

local result = { has = false }
local function main_thread_only(what)
  return function() error(what .. " : seulement sur le fil du serveur (pas dans onRun)", 2) end
end
AsyncTask = class()
function AsyncTask:onRun() end
function AsyncTask:onCompletion() end
function AsyncTask:onProgressUpdate(progress) end
function AsyncTask:onError() end
function AsyncTask:setResult(value) result.value, result.has = value, true end
function AsyncTask:getResult() return result.value end
function AsyncTask:hasResult() return result.has end
function AsyncTask:isCrashed() return false end
function AsyncTask:isFinished() return false end
-- Envoie une nouvelle au plugin : il la reçoit dans onProgressUpdate, sur son fil.
function AsyncTask:publishProgress(progress)
  local ok, text = pcall(serialize, progress, 0)
  if not ok then error("publishProgress : " .. text, 2) end
  return emit(text)
end
AsyncTask.storeLocal = main_thread_only("storeLocal")
AsyncTask.fetchLocal = main_thread_only("fetchLocal")

-- require : les fichiers du plugin, dans src/
if protected then
  local loaded = {}
  local standard = { string = string, table = table, math = math, utf8 = utf8, coroutine = coroutine }
  require = function(name)
    name = tostring(name)
    if standard[name] then return standard[name] end
    if loaded[name] ~= nil then return loaded[name] end
    if not s_match(name, "^[%w_%-%.]+$") or s_find(name, "..", 1, true) then
      error("basalt: require refusé : " .. name, 2)
    end
    local f, err = real_loadfile(src .. s_gsub(name, "%.", "/") .. ".lua", "t", _G)
    if not f then error("basalt: require : « " .. name .. " » introuvable dans src/ (" .. tostring(err) .. ")", 2) end
    local r = f(name)
    if r == nil then r = true end
    loaded[name] = r
    return r
  end
  -- Le même bac à sable que le plugin : rien vers le système
  io, os, package, debug, dofile, loadfile, load, collectgarbage = nil, nil, nil, nil, nil, nil, nil, nil
  string.dump = nil
else
  package.path = src .. "?.lua;" .. src .. "?/init.lua;" .. package.path
end

local cls = require(module)
if type(cls) ~= "table" or getmetatable(cls) ~= class_meta or not is_a(setmetatable({}, cls), AsyncTask) then
  error("src/" .. s_gsub(module, "%.", "/") .. ".lua doit rendre une classe héritée de AsyncTask (return MaTache)", 0)
end
local fields = real_load("return " .. data, "=champs", "t", {})()
local task = setmetatable(fields, cls)
task:onRun()
if not result.has then return "" end
local ok, text = pcall(serialize, result.value, 0)
if not ok then error("setResult : " .. text, 0) end
return text
