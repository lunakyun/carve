// More of the ways public Skript scripts write lines: buttons made with
// `format slot`, several targets, effects on lists of players, items taken
// from a variable's player and potions without particles.
//   node tests/ingame/areas/scripts-more.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('scripts-more', { port: 25900 })
const NAME = 'Tester'

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts: [path.join(__dirname, 'scripts-more', 'more.carve')] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|warning|line \d+)/i.test(l))
  t.check('no load errors or warnings', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1500)
  const run = async (command, part) => {
    await sleep(100)
    const since = Date.now()
    bot.command(command)
    const got = await bot.waitText(part, { since, ms: 8000 })
    return got ? got.text : 'no message'
  }
  const eq = async (label, command, part, want) => {
    const got = await run(command, part)
    t.check(label, got === want, got)
  }

  // ---- format slot ----
  let at = Date.now()
  bot.command('mkit')
  t.check('the chest opens', !!await bot.waitPacket('open_screen', (d) => d.title === 'Kit', 5000, at))
  t.check('the script goes on', !!await bot.waitText('m:opened', { since: at }))
  await sleep(800)
  const filled = () => bot.packets
    .filter((p) => p.data && p.data.windowId === bot.window.id && p.name === 'container_set_slot' && p.data.item)
    .map((p) => `${p.data.slot}:${p.data.item.name.replace('minecraft:', '')}`)
  t.check('the buttons are in the chest', filled().includes('0:diamond') && filled().includes('1:emerald'), filled().join(' '))
  at = Date.now()
  bot.clickSlot(0)
  await sleep(1000)
  t.check('an unstealable slot does not close', !bot.packets.some((p) => p.name === 'container_close' && p.t > at))
  at = Date.now()
  bot.clickSlot(1)
  t.check('a button runs with the variables of its line', !!await bot.waitText('m:ran clicked', { since: at, ms: 6000 }))
  await sleep(800)
  srv.console(`clear ${NAME}`)
  await sleep(800)

  await eq('items leave the player a variable holds', 'mitems', 'm:wheat', 'm:wheat 2')
  await eq('several variables at once', 'mtargets', 'm:targets', 'm:targets 4 4 5')

  at = Date.now()
  bot.command('mall')
  for (const part of ['m:bar', 'm:all', 'm:in']) {
    t.check(`a list of players: ${part}`, !!await bot.waitText(part, { since: at, ms: 6000 }))
  }

  at = Date.now()
  bot.command('mpotion')
  const effect = await bot.waitPacket('update_mob_effect', () => true, 5000, at)
  t.check('the potion effect arrives', !!effect)

  await eq('PI radians and texts joined with +', 'mmath', 'm:math', `m:math 100 ${NAME}`)
})
