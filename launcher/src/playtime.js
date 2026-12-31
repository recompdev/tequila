/** Formats a cumulative playtime in seconds for display (e.g. "0m", "< 1m", "42m", "2h 15m"). */
export function formatPlaytime(totalSeconds) {
  const secs = Number.isFinite(totalSeconds) ? Math.max(0, Math.floor(totalSeconds)) : 0
  if (secs === 0) return '0m'
  if (secs < 60) return '< 1m'
  const totalMinutes = Math.floor(secs / 60)
  const hours = Math.floor(totalMinutes / 60)
  const minutes = totalMinutes % 60
  if (hours === 0) return `${minutes}m`
  if (minutes === 0) return `${hours}h`
  return `${hours}h ${minutes}m`
}

/** Formats an active gameplay session timer (e.g. "00:42", "12:05", "1:04:18"). */
export function formatSessionElapsed(totalSeconds) {
  const secs = Number.isFinite(totalSeconds) ? Math.max(0, Math.floor(totalSeconds)) : 0
  const hours = Math.floor(secs / 3600)
  const minutes = Math.floor((secs % 3600) / 60)
  const rem = secs % 60
  const pad = n => String(n).padStart(2, '0')
  if (hours > 0) return `${hours}:${pad(minutes)}:${pad(rem)}`
  return `${pad(minutes)}:${pad(rem)}`
}

/** Computes live total and active session seconds from a Playtime snapshot. */
export function livePlaytime(snapshot, nowMs = Date.now()) {
  const storedTotal = Math.max(0, Math.floor(snapshot?.totalSeconds ?? 0))
  const startedAtMs = snapshot?.sessionStartedAtMs
  if (startedAtMs == null || !Number.isFinite(startedAtMs)) {
    return { totalSeconds: storedTotal, sessionSeconds: null }
  }
  const reportedActive = Math.max(0, Math.floor(snapshot?.activeSessionSeconds ?? 0))
  const wallElapsed = Math.max(0, Math.floor((nowMs - startedAtMs) / 1000))
  const sessionSeconds = Math.max(reportedActive, wallElapsed)
  const baseTotal = Math.max(0, storedTotal - reportedActive)
  return { totalSeconds: baseTotal + sessionSeconds, sessionSeconds }
}
