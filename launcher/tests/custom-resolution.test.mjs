import assert from 'node:assert/strict'
import test from 'node:test'
import { CUSTOM_RES_BOUNDS, parseCustomResolution } from '../src/custom-resolution.js'

test('parseCustomResolution accepts trimmed even resolutions within 640..=7680 x 360..=4320', () => {
  assert.deepEqual(parseCustomResolution('640', '360'), { value: '640x360' })
  assert.deepEqual(parseCustomResolution('7680', '4320'), { value: '7680x4320' })
  assert.deepEqual(parseCustomResolution('  2560 ', '\t1080\n'), { value: '2560x1080' })
  assert.deepEqual(parseCustomResolution('01920', '01080'), { value: '1920x1080' })
  assert.deepEqual(parseCustomResolution('3840', '1600'), { value: '3840x1600' })
  assert.equal(CUSTOM_RES_BOUNDS.minWidth, 640)
  assert.equal(CUSTOM_RES_BOUNDS.maxWidth, 7680)
  assert.equal(CUSTOM_RES_BOUNDS.minHeight, 360)
  assert.equal(CUSTOM_RES_BOUNDS.maxHeight, 4320)
})

test('parseCustomResolution rejects empty, non-integer, out-of-bounds, and odd dimensions with clear errors', () => {
  for (const [w, h] of [
    ['', ''],
    ['1920', ''],
    ['', '1080'],
    ['   ', '1080'],
    ['1920.5', '1080'],
    ['-1920', '1080'],
    ['1920px', '1080'],
    ['1e3', '720'],
  ]) {
    assert.deepEqual(parseCustomResolution(w, h), { error: 'Enter whole numbers for width and height.' }, `${w}x${h}`)
  }

  for (const [w, h] of [
    ['638', '360'],
    ['640', '358'],
    ['7682', '4320'],
    ['7680', '4322'],
    ['0', '0'],
    ['9999999999999999999999', '1080'],
  ]) {
    assert.deepEqual(
      parseCustomResolution(w, h),
      { error: 'Width must be 640–7680 and height 360–4320.' },
      `${w}x${h}`,
    )
  }

  for (const [w, h] of [
    ['1921', '1080'],
    ['1920', '1081'],
    ['2561', '1441'],
  ]) {
    assert.deepEqual(
      parseCustomResolution(w, h),
      { error: 'Width and height must both be even numbers.' },
      `${w}x${h}`,
    )
  }
})
