# Skript wordings for items, effects and places

Ways real Skript scripts write things Carve already does.

## Items

```applescript
give {_n} of {_item} to player
give water bottle to player
set {_i} to any pickaxe
set {_i} to unbreakable diamond sword
set {_i}'s name to "Blade"
add "one" and "two" to lore of {_i}
set {_i}'s custom model data to 7
set slot 4 of player's inventory to {_i}
```

## Messages, titles and tab list

```applescript
send "a" and "b" to player
send title "Hi" with subtitle "there" to player
set tab header of player to "top" and "bottom"
damage player by 2 hearts
replace all "-" and "_" in {_name} with " "
```

## Places

```applescript
set {_b} to block 1 below player
set {_l} to location 2 above player
set {_l} to location at (0, 64, 0) in world "world"
set {_l} to player's location ~ vector(0, 1, 0)
add 2 to y-coord of {_l}
spawn text display "Shop" 2 above player
```

A direction is `above`, `below`, a compass word, `in front of`, `behind`,
`left of` or `right of`, with an optional distance.

## Names and metadata

```applescript
send "%name of player's inventory%" to player
set metadata "seen" of player to true
send "%player's metadata "seen"%" to player
```

The player's own inventory is named `Inventory`; with no menu open the current
inventory is `Crafting`.
