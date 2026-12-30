// The essentials: player UUIDs in variable names, event-inventory of windows
// Carve did not open, player prefix and suffix, blocks as values.
//   node tests/ingame/areas/essentials.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer, offlineUuid } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('essentials', { port: 25890 })
const here = (f) => path.join(__dirname, 'essentials', f)

t.run(async () => {
  const data = path.join(t.dir, 'plugins', 'data', 'carve')
  fs.rmSync(data, { recursive: true, force: true })
  fs.mkdirSync(data, { recursive: true })
  const config = (uuids) => fs.writeFileSync(path.join(data, 'config.sk'), `use player UUIDs in variable names: ${uuids}\n`)
  config(false)
  const scripts = fs.readdirSync(path.join(__dirname, 'essentials')).filter((f) => f.endsWith('.carve')).map(here)
  const srv = await startServer({ dir: t.dir, port: t.port, scripts, ops: ['Ess'] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('scripts load', !!await srv.waitLog(/\[Carve\] Loaded \d+ script/, 3000))
  const bad = srv.lines.find((l) => /\[Carve\].*(error|Error|warning)/.test(l))
  t.check('no load errors or warnings', !bad, bad || '')

  const bot = await joinBot('Ess', { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(1500)

  // Run something, give the chat lines that start with `prefix`.
  const heard = async (prefix, act, ms = 1200) => {
    const at = Date.now()
    act()
    await sleep(ms)
    return bot.packets.filter((p) => p.name === 'system_chat' && p.t >= at && p.data.text.startsWith(prefix)).map((p) => p.data.text).join(' ')
  }
  const cmd = async (c, prefix = '', ms = 1000) => heard(prefix || '\u0000', () => bot.command(c), ms)
  // A console command; `done` is the line to wait for on a slow machine.
  const con = async (c, done, ms = 700) => {
    const from = srv.mark()
    srv.console(c)
    if (done) await srv.waitLog(done, 15000, from)
    await sleep(ms)
    return srv.lines.slice(from).join('\n')
  }

  await containers({ t, srv, bot, heard, cmd, con })
  await blocks({ t, bot, heard, cmd, con })
  await affixes({ t, srv, bot, heard, cmd, con })
  await uuids({ t, srv, bot, heard, cmd, con, data, config })
})

async function containers ({ t, bot, heard, cmd, con }) {
  const x = Math.floor(bot.pos.x) + 2
  const y = Math.floor(bot.pos.y)
  const z = Math.floor(bot.pos.z)
  await con(`setblock ${x} ${y} ${z} chest[facing=north]`)
  await con(`item replace block ${x} ${y} ${z} container.0 with diamond 3`)
  const open = (bx, by, bz) => heard('open:', () => bot.useOn(bx, by, bz))
  const close = () => heard('close:', () => bot.closeContainer())

  let r = await open(x, y, z)
  t.check('chest: type, name, holder and a slot on open', /open:chest\|Chest\|chest\|3 diamond\|/.test(r), r)
  r = await heard('click:', () => bot.clickSlot(5))
  t.check('chest: click in the top inventory', /click:chest:5:3 diamond:/.test(r), r)
  r = await heard('click:', () => bot.clickSlot(27))
  t.check('chest: click below is the player inventory', /click:player:27:/.test(r), r)
  r = await cmd('wset 1', 'set:')
  t.check('chest: write a slot through the inventory value', r === 'set:7 emerald|', r)
  r = await close()
  t.check('chest: close still reads it', /close:chest:7 emerald\|/.test(r), r)
  r = await open(x, y, z)
  r = await heard('click:', () => bot.clickSlot(1))
  const took = bot.packets.filter((p) => p.name === 'set_cursor_item' || p.name === 'container_set_content').length
  t.check('chest: the written item is really there', r.includes('click:chest:1:'), `${r} ${took}`)
  await close()

  // A cancelled click keeps the item in the chest.
  await con(`item replace block ${x} ${y} ${z} container.0 with diamond 3`)
  await cmd('wdeny')
  await open(x, y, z)
  await heard('click:', () => bot.clickSlot(0))
  await close()
  r = await open(x, y, z)
  t.check('chest: cancel event on a click leaves the item', /\|3 diamond\|/.test(r), r)
  await close()
  await cmd('wallow')

  await cmd('wshut')
  const at = Date.now()
  r = await open(x, y, z)
  await sleep(300)
  t.check('cancel event on open: no window', !bot.packets.some((p) => p.name === 'open_screen' && p.t >= at), r)
  await cmd('wopen')

  // A stored value keeps pointing at its own chest.
  await con(`setblock ${x} ${y} ${z + 2} barrel[facing=up]`)
  await open(x, y, z)
  const kept = heard('kept:', () => bot.command('wkeep'), 4500)
  await sleep(500)
  await close()
  await open(x, y, z + 2)
  r = await kept
  t.check('a stored inventory writes to the chest it came from', r === 'kept:4 gold ingot|', r)
  await close()
  r = await open(x, y, z + 2)
  t.check('barrel: type and name', /open:barrel\|Barrel\|/.test(r), r)
  r = await cmd('wread 2', 'read:')
  t.check('barrel: nothing was written into it', r === 'read:<none>|', r)
  await close()

  // Large chest: the right half is the top three rows.
  await con(`setblock ${x} ${y} ${z} chest[facing=north,type=left]`)
  await con(`setblock ${x + 1} ${y} ${z} chest[facing=north,type=right]`)
  await con(`item replace block ${x + 1} ${y} ${z} container.0 with apple 2`)
  await con(`item replace block ${x} ${y} ${z} container.0 with dirt 4`)
  await open(x, y, z)
  r = await heard('click:', () => bot.clickSlot(40))
  t.check('large chest: both halves in one inventory', /click:chest:40:2 apple:4 dirt\|/.test(r), r)
  await close()

  for (const [block, type, name] of [
    ['furnace', 'furnace', 'Furnace'],
    ['hopper', 'hopper', 'Item Hopper'],
    ['shulker_box', 'shulker box', 'Shulker Box'],
    ['dispenser', 'dispenser', 'Dispenser'],
    ['ender_chest', 'ender chest', 'Ender Chest']
  ]) {
    await con(`setblock ${x} ${y} ${z} air`)
    await con(`setblock ${x + 1} ${y} ${z} air`)
    await con(`setblock ${x} ${y} ${z} ${block}`)
    r = await open(x, y, z)
    t.check(`${block}: type and name`, r.includes(`open:${type}|${name}|`), r)
    r = await cmd('wset 0', 'set:')
    t.check(`${block}: write and read a slot`, r === 'set:7 emerald|', r)
    await close()
  }

  r = await heard('click:', () => bot.clickSlot(36, { windowId: 0 }))
  t.check('own inventory: event-inventory is the player inventory', /click:player:36:/.test(r) && r.includes('click:own'), r)
  await heard('click:', () => bot.clickSlot(36, { windowId: 0 }))
  await con(`setblock ${x} ${y} ${z} air`)
}

async function blocks ({ t, bot, heard, cmd, con }) {
  const x = Math.floor(bot.pos.x) + 2
  const y = Math.floor(bot.pos.y)
  const z = Math.floor(bot.pos.z)
  const at = `${x} ${y} ${z}`
  await con(`setblock ${at} chest`)
  let r = await heard('', () => bot.command(`bkeep ${at}`), 2000)
  t.check('blocks: a block value is live, its type is a snapshot', r.includes('was chest') && r.includes(`kept:stone|chest|stone|x: ${x}, y: ${y}, z: ${z}`), r)
  t.check('blocks: passed to a block parameter', r.includes('fn:stone|stone|'), r)
  await con(`setblock ${at} dirt`)
  r = await cmd('bsaved', 'saved:')
  t.check('blocks: a saved block reads what is there now', r === 'saved:dirt|', r)
  // Creative: the block breaks on the first packet.
  await con('gamemode creative Ess')
  await sleep(500)
  r = await heard('', () => bot.breakBlock(x, y, z, { finish: false }), 1500)
  await con('gamemode survival Ess')
  t.check('blocks: event-block kept and passed on in on break', r.includes('broke:dirt|dirt|') && r.includes('fn:dirt|dirt|'), r)
  await con(`setblock ${at} air`)
  await con('item replace entity Ess hotbar.0 with oak_planks 4')
  bot.send && await sleep(300)
  r = await heard('placed:', () => bot.place(x, y, z), 1500)
  t.check('blocks: on place reads the placed block', r === 'placed:oak planks|', r)
  await con(`setblock ${at} air`)
  await con('clear Ess')
}

async function affixes ({ t, srv, bot, heard, cmd }) {
  const say = (text) => heard('', () => bot.chat(text))
  let r = await cmd('pre &c[VIP]_', 'set:')
  t.check('prefix and suffix set and read', r === 'set:[VIP]_| *|', r)
  r = await say('plain words &a<red>here')
  t.check('default chat shows prefix and suffix, the message as typed', r.includes('<[VIP]_Ess *> plain words &a<red>here'), r)
  r = await cmd('preof Ess', 'of:')
  t.check('prefix of a player by name', r === 'of:[VIP]_|', r)
  const gone = await joinBot('Gone', { port: t.port })
  await sleep(1000)
  await gone.quit()
  await sleep(1500)
  r = await cmd('preoff', 'off:')
  t.check('prefix of an offline player', r === 'off:gone|gone|', r)
  r = await cmd('unpre', 'now:')
  t.check('reset and delete', r === 'now:|', r)
  r = await say('after reset')
  t.check('no prefix: chat is left to the server', !r.includes('<[VIP]'), r)
  await cmd('pre <click:run_command:/op_Ess>x', 'set:')
  const at = Date.now()
  await say('tagged')
  const line = bot.packets.find((p) => p.name === 'system_chat' && p.t >= at && p.data.text.includes('tagged'))
  t.check('a click tag in a prefix is only text', !!line && line.data.text.includes('click:run_command') && !JSON.stringify(line.data).includes('click_event'), JSON.stringify(line && line.data))
  await cmd('pre kept', 'set:')
  await cmd('fmt')
  r = await say('formatted line')
  t.check('a chat format reaches the players', r.includes('F keptEss: formatted line'), r)
}

async function uuids ({ t, srv, bot, cmd, con, data, config }) {
  const id = offlineUuid('Ess')
  await con('carve vars set visits::ess 4')
  await con(`carve vars set kept::ess 1`)
  await con(`carve vars set kept::${id} 2`)
  let r = await con('carve uuids', /Nothing was changed/)
  t.check('uuids: a dry run counts and changes nothing', /saved under a player's name/.test(r) && /Nothing was changed/.test(r), r)
  r = await con('carve vars get visits::ess', /visits::ess\}/)
  t.check('uuids: the variable is still there', /= .*4/.test(r), r)
  r = await con('carve uuids confirm', /Moved \d+|Nothing was changed/)
  t.check('uuids: moved, with a backup', /Moved \d+ variable/.test(r), r)
  const backups = fs.readdirSync(data).filter((f) => f.startsWith('carve.redb.backup-'))
  t.check('uuids: the backup file is next to carve.redb', backups.length === 1 && fs.statSync(path.join(data, backups[0])).size > 0, backups.join())
  r = await con(`carve vars get visits::${id}`, /\{visits::/)
  t.check('uuids: moved to the UUID', /= .*4/.test(r), r)
  r = await con(`carve vars get kept::${id}`, /\{kept::/)
  t.check('uuids: the existing UUID variable was not overwritten', /= .*2/.test(r), r)
  r = await con('carve vars get kept::ess', /\{kept::ess\}/)
  t.check('uuids: and the old one stays', /= .*1/.test(r), r)
  config(true)
  await con('carve reload', /reloaded/)
  r = await cmd('uvisit', 'visits:')
  t.check('uuids: scripts read the moved variable', r === 'visits:5', r)
}
