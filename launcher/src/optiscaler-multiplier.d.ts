export const GAME_MOST: number

export function optiscalerFollows(
  launch: { optiscalerXefg: boolean; dlssInt8: string },
  generator: string | undefined,
  nvidia: boolean,
): boolean

export function agreeMultiplier(state: { active: boolean; chosen: string; multiplier: number; agreed: string }): {
  value: string
  multiplier: number
  agreed: string
}
