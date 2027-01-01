import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import {
  MAX_BLOCKS,
  MAX_INLINE_RUNS,
  MAX_NOTES_CHARS,
  hasReleaseNotes,
  parseInline,
  parseReleaseNotes,
  safeReleaseUrl,
} from '../src/release-notes.js'

const CHANGELOG = readFileSync(new URL('../../CHANGELOG.md', import.meta.url), 'utf8')

function changelogSection(version) {
  const start = CHANGELOG.indexOf(`## ${version}`)
  assert.ok(start >= 0, `expected ${version} in CHANGELOG.md`)
  const next = CHANGELOG.indexOf('\n## v', start + 4)
  return (next === -1 ? CHANGELOG.slice(start) : CHANGELOG.slice(start, next)).trim()
}

test('hasReleaseNotes accepts non-empty GitHub notes and rejects empty, non-string, or Local builds', () => {
  assert.equal(hasReleaseNotes(null), false)
  assert.equal(hasReleaseNotes(undefined), false)
  assert.equal(hasReleaseNotes({ notes: 42, source: 'GitHub' }), false)
  assert.equal(hasReleaseNotes({ notes: '', source: 'GitHub' }), false)
  assert.equal(hasReleaseNotes({ notes: '   \r\n\t  ', source: 'GitHub' }), false)
  assert.equal(hasReleaseNotes({ notes: 'Standalone build', source: 'Local' }), false)
  assert.equal(hasReleaseNotes({ notes: '## v0.8.1\n- Fix', source: 'GitHub' }), true)
  assert.equal(hasReleaseNotes({ notes: '## v0.8.1' }), true)
})

test('safeReleaseUrl validates schemes and rejects unsafe, bidi, control, and non-canonical URLs', () => {
  assert.equal(
    safeReleaseUrl('https://github.com/recompdev/tequila/releases/tag/v0.8.1'),
    'https://github.com/recompdev/tequila/releases/tag/v0.8.1',
  )
  assert.equal(safeReleaseUrl('http://example.com/notes'), null)
  assert.equal(safeReleaseUrl('http://example.com/notes', true), 'http://example.com/notes')
  for (const bad of [
    null,
    undefined,
    123,
    '',
    'javascript:alert(1)',
    'data:text/html,<script>alert(1)</script>',
    'file:///C:/Windows/System32',
    'https:evil.com',
    'https:\\\\evil.com',
    'https:///example.com',
    'https:///@example.com',
    'https://\\example.com',
    'https://@evil.com',
    'https://user:pass@github.com/recompdev/tequila',
    'https://github.com/recompdev/tequila\nEvil',
    'https://github.com/recompdev/tequila <script>',
    'https://example.com/\u202egnp',
    'https://example.com/\u200bx',
    'https://example.com/\u0085x',
  ]) {
    assert.equal(safeReleaseUrl(bad, true), null, `expected rejection for ${String(bad)}`)
  }
})

test('parseReleaseNotes parses the full v0.8.1 and v0.8.0 CHANGELOG sections cleanly', () => {
  for (const version of ['v0.8.1', 'v0.8.0']) {
    const { blocks, truncated } = parseReleaseNotes(changelogSection(version))
    assert.equal(truncated, false, `${version} should not truncate`)
    assert.ok(blocks.length >= 5, `${version} should produce multiple blocks`)
    assert.equal(blocks[0].type, 'heading')
    assert.equal(blocks[0].level, 3)

    // No non-code run should leak literal backticks (catches **`--play`** in v0.8.0).
    for (const block of blocks) {
      const lists = block.type === 'list' ? block.items : block.runs ? [block.runs] : []
      for (const runs of lists) {
        for (const run of runs) {
          if (run.type !== 'code') {
            assert.equal(run.text.includes('`'), false, `raw backtick in ${version}: ${run.text}`)
          }
        }
      }
    }
  }
})

test('parseInline handles code inside bold, snake_case, raw HTML, balanced parens, and unclosed links', () => {
  assert.deepEqual(parseInline('- **`--play`** and **foo `bar` baz**'), [
    { type: 'text', text: '- ' },
    { type: 'code', text: '--play' },
    { type: 'text', text: ' and ' },
    { type: 'strong', text: 'foo ' },
    { type: 'code', text: 'bar' },
    { type: 'strong', text: ' baz' },
  ])
  assert.equal(parseInline('**A``B**').map(r => r.text).join(''), 'A``B')

  assert.deepEqual(parseInline('Keep render_pack and LARP_RT_FAR_OBJECTS plus *italic* intact.'), [
    { type: 'text', text: 'Keep render_pack and LARP_RT_FAR_OBJECTS plus ' },
    { type: 'em', text: 'italic' },
    { type: 'text', text: ' intact.' },
  ])

  const html = '<script>alert(1)</script><img src=x onerror=alert(1)>'
  assert.deepEqual(parseInline(html), [{ type: 'text', text: html }])

  assert.deepEqual(
    parseInline(
      'See [Shader](https://en.wikipedia.org/wiki/Shader_(computing)), [Attr](ATTRIBUTION.md), [Bad](javascript:alert(1)), ![Img](https://evil.example/a.png).',
    ),
    [
      { type: 'text', text: 'See ' },
      { type: 'link', text: 'Shader', url: 'https://en.wikipedia.org/wiki/Shader_(computing)' },
      { type: 'text', text: ', Attr, Bad, Img.' },
    ],
  )

  // An unclosed link or stray image bracket must not disable or swallow a following valid link.
  assert.deepEqual(parseInline('[bad](https://x.y and [ok](https://ok.com/a)'), [
    { type: 'text', text: '[bad](https://x.y and ' },
    { type: 'link', text: 'ok', url: 'https://ok.com/a' },
  ])
  assert.deepEqual(parseInline('![note] and [ok](https://ok.com/b)'), [
    { type: 'text', text: '![note] and ' },
    { type: 'link', text: 'ok', url: 'https://ok.com/b' },
  ])
  assert.deepEqual(parseInline('[deep]((((((((( and [ok](https://ok.com/c)'), [
    { type: 'text', text: '[deep]((((((((( and ' },
    { type: 'link', text: 'ok', url: 'https://ok.com/c' },
  ])
})

