//! Sun (CSM) and nighttime local-light shadow tuning for the verified retail build.
//!
//! With full-screen VIPT, local shadows use lower tiers and a smaller bubble by default (LARP_VIPT_LOCAL_SHADOWS=0 opts out).
//! The title's switch to a sun shadow map of half the size (2048 -> 1024 at High), which it makes in some
//! scenes and just after the world is entered, is left out, for its shadows are visibly blocky. The map of the full size is there in any case.
//! `LARP_CSM_NO_HALFRES=0` gives the title its switch back.
//!
//! Adapted from `Peacerabbit/lmb-sun-shadow-fix` (v0.8.1-shadowfix-3, GPL-3.0-or-later):
//! - `LARP_SHADOW_FIX=1`: enables the zero-pop-in sharp sun + night shadow preset
//!   (`3072x12288` CSM, `lambda=0.78`, full-frustum Cascade 0, `1024`-base night local atlas,
//!   `2.50x` local bubble, no Tier 3->2 bubble demotion, `2.5x` local tier proximity boost).
//!   The wider cascades are paid for with the larger map. Only High has one, so the preset's lambda goes
//!   no further than keeps every cascade as sharp as the title's ([`lambda_for`]), and at the other qualities
//!   the cascades stay the title's. `LARP_CSM_KEEP_DENSITY=0` widens them regardless, as before.
//! - Individual overrides (`LARP_CSM_RES`, `LARP_CSM_LAMBDA`, `LARP_CSM_NO_HALFRES`,
//!   `LARP_CSM_FULL_FRUSTUM`, `LARP_LOCAL_RES`, `LARP_LOCAL_NO_DEMOTE`,
//!   `LARP_LOCAL_TIER_BOOST`, `LARP_LOCAL_BUBBLE_SCALE`) work standalone or override the preset
//!   (including `0` / `off` / `stock` to disable a single piece).
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

// Retail build CSM resolution table (.rdata) read by `ComputeDirectionalShadowRes` (+0x01CE8BB0):
// `[low=1536, medium=1280, high=2048, ultra=4096]`. Texture size is `(res, res * 4)`.
const CSM_RES_TABLE_RVA: usize = 0x063D_EFF8;
const CSM_RES_TABLE_STOCK: [u8; 16] = [
    0x00, 0x06, 0x00, 0x00, // low    = 1536
    0x00, 0x05, 0x00, 0x00, // medium = 1280
    0x00, 0x08, 0x00, 0x00, // high   = 2048
    0x00, 0x10, 0x00, 0x00, // ultra  = 4096
];

// `ComputeDirectionalShadowRes(out: *mut [u32; 2], quality: u32, clamp: u32, half: u8, out_bias: *mut u32)`. Both maps are made
// with a place for the bias; the calls without one only ask.
const CSM_RES_RVA: usize = 0x01CE_8BB0;
const CSM_RES_ENTRY: [u8; 7] = [
    0x56, // push rsi
    0x57, // push rdi
    0x53, // push rbx
    0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20
];
const CSM_HIGH: u32 = 2;
const CSM_HIGH_STOCK: u32 = 2048;

// Retail build `ApplyPSSMSplits(lambda: f32)` (+0x00CC1690) and its 5 live cascade split floats.
const CSM_PSSM_RVA: usize = 0x00CC_1690;
const CSM_PSSM_ENTRY: [u8; 12] = [
    0x41, 0x56, // push r14
    0x56, // push rsi
    0x57, // push rdi
    0x53, // push rbx
    0x48, 0x81, 0xEC, 0xC8, 0x01, 0x00, 0x00, // sub rsp, 0x1C8
];
const CSM_SPLITS_RVA: usize = 0x084D_DB40;

// Retail build `ShouldUseHalfResShadows(mgr) -> bool` (+0x03282450), sole caller +0x0146E483.
// Returning 0 solely here keeps CSM on the full-res target with zero side effects on culling.
const CSM_HALFRES_RVA: usize = 0x0328_2450;
const CSM_HALFRES_ENTRY: [u8; 6] = [
    0x56, // push rsi
    0x57, // push rdi
    0x48, 0x83, 0xEC, 0x58, // sub rsp, 0x58
];

// Retail build tight-bubble Cascade 0 override (`call 0x002EE0F0` at +0x0098142E).
const CSM_TIGHT_C0_CALL_RVA: usize = 0x0098_142E;

// Retail build local-shadow (`CParaboloidShadow`) resolution table (.rdata) read by
// `ComputeLocalShadowRes` (+0x05ED7BD0): `[low=384, medium=512, high=512, ultra=1024]`.
const LOCAL_RES_TABLE_RVA: usize = 0x063D_EF88;
const LOCAL_RES_TABLE_STOCK: [u8; 16] = [
    0x80, 0x01, 0x00, 0x00, // low    = 384
    0x00, 0x02, 0x00, 0x00, // medium = 512
    0x00, 0x02, 0x00, 0x00, // high   = 512
    0x00, 0x04, 0x00, 0x00, // ultra  = 1024
];

// Retail build `ComputeBubbleSphere(out_sphere: *mut [f32; 4], arg1: f32, arg2: f32) -> u8`
// (+0x002EE0F0) and its keep-alive distance ratio global (`0x0849C024`, stock `2.25f`).
const LOCAL_BUBBLE_SPHERE_RVA: usize = 0x002E_E0F0;
const LOCAL_BUBBLE_SPHERE_ENTRY: [u8; 10] = [
    0x56, // push rsi
    0x57, // push rdi
    0x53, // push rbx
    0x48, 0x81, 0xEC, 0xE0, 0x00, 0x00, 0x00, // sub rsp, 0xE0
];
const LOCAL_BUBBLE_RATIO_GLOBAL_RVA: usize = 0x0849_C024;
// Retail CParaboloidShadow pick budget, in lamps (one byte).
const LOCAL_SHADOW_ROOM_RVA: usize = 0x06AD_D8F4;
const VIPT_LOCAL_SHADOW_CAP_DEFAULT: u8 = 10;
const VIPT_LOCAL_BUBBLE_SCALE_DEFAULT: f32 = 0.65;
static VIPT_LOCAL_SHADOW_CAP: AtomicU8 = AtomicU8::new(VIPT_LOCAL_SHADOW_CAP_DEFAULT);
static VIPT_LOCAL_SHADOWS_SET: AtomicBool = AtomicBool::new(false);
static VIPT_LOCAL_SHADOW_CAP_SET: AtomicBool = AtomicBool::new(false);
static LOCAL_ROOM_STOCK: AtomicU8 = AtomicU8::new(0);
static LOCAL_ROOM_ACTIVE: AtomicBool = AtomicBool::new(false);
static LOCAL_ROOM_WRITABLE: AtomicU8 = AtomicU8::new(0); // unchecked, writable, rejected
static LOCAL_ROOM_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// Retail build local-shadow Tier 3 -> Tier 2 demotion (`cmovne ecx, edx` at +0x01519270).
const LOCAL_NO_DEMOTE_RVA: usize = 0x0151_9270;
const LOCAL_NO_DEMOTE_STOCK: [u8; 3] = [0x0F, 0x45, 0xCA];
const LOCAL_NO_DEMOTE_NOP: [u8; 3] = [0x90, 0x90, 0x90];

