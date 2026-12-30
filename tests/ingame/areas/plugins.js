// Other plugins over plugin IPC (docs/plugins.md), against stand-ins built from
// tests/ingame/plugins/fake: they prove the messages, the start order and that
// nothing freezes, not the real plugins.
//   node tests/ingame/areas/plugins.js
// PLUGINS_WASM_DIR with PumpkinPIE, PumboPerms, SimpleHolograms, PumpkinSkins
// and PumboAuth (.wasm) also runs a short check against the real ones.
'use strict'
const fs = require('fs')
const path = require('path')
const { spawnSync, execFileSync } = require('child_process')
const { area } = require('../lib/area.js')
const { startServer, ROOT } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('plugins', { port: 25930 })
const SCRIPT = path.join(__dirname, 'plugins', 'plugins.carve')
const STAND_INS = ['Other', 'PumpkinPIE', 'pumboperms', 'SimpleHolograms', 'PumpkinSkins', 'pumboauth']
const REAL = ['PumpkinPIE', 'PumboPerms', 'SimpleHolograms', 'PumpkinSkins', 'PumboAuth']

// Returns the path of the stand-in built under `name`.
function build (name) {
  const env = { ...process.env, FAKE_PLUGIN_NAME: name }
  if (process.platform === 'win32' && !env.LIBRARY_PATH) {
    const sysroot = execFileSync('rustc', ['--print', 'sysroot']).toString().trim()
    env.LIBRARY_PATH = path.join(sysroot, 'lib', 'rustlib', 'x86_64-pc-windows-gnu', 'lib', 'self-contained')
  }
  const target = path.join(ROOT, 'target')
  const r = spawnSync('cargo', ['build', '--release', '--target', 'wasm32-wasip3', '--target-dir', target],
    { cwd: path.join(ROOT, 'tests', 'ingame', 'plugins', 'fake'), env, encoding: 'utf8' })
  if (r.status !== 0) throw new Error(`building the stand-in failed:\n${String(r.stderr).split('\n').slice(-30).join('\n')}`)
  const out = path.join(t.dir, `fake-${name}.wasm`)
  fs.mkdirSync(t.dir, { recursive: true })
  fs.copyFileSync(path.join(target, 'wasm32-wasip3', 'release', 'carve_fake_plugin.wasm'), out)
  return out
}

