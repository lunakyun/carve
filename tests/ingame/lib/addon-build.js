// Build an addon plugin for the tests, against the local Pumpkin source.
//
// Addons depend on Pumpkin's plugin API by git tag, which cargo would download.
// The tests use PUMPKIN_SRC (default: next to the reference assets) instead:
// carve-addon and the addon are copied to .test/addon-build and their
// dependency lines rewritten there.
'use strict'
const fs = require('fs')
const path = require('path')
const { spawnSync, execFileSync } = require('child_process')
const { ROOT } = require('./server.js')

const OUT = path.join(ROOT, '.test', 'addon-build')
const SRC = process.env.PUMPKIN_SRC || path.resolve(process.env.PUMPKIN_REF_DIR || path.join(ROOT, '../pumpscript/.ref/pumpkin-031/assets'), '..')

function copy (from, to, edit) {
  fs.mkdirSync(path.join(to, 'src'), { recursive: true })
  for (const f of fs.readdirSync(path.join(from, 'src'))) fs.copyFileSync(path.join(from, 'src', f), path.join(to, 'src', f))
  fs.writeFileSync(path.join(to, 'Cargo.toml'), edit(fs.readFileSync(path.join(from, 'Cargo.toml'), 'utf8')))
}

// Returns the path of the built .wasm. `crate` is the addon's folder.
function buildAddon (crate) {
  const api = path.join(SRC, 'crates', 'pumpkin-plugin-api').replace(/\\/g, '/')
  if (!fs.existsSync(api)) throw new Error(`no Pumpkin source at ${SRC} (set PUMPKIN_SRC)`)
  copy(path.join(ROOT, 'crates', 'carve-addon'), path.join(OUT, 'carve-addon'),
    (t) => t.replace(/^pumpkin-plugin-api = .*$/m, `pumpkin-plugin-api = { path = "${api}" }`))
  const name = path.basename(crate)
  const to = path.join(OUT, name)
  copy(crate, to, (t) => t.replace(/^carve-addon = .*$/m, 'carve-addon = { path = "../carve-addon" }'))
  const env = { ...process.env }
  if (process.platform === 'win32' && !env.LIBRARY_PATH) {
    const sysroot = execFileSync('rustc', ['--print', 'sysroot']).toString().trim()
    env.LIBRARY_PATH = path.join(sysroot, 'lib', 'rustlib', 'x86_64-pc-windows-gnu', 'lib', 'self-contained')
  }
  const target = path.join(OUT, 'target')
  const r = spawnSync('cargo', ['build', '--release', '--target', 'wasm32-wasip3', '--target-dir', target], { cwd: to, env, encoding: 'utf8' })
  if (r.status !== 0) throw new Error(`building ${name} failed:\n${String(r.stderr).split('\n').slice(-30).join('\n')}`)
  const lib = fs.readFileSync(path.join(to, 'Cargo.toml'), 'utf8').match(/^name = "(.*)"/m)[1].replace(/-/g, '_')
  return path.join(target, 'wasm32-wasip3', 'release', `${lib}.wasm`)
}

module.exports = { buildAddon }
