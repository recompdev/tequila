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
    normalized === 'auto' ||
    normalized === 'default'
  )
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
