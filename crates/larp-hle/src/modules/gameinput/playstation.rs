// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
//! PlayStation pads read straight from HID: the PS4's DualShock 4 (both
//! revisions and Sony's wireless adapter) and the PS5's DualSense and
//! DualSense Edge. They are not XInput devices, so without a remapper (Steam
//! Input, DS4Windows) XInput never lists them. Reports can be USB or
//! Bluetooth. A scan thread looks for new pads every [`SCAN`]; each pad has a
//! reader thread that keeps its latest state until the pad goes away, and
//! sends the pad the motor speeds the title last asked for. Auto samples
//! HID beside host pads. New HID button and trigger presses wait up to
//! two polls for a host translation. Sticks and a lone HID pad stay live.
//!
//! Unset, `LARP_DS_TRIGGERS` defaults to on when a PlayStation controller is
//! detected (forwarding the title's PS5 adaptive-trigger effects, R2
//! vehicle notch and PS5 rumble curve); set `0` to turn them off.
//!
//! The DualShock 4 reading and the rumble reports (both pads, with the CRC
//! that Bluetooth output reports carry) are ported from
//! FrancescoGelosoEterea/VIscosity, commit d8db7a0 (`gameinput/hid.rs`, by
//! marquezini), GPL-3.0 like this crate. Its report layouts are the ones
//! Linux's `hid-playstation` and `hid-sony` drivers read and write. This
//! reader opens Sony's pads only; other HID pads are [`super::generic`]'s.

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y, xbox_led,
};

#[cfg(any(windows,test))]
mod motion_report;

const SONY: u16 = 0x054C;
/// The DualShock 4 wireless adapter: a USB device that sends the USB
/// reports of the pad paired with it, and reports while no pad is.
const DONGLE: u16 = 0x0BA0;

/// The pads we read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    /// The pad with this vendor and product id, `None` for anything else.
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            // Both revisions, and the wireless adapter.
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),
            // DualSense and DualSense Edge.
            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    /// The calibration feature report: asking for it switches a pad on
    /// Bluetooth from its short reports to the full ones.
    #[cfg(windows)]
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    /// The feature report with the pad's Bluetooth address at 1..7: the
    /// DualSense's on both transports, the DualShock 4's over USB only.
    #[cfg(windows)]
    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    #[cfg(windows)]
    fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

/// One DualSense adaptive-trigger effect: the eleven bytes Sony's output
/// report carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The latest effect on each trigger. Zero mode means no active effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Real adaptive-trigger & lightbar presets as the title's PlayStation version sets them
/// (its control settings), for the 1.0.2.1 build.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone `Strength` curves (`0` = disabled, `1..=8` = resistance level).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    /// Lightbar RGB colors from `<Category>lightEffects</Category>`.
    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

/// `LARP_DS_TRIGGERS` parsed setting (whitespace-trimmed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriggerSetting {
    Off,
    Auto,
    ForceOn,
    Test,
    Demo,
}

fn parse_trigger_setting(raw: Option<&str>) -> TriggerSetting {
    let Some(val) = raw.map(str::trim) else {
        return TriggerSetting::Auto;
    };
    if val.is_empty() {
        return TriggerSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return TriggerSetting::Off;
    }
    match val {
        "1" => TriggerSetting::ForceOn,
        "2" => TriggerSetting::Test,
        "3" => TriggerSetting::Demo,
        _ if val.eq_ignore_ascii_case("on")
            || val.eq_ignore_ascii_case("true")
            || val.eq_ignore_ascii_case("yes") =>
        {
            TriggerSetting::ForceOn
        }
        _ => TriggerSetting::Auto,
    }
}

fn trigger_setting() -> TriggerSetting {
    static SETTING: std::sync::LazyLock<TriggerSetting> = std::sync::LazyLock::new(|| {
        parse_trigger_setting(std::env::var("LARP_DS_TRIGGERS").ok().as_deref())
    });
    *SETTING
}

/// Trimmed boolean flag parser (`1`/`on`/`true`/`yes`).
pub(super) fn parse_flag(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "1"
            || v.eq_ignore_ascii_case("on")
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
    })
}

pub(super) fn env_flag(name: &str) -> bool {
    parse_flag(std::env::var(name).ok().as_deref())
}

/// Whether a PlayStation pad is currently connected (initialized from
/// [`present`] at startup and updated dynamically by the HID scan/reader
/// threads when pads connect or disconnect after launch).
static CONNECTED_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set when the process is exiting so every open pad sends a trigger release
/// (`0x05`) and motor stop `(0, 0)` before termination.
static RELEASING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the startup trigger/notch/rumble hooks should be placed (active
/// immediately if a pad is present or forced on, otherwise in standby until a
/// PlayStation pad connects). `false` when `LARP_DS_TRIGGERS=0`, or in auto
/// mode when `LARP_DUALSENSE=0`.
pub(super) fn hooks_enabled() -> bool {
    match trigger_setting() {
        TriggerSetting::Off => false,
        TriggerSetting::ForceOn | TriggerSetting::Test | TriggerSetting::Demo => true,
        TriggerSetting::Auto => {
            #[cfg(windows)]
            {
                mode() != Mode::Off
            }
            #[cfg(not(windows))]
            {
                false
            }
        }
    }
}

/// `LARP_DS_TRIGGERS=0`: disable adaptive triggers, R2 notch and PS5 rumble curve.
/// `LARP_DS_TRIGGERS=1`: forward the title's DualSense effects & trigger rumble (default when a PlayStation controller is connected, including pads connected after launch).
/// `LARP_DS_TRIGGERS=2`: fixed strong feedback test on both triggers.
/// `LARP_DS_TRIGGERS=3`: the title's PlayStation preset demo (left = brake curve, right = rifle break).
pub(super) fn enabled() -> bool {
    use std::sync::atomic::Ordering;
    match trigger_setting() {
        TriggerSetting::Off => false,
        TriggerSetting::ForceOn | TriggerSetting::Test | TriggerSetting::Demo => true,
        TriggerSetting::Auto => {
            #[cfg(windows)]
            {
                mode() != Mode::Off && CONNECTED_NOW.load(Ordering::Acquire)
            }
            #[cfg(not(windows))]
            {
                false
            }
        }
    }
}

#[cfg(windows)]
fn sync_active_hooks() {
    let active = enabled();
    larp_loader::vehicle_notch::set_active(active);
    larp_loader::ps5_rumble::set_active(active);
}

pub(super) fn clear_triggers() {
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
    *LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
}

fn clear_effects() {
    clear_triggers();
    xbox_led::title(None);
}

pub(super) fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("off") {
        return Some([0, 0, 0]);
    }
    if s.eq_ignore_ascii_case("blue") {
        return Some(LIGHTBAR_DEFAULT);
    }
    if s.eq_ignore_ascii_case("red") {
        return Some(title_presets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(title_presets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta")
        || s.eq_ignore_ascii_case("pink")
        || s.eq_ignore_ascii_case("tequila")
    {
        return Some(title_presets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(title_presets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// A strong vibration on both triggers: full force on every zone. It stays
/// until the process ends, so a pad that takes it is easy to tell from one
/// that does not.
fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

/// Sends real the title's own PlayStation presets (left = heavy brake curve, right = rifle break).
fn title_demo_effect() -> Triggers {
    Triggers {
        left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
        right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
    }
}

/// Cleanly disables an adaptive trigger motor (DualSense mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes a 10-zone `Strength` array (`0` = zone inactive, `1..=8` = force)
/// into DualSense's 11-byte multi-position payload (`0x21` Feedback,
/// `0x25` Weapon, or `0x26` Vibration with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

/// Sony's uniform zone-bitmask form across all 10 zones (`force` in `0..=7`).
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF; // zones 0..7
    effect[2] = 0x03; // zones 8..9
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

static HOOKED: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
static LEVELS: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Live PS5-style trigger effect intensity (`0xFF` = not overridden live; falls
/// back to `LARP_DS_TRIGGER_STRENGTH` env var, defaulting to `Strong`).
static LIVE_TRIGGER_INTENSITY: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(0xFF);

fn configured_trigger_intensity() -> super::ps5_trigger::Intensity {
    static INTENSITY: std::sync::LazyLock<super::ps5_trigger::Intensity> =
        std::sync::LazyLock::new(|| {
            let word = larp_core::switch::word(
                "LARP_DS_TRIGGER_STRENGTH",
                &["strong", "medium", "weak", "off"],
            );
            super::ps5_trigger::Intensity::parse(word)
        });
    *INTENSITY
}

pub(super) fn trigger_intensity() -> super::ps5_trigger::Intensity {
    let raw = LIVE_TRIGGER_INTENSITY.load(std::sync::atomic::Ordering::Acquire);
    if raw == 0xFF {
        configured_trigger_intensity()
    } else {
        super::ps5_trigger::Intensity::from_raw(raw)
    }
}

/// Updates the DualSense trigger effect intensity live from the F10 menu.
pub(super) fn set_live_trigger_intensity(spec: &str) {
    let intensity = super::ps5_trigger::Intensity::parse(Some(spec));
    LIVE_TRIGGER_INTENSITY.store(intensity as u8, std::sync::atomic::Ordering::Release);
}

/// The effects to send: the title's own effects (from the hook) when it
/// built any this frame, otherwise the trigger levels GameInput's
/// `SetRumble` carries, scaled by the active [`trigger_intensity`].
pub(super) fn triggers() -> Triggers {
    if RELEASING.load(std::sync::atomic::Ordering::Acquire)
        || !super::Feedback::current().enabled()
        || !enabled()
    {
        return Triggers::default();
    }
    // Debug sanity modes (`LARP_DS_TRIGGERS=2` test, `3` demo) bypass intensity
    // scaling so hardware checks stay deterministic even when strength is Off.
    match trigger_setting() {
        TriggerSetting::Test => return test_effect(),
        TriggerSetting::Demo => return title_demo_effect(),
        _ => {}
    }
    let intensity = trigger_intensity();
    if intensity == super::ps5_trigger::Intensity::Off {
        return Triggers::default();
    }
    let raw = off_the_map(per_trigger(in_style(lock_triggers(&HOOKED)), lock_triggers(&LEVELS)), crate::mouselook::map_active());
    Triggers {
        left: super::ps5_trigger::scale_encoded(raw.left, intensity),
        right: super::ps5_trigger::scale_encoded(raw.right, intensity),
    }
}

/// Each trigger's effect: the title's own (from the hook) when it has one on
/// that trigger, else the level `SetRumble` carries for it. The title keeps
/// an effect until it changes or releases it, so an effect on one trigger
/// must not hide the other trigger's level.
fn per_trigger(built: Triggers, levels: Triggers) -> Triggers {
    let pick = |own: Trigger, level: Trigger| if own[0] != 0 { own } else { level };
    Triggers {
        left: pick(built.left, levels.left),
        right: pick(built.right, levels.right),
    }
}

/// Whether a remapper (DS4Windows, Steam Input) works on the same pad: it writes reports of its own, with its trigger effects and its motors,
/// and those would end ours.
static BESIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn beside_remapper(there: bool) {
    if BESIDE.swap(there, std::sync::atomic::Ordering::Relaxed) != there && there {
        tracing::info!("PlayStation pad: a remapper (DS4Windows, Steam Input) works on it too; triggers and haptics are sent again and again");
    }
}

/// Whether a DualSense that plays haptics is told all again, `since` the last report.
fn told_again(beside: bool, streams: bool, since: std::time::Duration) -> bool {
    beside && streams && since >= std::time::Duration::from_millis(250)
}

/// The title's effects in the style the player asks for (`LARP_DS_TRIGGER_STYLE`).
fn in_style(title: Triggers) -> Triggers {
    let [left, right] = larp_triggers::effects([title.left, title.right]);
    Triggers { left, right }
}

/// No trigger effect while the title's map is open: the triggers zoom it, and the
/// title leaves the last gun's or pedal's effect on them. The effect is kept, so
/// it is back when the map closes.
fn off_the_map(effects: Triggers, map_open: bool) -> Triggers {
    if map_open { Triggers::default() } else { effects }
}

/// Resolves the hardware report triggers from the previous sent state and the
/// newly desired state: if a previously active trigger (`mode != 0 && mode != 0x05`)
/// drops to zero, emit `effect_off()` (`0x05`) so the hardware releases it.
pub(super) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

/// The title's trigger levels from `SetRumble` (`params[2]`, `params[3]`).
pub(super) fn set_levels(feedback: super::Feedback, left: f32, right: f32) {
    if RELEASING.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let mut levels = LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !feedback.allows() {
        return;
    }
    *levels = Triggers {
        left: vibration(left),
        right: vibration(right),
    };
}

/// `LARP_DS_TRIGGER_RUMBLE=wall`, as [`larp_core::switch::word`] reads it.
fn parse_wall_mode(raw: Option<&str>) -> bool {
    let raw = raw.map(std::ffi::OsStr::new);
    larp_core::switch::word_in("LARP_DS_TRIGGER_RUMBLE", raw, &["wall"]).is_some()
}

fn trigger_rumble_wall() -> bool {
    static WALL: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        parse_wall_mode(std::env::var("LARP_DS_TRIGGER_RUMBLE").ok().as_deref())
    });
    *WALL
}

/// Maps a scalar trigger rumble level (`0.0..=1.0`) to DualSense adaptive-trigger
/// vibration (`0x26`) with dynamic frequency (`28..=80` Hz), or `0x21` rigid wall
/// when `LARP_DS_TRIGGER_RUMBLE=wall`.
fn vibration(level: f32) -> Trigger {
    vibration_for_mode(level, trigger_rumble_wall())
}

fn vibration_for_mode(level: f32, wall: bool) -> Trigger {
    if level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    let force = (clamped * 7.0).round() as u8;
    // Preserve #875: never emit all-zones-enabled mode 0x26/0x21 with packed
    // force=0, which DualSense latches as resistance level 1.
    if force == 0 {
        return [0u8; 11];
    }
    if wall {
        zone_effect(0x21, force, 0)
    } else {
        let freq = (28.0 + clamped * 52.0).round() as u8;
        zone_effect(0x26, force, freq)
    }
}

/// Where the title's `pad` class apply lives in the 1.0.2.1 image, and the
/// vtable slot that holds it (also the base vtable's slot 22).
#[cfg(windows)]
const APPLY_RVA: usize = 0xc16250;
#[cfg(windows)]
const APPLY_SLOT_RVA: usize = 0x65f1cf0;
/// Upper bound on the mapped image, for validating pointers the title passes.
#[cfg(windows)]
const IMAGE_MAX: usize = 0xb06c200;

/// A live F10 selection takes priority over environment defaults.
pub(super) fn set_live_lightbar(spec: Option<&str>) {
    xbox_led::set_live(true, spec);
}

pub(super) fn lightbar() -> Option<[u8; 3]> {
    xbox_led::desired_color(true)
}

pub(super) const LIGHTBAR_DEFAULT: [u8; 3] = [0, 0, 0x40];

/// Points the title's pad apply at [`apply_hook`], which forwards the effects
/// it builds after calling the original. Light-only capture is independent of
/// PlayStation detection. The notch and rumble patches stay in standby until
/// enabled, including when a Sony controller connects after startup.
#[cfg(windows)]
pub(super) fn install_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    CONNECTED_NOW.store(present(), Ordering::Release);
    if !hooks_enabled() && !xbox_led::enabled() {
        return;
    }
    let active = enabled();
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    let size = crate::runtime::image_size(base);
    if APPLY_SLOT_RVA + std::mem::size_of::<usize>() > size {
        return;
    }
    let slot = (base + APPLY_SLOT_RVA) as *mut usize;
    let original = base + APPLY_RVA;
    // SAFETY: the slot is in the mapped image's read-only data.
    if unsafe { std::ptr::read_volatile(slot) } != original {
        tracing::debug!("adaptive triggers: the pad apply slot is not this build's");
        return;
    }
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now, and the original is called before it is replaced.
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restore the page's protection.
    unsafe { VirtualProtect(slot.cast(), std::mem::size_of::<usize>(), old, &mut old) };
    ORIGINAL.store(original, Ordering::Release);
    if !hooks_enabled() {
        return;
    }
    if active {
        tracing::info!("adaptive triggers: forwarding the title's DualSense effects");
    } else {
        tracing::info!(
            "adaptive triggers: hooks ready in standby (will activate automatically when a PlayStation pad connects; LARP_DS_TRIGGERS=0 disables)"
        );
    }
    let log = env_flag("LARP_PAD_EFFECTS_LOG");
    // SAFETY: `base` is the mapped title image (`size` bytes) and title
    // code is not running yet.
    unsafe {
        larp_loader::vehicle_notch::install(base, size, log, active);
        larp_loader::ps5_rumble::install(base, size, active);
        larp_triggers::install(base, size, |call, is, hook| larp_loader::call_site(call, is, hook).map_err(|error| error.to_string()));
    }
}

#[cfg(windows)]
static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    use std::sync::atomic::Ordering;
    let triggers_active = enabled();
    if triggers_active {
        larp_loader::vehicle_notch::set_pad(pad as usize);
    }
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from the title's call.
    let result = unsafe { original(pad, list) };
    if (triggers_active || xbox_led::enabled())
        && !RELEASING.load(Ordering::Acquire)
        && let Some(base) = crate::runtime::main_image()
    {
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list, triggers_active) };
    }
    result
}

/// Logs each effect kind and target the first time the title sends it.
#[cfg(windows)]
fn note_target(ty: i32, target: u32) {
    static SEEN: std::sync::Mutex<Vec<(i32, u32)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.len() < 64 && !seen.contains(&(ty, target)) {
        seen.push((ty, target));
        tracing::info!(
            kind = ty,
            target,
            "adaptive triggers: first effect of this kind for this target (0/1 motors, 2 L2, 3 R2, 4 light bar)"
        );
    }
}

/// Reads the effect objects the title built and keeps the last one of each
/// trigger. The list is `{ pointer, count }` at `list`.
#[cfg(windows)]
unsafe fn capture(base: usize, list: *const std::ffi::c_void, triggers_active: bool) {
    // The title sends an effect when it changes, not every frame: a trigger
    // keeps its effect until the title sends another or releases it.
    if list.is_null() {
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let mut triggers =
        triggers_active.then(|| (super::Feedback::current(), lock_triggers(&HOOKED)));
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        // The objects are heap allocations; only their vtable and getter
        // have to be in the title image.
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: every effect has a target at +8. Skip non-light
        // objects before invoking even their getter on the Xbox path.
        let target =
            unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        if !triggers_active && target != 4 {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        if target == 4 {
            note_target(ty, target);
            match ty {
                1 => {
                    // SAFETY: a type 1 light effect contains RGB at +0x10.
                    let rgb = unsafe {
                        std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 3]>())
                    };
                    xbox_led::title(Some(rgb));
                }
                2 => xbox_led::title(None),
                _ => {}
            }
            continue;
        }
        let Some((_, found)) = &mut triggers else {
            continue;
        };
        note_target(ty, target);
        let slot = match target {
            2 => &mut found.left,
            3 => &mut found.right,
            _ => continue,
        };
        // SAFETY: only a trigger effect needs the full 16-byte payload.
        let values =
            unsafe { std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>()) };
        let Some(effect) = super::ps5_trigger::decode(ty, &values) else {
            continue;
        };
        // A release is no effect: the pad loop sends the pad its release.
        let bytes = super::ps5_trigger::encode(effect);
        *slot = if bytes[0] == 0x05 { [0; 11] } else { bytes };
    }
    let Some((feedback, found)) = triggers else {
        return;
    };
    let mut hooked = HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if feedback.allows() {
        *hooked = found;
    }
}

