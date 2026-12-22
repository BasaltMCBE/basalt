---@meta
-- Définitions de l'API des plugins Basalt pour l'extension « Lua » de VS Code
-- (sumneko.lua). Ce fichier ne s'exécute pas : il décrit les fonctions, pour que l'éditeur
-- propose les noms, affiche l'aide et signale les fautes. Voir docs/PLUGINS.md, qui fait foi.

---@class TaskHandler
local TaskHandler = {}
--- Annule la tâche : elle ne tournera plus, et sa méthode onCancel est appelée.
function TaskHandler:cancel() end
---@return boolean
function TaskHandler:isCancelled() end
---@return Task
function TaskHandler:getTask() end
---@return integer
function TaskHandler:getTaskId() end
---@return integer délai avant le premier passage, en ticks
function TaskHandler:getDelay() end
---@return integer période en ticks (0 : tâche à un coup)
function TaskHandler:getPeriod() end
---@return boolean
function TaskHandler:isDelayed() end
---@return boolean
function TaskHandler:isRepeating() end
---@return string
function TaskHandler:getOwnerName() end
---@return string
function TaskHandler:getTaskName() end

--- Tâche planifiée : `local MaTache = class(Task)`, puis `function MaTache:onRun() … end`.
---@class Task
Task = {}
--- Le travail de la tâche (à redéfinir).
function Task:onRun() end
--- Appelée quand la tâche est annulée.
function Task:onCancel() end
---@return TaskHandler?
function Task:getHandler() end
---@return integer numéro de la tâche, -1 si elle n'est pas planifiée
function Task:getTaskId() end
---@return string
function Task:getName() end

--- Tâche faite d'une fonction, qui reçoit son TaskHandler.
---@class ClosureTask : Task
---@overload fun(fonction: fun(handler: TaskHandler)): ClosureTask
ClosureTask = {}

---@alias Tache Task|fun(handler: TaskHandler)

--- Planificateur, en ticks (20 par seconde), comme dans PocketMine.
---@class TaskScheduler
local TaskScheduler = {}
--- Au tick suivant.
---@param tache Tache
---@return TaskHandler
function TaskScheduler:scheduleTask(tache) end
--- Une fois, dans `delai` ticks.
---@param tache Tache
---@param delai integer
---@return TaskHandler
function TaskScheduler:scheduleDelayedTask(tache, delai) end
--- Tous les `periode` ticks, dès le tick suivant.
---@param tache Tache
---@param periode integer
---@return TaskHandler
function TaskScheduler:scheduleRepeatingTask(tache, periode) end
--- Dans `delai` ticks, puis tous les `periode` ticks.
---@param tache Tache
---@param delai integer
---@param periode integer
---@return TaskHandler
function TaskScheduler:scheduleDelayedRepeatingTask(tache, delai, periode) end
--- Annule toutes les tâches du plugin.
function TaskScheduler:cancelAllTasks() end
---@param tache Task
---@return boolean
function TaskScheduler:isQueued(tache) end

--- Tâche lancée sur un autre fil : `local MaTache = class(AsyncTask)`, dans son propre
--- fichier de src/ qui la rend (`return MaTache`).
---@class AsyncTask
AsyncTask = {}
--- Sur le fil de travail : ni `server`, ni joueurs, ni monde (à redéfinir).
function AsyncTask:onRun() end
--- Sur le fil du plugin, quand onRun est fini (à redéfinir).
function AsyncTask:onCompletion() end
--- Sur le fil du plugin, pour chaque publishProgress (à redéfinir).
---@param progression any
function AsyncTask:onProgressUpdate(progression) end
--- Sur le fil du plugin, si onRun a échoué (à redéfinir).
function AsyncTask:onError() end
--- Dans onRun : envoie une nouvelle au plugin.
---@param progression any
function AsyncTask:publishProgress(progression) end
---@param valeur any
function AsyncTask:setResult(valeur) end
---@return any
function AsyncTask:getResult() end
---@return boolean
function AsyncTask:hasResult() end
---@return boolean
function AsyncTask:isFinished() end
---@return boolean
function AsyncTask:isCrashed() end
---@return integer
function AsyncTask:getTaskId() end
--- Garde une valeur sur le fil du plugin (joueur, fonction…).
---@param cle any
---@param valeur any
function AsyncTask:storeLocal(cle, valeur) end
---@param cle any
---@return any
function AsyncTask:fetchLocal(cle) end

---@class AsyncPool
local AsyncPool = {}
---@param tache AsyncTask
---@return integer numéro de la tâche
function AsyncPool:submitTask(tache) end
---@return integer nombre de fils de travail
function AsyncPool:getSize() end
---@return integer tâches du plugin pas encore finies
function AsyncPool:getTaskCount() end

---@class Block
local Block = {}
---@return string nom complet, par exemple "minecraft:stone"
function Block:getName() end
---@return integer état du bloc (avec toutes ses propriétés)
function Block:getState() end
---@return integer
function Block:getX() end
---@return integer
function Block:getY() end
---@return integer
function Block:getZ() end
---@return integer x, integer y, integer z
function Block:getPosition() end
---@return string nom du monde du bloc ("world", "lobby"…)
function Block:getWorldName() end
---@return World monde du bloc
function Block:getWorld() end

