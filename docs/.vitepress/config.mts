import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig, type DefaultTheme } from 'vitepress'
import type MarkdownIt from 'markdown-it'
import carveGrammar from './carve.tmLanguage.json' with { type: 'json' }

const docsDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const repoRoot = resolve(docsDir, '..')
const repo = 'https://github.com/lunakyun/carve'

const inside = (dir: string, p: string) => {
  const r = relative(dir, p)
  return r !== '' && !r.startsWith('..') && !isAbsolute(r)
}

/**
 * Relative links that leave docs/ (like `../README.md` or `../examples/`) point
 * to the file on GitHub. Links in the included CHANGELOG.md are written from
 * the repository root (`docs/admin.md`), so they are resolved from there.
 */
function repoLinks(md: MarkdownIt) {
  md.core.ruler.push('carve_repo_links', (state) => {
    const rel: string | undefined = state.env?.relativePath
    if (!rel) return
    const fileDir = dirname(join(docsDir, rel))
    for (const block of state.tokens) {
      for (const t of block.children ?? []) {
        if (t.type !== 'link_open') continue
        const href = t.attrGet('href')
        if (!href || /^([a-z]+:|#|\/)/i.test(href)) continue
        const [path, hash] = href.split('#', 2)
        const suffix = hash ? `#${hash}` : ''
        let target = resolve(fileDir, decodeURI(path))
        if (!existsSync(target) && !existsSync(`${target}.md`)) {
          const fromRoot = resolve(repoRoot, decodeURI(path))
          if (!existsSync(fromRoot)) continue
          target = fromRoot
        }
        if (inside(docsDir, target)) {
          if (target !== resolve(fileDir, decodeURI(path))) {
            t.attrSet('href', relative(fileDir, target).replace(/\\/g, '/') + suffix)
          }
          continue
        }
        if (!existsSync(target) || !inside(repoRoot, target)) continue
        const kind = statSync(target).isDirectory() ? 'tree' : 'blob'
        const repoPath = relative(repoRoot, target).replace(/\\/g, '/')
        t.attrSet('href', `${repo}/${kind}/master/${repoPath}${suffix}`)
      }
    }
  })
}

/**
 * Fences without a language are Carve, except the ones that are clearly console
 * output, error messages or shell commands, which stay plain.
 */
const plainBlock =
  /^\s*(\[|\/|Line \d|[\w.-]+\.carve:\d|Usage:|You don't have|carve:\w|(cargo|npm|node|git|rustup) |\$ )/

function carveFences(md: MarkdownIt) {
  md.core.ruler.push('carve_fences', (state) => {
    for (const t of state.tokens) {
      if (t.type === 'fence' && !t.info.trim()) t.info = plainBlock.test(t.content) ? 'text' : 'carve'
    }
  })
}

/** Shiki themes in the site's warm palette; every colour is 4.5:1 or better on its code background. */
function codeTheme(type: 'light' | 'dark', c: Record<string, string>) {
  const rule = (scope: string[], foreground: string) => ({ scope, settings: { foreground } })
  return {
    name: `carve-${type}`,
    type,
    colors: { 'editor.background': c.bg, 'editor.foreground': c.fg },
    settings: [
      { settings: { background: c.bg, foreground: c.fg } },
      rule(['comment'], c.comment),
      rule(['string'], c.string),
      rule(['keyword', 'storage'], c.keyword),
      rule(['support.function', 'entity.name'], c.effect),
      rule(['variable', 'meta.interpolation', 'entity.name.tag', 'support.type'], c.variable),
      rule(['constant'], c.constant),
    ],
  }
}

/** First `# Heading` of a Markdown file, or its file name. */
function titleOf(file: string): string {
  const text = readFileSync(file, 'utf8')
  const m = text.match(/^#\s+(.+)$/m)
  return m ? m[1].replace(/`/g, '').trim() : file
}

/** Pages under docs/syntax that have a fixed place in the Language group. */
const fixedSyntax = ['triggers', 'effects', 'conditions', 'expressions', 'loops', 'functions', 'types', 'custom-items']

/** Every other docs/syntax/*.md page, found at build time so new ones show up. */
function moreSyntax(): DefaultTheme.SidebarItem[] {
  return readdirSync(join(docsDir, 'syntax'))
    .filter((f) => f.endsWith('.md') && !fixedSyntax.includes(f.slice(0, -3)))
    .map((f) => ({ text: titleOf(join(docsDir, 'syntax', f)), link: `/syntax/${f.slice(0, -3)}` }))
    .sort((a, b) => a.text.localeCompare(b.text))
}

/** A sidebar item only when its page exists. */
function optional(page: string, text: string): DefaultTheme.SidebarItem[] {
  return existsSync(join(docsDir, `${page}.md`)) ? [{ text, link: `/${page}` }] : []
}

const integrations = [...optional('skbee', 'SkBee'), ...optional('placeholders', 'Placeholders'), ...optional('addons', 'Addons'), ...optional('plugins', 'Other plugins')]

const sidebar: DefaultTheme.SidebarItem[] = [
  {
    text: 'Guide',
    collapsed: true,
    items: [
      { text: 'Getting started', link: '/getting-started' },
      { text: 'Install', link: '/getting-started#install' },
      { text: 'First script', link: '/getting-started#your-first-script' },
      { text: 'Hosted servers', link: '/getting-started#hosted-servers' },
      { text: 'Troubleshooting', link: '/getting-started#troubleshooting' },
      { text: 'Reading errors', link: '/errors' },
    ],
  },
  {
    text: 'Language',
    collapsed: true,
    items: [
      { text: 'Triggers', link: '/syntax/triggers' },
      { text: 'Commands', link: '/commands' },
      { text: 'Effects', link: '/syntax/effects' },
      { text: 'Conditions', link: '/syntax/conditions' },
      { text: 'Expressions', link: '/syntax/expressions' },
      { text: 'Loops', link: '/syntax/loops' },
      { text: 'Dialogs', link: '/syntax/dialogs' },
      { text: 'GUIs (skript-gui)', link: '/syntax/gui' },
      { text: 'Server links and transfer', link: '/syntax/server-links' },
      { text: 'Locator bar', link: '/syntax/locator-bar' },
      { text: 'Mannequins', link: '/syntax/mannequins' },
      { text: 'Functions', link: '/syntax/functions' },
      { text: 'Types', link: '/syntax/types' },
      { text: 'Custom items', link: '/syntax/custom-items' },
      { text: 'Damage sources and item values', link: '/syntax/parity-values' },
      { text: 'Entity, item and block properties', link: '/syntax/parity-finish' },
      { text: 'Mobs, sounds and event types', link: '/syntax/parity-events' },
      { text: 'Options', link: '/syntax/functions#options' },
      { text: 'Variables', link: '/variables' },
      { text: 'More syntax', collapsed: true, items: moreSyntax() },
    ],
  },
  {
    text: 'Admin',
    collapsed: true,
    items: [
      { text: 'The /carve command', link: '/admin' },
      { text: 'Permissions', link: '/admin#permissions' },
      { text: 'Limits', link: '/limits' },
      { text: 'Performance', link: '/performance' },
    ],
  },
  {
    text: 'Reference',
    collapsed: true,
    items: [
      { text: 'Search all syntax', link: '/reference/' },
      { text: 'Events', link: '/reference/events' },
      { text: 'Effects', link: '/reference/effects' },
      { text: 'Conditions', link: '/reference/conditions' },
      { text: 'Expressions', link: '/reference/expressions' },
      { text: 'Types', link: '/reference/types' },
      { text: 'Functions', link: '/reference/functions' },
      { text: 'Skript parity', link: '/skript-parity' },
    ],
  },
  ...(integrations.length ? [{ text: 'Integrations', collapsed: true, items: integrations }] : []),
  {
    text: 'Project',
    collapsed: true,
    items: [
      { text: 'Contributing', link: '/contributing' },
      { text: 'Architecture', link: '/architecture' },
      { text: 'In-game testing', link: '/ingame-testing' },
      { text: 'Changelog', link: '/changelog' },
    ],
  },
]

/** Syntax pages that were renamed: old page path -> new page path (see docs/redirects.json). */
const redirects: Record<string, string> = JSON.parse(readFileSync(join(docsDir, 'redirects.json'), 'utf8'))

/** Writes a small page at every old URL that sends the visitor to the new one. */
function writeRedirects(outDir: string, base: string) {
  for (const [from, to] of Object.entries(redirects)) {
    const target = `${base}${to}`
    const file = join(outDir, `${from}.html`)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(
      file,
      `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Moved</title>` +
        `<link rel="canonical" href="${target}"><meta http-equiv="refresh" content="0; url=${target}">` +
        `<meta name="robots" content="noindex"></head><body><a href="${target}">This page moved.</a>` +
        `<script>location.replace(${JSON.stringify(target)} + location.hash)</script></body></html>`,
    )
  }
}

export default defineConfig({
  title: 'Carve',
  description: 'Skript-style scripting for Pumpkin servers. Write commands, events and minigames in plain English, /carve reload and they go live.',
  base: '/carve/',
  buildEnd: (config) => writeRedirects(config.outDir, '/carve/'),
  srcDir: '.',
  cleanUrls: true,
  lastUpdated: true,
  appearance: 'dark',
  head: [
    ['link', { rel: 'icon', href: '/carve/favicon.ico' }],
    ['meta', { name: 'theme-color', content: '#f28c28' }],
    ['meta', { property: 'og:title', content: 'Carve' }],
    ['meta', { property: 'og:description', content: 'Skript-style scripting for Pumpkin servers. Write commands, events and minigames in plain English, /carve reload and they go live.' }],
  ],
  markdown: {
    languages: [carveGrammar as any],
    theme: {
      light: codeTheme('light', {
        bg: '#f0e6d6', fg: '#2a2018', comment: '#6b5a48', string: '#3d6318',
        keyword: '#953f04', effect: '#764f00', variable: '#1a5878', constant: '#85296a',
      }),
      dark: codeTheme('dark', {
        bg: '#0e0b08', fg: '#f0e6da', comment: '#9c8975', string: '#b5cf7a',
        keyword: '#ff9d45', effect: '#ffd072', variable: '#8fc9dc', constant: '#e9a8c8',
      }),
    },
    config: (md) => {
      repoLinks(md)
      carveFences(md)
    },
  },
  themeConfig: {
    logo: { src: '/carve-icon.png', alt: 'Carve' },
    nav: [
      { text: 'Guide', link: '/getting-started' },
      { text: 'Syntax', link: '/syntax/triggers' },
      { text: 'Reference', link: '/reference/' },
      { text: 'Changelog', link: '/changelog' },
    ],
    sidebar,
    socialLinks: [{ icon: 'github', link: repo }],
    search: { provider: 'local' },
    editLink: {
      pattern: `${repo}/edit/master/docs/:path`,
      text: 'Edit this page on GitHub',
    },
    outline: { level: [2, 3], label: 'On this page' },
    lastUpdated: { text: 'Last updated' },
    footer: {
      message: 'Released under the MIT or Apache-2.0 license.',
      copyright: 'Carve is not affiliated with Mojang or the Pumpkin project.',
    },
  },
})
