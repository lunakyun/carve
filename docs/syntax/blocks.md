# Blocks

Read, place and break blocks in the world.

A block value keeps a place and reads as the block that is there now, like
Skript. `block at location(1.7, 64.2, 3.9)` is the block at `1, 64, 3`. You can
keep a block in a variable and use it later.

## Getting a block

| Syntax | What it gives |
|---|---|
| `block at <location or player>` | The block that holds that point. |
| `block below <place>` / `block above <place>` | The block under or over it. |
| `block north of <place>` | The next block. `north` is -z, `south` +z, `east` +x, `west` -x. |
| `block {_loc}` | Same as `block at {_loc}`. |
| `targeted block of <player>` | The block the player looks at (up to 100 blocks). `<none>` when there is none. |
| `<player>'s targeted block` | Same. |
| `targeted block` | The targeted block of the event player. |
| `location at x, y, z [in world "w"]` | A location. Without a world, the default world is used. |

```
set {_b} to block below player
set {_t} to targeted block of player
set {_spot} to location at 10, 64, -5 in world "world"
```

## What a block value does

```
on break:
    set {last::%player%} to event-block

command /last:
    trigger:
        send "%{last::%player%}% at %location of {last::%player%}%" to player
```

- In a message it is its type (`stone`), and it changes when the block does.
  `location of {_b}` is the place. In a variable name it is written as the place.
- Everything that takes a location takes a block.
- `{_b} is stone` compares the type; `{_b} is {_c}` compares the place.
- Where an item is wanted (`give`, inventory slots, `set block to`), it is the
  type the block has at that moment.
- `event-block` keeps its place when it is stored in a variable or a list, or
  passed to a `: block` or `: object` parameter.
- For a snapshot that does not change, use `type of {_b}` or
  `block data of {_b}`.
- A block that cannot be read (unloaded) is `<none>`.
- Saved variables keep blocks as blocks. Variables saved by an older version
  keep what they held (a location, or the item `event-block` was then).

## Type of a block

`type of block at <place>` gives the block type as an item, like `stone`.
`type of {_b}` works for a block you stored.

```
send "You stand on %type of block below player%."
if type of block at {_spot} is stone:
    send "stone here"
```

## Set and break

| Syntax | What it does |
|---|---|
| `set <block> to <type>` | Place a block. `<block>` is any form above. |
| `break <block> [naturally] [using <tool>]` | Break the block and drop its items. Also `destroy <block>`. |

```
set block at location at 0, 64, 0 to oak planks
set block below player to diamond block
break targeted block of player
```

The type must be a plain block name. Text with odd characters (like `;`) is
refused with an error. A place outside the world limits is skipped with a warning.

## Condition

`<block> is [not] <type> [or <type>]`

```
if block below player is grass block or dirt:
    send "soft ground"
if targeted block of player is not air:
    send "you are looking at something"
```

The condition is false when the block cannot be read.

## How it works on Pumpkin

- Reading, setting and targeting use the plugin API directly (`get-block`,
  `set-block-by-name`, `ray-trace-block`).
- `break` drops what the block gives when mined with the right tool. With
  `using stick` you get what that tool gives (nothing from stone). To remove a
  block without drops, set it to `air`.
- On a host without those calls, `set` and `break` fall back to the
  `/setblock` command (in the current world only). Reading blocks and
  `targeted block` then give nothing.

## Not supported yet

- Block data (`facing`, `waterlogged`), block hardness, drops of a block.
- Entity types in `type of`.
