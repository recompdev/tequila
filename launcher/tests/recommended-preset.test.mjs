import assert from 'node:assert/strict'
import { test } from 'node:test'
import { allowsNative, isUpscalerActive, parseResolution, recommendedPresetFor, upscalerModeChoices } from '../src/preset.js'

const GiB = 2 ** 30

test('parseResolution handles valid and edge cases', () => {
  assert.deepEqual(parseResolution('1280x720'), { width: 1280, height: 720 })
  assert.deepEqual(parseResolution('1920x1080'), { width: 1920, height: 1080 })
  assert.deepEqual(parseResolution('2560×1080'), { width: 2560, height: 1080 })
  assert.deepEqual(parseResolution('2560×1440'), { width: 2560, height: 1440 })
  assert.deepEqual(parseResolution('3840X2160'), { width: 3840, height: 2160 })
  assert.deepEqual(parseResolution(' 1920 x 1080 '), { width: 1920, height: 1080 })
  for (const bad of [
    'default',
    'auto',
    'Auto',
    '',
    '   ',
    '0x1080',
    '1920x0',
    '0x0',
    '-1920x1080',
    '1920x-1080',
    '1920',
    '1920x1080x60',
    'bad',
  ]) {
    assert.equal(parseResolution(bad), null, `input=${JSON.stringify(bad)}`)
  }
})

test('Native is offered where the game draws it', () => {
  for (const size of ['default', '1280x720', '1920x1080', '2560x1440']) {
    assert.ok(allowsNative('series-s', size, 'dlss', true), size)
    assert.ok(allowsNative('series-s', size, 'default', true), size)
    assert.ok(!allowsNative('series-s', size, 'default', false), size)
    for (const other of ['fsr', 'xess', 'off']) assert.ok(!allowsNative('series-s', size, other, true), `${size} ${other}`)
  }
  for (const size of ['3440x1440', '3840x2160']) assert.ok(!allowsNative('series-s', size, 'dlss', true), size)
  assert.ok(!allowsNative('series-s', 'default', 'dlss', true, true))
  assert.ok(allowsNative('series-x', '3840x2160', 'fsr', false))
})

test('a saved upscaler mode is always among the choices', () => {
  const all = ['native', 'ultra quality', 'quality', 'balanced', 'performance', 'ultra performance']
  for (const native of [true, false]) {
    for (const saved of all) assert.ok(upscalerModeChoices(all, saved, native).includes(saved), `${saved} ${native}`)
  }
  assert.deepEqual(upscalerModeChoices(all, 'quality', true), all)
  assert.deepEqual(upscalerModeChoices(all, 'quality', false), all.slice(1))
})

test('isUpscalerActive normalizes case, whitespace, and native mode', () => {
  for (const active of ['dlss', 'DLSS', ' dlss ', 'fsr', ' FSR ', 'xess', 'XeSS', 'dittosr', 'DittoSR', 'auto', 'AUTO', 'default', 'Default']) {
    assert.equal(isUpscalerActive(active), true, `expected active for ${active}`)
    assert.equal(isUpscalerActive(active, 'quality'), true, `expected active for ${active} quality`)
    assert.equal(isUpscalerActive(active, 'native'), false, `expected inactive for ${active} native`)
    assert.equal(isUpscalerActive(active, ' Native '), false, `expected inactive for ${active} Native`)
  }
  for (const inactive of ['off', 'OFF', ' off ', '', '   ', 'none', 'taa', 'unknown']) {
    assert.equal(isUpscalerActive(inactive), false, `expected inactive for ${inactive}`)
    assert.equal(isUpscalerActive(inactive, 'quality'), false, `expected inactive for ${inactive} quality`)
  }
})

test('recommendedPresetFor handles non-positive, NaN, and missing VRAM', () => {
  for (const vramBytes of [0, -1 * GiB, Number.NaN, Number.NEGATIVE_INFINITY, undefined]) {
    assert.equal(recommendedPresetFor(vramBytes, '2560x1440', 'off'), null)
    assert.equal(recommendedPresetFor(vramBytes, 'default', 'dlss'), null)
  }
})

test('recommendedPresetFor always warns below 7 GB', () => {
  for (const gb of [0.1, 4, 6, 6.99]) {
    assert.deepEqual(recommendedPresetFor(gb * GiB, '1280x720', 'dlss', 'quality'), { console: 'series-s', texture: '2 levels down' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '1920x1080', 'dlss', 'quality'), { console: 'series-s', texture: '2 levels down' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1440', 'off'), { console: 'series-s', texture: '2 levels down' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, 'default', 'auto'), { console: 'series-s', texture: '2 levels down' })
  }
})

test('recommendedPresetFor handles 7..11 GB by pixels, upscaler, and native AA', () => {
  for (const gb of [7, 8, 10, 10.99]) {
    // Light resolutions (<= 1920x1080 pixels) or active downscaling upscaler: no warning.
    assert.equal(recommendedPresetFor(gb * GiB, '1280x720', 'off'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '1920x1080', 'off'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1440', 'dlss', 'quality'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1440', ' FSR '), null)
    assert.equal(recommendedPresetFor(gb * GiB, '3840x2160', 'XeSS', 'balanced'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1440', 'dittosr', 'quality'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1440', 'auto'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1440', 'default'), null)
    assert.equal(recommendedPresetFor(gb * GiB, '2560x1080', 'dlss', 'quality'), null)
    assert.equal(recommendedPresetFor(gb * GiB, 'default', 'dlss'), null)

    // Heavy resolutions (> 1920x1080 pixels, including ultrawide), native AA, or unknown resolution without upscaler: warn.
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1080', 'off'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '3440x1080', 'off'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1440', 'off'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '3840x2160', 'off'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1440', 'dlss', 'native'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1440', 'fsr', ' Native '), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, 'default', 'off'), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, 'default', ''), { console: 'series-s', texture: 'default' })
    assert.deepEqual(recommendedPresetFor(gb * GiB, '2560x1440', 'unknown'), { console: 'series-s', texture: 'default' })
  }
})

test('recommendedPresetFor has no restriction at or above 11 GB', () => {
  for (const gb of [11, 12, 16, 24, Number.POSITIVE_INFINITY]) {
    assert.equal(recommendedPresetFor(gb * GiB, '3840x2160', 'off'), null)
    assert.equal(recommendedPresetFor(gb * GiB, 'default', 'off'), null)
  }
})

test('Series S offers FSR Native AA only on supported Native outputs', () => {
  for (const size of ['1920x1080', '2560x1440']) {
    assert.ok(allowsNative('series-s', size, 'fsr', false, false, true))
    assert.ok(allowsNative('series-s', size, 'default', false, false, true, true))
    assert.ok(!allowsNative('series-s', size, 'fsr', false))
  }
  assert.ok(!allowsNative('series-s', '3840x2160', 'fsr', false, false, true))
})