// Retail build `ComputeLocalShadowTier(reserved: u32, score: f32, flags: u32, force: u8) -> u8`
// (+0x00117AB0).
const LOCAL_TIER_RVA: usize = 0x0011_7AB0;
const LOCAL_TIER_ENTRY: [u8; 10] = [
    0x41, 0x56, // push r14
    0x56, // push rsi
    0x57, // push rdi
    0x55, // push rbp
    0x53, // push rbx
    0x48, 0x83, 0xEC, 0x30, // sub rsp, 0x30
];

static CSM_BASE: AtomicUsize = AtomicUsize::new(0);
static CSM_PSSM_ORIG: AtomicUsize = AtomicUsize::new(0);
static CSM_LAMBDA_BITS: AtomicU32 = AtomicU32::new(0);
/// Whether [`CSM_LAMBDA_BITS`] is held to what the map's size pays for.
static CSM_LAMBDA_BOUNDED: AtomicBool = AtomicBool::new(false);
/// The size High has, and how much larger than the title's the map in use is (a float; nought: none was made yet).
static CSM_HIGH_RES: AtomicU32 = AtomicU32::new(CSM_HIGH_STOCK);
static CSM_GAIN_BITS: AtomicU32 = AtomicU32::new(0);
static CSM_RES_ORIG: AtomicUsize = AtomicUsize::new(0);
/// [`Frustum`] as a number.
static CSM_FRUSTUM: AtomicU8 = AtomicU8::new(Frustum::Stock as u8);
static CSM_LAST_STOCK_LAMBDA: AtomicU32 = AtomicU32::new(u32::MAX);
static CSM_LAST_ACTIVE_LAMBDA: AtomicU32 = AtomicU32::new(u32::MAX);
static CSM_LAST_C0_HALF_M: AtomicU32 = AtomicU32::new(u32::MAX);
static CSM_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static CSM_HALFRES_ORIG: AtomicUsize = AtomicUsize::new(0);
static CSM_HALFRES_BLOCKED: AtomicU64 = AtomicU64::new(0);
static VIPT_LOCAL_SHADOWS: AtomicBool = AtomicBool::new(true);
static VIPT_LOCAL_BUBBLE_SCALE_BITS: AtomicU32 = AtomicU32::new(VIPT_LOCAL_BUBBLE_SCALE_DEFAULT.to_bits());
static LOCAL_TIER_ORIG: AtomicUsize = AtomicUsize::new(0);
static LOCAL_TIER_BOOST_BITS: AtomicU32 = AtomicU32::new(0);
static LOCAL_TIER_BOOSTED: AtomicU64 = AtomicU64::new(0);
static LOCAL_BUBBLE_SPHERE_ORIG: AtomicUsize = AtomicUsize::new(0);
static LOCAL_BUBBLE_SCALE_BITS: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static LOCAL_BUBBLE_LAST_SCALE_BITS: AtomicU32 = AtomicU32::new(u32::MAX);

thread_local! {
    /// The bubble is being asked for by cascade 0, not by the lamps.
    static FOR_C0: Cell<bool> = const { Cell::new(false) };
}

/// Whether cascade 0 covers its whole part of the view instead of the title's small ball around the player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(u8)]
enum Frustum {
    #[default]
    Stock,
    /// Only where a larger map makes up for it.
    WhenLarger,
    Always,
}

impl Frustum {
    fn full(mode: u8, gain: f32) -> bool {
        mode == Frustum::Always as u8 || mode == Frustum::WhenLarger as u8 && gain > 1.0
    }
}

#[derive(Debug, Default, PartialEq)]
struct Plan {
    csm_res: Option<u32>,
    csm_lambda: Option<f32>,
    lambda_bounded: bool,
    no_halfres: bool,
    full_frustum: Frustum,
    local_res: Option<u32>,
    local_no_demote: bool,
    local_tier_boost: Option<f32>,
    local_bubble_scale: Option<f32>,
    vipt_local_shadows: bool,
    vipt_local_shadow_cap: u8,
    vipt_local_bubble_scale: f32,
}

impl Plan {
    #[cfg(test)]
    fn from_env(get: impl Fn(&str) -> Option<String>) -> Self {
        Self::with_settings(get, None, None)
    }

