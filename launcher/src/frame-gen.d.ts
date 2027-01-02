export type FgMode = 'normal' | 'optiscaler' | 'mfg'
export type FgMaker = 'off' | 'auto' | 'dlss' | 'fsr' | 'xess' | 'anr' | 'xemfg' | 'optiscaler'
export type OptiInput = 'nvngx' | 'streamline' | 'upscaler'
export type OptiOutput = 'xess' | 'dlss' | 'fsr'
export const FG_MODES: readonly FgMode[]
export const OPTI_INPUTS: readonly OptiInput[]
export const OPTI_OUTPUTS: readonly OptiOutput[]

export interface OptiCard {
  nvidia: boolean
  gpu?: string
  /** What OptiScaler makes the frames from. Undefined: DLSS (NVNGX). */
  input?: OptiInput
}

export function optiscalerInput(chosen: string, card: { nvidia: boolean }): OptiInput
export function optiscalerInputBlock(input: OptiInput, output: OptiOutput, card: { nvidia: boolean }): string
export function takesGameFrames(card: { nvidia: boolean; input?: OptiInput }): boolean
export function optiscalerOutputBlock(output: OptiOutput, card: OptiCard): string
export function optiscalerOutput(chosen: string, card: OptiCard): OptiOutput
export function optiscalerNeeds(output: OptiOutput, card: { nvidia: boolean; f5: boolean; rtx50: boolean; input?: OptiInput }): string[]

export interface FgLaunch {
  optiscalerXefg: boolean
  optiscalerXefgMultiplier: number
  xemfgStandalone: boolean
  useMfgUnlocker: boolean
  dlssInt8: string
}

export interface FgState {
  launch: FgLaunch
  frameGeneration: string | undefined
  generator: string | undefined
  nvidia: boolean
  /** NVIDIA Streamline is there. Undefined: not known yet. */
  streamline?: boolean
  /** What OptiScaler makes the frames from. Undefined: DLSS (NVNGX). */
  input?: OptiInput
  /** What makes the frames behind OptiScaler. Undefined: XeSS. */
  output?: OptiOutput
  /** OptiScaler-F5 is in OptiScaler's place. */
  f5?: boolean
  gpu?: string
}

export interface FgCard {
  nvidia: boolean
  intel: boolean
  dlss: number
}

export function timesOf(value: string | undefined): number
export function fgMode(launch: FgLaunch): FgMode
export function modeChanges(mode: FgMode): Pick<FgLaunch, 'optiscalerXefg' | 'useMfgUnlocker'>
export function fgMakers(mode: FgMode, nvidia: boolean, input?: OptiInput): FgMaker[]
export function fgMaker(state: FgState): FgMaker
export function makerChanges(maker: FgMaker, state: FgState): { launch: Partial<FgLaunch>; settings: Record<string, string> }
export function fgConflict(state: FgState): 'generator' | 'twice' | undefined
export function mostFrames(maker: FgMaker, card: FgCard): number
export function optiscalerMost(state: Pick<FgState, 'nvidia' | 'streamline' | 'input' | 'output' | 'gpu' | 'f5'>): number
export function expectedFrames(state: FgState & FgCard & {
  unlocker?: { times: number | null; dynamic: boolean; target: number | null; dlssDynamic?: boolean; dlssTarget?: number | null; dlssFixed?: number | null } | null
  optiscaler?: { dynamic: boolean; target: number | null } | null
}): {
  maker: FgMaker
  asked: number
  most: number
  /** null: only the unlocker knows. */
  shows: number | null
  owner: 'tequila' | 'optiscaler' | 'unlocker'
  target?: number | null
}
