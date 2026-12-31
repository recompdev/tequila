import assert from 'node:assert/strict'
import test from 'node:test'
import { RENDER_SCALE_PRESETS, customScale, drawnSize, modeOfPercent, percentOfMode, scaleOfMode } from '../src/render-scale.js'

test('each preset keeps its name through the slider', () => {
  for (const { mode, percent } of RENDER_SCALE_PRESETS) {
    assert.equal(percentOfMode(mode), percent)
    assert.equal(modeOfPercent(percent), mode)
  }
})

test('a place between the presets is saved as a part both engines can read', () => {
  assert.equal(modeOfPercent(75), '0.75')
  assert.equal(modeOfPercent(40), '0.40')
  assert.equal(modeOfPercent(99), '0.99')
  assert.equal(modeOfPercent(10), 'ultra performance')
  assert.equal(modeOfPercent(140), 'native')
  for (let percent = 33; percent <= 100; percent++) assert.equal(percentOfMode(modeOfPercent(percent)), percent)
})

test('only numbers from 0.33 to 1 are a custom scale', () => {
  assert.equal(customScale('0.75'), 0.75)
  assert.equal(customScale('.5'), 0.5)
  assert.equal(customScale('1.0'), 1)
  for (const bad of ['0.32', '1.01', '75', '75%', '', 'quality', 'default', 'NaN', undefined]) assert.equal(customScale(bad), null, String(bad))
  assert.equal(scaleOfMode('default'), 2 / 3)
  assert.equal(percentOfMode('default'), 67)
})

test('the drawn size is in whole tiles, held on Series S and on very wide outputs', () => {
  const qhd = { width: 2560, height: 1440 }
  assert.deepEqual(drawnSize(qhd, 2 / 3), { width: 1712, height: 960, held: false })
  assert.deepEqual(drawnSize(qhd, 0.75), { width: 1920, height: 1088, held: false })
  assert.deepEqual(drawnSize({ width: 1920, height: 1080 }, 1, { dlss: true }), { width: 1920, height: 1080, held: false })
  assert.deepEqual(drawnSize(qhd, 1, { dlss: true, seriesS: true }), { width: 2560, height: 1440, held: false })
  assert.deepEqual(drawnSize(qhd, 0.99, { dlss: true, seriesS: true }), { width: 1712, height: 960, held: true })
  assert.deepEqual(drawnSize(qhd, 1, { seriesS: true }), { width: 1712, height: 960, held: true })
  assert.equal(drawnSize({ width: 5120, height: 1440 }, 1, { dlss: true }).width, 4096)
})
