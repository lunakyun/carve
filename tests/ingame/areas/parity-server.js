// Block entity data and other server-side values: what needs a server.
//   node tests/ingame/areas/parity-server.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('parity-server', { port: 25950 })
const NAME = 'Tester'
const DIR = path.join(__dirname, 'parity-server')

t.run(async () => {
  const scripts = fs.readdirSync(DIR).filter((f) => f.endsWith('.carve')).map((f) => path.join(DIR, f))
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the scripts', !!await srv.waitLog(/\[Carve\] Loaded \d+ script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|warning|line \d+)/i.test(l))
  t.check('no load errors or warnings', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1500)
  const texts = (since) => bot.packets.filter((p) => p.t >= since && p.name === 'system_chat' && p.data).map((p) => p.data.text)
  // Run `start` and expect each text in the chat.
  const expect = async (label, start, parts) => {
    const since = Date.now()
    start()
    const missing = []
    for (const part of parts) {
      if (!await bot.waitText(part, { since, ms: 8000 })) missing.push(part)
    }
    const got = texts(since)
    t.check(label, missing.length === 0, missing.length ? `missing ${missing.join(' ')} got ${got.join(' | ')}` : '')
    await sleep(700)
    return got
  }
  const varInt = (n) => {
    const out = []
    do { out.push((n & 0x7f) | (n > 127 ? 0x80 : 0)); n >>>= 7 } while (n)
    return Buffer.from(out)
  }
  const cmd = (c) => () => bot.command(c)
  // Packets the bot has no decoder for are not kept by it.
  const raw = []
  bot.on('packet', (p) => { if (p.name === 'commands' || p.name === 'custom_chat_completions') raw.push({ ...p, t: Date.now() }) })
  const logged = async (label, command, re) => {
    const from = srv.lines.length
    srv.console(command)
    await sleep(1200)
    const got = srv.lines.slice(from)
    t.check(label, got.some((l) => re.test(l)), got.slice(-3).join(' | '))
  }

  // ---- block entities ----
  srv.console('setblock 3 -60 3 white_banner')
  srv.console('setblock 5 -60 3 command_block')
  srv.console('setblock 7 -60 3 beehive{bees:[{entity_data:{id:"minecraft:bee"},ticks_in_hive:0,min_ticks_in_hive:100000}]}')
  srv.console('setblock 9 -60 3 suspicious_sand')
  await sleep(1500)
  await expect('banner, command block, beehive and suspicious sand are changed and read', cmd('bset'), [
    'p:red creeper banner pattern and blue flow banner pattern|', 'p1:red creeper banner pattern|',
    'c:say carved|', 'f:1,3|', 'n:1/3|', 'i:emerald|'
  ])
  await logged('the server holds the banner patterns', 'data get block 3 -60 3', /creeper.*flow/)
  await logged('the server holds the command', 'data get block 5 -60 3', /say carved/)
  await logged('the server holds the buried item', 'data get block 9 -60 3', /emerald/)
  await logged('the command block runs the new command', 'setblock 5 -59 3 redstone_block', /carved/)
  await sleep(500)
  await expect('the values are cleared again', cmd('bclear'), [
    'n:0|', 'f:none|', 'c:none|', 'i:none|', 'p:blue flow banner pattern|'
  ])

  // ---- drops, tags, display size, charge ----
  // The world is normal terrain, so make room above it.
  srv.console(`tp ${NAME} 0 150 0`)
  srv.console('fill -12 149 -12 12 149 12 stone')
  await sleep(1500)
  srv.console(`tp ${NAME} 0 150 0`)
  await sleep(1000)
  srv.console('setblock 3 150 6 stone')
  await sleep(700)
  await expect('the drops of a block, by hand and with a pickaxe', cmd('sdrops'), ['d:<none>|cobblestone|'])
  await expect('scoreboard tags are added, removed and checked', cmd('stags'), ['t:vip|', 't:has|', 't:no old|'])
  await logged('the server holds the tag', `tag ${NAME} list`, /vip/)
  await expect('display width and height are set and read', cmd('sdisplay'), ['w:3 1.5|'])
  await logged('the server holds the display width', 'data get entity @e[type=text_display,limit=1]', /width: 3/)
  srv.console('difficulty normal')
  await sleep(500)
  await expect('a creeper is charged', cmd('scharge'), ['g:charged|'])
  await logged('the server holds the charge', 'data get entity @e[type=creeper,limit=1,sort=nearest]', /powered: (1b|true)/)
  await expect('and uncharged', cmd('suncharge'), ['g:not charged|'])
  srv.console('kill @e[type=creeper]')

  // ---- sleep ----
  srv.console('setblock 3 150 9 red_bed[part=foot,facing=south]')
  srv.console('setblock 3 150 10 red_bed[part=head,facing=south]')
  srv.console(`tp ${NAME} 3.5 150 8.5`)
  await sleep(1500)
  // Pumpkin wakes the player again about a tick after a plugin put them to bed (it
  // does not count this as night), so the proof that they were in it is the bed leave.
  await expect('a player is put to sleep', cmd('ssleep'), ['z:left 150.6875|'])

  // ---- chat completions and input keys ----
  let since = Date.now()
  bot.command('schat')
  await sleep(1200)
  const custom = raw.filter((p) => p.t >= since && p.name === 'custom_chat_completions')
  t.check('the client gets the chat completion', custom.some((p) => p.buffer.toString('latin1').includes('Carvely')), `${custom.length} packets`)
  bot._input(1, true)
  bot._input(16, true)
  await sleep(700)
  await expect('the held input keys', cmd('skeys'), ['k:forward and jump|'])
  bot._input(1, false)
  bot._input(16, false)

  // ---- events ----
  srv.console(`tp ${NAME} 0 150 0`)
  await sleep(1000)
  bot.setHotbar(0)
  const give = async (item) => {
    srv.console(`clear ${NAME}`)
    await sleep(500)
    srv.console(`give ${NAME} ${item}`)
    await sleep(900)
  }
  const spawned = async (kind, command) => {
    const from = Date.now()
    if (command) command()
    await sleep(1500)
    const e = bot.packets.filter((p) => p.t >= from && p.name === 'add_entity' && p.data && p.data.type.endsWith(kind)).pop()
    return e && e.data.entityId
  }
  srv.console(`gamemode survival ${NAME}`)
  const pig = await spawned('pig', cmd('sleash'))
  await give('lead')
  since = Date.now()
  bot.interact(pig)
  await sleep(1200)
  bot.interact(pig)
  if (!await bot.waitText('u:unleashed|', { since, ms: 3000 })) {
    // The first click can be lost while the lead is still arriving; try again.
    await give('lead')
    bot.interact(pig)
    await sleep(1200)
    bot.interact(pig)
  }
  t.check('unleash reason in on unleash', !!await bot.waitText('u:unleashed|', { since, ms: 8000 }), texts(since).join(' | '))
  srv.console('kill @e[type=pig]')
  await give('egg')
  await expect('the egg in on throwing of an egg', () => bot.useItem(0, 0, 45), ['egg:', 'egg|'])
  await give('wheat 16')
  // The cows sometimes wander out of reach before they are fed, so try a few pairs.
  let bred = null
  for (let i = 0; i < 3 && !bred; i++) {
    const a = await spawned('cow', () => srv.console('summon cow 2 150 2'))
    const b = await spawned('cow', () => srv.console('summon cow 2 150 2'))
    since = Date.now()
    bot.interact(a)
    await sleep(600)
    bot.interact(b)
    // The child is not in the world yet when Pumpkin fires the event.
    bred = await bot.waitText('br:cow,cow,', { since, ms: 20000 })
    srv.console('kill @e[type=cow,x=0,y=150,z=0,distance=..30]')
    await sleep(700)
  }
  t.check('breeding mother and father', !!bred, texts(since).join(' | '))
  since = Date.now()
  srv.console(`deop ${NAME}`)
  await sleep(700)
  since = Date.now()
  srv.console(`op ${NAME}`)
  await sleep(1500)
  // Every node is still in the packet; a removed command is only missing from the root's children.
  // The root is the first node: node count, its flags, then its child count.
  const rootChildren = (buf) => {
    let o = 0
    const varint = () => { let n = 0; let shift = 0; let x; do { x = buf[o++]; n |= (x & 0x7f) << shift; shift += 7 } while (x & 0x80); return n }
    varint(); o++
    return varint()
  }
  const lists = raw.filter((p) => p.t >= since && p.name === 'commands').map((p) => rootChildren(p.buffer))
  const sent = texts(since).map((m) => /cl:(\d+)\|/.exec(m)).filter(Boolean).map((m) => Number(m[1])).pop()
  t.check('a command removed from the sent list does not reach the client',
    lists.length > 0 && lists[lists.length - 1] === sent - 1, `${lists} of ${sent}`)

  // ---- the pick block key ----
  srv.console(`deop ${NAME}`)
  srv.console(`gamemode creative ${NAME}`)
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  srv.console(`clear ${NAME}`)
  srv.console('setblock 1 150 1 bedrock')
  srv.console('setblock -1 150 1 stone')
  await sleep(1500)
  const position = (x, y, z) => {
    const b = Buffer.alloc(8)
    b.writeBigUInt64BE(BigInt.asUintN(64, (BigInt(x & 0x3ffffff) << 38n) | (BigInt(z & 0x3ffffff) << 12n) | BigInt(y & 0xfff)))
    return b
  }
  const pick = (x, y, z) => () => bot.send('pick_item_from_block', position(x, y, z), [0])
  await expect('the picked block and item', pick(-1, 150, 1), ['pick:stone stone|'])
  await sleep(600)
  await expect('the pick goes through', cmd('stool'), ['tool:stone|'])
  srv.console(`clear ${NAME}`)
  await sleep(600)
  await expect('a pick that gets cancelled is still announced', pick(1, 150, 1), ['pick:bedrock bedrock|'])
  await sleep(600)
  since = Date.now()
  bot.command('stool')
  await sleep(1000)
  const held = texts(since).find((m) => m.startsWith('tool:'))
  t.check('a cancelled pick gives nothing', !!held && !held.includes('bedrock'), held || 'no reply')
  const cow = await spawned('cow', () => srv.console('summon cow 1 150 2'))
  await expect('the picked entity', () => bot.send('pick_item_from_entity', varInt(cow), [0]), ['pick:cow|'])
})
