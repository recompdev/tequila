/** Minimum budget for Ray Reconstruction (NEEDS_CARD in rr.rs). */
export const RR_MIN_BUDGET = 19 * 2 ** 29

export function maxRtLoss({
  maxRt, rayReconstruction, upscaler, forced = false, nvidia = true, budgetBytes, limitMib,
}) {
  // (Without Ray Reconstruction or whoever does it, DLSS or Native's ANR on any card, it is not the memory that is
  // missing, and forcing would not help.)
  if (maxRt !== 'on' || rayReconstruction !== 'on' || forced) return null
  const anr = upscaler === 'anr'
  if (!anr && (!nvidia || (upscaler !== 'default' && upscaler !== 'dlss'))) return null
  if (!(budgetBytes > 0)) return null
  // The player's own limit for the game's graphics memory counts like a smaller card.
  const budget = limitMib > 0 ? Math.min(budgetBytes, limitMib * 2 ** 20) : budgetBytes
  return budget >= RR_MIN_BUDGET ? null : 'off'
}
