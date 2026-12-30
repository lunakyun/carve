// Conditions, sections, expressions, structures and event filters that public
// Skript scripts use.
//   node tests/ingame/areas/scripts-logic.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('scripts-logic', { port: 25860 })
const NAME = 'Tester'
const SCRIPTS = fs.readdirSync(path.join(__dirname, 'scripts-logic'))
  .filter((f) => f.endsWith('.carve'))
  .map((f) => path.join(__dirname, 'scripts-logic', f))

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts: SCRIPTS })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  const loaded = await srv.waitLog(new RegExp(`\\[Carve\\] Loaded ${SCRIPTS.length} script`), 5000)
  t.check('carve loads the area scripts', !!loaded)
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|line \d+)/i.test(l))
  t.check('area scripts have no load errors', !errLine, errLine || '')
  t.check('on skript start runs', srv.lines.some((l) => l.includes('l:started')))

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1500)
  const eq = async (label, cmd, prefix, want) => {
    await sleep(100) // or the previous reply, same millisecond, counts again
    const since = Date.now()
    bot.command(cmd)
    const got = await bot.waitText(prefix, { since, ms: 8000 }).then((m) => (m ? m.text : null))
    t.check(label, got === want, got || 'no message')
  }

  for (const c of ['gamerule spawn_mobs false', 'fill -16 147 -16 16 149 16 stone']) srv.console(c)
  await sleep(1000)
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  await sleep(1500)
  bot.pos = { x: 0.5, y: 150, z: 0.5 }

  await eq('if all, if any and a condition as a section', 'lcond', 'l:cond', 'l:cond all any small')
  await eq('one condition for several values', 'llist', 'l:list', 'l:list abc')
  await eq('powers, otherwise, parsed as, block below', 'lmath', 'l:math', 'l:math 14 7 3 apple stone 5 seconds')
  await eq('a plural and a named argument', 'lnums 1, 2 and 4 hi there', 'l:nums', 'l:nums 7 hi there')
  await eq('optional argument given', 'lopt 5 word', 'l:opt', 'l:opt 5 word')
  await eq('optional argument left out', 'lopt word', 'l:opt', 'l:opt 0 word')
  await eq('for over keys and values', 'lfor', 'l:for', 'l:for a1b2')

  // ---- event filters ----
  const seen = async (label, prefix, act) => {
    const since = Date.now()
    act()
    const got = await bot.waitText(prefix, { since, ms: 6000 })
    t.check(label, !!got)
  }
  srv.console('setblock 2 150 0 oak_trapdoor')
  await sleep(800)
  await seen('right click on any trapdoor', 'l:trapdoor', () => bot.useOn(2, 150, 0, 4))
  srv.console(`give ${NAME} barrier 1`)
  await sleep(1200)
  await seen('drop of a barrier', 'l:dropped', () => bot.dropItem(true))
})
