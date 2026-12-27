<script setup lang="ts">
// A small editable script with a preview. It only imitates send, broadcast and
// heal; load errors use the same layout as Carve's own (see errors.md).
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'

const FILES = [
  { name: 'welcome.carve', code: 'on join:\n    send "&6hii %player%!" to player\n    broadcast "&dsay hi to %player%"' },
  { name: 'heal.carve', code: 'command /heal:\n    trigger:\n        heal player\n        send "&aall better!"' },
  { name: 'oops.carve', code: 'on join:\n    sned "&bone tiny typo"' },
]
const PLAYER = 'mochi'
const PATTERNS = [
  'send %text% [to %player%]', 'broadcast %text%', 'heal %player%', 'kill %player%',
  'set %variable% to %object%', 'add %number% to %variable%', 'delete %variable%',
]
const COLORS: Record<string, string> = {
  0: '#555', 1: '#7b8cff', 2: '#4fc46a', 3: '#3fc6c6', 4: '#ff7b7b', 5: '#d98bff', 6: '#ffb84d', 7: '#c4c4c4',
  8: '#9a9a9a', 9: '#8f9dff', a: '#7dea7d', b: '#7fe7ff', c: '#ff8f8f', d: '#ff9be8', e: '#fff07a', f: '#fff',
}

const codes = ref(FILES.map((f) => f.code))
const tab = ref(0)
const area = ref<HTMLTextAreaElement>()
const caret = ref({ row: 1, col: 12 })
const busy = ref(false)
let timers: number[] = []
let quiet = 0

const code = computed(() => codes.value[tab.value])

function distance(a: string, b: string) {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i)
  for (let i = 1; i <= a.length; i++) {
    const next = [i]
    for (let j = 1; j <= b.length; j++)
      next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
    row = next
  }
  return row[b.length]
}

