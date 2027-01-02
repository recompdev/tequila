//! DLSS Ray Reconstruction (`NVSDK_NGX_Feature_SuperSamplingDenoising = 13`) in place of
//! DLSS Super Resolution when `LARP_RR=1` or `settings.ini` enables `ray_reconstruction`.
//!
//! Converts the title's G-buffer targets into linear diffuse albedo (`RGBA16F`),
//! integrated specular albedo (`RGBA16F`, `EnvBRDFApprox2`), and world-space normals + linear
//! roughness (`RGBA16F`, decoded from 24-bit octahedral normals and `1 - gloss`). Falls back to
//! DLSS Super Resolution transparently on any frame whose G-buffer or HDR input is absent.

pub(crate) mod convert;
pub(crate) mod gbuffer;
pub(crate) mod water;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::*};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::HostList;

pub const BUILT_IN: &str = "pass:29/28/28/28/34/28,albedo:0,specular:2f0sq,normals:1oct24,roughness:1gloss";

const FFX_HDR: u32 = 1 << 0;
const GIVE_UP_AFTER: u64 = 30;

// Tequila 94e3ef8 lets fades reuse guides for up to 600 frames. These
// caches hold title addresses, not resource identities. Allow a tighter
// window but never extend the existing four-frame lifetime. Presents without
// the upscaler are left out of it only under `gbuffer::over_cuts`, which asks
// first whether the textures are the same ones.
const MAX_FRESH_FRAMES: u64 = 4;

fn guide_age_limit(value: &str) -> u64 {
    value.trim().parse::<u64>().unwrap_or(MAX_FRESH_FRAMES).clamp(1, MAX_FRESH_FRAMES)
}

fn fresh_frames() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| guide_age_limit(&std::env::var("LARP_RR_FRESH_FRAMES").unwrap_or_default()))
}

/// Override from `settings.rs`: 0 = unset (use env), 1 = off, 2 = on.
static ASKED_OVERRIDE: AtomicU8 = AtomicU8::new(0);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
static FAILED_IN_A_ROW: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static FELL_BACK: AtomicU64 = AtomicU64::new(0);
static LAST_TAKEN: AtomicU8 = AtomicU8::new(0);
static EVER_FAILED: AtomicBool = AtomicBool::new(false);
static SWITCHES: AtomicU64 = AtomicU64::new(0);
/// Whether converted guide targets ([`convert::record`]) may be resident.
static TARGETS_LIVE: AtomicBool = AtomicBool::new(false);
static HIT: Mutex<Option<(usize, u64)>> = Mutex::new(None);
static VIEW: Mutex<Option<(View, u64)>> = Mutex::new(None);

/// For `crate::cutlog`: frames by Ray Reconstruction, frames without its
/// guides, and changes between it and DLSS.
pub(crate) fn cut_counts() -> [u64; 3] {
    [&USED, &FELL_BACK, &SWITCHES].map(|n| n.load(Relaxed))
}

