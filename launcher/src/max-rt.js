/** Graphics memory below which both engines take Ray Reconstruction away where memory is short
 *  (`NEEDS_CARD` in Native's rr.rs, `RR_MIN_BUDGET` in Classic's rr.rs: 9.5 GiB). A 10 GB card has some 9.3 for the game. */
export const RR_MIN_BUDGET = 19 * 2 ** 29

/** What becomes of Max Ray Tracing in the run that starts now: `'off'` (Native does not start it), `'paused'` (Classic,
 *  while frames are generated), or `null` where there is nothing to warn of, or nothing is known. */
export function maxRtLoss({
  engine, maxRt, rayReconstruction, upscaler, frameGeneration, forced = false, nvidia = true, otterRr = false, budgetBytes, limitMib,
}) {
  // (Without Ray Reconstruction or DLSS it is not the memory that is missing, and forcing would not help.)
  if (maxRt !== 'on' || rayReconstruction !== 'on' || forced || (!nvidia && !(engine === 'native' && otterRr))) return null
  if (upscaler !== 'default' && upscaler !== 'dlss') return null
  if (!(budgetBytes > 0)) return null
  // The player's own limit for the game's graphics memory counts like a smaller card.
  const budget = limitMib > 0 ? Math.min(budgetBytes, limitMib * 2 ** 20) : budgetBytes
  if (budget >= RR_MIN_BUDGET) return null
  if (engine === 'native') return 'off'
  return frameGeneration === 'default' || frameGeneration === 'off' ? null : 'paused'
}
