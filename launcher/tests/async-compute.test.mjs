import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asyncComputeNote, withoutAsyncOn } from '../src/async-compute.js'

test('a settings.ini with async compute off is never called on', () => {
  for (const workers of [0, 5, 8]) {
    assert.equal(asyncComputeNote(workers, true, 'off'), 'Async Compute: follows in-game setting (currently Off).')
  }
})

test('otherwise the line says what decides', () => {
  assert.equal(asyncComputeNote(5, true, 'on'), 'Async Compute: follows in-game setting (currently On).')
  assert.equal(asyncComputeNote(5, true, undefined), 'Async Compute: follows in-game setting (not set in settings.ini).')
  assert.equal(asyncComputeNote(8, false, 'on'), '')
})

test('native lends async compute contexts with 6-8 workers on discrete GPUs', () => {
  assert.equal(
    asyncComputeNote(8, true, 'on'),
    'Async Compute: follows in-game setting (currently On) — Native lends async compute contexts on discrete GPUs.',
  )
  assert.equal(
    asyncComputeNote(8, true, undefined),
    'Async Compute: follows in-game setting (not set in settings.ini) — Native lends async compute contexts on discrete GPUs.',
  )
  assert.equal(asyncComputeNote(0, true, 'on'), 'Async Compute: follows in-game setting (currently On).')
  assert.equal(asyncComputeNote(8, true, 'off'), 'Async Compute: follows in-game setting (currently Off).')
  assert.equal(asyncComputeNote(8, false, 'on'), '')
})

test('the profile texts lose only their "on" claim', () => {
  assert.equal(withoutAsyncOn('Applies 5 workers, async compute on.'), 'Applies 5 workers.')
  assert.equal(
    withoutAsyncOn('Auto keeps the standard values: Auto Subrender Workers, Async Compute On.'),
    'Auto keeps the standard values: Auto Subrender Workers.',
  )
  assert.equal(withoutAsyncOn('Applies 8 workers, async compute off.'), 'Applies 8 workers, async compute off.')
})
