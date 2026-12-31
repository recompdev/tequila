export interface FlickerScene {
  id: string
  name: string
  tag: string
  description: string
  seconds: number
  measured: number
  custom: boolean
  error: string | null
}

export const DEFAULT_SCENES: string[]
export const LENGTH_SCALES: number[]
export function storedScale(value: string | null): number
export function scaledSeconds(scene: FlickerScene, scale: number): number
export const SCENE_PRESETS: { id: string; label: string; scenes: string[] }[]
export function storedScenes(value: string | null): string[]
export function runnableScenes(scenes: FlickerScene[], chosen: string[]): string[]
export function presetOf(chosen: string[]): string | null
export function toggledScenes(chosen: string[], id: string, on: boolean): string[]
export function minutes(seconds: number): number
