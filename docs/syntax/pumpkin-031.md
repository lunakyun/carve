# Pumpkin 0.3.1 additions

Syntax that became possible on Pumpkin 0.3.1.

## Events

```applescript
on stop using item:
    send "%event-item% after %event-timespan%" to player

on stonecutting:
    cancel event

on unknown command:
    set the unknown command message to "no such command: /%event-text%"
```

These are read from the player's packets, so they need a server restart (not
only `/carve reload`) when a script first uses them. `stonecutting` does not
say which recipe was picked: Pumpkin does not tell a plugin.

## Mobs and players

```applescript
make {_zombie} left handed
forbid player from picking up items
allow player to pick up items
if player has the scoreboard tag "vip":
poison {_zombie} for 10 seconds
apply speed 2 to {_zombie} for 10 seconds
set last damage of {_zombie} to 4
send "%facing of {_zombie}% %horizontal facing of player%" to player
set player's selected hotbar slot to 4
make player say "hello"
force player to say "/spawn"
```

`make player say` shows a normal chat line (`<name> hello`) without chat
events or signing. Text starting with `/` is run as a command.

## Blocks and the world

```applescript
update {_block} as "oak_door[open=true]" without physics updates
disable pvp
ring {_bell} from the north
set fuel slot of {_furnace} to coal
set primary beacon effect of {_beacon} to "speed"
send "%facing of block at {_chest}%" to player
```

## Game effects with data

```applescript
play stone break effect at {_loc}
play red splash potion break effect at {_loc} to player
play black smoke effect in direction up at {_loc}
play bone meal effect with 20 particles at {_loc}
play composter fill success sound at {_loc}
```

Also `destroy effect with sound`, `instant splash potion break effect`,
`white smoke`, `electric spark`, `bee growth`, `place turtle egg`, `mace smash
attack`, `trial spawner detect` / `become ominous` / `spawning item`, `vault
activate` / `deactivate` and `brush`. Record, footstep, teleport, sculk charge
direction and destroy progress forms of Skript are not all covered.

## Entities

```applescript
set interaction width of {_box} to 2
set {_box}'s interaction height to 0.5
send "%last player to interact with {_box}%" to player
set item display transform of {_display} to "fixed"
rotate {_display} around the y axis by 45
rotate {_q} around the local x axis by 90
rotate {_q} by x 0, y 90 and z 0
```
