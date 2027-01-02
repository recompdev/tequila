/** The level the engine writes behind the time: `2026-12-31T17:17:48.081665Z  WARN larp_gpu::host: ...`. */
const WRITTEN = /^\d{4}-\d\d-\d\dT[\d:.]+Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\b/
/** What a program says as it ends, without a level. */
const ENDS = /^(?:(?:fatal(?: runtime)? )?error\b\s*[:[(]|thread '.*' (?:\(\d+\) )?panicked at |unhandled exception\b|title said:)/i
/** The launcher's own word on a run that went wrong: a crash's code, or an exit code other than 0. */
const BAD_END = /\bwith 0x(?!0{8}\b)[0-9a-f]{8}\b|\b0x[89a-f][0-9a-f]{7}\b|\bexit code (?!0\b)-?\d|\bended unexpectedly\b|\bcannot start\b|\bstopped answering\b/i

/**
 * How a console line is marked, or null. The level that is written counts, whatever else the line says: the engine
 * writes all of them to stderr, and "0 errors" is none.
 */
export function logLevel(source, text) {
  const line = String(text ?? '').trimStart()
  const written = WRITTEN.exec(line)
  if (written) return written[1] === 'ERROR' ? 'error' : written[1] === 'WARN' ? 'warn' : 'info'
  if (source === 'launcher') return BAD_END.test(line) ? 'error' : null
  return ENDS.test(line) ? 'error' : null
}
