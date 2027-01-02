export const MAX_LIGHT_PIXELS: number

export function parseResolution(resolution: string): { width: number; height: number } | null

export function isUpscalerActive(upscaler: string, upscalerMode?: string): boolean

export function allowsNative(
  console: string,
  resolution: string,
  upscaler: string,
  nvidia: boolean,
  ultrawide?: boolean,
  amd?: boolean,
): boolean

export function presetMatches(
  values: Record<string, string | undefined> | null | undefined,
  preset: Record<string, string> | null | undefined,
): boolean

export function upscalerModeChoices(choices: string[], saved: string, native: boolean): string[]

export function recommendedPresetFor(
  vramBytes: number,
  resolution: string,
  upscaler: string,
  upscalerMode?: string,
): { console: string; texture: string } | null
