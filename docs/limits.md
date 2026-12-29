# Known limits

These are the places where Carve works differently from Skript, or can't do
something yet. Most of them come from Pumpkin's plugin API (v0.2), not from
Carve itself. For the full feature-by-feature status, see the
[Skript parity checklist](./skript-parity.md).

## Commands and permissions

- **New commands need a restart.** Pumpkin's plugin API registers commands
  only while the plugin loads, and it can't unregister them. A reload updates
  the code of existing script commands. A new command needs a restart, and a
  removed command answers "no longer in any script" until the next restart.
  If you change an existing command's arguments, restart as well.
- **Permission nodes are registered only at load.** A node you add with a
  reload isn't registered until the next restart.
- **Unregistered nodes are denied, even for ops.** Nodes without a namespace
  are put in Carve's namespace (`heal` becomes `carve:heal`). Pumpkin denies
  any node that was never registered, unless it is given to the player
  directly. A node from another plugin (`other:x`) works only if that plugin
  registered it.
- **Tab completion:** `/carve` completes its subcommands, not script names.
  Script commands complete their arguments from `suggestions:` or
  `on tab complete`. A command that gets these for the first time needs a
  restart. After the first argument, each suggestion shows the words already
  typed, because the server replaces all argument text.

## Reloading

- A single-file reload (`/carve reload <script>`) doesn't run `on load`.
  A full reload does.

## Events

- **Late damage:** a few hits of an attacking type come without the attacking
  entity (`/damage`, the ender dragon's wing attack, snowballs). Carve sees
  those only after Pumpkin has applied them, so `on damage` still runs, with
  `attacker` `<none>`, but cancelling or changing the damage has no effect.
- **Death:**
  - Pumpkin's death event doesn't say who did it, so `attacker` in `on death`
    is the last entity that hit the victim in the 5 seconds before.
  - A mob's death can't be cancelled and has no `death message` (Pumpkin's mob
    death event has neither).
  - Cancelling a death leaves the player at 0 health. Pumpkin marks the player
    as dead before the event runs.
- **Move:** `on move` runs when the player moves to another block, not on
  every small move or turn of the head.
- **Consume:** `on consume` runs when the player starts eating or drinking,
  not when the item is used up. Pumpkin fires its event on the right click.
- **World names:** Pumpkin 0.2.2 gives every dimension the level folder's
  name, so Carve names the nether and the end by their dimension id
  (`minecraft:the_nether`, `minecraft:the_end`), not `world_nether` and
  `world_the_end` like Skript.
- **Nested events:** if the server calls back into Carve while a script is
  running, that event is skipped with a warning. Console commands from scripts
  run after the script finishes, which avoids this in the common case.
  `set weather`, `strike lightning` and `create explosion` fire their
  `on weather change`, `on lightning strike` and `on explode` events after the
  script instead, so cancelling those events there has no effect. Other events
  a script's own effect would start (a block placed by `set block`, for
  example) are skipped. A `grant advancement` from a script is one such case:
  its `on advancement done` does not run.
- **Recipe discover:** Pumpkin fires `on recipe discover` when the client marks
  a recipe as seen in its recipe book, not when the recipe is unlocked, and
  `recipe id` is `display_<n>`.
- **Weather and lightning events** only come from plugins in Pumpkin 0.2.2:
  the `/weather` command, the natural weather cycle and `/summon
  lightning_bolt` don't fire them.
- **`kill` on a mob** is not a console command, so the mob dies inside the
  script and `on damage` doesn't run for that hit.

## Entities

- **`set target of` a mob** hands the target to the server, and Pumpkin decides what the mob
  does. Zombies, wolves, bees, iron golems and piglins attack. An enderman walks up but did
  not hit in our test. Carve can't make a mob angry any other way.

- **Mobs keep moving while a script runs.** Pumpkin ticks entities on its own
  thread, so `y velocity of {_e}` read right after `set y velocity of {_e}` can
  already show one tick of gravity and drag.

## Inventories

- **Chest menus only.** Inventory values (`chest inventory with 3 rows`) are
  chests. Hoppers, furnaces and other window types can't be built.
- **`event-inventory` only knows Carve's menus.** For a chest block or any
  other window Carve did not open, `event-inventory` is `<none>`.

