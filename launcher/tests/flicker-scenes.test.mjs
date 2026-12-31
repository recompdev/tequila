import assert from 'node:assert/strict'
import fs from 'node:fs'
import test from 'node:test'

import { LENGTH_SCALES, minutes, presetOf, runnableScenes, scaledSeconds, SCENE_PRESETS, storedScale, storedScenes, toggledScenes } from '../src/flicker-scenes.js'

test('nothing stored is the daylight baseline, and an empty choice stays empty', () => {
  for (const value of [null, '', 'x', '{}', '[1]']) assert.deepEqual(storedScenes(value), ['day-baseline'], String(value))
  assert.deepEqual(storedScenes('[]'), [])
  assert.deepEqual(storedScenes('["rain-wet","rain-wet"]'), ['rain-wet'])
})

test('only scenes that are there and good are run', () => {
  const scenes = [{ id: 'a', error: null }, { id: 'custom:b.txt', error: 'bad' }, { id: 'c', error: null }]
  assert.deepEqual(runnableScenes(scenes, ['c', 'custom:b.txt', 'gone', 'a']), ['a', 'c'])
  assert.deepEqual(runnableScenes(scenes, ['gone']), [])
  assert.deepEqual(runnableScenes([], ['c']), ['c'])
})

test('presets are recognised and name built-in scene files', () => {
  assert.deepEqual(SCENE_PRESETS.map(p => p.scenes.length), [1, 1, 5, 3, 10])
  for (const preset of SCENE_PRESETS) assert.equal(presetOf([...preset.scenes].reverse()), preset.id)
  assert.equal(presetOf(['rain-wet']), null)
  assert.equal(presetOf([]), null)
  for (const id of SCENE_PRESETS.at(-1).scenes.slice(1)) {
    assert.ok(fs.existsSync(new URL(`../../native/docs/scenes/suite/${id}.txt`, import.meta.url)), id)
  }
})

test('the length is one of the list, and scales the measured part only', () => {
  assert.deepEqual(LENGTH_SCALES, [0.5, 1, 2, 3, 4])
  for (const value of [null, '', 'x', '0', '1.5', '5', '-2']) assert.equal(storedScale(value), 1, String(value))
  for (const scale of LENGTH_SCALES) assert.equal(storedScale(String(scale)), scale)
  const scene = { seconds: 100, measured: 40 }
  assert.deepEqual(LENGTH_SCALES.map(scale => scaledSeconds(scene, scale)), [80, 100, 140, 180, 220])
})

test('a scene is added or taken once, and minutes are whole', () => {
  assert.deepEqual(toggledScenes(['a'], 'b', true), ['a', 'b'])
  assert.deepEqual(toggledScenes(['a', 'b'], 'a', false), ['b'])
  assert.deepEqual(toggledScenes(['a'], 'a', true), ['a'])
  assert.equal(minutes(5), 1)
  assert.equal(minutes(150), 3)
})
