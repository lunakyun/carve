// The `config.sk` settings `send errors to ops`, `number accuracy` and
// `date format`.
//   node tests/ingame/areas/config.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('config', { port: 25830 })

const SCRIPT = `
command /cboom:
    trigger:
        set {_x} to sqrt(-1)

command /cshow:
    trigger:
        set {_n} to 1.26
        send "c:show %{_n}% %now%|"
`

t.run(async () => {
  const data = path.join(t.dir, 'plugins', 'data', 'carve')
  const config = path.join(data, 'config.sk')
  fs.mkdirSync(data, { recursive: true })
  fs.writeFileSync(config, "number accuracy: 1\ndate format: 'day' yyyy\n")
  const srv = await startServer({ dir: t.dir, port: t.port, ops: ['Tester', 'Other'], scripts: { 'config.carve': SCRIPT } })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the area script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))

  const op = await joinBot('Tester', { port: t.port })
  const other = await joinBot('Other', { port: t.port })
  const pleb = await joinBot('Pleb', { port: t.port })
  t.cleanup(() => { op.quit(); other.quit(); pleb.quit() })
  await sleep(1000)

  const seen = (bot, part, since) => bot.packets
    .filter((p) => p.t >= since && p.data && (p.data.text || '').includes(part))
    .map((p) => p.data.text)
  const year = new Date().getUTCFullYear()

  let since = Date.now()
  pleb.command('cshow')
  let got = await pleb.waitText('c:show', { since })
  t.check('number accuracy and date format show in a send', !!got && got.text.includes(`c:show 1.3 day ${year}|`), got && got.text)

  since = Date.now()
  pleb.command('cboom')
  await sleep(500)
  pleb.command('cboom')
  await sleep(1500)
  const chat = seen(op, '[Carve] config.carve:', since)
  t.check('an op gets a runtime error in chat once', chat.length === 1 && /config\.carve:4: sqrt/.test(chat[0]), JSON.stringify(chat))
  t.check('a player without carve:admin gets none', seen(pleb, '[Carve]', since).length === 0, JSON.stringify(seen(pleb, '[Carve]', since)))

  fs.writeFileSync(config, 'number accuracy: 4\n')
  fs.writeFileSync(path.join(data, 'scripts', 'broken.carve'), 'command /cbad:\n    trigger:\n        flurb the wibble\n')
  since = Date.now()
  op.command('carve reload')
  await op.waitText('Encountered', { since })
  await sleep(1500)
  const theirs = seen(other, '[Carve]', since)
  t.check('another op gets a summary of the load errors',
    theirs.some((l) => l.includes('1 script error while loading')) && theirs.some((l) => l.includes('broken.carve:3:')), JSON.stringify(theirs))
  t.check('who reloaded does not get them twice', seen(op, 'while loading', since).length === 0 && seen(op, '[Carve] broken.carve', since).length === 0)

  since = Date.now()
  pleb.command('cshow')
  got = await pleb.waitText('c:show', { since })
  t.check('reload rereads config.sk', !!got && /c:show 1\.26 \d{4}-\d\d-\d\d /.test(got.text), got && got.text)
})
