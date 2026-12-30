# Custom items

Define your own items in a script, then use them like any other item.

```text
custom item "ruby_sword":
    item: diamond sword named "&cRuby Sword"
    lore: "&7Burns whoever it hits", "&7Made of ruby"
    model: "myserver:ruby_sword"
    rarity: epic
    glint: true
    max stack: 1
    durability: 500
    attack damage: 9
    attack speed: 1.6
    cooldown: 2 seconds
    on hit:
        set victim on fire for 3 seconds
    on right click:
        send "The ruby glows"

custom item "apple_pie":
    item: paper named "&6Apple Pie"
    food:
        hunger: 6
        saturation: 8
        always edible: true
        eat time: 1 second
        effects: regeneration 2 for 5 seconds
    on eat:
        broadcast "%player% ate a pie"

custom item "ruby_helmet":
    item: paper named "&cRuby Helmet"
    wear: head
    armor: 4
    max health: 4
    glider: true
```

A new look needs a resource pack. `model:` only names a model in a pack. Carve
does not make the pack; you can offer one with
[`send resource pack`](effects-player-state.md). Without a pack the item looks
like its vanilla item.

## Keys

Only `item:` is required. A wrong key or value is a load error.

| Key | Value |
|---|---|
| `item` | the vanilla item, with `named "..."` if you like |
| `lore` | one or more texts in quotes |
| `model` | an item model id from your resource pack |
| `rarity` | `common`, `uncommon`, `rare` or `epic` |
| `glint` | `true` or `false` |
| `max stack` | 1 to 99 |
| `durability` | 1 to 1000000; such an item does not stack |
| `attack damage` | 0 to 2048, the total damage of a hit, 2 is one heart |
| `attack speed` | 0 to 1024, the total attack speed |
| `cooldown` | a time from 0.2 seconds to 1 hour, started on right click |
| `food` | a section, see below |
| `wear` | `head`, `chest`, `legs`, `feet` or `off hand` |
| `armor` | 0 to 30, needs `wear` or an armor item |
| `max health` | -19 to 1004, 2 is one heart, added while worn (or held, if not wearable) |
| `glider` | `true` to fly like with elytra, needs `wear` |
| `tool` | a section, see below |

`food:` takes `hunger` (0 to 20), `saturation` (0 to 20, added as written),
`always edible`, `eat time` and `effects` (`speed for 1 minute, regeneration 2
for 5 seconds`, up to 16).

`tool:` takes `mining speed`, `mines` (blocks and tags, like
`stone, "#minecraft:logs"`; without it the speed is for every block) and
`damage per block`.

Texts are fixed: no `%...%` in names or lore. Lore has at most 64 lines.

## Using them

```text
give custom item "ruby_sword" to player
give 3 of custom item "apple_pie" to player
if player's tool is custom item "ruby_sword":
    send "That is the sword"
if player has custom item "apple_pie":
    remove custom item "apple_pie" from player's inventory
loop all custom items:
    give loop-value to player
send "%custom item id of player's tool%" to player
refresh custom items of player
```

`custom item "..."` also works in `set slot`, `drop` and GUI slots. It can't be
used in recipes: the server matches ingredients by item type only, and keeps only
the type and amount of a result.

## Events in an item

`on right click`, `on left click`, `on hit` (the attacker holds it: `attacker`,
`victim`), `on eat` (or `on drink`), `on break` (a block mined with it),
`on drop`, `on pick up`, `on wear` and `on take off`.

They have the same values as the normal events and run only for that item.
They can be cancelled where the normal event can. `on eat` runs after the item
is eaten, so it can't be cancelled; cancel `on right click` instead.
`on wear` and `on take off` are checked a few times a second.

## Identity and reload

The item carries its id in its custom data (`carve:item`). The name, lore and
model do not matter. Ids use letters, digits, `_ - . : /` and at most 64
characters. Creative mode clients can send any item data, so an id on an item
does not prove where it came from.

Look and stats are put on when the item is made. After a reload, items players
already hold keep their old look, but use the new events. `refresh custom items
of player` updates them and keeps the amount, damage and other data. If the
definition is gone, the item stays and does nothing special.