test('parseReleaseNotes normalizes CRLF, handles blocks, unclosed fences, inline triple backticks, and non-strings', () => {
  assert.deepEqual(parseReleaseNotes(null), { blocks: [], truncated: false })

  const md = [
    'Lead line one',
    'lead line two.',
    '',
    '---',
    '',
    '1. First step',
    '2. Second step',
    '',
    '```x``` inline stays paragraph',
    '',
    '````js',
    'const x = `ok`',
    '````',
    '',
    '| GPU | FPS |',
    '| --- | --- |',
    '| RTX 4080 | 42 |',
    '',
    '```',
    'unclosed fence line',
  ].join('\r\n')

  const { blocks } = parseReleaseNotes(md)
  assert.deepEqual(
    blocks.map(b => b.type),
    ['paragraph', 'hr', 'list', 'paragraph', 'code', 'code', 'code'],
  )
  assert.deepEqual(blocks[0].runs, [{ type: 'text', text: 'Lead line one lead line two.' }])
  assert.equal(blocks[2].ordered, true)
  assert.equal(blocks[2].items.length, 2)
  assert.equal(blocks[4].text, 'const x = `ok`')
  assert.equal(blocks[5].text, '| GPU | FPS |\n| --- | --- |\n| RTX 4080 | 42 |')
  assert.equal(blocks[6].text, 'unclosed fence line')
})

test('a closing fence can contain more backticks but cannot have trailing text', () => {
  const markdown = ['````md', '```', '````example', '`````` ', 'After the example'].join('\n')
  assert.deepEqual(parseReleaseNotes(markdown).blocks, [
    { type: 'code', text: '```\n````example' },
    { type: 'paragraph', runs: [{ type: 'text', text: 'After the example' }] },
  ])
})

test('parseReleaseNotes enforces char, block, inline-run, and surrogate-safe truncation limits', () => {
  const line = '- **Entry:** steady frame pacing on RTX cards.\n'
  const big = line.repeat(Math.ceil((MAX_NOTES_CHARS + 500) / line.length))
  const res = parseReleaseNotes(big)
  assert.equal(res.truncated, true)
  const lastItem = res.blocks[0].items.at(-1)
  assert.equal(lastItem.at(-1).text, ' steady frame pacing on RTX cards.')

  // Hard cut with no newlines must not split an emoji surrogate pair.
  const surrogateInput = 'a'.repeat(MAX_NOTES_CHARS - 1) + '😀b'
  const surRes = parseReleaseNotes(surrogateInput)
  assert.equal(surRes.truncated, true)
  assert.equal(surRes.blocks[0].runs[0].text.isWellFormed(), true)

  // Exactly MAX_BLOCKS with trailing blank lines is NOT truncated; MAX_BLOCKS + 1 IS truncated.
  const exact = '---\n'.repeat(MAX_BLOCKS) + '\n\n'
  assert.equal(parseReleaseNotes(exact).truncated, false)
  assert.equal(parseReleaseNotes(exact + '---\n').truncated, true)

  // Inline run cap stops allocating new runs (including inside bold) and preserves trailing text.
  const manyRuns = '`a` '.repeat(MAX_INLINE_RUNS + 10)
  const runs = parseInline(manyRuns)
  assert.ok(runs.length <= MAX_INLINE_RUNS + 1)
  assert.equal(runs.at(-1).type, 'text')
  assert.ok(runs.at(-1).text.includes('`a`'))

  const boldMany = '**' + 'a`b`'.repeat(3_000) + '** tail'
  const boldRuns = parseInline(boldMany)
  assert.ok(boldRuns.length <= MAX_INLINE_RUNS + 2)
  assert.ok(boldRuns.at(-1).text.includes('tail'))
})

test('parseInline stays linear on pathological nested [ before a long link destination', () => {
  const k = 25_000
  const hostile = '['.repeat(k) + '](' + 'a'.repeat(k) + ')'
  const start = performance.now()
  const runs = parseInline(hostile)
  const elapsed = performance.now() - start
  assert.equal(runs.map(r => r.text).join(''), hostile)
  assert.ok(elapsed < 150, `expected linear scan (<150ms), took ${elapsed.toFixed(1)}ms`)
})
