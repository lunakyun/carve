---
layout: page
title: Carve
titleTemplate: Scripts for Pumpkin
sidebar: false
aside: false
editLink: false
lastUpdated: false
---

<div class="carve-home vp-doc">
<div class="carve-hero">
<div class="carve-hero-intro">
<img class="carve-hero-icon" src="/carve-icon.png" alt="Carve pumpkin icon" width="160" height="160">
<h1>Carve <span>Scripting for Pumpkin</span></h1>
<p>Skript-style scripts for Pumpkin, the Minecraft server written in Rust.</p>
</div>
<div class="carve-hero-script">

```carve
# when a player joins
on join:
    add 1 to {joins::%player%}
    if {joins::%player%} is 1:
        broadcast "%player% is new!"

command /hello [<player>]:
    description: Say hello
    trigger:
        if arg is set:
            send "%player% says hello!" to arg
        else:
            send "Hello, %player%!"
```

</div>
<div class="carve-actions">
<a class="carve-button primary" href="./getting-started">Get started</a>
<a class="carve-button" href="./reference/">Syntax reference</a>
<a class="carve-button" href="https://github.com/lunakyun/carve">GitHub</a>
</div>
</div>

<ul class="carve-points">
<li><strong>No compiling.</strong> Save a <code>.carve</code> file and run <code>/carve reload</code>. New commands need a server restart. <a href="./getting-started">Getting started</a></li>
<li><strong>Reads like Skript.</strong> Events, effects, conditions, loops, functions and variables. <a href="./skript-parity">Skript parity</a></li>
<li><strong>Errors on reload.</strong> File, line and a "did you mean" hint. A broken line is skipped and the rest still loads. <a href="./errors">Reading errors</a></li>
<li><strong>Built for Pumpkin.</strong> A WebAssembly plugin that stops runaway loops. Works on hosted servers. <a href="./getting-started#hosted-servers">Hosted servers</a></li>
</ul>

## What's new in 0.3

- **0.3.0:** Skript parity is now about 70% of core Skript
  (about 90% of what Pumpkin allows). Sounds, kick, ban, op, give, XP, ride,
  titles and teams use the plugin API instead of console commands, so no more
  `[Server: ...]` lines in chat. An action that can't be done logs a warning
  with the file and line instead of failing in silence. Variables, bounds and
  first joins now live in one `carve.redb` database.
- **0.3.1:** scripts can no longer freeze or crash the server. Commands that
  run themselves, text that doubles in a loop, runaway regexes, huge lists and
  endless waits are now stopped with an error that names the script and line.
  See [the limits](/limits#limits-that-keep-the-server-safe).
- **0.3.2:** real server scripts load. Indentation works like Skript (each
  block can use its own width or tabs), `/carve reload` shows every error, and
  `play sound ... at <location> to all players`, `on place of <block>`,
  `with priority highest`, `subtract`, `set chat format` and more are in. Lines
  that need another plugin load with a warning. See
  [lines from real Skript servers](/syntax/skript-compat).
- **0.3.3:** 15 public Skript scripts (homes, tpa, shops, chat games, server
  cores...) now load with almost no core-syntax errors: command argument types
  and defaults, `permission message:`, `message`, `player command`,
  `console command`, GUI slots with lore, `loop all offline players` and more.
  See [syntax from popular scripts](/syntax/popular-syntax).

Everything else is in the [changelog](/changelog).

## What is Carve?

Carve is a scripting plugin for [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server written in Rust. You write commands, events and small minigames in Skript-style English, and `/carve reload` puts them live without a restart.

Scripts are compiled once at load time into a flat instruction list and run by a small virtual machine inside a sandboxed WebAssembly plugin. A per-slice instruction budget stops runaway loops, and variables are saved to disk for you. If you've used Skript on Spigot or Paper, most of Carve will look familiar.

</div>
