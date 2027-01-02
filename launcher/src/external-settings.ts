// The settings of OptiScaler and MFG-Unlocker that the launcher shows itself. They are kept in the tools' own files
// (src-tauri/src/external.rs has the same names); the rows here say what they are and when they count.

export type ExternalTool = 'optiscaler' | 'mfg'

export interface ExternalSettings {
  /** `on`, `off` or a number by name. What is left to the tool is not here. */
  values: Record<string, string>
  optiscalerFile: string
  unlockerFile: string
}

export interface ExternalField {
  id: string
  tool: ExternalTool
  tab: 'framegen' | 'upscaling'
  label: string
  description: string
  kind: 'switch' | 'number' | 'choice'
  /** What a choice can be, beside Auto: the value in the file and its name. */
  choices?: readonly (readonly [string, string])[]
  /** Its names are the tool's own, as in its menu, and stay in English. */
  ownNames?: boolean
  min?: number
  max?: number
  step?: number
  unit?: string
  placeholder?: string
  /** It does nothing until this one is on (or one of these). */
  needs?: string | readonly string[]
  /** Only where the tool itself uses it: see `externalUse`. */
  use?: ExternalUse
}

/** Where a setting has any effect. Read out of the two tools' sources at the versions Tequila installs. */
export type ExternalUse =
  /** NVIDIA's own dynamic multiplier under OptiScaler: an RTX 50 with Streamline, which says no on the others. Either engine goes through it. */
  | 'rtx50'
  /** dlssg-to-xefg, which the FG Output Intel XeSS FG has, on a GeForce with the input DLSS (NVNGX) alone. */
  | 'plugin'
  /** OptiScaler makes the DLSS frame generation itself: Radeon and Arc. */
  | 'other-cards'
  /** MFG-Unlocker with DLSS's frames. */
  | 'dlss'
  /** MFG-Unlocker with Intel's. */
  | 'xemfg'
  /** The same on a GeForce card, where the game's Streamline shows the frames unless it is told otherwise. */
  | 'xemfg-nvidia'
  /** XeMFG has the swap chain itself: always beside a Radeon or Arc, on a GeForce by its own switch. */
  | 'xemfg-own-chain'
  /** MFG-Unlocker's limit: not with a dynamic DLSS multiplier, nor while Streamline shows XeMFG's frames. */
  | 'unlocker-limit'

export interface ExternalCard {
  nvidia: boolean
  rtx50: boolean
  /** NVIDIA Streamline is there. Undefined: not known yet. */
  streamline?: boolean
  maker: string
  /** What OptiScaler makes the frames from (`optiscalerInput`). Undefined: DLSS (NVNGX). */
  input?: string
  /** What makes the frames behind OptiScaler (`optiscalerOutput`). Undefined: XeSS. */
  output?: string
  values: Record<string, string>
}

export function xemfgOwnChain(card: Pick<ExternalCard, 'nvidia' | 'values'>): boolean {
  return !card.nvidia || card.values['mfg.xemfgStreamline'] === '2'
}

/** Whether the tool would look at the setting in the next start. */
export function externalUsed(field: ExternalField, card: ExternalCard): boolean {
  const needs = field.needs === undefined ? [] : [field.needs].flat()
  if (needs.length && !needs.some(id => card.values[id] === 'on' && externalUsed(externalFields.find(f => f.id === id)!, card))) return false
  // (With another input OptiScaler makes the frames itself: neither NVIDIA's generator nor the plugin has a part in it.)
  const own = card.nvidia && (card.input ?? 'nvngx') !== 'nvngx'
  switch (field.use) {
    case undefined: return true
    case 'rtx50': return card.rtx50 && card.streamline !== false && !own && card.output !== 'fsr'
    case 'plugin': return !own && (card.output ?? 'xess') === 'xess'
    case 'other-cards': return !card.nvidia
    case 'dlss': return card.maker === 'dlss'
    case 'xemfg': return card.maker === 'xemfg'
    case 'xemfg-nvidia': return card.maker === 'xemfg' && card.nvidia
    case 'xemfg-own-chain': return card.maker === 'xemfg' && xemfgOwnChain(card)
    case 'unlocker-limit': return card.maker === 'dlss' ? card.values['mfg.mode'] !== 'on' : card.maker === 'xemfg' && xemfgOwnChain(card)
  }
}