fn env_flag(name: &str) -> Option<bool> {
    let v = std::env::var(name).ok()?;
    let t = v.trim();
    if t.eq_ignore_ascii_case("1") || t.eq_ignore_ascii_case("on") || t.eq_ignore_ascii_case("true") {
        Some(true)
    } else if t.eq_ignore_ascii_case("0") || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

pub fn ask(on: Option<bool>) {
    let code = match on {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    let prev = ASKED_OVERRIDE.swap(code, Relaxed);
    if !asked() {
        release_guides();
    }
    if prev != code {
        crate::dlss::log_state("rr_ask");
    }
}

pub fn asked() -> bool {
    match ASKED_OVERRIDE.load(Relaxed) {
        1 => false,
        2 => true,
        _ => {
            static ENV: OnceLock<bool> = OnceLock::new();
            *ENV.get_or_init(|| env_flag("LARP_RR").or_else(|| env_flag("DARNER_RR")).unwrap_or(false))
        }
    }
}

/// For F9: whether Max Ray Tracing made the last pictures, and whether paths did (there are none here).
pub(crate) fn max_rays() -> bool {
    crate::rrraw::state::boot_running()
}

pub(crate) fn paths() -> bool {
    false
}

pub(crate) fn ready() -> bool {
    asked() && crate::dlss::rr_available() && !GIVEN_UP.load(Relaxed) && !vram_deferred()
}

/// Below this dedicated-memory budget Ray Reconstruction's feature, its
/// guides and its history do not fit beside frame generation or a card that
/// is recovering from a spill (8-10 GB cards: a 10 GB card's budget is some
/// 9.3 GiB).
const RR_MIN_BUDGET: u64 = 19 << 29; // 9.5 GiB
/// Once deferred, Ray Reconstruction stays off this long after the condition
/// last held, so recoveries that come and go do not make and drop the NGX
/// feature over and over (the same 15 s as the DLSS SR backoff).
const RR_DEFER_HOLD_MS: u64 = 15_000;

static VRAM_DEFERRED: AtomicBool = AtomicBool::new(false);
static VRAM_DEFERRALS: AtomicU64 = AtomicU64::new(0);
static VRAM_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static VRAM_HELD_MS: AtomicU64 = AtomicU64::new(0);

fn is_truthy_env(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

fn forced_from(rr_force: Option<&str>, force_rt: Option<&str>) -> bool {
    rr_force.is_some_and(is_truthy_env) || force_rt.is_some_and(is_truthy_env)
}

/// The player chose Ray Reconstruction's "force on".
static FORCE_ASKED: AtomicBool = AtomicBool::new(false);

/// "force on" (`true`), or one of the other choices. Counts from the next frame.
pub fn ask_force(on: bool) {
    if FORCE_ASKED.swap(on, Relaxed) != on {
        crate::dlss::log_state("rr_ask_force");
    }
}

pub fn force_asked() -> bool {
    FORCE_ASKED.load(Relaxed)
}

/// The choice "force on", `LARP_RR_FORCE=1` or its alias `LARP_FORCE_RT=1`: keep Ray Reconstruction on
/// small cards under frame generation or recovery.
pub(crate) fn forced() -> bool {
    force_asked() || forced_by_environment()
}

fn forced_by_environment() -> bool {
    static FORCE: OnceLock<bool> = OnceLock::new();
    *FORCE.get_or_init(|| {
        let rr = std::env::var("LARP_RR_FORCE").ok();
        let rt = std::env::var("LARP_FORCE_RT").ok();
        forced_from(rr.as_deref(), rt.as_deref())
    })
}

pub(crate) fn is_vram_deferred() -> bool {
    VRAM_DEFERRED.load(Relaxed)
}

/// Whether a card with this budget defers Ray Reconstruction now. A zero
/// budget is unknown and never defers.
fn vram_defers(force: bool, budget: u64, fg: bool, recovering: bool) -> bool {
    !force && budget != 0 && budget < RR_MIN_BUDGET && (fg || recovering)
}

/// One step of the deferral with its hold: `(deferred, last_held_ms)`.
fn defer_step(deferred: bool, cond: bool, now_ms: u64, last_held_ms: u64) -> (bool, u64) {
    if cond {
        (true, now_ms)
    } else if deferred && now_ms.saturating_sub(last_held_ms) < RR_DEFER_HOLD_MS {
        (true, last_held_ms)
    } else {
        (false, last_held_ms)
    }
}

/// The VRAM guard (audit-gpu-vram-shaders, rr.rs:84-86): on a card whose
/// dedicated budget is under 9.5 GiB, Ray Reconstruction is deferred while
/// frame generation runs or the card recovers from a spill; the frame then
/// takes DLSS SR and the title's own spatial denoiser. Looked at once per
/// frame; lock-free, as [`ready`] runs under `cardmem`'s look lock.
fn vram_deferred() -> bool {
    if forced() {
        // (Chosen while it was deferred: it is back at once.)
        if VRAM_DEFERRED.swap(false, Relaxed) {
            tracing::info!("rr: forced on; Ray Reconstruction resumes");
            crate::dlss::log_state("rr_vram_resumed");
        }
        return false;
    }
    let frame = crate::frame::current();
    let last = VRAM_FRAME.load(Relaxed);
    if last == frame || VRAM_FRAME.compare_exchange(last, frame, AcqRel, Relaxed).is_err() {
        return VRAM_DEFERRED.load(Relaxed);
    }
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let now_ms = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let budget = crate::cardmem::last_budget();
    let fg = crate::perf_flags::fg_active();
    let recovering = crate::cardmem::recovering();
    let was = VRAM_DEFERRED.load(Relaxed);
    let cond = vram_defers(false, budget, fg, recovering);
    let (now, held) = defer_step(was, cond, now_ms, VRAM_HELD_MS.load(Relaxed));
    VRAM_HELD_MS.store(held, Relaxed);
    if now != was {
        VRAM_DEFERRED.store(now, Relaxed);
        if now {
            VRAM_DEFERRALS.fetch_add(1, Relaxed);
            tracing::info!(
                "rr: VRAM budget {} MiB < 9.5 GiB with {}; deferring Ray Reconstruction to DLSS SR + the spatial \
                 denoiser (Ray Reconstruction: force on overrides)",
                budget >> 20,
                if fg { "frame generation active" } else { "the card recovering from a spill" }
            );
        } else {
            tracing::info!("rr: VRAM pressure eased for {} s; Ray Reconstruction resumes", RR_DEFER_HOLD_MS / 1000);
        }
        crate::dlss::log_state(if now { "rr_vram_deferred" } else { "rr_vram_resumed" });
    }
    now
}

pub fn status() -> String {
    if !crate::dlss::rr_available() {
        return "Unavailable (NGX SuperSamplingDenoising missing; check bin/dlss/nvngx_dlssd.dll).".to_owned();
    }
    if GIVEN_UP.load(Relaxed) {
        return "Fell back to DLSS SR after driver refusals.".to_owned();
    }
    if !asked() {
        return "Off (DLSS Super Resolution active).".to_owned();
    }
    if VRAM_DEFERRED.load(Relaxed) {
        return format!(
            "Deferred: VRAM budget under 9.5 GiB with frame generation or recovery; DLSS SR + spatial denoiser \
             ({} deferrals, \"force on\" overrides).",
            VRAM_DEFERRALS.load(Relaxed)
        );
    }
    let used = USED.load(Relaxed);
    let fell = FELL_BACK.load(Relaxed);
    if used > 0 {
        format!("Active ({used} upscalings, {fell} SR fallbacks).")
    } else {
        "On (waiting for G-buffer pass).".to_owned()
    }
}

/// `LARP_RR_PRESET`: unset, `auto` or `default` (0) is preset D in every
/// mode (`crate::dlss`); a letter or number
/// asks for that preset in every mode.
pub(crate) fn preset() -> u32 {
    static PRESET: OnceLock<u32> = OnceLock::new();
    *PRESET.get_or_init(|| parse_preset(&std::env::var("LARP_RR_PRESET").unwrap_or_default()))
}

fn parse_preset(raw: &str) -> u32 {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "default" | "0" => 0,
        "a" => 1,
        "b" => 2,
        "c" => 3,
        "d" => 4,
        "e" => 5,
        "f" => 6,
        "g" => 7,
        "j" => 10,
        "k" => 11,
        "l" => 12,
        "m" => 13,
        other => other.parse::<u32>().ok().filter(|n| (1..=15).contains(n)).unwrap_or(0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Roughness {
    Packed,
    Slot(usize),
    Gloss(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Normals {
    Plain,
    Oct24,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Specular {
    Albedo,
    F0,
    F0Squared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Map {
    pub pass: Vec<u32>,
    pub albedo: usize,
    pub specular: usize,
    pub specular_kind: Specular,
    pub normals: usize,
    pub normals_kind: Normals,
    pub roughness: Roughness,
    pub specular_motion: Option<usize>,
}

fn slot_and_suffix(key: &str, value: &str) -> Result<(usize, String), String> {
    let digits = value.chars().take_while(char::is_ascii_digit).count();
    let slot = value[..digits].parse::<usize>().map_err(|_| format!("{key}: `{value}` is not a slot number"))?;
    Ok((slot, value[digits..].trim().to_ascii_lowercase()))
}

impl Map {
    pub(crate) fn parse(spec: &str) -> Result<Map, String> {
        let mut pass = None;
        let (mut albedo, mut specular, mut normals, mut roughness, mut specular_motion) = (None, None, None, None, None);
        for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once(':').ok_or_else(|| format!("`{part}` is not key:value"))?;
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            let plain = |v: &str| match slot_and_suffix(&key, v)? {
                (n, s) if s.is_empty() => Ok(n),
                (_, s) => Err(format!("{key}: `{s}` after the slot means nothing here")),
            };
            match key.as_str() {
                "pass" => {
                    let formats = value
                        .split('/')
                        .map(|f| match f.trim() {
                            "_" => Ok(0),
                            f => f.parse::<u32>().map_err(|_| format!("pass: `{f}` is not a format number")),
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    pass = Some(formats);
                }
                "albedo" => albedo = Some(plain(value)?),
                "specular" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    let kind = match s.as_str() {
                        "" => Specular::Albedo,
                        "f0" => Specular::F0,
                        "f0sq" => Specular::F0Squared,
                        _ => return Err(format!("specular: `{s}` is not f0 or f0sq")),
                    };
                    specular = Some((n, kind));
                }
                "normals" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    let kind = match s.as_str() {
                        "" => Normals::Plain,
                        "oct24" => Normals::Oct24,
                        _ => return Err(format!("normals: `{s}` is not oct24")),
                    };
                    normals = Some((n, kind));
                }
                "roughness" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    if !matches!(s.as_str(), "" | "a" | "gloss") {
                        return Err(format!("roughness: `{s}` is not a or gloss"));
                    }
                    roughness = Some((n, s));
                }
                "specmv" => specular_motion = Some(plain(value)?),
                _ => return Err(format!("unknown key `{key}`")),
            }
        }
        let missing = |name: &str| format!("no {name}");
        let pass = pass.ok_or_else(|| missing("pass"))?;
        let albedo = albedo.ok_or_else(|| missing("albedo"))?;
        let (specular, specular_kind) = specular.ok_or_else(|| missing("specular"))?;
        let (normals, normals_kind) = normals.ok_or_else(|| missing("normals"))?;
        let (rough_slot, how) = roughness.ok_or_else(|| missing("roughness"))?;
        let red_free = normals_kind == Normals::Oct24;
        let roughness = match (how.as_str(), rough_slot == normals) {
            ("a", true) if red_free => return Err(format!("roughness:{rough_slot}a conflicts with oct24 normals")),
            ("a", true) => Roughness::Packed,
            ("a", false) => return Err(format!("roughness:{rough_slot}a must match normals slot ({normals})")),
            (_, true) if !red_free => return Err(format!("roughness:{rough_slot} collides with plain normals")),
            ("gloss", _) => Roughness::Gloss(rough_slot),
            _ => Roughness::Slot(rough_slot),
        };
        let map = Map { pass, albedo, specular, specular_kind, normals, normals_kind, roughness, specular_motion };
        for (name, slot) in map.slots() {
            match map.pass.get(slot) {
                None => return Err(format!("{name}:{slot}: slot past pass length {}", map.pass.len())),
                Some(0) => return Err(format!("{name}:{slot}: null slot")),
                Some(_) => {}
            }
        }
        Ok(map)
    }

    fn slots(&self) -> impl Iterator<Item = (&'static str, usize)> {
        let roughness = match self.roughness {
            Roughness::Packed => None,
            Roughness::Slot(s) | Roughness::Gloss(s) => Some(("roughness", s)),
        };
        [("albedo", self.albedo), ("specular", self.specular), ("normals", self.normals)]
            .into_iter()
            .chain(roughness)
            .chain(self.specular_motion.map(|s| ("specmv", s)))
    }

    fn roughness_slot(&self) -> usize {
        match self.roughness {
            Roughness::Packed => self.normals,
            Roughness::Slot(s) | Roughness::Gloss(s) => s,
        }
    }

    pub(crate) fn converts(&self) -> bool {
        self.normals_kind != Normals::Plain
            || self.specular_kind != Specular::Albedo
            || matches!(self.roughness, Roughness::Gloss(_))
            || self.roughness_slot() == self.normals && self.roughness != Roughness::Packed
            || self.pass.get(self.albedo).is_some_and(|&f| srgb(f))
    }

    pub(crate) fn plain_normals_refused(&self, format: u32) -> Option<String> {
        (self.normals_kind == Normals::Plain && !matches!(format, 2 | 6 | 10))
            .then(|| format!("format {format} is not RGB16F, RGBA16F or RGBA32F"))
    }
}

pub(crate) fn map() -> Option<Result<&'static Map, &'static str>> {
    static MAP: OnceLock<Option<Result<Map, String>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let raw = std::env::var("LARP_RR_GBUFFER")
            .or_else(|_| std::env::var("DARNER_RR_GBUFFER"))
            .ok();
        let spec = raw.as_deref().unwrap_or(BUILT_IN).trim();
        if spec.eq_ignore_ascii_case("none") {
            None
        } else {
            Some(Map::parse(spec))
        }
    })
    .as_ref()
    .map(|r| r.as_ref().map_err(String::as_str))
}

fn srgb(format: u32) -> bool {
    matches!(format, 29 | 72 | 75 | 78 | 91 | 93 | 99)
}

pub(crate) fn typeless(format: u32) -> bool {
    matches!(format, 1 | 5 | 9 | 15 | 19 | 23 | 27 | 33 | 39 | 48 | 53 | 60 | 70 | 73 | 76 | 79 | 82 | 83 | 90 | 92 | 94 | 97)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub world_to_view: [[f32; 4]; 4],
    pub view_to_world: [[f32; 4]; 4],
    pub position: [f32; 3],
    pub scale: [f32; 2],
}

impl View {
    pub(crate) fn of_constants(words: &[u32]) -> Option<View> {
        if words.len() < 51 {
            return None;
        }
        let w = |i: usize| f32::from_bits(words[i]);
        let block = |at: usize| -> [[f32; 4]; 4] { std::array::from_fn(|r| std::array::from_fn(|c| w(at + r * 4 + c))) };
        let (rotation, inverse) = (block(0), block(32));
        let dot = |a: &[f32; 4], b: &[f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let rotation_rows = (0..3).all(|i| {
            (0..3).all(|j| (dot(&rotation[i], &rotation[j]) - f32::from(u8::from(i == j))).abs() < 1e-3) && rotation[i][3] == 0.0
        });
        let no_translation = rotation[3] == [0.0, 0.0, 0.0, 1.0] && inverse[3] == [0.0, 0.0, 0.0, 1.0];
        let transposed = (0..3).all(|i| (0..3).all(|j| (rotation[i][j] - inverse[j][i]).abs() < 1e-4));
        let scale = [w(16), w(21)].map(|s| if s.is_finite() && s > 0.0 { s } else { 0.0 });
        if !(rotation_rows && no_translation && transposed) {
            return None;
        }
        // The title stores the negated eye position in view words 48..51.
        let position = [-w(48), -w(49), -w(50)];
        if !position.iter().all(|p| p.is_finite()) {
            return None;
        }
        let mut world_to_view = rotation;
        // Row-vector convention (`v_row * M`): row 3 holds `-pos * R` so `[pos, 1] * WTV == [0, 0, 0, 1]`.
        for j in 0..3 {
            world_to_view[3][j] = -(position[0] * rotation[0][j] + position[1] * rotation[1][j] + position[2] * rotation[2][j]);
        }
        world_to_view[3][3] = 1.0;
        Some(View { world_to_view, view_to_world: inverse, position, scale })
    }
}

pub(crate) fn note_view(words: &[u32]) {
    if let Some(view) = View::of_constants(words) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(forward = ?view.view_to_world[2], position = ?view.position, "Ray Reconstruction: captured camera view");
        }
        *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some((view, crate::queue::presented() + 1));
    }
}

/// The depth the hit distance filter stops at ([`crate::rrdecode`]): the
/// evaluation's depth host copy with the planes that linearize it.
#[derive(Clone)]
pub(crate) struct DepthGuide {
    texture: Option<ID3D12Resource>,
    planes: [f32; 2],
    inverted: bool,
}

impl DepthGuide {
    /// `texture` with the title's planes (in its order); none where the
    /// planes cannot linearize depth or the texture cannot be read.
    pub(crate) fn of(texture: Option<&ID3D12Resource>, planes: [f32; 2], inverted: bool) -> DepthGuide {
        let planes = crate::rrdecode::planes(planes);
        DepthGuide { texture: texture.filter(|_| planes.is_some()).cloned(), planes: planes.unwrap_or([0.0, 0.0]), inverted }
    }

    /// The pass's depth input, if the texture is a 2D one of a format a
    /// compute shader reads, covering `render`.
    fn input(&self, render: [u32; 2]) -> Option<convert::DepthInput<'_>> {
        use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE};
        let texture = self.texture.as_ref()?;
        // SAFETY: a live texture's description.
        let desc = unsafe { texture.GetDesc() };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
            || desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            || desc.Width < u64::from(render[0])
            || desc.Height < render[1]
        {
            return None;
        }
        let format = crate::rrdecode::depth_view_format(desc.Format)?;
        Some(convert::DepthInput { texture, format, planes: self.planes, inverted: self.inverted })
    }
}

/// This frame's hit distance snapshot ([`crate::rrhit`]): one taken at the
/// reflections' resolve if one was, else one taken now on `list` of the
/// texture last noted ([`note_hit_distance`]) while fresh.
fn hit_snapshot(list: &HostList, fresh: &std::ops::RangeInclusive<u64>, held: &mut Vec<crate::resource::Held>) -> Option<crate::rrhit::Snapshot> {
    if hit_off() || !crate::rrhit::wanted() {
        return None;
    }
    if let Some(snap) = crate::rrhit::newest(list) {
        return Some(snap);
    }
    let (resource, frame) = (*HIT.lock().unwrap_or_else(|e| e.into_inner()))?;
    if !fresh.contains(&frame) {
        return None;
    }
    let pinned = crate::resource::held_texture(resource)?;
    let this = pinned.get();
    held.push(pinned);
    crate::rrhit::snapshot(list, this as usize, None, crate::rrhit::current_frame());
    crate::rrhit::newest(list)
}

pub(crate) fn note_hit_distance(resource: usize) {
    *HIT.lock().unwrap_or_else(|e| e.into_inner()) = Some((resource, crate::queue::presented() + 1));
}

pub(crate) fn latest_hit_distance(now: u64) -> Option<usize> {
    if hit_off() {
        return None;
    }
    let (resource, frame) = (*HIT.lock().unwrap_or_else(|e| e.into_inner()))?;
    (now.saturating_sub(frame) <= fresh_frames()).then_some(resource)
}

/// Whether `LARP_RR_<name>` (or `DARNER_RR_<name>`) turns a part of the
/// guides off: read once, as the environment is the launch's.
fn turned_off(cell: &OnceLock<bool>, larp: &str, darner: Option<&str>) -> bool {
    *cell.get_or_init(|| env_flag(larp).or_else(|| darner.and_then(env_flag)) == Some(false))
}

fn camera_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_CAMERA", None)
}

fn translation_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_TRANSLATION", None)
}

