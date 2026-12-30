# Damage sources, components, config nodes and item values

## Damage sources

In `on damage`, `damage source` (or `event-damage source`) is the source of
the hit:

```
on damage:
    set {_s} to damage source
    send "%damage type of {_s}% exhaustion %food exhaustion of {_s}%" to console
    if {_s} was indirectly caused:
        send "%causing entity of {_s}% used %direct entity of {_s}%" to console
    if {_s} does scale damage with difficulty:
        send "harder on hard" to console
```

Also `responsible entity of`, `damage location of` and `source location of`.

Build your own and hurt something with it:

```
command /zap:
    trigger:
        set {_s} to a custom damage source:
            set the damage type to magic
        damage player by 3 hearts using {_s}
```

Inside the section you can also set `the causing entity`, `the direct entity`
and `the damage location`, and `created damage source` is the source being
built.

**Limit:** Pumpkin only lets a plugin choose the damage *type* of a hit.
The entities and location of a custom source can be read back from the value,
but the game does not see them.

## Equippable components

The component that makes an item wearable, on item values and on
`player's tool`:

```
command /crown:
    trigger:
        set {_i} to stick
        set the equipment slot of {_i} to head
        set the equip sound of {_i} to "block.note_block.pling"
        make {_i} not swap equipment
        give {_i} to player
```

- Parts, readable and settable: `equipment slot`, `equip sound`, `shear sound`,
  `equipped model id`, `camera overlay`, `allowed entities`.
- Effects: `allow`/`prevent ... to be dispensed`, `from being equipped onto
  entities`, `from being sheared off`, `from swapping equipment`, and
  `make ... lose durability when injured` (each also with `make ... not`).
- `equippable component of x`, `item component copy of x`, and
  `a blank equippable component` with a section of `set the ... to ...` lines.

**Limits:** changes work on an item in a variable and on `player's tool`, not
directly on worn armour slots. A [custom item](custom-items.md) keeps the
component of its definition.

## Config nodes

`config.sk` can be read as nodes. It is a flat file, so the root has one node
per setting and there are no sections. No other file can be read this way.

```
command /eco:
    trigger:
        set {_node} to node "economy" of the skript config
        send "%name of {_node}%: %text value of {_node}%"
        send "%number value at "number accuracy" from the skript config%"
```

- `the [skript] config`, `node "x" of <node>`, `nodes of <node>`,
  `name of <node>`, also as `<node>'s node "x"` and `<node>'s nodes`.
- `text value`, `number value`, `integer value` and `boolean value` of a node
  (`values` for a list of nodes), or `... at "x" from <node>`. A setting that
  is not of that type gives nothing.
- `/carve reload` rereads the file.

## Text display text, `within` and `transformed`

```
command /sign:
    trigger:
        spawn text display at player
        set text of last spawned entity to "&ahello"

command /lists:
    trigger:
        set {_l::*} to "a", 10, "b" and 2.5
        send "%strings within {_l::*}%"
        set {_n::*} to numbers within {_l::*}
        send "%{_n::*} transformed using [input * 2]%"
```

- `text of <text display>` (also `<display>'s text`) is read, set and reset.
  It reads back as plain text.
- `texts/strings, numbers, integers, booleans, values within <list variable>`;
  the singular forms give the first one.
- `<list> transformed using [..]` (also `mapped`, `with`, round brackets) runs
  the expression for each `input`. The result is numbered 1, 2, 3; the old
  indices are not kept.

## Colour, rarity, banner patterns and fire resistance

```
command /kit:
    trigger:
        set {_i} to leather chestplate
        set colour of {_i} to red
        set item rarity of {_i} to "epic"
        give {_i} to player
        set {_b} to white banner
        add a creeper banner pattern colored red to banner patterns of {_b}
        give {_b} to player
        give stick with fire resistance to player
```

- `colour of <item>` (dyed items): a colour, or `#rrggbb` text when set.
- `item rarity of <item>`: `common`, `uncommon`, `rare` or `epic`.
- `banner patterns of <item>`: set, add, remove, reset; a pattern is
  `[a] <type> [banner pattern] colored <dye colour>`.
- `<item> with[out] fire resistance`, `fire resistant <item>`.
- Changes work on an item variable or `player's tool`.

**Limits:** items only (not banner blocks, entities or blocks' colours), and no
numbered pattern positions. Fire resistance sets the component on the item, but
Pumpkin does not read it, so the dropped item can still burn.
