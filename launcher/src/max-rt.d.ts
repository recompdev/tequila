export const RR_MIN_BUDGET: number

export type MaxRtLoss = 'off' | 'paused'

export function maxRtLoss(now: {
  engine: string
  maxRt: string
  rayReconstruction: string
  upscaler: string
  frameGeneration: string
  forced?: boolean
  nvidia?: boolean
  otterRr?: boolean
  budgetBytes: number | null | undefined
  limitMib?: number | null
}): MaxRtLoss | null
