# Changelog

All notable changes to Carve are listed here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.0] - 2026-12-31

### Breaking: health and damage are in hearts

**Halve the health and damage numbers in your scripts.** Carve counted a full
health bar as 20. It is now 10, one per heart, like in Skript, so Skript
scripts do what they say.

| Before | Now |
|---|---|
| `set health of player to 20` | `set health of player to 10` |
| `damage player by 4` | `damage player by 2` |
| `if damage > 6:` | `if damage > 3:` |

This covers health, max health, `heal ... by`, `damage ... by`, `damage`,
`final damage` and `last damage`, for players and mobs, when read and when
changed. `damage player by 2 hearts` still takes two hearts. A health number
stored in a variable by an older version is still the old number.

Not changed: `heal amount`, attributes, the `attack damage` and `max health` of
custom items, vehicle damage and the `player_health` placeholder.

### Added

- `unequip`, `eject passengers of` any entity, `ride a saddled pig`,
  `unzombify ... in <time>`, and `tame` for horses, llamas and parrots.
- Sounds with a category, a seed, several at once, or following an entity.
- `shoot` without `from`, with a direction, and with the shooter as owner.
- Types in event headers (`on dispense of a diamond`, `on player leash of a
  sheep`), Skript's `-ing` wordings, `on player turning around`, `at <time> in
  world "..."`, and `event-projectile` and `victim` in `on projectile hit`.
- `has an icon`, `has particles` and `is infinite` for any potion effect value;
  redstone power from neighbour blocks; `is lootable` for mobs; charged withers.
- For any entity: last attacker, last damage cause, time lived, max freeze time,
  passengers and potion effects you can change, `persistent data` saved with the
  entity, `metadata` (blocks too), and `entity`, `world` and `offline player from
  uuid`. Loot contexts can hold mobs.
- `loot table of` and `loot table seed of` a block, to read, set and remove.
- Item properties on any item: in a variable, an inventory slot, worn or held.
  Item flags, item model, max durability, rarity, colour, tooltip, potion
  effects, head owner and texture, and custom model data with its floats,
  flags, strings and colours. `make <item> [un]breakable`, `breakable <item>`.
- Villager level, experience and profession, spawner type, head owner and
  texture of placed heads, and single lines of a sign (front or back) can be
  set. `colour of` works on dyed blocks, sheep, shulkers and text displays.
- `armour of` and `helmet of` work on mobs too. `drops of` takes several
  blocks, and there is `<block>'s drops`. `saddle of` and `body armour of` mobs.
- `player's chunk`, `chunks of` several places, `loaded chunks of <world>`,
  `all blocks`, `items of type sword`, `x's red value`.
- `whether` takes every condition. So does `where [...]`.
- `sort {x::*} by <expression>`. `input index`, `string input`, and `set {a::*} to keyed {b::*} transformed
  using [...]`, which keeps the indices. `players within {list::*}` and the
  other types.
- `hatching number` and `hatching entity type` can be set in `on egg throw`.
  Skript's names for furnace items (`smelted item`, `smelting item`,
  `burned fuel`), `block yield` and `hostname` work in their events.
- Drops of a block, scoreboard tags, display width and height, charged creepers,
  sleeping and waking players, chat completions, held input keys, breeding parents,
  the thrown egg, the unleash reason, the sent command list and `on player pick item`.
- Block entity data: `banner patterns of` placed banners (also `1st banner
  pattern of`), `command block command of`, `target flower of` a beehive,
  `stored entity count of` it and `buried item of` suspicious sand and gravel.
- Item colour, item rarity, banner patterns and fire resistance on item
  values and `player's tool`.
- `text of` a text display, `<type>s within` a list and
  `transformed using [..]` with `input`.
- Config nodes over `config.sk`: `the skript config`, `node "x" of`,
  `nodes of`, `name of` and `text`/`number`/`integer`/`boolean value of`.
- Equippable component values: slot, sounds, model, camera overlay, allowed
  entities and the five flags, readable and settable on item values and
  `player's tool`; `a blank equippable component`, `item component copy`.
- Damage sources: `damage source` in `on damage`, `a custom damage source`,
  its type, causing and direct entity, locations and food exhaustion, `scales
  with difficulty`, `was indirectly caused`, and `damage x by n using y`.
- Other plugins (docs: Other plugins). `send plugin message` and
  `reply of plugin` for any of them; PumpkinPIE placeholders both ways;
  PumboPerms `player's group`, `is in group` and prefixes
  (`prefixes:` in config.sk); SimpleHolograms holograms; PumpkinSkins
  skins; PumboAuth `is logged in`. `plugin "x" is loaded` works like
  `is enabled`.
- More of the lines public Skript scripts use: `format slot` buttons in an
  open chest; several variables in one `set`, `add` or `remove`; effects on a
  list of players or arguments; `wait for`, `send message`, `radians`,
  potions `without particles`, items removed from a variable's player,
  `is in {list::*}`, `enough space for`, and more trigger lines
  (`on player eat`, `every ... in "world"`, `at ... in real time`).