const dynamicOpti = {
  tool: 'optiscaler', tab: 'framegen', kind: 'switch', label: 'Dynamic multiplier',
  description: 'The multiplier changes by itself to reach a frame rate. The one chosen above then no longer counts.',
} as const
const target = {
  tab: 'framegen', kind: 'number', min: 30, max: 1000, step: 1, unit: 'FPS', label: 'Target frame rate', placeholder: 'Auto',
  description: 'The frame rate the dynamic multiplier aims for, generated frames included.',
} as const
const limit = {
  tab: 'framegen', kind: 'number', min: 0, max: 1000, step: 1, unit: 'FPS', label: 'FPS limit', placeholder: 'Off',
  description: 'A limiter of its own. Leave it empty if you already use another FPS cap.',
} as const

export const externalFields: ExternalField[] = [
  { ...dynamicOpti, id: 'opti.DLSSG.OverrideForceDMFG', use: 'rtx50' },
  { ...dynamicOpti, id: 'opti.DLSSG.ForceDMFG', use: 'other-cards' },
  { ...target, id: 'opti.DLSSG.FramerateTargetDMFG', tool: 'optiscaler', needs: ['opti.DLSSG.OverrideForceDMFG', 'opti.DLSSG.ForceDMFG'] },
  { ...limit, id: 'opti.Framerate.FramerateLimit', tool: 'optiscaler' },
  {
    id: 'opti.Plugin.dlssg-to-xefg.UiInterpolation', use: 'plugin', tool: 'optiscaler', tab: 'framegen', kind: 'switch',
    label: 'HUD in generated frames',
    description: 'On unless you turn it off. Turn it off if the HUD flickers or tears.',
  },
  {
    id: 'opti.Plugin.dlssg-to-xefg.CleanUiStrength', use: 'plugin', tool: 'optiscaler', tab: 'framegen', kind: 'number', min: 0, max: 200, step: 10, unit: '%',
    label: 'HUD clean-up', placeholder: '100',
    description: 'Keeps a still HUD from fading over a moving picture. Higher finds more of it, but may take parts of the scene for HUD. 0 is off.',
  },
  {
    id: 'opti.Plugin.dlssg-to-xefg.SharperEdge', use: 'plugin', tool: 'optiscaler', tab: 'framegen', kind: 'switch',
    label: 'Sharper screen edges',
    description: 'On unless you turn it off. Less blur near the edges of the screen in generated frames.',
  },
  {
    id: 'opti.FrameGen.Overlap', tool: 'optiscaler', tab: 'framegen', kind: 'choice', ownNames: true,
    choices: [['off', 'Off'], ['afterfirstframe', 'After first frame'], ['aftercapture', 'After capture']],
    label: 'Frame overlap (experimental)',
    description: 'Starts the next frame while generated ones are still being made. Can raise the frame rate when the graphics card is the limit. After first frame is the safer one and needs 3× or more.',
  },
  {
    id: 'opti.Menu.ShowFps', tool: 'optiscaler', tab: 'framegen', kind: 'switch',
    label: 'FPS display',
    description: 'Shows OptiScaler’s frame rate over the game.',
  },
  {
    id: 'opti.Menu.FpsOverlayType', tool: 'optiscaler', tab: 'framegen', kind: 'choice', ownNames: true, needs: 'opti.Menu.ShowFps',
    choices: [['0', 'Just FPS'], ['1', 'Simple'], ['2', 'Detailed'], ['3', 'Detailed + Graph'], ['4', 'Full'], ['5', 'Full + Graph'], ['6', 'Low latency timings'], ['7', 'Custom']],
    label: 'FPS display content',
    description: 'How much it shows. Auto is Full + Graph.',
  },
  {
    id: 'opti.Menu.FpsOverlayPos', tool: 'optiscaler', tab: 'framegen', kind: 'choice', ownNames: true, needs: 'opti.Menu.ShowFps',
    choices: [['0', 'Top Left'], ['1', 'Top Right'], ['2', 'Bottom Left'], ['3', 'Bottom Right'], ['4', 'Top Center'], ['5', 'Bottom Center'], ['6', 'Custom']],
    label: 'FPS display position',
    description: 'Auto is Top Left.',
  },
  {
    id: 'opti.Menu.FpsScale', tool: 'optiscaler', tab: 'framegen', kind: 'number', min: 0.5, max: 3, step: 0.1, unit: '×', needs: 'opti.Menu.ShowFps',
    label: 'FPS display size', placeholder: 'Auto',
    description: 'From 0.5 to 3. Auto is the size of the menu.',
  },
  {
    id: 'opti.Menu.Scale', tool: 'optiscaler', tab: 'framegen', kind: 'number', min: 0.5, max: 2, step: 0.1, unit: '×',
    label: 'Menu size', placeholder: 'Auto',
    description: 'Size of OptiScaler’s menu, from 0.5 to 2.',
  },
  {
    id: 'opti.Menu.DisableSplash', tool: 'optiscaler', tab: 'framegen', kind: 'switch',
    label: 'Hide the start message',
    description: 'OptiScaler’s message when the game starts is not shown.',
  },
  {
    id: 'opti.Sharpness.OverrideSharpness', tool: 'optiscaler', tab: 'upscaling', kind: 'switch',
    label: 'Sharpening by OptiScaler',
    description: 'OptiScaler sharpens the picture instead of taking the game’s value. Turn off Upscaler Sharpening above so it is not sharpened twice.',
  },
  {
    id: 'opti.Sharpness.Sharpness', tool: 'optiscaler', tab: 'upscaling', kind: 'number', min: 0, max: 1, step: 0.05,
    label: 'Strength', placeholder: '0.4', needs: 'opti.Sharpness.OverrideSharpness',
    description: 'From 0 (none) to 1.',
  },
  {
    id: 'opti.Sharpness.Shader', tool: 'optiscaler', tab: 'upscaling', kind: 'choice', ownNames: true, needs: 'opti.Sharpness.OverrideSharpness',
    choices: [['rcas', 'RCAS'], ['da', 'Depth Aware (RCAS)'], ['das', 'Depth Aware (DAS)'], ['baba', 'Neural (BaBa)'], ['opti', 'OptiSharpen']],
    label: 'Sharpening method',
    description: 'Auto is RCAS. The depth-aware ones avoid halos at edges.',
  },
  {
    id: 'opti.OutputScaling.Enabled', tool: 'optiscaler', tab: 'upscaling', kind: 'switch',
    label: 'Output scaling',
    description: 'Upscales past your screen’s resolution and shrinks the picture back. Cleaner edges, higher GPU cost.',
  },
  {
    id: 'opti.OutputScaling.Multiplier', tool: 'optiscaler', tab: 'upscaling', kind: 'number', min: 0.5, max: 3, step: 0.1, unit: '×',
    label: 'Output scaling size', placeholder: '1.5', needs: 'opti.OutputScaling.Enabled',
    description: 'What it upscales to, for each side of the screen. Below 1 is less than the screen has.',
  },
  {
    id: 'opti.OutputScaling.Downscaler', tool: 'optiscaler', tab: 'upscaling', kind: 'choice', ownNames: true, needs: 'opti.OutputScaling.Enabled',
    choices: [['0', 'FSR 1'], ['1', 'Bicubic'], ['4', 'Lanczos3'], ['7', 'MAGIC']],
    label: 'Output scaling filter',
    description: 'What brings the picture back to the screen’s size. Auto is FSR 1.',
  },
  {
    id: 'mfg.mode', tool: 'mfg', tab: 'framegen', kind: 'choice', use: 'dlss', choices: [['on', 'On']],
    label: 'Dynamic multiplier',
    description: 'NVIDIA’s Dynamic MFG: the multiplier changes by itself to reach a frame rate, where card and driver allow it. The one chosen above then no longer counts.',
  },
  { ...target, id: 'mfg.dynamicTargetFrameRate', tool: 'mfg', needs: 'mfg.mode' },
  {
    id: 'mfg.dynamicMaxMultiplier', tool: 'mfg', tab: 'framegen', kind: 'number', min: 2, max: 6, step: 1, unit: '×', needs: 'mfg.mode',
    label: 'Highest multiplier', placeholder: 'Auto',
    description: 'The most the dynamic multiplier may use. Auto leaves it to the NVIDIA app.',
  },
  {
    id: 'mfg.dlssgPreset', tool: 'mfg', tab: 'framegen', kind: 'choice', use: 'dlss', ownNames: true, choices: [['1', 'A'], ['2', 'B'], ['3', 'C']],
    label: 'DLSS frame generation preset',
    description: 'Auto leaves it to the game or the driver. C is the performance one, where the DLSS version has it.',
  },
  {
    id: 'mfg.xemfgStreamline', tool: 'mfg', tab: 'framegen', kind: 'choice', use: 'xemfg-nvidia', choices: [['2', 'On']],
    label: 'XeMFG shows the frames itself',
    description: 'Needed on GeForce cards for the dynamic multiplier and MFG-Unlocker’s FPS limit. For borderless or windowed mode. Not yet tried with this game.',
  },
  {
    id: 'mfg.xemfgDynamic', tool: 'mfg', tab: 'framegen', kind: 'switch', use: 'xemfg-own-chain',
    label: 'Dynamic multiplier',
    description: 'The multiplier changes by itself to reach a frame rate, up to the one saved for XeMFG.',
  },
  { ...target, id: 'mfg.xemfgTargetFps', tool: 'mfg', needs: 'mfg.xemfgDynamic' },
  {
    id: 'mfg.xemfgRounding', tool: 'mfg', tab: 'framegen', kind: 'choice', needs: 'mfg.xemfgDynamic',
    choices: [['0', 'Stay under'], ['1', 'Closest'], ['2', 'Reach it']],
    label: 'Rounding',
    description: 'Which multiplier to take when none meets the target exactly. Auto is Closest.',
  },
  {
    id: 'mfg.xemfgAllow1x', tool: 'mfg', tab: 'framegen', kind: 'switch', needs: 'mfg.xemfgDynamic',
    label: 'Allow 1×',
    description: 'Lets the dynamic multiplier make no extra frames when the game is fast enough.',
  },
  {
    id: 'mfg.xemfgTargetAsCap', tool: 'mfg', tab: 'framegen', kind: 'switch', needs: 'mfg.xemfgDynamic',
    label: 'Target is also the cap',
    description: 'Holds the frame rate at the target instead of letting it go above.',
  },
  {
    id: 'mfg.latencyPacing', tool: 'mfg', tab: 'framegen', kind: 'choice', use: 'xemfg-own-chain', choices: [['2', 'Off']],
    label: 'Low-latency pacing',
    description: 'Moves the wait for the screen to before the game reads your input. Auto is on.',
  },
  {
    id: 'mfg.xemfgBlockHudless', tool: 'mfg', tab: 'framegen', kind: 'switch', use: 'xemfg',
    label: 'Generate the HUD too',
    description: 'XeMFG makes its frames from the whole picture, HUD included. Can smooth menus, but may distort text. Auto is off.',
  },
  { ...limit, id: 'mfg.reflexFrameLimitFps', tool: 'mfg', use: 'unlocker-limit' },
]