    fn with_settings(
        get: impl Fn(&str) -> Option<String>,
        saved_on: Option<bool>,
        saved_cap: Option<u8>,
    ) -> Self {
        let vipt_local_shadows = parse_bool(get("LARP_VIPT_LOCAL_SHADOWS").as_deref())
            .or(saved_on)
            .unwrap_or(true);
        let vipt_local_shadow_cap = parse_local_cap(get("LARP_VIPT_LOCAL_SHADOW_CAP").as_deref())
            .or(saved_cap)
            .unwrap_or(if vipt_local_shadows { VIPT_LOCAL_SHADOW_CAP_DEFAULT } else { 0 });
        let preset = parse_bool(get("LARP_SHADOW_FIX").as_deref()).unwrap_or(false);
        let keep_density = parse_bool(get("LARP_CSM_KEEP_DENSITY").as_deref()).unwrap_or(true);
        // (What the player names is taken as it is.)
        let named_lambda = parse_csm_lambda(get("LARP_CSM_LAMBDA").as_deref()).is_some();
        let full_frustum = match parse_bool(get("LARP_CSM_FULL_FRUSTUM").as_deref()) {
            Some(true) => Frustum::Always,
            Some(false) => Frustum::Stock,
            None if !preset => Frustum::Stock,
            None if keep_density => Frustum::WhenLarger,
            None => Frustum::Always,
        };
        Self {
            csm_res: resolve_opt(get("LARP_CSM_RES").as_deref(), parse_csm_res, preset.then_some(3072)),
            csm_lambda: resolve_opt(get("LARP_CSM_LAMBDA").as_deref(), parse_csm_lambda, preset.then_some(0.78)),
            lambda_bounded: preset && keep_density && !named_lambda,
            no_halfres: parse_bool(get("LARP_CSM_NO_HALFRES").as_deref()).unwrap_or(true),
            full_frustum,
            local_res: resolve_opt(get("LARP_LOCAL_RES").as_deref(), parse_local_shadow_res, preset.then_some(1024)),
            local_no_demote: parse_bool(get("LARP_LOCAL_NO_DEMOTE").as_deref()).unwrap_or(preset),
            local_tier_boost: resolve_opt(get("LARP_LOCAL_TIER_BOOST").as_deref(), parse_local_tier_boost, preset.then_some(2.5)),
            vipt_local_shadows,
            vipt_local_shadow_cap,
            vipt_local_bubble_scale: get("LARP_VIPT_LOCAL_BUBBLE_SCALE")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|scale| (0.15..=1.0).contains(scale))
                .unwrap_or(VIPT_LOCAL_BUBBLE_SCALE_DEFAULT),
            local_bubble_scale: resolve_opt(get("LARP_LOCAL_BUBBLE_SCALE").as_deref(), parse_local_bubble_scale, preset.then_some(2.50)),
        }
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.csm_res.is_none()
            && self.csm_lambda.is_none()
            && !self.no_halfres
            && self.full_frustum == Frustum::Stock
            && self.local_res.is_none()
            && !self.local_no_demote
            && self.local_tier_boost.is_none()
            && self.local_bubble_scale.is_none()
            && !self.vipt_local_shadows
    }
}

fn is_off_token(trimmed: &str) -> bool {
    matches!(trimmed.to_ascii_lowercase().as_str(), "0" | "off" | "stock" | "false" | "no")
}

fn resolve_opt<T, P: Fn(Option<&str>) -> Option<T>>(raw: Option<&str>, parse: P, default: Option<T>) -> Option<T> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => default,
        Some(trimmed) if is_off_token(trimmed) => None,
        Some(trimmed) => parse(Some(trimmed)).or(default),
    }
}

// SAFETY: hold LOCAL_ROOM_LOCK and supply the stable retail ROOM byte.
unsafe fn update_local_room(room: *mut u8, active: bool) {
    use windows::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_READWRITE,
        VirtualQuery,
    };

    let cap = VIPT_LOCAL_SHADOW_CAP.load(Ordering::Relaxed);
    let want_cap = active && cap > 0;
    if !want_cap {
        if LOCAL_ROOM_ACTIVE.swap(false, Ordering::AcqRel) {
            let stock = LOCAL_ROOM_STOCK.swap(0, Ordering::Relaxed);
            if stock != 0 {
                // SAFETY: only a validated writable byte can have a saved value.
                unsafe { room.write_volatile(stock) };
            }
        }
        return;
    }
    if !LOCAL_ROOM_ACTIVE.swap(true, Ordering::AcqRel) {
        if LOCAL_ROOM_WRITABLE.load(Ordering::Relaxed) == 0 {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            let size = size_of::<MEMORY_BASIC_INFORMATION>();
            // SAFETY: VirtualQuery writes only to the supplied local structure.
            let got = unsafe { VirtualQuery(Some(room.cast_const().cast()), &mut info, size) };
            let writable = got == size
                && info.State == MEM_COMMIT
                && info.Protect.0 & PAGE_GUARD.0 == 0
                && info.Protect.0 & (PAGE_READWRITE.0 | PAGE_EXECUTE_READWRITE.0) != 0;
            LOCAL_ROOM_WRITABLE.store(if writable { 1 } else { 2 }, Ordering::Relaxed);
        }
        if LOCAL_ROOM_WRITABLE.load(Ordering::Relaxed) == 1 {
            // SAFETY: committed retail data, checked above.
            let cur = unsafe { room.read_volatile() };
            if (1..=20).contains(&cur) {
                LOCAL_ROOM_STOCK.store(cur, Ordering::Relaxed);
                unsafe { room.write_volatile(cur.min(cap)) };
            }
        }
    } else {
        let stock = LOCAL_ROOM_STOCK.load(Ordering::Relaxed);
        // SAFETY: nonzero stock implies a validated capture on this activation.
        if (1..=20).contains(&stock) && unsafe { room.read_volatile() } != stock.min(cap) {
            unsafe { room.write_volatile(stock.min(cap)) };
        }
    }
}

pub(crate) fn parse_local_cap(value: Option<&str>) -> Option<u8> {
    let raw = value?.trim();
    if is_off_token(raw) {
        return Some(0);
    }
    raw.parse::<u8>().ok().filter(|cap| (1..=17).contains(cap))
}

pub(crate) fn ask_vipt_local_shadow_cap(cap: u8) {
    VIPT_LOCAL_SHADOW_CAP.store(cap.min(17), Ordering::Relaxed);
    VIPT_LOCAL_SHADOW_CAP_SET.store(true, Ordering::Release);
}

pub(crate) fn ask_vipt_local_shadows(on: bool) {
    VIPT_LOCAL_SHADOWS.store(on, Ordering::Relaxed);
    VIPT_LOCAL_SHADOWS_SET.store(true, Ordering::Release);
}

fn parse_bool(value: Option<&str>) -> Option<bool> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "stock" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn parse_csm_res(value: Option<&str>) -> Option<u32> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || is_off_token(trimmed) {
        return None;
    }
    match trimmed.parse::<u32>() {
        Ok(res) if (1024..=4096).contains(&res) && res.is_multiple_of(256) => Some(res),
        _ => {
            tracing::warn!("LARP_CSM_RES={trimmed}: expected a multiple of 256 in 1024..=4096 (e.g. 2560 or 3072); keeping default");
            None
        }
    }
}

fn parse_local_shadow_res(value: Option<&str>) -> Option<u32> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || is_off_token(trimmed) {
        return None;
    }
    match trimmed.parse::<u32>() {
        Ok(res) if (256..=1024).contains(&res) && res.is_multiple_of(128) => Some(res),
        _ => {
            tracing::warn!("LARP_LOCAL_RES={trimmed}: expected a multiple of 128 in 256..=1024 (e.g. 512, 768, or 1024); keeping default");
            None
        }
    }
}

