import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import { HOTKEYS, boundKeys, hotkeyProblem } from '../src/hotkeys.js'

const KEYS = { RS: ['C', 'Mouse3'], A: ['Shift', 'Enter'], Dive: ['LCtrl'], ToggleOnFoot: ['F5'] }

test('a hotkey takes keys of the keyboard, and not the menu\'s or Windows\'', () => {
  for (const token of ['F2', 'Home', '0x91', 'N', 'F5']) assert.equal(hotkeyProblem('ToggleNeuralRendering', token, KEYS), null, token)
  for (const token of ['Mouse4', 'WheelUp', 'Alt', 'RAlt', 'F10', '0xA4', '0x05']) {
    assert.equal(hotkeyProblem('ToggleNeuralRendering', token, KEYS), 'unusable', token)
  }
})

test('a key of a game control is no hotkey, on either side of the keyboard', () => {
  for (const token of ['c', 'Enter', 'Shift', 'RShift', 'Ctrl', 'LCtrl']) assert.equal(hotkeyProblem('CycleAutoCenter', token, KEYS), 'taken', token)
  assert.equal(hotkeyProblem('CycleAutoCenter', 'RCtrl', KEYS), null)
})

test('game controls take any key, a hotkey\'s too', () => {
  for (const token of ['Mouse4', 'F5', 'F10', 'Alt', 'C']) assert.equal(hotkeyProblem('RS', token, KEYS), null, token)
})

test('the page, the launcher\'s file and both engines have the same lines', () => {
  const read = path => fs.readFileSync(new URL(path, import.meta.url), 'utf8')
  for (const path of [
    '../src/controls.ts',
    '../src-tauri/src/bindings.rs',
    '../../crates/larp-hle/src/modules/gameinput/mnk.rs',
    '../../native/crates/tequila-input/src/mnk.rs',
  ]) {
    const text = read(path)
    // The classic engine has no screenshot key.
    const names = path.includes('larp-hle') ? HOTKEYS.filter(name => name !== 'Screenshot') : HOTKEYS
    for (const name of names) assert.ok(text.includes(name), `${name} in ${path}`)
  }
})

test('the screenshot key shows F12 until set, and can be removed', () => {
  assert.deepEqual(boundKeys('Screenshot', {}), ['F12'])
  assert.deepEqual(boundKeys('Screenshot', { Screenshot: [] }), [])
  assert.deepEqual(boundKeys('Screenshot', { Screenshot: ['F9'] }), ['F9'])
  assert.deepEqual(boundKeys('A', {}), [])
  assert.equal(hotkeyProblem('Screenshot', 'F12', KEYS), null)
  assert.equal(hotkeyProblem('Screenshot', 'C', KEYS), 'taken')
  assert.equal(hotkeyProblem('Screenshot', 'Mouse4', KEYS), 'unusable')
})
