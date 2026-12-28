Carve 0.4.2 is a big one: dialogs, custom items and addons, plus a lot more Skript and SkBee syntax that now works.

## New

- **[Dialogs](https://lunakyun.github.io/carve/syntax/dialogs)**: pop-up windows with text, inputs, checkboxes and buttons that run your code. Java Edition players only.
- **[Custom items](https://lunakyun.github.io/carve/syntax/custom-items)**: define an item once with its look, stats, food, armor or tool rules and its own events.
- **[Addons](https://lunakyun.github.io/carve/addons)**: other Pumpkin plugins can add their own effects, expressions, conditions and events to scripts.
- **[Locator bar waypoints](https://lunakyun.github.io/carve/syntax/locator-bar)**, **[server links, transfers and cookies](https://lunakyun.github.io/carve/syntax/server-links)**, **[mannequins](https://lunakyun.github.io/carve/syntax/mannequins)** and **[jukeboxes](https://lunakyun.github.io/carve/syntax/jukebox)**.
- Player heads and block icons in text, `set server tick rate to 40` and `freeze server`.
- More Skript and SkBee syntax: `on left click on <entity>`, `walk speed`, `fly speed`, `age of`, `owner`, tab completion for script commands, particle colors and more.

## Changed

- When a projectile hits something, `attacker` in `on damage` and `on death` is now who shot it, like in Skript. Before, it was the arrow. Check scripts that use it.

## Fixed

- `damage <mob> by 5` did nothing.
- `on rightclick on a chicken`, and other mobs that share a name with an item, never ran.
- The newest mobs, blocks, items and sounds of Minecraft 26.4 load by name.

## Install

Download `carve.wasm`, or `carve-small.wasm` if your host limits uploads to 5 MB (same code, a little slower). Replace the old file in `plugins/` and restart Pumpkin. Scripts and variables stay as they are.

Carve 0.4 needs Pumpkin 0.3.1 (Minecraft 26.4.1). On Pumpkin 0.2.2, stay on [Carve 0.3.3](https://github.com/lunakyun/carve/releases/tag/v0.3.3).

Full changelog: [CHANGELOG.md](https://github.com/lunakyun/carve/blob/master/CHANGELOG.md) · Docs: [lunakyun.github.io/carve](https://lunakyun.github.io/carve/) · Discord: [discord.gg/tsWufDvzmE](https://discord.gg/tsWufDvzmE)