type Out = { kind: 'chat' | 'hearts' | 'typed' | 'note'; text: string }
const result = computed(() => {
  const out: Out[] = []
  const command = code.value.match(/^command (\/\S+?)[ :]/m)
  if (command) out.push({ kind: 'typed', text: command[1] })
  const lines = code.value.split('\n')
  for (const [i, raw] of lines.entries()) {
    const line = raw.trim()
    if (!line || line.startsWith('#') || !/^\s/.test(raw) || /^(trigger|description|usage|permission|aliases|cooldown)\b.*:/.test(line)) continue
    const say = line.match(/^(?:send|message|broadcast) "([^"]*)"(?: to (?:player|all players))?$/)
    if (say) out.push({ kind: 'chat', text: say[1].replace(/%player%/g, PLAYER) })
    else if (/^heal player$/.test(line)) out.push({ kind: 'hearts', text: 'Full health' })
    else {
      const word = line.split(/[ "]/)[0].toLowerCase()
      const best = [...PATTERNS].sort((a, b) => distance(word, a.split(' ')[0]) - distance(word, b.split(' ')[0]))
      const near = distance(word, best[0].split(' ')[0])
      const broken = near === 0 && /^(send|broadcast|heal)$/.test(word)
      if (broken || (near > 0 && near <= 2)) return { error: { row: i, line, hint: best.slice(0, 3).join(' | ') }, out }
      out.push({ kind: 'note', text: `This preview can't run line ${i + 1}, but Carve might.` })
    }
  }
  return { error: null, out }
})

const mood = computed(() => (busy.value ? 'busy' : result.value.error ? 'worried' : 'happy'))
const says = computed(() =>
  busy.value ? '...' : result.value.error ? `line ${result.value.error.row + 1}?` : tab.value === 1 ? '<3' : 'yay')
const look = computed(() => (mood.value === 'happy' ? { x: 0, y: 0 } : { x: caret.value.col > 24 ? 1 : caret.value.col < 12 ? -1 : 0, y: 1 }))

const chatParts = (text: string) =>
  text.split(/(?=&[0-9a-f])/i).map((p) => {
    const m = p.match(/^&([0-9a-f])/i)
    return { text: (m ? p.slice(2) : p).replace(/&[k-or]/gi, ''), color: m ? COLORS[m[1].toLowerCase()] : '#fff' }
  })

const TOKENS = /(#.*$)|("[^"]*"?)|(\b(?:on|command|trigger|if|else|loop)\b)|(\b(?:send|broadcast|heal|message|set|add|give)\b)/gm
const tokens = computed(() => code.value.split('\n').map((line) => {
  const parts: { t: string; c: string }[] = []
  let at = 0
  for (const m of line.matchAll(TOKENS)) {
    if (m.index > at) parts.push({ t: line.slice(at, m.index), c: '' })
    parts.push({ t: m[0], c: m[1] ? 'com' : m[2] ? 'str' : m[3] ? 'key' : 'fx' })
    at = m.index + m[0].length
  }
  parts.push({ t: line.slice(at) || (at ? '' : ' '), c: '' })
  return parts
}))

function track() {
  const before = area.value!.value.slice(0, area.value!.selectionStart).split('\n')
  caret.value = { row: before.length - 1, col: before[before.length - 1].length }
}
function settle() {
  busy.value = true
  clearTimeout(quiet)
  quiet = window.setTimeout(() => (busy.value = false), 450)
}
function edit(e: Event) {
  stopDemo()
  codes.value[tab.value] = (e.target as HTMLTextAreaElement).value
  track()
  settle()
}
function key(e: KeyboardEvent) {
  if (e.key !== 'Enter' || e.isComposing) return
  e.preventDefault()
  const el = area.value!
  const line = el.value.slice(0, el.selectionStart).split('\n').pop()!
  const pad = line.match(/^\s*/)![0] + (line.trimEnd().endsWith(':') ? '    ' : '')
  const at = el.selectionStart + 1 + pad.length
  codes.value[tab.value] = el.value.slice(0, el.selectionStart) + '\n' + pad + el.value.slice(el.selectionEnd)
  settle()
  nextTick(() => { el.setSelectionRange(at, at); track() })
}
function open(i: number) { stopDemo(); tab.value = i; settle() }
function reset() { stopDemo(); codes.value[tab.value] = FILES[tab.value].code; settle() }

// On arrival, the first message types itself once.
let demo = false
function stopDemo() {
  if (!demo) return
  demo = false
  timers.forEach(clearTimeout)
  timers = []
  codes.value[0] = FILES[0].code
}
onMounted(() => {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return
  const [head, word, tail] = ['on join:\n    send "', '&6hii %player%!', '" to player\n    broadcast "&dsay hi to %player%"']
  demo = true
  for (let i = 0; i <= word.length; i++)
    timers.push(window.setTimeout(() => {
      codes.value[0] = head + word.slice(0, i) + tail
      caret.value = { row: 1, col: 10 + i }
      settle()
      if (i === word.length) demo = false
    }, i ? 500 + i * 85 : 0))
})
onBeforeUnmount(() => { timers.forEach(clearTimeout); clearTimeout(quiet) })
</script>

<template>
  <div class="try">
    <div class="buddy" :class="mood" aria-hidden="true">
      <span class="says">{{ says }}</span>
      <svg viewBox="0 0 22 21" shape-rendering="crispEdges">
        <path fill="#5d7a2c" d="M10 1h2v3h-2zM12 1h3v2h-3z" />
        <path fill="#7b3410" d="M4 3h14v1h2v1h1v12h-1v1h-2v1H4v-1H2v-1H1V5h1V4h2z" />
        <path fill="#f08a2c" d="M4 4h14v1h2v12h-2v1H4v-1H2V5h2z" />
        <path fill="#f9a850" d="M4 4h3v1H4zM3 5h2v4H3zM9 4h4v1H9zM15 4h2v1h-2z" />
        <path fill="#d96f1a" d="M7 5h1v2H7zM14 5h1v2h-1zM7 16h1v2H7zM14 16h1v2h-1zM4 17h14v1H4zM19 7h1v9h-1z" />
        <path fill="#ff9d8a" d="M4 12h2v1H4zM16 12h2v1h-2z" />
        <g :transform="`translate(${look.x} ${look.y})`">
          <g v-if="mood === 'happy'" fill="#3a1608"><path d="M6 10h1v1H6zM7 9h1v1H7zM8 10h1v1H8zM13 10h1v1h-1zM14 9h1v1h-1zM15 10h1v1h-1z" /><path d="M9 12h1v1H9zM10 13h2v1h-2zM12 12h1v1h-1z" /></g>
          <g v-else class="eyes"><path fill="#3a1608" d="M6 8h2v3H6zM14 8h2v3h-2z" /><path fill="#fff" d="M6 8h1v1H6zM14 8h1v1h-1z" /></g>
          <path v-if="mood === 'worried'" fill="#3a1608" d="M10 12h2v1h-2zM9 13h1v1H9zM12 13h1v1h-1z" />
          <path v-if="mood === 'busy'" fill="#3a1608" d="M10 12h2v1h-2z" />
        </g>
        <path v-if="mood === 'worried'" fill="#8fd8f5" d="M18 6h1v1h-1zM18 7h2v2h-2z" />
        <path class="feet" fill="#7b3410" d="M6 19h3v2H6zM13 19h3v2h-3z" />
      </svg>
    </div>
    <div class="window">
      <div class="files" role="group" aria-label="Example scripts">
        <button v-for="(f, i) in FILES" :key="f.name" type="button" :aria-pressed="tab === i" @click="open(i)">{{ f.name }}</button>
      </div>
      <div class="editor">
        <pre aria-hidden="true"><code><span v-for="(line, i) in tokens" :key="i" class="line" :class="{ bad: !busy && result.error?.row === i }"><span v-for="(p, j) in line" :key="j" :class="p.c">{{ p.t }}</span></span></code></pre>
        <textarea ref="area" :value="code" aria-label="Edit this script" spellcheck="false" autocapitalize="off" autocomplete="off" wrap="off" @input="edit" @keydown="key" @keyup="track" @click="track"></textarea>
      </div>
      <div class="output" role="status">
        <template v-if="busy"><p class="dim">reloading</p></template>
        <template v-else-if="result.error">
          <p class="err">Line {{ result.error.row + 1 }}: ({{ FILES[tab].name }})</p>
          <p>Can't understand this effect: '{{ result.error.line }}'</p>
          <p class="dim">Did you mean: {{ result.error.hint }}</p>
        </template>
        <template v-else>
          <p v-for="(o, i) in result.out" :key="i" :class="o.kind">
            <template v-if="o.kind === 'chat'"><span v-for="(c, j) in chatParts(o.text)" :key="j" :style="{ color: c.color }">{{ c.text }}</span></template>
            <span v-else-if="o.kind === 'hearts'" role="img" :aria-label="o.text"><svg v-for="n in 10" :key="n" :style="{ animationDelay: n * 60 + 'ms' }" viewBox="0 0 9 9" shape-rendering="crispEdges"><path fill="#2a0f12" d="M1 0h3v1h1V0h3v1h1v4H8v1H7v1H6v1H5v1H4V8H3V7H2V6H1V5H0V1h1z" /><path fill="#ff5b5b" d="M2 1h2v1h1V1h2v1h1v3H7v1H6v1H5v1H4V7H3V6H2V5H1V2h1z" /><path fill="#ffc9c9" d="M2 2h1v1H2z" /></svg></span>
            <template v-else>{{ o.text }}</template>
          </p>
          <p v-if="!result.out.length" class="dim">nothing happens yet</p>
        </template>
      </div>
    </div>
    <p class="hint">It's a real text box. Change something. <button v-if="code !== FILES[tab].code && !busy" type="button" @click="reset">Undo my mess</button></p>
  </div>
</template>

<style scoped>
.try { position: relative; padding-top: 104px; min-width: 0; }
.buddy { position: absolute; top: 0; right: 44px; z-index: 1; width: 110px; pointer-events: none; }
.buddy svg { display: block; width: 110px; height: 105px; margin-top: 5px; }
.happy svg { animation: hop 0.35s steps(4) 2; }
.eyes { transform-origin: 0 9.5px; animation: blink 3.6s steps(1) infinite; }
.says { position: absolute; right: 112px; top: 26px; padding: 2px 10px 4px; font: 400 22px/1.1 'Jersey 10', monospace; white-space: nowrap; color: #3a1608; background: #ffe3b8; clip-path: polygon(0 4px, 4px 4px, 4px 0, calc(100% - 4px) 0, calc(100% - 4px) 4px, 100% 4px, 100% calc(100% - 4px), calc(100% - 4px) calc(100% - 4px), calc(100% - 4px) 100%, 4px 100%, 4px calc(100% - 4px), 0 calc(100% - 4px)); }
@keyframes hop { 50% { transform: translateY(-8px); } }
@keyframes blink { 94% { transform: scaleY(0.34); } }
.window { background: #1d1512; color: #f6e9dc; border: 4px solid #7b3410; }
.files { display: flex; overflow-x: auto; background: #2b1d17; }
.files button { flex: none; padding: 9px 16px 10px; font: 400 21px/1.1 'Jersey 10', monospace; color: #cdb5a2; }
.files button:hover { color: #fff; }
.files button[aria-pressed='true'] { color: #ffc98a; background: #1d1512; }
button:focus-visible { outline: 2px solid #ffc98a; outline-offset: -3px; }
.editor { position: relative; display: grid; min-height: 154px; overflow-x: auto; }
.editor pre, .editor textarea { grid-area: 1 / 1; margin: 0; padding: 16px 18px; border: 0; font: 500 15px/26px var(--vp-font-family-mono); tab-size: 4; white-space: pre; letter-spacing: 0; }
.editor pre { min-width: max-content; }
.editor code { font: inherit; }
.editor textarea { width: 100%; height: 100%; min-width: 100%; resize: none; overflow: hidden; outline: 0; color: transparent; background: none; caret-color: #ffc98a; }
.editor textarea::selection { background: rgba(255, 201, 138, 0.28); }
.editor:focus-within { box-shadow: inset 0 0 0 2px #ffc98a; }
.line { display: block; }
.bad { text-decoration: underline wavy #ff8f8f 1.5px; text-underline-offset: 5px; }
.key { color: #ff9f5a; } .fx { color: #ffd479; } .str { color: #a9dc8c; } .com { color: #a8937f; }
.output { min-height: 142px; padding: 12px 18px 14px; border-top: 4px solid #7b3410; background: #120d0b; font: 400 22px/28px 'Jersey 10', monospace; overflow-wrap: anywhere; }
.output p { margin: 0; }
.chat { animation: pop 0.2s steps(3); }
.typed::before { content: '> '; } .typed, .dim, .note { color: #b9a394; } .err { color: #ff8f8f; }
.hearts svg { display: inline-block; width: 18px; height: 18px; margin-right: 2px; animation: pop 0.25s steps(3) backwards; }
@keyframes pop { from { opacity: 0; transform: translateY(6px); } }
.hint { margin: 10px 0 0; min-height: 28px; font-size: 14px; color: var(--vp-c-text-2); }
.hint button { margin-left: 6px; color: var(--vp-c-brand-1); text-decoration: underline; }
@media (max-width: 520px) { .editor pre, .editor textarea { padding: 14px 12px; font-size: 16px; } .files button { padding-inline: 11px; font-size: 19px; } .output { padding-inline: 12px; } .buddy { right: 20px; } }
@media (prefers-reduced-motion: reduce) { .buddy *, .chat, .hearts svg, .happy svg { animation: none; } }
</style>
