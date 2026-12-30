// New content area: the newest mobs, mace, spear and wind charge, fall
// distance, the jukebox, and new items, blocks and sounds.
//   node tests/ingame/areas/new-content.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('new-content', { port: 25780 })
const NAME = 'Newcomer'
const MOBS = ['happy ghast', 'copper golem', 'nautilus', 'zombie nautilus', 'creaking', 'breeze', 'sulfur cube', 'camel husk', 'parched', 'armadillo', 'sniffer', 'bogged', 'frostbite', 'mannequin']

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'new-content', 'new.carve')], ops: [NAME] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  const loaded = await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000)
  const bad = srv.lines.filter((l) => /new\.carve\)/.test(l))
  t.check('carve loads the script without errors', !!loaded && !bad.length, bad.slice(0, 4).join(' | '))
  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  srv.console(`gamemode survival ${NAME}`)
  srv.console('time set midnight')
  srv.console('gamerule spawn_monsters false')
  srv.console('gamerule spawn_mobs false')
  await sleep(1000)

  // Run a command and collect the n: lines it causes.
  const run = async (cmd, ms = 900) => {
    const since = Date.now()
    bot.command(cmd)
    await sleep(ms)
    return bot.packets.filter((p) => p.name === 'system_chat' && p.t >= since && p.data.text.startsWith('n:')).map((p) => p.data.text)
  }
  const added = (type, since) => bot.packets.filter((p) => p.name === 'add_entity' && p.t >= since && p.data.type === type).map((p) => p.data.entityId).pop()
  const arena = async () => { await run('nclear'); await run('narena', 1500) }
  const show = (a) => a.join(' | ')
  await arena()

  // ---- mobs ----
  for (let i = 0; i < MOBS.length; i++) {
    const got = await run(`nm${i}`)
    const m = MOBS[i]
    t.check(`${m}: spawns, is a, all`, got.includes(`n:is ${m}`) && got.some((l) => l.startsWith(`n:count ${m} `) && !l.endsWith(' 0')) , show(got))
  }
  await run('nclear')
  let got = await run('ncreaking', 1500)
  t.check('on damage of sniffer', got.includes('n:hurt sniffer'), show(got))
  got = await run('nbreeze', 2000)
  t.check('on death of breeze', got.includes('n:died breeze'), show(got))
  await arena()
  let since = Date.now()
  await run('nchicken', 400)
  let id = added('chicken', since)
  since = Date.now()
  bot.interact(id)
  t.check('on rightclick on a chicken is an entity click', !!await bot.waitText('n:clicked chicken', { since, ms: 3000 }), `id ${id}`)

  // Pumpkin only runs `on spawn` for spawn eggs, buckets and dispensers.
  await arena()
  await run('ngive egg')
  since = Date.now()
  bot.useOn(0, 99, 2)
  t.check('on spawn of armadillo (spawn egg)', !!await bot.waitText('n:spawned armadillo', { since, ms: 3000 }))

  // ---- fall distance ----
  await arena()
  await run('npig')
  got = await run('nfallpig')
  t.check('fall distance of an entity: set and read', got.some((l) => /n:pigfall 7/.test(l)), show(got))

  // ---- mace smash ----
  await arena()
  await run('ngive mace')
  since = Date.now()
  await run('npig', 300)
  id = added('pig', since)
  got = await run('nfallme', 200)
  since = Date.now()
  bot.attack(id)
  await sleep(1200)
  got = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= since).map((p) => p.data.text).filter((l) => l.startsWith('n:'))
  let hit = got.find((l) => l.startsWith('n:dmg'))
  t.check('mace smash: attacker, victim, cause', !!hit && /v=pig /i.test(hit) && hit.includes(`a=${NAME}`) && /c=mace_smash/.test(hit), show(got))
  t.check('mace smash: fall damage bonus', !!hit && parseFloat(hit.split(' d=')[1]) > 5, hit || show(got))

  // ---- spear jab ----
  await arena()
  await run('ngive spear')
  await sleep(2500) // the jab cooldown
  since = Date.now()
  await run('npig', 300)
  bot.look(0, 20)
  await sleep(200)
  since = Date.now()
  bot.jab()
  await sleep(1500)
  got = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= since).map((p) => p.data.text).filter((l) => l.startsWith('n:'))
  hit = got.find((l) => l.startsWith('n:dmg'))
  t.check('spear jab: attacker, victim, damage, cause', !!hit && /v=pig /i.test(hit) && hit.includes(`a=${NAME}`) && /c=spear/.test(hit) && parseFloat(hit.split(' d=')[1]) > 0, show(got))

  // ---- wind charge thrown by hand ----
  await arena()
  await run('ngive charge')
  await run('npig', 300)
  bot.look(0, 20)
  await sleep(200)
  since = Date.now()
  bot.useItem(0, 0, 20)
  await sleep(2500)
  got = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= since).map((p) => p.data.text).filter((l) => l.startsWith('n:'))
  hit = got.find((l) => l.startsWith('n:dmg') && /v=pig /i.test(l))
  t.check('thrown wind charge: attacker, victim, damage, cause', !!hit && hit.includes(`a=${NAME}`) && /c=wind_charge/.test(hit) && / d=0\.5/.test(hit), show(got))
  t.check('thrown wind charge: on projectile hit on an entity', got.some((l) => l.startsWith('n:phit')), show(got))

  // ---- shoot and spawn ----
  await arena()
  await run('npig', 300)
  bot.look(0, 20)
  await sleep(200)
  got = await run('nshoot', 2500)
  t.check('shoot wind charge from player', got.some((l) => /n:shot wind.charge/.test(l)), show(got))
  hit = got.find((l) => l.startsWith('n:dmg') && /v=pig /i.test(l))
  t.check('shot wind charge: hit is seen with a cause', !!hit && /c=wind_charge/.test(hit), show(got))
  t.check('shot wind charge: on projectile hit', got.some((l) => l.startsWith('n:phit')), show(got))
  got = await run('nwind')
  t.check('spawn a wind charge', got.some((l) => /n:wind wind.charge [1-9]/.test(l)), show(got))

  // ---- items and blocks ----
  got = await run('nitems', 1200)
  t.check('new items are given', got.includes('n:items ok') && got.includes('n:has heavy core') && got.includes('n:has diamond spear'), show(got))
  await arena()
  got = await run('nblocks', 1500)
  t.check('new blocks are set and read', got.some((l) => /heavy.core.*polished.calcite/.test(l)), show(got))

  // ---- jukebox ----
  await arena()
  since = Date.now()
  got = await run('njuke', 1200)
  t.check('play music disc: read in the same run', got.some((l) => /n:queued disc=music.disc.cat/.test(l)) && got.includes('n:queued playing'), show(got))
  got = await run('njstate')
  t.check('jukebox has the disc and plays', got.some((l) => /n:state disc=music.disc.cat/.test(l)) && got.includes('n:state playing') && !got.includes('n:state silent'), show(got))
  since = Date.now()
  await run('njswap')
  t.check('a second disc drops the first one', added('item', since) !== undefined)
  got = await run('njstate')
  t.check('insert a disc named by a variable', got.some((l) => /n:state disc=music.disc.pigstep/.test(l)) && got.includes('n:state playing'), show(got))
  await arena()
  await run('njuke', 1200)
  since = Date.now()
  got = await run('njeject')
  t.check('eject disc: empty at once', got.some((l) => /n:ejected disc=(<none>)?$/.test(l)), show(got))
  t.check('eject disc drops the item', added('item', since) !== undefined)
  got = await run('njstate')
  t.check('after eject the jukebox is silent', got.includes('n:state silent') && !got.includes('n:state playing'), show(got))
  await run('njvar')
  got = await run('njstate')
  t.check('insert music disc by words', got.some((l) => /n:state disc=music.disc.creator.music.box/.test(l)), show(got))
  const errsBefore = srv.lines.length
  await run('njempty')
  t.check('no jukebox there is a script error', srv.lines.slice(errsBefore).some((l) => /there is no jukebox at/.test(l)), show(srv.lines.slice(errsBefore).slice(-4)))
  since = Date.now()
  await run('nsound')
  const snd = bot.packets.find((p) => (p.name === 'sound' || p.name === 'sound_entity') && p.t >= since && /music_disc\.cat/.test(p.data.sound))
  t.check('play sound "music_disc.cat" to player', !!snd, snd ? snd.data.sound : 'no sound packet')

  const errs = srv.lines.filter((l) => /panic|\[Carve\].*(could not|failed)/i.test(l))
  t.check('no panics in the log', !errs.length, errs[0] || '')
})
