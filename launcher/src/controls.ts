import type { Definition, LaunchOptions as BaseLaunchOptions, Paths, SettingsTab } from './types'

export interface PathFieldMeta {
  key: keyof Paths
  label: string
  shortLabel: string
  optional?: boolean
  advanced?: boolean
  ext?: string
  help: string
}

export const pathFields: PathFieldMeta[] = [
  {
    key: 'gameDir',
    label: 'Game Folder',
    shortLabel: 'Game',
    help: 'Folder containing game_scarlett_master.exe',
  },
  {
    key: 'larpExe',
    label: 'TEQUILA Core (tequila.exe)',
    shortLabel: 'tequila.exe',
    ext: 'exe',
    help: 'Path to tequila.exe',
  },
  {
    key: 'dataDir',
    label: 'Data Directory',
    shortLabel: 'Data',
    help: 'Saves and settings.ini',
  },
  {
    key: 'cacheDir',
    label: 'Shader Cache Directory',
    shortLabel: 'Cache',
    help: 'Compiled shaders and pipeline cache',
  },
  {
    key: 'bindings',
    label: 'Mouse & Keyboard Bindings',
    shortLabel: 'Bindings',
    optional: true,
    ext: 'ini',
    help: 'Optional custom bindings.ini file',
  },
  {
    key: 'shaderReplace',
    label: 'Shader Replacements Folder',
    shortLabel: 'Shaders',
    optional: true,
    advanced: true,
    help: 'Leave blank to use bundled shader-replace/',
  },
]

export type LaunchOptions = Omit<BaseLaunchOptions, 'mipBias'> & {
  mipBias: string
  prepareMode: 'fast' | 'balanced' | 'full'
  /** `default` until switched here: the native F1 menu decides then. */
  fogFilter: 'default' | 'off' | 'on'
}

export type LaunchControlType = 'segmented' | 'select' | 'toggle' | 'integer' | 'bias' | 'dll'

export interface LaunchFieldMeta {
  key: keyof LaunchOptions
  label: string
  description: string
  control: LaunchControlType
  choices?: [string, string][]
  /** A switch between two words instead of false and true: what off and on are saved as. */
  words?: [string, string]
  /** More paragraphs below the description. */
  notes?: string[]
  placeholder?: string
  unit?: string
  min?: number
  max?: number
}

const pairChoices = (...values: string[]): [string, string][] => values.map(v => [v, v])

/** Options only the classic engine reads (docs/notes/native-launcher-options.md). While the native one is chosen their
 *  rows are greyed out and say this instead. A launcher test (`options_noted_as_classic_only_are_not_read_by_native`)
 *  fails once native reads one of the launch options here. */
const noNativeEffect = 'No effect with the native engine.'
export const nativeNotes: Record<string, string> = {
  lazyPipelines: noNativeEffect,
  texturePolicy: noNativeEffect,
  quadPrewarm: noNativeEffect,
  rainBarriers: noNativeEffect,
  shaderReplace: noNativeEffect,
  prepareMode: 'Classic only. Native builds its own pipelines with Prepare Shaders or before play.',
  // settings.ini
  rr_mode: noNativeEffect,
}

/** Options only the native engine reads: greyed out while the classic one is chosen. */
export const nativeOnlyFields: string[] = [
  'steadyLight',
  'fineHair',
  'rtFarObjects',
  'consoleDetail',
  'rdna2ShadowFix',
  'fsrFgMotion',
  'waterSparkles',
  'fastStartup',
  'memoryGovernor',
  'sharper_textures',
  'padMenu',
  'dsPhoneCalls',
  'smoothTurns',
  'fgFillGaps',
  // Upscaling / DLSS / FSR / Neural Rendering (Native)
  'dlss_preset',
  'fsr4_int8',
  'nr_passes',
  'nr_color_tone',
  // Ray Tracing & Lighting (Native)
  'hw_rt_host',
  'hw_rt_positions',
  'hw_rt_compact',
  'distant_rt_shadows',
  'shadow_lift',
  'water_light',
  'light_estimate',
  'neutral_probe',
  'reflection_estimate',
  'fog_cap',
  'mirror_light',
  // HDR, Color & Effects (Native)
  'hdr_brightness_multiplier',
  'hdr_peak_nits',
  'dolby_vision',
  'color_temperature',
  'darkening_strength',
  'screen_overlay',
  'lens_flare',
  'weather',
  // Display, Camera, Overlay & System (Native)
  'aspect_ratio',
  'supersampling',
  'stretch',
  'pause_bars',
  'cutscene_bars',
  'adapter',
  'pace',
  'dark_title',
  'skip_intro',
  'skip_start',
  'keep_awake',
  'pause_idle',
  'record_side',
  'screenshot_folder',
  'dsp_gain',
  'preload_workers',
  'mip_bias',
  'leave_out',
  'nvapi_cvv',
  'hud_scale',
  'panel_side',
  'overlay_mode',
  'overlay_key',
  'first_person_key',
  'pad_first_person',
  'camera_notice',
  'first_person_prompt',
  // Sound (Native)
  'audio_device',
  'audio_volume',
  'audio_mute_background',
  'audio_speakers',
  'audio_latency',
  'audio_cores',
  'audio_realtime',
]

/** Keys that display a compact `Native` badge beside their label (includes those with bespoke dim hints). */
export const nativeBadgeKeys: ReadonlySet<string> = new Set([
  ...nativeOnlyFields,
  'ray_tracing',
  'path_tracing',
  'standalone_rtao',
])

