import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { otherMods, otherModsHtml } from '../src/mods/installed.js'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const read = file => fs.readFileSync(path.join(ROOT, file), 'utf8')
const esc = value => String(value).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
const mod = (id, title, enabled = true, more = {}) => ({ id, title, version: '1.0', enabled, manual: false, ...more })
const rows = html => [...html.matchAll(/<li[\s\S]*?<\/li>/g)].map(([row]) => row.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim())

// The four of recompdev/tequila#713.
const FOUR = [mod('vise', 'VISE Runner'), mod('supergta', 'SuperGTA', true, { version: '1.4.1' }), mod('vicex', 'ViceX', true, { version: '2.2.2' }), mod('vironman', 'VIronMan', true, { version: '0.3.1' })]

test('every mod the page counts as enabled has a row', () => {
  assert.deepEqual(rows(otherModsHtml(FOUR, 'vise', false, esc)), ['SuperGTA 1.4.1 Enabled', 'ViceX 2.2.2 Enabled', 'VIronMan 0.3.1 Enabled'])
})

test('mods that are off come last and say so, and nothing is switched here', () => {
  const html = otherModsHtml([mod('a', 'Alpha', false), ...FOUR], 'vise', false, esc)
  assert.equal(rows(html).at(-1), 'Alpha 1.0 Disabled')
  assert.doesNotMatch(html, /<button|<input/)
})

test('while no mod loads, one that is on is paused', () => {
  const html = otherModsHtml([mod('a', 'Alpha'), mod('b', 'Beta', false)], 'vise', true, esc)
  assert.deepEqual(rows(html), ['Alpha 1.0 Paused', 'Beta 1.0 Disabled'])
  assert.doesNotMatch(html, /dot ok/)
})

test('VISE Runner alone, or no mod at all, leaves no empty list', () => {
  assert.equal(otherModsHtml([FOUR[0]], 'vise', false, esc), '')
  assert.equal(otherModsHtml([], 'vise', false, esc), '')
})

test('a mod put there by hand has no version, one without a name its id, and both are only text', () => {
  const html = otherModsHtml([mod('x', '<b>X</b>', true, { manual: true, version: 'manual' }), mod('y', '', true, { version: '' })], 'vise', false, esc)
  assert.match(html, /&lt;b&gt;X&lt;\/b&gt;/)
  assert.deepEqual(rows(html), ['y Enabled', '&lt;b&gt;X&lt;/b&gt; Manual Enabled'])
})

test('the order leaves the library as it was', () => {
  const before = FOUR.map(p => p.id)
  otherMods(FOUR, 'vise')
  assert.deepEqual(FOUR.map(p => p.id), before)
})

test('the page shows the list, and every language has its words', () => {
  assert.match(read('src/mods/mods.ts'), /otherModsHtml\(list\.library\.packages, VISE, /)
  for (const file of fs.readdirSync(path.join(ROOT, 'src/locales/tequila')).filter(f => f.endsWith('.ts'))) {
    const words = read(`src/locales/tequila/${file}`)
    for (const key of ['Installed mods', 'Enabled', 'Disabled', 'Paused', 'Manual']) assert.ok(words.includes(`  "${key}": `), `${file}: ${key}`)
  }
})
