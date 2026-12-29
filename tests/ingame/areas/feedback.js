// The 0.4.2 user feedback: lists of entities, all online players, set target,
// effect commands, enchantments, head and feet, safe locations and `/carve`
// tab completion.
//   node tests/ingame/areas/feedback.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { Reader } = require('../lib/proto.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('feedback', { port: 25800 })
const NAME = 'Tester'

// The command names and the mobs `set target` is tried on.
const MOBS = { zombie: 'zombies', wolf: 'wolves', bee: 'bees', iron_golem: 'iron golems', enderman: 'endermen', piglin: 'piglins' }

const SCRIPT = `
on spawn of wolf:
    set {_p} to random element of all players in radius 50 around event-location
    set {_p::*} to all entities in radius 5 around event-location
    broadcast "f:spawnlist %size of {_p::*}%"
    broadcast "f:spawnrandom %random element out of {_p::*}%"

on damage:
    if victim is a player:
        broadcast "f:hit %attacker% (%damage cause%)"

command /flist:
    trigger:
        set {_p::*} to all entities in radius 8 around player
        send "f:size %size of {_p::*}% %size of all entities in radius 8 around player%"
        send "f:random %random element out of {_p::*}%"
        set {_i} to 2
        send "f:one %{_p::1}%"
        send "f:two %{_p::%{_i}%}%"

command /fonline:
    trigger:
        set {_p::*} to all online players
        send "f:online %size of online players% %{_p::*}% %size of all players%"

command /fench:
    trigger:
        send "f:ench %enchantments of player's tool%|"

command /fvar:
    trigger:
        set {_i} to diamond sword of sharpness 3 and unbreaking 2
        remove sharpness from enchantments of {_i}
        set enchantment level of unbreaking of {_i} to 3
        send "f:var %enchantments of {_i}%|%size of supported enchantments of {_i}%"

command /fbody:
    trigger:
        send "f:body %y of player's head% %y of player's feet% %type of block at player's feet%"

command /fsafe:
    trigger:
        set {_s} to safe location at location(8, 149, 8, world of player)
        send "f:safe %y of {_s}%"

command /ftpsafe:
    trigger:
        teleport player safely to location(-7.5, 149, -7.5, world of player)
        send "f:tp %y of player's feet%"

` + Object.entries(MOBS).map(([id, plural]) => `
command /ft${id.replace('_', '')}:
    trigger:
        set target of all ${plural} to player
        send "f:target ${id}"

command /fd${id.replace('_', '')}:
    trigger:
        set {_m} to first element of all ${plural}
        send "f:dist %distance between location of player and location of {_m}%"
`).join('')

