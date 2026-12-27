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
<div class="carve-top">
<div class="carve-intro">
<h1>Carve</h1>
<p class="carve-tag">The scripting language for Pumpkin servers.</p>
<div class="carve-actions">
<a class="carve-button primary" href="./getting-started">Get started</a>
<a class="carve-button" href="./reference/">Syntax</a>
</div>
</div>
<ClientOnly><TryCarve /><template #fallback><div class="carve-wait"></div></template></ClientOnly>
</div>

## New in 0.3

- Homes, tpa, shops and chat games from 15 public Skript scripts load with almost no syntax errors. [What works](/syntax/popular-syntax)
- Scripts that loop forever or grow too big get stopped, with the script and line named. [Limits](/limits#limits-that-keep-the-server-safe)
- Titles, sounds, XP and teams no longer leave `[Server: ...]` lines in chat.

[Full changelog](/changelog)

## What it is

Carve is a plugin for [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server written in Rust. Scripts are plain `.carve` files in Skript-style syntax. Edit one, run `/carve reload`, and it's live. Only new commands need a restart.

It works on [hosted servers](./getting-started#hosted-servers) too, and the code is on [GitHub](https://github.com/lunakyun/carve). Coming from Skript? See [what's covered](./skript-parity).

</div>
