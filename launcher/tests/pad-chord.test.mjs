import assert from 'node:assert/strict'
import { test } from 'node:test'
import { PAD_BUTTONS, chordProblem, createChordCapture, heldButtons, parseChord, toggleChordButton } from '../src/pad-chord.js'

const pad = (pressed, mapping = 'standard') => ({
  mapping,
  buttons: Array.from({ length: 17 }, (_, at) => ({ pressed: pressed.includes(at), value: pressed.includes(at) ? 1 : 0 })),
})

test('a combination is read in any case and written one way', () => {
  assert.deepEqual(parseChord(' rb + LB+nope+rb'), ['LB', 'RB'])
  assert.deepEqual(parseChord(''), [])
  assert.equal(toggleChordButton('RB', 'LB'), 'LB+RB')
  assert.equal(toggleChordButton('LB+RB', 'RB'), 'LB')
  assert.equal(toggleChordButton('LB', 'LB'), '')
})

test('no button and a lone button are warned about', () => {
  assert.equal(chordProblem(''), 'empty')
  assert.equal(chordProblem('View'), 'single')
  assert.equal(chordProblem('LS+RS'), null)
})

test('the standard mapping gives every button its name; other mappings and empty places are left out', () => {
  assert.deepEqual(heldButtons([pad([...Array(17).keys()])]), PAD_BUTTONS)
  assert.deepEqual(heldButtons([null, pad([8, 10]), pad([0], '')]), ['LS', 'View'])
})

test('a capture takes everything held until all is let go, but not what was held before', () => {
  const capture = createChordCapture()
  assert.equal(capture(['A']), null)
  assert.equal(capture([]), null)
  assert.equal(capture(['RB']), null)
  assert.equal(capture(['LB', 'RB']), null)
  assert.equal(capture(['LB']), null)
  assert.equal(capture([]), 'LB+RB')
})
