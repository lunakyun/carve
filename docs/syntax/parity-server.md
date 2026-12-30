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
