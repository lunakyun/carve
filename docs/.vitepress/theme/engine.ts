// Loads the browser build of carve-core (docs/.vitepress/play) and talks JSON to it.
export type Line = { kind: string; text: string; health?: number }
export type Instr = { op: string; detail: string; to: number | null; line: number }
export type Info = {
  errors: { line: number; warning: boolean; text: string[] }[]
  code: { label: string; line: number; instrs: Instr[] }[]
  triggers: number
  functions: number
  commands: string[]
  on: string[]
}
export type Answer = {
  info: Info | null
  out: Line[]
  lines: number[]
  waits: { ticks: number; token: number }[]
  vars: [string, string][]
  health: number
}

export async function startEngine(url: string) {
  const res = await fetch(url)
  if (!res.ok) throw new Error('engine ' + res.status)
  const module = await WebAssembly.compile(await res.arrayBuffer())
  let ex: any
  const view = () => new DataView(ex.memory.buffer)

  // The few system calls the Rust standard library makes: clocks, random and output.
  const calls: Record<string, (...a: any[]) => number> = {
    clock_time_get: (id: number, _p: bigint, out: number) => {
      const ms = id === 0 ? Date.now() : performance.now()
      view().setBigUint64(out, BigInt(Math.round(ms * 1e6)), true)
      return 0
    },
    random_get: (ptr: number, len: number) => {
      crypto.getRandomValues(new Uint8Array(ex.memory.buffer, ptr, len))
      return 0
    },
    environ_sizes_get: (a: number, b: number) => { view().setUint32(a, 0, true); view().setUint32(b, 0, true); return 0 },
    environ_get: () => 0,
    fd_write: (_fd: number, iov: number, n: number, out: number) => {
      let total = 0
      for (let i = 0; i < n; i++) total += view().getUint32(iov + i * 8 + 4, true)
      view().setUint32(out, total, true)
      return 0
    },
    proc_exit: () => { throw new Error('engine stopped') },
  }
  const imports: Record<string, Record<string, unknown>> = {}
  for (const i of WebAssembly.Module.imports(module))
    (imports[i.module] ??= {})[i.name] = calls[i.name] ?? (() => 52) // 52: not supported
  const boot = async () => {
    ex = (await WebAssembly.instantiate(module, imports as WebAssembly.Imports)).exports
    ex._initialize?.()
  }
  await boot()

  return {
    size: (await res.headers.get('content-length')) ?? '',
    boot,
    call(req: object): Answer & { ms: number } {
      const bytes = new TextEncoder().encode(JSON.stringify(req))
      const ptr = ex.alloc(bytes.length)
      new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes)
      const t = performance.now()
      const len = ex.call(ptr, bytes.length)
      const ms = performance.now() - t
      return { ...JSON.parse(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, ex.answer(), len))), ms }
    },
  }
}