export const launchFields: LaunchFieldMeta[] = [
  {
    key: 'engine',
    label: 'Experimental: Native PC renderer',
    description: 'Off: the classic engine, with the same shaders as 0.6.0, so nothing is rebuilt. On: a Windows program made from your own copy of the game. Its first start can take half an hour or more, and if it cannot start, the classic engine does.',
    control: 'toggle',
    words: ['classic', 'native'],
    notes: [
      'Tested for 34 minutes on one PC (RTX 4080 SUPER, 3440×1440, DLSS Quality) without an error: 42 FPS on average, against 30 with the classic engine. AMD, Intel, RTX 50 and low-memory cards are untested.',
      'Also checked there: ultrawide, 4K HDR, Frame Generation up to 4×, Ray Reconstruction, the screen effect switches and .asi mods.',
    ],
  },
  {
    key: 'texturePolicy',
    label: 'Texture streaming policy (experimental)',
    description: 'vram: size the kept-mip cache from your card\'s VRAM budget, with headroom for driver, RT and swap chain. full: also lets the title request sharper mips sooner when frames are slow. No mip bias or sharpness change.',
    control: 'select',
    choices: [['', 'Default'], ['vram', 'vram'], ['full', 'full']],
  },
  {
    key: 'prepareMode',
    label: 'Shader Preparation',
    description: 'Fast translates shaders and compiles pipelines during play. Balanced also checks previously used pipelines. Full checks every pipeline and takes the longest.',
    control: 'segmented',
    choices: [['fast', 'Fast'], ['balanced', 'Balanced'], ['full', 'Full']],
  },
  {
    key: 'fgFillGaps',
    label: 'Fill gaps at camera cuts (experimental)',
    description: 'Off by default. With DLSS Frame Generation, shows the last picture once more when a frame comes late, so a camera cut does not flash on a variable refresh screen. Made for RTX 50. One RTX 5070 Ti got a long frame about every second with it: turn it off if you see regular hitches. Applies at the next launch.',
    control: 'toggle',
  },
  {
    key: 'smoothTurns',
    label: 'Extra smoothing when turning',
    description: 'Off by default. Spreads more of the texture work over several frames when the camera turns fast. Textures may sharpen later. No texture waits longer than about 0.1 seconds for it. Off keeps the usual pacing.',
    control: 'toggle',
  },
  {
    key: 'quadPrewarm',
    label: 'Prepare LOD fade variants ahead (experimental)',
    description: 'Builds the quad-mask pipeline variant used by the title\'s LOD cross-fades before the first fade, to avoid a first-time pop. Enabled by default with more than 32 GB of RAM.',
    control: 'toggle',
  },
  {
    key: 'rainBarriers',
    label: 'Rain streak barrier fix',
    description: 'On by default. Off restores the 0.2 barrier path (diagnostic).',
    control: 'select',
    choices: [['', 'Default (on)'], ['off', 'off']],
  },
  {
    key: 'amdFoliageFix',
    label: 'AMD Foliage Fix (RX 6000)',
    description: '(AMD Radeon) Reduces dark, jagged outlines around trees on AMD GPUs in Classic and Native. Tested on RX6000 series, support for 7000 and 9000 series is experimental. Changing this setting can rebuild shaders, turn it off if the driver crashes.',
    control: 'toggle',
  },
  {
    key: 'rdna2ShadowFix',
    label: 'AMD RT shadow fix',
    description: '(AMD Radeon) Keeps the existing RX 6000 daytime and nighttime fixes. Support for RX 7000 and selected RX 9000 cards is experimental. Tested on RX6000 series.',
    control: 'toggle',
  },
  {
    key: 'fsrFgMotion',
    label: 'FSR car ghosting reduction',
    description: '(AMD Radeon) On by default on AMD. Reduces trails and shadow flicker under cars with FSR 3.1 frame generation. May soften nearby road detail. Tested on RX6000 series.',
    control: 'toggle',
  },
  {
    key: 'waterSparkles',
    label: 'Water sparkle workaround',
    description: '(AMD Radeon) Off by default. Disables async compute during Native play and shader preparation to prevent flashing water reflections. May reduce performance. Tested on RX6000 series.',
    control: 'toggle',
  },
  {
    key: 'console',
    label: 'Console Profile',
    description: 'Series S uses less VRAM and hits 60 FPS more easily; Series X uses higher console presets. PS5 Pro applies a tuned 60 FPS RTX preset. With 12 GB of VRAM or more it turns on Max Ray Tracing.',
    control: 'segmented',
    choices: [
      ['series-s', 'Series S'],
      ['series-x', 'Series X'],
    ],
  },
  {
    key: 'fogFilter',
    label: 'Fog and Smoke Filter',
    description: 'Native only, off by default. Evens out the grain and dither pattern in fog and smoke. Until you switch it here, the game\'s F1 menu decides; after that this switch does. Reset it to give the choice back to F1.',
    control: 'toggle',
    words: ['off', 'on'],
  },
  {
    key: 'useMfgUnlocker',
    label: 'Built-in MFG-Unlocker',
    description: 'Automatically unlocks native Streamline DLSS Frame Generation (2×–4×) on GeForce RTX 20/30/40 GPUs.',
    control: 'toggle',
  },
  {
    key: 'xemfgStandalone',
    label: 'XeMFG (XeSS Multi Frame Generation)',
    description: 'Experimental, off by default. MFG-Unlocker makes the extra frames with Intel XeSS instead of DLSS: 2× to 6× or Dynamic, chosen in its own menu (Backspace) while you play. Needs the Intel XeSS and MFG-Unlocker runtimes. RTX: keep Frame Generation on with DLSS. AMD and Intel: use FSR or XeSS upscaling and leave Frame Generation off. While this is off, your DLSS Frame Generation stays as it is.',
    control: 'toggle',
  },
  {
    key: 'optiscalerXefg',
    label: 'OptiScaler + dlssg-to-xefg MFG (NVIDIA / AMD / Intel)',
    description: 'Experimental, off by default. Uses DLSS Frame Generation on NVIDIA, or an OptiScaler upscaler input with the complete Streamline runtime on AMD/Intel, to run Intel XeSS Multi-Frame Generation (2×–6×). Requires OptiScaler v10, dlssg-to-xefg, and Intel XeSS runtimes. Automatically disables MFG-Unlocker and XeMFG while active, and restores your files cleanly when turned off.',
    control: 'toggle',
  },
  {
    key: 'optiscalerXefgMultiplier',
    label: 'OptiScaler XeFG Multiplier',
    description: 'Frame generation multiplier written to OptiScaler.ini for dlssg-to-xefg (2× to 6×). Applies at the next launch.',
    control: 'segmented',
    choices: [['2', '2×'], ['3', '3×'], ['4', '4×'], ['5', '5×'], ['6', '6×']],
  },
  {
    key: 'frameCap',
    label: 'Total FPS Cap',
    description: 'Highest number of frames shown per second, generated ones included. With 60 and 2× Frame Generation the game draws 30; where nothing is generated, as on the map, it draws up to 60. Auto stays just below your screen\'s refresh rate, for G-SYNC and FreeSync. The frame rate setting above still limits the game\'s own frames: with RivaTuner or another limiter, pick 240 there and leave this off. The field takes any whole number from 10 to 1000. From the next start.',
    control: 'segmented',
    choices: [['off', 'Off'], ['auto', 'Auto'], ['30', '30'], ['60', '60'], ['90', '90'], ['120', '120'], ['144', '144'], ['165', '165'], ['180', '180'], ['240', '240']],
  },
  {
    key: 'fgCamera',
    label: 'Frame Gen Camera',
    description: 'What DLSS Frame Generation knows of the camera. Real, the default, is the game\'s own. Projection tells it nothing of the camera\'s movement: try it if wheels flicker in the generated frames. In our test at 4× both had the same delay. No shader is rebuilt.',
    control: 'segmented',
    choices: [['real', 'Real'], ['projection', 'Projection']],
  },
  {
    key: 'perfOverlay',
    label: 'Performance Overlay',
    description: 'Shows frame time, FPS, and VRAM usage on screen (toggle anytime with F9).',
    control: 'toggle',
  },
  {
    key: 'hidePipelineBanner',
    label: 'Hide Pipeline Banner',
    description: 'Hides the "Compiling pipelines" bar at the top of the screen. The pipelines are still made in the background.',
    control: 'toggle',
  },
  {
    key: 'trophies',
    label: 'Record trophies',
    description: 'Keeps the game\'s trophies on this PC and tells you when you unlock one, in the classic and the native version. From the next start.',
    control: 'toggle',
  },
  // The notice of an unlocked one. (The place is a click on the little screen of the Trophies page.)
  {
    key: 'trophySize',
    label: 'Notice size',
    description: 'How large the notice is in the game, as on the little screen.',
    control: 'segmented',
    choices: [['small', 'Small'], ['normal', 'Medium'], ['large', 'Large']],
  },
  {
    key: 'trophyPlace',
    label: 'Notice position',
    description: 'Click where the notice should appear. From the next start.',
    control: 'segmented',
    choices: [['top-left', 'Top left'], ['top', 'Top'], ['top-right', 'Top right'], ['bottom-left', 'Bottom left'], ['bottom', 'Bottom'], ['bottom-right', 'Bottom right']],
  },
  {
    key: 'trophyVolume',
    label: 'Notice sound',
    description: 'How loud it is. Off shows the notice without a sound.',
    control: 'segmented',
    choices: [['off', 'Off'], ['low', 'Low'], ['normal', 'Normal'], ['high', 'High']],
  },
  {
    key: 'keyboardMouse',
    label: 'Keyboard and mouse',
    description: 'Turn this off to play with a controller only. From the next start the game ignores the keyboard and the mouse, and the cursor stays free for other apps.',
    control: 'toggle',
  },
  {
    key: 'padMenu',
    label: 'Open Tequila menu with controller',
    description: 'A combination of controller buttons opens and closes Tequila\'s menu (F10). From the next start.',
    control: 'toggle',
  },
  {
    key: 'dsTriggers',
    label: 'DualSense Adaptive Triggers',
    description: 'Sends the game\'s own PS5 trigger effects to L2/R2 (gun resistance, the throttle notch in cars), with the PS5 rumble curve and the light bar. USB and Bluetooth; turns on by itself when a DualSense is connected.',
    control: 'toggle',
  },
  {
    key: 'dsTriggerStrength',
    label: 'Trigger Strength',
    description: 'How stiff the adaptive triggers feel.',
    control: 'select',
    choices: [
      ['strong', 'Strong (PS5)'],
      ['medium', 'Medium'],
      ['weak', 'Weak'],
      ['off', 'Off'],
    ],
  },
  {
    key: 'dsLightbar',
    label: 'Light Bar',
    description: 'Dynamic follows the game (police lights flash red and blue, as on PS5).',
    control: 'select',
    choices: [
      ['dynamic', 'Dynamic (game)'],
      ['off', 'Off'],
      ['blue', 'Blue'],
      ['red', 'Red'],
      ['amber', 'Amber'],
      ['magenta', 'Magenta'],
      ['white', 'White'],
    ],
  },
  {
    key: 'xboxLed',
    label: 'Other Controllers LED (Xbox / GameSir)',
    description: 'Controls Xbox Guide LED, SDL RGB controllers, and GameSir pads via PadLights by WaterFB. Auto turns on for compatible controllers and stays off when a DualSense is detected to avoid conflicts.',
    control: 'select',
    choices: [
      ['auto', 'Auto (off if DualSense connected)'],
      ['dynamic', 'Dynamic (always on)'],
      ['off', 'Off'],
      ['blue', 'Blue'],
      ['red', 'Red'],
      ['amber', 'Amber'],
      ['magenta', 'Magenta'],
      ['white', 'White'],
    ],
  },
  {
    key: 'xboxTriggers',
    label: 'Xbox impulse triggers',
    description: 'Sends vehicle acceleration and braking feedback to the trigger motors of Xbox One and Series controllers. Turn it off to stop the trigger vibration and keep the standard controller vibration.',
    control: 'toggle',
  },
  {
    key: 'dsHaptics',
    label: 'DualSense Haptics',
    description: 'Plays the game\'s PS5 haptic effects on the controller\'s actuators over USB audio or Bluetooth (0x32).',
    control: 'toggle',
  },
  {
    key: 'dsSpeaker',
    label: 'DualSense Speaker',
    description: 'What plays on the controller\'s own speaker, over USB or Bluetooth, while no headphones are plugged into it. Everything else plays on your main output.',
    control: 'select',
    choices: [
      ['off', 'All off'],
      ['police', 'Only police radio'],
      ['all', 'All on (radio, menu sounds)'],
    ],
  },
  {
    key: 'dsPhoneCalls',
    label: 'Phone Calls on Controller',
    description: 'Off by default: voices of phone calls play on your main output with the rest of the game. Turn it on to hear them from the controller\'s own speaker instead. Needs DualSense Speaker set to All on.',
    control: 'toggle',
  },
  {
    key: 'dsPs5Feel',
    label: 'DualSense PS5 Feel',
    description: 'Uses the PS5 build\'s haptic gain, vehicle engine haptics table, and pad-shake levels.',
    control: 'select',
    choices: [
      ['auto', 'Auto (with PlayStation pad)'],
      ['on', 'Always on'],
      ['off', 'Off'],
    ],
  },
  {
    key: 'dsHapticsGainDb',
    label: 'Haptics Gain',
    description: 'Adjusts DualSense actuator strength (-24 to +24 dB). Leave blank for automatic (-6 dB with PS5 feel to match PC DualSense level, +8 dB without).',
    control: 'integer',
    placeholder: 'Auto',
    unit: 'dB',
    min: -24,
    max: 24,
  },
  {
    key: 'dsSpeakerGainDb',
    label: 'Speaker Gain',
    description: 'Adjusts DualSense built-in speaker and police radio volume (-24 to +24 dB). Leave blank for 0 dB.',
    control: 'integer',
    placeholder: '0',
    unit: 'dB',
    min: -24,
    max: 24,
  },
  {
    key: 'dsHapticsLog',
    label: 'Haptics Diagnostic Log',
    description: 'Writes DualSense haptics, speaker, and police radio mixing levels and frame counts to the log.',
    control: 'toggle',
  },
  {
    key: 'ultrawide',
    label: 'Ultrawide',
    description: 'Loads the bundled VI-Ultrawide mod by outcome: renders at your monitor\'s own resolution (21:9, 32:9) with the HUD and menus fitted to it. Options in ultrawide\\uw-options.ini.',
    control: 'toggle',
  },
  {
    key: 'allowTearing',
    label: 'Allow Tearing (VRR / Low Latency)',
    description: 'Uses DXGI tearing presents for lowest latency and G-SYNC/FreeSync. Turn Off if you see a horizontal tear line on non-VRR or hybrid laptop displays.',
    control: 'toggle',
  },
  {
    key: 'vsync',
    label: 'VSync',
    description: 'Locks presents to your display refresh (sync interval 1) to eliminate screen tearing, including with DLSS Frame Generation when supported by your driver.',
    control: 'toggle',
  },
  {
    key: 'steadyLight',
    label: 'Steady Indirect Light',
    description: 'Keeps light reflected from walls and floors steady, so soft spots do not flash with DLSS or while the camera turns. Turn it off if light or shade trails behind vehicles (applies on next launch).',
    control: 'toggle',
  },
  {
    key: 'rtFarObjects',
    label: 'Far RT Reflections',
    description: 'Includes cars and pedestrians in ray-traced reflections from farther away (reduces reflection pop-in on wet roads, uses more CPU; applies on next launch).',
    control: 'toggle',
  },
  {
    key: 'consoleDetail',
    label: 'Console-Level Detail',
    description: 'Native draws and loads more than a console does: finer models above 1080p, finer textures for DLSS, FSR and XeSS and at driving speed, trees farther into reflections, longer fades. On keeps the game\'s own distances and fades, which is lighter on the PC and loads less. Sharper Textures and the Debug tab keep their say. Requires Native (applies on next launch).',
    control: 'toggle',
  },
  {
    key: 'allowDevUpdates',
    label: 'Allow dev updates',
    description: 'Off by default. Also offers pre-release and release-candidate test builds from Ememas07/tequila, which can be less stable. Official releases from recompdev/tequila always come first.',
    control: 'toggle',
  },
  {
    key: 'skipIntro',
    label: 'Skip Intro Movies',
    description: 'Jumps straight past startup logos to the title screen.',
    control: 'toggle',
  },
  {
    key: 'fastStartup',
    label: 'Fast Startup',
    description: 'Continues with your signed-in account and skips the opening camera flight and waits on the first load.',
    control: 'toggle',
  },
  {
    key: 'sharpShadows',
    label: 'Sharp Sun & Night Shadows',
    description: 'Opt-in shadow tuning by Peacerabbit: sharper 3072 sun shadows with wider range, no half-res drops, and crisper nighttime local-light shadows (Classic + Native).',
    control: 'toggle',
  },
  {
    key: 'weatherFix',
    label: 'Dynamic Weather Fix (Experimental)',
    description: 'Fixes stuck weather locks, seasonal schedule progression, and day-0 forecast wraparound (ported from sov87/larp-weather-fix). On by default.',
    control: 'toggle',
  },
  {
    key: 'cpuProfile',
    label: 'CPU Profile',
    description: 'Picks Subrender Workers and Async Compute for your CPU. Custom keeps your manual values.',
    control: 'select',
    choices: [['auto', 'Auto'], ['x3d', 'AMD X3D'], ['hybrid', 'Intel P+E cores'], ['safe', 'Safe'], ['custom', 'Custom']],
  },
  {
    key: 'asyncCompute',
    label: 'Async Compute Queue',
    description: 'Use a dedicated compute queue when the game submits async work. Choose Auto or 5 recording workers to allow it.',
    control: 'toggle',
  },
  {
    key: 'lazyPipelines',
    label: 'Lazy Pipeline Compilation',
    description: 'Developer/benchmark shortcut — keep Off for normal gameplay to avoid 2–8s single-threaded compile freezes.',
    control: 'toggle',
  },
  {
    key: 'subrenderWorkers',
    label: 'Subrender Workers',
    description: 'Auto keeps 5 recording workers with async compute and requests up to 8 when it is off. Manual choices above 5 disable game async compute.',
    control: 'select',
    choices: [['0', 'Auto'], ...pairChoices('5', '6', '7', '8')],
  },
  {
    key: 'fineHair',
    label: 'Finer hair',
    description: 'On by default. Thinner hair strands and less blur on hair close up, with DLSS or DLAA in Native. No effect with FSR or XeSS. Changing it remakes two shaders at the next start; hair may shimmer more in motion.',
    control: 'toggle',
  },
  {
    key: 'dlssPreset',
    label: 'DLSS Super Resolution Preset',
    description: 'Applies when Ray Reconstruction is off. Default requests M, or K on RTX 20/30 cards and DLSS runtimes older than 310.4.',
    control: 'select',
    choices: [['default', 'Default (M · RTX 20/30: K)'], ...pairChoices('O', 'N', 'M', 'L', 'K', 'J', 'E', 'D', 'C', 'B', 'A')],
  },
  {
    key: 'rrWater',
    label: 'Water in Ray Reconstruction',
    description: 'Off by default. Tells DLSS Ray Reconstruction where water is instead of the ground below it, which can calm water that flickers at night. GeForce RTX with Ray Reconstruction only. Classic also needs Async Compute on and is untested.',
    control: 'toggle',
  },
  {
    key: 'rrPreset',
    label: 'DLSS Ray Reconstruction Preset',
    description: 'Applies when Ray Reconstruction is on. Auto keeps your in-game choice. With no override, DLSS uses preset D.',
    control: 'select',
    choices: [['default', 'Auto (D)'], ...pairChoices('F', 'E', 'D')],
  },
  {
    key: 'dlssInt8',
    label: 'DLSS INT8 Acceleration (RTX 20/30)',
    description: 'Hardware INT8 Tensor Core kernels for DLSS SR & Ray Reconstruction on RTX 20/30 GPUs (dlssg_sm86). Auto accelerates RR (all modes) & SR Performance/Ultra Perf; Preset M/L forces INT8 on all quality modes including Quality. With the MFG Unlocker on, the INT8 package does DLSS frame generation itself and the Unlocker is not loaded (the two crash together).',
    control: 'select',
    choices: [
      ['off', 'Off (Stock FP16)'],
      ['auto-precision', 'Auto · Precision (INT8)'],
      ['auto-performance', 'Auto · Performance (INT8 2:4)'],
      ['m-int8', 'Preset M · Precision (INT8)'],
      ['m-perf', 'Preset M · Performance (INT8 2:4)'],
      ['l-int8', 'Preset L · Precision (INT8)'],
      ['l-perf', 'Preset L · Performance (INT8 2:4)'],
    ],
  },
  {
    key: 'dlssInt8FgEngine',
    label: 'DLSS INT8 Frame Generation Engine',
    description: 'Which model makes the extra frames when DLSS INT8 does Frame Generation. DLSS, the default, works as before. XeSS runs Intel\'s model on the Tensor Cores instead, at 2× to 4×. It needs NVIDIA driver 580 or newer, and Frame Generation on with DLSS as its generator.',
    control: 'segmented',
    choices: [['dlss', 'DLSS'], ['xess', 'XeSS (2×–4×)']],
  },
  {
    key: 'mipBias',
    label: 'Texture Mip Bias',
    description: 'Stable sharpens upscaled textures without stacking on a negative game bias. Auto-soft uses the render scale alone. Auto sharpens further. If fabric or fine patterns show moiré or shimmer, choose Off here and set Upscaler Sharpening to 0 (Off). You can also enter an offset such as -0.6.',
    control: 'bias',
    choices: pairChoices('stable', 'auto-soft', 'auto', 'off'),
  },
  {
    key: 'memoryGovernor',
    label: 'Graphics memory governor',
    description: 'Off by default. Frees unused textures early, before Windows moves the game out of graphics memory. Try it if the game stutters when graphics memory runs short, most likely with 6 or 8 GB. Off keeps more textures ready. The basic memory limits always stay on.',
    control: 'toggle',
  },
  {
    key: 'streamBudget',
    label: 'Stream Budget',
    description: 'Caps texture and geometry streaming memory requested by the title.',
    control: 'integer',
    min: 1,
    placeholder: 'Default',
    unit: 'MB',
  },
  {
    key: 'cardBudget',
    label: 'Card VRAM Budget',
    description: 'Caps the VRAM allocation budget used by the compatibility layer.',
    control: 'integer',
    min: 1,
    placeholder: 'Default',
    unit: 'MB',
  },
  {
    key: 'keptMipsMb',
    label: 'VRAM Mip Cache',
    description: 'VRAM reserved for keeping streamed texture mips resident (2048 MB recommended on 16 GB+ GPUs).',
    control: 'integer',
    min: 1,
    placeholder: 'Auto',
    unit: 'MB',
  },
  {
    key: 'dstorageCacheGb',
    label: 'DirectStorage Cache Cap',
    description: 'Maximum decoded data kept in the DirectStorage disk cache.',
    control: 'integer',
    min: 0,
    placeholder: '256',
    unit: 'GB',
  },
  {
    key: 'mfgUnlocker',
    label: 'Custom MFG-Unlocker DLL',
    description: 'Optional override DLL path. Leave blank to use the built-in verified mfg/MFGUnlocker.dll.',
    control: 'dll',
  },
  {
    key: 'ultimateEdition',
    label: 'Ultimate Edition',
    description: 'Owned add-on entitlement · 9PN4LLBR8RCH',
    control: 'toggle',
  },
  {
    key: 'viceCityPack',
    label: 'Bonus Add-On Pack',
    description: 'Owned add-on entitlement · 9PLVSSH8849X',
    control: 'toggle',
  },
]

