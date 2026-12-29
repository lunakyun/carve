// Syntax rechecked on Pumpkin 0.3.1 (see docs/skript-parity.md).
//   node tests/ingame/areas/recheck.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('recheck', { port: 25840 })
const NAME = 'Tester'
const SCRIPTS = fs.readdirSync(path.join(__dirname, 'recheck'))
  .filter((f) => f.endsWith('.carve'))
  .map((f) => path.join(__dirname, 'recheck', f))

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts: SCRIPTS })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  const loaded = await srv.waitLog(new RegExp(`\\[Carve\\] Loaded ${SCRIPTS.length} script`), 5000)
  t.check('carve loads the area scripts', !!loaded)
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|line \d+)/i.test(l))
  t.check('area scripts have no load errors', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  bot.on('packet', (p) => { if (p.name === 'disconnect' && p.data) console.log(`kicked: ${p.data.text}`) })
  const raw = []
  bot.on('packet', (p) => { if (['level_event', 'block_event', 'set_held_slot', 'set_entity_link'].includes(p.name)) raw.push(p) })

  const text = (since, prefix, ms = 6000) => bot.waitText(prefix, { since, ms }).then((m) => (m ? m.text : null))
  const run = async (cmd, prefix, ms = 8000) => {
    const since = Date.now()
    bot.command(cmd)
    return text(since, prefix, ms)
  }
  const eq = async (label, cmd, prefix, want) => {
    const got = await run(cmd, prefix)
    t.check(label, got === want, got || 'no message')
  }
  // A console command and the first new log line matching `re`.
  const ask = async (cmd, re, ms = 4000) => {
    const from = srv.lines.length
    srv.console(cmd)
    for (let i = 0; i < ms / 100; i++) {
      const hit = srv.lines.slice(from).find((l) => re.test(l))
      if (hit) return hit
      await sleep(100)
    }
    return null
  }

  for (const c of ['gamerule spawn_monsters false', 'gamerule spawn_mobs false', 'time set midnight']) srv.console(c)
  await sleep(1000)
  srv.console('fill -16 149 -16 16 149 16 stone')
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  await sleep(1500)
  bot.pos = { x: 0.5, y: 150, z: 0.5 }

  // ---- mobs ----
  await eq('spawn a cow', 'rzombie', 'r:zombie', 'r:zombie')
  await eq('make a mob left handed', 'rhand', 'r:hand', 'r:hand')
  await sleep(500)
  const hand = await ask('data get entity @e[type=cow,x=3.5,y=150,z=3.5,distance=..2,limit=1] LeftHanded', /entity data|LeftHanded|1b|0b/i)
  t.check('the cow reads back left handed', !!hand && /1b|: 1\b/.test(hand), hand || 'no reply')
  let leashAt = Date.now()
  await eq('leash a mob', 'rleash', 'r:leash', 'r:leash')
  await sleep(2000)
  t.check('the client gets the lead', raw.some((p) => p.name === 'set_entity_link' && p.t >= leashAt && p.buffer.readInt32BE(4) === bot.entityId))
  await eq('potion effects on a mob', 'rmobfx', 'r:mobfx', 'r:mobfx')
  await sleep(500)
  await eq('a mob is poisoned and has speed', 'rmobcheck', 'r:mobcheck', 'r:mobcheck yes yes')
  await eq('cure and remove from a mob', 'rmobcure', 'r:mobcure', 'r:mobcure')
  await sleep(500)
  await eq('the mob effects are gone', 'rmobcheck', 'r:mobcheck', 'r:mobcheck no no')
  await eq('last damage of a mob, read and set', 'rdamage', 'r:damage', 'r:damage 2 7')

  // ---- scoreboard tags, ambient, version, facing ----
  await eq('tag the player', 'rtags', 'r:tags', 'r:tags')
  await sleep(500)
  await eq('has scoreboard tag', 'rtagcheck', 'r:tagcheck', 'r:tagcheck yes yes')
  await eq('apply an ambient effect', 'rambient', 'r:ambient', 'r:ambient')
  await sleep(500)
  await eq('the effect is ambient', 'rambientcheck', 'r:ambientcheck', 'r:ambientcheck yes')
  await eq('running minecraft', 'rversion', 'r:version', 'r:version yes')
  bot.look(90, 0)
  await sleep(500)
  const facing = await run('rfacing', 'r:facing')
  t.check('facing of a mob, a player and a block', /^r:facing (north|south|east|west) west west$/.test(facing || ''), facing || 'no message')

  // ---- blocks and world ----
  await eq('update a block', 'rupdate', 'r:update', 'r:update')
  const lamp = await ask('execute if block -3 150 -3 minecraft:redstone_lamp[lit=true] run say LAMPLIT', /LAMPLIT/)
  t.check('the block was updated to the new state', !!lamp)
  await eq('disable pvp', 'rpvp off', 'r:pvp', 'r:pvp off')
  const off = await ask('gamerule pvp', /(?<!r)pvp\b.*(true|false)/i)
  t.check('pvp is off', !!off && /false/i.test(off), off || 'no reply')
  await eq('enable pvp', 'rpvp on', 'r:pvp', 'r:pvp on')
  const on = await ask('gamerule pvp', /(?<!r)pvp\b.*(true|false)/i)
  t.check('pvp is on', !!on && /true/i.test(on), on || 'no reply')
  let since = Date.now()
  await eq('ring a bell', 'rring', 'r:ring', 'r:ring')
  await sleep(500)
  t.check('the client gets the bell block event', raw.some((p) => p.name === 'block_event' && p.t >= since && p.buffer[8] === 1 && p.buffer[9] === 2))
  since = Date.now()
  await eq('play game effects', 'rgame', 'r:game', 'r:game')
  await sleep(500)
  const events = raw.filter((p) => p.name === 'level_event' && p.t >= since).map((p) => `${p.buffer.readInt32BE(0)}:${p.buffer.readInt32BE(12)}`)
  t.check('the client gets bone meal and smoke events', events.includes('1505:15') && events.includes('2000:1') && events.some((e) => e.startsWith('2014:')), events.join(' '))
  await eq('furnace slots', 'rfurnace', 'r:furnace ', 'r:furnace 3 dirt|coal')
  await eq('set the hotbar slot', 'rhotbar', 'r:hotbar', 'r:hotbar 4')
  t.check('the client gets the new held slot', raw.some((p) => p.name === 'set_held_slot' && p.buffer[p.buffer.length - 1] === 4))
  const emptied = await text(since, 'r:furnace2')
  t.check('the fuel slot is emptied', emptied === 'r:furnace2 air' || emptied === 'r:furnace2 <none>', emptied || 'no message')
  await eq('set a beacon effect', 'rbeacon', 'r:beacon', 'r:beacon speed')
  await eq('rotate a quaternion around a local axis', 'rquat', 'r:quat', 'r:quat w: 0, x: 0, y: 1, z: 0')

  // ---- interaction and item display ----
  since = Date.now()
  await eq('interaction size', 'rinteraction', 'r:interaction', 'r:interaction 1.5 2')
  const box = [...bot.entities.entries()].filter(([, d]) => Math.abs(d.z - 2.5) < 0.1 && Math.abs(d.x - 0.5) < 0.1).pop()
  if (box) {
    bot.interact(box[0])
    await sleep(500)
    bot.attack(box[0])
    await sleep(500)
    await eq('last player to interact and attack', 'rclicker', 'r:clicker', `r:clicker ${NAME}|${NAME}`)
  } else t.check('the client sees the interaction', false)
  await eq('item display transform and rotation', 'rdisplay', 'r:display', 'r:display fixed')
  const rot = await ask('data get entity @e[type=item_display,limit=1] transformation.left_rotation', /entity data|0\.70/i)
  t.check('the display is rotated', !!rot && /0\.70/.test(rot), rot || 'no reply')

  // ---- item pickup ----
  await eq('forbid picking up', 'rnopick', 'r:nopick', 'r:nopick')
  srv.console(`clear ${NAME}`)
  srv.console('summon item 0.5 150 0.5 {Item:{id:"minecraft:diamond",count:1},PickupDelay:0s}')
  await sleep(2500)
  const kept = await ask('execute if entity @e[type=item,limit=1] run say ITEMLEFT', /ITEMLEFT/)
  t.check('a forbidden player does not pick the item up', !!kept)
  await eq('allow picking up', 'rpick', 'r:pick', 'r:pick')
  // The item may have slid: stand on it.
  srv.console(`execute at @e[type=item,limit=1] run tp ${NAME} ~ ~ ~`)
  await sleep(3000)
  const gone = await ask('execute unless entity @e[type=item,nbt={Item:{id:"minecraft:diamond"}}] run say NOITEM', /NOITEM/)
  t.check('an allowed player picks it up', !!gone)

  srv.console(`tp ${NAME} 0.5 150 0.5`)
  await sleep(700)

  // ---- chat ----
  since = Date.now()
  bot.command('rsay')
  const said = await text(since, 'hello')
  t.check('make say shows as chat', !!said && said.startsWith(`<${NAME}> hello`), said || 'no message')
  t.check('a leading slash runs a command', (await text(since, 'r:version')) === 'r:version yes')

  // ---- unknown command ----
  since = Date.now()
  bot.command('rnothing')
  t.check('the unknown command message is replaced', (await text(since, 'r:custom')) === 'r:custom reply')
  await sleep(500)
  const unknown = () => bot.packets.filter((p) => p.t >= since && p.name === 'system_chat').map((p) => p.data.text)
  t.check('the server message is hidden', !unknown().some((x) => /unknown|command\.|<--/i.test(x)), JSON.stringify(unknown()))
  since = Date.now()
  bot.command('rsilent')
  t.check('unknown command can be cancelled', (await text(since, 'r:silenced')) === 'r:silenced')
  await sleep(500)
  t.check('nothing else is sent', unknown().length === 1, JSON.stringify(unknown()))
  since = Date.now()
  bot.command('rother')
  t.check('other unknown commands keep the server reply', !!await text(since, 'command'), JSON.stringify(unknown()))

  // ---- stop using item ----
  srv.console(`item replace entity ${NAME} weapon.mainhand with spyglass`)
  bot.setHotbar(0)
  await sleep(300)
  srv.console(`item replace entity ${NAME} weapon.mainhand with spyglass`)
  await sleep(700)
  since = Date.now()
  bot.useItem()
  await sleep(600)
  // 26.4 wire id of "release use item".
  bot.send('player_action', Buffer.from([6]), Buffer.alloc(8), Buffer.from([0]), Buffer.from([0]))
  const stopped = await text(since, 'r:stop')
  t.check('on stop using item', !!stopped && /spyglass/.test(stopped), stopped || 'no message')

  // ---- stonecutter ----
  srv.console('setblock 1 150 0 stonecutter')
  srv.console(`item replace entity ${NAME} weapon.mainhand with air`)
  await sleep(700)
  since = Date.now()
  bot.useOn(1, 150, 0, 1)
  const opened = await bot.waitPacket('open_screen', () => true, 4000, since)
  t.check('the stonecutter opens', !!opened)
  bot.send('container_button_click', Buffer.from([bot.window.id, 0]))
  t.check('on stonecutting', (await text(since, 'r:stonecutting')) === 'r:stonecutting')
  bot.closeContainer()

  // ---- mob events ----
  since = Date.now()
  srv.console('summon slime 5.5 150 -5.5 {Size:1,NoAI:1b}')
  await sleep(700)
  srv.console('kill @e[type=slime]')
  t.check('on slime split', !!await text(since, 'r:split'))
  srv.console('kill @e[type=slime]')
  since = Date.now()
  srv.console('summon area_effect_cloud 8.5 150 8.5 {Radius:3f,Duration:200,WaitTime:0,potion_contents:{custom_effects:[{id:"minecraft:speed",duration:200}]}}')
  srv.console('summon cow 8.5 150 8.5 {NoAI:1b}')
  const cloud = await text(since, 'r:cloud', 6000)
  t.check('on area cloud effect with affected entities', /^r:cloud .*cow/i.test(cloud || ''), cloud || 'no message')
  since = Date.now()
  srv.console('fill -12 150 -12 -8 150 -8 air')
  srv.console('summon piglin -10.5 150 -10.5 {IsImmuneToZombification:1b,CannotHunt:1b}')
  await sleep(700)
  srv.console('summon item -10.5 150 -10.5 {Item:{id:"minecraft:gold_ingot",count:1},PickupDelay:0s}')
  const barter = await text(since, 'r:barter', 20000)
  t.check('on piglin barter', !!barter)
  await sleep(700)
  const drop = await ask('execute if entity @e[type=item,nbt={Item:{id:"minecraft:emerald"}}] run say EMERALDS', /EMERALDS/)
  t.check('changed barter drops are thrown', !!drop)
})
