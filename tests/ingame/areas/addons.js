// Addons: other plugins that add syntax to Carve (docs/addons.md). Builds the
// example addon and a hostile one, and restarts the server a few times.
//   node tests/ingame/areas/addons.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer, ROOT } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { buildAddon } = require('../lib/addon-build.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('addons', { port: 25790 })

const test = `command /t <text>:
    trigger:
        if arg-1 is "kinds":
            send "r:double %addon doubled 21%"
            send "r:list %size of {_none::*}% %addon list%"
            if addon is "on":
                send "r:on"
            if addon is "off":
                send "r:off"
        if arg-1 is "move":
            addon move player
            send "r:moved"
        if arg-1 is "console":
            addon console "say from the addon"
            send "r:console-done"
        if arg-1 is "ping":
            addon ping 4
            send "r:ping-done"
        if arg-1 is "recurse":
            addon recurse
            send "r:recurse-done"
        if arg-1 is "fail":
            addon fail
            send "r:not-reached"
        if arg-1 is "broken":
            send "%addon broken value%"
        if arg-1 is "crash":
            addon crash
        if arg-1 is "catch":
            catch runtime errors:
                addon fail
            send "r:caught %last caught errors%"
        if arg-1 is "later":
            send "r:%addon later player%"
        if arg-1 is "alive":
            send "r:alive"

on teleport:
    send "r:teleport-event" to player

on gamemode change:
    send "r:mode-event" to player

on addon ping:
    send "r:ping %event-n% %addon doubled event-n%" to {_nobody}
    broadcast "r:ping %event-n% %addon doubled event-n%"

on addon again:
    addon recurse
`
const line = (needle) => test.split('\n').findIndex((l) => l.includes(needle)) + 1
const hello = fs.readFileSync(path.join(ROOT, 'examples', 'addon-hello', 'hello.carve'), 'utf8')

