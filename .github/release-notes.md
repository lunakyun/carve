Carve 0.4.0 runs on Pumpkin 0.3.1 (Minecraft 26.4.1).

**Before you update:** Pumpkin 0.3 changed its plugin API, so this version does not load on Pumpkin 0.2.2. Stay on [Carve 0.3.3](https://github.com/lunakyun/carve/releases/tag/v0.3.3) there.

## Install

Download `carve.wasm`, or `carve-small.wasm` if your host limits uploads to 5 MB (same code, a little slower). Put it in `plugins/` and restart Pumpkin. Pumpkin asks to allow `fs.read.data` and `fs.write.data`, which Carve needs to read scripts and save variables. On a host without a console, [allow them in `pumpkin.toml`](https://lunakyun.github.io/carve/getting-started#hosted-servers).

## Added

- **Built-in economy:** `player's balance`, with `set`, `add`, `remove` and `reset`. Balances are saved, and offline players have one too.
- **Example scripts:** a new `scripts` folder comes with 11 examples. Their names start with `-`, so they are off until you run `/carve enable <name>`.
- **`.sk` files** load next to `.carve` files.
- `teleport cause` in `on teleport`.

## Changed

- `loop all offline players` covers everyone who joined since Carve was installed.
- Tags, scores and `close inventory` use the server's own data and calls.

## Fixed

- `log "x"` wrote nothing on a real server. It now goes to the server log, and `log "x" to file "y"` to `plugins/data/carve/logs/y`.
- Deleting a player's board gives them the server scoreboard again.

Full changelog: [CHANGELOG.md](https://github.com/lunakyun/carve/blob/master/CHANGELOG.md) · Docs: [lunakyun.github.io/carve](https://lunakyun.github.io/carve/) · Discord: [discord.gg/tsWufDvzmE](https://discord.gg/tsWufDvzmE)
