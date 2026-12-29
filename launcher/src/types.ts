export type PathTracing = 'off' | 'lite' | 'full'
export type Values = Record<string, string>
export type Tab = 'Play' | 'Setup' | 'Settings' | 'Runtimes' | 'Mods' | 'Marketplace' | 'Trophies' | 'Console'

export type ProcessKind = 'play' | 'shaders' | 'profile'
export type SettingsTab =
  | 'graphics'
  | 'upscaling'
  | 'raytracing'
  | 'hdrfx'
  | 'world'
  | 'interface'
  | 'sound'
  | 'keybinds'
  | 'game'
  | 'advanced'
  | 'debug'
/** An output of Windows': its name for it, and the one people see. */
export interface AudioOutput {
  id: string
  name: string
}

export type SprintMode = 'click' | 'hold' | 'tap' | 'holda'
export type PromptStyle = 'auto' | 'keys' | 'xbox' | 'playstation'
export type AutoCenterMode = 'auto' | 'off' | 'on'
export type LogFilter = 'all' | 'game' | 'shaders'
export type PresetId = 'sunset' | 'ember' | 'obsidian' | 'paper' | 'zinc' | 'chalk' | 'ink'
export type BackendPresetId = 'sunset' | 'ember' | 'obsidian' | 'paper' | 'zinc' | 'chalk'

export interface Paths {
  gameDir: string
  larpExe: string
  dataDir: string
  cacheDir: string
  bindings: string
  shaderReplace: string
}

export interface LaunchOptions {
  engine: string
  console: string
  resolution: string
  /** Target monitor index (`"default"` or `"1"`..=`"16"`, passed via `LARP_DISPLAY`). */
  display: string
  skipIntro: boolean
  fastStartup: boolean
  streamBudget: number | null
  cardBudget: number | null
  keptMipsMb: number | null
  texturePolicy: string | null
  quadPrewarm: boolean
  rainBarriers: string | null
  amdFoliageFix: boolean
  /** Native with DLSS or DLAA. On by default. */
  fineHair: boolean
  rdna2ShadowFix: boolean
  /** Native's early texture trimming. Off by default. */
  memoryGovernor: boolean
  fsrFgMotion: boolean
  waterSparkles: boolean
  ultimateEdition: boolean
  viceCityPack: boolean
  dlssPreset: string
  rrPreset: 'default' | 'D' | 'E' | 'F'
  dlssInt8: string
  /** Water in Ray Reconstruction's inputs. Off by default. */
  rrWater: boolean
  /** What the DLSS INT8 package generates frames with: `dlss` or `xess`. */
  dlssInt8FgEngine: string
  rt: string
  rrForce: boolean
  /** Stricter texture pacing in Native. Off is the usual pacing, not none. */
  smoothTurns: boolean
  /** Native: fill gaps at camera cuts with DLSS frame generation. */
  fgFillGaps: boolean
  mipBias: number | null
  subrenderWorkers: number
  cpuProfile: string
  lazyPipelines: boolean
  perfOverlay: boolean
  hidePipelineBanner: boolean
  trophies: boolean
  trophySize: string
  trophyPlace: string
  trophyVolume: string
  keyboardMouse: boolean
  /** A combination of controller buttons opens and closes the native menu. Off by default. */
  padMenu: boolean
  /** Such as `LB+RB`, or empty. */
  padMenuChord: string
  ultrawide: boolean
  allowTearing: boolean
  vsync: boolean
  asyncCompute: boolean
  weatherFix: boolean
  steadyLight: boolean
  /** The Debug tab's text, one variable to a line. */
  debugVars: string
  rtFarObjects: boolean
  consoleDetail: boolean
  sharpShadows: boolean
  dsTriggers: boolean
  dsTriggerStrength: string
  dsLightbar: string
  xboxLed: string
  xboxTriggers: boolean
  dsHaptics: boolean
  dsSpeaker: 'off' | 'police' | 'all'
  dsPhoneCalls: boolean
  dsPs5Feel: string
  dsHapticsGainDb: number | null
  dsSpeakerGainDb: number | null
  dsHapticsLog: boolean
  dstorageCacheGb: number | null
  useMfgUnlocker: boolean
  mfgUnlocker: string
  /** The MFG Unlocker generates with Intel XeSS ("XeMFG standalone"). */
  xemfgStandalone: boolean
  /** The 3× or 4× of Frame Generation that XeMFG holds at 2×, for the time after it. Empty: none. */
  fgBeforeXemfg: string
  /** OptiScaler v10 + dlssg-to-xefg + Intel XeSS Multi-Frame Generation (2×–6×) for RTX 20/30. */
  optiscalerXefg: boolean
  /** Multiplier for OptiScaler + dlssg-to-xefg MFG (2..=6). */
  optiscalerXefgMultiplier: number
  /** What DLSS Frame Generation is told of the camera: `real` or `projection`. */
  fgCamera: string
  /** The cap on all frames shown, generated ones too: `off`, `auto` (just below the screen's refresh) or a rate. */
  frameCap: string
  /** Updates may also be the pre-release builds of Ememas07/tequila. Opt-in. */
  allowDevUpdates: boolean
}

