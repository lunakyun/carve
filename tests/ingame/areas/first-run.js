// First run: a new scripts folder gets the examples, turned off. Also .sk files and `log`.
//   node tests/ingame/areas/first-run.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer, ROOT } = require('../lib/server.js')

const t = area('first-run', { port: 25700 })

t.run(async () => {
  const examples = fs.readdirSync(path.join(ROOT, 'examples')).filter((f) => f.endsWith('.carve')).map((f) => '-' + f).sort()
  const dir = path.join(t.dir, 'plugins', 'data', 'carve', 'scripts')
  const list = () => fs.readdirSync(dir).sort()
  fs.rmSync(path.join(t.dir, 'plugins', 'data', 'carve', 'logs'), { recursive: true, force: true })
  let srv = await startServer({ dir: t.dir, port: t.port, scripts: null })
  t.cleanup(() => srv.stop())
  t.check('a new folder gets every example', JSON.stringify(list()) === JSON.stringify(examples), list().join(' '))
  t.check('the log says so', srv.lines.some((l) => /Added example scripts, all turned off/.test(l)))
  t.check('no example runs', !srv.lines.some((l) => /\[Carve\] Loaded [1-9]\d* script/.test(l)))

  let from = srv.mark()
  srv.console('carve enable welcome')
  t.check('enable an example', !!await srv.waitLog(/Successfully enabled.*welcome/, 5000, from))
  t.check('enable drops the hyphen', list().includes('welcome.carve') && !list().includes('-welcome.carve'))

  fs.writeFileSync(path.join(dir, 'old.sk'), 'on load:\n    log "sk:runs"\n    log "sk:file" to file "sk.log"\n')
  from = srv.mark()
  srv.console('carve reload all')
  t.check('.sk script runs', !!await srv.waitLog(/sk:runs/, 5000, from))
  const log = path.join(t.dir, 'plugins', 'data', 'carve', 'logs', 'sk.log')
  t.check('log to a file', fs.existsSync(log) && /sk:file/.test(fs.readFileSync(log, 'utf8')))
  from = srv.mark()
  srv.console('carve disable old')
  t.check('.sk script can be disabled', !!await srv.waitLog(/Successfully disabled.*old/, 5000, from) && list().includes('-old.sk'))
  srv.console('carve enable old')
  await srv.waitLog(/Successfully enabled.*old/, 5000, from)
  fs.rmSync(path.join(dir, '-pvp.carve'))
  t.check('server stops cleanly', await srv.stop())

  srv = await startServer({ dir: t.dir, port: t.port, keepScripts: true })
  t.check('scripts of both kinds load at start', srv.lines.some((l) => /\[Carve\] Loaded 2 scripts/.test(l)))
  t.check('.sk runs at start', !!await srv.waitLog(/sk:runs/, 5000))
  t.check('a deleted example stays gone', !list().includes('-pvp.carve'))
  t.check('examples are only added once', !srv.lines.some((l) => /Added example scripts/.test(l)))
})
