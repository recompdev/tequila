import { I } from './preview-icons'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open, save } from '@tauri-apps/plugin-dialog'
import tequilaLogoUrl from './assets/tequila-logo.png'
import glassStageUrl from './assets/cinema-stage.jpg'
import classicStageUrl from './assets/cinema-stage-classic.jpg'
import { version as packageVersion } from '../package.json'
import { initLiquidGlass } from './liquid-glass'
import { GLASS, LOOKS, chooseLook, keptFromOtherLook, look, wearLook } from './look'
import { LAUNCHER_LANGUAGES, getLanguagePreference, readLanguagePreference, setLanguage, t, watchDom } from './i18n'
import { initPicker } from './picker/picker'
import { maxRtLoss } from './max-rt'
import { askAboutMaxRt } from './max-rt-dialog'
import { formatPlaytime, formatSessionElapsed, livePlaytime } from './playtime'
import { rebarNotice } from './rebar-notice'
import { CUSTOM_RES_BOUNDS, parseCustomResolution } from './custom-resolution'
import { createReleaseNotesPage } from './release-notes-page'
import { askBeforeReset } from './reset-dialog'
import { askForTestPassword } from './test-lock-dialog'
import { askBeforePrebuild } from './fast-stream-dialog'
import { allowsNative, parseResolution, presetMatches, recommendedPresetFor, upscalerModeChoices } from './preset'
import { asyncComputeNote, withoutAsyncOn } from './async-compute'
import { agreeMultiplier, optiscalerFollows } from './optiscaler-multiplier'
import { settleMultiplier, xemfgActive } from './xemfg-multiplier'
import { FG_MODES, expectedFrames, fgConflict, fgMaker, fgMakers, fgMode, makerChanges, modeChanges, mostFrames, optiscalerInput, optiscalerInputBlock, optiscalerMost, optiscalerNeeds, optiscalerOutput, optiscalerOutputBlock, takesGameFrames, timesOf } from './frame-gen'
import { nameOf, scrollFor } from './hold-place.js'
import { UI_SCALE_CHOICES, UI_SCALE_DEFAULT, UI_SCALE_KEY, uiScaleOf } from './ui-scale'
import type { FgMaker, FgMode, OptiCard, OptiInput, OptiOutput } from './frame-gen'
import { externalFields, externalUsed, xemfgOwnChain } from './external-settings'
import type { ExternalField, ExternalSettings, ExternalTool } from './external-settings'
import { MODEL_PAIRS, modelChange, modelNow } from './model-choice'
import { tabForKey } from './tab-keys.js'
import { foldSection, settingsLayout, tabKeys } from './settings-layout'
import {
  ANR_GET, ANR_NOT_INT8, ANR_ONE_MODEL, ANR_ONLY_ABOVE_4X,
  anrBlock, anrNotes, anrWanted, anrWithoutOptiscaler, runtimeNotes, settingCoupling,
} from './anr'
import { MAX_PERCENT, MIN_PERCENT, RENDER_SCALE_PRESETS, customScale, drawnSize, modeOfPercent, percentOfMode, scaleOfMode } from './render-scale'
import { logLevel } from './log-level'
import { playSignatureSplash } from './splash'
import { settingsExportName } from './settings-export'
import { measureFigures, runTime, runTotals, shownRun, statusPill, type FlickerRun, type FlickerStop } from './flicker-summary'
import { LENGTH_SCALES, minutes, presetOf, runnableScenes, scaledSeconds, SCENE_PRESETS, storedScale, storedScenes, toggledScenes, type FlickerScene } from './flicker-scenes'
import {
  advancedGroup,
  advancedGroups,
  autoCenterOptions,
  friendlyDescriptions,
  aspectRatios,
  gameTabLaunchFields,
  dualsenseFields,
  gameTabPathKeys,
  icons,
  isBinarySwitchDef,
  choiceLabels,
  choiceOrder,
  keybindGroups,
  launchFields,
  padBindActions,
  padBindButtons,
  pathFields,
  promptStyleOptions,
  autoResolution,
  resolutionAspect,
  resolutionForAspect,
  runtimeHighlights,
  segmentedTitleControls,
  settingsTabs,
  sprintModeOptions,
  soundTabFields,
  type LaunchFieldMeta,
  type LaunchOptions,
  type SegmentedOption,
} from './controls'
import { HOTKEYS, boundKeys, hotkeyProblem } from './hotkeys'
import { PAD_BUTTONS, chordProblem, createChordCapture, heldButtons, parseChord, toggleChordButton } from './pad-chord'
import { lostButtons, moreActions } from './pad-bindings'
import {
  applyThemeToDocument,
  buildThemeForPreset,
  contrastInkForHex,
  CORE_TOKEN_KEYS,
  detectActivePreset,
  formatCssTokensSnippet,
  getPreset,
  hasCustomTokenOverrides,
  isValidHex,
  normalizeHex,
  PALETTE_PRESETS,
  resolveEffectiveTokens,
  THEME_TOKENS,
} from './palette'
import type {
  AutoCenterMode,
  Bindings,
  BindingsPayload,
  Bootstrap as BaseBootstrap,
  Config as BaseConfig,
  Definition,
  DiscordRpcConfig,
  AudioOutput,
  DiscordRpcStatus,
  Hardware,
  LaunchCommandPreview,
  LiveTelemetry,
  LogFilter,
  LogLine,
  MfgStatus,
  PadBindings,
  NativeProgress,
  ClearedShaders,
  FastStreamCache,
  FastStreamKind,
  NativeState,
  Package,
  PathCheckState,
  Paths,
  Playtime,
  PresetId,
  ProblemReport,
  ProcessKind,
  ProcessStatus,
  PromptStyle,
  ReleaseEntry,
  ReleaseList,
  RuntimeProgress,
  SaveSource,
  SetupCheck,
  SettingsTab,
  ShaderStats,
  SprintMode,
  StoredLogLine,
  Tab,
  UpdateInfo,
  UpdateProgress,
  Values,
  VkImportOptions,
  VkImportReport as BaseImportReport,
  VkProfilePreview,
  TequilaImportOptions,
  TequilaImportReport as BaseTequilaImportReport,
  TequilaInstallPreview,
  SupportBundle,
} from './types'
import './theme.css'
import './style.css'
import './shell.css'
import './tequila-ui.css'
import './mods/mods.css'
import { createModsPage } from './mods/mods'
import './marketplace/marketplace.css'
import { watchIme } from './ime'
import { createMarketPage } from './marketplace/marketplace'
import { createJournalTab } from './journal-tab'
import './trophies/trophies.css'
import './release-notes.css'
import './picker/picker.css'
import { createTrophiesPage } from './trophies/trophies'
import { createSettingsSearch, SETTING_ROWS } from './settings-search'
import './debug-tab.css'
import glassCss from './glass.css?inline'
import changelog from '../../CHANGELOG.md?raw'
import { createDebugTab } from './debug-tab'
import { createVersionMenu, STALE_VERSIONS, versionMenuHtml } from './version-menu'

type Config = Omit<BaseConfig, 'launch'> & { launch: LaunchOptions }
type Bootstrap = Omit<BaseBootstrap, 'config' | 'defaultLaunch'> & { config: Config; defaultLaunch: LaunchOptions }
type VkImportReport = Omit<BaseImportReport, 'config'> & { config: Config }
type TequilaImportReport = Omit<BaseTequilaImportReport, 'config'> & { config: Config }

wearLook(glassCss)
const cinemaStageUrl = GLASS ? glassStageUrl : classicStageUrl
/** Where the versions, the updates and the launcher's own rows are. */
const VERSIONS_TAB: SettingsTab = GLASS ? 'launcher' : 'game'
const tabIcon = (name: 'play' | 'mods' | 'setup' | 'settings' | 'runtimes' | 'market' | 'trophies' | 'console') => GLASS ? I(name) : icons[name]
const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'Play', label: 'Play', icon: tabIcon('play') },
  { id: 'Mods', label: 'Mods', icon: tabIcon('mods') },
  { id: 'Setup', label: 'PC Setup', icon: tabIcon('setup') },
  { id: 'Settings', label: 'Settings', icon: tabIcon('settings') },
  { id: 'Runtimes', label: 'Runtimes', icon: tabIcon('runtimes') },
  { id: 'Marketplace', label: 'Marketplace', icon: tabIcon('market') },
  { id: 'Trophies', label: 'Trophies', icon: tabIcon('trophies') },
  { id: 'Console', label: 'Console', icon: tabIcon('console') },
]

const TITLE_CASE: Values = {
  default: 'Auto',
  borderless: 'Borderless',
  windowed: 'Windowed',
  centered: 'Centered',
  'screen edges': 'Screen edges',
  cutscenes: 'Cutscenes only',
  dlss: 'DLSS',
  fsr: 'FSR',
  xess: 'XeSS',
  anr: 'ANR',
  rcas: 'RCAS',
  cas: 'CAS',
  off: 'Off',
  on: 'On',
  pageup: 'Page Up',
  pagedown: 'Page Down',
  scrolllock: 'Scroll Lock',
  boost: 'Boost',
  hardware: 'Hardware',
  native: 'Native / DLAA (Experimental)',
  quality: 'Quality',
  balanced: 'Balanced',
  performance: 'Perf',
  'ultra quality': 'Ultra Quality (Experimental)',
  'ultra performance': 'Ultra Perf',
  '2x': '2×',
  '3x': '3×',
  '4x': '4×',
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  ultra: 'Ultra',
  full: 'Full',
}

const MAX_LOG_LINES = 8000
const app = document.querySelector<HTMLDivElement>('#app')!

/* Application State */
let boot: Bootstrap
let config: Config
let playtime: Playtime = {
  totalSeconds: 0,
  sessions: 0,
  lastPlayedAt: null,
  lastSessionSeconds: 0,
  activeSessionSeconds: null,
  sessionStartedAtMs: null,
}
let playtimeTimer: number | undefined
let tab: Tab = GLASS ? 'Home' : 'Play'
let hardware: Hardware | undefined
let values: Values = {}
/** The Resolution settings.ini has, which the game's menu writes; it counts while the launcher's is on Auto. */
let gameResolution: string | null = null
let definitions = new Map<string, Definition>()
let process: ProcessStatus | undefined
let starting = false
let stopping = false
let runtimeBusy = false
let clearingShaders = false
let clearingFastStream = false
let fastStream: FastStreamCache | undefined
/** The cache folder whose Fast-Stream Cache was measured last. */
let fastStreamOf: string | undefined
/** Whoever waits for the answer to the last look. */
let fastStreamAnswer: (() => void) | undefined
let runtimeLoading = false
let runtimeProgress: RuntimeProgress | undefined
let updateInfo: UpdateInfo | undefined
let updateChecking = false
/** "Allow dev updates" was switched during a check: its answer is dropped, and asked for again. */
let updateOutdated = false
let updateInstalling = false
let updateProgress: UpdateProgress | undefined
let updateDismissed = false
let releasesList: ReleaseEntry[] | null = null
let releasesLoading = false
let releasesError = ''
/** The list is the last known one, as GitHub did not answer. */
let releasesStale = false
/** The newer version of a list for which the updates were looked up once more. */
let recheckedFor = ''
let recheckedAt = 0
/** So often the launcher sees whether there is something new, and a check that failed is made again at most. */
const RENEW_MS = 5 * 60 * 1000
let selectedReleaseTag = ''
const versionMenu = createVersionMenu({
  installed: () => boot?.appVersion || packageVersion,
  // (The header is there before the settings.)
  allowDevUpdates: () => config?.launch.allowDevUpdates ?? false,
  locked: () => updateInstalling,
  pick: entry => void switchRelease(entry, true),
  showAll: () => void showAllVersions(),
  listed: list => onReleasesListed(list),
})
let autoPlayTriggered = false
let customResOpen = false
let customResDraftW: string | null = null
let customResDraftH: string | null = null
let customResError = ''
let reportBusy = false
let lastReportName = ''
let packages: Package[] = []
let runtimesChecked = false
let runtimeRequest = 0
let settingsRequest = 0
let hasSettingsBackup = false
/** The launch options as they were before "Reset all", while what it saved is still the last backup. */
let launchBeforeReset: LaunchOptions | null = null
let uiScaleBeforeReset = UI_SCALE_DEFAULT
let presetBusy = false
let ps5PresetValues: Values | null = null
let ps5RtPresetValues: Values | null = null
let configQueue: Promise<void> = Promise.resolve()
let settingsQueue: Promise<boolean> = Promise.resolve(true)
let pendingSettingWrites: Values = {}
let settingFlushTimer: number | undefined
let savingCount = 0
let saveFlashText = ''
let saveFlashTimer: number | undefined
let ready = false
let pathStates: Record<keyof Paths, PathCheckState> = {
  gameDir: { state: 'missing', detail: 'Checking…' },
  larpExe: { state: 'missing', detail: 'Checking…' },
  dataDir: { state: 'missing', detail: 'Checking…' },
  cacheDir: { state: 'missing', detail: 'Checking…' },
  fastStreamDir: { state: 'optional', detail: 'Default' },
  bindings: { state: 'optional', detail: 'Optional' },
}
type NoticeAction = { label: string; action: string; primary?: boolean }
let notice: { text: string; error: boolean; actions?: NoticeAction[]; title?: string; steps?: string[] } | undefined
let logLines: StoredLogLine[] = []
let logFilter: LogFilter = 'all'
let autoScroll = true
let search = ''
let settingsTab: SettingsTab = 'graphics'
let untestedOpen = false
/** The folds of the settings tabs that are open. */
const openFolds = new Set<string>()
let paletteOpen = false
let tokensOpen = false
let colorSaveTimer: number | undefined
let copyFeedbackTimer: number | undefined
let bindingsState: Bindings | undefined
let bindingsPath = ''
let bindingsExists = false
let bindingsLoading = false
let bindingsError: string | undefined
let bindingsSaveTimer: number | undefined
let capturingBind: { action: string; index: number | null } | null = null
let lookKeysOpen = false
/** What the controller's buttons do in Native. None until settings.ini was read. */
let padBindings: PadBindings | undefined
let padBindingsRequest = 0
let padBindsOpen = false

let telemetry: LiveTelemetry = { startedAt: null, fps: null, frameMs: null }
let shaderStats: ShaderStats = { translated: null, total: null, cached: null, pipelines: null }
let shaderPipelineSum = 0
let discordStatus: DiscordRpcStatus | undefined
/** A game runs that this launcher did not start, or had started before it was closed and opened again. */
let outsideGame = false
/** VIrage is bundled with test builds and can also be installed from Runtimes. */
let benchmarkAvailable = false
let benchmarkResult: string | null = null
/** The newest runs of Benchmark V2 (Experimental), the newest first. */
let flickerRuns: FlickerRun[] = []
/** The run whose stops are shown: undefined, the newest; null, none. */
let flickerChosen: string | null | undefined
/** A scene file of the player's own for the flicker test; null: the built-in one. */
let flickerScene: string | null = null
const FLICKER_SCENES_KEY = 'tequila.benchmarkScenes'
/** The scenes Benchmark v2 can run, and the ids of those chosen. */
let flickerScenes: FlickerScene[] = []
let flickerSelected = storedScenes(localStorage.getItem(FLICKER_SCENES_KEY))
const FLICKER_LENGTH_KEY = 'tequila.benchmarkLength'
let flickerLength = storedScale(localStorage.getItem(FLICKER_LENGTH_KEY))
/** Where the native engine would find MFGUnlocker.dll. */
let mfgStatus: MfgStatus | undefined
let mfgRequest = 0
let releasesAutoLoaded = false

/* ============================================================================
 * Utilities
 * ============================================================================ */

function el<T extends HTMLElement = HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[ch]!)
}

function displayToken(value: string): string {
  return TITLE_CASE[value] ?? value
}

function baseName(path: string): string {
  const clean = path.replace(/[\\/]+$/, '')
  return clean.split(/[\\/]/).pop() || clean
}

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return (bytes / 1024 ** 3).toFixed(1).replace(/\.0$/, '') + ' GiB'
  if (bytes >= 1024 ** 2) return (bytes / 1024 ** 2).toFixed(1).replace(/\.0$/, '') + ' MiB'
  if (bytes >= 1024) return Math.round(bytes / 1024) + ' KiB'
  return bytes + ' B'
}

function formatDuration(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000))
  const hours = Math.floor(totalSec / 3600)
  const mins = Math.floor((totalSec % 3600) / 60)
  const secs = totalSec % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return hours > 0 ? `${pad(hours)}:${pad(mins)}:${pad(secs)}` : `${pad(mins)}:${pad(secs)}`
}

/** Of the milliseconds since 1970 given, or of now. */
function formatTimestamp(at?: number): string {
  const d = at ? new Date(at) : new Date()
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
}

function compactGpuName(gpu: string | null | undefined): string {
  if (!gpu) return hardware ? 'No GPU reported' : 'Detecting…'
  return gpu
    .replace(/\bNVIDIA\s+GeForce\s+/i, '')
    .replace(/\bAMD\s+Radeon\s+/i, 'Radeon ')
    .replace(/\bIntel\(R\)\s+/i, 'Intel ')
    .replace(/\(TM\)|\(R\)/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

function isNvidiaGpu(): boolean {
  return !hardware?.gpu || /nvidia|geforce|rtx|gtx/i.test(hardware.gpu)
}

function optiscalerXefgVendor(): 'nvidia' | 'amd' | 'intel' | 'unknown' {
  switch (hardware?.vendorId) {
    case 0x10de: return 'nvidia'
    case 0x1002: return 'amd'
    case 0x8086: return 'intel'
    default: return 'unknown'
  }
}

function isAmdGpu(): boolean {
  return Boolean(hardware?.gpu && /\bamd\b|\bradeon\b/i.test(hardware.gpu))
}

/** AMD-only switches show as off on other cards; the saved choice is kept. */
function notForThisGpu(key: string): boolean {
  return (key === 'amdFoliageFix' || key === 'rdna2ShadowFix' || key === 'amdAgs') && Boolean(hardware?.gpu) && !isAmdGpu()
}

function isIntelGpu(): boolean {
  return Boolean(hardware?.gpu && /\bintel\b|\barc\b/i.test(hardware.gpu))
}

function isRtx50Gpu(): boolean {
  return Boolean(hardware?.gpu && /RTX\s*50\d\d/i.test(hardware.gpu))
}

/** What 3x and 4x of the native engine wait for on an RTX 40. */
type NativeMfg = 'found' | 'missing' | 'streamline' | 'off'

const nativeMfgTexts: Record<NativeMfg, string> = {
  found: 'MFGUnlocker.dll found: with the native engine, an RTX 40 can make 3× and 4×.',
  missing: 'MFGUnlocker.dll not found: with the native engine, an RTX 40 stays at 2×.',
  streamline: 'NVIDIA Streamline not found: MFGUnlocker.dll needs it.',
  off: 'MFG-Unlocker is off: with the native engine, an RTX 40 stays at 2×.',
}

/** That, or nothing where it is no question: an RTX 50 makes them by itself. */
function nativeMfg(): NativeMfg | undefined {
  if (!mfgStatus) return undefined
  if (!isNvidiaGpu() || isRtx50Gpu()) return undefined
  if (['fsr', 'xess', 'anr'].includes(settingValue('frame_generator'))) return undefined
  if (!mfgStatus.found) return 'missing'
  if (mfgStatus.streamline === false) return 'streamline'
  return config.launch.useMfgUnlocker ? 'found' : 'off'
}

/** XeMFG makes the frames of the next start: their number is MFG-Unlocker's affair, and Frame Generation stays at 2×. */
function xemfgCounts(): boolean {
  return xemfgActive(config.launch, settingValue('frame_generation'), settingValue('frame_generator'))
}

function xemfgCountText(): string {
  return isAmdGpu() || isIntelGpu()
    ? 'XeMFG is on: leave Frame Generation off and choose 2× to 6× in the Multiplier row or in the MFG-Unlocker menu (Backspace).'
    : 'XeMFG is on: keep Frame Generation at 2× and choose 2× to 6× in the Multiplier row or in the MFG-Unlocker menu (Backspace).'
}

/** Holds a saved 3× or 4× at 2× while XeMFG is on, and brings it back after. */
function settleXemfgMultiplier(): void {
  // (A running game has the file open for its own menu: what it chose there is settled when it has ended.)
  if (!config.paths.dataDir || process?.active) return
  const gen = settingValue('frame_generator')
  const chosen = settingValue('frame_generation')
  const kept = config.launch.fgBeforeXemfg
  const next = settleMultiplier({
    active: xemfgCounts(),
    chosen,
    kept,
    offered: gen !== 'fsr' && (gen !== 'xess' || isIntelGpu()),
  })
  if (next.kept !== kept) {
    config.launch.fgBeforeXemfg = next.kept
    void saveConfig().catch(() => undefined)
  }
  if (next.value === chosen) return
  values.frame_generation = pendingSettingWrites.frame_generation = next.value
  void flushSettingWrites()
  setNotice(next.change === 'held' ? xemfgCountText() : 'XeMFG is off: your Frame Generation choice from before is back.')
}

/** How many frames for a drawn one DLSS makes on this card in the mode chosen, 0 for none. */
function dlssMost(): number {
  if (!isNvidiaGpu()) return 0
  // (Past 4× DLSS goes by itself alone, and the native engine alone asks it to: `cap` in render/unlock.rs.)
  if (isRtx50Gpu()) {
    const unlocker = config.launch.useMfgUnlocker && !config.launch.optiscalerXefg && (!mfgStatus || mfgStatus.found)
    return config.launch.dlssInt8 === 'off' && !unlocker ? 6 : 4
  }
  // (The INT8 package makes its own with Intel's model, unlocker or not.)
  if (config.launch.dlssInt8 !== 'off' && config.launch.dlssInt8FgEngine === 'xess') return 4
  // (Before the answer is there, nothing is held against the player. DLSS INT8 does not load MFG-Unlocker.)
  const unlocked = config.launch.useMfgUnlocker && !config.launch.optiscalerXefg &&
    config.launch.dlssInt8 === 'off' &&
    (!mfgStatus || (mfgStatus.found && mfgStatus.streamline !== false))
  if (unlocked) return 4
  if (/RTX\s*[23]0\d\d/i.test(hardware?.gpu ?? '')) return 0
  return 2
}

/** What the two tools have in their own files, once it is known. */
let external: ExternalSettings | undefined
let externalRequest = 0

function externalNumber(id: string): number | null {
  const value = external?.values[id]
  return value === undefined ? null : Number(value)
}

/** Their own menus write the files too: read again whenever the page may show something old. */
async function refreshExternal(): Promise<void> {
  const request = ++externalRequest
  const next = await invoke<ExternalSettings>('external_settings', { config }).catch(() => undefined)
  if (!next || request !== externalRequest || JSON.stringify(next) === JSON.stringify(external)) return
  external = next
  if (tab === 'Play' || settingsTab === 'framegen' || settingsTab === 'upscaling') refreshSettingsViewPreservingFocus()
}

async function saveExternal(id: string, value: string): Promise<void> {
  const field = externalFields.find(f => f.id === id)
  const number = Number(value)
  if (field?.kind === 'number' && value !== 'default' && !(number >= field.min! && number <= field.max!)) {
    setNotice(t('{0}: enter a number from {1} to {2}.', t(field.label), field.min!, field.max!), true)
    refreshSettingsViewPreservingFocus()
    return
  }
  const request = ++externalRequest
  try {
    const next = await invoke<ExternalSettings>('save_external_setting', { config, id, value })
    if (request === externalRequest) external = next
    flashSaved(`Saved · ${field?.label ?? 'Multiplier'}`)
  } catch (error) {
    setNotice(error, true)
  }
  refreshSettingsViewPreservingFocus()
}

function optiCard(): OptiCard {
  return { nvidia: isNvidiaGpu(), gpu: hardware?.gpu ?? undefined, input: optiInput() }
}

/** What OptiScaler makes the frames from in the next start. */
function optiInput(): OptiInput {
  return optiscalerInput(config.launch.optiscalerFgInput, { nvidia: isNvidiaGpu() })
}

/** Whether OptiScaler's frames take the place of the game's own, which then has to be on. */
function optiTakesGameFrames(): boolean {
  return takesGameFrames({ nvidia: isNvidiaGpu(), input: optiInput() })
}

/** What makes the frames behind OptiScaler in the next start. */
function optiOutput(): OptiOutput {
  return optiscalerOutput(config.launch.optiscalerFgOutput, optiCard())
}

function optiOutputName(output: string): string {
  return launchFields.find(f => f.key === 'optiscalerFgOutput')?.choices?.find(([value]) => value === output)?.[1] ?? output
}

function optiInputName(input: string): string {
  return launchFields.find(f => f.key === 'optiscalerFgInput')?.choices?.find(([value]) => value === input)?.[1] ?? input
}

/** The inputs, those not to be had with the output and the card greyed out with the reason. */
function optiInputOptions(choices: readonly (readonly [string, string])[]): SegmentedOption[] {
  return choices.map(([value, label]) => {
    const why = optiscalerInputBlock(value as OptiInput, optiOutput(), optiCard())
    return { value, label, ...(why && { disabled: true, title: why }) }
  })
}

/** The outputs, those not to be had here greyed out with the reason. */
function optiOutputOptions(choices: readonly (readonly [string, string])[]): SegmentedOption[] {
  return choices.map(([value, label]) => {
    const why = optiscalerOutputBlock(value as OptiOutput, optiCard())
    return { value, label, ...(why && { disabled: true, title: why }) }
  })
}

function fgState() {
  return {
    launch: config.launch,
    frameGeneration: settingValue('frame_generation'),
    generator: settingValue('frame_generator'),
    nvidia: isNvidiaGpu(),
    intel: isIntelGpu(),
    streamline: mfgStatus?.streamline,
    gpu: hardware?.gpu ?? undefined,
    input: optiInput(),
    output: optiOutput(),
    f5: config.launch.optiscalerF5,
    dlss: dlssMost(),
    unlocker: external && {
      times: externalNumber('mfg.xemfgFrames'),
      // (Where the game's Streamline shows XeMFG's frames their number is fixed.)
      dynamic: external.values['mfg.xemfgDynamic'] === 'on' && xemfgOwnChain({ nvidia: isNvidiaGpu(), values: external.values }),
      target: externalNumber('mfg.xemfgTargetFps'),
      dlssDynamic: external.values['mfg.mode'] === 'on',
      dlssTarget: externalNumber('mfg.dynamicTargetFrameRate'),
      dlssFixed: externalNumber('mfg.fixed'),
    },
    optiscaler: external && {
      dynamic: external.values[isNvidiaGpu() ? 'opti.DLSSG.OverrideForceDMFG' : 'opti.DLSSG.ForceDMFG'] === 'on' &&
        (!isNvidiaGpu() || (isRtx50Gpu() && mfgStatus?.streamline !== false && optiInput() === 'nvngx' && optiOutput() !== 'fsr')),
      target: externalNumber('opti.DLSSG.FramerateTargetDMFG'),
    },
  }
}

/** Keeps Frame Generation and OptiScaler's multiplier alike, whichever of them was changed. */
function settleOptiscalerMultiplier(): void {
  if (!config.paths.dataDir || process?.active) return
  const { launch } = config
  const chosen = settingValue('frame_generation')
  const next = agreeMultiplier({
    active: optiscalerFollows(launch, settingValue('frame_generator'), optiTakesGameFrames()),
    chosen,
    multiplier: launch.optiscalerXefgMultiplier,
    agreed: launch.fgWithOptiscaler,
  })
  if (next.multiplier !== launch.optiscalerXefgMultiplier || next.agreed !== launch.fgWithOptiscaler) {
    launch.optiscalerXefgMultiplier = next.multiplier
    launch.fgWithOptiscaler = next.agreed
    void saveConfig().catch(() => undefined)
  }
  if (next.value === chosen) return
  values.frame_generation = pendingSettingWrites.frame_generation = next.value
  void flushSettingWrites()
}

function settleFrameCounts(): void {
  settleXemfgMultiplier()
  settleOptiscalerMultiplier()
}

/** The multiplier of the next start: the chosen one stays for an output that goes further. */
function optiscalerTimes(): number {
  return Math.min(config.launch.optiscalerXefgMultiplier || 2, optiscalerMost(fgState()))
}

/** OptiScaler's multipliers. Past the game's own 4× they need Streamline, where OptiScaler puts its count in. */
function optiscalerMultipliers(choices: readonly (readonly [string, string])[]): SegmentedOption[] {
  const output = optiOutput()
  const most = optiscalerMost(fgState())
  const title = output === 'fsr' ? 'AMD FSR FG makes 2× only.'
    : most === 2 && output === 'xess' ? 'With this FG Input more than 2× needs OptiScaler-F5: turn on Neural Rendering by OptiScaler-F5 under Upscaling.'
    : most === 2 ? 'NVIDIA DLSS FG makes 2× at most on this card here.'
    : 'Without NVIDIA Streamline, 4× is the most.'
  return choices.map(([value, label]) => ({ value, label, ...(Number(value) > most && { disabled: true, title }) }))
}

/** Off and the multipliers, those not to be had here greyed out with the reason. */
function frameGenerationOptions(): SegmentedOption[] {
  const state = fgState()
  const maker = fgMaker({ ...state, frameGeneration: '2x' })
  const most = maker === 'optiscaler' || maker === 'xemfg' ? 2 : mostFrames(maker, state)
  const title = maker === 'optiscaler' ? 'OptiScaler sets the multiplier: Settings, Frame generation.'
    : maker === 'xemfg' ? xemfgCountText()
    : maker === 'fsr' ? 'FSR Frame Generation supports 2× only.'
    : maker === 'xess' ? 'Intel XeSS Frame Generation runs at 2× on NVIDIA/AMD GPUs (3×/4× require Intel Arc).'
    : 'Not in this mode on your card. Choose another mode under Settings, Frame generation.'
  // Past 4× go ANR, and DLSS by itself on an RTX 50.
  const past4 = ['auto', 'dlss'].includes(maker) ? ANR_ONLY_ABOVE_4X : title
  return segmentedTitleControls.frame_generation.map(opt => {
    const times = timesOf(opt.value)
    return times > Math.max(most, 2) ? { ...opt, disabled: true, title: times > 4 ? past4 : title } : opt
  })
}

/** Why ANR cannot be chosen now, or ''. */
function anrBlocked(): string {
  return anrBlock(runtimesChecked ? packages.find(pkg => pkg.id === 'anr')?.status : undefined)
}

/** Why the next start leaves OptiScaler out because of ANR, or ''. */
function optiscalerLeftOut(input = optiInput()): string {
  return anrWithoutOptiscaler({
    nvidia: isNvidiaGpu(),
    input,
    upscaler: settingValue('upscaler'),
    generator: settingValue('frame_generator'),
    frameGeneration: settingValue('frame_generation'),
  })
}

/** The choices of Upscaler and Frame generator, with ANR as it can be taken now. */
function anrChoices(options: SegmentedOption[]): SegmentedOption[] {
  const block = anrBlocked()
  return options.map(opt => opt.value === 'anr' ? { ...opt, disabled: !!block, title: block || 'Experimental' } : opt)
}

/** Whether a row shows ANR as chosen: it then carries the Experimental mark. */
function rowHasAnr(key: string): boolean {
  const fg = settingValue('frame_generation')
  if (key === 'upscaler') return settingValue('upscaler') === 'anr'
  if (key === 'frame_generator') return settingValue('frame_generator') === 'anr'
  return key === 'frame_generation' && settingValue('frame_generator') === 'anr' && fg !== 'default' && fg !== 'off'
}

function larpRootDir(): string {
  return config.paths.larpExe.replace(/[\\/][^\\/]+$/, '')
}

function isBusyProcess(): boolean {
  return starting || clearingShaders || clearingFastStream || !!process?.active
}

function settingValue(key: string): string {
  return pendingSettingWrites[key] ?? values[key] ?? 'default'
}

function isTitleModified(key: string): boolean {
  return settingValue(key) !== 'default'
}

function isLaunchModified(key: keyof LaunchOptions): boolean {
  return config.launch[key] !== boot.defaultLaunch[key]
}

function isFieldModified(key: string): boolean {
  if (key === 'resolution') return config.launch.resolution !== boot.defaultLaunch.resolution
  const def = definitions.get(key)
  if (def && !def.launchOnly) return isTitleModified(key)
  return isLaunchModified(key as keyof LaunchOptions)
}

/** OptiScaler-F5 takes OptiScaler's place in its mode, and does Neural Rendering instead of Tequila. */
function f5Counts(): boolean {
  return config.launch.optiscalerXefg && config.launch.optiscalerF5
}

/** What of the chosen output's runtimes is not there. */
function optiscalerXefgStackState(): { checked: boolean; missingIds: string[] } {
  if (!runtimesChecked || packages.length === 0) return { checked: false, missingIds: [] }
  const ok = (id: string) => {
    const p = packages.find(pkg => pkg.id === id)
    return !!p && p.status !== 'Missing'
  }
  return { checked: true, missingIds: optiscalerRuntimes().filter(id => !ok(id)) }
}

function optiscalerRuntimes(): string[] {
  return optiscalerNeeds(optiOutput(), { nvidia: optiscalerXefgVendor() === 'nvidia', f5: f5Counts(), rtx50: isRtx50Gpu(), input: optiInput() })
}

function dlssFgStackState(): {
  checked: boolean
  dlssReady: boolean
  streamlineReady: boolean
  mfgReady: boolean
  xessPairReady: boolean
  /** The installed file is the one the Runtimes page brings, not an older one from before an update. */
  mfgCurrent: boolean
  missingIds: string[]
} {
  if (!runtimesChecked || packages.length === 0) {
    return { checked: false, dlssReady: false, streamlineReady: false, mfgReady: false, xessPairReady: false, mfgCurrent: false, missingIds: [] }
  }
  const ok = (id: string) => {
    const p = packages.find(pkg => pkg.id === id)
    return !!p && p.status !== 'Missing'
  }
  const dlssReady = ok('dlss')
  const streamlineReady = ok('streamline')
  const mfgReady = ok('mfg')
  const xessPairReady = mfgStatus?.xessPair ?? ok('xess')
  const mfgCurrent = packages.some(pkg => pkg.id === 'mfg' && pkg.status === 'Verified')
  const missingIds: string[] = []
  if (!dlssReady) missingIds.push('dlss')
  if (!streamlineReady) missingIds.push('streamline')
  if (!mfgReady) missingIds.push('mfg')
  if (!xessPairReady) missingIds.push('xess')
  return { checked: true, dlssReady, streamlineReady, mfgReady, xessPairReady, mfgCurrent, missingIds }
}

type DimState = { disabled: boolean; offHint?: string }

/** Contextual dimming rules inspired by Downhill Revived (`when` + `offHint`). */
function getFieldDimState(key: string): DimState {
  if (key === 'dsPhoneCalls' && config.launch.dsSpeaker !== 'all') {
    return { disabled: true, offHint: 'Set DualSense Speaker to All on first.' }
  }
  if (key === 'dsCarFeel' && !config.launch.dsTriggers) {
    return { disabled: true, offHint: 'Turn on DualSense Adaptive Triggers first.' }
  }

  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgOff = fg === 'default' || fg === 'off'
  const gen = settingValue('frame_generator')
  const anr = up === 'anr'

  if (anr) {
    if (['dlssPreset', 'dlss_preset', 'rrPreset', 'rr_preset'].includes(key)) return { disabled: true, offHint: ANR_ONE_MODEL }
    // (One that is on can still be switched off: OptiScaler and XeMFG wait for that.)
    if (key === 'dlssInt8' && config.launch.dlssInt8 === 'off') return { disabled: true, offHint: 'Only with DLSS.' }
    if (key === 'path_tracing' || key.startsWith('vipt')) return { disabled: true, offHint: 'Path Tracing works with DLSS only for now.' }
  }
  if (key === 'upscaler_mode' || key === 'upscaler_sharpening') {
    if (up === 'off') return { disabled: true, offHint: 'Only when Upscaler is enabled.' }
  }
  if (key === 'optiscalerF5') {
    if (!isNvidiaGpu() || (hardware?.gpu && !/RTX/i.test(hardware.gpu))) return { disabled: true, offHint: 'Needs a GeForce RTX card.' }
    if (!config.launch.optiscalerXefg) return { disabled: true, offHint: 'Choose OptiScaler under Frame generation first.' }
  }
  if ((key.startsWith('neural_rendering') || key.startsWith('nr_')) && f5Counts()) {
    return { disabled: true, offHint: 'OptiScaler-F5 does Neural Rendering now: press Insert while you play.' }
  }
  if (key === 'neural_rendering_scale' && !isNeuralRenderingOn(settingValue('neural_rendering'))) {
    return { disabled: true, offHint: 'Turn on Neural Rendering to change its resolution.' }
  }
  if (['reflex', 'frame_warp', 'frame_warp_reach'].includes(key) && !isNvidiaGpu()) {
    return { disabled: true, offHint: 'Needs an NVIDIA card.' }
  }
  if (key === 'frame_warp_reach' && settingValue('frame_warp') !== 'on') {
    return { disabled: true, offHint: 'Turn on Frame Warp to adjust its reach.' }
  }
  if (key === 'fineHair' && (!isNvidiaGpu() || anr || ['off', 'fsr', 'xess'].includes(up))) {
    return { disabled: true, offHint: 'Only with DLSS or DLAA on a GeForce RTX card.' }
  }
  if (key === 'dlss_preset' || key === 'rr_preset') return getFieldDimState(MODEL_PAIRS[key])
  if (key === 'dlssInt8' && config.launch.optiscalerXefg) {
    return { disabled: true, offHint: 'Disabled while OptiScaler + dlssg-to-xefg MFG is active.' }
  }
  if (key === 'dlssPreset' || key === 'rrPreset' || key === 'ray_reconstruction' || key === 'dlssInt8') {
    if (up === 'off' || up === 'fsr' || up === 'xess') {
      return { disabled: true, offHint: 'Only when Upscaler is set to DLSS or Auto.' }
    }
  }
  if (key === 'fgFillGaps' && (!isNvidiaGpu() || fgOff || ['fsr', 'xess', 'anr'].includes(gen) || config.launch.optiscalerXefg || xemfgCounts())) {
    return { disabled: true, offHint: 'Only with DLSS Frame Generation on a GeForce RTX card.' }
  }
  if (key === 'fsrFgMotion' && !(fgMode(config.launch) === 'normal' ? ['fsr', ...(isNvidiaGpu() ? [] : ['auto'])] : ['fsr']).includes(fgMaker(fgState()))) {
    return { disabled: true, offHint: 'Only used with AMD FSR frame generation.' }
  }
  if (key === 'rrWater' && (!isNvidiaGpu() || anr || ['off', 'fsr', 'xess'].includes(up) || !isRayReconstructionOn(settingValue('ray_reconstruction')))) {
    return { disabled: true, offHint: 'Only with DLSS Ray Reconstruction on a GeForce RTX card.' }
  }
  // (VIPT turns nothing on by itself and is not reset by what it needs: these are only hints.)
  const isVipt = key === 'vipt' || key === 'vipt_profile' || key === 'vipt_split'
  if (['path_tracing', 'standalone_rtao', 'vipt', 'vipt_profile', 'vipt_split', 'beer_rr', 'full_reflections', 'rtFarObjects'].includes(key) &&
      settingValue('ray_tracing') === 'off') {
    return { disabled: true, offHint: 'Turn on Ray Tracing first.' }
  }
  if (key === 'path_tracing' && !isNvidiaGpu()) {
    return { disabled: true, offHint: 'Requires DLSS Ray Reconstruction and DXR 1.1 hardware.' }
  }
  if (((key === 'beer_rr' && !anr) || isVipt) && !isNvidiaGpu()) {
    return { disabled: true, offHint: 'Needs a GeForce RTX card: it runs on DLSS Ray Reconstruction.' }
  }
  if (notForThisGpu(key)) {
    return { disabled: true, offHint: 'Only for AMD Radeon GPUs.' }
  }
  if (key === 'fsr_version' && (up === 'off' || up === 'dlss' || up === 'xess')) {
    return { disabled: true, offHint: 'Only when Upscaler is set to FSR or Auto.' }
  }
  if (key === 'upscaler_sharpener') {
    if (up === 'off' || up === 'fsr' || up === 'xess') {
      return { disabled: true, offHint: 'Only when Upscaler is set to DLSS or Auto (FSR/XeSS handle sharpening).' }
    }
    const sharp = settingValue('upscaler_sharpening')
    if (sharp === 'off') {
      return { disabled: true, offHint: 'Turn on Upscaler Sharpening above to choose RCAS or CAS.' }
    }
  }
  if (key === 'frame_generation' && expectedFrames(fgState()).maker === 'off') {
    return { disabled: true, offHint: 'Choose what makes the frames first.' }
  }
  if (key === 'mfgUnlocker' && fgMode(config.launch) !== 'mfg') {
    return { disabled: true, offHint: 'Only used in MFG mode.' }
  }
  if (key === 'frame_generator') {
    if (fgOff) return { disabled: true, offHint: 'Turn on Frame Generation above to choose DLSS, FSR, or XeSS.' }
  }
  if (key === 'asyncCompute' && config.launch.waterSparkles) {
    return { disabled: true, offHint: 'Off while the water sparkle workaround is active. Your saved preference is preserved.' }
  }
  if ((key === 'asyncCompute' || key === 'subrenderWorkers') && config.launch.cpuProfile !== 'custom') {
    return { disabled: true, offHint: 'Set by the CPU Profile. Choose Custom to change it.' }
  }
  if (key === 'dlssInt8FgEngine') {
    const int8 = getFieldDimState('dlssInt8')
    if (int8.disabled) return int8
    if (config.launch.dlssInt8 === 'off') return { disabled: true, offHint: 'Turn on DLSS INT8 Acceleration above to choose its engine.' }
    if (fgOff || gen === 'fsr' || gen === 'xess' || gen === 'anr') return { disabled: true, offHint: 'Only used with DLSS Frame Generation.' }
  }
  if (key === 'optiscalerXefg') {
    // (As with INT8: one that is on can still be switched off. Another input can be chosen inside the mode.)
    const leftOut = optiscalerLeftOut('nvngx')
    if (leftOut && !config.launch.optiscalerXefg) return { disabled: true, offHint: leftOut }
    if (config.launch.dlssInt8 !== 'off') return { disabled: true, offHint: 'Disabled while DLSS INT8 Acceleration is active.' }
    if (optiscalerXefgVendor() === 'unknown') return { disabled: true, offHint: 'Requires an NVIDIA, AMD, or Intel GPU with compatible Streamline runtimes.' }
  }
  if (key === 'optiscalerFgInput' || key === 'optiscalerFgOutput') {
    if (fgMode(config.launch) !== 'optiscaler') return { disabled: true, offHint: 'Only used in OptiScaler mode. Choose OptiScaler above.' }
    const leftOut = key === 'optiscalerFgInput' ? optiscalerLeftOut('nvngx') : optiscalerLeftOut()
    if (leftOut) return { disabled: true, offHint: leftOut }
  }
  if (key === 'optiscalerXefgMultiplier') {
    const opti = getFieldDimState('optiscalerXefg')
    if (opti.disabled) return opti
    const leftOut = optiscalerLeftOut()
    if (leftOut) return { disabled: true, offHint: leftOut }
    if (!config.launch.optiscalerXefg) return { disabled: true, offHint: 'Turn on OptiScaler + dlssg-to-xefg MFG above to choose the multiplier.' }
  }
  if (key === 'xemfgStandalone') {
    if (config.launch.optiscalerXefg) return { disabled: true, offHint: 'Disabled while OptiScaler + dlssg-to-xefg MFG is active.' }
    if (config.launch.dlssInt8 !== 'off') return { disabled: true, offHint: 'Not together with DLSS INT8. Choose XeSS as its frame generation engine instead.' }
    if (!fgOff && gen === 'anr') return { disabled: true, offHint: 'Turn off ANR Frame Generation to use XeMFG.' }
    if (!fgOff && (gen === 'fsr' || gen === 'xess')) return { disabled: true, offHint: 'Turn off FSR or XeSS Frame Generation to use XeMFG.' }
  }
  if (key === 'useMfgUnlocker') {
    if (config.launch.optiscalerXefg) return { disabled: true, offHint: 'Disabled while OptiScaler + dlssg-to-xefg MFG is active.' }
    // (XeMFG needs no Frame Generation of the game's.)
    if (fgOff && config.launch.xemfgStandalone) return { disabled: false }
    if (fgOff) return { disabled: true, offHint: 'Turn on Frame Generation above to use MFG-Unlocker.' }
    if (gen === 'fsr' || gen === 'xess' || gen === 'anr') return { disabled: true, offHint: 'Only used with DLSS Frame Generation.' }
  }
  if (key === 'fgCamera') {
    if (fgOff) return { disabled: true, offHint: 'Turn on Frame Generation above to change its camera.' }
    if (gen === 'fsr' || gen === 'xess' || gen === 'anr') return { disabled: true, offHint: 'Only used with DLSS Frame Generation.' }
  }
  return { disabled: false }
}

/** Why a row is greyed out, for the mouse that rests on it. */
function dimTitle(dim: DimState): string {
  return dim.disabled && dim.offHint ? ` title="${esc(dim.offHint)}"` : ''
}

/* ============================================================================
 * While a Game Runs
 *
 * The processor, the disk and the graphics card are the game's. The page then has no clock running, the styles stop
 * every animation (`data-game-running` on <html>), and what can wait is done once the game has ended. The launcher's
 * own game is told of by `process-status`; only one it did not start has to be looked for.
 * ============================================================================ */

function gameRuns(): boolean {
  return outsideGame || (!!process?.active && process.kind === 'play')
}

/** What waits for the end of the game, by name: of two alike the later one is done. */
const postponed = new Map<string, () => void>()

function whenIdle(name: string, work: () => void): void {
  if (gameRuns()) postponed.set(name, work)
  else work()
}

const timers = new Map<string, number>()

/** Repeats `work` every `pace` milliseconds for as long as it is wanted, and has no timer otherwise. */
function keepTimer(name: string, wanted: boolean, work: () => void, pace: number): void {
  const timer = timers.get(name)
  if (wanted === (timer !== undefined)) return
  if (wanted) {
    timers.set(name, window.setInterval(work, pace))
  } else {
    window.clearInterval(timer)
    timers.delete(name)
  }
}

/** Follows each change of what runs. */
function syncGameRunning(): void {
  const running = gameRuns()
  document.documentElement.dataset.gameRunning = String(running && !nativeProgress)
  updateLookButtons()
  keepTimer('idle', !running, idleTick, 2500)
  keepTimer('releases', !running, renewReleases, RENEW_MS)
  keepTimer('outside-game', outsideGame, () => void lookForGame(), 5000)
  keepTimer('shader-clock', !!process?.active && process.kind === 'shaders', updateShaderDrawer, 1000)
  if (running) return
  const waiting = [...postponed.values()]
  postponed.clear()
  for (const work of waiting) work()
}

/**
 * A release that comes out while the launcher is open shows up by itself. This may be called often: the list is kept
 * by src-tauri/src/notes_cache.rs, which knows when GitHub is to be asked again.
 */
function renewReleases(): void {
  if (document.hidden || gameRuns() || !boot) return
  void versionMenu.look()
}

function onReleasesListed(list: ReleaseList): void {
  if (releasesList && !releasesLoading) void loadReleases(false, true)
  if (!list.complete || updateChecking || updateInstalling || !config) return
  // The list tells of a newer version that the last check did not: the banner is for the check to show.
  const newer = list.releases.find(r => r.isNewer && (!r.candidate || config.launch.allowDevUpdates))
  if (!newer || newer.version === updateInfo?.latestVersion) return
  if (newer.version === recheckedFor && (updateInfo || Date.now() - recheckedAt < RENEW_MS)) return
  recheckedFor = newer.version
  recheckedAt = Date.now()
  void checkForUpdates(false)
}

let idleTicks = 0

/** settings.ini can change on the disk, and a game be started without the launcher. */
function idleTick(): void {
  if (document.hidden) return
  if (tab === 'Settings' || tab === 'Play') void refreshSettings()
  // (That game would be in front.)
  if (!document.hasFocus() && ++idleTicks % 4 === 0) void lookForGame()
}

async function lookForGame(): Promise<void> {
  if (process?.active) return
  const running = (await invoke<boolean>('game_running').catch(() => false)) === true
  if (process?.active || running === outsideGame) return
  outsideGame = running
  syncGameRunning()
  if (!running) void refreshSettings()
  updateChrome()
}

/* ============================================================================
 * Notices & Instant Auto-Save Persistence
 * ============================================================================ */

let noticeTimer: number | undefined
function isTransientNotice(): boolean {
  return GLASS && !!notice && !notice.error && !notice.actions?.length
}

function setNotice(text?: unknown, error = false, actions?: NoticeAction[]): void {
  window.clearTimeout(noticeTimer)
  notice = text === undefined || text === '' ? undefined : { text: error ? withAccessHint(String(text)) : String(text), error, actions }
  renderNotice()
  if (isTransientNotice()) {
    noticeTimer = window.setTimeout(() => setNotice(), 5000)
  }
}

/** Windows' "access denied" says nothing about what to do. */
function withAccessHint(text: string): string {
  if (!/os error 5(?!\d)|access is denied/i.test(text) || /antivirus/i.test(text)) return text
  return `${text} Close the game if it is running, check your antivirus exclusions, and verify folder permissions.`
}

/** The game's folder is for the player to choose, and links (AMD notice, driver page) are no fixes: those have buttons of their own. */
function isOwnFix(check: SetupCheck): boolean {
  return !!check.fix && !['gpu', 'driver', 'gamefiles'].includes(check.id)
}

/** The folder the notice shown offers. */
let gameFolderNear = ''

function gameFolderActions(check: SetupCheck): NoticeAction[] {
  gameFolderNear = check.folder ?? ''
  const near: NoticeAction[] = check.folder ? [{ label: 'Use the folder found', action: 'game-folder-near', primary: true }] : []
  return [...near, { label: 'Choose game folder', action: 'game-folder-pick', primary: !near.length }]
}

const CLASSIC_MIGRATION = 'This profile now uses Native. To keep playing with Classic, use Tequila 2.0.0-legacy.'
const getLegacy: NoticeAction = { label: 'Get 2.0.0-legacy', action: 'get-legacy' }

function showLaunchFailure(message: string): void {
  if (message.startsWith('The native version cannot start:')) {
    const actions = [getLegacy, { label: 'Open Logs Folder', action: 'open-logs' }]
    const rebar = rebarNotice(message)
    if (rebar) {
      window.clearTimeout(noticeTimer)
      notice = { ...rebar, error: true, actions }
      renderNotice()
    } else setNotice(message, true, actions)
    return
  }
  const refined = refineFailureNotice(message)
  setNotice(refined.text, true, refined.actions)
}

function refineFailureNotice(raw: string): { text: string; actions: NoticeAction[] } {
  const isPagefileOom = /os error 1455|virtual memory \/ pagefile|paging file is too small/i.test(raw)
  const isGpuReset = /0x887a000[567]|gpu driver reset|device removed|dxgi_error_device_/i.test(raw)
  const isVramOrOom = !isPagefileOom && /out of vram/i.test(raw)
  const missingFixes = setupChecks.filter(isOwnFix)
  const warnings = setupChecks.filter(c => (c.status === 'bad' || c.status === 'warn') && (!c.fix || c.id === 'gamefiles'))

  // The game stops on a file it lacks: which folder it looked in helps more than the assertion.
  const game = setupChecks.find(c => c.id === 'gamefiles')
  if (game?.status === 'bad' && /ttdb_graphics\.ttpf|appdata0\.rpf|\.rpf archive/i.test(raw)) {
    return { text: game.detail, actions: [...gameFolderActions(game), { label: 'Open PC Setup', action: 'notice-open-setup' }] }
  }

  const actions: NoticeAction[] = []
  if (missingFixes.length > 0) {
    actions.push({ label: `Apply missing fixes (${missingFixes.length})`, action: 'setup-apply-all', primary: true })
    actions.push({ label: 'Open PC Setup', action: 'notice-open-setup' })
  }

  if (isPagefileOom) {
    const pf = setupChecks.find(c => c.id === 'pagefile')
    if (pf?.fix) {
      return {
        text: `Windows ran out of virtual memory / pagefile (os error 1455): ${pf.detail} Click below to set your pagefile to System Managed, then restart Windows.`,
        actions: [
          { label: 'Set Pagefile to System Managed', action: 'setup-apply-all', primary: true },
          { label: 'Open PC Setup', action: 'notice-open-setup' },
          { label: 'Open Logs Folder', action: 'open-logs' },
        ],
      }
    }
    const detail = pf?.status === 'warn' ? ` ${pf.detail}` : ' Free up 20+ GB on your Windows drive (or add a pagefile on another SSD) and close browsers/heavy apps.'
    return {
      text: `Windows ran out of virtual memory / pagefile (os error 1455): Commit limit was exhausted.${detail}`,
      actions: [
        { label: 'Open PC Setup', action: 'notice-open-setup' },
        { label: 'Open Logs Folder', action: 'open-logs' },
      ],
    }
  }

  if (isGpuReset || /0xc0000409/i.test(raw)) {
    // Never infer a removal HRESULT, or replace a panic with memory advice.
    return {
      text: raw,
      actions: [
        { label: 'Open Logs Folder', action: 'open-logs', primary: true },
        { label: 'Open Graphics Settings', action: 'notice-open-graphics' },
      ],
    }
  }
  if (isVramOrOom) {
    const prefix = 'Out of video memory'

    if (missingFixes.length > 0) {
      const names = missingFixes.map(c => c.title).join(', ')
      return {
        text: `${prefix}: ${missingFixes.length} PC Setup ${missingFixes.length === 1 ? 'fix is' : 'fixes are'} not applied yet (${names}). Apply them below and try again.`,
        actions: [...actions, { label: 'Open Logs Folder', action: 'open-logs' }],
      }
    }

    // All PC Setup fixes are already applied — only suggest settings not yet lowered.
    const tips: string[] = []
    const tex = String(settingValue('texture_detail') ?? 'default').toLowerCase()
    if (tex === 'default' || tex === 'full' || tex === '0') tips.push('lower Texture Detail (-1 or -2)')
    const fg = String(settingValue('frame_generation') ?? 'off').toLowerCase()
    if (fg !== 'off' && fg !== 'default' && fg !== '0') tips.push('try Frame Generation Off')
    const mode = String(settingValue('upscaler_mode') ?? '').toLowerCase()
    if (mode === 'native' || mode === 'ultra quality' || mode === 'quality' || (customScale(mode) ?? 0) > 0.58) {
      tips.push('lower Upscaler Mode to Balanced or Performance')
    }
    if (config.launch.console === 'series-x') {
      tips.push('try Series S profile to cut VRAM usage')
    }
    if (warnings.length > 0) {
      tips.push(`check ${warnings.map(w => w.title).join(', ')} in PC Setup`)
    }
    tips.push('close browsers and overlays (Discord, GeForce Experience, RivaTuner)')

    const nextStep = tips.length > 0 ? `To reduce GPU memory pressure: ${tips.join('; ')}.` : ''
    return {
      text: `${prefix}: your PC Setup checks already pass. ${nextStep} If it keeps happening, share your logs from Open Logs Folder.`,
      actions: [
        { label: 'Open Graphics Settings', action: 'notice-open-graphics', primary: true },
        { label: 'Open Logs Folder', action: 'open-logs' },
      ],
    }
  }

  actions.push({ label: 'Open Logs Folder', action: 'open-logs' })
  return { text: raw, actions }
}

function renderNotice(): void {
  const banner = el('notice')
  const toast = el('status-toast')
  if (!banner) return
  const host = isTransientNotice() && toast ? toast : banner
  for (const node of [banner, toast]) {
    if (!node) continue
    node.hidden = !notice || node !== host
    if (node.hidden) node.replaceChildren()
  }
  if (!notice) return
  host.classList.toggle('error', notice.error)
  const actionsHtml = notice.actions?.length
    ? `<div class="notice-actions">${notice.actions
        .map(a => `<button type="button" class="btn sm${a.primary ? ' primary' : ''}" data-action="${esc(a.action)}"><span>${esc(a.label)}</span></button>`)
        .join('')}</div>`
    : ''
  const title = notice.title ? `<strong>${esc(notice.title)}</strong>` : ''
  const steps = notice.steps?.length ? `<ol>${notice.steps.map(step => `<li>${esc(step)}</li>`).join('')}</ol>` : ''
  host.innerHTML = `<div class="notice-body">${title}<span>${esc(notice.text)}</span>${steps}${actionsHtml}</div>
    <button type="button" class="notice-close" data-action="dismiss-notice" aria-label="Dismiss notice">${icons.close}</button>`
}

const DEV_MODE_TIP_KEY = 'tequila.devModeTipDismissed'
/** Kept here too, for where nothing can be stored. */
let devModeTipDismissed = false
try {
  devModeTipDismissed = localStorage.getItem(DEV_MODE_TIP_KEY) === '1'
} catch {
  // No storage: a dismissal lasts for this session only.
}

/** For NVIDIA cards with Windows' Developer Mode off, on the pages one starts from. */
function renderDevModeTip(): void {
  const host = el('devmode-tip')
  if (!host) return
  host.hidden = devModeTipDismissed || !hardware?.developerModeTip || (tab !== 'Play' && tab !== 'Setup')
  if (host.hidden || host.firstChild) return
  host.innerHTML = `<div class="notice-body"><strong>Reduce stutters on NVIDIA graphics</strong><span>Windows Developer Mode is off. Turning it on lets TEQUILA stop NVIDIA's background shader compiler from running while you play, which can reduce stutters. Restart the game afterwards.</span><div class="notice-actions"><button type="button" class="btn sm primary" data-action="open-developer-settings"><span>Open Developer Settings</span></button><button type="button" class="btn sm" data-action="dismiss-devmode-tip"><span>Dismiss</span></button></div></div>`
}

function dismissDevModeTip(): void {
  devModeTipDismissed = true
  try {
    localStorage.setItem(DEV_MODE_TIP_KEY, '1')
  } catch {
    // No storage: see above.
  }
  renderDevModeTip()
}

const SMT_TIP_KEY = 'tequila.smtTipDismissed'
/** Kept here too, for where nothing can be stored. */
let smtTipDismissed = false
try {
  smtTipDismissed = localStorage.getItem(SMT_TIP_KEY) === '1'
} catch {
  // No storage: a dismissal lasts for this session only.
}

/** For a Ryzen X3D that shows one thread to a core. Some players want it so: once dismissed it stays away. */
function renderSmtTip(): void {
  const host = el('smt-tip')
  if (!host) return
  const threads = hardware?.smtTip
  host.hidden = smtTipDismissed || !threads || (tab !== 'Play' && tab !== 'Setup')
  if (host.hidden || !threads) return
  // Anew each time: the language may have changed on the Settings page.
  host.innerHTML = `<div class="notice-body"><strong>SMT may be disabled</strong><span>${esc(t('Windows reports {0} cores and {1} logical processors. If you experience stuttering, check SMT and motherboard gaming presets such as X3D Turbo Mode in your BIOS.', threads.cores, threads.logical))}</span><div class="notice-actions"><button type="button" class="btn sm" data-action="dismiss-smt-tip"><span>Dismiss</span></button></div></div>`
}

function dismissSmtTip(): void {
  smtTipDismissed = true
  try {
    localStorage.setItem(SMT_TIP_KEY, '1')
  } catch {
    // No storage: see above.
  }
  renderSmtTip()
}

const UPSCALING_CALLOUT_DISMISS_KEY = 'tequila:dismissedUpscalingCallout'
let upscalingCalloutDismissedGpu = ''
try {
  upscalingCalloutDismissedGpu = localStorage.getItem(UPSCALING_CALLOUT_DISMISS_KEY) ?? ''
} catch {
  // No storage: lasts for this session only.
}

function upscalingCalloutGpuKey(): string {
  return hardware?.gpu?.trim() || 'default'
}

function isUpscalingCalloutDismissed(): boolean {
  return upscalingCalloutDismissedGpu === upscalingCalloutGpuKey()
}

function dismissUpscalingCallout(): void {
  upscalingCalloutDismissedGpu = upscalingCalloutGpuKey()
  try {
    localStorage.setItem(UPSCALING_CALLOUT_DISMISS_KEY, upscalingCalloutDismissedGpu)
  } catch {
    // No storage: session only.
  }
  refreshSettingsViewPreservingFocus()
}

/** The player may have switched it on while the launcher was not in front. */
async function refreshDevModeTip(): Promise<void> {
  if (devModeTipDismissed || !hardware?.developerModeTip) return
  if ((await invoke<boolean | null>('developer_mode').catch(() => null)) !== true) return
  hardware.developerModeTip = false
  renderDevModeTip()
}

function flashSaved(label: string): void {
  saveFlashText = label
  window.clearTimeout(saveFlashTimer)
  updateSyncPill()
  saveFlashTimer = window.setTimeout(() => {
    saveFlashText = ''
    updateSyncPill()
  }, 2400)
}

function updateSyncPill(): void {
  const pill = el('settings-sync-pill')
  if (!pill) return
  if (savingCount > 0) {
    pill.classList.add('is-busy')
    pill.innerHTML = `<span class="dot live"></span><span>Saving…</span>`
  } else if (saveFlashText) {
    pill.classList.remove('is-busy')
    pill.innerHTML = `<span class="dot ok"></span><span>${esc(saveFlashText)}</span>`
  } else {
    pill.classList.remove('is-busy')
    pill.innerHTML = `<span class="dot ok"></span><span>Auto-saved</span>`
  }
  pill.classList.toggle('is-flash', savingCount === 0 && !!saveFlashText)
  pill.title = 'Changes save automatically'
}

function saveConfig(flashLabel?: string): Promise<void> {
  const snapshot = structuredClone(config)
  savingCount++
  updateSyncPill()
  const write = configQueue.then(async () => {
    const warning = await invoke<string | null>('save_config', { config: snapshot })
    if (warning) setNotice(warning, true)
  })
  configQueue = write
    .then(() => {
      if (flashLabel) flashSaved(`Saved · ${flashLabel}`)
    })
    .catch(error => setNotice(error, true))
    .finally(() => {
      savingCount = Math.max(0, savingCount - 1)
      updateSyncPill()
    })
  return write
}

// Carry failures through the current batch so a preset never replaces unsaved edits.
function queueSettingsWrite(write: (previousSaved: boolean) => Promise<void>): Promise<boolean> {
  savingCount++
  settingsRequest++
  updateSyncPill()
  const queued = settingsQueue
    .then(async previousSaved => {
      await write(previousSaved)
      return previousSaved
    })
    .catch(error => {
      setNotice(error, true)
      return false
    })
    .then(saved => {
      savingCount--
      updateSyncPill()
      if (settingsQueue === queued) {
        settingsQueue = Promise.resolve(true)
        if (!saved) void refreshSettings()
      }
      return saved
    })
  settingsQueue = queued
  return queued
}

function flushSettingWrites(flashLabel?: string): Promise<boolean> {
  window.clearTimeout(settingFlushTimer)
  settingFlushTimer = undefined
  const batch = { ...pendingSettingWrites }
  const keys = Object.keys(batch)
  if (!keys.length) return settingsQueue
  pendingSettingWrites = {}

  if (!config.paths.dataDir) {
    setNotice('Configure Data Directory in Settings → Game & Paths to save settings.ini.', true)
    return Promise.resolve(false)
  }

  const dataDir = config.paths.dataDir
  return queueSettingsWrite(async () => {
    values = await invoke<Values>('save_settings', { dataDir, changes: batch })
    if (flashLabel) flashSaved(`Saved · ${flashLabel}`)
  })
}

/** On, or "force on" (never paused for low memory). */
const isRayReconstructionOn = (value: string | undefined): boolean => value === 'on' || value === 'force on'
/** On, or "force on" (skips VRAM, guardrail and backoff pauses). */
const isNeuralRenderingOn = (value: string | undefined): boolean => value === 'on' || value === 'force on'

function saveTitleSetting(key: string, nextValue: string, label?: string, debounceMs = 0): void {
  // The switch of 0.8.0 (Force Ray Reconstruction) is a choice of this setting now: the choice counts alone.
  if (key === 'ray_reconstruction' && config.launch.rrForce) {
    config.launch.rrForce = false
    void saveConfig().catch(() => undefined)
  }
  // (Worked out from what was saved before this change.)
  const coupled = settingCoupling(key, nextValue, settingValue, {
    nvidia: isNvidiaGpu(),
    intel: isIntelGpu(),
    dlss: dlssMost(),
  })
  if (nextValue === 'default') delete values[key]
  else values[key] = nextValue
  pendingSettingWrites[key] = nextValue
  // Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
  for (const [other, value] of Object.entries(coupled)) values[other] = pendingSettingWrites[other] = value

  const readable = label ?? definitions.get(key)?.label ?? key
  const valLabel = key === 'audio_device'
    ? keepAudioDeviceName(nextValue)
    : SLIDER_KEYS.has(key) ? formatSliderReadout(key, nextValue).text
    : nextValue === 'default' ? 'Auto'
    : key === 'upscaler_mode' && customScale(nextValue) !== null ? `${percentOfMode(nextValue)}%`
    : formatChoiceLabel(nextValue)
  const flashMsg = `${readable}: ${valLabel}`

  if (debounceMs > 0) {
    window.clearTimeout(settingFlushTimer)
    settingFlushTimer = window.setTimeout(() => {
      void flushSettingWrites(flashMsg)
    }, debounceMs)
  } else {
    void flushSettingWrites(flashMsg)
  }

  settleFrameCounts()

  if (key === 'upscaler' || key === 'upscaler_mode' || key === 'texture_detail') {
    scheduleSetupRefresh()
  }
}

function scheduleColorSave(): void {
  window.clearTimeout(colorSaveTimer)
  colorSaveTimer = window.setTimeout(() => {
    void saveConfig().catch(() => undefined)
  }, 220)
}

/* ============================================================================
 * Live Process Log Parsing (FPS & Shader Prep Counters)
 * ============================================================================ */

function resetLiveMetrics(kind: ProcessKind): void {
  telemetry = { startedAt: Date.now(), fps: null, frameMs: null }
  nativePreparation = null
  if (kind === 'shaders') {
    shaderStats = { translated: null, total: null, cached: null, pipelines: null }
    shaderPipelineSum = 0
  }
}

/** How far a native start is with what it makes before play (apps/larp/src/native/window.rs). */
let nativePreparation: { step: string; steps: string; percent: number } | null = null
let nativeProgress: NativeProgress | null = null
let nativeActionSent: 'play' | 'quit' | null = null

/** That, while there is no game yet; nothing once all of it is made. */
function preparationNow(): typeof nativePreparation {
  const now = process?.active && process.message === NATIVE_STARTING ? nativePreparation : null
  return now && (now.percent < 100 || now.step !== now.steps) ? now : null
}

/** Takes from a line what the page shows of it, and says whether there was any. */
function ingestLogMetrics(line: LogLine): boolean {
  const text = line.text
  if (process?.active && process.kind === 'play') {
    const step = text.match(/^PROGRESS \d+\/\d+ .*\(step (\d+) of (\d+)\), (\d+) %/)
    if (step) {
      nativePreparation = { step: step[1], steps: step[2], percent: Number(step[3]) }
      return true
    }
    const fpsMatch = text.match(/\b(\d+(?:\.\d+)?)\s*fps(?:,\s*(\d+(?:\.\d+)?)\s*ms\/frame)?/i)
    if (fpsMatch) {
      const fps = Number.parseFloat(fpsMatch[1])
      if (Number.isFinite(fps)) telemetry.fps = fps
      if (fpsMatch[2]) {
        const ms = Number.parseFloat(fpsMatch[2])
        if (Number.isFinite(ms)) telemetry.frameMs = ms
      }
    }
    return !!fpsMatch
  }

  if (process?.active && process.kind === 'shaders') {
    let changed = false
    const prog = text.match(/PROGRESS\s+(\d+)\/(\d+)/i)
    if (prog) {
      shaderStats.translated = Number.parseInt(prog[1], 10)
      shaderStats.total = Number.parseInt(prog[2], 10)
      changed = true
    }
    const progs = text.match(/programs\s+(\d+)\s+translated\s+of\s+(\d+)/i)
    if (progs) {
      shaderStats.translated = Number.parseInt(progs[1], 10)
      shaderStats.total = Number.parseInt(progs[2], 10)
      changed = true
    }
    const cachedKv = text.match(/(?:cached|cache\s*hits?)[=:\s]+(\d+)/i)
    if (cachedKv) {
      shaderStats.cached = Number.parseInt(cachedKv[1], 10)
      changed = true
    } else {
      const dups = text.match(/containers\s+\d+\s+\((\d+)\s+duplicates?\s+skipped\)/i)
      if (dups) {
        shaderStats.cached = Number.parseInt(dups[1], 10)
        changed = true
      }
    }
    const pipeKv = text.match(/pipelines[=:\s]+(\d+)/i)
    if (pipeKv) {
      shaderStats.pipelines = Number.parseInt(pipeKv[1], 10)
      changed = true
    } else {
      const dxilPipe = text.match(/(\d+)\s+pipelines\b/i)
      if (dxilPipe) {
        shaderPipelineSum += Number.parseInt(dxilPipe[1], 10)
        shaderStats.pipelines = shaderPipelineSum
        changed = true
      }
    }
    return changed
  }
  return false
}

/** Draws what new lines have changed: once, however many came. */
function updateLiveFigures(): void {
  updateTopbarLiveChip()
  updateHeroLiveReadout()
  updateShaderDrawer()
  updateNativePrepDrawer()
}

/** Behind a game the page gets no new lines (src-tauri/src/process.rs): the last frame rate would stay there for hours. */
function dropFrameRate(): void {
  telemetry.fps = telemetry.frameMs = null
}

/** The time of day in the player's own way of writing it. */
function clockTime(at: number): string {
  return new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}

/** When this game began. (How long it has run would need a clock that runs beside it.) */
function playingSince(): string {
  if (!process?.gameRunning) return NATIVE_STARTING
  return telemetry.startedAt ? `Playing since ${clockTime(telemetry.startedAt)}` : 'Game running'
}

/* ============================================================================
 * Chrome, Navigation & Live Indicator Updates
 * ============================================================================ */

/** What the runner says of a native Play (src-tauri/src/process.rs). */
const NATIVE_STARTING = 'Starting the native version'

const CLEAR_SHADERS_HINT = 'Delete the compiled shaders and pipelines. Saves, settings and mods are kept.'
const PREPARE_SHADERS_HINT = 'Convert the game\'s shaders and build native pipelines ahead of play'
const FAST_STREAM_HINT =
  'Streams textures straight from your SSD with DirectStorage + fast LZ4 unpacking as you play (Native PC), keeping the GPU free for rendering and path tracing. No upfront wait before Play — reduces driving stutters and speeds up texture loading. Pick a size cap and optional SSD drive; turns off automatically when texture mods are active.'
const PREBUILD_HINT =
  'Fills the cache now instead of while you play. Optional: you can also play right away. Cancel and resume anytime.'

function getPageTitleHtml(): string {
  if (tab === 'Setup') return t('PC <b>Setup</b>')
  if (tab === 'Notes') return 'Release notes'
  if (tab !== 'Play') return esc(tab)
  if (gameRuns()) return 'Playing'
  if (process?.active && process.kind === 'shaders') return t('Preparing <b>shaders</b>')
  if (process?.active && process.kind === 'prebuildFastStream') return t('Pre-building Fast-Stream Cache')
  if (!ready) return t('Set up <b>TEQUILA</b>')
  return t('Ready to <b>play</b>')
}

function getTopbarSubtitle(): string {
  switch (tab) {
    case 'Home': return ''
    case 'Play':
      return ready
        ? `TEQUILA v${boot?.appVersion ?? ''} · Quick settings save automatically and apply when the game starts.`
        : 'Two steps: point TEQUILA at the game and at tequila.exe. Everything else is set up for you.'
    case 'Setup':
      return 'Checks your PC for the usual causes of crashes and low FPS, and fixes them in one click.'
    case 'Settings':
      return 'Synced with settings.ini and the launcher config. Changes save automatically and apply the next time the game starts.'
    case 'Runtimes': {
      const verified = standardRuntimes().filter(p => p.status === 'Verified').length
      return runtimesChecked
        ? `${verified} / ${standardRuntimes().length} verified · SHA-256`
        : 'Standard and optional runtimes'
    }
    case 'Mods':
      return 'Manage packages, dependencies and launch collections.'
    case 'Marketplace':
      return 'Mods from the sources you add: install them and keep them up to date.'
    case 'Trophies':
      return 'Every trophy of the game, and how far you are.'
    case 'Console':
      return `${logLines.length.toLocaleString()} lines captured`
    case 'Notes':
      return 'What each version of TEQUILA brought.'
  }
}

function updateTopbarLiveChip(): void {
  const chip = el('topbar-live-chip')
  if (!chip) return
  if (process?.active) {
    chip.hidden = false
    const label = el('topbar-live-label')
    if (label) {
      if (process.kind === 'play') {
        const fpsPart = telemetry.fps != null ? ` · ${telemetry.fps.toFixed(0)} FPS` : ''
        // (The first native start makes its files for some time before there is a game.)
        const making = preparationNow()
        label.textContent = nativeProgress
          ? `${nativeProgress.title} · ${nativeProgress.indeterminate ? '…' : `${nativeProgress.percent}%`}`
          : making
            ? `Preparing the native version: step ${making.step} of ${making.steps}, ${making.percent}%`
            : process.message === NATIVE_STARTING ? NATIVE_STARTING : `${playingSince()}${fpsPart}`
      } else if (process.kind === 'shaders') {
        if (nativeProgress) {
          label.textContent = `${nativeProgress.title} · ${nativeProgress.indeterminate ? '…' : `${nativeProgress.percent}%`}`
        } else {
          const pct =
            process.done != null && process.total != null && process.total > 0
              ? ` ${Math.round((Math.min(process.done, process.total) / process.total) * 100)}%`
              : ''
          label.textContent = `Shaders${pct}`
        }
      } else if (process.kind === 'prebuildFastStream') {
        label.textContent = nativeProgress && !nativeProgress.indeterminate
          ? `${nativeProgress.title} · ${nativeProgress.percent}%`
          : 'Pre-building Fast-Stream Cache'
      } else {
        label.textContent = 'NV Profile…'
      }
    }
  } else if (runtimeBusy) {
    chip.hidden = false
    const label = el('topbar-live-label')
    if (label) label.textContent = runtimeProgress?.message ? `Installing · ${runtimeProgress.message}` : 'Installing runtimes…'
  } else {
    chip.hidden = true
  }
}

function updatePaletteTrigger(): void {
  const active = detectActivePreset(config.theme)
  const custom = hasCustomTokenOverrides(config.theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(config.theme)
  const nameEl = el('palette-trigger-name')
  const swatchesEl = el('palette-trigger-swatches')
  if (nameEl) nameEl.textContent = custom ? `${preset.name} (Custom)` : preset.name
  if (swatchesEl) {
    swatchesEl.innerHTML = [resolved.bg, resolved.surface, resolved.accent]
      .map(c => `<span class="swatch-dot" style="background:${c}"></span>`)
      .join('')
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.theme-chip[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === active && !custom))
  }
}

function updateChrome(): void {
  el('app-frame')?.setAttribute('data-tab', tab)
  updateBenchmark()
  updateFlickerTest()
  for (const btn of document.querySelectorAll<HTMLButtonElement>(GLASS ? '.preview-header [data-tab]' : '[data-tab]')) {
    const selected = btn.dataset.tab === tab
    btn.setAttribute('aria-selected', String(selected))
    // (The Release notes have no tab of their own: the first one is the way into the row then.)
    btn.tabIndex = selected || (tab === 'Notes' && btn.id === 'tab-Play') ? 0 : -1
  }
  drawNotesButton()

  const runtimesBadge = el('nav-badge-runtimes')
  if (runtimesBadge) {
    const missing = standardRuntimes().filter(p => p.status !== 'Verified').length
    if (!runtimesChecked || packages.length === 0 || missing === 0) {
      runtimesBadge.hidden = true
    } else {
      runtimesBadge.hidden = false
      runtimesBadge.textContent = String(missing)
    }
  }

  updateMarketBadge()

  const consoleDot = el('nav-dot-console')
  if (consoleDot) consoleDot.hidden = !process?.active

  const statusDot = el('rail-status-dot')
  const statusText = el('rail-status-text')
  if (statusDot && statusText) {
    statusDot.className = 'dot'
    if (stopping) {
      statusDot.classList.add('warn')
      statusText.textContent = 'Stopping…'
    } else if (process?.active) {
      statusDot.classList.add('live')
      if (process.kind === 'play') {
        const making = preparationNow()
        statusText.textContent = nativeProgress
          ? `Preparing · ${nativeProgress.indeterminate ? '…' : `${nativeProgress.percent}%`}`
          : making ? `Preparing · ${making.percent}%` : playingSince()
      } else if (process.kind === 'shaders') {
        if (nativeProgress) {
          statusText.textContent = `Preparing · ${nativeProgress.indeterminate ? '…' : `${nativeProgress.percent}%`}`
        } else {
          const pct =
            process.done != null && process.total != null && process.total > 0
              ? ` · ${Math.round((Math.min(process.done, process.total) / process.total) * 100)}%`
              : ''
          statusText.textContent = `Shaders${pct}`
        }
      } else if (process.kind === 'prebuildFastStream') {
        statusText.textContent = `Preparing · ${nativeProgress && !nativeProgress.indeterminate ? `${nativeProgress.percent}%` : '…'}`
      } else {
        statusText.textContent = 'NV Profile…'
      }
    } else if (starting) {
      statusDot.classList.add('live')
      statusText.textContent = 'Starting…'
    } else if (updateInstalling) {
      statusDot.classList.add('live')
      statusText.textContent = 'Updating…'
    } else if (runtimeBusy) {
      statusDot.classList.add('live')
      statusText.textContent = 'Installing…'
    } else if (clearingShaders || clearingFastStream) {
      statusDot.classList.add('live')
      statusText.textContent = 'Clearing…'
    } else if (outsideGame) {
      statusDot.classList.add('live')
      statusText.textContent = 'Game running'
    } else if (process?.failed) {
      statusDot.classList.add('danger')
      statusText.textContent = 'Last run failed'
    } else if (ready) {
      statusDot.classList.add('ok')
      statusText.textContent = 'Ready to play'
    } else {
      statusDot.classList.add('warn')
      statusText.textContent = 'Setup required'
    }
  }

  const titleEl = el('topbar-title')
  const metaEl = el('topbar-meta')
  const engineLine = el('glass-engine')
  if(engineLine)engineLine.textContent='Native renderer'
  const consoleLine=el('glass-console')
  if(consoleLine)consoleLine.textContent=config.launch.console==='series-x'?'Series X':'Series S'
  const profile = el('play-profile')
  if(profile && profile.dataset.name!==activeName()){
    profile.innerHTML=profileTrigger(true)
    profile.dataset.name=activeName()
  }
  refreshOverview()
  if (titleEl) titleEl.innerHTML = tab === 'Mods' ? 'Mod Manager' : getPageTitleHtml()
  if (metaEl) metaEl.textContent = getTopbarSubtitle()
  updateTopbarLiveChip()
  updatePaletteTrigger()

  const quickLaunch = el<HTMLButtonElement>('topbar-launch')
  if (quickLaunch) {
    const isRunning = !!process?.active
    const label = isRunning
      ? stopping
        ? process?.kind === 'play' ? 'Stopping…' : 'Canceling…'
        : process?.kind === 'play' ? 'Stop' : 'Cancel'
      : starting
        ? 'Starting…'
        : 'Play'
    quickLaunch.innerHTML = `${isRunning ? icons.stop : icons.play}<span>${label}</span>`
    quickLaunch.classList.toggle('is-running', isRunning)
    quickLaunch.disabled = stopping || starting || clearingShaders || clearingFastStream || runtimeBusy || updateInstalling || (!isRunning && !ready)
    quickLaunch.title = !isRunning && !ready ? 'Finish setup on the Play page first' : ''
  }

  updateHeroButtons()
  updateShaderDrawer()
  updateNativePrepDrawer()
  updateSyncPill()
  drawUpdateUi()

  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-process]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || !config.paths.larpExe
    if (btn.dataset.process === 'shaders') {
      btn.title = PREPARE_SHADERS_HINT
    }
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="clear-shaders-ask"]')) {
    btn.disabled = clearShadersDisabled()
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="clear-fast-stream-ask"]')) {
    btn.disabled = clearShadersDisabled()
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="prebuild-fast-stream-ask"]')) {
    btn.hidden = !mayPrebuild()
    btn.disabled = prebuildDisabled()
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-runtime]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || btn.dataset.unavailable === 'true'
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="install-dlss-fg"], [data-action="install-optiscaler-xefg"]')) {
    btn.disabled = isBusyProcess() || runtimeBusy || updateInstalling || !config.paths.larpExe
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.share-settings button, .ps5-pill, .ps5-undo')) {
    btn.disabled = btn.dataset.action === 'export-settings' ? exportSettingsDisabled() : presetDisabled()
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="replay-intro"]')) {
    btn.disabled = gameRuns()
  }
  updateLookButtons()
  updateResetButtons()
}

/* ============================================================================
 * Shared Control Renderers (Clean Flat Hairline Rows)
 * ============================================================================ */

function formatChoiceLabel(value: string): string {
  if (choiceLabels[value]) return choiceLabels[value]
  if (TITLE_CASE[value]) return TITLE_CASE[value]
  if (/^\d+x\d+$/.test(value)) return value.replace('x', '×')
  return value.charAt(0).toUpperCase() + value.slice(1)
}

function renderSegmentedHtml(
  kind: 'setting' | 'option',
  key: string,
  current: string,
  options: SegmentedOption[],
  disabled = false,
): string {
  return `<div class="segmented" role="radiogroup" aria-label="${esc(key)}">${options
    .map(opt => {
      const pressed = opt.matches ? opt.matches.includes(current) : current === opt.value
      const isDisabled = disabled || Boolean(opt.disabled)
      const titleAttr = opt.title ? ` title="${esc(opt.title)}"` : ''
      return `<button type="button" class="seg-btn" data-seg-kind="${kind}" data-seg-key="${esc(key)}" data-seg-value="${esc(opt.value)}" aria-pressed="${pressed}"${titleAttr}${isDisabled ? ' disabled' : ''}>${esc(opt.label)}</button>`
    })
    .join('')}</div>`
}

/** A frame cap: the usual rates as buttons, and beside them a field with the number, whichever of the two it came from. */
function renderCapHtml(
  kind: 'setting' | 'option',
  key: string,
  current: string,
  options: SegmentedOption[],
  id: string,
  label: string,
  disabled = false,
): string {
  return `<div class="cap-control">
      ${renderSegmentedHtml(kind, key, current, options, disabled)}
      <div class="num-wrap has-unit">
        <input id="${esc(id)}" class="input" type="number" data-${kind}="${esc(key)}" value="${/^\d+$/.test(current) ? current : ''}"
          min="10" max="1000" step="1" placeholder="10–1000" aria-label="${esc(label)}"${disabled ? ' disabled' : ''}>
        <span class="num-unit">FPS</span>
      </div>
    </div>`
}

const SLIDER_KEYS = new Set([
  'upscaler_sharpening',
  'gamma',
  'audio_volume',
  'color_temperature',
  'darkening_strength',
  'yellow_filter',
  'first_person_fov',
  'third_person_fov',
  'nr_intensity',
  'nr_structure',
  'nr_tone',
  'nr_color_tone',
  'neural_rendering_scale',
])

/** A slider: the part before its handle is as long as `pct` says. */
function rangeHtml(pct: number, attributes: string): string {
  return GLASS
    ? `<span class="rangeTrack" style="--p:${pct}%"><input type="range" ${attributes}><i aria-hidden="true"></i></span>`
    : `<input type="range" ${attributes} style="--fill:${pct}%">`
}

function fillRange(slider: HTMLInputElement, pct: number): void {
  if (GLASS) slider.parentElement?.style.setProperty('--p', `${pct}%`)
  else slider.style.setProperty('--fill', `${pct}%`)
}

function formatSliderReadout(
  key: string,
  val: string,
): { text: string; isDefault: boolean; index: number; min: number; max: number; pct: number } {
  if (key === 'upscaler_sharpening') {
    const steps = ['off', '0.1', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '1']
    if (val === 'default') return { text: 'Auto (0.2)', isDefault: true, index: 2, min: 0, max: 10, pct: 20 }
    if (val === 'off') return { text: 'Off', isDefault: false, index: 0, min: 0, max: 10, pct: 0 }
    const idx = Math.max(0, steps.indexOf(val))
    const numeric = Number.parseFloat(val)
    return {
      text: Number.isFinite(numeric) ? numeric.toFixed(1) : val,
      isDefault: false,
      index: idx,
      min: 0,
      max: 10,
      pct: (idx / 10) * 100,
    }
  }
  if (key === 'audio_volume') {
    const percent = val === 'default' ? 100 : Math.min(100, Math.max(0, Number.parseInt(val, 10) || 0))
    return { text: `${percent}%`, isDefault: percent === 100, index: Math.round(percent / 5), min: 0, max: 20, pct: percent }
  }
  if (key === 'color_temperature') {
    if (val === 'default' || val === '0%') return { text: '0%', isDefault: val === 'default', index: 100, min: 0, max: 200, pct: 50 }
    const parsed = Number.parseInt(val, 10)
    const clamped = Number.isFinite(parsed) ? Math.min(100, Math.max(-100, parsed)) : 0
    return {
      text: clamped > 0 ? `+${clamped}%` : `${clamped}%`,
      isDefault: false,
      index: clamped + 100,
      min: 0,
      max: 200,
      pct: ((clamped + 100) / 200) * 100,
    }
  }
  if (key === 'darkening_strength') {
    // One stop left of 0% is Auto (custom). The file may also hold a fraction or -1, typed by hand.
    const parsed = val.endsWith('%') ? Number.parseFloat(val) : Number.parseFloat(val) * 100
    if (!(parsed >= 0)) return { text: 'Auto (Custom)', isDefault: true, index: -1, min: -1, max: 100, pct: 0 }
    const percent = Math.min(100, Math.round(parsed))
    return { text: `${percent}%`, isDefault: false, index: percent, min: -1, max: 100, pct: ((percent + 1) / 101) * 100 }
  }
  if (key === 'first_person_fov' || key === 'third_person_fov') {
    // Where the mark stands while the game's own angle is kept; behind the player that is about 84.
    const usual = key === 'third_person_fov' ? 84 : 90
    if (val === 'default') return { text: t('Auto (Game)'), isDefault: true, index: usual, min: 70, max: 120, pct: ((usual - 70) / 50) * 100 }
    const parsed = Number.parseInt(val, 10)
    const clamped = Number.isFinite(parsed) ? Math.min(120, Math.max(70, parsed)) : usual
    return { text: `${clamped}°`, isDefault: false, index: clamped, min: 70, max: 120, pct: ((clamped - 70) / 50) * 100 }
  }
  if (key === 'yellow_filter' || key === 'nr_intensity' || key === 'nr_structure' || key === 'nr_tone' || key === 'nr_color_tone') {
    const defPct = key === 'nr_tone' ? 0 : 100
    if (val === 'default') {
      return { text: `Auto (${defPct}%)`, isDefault: true, index: Math.round(defPct / 5), min: 0, max: 20, pct: defPct }
    }
    const parsed = Number.parseInt(val, 10)
    const clamped = Number.isFinite(parsed) ? Math.min(100, Math.max(0, parsed)) : defPct
    return { text: `${clamped}%`, isDefault: false, index: Math.round(clamped / 5), min: 0, max: 20, pct: clamped }
  }
  if (key === 'neural_rendering_scale') {
    // As the game reads it: 75% or 0.75, and its default for anything but 25% to 100% in steps of 5%.
    const parsed = val.endsWith('%') ? Number.parseFloat(val) : Math.round(Number.parseFloat(val) * 100)
    const percent = parsed >= 25 && parsed <= 100 && parsed % 5 === 0 ? parsed : 70
    const name = { 50: 'Performance', 60: 'Balanced', 70: 'Quality' }[percent]
    return { text: name ? `${percent}% ${t(name)}` : `${percent}%`, isDefault: percent === 70, index: Math.round(percent / 5), min: 5, max: 20, pct: ((percent - 25) / 75) * 100 }
  }
  if (val === 'default') {
    return { text: 'Auto (2.40)', isDefault: true, index: 15, min: 0, max: 30, pct: 50 }
  }
  const num = Number.parseInt(val, 10)
  const clamped = Number.isFinite(num) ? Math.min(30, Math.max(0, num)) : 15
  const gammaVal = (clamped * 0.0533 + 1.6).toFixed(2)
  return {
    text: `${clamped} · ${gammaVal}γ`,
    isDefault: false,
    index: clamped,
    min: 0,
    max: 30,
    pct: (clamped / 30) * 100,
  }
}

function isPresetResolution(value: string): boolean {
  return value === 'default' || resolutionChoices().includes(value)
}

function currentCustomResInputs(current: string): [string, string] {
  const match = /^(\d+)x(\d+)$/.exec(current)
  const baseW = match ? match[1] : String(hardware?.displayWidth ?? 1920)
  const baseH = match ? match[2] : String(hardware?.displayHeight ?? 1080)
  return [customResDraftW ?? baseW, customResDraftH ?? baseH]
}

function renderCustomResolutionControlsHtml(current: string, disabled = false): string {
  const isCustomSaved = !isPresetResolution(current)
  if (!customResOpen && !isCustomSaved) return ''
  const [wVal, hVal] = currentCustomResInputs(current)
  const dis = disabled ? ' disabled' : ''
  return `
    <div class="custom-res-inline">
      <input type="text" inputmode="numeric" class="input custom-res-input" data-custom-res="w"
        value="${esc(wVal)}" placeholder="Width" aria-label="Custom resolution width"
        autocomplete="off" spellcheck="false"${dis}>
      <span class="custom-res-sep" aria-hidden="true">×</span>
      <input type="text" inputmode="numeric" class="input custom-res-input" data-custom-res="h"
        value="${esc(hVal)}" placeholder="Height" aria-label="Custom resolution height"
        autocomplete="off" spellcheck="false"${dis}>
      <button type="button" class="btn sm primary" data-action="apply-custom-res"${dis}>Apply</button>
      <span class="custom-res-hint">Even numbers, ${CUSTOM_RES_BOUNDS.minWidth}–${CUSTOM_RES_BOUNDS.maxWidth} × ${CUSTOM_RES_BOUNDS.minHeight}–${CUSTOM_RES_BOUNDS.maxHeight}</span>
      ${customResError ? `<span class="pad-chord-warning custom-res-error" role="alert">${esc(customResError)}</span>` : ''}
    </div>`
}

function applyCustomResolution(): void {
  const [wVal, hVal] = currentCustomResInputs(config.launch.resolution)
  const parsed = parseCustomResolution(wVal, hVal)
  if ('error' in parsed) {
    customResError = parsed.error
    refreshSettingsViewPreservingFocus()
    return
  }
  customResError = ''
  customResDraftW = null
  customResDraftH = null
  customResOpen = !isPresetResolution(parsed.value)
  setLaunchOptionValue('resolution', parsed.value)
}

function renderResolutionSelectHtml(id: string, disabled = false): string {
  const current = config.launch.resolution
  const isCustomSaved = !isPresetResolution(current)
  const showCustom = customResOpen || isCustomSaved
  const customLabel = isCustomSaved ? t('Custom ({0})…', formatChoiceLabel(current)) : 'Custom…'
  return `
    <div class="resolution-control-stack">
      <div class="select-wrap">
        <select id="${id}" class="select-native" data-option="resolution"${disabled ? ' disabled' : ''}>
          <option value="default"${current === 'default' && !customResOpen ? ' selected' : ''}>${esc(autoResolutionLabel())}</option>
          ${resolutionOptionsHtml(resolutionChoices(), showCustom ? '' : current)}
          <option value="custom"${showCustom ? ' selected' : ''}${isCustomSaved ? ' data-no-i18n' : ''}>${esc(customLabel)}</option>
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>
      ${renderCustomResolutionControlsHtml(current, disabled)}
    </div>`
}

/** Sizes under their shape, that of the chosen one first. */
function resolutionOptionsHtml(choices: readonly string[], current: string): string {
  const option = (size: string) => `<option value="${esc(size)}"${current === size ? ' selected' : ''}>${esc(formatChoiceLabel(size))}</option>`
  const chosen = resolutionAspect(current)
  const order = chosen ? [chosen, ...aspectRatios.filter(a => a !== chosen)] : aspectRatios
  return order
    .map(aspect => ({ aspect, sizes: choices.filter(size => resolutionAspect(size) === aspect) }))
    .filter(group => group.sizes.length)
    .map(group => `<optgroup label="${group.aspect}">${group.sizes.map(option).join('')}</optgroup>`)
    .join('')
}

/** The Resolution asked of the game: the launcher's, else the one chosen in the game's menu. */
function askedResolution(): string {
  const { resolution } = config.launch
  return resolution === 'default' ? gameResolution ?? resolution : resolution
}

/** Auto and the size it stands for: the one chosen in the game's menu, else by this screen. */
function autoResolutionLabel(): string {
  const size = autoResolution(config.launch, hardware, gameResolution, resolutionChoices())
  return size ? `Auto (${formatChoiceLabel(size)})` : 'Auto (Desktop)'
}

function resolutionChoices(): readonly string[] {
  return definitions.get('resolution')?.choices ?? ['1920x1080', '1280x720']
}

/** Picks a Resolution by its shape; only the Resolution is saved. */
function renderAspectRatioRow(): string {
  const current = resolutionAspect(config.launch.resolution) ?? 'default'
  return `
    <div class="setting-row" data-row-key="aspectRatio">
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="option-aspectRatio">Aspect ratio</label>
        </div>
        <p class="setting-desc">Shape of the picture. Sets Resolution to the largest size of that shape that fits your screen. For ultrawide in a window, also set Window mode to Windowed.</p>
      </div>
      <div class="setting-control-cell wide">
        <div class="select-wrap">
          <select id="option-aspectRatio" class="select-native" data-option="aspectRatio">
            ${['default', ...aspectRatios].map(a => `<option value="${a}"${current === a ? ' selected' : ''}>${a === 'default' ? 'Auto' : a}</option>`).join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>
      </div>
    </div>`
}

/** A setting's choices as this console and card can take them. The saved one is never changed for that: the game falls back by itself. */
function choicesFor(key: string, choices: string[]): string[] {
  if (key === 'upscaler_mode') {
    const { console: profile, ultrawide } = config.launch
    const resolution = askedResolution()
    return upscalerModeChoices(choices, settingValue(key), allowsNative(profile, resolution, settingValue('upscaler'), isNvidiaGpu(), ultrawide, isAmdGpu()))
  }
  const order = choiceOrder[key]
  if (!order) return choices
  const ordered = order.filter(choice => choices.includes(choice))
  return [...ordered, ...choices.filter(choice => !ordered.includes(choice))]
}

function customModeOption(mode: string): [string, string][] {
  return customScale(mode) === null ? [] : [[mode, t('Custom ({0})', `${percentOfMode(mode)}%`)]]
}

/** The line above the slider: the share of the output's width, and the sizes it comes to. */
function renderScaleReadout(mode: string): { share: string; name: string; sizes: string; note: string } {
  const { console: profile, ultrawide } = config.launch
  const resolution = askedResolution()
  const upscaler = settingValue('upscaler')
  if (upscaler === 'off') {
    return { share: '—', name: '', sizes: '', note: t("Upscaler is off: the game's own upscaler sets the size. Choose DLSS, FSR or XeSS to set it here.") }
  }
  const preset = RENDER_SCALE_PRESETS.find(p => p.mode === mode)
  const share = `${percentOfMode(mode)}%`
  const name = mode === 'default' ? t('Auto (Quality)') : preset ? t(formatChoiceLabel(mode)) : t('Custom')
  const output = parseResolution(config.launch.resolution) ?? parseResolution(autoResolution(config.launch, hardware, gameResolution, resolutionChoices()) ?? '')
  if (!output) return { share, name, sizes: '', note: '' }
  const nvidia = isNvidiaGpu()
  const drawn = drawnSize(output, scaleOfMode(mode), {
    // (Native draws whole lines for FSR and ANR at full size too.)
    dlss: nvidia && (upscaler === 'dlss' || upscaler === 'default') ||
      (upscaler === 'fsr' || upscaler === 'anr' || upscaler === 'default'),
    seriesS: profile === 'series-s',
    nativeAllowed: allowsNative(profile, resolution, upscaler, nvidia, ultrawide, isAmdGpu()),
  })
  const note = drawn.held
    ? t('The game draws less than asked here: Series S or the widest size it can light.')
    : ''
  return { share, name, sizes: `${drawn.width}×${drawn.height} → ${output.width}×${output.height}`, note }
}

/** Fine adjustment of the upscaler's render scale, directly under its mode. */
function renderRenderScaleRow(dim: DimState): string {
  const mode = settingValue('upscaler_mode')
  const off = settingValue('upscaler') === 'off'
  const disabled = off || dim.disabled ? ' disabled' : ''
  const percent = percentOfMode(mode)
  const at = (value: number) => (value - MIN_PERCENT) / (MAX_PERCENT - MIN_PERCENT)
  const view = renderScaleReadout(mode)
  const { console: profile, ultrawide } = config.launch
  const resolution = askedResolution()
  const native = allowsNative(profile, resolution, settingValue('upscaler'), isNvidiaGpu(), ultrawide, isAmdGpu())
  const ticks = RENDER_SCALE_PRESETS.map(p => {
    const unavailable = p.mode === 'native' && !native && mode !== 'native'
    return `<button type="button" class="scale-tick" style="--at:${at(p.percent)}" data-seg-kind="setting" data-seg-key="upscaler_mode" data-seg-value="${esc(p.mode)}"
      aria-pressed="${mode === p.mode}" title="${esc(`${t(formatChoiceLabel(p.mode))} ${p.percent}%`)}" aria-label="${esc(`${t(formatChoiceLabel(p.mode))} ${p.percent}%`)}"${unavailable ? ' disabled' : disabled}>${p.tick}</button>`
  }).join('')
  return `
    <div class="setting-row render-scale-row ${isTitleModified('upscaler_mode') ? 'is-modified' : ''} ${off || dim.disabled ? 'is-dimmed' : ''}" data-row-key="renderScale">
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="setting-render-scale">Render scale</label>
          <span class="mod-dot" title="Modified from default"></span>
        </div>
        <p class="setting-desc">Share of the output width the upscaler draws from. Drag for any value, or pick a mark for a preset.</p>
      </div>
      <div class="setting-control-cell wide">
        <button type="button" class="btn sm icon-only ghost revert-btn" data-revert-kind="setting" data-revert-key="upscaler_mode"
          title="Reset Render scale" aria-label="Reset Render scale"${disabled}>${icons.revert}</button>
        <div class="render-scale">
          ${GLASS ? '' : `<div class="render-scale-readout" data-no-i18n>
            <strong id="render-scale-share">${esc(view.share)}</strong>
            <span id="render-scale-name">${esc(view.name)}</span>
            <span class="render-scale-sizes" id="render-scale-sizes">${esc(view.sizes)}</span>
          </div>`}
          ${rangeHtml(at(percent) * 100, `id="setting-render-scale" class="slider-input ${mode === 'default' ? 'is-default' : ''}" data-render-scale
            min="${MIN_PERCENT}" max="${MAX_PERCENT}" step="1" value="${percent}"
            aria-valuetext="${esc([view.share, view.name, view.sizes].filter(Boolean).join(', '))}"${disabled}`)}
          ${GLASS ? `<input type="text" id="render-scale-share" data-no-i18n data-range-value inputmode="numeric" maxlength="8"
            aria-label="Render scale" value="${esc(view.share)}"${disabled}>` : ''}
          <div class="scale-ticks" data-no-i18n>${ticks}</div>
          <p class="render-scale-note" id="render-scale-note" data-no-i18n>${esc(view.note)}</p>
        </div>
      </div>
    </div>`
}

/** While the slider is dragged: what it would save, shown; saved when it is let go. */
function previewRenderScale(slider: HTMLInputElement): void {
  const mode = modeOfPercent(Number(slider.value))
  previewScaleCaption(mode)
  const view = renderScaleReadout(mode)
  for (const part of ['share', 'name', 'sizes', 'note'] as const) {
    const node = el(`render-scale-${part}`)
    if (node instanceof HTMLInputElement) node.value = view[part]
    else if (node) node.textContent = view[part]
  }
  fillRange(slider, ((Number(slider.value) - MIN_PERCENT) / (MAX_PERCENT - MIN_PERCENT)) * 100)
  slider.classList.remove('is-default')
  slider.setAttribute('aria-valuetext', [view.share, view.name, view.sizes].filter(Boolean).join(', '))
}

function renderUpscalerModeSelectHtml(id: string, disabled = false): string {
  const def = definitions.get('upscaler_mode')
  const choices = choicesFor('upscaler_mode', def?.choices ?? ['native', 'ultra quality', 'quality', 'balanced', 'performance', 'ultra performance'])
  const current = settingValue('upscaler_mode')
  const opts: [string, string][] = [
    ['default', 'Auto'],
    ...choices.map(c => [c, formatChoiceLabel(c)] as [string, string]),
    ...customModeOption(current),
  ]
  return `
    <div class="select-wrap">
      <select id="${id}" class="select-native" data-setting="upscaler_mode"${disabled ? ' disabled' : ''}>
        ${opts.map(([v, l]) => `<option value="${esc(v)}"${current === v ? ' selected' : ''}>${esc(l)}</option>`).join('')}
      </select>
      <span class="select-chevron">${icons.chevron}</span>
    </div>`
}

/* ============================================================================
 * PLAY VIEW (First-Run 2-Step Setup OR Ready Quick-Launch + Quick Graphics)
 * ============================================================================ */

// The Play/Stop button lives in the footer (updateChrome); the Play page only shows live stats.
function updateHeroFastStream(): void {
  const wrap = el('hero-fast-stream')
  const select = el<HTMLSelectElement>('hero-fast-stream-mode')
  const folderBtn = el<HTMLButtonElement>('hero-fast-stream-folder')
  const prebuildBtn = el<HTMLButtonElement>('hero-fast-stream-prebuild')
  const folderLabel = el('hero-fast-stream-folder-label')
  if (!wrap || !select) return

  const mode = config.launch.gdeflateCacheMode
  const active = mode !== 'off'
  const busy = isBusyProcess() || runtimeBusy || updateInstalling

  select.value = mode
  select.disabled = busy
  wrap.classList.toggle('is-active', active)
  if (prebuildBtn) {
    prebuildBtn.hidden = !mayPrebuild()
    prebuildBtn.disabled = prebuildDisabled()
  }

  if (folderBtn && folderLabel) {
    folderBtn.hidden = !active
    folderBtn.disabled = busy
    const custom = config.paths.fastStreamDir.trim()
    const drive = custom ? custom.replace(/[/\\]+$/, '') : ''
    const shortName = drive ? (drive.length <= 22 ? drive : `${drive.slice(0, 3)}…\\${baseName(drive)}`) : 'Default SSD'
    folderLabel.textContent = shortName
    folderLabel.toggleAttribute('data-no-i18n', Boolean(drive))
    folderBtn.title = drive
      ? `${drive} — Click to change Fast-Stream Cache SSD folder`
      : 'Choose SSD folder for Fast-Stream Cache'
  }
}

function updateHeroButtons(): void {
  updateHeroLiveReadout()
  updateHeroFastStream()
}

function updateHeroLiveReadout(): void {
  const box = el('hero-telemetry')
  if (!box) return
  const show = !!process?.gameRunning && !nativeProgress
  box.hidden = !show
  if (!show) return

  const sinceEl = el('telemetry-since')
  const sessionEl = el('telemetry-session')
  const totalEl = el('telemetry-total-playtime')
  const fpsEl = el('telemetry-fps')
  const msEl = el('telemetry-ms')
  const showPlaytime = isPlaytimeVisible()
  const live = livePlaytime(playtime)
  if (sinceEl) sinceEl.textContent = telemetry.startedAt ? clockTime(telemetry.startedAt) : '—'
  const sessionStat = sessionEl?.closest<HTMLElement>('.live-stat')
  if (sessionStat) sessionStat.hidden = !showPlaytime
  if (sessionEl) {
    sessionEl.textContent = showPlaytime && live.sessionSeconds != null ? formatSessionElapsed(live.sessionSeconds) : '—'
  }
  const totalStat = totalEl?.closest<HTMLElement>('.live-stat')
  if (totalStat) totalStat.hidden = !showPlaytime
  if (totalEl) totalEl.textContent = showPlaytime ? formatPlaytime(live.totalSeconds) : '—'
  if (fpsEl) {
    fpsEl.innerHTML = telemetry.fps != null ? `${telemetry.fps.toFixed(1)}<small>fps</small>` : '—'
  }
  if (msEl) {
    msEl.innerHTML = telemetry.frameMs != null ? `${telemetry.frameMs.toFixed(1)}<small>ms</small>` : '—'
  }
}

function isPlaytimeVisible(): boolean {
  return config?.showPlaytime !== false
}

function playtimeTooltip(data: Playtime, sessionSeconds: number | null): string {
  const parts: string[] = []
  if (data.sessions > 0) {
    parts.push(`${data.sessions} ${data.sessions === 1 ? 'session' : 'sessions'}`)
  }
  if (sessionSeconds != null) {
    parts.push(`Current session: ${formatSessionElapsed(sessionSeconds)}`)
  } else if (data.lastSessionSeconds > 0) {
    parts.push(`Last session: ${formatPlaytime(data.lastSessionSeconds)}`)
  }
  return parts.length > 0 ? parts.join(' · ') : 'Tracks time spent in-game (excludes shader prep and benchmarks)'
}

function updatePlaytimeUi(): void {
  const showPlaytime = isPlaytimeVisible()
  const live = livePlaytime(playtime)
  const hero = el('hero-playtime')
  if (hero) {
    hero.hidden = !showPlaytime
    const val = el('hero-playtime-val')
    const liveWrap = el('hero-playtime-live-wrap')
    const liveVal = el('hero-playtime-live')
    if (showPlaytime) {
      if (val) val.textContent = formatPlaytime(live.totalSeconds)
      if (liveWrap && liveVal) {
        const running = live.sessionSeconds != null
        liveWrap.hidden = !running
        liveVal.textContent = running ? formatSessionElapsed(live.sessionSeconds!) : '00:00'
      }
      hero.title = playtimeTooltip(playtime, live.sessionSeconds)
    } else {
      if (liveWrap) liveWrap.hidden = true
      if (liveVal) liveVal.textContent = '00:00'
      hero.removeAttribute('title')
    }
  }
  const sessionEl = el('telemetry-session')
  const sessionStat = sessionEl?.closest<HTMLElement>('.live-stat')
  if (sessionStat) sessionStat.hidden = !showPlaytime
  if (sessionEl) {
    sessionEl.textContent = showPlaytime && live.sessionSeconds != null ? formatSessionElapsed(live.sessionSeconds) : '—'
  }
  const totalEl = el('telemetry-total-playtime')
  const totalStat = totalEl?.closest<HTMLElement>('.live-stat')
  if (totalStat) totalStat.hidden = !showPlaytime
  if (totalEl) totalEl.textContent = showPlaytime ? formatPlaytime(live.totalSeconds) : '—'
}

function syncPlaytimeTicker(): void {
  const active = playtime.sessionStartedAtMs != null && isPlaytimeVisible()
  if (active && playtimeTimer === undefined) {
    playtimeTimer = window.setInterval(updatePlaytimeUi, 1000)
  } else if (!active && playtimeTimer !== undefined) {
    window.clearInterval(playtimeTimer)
    playtimeTimer = undefined
  }
}

function updateShaderDrawer(): void {
  const drawer = el('shader-drawer')
  if (!drawer) return
  const show = !!process?.active && process.kind === 'shaders' && !nativeProgress
  drawer.hidden = !show
  if (!show || !process) return

  const msgEl = el('shader-msg')
  const pctEl = el('shader-pct')
  const track = el('shader-track')
  const fill = el('shader-fill')
  const cTrans = el('shader-c-translated')
  const cCached = el('shader-c-cached')
  const cPipes = el('shader-c-pipelines')
  const cElapsed = el('shader-c-elapsed')
  const cancelBtn = el<HTMLButtonElement>('shader-cancel')

  const done = process.done ?? shaderStats.translated
  const total = process.total ?? shaderStats.total
  const hasDeterminate = done != null && total != null && total > 0
  const pct = hasDeterminate ? Math.min(100, Math.round((Math.min(done, total) / total) * 100)) : null

  if (msgEl) {
    if (hasDeterminate) {
      msgEl.textContent = `Translating shaders · ${done.toLocaleString()} / ${total.toLocaleString()}`
    } else if (!process.message || /^preparing shaders$/i.test(process.message.trim()) || /^starting/i.test(process.message.trim())) {
      msgEl.textContent = 'Checking game files and graphics card…'
    } else {
      msgEl.textContent = process.message
    }
  }
  if (cancelBtn) cancelBtn.disabled = stopping

  if (pctEl) pctEl.textContent = pct != null ? `${pct}%` : '…'
  if (track && fill) {
    track.classList.toggle('indeterminate', !hasDeterminate)
    fill.style.width = pct != null ? `${pct}%` : '34%'
  }

  if (cTrans) {
    cTrans.textContent =
      done != null && total != null ? `${done.toLocaleString()} / ${total.toLocaleString()}` : done != null ? done.toLocaleString() : '—'
  }
  if (cCached) cCached.textContent = shaderStats.cached != null ? shaderStats.cached.toLocaleString() : '—'
  if (cPipes) cPipes.textContent = shaderStats.pipelines != null ? shaderStats.pipelines.toLocaleString() : '—'
  if (cElapsed) {
    cElapsed.textContent = telemetry.startedAt ? formatDuration(Date.now() - telemetry.startedAt) : '00:00'
  }
}

function updateNativePrepDrawer(): void {
  const drawer = el('native-prep-drawer')
  if (!drawer) return
  const np = nativeProgress
  const show = !!np && !!process?.active && (process.kind === 'play' || process.kind === 'shaders' || process.kind === 'prebuildFastStream')
  drawer.hidden = !show
  if (!show || !np) return

  const titleEl = el('native-prep-title')
  const stepEl = el('native-prep-step')
  const aboutEl = el('native-prep-about')
  const pctEl = el('native-prep-pct')
  const track = el('native-prep-track')
  const fill = el('native-prep-fill')
  const countEl = el('native-prep-count')
  const doingEl = el('native-prep-doing')
  const playAboutEl = el('native-prep-play-about')
  const playBtn = el<HTMLButtonElement>('native-prep-play')
  const cancelBtn = el<HTMLButtonElement>('native-prep-cancel')

  if (titleEl) titleEl.textContent = np.title || 'Preparing the native version'
  if (stepEl) stepEl.textContent = np.stepLine || ''
  if (aboutEl) {
    aboutEl.textContent = np.about || ''
    aboutEl.hidden = !np.about
  }
  if (pctEl) pctEl.textContent = np.indeterminate ? '…' : `${np.percent}%`
  if (track && fill) {
    track.classList.toggle('indeterminate', np.indeterminate)
    fill.style.width = np.indeterminate ? '34%' : `${Math.min(100, Math.max(0, np.percent))}%`
  }
  if (countEl) countEl.textContent = np.countLine || ''
  if (doingEl) {
    doingEl.textContent = np.doingLine || ''
    doingEl.hidden = !np.doingLine
  }
  if (playBtn) {
    playBtn.hidden = !np.canPlayNow
    playBtn.textContent = nativeActionSent === 'play' ? 'Starting…' : np.playLabel || 'Play now'
    playBtn.disabled = nativeActionSent !== null || stopping
  }
  if (playAboutEl) {
    playAboutEl.textContent = np.playAbout || ''
    playAboutEl.hidden = !np.canPlayNow || !np.playAbout
  }
  if (cancelBtn) {
    cancelBtn.hidden = np.begins
    cancelBtn.disabled = nativeActionSent === 'quit' || stopping
  }
}

function renderFirstRunSetup(): string {
  const step1Done = pathStates.gameDir.state === 'ok'
  const step2Done = pathStates.larpExe.state === 'ok'
  const extraIssue =
    pathStates.dataDir.state !== 'ok'
      ? `Data directory: ${pathStates.dataDir.detail}`
      : pathStates.cacheDir.state !== 'ok'
        ? `Cache directory: ${pathStates.cacheDir.detail}`
        : ''

  return `
    <section class="onboarding-card" aria-label="First-time setup">
      <ol class="setup-steps">
        <li class="setup-step ${step1Done ? 'done' : 'now'}">
          <span class="step-num">${step1Done ? icons.check : '1'}</span>
          <div class="step-copy">
            <strong>Choose your game folder</strong>
            <small class="${pathStates.gameDir.state === 'error' ? 'bad' : ''}">${esc(
              step1Done ? config.paths.gameDir : pathStates.gameDir.state === 'error' ? pathStates.gameDir.detail : 'Folder containing game_scarlett_master.exe',
            )}</small>
          </div>
          <button type="button" class="btn ${step1Done ? 'sm' : 'primary sm'}" data-pick="gameDir">
            ${icons.folder}<span>${step1Done ? 'Change' : 'Choose Folder'}</span>
          </button>
        </li>
        <li class="setup-step ${step2Done ? 'done' : step1Done ? 'now' : ''}">
          <span class="step-num">${step2Done ? icons.check : '2'}</span>
          <div class="step-copy">
            <strong>Locate tequila.exe</strong>
            <small class="${pathStates.larpExe.state === 'error' ? 'bad' : ''}">${esc(
              step2Done ? config.paths.larpExe : pathStates.larpExe.state === 'error' ? pathStates.larpExe.detail : 'Found automatically when placed beside the launcher',
            )}</small>
          </div>
          <button type="button" class="btn ${step2Done ? 'sm' : step1Done ? 'primary sm' : 'sm'}" data-pick="larpExe">
            ${icons.folder}<span>${step2Done ? 'Change' : 'Browse'}</span>
          </button>
        </li>
      </ol>
      ${
        extraIssue
          ? `<div class="setup-extra-issue">
              <span class="dot warn"></span>
              <span>${esc(extraIssue)}</span>
              <button type="button" class="link-btn" data-jump-settings="game">Fix in Game &amp; Paths</button>
            </div>`
          : ''
      }
    </section>`
}

function renderMfgUpdateButton(): string {
  const disabled = !config.paths.larpExe || runtimeBusy || isBusyProcess()
  return `<button type="button" class="btn sm primary" data-runtime="mfg"${disabled ? ' disabled' : ''}>${icons.download}<span>Update</span></button>`
}

function renderMfgBannerOnPlay(): string {
  if (optiscalerXefgVendor() === 'unknown') return ''
  if (config.launch.optiscalerXefg) {
    const opti = optiscalerXefgStackState()
    if (!opti.checked) return ''
    const leftOut = optiscalerLeftOut()
    const ready = opti.missingIds.length === 0
    const mult = optiscalerTimes()
    return `
      <div class="mfg-inline-bar${ready || leftOut ? '' : ' is-missing'}">
        <div class="mfg-inline-info">
          <span class="dot ${leftOut ? 'hollow' : ready ? 'ok' : 'warn'}"></span>
          <span>
            <strong>OptiScaler: ${esc(optiOutputName(optiOutput()))} (${mult}×)</strong>
            <span class="mfg-inline-sub">${
              leftOut
                ? leftOut
                : ready
                ? 'Active · MFG-Unlocker disabled to avoid conflicts'
                : esc(t('Missing runtimes: {0}', opti.missingIds.map(id => packages.find(pkg => pkg.id === id)?.title ?? id).join(', ')))
            }</span>
          </span>
        </div>
        <div class="mfg-inline-actions">
          ${
            ready || leftOut
              ? ''
              : `<button type="button" class="btn sm primary" data-action="install-optiscaler-xefg">${icons.download}<span>Install what is missing</span></button>`
          }
          <label class="switch" title="Toggle the OptiScaler mode">
            <input type="checkbox" data-option="optiscalerXefg" checked>
            <span class="switch-track"></span>
          </label>
        </div>
      </div>`
  }
  const stack = dlssFgStackState()
  const fgVal = settingValue('frame_generation')
  const fgActive = fgVal !== 'default' && fgVal !== 'off'
  const genVal = settingValue('frame_generator')
  const usingDlssFg = fgActive && genVal !== 'fsr' && genVal !== 'xess' && genVal !== 'anr'

  if (!stack.checked) return ''

  if (isRtx50Gpu()) {
    if (stack.streamlineReady) return ''
    return `
      <div class="mfg-inline-bar is-missing">
        <div class="mfg-inline-info">
          <span class="dot warn"></span>
          <span>
            <strong>Install NVIDIA Streamline</strong>
            <span class="mfg-inline-sub">Enables native 2×–4× Multi-Frame Generation + Reflex on RTX 50.</span>
          </span>
        </div>
        <div class="mfg-inline-actions">
          <button type="button" class="btn sm primary" data-action="install-dlss-fg">
            ${icons.download}<span>Install Streamline</span>
          </button>
        </div>
      </div>`
  }

  if (stack.streamlineReady && stack.mfgReady) {
    const enabled = config.launch.useMfgUnlocker
    return `
      <div class="mfg-inline-bar">
        <div class="mfg-inline-info">
          <span class="dot ${enabled ? 'ok' : 'hollow'}"></span>
          <span>
            <strong>MFG-Unlocker${stack.mfgCurrent ? ' v1.8.2' : ''}</strong>
            <span class="mfg-inline-sub">${
              enabled
                ? usingDlssFg
                  ? 'Active · DLSS Frame Gen unlocked for RTX 20/30/40'
                  : 'Ready · unlocks DLSS Frame Gen (2×–4×) on RTX 20/30/40'
                : 'Installed but turned off'
            }</span>
          </span>
        </div>
        <div class="mfg-inline-actions">
          ${stack.mfgCurrent ? '' : renderMfgUpdateButton()}
          ${
            !usingDlssFg
              ? `<button type="button" class="btn sm" data-action="apply-best-preset">Enable DLSS FG 2×</button>`
              : ''
          }
          <label class="switch" title="Toggle built-in MFG-Unlocker">
            <input type="checkbox" data-option="useMfgUnlocker"${enabled ? ' checked' : ''}>
            <span class="switch-track"></span>
          </label>
        </div>
      </div>`
  }

  return `
    <div class="mfg-inline-bar is-missing">
      <div class="mfg-inline-info">
        <span class="dot warn"></span>
        <span>
          <strong>Unlock Native DLSS Frame Generation</strong>
          <span class="mfg-inline-sub">Install Streamline + built-in MFG-Unlocker (RTX 20/30/40) — much cleaner than FSR FG.</span>
        </span>
      </div>
      <div class="mfg-inline-actions">
        <button type="button" class="btn sm primary" data-action="install-dlss-fg">
          ${icons.download}<span>Install &amp; Unlock</span>
        </button>
      </div>
    </div>`
}

function renderXessBannerOnPlay(): string {
  if (!runtimesChecked) return ''
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgActive = fg !== 'default' && fg !== 'off'
  const gen = settingValue('frame_generator')
  const wantsXess = up === 'xess' || (fgActive && gen === 'xess')
  if (!wantsXess) return ''
  const missing = packages.some(pkg => pkg.id === 'xess' && pkg.status === 'Missing')
  if (!missing) return ''
  const unavailable = !config.paths.larpExe
  const disabled = unavailable || runtimeBusy || isBusyProcess() || updateInstalling
  return `
    <div class="mfg-inline-bar is-missing">
      <div class="mfg-inline-info">
        <span class="dot warn"></span>
        <span>
          <strong>Intel XeSS 3.0.2 Runtime Required</strong>
          <span class="mfg-inline-sub">Download verified Intel XeSS SR + Frame Gen + XeLL DLLs in one click.</span>
        </span>
      </div>
      <div class="mfg-inline-actions">
        <button type="button" class="btn sm primary" data-runtime="xess" data-unavailable="${unavailable}"${disabled ? ' disabled' : ''}>
          ${icons.download}<span>Install XeSS</span>
        </button>
      </div>
    </div>`
}

/** ANR is chosen and not there: it is not installed from here, so the button leads to Runtimes. */
function renderAnrMissing(kind: 'banner' | 'callout'): string {
  if (!runtimesChecked || !packages.some(pkg => pkg.id === 'anr' && pkg.status === 'Missing')) return ''
  const fg = settingValue('frame_generation')
  if (!anrWanted(settingValue('upscaler'), settingValue('frame_generator'), fg)) return ''
  const button = '<button type="button" class="btn sm primary" data-tab="Runtimes"><span>Open Runtimes</span></button>'
  return kind === 'banner'
    ? `
    <div class="mfg-inline-bar is-missing">
      <div class="mfg-inline-info">
        <span class="dot warn"></span>
        <span>
          <strong>ANR is chosen but not there</strong>
          <span class="mfg-inline-sub">${ANR_GET}</span>
        </span>
      </div>
      <div class="mfg-inline-actions">${button}</div>
    </div>`
    : `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.info}</span>
          <p class="callout-text">${ANR_GET}</p>
        </div>
        <div class="callout-actions">${button}</div>
      </div>`
}

function renderQuickGraphicsInner():string {
  if(!GLASS)return classicQuickGraphics()
  const rows=[...favorites].map(quickField).filter(Boolean).join('')
  return '<div class="pinned-grid">'+(rows||'<p class="empty-state">Star a setting to add it here.</p>')+'</div>'+renderXessBannerOnPlay()+renderAnrMissing('banner')+renderMfgBannerOnPlay()
}

function updateQuickGraphics(): void {
  const host = el('quick-graphics-body')
  if (host) {host.innerHTML=renderQuickGraphicsInner();if(GLASS)addStars(host)}
  updateChrome()
}

function renderFactsBarInner(): string {
  const gpuShort = compactGpuName(hardware?.gpu)
  const vram = hardware?.vramBytes != null ? formatBytes(hardware.vramBytes) : ''
  const gpuLine = vram ? `${gpuShort} · ${vram}` : gpuShort
  const gameName = config.paths.gameDir ? baseName(config.paths.gameDir) : 'Not set'
  const verifiedCount = standardRuntimes().filter(p => p.status === 'Verified').length
  const totalCount = standardRuntimes().length || 10
  const rtOk = runtimesChecked && verifiedCount === totalCount
  const rtLabel = !runtimesChecked
    ? 'Checking runtimes…'
    : rtOk
      ? `${verifiedCount}/${totalCount} runtimes verified`
      : `${totalCount - verifiedCount} runtime${totalCount - verifiedCount === 1 ? '' : 's'} missing`

  return `
    <span class="fact-item" title="${esc(hardware?.gpu ?? '')}">
      <span class="dot ok"></span>
      <span>${esc(gpuLine)}</span>
    </span>
    <button type="button" class="fact-item clickable" data-jump-settings="game" title="${esc(config.paths.gameDir)}">
      ${icons.folder}
      <span>${esc(gameName)}</span>
    </button>
    <button type="button" class="fact-item clickable" data-tab="Runtimes">
      <span class="dot ${!runtimesChecked ? 'hollow' : rtOk ? 'ok' : 'warn'}"></span>
      <span>${esc(rtLabel)}</span>
    </button>`
}

function updateFactsBar(): void {
  const bar = el('play-facts')
  if (bar) bar.innerHTML = renderFactsBarInner()
}

const updateBannerHtml = '<div class="update-banner" id="update-banner" role="region" aria-label="TEQUILA update" hidden></div>'

function renderPlay(): string {
  if (!ready) {
    return `
      <div class="play-stack">
        ${renderFirstRunSetup()}
        <footer class="facts-bar" id="play-facts">${renderFactsBarInner()}</footer>
      </div>`
  }

  if (!GLASS) return classicPlay()
  return `
    <div class="play-stack">
${livePanelHtml()}      <div class="dashboard">
        <section><div class="sectionbar"><h3>Quick settings</h3>
          <button type="button" class="link-btn" data-jump-settings="graphics">All settings ${I('arrowRight')}</button>
        </div><div class="panel quickList flat-rows" id="quick-graphics-body">${renderQuickGraphicsInner()}</div></section>
        <section><div class="sectionbar"><h3>Overview</h3></div><div class="panel flat-rows overview">
          ${[['Mods','mods','My mods','play-mod-state',modsPage.summary()],['Trophies','trophies','Trophies','play-trophy-state',trophiesPage.summary()],['Setup','setup','PC setup','play-setup-state','View checks'],['Console','shaders','Shader cache','play-shader-state','View log']].map(([go,icon,label,id,detail])=>`<button data-tab="${go}"><span class="glyph">${I(icon)}</span><span><strong>${label}</strong><small id="${id}">${captionHtml(detail.split(' · '))}</small></span>${I('right')}</button>`).join('')}
          <button type="button" class="overview-donate" data-action="open-link" data-link="bmc" title="Donate — buymeacoffee.com/recompdev"><span class="glyph donate-glyph">${I('heart')}</span><span><strong>Support Tequila</strong><small>Keep Tequila free &amp; open-source</small></span><span class="overview-donate-pill"><span>Donate</span><span aria-hidden="true">↗</span></span></button>
        </div></section>
      </div>
    </div>`
}

/* ============================================================================
 * SETTINGS VIEW (Downhill Revived Style: Clean Tabs, Flat Rows, Auto-Save)
 * ============================================================================ */

let audioOutputs: AudioOutput[] = []
let audioOutputsAt = 0

/** Windows' outputs, which may come and go: asked again when the page is drawn some seconds later. */
async function refreshAudioOutputs(): Promise<void> {
  if (Date.now() - audioOutputsAt < 3000) return
  audioOutputsAt = Date.now()
  const found = await invoke<AudioOutput[]>('audio_outputs').catch(() => undefined)
  if (!found || JSON.stringify(found) === JSON.stringify(audioOutputs)) return
  audioOutputs = found
  if (tab === 'Settings' && settingsTab === 'sound') refreshSettingsViewPreservingFocus()
}

/** The outputs to choose from; the chosen one also while it is unplugged. */
function audioDeviceOptions(current: string): [string, string][] {
  const options: [string, string][] = [['default', 'Windows default'], ...audioOutputs.map(o => [o.id, o.name] as [string, string])]
  if (!options.some(([id]) => id.toLowerCase() === current.toLowerCase())) {
    const name = settingValue('audio_device_name')
    options.push([current, `${name === 'default' ? current : name} (unplugged)`])
  }
  return options
}

/** The file has the output's name beside it. What it is called in a message. */
function keepAudioDeviceName(id: string): string {
  const name = id === 'default' ? '' : audioOutputs.find(o => o.id === id)?.name ?? ''
  if (name) values.audio_device_name = pendingSettingWrites.audio_device_name = name
  else {
    delete values.audio_device_name
    pendingSettingWrites.audio_device_name = 'default'
  }
  return name || 'Windows default'
}

function renderTitleSettingRow(def: Definition): string {
  const isRes = def.launchOnly && def.key === 'resolution'
  const current = isRes ? config.launch.resolution : settingValue(def.key)
  const modified = isRes ? isLaunchModified('resolution') : isTitleModified(def.key)
  const dim = getFieldDimState(def.key)
  const id = 'setting-' + def.key
  const desc = dim.disabled && dim.offHint ? dim.offHint : friendlyDescriptions[def.key] ?? def.description

  let controlHtml = ''
  let cellClass = 'setting-control-cell'

  if (def.key === 'audio_device') {
    cellClass += ' wide'
    controlHtml = `
      <div class="select-wrap">
        <select id="${id}" class="select-native" data-setting="audio_device"${dim.disabled ? ' disabled' : ''}>
          ${audioDeviceOptions(current).map(([v, l]) => `<option value="${esc(v)}"${v.toLowerCase() === current.toLowerCase() ? ' selected' : ''}>${esc(l)}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else if (!isRes && SLIDER_KEYS.has(def.key)) {
    const sl = formatSliderReadout(def.key, current)
    controlHtml = `
      <div class="slider-control">
        ${rangeHtml(sl.pct, `id="${id}" class="slider-input ${sl.isDefault ? 'is-default' : ''}"
          data-slider="${esc(def.key)}" min="${sl.min}" max="${sl.max}" step="1" value="${sl.index}"
          aria-valuetext="${esc(sl.text)}" aria-label="${esc(def.label)}"${dim.disabled ? ' disabled' : ''}`)}
        ${GLASS ? `<input type="text" data-range-value inputmode="decimal" maxlength="24" aria-label="${esc(def.label)}"
          class="slider-readout ${sl.isDefault ? 'is-default' : ''}" id="slider-readout-${esc(def.key)}" value="${esc(sl.text)}"${dim.disabled ? ' disabled' : ''}>`
          : `<span class="slider-readout ${sl.isDefault ? 'is-default' : ''}" id="slider-readout-${esc(def.key)}">${esc(sl.text)}</span>`}
      </div>`
  } else if (def.key === 'frame_rate') {
    controlHtml = renderCapHtml('setting', def.key, current, segmentedTitleControls.frame_rate, id, def.label, dim.disabled)
  } else if (!isRes && segmentedTitleControls[def.key]) {
    const segOptions = def.key === 'frame_generation' ? frameGenerationOptions()
      : def.key === 'upscaler' || def.key === 'frame_generator'
        ? anrChoices(segmentedTitleControls[def.key])
        : segmentedTitleControls[def.key]
    controlHtml = renderSegmentedHtml('setting', def.key, current, segOptions, dim.disabled)
  } else if (!isRes && isBinarySwitchDef(def)) {
    controlHtml = renderSegmentedHtml(
      'setting',
      def.key,
      current,
      [
        { value: 'default', label: 'Auto' },
        { value: 'off', label: 'Off' },
        { value: 'on', label: 'On' },
      ],
      dim.disabled,
    )
  } else if (isRes) {
    cellClass += ' wide'
    controlHtml = renderResolutionSelectHtml(id, dim.disabled)
  } else {
    cellClass += ' wide'
    const defaultLabel = def.defaultDetail
      ? `Auto (${formatChoiceLabel(def.defaultDetail)})`
      : 'Auto'
    const opts: [string, string][] = [
      ['default', defaultLabel],
      ...choicesFor(def.key, def.choices).map(choice => [choice, formatChoiceLabel(choice)] as [string, string]),
      ...(def.key === 'upscaler_mode' ? customModeOption(current) : []),
    ]
    const attr = `data-setting="${esc(def.key)}"`
    const option = ([v, l]: [string, string]) => `<option value="${esc(v)}"${current === v ? ' selected' : ''}>${esc(l)}</option>`
    controlHtml = `
      <div class="select-wrap">
        <select id="${id}" class="select-native" ${attr}${dim.disabled ? ' disabled' : ''}>
          ${opts.map(option).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  }

  return `
    <div class="setting-row ${modified ? 'is-modified' : ''} ${dim.disabled ? 'is-dimmed' : ''}" data-row-key="${esc(def.key)}"${dimTitle(dim)}>
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="${id}">${esc(def.label)}</label>
          ${def.key === 'vipt' ? '<span class="exp-badge">VIPT 0.4.2 by noasden</span>' : ''}
          ${rowHasAnr(def.key) ? '<span class="exp-badge">Experimental</span>' : ''}
          <span class="mod-dot" title="Modified from default"></span>
        </div>
        <p class="setting-desc">${esc(desc)}</p>
        ${anrNotes[def.key] ? `<p class="setting-desc">${esc(anrNotes[def.key])}</p>` : ''}
        ${(def.key === 'upscaler' || def.key === 'frame_generator') && rowHasAnr(def.key) && anrBlocked() ? `<p class="setting-desc mfg-status" data-state="missing">${esc(anrBlocked())}</p>` : ''}
      </div>
      <div class="${cellClass}">
        <button type="button" class="btn sm icon-only ghost revert-btn"
          data-revert-kind="${isRes ? 'option' : 'setting'}" data-revert-key="${esc(def.key)}"
          title="Reset ${esc(def.label)}" aria-label="Reset ${esc(def.label)}"${dim.disabled ? ' disabled' : ''}>${icons.revert}</button>
        ${controlHtml}
        ${def.key === 'screenshot_folder' ? `<button type="button" class="btn sm" data-action="open-screenshots-folder">${icons.folder}<span>Open folder</span></button>` : ''}
      </div>
    </div>${def.key === 'upscaler_mode' ? renderRenderScaleRow(dim) : ''}`
}

type ModelKey = keyof typeof MODEL_PAIRS

function modelState(key: ModelKey) {
  return modelNow({ option: config.launch[MODEL_PAIRS[key]], setting: settingValue(key) })
}

function chooseModel(key: ModelKey, value: string): void {
  const inFile = segmentedTitleControls[key].map(o => o.value)
  const change = modelChange(value, { inFile })
  const option = MODEL_PAIRS[key]
  if (config.launch[option] !== change.option) {
    Object.assign(config.launch, { [option]: change.option })
    void saveConfig().catch(() => undefined)
  }
  if (change.setting !== undefined) saveTitleSetting(key, change.setting)
  flashSaved(`Saved · ${key === 'dlss_preset' ? 'DLSS model' : 'Ray Reconstruction model'}`)
  refreshSettingsViewPreservingFocus()
}

/** One row for the launcher's option and settings.ini's: it shows the one that counts, whichever says it. */
function renderModelRow(key: ModelKey): string {
  const option = launchFields.find(f => f.key === MODEL_PAIRS[key])!
  const now = modelState(key)
  const dim = getFieldDimState(option.key)
  const label = key === 'dlss_preset' ? 'DLSS model' : 'Ray Reconstruction model'
  const id = `model-${key}`
  const desc = dim.disabled && dim.offHint ? dim.offHint : option.description
  const fixed = now.from === 'option' && now.value !== 'default'
  return `
    <div class="setting-row${now.value !== 'default' ? ' is-modified' : ''}${dim.disabled ? ' is-dimmed' : ''}" data-row-key="${key}"${dimTitle(dim)}>
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="${id}">${label}</label>
          <span class="mod-dot" title="Modified from default"></span>
        </div>
        <p class="setting-desc">${esc(desc)}</p>
        ${fixed ? '<p class="setting-desc mfg-status" data-state="off">Set by the launcher at the start, so the F10 menu cannot change it.</p>' : ''}
        ${optiModelNote(key)}
      </div>
      <div class="setting-control-cell wide">
        <button type="button" class="btn sm icon-only ghost revert-btn" data-revert-kind="model" data-revert-key="${key}"
          title="Reset" aria-label="Reset"${dim.disabled ? ' disabled' : ''}>${icons.revert}</button>
        <div class="select-wrap">
          <select id="${id}" class="select-native" data-model="${key}"${dim.disabled ? ' disabled' : ''}>
            ${option.choices!.map(([v, l]) => `<option value="${esc(v.toLowerCase())}"${v.toLowerCase() === now.value ? ' selected' : ''}>${esc(l)}</option>`).join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>
      </div>
    </div>`
}

function describeCpuValues(workers: number, asyncCompute: boolean): string {
  const w = workers === 0 ? 'engine Auto workers' : `${workers} workers`
  return `${w}, async compute ${asyncCompute ? 'on' : 'off'}`
}

/** Warning line + plain-English summary of what the CPU Profile will apply. */
function cpuProfileNotes(): string {
  const id = config.launch.cpuProfile
  const isAmd = hardware?.vendorId === 0x1002
  const effectiveAsync = (workers: number, on: boolean): boolean =>
    (!isAmd && workers > 5) ? true : on
  let detail: string
  let asyncNote = ''
  const note = (workers: number, on: boolean): string =>
    asyncComputeNote(workers, on, settingValue('async_compute_enabled') === 'default' ? undefined : settingValue('async_compute_enabled'))
  if (config.launch.waterSparkles) {
    detail = 'The water sparkle workaround keeps async compute off for this profile.'
  } else if (id === 'custom') {
    detail = 'Uses your manual Subrender Workers and Async Compute settings.'
    asyncNote = note(config.launch.subrenderWorkers, config.launch.asyncCompute)
  } else if (id === 'auto') {
    if (hardware) {
      const eff = effectiveAsync(hardware.cpuAuto.values.workers, hardware.cpuAuto.values.asyncCompute)
      asyncNote = note(hardware.cpuAuto.values.workers, eff)
    }
    const rawReason = hardware ? hardware.cpuAuto.reason : ''
    const adjustedReason = (hardware && !isAmd && hardware.cpuAuto.values.workers > 5)
      ? rawReason.replace(/, Async Compute Off(?=\.)/, '')
      : withoutAsyncOn(rawReason)
    detail = hardware ? adjustedReason : 'Detecting your CPU…'
  } else {
    const p = hardware?.cpuProfiles.find(profile => profile.id === id)
    if (p) {
      const eff = effectiveAsync(p.workers, p.asyncCompute)
      detail = withoutAsyncOn(`Applies ${describeCpuValues(p.workers, eff)}.`)
      asyncNote = note(p.workers, eff)
    } else {
      detail = ''
    }
  }
  return `
        <p class="setting-desc exp-note">Experimental — values are still being tuned with tester feedback. Switch back to Custom if anything gets worse.</p>
        ${detail ? `<p class="setting-desc cpu-detect">${esc(detail)}</p>` : ''}
        ${asyncNote ? `<p class="setting-desc cpu-detect">${esc(asyncNote)}</p>` : ''}`
}

function renderLaunchFieldRow(field: LaunchFieldMeta): string {
  const id = field.control === 'dll' ? 'path-mfgUnlocker' : 'option-' + field.key
  const waterOverride = field.key === 'asyncCompute' && config.launch.waterSparkles
  const val = waterOverride ? false : config.launch[field.key]
  const modified = isLaunchModified(field.key)
  const dim = getFieldDimState(field.key)

  let desc = dim.disabled && dim.offHint ? dim.offHint : field.description
  let extraAction = ''
  if (field.key === 'dlssInt8' && !dim.disabled && settingValue('upscaler') === 'anr') desc = ANR_NOT_INT8

  if (field.control === 'dll') {
    const strVal = String(val ?? '')
    return `
      <div class="setting-row is-path-row ${modified ? 'is-modified' : ''}" data-row-key="${esc(field.key)}">
        <div class="setting-path-head">
          <div class="setting-info">
            <div class="setting-label-row">
              <label class="setting-label" for="${id}">${esc(field.label)}</label>
              <span class="mod-dot" title="Modified from default"></span>
            </div>
            <p class="setting-desc">${esc(desc)}</p>
          </div>
          <button type="button" class="btn sm icon-only ghost revert-btn"
            data-revert-kind="option" data-revert-key="${esc(field.key)}"
            title="Clear ${esc(field.label)}" aria-label="Clear ${esc(field.label)}">${icons.revert}</button>
        </div>
        <div class="path-input-group">
          <input class="input" id="${id}" data-path="mfgUnlocker" spellcheck="false"
            value="${esc(strVal)}" placeholder="Auto · uses built-in mfg/MFGUnlocker.dll" title="${esc(strVal)}">
          ${strVal ? `<button type="button" class="btn sm icon-only ghost" data-clear-path="mfgUnlocker" title="Clear override" aria-label="Clear override">${icons.close}</button>` : ''}
          <button type="button" class="btn sm" data-pick="mfgUnlocker">${icons.folder}<span>Browse</span></button>
        </div>
      </div>`
  }

  let controlHtml = ''
  let cellClass = 'setting-control-cell'

  if (field.control === 'segmented' && field.choices) {
    const selected = field.key === 'console' ? activeConsolePreset() : String(val)
    controlHtml = renderSegmentedHtml(
      'option',
      field.key,
      field.key === 'optiscalerFgInput' ? optiInput() : field.key === 'optiscalerFgOutput' ? optiOutput() : selected,
      field.key === 'optiscalerXefgMultiplier' ? optiscalerMultipliers(field.choices) : field.key === 'optiscalerFgInput' ? optiInputOptions(field.choices) : field.key === 'optiscalerFgOutput' ? optiOutputOptions(field.choices) : field.choices.map(([v, l]) => ({ value: v, label: l })),
      dim.disabled,
    )
    if (field.key === 'console') controlHtml = `<div class="console-pair">${controlHtml}${renderPs5ProPills(selected)}</div>`
    if (field.key === 'frameCap') {
      controlHtml = renderCapHtml('option', field.key, String(val), field.choices.map(([v, l]) => ({ value: v, label: l })), id, field.label, dim.disabled)
    }
  } else if (field.control === 'select' && field.choices) {
    cellClass += ' wide'
    controlHtml = `
      <div class="select-wrap">
        <select id="${id}" class="select-native" data-option="${esc(field.key)}"${dim.disabled ? ' disabled' : ''}>
          ${field.choices.map(([v, l]) => `<option value="${esc(v)}"${(val == null ? v === '' : String(val) === v) ? ' selected' : ''}>${esc(l)}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else if (field.control === 'bias') {
    controlHtml = `
      <input id="${id}" class="input" data-option="mipBias" data-suggest="bias-modes" autocomplete="off" spellcheck="false"
        value="${esc(val)}" placeholder="stable" aria-label="Mip bias mode or numeric offset">
      <datalist id="bias-modes">${field.choices?.map(([v]) => `<option value="${esc(v)}"></option>`).join('')}</datalist>`
  } else if (field.control === 'toggle') {
    const on = !notForThisGpu(field.key) && (field.words ? val === field.words[1] : !!val)
    controlHtml = `
      <label class="switch">
        <input id="${id}" type="checkbox" data-option="${esc(field.key)}"${on ? ' checked' : ''}${dim.disabled ? ' disabled' : ''}>
        <span class="switch-track"></span>
      </label>`
  } else {
    cellClass += ' num-cell'
    controlHtml = `
      <div class="num-wrap ${field.unit ? 'has-unit' : ''}">
        <input id="${id}" class="input" type="number" data-option="${esc(field.key)}"
          value="${val == null ? '' : esc(val)}"
          ${field.min != null ? `min="${field.min}"` : ''}
          ${field.max != null ? `max="${field.max}"` : ''}
          step="${field.control === 'integer' ? '1' : 'any'}"
          placeholder="${esc(field.placeholder ?? '')}"${dim.disabled ? ' disabled' : ''}>
        ${field.unit ? `<span class="num-unit">${esc(field.unit)}</span>` : ''}
      </div>`
  }

  return `
    <div class="setting-row ${modified ? 'is-modified' : ''} ${dim.disabled ? 'is-dimmed' : ''}" data-row-key="${esc(field.key)}"${dimTitle(dim)}>
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="${id}">${esc(field.label)}</label>
          ${['cpuProfile', 'rdna2ShadowFix', 'fsrFgMotion', 'waterSparkles', 'gdeflateCacheMode', 'scriptFixes', 'preinputPacing', 'amdAgs'].includes(field.key) ? '<span class="exp-badge">Experimental</span>' : ''}
          <span class="mod-dot" title="Modified from default"></span>
        </div>
        <p class="setting-desc">${esc(desc)}</p>
        ${anrNotes[field.key] && !dim.disabled ? `<p class="setting-desc">${esc(anrNotes[field.key])}</p>` : ''}
        ${field.key === 'cpuProfile' ? cpuProfileNotes() : ''}
      </div>
      <div class="${cellClass}">
        <button type="button" class="btn sm icon-only ghost revert-btn"
          data-revert-kind="option" data-revert-key="${esc(field.key)}"
          title="Reset ${esc(field.label)}" aria-label="Reset ${esc(field.label)}"${dim.disabled ? ' disabled' : ''}>${icons.revert}</button>
        ${controlHtml}
      </div>
    </div>`
}

/** Below the switch of the cache: what was kept once can always be deleted. */
function renderFastStreamRow(): string {
  return `
    <div class="setting-row" data-row-key="fastStreamCache">
      <div class="setting-info">
        <div class="setting-label-row">
          <span class="setting-label">Fast-Stream Cache on disk</span>
        </div>
        <p class="setting-desc">Deletes this cache alone. The game fills it again while the option above is on. Saves, settings, mods and shaders are kept.</p>
      </div>
      <div class="setting-control-cell">
        <span class="setting-desc" id="fast-stream-size">${fastStreamSize()}</span>
        ${mayPrebuild() ? `<button type="button" class="btn sm" data-action="prebuild-fast-stream-ask" title="${PREBUILD_HINT}"${prebuildDisabled() ? ' disabled' : ''}>${icons.shaders}<span>Pre-build Cache</span></button>` : ''}
        <button type="button" class="btn sm" data-action="clear-fast-stream-ask"${clearShadersDisabled() ? ' disabled' : ''}>${icons.clearShaders}<span>Clear Fast-Stream Cache</span></button>
      </div>
    </div>`
}

function fastStreamSize(): string {
  return fastStream ? `Size on disk: ${formatBytes(fastStream.bytes)}` : ''
}

function renderPathSettingRow(key: keyof Paths): string {
  const field = pathFields.find(f => f.key === key)!
  const val = config.paths[key]
  const st = pathStates[key]
  const dotCls = st.state === 'ok' ? 'ok' : st.state === 'optional' ? 'hollow' : 'warn'
  const stateCls = st.state === 'ok' ? 'ok' : st.state === 'optional' ? '' : 'warn'
  const dim = getFieldDimState(key)
  const off = dim.disabled ? ' disabled' : ''
  const clearBtn =
    field.optional && val
      ? `<button type="button" class="btn sm icon-only ghost" data-clear-path="${field.key}" title="Clear ${esc(field.label)}" aria-label="Clear ${esc(field.label)}"${off}>${icons.close}</button>`
      : ''

  return `
    <div class="setting-row is-path-row${dim.disabled ? ' is-dimmed' : ''}" data-path-row="${field.key}"${dimTitle(dim)}>
      <div class="setting-path-head">
        <div class="setting-info">
          <div class="setting-label-row">
            <span class="dot ${dotCls}" id="path-dot-${field.key}"></span>
            <label class="setting-label" for="path-${field.key}">${esc(field.label)}</label>
            <span class="path-state-inline ${stateCls}" id="path-state-${field.key}">${esc(st.detail)}</span>
          </div>
          <p class="setting-desc">${esc(dim.offHint ?? field.help)}</p>
        </div>
      </div>
      <div class="path-input-group">
        <input class="input" id="path-${field.key}" data-path="${field.key}" spellcheck="false"
          value="${esc(val)}" placeholder="${esc(field.help)}" title="${esc(val)}"${off}>
        ${clearBtn}
        <button type="button" class="btn sm" data-pick="${field.key}"${off}>${icons.folder}<span>Browse</span></button>
      </div>
    </div>`
}

function renderFieldByKey(key: string): string {
  if (key === 'aspectRatio') return renderAspectRatioRow()
  if (key === 'fgMaker') return renderFgMakerRow()
  if (key === 'dlss_preset' || key === 'rr_preset') return renderModelRow(key)
  if (key === 'frame_generation') return renderFgMultiplierRow()
  if (key === 'fastStreamDir') return renderPathSettingRow(key)
  if (key === 'fastStreamCache') return renderFastStreamRow()
  const def = definitions.get(key)
  if (def) return renderTitleSettingRow(def)
  const lf = launchFields.find(f => f.key === key)
  if (lf) return renderLaunchFieldRow(lf)
  return ''
}

function presetDisabled(): boolean {
  return !config.paths.dataDir || isBusyProcess() || presetBusy
}

function exportSettingsDisabled(): boolean {
  return !config.paths.dataDir || presetBusy
}

// PS5 presets change settings.ini while retaining the engine's underlying Xbox profile.
// Match the more specific preset first and give the entire row one selection.
function activeConsolePreset(): string {
  if (presetMatches(values, ps5RtPresetValues)) return 'apply-ps5-pro-rt-preset'
  if (presetMatches(values, ps5PresetValues)) return 'apply-ps5-pro-preset'
  return config.launch.console
}

function renderPs5ProPills(selected: string): string {
  const disabled = presetDisabled() ? ' disabled' : ''
  const undo = hasSettingsBackup
    ? `<button type="button" class="ps5-undo" data-action="restore-settings-backup" title="Restore previous settings" aria-label="Restore previous settings"${disabled}>${icons.revert}</button>`
    : ''
  const pill = (action: string, name: string, title: string, extraClass = '') =>
    `<button type="button" class="ps5-pill${extraClass ? ` ${extraClass}` : ''}" data-action="${action}" aria-pressed="${selected === action}" title="${title}"${disabled}><span class="ps5-pill-glyph">${icons.spark}</span><span class="ps5-pill-text">${name}</span></button>`
  return `<span class="ps5-sep" aria-hidden="true"></span>${
    pill('apply-ps5-pro-preset', 'PS5 Pro', 'Tuned RTX graphics for 60 FPS with DLSS Quality and Ray Reconstruction. Your current settings are saved first.')
  }${
    pill('apply-ps5-pro-rt-preset', 'PS5 Pro RT', 'The PS5 Pro preset with ray-traced sun and local shadows, matching the picture of a real PS5 Pro. Costs more FPS. Your current settings are saved first.', 'ps5-pill-gold')
  }${undo}`
}

function renderShareSettings(): string {
  const exportDisabled = exportSettingsDisabled() ? ' disabled' : ''
  const importDisabled = presetDisabled() ? ' disabled' : ''
  return `
    <div class="callout share-settings" role="note">
      <div class="callout-body">
        <span class="callout-icon">${icons.upload}</span>
        <p class="callout-text">
          <strong>Share settings</strong><br>
          Save your graphics and launch options to one file, or load a friend's. Resolution, HDR and folders stay on each PC. Your current settings are backed up before an import.
        </p>
      </div>
      <div class="callout-actions">
        <button type="button" class="btn sm" data-action="export-settings"${exportDisabled}>${icons.upload}<span>Export</span></button>
        <button type="button" class="btn sm primary" data-action="import-settings"${importDisabled}>${icons.download}<span>Import</span></button>
      </div>
    </div>`
}

function renderUpscalingCallout(): string {
  if (isUpscalingCalloutDismissed()) return ''
  const nvidia = isNvidiaGpu()
  const rtx50 = isRtx50Gpu()
  const stack = dlssFgStackState()
  const dismissBtn = `<button type="button" class="btn sm icon-only ghost" data-action="dismiss-upscaling-callout" title="Dismiss" aria-label="Dismiss">${icons.close}</button>`

  if (!nvidia && !config.launch.optiscalerXefg) {
    return `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.info}</span>
          <p class="callout-text">
            <strong>Recommended Setup:</strong> Enable <strong>FSR Quality</strong> and <strong>FSR 2× Frame Generation</strong> for smooth 60+ FPS on AMD and Intel GPUs.
          </p>
        </div>
        <div class="callout-actions">
          <button type="button" class="btn sm primary" data-action="apply-best-preset">Apply FSR 2× Setup</button>
          ${dismissBtn}
        </div>
      </div>`
  }

  if (config.launch.optiscalerXefg && !optiscalerLeftOut()) {
    const opti = optiscalerXefgStackState()
    const needsInstall = opti.checked && opti.missingIds.length > 0
    return `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.spark}</span>
          <p class="callout-text">
            <strong>OptiScaler: ${esc(optiOutputName(optiOutput()))} (${optiscalerTimes()}×).</strong> Choose where the frames come from and what makes them with <strong>FG Input</strong> and <strong>FG Output</strong> under Frame generation. Your upscaler stays as it is. <strong>MFG-Unlocker</strong> stays disabled while this mode is active.
          </p>
        </div>
        <div class="callout-actions">
          ${
            needsInstall
              ? `<button type="button" class="btn sm primary" data-action="install-optiscaler-xefg">${icons.download}<span>Install what is missing</span></button>`
              : ''
          }
          ${dismissBtn}
        </div>
      </div>`
  }

  if (rtx50) {
    const needsInstall = stack.checked && !stack.streamlineReady
    return `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.spark}</span>
          <p class="callout-text">
            <strong>Native DLSS Multi-Frame Gen (RTX 50):</strong> RTX 50 series GPUs have native 2×–4× Multi-Frame Generation + Reflex built into NVIDIA Streamline, and up to 6× with the native engine in Normal mode — no MFG-Unlocker needed.
          </p>
        </div>
        <div class="callout-actions">
          ${
            needsInstall
              ? `<button type="button" class="btn sm primary" data-action="install-dlss-fg">${icons.download}<span>Install Streamline</span></button>`
              : ''
          }
          <button type="button" class="btn sm ${needsInstall ? '' : 'primary'}" data-action="apply-best-preset">Apply Best RTX Setup</button>
          ${dismissBtn}
        </div>
      </div>`
  }

  const needsInstall = stack.checked && (!stack.streamlineReady || !stack.mfgReady)
  return `
    <div class="callout" role="note">
      <div class="callout-body">
        <span class="callout-icon">${icons.spark}</span>
        <p class="callout-text">
          <strong>Native DLSS Frame Gen (RTX 20/30/40):</strong> Built-in <strong>MFG-Unlocker v1.8.2</strong> unlocks NVIDIA Streamline DLSS Frame Generation (2×–4×) + Reflex with far cleaner image quality than FSR Frame Gen.
        </p>
      </div>
      <div class="callout-actions">
        ${
          needsInstall
            ? `<button type="button" class="btn sm primary" data-action="install-dlss-fg">${icons.download}<span>Install DLSS FG + MFG</span></button>`
            : ''
        }
        <button type="button" class="btn sm ${needsInstall ? '' : 'primary'}" data-action="apply-best-preset">Apply Best RTX Setup</button>
        ${dismissBtn}
      </div>
    </div>`
}

function renderDlssRuntimeCallouts(): string {
  if (!runtimesChecked) return ''
  const dlssAvailable = !getFieldDimState('dlssInt8').disabled
  const anrUpscales = settingValue('upscaler') === 'anr'
  const fg = settingValue('frame_generation')
  const fgActive = fg !== 'default' && fg !== 'off'
  const wantsXess = settingValue('upscaler') === 'xess' || (fgActive && settingValue('frame_generator') === 'xess')
  const optiActive = config.launch.optiscalerXefg && !getFieldDimState('optiscalerXefg').disabled && !optiscalerLeftOut()
  const xemfg = !optiActive && config.launch.xemfgStandalone && !getFieldDimState('xemfgStandalone').disabled
  const xessEngine = config.launch.dlssInt8FgEngine === 'xess' && !getFieldDimState('dlssInt8FgEngine').disabled
  const f5 = optiActive && f5Counts()
  const nr = f5 || isNeuralRenderingOn(settingValue('neural_rendering'))
  const gpu = hardware?.gpu ?? ''
  const features = [
    { enabled: settingValue('frame_warp') === 'on', id: 'dlss-latewarp', label: 'Reflex 2 Frame Warp' },
    { enabled: nr && isRtx50Gpu(), id: 'dlss-nr', label: 'signed DLSS 5 Neural Rendering' },
    { enabled: nr && /RTX\s*[234]0\d\d/i.test(gpu), id: 'dlss-nr-compat', label: 'unsigned openNR for DLSS 5' },
    { enabled: optiActive && !f5, id: 'optiscaler', label: 'OptiScaler v10' },
    { enabled: f5, id: 'optiscaler-f5', label: 'OptiScaler-F5' },
    { enabled: optiActive && optiscalerRuntimes().includes('dlssg-to-xefg'), id: 'dlssg-to-xefg', label: 'dlssg-to-xefg' },
    { enabled: optiActive && optiOutput() === 'fsr', id: 'fsr', label: 'AMD FSR' },
    { enabled: wantsXess || xemfg || (optiActive && optiOutput() === 'xess'), id: 'xess', label: 'Intel XeSS 3.0.2' },
    { enabled: xemfg, id: 'mfg', label: 'MFG-Unlocker 1.8.2' },
    // (ANR's own Ray Reconstruction needs no DLSS file.)
    { enabled: dlssAvailable && !anrUpscales && isRayReconstructionOn(settingValue('ray_reconstruction')), id: 'dlss-rr', label: 'DLSS Ray Reconstruction' },
    { enabled: dlssAvailable && config.launch.dlssInt8 !== 'off', id: 'dlss-int8', label: 'DLSS INT8 Accelerator', extras: xessEngine },
  ]
  const unavailable = !config.paths.larpExe
  const disabled = unavailable || runtimeBusy || isBusyProcess() || updateInstalling
  return renderAnrMissing('callout') + features
    .filter(({ enabled, id, extras }) => enabled && packages.some(pkg => pkg.id === id && (pkg.status === 'Missing' || (extras && pkg.extras.length > 0))))
    .map(({ id, label }) => `
      <div class="callout" role="note">
        <div class="callout-body">
          <span class="callout-icon">${icons.info}</span>
          <p class="callout-text">Install the <strong>${esc(label)}</strong> runtime to use this setting.</p>
        </div>
        <div class="callout-actions">
          <button type="button" class="btn sm primary" data-runtime="${esc(id)}" data-unavailable="${unavailable}"${disabled ? ' disabled' : ''}>
            ${icons.download}<span>Install ${esc(label)}</span>
          </button>
        </div>
      </div>`)
    .join('')
}

function formatKeyLabel(token: string): string {
  const map: Record<string, string> = {
    Mouse1: 'LMB',
    Mouse2: 'RMB',
    Mouse3: 'MMB',
    Mouse4: 'MB4',
    Mouse5: 'MB5',
    WheelUp: 'Wheel ↑',
    WheelDown: 'Wheel ↓',
    CapsLock: 'Caps',
    Backspace: 'Bksp',
    Left: '←',
    Up: '↑',
    Right: '→',
    Down: '↓',
  }
  if (map[token]) return map[token]
  if (/^0x[0-9a-f]{2}$/i.test(token)) {
    const code = Number.parseInt(token.slice(2), 16)
    if (code >= 0x70 && code <= 0x7b) return `F${code - 0x6f}`
    if (code >= 0x60 && code <= 0x69) return `Num${code - 0x60}`
    const vkNames: Record<number, string> = {
      0x14: 'Caps',
      0x21: 'PgUp',
      0x22: 'PgDn',
      0x23: 'End',
      0x24: 'Home',
      0x2d: 'Ins',
      0x2e: 'Del',
      0xa0: 'LShift',
      0xa1: 'RShift',
      0xa2: 'LCtrl',
      0xa3: 'RCtrl',
      0xa4: 'LAlt',
      0xa5: 'RAlt',
      0xba: ';',
      0xbb: '=',
      0xbc: ',',
      0xbd: '-',
      0xbe: '.',
      0xbf: '/',
      0xc0: '`',
      0xdb: '[',
      0xdc: '\\',
      0xdd: ']',
      0xde: "'",
    }
    if (vkNames[code]) return vkNames[code]
  }
  return token
}

function domKeyToToken(event: KeyboardEvent): string | null {
  const { code, key } = event
  if (/^Key([A-Z])$/.test(code)) return code.slice(3)
  if (/^Digit([0-9])$/.test(code)) return code.slice(5)
  if (key.length === 1 && /^[a-z0-9]$/i.test(key)) return key.toUpperCase()
  const named: Record<string, string> = {
    Backspace: 'Backspace',
    Tab: 'Tab',
    Enter: 'Enter',
    NumpadEnter: 'Enter',
    ShiftLeft: 'Shift',
    ShiftRight: 'Shift',
    ControlLeft: 'Ctrl',
    ControlRight: 'Ctrl',
    AltLeft: 'Alt',
    AltRight: 'Alt',
    CapsLock: 'CapsLock',
    Space: 'Space',
    ArrowLeft: 'Left',
    ArrowUp: 'Up',
    ArrowRight: 'Right',
    ArrowDown: 'Down',
  }
  if (named[code]) return named[code]
  if (/^F([1-9]|1[0-2])$/.test(code)) {
    return code
  }
  if (/^Numpad([0-9])$/.test(code)) {
    return 'Num' + code.slice(6)
  }
  const extraVk: Record<string, number> = {
    CapsLock: 0x14,
    PageUp: 0x21,
    PageDown: 0x22,
    End: 0x23,
    Home: 0x24,
    Insert: 0x2d,
    Delete: 0x2e,
    Semicolon: 0xba,
    Equal: 0xbb,
    Comma: 0xbc,
    Minus: 0xbd,
    Period: 0xbe,
    Slash: 0xbf,
    Backquote: 0xc0,
    BracketLeft: 0xdb,
    Backslash: 0xdc,
    BracketRight: 0xdd,
    Quote: 0xde,
  }
  if (extraVk[code] != null) {
    return '0x' + extraVk[code].toString(16).toUpperCase().padStart(2, '0')
  }
  return null
}

function mouseButtonToToken(button: number): string | null {
  switch (button) {
    case 0:
      return 'Mouse1'
    case 2:
      return 'Mouse2'
    case 1:
      return 'Mouse3'
    case 3:
      return 'Mouse4'
    case 4:
      return 'Mouse5'
    default:
      return null
  }
}

async function refreshBindings(notify = false): Promise<void> {
  bindingsLoading = true
  bindingsError = undefined
  try {
    const payload = await invoke<BindingsPayload>('load_bindings', {
      bindingsPath: config.paths.bindings,
      gameDir: config.paths.gameDir,
    })
    bindingsState = payload.bindings
    bindingsPath = payload.path
    bindingsExists = payload.exists
    if (notify) setNotice('Reloaded bindings.ini from disk.')
  } catch (error) {
    bindingsState = undefined
    capturingBind = null
    bindingsError = error instanceof Error ? error.message : String(error)
    if (notify) setNotice(error, true)
  } finally {
    bindingsLoading = false
    if (tab === 'Settings' && settingsTab === 'keybinds') drawSettingsTabContent()
  }
}

/** The game's menu changes them too. */
async function refreshPadBindings(): Promise<void> {
  const dataDir = config.paths.dataDir
  const request = ++padBindingsRequest
  const found = dataDir ? await invoke<PadBindings>('load_pad_bindings', { dataDir }).catch(() => undefined) : undefined
  if (request !== padBindingsRequest || JSON.stringify(found) === JSON.stringify(padBindings)) return
  padBindings = found
  if (tab === 'Settings' && settingsTab === 'keybinds') refreshSettingsViewPreservingFocus()
}

/** One button's action, or without one every button back to Default. In the queue of settings.ini, which it writes. */
function savePadBindings(button?: string, action = 'default'): void {
  const dataDir = config.paths.dataDir
  if (!dataDir || !padBindings) return
  if (!button) padBindings.buttons = {}
  else if (action === 'default') delete padBindings.buttons[button]
  else padBindings.buttons[button] = action
  const request = ++padBindingsRequest
  void queueSettingsWrite(async () => {
    const saved = button
      ? await invoke<PadBindings>('save_pad_binding', { dataDir, button, action })
      : await invoke<PadBindings>('reset_pad_bindings', { dataDir })
    if (request === padBindingsRequest) padBindings = saved
    flashSaved('Controller buttons saved')
  }).then(saved => {
    if (!saved) void refreshPadBindings()
  })
  refreshSettingsViewPreservingFocus()
}

async function persistBindings(label = 'Saved'): Promise<void> {
  if (!bindingsState) return
  savingCount++
  updateSyncPill()
  try {
    const payload = await invoke<BindingsPayload>('save_bindings', {
      bindingsPath: config.paths.bindings,
      gameDir: config.paths.gameDir,
      bindings: bindingsState,
    })
    bindingsState = payload.bindings
    bindingsPath = payload.path
    bindingsExists = payload.exists
    bindingsError = undefined
    if (!config.paths.bindings && payload.path) {
      config.paths.bindings = payload.path
      await invoke<void>('save_config', { config })
    }
    flashSaved(label)
  } catch (error) {
    setNotice(error, true)
  } finally {
    savingCount = Math.max(0, savingCount - 1)
    updateSyncPill()
  }
}

function scheduleBindingsSave(label = 'Saved', delay = 180): void {
  window.clearTimeout(bindingsSaveTimer)
  bindingsSaveTimer = window.setTimeout(() => {
    bindingsSaveTimer=undefined
    void persistBindings(label)
  }, delay)
}

function commitCapturedKey(token: string): void {
  if (!capturingBind || !bindingsState) return
  const { action, index } = capturingBind
  capturingBind = null
  const problem = hotkeyProblem(action, token, bindingsState.keys)
  if (problem) {
    drawSettingsTabContent()
    setNotice(
      problem === 'taken'
        ? t('{0} is the key of a game control. Choose another for this hotkey.', formatKeyLabel(token))
        : t('A hotkey needs a key of the keyboard, not Alt or F10.'),
      true,
    )
    return
  }
  const current = [...boundKeys(action, bindingsState.keys)]
  const existingIdx = current.findIndex(k => k.toLowerCase() === token.toLowerCase())
  if (index === null) {
    if (existingIdx === -1) current.push(token)
  } else {
    if (existingIdx !== -1 && existingIdx !== index) {
      current.splice(existingIdx, 1)
    }
    const targetIdx = Math.min(index, current.length)
    if (targetIdx < current.length) current[targetIdx] = token
    else current.push(token)
  }
  bindingsState.keys[action] = current
  drawSettingsTabContent()
  void persistBindings('Keybind saved')
}

function renderDisplaySelectorRow(): string {
  const current = config.launch.display || 'default'
  const modified = isLaunchModified('display')
  const monitors = (hardware?.monitors ?? []).filter(m => m.index >= 1 && m.index <= 16)
  const options: [string, string, boolean][] = [
    ['default', 'Default (Primary)', false],
    ...monitors.map(
      m =>
        [
          String(m.index),
          m.primary
            ? t('Monitor {0}: {1} ({2}×{3}) · Primary', m.index, m.name, m.width, m.height)
            : t('Monitor {0}: {1} ({2}×{3})', m.index, m.name, m.width, m.height),
          true,
        ] as [string, string, boolean],
    ),
  ]
  const missingSavedMonitor = current !== 'default' && !options.some(([v]) => v === current)
  const disconnected = hardware != null && missingSavedMonitor
  if (missingSavedMonitor) {
    options.push([
      current,
      disconnected ? t('Monitor {0} (disconnected)', current) : t('Monitor {0}', current),
      true,
    ])
  }
  const disconnectedNotice = disconnected
    ? monitors.length > 0
      ? t(
          'Monitor {0} is not currently connected ({1} detected). TEQUILA will fall back to your primary display until it reconnects or you choose another monitor.',
          current,
          monitors.length,
        )
      : t(
          'Monitor {0} is not currently connected. TEQUILA will fall back to your primary display until it reconnects or you choose another monitor.',
          current,
        )
    : ''
  return `
    <div class="setting-row ${modified ? 'is-modified' : ''}" data-row-key="display">
      <div class="setting-info">
        <div class="setting-label-row">
          <label class="setting-label" for="option-display">Display / Monitor</label>
          <span class="mod-dot" title="Modified from default"></span>
        </div>
        <p class="setting-desc">Selects which monitor the game launches on (sets <code>LARP_DISPLAY</code>). Default uses your primary display.</p>
        ${disconnectedNotice ? `<p class="pad-chord-warning" role="status" data-no-i18n>${esc(disconnectedNotice)}</p>` : ''}
      </div>
      <div class="setting-control-cell wide">
        <button type="button" class="btn sm icon-only ghost revert-btn"
          data-revert-kind="option" data-revert-key="display"
          title="Reset Display / Monitor" aria-label="Reset Display / Monitor">${icons.revert}</button>
        <div class="select-wrap">
          <select id="option-display" class="select-native" data-option="display">
            ${options
              .map(
                ([v, l, translated]) =>
                  `<option value="${esc(v)}"${v === current ? ' selected' : ''}${translated ? ' data-no-i18n' : ''}>${esc(l)}</option>`,
              )
              .join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>
      </div>
    </div>`
}

function getDiscordConfig(): DiscordRpcConfig {
  if (!config.discord) {
    config.discord = { enabled: false, clientId: '', showActivity: true, showPlaytime: false }
  }
  return config.discord
}

function renderDiscordRpcStatusText(status?: DiscordRpcStatus): string {
  if (!status) return 'Starting…'
  const parts: string[] = [status.message]
  if (status.details) {
    parts.push(status.activityState ? `${status.details} — ${status.activityState}` : status.details)
  }
  if (status.gameRunning && status.telemetryAvailable) {
    const bits: string[] = []
    if (status.onMission) bits.push('Mission active')
    if (status.region) bits.push(status.region)
    if (status.coords) bits.push(`(${status.coords[0]}, ${status.coords[1]}, ${status.coords[2]})`)
    if (bits.length) parts.push(`Live: ${bits.join(' · ')}`)
  }
  return parts.join(' • ')
}

function renderDiscordRpcSection(): string {
  const dc = getDiscordConfig()
  const st = discordStatus
  return `
      <div class="adv-section" id="discord-rpc-section">
        <h3 class="adv-section-title">Discord Rich Presence</h3>
        <div class="flat-rows">
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Enable Discord Rich Presence</span>
              </div>
              <p class="setting-desc" id="discord-rpc-status-line">${esc(renderDiscordRpcStatusText(st))}</p>
            </div>
            <div class="setting-control-cell">
              <label class="switch">
                <input id="dc-enabled" type="checkbox" data-discord="enabled"${dc.enabled ? ' checked' : ''}>
                <span class="switch-track"></span>
              </label>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Show Activity &amp; Map Area</span>
              </div>
              <p class="setting-desc">Reads live game state (read-only) to show mission status, driving/flying/boating, and sub-areas from <code>discord-regions.json</code>.</p>
            </div>
            <div class="setting-control-cell">
              <label class="switch">
                <input id="dc-show-activity" type="checkbox" data-discord="showActivity"${dc.showActivity ? ' checked' : ''}>
                <span class="switch-track"></span>
              </label>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Show total hours played</span>
              </div>
              <p class="setting-desc">Appends your cumulative playtime to your Discord Rich Presence tooltip (shown once you have at least 1 minute played).</p>
            </div>
            <div class="setting-control-cell">
              <label class="switch">
                <input id="dc-show-playtime" type="checkbox" data-discord="showPlaytime"${dc.showPlaytime ? ' checked' : ''}>
                <span class="switch-track"></span>
              </label>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Discord Application ID (optional override)</span>
              </div>
              <p class="setting-desc">Automatically fetched from the server config (<code>discord-rpc.json</code>) or build-time default. Leave blank unless you want to use your own Discord Developer app.</p>
            </div>
            <div class="setting-control-cell">
              <input id="dc-client-id" class="input" type="text" data-discord="clientId" value="${esc(dc.clientId)}" placeholder="Server default" spellcheck="false">
              <button type="button" class="btn sm" data-action="open-link" data-link="discord-dev">Portal</button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Map Sub-Areas File</span>
              </div>
              <p class="setting-desc">Customize <code>rect</code> or <code>polygon</code> zones for neighborhoods and districts in <code>discord-regions.json</code> (auto-reloads live).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-action="open-discord-regions">Edit Zones</button>
            </div>
          </div>
        </div>
      </div>`
}

async function refreshDiscordStatus(): Promise<void> {
  const status = await invoke<DiscordRpcStatus>('discord_rpc_status').catch(() => undefined)
  if (!status) return
  discordStatus = status
  updateDiscordStatusLine()
}

function updateDiscordStatusLine(): void {
  const line = el('discord-rpc-status-line')
  if (line) {
    line.textContent = renderDiscordRpcStatusText(discordStatus)
  }
}

function renderAppearanceSection(): string {
  const active = detectActivePreset(config.theme)
  const custom = hasCustomTokenOverrides(config.theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(config.theme)
  const chips = PALETTE_PRESETS.map(p => {
    const pressed = p.id === active && !custom
    return `<button type="button" class="theme-chip" data-preset="${p.id}" aria-pressed="${pressed}" title="${esc(p.tagline)}">
      <span class="theme-chip-dots" aria-hidden="true">
        <span style="background:${p.tokens.bg}"></span>
        <span style="background:${p.tokens.surface}"></span>
        <span style="background:${p.tokens.accent}"></span>
      </span>
      <span>${esc(p.name)}</span>
    </button>`
  }).join('')

  return `
    <div class="adv-section">
      <h3 class="adv-section-title">Appearance &amp; Theme</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">Interface size</span>
            </div>
            <p class="setting-desc">Auto grows the launcher with its window, so a maximized window on a big screen gets bigger text and controls.</p>
          </div>
          <div class="setting-control-cell">${renderUiScaleControl()}</div>
        </div>
        ${renderLookRow()}
        ${GLASS ? glassPreferences(true) : ''}
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">Language</span>
            </div>
            <p class="setting-desc">Language of the launcher and of the native version's F10 menu, unless you pick another one in F10. The game keeps its own language setting.</p>
          </div>
          <div class="setting-control-cell">${renderLanguageControl()}</div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">Color Theme</span>
            </div>
            <p class="setting-desc">Applies to the TEQUILA launcher and all in-game overlays (F9 performance HUD, F10 menu, pipeline progress). Default: Sunset.</p>
          </div>
          <div class="setting-control-cell">
            <div class="theme-presets-inline">${chips}</div>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">Palette Studio</span>
            </div>
            <p class="setting-desc">Fine-tune individual background, surface, text, and accent colors for both launcher and overlays.</p>
          </div>
          <div class="setting-control-cell">
            <button type="button" class="palette-trigger" id="palette-trigger"
              data-action="open-palette" aria-haspopup="dialog" aria-expanded="${paletteOpen}" aria-controls="palette-drawer">
              <span class="swatch-trio" id="palette-trigger-swatches" aria-hidden="true">
                ${[resolved.bg, resolved.surface, resolved.accent].map(c => `<span class="swatch-dot" style="background:${c}"></span>`).join('')}
              </span>
              <span id="palette-trigger-name">${esc(custom ? `${preset.name} (Custom)` : preset.name)}</span>
            </button>
          </div>
        </div>
      </div>
    </div>`
}

/** The game's menu may have changed the combination. In the save queue, so no older save comes after it. */
function syncPadMenu(): Promise<void> {
  configQueue = configQueue.then(async () => {
    const chosen = await invoke<[boolean, string] | null>('sync_pad_menu')
    if (!chosen) return
    ;[config.launch.padMenu, config.launch.padMenuChord] = chosen
    if (tab === 'Settings' && settingsTab === 'keybinds') refreshSettingsViewPreservingFocus()
  }).catch(error => setNotice(error, true))
  return configQueue
}

/** The same for Steady Indirect Light, which the game's menu has too. */
function syncSteadyLight(): Promise<void> {
  configQueue = configQueue.then(async () => {
    const chosen = await invoke<boolean | null>('sync_steady_light')
    if (chosen === null) return
    config.launch.steadyLight = chosen
    if (tab === 'Settings') refreshSettingsViewPreservingFocus()
  }).catch(error => setNotice(error, true))
  return configQueue
}

/** A capture of the menu's combination from a controller is under way. */
let padCapturing = false
let padCaptureFailed = false

function setPadChord(chord: string, enable = false): void {
  if (enable) config.launch.padMenu = true
  config.launch.padMenuChord = chord
  void saveConfig(`Controller button combination: ${chord || 'None'}`).catch(() => undefined)
  refreshSettingsViewPreservingFocus()
}

function stopPadCapture(): void {
  padCapturing = false
  if (tab === 'Settings' && settingsTab === 'keybinds') refreshSettingsViewPreservingFocus()
}

function startPadCapture(): void {
  padCapturing = true
  padCaptureFailed = false
  const capture = createChordCapture()
  const until = performance.now() + 15_000
  const read = (): void => {
    if (!padCapturing) return
    // Leaving the page ends it.
    if (tab !== 'Settings' || settingsTab !== 'keybinds') return stopPadCapture()
    const chord = capture(heldButtons(navigator.getGamepads()))
    if (chord) {
      padCapturing = false
      return setPadChord(chord)
    }
    if (performance.now() > until) {
      padCaptureFailed = true
      return stopPadCapture()
    }
    requestAnimationFrame(read)
  }
  refreshSettingsViewPreservingFocus()
  requestAnimationFrame(read)
}

function renderPadChordRow(): string {
  const dim = getFieldDimState('padMenu')
  const off = dim.disabled ? ' disabled' : ''
  const chord = parseChord(config.launch.padMenuChord)
  const problem = config.launch.padMenu && !dim.disabled ? chordProblem(config.launch.padMenuChord) : null
  const chips = PAD_BUTTONS.map(
    name => `<button type="button" id="pad-chip-${name}" class="btn sm pad-chip" data-pad-button="${name}" data-no-i18n aria-pressed="${chord.includes(name)}"${off}>${name}</button>`,
  ).join('')
  const actions = padCapturing
    ? `<span role="status">Press the buttons on your controller together, then let go.</span>
       <button type="button" class="btn sm" id="pad-capture" data-pad-capture="stop">Cancel</button>`
    : `<button type="button" class="btn sm" id="pad-select-start" data-pad-select-start="1"${off}>Select + Start (View + Menu)</button>
       <button type="button" class="btn sm" id="pad-capture" data-pad-capture="start"${off}>Capture from controller</button>
       <button type="button" class="btn sm ghost" id="pad-clear" data-pad-clear="1"${off || (chord.length ? '' : ' disabled')}>Clear</button>`
  const warning =
    problem === 'empty'
      ? 'Pick at least one button. Until then the controller does not open the menu.'
      : problem === 'single'
        ? 'A single button clashes with gameplay. Pick two or more.'
        : ''
  return `
    <div class="setting-row pad-chord-row${dim.disabled ? ' is-dimmed' : ''}" data-row-key="padMenuChord">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Controller button combination</span></div>
        <p class="setting-desc">${esc(dim.offHint ?? 'Click buttons to add or remove them, or capture them from a controller. The first button you press can still reach the game.')}</p>
        ${warning ? `<p class="pad-chord-warning" role="alert">${warning}</p>` : ''}
        ${padCaptureFailed ? '<p class="pad-chord-warning" role="alert">No buttons were captured. Click them here instead.</p>' : ''}
      </div>
      <div class="pad-chord-editor">
        <div class="pad-chips">${chips}</div>
        <div class="pad-chord-actions">${actions}</div>
      </div>
    </div>`
}

type ControllerStatus = { xinput_slots: number[]; remap_apps: string[]; steam_running: boolean }

/** Undefined until first asked for, null when it cannot be told. */
let controllerStatus: ControllerStatus | null | undefined
let controllerStatusLoading = false

async function refreshControllerStatus(): Promise<void> {
  if (controllerStatusLoading) return
  controllerStatusLoading = true
  updateControllerStatus()
  try {
    controllerStatus = await invoke<ControllerStatus>('controller_status')
  } catch {
    controllerStatus = null
  } finally {
    controllerStatusLoading = false
    updateControllerStatus()
  }
}

/** Only the card's text changes, so focus and a running key capture stay. */
function updateControllerStatus(): void {
  const host = el('controller-status')
  if (host) host.innerHTML = controllerStatusHtml()
}

function controllerStatusHtml(): string {
  const status = controllerStatus
  if (controllerStatusLoading) return '<span class="setting-label">Checking controller\u2026</span>'
  if (!status) return '<p class="setting-desc">Unavailable</p>'
  const slots = status.xinput_slots
  const found = slots.length
    ? t('XInput controllers found: {0} (slots: {1})', slots.length, slots.join(', '))
    : t('No XInput controller found. PlayStation controllers are read directly and are not listed here.')
  return `<span class="setting-label">${esc(found)}</span>
    ${status.remap_apps.length ? `<p class="setting-desc">${esc(t('Remap or input apps running: {0}', status.remap_apps.join(', ')))}</p>` : ''}
    ${status.steam_running && !slots.length ? '<p class="setting-desc">If your controller does not respond or buttons feel swapped, turn off Steam Input for TEQUILA (when added to Steam) and check any remap app.</p>' : ''}`
}

function padActionLabel(action: string): string {
  const button = action.startsWith('pad:') && padBindButtons.find(b => b.key === action.slice(4))
  if (button) return t('Acts as {0}', t(button.label))
  if (action.startsWith('macro_')) return t('Macro {0}', action.slice(6))
  if (action.startsWith('trainer:')) return t('Trainer: {0}', action.slice(8))
  return t(padBindActions.find(a => a.key === action)?.label ?? action)
}

function renderPadBindings(): string {
  const dim = getFieldDimState('padMenu')
  const bound = padBindings?.buttons ?? {}
  const off = dim.disabled || !padBindings ? ' disabled' : ''
  const dimmed = dim.disabled ? ' is-dimmed' : ''
  const lost = lostButtons(bound).map(key => t(padBindButtons.find(b => b.key === key)!.label))
  const about = dim.offHint
    ?? (config.paths.dataDir
      ? 'Changes count from the next start. The game keeps its own button prompts. Combinations and macros in settings.ini stay as they are.'
      : 'Configure Data Directory in Settings → Game & Paths to save settings.ini.')
  const rows = padBindButtons.map(({ key, label, description }) => {
    const now = bound[key] ?? 'default'
    const actions = [...padBindActions.map(a => a.key), ...moreActions(key, bound[key], padBindings?.macros ?? [])]
    return `
      <div class="setting-row${dimmed}${now === 'default' ? '' : ' is-modified'}" data-row-key="padBind-${key}">
        <div class="setting-info">
          <div class="setting-label-row">
            <label class="setting-label" for="pad-bind-${key}">${esc(label)}</label>
            <span class="mod-dot" title="Modified from default"></span>
          </div>
          ${description ? `<p class="setting-desc">${esc(description)}</p>` : ''}
        </div>
        <div class="setting-control-cell wide">
          <div class="select-wrap">
            <select id="pad-bind-${key}" class="select-native" data-pad-bind="${key}"${off}>
              ${actions.map(a => `<option value="${esc(a)}" data-no-i18n${a === now ? ' selected' : ''}>${esc(padActionLabel(a))}</option>`).join('')}
            </select>
            <span class="select-chevron">${icons.chevron}</span>
          </div>
        </div>
      </div>`
  }).join('')
  return `
    <details class="card adv-disclosure" id="pad-binds-disclosure"${padBindsOpen ? ' open' : ''}>
      <summary>
        <span class="card-head-left">
          <span class="card-title">Controller Buttons</span>
          <span class="card-subtitle">What each button of the controller does in the game</span>
        </span>
        <span class="chevron">${icons.chevron}</span>
      </summary>
      <div class="flat-rows inset">
        <div class="setting-row${dimmed}" data-row-key="padBindings">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">Rebind controller buttons</span>
            </div>
            <p class="setting-desc">${esc(about)}</p>
            ${lost.length && !dim.disabled ? `<p class="pad-chord-warning" role="alert" data-no-i18n>${esc(t('No button of the controller does this in the game any more: {0}', lost.join(', ')))}</p>` : ''}
          </div>
          <div class="setting-control-cell">
            <button type="button" class="btn sm" id="pad-binds-reset" data-pad-binds-reset="1"${off || (Object.keys(bound).length ? '' : ' disabled')}>Reset buttons</button>
          </div>
        </div>
        ${rows}
      </div>
    </details>`
}

function renderKeybindsTab(): string {
  // These launch options are independent of bindings.ini, even if reading the file fails.
  const launchControls = `
    <div class="adv-section">
      <h3 class="adv-section-title">General</h3>
      <div class="flat-rows">${renderFieldByKey('keyboardMouse')}</div>
    </div>

    <div class="adv-section">
      <h3 class="adv-section-title">Controllers</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info" id="controller-status" role="status">${controllerStatusHtml()}</div>
          <div class="setting-control-cell">
            <button type="button" class="btn sm" data-action="refresh-controller-status">${icons.refresh}<span>Refresh</span></button>
          </div>
        </div>${renderFieldByKey('padMenu')}${renderPadChordRow()}${dualsenseFields.map(renderFieldByKey).join('')}</div>
    </div>

    ${renderPadBindings()}`

  if (bindingsLoading && !bindingsState) {
    return `${launchControls}<div class="empty-state">Loading bindings.ini…</div>`
  }
  if (!bindingsState) {
    return `${launchControls}<div class="empty-state">${esc(bindingsError || 'Could not load bindings.ini.')}
      <div style="margin-top:10px"><button type="button" class="btn sm" data-action="reload-bindings">${icons.refresh}<span>Retry</span></button></div>
    </div>`
  }
  const b = bindingsState
  const aimSliderPct = Math.max(0, Math.min(100, ((b.aimSensitivity - 0.0001) / (0.01 - 0.0001)) * 100))
  const stickSliderPct = Math.max(0, Math.min(100, ((b.sensitivity - 0.01) / (0.5 - 0.01)) * 100))

  const groupsHtml = keybindGroups
    .map(group => {
      const rowsHtml = group.actions
        .map(action => {
          const prompt = HOTKEYS.includes(action.key) ? t('Press key…') : t('Press key / mouse…')
          const bound = boundKeys(action.key, b.keys)
          const isCapturingHere = capturingBind?.action === action.key
          const pillsHtml = bound
            .map((token, idx) => {
              if (isCapturingHere && capturingBind?.index === idx) {
                return `<span class="kb-capture-box">
                  <span class="kb-capture-prompt">${esc(prompt)}</span>
                  <button type="button" class="btn sm ghost" data-kb-bind-esc="1" title="Bind Escape key">Esc</button>
                  <button type="button" class="btn sm ghost" data-kb-cancel="1">Cancel</button>
                </span>`
              }
              return `<span class="kb-pill">
                <button type="button" class="kb-pill-key" data-kb-capture="${esc(action.key)}" data-kb-index="${idx}" title="Click to rebind (${esc(token)})">${esc(formatKeyLabel(token))}</button>
                <button type="button" class="kb-pill-remove" data-kb-remove="${esc(action.key)}" data-kb-index="${idx}" aria-label="Remove ${esc(token)} from ${esc(action.label)}">${icons.close}</button>
              </span>`
            })
            .join('')

          const addCaptureHtml =
            isCapturingHere && capturingBind?.index === null
              ? `<span class="kb-capture-box">
                  <span class="kb-capture-prompt">${esc(prompt)}</span>
                  <button type="button" class="btn sm ghost" data-kb-bind-esc="1" title="Bind Escape key">Esc</button>
                  <button type="button" class="btn sm ghost" data-kb-cancel="1">Cancel</button>
                </span>`
              : `<button type="button" class="kb-add-btn" data-kb-capture="${esc(action.key)}">${bound.length ? '+ Add' : '+ Bind'}</button>`

          return `
            <div class="setting-row">
              <div class="setting-info">
                <div class="setting-label-row">
                  <span class="setting-label">${esc(action.label)}</span>
                  <span class="kb-pad-tag">${esc(action.pad)}</span>
                </div>
                <p class="setting-desc">${esc(action.description)}</p>
              </div>
              <div class="setting-control-cell">
                <div class="kb-pills">${pillsHtml}${addCaptureHtml}</div>
              </div>
            </div>`
        })
        .join('')

      if (group.collapsible) {
        return `
          <details class="card adv-disclosure" id="kb-look-disclosure"${lookKeysOpen ? ' open' : ''}>
            <summary>
              <span class="card-head-left">
                <span class="card-title">${esc(group.title)}</span>
                <span class="card-subtitle">Hold Alt + mouse or use I/J/K/L for 360° minigames (hotwiring, lockpicking, fishing)</span>
              </span>
              <span class="chevron">${icons.chevron}</span>
            </summary>
            <div class="flat-rows inset">${rowsHtml}</div>
          </details>`
      }

      return `
        <div class="adv-section">
          <h3 class="adv-section-title">${esc(group.title)}</h3>
          ${group.description ? `<p class="setting-desc kb-group-desc">${esc(group.description)}</p>` : ''}
          <div class="flat-rows">${rowsHtml}</div>
        </div>`
    })
    .join('')

  return `
    ${b.warnings?.length ? `<div class="callout" role="alert">${b.warnings.map(esc).join('<br>')}</div>` : ''}
    <div class="kb-toolbar">
      <div class="kb-toolbar-meta">
        <span class="kb-toolbar-path" title="${esc(bindingsPath)}">${esc(bindingsPath || 'bindings.ini')}${bindingsExists ? '' : ' (will be created on edit)'}</span>
        <span class="kb-toolbar-hint">Click any binding to rebind with keyboard, mouse buttons (LMB–MB5), or scroll wheel. Esc cancels capture.</span>
      </div>
      <button type="button" class="btn sm ghost" data-action="reload-bindings" title="Reload bindings.ini from disk">
        ${icons.refresh}<span>Reload</span>
      </button>
    </div>

    <div class="callout">
      <div class="callout-body">
        <span class="callout-icon">${icons.info}</span>
        <span class="callout-text"><strong>In-game preset: Classic.</strong> Make sure the game's in-game controller scheme (<strong>Pause → Settings → Controls</strong>) is set to <strong>Classic</strong> so <strong>Shift</strong> sprints, <strong>Ctrl</strong> crouches, <strong>Space</strong> jumps, and PC key prompts match your bindings.</span>
      </div>
    </div>

    ${launchControls}

    <div class="adv-section">
      <h3 class="adv-section-title">Mouse, Aim &amp; Sprint</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Native 1:1 Mouse Aim</span></div>
            <p class="setting-desc">Hooks the game camera for raw 1:1 mouse input without stick acceleration.</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="nativeAim"${b.nativeAim ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">1:1 Aim Sensitivity</span></div>
            <p class="setting-desc">Radians per mouse count when Native 1:1 Aim is enabled (default 0.0015).</p>
          </div>
          <div class="setting-control-cell">
            <div class="kb-sens-control">
              ${rangeHtml(aimSliderPct, `class="range" data-kb-range="aimSensitivity" min="0.0001" max="0.01" step="0.0001"
                value="${Math.min(0.01, Math.max(0.0001, b.aimSensitivity))}"`)}
              <input type="number" class="input num" data-kb-num="aimSensitivity" min="0.00005" max="0.05" step="0.0001"
                value="${b.aimSensitivity}">
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Stick Look Sensitivity</span></div>
            <p class="setting-desc">Fallback right-stick deflection per pixel when Native Aim is off or in weapon wheel (default 0.135).</p>
          </div>
          <div class="setting-control-cell">
            <div class="kb-sens-control">
              ${rangeHtml(stickSliderPct, `class="range" data-kb-range="sensitivity" min="0.01" max="0.5" step="0.005"
                value="${Math.min(0.5, Math.max(0.01, b.sensitivity))}"`)}
              <input type="number" class="input num" data-kb-num="sensitivity" min="0.005" max="5" step="0.005"
                value="${b.sensitivity}">
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Invert Y-Axis</span></div>
            <p class="setting-desc">Swaps vertical up and down look direction for 1:1 mouse aim.</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="invertY"${b.invertY ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Menu &amp; Map Mouse Cursor</span></div>
            <p class="setting-desc">Enables hover selection, left/right click, wheel scroll, and map dragging with the mouse.</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="menuMouse"${b.menuMouse ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">On-Screen Button Prompts</span></div>
            <p class="setting-desc">Shows PC keyboard key caps matching your bindings.ini, PlayStation symbols, or Xbox icons (applies on next launch).</p>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Button Prompts">${promptStyleOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-prompts="${esc(opt.value)}" aria-pressed="${b.prompts === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Native PC Actions</span></div>
            <p class="setting-desc">Hooks the title's native control system for H headlights, G quick-throw, X shoulder swap, Ctrl dive, RMB drive-by aim, and 0 ms minigame detection.</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="nativeActions"${b.nativeActions ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Scroll-Wheel Weapon Switch</span></div>
            <p class="setting-desc">Scroll wheel cycles weapons on foot and items inside the Weapon Wheel (Map zoom and Menus unaffected).</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="wheelWeaponSwitch"${b.wheelWeaponSwitch ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Per-Seat Keyboard Driving &amp; Aircraft</span></div>
            <p class="setting-desc">W/S gas &amp; brake, Space handbrake (cars) / boat jump (boats) / Auto Drive (Cinematic), Q/E aircraft yaw. F5 toggles off live.</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-kb-bool="keyboardDriving"${b.keyboardDriving ? ' checked' : ''}>
              <span class="switch-track"></span>
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Vehicle Camera Auto-Center</span></div>
            <p class="setting-desc">Auto holds the camera free for 1.5s after mouse motion (classic PC feel). F8 cycles live in-game.</p>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Vehicle Camera Auto-Center">${autoCenterOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-autocenter="${esc(opt.value)}" aria-pressed="${b.vehicleAutoCenter === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Sprint Mode</span></div>
            <p class="setting-desc">Only used if you bind an extra Auto-Sprint key (Shift already sprints on Classic via A).</p>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="radiogroup" aria-label="Sprint Mode">${sprintModeOptions
              .map(
                opt =>
                  `<button type="button" class="seg-btn" data-kb-sprint="${esc(opt.value)}" aria-pressed="${b.sprintMode === opt.value}">${esc(opt.label)}</button>`,
              )
              .join('')}</div>
          </div>
        </div>
      </div>
    </div>

    ${groupsHtml}`
}

/** Whose work is in Tequila, in short: ATTRIBUTION.md, which comes with it, says all of it. The names stay as they are
 *  in every language. */
const CREDITS: [string, string][] = [
  ['Tequila', 'recompdev · Xmarc'],
  ['Base, shader translator and launcher', 'VK (skuzadev, ≤ v0.9.2)'],
  ['Stability, Max Ray Tracing, DualSense audio', 'larp-more-better (≤ v0.8.1)'],
  ['Native PC renderer', 'Hustler (CoinTosser) · Darner (TrustNo1, v2026.12.23.01–24.04) · LarpSandwich Native (MochaMishu)'],
  ['Benchmark and test flights', 'VIrage (VIrage-bench)'],
  ['Mod loader and pipeline list', 'LarpCity (gamingwithhomie69, deebsy, SASKOMANDO, wh0am-i)'],
  ['Controller lights', 'PadLights (WaterFB)'],
  ['Ultrawide', 'VI-Ultrawide (outcome) · moistman7'],
  ['Performance, shadows, weather and fixes', 'Whiskey (nerofrizzy) · NEAT (clemthohere) · larp-weather-fix (sov87) · Beer (readmet3xt-lab) · DarlingLucia'],
  ['DualSense audio and lights, photo capture, Discord, mod order', 'Marc Mas'],
  ['Liquid Glass and game profiles', 'zadyma (aspyr1g) · tested by Kole (kole07139)'],
  ['Native rendering, VIPT, free camera and Fast-Stream Cache', 'thefrizzynero · noasden · Cobalt · Xiaohu · EngineHook'],
  ['DualSense triggers, haptics and car feedback', 'freshdyn0 · ranyery · lagman · MochaMishu · BailufanSy'],
  ['Mod tools, ANR, journal and performance', 'albiiced · aa-stdioh · SPIN0ZAi'],
  ['Release notes, runtime fixes and controls', 'ranyery · napfkuchen1 · kole07139 · rx9009'],
  ['Lighting, reflections and map fixes', 'Alfex (AlfexDev) · breakwinz · r3d (3DpCode) · PETETHEGREEK516 · itsvynys'],
  ['Stability and compatibility', 'BadmanMassive · BUZZARDGTA · KevinParnell'],
  ['FPS caps, shader progress, launcher', 'CubanLegend · Katkat95'],
]

function renderVersionRollbackSection(): string {
  const busy = isBusyProcess() || runtimeBusy || updateInstalling
  const selected = releasesList?.find(r => r.tag === selectedReleaseTag) ?? releasesList?.[0]
  const canSwitch = Boolean(selected && !selected.isCurrent && !busy && !releasesLoading)
  const formatReleaseLabel = (r: ReleaseEntry): string => {
    const date = r.publishedAt ? r.publishedAt.slice(0, 10) : ''
    const bits = [
      `v${r.version}`,
      r.isCurrent ? t('(Installed)') : '',
      r.prerelease ? t('Pre-release') : '',
      date,
    ].filter(Boolean)
    return bits.join(' · ')
  }

  let bodyControls = `
    <button type="button" class="btn sm" data-action="load-releases"${releasesLoading || updateInstalling ? ' disabled' : ''}>
      ${icons.refresh}<span>${releasesLoading ? 'Loading…' : 'Load versions'}</span>
    </button>`

  if (releasesList) {
    if (releasesList.length === 0) {
      bodyControls = `
        <span class="setting-desc rollback-empty">No verifiable releases found.</span>
        <button type="button" class="btn sm" data-action="load-releases"${releasesLoading || updateInstalling ? ' disabled' : ''}>
          ${icons.refresh}<span>Reload</span>
        </button>`
    } else {
      bodyControls = `
        <div class="rollback-controls">
          <div class="select-wrap rollback-select-wrap">
            <select id="rollback-release-select" class="select-native" data-rollback-select${busy ? ' disabled' : ''}>
              ${releasesList
                .map(
                  r =>
                    `<option value="${esc(r.tag)}"${selected?.tag === r.tag ? ' selected' : ''}>${esc(formatReleaseLabel(r))}</option>`,
                )
                .join('')}
            </select>
            <span class="select-chevron">${icons.chevron}</span>
          </div>
          <button type="button" class="btn sm primary" data-action="switch-release"${canSwitch ? '' : ' disabled'}>
            ${icons.download}<span>Switch Version</span>
          </button>
          <button type="button" class="btn sm ghost" data-action="load-releases"${releasesLoading || updateInstalling ? ' disabled' : ''} title="Refresh version list">
            ${icons.refresh}<span>Refresh</span>
          </button>
        </div>`
    }
  }

  return `
      <div class="adv-section" id="version-rollback-section">
        <h3 class="adv-section-title">Switch / Rollback Version</h3>
        <div class="flat-rows">
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Install another TEQUILA release</span>
              </div>
              <p class="setting-desc">Switch to an earlier or newer verified release from GitHub. Downloads are verified with SHA-256 and keep your saves, settings, and mods intact.</p>
              ${releasesError ? `<p class="pad-chord-warning" role="alert">${esc(releasesError)}</p>` : ''}
              ${releasesStale && !releasesError ? `<p class="pad-chord-warning" role="status">${esc(t(STALE_VERSIONS))}</p>` : ''}
            </div>
            <div class="setting-control-cell wide">
              ${bodyControls}
            </div>
          </div>
          ${GLASS ? renderFieldByKey('allowDevUpdates') : ''}
        </div>
      </div>`
}

/** From the version menu, which has only the newest ones, to the section with every release. */
async function showAllVersions(): Promise<void> {
  capturingBind = null
  search = ''
  const box = el<HTMLInputElement>('setting-search')
  if (box) box.value = ''
  settingsTab = VERSIONS_TAB
  if (tab === 'Settings') drawSettingsTabContent()
  else selectTab('Settings')
  const show = () => el('version-rollback-section')?.scrollIntoView({ block: 'center' })
  show()
  if (!releasesList) await runAction('load-releases')
  if (tab !== 'Settings' || settingsTab !== VERSIONS_TAB) return
  show()
  const section = el('version-rollback-section')
  section?.querySelector<HTMLElement>('select, button')?.focus({ preventScroll: true })
}

/** What of a release is needed to change to it. */
type SwitchTarget = Pick<ReleaseEntry, 'tag' | 'version' | 'source' | 'assetUrl' | 'checksumsUrl' | 'isCurrent' | 'isNewer' | 'candidate'>

function askBeforeVersionSwitch(entry: SwitchTarget): Promise<boolean> {
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  const points = [
    t('If v{0} does not start, this version comes back by itself.', entry.version),
    t('Shaders may have to be prepared again.'),
  ]
  if (!entry.isNewer) {
    points.push(
      t('Options that v{0} does not know are at their defaults there. They are kept for when you come back.', entry.version),
      t('To come back, install the update that v{0} offers.', entry.version),
    )
  }
  dialog.setAttribute('aria-labelledby', 'rollback-title')
  dialog.setAttribute('aria-describedby', entry.candidate ? 'rollback-body rollback-experimental' : 'rollback-body')
  dialog.innerHTML = `
    <h2 id="rollback-title" data-no-i18n>${esc(t('Switch to TEQUILA v{0}?', entry.version))}</h2>
    <p id="rollback-body" data-no-i18n>${esc(
      t(
        'TEQUILA will download and SHA-256 verify {0} ({1}), replace the launcher and core files, and restart automatically. Your saves, settings, and mods will stay intact.',
        entry.tag,
        entry.source,
      ),
    )}</p>
    ${entry.candidate ? `<p id="rollback-experimental" class="ask-experimental" data-no-i18n>${esc(t('This is an experimental test version, not a finished release. It can have bugs or crash.'))}</p>` : ''}
    <ul class="ask-points" data-no-i18n>${points.map(point => `<li>${esc(point)}</li>`).join('')}</ul>
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
      <button type="button" class="btn primary" data-answer="confirm">Switch &amp; Restart</button>
    </div>`
  document.body.append(dialog)
  return new Promise(resolve => {
    dialog.addEventListener('click', event => {
      const button = (event.target as Element).closest<HTMLElement>('[data-answer]')
      if (button) dialog.close(button.dataset.answer)
    })
    dialog.addEventListener('keydown', event => event.stopPropagation())
    dialog.addEventListener('close', () => {
      dialog.remove()
      resolve(dialog.returnValue === 'confirm')
    })
    dialog.showModal()
    dialog.focus()
  })
}

function renderAbout(): string {
  const credits = CREDITS.map(
    ([part, names]) => `<p class="about-credit"><strong>${part}</strong> · <span data-no-i18n>${esc(names)}</span></p>`,
  ).join('')
  return `
      <div class="adv-section about-section" id="about-tequila">
        <h3 class="adv-section-title">About</h3>
        <p class="about-line"><span data-no-i18n>Tequila v${esc(boot?.appVersion || packageVersion)}</span>
          <button type="button" class="link-btn about-replay" data-action="replay-intro">Replay intro</button></p>
        <div class="about-credits">${credits}</div>
        <p class="about-credit">Fork of VK, licensed under GPL-3.0-or-later. ATTRIBUTION.md lists every author, version and library.</p>
      </div>`
}

/** The settings tab that is drawn, and where each of them was left. */
let drawnSettingsTab: SettingsTab | undefined
const settingsPlaces = new Map<SettingsTab, number>()

/** Notes where the page and the control in use are. What it returns puts both back once the tab is drawn anew. */
function holdPlace(host: HTMLElement): () => void {
  const canvas = el(GLASS ? 'glass-scroll' : 'canvas')
  const same = drawnSettingsTab === settingsTab && host.childElementCount > 0
  if (drawnSettingsTab && !same && canvas && host.childElementCount) settingsPlaces.set(drawnSettingsTab, canvas.scrollTop)
  drawnSettingsTab = settingsTab
  if (!canvas || !same) {
    return () => {
      host.style.paddingBottom = ''
      if (canvas) canvas.scrollTop = foundSetting ? 0 : settingsPlaces.get(settingsTab) ?? 0
    }
  }
  const scroll = canvas.scrollTop
  const view = canvas.getBoundingClientRect()
  const active = document.activeElement instanceof HTMLElement && host.contains(document.activeElement) ? document.activeElement : undefined
  const seen = (e: HTMLElement): boolean => {
    const box = e.getBoundingClientRect()
    return box.height > 0 && box.bottom > view.top && box.top < view.bottom
  }
  const row = active && seen(active) ? active : [...host.querySelectorAll<HTMLElement>('[data-row-key]')].find(seen)
  const name = row ? nameOf(row, CSS.escape) : ''
  const activeName = active ? nameOf(active, CSS.escape) : ''
  const rowName = active?.closest<HTMLElement>('[data-row-key]')?.dataset.rowKey
  const before = row?.getBoundingClientRect().top ?? 0
  return () => {
    host.style.paddingBottom = ''
    const next = activeName ? host.querySelector<HTMLElement>(activeName) : null
    if (next && next !== document.activeElement) next.focus({ preventScroll: true })
    const mark = (name ? host.querySelector<HTMLElement>(name) : null) ??
      (rowName ? host.querySelector<HTMLElement>(`[data-row-key="${CSS.escape(rowName)}"]`) : null)
    if (!mark || foundSetting) return
    canvas.scrollTop = scroll
    const to = scrollFor({ before, after: mark.getBoundingClientRect().top, scroll: canvas.scrollTop, most: canvas.scrollHeight - canvas.clientHeight })
    if (to.room) host.style.paddingBottom = `${to.room}px`
    canvas.scrollTop = to.scroll
  }
}

function drawSettingsTabContent(): void {
  const host = el('settings-content')
  if (!host) return

  // Update underline tabs active state
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-settings-tab]')) {
    const active = btn.dataset.settingsTab === settingsTab
    btn.setAttribute('aria-selected', String(active))
  }

  // Update Reset Tab button label/visibility
  const resetBtn = el<HTMLButtonElement>('reset-tab-btn')
  if (resetBtn) {
    resetBtn.hidden = settingsTab === 'game' || settingsTab === 'debug' || settingsTab === 'launcher' || settingsTab === 'modified'
  }
  updateResetButtons()

  if (settingsTab === 'keybinds' && !bindingsState && !bindingsLoading && !bindingsError) {
    void refreshBindings()
  }
  if (settingsTab === 'keybinds' && controllerStatus === undefined) void refreshControllerStatus()
  if (settingsTab === 'sound') void refreshAudioOutputs()
  if (settingsTab === 'advanced') void measureFastStream()
  if (settingsTab === VERSIONS_TAB && !releasesList && !releasesLoading && !releasesAutoLoaded) {
    releasesAutoLoaded = true
    void runAction('load-releases')
  }
  settingsSearch.stale()
  const back = holdPlace(host)
  host.innerHTML = settingsTabHtml(settingsTab, search)
  if (GLASS) decorateSettings(host)
  lightFoundSetting()
  back()
  if (settingsTab === VERSIONS_TAB || settingsTab === 'interface') updateChrome()
  if (settingsTab === 'debug') debugTab.drawn()
}

/** Water sparkles on AMD cannot be told from here, and the workaround costs frames: AMD cards are told of it, nobody is switched. */
function renderWaterSparkleCallout(): string {
  if (hardware?.vendorId !== 0x1002 || config.launch.waterSparkles || getFieldDimState('waterSparkles').disabled) return ''
  return `
    <div class="callout" role="note">
      <div class="callout-body">
        <span class="callout-icon">${icons.info}</span>
        <p class="callout-text">
          <strong>Sparkling or flashing water on your Radeon?</strong> <span>Turn on the Water sparkle workaround. It may reduce performance, and you can turn it off again in Settings &gt; Advanced.</span>
        </p>
      </div>
      <div class="callout-actions">
        <button type="button" class="btn sm primary" data-action="water-sparkles-on">Turn on workaround</button>
      </div>
    </div>`
}

function renderFold(id: string, title: string, rows: string[]): string {
  if (!rows.length) return ''
  return `
        <details class="adv-fold" data-fold="${esc(id)}"${openFolds.has(id) ? ' open' : ''}>
          <summary><span class="adv-fold-title">${esc(title)}</span><span class="adv-fold-count">${rows.length}</span><span class="chevron">${icons.chevron}</span></summary>
          <div class="flat-rows">${rows.join('')}</div>
        </details>`
}

/** The sections of a tab, `underFirst` below the first (what changes with its rows then does not push them). Rows that do nothing now are folded away with the reason on each; a filter shows all it finds. */
function renderLayout(id: SettingsTab, found?: (key: string, title: string) => boolean, underFirst = ''): string {
  const row = (key: string): string =>
    key === 'display_mode' ? renderFieldByKey(key) + renderDisplaySelectorRow() : renderFieldByKey(key)
  return (settingsLayout[id] ?? [])
    .map((section, n) => {
      const rows = (keys: string[]): string[] => keys.map(row).filter(Boolean)
      let body: string
      if (found) {
        body = rows([...section.keys, ...(section.more ?? [])].filter(key => found(key, section.title))).join('')
        if (body) body = `<div class="flat-rows">${body}</div>`
      } else {
        const fold = foldSection(section, key => getFieldDimState(key).disabled)
        const shown = rows(fold.shown)
        body = (shown.length ? `<div class="flat-rows">${shown.join('')}</div>` : '') +
          renderFold(`${id}-${n}-more`, 'More options', rows(fold.more)) +
          renderFold(`${id}-${n}-idle`, 'Not used with your current choices', rows(fold.idle))
      }
      return body && `
      <div class="adv-section">
        <h3 class="adv-section-title">${esc(section.title)}</h3>
        ${body}
      </div>${n ? '' : underFirst}`
    })
    .join('')
}

/** The tool's settings a tab has, while its mode is chosen. */
function renderExternal(tool: ExternalTool, where: ExternalField['tab']): string {
  if (!external || fgMode(config.launch) !== tool) return ''
  const card = { nvidia: isNvidiaGpu(), rtx50: isRtx50Gpu(), streamline: mfgStatus?.streamline, maker: fgMaker(fgState()), input: optiInput(), output: optiOutput(), values: external.values }
  const locked = gameRuns() ? ' disabled' : ''
  const rows = externalFields.filter(f => f.tool === tool && f.tab === where && externalUsed(f, card)).map(f => {
    const value = external!.values[f.id]
    const id = `ext-${f.id.replaceAll('.', '-')}`
    const keep = f.ownNames ? ' data-no-i18n' : ''
    const control = f.kind === 'choice' && f.choices!.length > 3
      ? `<select id="${id}" class="select-native" data-ext="${f.id}"${locked}>${[['default', 'Auto'], ...f.choices!].map(([v, name], n) =>
          `<option value="${v}"${(value ?? 'default') === v ? ' selected' : ''}${n ? keep : ''}>${esc(name)}</option>`).join('')}</select>`
      : f.kind === 'choice'
      ? `<div class="segmented" role="group" aria-label="${esc(f.label)}">${[['default', 'Auto'], ...f.choices!].map(([v, name], n) =>
          `<button type="button" class="seg-btn" data-ext="${f.id}" data-ext-value="${v}" aria-pressed="${(value ?? 'default') === v}"${n ? keep : ''}${locked}>${esc(name)}</button>`).join('')}</div>`
      : f.kind === 'switch'
      ? `<div class="segmented" role="group" aria-label="${esc(f.label)}">${(['default', 'off', 'on'] as const).map(v =>
          `<button type="button" class="seg-btn" data-ext="${f.id}" data-ext-value="${v}" aria-pressed="${(value ?? 'default') === v}"${locked}>${{ default: 'Auto', off: 'Off', on: 'On' }[v]}</button>`).join('')}</div>`
      : `<div class="num-wrap ${f.unit ? 'has-unit' : ''}">
          <input id="${id}" class="input" type="number" data-ext="${f.id}" value="${esc(value ?? '')}" min="${f.min}" max="${f.max}" step="${f.step}" placeholder="${esc(f.placeholder ?? '')}"${locked}>
          ${f.unit ? `<span class="num-unit">${f.unit}</span>` : ''}
        </div>`
    return `
      <div class="setting-row${value === undefined ? '' : ' is-modified'}" data-row-key="${f.id}">
        <div class="setting-info">
          <div class="setting-label-row"><label class="setting-label"${control.includes(`id="${id}"`) ? ` for="${id}"` : ''}>${esc(f.label)}</label><span class="mod-dot" title="Modified from default"></span></div>
          <p class="setting-desc">${esc(f.description)}</p>
        </div>
        <div class="setting-control-cell${f.kind === 'number' ? ' num-cell' : ''}">${control}</div>
      </div>`
  })
  const name = tool === 'optiscaler' ? 'OptiScaler' : 'MFG-Unlocker'
  const file = tool === 'optiscaler' ? external.optiscalerFile : external.unlockerFile
  // OptiScaler.ini, [Menu]: "without this option OptiScaler will disable all FG features".
  const menuOff = tool === 'optiscaler' && where === 'framegen' && external.values['opti.Menu.OverlayMenu'] === 'off'
    ? `<div class="fg-note is-warn"><p>OptiScaler’s menu is switched off in its file. Its frame generation needs it.</p><span class="fg-note-acts"><button type="button" class="btn sm primary" data-ext="opti.Menu.OverlayMenu" data-ext-value="default"${locked}>Turn on</button></span></div>`
    : ''
  return `
      <div class="adv-section">
        <h3 class="adv-section-title" data-no-i18n>${name}</h3>
        ${menuOff}<div class="flat-rows">${rows.join('')}</div>
        <p class="setting-desc ext-file" data-no-i18n>${esc(t('Kept in {0}’s own file. Everything else in it is changed only in its menu ({1}) while you play.',
          name, tool === 'optiscaler' ? 'Insert' : 'Backspace'))}<br><code>${esc(file)}</code></p>
      </div>`
}

/** OptiScaler can put a model of its own before the one chosen here. */
function optiModelNote(key: string): string {
  if (key !== 'dlss_preset' || !config.launch.optiscalerXefg || external?.values['opti.DLSS.RenderPresetOverride'] !== 'on') return ''
  return `<p class="setting-desc mfg-status" data-state="off">OptiScaler has its own DLSS model set, which goes before this one.</p>
        <button type="button" class="btn sm" data-ext="opti.DLSS.RenderPresetOverride" data-ext-value="default">Use the model chosen here</button>`
}

const FG_MODE_TEXT: Record<FgMode, { name: string; about: string }> = {
  normal: { name: 'Normal', about: 'The game’s own frame generation: DLSS, AMD FSR or Intel XeSS. No wrapper or unlocker is loaded.' },
  optiscaler: { name: 'OptiScaler', about: 'You choose what makes the frames: Intel XeSS up to 6×, NVIDIA DLSS or AMD FSR.' },
  mfg: { name: 'MFG', about: 'MFG-Unlocker: DLSS up to 4×, or Intel XeSS up to 6×.' },
}

const FG_NAMES: Record<FgMaker, string> = {
  off: 'Off', auto: 'Auto', dlss: 'DLSS', fsr: 'AMD FSR', xess: 'Intel XeSS', anr: 'ANR', xemfg: 'XeMFG', optiscaler: 'OptiScaler',
}

function fgModeBlocked(mode: FgMode): string {
  return mode === 'optiscaler' ? getFieldDimState('optiscalerXefg').offHint ?? '' : ''
}

/** Only the mode changes. What was chosen in the others, and the game's own settings, stay for the way back. */
function chooseFgMode(mode: FgMode): void {
  if (!FG_MODES.includes(mode) || mode === fgMode(config.launch) || fgModeBlocked(mode)) return
  Object.assign(config.launch, modeChanges(mode))
  void saveConfig().catch(() => undefined)
  settleFrameCounts()
  flashSaved(`Saved · ${FG_MODE_TEXT[mode].name}`)
  refreshSettingsViewPreservingFocus()
}

function chooseFgMaker(maker: FgMaker): void {
  if (!fgMakers(fgMode(config.launch), isNvidiaGpu(), optiInput()).includes(maker) || fgMakerBlocked(maker)) return
  const change = makerChanges(maker, fgState())
  Object.assign(config.launch, change.launch)
  if (Object.keys(change.launch).length) void saveConfig().catch(() => undefined)
  for (const [key, value] of Object.entries(change.settings)) saveTitleSetting(key, value)
  settleFrameCounts()
  flashSaved(`Saved · ${FG_NAMES[maker]}`)
  refreshSettingsViewPreservingFocus()
}

/** The three ways to start the game. Exactly one is on. */
function renderFgModes(): string {
  const now = fgMode(config.launch)
  return `
    <div class="fg-modes" role="radiogroup" aria-label="Launch mode">${FG_MODES.map(mode => {
      const why = mode === now ? '' : fgModeBlocked(mode)
      return `
      <button type="button" class="fg-mode" role="radio" aria-checked="${mode === now}" data-fg-mode="${mode}"${why ? ' disabled' : ''}>
        <strong>${FG_MODE_TEXT[mode].name}</strong>
        <span>${esc(why || FG_MODE_TEXT[mode].about)}</span>
      </button>`
    }).join('')}
    </div>`
}

function fgMakerBlocked(maker: FgMaker): string {
  if (maker === 'xemfg' && config.launch.dlssInt8 !== 'off') return 'Not together with DLSS INT8. Choose XeSS as its frame generation engine instead.'
  if (maker === 'dlss' && !dlssMost()) return 'DLSS makes no frames on this card in this mode.'
  if (maker === 'anr') return anrBlocked()
  return ''
}

/** What makes the frames inside the mode: it stands for Frame Generation's switch, its generator and XeMFG's option. */
function renderFgMakerRow(): string {
  const mode = fgMode(config.launch)
  const makers = fgMakers(mode, isNvidiaGpu(), optiInput())
  if (makers.length < 2) return ''
  const now = fgMaker(fgState())
  const buttons = makers.map(maker => {
    const why = maker === now ? '' : fgMakerBlocked(maker)
    return `<button type="button" class="seg-btn" data-fg-maker="${maker}" aria-pressed="${maker === now}"${why ? ` disabled title="${esc(why)}"` : ''}>${FG_NAMES[maker]}</button>`
  }).join('')
  const about = mode === 'mfg' ? 'DLSS keeps NVIDIA’s model. XeMFG makes the frames with Intel XeSS instead.'
    : mode === 'optiscaler' ? 'Takes the place of DLSS Frame Generation, which stays on in the game. FG Input and FG Output below say how the frames are made.'
    : 'Auto takes DLSS on GeForce RTX cards and FSR on others.'
  return `
    <div class="setting-row" data-row-key="fgMaker">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Frames made by</span>${now === 'anr' ? '<span class="exp-badge">Experimental</span>' : ''}</div>
        <p class="setting-desc">${about}</p>
        ${mode === 'normal' ? `<p class="setting-desc">${esc(anrNotes.frame_generator)}</p>` : ''}
        ${now === 'anr' && anrBlocked() ? `<p class="setting-desc mfg-status" data-state="missing">${esc(anrBlocked())}</p>` : ''}
      </div>
      <div class="setting-control-cell"><div class="segmented" role="group" aria-label="Frames made by">${buttons}</div></div>
    </div>`
}

/** How many frames for each real one, with only what the chosen way can do. */
function renderFgMultiplierRow(): string {
  const now = expectedFrames(fgState())
  const dim = getFieldDimState('frame_generation')
  let control: string
  if (now.maker !== 'xemfg' && now.shows === null) {
    control = '<span class="fg-fixed">Auto</span>'
  } else if (now.maker === 'optiscaler') {
    const field = launchFields.find(f => f.key === 'optiscalerXefgMultiplier')!
    control = renderSegmentedHtml('option', field.key, String(optiscalerTimes()), optiscalerMultipliers(field.choices!))
  } else if (now.maker === 'xemfg') {
    control = now.shows === null
      ? '<span class="fg-fixed">Auto</span>'
      : `<div class="segmented" role="group" aria-label="Multiplier">${[2, 3, 4, 5, 6].map(n =>
          `<button type="button" class="seg-btn" data-ext="mfg.xemfgFrames" data-ext-value="${n}" aria-pressed="${now.shows === n}"${gameRuns() ? ' disabled' : ''}>${n}×</button>`).join('')}</div>`
  } else {
    control = renderSegmentedHtml('setting', 'frame_generation', settingValue('frame_generation'), frameGenerationOptions().filter(o => timesOf(o.value)), dim.disabled)
  }
  const desc = dim.disabled && dim.offHint ? dim.offHint
    : now.shows === null ? 'Changes by itself: the dynamic multiplier is on.'
    : now.maker === 'xemfg' ? 'MFG-Unlocker makes this many frames for each one the game draws. The game itself stays at 2×.'
    : 'How many frames are shown for each one the game draws. Higher values add generated frames, not real ones.'
  return `
    <div class="setting-row${dim.disabled ? ' is-dimmed' : ''}" data-row-key="frame_generation"${dimTitle(dim)}>
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Multiplier</span></div>
        <p class="setting-desc">${esc(desc)}</p>
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

/** What is chosen, what the next start should make of it, who has the say, and what is in the way. */
function renderFgStatus(): string {
  const state = fgState()
  const now = expectedFrames(state)
  const { maker, asked, shows } = now
  const mode = fgMode(config.launch)
  const off = maker === 'off'
  const nvidia = state.nvidia
  const notes: { text: string; warn?: boolean; action?: string }[] = []
  const act = (action: string, label: string): string => `<button type="button" class="btn sm primary" data-action="${action}">${label}</button>`
  const go = (to: FgMode): string => fgModeBlocked(to) ? '' : `<button type="button" class="btn sm" data-fg-mode="${to}">${FG_MODE_TEXT[to].name}</button>`

  const useFsr = `<button type="button" class="btn sm" data-action="fg-use-fsr">Normal with AMD FSR</button>`

  const conflict = fgConflict(state)
  if (conflict === 'generator') {
    notes.push({
      warn: true,
      text: t('{0} is chosen as the frame generator, so {1} has nothing to do.', FG_NAMES[maker], FG_MODE_TEXT[mode].name),
      action: act('fg-use-dlss', 'Use DLSS') + (maker === 'fsr' ? useFsr : ''),
    })
  } else if (conflict === 'twice') {
    notes.push({ warn: true, text: t('The game’s own frame generation is on as well. Only one may make frames.'), action: act('fg-game-off', 'Turn it off') })
  }
  if (mode === 'optiscaler' && conflict !== 'generator' && optiscalerLeftOut()) notes.push({ warn: true, text: t(optiscalerLeftOut()) })
  if (maker === 'optiscaler' && config.launch.optiscalerFgOutput !== optiOutput()) {
    notes.push({ warn: true, text: `${optiOutputName(config.launch.optiscalerFgOutput)}: ${t(optiscalerOutputBlock(config.launch.optiscalerFgOutput as OptiOutput, optiCard()))}` })
  }
  if (shows === null) {
    if (now.target) notes.push({ text: t('{0} changes the multiplier by itself to reach {1} FPS.', now.owner === 'unlocker' ? 'MFG-Unlocker' : 'OptiScaler', now.target) })
  } else if (maker === 'xemfg' && nvidia && shows && shows !== asked) {
    notes.push({ text: t('The game asks for {0}×, and {2} turns it into {1}×.', asked, shows, 'MFG-Unlocker') })
  } else if (maker === 'optiscaler' && optiTakesGameFrames() && shows && shows !== asked) {
    notes.push({ text: t('The game asks for {0}×, and {2} turns it into {1}×.', asked, shows, 'OptiScaler') })
  }
  if (maker === 'optiscaler' && nvidia && !optiTakesGameFrames() && !conflict) {
    notes.push({ text: t('The frames come from the upscaler, so the game’s own frame generation stays off. The HUD may smear.') })
  }
  if (mode === 'normal' && !off && now.most < 4) {
    notes.push({
      warn: (shows ?? 0) < asked,
      text: maker === 'fsr' ? t('AMD FSR makes one extra frame for each one the game draws: 2× on every card. For more, choose another mode:') : now.most ? t('Normal makes {0}× at most on your card. For more, choose another mode:', now.most) : t('DLSS makes no frames on this card in this mode.'),
      action: go('mfg') + go('optiscaler'),
    })
  } else if (mode === 'mfg' && !off && !conflict && maker !== 'xemfg' && now.most < 4) {
    const mfg = nativeMfg()
    notes.push({ warn: true, text: t(nativeMfgTexts[mfg && mfg !== 'found' ? mfg : 'missing']) })
  }
  if ((mode === 'mfg' || (mode === 'optiscaler' && !nvidia)) && maker !== 'fsr') notes.push({ text: t('AMD FSR frame generation (2×, every card) runs in Normal mode.'), action: useFsr })
  if (config.launch.dlssInt8 !== 'off') {
    if (mode === 'mfg' && !off && nvidia) notes.push({ text: t('DLSS INT8 is on and makes the frames itself, so MFG-Unlocker is not loaded.'), action: act('int8-off', 'Turn off DLSS INT8') })
    else if (mode === 'normal') notes.push({ text: t('To use OptiScaler, turn off DLSS INT8 first.'), action: act('int8-off', 'Turn off DLSS INT8') })
  }
  if (!off && settingValue('upscaler') === 'off') {
    notes.push({
      warn: true,
      text: t('Frame generation needs an upscaler.'),
      action: '<button type="button" class="btn sm" data-jump-settings="upscaling">Upscaling</button>',
    })
  }
  const needs = maker === 'optiscaler' ? [...optiscalerRuntimes(), ...(optiTakesGameFrames() ? ['streamline'] : [])]
    : maker === 'xemfg' ? ['mfg', 'xess']
    : maker === 'fsr' ? ['fsr']
    : maker === 'xess' ? ['xess']
    : maker === 'anr' ? ['anr']
    : !off && nvidia ? ['dlss', 'streamline', ...(mode === 'mfg' && !isRtx50Gpu() ? ['mfg'] : [])]
    : []
  const missing = runtimesChecked ? packages.filter(pkg => needs.includes(pkg.id) && pkg.status === 'Missing') : []
  if (missing.length) {
    notes.push({ warn: true, text: t('Missing runtimes: {0}', missing.map(pkg => pkg.title).join(', ')), action: '<button type="button" class="btn sm primary" data-tab="Runtimes">Runtimes</button>' })
  }
  const stack = dlssFgStackState()
  if (mode === 'mfg' && stack.checked && stack.mfgReady && !stack.mfgCurrent) {
    notes.push({ text: t('Another MFG-Unlocker version is installed. Update installs v1.8.2.'), action: renderMfgUpdateButton() })
  }
  if (gameRuns()) notes.push({ text: t('The game is running. Changes made here count from the next start.') })

  const owner = now.owner === 'unlocker' ? 'MFG-Unlocker' : now.owner === 'optiscaler' ? 'OptiScaler' : 'Tequila'
  const latency = [
    ...(nvidia ? [`NVIDIA Reflex: ${t(formatChoiceLabel(settingValue('reflex') === 'default' ? 'Auto' : settingValue('reflex')))}`] : []),
    // (Behind the game's Streamline the frames keep Reflex, and what OptiScaler takes beside a Radeon or Arc it finds itself.)
    ...(maker === 'xess' || (maker === 'xemfg' && external && xemfgOwnChain({ nvidia, values: external.values })) ? ['Intel XeLL'] : []),
  ].join(' · ')
  const fact = (label: string, value: string): string => value && `<div><dt>${label}</dt><dd data-no-i18n>${esc(value)}</dd></div>`
  // (On other cards than GeForce the two add-ons do without the game's frame generation, so it asks for none.
  // When Normal mode caps a higher saved multiplier, show the active multiplier instead of a stale 4×.)
  const wanted = ['optiscaler', 'xemfg'].includes(maker) ? shows : (shows && shows < asked ? shows : asked)
  return `
    <section class="fg-status" aria-label="Frame generation">
      <dl>
        ${fact('Selected', off ? t('Off') : `${maker === 'optiscaler' ? `OptiScaler: ${optiInputName(optiInput())} → ${optiOutputName(optiOutput())}` : t(FG_NAMES[maker])}${wanted ? ` · ${wanted}×` : ''}`)}
        ${fact('Expected at the next start', shows === null ? t('Auto') : shows ? `${shows}×` : t('Off'))}
        ${off ? '' : fact('Multiplier set by', owner)}
        ${fact('Latency', latency)}
      </dl>
      ${notes.map(n => `<div class="fg-note${n.warn ? ' is-warn' : ''}"><p data-no-i18n>${esc(n.text)}</p>${n.action ? `<span class="fg-note-acts">${n.action}</span>` : ''}</div>`).join('')}
    </section>`
}

/** The row that sets what has none of its own (`owns` in settings-layout.js). */
const ROW_OF: Values = {
  frame_generator: 'fgMaker', useMfgUnlocker: 'fgMaker', optiscalerXefg: 'fgMaker', xemfgStandalone: 'fgMaker',
  optiscalerXefgMultiplier: 'frame_generation', path_tracing: 'vipt', dlssPreset: 'dlss_preset', rrPreset: 'rr_preset', mip_bias: 'mipBias',
}

function modifiedRows(): string[] {
  const keys = [...definitions.keys(), ...launchFields.map(f => f.key)].filter(key => isFieldModified(key) && key !== 'allowDevUpdates')
  return [...new Set(keys.map(key => ROW_OF[key] ?? key))]
}

/** The content of one settings tab; `filter` is what the Advanced tab's own field says. */
function settingsTabHtml(id: SettingsTab, filter = ''): string {
  if (!GLASS) {
    const classic = classicTabHtml(id)
    if (classic !== undefined) return classic
  }
  if (id === 'graphics') {
    return `
      ${renderLayout(id)}
      ${renderWaterSparkleCallout()}${renderShareSettings()}`
  }

  if (id === 'interface') return renderLayout(id)

  if (id === 'framegen') return `${renderFgModes()}${renderLayout(id, undefined, renderFgStatus())}${renderExternal('optiscaler', id)}${renderExternal('mfg', id)}`

  if (id === 'upscaling') return renderLayout(id) + renderExternal('optiscaler', id) + renderUpscalingCallout() + renderDlssRuntimeCallouts()

  if (id === 'hdrfx' || id === 'world' || id === 'raytracing') return renderLayout(id)

  if(id==='modified')return groupRows('Modified settings',modifiedRows())
  if(id==='launcher')return `
      ${renderAppearanceSection()}
      ${glassPreferences()}
      ${renderVersionRollbackSection()}
      <div class="adv-section"><h3 class="adv-section-title">Launcher tools</h3><div class="flat-rows">
          <div class="setting-row" data-row-key="showPlaytime">
            <div class="setting-info">
              <div class="setting-label-row">
                <label class="setting-label" for="config-showPlaytime">Show time played</label>
              </div>
              <p class="setting-desc">Display cumulative playtime in the launcher banner and live telemetry panel. Playtime continues tracking in the background even when hidden.</p>
            </div>
            <div class="setting-control-cell">
              <label class="switch">
                <input id="config-showPlaytime" type="checkbox" data-config-bool="showPlaytime"${isPlaytimeVisible() ? ' checked' : ''}>
                <span class="switch-track"></span>
              </label>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Direct-Launch Desktop Shortcut</span>
              </div>
              <p class="setting-desc">Create a Desktop shortcut (<code>TEQUILA (Direct Launch).lnk</code>) that launches straight into the game with <code>--play</code>.</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-action="create-direct-shortcut">${icons.play}<span>Create Direct Shortcut</span></button>
            </div>
          </div>
      </div></div>
      ${renderDiscordRpcSection()}
      ${renderAbout()}`
  if (id === 'sound') return groupRows('Playback',soundTabFields.slice(0,5))+groupRows('Audio processing',soundTabFields.slice(5))

  if (id === 'keybinds') return renderKeybindsTab()

  if (id === 'debug') return debugTab.render(journalTab.render())

  if (id === 'game') {
    return `

      <div class="adv-section">
        <h3 class="adv-section-title">Startup &amp; General</h3>
        <div class="flat-rows">
          ${gameTabLaunchFields.filter(k=>k!=='allowDevUpdates').map(renderFieldByKey).join('')}
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Launch Command &amp; Environment</span>
              </div>
              <p class="setting-desc">Copy the exact executable, arguments, and sorted <code>LARP_*</code> environment variables TEQUILA passes on Play.</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-action="copy-launch-env">${icons.copy}<span>Copy Launch Env</span></button>
            </div>
          </div>

        </div>
      </div>

      <div class="adv-section">
        <h3 class="adv-section-title">Paths &amp; Driver Profile</h3>
        <div class="flat-rows">
          ${gameTabPathKeys.map(renderPathSettingRow).join('')}
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">NVIDIA Driver Shader Profile</span>
              </div>
              <p class="setting-desc">Applies NVIDIA driver profile tweaks via <code>tequila nvprofile</code> (may ask for admin rights).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-process="profile">${icons.spark}<span>Apply NV Profile</span></button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Import from Previous TEQUILA</span>
              </div>
              <p class="setting-desc">Copy saves, mods, VISE plugins, settings, <code>bindings.ini</code>, and game paths/options from another TEQUILA folder (copy-only, automatic backup, keeps core runtimes &amp; theme).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm primary" data-action="open-tequila-migrate">${icons.download}<span>Import from TEQUILA</span></button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Migrate from VK</span>
              </div>
              <p class="setting-desc">Copy saves, <code>settings.ini</code>, <code>bindings.ini</code>, and game paths/options from an existing VK profile (copy-only, automatic backup, keeps <code>tequila.exe</code> &amp; launcher theme).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm primary" data-action="open-vk-migrate">${icons.download}<span>Import from VK</span></button>
            </div>
          </div>
        </div>
      </div>
      `
  }

  // Advanced tab: search bar + Engine Tuning + Overrides + Untested 65 engine fields
  const words = filter.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const matches = (...parts: string[]): boolean => {
    if (!words.length) return true
    const hay = parts.join(' ').toLowerCase()
    return words.every(w => hay.includes(w))
  }

  const found = (key: string, title: string): boolean => {
    if (key === 'fastStreamDir') return matches('fast-stream cache folder directstorage ssd drive', key)
    if (key === 'fastStreamCache') return matches('fast-stream cache on disk', 'clear fast-stream cache directstorage pre-build cache')
    const def = definitions.get(key)
    if (def) return matches(title, key, def.label, def.description, ...def.choices)
    const lf = launchFields.find(f => f.key === key)
    return !!lf && matches(title, key, lf.label, lf.description, ...(lf.choices?.map(c => c[1]) ?? []))
  }

  const advancedDefs = [...definitions.values()].filter(def => def.advanced)
  let untestedCount = 0
  const untestedGroupsHtml = advancedGroups
    .map(group => {
      const defs = advancedDefs.filter(
        def =>
          advancedGroup(def) === group &&
          matches('untested engine graphics', group, def.key, def.label, def.description, ...def.choices),
      )
      if (!defs.length) return ''
      untestedCount += defs.length
      return `<div class="adv-group-title">${esc(group)} · ${defs.length}</div>
        <div class="flat-rows inset">${defs.map(renderTitleSettingRow).join('')}</div>`
    })
    .join('')

  let sections = renderLayout('advanced', words.length ? found : undefined)
  if (untestedGroupsHtml) {
    const isOpen = words.length > 0 || untestedOpen
    sections += `
      <details class="card adv-disclosure" id="advanced-disclosure"${isOpen ? ' open' : ''}>
        <summary>
          <span class="card-head-left">
            <span class="card-title">Untested Title Graphics</span>
            <span class="card-subtitle">${untestedCount} raw engine settings · host effect untested</span>
          </span>
          <span class="chevron">${icons.chevron}</span>
        </summary>
        ${untestedGroupsHtml}
      </details>`
  }

  return `
    <div class="adv-search-row">
      <div class="search-wrap">
        <span class="search-icon">${icons.search}</span>
        <input type="text" class="input" id="setting-search" value="${esc(filter)}"
          placeholder="Filter advanced &amp; engine settings…" autocomplete="off" spellcheck="false" aria-label="Filter advanced settings">
        <button type="button" class="search-clear" id="search-clear" data-action="clear-search" aria-label="Clear search"${filter ? '' : ' hidden'}>${icons.close}</button>
      </div>
      <button type="button" class="btn sm ghost" data-action="reload-settings" title="Reload settings.ini from disk">
        ${icons.refresh}<span>Reload INI</span>
      </button>
    </div>
    ${sections || `<div class="empty-state">No advanced settings match “${esc(filter.trim())}”.</div>`}`
}

const journalTab = createJournalTab({
  launch: () => config.launch,
  save: label => void saveConfig(label).catch(() => undefined),
  dataDir: () => config.paths.dataDir,
  size: formatBytes,
})

const debugTab = createDebugTab({
  launch: () => config.launch,
  save: label => void saveConfig(label).catch(() => undefined),
})

const settingsSearch = createSettingsSearch({
  html: id => settingsTabHtml(id),
  about: key => {
    const def = definitions.get(key)
    const field = launchFields.find(f => f.key === key) ?? pathFields.find(f => f.key === key)
    const text = field && ('help' in field ? field.help : field.description)
    return [friendlyDescriptions[key], anrNotes[key], def?.description, text].filter(part => part != null)
  },
  go: openSetting,
})

/** Where the search went last, for as long as that row is lit. */
let foundSetting: { tab: SettingsTab; at: number } | undefined
let foundTimer: number | undefined

/** The tab may be drawn again meanwhile, so each drawing lights the row anew. */
function lightFoundSetting(): HTMLElement | undefined {
  if (foundSetting?.tab !== settingsTab || search) return undefined
  const row = el('settings-content')?.querySelectorAll<HTMLElement>(SETTING_ROWS)[foundSetting.at]
  if (!row) return undefined
  const folded = row.closest('details')
  if (folded) folded.open = true
  row.classList.add('is-found')
  // The row and not its control: the next Tab gets there, and no key pressed too long changes it.
  row.tabIndex = -1
  if (!document.activeElement || document.activeElement === document.body) row.focus({ preventScroll: true })
  return row
}

/** To a setting on whichever tab it is, lit for a moment so that the eye finds it. */
function openSetting(where: SettingsTab, at: number): void {
  settingsTab = where
  search = ''
  foundSetting = { tab: where, at }
  drawSettingsTabContent()
  const row = lightFoundSetting()
  row?.focus({ preventScroll: true })
  row?.scrollIntoView({ block: 'center' })
  window.clearTimeout(foundTimer)
  foundTimer = window.setTimeout(() => {
    foundSetting = undefined
    document.querySelector('.is-found')?.classList.remove('is-found')
  }, 2400)
}

function renderSettings(): string {
  if (!GLASS) return classicSettings()
  return `
    <div class="settings-shell">
      <aside class="glass-side"><h2>Settings</h2>${settingsSearch.render()}${profileTrigger()}
        <nav class="glass-tree" aria-label="Settings categories">${sideTree()}</nav>
        ${deviceCard()}
      </aside>
      <section class="glass-scroll" id="glass-scroll">
        <header class="glass-title"><div><h2 id="glass-section"></h2><small id="glass-count"></small></div></header>
        <div class="settings-header-right">
          <span class="sync-pill" id="settings-sync-pill"><span class="dot ok"></span><span>Auto-saved</span></span>
          <button type="button" class="link-btn quiet" id="undo-reset-btn" data-action="undo-reset" hidden>
            ${icons.revert}<span>Undo reset</span>
          </button>
          <button type="button" class="link-btn quiet" id="reset-tab-btn" data-action="reset-tab">
            ${icons.revert}<span>Reset tab</span>
          </button>
          <button type="button" class="link-btn quiet" id="reset-all-btn" data-action="reset-all">
            ${icons.revert}<span>Reset all</span>
          </button>
        </div>

        <div class="settings-content" id="settings-content"></div>
      </section>
    </div>`
}

function syncSliderInPlace(key: string): void {
  const current = settingValue(key)
  const slider = document.querySelector<HTMLInputElement>(`input[data-slider="${CSS.escape(key)}"]`)
  if (!slider) return
  const sl = formatSliderReadout(key, current)
  slider.value = String(sl.index)
  slider.setAttribute('aria-valuetext', sl.text)
  fillRange(slider, sl.pct)
  slider.classList.toggle('is-default', sl.isDefault)
  const readout = el('slider-readout-' + key)
  if (readout) {
    if (readout instanceof HTMLInputElement) readout.value = sl.text
    else readout.textContent = sl.text
    readout.classList.toggle('is-default', sl.isDefault)
  }
  const row = slider.closest<HTMLElement>('.setting-row')
  if (row) row.classList.toggle('is-modified', isTitleModified(key))
}

function refreshSettingsViewPreservingFocus(): void {
  if (tab === 'Settings') drawSettingsTabContent()
  if (tab !== 'Play') return
  const activeEl = document.activeElement
  const activeCustomRes = activeEl instanceof HTMLElement ? activeEl.dataset.customRes : undefined
  const activeKey =
    activeEl instanceof HTMLElement
      ? activeEl.id || activeEl.dataset.segKey || activeEl.dataset.option || activeEl.dataset.setting
      : undefined
  const activeSegVal = activeEl instanceof HTMLElement ? activeEl.dataset.segValue : undefined
  updateQuickGraphics()
  if (activeCustomRes) {
    document
      .querySelector<HTMLElement>(`input[data-custom-res="${CSS.escape(activeCustomRes)}"]`)
      ?.focus({ preventScroll: true })
  } else if (activeKey) {
    const nextFocus = activeSegVal
      ? document.querySelector<HTMLElement>(
          `button[data-seg-key="${CSS.escape(activeKey)}"][data-seg-value="${CSS.escape(activeSegVal)}"]`,
        )
      : el(activeKey)
    nextFocus?.focus({ preventScroll: true })
  }
}

/* ============================================================================
 * RUNTIMES VIEW
 * ============================================================================ */

function runtimeFolderFor(pkg: Package): string {
  const root = larpRootDir()
  if (!root) return ''
  return pkg.folder ? `${root}\\${pkg.folder}` : root
}

function renderRuntimeBadgeHtml(status: string): string {
  if (status === 'Verified') return `${icons.shieldCheck}<span>SHA-256 Verified</span>`
  if (status === 'Downloading') return `<span class="dot live"></span><span>Downloading</span>`
  if (status === 'Installed') return `<span class="dot warn"></span><span>Hash Mismatch</span>`
  return `<span class="dot hollow"></span><span>Missing</span>`
}

// Both NR variants, VIrage and what the player brings (plus MFG-Unlocker on RTX 50 when not using XeMFG) are optional installs.
function isOptionalRuntime(pkg: Package): boolean {
  if (pkg.id === 'dlss-nr' || pkg.id === 'dlss-nr-compat' || pkg.id === 'virage' || pkg.by_hand) return true
  if (pkg.id === 'mfg' && isRtx50Gpu() && !config.launch.xemfgStandalone) return true
  return false
}

function isHiddenIncompatibleRuntime(pkg: Package): boolean {
  if (pkg.status !== 'Missing') return false
  if (pkg.id === 'dlss-nr-compat' && isRtx50Gpu()) return true
  if (pkg.id === 'dlss-nr' && isNvidiaGpu() && !isRtx50Gpu()) return true
  return false
}

function standardRuntimes(): Package[] {
  return packages.filter(pkg => !isOptionalRuntime(pkg))
}

function renderRuntimes(): string {
  const root = larpRootDir()
  const standardPkgs = standardRuntimes()
  const optionalPkgs = packages.filter(pkg => isOptionalRuntime(pkg) && !isHiddenIncompatibleRuntime(pkg))
  const missingCount = standardPkgs.filter(p => p.status === 'Missing').length
  const verifiedCount = standardPkgs.filter(p => p.status === 'Verified').length
  const canInstallAll = missingCount > 0 && !!config.paths.larpExe

  const renderPkgRow = (pkg: Package, optional: boolean): string => {
    const isDownloading = runtimeBusy && runtimeProgress?.id === pkg.id
    const status = isDownloading ? 'Downloading' : pkg.status
    const installLabel = pkg.status === 'Installed' ? 'Repair' : 'Install'
    const highlight = runtimeHighlights[pkg.id]
    const folderDisp = pkg.folder ? `${pkg.folder}\\` : '.\\'
    const dotCls =
      status === 'Verified'
        ? 'ok'
        : status === 'Downloading'
          ? 'live'
          : status === 'Installed'
            ? 'warn'
            : 'hollow'
    const unrequestedOptional = optional && pkg.status === 'Missing'
    const notes = runtimeNotes(pkg)
    const missingNote = !unrequestedOptional || pkg.by_hand ? notes.missing : ''
    const installBtnCls = unrequestedOptional ? 'btn sm' : 'btn sm primary'

    const byHandSteps = pkg.by_hand && pkg.status !== 'Verified'
      ? `<ol class="runtime-steps">
            <li>Open GitHub and download anr-sdk-windows-x64-0.2.0.zip.</li>
            <li>Press Import and choose that zip, or unpack what is in its bin folder into anr beside tequila.exe yourself.</li>
            <li>Press Recheck.</li>
          </ol>
          <p class="runtime-detail">ANR does not come with Tequila. Apex Compute makes it and does not allow others to pass it on.</p>`
      : ''

    return `
      <article class="runtime-row">
        <div class="runtime-info">
          <div class="runtime-title-line">
            <span class="dot ${dotCls}" id="rt-dot-${esc(pkg.id)}"></span>
            <h2 class="runtime-title">${esc(pkg.title)}</h2>
            ${highlight ? `<span class="runtime-tag">${esc(highlight)}</span>` : ''}
            ${pkg.by_hand ? '<span class="exp-badge">Experimental</span><span class="runtime-tag">Optional</span>' : ''}
            <span class="runtime-folder-tag">${esc(folderDisp)}</span>
          </div>
          <p class="runtime-detail">${esc(pkg.detail)}</p>
          ${notes.version ? `<p class="runtime-files-note">${esc(notes.version)}</p>` : ''}
          ${missingNote ? `<p class="runtime-files-note">${esc(missingNote)}</p>` : ''}
          ${notes.mismatched ? `<p class="runtime-files-note">${esc(notes.mismatched)}</p>` : ''}
          ${byHandSteps}
        </div>
        <div class="runtime-actions">
          <span class="verify-badge" id="badge-${esc(pkg.id)}" data-status="${esc(status)}">${renderRuntimeBadgeHtml(status)}</span>
          ${
            pkg.status === 'Verified'
              ? ''
              : pkg.by_hand
              ? `<button type="button" class="btn sm primary" data-action="open-link" data-link="${esc(pkg.id)}" title="Opens in your browser">${icons.arrowRight}<span>Open GitHub</span></button>`
              : `<button type="button" class="${installBtnCls}" data-runtime="${esc(pkg.id)}" data-unavailable="${!config.paths.larpExe}">${icons.download}<span>${installLabel}</span></button>`
          }
          <button type="button" class="btn sm" data-runtime="import" data-package="${esc(pkg.id)}" data-unavailable="${!config.paths.larpExe}" title="Import local verified files">
            ${icons.upload}<span>Import</span>
          </button>
          <button type="button" class="btn sm ghost" data-open-runtime-folder="${esc(pkg.id)}" ${!root ? 'disabled' : ''} title="Open ${esc(runtimeFolderFor(pkg) || 'runtime folder')}">
            ${icons.folder}<span>Folder</span>
          </button>
        </div>
        <div class="runtime-progress-slot" id="progress-${esc(pkg.id)}" hidden>
          <div class="runtime-progress-meta">
            <span id="progress-label-${esc(pkg.id)}"></span>
            <span id="progress-pct-${esc(pkg.id)}"></span>
          </div>
          <div class="progress-track indeterminate" id="progress-track-${esc(pkg.id)}">
            <div class="progress-fill" id="progress-fill-${esc(pkg.id)}"></div>
          </div>
        </div>
      </article>`
  }

  const groups = new Map<string,string[]>()
  for (const pkg of [...standardPkgs,...optionalPkgs]) {
    const group=runtimeGroup(pkg.id)
    if(!groups.has(group))groups.set(group,[])
    groups.get(group)!.push(renderPkgRow(pkg,isOptionalRuntime(pkg)))
  }
  const grouped = () => [...groups].sort(([a],[b])=>a.localeCompare(b)).map(([g,rows])=>'<section data-platform="'+g+'"><h3 class="adv-section-title">'+platformNames[g]+'</h3><div class="card">'+rows.join('')+'</div></section>').join('')

  const anyOptionalPresent = optionalPkgs.some(p => p.status !== 'Missing')
  const optionalSection = optionalPkgs.length
    ? `<details class="runtimes-optional"${anyOptionalPresent ? ' open' : ''}>
        <summary>${esc(t('Optional & Experimental Runtimes ({0})', optionalPkgs.length))}</summary>
        ${optionalPkgs.map(pkg => renderPkgRow(pkg, true)).join('')}
      </details>`
    : ''

  const listHtml = packages.length
    ? GLASS ? grouped() : standardPkgs.map(pkg => renderPkgRow(pkg, false)).join('') + optionalSection
    : `<div class="empty-state">${runtimeLoading ? 'Verifying local runtime SHA-256 digests…' : 'Configure tequila.exe first to inspect runtimes.'}</div>`

  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">Standard Runtimes &amp; MFG-Unlocker</span>
            <span class="readiness-pill">
              <span class="dot ${verifiedCount === standardRuntimes().length && packages.length > 0 ? 'ok' : 'warn'}"></span>
              <span>${verifiedCount}/${standardRuntimes().length || 10} Verified</span>
            </span>
          </div>
          <div class="runtimes-dir">
            <span class="runtimes-dir-text" title="${esc(root || 'Not configured')}">${esc(root || 'Configure tequila.exe to set runtime directory')}</span>
            ${root ? `<button type="button" class="btn sm icon-only ghost" data-action="copy-runtime-dir" title="Copy runtime folder path" aria-label="Copy runtime folder path">${icons.copy}</button>` : ''}
          </div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn sm" data-action="refresh-runtimes"${runtimeLoading ? ' disabled' : ''}>
            ${icons.refresh}<span>Recheck</span>
          </button>
          <button type="button" class="btn sm" data-open-runtime-folder="" ${!root ? 'disabled' : ''}>
            ${icons.folder}<span>Open Folder</span>
          </button>
          <button type="button" class="btn primary" data-runtime="all" data-unavailable="${!canInstallAll}">
            ${icons.download}<span>${missingCount > 0 ? `Install Standard Runtimes (${missingCount})` : 'No Missing Standard Runtimes'}</span>
          </button>
        </div>
      </section>

      <section${GLASS ? '' : ' class="card"'} id="runtime-list" aria-label="Runtime packages">${listHtml}</section>
    </div>`
}

function drawRuntimeProgress(): void {
  for (const pkg of packages) {
    const slot = el('progress-' + pkg.id)
    const badge = el('badge-' + pkg.id)
    const dot = el('rt-dot-' + pkg.id)
    if (!slot || !badge) continue

    const update = runtimeProgress
    if (runtimeBusy && update?.id === pkg.id) {
      slot.hidden = false
      badge.dataset.status = 'Downloading'
      badge.innerHTML = renderRuntimeBadgeHtml('Downloading')
      if (dot) dot.className = 'dot live'

      const labelEl = el('progress-label-' + pkg.id)
      const pctEl = el('progress-pct-' + pkg.id)
      const track = el('progress-track-' + pkg.id)
      const fill = el('progress-fill-' + pkg.id)

      const sizeText = update.total
        ? `${formatBytes(update.bytes)} / ${formatBytes(update.total)}`
        : update.bytes > 0
          ? formatBytes(update.bytes)
          : ''
      if (labelEl) labelEl.textContent = sizeText ? `${update.message} · ${sizeText}` : update.message

      const hasTotal = update.total != null && update.total > 0
      const pct = hasTotal ? Math.min(100, Math.round((Math.min(update.bytes, update.total!) / update.total!) * 100)) : null
      if (pctEl) pctEl.textContent = pct != null ? `${pct}%` : '…'
      if (track && fill) {
        track.classList.toggle('indeterminate', !hasTotal)
        fill.style.width = pct != null ? `${pct}%` : '34%'
      }
    } else {
      slot.hidden = true
      badge.dataset.status = pkg.status
      badge.innerHTML = renderRuntimeBadgeHtml(pkg.status)
      if (dot) {
        dot.className = 'dot ' + (pkg.status === 'Verified' ? 'ok' : pkg.status === 'Installed' ? 'warn' : 'hollow')
      }
    }
  }
}

/* ============================================================================
 * CONSOLE VIEW
 * ============================================================================ */

function filteredLogs(): StoredLogLine[] {
  if (logFilter === 'all') return logLines
  return logLines.filter(line => line.category === logFilter)
}

function logFilterCounts(): { all: number; game: number; shaders: number } {
  let game = 0
  let shaders = 0
  for (const line of logLines) {
    if (line.category === 'shaders') shaders++
    else game++
  }
  return { all: logLines.length, game, shaders }
}

function formatPlainLog(line: StoredLogLine): string {
  return `[${line.timestamp}] [${line.source}] ${line.text}\n`
}

function createLogRowElement(line: StoredLogLine): HTMLDivElement {
  const row = document.createElement('div')
  row.className = 'log-row'
  row.dataset.source = line.source
  const level = logLevel(line.source, line.text)
  if (level) row.dataset.level = level
  row.dataset.category = line.category

  const time = document.createElement('span')
  time.className = 'log-time'
  time.textContent = line.timestamp

  const src = document.createElement('span')
  src.className = 'log-src'
  src.textContent = line.source === 'stdout' ? 'OUT' : line.source === 'stderr' ? 'ERR' : 'SYS'

  const msg = document.createElement('span')
  msg.className = 'log-msg'
  msg.textContent = line.text

  row.append(time, src, msg)
  const f=filters.Console
  if(f)row.classList.toggle("filter-away",!logMatch(row,f.index)||!row.textContent?.toLowerCase().includes(f.query.trim().toLowerCase()))
  return row
}

function updateConsoleFilterCounts(): void {
  const counts = logFilterCounts()
  const cAll = el('log-count-all')
  const cGame = el('log-count-game')
  const cShaders = el('log-count-shaders')
  if (cAll) cAll.textContent = String(counts.all)
  if (cGame) cGame.textContent = String(counts.game)
  if (cShaders) cShaders.textContent = String(counts.shaders)
  if (tab === 'Console') {
    const meta = el('topbar-meta')
    if (meta) meta.textContent = getTopbarSubtitle()
  }
}

function syncReportButtons(): void {
  const label = reportBusy ? 'Creating report…' : 'Report a problem'
  document.querySelectorAll<HTMLButtonElement>('button[data-action="report-problem"]').forEach(btn => {
    btn.disabled = reportBusy
    btn.classList.toggle('is-busy', reportBusy)
    const span = btn.querySelector('span')
    if (span) span.textContent = label
  })
}

function renderConsole(): string {
  const counts = logFilterCounts()
  return `
    <div class="console-shell">${GLASS ? '' : renderBenchmark() + renderFlickerTest()}
      <div class="console-toolbar">
        <div class="pill-bar" role="group" aria-label="Console output filter">
          <button type="button" class="filter-pill" data-log-filter="all" aria-pressed="${logFilter === 'all'}">
            <span>All</span><span class="filter-pill-count" id="log-count-all">${counts.all}</span>
          </button>
          <button type="button" class="filter-pill" data-log-filter="game" aria-pressed="${logFilter === 'game'}">
            <span>Game</span><span class="filter-pill-count" id="log-count-game">${counts.game}</span>
          </button>
          <button type="button" class="filter-pill" data-log-filter="shaders" aria-pressed="${logFilter === 'shaders'}">
            <span>Shaders</span><span class="filter-pill-count" id="log-count-shaders">${counts.shaders}</span>
          </button>
        </div>
        <div class="console-actions">
          <button type="button" class="filter-pill" id="toggle-autoscroll" data-action="toggle-autoscroll" aria-pressed="${autoScroll}">
            <span>Auto-scroll</span>
          </button>
          <button type="button" class="btn sm" id="copy-logs-btn" data-action="copy-logs">${icons.copy}<span>Copy</span></button>
          <button type="button" class="btn sm" data-action="clear-logs">Clear</button>
          <button type="button" class="btn sm" data-action="open-logs">${icons.folder}<span>Open Logs Folder</span></button>
          <button type="button" class="btn sm" data-action="report-problem" title="Create a report zip with logs and crash records and copy it to the clipboard">${icons.report}<span>Report a problem</span></button>
          <button type="button" class="btn sm" data-action="support-bundle" title="Anonymized report to paste when asking for help: versions, hardware, settings, LARP_* values, and the last game session (key lines, every warning and error with its count, last 300 log lines)">${icons.copy}<span>Copy Support Bundle</span><span class="exp-badge">Experimental</span></button>
        </div>
      </div>
      ${GLASS ? '<div class="sectionbar"><h3>Session log</h3></div>' : ''}
      <div class="console-surface">
        <div class="console-output" id="log-console" role="log" aria-label="Process output" tabindex="0"></div>
        <button type="button" class="btn sm primary jump-latest" id="jump-latest" data-action="jump-latest" hidden>Jump to latest</button>
      </div>
      ${GLASS ? `<details class="card utility-fold"><summary>${I('right')} Performance tools</summary>${renderBenchmark()}${renderFlickerTest()}</details>` : ''}
    </div>`
}

function benchmarkButton(style: string): string {
  return `<button type="button" class="${style}" id="hero-benchmark" data-action="start-benchmark" title="VIrage" disabled>
    ${I('clock')}<span>Benchmark</span>
  </button>`
}

/** The Console also shows the latest VIrage result when installed. */
function renderBenchmark(): string {
  if (!benchmarkAvailable) return ''
  return `
      <div class="card benchmark-bar" role="group" aria-label="Benchmark">
        <span class="benchmark-status" id="benchmark-status"></span>
        <div class="console-actions">
          <button type="button" class="btn sm primary" id="start-benchmark" data-action="start-benchmark">Benchmark</button>
          <button type="button" class="btn sm" data-action="benchmark-results">Results</button>
        </div>
      </div>`
}

function updateBenchmark(): void {
  const busy = isBusyProcess() || gameRuns() || runtimeBusy || updateInstalling
  const hero = el<HTMLButtonElement>('hero-benchmark')
  if (hero) {
    hero.disabled = busy || (benchmarkAvailable ? !ready : !config?.paths.larpExe)
    const action = benchmarkAvailable ? 'start-benchmark' : 'install-virage'
    if (hero.dataset.action !== action) {
      hero.dataset.action = action
      hero.innerHTML = benchmarkAvailable
        ? `${I('clock')}<span>Benchmark</span>`
        : `${I('download')}<span>Install VIrage</span>`
    }
  }
  const start = el<HTMLButtonElement>('start-benchmark')
  if (start) start.disabled = !benchmarkAvailable || !ready || busy
  const status = el('benchmark-status')
  if (!status) return
  const text = benchmarkResult ?? 'No benchmark result yet'
  // Compared with what was asked for: the page translates the text and the title after this.
  if (status.dataset.text !== text) {
    status.dataset.text = text
    status.textContent = text
    status.title = text
  }
}

async function refreshBenchmark(): Promise<void> {
  if (!benchmarkAvailable) return
  benchmarkResult = await invoke<string | null>('latest_benchmark_result').catch(() => null)
  updateBenchmark()
}

async function refreshBenchmarkAvailability(): Promise<void> {
  const next = await invoke<boolean>('benchmark_available').catch(() => false)
  const changed = next !== benchmarkAvailable
  benchmarkAvailable = next === true
  if (benchmarkAvailable) await refreshBenchmark()
  else benchmarkResult = null
  if (changed && tab === 'Console') renderPane()
  else updateBenchmark()
}

/** Benchmark v2 (the flicker test): a native start that plays one scene on a copy of the saves. */
function renderFlickerTest(): string {
  return `
      <div class="card flicker-card" role="group" aria-label="Benchmark V2 (Experimental)">
        <div class="benchmark-bar">
          <div class="flicker-about">
            <strong>Benchmark V2 (Experimental)</strong>
            <span class="flicker-note">Camera scenes for lighting, flicker and frame times, apart from the benchmark. Runs on a copy of your save and reads summary.json for each stop.</span>
          </div>
          <details class="flicker-picker" id="flicker-picker"${el<HTMLDetailsElement>('flicker-picker')?.open ? ' open' : ''}>
            <summary><span class="chevron">${icons.chevron}</span><strong>Scenes</strong><span class="flicker-chosen" id="flicker-chosen" data-no-i18n></span></summary>
            <div class="flicker-picker-body" id="flicker-picker-body" data-no-i18n></div>
          </details>
          <div class="flicker-hint" id="flicker-hint" role="status" hidden>Select at least one scene to run Benchmark v2.</div>
          <div class="console-actions">
            <button type="button" class="btn sm primary" id="start-flicker-test" data-action="start-flicker-test">Run Benchmark v2</button>
            <button type="button" class="btn sm" data-action="pick-flicker-scene">Custom scene file</button>
            <button type="button" class="btn sm" data-action="clear-flicker-scene" id="clear-flicker-scene" hidden>Use built-in scene</button>
            <button type="button" class="btn sm" data-action="refresh-flicker-test">Refresh</button>
            <button type="button" class="btn sm" data-action="open-flicker-folder">${icons.folder}<span>Open folder</span></button>
          </div>
        </div>
        <div class="flicker-result" id="flicker-result" data-no-i18n></div>
      </div>`
}

function flickerPill(status: string): string {
  const pill = statusPill(status)
  return `<span class="flicker-pill" data-tone="${pill.tone}">${esc(t(pill.label))}</span>`
}

function flickerStopHtml(run: FlickerRun, stop: FlickerStop): string {
  const figures = stop.measures.map(measure => {
    const f = measureFigures(measure)
    if (!f) return ''
    return `<div class="flicker-figures">${[
      measure.name,
      t('{0} FPS', f.fps),
      t('avg {0} ms', f.avgMs),
      t('p99 {0} ms', f.p99Ms),
      t('longest {0} ms', f.worstMs),
      t('{0} frames', f.frames),
    ].filter(Boolean).map(text => `<span>${esc(text)}</span>`).join('')}</div>`
  }).join('')
  const shots = stop.shots.map(shot => `<button type="button" class="flicker-shot" data-action="open-flicker-shot" data-run="${esc(run.run)}" data-shot="${esc(shot)}">${esc(shot)}</button>`).join('')
  return `<li class="flicker-stop">
    <div class="flicker-line"><strong>${esc(stop.name)}</strong>${flickerPill(stop.status)}${stop.unfocused ? `<span class="flicker-pill" data-tone="neutral">${esc(t('Unfocused'))}</span>` : ''}</div>
    ${stop.error ? `<div class="flicker-error">${esc(stop.error)}</div>` : ''}${figures}
    ${shots ? `<div class="flicker-shots">${shots}</div>` : ''}
  </li>`
}

function flickerRunHtml(run: FlickerRun, shown: boolean): string {
  const totals = runTotals(run)
  const facts = [
    totals.total ? t('{0}/{1} stops passed', totals.passed, totals.total) : '',
    totals.fps === null ? '' : t('avg {0} FPS', totals.fps.toFixed(1)),
  ].filter(Boolean)
  const row = `<button type="button" class="flicker-run-row" data-action="toggle-flicker-run" data-run="${esc(run.run)}" aria-expanded="${shown}">
    <span class="chevron">${icons.chevron}</span><span class="flicker-time">${esc(runTime(run.run))}</span>${flickerPill(run.outcome)}
    <span class="flicker-facts">${facts.map(esc).join(' &middot; ')}</span>
  </button>`
  if (!shown) return `<div class="flicker-run">${row}</div>`
  const meta = [
    run.scenes?.length ? run.scenes.map(flickerSceneName).join(', ') : (run.benchmark ?? ''),
    totals.frames ? t('Measured {0} frames in {1} s', totals.frames, (totals.durationMs / 1000).toFixed(1)) : '',
  ].filter(Boolean)
  const error = run.outcome === 'missing' ? t('No readable summary.json') : run.error
  return `<div class="flicker-run is-open">${row}
    <div class="flicker-detail">
      <div class="flicker-meta">
        <span title="${esc(run.path)}">${meta.map(esc).join(' &middot; ')}</span>
        <button type="button" class="btn sm" data-action="open-flicker-run" data-run="${esc(run.run)}">${icons.folder}<span>${esc(t('Open run'))}</span></button>
      </div>
      ${error ? `<div class="flicker-error">${esc(error)}</div>` : ''}
      <ul class="flicker-stops">${run.stops.map(stop => flickerStopHtml(run, stop)).join('')}</ul>
    </div>
  </div>`
}

function flickerHistoryHtml(): string {
  const scene = flickerScene ? `<div class="flicker-scene">${esc(t('Scene: {0}', flickerScene))}</div>` : ''
  const [newest, ...older] = flickerRuns
  if (!newest) return `${scene}<div class="flicker-empty">${esc(t('No Benchmark v2 runs yet. Each run and its summary is listed here.'))}</div>`
  const shown = shownRun(flickerRuns, flickerChosen)
  const html = (run: FlickerRun) => flickerRunHtml(run, run.run === shown)
  return `${scene}${html(newest)}${older.length ? `<div class="flicker-heading">${esc(t('Previous runs'))}</div>${older.map(html).join('')}` : ''}`
}

function flickerSceneName(id: string): string {
  const scene = flickerScenes.find(s => s.id === id)
  return scene ? (scene.custom ? scene.name : t(scene.name)) : id
}

function flickerChosenHtml(ids: string[]): string {
  if (flickerScene) return esc(t('Custom scene file'))
  const chosen = flickerScenes.filter(scene => ids.includes(scene.id))
  if (!chosen.length) return ids.map(esc).join(', ')
  const names = chosen.map(scene => flickerSceneName(scene.id)).join(', ')
  const tags = [...new Set(chosen.map(scene => scene.tag))].map(tag => `<span class="flicker-tag">${esc(tag)}</span>`).join('')
  const total = chosen.reduce((sum, scene) => sum + scaledSeconds(scene, flickerLength), 0)
  return `<span class="flicker-names" title="${esc(names)}">${esc(names)}</span>${tags}${flickerLength === 1 ? '' : `<span>${flickerLength}&times;</span>`}<span>${esc(t('about {0} min', minutes(total)))}</span>`
}

function flickerPickerHtml(ids: string[]): string {
  const preset = presetOf(flickerSelected)
  const locked = flickerScene ? ' disabled' : ''
  const presets = SCENE_PRESETS.map(p => `<button type="button" class="btn sm" data-action="flicker-preset" data-suite="${p.id}" aria-pressed="${p.id === preset}"${locked}>${esc(t(p.label))}</button>`).join('')
  const rows = flickerScenes.map(scene => `<label class="flicker-option" title="${esc(scene.error ?? (scene.custom ? scene.description : t(scene.description)))}">
    <input type="checkbox" data-flicker-scene="${esc(scene.id)}"${ids.includes(scene.id) ? ' checked' : ''}${scene.error ? ' disabled' : locked}>
    <span>${esc(flickerSceneName(scene.id))}</span>
    <span class="flicker-tag">${esc(scene.tag)}</span>
    <span class="flicker-duration">${esc(scene.error ? t('Invalid') : t('about {0} min', minutes(scaledSeconds(scene, flickerLength))))}</span>
  </label>`).join('')
  const lengths = LENGTH_SCALES.map(scale => `<button type="button" class="btn sm" data-action="flicker-length" data-scale="${scale}" aria-pressed="${scale === flickerLength}"${locked}>${scale}&times;</button>`).join('')
  return `<div class="flicker-presets flicker-length" role="group" aria-label="${esc(t('Scene length'))}"><span>${esc(t('Scene length'))}</span>${lengths}</div><div class="flicker-presets">${presets}</div><div class="flicker-options">${rows}</div>`
}

function setFlickerSelected(ids: string[]): void {
  flickerSelected = ids
  localStorage.setItem(FLICKER_SCENES_KEY, JSON.stringify(ids))
  updateFlickerTest()
}

/** What each element was last filled with: it is not filled again with the same. */
const flickerDrawn = new WeakMap<HTMLElement, string>()

/** The summary line and the list of the scene picker. A pressed preset or box keeps the keyboard. */
function updateFlickerPicker(ids: string[]): void {
  const fill = (id: string, html: string) => {
    const element = el(id)
    if (!element || flickerDrawn.get(element) === html) return
    flickerDrawn.set(element, html)
    const held = document.activeElement instanceof HTMLElement && element.contains(document.activeElement) ? document.activeElement.dataset : null
    const focused = held ? { scene: held.flickerScene, suite: held.suite, scale: held.scale } : null
    element.innerHTML = html
    if (focused) {
      Array.from(element.querySelectorAll<HTMLElement>('input, button'))
        .find(e => e.dataset.flickerScene === focused.scene && e.dataset.suite === focused.suite && e.dataset.scale === focused.scale)
        ?.focus({ preventScroll: true })
    }
  }
  fill('flicker-chosen', flickerChosenHtml(ids))
  fill('flicker-picker-body', flickerPickerHtml(ids))
}

function updateFlickerTest(): void {
  const ids = runnableScenes(flickerScenes, flickerSelected)
  const none = !flickerScene && !ids.length
  const start = el<HTMLButtonElement>('start-flicker-test')
  if (start) start.disabled = !ready || isBusyProcess() || gameRuns() || runtimeBusy || updateInstalling || none
  const hint = el('flicker-hint')
  if (hint) hint.hidden = !none
  updateFlickerPicker(ids)
  const clear = el<HTMLButtonElement>('clear-flicker-scene')
  if (clear) clear.hidden = !flickerScene
  const result = el('flicker-result')
  if (!result) return
  const html = flickerHistoryHtml()
  if (flickerDrawn.get(result) === html) return
  flickerDrawn.set(result, html)
  // A row that was pressed keeps the keyboard, and the list its place.
  const focused = document.activeElement instanceof HTMLElement && result.contains(document.activeElement) ? document.activeElement : null
  const top = result.scrollTop
  result.innerHTML = html
  result.scrollTop = top
  if (focused) {
    const { action, run, shot } = focused.dataset
    Array.from(result.querySelectorAll<HTMLElement>('button'))
      .find(b => b.dataset.action === action && b.dataset.run === run && b.dataset.shot === shot)
      ?.focus({ preventScroll: true })
  }
}

async function refreshFlickerTest(): Promise<void> {
  const [runs, scenes] = await Promise.all([
    invoke<FlickerRun[]>('flicker_test_history').catch(() => []),
    invoke<FlickerScene[]>('flicker_test_scenes', { dataDir: config.paths.dataDir || null }).catch(() => []),
  ])
  flickerScenes = scenes
  // A new run is the one to look at.
  if (runs[0]?.run !== flickerRuns[0]?.run) flickerChosen = undefined
  flickerRuns = runs
  updateFlickerTest()
}

async function pickFlickerScene(): Promise<void> {
  const chosen = await open({ title: 'Select a scene file', multiple: false, filters: [{ name: 'Scene', extensions: ['txt'] }] })
  if (typeof chosen !== 'string') return
  flickerScene = chosen
  updateFlickerTest()
}

function appendConsoleLines(lines: StoredLogLine[], reset = false): void {
  const output = el('log-console')
  if (!output) return

  const matching = logFilter === 'all' ? lines : lines.filter(l => l.category === logFilter)

  if (reset) {
    output.replaceChildren()
    if (!matching.length) {
      output.innerHTML = `<div class="console-empty">No ${logFilter === 'all' ? '' : logFilter + ' '}output yet. Launch the game or prepare shaders to stream live logs.</div>`
      return
    }
  } else {
    if (!matching.length) return
    const empty = output.querySelector('.console-empty')
    if (empty) empty.remove()
  }

  const fragment = document.createDocumentFragment()
  for (const line of matching) fragment.append(createLogRowElement(line))
  output.append(fragment)

  while (output.childElementCount > MAX_LOG_LINES) {
    output.firstElementChild?.remove()
  }

  if (autoScroll) {
    output.scrollTop = output.scrollHeight
    const jump = el('jump-latest')
    if (jump) jump.hidden = true
  }
}

/* ============================================================================
 * PALETTE STUDIO (Slide-over Drawer)
 * ============================================================================ */

function setPaletteOpen(next: boolean): void {
  paletteOpen = next
  const drawer = el('palette-drawer')
  const backdrop = el('drawer-backdrop')
  const trigger = el('palette-trigger')
  if (drawer) {
    drawer.classList.toggle('open', next)
    drawer.setAttribute('aria-hidden', String(!next))
  }
  if (backdrop) backdrop.classList.toggle('open', next)
  if (trigger) trigger.setAttribute('aria-expanded', String(next))

  if (next) {
    drawPaletteDrawer()
    window.setTimeout(() => {
      drawer?.querySelector<HTMLElement>('button, input')?.focus()
    }, 50)
  } else {
    trigger?.focus()
  }
}

function drawPaletteDrawer(): void {
  const body = el('palette-drawer-body')
  const resetBtn = el<HTMLButtonElement>('palette-reset-btn')
  if (!body) return

  const activePreset = detectActivePreset(config.theme)
  const custom = hasCustomTokenOverrides(config.theme)
  const resolved = resolveEffectiveTokens(config.theme)

  const presetsHtml = PALETTE_PRESETS.map(preset => {
    const isPressed = preset.id === activePreset && !custom
    return `
      <button type="button" class="preset-card" data-preset="${preset.id}" aria-pressed="${isPressed}">
        <span class="preset-card-left">
          <span class="preset-chip" aria-hidden="true">
            <span style="background:${preset.tokens.bg}"></span>
            <span style="background:${preset.tokens.surface}"></span>
            <span style="background:${preset.tokens.accent}"></span>
          </span>
          <span>
            <span class="preset-name">${esc(preset.name)}</span><br>
            <span class="preset-tagline">${esc(preset.tagline)}</span>
          </span>
        </span>
        <span class="preset-check">${icons.check}</span>
      </button>`
  }).join('')

  const coreHtml = CORE_TOKEN_KEYS.map(key => {
    const meta = THEME_TOKENS.find(t => t.key === key)!
    const val = resolved[key]
    return `
      <div class="swatch-field">
        <span class="swatch-field-label">${esc(meta.label)}</span>
        <div class="swatch-input-row">
          <input type="color" class="swatch-picker" data-swatch-picker="${key}" value="${val}" aria-label="${esc(meta.label)} color picker">
          <input type="text" class="swatch-hex" data-swatch-hex="${key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
        </div>
      </div>`
  }).join('')

  const allTokensHtml = THEME_TOKENS.map(meta => {
    const val = resolved[meta.key]
    return `
      <div class="token-row">
        <span class="token-row-label" title="--${meta.key}">${esc(meta.label)}</span>
        <input type="color" class="swatch-picker" data-swatch-picker="${meta.key}" value="${val}" aria-label="${esc(meta.label)} picker">
        <input type="text" class="swatch-hex" data-swatch-hex="${meta.key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
      </div>`
  }).join('')

  body.innerHTML = `
    <div>
      <div class="drawer-section-label">Color Presets</div>
      <div class="preset-list">${presetsHtml}</div>
    </div>
    <div>
      <div class="drawer-section-label">Quick Swatches</div>
      <div class="swatch-grid">${coreHtml}</div>
    </div>
    <details class="tokens-disclosure" id="palette-tokens-disclosure"${tokensOpen ? ' open' : ''}>
      <summary>
        <span>All 14 CSS Tokens</span>
        <span class="chevron">${icons.chevron}</span>
      </summary>
      <div class="token-list">${allTokensHtml}</div>
    </details>`

  if (resetBtn) {
    resetBtn.textContent = custom ? 'Reset Overrides' : 'Reset Default'
    resetBtn.disabled = !custom && activePreset === 'sunset'
  }
}

function applyTokenColorChange(tokenKey: string, hexValue: string, fromCoreAccent = false): void {
  const normalized = normalizeHex(hexValue)
  if (!isValidHex(normalized)) return

  if (detectActivePreset(config.theme) === 'ink') {
    const inkTokens = getPreset('ink').tokens
    config.theme.colors = { ...inkTokens, ...config.theme.colors }
  }

  config.theme.colors[tokenKey] = normalized

  if (fromCoreAccent && tokenKey === 'accent') {
    const autoInk = contrastInkForHex(normalized)
    config.theme.colors['accent-fg'] = autoInk
    for (const input of document.querySelectorAll<HTMLInputElement>(
      `[data-swatch-picker="accent-fg"], [data-swatch-hex="accent-fg"]`,
    )) {
      input.value = autoInk
      input.removeAttribute('aria-invalid')
    }
  }

  for (const input of document.querySelectorAll<HTMLInputElement>(
    `[data-swatch-picker="${CSS.escape(tokenKey)}"], [data-swatch-hex="${CSS.escape(tokenKey)}"]`,
  )) {
    if (document.activeElement !== input) input.value = normalized
    input.removeAttribute('aria-invalid')
  }

  applyThemeToDocument(config.theme)
  updatePaletteTrigger()

  const activePreset = detectActivePreset(config.theme)
  const custom = hasCustomTokenOverrides(config.theme)
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.preset-card[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === activePreset && !custom))
  }
  const resetBtn = el<HTMLButtonElement>('palette-reset-btn')
  if (resetBtn) {
    resetBtn.textContent = custom ? 'Reset Overrides' : 'Reset Default'
    resetBtn.disabled = !custom && activePreset === 'sunset'
  }

  scheduleColorSave()
}

/* ============================================================================
 * Mods
 * ============================================================================ */

const modsPage = createModsPage({
  config: () => config,
  visible: () => tab === 'Mods',
  active: () => gameRuns() || isBusyProcess(),
  changed: value => {
    const detail = el('play-mod-state')
    if(detail) detail.innerHTML = captionHtml(value.split(' · '))
  },
  redraw: () => renderPane(),
  notice: setNotice,
  esc,
  formatBytes,
  icons,
})

/* ============================================================================
 * Marketplace
 * ============================================================================ */

const marketPage = createMarketPage({
  config: () => config,
  visible: () => tab === 'Marketplace',
  redraw: () => renderPane(),
  badge: updateMarketBadge,
  notice: setNotice,
  esc,
  formatBytes,
  icons,
})

function updateMarketBadge(): void {
  const badge = el('nav-badge-market')
  if (!badge) return
  const count = marketPage.updates()
  badge.hidden = !count
  badge.textContent = String(count)
}

/* ============================================================================
 * Trophies
 * ============================================================================ */

let trophyRequested=false
const trophiesPage = createTrophiesPage({
  config: () => config,
  recording: () => config.launch.trophies,
  visible: () => tab === 'Trophies',
  redraw: () => renderPane(),
  notice: setNotice,
  esc,
  row: renderFieldByKey,
  look: () => config.launch,
  places: launchFields.find(field => field.key === 'trophyPlace')?.choices ?? [],
  icons,
})

/* ============================================================================
 * Release notes
 * ============================================================================ */

/** The version whose notes were last seen: what came after it is new. */
const NOTES_SEEN_KEY = 'tequila.notesSeen'
let newNotes = false

const notesPage = createReleaseNotesPage({
  seen: () => {
    try {
      return localStorage.getItem(NOTES_SEEN_KEY)
    } catch {
      return null
    }
  },
  notice: setNotice,
  showVersions: openVersionRollback,
  switchTo: release => switchRelease(release, false),
})

function markNotesSeen(): void {
  newNotes = false
  try {
    localStorage.setItem(NOTES_SEEN_KEY, boot.appVersion)
  } catch {
    // No storage: they are new again at the next start.
  }
}

/** At the start. `firstStart`: nothing is new to who has only just come. */
async function lookForNewNotes(firstStart: boolean): Promise<void> {
  if (firstStart) return markNotesSeen()
  try {
    newNotes = localStorage.getItem(NOTES_SEEN_KEY) !== boot.appVersion && (await notesPage.hasNew())
  } catch (error) {
    console.warn('Release notes', error)
  }
  // (Opened meanwhile, it has shown them.)
  if (tab === 'Notes') newNotes = false
  drawNotesButton()
}

function drawNotesButton(): void {
  const button = el<HTMLButtonElement>('rail-notes-btn')
  if (!button) return
  if (tab === 'Notes') button.setAttribute('aria-current', 'page')
  else button.removeAttribute('aria-current')
  const dot = el('nav-dot-notes')
  if (dot) dot.hidden = !newNotes
  button.title = newNotes ? 'Release notes: this version is new' : 'Release notes of every version'
  button.setAttribute('aria-label', button.title)
}

function openNotes(version?: string): void {
  selectTab('Notes')
  notesPage.opened(version)
  markNotesSeen()
  drawNotesButton()
}

/* ============================================================================
 * Main View Renderer
 * ============================================================================ */

const ime = watchIme(document)

function renderPane(): void {
  ime.whenIdle(drawPane)
}

function drawPane(): void {
  const canvas = el('canvas')
  const pane = el('pane')
  if (!canvas || !pane) return
  const settingsPane = el(GLASS ? 'glass-scroll' : 'canvas')
  if (drawnSettingsTab && settingsPane && el('settings-content')?.childElementCount) settingsPlaces.set(drawnSettingsTab, settingsPane.scrollTop)
  const keep=pane.getAttribute('aria-labelledby')==='tab-'+tab
  const old=keep?pane.querySelector<HTMLElement>('.preview-page'):null
  const scrollY=old?.scrollTop||0
  const openPanels=Array.from(old?.querySelectorAll('details')||[]).map(d=>d.open)
  const searchFocus=keep&&document.activeElement?.matches('.rail-search input')
  const caret=searchFocus?(document.activeElement as HTMLInputElement).selectionStart:null

  canvas.classList.toggle('is-console', tab === 'Console')
  pane.setAttribute('aria-labelledby', tab === 'Notes' ? 'rail-notes-btn' : 'tab-' + tab)

  switch (tab) {
    case 'Home': pane.innerHTML=glassHome();break
    case 'Play':
      pane.innerHTML = (GLASS ? updateBannerHtml : '') + renderPlay()
      break
    case 'Setup':
      pane.innerHTML = renderSetup()
      break
    case 'Settings':
      pane.innerHTML = renderSettings()
      drawSettingsTabContent()
      break
    case 'Runtimes':
      pane.innerHTML = renderRuntimes()
      drawRuntimeProgress()
      break
    case 'Mods':
      pane.innerHTML = modsPage.render()
      break
    case 'Marketplace':
      pane.innerHTML = marketPage.render()
      break
    case 'Trophies':
      pane.innerHTML = trophiesPage.render()
      break
    case 'Console':
      pane.innerHTML = renderConsole()
      appendConsoleLines(logLines, true)
      wireConsoleScroll()
      syncReportButtons()
      break
    case 'Notes':
      // (Drawn again it is the same element: what has the focus in it keeps it.)
      if (pane.firstElementChild !== notesPage.element()) pane.replaceChildren(notesPage.element())
      break
  }
  if(GLASS)decoratePane(pane)
  if(old){
    const current=pane.querySelector<HTMLElement>('.preview-page')
    current?.querySelectorAll('details').forEach((d,i)=>{if(openPanels[i])d.open=true})
    if(current)current.scrollTop=scrollY
    if(searchFocus){
      const input=pane.querySelector<HTMLInputElement>('.rail-search input')
      input?.focus({preventScroll:true})
      if(caret!==null)input?.setSelectionRange(caret,caret)
    }
  }
  if(GLASS && tab==='Play' && ready && !trophyRequested){
    trophyRequested=true
    void trophiesPage.refresh().then(()=>{const e=el('play-trophy-state');if(e)e.textContent=trophiesPage.summary()})
  }

  updateChrome()
}

function wireConsoleScroll(): void {
  const output = el('log-console')
  if (!output) return
  output.addEventListener('scroll', () => {
    const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 36
    const jump = el('jump-latest')
    if (!atBottom && autoScroll) {
      autoScroll = false
      const btn = el('toggle-autoscroll')
      if (btn) btn.setAttribute('aria-pressed', 'false')
      if (jump) jump.hidden = false
    } else if (atBottom && !autoScroll) {
      if (jump) jump.hidden = true
    }
  })
}

/* ============================================================================
 * Backend Data Sync & IPC Actions
 * ============================================================================ */

async function refreshReady(): Promise<void> {
  const allKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir', 'fastStreamDir', 'bindings']
  const requiredKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir']
  const snapshot = allKeys.map(k => config.paths[k])

  const results = await Promise.allSettled(
    allKeys.map((key, i) => invoke<void>('check_path', { key, path: snapshot[i] })),
  )

  if (allKeys.some((k, i) => config.paths[k] !== snapshot[i])) return

  const wasReady = ready
  allKeys.forEach((key, i) => {
    const field = pathFields.find(f => f.key === key)!
    const raw = snapshot[i]
    const res = results[i]
    if (res.status === 'fulfilled') {
      if (field.optional && !raw) {
        pathStates[key] = { state: 'optional', detail: key === 'fastStreamDir' ? 'Default' : 'Optional' }
      } else {
        pathStates[key] = { state: 'ok', detail: field.optional ? 'Active' : 'Ready' }
      }
    } else {
      const reason = String(res.reason ?? 'Invalid path')
      pathStates[key] = {
        state: raw ? 'error' : 'missing',
        detail: raw ? reason : 'Not set',
      }
    }
  })

  ready = requiredKeys.every(k => pathStates[k].state === 'ok')
  if (tab === 'Play' && (wasReady !== ready || !ready)) {
    renderPane()
  } else if (tab === 'Play') {
    updateFactsBar()
    updateChrome()
  } else if (tab === 'Settings' && (settingsTab === 'game' || settingsTab === 'advanced')) {
    drawSettingsTabContent()
    updateChrome()
  } else {
    updateChrome()
  }
  void refreshMfgStatus()
  if (boot?.autoPlay && ready && !autoPlayTriggered && !isBusyProcess() && !outsideGame) {
    autoPlayTriggered = true
    void launchProcess('play')
  }
}

/** Looks for MFGUnlocker.dll where a start does. */
async function refreshMfgStatus(): Promise<void> {
  void refreshExternal()
  const request = ++mfgRequest
  const next = await invoke<MfgStatus>('mfg_status', { config }).catch(() => undefined)
  if (!next || request !== mfgRequest || JSON.stringify(next) === JSON.stringify(mfgStatus)) return
  mfgStatus = next
  if (tab === 'Play' || settingsTab === 'framegen' || settingsTab === 'upscaling') refreshSettingsViewPreservingFocus()
}

async function refreshSettings(report = false): Promise<void> {
  if (savingCount > 0 || Object.keys(pendingSettingWrites).length > 0 || !config.paths.dataDir) return
  void refreshPadBindings()
  const request = ++settingsRequest
  const dataDir = config.paths.dataDir
  const [snapshot, backup, inFile] = await Promise.allSettled([
    invoke<Values>('load_settings', { dataDir }),
    invoke<boolean>('has_settings_backup', { dataDir }),
    invoke<string | null>('chosen_resolution', { dataDir }),
  ])
  if (request !== settingsRequest || dataDir !== config.paths.dataDir) return
  const changed = snapshot.status === 'fulfilled' && JSON.stringify(snapshot.value) !== JSON.stringify(values)
  const resolutionChanged = inFile.status === 'fulfilled' && inFile.value !== gameResolution
  const backupChanged = backup.status === 'fulfilled' && backup.value !== hasSettingsBackup
  if (snapshot.status === 'fulfilled') values = snapshot.value
  if (backup.status === 'fulfilled') hasSettingsBackup = backup.value
  if (inFile.status === 'fulfilled') gameResolution = inFile.value
  if (changed || resolutionChanged || (backupChanged && tab === 'Settings' && settingsTab === 'graphics')) {
    refreshSettingsViewPreservingFocus()
  }
  if (report) {
    if (snapshot.status === 'rejected') setNotice(snapshot.reason, true)
    else if (backup.status === 'rejected') setNotice(backup.reason, true)
    else setNotice('Reloaded settings.ini from disk.')
  }
  if (snapshot.status === 'fulfilled') settleFrameCounts()
}

async function changePath(key: keyof Paths | 'mfgUnlocker', value: string): Promise<void> {
  const previous = key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]
  if (value === previous) return
  const input = el<HTMLInputElement>('path-' + key)
  try {
    await invoke<void>('check_path', { key, path: value })
    if (key === 'dataDir') await flushSettingWrites()
    if (key === 'mfgUnlocker') config.launch.mfgUnlocker = value
    else config.paths[key] = value
    if (input) input.value = input.title = value
    setNotice()
    await saveConfig(key === 'mfgUnlocker' ? 'Custom MFG DLL' : pathFields.find(f => f.key === key)?.label)

    if (key === 'dataDir') {
      settingsRequest++
      values = {}
      gameResolution = null
      hasSettingsBackup = false
      await refreshSettings()
      if (previous) {
        setNotice(`Data folder changed. Existing saves in "${previous}" were not moved — use PC Setup → Import Saves if you want to copy them here.`)
      }
    }
    if (key === 'bindings' || key === 'gameDir') {
      bindingsState = undefined
      await refreshBindings()
    }
    if (key === 'larpExe') {
      packages = []
      runtimesChecked = false
      runtimeRequest++
      void refreshRuntimes(tab === 'Runtimes')
      modsPage.reset()
      marketPage.reset()
      trophyRequested=false
      trophiesPage.reset()
    }
    if (key === 'cacheDir' || key === 'fastStreamDir') {
      fastStreamOf = undefined
      fastStream = undefined
      updateHeroFastStream()
      if (tab === 'Settings' && settingsTab === 'advanced') void measureFastStream()
    }
    if (tab === 'Settings') drawSettingsTabContent()
    await refreshReady()
    if (key === 'gameDir') await checkGameFolder(value)
  } catch (error) {
    if (input && (key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]) === previous) {
      input.value = previous
    }
    setNotice(error, true)
    if (key !== 'gameDir' || !value) return
    // (The folder above the game's, or one inside it: the right one is offered.)
    const check = await invoke<SetupCheck>('check_game_folder', { gameDir: value }).catch(() => undefined)
    if (check?.folder && config.paths.gameDir === previous) {
      const [near] = gameFolderActions(check)
      setNotice(`The game's files are in ${check.folder}`, true, [near])
    }
  }
}

/** A new game folder is looked at at once: one with a copy of the program alone cannot be played from. */
async function checkGameFolder(gameDir: string): Promise<void> {
  const check = await invoke<SetupCheck>('check_game_folder', { gameDir })
  if (config.paths.gameDir !== gameDir) return
  setupChecks = setupChecks.map(c => (c.id === check.id ? check : c))
  if (tab === 'Setup') renderPane()
  updateSetupBadge()
  if (check.status !== 'bad') return
  if (!setupChecks.includes(check)) setupChecks.push(check)
  setNotice(check.detail, true, gameFolderActions(check))
}

async function pickPath(key: keyof Paths | 'mfgUnlocker'): Promise<void> {
  const field = pathFields.find(f => f.key === key)
  const ext = key === 'mfgUnlocker' ? 'dll' : field?.ext
  const current = key === 'mfgUnlocker' ? config.launch.mfgUnlocker : config.paths[key]
  const chosen = await open({
    title: 'Select ' + (field?.label ?? 'MFG-Unlocker DLL'),
    directory: !ext,
    multiple: false,
    defaultPath: current || undefined,
    filters: ext ? [{ name: ext.toUpperCase() + ' files', extensions: [ext] }] : undefined,
  })
  if (typeof chosen === 'string') await changePath(key, chosen)
}

const MAX_RT_WARNING_KEY = 'tequila.maxRtWarning'
let askingAboutMaxRt = false
let askingForPassword = false

/** Tells a player with Max Ray Tracing on that this run would lose it. False: the game is not to start. */
async function mayPlayWithoutMaxRt(): Promise<boolean> {
  if (askingAboutMaxRt) return false
  if (settingValue('beer_rr') !== 'on') return true
  try {
    if (localStorage.getItem(MAX_RT_WARNING_KEY) === 'off') return true
  } catch {
    // No storage: it is asked each time.
  }
  askingAboutMaxRt = true
  try {
    // (Asked for at the start already. An answer that does not come must not hold the game.)
    await Promise.race([detectHardware(), new Promise(resolve => window.setTimeout(resolve, 5000))])
    const loss = maxRtLoss({
      maxRt: settingValue('beer_rr'),
      rayReconstruction: settingValue('ray_reconstruction'),
      upscaler: settingValue('upscaler'),
      forced: config.launch.rrForce,
      nvidia: isNvidiaGpu(),
      budgetBytes: hardware?.vramBudgetBytes,
      limitMib: config.launch.cardBudget,
    })
    if (!loss) return true
    const { answer, never } = await askAboutMaxRt(loss)
    if (answer === 'cancel') return false
    if (never) {
      try {
        localStorage.setItem(MAX_RT_WARNING_KEY, 'off')
      } catch {
        // No storage: it is asked again.
      }
    }
    if (answer === 'force') {
      saveTitleSetting('ray_reconstruction', 'force on')
      if (tab === 'Play' || tab === 'Settings') refreshSettingsViewPreservingFocus()
      // (Not saved: the notice says why, and the game would start without it.)
      if (!await settingsQueue) return false
    }
    // (Something else may have begun while the question was open.)
    return !isBusyProcess() && !runtimeBusy && ready
  } finally {
    askingAboutMaxRt = false
  }
}


/** A closed test asks for its password before the first start of the game. Everything else, and the way back to another version, stays open. */
async function mayPlayTest(): Promise<boolean> {
  if (askingForPassword) return false
  askingForPassword = true
  try {
    // (The launcher refuses the start by itself too: an answer that does not come opens nothing.)
    if (!await invoke<boolean>('test_locked').catch(() => false)) return true
    const answer = await askForTestPassword(password => invoke<boolean>('unlock_test', { password }))
    if (answer === 'versions') await showAllVersions()
    return answer === 'open' && !isBusyProcess() && !runtimeBusy && ready
  } finally {
    askingForPassword = false
  }
}

async function launchProcess(kind: ProcessKind, benchmark = false, flicker = false): Promise<void> {
  if (isBusyProcess() || runtimeBusy) return
  if (kind === 'play' && !ready) return
  if (kind === 'play' && !await mayPlayTest()) return
  if (kind === 'play' && !await mayPlayWithoutMaxRt()) return
  starting = true
  resetLiveMetrics(kind)
  updateChrome()
  setNotice()

  try {
    settleFrameCounts()
    await flushSettingWrites()
    await Promise.all([configQueue, settingsQueue])
    if (flicker) await invoke<void>('start_flicker_test', {
      config,
      scenePath: flickerScene,
      sceneIds: flickerScene ? null : runnableScenes(flickerScenes, flickerSelected),
      lengthScale: flickerScene ? null : flickerLength,
    })
    else await invoke<void>('start_process', { config, kind, changes: {}, benchmark })
  } catch (error) {
    telemetry.startedAt = null
    setNotice(error, true)
  } finally {
    starting = false
    updateChrome()
  }
}

function clearShadersDisabled(): boolean {
  return isBusyProcess() || gameRuns() || runtimeBusy || updateInstalling || !config.paths.cacheDir
}

/** They take long to make, so one stray click deletes nothing. */
function askClearShaders(): void {
  if (clearShadersDisabled() || el('confirm-clear-shaders')) return
  if (!GLASS) {
    setNotice(
      'Clear the shader cache? The next start or Prepare Shaders builds it again, which can take half an hour or more. Saves, settings and mods are kept.',
      false,
      [
        { label: 'Clear Shader Cache', action: 'clear-shaders', primary: true },
        { label: 'Cancel', action: 'dismiss-notice' },
      ],
    )
    return
  }
  const dialog = document.createElement('dialog')
  dialog.id = 'confirm-clear-shaders'
  dialog.className = 'glass-dialog'
  dialog.setAttribute('aria-labelledby','clear-shaders-title')
  dialog.setAttribute('aria-describedby','clear-shaders-warning')
  dialog.innerHTML = `
    <h2 id="clear-shaders-title">Clear the shader cache?</h2>
    <p id="clear-shaders-warning">The next start or Prepare Shaders builds it again, which can take half an hour or more. Saves, settings and mods are kept.</p>
    <form method="dialog"><footer>
      <button class="btn" value="cancel" autofocus>Cancel</button>
      <button class="btn primary" value="clear">Clear Shader Cache</button>
    </footer></form>`
  dialog.addEventListener('close', () => {
    dialog.remove()
    if (dialog.returnValue === 'clear') void clearShaders()
  }, { once:true })
  document.body.append(dialog)
  dialog.showModal()
}

async function clearShaders(): Promise<void> {
  if (clearShadersDisabled()) return
  clearingShaders = true
  setNotice('Clearing the shader cache…')
  updateChrome()
  try {
    await configQueue
    const { removedFiles, freedBytes, failedFiles } = await invoke<ClearedShaders>('clear_shader_cache', { config })
    const files = removedFiles.toLocaleString()
    if (failedFiles) {
      setNotice(`Shader cache partly cleared. Files removed: ${files}. Space freed: ${formatBytes(freedBytes)}. Files still in use: ${failedFiles.toLocaleString()}.`, true)
    } else if (removedFiles) {
      setNotice(`Shader cache cleared. Files removed: ${files}. Space freed: ${formatBytes(freedBytes)}.`)
    } else {
      setNotice('The shader cache is already empty.')
    }
  } catch (error) {
    setNotice(error, true)
  } finally {
    clearingShaders = false
    updateChrome()
  }
  // The state of the folders, and the sizes PC Setup shows. (Not all its checks: a failure there would replace the notice.)
  void refreshReady()
  nativeState = await invoke<NativeState>('native_state', { config }).catch(() => nativeState)
  if (tab === 'Setup') renderPane()
}

/** Asks for the size once for each cache folder, and again after the game or a clearing. */
async function measureFastStream(): Promise<void> {
  const folder = config.paths.fastStreamDir || config.paths.cacheDir
  if (!folder || fastStreamOf === folder || isBusyProcess() || gameRuns()) return
  fastStreamOf = folder
  fastStream = undefined
  const kind: FastStreamKind = 'fastStreamSize'
  // (Another operation runs: the next look at the page asks again.)
  await invoke<void>('start_process', { config, kind, changes: {} }).catch(() => { fastStreamOf = undefined })
}

/** Every size can be filled before play. With a cap, what is seen everywhere comes first. */
function mayPrebuild(): boolean {
  return config.launch.gdeflateCacheMode !== 'off'
}

function prebuildDisabled(): boolean {
  return clearShadersDisabled() || !config.paths.larpExe || !config.paths.gameDir
}

/** Looks at the cache and its drive now. Goes on without an answer after a while. */
async function lookAtFastStream(): Promise<void> {
  fastStreamOf = undefined
  const answer = new Promise<void>(resolve => { fastStreamAnswer = resolve })
  await measureFastStream()
  await Promise.race([answer, new Promise(resolve => setTimeout(resolve, 3000))])
  fastStreamAnswer = undefined
}

async function askPrebuildFastStream(): Promise<void> {
  if (!mayPrebuild() || prebuildDisabled() || document.querySelector('dialog[open]')) return
  setNotice()
  await configQueue
  await lookAtFastStream()
  const folder = fastStream?.folder ?? config.paths.fastStreamDir
  const go = await askBeforePrebuild({ size: config.launch.gdeflateCacheMode, folder, free: fastStream?.freeDiskBytes ?? undefined, have: fastStream?.bytes }, formatBytes)
  if (go && mayPrebuild()) await launchProcess('prebuildFastStream')
}

function askClearFastStream(): void {
  if (clearShadersDisabled()) return
  setNotice(
    'Clear the Fast-Stream Cache? The game fills it again while the option is on. Saves, settings, mods and shaders are kept.',
    false,
    [
      { label: 'Clear Fast-Stream Cache', action: 'clear-fast-stream', primary: true },
      { label: 'Cancel', action: 'dismiss-notice' },
    ],
  )
}

/** The answer comes as `fast-stream-cache`. */
async function clearFastStream(): Promise<void> {
  if (clearShadersDisabled()) return
  clearingFastStream = true
  setNotice('Clearing the Fast-Stream Cache…')
  updateChrome()
  try {
    await configQueue
    const kind: FastStreamKind = 'clearFastStream'
    await invoke<void>('start_process', { config, kind, changes: {} })
  } catch (error) {
    clearingFastStream = false
    setNotice(error, true)
    updateChrome()
  }
}

function showFastStream(state: FastStreamCache): void {
  fastStream = state
  fastStreamAnswer?.()
  const size = el('fast-stream-size')
  if (size) size.textContent = fastStreamSize()
  if (!state.cleared) return
  clearingFastStream = false
  const files = state.removedFiles.toLocaleString()
  const freed = formatBytes(state.freedBytes)
  if (state.failedFiles) {
    setNotice(`Fast-Stream Cache partly cleared. Files removed: ${files}. Space freed: ${freed}. Files still in use: ${state.failedFiles.toLocaleString()}.`, true)
  } else if (state.removedFiles) {
    setNotice(`Fast-Stream Cache cleared. Files removed: ${files}. Space freed: ${freed}.`)
  } else {
    setNotice('The Fast-Stream Cache is already empty.')
  }
  updateChrome()
}

async function stopProcess(): Promise<void> {
  if (stopping || !process?.active) return
  stopping = true
  updateChrome()
  try {
    await invoke<void>('stop_process')
  } catch (error) {
    stopping = false
    setNotice(error, true)
    updateChrome()
  }
}

async function refreshRuntimes(rerender = true): Promise<void> {
  const request = ++runtimeRequest
  runtimeLoading = true
  if (rerender && tab === 'Runtimes') renderPane()
  try {
    const next = await invoke<Package[]>('runtime_status', { larpExe: config.paths.larpExe })
    if (request === runtimeRequest) {
      packages = next
      runtimesChecked = true
      void refreshMfgStatus()
      void refreshBenchmarkAvailability()
    }
  } catch (error) {
    if (request === runtimeRequest && rerender) setNotice(error, true)
  } finally {
    if (request === runtimeRequest) {
      runtimeLoading = false
      if (tab === 'Runtimes') renderPane()
      else if (tab === 'Play') {
        updateQuickGraphics()
        updateFactsBar()
      } else if (tab === 'Settings' && (settingsTab === 'upscaling' || settingsTab === 'framegen')) {
        drawSettingsTabContent()
        updateChrome()
      } else {
        updateChrome()
      }
    }
  }
}

async function installRuntimeIds(ids: string[]): Promise<void> {
  if (runtimeBusy || isBusyProcess() || !config.paths.larpExe || !ids.length) return
  runtimeBusy = true
  runtimeRequest++
  runtimeLoading = false
  setNotice()
  updateChrome()

  try {
    const larpExe = config.paths.larpExe
    for (const id of ids) {
      runtimeProgress = { id, message: `Installing ${id}…`, bytes: 0, total: null }
      updateChrome()
      drawRuntimeProgress()
      packages = await invoke<Package[]>('install_runtimes', { larpExe, id })
    }
    runtimesChecked = true
    setNotice('Installed and verified DLSS Frame Gen + MFG-Unlocker runtimes.')
  } catch (error) {
    setNotice(error, true)
    await refreshRuntimes(false)
  } finally {
    runtimeBusy = false
    updateLookButtons()
    runtimeProgress = undefined
    void refreshMfgStatus()
    void refreshBenchmarkAvailability()
    if (tab === 'Runtimes') renderPane()
    else if (tab === 'Play') {
      updateQuickGraphics()
      updateFactsBar()
    } else if (tab === 'Settings') {
      drawSettingsTabContent()
      updateChrome()
    } else {
      updateChrome()
    }
  }
}

async function runRuntimeAction(act: string, id?: string): Promise<void> {
  if (runtimeBusy || isBusyProcess() || !config.paths.larpExe) return
  let files: string[] = []
  if (act === 'import') {
    const selection = await open({
      title: 'Import runtime files',
      multiple: true,
      filters: [{ name: 'Runtime files', extensions: ['dll', 'zip', 'nupkg', 'txt'] }],
    })
    files = Array.isArray(selection) ? selection : selection ? [selection] : []
    if (!files.length || runtimeBusy || isBusyProcess()) return
  }

  runtimeBusy = true
  runtimeRequest++
  runtimeLoading = false
  runtimeProgress = {
    id: id ?? (act === 'all' ? '' : act),
    message: 'Preparing…',
    bytes: 0,
    total: null,
  }
  updateChrome()
  drawRuntimeProgress()
  setNotice()

  try {
    const larpExe = config.paths.larpExe
    packages =
      act === 'import'
        ? await invoke<Package[]>('import_runtime', { larpExe, id, files })
        : await invoke<Package[]>('install_runtimes', { larpExe, id: act === 'all' ? null : act })
    runtimesChecked = true
    setNotice(act === 'import' ? 'Verified and imported runtime files.' : 'Runtime installation complete.')
  } catch (error) {
    setNotice(error, true)
    await refreshRuntimes(false)
  } finally {
    runtimeBusy = false
    updateLookButtons()
    runtimeProgress = undefined
    void refreshMfgStatus()
    void refreshBenchmarkAvailability()
    if (tab === 'Runtimes') renderPane()
    else if (tab === 'Play') {
      updateQuickGraphics()
      updateFactsBar()
    } else if (tab === 'Settings') {
      drawSettingsTabContent()
      updateChrome()
    } else {
      updateChrome()
    }
  }
}

async function openRuntimeFolderDialog(pkgId: string): Promise<void> {
  const root = larpRootDir()
  if (!root) return
  const pkg = packages.find(p => p.id === pkgId)
  const targetDir = pkg && pkg.status !== 'Missing' && pkg.folder ? `${root}\\${pkg.folder}` : root
  try {
    await open({
      title: pkg ? `${pkg.title} — ${targetDir}` : `Runtime Directory — ${root}`,
      directory: true,
      multiple: false,
      defaultPath: targetDir,
    })
  } catch {
    await open({
      title: `Runtime Directory — ${root}`,
      directory: true,
      multiple: false,
      defaultPath: root,
    })
  }
}

/* ============================================================================
 * Settings Mutation & Presets
 * ============================================================================ */

function setLaunchOptionValue(key: keyof LaunchOptions, value: string | boolean | number | null): void {
  const consoleChange = key === 'console' && typeof value === 'string' && value !== activeConsolePreset()
  const optiMade = fgMaker(fgState()) === 'optiscaler'
  Object.assign(config.launch, { [key]: value })
  // (The game's own frame generation is on for a DLSS input and off for the upscaler's. One that was off for both stays so.)
  if (key === 'optiscalerFgInput' && fgMode(config.launch) === 'optiscaler' && (optiMade || !optiTakesGameFrames()) && !optiscalerLeftOut()) {
    for (const [name, next] of Object.entries(makerChanges('optiscaler', fgState()).settings)) saveTitleSetting(name, next)
  }
  if (key === 'optiscalerXefg' && value === true) {
    if (config.launch.dlssInt8 !== 'off') {
      config.launch.optiscalerXefg = false
      setNotice('To use OptiScaler, turn off DLSS INT8 first.', true)
      refreshSettingsViewPreservingFocus()
      return
    }
    // (What makes the frames in MFG mode is kept for the way back.)
    config.launch.useMfgUnlocker = false
  }
  if ((key === 'useMfgUnlocker' || key === 'xemfgStandalone') && value === true && config.launch.optiscalerXefg) {
    Object.assign(config.launch, { [key]: false })
    setNotice('Disable OptiScaler + dlssg-to-xefg MFG before enabling MFG-Unlocker.', true)
    refreshSettingsViewPreservingFocus()
    return
  }
  if (key === 'dlssInt8' && value !== 'off' && config.launch.optiscalerXefg) {
    config.launch.dlssInt8 = 'off'
    setNotice('Disable OptiScaler + dlssg-to-xefg MFG before enabling DLSS INT8 Acceleration.', true)
    refreshSettingsViewPreservingFocus()
    return
  }
  if (key === 'xemfgStandalone' && value === true && !config.launch.useMfgUnlocker) {
    config.launch.useMfgUnlocker = true
  }
  // The switch counts again, and not the mode the game kept from the last time.
  if (key === 'perfOverlay' && config.paths.dataDir) {
    delete values.overlay_mode
    pendingSettingWrites.overlay_mode = 'default'
    void flushSettingWrites()
  }
  // Each console has its preset: graphics quality back to the game's own for that
  // console, Series S lighter, Series X with the finest textures (↺ restores).
  if (consoleChange) void replaceSettings('apply_console_preset', value as string)
  const field = launchFields.find(f => f.key === key)
  const label =
    key === 'resolution'
      ? 'Resolution'
      : key === 'display'
        ? 'Display / Monitor'
        : field?.label ?? key
  const choiceLabel = field?.choices?.find(([v]) => v === value)?.[1]
  const on = field?.words ? value === field.words[1] : value
  const valStr =
    key === 'subrenderWorkers' && value === 0
      ? 'Auto'
      : key === 'display'
        ? value === 'default'
          ? 'Default'
          : `Monitor ${value}`
        : (key === 'cpuProfile' || key === 'optiscalerFgInput' || key === 'optiscalerFgOutput' || key.startsWith('troph')) && choiceLabel
          ? choiceLabel
          : typeof on === 'boolean'
            ? on
              ? 'On'
              : 'Off'
            : value == null
              ? 'Default'
              : formatChoiceLabel(String(value))
  void saveConfig(`${label}: ${valStr}`).catch(() => undefined)
  settleFrameCounts()
  refreshSettingsViewPreservingFocus()
  updateHeroFastStream()
  if (key === 'allowDevUpdates') recheckUpdates()
  if (key.startsWith('troph') && tab === 'Trophies') trophiesPage.changed(key)
  if (key === 'resolution' || key === 'console') scheduleSetupRefresh()
}

function handleLaunchInput(target: HTMLInputElement | HTMLSelectElement, key: keyof LaunchOptions | 'aspectRatio'): void {
  if (!target.reportValidity()) return
  if (key === 'aspectRatio') {
    customResOpen = false
    customResDraftW = null
    customResDraftH = null
    customResError = ''
    setLaunchOptionValue('resolution', resolutionForAspect(target.value, config.launch.resolution, resolutionChoices(), hardware))
    return
  }
  if (key === 'resolution') {
    if (target.value === 'custom') {
      customResOpen = true
      customResError = ''
      const [w, h] = currentCustomResInputs(config.launch.resolution)
      customResDraftW = w
      customResDraftH = h
      refreshSettingsViewPreservingFocus()
      document.querySelector<HTMLInputElement>('input[data-custom-res="w"]')?.focus()
      return
    }
    customResOpen = false
    customResDraftW = null
    customResDraftH = null
    customResError = ''
  }
  const field = launchFields.find(f => f.key === key)
  let value: string | boolean | number | null = target.value
  if (key === 'mipBias') {
    value = target.value.trim() || 'stable'
    if (!field?.choices?.some(([mode]) => mode === value) &&
        (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(value) || !Number.isFinite(Math.fround(Number(value))))) {
      setNotice('Choose stable, auto-soft, auto, off or a finite numeric offset.', true)
      return
    }
  } else if (key === 'frameCap') {
    // (Words and numbers are both text there. An emptied field is no cap.)
    value = target.value === '' ? 'off' : String(Number(target.value))
  } else if (target instanceof HTMLInputElement) {
    if (target.type === 'checkbox') value = field?.words ? field.words[target.checked ? 1 : 0] : target.checked
    else if (target.type === 'number') value = target.value === '' ? null : target.valueAsNumber
  } else if (key === 'subrenderWorkers' || key === 'optiscalerXefgMultiplier') {
    value = Number(target.value)
  } else if (target.value === '') {
    value = null
  }
  if (
    typeof value === 'number' &&
    (!Number.isFinite(value) || (field?.control === 'integer' && !Number.isSafeInteger(value)))
  ) {
    setNotice(`Enter a valid number for ${field?.label ?? key}.`, true)
    return
  }
  setLaunchOptionValue(key, value)
}

async function replaceSettings(command: 'apply_ps5_pro_preset' | 'apply_ps5_pro_rt_preset' | 'apply_console_preset' | 'reset_settings' | 'restore_settings_backup', target?: string, launchToo = false): Promise<boolean> {
  if (presetDisabled()) return false
  const dataDir = config.paths.dataDir
  const applying = command !== 'restore_settings_backup'
  const focusId = document.querySelector<HTMLButtonElement>('.share-settings button:focus')?.id
  presetBusy = true
  updateChrome()
  void flushSettingWrites()
  let done = false
  await queueSettingsWrite(async previousSaved => {
    if (!previousSaved) return
    const next = await invoke<Values | null>(command, command === 'reset_settings' ? { dataDir, launchToo } : target ? { dataDir, console: target } : { dataDir })
    if (!next) {
      // Everything was at its default already: what the last reset saved is still there to go back to.
      setNotice(launchBeforeReset ? 'All settings are at their defaults. Undo reset brings yours back.' : 'All settings reset')
      return
    }
    values = next
    done = true
    hasSettingsBackup = applying
    // The backup is another one now, or used up.
    launchBeforeReset = null
    setNotice(command === 'reset_settings' ? 'All settings are at their defaults. Undo reset brings yours back.' : command === 'apply_console_preset'
      ? (target === 'series-x'
        ? 'Series X Preset applied (previous settings backed up to settings-old.ini)'
        : 'Series S Preset applied (previous settings backed up to settings-old.ini)')
      : command === 'apply_ps5_pro_rt_preset'
        ? 'PS5 Pro RT Preset applied (previous settings backed up to settings-old.ini)'
      : applying
        ? 'PS5 Pro Preset applied (previous settings backed up to settings-old.ini)'
        : 'Previous settings.ini restored')
  })
  // The launcher's own switch goes with the file: PS5 Pro RT turns it on, the other presets off.
  const steady = values.steady_indirect_light === 'on'
  if (done && config.launch.steadyLight !== steady) {
    config.launch.steadyLight = steady
    await saveConfig().catch(() => undefined)
  }
  presetBusy = false
  if (done) settleFrameCounts()
  updateChrome()
  void refreshPadBindings()
  refreshSettingsViewPreservingFocus()
  if (focusId && document.activeElement === document.body) {
    el(focusId)?.focus({ preventScroll: true })
  }
  return done
}

function updateResetButtons(): void {
  const undo = el<HTMLButtonElement>('undo-reset-btn')
  if (undo) {
    undo.hidden = !launchBeforeReset
    undo.disabled = presetDisabled()
  }
  const all = el<HTMLButtonElement>('reset-all-btn')
  if (all) all.disabled = presetDisabled()
}

/** Every setting of the file, and the launch options that the tabs show, at their defaults. */
async function resetAllSettings(): Promise<void> {
  if (presetDisabled() || !(await askBeforeReset())) return
  const before = structuredClone(config.launch)
  const keys = [
    ...(Object.keys(settingsLayout) as SettingsTab[]).flatMap(tabKeys),
    'display',
    ...soundTabFields,
    ...advancedResetFields(),
  ]
  if (!(await replaceSettings('reset_settings', undefined, keys.some(launchOptionChanged) || readUiScale() !== UI_SCALE_DEFAULT))) return
  launchBeforeReset = before
  uiScaleBeforeReset = readUiScale()
  customResOpen = false
  customResDraftW = null
  customResDraftH = null
  customResError = ''
  for (const key of keys) resetLaunchOption(key)
  drawSettingsTabContent()
  await setUiScale(UI_SCALE_DEFAULT)
  await saveConfig('All settings reset').catch(() => undefined)
}

async function undoReset(): Promise<void> {
  const before = launchBeforeReset
  if (!before || !(await replaceSettings('restore_settings_backup'))) return
  config.launch = before
  drawSettingsTabContent()
  await setUiScale(uiScaleBeforeReset)
  await saveConfig('Previous settings restored').catch(() => undefined)
  settleFrameCounts()
}

type ImportedSettings = { config: Config; values: Values; launchCount: number; settingsCount: number; tequila: string }

async function loadPs5PresetValues(): Promise<void> {
  if (ps5PresetValues && ps5RtPresetValues) return
  try {
    ;[ps5PresetValues, ps5RtPresetValues] = await Promise.all([
      invoke<Values>('ps5_pro_preset_values'),
      invoke<Values>('ps5_pro_rt_preset_values'),
    ])
    updateQuickGraphics()
  } catch {
    ps5PresetValues = ps5RtPresetValues = null
  }
}

async function exportSettings(): Promise<void> {
  if (exportSettingsDisabled()) return
  const path = await save({
    title: 'Export settings',
    defaultPath: settingsExportName(new Date()),
    filters: [{ name: 'Tequila settings', extensions: ['json'] }],
  })
  if (!path) return
  await flushSettingWrites()
  await configQueue.catch(() => undefined)
  try {
    await invoke<void>('export_settings', { path, dataDir: config.paths.dataDir, launch: config.launch })
    setNotice(`Settings exported to ${path}`)
  } catch (error) {
    setNotice(error, true)
  }
}

async function importSettings(): Promise<void> {
  if (presetDisabled()) return
  const chosen = await open({
    title: 'Import settings',
    multiple: false,
    directory: false,
    filters: [{ name: 'Tequila settings', extensions: ['json'] }],
  })
  if (typeof chosen !== 'string') return
  const dataDir = config.paths.dataDir
  presetBusy = true
  updateChrome()
  void flushSettingWrites()
  await configQueue.catch(() => undefined)
  await queueSettingsWrite(async previousSaved => {
    if (!previousSaved) return
    const result = await invoke<ImportedSettings>('import_settings', { path: chosen, dataDir, config })
    config.launch = result.config.launch
    values = result.values
    hasSettingsBackup = true
    launchBeforeReset = null
    setNotice(`Imported ${result.settingsCount} graphics settings and ${result.launchCount} launch options. Your previous settings were backed up.`)
  })
  presetBusy = false
  settleFrameCounts()
  updateChrome()
  refreshSettingsViewPreservingFocus()
}

function applyBestPreset(unlock = false): void {
  const nvidia = isNvidiaGpu()
  if (nvidia) {
    if (unlock && !config.launch.optiscalerXefg && !isRtx50Gpu()) {
      config.launch.useMfgUnlocker = true
      void saveConfig('MFG-Unlocker: On').catch(() => undefined)
    }
    pendingSettingWrites.upscaler = 'dlss'
    pendingSettingWrites.upscaler_mode = 'quality'
    pendingSettingWrites.frame_generation = '2x'
    pendingSettingWrites.frame_generator = 'dlss'
    pendingSettingWrites.reflex = 'on'
    values.upscaler = 'dlss'
    values.upscaler_mode = 'quality'
    values.frame_generation = '2x'
    values.frame_generator = 'dlss'
    values.reflex = 'on'
    void flushSettingWrites('DLSS Quality + DLSS FG 2× + Reflex')
  } else {
    if (settingValue('upscaler') === 'anr' && settingValue('beer_rr') === 'on') {
      values.beer_rr = pendingSettingWrites.beer_rr = 'off'
    }
    pendingSettingWrites.upscaler = 'fsr'
    pendingSettingWrites.upscaler_mode = 'quality'
    pendingSettingWrites.frame_generation = '2x'
    pendingSettingWrites.frame_generator = 'fsr'
    values.upscaler = 'fsr'
    values.upscaler_mode = 'quality'
    values.frame_generation = '2x'
    values.frame_generator = 'fsr'
    void flushSettingWrites('FSR Quality + FSR FG 2×')
  }
  refreshSettingsViewPreservingFocus()
}

const advancedResetFields = (): string[] => [
  ...tabKeys('advanced'),
  ...[...definitions.values()].filter(d => d.advanced).map(d => d.key),
]

/** Whether `key` is a launch option: a setting of the file is not. */
function isLaunchOption(key: string): key is keyof LaunchOptions {
  const def = definitions.get(key)
  return !(def && !def.launchOnly) && key in boot.defaultLaunch
}

/** Whether `key` is a launch option that is not at its default. */
function launchOptionChanged(key: string): boolean {
  return isLaunchOption(key) && JSON.stringify(config.launch[key]) !== JSON.stringify(boot.defaultLaunch[key])
}

/** Puts a launch option back to its default. Whether `key` is one. */
function resetLaunchOption(key: string): boolean {
  if (!isLaunchOption(key)) return false
  Object.assign(config.launch, { [key]: boot.defaultLaunch[key] })
  return true
}

async function resetActiveSettingsTab(): Promise<void> {
  if (settingsTab === 'keybinds') {
    capturingBind = null
    savingCount++
    updateSyncPill()
    try {
      const payload = await invoke<BindingsPayload>('reset_bindings', {
        bindingsPath: config.paths.bindings,
        gameDir: config.paths.gameDir,
      })
      bindingsState = payload.bindings
      bindingsPath = payload.path
      bindingsExists = payload.exists
      bindingsError = undefined
      if (!config.paths.bindings && payload.path) {
        config.paths.bindings = payload.path
        await invoke<void>('save_config', { config })
      }
      drawSettingsTabContent()
      flashSaved('Keybinds reset')
    } catch (error) {
      setNotice(error, true)
    } finally {
      savingCount = Math.max(0, savingCount - 1)
      updateSyncPill()
    }
    return
  }

  const resetKeys = (keys: string[]) => {
    let launchChanged = false
    for (const key of keys) {
      const def = definitions.get(key)
      if (def && !def.launchOnly) {
        delete values[key]
        pendingSettingWrites[key] = 'default'
      } else if (resetLaunchOption(key)) {
        launchChanged = true
      }
    }
    return launchChanged
  }

  let launchChanged = false
  let tabLabel = ''
  if (settingsTab === 'graphics') {
    tabLabel = 'Display'
    customResOpen = false
    customResDraftW = null
    customResDraftH = null
    customResError = ''
    launchChanged = resetKeys([...tabKeys('graphics'), 'display'])
  } else if (settingsTab === 'hdrfx') {
    tabLabel = 'HDR & FX'
    launchChanged = resetKeys(tabKeys('hdrfx'))
  } else if (settingsTab === 'world') {
    tabLabel = 'World'
    launchChanged = resetKeys(tabKeys('world'))
  } else if (settingsTab === 'interface') {
    tabLabel = 'Interface'
    launchChanged = resetKeys(tabKeys('interface'))
  } else if (settingsTab === 'upscaling') {
    tabLabel = 'Upscaling'
    launchChanged = resetKeys(tabKeys('upscaling'))
  } else if (settingsTab === 'framegen') {
    tabLabel = 'Frame generation'
    launchChanged = resetKeys(tabKeys('framegen'))
  } else if (settingsTab === 'raytracing') {
    tabLabel = 'Ray Tracing'
    launchChanged = resetKeys(tabKeys('raytracing'))
  } else if (settingsTab === 'sound') {
    tabLabel = 'Sound'
    resetKeys(soundTabFields)
    keepAudioDeviceName('default')
  } else if (settingsTab === 'advanced') {
    tabLabel = 'Advanced'
    launchChanged = resetKeys(advancedResetFields())
  }

  drawSettingsTabContent()
  if (launchChanged) await saveConfig(`${tabLabel} reset`)
  await flushSettingWrites(`${tabLabel} reset`)
  settleFrameCounts()
}

/* ============================================================================
 * PC Setup
 * ============================================================================ */

let setupChecks: SetupCheck[] = []
let setupLoading = false
let setupPending = false
let setupRefreshTimer = 0

function scheduleSetupRefresh(): void {
  window.clearTimeout(setupRefreshTimer)
  setupRefreshTimer = window.setTimeout(() => {
    void refreshSetup()
  }, 400)
}
let setupBusy: string | null = null
let setupResults: Record<string, string> = {}
let saveSources: SaveSource[] | null = null
let nativeState: NativeState | undefined
let nativeResult = ''
let nativeAsked = false
let savesExtra: string | null = null
let vkPreview: VkProfilePreview | null = null
let vkCustomDir: string | null = null
let vkOptions: VkImportOptions = {
  saves: true,
  settings: true,
  bindings: true,
  launcherOptions: true,
}
let vkOptionsInit = false
let vkImporting = false
let vkReport: VkImportReport | null = null
let vkError: string | null = null
// Previous-install imports from Ememas07/tequila b42fc01 and dc78ab6 (GPL-3.0-or-later).
let tequilaPreview: TequilaInstallPreview | null = null
let tequilaCustomDir: string | null = null
let tequilaOptions: TequilaImportOptions = {
  saves: true,
  mods: true,
  settings: true,
  bindings: true,
  launcherOptions: true,
  shaders: true,
}
let tequilaScan = 0
let tequilaImporting = false
let tequilaReport: TequilaImportReport | null = null
let tequilaError: string | null = null

async function refreshTequilaPreview(): Promise<void> {
  const scan = ++tequilaScan
  try {
    const preview = await invoke<TequilaInstallPreview>('inspect_tequila_install', {
      dataDir: config.paths.dataDir,
      cacheDir: config.paths.cacheDir || null,
      customDir: tequilaCustomDir,
    })
    if (scan !== tequilaScan) return
    if (tequilaPreview?.sourceDir !== preview.sourceDir) {
      tequilaOptions = {
        saves: !preview.sameDataDir && preview.saveFiles > 0,
        mods: !preview.sameInstallDir && preview.modFiles > 0,
        settings: !preview.sameDataDir && preview.settingsFiles > 0,
        bindings: !preview.sameDataDir && preview.hasBindingsIni,
        launcherOptions: !preview.sameDataDir && preview.hasLauncherConfig,
        shaders: preview.hasCompatibleShaders,
      }
    }
    tequilaPreview = preview
  } catch (error) {
    if (scan !== tequilaScan) return
    tequilaPreview = null
    tequilaError = String(error)
  }
}

async function refreshVkPreview(): Promise<void> {
  try {
    const preview = await invoke<VkProfilePreview>('inspect_vk_profile', {
      dataDir: config.paths.dataDir,
      customDir: vkCustomDir,
    })
    vkPreview = preview
    if (!vkOptionsInit || vkCustomDir !== null) {
      vkOptions = {
        saves: preview.saveFiles > 0,
        settings: preview.hasSettingsIni,
        bindings: preview.hasBindingsIni,
        launcherOptions: preview.hasLauncherConfig,
      }
      vkOptionsInit = true
    }
  } catch (error) {
    vkError = String(error)
  }
}

/** Mirrors `pcsetup::recommended_preset_for_ex` (Rust): console and texture detail by VRAM, resolution, upscaler, and upscaler mode. */
function recommendedPreset(): { console: string; texture: string } | null {
  return recommendedPresetFor(
    hardware?.vramBytes ?? 0,
    config.launch.resolution,
    settingValue('upscaler'),
    settingValue('upscaler_mode'),
  )
}

async function refreshSetup(): Promise<void> {
  if (setupLoading) {
    setupPending = true
    return
  }
  setupLoading = true
  // (The settings it recommends go by the card.)
  void detectHardware()
  if (tab === 'Setup') renderPane()
  try {
    const [checks, saves, native] = await Promise.all([
      invoke<SetupCheck[]>('pc_checks', {
        config,
        console: config.launch.console,
        texture: settingValue('texture_detail'),
        upscaler: settingValue('upscaler'),
        upscalerMode: settingValue('upscaler_mode'),
      }),
      config.paths.dataDir
        ? invoke<SaveSource[]>('find_saves', { dataDir: config.paths.dataDir, extra: savesExtra })
        : Promise.resolve([] as SaveSource[]),
      invoke<NativeState>('native_state', { config }).catch(() => undefined),
      refreshTequilaPreview(),
      refreshVkPreview(),
    ])
    setupChecks = checks
    saveSources = saves
    nativeState = native
  } catch (error) {
    setNotice(error, true)
  } finally {
    setupLoading = false
    if (setupPending) {
      setupPending = false
      void refreshSetup()
      return
    }
    if (tab === 'Setup') renderPane()
    if(tab==='Home'&&el('home-checks'))el('home-checks')!.innerHTML=homeChecks()
    updateSetupBadge()
    refreshOverview()
  }
}

function updateSetupBadge(): void {
  const badge = el('nav-badge-setup')
  if (!badge) return
  const problems = setupChecks.filter(c => c.status === 'bad' || c.status === 'warn').length
  badge.hidden = problems === 0
  badge.textContent = String(problems)
}

async function applySetupFix(id: string): Promise<boolean> {
  setupBusy = id
  if (tab === 'Setup') renderPane()
  try {
    if (id === 'preset') {
      const preset = recommendedPreset()
      if (preset) {
        if (config.launch.console !== preset.console) {
          config.launch.console = preset.console
          await saveConfig('Console: Series S')
        }
        if (preset.texture !== 'default' && settingValue('texture_detail') !== preset.texture) {
          saveTitleSetting('texture_detail', preset.texture, 'Texture Detail')
          await flushSettingWrites('Recommended settings')
        }
      }
      setupResults[id] = 'Recommended settings applied.'
    } else if (id === 'gpu') {
      await invoke<void>('open_link', { name: 'larpcity-releases' })
    } else if (id === 'driver') {
      await invoke<void>('open_link', { name: 'nvidia-driver' })
    } else {
      setupResults[id] = await invoke<string>('pc_fix', { config, id })
    }
    return true
  } catch (error) {
    setupResults[id] = String(error)
    return false
  } finally {
    setupBusy = null
  }
}

async function applyAllSetupFixes(): Promise<void> {
  const fixable = setupChecks.filter(isOwnFix)
  for (const check of fixable) await applySetupFix(check.id)
  await refreshSetup()
  const reboot = fixable.some(c => c.reboot)
  setNotice(reboot ? 'Recommended fixes applied. Restart Windows so the pagefile / GPU scheduling changes take effect.' : 'Recommended fixes applied.')
}

function renderSetupRow(check: SetupCheck): string {
  const dot = check.status === 'ok' ? 'ok' : check.status === 'info' ? 'hollow' : 'warn'
  const label = check.status === 'ok' ? 'OK' : check.status === 'bad' ? 'Fix needed' : check.status === 'warn' ? 'Recommended' : 'Info'
  const busy = setupBusy === check.id
  const result = setupResults[check.id]
  const flags = [check.admin ? 'asks for admin' : '', check.reboot ? 'needs a restart' : ''].filter(Boolean).join(' · ')
  return `
    <article class="runtime-row setup-row" data-status="${esc(check.status)}">
      <div class="runtime-info">
        <div class="runtime-title-line">
          <span class="dot ${dot}"></span>
          <h2 class="runtime-title">${esc(check.title)}</h2>
          <span class="runtime-tag setup-tag-${esc(check.status)}">${label}</span>
        </div>
        <p class="runtime-detail">${esc(check.detail)}</p>
        ${check.folder ? `<p class="runtime-detail">${esc(`The game's files are in ${check.folder}`)}</p>` : ''}
        ${result ? `<p class="runtime-files-note">${esc(result)}</p>` : ''}
      </div>
      <div class="runtime-actions">
        ${
          check.id === 'gamefiles' && check.fix
            ? `${check.folder ? `<button type="button" class="btn sm primary" data-action="game-folder-near" data-folder="${esc(check.folder)}"><span>Use this folder</span></button>` : ''}
              <button type="button" class="btn sm ${check.folder ? '' : 'primary'}" data-pick="gameDir">${icons.folder}<span>${esc(check.fix)}</span></button>`
            : check.fix
            ? `<button type="button" class="btn sm ${check.status === 'bad' ? 'primary' : ''}" data-action="setup-fix" data-fix="${esc(check.id)}"${busy || setupBusy ? ' disabled' : ''} title="${esc(flags)}">
                ${busy ? icons.refresh : icons.check}<span>${esc(busy ? 'Applying…' : check.fix)}</span>
              </button>`
            : ''
        }
        ${flags && check.fix ? `<span class="setup-flags">${esc(flags)}</span>` : ''}
      </div>
    </article>`
}

/** What the native version made from the game's files, how large it is, and a way to delete it. */
function renderNative(): string {
  const n = nativeState
  if (!n) return ''
  const status = n.running ? 'Game running' : n.made && !n.missing.length ? 'Ready' : 'Not made yet'
  const dot = n.running || (n.made && !n.missing.length) ? 'ok' : 'hollow'
  const nothing = !n.madeBytes && !n.pipelineBytes
  const busy = setupBusy !== null || n.running || !!process?.active
  const actions = nativeAsked
    ? `<button type="button" class="btn sm" data-action="native-keep">Cancel</button>
       <button type="button" class="btn sm primary" data-action="native-clean"${busy ? ' disabled' : ''}><span>Delete</span></button>`
    : `<button type="button" class="btn sm" data-action="native-ask"${busy || nothing ? ' disabled' : ''}><span>Delete made files</span></button>`
  return `
    <section class="runtimes-header-bar">
      <div class="runtimes-summary">
        <div class="runtimes-summary-top">
          <span class="card-title">Native version</span>
          <span class="readiness-pill"><span class="dot ${dot}"></span><span>${status}</span></span>
        </div>
        <div class="runtimes-dir"><span class="runtimes-dir-text">${esc(n.folder)}</span></div>
      </div>
      <div class="runtimes-top-actions">${actions}</div>
    </section>
    <section class="card" aria-label="Native version">
      <article class="runtime-row">
        <div class="runtime-info">
          <p class="runtime-detail">Made from your game: ${formatBytes(n.madeBytes)} · Pipelines: ${formatBytes(n.pipelineBytes)}${n.freeBytes == null ? '' : ` · Free: ${formatBytes(n.freeBytes)}`}</p>
          <p class="runtime-detail">${nativeAsked ? 'The next native start makes them again, which can take half an hour or more.' : 'Every native start uses these files. Saves and settings are not among them.'}</p>
          ${nativeResult ? `<p class="runtime-files-note">${esc(nativeResult)}</p>` : ''}
        </div>
      </article>
    </section>`
}

function renderSaves(): string {
  if (!config.paths.dataDir) return ''
  const list = saveSources ?? []
  const rows = list.length
    ? list
        .map(src => {
          const when = src.newest ? new Date(src.newest * 1000).toLocaleString() : 'unknown date'
          return `
            <article class="runtime-row">
              <div class="runtime-info">
                <div class="runtime-title-line">
                  <span class="dot ok"></span>
                  <h2 class="runtime-title">${esc(src.label)}</h2>
                  <span class="runtime-tag">${src.slots} save${src.slots === 1 ? '' : 's'}</span>
                </div>
                <p class="runtime-detail">${esc(src.dataDir)} · newest ${esc(when)}</p>
                ${setupResults['saves:' + src.dataDir] ? `<p class="runtime-files-note">${esc(setupResults['saves:' + src.dataDir])}</p>` : ''}
              </div>
              <div class="runtime-actions">
                <button type="button" class="btn sm primary" data-action="saves-import" data-source="${esc(src.dataDir)}"${setupBusy ? ' disabled' : ''}>
                  ${icons.download}<span>Import saves</span>
                </button>
              </div>
            </article>`
        })
        .join('')
    : `<div class="empty-state">${saveSources === null ? 'Looking for LarpCity saves…' : 'No LarpCity saves found automatically. Pick the LarpCity folder (the one with larp.exe or its data folder).'}</div>`
  return `
    <section class="runtimes-header-bar">
      <div class="runtimes-summary">
        <div class="runtimes-summary-top">
          <span class="card-title">Coming from LarpCity?</span>
        </div>
        <div class="runtimes-dir"><span class="runtimes-dir-text">Bring your story saves over. Your current TEQUILA saves are backed up first, never deleted.</span></div>
      </div>
      <div class="runtimes-top-actions">
        <button type="button" class="btn sm" data-action="saves-browse">${icons.folder}<span>Pick folder</span></button>
      </div>
    </section>
    <section class="card" aria-label="LarpCity saves">${rows}</section>`
}

function renderTequilaMigration(): string {
  const p = tequilaPreview
  const hasAny = Boolean(p?.found)
  const savesAvail = Boolean(p && !p.sameDataDir && p.saveFiles > 0)
  const modsAvail = Boolean(p && !p.sameInstallDir && p.modFiles > 0)
  const settingsAvail = Boolean(p && !p.sameDataDir && p.settingsFiles > 0)
  const bindingsAvail = Boolean(p && !p.sameDataDir && p.hasBindingsIni)
  const configAvail = Boolean(p && !p.sameDataDir && p.hasLauncherConfig)
  const shadersAvail = Boolean(p && p.hasCompatibleShaders)

  const canImport =
    hasAny &&
    !tequilaImporting &&
    !setupBusy &&
    ((tequilaOptions.saves && savesAvail) ||
      (tequilaOptions.mods && modsAvail) ||
      (tequilaOptions.settings && settingsAvail) ||
      (tequilaOptions.bindings && bindingsAvail) ||
      (tequilaOptions.launcherOptions && configAvail) ||
      (tequilaOptions.shaders && shadersAvail))

  const savesMeta = !p
    ? 'Scanning…'
    : savesAvail
      ? `${p.saveSlots > 0 ? `${p.saveSlots} story slot${p.saveSlots === 1 ? '' : 's'} · ` : ''}${p.saveFiles} file${p.saveFiles === 1 ? '' : 's'} (${formatBytes(p.saveBytes)})`
      : p.sameDataDir
        ? 'Same profile folder'
        : 'No save files detected'
  const modsMeta = !p
    ? 'Scanning…'
    : modsAvail
      ? `${p.modFiles} file${p.modFiles === 1 ? '' : 's'} (${formatBytes(p.modBytes)}) · mods, native/mods & VISE proxies`
      : p.sameInstallDir
        ? 'Same install folder'
        : 'No mods or VISE plugins detected'
  const settingsMeta = !p
    ? 'Scanning…'
    : settingsAvail
      ? `${p.settingsFiles} settings file${p.settingsFiles === 1 ? '' : 's'} (.ini / .json)`
      : p.sameDataDir
        ? 'Same profile folder'
        : 'No settings files detected'
  const bindingsMeta = !p
    ? 'Scanning…'
    : bindingsAvail
      ? 'bindings.ini detected'
      : p.sameDataDir
        ? 'Same profile folder'
        : 'No custom bindings.ini detected'
  const launchMeta = !p
    ? 'Scanning…'
    : configAvail
      ? `${p.detectedOptionsSummary || 'launcher-config.json detected'} · keeps core binaries & theme`
      : p.sameDataDir
        ? 'Same profile folder'
        : 'No launcher-config.json detected'
  const shadersMeta = !p
    ? 'Scanning…'
    : shadersAvail
      ? `${p.shaderSummary} (${p.shaderFiles} files)`
      : 'No compatible compiled shaders detected'

  const statusPill = !p
    ? `<span class="readiness-pill"><span class="dot hollow"></span><span>Scanning…</span></span>`
    : p.sameDataDir && p.sameInstallDir && !shadersAvail
      ? `<span class="readiness-pill"><span class="dot warn"></span><span>Same installation</span></span>`
      : p.found
        ? `<span class="readiness-pill"><span class="dot ok"></span><span>${p.autoDetected ? 'TEQUILA detected' : 'Folder ready'}</span></span>`
        : `<span class="readiness-pill"><span class="dot hollow"></span><span>Pick previous folder</span></span>`

  const sourceLine = p?.sourceDir
    ? esc(p.sourceDir)
    : 'Pick your previous TEQUILA install folder (or %APPDATA%\\app.tequila.launcher) to import.'

  const bodyHtml = !p
    ? `<div class="empty-state">Looking for a previous TEQUILA profile…</div>`
    : p.sameDataDir && p.sameInstallDir && !shadersAvail
      ? `<div class="empty-state">The selected folder is already this TEQUILA installation. Pick your older TEQUILA folder instead.</div>`
      : !p.found
        ? `<div class="empty-state">No previous TEQUILA data found at <code>${esc(p.sourceDir || 'default profile')}</code>. Use <strong>Pick TEQUILA folder</strong> to select your older TEQUILA folder manually.</div>`
        : `
          <div class="vk-opt-grid">
            <label class="vk-opt-tile${savesAvail ? '' : ' is-disabled'}${tequilaOptions.saves && savesAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="saves"${tequilaOptions.saves && savesAvail ? ' checked' : ''}${savesAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Game Saves</span>
                <span class="vk-opt-meta">${esc(savesMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${modsAvail ? '' : ' is-disabled'}${tequilaOptions.mods && modsAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="mods"${tequilaOptions.mods && modsAvail ? ' checked' : ''}${modsAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Mods &amp; VISE Plugins</span>
                <span class="vk-opt-meta">${esc(modsMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${settingsAvail ? '' : ' is-disabled'}${tequilaOptions.settings && settingsAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="settings"${tequilaOptions.settings && settingsAvail ? ' checked' : ''}${settingsAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Graphics &amp; Game Settings</span>
                <span class="vk-opt-meta">${esc(settingsMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${bindingsAvail ? '' : ' is-disabled'}${tequilaOptions.bindings && bindingsAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="bindings"${tequilaOptions.bindings && bindingsAvail ? ' checked' : ''}${bindingsAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Controls / Keybinds</span>
                <span class="vk-opt-meta">${esc(bindingsMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${configAvail ? '' : ' is-disabled'}${tequilaOptions.launcherOptions && configAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="launcherOptions"${tequilaOptions.launcherOptions && configAvail ? ' checked' : ''}${configAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Game Paths &amp; Launch Options</span>
                <span class="vk-opt-meta">${esc(launchMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${shadersAvail ? '' : ' is-disabled'}${tequilaOptions.shaders && shadersAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-tequila-opt="shaders"${tequilaOptions.shaders && shadersAvail ? ' checked' : ''}${shadersAvail && !tequilaImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Compatible Compiled Shaders</span>
                <span class="vk-opt-meta">${esc(shadersMeta)}</span>
              </span>
            </label>
          </div>
          <div class="vk-migrate-footer">
            <div class="vk-safety-pill">
              <span class="dot ok"></span>
              <span>Copy-only · Previous TEQUILA files are never modified · Automatic backup created before writing</span>
            </div>
            <button type="button" class="btn primary" data-action="tequila-import"${canImport ? '' : ' disabled'}>
              ${tequilaImporting ? icons.refresh : icons.download}
              <span>${tequilaImporting ? 'Importing…' : 'Import Selected from TEQUILA'}</span>
            </button>
          </div>`

  const feedbackHtml = tequilaError
    ? `<div class="vk-report-banner is-error"><strong>Import failed:</strong> ${esc(tequilaError)}</div>`
    : tequilaReport
      ? `<div class="vk-report-banner is-ok">
          <strong>Imported ${tequilaReport.filesCopied} file${tequilaReport.filesCopied === 1 ? '' : 's'} from previous TEQUILA</strong>
          <span>${esc(tequilaReport.importedSections.join(' · '))}</span>
          <small>Backup saved to: <code>${esc(tequilaReport.backupPath)}</code></small>
        </div>`
      : ''

  return `
    <section class="runtimes-header-bar" id="tequila-migrate-section">
      <div class="runtimes-summary">
        <div class="runtimes-summary-top">
          <span class="card-title">Import from Previous TEQUILA</span>
          ${statusPill}
        </div>
        <div class="runtimes-dir"><span class="runtimes-dir-text">${sourceLine}</span></div>
      </div>
      <div class="runtimes-top-actions">
        <button type="button" class="btn sm" data-action="tequila-rescan"${tequilaImporting ? ' disabled' : ''}>${icons.refresh}<span>Rescan</span></button>
        <button type="button" class="btn sm" data-action="tequila-browse"${tequilaImporting ? ' disabled' : ''}>${icons.folder}<span>Pick TEQUILA folder</span></button>
      </div>
    </section>
    <section class="card vk-migrate-card" aria-label="Import from Previous TEQUILA">
      ${bodyHtml}
      ${feedbackHtml}
    </section>`
}

function renderVkMigration(): string {
  const p = vkPreview
  const hasAny = Boolean(p?.found)
  const savesAvail = Boolean(p && p.saveFiles > 0)
  const settingsAvail = Boolean(p?.hasSettingsIni)
  const bindingsAvail = Boolean(p?.hasBindingsIni)
  const configAvail = Boolean(p?.hasLauncherConfig)

  const canImport =
    hasAny &&
    !vkImporting &&
    !setupBusy &&
    ((vkOptions.saves && savesAvail) ||
      (vkOptions.settings && settingsAvail) ||
      (vkOptions.bindings && bindingsAvail) ||
      (vkOptions.launcherOptions && configAvail))

  const savesMeta = !p
    ? 'Scanning…'
    : savesAvail
      ? `${p.saveSlots > 0 ? `${p.saveSlots} story slot${p.saveSlots === 1 ? '' : 's'} · ` : ''}${p.saveFiles} file${p.saveFiles === 1 ? '' : 's'} (${formatBytes(p.saveBytes)})`
      : 'No save files detected'
  const settingsMeta = !p
    ? 'Scanning…'
    : settingsAvail
      ? 'settings.ini detected (graphics & engine overrides)'
      : 'No settings.ini detected'
  const bindingsMeta = !p
    ? 'Scanning…'
    : bindingsAvail
      ? `bindings.ini detected`
      : 'No custom bindings.ini detected'
  const launchMeta = !p
    ? 'Scanning…'
    : configAvail
      ? `${p.detectedOptionsSummary || 'launcher-config.json detected'} · keeps tequila.exe & launcher theme`
      : 'No launcher-config.json detected'

  const statusPill = !p
    ? `<span class="readiness-pill"><span class="dot hollow"></span><span>Scanning…</span></span>`
    : p.sameAsCurrent
      ? `<span class="readiness-pill"><span class="dot warn"></span><span>Same as TEQUILA profile</span></span>`
      : p.found
        ? `<span class="readiness-pill"><span class="dot ok"></span><span>${p.autoDetected ? 'VK detected' : 'Folder ready'}</span></span>`
        : `<span class="readiness-pill"><span class="dot hollow"></span><span>Not found automatically</span></span>`

  const sourceLine = p?.sourceDir
    ? esc(p.sourceDir)
    : 'Pick your VK profile folder to import.'

  const bodyHtml = !p
    ? `<div class="empty-state">Looking for an existing VK profile…</div>`
    : p.sameAsCurrent
      ? `<div class="empty-state">The selected folder is already TEQUILA's own profile folder. Pick your VK folder instead.</div>`
      : !p.found
        ? `<div class="empty-state">No VK profile found${p.sourceDir ? ` at <code>${esc(p.sourceDir)}</code>` : ''}. Use <strong>Pick VK folder</strong> to select it manually.</div>`
        : `
          <div class="vk-opt-grid">
            <label class="vk-opt-tile${savesAvail ? '' : ' is-disabled'}${vkOptions.saves && savesAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-vk-opt="saves"${vkOptions.saves && savesAvail ? ' checked' : ''}${savesAvail && !vkImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Game Saves</span>
                <span class="vk-opt-meta">${esc(savesMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${settingsAvail ? '' : ' is-disabled'}${vkOptions.settings && settingsAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-vk-opt="settings"${vkOptions.settings && settingsAvail ? ' checked' : ''}${settingsAvail && !vkImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Graphics &amp; Game Settings</span>
                <span class="vk-opt-meta">${esc(settingsMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${bindingsAvail ? '' : ' is-disabled'}${vkOptions.bindings && bindingsAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-vk-opt="bindings"${vkOptions.bindings && bindingsAvail ? ' checked' : ''}${bindingsAvail && !vkImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Controls / Keybinds</span>
                <span class="vk-opt-meta">${esc(bindingsMeta)}</span>
              </span>
            </label>
            <label class="vk-opt-tile${configAvail ? '' : ' is-disabled'}${vkOptions.launcherOptions && configAvail ? ' is-checked' : ''}">
              <input type="checkbox" data-vk-opt="launcherOptions"${vkOptions.launcherOptions && configAvail ? ' checked' : ''}${configAvail && !vkImporting ? '' : ' disabled'}>
              <span class="vk-opt-copy">
                <span class="vk-opt-title">Game Paths &amp; Launch Options</span>
                <span class="vk-opt-meta">${esc(launchMeta)}</span>
              </span>
            </label>
          </div>
          <div class="vk-migrate-footer">
            <div class="vk-safety-pill">
              <span class="dot ok"></span>
              <span>Copy-only · VK files are never modified · Automatic backup created before writing</span>
            </div>
            <button type="button" class="btn primary" data-action="vk-import"${canImport ? '' : ' disabled'}>
              ${vkImporting ? icons.refresh : icons.download}
              <span>${vkImporting ? 'Importing…' : 'Import Selected from VK'}</span>
            </button>
          </div>`

  const feedbackHtml = vkError
    ? `<div class="vk-report-banner is-error"><strong>Import failed:</strong> ${esc(vkError)}</div>`
    : vkReport
      ? `<div class="vk-report-banner is-ok">
          <strong>Imported ${vkReport.filesCopied} file${vkReport.filesCopied === 1 ? '' : 's'} from VK</strong>
          <span>${esc(vkReport.importedSections.join(' · '))}</span>
          <small>TEQUILA backup saved to: <code>${esc(vkReport.backupPath)}</code></small>
        </div>`
      : ''

  return `
    <section class="runtimes-header-bar" id="vk-migrate-section">
      <div class="runtimes-summary">
        <div class="runtimes-summary-top">
          <span class="card-title">Migrate from VK</span>
          ${statusPill}
        </div>
        <div class="runtimes-dir"><span class="runtimes-dir-text">${sourceLine}</span></div>
      </div>
      <div class="runtimes-top-actions">
        <button type="button" class="btn sm" data-action="vk-rescan"${vkImporting ? ' disabled' : ''}>${icons.refresh}<span>Rescan</span></button>
        <button type="button" class="btn sm" data-action="vk-browse"${vkImporting ? ' disabled' : ''}>${icons.folder}<span>Pick VK folder</span></button>
      </div>
    </section>
    <section class="card vk-migrate-card" aria-label="Migrate from VK">
      ${bodyHtml}
      ${feedbackHtml}
    </section>`
}

function renderSetup(): string {
  const problems = setupChecks.filter(c => c.status === 'bad' || c.status === 'warn')
  const fixable = setupChecks.filter(isOwnFix)
  const needsAdmin = fixable.some(c => c.admin)
  const list = setupChecks.length
    ? setupChecks.map(renderSetupRow).join('')
    : `<div class="empty-state">${setupLoading ? 'Checking your PC…' : 'Press Recheck to check your PC.'}</div>`
  return `
    <div class="runtimes-stack">
      <section class="runtimes-header-bar">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">PC Setup</span>
            <span class="readiness-pill">
              <span class="dot ${problems.length ? 'warn' : setupChecks.length ? 'ok' : 'hollow'}"></span>
              <span>${setupLoading ? 'Checking…' : problems.length ? `${problems.length} to look at` : setupChecks.length ? 'All good' : 'Not checked'}</span>
            </span>
          </div>
          <div class="runtimes-dir"><span class="runtimes-dir-text">${needsAdmin ? 'Some fixes ask for administrator approval once. ' : ''}Nothing changes until you press a button.</span></div>
        </div>
        <div class="runtimes-top-actions">
          <button type="button" class="btn sm" data-action="setup-recheck"${setupLoading ? ' disabled' : ''}>${icons.refresh}<span>Recheck</span></button>
          <button type="button" class="btn primary" data-action="setup-apply-all"${!fixable.length || setupBusy || setupLoading ? ' disabled' : ''}>
            ${icons.check}<span>${fixable.length ? `Apply all recommended (${fixable.length})` : 'Nothing to fix'}</span>
          </button>
        </div>
      </section>
      ${renderWaterSparkleCallout()}
      <section class="card" aria-label="PC checks">${list}</section>
      ${renderNative()}
      ${renderTequilaMigration()}
      ${renderVkMigration()}
      ${renderSaves()}
    </div>`
}

function selectTab(next: Tab, focus = false): void {
  if (tab !== next) {
    tab = next
    if(next==='Play')trophyRequested=false
    if (notice && !notice.error && !isTransientNotice()) setNotice()
    renderPane()
    if (GLASS) animatePane()
    renderDevModeTip()
    renderSmtTip()
    const canvas = el('canvas')
    if (canvas && tab !== 'Settings') canvas.scrollTop = 0
    if (tab === 'Settings' || tab === 'Play') void refreshSettings()
    // (Both read much from the disk. During play what is known already has to do.)
    if (tab === 'Runtimes' && !runtimeBusy) {
      if (runtimesChecked) whenIdle('runtimes', () => void refreshRuntimes())
      else void refreshRuntimes()
    }
    if (tab === 'Setup') {
      if (setupChecks.length) whenIdle('setup', () => void refreshSetup())
      else void refreshSetup()
    }
    if (tab === 'Mods') modsPage.opened()
    if (tab === 'Play' && config.paths.larpExe) void modsPage.refresh()
    if (tab === 'Marketplace') marketPage.opened()
    else marketPage.left()
    if (tab === 'Trophies') trophiesPage.opened()
  }
  if (focus) el('tab-' + next)?.focus()
}

/* ============================================================================
 * Named Actions
 * ============================================================================ */

async function runAction(name: string, triggerBtn?: HTMLButtonElement): Promise<void> {
  if (await modsPage.action(name)) return
  if (await trophiesPage.action(name)) return
  switch (name) {
    case 'dismiss-notice':
      setNotice()
      break
    case 'open-developer-settings':
      try {
        await invoke('open_developer_settings')
      } catch (error) {
        setNotice(error, true)
      }
      break
    case 'dismiss-devmode-tip':
      dismissDevModeTip()
      break
    case 'dismiss-smt-tip':
      dismissSmtTip()
      break
    case 'fg-use-dlss':
      saveTitleSetting('frame_generator', 'dlss')
      refreshSettingsViewPreservingFocus()
      break
    case 'fg-use-fsr':
      chooseFgMode('normal')
      chooseFgMaker('fsr')
      break
    case 'fg-game-off':
      saveTitleSetting('frame_generation', 'default')
      refreshSettingsViewPreservingFocus()
      break
    case 'int8-off':
      setLaunchOptionValue('dlssInt8', 'off')
      break
    case 'dismiss-upscaling-callout':
      dismissUpscalingCallout()
      break
    case 'open-version-rollback':
      openVersionRollback()
      break
    case 'clear-shaders-ask':
      askClearShaders()
      break
    case 'clear-shaders':
      await clearShaders()
      break
    case 'prebuild-fast-stream-ask':
      await askPrebuildFastStream()
      break
    case 'clear-fast-stream-ask':
      askClearFastStream()
      break
    case 'clear-fast-stream':
      await clearFastStream()
      break
    case 'notice-open-setup':
      selectTab('Setup')
      break
    case 'game-folder-pick':
      await pickPath('gameDir')
      break
    case 'game-folder-near': {
      const near = triggerBtn?.dataset.folder || gameFolderNear
      if (near) await changePath('gameDir', near)
      break
    }
    case 'notice-open-graphics':
      settingsTab = 'graphics'
      selectTab('Settings')
      break
    case 'hero-play':
    case 'topbar-launch':
      if (process?.active) await stopProcess()
      else await launchProcess('play')
      break
    case 'stop-process':
      await stopProcess()
      break
    case 'native-play-now':
      nativeActionSent = 'play'
      updateNativePrepDrawer()
      try {
        await invoke('native_progress_action', { action: 'play' })
      } catch (error) {
        nativeActionSent = null
        updateNativePrepDrawer()
        setNotice(error, true)
      }
      break
    case 'native-cancel':
      nativeActionSent = 'quit'
      updateNativePrepDrawer()
      try {
        await invoke('native_progress_action', { action: 'quit' })
      } catch {
        await stopProcess()
      }
      break
    case 'rail-status':
      if (process?.active || process?.failed) selectTab('Console')
      else selectTab('Play')
      break
    case 'open-palette':
      setPaletteOpen(!paletteOpen)
      break
    case 'close-palette':
      setPaletteOpen(false)
      break
    case 'win-min':
      await getCurrentWindow().minimize()
      break
    case 'win-max':
      await getCurrentWindow().toggleMaximize()
      await syncWindowMaxState()
      break
    case 'win-close':
      await getCurrentWindow().close()
      break
    case 'palette-reset': {
      const activePreset = detectActivePreset(config.theme)
      const custom = hasCustomTokenOverrides(config.theme)
      config.theme = custom ? buildThemeForPreset(activePreset) : buildThemeForPreset('sunset')
      applyThemeToDocument(config.theme)
      drawPaletteDrawer()
      updatePaletteTrigger()
      await saveConfig()
      break
    }
    case 'palette-copy': {
      const css = formatCssTokensSnippet(config.theme)
      await navigator.clipboard.writeText(css)
      if (triggerBtn) {
        const prev = triggerBtn.innerHTML
        triggerBtn.innerHTML = `${icons.check}<span>Copied</span>`
        window.clearTimeout(copyFeedbackTimer)
        copyFeedbackTimer = window.setTimeout(() => {
          triggerBtn.innerHTML = prev
        }, 1600)
      }
      break
    }
    case 'clear-search': {
      search = ''
      const inp = el<HTMLInputElement>('setting-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      drawSettingsTabContent()
      break
    }
    case 'apply-best-preset':
      applyBestPreset()
      break
    case 'water-sparkles-on':
      setLaunchOptionValue('waterSparkles', true)
      if (tab === 'Setup') renderPane()
      break
    case 'apply-ps5-pro-preset':
    case 'apply-ps5-pro-rt-preset':
      await replaceSettings(name === 'apply-ps5-pro-preset' ? 'apply_ps5_pro_preset' : 'apply_ps5_pro_rt_preset')
      // Both run as Series X (its texture pool), as in VK and LMB.
      if (config.launch.console !== 'series-x') {
        config.launch.console = 'series-x'
        void saveConfig('Console: Series X').catch(() => undefined)
        refreshSettingsViewPreservingFocus()
      }
      break
    case 'restore-settings-backup':
      if (launchBeforeReset) await undoReset()
      else await replaceSettings('restore_settings_backup')
      break
    case 'export-settings':
      await exportSettings()
      break
    case 'import-settings':
      await importSettings()
      break
    case 'install-optiscaler-xefg': {
      const opti = optiscalerXefgStackState()
      const toInstall = opti.missingIds.length ? opti.missingIds : optiscalerRuntimes()
      await installRuntimeIds(toInstall)
      break
    }
    case 'install-dlss-fg': {
      if (config.launch.optiscalerXefg) {
        const opti = optiscalerXefgStackState()
        const toInstall = opti.missingIds.length ? opti.missingIds : optiscalerRuntimes()
        await installRuntimeIds(toInstall)
        break
      }
      const stack = dlssFgStackState()
      const toInstall = isRtx50Gpu()
        ? ['streamline']
        : stack.missingIds.length
          ? stack.missingIds
          : ['streamline', 'mfg']
      await installRuntimeIds(toInstall)
      if (isNvidiaGpu()) {
        applyBestPreset(true)
      }
      break
    }
    case 'reload-settings':
      await refreshSettings(true)
      break
    case 'reload-bindings':
      capturingBind = null
      await refreshBindings(true)
      break
    case 'debug-add':
      debugTab.add(triggerBtn?.dataset.debugName ?? '')
      break
    case 'journal':
      await journalTab.press(triggerBtn)
      break
    case 'debug-clear':
      debugTab.clear()
      break
    case 'reset-tab':
      await resetActiveSettingsTab()
      break
    case 'reset-all':
      await resetAllSettings()
      break
    case 'undo-reset':
      await undoReset()
      break
    case 'refresh-runtimes':
      await refreshRuntimes()
      break
    case 'copy-runtime-dir': {
      const dir = larpRootDir()
      if (!dir) break
      await navigator.clipboard.writeText(dir)
      setNotice('Copied runtime directory path.')
      break
    }
    case 'toggle-autoscroll': {
      autoScroll = !autoScroll
      if (triggerBtn) triggerBtn.setAttribute('aria-pressed', String(autoScroll))
      if (autoScroll) {
        const output = el('log-console')
        if (output) output.scrollTop = output.scrollHeight
        const jump = el('jump-latest')
        if (jump) jump.hidden = true
      }
      break
    }
    case 'jump-latest': {
      autoScroll = true
      const toggleBtn = el('toggle-autoscroll')
      if (toggleBtn) toggleBtn.setAttribute('aria-pressed', 'true')
      const output = el('log-console')
      if (output) output.scrollTop = output.scrollHeight
      const jump = el('jump-latest')
      if (jump) jump.hidden = true
      break
    }
    case 'copy-logs': {
      const visible = filteredLogs()
      if (!visible.length) break
      await navigator.clipboard.writeText(visible.map(formatPlainLog).join(''))
      if (triggerBtn) {
        const prev = triggerBtn.innerHTML
        triggerBtn.innerHTML = `${icons.check}<span>Copied</span>`
        window.setTimeout(() => {
          triggerBtn.innerHTML = prev
        }, 1400)
      }
      break
    }
    case 'clear-logs':
      logLines = []
      updateConsoleFilterCounts()
      appendConsoleLines([], true)
      setNotice()
      break
    case 'install-virage':
      if (!benchmarkAvailable && !gameRuns() && !updateInstalling) await runRuntimeAction('virage')
      break
    case 'start-benchmark':
      if (benchmarkAvailable && !gameRuns() && !updateInstalling) await launchProcess('play', true)
      break
    case 'benchmark-results': await invoke<void>('open_benchmark_results'); break
    case 'start-flicker-test':
      if (!gameRuns() && !updateInstalling) await launchProcess('play', false, true)
      break
    case 'pick-flicker-scene': await pickFlickerScene(); break
    case 'flicker-preset': {
      const preset = SCENE_PRESETS.find(p => p.id === triggerBtn?.dataset.suite)
      if (preset) setFlickerSelected([...preset.scenes])
      break
    }
    case 'flicker-length':
      flickerLength = storedScale(triggerBtn?.dataset.scale ?? null)
      localStorage.setItem(FLICKER_LENGTH_KEY, String(flickerLength))
      updateFlickerTest()
      break
    case 'clear-flicker-scene':
      flickerScene = null
      updateFlickerTest()
      break
    case 'open-flicker-folder': await invoke<void>('open_flicker_test_folder'); break
    case 'open-flicker-run': await invoke<void>('open_flicker_test_folder', { run: triggerBtn?.dataset.run }); break
    case 'open-flicker-shot': await invoke<void>('open_flicker_test_folder', { run: triggerBtn?.dataset.run, shot: triggerBtn?.dataset.shot }); break
    case 'refresh-flicker-test': await refreshFlickerTest(); break
    case 'toggle-flicker-run': {
      const run = triggerBtn?.dataset.run
      flickerChosen = shownRun(flickerRuns, flickerChosen) === run ? null : run
      updateFlickerTest()
      break
    }
    case 'get-legacy':
      await invoke<void>('open_link', { name: 'legacy' })
      break
    case 'open-logs':
      await invoke<void>('open_logs')
      break
    case 'open-screenshots-folder': {
      const chosen = String(settingValue('screenshot_folder') ?? '')
      const currentScreenshotsDir = /^(default|tequila)?$/i.test(chosen) ? '' : chosen
      try {
        await invoke('open_screenshots_folder', { dir: currentScreenshotsDir || null })
      } catch (error) {
        setNotice(error, true)
      }
      break
    }
    case 'refresh-controller-status':
      await refreshControllerStatus()
      break
    case 'report-problem': {
      if (reportBusy) return
      reportBusy = true
      syncReportButtons()
      try {
        const report = await invoke<ProblemReport>('make_report')
        lastReportName = report.name
        try {
          await invoke<void>('copy_report', { name: report.name })
          setNotice(
            'Report copied. Paste it in the chat with Ctrl+V.',
            false,
            [{ label: 'Show in folder', action: 'show-report', primary: true }],
          )
        } catch {
          setNotice(
            'Report saved, but could not copy it to the clipboard. Open its folder and drag it into the chat.',
            true,
            [{ label: 'Show in folder', action: 'show-report', primary: true }],
          )
        }
      } catch (error) {
        setNotice(`Could not create report: ${error}`, true)
      } finally {
        reportBusy = false
        syncReportButtons()
      }
      break
    }
    case 'show-report':
      if (lastReportName) {
        await invoke<void>('show_report', { name: lastReportName })
      }
      break
    case 'support-bundle': {
      const bundle = await invoke<SupportBundle>('support_bundle')
      let copied = true
      try {
        await navigator.clipboard.writeText(bundle.text)
      } catch {
        copied = false
      }
      const where = bundle.savedTo ? ` Saved to ${bundle.savedTo}.` : ''
      setNotice(
        copied
          ? `Support bundle copied to the clipboard.${where} User names and personal paths are replaced with <USER>; check it before sharing.`
          : `Could not copy to the clipboard.${where}`,
        !copied && !bundle.savedTo,
        [{ label: 'Open Logs Folder', action: 'open-logs' }],
      )
      break
    }
    case 'open-link':
      await invoke<void>('open_link', { name: triggerBtn?.dataset.link ?? '' })
      break
    case 'native-ask':
    case 'native-keep':
      nativeAsked = name === 'native-ask'
      renderPane()
      break
    case 'native-clean': {
      nativeAsked = false
      setupBusy = 'native-files'
      renderPane()
      try {
        const freed = await invoke<number>('clean_native', { config })
        nativeResult = `Freed ${formatBytes(freed)}.`
      } catch (error) {
        nativeResult = String(error)
      } finally {
        setupBusy = null
      }
      await refreshSetup()
      break
    }
    case 'setup-recheck':
      nativeAsked = false
      nativeResult = ''
      setupResults = {}
      await refreshSetup()
      break
    case 'setup-fix': {
      const id = triggerBtn?.dataset.fix ?? ''
      if (id) {
        await applySetupFix(id)
        await refreshSetup()
      }
      break
    }
    case 'setup-apply-all':
      await applyAllSetupFixes()
      break
    case 'saves-browse': {
      const chosen = await open({ title: 'Select your LarpCity folder', directory: true, multiple: false })
      if (typeof chosen === 'string') {
        savesExtra = chosen
        await refreshSetup()
        if (!(saveSources ?? []).length) setNotice('No saves found in that folder (looked for data\\7952987A\\saves).', true)
      }
      break
    }
    case 'saves-import': {
      const source = triggerBtn?.dataset.source ?? ''
      if (source && config.paths.dataDir) {
        setupBusy = 'saves'
        renderPane()
        try {
          setupResults['saves:' + source] = await invoke<string>('import_saves', { source, dataDir: config.paths.dataDir })
        } catch (error) {
          setupResults['saves:' + source] = String(error)
        } finally {
          setupBusy = null
          renderPane()
        }
      }
      break
    }
    case 'open-tequila-migrate':
      selectTab('Setup')
      window.setTimeout(() => {
        el('tequila-migrate-section')?.scrollIntoView({ behavior: 'smooth', block: 'start' })
      }, 60)
      break
    case 'tequila-rescan':
      tequilaError = null
      tequilaReport = null
      await refreshTequilaPreview()
      if (tab === 'Setup') renderPane()
      break
    case 'tequila-browse': {
      const chosen = await open({ title: 'Select your previous TEQUILA folder (install folder or %APPDATA%\\app.tequila.launcher)', directory: true, multiple: false })
      if (typeof chosen === 'string') {
        tequilaCustomDir = chosen
        tequilaPreview = null
        renderPane()
        tequilaError = null
        tequilaReport = null
        await refreshTequilaPreview()
        if (tab === 'Setup') renderPane()
      }
      break
    }
    case 'tequila-import': {
      if (!tequilaPreview?.found || tequilaImporting) break
      tequilaImporting = true
      tequilaError = null
      tequilaReport = null
      renderPane()
      try {
        const report = await invoke<TequilaImportReport>('import_from_tequila', {
          config,
          sourceDir: tequilaPreview.sourceDir,
          options: tequilaOptions,
        })
        config = report.config
        tequilaReport = report
        modsPage.reset()
        marketPage.reset()
        trophyRequested=false
        trophiesPage.reset()
        await Promise.all([refreshSettings(), refreshBindings(), refreshReady()])
        updateChrome()
        const imported = `Imported from previous TEQUILA (${report.filesCopied} file${report.filesCopied === 1 ? '' : 's'}). Backup saved in ${report.backupPath}.`
        if (config.launch.leftClassic) {
          config.launch.leftClassic = false
          await saveConfig()
          setNotice(imported + ' ' + t(CLASSIC_MIGRATION), false, [getLegacy])
        } else setNotice(imported)
      } catch (error) {
        tequilaError = String(error)
        setNotice(error, true)
      } finally {
        tequilaImporting = false
        if (tab === 'Setup') renderPane()
      }
      break
    }
    case 'open-vk-migrate':
      selectTab('Setup')
      window.setTimeout(() => {
        el('vk-migrate-section')?.scrollIntoView({ behavior: 'smooth', block: 'start' })
      }, 60)
      break
    case 'open-discord-regions':
      try {
        await invoke('open_discord_regions')
      } catch (err) {
        setNotice(String(err), true)
      }
      break
    case 'vk-rescan':
      vkError = null
      vkReport = null
      await refreshVkPreview()
      if (tab === 'Setup') renderPane()
      break
    case 'vk-browse': {
      const chosen = await open({ title: 'Select your VK profile folder', directory: true, multiple: false })
      if (typeof chosen === 'string') {
        vkCustomDir = chosen
        vkError = null
        vkReport = null
        await refreshVkPreview()
        if (tab === 'Setup') renderPane()
      }
      break
    }
    case 'vk-import': {
      if (!vkPreview?.found || vkImporting) break
      vkImporting = true
      vkError = null
      vkReport = null
      renderPane()
      try {
        const report = await invoke<VkImportReport>('import_from_vk', {
          config,
          sourceDir: vkPreview.sourceDir,
          options: vkOptions,
        })
        config = report.config
        vkReport = report
        await Promise.all([refreshSettings(), refreshBindings(), refreshReady()])
        updateChrome()
        setNotice(
          `Imported from VK (${report.filesCopied} file${report.filesCopied === 1 ? '' : 's'}). Backup saved in ${report.backupPath}.`,
        )
      } catch (error) {
        vkError = String(error)
        setNotice(error, true)
      } finally {
        vkImporting = false
        if (tab === 'Setup') renderPane()
      }
      break
    }
    case 'replay-intro': {
      const frame = el('app-frame')
      if (!frame || gameRuns()) break
      const { replaySignatureSplash } = (await import('./splash')) as any
      replaySignatureSplash?.(frame, tequilaLogoUrl, cinemaStageUrl)
      break
    }
    case 'check-update':
      await checkForUpdates(true)
      break
    case 'show-release-notes':
      // From the banner of an update: that version's notes.
      openNotes(triggerBtn?.dataset.version)
      break
    case 'install-update':
      await installUpdate()
      break
    case 'dismiss-update':
      updateDismissed = true
      drawUpdateUi()
      break
    case 'apply-custom-res':
      applyCustomResolution()
      break
    case 'copy-launch-env': {
      await flushSettingWrites()
      await configQueue.catch(() => undefined)
      const preview = await invoke<LaunchCommandPreview>('preview_launch_command', { config })
      await navigator.clipboard.writeText(preview.formatted)
      if (triggerBtn) {
        const prev = triggerBtn.innerHTML
        triggerBtn.innerHTML = `${icons.check}<span>Copied</span>`
        window.setTimeout(() => {
          triggerBtn.innerHTML = prev
        }, 1600)
      }
      setNotice(`Copied launch command and ${preview.env.length} LARP_* variables to the clipboard.`)
      break
    }
    case 'create-direct-shortcut': {
      const created = await invoke<string>('create_direct_shortcut')
      setNotice(`Created Desktop shortcut: ${created}`)
      break
    }
    case 'load-releases': {
      // (With a list there, the button is "Refresh".)
      await loadReleases(releasesList !== null, false)
      break
    }
    case 'switch-release': {
      const entry = releasesList?.find(r => r.tag === selectedReleaseTag) ?? releasesList?.[0]
      if (entry) await switchRelease(entry, false)
      break
    }
  }
}

/** `again`: the player asks for a new list. `quiet`: the page only changes if the list has. */
async function loadReleases(again: boolean, quiet: boolean): Promise<void> {
  if (releasesLoading) return
  const draw = () => {
    if (tab === 'Settings' && settingsTab === VERSIONS_TAB) drawSettingsTabContent()
  }
  const before = JSON.stringify([releasesList, releasesStale])
  releasesLoading = !quiet
  if (!quiet) {
    releasesError = ''
    draw()
  }
  try {
    await configQueue
    const { releases, complete } = await invoke<ReleaseList>('list_releases', { again })
    releasesList = releases
    releasesStale = !complete
    releasesError = ''
    if (!selectedReleaseTag || !releases.some(r => r.tag === selectedReleaseTag)) {
      selectedReleaseTag = releases.find(r => !r.isCurrent)?.tag ?? releases[0]?.tag ?? ''
    }
  } catch (error) {
    if (quiet) return
    releasesError = String(error)
    setNotice(error, true)
  } finally {
    if (!quiet) releasesLoading = false
    if (!quiet || JSON.stringify([releasesList, releasesStale]) !== before) draw()
  }
}

/**
 * Installs another release after a question, from the version menu, the Release notes or the settings. `fromMenu`:
 * picked in the version menu, which offers dev builds to all.
 */
async function switchRelease(entry: SwitchTarget, fromMenu: boolean): Promise<void> {
  if (updateInstalling) return
  if (isBusyProcess()) {
    setNotice('Stop TEQUILA before switching versions.', true)
    return
  }
  if (runtimeBusy) {
    setNotice('Wait for runtime installation to finish before switching versions.', true)
    return
  }
  if (entry.isCurrent) return
  if (!(await askBeforeVersionSwitch(entry)) || updateInstalling) return
  updateInstalling = true
  updateDismissed = false
  updateProgress = { stage: 'checking', message: `Switching to TEQUILA v${entry.version}…`, bytes: 0, total: null }
  updateChrome()
  try {
    await configQueue
    await invoke<UpdateInfo>('install_release', {
      larpExe: config.paths.larpExe,
      tag: entry.tag,
      assetUrl: entry.assetUrl,
      checksumsUrl: entry.checksumsUrl,
      fromMenu,
    })
  } catch (error) {
    updateInstalling = false
    updateProgress = undefined
    setNotice(error, true)
    updateChrome()
    if (tab === 'Settings' && settingsTab === VERSIONS_TAB) drawSettingsTabContent()
  }
}

/* ============================================================================
 * Auto-Updater (GitHub Releases, git.gtahub.st mirror)
 * ============================================================================ */

function openVersionRollback(): void {
  settingsTab = VERSIONS_TAB
  if (tab === 'Settings') {
    drawSettingsTabContent()
  } else {
    selectTab('Settings')
  }
  if (!releasesList && !releasesLoading) {
    releasesAutoLoaded = true
    void runAction('load-releases')
  }
  requestAnimationFrame(() => {
    el('version-rollback-section')?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  })
}

function drawUpdateUi(): void {
  const version = boot?.appVersion || packageVersion
  const railBtn = el<HTMLButtonElement>('rail-update-btn')
  if (railBtn) {
    railBtn.disabled = updateChecking || updateInstalling
    railBtn.classList.toggle('has-update', Boolean(updateInfo?.updateAvailable))
    if (updateInstalling) {
      railBtn.innerHTML = `<span class="dot live"></span><span class="rail-update-label">Updating…</span>`
    } else if (updateChecking) {
      railBtn.innerHTML = `<span class="rail-update-ver">v${esc(version)}</span><span class="rail-update-label">…</span>`
    } else if (updateInfo?.updateAvailable) {
      railBtn.innerHTML = `<span class="dot live"></span><span class="rail-update-label">Update v${esc(updateInfo.latestVersion)}</span>`
      railBtn.title = `TEQUILA v${updateInfo.latestVersion} is available — click to install`
    } else {
      railBtn.innerHTML = `<span class="rail-update-ver">v${esc(version)}</span>`
      railBtn.title = version.includes('-rc')
        ? `TEQUILA v${version} — click to check for updates or switch/rollback version`
        : `TEQUILA v${version} — click to check for updates`
    }
  }

  versionMenu.draw()

  const banner = el('update-banner')
  const show = updateInstalling || (Boolean(updateInfo?.updateAvailable) && !updateDismissed)

  if (!banner) return
  banner.hidden = !show
  if (!show) return

  if (updateInstalling) {
    const p = updateProgress
    const msg = p?.message || 'Preparing update…'
    const hasTotal = p?.total != null && p.total > 0
    const pct = hasTotal ? Math.min(100, Math.round((p!.bytes / p!.total!) * 100)) : null
    const detail =
      p?.stage === 'downloading' && hasTotal
        ? `${formatBytes(p.bytes)} / ${formatBytes(p.total!)} (${pct}%)`
        : p?.stage === 'downloading' && p.bytes > 0
          ? formatBytes(p.bytes)
          : ''
    banner.innerHTML = `
      <div class="update-banner-head">
        <div class="update-banner-copy">
          <strong>${esc(msg)}</strong>
          ${detail ? `<small>${esc(detail)}</small>` : ''}
        </div>
      </div>
      <div class="update-banner-track${pct == null ? ' indeterminate' : ''}">
        <div class="update-banner-fill" style="width:${pct ?? 35}%"></div>
      </div>`
    return
  }

  if (updateInfo?.updateAvailable) {
    const sizeText = updateInfo.assetSize ? ` · ${formatBytes(updateInfo.assetSize)}` : ''
    const busy = isBusyProcess() || runtimeBusy
    banner.innerHTML = `
      <div class="update-banner-head">
        <div class="update-banner-copy">
          <strong>TEQUILA v${esc(updateInfo.latestVersion)} is available</strong>
          <small>Installed v${esc(updateInfo.currentVersion)}${esc(sizeText)} · Verified with SHA-256 from ${esc(updateInfo.source ?? 'GitHub')}</small>
        </div>
        <div class="update-banner-actions">
          <button type="button" class="btn sm ghost" data-action="show-release-notes" data-version="${esc(updateInfo.latestVersion)}">Release notes</button>
          <button type="button" class="btn sm ghost" data-action="dismiss-update">Later</button>
          <button type="button" class="btn sm primary" data-action="install-update"${busy ? ' disabled' : ''}>
            <span>Update &amp; Restart</span>
          </button>
        </div>
      </div>`
  }
}

/** An update by launcher 1.1.0 or older leaves files out that it does not know. This one gets them, without the player. */
async function completeRelease(): Promise<void> {
  const added = await invoke<boolean>('complete_release', { larpExe: config.paths.larpExe }).catch(error => {
    console.warn('Files of this release', error)
    return false
  })
  if (added !== true) return
  if (!notice) setNotice('TEQUILA added files the previous launcher had skipped. Fast-Stream Cache and Tequila Mod Tool work now.')
  void refreshBenchmarkAvailability()
  void modsPage.refresh()
}

async function checkForUpdates(manual: boolean): Promise<void> {
  if (updateChecking || updateInstalling) return
  if (manual && updateInfo?.updateAvailable && updateDismissed) {
    updateDismissed = false
    drawUpdateUi()
    return
  }
  updateChecking = true
  drawUpdateUi()
  try {
    // (The check reads "Allow dev updates" from the saved file.)
    await configQueue
    const info = await invoke<UpdateInfo>('check_update')
    if (updateOutdated) return
    updateInfo = info
    if (info.updateAvailable) {
      // Who went back to this version is not asked at each start. The version at the bottom left still tells of it.
      updateDismissed = !manual && boot.chosenVersion
    } else if (manual) {
      setNotice(`TEQUILA v${info.currentVersion} is up to date.`, false, [
        { label: 'Switch / Rollback version', action: 'open-version-rollback' },
      ])
    }
  } catch (error) {
    if (manual && !updateOutdated) setNotice(error, true)
  } finally {
    updateChecking = false
    drawUpdateUi()
    // (Also for the mark: without "Allow dev updates" only the version menu tells of a release candidate.)
    void versionMenu.look()
    if (updateOutdated) {
      updateOutdated = false
      void checkForUpdates(manual)
    }
  }
}

/** Another choice of where updates come from: what was found with the one before is no longer on offer. */
function recheckUpdates(): void {
  updateInfo = undefined
  updateDismissed = false
  updateOutdated = updateChecking
  drawUpdateUi()
  void checkForUpdates(false)
}

async function installUpdate(): Promise<void> {
  if (updateInstalling) return
  if (isBusyProcess()) {
    setNotice('Stop TEQUILA before installing an update.', true)
    return
  }
  if (runtimeBusy) {
    setNotice('Wait for runtime installation to finish before updating.', true)
    return
  }
  updateInstalling = true
  updateDismissed = false
  updateProgress = { stage: 'checking', message: 'Starting update…', bytes: 0, total: null }
  updateChrome()
  try {
    await configQueue
    await invoke<UpdateInfo>('install_update', { larpExe: config.paths.larpExe })
  } catch (error) {
    updateInstalling = false
    updateProgress = undefined
    setNotice(error, true)
    updateChrome()
  }
}

/* ============================================================================
 * Event Delegation & Keyboard Navigation
 * ============================================================================ */

function wireEvents(): void {
  settingsSearch.wire(app)
  app.addEventListener('click', async event => {
    const target = event.target as HTMLElement

    if (target.id === 'drawer-backdrop') {
      setPaletteOpen(false)
      return
    }

    const button = target.closest<HTMLButtonElement>('button')
    if (!button) return

    try {
      if (button.dataset.look) {
        await switchLook(button.dataset.look)
        return
      } else if (button.dataset.uiScale) {
        await setUiScale(button.dataset.uiScale)
        return
      } else if (button.dataset.padSelectStart) {
        padCaptureFailed = false
        setPadChord('View+Menu', true)
        return
      } else if (button.dataset.padButton) {
        padCapturing = false
        padCaptureFailed = false
        setPadChord(toggleChordButton(config.launch.padMenuChord, button.dataset.padButton))
        return
      } else if (button.dataset.padBindsReset) {
        savePadBindings()
        return
      } else if (button.dataset.padClear) {
        padCaptureFailed = false
        setPadChord('')
        return
      } else if (button.dataset.padCapture) {
        if (button.dataset.padCapture === 'start') startPadCapture()
        else stopPadCapture()
        return
      } else if (button.dataset.kbCancel) {
        capturingBind = null
        drawSettingsTabContent()
        return
      } else if (button.dataset.kbBindEsc) {
        commitCapturedKey('Esc')
        return
      } else if (button.dataset.kbCapture) {
        const action = button.dataset.kbCapture
        const index = button.dataset.kbIndex !== undefined ? Number.parseInt(button.dataset.kbIndex, 10) : null
        capturingBind = { action, index: Number.isNaN(index as number) ? null : index }
        drawSettingsTabContent()
        return
      } else if (button.dataset.kbRemove && button.dataset.kbIndex !== undefined && bindingsState) {
        const action = button.dataset.kbRemove
        const idx = Number.parseInt(button.dataset.kbIndex, 10)
        const list = [...boundKeys(action, bindingsState.keys)]
        if (idx >= 0 && idx < list.length) {
          list.splice(idx, 1)
          bindingsState.keys[action] = list
          drawSettingsTabContent()
          void persistBindings('Keybind removed')
        }
        return
      } else if (button.dataset.kbSprint && bindingsState) {
        bindingsState.sprintMode = button.dataset.kbSprint as SprintMode
        drawSettingsTabContent()
        void persistBindings('Sprint mode saved')
        return
      } else if (button.dataset.kbPrompts && bindingsState) {
        bindingsState.prompts = button.dataset.kbPrompts as PromptStyle
        drawSettingsTabContent()
        void persistBindings('Button prompts saved')
        return
      } else if (button.dataset.kbAutocenter && bindingsState) {
        bindingsState.vehicleAutoCenter = button.dataset.kbAutocenter as AutoCenterMode
        drawSettingsTabContent()
        void persistBindings('Vehicle auto-center saved')
        return
      } else if (button.dataset.jumpSettings) {
        capturingBind = null
        settingsTab = button.dataset.jumpSettings as SettingsTab
        selectTab('Settings')
      } else if (button.dataset.tab) {
        capturingBind = null
        if(button.closest('.overview,#home-checks')&&button.dataset.tab==='Setup'){
          filters.Setup={index:button.closest('#home-checks')&&setupChecks.some(c=>['bad','warn'].includes(c.status))?1:0,query:''}
        }
        selectTab(button.dataset.tab as Tab)
      } else if (button.dataset.settingsTab) {
        capturingBind = null
        settingsTab = button.dataset.settingsTab as SettingsTab
        drawSettingsTabContent()
      } else if (button.dataset.action) {
        await runAction(button.dataset.action, button)
      } else if (button.dataset.market) {
        await marketPage.click(button)
      } else if (button.dataset.trophyFilter) {
        trophiesPage.click(button)
      } else if (button.dataset.modMove || button.dataset.modRemove || button.dataset.work) {
        await modsPage.click(button)
      } else if (button.dataset.pick) {
        await pickPath(button.dataset.pick as keyof Paths | 'mfgUnlocker')
      } else if (button.dataset.clearPath) {
        await changePath(button.dataset.clearPath as keyof Paths | 'mfgUnlocker', '')
      } else if (button.dataset.process) {
        await launchProcess(button.dataset.process as ProcessKind)
      } else if (button.dataset.runtime) {
        await runRuntimeAction(button.dataset.runtime, button.dataset.package)
      } else if (button.dataset.openRuntimeFolder !== undefined) {
        await openRuntimeFolderDialog(button.dataset.openRuntimeFolder)
      } else if (button.dataset.ext && button.dataset.extValue) {
        await saveExternal(button.dataset.ext, button.dataset.extValue)
      } else if (button.dataset.fgMode) {
        chooseFgMode(button.dataset.fgMode as FgMode)
      } else if (button.dataset.fgMaker) {
        chooseFgMaker(button.dataset.fgMaker as FgMaker)
      } else if (button.dataset.segKind && button.dataset.segKey && button.dataset.segValue !== undefined) {
        const kind = button.dataset.segKind
        const key = button.dataset.segKey
        const val = button.dataset.segValue
        if (kind === 'setting') {
          saveTitleSetting(key, val)
          refreshSettingsViewPreservingFocus()
        } else {
          setLaunchOptionValue(
            key as keyof LaunchOptions,
            key === 'optiscalerXefgMultiplier' ? Number(val) : val,
          )
        }
      } else if (button.dataset.revertKind && button.dataset.revertKey) {
        const kind = button.dataset.revertKind
        const key = button.dataset.revertKey
        if (kind === 'model') {
          chooseModel(key as ModelKey, 'default')
        } else if (kind === 'setting') {
          saveTitleSetting(key, 'default')
          refreshSettingsViewPreservingFocus()
        } else if (key === 'mfgUnlocker') {
          await changePath('mfgUnlocker', '')
        } else {
          if (key === 'resolution') {
            customResOpen = false
            customResDraftW = null
            customResDraftH = null
            customResError = ''
          }
          const defVal = boot.defaultLaunch[key as Exclude<keyof LaunchOptions, 'journal'>]
          setLaunchOptionValue(key as keyof LaunchOptions, defVal)
        }
      } else if (button.dataset.logFilter) {
        logFilter = button.dataset.logFilter as LogFilter
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-log-filter]')) {
          b.setAttribute('aria-pressed', String(b.dataset.logFilter === logFilter))
        }
        appendConsoleLines(logLines, true)
      } else if (button.dataset.preset) {
        const nextPreset = button.dataset.preset as PresetId
        config.theme = buildThemeForPreset(nextPreset)
        applyThemeToDocument(config.theme)
        drawPaletteDrawer()
        updatePaletteTrigger()
        await saveConfig()
      }
    } catch (error) {
      setNotice(error, true)
    }
  })

  app.addEventListener('change', event => {
    const target = event.target as HTMLInputElement | HTMLSelectElement
    if (marketPage.change(target)) return
    if (target.dataset.flickerScene !== undefined) {
      setFlickerSelected(toggledScenes(flickerSelected, target.dataset.flickerScene, (target as HTMLInputElement).checked))
      return
    }
    if (target.dataset.language !== undefined) {
      void setLanguage(target.value).then(() => {
        shareLanguage()
        requestAnimationFrame(fitHeader)
        versionMenu.draw()
        marketPage.languageChanged()
        // The page has a line of its own in some languages.
        if (tab === 'Mods') renderPane()
      })
    } else if (target.dataset.path) {
      void changePath(target.dataset.path as keyof Paths | 'mfgUnlocker', target.value.trim())
    } else if (target.dataset.modToggle || target.dataset.modProfile || target.dataset.vtoggle || target.dataset.vise !== undefined) {
      modsPage.change(target)
    } else if (target.dataset.renderScale !== undefined) {
      saveTitleSetting('upscaler_mode', modeOfPercent(Number(target.value)))
      refreshSettingsViewPreservingFocus()
    } else if (target.dataset.ext) {
      void saveExternal(target.dataset.ext, target.value.trim() || 'default')
    } else if (target.dataset.model) {
      chooseModel(target.dataset.model as ModelKey, target.value)
    } else if (target.dataset.setting === 'frame_rate') {
      // (An emptied field is no number of the player's own.)
      if (!(target as HTMLInputElement).reportValidity()) return
      saveTitleSetting('frame_rate', target.value === '' ? 'default' : String(Number(target.value)))
      refreshSettingsViewPreservingFocus()
    } else if (target.dataset.setting) {
      saveTitleSetting(target.dataset.setting, target.value)
      refreshSettingsViewPreservingFocus()
    } else if (target.dataset.padBind) {
      savePadBindings(target.dataset.padBind, target.value)
    } else if (target.dataset.option) {
      handleLaunchInput(target, target.dataset.option as keyof LaunchOptions | 'aspectRatio')
    } else if (target.dataset.configBool === 'showPlaytime') {
      config.showPlaytime = (target as HTMLInputElement).checked
      syncPlaytimeTicker()
      updatePlaytimeUi()
      updateHeroLiveReadout()
      void saveConfig(`Show time played: ${config.showPlaytime ? 'On' : 'Off'}`).catch(() => undefined)
    } else if (target.dataset.rollbackSelect !== undefined) {
      selectedReleaseTag = target.value
      if (tab === 'Settings' && settingsTab === VERSIONS_TAB) drawSettingsTabContent()
    } else if (target.dataset.discord) {
      const key = target.dataset.discord as keyof DiscordRpcConfig
      const dc = getDiscordConfig()
      if (key === 'clientId' || key === 'configUrl') {
        dc[key] = target.value.trim()
      } else {
        dc[key] = (target as HTMLInputElement).checked
      }
      void saveConfig('Discord RPC').catch(err => setNotice(String(err), true))
    } else if (target.dataset.tequilaOpt) {
      const key = target.dataset.tequilaOpt as keyof TequilaImportOptions
      tequilaOptions = { ...tequilaOptions, [key]: (target as HTMLInputElement).checked }
      if (tab === 'Setup') renderPane()
    } else if (target.dataset.vkOpt) {
      const key = target.dataset.vkOpt as keyof VkImportOptions
      vkOptions = { ...vkOptions, [key]: (target as HTMLInputElement).checked }
      if (tab === 'Setup') renderPane()
    } else if (target.dataset.kbBool && bindingsState) {
      const key = target.dataset.kbBool as
        | 'nativeAim'
        | 'invertY'
        | 'menuMouse'
        | 'keyboardDriving'
        | 'nativeActions'
        | 'wheelWeaponSwitch'
      bindingsState[key] = (target as HTMLInputElement).checked
      void persistBindings('Saved')
    } else if (target.dataset.kbNum && bindingsState) {
      const key = target.dataset.kbNum as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] =
          key === 'aimSensitivity'
            ? Math.min(0.05, Math.max(0.00005, parsed))
            : Math.min(5, Math.max(0.005, parsed))
        drawSettingsTabContent()
        void persistBindings('Sensitivity saved')
      } else {
        target.value = String(bindingsState[key])
      }
    } else if (target.dataset.swatchHex) {
      const token = target.dataset.swatchHex
      if (!isValidHex(target.value)) {
        const resolved = resolveEffectiveTokens(config.theme)
        target.value = resolved[token]
        target.removeAttribute('aria-invalid')
      }
    }
  })

  app.addEventListener('input', event => {
    const target = event.target as HTMLInputElement

    if (marketPage.input(target) || debugTab.input(target)) return
    if (target.dataset.customRes === 'w' || target.dataset.customRes === 'h') {
      if (target.dataset.customRes === 'w') customResDraftW = target.value
      else customResDraftH = target.value
      if (customResError) {
        customResError = ''
        const warn = target.closest('.custom-res-inline')?.querySelector('.pad-chord-warning')
        warn?.remove()
      }
      return
    }
    if (target.dataset.renderScale !== undefined) {
      previewRenderScale(target)
      return
    }
    if (target.id === 'setting-search') {
      if (!search.trim()) untestedOpen = !!el<HTMLDetailsElement>('advanced-disclosure')?.open
      search = target.value
      const caret = target.selectionStart
      drawSettingsTabContent()
      const nextInp = el<HTMLInputElement>('setting-search')
      if (nextInp) {
        nextInp.focus()
        if (caret != null) nextInp.setSelectionRange(caret, caret)
      }
    } else if (target.dataset.slider) {
      const key = target.dataset.slider
      const idx = Number.parseInt(target.value, 10)
      if (key === 'upscaler_sharpening') {
        const steps = ['off', '0.1', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '1']
        saveTitleSetting(key, steps[idx] ?? 'default', undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'gamma') {
        saveTitleSetting(key, String(idx), undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'audio_volume' || key === 'neural_rendering_scale') {
        const usual = key === 'audio_volume' ? 20 : 14
        saveTitleSetting(key, idx === usual ? 'default' : `${idx * 5}%`, undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'color_temperature') {
        const pct = idx - 100
        saveTitleSetting(key, pct === 0 ? 'default' : pct > 0 ? `+${pct}%` : `${pct}%`, undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'darkening_strength') {
        saveTitleSetting(key, idx < 0 ? 'default' : `${idx}%`, undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'first_person_fov' || key === 'third_person_fov') {
        saveTitleSetting(key, String(idx), undefined, 180)
        syncSliderInPlace(key)
      } else if (key === 'yellow_filter' || key === 'nr_intensity' || key === 'nr_structure' || key === 'nr_tone' || key === 'nr_color_tone') {
        saveTitleSetting(key, `${idx * 5}%`, undefined, 180)
        syncSliderInPlace(key)
      }
    } else if (target.dataset.kbRange && bindingsState) {
      const key = target.dataset.kbRange as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] = parsed
        const min = Number.parseFloat(target.min)
        const max = Number.parseFloat(target.max)
        const pct = Math.max(0, Math.min(100, ((parsed - min) / (max - min)) * 100))
        fillRange(target, pct)
        const numInput = document.querySelector<HTMLInputElement>(`input[data-kb-num="${key}"]`)
        if (numInput) numInput.value = String(parsed)
        scheduleBindingsSave('Sensitivity saved')
      }
    } else if (target.dataset.swatchPicker) {
      const key = target.dataset.swatchPicker
      const isCore = CORE_TOKEN_KEYS.includes(key as (typeof CORE_TOKEN_KEYS)[number])
      applyTokenColorChange(key, target.value, isCore)
    } else if (target.dataset.kbBool && bindingsState) {
      const key = target.dataset.kbBool as
        | 'nativeAim'
        | 'invertY'
        | 'menuMouse'
        | 'keyboardDriving'
        | 'nativeActions'
        | 'wheelWeaponSwitch'
      bindingsState[key] = (target as HTMLInputElement).checked
      void persistBindings('Saved')
    } else if (target.dataset.kbNum && bindingsState) {
      const key = target.dataset.kbNum as 'aimSensitivity' | 'sensitivity'
      const parsed = Number.parseFloat(target.value)
      if (Number.isFinite(parsed) && parsed > 0) {
        bindingsState[key] =
          key === 'aimSensitivity'
            ? Math.min(0.05, Math.max(0.00005, parsed))
            : Math.min(5, Math.max(0.005, parsed))
        drawSettingsTabContent()
        void persistBindings('Sensitivity saved')
      } else {
        target.value = String(bindingsState[key])
      }
    } else if (target.dataset.swatchHex) {
      const key = target.dataset.swatchHex
      if (isValidHex(target.value)) {
        const isCore = CORE_TOKEN_KEYS.includes(key as (typeof CORE_TOKEN_KEYS)[number])
        applyTokenColorChange(key, target.value, isCore)
      } else {
        target.setAttribute('aria-invalid', 'true')
      }
    }
  })

  app.addEventListener(
    'toggle',
    event => {
      const target = event.target as HTMLElement
      if (target.id === 'palette-tokens-disclosure') {
        tokensOpen = (target as HTMLDetailsElement).open
      } else if (target.id === 'advanced-disclosure') {
        untestedOpen = (target as HTMLDetailsElement).open
      } else if (target.dataset.fold) {
        if ((target as HTMLDetailsElement).open) openFolds.add(target.dataset.fold)
        else openFolds.delete(target.dataset.fold)
      } else if (target.id === 'kb-look-disclosure') {
        lookKeysOpen = (target as HTMLDetailsElement).open
      } else if (target.id === 'pad-binds-disclosure') {
        padBindsOpen = (target as HTMLDetailsElement).open
      }
    },
    true,
  )

  document.addEventListener(
    'keydown',
    event => {
      if (
        event.key === 'Enter' &&
        event.target instanceof HTMLInputElement &&
        (event.target.dataset.customRes === 'w' || event.target.dataset.customRes === 'h')
      ) {
        event.preventDefault()
        applyCustomResolution()
        return
      }
      if(GLASS&&event.key==='/'&&!event.altKey&&!event.ctrlKey&&!event.metaKey&&!capturingBind&&
         !(event.target as Element)?.closest('input,textarea,select,dialog,[contenteditable=true]')){
        const field=document.querySelector<HTMLInputElement>('.rail-search input,#settings-search')
        if(field){event.preventDefault();field.focus();return}
      }
      if (capturingBind) {
        event.preventDefault()
        event.stopPropagation()
        if (event.key === 'Escape') {
          capturingBind = null
          drawSettingsTabContent()
          return
        }
        const token = domKeyToToken(event)
        if (token) commitCapturedKey(token)
        return
      }
      if (event.key === 'Escape' && paletteOpen) {
        event.preventDefault()
        setPaletteOpen(false)
        return
      }

    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault()
      selectTab('Settings')
      settingsSearch.focus()
      return
    }

    if (!(event.target instanceof HTMLElement) || event.ctrlKey || event.altKey || event.metaKey) return
    const from = event.target.closest<HTMLElement>(GLASS ? '.preview-header [data-tab]' : '.top-tabs[role="tablist"] [data-tab]')
    if (!from) return
    const row: Tab[] = [...(GLASS ? ['Home' as const] : []), ...TABS.map(t => t.id)]
    const to = tabForKey(event.key, row.findIndex(id => id === from.dataset.tab), row.length)
    if (to < 0) return
    selectTab(row[to], true)
    event.preventDefault()
  }, true)

  document.addEventListener(
    'mousedown',
    event => {
      if (!capturingBind) return
      const target = event.target as HTMLElement | null
      if (target?.closest('[data-kb-cancel], [data-kb-bind-esc]')) return
      event.preventDefault()
      event.stopPropagation()
      const token = mouseButtonToToken(event.button)
      if (token) commitCapturedKey(token)
    },
    true,
  )

  document.addEventListener(
    'contextmenu',
    event => {
      if (capturingBind) {
        event.preventDefault()
      }
    },
    true,
  )

  document.addEventListener(
    'wheel',
    event => {
      if (!capturingBind || event.deltaY === 0) return
      event.preventDefault()
      event.stopPropagation()
      commitCapturedKey(event.deltaY < 0 ? 'WheelUp' : 'WheelDown')
    },
    { capture: true, passive: false },
  )

  // What may have changed while the launcher was not in front.
  window.addEventListener('focus', () => {
    void refreshSettings()
    void syncPadMenu()
    void syncSteadyLight()
    void refreshMfgStatus()
    void refreshDevModeTip()
    void lookForGame()
    renewReleases()
    if (el('discord-rpc-status-line')) void refreshDiscordStatus()
  })
  window.addEventListener('blur', () => {
    if (!gameRuns()) return
    dropFrameRate()
    updateLiveFigures()
  })
}

/* ============================================================================
 * Shell Bootstrap
 * ============================================================================ */

/* ============================================================================
 * UI Scale: 100 % until another size is picked in Appearance. With Auto the whole page
 * zooms with the window (like a console launcher), so a maximized window on a big
 * screen gets bigger type and controls instead of empty space.
 * ============================================================================ */

let appliedZoom = 0

function readUiScale(): string {
  try {
    return uiScaleOf(localStorage.getItem(UI_SCALE_KEY))
  } catch {
    return UI_SCALE_DEFAULT
  }
}

function writeUiScale(value: string): void {
  try {
    localStorage.setItem(UI_SCALE_KEY, value)
  } catch {
    // storage unavailable: the choice lasts for this session only
  }
}

/** The size picked now, or the usual one again, on the page and on its slider. */
async function setUiScale(value: string): Promise<void> {
  writeUiScale(value)
  for (const b of document.querySelectorAll<HTMLButtonElement>('[data-ui-scale]')) {
    b.setAttribute('aria-pressed', String(b.dataset.uiScale === value))
  }
  await applyUiScale()
  if (tab === 'Settings' && settingsTab === VERSIONS_TAB) drawSettingsTabContent()
}

// WebView2 can start with additional browser scaling. Measure the baseline
// once, before setting zoom, so resize events cannot compound that factor.
let browserScale: number | undefined
let scaleRequest=0
async function applyUiScale(): Promise<void> {
  const request=++scaleRequest
  const pref = readUiScale()
  const win = getCurrentWindow()
  const [size, factor] = await Promise.all([win.innerSize(), win.scaleFactor()]).catch(()=>
    [{width:innerWidth,height:innerHeight},1] as const)
  if(request!==scaleRequest||!size.width||!size.height)return
  browserScale ??= (window.devicePixelRatio || factor) / factor
  // (The Classic look was made for a smaller window, and follows it in its own steps.)
  const fit = GLASS
    ? Math.min(size.width / factor / 1440, size.height / factor / 810)
    : Math.min(size.width / factor / 1280, size.height / factor / 720)
  // Reduce Auto by 15%, keeping the result on the slider's whole-percent steps.
  const fittedPercent = Math.min(130, Math.round(fit * 20) * 5)
  const auto = GLASS ? Math.max(75, Math.round(fittedPercent * 0.85)) / 100 : Math.min(1.5, Math.max(0.85, Math.round(fit * 20) / 20))
  const zoom = pref === 'auto' ? auto : Number(pref)
  if (!Number.isFinite(zoom) || Math.abs(zoom - appliedZoom) < 0.001) return
  appliedZoom = zoom
  document.documentElement.style.setProperty('--winScale',String(zoom))
  document.documentElement.style.setProperty('--ui-scale',String(zoom))
  try {
    await getCurrentWebview().setZoom(zoom/browserScale)
  } catch {
    document.documentElement.style.zoom = String(zoom)
  }
  const slider=document.querySelector<HTMLInputElement>('[data-glass-range=scale]')
  if(pref==='auto'&&slider){
    slider.value=String(Math.round(100*zoom))
    updateGlassRange(slider)
  }
}

/** The game cannot read the page's own storage: the choice is in the settings file too, for the F10 menu of the next start. */
function shareLanguage(): void {
  const chosen = getLanguagePreference()
  const language = chosen === 'auto' ? '' : chosen
  if ((config.language ?? '') === language) return
  config.language = language
  void saveConfig().catch(() => undefined)
}

function renderLanguageControl(): string {
  const current = getLanguagePreference()
  return `<select id="launcher-language" class="select-native" data-language aria-label="Language">${LAUNCHER_LANGUAGES.map(
    ([value, name]) =>
      `<option value="${value}"${value === current ? ' selected' : ''}${value === 'auto' ? '' : ' data-no-i18n'}>${esc(name)}</option>`,
  ).join('')}</select>`
}

function renderUiScaleControl(): string {
  const current = readUiScale()
  if (GLASS) return glassScale(current)
  return `<div class="segmented" role="radiogroup" aria-label="Interface size">${UI_SCALE_CHOICES.map(
    ([value, label]) =>
      `<button type="button" class="seg-btn" data-ui-scale="${value}" aria-pressed="${value === current}">${label}</button>`,
  ).join('')}</div>`
}

/** What the header was last fitted for: its width and its words. */
let headerFitted = ''

/** The labels are longer in some languages, and so is the version of a test build. The header goes denser step by
 *  step until all of it is inside the window: in French the maximize and close buttons were not.
 *
 *  A width is only true once no transition is running (`is-fitting` turns them off), and with the same width and the
 *  same words the header only ever gets denser. So it always settles: in 0.6.0-test.1 it went round the steps for
 *  ever on PCs with Windows' animation effects off, and its buttons moved away from under the mouse. */
function fitHeader(): void {
  const nav = document.querySelector<HTMLElement>(GLASS ? '.preview-header nav' : '.top-nav')
  if (!nav) return
  const fits = () => nav.scrollWidth <= nav.clientWidth
  const asked = `${nav.clientWidth} ${nav.textContent}`
  const same = asked === headerFitted
  if (same && fits()) return
  headerFitted = asked
  nav.classList.add('is-fitting')
  for (let step = same ? Number(nav.dataset.dense ?? 0) : 0; step <= (GLASS ? 3 : 4); step++) {
    nav.dataset.dense = String(step)
    if (fits()) break
  }
  nav.classList.remove('is-fitting')
}

function watchHeader(): void {
  const observer = new ResizeObserver(fitHeader)
  for (const part of document.querySelectorAll('.top-nav, .top-tabs, .top-nav-right, .preview-header nav, .preview-header nav button')) observer.observe(part)
  // The labels get their own font a moment after the page: the room they need changes, and nothing else does.
  void document.fonts?.ready.then(() => {
    headerFitted = ''
    fitHeader()
  })
}

// The preview's resize targets sit inside the visible surface.
function mountWindowGrips() {
  const edges = { n:'North',s:'South',e:'East',w:'West',ne:'NorthEast',nw:'NorthWest',se:'SouthEast',sw:'SouthWest' } as const
  const host=el('app-frame')!
  const strip=document.createElement('div')
  strip.className='dragStrip'
  strip.setAttribute('data-tauri-drag-region','')
  host.append(strip)
  for(const [side,direction] of Object.entries(edges)){
    const grip=document.createElement('div')
    grip.className='resizeGrip '+side
    grip.style.cursor=side+'-resize'
    grip.onmousedown=e=>{
      if(e.button===0){
        e.preventDefault()
        void getCurrentWindow().startResizeDragging(direction)
      }
    }
    host.append(grip)
  }
}
function windowIcon(path:string){
  return '<svg aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"><path d="'+path+'"/></svg>'
}

async function syncWindowMaxState(): Promise<void> {
  try {
    const maximized = await getCurrentWindow().isMaximized()
    const frame = el('app-frame')
    if (frame) frame.classList.toggle('is-maximized', maximized)
    const btn = el<HTMLButtonElement>('win-max-btn')
    if (btn) {
      btn.innerHTML = !GLASS ? (maximized ? icons.winRestore : icons.winMax) : windowIcon(maximized ? 'M4 7h9v9H4ZM7 7V4h9v9h-3' : 'M4 4h12v12H4Z')
      btn.setAttribute('aria-label', maximized ? 'Restore window' : 'Maximize window')
      btn.title = maximized ? 'Restore' : 'Maximize'
    }
  } catch {
    // Ignore when running outside Tauri window context
  }
}

function mountShell(): void {
  app.innerHTML = GLASS ? glassShell() : classicShell()
}

function glassShell(): string {
  return `
    <div class="app-frame teq-shell glass-shell" id="app-frame" data-tab="${tab}">
      <header class="preview-header" data-tauri-drag-region>
        <button id="tab-Home" class="chromeLogo" data-tab="Home" aria-label="Home" title="Home"><img draggable="false" src="${tequilaLogoUrl}" alt="Tequila"></button>
        <nav aria-label="Launcher" role="tablist" data-tauri-drag-region>
          ${TABS.map(item => `<button id="tab-${item.id}" role="tab" data-tab="${item.id}" aria-controls="pane"
            aria-selected="${item.id === tab}" aria-label="${item.label}" title="${item.label}">${item.icon}${item.label}${tabMarks(item.id)}</button>`).join('')}
        </nav>
        <button id="reportButton" data-action="report-problem" title="Report a problem" aria-label="Report a problem">${I('report')}</button>
        <button id="rail-notes-btn" data-action="show-release-notes" title="Release notes of every version" aria-label="Release notes of every version">${I('notes')}<span class="dot live" id="nav-dot-notes" hidden></span></button>
        <button id="look-toggle-btn" data-look="classic" title="Switch to Classic" aria-label="Switch to Classic"${lookLocked() ? ' disabled' : ''}>${I('classicLook')}</button>
        <button id="rail-update-btn" data-action="check-update" title="Check for TEQUILA updates">v${esc(boot?.appVersion || packageVersion)}</button>
        ${versionMenuHtml}
        <div class="windowActions" role="group" aria-label="Window controls">
          <button data-action="win-min" title="Minimize" aria-label="Minimize window">${windowIcon('M4 10h12')}</button>
          <button data-action="win-max" id="win-max-btn" title="Maximize" aria-label="Maximize window">${windowIcon('M4 4h12v12H4Z')}</button>
          <button data-action="win-close" data-window="close" title="Close" aria-label="Close window">${windowIcon('M4.5 4.5l11 11M15.5 4.5l-11 11')}</button>
        </div>
      </header>
      <div class="workspace">
        <div class="teq-cinema-stage" style="background-image:url('${cinemaStageUrl}')" aria-hidden="true"></div>
        <main class="canvas" id="canvas">
          <div class="canvas-inner">
            <article id="teq-hero" class="welcome frost" aria-label="Play">
              <div class="chromeLogo"><img class="teq-hero-logo" src="${tequilaLogoUrl}" alt="Tequila" draggable="false"></div>
              <div class="statusline">
                <button type="button" class="dash-status" data-action="rail-status" title="Open Console">
                  <span class="dot" id="rail-status-dot"></span>
                  <span id="rail-status-text" aria-live="polite">Initializing…</span>
                </button>
                <span>·</span><span id="glass-engine"></span><span>·</span><span id="glass-console"></span>
                <span id="hero-playtime"${isPlaytimeVisible()?'':' hidden'}><span>·</span><span><strong id="hero-playtime-val" data-no-i18n>0m</strong> played</span>
                  <span id="hero-playtime-live-wrap" hidden> · <span id="hero-playtime-live" data-no-i18n>00:00</span></span>
                </span>
                <span id="play-profile"></span>
              </div>
              <div class="buttons">
                  <button type="button" class="start btn-launch" id="topbar-launch" data-action="topbar-launch">
                    ${icons.play}<span>Play</span>
                  </button>
                  ${benchmarkButton('plain')}
                  <button type="button" class="plain" data-process="shaders" title="${PREPARE_SHADERS_HINT}">
                    ${I("shaders")}<span>Prepare shaders</span>
                  </button>
                  <button type="button" class="plain light" data-action="clear-shaders-ask" title="${CLEAR_SHADERS_HINT}">
                    ${I('clearShaders')}<span>Clear cache</span>
                  </button>
              </div>
${fastStreamHtml()}${nativePrepHtml}${shaderDrawerHtml}            </article>
            <div class="notice" id="notice" role="status" hidden></div>
            <div class="notice" id="devmode-tip" role="status" hidden></div>
            <div class="notice" id="smt-tip" role="status" hidden></div>
            <div id="pane" role="tabpanel"></div>
          </div>
        </main>
      </div>
      <div id="status-toast" class="notice" role="status" aria-atomic="true" hidden></div>
    </div>

${paletteDrawerHtml()}`
}

let hardwareAsked: Promise<void> | undefined

/** Once is enough: neither the card nor the processor changes meanwhile. Who asks later waits for the same answer. */
function detectHardware(): Promise<void> {
  hardwareAsked ??= askHardware()
  return hardwareAsked
}

async function askHardware(): Promise<void> {
  try {
    hardware = await invoke<Hardware>('hardware_info')
  } catch (error) {
    hardwareAsked = undefined
    setNotice(error, true)
    return
  }
  renderDevModeTip()
  renderSmtTip()
  if (tab === 'Play') {
    updateFactsBar()
    updateQuickGraphics()
  } else if (tab === 'Settings' && (settingsTab === 'upscaling' || settingsTab === 'framegen' || settingsTab === 'graphics')) {
    drawSettingsTabContent()
  } else if (tab === 'Setup') {
    renderPane()
  }
  const meta = el('topbar-meta')
  if (meta && tab === 'Play') meta.textContent = getTopbarSubtitle()
}

async function main(): Promise<void> {
  document.documentElement.dataset.gameRunning = 'false'
  watchDom()
  // The rings around what has the focus: only for who uses the Tab key (tequila-ui.css).
  document.addEventListener('keydown', event => {
    if (event.key === 'Tab') document.documentElement.dataset.tabbing = ''
  }, true)
  document.addEventListener('pointerdown', () => delete document.documentElement.dataset.tabbing, true)
  initPicker()
  await setLanguage(readLanguagePreference()).catch(() => setLanguage('en'))
  const kept = keptFromOtherLook<StoredLogLine[]>()
  if (kept) {
    // Back to the switch that was pressed, and the log goes on.
    logLines = kept
    tab = 'Settings'
    settingsTab = GLASS ? 'launcher' : 'interface'
  }
  mountShell()
  // The film is the first thing seen: it covers the page before its first
  // picture, and everything below gets ready behind it.
  const frameEl = el('app-frame')
  if (frameEl && !kept && (!GLASS || localStorage.getItem('glass.intro')!=='0' && glassSpeed()>0)) playSignatureSplash(frameEl, tequilaLogoUrl, cinemaStageUrl)
  versionMenu.mount()
  if (GLASS) mountWindowGrips()
  watchHeader()
  const [started, running, benchmark] = await Promise.all([
    invoke<Bootstrap>('bootstrap'),
    invoke<boolean>('game_running').then(found => {
      // A game has the graphics card to itself: this ends the film at once.
      if (found === true) document.documentElement.dataset.gameRunning = 'true'
      return found
    }).catch(() => false),
    invoke<boolean>('benchmark_available').catch(() => false),
  ])
  boot = started
  config = boot.config
  shareLanguage()
  playtime = boot.playtime
  definitions = new Map(boot.definitions.map(def => [def.key, def]))
  outsideGame = running === true
  benchmarkAvailable = benchmark === true
  syncPlaytimeTicker()
  updatePlaytimeUi()
  void refreshBenchmark()
  void refreshFlickerTest()
  syncGameRunning()

  await Promise.all([
    listen<ProcessStatus>('process-status', ({ payload }) => {
      const wasActive = !!process?.active
      const wasPlaying = process?.gameRunning
      process = payload
      if (process.kind === 'play') {
        outsideGame = false
        if (!process.active && wasActive) void modsPage.refresh()
        if (tab==='Mods' && process.active!==wasActive) renderPane()
      }
      syncGameRunning()
      if (process.active && !wasActive) resetLiveMetrics(process.kind)
      // (A first native start makes its files for a long time before there is a game.)
      if (process.gameRunning && !wasPlaying) telemetry.startedAt = Date.now()
      if (!process.active) {
        stopping = false
        nativeProgress = null
        nativeActionSent = null
        telemetry.startedAt = null
        syncGameRunning()
        updateNativePrepDrawer()
        if (process.failed && process.message) {
          showLaunchFailure(process.message)
        } else {
          setNotice(process.message, process.failed)
        }
        if (process.kind === 'play') {
          fastStreamOf = undefined
          if (tab === 'Settings' && settingsTab === 'advanced') void measureFastStream()
          void refreshBenchmark()
          void refreshFlickerTest()
          void refreshSettings()
          if (tab === 'Setup') void refreshSetup()
        } else if (process.kind === 'prebuildFastStream') {
          fastStreamOf = undefined
          void measureFastStream()
        } else if (process.kind === 'shaders' && tab === 'Setup') {
          void refreshSetup()
        }
      }
      updateChrome()
    }),
    listen<FastStreamCache>('fast-stream-cache', ({ payload }) => showFastStream(payload)),
    listen<LogLine[]>('process-log', ({ payload }) => {
      const currentKind = process?.kind
      let news = false
      const stamped: StoredLogLine[] = payload.map(line => {
        news = ingestLogMetrics(line) || news
        const looksShader =
          currentKind === 'shaders' ||
          /^(?:PROGRESS |programs\s+\d+|containers\s+\d+|DXIL\s+|replaced\s+\d+)/i.test(line.text.trim())
        return {
          ...line,
          category: looksShader ? 'shaders' : 'game',
          timestamp: formatTimestamp(line.at),
        }
      })
      if (process?.kind === 'play' && !document.hasFocus()) dropFrameRate()
      if (news) updateLiveFigures()
      logLines.push(...stamped)
      if (logLines.length > MAX_LOG_LINES) {
        logLines.splice(0, logLines.length - MAX_LOG_LINES)
      }
      updateConsoleFilterCounts()
      if (tab === 'Console') appendConsoleLines(stamped)
    }),
    listen<NativeProgress | null>('native-progress', ({ payload }) => {
      const prevPhase = nativeProgress?.phase
      nativeProgress = payload
      if (!payload || payload.phase !== prevPhase) nativeActionSent = null
      syncGameRunning()
      updateNativePrepDrawer()
      updateTopbarLiveChip()
      updateChrome()
    }),
    listen<RuntimeProgress>('runtime-progress', ({ payload }) => {
      runtimeProgress = payload
      updateTopbarLiveChip()
      if (tab === 'Runtimes') drawRuntimeProgress()
    }),
    listen<UpdateProgress>('update-progress', ({ payload }) => {
      updateProgress = payload
      drawUpdateUi()
    }),
    listen<DiscordRpcStatus>('discord-rpc-status', ({ payload }) => {
      discordStatus = payload
      updateDiscordStatusLine()
      if (payload.gameRunning !== gameRuns()) void lookForGame()
    }),
    listen<Playtime>('playtime-updated', ({ payload }) => {
      playtime = payload
      syncPlaytimeTicker()
      updatePlaytimeUi()
    }),
  ])

  void refreshDiscordStatus()

  applyThemeToDocument(config.theme)
  wireEvents()
  await applyUiScale()
  renderPane()
  void syncWindowMaxState()
  let resizeTimer = 0
  window.addEventListener('resize', () => {
    void syncWindowMaxState()
    // Auto follows once the window has its size, and not in steps while it is dragged.
    window.clearTimeout(resizeTimer)
    if (readUiScale() === 'auto') resizeTimer = window.setTimeout(() => void applyUiScale(), 150)
  })

  if (boot.notice) {
    setNotice(boot.notice + '\n' + boot.configPath, true)
  } else if (boot.failedVersion) {
    setNotice(t('TEQUILA v{0} did not start, so v{1} is back with its settings.', boot.failedVersion, boot.appVersion), true)
  }

  if (!notice && boot.leftClassic) {
    setNotice(CLASSIC_MIGRATION, false, [getLegacy])
  }

  void refreshReady()
  void refreshSettings()
  void refreshBindings()
  void loadPs5PresetValues()
  if (config.paths.larpExe) {
    whenIdle('runtimes', () => void refreshRuntimes(false))
    whenIdle('release-files', () => void completeRelease())
  }
  whenIdle('marketplace', () => void marketPage.start().catch(error => console.warn('Marketplace updates', error)))
  drawUpdateUi()
  if (GLASS) wireGlass()
  else initLiquidGlass()
  window.setTimeout(() => {
    whenIdle('update', () => void checkForUpdates(false))
  }, 1200)

  // First start: open PC Setup once so new users see the recommended fixes.
  let setupSeen = true
  try {
    setupSeen = localStorage.getItem('tequila.setupSeen') === '1'
    localStorage.setItem('tequila.setupSeen', '1')
  } catch {
    // No storage: skip the first-run jump.
  }
  void lookForNewNotes(!setupSeen)
  if (config.paths.larpExe) void modsPage.refresh()
  if (!GLASS && !setupSeen) selectTab('Setup')
  else whenIdle('setup', () => void refreshSetup())

  whenIdle('hardware', () => void detectHardware())
}

// The live game files are authoritative for the active profile. Capture them
// before leaving it, including changes made by F10 during the last session.
// (Not in it: the session journal and the Fast-Stream Cache, which are about this PC.)
const gameLaunchKeys = ["dsTriggerStyle","dsRoadFeel","triggerFullLeft","triggerFullRight","dsKnocks","dsCarFeel","scriptFixes","preinputPacing","amdAgs","fgWithOptiscaler","optiscalerF5","optiscalerFgInput","optiscalerFgOutput","console","resolution","display","skipIntro","fastStartup","streamBudget","cardBudget","keptMipsMb","amdFoliageFix","fineHair","rdna2ShadowFix","memoryGovernor","fsrFgMotion","waterSparkles","ultimateEdition","viceCityPack","dlssPreset","rrPreset","dlssInt8","rrWater","dlssInt8FgEngine","rt","rrForce","smoothTurns","fgFillGaps","mipBias","subrenderWorkers","cpuProfile","perfOverlay","hidePipelineBanner","trophies","trophySize","trophyPlace","trophyVolume","keyboardMouse","padMenu","padMenuChord","ultrawide","allowTearing","vsync","asyncCompute","weatherFix","steadyLight","debugVars","rtFarObjects","consoleDetail","sharpShadows","dsTriggers","dsTriggerStrength","dsLightbar","xboxLed","xboxTriggers","dsHaptics","dsSpeaker","dsPhoneCalls","dsPs5Feel","dsHapticsGainDb","dsSpeakerGainDb","dsHapticsLog","dstorageCacheGb","useMfgUnlocker","xemfgStandalone","fgBeforeXemfg","optiscalerXefg","optiscalerXefgMultiplier","fgCamera","frameCap","fogFilter"] as const
const bindingKeys = ['sensitivity','nativeAim','aimSensitivity','invertY','menuMouse','prompts','keyboardDriving','vehicleAutoCenter','nativeActions','wheelWeaponSwitch','sprintMode','keys'] as const
type GameProfile = { name:string; launch:Partial<LaunchOptions>; game:Values; keys:Partial<Bindings> }
type ProfileLibrary = { selected:number; items:GameProfile[] }
function profileStorage() { return 'glass.profiles.v1.'+config.paths.dataDir.toLowerCase() }
function library():ProfileLibrary {
  const stored = JSON.parse(localStorage.getItem(profileStorage()) || 'null')
  if (stored?.items?.[stored.selected]) return stored
  return { selected:0, items:[{name:'Default',launch:{},game:{},keys:{}}] }
}
function activeName(){return library().items[library().selected].name}
function profileTrigger(play=false) {
  return '<button class="profile-button" data-glass="profiles" aria-haspopup="dialog" title="Manage settings profiles">'+(play?I('cube'):'<span>Profile</span>')+'<strong>'+esc(activeName())+'</strong>'+I('down')+'</button>'
}
function deviceCard(){
  return '<div class="device-id">'+I('gpu')+'<div><strong>'+esc(compactGpuName(hardware?.gpu)||'Graphics adapter')+'</strong><small>'+captionHtml(['Native renderer',hardware?.vramBytes?Math.round(hardware.vramBytes/2**30)+' GB':'']).replaceAll('  ',' ')+'</small></div></div>'
}
function refreshOverview(){
  const target=el('play-setup-state')
  if(!target)return
  const n=setupChecks.filter(c=>['bad','warn'].includes(c.status)).length
  target.textContent=setupChecks.length?(n?n+' recommendation'+(n===1?'':'s'):'All checks passed'):'View checks'
  const shader=el('play-shader-state')
  if(shader)shader.textContent=process?.active&&process.kind==='shaders'?'Preparing shaders':nativeState?.pipelineBytes?formatBytes(nativeState.pipelineBytes)+' of pipelines':'View log'
}
function pickGame<T extends object>(obj:T,keys:readonly (keyof T)[]) {
  return Object.fromEntries(keys.filter(k=>Object.hasOwn(obj,k)).map(k=>[k,obj[k]])) as Partial<T>
}
function captureGame(name:string,game:Values,bindings:Bindings):GameProfile {
  return {name, launch:pickGame(config.launch,gameLaunchKeys),
    game:Object.fromEntries([...definitions.keys()].filter(k=>!definitions.get(k)?.launchOnly && k!=='screenshot_folder').map(k=>[k,game[k]??'default'])),
    keys:pickGame(bindings,bindingKeys)}
}
/** What went wrong, without the word Error in front: so the catalogs know it. */
function plainError(error:unknown){return error instanceof Error?error.message:String(error)}
async function openProfiles() {
  if(presetDisabled() || outsideGame) return setNotice('Close the game and set a data directory before switching profiles.')
  if(bindingsLoading || savingCount) return setNotice('Saving game settings. Try again in a moment.')
  const box=document.createElement('dialog')
  box.className='glass-dialog game-profiles'
  document.body.append(box)
  box.addEventListener('close',()=>box.remove())
  let locked=true
  box.oncancel=e=>{if(locked)e.preventDefault()}
  box.onclick=e=>{if(!locked && e.target===box){const r=box.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)box.close()}}
  box.textContent='Reading game settings…'
  box.showModal()
  try {
    if(!await flushSettingWrites()) throw Error('Could not save your current game settings.')
    await configQueue
    if(bindingsSaveTimer!==undefined){clearTimeout(bindingsSaveTimer);bindingsSaveTimer=undefined;if(bindingsState)await invoke('save_bindings',{bindingsPath:config.paths.bindings,gameDir:config.paths.gameDir,bindings:bindingsState})}
    const dataDir=config.paths.dataDir
    const paths={bindingsPath:config.paths.bindings,gameDir:config.paths.gameDir}
    let game=await invoke<Values>('load_settings',{dataDir})
    let binds=(await invoke<BindingsPayload>('load_bindings',paths)).bindings
    const lib=library()
    let active=captureGame(lib.items[lib.selected].name,game,binds)
    lib.items[lib.selected]=active
    function storeLibrary(){localStorage.setItem(profileStorage(),JSON.stringify(lib))}
    storeLibrary()
    locked=false
    const buttons='<button type="button" class="btn sm" data-op="copy">Duplicate</button><button type="button" class="btn sm" data-op="share">Share</button><button type="button" class="btn sm" data-op="import">Import</button>'
    function show(message=''){
      box.innerHTML='<header><h2>Game profiles</h2><button class="btn sm" data-op="new">+ New profile</button></header><p>Graphics, AMD fixes, controls, sound and debug variables follow the profile.</p><div class="game-list">'+
        lib.items.map((p,i)=>'<div class="profile-row"><button type="button" data-edit-name="'+i+'" aria-label="Edit profile name, '+esc(p.name)+'">'+esc(p.name)+'</button><button type="button" data-profile-id="'+i+'" aria-label="Select profile '+esc(p.name)+'" aria-pressed="'+(i===lib.selected)+'"><span>'+esc([p.launch.resolution,p.game.upscaler].filter(x=>x&&x!=='default').join(' · '))+'</span></button></div>').join('')+
        '</div><footer>'+buttons+(lib.items.length>1?'<button class="btn sm" data-op="delete">Delete</button>':'')+'<button class="btn primary sm" data-op="done">Done</button></footer><p role="status" aria-live="polite"></p>'
      status(message)
      box.querySelector('[aria-pressed=true]')?.parentElement?.scrollIntoView({block:'nearest'})
    }
    function editName(button:HTMLButtonElement){
      const index=Number(button.dataset.editName)
      const item=lib.items[index]
      const old=item.name
      const input=document.createElement('input')
      input.className='profile-name-input'
      input.type='text'
      input.autocomplete='off'
      input.maxLength=40
      input.value=old
      input.setAttribute('aria-label','Profile name')
      status('')
      button.replaceWith(input)
      const measure=document.createElement('span')
      measure.className='profile-name-measure'
      measure.setAttribute('aria-hidden','true')
      input.parentElement!.append(measure)
      const fitName=()=>{
        measure.textContent=input.value
        input.style.width=Math.max(16,measure.offsetWidth+6)+'px'
      }
      fitName()
      input.addEventListener('input',fitName)
      input.addEventListener('keydown',e=>{
        e.stopPropagation()
        if(e.isComposing || (e.key!=='Enter'&&e.key!=='Escape'))return
        e.preventDefault()
        if(e.key==='Escape')input.value=old
        input.blur()
        button.focus({preventScroll:true})
      })
      input.addEventListener('blur',()=>{
        const name=input.value.trim()
        if(!name||lib.items.some((p,i)=>i!==index&&p.name.toLowerCase()===name.toLowerCase())){
          status('Enter a unique, non-empty name.')
        }else if(name!==old){
          item.name=name
          try{storeLibrary()}catch(error){item.name=old;status(plainError(error))}
        }
        button.textContent=item.name
        button.setAttribute('aria-label','Edit profile name, '+item.name)
        measure.remove()
        input.replaceWith(button)
        button.nextElementSibling?.setAttribute('aria-label','Select profile '+item.name)
        if(index===lib.selected)updateLabel()
      },{once:true})
      input.focus({preventScroll:true})
      input.select()
    }
    function status(message:string){
      box.querySelector('[role=status]')!.textContent=message
    }
    async function transfer(op:'share'|'import'){
      locked=true
      try{
        status('')
        if(op==='share'){
          await invoke('share_game_profile',{profile:active})
          status('Copied “'+active.name+'” as a JSON file. Paste it into a chat or folder.')
          return
        }
        const path=await open({title:'Import a game profile or Tequila settings',multiple:false,filters:[{name:'Tequila profiles and settings',extensions:['json']}]})
        if(!path)return
        const data=await invoke<GameProfile>('read_game_profile',{path,current:active})
        const stem=Array.from(data.name.trim()||'Imported').slice(0,40).join('')
        let name=stem
        for(let i=2;lib.items.some(p=>p.name.toLowerCase()===name.toLowerCase());i++){
          const suffix=' ('+i+')'
          name=stem.slice(0,40-suffix.length).trimEnd()+suffix
        }
        lib.items.push({name,launch:pickGame(data.launch,gameLaunchKeys),game:pickGame(data.game,Object.keys(active.game)) as Values,keys:pickGame(data.keys,bindingKeys)})
        try{storeLibrary()}catch(error){lib.items.pop();throw error}
        show('Imported “'+name+'”. Select it to apply.')
        box.querySelector('.game-list .profile-row:last-child')?.scrollIntoView({block:'nearest'})
      }catch(error){status(plainError(error))}
      finally{locked=false}
    }
    function updateLabel(){
      for(const b of document.querySelectorAll<HTMLElement>('.profile-button strong')) b.textContent=lib.items[lib.selected].name
    }
    function finish(){box.close();updateLabel()}
    async function apply(at:number,stay=false){
      if(at===lib.selected){if(!stay)finish();return}
      const previous=lib.selected
      if(presetDisabled()||outsideGame||dataDir!==config.paths.dataDir)throw Error('Game settings are busy.')
      locked=true
      box.inert=true
      const next=lib.items[at]
      const saved=config.launch
      const patch=Object.fromEntries(Object.keys(active.game).filter(k=>next.game[k]!==undefined&&next.game[k]!==active.game[k]).map(k=>[k,next.game[k]]))
      const undo=Object.fromEntries(Object.keys(patch).map(k=>[k,active.game[k]]))
      const bindings={...binds,...pickGame(next.keys,bindingKeys)}
      const changedKeys=JSON.stringify(bindings)!==JSON.stringify(binds)
      let wroteGame=false,wroteKeys=false,wroteConfig=false
      ++settingsRequest
      try{
        const launch={...saved,...pickGame(next.launch,gameLaunchKeys)}
        if(Object.keys(patch).length){values=await invoke<Values>('save_settings',{dataDir,changes:patch});wroteGame=true}
        else values=game
        if(changedKeys){bindingsState=(await invoke<BindingsPayload>('save_bindings',{...paths,bindings})).bindings;wroteKeys=true}
        else bindingsState=binds
        config.launch=launch
        await saveConfig()
        wroteConfig=true
        lib.selected=at
        storeLibrary()
      }catch(err){
        lib.selected=previous
        config.launch=saved
        bindingsState=binds
        values=game
        const rollback:Promise<unknown>[]=[]
        if(wroteGame)rollback.push(invoke('save_settings',{dataDir,changes:undo}))
        if(wroteKeys)rollback.push(invoke('save_bindings',{...paths,bindings:binds}))
        if(wroteConfig)rollback.push(saveConfig())
        if((await Promise.allSettled(rollback)).some(r=>r.status==='rejected'))throw Error('Profile switch failed. Check settings.ini and bindings.ini before playing.')
        throw err
      }
      if(stay){
        game=values
        binds=bindingsState!
        active=captureGame(next.name,game,binds)
        lib.items[at]=active
        locked=false
        box.inert=false
        show()
      }else finish()
      settleFrameCounts()
      settingsSearch.stale()
      renderPane()
      void refreshSettings()
      void refreshMfgStatus()
      scheduleSetupRefresh()
      setNotice('Game profile applied · '+next.name)
    }
    function fail(error:unknown){box.close();setNotice(plainError(error),true)}
    box.addEventListener('click',event=>{
      const b=(event.target as Element).closest('button')
      if(!b||locked||b.form&&b.type==='submit')return
      if(b.dataset.editName!=null){editName(b);return}
      const op=b.dataset.op
      if(b.dataset.profileId!=null){void apply(Number(b.dataset.profileId),true).catch(fail);return}
      if(op==='import'||op==='share'){void transfer(op);return}
      if(op==='done'){finish();return}
      if(op==='back'){show();return}
      if(!op)return
      const deleting=op==='delete'
      const caption=deleting?'Delete '+esc(active.name)+'?':op==='copy'?'Duplicate profile':'New game profile'
      box.innerHTML='<form><h2>'+caption+'</h2>'+(deleting?'<p>Switch to another profile and remove this one?</p>':'<input class="input" placeholder="Profile name" aria-label="Profile name" maxlength="40" required>')+'<p role="alert"></p><footer><button type="button" class="btn" data-op="back">Cancel</button><button class="btn primary">'+(deleting?'Delete':'Save')+'</button></footer></form>'
      const field=box.querySelector('input')
      if(field){field.value=op==='copy'?active.name+' copy':'';field.select();field.focus()}
      box.querySelector('form')!.onsubmit=e=>{
        e.preventDefault()
        try{
          if(deleting){
            const old=lib.selected
            const target=old===0?1:0
            void apply(target).then(()=>{lib.items.splice(old,1);lib.selected=0;storeLibrary()}).catch(fail);return
          }
          const name=field!.value.trim()
          if(!name||lib.items.some(p=>p.name.toLowerCase()===name.toLowerCase())){box.querySelector('[role=alert]')!.textContent='Enter a unique name.';return}
          const copy=structuredClone(active)
          copy.name=name
          if(op==='new'){copy.launch=pickGame(boot.defaultLaunch,gameLaunchKeys);copy.game=Object.fromEntries(Object.keys(active.game).map(k=>[k,'default']))}
          void apply(lib.items.push(copy)-1).catch(fail)
        }catch(error){fail(error)}
      }
    })
    show()
  }catch(error){box.close();setNotice(plainError(error),true)}
}
const favorites = new Set<string>(JSON.parse(localStorage.getItem('glass.quick') || '["resolution","console","upscaler","frame_generation","frame_rate"]'))
// Old favorites can include rows that no longer exist. They must not count towards the pin limit.
for (const key of ['engine', 'texturePolicy', 'quadPrewarm', 'rainBarriers', 'lazyPipelines', 'prepareMode', 'shaderReplace', 'rr_mode']) favorites.delete(key)
function quickField(k:string){
  if(k==='frame_generation'&&tab==='Play'){
    // (In the settings the mode above it says what the multiplier is for, and has the Off.)
    const now=settingValue(k)
    return '<div class="setting-row" data-row-key="frame_generation"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Frame generation</span></div></div><div class="setting-control-cell">'+renderSegmentedHtml('setting',k,now,frameGenerationOptions())+'</div></div>'
  }
  if(k==='display')return renderDisplaySelectorRow()
  if(k==='renderScale')return renderRenderScaleRow(getFieldDimState('upscaler_mode'))
  if(k==='padMenuChord')return renderPadChordRow()
  return renderFieldByKey(k)
}
function groupRows(name:string,keys:string[]){
  const rows=keys.map(quickField).join('')
  return '<div class="adv-section"><h3 class="adv-section-title">'+esc(name)+'</h3><div class="flat-rows">'+(rows||'<p class="empty-state">No changes yet.</p>')+'</div></div>'
}
/** What quickField can draw: not the rows of OptiScaler's own file, for one. */
function canPin(key:string){
  if(['showPlaytime','allowDevUpdates','mfgUnlocker'].includes(key))return false
  return definitions.has(key)||launchFields.some(f=>f.key===key)||
    ['aspectRatio','fgMaker','fastStreamDir','fastStreamCache','display','renderScale','padMenuChord'].includes(key)
}
function addStars(host:HTMLElement){
  for(const row of host.querySelectorAll<HTMLElement>('[data-row-key]')){
    const key=row.dataset.rowKey!
    if(!canPin(key)||row.querySelector('.star-pin'))continue
    const label=row.querySelector('.setting-label')
    if(!label)continue
    const on=favorites.has(key)
    const hint=(on?'Remove from':'Add to')+' Quick settings'
    label.insertAdjacentHTML('afterend','<button type="button" class="star-pin" aria-label="'+hint+'" title="'+hint+'" data-pin="'+esc(key)+'" aria-pressed="'+on+'"><svg viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"><path d="M12 2.7 14.94 8.66 21.5 9.62 16.75 14.25 17.87 20.8 12 17.7 6.13 20.8 7.25 14.25 2.5 9.62 9.06 8.66Z"/></svg></button>')
  }
}
function sideTree(){
  const heads:Values={graphics:'Graphics',interface:'Game',launcher:'System'}
  const symbols:Record<SettingsTab,string>={modified:'edit',graphics:'screen',upscaling:'scale',framegen:'chip',raytracing:'rays',hdrfx:'sun',world:'world',
    interface:'hud',sound:'sound',keybinds:'keys',launcher:'launcher',game:'folder',advanced:'settings',debug:'console'}
  return [{id:'modified' as SettingsTab,label:'Modified'},...settingsTabs].map(({id,label})=>
    (heads[id]?'<h4>'+heads[id]+'</h4>':'')+'<button class="tree-button" data-settings-tab="'+id+'" aria-selected="'+(settingsTab===id)+'"><span aria-hidden="true">'+I(symbols[id])+'</span>'+esc(label)+'</button><div class="subtree" id="tree-'+id+'"><div></div></div>').join('')
}
function previewScaleCaption(mode: string) {
  const caption=el('glass-count')
  if(!caption || settingsTab!=='upscaling' || search.trim())return
  const {sizes}=renderScaleReadout(mode)
  const [drawn,output]=sizes.split(' → ')
  const fg=settingValue('frame_generation')
  const description=fg==='off'||fg==='default'?'Frame generation off':formatChoiceLabel(fg)+' frame generation'
  caption.innerHTML=(output?esc(drawn.replace('×',' × '))+' '+I('arrowRight')+' <strong>'+esc(output.replace('×',' × '))+'</strong> <em>·</em> ':'')+'<span>'+esc(description)+'</span>'
}
function decorateSettings(host:HTMLElement){
  addStars(host)
  const scroll=el('glass-scroll')!,tree=el('tree-'+settingsTab)!
  const heads=[...host.querySelectorAll<HTMLElement>('.adv-section-title')].filter(h=>!h.closest('details:not([open])'))
  const buttons=heads.map((h,i)=>'<button data-group="'+i+'">'+esc(h.textContent!.trim())+'</button>').join('')
  if(tree.firstElementChild!.innerHTML!==buttons)tree.firstElementChild!.innerHTML=buttons
  const heading=el('glass-section')!
  const changed=heading.dataset.section!==settingsTab
  heading.dataset.section=settingsTab
  heading.textContent=search.trim()?'Search results':settingsTabs.find(a=>a.id===settingsTab)?.label||'Modified'
  const count=host.querySelectorAll('.setting-row').length
  el('glass-count')!.innerHTML=captionHtml([count?count+(count===1?' setting':' settings'):'',heads.length?heads.length+(heads.length===1?' group':' groups'):''])
  previewScaleCaption(settingValue('upscaler_mode'))
  if(changed){
    scroll.scrollTop=0
    tree.previousElementSibling?.scrollIntoView({block:'nearest'})
    if (heading.dataset.entered) fadeIn(host)
    heading.dataset.entered='true'
  }
  const names=[...tree.querySelectorAll('button')]
  let frame=0,last=-1
  const sync=()=>{
    frame=0
    if(!heads.length||!scroll.isConnected)return
    const start=scroll.getBoundingClientRect().top+48
    let at=0
    for(let i=1;i<heads.length;i++)if(heads[i].getBoundingClientRect().top<=start)at=i
    if(scroll.scrollTop>1&&scroll.scrollHeight-scroll.clientHeight-scroll.scrollTop<3)at=heads.length-1
    if(last===at)return
    names.forEach((b,i)=>{b.classList.toggle('current',i===at);heads[i].classList.toggle('current',i===at)})
    tree.style.setProperty('--pin',names[at].offsetTop+names[at].offsetHeight/2-9+'px')
    last=at
  }
  scroll.onscroll=()=>{if(!frame)frame=requestAnimationFrame(sync)}
  tree.onclick=e=>{
    const button=(e.target as Element).closest('button')
    if(!button)return
    const h=heads[Number(button.dataset.group)]
    const target=h.getBoundingClientRect().top-scroll.getBoundingClientRect().top+scroll.scrollTop-10
    scroll.scrollTo({top:target,behavior:glassSpeed()?'smooth':'instant'})
    const card=h.parentElement?.querySelector<HTMLElement>('.flat-rows')||h.parentElement
    if(card && glassSpeed() && !matchMedia('(prefers-reduced-motion: reduce)').matches){
      card.getAnimations().filter(a=>a.id==='group-pulse').forEach(a=>a.cancel())
      const shadow=getComputedStyle(card).boxShadow
      const base=shadow==='none'?'':shadow+', '
      const clear=base+'inset 0 0 0 0 transparent, inset 0 0 18px transparent'
      const lit=base+'inset 0 0 0 2px var(--accent), inset 0 0 18px color-mix(in srgb,var(--accent) 32%,transparent)'
      card.animate([{boxShadow:clear},{boxShadow:lit,offset:.46},{boxShadow:clear}],{duration:760,id:'group-pulse'})
    }
  }
  requestAnimationFrame(sync)
}
function glassSpeed(){return Number(localStorage.getItem('glass.speed')??50)}
function fadeIn(target:HTMLElement){
  target.getAnimations().filter(a=>a.id==='glass-enter').forEach(a=>a.cancel())
  if(glassSpeed()&&!matchMedia('(prefers-reduced-motion: reduce)').matches)target.animate([{translate:'0 -5px'},{translate:'none'}],{duration:300-glassSpeed()*2.1,easing:'ease-out',id:'glass-enter'})
}
function animatePane(){const pane=el('pane');if(pane)fadeIn(pane)}
function homeChecks(){
  const checks=setupChecks.filter(c=>['bad','warn'].includes(c.status))
  const caption=setupChecks.length?checks.length+' recommendation'+(checks.length===1?'':'s'):'PC Setup'
  return '<div class="cardTop"><h2>'+caption+'</h2><small>'+esc(compactGpuName(hardware?.gpu)||'')+'</small></div>'+
    (checks.length?checks.slice(0,2).map(c=>'<div class="tip">'+I(c.id==='gpu'?'gpu':'setup')+'<div><strong>'+esc(c.title)+'</strong><p>'+esc(c.detail)+'</p></div></div>').join(''):
    '<p>'+(setupChecks.length?'All recommended checks have passed.':'Open PC Setup to check this PC.')+'</p>')+
    '<button class="textlink" data-tab="Setup">'+I('arrowRight')+(checks.length?'Review recommendations':'View checks')+'</button>'
}
/** The first points of the notes of this version. */
function newsHtml(){
  const all=changelog.replaceAll('\r','').split(/^## /m).slice(1)
  const own=all.find(part=>part.startsWith('v'+boot.appVersion+' '))??all[0]
  const plain=(text:string)=>text.replace(/,?\s*`[^`]*#\d+`/g,'').replace(/\(\s*\)/g,'').replace(/\*\*|`/g,'').trim()
  const points=[...own.matchAll(/^- \*\*(.+?)\*\*\s*(.*)$/gm)].slice(0,3).map(m=>
    '<li><strong>'+esc(plain(m[1]).replace(/[:.]$/,''))+'</strong><p>'+esc(plain(m[2]).split(/(?<=\.)\s/)[0].replace(/^./,c=>c.toUpperCase()))+'</p></li>')
  const date=/^\S+ \((\d{4}-\d\d-\d\d)\)/.exec(own)?.[1]
  return '<div class="cardTop" data-no-i18n><h2>'+esc(own.split(/\s/)[0])+'</h2>'+(date?'<time>'+date+'</time>':'')+'</div><ul class="highlights" data-no-i18n>'+points.join('')+'</ul>'
}
function glassHome(){
  const link=(key:string,icon:string,label:string)=>'<button class="community" data-action="open-link" data-link="'+key+'">'+I(icon)+label+'<span aria-hidden="true">↗</span></button>'
  const presets=PALETTE_PRESETS.map(p=>{
    const t=p.tokens
    return '<button class="theme-chip" data-preset="'+esc(p.id)+'" aria-pressed="'+(p.id===detectActivePreset(config.theme))+'"><span style="background:linear-gradient(125deg,'+t.bg+' 42%,'+t.accent+' 43% 68%,'+t.ok+' 69%)"></span>'+esc(p.name)+'</button>'
  }).join('')
  return `<article class="welcome frost landing"><div class="chromeLogo"><img src="${tequilaLogoUrl}" draggable="false" alt="Tequila"></div>
  <div class="homeLinks"><button class="start" data-tab="Play">${I('play')}Go to Play</button>${link('fluxer','chat','Fluxer')}<button class="community donate" data-action="open-link" data-link="bmc" title="Donate — buymeacoffee.com/recompdev">${I('heart')}Donate<span aria-hidden="true">↗</span></button></div></article>
  ${updateBannerHtml}
  <div class="homeGrid"><section><h3>Changelog</h3><article class="panel homeCard">
  ${newsHtml()}
  <div class="historyLinks"><button class="textlink" data-glass="history">All release notes ${I('arrowRight')}</button></div></article></section>
  <div><section><h3>PC Setup</h3><article class="panel homeCard" id="home-checks">${homeChecks()}</article></section>
  <section><h3>Appearance</h3><article class="panel homeCard"><div class="presets">${presets}</div><button class="textlink" data-glass="studio">${I('edit')} Palette Studio</button></article></section></div></div>`
}

const platformNames:Values={AMD:'AMD Radeon', Intel:'Intel', NVIDIA:'NVIDIA RTX', Core:'Core components', Tools:'Tools & compatibility'}
function runtimeGroup(id:string){
  if(/fsr|fidelity|amd/.test(id))return 'AMD'
  if(/xess|xefg/.test(id)&&!id.includes('dlss'))return 'Intel'
  if(/dlss|streamline|nvidia/.test(id)&&!id.includes('to-'))return 'NVIDIA'
  return ['sdl','agility'].includes(id)?'Core':'Tools'
}
const rails:Record<string,string[][]>={
  Setup:[['Overview','setup'],['Recommended','spark'],['Passed','check'],['Info','info']],
  Runtimes:[['All runtimes','runtimes'],['Installed','shieldCheck'],['Available','download'],['AMD','amd'],['NVIDIA','gpu'],['Intel','chip'],['Core components','cube'],['Tools','settings']],
  Mods:[['My mods','mods']],
  Marketplace:[['Browse all','market'],['Installed','check'],['Updates','refresh'],['Manage sources','folder']],
  Trophies:[['All trophies','trophies'],['Unlocked','shieldCheck'],['Locked','dot']],
  Console:[['All events','console'],['Game','play'],['Shaders','shaders'],['Launcher','screen'],['Runtimes','runtimes']]
}
const filters:Record<string,{index:number,query:string}>={}
/** `parts` stand side by side. Each has an element of its own, so that it is translated by itself. */
function captionHtml(parts:string[]){
  return parts.filter(Boolean).map(part=>'<span>'+esc(part)+'</span>').join('  ·  ')
}
function pageHeading(title:string,parts:string[]){
  return '<header class="glass-title"><div><h2>'+esc(title)+'</h2><small>'+captionHtml(parts)+'</small></div></header>'
}
function disclosure(label:string,content:Element){
  const fold=document.createElement('details')
  fold.className='card utility-fold'
  fold.innerHTML='<summary>'+I('right')+esc(label)+'</summary>'
  content.replaceWith(fold)
  fold.append(content)
  return fold
}
function decoratePane(pane:HTMLElement){
  if(tab==='Play'&&el('quick-graphics-body'))addStars(el('quick-graphics-body')!)
  const page=tab, labels=rails[page]
  const main=pane.firstElementChild as HTMLElement
  if(!labels||!main)return
  main.classList.add('glass-scroll','preview-page')
  const title=page==='Setup'?'PC Setup':page
  const state=filters[page]??={index:0,query:''}
  const all=<T extends HTMLElement=HTMLElement>(s:string)=>Array.from(main.querySelectorAll<T>(s))
  const one=(s:string)=>main.querySelector<HTMLElement>(s)
  const count=setupChecks.filter(c=>['bad','warn'].includes(c.status)).length
  const device=compactGpuName(hardware?.gpu)||'Graphics adapter'
  const runtimes=all('#runtime-list .runtime-row')
  const installed=(r:Element)=>!!r.querySelector('.verify-badge:is([data-status=Verified],[data-status=Installed])')
  const platform=['','','','AMD','NVIDIA','Intel','Core','Tools']
  const totals=labels.map((_,i)=>runtimes.filter(r=>i===0||(i===1?installed(r):i===2?!installed(r):r.closest('[data-platform]')?.getAttribute('data-platform')===platform[i])).length)
  const heading=(name:string,...parts:string[])=>main.insertAdjacentHTML('afterbegin',pageHeading(name,parts))
  if(page==='Setup'||page==='Runtimes'){
    const top=one('.runtimes-header-bar')!
    top.className='view-tools'
    const tools=one('.runtimes-top-actions')!
    const copy=one('[data-action="copy-runtime-dir"]')
    if(copy){copy.classList.remove('icon-only');copy.append('Copy path');tools.insertBefore(copy,tools.lastElementChild)}
    top.replaceChildren(tools)
    if(page==='Setup'){
      heading('PC setup',device,setupLoading?'Checking…':setupChecks.length?count+' to look at':'Not checked')
      top.insertAdjacentHTML('afterbegin','<span>'+I('gpu')+' '+esc(device)+'</span>')
      const headers=all(':scope > .runtimes-header-bar')
      const files=document.createElement('section')
      files.className='card migrations'
      if(headers.length){
        headers[0].before(files)
        files.insertAdjacentHTML('beforebegin','<h3 class="adv-section-title">Files & migration</h3>')
      }
      for(const h of headers){
        const body=h.nextElementSibling
        if(!body?.matches('.card'))continue
        const part=document.createElement('details')
        const summary=document.createElement('summary')
        summary.innerHTML=I('right')
        h.className='file-heading'
        summary.append(h)
        body.classList.remove('card')
        body.classList.add('file-body')
        part.append(summary,body)
        files.append(part)
        if(body.querySelector('[aria-live],.error')||body.querySelector('input:focus'))part.open=true
      }
    }else{
      heading('All runtimes',totals[1]+' installed',totals[2]+' available')
      for(const row of runtimes){
        const info=row.querySelector('.runtime-info')!
        const actions=row.querySelector('.runtime-actions')!
        const btn=document.createElement('button')
        btn.className='reveal-runtime';btn.innerHTML=I('right')
        btn.title='Show runtime details'
        btn.setAttribute('aria-expanded','false')
        btn.onclick=()=>btn.setAttribute('aria-expanded',String(row.classList.toggle('expanded')))
        info.addEventListener('click',e=>{if(!(e.target as Element).closest('a,button,input'))btn.click()})
        info.before(btn)
        const extras=document.createElement('div')
        extras.className='runtime-extras'
        for(const node of row.querySelectorAll('.runtime-files-note,[data-runtime=import],[data-open-runtime-folder]'))extras.append(node)
        if(extras.childElementCount)actions.after(extras)
      }
    }
  }
  if(page==='Mods')heading('Mods',activeName(),...modsPage.summary().split(' · '))
  if(page==='Marketplace'&&!one('.market-welcome'))heading('Marketplace',activeName())
  if(page==='Trophies'){
    const progress=one('.trophies-bar')
    const got=Number(progress?.getAttribute('aria-valuenow')),total=Number(progress?.getAttribute('aria-valuemax'))
    heading('Trophies',trophiesPage.summary(),total?Math.round(got/total*100)+'% complete':'')
    const head=one('.trophies-head')
    if(head)disclosure('Trophy display',head)
    const buttons=all('[data-trophy-filter]')
    state.index=Math.max(0,buttons.findIndex(b=>b.getAttribute('aria-pressed')==='true'))
    one('.trophies-grid')?.insertAdjacentHTML('beforebegin','<h3 class="adv-section-title">'+labels[state.index][0]+'</h3>')
  }
  if(page==='Console'){
    heading('Console',logLines.length+' events')
    const clear=one('[data-action="clear-logs"]')
    if(clear){clear.innerHTML=I('clearShaders')+'Clear log';one('.sectionbar')?.append(clear)}
  }
  const sidebar=document.createElement('aside')
  sidebar.className='glass-side filter-side'
  const jump=page==='Mods'?'Marketplace':page==='Marketplace'?'Mods':''
  const find='Search '+(page==='Setup'?'PC setup':title.toLowerCase())
  sidebar.innerHTML='<h2>'+title+'</h2><label class="rail-search">'+I('search')+'<input type="search" aria-label="'+find+'" placeholder="'+find+'"><kbd>/</kbd></label><nav class="glass-tree">'+
    labels.map(([label,icon],i)=>(page==='Runtimes'&&i===3?'<h4>By platform</h4>':'')+'<button class="tree-button" data-rail="'+i+'"><span>'+I(icon)+'</span>'+label+(page==='Runtimes'?'<b>'+totals[i]+'</b>':'')+'</button>').join('')+
    (jump?'<h4>Library</h4><button class="tree-button" data-tab="'+jump+'"><span>'+I(jump==='Mods'?'mods':'market')+'</span>'+(jump==='Mods'?'My mods':'Browse marketplace')+'</button>':'')+'</nav>'+deviceCard()
  main.before(sidebar)
  const input=sidebar.querySelector('input')!
  if(page==='Mods')sidebar.querySelector('.rail-search')!.classList.add('filter-away')
  const original=page==='Marketplace'?main.querySelector<HTMLInputElement>('#market-search'):null
  if(original){
    original.closest('label,.market-search')?.classList.add('filter-away')
    state.query=original.value
  }
  input.value=state.query
  const none=document.createElement('p')
  none.className='empty-state'
  none.textContent='No matching items'
  const checkCard=page==='Setup'?one('[aria-label="PC checks"]'):null
  ;(checkCard||main).append(none)
  const apply=()=>{
    const n=state.index,q=state.query.trim().toLowerCase()
    sidebar.querySelectorAll('[data-rail]').forEach((b,i)=>b.setAttribute('aria-selected',String(n===i)))
    let seen=0,total=0
    const test=(e:HTMLElement,pass:boolean)=>{
      const show=pass&&(!q||e.textContent?.toLowerCase().includes(q))
      e.classList.toggle('filter-away',!show)
      if(show)seen++
      total++
    }
    if(page==='Setup'){
      for(const r of all('.setup-row'))test(r,[true,['bad','warn'].includes(r.dataset.status||''),r.dataset.status==='ok',r.dataset.status==='info'][n])
      none.textContent=q?'No checks match your search.':n===3?'No informational checks for this PC.':n===1?'No recommendations for this PC.':'No matching checks.'
      for(const r of all(':scope > :not(.glass-title,.view-tools,[aria-label="PC checks"],.empty-state)'))r.classList.toggle('filter-away',!!(n||q))
    }else if(page==='Runtimes'){
      one('.glass-title h2')!.textContent=q?'Search results':labels[n][0]
      for(const r of runtimes)test(r,n===0||(n===1?installed(r):n===2?!installed(r):r.closest<HTMLElement>('[data-platform]')?.dataset.platform===platform[n]))
      for(const group of all('[data-platform]'))group.hidden=!group.querySelector('.runtime-row:not(.filter-away)')
    }else if(page==='Trophies')for(const row of all('.trophy'))test(row,true)
    else if(page==='Console')for(const row of all('.log-row'))test(row,logMatch(row,n))
    none.hidden=!(total&&!seen)
    if(page==='Marketplace'&&!original){
      if(n||q){none.hidden=false;none.textContent='No mod sources added yet.'}
      one('.market-welcome')?.classList.toggle('filter-away',!!(n||q))
    }
  }
  input.oninput=()=>{
    state.query=input.value
    if(original&&original.value!==input.value){original.value=input.value;original.dispatchEvent(new Event('input',{bubbles:true}))}
    apply()
  }
  sidebar.onclick=e=>{
    const button=(e.target as Element).closest<HTMLElement>('[data-rail]')
    if(!button)return
    const n=Number(button.dataset.rail)
    if(page==='Marketplace'&&n===3){const b=document.createElement('button');b.dataset.market='sources';void marketPage.click(b);return}
    state.index=n
    input.value=''
    input.oninput!(new Event('input'))
    if(page==='Trophies')all('button[data-trophy-filter]')[n]?.click()
    if(page==='Marketplace'){
      const view=all('button[data-market=view]')[n]
      if(view)view.click()
      else if(n){none.hidden=false;none.textContent=n===1?'No installed marketplace mods.':'No updates available.'}
    }
    main.scrollTop=0
  }
  apply()
}
function logMatch(row:HTMLElement,n:number){
  return !n||(n<=2?row.dataset.category===(n===1?'game':'shaders'):n===3?row.dataset.source==='system':/runtime|dlss|fidelityfx|xess|streamline/i.test(row.textContent||''))
}
// Use the slider's existing input/change handlers for dragging and typing alike.
function editRangeValue(field:HTMLInputElement){
  const slider=field.parentElement?.querySelector<HTMLInputElement>('input[type=range]')
  if(!(slider instanceof HTMLInputElement)||slider.type!=='range'||slider.disabled)return
  const key=slider.dataset.slider
  // Several game sliders store a step index instead of the displayed value.
  const step=key==='upscaler_sharpening' ? 0.1 :
    key && ['audio_volume','neural_rendering_scale','yellow_filter','nr_intensity','nr_structure','nr_tone','nr_color_tone'].includes(key) ? 5 : 1
  const offset=key==='color_temperature' ? -100 : 0
  const start=key==='darkening_strength' && slider.valueAsNumber<0 ? '' :
    String(Number((slider.valueAsNumber*step+offset).toFixed(2)))
  const label=field.value
  let cancel=false,dirty=false
  field.style.width=field.offsetWidth+'px'
  field.value=start
  field.select()
  field.oninput=()=>{dirty=true}
  field.onkeydown=e=>{
    e.stopPropagation()
    if(e.isComposing || (e.key!=='Enter' && e.key!=='Escape'))return
    e.preventDefault()
    cancel=e.key==='Escape'
    field.blur()
  }
  field.onblur=()=>{
    field.onblur=field.oninput=field.onkeydown=null
    const text=field.value.trim().replace(/[°%]$/,'').trim().replace(',','.')
    field.style.removeProperty('width')
    field.value=label
    if(cancel||!dirty||slider.disabled||!/^[-+]?(?:\d+\.?\d*|\.\d+)$/.test(text))return
    const index=Math.round((Number(text)-offset)/step)
    const min=key==='darkening_strength'?0:Number(slider.min)
    slider.value=String(Math.max(min,Math.min(Number(slider.max),index)))
    slider.dispatchEvent(new Event('input',{bubbles:true}))
    slider.dispatchEvent(new Event('change',{bubbles:true}))
  }
}

function glassScale(current:string){
  const n=Math.round((current==='auto'?appliedZoom||1:Number(current))*100)
  return '<button class="btn sm" data-glass="auto" aria-pressed="'+(current==='auto')+'">Auto</button>'+range('scale',n,75,150,'Interface size')
}
function updateGlassRange(slider:HTMLInputElement){
  const track=slider.parentElement
  const readout=track?.nextElementSibling
  if(readout instanceof HTMLInputElement && document.activeElement!==readout)readout.value=slider.value+'%'
  track?.style.setProperty('--p',100*(slider.valueAsNumber-Number(slider.min))/(Number(slider.max)-Number(slider.min))+'%')
}
function range(key:string,n:number,min:number,max:number,name:string){
  return '<div class="g-range"><span class="rangeTrack" style="--p:'+100*(n-min)/(max-min)+'%"><input type="range" min="'+min+'" max="'+max+'" aria-label="'+name+'" value="'+n+'" data-glass-range="'+key+'"><i aria-hidden="true"></i></span><input type="text" data-range-value aria-label="'+name+'" inputmode="numeric" maxlength="8" value="'+n+'%"></div>'
}
function glassPreferences(motion=false){
  const row=(name:string,help:string,ctrl:string)=>'<div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">'+name+'</span></div><p class="setting-desc">'+help+'</p></div><div class="setting-control-cell">'+ctrl+'</div></div>'
  if(motion)return (
    row('Animation speed','Set to 0% to turn off interface animations.',range('speed',glassSpeed(),0,100,'Animation speed'))+
    row('Launcher intro','Play the logo animation on startup.','<label class="switch"><input id="glass-intro" type="checkbox" '+(localStorage.getItem('glass.intro')!=='0'?'checked':'')+'><span class="switch-track"></span></label>')+
    '')
  return '<div class="adv-section"><h3 class="adv-section-title">Wallpaper</h3><div class="flat-rows">'+
    row('Wallpaper','Choose a JPG, PNG, WebP or AVIF image up to 32 MB.','<input id="wall-file" type="file" accept="image/jpeg,image/png,image/webp,image/avif" hidden><button class="btn sm" data-glass="browse">Browse…</button><button class="btn sm" data-glass="default-wall">Default</button>')+
    row('Image fit','Fill crops the edges. Fit shows the entire picture.','<div class="segmented">'+['Fill','Fit'].map(name=>'<button class="seg-btn" data-wall-fit="'+name+'" aria-pressed="'+((localStorage.getItem('glass.fit')||'Fill')===name)+'">'+name+'</button>').join('')+'</div>')+
    row('Wallpaper dimming','Fade the wallpaper into the theme background.',range('dim',Number(localStorage.getItem('glass.dim')||0),0,100,'Wallpaper dimming'))+
    '</div></div>'
}
let objectUrl=''
async function wallpaper(file?:File|null){
  if(file){
    if(file.size>32*1024*1024||!['image/png','image/jpeg','image/webp','image/avif'].includes(file.type))throw Error('Choose a supported image up to 32 MB.')
    const image=await createImageBitmap(file);image.close()
  }
  const image=await new Promise<Blob|undefined>((resolve,reject)=>{
    const req=indexedDB.open('glass-wall',1)
    req.onupgradeneeded=()=>req.result.createObjectStore('images')
    req.onerror=()=>reject(req.error)
    req.onsuccess=()=>{
      const db=req.result,tx=db.transaction('images',file===undefined?'readonly':'readwrite'),images=tx.objectStore('images')
      if(file)images.put(file,'shared')
      if(file===null)images.delete('shared')
      const r=images.get('shared')
      tx.oncomplete=()=>{db.close();resolve(r.result)}
      tx.onabort=()=>{db.close();reject(tx.error)}
    }
  })
  if(objectUrl)URL.revokeObjectURL(objectUrl)
  objectUrl=image?URL.createObjectURL(image):''
  document.querySelector<HTMLElement>('.teq-cinema-stage')!.style.backgroundImage='url("'+(objectUrl||cinemaStageUrl)+'")'
  document.documentElement.classList.toggle('has-wall',!!image)
}
function glassParams(){
  const r=document.documentElement
  r.style.setProperty('--wall-fit',localStorage.getItem('glass.fit')==='Fit'?'contain':'cover')
  r.style.setProperty('--wall-alpha',String(1-Number(localStorage.getItem('glass.dim')||0)/100))
  r.style.setProperty('--ease-time',(310-2.5*glassSpeed())+'ms')
  r.classList.toggle('no-glass-motion',!glassSpeed())
}
function wireGlass(){
  for(const item of TABS) el('tab-'+item.id)?.setAttribute('aria-label',item.label)
  glassParams()
  void wallpaper().catch(e=>setNotice(plainError(e),true))
  app.addEventListener('click',e=>{
    const b=(e.target as Element).closest('button')
    if(!b)return
    if(b.dataset.pin){
      const k=b.dataset.pin
      if(favorites.has(k))favorites.delete(k);else favorites.add(k)
      localStorage.setItem('glass.quick',JSON.stringify([...favorites]))
      if(tab==='Play')updateQuickGraphics()
      else{
        b.setAttribute('aria-pressed',String(favorites.has(k)))
        b.title=(favorites.has(k)?'Remove from':'Add to')+' Quick settings'
        b.setAttribute('aria-label',b.title)
      }
    }
    if(b.dataset.wallFit){localStorage.setItem('glass.fit',b.dataset.wallFit);glassParams();b.parentElement?.querySelectorAll('button').forEach(x=>x.setAttribute('aria-pressed',String(b===x)))}
    switch(b.dataset.glass){
      case 'history':openNotes();break
      case 'studio':setPaletteOpen(true);break
      case 'profiles':void openProfiles().catch(error=>setNotice(plainError(error),true));break
      case 'browse':el('wall-file')?.click();break
      case 'default-wall':void wallpaper(null).catch(e=>setNotice(plainError(e),true));break
      case 'auto':writeUiScale('auto');void applyUiScale().then(()=>{if(tab==='Settings')drawSettingsTabContent()});break
    }
  })
  // Smooth taps and keyboard steps. During a drag, follow native input immediately.
  app.addEventListener('pointerdown',e=>{
   const input=e.target;
   if(!(input instanceof HTMLInputElement)||!input.matches('.rangeTrack input:enabled')||e.button!==0)return;
   const track=input.parentElement!;
   const controller=new AbortController(),options={signal:controller.signal};
   function end(ev:Event){
     if(ev instanceof PointerEvent&&ev.pointerId!==e.pointerId)return;
     track.classList.remove('dragging');controller.abort()
   }
   window.addEventListener('pointermove',ev=>{
     if(ev.pointerId===e.pointerId&&Math.abs(ev.clientX-e.clientX)>2)track.classList.add('dragging')
   },options);
   for(const type of ['pointerup','pointercancel','blur'])window.addEventListener(type,end,options)
  });
  app.addEventListener('focusin',e=>{
    if(e.target instanceof HTMLInputElement && e.target.hasAttribute('data-range-value'))editRangeValue(e.target)
  })
  app.addEventListener('input',e=>{
    const field=e.target as HTMLInputElement
    const key=field.dataset.glassRange
    if(!key)return
    updateGlassRange(field)
    if(key!=='scale'){localStorage.setItem('glass.'+key,field.value);glassParams()}
  })
  app.addEventListener('change',e=>{
    const field=e.target as HTMLInputElement
    if(field.id==='wall-file'&&field.files?.length)void wallpaper(field.files[0]).catch(e=>setNotice(plainError(e),true))
    if(field.id==='glass-intro')localStorage.setItem('glass.intro',field.checked?'1':'0')
    if(field.dataset.glassRange==='scale'){
      writeUiScale(String(field.valueAsNumber/100))
      field.closest('.setting-row')?.querySelector('button')?.setAttribute('aria-pressed','false')
      void applyUiScale()
    }
  })
  const halo=document.createElement('div'),tip=document.createElement('div')
  halo.id='glow-cursor';tip.id='glass-tip';tip.setAttribute('role','tooltip')
  document.body.append(halo,tip)
  let timer=0,frame=0,x=0,y=0
  function hide(){clearTimeout(timer);tip.hidden=true}
  hide()
  document.addEventListener('pointermove',e=>{
    x=e.clientX;y=e.clientY
    if(!frame)frame=requestAnimationFrame(()=>{frame=0;halo.style.transform='translate3d('+x+'px,'+y+'px,0)';halo.hidden=false})
  },{passive:true})
  document.addEventListener('pointerover',e=>{
    hide()
    const item=(e.target as Element).closest<HTMLElement>('[title],[data-glass-tip]')
    if(!item)return
    if(item.title){item.dataset.glassTip=item.title;item.removeAttribute('title')}
    timer=window.setTimeout(()=>{
      if(!item.isConnected||!item.matches(':hover'))return
      tip.textContent=item.dataset.glassTip||''
      tip.hidden=!tip.textContent
      tip.style.left=Math.max(10,Math.min(innerWidth-tip.offsetWidth-12,x+10))+'px'
      tip.style.top=(y+tip.offsetHeight+32>innerHeight?y-tip.offsetHeight-10:y+20)+'px'
    },480)
  },true)
  document.addEventListener('pointerdown',hide,true)
  document.addEventListener('scroll',hide,true)
  document.documentElement.addEventListener('pointerleave',()=>{hide();halo.hidden=true})
}

/* ============================================================================
 * The two looks: what both are made of
 * ============================================================================ */

/** What a tab's button tells of: packages that miss, checks to look at, updates of mods, a game that runs. */
function tabMarks(id: Tab): string {
  const pill = (name: string) => `<span class="nav-pill" id="nav-badge-${name}" hidden>0</span>`
  if (id === 'Runtimes') return pill('runtimes')
  if (id === 'Setup') return pill('setup')
  if (id === 'Marketplace') return pill('market')
  return id === 'Console' ? '<span class="dot live" id="nav-dot-console" hidden></span>' : ''
}

function livePanelHtml(): string {
  return `      <section class="live-panel" id="hero-telemetry" aria-label="Live game stats" hidden>
        <div class="live-stat">
          <span class="live-stat-label">Frame rate</span>
          <span class="live-stat-val" id="telemetry-fps">—</span>
        </div>
        <div class="live-stat">
          <span class="live-stat-label">Frame time</span>
          <span class="live-stat-val" id="telemetry-ms">—</span>
        </div>
        <div class="live-stat">
          <span class="live-stat-label">Playing since</span>
          <span class="live-stat-val" id="telemetry-since">—</span>
        </div>
        <div class="live-stat"${isPlaytimeVisible() ? '' : ' hidden'}>
          <span class="live-stat-label">Session</span>
          <span class="live-stat-val" id="telemetry-session" data-no-i18n>—</span>
        </div>
        <div class="live-stat"${isPlaytimeVisible() ? '' : ' hidden'}>
          <span class="live-stat-label">Total played</span>
          <span class="live-stat-val" id="telemetry-total-playtime" data-no-i18n>—</span>
        </div>
      </section>`
}

const shaderDrawerHtml = `        <div class="shader-drawer" id="shader-drawer" aria-label="Shader preparation" hidden>
          <div class="shader-drawer-top">
            <div class="shader-drawer-title">
              <span class="dot live"></span>
              <span>Preparing Shaders</span>
              <span class="shader-drawer-msg" id="shader-msg">Starting…</span>
            </div>
            <div class="shader-drawer-right">
              <span class="shader-pct" id="shader-pct">…</span>
              <button type="button" class="btn sm" id="shader-cancel" data-action="stop-process">Cancel</button>
            </div>
          </div>
          <div class="progress-track indeterminate" id="shader-track" role="progressbar" aria-label="Shader preparation progress">
            <div class="progress-fill" id="shader-fill"></div>
          </div>
          <dl class="shader-counters">
            <div class="shader-counter"><dt>Translated</dt><dd id="shader-c-translated">—</dd></div>
            <div class="shader-counter"><dt>Cached</dt><dd id="shader-c-cached">—</dd></div>
            <div class="shader-counter"><dt>Pipelines</dt><dd id="shader-c-pipelines">—</dd></div>
            <div class="shader-counter"><dt>Elapsed</dt><dd id="shader-c-elapsed">00:00</dd></div>
          </dl>
        </div>`

const nativePrepHtml = `        <div class="shader-drawer native-prep-drawer" id="native-prep-drawer" aria-label="Native preparation" hidden>
          <div class="shader-drawer-top">
            <div class="shader-drawer-title">
              <span class="dot live"></span>
              <span id="native-prep-title">Preparing the native version</span>
              <span class="shader-drawer-msg" id="native-prep-step">Starting…</span>
            </div>
            <div class="shader-drawer-right">
              <span class="shader-pct" id="native-prep-pct">…</span>
              <button type="button" class="btn sm primary" id="native-prep-play" data-action="native-play-now">Play now</button>
              <button type="button" class="btn sm" id="native-prep-cancel" data-action="native-cancel">Cancel</button>
            </div>
          </div>
          <p class="native-prep-about" id="native-prep-about" hidden></p>
          <div class="progress-track indeterminate" id="native-prep-track" role="progressbar" aria-label="Native preparation progress">
            <div class="progress-fill" id="native-prep-fill"></div>
          </div>
          <div class="native-prep-meta">
            <span class="native-prep-count" id="native-prep-count"></span>
            <span class="native-prep-doing" id="native-prep-doing" hidden></span>
          </div>
          <p class="native-prep-hint" id="native-prep-play-about" hidden></p>
        </div>`

function fastStreamHtml(): string {
  return `                  <div class="teq-fast-stream" id="hero-fast-stream" title="${FAST_STREAM_HINT}">
                    <span class="teq-fast-stream-head">
                      <span class="teq-fast-stream-label">Fast-Stream Cache</span>
                      <span class="teq-tip-badge" tabindex="0" aria-describedby="hero-fast-stream-tip">
                        <span aria-hidden="true">?</span>
                        <span class="teq-tip-popover" id="hero-fast-stream-tip" role="tooltip">${FAST_STREAM_HINT}</span>
                      </span>
                    </span>
                    <select id="hero-fast-stream-mode" class="teq-fast-stream-select" data-option="gdeflateCacheMode" aria-label="Fast-Stream Cache">
                      <option value="off">Off</option>
                      <option value="8gb">8 GB</option>
                      <option value="16gb">16 GB</option>
                      <option value="32gb">32 GB</option>
                      <option value="full">Full (~90 GB)</option>
                    </select>
                    <button type="button" class="btn sm teq-fast-stream-folder" id="hero-fast-stream-folder" data-pick="fastStreamDir" title="Choose SSD folder for Fast-Stream Cache" hidden>
                      ${icons.folder}<span id="hero-fast-stream-folder-label">Default SSD</span>
                    </button>
                    <button type="button" class="btn sm teq-fast-stream-folder" id="hero-fast-stream-prebuild" data-action="prebuild-fast-stream-ask" title="${PREBUILD_HINT}" hidden>
                      ${icons.shaders}<span>Pre-build Cache</span>
                    </button>
                  </div>`
}

function paletteDrawerHtml(): string {
  return `    <div class="drawer-backdrop" id="drawer-backdrop"></div>
    <aside class="palette-drawer" id="palette-drawer" role="dialog" aria-label="Palette Studio" aria-hidden="true">
      <div class="drawer-head">
        <span class="drawer-head-title">${icons.palette}<span>Palette Studio</span></span>
        <button type="button" class="btn sm icon-only ghost" data-action="close-palette" aria-label="Close Palette Studio">${icons.close}</button>
      </div>
      <div class="drawer-body" id="palette-drawer-body"></div>
      <div class="drawer-foot">
        <button type="button" class="btn sm" id="palette-reset-btn" data-action="palette-reset">Reset</button>
        <button type="button" class="btn sm primary" data-action="palette-copy">${icons.copy}<span>Copy CSS Tokens</span></button>
      </div>
    </aside>`
}

/** The page is loaded again for the other look: not while something runs or is being put in place. */
function lookLocked(): boolean {
  return gameRuns() || !!process?.active || runtimeBusy || updateInstalling
}

/** The button in the header and the row in Settings open and close together. */
function updateLookButtons(): void {
  const locked = lookLocked()
  for (const btn of document.querySelectorAll<HTMLButtonElement>('button[data-look]')) {
    btn.disabled = locked && btn.dataset.look !== look
  }
}

function renderLookRow(): string {
  const busy = lookLocked()
  return `<div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label" id="look-label">Launcher look</span></div>
            <p class="setting-desc">Classic is the look the launcher had before. Settings, mods and saves are the same in both. It cannot be changed while the game runs or something is being prepared.</p>
          </div>
          <div class="setting-control-cell">
            <div class="segmented" role="group" aria-labelledby="look-label">${LOOKS.map(([value, label]) =>
              `<button type="button" class="seg-btn" data-look="${value}" aria-pressed="${value === look}"${busy && value !== look ? ' disabled' : ''}>${label}</button>`).join('')}</div>
          </div>
        </div>`
}

/** Puts the page together again in the other look, once all that was changed is on the drive. */
async function switchLook(next: string): Promise<void> {
  if (next === look || !LOOKS.some(([value]) => value === next)) return
  if (lookLocked()) {
    setNotice('Close the game first. Then the look can be changed.')
    return
  }
  if (bindingsSaveTimer !== undefined) {
    window.clearTimeout(bindingsSaveTimer)
    bindingsSaveTimer = undefined
    await persistBindings('Saved')
  }
  if (!await flushSettingWrites()) {
    setNotice('Could not save your current game settings.', true)
    return
  }
  await configQueue
  chooseLook(next, logLines.slice(-2000))
  location.reload()
}

/* ============================================================================
 * The Classic look
 * ============================================================================ */

function classicQuickGraphics(): string {
  const up = settingValue('upscaler')
  const fg = settingValue('frame_generation')
  const fgOff = fg === 'default' || fg === 'off'
  const gen = settingValue('frame_generator')
  const mfg = fg === '3x' || fg === '4x' ? nativeMfg() : undefined

  const experimental = (key: string): string => rowHasAnr(key) ? ' <span class="exp-badge">Experimental</span>' : ''

  const row = (label: string, hint: string, control: string, badge = ''): string => `
      <div class="quick-item">
        <div class="quick-copy">
          <span class="quick-label">${label}</span>${badge}
          <small class="quick-hint">${hint}</small>
        </div>
        <div class="quick-pair">${control}</div>
      </div>`

  return `
    <div class="quick-grid">
      ${row(
        'Console profile',
        'Which Xbox the game runs as. Series S asks less of the GPU. PS5 Pro applies a tuned 60 FPS RTX preset. With 12 GB of VRAM or more it turns on Max Ray Tracing.',
        renderSegmentedHtml('option', 'console', activeConsolePreset(), [
          { value: 'series-s', label: 'Series S' },
          { value: 'series-x', label: 'Series X' },
        ]) + renderPs5ProPills(activeConsolePreset()),
      )}
      ${row('Resolution', 'Size of the game window.', renderResolutionSelectHtml('quick-resolution'))}
      ${row(
        'Upscaler',
        'Draws at a lower resolution and upscales the picture.',
        renderSegmentedHtml('setting', 'upscaler', up, anrChoices(segmentedTitleControls.upscaler)) +
          renderUpscalerModeSelectHtml('quick-upscaler-mode', up === 'off'),
        experimental('upscaler'),
      )}
      ${row(
        'Frame generation',
        !fgOff && gen === 'anr'
          ? 'ANR generates the extra frames, 2× to 6×.'
          : !fgOff && gen === 'xess' && !isIntelGpu()
          ? 'Intel XeSS runs at 2× on NVIDIA/AMD (3×/4× require Intel Arc).'
          : !fgOff && gen === 'fsr'
            ? 'AMD FSR inserts 1 generated frame (2×) on any GPU.'
            : xemfgCounts()
              ? xemfgCountText()
              : mfg
                ? nativeMfgTexts[mfg]
                : 'Inserts generated frames between rendered ones.',
        renderSegmentedHtml('setting', 'frame_generation', fg, frameGenerationOptions()) +
          renderSegmentedHtml('setting', 'frame_generator', gen, anrChoices(segmentedTitleControls.frame_generator), fgOff),
        experimental('frame_generation') || experimental('frame_generator'),
      )}
      ${row(
        'FPS cap',
        'Highest frame rate the game runs at. Auto keeps the 30 FPS of the console.',
        renderCapHtml('setting', 'frame_rate', settingValue('frame_rate'), segmentedTitleControls.frame_rate, 'quick-frame-rate', 'FPS cap'),
      )}
      <div class="quick-item quick-item-engine">
        <div class="quick-copy">
          <span class="quick-label">Tequila Engine Optimizations</span>
          <small class="quick-hint">Hybrid P/E-core scheduling · Zero-freeze RR · RAM PSO cache · Fat LTO AVX2</small>
        </div>
        <div class="quick-pair">
          <span class="teq-engine-badge"><span class="dot ok"></span>Active</span>
          <button type="button" class="btn sm" data-jump-settings="advanced">Configure</button>
        </div>
      </div>
    </div>
    ${renderXessBannerOnPlay()}
    ${renderAnrMissing('banner')}
    ${renderMfgBannerOnPlay()}`
}

function classicPlay(): string {
  return `
    <div class="play-stack">
      <div class="play-strips">
        <button type="button" class="v-play-strip" data-tab="Mods"><span>${icons.mods}<strong>Mod Manager</strong></span><span id="play-mod-state">${captionHtml(modsPage.summary().split(' · '))}</span><span class="v-play-strip-action"><span>Manage</span>${icons.arrowRight}</span></button>
        <button type="button" class="v-play-strip v-donate-strip" data-action="open-link" data-link="bmc" title="Donate — buymeacoffee.com/recompdev"><span class="v-donate-lead">${icons.heart}<span class="v-donate-copy"><strong>Support Tequila</strong><small class="v-donate-sub">Keep Tequila free &amp; open-source</small></span></span><span class="v-play-strip-action v-donate-cta"><span>Donate</span><span aria-hidden="true">↗</span></span></button>
      </div>
${livePanelHtml()}${shaderDrawerHtml}${nativePrepHtml}
      <section class="quick-card" aria-label="Quick graphics settings">
        <div class="section-head">
          <h2 class="section-title">Quick settings</h2>
          <button type="button" class="link-btn" data-jump-settings="graphics">
            <span>All settings</span>${icons.arrowRight}
          </button>
        </div>
        <div id="quick-graphics-body">${renderQuickGraphicsInner()}</div>
      </section>

      <footer class="facts-bar" id="play-facts">${renderFactsBarInner()}</footer>
    </div>`
}

/** The tabs the Classic look lays out in its own way; the others are the same in both. */
function classicTabHtml(id: SettingsTab): string | undefined {
  if (id === 'graphics') {
    return `
      ${renderWaterSparkleCallout()}
      ${renderShareSettings()}
      ${renderLayout(id)}`
  }

  if (id === 'interface') return renderLayout(id) + renderAppearanceSection()

  if (id === 'upscaling') return renderUpscalingCallout() + renderDlssRuntimeCallouts() + renderLayout(id) + renderExternal('optiscaler', id)
  if (id === 'sound') return `<div class="flat-rows">${soundTabFields.map(renderFieldByKey).join('')}</div>`
  if (id === 'game') {
    return `
      ${renderVersionRollbackSection()}
      <div class="adv-section">
        <h3 class="adv-section-title">Startup &amp; General</h3>
        <div class="flat-rows">
          ${gameTabLaunchFields.map(renderFieldByKey).join('')}
          <div class="setting-row" data-row-key="showPlaytime">
            <div class="setting-info">
              <div class="setting-label-row">
                <label class="setting-label" for="config-showPlaytime">Show time played</label>
              </div>
              <p class="setting-desc">Display cumulative playtime in the launcher banner and live telemetry panel. Playtime continues tracking in the background even when hidden.</p>
            </div>
            <div class="setting-control-cell">
              <label class="switch">
                <input id="config-showPlaytime" type="checkbox" data-config-bool="showPlaytime"${isPlaytimeVisible() ? ' checked' : ''}>
                <span class="switch-track"></span>
              </label>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Launch Command &amp; Environment</span>
              </div>
              <p class="setting-desc">Copy the exact executable, arguments, and sorted <code>LARP_*</code> environment variables TEQUILA passes on Play.</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-action="copy-launch-env">${icons.copy}<span>Copy Launch Env</span></button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Direct-Launch Desktop Shortcut</span>
              </div>
              <p class="setting-desc">Create a Desktop shortcut (<code>TEQUILA (Direct Launch).lnk</code>) that launches straight into the game with <code>--play</code>.</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-action="create-direct-shortcut">${icons.play}<span>Create Direct Shortcut</span></button>
            </div>
          </div>
        </div>
      </div>
      ${renderDiscordRpcSection()}
      <div class="adv-section">
        <h3 class="adv-section-title">Paths &amp; Driver Profile</h3>
        <div class="flat-rows">
          ${gameTabPathKeys.map(renderPathSettingRow).join('')}
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">NVIDIA Driver Shader Profile</span>
              </div>
              <p class="setting-desc">Applies NVIDIA driver profile tweaks via <code>tequila nvprofile</code> (may ask for admin rights).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm" data-process="profile">${icons.spark}<span>Apply NV Profile</span></button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Import from Previous TEQUILA</span>
              </div>
              <p class="setting-desc">Copy saves, mods, VISE plugins, settings, <code>bindings.ini</code>, and game paths/options from another TEQUILA folder (copy-only, automatic backup, keeps core runtimes &amp; theme).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm primary" data-action="open-tequila-migrate">${icons.download}<span>Import from TEQUILA</span></button>
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-info">
              <div class="setting-label-row">
                <span class="setting-label">Migrate from VK</span>
              </div>
              <p class="setting-desc">Copy saves, <code>settings.ini</code>, <code>bindings.ini</code>, and game paths/options from an existing VK profile (copy-only, automatic backup, keeps <code>tequila.exe</code> &amp; launcher theme).</p>
            </div>
            <div class="setting-control-cell">
              <button type="button" class="btn sm primary" data-action="open-vk-migrate">${icons.download}<span>Import from VK</span></button>
            </div>
          </div>
        </div>
      </div>
      ${renderAbout()}`
  }
  return undefined
}

function classicSettings(): string {
  return `
    <div class="settings-shell">
      ${settingsSearch.render()}
      <div class="tabs-row">
        <div class="underline-tabs" role="tablist" aria-label="Settings categories">
          ${settingsTabs
            .filter(t => t.id !== 'launcher')
            .map(
              t => `<button type="button" class="underline-tab" role="tab" data-settings-tab="${t.id}" aria-selected="${settingsTab === t.id}">${esc(t.label)}</button>`,
            )
            .join('')}
        </div>
        <div class="settings-header-right">
          <span class="sync-pill" id="settings-sync-pill"><span class="dot ok"></span><span>Auto-saved</span></span>
          <button type="button" class="link-btn quiet" id="undo-reset-btn" data-action="undo-reset" hidden>
            ${icons.revert}<span>Undo reset</span>
          </button>
          <button type="button" class="link-btn quiet" id="reset-tab-btn" data-action="reset-tab">
            ${icons.revert}<span>Reset tab</span>
          </button>
          <button type="button" class="link-btn quiet" id="reset-all-btn" data-action="reset-all">
            ${icons.revert}<span>Reset all</span>
          </button>
        </div>
      </div>
      <div class="settings-content" id="settings-content"></div>
    </div>`
}

function classicShell(): string {
  return `
    <div class="app-frame teq-shell" id="app-frame" data-tab="${tab}">
      <header class="top-nav" data-tauri-drag-region>
        <div class="top-nav-brand" data-tauri-drag-region>
          <button type="button" class="brand-home" data-tab="Play" title="Tequila — Home">
            <img class="brand-logo-img" src="${tequilaLogoUrl}" alt="Tequila" draggable="false" />
            <span class="brand-logo-fallback">Tequila</span>
          </button>
        </div>

        <nav class="top-tabs" role="tablist" aria-orientation="horizontal" aria-label="Primary views">
          ${TABS.map(
            item => `
            <button type="button" class="top-tab" id="tab-${item.id}" role="tab"
              data-tab="${item.id}" aria-controls="pane" aria-selected="${item.id === tab}">
              ${item.icon}
              <span class="nav-label">${item.label}</span>
              <span class="nav-meta">
                ${tabMarks(item.id)}
              </span>
            </button>`,
          ).join('')}
        </nav>

        <div class="top-nav-right">
          <button type="button" class="top-report-btn" data-action="report-problem" title="Create a report zip with logs and crash records and copy it to the clipboard">
            ${icons.report}<span>Report a problem</span>
          </button>
          <button type="button" class="top-fluxer-btn" data-action="open-link" data-link="fluxer" title="Fluxer Community — fluxer.gg/bRXXJq3X">
            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"/></svg><span>Fluxer</span>
          </button>
          <button type="button" class="top-bmc-btn" data-action="open-link" data-link="bmc" title="Donate — buymeacoffee.com/recompdev">
            ${icons.heart}<span>Donate</span>
          </button>
          <button type="button" class="top-notes-btn" id="rail-notes-btn" data-action="show-release-notes" title="Release notes of every version">
            <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="16" y1="13" x2="8" y2="13"/><line x1="16" y1="17" x2="8" y2="17"/></svg><span>Release notes</span><i class="notes-dot" id="nav-dot-notes" aria-hidden="true" hidden></i>
          </button>
          <button type="button" class="top-look-btn" id="look-toggle-btn" data-look="liquid-glass" title="Switch to Liquid Glass" aria-label="Switch to Liquid Glass"${lookLocked() ? ' disabled' : ''}>
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 4l1.9 5.1L17 11l-5.1 1.9L10 18l-1.9-5.1L3 11l5.1-1.9z"/><path d="M19 3v4"/><path d="M17 5h4"/><path d="M19 17v4"/><path d="M17 19h4"/></svg>
          </button>
          <button type="button" class="top-ver-btn" id="rail-update-btn" data-action="check-update" title="Check for TEQUILA updates">
            <span class="rail-update-ver">v${esc(boot?.appVersion || packageVersion)}</span>
          </button>
          ${versionMenuHtml}
          <div class="win-controls" aria-label="Window controls">
            <button type="button" class="win-btn" data-action="win-min" title="Minimize" aria-label="Minimize window">${icons.winMin}</button>
            <button type="button" class="win-btn" id="win-max-btn" data-action="win-max" title="Maximize" aria-label="Maximize window">${icons.winMax}</button>
            <button type="button" class="win-btn close" data-action="win-close" title="Close" aria-label="Close window">${icons.winClose}</button>
          </div>
        </div>
      </header>

      <div class="workspace">
        <div class="teq-cinema-stage" style="background-image:url('${cinemaStageUrl}')" aria-hidden="true"></div>
        <main class="canvas" id="canvas">
          <div class="canvas-inner">
            <section class="teq-hero" id="teq-hero" aria-label="Tequila Command Center">
              <div class="teq-hero-bg" style="background-image:url('${cinemaStageUrl}')" aria-hidden="true"></div>
              <div class="teq-hero-scrim" aria-hidden="true"></div>
              <div class="teq-hero-content">
                <div class="teq-hero-left">
                  <div class="teq-hero-brand">
                    <img class="teq-hero-logo" src="${tequilaLogoUrl}" alt="Tequila" draggable="false" />
                    <span class="teq-hero-fallback">Tequila</span>
                  </div>
                  <div class="teq-hero-copy">
                    <h1 class="page-title" id="topbar-title">Play</h1>
                    <p class="page-meta" id="topbar-meta"></p>
                  </div>
                  <div class="hero-playtime" id="hero-playtime" aria-label="Time played"${isPlaytimeVisible() ? '' : ' hidden'}>
                    ${icons.clock}
                    <span>Time played</span>
                    <strong id="hero-playtime-val" data-no-i18n>0m</strong>
                    <span id="hero-playtime-live-wrap" hidden><span class="hero-playtime-sep">·</span> <span class="hero-playtime-live" id="hero-playtime-live" data-no-i18n>00:00</span></span>
                  </div>
                  <button type="button" class="hero-status-pill" data-action="rail-status" title="Open Console / Show details">
                    <span class="dot" id="rail-status-dot"></span>
                    <span class="rail-status-text" id="rail-status-text" aria-live="polite">Initializing…</span>
                    <span class="live-chip" id="topbar-live-chip" hidden>
                      <span class="dot live"></span>
                      <span class="live-chip-label" id="topbar-live-label"></span>
                    </span>
                  </button>
                </div>
                <div class="teq-hero-actions">
                  <button type="button" class="btn primary btn-launch teq-play-cta" id="topbar-launch" data-action="topbar-launch">
                    ${icons.play}<span>Play</span>
                  </button>
                  ${benchmarkButton('btn teq-shaders-btn')}
                  <button type="button" class="btn teq-shaders-btn" data-process="shaders" title="${PREPARE_SHADERS_HINT}">
                    ${icons.shaders}<span>Prepare Shaders</span>
                  </button>
                  <button type="button" class="btn teq-shaders-btn" data-action="clear-shaders-ask" title="${CLEAR_SHADERS_HINT}">
                    ${icons.clearShaders}<span>Clear Shader Cache</span>
                  </button>
${fastStreamHtml()}                </div>
              </div>
            </section>

            <div class="update-banner" id="update-banner" role="region" aria-label="TEQUILA update" hidden></div>
            <div class="notice" id="notice" role="status" hidden></div>
            <div class="notice" id="devmode-tip" role="status" hidden></div>
            <div class="notice" id="smt-tip" role="status" hidden></div>
            <div id="pane" role="tabpanel"></div>
          </div>
        </main>
      </div>
    </div>

${paletteDrawerHtml()}`
}


void main().catch(error => setNotice(error, true))
