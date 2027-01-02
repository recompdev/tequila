import assert from 'node:assert/strict'
import fs from 'node:fs'
import test from 'node:test'
import { tabForKey } from '../src/tab-keys.js'

test('arrows go from tab to tab and around the ends', () => {
  for (const key of ['ArrowRight', 'ArrowDown']) assert.deepEqual([0, 1, 7].map(i => tabForKey(key, i, 8)), [1, 2, 0])
  for (const key of ['ArrowLeft', 'ArrowUp']) assert.deepEqual([0, 1, 7].map(i => tabForKey(key, i, 8)), [7, 0, 6])
  assert.deepEqual(['Home', 'End'].map(key => tabForKey(key, 3, 8)), [0, 7])
})

test('other keys, and a place that is no tab, are left alone', () => {
  for (const key of ['Enter', ' ', 'Tab', 'a']) assert.equal(tabForKey(key, 3, 8), -1)
  assert.equal(tabForKey('ArrowRight', -1, 8), -1)
  assert.equal(tabForKey('Home', 0, 0), -1)
})

test('the keys work on the top bar tabs', () => {
  const main = fs.readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8')
  const keys = /closest<HTMLElement>\(GLASS \? '\.([\w-]+) \[data-tab\]' : '\.([\w-]+)\[role="tablist"\] \[data-tab\]'\)/.exec(main)
  const [, asked, classic] = keys ?? []
  assert.ok(asked, 'the keys look for the tab they were pressed on')
  const bar = new RegExp(`<header class="${asked}"[^]*?</header>`).exec(main)?.[0]
  assert.match(bar ?? '', /role="tablist"/, 'the tab list matches the keyboard selector')
  assert.match(bar ?? '', /data-tab="Home"/)
  const list = /<nav class="([^"]*)" role="tablist"/.exec(main)?.[1].split(' ')
  assert.ok(list?.includes(classic), 'and in the Classic look')
})