fn hit_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_HIT", Some("DARNER_RR_HIT"))
}

fn view(fresh: &std::ops::RangeInclusive<u64>) -> Option<View> {
    if camera_off() {
        return None;
    }
    let (mut v, frame) = (*VIEW.lock().unwrap_or_else(|e| e.into_inner()))?;
    if !fresh.contains(&frame) {
        return None;
    }
    if translation_off() {
        v.world_to_view[3] = [0.0, 0.0, 0.0, 1.0];
    }
    Some(v)
}

// Both SR and RR call took() on success. This survives the periodic reset
// of the DLSS diagnostics counters, including during a G-buffer probe.
fn has_evaluated() -> bool {
    LAST_TAKEN.load(Relaxed) != 0
}

pub(crate) fn switching(by_rr: bool) -> bool {
    let want = if by_rr { 2 } else { 1 };
    let last = LAST_TAKEN.load(Relaxed);
    last != 0 && last != want
}

/// Whether Ray Reconstruction is denoising, judged over runs rather than the last dispatch: SR
/// takes over only after more than [`RR_STOCK_AFTER_FALLBACKS`] fallbacks in a row, and RR again
/// after [`RR_RAW_AFTER_RECONSTRUCTIONS`] reconstructions in a row. A lone SR dispatch (a refused
/// raw frame, a second view) then does not send Beer RR back to the title's denoisers and
/// forward again, each switch restarting Ray Reconstruction's history. Adapted from
/// larp-more-better v0.8.1 (GPL-3.0-or-later).
const RR_STOCK_AFTER_FALLBACKS: u32 = 4;
const RR_RAW_AFTER_RECONSTRUCTIONS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DenoiseRuns {
    denoising: bool,
    fallbacks: u32,
    reconstructions: u32,
}

