// Syntax added after the 0.4 gap audit: entity clicks, player speeds, flight
// mode, no damage ticks, state checks and the hotbar button.
//   node tests/ingame/areas/gaps.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { Reader, nameOf, asset } = require('../lib/proto.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('gaps', { port: 25730 })
const NAME = 'Tester'
const SCRIPTS = fs.readdirSync(path.join(__dirname, 'gaps'))
  .filter((f) => f.endsWith('.carve'))
  .map((f) => path.join(__dirname, 'gaps', f))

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

  // Run a command and wait for the chat line starting with `prefix`.
  const run = async (cmd, prefix, ms = 8000) => {
    const since = Date.now()
    bot.command(cmd)
    const m = await bot.waitText(prefix, { since, ms })
    return m ? m.text : null
  }
  const text = (since, prefix, ms = 4000) => bot.waitText(prefix, { since, ms }).then((m) => (m ? m.text : null))
  const eq = async (label, cmd, prefix, want) => {
    const got = await run(cmd, prefix)
    t.check(label, got === want, got || 'no message')
  }

  srv.console('gamerule spawn_monsters false')
  srv.console('gamerule spawn_mobs false')
  srv.console('time set midnight')
  await sleep(1000)

  // ---- speeds and flight mode ----
  let s = Date.now()
  await eq('set walk and fly speed', 'gspeed', 'g:speed', 'g:speed 0.4 0.3')
  const attr = await bot.waitPacket('update_attributes', (d) => d.entityId === bot.entityId && d.attributes.movement_speed, 4000, s)
  t.check('the client gets the new movement speed', !!attr && Math.abs(attr.attributes.movement_speed.value - 0.2) < 1e-6, attr ? String(attr.attributes.movement_speed.value) : 'no update_attributes')
  const ab = await bot.waitPacket('player_abilities', (d) => Math.abs(d.flySpeed - 0.15) < 1e-6, 4000, s)
  t.check('the client gets the new fly speed', !!ab)
  await eq('add and remove speed', 'gspeedadd', 'g:speedadd', 'g:speedadd 0.6 0.2')
  await eq('reset speed', 'gspeedreset', 'g:speedreset', 'g:speedreset 0.2 0.1')
  s = Date.now()
  await eq('set flight mode', 'gflight', 'g:flight', 'g:flight true')
  t.check('flight mode allows flying', !!await bot.waitPacket('player_abilities', (d) => d.allowFlying && !d.flying, 4000, s))
  await eq('flight mode off', 'gflightoff', 'g:flightoff', 'g:flightoff false')

  // ---- tab completion ----
  // The reply packet: id, range start, range length, then each text.
  const suggestions = []
  bot.on('packet', (p) => {
    if (p.name !== 'command_suggestions') return
    const r = new Reader(p.buffer)
    r.varint(); r.varint(); r.varint()
    const n = r.varint()
    const out = []
    for (let i = 0; i < n; i++) { out.push(r.str()); r.opt(() => r.component()) }
    suggestions.push(out.sort().join(','))
  })
  const complete = async (line) => {
    const before = suggestions.length
    bot.suggest(line)
    for (let i = 0; i < 60 && suggestions.length === before; i++) await sleep(50)
    return suggestions.length > before ? suggestions[before] : 'no reply'
  }
  const tabs = async (label, line, want) => {
    const got = await complete(line)
    t.check(label, got === want, got)
  }
  await tabs('suggestions for the first argument', '/gwarp ', 'home,hub,shop')
  await tabs('suggestions are filtered by what is typed', '/gwarp h', 'home,hub')
  await tabs('second argument depends on the first', '/gwarp home ', 'home go,home set')
  await tabs('second argument, other first', '/gwarp hub ', 'hub there')
  await tabs('on tab complete of a command', '/gskb ', 'alpha,delta,gamma')
  let replies = 0
  for (let i = 0; i < 40; i++) {
    const before = suggestions.length
    bot.suggest('/gwarp h')
    if (i % 5 === 0) bot.command('gskb x')
    await sleep(30)
    replies += suggestions.length - before
  }
  await sleep(2000)
  t.check('many requests in a row leave the server running', (await run('gskb ok', 'g:skb')) === 'g:skb ok', `${replies} replies early`)
  srv.console('gwarp h')
  await tabs('and completion still answers', '/gwarp sh', 'shop')

  // ---- particle data ----
  // Raw packet: particle id, its data, then 50 bytes of flags and positions,
  // the count (one byte here) and the randomization mode.
  const parts = []
  bot.on('packet', (p) => {
    if (p.name !== 'level_particles') return
    const r = new Reader(p.buffer)
    r.varint()
    parts.push({ particle: p.data.particle, data: p.buffer.subarray(r.o, p.buffer.length - 52).toString('hex') })
  })
  await run('gpart', 'g:parts')
  await sleep(500)
  const drawn = (name, n) => (parts.filter((p) => p.particle === name)[n || 0] || {}).data || 'none'
  const part = (label, name, re, n) => t.check(label, re.test(drawn(name, n)), drawn(name, n))
  part('dust carries its color and size', 'dust', /^ff0a141e40000000$/)
  part('dustOption sends the same data', 'dust', /^ff[0-9a-f]{6}3f800000$/, 1)
  part('dust transition carries two colors', 'dust_color_transition', /^ffff5555ff5555ff3f800000$/)
  const state = drawn('block')
  const stateId = state === 'none' ? -1 : new Reader(Buffer.from(state, 'hex')).varint()
  t.check('block particle carries the block state', nameOf('block_state', stateId) === 'oak_planks', `${state} ${nameOf('block_state', stateId)}`)
  const items = asset('items.json')
  const itemHex = drawn('item')
  const itemId = itemHex === 'none' ? -1 : new Reader(Buffer.from(itemHex, 'hex')).varint()
  t.check('item particle carries the item', itemId === items.diamond.id && itemHex.endsWith('010000'), itemHex)
  part('entity effect carries its color', 'entity_effect', /^ff[0-9a-f]{6}$/)
  t.check('the server keeps the player online', (await run('gpart', 'g:parts')) === 'g:parts')
  await run('gpartbad', 'g:partbad')
  t.check('an unknown block names script and line', !!(await srv.waitLog(/particles\.carve:\d+.*unknown block or item/, 3000)))

  // ---- item tooltips ----
  // tooltip_display is component 18: split lines, whole-tooltip flag, then the hidden
  // component ids (13 is enchantments).
  const slots = []
  bot.on('packet', (p) => {
    if (['set_player_inventory', 'container_set_slot', 'container_set_content'].includes(p.name)) slots.push(p.buffer.toString('hex'))
  })
  await run('gtip', 'g:tip')
  await sleep(1500)
  t.check('an item given without tooltip hides it', slots.some((h) => h.includes('12010100')))
  t.check('item flags hide the enchantments line', slots.some((h) => h.includes('120100010d')))
  t.check('and the player stays online', (await run('gtip', 'g:tip')) === 'g:tip')

  // ---- entity values ----
  // Each command sends what it reads back from the server.
  const seen = []
  bot.on('packet', (p) => {
    if (p.name === 'system_chat' && String(p.data.text || '').startsWith('g:')) seen.push(p.data.text)
  })
  const values = async (command, wants) => {
    const from = seen.length
    bot.command(command)
    for (let i = 0; i < 80 && seen.length < from + wants.length; i++) await sleep(50)
    for (let i = 0; i < wants.length; i++) t.check(`${command}: ${wants[i]}`, seen[from + i] === wants[i], seen[from + i])
  }
  await values('gage', ['g:age -24000', 'g:age2 -23000'])
  await values('gsize', ['g:size 3', 'g:size2 5'])
  await values('gcharge', ['g:charged yes', 'g:uncharged yes'])
  await values('gowner', [`g:owner ${NAME}`, 'g:noowner <none>'])
  await values('gitem', ['g:delay 10 seconds', 'g:item diamond', 'g:item2 emerald'])
  await values('gdisplay', [
    'g:disp center 2.5 1.5 0.5',
    'g:disp2 0.1 seconds | 0.2 seconds | 0.05 seconds',
    'g:disp3 #ff5555 7 3 x: 1, y: 2, z: 3',
    'g:disp4 fixed'
  ])
  await values('gwrong', ['g:wrong'])
  t.check('a value an entity does not have names script and line', !!(await srv.waitLog(/entities\.carve:\d+.*entity size/, 3000)))

  // ---- entity clicks ----
  s = Date.now()
  await run('gzombie', 'g:zombie')
  const z = await bot.waitPacket('add_entity', (d) => d.type === 'zombie', 5000, s)
  t.check('zombie spawned', !!z)
  if (!z) return
  await sleep(1000)
  s = Date.now()
  bot.attack(z.entityId)
  t.check('on left click on zombie', (await text(s, 'g:attack')) === 'g:attack zombie')
  t.check('on click on zombie runs for a left click', !!await text(s, 'g:any'))
  t.check('on right click does not run for a left click', !await text(s, 'g:use', 500))
  await sleep(1500)
  const hurt = await run('ghealth', 'g:health')
  t.check('the attack does damage', !!hurt && parseFloat(hurt.split(' ')[1]) < 20, hurt || 'no message')
  s = Date.now()
  bot.interact(z.entityId)
  t.check('on right click on a zombie', (await text(s, 'g:use')) === 'g:use zombie')
  await sleep(500)
  s = Date.now()
  bot.interact(z.entityId)
  bot.interact(z.entityId, { hand: 1 })
  await sleep(1000)
  const uses = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= s && p.data && p.data.text === 'g:use zombie').length
  t.check('one right click with both hands runs once', uses === 1, `${uses} runs`)
  s = Date.now()
  bot.interact(z.entityId)
  t.check('on click on zombie runs for a right click', !!await text(s, 'g:any'))
  t.check('on left click does not run for a right click', !await text(s, 'g:attack', 500))
  await run('gcancel on', 'g:cancel')
  const before = await run('ghealth', 'g:health')
  s = Date.now()
  bot.attack(z.entityId)
  t.check('cancelled attack still runs the trigger', !!await text(s, 'g:attack'))
  await sleep(1000)
  const after = await run('ghealth', 'g:health')
  t.check('cancel event stops the attack damage', before === after, `${before} then ${after}`)
  await run('gcancel off', 'g:cancel')

  // ---- no damage ticks ----
  await eq('set no damage ticks', 'gnodamage', 'g:ticks', 'g:ticks true')
  const b2 = await run('ghealth', 'g:health')
  bot.attack(z.entityId)
  await sleep(1000)
  const a2 = await run('ghealth', 'g:health')
  t.check('no damage ticks stop a hit', b2 === a2, `${b2} then ${a2}`)
  await eq('set no damage time', 'gnodamagetime', 'g:time', 'g:time true')
  await eq('reset no damage ticks', 'gnodamagereset', 'g:ticksreset', 'g:ticksreset 0')
  bot.attack(z.entityId)
  await sleep(1000)
  const a3 = await run('ghealth', 'g:health')
  t.check('after the reset a hit lands again', a3 !== a2, `${a2} then ${a3}`)

  // ---- state checks ----
  await eq('no state by default', 'gstate', 'g:state', 'g:state')
  srv.console(`item replace entity ${NAME} weapon.mainhand with shield`)
  await sleep(1000)
  bot.useItem()
  await sleep(1500)
  const blocking = await run('gstate', 'g:state')
  t.check('player is blocking with a shield', blocking === 'g:state blocking defending', blocking || 'no message')
  bot.send('player_action', [6], Buffer.alloc(8), [0], [0]) // release use item
  await sleep(500)
  srv.console(`item replace entity ${NAME} weapon.mainhand with air`)
  await sleep(500)
  await eq('not blocking once the shield is down', 'gstate', 'g:state', 'g:state')

  const x = Math.floor(bot.pos.x) + 3
  const y = Math.floor(bot.pos.y) + 4
  const zz = Math.floor(bot.pos.z)
  srv.console(`setblock ${x + 1} ${y} ${zz} stone`)
  srv.console(`setblock ${x + 1} ${y + 1} ${zz} stone`)
  srv.console(`setblock ${x} ${y} ${zz} ladder[facing=west]`)
  srv.console(`setblock ${x} ${y + 1} ${zz} ladder[facing=west]`)
  srv.console(`tp ${NAME} ${x + 0.5} ${y + 0.5} ${zz + 0.5}`)
  await sleep(1000)
  bot.moveTo(x + 0.5, y + 0.6, zz + 0.5, false)
  await sleep(500)
  const climbing = await run('gstate', 'g:state')
  t.check('player is climbing on a ladder', !!climbing && climbing.includes('climbing'), climbing || 'no message')

  // ---- sleeping ----
  srv.console('kill @e[type=zombie]')
  srv.console(`tp ${NAME} ${x - 4}.5 ${y} ${zz}.5`)
  await sleep(1000)
  const bx = x - 4
  srv.console(`setblock ${bx} ${y - 1} ${zz} stone`)
  srv.console(`setblock ${bx} ${y - 1} ${zz + 1} stone`)
  srv.console(`setblock ${bx} ${y - 1} ${zz + 2} stone`)
  srv.console(`setblock ${bx} ${y} ${zz + 1} red_bed[part=foot,facing=south]`)
  srv.console(`setblock ${bx} ${y} ${zz + 2} red_bed[part=head,facing=south]`)
  srv.console('time set midnight')
  await sleep(1000)
  bot.useOn(bx, y, zz + 1, 1)
  await sleep(1000)
  const asleep = await run('gstate', 'g:state')
  t.check('player is sleeping in a bed', !!asleep && asleep.includes('sleeping'), asleep || 'no message')

  // ---- hotbar button ----
  s = Date.now()
  bot.command('gmenu')
  await bot.waitPacket('open_screen', () => true, 5000, s)
  await sleep(700)
  s = Date.now()
  bot.clickSlot(0, { button: 4, mode: 2 })
  const hb = await text(s, 'g:hotbar')
  t.check('hotbar button of a number key click', hb === 'g:hotbar 4', hb || 'no message')
  await sleep(1000)
  s = Date.now()
  bot.clickSlot(0)
  const hb2 = await text(s, 'g:hotbar')
  t.check('hotbar button of a plain click', hb2 === 'g:hotbar -1', hb2 || 'no message')
})
