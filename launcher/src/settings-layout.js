// Where each graphics and tuning setting lives, by what a player wants to do. One home for each: the tabs, "Reset tab"
// and the search all read this table (tests/settings-layout.test.mjs holds it to the settings there are).
//
// `keys` are always seen. `more` wait behind "More options". `owns` have no row of their own: another row of the
// section sets them (the three frame generation modes and what makes the frames in each; one row for the two places a DLSS model is kept in).

export const settingsLayout = {
  graphics: [
    {
      title: 'Display & Window',
      keys: ['console', 'display_mode', 'aspectRatio', 'resolution', 'ultrawide', 'supersampling'],
      more: ['aspect_ratio', 'stretch', 'scaling_mode', 'adapter', 'dark_title', 'cutscene_bars', 'pause_bars'],
    },
    { title: 'Frame rate', keys: ['frame_rate', 'frameCap', 'vsync', 'allowTearing'], more: ['pace', 'sync_interval'] },
  ],
  upscaling: [
    {
      title: 'Upscaler',
      keys: ['upscaler', 'upscaler_mode', 'fsr_version', 'dlss_preset', 'upscaler_sharpening', 'upscaler_sharpener'],
      owns: ['dlssPreset'],
      more: ['dlssInt8', 'fsr4_int8', 'fineHair'],
    },
    {
      title: 'Neural Rendering (DLSS 5)',
      keys: ['optiscalerF5', 'neural_rendering', 'neural_rendering_scale', 'nr_style', 'nr_color_tone', 'nr_intensity'],
      more: ['nr_preset', 'nr_passes', 'nr_structure', 'nr_tone', 'nr_skin'],
    },
  ],
  framegen: [
    {
      title: 'Frame generation',
      keys: ['fgMaker', 'optiscalerFgInput', 'optiscalerFgOutput', 'frame_generation', 'cutscene_gate'],
      owns: ['frame_generator', 'useMfgUnlocker', 'optiscalerXefg', 'optiscalerXefgMultiplier', 'xemfgStandalone'],
      more: ['dlssInt8FgEngine', 'fgFillGaps', 'fgCamera', 'fsrFgMotion', 'mfgUnlocker'],
    },
    { title: 'Latency', keys: ['reflex', 'frame_warp', 'frame_warp_reach'] },
  ],
  raytracing: [
    {
      title: 'Ray Tracing & Path Tracing',
      // (VIPT takes the place of `path_tracing`, and its row puts that off.)
      keys: ['ray_tracing', 'vipt', 'vipt_profile', 'vipt_split', 'full_reflections', 'rtFarObjects', 'distant_rt_shadows', 'steadyLight', 'standalone_rtao'],
      owns: ['path_tracing'],
    },
    { title: 'Ray Reconstruction', keys: ['ray_reconstruction', 'rr_preset', 'beer_rr', 'rrWater', 'water_steady', 'water_brightness', 'water_sharpness'], owns: ['rrPreset'] },
    {
      title: 'Fallback Lighting (RT Off)',
      keys: ['light_estimate', 'light_estimate_probes', 'neutral_probe', 'reflection_estimate', 'reflection_estimate_outdoors', 'reflection_estimate_glass_sky', 'mirror_light', 'fog_cap', 'sun_shadow_layers', 'water_light', 'shadow_lift'],
    },
    { title: 'Hardware RT & Diagnostics', keys: [], more: ['hw_rt_host', 'hw_rt_positions', 'hw_rt_compact'] },
  ],
  hdrfx: [
    {
      title: 'HDR & Color',
      keys: [
        'hdr', 'hdr_peak_brightness', 'hdr_paper_white', 'hdr_brightness', 'hdr_black_level', 'exposure', 'gamma',
        'color_temperature', 'yellow_filter',
      ],
      more: ['dolby_vision', 'hdr_brightness_multiplier', 'hdr_peak_nits'],
    },
    {
      title: 'Effects & Weather',
      keys: [
        'motion_blur', 'motion_blur_scale', 'motion_blur_limit', 'depth_of_field', 'vignette', 'aim_vignette', 'dark_edges',
        'screen_overlay', 'darkening_strength', 'heat_haze', 'lens_flare', 'fogFilter', 'weather', 'rain_fix',
      ],
      more: ['taa', 'sharpShadows'],
    },
  ],
  world: [
    {
      title: 'World Detail & Textures',
      keys: ['draw_scale', 'crowd_density', 'traffic_density', 'texture_detail', 'consoleDetail', 'sharper_textures'],
      // (A start always hands on the launcher's bias, so settings.ini's never counts.)
      owns: ['mip_bias'],
      more: ['mipBias', 'smoothTurns'],
    },
    {
      title: 'Camera',
      keys: ['first_person', 'first_person_fov', 'third_person_fov', 'first_person_key', 'pad_first_person', 'first_person_prompt', 'photo_mode'],
    },
  ],
  interface: [
    {
      title: 'F10 Menu, F9 Overlay & HUD',
      keys: [
        'f10_style', 'menu_key', 'perfOverlay', 'overlay_mode', 'overlay_key', 'panel_corner', 'panel_scale', 'panel_opacity', 'perf_alerts',
        'hidePipelineBanner', 'hud_placement', 'hud_scale', 'camera_notice',
      ],
    },
  ],
  advanced: [
    { title: 'Performance', keys: ['cpuProfile', 'asyncCompute', 'subrenderWorkers', 'preinputPacing'] },
    { title: 'Shaders', keys: ['preload_workers'] },
    {
      title: 'Memory',
      keys: [
        'memoryGovernor', 'cardBudget', 'streamBudget', 'keptMipsMb', 'dstorageCacheGb',
        'gdeflateCacheMode', 'fastStreamDir', 'fastStreamCache',
      ],
    },
    { title: 'AMD Radeon fixes', keys: ['amdFoliageFix', 'rdna2ShadowFix', 'waterSparkles', 'amdAgs'] },
    { title: 'Compatibility & developer', keys: ['record_side', 'nvapi_cvv', 'leave_out', 'scriptFixes'] },
    { title: 'Overrides & Entitlements', keys: ['ultimateEdition', 'viceCityPack'] },
  ],
}

/** Every setting a section is the home of. */
export function sectionKeys(section) {
  return [...section.keys, ...(section.owns ?? []), ...(section.more ?? [])]
}

/** Every setting a tab is the home of: what "Reset tab" puts back. */
export function tabKeys(tab) {
  return (settingsLayout[tab] ?? []).flatMap(sectionKeys)
}

/**
 * What a section shows, and what it folds away: `more` for those who look for it, `idle` for rows that do nothing with
 * the choices made now. Nothing is left out.
 */
export function foldSection(section, isIdle) {
  const more = section.more ?? []
  return {
    shown: section.keys.filter(key => !isIdle(key)),
    more: more.filter(key => !isIdle(key)),
    idle: [...section.keys, ...more].filter(isIdle),
  }
}
