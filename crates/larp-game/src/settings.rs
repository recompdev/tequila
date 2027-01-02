// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `larp_hle::settings`):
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

/// What an option sets.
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
    /// Experimental NVIDIA Reflex 2 Frame Warp: 0 off (default), 1 on.
    FrameWarp,
    /// The most Frame Warp turns a frame, in degrees
    /// (`larp_gpu::framewarp::set_reach`).
    FrameWarpReach,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// Which sharpening filter runs on DLSS output (`larp_gpu::sharpen`):
    /// 0 AMD RCAS (default), 1 AMD CAS.
    Sharpener,
    /// DLSS Ray Reconstruction: 0 off, 1 on.
    RayReconstruction,
    /// Beer RR, "Max Ray Tracing" to the player: Ray Reconstruction takes the title's reflection rays raw
    /// (`larp_gpu::rrraw`): 0 off, 1 on.
    BeerRr,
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
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 3.
    FrameGeneration,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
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
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// How the presentation window is shown (`larp_gpu::ask_display_mode`):
    /// 0 windowed, 1 borderless fullscreen (default; Alt+Enter toggles).
    DisplayMode,
    /// HDR output (`larp_gpu::hdr::ask`): 0 off (SDR), 1 on (HDR10), 2 RenoDX
    /// HDR (HDR10 with a grading of the scene before the interface).
    Hdr,
    /// Nits the title's interface planes and the layer's overlays are
    /// shown at on an HDR10 output (`larp_gpu::hdr::ask_paper_white`).
    HdrPaperWhite,
    /// Independent game HUD white in RenoDX mode, in nits.
    HdrUiNits,
    /// Dword in the shared RenoDX calibration buffer.
    Reno4(usize),
    /// Composite draw distance scale (`lod_scale`, `grass_lod`, and inverse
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
    /// F9 performance overlay background opacity (how much of the game shows through).
    PanelOpacity,
    /// The corner of the F9 performance overlay: 1 is the right side, 2 the bottom.
    PanelCorner,
    /// Where the HUD and the menus are on a picture wider than 16:9 (`larp-wide`): 0 in its 16:9 middle, 1 at its edges.
    HudPlacement,
    /// Live override of the launcher rain fix. Default follows LARP_RAIN_FIX.
    RainFix,
    /// When the performance advisor shows alerts or its limiter bar
    /// (`larp_gpu::overlay::advisor::Mode`): 0 off, 1 auto (problems only,
    /// default), 2 always.
    PerfAlerts,
    /// How the F10 menu looks: Tequila's glass, or the game's own dark menu.
    F10Style,
    /// Of the light and reflection estimates (`larp_gpu::estimate`).
    Estimate(EstimateOption),
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default. Title fields and profile-dependent options have no
    /// single fixed value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => None,
            Target::FsrVersion => Some("auto"),
            Target::Sharpening => Some("0.2"),
            Target::RayReconstruction => Some("off"),
            Target::BeerRr => Some("off"),
            Target::NeuralRendering => Some("off"),
            Target::NeuralRenderingScale => Some("70%"),
            Target::NrLevel(of) => Some(of.usual()),
            Target::NrPreset => Some("0"),
            Target::NrStyle => Some("standard"),
            Target::Sharpener => Some("rcas"),
            Target::Reflex => Some("on"),
            Target::FrameWarp => Some("off"),
            Target::FrameWarpReach => Some("1.9"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("full"),
            Target::FullReflections => Some("off"),
            Target::FirstPerson => Some("off"),
            Target::FirstPersonFov | Target::ThirdPersonFov => Some("game"),
            Target::ScreenEffect(_) => Some("on"),
            Target::DisplayMode => Some("borderless"),
            Target::Hdr => Some("off"),
            Target::HdrPaperWhite => Some("150"),
            Target::HdrUiNits => Some("203"),
            Target::Reno4(field) => Some(reno4_default(field)),
            Target::RainFix => Some("launcher"),
            Target::HudPlacement => Some("centered"),
            Target::PerfAlerts => Some("auto"),
            Target::F10Style => Some("tequila"),
            Target::Estimate(of) => Some(of.usual()),
            Target::DrawScale | Target::CrowdDensity | Target::TrafficDensity | Target::ColorFilter | Target::PanelScale => Some("100%"),
            Target::PanelOpacity => Some("80%"),
            Target::PanelCorner => Some("top-left"),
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
            | Target::Sharpener
            | Target::RayReconstruction
            | Target::BeerRr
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
            | Target::DisplayMode
            | Target::Hdr
            | Target::HdrPaperWhite
            | Target::HdrUiNits
            | Target::Reno4(_)
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::ColorFilter
            | Target::PanelScale
            | Target::PanelOpacity
            | Target::PanelCorner
            | Target::HudPlacement
            | Target::RainFix
            | Target::PerfAlerts
            | Target::F10Style
            | Target::Estimate(_) => false,
        }
    }
}

/// One of the choices of the light and reflection estimates, and of the limits on the light in
/// smoke and fog ([`Target::Estimate`], `larp_gpu::estimate::Choice`): the light for a host where
/// rays find nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateOption {
    /// All of it: 0 leaves everything here out, whatever the others say; 1 as they say.
    All,
    /// The light estimate: 0 off, 1 on.
    Light,
    /// Its share of the light of walls and floors.
    LightIntensity,
    /// The title's probes make the light of what was seen (1), or the estimate goes over the picture (0).
    Probes,
    /// How much of the frame before stays in the light: 0 to 0.9.
    Steady,
    /// The most a lamp counts for, as a multiple of the room's mean light.
    Lamps,
    /// The reflection estimate: 0 off, 1 on.
    Reflections,
    /// Its share in reflections.
    ReflectionsIntensity,
    /// On what the title marks as indoors, and on all the rest.
    Indoors,
    Outdoors,
    /// The light around where the scene's depth is not to be had.
    Fill,
    Glass,
    /// How much of the sky stays in glass outdoors: 1 as the title has it.
    GlassSky,
    /// Rays that miss get what was last seen where they go.
    Misses,
    /// How much of the title's own colour is kept: 1 only darkens.
    OwnColour,
    /// The most light in smoke, dust and glass, and in fog, as a multiple of the light around.
    Smoke,
    Fog,
    /// Both limits go by the lesser of the room's light and what is seen there.
    DarkRooms,
    /// The sun's shadows in all their layers, to 160 metres (`apps/larp`): 0 off, 1 on.
    SunLayers,
}

impl EstimateOption {
    /// The text of what it is if nothing is chosen.
    pub const fn usual(self) -> &'static str {
        match self {
            EstimateOption::LightIntensity | EstimateOption::ReflectionsIntensity | EstimateOption::OwnColour => "1.0",
            EstimateOption::Steady => "50%",
            EstimateOption::GlassSky => "100%",
            EstimateOption::Lamps => "3x",
            EstimateOption::Smoke | EstimateOption::Fog => "5x",
            EstimateOption::Outdoors => "off",
            EstimateOption::All
            | EstimateOption::Light
            | EstimateOption::Probes
            | EstimateOption::Reflections
            | EstimateOption::Indoors
            | EstimateOption::Fill
            | EstimateOption::Glass
            | EstimateOption::Misses
            | EstimateOption::DarkRooms
            | EstimateOption::SunLayers => "on",
        }
    }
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
}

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

/// The size a `LARP_RESOLUTION`-style text names (case ignored, e.g.
/// `2560x1600`): one of the Resolution option's choices, or another one that
/// [`custom_size`] takes.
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
    /// At the next start, for the reason given. Only [`Setting::at_launch`]
    /// options are excluded from the file and menu.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code or measured, and
    /// the layer's own options.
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

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (TAA jitter guard).
// The launcher also includes this file and has no GPU runtime. Only the game
// installs this query, before the first settings block is applied.
static EXTERNAL_UPSCALER: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

