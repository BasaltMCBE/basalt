-- Outils communs aux commandes
local util = {}

local config = require("config")

-- Une commande d'EasyEdit : une classe héritée de Command. Sa description et ses arguments
-- (ce que le jeu propose pendant la frappe) sont dans FORMS ; sa fonction reçoit le joueur
-- et les mots tapés.
local EditCommand = class(Command)

local DIRECTION = { "north", "south", "east", "west", "up", "down" }
local FORMS = {
  wand = { "Donne la baguette de sélection (hache en bois)", {} },
  pos1 = { "Premier coin de la sélection, là où vous êtes", {} },
  pos2 = { "Second coin de la sélection, là où vous êtes", {} },
  size = { "Affiche la sélection en cours", {} },
  set = { "Remplit la sélection (plusieurs blocs : stone,dirt)", { { Arg.block("bloc") }, { Arg.text("motif") } } },
  replace = { "Remplace un bloc par un autre dans la sélection", { { Arg.block("ancien"), Arg.block("nouveau") } } },
  walls = { "Construit les quatre murs de la sélection", { { Arg.block("bloc") } } },
  sphere = { "Sphère pleine autour de vous", { { Arg.block("bloc"), Arg.int("rayon") } } },
  hsphere = { "Sphère creuse autour de vous", { { Arg.block("bloc"), Arg.int("rayon") } } },
  cyl = { "Cylindre plein sous vos pieds", { { Arg.block("bloc"), Arg.int("rayon"), Arg.int("hauteur"):optional() } } },
  hcyl = { "Cylindre creux sous vos pieds", { { Arg.block("bloc"), Arg.int("rayon"), Arg.int("hauteur"):optional() } } },
  copy = { "Copie la sélection, par rapport à votre position", {} },
  cut = { "Copie la sélection puis la vide", {} },
  paste = { "Colle ce qui a été copié, par rapport à votre position (a : sans les vides)", { { Arg.enum("option", { "a", "-a" }):optional() } } },
  stack = { "Répète la sélection dans une direction", { { Arg.int("fois"):optional(), Arg.enum("direction", DIRECTION):optional() }, { Arg.enum("direction", DIRECTION) } } },
  move = { "Déplace la sélection dans une direction", { { Arg.int("blocs"):optional(), Arg.enum("direction", DIRECTION):optional() }, { Arg.enum("direction", DIRECTION) } } },
  count = { "Compte les blocs de la sélection", { { Arg.block("bloc"):optional() } } },
  undo = { "Annule votre dernière opération", {} },
  redo = { "Refait l'opération annulée", {} },
  easyedit = { "Liste les commandes d'EasyEdit", {} },
}

function EditCommand:init(name, usage, handler)
  local form = FORMS[name] or { "", {} }
  Command.init(self, name, form[1])
  self:setPermission(config.PERMISSION)
  for _, arguments in ipairs(form[2]) do self:addOverload(table.unpack(arguments)) end
  self.usage, self.handler = usage, handler
end

-- Réservée aux joueurs. Si la fonction rend false, l'usage est rappelé.
function EditCommand:execute(sender, args)
  if sender:getName() == "CONSOLE" then
    sender:sendMessage("La commande " .. self:getName() .. " s'utilise en jeu.")
    return
  end
  if self.handler(sender, args.raw) == false then
    sender:sendMessage("§cUsage : " .. self.usage)
  end
end

-- Les commandes créées par les fichiers de commands/ ; le plugin (main.lua) les inscrit.
local created = {}

function util.command(name, usage, handler)
  created[#created + 1] = EditCommand(name, usage, handler)
end

function util.all() return created end

local DIRECTIONS = {
  north = { 0, 0, -1 }, n = { 0, 0, -1 }, nord = { 0, 0, -1 },
  south = { 0, 0, 1 }, s = { 0, 0, 1 }, sud = { 0, 0, 1 },
  east = { 1, 0, 0 }, e = { 1, 0, 0 }, est = { 1, 0, 0 },
  west = { -1, 0, 0 }, w = { -1, 0, 0 }, ouest = { -1, 0, 0 }, o = { -1, 0, 0 },
  up = { 0, 1, 0 }, u = { 0, 1, 0 }, haut = { 0, 1, 0 }, h = { 0, 1, 0 },
  down = { 0, -1, 0 }, d = { 0, -1, 0 }, bas = { 0, -1, 0 }, b = { 0, -1, 0 },
}

-- Direction écrite par le joueur, sinon celle où il regarde
function util.direction(player, word)
  if word then
    local d = DIRECTIONS[word:lower()]
    if not d then
      player:sendMessage("§cDirection inconnue : " .. word .. " (north, south, east, west, up, down)")
      return nil
    end
    return d[1], d[2], d[3]
  end
  return player:getDirection()
end

return util
