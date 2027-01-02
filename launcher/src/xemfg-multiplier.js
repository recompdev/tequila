// With XeMFG, MFG-Unlocker makes the frames with Intel XeSS and takes their number from its own menu. The game's
// Frame Generation then has to stay at 2x (found by Hank): 3x and 4x are held back here, and kept for later.

const ABOVE_2X = ['3x', '4x', '5x', '6x']

/** Whether a start has XeMFG: the same question as `wanted` in src-tauri/src/xemfg.rs. */
export function xemfgActive(launch, frameGeneration, generator) {
  const generates = !['', 'off', 'default'].includes(frameGeneration ?? '')
  return launch.xemfgStandalone && launch.useMfgUnlocker && !launch.optiscalerXefg && launch.dlssInt8 === 'off' &&
    !(generates && ['fsr', 'xess', 'anr'].includes(generator ?? ''))
}

/**
 * What Frame Generation is to be, and which choice is kept for the time after XeMFG.
 * `offered`: 3x and 4x could be chosen if XeMFG were off.
 */
export function settleMultiplier({ active, chosen, kept, offered }) {
  if (active) {
    if (ABOVE_2X.includes(chosen)) return { value: '2x', kept: chosen, change: 'held' }
    // Off or Auto is a choice of the player's own, which nothing is to undo later.
    return { value: chosen, kept: chosen === '2x' ? kept : '', change: '' }
  }
  if (!ABOVE_2X.includes(kept) || chosen !== '2x') return { value: chosen, kept: '', change: '' }
  return offered ? { value: kept, kept: '', change: 'restored' } : { value: chosen, kept, change: '' }
}