- Blocks as values: `set {_b} to block at x` (and `event-block` stored in a
  variable or passed to a `: block` parameter) keeps the place and reads as the
  block there now. In messages a block is its type, not its coordinates; use
  `location of` for those.
- Player prefix and suffix: `set player's prefix to "..."`, `suffix`, `reset`
  and `delete`, saved in `carve.redb`, shown in chat. `player's prefix` no longer
  loads with a warning.
- `event-inventory` for chests, barrels, shulker boxes, hoppers, furnaces,
  ender chests, the player inventory and other windows Carve did not open, with
  its name, type, holder and slots. `clicked inventory` is now the player's
  inventory for a click below a menu (it was `<none>`).
- `use player UUIDs in variable names` in `config.sk` (off by default), and
  `/carve uuids [confirm]` to move variables saved under player names, after a
  backup of `carve.redb`.
- `/carve reload` adds new commands at once, with aliases, permissions and tab
  completion. Events and conditions a script uses for the first time also work
  without a restart (`on move`, `on jump`, `player is pressing ...` and others).
- Conditions: `if all:` and `if any:` with `then:`, one condition for several
  values (`has permission "a" or "b"`, `{_a} and {_b} is set`), `exists`,
  `true` and `false`, `is a offline player`, `time is night`, and any condition
  as its own section.
- Expressions: `^`, `~`, `otherwise`, `modulo`, `parsed as` offline player, item
  type and timespan, short time spans (`5s`), `block 2 blocks below`,
  `number arg`, `arg-text`, `args-1`, `x-coord`, `lowercase {_x}`.
- Commands: plural arguments (`<items>`, `<numbers>`), named arguments
  (`<name: text>` is also `{_name}`) and an optional argument before a required
  one.
- `for {_x} in {list::*}:`, with `{_key}, {_value}` too.
- Functions may give their return type with `->` or `returns`; `variables:`
  names may leave out the braces.
- Events: `on skript start`, `on enable`, `on inventory-click`, `holding` in
  click events, an item after drop, pick up, consume and craft events, and
  kinds like `any trapdoor`, `sign` or `ore`.
- Skript item wordings: `x of y` counts, `random item out of a, b and c`,
  `any pickaxe`, `water bottle`, `book and quill`, `unbreakable x`,
  `player's helmet` and `item in player's off hand`, and changes to the name,
  lore, custom model data, damage and enchantments of an item in a variable,
  slot or GUI.
- Skript effect wordings: `send "a" and "b" to x`, `send to x "text"`,
  `play sound` with its parts in any order, titles and action bars in any
  order, `set tab header of player to "a" and "b"`, `damage x by 2 hearts`,
  `replace all "a" and "b" in x with "c"`, `set loop-block to`,
  `teleport x to player`, `set maximum health of x`, `metadata` with or without
  `value` or `tag`, particle `delta`, `purple dust` and `to all players`.
- World wordings: `block 1 below player`, `location 2 above player`,
  `location at (0, 64, 0) "world"`, `~` and `offset by`, `x-coord of` (get and
  change), `player's yaw`, and the name of a player's or a GUI's inventory.
- `custom model data of` any item, lore lines from variables and functions,
  `custom nbt of`, `displayname`, `complete command`, `break event-block`,
  `delete all dropped items` and `set the spawn point of world`.
- `config.sk` settings `send errors to ops` (on by default: players with
  `carve:admin` get script errors in chat), `number accuracy` and `date format`
  (page: `admin`).
- Rechecked on Pumpkin 0.3.1 (page: `syntax/pumpkin-031`): `on stop using
  item`, `on stonecutting` and `on unknown command`; handedness, item pickup,
  `update block`, PvP, ringing bells, game effects with data, rotating
  quaternions and displays, scoreboard tags, furnace slots, interaction
  entities, item display transforms, setting beacon effects and the hotbar
  slot, `facing` of mobs and blocks, `affected entities`, and potion effects,
  poison and last damage for mobs.
- Command block mode, container lids, beehive storage, furnace times,
  humidity, loot generation, repair and fire resistance, books for other
  players, firework effects, item despawning, axolotls playing dead, game and
  entity effects, poison on mobs, custom tags, `run function` by name,
  display rotation (page: `syntax/blocks-items-effects`).
- Locations with yaw and pitch, former and future block state, moved piston
  blocks, initiator inventory, last attacked or clicked date, first and last
  login, leash holder, hiding players from the server list count, making a
  thrown egg hatch or not.
- Events `on enderman enrage`, `on player trade`, `on player deep sleep`,
  `on block physics`, and tab completion filtering modes.
- Effect commands: `!<effect>` in chat runs one line, off by default
  (`config.sk`, page: `admin`).