/// The D-pad hat (low nibble of the first button byte): 0 up, clockwise in
/// eighths, 8 and above centred.
fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

/// Face buttons in the first button byte, the rest in the second and third
/// (the PS button and the mute button have no console pad button). Both pads
/// lay the three bytes out alike; the DualShock 4's Share is the
/// DualSense's Create.
const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X), // square
    (0, 0x20, A), // cross
    (0, 0x40, B), // circle
    (0, 0x80, Y), // triangle
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW), // create
    (1, 0x20, MENU), // options
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW), // touchpad click
];

/// Offsets of `(sticks, triggers, buttons)` inside a Sony HID input report.
fn report_offsets(pad: Sony, report_id: u8, bluetooth: bool) -> Option<(usize, usize, usize)> {
    match (pad, report_id, bluetooth) {
        (Sony::DualSense, 0x01, false) => Some((1, 5, 8)),
        (Sony::DualSense, 0x31, true) => Some((2, 6, 9)),
        (Sony::DualSense, 0x01, true) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x01, _) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x11, _) => Some((3, 10, 7)),
        _ => None,
    }
}

/// Raw `(create_or_share_held, touchpad_click_held)` bits for a Sony HID report.
#[cfg(any(windows, test))]
fn raw_clicks(pad: Sony, report: &[u8], bluetooth: bool) -> (bool, bool) {
    let Some(&report_id) = report.first() else {
        return (false, false);
    };
    let Some((_, _, buttons)) = report_offsets(pad, report_id, bluetooth) else {
        return (false, false);
    };
    if report.len() < buttons + 3 {
        return (false, false);
    }
    let bytes = &report[buttons..buttons + 3];
    (bytes[1] & 0x10 != 0, bytes[2] & 0x02 != 0)
}

/// Applies a split-click right-half override (`VIEW` -> `MENU`) while keeping
/// `VIEW` set if Create/Share is held simultaneously.
#[cfg(any(windows, test))]
fn apply_split_click(state: &mut PadState, create_held: bool) {
    if !create_held {
        state.buttons &= !VIEW;
    }
    state.buttons |= MENU;
}

/// A stick byte (0 to 255, the hardware's centre 128) as -1 to 1 with the
/// centre exactly 0: 128 steps below it, 127 above. Centred on 127.5 instead,
/// a stick at rest read +0.0039 on every axis.
fn stick_axis(v: u8) -> f32 {
    let from_centre = f32::from(v) - 128.0;
    (from_centre / if v < 128 { 128.0 } else { 127.0 }).clamp(-1.0, 1.0)
}

/// The pad in one input report, `None` for a report of another kind.
/// `bluetooth`: the pad is connected over Bluetooth, where the DualSense's
/// full report is 0x31 (one byte further in) and 0x01 is the short report
/// the pad sends before it was asked for the full one. The DualShock 4's
/// 0x01 is the same report over USB and Bluetooth (buttons before the
/// triggers, as in the DualSense's short one), and its full Bluetooth report
/// 0x11 is that two bytes further in; 0x11 is never a USB report, so it
/// needs no transport.
pub(super) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    // Offsets of the sticks (LX LY RX RY), the triggers (L2 R2) and the
    // three button bytes.
    let (sticks, triggers, buttons) = report_offsets(pad, *report.first()?, bluetooth)?;
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    // 0 to 255 with 128 centred; down is positive on the pad, up here.
    let axis = stick_axis;
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    })
}

/// The Bluetooth address in a pairing feature report (0x09, the address at
/// 1..7 on both transports), `None` when it is too short or all zeros.
fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

/// The Bluetooth address in the serial number Windows gives a Bluetooth HID
/// device (twelve hex digits, the first byte first as the address is
/// written; separators allowed), in the pairing report's order (last byte
/// first), `None` for anything else. A DualShock 4 on Bluetooth has no
/// pairing report to ask, and without the address its USB twin is not
/// recognised: only that is lost when this reads nothing.
fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    // Last byte first.
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

/// The DualShock 4 adapter's report while no pad is paired with it: bit 2
/// of byte 31 of its 64-byte USB report, which a pad (wired or through the
/// adapter) leaves clear (as Linux's `hid-sony` reads it).
fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The output report that sets the motors (`low` the left, heavy one;
/// `high` the right, light one) and, on a DualSense, the adaptive-trigger
/// effects in `triggers`. Over Bluetooth the report is 78 bytes ending in
/// its CRC (seeded with 0xA2, the HID output header). Windows takes a write
/// as long as the device's longest output report (`length`, 547 bytes for
/// these pads over Bluetooth), so the report is padded with zeros to that
/// after the CRC, which stays at 74.
#[cfg(test)]
pub(super) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

pub(super) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    output_report(pad, bluetooth, length, Some((low, high)), triggers, lightbar)
}

/// The output report as [`rumble_report_with_lightbar`] builds it; with
/// `motors` `None` (haptics streaming) a DualSense report leaves the
/// compatible-vibration and haptics-select bits clear and its motors still,
/// so the pad stays in haptics mode and plays its actuators and speaker.
pub(super) fn output_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    motors: Option<(u16, u16)>,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    let haptics_mode = pad == Sony::DualSense && motors.is_none();
    let (low, high) = motors.unwrap_or_default();
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);
    let min_usb = if pad == Sony::DualSense && lightbar.is_some() {
        48
    } else {
        32
    };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];
    // Where the part both transports share (flags, then the motors) starts.
    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00; // sequence 0
            r[2] = 0x10; // the tag Sony's driver sends
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0; // a HID report, with a CRC
            3
        }
    };
    // DualSense: compatible vibration and haptics select, plus the triggers
    // that carry an effect. DualShock 4: motors, plus RGB light bar when set.
    r[common] = match pad {
        Sony::DualSense if haptics_mode => 0x00,
        Sony::DualSense => 0x03,
        Sony::DualShock4 => 0x01,
    };
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    match pad {
        Sony::DualSense => {
            if triggers.right[0] != 0 {
                r[common] |= 0x04;
                r[common + 10..common + 21].copy_from_slice(&triggers.right);
            }
            if triggers.left[0] != 0 {
                r[common] |= 0x08;
                r[common + 21..common + 32].copy_from_slice(&triggers.left);
            }
            if let Some([red, green, blue]) = lightbar
                && r.len() > common + 46
            {
                // DS_OUTPUT_VALID_FLAG1_LIGHTBAR_CONTROL_ENABLE (0x04)
                // Keep player one steady during fast title flashes.
                r[common + 1] |= 0x04 | 0x10;
                r[common + 43] = if [red, green, blue] == [0; 3] { 0 } else { 0x04 };
                r[common + 38] |= 0x02; // lightbar setup enable
                r[common + 41] = 0x02; // enable LEDs immediately
                r[common + 44] = red;
                r[common + 45] = green;
                r[common + 46] = blue;
            }
        }
        Sony::DualShock4 => {
            if let Some([red, green, blue]) = lightbar
                && r.len() > common + 7
            {
                // DS4_OUTPUT_VALID_FLAG0_LED (0x02): RGB at common+5..=common+7
                // (USB bytes 6..=8, Bluetooth bytes 8..=10).
                r[common] |= 0x02;
                r[common + 5] = red;
                r[common + 6] = green;
                r[common + 7] = blue;
            }
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

/// Signed actuator samples in one Bluetooth haptics report: 32 stereo frames
/// at 3 kHz, left first.
pub(super) const HAPTICS_SAMPLES: usize = 64;

/// How much a DualSense stores before it plays, in the control packet of every
/// Bluetooth haptics and speaker report. 255, the longest, was measured to come
/// about 140 ms later than over USB (issue 596); 64 is the default of
/// StuartVoid's dualsense-ps5, which had the same delay.
const BT_BUFFER: u8 = 0x40;

/// `LARP_DS_BT_BUFFER`, 16 to 255 (64 by itself): raise it if a DualSense's haptics
/// or speaker stutter over Bluetooth, lower it if they come late, 255 is how it was.
fn parse_bluetooth_buffer(raw: Option<&str>) -> u8 {
    raw.and_then(|v| v.trim().parse::<i64>().ok()).map_or(BT_BUFFER, |n| n.clamp(16, 255) as u8)
}

fn bluetooth_buffer() -> u8 {
    static BUFFER: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| {
        parse_bluetooth_buffer(std::env::var("LARP_DS_BT_BUFFER").ok().as_deref())
    });
    *BUFFER
}

/// The Bluetooth DualSense haptics report (0x32, 142 bytes ending in its
/// CRC): a control packet with a running `counter`, then the samples; padded
/// to `length`. The layout is Sdore's SAxense research.
pub(super) fn haptics_report(counter: u8, samples: &[i8; HAPTICS_SAMPLES], length: usize) -> Vec<u8> {
    let mut r = vec![0u8; 142];
    r[0] = 0x32;
    r[1] = counter << 4;
    r[2..11].copy_from_slice(&[0x91, 7, 0xFE, 0, 0, 0, 0, bluetooth_buffer(), counter]);
    r[11] = 0x92;
    r[12] = HAPTICS_SAMPLES as u8;
    for (to, &sample) in r[13..].iter_mut().zip(samples) {
        *to = sample as u8;
    }
    let crc = crc32(&[&[0xA2], &r[..138]]);
    r[138..142].copy_from_slice(&crc.to_le_bytes());
    r.resize(length.max(142), 0);
    r
}

/// Builds the shutdown output report sent when the game exits: stops both
/// rumble motors, explicitly releases both DualSense adaptive triggers (`0x05`),
/// and optionally restores the default light bar colour if the title changed it.
pub(super) fn release_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    reset_lightbar: bool,
) -> Vec<u8> {
    let mut report = rumble_report_with_lightbar(
        pad,
        bluetooth,
        length,
        0,
        0,
        Triggers {
            left: effect_off(),
            right: effect_off(),
        },
        reset_lightbar.then_some(LIGHTBAR_DEFAULT),
    );
    if reset_lightbar && pad == Sony::DualSense {
        report[if bluetooth { 46 } else { 44 }] = 0;
        if bluetooth {
            let crc = crc32(&[&[0xA2], &report[..74]]);
            report[74..78].copy_from_slice(&crc.to_le_bytes());
        }
    }
    report
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AudioPath {
    Jack,
    Speaker,
}

pub(super) fn audio_path(speaker_live: bool, headphones: bool) -> AudioPath {
    if speaker_live && !headphones {
        AudioPath::Speaker
    } else {
        AudioPath::Jack
    }
}

/// Whether a DualSense (USB or Bluetooth) should receive an explicit audio-path output report.
/// Starts with `sent = None` so the first report always sets the controller's hardware
/// audio path (forcing `AudioPath::Jack` when `LARP_DS_SPEAKER=0`, even if a previous
/// session left the pad routed to its internal speaker — larp-more-better #163).
pub(super) fn should_send_audio_path(
    dualsense: bool,
    sent: Option<AudioPath>,
    wanted: AudioPath,
) -> bool {
    dualsense && sent != Some(wanted)
}

pub(super) fn with_audio_path(report: &mut [u8], pad: Sony, bluetooth: bool, path: AudioPath) {
    const AUDIO_CONTROL_ENABLE: u8 = 0x80;
    const SPEAKER_VOLUME_ENABLE: u8 = 0x20;
    const AUDIO_CONTROL2_ENABLE: u8 = 0x80;
    const SPEAKER_VOLUME: u8 = 0x64;
    const SPEAKER_OUTPUT_PATH: u8 = 3 << 4;
    const SPEAKER_PREAMP: u8 = 0x02;
    if pad != Sony::DualSense {
        return;
    }
    let common = if bluetooth {
        if report.first() != Some(&0x31) || report.len() < 78 {
            return;
        }
        3
    } else {
        if report.first() != Some(&0x02) || report.len() <= 1 + 37 {
            return;
        }
        1
    };
    let volume = common + 5;
    let control = common + 7;
    let control2 = common + 37;
    report[common] |= AUDIO_CONTROL_ENABLE;
    match path {
        AudioPath::Speaker => {
            report[common] |= SPEAKER_VOLUME_ENABLE;
            report[volume] = SPEAKER_VOLUME;
            report[control] = SPEAKER_OUTPUT_PATH;
            report[common + 1] |= AUDIO_CONTROL2_ENABLE;
            report[control2] = SPEAKER_PREAMP;
        }
        AudioPath::Jack => report[control] = 0,
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &report[..74]]);
        report[74..78].copy_from_slice(&crc.to_le_bytes());
    }
}