fn parse_local_bubble_scale(value: Option<&str>) -> Option<f32> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || is_off_token(trimmed) {
        return None;
    }
    match trimmed.parse::<f32>() {
        Ok(scale) if scale.is_finite() && (1.0..=6.0).contains(&scale) => Some(scale),
        _ => {
            tracing::warn!("LARP_LOCAL_BUBBLE_SCALE={trimmed}: expected a float in 1.0..=6.0 (e.g. 2.5); keeping default");
            None
        }
    }
}

fn parse_local_tier_boost(value: Option<&str>) -> Option<f32> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || is_off_token(trimmed) {
        return None;
    }
    match trimmed.parse::<f32>() {
        Ok(boost) if boost.is_finite() && (1.0..=10.0).contains(&boost) => Some(boost),
        _ => {
            tracing::warn!("LARP_LOCAL_TIER_BOOST={trimmed}: expected a float in 1.0..=10.0 (e.g. 2.5); keeping default");
            None
        }
    }
}

fn parse_csm_lambda(value: Option<&str>) -> Option<f32> {
    let trimmed = value?.trim();
    if trimmed.is_empty() || is_off_token(trimmed) {
        return None;
    }
    match trimmed.parse::<f32>() {
        Ok(lambda) if lambda.is_finite() && (0.10..=0.99).contains(&lambda) => Some(lambda),
        _ => {
            tracing::warn!("LARP_CSM_LAMBDA={trimmed}: expected a float in 0.10..=0.99 (stock is 0.90, e.g. 0.78); keeping default");
            None
        }
    }
}

/// How much larger than the title's own the map of `quality` is. (Only High's is changed.)
fn gain_of(quality: u32, high: u32) -> f32 {
    if quality == CSM_HIGH { high as f32 / CSM_HIGH_STOCK as f32 } else { 1.0 }
}

fn gain() -> f32 {
    f32::from_bits(CSM_GAIN_BITS.load(Ordering::Relaxed))
}

/// The lambda for the title's `stock` where `target` is asked for.
///
/// The title moves each split `s` it has to `s + lambda * (log(s) - s)`, `log(s)` being far smaller: the end of a cascade, and with it the size of
/// its texels, goes about as `1 - lambda`. So with `1 - lambda` at most `gain` times the title's, on a map `gain` times as large, no cascade has
/// larger texels than the title's.
fn lambda_for(stock: f32, target: f32, bounded: bool, gain: f32) -> f32 {
    if !(stock > 0.0 && (0.10..=0.99).contains(&target)) {
        return stock;
    }
    if !bounded {
        return target;
    }
    if gain > 1.0 { target.max(1.0 - gain * (1.0 - stock)) } else { stock }
}

extern "system" fn csm_res_detour(out: *mut [u32; 2], quality: u32, clamp: u32, half: u8, out_bias: *mut u32) {
    type Original = extern "system" fn(*mut [u32; 2], u32, u32, u8, *mut u32);
    // SAFETY: `install` stored the trampoline with this exact Win64 ABI (`rcx, edx, r8d, r9b, [rsp+0x28]`).
    let original: Original = unsafe { std::mem::transmute(CSM_RES_ORIG.load(Ordering::Acquire)) };
    original(out, quality, clamp, half, out_bias);
    if half == 0 && !out_bias.is_null() {
        let gain = gain_of(quality, CSM_HIGH_RES.load(Ordering::Relaxed));
        if CSM_GAIN_BITS.swap(gain.to_bits(), Ordering::Relaxed) != gain.to_bits() {
            tracing::info!(quality, gain, "csm_tuning: the sun's shadow map is made (0x01CE8BB0)");
        }
    }
}

/// Before the title asks for the bubble for cascade 0.
unsafe extern "C" fn c0_asks(_: *mut larp_loader::callhook::Regs) {
    FOR_C0.set(true);
}

/// In how many frames the title wanted the small map and did not get it.
pub(crate) fn half_wanted() -> u64 {
    CSM_HALFRES_BLOCKED.load(Ordering::Relaxed)
}

extern "system" fn csm_no_halfres_detour(mgr: *const c_void) -> u8 {
    static VIPT_CSM_HALFRES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static VIPT_HALF_LOGGED: AtomicBool = AtomicBool::new(false);
    let vipt_half = *VIPT_CSM_HALFRES.get_or_init(|| {
        std::env::var("LARP_VIPT_CSM_HALFRES")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    });
    if vipt_half && crate::render::vipt::runs() && !crate::render::vipt::split() {
        if !VIPT_HALF_LOGGED.swap(true, Ordering::Relaxed) {
            tracing::info!("csm_tuning: native PT active -> switching CSM to half-res (0x03282450 -> 1, LARP_VIPT_CSM_HALFRES=0 to disable)");
        }
        return 1;
    }
    type Original = extern "system" fn(*const c_void) -> u8;
    // SAFETY: `install` stored the trampoline with this exact Win64 ABI (`rcx -> al`).
    let original: Original = unsafe { std::mem::transmute(CSM_HALFRES_ORIG.load(Ordering::Acquire)) };
    let stock = original(mgr);
    if stock != 0 {
        let count = CSM_HALFRES_BLOCKED.fetch_add(1, Ordering::Relaxed) + 1;
        if count == 1 || count == 60 || count.is_multiple_of(600) {
            tracing::info!(
                blocked_frames = count,
                "csm_tuning: blocked dynamic half-res CSM shadow fallback (0x03282450)"
            );
        }
    }
    0
}

fn vipt_local_active() -> bool {
    VIPT_LOCAL_SHADOWS.load(Ordering::Relaxed)
        && crate::render::vipt::on()
        && crate::render::vipt::runs()
        && !crate::render::vipt::split()
}

fn bubble_scale(active: bool, vipt: f32, normal: f32) -> f32 {
    if active { vipt } else { normal }
}

fn vipt_tier(tier: u8, force: u8) -> u8 {
    // The retail atlas has no tier-0 maps.
    if force != 0 { tier.min(2) } else { tier.min(1) }
}

/// Restore local shadows even when daylight skips the next lamp sphere.
pub(crate) fn sync_vipt_state() {
    sync_local_shadows();
}

