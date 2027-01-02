//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets. (First Tequila's, then those of this program alone.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/larp` `fsr_render_size`).
    UpscalerScale,
    /// The version FSR upscales with: 0 the one AMD's library picks, 3.1 FSR 3.1.
    FsrVersion,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// Native experimental Frame Warp & Async Reprojection (`larp_gpu::framewarp`):
    /// 0 off (default), 1 auto (NVIDIA Reflex 2 / Native), 2 nvidia, 3 native, 4 async.
    FrameWarp,
    /// How far that turns a picture at the most, in degrees.
    FrameWarpReach,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// How much brighter or darker the finished picture is under the interface, in EV: -2 to 2.
    Exposure,
    /// Temperature of the scene beneath the interface, from -1 (cool) to 1 (warm).
    Warmth,
    /// Request finer streaming levels under upscaling and at high speed.
    SharperTextures,
    /// Independent DLSS 5 histories and the fraction of the model's colour change to keep.
    NrPasses,
    NrColorTone,
    /// Where the radar lies on a picture wider than the interface: 0 in the interface's corner, 1 in the picture's.
    HudPlacement,
    /// How large the radar is: 0.5 to 1.5 of its usual size.
    HudScale,
    /// Memory of the card's the processor writes, from NVIDIA's driver where Windows has none: 0 off, 1 on.
    NvapiCvv,
    /// Which sharpening filter runs on DLSS output (`larp_gpu::sharpen`):
    /// 0 AMD RCAS (default), 1 AMD CAS.
    Sharpener,
    /// DLSS Ray Reconstruction: 0 off, 1 on.
    RayReconstruction,
    PathTracing,
    StandaloneRtao,
    /// VIPT's path traced light, which of its profiles, and whether the left half of the picture keeps the game's own.
    Vipt,
    ViptProfile,
    ViptSplit,
    /// DLSS's model, as NGX's number for it (11 K, 13 M); not chosen: M, and K at the full size.
    DlssPreset,
    /// Ray Reconstruction's (4 D, 5 E); not chosen: the library's own choice.
    RrPreset,
    /// The player's own build of FSR 4's upscaler in the place of AMD's: 0 off, 1 on.
    Fsr4Int8,
    /// DLSS 5 neural rendering on the finished picture
    /// (`larp_gpu::dlss::nr`, experimental): 0 off, 1 on.
    NeuralRendering,
    /// The size its model works at, each side as a part of the picture's
    /// (`larp_gpu::dlss::nr::ask_scale`): 0.25 to 1 in steps of 0.05.
    NeuralRenderingScale,
    /// How DLSS 5's model works on the picture, each 0 to 1.
    NrLevel(NrLevel),
    /// Which of DLSS 5's neural models (`DLSSNR.Hint.Render.Preset`): 0 to 3.
    NrPreset,
    /// Which look DLSS 5 applies (`DLSSNR.Style`): 0 standard, 1 natural, 2 cinematic, 3.
    NrStyle,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 5.
    FrameGeneration,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// Ray Reconstruction works on light that is not filtered yet: 0 off, 1 on. (Nothing here for it: the row is not shown.)
    BeerRr,
    /// How bright the interface's white is on an HDR10 output, in nits.
    HdrPaperWhite,
    /// Game HUD diffuse white, independent of the scene and the F10 overlay.
    HdrUiNits,
    /// Dword in the shared RenoDX calibration buffer.
    Reno4(usize),
    /// Rain under roofs (`tequila-pc` `engine::rain`): 0 as the title has it, 1 kept out; not chosen: as the launcher says.
    RainFix,
    /// When warnings lie over the game: 0 never, 1 when they are due, 2 always.
    PerfAlerts,
    /// How the F10 menu looks: Tequila's glass, or the game's own dark menu.
    F10Style,
    /// How dense the panels' background is, as a part.
    PanelOpacity,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// Reflections traced on the full grid at every quality level (three switches in the title's
    /// own table): 0 as the title has it, 1 on.
    FullReflections,
    /// The title's first-person camera: 0 off, 1 on.
    FirstPerson,
    /// Horizontal field of view in whole degrees at 16:9. Default leaves the camera alone.
    FirstPersonFov,
    /// The same for the camera behind the player, on foot and in vehicles.
    ThirdPersonFov,
    /// One of the title's screen effects ([`ScreenEffect`]): 0 left out, 1 kept (the
    /// title's own look).
    ScreenEffect(ScreenEffect),
    /// How much of the darker screen edges and of the overlay there is, 0 to 1. Default (or less than 0) leaves it to their own options.
    Darkening,
    /// Something of the light ([`Light`]).
    Light(Light),
    /// What is added to the texture level of every sampler of surfaces: levels, or one of [`MIP_AUTO`], [`MIP_AUTO_SOFT`] and [`MIP_STABLE`].
    MipBias,
    /// Which weathers come: 0 as the title has it, 1 with rain that falls, 2 every type in turn.
    WeatherLook,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// How the presentation window is shown (`larp_gpu::ask_display_mode`):
    /// 0 windowed, 1 borderless fullscreen (default; Alt+Enter toggles).
    DisplayMode,
    /// HDR10 output (`larp_gpu::hdr::ask_hdr`): 0 off (SDR), 1 on (HDR10), 2 HDR10 graded in the manner of RenoDX.
    Hdr,
    /// Composite draw distance scale (`object_detail_distance`, `grass_lod`, and inverse
    /// `small_cull_threshold` for `< 100%`) applied dynamically to un-overridden fields.
    DrawScale,
    /// Live ambient & scenario pedestrian crowd density multiplier (`larp_hle::population`).
    CrowdDensity,
    /// Live road & parked vehicle traffic density multiplier (`larp_hle::population`).
    TrafficDensity,
    /// How much of the title's warm tint stays, 0 to 1 (`larp_hle::color_filter`).
    ColorFilter,
    /// F9 performance overlay size relative to the monitor's text scale.
    PanelScale,
    /// The corner of the F9 performance overlay: 1 is the right side, 2 the bottom.
    PanelCorner,
    /// How much of the performance overlay there is: 0 none, 1 the strip, 2 the small panel, 3 all. Kept from one start to the next.
    /// Not chosen: as the launcher's switch says. (The two after VK v0.9.1, `perf_overlay` and `panel_key`, GPL-3.0-or-later.)
    OverlayMode,
    /// A key of the program's own, by Windows' number for it (0: none), and which it is unless chosen.
    OverlayKey,
    /// ... and the one that opens the menu, which there always is.
    MenuKey,
    FirstPersonKey,
    /// The title's own 1P/3P button prompt: 0 as the title has it (none), 1 offered from the start on.
    FirstPersonPrompt,
    /// Something of the PC program's own, around the title ([`Ours`]).
    Ours(Ours),
}

/// What the PC program does for the player around the title. (The keys are those of the source of these rows, see ATTRIBUTION.md.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ours {
    ViptVanillaSun,
    ViptBounces,
    ViptHalfPaths,
    ViptCells,
    ViptFusedGuides,
    RtHighDetail,
    ViptLocalShadows,
    ViptLocalShadowCap,
    /// Session camera shortcut, independent of the saved camera mode.
    PadFirstPerson,
    /// Windows Dolby Vision compatibility: 0 off, 1 on, 2 while Windows sends the screen Dolby Vision.
    DolbyVision,
    CameraNotice,
    /// The card to draw with, by its place in the list of them (1 to 4).
    Adapter,
    /// Every frame of the world stays for so many refreshes of the screen: 0 off, -1 as few as it keeps up with.
    Pace,
    /// The window's title bar: 0 bright, 1 dark, 2 as Windows has it.
    DarkTitle,
    /// The screen stays on, and the PC awake.
    KeepAwake,
    /// Per-session switch in the F10 menu. Starts off.
    AntiLag2,
    /// Paused and untouched for so many seconds, the game goes at a few frames a second (0: never).
    PauseIdle,
    /// The title's render and recording threads stand as high as its job threads.
    RecordSide,
    /// Films before the world: 0 all play, 1 those that play once are left out, 2 the others as well.
    SkipIntro,
    /// The start screen is answered for the player.
    SkipStart,
    /// Where pictures of the screen go: 0 the player's data, 1 Windows' Pictures, 2 Videos/Captures.
    ScreenshotFolder,
    /// The End key stops the world and frees the camera (`scene/photo.rs`).
    PhotoMode,
    /// How loud what the reverbs give is.
    SpeakerVolume,
    /// The output the sound goes to, by its place in the list of them the program has in this run (the file names it by Windows' name for it).
    AudioDevice,
    /// How loud the game is, in hundredths.
    AudioVolume,
    /// No sound while another window is in front.
    AudioMuteBackground,
    /// The loudspeakers the title mixes for, by their number: 0 as many as the output has, 2, 6 (5.1) or 8 (7.1).
    AudioSpeakers,
    /// How much of the sounds is decoded ahead: 0 as usual, 1 less, 2 more.
    AudioLatency,
    /// Where the threads that decode run: 0 with those that draw, 1 there on one processor of each core, 2 anywhere.
    AudioCores,
    /// Those threads are under Windows' "Pro Audio".
    AudioRealtime,
    /// Another shape for the picture of 2560x1440: 0 none, else its place among them.
    AspectRatio,
    /// The title makes so much larger a picture than the window is for, each way.
    Supersampling,
    /// The picture fills the window whatever its shape is.
    Stretch,
    /// Black beside the menus that stop the game, on a picture wider than they are.
    PauseBars,
    /// The title's bars above and below its scenes.
    CutsceneBars,
    /// No pictures are generated while a cutscene plays.
    CutsceneGate,
    /// Light from walls and floors is kept from more frames, and steadier (`render::renewed`): 0 the title's own way, 1 on.
    SteadyLight,
    /// With Max Ray Tracing, lamps in water are gathered over frames and do not flash (`render::raw`): 0 off to 3.
    WaterSteady,
    /// How bright those lamps are shown there, 1 to 4 times as they are.
    WaterBrightness,
    /// From spread and smooth (0) to as the rays found them (4).
    WaterSharpness,
    /// Threads that compile pipelines before play (0: all but two).
    PreloadWorkers,
    /// The light of the finished picture on a screen in HDR, times this.
    HdrBrightness,
    /// The most nits the title makes a picture for, whatever the screen says (0: what that says).
    HdrPeak,
}

/// What DLSS 5's model is told of its work ([`Target::NrLevel`]). From Beer 0.15.6's rows for it
/// (`dlss_nr_intensity`, `_structure`, `_tone`, `_skin`; GPL-3.0-or-later), with the defaults Tequila always gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NrLevel {
    /// How much of its change the picture gets.
    Intensity,
    /// Fine detail.
    Structure,
    /// Light and dark, area by area.
    Tone,
    /// Fine detail of skin; below 0: as the model likes.
    Skin,
}

