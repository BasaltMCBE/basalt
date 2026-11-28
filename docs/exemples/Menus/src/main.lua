-- Un menu de jeux en grille, comme sur les grands serveurs.
-- 1. Copiez docs/exemples/menus-basalt.zip dans resource_packs/ (à côté du serveur), et
--    ajoutez « - menus-basalt.zip » sous resource_stack dans resource_packs/resource_packs.yml.
-- 2. Copiez le dossier Menus dans plugins/, puis redémarrez.
-- Sans le pack, le menu s'ouvre quand même, avec l'apparence normale du jeu.
-- Le marqueur à la fin du titre choisit le style, « §u§0§0§r » la grille de jeux, « §u§0§1§r » la liste du
-- market.

local JEUX = {
  { nom = "BEDWARS", image = "textures/items/bed_red", monde = "bedwars" },
  { nom = "SKYWARS", image = "textures/items/diamond_sword", monde = "skywars" },
  { nom = "TIR À L'ARC", image = "textures/items/bow_standby", monde = "arc" },
  { nom = "PARKOUR", image = "textures/items/ender_pearl", monde = "parkour" },
  { nom = "MINAGE", image = "textures/items/iron_pickaxe", monde = "minage" },
}

-- Joueurs présents dans un monde
local function joueurs_dans(monde)
  local n = 0
  for _, j in ipairs(server.getOnlinePlayers()) do
    if j:getWorld() == monde then n = n + 1 end
  end
  return n
end

-- Le menu est refait à chaque ouverture : les compteurs de joueurs sont à jour
-- `normal` : sans le marqueur, le menu garde l'apparence du jeu (pour comparer)
local function ouvrir(joueur, normal)
  local titre = normal and "JEUX" or "JEUX§u§0§0§r"
  local menu = server.form(titre, "Où aimerais-tu aller ? Choisis un jeu.")
  for _, jeu in ipairs(JEUX) do
    local n = joueurs_dans(jeu.monde)
    menu:button("§l" .. jeu.nom .. "\n§r§7" .. n .. (n > 1 and " joueurs" or " joueur"), jeu.image)
  end
  menu:onSubmit(function(qui, bouton)
    local jeu = JEUX[bouton]
    if not jeu then return end
    if server.worlds.isLoaded(jeu.monde) then
      qui:setWorld(jeu.monde)
    else
      qui:sendMessage(TextFormat.YELLOW .. jeu.nom .. TextFormat.GRAY .. " n'est pas encore ouvert sur ce serveur.")
    end
  end)
  menu:send(joueur)
end

server.command("jeux", function(args, joueur)
  if joueur then ouvrir(joueur, args[1] == "normal") else server.log("À taper en jeu.") end
end)

-- /market : une liste d'offres, le prix dans le cadre de droite (3e argument de button)
local OFFRES = {
  { objet = "POTION DE FORCE", nombre = 1, vendeur = "Lea", prix = 250, image = "textures/items/potion_bottle_drinkable" },
  { objet = "ÉPÉE EN DIAMANT", nombre = 1, vendeur = "Steve", prix = 1200, image = "textures/items/diamond_sword" },
  { objet = "POMME D'OR", nombre = 16, vendeur = "Alex", prix = 800, image = "textures/items/apple_golden" },
  { objet = "PERLE DE L'ENDER", nombre = 8, vendeur = "Lea", prix = 90, image = "textures/items/ender_pearl" },
  { objet = "TNT", nombre = 32, vendeur = "Steve", prix = 2500, image = "textures/blocks/tnt_side" },
  { objet = "LIVRE ENCHANTÉ", nombre = 1, vendeur = "Alex", prix = 5000, image = "textures/items/book_enchanted" },
}

server.command("market", function(args, joueur)
  if not joueur then return server.log("À taper en jeu.") end
  local menu = server.form("MARKET§u§0§1§r", "Les offres des joueurs. Clique sur une offre pour l'acheter.")
  for _, o in ipairs(OFFRES) do
    menu:button("§l" .. o.objet .. " §r§7x" .. o.nombre .. "\n§8Vendu par " .. o.vendeur, o.image, "§a" .. o.prix)
  end
  menu:onSubmit(function(qui, bouton)
    local o = OFFRES[bouton]
    if o then qui:sendMessage(TextFormat.GREEN .. "Tu as choisi " .. o.objet .. " pour " .. o.prix .. " pièces (exemple : rien n'est acheté).") end
  end)
  menu:send(joueur)
end)

