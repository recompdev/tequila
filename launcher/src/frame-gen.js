// Frame generation as three launch modes that exclude each other, and in each what makes the frames. All of it is kept
// in the settings there have always been, so a config from before means what it did and nothing has to be moved:
//
//   normal      optiscalerXefg off, useMfgUnlocker off   the game's own frame generation, nothing added to the start
//   optiscaler  optiscalerXefg on                        OptiScaler, with what optiscalerFgInput and optiscalerFgOutput say
//   mfg         optiscalerXefg off, useMfgUnlocker on    MFG-Unlocker, with DLSS or with XeSS (xemfgStandalone)

import { GAME_MOST } from './optiscaler-multiplier.js'
import { xemfgActive } from './xemfg-multiplier.js'

export const FG_MODES = ['normal', 'optiscaler', 'mfg']

/**
 * What OptiScaler makes the frames from: what the game's DLSS asks NVIDIA's library for, what it gives Streamline, or what
 * the upscaler gets. The names are those of `Input` in src-tauri/src/optiscaler_xefg.rs.
 */
export const OPTI_INPUTS = ['nvngx', 'streamline', 'upscaler']

/** What makes the frames behind OptiScaler: Intel XeSS, NVIDIA DLSS, AMD FSR. The names are those of `Output` there. */
export const OPTI_OUTPUTS = ['xess', 'dlss', 'fsr']

/** The input a start takes: the chosen one on a GeForce, the upscaler on other cards, where DLSS gives nothing. */
export function optiscalerInput(chosen, { nvidia }) {
  return nvidia ? (OPTI_INPUTS.includes(chosen) ? chosen : 'nvngx') : 'upscaler'
}

/**
 * Why `input` cannot be chosen beside `output`, or ''. With this and the next the pairs are those of `Pair::works` there:
 * NVIDIA's frames need the game's own request for them, XeSS goes with every input.
 */
export function optiscalerInputBlock(input, output, { nvidia }) {
  if (!nvidia) return input === 'upscaler' ? '' : 'Only on GeForce cards. Here OptiScaler takes the upscaler’s input.'
  return output === 'dlss' && input !== 'nvngx' ? 'NVIDIA DLSS FG works only with DLSS (NVNGX). Choose another FG Output first.' : ''
}

/** Why OptiScaler cannot make the frames with `output` here, or ''. */
export function optiscalerOutputBlock(output, { nvidia, gpu, input }) {
  if (output === 'xess') return ''
  if (!nvidia) return 'Only on GeForce cards. Here OptiScaler uses Intel XeSS.'
  if (output === 'dlss' && /RTX [23]0|GTX/.test(gpu ?? '')) return 'DLSS makes no frames on RTX 20 and 30 cards.'
  if (output === 'dlss' && (input ?? 'nvngx') !== 'nvngx') return 'Needs DLSS (NVNGX) as the FG Input.'
  return ''
}

/**
 * Whether OptiScaler's frames are in the place of the game's own, which has to make some then. With the upscaler as the
 * input it must not: both would be shown.
 */
export function takesGameFrames({ nvidia, input }) {
  return nvidia && input !== 'upscaler'
}

/** The one a start takes: the chosen one, or XeSS where that does not work. */
export function optiscalerOutput(chosen, card) {
  return OPTI_OUTPUTS.includes(chosen) && !optiscalerOutputBlock(chosen, card) ? chosen : 'xess'
}

/** The runtimes a start with OptiScaler needs, by their ids. */
export function optiscalerNeeds(output, { nvidia, f5, rtx50, input }) {
  return [
    ...(f5 ? ['optiscaler-f5', rtx50 ? 'dlss-nr' : 'dlss-nr-compat'] : ['optiscaler']),
    ...(output === 'xess' && usesPlugin({ nvidia, input }) ? ['dlssg-to-xefg'] : []),
    ...{ xess: ['xess'], dlss: [], fsr: ['fsr'] }[output],
    ...(!nvidia || output === 'dlss' || input === 'streamline' ? ['streamline'] : []),
  ]
}

