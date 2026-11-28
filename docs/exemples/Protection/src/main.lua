-- Personne ne casse ni ne pose de bloc près du centre du monde, sauf les opérateurs.
-- Copiez le dossier Protection dans plugins/, puis tapez « reload » dans la console.

local config = server.getConfig({
  rayon = 30,
  message = "Cette zone est protégée.",
})

-- Le bloc (x, z) est-il dans la zone protégée ?
local function protege(bloc)
  return math.abs(bloc:getX()) <= config.rayon and math.abs(bloc:getZ()) <= config.rayon
end

local Gardien = {}

-- Annuler l'événement annule le geste du joueur
function Gardien:onBlockBreak(event)
  local joueur = event:getPlayer()
  if protege(event:getBlock()) and not joueur:isOp() then
    joueur:sendMessage(TextFormat.RED .. config.message)
    event:cancel()
  end
end

function Gardien:onBlockPlace(event)
  if protege(event:getBlock()) and not event:getPlayer():isOp() then
    event:cancel()
  end
end

function Gardien:onPlayerInteract(event)
  if protege(event:getBlock()) and not event:getPlayer():isOp() then
    event:cancel()
  end
end

server.registerEvents(Gardien)