impl NrLevel {
    /// The text of what it is if nothing is chosen.
    pub const fn usual(self) -> &'static str {
        match self {
            NrLevel::Intensity | NrLevel::Structure => "100%",
            NrLevel::Tone => "0%",
            NrLevel::Skin => "auto",
        }
    }
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => None,
            Target::FsrVersion => Some("auto"),
            Target::Sharpening => Some("0.2"),
            Target::Exposure => Some("0.0 EV"),
            Target::Warmth => Some("0%"),
            Target::SharperTextures => Some("off"),
            Target::NrPasses => Some("1"),
            Target::NrColorTone => Some("100%"),
            Target::HudPlacement => Some("centered"),
            Target::HudScale => Some("100%"),
            Target::RayReconstruction | Target::PathTracing | Target::StandaloneRtao | Target::Vipt | Target::ViptSplit | Target::Fsr4Int8 => Some("off"),
            Target::ViptProfile => Some("normal"),
            Target::DlssPreset => Some("m, k on RTX 20 and 30"),
            Target::RrPreset => Some("auto"),
            Target::NeuralRendering => Some("off"),
            Target::NeuralRenderingScale => Some("70%"),
            Target::NrLevel(of) => Some(of.usual()),
            Target::NrPreset => Some("0"),
            Target::NrStyle => Some("standard"),
            Target::Sharpener => Some("rcas"),
            Target::Reflex => Some("on"),
            Target::FrameWarp => Some("off"),
            Target::FrameWarpReach => Some("1.9"),
            Target::NvapiCvv => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("full"),
            Target::FullReflections => Some("off"),
            Target::FirstPerson => Some("off"),
            Target::FirstPersonFov | Target::ThirdPersonFov => Some("game"),
            Target::ScreenEffect(_) => Some("on"),
            Target::Darkening => Some("custom"),
            Target::Light(of) => Some(of.usual()),
            Target::MipBias => Some("stable"),
            Target::WeatherLook => Some("game"),
            Target::DisplayMode => Some("borderless"),
            Target::Hdr => Some("off"),
            Target::DrawScale | Target::CrowdDensity | Target::TrafficDensity | Target::ColorFilter | Target::PanelScale => Some("100%"),
            Target::PanelCorner => Some("top-left"),
            Target::OverlayMode => Some("launcher"),
            Target::OverlayKey => Some("f9"),
            Target::MenuKey => Some("f10"),
            Target::FirstPersonKey => Some("f7"),
            Target::FirstPersonPrompt => Some("off"),
            Target::BeerRr => Some("off"),
            Target::HdrPaperWhite => Some("150"),
            Target::HdrUiNits => Some("203"),
            Target::Reno4(field) => Some(reno4_default(field)),
            Target::RainFix => Some("launcher"),
            Target::PerfAlerts => Some("auto"),
            Target::F10Style => Some("tequila"),
            Target::PanelOpacity => Some("80%"),
            Target::Ours(ours) => Some(ours.usual()),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale => true,
            Target::UpscalerScale
            | Target::FsrVersion
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::Warmth
            | Target::SharperTextures
            | Target::NrPasses
            | Target::NrColorTone
            | Target::HudPlacement
            | Target::HudScale
            | Target::NvapiCvv
            | Target::Sharpener
            | Target::RayReconstruction
            | Target::PathTracing
            | Target::StandaloneRtao
            | Target::Vipt
            | Target::ViptProfile
            | Target::ViptSplit
            | Target::DlssPreset
            | Target::RrPreset
            | Target::Fsr4Int8
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::NrLevel(_)
            | Target::NrPreset
            | Target::NrStyle
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::FullReflections
            | Target::FirstPerson
            | Target::FirstPersonFov
            | Target::ThirdPersonFov
            | Target::ScreenEffect(_)
            | Target::Darkening
            | Target::Light(_)
            | Target::MipBias
            | Target::WeatherLook
            | Target::DisplayMode
            | Target::Hdr
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::ColorFilter
            | Target::PanelScale
            | Target::PanelCorner
            | Target::OverlayMode
            | Target::OverlayKey
            | Target::MenuKey
            | Target::FirstPersonKey
            | Target::FirstPersonPrompt
            | Target::BeerRr
            | Target::HdrPaperWhite
            | Target::HdrUiNits
            | Target::Reno4(_)
            | Target::RainFix
            | Target::PerfAlerts
            | Target::F10Style
            | Target::PanelOpacity
            | Target::Ours(_) => false,
        }
    }
}

impl Ours {
    /// What it is if nothing is chosen.
    pub const fn usual(self) -> &'static str {
        match self {
            Self::ViptVanillaSun | Self::ViptFusedGuides | Self::ViptLocalShadows => "on",
            Self::ViptBounces | Self::ViptHalfPaths | Self::ViptCells => "auto",
            Self::RtHighDetail => "24m",
            Self::ViptLocalShadowCap => "10",
            Self::DolbyVision | Self::SteadyLight | Self::WaterSteady => "off",
            Self::WaterBrightness => "100%",
            Self::WaterSharpness => "normal",
            Ours::PadFirstPerson | Ours::AntiLag2 => "off",
            Ours::Adapter => "Windows' choice",
            Ours::DarkTitle => "auto",
            Ours::CameraNotice | Ours::RecordSide | Ours::KeepAwake | Ours::PauseBars | Ours::CutsceneBars => "on",
            Ours::AspectRatio => "16:9",
            Ours::PreloadWorkers => "auto",
            Ours::HdrBrightness => "1.00x",
            Ours::HdrPeak => "Display",
            Ours::ScreenshotFolder => "tequila",
            Ours::SpeakerVolume | Ours::AudioVolume => "100%",
            Ours::AudioDevice => "Windows default",
            Ours::AudioSpeakers | Ours::AudioLatency => "auto",
            Ours::AudioCores => "fast",
            Ours::AudioMuteBackground | Ours::AudioRealtime => "off",
            Ours::PhotoMode | Ours::Pace | Ours::PauseIdle | Ours::SkipIntro | Ours::SkipStart | Ours::Supersampling | Ours::Stretch | Ours::CutsceneGate => "off",
        }
    }
}

/// One of the title's screen effects the layer can leave out ([`Target::ScreenEffect`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenEffect {
    /// Depth of field: the circle of confusion made 0 (`larp_gpu::shader_cache`).
    DepthOfField,
    /// The vignette of the final composite (`larp_gpu::shader_cache`).
    Vignette,
    /// The darker vignette when aiming or moving fast (`apps/larp` `hooks::aim_vignette`).
    AimVignette,
    /// The screen gradient behind the dark screen edges, in the composite and the
    /// local-exposure grid (`larp_gpu::shader_cache`).
    DarkEdges,
    /// Heat-haze shimmer distortion in `PS_EarlyComposite_HeatHaze_*` and
    /// `CS_*ApplyDiffusionInScattering_HeatHaze` (`larp_gpu::shader_cache`).
    HeatHaze,
    /// The texture the composite blends over the whole screen.
    Overlay,
    /// The flares of the sun and of lamps in the lens.
    LensFlare,
}

/// What an option of [`Target::Light`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// Whether rays find anything: 0 off, 1 by the card's ray tracing cores, 2 "software", which is the same here.
    Rays,
    /// How structures for rays are built, whether the triangles they hit are there, and when structures are made smaller: one way each.
    RaysBuild,
    RaysTriangles,
    RaysCompaction,
    /// The passes for shadows of far lights by rays: 0 left out, 1 run.
    DistantShadows,
    /// The light in the water's volume: 0 left out, 1 run.
    Water,
    /// The passes for the heap's defragmentation and the shimmering air: 0 left out, 1 run.
    Passes,
    /// Dark parts of the finished picture are made lighter by so much, 0 to 0.3.
    ShadowLift,
    /// Without rays: how much of the light estimated for walls and floors there is; the same light everywhere in its place, how bright; how much of
    /// it is in reflections; the most the air scatters of it, and how much of it mirrors show, as multiples. 0: none (of the air: no limit).
    Estimate,
    Neutral,
    Reflections,
    Air,
    Mirror,
}

impl Light {
    const fn usual(self) -> &'static str {
        match self {
            Light::Rays => "hardware",
            Light::RaysBuild => "card",
            Light::RaysTriangles | Light::DistantShadows | Light::Water => "on",
            Light::RaysCompaction => "title",
            Light::Passes => "run",
            Light::ShadowLift | Light::Neutral | Light::Reflections => "off",
            Light::Estimate => "0.8",
            Light::Air | Light::Mirror => "1",
        }
    }
}

/// [`Target::MipBias`]: by how much smaller than the output the scene is drawn for the upscaler, less one level; and without that level.
pub const MIP_AUTO: f64 = 100.0;
pub const MIP_AUTO_SOFT: f64 = 101.0;
/// As auto-soft, but only where the title has not asked for finer levels itself.
pub const MIP_STABLE: f64 = 102.0;
/// A numeric offset of zero still uses the secondary sampler bias. "off" leaves the sampler alone.
pub const MIP_ZERO: f64 = 103.0;

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// The output sizes in the title's own fixed mode list (all 16:9). Any
/// other size of the Resolution option needs `larp-ultrawide`'s
/// any-resolution patches to be shown at that size.
pub const TITLE_SIZES: [(u32, u32); 5] = [
    (3840, 2160),
    (2560, 1440),
    (1920, 1080),
    (1664, 936),
    (1280, 720),
];

/// Whether the title lists `(width, height)` itself ([`TITLE_SIZES`]).
pub fn title_lists(width: u32, height: u32) -> bool {
    TITLE_SIZES.contains(&(width, height))
}

/// The largest the title's UI plane (its second set of back buffers) gets
/// for a `width` x `height` output, for the back-buffer budget: 3840x2160
/// for the sizes it lists; for any other, the size `larp-ultrawide` lays
/// the UI out at with default HUD scale, including the pause map adjustment
/// at native scale. On Series S the patches set the plane's target to this
/// size while `larp_hle` keeps `uiResolution` at 3840x2160.
pub fn ui_plane(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 || title_lists(width, height) {
        return (3840, 2160);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let mut k = (2160.0 / h)
        .max(3840.0 / w)
        .max(1.0)
        .min(16384.0 / w.max(h));
    if (k - 1.0).abs() <= 1e-3 {
        if u64::from(width) * 9 == u64::from(height) * 16 {
            return (width, height);
        }
        k = 1.01;
    }
    ((w * k).round() as u32, (h * k).round() as u32)
}

/// The size a `LARP_RESOLUTION`-style text names, if it is one of the
/// Resolution option's choices (case ignored, e.g. `2560x1600`) or a custom
/// even size from 640x360 to 7680x4320.
pub fn output_choice(text: &str) -> Option<(u32, u32)> {
    let def = SETTINGS
        .iter()
        .find(|s| matches!(s.target, Target::OutputSize { .. }))?;
    def.choices
        .iter()
        .find(|c| c.text.eq_ignore_ascii_case(text.trim()))
        .map(|c| size_of(c.value))
        .or_else(|| custom_size(text))
}

/// A size of the player's own (`WxH`, case ignored): both sides even, from
/// 640x360 to 7680x4320.
fn custom_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.trim().split_once(['x', 'X'])?;
    let side = |t: &str| t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse::<u32>().ok())?;
    let (w, h) = (side(w)?, side(h)?);
    let fits = (640..=7680).contains(&w) && (360..=4320).contains(&h);
    (fits && w % 2 == 0 && h % 2 == 0).then_some((w, h))
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option of the file and the menu.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's); the option's name in the log.
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
}

/// The names of DLSS 5's model presets, by their numbers (`nr_preset`, `DLSSNR.Hint.Render.Preset`): 0 leaves the
/// choice to the DLL, 1 and 2 are NVIDIA's presets A and B, 3 has no name.
pub const NR_PRESET_NAMES: [&str; 4] = ["Auto", "A", "B", "3"];

/// The number of the preset `value` names (any case); any other value as it is.
pub fn nr_preset_number(value: &str) -> &str {
    let v = value.trim();
    match NR_PRESET_NAMES.iter().position(|name| name.eq_ignore_ascii_case(v)) {
        Some(i) => ["0", "1", "2", "3"][i],
        None => v,
    }
}

impl Setting {
    /// Whether the text in the file means that nothing is chosen.
    pub fn is_default_value(&self, value: &str) -> bool {
        value.eq_ignore_ascii_case("default")
            || (self.target == Target::UpscalerScale && value.eq_ignore_ascii_case("auto"))
    }

    /// Parsed and preserved in settings.ini, never listed by either settings UI.
    pub const fn ini_only(&self) -> bool {
        false
    }


    /// Whether the option is settled at the launch, by its environment
    /// variable or the file: the output size.
    pub const fn at_launch(&self) -> bool {
        matches!(self.target, Target::OutputSize { .. })
    }
}

/// An option settled at the launch has a variable to be given by.
const _: () = {
    let mut i = 0;
    while i < SETTINGS.len() {
        assert!(!SETTINGS[i].at_launch() || SETTINGS[i].env.is_some());
        i += 1;
    }
};

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

// Keep the INI text and the slider's numeric steps identical.
macro_rules! numbers {
    ($($angle:literal),+ $(,)?) => {
        &[$(c(stringify!($angle), $angle as f64)),+]
    };
}

// The two scene controls use whole percentages. Keep the signed labels and numeric values in sync.
macro_rules! scene_levels {
    ($($n:literal),+) => {
        pub const DARKENING: &[Choice] = &[c("custom", -1.0), c("0%", 0.0), $(c(concat!($n, "%"), $n as f64 / 100.0)),+];
        const TEMPERATURE: [Choice; 201] = {
            let mut choices = [c("0%", 0.0); 201];
            $(
                choices[100 - $n] = c(concat!("-", $n, "%"), -($n as f64) / 100.0);
                choices[100 + $n] = c(concat!("+", $n, "%"), $n as f64 / 100.0);
            )+
            choices
        };
    };
}
scene_levels!(
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
    51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75,
    76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100
);

const WATER_BRIGHTNESS: &[Choice] = &[
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.5),
    c("175%", 1.75),
    c("200%", 2.0),
    c("225%", 2.25),
    c("250%", 2.5),
    c("275%", 2.75),
    c("300%", 3.0),
    c("325%", 3.25),
    c("350%", 3.5),
    c("375%", 3.75),
    c("400%", 4.0),
];
const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// Depth of field: also in cutscenes alone. (Off stays first and on last, as in a switch.)
const DEPTH_OF_FIELD: &[Choice] = &[c("off", 0.0), c("cutscenes", 2.0), c("on", 1.0)];
/// Ray Reconstruction that is never paused for low memory (`LARP_RR_FORCE=1`).
pub const RR_FORCE: &str = "force on";
/// Neural Rendering (DLSS 5) that skips VRAM, guardrail and backoff pauses (`LARP_NR_FORCE=1`).
pub const NR_FORCE: &str = "force on";
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
const DRAW_SCALE: &[Choice] = &[
    c("20%", 0.20),
    c("30%", 0.30),
    c("40%", 0.40),
    c("50%", 0.50),
    c("60%", 0.60),
    c("70%", 0.70),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];
