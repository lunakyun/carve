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

## Items

These read any item. They change an item in a variable, in an inventory slot,
worn (`player's helmet`) or held (`player's tool`).

```
command /blade:
    trigger:
        set {_i} to diamond sword
        set item model of {_i} to "minecraft:stick"
        set custom model data strings of {_i} to "blade"
        add hide enchants and hide attributes to item flags of {_i}
        set max durability of {_i} to 3000
        make {_i} unbreakable
        give {_i} to player

command /cap:
    trigger:
        set colour of player's helmet to red
        hide tooltip of player's helmet
```

| Syntax | Changes | Limits |
|---|---|---|
| `custom model data of <item>` | set, add, remove, reset | the first float; nothing when the item has none |
| `custom model data floats\|flags\|strings\|colors of <item>` | set, add, remove, reset | |
| `complete custom model data of <item>` | set, add, remove, reset | each value goes to the list of its type |
| `item flags of <item>` | set, add, remove, reset | `hide enchants`, `hide attributes`, `hide unbreakable`, `hide destroys`, `hide placed on`, `hide dye`, `hide armor trim`, `hide stored enchants`, `hide additional tooltip` |
| `item model of <item>` | set, reset | |
| `item rarity of <item>` | set, reset | `common`, `uncommon`, `rare`, `epic` |
| `max durability of <item>` | set, add, remove, reset | nothing for items without durability |
| `max item use time of <item>` | none | |
| `potion effects of <item>`, `<item>'s speed effect` | set, add, remove, reset | potions and tipped arrows; the potion's own effects stay |
| `skull owner of <item>`, `skull texture of <item>` | set; the texture also reset | owner is a player or a name, texture is base64 text |
| `make <item> [un]breakable` | | `unbreakable <item>` and `breakable <item>` give a changed copy |
| `hide\|show [entire\|additional] tooltip of <item>` | | |

## Signs, spawners, colours and villagers

```
command /shop:
    trigger:
        set {_b} to target block
        set line 1 of {_b} to "&aShop"
        set 2nd line of the back side of {_b} to "come in"
        delete 4th line of {_b}

command /trader:
    trigger:
        spawn a villager at player
        set {_v} to last spawned entity
        set villager profession of {_v} to librarian
        set villager level of {_v} to 3
        set helmet of {_v} to iron helmet
```

| Syntax | Changes | Limits |
|---|---|---|
| `line 2 of [the back side of] <sign>`, `1st line of`, `lines of` | set, delete (one line) | the front without a side |
| `spawner type of <block>` | set, reset | reset gives a pig |
| `skull owner of <block>`, `skull texture of <block>` | set; the texture also reset | |
| `colour of <block>` | set | dyed blocks; beds and shulker boxes are read only |
| `colour of <entity>` | set; displays also reset | sheep, shulkers, text displays (background) |
| `villager level of <entity>` | set, add, remove, reset | 1 to 5 |
| `villager experience of <entity>` | set, add, remove, reset | |
| `villager profession of <entity>` | set, delete | text; villagers only |
| `armour of <entity>`, `helmet of <entity>` and the other pieces | set, clear | players and mobs |
| `saddle of <entity>`, `body armour of <entity>` | set, clear | mobs that can wear it |
| `drops of <blocks> [using <item>]`, `<block>'s drops` | none | |

## Chunks, conditions and lists

```
command /look:
    trigger:
        send "%size of loaded chunks of player's world% chunks, flying: %whether player is flying%"
        set {_score::a} to 1
        set {_score::b} to 2
        set {_text::*} to {_score::*} transformed using ["%input index%: %input%"]
        set {_twice::*} to keyed {_score::*} transformed using [input * 2]
        send "%{_text::*}% and %{_twice::b}%"
```

| Syntax | Limits |
|---|---|
| `<place>'s chunk`, `chunks of <places>`, `loaded chunks of <worlds>` | |
| `whether <condition>` | any condition that works after `if` |
| `input`, `<type> input`, `input index` | the index only when the list is a variable |
| `set {a::*} to keyed {b::*} [transformed using [..]]` | without `keyed` the result is numbered |
| `<type>s within {list::*}`, `<type>s in {list::*}` | use `within` for items: `items in x` is an inventory |
| `all blocks`, `every block`, `blocks of type x`, `items of type x` | |
| `red value of <colour>`, `<colour>'s red value` | also green, blue; alpha is always 255 |

## Eggs

In `on egg throw` both values can be set.

```
on egg throw:
    make the egg hatch
    set hatching number to 2
    set the hatching entity type to rabbit
```
