/** Which scenes of Benchmark v2 are chosen. The scenes themselves come from `flicker_test_scenes`. */

export const DEFAULT_SCENES = ['day-baseline']

export const SCENE_PRESETS = [
  { id: 'quick', label: 'Quick', scenes: DEFAULT_SCENES },
  { id: 'flight', label: 'City Flight', scenes: ['city-flight'] },
  { id: 'rt', label: 'RT Check', scenes: ['day-baseline', 'night-lights', 'rain-wet', 'fog-volumetrics', 'city-flight-night'] },
  { id: 'load', label: 'CPU + VRAM', scenes: ['crowd-traffic', 'streaming-glide', 'city-flight'] },
  {
    id: 'full',
    label: 'Full Suite',
    scenes: [
      'day-baseline',
      'night-lights',
      'rain-wet',
      'fog-volumetrics',
      'golden-hour',
      'spot-a-dense',
      'crowd-traffic',
      'streaming-glide',
      'city-flight',
      'city-flight-night',
    ],
  },
]

/** How much longer or shorter the measured flights may be made. */
export const LENGTH_SCALES = [0.5, 1, 2, 3, 4]

export function storedScale(value) {
  const scale = Number(value)
  return LENGTH_SCALES.includes(scale) ? scale : 1
}

/** Loading, waiting and pictures keep their time; only the measured part is scaled. */
export function scaledSeconds(scene, scale) {
  return scene.seconds + scene.measured * (scale - 1)
}

/** The stored choice; nothing or nonsense stored: the default. An empty choice stays empty. */
export function storedScenes(value) {
  try {
    const ids = JSON.parse(value)
    if (Array.isArray(ids) && ids.every(id => typeof id === 'string')) return [...new Set(ids)]
  } catch {
    // not a list
  }
  return [...DEFAULT_SCENES]
}

/** The chosen ids that can be run, in the list's order. Before the list is known, the choice as it is. */
export function runnableScenes(scenes, chosen) {
  if (!scenes.length) return [...chosen]
  return scenes.filter(scene => !scene.error && chosen.includes(scene.id)).map(scene => scene.id)
}

/** The preset that is exactly the choice, or null. */
export function presetOf(chosen) {
  const same = preset => preset.scenes.length === chosen.length && preset.scenes.every(id => chosen.includes(id))
  return SCENE_PRESETS.find(same)?.id ?? null
}

export function toggledScenes(chosen, id, on) {
  const others = chosen.filter(other => other !== id)
  return on ? [...others, id] : others
}

/** Whole minutes, at least one. */
export function minutes(seconds) {
  return Math.max(1, Math.round(seconds / 60))
}
