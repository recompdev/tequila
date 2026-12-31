/** Display figures of the flicker test's runs, as `flicker_test_history` returns them. */

const OUTCOMES = {
  completed: { tone: 'ok', label: 'Passed' },
  passed: { tone: 'ok', label: 'Passed' },
  failed: { tone: 'danger', label: 'Failed' },
  cancelled: { tone: 'warn', label: 'Cancelled' },
  incomplete: { tone: 'warn', label: 'Incomplete' },
  running: { tone: 'warn', label: 'Incomplete' },
  missing: { tone: 'warn', label: 'Incomplete' },
  not_run: { tone: 'neutral', label: 'Not run' },
}

/** The pill of a run's outcome or a stop's status. Anything unknown is never a good one. */
export function statusPill(status) {
  return Object.hasOwn(OUTCOMES, status) ? OUTCOMES[status] : OUTCOMES.incomplete
}

/** `20250131-235959` or `?-02` as `2025-01-31 23:59:59`; any other name as it is. */
export function runTime(name) {
  const m = /^(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)(\d\d)(?:-(\d+))?$/.exec(name)
  if (!m) return name
  const time = `${m[1]}-${m[2]}-${m[3]} ${m[4]}:${m[5]}:${m[6]}`
  return m[7] ? `${time} (${Number(m[7])})` : time
}

/** Stops passed of all, and the frames and time of every measure together. */
export function runTotals(run) {
  let frames = 0
  let durationMs = 0
  for (const stop of run.stops) {
    for (const measure of stop.measures) {
      if (measure.frames > 0 && measure.duration_ms > 0) {
        frames += measure.frames
        durationMs += measure.duration_ms
      }
    }
  }
  return {
    passed: run.stops.filter(stop => stop.status === 'passed').length,
    total: run.stops.length,
    frames,
    durationMs,
    fps: durationMs > 0 ? (frames * 1000) / durationMs : null,
  }
}

/** The figures of one measure, rounded for reading; null where it has no frames. */
export function measureFigures(measure) {
  if (!(measure.frames > 0 && measure.duration_ms > 0)) return null
  return {
    fps: measure.fps.toFixed(1),
    avgMs: (measure.duration_ms / measure.frames).toFixed(1),
    p99Ms: measure.p99_ms.toFixed(1),
    worstMs: measure.worst_ms.toFixed(1),
    frames: measure.frames,
  }
}

/** The run whose stops are shown: the newest until another is chosen; null: none. */
export function shownRun(runs, chosen) {
  if (chosen === null) return null
  return runs.some(run => run.run === chosen) ? chosen : (runs[0]?.run ?? null)
}
