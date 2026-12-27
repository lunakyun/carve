<script setup lang="ts">
// The home page playground. It runs the real carve-core (see ../play), with a
// pretend server that has one player on it.
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import { withBase } from 'vitepress'
import { startEngine, type Answer, type Info, type Line } from './engine'

const FILES = [
  { name: 'welcome.carve', first: 'join', code: `on join:
    add 1 to {visits::%player%}
    if {visits::%player%} is 1:
        broadcast "&d%player% is here!"
    else:
        send "&6visit number %{visits::%player%}%"
    wait 1 second
    send "&7have a pie"
    give 1 pumpkin pie to player` },
  { name: 'heal.carve', first: '/heal', code: `command /heal [<number=5>]:
    trigger:
        loop arg times:
            send "&astitching... %loop-value%"
        heal player
        send action bar "&d&lall better" to player` },
  { name: 'forever.carve', first: 'join', code: `on join:
    # no wait in here, so Carve steps in
    while 1 is 1:
        add 1 to {pumpkins}` },
  { name: 'oops.carve', first: '', code: `on join:
    sned "&bone tiny typo" to player
    send "&athis line still works"` },
]
const COLORS: Record<string, string> = {
  0: '#777', 1: '#7b8cff', 2: '#4fc46a', 3: '#3fc6c6', 4: '#ff7b7b', 5: '#d98bff', 6: '#ffb84d', 7: '#c4b5a8',
  8: '#9a9a9a', 9: '#8f9dff', a: '#7dea7d', b: '#7fe7ff', c: '#ff9d9d', d: '#ff9be8', e: '#fff07a', f: '#fff',
}

const codes = ref(FILES.map((f) => f.code))
const tab = ref(0)
const code = computed(() => codes.value[tab.value])
const area = ref<HTMLTextAreaElement>()
const log = ref<HTMLElement>()
const caret = ref({ row: 0, col: 0 })
const focused = ref(false)
const state = ref<'loading' | 'ready' | 'failed'>('loading')
const busy = ref(false)
const info = shallowRef<Info | null>(null)
const lines = ref<Line[]>([])
const vars = ref<[string, string][]>([])
const health = ref(20)
const ms = ref(0)
const lit = ref(0)
const over = ref(0)
const say = ref('')
const stopped = ref(false)

let engine: Awaited<ReturnType<typeof startEngine>> | undefined
let quiet = 0
let waits: number[] = []
let trace: number[] = []
let calm = false

const errors = computed(() => info.value?.errors.filter((e) => !e.warning) ?? [])
const total = computed(() => info.value?.code.reduce((n, c) => n + c.instrs.length, 0) ?? 0)
const marked = computed(() => over.value || lit.value || (focused.value ? caret.value.row + 1 : 0))
const mood = computed(() =>
  state.value === 'loading' ? 'sleepy' : busy.value ? 'busy' : errors.value.length || stopped.value || state.value === 'failed' ? 'worried' : 'happy')
const says = computed(() =>
  state.value === 'failed' ? 'oh no' : { sleepy: 'zzz', busy: '...', happy: 'yay', worried: errors.value.length ? `line ${errors.value[0].line}?` : 'phew' }[mood.value])
const look = computed(() =>
  mood.value === 'busy' ? { x: caret.value.col > 24 ? 0 : -1, y: 1 } : { x: 0, y: 0 })
const status = computed(() => {
  if (state.value === 'loading') return 'loading the engine'
  if (state.value === 'failed') return "the engine didn't load"
  const n = (v: number, w: string) => `${v} ${w}${v === 1 ? '' : 's'}`
  return [errors.value.length && n(errors.value.length, 'error'), n(info.value?.triggers ?? 0, 'trigger'), n(total.value, 'instruction'), `compiled in ${ms.value.toFixed(1)} ms`].filter(Boolean).join(', ')
})

function parts(text: string) {
  let color = '#fff', bold = false
  return text.split(/(?=[&§][0-9a-fk-or])/i).map((p) => {
    const k = p.match(/^[&§]([0-9a-fk-or])/i)?.[1].toLowerCase()
    if (k === 'l') bold = true
    else if (k === 'r') { color = '#fff'; bold = false }
    else if (k && COLORS[k]) { color = COLORS[k]; bold = false }
    return { text: k ? p.slice(2) : p, color, bold }
  })
}

