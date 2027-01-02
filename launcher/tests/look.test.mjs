import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const read = file => fs.readFileSync(path.join(ROOT, file), 'utf8')
const KEY = 'tequila.launcherUi'

const storage = (entries = {}) => {
  const kept = new Map(Object.entries(entries))
  return {
    getItem: key => kept.get(key) ?? null,
    setItem: (key, value) => void kept.set(key, String(value)),
    removeItem: key => void kept.delete(key),
  }
}

/** The look is read once per page load: each call here is one load over the same storages. */
let loads = 0
const load = async (local, session = storage()) => {
  Object.defineProperty(globalThis, 'localStorage', { value: local, configurable: true, writable: true })
  Object.defineProperty(globalThis, 'sessionStorage', { value: session, configurable: true, writable: true })
  return import(`../src/look.ts?load=${++loads}`)
}

test('the launcher starts in Liquid Glass when no look was chosen', async () => {
  const page = await load(storage())
  assert.equal(page.look, 'liquid-glass')
  assert.equal(page.GLASS, true)
})

test('an unknown look and a storage that cannot be read both give Liquid Glass', async () => {
  for (const value of ['', 'glass', 'Classic', 'null']) {
    assert.equal((await load(storage({ [KEY]: value }))).look, 'liquid-glass', `"${value}"`)
  }
  const closed = { getItem() { throw new Error('closed') }, setItem() {}, removeItem() {} }
  assert.equal((await load(closed)).look, 'liquid-glass')
})

test('a saved look is kept', async () => {
  const classic = await load(storage({ [KEY]: 'classic' }))
  assert.equal(classic.look, 'classic')
  assert.equal(classic.GLASS, false)
  assert.equal((await load(storage({ [KEY]: 'liquid-glass' }))).look, 'liquid-glass')
})

test('a change of look lasts, in both directions, and hands over what the page kept', async () => {
  const local = storage()
  const session = storage()

  const first = await load(local, session)
  first.chooseLook('classic', ['line'])
  assert.equal(first.look, 'liquid-glass', 'the page that is open keeps its look')
  assert.equal(local.getItem(KEY), 'classic')

  const second = await load(local, session)
  assert.equal(second.look, 'classic')
  assert.deepEqual(second.keptFromOtherLook(), ['line'])
  assert.ok(!second.keptFromOtherLook(), 'handed over once only')

  second.chooseLook('liquid-glass', [])
  assert.equal(local.getItem(KEY), 'liquid-glass')
  assert.equal((await load(local, session)).look, 'liquid-glass')
  assert.equal((await load(local)).look, 'liquid-glass', 'also in a later session')
})

test('the window opens as the Liquid Glass look wears it', () => {
  const [window] = JSON.parse(read('src-tauri/tauri.conf.json')).app.windows
  assert.equal(window.shadow, false)
  assert.match(read('src-tauri/src/main.rs'), /static CLASSIC_LOOK: [\w:]*AtomicBool = [\w:]*AtomicBool::new\(false\)/)
})

test('each look has the button to the other one, with a name and the busy state', () => {
  const main = read('src/main.ts')
  const buttons = [...main.matchAll(/<button[^>]*id="look-toggle-btn"[^\n]*/g)].map(([line]) => line)
  assert.equal(buttons.length, 2)
  for (const [look, name] of [['classic', 'Switch to Classic'], ['liquid-glass', 'Switch to Liquid Glass']]) {
    const button = buttons.find(line => line.includes(`data-look="${look}"`))
    assert.ok(button, look)
    assert.ok(button.includes(`title="${name}"`) && button.includes(`aria-label="${name}"`), name)
    assert.ok(button.includes("lookLocked() ? ' disabled' : ''"), `${look} waits like the Settings row`)
  }
  assert.match(main, /updateLookButtons\(\)\r?\n  updateResetButtons\(\)/)
  assert.ok(main.includes('data-look="${value}"'), 'the row in Settings stays')
})
