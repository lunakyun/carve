// skript-gui style GUIs: the user's paging example, slots that can't be
// taken (click, shift click, number key, drag, double click), and switching
// from one GUI to another.
//   node tests/ingame/areas/gui.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('gui', { port: 25810 })

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'gui', 'gui.carve')] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  const loadMsg = srv.lines.find((l) => /\[Carve\].*(error|Error|warning)/.test(l))
  t.check('no load errors or warnings', !loadMsg, loadMsg || '')
  const bot = await joinBot('Gui', { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1000)

  const since = () => Date.now()
  // The window's slots, from the packets of the open window.
  const view = () => {
    const slots = []
    const from = bot.packets.map((p) => p.name).lastIndexOf('open_screen')
    for (const p of bot.packets.slice(from)) {
      if (!p.data || p.data.windowId !== bot.window.id) continue
      if (p.name === 'container_set_content') p.data.items.forEach((it, i) => { slots[i] = it })
      else if (p.name === 'container_set_slot') slots[p.data.slot] = p.data.item
    }
    return slots.slice(0, 9).map((it) => (it ? it.name.replace('minecraft:', '') : '.')).join(' ')
  }
  const open = async (command) => {
    await sleep(100)
    const at = since()
    bot.command(command)
    const screen = await bot.waitPacket('open_screen', () => true, 5000, at)
    await sleep(600)
    return screen
  }
  const click = async (slot, opts) => {
    const at = since()
    bot.clickSlot(slot, opts)
    await sleep(700)
    return bot.packets.filter((p) => p.name === 'system_chat' && p.t >= at && p.data.text.startsWith('g:')).map((p) => p.data.text)
  }
  const has = async () => {
    const at = since()
    bot.command('ghas')
    await sleep(700)
    return bot.packets.filter((p) => p.name === 'system_chat' && p.t >= at && p.data.text.startsWith('g:')).map((p) => p.data.text).join(', ')
  }

  srv.console('give Gui stone 5')
  await sleep(700)

  // ---- the user's example ----
  let screen = await open('gshop')
  t.check('the gui opens with its title', screen && screen.title === 'Shop', screen ? screen.title : 'none')
  t.check('page 1', view() === 'arrow . . diamond emerald . . . arrow', view())
  let said = await click(8)
  t.check('next page button runs', said.join() === 'g:next', said.join())
  t.check('page 2 is shown in the open window', view() === 'arrow . . apple . . . . arrow', view())
  said = await click(0)
  t.check('previous page button runs', said.join() === 'g:prev', said.join())
  t.check('page 1 again', view() === 'arrow . . diamond emerald . . . arrow', view())

  // ---- nothing can be taken or put ----
  await click(3)
  await click(3, { mode: 1 }) // shift click
  await click(3, { mode: 2, button: 3 }) // number key
  await click(3, { mode: 4 }) // drop
  await click(0, { mode: 1 }) // shift click on a button (page 1: nothing to do)
  await click(36, { mode: 1 }) // shift click the stone in the hotbar
  await click(36) // pick the stone up
  await click(1) // put it on an empty slot
  // drag it over two empty slots
  await click(-999, { mode: 5, button: 0 })
  await click(1, { mode: 5, button: 1 })
  await click(2, { mode: 5, button: 1 })
  await click(-999, { mode: 5, button: 2 })
  await click(6, { mode: 6 }) // double click collects
  await click(36) // put it back
  t.check('the window is unchanged', view() === 'arrow . . diamond emerald . . . arrow', view())
  let at = since()
  bot.closeContainer()
  t.check('on gui close runs', !!await bot.waitText('g:closed', { since: at }))
  await sleep(500)
  let r = await has()
  t.check('the stone is still there and nothing was taken', r === 'g:stone kept, g:nothing taken', r)

  // ---- removable slots, and one gui opening another ----
  await open('gfree')
  t.check('second gui script: first window', view() === 'apple . . . . . . . stick', view())
  at = since()
  bot.clickSlot(8)
  screen = await bot.waitPacket('open_screen', (d) => d.title === 'Second', 5000, at)
  t.check('a slot opens another gui', !!screen)
  await sleep(700)
  said = await click(4)
  t.check('clicks work in the gui opened from a gui', said.join() === 'g:second clicked', said.join())
  bot.closeContainer()
  await sleep(500)
  await open('gfree')
  await click(0, { mode: 1 })
  bot.closeContainer()
  await sleep(500)
  at = since()
  bot.command('ghas')
  await sleep(1500)
  const got = bot.packets.filter((p) => p.name === 'system_chat' && p.t >= at).map((p) => p.data.text).join(', ')
  t.check('a removable item can be taken', got.includes('g:has apple'), got)

  const err = srv.lines.find((l) => /\[Carve\].*(error|Error|panic)|panicked/.test(l))
  t.check('no errors in the log', !err, err || '')
})