const TOKENS = /(#.*$)|("[^"]*"?)|(\{[^}]*\}?)|(\b(?:on|command|trigger|if|else|loop|while|every|function|return|stop|wait)\b)|(\b(?:send|broadcast|heal|message|set|add|remove|delete|give|kill|teleport|play)\b)|(\b\d+(?:\.\d+)?\b)/gm
const tokens = computed(() => code.value.split('\n').map((line) => {
  const out: { t: string; c: string }[] = []
  let at = 0
  for (const m of line.matchAll(TOKENS)) {
    if (m.index > at) out.push({ t: line.slice(at, m.index), c: '' })
    out.push({ t: m[0], c: ['com', 'str', 'var', 'key', 'fx', 'num'][m.slice(1).findIndex((g) => g !== undefined)] })
    at = m.index + m[0].length
  }
  out.push({ t: line.slice(at) || (at ? '' : ' '), c: '' })
  return out
}))
// What an instruction works on, taken from its source line.
const operands = (o: { op: string; detail: string; line: number }) =>
  o.detail || (/^(jump|loop|stop|catch)/.test(o.op) ? '' : sourceOf(o.line).split(' ').slice(1).join(' '))
const sourceOf = (n: number) => code.value.split('\n')[n - 1]?.trim() ?? ''

function follow(ran: number[]) {
  trace.forEach(clearTimeout)
  trace = []
  if (calm) return
  const steps = ran.slice(0, 30)
  steps.forEach((l, i) => trace.push(window.setTimeout(() => (lit.value = l), i * 130)))
  trace.push(window.setTimeout(() => (lit.value = 0), steps.length * 130 + 250))
}
function print(more: Line[]) {
  for (const l of more) if (l.kind === 'health') health.value = l.health!
  lines.value = [...lines.value, ...more.filter((l) => l.kind !== 'health')].slice(-60)
  if (more.some((l) => l.kind === 'error')) stopped.value = true
  nextTick(() => log.value?.scrollTo(0, log.value.scrollHeight))
}
function ask(req: object): (Answer & { ms: number }) | undefined {
  if (!engine) return
  try {
    const a = engine.call(req)
    print(a.out)
    vars.value = a.vars
    health.value = a.health
    if (a.lines.length) follow(a.lines)
    for (const w of a.waits)
      waits.push(window.setTimeout(() => ask({ do: 'resume', token: w.token }), Math.min(w.ticks, 72000) * 50))
    return a
  } catch {
    print([{ kind: 'error', text: 'The preview crashed and was restarted.' }])
    engine.boot()
  }
}
function run(what: string) {
  stopped.value = false
  print([{ kind: 'did', text: what.startsWith('/') ? what : { join: 'mochi joins', quit: 'mochi leaves', break: 'mochi breaks a pumpkin' }[what] ?? what }])
  ask(what.startsWith('/') ? { do: 'command', text: what } : { do: what })
}
function reload() {
  busy.value = false
  waits.forEach(clearTimeout)
  waits = []
  stopped.value = false
  const a = ask({ do: 'load', file: FILES[tab.value].name, src: code.value })
  if (a?.info) { info.value = a.info; ms.value = a.ms }
}
function submit() {
  const text = say.value.trim()
  if (!text || !engine) return
  say.value = ''
  if (text.startsWith('/')) run(text)
  else { stopped.value = false; ask({ do: 'chat', text }) }
}
function start() {
  lines.value = []
  if (tab.value === 1) ask({ do: 'hurt' })
  reload()
  if (FILES[tab.value].first) run(FILES[tab.value].first)
}
function open(i: number) { tab.value = i; caret.value = { row: 0, col: 0 }; start() }
function reset() {
  codes.value[tab.value] = FILES[tab.value].code
  ask({ do: 'reset' })
  start()
}

function track() {
  const el = area.value!
  const before = el.value.slice(0, el.selectionStart).split('\n')
  caret.value = { row: before.length - 1, col: before[before.length - 1].length }
}
function settle() {
  busy.value = true
  clearTimeout(quiet)
  quiet = window.setTimeout(reload, 350)
}
function edit(e: Event) {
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

onMounted(async () => {
  calm = matchMedia('(prefers-reduced-motion: reduce)').matches
  try {
    engine = await startEngine(withBase('/carve-play.wasm'))
    state.value = 'ready'
    start()
  } catch {
    state.value = 'failed'
  }
})
onBeforeUnmount(() => { [...waits, ...trace].forEach(clearTimeout); clearTimeout(quiet); engine = undefined })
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
        <g :transform="`translate(${look.x} ${look.y})`" fill="#3a1608">
          <path v-if="mood === 'happy'" d="M6 10h1v1H6zM7 9h1v1H7zM8 10h1v1H8zM13 10h1v1h-1zM14 9h1v1h-1zM15 10h1v1h-1zM9 12h1v1H9zM10 13h2v1h-2zM12 12h1v1h-1z" />
          <path v-else-if="mood === 'sleepy'" d="M6 10h3v1H6zM13 10h3v1h-3zM10 12h2v1h-2z" />
          <g v-else><g class="eyes"><path d="M6 8h2v3H6zM14 8h2v3h-2z" /><path fill="#fff" d="M6 8h1v1H6zM14 8h1v1h-1z" /></g><path :d="mood === 'busy' ? 'M10 12h2v1h-2z' : 'M10 12h2v1h-2zM9 13h1v1H9zM12 13h1v1h-1z'" /></g>
        </g>
        <path v-if="mood === 'worried'" fill="#8fd8f5" d="M18 6h1v1h-1zM18 7h2v2h-2z" />
        <path fill="#7b3410" d="M6 19h3v2H6zM13 19h3v2h-3z" />
      </svg>
    </div>

    <div class="window">
      <div class="bar">
        <div class="files" role="group" aria-label="Example scripts">
          <button v-for="(f, i) in FILES" :key="f.name" type="button" :aria-pressed="tab === i" @click="open(i)">{{ f.name }}</button>
        </div>
        <button v-if="code !== FILES[tab].code" class="undo" type="button" @click="reset">Undo my mess</button>
      </div>

      <div class="editor">
        <div class="sheet">
          <pre aria-hidden="true"><code><span v-for="(line, i) in tokens" :key="i" class="line" :class="{ on: marked === i + 1, ran: lit === i + 1, bad: !busy && errors.some((e) => e.line === i + 1) }"><span class="no">{{ i + 1 }}</span><span class="src"><span v-for="(p, j) in line" :key="j" :class="p.c">{{ p.t }}</span></span></span></code></pre>
          <textarea ref="area" :value="code" aria-label="Edit this script" spellcheck="false" autocapitalize="off" autocomplete="off" wrap="off" @input="edit" @keydown="key" @keyup="track" @click="track" @focus="focused = true" @blur="focused = false"></textarea>
        </div>
      </div>

      <div class="code" tabindex="0" role="region" aria-label="Compiled instructions" @pointerleave="over = 0">
        <template v-for="(c, i) in info?.code" :key="i">
          <p class="label">{{ c.label }}</p>
          <p v-for="(o, n) in c.instrs" :key="n" class="op" :class="{ on: marked === o.line, ran: lit === o.line }" :title="sourceOf(o.line)" @pointerenter="over = o.line">
            <span class="no">{{ String(n).padStart(4, '0') }}</span><span class="name">{{ o.op }}</span><span class="detail">{{ operands(o) }}<template v-if="o.to !== null">{{ ' ' }}<b>-> {{ String(o.to).padStart(4, '0') }}</b></template></span><span class="no at">:{{ o.line }}</span>
          </p>
        </template>
        <p v-if="info && !total" class="dim">nothing compiled</p>
      </div>

      <div class="game">
        <div class="act">
          <button v-for="e in info?.on.filter((x) => x !== 'chat')" :key="e" type="button" @click="run(e)">{{ e }}</button>
          <button v-for="c in info?.commands" :key="c" type="button" @click="run('/' + c)">/{{ c }}</button>
          <span class="hearts" role="img" :aria-label="`Health ${health} of 20`"><svg v-for="n in 10" :key="n" viewBox="0 0 9 9" shape-rendering="crispEdges"><path fill="#2a0f12" d="M1 0h3v1h1V0h3v1h1v4H8v1H7v1H6v1H5v1H4V8H3V7H2V6H1V5H0V1h1z" /><path :fill="health >= n * 2 - 1 ? '#ff5b5b' : '#4a2a2a'" d="M2 1h2v1h1V1h2v1h1v3H7v1H6v1H5v1H4V7H3V6H2V5H1V2h1z" /><path v-if="health >= n * 2 - 1" fill="#ffc9c9" d="M2 2h1v1H2z" /></svg></span>
        </div>
        <div ref="log" class="log" role="log" tabindex="0" aria-label="Game output">
          <template v-if="!busy"><template v-for="(e, i) in info?.errors" :key="'e' + i"><p v-for="(t, j) in e.text" :key="j" class="error-line"><span v-for="(c, k) in parts(t)" :key="k" :style="{ color: c.color }">{{ c.text }}</span></p></template></template>
          <p v-for="(l, i) in lines" :key="i" :class="l.kind"><span v-for="(c, j) in parts(l.text)" :key="j" :style="l.kind === 'did' || l.kind === 'error' || l.kind === 'server' ? {} : { color: c.color, fontWeight: c.bold ? 700 : 400 }">{{ c.text }}</span></p>
        </div>
        <form @submit.prevent="submit"><span aria-hidden="true">&gt;</span><input v-model="say" aria-label="Chat or run a command" placeholder="chat, or /command" autocomplete="off" spellcheck="false" maxlength="200"></form>
      </div>

      <div class="vars">
        <p class="label">variables</p>
        <p v-for="[k, v] in vars" :key="k" class="pair"><span class="var">{{ '{' + k + '}' }}</span><span>{{ v }}</span></p>
        <p v-if="!vars.length" class="dim">none saved yet</p>
      </div>
      <p class="status" role="status">{{ status }}</p>
    </div>
    <p class="hint">This is Carve's own engine, compiled for your browser. The server is pretend.</p>
  </div>
</template>

<style scoped>
.try { --edge: #7b3410; --ink: #f6e9dc; --soft: #b9a394; --on: rgba(255, 184, 77, 0.13); position: relative; min-width: 0; padding-top: 104px; }
.buddy { position: absolute; top: 0; right: 44px; z-index: 1; width: 110px; pointer-events: none; }
.buddy svg { display: block; width: 110px; height: 105px; margin-top: 5px; }
.happy svg { animation: hop 0.35s steps(4) 2; }
.eyes { transform-origin: 0 9.5px; animation: blink 3.6s steps(1) infinite; }
.says { position: absolute; right: 112px; top: 26px; padding: 2px 10px 4px; font: 400 22px/1.1 'Jersey 10', monospace; white-space: nowrap; color: #3a1608; background: #ffe3b8; }
@keyframes hop { 50% { transform: translateY(-8px); } }
@keyframes blink { 94% { transform: scaleY(0.34); } }

.window { display: grid; grid-template-columns: minmax(0, 11fr) minmax(0, 9fr); color: var(--ink); background: #1d1512; border: 4px solid var(--edge); }
.window p { margin: 0; }
.bar { grid-column: 1 / -1; display: flex; justify-content: space-between; background: #2b1d17; }
.files { display: flex; overflow-x: auto; }
.bar button { flex: none; padding: 9px 16px 10px; font: 400 21px/1.1 'Jersey 10', monospace; color: #cdb5a2; }
.bar button:hover { color: #fff; }
.files button[aria-pressed='true'] { color: #ffc98a; background: #1d1512; }
.bar .undo { color: #ffc98a; }
button:focus-visible, .code:focus-visible, .log:focus-visible { outline: 2px solid #ffc98a; outline-offset: -3px; }

.editor { min-height: 274px; overflow-x: auto; }
.editor:focus-within { box-shadow: inset 0 0 0 2px #ffc98a; }
.sheet { position: relative; min-width: max-content; min-height: 100%; }
.sheet pre, .sheet textarea { margin: 0; border: 0; font: 500 14px/24px var(--vp-font-family-mono); tab-size: 4; white-space: pre; letter-spacing: 0; }
.sheet pre { padding: 14px 0; }
.sheet code { font: inherit; }
.sheet textarea { position: absolute; inset: 0 0 0 48px; padding: 14px 16px 14px 0; width: calc(100% - 48px); resize: none; overflow: hidden; outline: 0; color: transparent; background: none; caret-color: #ffc98a; }
.sheet textarea::selection { background: rgba(255, 201, 138, 0.28); }
.line { display: block; padding-right: 16px; }
.line .no { display: inline-block; width: 48px; padding-right: 16px; text-align: right; }
.no { color: #8f7a6b; }
.on { background: var(--on); }
.ran { background: rgba(255, 184, 77, 0.3); }
.bad .src { text-decoration: underline wavy #ff8f8f 1.5px; text-underline-offset: 5px; }
.key { color: #ff9f5a; } .fx { color: #ffd479; } .str { color: #a9dc8c; } .com { color: #a8937f; } .var { color: #8fd8f5; } .num { color: #f0a6d8; }

.code { height: 0; min-height: 100%; padding: 10px 0; overflow: auto; border-left: 4px solid var(--edge); background: #17100e; font: 500 13px/22px var(--vp-font-family-mono); }
.label { padding: 4px 16px; font: 400 20px/1.2 'Jersey 10', monospace; color: #ffc98a; }
.op { display: grid; grid-template-columns: 40px 104px 1fr auto; gap: 8px; padding: 0 16px; white-space: nowrap; }
.op .name { color: #ffd479; } .op .detail { overflow: hidden; text-overflow: ellipsis; color: var(--soft); } .op b { font-weight: 500; color: #ff9f5a; }
.dim { padding: 0 16px; color: var(--soft); }

.game { min-width: 0; border-top: 4px solid var(--edge); background: #120d0b; }
.act { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 10px 16px 0; min-height: 46px; }
.act button { padding: 5px 12px 7px; font: 400 20px/1.1 'Jersey 10', monospace; color: #1a1108; background: #f08a2c; }
.act button:hover { background: #f9a850; }
.act button:active { transform: translateY(1px); }
.hearts { margin-left: auto; white-space: nowrap; }
.hearts svg { display: inline-block; width: 16px; height: 16px; margin-left: 1px; vertical-align: middle; }
.log { height: 184px; padding: 8px 16px; overflow-y: auto; font: 400 21px/26px 'Jersey 10', monospace; overflow-wrap: anywhere; }
.error-line { white-space: pre-wrap; }
.did { color: var(--soft); } .did::before { content: '* '; }
.server { color: #8fd8f5; } .error, .warn { color: #ff9d9d; }
.title { font-size: 32px; line-height: 34px; } .actionbar { text-align: center; }
form { display: flex; gap: 8px; align-items: center; padding: 0 16px; border-top: 2px solid #3a251b; font: 400 21px/1 'Jersey 10', monospace; color: #ffc98a; }
form:focus-within { box-shadow: inset 0 0 0 2px #ffc98a; }
input { flex: 1; min-width: 0; padding: 9px 0 11px; font: inherit; color: #fff; background: none; border: 0; outline: 0; }
input::placeholder { color: #a08b7c; opacity: 1; }

.vars { height: 0; min-height: 100%; padding: 10px 0; overflow: auto; border-top: 4px solid var(--edge); border-left: 4px solid var(--edge); background: #17100e; font: 500 13px/22px var(--vp-font-family-mono); }
.pair { display: flex; justify-content: space-between; gap: 16px; padding: 0 16px; } .pair span { min-width: 0; overflow-wrap: anywhere; }
.window .status { grid-column: 1 / -1; padding: 5px 16px 7px; font: 400 18px/1.2 'Jersey 10', monospace; color: #ffdcb8; background: var(--edge); }
.hint { margin: 10px 0 0; font-size: 14px; color: var(--vp-c-text-2); }

@media (max-width: 800px) {
  .window { grid-template-columns: minmax(0, 1fr); }
  .editor { min-height: 0; }
  .sheet textarea { font-size: 16px; } .sheet pre { font-size: 16px; }
  .game { order: 1; } .code { order: 2; height: auto; min-height: 0; max-height: 260px; border-left: 0; border-top: 4px solid var(--edge); } .vars { order: 3; height: auto; min-height: 0; max-height: 260px; border-left: 0; } .status { order: 4; }
  .line .no { width: 34px; padding-right: 10px; } .sheet textarea { inset: 0 0 0 34px; width: calc(100% - 34px); }
  .buddy { right: 20px; } input { font-size: 21px; }
  .hearts svg { width: 13px; height: 13px; }
}
@media (prefers-reduced-motion: reduce) { .buddy * { animation: none; } }
</style>