impl DenoiseRuns {
    const fn new() -> Self {
        Self { denoising: true, fallbacks: 0, reconstructions: 0 }
    }

    fn evaluated(&mut self, reconstructed: bool) -> bool {
        if reconstructed {
            self.fallbacks = 0;
            self.reconstructions = self.reconstructions.saturating_add(1);
            if !self.denoising && self.reconstructions >= RR_RAW_AFTER_RECONSTRUCTIONS {
                self.denoising = true;
            }
        } else {
            self.reconstructions = 0;
            self.fallbacks = self.fallbacks.saturating_add(1);
            if self.denoising && self.fallbacks > RR_STOCK_AFTER_FALLBACKS {
                self.denoising = false;
            }
        }
        self.denoising
    }
}

static DENOISE_RUNS: Mutex<DenoiseRuns> = Mutex::new(DenoiseRuns::new());

/// [`DenoiseRuns`]: whether Ray Reconstruction denoises, over runs of evaluations.
pub(crate) fn denoising_sustained() -> bool {
    DENOISE_RUNS.lock().unwrap_or_else(|e| e.into_inner()).denoising
}

pub(crate) fn took(by_rr: bool) {
    DENOISE_RUNS.lock().unwrap_or_else(|e| e.into_inner()).evaluated(by_rr);
    let want = if by_rr { 2 } else { 1 };
    let before = LAST_TAKEN.swap(want, Relaxed);
    if before != 0 && before != want {
        let switches = SWITCHES.fetch_add(1, Relaxed) + 1;
        if switches <= 10 || switches.is_multiple_of(100) {
            tracing::info!(switches, to = if by_rr { "Ray Reconstruction" } else { "DLSS SR" }, "DLSS: switched denoiser");
        }
    }
}

