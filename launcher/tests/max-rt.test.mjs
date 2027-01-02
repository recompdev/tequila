import assert from 'node:assert/strict'
import { test } from 'node:test'
import { RR_MIN_BUDGET, maxRtLoss } from '../src/max-rt.js'

const GiB = 2 ** 30
// What Windows gives the game of an 8, 10 and 12 GB card.
const [GB8, GB10, GB12] = [7.2 * GiB, 9.3 * GiB, 11.2 * GiB]
const native = {
  maxRt: 'on', rayReconstruction: 'on', upscaler: 'dlss', budgetBytes: GB8,
}

test('Native starts without Max Ray Tracing on 8 and 10 GB cards', () => {
  assert.equal(maxRtLoss(native), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB10 }), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB12 }), null)
  assert.equal(maxRtLoss({ ...native, budgetBytes: RR_MIN_BUDGET - 1 }), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: RR_MIN_BUDGET }), null)
  assert.equal(maxRtLoss({ ...native, upscaler: 'default' }), 'off')
})

test('no warning without a known budget, when forced, or with Max Ray Tracing off', () => {
  for (const budgetBytes of [undefined, null, 0]) assert.equal(maxRtLoss({ ...native, budgetBytes }), null)
  assert.equal(maxRtLoss({ ...native, rayReconstruction: 'force on' }), null)
  assert.equal(maxRtLoss({ ...native, forced: true }), null)
  for (const maxRt of ['off', 'default']) assert.equal(maxRtLoss({ ...native, maxRt }), null)
})

test('with ANR it is the same on any card', () => {
  const anr = { ...native, upscaler: 'anr' }
  for (const nvidia of [true, false]) {
  assert.equal(maxRtLoss({ ...anr, nvidia }), 'off')
  assert.equal(maxRtLoss({ ...anr, nvidia, budgetBytes: GB12 }), null)
  assert.equal(maxRtLoss({ ...anr, nvidia, forced: true }), null)
  }
})

test('no warning where something else than memory is missing', () => {
  assert.equal(maxRtLoss({ ...native, rayReconstruction: 'off' }), null)
  assert.equal(maxRtLoss({ ...native, upscaler: 'fsr' }), null)
  assert.equal(maxRtLoss({ ...native, nvidia: false }), null)
})

test('the player\'s own limit counts like a smaller card', () => {
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB12, limitMib: 8192 }), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB12, limitMib: 10240 }), null)
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB12, limitMib: null }), null)
  assert.equal(maxRtLoss({ ...native, budgetBytes: null, limitMib: 8192 }), null)
})