export const settingsTabs: { id: SettingsTab; label: string }[] = [
  { id: 'graphics', label: 'Display' },
  { id: 'upscaling', label: 'Upscaling' },
  { id: 'raytracing', label: 'Ray Tracing' },
  { id: 'hdrfx', label: 'HDR & FX' },
  { id: 'world', label: 'World' },
  { id: 'interface', label: 'Interface' },
  { id: 'sound', label: 'Sound' },
  { id: 'keybinds', label: 'Controls' },
  { id: 'game', label: 'Game & Paths' },
  { id: 'advanced', label: 'Advanced' },
  { id: 'debug', label: 'Debug' },
]

export interface KeybindActionMeta {
  key: string
  label: string
  pad: string
  description: string
}

export interface KeybindGroupMeta {
  title: string
  description?: string
  collapsible?: boolean
  actions: KeybindActionMeta[]
}

export const sprintModeOptions: SegmentedOption[] = [
  { value: 'tap', label: 'Tap A' },
  { value: 'holda', label: 'Hold A' },
  { value: 'click', label: 'Click LS' },
  { value: 'hold', label: 'Hold LS' },
]

export const promptStyleOptions: SegmentedOption[] = [
  { value: 'auto', label: 'Auto (PC)' },
  { value: 'keys', label: 'PC Keys' },
  { value: 'xbox', label: 'Xbox' },
  { value: 'playstation', label: 'PlayStation' },
]