export interface Theme {
  preset: string
  colors: Values
}

export interface DiscordRpcConfig {
  enabled: boolean
  clientId: string
  configUrl?: string
  showActivity: boolean
  showPlaytime?: boolean
}

export interface DiscordRpcStatus {
  state: 'starting' | 'disabled' | 'needs-app-id' | 'waiting' | 'connected'
  message: string
  appIdSource: 'custom' | 'built-in' | 'server' | null
  details: string | null
  activityState: string | null
  startedAt: number | null
  gameRunning: boolean
  telemetryAvailable: boolean
  onMission: boolean
  coords: [number, number, number] | null
  region: string | null
  travel: string | null
  regionsFile: string
}

export interface LinuxRunnerConfig {
  runner: string
  protonPath: string
  winePrefix: string
}

export interface Config {
  paths: Paths
  launch: LaunchOptions
  theme: Theme
  language?: string
  discord?: DiscordRpcConfig
  showPlaytime?: boolean
  linux?: LinuxRunnerConfig
}

export interface Definition {
  key: string
  label: string
  description: string
  choices: string[]
  defaultDetail: string | null
  advanced: boolean
  launchOnly: boolean
}

export interface Playtime {
  totalSeconds: number
  sessions: number
  lastPlayedAt: number | null
  lastSessionSeconds: number
  activeSessionSeconds: number | null
  sessionStartedAtMs: number | null
}

export interface Bootstrap {
  appVersion: string
  config: Config
  configPath: string
  defaultLaunch: LaunchOptions
  definitions: Definition[]
  notice: string | null
  playtime: Playtime
  autoPlay?: boolean
}

export interface ReleaseEntry {
  tag: string
  version: string
  name: string
  publishedAt: string
  prerelease: boolean
  assetUrl: string
  assetSize: number
  checksumsUrl: string
  source: string
  isCurrent: boolean
  isNewer: boolean
  /** A release candidate, by its tag. */
  candidate: boolean
}

export interface LaunchCommandPreview {
  executable: string
  args: string[]
  env: [string, string][]
  formatted: string
}

export interface UpdateInfo {
  currentVersion: string
  latestVersion: string
  updateAvailable: boolean
  releaseName: string
  releaseUrl: string
  notes: string
  assetUrl: string | null
  assetSize: number | null
  checksumsUrl: string | null
  linuxLauncherUrl?: string | null
  source?: string
}

export interface UpdateProgress {
  stage: string
  message: string
  bytes: number
  total: number | null
}

export interface CpuProfileValues {
  workers: number
  asyncCompute: boolean
}

export interface CpuProfile extends CpuProfileValues {
  id: string
  label: string
}

export interface SupportBundle {
  text: string
  savedTo: string
}

export interface MonitorInfo {
  index: number
  name: string
  width: number
  height: number
  primary: boolean
}

export interface Hardware {
  displayWidth: number | null
  displayHeight: number | null
  monitors: MonitorInfo[]
  gpu: string | null
  vendorId: number | null
  vramBytes: number | null
  vramBudgetBytes: number | null
  ramBytes: number | null
  logicalCores: number
  os: string
  developerModeTip: boolean
  smtTip: { cores: number; logical: number } | null
  cpu: { name: string | null; hybrid: boolean | null; x3d: boolean; logicalCores: number }
  cpuAuto: { profile: string | null; values: CpuProfileValues; reason: string }
  cpuProfiles: CpuProfile[]
}

export interface ProcessStatus {
  kind: ProcessKind
  active: boolean
  message: string
  done: number | null
  total: number | null
  failed: boolean
}

export interface NativeProgress {
  phase: 'prepare' | 'waiting'
  title: string
  about: string
  stepLine: string
  countLine: string
  doingLine: string
  percent: number
  indeterminate: boolean
  canPlayNow: boolean
  playLabel: string
  playAbout: string
  begins: boolean
  hastens: boolean
}

export interface LogLine {
  source: string
  text: string
  /** When it came, in milliseconds since 1970: while a game is in front the page gets its lines later. */
  at?: number
}