/// Whether NGX failed to create or evaluate the Ray Reconstruction feature
/// at least once this boot (a size refusal does not count). Latched.
pub(crate) fn ever_failed() -> bool {
    EVER_FAILED.load(Relaxed)
}

pub(crate) fn eval_succeeded() {
    FAILED_IN_A_ROW.store(0, Relaxed);
    USED.fetch_add(1, Relaxed);
}

pub(crate) fn creation_failed() {
    EVER_FAILED.store(true, Relaxed);
    let _ = fallback("NGX could not create the Ray Reconstruction feature");
}

// The dispatch reset arrives after this frame's bindings, unless the
// upscaler is recorded ahead of them (`gbuffer::over_cuts`). Keep them on
// a camera cut, but discard every address before a target rebuild, and
// let the guide targets go there: the title is about to make its own
// targets again, and the card need not hold the old size's guides beside
// them (lists that recorded a conversion keep their own references).
pub(crate) fn reset_guides(keep_frame: Option<u64>) {
    gbuffer::reset(keep_frame);
    if keep_frame.is_none() {
        crate::rrhit::invalidate();
        release_unused_targets();
    }
    let _ = HIT.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| Some(*frame) != keep_frame);
    let _ = VIEW.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| Some(*frame) != keep_frame);
}

pub(crate) fn release_guides() {
    reset_guides(None);
    TARGETS_LIVE.store(false, Relaxed);
    convert::release_targets();
    crate::rrhit::release_kept();
}

/// Lets the converted guide targets go while no Ray Reconstruction feature
/// reads them (deferred, turned off, or refused for this size), where
/// [`release_guides`] went with the feature: a feature that was never made
/// left five render-size targets resident on 8-12 GB cards. Lists that
/// recorded a conversion keep their own references. A load once released.
pub(crate) fn release_unused_targets() {
    if TARGETS_LIVE.load(Relaxed) && TARGETS_LIVE.swap(false, Relaxed) {
        convert::release_targets();
    }
}

/// Whether the guides are bound packed (roughness in the normals' alpha), as
/// [`gather`] gives them, for the feature request; `None` without a map.
pub(crate) fn packed() -> Option<bool> {
    let map = map()?.ok()?;
    Some(map.converts() || map.roughness == Roughness::Packed)
}

/// NGX refused the Ray Reconstruction feature for this request, and the
/// refusal is only retried with another one (a resize): the frame takes DLSS
/// SR without converting guides no feature reads, and the targets go.
pub(crate) fn refused_for_now() {
    let _ = fallback("NGX refused Ray Reconstruction at this size; DLSS SR until the next resize");
    release_unused_targets();
}

pub(crate) fn eval_failed(code: u32) {
    EVER_FAILED.store(true, Relaxed);
    let _ = fallback(&format!("NGX EvaluateFeature refused Ray Reconstruction ({code:#x})"));
    if FAILED_IN_A_ROW.fetch_add(1, Relaxed) + 1 >= GIVE_UP_AFTER && !GIVEN_UP.swap(true, Relaxed) {
        tracing::warn!("Ray Reconstruction: {GIVE_UP_AFTER} consecutive NGX refusals; falling back to DLSS SR for this run");
    }
}

pub(crate) struct Guides {
    pub albedo: ID3D12Resource,
    pub specular: ID3D12Resource,
    pub normals: ID3D12Resource,
    pub roughness: Option<ID3D12Resource>,
    pub hit: Option<ID3D12Resource>,
    pub reactive: Option<ID3D12Resource>,
    pub specular_mv: Option<ID3D12Resource>,
    pub packed: bool,
    pub converted: bool,
    pub view: Option<View>,
    _held: Vec<crate::resource::Held>,
}

