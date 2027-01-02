#!/usr/bin/env node
// Extracts Tequila launcher UI strings into a translator template, exports
// per-language missing keys, and imports filled JSON translations back into
// `src/locales/tequila/<lang>.ts`.
//
// Usage:
//   node scripts/sync-locales.mjs template
//   node scripts/sync-locales.mjs missing <lang> [out.json]
//   node scripts/sync-locales.mjs import <lang> <in.json>

import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const SRC = path.join(ROOT, 'src')
const LOCALES = path.join(SRC, 'locales')
const TEQUILA_LOCALES = path.join(LOCALES, 'tequila')
const TEMPLATE_PATH = path.join(TEQUILA_LOCALES, 'en.template.json')

const KEY_LINE_RE = /^\s*"((?:[^"\\]|\\.)+)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$/gm

function unescapeJson(raw) {
  return JSON.parse(`"${raw}"`)
}

function loadTsCatalog(filePath) {
  const out = new Map()
  if (!fs.existsSync(filePath)) return out
  const text = fs.readFileSync(filePath, 'utf8')
  for (const m of text.matchAll(KEY_LINE_RE)) {
    out.set(unescapeJson(m[1]), unescapeJson(m[2]))
  }
  return out
}

function writeTsCatalog(filePath, map) {
  const entries = [...map.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
  const lines = [
    '// Tequila-specific launcher strings. Keys are the English source text.',
    'export default {',
    ...entries.map(([k, v]) => `  ${JSON.stringify(k)}: ${JSON.stringify(v)},`),
    '} as const',
    '',
  ]
  fs.writeFileSync(filePath, lines.join('\n'), 'utf8')
}

function decodeHtml(s) {
  return s
    .replaceAll('&amp;', '&')
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'")
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
}

function looksTranslatable(s) {
  const trimmed = s.trim()
  if (!trimmed || trimmed.length < 2) return false
  if (!/[A-Za-z]{2,}/.test(trimmed)) return false
  if (/^https?:\/\//i.test(trimmed)) return false
  if (/^[A-Z0-9_]+=[A-Za-z0-9_.-]+$/.test(trimmed)) return false
  if (/^[a-z0-9_./:-]+$/i.test(trimmed) && !/^[A-Z][a-z]+$/.test(trimmed)) return false
  if (/^#[0-9a-f]{3,8}$/i.test(trimmed)) return false
  if (trimmed.includes('${')) return false
  if (/<\/?[a-z][^>]*>/i.test(trimmed)) return false
  return true
}

function extractFromJsonStrings(filePath, into) {
  if (!fs.existsSync(filePath)) return
  const data = JSON.parse(fs.readFileSync(filePath, 'utf8'))
  const walk = value => {
    if (typeof value === 'string') {
      if (looksTranslatable(value)) into.add(value.trim())
    } else if (Array.isArray(value)) {
      for (const item of value) walk(item)
    } else if (value && typeof value === 'object') {
      for (const item of Object.values(value)) walk(item)
    }
  }
  walk(data)
}

function unescapeJsString(raw, quote) {
  return raw
    .replaceAll(`\\${quote}`, quote)
    .replaceAll('\\n', '\n')
    .replaceAll('\\t', '\t')
    .replaceAll('\\\\', '\\')
}

function extractFromRustSettings(filePath, into) {
  if (!fs.existsSync(filePath)) return
  const text = fs.readFileSync(filePath, 'utf8')
  // Match Setting struct fields `label: "..."`, `description: "..."`
  for (const m of text.matchAll(/\b(?:label|description)\s*:\s*"((?:[^"\\]|\\.)+)"/g)) {
    const val = unescapeJson(m[1]).trim()
    if (looksTranslatable(val)) into.add(val)
  }
  // Match helper calls like untested("key", "Label", "Description", ...) and ours("key", "Label", "Description", ...)
  for (const m of text.matchAll(/\b(?:untested|ours|picture|simple)\(\s*"[^"]+"\s*,\s*"((?:[^"\\]|\\.)+)"\s*,\s*"((?:[^"\\]|\\.)+)"/g)) {
    for (const raw of [m[1], m[2]]) {
      const val = unescapeJson(raw).trim()
      if (looksTranslatable(val)) into.add(val)
    }
  }
}

function extractFromTs(filePath, into) {
  if (!fs.existsSync(filePath)) return
  const text = fs.readFileSync(filePath, 'utf8')

  // 1. Direct t('...') / t("...") calls.
  for (const m of text.matchAll(/\bt\(\s*(['"])((?:\\.|(?!\1)[^\\\r\n])+)\1/g)) {
    const val = unescapeJsString(m[2], m[1]).trim()
    if (looksTranslatable(val)) into.add(val)
  }

  // 2. Named UI string properties (controls.ts, dialogs, presets, etc.).
  for (const m of text.matchAll(/\b(?:label|description|title|heading|placeholder|offHint)\s*:\s*(['"])((?:\\.|(?!\1)[^\\\r\n])+)\1/g)) {
    const val = unescapeJsString(m[2], m[1]).trim()
    if (looksTranslatable(val)) into.add(val)
  }

  // 2b. `notes: [ '...', '...' ]` arrays and `friendlyDescriptions` / `OPTION_LABELS` entries in controls.ts.
  for (const m of text.matchAll(/\bnotes\s*:\s*\[([\s\S]*?)\]/g)) {
    for (const s of m[1].matchAll(/(['"])((?:\\.|(?!\1)[^\\\r\n])+)\1/g)) {
      const val = unescapeJsString(s[2], s[1]).trim()
      if (looksTranslatable(val)) into.add(val)
    }
  }
  for (const m of text.matchAll(/\bfriendlyDescriptions\s*:[\s\S]*?=\s*\{([\s\S]*?)\n\}/g)) {
    for (const s of m[1].matchAll(/:\s*(['"])((?:\\.|(?!\1)[^\\\r\n])+)\1/g)) {
      const val = unescapeJsString(s[2], s[1]).trim()
      if (looksTranslatable(val)) into.add(val)
    }
  }

  // 3. HTML attributes translated by i18n.ts (`title`, `aria-label`, `placeholder`).
  for (const m of text.matchAll(/\b(?:title|aria-label|placeholder)="([^"${}\r\n]+)"/g)) {
    const val = decodeHtml(m[1]).trim()
    if (looksTranslatable(val)) into.add(val)
  }

  // 4. Plain text inside common HTML tags in template literals (including multi-line text, no interpolations).
  for (const m of text.matchAll(/<(?:button|span|h[1-6]|p|label|th|dt|summary|option|a|strong|small|em)\b[^>]*>([^<>${}]+)<\/(?:button|span|h[1-6]|p|label|th|dt|summary|option|a|strong|small|em)>/g)) {
    const val = decodeHtml(m[1]).replace(/\s+/g, ' ').trim()
    if (looksTranslatable(val)) into.add(val)
  }
}

function collectAllKeys() {
  const keys = new Set()

  // Union of all existing Tequila locale catalogs (so zh-CN, vi, etc. keys are never lost).
  for (const name of fs.readdirSync(TEQUILA_LOCALES)) {
    if (!name.endsWith('.ts')) continue
    for (const key of loadTsCatalog(path.join(TEQUILA_LOCALES, name)).keys()) {
      keys.add(key)
    }
  }

  // Dedicated launcher JSON string tables.
  for (const rel of [
    'marketplace/strings.json',
    'mods/strings.json',
    'trophies/strings.json',
  ]) {
    extractFromJsonStrings(path.join(SRC, rel), keys)
  }

  // TypeScript UI modules + index.html.
  for (const rel of [
    'controls.ts',
    'main.ts',
    'debug-tab.ts',
    'external-settings.ts',
    'settings-layout.js',
    'max-rt-dialog.ts',
    'release-notes-page.ts',
    'reset-dialog.ts',
    'settings-search.ts',
    'marketplace/marketplace.ts',
    'mods/mods.ts',
    'picker/picker.ts',
    'trophies/trophies.ts',
    'version-menu.ts',
  ]) {
    extractFromTs(path.join(SRC, rel), keys)
  }
  extractFromTs(path.join(ROOT, 'index.html'), keys)

  // Engine settings catalogs rendered dynamically in the Launcher Settings tab.
  for (const rel of [
    '../crates/larp-game/src/settings.rs',
    '../native/crates/larp-game/src/settings.rs',
  ]) {
    extractFromRustSettings(path.join(ROOT, rel), keys)
  }

  // Drop keys already present in the shared base catalog across all shipped languages.
  const baseFiles = fs.readdirSync(LOCALES).filter(f => f.endsWith('.ts'))
  let commonBase = null
  for (const f of baseFiles) {
    const set = new Set(loadTsCatalog(path.join(LOCALES, f)).keys())
    commonBase = commonBase ? new Set([...commonBase].filter(k => set.has(k))) : set
  }

  // Keep any key that is either in an existing tequila/*.ts file OR missing from commonBase.
  const existingTequila = new Set()
  for (const name of fs.readdirSync(TEQUILA_LOCALES)) {
    if (!name.endsWith('.ts')) continue
    for (const key of loadTsCatalog(path.join(TEQUILA_LOCALES, name)).keys()) {
      existingTequila.add(key)
    }
  }

  const out = [...keys]
    .filter(k => !/<\/?[a-z][^>]*>/i.test(k) && (existingTequila.has(k) || !commonBase?.has(k)))
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
  return out
}

function listLanguages() {
  return fs
    .readdirSync(TEQUILA_LOCALES)
    .filter(f => f.endsWith('.ts'))
    .map(f => f.slice(0, -3))
    .sort()
}

function cmdTemplate() {
  const keys = collectAllKeys()
  const obj = Object.fromEntries(keys.map(k => [k, '']))
  fs.writeFileSync(TEMPLATE_PATH, JSON.stringify(obj, null, 2) + '\n', 'utf8')
  console.log(`Wrote ${keys.length} keys to ${path.relative(ROOT, TEMPLATE_PATH)}`)
}

function cmdMissing(lang, outPath) {
  if (!lang) {
    console.error(`Missing language code. Available: ${listLanguages().join(', ')}`)
    process.exit(1)
  }
  const baseFile = path.join(LOCALES, `${lang}.ts`)
  const tqFile = path.join(TEQUILA_LOCALES, `${lang}.ts`)
  const known = new Set([...loadTsCatalog(baseFile).keys(), ...loadTsCatalog(tqFile).keys()])
  const templateKeys = fs.existsSync(TEMPLATE_PATH)
    ? Object.keys(JSON.parse(fs.readFileSync(TEMPLATE_PATH, 'utf8')))
    : collectAllKeys()

  const missing = templateKeys.filter(k => !known.has(k))
  const obj = Object.fromEntries(missing.map(k => [k, '']))
  const target = outPath ? path.resolve(outPath) : path.join(TEQUILA_LOCALES, `${lang}.missing.json`)
  fs.writeFileSync(target, JSON.stringify(obj, null, 2) + '\n', 'utf8')
  console.log(`${lang}: ${known.size} translated, ${missing.length} missing -> ${target}`)
}

function cmdImport(lang, inPath) {
  if (!lang || !inPath) {
    console.error('Usage: node scripts/sync-locales.mjs import <lang> <in.json>')
    process.exit(1)
  }
  const tqFile = path.join(TEQUILA_LOCALES, `${lang}.ts`)
  const current = loadTsCatalog(tqFile)
  const incoming = JSON.parse(fs.readFileSync(path.resolve(inPath), 'utf8'))
  let added = 0
  let updated = 0
  for (const [k, v] of Object.entries(incoming)) {
    if (typeof v !== 'string') continue
    const trimmed = v.trim()
    if (!trimmed) continue
    if (!current.has(k)) added++
    else if (current.get(k) !== trimmed) updated++
    current.set(k, trimmed)
  }
  writeTsCatalog(tqFile, current)
  console.log(`${lang}: +${added} added, ${updated} updated (${current.size} total in ${path.relative(ROOT, tqFile)})`)
}

const [cmd, ...args] = process.argv.slice(2)
if (cmd === 'template') cmdTemplate()
else if (cmd === 'missing') cmdMissing(args[0], args[1])
else if (cmd === 'import') cmdImport(args[0], args[1])
else {
  console.error('Usage: node scripts/sync-locales.mjs <template | missing <lang> [out.json] | import <lang> <in.json>>')
  process.exit(1)
}
