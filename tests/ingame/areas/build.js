// Build area: the syntax of the parity module (command blocks, hives, lids,
// repair, books, game effects, leashes, hoppers, pistons, new events, ...).
//   node tests/ingame/areas/build.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')
const { statusPing } = require('../lib/status.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('build', { port: 25850 })
const NAME = 'Tester'

t.run(async () => {
  const srv = await startServer({
    dir: t.dir, port: t.port, ops: [NAME], scripts: [path.join(__dirname, 'build', 'build.carve')],
  })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the build script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|line \d+)/i.test(l))
  t.check('build script has no load errors', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  bot.on('packet', (p) => { if (p.name === 'disconnect' && p.data) console.log(`kicked: ${p.data.text}`) })

  const said = async (part, since, ms = 6000) => {
    const m = await bot.waitText(part, { since, ms })
    return m ? m.text : null
  }
  // Run /name and wait for the "b:<tag>" reply.
  const run = async (name, tag, ms) => {
    const since = Date.now()
    bot.command(name)
    const reply = await said(`b:${tag}`, since, ms)
    t.check(`/${name} answers`, !!reply, 'no reply')
    return { since, reply }
  }
  const data = async (cmd, re) => {
    const from = srv.lines.length
    srv.console(cmd)
    const line = await srv.waitLog(re, 3000, from)
    return line ? String(line) : srv.lines.slice(from).join(' | ').slice(0, 300)
  }
  const has = async (name, cmd, re) => {
    const out = await data(cmd, re)
    t.check(name, re.test(out), out)
  }

  await sleep(1500)
  srv.console('fill -4 100 -4 14 100 10 stone')
  srv.console(`tp ${NAME} 0.5 101 0.5`)
  await sleep(2500)
  bot.moveTo(0.5, 101, 0.5)
  await sleep(500)
  if (!t.check('bot still connected', !bot.closed)) return

  await run('pblocks', 'blocks')

  let r = await run('pcond', 'cond')
  t.check('command block is conditional', /conditional=true/.test(r.reply || ''), r.reply)

  r = await run('plid', 'lid')
  const opened = await bot.waitPacket('block_event', (d) => d.x === 3 && d.param === 1, 3000, r.since)
  t.check('lid opens (block event)', !!opened)
  t.check('lid closes', !!await bot.waitPacket('block_event', (d) => d.x === 3 && d.param === 0, 3000, r.since))

  await run('phive', 'hive')
  await sleep(500)
  await has('bee is stored in the hive', 'data get block 4 101 2', /bees.*minecraft:bee/)
  r = await run('prelease', 'release')
  t.check('bee is released', !!await bot.waitPacket('add_entity', (d) => d.type === 'bee', 3000, r.since))

  r = await run('pfurnace', 'furnace')
  t.check('furnace times are set and read', /b:furnace [23][\d.]+ seconds.* \/ 10 seconds/.test(r.reply || ''), r.reply)

  await run('ploot', 'loot')
  await sleep(500)
  await has('loot is generated into the chest', 'data get block 6 101 2', /Items.*id/)

  const hold = async (item) => {
    srv.console(`item replace entity ${NAME} weapon.mainhand with ${item}`)
    await sleep(600)
  }
  await hold('diamond_pickaxe')
  r = await run('ptool', 'repair')
  t.check('repair takes damage off', /b:repair 70 (0|<none>)/.test(r.reply || ''), r.reply)

  // The held item as the client now sees it.
  const sees = (since, pred) => Promise.race([
    bot.waitPacket('set_player_inventory', (d) => d.item && d.item.components && pred(d.item.components), 3000, since),
    bot.waitPacket('container_set_slot', (d) => d.item && d.item.components && pred(d.item.components), 3000, since),
    bot.waitPacket('container_set_content', (d) => d.items.some((i) => i && i.components && pred(i.components)), 3000, since),
  ])
  r = await run('pfireproof', 'fireproof')
  t.check('tool is fire resistant', !!await sees(r.since, (c) => c.damage_resistant === 'minecraft:is_fire'))

  await hold('written_book[written_book_content={title:"T",author:"A",pages:["hi"]}]')
  r = await run('pbook', 'book')
  t.check('book opens', !!await bot.waitPacket('open_book', () => true, 3000, r.since))

  await hold('firework_rocket')
  r = await run('pfirework', 'firework')
  t.check('rocket has a firework effect', !!await sees(r.since, (c) => c.fireworks && c.fireworks.explosions.some((e) => e.shape === 2 && e.trail && e.colors.length === 2)))

  r = await run('pplay', 'play')
  t.check('bone meal game effect', !!await bot.waitPacket('level_event', (d) => d.event === 1505, 3000, r.since))
  t.check('smoke game effect', !!await bot.waitPacket('level_event', (d) => d.event === 2000, 3000, r.since))

  r = await run('pmobs', 'mobs')
  t.check('love hearts entity effect', !!await bot.waitPacket('entity_event', (d) => d.event === 18, 3000, r.since))
  t.check('axolotl plays dead', !!await bot.waitPacket('set_entity_data', (d) => d.bytes[19] === 1, 3000, r.since))
  t.check('cow is poisoned', srv.lines.some((l) => /Applied effect .* to Cow/.test(l)))

  const cow = [...bot.entities.values()].find((e) => e.type === 'cow' && Math.abs(e.x - 2.5) < 0.1 && Math.abs(e.z - 5.5) < 0.1)
  if (t.check('cow is visible', !!cow)) {
    srv.console(`tp ${NAME} 2.5 101 3.5`)
    await sleep(1000)
    bot.moveTo(2.5, 101, 3.5)
    await sleep(200)
    srv.console(`tp ${cow.uuid} 2.5 101 5.0`)
    await sleep(300)
  }
  // A click right after a teleport is sometimes dropped by the server: click again.
  for (let i = 0; cow && i < 4; i++) {
    bot.attack(cow.entityId)
    await sleep(500)
    const since = Date.now()
    bot.command('pclicked')
    r = { reply: await said('b:clicked', since) }
    if (/\d/.test(r.reply || '')) break
  }
  t.check('last attack date is known', /b:clicked .*\d/.test(r.reply || ''), r.reply)
  r = await run('pleash', 'leash')
  t.check('leash holder is the player', (r.reply || '').includes(NAME), r.reply)

  r = await run('ptags', 'tags')
  t.check('custom tag holds its item', r.reply === 'b:tags yes', r.reply)
  r = await run('prun', 'run')
  t.check('run function by name', r.reply === `b:run ${NAME} 3`, r.reply)

  let since = Date.now()
  bot.command('pmisc')
  const hum = await said('b:humidity', since)
  t.check('humidity of the biome, first login known', /b:humidity 0\.\d known/.test(hum || ''), hum)
  const yaw = await said('b:yaw', since)
  t.check('location keeps its yaw, last login known', yaw === 'b:yaw 90 known', yaw)
  await has('teleport turns the player', `data get entity ${NAME} Rotation`, /data: \[90(\.0)?f, 30/)

  r = await run('pdisplay', 'display')
  t.check('display rotation is set and read', /b:display .*1/.test(r.reply || ''), r.reply)

  await run('pitem', 'item')
  await sleep(300)
  await has('item never despawns', 'data get entity @e[type=item,limit=1] Age', /-32768/)

  // Events.
  since = Date.now()
  srv.console(`item replace entity ${NAME} weapon.mainhand with egg`)
  await sleep(500)
  bot.useItem(0, 0, 60)
  t.check('egg is made to hatch', !!await bot.waitPacket('add_entity', (d) => d.type === 'chicken', 5000, since))

  const ping = await statusPing(t.port).catch(() => null)
  t.check('players hidden from the server list', ping && ping.players && ping.players.online === 0, ping && JSON.stringify(ping.players))

  r = await run('penderman', 'enderman')
  await sleep(1000)
  const ender = [...bot.entities.values()].find((e) => e.type === 'enderman')
  if (t.check('enderman is visible', !!ender)) {
    srv.console(`tp ${NAME} -4.5 101 0.5`)
    await sleep(1000)
    bot.moveTo(-4.5, 101, 0.5)
    await sleep(200)
    srv.console('tp @e[type=enderman,limit=1] -6.5 101 0.5')
    await sleep(300)
    since = Date.now()
    bot.attack(ender.entityId)
    t.check('on enderman enrage', !!await said('b:enrage', since))
  }
  srv.console('kill @e[type=enderman]')

  r = await run('phopper', 'hopper')
  const init = await said('b:initiator', r.since)
  t.check('initiator of a hopper move is the hopper', /x: 8, y: 101, z: 2/.test(init || ''), init)

  srv.console('setblock 10 101 2 piston[facing=east]')
  await sleep(300)
  r = await run('ppiston', 'piston')
  const moved = await said('b:moved', r.since)
  t.check('moved blocks of a piston', moved === 'b:moved 1', moved)
  t.check('on block physics', !!await said('b:physics', 0, 1000))

  srv.console(`tp ${NAME} 0.5 101 0.5`)
  await sleep(1000)
  bot.moveTo(0.5, 101, 0.5)
  await run('pbed', 'bed')
  srv.console('setblock 0 101 2 red_bed[facing=south,part=foot]')
  srv.console('setblock 0 101 3 red_bed[facing=south,part=head]')
  await sleep(800)
  since = Date.now()
  bot.useOn(0, 101, 2)
  t.check('on player deep sleep', !!await said('b:deep sleep', since, 12000))

  const failed = srv.lines.filter((l) => /\[Carve\].*(build\.carve:\d+|panic)/i.test(l))
  t.check('no script errors at run time', !failed.length, failed.slice(0, 5).join(' | '))
})
