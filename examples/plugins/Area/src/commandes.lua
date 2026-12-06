-- /area : créer, régler et supprimer les zones.
local zones = require("zones")
local flags = require("flags")
local config = require("config")
local selection = require("selection")
local protection = require("protection")
local affichage = require("affichage")

local function dire(joueur, texte)
  if joueur then joueur:sendMessage(texte) else server.log((texte:gsub("§.", ""))) end
end

local function entier(v) local n = tonumber(v) return n and math.floor(n) end

-- Trois nombres à partir de args[i], sinon la position du joueur
local function point(args, i, joueur)
  local x, y, z = tonumber(args[i]), tonumber(args[i + 1]), tonumber(args[i + 2])
  if x and y and z then return math.floor(x), math.floor(y), math.floor(z) end
  if joueur then
    x, y, z = joueur:getPosition()
    return math.floor(x), math.floor(y), math.floor(z)
  end
  return nil
end

-- Monde : celui nommé, sinon celui du joueur, sinon le principal
local function monde_de(nom, joueur)
  if nom then
    if not server.worlds.isLoaded(nom) then return nil end
    for _, m in ipairs(server.worlds.list()) do
      if m:lower() == nom:lower() then return m end
    end
  end
  return joueur and joueur:getWorld() or server.worlds.default()
end

local function nouvelle(joueur, nom)
  if not zones.nom_valide(nom) then
    dire(joueur, "§cNom refusé : lettres, chiffres, - et _ seulement (32 au plus).")
    return false
  end
  if zones.get(nom) then
    dire(joueur, "§cLa zone " .. nom .. " existe déjà (/area supprimer " .. nom .. " d'abord).")
    return false
  end
  return true
end

local function trouver(joueur, nom, usage)
  if not nom then dire(joueur, "§cUsage : " .. usage) return nil end
  local z = zones.get(nom)
  if not z then dire(joueur, "§cAucune zone nommée " .. nom .. " (voir /area liste).") end
  return z
end