pub fn set_external_upscaler_query(query: fn() -> bool) {
    let _ = EXTERNAL_UPSCALER.set(query);
}

/// The menu and file enumerate the original choices, including the title's
/// numeric defaults. The manager indexes the selected choice on each apply
/// and F10 update, so only that lookup resolves the jitter guard.
#[derive(Debug, Clone, Copy)]
pub enum TitleChoices {
    Fixed(&'static [Choice]),
    Taa,
}

impl TitleChoices {
    fn all(self) -> &'static [Choice] {
        const TAA: &[Choice] = &[c("0", 0.0), c("1", 1.0), c("2", 2.0)];
        match self {
            Self::Fixed(choices) => choices,
            Self::Taa => TAA,
        }
    }
}

impl std::ops::Deref for TitleChoices {
    type Target = [Choice];

    fn deref(&self) -> &[Choice] {
        self.all()
    }
}

impl IntoIterator for TitleChoices {
    type Item = &'static Choice;
    type IntoIter = std::slice::Iter<'static, Choice>;

    fn into_iter(self) -> Self::IntoIter {
        self.all().iter()
    }
}

impl std::ops::Index<usize> for TitleChoices {
    type Output = Choice;

    fn index(&self, index: usize) -> &Choice {
        const JITTER: Choice = c("0", 1.0);
        if matches!(self, Self::Taa) && index == 0 && EXTERNAL_UPSCALER.get().is_some_and(|active| active()) {
            return &JITTER;
        }
        &self.all()[index]
    }
}

pub trait SettingTarget {
    type Choices: Copy + std::fmt::Debug;
}

impl SettingTarget for Target {
    type Choices = TitleChoices;
}

impl SettingTarget for PresentationTarget {
    type Choices = &'static [Choice];
}

/// One option: of the file and the menu, or given at the launch alone
/// ([`Setting::at_launch`]).
#[derive(Debug, Clone, Copy)]
pub struct Setting<T: SettingTarget = Target> {
    /// The file's key (ours, not the title's); the option's name in the log.
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: T,
    pub choices: T::Choices,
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
    /// The choice another word for it means: `hdr` takes `hdr10` for `on`,
    /// and the usual words of a switch. Any other value as it is.
    pub fn choice_word<'a>(&self, value: &'a str) -> &'a str {
        if self.target == Target::NrStyle {
            let v = value.trim();
            return if v.eq_ignore_ascii_case("style 3") { "3" } else { v };
        }
        // The first ports of the estimates had each one's switch and share in one (`light_estimate = 0.8`).
        if matches!(self.target, Target::Estimate(EstimateOption::Light | EstimateOption::Reflections))
            && let Ok(share) = value.trim().parse::<f64>()
        {
            return if share > 0.0 { "on" } else { "off" };
        }
        // The file keeps the numbers of `DLSSNR.Hint.Render.Preset`; the names the menus show are taken too.
        if self.target == Target::NrPreset {
            return nr_preset_number(value);
        }
        if self.target != Target::Hdr {
            return value;
        }
        match value.trim() {
            v if ["hdr10", "true", "yes"].iter().any(|w| v.eq_ignore_ascii_case(w)) => "on",
            v if ["false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)) => "off",
            v => v,
        }
    }

    /// The launcher calls the profile-dependent upscaler default Auto.
    pub fn is_default_value(&self, value: &str) -> bool {
        value.eq_ignore_ascii_case("default")
            || (self.target == Target::UpscalerScale && value.eq_ignore_ascii_case("auto"))
    }

    /// Omitted from F10 and its generated settings.ini template. The launcher can opt in.
    /// None is now: Reflex 2 Frame Warp is listed in F10 with its reach.
    pub const fn ini_only(&self) -> bool {
        false
    }

    /// Whether only Classic has the option: Native answers the rays nothing looks for in its own way
    /// (`native/crates/tequila-pc/src/render/estimate.rs`), with options of its own.
    pub const fn classic_only(&self) -> bool {
        matches!(self.target, Target::Estimate(_))
    }

    /// Whether the option is given at the launch alone, by its environment
    /// variable: the output size, which the launcher passes through
    /// `LARP_RESOLUTION` instead of writing into `settings.ini`.
    pub const fn at_launch(&self) -> bool {
        matches!(self.target, Target::OutputSize { .. })
    }
}

/// An option given at the launch alone has a variable to be given by.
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

/// Session controls are installed by the renderer before settings load.
/// A missing backend leaves its rows hidden and saved effects launch-only.
/// Values are read back on entry so cancel can restore off-grid launch values.
#[derive(Clone, Copy)]
pub struct LiveControl {
    pub read: fn() -> f32,
    /// None restores the renderer's launch value. Some restores exact preview values.
    pub write: fn(Option<f64>),
}

#[derive(Default)]
pub struct LivePicture {
    pub rr_scale: Option<fn(Option<f64>)>,
    pub rr_preset: Option<fn(Option<u32>)>,
    pub exposure: Option<LiveControl>,
    pub brightness: Option<LiveControl>,
    pub peak: Option<LiveControl>,
    /// Read -1 for bypass and the mapper index otherwise.
    pub mapper: Option<LiveControl>,
    /// Install only if both mask sites are switchable at runtime.
    pub vignette: Option<LiveControl>,
    pub dof: Option<LiveControl>,
}

// Coordinator: add LARP_DLSS_RR_SCALE and LARP_DLSS_RR_PRESET to pipeline/manifest.rs RUNTIME_ONLY.
// Coordinator: register available DLSS, tonemap and DOF callbacks with LIVE_PICTURE.set(...) before settings::load.
pub static LIVE_PICTURE: std::sync::OnceLock<LivePicture> = std::sync::OnceLock::new();

// Adapted from larp-more-better v0.6.3, GPL-3.0-or-later.
/// Independent presentation controls. These do not write title fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationTarget {
    /// `dlss::ask_rr_scale` (default follows upscaler_mode).
    RrScale,
    /// `dlss::ask_rr_preset` (default follows the launch preset).
    RrPreset,
    /// `dlss::ask_exposure` (default 0 EV).
    Exposure,
}

pub const PRESENTATION_SETTINGS: &[Setting<PresentationTarget>] = &[
    Setting {
        key: "rr_mode",
        page: Page::Picture,
        label: "Ray Reconstruction mode",
        about: "Render scale while DLSS Ray Reconstruction is active. Default follows Upscaler mode.",
        target: PresentationTarget::RrScale,
        choices: &[
            c("native", 1.0),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_DLSS_RR_SCALE"),
    },
    Setting {
        key: "rr_preset",
        page: Page::Picture,
        label: "Ray Reconstruction preset",
        about: "Choose D, E or F. Auto uses D to avoid road and tail-light ghosting.",
        target: PresentationTarget::RrPreset,
        choices: &[c("auto", 0.0), c("d", 4.0), c("e", 5.0), c("f", 6.0)],
        when: When::Now,
        env: Some("LARP_DLSS_RR_PRESET"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Adjust scene brightness in SDR or HDR10. Zero leaves the picture unchanged.",
        target: PresentationTarget::Exposure,
        choices: &[
            c("-2.0", -2.0), c("-1.5", -1.5), c("-1.0", -1.0), c("-0.75", -0.75),
            c("-0.5", -0.5), c("-0.25", -0.25), c("0.0", 0.0), c("+0.25", 0.25),
            c("+0.5", 0.5), c("+0.75", 0.75), c("+1.0", 1.0), c("+1.5", 1.5), c("+2.0", 2.0),
        ],
        when: When::Now,
        // The renderer supplies the effective launch value and permits preview.
        env: None,
    },
];

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// How many times the light around smoke and the air may get ([`EstimateOption::Smoke`]).
const LIGHT_LIMIT: &[Choice] = &[c("off", 0.0), c("1x", 1.0), c("1.5x", 1.5), c("2x", 2.0), c("3x", 3.0), c("5x", 5.0), c("8x", 8.0)];
/// Ray Reconstruction that is never paused for low memory (`LARP_RR_FORCE=1`).
pub const RR_FORCE: &str = "force on";
/// Neural Rendering (DLSS 5) that skips VRAM, guardrail and backoff pauses (`LARP_NR_FORCE=1`).
pub const NR_FORCE: &str = "force on";
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];

/// Near and mid-distance texture fields follow draw distance. Distant and
/// lower material tiers retain the title's streaming budget. Scale from the
/// captured title value to avoid compounding live changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureDistance {
    min: f64,
    max: f64,
}