export interface StoredLogLine extends LogLine {
  category: 'game' | 'shaders'
  timestamp: string
}

export interface Package {
  id: string
  title: string
  detail: string
  folder: string
  status: 'Verified' | 'Installed' | 'Missing'
  missing: string[]
  mismatched: string[]
  /** Files only an option of the package needs that are not there. */
  extras: string[]
}

export interface RuntimeProgress {
  id: string
  message: string
  bytes: number
  total: number | null
}

export interface PathCheckState {
  state: 'ok' | 'missing' | 'optional' | 'error'
  detail: string
}

export interface ShaderStats {
  translated: number | null
  total: number | null
  cached: number | null
  pipelines: number | null
}

export interface LiveTelemetry {
  startedAt: number | null
  fps: number | null
  frameMs: number | null
}

export interface Bindings {
  sensitivity: number
  nativeAim: boolean
  aimSensitivity: number
  invertY: boolean
  menuMouse: boolean
  prompts: PromptStyle
  keyboardDriving: boolean
  vehicleAutoCenter: AutoCenterMode
  nativeActions: boolean
  wheelWeaponSwitch: boolean
  sprintMode: SprintMode
  keys: Record<string, string[]>
  /** Unmanaged game and third-party settings preserved across saves. */
  others: [string, string][]
  extraLines?: string[]
  extraKeys?: Record<string, string[]>
  warnings?: string[]
}

export interface BindingsPayload {
  path: string
  exists: boolean
  bindings: Bindings
}

export interface NativeState {
  folder: string
  missing: string[]
  running: boolean
  made: boolean
  madeBytes: number
  pipelineBytes: number
  freeBytes: number | null
}

/** What "Clear Shader Cache" deleted. */
export interface ClearedShaders {
  removedFiles: number
  freedBytes: number
  locations: string[]
  /** Files another program holds, which stay. */
  failedFiles: number
}

/** Whether a start finds the file with which the native engine makes 3x and 4x on an RTX 40. */
export interface MfgStatus {
  found: boolean
  path: string | null
  /** NVIDIA Streamline is there, without which a start does not use the file. */
  streamline: boolean
  /** Intel's XeSS FG pair is installed and discoverable for XeMFG standalone. */
  xessPair: boolean
}

export interface SetupCheck {
  id: string
  title: string
  status: 'ok' | 'warn' | 'bad' | 'info'
  detail: string
  fix?: string | null
  admin: boolean
  reboot: boolean
  /** Game files: a folder near the chosen one that holds all of them. */
  folder?: string | null
}

export interface SaveSource {
  dataDir: string
  label: string
  slots: number
  newest: number
}

export interface VkImportOptions {
  saves: boolean
  settings: boolean
  bindings: boolean
  launcherOptions: boolean
}

export interface VkProfilePreview {
  found: boolean
  autoDetected: boolean
  sourceDir: string
  dataDir: string
  sameAsCurrent: boolean
  saveSlots: number
  saveFiles: number
  saveBytes: number
  hasSettingsIni: boolean
  hasBindingsIni: boolean
  bindingsPath: string | null
  hasLauncherConfig: boolean
  detectedGameDir: string | null
  detectedCacheDir: string | null
  detectedOptionsSummary: string
}

export interface VkImportReport {
  filesCopied: number
  backupPath: string
  importedSections: string[]
  config: Config
}

// Adapted from Ememas07/tequila b42fc01 and dc78ab6 (GPL-3.0-or-later).
export interface TequilaImportOptions {
  saves: boolean
  mods: boolean
  settings: boolean
  bindings: boolean
  launcherOptions: boolean
  shaders: boolean
}

export interface TequilaInstallPreview {
  found: boolean
  autoDetected: boolean
  sourceDir: string
  installDir: string | null
  dataDir: string
  sameDataDir: boolean
  sameInstallDir: boolean
  saveSlots: number
  saveFiles: number
  saveBytes: number
  modFiles: number
  modBytes: number
  settingsFiles: number
  hasBindingsIni: boolean
  bindingsPath: string | null
  hasLauncherConfig: boolean
  hasCompatibleShaders: boolean
  shaderFiles: number
  shaderBytes: number
  shaderSummary: string
  detectedGameDir: string | null
  detectedOptionsSummary: string
}

export interface TequilaImportReport {
  filesCopied: number
  backupPath: string
  importedSections: string[]
  config: Config
}

export interface ReportEntry {
  name: string
  size: number
}

export interface ProblemReport {
  name: string
  size: number
  files: ReportEntry[]
  sessions: (number | null)[]
  summary: string
}