- Remove, add or delete some enchantments, set one enchantment level, and
  `supported` / `preferred enchantments of` an item (page: `syntax/item-meta`).
- `player's head`, `player's feet` and the `eye` / `head` / `feet location of`
  an entity (page: `syntax/expr-player-state`). `player's head` alone is now a
  place; it is still the item in `give`, `set slot` and with `named`/`with`.
  `player's skull` is always the item.
- `safe location at` a place and `teleport player safely to` it.
- `/carve reload`, `enable`, `disable`, `info` and `errors` complete script
  names. Scripts in subfolders load.
- GUIs with the syntax of skript-gui: `create a gui ...`, `make gui slot "a"
  with stone:` with click code, layouts, pages, `run on gui open/close` (page:
  `syntax/gui`). New example: `gui-shop`.
- Dialogs work for Bedrock players: each is shown as the nearest form. New
  conditions `player is on bedrock` and `player is a bedrock player`.
- PVault as the economy: `economy: carve | pvault | auto` in
  `config.sk` (page: `syntax/economy`).
- `player has [at least] 50 money`.

### Changed

- `player's head` alone is the place of the head, not the item. Use `player's
  skull` for the item. In `give`, `set slot` and with `named` it is still the item.
- `break block` drops items, like in Skript, and takes `naturally` and
  `using <tool>`. Use `set block at x to air` to remove a block without drops.

### Fixed

- The server no longer hangs when a script removes, deletes or kills an entity
  that has a passenger.
- An empty `if` directly followed by `else` no longer stops the script.
- `set chat format to` reached nobody when the chat came from a Java player
  (Pumpkin gives no recipient list, which means everyone).
- `isn't`, `aren't` and `are` work in comparisons.
- A default before a parameter without one no longer stops a function from loading.
- `a if <condition>, else b`, `1 of {_item}`, `loop entities`, `loop player's inventory`, `number of players in {_world}` and the old name `zombie pigman` load.
- `random element of`, `first element of`, `element N of`, `size of` and `join`
  take any list, such as `all players in radius 5 around event-location`.
- A list variable set from an entity or player list keeps one item per entity
  (it kept the whole list as one item).
- `all online players`, `online players` and `all players` work everywhere a
  list works.
- `set target of all wolves to player` (and other changes to a list of
  entities) changes every entity in the list.
- `make player say` shows as normal chat instead of a `say` message.
- `running minecraft` asks the server for its version.
- Changed `barter drops` now change what the piglin throws.
- A broken `if` or an unknown section gives one error, not a second one for
  its `else`.
- `set {_i}'s name to "x"` renames an item kept in a variable (it did nothing).
- `send` and `action bar` accept a list of players.
- An item read from an inventory slot keeps its name, lore and enchantments.
- `set {_x} to string tag "a" of nbt of player's tool` (and the other typed
  tags) loads.
- `is valid` is false for a mob that died or was removed.

## [0.4.2] - 2026-12-28

### Added

- Addons: other Pumpkin plugins can add effects, expressions, conditions and
  events to scripts (page: `addons`, Rust crate `crates/carve-addon`, example
  `examples/addon-hello`). `/carve addons` lists them. An addon's expression
  and condition handlers must not fire events; `carve_addon::later` runs such
  work right after.
- Jukeboxes: `play music disc "cat" at {_loc}`, `insert music disc pigstep into
  {_block}`, `eject disc from {_block}`, `disc in {_block}` and `jukebox at
  {_loc} is playing` (page: `syntax/jukebox`).
- `fall distance` of mobs can be read and set, not only of players.
- `on projectile hit` also runs when a wind charge hits an entity.
- Server links (`add server link "Discord" to "https://..."`), `transfer player
  to "host"`, `on player transfer`, and cookies (page: `syntax/server-links`).
- Locator bar waypoints: `show waypoint "home" at {_loc} to player` (page:
  `syntax/locator-bar`). New example: `waypoints`.
- Mannequins with skin, description and pose (page: `syntax/mannequins`).
- `head of player`, `<head:Notch>` in any text and `<sprite:block/stone>` in
  chat and the action bar.
- `set server tick rate to 40`, `server tick rate`, `freeze server` and
  `server is frozen`.
- Dialogs for Java Edition players (page: `syntax/dialogs`): `open dialog
  titled "x" to player:` with texts, items, text, number, checkbox and choice
  inputs, buttons with code and link buttons; `close dialog of player`,
  `on dialog click` and `dialog answer "key"`. A click only counts once, for the
  player the dialog was opened for. New example: `dialog`.
- Custom items: `custom item "id":` blocks with look, stats, food, armor, tool
  and their own events; `custom item "id"` as an item value, `custom item id
  of`, `all custom items` and `refresh custom items of player` (page:
  `syntax/custom-items`; example: `custom-items.carve`).
- `on left click on <entity>` and `on click on <entity>`. `cancel event` stops
  the hit.
