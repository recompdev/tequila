export const ANR_GET: string
export const ANR_ONE_MODEL: string
export const ANR_ONLY_ABOVE_4X: string
export const ANR_NOT_INT8: string
export const anrNotes: Record<string, string>

export function anrBlock(status: string | undefined): string
export function anrWanted(upscaler: string, generator: string, frameGeneration: string): boolean
export function anrWithoutOptiscaler(now: {
  nvidia: boolean
  input?: string
  upscaler: string
  generator: string
  frameGeneration: string
}): string
export function clampMultiplier(value: string, generator: string, intel: boolean, dlss?: number): string
export function settingCoupling(
  key: string,
  next: string,
  before: (key: string) => string,
  card: { nvidia: boolean; intel: boolean; dlss?: number },
): Record<string, string>
export function runtimeNotes(pkg: {
  by_hand: boolean
  files: number
  missing: string[]
  mismatched: string[]
}): { version: string; missing: string; mismatched: string }