export const autoCenterOptions: SegmentedOption[] = [
  { value: 'auto', label: 'Auto (1.5s)' },
  { value: 'off', label: 'Off' },
  { value: 'on', label: 'Stock' },
]

export const keybindGroups: KeybindGroupMeta[] = [
  {
    title: 'Native PC Actions',
    actions: [
      { key: 'Headlights', label: 'Headlights', pad: 'Native', description: 'Toggles vehicle headlights without ducking (H by default).' },
      { key: 'QuickThrow', label: 'Quick Throw / Detonate', pad: 'Native', description: 'Throws equipped throwable while aiming and detonates explosives (G by default).' },
      { key: 'SwitchShoulder', label: 'Swap Camera Shoulder', pad: 'Native', description: 'Swaps left/right aiming shoulder without jumping (X by default).' },
      { key: 'Dive', label: 'Dive Underwater', pad: 'Native', description: 'Dives underwater while swimming (Ctrl by default).' },
      { key: 'VehicleAim', label: 'Drive-By Aim', pad: 'Native', description: 'Aims from cars and boats without braking or opening the Weapon Wheel (RMB by default).' },
      { key: 'Focus', label: 'Focus / Special Ability', pad: 'LS+RS', description: 'Single-button Focus / Special trigger (CapsLock or Mouse4 by default).' },
    ],
  },
  {
    title: 'Vehicles & Aircraft',
    actions: [
      { key: 'Handbrake', label: 'Handbrake', pad: 'Car A', description: 'Car handbrake while driving; Space stays Jump on foot and boats.' },
      { key: 'AircraftYawLeft', label: 'Aircraft Yaw Left', pad: 'Air X', description: 'Rudder yaw left while flying planes, helicopters, or blimps (Q by default).' },
      { key: 'AircraftYawRight', label: 'Aircraft Yaw Right', pad: 'Air B', description: 'Rudder yaw right while flying planes, helicopters, or blimps (E by default).' },
      { key: 'AircraftThrottle', label: 'Aircraft Throttle', pad: 'Air RT', description: 'Aircraft only. Set both Aircraft Throttle and Aircraft Brake to pitch with W/S.' },
      { key: 'AircraftBrake', label: 'Aircraft Brake', pad: 'Air LT', description: 'Aircraft only. Set both Aircraft Throttle and Aircraft Brake to pitch with W/S.' },
    ],
  },
  {
    title: 'Movement & Sprint',
    actions: [
      { key: 'MoveUp', label: 'Move Forward / Accelerate', pad: 'LS Up', description: 'Walk, run, or accelerate vehicles forward.' },
      { key: 'MoveDown', label: 'Move Backward / Brake', pad: 'LS Down', description: 'Walk backward or brake/reverse vehicles.' },
      { key: 'MoveLeft', label: 'Move Left / Steer Left', pad: 'LS Left', description: 'Strafe or steer left.' },
      { key: 'MoveRight', label: 'Move Right / Steer Right', pad: 'LS Right', description: 'Strafe or steer right.' },
      { key: 'Sprint', label: 'Auto-Sprint Key (Optional)', pad: 'Sprint', description: 'Optional extra auto-sprint key (Shift already sprints via A on Classic scheme).' },
    ],
  },
  {
    title: 'Combat & Actions',
    actions: [
      { key: 'RT', label: 'Fire / Attack', pad: 'RT', description: 'Primary trigger (shoot on foot, fire in vehicles).' },
      { key: 'LT', label: 'Aim / Brake', pad: 'LT', description: 'Left trigger (aim on foot, cinematic speed down).' },
      { key: 'A', label: 'Run / Sprint / Confirm', pad: 'A', description: 'Hold Shift to run/sprint on Classic scheme; Enter confirms menus.' },
      { key: 'B', label: 'Reload / Cancel / Melee', pad: 'B', description: 'Reload weapon, melee, or go back in menus.' },
      { key: 'X', label: 'Jump / Climb / Boat Jump', pad: 'X', description: 'Jump, climb, boat jump, or Cinematic Auto Drive.' },
      { key: 'Y', label: 'Enter / Exit Vehicle', pad: 'Y', description: 'Enter, hijack, or exit vehicles.' },
      { key: 'LB', label: 'Weapon Wheel', pad: 'LB', description: 'Hold Tab for Weapon Wheel (mouse selects; scroll cycles items).' },
      { key: 'RB', label: 'Cover / Car Fire', pad: 'RB', description: 'Take cover on foot or fire from vehicles.' },
      { key: 'LS', label: 'Crouch / Horn / Gear', pad: 'LS', description: 'Crouch on foot, horn in cars, landing gear in aircraft.' },
      { key: 'RS', label: 'Look Behind', pad: 'RS', description: 'Look behind on foot and in vehicles (C or Middle Click).' },
    ],
  },
  {
    title: 'Menus & D-Pad',
    actions: [
      { key: 'Menu', label: 'Pause Menu', pad: 'Menu', description: 'Opens the game pause menu and map.' },
      { key: 'View', label: 'Change Camera', pad: 'View', description: 'Cycles camera distance and first-person view.' },
      { key: 'DpadUp', label: 'D-Pad Up / Phone', pad: 'D-Up', description: 'Opens phone / navigates up.' },
      { key: 'DpadDown', label: 'D-Pad Down', pad: 'D-Down', description: 'Character wheel / radar zoom.' },
      { key: 'DpadLeft', label: 'D-Pad Left', pad: 'D-Left', description: 'Left contextual action / radio.' },
      { key: 'DpadRight', label: 'Interact / D-Pad Right', pad: 'D-Right', description: 'Context interact, partner menu, and headlights fallback (E or Right).' },
    ],
  },
  {
    title: 'Tequila Hotkeys',
    description: 'Remove a key to turn its hotkey off. A game control on the same key has it first.',
    actions: [
      { key: 'ToggleNeuralRendering', label: 'Neural Rendering', pad: 'Hotkey', description: 'Turns DLSS 5 Neural Rendering on or off while you play (F3 by default).' },
      { key: 'ToggleOnFoot', label: 'Keyboard Driving', pad: 'Hotkey', description: 'Switches keys between driving and on-foot actions (F5 by default).' },
      { key: 'ToggleCursorLock', label: 'Release Mouse', pad: 'Hotkey', description: 'Releases the mouse from the game window and takes it back (F6 by default).' },
      { key: 'ToggleFirstPerson', label: 'First Person', pad: 'Hotkey', description: 'Changes between first and third person (F7 by default).' },
      { key: 'CycleAutoCenter', label: 'Vehicle Camera Auto-Center', pad: 'Hotkey', description: 'Goes through the auto-center modes (F8 by default).' },
      { key: 'Screenshot', label: 'Screenshot', pad: 'Hotkey', description: 'Saves a screenshot as PNG (F12 by default). Remove the key to turn it off.' },
    ],
  },
  {
    title: 'Minigame Right-Stick Controls',
    collapsible: true,
    actions: [
      { key: 'RightStickMouse', label: 'Hold for Mouse Right-Stick', pad: '360° RS', description: 'Hold Alt to steer the 360° Right Stick with mouse during hotwiring, lockpicking, or fishing (auto-activates in detected minigames).' },
      { key: 'LookUp', label: 'Right Stick Up', pad: 'RS Up', description: 'Keyboard Right Stick up fallback (I by default).' },
      { key: 'LookDown', label: 'Right Stick Down', pad: 'RS Down', description: 'Keyboard Right Stick down fallback (K by default).' },
      { key: 'LookLeft', label: 'Right Stick Left', pad: 'RS Left', description: 'Keyboard Right Stick left fallback (J by default).' },
      { key: 'LookRight', label: 'Right Stick Right', pad: 'RS Right', description: 'Keyboard Right Stick right fallback (L by default).' },
    ],
  },
]