fn sync_local_shadows() -> (f32, bool) {
    let base = CSM_BASE.load(Ordering::Acquire);
    if base == 0 {
        return (1.0, false);
    }
    // Serialize the state snapshot and both writes with overlapping lamp views and toggles.
    let _guard = LOCAL_ROOM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let active = vipt_local_active();
    // SAFETY: only the guarded retail hook publishes this module base.
    unsafe { update_local_room((base + LOCAL_SHADOW_ROOM_RVA) as *mut u8, active) };
    let effective = bubble_scale(
        active,
        f32::from_bits(VIPT_LOCAL_BUBBLE_SCALE_BITS.load(Ordering::Relaxed)),
        f32::from_bits(LOCAL_BUBBLE_SCALE_BITS.load(Ordering::Relaxed)),
    );
    let changed = LOCAL_BUBBLE_LAST_SCALE_BITS.swap(effective.to_bits(), Ordering::Relaxed) != effective.to_bits();
    if changed {
        // SAFETY: the verified title's writable keep-alive ratio.
        unsafe { std::ptr::write_unaligned((base + LOCAL_BUBBLE_RATIO_GLOBAL_RVA) as *mut f32, 2.25 * effective) };
    }
    (effective, changed)
}

extern "system" fn local_bubble_sphere_detour(out_sphere: *mut [f32; 4], arg1: f32, arg2: f32) -> u8 {
    type Original = extern "system" fn(*mut [f32; 4], f32, f32) -> u8;
    // SAFETY: `install` stored the trampoline with this exact Win64 ABI (`rcx, xmm1, xmm2 -> al`).
    let original: Original = unsafe { std::mem::transmute(LOCAL_BUBBLE_SPHERE_ORIG.load(Ordering::Acquire)) };
    if FOR_C0.replace(false) {
        // (The scale is for the lamps: cascade 0 over a ball that much larger would be blocky.)
        return if Frustum::full(CSM_FRUSTUM.load(Ordering::Relaxed), gain()) { 0 } else { original(out_sphere, arg1, arg2) };
    }
    let ok = original(out_sphere, arg1, arg2);
    let (effective, changed) = sync_local_shadows();
    if ok != 0 && !out_sphere.is_null() {
        // SAFETY: `out_sphere` is the title's live 16-byte aligned sphere `(x, y, z, radius)`.
        let sphere = unsafe { &mut *out_sphere };
        let stock_r = sphere[3];
        if effective > 0.0 && (effective - 1.0).abs() > 1e-4 && stock_r > 0.0 && stock_r.is_finite() {
            sphere[3] = stock_r * effective;
        }
        if changed && stock_r > 0.0 && stock_r.is_finite() {
            tracing::info!(
                stock_radius = stock_r,
                scaled_radius = sphere[3],
                scale = effective,
                ratio = 2.25f32 * effective,
                "csm_tuning: local shadow bubble sphere radius updated (0x002EE0F0)"
            );
        }
    }
    ok
}

extern "system" fn local_tier_detour(reserved: u32, score: f32, flags: u32, force: u8) -> u8 {
    type Original = extern "system" fn(u32, f32, u32, u8) -> u8;
    // SAFETY: `install` stored the trampoline with this exact Win64 ABI (`ecx, xmm1, r8d, r9b -> al`).
    let original: Original = unsafe { std::mem::transmute(LOCAL_TIER_ORIG.load(Ordering::Acquire)) };
    if vipt_local_active() {
        return vipt_tier(original(reserved, score * 0.25, flags, force), force);
    }
    let boost = f32::from_bits(LOCAL_TIER_BOOST_BITS.load(Ordering::Relaxed));
    let boosted = if score > 0.0 { score * boost } else { score };
    let tier = original(reserved, boosted, flags, force);
    if score > 0.0 && score <= 0.75 && boosted > 0.75 && tier == 3 {
        let count = LOCAL_TIER_BOOSTED.fetch_add(1, Ordering::Relaxed) + 1;
        if count == 1 || count == 120 || count.is_multiple_of(3600) {
            tracing::info!(
                boosted_lights = count,
                stock_score = score,
                boosted_score = boosted,
                "csm_tuning: promoted local shadow light to Tier 3 (0x00117AB0)"
            );
        }
    }
    tier
}

extern "system" fn csm_pssm_detour(stock_lambda: f32) {
    type Original = extern "system" fn(f32);
    // SAFETY: `install` stored the trampoline with this exact Win64 ABI (`xmm0: f32 -> void`).
    let original: Original = unsafe { std::mem::transmute(CSM_PSSM_ORIG.load(Ordering::Acquire)) };
    let target = f32::from_bits(CSM_LAMBDA_BITS.load(Ordering::Relaxed));
    let active_lambda = lambda_for(stock_lambda, target, CSM_LAMBDA_BOUNDED.load(Ordering::Relaxed), gain());
    original(active_lambda);
    let base = CSM_BASE.load(Ordering::Acquire);
    if base != 0 {
        // SAFETY: `CSM_SPLITS_RVA` holds the five live `f32` cascade splits written by `original`.
        let splits: [f32; 5] = unsafe { std::ptr::read_unaligned((base + CSM_SPLITS_RVA) as *const [f32; 5]) };
        let c0_bucket = (splits[1].max(0.0) * 2.0) as u32;
        let prev_lambda = CSM_LAST_STOCK_LAMBDA.swap(stock_lambda.to_bits(), Ordering::Relaxed);
        let prev_active = CSM_LAST_ACTIVE_LAMBDA.swap(active_lambda.to_bits(), Ordering::Relaxed);
        let prev_c0 = CSM_LAST_C0_HALF_M.swap(c0_bucket, Ordering::Relaxed);
        if (prev_lambda != stock_lambda.to_bits()
            || prev_active != active_lambda.to_bits()
            || prev_c0 != c0_bucket)
            && CSM_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 64
        {
            tracing::info!(
                stock_lambda,
                active_lambda,
                near = splits[0],
                c0 = splits[1],
                c1 = splits[2],
                c2 = splits[3],
                c3 = splits[4],
                "csm_tuning: CSM cascade splits updated"
            );
        }
    }
}

