export const MAX_LIGHT_PIXELS: number

export function parseResolution(resolution: string): { width: number; height: number } | null

export function isUpscalerActive(upscaler: string, upscalerMode?: string): boolean

export function recommendedPresetFor(
  vramBytes: number,
  resolution: string,
  upscaler: string,
  upscalerMode?: string,
): { console: string; texture: string } | null
