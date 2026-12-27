// Scripts whose actions fire their own events must not hang the server.
//   node tests/ingame/areas/reentry.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('reentry', { port: 25595 })

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'reentry', 'reentry.carve')], ops: ['Reentry'] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  const bot = await joinBot('Reentry', { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1000)

  let n = 0
  // Run one command, wait for its messages, then prove the server still answers.
  const step = async (name, command, expected) => {
    const since = Date.now() - 100
    if (command.startsWith('say ')) bot.chat(command.slice(4))
    else bot.command(command)
    for (const text of expected) {
      const hit = await bot.waitText(text, { since })
      t.check(`${name}: ${text}`, !!hit)
    }
    await sleep(500)
    const ping = `p${++n}`
    bot.command(`rping ${ping}`)
    t.check(`${name}: server still answers`, !!await bot.waitText(`r:pong ${ping}`, { since }))
    const m = srv.mark()
    srv.console('list')
    t.check(`${name}: console still answers`, !!await srv.waitLog(/Tester|Reentry|players? online/i, 5000, m))
  }

  await step('block set in a command', 'rblock', ['r:block-done'])
  srv.console('gamemode survival Reentry')
  await sleep(500)
  await step('command inside a command', 'router', ['r:inner', 'r:outer-done'])
  await step('chat, block set and command inside on chat', 'say r-first', ['r:chat-first', 'r-said', 'r:inner', 'r:chat-done'])
  await step('teleport inside on teleport', 'rtp', ['r:tp-done', 'r:tp-event'])
  await step('damage inside on damage', 'rdamage', ['r:damage-done', 'r:damage-event'])
})
