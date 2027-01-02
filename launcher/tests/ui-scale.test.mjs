import assert from 'node:assert/strict'
import { test } from 'node:test'
import { UI_SCALE_CHOICES, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN, uiScaleOf } from '../src/ui-scale.js'

test('the launcher is at 100 % until a size is picked', () => {
  assert.equal(UI_SCALE_DEFAULT, '1')
  for (const saved of [null, undefined, '', '2', 'big']) assert.equal(uiScaleOf(saved), '1')
})

test('a picked size stays, Auto too', () => {
  for (const [value] of UI_SCALE_CHOICES) assert.equal(uiScaleOf(value), value)
  for (const value of ['auto', String(UI_SCALE_MIN), '0.9', '1.15', '1.23', String(UI_SCALE_MAX)]) assert.equal(uiScaleOf(value), value)
  for (const value of ['0.7', '1.6']) assert.equal(uiScaleOf(value), UI_SCALE_DEFAULT)
})
