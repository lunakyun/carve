# The `/carve` command

`/carve` (or `/cv`) manages scripts while the server runs. It works for
players and from the server console. Every reply starts with `[Carve]`.

| Command | Permission | What it does |
|---|---|---|
| `/carve help` | none | Lists the subcommands you are allowed to use. |
| `/carve reload [all\|scripts]` | `carve:reload` | Reloads every enabled script. Broken lines are reported and left out; the rest loads. |
| `/carve reload <script>` | `carve:reload` | Reloads one file, the same way. |
| `/carve enable <script\|all>` | `carve:enable` | Enables a disabled script and loads it right away. |
| `/carve disable <script\|all>` | `carve:enable` | Disables a script and stops its triggers right away. |
| `/carve list [enabled\|disabled]` | `carve:admin` | Scripts with their trigger and error counts. |
| `/carve info` | `carve:admin` | Versions and counts: scripts, triggers, commands, functions, variables, data folder. |
| `/carve addons` | `carve:admin` | Installed [addons](addons.md), their version and how much syntax they add. |
| `/carve info <script>` | `carve:admin` | A script's triggers, commands, functions and options. |
| `/carve errors [<script>]` | `carve:admin` | Errors of the last load or reload, in Skript's layout, with "did you mean". |
| `/carve vars list [<prefix>]` | `carve:vars` | Variables (the first 20), optionally only those starting with a prefix. |
| `/carve vars get <name>` | `carve:vars` | One variable, with its type. |
| `/carve vars set <name> <value>` | `carve:vars` | Set a global variable. Saved like any other change. |
| `/carve vars delete <name>` | `carve:vars` | Delete a variable, or a whole list with `name::*`. |
| `/carve uuids [confirm]` | `carve:vars` | Move variables saved under player names to UUIDs, after a backup. Without `confirm` it only counts. See [Variables](./variables#moving-old-variables). |
| `/carve run <effect>` | `carve:run` | Runs one line of Carve now, as you. Good for testing. |
| `/carve timings [on\|off\|reset]` | `carve:admin` | Measures how long triggers take. `/carve timings` shows the top 10. |

Script names can be written with or without `.carve`, in any case:
`/carve reload homes`, `/carve reload Homes.carve`. A name that doesn't match
gives `Can't find the script 'homes'.`

## Permissions

`carve:admin` allows every subcommand. The others allow one area each. All of
them are registered when Carve loads, with op level 2 as the default, so ops
have them. The console can always use everything. `/carve help` is open to
everyone, but it only lists what the player may use.

## Reloading

Loading works like Skript: an error never stops a whole file.

- A line that can't be understood is reported and skipped; the rest of its
  trigger still runs.
- A section whose first line is broken (`if`, `else if`, `loop`, `while`) is
  reported and its whole indented block is skipped. An `else` after a broken
  `if` is reported too, so it never attaches to the wrong `if`.
- A trigger whose first line is broken (`on ...:`, `command /...:`,
  `every ...:`) is reported and skipped. The other triggers load.
- A function whose first line is broken doesn't load, and every call to it is
  reported where it is.

The new version replaces the old one even if it has errors.

- **Reload everything:** `/carve reload` (also `all` or `scripts`) compiles
  every enabled script together. `on load` triggers run after a full reload.
- **Reload one file:** `/carve reload <script>` compiles that one file with
  the others. `on load` doesn't run for a single file.
- **New commands** (`command /x`) and events work right after the reload. A
  command you removed stays known to the server until a restart, and says so.

A reload looks like this:

```
[Carve] Reloading bank.carve...
[Carve] Line 9: (bank.carve)
    Can't understand this expression: 'd...'
    Line: return d...
[Carve] Encountered 1 error while reloading bank.carve! (12ms)
```

Without errors the last line is `Successfully reloaded bank.carve. (12ms)`.
`/carve errors`, `/carve enable` and `/carve run` show errors the same way.

At server start the errors and a summary go to the console (and to admins who
are online, see [Settings](#settings)):

```
[Carve] Loaded 12 scripts with a total of 56 structures in 0.04 seconds
```

(Structures are triggers and functions.)

## Enabling and disabling

This follows Skript's convention: a disabled script is the same file with a
`-` in front of its name (`-homes.carve`). Carve ignores those files when it
loads. `/carve disable homes` renames the file and stops its triggers at once.
`/carve enable homes` renames it back and loads it.

Scripts can end in `.carve` or `.sk`. You can leave the ending out in commands. If
both `homes.carve` and `homes.sk` exist, `homes` means the `.carve` file.

If other scripts need the one you disable (they call one of its functions),
it is still disabled, and the calls that broke are shown as errors. Enabling a
script with errors loads everything in it that works and shows the errors.

## Variables

```
/carve vars set coins::Steve 100
/carve vars get coins::steve
/carve vars list coins::
/carve vars delete coins::*
```

- **Values:** `100` becomes a number, `true` or `false` a boolean, and
  anything else text. Quotes are optional: `"Hello there"`.
- **Names:** braces are optional, and names are lowercased like in scripts.
- **Not supported:** local variables (`{_x}`) and whole lists can't be set
  here.

## Running a line

```
/carve run broadcast "Restart in 5 minutes"
/carve run give 1 diamond to player
/carve run send "%{coins::%uuid of player%} ? 0%"
```

The line runs as a command trigger: `player` is you, and from the console
there is no player. Functions from your scripts can be called. If the line has
a mistake, you get the error and the "did you mean" suggestions right away.

## Timings

```
/carve timings on
/carve timings
/carve timings reset
/carve timings off
```

While timings are on, Carve counts each trigger's runs and measures the total
and the longest run. Runs are measured per slice (the part between two
`wait`s), so waiting doesn't count as time spent. Timings cost a little speed,
so turn them off when you're done. `off` also clears them.

## Tab completion

Subcommand names complete in the chat box, and so do script names: `/carve reload`
suggests scripts (also in subfolders), `enable` the disabled ones and `disable`,
`info` and `errors` the enabled ones.

## Effect commands

Like Skript: a chat message that starts with `!` runs as one line of effect code,
for example `!give player diamond`. It is off by default. Turn it on in
`plugins/data/carve/config.sk` (written on the first start), then `/carve reload`:

```
enable effect commands: true
effect command token: !
allow ops to use effect commands: true
```

- Only players with the permission `carve.effectcommands` may use them, and ops if
  the third setting is on.
- `player` is the sender. The chat message is not shown to anyone.
- Errors go to the sender only. Each use is logged in the console.
- Anyone who may use them can change anything a script can. Give the permission
  to trusted players only.
- A player without permission chats normally.

## Settings

`plugins/data/carve/config.sk` is written on the first start. Change it, then
`/carve reload`. A line that can't be used keeps the default and is reported in
the console with its line number. A file from an older version keeps working:
a setting it doesn't have has its default.

```
# Carve settings. Reload them with /carve reload.

# Effect commands: a chat message that starts with the token runs as one
# line of code, for example: !give player diamond
# The player needs the permission carve.effectcommands.
enable effect commands: false
effect command token: !
# Also let server operators use them, without the permission.
allow ops to use effect commands: false

# Where script balances are kept:
#   carve   Carve's own economy (saved by Carve)
#   pvault  the PVault plugin
#   auto    PVault when it is installed, else Carve's own
economy: carve

# Players with carve:admin also get script errors in chat (the console always
# gets them all).
send errors to ops: true

# The most decimals numbers show in text (0 to 10). Math and saved variables
# keep every decimal.
number accuracy: 4

# How dates show without 'formatted as'. Java-style letters, such as
# dd/MM/yyyy HH:mm, or default for yyyy-MM-dd HH:mm:ss.
date format: default

# %player% inside a variable name writes the player's UUID instead of the
# name. Old variables are not renamed by themselves: see /carve uuids.
use player UUIDs in variable names: false
```

- `send errors to ops`: online players with `carve:admin` also get script
  errors in chat, as `[Carve] file.carve:12: message`. The same file and line
  reaches a player at most once in 30 seconds, and at most 5 errors a tick,
  followed by a count of the rest. A load or reload with errors sends their
  number and the first three; whoever ran `/carve reload` already sees them.
  Errors of effect commands go to their sender only.
- `number accuracy`: the most decimals a number shows in text, from 0 to 10.
  Math, saved variables, variable names and text comparisons keep the default.
  `format number` and `formatted as` show what their pattern says. Text you
  build from a number and save keeps the rounded form.
- `date format`: how a date shows without `formatted as`.
- `economy`: where balances are kept (see [Economy](./syntax/economy#pvault)).
