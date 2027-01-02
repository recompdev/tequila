// ANR (Apex Neural Rendering): the optional upscaler, Ray Reconstruction and frame generator the player brings
// themselves. What the page decides about it, kept apart so that it can be tested.

export const ANR_GET = 'Get ANR in Runtimes first.'
export const ANR_ONE_MODEL = 'ANR has one model of its own.'
export const ANR_ONLY_ABOVE_4X = '5× and 6× need the ANR frame generator, or DLSS on an RTX 50 in Normal mode.'
export const ANR_NOT_INT8 = 'The ANR upscaler does not use it. You can still turn it off here.'

/** A second paragraph under the settings that offer or change with ANR. */
export const anrNotes = {
  upscaler: 'ANR (experimental) is a neural upscaler you get yourself in Runtimes. Upscaler Mode sets its quality too.',
  frame_generator: 'ANR (experimental) runs at 2× to 6× on any card. Get it in Runtimes.',
  frame_generation: ANR_ONLY_ABOVE_4X,
  ray_reconstruction: 'With the ANR upscaler, ANR does Ray Reconstruction itself and does not need nvngx_dlssd.dll.',
  beer_rr: "With the ANR upscaler it works on any vendor's card.",
  fineHair: 'No effect with ANR either.',
}

/** Why ANR cannot be chosen, or ''. `status` is the package's, or undefined while the runtimes are not read yet. */
export function anrBlock(status) {
  return status === 'Missing' ? ANR_GET : ''
}

const generates = value => !['', 'off', 'default'].includes(value ?? '')

/** Whether the next start wants the library. */
export function anrWanted(upscaler, generator, frameGeneration) {
  return upscaler === 'anr' || (generator === 'anr' && generates(frameGeneration))
}

/**
 * Why a start leaves OptiScaler out because of ANR, or '': the same question as `anr_without_optiscaler` in
 * src-tauri/src/process.rs. On a GeForce card OptiScaler takes DLSS's generated frames, on others (and on a GeForce if
 * that is its `input`) what the upscaler gets, and ANR gives it neither.
 */
export function anrWithoutOptiscaler({ nvidia, input, upscaler, generator, frameGeneration }) {
  if (generator === 'anr' && generates(frameGeneration)) return 'Not used with ANR Frame Generation.'
  if (nvidia && upscaler === 'anr' && input === 'upscaler') return 'The Upscaler input does not work with the ANR upscaler. Choose a DLSS input under FG Input.'
  return !nvidia && upscaler === 'anr' ? 'Not used with the ANR upscaler on this card. Choose FSR or XeSS.' : ''
}

/** `value` as `generator` can take it: 5x and 6x are ANR's, and DLSS's where it makes as many (`dlss`). Some stop at 2x on this card. */
export function clampMultiplier(value, generator, intel, dlss = 4) {
  if (generator === 'anr') return value
  const times = Number(/^([3-6])x$/.exec(value ?? '')?.[1])
  if (!times) return value
  if (generator === 'fsr' || (generator === 'xess' && !intel)) return '2x'
  return times > 4 && (generator === 'xess' || times > dlss) ? '4x' : value
}

const rayReconstructionOn = value => value === 'on' || value === 'force on'

/**
 * The other settings that have to follow when `key` becomes `next`. `before(key)` reads what is saved until now
 * ('default' where nothing is). Returns only what changes.
 */
export function settingCoupling(key, next, before, { nvidia, intel, dlss }) {
  const changes = {}
  const now = name => (name === key ? next : before(name))
  const enablePathTracing = key === 'path_tracing' && (next === 'lite' || next === 'full')
  if (enablePathTracing) changes.standalone_rtao = 'off'
  // VIPT (by noasden) takes the place of the older Path Tracing.
  const enableVipt = key === 'vipt' && next === 'on'

  // (ANR has a Ray Reconstruction of its own, on any card. On another card than NVIDIA's there is none without it.)
  const keepsRR = value => value === 'default' || value === 'dlss' || value === 'anr'
  const losesRR = (key === 'ray_reconstruction' && !rayReconstructionOn(next)) ||
    (key === 'upscaler' && !keepsRR(next)) ||
    (key === 'upscaler' && !nvidia && before('upscaler') === 'anr' && next !== 'anr')
  // Both kinds of Path Tracing work with DLSS alone.
  const losesPathTracing = losesRR || (key === 'upscaler' && next === 'anr')
  if (losesPathTracing && now('vipt') === 'on') changes.vipt = 'off'
  if ((key === 'standalone_rtao' && next === 'on') || enableVipt ||
      (losesPathTracing && ['lite', 'full'].includes(now('path_tracing')))) {
    changes.path_tracing = 'off'
  }

  if (enablePathTracing || enableVipt || (key === 'beer_rr' && next === 'on')) {
    const upscaler = now('upscaler')
    // Path Tracing takes DLSS; Max Ray Tracing goes with ANR too.
    if (!(enablePathTracing || enableVipt ? upscaler === 'default' || upscaler === 'dlss' : keepsRR(upscaler))) changes.upscaler = 'dlss'
    if (!rayReconstructionOn(now('ray_reconstruction'))) changes.ray_reconstruction = 'on'
  } else if (now('beer_rr') === 'on' && losesRR) {
    changes.beer_rr = 'off'
  }

  // Down to what the newly chosen generator can do.
  if (key === 'frame_generator') {
    const chosen = before('frame_generation')
    const clamped = clampMultiplier(chosen, next, intel, dlss)
    if (clamped !== chosen) changes.frame_generation = clamped
  }
  return changes
}

/** The lines below a runtime's row about its files. A package the player brings has too many to list them all. */
export function runtimeNotes(pkg) {
  const list = names => {
    if (!pkg.by_hand || names.length <= 4) return names.join(', ')
    return `${names.slice(0, 3).join(', ')} and ${names.length - 3} more`
  }
  const none = pkg.by_hand && pkg.missing.length === pkg.files
  return {
    version: pkg.by_hand && pkg.mismatched.length ? 'Another version of ANR. Only 0.2.0 was tested.' : '',
    missing: pkg.missing.length && !none ? `Missing: ${list(pkg.missing)}` : '',
    mismatched: pkg.mismatched.length ? `SHA-256 differs: ${list(pkg.mismatched)}` : '',
  }
}
