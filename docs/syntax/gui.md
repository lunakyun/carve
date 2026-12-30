# GUIs (skript-gui syntax)

Chest menus in the style of the Skript addon
[skript-gui](https://github.com/APickledWalrus/skript-gui). No extra plugin is
needed. The [inventory syntax](./inventories) (`chest inventory`,
`on inventory click`) still works too.

```
command /shop:
    trigger:
        create a gui with virtual chest inventory with 1 row named "Shop" with layout "--a-b-c--":
            make gui slot "a" with apple named "Apple":
                give player 1 apple
            make gui slot "b" with bread named "Bread":
                give player 1 bread
            run on gui close:
                send "Bye!"
        open the last created gui for the player
```

## Creating and changing

| Line | What it does |
| --- | --- |
| `create a gui with virtual chest inventory with 3 rows named "x":` | a new GUI; the lines below run now, with `gui` set |
| `create a gui with id "shop" with ...:` | the same with a name; it replaces the old GUI with that id |
| `create a gui with {_chest}:` | from a chest inventory and its items |
| `... with layout "xxx" and "yyy"` (or `shape`) | names the slots |
| `... with removable items` | players can take items from the made slots |
| `... and lock status false` | starts unlocked |
| `edit gui {_g}:` (or `change`) | the lines below change that GUI |
| `set name of gui to "x"` | also `rows`, `size`, `layout`, `lock status`, `id` |

A GUI has 1 to 6 rows.

## Layout

Each letter of the layout is one slot, row after row. The same letter on several
slots fills all of them. A space is an empty slot that can't be filled. `-` is a
letter like any other: it stays empty until you make it. Without a layout the
slots are `A`, `B`, `C` and so on.

A slot is given as a letter (`"a"`) or a number (`0` is the first slot; it
means every slot with that slot's letter).

## Slots

| Line | What it does |
| --- | --- |
| `make gui slot "a" with stone` | puts an item in the slot |
| `make gui slot "a" with stone:` | the lines below run when the slot is clicked |
| `make gui slots "a" and "b" with stone` | several slots |
| `make the next gui slot with stone` | the first free letter |
| `make gui slot "a" with removable stone` | players can take it |
| `remove gui slot "a"`, `remove the next gui slot`, `remove all gui slots` | empties them |
| `set slot 4 of gui to stone` | changes only the item |

The click code runs for the player who clicked (`player`). It gets a copy of the
local variables as they were when the slot was made. Changes to them don't stay.
Use `gui` to change the open GUI:

```
function show(g: gui, items: objects):
    edit gui {_g}:
        set {_n} to 0
        loop {_items::*}:
            make gui slot {_n} with loop-value
            add 1 to {_n}
```

A function call like `show(gui, {_items::*})` changes what the player sees
right away.

## Buttons in an open chest

`format slot` puts an item into the chest a player already has open and says
what a click on it does.

```applescript
open chest with 1 row named "Kit" to player
format slot 0 of player with diamond to be unstealable
format slot 1 of player with emerald to close then run [make player execute command "/kit"]
format slot 2 of player with stone to run function reward(player) with "right" click
format slot 3 of player with dirt to be stealable
```

A formatted slot can't be taken unless it says `to be stealable`. `to close`
closes the chest before the rest runs. Local variables of the line are
available when the button is clicked. Formatting ends when the chest closes.

## Values in click code

| Value | Gives |
| --- | --- |
| `gui` | the GUI |
| `gui-player` | who clicked |
| `gui-clicked-slot`, `gui-raw-slot`, `gui-slot` | the slot number |
| `gui-slot-id` | the slot's letter |
| `gui-item` | the item in the slot |
| `gui-click-type` | `left`, `right`, `shift left`, `number key`, ... |
| `gui-cursor-item` | the item on the cursor |
| `gui-hotbar-slot` | the number key, 0 to 8 |
| `gui-viewers` | players who have the GUI open |

Each also works with spaces: `gui click type`.

## Opening, closing and finding

| Line or value | What it does |
| --- | --- |
| `open gui to player`, `show {_g} for all players` | opens it |
| `close gui of player`, `close player's gui` | closes it |
| `the last created gui`, `the last edited gui` | the latest one |
| `gui with id "shop"` | by name |
| `gui of player` | the one the player has open |
| `all guis` | every GUI |
| `id of gui`, `name of gui`, `layout of gui`, `lock status of gui` | about it |
| `player has a gui` | is one open |
| `gui is locked`, `gui is unlocked` | the lock |
| `run on gui open:`, `run on gui close:` | code for this GUI |
| `cancel gui close` | in the close code: open it again |

## Taking items

Clicks on a GUI are cancelled: a player can't take items out or put items in.
This covers shift-click, number keys, drop, dragging and double-click. Two
things open it up:

- `removable` on a slot or on the whole GUI.
- `unlock gui` (or `allow items to be removed from gui`): every slot without
  click code is free. `lock gui` closes it again.

You don't need `cancel event` in click code. It is allowed and does nothing.

## Limits

- At most 1000 GUIs. The least used one goes first.
- GUIs are not saved. A reload removes them and closes their windows.
- A GUI variable can't be kept in a global variable over a restart.

## Not supported

- Other inventory types (hopper, dropper, anvil, workbench, furnace). Only
  chests.
- `run when slot changes`.
- The values `gui inventory action` and `gui slot type`.
- The list of pages (`page 1 of {list::*} with 9 lines`) and the next slot as
  a value (`the next gui slot`). Use a function and a page number.