local function creee(joueur, z)
  local refus = {}
  for _, f in ipairs(flags.liste) do
    if z.flags[f[1]] == false then refus[#refus + 1] = f[1] end
  end
  dire(joueur, "§aZone " .. z.nom .. " créée dans " .. z.monde .. " : " .. zones.forme(z) .. ".")
  if joueur and z.forme ~= "monde" then affichage.montrer(joueur, affichage.contour(z), 10) end
  dire(joueur, "§7Refusé : " .. (#refus > 0 and table.concat(refus, ", ") or "rien") .. ". Réglez avec /area flag " .. z.nom .. " <flag> <on|off>.")
end

local actions = {}
local aide = {}

aide[#aide + 1] = "pos1 [x y z] §7/ §fpos2 [x y z] §7: coins d'un cuboïde (ou clic gauche / droit avec la baguette)"
function actions.pos1(joueur, args)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  selection.coin(joueur, 1, point(args, 1, joueur))
end
function actions.pos2(joueur, args)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  selection.coin(joueur, 2, point(args, 1, joueur))
end

aide[#aide + 1] = "baguette §7: donne la baguette de sélection (clic gauche = coin 1, clic droit = coin 2)"
function actions.baguette(joueur)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  joueur:give(config.baguette, 1, { name = "§6Baguette Area", lore = { "§7Clic gauche : coin 1", "§7Clic droit : coin 2" } })
  dire(joueur, "§aBaguette donnée : clic gauche sur un bloc = coin 1, clic droit = coin 2, puis /area creer <nom>.")
end

aide[#aide + 1] = "selection §7: montre les coins choisis (et le cuboïde entre eux) pendant 10 secondes"
function actions.selection(joueur)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  if not selection.montrer(joueur) then
    dire(joueur, "§7Aucun coin choisi : /area pos1 et /area pos2, ou la baguette (" .. config.baguette .. ").")
  end
end

aide[#aide + 1] = "creer <nom> §7: cuboïde entre les deux coins choisis"
function actions.creer(joueur, args)
  local nom = args[1]
  if not nom then return dire(joueur, "§cUsage : /area creer <nom>") end
  if not joueur then return dire(joueur, "Depuis la console : /area cuboide <nom> <x1 y1 z1 x2 y2 z2> [monde]") end
  local monde, min, max = selection.boite(joueur)
  if not monde then return dire(joueur, "§cChoisissez d'abord deux coins : /area pos1 et /area pos2, ou la baguette (" .. config.baguette .. ").") end
  if not nouvelle(joueur, nom) then return end
  creee(joueur, zones.creer({ nom = nom, monde = monde, forme = "cuboide", min = min, max = max }, config.refuses))
end

aide[#aide + 1] = "cuboide <nom> <x1 y1 z1 x2 y2 z2> [monde] §7: cuboïde par ses coordonnées"
function actions.cuboide(joueur, args)
  local nom = args[1]
  local v = {}
  for i = 2, 7 do v[i - 1] = entier(args[i]) end
  if not (nom and v[6]) then return dire(joueur, "§cUsage : /area cuboide <nom> <x1 y1 z1 x2 y2 z2> [monde]") end
  local monde = monde_de(args[8], joueur)
  if not monde then return dire(joueur, "§cLe monde " .. args[8] .. " n'est pas ouvert.") end
  if not nouvelle(joueur, nom) then return end
  local min = { x = math.min(v[1], v[4]), y = math.min(v[2], v[5]), z = math.min(v[3], v[6]) }
  local max = { x = math.max(v[1], v[4]), y = math.max(v[2], v[5]), z = math.max(v[3], v[6]) }
  creee(joueur, zones.creer({ nom = nom, monde = monde, forme = "cuboide", min = min, max = max }, config.refuses))
end

aide[#aide + 1] = "sphere <nom> <rayon> [x y z] [monde] §7: sphère autour de vous ou d'un point"
function actions.sphere(joueur, args)
  local nom, rayon = args[1], tonumber(args[2])
  if not (nom and rayon and rayon > 0) then return dire(joueur, "§cUsage : /area sphere <nom> <rayon> [x y z] [monde]") end
  local x, y, z = point(args, 3, joueur)
  if not x then return dire(joueur, "§cDepuis la console, donnez le centre : /area sphere <nom> <rayon> <x y z> [monde]") end
  local monde = monde_de(tonumber(args[3]) and args[6] or args[3], joueur)
  if not monde then return dire(joueur, "§cCe monde n'est pas ouvert.") end
  if not nouvelle(joueur, nom) then return end
  creee(joueur, zones.creer({ nom = nom, monde = monde, forme = "sphere", centre = { x = x, y = y, z = z }, rayon = rayon }, config.refuses))
end

aide[#aide + 1] = "monde <nom> [monde] §7: zone qui couvre tout un monde (priorité -1)"
function actions.monde(joueur, args)
  local nom = args[1]
  if not nom then return dire(joueur, "§cUsage : /area monde <nom> [monde]") end
  local monde = monde_de(args[2], joueur)
  if not monde then return dire(joueur, "§cLe monde " .. args[2] .. " n'est pas ouvert.") end
  if not nouvelle(joueur, nom) then return end
  -- (aucun flag refusé d'office : on règle soi-même ce que tout le monde doit respecter)
  creee(joueur, zones.creer({ nom = nom, monde = monde, forme = "monde", priorite = -1 }, {}))
end

aide[#aide + 1] = "supprimer <nom>"
function actions.supprimer(joueur, args)
  local z = trouver(joueur, args[1], "/area supprimer <nom>")
  if not z then return end
  zones.supprimer(z.nom)
  dire(joueur, "§aZone " .. z.nom .. " supprimée.")
end

aide[#aide + 1] = "renommer <nom> <nouveau>"
function actions.renommer(joueur, args)
  local z = trouver(joueur, args[1], "/area renommer <nom> <nouveau>")
  if not z then return end
  if not args[2] then return dire(joueur, "§cUsage : /area renommer <nom> <nouveau>") end
  if args[2]:lower() ~= z.nom:lower() and not nouvelle(joueur, args[2]) then return end
  if not zones.nom_valide(args[2]) then return dire(joueur, "§cNom refusé.") end
  local ancien = z.nom
  zones.renommer(z, args[2])
  dire(joueur, "§aZone " .. ancien .. " renommée " .. z.nom .. ".")
end

aide[#aide + 1] = "liste [monde]"
function actions.liste(joueur, args)
  local liste = zones.toutes(args[1])
  if #liste == 0 then return dire(joueur, "§7Aucune zone" .. (args[1] and (" dans " .. args[1]) or "") .. ".") end
  dire(joueur, "§6Zones (" .. #liste .. ") :")
  for _, z in ipairs(liste) do
    dire(joueur, "§f- " .. z.nom .. " §7(" .. z.monde .. ", " .. zones.forme(z) .. ", priorité " .. (z.priorite or 0) .. ")")
  end
end

local function details(joueur, z)
  dire(joueur, "§6Zone " .. z.nom .. " §7(" .. z.monde .. ")")
  dire(joueur, "§7Forme : §f" .. zones.forme(z) .. " §7- priorité §f" .. (z.priorite or 0))
  local permis, refuses = {}, {}
  for _, f in ipairs(flags.liste) do
    local v = z.flags[f[1]]
    if v == true then permis[#permis + 1] = f[1] elseif v == false then refuses[#refuses + 1] = f[1] end
  end
  dire(joueur, "§cRefusé : §f" .. (#refuses > 0 and table.concat(refuses, ", ") or "rien"))
  dire(joueur, "§aPermis : §f" .. (#permis > 0 and table.concat(permis, ", ") or "rien") .. " §7(le reste suit les zones en dessous)")
  local membres = {}
  for m in pairs(z.membres) do membres[#membres + 1] = m end
  table.sort(membres)
  dire(joueur, "§7Membres : §f" .. (#membres > 0 and table.concat(membres, ", ") or "aucun"))
  if z.accueil then dire(joueur, "§7Accueil : §f" .. z.accueil) end
  if z.adieu then dire(joueur, "§7Adieu : §f" .. z.adieu) end
end

aide[#aide + 1] = "info [nom] §7: une zone, ou celles où vous êtes"
function actions.info(joueur, args)
  if args[1] then
    local z = trouver(joueur, args[1], "/area info [nom]")
    if z then details(joueur, z) end
    return
  end
  if not joueur then return dire(joueur, "Usage : /area info <nom>") end
  local x, y, z = joueur:getPosition()
  local ici = zones.a(joueur:getWorld(), x, y, z)
  if #ici == 0 then return dire(joueur, "§7Vous n'êtes dans aucune zone.") end
  for _, zone in ipairs(ici) do details(joueur, zone) end
end

aide[#aide + 1] = "flags §7: la liste des flags"
function actions.flags(joueur)
  dire(joueur, "§6Flags (on : permis, off : refusé, defaut : suit les zones en dessous) :")
  for _, f in ipairs(flags.liste) do dire(joueur, "§f" .. f[1] .. " §7: " .. f[2]) end
end

local OUI = { on = true, oui = true, ["true"] = true, allow = true, permis = true, autoriser = true }
local NON = { off = false, non = false, ["false"] = false, deny = false, refuse = false, ["refusé"] = false, interdire = false }

aide[#aide + 1] = "flag <nom> <flag|tout> <on|off|defaut>"
function actions.flag(joueur, args)
  local z = trouver(joueur, args[1], "/area flag <nom> <flag|tout> <on|off|defaut>")
  if not z then return end
  local valeur = args[3] and args[3]:lower()
  if not args[2] or not valeur then return dire(joueur, "§cUsage : /area flag <nom> <flag|tout> <on|off|defaut>") end
  local v
  if OUI[valeur] then v = true
  elseif NON[valeur] == false then v = false
  elseif valeur == "defaut" or valeur == "défaut" or valeur == "none" or valeur == "aucun" then v = nil
  else return dire(joueur, "§cValeur : on, off ou defaut.") end
  local cibles = {}
  if args[2]:lower() == "tout" or args[2]:lower() == "all" then
    for _, f in ipairs(flags.liste) do cibles[#cibles + 1] = f[1] end
  else
    local f = flags.nom(args[2])
    if not f then return dire(joueur, "§cFlag inconnu : " .. args[2] .. " (voir /area flags).") end
    cibles[1] = f
  end
  for _, f in ipairs(cibles) do z.flags[f] = v end
  zones.enregistrer()
  local mot = v == true and "§apermis" or (v == false and "§crefusé" or "§7réglé par les zones en dessous")
  dire(joueur, "§f" .. table.concat(cibles, ", ") .. " §7dans " .. z.nom .. " : " .. mot)
end

aide[#aide + 1] = "priorite <nom> <nombre> §7: la plus haute décide là où des zones se chevauchent"
function actions.priorite(joueur, args)
  local z = trouver(joueur, args[1], "/area priorite <nom> <nombre>")
  if not z then return end
  local n = entier(args[2])
  if not n then return dire(joueur, "§cUsage : /area priorite <nom> <nombre>") end
  z.priorite = n
  zones.enregistrer()
  dire(joueur, "§aPriorité de " .. z.nom .. " : " .. n)
end

aide[#aide + 1] = "membre <nom> <ajouter|retirer> <joueur> §7: les membres construisent dans la zone"
function actions.membre(joueur, args)
  local z = trouver(joueur, args[1], "/area membre <nom> <ajouter|retirer> <joueur>")
  if not z then return end
  local quoi, pseudo = args[2] and args[2]:lower(), args[3]
  if not pseudo or (quoi ~= "ajouter" and quoi ~= "retirer" and quoi ~= "add" and quoi ~= "remove") then
    return dire(joueur, "§cUsage : /area membre <nom> <ajouter|retirer> <joueur>")
  end
  local ajout = quoi == "ajouter" or quoi == "add"
  z.membres[pseudo:lower()] = ajout or nil
  zones.enregistrer()
  dire(joueur, "§a" .. pseudo .. (ajout and " est membre de " or " n'est plus membre de ") .. z.nom .. ".")
end

aide[#aide + 1] = "message <nom> <accueil|adieu> [texte] §7: texte à l'entrée ou à la sortie (sans texte : retiré)"
function actions.message(joueur, args)
  local z = trouver(joueur, args[1], "/area message <nom> <accueil|adieu> [texte]")
  if not z then return end
  local quoi = args[2] and args[2]:lower()
  if quoi ~= "accueil" and quoi ~= "adieu" then return dire(joueur, "§cUsage : /area message <nom> <accueil|adieu> [texte]") end
  local texte = table.concat(args, " ", 3)
  z[quoi] = texte ~= "" and texte or nil
  zones.enregistrer()
  dire(joueur, "§aMessage " .. quoi .. " de " .. z.nom .. (z[quoi] and (" : " .. texte) or " retiré."))
end

-- Centre d'une zone (pour y aller ou la montrer)
local function centre(z)
  if z.forme == "cuboide" then
    return (z.min.x + z.max.x) / 2 + 0.5, z.max.y + 1, (z.min.z + z.max.z) / 2 + 0.5
  elseif z.forme == "sphere" then
    return z.centre.x + 0.5, z.centre.y, z.centre.z + 0.5
  end
  return server.getWorld(z.monde):getSpawn()
end

aide[#aide + 1] = "tp <nom> §7: aller au centre d'une zone"
function actions.tp(joueur, args)
  local z = trouver(joueur, args[1], "/area tp <nom>")
  if not z then return end
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  if not server.worlds.isLoaded(z.monde) then return dire(joueur, "§cLe monde " .. z.monde .. " n'est pas ouvert.") end
  local x, y, zz = centre(z)
  if joueur:getWorld():lower() ~= z.monde:lower() then
    joueur:setWorld(z.monde)
    server.getScheduler():scheduleDelayedTask(function()
      if joueur:isOnline() then joueur:teleport(x, y, zz) end
    end, 5)
  else
    joueur:teleport(x, y, zz)
  end
end

aide[#aide + 1] = "voir [nom] §7: montre le contour d'une zone pendant 10 secondes"
function actions.voir(joueur, args)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  local z
  if args[1] then
    z = trouver(joueur, args[1], "/area voir [nom]")
  else
    local x, y, zz = joueur:getPosition()
    z = zones.a(joueur:getWorld(), x, y, zz)[1]
    if not z then dire(joueur, "§7Vous n'êtes dans aucune zone : /area voir <nom>.") end
  end
  if not z then return end
  if z.forme == "monde" then return dire(joueur, "§7" .. z.nom .. " couvre tout le monde " .. z.monde .. ".") end
  affichage.montrer(joueur, affichage.contour(z), 10)
  dire(joueur, "§aContour de " .. z.nom .. " affiché 10 secondes.")
end

aide[#aide + 1] = "contourner §7: couper ou rendre votre passe-droit (area.contourner) pour essayer vos zones"
function actions.contourner(joueur)
  if not joueur then return dire(joueur, "À utiliser en jeu.") end
  if not joueur:hasPermission("area.contourner") then return dire(joueur, "§cVous n'avez pas la permission area.contourner.") end
  local actif = protection.basculer(joueur)
  dire(joueur, actif and "§aPasse-droit rendu : les zones ne vous arrêtent plus." or "§ePasse-droit coupé : les zones vous arrêtent comme les autres joueurs.")
end

server.command("area", "gère les zones protégées : /area aide", function(args, joueur)
  local action = args[1] and args[1]:lower() or "aide"
  local reste = {}
  for i = 2, #args do reste[#reste + 1] = args[i] end
  local f = actions[action]
  if not f then
    dire(joueur, "§6Area §7- zones protégées. Commandes :")
    for _, ligne in ipairs(aide) do dire(joueur, "§f/area " .. ligne) end
    return
  end
  f(joueur, reste)
end)

return actions
