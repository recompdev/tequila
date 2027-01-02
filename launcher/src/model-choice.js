// The DLSS and the Ray Reconstruction model can each be said in two places: the launcher's own option, which a start
// hands on as a variable, and settings.ini, which the F10 menu writes. Both end at the same preset of NVIDIA's, and the
// variable goes first. The launcher shows one row for the two: what counts, whichever says it.

/** settings.ini's key, and the launcher's option for the same. */
export const MODEL_PAIRS = { dlss_preset: 'dlssPreset', rr_preset: 'rrPreset' }

/** What a start works with. */
export function modelNow({ option, setting }) {
  if ((option || 'default') !== 'default') return { value: option.toLowerCase(), from: 'option' }
  return { value: setting || 'default', from: 'setting' }
}

/**
 * Where a choice goes. settings.ini wherever it can hold it, so the F10 menu stays free to change it; the option for the
 * models only that one has (`inFile`: those of settings.ini).
 */
export function modelChange(value, { inFile }) {
  return inFile.includes(value) ? { option: 'default', setting: value } : { option: value.toUpperCase() }
}
