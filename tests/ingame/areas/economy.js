// economy area: balances (set, add, remove, offline players), and the saved
// list of everyone who joined, both surviving a restart.
//   node tests/ingame/areas/economy.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const now = () => Date.now() + 1
const t = area('economy', { port: 25690 })
const SCRIPT = path.join(__dirname, 'economy', 'economy.carve')

t.run(async () => {
  let srv = await startServer({ dir: t.dir, port: t.port, scripts: [SCRIPT] })
  let stopped = false
  t.cleanup(async () => { if (!stopped) await srv.stop() })
  t.check('script loads', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  const loadMsg = srv.lines.find((l) => /\[Carve\].*(error|Error|warning|needs)/.test(l))
  t.check('no load errors or warnings', !loadMsg, loadMsg || '')

  const bots = []
  const join = async (name) => { const b = await joinBot(name, { port: t.port }); bots.push(b); return b }
  t.cleanup(() => bots.forEach((b) => { try { b.quit() } catch {} }))
  const say = async (bot, c, expect, ms = 5000) => {
    const since = now()
    bot.command(c)
    return bot.waitText(expect, { since, ms })
  }
  const text = (r) => (r ? r.text : 'none')

  let rich = await join('Rich')
  const friend = await join('Friend')
  await sleep(1000)
  let r = await say(rich, 'eco_start', 'eco:start')
  t.check('set balance', /eco:start 100\b/.test(text(r)), text(r))
  r = await say(rich, 'eco_pay Friend 30', 'eco:paid')
  t.check('remove from me, add to them', /me=70 them=30\b/.test(text(r)), text(r))
  r = await say(rich, 'eco_pay Friend 500', 'eco:poor')
  t.check('comparison stops a payment that is too big', !!r, text(r))
  friend.quit()
  await sleep(800)
  r = await say(rich, 'eco_bal Friend', 'eco:bal')
  t.check('an offline player keeps their balance', /Friend=30\b/.test(text(r)), text(r))
  r = await say(rich, 'eco_all', 'eco:all')
  t.check('loop all offline players: both, with balances', /Rich=70\b/.test(text(r)) && /Friend=30\b/.test(text(r)), text(r))

  rich.quit()
  await sleep(500)
  stopped = true
  t.check('server stops cleanly', await srv.stop())

  srv = await startServer({ dir: t.dir, port: t.port, scripts: [SCRIPT], keepVariables: true, keepWorld: true })
  stopped = false
  rich = await join('Rich')
  await sleep(1000)
  r = await say(rich, 'eco_all', 'eco:all')
  t.check('restart: Friend never joined this run but is in the loop', /Friend=30\b/.test(text(r)), text(r))
  t.check('restart: my balance is back', /Rich=70\b/.test(text(r)), text(r))
  r = await say(rich, 'eco_bal friend', 'eco:bal')
  t.check('restart: an offline name finds the saved player', /Friend=30\b/.test(text(r)), text(r))
  const bad = srv.lines.find((l) => /\[Carve\].*(ERROR|runtime error)/i.test(l))
  t.check('no runtime errors', !bad, bad || '')
  rich.quit()
  await sleep(300)
  stopped = true
  await srv.stop()
})