## Variables

- A player in a variable name is written as the player's **name**, not their
  UUID (Skript uses the UUID by default). A player who changes their name
  starts over. Use `%uuid of player%` in the name if you want Skript's
  behavior.
- Carve keeps variables, bounds, balances and the players that joined (UUID,
  first join, last name) in one file, `carve.redb`. Old
  `variables.json`, `bounds.json` and `first_join.txt` files are imported once and renamed to
  `.old` (a broken one is renamed to `.broken` and skipped).

## Running scripts

- Each run slice (the part between two `wait`s) can run at most 100,000
  instructions. A run that hits the limit stops with an error, so a runaway
  loop can't freeze the server.
- A function used as a value (`set {_x} to f()`) can't `wait`. Call it on its
  own line instead. Functions can call each other 64 levels deep.
- When a command run from the console reaches a `wait`, messages sent to the
  console after the wait go to the server log.

## Limits that keep the server safe

A script that goes over one of these is stopped (or the value is refused) and
the server logs an error with the script file and line. The server keeps
running. Nothing here changes a script that stays within normal use.

| What | Limit |
|---|---|
| Instructions per run slice (between two `wait`s) | 100,000. Loops, `while`, nested loops and function calls all count. |
| Lists made by an expression (`numbers from 1 to n`, `sorted`, `shuffled`, `all entities`, `blocks in ...`) | Each one takes half its length off the 100,000 budget, so about 200,000 items at most, and fewer if the run did other work. |
| Looping over a list | Takes half the list's length off the budget. |
| Text | At most 1,048,576 characters (1 MiB) from one text, `repeated`, `replace` or `join`. A text of more than 4 KB also costs budget (1 per 64 characters) each time it is built, set or added to a list. |
| Spawning | At most 100 per `spawn` effect; each entity costs 200 of the budget, so about 500 per run slice. |
| Explosions, lightning, particles, other world effects | 250 of the budget each. Explosion power is cut to 32, particle counts to 1,000. |
| Expressions that ask the server for a list (`all entities`) | 50 of the budget per use, plus half the list's length. |
| Setting blocks, commands, `give`, entity and admin effects | 50 of the budget each. |
| Time spent in actions | 200 ms per run slice (`max_slice_ms`). A run that spends longer on the server's own work (spawning, blocks, commands) stops. |
| Commands queued by one run (`execute console command`, `make player execute command`) | 256. |
| Commands that start scripts that queue commands again | 6 levels deep. `make player execute command "/same"` stops at the sixth. |
| Events started by a script's own effects in one run | 64 are run, and the events they start nest at most 4 levels deep. |
| Balances (`economy`) | 0 to 10^15. At most 100,000 players have a balance other than 0; a new one past that stops the run. |
| Players known to `loop all offline players` and `<offline player>` names | 10,000. All are saved; the loop sees the first 10,000 read at load. |
| Function calls inside each other | 64 levels (recursion too). |
| Runs waiting at once | 5,000 per script file and 20,000 in all. A run that would wait past that stops. |
| Length of one `wait` | One year. A longer wait is shortened. |
| Regex | Patterns up to 2,000 characters, 200,000 matching steps, and a repeated group at most 300 rounds. The text can be long; a pattern that backtracks too much stops with "regex is too complex". |
| `blocks in radius` | Radius 32. `blocks between a and b` gives at most 262,144 blocks. |
| Script file size at load | A line longer than 8,000 characters, or sections nested more than 32 levels, is left out with an error. An expression of more than 1,000 tokens, or brackets and calls nested more than 48 deep, is refused. |

Server links: 32 in a list. Waypoints: 64 for each player. Mannequin looks:
the newest 200. Cookies: 5120 bytes, and 16 unanswered requests for each
player.

`every` needs a period of at least one tick (`every 0 ticks` is a load error).
`/carve run` uses the same limits.

## Plugin API v0.2

Carve 0.4 is built for Pumpkin 0.3.1 and its plugin API 0.2.1. That API closes
windows, finds entities directly, and reads tags and scores, so those limits
are gone. Permission listing is in the API but not used by Carve yet. Carve 0.3.x is
the line for Pumpkin 0.2.2 (API v0.1) and keeps the old limits.