t.run(async () => {
  const wasm = {
    hello: buildAddon(path.join(ROOT, 'examples', 'addon-hello')),
    test: buildAddon(path.join(__dirname, 'addons', 'test-addon')),
  }
  const plugins = path.join(t.dir, 'plugins')
  const saved = path.join(plugins, 'data', 'carve', 'addons.json')
  // Which addons are installed, and under which file name (files load in name order).
  const install = (files) => {
    fs.mkdirSync(plugins, { recursive: true })
    for (const f of fs.readdirSync(plugins)) if (f.endsWith('.wasm')) fs.rmSync(path.join(plugins, f))
    for (const [name, which] of Object.entries(files)) fs.copyFileSync(wasm[which], path.join(plugins, name))
  }
  const forget = () => fs.rmSync(saved, { force: true })
  const start = () => startServer({ dir: t.dir, port: t.port, scripts: { 'hello.carve': hello, 'test.carve': test }, ops: ['Addons'] })
  let srv = null
  t.cleanup(async () => { if (srv && srv.alive) await srv.stop() })
  const count = (re) => srv.lines.filter((l) => re.test(l)).length

  // ---------- first start: Carve loads before the addons ----------
  forget()
  install({ 'zz_a_hello.wasm': 'hello', 'zz_b_test.wasm': 'test' })
  srv = await start()
  t.check('first start: unknown syntax is an ordinary load error', !!await srv.waitLog(/can't understand/i, 3000))
  t.check('both addons register', !!await srv.waitLog(/addon addon-hello .* registered 4 pieces/, 5000) &&
    !!await srv.waitLog(/addon test-addon .* registered/, 5000))
  t.check('the pattern clash is logged, the first name wins', !!await srv.waitLog(/addon test-addon: the effect pattern .* is taken by addon addon-hello/, 3000))
  await sleep(2500)
  t.check('one reload for both addons', count(/\[Carve\] Loaded 2 scripts/) === 2, `${count(/\[Carve\] Loaded 2 scripts/)} loads`)
  const lastLoad = srv.lines.map((l, i) => [l, i]).filter(([l]) => /registered/.test(l)).pop()[1]
  t.check('after the reload nothing is left unknown', !srv.lines.slice(lastLoad).some((l) => /can't understand/i.test(l)))

  let bot = await joinBot('Addons', { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1000)
  // Run a command and wait for its messages.
  const run = async (label, command, expected, ms = 6000) => {
    const since = Date.now() - 100
    bot.command(command)
    for (const text of expected) t.check(`${label}: ${text}`, !!await bot.waitText(text, { since, ms }))
    return since
  }

  await run('effect, condition, event, expression', 'cast spark', ['Addons casts spark', 'mana left: 5'])
  await run('cancel event reaches the addon', 'cast fizzle', ['the spell fizzled', 'mana left: 5'])
  await run('set and possessive pattern', 'refill', ['mana: 10'])
  await run('expression, list and condition', 't kinds', ['r:double 42', 'r:list 0 a, b and c', 'r:on'])
  t.check('a false condition is false', !await bot.waitText('r:off', { since: Date.now() - 3000, ms: 800 }))
  await run('work queued by an expression runs after it', 't later', ['r:queued', 'r:mode-event'])
  await run('an effect that teleports', 't move', ['r:teleport-event', 'r:moved'])
  let m = srv.mark()
  await run('an effect that runs a command', 't console', ['r:console-done'])
  t.check('the command ran', !!await srv.waitLog(/from the addon/, 3000, m))
  await run('an event whose script calls the same addon', 't ping', ['r:ping 4 8', 'r:ping-done'])
  m = srv.mark()
  await run('endless recursion', 't recurse', ['r:recurse-done'])
  t.check('recursion is stopped with a script error', !!await srv.waitLog(/test\.carve:\d+: addon test-addon is busy/, 3000, m))
  m = srv.mark()
  await run('before the error', 't fail', [])
  t.check('an addon error names file and line', !!await srv.waitLog(new RegExp(`test\\.carve:${line('addon fail')}: addon test-addon: told to fail`), 5000, m))
  t.check('the script stops at the error', !await bot.waitText('r:not-reached', { since: Date.now() - 2000, ms: 800 }))
  m = srv.mark()
  await run('before the value error', 't broken', [])
  t.check('a value error names file and line', !!await srv.waitLog(new RegExp(`test\\.carve:${line('addon broken value')}: addon test-addon: no value today`), 5000, m))
  await run('catch runtime errors takes an addon error', 't catch', ['told to fail'])

  m = srv.mark()
  srv.console('carve info')
  t.check('/carve info lists addons', !!await srv.waitLog(/Addons: .*addon-hello, test-addon/, 3000, m))
  srv.console('carve addons')
  t.check('/carve addons shows version and count', !!await srv.waitLog(/addon-hello .*0\.1\.0: 4 pieces of syntax/, 3000, m))

  m = srv.mark()
  await run('before the crash', 't crash', [])
  t.check('a trapping addon gives a script error', !!await srv.waitLog(/test\.carve:\d+: addon test-addon crashed/, 8000, m))
  await run('the server goes on after the trap', 't alive', ['r:alive'])
  m = srv.mark()
  await run('before the second call', 't fail', [])
  t.check('the next call to it is an error too, no hang', !!await srv.waitLog(/test\.carve:\d+: addon test-addon/, 8000, m))
  await run('the other addon still works', 'refill', ['mana: 10'])
  await bot.quit()
  await srv.stop()
  t.check('the registrations are saved', fs.existsSync(saved) && fs.readFileSync(saved, 'utf8').includes('addon-hello'))

  // ---------- second start: saved registrations ----------
  srv = await start()
  await sleep(3000)
  t.check('second start compiles at once, no errors', count(/can't understand/i) === 0)
  t.check('unchanged registrations do not reload', count(/\[Carve\] Loaded 2 scripts/) === 1 && count(/registered \d+ pieces/) === 0)
  bot = await joinBot('Addons', { port: t.port })
  await sleep(1000)
  await run('second start', 'refill', ['mana: 10'])
  await bot.quit()
  t.check('second start: server stops cleanly', await srv.stop())

  // ---------- an addon is removed ----------
  install({ 'zz_b_test.wasm': 'test' })
  srv = await start()
  bot = await joinBot('Addons', { port: t.port })
  await sleep(500)
  m = srv.mark()
  await run('before the call to a removed addon', 'refill', [])
  t.check('a removed addon fails at run time with file and line', !!await srv.waitLog(/hello\.carve:\d+: addon addon-hello is not loaded/, 5000, m))
  t.check('it is reported after about 10 s with the scripts', !!await srv.waitLog(/addon addon-hello did not show up and is forgotten \(used by hello\.carve\)/, 15000))
  await bot.quit()
  await srv.stop()
  srv = await start()
  t.check('the next start names the missing addon', !!await srv.waitLog(/needs the addon addon-hello, which is not loaded/, 5000))
  await srv.stop()

  // ---------- the other load order: the addons load before Carve ----------
  forget()
  install({ 'aa_hello.wasm': 'hello', 'ab_test.wasm': 'test' })
  srv = await start()
  const order = srv.lines.filter((l) => /Loaded (carve|addon-hello) \(/.test(l))
  t.check('the addon really loaded first', /addon-hello/.test(order[0] || ''), order.join(' | '))
  t.check('it registers once Carve is there', !!await srv.waitLog(/addon addon-hello .* registered/, 6000))
  await sleep(2500)
  bot = await joinBot('Addons', { port: t.port })
  await sleep(1000)
  await run('addon-first order', 'refill', ['mana: 10'])
  await run('addon-first order', 'cast spark', ['Addons casts spark'])
  await bot.quit()
  t.check('server stops cleanly', await srv.stop())
})