/** Player-facing Graphics tab — Display & Window section. */
export const graphicsTabFields: string[] = [
  'console',
  'display_mode',
  'aspectRatio',
  'resolution',
  'aspect_ratio',
  'supersampling',
  'stretch',
  'ultrawide',
  'allowTearing',
  'vsync',
  'frame_rate',
  'frameCap',
  'pace',
  'sync_interval',
  'scaling_mode',
  'adapter',
  'dark_title',
  'cutscene_bars',
  'pause_bars',
]

/** HDR, Exposure & Color section under Graphics. */
export const hdrColorFields: string[] = [
  'hdr',
  'hdr_peak_brightness',
  'hdr_black_level',
  'hdr_brightness',
  'hdr_paper_white',
  'hdr_brightness_multiplier',
  'hdr_peak_nits',
  'dolby_vision',
  'exposure',
  'gamma',
  'color_temperature',
  'yellow_filter',
]

// The Aspect ratio choice is adapted from VK (GPL-3.0-or-later, `launcher/src/controls.ts` of 3592afcf, by skuzadev):
// it only picks a Resolution, which is all that is saved, so it is the same in both engines.
export const aspectRatios = ['16:9', '16:10', '21:9', '32:10', '32:9', '3:2', '4:3'] as const
export type Aspect = (typeof aspectRatios)[number]

const sides = (size: string): [number, number] => size.split('x').map(Number) as [number, number]

/** The shape of a size, within 3 %. */
export function resolutionAspect(size: string): Aspect | undefined {
  const [width, height] = sides(size)
  if (!width || !height) return undefined
  return aspectRatios.find(ratio => {
    const [x, y] = ratio.split(':').map(Number)
    const a = width * y
    const b = height * x
    return Math.max(a, b) * 100 <= Math.min(a, b) * 103
  })
}

/** The Resolution a shape stands for: the one chosen if it has that shape, else the largest that fits the screen. */
export function resolutionForAspect(
  aspect: string,
  current: string,
  sizes: readonly string[],
  display?: { displayWidth?: number | null; displayHeight?: number | null },
): string {
  if (aspect === 'default') return 'default'
  if (resolutionAspect(current) === aspect) return current
  const group = sizes.filter(size => resolutionAspect(size) === aspect)
  const fits = group.find(size => {
    const [width, height] = sides(size)
    return width <= (display?.displayWidth || 2560) && height <= (display?.displayHeight || 1440)
  })
  return fits ?? group.at(-1) ?? current
}

/** The game's own sizes (`TITLE_SIZES` in crates/larp-game/src/settings.rs), the largest first. */
const titleSizes: readonly [number, number][] = [[3840, 2160], [2560, 1440], [1920, 1080], [1664, 936], [1280, 720]]

/**
 * What Resolution on Auto comes to (`auto_size` and `output_size` in src-tauri/src/hardware.rs); undefined while the screen is unknown.
 * `inFile`: the Resolution chosen in the game's menu, which counts before the screen.
 */
export function autoResolution(
  launch: { console: string; ultrawide: boolean; engine?: string; display?: string },
  display?: {
    displayWidth?: number | null
    displayHeight?: number | null
    monitors?: readonly { index: number; width: number; height: number }[]
  } | null,
  inFile?: string | null,
): string | undefined {
  // (Ultrawide takes the screen's size in the place of one of the game's own.)
  if (inFile && !(launch.ultrawide && titleSizes.some(([w, h]) => `${w}x${h}` === inFile))) return inFile
  // The screen Native is told to start on (`launch_display` in hardware.rs), else the primary one.
  const picked = launch.engine === 'native' ? display?.monitors?.find(m => String(m.index) === launch.display) : undefined
  const width = picked?.width ?? display?.displayWidth
  const height = picked?.height ?? display?.displayHeight
  if (!width || !height) return undefined
  if (launch.ultrawide) return `${width}x${height}`
  const most = launch.console === 'series-x' ? 3840 : 1920
  const [w, h] = titleSizes.find(size => size[0] <= Math.min(width, most) && size[1] <= height) ?? titleSizes[titleSizes.length - 1]
  return `${w}x${h}`
}

/** DualSense options shown on the Controls page. */
export const dualsenseFields: string[] = [
  'dsTriggers',
  'dsTriggerStrength',
  'dsLightbar',
  'xboxLed',
  'xboxTriggers',
  'dsHaptics',
  'dsHapticsGainDb',
  'dsSpeaker',
  'dsPhoneCalls',
  'dsSpeakerGainDb',
  'dsPs5Feel',
  'dsHapticsLog',
]

/** Post-processing, screen effects & weather toggles shown under Graphics. */
export const postfxFields: string[] = [
  'depth_of_field',
  'vignette',
  'aim_vignette',
  'dark_edges',
  'screen_overlay',
  'darkening_strength',
  'heat_haze',
  'lens_flare',
  'motion_blur',
  'motion_blur_limit',
  'motion_blur_scale',
  'taa',
  'fogFilter',
  'rain_fix',
  'weather',
  'sharpShadows',
]

/** World detail, population & texture streaming shown under Game & Paths. */
export const worldFields: string[] = [
  'draw_scale',
  'crowd_density',
  'traffic_density',
  'texture_detail',
  'consoleDetail',
  'sharper_textures',
  'mip_bias',
]

/** Camera controls shown under Game & Paths. */
export const cameraFields: string[] = [
  'first_person',
  'first_person_fov',
  'third_person_fov',
  'first_person_key',
  'pad_first_person',
  'first_person_prompt',
]

/** F10 menu, F9 performance overlay & HUD controls shown under Game & Paths. */
export const interfaceOverlayFields: string[] = [
  'f10_style',
  'perfOverlay',
  'overlay_mode',
  'overlay_key',
  'panel_side',
  'panel_scale',
  'panel_opacity',
  'perf_alerts',
  'hidePipelineBanner',
  'hud_placement',
  'hud_scale',
  'camera_notice',
]

/** Dedicated Upscaling & Frame Gen tab fields. */
export const upscalingCoreFields: string[] = [
  'upscaler',
  'upscaler_mode',
  'upscaler_sharpening',
  'upscaler_sharpener',
  'dlssPreset',
  'dlss_preset',
  'fineHair',
  'dlssInt8',
  'dlssInt8FgEngine',
  'fsr4_int8',
]

export const frameGenFields: string[] = [
  'frame_generation',
  'frame_generator',
  'fgFillGaps',
  'optiscalerXefg',
  'optiscalerXefgMultiplier',
  'useMfgUnlocker',
  'xemfgStandalone',
  'fgCamera',
  'reflex',
  'frame_warp',
  'frame_warp_reach',
]

export const neuralRenderingFields: string[] = [
  'neural_rendering',
  'neural_rendering_scale',
  'nr_preset',
  'nr_style',
  'nr_passes',
  'nr_color_tone',
  'nr_intensity',
  'nr_structure',
  'nr_tone',
  'nr_skin',
]

export const upscalingTabFields: string[] = [
  ...upscalingCoreFields,
  ...frameGenFields,
  ...neuralRenderingFields,
]

/** Dedicated Ray Tracing & Lighting tab fields. */
export const rayTracingCoreFields: string[] = [
  'ray_tracing',
  'ray_reconstruction',
  'rrPreset',
  'rrWater',
  'rr_preset',
  'beer_rr',
  'path_tracing',
  'standalone_rtao',
  'full_reflections',
  'steadyLight',
  'rtFarObjects',
  'distant_rt_shadows',
]

