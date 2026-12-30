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
  const cmd = (c) => () => bot.command(c)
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
})