/// Applies sun (CSM) and nighttime local-light shadow tuning before the title starts.
pub(super) fn install(blake3_hex: &str, base: usize) {
    if blake3_hex != RETAIL_BUILD || base == 0 {
        return;
    }
    // Valid environment overrides take precedence over previously loaded F1 settings.
    let saved_on = VIPT_LOCAL_SHADOWS_SET.load(Ordering::Acquire)
        .then(|| VIPT_LOCAL_SHADOWS.load(Ordering::Relaxed));
    let saved_cap = VIPT_LOCAL_SHADOW_CAP_SET.load(Ordering::Acquire)
        .then(|| VIPT_LOCAL_SHADOW_CAP.load(Ordering::Relaxed));
    let cap_env = std::env::var("LARP_VIPT_LOCAL_SHADOW_CAP").ok();
    let plan = Plan::with_settings(
        |key| match key {
            "LARP_VIPT_LOCAL_SHADOW_CAP" => cap_env.clone(),
            _ => std::env::var(key).ok(),
        },
        saved_on,
        saved_cap,
    );
    CSM_BASE.store(base, Ordering::Release);

    if let Some(res) = plan.csm_res {
        let mut patched = CSM_RES_TABLE_STOCK;
        patched[8..12].copy_from_slice(&res.to_le_bytes());
        // SAFETY: verified 16-byte `.rdata` table on `RETAIL_BUILD`, before title start.
        match unsafe { larp_loader::patch(base + CSM_RES_TABLE_RVA, &CSM_RES_TABLE_STOCK, &patched) } {
            Ok(()) => {
                CSM_HIGH_RES.store(res, Ordering::Release);
                tracing::info!("csm_tuning: CSM high resolution patched: 2048 -> {res} ({res}x{})", res * 4);
            }
            Err(error) => tracing::warn!(%error, "csm_tuning: could not patch CSM resolution table"),
        }
    }

    if plan.lambda_bounded || plan.full_frustum == Frustum::WhenLarger {
        // SAFETY: verified 7-byte prologue at `+0x01CE8BB0` with no RIP-relative operands.
        if let Err(error) =
            unsafe { larp_loader::detour(base + CSM_RES_RVA, &CSM_RES_ENTRY, &[], csm_res_detour as *const () as usize, &CSM_RES_ORIG) }
        {
            tracing::warn!(%error, "csm_tuning: the size of the sun's shadow map is not known; its cascades stay the title's");
        }
    }

    if let Some(lambda) = plan.csm_lambda {
        CSM_LAMBDA_BOUNDED.store(plan.lambda_bounded, Ordering::Release);
        CSM_LAMBDA_BITS.store(lambda.to_bits(), Ordering::Release);
        // SAFETY: verified 12-byte prologue at `+0x00CC1690` with no RIP-relative operands.
        match unsafe {
            larp_loader::detour(
                base + CSM_PSSM_RVA,
                &CSM_PSSM_ENTRY,
                &[],
                csm_pssm_detour as *const () as usize,
                &CSM_PSSM_ORIG,
            )
        } {
            Ok(()) => tracing::info!(lambda, "csm_tuning: CSM PSSM lambda detour installed (0x00CC1690)"),
            Err(error) => tracing::warn!(%error, "csm_tuning: could not install CSM PSSM lambda detour"),
        }
    }

    if plan.no_halfres {
        // SAFETY: verified 6-byte prologue at `+0x03282450` with no RIP-relative operands.
        match unsafe {
            larp_loader::detour(
                base + CSM_HALFRES_RVA,
                &CSM_HALFRES_ENTRY,
                &[],
                csm_no_halfres_detour as *const () as usize,
                &CSM_HALFRES_ORIG,
            )
        } {
            Ok(()) => tracing::info!("csm_tuning: CSM dynamic half-res fallback disabled (0x03282450)"),
            Err(error) => tracing::warn!(%error, "csm_tuning: could not install CSM no-halfres detour"),
        }
    }

    if plan.local_no_demote {
        // SAFETY: verified 3-byte `cmovne ecx, edx` at `+0x01519270`.
        match unsafe { larp_loader::patch(base + LOCAL_NO_DEMOTE_RVA, &LOCAL_NO_DEMOTE_STOCK, &LOCAL_NO_DEMOTE_NOP) } {
            Ok(()) => tracing::info!("csm_tuning: local shadow Tier 3 -> Tier 2 bubble demotion disabled (0x01519270)"),
            Err(error) => tracing::warn!(%error, "csm_tuning: could not patch local shadow Tier 3 demotion"),
        }
    }

    VIPT_LOCAL_SHADOWS.store(plan.vipt_local_shadows, Ordering::Release);
    // An implicit zero while disabled must not erase the default for a later F1 enable.
    if plan.vipt_local_shadows || saved_cap.is_some() || parse_local_cap(cap_env.as_deref()).is_some() {
        VIPT_LOCAL_SHADOW_CAP.store(plan.vipt_local_shadow_cap, Ordering::Release);
    }
    VIPT_LOCAL_BUBBLE_SCALE_BITS.store(plan.vipt_local_bubble_scale.to_bits(), Ordering::Release);
    {
        let boost = plan.local_tier_boost.unwrap_or(1.0);
        LOCAL_TIER_BOOST_BITS.store(boost.to_bits(), Ordering::Release);
        // SAFETY: verified 10-byte prologue at `+0x00117AB0` with no RIP-relative operands.
        match unsafe {
            larp_loader::detour(
                base + LOCAL_TIER_RVA,
                &LOCAL_TIER_ENTRY,
                &[],
                local_tier_detour as *const () as usize,
                &LOCAL_TIER_ORIG,
            )
        } {
            Ok(()) => tracing::info!(boost, vipt = plan.vipt_local_shadows, "csm_tuning: local shadow tier detour installed (0x00117AB0)"),
            Err(error) => tracing::warn!(%error, "csm_tuning: could not install local shadow tier boost detour"),
        }
    }

    install_bubble(base, &plan);

    if let Some(lres) = plan.local_res {
        let mut patched = LOCAL_RES_TABLE_STOCK;
        patched[4..8].copy_from_slice(&lres.to_le_bytes());
        patched[8..12].copy_from_slice(&lres.to_le_bytes());
        // SAFETY: verified 16-byte `.rdata` table at `+0x063DEF88`, before title start.
        match unsafe { larp_loader::patch(base + LOCAL_RES_TABLE_RVA, &LOCAL_RES_TABLE_STOCK, &patched) } {
            Ok(()) => tracing::info!(
                "csm_tuning: local shadow medium/high base resolution patched: 512 -> {lres} (tiers: {}/{lres}/{}/{})",
                lres * 2,
                lres / 2,
                lres / 4
            ),
            Err(error) => tracing::warn!(%error, "csm_tuning: could not patch local shadow resolution table"),
        }
    }
}