/** XeSS goes through dlssg-to-xefg. Otherwise OptiScaler asks Intel's library itself (`Pair::direct_xess`). */
function usesPlugin({ nvidia, input }) {
  return !nvidia || (input ?? 'nvngx') === 'nvngx'
}

const isOff = value => ['', 'off', 'default'].includes(value ?? '')
const isOther = generator => ['fsr', 'xess', 'anr'].includes(generator ?? '')

/** How many times the frames a choice such as "3x" stands for. */
export function timesOf(value) {
  return isOff(value) ? 0 : Number.parseInt(value, 10) || 0
}

/** The mode of a start. OptiScaler goes before MFG-Unlocker, as in process.rs. */
export function fgMode(launch) {
  return launch.optiscalerXefg ? 'optiscaler' : launch.useMfgUnlocker ? 'mfg' : 'normal'
}

/** What a mode is kept as. The choices made inside the other modes stay as they are, for the way back. */
export function modeChanges(mode) {
  return { optiscalerXefg: mode === 'optiscaler', useMfgUnlocker: mode === 'mfg' }
}

/** What can make the frames in a mode. Without the game's frames (`takesGameFrames`) OptiScaler has nothing to switch: it runs with the mode. */
export function fgMakers(mode, nvidia, input) {
  if (mode === 'optiscaler') return takesGameFrames({ nvidia, input }) ? ['off', 'optiscaler'] : ['optiscaler']
  if (mode === 'mfg') return nvidia ? ['off', 'dlss', 'xemfg'] : ['off', 'xemfg']
  return ['off', 'auto', ...(nvidia ? ['dlss'] : []), 'fsr', 'xess', 'anr']
}

/** What makes the frames with the choices made now, wanted in this mode or not (`fgConflict`). */
export function fgMaker({ launch, frameGeneration, generator, nvidia, input }) {
  const mode = fgMode(launch)
  const own = isOff(frameGeneration) ? 'off' : ['dlss', 'fsr', 'xess', 'anr'].includes(generator) ? generator : 'auto'
  if (own !== 'off' && isOther(generator) && mode !== 'normal') return generator
  // On a GeForce card both take the place of DLSS's pictures, so the game has to make some. Elsewhere it must not.
  if (mode === 'optiscaler') return takesGameFrames({ nvidia, input }) && own === 'off' ? 'off' : 'optiscaler'
  if (mode === 'mfg' && xemfgActive(launch, frameGeneration, generator)) return nvidia && own === 'off' ? 'off' : 'xemfg'
  // (Auto is DLSS wherever the unlocker has something to do.)
  return mode === 'mfg' && own === 'auto' && nvidia ? 'dlss' : own
}

/** What to write for a choice inside a mode. Only what has to change is named. */
export function makerChanges(maker, { launch, frameGeneration, generator, nvidia, input }) {
  const change = { launch: {}, settings: {} }
  const mode = fgMode(launch)
  const xemfg = maker === 'xemfg'
  if (mode === 'mfg' && (nvidia ? maker !== 'off' : true) && launch.xemfgStandalone !== xemfg) change.launch.xemfgStandalone = xemfg
  const gameOn = maker === 'optiscaler' ? takesGameFrames({ nvidia, input }) : maker !== 'off' && (nvidia || !xemfg)
  if (gameOn && isOff(frameGeneration)) change.settings.frame_generation = maker === 'optiscaler' ? `${Math.min(launch.optiscalerXefgMultiplier, GAME_MOST)}x` : '2x'
  if (!gameOn && !isOff(frameGeneration)) change.settings.frame_generation = 'default'
  if (!gameOn) return change
  const now = generator || 'default'
  // (Either goes with DLSS's pictures, which Auto is as well.)
  const wants = maker === 'auto' ? 'default' : ['xemfg', 'optiscaler'].includes(maker) || mode === 'mfg' ? (isOther(now) ? 'dlss' : now) : maker
  if (wants !== now) change.settings.frame_generator = wants
  return change
}

