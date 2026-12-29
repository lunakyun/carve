// Wire helpers for the 26.4.1 (protocol 779) play state: a byte reader, network
// NBT, text components and the registries the decoders map ids to.
'use strict'
const fs = require('fs')
const path = require('path')

const REF = process.env.PUMPKIN_REF_DIR ||
  path.resolve(__dirname, '../../../../pumpscript/.ref/pumpkin-031/assets')

const cache = {}
function asset (file) {
  if (!(file in cache)) {
    try { cache[file] = JSON.parse(fs.readFileSync(path.join(REF, file), 'utf8')) } catch { cache[file] = null }
  }
  return cache[file]
}

// name -> id maps turned around, built on first use
const lookups = {}
function byId (kind) {
  if (lookups[kind]) return lookups[kind]
  const out = []
  if (kind === 'entity' || kind === 'item' || kind === 'effect') {
    const j = asset({ entity: 'entities.json', item: 'items.json', effect: 'effect.json' }[kind]) || {}
    for (const [name, v] of Object.entries(j)) out[v.id] = name
  } else if (kind === 'block_state') {
    const j = asset('blocks.json')
    for (const b of (j && j.blocks) || []) for (const s of b.states || []) out[s.id] = b.name
  } else {
    const file = { sound: 'sounds.json', particle: 'particles.json', screen: 'screens.json' }[kind]
    const j = asset(file)
    if (Array.isArray(j)) j.forEach((n, i) => { out[i] = n })
  }
  lookups[kind] = out
  return out
}
const nameOf = (kind, id) => byId(kind)[id] || null

function packetNames (state, dir = 'clientbound') {
  const j = asset('packets.json')
  const names = []
  if (j) for (const [n, id] of Object.entries(j[dir][state])) names[id] = n
  return names
}
function packetIds (state, dir = 'serverbound') {
  const j = asset('packets.json')
  return j ? { ...j[dir][state] } : {}
}

