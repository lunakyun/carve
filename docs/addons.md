# Addons

An addon is a Pumpkin plugin that adds new lines to Carve scripts: effects,
expressions, conditions and events, like Skript addons.

Addons are normal plugins. They can do anything a plugin can, so only install
ones you trust.

## Install an addon

1. Put the addon's `.wasm` file in `plugins/`, next to `carve.wasm`.
2. Restart the server.

`/carve info` lists the addons. `/carve addons` also shows their version and how
much syntax each adds.

The first time, the console shows errors for lines that use the new syntax. The
addon then registers itself and Carve reloads the scripts. On later starts
Carve remembers the syntax, so there are no errors.

A script command that did not load on the very first start needs one more
restart: Pumpkin only takes new commands at startup.

If you remove an addon, its lines fail with `addon <name> is not loaded`. After
about 10 seconds Carve warns, names the scripts that use it and forgets the
addon.

## Write an addon in Rust

You need Rust and the target: `rustup target add wasm32-wasip3`.

Make an empty folder with these two files.

`Cargo.toml`:

```toml
[package]
name = "my-addon"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
carve-addon = { git = "https://github.com/lunakyun/carve" }
```

`src/lib.rs`:

```rust
use carve_addon::{Addon, Type};

fn addon() -> Addon {
    // The name is also the plugin name. It must be unique on the server.
    Addon::new("my-addon", env!("CARGO_PKG_VERSION"))
        .effect("shout %text% at %player%", |args, ctx| async move {
            let line = args.text(0)?.to_uppercase();
            let player = ctx.online(args.player_name(1)?).ok_or("they left")?;
            ctx.server
                .execute_command(
                    format!("say {}, {line}!", player.get_name()),
                    carve_addon::pumpkin_plugin_api::server::CommandSender::Console,
                )
                .await;
            Ok(())
        })
        .expression("reverse of %text%", Type::Text, |args, _ctx| {
            Ok(args.text(0)?.chars().rev().collect::<String>())
        })
}

carve_addon::plugin!(addon);
```

Build it:

```
cargo build --release --target wasm32-wasip3
```

Copy `target/wasm32-wasip3/release/my_addon.wasm` to the server's `plugins/`
folder and restart. Then put this in `plugins/data/carve/scripts/shout.carve`
and run `/carve reload`:

```
on join:
    shout "welcome" at player
    send "%reverse of "evrac"%"
```

