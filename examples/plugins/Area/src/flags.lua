-- Les flags : ce qu'une zone permet (true) ou refuse (false).
-- L'ordre de cette liste est celui de /area flags.
local LISTE = {
  { "cassage", "casser des blocs (seaux vidés compris)" },
  { "pose", "poser des blocs, allumer un feu, poser porte-armure, tableau ou bateau" },
  { "interaction", "portes, trappes, portillons, boutons, leviers, lits, enclumes…" },
  { "conteneurs", "ouvrir coffres, fours, tonneaux, entonnoirs, boîtes de shulker…" },
  { "explosion", "explosions : TNT, creepers, boules de feu, lits et ancres" },
  { "pistons", "un piston du dehors pousse ou tire des blocs de la zone" },
  { "feu", "le feu se propage et brûle les blocs" },
  { "liquides", "l'eau et la lave s'écoulent" },
  { "degats", "les joueurs subissent des dégâts (toutes causes)" },
  { "pvp", "les joueurs se frappent entre eux" },
  { "chute", "dégâts de chute" },
  { "faim", "la faim baisse" },
  { "animaux", "les joueurs frappent les créatures" },
  { "creatures", "des créatures apparaissent (naturellement ou avec un œuf)" },
  { "lacher", "les joueurs lâchent des objets" },
  { "ramasser", "les joueurs ramassent des objets" },
  { "feuilles", "les feuilles se décomposent" },
  { "pousse", "les cultures et l'herbe poussent" },
  { "entree", "entrer dans la zone" },
  { "sortie", "sortir de la zone" },
}

local M = { liste = LISTE, description = {} }
for _, f in ipairs(LISTE) do M.description[f[1]] = f[2] end

-- Accepte aussi les formes anglaises courantes (WorldGuard, PocketMine)
local ALIAS = {
  ["break"] = "cassage", build = "pose", place = "pose", use = "interaction", interact = "interaction",
  chest = "conteneurs", ["chest-access"] = "conteneurs", tnt = "explosion", explosions = "explosion",
  piston = "pistons", fire = "feu", ["fire-spread"] = "feu", water = "liquides", lava = "liquides", damage = "degats",
  ["dégâts"] = "degats", ["dégats"] = "degats", fall = "chute", hunger = "faim", animals = "animaux",
  ["mob-spawning"] = "creatures", mobs = "creatures", ["créatures"] = "creatures", drop = "lacher",
  ["lâcher"] = "lacher", pickup = "ramasser", ["leaf-decay"] = "feuilles", grow = "pousse",
  entry = "entree", ["entrée"] = "entree", exit = "sortie",
}

-- Nom officiel d'un flag tapé par un joueur, ou nil
function M.nom(texte)
  if not texte then return nil end
  texte = texte:lower()
  if M.description[texte] then return texte end
  return ALIAS[texte]
end

-- Les flags qui ne concernent que les joueurs : les membres d'une zone et ceux qui ont
-- area.contourner en sont dispensés. Les autres (explosion, feu…) valent pour tout le monde.
M.joueur = {
  cassage = true, pose = true, interaction = true, conteneurs = true, animaux = true,
  lacher = true, ramasser = true, entree = true, sortie = true,
}

return M