export const rayTracingHwFields: string[] = [
  'hw_rt_host',
  'hw_rt_positions',
  'hw_rt_compact',
]

export const rayTracingFallbackFields: string[] = [
  'light_estimate',
  'neutral_probe',
  'reflection_estimate',
  'mirror_light',
  'fog_cap',
  'water_light',
  'shadow_lift',
]

export const rayTracingTabFields: string[] = [
  ...rayTracingCoreFields,
  ...rayTracingHwFields,
  ...rayTracingFallbackFields,
]

/** The Sound page, after COROQ 1.5.1 (GPL-3.0-or-later). Only the native engine has it. */
export const soundTabFields: string[] = [
  'audio_device',
  'audio_volume',
  'dsp_gain',
  'audio_mute_background',
  'audio_speakers',
  'audio_latency',
  'audio_cores',
  'audio_realtime',
]

/** Game & everyday paths tab (launch preference + core user directories). */
export const gameTabLaunchFields: string[] = [
  'engine',
  'skipIntro',
  'skip_intro',
  'fastStartup',
  'skip_start',
  'keep_awake',
  'pause_idle',
  'screenshot_folder',
  'weatherFix',
  'allowDevUpdates',
]
export const gameTabPathKeys: (keyof Paths)[] = ['gameDir', 'larpExe', 'dataDir', 'cacheDir', 'bindings']

/** Advanced tuning fields moved cleanly out of everyday tabs. */
export const advancedEngineFields: string[] = [
  'cpuProfile',
  'asyncCompute',
  'lazyPipelines',
  'subrenderWorkers',
  'prepareMode',
  'preload_workers',
  'record_side',
  'nvapi_cvv',
  'leave_out',
  'mipBias',
  'streamBudget',
  'memoryGovernor',
  'cardBudget',
  'keptMipsMb',
  'texturePolicy',
  'quadPrewarm',
  'smoothTurns',
  'rainBarriers',
  'amdFoliageFix',
  'rdna2ShadowFix',
  'fsrFgMotion',
  'waterSparkles',
  'dstorageCacheGb',
]

export const advancedOverrideFields: string[] = ['mfgUnlocker', 'ultimateEdition', 'viceCityPack']

/** Friendly player-facing description overrides for common settings.ini fields. */
export const friendlyDescriptions: Record<string, string> = {
  display_mode: 'Borderless fills the whole monitor with Direct Flip and instant Alt+Tab (default). Windowed uses a standard movable frame. Alt+Enter toggles anytime.',
  hdr: "HDR10 is the game's own HDR picture. RenoDX HDR rolls bright highlights off softly, keeps their colour and protects contrast in the shadows. Both need an HDR display with HDR turned on in Windows; otherwise the game stays in SDR. Applies on next launch.",
  resolution: 'Output display resolution.',
  frame_rate: 'Target frame-rate cap. Leave Auto or pick 60 for smooth pacing.',
  upscaler: 'Render at a lower internal resolution and reconstruct cleanly with DLSS, FSR, or XeSS.',
  upscaler_mode: 'Higher quality renders more native pixels; Performance gives more FPS. Native / DLAA renders at full resolution for the best image (needs the most VRAM; Series S supports DLAA and Native renderer FSR Native AA at selected resolutions up to 2560×1440).',
  neural_rendering: 'Experimental DLSS 5 lighting and detail. Requires native Windows, a current driver and an active upscaler. Install the signed RTX 50 or unsigned openNR RTX 20/30/40 package in Runtimes. Force on skips VRAM pressure, over-budget, guardrail and backoff pauses; it can overfill the card\'s memory and cause stutter. Uses more VRAM and reduces FPS.',
  nr_preset: 'Selects DLSS 5 model preset (Auto, A, B or 3; B is the newer, faster model). Unavailable presets fall back to the DLL default; changing reloads the model.',
  nr_style: 'Selects DLSS 5 look (DLSSNR.Style): Standard (0), Natural (1), Cinematic (2) or Style 3 (3). Applies live.',
  frame_warp: 'Experimental camera correction just before display. Requires an RTX GPU, an upscaler and nvngx_latewarp.dll from Runtimes. Works with frame generation off or set to DLSS.',
  frame_warp_reach: 'Limits rotation per frame. Values above the default of 1.9° can smear the edges of the image.',
  ray_reconstruction: 'DLSS Ray Reconstruction cleans up ray tracing instead of the game\'s own denoisers. Requires nvngx_dlssd.dll in Runtimes. Force on keeps it and Max Ray Tracing active on cards under 10 GB, where Frame Generation or low memory would pause them. It can overfill the card\'s memory and cause stutter.',
  beer_rr: 'Beer RR reflections: sharper and cleaner on water, wet roads, glass and cars. Needs a GeForce RTX card, best with 12 GB or more. Turning it on also turns on DLSS and Ray Reconstruction (applies on next launch).',
  ray_tracing: 'Ray-traced light, shadows and reflections. Off is faster and uses less video memory, with darker rooms and simpler reflections. The same switch as in the game\'s F10 menu. Requires Native (applies on next launch).',
  path_tracing: 'Experimental path tracing. Lite traces contact shadows and fills reflection guides; Full adds sun shadows and diffuse bounce. Requires Native, DLSS Ray Reconstruction and DXR 1.1.',
  sharper_textures: 'Loads textures based on screen resolution rather than the smaller DLSS/FSR render resolution, and keeps loading texture detail above ~100 km/h. Great for blurry roads at lower upscaling modes or high-speed driving. Uses more VRAM — keep off when video memory is almost full. Requires Native (takes effect immediately).',
  upscaler_sharpening: 'Post-upscale sharpening strength (HDR-safe AMD RCAS/CAS for DLSS, built-in RCAS for FSR). If fabric or fine patterns show moiré or shimmer, set this to 0 (Off) and Texture Mip Bias (Advanced) to Off.',
  upscaler_sharpener: 'DLSS sharpening filter: RCAS prevents halos and damps RT grain (default); CAS adds extra micro-contrast pop.',
  frame_generation: 'Inserts generated frames between rendered frames for smoother motion (FSR is 2×; XeSS is 2× on NVIDIA/AMD and up to 4× on Intel Arc).',
  frame_generator: 'DLSS uses NVIDIA Streamline (2×–4×); FSR works on any GPU (2×); XeSS runs at 2× on NVIDIA/AMD and 2×–4× on Intel Arc.',
  reflex: 'Reduces input latency, especially helpful with DLSS Frame Generation.',
  texture_detail: 'Lowering texture detail saves VRAM on 8 GB GPUs.',
  full_reflections: 'Reflections in water and glass look sharper. Costs some FPS.',
  motion_blur: 'Camera and object motion blur.',
  depth_of_field: 'Experimental. Off keeps distant scenes and backgrounds sharp. Cutscenes only blurs while a cutscene plays and not while you play (Native engine, game build 1.0.2.1).',
  vignette: 'Experimental. Off removes corner darkening; uses translated composite shader on next launch.',
  aim_vignette: 'Experimental (build 1.0.2.1). Off removes extra dark vignette when aiming or driving fast.',
  dark_edges: 'Experimental (partial). Off removes dark top/bottom/side screen gradients; re-enable if blocky artifacts appear.',
  heat_haze: 'Experimental. Off skips heat shimmer distortion in early composite & scattering while keeping sky/atmosphere intact.',
  draw_scale: 'How far objects and grass are drawn. Default is 100% (the game\'s own). Above 100% increases CPU draw calls and VRAM usage significantly; below 100% helps 6–8 core CPUs and ultrawide displays. Changes apply live.',
  crowd_density: 'How many pedestrians spawn. Lower cuts CPU AI and draw load; changes apply live.',
  traffic_density: 'How many road and parked vehicles spawn. Lower cuts CPU simulation and draw load; changes apply live.',
  gamma: 'Display brightness curve. Auto matches the console default (2.40).',
  f10_style: "Tequila: translucent Liquid Glass menu (default). Game: dark monochrome style matching the game's own pause and settings menu. Applies immediately.",
  aspect_ratio: 'Native renderer INI aspect ratio for 2560x1440 (e.g. 21:9 gives 3440x1440). Applies on next launch. The Aspect ratio selector above updates Resolution for both engines.',
  supersampling: 'Renders larger than Resolution and downsamples to fit. Up to 3840x2160 (2560x1440 on Series S). Requires Native; applies on next launch.',
  dlss_preset: 'Native INI override for the DLSS Super Resolution model (K/J/M/L). Changes apply immediately.',
  rr_preset: 'Native INI override for the Ray Reconstruction model (D/E/F). Auto uses preset D.',
  mip_bias: 'Native INI texture LOD bias. Below 0 sharpens textures (may shimmer). Stable tracks the upscaler render scale safely. Applies on next launch.',
  skip_intro: 'Native INI intro video setting. On skips videos before the menu; All skips the menu background movies too.',
  nr_passes: 'Runs DLSS 5 Neural Rendering on its own output up to 10 times. Each pass adds GPU time and VRAM usage; changing reloads the model.',
  nr_color_tone: 'How much of DLSS 5 color grading to blend in. At 0% only lighting and detail change; below 100% adds a color pass.',
  color_temperature: 'Cool the scene toward blue (-100%) or warm it toward yellow (+100%). Interface colors stay untouched.',
  darkening_strength: 'Scale dark screen edges and the screen overlay together. Custom follows their individual switches.',
  hw_rt_host: 'Uses the GPU hardware ray-tracing structure builder (fixed in Native).',
  hw_rt_positions: 'Always exposes hit triangle positions to ray shaders (fixed in Native).',
  hw_rt_compact: 'Compacts ray-tracing acceleration structures when requested by the title (fixed in Native).',
}

