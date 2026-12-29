# Block, item and effect extras

Command block mode, beehives, lids, furnaces, books, fireworks, game effects,
and a few more things. The wording follows Skript where Skript has it.

## Blocks

```
make command block at {_loc} conditional
make command block at {_loc} unconditional

open lid of {_chest}
close {_chest}'s lid

add {_bee} into the entity storage of {_hive}
release the stored entities of {_hive}
clear the entity storage of {_hive}

set {_left} to cook time of {_furnace}
add 2 seconds to the total cook time of {_furnace}
set fuel burn time of {_furnace} to 30 seconds

send "%humidity of player's location%"
generate loot of loot table "chests/simple_dungeon" in {_chest}
```

- A lid is shown open or shut to the players within 64 blocks. It does not
  change the block, so a player who opens the chest sees it as usual.
- A hive holds three bees. A stored bee keeps nothing but being a bee, and
  `release` spawns plain bees above the hive; a `for <time>` is read and ignored.
- Furnace times are `cook time`, `total cook time` and `fuel burn time`, each
  also with `furnace` in front.
- `generate loot` runs the server's `/loot` command: into a container, or to a
  player with `in player's inventory`. A loot context only says where the
  script means; the command does not take it.

## Items, mobs and players

```
repair player's tool
repair player's helmet by 50
make player's tool fire resistant
make player's boots not fire resistant

open book of player's tool to {_target}
set {_boom} to trailing star firework colored red and blue fading to white
add {_boom} to firework effects of player's tool

prevent {_item} from naturally despawning
allow natural despawning of {_item}

make {_axolotl} start playing dead
make {_axolotl} stop playing dead
poison {_zombie} for 10 seconds
cure {_zombie} of poison
```

- `repair` and `fire resistant` work on a player's `tool`, `off hand item`,
  `helmet`, `chestplate`, `leggings` and `boots`, and on an item in a variable.
  A variable item gets its fire resistance when it is given with `give`.
- `open book of player's tool to ...` keeps the title and pages of the book the
  player holds. A book kept in a variable has no text.
- Firework effect shapes are `small ball`, `large ball`, `star`, `burst` and
  `creeper`, with `flickering` and `trailing` in front. They go on a rocket a
  player holds; `launch firework` still sends up a plain rocket.
- Playing dead is only the look of it, and only for axolotls.

## Game effects

```
play bone meal at {_loc}
play dispenser smoke effect at {_loc}
play ender signal at {_loc}
show love hearts on {_cow}
```

- World effects: `click sound`, `dispenser smoke`, `bone meal`, `block break`,
  `potion break`, `ender signal`, `mobspawner flames`, `anvil use`, `anvil
  land`, `page turn`, `composter fill`, `lava extinguish`, `white smoke`, `wax
  on`, `wax off`, `copper scrape`, `ghast shoot`, `blaze shoot`, `extinguish
  sound` and more. A name that is also a particle keeps drawing the particle.
- Entity effects (`on <entity>`): `love hearts`, `death animation`, `taming
  success`, `taming failure`, `totem resurrect`, `wolf shake`, `sheep eat
  grass`, `villager angry`, `villager happy`, `villager heart`, `witch magic`,
  `firework explode`, `ravager roar`, `entity poof`.
## Tags and functions

```
register a custom item tag named "weapons" using diamond sword and bow
if player's tool is tagged as "skript:weapons":
    send "armed"

run function {_name} with arguments player and 5
```

- A custom tag lives until the server stops, so register it in `on load`.
  `is tagged` and `minecraft tag "weapons"` see it.
- `run function` takes the name as text; `function` is needed, so `execute
  console command` is untouched.

## Displays

```
set {_q} to left transformation rotation of {_display}
set right rotation of {_display} to quaternion(0, 0, 1, 0)
reset {_display}'s left rotation
```

## Values

| Value | What it is |
|---|---|
| `{_loc} with yaw 90 and pitch 10` | a location that turns a player on `teleport` |
| `former state of event-block`, `event-block after the event` | in grow, fade, form and entity change block events; fade and form only know the former one |
| `initiator inventory` | in `on inventory item move`: the place of the hopper that moved it |
| `moved blocks` | in piston events: the places of the blocks |
| `last date {_e} was attacked` / `interacted with` / `clicked` | since the server started |
| `first login of player`, `player's last login` | since a script first asked for login times |
| `leash holder of {_cow}` | known for leashes made while the server runs |
| `hide player from the server list` | in `on server list ping`: one less on the online count |
| `make the egg hatch`, `make the egg not hatch` | in `on egg throw` |

Click times, login times and leash holders are only collected when a loaded
script reads them at server start, so a first use added by `/carve reload`
needs a restart.

## Events

```
on enderman enrage:          # event-entity is the enderman, player is its target
on player trade:             # event-item is what was bought
on player deep sleep:        # 5 seconds in bed
on block physics:            # event-location; can be cancelled
```

`on block physics` runs very often: keep the trigger short.

## Tab completion filtering

Inside a `suggestions:` section or `on tab complete`:

```
use contains filtering for tab completions
use starts with filtering for tab completions
disable filtering for tab completions
```
