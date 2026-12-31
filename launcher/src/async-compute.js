// What the CPU Profile line may say of async compute. A profile or switch that leaves it on only means the
// launcher does not turn it off: settings.ini (async_compute_enabled) and the worker count still decide.

/** The sentence for a pair that leaves async compute on, or '' for one that turns it off. */
export function asyncComputeNote(workers, launcherOn, inFile) {
  if (!launcherOn) return ''
  if (inFile === 'off') return 'Async Compute: follows in-game setting (currently Off).'
  if (workers > 5) return 'Async Compute: off, because more than 5 Subrender Workers turn it off.'
  const now = inFile === 'on' ? 'currently On' : 'not set in settings.ini'
  const auto = workers === 0 ? ' It is turned off if engine Auto runs more than 5 workers.' : ''
  return `Async Compute: follows in-game setting (${now}).${auto}`
}

/** `text` without its "async compute on" claim, which `asyncComputeNote` replaces. */
export function withoutAsyncOn(text) {
  return text.replace(/, async compute on(?=\.)/i, '')
}