- `walk speed`, `fly speed` and `flight mode` of a player.
- `no damage ticks` and `no damage time`.
- `hotbar button` in `on inventory click`.
- Entity values: `age of`, `entity size` of slimes, `owner`/`tamer`,
  `make <creeper> charged`, `pickup delay` and `item inside` of dropped items.
- Display values after spawning: billboard, view range, shadow, glow color,
  brightness, translation, interpolation and teleport duration.
- `on tree grow`, `on creeper power`, `on aoe cloud effect`,
  `on bell resonate`, `exploded blocks` and `event-side` on sign changes.
- `seed of` a world, slime chunk checks, block `hardness`, `break speed`,
  `permissions of` a player.
- Particles now carry their data: dust color and size, block, item and color.
  SkBee's `draw 5 of dust using dustOption(red, 1)` wording works.
- Item tooltips and item flags: `with[out] tooltip`, `with item flags ...`,
  `hide tooltip of {_item}`.
- Tab completion for script commands: a `suggestions:` section and
  `on tab complete of "/name"` now work.

### Changed

- In `on damage` and `on death`, the attacker of a projectile hit is now who
  shot it, like Skript. Before, it was the arrow or other projectile.

### Fixed

- Entity types `frostbite` and `ice_ball`, the newest calcite, snow brick and
  packed ice blocks and items, `music disc flurry` and 59 new sounds now load.
- `music disc 5`, `music disc 11`, `music disc 13`, `disc fragment 5`, `name
  tag`, `splash potion`, `lingering potion`, `ender chest` and `player head`
  can be written as items.
- `on rightclick on a chicken` (and a cod, a minecart, a boat and other names
  that are also items) is now a click on the entity. It never ran before.
- `all endermen` loads.
- `damage <mob> by <number>` did nothing. It now hurts the mob.
- Block states of the jukebox match Minecraft 26.4.

## [0.4.1] - 2026-12-28

### Fixed

- Right clicking an entity (`on rightclick on a creature`, `on rightclick on a
  villager`) did nothing for players on Minecraft 26.1 or newer.
- One right click on an entity no longer runs the event a second time for the
  off hand.

## [0.4.0] - 2026-12-27

### Added

- A new `scripts` folder starts with example scripts. Their names begin with
  `-`, so they are off until you run `/carve enable <name>`. Existing folders
  are left alone.
- Scripts can end in `.sk` as well as `.carve`. If both `x.carve` and `x.sk`
  exist, a plain `x` in `/carve` commands means `x.carve`.
- `teleport cause` in `on teleport`: `command`, `plugin`, `ender pearl`,
  `nether portal` and the other causes Pumpkin reports.
- A built-in economy (page: `syntax/economy`), so Vault-style money scripts run
  without another plugin: `player's balance`, `balance of player`,
  `player's money`, `set`/`add`/`remove`/`subtract`/`reset` on them, and
  comparisons like `player's balance is greater than 100`. Balances are kept by
  UUID in the new `balances` table of `carve.redb`, so offline players
  (`<offline player>` arguments, `loop-offline player`) have one too. They are
  saved with the variables (5 seconds after a change, and on reload and stop).
  A balance stays between 0 and 10^15; at most 100,000 players have one.

### Fixed

- `on pick up` has `event-item` and can be cancelled on this server version
  (the docs said otherwise).
- `is sleeping` could be false while the player was in a bed.
- `on rightclick on <entity>` never ran with a 26.x client. It does now.
- `player is blocking` was always false. `is climbing` was a guess from the
  block at the feet; it now asks the server.
- `log "x"` wrote nothing on a real server. It now goes to the server log, and
  `log "x" to file "y"` to `plugins/data/carve/logs/y`.

### Changed

- `loop all offline players` covers everyone who joined since Carve was
  installed, not only the players seen since the scripts loaded. Carve now
  saves each player's last name with their UUID in `carve.redb` on every join
  and reads the list back at load. An `<offline player>` name that joined
  before gets that player's saved UUID.

### Changed (breaking)

- Carve 0.4.0 requires Pumpkin 0.3.1 (`0.3.1+26.4.1-26.70`, Minecraft 26.4.1,
  protocol 779) and plugin API 0.2.1. Pumpkin 0.3.0 removed the v0.1 plugin
  API, so this build no longer loads on Pumpkin 0.2.2; the 0.3.x releases stay the line for
  Pumpkin 0.2.2.
- The plugin is built for `wasm32-wasip3` (`cargo build -p carve-wasm --release
  --target wasm32-wasip3`), because Pumpkin 0.3.x only offers WASI p3 to plugins.
- Carve vendors Pumpkin's plugin SDK (`crates/pumpkin-plugin-api`, from the
  0.3.1 tag) with the host calls bound synchronously and event handlers as
  plain functions, so the script engine stays synchronous. The plugin's own
  entry points (load, commands, events, tasks) stay async, which lets the
  server call back into Carve while a host call is running. Host calls that
  make the server fire events (spawns, teleports, kicks, bans, op, effects,
  explosions, opening windows) are queued while a script runs and made, one
  after another, when it has finished; a script's next line sees the result.
  A queue of more than 1,000 such calls in one run is cut off, and an event
  handler that starts the same event again stops after 12 levels.
