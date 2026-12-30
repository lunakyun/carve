// Custom items area: components on the wire, eating, attack damage, mining,
// stacking, wearing, item events, refresh and reload.
//   node tests/ingame/areas/custom-items.js
'use strict'
const fs = require('fs')
const path = require('path')
const { area } = require('../lib/area.js')
const { startServer } = require('../lib/server.js')
const { joinBot } = require('../lib/bot.js')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const t = area('custom-items', { port: 25620 })
const NAME = 'Tester'
const SCRIPT = path.join(__dirname, 'custom-items', 'custom-items.carve')
// Window 0 slot of a player inventory slot.
const winSlot = (s) => s < 9 ? 36 + s : s < 36 ? s : s === 40 ? 45 : 44 - s
// Attribute registry ids.
const ARMOR = 1
const ATTACK_DAMAGE = 3
const ATTACK_SPEED = 5
const MAX_HEALTH = 23

t.run(async () => {
  const srv = await startServer({ dir: t.dir, port: t.port, ops: [NAME], scripts: [SCRIPT] })
  t.cleanup(async () => t.check('server stops cleanly', await srv.stop()))
  t.check('carve loads the script', !!await srv.waitLog(/\[Carve\] Loaded 1 script/, 5000))
  const errLine = srv.lines.find((l) => /\[Carve\].*(error|warn)/i.test(l))
  t.check('script loads without errors', !errLine, errLine || '')

  const bot = await joinBot(NAME, { port: t.port })
  t.cleanup(() => bot.quit())
  await sleep(800)

  const view = () => {
    const slots = []
    for (const p of bot.packets) {
      if (!p.data) continue
      if (p.name === 'set_player_inventory') { slots[winSlot(p.data.slot)] = p.data.item; continue }
      if (p.data.windowId !== 0) continue
      if (p.name === 'container_set_content') { slots.length = 0; p.data.items.forEach((it, i) => { slots[i] = it }) } else if (p.name === 'container_set_slot') slots[p.data.slot] = p.data.item
    }
    return slots
  }
  const desc = (it) => it ? `${it.name} x${it.count} ${JSON.stringify(it.components || {}, (k, v) => k === 'raw' || k === 'parts' ? undefined : v)}${it.partial ? ' partial@' + it.unknownComponent : ''}` : 'empty'
  const comps = (it) => (it && it.components) || {}
  const customId = (it) => {
    const d = comps(it).custom_data
    const m = d && JSON.stringify(d).match(/ruby_sword|apple_pie|ruby_helmet|ruby_pick|coin/)
    return m ? m[0] : null
  }
  const find = (pred) => { const v = view(); const i = v.findIndex((it) => it && pred(it)); return i < 0 ? null : { slot: i, item: v[i] } }
  const custom = (id) => find((it) => customId(it) === id)
  const held = () => view()[winSlot(0)]
  const text = (s, part, ms = 4000) => bot.waitText(part, { since: s, ms }).then((m) => m ? m.text : null)
  const run = async (cmd, wait, ms = 6000) => {
    const since = Date.now()
    bot.command(cmd)
    const m = wait ? await text(since, wait, ms) : null
    await sleep(400)
    return m
  }
  // Clear the inventory, then give one custom item: it lands in hotbar slot 0.
  const only = async (id) => {
    await run('ciclear', 'ci:cleared')
    bot.setHotbar(0)
    await run(`cigive ${id}`, 'ci:gave')
    return custom(id)
  }
  const attr = (since, id, value) => bot.waitPacket('update_attributes', (d) => {
    const a = d.entityId === bot.entityId && Object.values(d.attributes)
    const got = d.attributes && a && entry(d.attributes, id)
    return !!got && Math.abs(total(got) - value) < 0.01
  }, 4000, since)
  const names = require('../lib/proto.js').asset('attributes.json') || {}
  const nameOfAttr = (id) => Object.keys(names).find((n) => names[n].id === id) || `#${id}`
  const entry = (attributes, id) => attributes[nameOfAttr(id)]
  const total = (a) => a.value + a.modifiers.reduce((n, m) => n + (m.operation === 0 ? m.amount : 0), 0)

  // ---- components on the wire ----
  let s = await only('ruby_sword')
  let c = comps(s && s.item)
  const d = desc(s && s.item)
  t.check('sword: every component is readable', !!s && !s.item.partial, d)
  t.check('sword: diamond sword with the id in custom_data', !!s && s.item.name === 'diamond_sword' && customId(s.item) === 'ruby_sword', d)
  t.check('sword: name and lore', c.custom_name && c.custom_name.text.includes('Ruby Sword') && c.lore && c.lore.length === 2 && c.lore[1].text.includes('Made of ruby'), d)
  t.check('sword: model, rarity, glint', c.item_model === 'myserver:ruby_sword' && c.rarity === 'epic' && c.enchantment_glint_override === true, d)
  t.check('sword: max stack 1, max damage 500, damage 0', c.max_stack_size === 1 && c.max_damage === 500 && (c.damage || 0) === 0, d)
  const mods = c.attribute_modifiers || []
  const mod = (id) => mods.filter((m) => m.attribute === id)
  t.check('sword: one attack damage modifier of 8 (9 in total)', mod(ATTACK_DAMAGE).length === 1 && mod(ATTACK_DAMAGE)[0].amount === 8, JSON.stringify(mods))
  t.check('sword: one attack speed modifier of -2.4 (1.6 in total)', mod(ATTACK_SPEED).length === 1 && Math.abs(mod(ATTACK_SPEED)[0].amount + 2.4) < 1e-6, JSON.stringify(mods))
  t.check('sword: use cooldown of 2 s', c.use_cooldown && c.use_cooldown.seconds === 2 && c.use_cooldown.group === 'carve:item/ruby_sword', d)

  s = await only('apple_pie')
  c = comps(s && s.item)
  t.check('pie: food component', c.food && c.food.nutrition === 6 && c.food.saturation === 8 && c.food.canAlwaysEat === true, desc(s && s.item))
  const fx = c.consumable && c.consumable.effects[0] && c.consumable.effects[0].effects[0]
  t.check('pie: consumable of 1 s with regeneration 2 for 5 s', c.consumable && c.consumable.seconds === 1 && c.consumable.animation === 1 && fx && fx.id === 9 && fx.amplifier === 1 && fx.duration === 100, desc(s && s.item))

  s = await only('ruby_helmet')
  c = comps(s && s.item)
  t.check('helmet: equippable on the head, glider', c.equippable && c.equippable.slot === 4 && c.glider === true, desc(s && s.item))

  s = await only('ruby_pick')
  c = comps(s && s.item)
  t.check('pick: tool component (stone and logs, speed 30, 3 damage per block)', c.tool && c.tool.rules.length === 2 && c.tool.rules[0].blocks[0] === 1 && c.tool.rules[0].speed === 30 && c.tool.rules[1].blocks === 'minecraft:logs' && c.tool.damagePerBlock === 3, desc(s && s.item))

  // ---- values ----
  s = await only('ruby_sword')
  await run('cigive apple_pie', 'ci:gave')
  let since = Date.now()
  await run('cicheck', 'ci:one ruby_sword')
  t.check('tool is custom item', !!await text(since, 'ci:is yes', 500))
  t.check('player has custom item', !!await text(since, 'ci:has yes', 500))
  t.check('custom item id of tool', !!await text(since, 'ci:id ruby_sword', 500))
  const ids = bot.packets.filter((p) => p.t >= since && p.data && /ci:one /.test(p.data.text || '')).map((p) => p.data.text.split('ci:one ')[1])
  t.check('all custom items', ids.join(',') === 'apple_pie,coin,ruby_helmet,ruby_pick,ruby_sword', ids.join(','))
  await run('ciremove', 'ci:removed')
  t.check('remove custom item takes only it', !custom('apple_pie') && !!custom('ruby_sword'), view().filter(Boolean).map(desc).join(' | '))
  await run('cislot', 'ci:slot')
  t.check('set slot to custom item', customId(view()[winSlot(4)]) === 'apple_pie', desc(view()[winSlot(4)]))
  await run('ciclear', 'ci:cleared')
  await run('ciplain', 'ci:plain')
  bot.setHotbar(0)
  since = Date.now()
  await run('cicheck', 'ci:id')
  t.check('a plain diamond sword is not the custom item', !!await text(since, 'ci:is no', 500) && !!await text(since, 'ci:id <none>', 500))

  // ---- stack size ----
  await run('ciclear', 'ci:cleared')
  await run('cimany', 'ci:many')
  const counts = view().filter((it) => customId(it) === 'coin').map((it) => it.count).sort((a, b) => b - a)
  t.check('40 coins with max stack 16 make 16, 16, 8', counts.join(',') === '16,16,8', counts.join(','))

  // ---- a floor to stand on ----
  srv.console(`gamemode survival ${NAME}`)
  srv.console('gamerule spawn_mobs false')
  srv.console('gamerule spawn_monsters false')
  for (let x = -2; x <= 3; x++) for (let z = -2; z <= 2; z++) srv.console(`setblock ${x} 100 ${z} minecraft:obsidian`)
  srv.console(`tp ${NAME} 0.5 101 0.5`)
  await sleep(1500)
  bot.pos = { x: 0.5, y: 101, z: 0.5 }
  bot.moveTo(0.5, 101, 0.5)
  await sleep(500)

  // ---- right click and cooldown ----
  await only('ruby_sword')
  since = Date.now()
  bot.useItem()
  t.check('on right click runs for the sword', !!await text(since, 'ci:glow'))
  await sleep(200)
  since = Date.now()
  bot.useItem()
  t.check('no right click during the cooldown', !await text(since, 'ci:glow', 700))
  await sleep(2200)
  since = Date.now()
  bot.useItem()
  t.check('right click again after the cooldown', !!await text(since, 'ci:glow'))
  await run('ciclear', 'ci:cleared')
  await run('ciplain', 'ci:plain')
  since = Date.now()
  bot.useItem()
  t.check('no right click trigger for a plain sword', !await text(since, 'ci:glow', 700))

  // ---- attack damage and on hit ----
  const hitPig = async () => {
    srv.console('kill @e[type=pig]')
    await sleep(1500)
    const at = Date.now()
    srv.console('summon minecraft:pig 2.0 101 0.5')
    const pig = await bot.waitPacket('add_entity', (p) => p.type === 'pig', 5000, at)
    await sleep(1500) // full attack strength
    if (!pig) return { dmg: null }
    const from = Date.now()
    bot.attack(pig.entityId)
    const m = await text(from, 'ci:damage', 3000)
    await sleep(500)
    return { dmg: m && parseFloat(m.split('ci:damage ')[1]), from }
  }
  let h = await hitPig()
  t.check('plain diamond sword hits for 3.5 hearts', h.dmg === 3.5, String(h.dmg))
  t.check('no on hit for a plain sword', !await text(h.from, 'ci:hit', 500))
  await only('ruby_sword')
  h = await hitPig()
  t.check('ruby sword hits for 4.5 hearts', h.dmg === 4.5, String(h.dmg))
  const hitMsg = await text(h.from, 'ci:hit', 2000)
  t.check('on hit has attacker and victim', !!hitMsg && hitMsg.includes(NAME) && /pig/i.test(hitMsg), hitMsg || 'none')
  srv.console('kill @e[type=pig]')

  // ---- eating ----
  await only('apple_pie')
  await run('cigive apple_pie', 'ci:gave')
  await run('cihunger', 'ci:hungry')
  since = Date.now()
  bot.useItem()
  t.check('pie is not eaten at once', !await text(since, 'ci:ate', 500))
  t.check('on eat runs when the pie is eaten', !!await text(since, 'ci:ate', 4000))
  const fed = await bot.waitPacket('set_health', (p) => p.food === 10, 3000, since)
  t.check('pie feeds 6 (food 4 to 10)', !!fed, JSON.stringify((bot.packets.filter((p) => p.name === 'set_health').pop() || {}).data))
  t.check('pie gives regeneration 2', !!await bot.waitPacket('update_mob_effect', (p) => p.entityId === bot.entityId && p.id === 9 && p.amplifier === 1, 3000, since))
  await sleep(500)
  t.check('one pie was used up', held() && held().count === 1, desc(held()))
  // Stopping early is not eating.
  since = Date.now()
  bot.useItem()
  await sleep(300)
  bot.send('player_action', Buffer.from([5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
  bot.setHotbar(1)
  t.check('no on eat when eating is stopped', !await text(since, 'ci:ate', 2500))
  bot.setHotbar(0)

  // ---- mining ----
  await only('ruby_pick')
  srv.console('setblock 2 101 0 minecraft:stone')
  await sleep(700)
  since = Date.now()
  bot.breakBlock(2, 101, 0, { finish: false })
  t.check('on left click', !!await text(since, 'ci:left'))
  await sleep(600)
  bot.send('player_action', Buffer.concat([Buffer.from([3]), pos(2, 101, 0), Buffer.from([1, 90])]))
  const broke = await text(since, 'ci:broke')
  t.check('on break runs for the custom pick', !!broke && broke.includes('stone'), broke || 'none')
  await sleep(800)
  t.check('breaking a block costs 3 durability', comps(held()).damage === 3, desc(held()))
  await run('ciclear', 'ci:cleared')
  await run('ciplain', 'ci:plain')
  bot.setHotbar(2)
  srv.console('setblock 2 101 0 minecraft:stone')
  await sleep(700)
  since = Date.now()
  bot.breakBlock(2, 101, 0)
  t.check('no on break for a plain pick', !await text(since, 'ci:broke', 1500))
  bot.setHotbar(0)

  // ---- wearing ----
  await only('ruby_helmet')
  since = Date.now()
  bot.useItem()
  t.check('on wear', !!await text(since, 'ci:wear'))
  await sleep(600)
  t.check('right click puts the helmet on', customId(view()[5]) === 'ruby_helmet', desc(view()[5]))
  t.check('worn helmet gives 4 armor', !!await attr(since, ARMOR, 4))
  t.check('worn helmet gives 4 max health', !!await attr(since, MAX_HEALTH, 24))
  since = Date.now()
  await run('ciunequip', 'ci:unequipped')
  t.check('on take off', !!await text(since, 'ci:takeoff'))

  // ---- drop and pick up ----
  await only('coin')
  bot.look(0, 90) // at the feet, so the item stays on the floor
  await sleep(300)
  since = Date.now()
  bot.dropItem()
  t.check('on drop', !!await text(since, 'ci:drop coin'))
  t.check('only the coin\'s drop trigger runs', !await text(since, 'ci:drop sword', 300))
  let picked = await text(since, 'ci:pickup coin', 3000)
  // Step away and back: the throw is picked up after its 2 s delay.
  for (let i = 0; i < 6 && !picked; i++) {
    await bot.walkTo(0.5 + [1, -1, 0, 0, 1, -1][i], 101, 0.5 + [0, 0, 1, -1, 1, -1][i])
    await bot.walkTo(0.5, 101, 0.5)
    picked = await text(since, 'ci:pickup coin', 800)
  }
  t.check('on pick up', !!picked, picked ? '' : `coin in inventory: ${!!custom('coin')}`)
  bot.look(0, 0)
  await bot.walkTo(0.5, 101, 0.5)
  await run('ciclear', 'ci:cleared')
  since = Date.now()
  await run('ciworld', 'ci:dropped')
  t.check('drop custom item on the ground and pick it up again', !!await text(since, 'ci:pickup coin', 5000) && !!custom('coin'))

  // ---- recipes ----
  t.skip('custom item as a recipe result or ingredient', 'load error: Pumpkin 0.3.1 matches ingredients and keeps results by item type only')

  // ---- reload and refresh ----
  await only('ruby_sword')
  const scriptFile = path.join(t.dir, 'plugins', 'data', 'carve', 'scripts', 'custom-items.carve')
  const source = fs.readFileSync(scriptFile, 'utf8')
  fs.writeFileSync(scriptFile, source.replace('"&7Made of ruby"', '"&7Made of glass"').replace('send "ci:glow" to player', 'send "ci:shine" to player'))
  let from = srv.mark()
  srv.console('carve reload all')
  t.check('reload', !!await srv.waitLog(/Loaded 1 script|Reloaded/i, 5000, from))
  await sleep(800)
  t.check('a held item keeps its old look after a reload', comps(held()).lore && comps(held()).lore[1].text.includes('Made of ruby'), desc(held()))
  since = Date.now()
  bot.useItem()
  t.check('a held item uses the new triggers', !!await text(since, 'ci:shine'))
  await run('cirefresh', 'ci:refreshed')
  await sleep(500)
  c = comps(held())
  t.check('refresh updates the look and keeps the id and stats', c.lore && c.lore[1].text.includes('Made of glass') && customId(held()) === 'ruby_sword' && c.max_damage === 500 && (c.attribute_modifiers || []).length === 2, desc(held()))

  fs.writeFileSync(scriptFile, source.replace(/custom item "ruby_sword":[\s\S]*?(?=custom item "apple_pie")/, ''))
  from = srv.mark()
  srv.console('carve reload all')
  await srv.waitLog(/Loaded 1 script|Reloaded/i, 5000, from)
  await sleep(2500)
  since = Date.now()
  bot.useItem()
  t.check('without its definition the item stays and does nothing', !await text(since, 'ci:glow', 700) && customId(held()) === 'ruby_sword', desc(held()))

  t.check('bot still connected', !bot.closed)
  const errs = bot.packets.filter((p) => p.error)
  t.check('every decoded packet parsed', errs.length === 0, errs.slice(0, 3).map((p) => `${p.name}: ${p.error}`).join('; '))
  const carveErr = srv.lines.filter((l) => /\[Carve\].*(error|panic|did not take)/i.test(l) || /panicked/.test(l))
  t.check('no Carve errors or panics in the log', carveErr.length === 0, carveErr.slice(0, 3).join(' | '))
})

function pos (x, y, z) {
  const v = ((BigInt(x) & 0x3ffffffn) << 38n) | ((BigInt(z) & 0x3ffffffn) << 12n) | (BigInt(y) & 0xfffn)
  const b = Buffer.alloc(8)
  b.writeBigUInt64BE(v)
  return b
}
