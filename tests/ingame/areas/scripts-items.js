// Items, effects and world forms written the way Skript scripts write them.
//   node tests/ingame/areas/scripts-items.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('scripts-items', { port: 25870 })

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'scripts-items', 'scripts-items.carve')] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  const loadMsg = srv.lines.find((l) => /\[Carve\].*(error|Error|warning)/.test(l))
  t.check('no load errors or warnings', !loadMsg, loadMsg || '')
  const bot = await joinBot('Items', { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1000)

  const run = async (command) => {
    const at = Date.now()
    bot.command(command)
    await sleep(1500)
    const said = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= at && p.data.text.startsWith('si:')).map((p) => p.data.text)
    return { at, said }
  }
  const packet = (name, at) => bot.packets.find((p) => p.name === name && p.t >= at)

  let r = await run('sitems')
  t.check('an item in a variable is renamed and put in a slot', r.said.join() === 'si:Blade,si:7', r.said.join())

  console.log(bot.packets.filter((p) => p.name === 'system_chat' && p.data.text.startsWith('dbg:')).map((p) => p.data.text))
  r = await run('sworld')
  t.check('coordinates, directions, metadata and inventory names', r.said.join('|') === 'si:y=72|si:block=gold block|si:meta=2|si:inv=Inventory', r.said.join('|'))

  r = await run('smsg')
  t.check('two messages from one send', r.said.join() === 'si:a,si:b,si:done', r.said.join())
  t.check('a title is shown', !!packet('set_title_text', r.at))
  t.check('the tab header is set', !!packet('tab_list', r.at))
  t.check('the sound is played', !!packet('sound', r.at) || !!packet('sound_entity', r.at))

  const err = srv.lines.find((l) => /\[Carve\].*(error|Error|panic)|panicked/.test(l))
  t.check('no errors in the log', !err, err || '')
})