/** What stands against the mode: another generator, or two that would both make frames. */
export function fgConflict({ launch, frameGeneration, generator, nvidia, input }) {
  const mode = fgMode(launch)
  if (mode === 'normal' || isOff(frameGeneration)) return undefined
  const games = mode === 'optiscaler' ? takesGameFrames({ nvidia, input }) : nvidia
  if (isOther(generator)) return games ? 'generator' : 'twice'
  return !games && (mode === 'optiscaler' || launch.xemfgStandalone) ? 'twice' : undefined
}

/** The most frames for a drawn one that `maker` can show here. `dlss`: what DLSS makes on this card in this mode, 0 for none. */
export function mostFrames(maker, { nvidia, intel, dlss }) {
  switch (maker) {
    case 'off': return 0
    case 'dlss': return dlss
    // Without DLSS's, Auto takes FSR's.
    case 'auto': return nvidia && dlss ? dlss : 2
    case 'xess': return intel ? 4 : 2
    case 'fsr': return 2
    // (ANR, and the add-ons.)
    default: return 6
  }
}

/**
 * On a GeForce card OptiScaler puts its count into what the game asks of Streamline. Without Streamline's files
 * DLSS is asked directly, for no more than the game's own setting has. FSR makes one frame for a drawn one, and DLSS
 * too on an RTX 40. Intel's library by itself has 2x on a GeForce, and more with OptiScaler-F5 (`f5`): `Pair::most`.
 */
export function optiscalerMost({ nvidia, streamline, output, input, gpu, f5 }) {
  if (output === 'fsr' || (output === 'dlss' && /RTX 40/.test(gpu ?? ''))) return 2
  if (!usesPlugin({ nvidia, input }) && (output ?? 'xess') === 'xess' && !f5) return 2
  return takesGameFrames({ nvidia, input }) && streamline === false ? GAME_MOST : 6
}

/**
 * What the next start should show, as far as it can be known beforehand.
 * `unlocker`, `optiscaler`: what their own settings say of the number.
 */
export function expectedFrames(state) {
  const { launch, unlocker, optiscaler } = state
  const maker = fgMaker(state)
  const asked = timesOf(state.frameGeneration)
  const most = mostFrames(maker, state)
  switch (maker) {
    case 'off': return { maker, asked: 0, most, shows: 0, owner: 'tequila' }
    case 'optiscaler':
      if (optiscaler?.dynamic) return { maker, asked, most, shows: null, owner: 'optiscaler', target: optiscaler.target }
      return { maker, asked, most, shows: Math.min(launch.optiscalerXefgMultiplier, optiscalerMost(state)), owner: 'optiscaler' }
    case 'xemfg':
      if (unlocker?.dynamic) return { maker, asked, most, shows: null, owner: 'unlocker', target: unlocker.target }
      // (Without a number in its settings a start writes the game's there.)
      return { maker, asked, most, shows: unlocker?.times ?? (asked || null), owner: 'unlocker' }
    case 'dlss':
      if (fgMode(launch) === 'mfg' && launch.dlssInt8 === 'off') {
        if (unlocker?.dlssDynamic) return { maker, asked, most, shows: null, owner: 'unlocker', target: unlocker.dlssTarget }
        // (Less than the game asks for goes back to following it with a start: `following` in xemfg.rs.)
        if (unlocker?.dlssFixed > asked) return { maker, asked, most, shows: unlocker.dlssFixed, owner: 'unlocker' }
      }
      return { maker, asked, most, shows: Math.min(asked, most), owner: 'tequila' }
    default: return { maker, asked, most, shows: Math.min(asked, most), owner: 'tequila' }
  }
}
