-- Réglages de plugin_data/Area/config.yml (voir resources/config.yml)
local config = server.getConfig({
  baguette = "minecraft:golden_axe",
  refuses = { "cassage", "pose", "interaction", "conteneurs", "explosion", "pistons", "feu", "liquides" },
  message = "§cZone protégée : {zone} ({flag})",
})
if config.message == "" then config.message = nil end
if type(config.refuses) ~= "table" then config.refuses = {} end
return config
