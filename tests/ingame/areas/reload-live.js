// What `/carve reload` adds works at once: new commands (with tab completion,
// aliases and permissions) and events no script listened to before.
//   node tests/ingame/areas/reload-live.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { Reader } = require('../lib/proto.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('reload-live', { port: 25880 })

const FIRST = `
command /told:
    trigger:
        send "l:old bare"

on chat:
    send "l:chat|" to player
`

const LATE = `
command /told [<text>]:
    trigger:
        send "l:old arg %arg-1%|"

command /tnew <text> [<number=7>]:
    aliases: /tnewalias
    suggestions:
        add "apple" and "banana" to suggestions
    trigger:
        send "l:new %arg-1% %arg-2%|"

command /tsecret:
    permission: carve.tsecret
    permission message: l:denied
    trigger:
        send "l:secret|"

command /tconsole:
    executable by: console
    trigger:
        log "l:console ran"

on chat:
    send "l:chat|" to player

on arm swing:
    send "l:swing|" to player

on move:
    if {moved::%player%} is not set:
        set {moved::%player%} to true
        send "l:move|" to player
`

t.run(async () => {
  const dir = path.join(t.dir, 'plugins', 'data', 'carve', 'scripts')
  const srv = await startServer({ dir: t.dir, port: t.port, ops: ['Tester'], scripts: { 'one.carve': FIRST } })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the area script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))
  const op = await joinBot('Tester', { port: t.port })
  const pleb = await joinBot('Pleb', { port: t.port })
  t.cleanup(() => { op.quit(); pleb.quit() })
  await sleep(1000)

  const seen = (bot, part, since) => bot.packets
    .filter((p) => p.t >= since && p.data && (p.data.text || '').includes(part)).map((p) => p.data.text)
  const says = async (name, bot, act, part, ms = 4000) => {
    const since = Date.now()
    act()
    const got = await bot.waitText(part, { since, ms })
    t.check(name, !!got, got ? '' : JSON.stringify(seen(bot, '', since).slice(-3)))
  }

  const reload = async () => {
    const since = Date.now()
    op.command('carve reload')
    await op.waitText('Successfully reloaded', { since, ms: 10000 })
    await sleep(500)
  }

  await says('the old command runs', op, () => op.command('told'), 'l:old bare')
  const before = Date.now()
  op.command('tnew x')
  await sleep(700)
  t.check('the new command is unknown before the reload', !seen(op, 'l:new', before).length)

  fs.writeFileSync(path.join(dir, 'one.carve'), LATE)
  const reloaded = Date.now()
  op.command('carve reload')
  const msg = await op.waitText('Successfully reloaded', { since: reloaded, ms: 8000 })
  t.check('reload succeeds', !!msg)
  await sleep(500)
  t.check('no restart is asked for', !seen(op, 'restart', reloaded).length, JSON.stringify(seen(op, 'restart', reloaded)))

  await says('a new command runs after a reload', op, () => op.command('tnew pear 3'), 'l:new pear 3|')
  await says('its default argument works', pleb, () => pleb.command('tnew pear'), 'l:new pear 7|')
  await says('its alias works', op, () => op.command('tnewalias kiwi'), 'l:new kiwi 7|')
  await says('its usage shows without arguments', op, () => op.command('tnew'), 'tnew')
  await says('an old command gets its first argument', op, () => op.command('told hi'), 'l:old arg hi|')
  await says('the old form of it still runs', op, () => op.command('told'), 'l:old arg')
  await says('an op may use a new permission', op, () => op.command('tsecret'), 'l:secret|')
  let since = Date.now()
  pleb.command('tsecret')
  await sleep(1000)
  t.check('another player may not', !seen(pleb, 'l:secret', since).length)
  t.check('another player gets the permission message', seen(pleb, 'l:denied', since).length === 1, JSON.stringify(seen(pleb, '', since)))
  let m = srv.mark()
  srv.console('tconsole')
  t.check('the console runs a new command', !!await srv.waitLog(/l:console ran/, 4000, m))

  let tab = 'no reply'
  op.on('packet', (p) => {
    if (p.name !== 'command_suggestions') return
    const r = new Reader(p.buffer)
    r.varint(); r.varint(); r.varint()
    const n = r.varint()
    const words = []
    for (let i = 0; i < n; i++) { words.push(r.str()); r.opt(() => r.component()) }
    tab = words.sort().join(',')
  })
  op.suggest('/tnew ')
  for (let i = 0; i < 60 && tab === 'no reply'; i++) await sleep(50)
  t.check('a new command completes its arguments', tab === 'apple,banana', tab)

  await says('a new event is heard', op, () => op.send('punch'), 'l:swing|')
  since = Date.now()
  op.chat('hey')
  await sleep(1000)
  t.check('an event of before runs once', seen(op, 'l:chat|', since).length === 1, String(seen(op, 'l:chat|', since).length))

  // Two more reloads: nothing doubles, a removed command says so, and comes back.
  fs.writeFileSync(path.join(dir, 'one.carve'), FIRST)
  await reload()
  await says('a removed command says so', op, () => op.command('tnew x'), 'no longer in any script')
  fs.writeFileSync(path.join(dir, 'one.carve'), LATE)
  await reload()
  since = Date.now()
  op.command('tnew back')
  op.send('punch')
  op.chat('hey')
  await sleep(1200)
  t.check('it runs once when it is back', seen(op, 'l:new back 7|', since).length === 1)
  t.check('the added event runs once', seen(op, 'l:swing|', since).length === 1, String(seen(op, 'l:swing|', since).length))
  t.check('the old event still runs once', seen(op, 'l:chat|', since).length === 1)
})
