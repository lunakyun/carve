# Mobs, sounds and event types

## Equipment

```
command /arm:
    trigger:
        spawn a zombie at player
        equip last spawned entity with golden chestplate and leather leggings
        equip player with diamond helmet named "&aGuard helmet"
        unequip golden chestplate from last spawned entity
        unequip player's armor
```

- `equip` takes any number of items. Names, enchantments and other data of the
  items are kept, on mobs too.
- `unequip <items> from <entities>` takes a worn piece off when it is of that
  type. `unequip <entities>'s armor` takes everything off.

## Riding

```
make player ride a saddled pig
make player ride last spawned entity
eject passengers of {pig}
```

`eject` works for players and for any other entity.

## Zombie villagers

```
zombify {villager}
unzombify {villager} in 30 seconds
```

The zombie villager keeps its name, profession, level and experience, and the
variable holds the new entity. `unzombify` starts the cure of the game itself,
with a time or at once.

## Taming

`tame` and `untame` work for wolves, cats, parrots, horses, donkeys, mules,
llamas and trader llamas.

## Sounds

```
play sound "block.note_block.pling" in jukebox category with volume 0.5 at player
play sound "block.note_block.bell" with seed 5 to player
play sounds "entity.cow.ambient" and "entity.pig.ambient" on {cow} for all players
```

- Categories: `master`, `music`, `jukebox` (`record`), `weather`, `block`,
  `hostile`, `neutral`, `player`, `ambient`, `voice` (`speech`), `ui`.
- `with seed N` picks the same variant of a sound every time.
- `on <entity>`: the sound follows the entity.

## Shooting

```
shoot an arrow
shoot an arrow from {skeleton} at speed 2 upwards
shoot a snowball from player at speed 1:
    set {_ball} to event-entity
```

- Without `from` the event entity shoots, or the player.
- The shooter owns the projectile: `attacker` of a hit is the shooter.
- The default speed of the effect is 1, of the section 5. In Skript both are 5.

## Books

`open book {_b} to player` shows a written book kept in a variable, with its pages.

## Types in event headers

Events take the wording of Skript: `on player picking up an arrow`, `on piglin
bartering`, `on eating a golden apple`. These also take a type:

| Header | Runs for |
|---|---|
| `on dispense of a diamond` | that item |
| `on player leash of a sheep`, `on unleash of a cow or a horse` | those mobs |
| `on player picking a diamond block`, `on player pick any zombie` | that block or mob |
| `on bucket catching of an axolotl` | that mob |
| `on skeleton shooting bow` | that shooter |
| `on attempting to attack a cow` | that mob; `cancel event` stops the hit |
| `on craft of oak planks`, `on eating an apple or bread` | those items |

`event-projectile` is the arrow or trident of `on projectile hit`, `on
projectile collide`, `on player pickup arrow` and `on shoot`; `victim` is who
`on projectile hit` hit. In `on shoot` the projectile is not in the world yet:
only its type is known.

## Turning around

```
on player turning around:
    send action bar "%yaw of player%" to player

on player move or turn around:
    cancel event
```

`on turning around` runs once per tick while the view changes. `event-location`
has the new view and `past event-location` the old one.

## A time in one world

```
at 18:00 in world "minecraft:the_nether":
    broadcast "evening in %event-world%"
```

Without `in`, the clock of the first world counts.

## Conditions

- `{_effect} has an icon`, `has particles`, `is ambient` and `is infinite` read a
  potion effect value, so they work for the effects of mobs and items too.
- `<block> is redstone powered` looks at the block itself and at what the blocks
  next to it give, also through a solid block.
- `<entity or block> is lootable` is true for mobs and for blocks and vehicles
  with a loot table.
- `<wither> is charged` is true at half health or less.