/// The bubble has two uses: the lamps' shadows, and cascade 0. The call for the latter is marked first, so that neither is taken for the other.
fn install_bubble(base: usize, plan: &Plan) {
    // SAFETY: the title's `call 0x002EE0F0` at `+0x0098142E`, before it starts; checked by `redirect_call`.
    if let Err(error) = unsafe { larp_loader::callhook::redirect_call(base + CSM_TIGHT_C0_CALL_RVA, base + LOCAL_BUBBLE_SPHERE_RVA, c0_asks) } {
        tracing::warn!(%error, "csm_tuning: could not mark cascade 0's call for the bubble; the bubble stays the title's");
        return;
    }
    CSM_FRUSTUM.store(plan.full_frustum as u8, Ordering::Release);
    let scale = plan.local_bubble_scale;
    LOCAL_BUBBLE_SCALE_BITS.store(scale.unwrap_or(1.0).to_bits(), Ordering::Release);
    // SAFETY: verified 10-byte prologue at `+0x002EE0F0` with no RIP-relative operands.
    match unsafe {
        larp_loader::detour(
            base + LOCAL_BUBBLE_SPHERE_RVA,
            &LOCAL_BUBBLE_SPHERE_ENTRY,
            &[],
            local_bubble_sphere_detour as *const () as usize,
            &LOCAL_BUBBLE_SPHERE_ORIG,
        )
    } {
        Ok(()) => tracing::info!(?scale, cascade_0 = ?plan.full_frustum, "csm_tuning: shadow bubble sphere detour installed (0x002EE0F0)"),
        Err(error) => tracing::warn!(%error, "csm_tuning: could not install shadow bubble detour"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_shadow_cap_env() {
        for (raw, expected) in [
            ("", 10), ("  ", 10), ("0", 0), ("Off", 0), ("false", 0), ("no", 0),
            (" stock ", 0), ("1", 1), (" 17 ", 17), ("18", 10), ("-1", 10), ("256", 10),
        ] {
            let plan = Plan::from_env(|k| (k == "LARP_VIPT_LOCAL_SHADOW_CAP").then(|| raw.into()));
            assert_eq!(plan.vipt_local_shadow_cap, expected, "{raw:?}");
        }
        let off = Plan::from_env(|k| (k == "LARP_VIPT_LOCAL_SHADOWS").then(|| "off".into()));
        assert_eq!(off.vipt_local_shadow_cap, 0);
        let saved = Plan::with_settings(|_| None, Some(false), Some(6));
        assert_eq!((saved.vipt_local_shadows, saved.vipt_local_shadow_cap), (false, 6));
        let forced = Plan::with_settings(
            |k| match k {
                "LARP_VIPT_LOCAL_SHADOWS" => Some("on".into()),
                "LARP_VIPT_LOCAL_SHADOW_CAP" => Some("stock".into()),
                _ => None,
            },
            Some(false),
            Some(6),
        );
        assert_eq!((forced.vipt_local_shadows, forced.vipt_local_shadow_cap), (true, 0));
    }

    #[test]
    fn local_shadow_requests_and_room_edges() {
        let on = VIPT_LOCAL_SHADOWS.load(Ordering::Relaxed);
        let cap = VIPT_LOCAL_SHADOW_CAP.load(Ordering::Relaxed);
        let on_set = VIPT_LOCAL_SHADOWS_SET.load(Ordering::Relaxed);
        let cap_set = VIPT_LOCAL_SHADOW_CAP_SET.load(Ordering::Relaxed);
        let writable = LOCAL_ROOM_WRITABLE.swap(0, Ordering::Relaxed);
        ask_vipt_local_shadows(false);
        assert!(VIPT_LOCAL_SHADOWS_SET.load(Ordering::Acquire));
        assert!(!VIPT_LOCAL_SHADOWS.load(Ordering::Relaxed));
        ask_vipt_local_shadows(true);
        assert!(VIPT_LOCAL_SHADOWS.load(Ordering::Relaxed));
        ask_vipt_local_shadow_cap(8);
        assert!(VIPT_LOCAL_SHADOW_CAP_SET.load(Ordering::Acquire));
        let _guard = LOCAL_ROOM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut room = 14u8;
        // SAFETY: stand-in writable byte lives through every activation and restore.
        unsafe {
            update_local_room(&mut room, true);
            assert_eq!(room, 8);
            ask_vipt_local_shadow_cap(255);
            assert_eq!(VIPT_LOCAL_SHADOW_CAP.load(Ordering::Relaxed), 17);
            update_local_room(&mut room, true);
            assert_eq!(room, 14);
            ask_vipt_local_shadow_cap(4);
            update_local_room(&mut room, true);
            assert_eq!(room, 4);
            ask_vipt_local_shadow_cap(0);
            update_local_room(&mut room, true);
            assert_eq!(room, 14);
            room = 21;
            ask_vipt_local_shadow_cap(8);
            update_local_room(&mut room, true);
            update_local_room(&mut room, false);
            assert_eq!(room, 21);
        }
        LOCAL_ROOM_WRITABLE.store(writable, Ordering::Relaxed);
        VIPT_LOCAL_SHADOWS.store(on, Ordering::Relaxed);
        VIPT_LOCAL_SHADOW_CAP.store(cap, Ordering::Relaxed);
        VIPT_LOCAL_SHADOWS_SET.store(on_set, Ordering::Release);
        VIPT_LOCAL_SHADOW_CAP_SET.store(cap_set, Ordering::Release);
    }

    #[test]
    fn env_parsers_validate_bounds() {
        assert_eq!(parse_csm_res(None), None);
        assert_eq!(parse_csm_res(Some("off")), None);
        assert_eq!(parse_csm_res(Some("2560")), Some(2560));
        assert_eq!(parse_csm_res(Some("3072")), Some(3072));
        assert_eq!(parse_csm_res(Some("3000")), None);
        assert_eq!(parse_csm_res(Some("8192")), None);

        assert_eq!(parse_local_shadow_res(None), None);
        assert_eq!(parse_local_shadow_res(Some("off")), None);
        assert_eq!(parse_local_shadow_res(Some("512")), Some(512));
        assert_eq!(parse_local_shadow_res(Some("768")), Some(768));
        assert_eq!(parse_local_shadow_res(Some("1024")), Some(1024));
        assert_eq!(parse_local_shadow_res(Some("600")), None);
        assert_eq!(parse_local_shadow_res(Some("2048")), None);

        assert_eq!(parse_local_tier_boost(None), None);
        assert_eq!(parse_local_tier_boost(Some("off")), None);
        assert_eq!(parse_local_tier_boost(Some("2.5")), Some(2.5));
        assert_eq!(parse_local_tier_boost(Some("0.5")), None);
        assert_eq!(parse_local_tier_boost(Some("20.0")), None);

        assert_eq!(parse_csm_lambda(None), None);
        assert_eq!(parse_csm_lambda(Some("stock")), None);
        assert_eq!(parse_csm_lambda(Some("0.78")), Some(0.78));
        assert_eq!(parse_csm_lambda(Some("0.01")), None);
        assert_eq!(parse_csm_lambda(Some("1.20")), None);
    }

    #[test]
    fn default_hooks_and_vipt_local_overrides() {
        assert_eq!(Plan::from_env(|_| None), Plan { no_halfres: true, vipt_local_shadows: true, vipt_local_shadow_cap: 10, vipt_local_bubble_scale: 0.65, ..Plan::default() });
        for off in ["0", "off"] {
            assert!(Plan::from_env(|k| matches!(k, "LARP_CSM_NO_HALFRES" | "LARP_VIPT_LOCAL_SHADOWS").then(|| off.to_owned())).is_empty());
        }
    }

    #[test]
    fn vipt_bubble_and_tiers_follow_the_active_renderer() {
        for (raw, expected) in [("0.15", 0.15), ("1", 1.0), ("0.6", 0.6), ("0.14", 0.65), ("1.1", 0.65), ("NaN", 0.65)] {
            let plan = Plan::from_env(|k| (k == "LARP_VIPT_LOCAL_BUBBLE_SCALE").then(|| raw.to_owned()));
            assert_eq!(plan.vipt_local_bubble_scale, expected);
            assert_eq!(bubble_scale(true, plan.vipt_local_bubble_scale, 2.5), expected);
            assert_eq!(bubble_scale(false, plan.vipt_local_bubble_scale, 2.5), 2.5);
        }
        assert_eq!(bubble_scale(false, 0.4, 1.0), 1.0);
        for force in [0, 1, 255] {
            assert_eq!([1, 2, 3].map(|tier| vipt_tier(tier, force)), if force == 0 { [1, 1, 1] } else { [1, 2, 2] });
        }
    }

    /// The splits the title makes (`+0x00CC1690`) from those it had.
    fn splits(lambda: f32, before: [f32; 4]) -> [f32; 4] {
        let (near, far) = (0.05f32, before[3]);
        before.map(|s| s - lambda * (s - near * (far / near).powf((s - near) / (far - near))))
    }

    #[test]
    fn the_preset_makes_no_cascade_coarser_than_the_title_s() {
        // As they were in a player's log: 11.76, 27.45, 62.4 and 180.8 m with 0.78.
        let before = [51.6, 104.55, 146.8, 180.8];
        for (is, was) in splits(0.78, before).into_iter().zip([11.76, 27.45, 62.4, 180.8]) {
            assert!((is - was).abs() < 0.5, "{is} {was}");
        }
        let worst = |stock, lambda, gain: f32| {
            let pairs = splits(lambda, before).into_iter().zip(splits(stock, before));
            pairs.map(|(ours, title)| ours / title / gain).fold(0.0, f32::max)
        };
        // What it did: texels a third larger at High, and twice as large at Ultra.
        assert!(worst(0.894, 0.78, 1.5) > 1.3 && worst(0.894, 0.78, 1.0) > 1.9);
        for stock in [0.6, 0.78, 0.85, 0.894, 0.95] {
            for quality in 0..4 {
                let gain = gain_of(quality, 3072);
                let lambda = lambda_for(stock, 0.78, true, gain);
                assert!(worst(stock, lambda, gain) <= 1.0001, "{stock} {quality} {lambda}");
                assert!(quality == CSM_HIGH || lambda == stock);
            }
        }
        assert!((lambda_for(0.894, 0.78, true, 1.5) - 0.841).abs() < 1e-4);
        // Named by the player, or the title without a lambda, or no map made yet.
        assert_eq!([lambda_for(0.894, 0.78, false, 1.0), lambda_for(0.0, 0.78, true, 1.5), lambda_for(0.894, 0.78, true, 0.0)], [0.78, 0.0, 0.894]);
    }

    #[test]
    fn cascade_0_is_wide_only_where_the_map_is_larger() {
        let full = |mode: Frustum| [0.0, 1.0, 1.5].map(|gain| Frustum::full(mode as u8, gain));
        assert_eq!(full(Frustum::Stock), [false; 3]);
        assert_eq!(full(Frustum::WhenLarger), [false, false, true]);
        assert_eq!(full(Frustum::Always), [true; 3]);
    }

    #[test]
    fn preset_on_allows_per_knob_overrides() {

        let preset = Plan::from_env(|k| (k == "LARP_SHADOW_FIX").then(|| "1".to_owned()));
        assert_eq!(
            preset,
            Plan {
                csm_res: Some(3072),
                csm_lambda: Some(0.78),
                lambda_bounded: true,
                no_halfres: true,
                full_frustum: Frustum::WhenLarger,
                local_res: Some(1024),
                local_no_demote: true,
                local_tier_boost: Some(2.5),
                local_bubble_scale: Some(2.50),
                vipt_local_shadows: true,
                vipt_local_shadow_cap: 10,
                vipt_local_bubble_scale: 0.65,
            }
        );

        let overridden = Plan::from_env(|k| match k {
            "LARP_SHADOW_FIX" => Some("1".to_owned()),
            "LARP_CSM_RES" => Some("2560".to_owned()),
            "LARP_LOCAL_RES" => Some("off".to_owned()),
            "LARP_CSM_FULL_FRUSTUM" => Some("0".to_owned()),
            _ => None,
        });
        assert_eq!(overridden.csm_res, Some(2560));
        assert_eq!(overridden.local_res, None);
        assert_eq!(overridden.full_frustum, Frustum::Stock);
        assert!(overridden.no_halfres);

        let with = |key: &'static str, value: &'static str| {
            Plan::from_env(move |k| (k == "LARP_SHADOW_FIX").then_some("1").or((k == key).then_some(value)).map(str::to_owned))
        };
        let before = with("LARP_CSM_KEEP_DENSITY", "0");
        assert_eq!((before.lambda_bounded, before.full_frustum), (false, Frustum::Always));
        let named = with("LARP_CSM_LAMBDA", "0.7");
        assert_eq!((named.csm_lambda, named.lambda_bounded), (Some(0.7), false));
    }
}