The
[example addon](https://github.com/lunakyun/carve/tree/master/examples/addon-hello)
has one of each kind, with a setting and an event.

### The four kinds

| Method | Script | Handler |
|---|---|---|
| `.effect(pattern, f)` | a line that does something | `async`, returns `Result<(), String>` |
| `.expression(pattern, type, f)` | a value | not `async`, returns the value |
| `.settable(pattern, type, get, set)` | a value you can `set ... to` | `get` as above, `set` is `async` |
| `.condition(pattern, f)` | a check for `if` | not `async`, returns `true` or `false` |
| `.event(id, pattern)` | `on <pattern>:` | you call `carve_addon::fire` |

A pattern is made like Carve's own: words, `[optional]` parts, `(this|that)` and
values. The value types are `%text%`, `%number%`, `%boolean%`, `%player%`,
`%entity%`, `%location%`, `%item%`, `%timespan%`, `%list%` and `%object%`
(anything). Name a value with `%amount:number%` and read it with
`args.get("amount")`. Every pattern needs at least one word that is always
there. Pass several patterns as `["a %text%", "b %text%"]`; `ctx.pattern` says
which one matched.

An error your handler returns becomes a script error with the file and line.
`catch runtime errors:` catches it.

### Read only in expressions and conditions

Carve waits for an expression or a condition in the middle of a script line.
While it waits, it can't answer anything. **If the handler calls Carve, or does
something that fires an event Carve listens to, the server hangs** and has to
be killed. Carve listens to many events even when no script uses them.

In the Rust SDK the calls that change things are `async`: teleport, game mode,
explosions, blocks, commands. These handlers are not `async`, so they can't
`.await` them. **Don't force one with `block_on`.** A forced `set_gamemode` or
`create_explosion` hangs the server.

The plain (not `async`) calls are safe from Carve's side: none of them fires an
event Carve listens to. A few fire other events (`set_velocity`,
`open_sign_editor`, `increment_statistic`), so don't use those here if your own
plugin listens to them.

To change something from an expression or a condition, hand it to
`carve_addon::later`. It runs on the next tick, after Carve has its answer:

```rust
.expression("snack for %player%", Type::Text, |args, ctx| {
    let player = ctx.online(args.player_name(0)?).ok_or("they left")?;
    carve_addon::later(async move {
        player.set_food_level(20).await;
    });
    Ok("on the way")
})
```

The script goes on before that work is done. Effects and `set` handlers can do
anything, and need no `later`.

### Events

```rust
// .event("level-up", "level up")
let values = [("player", player_value), ("level", Value::Number(5.0))];
let cancelled = carve_addon::fire("level-up", &values).await?;
```

```
on level up:
    send "you are level %event-level%" to player
    cancel event
```

`event-<name>` reads a value. A value named `player` that is a player is also
`player` in the script. `fire` returns `true` when a script used `cancel event`.
Fire from effects, `set` handlers, tasks or your own event handlers.

### Your own plugin code

`plugin!` makes a whole plugin. If you need event handlers or permissions too,
write the `Plugin` yourself. Call `carve_addon::start(addon(), &context).await`
in `on_load` and `carve_addon::handle(sender, message).await` in
`handle_ipc_message`.

## Rules

- **Built-in syntax always wins.** Addon patterns are only tried for lines that
  Carve can't read itself.
- If two addons have the same pattern, the one whose name comes first in the
  alphabet wins, on every start. The console names both.
- A run waits at an addon effect, like at a command: `cancel event` must come
  before it.
- Inside a function that returns a value, an addon effect runs after the script
  and its error is only logged.
- `on load:` can run before an addon is ready.
- After you update an addon with new syntax, new script commands and listeners
  for server events need a restart.
- An addon that loops forever blocks the server, like any plugin.
- An addon that crashes stays broken until a restart.

## Other languages

Any Pumpkin plugin can be an addon. Plugins talk with `send-ipc-message`. Carve's
plugin name is `carve`. Messages are UTF-8 JSON with `"carve": 1`.

### Addon to Carve

Send `register` when your plugin loads. If the call fails (Carve is not loaded
yet), try again later. Sending the same again is cheap, so repeat it every few
seconds to survive a Carve reload.

```json
{"carve": 1, "type": "register", "version": "1.0",
 "syntax": [{"id": "shout", "kind": "effect", "patterns": ["shout %text%"],
             "returns": "object", "settable": false,
             "description": "", "example": ""}]}
```

`kind` is `effect`, `expression`, `condition` or `event`. The addon's name is
your plugin name, as the server reports it. The reply is
`{"carve": 1, "ok": true, "warnings": []}`.

```json
{"carve": 1, "type": "fire", "event": "level-up", "values": {"level": 5}}
```

The reply is `{"carve": 1, "ok": true, "cancelled": false}`. Send it with an
async (non-blocking) call.

### Carve to addon

```json
{"carve": 1, "type": "run", "id": "shout", "pattern": 0,
 "args": ["hi"], "named": {"text": "hi"},
 "player": {"name": "Steve", "uuid": "..."}, "event": "on join"}
```

- `type`: `run` (effect), `get` or `set` (expression), `check` (condition).
  `set` also has `value`.
- `pattern`: which pattern matched, from 0.
- `args`: one entry per `%...%`, `null` for one in a part the script left out.
- `player` and `event` can be `null`.

While Carve waits for `get` or `check`, don't call it and don't do anything
that fires an event: answer first.

Reply `{"value": ...}` (nothing for effects), `true` or `false` as the value of
a check, or `{"error": "text"}`. Failing the IPC call with a text also works.
Reply to an empty message with an error: Carve uses one to see if a plugin is
loaded.

### Values

| Type | JSON |
|---|---|
| none | `null` |
| text, number, boolean | `"a"`, `1.5`, `true` |
| list | `[1, 2]` |
| player | `{"player": {"name": "Steve", "uuid": "..."}}` |
| entity | `{"entity": {"uuid": "...", "type": "zombie"}}` |
| location | `{"location": {"x": 1, "y": 64, "z": 2, "world": "..."}}` |
| item | `{"item": {"id": "stone", "count": 1, "name": null, "lore": []}}` |
| timespan | `{"timespan": 1500}` (milliseconds) |

Other script values arrive as their text.

## Limits

| What | Most |
|---|---|
| Addons | 32 |
| Patterns of one addon | 500 |
| Pattern, description, example | 200 characters |
| Ids, names, versions | 64 characters |
| Values in one pattern | 8 |
| Ways to write one pattern (`[a]` doubles it) | 64 |
| Registration message | 256 KiB |
| Other messages and replies | 64 KiB |
| Text value | 16 KiB |
| List | 1000 values, 8 levels deep |
| Values of one event | 16 |
| Calls into one addon inside each other | 4 |
