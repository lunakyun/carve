// Server links, transfer, waypoints, mannequins, heads and sprites, cookies
// and the tick rate, checked in the real packets.
//   node tests/ingame/areas/modern.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { Reader, component } = require('../lib/proto.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('modern', { port: 25630 })

const uuidNbt = (r) => r.uuid()
// Vanilla formats, decoded by hand.
const DECODE = {
  server_links: (r) => Array.from({ length: r.varint() }, () => {
    const known = r.bool()
    return { label: known ? r.varint() : r.component().text, known, url: r.str() }
  }),
  transfer: (r) => ({ host: r.str(), port: r.varint() }),
  waypoint: (r) => {
    const w = { op: ['track', 'untrack', 'update'][r.varint()] }
    w.id = r.bool() ? uuidNbt(r) : r.str()
    w.style = r.str()
    w.color = r.bool() ? [r.u8(), r.u8(), r.u8()] : null
    w.type = r.varint()
    if (w.type === 1) w.pos = [r.varint() | 0, r.varint() | 0, r.varint() | 0]
    return w
  },
  // The mannequin's own entries (profile 17, description 19), as Carve sends them.
  set_entity_data: (r) => {
    const entityId = r.varint()
    if (r.left < 3 || r.u8() !== 17 || r.varint() !== 41) return null
    const d = { entityId }
    const full = r.bool()
    if (full) { d.id = r.uuid(); d.name = r.str() } else {
      if (r.bool()) d.name = r.str()
      if (r.bool()) d.id = r.uuid()
    }
    d.properties = Array.from({ length: r.varint() }, () => ({ name: r.str(), value: r.str(), signature: r.bool() ? r.str() : null }))
    d.patch = [r.u8(), r.u8(), r.u8(), r.u8()]
    if (r.u8() !== 19 || r.varint() !== 6) return null
    d.description = r.bool() ? r.component().text : null
    d.end = r.u8()
    d.left = r.left
    return d
  },
  system_chat: (r) => { const raw = r.nbt(); return { text: component(raw).text, raw, overlay: r.bool() } },
  ticking_state: (r) => ({ rate: r.f32(), frozen: r.bool() }),
  store_cookie: (r) => ({ key: r.str(), value: r.str() }),
  cookie_request: (r) => ({ key: r.str() }),
  add_entity: (r) => ({ entityId: r.varint(), uuid: r.uuid(), type: r.varint() }),
}