t.run(async () => {
  const data = path.join(t.dir, 'plugins', 'data', 'carve')
  fs.mkdirSync(data, { recursive: true })
  fs.writeFileSync(path.join(data, 'config.sk'), 'enable effect commands: true\neffect command token: !\nallow ops to use effect commands: true\n')
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts: { 'feedback.carve': SCRIPT } })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the area script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|line \d+)/i.test(l))
  t.check('the script has no load errors', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  const pleb = await joinBot('Pleb', { port: t.port })
  t.cleanup(() => { bot.quit(); pleb.quit() })

  const text = (since, prefix, ms = 6000) => bot.waitText(prefix, { since, ms }).then((m) => (m ? m.text : null))
  const run = async (cmd, prefix, ms) => {
    const since = Date.now()
    bot.command(cmd)
    return text(since, prefix, ms)
  }

  srv.console('gamerule spawn_monsters false')
  srv.console('gamerule spawn_mobs false')
  srv.console('time set midnight')
  srv.console('difficulty normal')
  await sleep(1000)
  // A flat platform in the open: the spawn point's terrain differs per world.
  srv.console('fill -16 149 -16 16 149 16 stone')
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  srv.console('tp Pleb 0.5 150 -12.5')
  srv.console(`gamemode survival ${NAME}`)
  await sleep(1500)
  bot.pos = { x: 0.5, y: 150, z: 0.5 }

  // ---- lists of entities ----
  let s = Date.now()
  srv.console('summon pig 3.5 150 0.5')
  await sleep(500)
  // `on spawn` runs for spawn eggs, not for /summon.
  srv.console(`clear ${NAME}`)
  srv.console(`give ${NAME} wolf_spawn_egg`)
  bot.setHotbar(0)
  await sleep(800)
  bot.useOn(2, 149, 2)
  const spawnList = await text(s, 'f:spawnlist')
  t.check('a list of entities keeps every entity', /^f:spawnlist [2-9]$/.test(spawnList || ''), spawnList)
  const one = (line) => !!line && !/,| and /.test(line)
  const spawnRandom = await text(s, 'f:spawnrandom')
  t.check('random element of a list of entities is one entity', one(spawnRandom), spawnRandom)
  s = Date.now()
  const size = await run('flist', 'f:size')
  t.check('size of the list and of the expression match', /^f:size (\d+) \1$/.test(size || ''), size)
  for (const what of ['f:random', 'f:one', 'f:two']) {
    const line = await text(s, what)
    t.check(`${what.slice(2)} element is one entity`, one(line) && !line.includes('<none>'), line)
  }

  // ---- all online players ----
  const online = await run('fonline', 'f:online')
  t.check('all online players works as a list', /^f:online 2 (Tester and Pleb|Pleb and Tester) 2$/.test(online || ''), online)

  // ---- head, feet and safe locations ----
  const body = await run('fbody', 'f:body')
  t.check('head and feet locations', /^f:body 151\.6\d* 150 air$/.test(body || ''), body)
  const safe = await run('fsafe', 'f:safe')
  t.check('safe location stands on the ground', safe === 'f:safe 150', safe)
  srv.console('setblock 8 150 8 lava')
  srv.console('setblock 8 153 8 stone')
  await sleep(800)
  const safe2 = await run('fsafe', 'f:safe')
  t.check('safe location skips lava', safe2 === 'f:safe 154', safe2)
  const tp = await run('ftpsafe', 'f:tp')
  t.check('teleport safely puts the player on the ground', tp === 'f:tp 150', tp)
  srv.console('setblock 8 150 8 air')
  srv.console(`tp ${NAME} 0.5 150 0.5`)
  await sleep(1000)

  // ---- effect commands and enchantments ----
  const effect = async (line) => {
    const mark = srv.mark()
    bot.chat(line)
    const logged = await srv.waitLog(/Tester issued effect command: /, 5000, mark)
    await sleep(300)
    return !!logged
  }
  s = Date.now()
  t.check('an effect command is logged', await effect('!send "f:effect %player%" to player'))
  const eff = await text(s, 'f:effect')
  t.check('an effect command runs as the sender', eff === 'f:effect Tester', eff)
  t.check('the effect command is not sent as chat', !pleb.packets.some((p) => p.t >= s && p.data && (p.data.text || '').includes('!send')))
  s = Date.now()
  bot.chat('!frobnicate the server')
  t.check('errors go to the sender', !!await bot.waitText('understand', { since: s, ms: 6000 }))
  s = Date.now()
  pleb.chat('!send "f:pleb" to player')
  t.check('a player without permission chats normally', !!await bot.waitText('!send "f:pleb"', { since: s, ms: 6000 }))

  srv.console(`clear ${NAME}`)
  bot.setHotbar(0)
  await effect('!give diamond sword to player')
  await sleep(800)
  await effect('!enchant player\'s tool with sharpness 5')
  await sleep(500)
  await effect('!enchant player\'s tool with unbreaking 2')
  await sleep(500)
  const both = await run('fench', 'f:ench')
  t.check('effect commands give and enchant', !!both && both.includes('sharpness 5') && both.includes('unbreaking 2'), both)
  await effect('!remove sharpness from enchantments of player\'s tool')
  await sleep(500)
  const left = await run('fench', 'f:ench')
  t.check('removing one enchantment keeps the rest', left === 'f:ench unbreaking 2|', left)
  const v = await run('fvar', 'f:var')
  t.check('enchantments of an item in a variable', /^f:var unbreaking 3\|\d+$/.test(v || ''), v)

  // ---- tab completion ----
  const scriptDir = path.join(data, 'scripts')
  fs.mkdirSync(path.join(scriptDir, 'games'), { recursive: true })
  fs.writeFileSync(path.join(scriptDir, 'games', 'tag.carve'), 'command /ftag:\n    trigger:\n        send "f:tag"\n')
  fs.writeFileSync(path.join(scriptDir, '-off.carve'), 'on load:\n    broadcast "off"\n')
  const mark = srv.mark()
  srv.console('carve reload all')
  t.check('a script in a subfolder loads', !!await srv.waitLog(/Loaded|reloaded/i, 8000, mark))
  await sleep(500)
  const suggestions = []
  bot.on('packet', (p) => {
    if (p.name !== 'command_suggestions') return
    const r = new Reader(p.buffer)
    r.varint(); r.varint(); r.varint()
    const n = r.varint()
    const out = []
    for (let i = 0; i < n; i++) { out.push(r.str()); r.opt(() => r.component()) }
    suggestions.push(out.sort().join(','))
  })
  const complete = async (label, line, want) => {
    const before = suggestions.length
    bot.suggest(line)
    for (let i = 0; i < 80 && suggestions.length === before; i++) await sleep(50)
    const got = suggestions.length > before ? suggestions[before] : 'no reply'
    t.check(label, got === want, got)
  }
  await complete('/carve reload suggests scripts', '/carve reload ', 'all,feedback,games/tag')
  await complete('/carve enable suggests disabled scripts', '/carve enable ', 'all,off')
  await complete('/carve disable filters by what is typed', '/carve disable g', 'games/tag')

  // ---- set target ----
  // Each mob stands 9 blocks away. Neutral ones must leave the player alone
  // until the command, then hit or walk up.
  const reached = {}
  for (const [id, plural] of Object.entries(MOBS)) {
    const key = id.replace('_', '')
    srv.console('kill @e[type=!player]')
    srv.console(`tp ${NAME} 0.5 150 0.5`)
    srv.console(`effect give ${NAME} instant_health 1 5`)
    await sleep(2000)
    s = Date.now()
    srv.console(`summon ${id} 9.5 150 0.5`)
    await sleep(3000)
    const early = await text(s, `f:hit ${id.replace('_', ' ')}`, 100)
    const first = await run(`fd${key}`, 'f:dist')
    s = Date.now()
    const set = await run(`ft${key}`, 'f:target')
    let hit = null
    let last = first
    const dist = (l) => Number((l || '').split(' ')[1])
    for (let i = 0; i < 6 && !hit && !(dist(last) < 3); i++) {
      hit = await text(s, `f:hit ${id.replace('_', ' ')}`, 2000)
      last = (await run(`fd${key}`, 'f:dist')) || last
    }
    const came = dist(last) < dist(first) - 3
    reached[id] = !!(hit || came)
    t.check(`set target of all ${plural}: it attacks or comes`, !!set && !early && reached[id], `before: ${early ? 'hit' : 'quiet'} ${first}; after: ${hit} ${last}`)
  }
})