- `give` and `stop sound` use the same host calls as before. Entity lookups
  (`entity by id`, entities near a point, `entity with uuid`) use the new
  direct lookups and area search. Tags, `score of` and `close inventory` use
  the server's own registry, scoreboard and window call, which API v0.1 lacked.
- The `on command` event listens to the player command preprocess event (the
  command a player typed); the `send command list` event now gets the list of
  commands the server sent (its text is the commands joined by spaces) and
  can't be cancelled.
- `/carve info` shows `API: v0.2.1`.
- Deleting a player's board gives them the server scoreboard again. Before,
  server team changes no longer reached a player who had had a board.
- Pumpkin 0.3.x shows a server objective to clients only while it is in a
  display slot, as vanilla does.
- Pumpkin 0.3.1 asks for plugin permissions per plugin file: allow
  `fs.read.data` and `fs.write.data`, or pre-approve them in
  `[plugins.overrides.carve]` (see Getting started).

### Not built yet (API v0.2 offers these)

- Tab completion for script commands, listing permissions, and the
  player-transfer event are not used yet.

### Known limits

- Players who joined only while Carve 0.3.3 or older ran have no saved name
  yet: they are in `loop all offline players` again after their next join.
  Players who never joined while Carve was installed are not in it (the plugin
  API has no list of past players). The loop knows at most 10,000 players.
- Other plugins can't read or change Carve balances (there is no Vault API on Pumpkin).

## [0.3.3] - 2026-11-16

### Added

- Core Skript syntax that popular public scripts use (page: `syntax/popular-syntax`):
  - Command arguments: `<offline player>`, `<boolean>`, `<integer>` (refuses `2.5`),
    `<world>`, `<item>`, `<timespan>`, defaults like `<number=5>` and
    `[<player=%player%>]`, `arg 1` and `argument 1`, `command //name`, and the
    `permission message:` entry.
  - Effects: `message "x" [to ...]`, `send/message ... to all players`,
    `player command "x"`, `execute player command "x"`, `console command "x"`,
    `make player run command "x"`, `command "x" by console`, `clear {list::*}`,
    `teleport player at <location>`, `delete player's held item`,
    `set 1st line of (player's held item)'s lore to "x"`,
    `remove all <item> from the player`, `reload skript "name"`,
    `exit trigger`, `exit N sections`, `exit N loops`,
    `set slots 0, 1 and 2 of {_gui} to ...` and `set slot (integers between 0 and 8) of ...`.
  - Items: `of <enchantment> [level]`, `with all flags hidden`, `with lore` on a
    loop value, and the names `dirt block`, `endstone`, `wheat seed`,
    `bottle o' enchanting`, `redstone dust`, `gold <tool>`, `player's head`, `grass`, `bed`.
  - Conditions: `{x} was less than a minute ago`, `difference between a and b is less than 20 seconds`,
    `player doesn't have permission "x"`, `a and b are set`, `arg-1 not set`,
    `{list::*} do not contain x`, `x contains "a" or "b"`, `loop-value is a location`,
    `player is holding anything`, `world is "world"`, `victim is not a or b or c`,
    `{x} mod 3 = 0`, and a section header that is only a condition works like `if`.
  - Expressions: `random integer from 1 to 10`, `rounded x`, `player's x-coordinate`,
    `"world"'s time`, `loop-entity's type`, `name of current inventory of player`,
    `event-player`, `loop-block`/`loop-item`/`loop-offline player` and the other typed loop values.
  - Loops: `loop all offline players`, `loop all entities in player's world` (and
    `in world "x"`), `amount of entities in radius 5 of player`.
  - Events: `on damage of a or b`, `on rightclick on a or b or a bed`,
    `on walking on <block or list>`, `on food bar change`; `on tab complete of "/cmd"`
    loads with a warning and never runs.
  - `draw 100 cloud at ... with offset vector(...) with extra 0`.

- Events without a player: `event-world` and `world is "x"` in `on explode`,
  `on redstone change`, `on spawn` and the like, `event-block's world`,
  `the entity` / `creature` and `the entity's vehicle` in `on spawn`,
  `on rightclick on a creature` / `on a zombie or a villager` (new
  `entity click` event), `event-block's type`, and `set Nth line of the item's
  lore` in `on drop` (read with a warning; Pumpkin gives no item to change).

### Changed

- `console` works inside functions.
- `name of <player>` gives the name of an offline player too.
- The host trait has `offline_player`, `offline_players` and `clear_held_item`
  (all have defaults). `CommandOutcome::NoPermission` carries the
  `permission message:` text.

## [0.3.2] - 2026-11-15