class Reader {
  constructor (buf, off = 0) { this.b = buf; this.o = off }
  get left () { return this.b.length - this.o }
  need (n) { if (this.o + n > this.b.length) throw new RangeError('packet too short') }
  u8 () { this.need(1); return this.b[this.o++] }
  i8 () { this.need(1); return this.b.readInt8(this.o++) }
  bool () { return this.u8() !== 0 }
  i16 () { this.need(2); const v = this.b.readInt16BE(this.o); this.o += 2; return v }
  u16 () { this.need(2); const v = this.b.readUInt16BE(this.o); this.o += 2; return v }
  i32 () { this.need(4); const v = this.b.readInt32BE(this.o); this.o += 4; return v }
  i64 () { this.need(8); const v = this.b.readBigInt64BE(this.o); this.o += 8; return v }
  f32 () { this.need(4); const v = this.b.readFloatBE(this.o); this.o += 4; return v }
  f64 () { this.need(8); const v = this.b.readDoubleBE(this.o); this.o += 8; return v }
  bytes (n) { this.need(n); const v = this.b.subarray(this.o, this.o + n); this.o += n; return v }
  varint () {
    let n = 0; let shift = 0; let b
    do { b = this.u8(); n |= (b & 0x7f) << shift; shift += 7 } while (b & 0x80)
    return n
  }
  varlong () {
    let n = 0n; let shift = 0n; let b
    do { b = this.u8(); n |= BigInt(b & 0x7f) << shift; shift += 7n } while (b & 0x80)
    return BigInt.asIntN(64, n)
  }
  str () { const n = this.varint(); return this.bytes(n).toString('utf8') }
  uuid () { const h = this.bytes(16).toString('hex'); return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}` }
  opt (fn) { return this.bool() ? fn() : null }
  pos () {
    const v = this.b.readBigInt64BE((this.need(8), this.o)); this.o += 8
    return {
      x: Number(BigInt.asIntN(26, v >> 38n)),
      y: Number(BigInt.asIntN(12, v)),
      z: Number(BigInt.asIntN(26, v >> 12n)),
    }
  }
  // Packed low-precision vector (velocity since 1.21.9).
  lpvec () {
    const first = this.u8()
    if (first === 0) return { x: 0, y: 0, z: 0 }
    const second = this.u8()
    const mid = this.i32()
    const packed = BigInt(first | (second << 8)) | (BigInt(mid) << 16n)
    const header = Number(packed & 7n)
    let scale = header & 3
    if (header & 4) scale = (this.varint() << 2) | (header & 3)
    const q = (sh) => Number((packed >> sh) & 0x7fffn)
    const f = (v) => ((v / 32766) - 0.5) / 0.5 * scale
    return { x: f(q(3n)), y: f(q(18n)), z: f(q(33n)) }
  }
  // Network NBT: a type byte, then the payload with no root name.
  nbt () {
    const t = this.u8()
    return t === 0 ? null : this.tag(t)
  }
  tag (t) {
    switch (t) {
      case 1: return this.i8()
      case 2: return this.i16()
      case 3: return this.i32()
      case 4: return this.i64()
      case 5: return this.f32()
      case 6: return this.f64()
      case 7: return [...this.bytes(this.i32())]
      case 8: return this.bytes(this.u16()).toString('utf8')
      case 9: { const et = this.u8(); const n = this.i32(); const a = []; for (let i = 0; i < n; i++) a.push(this.tag(et)); return a }
      case 10: {
        const o = {}
        for (;;) {
          const ct = this.u8()
          if (ct === 0) return o
          const k = this.bytes(this.u16()).toString('utf8')
          o[k] = this.tag(ct)
        }
      }
      case 11: { const n = this.i32(); const a = []; for (let i = 0; i < n; i++) a.push(this.i32()); return a }
      case 12: { const n = this.i32(); const a = []; for (let i = 0; i < n; i++) a.push(this.i64()); return a }
      default: throw new Error(`bad NBT tag ${t}`)
    }
  }
  component () { return component(this.nbt()) }
  // Item stack (1.20.5+): count, id, then component patches. Component data
  // has no length prefix, so a stack with patches ends the readable part.
  item () {
    const count = this.varint()
    if (count <= 0) return null
    const id = this.varint()
    const add = this.varint()
    const remove = this.varint()
    const it = { id, name: nameOf('item', id), count, patched: add + remove }
    // Components with a known wire format are decoded into it.components;
    // the first unknown one ends the readable part as before.
    const comps = {}
    for (let i = 0; i < add; i++) {
      const cid = this.varint()
      const dec = ITEM_COMPONENTS[cid]
      if (!dec) { it.partial = true; it.unknownComponent = cid; it.components = comps; this.o = this.b.length; return it }
      comps[dec[0]] = dec[1](this)
    }
    if (add > 0) it.components = comps
    for (let i = 0; i < remove; i++) this.varint()
    return it
  }
}

// Enchantment registry ids are alphabetical in 26.4 (pumpkin-data enchantment.rs).
const ENCHANTMENTS = ['aqua_affinity', 'bane_of_arthropods', 'binding_curse', 'blast_protection', 'breach', 'channeling',
  'density', 'depth_strider', 'efficiency', 'feather_falling', 'fire_aspect', 'fire_protection', 'flame', 'fortune',
  'frost_walker', 'impaling', 'infinity', 'knockback', 'looting', 'loyalty', 'luck_of_the_sea', 'lunge', 'lure',
  'mending', 'multishot', 'piercing', 'power', 'projectile_protection', 'protection', 'punch', 'quick_charge',
  'respiration', 'riptide', 'sharpness', 'silk_touch', 'smite', 'soul_speed', 'sweeping_edge', 'swift_sneak', 'thorns',
  'unbreaking', 'vanishing_curse', 'wind_burst']
const RARITIES = ['common', 'uncommon', 'rare', 'epic']
const list = (r, fn) => { const n = r.varint(); const a = []; for (let i = 0; i < n; i++) a.push(fn()); return a }
const enchList = (r) => list(r, () => { const id = r.varint(); return { id, name: ENCHANTMENTS[id] || `#${id}`, level: r.varint() } })
// Wire formats from pumpkin-protocol codec/data_component.rs; ids from data_component.json.
const ITEM_COMPONENTS = {
  0: ['custom_data', (r) => r.nbt()],
  1: ['max_stack_size', (r) => r.varint()],
  2: ['max_damage', (r) => r.varint()],
  3: ['damage', (r) => r.varint()],
  4: ['unbreakable', () => true],
  6: ['custom_name', (r) => r.component()],
  9: ['item_name', (r) => r.component()],
  10: ['item_model', (r) => r.str()],
  11: ['lore', (r) => list(r, () => r.component())],
  12: ['rarity', (r) => RARITIES[r.varint()]],
  // A set of damage types: a tag name (after a 0), or n-1 registry ids.
  27: ['damage_resistant', (r) => { const n = r.varint(); if (n === 0) return r.str(); const ids = []; for (let i = 1; i < n; i++) ids.push(r.varint()); return ids }],
  72: ['fireworks', (r) => ({ flight: r.varint(), explosions: list(r, () => ({ shape: r.varint(), colors: list(r, () => r.i32()), fade: list(r, () => r.i32()), trail: r.bool(), twinkle: r.bool() })) })],
  13: ['enchantments', enchList],
  17: ['custom_model_data', (r) => ({
    floats: list(r, () => r.f32()), flags: list(r, () => r.bool()), strings: list(r, () => r.str()), colors: list(r, () => r.i32()),
  })],
  18: ['tooltip_display', (r) => ({ hide: r.bool(), hidden: list(r, () => r.varint()) })],
  19: ['repair_cost', (r) => r.varint()],
  21: ['enchantment_glint_override', (r) => r.bool()],
  46: ['stored_enchantments', enchList],
  48: ['dyed_color', (r) => r.i32()],
  16: ['attribute_modifiers', (r) => list(r, () => {
    const m = { attribute: r.varint(), id: r.str(), amount: r.f64(), operation: r.varint(), slot: r.varint(), display: r.varint() }
    if (m.display === 2) m.text = r.component()
    return m
  })],
  23: ['food', (r) => ({ nutrition: r.varint(), saturation: r.f32(), canAlwaysEat: r.bool() })],
  24: ['consumable', (r) => {
    const c = { seconds: r.f32(), animation: r.varint(), sound: optSound(r), particles: r.bool() }
    c.effects = list(r, () => {
      const type = r.varint()
      if (type !== 0) throw new Error(`consume effect ${type} is not decoded`)
      const effects = list(r, () => {
        const e = { id: r.varint(), amplifier: r.varint(), duration: r.varint(), ambient: r.bool(), particles: r.bool(), icon: r.bool() }
        r.bool() // no hidden effect
        return e
      })
      return { type, effects, probability: r.f32() }
    })
    return c
  }],
  26: ['use_cooldown', (r) => ({ seconds: r.f32(), group: r.bool() ? r.str() : null })],
  28: ['tool', (r) => ({
    rules: list(r, () => ({ blocks: idSet(r), speed: r.bool() ? r.f32() : null, correct: r.bool() ? r.bool() : null })),
    defaultSpeed: r.f32(), damagePerBlock: r.varint(), creative: r.bool(),
  })],
  32: ['equippable', (r) => {
    const e = { slot: r.varint(), sound: optSound(r) }
    if (r.bool()) e.asset = r.str()
    if (r.bool()) e.overlay = r.str()
    if (r.bool()) e.entities = idSet(r)
    Object.assign(e, { dispensable: r.bool(), swappable: r.bool(), damageOnHurt: r.bool(), onInteract: r.bool(), shearable: r.bool() })
    e.shearSound = optSound(r)
    return e
  }],
  34: ['glider', () => true],
}

// A sound: registry id + 1, or 0 and then its name and an optional range.
function optSound (r) {
  if (!r.bool()) return null
  const n = r.varint()
  if (n) return n - 1
  const name = r.str()
  if (r.bool()) r.f32()
  return name
}
// An id set: 0 and a tag name, or the length + 1 and the ids.
function idSet (r) {
  const n = r.varint()
  if (n === 0) return r.str()
  const ids = []
  for (let i = 0; i < n - 1; i++) ids.push(r.varint())
  return ids
}

// Turn an NBT text component into {text, color, bold..., click, hover, parts}.
// `text` is the plain string with every child and translation argument joined.
function component (n) {
  const out = { text: '', color: null, click: null, hover: null, raw: n }
  const walk = (c, inherit) => {
    if (c == null) return
    if (typeof c !== 'object') { out.text += String(c); return }
    if (Array.isArray(c)) { c.forEach((x) => walk(x, inherit)); return }
    const color = c.color || inherit
    if (!out.color && color) out.color = color
    for (const k of ['bold', 'italic', 'underlined', 'strikethrough', 'obfuscated']) if (c[k]) out[k] = true
    const click = c.click_event || c.clickEvent
    if (click && !out.click) out.click = { action: click.action, value: click.url || click.command || click.value || click.page || null }
    const hover = c.hover_event || c.hoverEvent
    if (hover && !out.hover) {
      const v = hover.value ?? hover.contents ?? hover.text
      out.hover = { action: hover.action, text: v && typeof v === 'object' && !hover.id ? component(v).text : (hover.id || (v == null ? null : String(v))) }
    }
    if (c.text != null) out.text += String(c.text)
    else if (c[''] != null) out.text += String(c[''])
    if (c.translate) {
      out.translate = out.translate || c.translate
      const args = c.with || []
      const lang = asset('en_us_java.json') || {}
      const fmt = lang[c.translate] || c.fallback || c.translate
      if (args.length) {
        let i = 0
        out.text += fmt.replace(/%(\d+\$)?s/g, (_, pos) => {
          const a = args[pos ? parseInt(pos) - 1 : i++]
          return a == null ? '' : component(a).text
        })
      } else out.text += fmt
    }
    if (c.extra) c.extra.forEach((x) => walk(x, color))
  }
  walk(n, null)
  return out
}

module.exports = { Reader, component, nameOf, byId, packetNames, packetIds, asset, REF }