export interface SegmentedOption {
  value: string
  label: string
  matches?: string[]
  disabled?: boolean
  title?: string
}

export const segmentedTitleControls: Record<string, SegmentedOption[]> = {
  depth_of_field: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'cutscenes', label: 'Cutscenes only' },
    { value: 'on', label: 'On' },
  ],
  display_mode: [
    { value: 'default', label: 'Borderless', matches: ['default', 'borderless'] },
    { value: 'windowed', label: 'Windowed' },
  ],
  hdr: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'HDR10', title: "The game's own HDR picture (BT.2020 PQ)." },
    { value: 'renodx', label: 'RenoDX HDR', title: "HDR10 (BT.2020 PQ) with perceptual grading of the scene: soft highlight roll-off, hues kept, shadow contrast protected without crushed blacks. The interface is left as it is." },
  ],
  dolby_vision: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'auto', label: 'Auto', title: "Suppresses HDR10 metadata only while Windows reports Dolby Vision output." },
    { value: 'on', label: 'On', title: "Always suppresses HDR10 metadata so Windows handles Dolby Vision processing." },
  ],
  frame_rate: [
    { value: 'default', label: 'Auto' },
    { value: '20', label: '20' },
    { value: '25', label: '25' },
    { value: '30', label: '30' },
    { value: '40', label: '40' },
    { value: '60', label: '60' },
    { value: '80', label: '80' },
    { value: '100', label: '100' },
    { value: '120', label: '120' },
    { value: '144', label: '144' },
    { value: '240', label: '240' },
  ],
  upscaler: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'dlss', label: 'DLSS' },
    { value: 'fsr', label: 'FSR' },
    { value: 'xess', label: 'XeSS' },
  ],
  neural_rendering: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
    { value: 'force on', label: 'Force on' },
  ],
  nr_preset: [
    { value: 'default', label: 'Auto', matches: ['default', '0'] },
    { value: '1', label: 'A' },
    { value: '2', label: 'B' },
    { value: '3', label: '3' },
  ],
  nr_style: [
    { value: 'default', label: 'Standard', matches: ['default', 'standard', '0'] },
    { value: 'natural', label: 'Natural', matches: ['natural', '1'] },
    { value: 'cinematic', label: 'Cinematic', matches: ['cinematic', '2'] },
    { value: '3', label: 'Style 3', matches: ['3', 'style 3'] },
  ],
  frame_warp: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  frame_warp_reach: [
    { value: '1.0', label: '1°' },
    { value: '1.5', label: '1.5°' },
    { value: 'default', label: '1.9°', matches: ['default', '1.9'] },
    { value: '2.5', label: '2.5°' },
    { value: '3.0', label: '3°' },
    { value: '4.0', label: '4°' },
  ],
  ray_tracing: [
    { value: 'off', label: 'Off' },
    { value: 'hardware', label: 'On', matches: ['default', 'hardware', 'software'] },
  ],
  path_tracing: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'lite', label: 'Lite' },
    { value: 'full', label: 'Full' },
  ],
  standalone_rtao: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  sharper_textures: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  ray_reconstruction: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
    { value: 'force on', label: 'Force on' },
  ],
  beer_rr: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  upscaler_sharpener: [
    { value: 'default', label: 'RCAS', matches: ['default', 'rcas'] },
    { value: 'cas', label: 'CAS' },
  ],
  frame_generation: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: '2x', label: '2×' },
    { value: '3x', label: '3×' },
    { value: '4x', label: '4×' },
  ],
  frame_generator: [
    { value: 'default', label: 'Auto' },
    { value: 'dlss', label: 'DLSS' },
    { value: 'fsr', label: 'FSR' },
    { value: 'xess', label: 'XeSS' },
  ],
  reflex: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'on', label: 'On' },
    { value: 'boost', label: 'Boost' },
  ],
  texture_detail: [
    { value: 'default', label: 'Full', matches: ['default', 'full'] },
    { value: '1 level down', label: '−1 Level' },
    { value: '2 levels down', label: '−2 Levels' },
  ],
  full_reflections: [
    { value: 'off', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  taa: [
    { value: 'default', label: 'Auto' },
    { value: '0', label: 'Off (0)' },
    { value: '1', label: '1' },
    { value: '2', label: '2' },
  ],
  overlay_mode: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'mini', label: 'Mini' },
    { value: 'simple', label: 'Simple' },
    { value: 'full', label: 'Full' },
  ],
  f10_style: [
    { value: 'default', label: 'Tequila', matches: ['default', 'tequila'] },
    { value: 'game', label: 'Game' },
  ],
  panel_side: [
    { value: 'default', label: 'Left', matches: ['default', 'left'] },
    { value: 'right', label: 'Right' },
  ],
  hud_placement: [
    { value: 'default', label: 'Centered', matches: ['default', 'centered'] },
    { value: 'screen edges', label: 'Screen edges' },
  ],
  perf_alerts: [
    { value: 'default', label: 'Auto', matches: ['default', 'auto'] },
    { value: 'always', label: 'Always' },
    { value: 'off', label: 'Off' },
  ],
  first_person_key: [
    { value: 'default', label: 'F7', matches: ['default', 'f7'] },
    { value: 'off', label: 'Off' },
  ],
  aspect_ratio: [
    { value: 'default', label: '16:9', matches: ['default', '16:9'] },
    { value: '16:10', label: '16:10' },
    { value: '21:9', label: '21:9' },
    { value: '32:9', label: '32:9' },
    { value: '4:3', label: '4:3' },
  ],
  supersampling: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: '1.25', label: '1.25×' },
    { value: '1.5', label: '1.5×' },
    { value: '2', label: '2×' },
  ],
  weather: [
    { value: 'default', label: 'Game', matches: ['default', 'game'] },
    { value: 'rain', label: 'Rain' },
    { value: 'varied', label: 'Varied' },
  ],
  leave_out: [
    { value: 'default', label: 'Run', matches: ['default', 'run'] },
    { value: 'left out', label: 'Left out' },
  ],
  pace: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'auto', label: 'Auto' },
    { value: '1', label: '1' },
    { value: '2', label: '2' },
    { value: '4', label: '4' },
  ],
  dark_title: [
    { value: 'default', label: 'Auto', matches: ['default', 'auto'] },
    { value: 'off', label: 'Off' },
    { value: 'on', label: 'On' },
  ],
  skip_intro: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
    { value: 'all', label: 'All' },
  ],
  pause_idle: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: '1 min', label: '1 min' },
    { value: '5 min', label: '5 min' },
  ],
  screenshot_folder: [
    { value: 'default', label: 'Tequila', matches: ['default', 'tequila'] },
    { value: 'pictures', label: 'Pictures' },
    { value: 'captures', label: 'Captures' },
  ],
  dlss_preset: [
    { value: 'default', label: 'Auto' },
    { value: 'k', label: 'K' },
    { value: 'j', label: 'J' },
    { value: 'm', label: 'M' },
    { value: 'l', label: 'L' },
  ],
  rr_preset: [
    { value: 'default', label: 'Auto (D)' },
    { value: 'd', label: 'D' },
    { value: 'e', label: 'E' },
    { value: 'f', label: 'F' },
  ],
  audio_mute_background: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  audio_speakers: [
    { value: 'default', label: 'Auto', matches: ['default', 'auto'] },
    { value: 'stereo', label: 'Stereo' },
    { value: '5.1', label: '5.1' },
    { value: '7.1', label: '7.1' },
  ],
  audio_latency: [
    { value: 'default', label: 'Auto', matches: ['default', 'auto'] },
    { value: 'low', label: 'Low' },
    { value: 'safe', label: 'Safe' },
  ],
  audio_cores: [
    { value: 'default', label: 'Fast cores', matches: ['default', 'fast'] },
    { value: 'primary', label: 'One per core' },
    { value: 'all', label: 'Any core' },
  ],
  audio_realtime: [
    { value: 'default', label: 'Off', matches: ['default', 'off'] },
    { value: 'on', label: 'On' },
  ],
  motion_blur: [
    { value: 'default', label: 'Auto' },
    { value: 'off', label: 'Off' },
    { value: 'on', label: 'On' },
  ],
}

export function isBinarySwitchDef(def: Definition): boolean {
  return def.choices.length === 2 && def.choices[0] === 'off' && def.choices[1] === 'on'
}

/** Friendly labels for select-rendered choices (such as pad_first_person, whose 5 verbose options stay in a <select>). */
export const choiceLabels: Record<string, string> = {
  square_dpad_down: 'Square/X + D-Pad Down',
  triangle_dpad_down: 'Triangle/Y + D-Pad Down',
  stick_clicks: 'L3 + R3',
  steam_grip: 'Steam Grip',
}