impl TextureDistance {
    pub fn scaled(self, base: f64, scale: f64) -> f64 {
        if base > 0.0 {
            (base * scale).clamp(self.min, self.max)
        } else {
            base
        }
    }
}

// Coordinator: add texture_distance(key).is_some() to HLE is_draw_scale_controlled and use d.scaled(base, s) in apply_draw_scale.
pub fn texture_distance(key: &str) -> Option<TextureDistance> {
    match key {
        "tex_lod_scale_global" | "tex_lod_scale_buildings" | "tex_lod_scale_objects"
        | "tex_lod_scale_hd" | "tex_lod_scale_orphan_hd" => Some(TextureDistance { min: 0.25, max: 4.0 }),
        "tex_lod_scale_mat_high" => Some(TextureDistance { min: 0.0625, max: 1.0 }),
        _ => None,
    }
}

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
const PANEL_OPACITIES: &[Choice] = &[
    c("30%", 0.30),
    c("50%", 0.50),
    c("65%", 0.65),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.0),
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

/// `perf_alerts`, in the order the launcher and F10 offer them.
const PERF_ALERTS: &[Choice] = &[c("auto", 1.0), c("always", 2.0), c("off", 0.0)];
/// `f10_style`: how the F10 menu looks.
const F10_STYLES: &[Choice] = &[c("tequila", 0.0), c("game", 1.0)];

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

const fn reno4_choices(rows: &'static [Choice]) -> TitleChoices { TitleChoices::Fixed(rows) }
include!("reno4_rows.rs");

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
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices: TitleChoices::Fixed(choices), when, env: None }
}

