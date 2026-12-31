Carve 0.5.0 makes a lot more Skript syntax work, talks to other plugins, and fixes a server freeze.

## Change your scripts first

**Health and damage now count in hearts, like in Skript.** A full bar is 10, not 20. Halve these numbers in your scripts:

| Before | Now |
|---|---|
| `set health of player to 20` | `set health of player to 10` |
| `damage player by 4` | `damage player by 2` |
| `if damage > 6:` | `if damage > 3:` |

Health numbers you saved in variables keep their old value. `heal amount`, attributes and custom item stats did not change. [Details](https://lunakyun.github.io/carve/syntax/health-food)

Two smaller changes:

- `break block` now drops items. To remove a block without drops, use `set block at x to air`.
- `player's head` alone is now the place of the head. Use `player's skull` for the item.

## Fixed

- The server could freeze when a script removed a mob or vehicle that something was riding.
- `set chat format to` reached nobody when a Java player chatted.
- Items keep their contents, book pages and custom data when a script changes them.
- `is valid` is false for a mob that died or was removed.

## New

- **[Other plugins](https://lunakyun.github.io/carve/plugins)**: PumboPerms groups and prefixes, PumpkinPIE placeholders, SimpleHolograms, PumpkinSkins, PumboAuth and PVault money.
- **[GUIs](https://lunakyun.github.io/carve/syntax/gui)** with the syntax of skript-gui: layouts, pages and click code.
- `/carve reload` adds new commands and events at once, without a restart.
- More Skript syntax works, such as damage sources, equippable items, potion effects on mobs, block drops, villager data, sounds that follow a mob, and event lines like `on dispense of a diamond`. [What is covered](https://lunakyun.github.io/carve/skript-parity)
- New settings in `config.sk`, such as script errors in chat for admins and variables saved by player UUID. [Settings](https://lunakyun.github.io/carve/admin)

## Install

Download `carve.wasm`, or `carve-small.wasm` if your host limits uploads to 5 MB (same code, a little slower). Replace the old file in `plugins/` and restart Pumpkin. Your scripts and variables are kept.

Carve 0.5 needs Pumpkin 0.3.1 (Minecraft 26.4.1). On Pumpkin 0.2.2, stay on [Carve 0.3.3](https://github.com/lunakyun/carve/releases/tag/v0.3.3).

Full changelog: [CHANGELOG.md](https://github.com/lunakyun/carve/blob/master/CHANGELOG.md) · Docs: [lunakyun.github.io/carve](https://lunakyun.github.io/carve/) · Discord: [discord.gg/tsWufDvzmE](https://discord.gg/tsWufDvzmE)