/** Display order override for select-rendered settings so related chords sit together. */
export const choiceOrder: Record<string, readonly string[]> = {
  pad_first_person: ['off', 'square_dpad_down', 'triangle_dpad_down', 'stick_clicks', 'steam_grip'],
}

export function advancedGroup({ key }: Definition): string {
  if (key.includes('shadow') || key.startsWith('rt_') || key === 'bvh_quality') return 'Shadows & Ray Tracing'
  if (
    /(lighting|illumination|transmission|subsurface|volumetrics|lens_flares|timecycle)/.test(key) &&
    !key.startsWith('water_')
  ) {
    return 'Lighting & Global Illumination'
  }
  if (/(water|mirror|reflection|ssro)/.test(key)) return 'Water & Reflections'
  if (key.startsWith('vehicle_') || key.startsWith('ped_')) return 'World, Vehicles & Peds'
  if (/(lod|texture|tex_|mip|cull|imposter)/.test(key) && !key.startsWith('weapon_')) return 'LOD & Streaming'
  return 'World, Vehicles & Peds'
}

export const advancedGroups = [
  'Shadows & Ray Tracing',
  'Lighting & Global Illumination',
  'Water & Reflections',
  'LOD & Streaming',
  'World, Vehicles & Peds',
]

export const runtimeHighlights: Record<string, string> = {
  agility: 'Core D3D12',
  sdl: 'Window & Input',
  dlss: 'RTX Upscaling',
  'dlss-rr': 'RTX Ray Reconstruction',
  'dlss-latewarp': 'RTX Reflex 2 Frame Warp',
  'dlss-nr': 'Optional · RTX 50 signed',
  'dlss-nr-compat': 'Optional · RTX 20/30/40 unsigned',
  'dlss-int8': 'RTX 20/30 INT8 Acceleration',
  fsr: 'Universal FSR',
  xess: 'Intel XeSS SR + FG',
  streamline: 'DLSS Frame Gen + Reflex',
  mfg: 'RTX 20/30/40 DLSS FG Unlocker',
  virage: 'Optional · Benchmark',
}

/* Crisp 1.5px stroke monochrome SVG icons (100% inline, CSP 'self' compliant) */
export const icons = {
  setup: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.8 13.2 4v3.6c0 3.1-2.2 5.6-5.2 6.6-3-1-5.2-3.5-5.2-6.6V4L8 1.8Z"/><path d="m5.6 8 1.7 1.7 3.2-3.4"/></svg>`,
  brand: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="3"/><path d="M7.5 7.5 12 16.5l4.5-9" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  play: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.2 2.8a.6.6 0 0 1 .9-.52l8.1 4.8a.6.6 0 0 1 0 1.04l-8.1 4.8a.6.6 0 0 1-.9-.52V2.8Z"/></svg>`,
  stop: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3.5" y="3.5" width="9" height="9" rx="1.2"/></svg>`,
  shaders: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2 13.5 5.4v5.2L8 13.8 2.5 10.6V5.4L8 2.2Z"/><path d="M2.5 5.4 8 8.6l5.5-3.2M8 8.6v5.2"/></svg>`,
  clearShaders: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.8 4.4h10.4M6 4.4V2.8h4v1.6M4 4.4l.6 8.8h6.8l.6-8.8M6.7 7v3.8M9.3 7v3.8"/></svg>`,
  settings: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M2.5 4.2h11M2.5 8h11M2.5 11.8h11"/><circle cx="5.5" cy="4.2" r="1.5" fill="var(--bg-elevated)"/><circle cx="10.5" cy="8" r="1.5" fill="var(--bg-elevated)"/><circle cx="6.8" cy="11.8" r="1.5" fill="var(--bg-elevated)"/></svg>`,
  runtimes: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 13.5 5 8 8 2.5 5 8 2Z"/><path d="M2.5 8 8 11l5.5-3"/><path d="M2.5 11 8 14l5.5-3"/></svg>`,
  mods: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="2.5" y="9" width="4.5" height="4.5" rx="1"/><rect x="9" y="9" width="4.5" height="4.5" rx="1"/><path d="M11.25 2.5V7M9 4.75h4.5"/></svg>`,
  market: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 5.4h10l-.7 7.1a1 1 0 0 1-1 .9H4.7a1 1 0 0 1-1-.9L3 5.4Z"/><path d="M5.6 7.3V4.9a2.4 2.4 0 0 1 4.8 0v2.4"/></svg>`,
  trophies: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.6 2.5h6.8v3.6a3.4 3.4 0 0 1-6.8 0Z"/><path d="M4.6 3.7H2.3v.9a2.3 2.3 0 0 0 2.5 2.3M11.4 3.7h2.3v.9a2.3 2.3 0 0 1-2.5 2.3M8 9.5v4M5.4 13.5h5.2"/></svg>`,
  console: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="2.5" width="12" height="11" rx="1.8"/><path d="M4.8 6.4 7 8.4l-2.2 2M8.4 10.4h2.8"/></svg>`,
  palette: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="M8 2.2a5.8 5.8 0 0 1 0 11.6V2.2Z" fill="currentColor"/></svg>`,
  search: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="7.2" cy="7.2" r="4.5"/><path d="m10.8 10.8 2.8 2.8"/></svg>`,
  revert: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5.5H10a3.5 3.5 0 1 1 0 7H6.5"/><path d="M6.2 3.2 3.8 5.5l2.4 2.3"/></svg>`,
  folder: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.2A1.2 1.2 0 0 1 3.2 3h3l1.3 1.5h5.3A1.2 1.2 0 0 1 14 5.7v6.1a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8V4.2Z"/></svg>`,
  copy: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.2"/><path d="M10.5 5.5V3.7A1.2 1.2 0 0 0 9.3 2.5H3.7a1.2 1.2 0 0 0-1.2 1.2v5.6a1.2 1.2 0 0 0 1.2 1.2h1.8"/></svg>`,
  check: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m3.5 8.4 3 3 6-6.4"/></svg>`,
  shieldCheck: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 13 4v4c0 3.1-2.1 5.1-5 6-2.9-.9-5-2.9-5-6V4l5-2Z"/><path d="m5.8 8.1 1.5 1.5 3.1-3.3"/></svg>`,
  chevronUp: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m4.5 9.8 3.5-3.6 3.5 3.6"/></svg>`,
  chevron: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m4.5 6.2 3.5 3.6 3.5-3.6"/></svg>`,
  close: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="m4.2 4.2 7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>`,
  spark: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2v11.6M2.2 8h11.6M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>`,
  refresh: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13 8a5 5 0 1 1-1.3-3.4L13 6"/><path d="M13 2.8V6H9.8"/></svg>`,
  download: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.5v7.8M5 7.5 8 10.6l3-3.1M3 13h10"/></svg>`,
  upload: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 10.5V2.7M5 5.6 8 2.5l3 3.1M3 13h10"/></svg>`,
  info: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="M8 7.3v3.5"/><circle cx="8" cy="5.1" r=".6" fill="currentColor" stroke="none"/></svg>`,
  clock: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="M8 4.8V8l2.2 1.4"/></svg>`,
  arrowRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 8h9M8.8 4.2 12.5 8l-3.7 3.8"/></svg>`,
  chat: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M1.8 3.6A1.4 1.4 0 0 1 3.2 2.2h6.2a1.4 1.4 0 0 1 1.4 1.4v3.8a1.4 1.4 0 0 1-1.4 1.4H5.6L3.2 10.6V8.8A1.4 1.4 0 0 1 1.8 7.4V3.6Z"/><path d="M12.6 5.6h.2a1.4 1.4 0 0 1 1.4 1.4v3.6a1.4 1.4 0 0 1-1.4 1.4v1.8l-2.4-1.8H7.8a1.4 1.4 0 0 1-1.3-.9"/></svg>`,
  report: `<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M8 2.25 14.25 13.25H1.75Z" fill="#FFCC4D" stroke="#FFCC4D" stroke-width="1.6" stroke-linejoin="round"/><path d="M8 5.45v3.5" stroke="#1F2328" stroke-width="1.6" stroke-linecap="round"/><circle cx="8" cy="11.55" r=".9" fill="#1F2328"/></svg>`,
  kofi: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.2 4.4h9v5.2a3 3 0 0 1-3 3h-3a3 3 0 0 1-3-3V4.4Z"/><path d="M11.2 5.6h.9a1.9 1.9 0 0 1 0 3.8h-1"/><path d="M6.7 10.2S4.6 9 4.6 7.6a1.05 1.05 0 0 1 2.1-.4 1.05 1.05 0 0 1 2.1.4c0 1.4-2.1 2.6-2.1 2.6Z" fill="currentColor" stroke="none"/></svg>`,
  winMin: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M3.5 8.5h9"/></svg>`,
  winMax: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.5" y="3.5" width="9" height="9" rx="1"/></svg>`,
  winRestore: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true"><rect x="3.2" y="5" width="7.8" height="7.8" rx="1"/><path d="M5.5 5V3.8a1 1 0 0 1 1-1h5.8a1 1 0 0 1 1 1v5.8a1 1 0 0 1-1 1H11"/></svg>`,
  winClose: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true"><path d="m4 4 8 8M12 4l-8 8"/></svg>`,
}