/// Every option: those of the file and the menu in their order there, and
/// the one given at the launch alone. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and, of the
/// HDR fields, whether HDR is on (the layer's `hdr` decides), the defaults
/// the title's own menu starts from, and the filmic switch (no effect on
/// the picture was measured).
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
        choices: TitleChoices::Fixed(&[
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
        ]),
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "display_mode",
        page: Page::Picture,
        label: "Window mode",
        about: "Borderless: fills the whole monitor with Direct Flip and instant Alt+Tab (default). Windowed: standard movable window with a frame. Alt+Enter toggles while playing.",
        target: Target::DisplayMode,
        choices: TitleChoices::Fixed(&[c("borderless", 1.0), c("windowed", 0.0)]),
        when: When::Now,
        env: Some("LARP_DISPLAY_MODE"),
    },
    Setting {
        key: "hdr",
        page: Page::Picture,
        label: "HDR",
        about: "HDR10: the game's own picture. RenoDX HDR: softer highlights that keep their colour, deeper shadows. Needs HDR on in Windows, else SDR.",
        target: Target::Hdr,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("on", 1.0), c("renodx", 2.0)]),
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
        choices: TitleChoices::Fixed(HDR_PEAKS),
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
        choices: TitleChoices::Fixed(HDR_LEVELS),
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
        choices: TitleChoices::Fixed(HDR_LEVELS),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_paper_white",
        page: Page::Picture,
        label: "HDR paper white",
        about: "White level for HDR overlays and the standard HDR10 HUD in nits. RenoDX has its own UI brightness setting.",
        target: Target::HdrPaperWhite,
        choices: TitleChoices::Fixed(HDR_PAPER_WHITES),
        when: When::Now,
        env: Some("LARP_HDR_PAPER_WHITE"),
    },
    Setting {
        key: "hdr_ui_nits",
        page: Page::Picture,
        label: "RenoDX UI brightness",
        about: "Brightness of the game HUD and menus in RenoDX HDR, in nits. The default is 203. Scene brightness stays unchanged.",
        target: Target::HdrUiNits,
        choices: TitleChoices::Fixed(HDR_UI_NITS),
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
        // every apply. Above 60 the title still asks for a 60 Hz device
        // clock; the layer's frame clock runs at the cap instead (larp-gpu
        // frame.rs effective_interval_us), as for 25 and 40.
        target: field(0x660, Kind::U32),
        choices: TitleChoices::Fixed(&[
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
        ]),
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "Game Default (TAAU) uses the game's upscaler. At 1920x1080 it renders at 1280x720. Select DLSS, FSR or XeSS to change the render scale.",
        target: Target::Upscaler,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0)]),
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Series S defaults to Quality (1280x720 at 1920x1080), Series X to Quality. Native DLAA on Series S is experimental up to 2560x1440.",
        target: Target::UpscalerScale,
        choices: TitleChoices::Fixed(&[
            c("native", 1.0),
            c("ultra quality", 0.77),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ]),
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "fsr_version",
        page: Page::Picture,
        label: "FSR version",
        about: "The version FSR upscales with. Auto: AMD's library picks, FSR 4 where the card has it. 3.1: FSR 3.1, or auto where the library does not have it. Frame generation is not changed by it.",
        target: Target::FsrVersion,
        choices: TitleChoices::Fixed(&[c("auto", 0.0), c("3.1", 3.1)]),
        when: When::Reset,
        env: Some("LARP_FSR_VERSION"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening strength for the upscaled picture (off to 1.0): runs AMD RCAS or CAS under DLSS, FSR's own RCAS under FSR, none with the title's own upscaler.",
        target: Target::Sharpening,
        choices: TitleChoices::Fixed(&[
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
        ]),
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    Setting {
        key: "upscaler_sharpener",
        page: Page::Picture,
        label: "DLSS sharpener",
        about: "Sharpening filter used with DLSS: AMD RCAS (anti-ringing + denoise, default) or AMD CAS (contrast-adaptive micro-contrast). Switches live.",
        target: Target::Sharpener,
        choices: TitleChoices::Fixed(&[c("rcas", 0.0), c("cas", 1.0)]),
        when: When::Now,
        env: Some("LARP_SHARPENER"),
    },
    Setting {
        key: "ray_reconstruction",
        page: Page::Picture,
        label: "Ray Reconstruction",
        about: "DLSS cleans up ray tracing. Force on: not paused at low VRAM, also for Max RT (next start). Can overfill VRAM and stutter.",
        target: Target::RayReconstruction,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("on", 1.0), c(RR_FORCE, 2.0)]),
        when: When::Now,
        env: Some("LARP_RR"),
    },
    Setting {
        key: "beer_rr",
        page: Page::Picture,
        label: "Max Ray Tracing",
        about: "Beer RR reflections: sharper on water, wet roads, glass and cars. Needs an RTX card, DLSS and Ray Reconstruction.",
        target: Target::BeerRr,
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_RR_RAW_TITLE"),
    },
    Setting {
        key: "neural_rendering",
        page: Page::Picture,
        label: "Neural Rendering (DLSS 5)",
        about: "Off by default. Native Windows + upscaler. Force on: skips VRAM/guardrail/backoff pauses (can overfill VRAM). Get Runtimes in System.",
        target: Target::NeuralRendering,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("on", 1.0), c(NR_FORCE, 2.0)]),
        when: When::Now,
        env: Some("LARP_NEURAL_RENDERING"),
    },
    Setting {
        key: "neural_rendering_scale",
        page: Page::Picture,
        label: "Neural Rendering resolution",
        about: "Default 70% (Quality) looks close to 100% for just over half its GPU cost. For more speed: 60% (Balanced) or 50% (Performance).",
        target: Target::NeuralRenderingScale,
        choices: TitleChoices::Fixed(NR_SCALES),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one, two or three to each (2x to 4x; FSR is 2x; XeSS is 2x on NVIDIA/AMD and up to 4x on Intel Arc). Needs DLSS, FSR or XeSS upscaling.",
        target: Target::FrameGeneration,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0)]),
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation (Streamline; RTX 40/50 or MFG-Unlocker), AMD FSR (2x on any card), or Intel XeSS (2x on NVIDIA/AMD, 2x-4x on Intel Arc; libxess_fg.dll + libxell.dll in xess\\ beside vodka.exe; takes effect on restart).",
        target: Target::FrameGenerator,
        choices: TitleChoices::Fixed(&[c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0)]),
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("on", 1.0), c("boost", 2.0)]),
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "frame_warp",
        page: Page::Picture,
        label: "Reflex 2 Frame Warp",
        about: "Experimental. Warps the 3D view to your aim. RTX, nvngx_latewarp.dll and an upscaler. Alone or with DLSS FG, not FSR/XeSS FG. Off by default.",
        target: Target::FrameWarp,
        choices: TitleChoices::Fixed(&[c("off", 0.0), c("on", 1.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_warp_reach",
        page: Page::Picture,
        label: "Frame Warp reach",
        about: "Degrees Frame Warp may turn a frame (less in 3rd person, vehicles, low FPS). Above 1.9 leaves NGX's cleanest kernel: more edge smear.",
        target: Target::FrameWarpReach,
        choices: TitleChoices::Fixed(&[c("1.0", 1.0), c("1.5", 1.5), c("1.9", 1.9), c("2.5", 2.5), c("3.0", 3.0), c("4.0", 4.0)]),
        when: When::Now,
        env: Some("LARP_FRAME_WARP_MAX_DEG"),
    },
    Setting {
        key: "nr_intensity",
        page: Page::Picture,
        label: "NR Intensity",
        about: "How strongly DLSS 5 changes the picture. 100% is its full effect, 0% leaves the picture as it was.",
        target: Target::NrLevel(NrLevel::Intensity),
        choices: TitleChoices::Fixed(NR_LEVELS),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_structure",
        page: Page::Picture,
        label: "NR Local Structure",
        about: "How much DLSS 5 works on fine detail such as textures, edges and hair. Lower is softer. Skin has its own row.",
        target: Target::NrLevel(NrLevel::Structure),
        choices: TitleChoices::Fixed(NR_LEVELS),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_tone",
        page: Page::Picture,
        label: "NR Local Tone",
        about: "How much DLSS 5 lightens and darkens parts of the picture. 0% leaves that to the game's own lighting.",
        target: Target::NrLevel(NrLevel::Tone),
        choices: TitleChoices::Fixed(NR_LEVELS),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_skin",
        page: Page::Picture,
        label: "NR Skin Structure",
        about: "The same as NR Local Structure, for skin alone. Auto leaves it to NVIDIA's model.",
        target: Target::NrLevel(NrLevel::Skin),
        choices: TitleChoices::Fixed(NR_SKIN),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_preset",
        page: Page::Picture,
        label: "NR Preset",
        about: "DLSS 5 model: Auto (the DLL's choice), A (first model), B (newer, faster) or 3. A missing preset falls back to the DLL default. Reloads the model.",
        target: Target::NrPreset,
        choices: TitleChoices::Fixed(&[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "nr_style",
        page: Page::Picture,
        label: "NR Style",
        about: "DLSS 5 look: Standard (0), Natural (1), Cinematic (2) or Style 3 (3). Applies live.",
        target: Target::NrStyle,
        choices: TitleChoices::Fixed(&[c("standard", 0.0), c("natural", 1.0), c("cinematic", 2.0), c("3", 3.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the panel, F9).",
        target: Target::TextureDetail,
        choices: TitleChoices::Fixed(&[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)]),
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    Setting {
        key: "full_reflections",
        page: Page::Picture,
        label: "Full-detail reflections",
        about: "Traces ray-traced reflections at full detail at every quality level, as the title's Ultra does. Costs GPU time.",
        target: Target::FullReflections,
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's quality table is changed at the start"),
        env: Some("LARP_FULL_REFLECTIONS"),
    },
    Setting {
        key: "depth_of_field",
        page: Page::Picture,
        label: "Depth of field",
        about: "Experimental. Off: no depth-of-field blur, everything stays in focus.",
        target: Target::ScreenEffect(ScreenEffect::DepthOfField),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's shaders are translated with it once, at start"),
        env: Some("LARP_DEPTH_OF_FIELD"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "Switches to the character's view on foot and while driving. F7 also toggles it. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    Setting {
        key: "first_person_fov",
        page: Page::Picture,
        label: "First-person FOV",
        about: "Base horizontal field of view at 16:9. Zoom still works.",
        target: Target::FirstPersonFov,
        choices: TitleChoices::Fixed(numbers![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ]),
        when: When::Now,
        env: None,
    },    Setting {
        key: "third_person_fov",
        page: Page::Picture,
        label: "Third-person FOV",
        about: "Horizontal view at 16:9, on foot and in vehicles. 84 is about the game's own. Zoom still works.",
        target: Target::ThirdPersonFov,
        choices: TitleChoices::Fixed(numbers![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vignette",
        page: Page::Picture,
        label: "Vignette",
        about: "Experimental. Off: the corners of the picture are not darkened (the final pass runs a little slower).",
        target: Target::ScreenEffect(ScreenEffect::Vignette),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's shaders are translated with it once, at start"),
        env: Some("LARP_VIGNETTE"),
    },
    Setting {
        key: "aim_vignette",
        page: Page::Picture,
        label: "Aim and speed vignette",
        about: "Experimental, game build 1.0.2.1 only. Off: no dark vignette when aiming or moving fast; the exposure then stays as it is too.",
        target: Target::ScreenEffect(ScreenEffect::AimVignette),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_AIM_VIGNETTE"),
    },
    Setting {
        key: "dark_edges",
        page: Page::Picture,
        label: "Dark screen edges",
        about: "Experimental, partial: if square blocks show, turn it back on. Off: the top, bottom and sides are not darkened.",
        target: Target::ScreenEffect(ScreenEffect::DarkEdges),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's shaders are translated with it once, at start"),
        env: Some("LARP_DARK_EDGES"),
    },
    Setting {
        key: "heat_haze",
        page: Page::Picture,
        label: "Heat haze",
        about: "Experimental. Off: skips heat shimmer distortion while keeping sky and atmosphere intact.",
        target: Target::ScreenEffect(ScreenEffect::HeatHaze),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("the title's shaders are translated with it once, at start"),
        env: Some("LARP_HEAT_HAZE"),
    },
    Setting {
        key: "yellow_filter",
        page: Page::Picture,
        label: "Yellow filter",
        about: "How much of the game's warm yellow-green tint stays. 100% is the game's own look, 0% has none. (1.0.2.1)",
        target: Target::ColorFilter,
        choices: TitleChoices::Fixed(PERCENT),
        when: When::Now,
        env: Some("LARP_YELLOW_FILTER"),
    },
    Setting {
        key: "draw_scale",
        page: Page::Picture,
        label: "Draw distance scale",
        about: "Scales object, grass and nearby texture detail distances. Default 100%. Higher values increase CPU and VRAM use.",
        target: Target::DrawScale,
        choices: TitleChoices::Fixed(DRAW_SCALE),
        when: When::Now,
        env: Some("LARP_DRAW_SCALE"),
    },
    Setting {
        key: "crowd_density",
        page: Page::Picture,
        label: "Crowd density",
        about: "Scales ambient pedestrian and scenario spawn density live (0% to 150%) to cut CPU AI and draw load (1.0.2.1).",
        target: Target::CrowdDensity,
        choices: TitleChoices::Fixed(DENSITY_SCALE),
        when: When::Now,
        env: Some("LARP_CROWD_DENSITY"),
    },
    Setting {
        key: "traffic_density",
        page: Page::Picture,
        label: "Traffic density",
        about: "Scales road and parked vehicle spawn density live (0% to 150%) to cut CPU simulation and draw load (1.0.2.1).",
        target: Target::TrafficDensity,
        choices: TitleChoices::Fixed(DENSITY_SCALE),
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
        choices: TitleChoices::Fixed(&[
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
        ]),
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
        choices: TitleChoices::Taa,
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
        choices: TitleChoices::Fixed(SWITCH),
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
        choices: TitleChoices::Fixed(&[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: TitleChoices::Fixed(&[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)]),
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
        choices: TitleChoices::Fixed(&[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ]),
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
        choices: TitleChoices::Fixed(&[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)]),
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "rain_fix",
        page: Page::Picture,
        label: "Rain Fix override (F10)",
        about: "Default follows the launcher. On or Off overrides it immediately. Missions and cutscenes keep their own rain.",
        target: Target::RainFix,
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hud_placement",
        page: Page::Picture,
        label: "HUD placement",
        about: "On a picture wider than 16:9: the HUD and the menus in its 16:9 middle or at the screen's edges.",
        target: Target::HudPlacement,
        choices: TitleChoices::Fixed(&[c("centered", 0.0), c("screen edges", 1.0)]),
        when: When::Start("the interface is laid out for one place, before the game begins"),
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "panel_scale",
        page: Page::Picture,
        label: "Performance overlay size",
        about: "Resize the F9 performance overlay and its text. Large sizes shrink to fit the screen.",
        target: Target::PanelScale,
        choices: TitleChoices::Fixed(PANEL_SCALES),
        when: When::Now,
        env: Some("LARP_PANEL_SCALE"),
    },
    Setting {
        key: "panel_opacity",
        page: Page::Picture,
        label: "Performance overlay opacity",
        about: "How solid the F9 overlay's background is. Lower lets more of the game show through.",
        target: Target::PanelOpacity,
        choices: TitleChoices::Fixed(PANEL_OPACITIES),
        when: When::Now,
        env: Some("LARP_PANEL_OPACITY"),
    },
    Setting {
        key: "panel_corner",
        page: Page::Picture,
        label: "Performance overlay position",
        about: "The corner of the screen that the F9 performance overlay sits in.",
        target: Target::PanelCorner,
        choices: TitleChoices::Fixed(PANEL_CORNERS),
        when: When::Now,
        env: Some("LARP_PANEL_CORNER"),
    },
    Setting {
        key: "perf_alerts",
        page: Page::Picture,
        label: "Perf Alerts",
        about: "Auto warns only when VRAM, memory or shader compiling hurts FPS (F11 hides it). Always shows what limits FPS at the top. Off: none.",
        target: Target::PerfAlerts,
        choices: TitleChoices::Fixed(PERF_ALERTS),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "f10_style",
        page: Page::Picture,
        label: "F10 menu style",
        about: "Tequila: translucent Liquid Glass menu (default). Game: dark monochrome style matching the game's own pause and settings menu. Applies at once.",
        target: Target::F10Style,
        choices: TitleChoices::Fixed(F10_STYLES),
        when: When::Now,
        env: Some("LARP_F10_STYLE"),
    },
    // The light for a host where rays find nothing (`larp_gpu::estimate`; Darner's, GPL-3.0-or-later).
    Setting {
        key: "advanced_lighting",
        page: Page::Picture,
        label: "Advanced lighting (all)",
        about: "Off turns everything on this page off at once, at no cost to the card; the choices below are kept. Default: on.",
        target: Target::Estimate(EstimateOption::All),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_estimate",
        page: Page::Picture,
        label: "Light estimate",
        about: "Lights the shade and the rooms that are black on this card. Off: as the title leaves them. Default: on.",
        target: Target::Estimate(EstimateOption::Light),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_estimate_intensity",
        page: Page::Picture,
        label: "Light: strength",
        about: "How much of the estimated light walls and floors get. Less is darker; over 1.0 is brighter than what was worked out. Default: 1.0.",
        target: Target::Estimate(EstimateOption::LightIntensity),
        choices: TitleChoices::Fixed(&[c("0.25", 0.25), c("0.5", 0.5), c("0.6", 0.6), c("0.7", 0.7), c("0.8", 0.8), c("0.9", 0.9), c("1.0", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2.0", 2.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_estimate_probes",
        page: Page::Picture,
        label: "Light: the title's probes",
        about: "The title's own probes spread the light: more natural, with no stains. Off: it is painted over the picture. Default: on.",
        target: Target::Estimate(EstimateOption::Probes),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_estimate_stability",
        page: Page::Picture,
        label: "Light: steadiness",
        about: "How much of the light of the frame before stays. More flickers less; less follows changes sooner. Default: 50%.",
        target: Target::Estimate(EstimateOption::Steady),
        choices: TitleChoices::Fixed(&[c("0%", 0.0), c("25%", 0.25), c("50%", 0.5), c("75%", 0.75), c("90%", 0.9)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_estimate_lamps",
        page: Page::Picture,
        label: "Light: lamp limit",
        about: "The most a lamp on the screen lights what is around it. Lower it if the light pulses near lamps. Default: 3x.",
        target: Target::Estimate(EstimateOption::Lamps),
        choices: TitleChoices::Fixed(&[c("1x", 1.0), c("2x", 2.0), c("3x", 3.0), c("5x", 5.0), c("10x", 10.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate",
        page: Page::Picture,
        label: "Reflection estimate",
        about: "Floors and tables mirror what is around in the place of a white sky. The choices below count while this is on. Default: on.",
        target: Target::Estimate(EstimateOption::Reflections),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_intensity",
        page: Page::Picture,
        label: "Reflections: strength",
        about: "How much of a reflection is estimated. Less keeps more of the title's own. Default: 1.0.",
        target: Target::Estimate(EstimateOption::ReflectionsIntensity),
        choices: TitleChoices::Fixed(&[c("0.25", 0.25), c("0.5", 0.5), c("0.6", 0.6), c("0.7", 0.7), c("0.8", 0.8), c("0.9", 0.9), c("1.0", 1.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_indoors",
        page: Page::Picture,
        label: "Reflections: indoors",
        about: "Where the title itself says it is indoors: shops, houses, motels. Default: on.",
        target: Target::Estimate(EstimateOption::Indoors),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_outdoors",
        page: Page::Picture,
        label: "Reflections: outdoors",
        about: "In the street too. Off: streets, cars and water keep the sky they mirror. Default: off.",
        target: Target::Estimate(EstimateOption::Outdoors),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_fill",
        page: Page::Picture,
        label: "Reflections: fill",
        about: "The light around, where the title does not say which way a reflection goes. Off: left as they are. Default: on.",
        target: Target::Estimate(EstimateOption::Fill),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_glass",
        page: Page::Picture,
        label: "Reflections: glass",
        about: "Glass and what else is seen through, too. Off: those reflections are left as they are. Default: on.",
        target: Target::Estimate(EstimateOption::Glass),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_glass_sky",
        page: Page::Picture,
        label: "Reflections: sky, street glass",
        about: "How much of the sky glass outdoors mirrors, as car windows do. Less leaves it darker and clearer. Default: 100%.",
        target: Target::Estimate(EstimateOption::GlassSky),
        choices: TitleChoices::Fixed(&[c("0%", 0.0), c("15%", 0.15), c("25%", 0.25), c("35%", 0.35), c("50%", 0.5), c("75%", 0.75), c("100%", 1.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_misses",
        page: Page::Picture,
        label: "Reflections: rays that miss",
        about: "A ray that leaves the screen gets what was last seen that way. Off: the light around alone. Default: on.",
        target: Target::Estimate(EstimateOption::Misses),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "reflection_estimate_sky",
        page: Page::Picture,
        label: "Reflections: own colour",
        about: "How much of the title's colour is kept. 1.0 only darkens what is too bright; less takes the estimate's colours. Default: 1.0.",
        target: Target::Estimate(EstimateOption::OwnColour),
        choices: TitleChoices::Fixed(&[c("0.0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1.0", 1.0)]),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_limit_smoke",
        page: Page::Picture,
        label: "Smoke and dust: light limit",
        about: "Smoke of shots and explosions, and steam, get no brighter than this many times the light around. Off: no limit. Default: 5x.",
        target: Target::Estimate(EstimateOption::Smoke),
        choices: TitleChoices::Fixed(LIGHT_LIMIT),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_limit_fog",
        page: Page::Picture,
        label: "Fog: light limit",
        about: "The air and fog get no brighter than this many times the light around. Off: no limit, a pale veil indoors. Default: 5x.",
        target: Target::Estimate(EstimateOption::Fog),
        choices: TitleChoices::Fixed(LIGHT_LIMIT),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "light_limit_dark_rooms",
        page: Page::Picture,
        label: "Limits: dark places",
        about: "Both limits go by the darker of the place and the wall behind it: no milky veil in the dark. Default: on.",
        target: Target::Estimate(EstimateOption::DarkRooms),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sun_shadow_layers",
        page: Page::Picture,
        label: "Far sun shadows",
        about: "Shadows of buildings and trees reach 160 metres, not 40. Costs the card a little more. Default: on.",
        target: Target::Estimate(EstimateOption::SunLayers),
        choices: TitleChoices::Fixed(SWITCH),
        when: When::Start("read once, when the title starts"),
        env: None,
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
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_rate_cap_offers_the_rates_the_launcher_does() {
        let def = SETTINGS.iter().find(|s| s.key == "frame_rate").unwrap();
        let rates: Vec<f64> = def.choices.iter().map(|c| c.value).collect();
        assert_eq!(rates, [20.0, 25.0, 30.0, 40.0, 60.0, 80.0, 100.0, 120.0, 144.0, 240.0]);
        for c in def.choices {
            assert_eq!(c.text.parse::<f64>().unwrap(), c.value);
        }
    }

    #[test]
    fn taa_zero_follows_the_live_upscaler_without_changing_the_saved_pick() {
        use std::sync::atomic::{AtomicBool, Ordering};

        static ACTIVE: AtomicBool = AtomicBool::new(false);
        let taa = SETTINGS.iter().find(|s| s.key == "taa").unwrap();
        assert_eq!(taa.target, field(0x4cc, Kind::I32));
        assert_eq!(taa.choices[0].value, 0.0);
        set_external_upscaler_query(|| ACTIVE.load(Ordering::Relaxed));
        for active in [false, true, false] {
            ACTIVE.store(active, Ordering::Relaxed);
            assert_eq!(taa.choices[0].text, "0");
            assert_eq!(taa.choices.iter().map(|c| c.value).collect::<Vec<_>>(), [0.0, 1.0, 2.0]);
            assert_eq!(taa.choices[0].value, if active { 1.0 } else { 0.0 });
            assert_eq!(taa.choices[1].value, 1.0);
            assert_eq!(taa.choices[2].value, 2.0);
            assert_eq!(SWITCH[0].value, 0.0);
        }
    }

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
    fn a_size_of_the_players_own_is_taken_if_even_and_in_range() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        for (text, size) in [
            ("2558x1078", (2558, 1078)),
            (" 3000X1250 ", (3000, 1250)),
            ("640x360", (640, 360)),
            ("7680x4320", (7680, 4320)),
        ] {
            assert_eq!(output_choice(text), Some(size), "{text}");
        }
        assert!(def.choices.iter().all(|c| c.text != "2558x1078" && c.text != "3000x1250"));
        for text in [
            "2560x1441", "2559x1440", "9999x9999", "0x0", "638x360", "640x358", "7682x4320", "7680x4322", "", "x", "2558x", "x1078", "2558",
            "2558x1078x2", "+2558x1078", "-2558x1078", "2558 x 1078", "99999999999x1078",
        ] {
            assert_eq!(output_choice(text), None, "{text}");
        }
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
        assert_eq!(mode.target.layer_default(), None);
        assert!(mode.about.contains("Series S defaults to Quality"));
        assert!(mode.about.contains("Series X to Quality"));
        assert!(mode.is_default_value("Auto") && mode.is_default_value("default"));
        assert!(!mode.is_default_value("performance"));
        assert!(!SETTINGS.iter().find(|s| s.key == "perf_alerts").unwrap().is_default_value("auto"));
        for size in ["1920x1080", "2560x1440"] {
            assert!(mode.about.contains(size));
            assert!(output_choice(size).is_some());
        }
        assert!(mode.choices.iter().any(|c| c.text == "native" && c.value == 1.0));
        assert!(mode.choices.iter().any(|c| c.text == "quality" && c.value == 2.0 / 3.0));
        assert!(mode.choices.iter().any(|c| c.text == "performance" && c.value == 0.5));
    }

    #[test]
    fn presentation_settings_keep_rr_separate_from_sr_and_cover_two_stops() {
        let get = |key: &str| PRESENTATION_SETTINGS.iter().find(|s| s.key == key).unwrap();
        let mode = get("rr_mode");
        assert_eq!(mode.when, When::Reset);
        assert_eq!(mode.target, PresentationTarget::RrScale);
        assert!(mode.choices.contains(&c("balanced", 0.58)));
        let preset = get("rr_preset");
        assert_eq!(preset.when, When::Now);
        assert_eq!(preset.choices, &[c("auto", 0.0), c("d", 4.0), c("e", 5.0), c("f", 6.0)]);
        let ev = get("exposure");
        assert_eq!(ev.when, When::Now);
        assert_eq!(ev.choices.first().unwrap().value, -2.0);
        assert_eq!(ev.choices.last().unwrap().value, 2.0);
        assert!(ev.choices.contains(&c("0.0", 0.0)));
        assert_eq!(Target::DrawScale.layer_default(), Some("100%"));
        for s in PRESENTATION_SETTINGS {
            assert!(lines(s.about, 74) <= 2);
            assert!(SETTINGS.iter().all(|old| old.key != s.key && (s.env.is_none() || old.env != s.env)));
        }
    }

    #[test]
    fn neural_rendering_is_opt_in_and_its_resolution_has_a_default() {
        assert_eq!(Target::NeuralRendering.layer_default(), Some("off"));
        let nr = SETTINGS.iter().find(|s| s.key == "neural_rendering").unwrap();
        assert_eq!(nr.choices.all(), &[c("off", 0.0), c("on", 1.0), c(NR_FORCE, 2.0)]);
        assert_eq!(nr.env, Some("LARP_NEURAL_RENDERING"));
        let def = SETTINGS.iter().find(|s| s.key == "neural_rendering_scale").unwrap();
        assert_eq!(def.target, Target::NeuralRenderingScale);
        assert_eq!(def.target.layer_default(), Some("70%"));
        assert!(lines(def.about, 74) <= 2, "{}", def.about);
        let steps: Vec<_> = def.choices.all().iter().map(|c| (c.text.to_owned(), (c.value * 100.0).round() as u32)).collect();
        assert_eq!(steps, (5..=20).map(|n| (format!("{}%", n * 5), n * 5)).collect::<Vec<_>>());
    }

    #[test]
    fn the_levels_of_dlss_5_are_live_and_start_as_they_were() {
        for (key, usual) in [("nr_intensity", "100%"), ("nr_structure", "100%"), ("nr_tone", "0%"), ("nr_skin", "auto")] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.target, Target::NrLevel(_)) && s.when == When::Now && !s.target.in_block(), "{key}");
            assert_eq!(s.target.layer_default(), Some(usual), "{key}");
            assert!(s.choices.iter().any(|c| c.text == usual), "{key}");
            assert!(s.choices.iter().all(|c| (0.0..=1.0).contains(&c.value) || (key == "nr_skin" && c.text == "auto")), "{key}");
            assert!(lines(s.about, 74) <= 2, "{key}: {}", s.about);
        }
        let preset = SETTINGS.iter().find(|s| s.key == "nr_preset").unwrap();
        assert_eq!((preset.target, preset.target.layer_default(), preset.when), (Target::NrPreset, Some("0"), When::Now));
        assert_eq!(preset.choices.all(), &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]);
        assert!(lines(preset.about, 74) <= 2, "{}", preset.about);
        let style = SETTINGS.iter().find(|s| s.key == "nr_style").unwrap();
        assert_eq!((style.target, style.target.layer_default(), style.when), (Target::NrStyle, Some("standard"), When::Now));
        assert_eq!(style.choices.all(), &[c("standard", 0.0), c("natural", 1.0), c("cinematic", 2.0), c("3", 3.0)]);
        assert_eq!(style.choice_word("style 3"), "3");
        assert_eq!(["auto", " A ", "b", "3", "2", "c"].map(|word| preset.choice_word(word)), ["0", "1", "2", "3", "2", "c"]);
        assert_eq!(style.choice_word("a"), "a");
        assert!(lines(style.about, 74) <= 2, "{}", style.about);
    }

    #[test]
    fn rain_fix_is_a_live_override_with_an_editable_default() {
        let def = SETTINGS.iter().find(|s| s.key == "rain_fix").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::RainFix);
        assert_eq!(def.when, When::Now);
        assert_eq!(def.choices.all(), SWITCH);
        assert_eq!(def.env, None, "the launcher must not lock the F10 switch");
        assert_eq!(def.target.layer_default(), Some("launcher"));
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2);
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
    fn perf_alerts_is_a_live_settings_only_option_defaulting_to_auto() {
        let def = SETTINGS.iter().find(|s| s.key == "perf_alerts").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::PerfAlerts);
        assert_eq!(def.target.layer_default(), Some("auto"));
        assert_eq!(def.when, When::Now);
        assert_eq!(def.env, None, "settings.ini only: no launch variable, no cache key");
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{}", def.about);
        let texts: Vec<&str> = def.choices.iter().map(|c| c.text).collect();
        assert_eq!(texts, ["auto", "always", "off"]);
        let values: Vec<f64> = def.choices.iter().map(|c| c.value).collect();
        assert_eq!(values, [1.0, 2.0, 0.0]);
        // The copy the in-game alerts point at.
        assert_eq!(def.label, "Perf Alerts");
        assert!(def.about.contains("F11") && !def.about.contains('\u{2014}'));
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
    fn f10_style_is_live_and_tequilas_glass_unless_asked() {
        let def = SETTINGS.iter().find(|s| s.key == "f10_style").unwrap();
        assert_eq!(def.target, Target::F10Style);
        assert_eq!(def.target.layer_default(), Some("tequila"));
        assert_eq!((def.when, def.env), (When::Now, Some("LARP_F10_STYLE")));
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{}", def.about);
        let choices: Vec<_> = def.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, [("tequila", 0.0), ("game", 1.0)]);
    }

    #[test]
    fn hdr_picture_settings_are_live_and_fit_the_menu() {
        for (key, offset, first, last) in [
            ("hdr_peak_brightness", Some(0x484), 400.0, 4000.0),
            ("hdr_black_level", Some(0x488), 0.0, 100.0),
            ("hdr_brightness", Some(0x474), 0.0, 100.0),
            ("hdr_paper_white", None, 80.0, 500.0),
            ("hdr_ui_nits", None, 48.0, 500.0),
        ] {
            let def = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(def.page, Page::Picture, "{key}");
            assert_eq!(def.when, When::Now, "{key}");
            match offset {
                Some(at) => assert_eq!(def.target, field(at, Kind::U32), "{key}"),
                None if key == "hdr_ui_nits" => {
                    assert_eq!(def.target, Target::HdrUiNits);
                    assert!(!def.target.in_block());
                    assert_eq!(def.env, Some("LARP_HDR_UI_NITS"));
                }
                None => {
                    assert_eq!(def.target, Target::HdrPaperWhite);
                    assert!(!def.target.in_block());
                    assert_eq!(def.env, Some("LARP_HDR_PAPER_WHITE"));
                }
            }
            assert_eq!(def.choices.first().map(|c| c.value), Some(first), "{key}");
            assert_eq!(def.choices.last().map(|c| c.value), Some(last), "{key}");
            assert!(def.choices.windows(2).all(|w| w[0].value < w[1].value), "{key}");
            assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{key}: {}", def.about);
        }
        let hdr = SETTINGS.iter().position(|s| s.key == "hdr").unwrap();
        let keys: Vec<_> = SETTINGS[hdr + 1..hdr + 6].iter().map(|s| s.key).collect();
        assert_eq!(keys, ["hdr_peak_brightness", "hdr_black_level", "hdr_brightness", "hdr_paper_white", "hdr_ui_nits"]);
    }

    #[test]
    fn hdr_is_off_hdr10_or_renodx() {
        let def = SETTINGS.iter().find(|s| s.key == "hdr").unwrap();
        let choices: Vec<_> = def.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, [("off", 0.0), ("on", 1.0), ("renodx", 2.0)]);
        assert_eq!(def.target.layer_default(), Some("off"));
        assert_eq!(def.env, Some("LARP_HDR"));
        assert!(lines(def.about, 74) <= 2, "{}", def.about);
        for (word, choice) in [
            ("hdr10", "on"), (" HDR10 ", "on"), ("true", "on"), ("no", "off"), ("renodx", "renodx"), ("2", "2"), ("on", "on"),
        ] {
            assert_eq!(def.choice_word(word), choice, "{word}");
        }
        let other = SETTINGS.iter().find(|s| s.key == "reflex").unwrap();
        assert_eq!(other.choice_word("hdr10"), "hdr10");
    }

    #[test]
    fn frame_warp_is_a_live_f10_option_with_its_reach() {
        let warp = SETTINGS.iter().find(|s| s.key == "frame_warp").unwrap();
        assert_eq!(warp.page, Page::Picture);
        assert_eq!(warp.target.layer_default(), Some("off"));
        assert_eq!(warp.when, When::Now);
        assert!(!warp.target.in_block() && !warp.at_launch() && !warp.ini_only());
        // F10 draws the value at column 34 and two 74-column rows of help.
        assert!(warp.label.len() < 32 && lines(warp.about, 74) <= 2, "{}", warp.about);
        assert!(warp.about.starts_with("Experimental"));
        for needed in ["RTX", "nvngx_latewarp.dll", "upscaler", "DLSS FG", "not FSR/XeSS", "Off by default"] {
            assert!(warp.about.contains(needed), "{needed}");
        }
        let reach = SETTINGS.iter().find(|s| s.key == "frame_warp_reach").unwrap();
        assert_eq!(reach.page, Page::Picture);
        assert_eq!(reach.target, Target::FrameWarpReach);
        assert_eq!(reach.target.layer_default(), Some("1.9"));
        assert_eq!(reach.when, When::Now);
        assert_eq!(reach.env, Some("LARP_FRAME_WARP_MAX_DEG"));
        assert!(!reach.target.in_block() && !reach.at_launch() && !reach.ini_only());
        assert!(reach.label.len() < 32 && lines(reach.about, 74) <= 2, "{}", reach.about);
        let values: Vec<f64> = reach.choices.iter().map(|c| c.value).collect();
        assert_eq!(values, [1.0, 1.5, 1.9, 2.5, 3.0, 4.0]);
        for choice in reach.choices {
            assert_eq!(choice.text.parse::<f64>().unwrap(), choice.value);
        }
        assert!(SETTINGS.iter().all(|s| !s.ini_only()));
    }

    #[test]
    fn beer_rr_is_an_off_by_default_option_beside_ray_reconstruction() {
        let at = |key| SETTINGS.iter().position(|s| s.key == key).unwrap();
        assert_eq!(at("beer_rr"), at("ray_reconstruction") + 1);
        let s = &SETTINGS[at("beer_rr")];
        assert_eq!(s.page, Page::Picture);
        assert_eq!(s.target, Target::BeerRr);
        assert_eq!(s.target.layer_default(), Some("off"));
        assert_eq!(s.choices.all(), SWITCH);
        assert!(matches!(s.when, When::Start(_)));
        assert_eq!(s.env, Some("LARP_RR_RAW_TITLE"));
        assert!(!s.target.in_block() && !s.at_launch() && !s.ini_only());
        for needed in ["RTX", "DLSS", "Ray Reconstruction"] {
            assert!(s.about.contains(needed), "{needed}");
        }
        assert!(s.label.len() < 32 && lines(s.about, 74) <= 2, "{}", s.about);
    }

    #[test]
    fn tree_tessellation_takes_effect_at_the_next_start() {
        let s = SETTINGS.iter().find(|s| s.key == "tree_tessellation_enabled").unwrap();
        assert_eq!(s.when, When::Start("tessellation changes require a restart to avoid geometry corruption"));
        assert_eq!(s.page, Page::Untested);
        assert_eq!(s.choices.all(), SWITCH);
        assert_eq!(s.target, Target::Field { at: 0x5cc, kind: Kind::Bool });
        // The title's own value stays the default: no layer default, no launch-only switch.
        assert_eq!(s.target.layer_default(), None);
        assert!(!s.at_launch());
        assert!(s.about.contains("flicker") && s.about.contains("restart"));
        assert!(lines(s.about, 74) <= 2, "{}", s.about);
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
    fn texture_distance_follows_draw_scale_only_for_near_and_mid_fields() {
        let fields: Vec<_> = SETTINGS.iter().filter_map(|d| Some((d, texture_distance(d.key)?))).collect();
        assert_eq!(fields.len(), 6);
        for (def, range) in fields {
            assert_eq!(def.when, When::Now);
            assert!(matches!(def.target, Target::Field { kind: Kind::F32, .. }));
            let base = if def.key == "tex_lod_scale_mat_high" { 0.25 } else { 1.0 };
            assert_eq!(range.scaled(base, 1.5), base * 1.5);
            assert_eq!(range.scaled(base, 1.0), base);
            assert_eq!(range.scaled(0.0, 1.5), 0.0);
            assert_eq!(range.scaled(-1.0, 1.5), -1.0);
            assert_eq!(range.scaled(base, 0.01), def.choices.first().unwrap().value);
            assert_eq!(range.scaled(base, 10.0), def.choices.last().unwrap().value);
        }
        for suffix in ["mat_med", "mat_low", "lod", "slod1", "slod2", "slod3", "slod4"] {
            assert!(texture_distance(&format!("tex_lod_scale_{suffix}")).is_none());
        }
    }

    #[test]
    fn draw_scale_defaults_to_100_percent_and_fits_the_menu() {
        let def = SETTINGS.iter().find(|s| s.key == "draw_scale").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::DrawScale);
        assert_eq!(def.target.layer_default(), Some("100%"));
        assert_eq!(def.when, When::Now);
        assert_eq!(def.env, Some("LARP_DRAW_SCALE"));
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{}", def.about);
        assert!(def.choices.iter().any(|c| c.text == "100%" && c.value == 1.0));
        assert!(def.choices.iter().any(|c| c.text == "125%" && c.value == 1.25));
        assert!(def.choices.iter().any(|c| c.text == "150%" && c.value == 1.50));
    }

    /// Each is live but the shadows' layers, on when nothing is chosen but for reflections outdoors, says its default in its help, and fits
    /// the menu.
    #[test]
    fn the_estimates_are_on_when_nothing_is_chosen() {
        let ours: Vec<&Setting> = SETTINGS.iter().filter(|s| matches!(s.target, Target::Estimate(_))).collect();
        assert_eq!(ours.len(), 19);
        assert_eq!(ours[0].key, "advanced_lighting");
        for s in ours {
            let usual = s.target.layer_default().unwrap();
            assert!(s.choices.iter().any(|c| c.text == usual), "{}: {usual}", s.key);
            assert!(s.about.ends_with(&format!("Default: {usual}.")), "{}: {}", s.key, s.about);
            assert_eq!(usual == "off", s.key == "reflection_estimate_outdoors", "{}", s.key);
            assert_eq!(s.when == When::Now, s.key != "sun_shadow_layers", "{}", s.key);
            assert!(!s.target.in_block() && !s.at_launch() && !s.ini_only() && s.page == Page::Picture, "{}", s.key);
            assert!(s.label.chars().count() < 32 && lines(s.about, 74) <= 2, "{}: {}", s.key, s.about);
        }
        let find = |key| SETTINGS.iter().find(|s| s.key == key).unwrap();
        for (key, value, word) in [
            ("light_estimate", "1.0", "on"), ("light_estimate", "0.8", "on"), ("light_estimate", "0", "off"), ("light_estimate", "off", "off"),
            ("reflection_estimate", "1.0", "on"), ("reflection_estimate_sky", "1.0", "1.0"), ("light_limit_smoke", "5x", "5x"),
        ] {
            assert_eq!(find(key).choice_word(value), word, "{key} = {value}");
        }
    }

    #[test]
    fn full_reflections_is_an_off_by_default_option_beside_texture_detail() {
        let at = |key| SETTINGS.iter().position(|s| s.key == key).unwrap();
        assert_eq!(at("full_reflections"), at("texture_detail") + 1);
        let s = &SETTINGS[at("full_reflections")];
        assert_eq!((s.page, s.target), (Page::Picture, Target::FullReflections));
        assert_eq!(s.target.layer_default(), Some("off"));
        assert_eq!(s.choices.all(), SWITCH);
        assert!(matches!(s.when, When::Start(_)));
        assert_eq!(s.env, Some("LARP_FULL_REFLECTIONS"));
        assert!(!s.target.in_block() && !s.at_launch() && !s.ini_only());
        assert!(s.label.len() < 32 && lines(s.about, 74) <= 2, "{}", s.about);
    }

    #[test]
    fn the_screen_effects_keep_the_titles_look_unless_asked() {
        let keys = ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"];
        for key in keys {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.target, Target::ScreenEffect(_)), "{key}");
            assert_eq!(s.page, Page::Picture, "{key}");
            assert_eq!(s.choices.all(), SWITCH, "{key}");
            assert_eq!(s.target.layer_default(), Some("on"), "{key}");
            assert!(!s.target.in_block(), "{key}");
            assert!(!s.at_launch(), "{key}");
            assert!(matches!(s.when, When::Start(_)), "{key}");
            assert_eq!(s.env, Some(format!("LARP_{}", key.to_ascii_uppercase()).as_str()), "{key}");
            assert!(s.about.starts_with("Experimental"), "{key}");
            assert!(lines(s.about, 74) <= 2, "{key}: {}", s.about);
        }
    }
}
