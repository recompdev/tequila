import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const TEQUILA_DIR = path.join(ROOT, 'src', 'locales', 'tequila')
const TEMPLATE_PATH = path.join(TEQUILA_DIR, 'en.template.json')

const KEY_LINE_RE = /^\s*"((?:[^"\\]|\\.)+)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$/gm
const PLACEHOLDER_RE = /\{\d+\}/g

const V090_REQUIRED_KEYS = [
  'Show time played',
  'Display cumulative playtime in the launcher banner and live telemetry panel. Playtime continues tracking in the background even when hidden.',
  'Show time played: On',
  'Show time played: Off',
  'Show total hours played',
  'Appends your cumulative playtime to your Discord Rich Presence tooltip (shown once you have at least 1 minute played).',
  'Display / Monitor',
  'Default (Primary)',
  'Reset Display / Monitor',
  'Selects which monitor the game launches on in Native mode (sets',
  '). Default uses your primary display.',
  'Monitor {0}',
  'Monitor {0} (disconnected)',
  'Monitor {0}: {1} ({2}×{3})',
  'Monitor {0}: {1} ({2}×{3}) · Primary',
  'Monitor {0} is not currently connected ({1} detected). TEQUILA will fall back to your primary display until it reconnects or you choose another monitor.',
  'Monitor {0} is not currently connected. TEQUILA will fall back to your primary display until it reconnects or you choose another monitor.',
  'Custom…',
  'Custom ({0})…',
  'Width',
  'Height',
  'Custom resolution width',
  'Custom resolution height',
  'Apply',
  'Even numbers, 640–7680 × 360–4320',
  'Enter whole numbers for width and height.',
  'Width must be 640–7680 and height 360–4320.',
  'Width and height must both be even numbers.',
  'Launch Command & Environment',
  'Copy the exact executable, arguments, and sorted',
  'environment variables TEQUILA passes on Play.',
  'Copy Launch Env',
  'Copied launch command and {0} LARP_* variables to the clipboard.',
  'Direct-Launch Desktop Shortcut',
  'Create a Desktop shortcut (',
  ') that launches straight into the game with',
  'Create Direct Shortcut',
  'Created Desktop shortcut: {0}',
  'Switch / Rollback Version',
  'Install another TEQUILA release',
  'Switch to an earlier or newer verified release from GitHub. Downloads are verified with SHA-256 and keep your saves, settings, and mods intact.',
  'Load versions',
  'No verifiable releases found.',
  'Switch Version',
  'Refresh version list',
  '(Installed)',
  'Pre-release',
  'Switch to TEQUILA v{0}?',
  'TEQUILA will download and SHA-256 verify {0} ({1}), replace the launcher and core files, and restart automatically. Your saves, settings, and mods will stay intact.',
  'Switch & Restart',
  'Stop TEQUILA before switching versions.',
  'Wait for runtime installation to finish before switching versions.',
  'Switching to TEQUILA v{0}…',
  'Sparkling or flashing water on your Radeon?',
  'Turn on the Water sparkle workaround. It may reduce performance, and you can turn it off again in Settings > Advanced.',
  'Turn on workaround',
  'HUD placement',
  'Centered',
  'Screen edges',
  "On a picture wider than 16:9: the HUD and the menus in its 16:9 middle or at the screen's edges.",
  'PS5 Pro RT Preset applied (previous settings backed up to settings-old.ini)',
  'The PS5 Pro preset with ray-traced sun and local shadows, matching the picture of a real PS5 Pro. Costs more FPS. Your current settings are saved first.',
  'Tuned RTX graphics for 60 FPS with DLSS Quality and Ray Reconstruction. Your current settings are saved first.',
]

const EXPECTED_LOCALES = [
  'ar', 'de', 'es', 'fr', 'it', 'ja', 'ko', 'pl', 'pt-BR', 'pt-PT', 'ru', 'tr', 'vi', 'zh-CN', 'zh-TW',
]

function parseCatalog(filePath) {
  const raw = fs.readFileSync(filePath)
  assert.ok(!(raw[0] === 0xef && raw[1] === 0xbb && raw[2] === 0xbf), `${path.basename(filePath)} must not have UTF-8 BOM`)
  const text = raw.toString('utf8')
  assert.ok(!text.includes('\r\n'), `${path.basename(filePath)} must keep LF line endings`)
  const entries = new Map()
  for (const m of text.matchAll(KEY_LINE_RE)) {
    const key = JSON.parse(`"${m[1]}"`)
    const val = JSON.parse(`"${m[2]}"`)
    assert.ok(!entries.has(key), `${path.basename(filePath)} has duplicate key: ${key}`)
    entries.set(key, val)
  }
  return entries
}

function placeholders(text) {
  return [...text.matchAll(PLACEHOLDER_RE)].map(m => m[0]).sort()
}

test('en.template.json contains every v0.9.0 key in sorted UTF-8 LF format without BOM', () => {
  const raw = fs.readFileSync(TEMPLATE_PATH)
  assert.ok(!(raw[0] === 0xef && raw[1] === 0xbb && raw[2] === 0xbf), 'en.template.json must not have UTF-8 BOM')
  const text = raw.toString('utf8')
  assert.ok(!text.includes('\r\n'), 'en.template.json must keep LF line endings')
  const obj = JSON.parse(text)
  const keys = Object.keys(obj)
  const sorted = [...keys].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
  assert.deepEqual(keys, sorted, 'en.template.json keys must stay sorted')
  for (const key of V090_REQUIRED_KEYS) {
    assert.ok(Object.hasOwn(obj, key), `en.template.json missing key: ${key}`)
  }
})

test('all 15 shipped tequila locale files translate every v0.9.0 key with exact placeholder parity', () => {
  const shipped = fs
    .readdirSync(TEQUILA_DIR)
    .filter(f => f.endsWith('.ts'))
    .map(f => f.slice(0, -3))
    .sort()
  assert.deepEqual(shipped, EXPECTED_LOCALES)

  for (const lang of shipped) {
    const catalog = parseCatalog(path.join(TEQUILA_DIR, `${lang}.ts`))
    for (const key of V090_REQUIRED_KEYS) {
      assert.ok(catalog.has(key), `${lang}.ts missing v0.9.0 key: ${key}`)
      const value = catalog.get(key)
      assert.ok(value && value.trim().length > 0, `${lang}.ts has blank value for: ${key}`)
      assert.deepEqual(
        placeholders(value),
        placeholders(key),
        `${lang}.ts placeholder mismatch for "${key}": got "${value}"`,
      )
    }
  }
})