/// `panel_corner`, by the words of `LARP_PANEL_CORNER`.
const PANEL_CORNERS: &[Choice] = &[c("top-left", 0.0), c("top-right", 1.0), c("bottom-left", 2.0), c("bottom-right", 3.0)];
const PANEL_SCALES: &[Choice] = &[
    c("75%", 0.75),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
    c("200%", 2.0),
];
const PANEL_OPACITIES: &[Choice] = &[
    c("30%", 0.30),
    c("50%", 0.50),
    c("65%", 0.65),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.0),
];
/// `perf_alerts`, in the order the launcher and F10 offer them.
const PERF_ALERTS: &[Choice] = &[c("auto", 1.0), c("always", 2.0), c("off", 0.0)];
/// `f10_style`: how the F10 menu looks.
const F10_STYLES: &[Choice] = &[c("tequila", 0.0), c("game", 1.0)];
/// Nits for the title's HDR peak brightness.
const HDR_PEAKS: &[Choice] = numbers![
    400, 500, 600, 700, 800, 900, 1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000,
    2500, 3000, 4000,
];
/// The title's 0 to 100 HDR sliders, in steps of 5.
const HDR_LEVELS: &[Choice] = numbers![
    0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100,
];
/// Nits for the interface's white on an HDR10 output (BT.2408 puts it at 203).
const HDR_PAPER_WHITES: &[Choice] = numbers![80, 100, 120, 150, 180, 203, 250, 300, 400, 500];

const fn reno4_choices(rows: &'static [Choice]) -> &'static [Choice] { rows }
include!("../../../../crates/larp-game/src/reno4_rows.rs");

const MIP_BIASES: &[Choice] = &[
    c("off", 0.0),
    c("stable", MIP_STABLE),
    c("auto", MIP_AUTO),
    c("auto-soft", MIP_AUTO_SOFT),
    c("-3", -3.0),
    c("-2.75", -2.75),
    c("-2.5", -2.5),
    c("-2.25", -2.25),
    c("-2", -2.0),
    c("-1.75", -1.75),
    c("-1.5", -1.5),
    c("-1.25", -1.25),
    c("-1", -1.0),
    c("-0.75", -0.75),
    c("-0.5", -0.5),
    c("-0.25", -0.25),
    c("0.25", 0.25),
    c("0.5", 0.5),
    c("0.75", 0.75),
    c("1", 1.0),
];

/// The outputs a menu can offer, as places in a list the program fills.
const AUDIO_DEVICES: &[Choice] = &[
    c("#1", 1.0),
    c("#2", 2.0),
    c("#3", 3.0),
    c("#4", 4.0),
    c("#5", 5.0),
    c("#6", 6.0),
    c("#7", 7.0),
    c("#8", 8.0),
    c("#9", 9.0),
    c("#10", 10.0),
    c("#11", 11.0),
    c("#12", 12.0),
];
/// The volume, in steps of 5.
const VOLUMES: &[Choice] = &[
    c("0%", 0.0),
    c("5%", 5.0),
    c("10%", 10.0),
    c("15%", 15.0),
    c("20%", 20.0),
    c("25%", 25.0),
    c("30%", 30.0),
    c("35%", 35.0),
    c("40%", 40.0),
    c("45%", 45.0),
    c("50%", 50.0),
    c("55%", 55.0),
    c("60%", 60.0),
    c("65%", 65.0),
    c("70%", 70.0),
    c("75%", 75.0),
    c("80%", 80.0),
    c("85%", 85.0),
    c("90%", 90.0),
    c("95%", 95.0),
    c("100%", 100.0),
];

/// The F9 overlay's sizes, in the order its key goes through them ...
const OVERLAY_MODES: &[Choice] = &[c("off", 0.0), c("mini", 1.0), c("simple", 2.0), c("full", 3.0)];
/// ... and the keys it can have. (F10 has the menu, F11 the alerts and F12 the pictures of the screen; Windows tells no window that Print Screen
/// went down.)
const OVERLAY_KEYS: &[Choice] = &[
    c("f1", 0x70 as f64),
    c("f2", 0x71 as f64),
    c("f3", 0x72 as f64),
    c("f4", 0x73 as f64),
    c("f5", 0x74 as f64),
    c("f6", 0x75 as f64),
    c("f7", 0x76 as f64),
    c("f8", 0x77 as f64),
    c("f9", 0x78 as f64),
    c("insert", 0x2d as f64),
    c("home", 0x24 as f64),
    c("end", 0x23 as f64),
    c("pageup", 0x21 as f64),
    c("pagedown", 0x22 as f64),
    c("pause", 0x13 as f64),
    c("scrolllock", 0x91 as f64),
    c("off", 0.0),
];

/// The keys that the menu can have: those, and F10. (There is no "off": nobody would find the way back.)
const MENU_KEYS: &[Choice] = &[
    c("f1", 0x70 as f64),
    c("f2", 0x71 as f64),
    c("f3", 0x72 as f64),
    c("f4", 0x73 as f64),
    c("f5", 0x74 as f64),
    c("f6", 0x75 as f64),
    c("f7", 0x76 as f64),
    c("f8", 0x77 as f64),
    c("f9", 0x78 as f64),
    c("f10", 0x79 as f64),
    c("insert", 0x2d as f64),
    c("home", 0x24 as f64),
    c("end", 0x23 as f64),
    c("pageup", 0x21 as f64),
    c("pagedown", 0x22 as f64),
    c("pause", 0x13 as f64),
    c("scrolllock", 0x91 as f64),
];

/// Shares of the whole.
const PERCENT: &[Choice] = &[
    c("0%", 0.00), c("5%", 0.05), c("10%", 0.10), c("15%", 0.15), c("20%", 0.20), c("25%", 0.25), c("30%", 0.30),
    c("35%", 0.35), c("40%", 0.40), c("45%", 0.45), c("50%", 0.50), c("55%", 0.55), c("60%", 0.60), c("65%", 0.65),
    c("70%", 0.70), c("75%", 0.75), c("80%", 0.80), c("85%", 0.85), c("90%", 0.90), c("95%", 0.95), c("100%", 1.00),
];
/// Levels of DLSS 5's model.
const NR_LEVELS: &[Choice] = &[
    c("0%", 0.00), c("5%", 0.05), c("10%", 0.10), c("15%", 0.15), c("20%", 0.20), c("25%", 0.25), c("30%", 0.30),
    c("35%", 0.35), c("40%", 0.40), c("45%", 0.45), c("50%", 0.50), c("55%", 0.55), c("60%", 0.60), c("65%", 0.65),
    c("70%", 0.70), c("75%", 0.75), c("80%", 0.80), c("85%", 0.85), c("90%", 0.90), c("95%", 0.95), c("100%", 1.00),
];
/// The model's working size, each side as a part of the picture's.
const NR_SCALES: &[Choice] = &[
    c("25%", 0.25), c("30%", 0.30), c("35%", 0.35), c("40%", 0.40), c("45%", 0.45), c("50%", 0.50), c("55%", 0.55), c("60%", 0.60),
    c("65%", 0.65), c("70%", 0.70), c("75%", 0.75), c("80%", 0.80), c("85%", 0.85), c("90%", 0.90), c("95%", 0.95), c("100%", 1.00),
];
/// What Neural Rendering's resolution is called at its three marks, as DLSS names its modes. The other steps have no name.
pub fn nr_scale_name(text: &str) -> Option<&'static str> {
    match text {
        "70%" => Some("Quality"),
        "60%" => Some("Balanced"),
        "50%" => Some("Performance"),
        _ => None,
    }
}
const NR_SKIN: &[Choice] = &[
    c("auto", -1.0),
    c("0%", 0.00), c("5%", 0.05), c("10%", 0.10), c("15%", 0.15), c("20%", 0.20), c("25%", 0.25), c("30%", 0.30),
    c("35%", 0.35), c("40%", 0.40), c("45%", 0.45), c("50%", 0.50), c("55%", 0.55), c("60%", 0.60), c("65%", 0.65),
    c("70%", 0.70), c("75%", 0.75), c("80%", 0.80), c("85%", 0.85), c("90%", 0.90), c("95%", 0.95), c("100%", 1.00),
];

const DENSITY_SCALE: &[Choice] = &[
    c("0%", 0.0),
    c("10%", 0.10),
    c("25%", 0.25),
    c("40%", 0.40),
    c("50%", 0.50),
    c("65%", 0.65),
    c("75%", 0.75),
    c("85%", 0.85),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices, when, env: None }
}

const fn ours(key: &'static str, label: &'static str, about: &'static str, what: Ours, choices: &'static [Choice], when: When, env: Option<&'static str>) -> Setting {
    Setting { key, page: Page::Picture, label, about, target: Target::Ours(what), choices, when, env }
}

/// Native only. F10 exposes this preference when the Radeon driver is available.
pub const ANTI_LAG2: Setting = ours(
    "amd_anti_lag2", "AMD Anti-Lag 2",
    "Experimental. Reduces input latency. Your choice is saved for future sessions. Tested on RX6000 series.",
    Ours::AntiLag2, SWITCH, When::Now, None,
);

/// Keys other programs that share the file keep there, which this one has nothing for: they stay as they are, and nobody is warned of them.
/// (`bind_` and `macro_`: buttons of the pad.)
pub fn anothers_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["pipeline_cache_dir", "keep_graphics_pipelines"].contains(&key.as_str())
        || key.starts_with("bind_")
        || key.starts_with("macro_")
}

/// Values of options that only such a program has something for: here it is as if the option were at its default.
pub fn anothers_value(key: &str, value: &str) -> bool {
    let of: &[&str] = match key {
        "upscaler" => &["dittosr"],
        "frame_generator" => &["mvfg", "ditto"],
        _ => &[],
    };
    of.iter().any(|v| v.eq_ignore_ascii_case(value))
}

/// So many of [`SETTINGS`], the first ones, are Tequila's; those after them only this way to run the game has.
pub const TEQUILAS: usize = 158;

