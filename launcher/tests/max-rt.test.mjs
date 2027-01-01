import assert from 'node:assert/strict'
import { test } from 'node:test'
import { RR_MIN_BUDGET, maxRtLoss } from '../src/max-rt.js'

const GiB = 2 ** 30
// What Windows gives the game of an 8, 10 and 12 GB card.
const [GB8, GB10, GB12] = [7.2 * GiB, 9.3 * GiB, 11.2 * GiB]
const native = {
  engine: 'native', maxRt: 'on', rayReconstruction: 'on', upscaler: 'dlss', frameGeneration: 'default', budgetBytes: GB8,
}
const classic = { ...native, engine: 'classic' }

test('Native starts without Max Ray Tracing on 8 and 10 GB cards', () => {
  assert.equal(maxRtLoss(native), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB10 }), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: GB12 }), null)
  assert.equal(maxRtLoss({ ...native, budgetBytes: RR_MIN_BUDGET - 1 }), 'off')
  assert.equal(maxRtLoss({ ...native, budgetBytes: RR_MIN_BUDGET }), null)
  assert.equal(maxRtLoss({ ...native, upscaler: 'default', frameGeneration: '2x' }), 'off')
})

test('Classic pauses it only while frames are generated', () => {
  for (const frameGeneration of ['default', 'off']) assert.equal(maxRtLoss({ ...classic, frameGeneration }), null)
  for (const frameGeneration of ['2x', '4x']) {
    assert.equal(maxRtLoss({ ...classic, frameGeneration }), 'paused')
    assert.equal(maxRtLoss({ ...classic, frameGeneration, budgetBytes: GB10 }), 'paused')
    assert.equal(maxRtLoss({ ...classic, frameGeneration, budgetBytes: GB12 }), null)
  }
})

test('no warning without a known budget, when forced, or with Max Ray Tracing off', () => {
  for (const engine of [native, { ...classic, frameGeneration: '2x' }]) {
    for (const budgetBytes of [undefined, null, 0]) assert.equal(maxRtLoss({ ...engine, budgetBytes }), null)
    assert.equal(maxRtLoss({ ...engine, rayReconstruction: 'force on' }), null)
    assert.equal(maxRtLoss({ ...engine, forced: true }), null)
    for (const maxRt of ['off', 'default']) assert.equal(maxRtLoss({ ...engine, maxRt }), null)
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

test('Only a verified Native OtterRR route extends the Max RT budget warning to AMD', () => {
  const amd = { ...native, nvidia: false }
  assert.equal(maxRtLoss(amd), null)
  assert.equal(maxRtLoss({ ...amd, otterRr: true }), 'off')
  assert.equal(maxRtLoss({ ...amd, otterRr: true, budgetBytes: GB12 }), null)
  assert.equal(maxRtLoss({ ...amd, otterRr: true, forced: true }), null)
  assert.equal(maxRtLoss({ ...amd, engine: 'classic', frameGeneration: '2x', otterRr: true }), null)
})
