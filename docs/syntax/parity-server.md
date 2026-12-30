# Blocks, entities and players on the server

## Block entity data

These work on a placed block: `block at {_loc}`, `event-block`, `target block`
or a variable holding a location.

```
command /sign-the-banner:
    trigger:
        add a creeper banner pattern colored red to banner patterns of target block
        send "%banner patterns of target block%"
        set 2nd banner pattern of target block to a flow banner pattern colored blue

command /hive:
    trigger:
        send "%stored entity count of target block% of %maximum entity count of target block% bees"
        set target flower of target block to location of player
        clear the stored entities of target block
```

| Syntax | Blocks | Changes |
|---|---|---|
| `banner patterns of <block>`, `1st banner pattern of <block>` | banners | set, add, remove, reset |
| `command block command of <block>` (or `command of`) | command blocks | set, reset. Minecarts have no command |
| `target flower of <block>` | beehives, bee nests | set, delete |
| `stored entity count of <block>`, `maximum entity count of <block>` | beehives, bee nests | none. The maximum is always 3 |
| `buried item of <block>` (or `brushable item`) | suspicious sand and gravel | set, delete. Only the type and amount are kept |

## Entities, players and events

```
command /kit:
    trigger:
        send "%drops of target block using iron pickaxe%"
        add "vip" to scoreboard tags of player
        add "Carve" to chat completions of player
        send "%input keys of player%"

command /sparky:
    trigger:
        make target entity charged
        set display width of target entity to 3

on send command list:
    remove "plugins" from command list
```

| Syntax | What it does | Limits |
|---|---|---|
| `drops of <block> [using <item> [as <entity>]]` | what breaking it would drop | one block at a time |
| `scoreboard tags of <entity>`, `<entity> has the scoreboard tag <text>` | get, add, remove, set, delete, check | |
| `display width of <display>`, `display height of <display>` | get, set, add, remove, reset | display entities |
| `make <creeper> charged`, `uncharge <creeper>` | charged creepers | no wither skulls |
| `make <player> sleep at <location>`, `wake <player> up` | beds | players only; Pumpkin may wake them again at once |
| `chat completions of <player>` | add, set, remove, delete | can't be read |
| `input keys of <player>` | the movement keys held | |
| `breeding mother`, `breeding father` in `on entity breed` | the parents | the child is not there yet |
| `thrown egg` in `on throwing of an egg` | the egg | |
| `unleash reason` in `on unleash` | why | Pumpkin always says `unleashed` |
| `on player pick item` / `block` / `entity` with `picked block`, `picked entity` | the pick block key; `cancel event` stops it | the picked item is the block's type |
| `command list` in `on send command list` | what the client is told about | nothing can be added |
