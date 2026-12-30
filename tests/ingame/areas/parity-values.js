// Damage sources, equippable components, config nodes, text components and
// item values: what needs a server.
//   node tests/ingame/areas/parity-values.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('parity-values', { port: 25940 })
const NAME = 'Tester'
const DIR = path.join(__dirname, 'parity-values')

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
  // Say `command` (or run it on the console) and expect each text.
  const expect = async (label, start, parts) => {
    const since = Date.now()
    start()
    const missing = []
    for (const part of parts) {
      if (!await bot.waitText(part, { since, ms: 8000 })) missing.push(part)
    }
    const got = bot.packets.filter((p) => p.t >= since && p.name === 'system_chat' && p.data).map((p) => p.data.text)
    t.check(label, missing.length === 0, missing.length ? `missing ${missing.join(' ')} got ${got.join(' | ')}` : '')
    await sleep(700)
    return got
  }
  const cmd = (c) => () => bot.command(c)
  const con = (c) => () => srv.console(c)

  // ---- damage sources ----
  srv.console(`gamemode survival ${NAME}`)
  srv.console('difficulty normal')
  await sleep(500)
  await expect('a custom source sets the damage type of a hit', cmd('dzap'), ['d:built magic', 'ds:magic:0', 'ds:direct'])
  await expect('damage x with a new source', cmd('dfall'), ['ds:fall:0', 'ds:direct'])
  srv.console(`execute at ${NAME} run summon pig ~3 ~ ~ {NoAI:1b}`)
  await sleep(1000)
  await expect('a source hurts an entity', cmd('dpig'), ['ds:lava:0.1'])
  srv.console(`execute at ${NAME} run summon zombie ~-3 ~ ~ {NoAI:1b}`)
  srv.console(`execute at ${NAME} run summon skeleton ~ ~ ~6 {NoAI:1b}`)
  await sleep(1500)
  await expect('causing and direct entity of an indirect hit',
    con(`damage ${NAME} 1 minecraft:arrow by @e[type=zombie,limit=1] from @e[type=skeleton,limit=1]`),
    ['ds:arrow:0.1', 'ds:indirect', 'ds:scales', 'ds:causing skeleton direct zombie', 'ds:has location'])
  srv.console('kill @e[type=!player]')
  srv.console(`gamemode creative ${NAME}`)
  await sleep(500)
})
