// PVault as the economy, with the real PVault plugin, and PVault missing.
//   PVAULT_WASM=/path/to/pvault.wasm node tests/ingame/areas/pvault.js
// PVault is not part of this repo: build it from https://github.com/vyPal/PVault.
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('pvault', { port: 25820 })
const SCRIPT = path.join(__dirname, 'pvault', 'pvault.carve')

t.run(async () => {
  const wasm = process.env.PVAULT_WASM
  const plugins = path.join(t.dir, 'plugins')
  const installed = path.join(plugins, 'pvault.wasm')
  const configure = () => {
    fs.mkdirSync(path.join(plugins, 'data', 'carve'), { recursive: true })
    fs.writeFileSync(path.join(plugins, 'data', 'carve', 'config.yml'), 'economy: pvault\n')
  }
  const bots = []
  t.cleanup(() => bots.forEach((b) => { try { b.quit() } catch {} }))
  let srv
  let running = false
  t.cleanup(async () => { if (running) await srv.stop() })
  const start = async () => {
    configure()
    srv = await startServer({ dir: t.dir, port: t.port, scripts: [SCRIPT], ops: ['Vault'] })
    running = true
    t.check('script loads', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  }
  const join = async (name) => { const b = await joinBot(name, { port: t.port }); bots.push(b); await sleep(1000); return b }
  // Run a command; give the first message that matches.
  const say = async (bot, command, want) => {
    await sleep(100)
    const at = Date.now()
    bot.command(command)
    const hit = await bot.waitText(want, { since: at })
    return hit ? hit.text : 'none'
  }

  // ---- PVault missing ----
  fs.rmSync(installed, { force: true })
  await start()
  let bot = await join('Vault')
  let at = srv.mark()
  bot.command('vbal')
  t.check('a missing PVault is a script error', !!await srv.waitLog(/PVault is not loaded/, 5000, at))
  t.check('the server still answers', !!await say(bot, 'vbal', 'v:bal').then(() => srv.alive))
  bot.quit()
  running = false
  await srv.stop()

  if (!wasm) {
    t.skip('the real PVault plugin', 'set PVAULT_WASM')
    return
  }
  // ---- with PVault ----
  fs.rmSync(path.join(plugins, 'data', 'PVault'), { recursive: true, force: true })
  fs.rmSync(path.join(plugins, 'data', 'pvault'), { recursive: true, force: true })
  fs.copyFileSync(wasm, installed)
  t.cleanup(() => fs.rmSync(installed, { force: true }))
  await start()
  bot = await join('Vault')
  let r = await say(bot, 'vset 100', 'v:set')
  t.check('set', /v:set 100$/.test(r), r)
  r = await say(bot, 'vadd 50.5', 'v:add')
  t.check('add', /v:add 150\.5$/.test(r), r)
  r = await say(bot, 'vremove 20', 'v:remove')
  t.check('remove', /v:remove 130\.5$/.test(r), r)
  r = await say(bot, 'vhas 130', 'v:has')
  t.check('has enough', /yes/.test(r), r)
  r = await say(bot, 'vhas 131', 'v:has')
  t.check('has not enough', /no/.test(r), r)
  r = await say(bot, 'balance', '130')
  t.check("PVault's /balance shows what the script set", /130[.,]5/.test(r), r)
  at = srv.mark()
  bot.command('vremove 1000')
  t.check('insufficient funds is a script error', !!await srv.waitLog(/not enough money: the balance is 130\.5, 1000 is needed/, 5000, at))
  r = await say(bot, 'vbal', 'v:bal')
  t.check('and nothing changed', /v:bal 130\.5$/.test(r), r)
  r = await say(bot, 'vgive Later 7', 'v:gave')
  t.check('pay an offline player', /v:gave 7$/.test(r), r)
  const later = await join('Later')
  r = await say(later, 'balance', '7')
  t.check('who sees it in PVault after joining', /7/.test(r), r)
  const bad = srv.lines.find((l) => /panicked|store driver/.test(l))
  t.check('no crash in the log', !bad, bad || '')
})
