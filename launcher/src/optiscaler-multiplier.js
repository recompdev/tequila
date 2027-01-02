// With OptiScaler on a GeForce card two numbers say how many frames there are: the game goes through Streamline, where
// OptiScaler puts the launcher's multiplier (OverrideInterpolationCount) in the place of the game's. Without Streamline's
// files Native asks DLSS itself, for as many as Frame Generation says. So the two are kept alike here.

/** Frame Generation goes no further in the game's own settings. */
export const GAME_MOST = 4

/** How many times the frames a choice such as "3x" stands for. 0: none, or left to the game. */
const timesOf = value => (/^[2-6]x$/.test(value ?? '') ? Number.parseInt(value, 10) : 0)

/** Whether a start has OptiScaler's frames in the place of DLSS's. `takes`: `takesGameFrames`, without which Frame Generation is off. */
export function optiscalerFollows(launch, generator, takes) {
  return takes && launch.optiscalerXefg && launch.dlssInt8 === 'off' && !['fsr', 'xess', 'anr'].includes(generator ?? '')
}

/**
 * What the two are to be. `agreed`: Frame Generation as it was when they last were alike, '' if they never were.
 * Whichever was changed since then counts. Without a last time the higher one does: the other may be a default.
 */
export function agreeMultiplier({ active, chosen, multiplier, agreed }) {
  const game = timesOf(chosen)
  if (!active || !game) return { value: chosen, multiplier, agreed }
  const last = timesOf(agreed)
  const times = Math.min(multiplier, GAME_MOST) === Math.min(game, GAME_MOST) ? Math.max(multiplier, game)
    : last ? (game !== last ? game : multiplier)
    : Math.max(multiplier, game)
  const value = `${Math.min(times, GAME_MOST)}x`
  return { value, multiplier: times, agreed: value }
}
