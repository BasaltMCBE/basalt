-- Événements du monde vanilla (insérés dans le préambule, voir vanilla_api.lua)
-- Un joueur ouvre un conteneur (coffre, four, entonnoir, coffre de l'Ender…) : annulable
EVENTS.InventoryOpenEvent = { cancellable = true, fields = { { "player", "player" }, { "block", "block" }, { "inventoryType", "string" }, { "world", "string" } } }
-- Il le referme
EVENTS.InventoryCloseEvent = { fields = { { "player", "player" }, { "block", "block" }, { "inventoryType", "string" }, { "world", "string" } } }
-- Redstone : le courant change un bloc (lampe, porte, torche, répéteur…) ; pour un bloc de
-- plugin qui écoute le courant, getPower() et getOldPower() donnent la puissance reçue
EVENTS.BlockRedstoneEvent = { fields = { { "block", "block" }, { "power", "number" }, { "oldPower", "number" }, { "world", "string" } } }
-- Un piston sort ou rentre
EVENTS.BlockPistonExtendEvent = { fields = { { "block", "block" }, { "face", "number" }, { "sticky", "boolean" }, { "world", "string" } } }
EVENTS.BlockPistonRetractEvent = { fields = { { "block", "block" }, { "face", "number" }, { "sticky", "boolean" }, { "world", "string" } } }
-- Mise à jour d'un bloc : tick aléatoire (« random ») ou programmée par un plugin (« scheduled »)
EVENTS.BlockUpdateEvent = { fields = { { "block", "block" }, { "cause", "string" }, { "world", "string" } } }
-- Une explosion va détruire ces blocs : getBlockList(), setBlockList(liste)
EVENTS.EntityExplodeEvent = { cancellable = true, fields = { { "x", "number" }, { "y", "number" }, { "z", "number" }, { "cause", "string" }, { "world", "string" } } }
-- Le feu détruit un bloc
EVENTS.BlockBurnEvent = { cancellable = true, fields = { { "block", "block" }, { "source", "block" }, { "world", "string" } } }
-- Le feu, l'eau ou la lave gagne un bloc (getNewBlock() : ce qu'il va devenir)
EVENTS.BlockSpreadEvent = { cancellable = true, fields = { { "block", "block" }, { "source", "block" }, { "newBlock", "string" }, { "world", "string" } } }
-- Butin d'un coffre de structure (village, temple, épave…), à sa première ouverture :
-- getLoot()/setLoot(objets), annulé : le coffre reste vide
EVENTS.LootGenerateEvent = { cancellable = true, fields = { { "lootTable", "string" }, { "x", "number" }, { "y", "number" }, { "z", "number" }, { "world", "string" } } }
-- Chaque seconde, les créatures de plugin qui ont un onTick (getEntities())
EVENTS.CreatureTickEvent = { fields = { { "world", "string" } } }