### Added

- Syntax from real Skript servers: `play sound ... at <location> to all players`
  (also Bukkit sound names like `ENTITY_TNT_PRIMED`), `on place of <block>`,
  `event-block's location`, `damage cause is a or b or primed tnt`, `is greater
  than` and the other comparison words, `subtract`, `make console execute`,
  `set message to`, `set chat format to`, `replace all x in message with y`,
  `formatted`, `idle time of`, `player's offhand tool`, `x meters in front of`,
  `shoot <kind> from <entity>`, `last shot <kind>`, `push x in direction of y`,
  `set size of world border of <player>`, `force teleport`, `hunger meter`,
  `remove <effect> from <player>`, `random element out of a and b`,
  `set bossbar progress of <id> to`, `a`/`an` before an item, item kinds like
  `sword` and `armor`, colored item names like `light blue wool`, and
  `location(x, y, z, world, yaw, pitch)`.
- `on <event> with priority <p>` on every event.
- Lines that need another plugin or something Pumpkin can't do now load with a
  load-time warning instead of an error: `region at`, `player's prefix`,
  `explosive yield`, `on tab complete` and a command's `suggestions:`.
- An empty section (only a comment) is a warning, not an error.

### Changed

- Indentation works like Skript: each trigger, command or function can use its
  own width or tabs. Before, the first indented line set one step for the whole
  file, so a file mixing 2- and 4-space blocks failed to load.
- `/carve reload` and `/carve errors` print every error, not the first ten.
- A call of a function that does not exist now says `unknown function 'name'`.
- `on break of <block>:` (also `on break of stone or oak log:`) runs only for those blocks.
  `event-block` is now the broken block in every `on break`.
- Source files, tests and docs pages are named by topic. Old docs page URLs redirect to the new ones.

## [0.3.1] - 2026-11-15

### Fixed

- Scripts could freeze or crash the server. They are now stopped with an error
  that names the script and line (see "Limits that keep the server safe" in
  `docs/limits.md`):
  - A command that ran itself (`make player execute command "/same"`, or
    `execute console command` of a Carve command) nested until the plugin's
    stack ran out. Queued commands now nest 6 levels deep at most, a run may
    queue 256, and the events a run starts are capped at 64.
  - Text that doubled in a loop (`set {_t} to "%{_t}%%{_t}%"`) ran the server
    out of memory. Text built by interpolation, `replace`, `join` and
    `repeated` is limited to 1 MiB.
  - A regex over a long text (`"a" repeated 1000000 times matches "(a|aa)*b"`)
    overflowed the stack. Repeated groups are limited to 300 rounds, patterns
    to 2,000 characters.
  - Huge lists (`numbers from 1 to 1000000` with `join`, `sorted` or
    `shuffled`) held the server for seconds. Lists now take part of the
    instruction budget by size.
  - Loops that spawn entities, create explosions or run commands used 100,000
    instructions of real server work. Those effects now cost more of the
    budget, and a run slice that spends more than 200 ms in them stops.
  - A run that waits can no longer be started without limit: 5,000 waiting
    runs per script file, 20,000 in all, and a wait is at most a year.
  - Brackets, `-` signs or calls nested thousands deep, very long lines and
    sections nested hundreds deep overflowed the stack while the script
    loaded. They are refused with a load error.

## [0.3.0] - 2026-11-15

### Changed (infrastructure)

- Actions that ran vanilla commands as the console now use the plugin API, so
  ops no longer see `[Server: Played sound ...]` in chat and the console log has
  no command echo: `play sound`, `stop sound`, `kick`, `ban` (also `ban ... for
  <time>`, offline names the server already knows), `unban`, `op`, `deop`,
  `give` (with names, lore and enchantments, so colour codes are no longer
  left in item names), experience, `make ... ride`, `dismount`, `clear title`,
  `poison`, `cure`, `launch a firework` and the scoreboard and team effects.
  An action that can't be done (unknown sound, player not online, item that
  doesn't exist) logs a warning with the script file and line. Console
  commands remain where the plugin API v0.1 has no call (swing, the recipe
  book, `stop`, difficulty, weather length, entity NBT such as `baby` and
  `leash`, `drop`, `place tree`, `set spawn`); each has a comment saying which.
