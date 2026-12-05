-- /set, /replace, /walls, /count
local selection = require("selection")
local pattern = require("pattern")
local editor = require("editor")
local command = require("commands.util").command

local world = server.getWorld()
local AIR = server.blockState("minecraft:air")

command("set", "/set <bloc>", function(player, args)
  if not args[1] then return false end
  local r, choose = selection.region(player), pattern(player, args[1])
  if not (r and choose) then return end
  editor.region(player, "Remplissage", r, nil, choose)
end)

command("replace", "/replace <ancien> <nouveau>", function(player, args)
  if not (args[1] and args[2]) then return false end
  local r, choose = selection.region(player), pattern(player, args[2])
  if not (r and choose) then return end
  local from = server.blockState(args[1])
  if not from then
    player:sendMessage("§cBloc inconnu : " .. args[1])
    return
  end
  -- Tous les états de l'ancien bloc (orientation, couleur…) sont remplacés ; chaque bloc est
  -- lu au moment de le traiter
  local from_name = server.blockName(from)
  local names = {}
  editor.region(player, "Remplacement", r, function(x, y, z)
    local state = world:getBlockState(x, y, z)
    if not state then return false end
    local name = names[state]
    if name == nil then
      name = server.blockName(state) or false
      names[state] = name
    end
    return name == from_name
  end, choose)
end)

command("walls", "/walls <bloc>", function(player, args)
  if not args[1] then return false end
  local r, choose = selection.region(player), pattern(player, args[1])
  if not (r and choose) then return end
  editor.region(player, "Murs", r, function(x, _, z)
    return x == r.x1 or x == r.x2 or z == r.z1 or z == r.z2
  end, choose)
end)

command("count", "/count [bloc]", function(player, args)
  local r = selection.region(player)
  if not r then return end
  local name
  if args[1] then
    local wanted = server.blockState(args[1])
    if not wanted then
      player:sendMessage("§cBloc inconnu : " .. args[1])
      return
    end
    name = server.blockName(wanted)
  end
  -- Compté couche par couche, quelques millièmes de seconde par tick : une très grande
  -- sélection ne bloque pas le serveur
  local who, y, count, names = player:getName(), r.y1, 0, {}
  server.getScheduler():scheduleRepeatingTask(function(timer)
    local start = server.millis()
    while y <= r.y2 and server.millis() - start < 15 do
      for _, s in ipairs(world:getBlocks(r.x1, y, r.z1, r.x2, y, r.z2)) do
        if name then
          local n = names[s]
          if n == nil then
            n = server.blockName(s) or false
            names[s] = n
          end
          if n == name then count = count + 1 end
        elseif s ~= AIR then
          count = count + 1
        end
      end
      y = y + 1
    end
    if y > r.y2 then
      timer:cancel()
      local p = server.getPlayer(who)
      if p then p:sendMessage("§a" .. count .. " blocs.") end
    end
  end, 1)
end)
