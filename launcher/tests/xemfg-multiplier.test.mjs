import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import { settleMultiplier, xemfgActive } from '../src/xemfg-multiplier.js'

const on = { xemfgStandalone: true, useMfgUnlocker: true, optiscalerXefg: false, dlssInt8: 'off' }

test('XeMFG counts only where a start would use it', () => {
  for (const [fg, gen] of [['2x', 'dlss'], ['4x', 'default'], ['off', 'fsr'], ['default', 'xess'], [undefined, undefined]]) {
    assert.equal(xemfgActive(on, fg, gen), true, `${fg} ${gen}`)
  }
  assert.equal(xemfgActive(on, '2x', 'fsr'), false)
  assert.equal(xemfgActive(on, '3x', 'xess'), false)
  for (const other of [{ xemfgStandalone: false }, { useMfgUnlocker: false }, { optiscalerXefg: true }, { dlssInt8: 'm-int8' }]) {
    assert.equal(xemfgActive({ ...on, ...other }, '3x', 'dlss'), false, JSON.stringify(other))
  }
})

/** The launcher over several changes: what is saved in settings.ini and what is kept beside it. */
function launcher(chosen, kept = '') {
  const state = { chosen, kept }
  return (active, change = {}, offered = true) => {
    Object.assign(state, change)
    const next = settleMultiplier({ active, chosen: state.chosen, kept: state.kept, offered })
    Object.assign(state, { chosen: next.value, kept: next.kept })
    return [state.chosen, state.kept, next.change]
  }
}

test('a saved 3x or 4x waits at 2x and comes back', () => {
  for (const saved of ['3x', '4x']) {
    const step = launcher(saved)
    assert.deepEqual(step(true), ['2x', saved, 'held'])
    assert.deepEqual(step(true), ['2x', saved, ''], 'told once')
    assert.deepEqual(step(false), [saved, '', 'restored'])
    assert.deepEqual(step(false), [saved, '', ''])
  }
})

test('a choice made meanwhile is not undone', () => {
  for (const other of ['off', 'default']) {
    const step = launcher('4x')
    step(true)
    assert.deepEqual(step(true, { chosen: other }), [other, '', ''])
    assert.deepEqual(step(false), [other, '', ''])
  }
  const step = launcher('3x')
  step(true)
  // 4x from the game's own menu: the newer one is kept.
  assert.deepEqual(step(true, { chosen: '4x' }), ['2x', '4x', 'held'])
})

test('it does not come back where 3x and 4x are not offered, and is not lost', () => {
  const step = launcher('4x')
  step(true)
  assert.deepEqual(step(false, {}, false), ['2x', '4x', ''])
  assert.deepEqual(step(false), ['4x', '', 'restored'])
})

test('without XeMFG nothing changes', () => {
  for (const chosen of ['default', 'off', '2x', '3x', '4x']) assert.deepEqual(launcher(chosen)(false), [chosen, '', ''])
})

test('every language has the texts', () => {
  const main = fs.readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8')
  const texts = main.match(/'XeMFG is (?:on|off): [^']+'/g).map(text => text.slice(1, -1))
  assert.equal(texts.length, 3)
  const dir = new URL('../src/locales/tequila/', import.meta.url)
  const template = JSON.parse(fs.readFileSync(new URL('en.template.json', dir), 'utf8'))
  for (const text of texts) assert.ok(Object.hasOwn(template, text), text)
  const files = fs.readdirSync(dir).filter(name => name.endsWith('.ts'))
  assert.equal(files.length, 15)
  for (const name of files) {
    const table = fs.readFileSync(new URL(name, dir), 'utf8')
    for (const text of texts) {
      const line = table.split(/\r?\n/).find(line => line.startsWith(`  ${JSON.stringify(text)}: "`))
      assert.ok(line, `${name}: ${text}`)
      if (text.includes('MFG-Unlocker')) assert.ok(line.split('": "')[1].includes('MFG-Unlocker'), name)
    }
  }
})