---@class Item
---@field name string nom complet de l'objet
---@field count integer quantité
---@field slot? integer sa case (butin d'un coffre de structure)
Item = {}
---@return string
function Item:getName() end
---@return integer
function Item:getCount() end
---@param n integer
---@return Item
function Item:setCount(n) end
---@return boolean
function Item:isNull() end
---@return integer
function Item:getMeta() end
---@return Item
function Item:setMeta(v) end
---@return integer
function Item:getDamage() end
---@return Item
function Item:setDamage(v) end
---@return string
function Item:getCustomName() end
---@return Item
function Item:setCustomName(texte) end
---@return string[]
function Item:getLore() end
---@param lignes string[]
---@return Item
function Item:setLore(lignes) end
---@return table<string, integer>
function Item:getEnchantments() end
---@param nom string "sharpness", ou un enchantement de plugin
---@return integer
function Item:getEnchantmentLevel(nom) end
---@return Item
function Item:addEnchantment(nom, niveau) end
---@return Item
function Item:removeEnchantment(nom) end
---@return Item
function Item:clone() end

--- Un inventaire : celui d'un joueur, son coffre de l'Ender ou un coffre posé. Cases à partir de 0.
---@class Container
local Container = {}
---@return integer
function Container:getSize() end
---@return Item
function Container:getItem(case) end
---@param objet Item|string
function Container:setItem(case, objet, quantite) end
---@return table<integer, Item>
function Container:getContents() end
---@param contenu table<integer, Item>
function Container:setContents(contenu) end
--- Ajoute des objets ; rend ceux qui n'ont pas trouvé de place.
---@return Item[]
function Container:addItem(...) end
---@return Item[]
function Container:removeItem(...) end
---@return boolean
function Container:contains(objet, quantite) end
function Container:clearAll() end

---@class PlayerInventory : Container
local PlayerInventory = {}
---@return Item
function PlayerInventory:getItemInHand() end
---@return integer
function PlayerInventory:getHeldItemIndex() end

--- Un bloc à données : coffre, four, entonnoir, panneau…
---@class Tile
local Tile = {}
---@return string "Chest", "Furnace", "Sign"…
function Tile:getType() end
---@return Container|nil
function Tile:getInventory() end
---@return string[] lignes d'un panneau
function Tile:getText() end
---@param lignes string[]|string
function Tile:setText(lignes) end
---@return table
function Tile:getData() end
function Tile:setData(cle, valeur) end

---@class World
local World = {}
---@param x integer
---@param y integer
---@param z integer
---@return Block
function World:getBlock(x, y, z) end
---@return integer état du bloc
function World:getBlockState(x, y, z) end
--- États de tout un volume (1 000 000 de blocs au plus), rangés par y, puis x, puis z.
---@return integer[]
function World:getBlocks(x1, y1, z1, x2, y2, z2) end
---@param bloc string|integer|Block un nom, un état ou un bloc
function World:setBlock(x, y, z, bloc) end
--- Pose beaucoup de blocs : { x, y, z, état, x, y, z, état, … }
---@param t integer[]
function World:setBlocks(t) end
--- Le bloc à données en x, y, z (coffre, four, panneau…), ou nil.
---@return Tile|nil
function World:getTile(x, y, z) end
---@return Tile[]
function World:getTiles(x1, y1, z1, x2, y2, z2) end
--- Programme un BlockUpdateEvent (cause "scheduled") sur ce bloc dans `ticks` ticks.
function World:scheduleBlockUpdate(x, y, z, ticks) end
--- Le conteneur à cette place tire cette table de butin à sa première ouverture.
---@param nom string « monplugin:tresor », ou une table du jeu
function World:setLootTable(x, y, z, nom) end
--- Met un objet dans le cadre posé à cette place (nil : le vide), tourné de 0 à 7 huitièmes de tour.
function World:setFrameItem(x, y, z, objet, rotation) end
---@return integer
function World:getTime() end
function World:setTime(ticks) end
---@return integer 0 lever, 6000 midi, 12000 coucher, 18000 minuit
function World:getTimeOfDay() end
function World:stopTime() end
function World:startTime() end
---@return boolean
function World:isTimeStopped() end
---@return "clear"|"rain"|"thunder"
function World:getWeather() end
---@param temps "clear"|"rain"|"thunder"
---@param secondes? number
function World:setWeather(temps, secondes) end
---@return boolean
function World:isRaining() end
---@return boolean
function World:isThundering() end
---@return table<string, any>
function World:getGameRules() end
function World:getGameRule(nom) end
function World:setGameRule(nom, valeur) end

---@class Player
---@field name string pseudo du compte
local Player = {}
---@return string
function Player:getName() end
---@return string
function Player:getDisplayName() end
---@param texte string
function Player:setDisplayName(texte) end
---@return string
function Player:getNameTag() end
---Texte au-dessus de la tête, vu par les autres (« \n » : ligne suivante, 3 lignes, 128 caractères au plus)
---@param texte string
function Player:setNameTag(texte) end
---Propriété déclarée par server.playerProperties.define, lue par les packs (query.property) ; ramenée dans ses bornes
---@param nom string ex. "monplugin:armure"
---@param n integer
function Player:setProperty(nom, n) end
---@return string ligne sous le pseudo, "" s'il n'y en a pas
function Player:getScoreTag() end
---Ligne sous le pseudo, vue par les autres (score, vie, grade…) ; "" la retire. Non sauvegardée
---@param texte string
function Player:setScoreTag(texte) end
---@return integer mode de jeu (GameMode.SURVIVAL, CREATIVE, ADVENTURE, SPECTATOR)
function Player:getGamemode() end
---@param mode integer
function Player:setGamemode(mode) end
---@return number
function Player:getHealth() end
---@param n number à 0, le joueur meurt
function Player:setHealth(n) end
--- Donne un effet au joueur ("speed", "regeneration", "poison", "night_vision"…).
---@param effet string
---@param secondes? number 30 par défaut
---@param niveau? integer 1 par défaut
function Player:addEffect(effet, secondes, niveau) end
---@param effet string
function Player:removeEffect(effet) end
--- Retire tous les effets du joueur.
function Player:clearEffects() end
---@return number
function Player:getMaxHealth() end
---@param n number
function Player:setMaxHealth(n) end
---@return number cœurs jaunes de l'effet absorption (4 points par niveau), usés avant la vie
function Player:getAbsorption() end
---@return number faim, de 0 à 20
function Player:getFood() end
---@param n number
function Player:setFood(n) end
---@return integer
function Player:getXpLevel() end
---@param n integer
function Player:setXpLevel(n) end
---@return number progression vers le niveau suivant, de 0 à 1
function Player:getXpProgress() end
---@param n number
function Player:setXpProgress(n) end
--- Position des pieds.
---@return number x, number y, number z
function Player:getPosition() end
---@param x number
---@param y number
---@param z number
function Player:teleport(x, y, z) end
---@return integer première visite, en secondes
function Player:getFirstPlayed() end
---@return boolean
function Player:isOnline() end
---@return boolean
function Player:isOp() end
---@param permission string
---@return boolean
function Player:hasPermission(permission) end
--- Accorde (true), retire (false) ou oublie (nil) une permission à ce joueur.
---@param permission string
---@param valeur boolean?
function Player:setPermission(permission, valeur) end
--- Groupes de permissions du joueur.
---@return string[]
function Player:getGroups() end
---@param groupe string
---@return boolean
function Player:inGroup(groupe) end
---@param groupe string
function Player:addGroup(groupe) end
---@param groupe string
function Player:removeGroup(groupe) end
---@param texte string
function Player:sendMessage(texte) end
--- Prend effet quand la fonction en cours se termine.
---@param raison? string
function Player:kick(raison) end
function Player:save() end
---@param objet string nom de l'objet
---@param quantite? integer
function Player:give(objet, quantite) end
--- Remplace l'objet tenu en main (case choisie de la barre) ; sans objet, la main se vide.
---@param objet? string nom de l'objet
---@param quantite? integer de 1 à 64
function Player:setItemInHand(objet, quantite) end
---@return string nom de l'objet tenu ("" si la main est vide)
function Player:getItemInHand() end
--- Tout l'inventaire (barre 0 à 8, sac 9 à 35).
---@return PlayerInventory
function Player:getInventory() end
--- Armure : 0 casque, 1 plastron, 2 jambières, 3 bottes.
---@return Container
function Player:getArmorInventory() end
---@return Container
function Player:getOffHandInventory() end
---@return Container
function Player:getEnderInventory() end
--- Particule visible de ce joueur seulement ; sans position, à ses pieds.
---@param nom string nom de la particule ("minecraft:heart_particle")
---@param x? number
---@param y? number
---@param z? number
---@param options? ParticleOptions variables Molang (color, size…) et `follow`
function Player:spawnParticle(nom, x, y, z, options) end
--- Options d'une particule : chaque clé devient `variable.<clé>` (nombre, couleur « #rrggbb »
--- ou { r, g, b, a }, vecteur { x, y, z }) ; `follow` : joueur ou créature à suivre.
---@class ParticleOptions
---@field color? string|{ r: number, g: number, b: number, a?: number }
---@field size? number
---@field follow? Player|Creature
---@field [string] number|string|table
--- Son entendu de ce joueur seulement.
---@param nom string nom du son ("random.orb")
---@param volume? number 1 par défaut
---@param hauteur? number 1 par défaut
---@param x? number
---@param y? number
---@param z? number
function Player:playSound(nom, volume, hauteur, x, y, z) end
--- Coupe un son chez ce joueur (musique d'un lobby, disque…). Sans nom : tous ses sons et sa musique.
---@param nom? string nom du son ("record.cat"), ou rien pour tout couper
function Player:stopSound(nom) end
--- Titre au milieu de l'écran.
---@param titre string
---@param sous_titre? string
---@param durees? { fadeIn?: number, stay?: number, fadeOut?: number } en secondes
function Player:sendTitle(titre, sous_titre, durees) end
--- Texte au-dessus de la barre d'objets.
---@param texte string
function Player:sendActionBar(texte) end
--- Astuce au-dessus de la barre d'objets (« tip ») : ne remplace ni le titre ni la barre
--- d'action. Un pack de ressources peut la redessiner (binding `#tip_text` du HUD).
---@param texte string
function Player:sendTip(texte) end
--- Efface le titre affiché.
function Player:clearTitle() end
--- Heure du jour vue par ce joueur seul (0 à 24000 : 1000 matin, 6000 midi, 13000 soir,
--- 18000 minuit). Le cycle du monde, `/time` et `monde:setTime` ne la remplacent pas chez lui.
--- `nil` : il revoit l'heure du monde.
---@param ticks integer|nil
function Player:setTime(ticks) end
--- Caméra : une ligne de `/camera` sans les joueurs visés (`"set minecraft:free pos ~ ~10 ~"`).
---@param ligne string
function Player:camera(ligne) end
--- Caméra sur un préréglage (`minecraft:free`, `minecraft:third_person`… ou d'un plugin).
---@param preset string
---@param options? { pos?: number[], rot?: number[], facing?: number[]|Creature|Player, ease?: { [1]: number, [2]: string }, viewOffset?: number[], entityOffset?: number[], default?: boolean }
function Player:setCamera(preset, options) end
--- Rend la caméra normale.
function Player:clearCamera() end
--- Fondu de l'écran (durées en secondes, couleur de 0 à 255).
---@param options? { fadeIn?: number, hold?: number, fadeOut?: number, color?: integer[] }
function Player:fadeCamera(options) end
--- Champ de vision (30 à 110), atteint en `duree` secondes.
---@param champ number
---@param duree? number
---@param adoucissement? string
function Player:setCameraFov(champ, duree, adoucissement) end
---@param duree? number
---@param adoucissement? string
function Player:clearCameraFov(duree, adoucissement) end
--- Caméra accrochée à une créature ou un joueur.
---@param entite Creature|Player|string|integer
function Player:attachCamera(entite) end
function Player:detachCamera() end
--- Caméra tournée vers une entité, avec un décalage du centre visé.
---@param entite Creature|Player|string|integer
---@param decalage? number[]
function Player:setCameraTarget(entite, decalage) end
function Player:removeCameraTarget() end
--- Joue un chemin enregistré par server.camera.addSpline.
---@param nom string
function Player:playCameraSpline(nom) end
---@return { helmet: string, chestplate: string, leggings: string, boots: string } noms des pièces portées ("" : rien)
function Player:getArmor() end
--- Pose une pièce d'armure ; sans objet, la case se vide.
---@param case "helmet"|"chestplate"|"leggings"|"boots"
---@param objet? string nom de l'objet
---@param options? { name?: string, lore?: string[] }
function Player:setArmor(case, objet, options) end
---@return string identifiant Xbox ("" si le compte n'est pas vérifié)
function Player:getXuid() end
--- Ping du joueur en millisecondes : aller-retour entre le serveur et son jeu (par le
--- proxy s'il y en a un), lissé, mesuré toutes les 2 secondes.
---@return integer|nil ms (nil tant que la première mesure n'est pas revenue)
function Player:getPing() end
--- Taille du joueur à l'écran (1 : normale).
---@param taille number de 0.1 à 10
function Player:setScale(taille) end
--- Tableau sur le côté de l'écran.
---@param titre string
---@param lignes string[] 15 au plus, toutes différentes
function Player:setSidebar(titre, lignes) end
--- Retire le tableau latéral.
function Player:clearSidebar() end
--- Barre en haut de l'écran.
---@param titre string
---@param remplissage? number de 0 à 1
---@param couleur? "pink"|"blue"|"red"|"green"|"yellow"|"purple"|"white"
function Player:setBossBar(titre, remplissage, couleur) end
--- Retire la barre de boss.
function Player:clearBossBar() end
--- Donne au joueur le skin resources/skins/<nom>.png du plugin (et <nom>.geo.json s'il existe).
---@param nom string
---@param options? { slim: boolean }
function Player:setSkin(nom, options) end
--- Donne au joueur la cape resources/capes/<nom>.png du plugin (64 × 32).
---@param nom string
function Player:setCape(nom) end
--- Rend au joueur le skin et la cape de son jeu.
function Player:resetSkin() end
---@return number
function Player:getYaw() end
---@return number
function Player:getPitch() end
--- Direction regardée parmi les six.
---@return integer dx, integer dy, integer dz
function Player:getDirection() end

---@class Event
local Event = {}
---@return string
function Event:getEventName() end
---@return boolean
function Event:isCancelled() end
function Event:cancel() end
function Event:uncancel() end
---@return boolean
function Event:isCancellable() end
---@return Player
function Event:getPlayer() end
---@return Player
function Event:getEntity() end
---@return Block
function Event:getBlock() end
---@return Block
function Event:getBed() end
---@return Item
function Event:getItem() end
---@return Item[]
function Event:getDrops() end
---@param butin { name: string, count: integer }[]
function Event:setDrops(butin) end
---@return string
function Event:getMessage() end
---@param texte string
function Event:setMessage(texte) end
---@return string texte du panneau, une ligne par retour à la ligne (SignChangeEvent)
function Event:getText() end
---@param texte string
function Event:setText(texte) end
---@return string
function Event:getJoinMessage() end
---@param texte string "" : aucun message
function Event:setJoinMessage(texte) end
---@return string
function Event:getQuitMessage() end
---@param texte string
function Event:setQuitMessage(texte) end
---@return string
function Event:getQuitReason() end
---@param texte string
function Event:setKickMessage(texte) end
---@return string
function Event:getCommand() end
---@param texte string
function Event:setCommand(texte) end
---@return integer
function Event:getAction() end
---@return string
function Event:getCause() end
---@return number
function Event:getBaseDamage() end
---@param n number
function Event:setBaseDamage(n) end
---@return number
function Event:getDamage() end
---@return Player?
function Event:getDamager() end
---@return string
function Event:getDeathMessage() end
---@param texte string
function Event:setDeathMessage(texte) end
---@return boolean
function Event:getKeepInventory() end
---@param garder boolean
function Event:setKeepInventory(garder) end
---@return number x, number y, number z
function Event:getRespawnPosition() end
function Event:setRespawnPosition(x, y, z) end
---@return integer
function Event:getNewGamemode() end
---@return number
function Event:getAmount() end
--- PlayerItemHoldEvent, PlayerItemReleaseEvent : ticks écoulés depuis le début de l'appui.
---@return integer
function Event:getTicks() end
---@param n number
function Event:setAmount(n) end
--- PluginEnableEvent, PluginDisableEvent : la fiche du plugin (name, version, authors…).
---@return table
function Event:getPlugin() end
--- PlayerPreLoginEvent, PlayerDisconnectEvent : adresse du client.
---@return string
function Event:getAddress() end
---@return string
function Event:getIp() end
--- PlayerDisconnectEvent : pseudo, ou nil si le client n'avait pas atteint le login.
---@return string?
function Event:getPlayerName() end
--- PlayerDataLoadEvent : vrai à la toute première visite du joueur.
---@return boolean
function Event:isNewPlayer() end


---@class Form
local Form = {}
--- Bouton (formulaire server.form) ; image : chemin du jeu ou d'un pack, ou https://… Renvoie son numéro.
---@param texte string
---@param image? string
---@return integer
function Form:button(texte, image) end
---@param texte string
function Form:label(texte) end
---@param texte string
---@param exemple? string
---@param defaut? string
---@param nom? string
function Form:input(texte, exemple, defaut, nom) end
---@param texte string
---@param defaut? boolean
---@param nom? string
function Form:toggle(texte, defaut, nom) end
---@param texte string
---@param min number
---@param max number
---@param pas? number
---@param defaut? number
---@param nom? string
function Form:slider(texte, min, max, pas, defaut, nom) end
---@param texte string
---@param choix string[]
---@param defaut? integer
---@param nom? string
function Form:dropdown(texte, choix, defaut, nom) end
--- Réponse : numéro du bouton (server.form), vrai/faux (server.modal), table des champs (server.customForm).
---@param fonction fun(joueur: Player, reponse: any)
---@return Form
function Form:onSubmit(fonction) end
---@param fonction fun(joueur: Player)
---@return Form
function Form:onClose(fonction) end
---@param texte string
function Form:setTitle(texte) end
---@param texte string
function Form:setContent(texte) end
---@param joueur Player|string
function Form:send(joueur) end

---@alias EventName
---| "PluginEnableEvent" | "PluginDisableEvent" | "PlayerPreLoginEvent" | "PlayerDataLoadEvent"
---| "PlayerDataSaveEvent" | "PlayerDisconnectEvent"
---| "PlayerLoginEvent" | "PlayerJoinEvent" | "PlayerQuitEvent" | "PlayerChatEvent"
---| "PlayerCommandPreprocessEvent" | "ServerCommandEvent" | "BlockBreakEvent" | "BlockPlaceEvent"
---| "SignChangeEvent" | "PlayerInteractEvent" | "EntityDamageEvent" | "EntityDamageByEntityEvent" | "PlayerDeathEvent"
---| "PlayerRespawnEvent" | "PlayerDropItemEvent" | "EntityItemPickupEvent" | "PlayerGameModeChangeEvent"
---| "ProjectileHitEvent" | "ExplosionEvent"
---| "CreatureSpawnEvent" | "CreatureDamageEvent" | "CreatureDeathEvent" | "CreatureInteractEvent" | "PlayerItemUseEvent" | "PlayerItemHoldEvent" | "PlayerItemReleaseEvent" | "PlayerItemConsumeEvent" | "PlayerExhaustEvent" | "PlayerExperienceChangeEvent"
---| "PlayerBedEnterEvent" | "PlayerBedLeaveEvent" | "LeavesDecayEvent" | "BlockFallEvent" | "BlockGrowEvent"
---| "InventoryOpenEvent" | "InventoryCloseEvent" | "BlockRedstoneEvent" | "BlockPistonExtendEvent" | "BlockPistonRetractEvent"
---| "CommandBlockExecuteEvent" | "BlockUpdateEvent" | "EntityExplodeEvent" | "BlockBurnEvent" | "BlockSpreadEvent" | "LootGenerateEvent" | "CreatureTickEvent" | "WorldLoadEvent" | "WorldUnloadEvent"

---@class ItemChanges
---@field food? number points de faim rendus (0 à 20)
---@field saturation? number satiété rendue (0 à 20)
---@field leftover? string objet qui reste en main après le repas ("" : rien)
---@field durability? number utilisations avant de casser (0 : incassable)
---@field attackDamage? number dégâts d'un coup

---@class BlockChanges
---@field projectile? string elle tire ce projectile au lieu de frapper ("minecraft:arrow", "minecraft:snowball", "minecraft:small_fireball")
---@field projectileDamage? number dégâts d'un projectile, en points de vie (3 par défaut)
---@field shootInterval? number secondes entre deux tirs (2 par défaut)
---@field shootRange? number distance de tir, en blocs (15 par défaut)
---@field knockbackResistance? number résistance au recul quand on la frappe, de 0 (recul entier) à 1 (aucun recul) ; celle de l'espèce par défaut
---@field potion? string contenu de ses potions, avec projectile = "minecraft:splash_potion" ("poison", "strong_healing"…)
---@field explosion? number elle explose au contact : la puissance (3 pour un creeper)
---@field drops? table butin : { ["minecraft:diamond"] = 2 } ou { "minecraft:stick", { "minecraft:flint", 3 } }
---@field falls? boolean tombe quand rien ne le porte
---@field needsFloor? boolean se détache si le bloc du dessous disparaît
---@field breakable? boolean peut être cassé en survie
---@field power? integer puissance de redstone émise (0 à 15)
---@field randomTick? boolean reçoit les ticks aléatoires (onRandomTick)
---@field onInteract? fun(joueur: Player, bloc: Block, event: Event): boolean? clic droit ; true annule le clic du jeu
---@field onBreak? fun(joueur: Player, bloc: Block, event: Event)
---@field onPlace? fun(joueur: Player, bloc: Block, event: Event)
---@field onRedstone? fun(bloc: Block, puissance: integer, avant: integer) le courant reçu change
---@field onRandomTick? fun(bloc: Block)
---@field onScheduledUpdate? fun(bloc: Block) après monde:scheduleBlockUpdate

---@class NewItem
---@field name? string nom affiché au joueur
---@field icon? string image : celle d'un objet du jeu ("emerald", "diamond_spear"…) ou d'un pack de ressources
---@field maxStack? number taille de pile (1 à 64)
---@field glint? boolean brille comme un objet enchanté
---@field category? "construction"|"nature"|"equipment"|"items" onglet du menu créatif
---@field group? string groupe du menu créatif (case qui se déplie)
---@field creative? boolean présent dans le menu créatif (vrai par défaut)
---@field food? number points de faim rendus : l'objet se mange
---@field saturation? number satiété rendue
---@field alwaysEdible? boolean se mange le ventre plein
---@field leftover? string objet qui reste en main après le repas
---@field durability? number utilisations avant de casser
---@field attackDamage? number dégâts d'un coup
---@field handEquipped? boolean tenu en main comme un outil
---@field cooldown? string catégorie de recharge (joueur:startCooldown)
---@field cooldownTime? number durée de recharge déclarée au jeu, en secondes
---@field hold? boolean se garde enfoncé (arme automatique) : PlayerItemHoldEvent à chaque tick tant que le clic est tenu
---@field holdSpeed? number vitesse de marche pendant l'appui (0 à 1 ; 1 par défaut)

---@class ItemModifier
local ItemModifier = {}
--- Crée un objet nouveau, déclaré aux joueurs à leur connexion. À appeler au chargement du plugin.
---@param nom string "espace:objet", par exemple "monserveur:rubis"
---@param reglages? NewItem
function ItemModifier.create(nom, reglages) end
--- Change ce que vaut un objet du jeu.
---@param nom string nom complet, par exemple "minecraft:bread"
---@param valeurs ItemChanges
function ItemModifier.modify(nom, valeurs) end
--- Rend l'objet à la règle du jeu.
---@param nom string
function ItemModifier.reset(nom) end

---@class NewBlock
---@field name? string nom affiché au joueur
---@field texture? string image : nom de terrain_texture.json (pack de ressources) ou d'un bloc du jeu
---@field textureTop? string image du dessus, si elle diffère des côtés
---@field textureBottom? string image du dessous, si elle diffère des côtés
---@field textureFront? string image de la face avant (avec rotation = "facing")
---@field rotation? "axis"|"facing" orientation à la pose : couché comme une bûche, ou tourné vers le joueur
---@field stages? string[] images des stades de croissance, de la pousse à la maturité
---@field transparent? boolean laisse voir à travers les parties vides de l'image
---@field geometry? string forme : "minecraft:geometry.cross" ou un modèle du pack ("geometry.ma_dalle")
---@field solid? boolean arrête les joueurs (faux pour une plante)
---@field width? number largeur de la boîte du bloc, en blocs (0.0625 à 1)
---@field height? number hauteur de la boîte du bloc, en blocs (0.5 pour une dalle)
---@field tool? "pickaxe"|"axe"|"shovel"|"hoe"|"sword"|"shears"|"none" outil qui convient
---@field tier? "wood"|"gold"|"stone"|"copper"|"iron"|"diamond"|"netherite" matériau minimal de l'outil pour le butin
---@field xp? number expérience rendue quand il est cassé
---@field xpMax? number borne haute de l'expérience (tirée entre xp et xpMax)
---@field hardness? number dureté (pierre : 1.5)
---@field light? number lumière émise, de 0 à 15
---@field friction? number glissance (0.6 par défaut)
---@field category? "construction"|"nature"|"equipment"|"items" onglet du menu créatif
---@field group? string groupe du menu créatif
---@field creative? boolean présent dans le menu créatif (vrai par défaut)
---@field drops? table butin, comme dans server.blocks.modify
---@field falls? boolean tombe quand rien ne le porte
---@field needsFloor? boolean se détache si le bloc du dessous disparaît
---@field breakable? boolean peut être cassé en survie

---@class BlockModifier
local BlockModifier = {}
--- Crée un bloc nouveau (cube plein), déclaré aux joueurs à leur connexion. À appeler au chargement du plugin.
---@param nom string "espace:bloc", par exemple "monserveur:minerai_rubis"
---@param reglages? NewBlock
function BlockModifier.create(nom, reglages) end
--- Change ce que répond un bloc du jeu.
---@param nom string nom complet, par exemple "minecraft:gravel"
---@param valeurs BlockChanges
function BlockModifier.modify(nom, valeurs) end
--- Rend le bloc à la règle du jeu.
---@param nom string
function BlockModifier.reset(nom) end

---@class Creature
local Creature = {}
--- Sa sorte : "monserveur:vache_doree" pour une créature créée, "minecraft:cow" sinon.
---@return string
function Creature:getType() end
--- La créature du jeu dont elle a l'apparence.
---@return string
function Creature:getLooks() end
---@return boolean
function Creature:isCustom() end
---@return boolean
function Creature:isBaby() end
---@return number x, number y, number z
function Creature:getPosition() end
---@return string nom du monde de la créature
function Creature:getWorldName() end
---@return World monde de la créature
function Creature:getWorld() end
---@return number
function Creature:getHealth() end
---@return number
function Creature:getMaxHealth() end
---@return string
function Creature:getNameTag() end
---@return integer
function Creature:getId() end
---@param vie number
function Creature:setHealth(vie) end
---@param texte string
function Creature:setNameTag(texte) end
--- Elle meurt et rend son butin.
function Creature:kill() end
--- Elle disparaît sans rien rendre.
function Creature:remove() end
--- IA : marcher jusqu'à ce point.
function Creature:walkTo(x, z) end
--- IA : s'en prendre à ce joueur (créature hostile).
---@param joueur Player|string
function Creature:attack(joueur) end
--- IA : oublier sa cible.
function Creature:calm() end

---@class NewEntity
---@field looks string obligatoire : la créature du jeu dont elle part ("minecraft:cow")
---@field ownModel? boolean son apparence vient du pack de ressources, qui la définit sous le même nom
---@field name? string nom affiché au-dessus d'elle
---@field nameVisible? boolean le nom se voit de loin (vrai par défaut)
---@field health? number points de vie
---@field speed? number vitesse, à l'échelle du jeu (vache : 0.25)
---@field scale? number taille par rapport à l'espèce
---@field width? number largeur de la boîte de collision, en blocs (avec height)
---@field height? number hauteur de la boîte de collision, en blocs (avec width)
---@field hostile? boolean elle s'en prend aux joueurs qu'elle voit (par défaut : comme son espèce)
---@field attackDamage? number dégâts d'un de ses coups, en points de vie
---@field sight? number distance, en blocs, à laquelle elle repère un joueur
---@field drops? table butin : { ["minecraft:gold_ingot"] = 2 } ou { ["minecraft:gold_ingot"] = { 1, 3 } }
---@field xp? number expérience quand un joueur la tue
---@field xpMax? number borne haute de l'expérience
---@field spawn? SpawnRule elle apparaît d'elle-même autour des joueurs
---@field onTick? fun(creature: Creature, event: Event) appelée chaque seconde : son IA

---@class SpawnRule
---@field weight? number chances d'un essai par joueur et par seconde, en millièmes (10 par défaut)
---@field group? integer|integer[] taille du groupe : n ou { de, à }
---@field light? "any"|"dark"|"bright"
---@field biomes? string[] biomes permis ("plains"…) ; tous sinon
---@field maxNearby? integer au plus autant des siennes près d'un joueur (4)
---@field dimension? "overworld"|"nether"|"end"|"any"

---@class CraftingManager
local CraftingManager = {}
--- Recette d'établi avec forme ; rend son nom.
---@param forme string[] jusqu'à 3 lignes de 3 lettres ("AAA", " B ")
---@param cles table<string, string|Item> lettre → objet, ou "#famille"
---@param resultat Item|string
---@param nom? string
---@return string
function CraftingManager:registerShapedRecipe(forme, cles, resultat, nom) end
---@param ingredients (string|Item)[]
---@param resultat Item|string
---@param nom? string
---@return string
function CraftingManager:registerShapelessRecipe(ingredients, resultat, nom) end
--- Retire la recette de plugin de ce nom, sinon toutes les recettes d'établi de cet objet.
function CraftingManager:removeRecipe(nom) end
---@param options? number|{xp?: number, type?: "ore"|"food"}
function CraftingManager:registerFurnaceRecipe(objet, resultat, options) end
function CraftingManager:removeFurnaceRecipe(objet) end
function CraftingManager:registerBrewingRecipe(flacon, ingredient, resultat) end
function CraftingManager:removeBrewingRecipe(flacon, ingredient) end
---@return string
function CraftingManager:registerStonecutterRecipe(bloc, resultat, nom) end
function CraftingManager:removeStonecutterRecipe(nom) end
---@return string
function CraftingManager:registerSmithingRecipe(modele, objet, matiere, resultat, nom) end
function CraftingManager:removeSmithingRecipe(nom) end

---@class TradeOffer
---@field buy Item|string
---@field buy2? Item|string
---@field sell Item|string
---@field maxUses? integer
---@field level? integer 1 à 5

---@class TradeManager
local TradeManager = {}
---@param metier string "librarian", "farmer", "wandering_trader"…
---@param offre TradeOffer
function TradeManager.add(metier, offre) end
function TradeManager.remove(metier, objetVendu) end
function TradeManager.clear(metier) end
function TradeManager.reset(metier) end

---@class LootEntry
---@field item string|Item objet (nom ou Item)
---@field count? integer|integer[] quantité, ou { min, max }
---@field weight? integer poids (1 par défaut)

---@class LootTableManager
local LootTableManager = {}
--- Crée une table (« monplugin:tresor ») ou remplace une table du jeu de même nom.
---@param nom string
---@param table {rolls?: integer|integer[], entries: (LootEntry|string)[]}
---@return string
function LootTableManager.register(nom, table) end
function LootTableManager.unregister(nom) end
---@return boolean
function LootTableManager.exists(nom) end
--- Tire une table de ce plugin.
---@return Item[]
function LootTableManager.roll(nom) end

---@class TrimManager
local TrimManager = {}
--- Ce modèle de forge donne ce motif.
---@param nom string
---@param modele string|Item
function TrimManager.addPattern(nom, modele) end
--- Cet objet donne cette matière, de cette couleur de texte (« c » pour §c).
---@param nom string
---@param objet string|Item
---@param couleur? string
function TrimManager.addMaterial(nom, objet, couleur) end

---@class PlayerPropertyManager
local PlayerPropertyManager = {}
--- Déclare une propriété entière de minecraft:player (au chargement du plugin), lue par les packs.
---@param nom string ex. "monplugin:armure"
---@param min integer
---@param max integer
function PlayerPropertyManager.define(nom, min, max) end

---@class EnchantmentManager
local EnchantmentManager = {}
---@param nom string
---@param reglages? {name?: string, maxLevel?: integer}
function EnchantmentManager.register(nom, reglages) end
function EnchantmentManager.disable(nom) end
function EnchantmentManager.enable(nom) end

---@class EntityCreator
local EntityCreator = {}
--- Crée une créature à partir d'une créature du jeu : même apparence et même comportement, ses propres valeurs.
---@param nom string "espace:creature", par exemple "monserveur:vache_doree"
---@param reglages NewEntity
function EntityCreator.create(nom, reglages) end
--- Fait apparaître une créature, du jeu ou créée par un plugin.
---@param nom string
---@param x number
---@param y number
---@param z number
function EntityCreator.spawn(nom, x, y, z) end

---@class ShotOptions
---@field speed? number vitesse, en blocs par tick (1.6 par défaut, celle d'une flèche)
---@field damage? number dégâts, en points de vie (3 par défaut)
---@field gravity? number ce qu'il perd vers le bas à chaque tick (0.05 par défaut ; 0 : il file droit)
---@field explosion? number puissance de l'explosion à l'impact (0 par défaut : aucune)

--- Tire un projectile : une entité du jeu lancée d'un point dans une direction.
---@param nom string "minecraft:arrow", "minecraft:snowball", "minecraft:small_fireball"…
---@param x number
---@param y number
---@param z number
---@param dx number direction (pas besoin d'être de longueur 1)
---@param dy number
---@param dz number
---@param reglages? ShotOptions
function EntityCreator.shoot(nom, x, y, z, dx, dy, dz, reglages) end

---@class Server
---@field items ItemModifier
---@field entities EntityCreator
---@field blocks BlockModifier
---@field trades TradeManager
---@field lootTables LootTableManager
---@field trims TrimManager
---@field playerProperties PlayerPropertyManager
---@field enchantments EnchantmentManager
---@field version string version de Basalt
---@field game_version string version du jeu annoncée
---@field protocol integer protocole annoncé
---@field max_players integer
server = {}

--- Enregistrer un écouteur à la manière de PocketMine : une table de méthodes
--- `onBlockBreak(event)`, `onPlayerJoin(event)`, `onEnable(event)`… avec, au besoin,
--- `priorities` et `handleCancelled`. C'est la seule façon de réagir aux événements.
---@param ecouteur table
function server.registerEvents(ecouteur) end
--- Une seule fonction pour un événement.
---@param evenement EventName
---@param fonction fun(event: Event)
---@param priorite? string EventPriority.LOWEST … MONITOR
---@param handleCancelled? boolean
function server.registerEvent(evenement, fonction, priorite, handleCancelled) end
--- Formulaire à boutons (voir docs/FORMULAIRES.md).
---@param titre string
---@param texte? string
---@return Form
function server.form(titre, texte) end
--- Formulaire oui/non : la réponse est vraie pour le premier bouton.
---@return Form
function server.modal(titre, texte, oui, non) end
--- Formulaire à champs.
---@param titre string
---@return Form
function server.customForm(titre) end
--- Horloge murale en millisecondes (seul l'écart entre deux valeurs compte).
---@return number
function server.millis() end
--- Déclarer une commande (console et jeu). La fonction reçoit les arguments puis le joueur
--- (nil depuis la console).
---@param nom string
---@param description string|fun(args: string[], joueur: Player?)
---@param fonction? fun(args: string[], joueur: Player?)
function server.command(nom, description, fonction) end
---@param texte string
function server.log(texte) end
---@param texte string
function server.warn(texte) end
---@param texte string
function server.broadcast(texte) end
---@param pseudo string
---@return Player?
function server.getPlayer(pseudo) end
---@return Player[]
function server.getOnlinePlayers() end
---@return World
function server.getWorld() end
---@param nom string
---@return integer? état par défaut du bloc, ou nil
function server.blockState(nom) end
---@param etat integer
---@return string
function server.blockName(etat) end
--- Recettes : ajouter ou retirer (établi, four, alambic).
---@return CraftingManager
function server.getCraftingManager() end
--- Un objet : server.item("minecraft:diamond_sword", 1, { customName = "…", lore = { "…" }, enchantments = { sharpness = 3 }, unbreakable = true })
---@param nom string
---@param quantite? integer
---@param options? { customName?: string, lore?: string[], enchantments?: table<string, integer>, meta?: integer, damage?: integer, unbreakable?: boolean }
---@return Item
function server.item(nom, quantite, options) end
---@return Item
function server.air() end
function server.getGameRule(nom) end
function server.setGameRule(nom, valeur) end
--- Le planificateur du plugin (le même que self:getScheduler()).
---@return TaskScheduler
function server.getScheduler() end
--- Le groupe de travail des AsyncTask.
---@return AsyncPool
function server.getAsyncPool() end
--- Dossier des données du plugin : `plugin_data/<nom>/` (le seul où il écrit).
---@return string
function server.getDataFolder() end
--- Contenu de `resources/<nom>`, fourni avec le plugin, ou nil.
---@param nom string
---@return string?
function server.getResource(nom) end
--- Copie `resources/<nom>` dans le dossier des données (un fichier déjà là est gardé, sauf si `remplacer`).
---@param nom string
---@param remplacer? boolean
---@return boolean
function server.saveResource(nom, remplacer) end
--- Copie `resources/config.yml` dans le dossier des données s'il n'y est pas encore.
---@return boolean
function server.saveDefaultConfig() end
--- Garde une valeur dans `plugin_data/<plugin>/<nom>.data`.
---@param nom string
---@param valeur any
function server.saveData(nom, valeur) end
---@param nom string
---@param defaut any
---@return any
function server.loadData(nom, defaut) end
--- Réglages de `plugin_data/<nom>/config.yml` (copié de `resources/config.yml` au premier lancement).
---@param defauts table
---@return table
function server.getConfig(defauts) end
--- Lit un fichier du dossier des données.
---@param nom string
---@return string?
function server.read(nom) end
---@param nom string
---@param texte string
---@return boolean
function server.write(nom, texte) end
---@param nom string
---@param texte string
function server.append(nom, texte) end
---@return integer
function server.time() end
---@param format? string
---@return string
function server.date(format) end
---@return number
function server.clock() end
---@return string
function server.getMotd() end
---@param texte string
function server.setMotd(texte) end
--- Arrête le serveur proprement (quand la fonction en cours se termine).
function server.stop() end
--- Personnages non joueurs.
---@param nom string
function server.spawnNpc(nom, x, y, z) end
---@param nom string
---@param vx number blocs par seconde sur x
---@param vz number blocs par seconde sur z
function server.walkNpc(nom, vx, vz) end
---@param nom string
function server.teleportNpc(nom, x, y, z) end
---@param nom string
function server.removeNpc(nom) end
function server.removeNpcs() end

GameMode = { SURVIVAL = 0, CREATIVE = 1, ADVENTURE = 2, SPECTATOR = 3 }
EventPriority = { LOWEST = "LOWEST", LOW = "LOW", NORMAL = "NORMAL", HIGH = "HIGH", HIGHEST = "HIGHEST", MONITOR = "MONITOR" }
PlayerInteractEvent = { LEFT_CLICK_BLOCK = 0, RIGHT_CLICK_BLOCK = 1 }
EntityDamageEvent = { CAUSE_FALL = "FALL", CAUSE_VOID = "VOID", CAUSE_ENTITY_ATTACK = "ENTITY_ATTACK", CAUSE_SUICIDE = "SUICIDE", CAUSE_CUSTOM = "CUSTOM", CAUSE_STARVATION = "STARVATION", CAUSE_MAGIC = "MAGIC", CAUSE_FIRE = "FIRE", CAUSE_FIRE_TICK = "FIRE_TICK", CAUSE_DROWNING = "DROWNING", CAUSE_CONTACT = "CONTACT", CAUSE_SUFFOCATION = "SUFFOCATION" }
---@type table<string, string> couleurs et styles du chat (TextFormat.GREEN, RED, GOLD…)
TextFormat = {}

--- Donne à un PNJ le skin resources/skins/<nom>.png du plugin ; sans nom, l'apparence par défaut.
---@param pnj string
---@param nom? string
---@param options? { slim: boolean }
function server.setNpcSkin(pnj, nom, options) end

--- Pose la créature sur ce joueur (sur sa tête par défaut) ; `nil` la repose à terre.
---@param joueur Player|string|nil
---@param place? { x: number, y: number, z: number } comptée depuis les yeux du joueur
function Creature:rideOn(joueur, place) end

--- Tourne la créature : yaw en degrés (0 = sud, 90 = ouest, 180 = nord, 270 = est, comme les
--- joueurs). Pratique avec `setStatic(true)` : décor, coffre, PNJ tourné vers une allée.
---@param yaw number
function Creature:setYaw(yaw) end

--- Fait jouer par le jeu de ceux qui voient la créature une animation de son pack de ressources
--- (`animation.<…>`, déclarée dans le `.entity.json` de la créature ou du jeu). Rien n'est
--- enregistré : un joueur qui arrive ensuite ne voit pas l'animation en cours.
---@param animation string nom complet, par exemple `"animation.monserveur.gardien.frappe"`
---@param options? { nextState?: string, stopWhen?: string, controller?: string, blendOut?: number }
function Creature:playAnimation(animation, options) end

--- `true` : créature immobile, sans IA, gravité ni recul (PNJ, coffre, décor). Elle ne bouge
--- plus que par `teleport`. `false` lui rend sa vie.
---@param immobile boolean
function Creature:setStatic(immobile) end
--- Variante de la créature (query.variant dans le pack) : texture, forme ou accessoires d'un modèle propre.
---@param n integer
function Creature:setVariant(n) end
--- Effet d'un coup reçu (la créature rougit) chez ceux qui la voient, sans dégâts : pour des
--- coups réglés par le plugin (setHealth ne montre rien).
function Creature:hurt() end
---@return integer
function Creature:getVariant() end

--- Vrai si la créature est immobile (`setStatic`).
---@return boolean
function Creature:isStatic() end

--- Distance (en blocs, de 0 à 512) jusqu'à laquelle les joueurs voient la créature ; 0 : la
--- distance ordinaire (80 blocs). Un boss ou une icône à voir de loin. Enregistré avec la créature.
---@param blocs number
function Creature:setViewDistance(blocs) end

--- Distance de vue réglée par `setViewDistance` (0 : l'ordinaire).
---@return number
function Creature:getViewDistance() end

--- Bouton d'interaction montré au joueur qui vise la créature (mobile, manette) ; au clavier,
--- c'est le clic droit. Déclenche `CreatureInteractEvent`. `""` le retire.
---@param texte string
function Creature:setInteractText(texte) end

---@return string
function Creature:getInteractText() end

--- `false` : la créature n'est jamais enregistrée dans le monde (familier, cosmétique).
---@param garder boolean
function Creature:setPersistent(garder) end

--- Vrai si le joueur est en selle ou dans un bateau.
---@return boolean
function Player:isRiding() end

--- Vol permis en survie ou en aventure : double saut pour s'envoler, pas de dégâts de chute
--- en vol.
---@param permis boolean
function Player:setAllowFlight(permis) end

---@return boolean
function Player:getAllowFlight() end

--- Pose depuis la seconde main (rush) : avec un objet qui ne se pose pas en main (épée, outil,
--- main vide), un clic droit sur un bloc pose le bloc de la seconde main. Éteinte par défaut.
---@param permis boolean
function Player:setOffhandPlacing(permis) end

---@return boolean
function Player:getOffhandPlacing() end

--- Ajoute au skin du joueur la pièce resources/parts/<nom>.png et <nom>.geo.json.
---@param nom string
function Player:addSkinPart(nom) end
---@param nom string
function Player:removeSkinPart(nom) end
function Player:clearSkinParts() end
--- Faux si le skin du joueur n'accepte pas de pièces.
---@return boolean
function Player:canWearSkinParts() end
---@return boolean
function Player:isFlying() end
---@return boolean
function Player:isOnGround() end
--- Les créatures de ce monde, toutes ou d'une sorte.
---@param sorte? string
---@return Creature[]
function World:getEntities(sorte) end

---@class Database
local Database = {}
--- Les lignes trouvées : une liste de tables, une clé par colonne.
---@param sql string
---@param ... string|number|boolean|nil valeurs des « ? »
---@return table[]
function Database:query(sql, ...) end
--- La première ligne trouvée, ou nil.
---@param sql string
---@return table|nil
function Database:queryOne(sql, ...) end
--- INSERT, UPDATE, DELETE, CREATE… Rend les lignes changées et le dernier identifiant inséré.
---@param sql string
---@return integer changees, integer identifiant
function Database:execute(sql, ...) end
--- Plusieurs écritures d'un bloc : tout, ou rien si la fonction échoue.
---@param travail fun(db: Database)
function Database:transaction(travail) end
function Database:close() end

---@class HttpResponse
---@field ok boolean code 200 à 299
---@field status integer 0 si la requête n'a pas abouti
---@field body string
---@field contentType string
---@field error? string raison d'un échec
local HttpResponse = {}
--- La réponse lue en JSON.
---@return any
function HttpResponse:json() end

--- Caméra : préréglages et chemins des plugins.
server.camera = {}
--- Ajoute (ou remplace) un préréglage « monplugin:nom », envoyé à tous et proposé par /camera.
---@param nom string
---@param options? { parent?: string, pos?: number[], rot?: number[], rotationSpeed?: number, snapToTarget?: boolean, horizontalLimit?: number[], verticalLimit?: number[], continueTargeting?: boolean, trackingRadius?: number, viewOffset?: number[], entityOffset?: number[], radius?: number, minYaw?: number, maxYaw?: number, audioListener?: "camera"|"player", playerEffects?: boolean, controlScheme?: integer }
function server.camera.addPreset(nom, options) end
--- Enregistre un chemin de caméra, joué par joueur:playCameraSpline ou /camera … play_spline.
---@param nom string
---@param options { time: number, points: number[][], linear?: boolean, progress?: table[], rotations?: table[] }
function server.camera.addSpline(nom, options) end

server.http = {}
--- Requête HTTP : la fonction appelante se met en pause jusqu'à la réponse ; avec `rappel`,
--- l'appel rend la main tout de suite et `rappel` reçoit la réponse.
---@param options { url: string, method?: string, headers?: table<string, string>, body?: string|table, timeout?: number }
---@param rappel? fun(r: HttpResponse)
---@return HttpResponse
function server.http.request(options, rappel) end
---@param url string
---@param entetes? table<string, string>
---@param rappel? fun(r: HttpResponse)
---@return HttpResponse
function server.http.get(url, entetes, rappel) end
---@param url string
---@param corps string|table une table est envoyée en JSON
---@param entetes? table<string, string>
---@param rappel? fun(r: HttpResponse)
---@return HttpResponse
function server.http.post(url, corps, entetes, rappel) end

server.json = {}
---@param texte string
---@return any
function server.json.decode(texte) end
---@param valeur any
---@return string
function server.json.encode(valeur) end

server.database = {}
--- Ouvre (ou crée) la base SQLite plugin_data/<plugin>/<nom>.db.
---@param nom? string
---@return Database
function server.database.sqlite(nom) end

--- Se connecte à un serveur MySQL ou MariaDB (mêmes fonctions que SQLite).
---@param options { host?: string, port?: integer, user: string, password?: string, database?: string }
---@return Database
function server.database.mysql(options) end

---@class MongoCollection
local MongoCollection = {}
---@param filtre? table
---@param options? { limit?: integer, skip?: integer, sort?: table, fields?: table }
---@return table[]
function MongoCollection:find(filtre, options) end
---@return table|nil
function MongoCollection:findOne(filtre, options) end
---@param document table un document, ou une liste de documents
---@return integer
function MongoCollection:insert(document) end
---@param filtre table
---@param changement table
---@param options? { upsert?: boolean, multi?: boolean }
---@return integer trouves, integer modifies
function MongoCollection:update(filtre, changement, options) end
---@param filtre table
---@param options? { multi?: boolean }
---@return integer
function MongoCollection:delete(filtre, options) end
---@param filtre? table
---@return integer
function MongoCollection:count(filtre) end

---@class MongoDb
local MongoDb = {}
---@param nom string
---@return MongoCollection
function MongoDb:collection(nom) end
function MongoDb:close() end

--- Se connecte à un serveur MongoDB.
---@param options { host?: string, port?: integer, database: string, user?: string, password?: string, authSource?: string }
---@return MongoDb
function server.database.mongodb(options) end
--- Valeur « null » d'un champ MongoDB.
server.database.null = {}
--- Identifiant d'un document, à partir de ses 24 chiffres hexadécimaux.
---@param hex string
function server.database.objectId(hex) end

--- Lance une fonction dans une coroutine du serveur : ses requêtes à MySQL ou MongoDB
--- n'attendent pas sur place.
---@param fonction function
function server.async(fonction, ...) end

--- Crée une classe ; `class(Parente)` en hérite. `init` est appelée à la création
--- (`Classe(...)`), `Classe.super` est la classe parente, `objet:is(Classe)` teste l'appartenance.
---@param parente? table
---@return table
function class(parente) end

---@class PluginBase
PluginBase = {}
function PluginBase:onLoad() end
function PluginBase:onEnable() end
function PluginBase:onDisable() end
---@return string
function PluginBase:getName() end
---@return { getName: fun(): string, getVersion: fun(): string, getDescription: fun(): string, getAuthors: fun(): string[], getWebsite: fun(): string }
function PluginBase:getDescription() end
---@return { info: fun(self, texte: string), notice: fun(self, texte: string), debug: fun(self, texte: string), warning: fun(self, texte: string), error: fun(self, texte: string), critical: fun(self, texte: string) }
function PluginBase:getLogger() end
function PluginBase:getServer() end
---@return TaskScheduler
function PluginBase:getScheduler() end
---@return string
function PluginBase:getDataFolder() end
---@return { get: fun(self, cle: string, defaut?: any): any, getNested: fun(self, chemin: string, defaut?: any): any, exists: fun(self, cle: string): boolean, getAll: fun(self): table }
function PluginBase:getConfig() end
function PluginBase:reloadConfig() end
function PluginBase:saveDefaultConfig() end
---@param ecouteur? table
function PluginBase:registerEvents(ecouteur) end
--- L'objet du plugin.
---@return PluginBase
function PluginBase.getInstance() end

--- Classe de base des écouteurs : `local Accueil = class(Listener)`, puis des méthodes
--- `on…(event)`, et `registerEvents(Accueil(...), plugin)`.
---@class Listener
Listener = {}

---@class ArgSpec
local ArgSpec = {}
--- Rend l'argument facultatif.
---@return ArgSpec
function ArgSpec:optional() end

Arg = {}
---@param nom string
---@return ArgSpec
function Arg.string(nom) end
---@param nom string
---@return ArgSpec
function Arg.int(nom) end
---@param nom string
---@return ArgSpec
function Arg.float(nom) end
---@param nom string
---@return ArgSpec
function Arg.player(nom) end
---@param nom string
---@return ArgSpec
function Arg.text(nom) end
---@param nom string
---@return ArgSpec
function Arg.block(nom) end
---@param nom string
---@return ArgSpec
function Arg.item(nom) end
---@param nom string
---@return ArgSpec
function Arg.biome(nom) end
---@param nom string
---@param choix string[]
---@return ArgSpec
function Arg.enum(nom, choix) end

--- Classe de base des commandes : `local Soin = class(Command)`.
---@class Command
Command = {}
---@param nom string
---@param description? string
function Command:init(nom, description) end
---@param permission string
---@param defaut? "op"|"true"|"false"|"notop"
function Command:setPermission(permission, defaut) end
--- Une forme de la commande : ses arguments dans l'ordre.
---@param ... ArgSpec
function Command:addOverload(...) end
---@param sender Player|table le joueur, ou la console
---@param args table arguments par leur nom ; `args.raw` : les mots tapés
function Command:execute(sender, args) end
---@return string
function Command:getName() end
---@return string
function Command:getUsage() end
--- Inscrit une commande.
---@param commande Command
function PluginBase:registerCommand(commande) end

--- Crée un type d'argument : ce que le jeu propose, et la fonction qui transforme le mot tapé.
---@param definition { base?: string, choices?: string[], parse?: fun(mot: any, sender: any): any }
---@return fun(nom: string): ArgSpec
function Arg.type(definition) end

---@class ArgType
---@overload fun(nom: string): ArgSpec
local ArgType = {}
--- Remplace les choix du type dans toutes les commandes qui l'emploient.
---@param choix string[]
function ArgType:setChoices(choix) end
---@return string[]|nil
function ArgType:getChoices() end

-- ── Compléments (objets, inventaires, mondes, difficulté, commandes) ─────────────────────

--- Même objet : nom, variante, et selon les drapeaux l'usure et le reste (nom propre,
--- description, enchantements). La quantité n'est pas comparée.
---@param autre Item|string
---@param verifierUsure? boolean vrai par défaut
---@param verifierDonnees? boolean vrai par défaut
---@return boolean
function Item:equals(autre, verifierUsure, verifierDonnees) end
--- Même objet et même quantité.
---@param autre Item|string
---@return boolean
function Item:equalsExact(autre) end
--- Retire `n` objets de la pile (1 par défaut).
---@param n? integer
---@return Item
function Item:pop(n) end
---@return string
function Item:getTypeId() end
---@return string
function Item:getVanillaName() end
---@return integer toujours 64
function Item:getMaxStackSize() end
---@return boolean
function Item:hasCustomName() end
---@return Item
function Item:clearCustomName() end
---@return boolean
function Item:hasEnchantments() end
---@param nom string nom du jeu : "sharpness", "unbreaking"…
---@return boolean
function Item:hasEnchantment(nom) end
---@return Item
function Item:removeEnchantments() end
--- Incassable : l'objet ne s'use plus (outil, arme, armure, élytres, bouclier, trident).
---@return boolean
function Item:isUnbreakable() end
--- Rend l'objet incassable (`false` : de nouveau cassable). Aussi : option `unbreakable = true`
--- de `server.item`.
---@param oui? boolean vrai par défaut
---@return Item
function Item:setUnbreakable(oui) end

---@param case integer
---@return boolean
function Container:isSlotEmpty(case) end
---@return boolean
function Container:isEmpty() end
--- Première case vide, ou -1.
---@return integer
function Container:firstEmpty() end
--- Première case qui porte cet objet, ou -1 (`exact` : même quantité aussi).
---@param objet Item|string
---@param exact? boolean
---@return integer
function Container:first(objet, exact) end
--- Les cases qui portent cet objet : { [case] = Item }.
---@param objet Item|string
---@return table<integer, Item>
function Container:all(objet) end
--- Reste-t-il de la place pour cet objet ?
---@param objet Item|string
---@param quantite? integer
---@return boolean
function Container:canAddItem(objet, quantite) end
---@return integer 9
function PlayerInventory:getHotbarSize() end
---@param case integer 0 à 8
---@return Item
function PlayerInventory:getHotbarSlotItem(case) end

--- Inventaire de menu (`server.inventory`) : un faux coffre montré aux joueurs.
---@class Inventory
local Inventory = {}
--- Met un objet dans une case (quantité 1 par défaut).
---@param case integer
---@param objet string|nil nom de l'objet, nil pour vider
---@param quantite? integer
---@param options? { name?: string, lore?: string[] }
---@return Inventory
function Inventory:setItem(case, objet, quantite, options) end
---@param case integer
---@return Inventory
function Inventory:removeItem(case) end
---@return Inventory
function Inventory:clear() end
--- Appelée à chaque clic sur une case (`objet` vaut nil sur une case vide).
---@param fonction fun(joueur: Player, case: integer, objet: string?, quantite: integer)
---@return Inventory
function Inventory:onClick(fonction) end
--- Appelée à la fermeture ; `contenu[case]` vaut { name = …, count = … }.
---@param fonction fun(joueur: Player, contenu: table<integer, { name: string, count: integer }>)
---@return Inventory
function Inventory:onClose(fonction) end
---@return string
function Inventory:getTitle() end
---@return integer 27 ou 54
function Inventory:getSize() end
--- L'ouvre chez ce joueur (l'écran qu'il avait ouvert se ferme d'abord). Ouvert juste après
--- un clic du joueur sur un coffre, ce coffre s'anime chez les joueurs proches jusqu'à la
--- fermeture ; `bloc` désigne lui-même le coffre à animer, `false` : aucun.
---@param joueur Player|string
---@param bloc? Block|{ x: integer, y: integer, z: integer }|integer[]|false
function Inventory:open(joueur, bloc) end
--- L'inventaire ne servira plus : il se ferme partout et est oublié.
function Inventory:destroy() end
--- Crée un inventaire de menu. Verrouillé par défaut (votre `onClick` décide) ;
--- `{ free = true }` : les joueurs y prennent et y posent des objets.
---@param titre string
---@param taille? 27|54
---@param options? { free?: boolean }
---@return Inventory
function server.inventory(titre, taille, options) end

--- Ferme l'écran ouvert chez ce joueur.
function Player:closeInventory() end
--- Nom propre de l'objet tenu (vide s'il n'en a pas).
---@return string
function Player:getItemInHandName() end
--- Lignes de description de l'objet tenu.
---@return string[]
function Player:getItemInHandLore() end
---@param oui boolean
function Player:setOp(oui) end
--- Envoie le joueur dans un autre monde ouvert (à son point d'apparition).
---@param monde string
function Player:setWorld(monde) end

---@return Player[]
function World:getPlayers() end
--- Secondes de météo restantes.
---@return number
function World:getWeatherDuration() end
---@return "peaceful"|"easy"|"normal"|"hard"
function World:getDifficulty() end
---@return integer 0 (paisible) à 3 (difficile)
function World:getDifficultyLevel() end
--- Change la difficulté du serveur (une seule pour tous les mondes).
---@param difficulte "peaceful"|"easy"|"normal"|"hard"|integer
function World:setDifficulty(difficulte) end
--- Place une créature ou un PNJ dans ce monde (voir server.entities.spawn).
---@param nom string
---@param x number
---@param y number
---@param z number
function World:spawnEntity(nom, x, y, z) end
---@return "peaceful"|"easy"|"normal"|"hard"
function server.getDifficulty() end
---@return integer
function server.getDifficultyLevel() end
---@param difficulte "peaceful"|"easy"|"normal"|"hard"|integer
function server.setDifficulty(difficulte) end

---@return boolean
function Tile:isValid() end
--- Les autres données du bloc (texte d'un panneau, temps de cuisson d'un four…).
---@return table
function Tile:getAllData() end
--- Remet un contenu copié avec `tile:save()`.
---@param copie table
function Tile:load(copie) end

--- Familier : la créature suit ce joueur (nil : elle reprend sa vie).
---@param joueur Player?
function Creature:follow(joueur) end
--- Met ce joueur en selle (nil : le fait descendre).
---@param joueur Player?
function Creature:setRider(joueur) end

--- Description du formulaire au format du jeu.
---@return string
function Form:toJson() end

--- Mondes ouverts.
---@class Worlds
local Worlds = {}
--- Noms des mondes ouverts, le principal en premier.
---@return string[]
function Worlds.list() end
---@return string
function Worlds.default() end
---@param nom string
---@return boolean
function Worlds.isLoaded(nom) end
--- Ouvre `worlds/<nom>`, créé s'il n'existe pas.
---@param nom string
---@param type? "vanilla"|"flat"|"void"|"nether"|"end"|string
---@param graine? string
function Worlds.load(nom, type, graine) end
--- Enregistre et ferme un monde ; ses joueurs passent dans le monde principal.
---@param nom string
function Worlds.unload(nom) end
--- Copie un monde modèle vers un autre, fermé : ce qui s'y trouvait est remplacé (en
--- arrière-plan ; `server.worlds.load(cible)` attend la fin de la copie).
---@param source string
---@param cible string
function Worlds.copy(source, cible) end
--- Remet un monde à neuf depuis un modèle : fermé, recopié puis rouvert (arènes).
---@param nom string
---@param modele string
function Worlds.reset(nom, modele) end
---@type Worlds
server.worlds = Worlds

--- Bannissements par pseudo et par adresse IP.
---@class Bans
local Bans = {}
--- Bannit un pseudo (durée en secondes ; rien : définitif).
---@param pseudo string
---@param raison? string
---@param secondes? number
function Bans.add(pseudo, raison, secondes) end
---@param adresse string adresse IP, ou pseudo d'un joueur en ligne
---@param raison? string
---@param secondes? number
function Bans.addIp(adresse, raison, secondes) end
---@param pseudo string
function Bans.remove(pseudo) end
---@param ip string
function Bans.removeIp(ip) end
---@param pseudo string
---@return { target: string, reason: string, by: string, expires: number }?
function Bans.get(pseudo) end
---@param ip string
---@return { target: string, reason: string, by: string, expires: number }?
function Bans.getIp(ip) end
---@param pseudo string
---@return boolean
function Bans.isBanned(pseudo) end
---@param ip string
---@return boolean
function Bans.isIpBanned(ip) end
--- Tous les bannissements en cours.
---@return { target: string, ip: boolean, reason: string, by: string, expires: number }[]
function Bans.list() end
---@type Bans
server.bans = Bans

--- Un groupe de permissions (`permissions.yml`).
---@class PermissionGroup
---@field name string
---@field permissions table<string, boolean> permission → accordée (true) ou retirée (false)
---@field inherits string[] groupes dont il hérite
---@field members string[] pseudos des membres, en minuscules
---@field default boolean groupe de tous les joueurs

--- Groupes de permissions (modérateur, vip…). Les changements sont enregistrés dans
--- permissions.yml et visibles au tick suivant.
---@class Permissions
local Permissions = {}
---@return PermissionGroup[]
function Permissions.groups() end
---@param nom string
---@return PermissionGroup?
function Permissions.getGroup(nom) end
---@param nom string minuscules, chiffres, _ et -
function Permissions.createGroup(nom) end
---@param nom string
function Permissions.deleteGroup(nom) end
--- Accorde (true), retire (false) ou oublie (nil) une permission ; « a.b.* » et « * » sont des jokers.
---@param nom string
---@param permission string
---@param valeur boolean?
function Permissions.setGroupPermission(nom, permission, valeur) end
---@param nom string
---@param parent string
function Permissions.addInherit(nom, parent) end
---@param nom string
---@param parent string
function Permissions.removeInherit(nom, parent) end
--- Groupe de tous les joueurs (nil : aucun).
---@param nom string?
function Permissions.setDefaultGroup(nom) end
---@param nom string
---@param joueur Player|string
function Permissions.addMember(nom, joueur) end
---@param nom string
---@param joueur Player|string
function Permissions.removeMember(nom, joueur) end
--- Groupes d'un joueur, en jeu ou non (le groupe de tous en premier).
---@param joueur Player|string
---@return string[]
function Permissions.groupsOf(joueur) end
---@type Permissions
server.permissions = Permissions

--- Bannit le joueur (durée en secondes ; rien : définitif) ; il est expulsé aussitôt.
---@param raison? string
---@param secondes? number
function Player:ban(raison, secondes) end
--- Blesse le joueur comme un coup (armure, effets et écouteurs comptent).
---@param degats number
function Player:damage(degats) end
--- Donne un élan au joueur (blocs par tick ; vers le haut : y > 0).
---@param x number
---@param y number
---@param z number
function Player:setMotion(x, y, z) end
--- Le pousse dans le sens de son regard (force en blocs par tick, hauteur en plus).
---@param force number
---@param hauteur? number
function Player:launch(force, hauteur) end
--- Cache cet autre joueur à celui-ci.
---@param autre Player|string
function Player:hidePlayer(autre) end
---@param autre Player|string
function Player:showPlayer(autre) end
--- Ce joueur voit-il l'autre ?
---@param autre Player|string
---@return boolean
function Player:canSee(autre) end
--- Caché à tous les autres joueurs (il voit toujours les autres).
---@param oui boolean
function Player:setVanished(oui) end
---@return boolean
function Player:isVanished() end
--- Immobilise le joueur : son jeu ne le laisse plus avancer ni sauter (il tourne encore la tête),
--- sans icône ni effet visible. `false` le libère.
---@param oui boolean
function Player:setImmobile(oui) end
--- Immobilisé par `setImmobile(true)`.
---@return boolean
function Player:isImmobile() end
---@alias basalt.InputCategory "camera"|"movement"|"lateral_movement"|"sneak"|"jump"|"mount"|"dismount"|"move_forward"|"move_backward"|"move_left"|"move_right"
--- Bloque (`false`) ou rend (`true`) une commande de son jeu, comme `/inputpermission` :
--- `"camera"` l'empêche de tourner la tête. Ne survit ni à une déconnexion, ni à un transfert.
---@param commande basalt.InputCategory
---@param permise boolean
function Player:setInputPermission(commande, permise) end
--- Vrai si la commande n'est pas bloquée par `setInputPermission`.
---@param commande basalt.InputCategory
---@return boolean
function Player:hasInputPermission(commande) end
--- Couché comme à la nage, même hors de l'eau, vu par lui et par les autres (joueur à terre,
--- rampe), avec la zone de coups d'un nageur (0,6 de haut). `setSwimPose(false)` le relève.
--- Ne survit pas à une déconnexion.
---@param oui boolean
function Player:setSwimPose(oui) end
--- Envoie le joueur sur un autre serveur (ses données sont enregistrées avant).
---@param adresse string
---@param port? integer 19132 par défaut
function Player:transfer(adresse, port) end
--- Point d'apparition du monde (le bloc où l'on a les pieds).
---@return integer x, integer y, integer z
function World:getSpawn() end
--- Le fixe (enregistré avec le monde, comme /setworldspawn).
---@param x integer
---@param y integer
---@param z integer
function World:setSpawn(x, y, z) end
--- Particule pour tous les joueurs du monde à moins de 64 blocs.
---@param nom string
---@param x number
---@param y number
---@param z number
---@param options? ParticleOptions
function World:spawnParticle(nom, x, y, z, options) end

--- Change le comportement d'un bloc créé par ce plugin (mêmes réglages que dans create).
---@param nom string
---@param reglages table
function BlockModifier.setBehaviour(nom, reglages) end
--- Lance une commande comme depuis la console : `server.dispatchCommand("give Steve diamond 3")`.
---@param ligne string
function server.dispatchCommand(ligne) end
--- Envoie un message aux autres plugins (événement PluginMessage au tick suivant).
---@param canal string
---@param donnees string
function server.sendPluginMessage(canal, donnees) end
--- Événement lancé par un plugin (server.callEvent). Ses champs se lisent avec get<Champ>,
--- is<Champ>, et se changent avec set<Champ> : `event:getPrice()`, `event:setPrice(60)`.
---@class CustomEvent: Event
---@field [string] fun(self: CustomEvent, valeur?: any): any
local CustomEvent = {}
--- Valeur d'un champ (un joueur revient en objet Player).
---@param champ string
---@return any
function CustomEvent:get(champ) end
--- Change un champ (interdit à un écouteur MONITOR).
---@param champ string
---@param valeur any
function CustomEvent:set(champ, valeur) end
--- Nom du plugin qui a lancé l'événement.
---@return string
function CustomEvent:getSender() end
--- Tous les champs.
---@return table<string, any>
function CustomEvent:getFields() end
--- Lance un événement de plugin (nom en « …Event ») : ses écouteurs, dans tous les plugins,
--- sont appelés tout de suite par priorité. Rend l'événement tel qu'ils l'ont laissé.
--- `local ev = server.callEvent("ShopBuyEvent", { player = joueur, price = 50 }, true)`
---@param nom string
---@param champs? table<string, any>
---@param annulable? boolean
---@return CustomEvent
function server.callEvent(nom, champs, annulable) end
---@return { getCommand: fun(self, nom: string): Command? }
function server.getCommandMap() end
---@return { getPlugin: fun(self, nom: string): table? }
function server.getPluginManager() end
---@return string?
function Command:getPermission() end
---@param texte string
function Command:setDescription(texte) end
---@return boolean toujours vrai
function PluginBase:isEnabled() end