// Every head (`player`) and sprite in a component.
function objects (n, out = []) {
  if (Array.isArray(n)) n.forEach((x) => objects(x, out))
  else if (n && typeof n === 'object') {
    if (n.player) out.push({ head: n.player.name, color: n.color })
    if (n.sprite) out.push({ sprite: n.sprite, atlas: n.atlas, color: n.color })
    if (n.extra) objects(n.extra, out)
  }
  return out
}

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'modern', 'modern.carve')], ops: ['Modern'] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  t.check('no script errors', !srv.lines.some((l) => l.includes("Can't understand")), srv.lines.filter((l) => l.includes('[Carve]')).slice(0, 4).join(' | '))
  const bot = await joinBot('Modern', { port: t.port })
  t.cleanup(() => bot.quit())
  let gone = false
  bot.once('end', () => { gone = true })

  const got = [] // {name, data, t, error}
  bot.on('packet', (p) => {
    const dec = DECODE[p.name]
    if (!dec) return
    try {
      const data = dec(new Reader(p.buffer))
      if (data) got.push({ name: p.name, data, t: p.t })
    } catch (e) {
      // The server's own entity data has other entries.
      if (p.name !== 'set_entity_data') got.push({ name: p.name, data: {}, t: p.t, error: e.message })
    }
  })
  const wait = async (name, pred = () => true, since = 0, ms = 5000) => {
    const end = Date.now() + ms
    for (;;) {
      const hit = got.find((p) => p.name === name && p.t >= since && !p.error && pred(p.data))
      if (hit || Date.now() > end) return hit ? hit.data : null
      await sleep(50)
    }
  }
  const run = async (command) => { await sleep(50); const since = Date.now(); bot.command(command); return since }
  const chat = (start, since, ms) => wait('system_chat', (d) => d.text.startsWith(start), since, ms)
  const show = (d) => JSON.stringify(d)
  await sleep(1000)

  // ---- server links ----
  let since = await run('links')
  const links = await wait('server_links', (d) => d.length === 2, since)
  t.check('server links: a text label and the bug report type', !!links && links.some((l) => !l.known && l.label === 'Discord' && l.url === 'https://example.com/discord') && links.some((l) => l.known && l.label === 0 && l.url === 'https://example.com/bugs'), show(links))
  since = await run('mylink')
  const mine = await wait('server_links', (d) => d.length === 3, since)
  t.check('a link for one player is added to the others', !!mine && mine.some((l) => l.label === 'Mine'), show(mine))
  since = await run('unlink')
  const less = await wait('server_links', () => true, since)
  t.check('remove server link', !!less && less.length === 2 && !less.some((l) => l.label === 'Discord'), show(less))
  since = await run('nolinks')
  const none = await wait('server_links', () => true, since)
  t.check('clear server links sends an empty list', !!none && none.length === 0, show(none))

  // ---- transfer ----
  since = await run('go')
  const tr = await wait('transfer', () => true, since)
  t.check('transfer packet has the host and port', !!tr && tr.host === 'play.example.com' && tr.port === 25566, show(tr))
  t.check('on player transfer runs with host and port', !!await chat('m:transfer play.example.com 25566', since))

  // ---- waypoints ----
  since = await run('home')
  const add = await wait('waypoint', () => true, since)
  t.check('waypoint add', !!add && add.op === 'track' && add.id === 'carve:home' && add.style === 'minecraft:default' && !add.color && show(add.pos) === '[10,70,-20]', show(add))
  since = await run('move')
  const moved = await wait('waypoint', () => true, since)
  t.check('waypoint update', !!moved && moved.op === 'update' && show(moved.pos) === '[30,70,-20]', show(moved))
  since = await run('red')
  const red = await wait('waypoint', () => true, since)
  t.check('waypoint color and icon', !!red && red.op === 'track' && red.style === 'minecraft:bowtie' && show(red.color) === '[255,85,85]', show(red))
  since = Date.now()
  srv.console('execute in minecraft:the_nether run tp Modern 0 100 0')
  const away = await wait('waypoint', (d) => d.op === 'untrack', since)
  t.check('leaving the world removes the waypoint', !!away && away.id === 'carve:home', show(away))
  since = Date.now()
  srv.console('execute in minecraft:overworld run tp Modern 0 100 0')
  const back = await wait('waypoint', (d) => d.op === 'track', since)
  t.check('coming back adds it again', !!back && back.style === 'minecraft:bowtie', show(back))
  since = await run('forget')
  const removed = await wait('waypoint', () => true, since)
  t.check('waypoint remove', !!removed && removed.op === 'untrack' && removed.type === 0, show(removed))

  // ---- mannequins ----
  // Stand on the ground again, next to where the mannequin will be.
  srv.console('execute in minecraft:overworld run tp Modern 0.5 72 0.5')
  await sleep(1500)
  since = await run('npc')
  const npc = await wait('set_entity_data', (d) => d.name === 'Notch', since)
  t.check('mannequin profile data', !!npc && !npc.id && npc.properties.length === 0 && npc.description === 'Seller' && npc.end === 255 && npc.left === 0, show(npc))
  const spawned = npc && await wait('add_entity', (d) => d.entityId === npc.entityId, since, 2000)
  t.check('mannequin spawns', !!spawned, show(spawned))
  t.check('skin of mannequin reads back', !!await chat('m:npc Notch', since))
  if (npc) {
    since = Date.now()
    t.check('the look is sent again every second', !!await wait('set_entity_data', (d) => d.entityId === npc.entityId, since + 100, 2500))
    since = Date.now()
    bot.interact(npc.entityId)
    const click = await chat('m:clicked', since)
    t.check('on rightclick on a mannequin', !!click && click.text.includes('Seller'), click ? click.text : 'none')
    since = await run('reskin')
    const re = await wait('set_entity_data', (d) => d.name === 'jeb_', since)
    t.check('skin and description can be changed', !!re && re.description === null, show(re))
  }

  // ---- heads and sprites ----
  since = await run('icons')
  const head = await chat('m:head', since)
  const heads = head ? objects(head.raw) : []
  t.check('heads in a chat message', heads.map((h) => h.head).join() === 'Modern,Notch', show(head && head.raw))
  const stone = await chat('m:stone', since)
  const sprite = stone ? objects(stone.raw)[0] : null
  t.check('sprite in a chat message', !!sprite && sprite.sprite === 'block/stone' && sprite.atlas === 'minecraft:blocks' && !!sprite.color && !stone.overlay, show(stone && stone.raw))
  const bar = await wait('system_chat', (d) => d.overlay && d.text.startsWith('m:bar'), since)
  t.check('sprite in the action bar', !!bar && objects(bar.raw)[0]?.atlas === 'minecraft:items', show(bar && bar.raw))
  since = await run('typed <head:Notch><sprite:block/stone>')
  const typed = await chat('m:typed', since)
  t.check('tags a player typed stay text', !!typed && objects(typed.raw).length === 0 && typed.text.includes('<head:Notch>'), typed ? typed.text : 'none')

  // ---- cookies ----
  since = await run('bake')
  const stored = await wait('store_cookie', () => true, since)
  t.check('store cookie packet', !!stored && stored.key === 'carve:seen' && stored.value === 'cake', show(stored))
  since = await run('taste')
  const asked = await wait('cookie_request', () => true, since)
  t.check('cookie request packet', !!asked && asked.key === 'carve:seen', show(asked))
  const key = Buffer.from('carve:seen')
  const value = Buffer.from('cake')
  since = Date.now()
  bot.send('cookie_response', [key.length], key, [1, value.length], value)
  t.check('on cookie receive gets the answer', !!await chat('m:cookie seen cake', since))

  // ---- tick rate ----
  const timed = async (command, start, end) => {
    const from = await run(command)
    const a = await chat(start, from)
    if (!a) return null
    const t0 = got.find((p) => p.data === a).t
    const b = await chat(end, from, 8000)
    return b ? got.find((p) => p.data === b).t - t0 : null
  }
  const normal = await timed('timer', 'm:timer start', 'm:timer end')
  since = await run('fast')
  const state = await wait('ticking_state', (d) => d.rate === 40, since)
  t.check('tick rate packet', !!state && !state.frozen, show(state))
  t.check('server tick rate reads back', !!await chat('m:rate 40', since))
  // A slow rate, because a busy machine may not keep up with a fast one.
  since = await run('crawl')
  await wait('ticking_state', (d) => d.rate === 10, since)
  const slow = await timed('timer', 'm:timer start', 'm:timer end')
  t.check('wait follows ticks: longer at 10 ticks a second', !!normal && !!slow && slow > normal * 1.5, `${normal} ms at 20, ${slow} ms at 10`)
  since = await run('slow')
  t.check('reset server tick rate', !!await wait('ticking_state', (d) => d.rate === 20, since))
  since = await run('ice')
  const ice = await wait('ticking_state', (d) => d.frozen, since)
  t.check('freeze server', !!ice && !!await chat('m:frozen', since), show(ice))
  const ran = await chat('m:ice end', since, 4000)
  console.log(`[info] wait while frozen ${ran ? 'still runs' : 'does not run'}`)
  since = await run('thaw')
  t.check('unfreeze server', !!await wait('ticking_state', (d) => !d.frozen, since) && !!await chat('m:thawed', since))

  t.check('no packet failed to decode', !got.some((p) => p.error), show(got.filter((p) => p.error).map((p) => [p.name, p.error])))
  t.check('the bot is still connected', !gone)
  const bad = srv.lines.filter((l) => /panicked|trapped|wasm trap|\[Carve\].*(skipped a nested|could not)/i.test(l))
  t.check('no errors in the server log', bad.length === 0, bad.slice(0, 3).join(' | '))
})
