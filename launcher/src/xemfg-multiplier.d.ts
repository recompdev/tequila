export function xemfgActive(
  launch: { xemfgStandalone: boolean; useMfgUnlocker: boolean; optiscalerXefg: boolean; dlssInt8: string },
  frameGeneration: string | undefined,
  generator: string | undefined,
): boolean

export function settleMultiplier(state: { active: boolean; chosen: string; kept: string; offered: boolean }): {
  value: string
  kept: string
  change: '' | 'held' | 'restored'
}
