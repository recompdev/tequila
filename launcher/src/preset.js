/** Maximum pixel count considered "light" (1080p 16:9) for 7–10 GB cards. */
export const MAX_LIGHT_PIXELS = 1920 * 1080

/** Parse `{ width, height }` from strings like `"1920x1080"` or `"2560×1440"`. */
export function parseResolution(resolution) {
  const match = String(resolution ?? '').trim().match(/^(\d+)\s*[xX×]\s*(\d+)$/)
  if (!match) return null
  const width = Number(match[1])
  const height = Number(match[2])
  return width > 0 && height > 0 && Number.isSafeInteger(width * height) ? { width, height } : null
}

/** Whether `upscaler` with `upscalerMode` actively reduces internal render resolution. */
export function isUpscalerActive(upscaler, upscalerMode = '') {
  if (String(upscalerMode ?? '').trim().toLowerCase() === 'native') return false
  const normalized = String(upscaler ?? '').trim().toLowerCase()
  return (
    normalized === 'dlss' ||
    normalized === 'fsr' ||
    normalized === 'xess' ||
    normalized === 'dittosr' ||
    normalized === 'auto' ||
    normalized === 'default'
  )
}

// Adapted from VK v0.9.2, GPL-3.0-or-later.
/** Outputs Series S can draw with DLAA or the Native renderer’s FSR Native AA (`WHOLE` in the native version's upscaler.rs, `native_allowed` in the classic dlss.rs). */
const SERIES_S_NATIVE = new Set(['1280x720', '1280x800', '1664x936', '1680x1050', '1920x1080', '1920x1200', '2560x1440'])

/** Whether Native / DLAA is drawn as such. Where it is not, the game draws Quality and the saved choice stays. */
export function allowsNative(console, resolution, upscaler, nvidia, ultrawide = false, nativeRenderer = false, amd = false) {
  if (console !== 'series-s') return true
  const dlaa = nvidia && (upscaler === 'dlss' || upscaler === 'default')
  const fsr = nativeRenderer && (upscaler === 'fsr' || (upscaler === 'default' && amd))
  return (dlaa || fsr) && !ultrawide &&
    (resolution === 'default' || SERIES_S_NATIVE.has(resolution))
}

/** The upscaler modes to offer. One that is saved is always among them, so the list never shows another in its place. */
export function upscalerModeChoices(choices, saved, native) {
  return native || saved === 'native' ? choices : choices.filter(choice => choice !== 'native')
}

/** Mirrors `pcsetup::recommended_preset_for_ex` (Rust). */
export function recommendedPresetFor(vramBytes, resolution, upscaler, upscalerMode = '') {
  const gb = (vramBytes ?? 0) / 2 ** 30
  if (!(gb > 0)) return null
  if (gb < 7) return { console: 'series-s', texture: '2 levels down' }
  if (gb < 11) {
    const parsed = parseResolution(resolution)
    const lightRes = parsed !== null && parsed.width * parsed.height <= MAX_LIGHT_PIXELS
    if (lightRes || isUpscalerActive(upscaler, upscalerMode)) {
      return null
    }
    return { console: 'series-s', texture: 'default' }
  }
  return null
}
