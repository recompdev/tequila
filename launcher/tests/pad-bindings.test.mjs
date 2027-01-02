import assert from 'node:assert/strict'
import test from 'node:test'
import { GAME_BUTTONS, lostButtons, moreActions } from '../src/pad-bindings.js'

test('a button of the game that nothing gives any more is told', () => {
  assert.deepEqual(lostButtons({}), [])
  assert.deepEqual(lostButtons({ a: 'pad:b' }), ['a'])
  assert.deepEqual(lostButtons({ a: 'pad:b', b: 'pad:a' }), [])
  assert.deepEqual(lostButtons({ a: 'none', paddle_l1: 'pad:a' }), [])
  // A paddle was never the game's.
  assert.deepEqual(lostButtons({ paddle_l1: 'menu', guide: 'none' }), [])
  assert.deepEqual(lostButtons({ lt: 'pad:rt', view: 'stats_panel' }), ['lt', 'view'])
})

test('a button is offered what it can be, and what it is', () => {
  assert.deepEqual(moreActions('a', undefined, []), GAME_BUTTONS.slice(1).map(name => `pad:${name}`))
  assert.deepEqual(moreActions('guide', 'menu', [1, 3]).slice(0, 3), ['macro_1', 'macro_3', 'pad:a'])
  assert.deepEqual(moreActions('guide', 'macro_2', [1]).slice(0, 3), ['macro_2', 'macro_1', 'pad:a'])
  assert.deepEqual(moreActions('guide', 'macro_1', [1]).slice(0, 2), ['macro_1', 'pad:a'])
  assert.equal(moreActions('guide', 'trainer:heal', [])[0], 'trainer:heal')
  // Written by hand: a button that is itself. It is shown as it is.
  assert.ok(moreActions('a', 'pad:a', []).includes('pad:a'))
})
