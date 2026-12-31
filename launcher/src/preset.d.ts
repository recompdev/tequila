export const MAX_LIGHT_PIXELS: number

export function parseResolution(resolution: string): { width: number; height: number } | null

export function isUpscalerActive(upscaler: string, upscalerMode?: string): boolean

export function allowsNative(
  console: string,
  resolution: string,
  upscaler: string,
  nvidia: boolean,
  ultrawide?: boolean,
  nativeRenderer?: boolean,
  amd?: boolean,
): boolean

export function upscalerModeChoices(choices: string[], saved: string, native: boolean): string[]

export function recommendedPresetFor(
  vramBytes: number,
  resolution: string,
  upscaler: string,
  upscalerMode?: string,
): { console: string; texture: string } | null