-- /reglages : une fenêtre à champs avec le style de la grille (marqueur « §u§0§0§r ») :
-- la fenêtre, le titre et le bandeau viennent du pack, les champs sont ceux du jeu.
server.command("reglages", function(args, joueur)
  if not joueur then return server.log("À taper en jeu.") end
  local fiche = server.customForm("RÉGLAGES§u§0§0§r")
  fiche:label("Tes préférences sur le serveur.")
  fiche:input("Pseudo affiché", "Steve", "", "pseudo")
  fiche:dropdown("Langue", { "Français", "English", "Español" }, 1, "langue")
  fiche:toggle("Messages privés", true, "mp")
  fiche:slider("Volume des annonces", 0, 100, 10, 50, "volume")
  fiche:onSubmit(function(qui, v)
    qui:sendMessage(TextFormat.GREEN .. "Enregistré : " .. (v.pseudo ~= "" and v.pseudo or qui:getName()) .. ", volume " .. v.volume .. ".")
  end)
  fiche:send(joueur)
end)

-- /quitter : une fenêtre oui/non avec le marqueur de la grille, pour voir si le jeu
-- l'affiche avec le style (ses deux boutons deviendraient deux cartes).
server.command("quitter", function(args, joueur)
  if not joueur then return server.log("À taper en jeu.") end
  local sur = server.modal("QUITTER ?§u§0§0§r", "Tu retournes au lobby.", "Oui", "Non")
  sur:onSubmit(function(qui, oui) qui:sendMessage(oui and "Tu as choisi Oui." or "Tu as choisi Non.") end)
  sur:send(joueur)
end)

-- /coffre : un inventaire (vraies cases d'objets) avec le style du market. Le marqueur du
-- style est dans le NOM de l'objet de la case 1 : le jeu ne laisse pas lire le titre d'un
-- coffre au pack. Les objets ont un nom et une description (infobulle).
local MARQUEUR = "§u§0§1§r"
local boutique = server.inventory("§lBOUTIQUE", 27)
for case = 1, 27 do
  local bord = case <= 9 or case >= 19 or case % 9 == 1 or case % 9 == 0
  if bord then boutique:setItem(case, "minecraft:gray_stained_glass_pane", 1, { name = "§r " .. (case == 1 and MARQUEUR or "") }) end
end
local ARTICLES = {
  { case = 11, objet = "minecraft:diamond_sword", nom = "§bÉpée en diamant", prix = 1200 },
  { case = 13, objet = "minecraft:golden_apple", nom = "§6Pomme d'or", prix = 50 },
  { case = 15, objet = "minecraft:ender_pearl", nom = "§3Perle de l'Ender", prix = 90 },
}
for _, a in ipairs(ARTICLES) do
  boutique:setItem(a.case, a.objet, 1, { name = a.nom, lore = { "§7Prix : §a" .. a.prix .. " pièces", "§8Clic pour acheter" } })
end
boutique:onClick(function(joueur, case)
  for _, a in ipairs(ARTICLES) do
    if a.case == case then joueur:sendMessage(TextFormat.GREEN .. "Tu as choisi " .. a.nom .. TextFormat.GREEN .. " (exemple : rien n'est acheté).") end
  end
end)
server.command("coffre", function(args, joueur)
  if not joueur then return server.log("À taper en jeu.") end
  boutique:open(joueur)
end)

-- /grandcoffre : la même chose sur 54 cases (grand coffre), avec le style de la grille de
-- jeux (marqueur « §u§0§0§r ») : un sélecteur de kits.
local kits = server.inventory("§lKITS", 54)
for case = 1, 54 do
  local bord = case <= 9 or case >= 46 or case % 9 == 1 or case % 9 == 0
  if bord then kits:setItem(case, "minecraft:black_stained_glass_pane", 1, { name = "§r " .. (case == 1 and "§u§0§0§r" or "") }) end
end
local KITS = {
  { case = 20, objet = "minecraft:iron_sword", nom = "§fKit Guerrier", desc = "Épée, armure en fer" },
  { case = 22, objet = "minecraft:bow", nom = "§aKit Archer", desc = "Arc, 64 flèches" },
  { case = 24, objet = "minecraft:golden_apple", nom = "§6Kit Soigneur", desc = "Pommes d'or, potions" },
  { case = 31, objet = "minecraft:tnt", nom = "§cKit Démolisseur", desc = "TNT, briquet", },
  { case = 33, objet = "minecraft:ender_pearl", nom = "§3Kit Voyageur", desc = "Perles de l'Ender" },
}
for _, k in ipairs(KITS) do
  kits:setItem(k.case, k.objet, 1, { name = k.nom, lore = { "§7" .. k.desc, "§8Clic pour choisir" } })
end
kits:onClick(function(joueur, case)
  for _, k in ipairs(KITS) do
    if k.case == case then joueur:sendMessage(TextFormat.GREEN .. "Kit choisi : " .. k.nom .. TextFormat.GREEN .. " (exemple).") end
  end
end)
server.command("grandcoffre", function(args, joueur)
  if not joueur then return server.log("À taper en jeu.") end
  kits:open(joueur)
end)
