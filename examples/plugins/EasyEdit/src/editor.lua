-- Opérations : les blocs à poser sont parcourus par tranches, à chaque tick, chaque tranche
-- s'arrêtant au bout de quelques millièmes de seconde. Une opération, même de plusieurs
-- millions de blocs, ne bloque donc jamais le serveur et n'est jamais coupée par lui.
-- Seuls les blocs qui changent vraiment sont gardés dans l'historique, pour pouvoir annuler
-- et refaire (dans la limite de history-blocks).
local config = require("config")
local positions = require("positions")

local editor = {}
local world = server.getWorld()
local queue = {}
local histories = {} -- pseudo -> { undo = {…}, redo = {…} }

-- Temps de travail par tick, en millisecondes (un tick dure 50 ms)
local BUDGET_MS = 15

-- Historique annuler / refaire d'un joueur.
function editor.history(name)
  histories[name] = histories[name] or { undo = {}, redo = {} }
  return histories[name]
end

-- Met une opération en file. `source()` donne, à chaque appel, le bloc suivant :
-- x, y, z, nouvel état (nil : bloc laissé tel quel), ou rien quand c'est fini.
local function push(player, label, kind, total, source)
  queue[#queue + 1] = {
    player = player:getName(), label = label, kind = kind or "do", total = total, source = source,
    visited = 0, changed = 0, recording = true,
    done_keys = {}, done_olds = {}, done_news = {},
  }
  if #queue > 1 or total > config.PER_TICK then
    player:sendMessage("§7" .. label .. " : " .. total .. " blocs, en cours…")
  end
end

-- Nouvelle opération à partir de listes : `keys` (positions rangées) et `news` (états).
-- `kind` : "do" (nouvelle, par défaut), "undo" ou "redo".
function editor.enqueue(player, label, keys, news, kind)
  if #keys == 0 then
    player:sendMessage("§70 bloc modifié.")
    return
  end
  local i = 0
  push(player, label, kind, #keys, function()
    i = i + 1
    local k = keys[i]
    if not k then return nil end
    local x, y, z = positions.unpack(k)
    return x, y, z, news[i]
  end)
end

-- Nouvelle opération sur un volume, sans liste préparée : chaque bloc est examiné au moment
-- de le traiter. `keep(x, y, z)` (facultatif) dit s'il est concerné, `choose(x, y, z)` donne
-- son nouvel état.
function editor.region(player, label, r, keep, choose)
  local sx, sz = r.x2 - r.x1 + 1, r.z2 - r.z1 + 1
  local total = sx * (r.y2 - r.y1 + 1) * sz
  local i = -1
  push(player, label, "do", total, function()
    i = i + 1
    if i >= total then return nil end
    local y = r.y1 + i // (sx * sz)
    local rest = i % (sx * sz)
    local x, z = r.x1 + rest // sz, r.z1 + rest % sz
    if keep and not keep(x, y, z) then return x, y, z, nil end
    return x, y, z, choose(x, y, z)
  end)
end

-- Range une opération terminée dans l'historique de son joueur.
local function remember(op)
  if #op.done_keys == 0 then return end
  local h = editor.history(op.player)
  local entry = { keys = op.done_keys, olds = op.done_olds, news = op.done_news, label = op.label }
  if op.kind == "undo" then
    -- Refaire, c'est rejouer l'opération d'origine : avant = après l'annulation, et inversement
    entry.olds, entry.news = entry.news, entry.olds
    h.redo[#h.redo + 1] = entry
  else
    if op.kind == "do" then h.redo = {} end
    h.undo[#h.undo + 1] = entry
    if #h.undo > config.HISTORY then table.remove(h.undo, 1) end
  end
  -- Historique borné en nombre de blocs, tous joueurs confondus : les plus anciens partent
  local total = 0
  for _, hh in pairs(histories) do
    for _, e in ipairs(hh.undo) do total = total + #e.keys end
    for _, e in ipairs(hh.redo) do total = total + #e.keys end
  end
  while total > config.HISTORY_BLOCKS and #h.undo > 1 do
    total = total - #h.undo[1].keys
    table.remove(h.undo, 1)
  end
end

-- Termine l'opération en tête de file et prévient son joueur.
local function finish(op)
  table.remove(queue, 1)
  if op.recording then remember(op) end
  local who = server.getPlayer(op.player)
  if who then
    local verb = op.kind == "undo" and "annulés" or "modifiés"
    who:sendMessage("§a" .. op.label .. " : " .. op.changed .. " blocs " .. verb .. ".")
    if not op.recording then
      who:sendMessage("§7(trop de blocs pour l'historique : cette opération ne s'annule pas avec /undo)")
    end
  end
end

-- Une tranche de la première opération en attente : jusqu'à PER_TICK blocs posés, et au
-- plus BUDGET_MS millisecondes de travail.
local function tick()
  local op = queue[1]
  if not op then return end
  local start = server.millis()
  local writes, w, posed = {}, 0, 0
  local source = op.source
  local done = false
  local n = 0
  while true do
    local x, y, z, new = source()
    if not x then
      done = true
      break
    end
    op.visited = op.visited + 1
    if new then
      local old = world:getBlockState(x, y, z)
      if old and old ~= new then
        op.changed = op.changed + 1
        if op.recording then
          if op.changed > config.HISTORY_BLOCKS then
            -- Au-delà, l'opération n'est plus annulable : on cesse d'en garder la trace
            op.recording = false
            op.done_keys, op.done_olds, op.done_news = {}, {}, {}
          else
            local c = op.changed
            op.done_keys[c], op.done_olds[c], op.done_news[c] = positions.pack(x, y, z), old, new
          end
        end
        writes[w + 1], writes[w + 2], writes[w + 3], writes[w + 4] = x, y, z, new
        w = w + 4
        posed = posed + 1
      end
    end
    n = n + 1
    if posed >= config.PER_TICK or (n % 256 == 0 and server.millis() - start > BUDGET_MS) then break end
  end
  if w > 0 then world:setBlocks(writes) end
  if done then finish(op) end
end

-- Lance le travail par tranches, à chaque tick.
function editor.start()
  server.getScheduler():scheduleRepeatingTask(tick, 1)
end

return editor
