// Makes a plugin file smaller: runs wasm-opt on the code inside the component and
// drops the debug names. Only features Pumpkin's runtime accepts are on; with more,
// the server refuses the file.
//
// node tools/shrink-wasm.cjs <in.wasm> <out.wasm> <path to binaryen's wasm-opt>
const fs = require('fs'), path = require('path'), os = require('os'), { spawnSync } = require('child_process')
const [src, dst, opt] = process.argv.slice(2)
const b = fs.readFileSync(src)
const leb = (i) => { let r = 0, s = 0, c; do { c = b[i++]; r += (c & 127) * 2 ** s; s += 7 } while (c > 127); return [r, i] }
const enc = (n) => { const o = []; do { let c = n % 128; n = Math.floor(n / 128); if (n) c |= 128; o.push(c) } while (n); return Buffer.from(o) }
if (b.readUInt32LE(4) !== 0x1000d) throw new Error('not a component')
const out = [b.subarray(0, 8)]
for (let i = 8; i < b.length;) {
  const id = b[i]; const [n, j] = leb(i + 1); let body = b.subarray(j, j + n); i = j + n
  if (id === 0) { const [l, q] = leb(j); if (b.toString('utf8', q, q + l) === 'component-name') continue }
  if (id === 1 && n > 100000) {
    const t = path.join(os.tmpdir(), `core-${process.pid}.wasm`); fs.writeFileSync(t, body)
    const r = spawnSync(process.execPath, [opt, t, '-Oz', '--mvp-features', '--enable-bulk-memory', '--enable-bulk-memory-opt', '--enable-multivalue', '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-reference-types', '--enable-sign-ext', '--enable-call-indirect-overlong', '--strip-debug', '--strip-producers', '-o', t + '.o'], { encoding: 'utf8' })
    if (r.status !== 0) throw new Error('wasm-opt: ' + String(r.stderr).slice(0, 600))
    const m = fs.readFileSync(t + '.o'); console.log('core', n, '->', m.length); if (m.length < n) body = m
    fs.unlinkSync(t); fs.unlinkSync(t + '.o')
  }
  out.push(Buffer.from([id]), enc(body.length), body)
}
fs.writeFileSync(dst, Buffer.concat(out)); console.log(b.length, '->', fs.statSync(dst).size)
