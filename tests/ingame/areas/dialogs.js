// Dialogs: the bot gets the real show_dialog packet and answers it with
// custom_click_action. The packet is compared with the one `/dialog show`
// sends for the same dialog.
//   node tests/ingame/areas/dialogs.js
'use strict'
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('dialogs', { port: 25710 })

// The NBT of a show_dialog body with every tag type kept and the names of each
// compound sorted: the server writes them in its own order.
const SIZES = { 1: 1, 3: 4, 5: 4 }
function canonical (body) {
  let o = 1 // the inline marker
  const take = (n) => { const b = body.subarray(o, o + n); o += n; return b }
  const str = () => take(take(2).readUInt16BE()).toString('hex')
  const value = (type) => {
    if (type in SIZES) return take(SIZES[type]).toString('hex')
    if (type === 8) return str()
    if (type === 9) { const et = take(1)[0]; const n = take(4).readInt32BE(); return [et, ...Array.from({ length: n }, () => value(et))] }
    if (type !== 10) throw new Error(`unexpected tag ${type}`)
    const entries = []
    for (let et = take(1)[0]; et !== 0; et = take(1)[0]) entries.push([str(), et, value(et)])
    return entries.sort((a, b) => a[0].localeCompare(b[0]))
  }
  const type = take(1)[0]
  const out = JSON.stringify([body[0], type, value(type)])
  if (o !== body.length) throw new Error('bytes left over')
  return out
}

// The /shop dialog of dialogs.carve as SNBT, with the ids Carve chose.
const shopSnbt = (buy, close) => '{type:"minecraft:multi_action",title:{text:"Shop",color:"#ffaa00"},' +
  'body:[{type:"minecraft:plain_message",contents:{text:"Pick something nice"}},' +
  '{type:"minecraft:item",item:{id:"minecraft:diamond_sword",count:1},description:{contents:{text:"Sharp"}}}],' +
  'inputs:[{type:"minecraft:text",key:"name",label:{text:"Your name"},initial:"x",max_length:8},' +
  '{type:"minecraft:number_range",key:"amount",label:{text:"How many"},start:1.0f,end:64.0f,step:1.0f,initial:1.0f},' +
  '{type:"minecraft:boolean",key:"gift",label:{text:"Is it a gift?"},initial:false},' +
  '{type:"minecraft:single_option",key:"color",label:{text:"Color"},options:[{id:"0",display:{text:"Red"}},' +
  '{id:"1",display:{text:"Blue"}},{id:"2",display:{text:"Green"}}]}],' +
  `actions:[{label:{text:"Buy"},tooltip:{text:"Costs 5"},action:{type:"minecraft:dynamic/custom",id:"${buy}"}},` +
  '{label:{text:"Website"},action:{type:"minecraft:open_url",url:"https://example.com"}},' +
  `{label:{text:"Close"},action:{type:"minecraft:dynamic/custom",id:"${close}"}}],columns:2}`

