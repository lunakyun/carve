// Entity clicks: `on rightclick on a creature` runs once per click.
//   node tests/ingame/areas/entity-click.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('entity-click', { port: 25770 })

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'entity-click', 'entity-click.carve')], ops: ['Clicker'] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  const bot = await joinBot('Clicker', { port: t.port })
  t.cleanup(() => bot.quit())
  let from = Date.now()
  const seen = () => {
    const got = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= from && p.data.text.startsWith('ec:')).map((p) => p.data.text)
    from = Date.now()
    return got
  }
  srv.console('kill @e[type=!player]')
  await sleep(1500)
  // Fresh mobs at the bot's feet: the server ignores clicks out of reach, and mobs walk.
  const spawn = async () => {
    const at = Date.now()
    bot.command('ecspawn')
    await sleep(700)
    const find = (type) => bot.packets.filter((p) => p.name === 'add_entity' && p.t >= at && p.data.type === type).map((p) => p.data.entityId).pop()
    return [find('pig'), find('cow')]
  }
  let [pig, cow] = await spawn()
  t.check('pig and cow spawn', pig !== undefined && cow !== undefined, `${pig} ${cow}`)
  seen()
  bot.interact(pig)
  await sleep(600)
  let got = seen()
  t.check('a click runs the event', got.length === 1 && got[0].startsWith('ec:creature'), got.join(' | '))
  bot.interact(pig); bot.interact(pig, { hand: 1 })
  await sleep(600)
  got = seen()
  t.check('both hands of one click run it once', got.length === 1, got.join(' | '))
  bot.interact(pig); await sleep(300); bot.interact(pig)
  await sleep(600)
  got = seen()
  t.check('two clicks run it twice', got.length === 2, got.join(' | '))
  ;[pig, cow] = await spawn()
  seen()
  bot.interact(pig); bot.interact(cow)
  await sleep(600)
  got = seen()
  t.check('clicks on two entities both count', got.filter((s) => s.startsWith('ec:creature')).length === 2, got.join(' | '))
  t.check('only the cow runs the cow trigger', got.filter((s) => s === 'ec:cow').length === 1, got.join(' | '))
  const errs = srv.lines.filter((l) => /\[Carve\].*(error|panic)/i.test(l))
  t.check('no errors in the log', !errs.length, errs[0] || '')
})
