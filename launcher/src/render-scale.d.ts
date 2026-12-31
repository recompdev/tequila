export interface RenderScalePreset {
  mode: string
  tick: string
  percent: number
  scale: number
}

export const RENDER_SCALE_PRESETS: RenderScalePreset[]
export const MIN_PERCENT: number
export const MAX_PERCENT: number

export function customScale(mode: string | undefined): number | null
export function scaleOfMode(mode: string): number
export function percentOfMode(mode: string): number
export function modeOfPercent(percent: number): string

export function drawnSize(
  output: { width: number; height: number },
  scale: number,
  options?: { dlss?: boolean; seriesS?: boolean; nativeAllowed?: boolean },
): { width: number; height: number; held: boolean }