/// Every option, in the order of the file and the menu. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and, of the
/// HDR fields, whether HDR is on (`hdr` decides), the defaults the title's
/// own menu starts from, and the filmic switch.
///
/// Tequila's rows are the truth: they stand first, as `crates/larp-game` of
/// the repository's root has them (a test compares the two). The rows after
/// them are this program's alone.
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it).",
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list ([`TITLE_SIZES`]; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size. For unlisted sizes (the
        // list is VODKA's, 3592afcf, with 1920x800), `apps/larp` starts `larp-ultrawide`'s any-resolution
        // patches for them, which put the size in the list and give the
        // camera, the UI and the render pools its aspect.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("5120x2160", size(5120, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x2400", size(3840, 2400)),
            c("3840x2160", size(3840, 2160)),
            c("3840x1600", size(3840, 1600)),
            c("3840x1200", size(3840, 1200)),
            c("3840x1080", size(3840, 1080)),
            c("3440x1440", size(3440, 1440)),
            c("2880x1920", size(2880, 1920)),
            c("2880x1800", size(2880, 1800)),
            c("2560x1600", size(2560, 1600)),
            c("2560x1440", size(2560, 1440)),
            c("2560x1080", size(2560, 1080)),
            c("2160x1440", size(2160, 1440)),
            c("1920x1200", size(1920, 1200)),
            c("1920x1080", size(1920, 1080)),
            c("1920x800", size(1920, 800)),
            c("1680x1050", size(1680, 1050)),
            c("1664x936", size(1664, 936)),
            c("1600x1200", size(1600, 1200)),
            c("1600x900", size(1600, 900)),
            c("1440x1080", size(1440, 1080)),
            c("1440x900", size(1440, 900)),
            c("1280x960", size(1280, 960)),
            c("1280x800", size(1280, 800)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "display_mode",
        page: Page::Picture,
        label: "Window mode",
        about: "Borderless: fills the whole monitor with Direct Flip and instant Alt+Tab (default). Windowed: standard movable window with a frame. Alt+Enter toggles while playing.",
        target: Target::DisplayMode,
        choices: &[c("borderless", 1.0), c("windowed", 0.0)],
        when: When::Now,
        env: Some("LARP_DISPLAY_MODE"),
    },
    Setting {
        key: "hdr",
        page: Page::Picture,
        label: "HDR",
        about: "HDR10: the game's own picture. RenoDX HDR: softer highlights that keep their colour, deeper shadows. Needs HDR on in Windows, else SDR.",
        target: Target::Hdr,
        choices: &[c("off", 0.0), c("on", 1.0), c("renodx", 2.0)],
        when: When::Start("the title queries HDR capability once at startup"),
        env: Some("LARP_HDR"),
    },
    // The title's HDR fields, in its graphics part beside gamma: the
    // hdrPeakBrightness, hdrBlackLevels and hdrIntensity of its
    // settings.xml. Written into a live block they change nothing; the
    // title takes them at its settings manager's apply. Their effect was
    // measured on HDR10 captures (Game Bar, scRGB in nits) of one scene,
    // switching through F10 a few seconds apart, as below.
    Setting {
        key: "hdr_peak_brightness",
        page: Page::Picture,
        label: "HDR peak brightness",
        about: "Brightest highlights in HDR, in nits. Set it to your display's peak brightness. The game's default is 1000.",
        // graphics.hdrPeakBrightness (the title's default,
        // hdrPeakBrightnessGameDefaultNits, is 1000): the brightest pixel
        // went to about 450, 1050 and 1950 nits at 400, 1000 and 2000,
        // the 99th percentile to 240, 370 and 480, while the median
        // stayed near 50.
        target: field(0x484, Kind::U32),
        choices: HDR_PEAKS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_black_level",
        page: Page::Picture,
        label: "HDR black level",
        about: "How dark the shadows get in HDR. Lower gives deeper blacks. The game's default is 50.",
        // graphics.hdrBlackLevels: the darkest pixel went to about 0.21,
        // 0.34 and 1.1 nits at 0, 50 and 100, the 0.1th percentile to
        // 0.59, 0.75 and 1.37; the brighter pixels stayed.
        target: field(0x488, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_brightness",
        page: Page::Picture,
        label: "HDR brightness",
        about: "Overall brightness of the picture in HDR. Highlights stay under the peak brightness. The game's default is 50.",
        // graphics.hdrIntensity: the median went to about 9, 55 and 91
        // nits at 0, 50 and 100; the brightest pixel stayed under the
        // peak brightness (about 1020 nits at 100 with a 1000 peak).
        target: field(0x474, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_paper_white",
        page: Page::Picture,
        label: "HDR paper white",
        about: "White level for HDR overlays and the standard HDR10 HUD in nits. RenoDX has its own UI brightness setting.",
        target: Target::HdrPaperWhite,
        choices: HDR_PAPER_WHITES,
        when: When::Now,
        env: Some("LARP_HDR_PAPER_WHITE"),
    },
    Setting {
        key: "hdr_ui_nits",
        page: Page::Picture,
        label: "RenoDX UI brightness",
        about: "Brightness of the game HUD and menus in RenoDX HDR, in nits. The default is 203. Scene brightness stays unchanged.",
        target: Target::HdrUiNits,
        choices: HDR_UI_NITS,
        when: When::Now,
        env: Some("LARP_HDR_UI_NITS"),
    },
    reno4_row(0),
    reno4_row(1),
    reno4_row(2),
    reno4_row(12),
    reno4_row(4),
    reno4_row(5),
    reno4_row(6),
    reno4_row(7),
    reno4_row(8),
    reno4_row(9),
    reno4_row(10),
    reno4_row(11),
    reno4_row(27),
    reno4_row(31),
    reno4_row(32),
    reno4_row(33),
    reno4_row(28),
    reno4_row(29),
    reno4_row(30),
    reno4_row(14),
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock.",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply. Above 60 nothing else asks for a slower clock here:
        // the renderer's own limiter holds the rate (tequila-pc
        // render/frames.rs).
        target: field(0x660, Kind::U32),
        choices: &[
            c("20", 20.0),
            c("25", 25.0),
            c("30", 30.0),
            c("40", 40.0),
            c("60", 60.0),
            c("80", 80.0),
            c("100", 100.0),
            c("120", 120.0),
            c("144", 144.0),
            c("240", 240.0),
        ],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "Game Default (TAAU) uses the game's upscaler. At 1920x1080 it renders at 1280x720. Select DLSS, FSR, XeSS or ANR (experimental, get it in the launcher's Runtimes) to change the render scale.",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0), c("anr", 4.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Series S and X default to Quality. DLAA and FSR Native AA on Series S are experimental at 1920x1080 and 2560x1440.",
        target: Target::UpscalerScale,
        choices: &[
            c("native", 1.0),
            c("ultra quality", 0.77),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "fsr_version",
        page: Page::Picture,
        label: "FSR version",
        about: "The version FSR upscales with. Auto: AMD's library picks, FSR 4 where the card has it. 3.1: FSR 3.1, or auto where the library does not have it. Frame generation is not changed by it.",
        target: Target::FsrVersion,
        choices: &[c("auto", 0.0), c("3.1", 3.1)],
        when: When::Reset,
        env: Some("LARP_FSR_VERSION"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening strength for the upscaled picture (off to 1.0): runs AMD RCAS or CAS under DLSS, FSR's own RCAS under FSR, none with the title's own upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    Setting {
        key: "upscaler_sharpener",
        page: Page::Picture,
        label: "DLSS sharpener",
        about: "Sharpening filter used with DLSS: AMD RCAS (anti-ringing + denoise, default) or AMD CAS (contrast-adaptive micro-contrast). Switches live.",
        target: Target::Sharpener,
        choices: &[c("rcas", 0.0), c("cas", 1.0)],
        when: When::Now,
        env: Some("LARP_SHARPENER"),
    },
    Setting {
        key: "ray_reconstruction",
        page: Page::Picture,
        label: "Ray Reconstruction",
        about: "DLSS or ANR cleans up ray tracing. Force on: not paused at low VRAM, also for Max RT (next start). Can overfill VRAM and stutter.",
        target: Target::RayReconstruction,
        choices: &[c("off", 0.0), c("on", 1.0), c(RR_FORCE, 2.0)],
        when: When::Now,
        env: Some("LARP_RR"),
    },
    Setting {
        key: "beer_rr",
        page: Page::Picture,
        label: "Max Ray Tracing",
        about: "Beer RR reflections: sharper on water, wet roads, glass and cars. Needs an RTX card with DLSS, or ANR on any card, and Ray Reconstruction.",
        target: Target::BeerRr,
        choices: SWITCH,
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_RR_RAW_TITLE"),
    },
    Setting {
        key: "neural_rendering",
        page: Page::Picture,
        label: "Neural Rendering (DLSS 5)",
        about: "Off by default. Native Windows + upscaler. Force on: skips VRAM/guardrail/backoff pauses (can overfill VRAM). Get Runtimes in System.",
        target: Target::NeuralRendering,
        choices: &[c("off", 0.0), c("on", 1.0), c(NR_FORCE, 2.0)],
        when: When::Now,
        env: Some("LARP_NEURAL_RENDERING"),
    },
    Setting {
        key: "neural_rendering_scale",
        page: Page::Picture,
        label: "Neural Rendering resolution",
        about: "Default 70% (Quality) looks close to 100% for just over half its GPU cost. For more speed: 60% (Balanced) or 50% (Performance).",
        target: Target::NeuralRenderingScale,
        choices: NR_SCALES,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one to five to each (DLSS 2x to 4x, and 5x and 6x on an RTX 50 by itself; FSR is 2x; XeSS is 2x on NVIDIA/AMD and up to 4x on Intel Arc; ANR up to 6x). Needs DLSS, FSR, XeSS or ANR upscaling.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0), c("5x", 4.0), c("6x", 5.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation (nvngx_dlssg.dll; RTX 40/50 or MFG-Unlocker), AMD FSR (2x on any card), or Intel XeSS (2x on NVIDIA/AMD, 2x-4x on Intel Arc; libxess_fg.dll + libxell.dll in xess\\ beside the program), or Apex Neural Rendering, ANR (experimental; 2x to 6x on any card; its files in anr\\ beside the program).",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0), c("anr", 4.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "frame_warp",
        page: Page::Picture,
        label: "Reflex 2 Frame Warp",
        about: "Experimental. Warps the 3D view to your aim. Needs an upscaler. Uses Tequila's warp unless LARP_FRAME_WARP_BACKEND=ngx. Off with FSR or XeSS frame generation.",
        target: Target::FrameWarp,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_warp_reach",
        page: Page::Picture,
        label: "Frame Warp reach",
        about: "Degrees Frame Warp may turn a frame (less in 3rd person, vehicles, low FPS). Above 1.9 more edge smear, most of all with nvngx_latewarp.dll.",
        target: Target::FrameWarpReach,
        choices: &[c("1.0", 1.0), c("1.5", 1.5), c("1.9", 1.9), c("2.5", 2.5), c("3.0", 3.0), c("4.0", 4.0)],
        when: When::Now,
        env: Some("LARP_FRAME_WARP_MAX_DEG"),
    },
    Setting {
        key: "nr_intensity",
        page: Page::Picture,
        label: "NR Intensity",
        about: "How strongly DLSS 5 changes the picture. 100% is its full effect, 0% leaves the picture as it was.",
        target: Target::NrLevel(NrLevel::Intensity),
        choices: NR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_structure",
        page: Page::Picture,
        label: "NR Local Structure",
        about: "How much DLSS 5 works on fine detail such as textures, edges and hair. Lower is softer. Skin has its own row.",
        target: Target::NrLevel(NrLevel::Structure),
        choices: NR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_tone",
        page: Page::Picture,
        label: "NR Local Tone",
        about: "How much DLSS 5 lightens and darkens parts of the picture. 0% leaves that to the game's own lighting.",
        target: Target::NrLevel(NrLevel::Tone),
        choices: NR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_skin",
        page: Page::Picture,
        label: "NR Skin Structure",
        about: "The same as NR Local Structure, for skin alone. Auto leaves it to NVIDIA's model.",
        target: Target::NrLevel(NrLevel::Skin),
        choices: NR_SKIN,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_preset",
        page: Page::Picture,
        label: "NR Preset",
        about: "DLSS 5 model: Auto (the DLL's choice), A (first model), B (newer, faster) or 3. A missing preset falls back to the DLL default. Reloads the model.",
        target: Target::NrPreset,
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_style",
        page: Page::Picture,
        label: "NR Style",
        about: "DLSS 5 look: Standard (0), Natural (1), Cinematic (2) or Style 3 (3). Applies live.",
        target: Target::NrStyle,
        choices: &[c("standard", 0.0), c("natural", 1.0), c("cinematic", 2.0), c("3", 3.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the panel, F9).",
        target: Target::TextureDetail,
        choices: &[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    Setting {
        key: "full_reflections",
        page: Page::Picture,
        label: "Full-detail reflections",
        about: "Traces ray-traced reflections at full detail at every quality level, as the title's Ultra does. Costs GPU time.",
        target: Target::FullReflections,
        choices: SWITCH,
        when: When::Start("the title's quality table is changed at the start"),
        env: Some("LARP_FULL_REFLECTIONS"),
    },
    Setting {
        key: "depth_of_field",
        page: Page::Picture,
        label: "Depth of field",
        about: "Off: no blur. Cutscenes: blur only while a cutscene plays.",
        target: Target::ScreenEffect(ScreenEffect::DepthOfField),
        choices: DEPTH_OF_FIELD,
        when: When::Now,
        env: Some("LARP_DEPTH_OF_FIELD"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "Switches to the character's view on foot and while driving. F7 also toggles it. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    Setting {
        key: "first_person_fov",
        page: Page::Picture,
        label: "First-person FOV",
        about: "Base horizontal field of view at 16:9. Zoom still works.",
        target: Target::FirstPersonFov,
        choices: numbers![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ],
        when: When::Now,
        env: None,
    },    Setting {
        key: "third_person_fov",
        page: Page::Picture,
        label: "Third-person FOV",
        about: "Horizontal view at 16:9, on foot and in vehicles. 84 is about the game's own. Zoom still works.",
        target: Target::ThirdPersonFov,
        choices: numbers![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vignette",
        page: Page::Picture,
        label: "Vignette",
        about: "Off: the corners of the picture are not darkened.",
        target: Target::ScreenEffect(ScreenEffect::Vignette),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VIGNETTE"),
    },
    Setting {
        key: "aim_vignette",
        page: Page::Picture,
        label: "Aim and speed vignette",
        about: "Experimental, game build 1.0.2.1 only. Off: no dark vignette when aiming or moving fast; the exposure then stays as it is too.",
        target: Target::ScreenEffect(ScreenEffect::AimVignette),
        choices: SWITCH,
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_AIM_VIGNETTE"),
    },
    Setting {
        key: "dark_edges",
        page: Page::Picture,
        label: "Dark screen edges",
        about: "Off: the top, the bottom and the sides of the picture are not darkened.",
        target: Target::ScreenEffect(ScreenEffect::DarkEdges),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_DARK_EDGES"),
    },
    Setting {
        key: "heat_haze",
        page: Page::Picture,
        label: "Heat haze",
        about: "Off: the air over hot ground does not shimmer.",
        target: Target::ScreenEffect(ScreenEffect::HeatHaze),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_HEAT_HAZE"),
    },
    Setting {
        key: "yellow_filter",
        page: Page::Picture,
        label: "Yellow filter",
        about: "How much of the game's warm yellow-green tint stays. 100% is the game's own look, 0% has none. (1.0.2.1)",
        target: Target::ColorFilter,
        choices: PERCENT,
        when: When::Now,
        env: Some("LARP_YELLOW_FILTER"),
    },
    Setting {
        key: "draw_scale",
        page: Page::Picture,
        label: "Draw distance scale",
        about: "Scales object, grass and nearby texture detail distances. Default 100%. Higher values increase CPU and VRAM use.",
        target: Target::DrawScale,
        choices: DRAW_SCALE,
        when: When::Now,
        env: Some("LARP_DRAW_SCALE"),
    },
    Setting {
        key: "crowd_density",
        page: Page::Picture,
        label: "Crowd density",
        about: "Scales ambient pedestrian and scenario spawn density live (0% to 150%) to cut CPU AI and draw load (1.0.2.1).",
        target: Target::CrowdDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("LARP_CROWD_DENSITY"),
    },
    Setting {
        key: "traffic_density",
        page: Page::Picture,
        label: "Traffic density",
        about: "Scales road and parked vehicle spawn density live (0% to 150%) to cut CPU simulation and draw load (1.0.2.1).",
        target: Target::TrafficDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("LARP_TRAFFIC_DENSITY"),
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "0 turns TAA off. External temporal upscalers use 1 instead of 0 to preserve camera jitter.",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "rain_fix",
        page: Page::Picture,
        label: "Rain Fix override (F10)",
        about: "Default follows the launcher. On or Off overrides it immediately. Missions and cutscenes keep their own rain.",
        target: Target::RainFix,
        choices: SWITCH,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hud_placement",
        page: Page::Picture,
        label: "HUD placement",
        about: "Where the HUD, the menus and the HUD of the mini-games are on a picture wider than 16:9: in the 16:9 middle or at the screen's edges. Backgrounds, the map and fades fill the screen either way.",
        target: Target::HudPlacement,
        choices: &[c("centered", 0.0), c("screen edges", 1.0)],
        when: When::Now,
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "panel_scale",
        page: Page::Picture,
        label: "Performance overlay size",
        about: "Resize the F9 performance overlay and its text. Large sizes shrink to fit the screen.",
        target: Target::PanelScale,
        choices: PANEL_SCALES,
        when: When::Now,
        env: Some("LARP_PANEL_SCALE"),
    },
    Setting {
        key: "panel_opacity",
        page: Page::Picture,
        label: "Performance overlay opacity",
        about: "How solid the F9 overlay's background is. Lower lets more of the game show through.",
        target: Target::PanelOpacity,
        choices: PANEL_OPACITIES,
        when: When::Now,
        env: Some("LARP_PANEL_OPACITY"),
    },
    Setting {
        key: "panel_corner",
        page: Page::Picture,
        label: "Performance overlay position",
        about: "The corner of the screen that the F9 performance overlay sits in.",
        target: Target::PanelCorner,
        choices: PANEL_CORNERS,
        when: When::Now,
        env: Some("LARP_PANEL_CORNER"),
    },
    Setting {
        key: "perf_alerts",
        page: Page::Picture,
        label: "Perf Alerts",
        about: "Auto warns only when VRAM, memory or shader compiling hurts FPS (F11 hides it). Always shows what limits FPS at the top. Off: none.",
        target: Target::PerfAlerts,
        choices: PERF_ALERTS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "f10_style",
        page: Page::Picture,
        label: "F10 menu style",
        about: "Tequila: translucent Liquid Glass menu (default). Game: dark monochrome style matching the game's own pause and settings menu. Applies at once.",
        target: Target::F10Style,
        choices: F10_STYLES,
        when: When::Now,
        env: Some("LARP_F10_STYLE"),
    },
    untested("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset),
    untested("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Start("a crash was reported after changing reflections during play")),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    untested("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    untested("volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    untested("water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    untested("async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures.", 0x4f8, Kind::I32, QUALITY, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now),
    untested("decoration_resolution_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Now),
    untested("grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("lod_scale", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_global", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_mat_high", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("tex_lod_scale_mat_med", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now),
    untested("tex_lod_scale_mat_low", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_hd", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_orphan_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_lod", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("tex_lod_scale_slod1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now),
    untested("tex_lod_scale_slod2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now),
    untested("tex_lod_scale_slod3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now),
    untested("tex_lod_scale_slod4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now),
    untested("small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("max_tex_upgrades_per_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now),
    untested("texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now),
    untested("lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now),
    untested("ped_max_texture_quality", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("ped_prop_max_texture_quality", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    untested("pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun.", 0x588, Kind::I32, QUALITY, When::Now),
    // The scene these are traced in (0x84CEA58) is made once, at the start, with 33 instance lists above Low and
    // one at Low. The title reads the field again at any frame reset (0x5B28110): turned up, the passes read past
    // the one list (0x4EAB820); turned down, the bit lists shrink to Low's size (0x5B28160) under a scene that still
    // has more (0x3283045), and the heap breaks. From VODKA v0.9.0 (f00685be4), GPL-3.0-or-later.
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, QUALITY, When::Start("the title makes the scene they are traced in once, at start")),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Quality of shadows of see-through surfaces.", 0x59c, Kind::I32, QUALITY, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now),
    untested("shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset),
    untested("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    // Restart-only after larp-more-better (GPL-3.0-or-later): a live toggle
    // corrupts tree geometry. The default (the title's) is left alone.
    untested(
        "tree_tessellation_enabled",
        "Tree tessellation",
        "Tessellation of trees. Off can reduce tree flicker and GPU load; needs a restart.",
        0x5cc,
        Kind::Bool,
        SWITCH,
        When::Start("tessellation changes require a restart to avoid geometry corruption"),
    ),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_max_texture_quality", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    untested("water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_max_texture_quality", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("manual_mip_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    // Rows of this program alone: Tequila's settings have none of these.
    ANTI_LAG2,
    // Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
    Setting {
        key: "path_tracing",
        page: Page::Picture,
        label: "Path Tracing",
        about: "Requires DLSS Ray Reconstruction and DXR 1.1. Lite adds contact shadows and reflection guides. Full adds sun shadows and diffuse bounce. Restart after first enabling tracing. Later changes apply on frame reset.",
        target: Target::PathTracing,
        choices: &[c("off", 0.0), c("lite", 1.0), c("full", 2.0)],
        when: When::Reset,
        env: Some("LARP_PT_LITE"),
    },
    Setting {
        key: "standalone_rtao",
        page: Page::Picture,
        label: "Standalone RTAO",
        about: "Trace ambient occlusion while Path Tracing is off. Requires DXR 1.1 and DLSS, FSR or XeSS. Restart after first enabling tracing. Later changes apply on frame reset.",
        target: Target::StandaloneRtao,
        choices: SWITCH,
        when: When::Reset,
        env: Some("LARP_STANDALONE_RTAO"),
    },
    // VIPT 0.4.2 by noasden (https://github.com/noasden/VIPT), GPL-3.0-or-later
    Setting {
        key: "vipt",
        page: Page::Picture,
        label: "VIPT Path Tracing",
        about: "VIPT 0.4.2 by noasden. Path traced sun, lamps, bounced light and reflections. Requires ray tracing, DLSS and Ray Reconstruction. The first start takes a minute or more.",
        target: Target::Vipt,
        choices: SWITCH,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vipt_profile",
        page: Page::Picture,
        label: "VIPT profile",
        about: "How many rays VIPT may use. Normal is meant for most cards, light is the fastest, high and max cost much more.",
        target: Target::ViptProfile,
        choices: &[c("normal", 0.0), c("light", 1.0), c("high", 2.0), c("max", 3.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vipt_split",
        page: Page::Picture,
        label: "VIPT comparison",
        about: "The left half of the picture keeps the game's own light, the right half has VIPT's.",
        target: Target::ViptSplit,
        choices: SWITCH,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vipt_vanilla_sun",
        page: Page::Picture,
        label: "Native sun shadows",
        about: "Use the game’s sun shadows instead of VIPT ray tracing. Indirect lighting stays active.",
        target: Target::Ours(Ours::ViptVanillaSun),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VIPT_VANILLA_SUN"),
    },
    Setting {
        key: "vipt_bounces",
        page: Page::Picture,
        label: "VIPT light bounces",
        about: "More bounces cost more GPU time. Auto uses 4 on Normal. Stock uses the original profile.",
        target: Target::Ours(Ours::ViptBounces),
        choices: &[c("auto", 0.0), c("2", 2.0), c("4", 4.0), c("6", 6.0), c("stock", 255.0)],
        when: When::Now,
        env: Some("LARP_VIPT_BOUNCES"),
    },
    Setting {
        key: "vipt_half_paths",
        page: Page::Picture,
        label: "VIPT half-rate tracing",
        about: "Trace alternating pixels and reuse previous results. Auto enables this on Normal.",
        target: Target::Ours(Ours::ViptHalfPaths),
        choices: &[c("auto", 0.0), c("off", 1.0), c("on", 2.0)],
        when: When::Now,
        env: Some("LARP_VIPT_HALF_PATHS"),
    },
    Setting {
        key: "vipt_cells",
        page: Page::Picture,
        label: "VIPT light cache",
        about: "Light cache cells updated per frame. Auto uses 32k on Normal. Stock uses the original profile.",
        target: Target::Ours(Ours::ViptCells),
        choices: &[c("auto", 0.0), c("16k", 16.0), c("32k", 32.0), c("64k", 64.0), c("stock", 255.0)],
        when: When::Now,
        env: Some("LARP_VIPT_CELLS"),
    },
    Setting {
        key: "vipt_fused_guides",
        page: Page::Picture,
        label: "VIPT fused guides",
        about: "Prepare Ray Reconstruction inputs in one pass to reduce GPU work.",
        target: Target::Ours(Ours::ViptFusedGuides),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VIPT_FUSED_GUIDES"),
    },
    Setting {
        key: "rt_high_detail",
        page: Page::Picture,
        label: "RT detail radius",
        about: "Keep finer geometry within this distance for ray tracing. Larger radii cost more GPU time.",
        target: Target::Ours(Ours::RtHighDetail),
        choices: &[c("off", 0.0), c("16m", 16.0), c("24m", 24.0), c("48m", 48.0)],
        when: When::Now,
        env: Some("LARP_RT_HIGH_DETAIL"),
    },
    Setting {
        key: "vipt_local_shadows",
        page: Page::Picture,
        label: "VIPT local shadow tuning",
        about: "Reduce local shadow resolution and range when VIPT covers the full screen.",
        target: Target::Ours(Ours::ViptLocalShadows),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VIPT_LOCAL_SHADOWS"),
    },
    Setting {
        key: "vipt_local_shadow_cap",
        page: Page::Picture,
        label: "VIPT local shadow limit",
        about: "Limit local shadows when tuning is active. Off restores the game’s own limit.",
        target: Target::Ours(Ours::ViptLocalShadowCap),
        choices: &[c("off", 0.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("10", 10.0), c("12", 12.0), c("17", 17.0)],
        when: When::Now,
        env: Some("LARP_VIPT_LOCAL_SHADOW_CAP"),
    },
    Setting {
        key: "water_steady",
        page: Page::Picture,
        label: "Steady water lights",
        about: "Lamps and signs mirrored in water do not flicker. Higher is calmer. Needs Max Ray Tracing and Water in Ray Reconstruction.",
        target: Target::Ours(Ours::WaterSteady),
        choices: &[c("off", 0.0), c("low", 1.0), c("medium", 2.0), c("high", 3.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "water_brightness",
        page: Page::Picture,
        label: "Water light brightness",
        about: "How bright lamps and signs are in water. 100% is as the rays found them. Needs Steady water lights.",
        target: Target::Ours(Ours::WaterBrightness),
        choices: WATER_BRIGHTNESS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "water_sharpness",
        page: Page::Picture,
        label: "Water sharpness",
        about: "Sharper keeps lamps in water small and shaped by the waves, but can show spots. Softer hides spots. Needs Steady water lights.",
        target: Target::Ours(Ours::WaterSharpness),
        choices: &[c("softest", 0.0), c("soft", 1.0), c("normal", 2.0), c("sharp", 3.0), c("sharpest", 4.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "rr_preset",
        page: Page::Picture,
        label: "Ray Reconstruction preset",
        about: "Auto uses D for vanilla rendering and F for path tracing (E on drivers before 580).",
        target: Target::RrPreset,
        choices: &[c("auto", 0.0), c("d", 4.0), c("e", 5.0), c("f", 6.0)],
        when: When::Now,
        env: Some("LARP_DLSS_RR_PRESET"),
    },
    Setting {
        key: "dlss_preset",
        page: Page::Picture,
        label: "DLSS model",
        about: "The model DLSS works with. Default: M, and K at native size, where M costs more of the card's time.",
        target: Target::DlssPreset,
        choices: &[c("k", 11.0), c("j", 10.0), c("m", 13.0), c("l", 12.0)],
        when: When::Now,
        env: Some("LARP_DLSS_PRESET"),
    },
    Setting {
        key: "fsr4_int8",
        page: Page::Picture,
        label: "FSR 4 INT8 model",
        about: "FSR with your own amd_fidelityfx_upscaler_dx12.dll from the folder fsr4-int8 beside settings.ini in the place of AMD's.",
        target: Target::Fsr4Int8,
        choices: SWITCH,
        when: When::Start("AMD's library is loaded once, before the game begins"),
        env: Some("LARP_FSR4_INT8"),
    },
    Setting {
        key: "hud_scale",
        page: Page::Picture,
        label: "HUD scale",
        about: "Experimental: the size of the radar, which stays in the lower left corner. Not at 3840x2160 with LARP_UI_PLANE_4K=0, where the engine draws the interface into the picture itself.",
        target: Target::HudScale,
        choices: &[c("50%", 0.5), c("75%", 0.75), c("100%", 1.0), c("125%", 1.25), c("150%", 1.5)],
        when: When::Now,
        env: Some("LARP_HUD_SCALE"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Makes the finished picture brighter or darker, not the interface over it (-2.0 to +2.0 EV).",
        target: Target::Exposure,
        choices: &[
            c("-2.0", -2.0),
            c("-1.5", -1.5),
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0.0", 0.0),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
            c("+1.5", 1.5),
            c("+2.0", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_EXPOSURE"),
    },
    Setting {
        key: "nvapi_cvv",
        page: Page::Picture,
        label: "NVAPI CPU-Visible VRAM (CVV)",
        about: "For an NVIDIA card with Resizable BAR where Windows has no memory of the card the processor writes (RTX 20, or Windows before 11 24H2): NVIDIA's driver gives it. Changes nothing where Windows has it.",
        target: Target::NvapiCvv,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Start("the card's memory is taken once, at the start"),
        env: Some("LARP_CVV"),
    },
    Setting {
        key: "ray_tracing",
        page: Page::Picture,
        label: "Ray tracing",
        about: "Off: nothing is built for rays and they find nothing, which is faster; rooms are darker. Software is the same as hardware here.",
        target: Target::Light(Light::Rays),
        choices: &[c("hardware", 1.0), c("software", 2.0), c("off", 0.0)],
        when: When::Start("the title takes memory for what rays find when it loads it"),
        env: Some("LARP_RAY_TRACING"),
    },
    Setting {
        key: "hw_rt_host",
        page: Page::Picture,
        label: "RT build (hardware)",
        about: "The card's own builder, in memory of its own. There is no other way in this program.",
        target: Target::Light(Light::RaysBuild),
        choices: &[c("card", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hw_rt_positions",
        page: Page::Picture,
        label: "RT hit triangles (HW)",
        about: "Programs always find the triangles that rays hit. There is no other way in this program.",
        target: Target::Light(Light::RaysTriangles),
        choices: &[c("on", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hw_rt_compact",
        page: Page::Picture,
        label: "RT compaction (HW)",
        about: "Structures are made smaller when the title asks for it. There is no other way in this program.",
        target: Target::Light(Light::RaysCompaction),
        choices: &[c("title", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "distant_rt_shadows",
        page: Page::Picture,
        label: "Distant RT shadows",
        about: "Off: far lights throw no shadows by rays, which is a little faster.",
        target: Target::Light(Light::DistantShadows),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_DISTANT_RT_SHADOWS"),
    },
    Setting {
        key: "shadow_lift",
        page: Page::Picture,
        label: "Gray shadow lift",
        about: "Makes the dark parts of the finished picture lighter; bright ones and the interface stay. In HDR black stays black as well.",
        target: Target::Light(Light::ShadowLift),
        choices: &[
            c("off", 0.0),
            c("10%", 0.03),
            c("20%", 0.06),
            c("30%", 0.09),
            c("40%", 0.12),
            c("50%", 0.15),
            c("60%", 0.18),
            c("70%", 0.21),
            c("80%", 0.24),
            c("90%", 0.27),
            c("100%", 0.3),
        ],
        when: When::Now,
        env: Some("LARP_SHADOW_LIFT"),
    },
    Setting {
        key: "water_light",
        page: Page::Picture,
        label: "Water light",
        about: "Off: no light in the depth of water, which is darker and bluer then, and a little faster.",
        target: Target::Light(Light::Water),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_WATER_LIGHT"),
    },
    Setting {
        key: "leave_out",
        page: Page::Picture,
        label: "Heap defrag and heat haze",
        about: "Left out: neither the heap's defragmentation nor the shimmering air run. For tests.",
        target: Target::Light(Light::Passes),
        choices: &[c("run", 1.0), c("left out", 0.0)],
        when: When::Now,
        env: Some("LARP_LEAVE_OUT"),
    },
    Setting {
        key: "light_estimate",
        page: Page::Picture,
        label: "Light estimate",
        about: "Puts an estimate where rays would find the light of walls and floors. More is brighter in the shade; off, rooms are dark. Only with ray tracing off.",
        target: Target::Light(Light::Estimate),
        choices: &[c("0.8", 0.8), c("1", 1.0), c("0.5", 0.5), c("off", 0.0)],
        when: When::Now,
        env: Some("LARP_AMBIENT"),
    },
    Setting {
        key: "neutral_probe",
        page: Page::Picture,
        label: "Neutral probe light",
        about: "The same faint grey light everywhere in place of the light estimate. Only with ray tracing off.",
        target: Target::Light(Light::Neutral),
        choices: &[c("off", 0.0), c("on", 0.3)],
        when: When::Now,
        env: Some("LARP_PROBE_NEUTRAL"),
    },
    Setting {
        key: "reflection_estimate",
        page: Page::Picture,
        label: "Reflection estimate",
        about: "Reflections show an estimate of what is around. Its colours are rough. Only with ray tracing off.",
        target: Target::Light(Light::Reflections),
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_AMBIENT_SPECULAR"),
    },
    Setting {
        key: "fog_cap",
        page: Page::Picture,
        label: "Fog brightness cap",
        about: "The most fog and haze are lit, as a multiple of the light around. Less is less glow. Needs the light estimate. Only with ray tracing off.",
        target: Target::Light(Light::Air),
        choices: &[c("1", 1.0), c("0.5", 0.5), c("0.6", 0.6), c("0.75", 0.75), c("1.5", 1.5), c("2", 2.0), c("no cap", 0.0)],
        when: When::Now,
        env: Some("LARP_AMBIENT_AIR"),
    },
    Setting {
        key: "mirror_light",
        page: Page::Picture,
        label: "Mirror light",
        about: "Lights the room in mirrors, which is black otherwise. More is brighter. Needs the light estimate. Only with ray tracing off.",
        target: Target::Light(Light::Mirror),
        choices: &[c("1", 1.0), c("off", 0.0), c("2", 2.0), c("4", 4.0)],
        when: When::Now,
        env: Some("LARP_MIRROR_AMBIENT"),
    },
    // Darner 91a50d0 (GPL-3.0-or-later).
    Setting {
        key: "nr_passes",
        page: Page::Picture,
        label: "NR Passes",
        about: "Run DLSS 5 on its own result up to ten times. Each pass costs GPU time and memory. Changing the count reloads the model.",
        target: Target::NrPasses,
        choices: numbers!(1, 2, 3, 4, 5, 6, 7, 8, 9, 10),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_color_tone",
        page: Page::Picture,
        label: "NR Color Tone",
        about: "Blend in DLSS 5 colors. At 0% only light and detail change. Below 100% this adds a color pass and may reload the model.",
        target: Target::NrColorTone,
        choices: &[
            c("0%", 0.0), c("5%", 0.05), c("10%", 0.1), c("15%", 0.15), c("20%", 0.2), c("25%", 0.25), c("30%", 0.3),
            c("35%", 0.35), c("40%", 0.4), c("45%", 0.45), c("50%", 0.5), c("55%", 0.55), c("60%", 0.6), c("65%", 0.65),
            c("70%", 0.7), c("75%", 0.75), c("80%", 0.8), c("85%", 0.85), c("90%", 0.9), c("95%", 0.95), c("100%", 1.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sharper_textures",
        page: Page::Picture,
        label: "Sharper textures",
        about: "Load up to one finer texture level when upscaling and keep loading detail at high speed. Uses more video memory. Off by default.",
        target: Target::SharperTextures,
        choices: SWITCH,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "mip_bias",
        page: Page::Picture,
        label: "Texture LOD bias",
        about: "Below 0 surfaces are sharper and may flicker. Stable follows the upscaler's render size where the title has not asked for sharper ones itself; auto goes one level further than the render size, auto-soft does not.",
        target: Target::MipBias,
        choices: MIP_BIASES,
        when: When::Start("the title makes its samplers when it starts"),
        env: Some("LARP_MIP_BIAS"),
    },
    // Darner b71ed85 (GPL-3.0-or-later), kept in the Native section after the shared settings.
    Setting {
        key: "color_temperature",
        page: Page::Picture,
        label: "Color temperature",
        about: "Cool the scene toward blue or warm it toward yellow. At 0% the colors are unchanged. The separate interface keeps its own colors.",
        target: Target::Warmth,
        choices: &TEMPERATURE,
        when: When::Now,
        env: Some("LARP_COLOR_TEMPERATURE"),
    },
    Setting {
        key: "darkening_strength",
        page: Page::Picture,
        label: "Screen darkening strength",
        about: "Scale dark edges and the screen overlay together. Reset to custom to follow their individual switches.",
        target: Target::Darkening,
        choices: DARKENING,
        when: When::Now,
        env: Some("LARP_DARKENING_STRENGTH"),
    },
    Setting {
        key: "screen_overlay",
        page: Page::Picture,
        label: "Screen overlay",
        about: "Off: no texture is laid over the whole picture.",
        target: Target::ScreenEffect(ScreenEffect::Overlay),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_SCREEN_OVERLAY"),
    },
    Setting {
        key: "lens_flare",
        page: Page::Picture,
        label: "Lens flare",
        about: "Off: the sun and lamps make no flares in the lens.",
        target: Target::ScreenEffect(ScreenEffect::LensFlare),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_LENS_FLARE"),
    },
    Setting {
        key: "weather",
        page: Page::Picture,
        label: "Weather",
        about: "Rain: wet weathers bring rain that falls. Varied: every weather in turn too, seasons and story not followed.",
        target: Target::WeatherLook,
        choices: &[c("game", 0.0), c("rain", 1.0), c("varied", 2.0)],
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_WEATHER"),
    },
    Setting {
        key: "overlay_mode",
        page: Page::Picture,
        label: "Performance overlay mode",
        about: "Off, Mini, Simple or Full. Its key changes this too, and the next start remembers it.",
        target: Target::OverlayMode,
        choices: OVERLAY_MODES,
        when: When::Now,
        env: Some("LARP_PERF_OVERLAY"),
    },
    Setting {
        key: "overlay_key",
        page: Page::Picture,
        label: "Performance overlay key",
        about: "Goes through Off, Mini, Simple and Full. The key does nothing else then. Off: no key.",
        target: Target::OverlayKey,
        choices: OVERLAY_KEYS,
        when: When::Now,
        env: Some("LARP_OVERLAY_KEY"),
    },
    Setting {
        key: "menu_key",
        page: Page::Picture,
        label: "Menu key",
        about: "Opens and closes this menu. While something else has the key, it is F10.",
        target: Target::MenuKey,
        choices: MENU_KEYS,
        when: When::Now,
        env: Some("LARP_MENU_KEY"),
    },
    Setting {
        key: "first_person_key",
        page: Page::Picture,
        label: "First-person key",
        about: "Choose Off to free F7 for another action.",
        target: Target::FirstPersonKey,
        choices: &[c("f7", 0x76 as f64), c("off", 0.0)],
        when: When::Now,
        env: Some("LARP_FIRST_PERSON_KEY"),
    },
    Setting {
        key: "first_person_prompt",
        page: Page::Picture,
        label: "1P/3P button prompt",
        about: "The game's own prompt switches first and third person. Next start.",
        target: Target::FirstPersonPrompt,
        choices: SWITCH,
        when: When::Start("the title's prompt is put in at the start"),
        env: Some("LARP_FIRST_PERSON_PROMPT"),
    },
    // (Tequila has these two in its menu only, for as long as the game runs.)
    ours(
        "hdr_brightness_multiplier",
        "HDR Brightness Multiplier",
        "Scale HDR scene exposure from 0.25x to 4x. HUD brightness stays the same.",
        Ours::HdrBrightness,
        &[
            c("0.25x", 0.25),
            c("0.50x", 0.5),
            c("0.75x", 0.75),
            c("0.875x", 0.875),
            c("1.00x", 1.0),
            c("1.125x", 1.125),
            c("1.25x", 1.25),
            c("1.50x", 1.5),
            c("1.75x", 1.75),
            c("2.00x", 2.0),
            c("2.50x", 2.5),
            c("3.00x", 3.0),
            c("3.50x", 3.5),
            c("4.00x", 4.0),
        ],
        When::Now,
        Some("LARP_HDR_BRIGHTNESS"),
    ),
    ours(
        "hdr_peak_nits",
        "HDR Peak Nits",
        "The brightest the game makes its HDR picture for. Display follows the peak the screen reports.",
        Ours::HdrPeak,
        &[
            c("Display", 0.0),
            c("400", 400.0),
            c("500", 500.0),
            c("600", 600.0),
            c("700", 700.0),
            c("800", 800.0),
            c("900", 900.0),
            c("1000", 1000.0),
            c("1200", 1200.0),
            c("1400", 1400.0),
            c("1500", 1500.0),
            c("1600", 1600.0),
            c("2000", 2000.0),
            c("3000", 3000.0),
            c("4000", 4000.0),
            c("10000", 10000.0),
        ],
        When::Start("the title is told of the screen once"),
        Some("LARP_HDR_PEAK_NITS"),
    ),
    ours(
        "dolby_vision",
        "Windows Dolby Vision compatibility",
        "With HDR on: leave out HDR10 metadata so Windows can process the picture as Dolby Vision. Auto: only when Windows sends Dolby Vision.",
        Ours::DolbyVision,
        &[c("off", 0.0), c("auto", 2.0), c("on", 1.0)],
        When::Start("the window's HDR is set up as it was chosen at the start"),
        Some("LARP_DOLBY_VISION"),
    ),
    ours(
        "adapter",
        "Graphics card",
        "Which card draws the game, by its place in the PC's list of cards; another takes over if it cannot.",
        Ours::Adapter,
        &[c("#1", 1.0), c("#2", 2.0), c("#3", 3.0), c("#4", 4.0)],
        When::Start("everything is made with the card"),
        Some("LARP_ADAPTER"),
    ),
    ours(
        "pace",
        "Frame pacing",
        "Each frame stays for the same number of screen refreshes. Auto: for as few as the PC keeps up with.",
        Ours::Pace,
        &[c("off", 0.0), c("auto", -1.0), c("1", 1.0), c("2", 2.0), c("4", 4.0)],
        When::Now,
        Some("LARP_PACE"),
    ),
    ours(
        "skip_intro",
        "Skip intro videos",
        "On leaves out the videos before the menu; all leaves out the menu's moving pictures as well.",
        Ours::SkipIntro,
        &[c("off", 0.0), c("on", 1.0), c("all", 2.0)],
        When::Now,
        Some("LARP_SKIP_INTRO"),
    ),
    ours(
        "skip_start",
        "Skip start screen",
        "Presses A for you every two seconds until the world is there.",
        Ours::SkipStart,
        SWITCH,
        When::Now,
        Some("LARP_SKIP_START"),
    ),
    ours(
        "dark_title",
        "Dark title bar",
        "The window's title bar; auto is as Windows has its apps.",
        Ours::DarkTitle,
        &[c("off", 0.0), c("on", 1.0), c("auto", 2.0)],
        When::Now,
        Some("LARP_DARK_TITLE"),
    ),
    ours("keep_awake", "Keep screen on", "The screen stays on while the game runs.", Ours::KeepAwake, SWITCH, When::Now, Some("LARP_KEEP_AWAKE")),
    ours(
        "pause_idle",
        "Idle power saver",
        "Paused and not touched for this long, the game goes at 5 frames a second until you touch something.",
        Ours::PauseIdle,
        &[c("off", 0.0), c("1 min", 60.0), c("5 min", 300.0)],
        When::Now,
        Some("LARP_PAUSE_IDLE_SECS"),
    ),
    ours(
        "record_side",
        "Render thread priority boost",
        "The threads that draw go before the game's other workers. Off: as the game ranks them.",
        Ours::RecordSide,
        SWITCH,
        When::Start("the title makes its threads at start"),
        Some("LARP_RECORD_SIDE"),
    ),
    ours(
        "screenshot_folder",
        "Screenshot folder",
        "Where pictures of the screen go: beside your saves, in Pictures, or in Videos/Captures.",
        Ours::ScreenshotFolder,
        &[c("tequila", 0.0), c("pictures", 1.0), c("captures", 2.0)],
        When::Now,
        None,
    ),
    // (From Xiaohu 4.3.0, GPL-3.0-or-later.)
    ours(
        "photo_mode",
        "Free-camera photo mode",
        "End stops the world and frees the camera: fly, zoom, change hour and weather, save a clean picture. Next start. With OptiScaler: Home.",
        Ours::PhotoMode,
        SWITCH,
        When::Start("its places in the title are taken before that runs"),
        Some("LARP_PC_PHOTO_MODE"),
    ),
    ours(
        "dsp_gain",
        "World speaker volume",
        "How loud the echo of rooms and the world's loudspeakers is.",
        Ours::SpeakerVolume,
        &[c("100%", 1.0), c("150%", 1.5), c("200%", 2.0), c("300%", 3.0), c("400%", 4.0)],
        When::Now,
        Some("LARP_DSP_GAIN"),
    ),
    // The Sound page of COROQ 1.5.1 (rad:z4UZCHMaBaq3yLXwHoG1q5DXVQL5U, GPL-3.0-or-later).
    ours(
        "audio_device",
        "Output device",
        "Where the sound plays. If it is unplugged, the Windows default takes over. Changing it cuts the sound for about a second.",
        Ours::AudioDevice,
        AUDIO_DEVICES,
        When::Now,
        Some("LARP_AUDIO_DEVICE"),
    ),
    ours("audio_volume", "Volume", "How loud the game is.", Ours::AudioVolume, VOLUMES, When::Now, Some("LARP_AUDIO_VOLUME")),
    ours(
        "audio_mute_background",
        "Mute in the background",
        "Silent while another window is in front.",
        Ours::AudioMuteBackground,
        SWITCH,
        When::Now,
        Some("LARP_AUDIO_MUTE_BACKGROUND"),
    ),
    ours(
        "audio_speakers",
        "Speakers",
        "Auto follows the output device. Changing it cuts the sound for about a second.",
        Ours::AudioSpeakers,
        &[c("auto", 0.0), c("stereo", 2.0), c("5.1", 6.0), c("7.1", 8.0)],
        When::Now,
        Some("LARP_AUDIO_SPEAKERS"),
    ),
    ours(
        "audio_latency",
        "Audio latency",
        "Safe decodes 43 ms more ahead, to prevent crackling when the processor is busy. Low decodes less ahead.",
        Ours::AudioLatency,
        &[c("auto", 0.0), c("low", 1.0), c("safe", 2.0)],
        When::Now,
        Some("LARP_AUDIO_LATENCY"),
    ),
    ours(
        "audio_cores",
        "Audio cores",
        "Where the audio threads run: fast is beside the threads that draw, primary there on one thread per core, all is any core.",
        Ours::AudioCores,
        &[c("fast", 0.0), c("primary", 1.0), c("all", 2.0)],
        When::Start("the audio threads are placed when they begin"),
        Some("LARP_AUDIO_CORES"),
    ),
    ours(
        "audio_realtime",
        "Real-time audio",
        "Puts the audio threads in Windows' Pro Audio scheduling. Can slow small or hybrid processors.",
        Ours::AudioRealtime,
        SWITCH,
        When::Start("the audio threads ask Windows when they begin"),
        Some("LARP_AUDIO_REALTIME"),
    ),
    ours(
        "aspect_ratio",
        "Aspect ratio",
        "The shape of the picture at a Resolution of 2560x1440, with as many lines: 21:9 is 3440x1440.",
        Ours::AspectRatio,
        &[c("16:9", 0.0), c("16:10", 1.0), c("21:9", 2.0), c("32:9", 3.0), c("4:3", 4.0)],
        When::Start("the title makes its window and back buffers at this size once, at start"),
        Some("LARP_ASPECT"),
    ),
    ours(
        "supersampling",
        "Supersampling",
        "Draws a larger picture than the Resolution and brings it down to it. Only up to 3840x2160 (2560x1440 on Series S): 1.5 at 2560x1440, 2 at 1920x1080.",
        Ours::Supersampling,
        &[c("off", 0.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)],
        When::Start("the title makes its window and back buffers at this size once, at start"),
        Some("LARP_SUPERSAMPLING"),
    ),
    ours(
        "stretch",
        "Stretch",
        "Fills a window of another shape with the picture, in place of black beside it.",
        Ours::Stretch,
        SWITCH,
        When::Now,
        Some("LARP_STRETCH"),
    ),
    ours(
        "pause_bars",
        "Black bars beside the pause menu",
        "On a picture wider than 16:9: black beside the pause menu and the map, in place of the world.",
        Ours::PauseBars,
        SWITCH,
        When::Now,
        Some("LARP_PAUSE_BARS"),
    ),
    ours(
        "cutscene_bars",
        "Black bars in cutscenes",
        "The game's black bars above and below its cutscenes.",
        Ours::CutsceneBars,
        SWITCH,
        When::Now,
        Some("LARP_CUTSCENE_BARS"),
    ),
    ours(
        "cutscene_gate",
        "Frame gen paused in cutscenes",
        "Frame generation pauses while a cutscene plays and comes back when it ends, so its sound and timing stay right. Game build 1.0.2.1 only.",
        Ours::CutsceneGate,
        SWITCH,
        When::Now,
        Some("LARP_CUTSCENE_GATE"),
    ),
    ours(
        "steady_indirect_light",
        "Steady indirect light",
        "Keeps light reflected from walls and floors steady, so soft spots and dots do not flash with DLSS or while the camera turns. Turn it off if light or shade trails behind vehicles.",
        Ours::SteadyLight,
        SWITCH,
        When::Start("the program for it is chosen before the pipelines are made"),
        Some("LARP_STEADY_INDIRECT_LIGHT"),
    ),
    ours(
        "preload_workers",
        "Precompile workers",
        "How many threads compile shaders before the game starts. Auto: all of the processor's but two.",
        Ours::PreloadWorkers,
        &[c("auto", 0.0), c("1", 1.0), c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        When::Start("shaders are compiled before the title starts"),
        Some("LARP_PRELOAD_JOBS"),
    ),
    // LMB v0.9.0 gameinput/pad_camera.rs and settings/overlay.rs (GPL-3.0-or-later).
    ours(
        "pad_first_person",
        "First-person shortcut",
        "Switch camera for this session. A full trigger keeps chords free for aiming. Steam Grip uses the upper right paddle.",
        Ours::PadFirstPerson,
        &[
            c("off", 0.0),
            c("square_dpad_down", 1.0),
            c("stick_clicks", 2.0),
            c("steam_grip", 3.0),
            c("triangle_dpad_down", 4.0),
        ],
        When::Now,
        Some("LARP_PAD_FIRST_PERSON"),
    ),
    ours(
        "camera_notice",
        "Camera switch notice",
        "Show First person or Third person when switching views with F7 or the controller shortcut.",
        Ours::CameraNotice,
        SWITCH,
        When::Now,
        None,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: usize) -> usize {
        let mut lines = 1;
        let mut col = 0;
        for word in text.split_whitespace() {
            let w = word.chars().count();
            if col > 0 && col + 1 + w <= width {
                col += 1 + w;
            } else {
                if col > 0 {
                    lines += 1;
                }
                col = w;
            }
        }
        lines
    }

    #[test]
    fn the_frame_rate_cap_offers_the_rates_the_launcher_does() {
        let def = SETTINGS.iter().find(|s| s.key == "frame_rate").unwrap();
        let rates: Vec<f64> = def.choices.iter().map(|c| c.value).collect();
        assert_eq!(rates, [20.0, 25.0, 30.0, 40.0, 60.0, 80.0, 100.0, 120.0, 144.0, 240.0]);
        for c in def.choices {
            assert_eq!(c.text.parse::<f64>().unwrap(), c.value);
        }
    }

    /// The launcher's Aspect ratio of a size (`aspectGroup` in `controls.ts`), within 3 %.
    fn aspect_name(w: u32, h: u32) -> Option<&'static str> {
        [("16:9", 16, 9), ("16:10", 16, 10), ("21:9", 21, 9), ("32:10", 32, 10), ("32:9", 32, 9), ("3:2", 3, 2), ("4:3", 4, 3)].into_iter().find_map(|(name, x, y)| {
            let (a, b) = (w * y, h * x);
            (a.max(b) * 100 <= a.min(b) * 103).then_some(name)
        })
    }

    #[test]
    fn resolution_offers_listed_and_patched_sizes_in_descending_order() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        let sizes: Vec<(u32, u32)> = def.choices.iter().map(|c| size_of(c.value)).collect();
        assert!(sizes.windows(2).all(|pair| pair[0] > pair[1]));
        for (w, h) in TITLE_SIZES {
            assert!(sizes.contains(&(w, h)), "{w}x{h}");
            assert!(title_lists(w, h));
        }
        for c in def.choices {
            let (w, h) = size_of(c.value);
            assert_eq!(c.text, format!("{w}x{h}"));
            assert_eq!(output_choice(&c.text.to_uppercase()), Some((w, h)));
            // Only offer unlisted sizes covered by the hosted patches.
            if !title_lists(w, h) {
                assert!(aspect_name(w, h).is_some(), "{w}x{h}");
                assert!((640..=7680).contains(&w) && (360..=4320).contains(&h));
            }
        }
        assert_eq!(ui_plane(2560, 1600), (3840, 2400));
        assert_eq!(ui_plane(1920, 1200), (3840, 2400));
        assert_eq!(ui_plane(3840, 2400), (3878, 2424));
        assert_eq!(ui_plane(5120, 2160), (5171, 2182));
        assert_eq!(ui_plane(1920, 1080), (3840, 2160));
        assert_eq!(output_choice(" 2560x1600 "), Some((2560, 1600)));
        assert!(!title_lists(2560, 1600));
        assert_eq!(output_choice("3441x1440"), None);
    }

    #[test]
    fn ultrawide_preset_requests_the_any_resolution_patches_at_launch() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        assert!(def.at_launch());
        assert_eq!(def.env, Some("LARP_RESOLUTION"));
        let (w, h) = output_choice(" 3440X1440 ").unwrap();
        assert_eq!((w, h), (3440, 1440));
        assert!(!title_lists(w, h));
        assert_eq!(ui_plane(w, h), (5160, 2160));
    }

    #[test]
    fn native_mode_and_series_s_help_fit_the_menu() {
        let mode = SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap();
        assert!(lines(mode.about, 74) <= 2);
        for size in ["1920x1080", "2560x1440"] {
            assert!(mode.about.contains(size));
            assert!(output_choice(size).is_some());
        }
        assert!(mode.choices.iter().any(|c| c.text == "native" && c.value == 1.0));
        assert!(mode.choices.iter().any(|c| c.text == "quality" && c.value == 2.0 / 3.0));
    }

    #[test]
    fn upscaler_modes_keep_their_places() {
        let mode = SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap();
        let texts: Vec<_> = mode.choices.iter().map(|c| c.text).collect();
        assert_eq!(texts, ["native", "ultra quality", "quality", "balanced", "performance", "ultra performance"]);
        assert!(mode.choices.windows(2).all(|w| w[0].value > w[1].value));
    }

    #[test]
    fn panel_scale_is_a_live_picture_setting() {
        let def = SETTINGS.iter().find(|s| s.key == "panel_scale").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::PanelScale);
        assert_eq!(def.target.layer_default(), Some("100%"));
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert_eq!(def.when, When::Now);
        assert_eq!(def.env, Some("LARP_PANEL_SCALE"));
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2);
        assert_eq!(def.choices.len(), 5);
        for (choice, percent) in def.choices.iter().zip([75, 100, 125, 150, 200]) {
            assert_eq!(choice.text, format!("{percent}%"));
            assert_eq!(choice.value, f64::from(percent) / 100.0);
        }
    }

    #[test]
    fn panel_corner_is_a_live_setting_beside_the_overlays_others() {
        let at = |key| SETTINGS.iter().position(|s| s.key == key).unwrap();
        let def = &SETTINGS[at("panel_corner")];
        assert_eq!((def.target, def.target.layer_default(), def.env), (Target::PanelCorner, Some("top-left"), Some("LARP_PANEL_CORNER")));
        assert!(def.when == When::Now && !def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2);
        let choices: Vec<_> = def.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, [("top-left", 0.0), ("top-right", 1.0), ("bottom-left", 2.0), ("bottom-right", 3.0)]);
        assert_eq!([at("panel_opacity"), at("panel_corner"), at("perf_alerts")], [1, 2, 3].map(|n| at("panel_scale") + n));
    }

    #[test]
    fn the_overlay_keeps_its_mode_and_has_a_key_of_its_own() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        for (key, target, usual, env) in [
            ("overlay_mode", Target::OverlayMode, "launcher", "LARP_PERF_OVERLAY"),
            ("overlay_key", Target::OverlayKey, "f9", "LARP_OVERLAY_KEY"),
            ("first_person_key", Target::FirstPersonKey, "f7", "LARP_FIRST_PERSON_KEY"),
        ] {
            let def = of(key);
            assert_eq!((def.target, def.target.layer_default(), def.env, def.when), (target, Some(usual), Some(env), When::Now));
            assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
            assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{key}");
        }
        assert_eq!(of("overlay_mode").choices.iter().map(|c| c.text).collect::<Vec<_>>(), ["off", "mini", "simple", "full"]);
        let keys = of("overlay_key").choices;
        let vk = |text: &str| keys.iter().find(|c| c.text == text).map(|c| c.value);
        assert_eq!([vk("f1"), vk("f9"), vk("off"), vk("f10"), vk("f11"), vk("f12")], [Some(112.0), Some(120.0), Some(0.0), None, None, None]);
        assert!(keys.iter().enumerate().all(|(i, a)| keys[..i].iter().all(|b| a.value != b.value)), "each key once");
    }

    /// Tequila's table, as its own crate has it.
    #[allow(dead_code)]
    #[path = "../../../../../../crates/larp-game/src/settings.rs"]
    mod tequila;

    #[test]
    fn the_menu_always_has_a_key() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        let def = of("menu_key");
        assert_eq!((def.target, def.target.layer_default(), def.env, def.when), (Target::MenuKey, Some("f10"), Some("LARP_MENU_KEY"), When::Now));
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2);
        // The overlay's keys and F10, without "off".
        let keys = |def: &Setting, but: &str| def.choices.iter().filter(|c| c.text != but).map(|c| (c.text, c.value)).collect::<Vec<_>>();
        assert_eq!(keys(def, "f10"), keys(of("overlay_key"), "off"));
        assert!(def.choices.iter().any(|c| (c.text, c.value) == ("f10", 121.0)) && def.choices.iter().all(|c| c.value != 0.0));
    }

    #[test]
    fn tequilas_rows_come_first_and_are_the_truth() {
        // Its renderer reads these once, at the start; here they count at once, and say so.
        let live = ["depth_of_field", "vignette", "dark_edges", "heat_haze", "hud_placement"];
        // Which files are wanted (Frame Warp needs none here), that it is changed at once, and what ANR does.
        let said_otherwise =
            ["upscaler_mode", "frame_generator", "frame_warp", "frame_warp_reach", "upscaler", "ray_reconstruction", "beer_rr", "frame_generation"];
        assert!(SETTINGS.len() > tequila::SETTINGS.len());
        assert_eq!(TEQUILAS, tequila::SETTINGS.len());
        for (ours, theirs) in SETTINGS.iter().zip(tequila::SETTINGS) {
            let key = theirs.key;
            assert_eq!((ours.key, ours.label, ours.env), (key, theirs.label, theirs.env));
            assert_eq!(format!("{:?}", ours.page), format!("{:?}", theirs.page), "{key}");
            assert_eq!(format!("{:?}", ours.target), format!("{:?}", theirs.target), "{key}");
            assert_eq!(ours.target.layer_default(), theirs.target.layer_default(), "{key}");
            assert_eq!(ours.target.in_block(), theirs.target.in_block(), "{key}");
            let values: Vec<_> = theirs.choices.iter().map(|c| (c.text, c.value)).collect();
            // Only this engine can tell when a cutscene plays: one value more between the two, which stay theirs.
            let mut mine: Vec<_> = ours.choices.iter().map(|c| (c.text, c.value)).collect();
            if key == "depth_of_field" {
                assert_eq!(mine.remove(1), ("cutscenes", 2.0));
            }
            // Nor does Classic have ANR, which alone makes four and five pictures between two.
            match key {
                "upscaler" | "frame_generator" => assert_eq!(mine.pop(), Some(("anr", 4.0))),
                "frame_generation" => assert_eq!(mine.split_off(mine.len() - 2), [("5x", 4.0), ("6x", 5.0)]),
                _ => {}
            }
            assert_eq!(mine, values, "{key}");
            if live.contains(&key) {
                assert_eq!(ours.when, When::Now, "{key}");
            } else {
                assert_eq!(format!("{:?}", ours.when), format!("{:?}", theirs.when), "{key}");
                assert!(said_otherwise.contains(&key) || ours.about == theirs.about, "{key}");
            }
        }
    }

    /// (No value of ours could be taken for one of Tequila's.)
    #[test]
    fn the_rows_after_them_are_unknown_to_tequila() {
        for ours in &SETTINGS[tequila::SETTINGS.len()..] {
            assert!(tequila::SETTINGS.iter().all(|s| s.key != ours.key), "{}", ours.key);
        }
    }

    #[test]
    fn the_sound_is_as_it_was_until_something_is_chosen() {
        let of = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        for (key, usual, live) in [
            ("audio_device", "Windows default", true),
            ("audio_volume", "100%", true),
            ("audio_mute_background", "off", true),
            ("audio_speakers", "auto", true),
            ("audio_latency", "auto", true),
            ("audio_cores", "fast", false),
            ("audio_realtime", "off", false),
        ] {
            let def = of(key);
            assert_eq!((def.target.layer_default(), def.when == When::Now), (Some(usual), live), "{key}");
            assert_eq!(def.env, Some(format!("LARP_{}", key.to_ascii_uppercase()).as_str()), "{key}");
            assert!(lines(def.about, 74) <= 2 && !def.target.in_block() && !def.at_launch(), "{key}");
            assert!(key == "audio_device" || def.choices.iter().any(|c| c.text == usual), "{key}");
        }
        let texts = |key: &str| of(key).choices.iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(texts("audio_speakers"), ["auto", "stereo", "5.1", "7.1"]);
        assert_eq!(texts("audio_latency"), ["auto", "low", "safe"]);
        assert_eq!(texts("audio_cores"), ["fast", "primary", "all"]);
        for (n, volume) in of("audio_volume").choices.iter().enumerate() {
            assert_eq!((volume.text, volume.value), (format!("{}%", n * 5).as_str(), n as f64 * 5.0));
        }
        for (n, device) in of("audio_device").choices.iter().enumerate() {
            assert_eq!((device.text, device.value), (format!("#{}", n + 1).as_str(), n as f64 + 1.0));
        }
    }

    #[test]
    fn every_key_is_in_the_table_once() {
        for (n, s) in SETTINGS.iter().enumerate() {
            assert!(SETTINGS[n + 1..].iter().all(|o| o.key != s.key), "{}", s.key);
            if let Some(env) = s.env {
                assert!(SETTINGS[n + 1..].iter().all(|o| o.env != Some(env)), "{env}");
            }
        }
    }

    #[test]
    fn the_screen_effects_keep_the_titles_look_unless_asked() {
        let keys = ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"];
        for key in keys {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.target, Target::ScreenEffect(_)), "{key}");
            assert_eq!(s.page, Page::Picture, "{key}");
            assert_eq!(s.choices, if key == "depth_of_field" { DEPTH_OF_FIELD } else { SWITCH }, "{key}");
            assert_eq!(s.target.layer_default(), Some("on"), "{key}");
            assert!(!s.target.in_block(), "{key}");
            assert!(!s.at_launch(), "{key}");
            // (The one of them that is a jump in the engine's code is changed before that runs.)
            assert_eq!(matches!(s.when, When::Start(_)), key == "aim_vignette", "{key}");
            assert_eq!(s.env, Some(format!("LARP_{}", key.to_ascii_uppercase()).as_str()), "{key}");
            assert!(lines(s.about, 74) <= 2, "{key}: {}", s.about);
        }
    }
}
