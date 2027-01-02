import assert from 'node:assert/strict'
import { test } from 'node:test'
import { anrBlock, anrWanted, anrWithoutOptiscaler, clampMultiplier, runtimeNotes, settingCoupling } from '../src/anr.js'
import { agreeMultiplier, optiscalerFollows } from '../src/optiscaler-multiplier.js'
import { isUpscalerActive } from '../src/preset.js'
import { maxRtLoss } from '../src/max-rt.js'
import { settleMultiplier, xemfgActive } from '../src/xemfg-multiplier.js'

test('ANR is blocked while its files are missing', () => {
  assert.equal(anrBlock('Missing'), 'Get ANR in Runtimes first.')
  for (const status of ['Verified', 'Installed', undefined]) assert.equal(anrBlock(status), '')
})

test('the library is wanted by the upscaler or by frames that are generated', () => {
  assert.equal(anrWanted('anr', 'default', 'default'), true)
  assert.equal(anrWanted('dlss', 'anr', '6x'), true)
  assert.equal(anrWanted('dlss', 'anr', 'off'), false)
})

test('5x and 6x come down when the generator changes', () => {
  for (const times of ['5x', '6x']) {
    assert.equal(clampMultiplier(times, 'anr', false), times)
    for (const generator of ['dlss', 'default']) assert.equal(clampMultiplier(times, generator, false), '4x')
    assert.equal(clampMultiplier(times, 'xess', true), '4x')
    assert.equal(clampMultiplier(times, 'xess', false), '2x')
    assert.equal(clampMultiplier(times, 'fsr', false), '2x')
  }
  assert.equal(clampMultiplier('3x', 'fsr', false), '2x')
  assert.equal(clampMultiplier('3x', 'dlss', false), '3x')
  for (const other of ['default', 'off', '2x']) assert.equal(clampMultiplier(other, 'fsr', false), other)
})

/** What follows when `key` becomes `next` over the settings `saved`. */
const follows = (key, next, saved = {}, card = {}) =>
  settingCoupling(key, next, name => saved[name] ?? 'default', { nvidia: true, intel: false, ...card })
const amd = { nvidia: false }
const maxRtOn = { beer_rr: 'on', ray_reconstruction: 'on' }

test('Max Ray Tracing keeps ANR, on any card', () => {
  for (const card of [{}, amd]) {
    assert.deepEqual(follows('beer_rr', 'on', { upscaler: 'anr' }, card), { ray_reconstruction: 'on' })
    assert.deepEqual(follows('beer_rr', 'on', { upscaler: 'anr', ray_reconstruction: 'force on' }, card), {})
    assert.deepEqual(follows('upscaler', 'anr', { ...maxRtOn, upscaler: 'dlss' }, card), {})
    assert.deepEqual(follows('ray_reconstruction', 'off', { ...maxRtOn, upscaler: 'anr' }, card), { beer_rr: 'off' })
  }
})

test('leaving ANR switches Max Ray Tracing off only where there is no other Ray Reconstruction', () => {
  const saved = { ...maxRtOn, upscaler: 'anr' }
  for (const next of ['dlss', 'default', 'fsr', 'xess', 'off']) {
    assert.deepEqual(follows('upscaler', next, saved, amd), { beer_rr: 'off' }, next)
  }
  for (const next of ['dlss', 'default']) assert.deepEqual(follows('upscaler', next, saved), {}, next)
  assert.deepEqual(follows('upscaler', 'fsr', saved), { beer_rr: 'off' })
})

test('without ANR the rules are as before', () => {
  assert.deepEqual(follows('beer_rr', 'on', { upscaler: 'fsr' }), { upscaler: 'dlss', ray_reconstruction: 'on' })
  assert.deepEqual(follows('upscaler', 'fsr', maxRtOn), { beer_rr: 'off' })
  assert.deepEqual(follows('path_tracing', 'lite', { upscaler: 'xess' }),
    { standalone_rtao: 'off', upscaler: 'dlss', ray_reconstruction: 'on' })
  assert.deepEqual(follows('standalone_rtao', 'on', { path_tracing: 'full' }), { path_tracing: 'off' })
  assert.deepEqual(follows('frame_generator', 'fsr', { frame_generation: '4x' }), { frame_generation: '2x' })
  assert.deepEqual(follows('frame_generator', 'dlss', { frame_generation: '6x', frame_generator: 'anr' }), { frame_generation: '4x' })
  assert.deepEqual(follows('frame_generator', 'anr', { frame_generation: '4x' }), {})
})

test('Path Tracing goes off with ANR', () => {
  assert.deepEqual(follows('upscaler', 'anr', { ...maxRtOn, path_tracing: 'full', upscaler: 'dlss' }), { path_tracing: 'off' })
})

