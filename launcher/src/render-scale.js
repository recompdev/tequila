// The upscaler's render scale, as `upscaler_mode` in settings.ini has it: one of the named steps, or a part of the output's width such as `0.75`.

/** The named steps, lowest first. `percent` is where each stands on the slider, `scale` what the game draws. */
export const RENDER_SCALE_PRESETS = [
  { mode: 'ultra performance', tick: 'UP', percent: 33, scale: 1 / 3 },
  { mode: 'performance', tick: 'P', percent: 50, scale: 0.5 },
  { mode: 'balanced', tick: 'B', percent: 58, scale: 0.58 },
  { mode: 'quality', tick: 'Q', percent: 67, scale: 2 / 3 },
  { mode: 'ultra quality', tick: 'UQ', percent: 77, scale: 0.77 },
  { mode: 'native', tick: 'N', percent: 100, scale: 1 },
]

export const MIN_PERCENT = 33
export const MAX_PERCENT = 100

/** The scale of a saved mode that is no named step; else null. */
export function customScale(mode) {
  const text = String(mode ?? '').trim()
  if (!/^(0?\.\d+|1(\.0+)?)$/.test(text)) return null
  const scale = Number(text)
  return scale >= 0.33 && scale <= 1 ? scale : null
}

/** What a saved mode draws, as a part of the output's width. Auto (and anything unknown) is Quality, as the game has it. */
export function scaleOfMode(mode) {
  return RENDER_SCALE_PRESETS.find(p => p.mode === mode)?.scale ?? customScale(mode) ?? 2 / 3
}

export function percentOfMode(mode) {
  return RENDER_SCALE_PRESETS.find(p => p.mode === mode)?.percent ?? Math.round(scaleOfMode(mode) * 100)
}

/** What a place on the slider saves: a step's name where it stands on one, else the part itself. */
export function modeOfPercent(percent) {
  const at = Math.min(MAX_PERCENT, Math.max(MIN_PERCENT, Math.round(percent)))
  return RENDER_SCALE_PRESETS.find(p => p.percent === at)?.mode ?? (at / 100).toFixed(2)
}

/**
 * The size the game draws for an output, by the rules of both engines (`drawn` in the native version's upscaler.rs, `render_size` in the
 * classic dlss.rs): whole tiles of 16 pixels (DLSS at full size excepted), at most 4096 pixels a side, and Quality in place of nearly or
 * wholly native on Series S where that cannot be had.
 */
export function drawnSize(output, scale, { dlss = false, seriesS = false, nativeAllowed = true } = {}) {
  let part = scale
  if (seriesS && part >= 0.98 && !(part === 1 && dlss && nativeAllowed)) part = 2 / 3
  part = Math.min(part, 4096 / Math.max(output.width, output.height, 1))
  const unit = dlss && part === 1 ? 1 : 16
  const side = n => Math.max(1, Math.min(Math.floor(n / unit), Math.round((n * part) / unit))) * unit
  return { width: side(output.width), height: side(output.height), held: part !== scale }
}