/// Evaluations by Ray Reconstruction, dispatches without guides and denoiser switches so far.
pub(crate) fn totals() -> (u64, u64, u64) {
    (USED.load(Relaxed), FELL_BACK.load(Relaxed), SWITCHES.load(Relaxed))
}

fn fallback(why: &str) -> Option<Guides> {
    FELL_BACK.fetch_add(1, Relaxed);
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != why {
        tracing::warn!(
            used = USED.load(Relaxed),
            fell_back = FELL_BACK.load(Relaxed),
            "Ray Reconstruction: {why}; DLSS SR upscales this frame"
        );
        why.clone_into(&mut last);
    }
    None
}

fn prepared_texture(
    list: &HostList,
    resource: usize,
    name: &str,
    held: &mut Vec<crate::resource::Held>,
    least: [u32; 2],
) -> Result<ID3D12Resource, String> {
    let Some(pinned) = crate::resource::held_texture(resource) else {
        return Err(format!("{name}: texture released"));
    };
    let this = pinned.get();
    held.push(pinned);
    let Some(tex) = crate::dlss::input_resource(list, this) else {
        return Err(format!("{name}: no host copy"));
    };
    // SAFETY: live D3D12 resource.
    let desc = unsafe { tex.GetDesc() };
    if desc.Width < u64::from(least[0]) || desc.Height < least[1] {
        return Err(format!("{name} is {}x{}, smaller than render {}x{}", desc.Width, desc.Height, least[0], least[1]));
    }
    list.keep(tex);
    Ok(tex.clone())
}

/// Consecutive dispatches whose guides fell back to DLSS SR.
static FALLBACK_RUN: AtomicU64 = AtomicU64::new(0);
/// Dispatches in a row without guides (a cutscene, a loading or menu
/// screen, a minigame camera that draws no G-buffer pass) after which the
/// converted guide targets go, some 1.5 s at 60 fps: on a scene change the
/// card gets their memory back instead of holding the old scene's guides.
/// They are made again at the first frame that has guides.
const IDLE_GUIDES_AFTER: u64 = 90;

/// Whether the fallback run that has just reached `run` dispatches lets the
/// guide targets go: once a run.
const fn idle_guides_due(run: u64) -> bool {
    run == IDLE_GUIDES_AFTER
}

/// Starts making the pass that converts the title's G-buffer, where Ray
/// Reconstruction is asked for and needs one: at the title's upscaler
/// context, some 20 s before its first frame. Asked for first by that frame
/// (some 0.3 s to make), the frames until it was ready took DLSS SR, whose
/// feature was made for them (50 ms on a recording thread) and stood in the
/// card's memory (some 800 MB at 4K) until it counted as idle.
pub(crate) fn make_ahead() {
    if asked()
        && crate::dlss::rr_available()
        && let Some(Ok(map)) = map()
        && map.converts()
    {
        convert::make_ahead(convert::Kinds::of(map));
    }
}

/// The guides for this dispatch, or `None` where it takes DLSS SR; a long
/// run of the latter releases the guide targets ([`IDLE_GUIDES_AFTER`]).
pub(crate) fn gather(
    list: &HostList,
    render: [u32; 2],
    flags: u32,
    color: Option<&ID3D12Resource>,
    depth: DepthGuide,
) -> Option<Guides> {
    let guides = gather_guides(list, render, flags, color, depth);
    if guides.is_some() {
        FALLBACK_RUN.store(0, Relaxed);
    } else if idle_guides_due(FALLBACK_RUN.fetch_add(1, Relaxed) + 1) && TARGETS_LIVE.load(Relaxed) {
        tracing::info!(dispatches = IDLE_GUIDES_AFTER, "Ray Reconstruction: no guides for a while; guide targets released");
        release_unused_targets();
    }
    guides
}

