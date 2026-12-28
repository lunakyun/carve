# Mannequins

A mannequin is an entity that looks like a player. Use it for a shop keeper or
a statue.

```
spawn mannequin at location(0, 64, 0)
spawn mannequin named "Shop" with skin of "Notch" with description "Right-click me" at {_loc}
spawn mannequin with skin of player with pose crouching at player
set {shopkeeper} to last spawned entity
```

## Changing one

```
set skin of {shopkeeper} to "jeb_"
set skin of {shopkeeper} to player
reset skin of {shopkeeper}
set mannequin description of {shopkeeper} to "Closed"
set mannequin description of {shopkeeper} to ""
reset mannequin description of {shopkeeper}
set pose of {shopkeeper} to sleeping
send "%skin of {shopkeeper}% %mannequin description of {shopkeeper}%" to player
```

- The description is the line under the name. `""` shows none, `reset` brings
  back "NPC".
- Poses: `standing`, `crouching`, `swimming`, `fall_flying`, `sleeping`.
- `skin of` with a name does not ask any web service from the server. Each
  player's game looks the skin up itself. `skin of player` uses the skin that
  player has on this server.

## Clicks

```
on rightclick on a mannequin:
    if clicked mannequin is {shopkeeper}:
        send "Welcome!" to player
```

## Limits

- The server has no way for a plugin to save the skin or the description on the
  entity. Carve keeps them in `mannequins.tsv` in its data folder and sends them
  again every second, so a player who walks up may see the default skin for a
  moment. The newest 200 mannequins are kept.
- Without Carve the mannequin has the default skin.
- Skins and descriptions are sent to Java Edition 26.4.1 only.
- A mannequin can't be made immovable, so `immovable` is a load error.
