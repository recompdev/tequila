import assert from 'node:assert/strict'
import { test } from 'node:test'
import { agreeMultiplier, optiscalerFollows } from '../src/optiscaler-multiplier.js'

/** The launcher over several changes: Frame Generation in settings.ini, OptiScaler's multiplier and what is kept beside them. */
function launcher(chosen, multiplier, agreed = '') {
  const state = { active: true, chosen, multiplier, agreed }
  return (change = {}) => {
    Object.assign(state, change)
    const next = agreeMultiplier(state)
    Object.assign(state, { chosen: next.value, multiplier: next.multiplier, agreed: next.agreed })
    return [state.chosen, state.multiplier]
  }
}

test('3x chosen before OptiScaler is turned on is not left at its default of 2', () => {
  for (const times of [2, 3, 4]) {
    const step = launcher(`${times}x`, 2)
    assert.deepEqual(step({ active: false }), [`${times}x`, 2], 'nothing changes while it is off')
    assert.deepEqual(step({ active: true }), [`${times}x`, times])
  }
})

test('either choice moves the other one, up and down, without the mode being turned off and on', () => {
  const step = launcher('2x', 2)
  step()
  for (const times of [3, 4, 2, 3]) assert.deepEqual(step({ chosen: `${times}x` }), [`${times}x`, times])
  for (const times of [4, 2, 3]) assert.deepEqual(step({ multiplier: times }), [`${times}x`, times])
})

test('5x and 6x are above what Frame Generation has, and stay', () => {
  const step = launcher('2x', 2)
  step()
  assert.deepEqual(step({ multiplier: 6 }), ['4x', 6])
  assert.deepEqual(step(), ['4x', 6], 'the next start changes nothing')
  assert.deepEqual(step({ multiplier: 5 }), ['4x', 5])
  assert.deepEqual(step({ chosen: '3x' }), ['3x', 3])
})

test('settings from before keep the higher number, and one lowered in the game later stays low', () => {
  assert.deepEqual(launcher('3x', 2)(), ['3x', 3])
  assert.deepEqual(launcher('2x', 5)(), ['4x', 5])
  const step = launcher('4x', 4)
  step()
  assert.deepEqual(step({ chosen: '2x' }), ['2x', 2])
})

test('Off and Auto are left alone', () => {
  for (const chosen of ['off', 'default']) assert.deepEqual(launcher(chosen, 4, '3x')(), [chosen, 4])
})

test('only with DLSS frames on a GeForce card', () => {
  const on = { optiscalerXefg: true, dlssInt8: 'off' }
  assert.equal(optiscalerFollows(on, 'default', true), true)
  assert.equal(optiscalerFollows(on, 'dlss', true), true)
  assert.equal(optiscalerFollows(on, 'dlss', false), false)
  for (const other of ['fsr', 'xess', 'anr']) assert.equal(optiscalerFollows(on, other, true), false)
  assert.equal(optiscalerFollows({ ...on, optiscalerXefg: false }, 'dlss', true), false)
  assert.equal(optiscalerFollows({ ...on, dlssInt8: 'm-int8' }, 'dlss', true), false)
})
