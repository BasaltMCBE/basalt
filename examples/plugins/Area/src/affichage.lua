-- Montrer des zones et des sélections avec des particules (visibles du seul joueur).
local A = {}

-- Points du contour d'une zone, pour les particules (2 000 au plus)
function A.contour(z)
  local pts = {}
  local function ajout(x, y, zz) if #pts < 2000 then pts[#pts + 1] = { x, y, zz } end end
  if z.forme == "cuboide" then
    local a, b = z.min, { x = z.max.x + 1, y = z.max.y + 1, z = z.max.z + 1 }
    local pas = math.max(1, math.floor(math.max(b.x - a.x, b.y - a.y, b.z - a.z) / 40))
    for x = a.x, b.x, pas do for _, y in ipairs({ a.y, b.y }) do for _, zz in ipairs({ a.z, b.z }) do ajout(x, y, zz) end end end
    for y = a.y, b.y, pas do for _, x in ipairs({ a.x, b.x }) do for _, zz in ipairs({ a.z, b.z }) do ajout(x, y, zz) end end end
    for zz = a.z, b.z, pas do for _, x in ipairs({ a.x, b.x }) do for _, y in ipairs({ a.y, b.y }) do ajout(x, y, zz) end end end
  elseif z.forme == "sphere" then
    local cx, cy, cz, r = z.centre.x + 0.5, z.centre.y + 0.5, z.centre.z + 0.5, z.rayon
    local n = math.min(120, math.max(24, math.floor(r * 6)))
    for i = 0, n - 1 do
      local a = i / n * 2 * math.pi
      ajout(cx + r * math.cos(a), cy, cz + r * math.sin(a))
      ajout(cx + r * math.cos(a), cy + r * math.sin(a), cz)
      ajout(cx, cy + r * math.cos(a), cz + r * math.sin(a))
    end
  end
  return pts
end

-- Les 12 arêtes d'un cuboïde de blocs (bornes comprises)
function A.boite(min, max)
  return A.contour({ forme = "cuboide", min = min, max = max })
end

-- Affiche ces points pendant `secondes` (une fois par seconde) ; un nouvel affichage
-- remplace le précédent pour ce joueur.
local taches = {}
function A.montrer(joueur, pts, secondes)
  local cle = joueur:getName():lower()
  if taches[cle] then taches[cle]:cancel() end
  local fois = 0
  local tache
  local function dessiner()
    for _, p in ipairs(pts) do joueur:spawnParticle("minecraft:villager_happy", p[1], p[2], p[3]) end
  end
  dessiner()
  tache = server.getScheduler():scheduleRepeatingTask(function()
    fois = fois + 1
    if fois >= (secondes or 10) or not joueur:isOnline() then
      taches[cle] = nil
      return tache:cancel()
    end
    dessiner()
  end, 20)
  taches[cle] = tache
end

return A
