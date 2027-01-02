import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import { rebarNotice } from '../src/rebar-notice.js'

const said = (...cards) =>
  `The native version cannot start: ${cards
    .map(card => `${card} (LUID 000000000000e963) runs without Resizable BAR, and the Native version needs it. [The device reports no GPU_UPLOAD support.]`)
    .join('; ')}`
const last = card => rebarNotice(said(card)).steps.at(-1)

test('a player without Resizable BAR gets short steps and nothing technical', () => {
  const notice = rebarNotice(said('NVIDIA GeForce RTX 4060'))
  assert.equal(notice.title, 'Resizable BAR is off')
  assert.equal(notice.steps.length, 3)
  assert.match(notice.steps[1], /NVIDIA Control Panel/)
  assert.doesNotMatch(JSON.stringify(notice), /LUID|GPU_UPLOAD|RTX/)
})

test('the steps fit the card', () => {
  assert.match(last('NVIDIA GeForce RTX 3070'), /firmware/)
  assert.doesNotMatch(last('NVIDIA GeForce RTX 5080'), /firmware/)
  assert.match(rebarNotice(said('AMD Radeon RX 6700 XT')).steps[1], /Smart Access Memory/)
  assert.doesNotMatch(last('AMD Radeon RX 6700 XT'), /RX 5000/)
  assert.match(last('AMD Radeon RX 5700 XT'), /RX 5000/)
  assert.equal(rebarNotice(said('Intel(R) Arc(TM) A770 Graphics')).steps.length, 2)
})

test('a card that cannot have it is not sent to the BIOS', () => {
  for (const card of ['NVIDIA GeForce GTX 1660 SUPER', 'NVIDIA GeForce RTX 2070']) assert.deepEqual(rebarNotice(said(card)).steps, [])
  assert.equal(rebarNotice(said('NVIDIA GeForce RTX 2050')).steps.length, 3)
  assert.equal(rebarNotice(said('NVIDIA GeForce GTX 1060', 'NVIDIA GeForce RTX 4060')).steps.length, 3)
})

test('other reasons are shown as they are', () => {
  assert.equal(rebarNotice('The native version cannot start: unknown'), null)
  assert.equal(rebarNotice('The native version cannot start: X (LUID 00) makes no Direct3D 12 device'), null)
})

test('every language has the texts', () => {
  const source = fs.readFileSync(new URL('../src/rebar-notice.js', import.meta.url), 'utf8')
  const texts = [...source.matchAll(/'([A-Z][^'\n]+[^'\n])'/g)].map(found => found[1])
  assert.equal(texts.length, 10)
  const dir = new URL('../src/locales/tequila/', import.meta.url)
  const template = JSON.parse(fs.readFileSync(new URL('en.template.json', dir), 'utf8'))
  for (const text of texts) assert.ok(Object.hasOwn(template, text), text)
  const files = fs.readdirSync(dir).filter(name => name.endsWith('.ts'))
  assert.equal(files.length, 15)
  for (const name of files) {
    const table = fs.readFileSync(new URL(name, dir), 'utf8')
    for (const text of texts) assert.ok(table.includes(`\n  ${JSON.stringify(text)}: "`), `${name}: ${text}`)
  }
})
