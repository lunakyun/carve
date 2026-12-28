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

## New in 0.4

- Runs on Pumpkin 0.3.1 (Minecraft 26.4.1). It no longer loads on Pumpkin 0.2.2. [Getting started](/getting-started)
- Money is built in: `add 50 to player's balance`, saved for offline players too. [Economy](/syntax/economy)
- [Dialogs](/syntax/dialogs), [custom items](/syntax/custom-items) and [addons](/addons), new in 0.4.2.
- New installs start with example scripts, turned off until you want them.
- Scripts can end in `.sk` as well as `.carve`.

[Full changelog](/changelog)

## What it is

Carve is a plugin for [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server written in Rust. Scripts are plain `.carve` or `.sk` files in Skript-style syntax. Edit one, run `/carve reload`, and it's live. Only new commands need a restart.

It works on [hosted servers](./getting-started#hosted-servers) too, and the code is on [GitHub](https://github.com/lunakyun/carve). Coming from Skript? See [what's covered](./skript-parity).

</div>