test('VIPT takes DLSS and its Ray Reconstruction, and goes off with ANR', () => {
  assert.deepEqual(follows('vipt', 'on', { upscaler: 'anr', path_tracing: 'lite' }),
    { path_tracing: 'off', upscaler: 'dlss', ray_reconstruction: 'on' })
  for (const next of ['anr', 'fsr', 'xess', 'off']) {
    assert.equal(follows('upscaler', next, { vipt: 'on', ray_reconstruction: 'on', upscaler: 'dlss' }).vipt, 'off', next)
  }
  assert.deepEqual(follows('ray_reconstruction', 'off', { vipt: 'on', ray_reconstruction: 'on' }), { vipt: 'off' })
  assert.deepEqual(follows('upscaler', 'dlss', { vipt: 'on', ray_reconstruction: 'on' }), {})
})

test('the other rules know ANR', () => {
  const xemfg = { xemfgStandalone: true, useMfgUnlocker: true, optiscalerXefg: false, dlssInt8: 'off' }
  assert.equal(xemfgActive(xemfg, '2x', 'anr'), false)
  assert.equal(xemfgActive(xemfg, 'off', 'anr'), true)
  assert.deepEqual(settleMultiplier({ active: true, chosen: '6x', kept: '', offered: true }), { value: '2x', kept: '6x', change: 'held' })
  assert.equal(isUpscalerActive('anr', 'quality'), true)
  // The engine's limit for cards with little memory holds for ANR too.
  assert.equal(maxRtLoss({ maxRt: 'on', rayReconstruction: 'on', upscaler: 'anr', frameGeneration: 'off', budgetBytes: 2 ** 32 }), 'off')
})

test('5x and 6x stay with ANR while OptiScaler is on, and its own multiplier too', () => {
  const active = optiscalerFollows({ optiscalerXefg: true, dlssInt8: 'off' }, 'anr', true)
  for (const chosen of ['5x', '6x']) {
    assert.deepEqual(agreeMultiplier({ active, chosen, multiplier: 2, agreed: '2x' }), { value: chosen, multiplier: 2, agreed: '2x' })
  }
})

test('OptiScaler is left out where ANR gives it nothing', () => {
  const why = change => anrWithoutOptiscaler({
    nvidia: true, upscaler: 'dlss', generator: 'dlss', frameGeneration: '2x', ...change,
  })
  for (const nvidia of [true, false]) assert.match(why({ nvidia, generator: 'anr', frameGeneration: '6x' }), /ANR Frame Generation/)
  for (const frameGeneration of ['off', 'default']) assert.equal(why({ generator: 'anr', frameGeneration }), '')
  // On a GeForce card it takes DLSS's frames, whoever upscales. On others it takes the upscaler's input.
  assert.equal(why({ upscaler: 'anr' }), '')
  assert.match(why({ upscaler: 'anr', nvidia: false, frameGeneration: 'off' }), /FSR or XeSS/)
  // And on a GeForce too, if that is the input chosen. The way out is another input.
  assert.match(why({ upscaler: 'anr', input: 'upscaler', frameGeneration: 'off' }), /FG Input/)
  for (const input of ['nvngx', 'streamline']) assert.equal(why({ upscaler: 'anr', input }), '')
  assert.equal(why({ upscaler: 'dlss', input: 'upscaler' }), '')
  for (const upscaler of ['fsr', 'xess', 'default']) assert.equal(why({ upscaler, nvidia: false }), '')
})

test('a long list of files does not fill the row', () => {
  const names = ['a', 'b', 'c', 'd', 'e', 'f']
  const pkg = { by_hand: true, files: 6, missing: names, mismatched: [] }
  assert.deepEqual(runtimeNotes(pkg), { version: '', missing: '', mismatched: '' })
  assert.equal(runtimeNotes({ ...pkg, files: 7 }).missing, 'Missing: a, b, c and 3 more')
  assert.equal(runtimeNotes({ ...pkg, missing: ['a'] }).missing, 'Missing: a')
  const other = runtimeNotes({ ...pkg, missing: [], mismatched: names })
  assert.equal(other.version, 'Another version of ANR. Only 0.2.0 was tested.')
  assert.equal(other.mismatched, 'SHA-256 differs: a, b, c and 3 more')
  // Every other package lists all, as before.
  assert.equal(runtimeNotes({ ...pkg, by_hand: false }).missing, 'Missing: a, b, c, d, e, f')
  assert.equal(runtimeNotes({ ...pkg, by_hand: false }).version, '')
})

test('DLSS keeps 5x and 6x where it makes as many, the others never', () => {
  for (const times of ['5x', '6x']) {
    for (const generator of ['dlss', 'default']) {
      assert.equal(clampMultiplier(times, generator, false, 6), times)
      assert.equal(clampMultiplier(times, generator, false, 2), '4x')
    }
    assert.equal(clampMultiplier(times, 'xess', true, 6), '4x')
    assert.equal(clampMultiplier(times, 'fsr', false, 6), '2x')
    assert.deepEqual(follows('frame_generator', 'dlss', { frame_generation: times }, { dlss: 6 }), {})
    assert.deepEqual(follows('frame_generator', 'dlss', { frame_generation: times }), { frame_generation: '4x' })
  }
})
