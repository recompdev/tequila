export const RR_MIN_BUDGET: number

export type MaxRtLoss = 'off'

export function maxRtLoss(now: {
  maxRt: string
  rayReconstruction: string
  upscaler: string
  forced?: boolean
  nvidia?: boolean
  budgetBytes: number | null | undefined
  limitMib?: number | null
}): MaxRtLoss | null
