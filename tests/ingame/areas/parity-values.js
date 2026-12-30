// Damage sources, equippable components, config nodes, text components and
// item values: what needs a server.
//   node tests/ingame/areas/parity-values.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('parity-values', { port: 25940 })
const NAME = 'Tester'
const DIR = path.join(__dirname, 'parity-values')

t.run(async () => {
  const scripts = fs.readdirSync(DIR).filter((f) => f.endsWith('.carve')).map((f) => path.join(DIR, f))
  // A run before this one may have left its settings.
  fs.rmSync(path.join(t.dir, 'plugins', 'data', 'carve', 'config.sk'), { force: true })
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop(60000)))
  t.check('carve loads the scripts', !!await srv.waitLog(/\[Carve\] Loaded \d+ script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|warning|line \d+)/i.test(l))
  t.check('no load errors or warnings', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1500)
  // Say `command` (or run it on the console) and expect each text.
  const expect = async (label, start, parts) => {
    const since = Date.now()
    start()
    const missing = []
    for (const part of parts) {
      if (!await bot.waitText(part, { since, ms: 8000 })) missing.push(part)
    }
    const got = bot.packets.filter((p) => p.t >= since && p.name === 'system_chat' && p.data).map((p) => p.data.text)
    t.check(label, missing.length === 0, missing.length ? `missing ${missing.join(' ')} got ${got.join(' | ')}` : '')
    await sleep(700)
    return got
  }
  const cmd = (c) => () => bot.command(c)
  const con = (c) => () => srv.console(c)

  // ---- damage sources ----
  srv.console(`gamemode survival ${NAME}`)
  srv.console('difficulty normal')
  await sleep(500)
  await expect('a custom source sets the damage type of a hit', cmd('dzap'), ['d:built magic', 'ds:magic:0', 'ds:direct'])
  await expect('damage x with a new source', cmd('dfall'), ['ds:fall:0', 'ds:direct'])
  srv.console(`execute at ${NAME} run summon pig ~3 ~ ~ {NoAI:1b}`)
  await sleep(1000)
  await expect('a source hurts an entity', cmd('dpig'), ['ds:lava:0.1'])
  srv.console(`execute at ${NAME} run summon zombie ~-3 ~ ~ {NoAI:1b}`)
  srv.console(`execute at ${NAME} run summon skeleton ~ ~ ~6 {NoAI:1b}`)
  await sleep(1500)
  await expect('causing and direct entity of an indirect hit',
    con(`damage ${NAME} 1 minecraft:arrow by @e[type=zombie,limit=1] from @e[type=skeleton,limit=1]`),
    ['ds:arrow:0.1', 'ds:indirect', 'ds:scales', 'ds:causing skeleton direct zombie', 'ds:has location'])
  srv.console('kill @e[type=!player]')
  srv.console(`gamemode creative ${NAME}`)
  await sleep(500)

  // ---- equippable components ----
  const clearInv = async () => { srv.console(`clear ${NAME}`); srv.console('kill @e[type=item]'); await sleep(700) }
  const use = async () => { const since = Date.now(); bot.useItem(0); await sleep(1200); return since }
  const sounds = (since) => bot.packets.filter((p) => p.t >= since && p.data && (p.name === 'sound' || p.name === 'sound_entity')).map((p) => JSON.stringify(p.data.sound))
  const wears = async (label, want) => expect(label, cmd('ewear'), [want])
  srv.console(`gamemode survival ${NAME}`)
  bot.setHotbar(0)
  await clearInv()
  let at = Date.now()
  bot.command('ehat')
  await sleep(1500)
  const raw = () => bot.packets.filter((p) => p.t >= at && /container_set|set_player_inventory/.test(p.name)).map((p) => p.buffer.toString('latin1')).join('')
  t.check('the component goes to the client', raw().includes('carve:over') && raw().includes('carve:model') && raw().includes('note_block.pling'))
  await expect('the server keeps the parts of the component', cmd('eread'), ['e:head|minecraft:block.note_block.pling|carve:over|carve:model'])
  at = await use()
  t.check('the new equip sound plays', sounds(at).some((s) => s.includes('note_block.pling')), sounds(at).join(' '))
  await wears('a stick with a head slot is worn on the head', 'e:head stick')

  srv.console(`item replace entity ${NAME} armor.head with air`)
  await clearInv()
  bot.command('enoswap')
  await sleep(1200)
  await use()
  await wears('an item that cannot swap stays in the hand', 'e:head <none>')
  await clearInv()
  srv.console(`give ${NAME} diamond_boots`)
  await sleep(900)
  await expect('the held item is changed in place', cmd('etool'), ['e:swap off'])
  at = await use()
  t.check('the changed held item cannot swap', !sounds(at).some((s) => s.includes('equip')), sounds(at).join(' '))

  // Wear a helmet, get hurt, read its wear.
  const hurtWearing = async (command) => {
    srv.console(`item replace entity ${NAME} armor.head with air`)
    await clearInv()
    bot.command(command)
    await sleep(1200)
    await use()
    await expect('it is worn', cmd('ewear'), ['e:head diamond helmet'])
    const since = Date.now()
    bot.command('ehurt')
    await sleep(1500)
    const got = bot.packets.filter((p) => p.t >= since && p.name === 'system_chat' && p.data).map((p) => p.data.text)
    srv.console(`effect give ${NAME} instant_health 1 3`)
    await sleep(1200)
    return got.filter((x) => x.startsWith('e:wear'))
  }
  const hard = await hurtWearing('ehard')
  const soft = await hurtWearing('esoft')
  t.check('a hit wears a normal helmet', hard.some((x) => x.includes('diamond')), hard.join(' '))
  t.check('a helmet that does not lose durability keeps it', soft.length === 0, soft.join(' '))

  // ---- on entities ----
  srv.console(`item replace entity ${NAME} armor.head with air`)
  await clearInv()
  srv.console('kill @e[type=!player]')
  await sleep(700)
  const spawn = async (kind) => {
    const since = Date.now()
    srv.console(`execute at ${NAME} run summon ${kind} ~2 ~ ~ {NoAI:1b}`)
    await sleep(1200)
    const e = bot.packets.filter((p) => p.t >= since && p.name === 'add_entity' && p.data && p.data.type.endsWith(kind)).pop()
    return e && e.data.entityId
  }
  const equipped = (id, since) => bot.packets.filter((p) => p.t >= since && p.name === 'set_equipment' && p.data && p.data.entityId === id).map((p) => JSON.stringify(p.data))
  bot.command('emob')
  await sleep(1200)
  const pig = await spawn('pig')
  at = Date.now()
  bot.interact(pig)
  await sleep(1200)
  t.check('an entity that is not allowed gets nothing', !equipped(pig, at).some((s) => s.includes('stick')), equipped(pig, at).join(' '))
  srv.console('kill @e[type=pig]')
  const husk = await spawn('husk')
  at = Date.now()
  bot.interact(husk)
  await sleep(1500)
  t.check('an allowed entity is equipped by right click', equipped(husk, at).some((s) => s.includes('stick')), equipped(husk, at).join(' '))
  await clearInv()
  srv.console(`give ${NAME} shears`)
  await sleep(900)
  at = Date.now()
  bot.interact(husk)
  await sleep(1500)
  t.check('shears take it off with its sound', sounds(at).some((s) => s.includes('anvil.land')), `${sounds(at).join(' ')} ${equipped(husk, at).join(' ')}`)
  srv.console('kill @e[type=!player]')

  // ---- dispensers ----
  const pos = bot.pos || { x: 0, y: -60, z: 0 }
  const [x, y, z] = [Math.floor(pos.x), Math.floor(pos.y), Math.floor(pos.z)]
  const dispense = async (arg) => {
    srv.console(`item replace entity ${NAME} armor.head with air`)
    await clearInv()
    srv.console(`setblock ${x + 1} ${y + 1} ${z} air`)
    srv.console(`setblock ${x + 1} ${y + 2} ${z} air`)
    await sleep(500)
    bot.command(`edisp ${arg}`)
    await sleep(1200)
    srv.console(`setblock ${x + 1} ${y + 1} ${z} dispenser[facing=west]`)
    await sleep(500)
    const since = Date.now()
    bot.useOn(x + 1, y + 1, z, 4)
    t.check(`the dispenser opens (${arg})`, !!await bot.waitPacket('open_screen', () => true, 5000, since))
    await sleep(700)
    bot.clickSlot(36, { mode: 1 })
    await sleep(700)
    bot.closeContainer()
    await sleep(500)
    await clearInv()
    srv.console(`setblock ${x + 1} ${y + 2} ${z} redstone_block`)
    await sleep(1500)
    const got = await expect(`read the head after the dispenser (${arg})`, cmd('ewear'), ['e:head'])
    return got.find((s) => s.startsWith('e:head'))
  }
  const yes = await dispense('yes')
  const no = await dispense('no')
  t.check('a dispensable item is put on', yes === 'e:head diamond helmet', yes)
  t.check('an item that is not dispensable is not', no === 'e:head <none>', no)
  srv.console(`gamemode creative ${NAME}`)
  await sleep(500)

  // ---- config nodes ----
  await expect('the config written on the first start is read as nodes', cmd('cfg'), ['g:number accuracy=4;carve;9|'])
  fs.writeFileSync(path.join(t.dir, 'plugins', 'data', 'carve', 'config.sk'), 'number accuracy: 2\neconomy: auto\n')
  bot.command('carve reload')
  await sleep(2500)
  await expect('a reload rereads the nodes', cmd('cfg'), ['g:number accuracy=2;auto;2|'])

  // ---- text displays ----
  await expect('the text of a text display is set, read and reset', cmd('dtext'), ['t:hello display|', 't:second|', 't:[]|'])

  // ---- colour, rarity, banner patterns, fire resistance ----
  bot.command('cgive')
  await sleep(1200)
  await expect('a dyed, epic item reaches the inventory', cmd('cread'), ['k:#b02e26|epic|'])
  bot.command('cheld')
  await sleep(800)
  await expect('the held item is dyed', cmd('cread'), ['k:#3c44aa|epic|'])
  bot.command('creset')
  await sleep(800)
  const reset = await expect('the held colour is reset', cmd('cread'), ['|epic|'])
  t.check('no colour is left after the reset', !reset.some((l) => l.includes('#')), reset.join(' '))
  bot.command('cbanner')
  await sleep(1200)
  await expect('a banner keeps its pattern', cmd('cbread'), ['k:red creeper banner pattern|'])
  const since = Date.now()
  bot.command('cfire')
  await sleep(1500)
  const given = bot.packets.filter((p) => p.t >= since && /container_set|set_player_inventory/.test(p.name)).map((p) => p.buffer.toString('latin1')).join('')
  t.check('a fire resistant item is given', given.includes('minecraft:is_fire'))
})