/// Applies DualSense speaker audio-routing flags with a custom volume to a
/// Bluetooth `0x31` output report (`COMMON = 3`) and recomputes the CRC-32.
#[cfg(test)]
pub(super) fn with_bt_audio_path(report: &mut [u8], path: AudioPath, speaker_volume: u8) {
    with_audio_path(report, Sony::DualSense, true, path);
    if path == AudioPath::Speaker && report.first() == Some(&0x31) && report.len() >= 78 {
        report[3 + 5] = speaker_volume;
        let crc = crc32(&[&[0xA2], &report[..74]]);
        report[74..78].copy_from_slice(&crc.to_le_bytes());
    }
}

/// Builds a Bluetooth DualSense audio/haptics TLV output report (`0x34` = 270 B,
/// `0x35` = 334 B, `0x36` = 398 B), appends its `0xA2`-seeded CRC-32 at the
/// protocol boundary, and zero-pads to `length` for Windows `bthhid.sys`.
pub(super) fn bluetooth_audio_report(
    report_id: u8,
    seq: u8,
    counter: u8,
    haptics: Option<&[i8; HAPTICS_SAMPLES]>,
    opus: &[u8],
    length: usize,
) -> Vec<u8> {
    let proto_len = match report_id {
        0x34 => 270,
        0x35 => 334,
        0x36 => 398,
        _ => panic!("unsupported Bluetooth audio report id: {report_id:#x}"),
    };
    let mut r = vec![0u8; proto_len];
    r[0] = report_id;
    r[1] = seq << 4;
    let mut pos = 2;
    r[pos..pos + 9].copy_from_slice(&[0x91, 7, 0xFE, 0, 0, 0, 0, bluetooth_buffer(), counter]);
    pos += 9;
    if let Some(samples) = haptics {
        r[pos] = 0x92;
        r[pos + 1] = HAPTICS_SAMPLES as u8;
        pos += 2;
        for &sample in samples {
            r[pos] = sample as u8;
            pos += 1;
        }
    }
    if !opus.is_empty() {
        let opus_len = u8::try_from(opus.len()).expect("opus frame <= 255");
        r[pos] = 0x93;
        r[pos + 1] = opus_len;
        pos += 2;
        r[pos..pos + opus.len()].copy_from_slice(opus);
        pos += opus.len();
    }
    assert!(
        pos <= proto_len - 4,
        "TLV payload ({pos} B) exceeds report {report_id:#x} body ({} B)",
        proto_len - 4
    );
    let crc = crc32(&[&[0xA2], &r[..proto_len - 4]]);
    r[proto_len - 4..proto_len].copy_from_slice(&crc.to_le_bytes());
    r.resize(length.max(proto_len), 0);
    r
}

pub(super) fn headphones_in(pad: Sony, report: &[u8], bluetooth: bool) -> bool {
    let at = match (pad, report.first(), bluetooth) {
        (Sony::DualSense, Some(0x01), false) => 54,
        (Sony::DualSense, Some(0x31), true) => 55,
        _ => return false,
    };
    report.get(at).is_some_and(|status| status & 0x01 != 0)
}

#[cfg(windows)]
pub(super) use host::{
    BluetoothHaptics, dualsense_transport, hid_paths, pads_into, rumble, stop_rumble, motion,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
    Native,
}

fn parse_dualsense_mode(raw: Option<&str>) -> Mode {
    let Some(val) = raw.map(str::trim) else {
        return Mode::Auto;
    };
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return Mode::Off;
    }
    if val == "1" {
        return Mode::Both;
    }
    if val.eq_ignore_ascii_case("native") {
        return Mode::Native;
    }
    Mode::Auto
}

/// `LARP_DUALSENSE`, named before the DualShock 4 was read and kept for
/// both: 0 disables HID, 1 combines it with host pads, native prefers
/// reporting HID pads exclusively. Auto allows HID beside idle host pads
/// and defers to nearby host button and trigger changes. SDL PlayStation pads
/// always prevent a second reading over HID.
#[cfg(windows)]
pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> = std::sync::LazyLock::new(|| {
        parse_dualsense_mode(std::env::var("LARP_DUALSENSE").ok().as_deref())
    });
    *MODE
}