// The /hostile dialog, its title and button text written with SNBT escapes.
const hostileSnbt = (id) => {
  const s = '"q\'q \\"x\\" \\\\ {a:1}]} \\u00e9\\u20ac\\U0001F600"'
  return `{type:"minecraft:multi_action",title:{text:${s}},actions:[{label:{text:${s}},` +
    `action:{type:"minecraft:dynamic/custom",id:"${id}"}}],columns:1}`
}

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, scripts: [path.join(__dirname, 'dialogs', 'dialogs.carve')], ops: ['Dialogs'] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 3000))
  const bot = await joinBot('Dialogs', { port: t.port })
  t.cleanup(() => bot.quit())
  let gone = false
  bot.once('end', () => { gone = true })
  await sleep(1000)

  const open = async (command, who = bot) => {
    await sleep(50)
    const since = Date.now()
    who.command(command)
    await who.waitPacket('show_dialog', () => true, 5000, since)
    return who.packets.find((p) => p.name === 'show_dialog' && p.t >= since)
  }
  const ids = (p) => p.data.dialog.actions.filter((a) => a.action.id).map((a) => a.action.id)
  const texts = (who, since) => who.packets.filter((p) => p.name === 'system_chat' && p.t >= since && p.data.text.startsWith('d:')).map((p) => p.data.text)
  // Send a click and collect Carve's messages.
  const click = async (id, values, who = bot) => {
    const since = Date.now()
    who.customClick(id, values)
    await sleep(700)
    return texts(who, since)
  }
  const answers = { name: 'Notch', amount: { float: 3 }, gift: true, color: '1' }
  // The same dialog from the vanilla command must be the same packet.
  const compare = async (label, ours, snbt) => {
    const since = Date.now()
    srv.console(`dialog show Dialogs ${snbt}`)
    await bot.waitPacket('show_dialog', () => true, 5000, since)
    const theirs = bot.packets.find((p) => p.name === 'show_dialog' && p.t >= since)
    const same = !!theirs && theirs.id === ours.id && theirs.data.body.length === ours.data.body.length &&
      canonical(theirs.data.body) === canonical(ours.data.body)
    t.check(`${label}: same packet as /dialog show`, same, theirs ? `id ${ours.id}, ${ours.data.body.length} and ${theirs.data.body.length} bytes` : 'no packet')
  }

  let p = await open('shop')
  t.check('show_dialog arrives', !!p && p.data.marker === 0 && p.data.left === 0)
  if (!p) return
  const d = p.data.dialog
  t.check('every input type is in it', d.inputs.map((i) => i.type.replace('minecraft:', '')).join() === 'text,number_range,boolean,single_option')
  t.check('button ids are Carve ids', ids(p).every((i) => /^carve:dlg\/[0-9a-f]{32}\/\d$/.test(i)), ids(p).join(' '))
  await sleep(1000)
  t.check('the bot stays connected', !gone)
  await compare('shop', p, shopSnbt(...ids(p)))

  const [buy] = ids(p)
  let got = await click('carve:dlg/' + '0'.repeat(32) + '/0', answers)
  t.check('a forged id does nothing', got.length === 0, got.join(' | '))

  const other = await joinBot('Other', { port: t.port })
  t.cleanup(() => other.quit())
  await sleep(1000)
  got = await click(buy, answers, other)
  t.check("another player's id does nothing", got.length === 0 && texts(bot, Date.now() - 800).length === 0, got.join(' | '))

  got = await click(buy, Buffer.from([10, 8, 0, 4, 0x6e, 0x61, 0x6d, 0x65, 0xff, 0xff]))
  t.check('a malformed payload is ignored', got.length === 0, got.join(' | '))

  got = await click(buy, answers)
  t.check('the event runs', got[0] === `d:click [Buy] [${buy}]`, got.join(' | '))
  t.check('the button code gets the answers', got[1] === 'd:bought 3 Blue true Notch', got.join(' | '))
  got = await click(buy, answers)
  t.check('a second click does nothing', got.length === 0, got.join(' | '))

  p = await open('shop')
  got = await click(ids(p)[0], { name: 'much too long a name', amount: { float: 1000 }, color: '9' })
  t.check('values are cut, clamped or unset', got[1] === 'd:bought 64 <none> <none> much too', got.join(' | '))

  p = await open('shop')
  got = await click(ids(p)[1], null)
  t.check('a button without code only runs the event', got.length === 1 && got[0].startsWith('d:click [Close]'), got.join(' | '))

  got = await click('mypack:yes', null)
  t.check('an id from elsewhere runs the event', got[0] === 'd:click [mypack:yes] [mypack:yes]', got.join(' | '))

  p = await open('hostile')
  await compare('hostile text', p, hostileSnbt(ids(p)[0]))

  p = await open('shop')
  let since = Date.now()
  bot.command('shut')
  t.check('close sends clear_dialog', !!await bot.waitPacket('clear_dialog', () => true, 5000, since))
  got = await click(ids(p)[0], answers)
  t.check('a closed dialog does not answer', got.length === 0, got.join(' | '))

  since = Date.now()
  bot.command('reopen')
  await sleep(1000)
  const order = bot.packets.filter((q) => q.t >= since && /_dialog$/.test(q.name)).map((q) => q.name)
  t.check('close then open keeps the new dialog', order.join() === 'clear_dialog,show_dialog', order.join())

  p = await open('plain')
  t.check('no buttons: a notice', !!p && p.data.dialog.type === 'minecraft:notice' && p.data.dialog.action.label.text === 'Close')

  p = await open('shop')
  since = Date.now()
  srv.console('carve reload all')
  await sleep(1500)
  got = await click(ids(p)[0], answers)
  t.check('a reload forgets the dialog', got.length === 0, got.join(' | '))

  const joiner = await joinBot('Joiner', { port: t.port, keep: undefined })
  t.cleanup(() => joiner.quit())
  t.check('a dialog from on join arrives', !!await joiner.waitPacket('show_dialog', (x) => x.dialog.title.text === 'Welcome', 5000))
  t.check('both bots are still connected', !gone && !srv.lines.some((l) => /Dialogs (lost connection|left the game)/.test(l)))
  const errors = srv.lines.filter((l) => /panicked|\[Carve\].*(error|warn)/i.test(l))
  t.check('no errors in the log', errors.length === 0, errors.slice(0, 3).join(' | '))
})
