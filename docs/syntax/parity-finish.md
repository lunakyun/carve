# Entity, item and block properties

## Any entity

These take a player, a mob or anything else that is an entity.

```
command /boss:
    trigger:
        spawn a zombie at player
        set {boss} to last spawned entity
        add potion effect of strength of tier 2 for 1 minute to {boss}'s potion effects
        add a chicken to passengers of {boss}
        set persistent data value "loot" of {boss} to 5

command /bossinfo:
    trigger:
        send "%last attacker of {boss}% with %last damage cause of {boss}%"
        send "alive for %time lived of {boss}%"
        send "%size of {boss}'s potion effects% effects"
```

| Syntax | Changes | Limits |
|---|---|---|
| `last attacker of <entity>` | none | since the plugin loaded |
| `last damage cause of <entity>` | set, reset | text such as `fall`, `player_attack` |
| `last damage of <entity>` | set, add, remove | hearts |
| `time lived of <entity>` | set, add, remove, reset | |
| `max freeze time of <entity>` | none | always 7 seconds |
| `passengers of <entity>` | set, add, remove, clear | most entities carry one rider at a time |
| `potion effects of <entity>`, `<entity>'s speed effect` | set, add, remove, reset | |
| `persistent data value "x" of <entity>` | set, delete | saved with the entity |
| `metadata "x" of <entity or block>` | set, delete | lost on restart |

`entity from uuid`, `world from uuid`, `player from uuid` and `offline player
from uuid` look one up by the text `uuid of <x>` gives.

## Loot tables

`loot table of <block>` and `loot table seed of <block>` work on chests,
barrels, dispensers, shulker boxes, decorated pots and suspicious blocks.

```
command /refill:
    trigger:
        set loot table of target block to "chests/simple_dungeon"
        set loot table seed of target block to 77
```

A mob's loot table can't be read or changed: the server has no way for plugins
to do it.
