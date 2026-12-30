// The missing halves of older properties: what needs a server.
//   node tests/ingame/areas/parity-finish.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('parity-finish', { port: 25960 })
const NAME = 'Tester'
const DIR = path.join(__dirname, 'parity-finish')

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
  const cmd = (c) => () => bot.command(c)
  const logged = async (label, command, re) => {
    const from = srv.lines.length
    srv.console(command)
    await sleep(1200)
    const got = srv.lines.slice(from)
    t.check(label, got.some((l) => re.test(l)), got.slice(-3).join(' | '))
  }

  const spawned = async (kind, command) => {
    const from = Date.now()
    command()
    await sleep(1500)
    const e = bot.packets.filter((p) => p.t >= from && p.name === 'add_entity' && p.data && p.data.type.endsWith(kind)).pop()
    return e && e.data.entityId
  }

  // The world is normal terrain, so make room above it.
  srv.console(`tp ${NAME} 0 150 0`)
  srv.console('fill -12 149 -12 12 149 12 stone')
  await sleep(1500)
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  srv.console(`gamemode survival ${NAME}`)
  await sleep(1000)

  // ---- any entity ----
  const panda = await spawned('panda', cmd('fspawn'))
  srv.console('damage @e[type=panda,limit=1] 1 minecraft:fall')
  await sleep(1000)
  await expect('a mob hurt by nobody has a cause and no attacker', cmd('fhit'), ['h:fall|<none>|'])
  srv.console(`tp ${NAME} 2.5 150 0.5`)
  await sleep(1000)
  bot.attack(panda)
  await sleep(1000)
  await expect('a mob knows who hit it', cmd('fhit'), [`h:player_attack|${NAME}|`])
  await expect('the last damage and its cause can be changed', cmd('fcause'), ['hc:fire_tick|', 'hd:3|'])
  await expect('time lived and max freeze time', cmd('flived'), ['l:ok|', 'm:7 seconds|', 'l2:ok|'])
  await expect('passengers are added, removed and cleared', cmd('friders'), ['r1:chicken|', 'r:1|', `r2:${NAME}|`, 'r3:0|'])
  await expect('potion effects of a mob', cmd('feffects'), ['e:2|', 'e1:2|', 'e2:haste|', 'e3:0|'])
  await expect('data on a mob and a block', cmd('fdata'), ['d:5 2|', 'd1:boss and home|here|block|', 'd2:yes|', 'd3:boss|'])
  await expect('worlds and entities from a uuid, a turned location', cmd('fuuid'), ['|panda|', `u1:${NAME}|`, 'u2:90|'])
  srv.console('setblock 4 150 4 chest')
  await sleep(700)
  await expect('the loot table of a chest', cmd('floot'), ['t:minecraft:chests/simple_dungeon|77|', 't1:yes|'])
  await logged('the server holds the loot table', 'data get block 4 150 4', /LootTable.*simple_dungeon/)
  await expect('and it is taken away, loot contexts hold entities', cmd('flootoff'), ['t2:gone|', `t3:panda|${NAME}|`])
  await expect('the item of a dropped item', cmd('fitem'), ['i:3 diamond|', 'i1:emerald|'])

  // ---- items in slots, worn and held ----
  await expect('parts of an item in a slot', cmd('islot'),
    ['s:1.5, 2 and blade|hide enchants and hide dye|', 's1:minecraft:stick|300|epic|', 's2:yes|'])
  await logged('the server has them', `data get entity ${NAME} Inventory`, /item_model.*stick/)
  await expect('and they are taken off again', cmd('islot2'), ['s3:0|0|<none>|1561|', 's4:yes|'])
  await expect('colour and tooltip of a worn helmet', cmd('iwear'), ['w:#b02e26|', 'w1:yes|', 'w2:<none>|', 'w3:yes|'])
  await expect('parts of the held item', cmd('iheld'), ['t:hide attributes|300|', 't1:yes|', 't2:yes|', 't3:yes|', 't4:0|'])
  await expect('potion effects of an item', cmd('ipotion'), ['p:2|2|', 'p1:1|'])
  await expect('owner and texture of a head', cmd('iskull'), [`k:${NAME}|`, 'k1:abc123|<none>|'])

  // ---- block data and mob data ----
  for (const [x, b] of [[6, 'oak_sign'], [7, 'spawner'], [8, 'player_head'], [9, 'white_banner'], [10, 'red_wool'], [11, 'blue_candle[candles=3]']]) {
    srv.console(`setblock ${x} 150 6 ${b}`)
  }
  await sleep(1000)
  await expect('the lines of a sign', cmd('bsign'), ['g:Hello there||last|', 'g1:behind|4|', 'g2:|last|'])
  await logged('the server holds the sign text', 'data get block 6 150 6', /behind/)
  await expect('what a spawner spawns', cmd('bspawner'), ['n:zombie|', 'n1:pig|'])
  await expect('owner and texture of a placed head', cmd('bskull'), [`o:${NAME}|`, 'o1:abc123|'])
  await expect('colours of blocks', cmd('bcolour'), ['c:#b02e26|#f9fffe|', 'c1:blue wool|yellow banner|yellow candle|'])
  await expect('drops of several blocks', cmd('bdrops'), ['r:2|', 'r1:blue wool|'])
  await expect('colours of a sheep, a shulker and a text display', cmd('mcolour'), ['q:#f9fffe|#3c44aa|', 'q1:#80c71f|', 'q2:#102030|', 'q3:#000000|'])
  await expect('what a mob wears', cmd('mgear'), ['z:iron helmet|golden boots|hide enchants|', 'z1:air, air, air and air|'])
  await expect('level, experience and profession of a villager', cmd('mvillager'), ['v:3|25|', 'v1:librarian|', 'v2:none|'])
})
