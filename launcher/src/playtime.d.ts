import type { Playtime } from './types'

export function formatPlaytime(totalSeconds: number): string
export function formatSessionElapsed(totalSeconds: number): string
export function livePlaytime(
  snapshot: Playtime | null | undefined,
  nowMs?: number,
): { totalSeconds: number; sessionSeconds: number | null }
