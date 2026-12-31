import test from 'node:test'
import assert from 'node:assert/strict'
import { watchIme } from '../src/ime.js'

/** A page with one field; events reach the page's own listener after the watcher's. */
function page() {
  const root = new EventTarget()
  const field = { value: '', isConnected: true, dispatchEvent: event => send(event.type) }
  const ime = watchIme(root)
  const heard = []
  root.addEventListener('input', () => heard.push(field.value))
  function send(type) {
    const event = new Event(type)
    Object.defineProperty(event, 'target', { value: field })
    root.dispatchEvent(event)
  }
  const type = text => { field.value = text; send('input') }
  return { ime, field, heard, send, type }
}

test('plain typing is heard at once and draws at once', () => {
  const { ime, heard, type } = page()
  type('r')
  type('re')
  let drawn = 0
  ime.whenIdle(() => drawn++)
  assert.deepEqual([heard, drawn], [['r', 're'], 1])
})

test('a composed word is heard once, and the page is drawn behind it', () => {
  const { ime, heard, send, type } = page()
  let drawn = 0
  send('compositionstart')
  type('z')
  type('zai')
  ime.whenIdle(() => drawn++)
  ime.whenIdle(() => drawn++)
  assert.deepEqual([heard, drawn, ime.composing()], [[], 0, true])
  type('载具')
  send('compositionend')
  assert.deepEqual([heard, drawn, ime.composing()], [['载具'], 1, false])
})

test('a field that is gone holds nothing up', () => {
  const { ime, field, send } = page()
  let drawn = 0
  send('compositionstart')
  field.isConnected = false
  ime.whenIdle(() => drawn++)
  assert.equal(drawn, 1)
})
