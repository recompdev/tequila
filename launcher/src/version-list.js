/** What the version menu shows, worked out from the releases the updater lists (newest first). */

export const EARLIER_VERSIONS = 3

/** Release candidates count until a full release newer than them is out. */
function current(releases) {
  const newestFull = releases.findIndex(r => !r.candidate)
  return releases.filter((r, i) => !r.candidate || newestFull < 0 || i < newestFull)
}

function newerCandidate(releases) {
  return current(releases).find(r => r.isNewer && r.candidate) ?? null
}

/**
 * The rows of the menu, newest first: the newest release candidate and the newest full release if they are newer than
 * the installed version, the installed version, and three earlier ones. `entry` is null for an installed version that
 * is not among the releases, such as a build of one's own.
 */
export function versionRows(releases, installed) {
  const list = releases ?? []
  const usable = current(list)
  const newer = [newerCandidate(list), usable.find(r => r.isNewer && !r.candidate)].filter(Boolean)
  const older = usable.filter(r => !r.isNewer && !r.isCurrent)
  const earlier = older.slice(0, EARLIER_VERSIONS)
  // After a row of release candidates the way back to a full release has to stay in sight.
  const full = older.find(r => !r.candidate)
  if (full && !earlier.includes(full)) earlier[earlier.length - 1] = full
  const row = kind => entry => ({ kind, entry, version: entry.version, candidate: entry.candidate })
  const own = list.find(r => r.isCurrent) ?? null
  return [
    ...newer.map(row('newer')),
    { kind: 'installed', entry: own, version: installed, candidate: own ? own.candidate : installed.includes('-') },
    ...earlier.map(row('earlier')),
  ]
}

/** The release candidate the small mark is for: only where no banner tells of it, with "Allow dev updates" off. */
export function markedCandidate(releases, allowDevUpdates) {
  return allowDevUpdates ? null : newerCandidate(releases ?? [])
}

/** The row an arrow key, Home or End goes to, or -1 for another key. */
export function rowForKey(key, index, count) {
  if (!count) return -1
  if (key === 'ArrowDown') return (index + 1) % count
  if (key === 'ArrowUp') return index <= 0 ? count - 1 : index - 1
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return -1
}