fn gather_guides(
    list: &HostList,
    render: [u32; 2],
    flags: u32,
    color: Option<&ID3D12Resource>,
    depth: DepthGuide,
) -> Option<Guides> {
    if !ready() {
        return None;
    }
    let map = match map() {
        None => return fallback("LARP_RR_GBUFFER=none disables G-buffer detection"),
        Some(Err(why)) => return fallback(&format!("LARP_RR_GBUFFER invalid: {why}")),
        Some(Ok(map)) => map,
    };
    if flags & FFX_HDR == 0 {
        return fallback("colour input is not HDR");
    }
    let now = crate::queue::presented() + 1;
    let bound = if let Some(bound) = gbuffer::latest_for(render) {
        bound
    } else if let Some(other) = gbuffer::latest() {
        return fallback(&format!(
            "G-buffer size {}x{} != render {}x{}",
            other.size[0], other.size[1], render[0], render[1]
        ));
    } else {
        return fallback(&format!("G-buffer {} not yet seen", gbuffer::pass_key(&map.pass)));
    };
    let limit = fresh_frames();
    let fresh = now.saturating_sub(limit)..=now;
    if !fresh.contains(&bound.frame) {
        return fallback(&format!("G-buffer {} not bound in the last {limit} frames", gbuffer::pass_key(&map.pass)));
    }
    let mut held = Vec::new();
    let hit_snap = hit_snapshot(list, &fresh, &mut held);
    let mut slot_tex = |slot: usize, name: &str| -> Result<ID3D12Resource, String> {
        let &addr = bound.slots.get(slot).ok_or_else(|| format!("{name}: slot {slot} missing"))?;
        prepared_texture(list, addr, name, &mut held, render)
    };
    let view = view(&fresh);
    if map.converts() {
        let mut cache: Vec<(usize, ID3D12Resource)> = Vec::new();
        let mut get_slot = |slot: usize, name: &str| -> Result<ID3D12Resource, String> {
            if let Some((_, t)) = cache.iter().find(|(s, _)| *s == slot) {
                return Ok(t.clone());
            }
            let t = slot_tex(slot, name)?;
            cache.push((slot, t.clone()));
            Ok(t)
        };
        let albedo_in = match get_slot(map.albedo, "albedo") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let normals_in = match get_slot(map.normals, "normals") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let rough_in = match get_slot(map.roughness_slot(), "roughness") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let specular_in = match get_slot(map.specular, "specular") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let inputs = [
            convert::Input { texture: &albedo_in, view_format: map.pass[map.albedo] },
            convert::Input { texture: &normals_in, view_format: map.pass[map.normals] },
            convert::Input { texture: &rough_in, view_format: map.pass[map.roughness_slot()] },
            convert::Input { texture: &specular_in, view_format: map.pass[map.specular] },
        ];
        if let Some(why) = map.plain_normals_refused(convert::view_format(&inputs[1]).0 as u32) {
            return fallback(&format!("normals: {why}"));
        }
        let specular_mv = map
            .specular_motion
            .and_then(|slot| slot_tex(slot, "specular motion vectors").ok())
            .filter(|t| matches!(unsafe { t.GetDesc() }.Format.0, 16 | 34));
        let hit_input = hit_snap.as_ref().map(|h| convert::HitInput { texture: &h.texture, size: h.size });
        let depth_input = depth.input(render);
        // Set before recording: a failed record may already have made targets.
        TARGETS_LIVE.store(true, Relaxed);
        let made = match convert::record(
            list,
            render,
            convert::Kinds::of(map),
            &inputs,
            hit_input.as_ref(),
            color,
            view,
            depth_input.as_ref(),
        ) {
            Ok(m) => m,
            Err(why) => return fallback(&why),
        };
        // The snapshot's slot stays leased until this list has run.
        if let Some(snap) = hit_snap {
            list.hold(Box::new(snap.lease));
        }
        // The hit distance and reactive mask are made only where their input is.
        let convert::Outputs { albedo, specular, normals, hit, reactive } = made;
        return Some(Guides {
            albedo,
            specular,
            normals,
            roughness: None,
            hit,
            reactive,
            specular_mv,
            packed: true,
            converted: true,
            view,
            _held: held,
        });
    }
    let albedo = match slot_tex(map.albedo, "albedo") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let specular = match slot_tex(map.specular, "specular") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let normals = match slot_tex(map.normals, "normals") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let roughness = match map.roughness {
        Roughness::Packed => None,
        Roughness::Slot(s) | Roughness::Gloss(s) => match slot_tex(s, "roughness") {
            Ok(t) => Some(t),
            Err(why) => return fallback(&why),
        },
    };
    let specular_mv = map.specular_motion.and_then(|s| slot_tex(s, "specular motion vectors").ok());
    // Unconverted guides take the snapshot as it is, where it is one channel
    // of at least the render size (NGX reads it unfiltered).
    let hit = hit_snap.filter(|h| h.size[0] >= render[0] && h.size[1] >= render[1] && h.format().0 != 10).map(|h| {
        list.keep(&h.texture);
        list.hold(Box::new(h.lease));
        h.texture
    });
    Some(Guides {
        albedo,
        specular,
        normals,
        roughness,
        hit,
        reactive: None,
        specular_mv,
        packed: map.roughness == Roughness::Packed,
        converted: false,
        view,
        _held: held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_accepts_larp_rr_force_and_larp_force_rt_aliases() {
        assert!(!forced_from(None, None));
        assert!(!forced_from(Some("0"), Some("false")));
        assert!(!forced_from(Some("off"), Some("no")));
        for truthy in ["1", " 1 ", "on", "ON", "true", "True", "yes", "YES"] {
            assert!(forced_from(Some(truthy), None), "LARP_RR_FORCE={truthy:?}");
            assert!(forced_from(None, Some(truthy)), "LARP_FORCE_RT={truthy:?}");
        }
        assert!(forced_from(Some("0"), Some("1")));
    }

    #[test]
    fn force_on_brings_a_deferred_one_back_at_once() {
        assert!(!forced_by_environment(), "the test needs an environment without it");
        VRAM_DEFERRED.store(true, Relaxed);
        ask_force(true);
        assert!(forced() && !vram_deferred() && !is_vram_deferred());
        ask_force(false);
        assert!(!forced());
    }

    #[test]
    fn vram_guard_defers_only_small_cards_under_fg_or_recovery() {
        const GIB: u64 = 1 << 30;
        let small = 9 * GIB + (300 << 20); // a 10 GB card's budget
        let big = 11 * GIB;
        assert!(vram_defers(false, small, true, false));
        assert!(vram_defers(false, small, false, true));
        assert!(vram_defers(false, 8 * GIB, true, true));
        assert!(!vram_defers(false, small, false, false), "idle small card keeps RR");
        assert!(!vram_defers(false, big, true, true), "12 GB+ cards keep RR");
        assert!(!vram_defers(false, RR_MIN_BUDGET, true, true), "9.5 GiB itself keeps RR");
        assert!(vram_defers(false, RR_MIN_BUDGET - 1, true, false));
        assert!(!vram_defers(false, 0, true, true), "unknown budget never defers");
        assert!(!vram_defers(true, small, true, true), "LARP_RR_FORCE=1 overrides");
    }

    #[test]
    fn idle_guides_go_once_a_fallback_run_and_after_a_scene_change_only() {
        // Short fallbacks (a camera cut, a frame or two without the G-buffer)
        // keep the targets; a sustained run lets them go exactly once.
        let due: Vec<u64> = (1..=IDLE_GUIDES_AFTER * 3).filter(|&run| idle_guides_due(run)).collect();
        assert_eq!(due, [IDLE_GUIDES_AFTER]);
        assert!(!idle_guides_due(0));
        assert!(IDLE_GUIDES_AFTER >= 30, "never on a transient drop");
    }

    #[test]
    fn released_guide_targets_are_not_released_twice() {
        // `release_unused_targets` only acts while targets may be live, and
        // a title frame reset (`reset_guides(None)`) clears that state.
        TARGETS_LIVE.store(true, Relaxed);
        reset_guides(None);
        assert!(!TARGETS_LIVE.load(Relaxed));
        release_unused_targets();
        assert!(!TARGETS_LIVE.load(Relaxed));
        // A camera cut keeps them.
        TARGETS_LIVE.store(true, Relaxed);
        reset_guides(Some(7));
        assert!(TARGETS_LIVE.load(Relaxed));
        TARGETS_LIVE.store(false, Relaxed);
    }

    #[test]
    fn vram_deferral_holds_after_the_condition_clears() {
        // Starts deferred at t=1000.
        assert_eq!(defer_step(false, true, 1000, 0), (true, 1000));
        // Condition clears: held until the hold has passed since it last held.
        assert_eq!(defer_step(true, false, 1000 + RR_DEFER_HOLD_MS - 1, 1000), (true, 1000));
        assert_eq!(defer_step(true, false, 1000 + RR_DEFER_HOLD_MS, 1000), (false, 1000));
        // A condition that comes back refreshes the hold.
        assert_eq!(defer_step(true, true, 5000, 1000), (true, 5000));
        // Never deferred and nothing holds: stays on.
        assert_eq!(defer_step(false, false, 5000, 0), (false, 0));
    }

    #[test]
    fn fade_override_can_only_shorten_the_guide_lifetime() {
        for value in ["", "invalid", "-1", "4", "30", "600"] {
            assert_eq!(guide_age_limit(value), 4);
        }
        assert_eq!(guide_age_limit(" 2 "), 2);
        assert_eq!(guide_age_limit("0"), 1);
    }

    #[test]
    fn built_in_map_matches_default_gbuffer() {
        let map = Map::parse(BUILT_IN).unwrap();
        assert_eq!(map.pass, vec![29, 28, 28, 28, 34, 28]);
        assert_eq!((map.albedo, map.specular, map.normals), (0, 2, 1));
        assert_eq!((map.normals_kind, map.specular_kind, map.roughness), (Normals::Oct24, Specular::F0Squared, Roughness::Gloss(1)));
        assert!(map.converts());
        assert_eq!(map.roughness_slot(), 1);
    }

    #[test]
    fn invalid_mapped_slots_are_rejected_including_optional_inputs() {
        for (suffix, expected) in [
            ("roughness:1", "roughness:1: null slot"),
            ("roughness:3gloss", "roughness:3: slot past pass length 3"),
            ("roughness:0a,specmv:1", "specmv:1: null slot"),
            ("roughness:0a,specmv:3", "specmv:3: slot past pass length 3"),
        ] {
            let spec = format!("pass:10/_/28,albedo:2,specular:2,normals:0,{suffix}");
            assert_eq!(Map::parse(&spec).unwrap_err(), expected);
        }
    }

    #[test]
    fn switching_triggers_reset_only_when_changing_mode() {
        LAST_TAKEN.store(0, Relaxed);
        assert!(!has_evaluated());
        assert!(!switching(true) && !switching(false));
        took(false);
        assert!(has_evaluated());
        assert!(!switching(false));
        assert!(switching(true));
        took(true);
        assert!(has_evaluated());
        assert!(!switching(true));
        assert!(switching(false));
        LAST_TAKEN.store(0, Relaxed);
    }

    #[test]
    fn an_unset_rr_preset_leaves_the_choice_to_dlss() {
        assert_eq!(preset(), 0);
        for auto in ["", " auto ", "DEFAULT", "0"] {
            assert_eq!(parse_preset(auto), 0, "{auto:?}");
        }
        assert_eq!(parse_preset("e"), 5);
        assert_eq!(parse_preset("F"), 6);
        assert_eq!(parse_preset("d"), 4);
        assert_eq!(parse_preset("6"), 6);
        assert_eq!(parse_preset("99"), 0);
        assert_eq!(parse_preset("zz"), 0);
    }

    #[test]
    fn a_depth_guide_needs_planes_that_linearize() {
        let none = DepthGuide::of(None, [0.1, 1000.0], true);
        assert!(none.texture.is_none());
        assert_eq!((none.planes, none.inverted), ([0.1, 1000.0], true));
        let bad = DepthGuide::of(None, [f32::NAN, 1000.0], false);
        assert_eq!(bad.planes, [0.0, 0.0]);
        assert!(bad.input([1, 1]).is_none());
    }

    #[test]
    fn view_world_to_view_maps_camera_position_to_origin() {
        // 90-deg yaw rotation around Z: view_to_world rows, world_to_view = transpose.
        let r = [
            [0.0f32, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let inv = [
            [0.0f32, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let pos = [12.5f32, -34.25, 7.75];
        let mut words = vec![0u32; 51];
        for row in 0..4 {
            for col in 0..4 {
                words[row * 4 + col] = r[row][col].to_bits();
                words[32 + row * 4 + col] = inv[row][col].to_bits();
            }
        }
        words[16] = 1.0f32.to_bits();
        words[21] = 1.0f32.to_bits();
        words[48] = (-pos[0]).to_bits();
        words[49] = (-pos[1]).to_bits();
        words[50] = (-pos[2]).to_bits();

        let view = View::of_constants(&words).expect("valid camera constants");
        let p = [pos[0], pos[1], pos[2], 1.0f32];
        let mut transformed = [0.0f32; 4];
        for j in 0..4 {
            transformed[j] = (0..4).map(|i| p[i] * view.world_to_view[i][j]).sum();
        }
        for (actual, expected) in transformed.iter().zip([0.0f32, 0.0, 0.0, 1.0]) {
            assert!((actual - expected).abs() < 1e-5, "got {transformed:?}");
        }
    }

    #[test]
    fn denoising_hands_back_only_after_a_sustained_sr_run() {
        let mut runs = DenoiseRuns::new();
        for _ in 0..RR_STOCK_AFTER_FALLBACKS {
            assert!(runs.evaluated(false));
        }
        assert!(!runs.evaluated(false), "the fifth fallback in a row hands back");
        for _ in 1..RR_RAW_AFTER_RECONSTRUCTIONS {
            assert!(!runs.evaluated(true));
        }
        assert!(runs.evaluated(true), "sixteen reconstructions in a row take over again");
        let mut alternating = DenoiseRuns::new();
        for _ in 0..100 {
            assert!(alternating.evaluated(false) && alternating.evaluated(true), "RR and SR in turn stay RR");
        }
    }
}
