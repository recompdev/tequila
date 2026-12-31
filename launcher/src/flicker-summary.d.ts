export interface FlickerMeasure {
  name: string
  frames: number
  duration_ms: number
  fps: number
  p99_ms: number
  worst_ms: number
  unfocused: boolean
}

export interface FlickerStop {
  name: string
  status: string
  error: string | null
  unfocused: boolean
  measures: FlickerMeasure[]
  shots: string[]
}

export interface FlickerRun {
  run: string
  path: string
  benchmark: string | null
  outcome: string
  error: string | null
  stops: FlickerStop[]
  scenes: string[]
}

export function statusPill(status: string): { tone: 'ok' | 'danger' | 'warn' | 'neutral'; label: string }
export function runTime(name: string): string
export function runTotals(run: FlickerRun): { passed: number; total: number; frames: number; durationMs: number; fps: number | null }
export function measureFigures(measure: FlickerMeasure): { fps: string; avgMs: string; p99Ms: string; worstMs: string; frames: number } | null
/** `chosen`: undefined before a choice. */
export function shownRun(runs: FlickerRun[], chosen: string | null | undefined): string | null