/// Whether PlayStation capacitive touchpad world-map navigation should keep
/// the `mapmouse` map camera hooks installed even under `LARP_CONTROLS=pad`.
#[allow(dead_code)] // live F10 setting in LarpCity; VODKA sets it at start
pub(crate) fn touchpad_map_enabled() -> bool {
    #[cfg(windows)]
    {
        mode() != Mode::Off && super::touchpad::mode().map_enabled()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Whether a PlayStation pad (DualSense, DualSense Edge or DualShock 4) is
/// connected, read from the HID device paths alone, without opening one:
/// the runner draws PlayStation prompts at the start when it is (unless
/// `LARP_PROMPTS=xbox`).
/// None with `LARP_DUALSENSE=0`, which reads no PlayStation pad.
/// [`present`] for the runner (VODKA's name for it).
#[cfg(windows)]
pub fn connected() -> bool {
    present()
}

#[cfg(windows)]
pub(super) fn present() -> bool {
    mode() != Mode::Off && hid_paths().iter().any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

/// The PlayStation pad a HID device path names by its vendor and product
/// id: `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
pub(super) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

/// In Both mode retain HID slot assignments unless claimed by XInput.
#[cfg(test)]
fn slots(
    mut xinput: [Option<PadState>; super::PADS],
    assigned: &mut [Option<u64>; super::PADS],
    hid: impl FnOnce() -> Vec<(u64, PadState)>,
) -> [Option<PadState>; super::PADS] {
    let pads = hid();
    for (slot, owner) in xinput.iter_mut().zip(assigned.iter_mut()) {
        if slot.is_none()
            && let Some((_, state)) = pads.iter().find(|(id, _)| Some(*id) == *owner)
        {
            *slot = Some(*state);
        } else {
            *owner = None;
        }
    }
    for (id, state) in pads {
        if assigned.contains(&Some(id)) {
            continue;
        }
        let Some(slot) = xinput.iter().position(Option::is_none) else {
            break;
        };
        xinput[slot] = Some(state);
        assigned[slot] = Some(id);
    }
    xinput
}

#[cfg(windows)]
mod host {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetSerialNumberString, HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::super::Motors;
    use super::{
        AudioPath, CONNECTED_NOW, DONGLE, PadState, RELEASING, SONY, Sony, Triggers,
        apply_split_click, audio_path, clear_effects, dongle_empty, effect_off, enabled,
        headphones_in, lightbar, mac, output_report, parse, raw_clicks, release_report,
        resolve_trigger_transition, rumble_report_with_lightbar, serial_mac,
        should_send_audio_path, sync_active_hooks, triggers, with_audio_path,
    };

    /// How often to look for newly connected pads.
    const SCAN: Duration = Duration::from_secs(2);

    /// A pad in full-report mode sends reports all the time (hundreds a
    /// second); this long without one and we ask it whether it is still
    /// there. Over Bluetooth Windows can keep the device after the pad is
    /// switched off or out of range, and a read then waits for ever.
    const QUIET_MS: u32 = 500;

    /// The longest a rumble report may take to go out before it is given up.
    const WRITE_MS: u32 = 100;

    use super::motion_report::{Calibration, Latest, Raw};
    struct Pad {
        /// This connection's: a pad that reconnects gets a new one.
        id: u64,
        /// The open HID handle (`HANDLE` as `usize`); valid while listed in [`PADS`].
        handle: usize,
        path: Vec<u16>,
        /// The pad's Bluetooth address, the same over USB and Bluetooth:
        /// one pad seen through both is opened once.
        mac: Option<[u8; 6]>,
        /// `None` until the first report, and while the pad is silent.
        state: Option<PadState>,
        /// Active virtual D-pad button pulse emitted by a touchpad swipe, merged
        /// on poll until its expiration so it never sticks if HID reports pause.
        touch_pulse: Option<(u32, Instant)>,
        imu:Latest,
        imu_cal:Calibration,
        /// The motor speeds (low, high) the title asked for last; the
        /// reader sends them when they change.
        rumble: Motors,
        /// Set by the reader once it leaves the read loop to send its final
        /// exit release report, so a retry cancel cannot abort that write.
        releasing: bool,
        /// Whether this pad is a wired USB DualSense (takes priority over BT twins).
        wired_dualsense: bool,
        /// Whether this pad is a Bluetooth DualSense with an output report
        /// (eligible for `0x32` Bluetooth haptics / `0x35` speaker streaming).
        bluetooth_dualsense: bool,
        /// Latest headphone-jack detect bit read from the pad's input report.
        headphones: Arc<AtomicBool>,
    }

    /// The open pads, in the order they were found.
    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());
    /// Connection id of the Bluetooth DualSense currently owned by [`BluetoothHaptics`], or `u64::MAX`.
    static ACTIVE_BT_PAD: AtomicU64 = AtomicU64::new(u64::MAX);
    /// Notified whenever a pad reader finishes releasing and leaves [`PADS`].
    static RELEASED: Condvar = Condvar::new();
    /// Woken when a pad disconnects or on shutdown so a twin on the other transport promotes immediately.
    static SCAN_WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

    fn wake_scan() {
        let mut seq = SCAN_WAKE.0.lock().unwrap_or_else(PoisonError::into_inner);
        *seq = seq.wrapping_add(1);
        SCAN_WAKE.1.notify_all();
    }

    fn wait_for_scan(timeout: Duration) {
        let guard = SCAN_WAKE.0.lock().unwrap_or_else(PoisonError::into_inner);
        let since = *guard;
        let _ = SCAN_WAKE.1.wait_timeout_while(guard, timeout, |seq| {
            *seq == since && !RELEASING.load(Ordering::Acquire)
        });
    }

    /// Active native HID DualSense transport for audio routing:
    /// `Some(false)` when any wired USB DualSense is open,
    /// `Some(true)` when only a Bluetooth DualSense is open,
    /// `None` when no native HID DualSense is open.
    pub(in super::super) fn dualsense_transport() -> Option<bool> {
        let pads = lock();
        if pads.iter().any(|pad| pad.wired_dualsense && !pad.releasing) {
            Some(false)
        } else if pads.iter().any(|pad| pad.bluetooth_dualsense && !pad.releasing) {
            Some(true)
        } else {
            None
        }
    }

    pub(super) fn sort_paths_usb_first(paths: &mut [Vec<u16>]) {
        paths.sort_by_key(|p| String::from_utf16_lossy(p).to_ascii_lowercase().contains("{00001124-"));
    }

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Paths found to be a pad already open over its other transport, with
    /// its address: not opened again on every scan (two feature reports
    /// and a log line each time) while that pad stays open.
    static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

    fn fill_states_at(pads: &[Pad], now: Instant, out: &mut Vec<(u64, PadState)>) {
        out.clear();
        out.extend(pads.iter().filter_map(|pad| {
            let mut state = pad.state?;
            if let Some((buttons, expires)) = pad.touch_pulse
                && now < expires
            {
                state.buttons |= buttons;
            }
            Some((pad.id, state))
        }));
    }

    fn fill_states(pads: &[Pad], out: &mut Vec<(u64, PadState)>) {
        fill_states_at(pads, Instant::now(), out);
    }

    /// Fills `out` with the open pads' latest states and connection ids, oldest
    /// connection first, without the pads that are silent or yet to report;
    /// the first call starts looking for them.
    pub(in super::super) fn pads_into(out: &mut Vec<(u64, PadState)>) {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            std::thread::spawn(|| {
                while !RELEASING.load(Ordering::Acquire) {
                    scan();
                    wait_for_scan(SCAN);
                }
            });
        });
        LazyLock::force(&STARTED);
        let pads = lock();
        fill_states(&pads, out)
    }

    /// Asks pad `id` (a connection id from [`pads_into`]) to run its motors at
    /// these speeds; its reader sends them with the next report. A pad that
    /// went away is ignored.
    pub(in super::super) fn motion(id:u64)->Option<super::super::gyro::Sample>{
        let pads=lock();
        let pad=pads.iter().find(|p|p.id==id && p.state.is_some() && !p.releasing)?;
        pad.imu.sample(Instant::now(), &pad.imu_cal)
    }
    pub(in super::super) fn rumble(id: u64, request: Motors) {
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = request;
        }
    }

    /// Stops rumble motors and releases DualSense adaptive triggers (`0x05`) on
    /// every open PlayStation pad before the process exits (#718, #875). Safe
    /// and idempotent when called repeatedly or before the PlayStation HID
    /// backend was ever initialized (does not start the scan thread). Cancels
    /// pending HID reads so each reader writes its release report immediately,
    /// and waits up to 250 ms for the writes to finish.
    pub(in super::super) fn stop_rumble() -> bool {
        RELEASING.store(true, Ordering::Release);
        CONNECTED_NOW.store(false, Ordering::Release);
        wake_scan();
        sync_active_hooks();
        clear_effects();
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut pads = lock();
        if pads.is_empty() {
            return false;
        }
        let cancel_waiting = |pads: &mut Vec<Pad>| {
            for pad in pads.iter_mut() {
                pad.rumble = Motors::default();
                if !pad.releasing {
                    // SAFETY: `pad.handle` stays open until `read` removes it from `PADS`.
                    unsafe { CancelIoEx(pad.handle as HANDLE, std::ptr::null()) };
                }
            }
        };
        cancel_waiting(&mut pads);
        while !pads.is_empty() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let step = left.min(Duration::from_millis(50));
            let (guard, wait_result) = RELEASED
                .wait_timeout(pads, step)
                .unwrap_or_else(PoisonError::into_inner);
            pads = guard;
            if wait_result.timed_out() && !pads.is_empty() {
                // Covers a reader that entered `ReadFile` just after the first cancel.
                cancel_waiting(&mut pads);
            }
        }
        true
    }

    /// Removes pad `id` from [`PADS`], updates [`CONNECTED_NOW`], wakes any
    /// waiting [`stop_rumble`] call, and deactivates PS5-only hooks when no
    /// PlayStation pad remains connected.
    pub(super) fn on_pad_disconnected(id: u64) {
        let (any_open, spoke) = {
            let mut pads = lock();
            let spoke = pads.iter().any(|pad| pad.id == id && pad.state.is_some());
            pads.retain(|pad| pad.id != id);
            let any = !pads.is_empty();
            CONNECTED_NOW.store(any, Ordering::Release);
            RELEASED.notify_all();
            (any, spoke)
        };
        if !any_open {
            sync_active_hooks();
            if !enabled() {
                // Xbox and SDL pads still need the current title colour.
                super::clear_triggers();
            }
        }
        // Not after a pad that said nothing: one another program keeps for
        // itself fails each time it is opened, and would be opened without end.
        if spoke {
            wake_scan();
        }
        super::super::haptics::wake_player();
    }

    #[cfg(test)]
    pub(super) fn clear_pads_for_test() {
        lock().clear();
        CONNECTED_NOW.store(false, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn insert_transport_test_pad(id: u64, wired: bool, bluetooth: bool) {
        lock().push(Pad {
            id,
            handle: 0,
            path: Vec::new(),
            mac: None,
            state: None,
            touch_pulse: None,
            imu: Latest::default(), imu_cal: Calibration::default(),
            rumble: Motors::default(),
            releasing: false,
            wired_dualsense: wired,
            bluetooth_dualsense: bluetooth,
            headphones: Arc::new(AtomicBool::new(false)),
        });
        CONNECTED_NOW.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn insert_test_pad(id: u64, releasing: bool) {
        lock().push(Pad {
            id,
            handle: 0,
            path: Vec::new(),
            mac: None,
            state: None,
            touch_pulse: None,
            imu: Latest::default(), imu_cal: Calibration::default(),
            rumble: super::super::Feedback::current().motors(0x8000, 0x4000),
            releasing,
            wired_dualsense: false,
            bluetooth_dualsense: false,
            headphones: Arc::new(AtomicBool::new(false)),
        });
        CONNECTED_NOW.store(true, Ordering::Release);
        sync_active_hooks();
    }

    #[cfg(test)]
    #[test]
    fn fill_states_reuses_capacity_and_skips_silent_pads() {
        let state = PadState {
            buttons: 0x4,
            ..Default::default()
        };
        let pad = |id, state, touch_pulse| Pad {
            id,
            handle: 0,
            path: Vec::new(),
            mac: None,
            state,
            touch_pulse,
            rumble: Motors::default(),
            releasing: false,
            wired_dualsense: false,
            bluetooth_dualsense: false,
            headphones: Arc::new(AtomicBool::new(false)),
        };
        let t0 = Instant::now();
        let pads = [
            pad(1, Some(state), Some((super::UP, t0 + Duration::from_millis(80)))),
            pad(2, None, Some((super::DOWN, t0 + Duration::from_millis(80)))),
        ];
        let mut out = Vec::with_capacity(2);
        out.push((99, PadState::default()));
        let pointer = out.as_ptr();
        let capacity = out.capacity();

        fill_states_at(&pads, t0 + Duration::from_millis(20), &mut out);
        assert_eq!(
            out,
            [(
                1,
                PadState {
                    buttons: 0x4 | super::UP,
                    ..Default::default()
                }
            )]
        );
        assert_eq!(out.capacity(), capacity);
        assert_eq!(out.as_ptr(), pointer);

        // Once expired, the swipe pulse stops merging automatically even without new HID reports.
        fill_states_at(&pads, t0 + Duration::from_millis(80), &mut out);
        assert_eq!(out, [(1, state)]);
    }

    #[cfg(test)]
    #[test]
    fn split_click_override_keeps_create_view_bit_when_both_held() {
        let mut only_touchpad = PadState {
            buttons: super::VIEW,
            ..Default::default()
        };
        apply_split_click(&mut only_touchpad, false);
        assert_eq!(only_touchpad.buttons, super::MENU);

        let mut with_create = PadState {
            buttons: super::VIEW,
            ..Default::default()
        };
        apply_split_click(&mut with_create, true);
        assert_eq!(with_create.buttons, super::VIEW | super::MENU);
    }

    /// A pipe nobody reads from yet stands for a pad whose link is busy.
    #[cfg(test)]
    #[test]
    fn an_output_report_under_way_does_not_hold_up_the_input() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateNamedPipeW(
                name: *const u16,
                open: u32,
                mode: u32,
                instances: u32,
                out_size: u32,
                in_size: u32,
                timeout: u32,
                security: *const std::ffi::c_void,
            ) -> HANDLE;
        }
        const DUPLEX: u32 = 3;
        let name = format!(r"\\.\pipe\larp-pad-output-{}", std::process::id());
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated name, no security attributes; no buffers,
        // so a write is under way until the far end reads it.
        let pad = unsafe {
            CreateNamedPipeW(name.as_ptr(), DUPLEX | FILE_FLAG_OVERLAPPED, 0, 1, 0, 0, 0, std::ptr::null())
        };
        assert_ne!(pad, INVALID_HANDLE_VALUE);
        // SAFETY: as above.
        let far = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(far, INVALID_HANDLE_VALUE);
        // SAFETY: unnamed manual-reset events; no security attributes.
        let [event, wrote] =
            [(); 2].map(|()| unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) });
        let mut output = Output::new(pad, wrote);
        assert_eq!(output.check(), Sending::Free);
        assert!(output.start(vec![1; 48]));

        // An input report gets through while the output one is under way.
        // SAFETY: plain data; the buffer and `overlapped` outlive the read.
        let (mut overlapped, mut input): (OVERLAPPED, _) = (unsafe { std::mem::zeroed() }, [0u8; 8]);
        overlapped.hEvent = event;
        let mut count = 0;
        unsafe {
            ReadFile(pad, input.as_mut_ptr(), 8, std::ptr::null_mut(), &mut overlapped);
            assert_ne!(WriteFile(far, [7u8; 8].as_ptr(), 8, &mut count, std::ptr::null_mut()), 0);
            assert_ne!(GetOverlappedResultEx(pad, &overlapped, &mut count, 5_000, 0), 0);
        }
        assert_eq!((count, input), (8, [7; 8]));
        assert_ne!(output.check(), Sending::Free, "the output report went out unread");

        // It is given up after a while, and the next goes out whole.
        std::thread::sleep(Duration::from_millis(u64::from(WRITE_MS) + 20));
        output.check();
        assert_eq!(output.check(), Sending::Free);
        assert!(output.start(vec![2; 48]));
        let mut got = [0u8; 48];
        // SAFETY: the buffer is as long as we say.
        assert_ne!(unsafe { ReadFile(far, got.as_mut_ptr(), 48, &mut count, std::ptr::null_mut()) }, 0);
        assert_eq!((count, got), (48, [2; 48]));
        assert_eq!(output.check(), Sending::Free);
        drop(output);
        // SAFETY: ours, and nothing uses them any more.
        for handle in [event, wrote, far, pad] {
            unsafe { CloseHandle(handle) };
        }
    }

    /// Windows sizes each report buffer for its top-level HID collection.
    /// The calibration and pairing reports use the same feature buffer; an
    /// output report is written as long as `output`, 0 when the pad
    /// declares none (then it does not rumble).
    pub(super) struct Reports {
        pub(super) input: Vec<u8>,
        pub(super) feature: Vec<u8>,
        pub(super) output: usize,
    }

    impl Reports {
        fn for_device(handle: HANDLE) -> Option<Self> {
            let mut data = 0;
            // SAFETY: the device is open and the output is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return None;
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released after its last use.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            unsafe { HidD_FreePreparsedData(data) };
            if status != HIDP_STATUS_SUCCESS
                || caps.InputReportByteLength == 0
                || caps.FeatureReportByteLength == 0
            {
                return None;
            }
            Some(Self {
                input: vec![0; usize::from(caps.InputReportByteLength)],
                feature: vec![0; usize::from(caps.FeatureReportByteLength)],
                output: usize::from(caps.OutputReportByteLength),
            })
        }
    }

    /// Feature report `id` into `buffer` (its first byte), `false` when the
    /// pad did not answer. A round trip to the pad, so over Bluetooth it also
    /// tells whether the pad is still there.
    fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        buffer[0] = id;
        // SAFETY: the buffer is as long as we say.
        unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
    }

    /// Asks for the calibration report: it switches a pad on Bluetooth to
    /// full reports (DualSense 0x31, DualShock 4 0x11), again after it
    /// reconnected; over USB it changes nothing. `false` when the pad did
    /// not answer.
    pub(super) fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
        feature(handle, pad.full_reports_feature(), buffer)
    }

    /// The pad's Bluetooth address, `None` when it does not tell: from its
    /// pairing report, or for a DualShock 4 on Bluetooth (no pairing report
    /// there) from the serial number Windows gives the device.
    fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
        if pad == Sony::DualShock4 && bluetooth {
            let mut serial = [0u16; 128];
            // SAFETY: the buffer is as long as we say, in bytes.
            let ok = unsafe {
                HidD_GetSerialNumberString(
                    handle,
                    serial.as_mut_ptr().cast(),
                    size_of_val(&serial) as u32,
                )
            };
            let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
            return ok
                .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
                .flatten();
        }
        feature(handle, pad.pairing_feature(), buffer)
            .then(|| mac(buffer))
            .flatten()
    }

    /// Writes one output report, waiting at most [`WRITE_MS`] for it;
    /// `false` when it did not go out (the reader then notices a pad that
    /// went away on its own).
    pub(super) fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        // SAFETY: the report and `overlapped` outlive the write: every way
        // out below waits for it to end first.
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        // SAFETY: the write started above.
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return true;
        }
        // SAFETY: cancel the write and wait for it to end, so nothing reads
        // the report once we return.
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    /// What became of the last output report.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Sending {
        /// Still going out: the next one waits.
        Busy,
        /// None is on its way.
        Free,
        /// It did not go out.
        Failed,
    }

    /// The output report on its way to the pad, one at a time, while the
    /// reader reads on. Waiting for each here held the input back: in a fight
    /// the motors, trigger effects and light bar change nearly every frame,
    /// and over Bluetooth a report can take many input reports' time, so
    /// presses came late the more the pad had to shake.
    struct Output {
        handle: HANDLE,
        event: HANDLE,
        /// Boxed, and the report not touched while it goes out: Windows
        /// reads and writes both until the write ends.
        overlapped: Box<OVERLAPPED>,
        report: Vec<u8>,
        /// When the one on its way was started.
        started: Option<Instant>,
    }

    impl Output {
        /// `event`: a manual-reset event of this writer's alone.
        fn new(handle: HANDLE, event: HANDLE) -> Self {
            // SAFETY: plain data.
            let overlapped = Box::new(unsafe { std::mem::zeroed() });
            Self { handle, event, overlapped, report: Vec::new(), started: None }
        }

        /// Starts `report`; `false` when it cannot be. Only while [`Sending::Free`].
        fn start(&mut self, report: Vec<u8>) -> bool {
            debug_assert!(self.started.is_none());
            self.report = report;
            // SAFETY: plain data; only the event is set.
            *self.overlapped = unsafe { std::mem::zeroed() };
            self.overlapped.hEvent = self.event;
            // SAFETY: the report and `overlapped` stay as they are until the
            // write ended: `check` and `stop` alone clear `started`, and
            // dropping this stops it first.
            let started = unsafe {
                WriteFile(
                    self.handle,
                    self.report.as_ptr(),
                    self.report.len() as u32,
                    std::ptr::null_mut(),
                    &mut *self.overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                return false;
            }
            self.started = Some(Instant::now());
            true
        }

        /// Looks at the last report without waiting for it; one that took
        /// longer than [`WRITE_MS`] is given up.
        fn check(&mut self) -> Sending {
            let Some(started) = self.started else {
                return Sending::Free;
            };
            let mut put = 0;
            // SAFETY: the write started in `start`.
            if unsafe { GetOverlappedResultEx(self.handle, &*self.overlapped, &mut put, 0, 0) } != 0 {
                self.started = None;
                return Sending::Free;
            }
            // SAFETY: plain query.
            if matches!(unsafe { GetLastError() }, ERROR_IO_INCOMPLETE | WAIT_TIMEOUT) {
                if started.elapsed() < Duration::from_millis(u64::from(WRITE_MS)) {
                    return Sending::Busy;
                }
                self.stop();
            }
            self.started = None;
            Sending::Failed
        }

        /// Gives up the report on its way, if one is, and waits for it to end.
        fn stop(&mut self) {
            if self.started.take().is_none() {
                return;
            }
            let mut put = 0;
            // SAFETY: the write started in `start`; nothing reads the report
            // or `overlapped` once this returned.
            unsafe {
                CancelIoEx(self.handle, &*self.overlapped);
                GetOverlappedResult(self.handle, &*self.overlapped, &mut put, 1);
            }
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            self.stop();
        }
    }

    /// A Bluetooth DualSense's own write handle for haptics/speaker reports, apart
    /// from its reader's.
    pub(in super::super) struct BluetoothHaptics {
        id: u64,
        handle: HANDLE,
        event: HANDLE,
        length: usize,
        headphones: Arc<AtomicBool>,
    }

    impl BluetoothHaptics {
        /// The first open Bluetooth DualSense, opened again for writing.
        pub(in super::super) fn open() -> Option<BluetoothHaptics> {
            if RELEASING.load(Ordering::Acquire) {
                return None;
            }
            let (id, path, headphones) = lock()
                .iter()
                .find(|pad| pad.bluetooth_dualsense && !pad.releasing)
                .map(|pad| (pad.id, pad.path.clone(), Arc::clone(&pad.headphones)))?;
            let (handle, reports, _, _) = open(&path)?;
            // SAFETY: unnamed manual-reset event; no security attributes.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() || reports.output == 0 {
                // SAFETY: handles created above; not handed out.
                unsafe {
                    if !event.is_null() {
                        CloseHandle(event);
                    }
                    CloseHandle(handle);
                }
                return None;
            }
            ACTIVE_BT_PAD.store(id, Ordering::Release);
            Some(BluetoothHaptics {
                id,
                handle,
                event,
                length: reports.output,
                headphones,
            })
        }

        pub(in super::super) fn length(&self) -> usize {
            self.length
        }

        pub(in super::super) fn headphones(&self) -> bool {
            self.headphones.load(Ordering::Acquire)
        }

        /// Waits for the report to go out, and for nothing else: the reader's
        /// own ([`Output`]) are queued by Windows beside these.
        pub(in super::super) fn send(&self, report: &[u8]) -> bool {
            write(self.handle, self.event, report)
        }

        pub(in super::super) fn connected(&self) -> bool {
            !RELEASING.load(Ordering::Acquire)
                && lock().iter().any(|pad| pad.id == self.id && !pad.releasing)
        }
    }

    impl Drop for BluetoothHaptics {
        fn drop(&mut self) {
            let _ = ACTIVE_BT_PAD.compare_exchange(
                self.id,
                u64::MAX,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            // SAFETY: owned exclusively by this struct.
            unsafe {
                CloseHandle(self.event);
                CloseHandle(self.handle);
            }
        }
    }

    /// Opens the pads not open yet, each with a reader thread.
    fn scan() {
        if RELEASING.load(Ordering::Acquire) {
            return;
        }
        let mut paths = hid_paths();
        sort_paths_usb_first(&mut paths);
        {
            let pads = lock();
            // A twin whose pad went away is opened again: over USB, say,
            // after the Bluetooth link dropped with the cable still in.
            TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(path, mac)| {
                    paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
                });
        }
        for path in paths {
            if RELEASING.load(Ordering::Acquire) {
                return;
            }
            // Cheap filter before opening anything: Sony's vendor id is in
            // the path, as `vid_054c` (USB) or `vid&0002054c` (Bluetooth).
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            if lock().iter().any(|pad| pad.path == path)
                || TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .any(|(twin, _)| *twin == path)
            {
                continue;
            }
            let Some((handle, mut reports, pad, dongle)) = open(&path) else {
                continue;
            };
            // The Bluetooth HID service in the path; reports longer than USB's
            // 64 bytes are Bluetooth's too.
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            let link = Link {
                pad,
                dongle,
                bluetooth,
            };
            let name = pad.name();
            // A paired pad that is switched off can still be listed over
            // Bluetooth, and the DualShock 4 adapter without a pad: it does
            // not answer.
            if !full_reports(handle, pad, &mut reports.feature) {
                tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            }
            let imu_cal=if pad==Sony::DualSense {Calibration::from_feature(&reports.feature)}else{Calibration::default()};
            let mac = address(handle, pad, bluetooth, &mut reports.feature);
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let raw = handle as usize;
            let id = {
                let mut pads = lock();
                if RELEASING.load(Ordering::Acquire) {
                    None
                } else {
                    let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
                    (!twin).then(|| {
                        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                        pads.push(Pad {
                            id,
                            handle: raw,
                            path: path.clone(),
                            mac,
                            state: None,
                            touch_pulse: None,
            imu: Latest::default(), imu_cal,
                            rumble: Motors::default(),
                            releasing: false,
                            wired_dualsense: pad == Sony::DualSense && !bluetooth,
                            bluetooth_dualsense: pad == Sony::DualSense
                                && bluetooth
                                && reports.output > 0,
                            headphones: Arc::new(AtomicBool::new(false)),
                        });
                        id
                    })
                }
            };
            let Some(id) = id else {
                if !RELEASING.load(Ordering::Acquire) {
                    tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
                    if let Some(mac) = mac {
                        TWINS
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((path, mac));
                    }
                }
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            };
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
            let was_connected = CONNECTED_NOW.swap(true, Ordering::AcqRel);
            sync_active_hooks();
            super::super::haptics::on_playstation_connected();
            if !was_connected && enabled() {
                tracing::info!(
                    "PlayStation pad active: DualSense adaptive triggers, light bar, R2 notch, and PS5 rumble curve enabled"
                );
            }
            if let Err(error) = std::thread::Builder::new()
                .name("PlayStation pad reader".into())
                .spawn(move || read(raw as HANDLE, id, link, reports))
            {
                on_pad_disconnected(id);
                // SAFETY: just opened, and no reader has it.
                unsafe { CloseHandle(handle) };
                tracing::warn!(%error, "could not start a PlayStation pad reader");
            }
        }
        // If a paired-but-asleep Bluetooth pad was listed at startup without
        // answering, keep `CONNECTED_NOW` synced to actually open pads so Xbox
        // controllers keep their stock rumble curve while no PS pad is awake.
        let any_open = !lock().is_empty();
        if CONNECTED_NOW.swap(any_open, Ordering::AcqRel) != any_open {
            sync_active_hooks();
        }
    }

    /// What a reader needs to know about its pad.
    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        /// The DualShock 4 adapter, which reports while no pad is paired.
        dongle: bool,
        bluetooth: bool,
    }

    /// Reads reports until the pad goes away, then forgets it. Between
    /// reports it sends the pad the motor speeds the title asked for, when
    /// they changed: here rather than on the title's thread, which a write
    /// to a pad that went quiet would hold up.
    fn read(handle: HANDLE, id: u64, link: Link, mut reports: Reports) {
        let Link {
            pad: kind,
            dongle,
            bluetooth,
        } = link;
        // Sets the state (and optional touchpad pulse update), returning the
        // motor speeds the title wants.
        let set = |state: Option<PadState>, pulse: Option<Option<(u32, Instant)>>, motion:Option<(Instant,Raw)>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                if let Some((when, raw))=motion {pad.imu.update(when,Some(raw));}else{pad.imu=Latest::default();}
                if let Some(pulse) = pulse {
                    pad.touch_pulse = pulse;
                }
                pad.rumble
            })
        };
        let touchpad_mode = super::super::touchpad::mode();
        let mut touchpad = super::super::touchpad::TouchpadTracker::new();
        // SAFETY: unnamed manual-reset events; no security attributes.
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        // The speeds and effects the pad was sent last (a new connection's
        // motors are still) and the ones the title wants.
        let mut sent = (0, 0);
        let mut request = Motors::default();
        // A pad keeps the last trigger effect it was sent (a run that ended,
        // or crashed, with one set leaves it stiff); as if one were set, so
        // the first report releases both triggers.
        let mut sent_triggers = Triggers {
            left: [0xFF; 11],
            right: [0xFF; 11],
        };
        let mut sent_lightbar: Option<[u8; 3]> = None;
        let mut focus_resync = super::super::xbox_led::FocusResync::new();
        let mut light_again = false;
        let mut sent_path: Option<AudioPath> = None;
        let mut sent_haptics_mode: Option<bool> = None;
        let pad_headphones = lock()
            .iter()
            .find(|pad| pad.id == id)
            .map(|pad| Arc::clone(&pad.headphones))
            .unwrap_or_default();
        let mut headphones = false;
        let is_dualsense = kind == Sony::DualSense;
        let mut write_failed = false;
        let mut output = Output::new(handle, wrote);
        // Clear any leftover adaptive-trigger resistance from a previous
        // session before the title sets new effects (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output);
        let mut told_at = Instant::now();
        let why = 'pad: loop {
            if RELEASING.load(Ordering::Acquire) {
                break 'pad "exiting";
            }
            if event.is_null() {
                break 'pad "no event";
            }
            let wanted = request.speeds();
            let wanted_triggers = triggers();
            let lightbar = lightbar();
            let clearing_title = lightbar.is_none() && sent_lightbar.is_some();
            let outgoing_lightbar = if clearing_title {
                Some(super::LIGHTBAR_DEFAULT)
            } else {
                lightbar
            };
            // Asked every time, and kept until a report carries it: this runs
            // while one is on its way too.
            let due = focus_resync.take_due(super::super::xbox_led::focus_resync_gen(), Instant::now());
            light_again = lightbar.is_some() && (light_again || due);
            let need_lightbar =
                clearing_title || lightbar.is_some() && (lightbar != sent_lightbar || light_again);
            let speaker_active = if bluetooth {
                ACTIVE_BT_PAD.load(Ordering::Acquire) == id
                    && super::super::haptics::speaker_live_for(true)
            } else {
                super::super::haptics::speaker_live_for(false)
            };
            let wanted_path = if is_dualsense {
                audio_path(speaker_active, headphones)
            } else {
                AudioPath::Jack
            };
            let need_path = should_send_audio_path(is_dualsense, sent_path, wanted_path);
            let haptics_mode =
                kind == Sony::DualSense && super::super::haptics::streaming(bluetooth);
            if haptics_mode {
                super::super::haptics::set_motors(wanted);
            } else if sent_haptics_mode == Some(true) {
                super::super::haptics::set_motors((0, 0));
            }
            let need_mode = sent_haptics_mode != Some(haptics_mode);
            let repeat = super::told_again(super::BESIDE.load(Ordering::Relaxed), haptics_mode, told_at.elapsed());
            let sending = output.check();
            let mut failed = sending == Sending::Failed;
            // While one is on its way the newest is kept for the report after
            // it: this runs again at the pad's next input report.
            if (wanted != sent
                || wanted_triggers != sent_triggers
                || need_lightbar
                || need_path
                || need_mode
                || repeat)
                && sending != Sending::Busy
                && reports.output > 0
                && !wrote.is_null()
            {
                let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
                sent = wanted;
                told_at = Instant::now();
                sent_triggers = wanted_triggers;
                sent_lightbar = lightbar;
                light_again = false;
                sent_haptics_mode = Some(haptics_mode);
                let mut report = output_report(
                    kind,
                    bluetooth,
                    reports.output,
                    (!haptics_mode).then_some(wanted),
                    outgoing_triggers,
                    outgoing_lightbar,
                );
                if need_path {
                    with_audio_path(&mut report, kind, bluetooth, wanted_path);
                    sent_path = Some(wanted_path);
                    tracing::info!(
                        speaker = wanted_path == AudioPath::Speaker,
                        headphones,
                        "PlayStation pad audio: channels 1 and 2 to the {}",
                        match wanted_path {
                            AudioPath::Speaker => "speaker",
                            AudioPath::Jack => "headphone jack",
                        }
                    );
                }
                failed |= !output.start(report);
            }
            if failed && !write_failed && !RELEASING.load(Ordering::Acquire) {
                write_failed = true;
                tracing::info!(
                    pad = kind.name(),
                    bluetooth,
                    "a PlayStation pad rumble report did not go out"
                );
            }
            if RELEASING.load(Ordering::Acquire) {
                break 'pad "exiting";
            }
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            // SAFETY: the buffer and `overlapped` outlive the read: every way
            // out below waits for it to end first.
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad if RELEASING.load(Ordering::Acquire) {
                    "exiting"
                } else {
                    "read failed"
                };
            }
            loop {
                // SAFETY: the read started above.
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                // SAFETY: plain query.
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad if RELEASING.load(Ordering::Acquire) {
                        "exiting"
                    } else {
                        "read failed"
                    };
                }
                if RELEASING.load(Ordering::Acquire) {
                    // SAFETY: cancel the read and wait for it to end before leaving.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "exiting";
                }
                // Silent: whatever was held is not held any more, and the
                // pad may be gone without the read failing.
                touchpad.reset();
                set(None, Some(None),None);
                if !full_reports(handle, kind, &mut reports.feature) {
                    // SAFETY: cancel the read and wait for it to end, so
                    // nothing writes into the input buffer once we return.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            headphones = headphones_in(kind, report, bluetooth);
            pad_headphones.store(headphones, Ordering::Release);
            // The adapter without a pad: nothing held, and no pad listed.
            let mut pulse_update: Option<Option<(u32, Instant)>> = None;
            let state = if dongle && dongle_empty(report) {
                touchpad.reset();
                pulse_update = Some(None);
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(|mut state| {
                    if touchpad_mode != super::super::touchpad::TouchpadMode::Off {
                        let packets =
                            super::super::touchpad::parse_report(kind, report, bluetooth);
                        let (create_held, click_held) = raw_clicks(kind, report, bluetooth);
                        let now = Instant::now();
                        let out = touchpad.update(
                            touchpad_mode,
                            &packets,
                            click_held,
                            crate::mouselook::map_active(),
                            false, // VODKA: no F10 settings overlay
                            now,
                        );
                        if out.click_as_menu {
                            apply_split_click(&mut state, create_held);
                        }
                        // VODKA: the map's touchpad pan and pinch zoom are not
                        // ported (VODKA's map hooks differ from LarpCity's
                        // `mapmouse`); on the map the touchpad does nothing.
                        let _ = (out.map_pan, out.map_zoom);
                        if out.clear_pulse {
                            pulse_update = Some(None);
                        }
                        if out.pulse_buttons != 0 {
                            pulse_update = Some(Some((
                                out.pulse_buttons,
                                now + super::super::touchpad::PULSE_DURATION,
                            )));
                        }
                    }
                    Some(state)
                })
            };
            let motion=if kind==Sony::DualSense && super::super::gyro::sensor_wanted(){
                let touches=super::super::touchpad::parse_report(kind,report,bluetooth);
                let touched=touches.as_slice().last().is_some_and(|f|f.points.iter().any(Option::is_some));
                Raw::read(report,bluetooth,touched).map(|r|(Instant::now(),r))
            }else{None};
            if let Some(state) = state
                && let Some(asked) = set(state, pulse_update,motion)
            {
                request = asked;
            }
        };
        // Before the reports below, which use its event, and before the
        // handles close.
        drop(output);
        if RELEASING.load(Ordering::Acquire) {
            if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
                pad.releasing = true;
            }
            if reports.output > 0 && !wrote.is_null() {
                let mut report =
                    release_report(kind, bluetooth, reports.output, sent_lightbar.is_some());
                if is_dualsense {
                    with_audio_path(&mut report, kind, bluetooth, AudioPath::Jack);
                }
                let _ = write(handle, wrote, &report);
            }
        }
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            "PlayStation pad disconnected"
        );
        // Release adaptive triggers before closing the HID handle so resistance
        // does not stick until the pad is power-cycled (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output);
        on_pad_disconnected(id);
        // SAFETY: ours, and nothing uses them any more.
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
            CloseHandle(handle);
        }
    }

    /// Writes DualSense `effect_off` (mode `0x05`) on both triggers. No-op for
    /// DualShock 4 or when output reports / write event are unavailable.
    fn release_adaptive_triggers(
        handle: HANDLE,
        wrote: HANDLE,
        kind: Sony,
        bluetooth: bool,
        output_len: usize,
    ) {
        if kind != Sony::DualSense || output_len == 0 || wrote.is_null() {
            return;
        }
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        let report = rumble_report_with_lightbar(kind, bluetooth, output_len, 0, 0, off, None);
        if !write(handle, wrote, &report) {
            tracing::debug!(
                pad = kind.name(),
                bluetooth,
                "DualSense adaptive-trigger release report did not go out"
            );
        }
    }

    /// The pad at `path` opened for reading and writing, which pad it is and
    /// whether it is the DualShock 4 adapter; `None` when it is something
    /// else or cannot be opened.
    pub(super) fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: plain query.
            if unsafe { GetLastError() } == windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!("a PlayStation pad is there, but another program keeps it for itself (HidHide, or DS4Windows' exclusive mode): no adaptive triggers, and no haptics over Bluetooth");
                });
            }
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: an open device and room for its attributes.
        let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
            .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
            .flatten();
        if let Some(pad) = ours
            && let Some(reports) = Reports::for_device(handle)
        {
            let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
            return Some((handle, reports, pad, dongle));
        }
        // SAFETY: just opened.
        unsafe { CloseHandle(handle) };
        None
    }

    /// The device paths of the HID devices present, without terminators
    /// (also [`super::super::generic`]'s scan).
    pub(in super::super) fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: plain queries into buffers we own; the list is destroyed
        // before returning.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == INVALID_HANDLE_VALUE as isize {
                return paths;
            }
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..std::mem::zeroed()
                };
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut size = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // u64s keep the detail's alignment.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (size as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let wide = std::slice::from_raw_parts(start, room);
                let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
                paths.push(wide[..end].to_vec());
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_open_map_releases_the_last_trigger_effect_and_gives_it_back() {
        let gun = Triggers { left: [0; 11], right: zone_effect(0x26, 5, 40) };
        let on_map = off_the_map(gun, true);
        assert_eq!(on_map, Triggers::default());
        assert_eq!(resolve_trigger_transition(gun, on_map).right, effect_off());
        assert_eq!(off_the_map(gun, false), gun);
    }

    /// An effect the title keeps on one trigger leaves the other trigger
    /// to `SetRumble`'s level; a trigger with an effect of its own keeps it.
    #[test]
    fn an_effect_on_one_trigger_leaves_the_other_to_its_level() {
        use super::{Triggers, per_trigger};
        let mut weapon = [0u8; 11];
        weapon[..4].copy_from_slice(&[0x25, 0x44, 0x00, 0x07]);
        let mut level = [0u8; 11];
        level[0] = 0x26;
        level[9] = 40;
        let built = Triggers { left: [0; 11], right: weapon };
        let levels = Triggers { left: level, right: level };
        assert_eq!(per_trigger(built, levels), Triggers { left: level, right: weapon });
        assert_eq!(per_trigger(Triggers::default(), levels), levels, "no effect: the levels");
        assert_eq!(per_trigger(built, Triggers::default()), built, "no level: the effects");
    }

    #[test]
    fn a_playstation_pad_is_found_by_its_device_path() {
        use super::{Sony, in_path};
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let sony_other = r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(usb), Some(Sony::DualSense));
        assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
        assert_eq!(in_path(edge), Some(Sony::DualSense));
        assert_eq!(in_path(ds4), Some(Sony::DualShock4));
        assert_eq!(in_path(xbox), None);
        assert_eq!(in_path(sony_other), None);
        // Sony headphones share the vendor id: not a pad.
        let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(headphones), None);
        assert_eq!(in_path("no ids here"), None);
    }

    use super::*;

    #[test]
    fn automatic_input_prefers_the_remapper_in_any_slot_and_falls_back_to_hid() {
        let physical = PadState {
            buttons: A,
            ..PadState::default()
        };
        let remapped = PadState {
            buttons: Y,
            ..PadState::default()
        };
        let mut auto = super::super::AutoHid::default();
        let none = [None; super::super::PADS];
        let xinput = [None, None, Some(remapped), None];
        let mut read = |host, id| {
            let reports = auto.sample(Mode::Auto, &host, &[false; super::super::PADS], |out| {
                out.push((id, physical));
            });
            super::super::joined_input(Mode::Auto, &host, Some(reports[0].1))
        };
        assert_eq!(read(none, 1), physical);
        for _ in 0..4 {
            assert_eq!(read(xinput, 2), remapped);
        }
        assert_eq!(read(none, 2), physical);
    }

    #[test]
    fn a_surviving_hid_pad_keeps_its_slot_through_disconnect_and_reconnect() {
        let a = PadState {
            buttons: A,
            ..PadState::default()
        };
        let b = PadState {
            buttons: B,
            ..PadState::default()
        };
        let x = PadState {
            buttons: X,
            ..PadState::default()
        };
        let xinput = [None, Some(x), None, None];
        let mut assigned = [None; super::super::PADS];
        assert_eq!(
            slots(xinput, &mut assigned, || vec![(7, a), (8, b)]),
            [Some(a), Some(x), Some(b), None]
        );
        assert_eq!(
            slots(xinput, &mut assigned, || vec![(8, b)]),
            [None, Some(x), Some(b), None]
        );
        assert_eq!(
            slots(xinput, &mut assigned, || vec![(8, b), (9, a)]),
            [Some(a), Some(x), Some(b), None]
        );
    }

    #[test]
    fn the_pairing_report_holds_the_address() {
        let mut pairing = [0u8; 20];
        pairing[0] = 0x09;
        pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));
        // a pad that answered with nothing cannot be told apart
        assert_eq!(mac(&[0x09; 1]), None);
        assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_usb_report_reads_as_a_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[0, 255, 128, 128]); // left stick: left, down
        report[5] = 255; // L2
        report[8] = 0x20 | 2; // cross, D-pad right
        report[9] = 0x20 | 0x01; // options, L1
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.left_trigger),
            (-1.0, -1.0, 1.0)
        );
        assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
    }

    #[test]
    fn bluetooth_reports_read_one_byte_further_in() {
        let mut report = [0u8; 78];
        report[0] = 0x31;
        report[2..6].copy_from_slice(&[128, 0, 255, 128]); // left up, right right
        report[7] = 255; // R2
        report[9] = 0x80 | 8; // triangle, D-pad centred
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, Y);
        assert_eq!(
            (pad.left_y, pad.right_x, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        // the same bytes over USB are not a pad report
        assert_eq!(parse(Sony::DualSense, &report, false), None);
    }

    #[test]
    fn the_short_bluetooth_report_reads_too() {
        let mut report = [0u8; 78];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        report[5] = 0x40 | 4; // circle, D-pad down
        report[7] = 0x02; // touchpad click
        report[8] = 128; // L2 halfway
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, B | DOWN | VIEW);
        assert!((pad.left_trigger - 0.5).abs() < 0.01);
    }

    #[test]
    fn a_centred_stick_reads_exactly_zero_and_the_ends_reach_one() {
        assert_eq!(stick_axis(128), 0.0);
        assert_eq!((stick_axis(0), stick_axis(255)), (-1.0, 1.0));
        assert_eq!((stick_axis(64), stick_axis(192)), (-0.5, 64.0 / 127.0));
        // Monotonic, and symmetric in sign about the centre.
        for v in 0..255u8 {
            assert!(stick_axis(v) < stick_axis(v + 1), "{v}");
        }
        assert!((1..=127u8).all(|d| stick_axis(128 - d) < 0.0 && stick_axis(128 + d) > 0.0));
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!((pad.left_x, pad.left_y, pad.right_x, pad.right_y), (0.0, 0.0, 0.0, 0.0));
    }

    // Ported from VIscosity's hid.rs tests (commit d8db7a0), adapted to
    // this reader: sticks centre at 128 here, which reads as exactly 0.

    /// A DualSense USB report: sticks, triggers, counter, three button
    /// bytes, the rest zero.
    fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5..7].copy_from_slice(&triggers);
        r[8..11].copy_from_slice(&buttons);
        r
    }

    fn at_rest(v: f32) -> bool {
        v.abs() < 0.01
    }

    #[test]
    fn a_dualsense_on_usb_reads_as_a_console_pad() {
        // Cross, R1, Options, D-pad down-left; left stick fully up and
        // left, right stick at rest, L2 full.
        let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
        let pad = parse(Sony::DualSense, &r, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
        assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
        assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
    }

    #[test]
    fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
        // The full report: the USB layout one byte later.
        let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
        let mut full = vec![0x31, 0x00];
        full.extend(&usb[1..]);
        full.resize(78, 0);
        let pad = parse(Sony::DualSense, &full, true).unwrap();
        assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
        assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
            (1.0, -1.0, -1.0, -1.0)
        );
        // The short report before the full ones are asked for: buttons
        // before triggers.
        let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
        let pad = parse(Sony::DualSense, &short, true).unwrap();
        assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
        assert_eq!(pad.right_trigger, 1.0);
    }

    #[test]
    fn a_dualshock_4_reads_on_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
        usb[5] = 0x40 | 2; // circle, D-pad right
        usb[6] = 0x10 | 0x80; // share, R3
        usb[7] = 0x02; // touchpad click
        usb[8] = 0;
        usb[9] = 255;
        let pad = parse(Sony::DualShock4, &usb, false).unwrap();
        assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
        assert_eq!(
            (pad.right_x, pad.right_y, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);
        // The same 0x01 report on Bluetooth, before the full ones: the 10
        // bytes the pad sends then.
        assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));
        // The full Bluetooth report: two bytes further in.
        let mut bt = vec![0x11, 0xC0, 0x00];
        bt.extend(&usb[1..]);
        bt.resize(547, 0);
        assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));
        // Reports that are not input state, or too short.
        assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
        assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
        assert_eq!(parse(Sony::DualSense, &[], false), None);
        // A DualShock 4 report is not a DualSense's, nor the other way.
        assert_eq!(parse(Sony::DualSense, &bt, true), None);
        assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
    }

    #[test]
    fn the_adapter_without_a_pad_reads_as_no_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        assert!(!dongle_empty(&report));
        report[31] = 0x04;
        assert!(dongle_empty(&report));
        // only the 64-byte USB report says so
        assert!(!dongle_empty(&report[..32]));
    }

    #[test]
    fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
        let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
        assert_eq!(serial_mac("abcdef123456"), pairing);
        assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
        assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
        assert_eq!(serial_mac("000000000000"), None);
        assert_eq!(serial_mac("abcdef12345"), None);
        assert_eq!(serial_mac("abcdef1234567"), None);
        assert_eq!(serial_mac("Wireless Controller"), None);
        assert_eq!(serial_mac(""), None);
    }

    #[test]
    fn the_crc_is_ieee_crc_32() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
    }

    #[test]
    fn rumble_reports_put_the_motors_where_sony_reads_them() {
        let r = rumble_report(Sony::DualSense, false, 48, 0xFF00, 0x8000, Triggers::default());
        assert_eq!(r.len(), 48);
        assert_eq!(&r[..5], &[0x02, 0x03, 0x00, 0x80, 0xFF]);
        let r = rumble_report(Sony::DualShock4, false, 32, 0x1000, 0x2000, Triggers::default());
        assert_eq!(r.len(), 32);
        assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);
        // Over Bluetooth the CRC ends the 78-byte report however long the
        // write is.
        for pad in [Sony::DualSense, Sony::DualShock4] {
            for length in [78, 547] {
                let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
                assert_eq!(r.len(), length);
                let crc = crc32(&[&[0xA2], &r[..74]]);
                assert_eq!(&r[74..78], &crc.to_le_bytes());
                assert!(r[78..].iter().all(|&b| b == 0));
            }
        }
        let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x00, 0x00, 0xFF]);
        let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn dualsense_reports_carry_trigger_effects() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        let r = rumble_report(Sony::DualSense, false, 48, 0, 0, triggers);
        assert_eq!(r[1], 0x03 | 0x04 | 0x08);
        assert_eq!(&r[11..22], &triggers.right);
        assert_eq!(&r[22..33], &triggers.left);

        // Bluetooth moves the shared part three bytes in, so the effects do
        // too.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0, triggers);
        assert_eq!(r[3], 0x03 | 0x04 | 0x08);
        assert_eq!(&r[13..24], &triggers.right);
        assert_eq!(&r[24..35], &triggers.left);

        // The DualShock 4 has no adaptive triggers; only the motors.
        let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
        assert_eq!(r[1], 0x01);
        assert!(r[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn trigger_levels_use_the_vibration_form_and_release_cleanly() {
        let eff = vibration(1.0);
        assert_eq!(eff[0], 0x26);
        assert_eq!(&eff[1..3], &[0xFF, 0x03]);
        assert_eq!(&eff[3..7], &[0xFF, 0xFF, 0xFF, 0x3F]);
        assert_eq!(eff[9], 80);
        assert_eq!(vibration(0.0), [0u8; 11]);

        let active = Triggers {
            left: eff,
            right: [0u8; 11],
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.left, effect_off());
        assert_eq!(released.right, [0u8; 11]);
    }

    #[test]
    fn title_presets_encode_multi_position_and_lightbar() {
        let pistol = title_presets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
        assert_eq!(pistol[0], 0x21);
        assert_eq!(&pistol[1..3], &[0xFF, 0x03]);
        // Zone 8 has strength 2 (encoded 1), others have strength 1 (encoded 0).
        let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
        assert_eq!((packed >> (3 * 8)) & 0x7, 1);
        assert_eq!((packed >> (3 * 7)) & 0x7, 0);

        let brake = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        assert_eq!(brake[0], 0x21);
        // Zones 0..=2 disabled (0), zones 3..=9 enabled -> 0b11_1111_1000 = 0x03F8.
        assert_eq!(&brake[1..3], &[0xF8, 0x03]);

        let usb = rumble_report_with_lightbar(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[2] & 0x04, 0x04);
        assert_eq!(usb[2] & 0x10, 0x10);
        assert_eq!(usb[44], 0x04);
        assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);

        let bt = rumble_report_with_lightbar(
            Sony::DualSense,
            true,
            547,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[4] & 0x04, 0x04);
        assert_eq!(bt[46], 0x04);
        assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
    }

    #[test]
    fn dualshock4_lightbar_report_sets_rgb_over_usb_and_bluetooth_and_resets_on_exit() {
        // USB report 0x05: flags at [1] (0x01 rumble | 0x02 LED = 0x03), RGB at [6..9].
        let usb = rumble_report_with_lightbar(
            Sony::DualShock4,
            false,
            32,
            0x8000,
            0x4000,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[0], 0x05);
        assert_eq!(usb[1], 0x03);
        assert_eq!((usb[4], usb[5]), (0x40, 0x80));
        assert_eq!(&usb[6..9], &title_presets::LIGHTBAR_MAGENTA);

        // Bluetooth report 0x11: flags at [3] (0x03), RGB at [8..11], valid CRC-32 at [74..78].
        let bt = rumble_report_with_lightbar(
            Sony::DualShock4,
            true,
            547,
            0x2000,
            0x1000,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[0], 0x11);
        assert_eq!(bt[1], 0xC0);
        assert_eq!(bt[3], 0x03);
        assert_eq!((bt[6], bt[7]), (0x10, 0x20));
        assert_eq!(&bt[8..11], &title_presets::LIGHTBAR_RED);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());

        // Exit release with reset_lightbar = true restores default PlayStation blue.
        let reset_usb = release_report(Sony::DualShock4, false, 32, true);
        assert_eq!(reset_usb[1], 0x03);
        assert_eq!((reset_usb[4], reset_usb[5]), (0, 0));
        assert_eq!(&reset_usb[6..9], &LIGHTBAR_DEFAULT);

        // Without a lightbar colour, LED flag stays clear (0x01).
        let no_led = rumble_report(Sony::DualShock4, false, 32, 0x8000, 0, Triggers::default());
        assert_eq!(no_led[1], 0x01);
        assert_eq!(&no_led[6..9], &[0, 0, 0]);
    }

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0268), None); // DualShock 3
        assert_eq!(Sony::of(0x045E, 0x0B12), None);
    }

    #[test]
    fn env_parsers_trim_cmd_trailing_spaces() {
        // Windows cmd `set VAR=0 && ...` leaves a trailing space on the value.
        assert_eq!(parse_trigger_setting(None), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("")), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("   ")), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("0")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("0 ")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some(" off ")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("FALSE")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("1 ")), TriggerSetting::ForceOn);
        assert_eq!(parse_trigger_setting(Some(" true ")), TriggerSetting::ForceOn);
        assert_eq!(parse_trigger_setting(Some("2 ")), TriggerSetting::Test);
        assert_eq!(parse_trigger_setting(Some(" 3 ")), TriggerSetting::Demo);

        assert_eq!(parse_dualsense_mode(None), Mode::Auto);
        assert_eq!(parse_dualsense_mode(Some("0 ")), Mode::Off);
        assert_eq!(parse_dualsense_mode(Some(" off ")), Mode::Off);
        assert_eq!(parse_dualsense_mode(Some("1 ")), Mode::Both);
        assert_eq!(parse_dualsense_mode(Some(" Native ")), Mode::Native);
        assert_eq!(parse_dualsense_mode(Some("oops")), Mode::Auto);

        assert!(parse_flag(Some("1")));
        assert!(parse_flag(Some("1 ")));
        assert!(parse_flag(Some(" true ")));
        assert!(!parse_flag(Some("0 ")));
        assert!(!parse_flag(None));

        assert!(parse_wall_mode(Some("wall")));
        assert!(parse_wall_mode(Some("wall ")));
        assert!(parse_wall_mode(Some(" WALL ")));
        assert!(!parse_wall_mode(Some("0 ")));
        assert!(!parse_wall_mode(None));

        let wall = vibration_for_mode(1.0, true);
        assert_eq!(wall[0], 0x21);
        assert_eq!(wall[9], 0);
        let vib = vibration_for_mode(1.0, false);
        assert_eq!(vib[0], 0x26);
        assert_eq!(vib[9], 80);
    }

    #[test]
    fn exit_release_report_releases_both_triggers_and_stops_motors() {
        let usb = release_report(Sony::DualSense, false, 48, false);
        assert_eq!(usb[0], 0x02);
        assert_eq!(usb[1], 0x03 | 0x04 | 0x08);
        assert_eq!(usb[2] & 0x04, 0); // lightbar untouched
        assert_eq!((usb[3], usb[4]), (0, 0)); // motors off
        assert_eq!(&usb[11..22], &effect_off()); // R2 off (0x05)
        assert_eq!(&usb[22..33], &effect_off()); // L2 off (0x05)

        let bt = release_report(Sony::DualSense, true, 547, true);
        assert_eq!(bt[0], 0x31);
        assert_eq!(bt[3], 0x03 | 0x04 | 0x08);
        assert_eq!(bt[4] & 0x04, 0x04); // lightbar reset requested
        assert_eq!((bt[5], bt[6]), (0, 0));
        assert_eq!(&bt[13..24], &effect_off());
        assert_eq!(&bt[24..35], &effect_off());
        assert_eq!(bt[46], 0);
        assert_eq!(&bt[47..50], &LIGHTBAR_DEFAULT);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());

        let ds4 = release_report(Sony::DualShock4, false, 32, false);
        assert_eq!(&ds4[..6], &[0x05, 0x01, 0x00, 0x00, 0x00, 0x00]);
    }

    #[cfg(windows)]
    fn pads() -> Vec<(u64, PadState)> {
        let mut out = Vec::new();
        pads_into(&mut out);
        out
    }

    /// With a pad connected: sends the fixed test effect (feedback on the
    /// right trigger, a weapon stop on the left) for a few seconds. A pad that
    /// takes it is easy to tell from one that does not.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p larp-hle connected_playstation_triggers -- --ignored --nocapture"]
    fn connected_playstation_triggers() {
        use std::time::{Duration, Instant};
        // `test_mode` is read once, and nothing else has asked yet.
        // SAFETY: this test runs by itself; no other thread reads the environment.
        unsafe { std::env::set_var("LARP_DS_TRIGGERS", "2") };
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("sending the fixed trigger effect for 8 seconds");
        std::thread::sleep(Duration::from_secs(8));
    }

    #[test]
    fn zero_strength_vibration_releases_trigger_off() {
        // #875: mode 0x26 with strength 0 must emit effect_off (0x05), not an
        // all-zones-enabled payload with force=0 (which DualSense latches stiff).
        let zero_vib = super::super::ps5_trigger::encode(super::super::ps5_trigger::Trigger::Vibration {
            position: 0,
            amplitude: 0,
            frequency: 40,
        });
        assert_eq!(zero_vib, effect_off());
        // Sub-threshold scalar rumble rounding to force=0 must not emit mode 0x26/0x21.
        assert_eq!(vibration_for_mode(0.05, false), [0u8; 11]);
        assert_eq!(vibration_for_mode(0.05, true), [0u8; 11]);
        let active = Triggers {
            left: [0; 11],
            right: vibration(0.5),
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.right, effect_off());
    }

    #[cfg(windows)]
    #[test]
    fn light_only_capture_skips_trigger_getters_and_preserves_trigger_state() {
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicU32, Ordering};
        static CALLS: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn getter(object: *const c_void) -> i32 {
            CALLS.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the synthetic effect stores the type at offset 12.
            unsafe { object.cast::<u32>().add(3).read() as i32 }
        }
        static TABLE: [unsafe extern "system" fn(*const c_void) -> i32; 2] = [getter; 2];
        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let base = (TABLE.as_ptr() as usize).min(getter as *const () as usize);
        let trigger = [TABLE.as_ptr() as usize, 2 | (1 << 32), 0, 0];
        let before = lock_triggers(&HOOKED);
        set_live_lightbar(Some("dynamic"));
        for ty in [1, 2] {
            let light = [TABLE.as_ptr() as usize, 4 | (ty << 32), 0x090807, 0];
            let objects = [trigger.as_ptr(), light.as_ptr()];
            let list = [objects.as_ptr() as usize, objects.len()];
            // SAFETY: local objects and static table match the title list layout.
            unsafe { capture(base, list.as_ptr().cast(), false) };
            assert_eq!(
                lightbar(),
                if ty == 1 { Some([7, 8, 9]) } else { None }
            );
            assert_eq!(lock_triggers(&HOOKED), before);
        }
        assert_eq!(CALLS.load(Ordering::Relaxed), 2);
        xbox_led::reset_live();
    }

    #[test]
    fn lightbar_color_parser_supports_off_and_named_presets() {
        assert_eq!(parse_lightbar_color("off"), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color(" OFF "), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color("blue"), Some(LIGHTBAR_DEFAULT));
        assert_eq!(parse_lightbar_color("#FF0080"), Some([0xFF, 0x00, 0x80]));
        assert_eq!(parse_lightbar_color("red "), Some(title_presets::LIGHTBAR_RED));
        assert_eq!(parse_lightbar_color("invalid"), None);
    }

    static STATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn live_lightbar_override_updates_and_returns_to_dynamic() {
        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                xbox_led::reset_live();
            }
        }
        let _reset = Reset;

        set_live_lightbar(Some("off"));
        assert_eq!(lightbar(), Some([0, 0, 0]));
        set_live_lightbar(Some("magenta"));
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_MAGENTA));
        set_live_lightbar(Some("blue"));
        assert_eq!(lightbar(), Some(LIGHTBAR_DEFAULT));
        set_live_lightbar(Some("dynamic"));
        assert_eq!(lightbar(), None);
        xbox_led::title(Some(title_presets::LIGHTBAR_RED));
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_RED));
    }

    #[cfg(windows)]
    #[test]
    fn live_trigger_intensity_scales_and_releases_active_effects() {
        use std::sync::atomic::Ordering;

        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                LIVE_TRIGGER_INTENSITY.store(0xFF, Ordering::Release);
                RELEASING.store(false, Ordering::Release);
                CONNECTED_NOW.store(false, Ordering::Release);
                sync_active_hooks();
                clear_effects();
            }
        }
        let _reset = Reset;

        CONNECTED_NOW.store(true, Ordering::Release);
        let weapon = super::super::ps5_trigger::encode(super::super::ps5_trigger::Trigger::Weapon {
            start: 2,
            end: 6,
            strength: 8,
        });
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers {
            left: [0; 11],
            right: weapon,
        };

        set_live_trigger_intensity("strong");
        assert_eq!(triggers().right[3], 7);
        set_live_trigger_intensity("medium");
        assert_eq!(triggers().right[3], 4);
        set_live_trigger_intensity("weak");
        assert_eq!(triggers().right[3], 2);
        set_live_trigger_intensity("off");
        assert_eq!(triggers(), Triggers::default());
        assert_eq!(
            resolve_trigger_transition(Triggers { left: [0; 11], right: weapon }, triggers()).right,
            effect_off()
        );
        // Switching back to strong restores the original full-strength effect immediately.
        set_live_trigger_intensity("strong");
        assert_eq!(triggers().right, weapon);
    }

    #[test]
    fn beside_a_remapper_a_dualsense_is_told_again_while_it_plays_haptics() {
        let (soon, late) = (std::time::Duration::from_millis(100), std::time::Duration::from_millis(300));
        assert!(told_again(true, true, late) && !told_again(true, true, soon));
        // Alone nothing is repeated; without haptics a report would stop the remapper's motors.
        assert!(!told_again(false, true, late) && !told_again(true, false, late));
    }

    #[cfg(windows)]
    #[test]
    fn the_enhanced_style_reaches_the_pad() {
        if std::env::var("LARP_DS_TRIGGER_STYLE").as_deref() != Ok("enhanced") {
            let this = concat!(module_path!(), "::the_enhanced_style_reaches_the_pad").split_once("::").unwrap().1;
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([this, "--exact"])
                .env("LARP_DS_TRIGGER_STYLE", "enhanced")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        CONNECTED_NOW.store(true, std::sync::atomic::Ordering::Release);
        let wall = |start, end, strength| super::super::ps5_trigger::encode(super::super::ps5_trigger::Trigger::Weapon { start, end, strength });
        *HOOKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers { left: [0; 11], right: wall(2, 6, 8) };
        assert_eq!(triggers().right, wall(2, 6, 8), "nothing is known of the weapon yet");
        larp_triggers::holds(0x18d5_fa97);
        assert_eq!(triggers().right, wall(3, 5, 5), "a pistol");
        // The player's strength goes for these too.
        set_live_trigger_intensity("weak");
        assert!(triggers().right[3] < wall(3, 5, 5)[3]);
    }

    #[cfg(windows)]
    #[test]
    fn shutdown_is_idempotent_uninitialized_and_through_disconnect_with_active_trigger() {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                RELEASING.store(false, Ordering::Release);
                CONNECTED_NOW.store(false, Ordering::Release);
                sync_active_hooks();
                clear_effects();
                super::super::haptics::reset_for_test();
            }
        }
        let _reset = Reset;

        // 1. Repeated shutdown when the PS5 backend was never initialized:
        //    idempotent, returns false, and never spawns the haptics thread.
        super::super::shutdown();
        super::super::shutdown();
        assert!(!super::super::stop_playstation_rumble());
        assert!(!super::super::haptics::player_started_for_test());
        assert_eq!(triggers(), Triggers::default());

        // Reset releasing flag for the active-trigger disconnect & shutdown scenarios.
        RELEASING.store(false, Ordering::Release);
        super::super::haptics::reset_for_test();

        // 2. Pad connects (partial init: state = None) while an adaptive trigger
        //    and dynamic lightbar are active, then disconnects mid-effect.
        let weapon = super::super::ps5_trigger::encode(super::super::ps5_trigger::Trigger::Weapon {
            start: 2,
            end: 6,
            strength: 8,
        });
        let active = Triggers {
            left: [0; 11],
            right: weapon,
        };
        host::insert_test_pad(9001, true);
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = active;
        xbox_led::title(Some(title_presets::LIGHTBAR_RED));
        assert_eq!(triggers(), active);
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_RED));

        host::on_pad_disconnected(9001);
        assert!(!CONNECTED_NOW.load(Ordering::Acquire));
        assert_eq!(triggers(), Triggers::default());
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_RED));
        // Any active trigger transitions cleanly to DualSense mode 0x05 (off).
        let transition = resolve_trigger_transition(active, triggers());
        assert_eq!(transition.right, effect_off());

        // Repeated shutdown after disconnect must remain a fast no-op.
        super::super::shutdown();
        super::super::shutdown();
        assert!(!super::super::stop_playstation_rumble());

        // 3. Concurrent disconnect during shutdown while a trigger is active
        //    (e.g. host_gpu_failed + PadReleaseGuard unwinding simultaneously):
        //    first shutdown wakes promptly on disconnect, second is a no-op.
        RELEASING.store(false, Ordering::Release);
        super::super::haptics::reset_for_test();
        host::insert_test_pad(9002, true);
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = active;
        let disconnector = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(15));
            let rel = release_report(Sony::DualSense, false, 48, true);
            assert_eq!(&rel[11..22], &effect_off());
            assert_eq!(&rel[22..33], &effect_off());
            host::on_pad_disconnected(9002);
        });
        let started = Instant::now();
        assert!(stop_rumble());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "shutdown should wake promptly when the pad finishes releasing"
        );
        disconnector.join().unwrap();
        // Second and third shutdown calls (e.g. PadReleaseGuard drop) are idempotent.
        super::super::shutdown();
        assert!(!stop_rumble());
        // Late `set_levels` during shutdown must not repopulate trigger state.
        set_levels(super::super::Feedback::current(), 1.0, 1.0);
        assert_eq!(triggers(), Triggers::default());
    }

    /// Another program on the same DualSense lets the triggers go, as DS4Windows does with each report of its own: the pad itself says
    /// which effects it has.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a DualSense on USB: cargo test -p larp-hle a_real_dualsense_keeps -- --ignored --nocapture"]
    fn a_real_dualsense_keeps_its_triggers_beside_a_remapper() {
        use std::time::{Duration, Instant};
        use windows_sys::Win32::{
            Devices::HumanInterfaceDevice::HidD_FlushQueue,
            Storage::FileSystem::ReadFile,
            System::{IO::{GetOverlappedResult, OVERLAPPED}, Threading::CreateEventW},
        };
        super::super::haptics::start_for_test();
        let began = Instant::now();
        while pads().is_empty() || !super::super::haptics::streaming(false) {
            assert!(began.elapsed() < Duration::from_secs(8), "no DualSense on USB");
            std::thread::sleep(Duration::from_millis(50));
        }
        let path = hid_paths().into_iter().find(|path| in_path(&String::from_utf16_lossy(path)) == Some(Sony::DualSense)).unwrap();
        let (other, reports, _, _) = host::open(&path).unwrap();
        // SAFETY: an unnamed event of ours.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        // The pad's own word for the effects on R2 and L2 (0: none).
        let effects = || {
            let (mut report, mut got) = ([0u8; 64], 0);
            // SAFETY: an open pad and room for its report; the read has ended before they go.
            unsafe {
                let mut overlapped: OVERLAPPED = std::mem::zeroed();
                overlapped.hEvent = event;
                HidD_FlushQueue(other);
                ReadFile(other, report.as_mut_ptr(), 64, std::ptr::null_mut(), &mut overlapped);
                assert!(GetOverlappedResult(other, &overlapped, &mut got, 1) != 0 && got == 64 && report[0] == 1);
            }
            report[48]
        };
        let lets_go = || {
            let off = Triggers { left: effect_off(), right: effect_off() };
            assert!(host::write(other, event, &output_report(Sony::DualSense, false, reports.output, Some((0, 0)), off, None)));
            std::thread::sleep(Duration::from_millis(100));
        };
        set_levels(super::super::Feedback::current(), 1.0, 1.0);
        std::thread::sleep(Duration::from_millis(300));
        let ours = effects();
        eprintln!("ours {ours:#04x}");
        assert_ne!(ours, 0);
        beside_remapper(false);
        lets_go();
        std::thread::sleep(Duration::from_millis(500));
        eprintln!("let go, no repeat: {:#04x}", effects());
        assert_eq!(effects(), 0, "the other program's word is the last one");
        beside_remapper(true);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(effects(), ours);
        for _ in 0..5 {
            lets_go();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(effects(), ours, "sent again");
        }
        eprintln!("kept beside the other program: {:#04x}", effects());
        assert!(host::stop_rumble());
        super::super::haptics::stop();
    }

    /// With a pad connected: rumbles each PlayStation pad for a second, then
    /// prints every change of state for `LARP_PAD_SECONDS` (default 20).
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p larp-hle connected_playstation_pads -- --ignored --nocapture"]
    fn connected_playstation_pads() {
        use std::time::{Duration, Instant};
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
        eprintln!("PlayStation pads: {ids:?}");
        for &id in &ids {
            rumble(id, super::super::Feedback::current().motors(0xFFFF, 0x8000));
        }
        std::thread::sleep(Duration::from_secs(1));
        for &id in &ids {
            rumble(id, super::super::Motors::default());
        }
        let seconds = std::env::var("LARP_PAD_SECONDS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(20);
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut last = Vec::new();
        while Instant::now() < end {
            let now = pads();
            if now != last {
                for (id, pad) in &now {
                    eprintln!(
                        "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                        pad.buttons,
                        pad.left_trigger,
                        pad.right_trigger,
                        pad.left_x,
                        pad.left_y,
                        pad.right_x,
                        pad.right_y
                    );
                }
                last = now;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    #[test]
    fn haptics_mode_output_report_clears_vibration_bits() {
        let r = output_report(Sony::DualSense, false, 48, None, Triggers::default(), None);
        assert_eq!(r[0], 0x02);
        assert_eq!(r[1] & 0x03, 0x00);
        assert_eq!(r[3], 0);
        assert_eq!(r[4], 0);
        let bt = output_report(Sony::DualSense, true, 78, None, Triggers::default(), None);
        assert_eq!(bt[0], 0x31);
        assert_eq!(bt[3] & 0x03, 0x00);
        let expected_crc = crc32(&[&[0xA2], &bt[..74]]).to_le_bytes();
        assert_eq!(&bt[74..78], &expected_crc);
    }

    #[test]
    fn the_bluetooth_buffer_is_short_and_never_out_of_range() {
        for (raw, want) in [
            (None, 64), (Some(""), 64), (Some("abc"), 64), (Some("0x10"), 64), (Some("64.5"), 64),
            (Some(" 32 "), 32), (Some("255"), 255), (Some("256"), 255), (Some("99999999999"), 255),
            (Some("0"), 16), (Some("-1"), 16), (Some("99999999999999999999999"), 64),
        ] {
            assert_eq!(parse_bluetooth_buffer(raw), want, "{raw:?}");
        }
    }

    #[test]
    fn bluetooth_haptics_report_encodes_header_samples_and_crc() {
        let mut samples = [0i8; HAPTICS_SAMPLES];
        samples[0] = 42;
        samples[HAPTICS_SAMPLES - 1] = -17;
        let r = haptics_report(5, &samples, 142);
        assert_eq!(r.len(), 142);
        assert_eq!(r[0], 0x32);
        assert_eq!(r[1], 5 << 4);
        assert_eq!(&r[2..11], &[0x91, 7, 0xFE, 0, 0, 0, 0, BT_BUFFER, 5]);
        assert_eq!(r[11], 0x92);
        assert_eq!(r[12], HAPTICS_SAMPLES as u8);
        assert_eq!(r[13], 42u8);
        assert_eq!(r[13 + HAPTICS_SAMPLES - 1], (-17i8) as u8);
        let expected_crc = crc32(&[&[0xA2], &r[..138]]).to_le_bytes();
        assert_eq!(&r[138..142], &expected_crc);
    }

    #[test]
    fn the_speaker_path_report_selects_the_pad_speaker_like_linux() {
        let mut r = release_report(Sony::DualSense, false, 48, false);
        let before = r.clone();
        with_audio_path(&mut r, Sony::DualSense, false, AudioPath::Speaker);
        assert_eq!(r[1], before[1] | 0x80 | 0x20);
        assert_eq!(r[1 + 5], 0x64);
        assert_eq!(r[1 + 7], 0x30);
        assert_eq!(r[2], before[2] | 0x80);
        assert_eq!(r[1 + 37], 0x02);
        assert_eq!(&r[3..5], &before[3..5]);
        assert_eq!(&r[11..33], &before[11..33]);
    }

    #[test]
    fn the_jack_path_report_puts_the_pad_back_to_its_default() {
        let mut back = release_report(Sony::DualSense, false, 48, false);
        with_audio_path(&mut back, Sony::DualSense, false, AudioPath::Jack);
        assert_eq!(back[1] & 0x80, 0x80);
        assert_eq!(back[1] & 0x20, 0);
        assert_eq!(back[1 + 7], 0);
        assert_eq!(back[2] & 0x80, 0);
    }

    #[test]
    fn only_a_dualsense_report_gets_an_audio_path() {
        for (pad, bluetooth, length) in [
            (Sony::DualShock4, false, 32),
            (Sony::DualShock4, true, 78),
        ] {
            let before = release_report(pad, bluetooth, length, false);
            let mut r = before.clone();
            with_audio_path(&mut r, pad, bluetooth, AudioPath::Speaker);
            assert_eq!(r, before, "{pad:?} bluetooth={bluetooth}");
        }
        let mut short_usb = vec![0x02; 32];
        with_audio_path(&mut short_usb, Sony::DualSense, false, AudioPath::Speaker);
        assert_eq!(short_usb, vec![0x02; 32]);
        let mut short_bt = vec![0x31; 70];
        with_audio_path(&mut short_bt, Sony::DualSense, true, AudioPath::Speaker);
        assert_eq!(short_bt, vec![0x31; 70]);
        let mut wrong_bt_id = vec![0x32; 78];
        with_audio_path(&mut wrong_bt_id, Sony::DualSense, true, AudioPath::Speaker);
        assert_eq!(wrong_bt_id, vec![0x32; 78]);
        let mut bt = output_report(Sony::DualSense, true, 547, None, Triggers::default(), None);
        with_audio_path(&mut bt, Sony::DualSense, true, AudioPath::Speaker);
        assert_eq!(bt[3] & 0xA0, 0xA0);
        assert_eq!(bt[4] & 0x80, 0x80);
        assert_eq!(bt[8], 0x64);
        assert_eq!(bt[10], 0x30);
        assert_eq!(bt[40], 0x02);
        assert_eq!(&bt[74..78], &crc32(&[&[0xA2], &bt[..74]]).to_le_bytes());
    }

    #[test]
    fn should_send_audio_path_only_on_dualsense_changes() {
        assert!(should_send_audio_path(true, None, AudioPath::Jack));
        assert!(should_send_audio_path(true, None, AudioPath::Speaker));
        assert!(!should_send_audio_path(true, Some(AudioPath::Jack), AudioPath::Jack));
        assert!(should_send_audio_path(true, Some(AudioPath::Jack), AudioPath::Speaker));
        assert!(!should_send_audio_path(false, None, AudioPath::Speaker));
    }

    #[test]
    fn headphones_in_the_pad_keep_its_jack() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        assert!(!headphones_in(Sony::DualSense, &usb, false));
        usb[54] = 0x01;
        assert!(headphones_in(Sony::DualSense, &usb, false));
        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[55] = 0x03;
        assert!(headphones_in(Sony::DualSense, &bt, true));
        assert!(!headphones_in(Sony::DualShock4, &usb, false));
        assert!(!headphones_in(Sony::DualSense, &usb[..40], false));
        assert_eq!(audio_path(true, false), AudioPath::Speaker);
        assert_eq!(audio_path(true, true), AudioPath::Jack);
        assert_eq!(audio_path(false, false), AudioPath::Jack);
    }

    #[test]
    fn bt_audio_path_sets_common3_offsets_and_recomputes_crc() {
        let mut r = output_report(Sony::DualSense, true, 547, None, Triggers::default(), None);
        let before = r.clone();
        with_bt_audio_path(&mut r, AudioPath::Speaker, 0x64);
        assert_eq!(r.len(), 547);
        assert_eq!(r[3], before[3] | 0x80 | 0x20);
        assert_eq!(r[4], before[4] | 0x80);
        assert_eq!(r[8], 0x64);
        assert_eq!(r[10], 0x30);
        assert_eq!(r[40], 0x02);
        let expected_crc = crc32(&[&[0xA2], &r[..74]]).to_le_bytes();
        assert_eq!(&r[74..78], &expected_crc);
        assert!(r[78..].iter().all(|&b| b == 0));

        let mut jack = r.clone();
        with_bt_audio_path(&mut jack, AudioPath::Jack, 0x64);
        assert_eq!(jack[3] & 0x80, 0x80);
        assert_eq!(jack[10], 0x00);
        let expected_jack_crc = crc32(&[&[0xA2], &jack[..74]]).to_le_bytes();
        assert_eq!(&jack[74..78], &expected_jack_crc);
        assert!(jack[78..].iter().all(|&b| b == 0));
    }

    #[test]
    fn bluetooth_audio_report_packs_0x35_and_0x36_tlvs_with_crc_and_padding() {
        let opus: Vec<u8> = (0u8..200).collect();
        let r35 = bluetooth_audio_report(0x35, 0x0A, 7, None, &opus, 547);
        assert_eq!(r35.len(), 547);
        assert_eq!(r35[0], 0x35);
        assert_eq!(r35[1], 0xA0);
        assert_eq!(&r35[2..11], &[0x91, 7, 0xFE, 0, 0, 0, 0, BT_BUFFER, 7]);
        assert_eq!(r35[11], 0x93);
        assert_eq!(r35[12], 0xC8);
        assert_eq!(&r35[13..213], opus.as_slice());
        assert_eq!(
            &r35[330..334],
            &crc32(&[&[0xA2], &r35[..330]]).to_le_bytes()
        );
        assert!(r35[334..].iter().all(|&b| b == 0));

        let mut haptics = [0i8; HAPTICS_SAMPLES];
        haptics[0] = 33;
        haptics[HAPTICS_SAMPLES - 1] = -44;
        for (report_id, proto_len) in [(0x35u8, 334usize), (0x36u8, 398usize)] {
            let r = bluetooth_audio_report(report_id, 0x03, 9, Some(&haptics), &opus, 547);
            assert_eq!(r.len(), 547);
            assert_eq!(r[0], report_id);
            assert_eq!(r[1], 0x30);
            assert_eq!(&r[2..11], &[0x91, 7, 0xFE, 0, 0, 0, 0, BT_BUFFER, 9]);
            assert_eq!(r[11], 0x92);
            assert_eq!(r[12], 0x40);
            assert_eq!(r[13], 33u8);
            assert_eq!(r[76], (-44i8) as u8);
            assert_eq!(r[77], 0x93);
            assert_eq!(r[78], 0xC8);
            assert_eq!(&r[79..279], opus.as_slice());
            let crc_at = proto_len - 4;
            assert_eq!(
                &r[crc_at..proto_len],
                &crc32(&[&[0xA2], &r[..crc_at]]).to_le_bytes()
            );
            assert!(r[proto_len..].iter().all(|&b| b == 0));
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs a Bluetooth DualSense: cargo test -p larp-hle --lib bt_speaker_tone_poc -- --ignored --nocapture"]
    fn bt_speaker_tone_poc() {
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
        use windows_sys::Win32::System::Threading::CreateEventW;

        struct TimerPeriod(u32);
        impl Drop for TimerPeriod {
            fn drop(&mut self) {
                // SAFETY: balances the `timeBeginPeriod` call made when constructing `self`.
                unsafe {
                    timeEndPeriod(self.0);
                }
            }
        }

        let seconds: u64 = std::env::var("DS_BT_POC_SECONDS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(3);
        let freq: f32 = std::env::var("DS_BT_POC_FREQ")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(440.0);
        let channels: usize = std::env::var("DS_BT_POC_CHANNELS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(1);
        let bitrate: i32 = std::env::var("DS_BT_POC_BITRATE")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(160_000);
        let report_id: u8 = std::env::var("DS_BT_POC_REPORT")
            .ok()
            .and_then(|s| {
                let t = s.trim();
                if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                    u8::from_str_radix(hex, 16).ok()
                } else {
                    t.parse().ok()
                }
            })
            .unwrap_or(0x35);
        assert!(
            matches!(report_id, 0x34 | 0x35 | 0x36),
            "DS_BT_POC_REPORT must be 0x34, 0x35, or 0x36 (got {report_id:#x})"
        );
        let mode = std::env::var("DS_BT_POC_MODE").unwrap_or_else(|_| "speaker".to_string());
        let combined = mode.trim().eq_ignore_ascii_case("combined");
        let volume: u8 = std::env::var("DS_BT_POC_VOLUME")
            .ok()
            .and_then(|s| {
                let t = s.trim();
                if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                    u8::from_str_radix(hex, 16).ok()
                } else {
                    t.parse().ok()
                }
            })
            .unwrap_or(0x64);
        let app_name = std::env::var("DS_BT_POC_APP").unwrap_or_else(|_| "lowdelay".to_string());
        let (app, app_label) = match app_name.trim().to_ascii_lowercase().as_str() {
            "lowdelay" => (larp_opus::Application::RestrictedLowDelay, "lowdelay"),
            "voip" => (larp_opus::Application::Voip, "voip"),
            _ => (larp_opus::Application::Audio, "audio"),
        };
        let period_us: u64 = std::env::var("DS_BT_POC_PERIOD_US")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(10_667);

        let mut found = None;
        for path in host::hid_paths() {
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            let Some((handle, mut reports, pad, _dongle)) = host::open(&path) else {
                continue;
            };
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            if pad == Sony::DualSense && bluetooth && reports.output > 0 {
                if host::full_reports(handle, pad, &mut reports.feature) {
                    found = Some((handle, reports, lower));
                    break;
                }
            }
            // SAFETY: handle opened above and not retained.
            unsafe {
                CloseHandle(handle);
            }
        }

        let Some((handle, reports, device_path)) = found else {
            panic!(
                "No awake Bluetooth DualSense found — unplug USB, pair/connect DualSense over Bluetooth, and re-run."
            );
        };
        let input_len = reports.input.len();
        let output_len = reports.output;

        // SAFETY: unnamed manual-reset event; no security attributes.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        assert!(!event.is_null(), "CreateEventW failed");

        const RATE: u32 = 48_000;
        const FRAME_SIZE: usize = 480;
        let period = Duration::from_micros(period_us);
        const TAIL_FRAMES: u64 = 20;

        let mut encoder = larp_opus::Encoder::new(RATE, channels, app).unwrap();
        encoder.set_bitrate(bitrate).unwrap();
        encoder.set_vbr(false).unwrap();

        let mut enable_report =
            output_report(Sony::DualSense, true, output_len, None, Triggers::default(), None);
        with_bt_audio_path(&mut enable_report, AudioPath::Speaker, volume);
        let enable_ok = host::write(handle, event, &enable_report);
        eprintln!(
            "BT DualSense PoC: path={device_path} in={input_len} out={output_len} \
             report={report_id:#x} mode={} ch={channels} app={app_label} bitrate={bitrate} \
             period_us={period_us} freq={freq}Hz vol={volume:#x} enable_0x31={enable_ok}",
            if combined { "combined" } else { "speaker" }
        );
        std::thread::sleep(Duration::from_millis(20));

        // SAFETY: balanced by `_timer` drop.
        let _timer = {
            unsafe {
                timeBeginPeriod(1);
            }
            TimerPeriod(1)
        };

        let total_frames = seconds * 100;
        let mut pcm = vec![0.0f32; FRAME_SIZE * channels];
        let mut opus_buf = [0u8; 256];
        let mut haptics_buf = [0i8; HAPTICS_SAMPLES];
        let mut seq = 0u8;
        let mut counter = 0u8;
        let mut sent = 0u64;
        let mut failed = 0u64;
        let mut opus_min = usize::MAX;
        let mut opus_max = 0usize;
        let mut tocs = Vec::<u8>::new();
        let mut dt_min_us = u128::MAX;
        let mut dt_max_us = 0u128;
        let mut dt_sum_us = 0u128;
        let mut dt_count = 0u64;
        let mut sample_idx = 0u64;
        let mut haptic_idx = 0u64;
        let mut prev_send = None::<Instant>;
        let mut next = Instant::now();

        for frame_idx in 0..(total_frames + TAIL_FRAMES) {
            let now = Instant::now();
            if next > now {
                let rem = next - now;
                if rem > Duration::from_millis(1) {
                    std::thread::sleep(rem - Duration::from_millis(1));
                }
                while Instant::now() < next {
                    std::hint::spin_loop();
                }
            } else if now - next > period * 4 {
                next = now;
            }
            next += period;

            if frame_idx < total_frames {
                for i in 0..FRAME_SIZE {
                    let t = sample_idx as f32 / RATE as f32;
                    let s = 0.35 * (std::f32::consts::TAU * freq * t).sin();
                    for ch in 0..channels {
                        pcm[i * channels + ch] = s;
                    }
                    sample_idx += 1;
                }
            } else {
                pcm.fill(0.0);
            }

            let len = encoder.encode_float(&pcm, FRAME_SIZE, &mut opus_buf).unwrap();
            opus_min = opus_min.min(len);
            opus_max = opus_max.max(len);
            if frame_idx < total_frames && len > 0 && !tocs.contains(&opus_buf[0]) {
                tocs.push(opus_buf[0]);
            }

            let haptics_opt = if combined && frame_idx < total_frames {
                for pair in haptics_buf.chunks_exact_mut(2) {
                    let t = haptic_idx as f32 / 3_000.0;
                    let h = (0.35 * 127.0 * (std::f32::consts::TAU * 60.0 * t).sin()).round() as i8;
                    pair[0] = h;
                    pair[1] = h;
                    haptic_idx += 1;
                }
                Some(&haptics_buf)
            } else {
                None
            };

            let pkt = bluetooth_audio_report(
                report_id,
                seq,
                counter,
                haptics_opt,
                &opus_buf[..len],
                output_len,
            );
            let send_time = Instant::now();
            if let Some(prev) = prev_send {
                let dt_us = send_time.duration_since(prev).as_micros();
                dt_min_us = dt_min_us.min(dt_us);
                dt_max_us = dt_max_us.max(dt_us);
                dt_sum_us += dt_us;
                dt_count += 1;
            }
            prev_send = Some(send_time);

            if host::write(handle, event, &pkt) {
                sent += 1;
            } else {
                failed += 1;
            }
            seq = (seq + 1) & 0x0F;
            counter = counter.wrapping_add(1);
        }

        let mut restore_report =
            output_report(Sony::DualSense, true, output_len, None, Triggers::default(), None);
        with_bt_audio_path(&mut restore_report, AudioPath::Jack, volume);
        let restore_ok = host::write(handle, event, &restore_report);

        // SAFETY: owned exclusively by this test.
        unsafe {
            CloseHandle(event);
            CloseHandle(handle);
        }

        let avg_ms = if dt_count > 0 {
            (dt_sum_us as f64 / dt_count as f64) / 1000.0
        } else {
            0.0
        };
        let min_ms = if dt_count > 0 {
            dt_min_us as f64 / 1000.0
        } else {
            0.0
        };
        let max_ms = if dt_count > 0 {
            dt_max_us as f64 / 1000.0
        } else {
            0.0
        };
        eprintln!(
            "Summary: app={app_label} period_us={period_us} tocs={tocs:#04x?} \
             opus_bytes={opus_min}..={opus_max} sent={sent} failed={failed} \
             interval_ms={min_ms:.2}/{avg_ms:.2}/{max_ms:.2} (min/avg/max) restore_0x31={restore_ok}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn scan_prefers_usb_paths_and_reports_active_dualsense_transport() {
        let bt_path: Vec<u16> = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#b&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            .encode_utf16()
            .collect();
        let usb_path: Vec<u16> = r"\\?\hid#vid_054c&pid_0ce6&mi_03#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            .encode_utf16()
            .collect();
        let mut paths = vec![bt_path.clone(), usb_path.clone()];
        host::sort_paths_usb_first(&mut paths);
        assert_eq!(paths[0], usb_path);
        assert_eq!(paths[1], bt_path);

        let _guard = STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        host::clear_pads_for_test();
        assert_eq!(host::dualsense_transport(), None);
        host::insert_transport_test_pad(7001, false, true);
        assert_eq!(host::dualsense_transport(), Some(true));
        host::insert_transport_test_pad(7002, true, false);
        assert_eq!(host::dualsense_transport(), Some(false));
        host::on_pad_disconnected(7002);
        assert_eq!(host::dualsense_transport(), Some(true));
        host::on_pad_disconnected(7001);
        assert_eq!(host::dualsense_transport(), None);
    }
}
