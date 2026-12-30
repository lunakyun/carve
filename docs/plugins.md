# Other plugins

Scripts can use the plugins installed next to Carve. They talk over Pumpkin's
plugin messages, so a plugin has to answer such messages for a script to reach
it.

| Plugin | What a script can do | Example |
| --- | --- | --- |
| [PumpkinPIE](https://github.com/Rennex07/PumpkinPIE) | read its placeholders, and give it yours | `send parse placeholders in "%%player_displayname%% %%rank_name%%" for player` |
| [PumboPerms](https://github.com/PumboMC/PumboPerms) | groups, prefix, suffix | `if player is in group "vip":` |
| [SimpleHolograms](https://github.com/Rennex07/SimpleHolograms) | holograms | `create hologram "shop" at player with lines "&aShop" and "Right click"` |
| [PumpkinSkins](https://github.com/Kuroizawa/PumpkinSkins) | read, set and reset skins | `set player's skin to "https://example.com/skin.png"` |
| [PumboAuth](https://github.com/PumboMC/PumboAuth) | is the player logged in | `if player is not logged in:` |
| [PVault](https://github.com/vyPal/PVault) | money, see [economy](./syntax/economy) | `add 10 to player's balance` |

These have been tested with stand-in plugins that speak the same messages, not
with the real ones.

## When a plugin is missing

A value is `<none>`, a condition is false (negated or not) and an effect logs
one warning for its script line. Carve asks a missing plugin once and then
waits a few seconds before it asks again.

## Placeholders (PumpkinPIE)

- A placeholder Carve does not know is asked from PumpkinPIE.
  `parse placeholders` sends what is left of the text once.
- Carve registers `carve` and every prefix your scripts use in
  `on placeholder request for prefix "..."`, so other plugins get them from
  PumpkinPIE. A prefix may use only lower case letters and digits, must not
  start with a digit and must not be `player`, `server` or `pie`.
- While Carve answers a request for placeholders it does not ask PumpkinPIE
  (that would stop the server), so another plugin's placeholder stays as
  written there.

See [placeholders](./placeholders).

## Groups and prefixes (PumboPerms)

```
send "%player's group%"
send "%groups of player%"
if player is in group "admin":
    send "%player's prefix%%player%"
```

`has permission` needs nothing special: the server asks PumboPerms.

The `prefixes:` line in `config.sk` says where `player's prefix` and `suffix`
come from:

| Value | Prefixes |
| --- | --- |
| `carve` | set by scripts and saved by Carve (the default) |
| `pumboperms` | PumboPerms. Scripts read them; change them with `/pp` |
| `auto` | PumboPerms when it is installed, else Carve's own |

## Holograms (SimpleHolograms)

```
create hologram "shop" at player with lines "&aShop" and "Right click"
set lines of hologram "shop" to "&cClosed"
move hologram "shop" to location of player
if hologram "shop" exists:
    send "%lines of hologram "shop"%"
delete hologram "shop"
```

Changes happen after the trigger's code has run, so reading a hologram right
after a change in the same trigger gives the old state.

## Skins (PumpkinSkins)

```
set player's skin to "069a79f4-44e9-4726-a5be-fca90e38aaf5"
set player's skin to "hero"
send "%player's skin%"
reset player's skin
```

The text is a web address, a UUID, the name of a player who joined this server,
or the name of a custom skin saved in PumpkinSkins. It can't look up other
player names. The new skin shows after the trigger's code has run. The player
has to be written as a player (`player`, a player argument), not a variable.

## Login (PumboAuth)

```
on chat:
    if player is not logged in:
        cancel event
```

A player PumboAuth has not decided about yet counts as not logged in. Without
PumboAuth both `is logged in` and `is not logged in` are false.

## Any other plugin

```
send plugin message "{""op"":""ping""}" to "PumpkinSkins"
set {_answer} to reply of plugin "SomePlugin" to "hello"
if plugin "SomePlugin" is loaded:
    send "%{_answer}%"
```

The name is the one the plugin registers, with the same capital letters.
Messages and replies are text of at most 64 KiB. `send plugin message` goes out
after the trigger's code has run. `reply of plugin` waits for the answer: use it
only for questions the plugin answers by itself. The server stands still while
it waits, so the wait ends after half a second: the reply is then `<none>`, the
log says so once, and that plugin is not asked again for 30 seconds. This
happens when a plugin asks Carve something before it answers. A script can't send messages in
another plugin's name.

## What is not possible

WorldGuard answers only a plugin named `WorldEdit`, and WorldEdit only one named
`worldguard`, so scripts can't ask either of them, and Carve can't read their
region files because a plugin only gets its own data folder.
