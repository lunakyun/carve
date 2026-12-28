Carve 0.4.1 fixes right clicks on entities. If you run 0.4.0, update.

## Fixed

- Right clicking an entity (`on rightclick on a creature`, `on rightclick on a villager`) did nothing for players on Minecraft 26.1 or newer.
- One right click on an entity runs the event once, not again for the off hand.

## Install

Download `carve.wasm`, or `carve-small.wasm` if your host limits uploads to 5 MB (same code, a little slower). Replace the old file in `plugins/` and restart Pumpkin. Scripts and variables stay as they are.

Carve 0.4 needs Pumpkin 0.3.1 (Minecraft 26.4.1). On Pumpkin 0.2.2, stay on [Carve 0.3.3](https://github.com/lunakyun/carve/releases/tag/v0.3.3). New to 0.4? See [what 0.4.0 added](https://github.com/lunakyun/carve/releases/tag/v0.4.0).

Full changelog: [CHANGELOG.md](https://github.com/lunakyun/carve/blob/master/CHANGELOG.md) · Docs: [lunakyun.github.io/carve](https://lunakyun.github.io/carve/) · Discord: [discord.gg/tsWufDvzmE](https://discord.gg/tsWufDvzmE)
