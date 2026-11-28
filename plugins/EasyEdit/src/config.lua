-- Réglages d'EasyEdit : plugin_data/EasyEdit/config.yml (copié de resources/config.yml au
-- premier lancement). Les valeurs ci-dessous servent si une ligne manque.
local c = server.getConfig({
  wand = "minecraft:wooden_axe",
  permission = "easyedit.use",
  ["max-blocks"] = 0,
  ["max-clipboard"] = 2000000,
  ["per-tick"] = 20000,
  history = 20,
  ["history-blocks"] = 400000,
})
return {
  WAND = c.wand,
  PERMISSION = c.permission,
  MAX_BLOCKS = math.max(0, math.floor(tonumber(c["max-blocks"]) or 0)),
  MAX_CLIPBOARD = math.max(0, math.floor(tonumber(c["max-clipboard"]) or 0)),
  PER_TICK = math.max(100, math.floor(tonumber(c["per-tick"]) or 20000)),
  HISTORY = c.history,
  HISTORY_BLOCKS = c["history-blocks"],
}
