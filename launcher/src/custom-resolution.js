export const CUSTOM_RES_BOUNDS = Object.freeze({
  minWidth: 640,
  maxWidth: 7680,
  minHeight: 360,
  maxHeight: 4320,
})

/**
 * Validates and normalizes custom width/height inputs into canonical `WxH` form.
 * Enforces whole ASCII digits (after trimming), bounds 640..=7680 x 360..=4320,
 * and even dimensions matching the Rust backend (`config.rs`).
 */
export function parseCustomResolution(wRaw, hRaw) {
  const wTrim = typeof wRaw === 'string' ? wRaw.trim() : String(wRaw ?? '').trim()
  const hTrim = typeof hRaw === 'string' ? hRaw.trim() : String(hRaw ?? '').trim()
  if (!/^\d+$/.test(wTrim) || !/^\d+$/.test(hTrim)) {
    return { error: 'Enter whole numbers for width and height.' }
  }
  const w = Number.parseInt(wTrim, 10)
  const h = Number.parseInt(hTrim, 10)
  if (
    !Number.isSafeInteger(w) ||
    !Number.isSafeInteger(h) ||
    w < CUSTOM_RES_BOUNDS.minWidth ||
    w > CUSTOM_RES_BOUNDS.maxWidth ||
    h < CUSTOM_RES_BOUNDS.minHeight ||
    h > CUSTOM_RES_BOUNDS.maxHeight
  ) {
    return { error: 'Width must be 640–7680 and height 360–4320.' }
  }
  if (w % 2 !== 0 || h % 2 !== 0) {
    return { error: 'Width and height must both be even numbers.' }
  }
  return { value: `${w}x${h}` }
}
