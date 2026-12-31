import assert from 'node:assert/strict'
import test from 'node:test'
import { markedCandidate, rowForKey, versionRows } from '../src/version-list.js'

/** Releases as the updater lists them: newest first, compared with the installed version. */
function listed(versions, installed) {
  const at = versions.indexOf(installed)
  return versions.map((version, i) => ({
    tag: `v${version}`,
    version,
    publishedAt: '2026-12-30T00:00:00Z',
    candidate: version.includes('-'),
    isCurrent: i === at,
    isNewer: i < at,
  }))
}

const rows = (versions, installed) => versionRows(listed(versions, installed), installed).map(r => `${r.kind} ${r.version}${r.candidate ? ' RC' : ''}`)

test('a full release sees the newer release candidate and three full releases before it', () => {
  assert.deepEqual(rows(['1.0.1-rc2', '1.0.1-rc1', '1.0.0', '0.8.3-rc2', '0.8.2', '0.8.1', '0.8.0', '0.7.2'], '1.0.0'), [
    'newer 1.0.1-rc2 RC',
    'installed 1.0.0',
    'earlier 0.8.2',
    'earlier 0.8.1',
    'earlier 0.8.0',
  ])
})

test('without anything newer the installed version is on top', () => {
  assert.deepEqual(rows(['1.0.1-rc2', '1.0.1-rc1', '1.0.0', '0.8.2', '0.8.1'], '1.0.1-rc2'), [
    'installed 1.0.1-rc2 RC',
    'earlier 1.0.1-rc1 RC',
    'earlier 1.0.0',
    'earlier 0.8.2',
  ])
})

test('the newest full release stays in sight behind many release candidates', () => {
  assert.deepEqual(rows(['1.0.1-rc6', '1.0.1-rc5', '1.0.1-rc4', '1.0.1-rc3', '1.0.1-rc2', '1.0.0', '0.8.2'], '1.0.1-rc5'), [
    'newer 1.0.1-rc6 RC',
    'installed 1.0.1-rc5 RC',
    'earlier 1.0.1-rc4 RC',
    'earlier 1.0.1-rc3 RC',
    'earlier 1.0.0',
  ])
})

test('a full release ends its release candidates, and only the newest of each kind is offered', () => {
  assert.deepEqual(rows(['1.0.1', '1.0.1-rc2', '1.0.1-rc1', '1.0.0'], '1.0.1-rc1'), [
    'newer 1.0.1',
    'installed 1.0.1-rc1 RC',
    'earlier 1.0.0',
  ])
  assert.deepEqual(rows(['1.0.2-rc1', '1.0.1', '1.0.0', '0.8.2'], '0.8.2'), [
    'newer 1.0.2-rc1 RC',
    'newer 1.0.1',
    'installed 0.8.2',
  ])
})

test('without the network the installed version is still there', () => {
  for (const nothing of [null, []]) {
    assert.deepEqual(versionRows(nothing, '1.0.1-rc1'), [{ kind: 'installed', entry: null, version: '1.0.1-rc1', candidate: true }])
    assert.equal(markedCandidate(nothing, false), null)
  }
})

test('the mark is for a newer release candidate, with dev updates off only', () => {
  const newer = listed(['1.0.1-rc2', '1.0.0'], '1.0.0')
  assert.equal(markedCandidate(newer, false).version, '1.0.1-rc2')
  assert.equal(markedCandidate(newer, true), null)
  // Nothing newer, only a full release that is newer, or a candidate of a release that is out.
  assert.equal(markedCandidate(listed(['1.0.1-rc2', '1.0.0'], '1.0.1-rc2'), false), null)
  assert.equal(markedCandidate(listed(['1.0.1', '1.0.0'], '1.0.0'), false), null)
  assert.equal(markedCandidate(listed(['1.0.1', '1.0.1-rc2', '1.0.0'], '1.0.0'), false), null)
  // The menu has the release candidate either way.
  assert.equal(versionRows(newer, '1.0.0')[0].version, '1.0.1-rc2')
})

test('arrow keys, Home and End go round the rows', () => {
  assert.equal(rowForKey('ArrowDown', 0, 3), 1)
  assert.equal(rowForKey('ArrowDown', 2, 3), 0)
  assert.equal(rowForKey('ArrowDown', -1, 3), 0)
  assert.equal(rowForKey('ArrowUp', 0, 3), 2)
  assert.equal(rowForKey('ArrowUp', -1, 3), 2)
  assert.equal(rowForKey('Home', 2, 3), 0)
  assert.equal(rowForKey('End', 0, 3), 2)
  assert.equal(rowForKey('a', 1, 3), -1)
  assert.equal(rowForKey('ArrowDown', 0, 0), -1)
})