t.run(async () => {
  const built = Object.fromEntries(STAND_INS.map((name) => [name, build(name)]))
  const plugins = path.join(t.dir, 'plugins')
  const clear = () => {
    for (const f of fs.existsSync(plugins) ? fs.readdirSync(plugins) : []) {
      if (f.endsWith('.wasm') && f !== 'carve.wasm') fs.rmSync(path.join(plugins, f))
    }
  }
  const bots = []
  t.cleanup(() => bots.forEach((b) => { try { b.quit() } catch {} }))
  let srv
  let running = false
  t.cleanup(async () => { if (running) await srv.stop(); clear() })
  const start = async (config) => {
    fs.mkdirSync(path.join(plugins, 'data', 'carve'), { recursive: true })
    fs.writeFileSync(path.join(plugins, 'data', 'carve', 'config.sk'), config)
    srv = await startServer({ dir: t.dir, port: t.port, scripts: [SCRIPT], ops: ['Plug'] })
    running = true
    const loaded = !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000)
    t.check('script loads', loaded && !srv.lines.some((l) => /Can't understand/.test(l)))
  }
  const stop = async () => { running = false; await srv.stop() }
  const join = async () => { const b = await joinBot('Plug', { port: t.port }); bots.push(b); await sleep(1500); return b }
  // Run a command; give every message that arrives until `last`.
  const run = async (bot, command, last) => {
    await sleep(150)
    const at = Date.now()
    bot.command(command)
    const hit = await bot.waitText(last, { since: at, ms: 8000 })
    await sleep(300)
    const all = bot.packets.filter((p) => p.t >= at && p.data && typeof p.data.text === 'string').map((p) => p.data.text)
    return { ok: !!hit, text: all.join('\n') }
  }
  const logs = (re, from) => srv.lines.slice(from).filter((l) => re.test(l))

  // ---- no other plugins ----
  clear()
  await start('')
  let bot = await join()
  let r = await run(bot, 'pgen', 'p:gone')
  t.check('a missing plugin gives <none>', /p:gone <none>\|/.test(r.text) && !/p:wrong|p:loaded/.test(r.text), r.text)
  let at = srv.mark()
  await run(bot, 'pgen', 'p:gone')
  await run(bot, 'pperms', 'p:after')
  t.check('a send to a missing plugin warns once per line', logs(/the plugin Nobody is not loaded/, 0).length === 1, logs(/Nobody/, 0).join(' / '))
  r = await run(bot, 'ppie', 'p:pie')
  t.check('without PumpkinPIE the text stays', /p:pie %fake_rank% seven for Plug %no_such%\|/.test(r.text), r.text)
  r = await run(bot, 'pauth', 'p:held')
  t.check('without PumboAuth neither condition is true', !/p:authed|p:notauthed/.test(r.text), r.text)
  r = await run(bot, 'palive', 'p:alive')
  t.check('the server still answers', r.ok, r.text)
  bot.quit()
  await stop()

  // ---- with the stand-ins ----
  clear()
  for (const name of STAND_INS) {
    // PumpkinPIE sorts after carve.wasm, so Carve may load first.
    fs.copyFileSync(built[name], path.join(plugins, name === 'PumpkinPIE' ? 'zz-pie.wasm' : `fake-${name}.wasm`))
  }
  await start('prefixes: pumboperms\n')
  bot = await join()
  t.check('the stand-ins load', logs(/\[fake [^\]]+\] loaded/, 0).length === STAND_INS.length, String(logs(/\[fake [^\]]+\] loaded/, 0).length))
  t.check('Carve registers its placeholders with PumpkinPIE', !!await srv.waitLog(/\[fake PumpkinPIE\] from carve: .*"register_expansion".*|\[fake PumpkinPIE\] from carve: .*"namespace":"shop"/, 15000))
  t.check('and the prefix scripts use', !!await srv.waitLog(/\[fake PumpkinPIE\] from carve: .*"shop"/, 15000))

  at = srv.mark()
  r = await run(bot, 'pgen', 'p:gone')
  t.check('reply of plugin', /p:reply echo hi\|/.test(r.text) && /p:loaded\|/.test(r.text), r.text)
  t.check('send plugin message arrives', !!await srv.waitLog(/\[fake Other\] from carve: from a script/, 5000, at))

  r = await run(bot, 'ppie', 'p:pie')
  t.check('unknown placeholders come from PumpkinPIE, own ones stay at home',
    /p:pie Admin\(Plug\) seven for Plug %no_such%\|/.test(r.text), r.text)
  at = srv.mark()
  bot.command('ppieask')
  t.check("PumpkinPIE gets a script's placeholder", !!await srv.waitLog(/\[fake PumpkinPIE\] resolved: "seven for Plug"/, 8000, at), logs(/fake PumpkinPIE/, at).join(' / '))
  bot.command('ppieforget')
  await sleep(500)
  at = srv.mark()
  t.check('a PumpkinPIE that forgot Carve is told again', !!await srv.waitLog(/\[fake PumpkinPIE\] from carve: .*"register_expansion"/, 20000, at))

  r = await run(bot, 'pperms', 'p:in')
  t.check('PumboPerms group', /p:group admin admin and default\|/.test(r.text) && /p:in\|/.test(r.text), r.text)
  t.check('PumboPerms prefix and suffix', /p:prefix \[Fake\] \| \*\|/.test(r.text), r.text)
  t.check('setting a prefix is refused', !/p:after/.test(r.text) && !!await srv.waitLog(/change them with \/pp/, 3000), r.text)

  r = await run(bot, 'pholoread', 'p:')
  t.check('no hologram yet', /p:noholo/.test(r.text), r.text)
  at = srv.mark()
  r = await run(bot, 'pholo', 'p:created')
  t.check('create hologram', r.ok && !!await srv.waitLog(/\[fake SimpleHolograms\] from carve: .*"upsert"/, 5000, at), r.text)
  t.check('the plugin can call Carve while it changes a hologram', !!await srv.waitLog(/\[fake SimpleHolograms\] called Carve back: true/, 8000, at), logs(/fake SimpleHolograms/, at).join(' / '))
  r = await run(bot, 'pholoread', 'p:holo')
  t.check('lines of hologram', /p:holo Buy and Sell\|/.test(r.text), r.text)
  bot.command('pholodel')
  await sleep(800)
  r = await run(bot, 'pholoread', 'p:')
  t.check('delete hologram', /p:noholo/.test(r.text), r.text)

  at = srv.mark()
  r = await run(bot, 'pskin', 'p:skin')
  t.check('set and read a skin', /p:skin hero\|/.test(r.text), r.text)
  t.check('the skin is applied after the script, with a call back into Carve', !!await srv.waitLog(/\[fake PumpkinSkins\] called Carve back: true/, 8000, at), logs(/fake PumpkinSkins/, at).join(' / '))

  r = await run(bot, 'pauth', 'p:notauthed')
  t.check('not logged in yet', /p:held\|/.test(r.text) && /p:notauthed\|/.test(r.text), r.text)
  bot.command('plogin')
  await sleep(800)
  r = await run(bot, 'pauth', 'p:authed')
  t.check('logged in', /p:authed\|/.test(r.text) && !/p:notauthed/.test(r.text), r.text)

  at = srv.mark()
  const asked = Date.now()
  r = await run(bot, 'pcallback', 'p:backdone')
  t.check('a plugin that asks Carve before it answers does not freeze the server', r.ok && Date.now() - asked < 4000 && /p:back <none>\|/.test(r.text) && /p:again <none>\|/.test(r.text), r.text)
  t.check('and the log says so', !!await srv.waitLog(/Other did not answer in time/, 3000, at))
  t.check('its question is answered afterwards', !!await srv.waitLog(/\[fake Other\] called Carve back: true/, 5000, at), logs(/fake Other/, at).join(' / '))
  r = await run(bot, 'palive', 'p:alive')
  t.check('the server still answers', r.ok, r.text)
  const bad = srv.lines.find((l) => /panicked|store driver/.test(l))
  t.check('no crash in the log', !bad, bad || '')
  bot.quit()
  await stop()

  // ---- the real plugins ----
  const dir = process.env.PLUGINS_WASM_DIR
  const files = dir && fs.existsSync(dir) ? fs.readdirSync(dir).filter((f) => f.endsWith('.wasm')) : []
  const real = REAL.map((name) => files.find((f) => f.toLowerCase().startsWith(name.toLowerCase())))
  if (real.some((f) => !f)) {
    t.skip('the real plugins', 'set PLUGINS_WASM_DIR to a folder with ' + REAL.join(', '))
    return
  }
  // PumboAuth holds a player until they register, so it gets its own server.
  const only = (pick) => {
    clear()
    for (const d of REAL) fs.rmSync(path.join(plugins, 'data', d.toLowerCase()), { recursive: true, force: true })
    for (const f of real.filter(pick)) fs.copyFileSync(path.join(dir, f), path.join(plugins, f))
  }
  only((f) => !/^pumboauth/i.test(f))
  await start('prefixes: pumboperms\n')
  bot = await join()
  r = await run(bot, 'pperms', 'p:group')
  t.check('real PumboPerms: a new player is in default', /p:group default default\|/.test(r.text), r.text)
  await run(bot, 'pp creategroup boss', 'created')
  await run(bot, 'pp group boss meta setprefix 100 "[Boss] "', 'Set the prefix')
  await run(bot, 'pp user Plug parent add boss', 'now inherits')
  await sleep(2500) // Carve keeps an answer for a moment
  r = await run(bot, 'pperms', 'p:prefix')
  t.check('real PumboPerms: group and prefix', /p:group boss boss/.test(r.text) && /p:prefix \[Boss\] \|/.test(r.text), r.text)

  await run(bot, 'pholo', 'p:created')
  await sleep(1500)
  r = await run(bot, 'pholoread', 'p:')
  t.check('real SimpleHolograms: create and read', /p:holo Buy and Sell\|/.test(r.text), r.text)
  r = await run(bot, 'pmore', 'p:pp')
  t.check("real PumpkinPIE: another plugin's placeholders and its own", /p:pp \[Boss\] \/boss\/Plug\|/.test(r.text), r.text)
  await sleep(1000)
  r = await run(bot, 'pholoread', 'p:')
  t.check('real SimpleHolograms: change the lines', /p:holo Closed\|/.test(r.text), r.text)
  await run(bot, 'pholodel', 'p:none').catch(() => {})
  r = await run(bot, 'pholoread', 'p:')
  t.check('real SimpleHolograms: delete', /p:noholo/.test(r.text), r.text)

  r = await run(bot, 'ppie', 'p:pie')
  t.check('real PumpkinPIE leaves our placeholder and unknown ones alone', /p:pie %fake_rank% seven for Plug %no_such%\|/.test(r.text), r.text)
  r = await run(bot, 'pie parse %shop_stock%', 'seven')
  t.check("real PumpkinPIE asks a script's placeholder", /seven for Plug/.test(r.text), r.text)

  // Needs the internet: PumpkinSkins asks Mojang.
  const NOTCH = '069a79f4-44e9-4726-a5be-fca90e38aaf5'
  const applied = /APPLY Plug value=(?!e3b0c44298fc)\w+ signed=true/
  for (const [what, skin] of [['a name', 'Notch'], ['a saved UUID', NOTCH]]) {
    at = srv.mark()
    await run(bot, `pskinid ${skin}`, 'p:skinset')
    t.check(`real PumpkinSkins: ${what} gives a signed skin`, !!await srv.waitLog(applied, 20000, at), logs(/APPLY|PumpkinSkins/, at).join(' / '))
    await sleep(3000)
    r = await run(bot, 'pskinread', 'p:skin')
    t.check(`real PumpkinSkins: ${what} reads back`, r.text.includes(`p:skin ${NOTCH}|`), r.text)
  }
  await run(bot, 'pskinreset', 'p:skinreset')
  await sleep(3000)
  r = await run(bot, 'pskinread', 'p:skin')
  t.check('real PumpkinSkins: reset', /p:skin <none>\|/.test(r.text), r.text)
  r = await run(bot, 'palive', 'p:alive')
  t.check('the server still answers', r.ok, r.text)
  let crash = srv.lines.find((l) => /panicked|store driver/.test(l))
  t.check('no crash in the log', !crash, crash || '')
  bot.quit()
  await stop()

  only((f) => /^pumboauth/i.test(f))
  await start('')
  bot = await join()
  t.check('real PumboAuth: not logged in before registering', !!await srv.waitLog(/p:ev-out/, 5000) && !logs(/p:ev-in/, 0).length)
  const secret = 'T' + require('crypto').randomBytes(9).toString('hex')
  await run(bot, `register ${secret} ${secret}`, 'Account created')
  r = await run(bot, 'pauth', 'p:authed')
  t.check('real PumboAuth: logged in after registering', /p:authed\|/.test(r.text) && !/p:notauthed/.test(r.text), r.text)
  crash = srv.lines.find((l) => /panicked|store driver/.test(l))
  t.check('no crash in the log', !crash, crash || '')
})