- Carve keeps variables, bounds and the players that joined before in one file,
  `carve.redb` (a redb database), instead of `variables.json`, `bounds.json`
  and `first_join.txt`. Only changed keys are written, in one transaction per
  write, and also on `/carve reload` and when the server stops. On the first
  start with the new file, the old files are imported and renamed to `.old`.
  See [variables](docs/variables.md#saving).

### Added (new events and event values)

- New events: `on jump`, `on player chunk enter`, `on step on <block>`,
  `on pressure plate`, `on experience spawn`, `on armor change`, `on spectate`,
  `on world border bounds change`, `on world border center change`,
  `on unload`, `on server stop`, `on entity break door`, and (not yet verified
  in-game) `on player pickup arrow`, `on riptide` and `on projectile collide`.
  See [the step and jump events page](docs/syntax/events-step-jump.md).
- Event values: `event-location` for leaves decay, lightning, pistons, portal
  create and redstone; `event-entity` for leash, unleash, love mode, combust and
  bucket catch; `event-items` for block drop and piglin barter; `event-item`
  and `past event-item` for tool change; `player` for bell ring.
- `set event-boolean to false` in `on can build check`.
- `on spawn change` also runs for player spawn points; `on shoot` also runs for
  players' arrows; `on zombie break door` only runs for zombies.

### Added (more effects, conditions and expressions)

- Entity effects: flight, fake blocks, interaction and text display flags, sound
  categories, shearing, taming, timed bans, riding any entity, swing and equip,
  goat horns, handedness, silence, scream, trees, zombify, allay clone, script
  switching, reset, remove all, vector rotation, world calls.
- Conditions (adult, baby, charged, climbing, conditional, holding,
  pressing key, plugin, feature, version and more) and game-data tables for
  edible, fuel, fire resistant and flammable.
- Block state and lists: honey level, brushing stage, block age, element ranges, dequeue,
  banner pattern items, persistent data keys.
- Parsing and loot: `parsed as` integer, boolean and player, human-readable timespans,
  loot values, item components, server max stack size.
- Protocol and rotation: portal cooldown, protocol version, vehicle, villager, whitelist,
  rotation maths, block entity reads.
- Functions and aliases: variadic `min`/`max`, round places, `world()` and `entity()` calls,
  `axisAngle`, `for each`, alias patterns, team death message visibility,
  server icon, auto reload for scripts with an auto reload line.
- New in-game areas for these topics; the parity checklist now counts
  about 70% of core Skript (about 90% of what Pumpkin allows).

### Fixed

- A `N times` read only applies where a list can start.

### Fixed

- Several events were marked blocked in the parity checklist for reasons that
  turned out to be wrong; each was re-checked against the plugin API.

## [0.2.0] - 2026-11-15

### Changed

- Faster: `add x to {list::*}` no longer slows down as the list grows (10,000
  adds went from 4.7 s to 4 ms), function calls are about 30% cheaper, and
  comparing a loop value with a number takes a fast path. In a side-by-side
  benchmark against Skript on Paper (100,000 runs of each case), Carve is
  faster on all seven cases, from about 1.3x (text) to 7x (global variables).
- Loading works like Skript: a broken line is reported and skipped, a broken
  `if`/`loop`/`while` skips its block, a broken trigger header skips that
  trigger, and the rest of the file loads. `/carve reload` replaces the old
  version with the new one, errors and all (it no longer keeps the old
  version). Calls to a function that failed to load are errors at the call.
- Load and reload messages follow Skript: `Reloading x...`, errors as
  `Line 9: (x.carve)` / message / `Line: ...`, then `Successfully reloaded x.`
  or `Encountered 1 error while reloading x!`, with the time. Unknown names
  give `Can't find the script 'x'.` and match in any case. Server start logs
  `Loaded N scripts with a total of M structures in S seconds`.

### Added (Skript parity)

- `on damage` runs for mobs too, with `on damage of <type>` filters.
  `victim` and `attacker` can be any entity (`attacker is a zombie`,
  `type of attacker`). `set damage to`, `add/remove ... damage` and
  `set death message to` change the hit and the death message on the server.
  `on death` has an `attacker`: the last hit within 5 seconds. Hits of
  fireballs, thorns, tridents and wither skulls now run `on damage`.
- About 120 more events: inventories, items, blocks, movement, vehicles,
  portals, pistons, weather, worlds, chunks, server list ping, `at 18:00`
  triggers and more, each wired to Pumpkin where its API fires them.
- Time: dates, `now`, time spans with math, `time since`, `ago`/`later`, and
  `wait` with any span.
- Text and lists: case, substrings, join/split, hashes, sorted/reversed/
  shuffled lists, `where` filters, sum/min/max, list functions.
- World: blocks, entities (spawn, kill, push, nearest), particles, potion
  effects, explosions, lightning, weather, time, game rules, difficulty,
  world borders, worlds and chunks.
- Players: game modes, op/kick/ban, tab list names, XP and levels, health
  and food, flight, visibility, titles, boss bars, scoreboards, chest menus,
  slots, item names, lore and enchantments.
- Many more conditions and expressions, built-in math and text functions,
  `filter` and spawn sections, variables defaults, aliases, inline `if`,
  `parse if` and local functions.
- Types: named-value types, colors, vectors, quaternions, time periods,
  chunks, queues and world borders.
- SkBee-style syntax: bounds with enter/exit events, text components, NBT,
  particles and display entities, recipes, advancements, statistics,
  scoreboard teams, ray traces, Minecraft tags and utilities.
- Placeholders for other plugins.
- About 200 more entries: command `cooldown:`, `damage was caused
  by`, `blocks in radius`, book pages, tamed and saddled checks, `all
  operators` and more. 645 core Skript entries now fully work and 223 work
  with a noted limit, all checked on a real server (1035 in-game checks).
- Every registry event, effect and condition now has a description in the
  generated syntax reference.

### Added (v2)

- Loops: `loop N times`, `loop {list::*}`, `loop all players`, `loop a, b
  and c`, `while`.
  - Loop values: `loop-value[-N]`, `loop-player`, `loop-index`,
    `loop-number`, `loop-iteration`.
  - Leaving a loop: `exit loop`, `continue`, and `stop` for the whole trigger.
- Lists: `add`/`remove` items, `size of`, printed as `a, b and c`,
  `random element of`.
- Conditions:
  - `and`, `or`, comma lists and brackets.
  - `x is a or b`.
  - `contains`, `starts with` and `ends with`, without case.
  - `is between`, `chance of N%`.
  - A condition on its own line stops the trigger when false.
  - `doesn't`-style wording.
- Functions with typed parameters, defaults, `return` and recursion (64 deep),
  across all scripts and checked at load. Options with `{@name}`.
- Types:
  - Items (checked against Pumpkin's ids), locations and worlds.
  - Item effects and checks: `give`, `tool of`, `has`,
    `inventory contains`.
  - Locations: `location(...)`, `x/y/z of`, `world of`, `distance between`,
    teleport to a location.
  - `uuid of`, `health of`, possessive `'s`.
- Events: death, damage (`damage`, `attacker`, `victim`), respawn, right and
  left click with `with`/`on` filters and `clicked block`, `on load`,
  `every N seconds`.
- Expressions: `a ? b`, `floor`/`ceil`/`round`/`abs`/`sqrt`/`min`/`max`/`mod`,
  `random integer/number between`, `parsed as number`, `true`/`false`.
- Commands: `aliases:`, `usage:` and `executable by:`.
- Text can hold quotes inside `%...%`, as in `"%f("x")%"`.

- `/carve` admin command: `help`, `reload [all|<script>]`, `enable`/`disable`,
  `list`, `info`, `errors`, `vars list/get/set/delete`, `run`, `timings`.
  Permissions: `carve:admin`, plus `carve:reload`, `carve:enable`,
  `carve:vars` and `carve:run`. See [the /carve command](docs/admin.md).

### Fixed (v2)

- An option whose value ends with `:` was read as an empty block.


### Fixed

- `on quit`: `player` was `<none>` because Pumpkin removes the player before
  the event runs. The event's player now resolves until the first `wait`.

### Added

- In-game test runner (`tests/ingame/`) for a real Pumpkin server. See
  [in-game testing](docs/ingame-testing.md).

## [0.1.0] - 2026-11-14

### Added

- First release of Carve, a Skript-like scripting plugin for Pumpkin
  (plugin API v0.1).
- Triggers: `on join`, `on quit`, `on chat`, `on break`, `on place`, and
  script commands with `<text>`, `<number>` and `<player>` arguments,
  optional arguments, `permission:` and `description:`.
- Effects: `send`, `broadcast`, `send title`, `send action bar`, `heal`,
  `set health`, `kill`, `teleport`, `execute console command`,
  `cancel event`, `wait`, `set`, `add`, `remove`, `delete`.
- Conditions: `is set`, `is not set`, `is` / `=`, `is not` / `!=`, `>`, `<`,
  `>=`, `<=`, `has permission`, `does not have permission`, with `if`,
  `else if` and `else`.
- Expressions: `player`, `name of`, `message`, `arg` / `arg-N`, numbers, math,
  text templates with `%...%`, and variables.
- Global variables saved to `variables.json`, local `{_variables}`, and
  `{list::*}` delete.
- Load errors with file, line and "did you mean" suggestions.
- Runaway guard: 100,000 instructions per run slice.
- Docs in `docs/`, example scripts in `examples/`, and a benchmark
  (`cargo run --release -p carve-core --example bench`).

### Performance

- Players are looked up at most once per run slice, and the plugin caches
  player handles per call. A join trigger with 20 effects went from 74 host
  calls to 21.
- Variable names without `%...%` are lowercased at load time. Constant math
  and constant text are worked out at load time.
- Faster pattern matching at load time.
- The release build uses `opt-level = 3`.

[Unreleased]: https://github.com/lunakyun/carve/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/lunakyun/carve/compare/v0.4.2...v0.5.0
[0.4.2]: https://github.com/lunakyun/carve/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/lunakyun/carve/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/lunakyun/carve/compare/v0.3.3...v0.4.0
[0.3.3]: https://github.com/lunakyun/carve/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/lunakyun/carve/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/lunakyun/carve/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/lunakyun/carve/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/lunakyun/carve/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/lunakyun/carve/releases/tag/v0.1.0
