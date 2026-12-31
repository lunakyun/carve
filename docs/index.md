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

## New in 0.5

- Health and damage count in hearts, like in Skript. Halve those numbers in older scripts. [Health and food](/syntax/health-food)
- Carve talks to [other plugins](/plugins): groups, placeholders, holograms, skins, logins and money.
- GUIs with the syntax of skript-gui: layouts, pages and click code. [GUIs](/syntax/gui)
- Much more Skript syntax works now. [What's covered](/skript-parity)
- Runs on Pumpkin 0.3.1 (Minecraft 26.4.1). [Getting started](/getting-started)

[Full changelog](/changelog)

## What it is

Carve is a plugin for [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), the Minecraft server written in Rust. Scripts are plain `.carve` or `.sk` files in Skript-style syntax. Edit one, run `/carve reload`, and it's live. New commands too.

It works on [hosted servers](./getting-started#hosted-servers) too, and the code is on [GitHub](https://github.com/lunakyun/carve). Coming from Skript? See [what's covered](./skript-parity).

</div>
