import assert from 'node:assert/strict'
import test from 'node:test'

import { measureFigures, runTime, runTotals, shownRun, statusPill } from '../src/flicker-summary.js'

const measure = (frames, duration_ms) => ({ name: 'turn', frames, duration_ms, fps: 60, p99_ms: 18.46, worst_ms: 33.25, unfocused: false })

test('only a completed run or a passed stop is green', () => {
  assert.deepEqual(statusPill('completed'), { tone: 'ok', label: 'Passed' })
  assert.equal(statusPill('failed').tone, 'danger')
  for (const status of ['cancelled', 'incomplete', 'missing', 'running', 'nonsense', 'toString']) {
    assert.equal(statusPill(status).tone, 'warn', status)
  }
  assert.equal(statusPill('not_run').tone, 'neutral')
})

test('a run folder name reads as its time', () => {
  assert.equal(runTime('20250131-235959'), '2025-01-31 23:59:59')
  assert.equal(runTime('20250131-235959-02'), '2025-01-31 23:59:59 (2)')
  assert.equal(runTime('mine'), 'mine')
})

test('totals count passed stops and average over every frame', () => {
  const run = {
    stops: [
      { status: 'passed', measures: [measure(1200, 20000)] },
      { status: 'failed', measures: [measure(300, 10000), measure(0, 0)] },
    ],
  }
  assert.deepEqual(runTotals(run), { passed: 1, total: 2, frames: 1500, durationMs: 30000, fps: 50 })
  assert.equal(runTotals({ stops: [] }).fps, null)
})

test('a measure without frames has no figures', () => {
  assert.deepEqual(measureFigures(measure(1200, 20000)), { fps: '60.0', avgMs: '16.7', p99Ms: '18.5', worstMs: '33.3', frames: 1200 })
  assert.equal(measureFigures(measure(0, 0)), null)
})

test('the newest run is shown until another is chosen or it is closed', () => {
  const runs = [{ run: 'b' }, { run: 'a' }]
  assert.equal(shownRun(runs, undefined), 'b')
  assert.equal(shownRun(runs, 'a'), 'a')
  assert.equal(shownRun(runs, 'gone'), 'b')
  assert.equal(shownRun(runs, null), null)
  assert.equal(shownRun([], undefined), null)
})
