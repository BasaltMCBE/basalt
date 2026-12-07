-- Archipel : ce plugin fournit le générateur de terrain src/generators/archipel.lua.
--
-- Le générateur n'est pas lancé d'ici : le serveur le charge lui-même, sur ses fils de
-- génération, quand server.properties contient world.type=plugin:archipel.
-- Ce fichier principal sert à faire d'Archipel un plugin complet (listé par /plugins).

local Archipel = {}
function Archipel:onEnable()
  server.log("générateur « archipel » disponible (level-type=plugin:archipel)")
end
server.registerEvents(Archipel)
