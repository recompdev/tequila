import assert from 'node:assert/strict'
import { test } from 'node:test'
import { modelChange, modelNow } from '../src/model-choice.js'

const inFile = ['default', 'k', 'j', 'm', 'l']

test('the launcher option goes before settings.ini, as at the start', () => {
  assert.deepEqual(modelNow({ option: 'K', setting: 'm' }), { value: 'k', from: 'option' })
  assert.deepEqual(modelNow({ option: 'default', setting: 'm' }), { value: 'm', from: 'setting' })
})

test('the row shows what was chosen in it, on either engine and from any state', () => {
  for (const native of [true, false]) {
    for (const option of ['default', 'K', 'O']) {
      for (const setting of inFile) {
        for (const value of ['default', 'k', 'l', 'o', 'a']) {
          const change = modelChange(value, { native, inFile })
          assert.equal(modelNow({ native, option: change.option, setting: change.setting ?? setting }).value, value, `${native} ${option} ${setting} ${value}`)
        }
      }
    }
  }
})

test('settings.ini holds what it can, so that F10 stays free', () => {
  assert.deepEqual(modelChange('m', { inFile }), { option: 'default', setting: 'm' })
  assert.deepEqual(modelChange('o', { inFile }), { option: 'O' })
})
