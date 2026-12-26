export type Values = Record<string, string>
export type Tab = 'Play' | 'Setup' | 'Settings' | 'Runtimes' | 'Mods' | 'Console'

/** A .dll or .asi in the mods folder, as `src-tauri/src/mods.rs` sends it. */
export interface ModRow {
  name: string
  path: string
  kind: 'dll' | 'asi'
  size: number
  enabled: boolean
  /** 1-based load position; null while disabled. */
  position: number | null
}

export interface ModList {
  dir: string
  allOff: boolean
  envOff: boolean
  /** Set when the mods folder is inside the game folder, which is never written to. */
  gameFolder: string | null
  mods: ModRow[]
}
export type ProcessKind = 'play' | 'shaders' | 'profile'
export type SettingsTab = 'graphics' | 'upscaling' | 'keybinds' | 'game' | 'advanced'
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
  skipIntro: boolean
  streamBudget: number | null
  cardBudget: number | null
  keptMipsMb: number | null
  texturePolicy: string | null
  quadPrewarm: boolean
  rainBarriers: string | null
  ultimateEdition: boolean
  viceCityPack: boolean
  dlssPreset: string
  dlssInt8: string
  rt: string
  mipBias: number | null
  subrenderWorkers: number
  cpuProfile: string
  lazyPipelines: boolean
  perfOverlay: boolean
  hidePipelineBanner: boolean
  keyboardMouse: boolean
  ultrawide: boolean
  allowTearing: boolean
  vsync: boolean
  asyncCompute: boolean
  weatherFix: boolean
  dsTriggers: boolean
  dsTriggerStrength: string
  dsLightbar: string
  xboxLed: string
  dsHaptics: boolean
  dsSpeaker: boolean
  dsPoliceRadio: boolean
  dsPs5Feel: string
  dsHapticsGainDb: number | null
  dsSpeakerGainDb: number | null
  dsHapticsLog: boolean
  dstorageCacheGb: number | null
  useMfgUnlocker: boolean
  mfgUnlocker: string
  /** What DLSS Frame Generation is told of the camera: `real` or `projection`. */
  fgCamera: string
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

export interface Config {
  paths: Paths
  launch: LaunchOptions
  theme: Theme
  discord?: DiscordRpcConfig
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

export interface Bootstrap {
  appVersion: string
  config: Config
  configPath: string
  defaultLaunch: LaunchOptions
  definitions: Definition[]
  notice: string | null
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

export interface Hardware {
  displayWidth: number | null
  displayHeight: number | null
  gpu: string | null
  vramBytes: number | null
  vramBudgetBytes: number | null
  ramBytes: number | null
  logicalCores: number
  os: string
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
  /** Lines the game's own menus or third-party mods write (`Walk`, `INPUT_*`, ...): sent back as they came. */
  others: [string, string][]
  /** Non-`Key = Value` lines (`[Section]`, `;` comments) preserved across saves. */
  extraLines?: string[]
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

/** Whether a start finds the file with which the native engine makes 3x and 4x on an RTX 40. */
export interface MfgStatus {
  found: boolean
  path: string | null
  /** NVIDIA Streamline is there, without which a start does not use the file. */
  streamline: boolean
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

export interface VodkaImportOptions {
  saves: boolean
  settings: boolean
  bindings: boolean
  launcherOptions: boolean
}

export interface VodkaProfilePreview {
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

export interface VodkaImportReport {
  filesCopied: number
  backupPath: string
  importedSections: string[]
  config: Config
}
