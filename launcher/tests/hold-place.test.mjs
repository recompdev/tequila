import assert from 'node:assert/strict'
import { test } from 'node:test'
import { nameOf, scrollFor } from '../src/hold-place.js'

const same = text => text

test('a control is found again by its id, else by all of its data', () => {
  assert.equal(nameOf({ id: 'a', dataset: { segKey: 'x' }, localName: 'button' }, same), '#a')
  assert.equal(nameOf({ id: '', dataset: { segKey: 'hdr', segValue: 'on' }, localName: 'button' }, same), 'button[data-seg-key="hdr"][data-seg-value="on"]')
  assert.equal(nameOf({ id: '', dataset: {}, localName: 'summary', parentElement: { dataset: { fold: 'x-0' } } }, same), 'details[data-fold="x-0"] > summary')
  assert.equal(nameOf({ id: '', dataset: {}, localName: 'button' }, same), '')
})

test('rows that come or go above it do not move it', () => {
  assert.deepEqual(scrollFor({ before: 300, after: 407, scroll: 100, most: 900 }), { scroll: 207, room: 0 })
  assert.deepEqual(scrollFor({ before: 300, after: 250, scroll: 100, most: 900 }), { scroll: 50, room: 0 })
})

test('at the end of a page that got shorter there is room made, and never a place above its top', () => {
  assert.deepEqual(scrollFor({ before: 300, after: 300, scroll: 500, most: 393 }), { scroll: 500, room: 107 })
  assert.deepEqual(scrollFor({ before: 300, after: 200, scroll: 20, most: 393 }), { scroll: 0, room: 0 })
})
